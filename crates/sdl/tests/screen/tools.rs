use crossterm::event::KeyCode;
use sdl::app::Cmd;
use sdl_core::{Command, InstallOutcome, State, Tool, ToolsStatus};

use crate::Test;
use crate::support::{app_with, draw, press, shows};

fn with(missing: Vec<Tool>, install: Option<InstallOutcome>) -> State {
    State {
        tools: ToolsStatus {
            missing,
            install,
            installing: false,
        },
        ..State::default()
    }
}

#[test]
fn missing_tools_are_named_on_the_first_rows_and_i_installs_them() -> Test {
    // Named on the first rows, wrapped when the terminal is narrow.
    let mut app = app_with(40, 30, with(vec![Tool::YtDlp, Tool::Deno], None));
    let lines = draw(&mut app)?;
    assert!(lines[0].contains("yt-dlp, deno"), "{lines:#?}");
    let said = lines[..2]
        .iter()
        .map(|line| line.trim())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(said.contains("not found on PATH"), "{lines:#?}");
    assert!(said.contains("Press i to install with mise."), "{lines:#?}");
    assert!(lines[0].trim_start().starts_with("yt-dlp"), "{lines:#?}");
    // The cards are below them, not under them.
    assert!(!lines[0].contains('┏'), "{lines:#?}");
    // `i` sends the install.
    assert_eq!(
        press(&mut app, KeyCode::Char('i')),
        vec![Cmd::Send(Command::InstallTools)]
    );

    // How it ended: installed but not on PATH yet, or what mise said.
    let mut app = app_with(
        120,
        30,
        with(Vec::new(), Some(InstallOutcome::NotOnPathYet)),
    );
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "mise run tui"), "{lines:#?}");
    let failed = InstallOutcome::Failed("mise: could not reach the registry".to_owned());
    let mut app = app_with(120, 30, with(vec![Tool::Ffmpeg], Some(failed)));
    let lines = draw(&mut app)?;
    assert!(
        shows(&lines, "mise: could not reach the registry"),
        "{lines:#?}"
    );

    // All found: nothing, and `i` does nothing.
    let mut app = app_with(120, 30, with(Vec::new(), None));
    let lines = draw(&mut app)?;
    assert!(lines[0].contains('┏'), "{lines:#?}");
    assert_eq!(press(&mut app, KeyCode::Char('i')), Vec::new());
    Ok(())
}
