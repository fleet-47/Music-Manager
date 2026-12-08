use std::path::PathBuf;

use crossterm::event::KeyCode;
use sdl_core::{Destination, DestinationLine, DestinationsCard, Device, State, Tool, ToolsStatus};

use crate::Test;
use crate::support::{app_with, draw, press, shows};

fn player_state(running: bool) -> State {
    let player = Device {
        name: "SNOWSKY".to_owned(),
        mount_point: PathBuf::from("/Volumes/SNOWSKY"),
        volume_uuid: Some("U-1".to_owned()),
        free_bytes: 1,
        size_bytes: None,
        disk_image: false,
        not_mounted: None,
    };
    State {
        players: vec![player.clone()].into(),
        destinations: DestinationsCard {
            lines: vec![DestinationLine {
                destination: Destination::player(&player),
                plugged_in: true,
                choice: sdl_core::DestinationChoice::default(),
                other_library: None,
                songs_in_selection: 0,
                songs_there: 0,
                free_bytes: None,
                size_bytes: None,
                last_sync: None,
                last_scan: None,
            }]
            .into(),
            sync_out_running: running,
            ..DestinationsCard::default()
        },
        ..State::default()
    }
}

#[test]
fn the_footer_shows_the_keys_valid_now_and_help_lists_every_key_mouse_action_and_glyph() -> Test {
    // Quiet, nothing chosen but Sources: the keys that work, and not the ones that would not.
    let mut app = app_with(140, 30, State::default());
    let lines = draw(&mut app)?;
    let footer = lines.last().ok_or("no footer")?;
    for key in [
        "p paste link",
        "r review",
        "l library",
        "s pause",
        "? help",
        "q quit",
    ] {
        assert!(footer.contains(key), "{key}: {footer}");
    }
    assert!(
        !footer.contains("i install") && !footer.contains("e eject"),
        "{footer}"
    );
    // Missing tools add `i`; a plugged-in player on Destinations adds `e` and, while a sync out
    // runs, `s stop`.
    let missing = State {
        tools: ToolsStatus {
            missing: vec![Tool::Deno],
            install: None,
            installing: false,
        },
        ..State::default()
    };
    let lines = draw(&mut app_with(140, 30, missing))?;
    assert!(
        lines.last().is_some_and(|row| row.contains("i install")),
        "{lines:#?}"
    );
    let mut app = app_with(140, 30, player_state(true));
    let _ = press(&mut app, KeyCode::Left);
    let footer = draw(&mut app)?.last().cloned().ok_or("no footer")?;
    assert!(
        footer.contains("e eject") && footer.contains("s stop"),
        "{footer}"
    );
    // Too narrow for everything: help and quit stay.
    let footer = draw(&mut app_with(50, 30, State::default()))?
        .last()
        .cloned()
        .ok_or("no footer")?;
    assert!(
        footer.contains("? help") && footer.contains("q quit"),
        "{footer}"
    );

    // Help lists every key, mouse action and glyph; it scrolls, so read it a page at a time.
    let mut app = app_with(120, 40, State::default());
    let _ = press(&mut app, KeyCode::Char('?'));
    let mut said = String::new();
    for _ in 0..12 {
        said.push_str(&draw(&mut app)?.join("\n"));
        let _ = press(&mut app, KeyCode::PageDown);
    }
    for text in [
        "paste links",
        "review",
        "choose the library",
        "ask for genres again",
        "install the missing tools",
        "click a card",
        "click a line",
        "click a footer key",
        "wheel",
        "✓ done: downloaded, has its genre, or there",
        "⚑ held",
        "✗ failed",
        "⧗ waiting: queued, for a genre, or to copy",
        "∅ no genre found",
        "● a player that is plugged in",
        "○ a player that is away",
        "▸ a folder",
        "▰▱ storage",
        "♪ a song in hand",
        "◷ time left",
        "♥ Liked Songs",
        "≣ a Spotify playlist",
        "▶ a saved link playlist",
        "↗ single links",
        "⇤ a player imported from",
    ] {
        assert!(said.contains(text), "{text}");
    }
    assert!(shows(&draw(&mut app)?, "Help"));
    Ok(())
}
