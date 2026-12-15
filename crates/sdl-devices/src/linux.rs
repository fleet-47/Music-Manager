//! The players' adapter for Linux (F10): the block devices `UDisks2` manages, read over D-Bus with
//! the `udisks2` crate. *Mount* and *eject* go through a file system's `Filesystem` interface,
//! *same drive* finds the file system whose `MountPoints` holds a mount point, and word of change
//! comes from the object manager's signals and each file system's `MountPoints`. On a machine with
//! no `UDisks2` service (no system bus, or no `UDisks2` on it) there are no players.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use futures::StreamExt;
use futures::future::{Either, select};
use sdl_core::Device;
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::AbortHandle;
use udisks2::Client;
use udisks2::block::BlockProxy;
use udisks2::filesystem::FilesystemProxy;
use udisks2::partition::PartitionProxy;
use udisks2::zbus;
use udisks2::zbus::fdo::{
    self, InterfacesAdded, InterfacesAddedStream, InterfacesRemoved, InterfacesRemovedStream,
    ManagedObjects,
};
use udisks2::zbus::proxy::CacheProperties;
use udisks2::zbus::{Connection, OwnedObjectPath};

use crate::DevicesError;
use crate::paths::io_err;
use crate::players::{Changes, Presence};

/// The service this adapter asks, as its failures name it.
const TOOL: &str = "UDisks2";

/// The `UDisks2` interfaces this adapter looks for on an object, named as `udisks2`'s `Object`
/// names them.
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
const PARTITION: &str = "org.freedesktop.UDisks2.Partition";
const LOOP: &str = "org.freedesktop.UDisks2.Loop";

fn failed(action: &'static str, message: String) -> DevicesError {
    DevicesError::System {
        tool: TOOL,
        action,
        message,
    }
}

/// A refused mount in `UDisks2`'s words, as the `udisks2` crate gives them.
fn mount_error(error: &udisks2::Error) -> DevicesError {
    failed("mount", error.to_string())
}

/// What this adapter reads of one block device that holds a file system.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Volume {
    /// The object's path, which a volume that is not mounted is mounted by
    /// (`/org/freedesktop/UDisks2/block_devices/sdb1`).
    object: String,
    /// `IdLabel`: empty when the file system has none.
    label: String,
    /// `IdUUID`: empty when the file system has none.
    uuid: String,
    /// The block device's `Size`, in bytes.
    size: u64,
    /// `HintSystem`.
    system: bool,
    /// `HintIgnore`.
    ignore: bool,
    /// A loop device, or a partition of one: a disk image.
    disk_image: bool,
    /// `MountPoints` as `UDisks2` gives them: each a path as bytes, closed by a NUL byte. Empty
    /// when the file system is not mounted.
    mount_points: Vec<Vec<u8>>,
}

impl Volume {
    /// A player: `UDisks2` marks it neither a system device nor to be ignored, and it is not a
    /// disk image (F10).
    fn is_player(&self) -> bool {
        !self.system && !self.ignore && !self.disk_image
    }

    /// Where it is mounted: the first of `MountPoints`; `None` when it is not mounted.
    fn mount_point(&self) -> Option<PathBuf> {
        self.mount_points.first().map(Vec::as_slice).map(path_of)
    }

    /// Whether `MountPoints` holds `place`.
    fn is_mounted_at(&self, place: &Path) -> bool {
        self.mount_points
            .iter()
            .any(|bytes| path_of(bytes).as_path() == place)
    }
}

/// A path `UDisks2` gives as bytes, up to its closing NUL byte.
fn path_of(bytes: &[u8]) -> PathBuf {
    let path = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
    PathBuf::from(OsStr::from_bytes(path))
}

/// The device `volume` describes, with `free_bytes` of free space (F10): its name is `IdLabel`,
/// its identity `IdUUID` (none when empty, so the name stands in), its size the block device's
/// `Size`. A volume that is not mounted has no mount point and no size, and is mounted by its
/// object path. No disk image is listed on Linux, so none is marked as one.
fn device_of(volume: &Volume, free_bytes: u64) -> Device {
    let mount_point = volume.mount_point();
    Device {
        name: volume.label.clone(),
        volume_uuid: (!volume.uuid.is_empty()).then(|| volume.uuid.clone()),
        free_bytes,
        size_bytes: mount_point.is_some().then_some(volume.size),
        disk_image: false,
        not_mounted: mount_point.is_none().then(|| volume.object.clone()),
        mount_point: mount_point.unwrap_or_default(),
    }
}

