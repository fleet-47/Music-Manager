//! Pages and entries (F4), checked through sdl-core's public types.

use sdl_core::{Entry, Route, SongSource, WantedSong};

fn wanted(source: SongSource) -> Entry {
    Entry::Wanted {
        route: Route::Search,
        song: Box::new(WantedSong {
            source,
            title: "T".into(),
            artists: Vec::new(),
            album: None,
            album_artist: None,
            track_number: None,
            disc_number: None,
            date: None,
            isrc: None,
            duration: None,
            cover_url: None,
        }),
    }
}

fn link(item_url: &str, video_id: &str) -> Entry {
    wanted(SongSource::Link {
        item_url: item_url.into(),
        video_id: video_id.into(),
    })
}

#[test]
fn an_entry_is_known_by_the_spotify_track_id() {
    let entry = wanted(SongSource::Spotify {
        track_id: "4uLU6hMCjMI75M1A2tKUQC".into(),
    });
    assert_eq!(entry.key(), "4uLU6hMCjMI75M1A2tKUQC");
}

#[test]
fn a_youtube_entry_is_known_by_its_video_id_whichever_address_was_pasted() {
    for url in [
        "https://www.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://music.youtube.com/watch?v=dQw4w9WgXcQ",
        "https://youtu.be/dQw4w9WgXcQ",
    ] {
        assert_eq!(link(url, "dQw4w9WgXcQ").key(), "dQw4w9WgXcQ", "{url}");
    }
}

#[test]
fn an_entry_of_any_other_link_is_known_by_its_item_url() {
    assert_eq!(
        link("https://soundcloud.com/a/b", "").key(),
        "https://soundcloud.com/a/b"
    );
}

#[test]
fn a_delivered_entry_is_known_by_its_stored_key() {
    assert_eq!(Entry::Delivered("dQw4w9WgXcQ".into()).key(), "dQw4w9WgXcQ");
}

#[test]
fn an_entry_of_a_file_on_a_player_is_known_by_the_player_and_its_path_there() {
    let entry = wanted(SongSource::File {
        key: "U-1:Music/A/Al/one.mp3".into(),
    });
    assert_eq!(entry.key(), "U-1:Music/A/Al/one.mp3");
}
