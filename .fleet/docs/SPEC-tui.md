# Spec: `sdl`, one Rust TUI for a personal music library

`sdl` builds one music library from Spotify lists and pasted links, keeps every song as one file,
and copies or converts it out to players and folders. It is one pipeline: **Sources** bring music
in, the **Library** holds it and gains its genres, **Destinations** take it out. Rulings in
`.agents/AGENTS.md` bind this spec; where they conflict, AGENTS.md wins. Each feature is followed by
what it is not. Anything not listed is not built: it is a question for Yazid.

Before using any crate, binary or system tool named below, read its docs at the version in use
(docs.rs or the source under the cargo registry; `--help` and the README for binaries) and use the
calls named here. If a named call does not exist or does not do what this spec says, stop and
report it; do not substitute another crate or hand-write the capability.

## F1. One screen
- **Home screen**: three stage cards and nothing else, read left to right: **Sources**,
  **Library**, **Destinations**, with `━▶` between them. The cards fill the whole terminal: the
  three columns share the width 5 : 3 : 5 and take the full height above the footer. There is no
  fixed card size and no line is ever cut off: text wraps, and a card short of rows drops whole
  parts (below).
- **One card language.** Every card shows, in this order:
  1. its name in the border, and on the right of the border a short mark (Sources: `⚑ N` while
     songs are held; Library: `⠹ genres` while the genre worker has a song in hand; Destinations:
     `● <name>` for a plugged-in player, `✧ N` while N songs of the library wait for a genre);
  2. a large song total, and beside it the count in each state as a glyph and a number;
  3. one bar split by state, in the states' colours, the rest unfilled;
  4. what its worker is doing now (one line: the song in hand, or what a sync is reading), with
     the rate (`17/min`) and the time left (`◷ 3 m`) on the right;
  5. a rate graph of the last minutes;
  6. one line per source or destination: its kind glyph, its name, its total, a small bar, and a
     trailing mark;
  7. on its last row what the keys do here.
  A card short of rows drops parts whole in this order: 5, then 6, then 4. Parts 1 to 3 always
  show. When lines do not all fit, as many as fit are shown and the last row of the list says
  `… N more`.
- **The chosen card speaks.** Every card shows glyph and number (`✓ 2,053`). The chosen card adds
  the word beside each glyph (`✓ 2,053 downloaded`), wrapped when narrow, and shows the key before
  each action on its last row.
- **Sources card.** Total: the songs the ticked sources name. States: `✓` downloaded, `⚑` held,
  `✗` failed, `○` queued. Lines: Liked Songs `♥`, each ticked Spotify playlist `≣`, each saved
  link playlist `▶`, single links `⎘ Links`, a player last imported from `⇤`. A line's trailing
  mark is `⚑ N` when it has held songs, else `✓` when all its songs are downloaded, else nothing.
- **Library card.** Its border reads `Library · <name> ▾`. Total: the songs in the chosen library.
  States: `✦` has its genre, `✧` waiting for it, `⊘` asked and none found. It has no lines.
- **Destinations card.** The large total and bar are the chosen destination's: the songs its
  selection names, `✓` there, `○` still to copy. Under the bar, for a player: a storage meter
  (`▰▱`, used against size) and its free space. Lines: each known player (`●` plugged in, `○`
  not) and each folder (`▸`), with its format, the songs there, a small bar, and `○ N` to copy or
  the date of its last sync. The chosen destination is the line the keyboard is on; at start it
  is the plugged-in player, else the one last synced.
- **Glyphs**, one meaning each, the same on every card, listed in help: `✓` done at this stage,
  `○` still to do, `⚑` held for review, `✗` failed, `✦ ✧ ⊘` genre states, `◷` time left,
  `♥ ≣ ▶ ⎘ ⇤` kinds of source, `● ○ ▸` kinds of destination, `━▶` from, to.
- **State of a card**, told by its border as before: the chosen card is filled (`surface0`), has a
  heavy border and `›` before its name. The border's colour tells the state of any card: `yellow`
  for one that waits for the owner (Sources with held or failed songs; a double border when it is
  not the chosen one), `blue` while its worker runs, otherwise `lavender` when chosen and
  `surface2` when not.
- **The bar** is one small widget of our own (no crate draws a bar split into parts): it is given
  parts (a count and a colour each) and a total, gives every non-zero part at least one cell, and
  shares the remaining cells by size.
- **The large total** uses `tui-big-text` 0.8 when the card's inner height is 16 rows or more;
  otherwise it is bold text on the states' first line.
- **Rate and time left** are worked out by the screen from the snapshots it receives (F11): the
  songs finished in the last five minutes give the rate, and the songs still to do divided by
  that rate give the time left. The graph is songs finished per minute over the last minutes
  (`Sparkline`). Before anything has finished they are not shown.
- **Keys**: Left and Right (and Tab, Shift+Tab) choose a card; Up and Down choose a line in it.
  Enter opens the chosen card's form (Sources form, library chooser, Destinations form for the
  chosen line). `p` pastes links (F5). `r` opens Review (F8), filtered to the chosen source line
  when one is chosen. `l` opens the library chooser (F12). `g` asks for genres again (F6). `s`
  stops what the chosen card's worker is doing (F11). `a` opens the attention list. `e` asks to
  eject the chosen plugged-in player (F10). `i` installs missing tools (F13). `?` help. `q` and
  Ctrl-C quit.
- **Footer**: the keys valid right now. `?` opens help listing every key, every mouse action and
  the glyphs.
- **Popups** (centred, `tui-popup`; a popup keeps its position while it is open, even when its
  content gets shorter; long content scrolls with `tui-scrollview` and `tui-scrollbar`): forms,
  the paste box, the library chooser, review, attention list, confirmations, errors, help.
