use std::time::Instant;

use sdl_core::{Finished, SourceCounts, SourcesCard, State};

use crate::Test;
use crate::support::{app_with, draw, row_of, shows};

/// A state whose Sources card finished `per_minute` songs in each of the last minutes, with the
/// counts moving as they like: only what finished counts.
fn state(downloaded: u64, queued: u64, per_minute: &[u32]) -> State {
    State {
        sources: SourcesCard {
            counts: SourceCounts {
                downloaded,
                queued,
                ..SourceCounts::default()
            },
            finished: Finished {
                per_minute: per_minute.into(),
            },
            ..SourcesCard::default()
        },
        ..State::default()
    }
}

#[test]
fn the_rate_the_time_left_and_the_graph_are_drawn_from_the_finished_counts() -> Test {
    // Nothing finished: neither the rate nor the time left nor a graph is shown, however the
    // counts rise.
    let mut app = app_with(120, 18, state(100, 51, &[]));
    let lines = draw(&mut app)?;
    assert!(!shows(&lines, "/min") && !shows(&lines, "◷"), "{lines:#?}");
    let _ = app.update(
        sdl::app::Msg::State(Box::new(state(185, 51, &[]))),
        Instant::now(),
    );
    let lines = draw(&mut app)?;
    assert!(!shows(&lines, "/min") && !shows(&lines, "◷"), "{lines:#?}");

    // 85 songs in the last five minutes: 17 a minute; 51 still to do take 3 minutes. The
    // minute 25 minutes ago, 40 songs, is the graph's tallest bar and is not in the rate.
    let mut minutes = vec![0_u32; 30];
    minutes[0] = 40;
    for (slot, songs) in minutes[25..].iter_mut().zip([10, 20, 15, 25, 15]) {
        *slot = songs;
    }
    // Idle (nothing in hand, so nothing downloads): the rate, no time left.
    let lines = draw(&mut app_with(120, 18, state(100, 51, &minutes)))?;
    assert!(shows(&lines, "17/min") && !shows(&lines, "◷"), "{lines:#?}");
    let mut downloading = state(100, 51, &minutes);
    downloading.sources.in_hand = vec![crate::support::song("Song", "Artist")];
    let mut app = app_with(120, 18, downloading.clone());
    let lines = draw(&mut app)?;
    assert!(shows(&lines, "17/min"), "{lines:#?}");
    assert!(shows(&lines, "◷ 3 m"), "{lines:#?}");
    // Paused: no time left either.
    let mut paused = downloading.clone();
    paused.sources.downloads_paused = true;
    assert!(!shows(&draw(&mut app_with(120, 18, paused))?, "◷"));
    // Fewer than five songs in five minutes is under one a minute, and the time left is worked
    // out at that pace: 51 songs at 3 in 5 minutes is 85 minutes.
    let mut slow = downloading;
    let mut few = vec![0_u32; 30];
    few[29] = 3;
    slow.sources.finished = Finished {
        per_minute: few.into(),
    };
    let slow = draw(&mut app_with(120, 18, slow))?;
    assert!(shows(&slow, "<1/min ◷ 1 h 25 m"), "{slow:#?}");
    // The graph is the row under the rate: the tall minute is drawn, and the latest minute is
    // at the right.
    let graph = row_of(&lines, "17/min").and_then(|at| lines.get(at + 1));
    assert!(graph.is_some_and(|row| row.contains('█')), "{lines:#?}");

    // Songs finished only longer than five minutes ago: no rate.
    let mut old = vec![0_u32; 30];
    old[3] = 40;
    let lines = draw(&mut app_with(120, 18, state(100, 51, &old)))?;
    assert!(!shows(&lines, "/min"), "{lines:#?}");
    Ok(())
}
