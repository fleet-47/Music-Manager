use std::time::Instant;

use crossterm::event::KeyCode;
use sdl::app::{Cmd, Msg};
use sdl_core::{Command, State};

use crate::Test;
use crate::support::{app_with, draw, press, shows};

fn paste(app: &mut sdl::app::App, text: &str) {
    let _ = app.update(Msg::Paste(text.to_owned()), Instant::now());
}

#[test]
fn the_paste_box_splits_links_names_a_bad_one_and_sends_the_rest_on_enter() -> Test {
    let mut app = app_with(120, 30, State::default());
    // `p` opens the box, whatever else is going on.
    let _ = press(&mut app, KeyCode::Char('p'));
    assert!(shows(&draw(&mut app)?, "Paste links"));

    // A link that is not http or https, and a Spotify link, are named under the field, and the
    // box does not send them.
    paste(&mut app, "https://youtu.be/a ftp://example.com/b");
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "ftp://example.com/b"), "{lines:#?}");
    assert!(shows(&lines, "http"), "{lines:#?}");
    assert_eq!(press(&mut app, KeyCode::Enter), Vec::new());

    // Start again: spaces, line breaks and commas separate links, and a link given twice is taken
    // once. Enter sends them and closes the box.
    let mut app = app_with(120, 30, State::default());
    let _ = press(&mut app, KeyCode::Char('p'));
    paste(
        &mut app,
        "https://music.youtube.com/watch?v=a,https://youtu.be/b\nhttps://music.youtube.com/watch?v=a",
    );
    assert_eq!(
        press(&mut app, KeyCode::Enter),
        vec![Cmd::Send(Command::AddLinks(vec![
            "https://music.youtube.com/watch?v=a".to_owned(),
            "https://youtu.be/b".to_owned(),
        ]))]
    );
    assert!(!shows(&draw(&mut app)?, "Paste links"));

    // A Spotify link is refused by name.
    let _ = press(&mut app, KeyCode::Char('p'));
    paste(&mut app, "https://open.spotify.com/track/1");
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "Spotify"), "{lines:#?}");
    assert_eq!(press(&mut app, KeyCode::Enter), Vec::new());
    Ok(())
}