- **Forms** (one shared form module, modelled on Charm's Huh; every form uses it and has no
  bespoke popup). Fields:
  - *Text*: `tui-input`; paste supported; a plain message under the field when the value is not
    acceptable.
  - *Dropdown*: shows its current value; Enter, Space or a click opens the full option list.
  - *Radio group*: every option visible at once.
  - *Tick list*: a filter box above the list; typing filters (ranked with `nucleo-matcher`), Space
    ticks, a line always shows `5 of 34 ticked`; the list scrolls inside a fixed height.
  - *Toggle*.
  - *Folder field*: a text field plus a Browse action that opens `ratatui-explorer` to choose a
    folder.
  - *Buttons*: `Continue` (or `Start` on the last step) and `Cancel`, reachable by Tab and click.
    The button with the focus is filled (`base` on `lavender`); the same holds for the buttons
    of every other popup.
  - A summary line, and under it what is still missing when the form cannot continue. These
    lines and a field's message wrap; they are never cut off.
  - Keys: Tab and Shift+Tab move between fields; Up/Down move inside a field; Enter continues;
    Esc clears a non-empty filter, otherwise cancels. Fields are pre-filled from what was
    remembered. A field's options can change while the form is open (a device is plugged in, a
    list arrives).
- **Mouse** (`crossterm` mouse capture): a click chooses or activates what is under it (card,
  line, field, option, button, attention item, footer key); the wheel scrolls the list under it.
  Each drawn element records its `Rect`; a click is tested against those. Every mouse action has
  a keyboard equivalent.
- **Motion** (`tachyonfx`): popups fade in and out (150 ms at most); a card flashes once when its
  worker finishes what it was asked to do. Input is handled immediately while an effect plays.
  Config `animations = false` turns effects off.
- **Attention list** (`a`): the held (yellow) and failed (red) songs of the chosen library, read
  from the store: title, artist and a plain reason that wraps.
- **Errors**: a popup saying what went wrong and what to do, in plain words. Never a raw library
  error alone.
- **Confirmations**: before quitting while a sync out, an eject or a tools install runs, and
  before ejecting a device (F10: this one answers itself after 30 seconds). Quitting otherwise
  needs none. A question's two answers are buttons: Left, Right and Tab move the focus between
  them, Enter presses the focused one, and `y` and `n` answer directly. The focus starts on the
  answer that does no damage.
- **Colour** (`catppuccin` 2.9.1, feature `ratatui`, flavour Mocha, background painted with
  `base`), roles defined once in the `theme` module: headings and panel titles `mauve` bold; body
  `text`; secondary `subtext0`; emphasis (numbers, selection marker, key names) `peach`; borders
  `surface2`, the focused field or popup `lavender`; the focused button `base` on `lavender`;
  the chosen card's and the selected row's background `surface0`; running and waiting-for-genre
  `blue`, done `green`, attention / held `yellow`, failed `red` (failures only), skipped and
  none-found `overlay1`, the storage meter `mauve`, the unfilled bar `surface1`. A non-empty
  `NO_COLOR` disables colours, background and effects.
- **Size**: the three cards sit side by side when the terminal is at least 100 columns wide and
  16 rows high above the footer. Narrower or shorter, they stack top to bottom with `▼` between
  them, sharing the height. When each stacked card would have fewer than 4 rows, the screen shows
  one line per stage: its name, its total, its bar, and the one mark that matters (Sources: held
  and failed; Library: `✧ N`; Destinations: the chosen destination).
- **Not:** no tabs, no per-song table, no log pane, no theme setting, no command mode, no
  mouse-only action, no effect that blocks or delays input, no Review card, no card per function,
  no `h j k l` movement (`l` is the library key), no "last run" sentence.

## F2. Drawing
- The screen is drawn only after something changed: a key, mouse or paste event, a new snapshot
  (F11), a pipeline event, or an animation frame. All queued changes are applied before one draw.
- Timers exist only while needed: an animation timer (about 30 frames a second) while a
  `tachyonfx` effect is running; a spinner timer (100 ms) while downloads, a sources sync or a
  sync out runs, or a form is busy; a countdown timer (once a second) while the eject question is
  the top popup (F10). With none of these the loop waits on input and snapshots alone and no
  timer exists. One pure function decides the next wake from the app state and is unit-tested
  (idle → none).
- The genre worker starts no timer: its mark in the Library card's border and its line change
  when a snapshot arrives, once per song.
- Bars, counts, rates and graphs change only when a snapshot arrives.
- **Not:** no fixed polling tick, no redraw while idle, no spinner timer for the genre worker.

## F3. Intake: one way into the library
- Every song enters as **Opus from YouTube Music**. Input is a *wanted song*: title, artists,
  album, album artist, track and disc numbers, date, ISRC, duration, cover URL, as far as the
  source knows them. Sources: a Spotify listing entry (F4) or a link item (F5).