/// Mounted players first, sorted by name, then the ones not mounted, as on macOS. The ones not
/// mounted are sorted by name too, and ties by place, so the same players always list in the
/// same order.
fn sort(devices: &mut [Device]) {
    devices.sort_by(|a, b| {
        a.not_mounted
            .is_some()
            .cmp(&b.not_mounted.is_some())
            .then_with(|| a.name.cmp(&b.name))
            .then_with(|| a.mount_point.cmp(&b.mount_point))
            .then_with(|| a.not_mounted.cmp(&b.not_mounted))
    });
}

/// Free space on the volume mounted at `mount_point`: the blocks free to an unprivileged user
/// times the fundamental block size, from `rustix::fs::statvfs`.
fn free_bytes_at(mount_point: &Path) -> Result<u64, DevicesError> {
    let stat = rustix::fs::statvfs(mount_point)
        .map_err(|errno| io_err(mount_point)(std::io::Error::from(errno)))?;
    Ok(stat.f_bavail.saturating_mul(stat.f_frsize))
}

/// Whether a failed call says there is no `UDisks2` on the bus.
fn is_absent(error: &fdo::Error) -> bool {
    matches!(
        error,
        fdo::Error::ServiceUnknown(_) | fdo::Error::NameHasNoOwner(_)
    )
}

/// The `UDisks2` service and every object it manages (`Client::object_manager`), or `None` when
/// this machine has no `UDisks2` service: the system bus cannot be reached, or `UDisks2` is not
/// on it.
///
/// # Errors
/// [`DevicesError::System`] when `UDisks2` is there but its objects cannot be read.
async fn reach(action: &'static str) -> Result<Option<(Client, ManagedObjects)>, DevicesError> {
    let Ok(client) = Box::pin(Client::new()).await else {
        return Ok(None);
    };
    let listed = client.object_manager().get_managed_objects().await;
    match listed {
        Ok(objects) => Ok(Some((client, objects))),
        Err(error) if is_absent(&error) => Ok(None),
        Err(error) => Err(failed(action, error.to_string())),
    }
}

/// Whether the object at `path` has `interface`.
fn holds(objects: &ManagedObjects, path: &OwnedObjectPath, interface: &str) -> bool {
    objects
        .get(path)
        .is_some_and(|interfaces| interfaces.contains_key(interface))
}

/// Every block device that holds a file system, read through its `Block` and `Filesystem`
/// interfaces.
async fn volumes(client: &Client, objects: &ManagedObjects) -> udisks2::Result<Vec<Volume>> {
    let connection = client.object_manager().inner().connection();
    let read = futures::future::join_all(
        objects
            .keys()
            .filter(|path| holds(objects, path, BLOCK) && holds(objects, path, FILESYSTEM))
            .map(|path| volume_at(connection, path, objects)),
    )
    .await;
    read.into_iter().collect()
}

