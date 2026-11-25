//! The scratch area (H7), checked through sdl-core's public types in a temp directory.

use sdl_core::ScratchFolder;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn the_area_goes_with_the_last_folder_and_not_before() -> TestResult {
    let music_root = tempfile::tempdir()?;
    let area = music_root.path().join(".sdl-tmp");
    assert!(
        !area.exists(),
        "nothing is made before a folder is asked for"
    );

    let first = ScratchFolder::new(music_root.path())?;
    let second = ScratchFolder::new(music_root.path())?;
    assert!(first.path().starts_with(&area) && second.path().starts_with(&area));
    assert_ne!(first.path(), second.path());
    let (first_path, second_path) = (first.path().to_owned(), second.path().to_owned());
    assert!(first_path.is_dir() && second_path.is_dir());

    drop(first);
    assert!(!first_path.exists(), "a dropped folder removes itself");
    assert!(second_path.is_dir(), "the other folder stays");
    assert!(area.is_dir(), "the area stays while one folder is alive");

    drop(second);
    assert!(!second_path.exists());
    assert!(!area.exists(), "the area goes with the last folder");
    assert!(music_root.path().is_dir(), "the music root itself stays");
    Ok(())
}

#[test]
fn folders_made_while_others_drop_never_fail() -> TestResult {
    let music_root = tempfile::tempdir()?;
    let root = music_root.path();
    std::thread::scope(|scope| {
        let workers: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| -> std::io::Result<()> {
                    for _ in 0..500 {
                        drop(ScratchFolder::new(root)?);
                    }
                    Ok(())
                })
            })
            .collect();
        for worker in workers {
            worker.join().map_err(|_| "a worker panicked")??;
        }
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    assert!(!root.join(".sdl-tmp").exists());
    Ok(())
}