- Intake is a job of the download stage (F11): it is given one claimed song and the way to get it
  (its *route*: search, a given link as Opus, or a given link's own audio), and returns the
  song's outcome. It never reads or writes the store.
- Steps: a file is already at the song's place (F7) → outcome *landed* with that file → otherwise
  another library has it at the same place (F12) → copy that file → otherwise match (below) →
  download to a temp file → tag the temp file with the wanted song's own fields, its cover and
  its song ID (F6) → land it in the library (F7) → outcome *landed* (its path, its format,
  whether it has a cover). A file enters the library only when complete: its audio, the source's
  tags and its cover. No step asks MusicBrainz.
- **Outcomes**: *landed*; *held* (no candidate passed: the candidates found and the reason);
  *failed* (a plain reason). A failure that would repeat for every song (a missing tool) is not
  an outcome: it stops the download stage with an error (F11).
- **One file per place, never replaced.** Landing uses `tempfile`'s `persist_noclobber`, which
  fails instead of replacing an existing file; when the place was taken meanwhile, the outcome is
  *landed* with the file that is there, and the temp file is removed. This holds in the library.
  On a destination the drive may be FAT32, where macOS refuses that call (measured: os error 45);
  there a file is renamed into place only after checking the place is free, and only one sync
  out writes to a given destination at a time.
- **Match** (`sdl-youtube`): `innertube-rs` 0.12 `Innertube::search_music(query,
  Some(MusicSearchFilter::Songs))`, one client for the life of the download stage. Query the ISRC
  first when there is one; if nothing passes, query `<first artist> <title>`. Among the first 5
  songs a candidate *passes* when its duration is within 3 s, its title matches and at least one
  artist matches. Text is compared lower-cased, without punctuation and without bracketed parts
  naming a feature or version (`feat`, `ft`, `with`, `remaster`, `version`, `edit`); titles match
  when `strsim::jaro_winkler` ≥ 0.9 or the shorter is a whole-word prefix of the longer; artists
  match only at `jaro_winkler` ≥ 0.9; empty text matches nothing. Score = title similarity + best
  artist similarity + 0.5 when the albums match. The best passing candidate is used.
- **Held, never guessed**: when no candidate passes, the song is not downloaded. Its outcome is
  *held* with the candidates found (up to 5: video ID, title, artists, album, duration) and the
  reason. A search that fails (network) is *failed*, not held.
- **A YouTube Music link item (`music.youtube.com`) is its own source**: no matching; it downloads
  directly. Every other link item, plain YouTube included, goes through matching.
- **Download** (`sdl-youtube`): the `yt-dlp` binary through the process runner (H1):
  `-f bestaudio[acodec=opus]/bestaudio -x --no-playlist --no-progress
  -o <temp dir>/audio.%(ext)s -- <url>`, with no `--audio-format`, so nothing is ever re-encoded; a
  match's URL is `https://music.youtube.com/watch?v=<video_id>`. An Opus stream is kept as it is.
  When a song has no Opus stream, the best stream is kept as served (usually M4A): fidelity comes
  before a uniform file type. Each download has its own temp directory (`tempfile`) inside
  `<music_root>/.sdl-tmp/`; the result is the single audio file left in it, and its extension is
  its real type. The directory is removed on success, failure or cancel; `.sdl-tmp` is removed
  when no download is in hand.
- **The link's own audio** (only when chosen in review, F8): `-f bestaudio -x` with no
  `--audio-format`, so the audio is kept as served. Opus, MP3 and M4A files enter as they are; any
  other type is converted to Opus with the converter (F9).
- `ErrorKind::NotFound` on spawn becomes "yt-dlp was not found on PATH"; a non-zero exit reports
  the last `ERROR:` line of stderr.
- **Not:** no format choice at download, no re-encoding inside the library, no yt-dlp search, no
  plain-YouTube search fallback, no fingerprinting, no paid or ripped sources, no cookies, not the
  `yt-dlp` wrapper crate, no store access from intake.

## F4. Sources
- A **source** is anything that names songs for a library. One question is asked of every
  source, "what do you list", and one module (*sources sync*) asks it of each ticked source and
  hands the listing to the store (F14). There are three kinds of answer:
  - **Spotify**: Liked Songs, and each playlist the user owns.
  - **Link** (F5): a saved link playlist; the single links pasted so far.
  - **Player**: files copied in from a plugged-in player (below).
- **Sources form** (Enter on the Sources card): sign in if needed (when the browser is needed, a
  popup first says "Sync opens your browser to sign in" with Continue and Cancel) → one step: a
  tick list of Liked Songs, each playlist the user owns and each saved link playlist, with song
  counts; **Import from** (dropdown: None, then each mounted player) and, when a player is
  chosen, **Folders** (tick list of its top-level folders) → Start. Liked Songs is ticked the
  first time; after that the ticks are remembered.
- **Start** saves the ticks, then lists each ticked source in turn. A listing that completes is
  handed to the store whole; one that fails changes nothing for that source. New songs become
  wanted and the download stage starts taking them (F11). The Sources card shows what is being
  read (`Listing Liked Songs`). A link playlist is asked only for items it has not delivered
  before (F5).
- **Sign-in is remembered.** `rspotify` 0.16 `AuthCodePkceSpotify`, scopes `user-library-read` and
  `playlist-read-private`, redirect `http://127.0.0.1:9900/`. The refresh token is kept in the
  macOS Keychain with the `keyring` crate (service `sdl`, account `spotify`) and nowhere else. The
  crate is keyring 4.2 with its default `v1` feature, which selects the real macOS Keychain store
  (`apple-native-keyring-store`); there is no mock store in this build. When the form opens: a
  stored refresh token is exchanged for an access token with rspotify's refresh call, and the new
  refresh token Spotify returns replaces the stored one (when the response carries none, the
  stored one is kept). With no stored token, or when the refresh is refused, the browser sign-in
  runs: `get_authorize_url` opened with the `open` crate; the code arrives on our own
  `tokio::net::TcpListener` on `127.0.0.1:9900`, which keeps accepting until a request carries
  `code=`, answers with a short "you can close this tab" page and is always dropped afterwards;
  `parse_response_code`, then `request_token`. A redirect carrying `error=` ends sign-in as failed
  with that reason. A Keychain read or write that fails never blocks a sync: the browser sign-in
  is used and the reason is shown once.
- Listing: `current_user_playlists` (owner = `me()`), Liked Songs count from the first
  `current_user_saved_tracks` page, songs with rspotify's paginators at 50 per page. Local files,
  episodes and removed songs are left out. Entries that cannot be read as songs are counted, and
  the error popup after the sync says `N entries could not be read`.
- After a source is listed, its playlist file is written (F7).
- A 429 ends the sources sync; the popup shows the wait from `Retry-After` (seconds or an HTTP
  date, `httpdate`), or "wait unknown". Sources already listed keep their listing. A 403 shows
  Spotify's reason.
- **Import from a player**: the files under the ticked folders are copied into the chosen
  library as F10's "from a player" rule says, then the library is reconciled (F14) so each file
  has a row. The Sources card then has a line `⇤ <player>` with the number of songs brought in.
- **Not:** no client secret, no token in any file, no retry layer, no followed or public
  playlists, no per-song Spotify calls, no deleting of songs, no sign-out function (access is
  revoked from the Spotify account page), no "N new of M" step before Start, no "For me" toggle
  (F12).

## F5. Links
- **Paste box** (`p`, at any time, also while downloads run): one field taking any number of
  links separated by spaces, line breaks or commas (a pasted line break is kept as a separator).
  Each must be an `http` or `https` link that is not a Spotify link; the field's message names
  the link that is not. A link given twice is taken once. Enter adds them and closes the box.
- Each link is read in turn with `yt-dlp --dump-single-json --flat-playlist -- <url>`:
  - a **playlist** link becomes a source of its own, saved, ticked, named after the playlist, and
    is listed again at every sources sync;
  - a **single** link's song joins the one `Links` source of the library.
  A link that cannot be read is named in an error popup and the others go on.
- A flat listing can lack fields, so each **new** item's own metadata is read with
  `yt-dlp --dump-single-json --no-playlist -- <item url>` and becomes a wanted song: title =
  `track`, else `title`; artist = `artist`, else `uploader`; `album`; `duration`; cover = the
  best JPEG or PNG in `thumbnails`, else `thumbnail` (the tag library cannot store WebP). An item
  the source has delivered before is not read again: it is listed by its key alone. An entry the
  site reports as unavailable (private or removed) is left out of the listing and named in the
  error popup.
- The songs become wanted and the download stage takes them at once. The `Links` line and each
  link playlist's line show their songs as queued, done or held like any other source's.
- YouTube Music items download directly; every other item goes through matching and is held for
  review when nothing passes (F3).
- Each playlist link also writes its own playlist file, named after it (F7).
- **Not:** no Spotify links (they are F4), no format field, no confirmation step, no list of
  individual links on the home screen.

## F6. Genre, totals and tags (`sdl-library`)
- `musicbrainz_rs` 0.14 (features `async`, `rate_limit`, `rustls`), one process-wide client,
  User-Agent `sdl/<version> ( <repo URL> )`, the contact MusicBrainz requires. Its addresses are
  tried IPv4 first and IPv6 after: the client's `ureq` agent is built with `Agent::with_parts` and
  a resolver that wraps ureq's `DefaultResolver` and puts the IPv4 addresses in front.
- **At landing** (F3): `lofty` 0.25, the temp file is tagged before it lands: title, artists,
  album, album artist, track number, disc number, date, ISRC, the song ID (below), and the cover
  (fetched with `reqwest`, giving up after 20 seconds) as the front cover. A cover that cannot be
  downloaded leaves the song without a cover and the song still completes. A failed tag write
  fails the song.
- **Song ID tag**: every file `sdl` tags carries its song's ID from the store (F14) in a custom
  tag named `SDL_ID`: a Vorbis comment `SDL_ID` in Opus, the freeform atom
  `----:com.apple.iTunes:SDL_ID` in M4A, a `TXXX` frame with the description `SDL_ID` in MP3. It
  is written at landing and whenever the genre job rewrites a file, and read when a library is
  reconciled. Files `sdl` has not tagged have none and are recognised by their place.
- **Genre stage** (F11): one job at a time takes a song that is downloaded and waiting for its
  genre, and:
  - asks MusicBrainz: recording search `isrc:<code>`, a recording lookup, and one release lookup
    per release ID while the app runs. Genre = the recording's top genre, else its release
    group's, else its first artist's. Track total and disc total from the release whose title
    matches the album;
  - adds genre, track total, disc total and the song ID to the song's file in the library: read
    into memory, tagged with `lofty`, and written back whole with H2's atomic write, so a crash
    leaves the old file or the new one. No other tag, the cover and the audio are not changed;
  - returns its outcome: *found* (a genre was written); *none* (MusicBrainz answered without a
    genre, or the song has no ISRC to ask with: what it did give is written); *file gone* (the
    file is no longer in the library); *try later* (the request or the write failed).
  After *try later* the song is released and the stage waits 60 seconds before taking another.
- **Asking again** (`g`): every song of the chosen library that was asked with none found waits
  again, and the genre stage takes them in turn.
- The genre stage starts with the app and ends with it; nothing outlasts the app.
- **Not:** no Last.fm, no Spotify genre, no lyrics, no ReplayGain; no MusicBrainz call inside
  intake; no parallel lookups; no retry limit; the song ID is not written into files `sdl` does
  not otherwise rewrite.

## F7. Library layout and playlists (`sdl-core` path rules, `sdl-library` playlist files)
- A song lives at `<library folder>/<Album artist>/<Album>/<Title>.<ext>`: one file however many
  sources name it. Album artist falls back to the first artist; a song with no album goes in
  `Singles`. Names come from the wanted song's own fields (Spotify's, or the link's), never from
  MusicBrainz.
- Every path component is made FAT-safe (`sanitize-filename`), has leading dots stripped, is capped
  at 150 bytes on a character boundary (Disco reads each playlist line into a 700-byte buffer), and
  falls back to the Spotify or video ID when it would be empty.
- **The library** is every `.opus`, `.mp3` and `.m4a` file under the library's folder at any depth,
  skipping any file or folder whose name starts with a dot and not following symbolic links. The
  files are the truth for what is in the library; the store's rows are brought in line with them
  (F14).
- A song's **place** is its path under the library folder without the extension. A song is
  **present** when a file with its stem exists at that place with extension `.opus`, `.mp3` or
  `.m4a`. Two places that differ only in letter case are the same place.
- A **playlist** is a pointer file `<library folder>/<List name>.m3u8` (Liked Songs:
  `Liked Songs`): UTF-8, no BOM, `#EXTM3U`, `#PLAYLIST:<name>`, then one line per song in the
  source's order, as a path relative to the playlist file with forward slashes. Every song of the
  source is written at its place whether or not its file exists yet; an existing file's real
  extension is used, otherwise `.opus`. A playlist file is rewritten whenever its source is
  listed, and a song's line is corrected when the song lands with another extension. Two sources
  never share a file: when a source's file name is already taken by another source, compared with
  case ignored, it is written as `<List name> (<source ID>).m3u8`. The store remembers each
  source's file name. The single-links source has no playlist file. Disco skips a line it cannot
  resolve and imports the rest (`ui/musicdb.c` in
  `/Users/worf/Enterprise/engineering/Snowsky-DAC/disco-v3.6.1/src`).
- **Not:** no folders per source or per playlist, no duplicate copies, no playlist formats other
  than `.m3u8`, no editing of playlists in the app.

## F8. Review
- A held song stays in the store until it is decided: the wanted song, the sources that name it,
  its candidates and the reason. A song is identified by its Spotify track ID; a YouTube or
  YouTube Music item by its video ID (so the same video pasted with either address is one song);
  any other link item by its item URL. A held song, and a song marked "never", is never searched
  again.
- `r` opens Review from anywhere: a filterable list of the chosen library's held songs (only the
  chosen source's when a source line is chosen), each with its source's glyph → Enter on a song
  shows what was wanted (title, artists, album, duration) and a radio group of choices: each
  candidate (title · artists · album · duration, with the parts that differ in `yellow`), **Use
  the link's own audio** (only for a song that came from a link), **Paste a link** (a text field;
  the pasted link's audio is used with the wanted song's tags), **Leave for later**, **Never
  download**. `o` opens the focused candidate in the browser (`open`). → `Apply N chosen` hands
  the choices to the store (F14): a song given a candidate, its own audio or a pasted link is
  wanted again with that route and the download stage takes it; a "never" song leaves the store
  and its key is remembered for that library.