/// The volume at `path`. Each property is asked for once; nothing is cached or watched.
async fn volume_at(
    connection: &Connection,
    path: &OwnedObjectPath,
    objects: &ManagedObjects,
) -> udisks2::Result<Volume> {
    let block = BlockProxy::builder(connection)
        .path(path.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    let filesystem = FilesystemProxy::builder(connection)
        .path(path.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    Ok(Volume {
        object: path.to_string(),
        label: block.id_label().await?,
        uuid: block.id_uuid().await?,
        size: block.size().await?,
        system: block.hint_system().await?,
        ignore: block.hint_ignore().await?,
        disk_image: is_disk_image(connection, path, objects).await?,
        mount_points: filesystem.mount_points().await?,
    })
}

/// Whether the block device at `path` is a disk image: a loop device, or a partition in a loop
/// device's partition table (its `Partition` interface's `Table`).
async fn is_disk_image(
    connection: &Connection,
    path: &OwnedObjectPath,
    objects: &ManagedObjects,
) -> udisks2::Result<bool> {
    if holds(objects, path, LOOP) {
        return Ok(true);
    }
    if !holds(objects, path, PARTITION) {
        return Ok(false);
    }
    let partition = PartitionProxy::builder(connection)
        .path(path.clone())
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    Ok(holds(objects, &partition.table().await?, LOOP))
}

/// The players (F10): the objects of `Client::object_manager()` that are block devices with a
/// file system and that `UDisks2` marks as neither a system device nor to be ignored
/// (`HintSystem`, `HintIgnore`), disk images left out. Free space is read with
/// `rustix::fs::statvfs` on each mount point. Mounted players are sorted by name, the not-mounted
/// ones follow. With no `UDisks2` service the list is empty. Only reads; nothing is mounted or
/// changed.
///
/// # Errors
/// [`DevicesError::System`] when `UDisks2` is there but cannot be read; [`DevicesError::Io`]
/// when a mount point's free space cannot be read.
pub(crate) async fn list() -> Result<Vec<Device>, DevicesError> {
    let Some((client, objects)) = reach("list").await? else {
        return Ok(Vec::new());
    };
    let volumes = volumes(&client, &objects)
        .await
        .map_err(|error| failed("list", error.to_string()))?;
    let mut devices = Vec::new();
    for volume in &volumes {
        if volume.is_player() {
            let free_bytes = volume
                .mount_point()
                .map_or(Ok(0), |place| free_bytes_at(&place))?;
            devices.push(device_of(volume, free_bytes));
        }
    }
    sort(&mut devices);
    Ok(devices)
}

/// *Same drive*: find the block device whose `MountPoints` holds `device`'s mount point and
/// compare the identity. With no `UDisks2` service nothing is mounted there as far as `sdl` can
/// tell.
///
/// # Errors
/// [`DevicesError::System`] when `UDisks2` is there but cannot be read.
pub(crate) async fn same_drive(device: &Device) -> Result<Presence, DevicesError> {
    let Some((client, objects)) = reach("info").await? else {
        return Ok(Presence::NotAVolume);
    };
    let volumes = volumes(&client, &objects)
        .await
        .map_err(|error| failed("info", error.to_string()))?;
    Ok(presence_of(&volumes, device))
}

/// [`same_drive`] from what `UDisks2` gave. Identity is the one the device list uses
/// ([`Device::id`]: the volume UUID, falling back to the name).
fn presence_of(volumes: &[Volume], device: &Device) -> Presence {
    let Some(volume) = volumes
        .iter()
        .find(|volume| volume.is_mounted_at(&device.mount_point))
    else {
        return Presence::NotAVolume;
    };
    if device_of(volume, 0).id() == device.id() {
        Presence::Same
    } else {
        Presence::Other
    }
}

/// *Mount* the not-mounted `device`, whose object path is `id`: `FilesystemProxy::mount` with no
/// options; the path it returns is the mount point. The size is the block device's `Size`, the
/// free space read with `rustix::fs::statvfs` there.
///
/// # Errors
/// [`DevicesError::System`] with `UDisks2`'s words, as the `udisks2` crate gives them, when the
/// mount is refused or the volume cannot be read; [`DevicesError::Io`] when the free space on the
/// mounted volume cannot be read.
pub(crate) async fn mount(device: &Device, id: &str) -> Result<Device, DevicesError> {
    let client = Box::pin(Client::new())
        .await
        .map_err(|error| mount_error(&error))?;
    let object = client
        .object(id)
        .map_err(|error| failed("mount", error.to_string()))?;
    let filesystem = object
        .filesystem()
        .await
        .map_err(|error| mount_error(&error))?;
    let mount_point = filesystem
        .mount(HashMap::new())
        .await
        .map_err(|error| mount_error(&error))?;
    let mount_point = PathBuf::from(mount_point);
    let size = object
        .block()
        .await
        .map_err(|error| mount_error(&error))?
        .size()
        .await
        .map_err(|error| mount_error(&error))?;
    Ok(Device {
        free_bytes: free_bytes_at(&mount_point)?,
        size_bytes: Some(size),
        not_mounted: None,
        mount_point,
        ..device.clone()
    })
}

/// *Eject*: `FilesystemProxy::unmount` with no options, on the file system whose `MountPoints`
/// holds `device`'s mount point, and nothing else. When none does any more, the drive is already
/// out and nothing is done.
///
/// # Errors
/// [`DevicesError::System`] when the unmount is refused, with `UDisks2`'s words as the `udisks2`
/// crate gives them, or when `UDisks2` cannot be read.
pub(crate) async fn eject(device: &Device) -> Result<(), DevicesError> {
    let Some((client, objects)) = reach("unmount").await? else {
        return Ok(());
    };
    let volumes = volumes(&client, &objects)
        .await
        .map_err(|error| failed("unmount", error.to_string()))?;
    let Some(volume) = volumes
        .iter()
        .find(|volume| volume.is_mounted_at(&device.mount_point))
    else {
        return Ok(());
    };
    let object = client
        .object(volume.object.as_str())
        .map_err(|error| failed("unmount", error.to_string()))?;
    let filesystem = object
        .filesystem()
        .await
        .map_err(|error| failed("unmount", error.to_string()))?;
    filesystem
        .unmount(HashMap::new())
        .await
        .map_err(|error| failed("unmount", error.to_string()))
}

/// A watch that has ended from the start: no word ever comes.
fn ended() -> Changes {
    let (_, told) = unbounded_channel();
    Changes::new((), told)
}

/// Word that the list may have changed (F10): every `InterfacesAdded` and `InterfacesRemoved`
/// signal of the object manager, and every change to a file system's `MountPoints`. A file
/// system that is added is watched from then on, one that is removed no longer. All of it is
/// subscribed to before this returns, so a listing made afterwards misses nothing. With no
/// `UDisks2` service the watch has ended from the start, so the list stays empty. Dropping the
/// answer stops the watch.
///
/// # Errors
/// [`DevicesError::Watch`] when `UDisks2` is there but the signals cannot be subscribed to or its
/// objects cannot be read.
pub(crate) async fn changes() -> Result<Changes, DevicesError> {
    let Ok(client) = Box::pin(Client::new()).await else {
        return Ok(ended());
    };
    let manager = client.object_manager();
    let added = manager
        .receive_interfaces_added()
        .await
        .map_err(|error| DevicesError::Watch(error.to_string()))?;
    let removed = manager
        .receive_interfaces_removed()
        .await
        .map_err(|error| DevicesError::Watch(error.to_string()))?;
    let listed = manager.get_managed_objects().await;
    let objects = match listed {
        Ok(objects) => objects,
        Err(error) if is_absent(&error) => return Ok(ended()),
        Err(error) => return Err(DevicesError::Watch(error.to_string())),
    };
    let connection = manager.inner().connection().clone();
    let (tx, told) = unbounded_channel();
    let mut mount_points = MountWatches(HashMap::new());
    for path in objects
        .keys()
        .filter(|path| holds(&objects, path, FILESYSTEM))
    {
        let watch = watch_mount_points(&connection, path.clone(), &tx)
            .await
            .map_err(|error| DevicesError::Watch(error.to_string()))?;
        mount_points.insert(path.clone(), watch);
    }
    let watch = Watch {
        connection,
        added: Box::pin(added),
        removed: Box::pin(removed),
        mount_points,
        tx,
    };
    tokio::spawn(watch.run());
    Ok(Changes::new((), told))
}

/// Tell `tx` whenever the `MountPoints` of the file system at `path` changes. The property
/// stream gives the current value first, which is one more word than needed and does no harm.
async fn watch_mount_points(
    connection: &Connection,
    path: OwnedObjectPath,
    tx: &UnboundedSender<()>,
) -> zbus::Result<AbortHandle> {
    let filesystem = FilesystemProxy::builder(connection)
        .path(path)
        .build()
        .await?;
    let mut changed = Box::pin(filesystem.receive_mount_points_changed().await);
    let tx = tx.clone();
    let task = tokio::spawn(async move {
        while changed.next().await.is_some() {
            if tx.send(()).is_err() {
                break;
            }
        }
    });
    Ok(task.abort_handle())
}

/// The watches on file systems' `MountPoints`, by object path. Dropping it stops them all.
struct MountWatches(HashMap<OwnedObjectPath, AbortHandle>);

impl MountWatches {
    fn insert(&mut self, path: OwnedObjectPath, watch: AbortHandle) {
        if let Some(earlier) = self.0.insert(path, watch) {
            earlier.abort();
        }
    }

    fn remove(&mut self, path: &OwnedObjectPath) {
        if let Some(watch) = self.0.remove(path) {
            watch.abort();
        }
    }
}

impl Drop for MountWatches {
    fn drop(&mut self) {
        for watch in self.0.values() {
            watch.abort();
        }
    }
}

/// What a signal of the object manager says about file systems.
enum Heard {
    FileSystemAdded(OwnedObjectPath),
    FileSystemRemoved(OwnedObjectPath),
    Other,
}

fn heard_added(signal: &InterfacesAdded) -> Heard {
    let Ok(args) = signal.args() else {
        return Heard::Other;
    };
    if args.interfaces_and_properties().contains_key(FILESYSTEM) {
        Heard::FileSystemAdded(OwnedObjectPath::from(args.object_path().clone()))
    } else {
        Heard::Other
    }
}

fn heard_removed(signal: &InterfacesRemoved) -> Heard {
    let Ok(args) = signal.args() else {
        return Heard::Other;
    };
    if args
        .interfaces()
        .iter()
        .any(|name| name.as_str() == FILESYSTEM)
    {
        Heard::FileSystemRemoved(OwnedObjectPath::from(args.object_path().clone()))
    } else {
        Heard::Other
    }
}

/// The running watch: the object manager's two signals and the `MountPoints` watches, telling
/// `tx`. It ends when the receiver is dropped or a signal stream ends, and its `MountPoints`
/// watches end with it.
struct Watch {
    connection: Connection,
    added: Pin<Box<InterfacesAddedStream>>,
    removed: Pin<Box<InterfacesRemovedStream>>,
    mount_points: MountWatches,
    tx: UnboundedSender<()>,
}

impl Watch {
    async fn run(mut self) {
        loop {
            let heard = match select(
                Box::pin(self.tx.closed()),
                select(self.added.next(), self.removed.next()),
            )
            .await
            {
                Either::Right((Either::Left((Some(signal), _)), _)) => heard_added(&signal),
                Either::Right((Either::Right((Some(signal), _)), _)) => heard_removed(&signal),
                // The receiver was dropped, or a signal stream ended.
                _ => break,
            };
            match heard {
                Heard::FileSystemAdded(path) => {
                    if let Ok(watch) =
                        watch_mount_points(&self.connection, path.clone(), &self.tx).await
                    {
                        self.mount_points.insert(path, watch);
                    }
                }
                Heard::FileSystemRemoved(path) => self.mount_points.remove(&path),
                Heard::Other => {}
            }
            if self.tx.send(()).is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SDB1: &str = "/org/freedesktop/UDisks2/block_devices/sdb1";

    /// A volume as `UDisks2` describes a FAT32 player: not a system device, not to be ignored,
    /// not a disk image, mounted at each of `places` (none: not mounted).
    fn volume(label: &str, uuid: &str, places: &[&str]) -> Volume {
        Volume {
            object: SDB1.into(),
            label: label.into(),
            uuid: uuid.into(),
            size: 128_000_000_000,
            system: false,
            ignore: false,
            disk_image: false,
            mount_points: places
                .iter()
                .map(|place| format!("{place}\0").into_bytes())
                .collect(),
        }
    }

    #[test]
    fn a_volume_is_a_player_unless_it_is_a_system_device_to_be_ignored_or_a_disk_image() {
        let player = volume("SNOWSKY", "1234-ABCD", &["/run/media/me/SNOWSKY"]);
        assert!(player.is_player());
        let system = Volume {
            system: true,
            ..player.clone()
        };
        assert!(!system.is_player());
        let ignored = Volume {
            ignore: true,
            ..player.clone()
        };
        assert!(!ignored.is_player());
        let image = Volume {
            disk_image: true,
            ..player
        };
        assert!(!image.is_player());
    }

    #[test]
    fn a_mounted_player_is_named_by_its_label_known_by_its_uuid_and_sized_by_its_block_device() {
        let device = device_of(
            &volume("SNOWSKY", "1234-ABCD", &["/run/media/me/SNOWSKY"]),
            41_280_000,
        );
        assert_eq!(
            device,
            Device {
                name: "SNOWSKY".into(),
                mount_point: PathBuf::from("/run/media/me/SNOWSKY"),
                volume_uuid: Some("1234-ABCD".into()),
                free_bytes: 41_280_000,
                size_bytes: Some(128_000_000_000),
                disk_image: false,
                not_mounted: None,
            }
        );
        assert_eq!(device.label(), "SNOWSKY");
    }

    #[test]
    fn the_mount_point_is_the_first_of_mount_points() {
        let device = device_of(
            &volume(
                "SNOWSKY",
                "1234-ABCD",
                &["/run/media/me/SNOWSKY", "/mnt/snowsky"],
            ),
            0,
        );
        assert_eq!(device.mount_point, PathBuf::from("/run/media/me/SNOWSKY"));
    }

    #[test]
    fn a_player_that_is_not_mounted_is_mounted_by_its_object_path_and_has_no_mount_point_or_size() {
        let device = device_of(&volume("SNOWSKY", "1234-ABCD", &[]), 0);
        assert_eq!(device.not_mounted.as_deref(), Some(SDB1));
        assert_eq!(device.mount_point, PathBuf::new());
        assert_eq!(device.size_bytes, None);
        assert_eq!(device.label(), "SNOWSKY (not mounted)");
        assert_eq!(device.id(), "1234-ABCD");
    }

    #[test]
    fn a_file_system_without_a_uuid_is_known_by_its_label() {
        let device = device_of(&volume("SNOWSKY", "", &["/run/media/me/SNOWSKY"]), 0);
        assert_eq!(device.volume_uuid, None);
        assert_eq!(device.id(), "SNOWSKY");
    }

    #[test]
    fn mounted_players_come_first_sorted_by_name_then_the_ones_not_mounted() {
        let mut devices = vec![
            device_of(&volume("ZED", "3", &[]), 0),
            device_of(&volume("SNOWSKY", "2", &["/run/media/me/SNOWSKY"]), 0),
            device_of(&volume("BACKUP", "4", &[]), 0),
            device_of(&volume("ARCHIVE", "1", &["/run/media/me/ARCHIVE"]), 0),
        ];
        sort(&mut devices);
        let names: Vec<_> = devices.iter().map(|device| device.name.as_str()).collect();
        assert_eq!(names, ["ARCHIVE", "SNOWSKY", "BACKUP", "ZED"]);
    }

    #[test]
    fn what_is_at_the_mount_point_is_the_same_drive_another_one_or_no_volume() {
        let listed = device_of(
            &volume("SNOWSKY", "1234-ABCD", &["/run/media/me/SNOWSKY"]),
            0,
        );
        let now = [volume("SNOWSKY", "1234-ABCD", &["/run/media/me/SNOWSKY"])];
        assert_eq!(presence_of(&now, &listed), Presence::Same);
        // Another drive mounted at the same place: same label, another UUID.
        let other = [volume("SNOWSKY", "9999-0000", &["/run/media/me/SNOWSKY"])];
        assert_eq!(presence_of(&other, &listed), Presence::Other);
        // Nothing mounted there: the drive is out, or the place is a plain folder.
        assert_eq!(presence_of(&[], &listed), Presence::NotAVolume);
        let folder = Device {
            mount_point: PathBuf::from("/run/media/me/SNOWSKY/Music"),
            ..listed.clone()
        };
        assert_eq!(presence_of(&now, &folder), Presence::NotAVolume);
        // `MountPoints` holds the place, though not as its first entry.
        let twice = [volume(
            "SNOWSKY",
            "1234-ABCD",
            &["/mnt/snowsky", "/run/media/me/SNOWSKY"],
        )];
        assert_eq!(presence_of(&twice, &listed), Presence::Same);
    }

    #[test]
    fn a_refused_mount_shows_the_words_udisks2_gave() {
        let error = mount_error(&udisks2::Error::NotAuthorized);
        assert!(matches!(
            &error,
            DevicesError::System { tool: "UDisks2", action: "mount", message }
                if message == "Not authorized to perform the requested operation."
        ));
        assert_eq!(
            error.to_string(),
            "UDisks2 mount failed: Not authorized to perform the requested operation."
        );
    }

    #[test]
    fn udisks2_missing_from_the_bus_is_no_service_and_other_failures_are_not() {
        let name = "org.freedesktop.UDisks2".to_owned();
        assert!(is_absent(&fdo::Error::ServiceUnknown(name.clone())));
        assert!(is_absent(&fdo::Error::NameHasNoOwner(name.clone())));
        assert!(!is_absent(&fdo::Error::AccessDenied(name)));
    }
}
