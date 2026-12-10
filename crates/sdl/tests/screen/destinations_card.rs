use std::path::PathBuf;

use sdl_core::{
    Destination, DestinationId, DestinationKind, DestinationLine, DestinationsCard, Device, Format,
    State,
};

use crate::Test;
use crate::support::{app_with, draw, row_of, shows};

/// Two days ago.
fn synced() -> u64 {
    sdl::fmt::now().saturating_sub(2 * 86_400 + 60)
}

fn line(
    kind: DestinationKind,
    name: &str,
    plugged_in: bool,
    format: Option<Format>,
) -> DestinationLine {
    DestinationLine {
        destination: Destination {
            id: DestinationId(name.to_owned()),
            kind,
            name: name.to_owned(),
        },
        plugged_in,
        choice: sdl_core::DestinationChoice {
            format,
            ..sdl_core::DestinationChoice::default()
        },
        other_library: None,
        songs_in_selection: 2_053,
        songs_there: 0,
        free_bytes: None,
        size_bytes: None,
        last_sync: None,
        last_scan: None,
    }
}

#[test]
fn the_destinations_card_shows_the_chosen_destination_and_a_line_for_each() -> Test {
    let snowsky = DestinationLine {
        songs_there: 1_792,
        free_bytes: Some(22_800_000_000),
        size_bytes: Some(64_000_000_000),
        ..line(DestinationKind::Player, "SNOWSKY", true, Some(Format::Mp3))
    };
    let walkman = DestinationLine {
        songs_there: 1_640,
        last_sync: Some(synced()),
        ..line(DestinationKind::Player, "Walkman", false, None)
    };
    let folder = DestinationLine {
        songs_there: 2_053,
        ..line(
            DestinationKind::Folder,
            "Music-converted",
            false,
            Some(Format::M4a),
        )
    };
    let state = State {
        destinations: DestinationsCard {
            lines: vec![walkman, snowsky, folder].into(),
            ..DestinationsCard::default()
        },
        ..State::default()
    };
    let lines = draw(&mut app_with(120, 17, state))?;
    // The plugged-in player is the chosen destination: its songs there of the songs it is sent,
    // songs to copy.
    assert!(shows(&lines, "1,792 / 2,053 on SNOWSKY"), "{lines:#?}");
    assert!(shows(&lines, "✓ 1,792"), "{lines:#?}");
    assert!(shows(&lines, "⧗ 261"), "{lines:#?}");
    // A player has a storage meter and its free space.
    assert!(shows(&lines, "22.8 GB free"), "{lines:#?}");
    assert!(shows(&lines, "▰") && shows(&lines, "▱"), "{lines:#?}");
    let destinations = |name: &str| -> Result<String, String> {
        row_of(&lines, name)
            .and_then(|at| lines.get(at))
            .map(|row| row.chars().skip(75).collect())
            .ok_or_else(|| format!("no row for {name}: {lines:#?}"))
    };
    // Each line: the songs it is sent (the bar shows those there), its format as a dim tag,
    // none for As is.
    let plugged = destinations("SNOWSKY · MP3")?;
    assert!(
        plugged.contains("● SNOWSKY · MP3") && plugged.contains("2,053"),
        "{plugged}"
    );
    assert!(plugged.contains("⧗ 261"), "songs to copy: {plugged}");
    let unplugged = destinations("○ Walkman")?;
    assert!(
        !unplugged.contains("As is") && unplugged.contains("2,053"),
        "{unplugged}"
    );
    assert!(unplugged.contains("2 d ago"), "last sync: {unplugged}");
    let folder = destinations("Music-converted")?;
    assert!(
        folder.contains("▸ Music-converted") && folder.contains("2,053"),
        "{folder}"
    );
    // The tag wraps whole under a name that fills the row.
    assert!(destinations("· M4A").is_ok(), "{lines:#?}");
    Ok(())
}

fn player(name: &str, not_mounted: Option<&str>, disk_image: bool) -> Device {
    Device {
        name: name.to_owned(),
        mount_point: PathBuf::from(format!("/Volumes/{name}")),
        volume_uuid: Some(format!("U-{name}")),
        free_bytes: 16_000_000_000,
        size_bytes: Some(64_000_000_000),
        disk_image,
        not_mounted: not_mounted.map(str::to_owned),
    }
}

#[test]
fn a_player_is_labelled_from_the_players_in_the_state_and_the_meter_is_drawn_from_its_size_and_free_space()
-> Test {
    let snowsky = player("SNOWSKY", None, false);
    let walkman = player("Walkman", Some("disk4s2"), false);
    let image = player("Image", None, true);
    // Each destination is named by its volume name alone.
    assert_eq!(Destination::player(&walkman).name, "Walkman");
    let on = |device: &Device, plugged_in: bool| DestinationLine {
        destination: Destination::player(device),
        ..line(DestinationKind::Player, "x", plugged_in, None)
    };
    let state = State {
        players: vec![snowsky.clone(), walkman.clone(), image.clone()].into(),
        destinations: DestinationsCard {
            lines: vec![
                DestinationLine {
                    free_bytes: Some(16_000_000_000),
                    size_bytes: Some(64_000_000_000),
                    ..on(&snowsky, true)
                },
                on(&walkman, false),
                on(&image, true),
            ]
            .into(),
            ..DestinationsCard::default()
        },
        ..State::default()
    };
    let lines = draw(&mut app_with(140, 20, state))?;
    assert!(shows(&lines, "● SNOWSKY "), "{lines:#?}");
    assert!(shows(&lines, "○ Walkman (not mounted) "), "{lines:#?}");
    assert!(shows(&lines, "● Image (disk image) "), "{lines:#?}");
    // The chosen player's meter: 48 of 64 GB used, nine of twelve cells filled, 16 GB free.
    let meter = row_of(&lines, "16.0 GB free").and_then(|at| lines.get(at));
    assert!(
        meter.is_some_and(|row| row.contains("▰▰▰▰▰▰▰▰▰▱▱▱")),
        "{lines:#?}"
    );
    Ok(())
}