- Review has no run and no progress of its own: the chosen songs show in Sources as queued.
- **Not:** no automatic pick, no in-app audio preview, no editing of tags, no re-search button,
  no Review card.

## F9. Converter (`sdl-library`)
- One module, used by F3 and F10: the `ffmpeg` binary through the process runner (H1), audio
  only, sample rate kept, written to a temp file and renamed when complete, then tags (and the
  cover, when kept) copied from the source with `lofty`. Presets, each confirmed in ffmpeg's
  docs: MP3 `-c:a libmp3lame -q:a 2` (High, about 190 kbps) / `-q:a 4` (Medium, about 165) /
  `-q:a 6` (Small, about 115); M4A `-c:a aac -b:a 192k` / `160k` / `128k`; Opus
  `-c:a libopus -b:a 160k`. A file already in the target format is copied as is.
  `ErrorKind::NotFound` becomes "ffmpeg was not found on PATH". Conversions run
  `std::thread::available_parallelism()` at a time.
- **Not:** no Convert function of its own (a folder is a destination, F10); never changes or
  deletes the library; no other codecs or quality values; no sample-rate or channel options; no
  cover resizing; no ffmpeg library bindings.

## F10. Destinations (`sdl-devices`)
- A **destination** is a place music goes out to: a **player** (a mounted external or removable
  volume) or a **folder**. Both go through one plan and one copy job; they differ only where this
  section says so.
- **Destinations form** (Enter on the Destinations card, opened on the chosen line):
  **Destination** (radio group: every mounted player with its free space, then the not-mounted
  ones, then each remembered folder, then **New folder…**, which shows a folder field with the
  default `~/Music-converted`; "No device found. Plug one in." is shown above the folders when no
  player is there), **What** (a tick list of Whole library and each playlist of the chosen
  library), **Format** (dropdown As is / MP3 / M4A), **Quality** (High / Medium / Small, each
  with its approximate bitrate) and **Keep cover art** (both shown only when converting). A note
  says playlists are written as `.m3u8` files, which a player must support, and that a Disc shows
  a changed playlist as a new numbered copy beside the old one; for a player it also says that
  every sync ends with a clean-up that also empties the device's Trash. The choices are
  remembered per destination → summary `N files, about X GB to copy · M already there · Y GB free
  on <device>`; when there is not enough room it says so in plain words and Start is unavailable;
  a folder inside `music_root` is refused in plain words → Start → for a player, clean-up at the
  end, and when the sync completed, "Eject <device>?".
- Players: every entry of `/Volumes` asked with `diskutil info -plist <mount point>` (H1), parsed
  with `plist` and `serde`; kept when external or removable. A mounted disk image is listed with
  "(disk image)" after its name. Free space is `APFSContainerFree` when the volume has it,
  otherwise `FreeSpace`; the size for the storage meter is the volume's total size from the same
  output (confirm the key in real output). A player is identified by its volume UUID, falling
  back to its name; a folder by its path. The pipeline watches `/Volumes` for the life of the app
  (`notify`, non-recursive), so the Destinations card shows a player as plugged in or not; `r` in
  the form looks again by hand.
- **To a destination**: each song the selection names (H3) is written when not present there in
  any format: to `<player>/Music/<same relative path>` on a player, to `<folder>/<same relative
  path>` in a folder; copied to a `*.part` name and renamed, or converted first (F9) when a
  format is chosen and the file is not already in it. Size shown is exact for copies and
  estimated for conversions (duration × the preset's bitrate). Then each ticked playlist is
  written to the same root, listing only songs present there, with the extension each has there.
- **What a destination holds is recorded** in the store (F14) after each sync and each time the
  form plans against it, with the time, so its line has numbers while a player is unplugged.
- **From a player** (the import of F4): `.opus`, `.mp3` and `.m4a` files under the ticked folders
  are copied as they are into the library at the place their tags give (F7); a file without a
  title or artist tag goes to `<library folder>/Unsorted/<its relative path>`. Files present in
  the library are skipped.
- Names starting with a dot are never copied, in either direction. A write that fails because the
  destination is full or gone ends the sync with a plain message; the files already complete
  stay.
- Stopping a sync out is cooperative: the file in hand is finished, then it stops; a player stays
  mounted.
- Clean-up (players only): runs as the last step of every sync to or import from a player,
  whether it completed, was stopped or failed, as long as the device is still mounted; no
  question is asked. It removes `.Spotlight-V100`, `.Trashes`, `.fseventsd` and `.TemporaryItems`
  from the device root and every `.DS_Store`; removes a `._X` file only when `sdl` created the
  file or folder `X` in this sync and the `._X` file starts with the AppleDouble signature (bytes
  `00 05 16 07`). A clean-up that fails is reported in an error popup and does not change the
  sync's own result.
- Eject: after a completed sync to a player and its clean-up, and on `e`, the question "Eject
  <device>?" shows a countdown from 30 seconds and ejects when it reaches zero; Eject answers at
  once, Keep mounted cancels. Eject is `diskutil unmount <mount point>` and nothing else. A
  stopped or failed sync asks nothing. The countdown redraws once a second while the question is
  on screen (F2). When another popup covers the question, the countdown starts again from 30
  seconds once the question is back on top.
- Same drive: clean-up and eject act only when the volume at the mount point is still the player
  the sync used, checked inside `sdl-devices` by asking `diskutil info -plist <mount point>` and
  comparing the player's identity. When the place is gone or another volume is mounted there,
  clean-up does nothing; eject unmounts only the same volume and otherwise counts as done.
- Not-mounted players: the Destination list also shows external or removable volumes that are
  plugged in but not mounted, each with "(not mounted)" after its name, found with
  `diskutil list -plist external` (partitions that hold no user file system, such as EFI, are
  left out). Choosing one and continuing mounts it with `diskutil mount <device identifier>`; a
  mount that fails shows `diskutil`'s own words and the form stays open. Nothing is mounted by
  moving through the list or by opening the form.
- When a destination was last synced from a different library, the form's note says that the two
  libraries' songs will be merged there.
- **Not:** not a two-way merge, never deletes a song on either side, removes nothing from a
  player except the macOS items named in clean-up, does not format anything, no folder-per-playlist
  arrangement, no import of playlists from a player, no rclone, no DiskArbitration, no clean-up or
  eject for a folder, no library level on a destination.

## F11. The pipeline (`sdl-tasks`)
- **The runner** opens the store, runs the stages, and is the only thing the screen talks to. The
  screen holds a handle made of three ends: a sender of **commands**, a receiver of **events**,
  and a `tokio::sync::watch` receiver of the **snapshot**. These types are defined in `sdl-core`,
  so the screen does not depend on `sdl-tasks`.
- **Commands**: open the Sources form (sign in, send the lists); start a sources sync with the
  ticks and the import choice; add links; apply review choices; pause and resume downloads; ask
  for genres again; choose a library; make a library; the Destinations form's conversation
  (offers for devices, playlists and folders; an answer that asks for a plan; go; cancel); stop
  the sync out; eject; install tools; quit.
- **Events** are only what a snapshot cannot carry: sign-in progress, the lists and other offers
  a form asked for, a plan, an error or a problem to show, a rate limit, and "the sync to
  <player> completed" (which asks the eject question).
- **The snapshot** is one value holding everything the home screen shows for the chosen library:
  the libraries and their song totals; for Sources its total, its counts by state, its lines, and
  what its worker is doing; the same for Library; for Destinations its lines (kind, name, plugged
  in or not, format, songs there, songs to copy, free space and size, last sync, last scan) and
  the count of songs waiting for a genre; whether downloads are paused; and the missing tools
  (F13). The counts come from the store (F14); what the workers are doing is kept in memory. The
  runner publishes a new snapshot after every change, with at most one being worked out at a
  time: changes that arrive meanwhile cause one more.
- **The stage loop**: one loop, used for every stage. It is given a queue, a job and a number: it
  claims up to that many items from the queue, runs the job on each, settles each outcome back to
  the queue, and claims again; when the queue is empty it waits until told there is more. It has
  two ways to stop: *abort* drops the jobs in hand and releases their items; *drain* lets the
  jobs in hand finish and claims no more. A job can also end with an error that stops the stage:
  no further item is claimed, the items in hand are released, and the error is shown.
  Three queues exist: the store's download stage, the store's genre stage, and a destination's
  plan (the list of files a sync out will write).
- **Download stage**: queue = wanted songs named by a ticked source, and decided songs, oldest
  first; job = intake (F3); `download_jobs` at a time. It is **paused when the app starts** and
  whenever the owner stops it (`s` on Sources, *abort*): songs in hand go back to wanted. It runs
  when a sources sync starts, links are added, review choices are applied, or the owner resumes
  it (`s` again). Settling: *landed* → the song is downloaded and waits for its genre; *held* →
  held with its candidates; *failed* → failed with its reason. Failed songs are wanted again at
  the next listing that names them.
- **Genre stage**: queue = downloaded songs waiting for a genre, oldest first; job = F6; one at a
  time; runs for the life of the app.
- **Sync out**: queue = the plan's files; job = copy or convert one file (F10);
  `available_parallelism()` at a time; `s` on Destinations stops it (*drain*). One sync out per
  destination at a time. Settling a file records the song at the destination.
- **Start of the app**: the runner imports the old settings files once (F14), then reconciles
  every library with its files on a blocking thread (F14), then publishes the first snapshot.
  The screen is usable meanwhile and shows what the store already knows.
- Only one copy of `sdl` runs at a time: at start it takes a lock on `~/.config/sdl/lock` (the
  standard library's file lock); a second copy prints `sdl is already running` and exits before
  touching the terminal.
- **Leaving**: quitting while a sync out runs waits for the file in hand; quitting while an eject
  or a tools install is in progress asks first and waits for it. Downloads in hand are aborted
  and their songs stay wanted. A hang-up or terminate signal takes the same path, so no tool is
  left running.
- Nothing outlasts the app: every stage is aborted when the runner is dropped, and it starts no
  outside tool that survives it (H1).
- **Not:** no resume of half-finished files, no history of runs, no "last run" line, no download
  that starts by itself when the app starts, no pacing of downloads beyond `download_jobs`
  (adaptive pacing is ruled, 2026-11-23, and not designed: its home is the stage loop's number),
  no event that repeats what the snapshot says.

## F12. Libraries
- A **library** is a named folder directly under `music_root`: `<music_root>/<Library>/`. It holds
  its own songs in the F7 layout and its own playlist files; wherever this spec says "the
  library", read the chosen library's folder. One library is the owner's own, named by the config
  key `my_library` (default `Me`). The others are created by name in the app, one per person the
  owner downloads for. The libraries are the folders directly under `music_root` whose names do
  not start with a dot; the owner's own always exists.
- **One library is chosen for the whole screen.** `l` (or Enter on the Library card) opens the
  chooser: each library with its song total, the chosen one marked, and **New library…**, which
  shows a text field for its name (made FAT-safe as in F7; an existing name is refused in plain
  words under the field). The choice is remembered in the store. Everything on the home screen
  belongs to the chosen library, and every command acts on it: a sources sync and pasted links
  add to it, Review lists its held songs, the genre counts are its own, a sync out sends it.
- Each library has its own sources, ticks, held songs and "never" marks. The stages work through
  every library's songs, whichever is chosen.
- **A song another library already has is copied, not downloaded again**: when the wanted song is
  present at the same place in another library, that file is copied (`std::fs::copy`, which clones
  on APFS and so takes no extra space) to a temp file and landed as in F3.
- On a destination, songs are written with no library level: a destination holds one person's
  music. The store records which library each destination was last synced from (F10's note).
- **Not:** no "For me" toggle, no Library field in any form, no moving or copying of songs
  between libraries by hand, no deleting or renaming of libraries in the app, no merged view
  across libraries, no per-library settings.

## F13. Tools check
- At start the pipeline looks on `PATH` (`which`) for the three tools it runs: `yt-dlp`, `ffmpeg`
  and `deno`, and puts the missing ones in the snapshot. When any is missing, the first rows of
  the home screen name them, wrapped, and offer `i`, which runs `mise install` for the missing
  ones (`yt-dlp`, `conda:ffmpeg`, `deno`) and checks again.
- The rows then say how it ended: nothing when all are found; that they were installed but are
  not on `PATH` yet, with how to start the app so they are (`mise run tui`); or what mise said when
  it failed.
- **Not:** no download or update of tools by the app itself, no change to any mise config, no
  check while a stage has a job in hand.

## F14. The store (`sdl-store`)
- **One SQLite file**, `~/.config/sdl/sdl.db`, through `rusqlite` 0.43 with the feature `bundled`
  (SQLite's source compiled in: the one linked C library, ruled 2026-11-24) and
  `rusqlite_migration` 2.9 for the schema's versions (`Migrations`, `M::up`, `to_latest`). At
  open: `journal_mode=WAL`, `synchronous=FULL`, `fullfsync=ON`, `checkpoint_fullfsync=ON`,
  `foreign_keys=ON`. `open_in_memory` gives the same store with no file, for tests.
- **Its interface is what happens to a song**, not its tables. The tables, and every rule about a
  song's state, are private to the crate. One connection, owned by the store behind a lock. The
  runner is the only caller. A single small commit (claim, settle, release, decide) is called
  directly from a task, as the settings files were written before; a listing, a reconcile, the
  import and a snapshot run on a blocking thread.
- **A song** is one row per library and place (F7; letter case ignored). It has a song ID (a
  random UUID from the `uuid` crate, minted by the store), the wanted song's fields, the keys it
  is known by (F8's identity: more than one source can give the same song different keys), the
  sources that name it and its position in each, a state, and when downloaded its file's path,
  format, size and date, and its genre state.
- **States**: *wanted*, *held* (with candidates and a reason), *failed* (with a reason),
  *downloaded*. A downloaded song's genre state is *waiting*, *has*, or *none found*. "Never" is
  not a state: it is a remembered key per library, and a song marked never has no row.
- **The calls:**
  - **A listing arrives** (library, the source's ID, kind and name, its entries in order; an
    entry is a wanted song, or only the key of a song the source delivered before). For each
    entry: a key marked never is left out; a song known by that key, else one at the same place,
    is the same song (the key is added to it); otherwise a new *wanted* row. The source's songs
    and their order become exactly this listing: a song the source no longer lists is dropped
    from it, and a song that is then named by no source and is not downloaded leaves the store.
    *Failed* songs the listing names become *wanted* again. The source is saved with the time.
    Answers how many songs the source names and how many became wanted.
  - **Sources**: save which sources are ticked; list a library's sources with their file names
    for playlists (F7); the keys a source has delivered (for F5); a source's songs in order with
    each one's place and, when downloaded, its real extension (for writing its playlist file).
  - **Claim** (a stage, how many): gives that many songs for the download stage (*wanted*, named
    by a ticked source or decided in review, oldest first, each with its route) or the genre
    stage (*downloaded* and *waiting*, oldest first), and marks them in hand. A song in hand is
    not given again. What is in hand is kept in memory only: after a restart nothing is in hand.
  - **Release** (a song): no longer in hand, state unchanged.
  - **Settle** (a song, its outcome): one commit, and the song is no longer in hand. Download
    outcomes: *landed* (path, format, cover or not) → *downloaded*, genre *waiting*; *held*
    (candidates, reason) → *held*; *failed* (reason) → *failed*. Genre outcomes: *found* → genre
    *has*; *none* → genre *none found*; *file gone* → as reconcile treats a missing file.
  - **Decide** (a held song, the choice): a candidate, the link's own audio or a pasted link →
    *wanted* with that route; later → unchanged; never → the row leaves and its keys are
    remembered as never for that library.
  - **Ask for genres again** (library): every *none found* song is *waiting* again.
  - **Reconcile** (library, the files seen: each with its path, size and date, and for a file the
    store does not know with that size and date, its tags: song ID, title, artists, album,
    whether it has a genre). The store first answers which paths, sizes and dates it knows, so
    the caller reads tags only for new or changed files. Then, for each file: a row with that
    song ID follows the file to its path; else a *downloaded* row at that path is refreshed; else
    a *wanted*, *held* or *failed* row at that place becomes *downloaded*; else a new
    *downloaded* row is made from its tags, named by no source. A changed or new file's genre
    state is *has* when it has a genre tag, else *waiting* (a song already *none found* stays
    so). A *downloaded* row whose file was not seen becomes *wanted* when a source names it, and
    leaves the store otherwise.
  - **Destinations**: remember a destination (its identity, kind, name and the form's choices)
    and the library last synced to it; record the songs it holds, with the time; forget nothing.
  - **Review and attention**: a library's held songs with their candidates, reasons and sources
    (optionally one source's); its held and failed songs with reasons.
  - **Settings**: the chosen library.
  - **Snapshot** (library): the counts F11's snapshot needs, in one read.
- **One-time import**: when `state.toml`, `review.toml` or `pending_enrichment.toml` exist beside
  the store, they are read (`serde` + `toml`) into it through the calls above (ticked lists as
  ticked sources; "never" songs as never keys; remembered devices and the Convert choice as
  destinations; held songs with their candidates and sources; queued songs' genre states) and
  each file is then renamed to `<name>.imported`. A file that cannot be read stops the app with a
  plain error naming it, and nothing is renamed.
- **Not:** no trait over the store and no mock of it, no second writer, no table reached from
  outside the crate, no stored path for a song that is not downloaded (its place is worked out,
  F7), no record of what was in hand, no history of changes, no content-addressed storage of
  audio, no deleting of any music file.

## Shared helpers
One pathway per behaviour. Each helper below is the only place its behaviour is written.

- **H1. Process runner** (`sdl-core::process`): one function runs an outside tool and returns what
  it printed. `tokio::process::Command` with stdin closed, output piped, `.process_group(0)` and
  `.kill_on_drop(true)`, plus a guard that kills the whole group (`rustix`) when the run is dropped,
  so a stopped job leaves no helper behind. One error type: the tool was not found (naming it), it
  failed (the last `ERROR:` line of stderr, else the last non-empty line of stderr, else the last
  non-empty line of stdout, which is where `diskutil` writes its reason, else the exit code), or
  an I/O error. Used for `yt-dlp`, `ffmpeg`, `diskutil` and `mise`.
- **H2. Landing** (`sdl-core::landing`): one function puts a finished temp file at its place and
  never replaces a file. Two modes: the library (`tempfile`'s `persist_noclobber`) and a
  destination (check the place is free, then rename: FAT32 refuses the first, os error 45). Both
  answer "written" or "already there"; "already there" is never an error. One function writes a
  small file whole (`tempfile`: a temp file in the same folder, synced, then renamed over the
  place; a failed write leaves no temp file), used for every playlist file and a song file
  rewritten with its genre and totals (F6).
- **H3. Selection** (`sdl-library::selection`): one function turns "Whole library and these
  playlists" into the library's files, each once: the whole library first (F7, walked with
  `walkdir` at any depth, dot names skipped, links not followed), then each ticked playlist's songs
  in list order. A playlist line counts when it is three plain path components, none starting with
  a dot, and a file with its stem exists in any format. Used by every destination's plan, which
  scans on a blocking thread.
- **H4. Stage loop** (`sdl-tasks`): F11's one loop for downloads, genres and sync out. It replaces
  the run driver of 2026-11-22.
- **H5. Converter result** (`sdl-library::converter`): `convert_file` runs `ffmpeg` through H1 and
  lands through H2. Its result is typed: written, already there, the destination is full, or this
  file failed (with the reason); a missing `ffmpeg` is its own error. "Full" is recognised in this
  one place (the I/O error kind, or ffmpeg's "No space left on device").
- **H6. Sources** (`sdl-tasks`): F4's one question with its three answers, and sources sync.

## Config: `~/.config/sdl/config.toml`
`client_id`, `music_root` (default `~/Music`, `~` expanded), `my_library` (default `Me`),
`download_jobs` (default 4, 0 is an error), `animations` (default true). Unknown keys are ignored. A
missing or malformed file is a plain error naming the path, printed before the screen starts.
`config.example.toml` at the repo root. This is the only settings file the owner edits; everything
the app remembers is in the store (F14).

## Workspace
Cargo workspace at the repo root, edition 2024, `resolver = "3"`. Crates, each one deep module with
a small interface, split so that each can be built and tested by itself:
- `sdl-core`: shared types (the wanted song, sources, stages, outcomes, routes, the snapshot, the
  commands and events between screen and pipeline, the pipeline handle), config, path rules,
  playlist model, landing, the process runner.
- `sdl-store`: the store (F14).
- `sdl-spotify`: sign-in and listing. `sdl-youtube`: matching, link listing, downloads.
- `sdl-library`: MusicBrainz, tags, playlist files, selection, the converter.
- `sdl-devices`: players and folders as destinations: the list of players, plans, the copy job,
  clean-up and eject (uses `sdl-library`).
- `sdl-tasks`: the runner, the stage loop, sources, intake, the genre job, sync out, the tools
  check.
- `sdl-form`: the form module (F1), free of any knowledge of this app.
- `sdl`: the binary: screen, popups, forms, event loop.
`sdl-store` and the library crates depend only on `sdl-core` (and `sdl-devices` on `sdl-library`);
`sdl-tasks` depends on `sdl-store` and the library crates; the `sdl` library depends on
`sdl-form` and `sdl-core`, and only its `main` depends on `sdl-tasks`, to make the runner and hand
its handle to the screen. In `sdl`, app state and its update logic are free of drawing code.
Errors: `thiserror` in libraries, `color-eyre` in the binary.

## Tests
- Tests check behaviour through a public interface and nowhere else, and are written only at
  these seams (confirmed 2026-11-24):
  - **the store's calls**: a test makes calls, then asks for the snapshot, claims again or reads
    the held list, and checks what comes back; SQLite in memory, temp folders;
  - **the stage loop**: run over a store in memory, or a fixed list, with plain functions as
    jobs: what was settled, how many ran at once, abort, drain, a stage-stopping error;
  - **the home screen**: a snapshot value is built, drawn at a given size into ratatui's
    `TestBackend`, and what is drawn and where is checked; a key or click is sent and the command
    that comes out is checked;
  - the seams that exist: the runner through its handle (commands in, snapshot and events out,
    with stand-in jobs and sources, as the runner's tests drove it before), intake's outcome, a
    source's listing from recorded tool output, a
    destination's plan and copy job in temp folders, tags, matching, the converter, playlist
    files, path rules, the form module.
- A stand-in is allowed where a test needs a job or a source: a plain function as a job, a source
  that lists a fixed set of songs. No test invents what Spotify, YouTube or MusicBrainz would
  answer.
- Expected values come from this spec or a worked example written out, never from the code's own
  arithmetic. Tests return `Result` and use `?`.

## Build standard (`fleet-47/Gen.v2`)
- Toolchain: fenix stable. The global cargo config (`~/.config/cargo/config.toml`) supplies the
  profiles, the rustflags, the lint levels (inside `build.rustflags`, so every build enforces
  them) and the clippy config. The repo's `.cargo/config.toml` and `.cargo/clippy/clippy.toml`
  are a copy of it without the paths that name one machine, so a clone stands alone; the two
  are kept the same. No `rustfmt.toml`, no `[lints]` table, no other overrides.
- Gate: `cargo fmt --all`, `cargo lint`, and
  `mise x -- cargo test --workspace --all-targets --all-features --locked` (tests use the real
  `ffmpeg`, which is on `PATH` only through mise). `cargo lint` is an alias in the cargo config
  that runs clippy over the whole workspace; no lint flag is typed on a command line. While a
  rebuild has the workspace broken, a lane gates its own crates with the same three commands and
  `-p <crate>` in place of the workspace (approved 2026-11-24).
- No `#[allow]` or `#[expect]` anywhere, and no `unsafe` in the workspace's own code.

## mise
`.mise/config.toml` holds the tools (yt-dlp, ffmpeg, deno) and one task, `tui`, that runs
the release binary with them on `PATH`. cargo builds into `$SHIP_ROOT/outputs/cargo/target` (the
fleet cargo config), so the task runs `$SHIP_ROOT/outputs/cargo/target/release/sdl`.
