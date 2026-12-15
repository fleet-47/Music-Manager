# Spec: `sdl`, one Rust TUI for a personal music library

`sdl` builds one music library from Spotify lists and pasted links, keeps every song as one file,
and copies or converts it out to players and folders. It is one pipeline: **Sources** bring music
in, the **Library** holds it and gains its genres, **Destinations** take it out.

Rulings in `.agents/AGENTS.md` bind this spec; where they conflict, AGENTS.md wins. The modules,
their interfaces and what may talk to what are drawn in `.fleet/docs/architecture/`
(`architecture.ts`); this spec says what each must do. Each feature ends with what it is not.
Anything not listed is not built: it is a question for Yazid.

Before using a crate, binary or system tool named here, read its docs at the version in use and
use the calls named. If a named call does not exist or does not do what this spec says, stop and
report it; do not substitute another crate or hand-write the capability.

## Principles
1. **One source of truth.** Everything the screen shows that it did not make itself is read from
   the store (F14). The runner keeps no state of its own that the screen sees.
2. **One output.** The pipeline has one output, the state (F11). There is no event channel.
   Something that happens once is a field with a lifetime: set when it arises, cleared by the
   command that answers it or by the form that owns it closing.
3. **Nothing reports progress.** Work lands in the store as it happens and progress is what the
   store says. No module is handed a channel or a function to report through.
4. **Modules return results.** A module below the pipeline takes what it needs and returns what
   it found. It never writes saved state and never knows the screen exists.
5. **The files are the truth for the library.** The store's rows are brought in line with the
   files. Playlist files are output only: written from the store, never read back.
6. **One pathway per behaviour.** One loop runs every stage, one call lands a file, one call runs
   an outside tool, one module owns the temp area, one place writes a playlist.

## F1. One screen
- **Home screen**: three stage cards and nothing else, left to right: **Sources**, **Library**,
  **Destinations**, with `━▶` between. They fill the terminal: widths 5 : 3 : 5, full height
  above the footer. No fixed card size; no line is ever cut off: text wraps, and a card short of
  rows drops whole parts.
- **Every card shows**, in order: (1) its name in the border, and marks on the border's right,
  dropped from the last when they do not fit (Sources `⠹ N downloading`, `⠹ listing` or
  `‖ paused · s resume`, and `⚑ N` while songs are held; Library `⠹ reading library`,
  `⚠ folder not found`, or a still `♪ genres` with its rate while the genre stage has a song in
  hand; Destinations `⏏ ejecting <name>…`, `⠹ copying`, or `● <name>` for a plugged-in player);
  (2) a headline: the done count large, then `/ <total> in library` (Sources), `/ <total> have
  genres` (Library) or `/ <total> on <destination>` (Destinations), beside the digits or on the
  row under them, and under it the count in each state, glyph and number, zero counts dim;
  (3) one bar split by state, the rest unfilled; (4) what is in hand now (the songs downloading;
  `Listing <source> · N of M`, or `· N so far` when the total is not known; during a sync out
  `Copying to <name> · N of M · <format>` and the songs in hand), with the rate (`17/min`) and
  time left (`◷ 3 m`) on the right while the stage runs;
  (5) a rate graph of the last 30 minutes across the card's width, captioned `peak N/min · 30
  min`, dim when idle; (6) one line per source or destination: kind glyph, name, total, small
  bar, trailing mark, and when it was last synced (`just now`, `5 m ago`, `3 h ago`, `2 d ago`).
  No card has a row of keys: the footer carries them. A card short of rows drops 5, then 6, then
  4; parts 1 to 3 always show. When not all lines fit, the list's last row says `… N more`; with
  room for one line, the line the keyboard is on is shown alone. An empty card says what to do
  (`⏎ sign in and pick lists · p paste a link`; `Songs land here as they download`; `Plug in a
  player, or ⏎ to choose a folder`).
- **The chosen card speaks**: every card shows glyph and number (`✓ 2,053`); the chosen card adds
  the word (`✓ 2,053 downloaded`), wrapped when narrow.
- **Sources card**: total = songs the ticked sources name. States `✓` downloaded, `⚑` held, `✗`
  failed, `⧗` queued. Lines: Liked Songs `♥`, each ticked Spotify playlist `≣`, each saved link
  playlist `▶`, single links `↗ Links`, a player imported from `⇤`. Trailing mark: `⚑ N` when it
  has held songs, else `✓` when all are downloaded, else nothing.
- **Library card**: border `Library · <name> ▾`. Total = songs in the chosen library. States `✓`
  has its genre, `⧗` waiting, `∅` asked and none found. No lines.
- **Destinations card**: the total and bar are the chosen destination's: songs its selection
  names, `✓` there, `⧗` to copy; for a player, a storage meter (`▰▱`) and its free space. Lines:
  each player (`●` plugged in, `○` not) and folder (`▸`) with its format as a dim `· MP3` tag
  (none for As is), the songs it is sent, a small bar of those there, and `⧗ N` to copy, a
  spinner while it is copied to, or when it was last synced. The chosen destination is the line the keyboard is
  on; at start the plugged-in player, else the one last synced.
- **Card state**, by its border: the chosen card is filled (`surface0`), heavy, with `›` before
  its name. Colour: `yellow` when it waits for the owner (Sources with held songs; Library whose folder was not
  found; double when not chosen), `blue` while its stage runs, else `lavender` when chosen, `surface2`
  when not.
- **The bar** is a small widget of our own: parts (a count and a colour) and a total; every
  non-zero part gets at least one cell; the rest share by size.
- **The large total** is drawn with a digit widget of our own (the shapes of a rounded bold typeface, built from sextant and smooth-wedge block characters so curves and diagonals have smooth edges; ruled 2026-12-08, Rex draws these characters) when the card's inner height is 16 rows or more and the digits fit its width,
  else the headline is text with the number bold. The bar is two rows high under large digits.
- **Rate and time left** come from the state: the store notes the time of every settle, and the
  state carries, per card, the songs its stage finished in each of the last 30 minutes. Songs
  finished in the last five minutes give the rate; songs still to do divided by it give the time
  left; under five songs in five minutes the rate reads `<1/min`; no time left is shown while the
  stage is paused or idle; the graph is those counts (`Sparkline`). Only a song a stage settled counts: files found
  at start, a plan's scan and the one-time import never do. The screen keeps no history. Not shown
  before anything has finished.
- **Keys**: Left, Right, Tab, Shift+Tab choose a card; Up, Down choose a line. Enter opens the
  chosen card's form (Sources form, library chooser, Destinations form on the chosen line). `p`
  pastes links (F5). `r` Review (F8), for the chosen source line when one is chosen. `l` library
  chooser (F12). `g` ask for genres again (F6). `s` stops or resumes the chosen card's stage
  (F11). `a` attention list. `e` asks to eject the chosen plugged-in player (F10). `i` installs
  missing tools (F13). `u` syncs the sources ticked before again: through the sign-in, without
  the form unless the browser is needed. `?` help. `q`, Ctrl-C quit.
- **Footer**: the keys valid now, Enter named by what it does here (`Enter sync`, `choose`,
  `send`); each popup has its own. Short of width it drops the movement keys first, then the
  general keys, then the chosen card's own. Help lists every key, mouse action and glyph.
- **Popups** (centred, `tui-popup`; a popup keeps its position while open; long content scrolls
  with `tui-scrollview`, `tui-scrollbar`): forms, the paste box, the library chooser, Review, the
  attention list, confirmations, notices, help.
- **Forms** (`sdl-form`, modelled on Charm's Huh; every form uses it). A form is two things: a
  **description** built afresh from the state each time (its fields and their options, notes,
  summary, what is missing, whether it is busy, whether it may continue), and the **input**, which
  is all the form keeps: what the user typed and ticked, the focus, a filter's text. The kit's
  interface is two calls: render a description with an input, and update an input with a key,
  click or paste, giving a reaction (continue, cancel, changed, nothing). Fields: *text*
  (`tui-input`, paste, a message under it when the value is not acceptable); *dropdown*; *radio
  group*; *tick list* (filter box ranked with `nucleo-matcher`, Space ticks, `5 of 34 ticked`,
  at least six rows, more when the terminal has room); *toggle*; *folder* (text plus Browse, `ratatui-explorer`). Buttons `Continue`
  (`Start` on the last step) and `Cancel`; the focused button has `›` before it and is filled (`base` on
  `lavender`) when it can be pressed, as in every popup. The form's title is in its frame only;
  the highlighted row of a list has a `›` lead. A form is 64 columns or two thirds of the
  terminal wide, whichever is more. Summary and messages wrap. Tab and Shift+Tab move between fields, Up and
  Down inside one, Enter continues, Esc clears a non-empty filter and otherwise cancels.
- **Mouse** (`crossterm` capture): a click chooses or activates what is under it; the wheel
  scrolls the list under it. Each drawn element records its `Rect`. Every mouse action has a key.
- **Motion** (`tachyonfx`): popups fade (150 ms at most); a card flashes once when its stage
  finishes what it was asked. Input is never delayed. Config `animations = false` turns it off.
- **Attention list** (`a`): the chosen library's held (yellow) and failed (red) songs: title,
  artist and a reason that wraps. Up and Down move a `›`; Enter on a held song opens Review on
  it; a failed song says it is tried again at the next sync. `⠹ Loading` until its songs arrive.
- **Notices**: an error, a problem or a rate limit is a popup saying what went wrong and what to
  do, in plain words, never a raw library error alone, titled by its kind (`Spotify rate limit`, `Some entries
  skipped`, `Problem`) with `· 1 of N` when more wait. The oldest notice in the state is shown;
  closing it dismisses it.
- **Confirmations**: before quitting while a sync out, an eject or a tools install runs, and
  before an eject (F10). Two buttons; Left, Right, Tab move; Enter presses; `y`, `n` answer; the
  focus starts on the answer that does no damage.
- **Colour** (`catppuccin` 2.9.1, feature `ratatui`, Mocha, background `base`), roles defined
  once: headings `mauve` bold; body `text`; secondary `subtext0`; emphasis `peach`; borders
  `surface2`, focused `lavender`; chosen background `surface0`; running and waiting-for-genre
  `blue`, done `green`, held `yellow`, failed `red`, none-found `overlay1`, storage meter `mauve`,
  unfilled bar `surface1`. A non-empty `NO_COLOR` disables colours, background and effects.
- **Size**: side by side at 100 columns and 16 rows above the footer or more. Smaller: stacked
  top to bottom with `▼` between, sharing the height. When a stacked card would have under 4
  rows: one line per stage (name, total, bar, the one mark that matters).
- **Not:** no tabs, no per-song table, no log pane, no theme setting, no command mode, no
  mouse-only action, no Review card, no card per function, no `h j k l` movement, no "last run"
  sentence, no setter on a form that pushes content into it.

## F2. Drawing
- The screen is drawn only after something changed: a key, mouse or paste event, a new state, or
  an animation frame. All queued changes are applied before one draw.
- Timers exist only while needed: about 30 frames a second while an effect plays; 100 ms while
  downloads, a listing, a sync out, a tools install or the start-up reading of the
  library runs, a form is busy, or the attention list is loading; once a second while the eject
  question is the top popup. Otherwise the loop waits on input and the state alone. One pure
  function decides the next wake and is unit-tested (idle → none).
- The genre stage starts no timer: its mark is a still `♪ genres` with its rate.
- **Not:** no polling tick, no redraw while idle.

## F3. Intake: one way into the library
- Every song enters as **Opus from YouTube Music**. A *wanted song* is title, artists, album,
  album artist, track and disc numbers, date, ISRC, duration, cover URL, as far as its source
  knows them.
- Intake is the download stage's job: one claimed song and its *route* (search; a given link as
  Opus; a given link's own audio) in, its outcome out. It reads and writes no store.
- Steps: a file is at the song's place (F7) → *landed* with it → else another library has it at
  the same place (F12) → copy it → else match → fetch → tag the temp file (F6) → land (H2) →
  *landed* (path, format, cover or not). A file enters the library only when complete.
- **Outcomes**: *landed*; *held* (candidates and a reason); *failed* (a plain reason). A failure
  that would repeat for every song (a missing tool) stops the stage with an error instead.
- **Never replaced**: landing fails rather than replace a file; when the place was taken
  meanwhile the outcome is *landed* with the file that is there.
- **Match** (`sdl-youtube`): `innertube-rs` 0.12, the request `Innertube::search_music(query,
  Some(MusicSearchFilter::Songs))` sends, read through the crate's parser so that an artist whose
  name carries no link is still read from the result's credit line (`search_music` itself drops
  such names; ruled 2026-12-10). One client for the stage's life. Query the ISRC first; if
  nothing passes, `<first artist> <title>`. Among the first 5 songs a candidate *passes* when its
  duration is within 3 s, its title matches and an artist matches. Text is compared lower-cased,
  without punctuation or bracketed parts naming a feature or version (`feat`, `ft`, `with`,
  `remaster`, `version`, `edit`); titles match at `strsim::jaro_winkler` ≥ 0.9 or when the shorter
  is a whole-word prefix of the longer; empty text matches nothing. **Artists** (ruled
  2026-12-10, after 8 of 23 held songs probed were the exact recording under another credit):
  names are compared with accents folded and a leading "The" dropped, at ≥ 0.9; the wanted
  artists joined as one credit line may match a result's single artist name, and the other way
  round; and an artist the wanted song names may match a name in the bracketed `feat`/`ft`/`with`
  part of the result's title. The duration gate stays at 3 s (a wider one is weighed after these
  have been lived with). Score
  = title similarity + best artist similarity + 0.5 when albums match; the best passing one wins.
- **Held, never guessed**: no passing candidate → *held* with up to 5 candidates (video ID, title,
  artists, album, duration; the text query's results first, then the ISRC query's, each video
  once) and the reason. A search that fails is *failed*.
- **A held song is tried again** (ruled 2026-12-10): when a sources sync starts, every held song
  of the library that has no decision is searched again once, through the download stage like
  any song; one that still has no passing candidate is held again with the new candidates.
- A `music.youtube.com` link item is its own source and is fetched directly; every other link
  item, plain YouTube included, is matched.
- **Fetch** (`sdl-youtube`): one call takes a link and whether to keep the audio as Opus or as
  served, and returns a finished temp file and its format. It runs `yt-dlp` through H1:
  `-f bestaudio[acodec=opus]/bestaudio -x --no-playlist --no-progress -o <temp dir>/audio.%(ext)s
  -- <url>` (as served: `-f bestaudio -x`), never `--audio-format`, so nothing is re-encoded. A
  match's URL is `https://music.youtube.com/watch?v=<video_id>`. With no Opus stream the best
  stream is kept as served. Its temp folder comes from the scratch area (H7).
- The link's own audio (chosen in Review): Opus, MP3 and M4A enter as they are; any other type
  is converted to Opus (F9).
- The route *this file* (F10's import): the file is copied to a temp file in the scratch area,
  gets the song's ID tag and nothing else (its own tags, cover and audio are kept), and lands
  through H2 like any other. A file that is gone or cannot be read is a failed song.
- A tool not found becomes "yt-dlp was not found on PATH"; a non-zero exit reports the last
  `ERROR:` line of stderr.
- **Not:** no format choice, no re-encoding in the library, no yt-dlp search, no plain-YouTube
  fallback, no fingerprinting, no cookies, not the `yt-dlp` wrapper crate.

## F4. Sources
- A **source** names songs for a library. Every kind answers one question, "what do you list",
  with a stream of **pages**: each page is the next entries in order (an entry is a wanted song
  with its **route**, or only the key of a song delivered before) and how many entries could not be read; an error
  ends the stream. Kinds: **Spotify** (Liked Songs; each owned playlist), **link** (F5),
  **player** (F10's import).
- **Routes.** Every entry says how its audio is got, and the source alone decides it: *search*
  (matched on YouTube Music: every Spotify song and every link item that is not on
  `music.youtube.com`), *this link* (a `music.youtube.com` item, fetched as given; `sdl-youtube`
  is the one owner of that rule), or *this file* (a file on a player). The store keeps the route
  with the song and claim hands it back; a Review decision replaces it, and a decided song keeps
  its decision's route when a source lists it again.
- **Listed and collected sources.** A *listed* source (Liked Songs, a Spotify playlist, a saved
  link playlist) is listed whole at every sync and can be ticked. A *collected* source (the
  library's `Links`, a player imported from) only ever gains songs: it is always counted, is never
  in the tick list, and saving the ticks never changes it. A song leaves a collected source only
  by "never" in Review.
- **Sources sync** (`sdl-tasks`) asks each ticked source in turn and writes each page to the
  store as it arrives (F14): new songs are wanted at once and the download stage takes them
  after the first page. When a listing finishes, songs the source no longer lists are dropped
  from it and its playlist file is written (F7). A listing that fails keeps what it added, drops
  nothing, and is a notice; the other sources go on.
- **Sources form** (Enter on Sources): sign in if needed (when the browser is needed, a popup
  first says "Sync opens your browser to sign in", Continue or Cancel) → one step: a tick list of
  Liked Songs, each owned playlist and each saved link playlist, with counts; **Import from**
  (None, then each mounted player) and, with a player chosen, **Folders** (its top-level folders)
  → Start. Liked Songs is ticked the first time; ticks are remembered. The form opens on a busy
  line while the stored sign-in is tried, and again while the lists are fetched. Choosing a
  player sends a command, and its folders come back in the state: the screen reads no disk.
- **Sign-in is remembered** (`sdl-spotify`). `rspotify` 0.16 `AuthCodePkceSpotify`, scopes
  `user-library-read` and `playlist-read-private`, redirect `http://127.0.0.1:9900/`. The refresh
  token lives in the system's secret store (`keyring` 4.2, default `v1` feature, service `sdl`,
  account `spotify`: the Keychain on macOS, the Secret Service on Linux) and nowhere else. *Resume* exchanges a stored refresh token with rspotify's refresh
  call; the new refresh token replaces the stored one (kept when none comes back). With no token,
  or a refused refresh, the browser sign-in is two calls: *begin* gets `get_authorize_url`, binds
  our own `tokio::net::TcpListener` on `127.0.0.1:9900` and opens the browser (`open`), returning
  a pending sign-in; *finish* accepts until a request carries `code=`, answers "you can close
  this tab", then `parse_response_code` and `request_token`. Dropping a pending sign-in cancels it
  and frees the port. A redirect with `error=` fails with that reason. A secret store that fails or is not there never
  blocks a sync: the session says so once, from one place, and it becomes a notice naming the
  store by its system ("The Keychain", "The secret service"). On a Linux machine with no Secret
  Service the sign-in is not remembered and the browser sign-in runs at each start; no other
  store is used. When the
  lists cannot be fetched after signing in, the Sources form closes with the notice.
- Listing: `current_user_playlists` (owner = `me()`), Liked Songs count from the first
  `current_user_saved_tracks` page, songs through rspotify's paginators at 50 a page, one page of
  ours per page of theirs. Local files, episodes and removed songs are left out.
- After a sync, entries that could not be read are a notice: `N entries could not be read`.
- A 429 ends the sources sync with a notice showing the wait from `Retry-After` (seconds or an
  HTTP date, `httpdate`), or "wait unknown". A 403 shows Spotify's reason.
- **Not:** no client secret, no token in any file, no retry layer, no followed or public
  playlists, no per-song Spotify calls, no deleting of songs, no sign-out, no "N new of M" step,
  no progress text from a source.

## F5. Links
- **Paste box** (`p`, any time): one field taking links separated by spaces, line breaks or
  commas. Each must be `http` or `https` and not a Spotify link; the message names the one that
  is not. A link given twice is taken once. Enter adds them and closes the box.
- A link is a source (`sdl-youtube`): one call takes the link and the keys it has already
  delivered and returns what it is (a playlist with its name, or one song) and its pages. It
  reads `yt-dlp --dump-single-json --flat-playlist -- <url>`, then each **new** item with
  `yt-dlp --dump-single-json --no-playlist -- <item url>`: title = `track`, else `title`; artist
  = `artist`, else `uploader`; `album`; `duration`; cover = the best JPEG or PNG in `thumbnails`,
  else `thumbnail`. An item delivered before is listed by its key alone. Each item is a page, so
  it can start downloading as soon as it is read. An unavailable entry is left out and counted.
- A **playlist** link becomes a saved, ticked source named after the playlist and is listed again
  at every sources sync. Its identity is the playlist's own ID, so one playlist pasted from two
  addresses is one source; the address it is listed from is kept with it in the store. A **single** link's song joins the library's one `Links` source.
- A link that cannot be read is a notice naming it; the others go on.
- **Not:** no Spotify links, no format field, no confirmation step, no list of individual links
  on the home screen.

## F6. Tags and genres (`sdl-library`)
- **Tags**: `lofty` 0.25. *Tag* writes a temp file's title, artists, album, album artist, track
  and disc numbers, date, ISRC, song ID, and the cover (fetched with `reqwest`, 20 s at most) as
  the front cover, and says whether it has a cover; a cover that cannot be fetched does not fail
  the song. *Read* gives a file's song ID, title, artists, album and whether it has a genre.
- **Song ID tag** `SDL_ID`: a Vorbis comment in Opus, the freeform atom
  `----:com.apple.iTunes:SDL_ID` in M4A, a `TXXX` frame described `SDL_ID` in MP3. Written
  whenever `sdl` tags a file. Files it has not tagged have none and are known by their place.
- **Genres**: one call, *enrich* (a file, its song) → *found*, *none*, *file gone* or *try
  later*. It hides everything else: `musicbrainz_rs` 0.14 (`async`, `rate_limit`, `rustls`), one
  process-wide client with User-Agent `sdl/<version> ( <repo URL> )`, IPv4 addresses tried first
  (`ureq` `Agent::with_parts` with a resolver wrapping `DefaultResolver`), and a cache of release
  lookups for the app's life. It asks: recording search `isrc:<code>`, a recording lookup, one
  release lookup per release ID. Genre = the recording's top genre, else its release group's,
  else its first artist's; track and disc totals from the release whose title matches the album.
  It writes genre, totals and the song ID into the file: read whole, tagged, written back whole
  (H2); nothing else in the file changes. *None* = MusicBrainz had no genre, or the song has no
  ISRC (what it did give is written). *Try later* = the request or the write failed.
- The genre stage (F11) runs *enrich*, one song at a time. After *try later* it waits 60 seconds.
- **Asking again** (`g`): the chosen library's *none found* songs wait again.
- **Not:** no Last.fm, no Spotify genre, no lyrics, no ReplayGain, no parallel lookups, no retry
  limit, no cache or client a caller must hold.

## F7. Library layout and playlists
- A song lives at `<library folder>/<Album artist>/<Album>/<Title>.<ext>`, one file however many
  sources name it. Album artist falls back to the first artist; no album → `Singles`. Names come
  from the wanted song's own fields.
- Every path component is FAT-safe (`sanitize-filename`), has leading dots stripped, is capped at
  150 bytes on a character boundary, and falls back to the Spotify or video ID when empty.
- **The library** is every `.opus`, `.mp3` and `.m4a` file under its folder at any depth,
  skipping names that start with a dot and not following symbolic links.
- A song's **place** is its path under the library folder without the extension. It is
  **present** when a file with that stem and one of the three extensions is there. Places that
  differ only in letter case are one place.
- A **playlist file** is `<library folder>/<List name>.m3u8` (Liked Songs: `Liked Songs`): UTF-8,
  no BOM, `#EXTM3U`, `#PLAYLIST:<name>`, then one line per song in the source's order, relative
  with forward slashes, with the file's real extension when it exists and `.opus` otherwise. It
  is **output only**: one function writes it from the store's list of a source's songs (H2), and
  nothing in the app reads one. It is rewritten when its source's listing finishes and when one
  of the source's songs lands. Two sources never share a file: a name already taken, letter case
  ignored, is written as `<List name> (<source ID>).m3u8`; the store remembers each source's file
  name. The single-links source has none.
- **Not:** no folders per source, no duplicate copies, no other playlist format, no reading of
  playlist files, no editing of playlists in the app.

## F8. Review
- A held song stays in the store until decided. A song is identified by its Spotify track ID; a
  YouTube or YouTube Music item by its video ID; any other link item by its item URL. A song
  marked "never" is never searched again; a held song is searched again when a sources sync
  starts (F3).
- `r` opens Review: a filterable list of the chosen library's held songs (the chosen source's
  when a source line is chosen), each with its source's glyph → Enter shows what was wanted and a
  radio group: each candidate (title · artists · album · duration, differing parts `yellow`),
  **Use the link's own audio** (link songs only), **Paste a link**, **Leave for later**, **Never
  download**. `o` opens the focused candidate in the browser. → `Apply N chosen`: a song given a
  candidate, its own audio or a pasted link is wanted again with that route; a "never" song
  leaves the store and its keys are remembered for that library. In a song's detail `1` to `9`
  pick that candidate, `l` leaves it for later, `n` is never, and the next held song opens. Esc
  in the list with choices made asks `Apply N choices?` (Apply, Discard). `⠹ Loading` until the
  songs arrive.
- Review has no run of its own: chosen songs show in Sources as queued.
- **Not:** no automatic pick, no audio preview, no tag editing, no re-search button.

## F9. Converter (`sdl-library`)
- One call converts a file with a preset to a place and answers *written*, *already there*, *the
  destination is full*, or *failed* with the reason; a missing `ffmpeg` is its own error. It runs
  `ffmpeg` through H1, audio only, sample rate kept, to a temp file renamed when complete, then
  copies tags (and the cover, when kept) with `lofty`. Presets: MP3 `-c:a libmp3lame -q:a 2`
  (High, about 190 kbps) / `-q:a 4` (Medium, 165) / `-q:a 6` (Small, 115); M4A `-c:a aac -b:a
  192k` / `160k` / `128k`; Opus `-c:a libopus -b:a 160k`. A file already in the target format is
  copied. "Full" is recognised here alone (the I/O error kind, or ffmpeg's "No space left on
  device"). `std::thread::available_parallelism()` conversions at a time.
- **Not:** no Convert function of its own, never changes the library, no other codecs or
  qualities, no cover resizing, no ffmpeg bindings.

## F10. Destinations (`sdl-devices`)
- A **destination** is a **player** (a mounted external or removable volume) or a **folder**.
- **Players** are one watched value that always holds the current list: each with its name,
  identity (volume UUID, falling back to its name), mount point or "not mounted", free space and
  size, and "(disk image)" when it is one. Behind the value is one seam (*list*, *mount*, *eject*,
  and word that the list may have changed) with an adapter per system, chosen when `sdl` is
  compiled; nothing outside `sdl-devices` knows which one runs.
  A disk image is for testing: it is a player only in a build made with the cargo feature
  `disk-images` (`sdl`, `sdl-tasks` and `sdl-devices` each have it, passed down), which is off
  by default. The gate's `--all-features` turns it on; a release build and `mise run tui` list
  no disk image.
  - **macOS**: found with `diskutil info -plist` on every entry of `/Volumes` and `diskutil list
    -plist external` for the not-mounted (EFI and the like left out), through H1, parsed with
    `plist` and `serde`; kept current by watching `/Volumes` (`notify`). Free space is
    `APFSContainerFree` when present, else `FreeSpace`; size is the volume's total (`TotalSize`,
    else `Size`), which every listed player carries. *Mount* runs `diskutil mount <identifier>`;
    *eject* runs `diskutil unmount <mount point>`. *Same drive* asks `diskutil info -plist <mount
    point>` and compares the identity.
  - **Linux**: the `udisks2` crate 0.4 (UDisks2 over D-Bus: no root, no outside tool). It brings
    `gettext-rs`, a binding to the system's C translation library: accepted, on Linux only. The list
    is the objects of `Client::object_manager()` that are block devices with a filesystem and
    that UDisks2 marks as neither a system device nor to be ignored (`HintSystem`,
    `HintIgnore`). Name is `IdLabel` (a volume with no label has an empty name), identity `IdUUID`, size the block device's `Size`, the
    mount point the first of the filesystem's `MountPoints` (none: not mounted), free space
    from `rustix::fs::statvfs` on the mount point. Kept current by the object manager's
    `InterfacesAdded` and `InterfacesRemoved` signals and by changes to `MountPoints`. *Mount*
    is `FilesystemProxy::mount` with no options, and the path it returns is the mount point;
    *eject* is `FilesystemProxy::unmount`. *Same drive* finds the block device whose
    `MountPoints` holds the mount point and compares the identity. No disk image is listed on Linux: a loop device, and a partition whose table is on one, is left out. On a machine with no UDisks2 service the list is
    empty and stays empty: such a machine has no players, and a drive mounted there by hand
    can still be a folder destination.
- **A sync** to a destination is one session. *Plan* (a destination, the songs to send with their
  files, the choices) gives the sync and its summary: files to write, their size (exact for
  copies, duration × bitrate for conversions), how many are already there in any format, free
  space, which songs are there, how many chosen songs have no file in the library any more
  (those are left out and counted, never an error), and a refusal in plain words when it cannot
  start (a folder inside `music_root`; nothing to write). The sync then gives its files as a queue for the stage
  loop; *write* handles one file (to a `*.part` name then renamed, converted first when a format
  is chosen and the file is not in it; H2); *finish* writes each ticked playlist where its lines
  resolve (`<player>/Music/`, or the folder itself), listing only songs present there with their
  extension there, and cleans up a player. The sync
  itself remembers what it wrote. Files go to `<player>/Music/<same path>` or `<folder>/<same
  path>`.
- **Destinations form** (Enter on Destinations): **Destination** (mounted players with free
  space, not-mounted players, remembered folders, **New folder…** with a folder field defaulting
  to `~/Music-converted`; "No device found. Plug one in." when no player), **What** (Whole
  library and each playlist of the chosen library), **Format** (As is / MP3 / M4A), and **Quality**
  and **Keep cover art** when converting. Notes: playlists are `.m3u8` files a player must
  support; a Disc shows a changed playlist as a numbered copy; for a player, every sync ends with
  a clean-up that empties its Trash; when the destination was last synced from another library,
  the two will be merged there. Choices are remembered per destination, at Start: showing a
  destination and its choices only asks for a plan and saves nothing. Summary `N files, about X
  GB to copy · M already there · Y GB free on <device>`, and `· K not found in the library` when
  files are missing, and `· N songs have no genre yet and will be copied without one`; with no
  destination chosen the form says `Choose a destination`; opened on a line, its focus is on
  Start, and Start moves the keyboard to that destination's line; Start is unavailable when it does not
  fit or is refused. Choosing a not-mounted player and continuing mounts it; a failed mount shows
  the system's own words (`diskutil`'s; on Linux the `udisks2` crate's words for UDisks2's error,
  which do not carry UDisks2's own explanation).
- **What a destination holds is recorded** in the store, with the time, so its line has numbers
  while unplugged and they move while a sync runs. A plan for a destination the store already
  knows records what it found: the songs already there as there, the songs to write as not
  there. A sync records each file as there the moment it is written or found there, and at its
  end a file that was tried and could not be written as not there. Only the songs looked for
  change (F14); a file a sync never reached keeps the record it had. A plan for a destination
  never synced to saves nothing.
- **Import** (a player as a source) only lists: it answers with pages naming the `.opus`, `.mp3`
  and `.m4a` files under the ticked folders, each a wanted song from the file's tags with the
  route *this file*, and copies nothing itself. A song's key is the player's ID and the file's
  path there; a file listed before is named by its key alone and its tags are not read again. A
  file with no title or artist is listed with its file name as title, album artist `Unsorted` and
  its folder's name as album, so it lands at `Unsorted/<folder>/<file name>`. The download stage
  then brings each file in like any other song (F3), so a song already in the library is not
  copied, and no reconcile follows. The player must stay plugged in until its songs are in: a file
  that cannot be read is a failed song, and the next import of that folder asks for it again. The
  listing ends with the clean-up below, inside `sdl-devices`; no caller asks for it.
- Names starting with a dot are never copied. A destination that is full or gone ends the sync
  with a plain notice; finished files stay. Stopping is cooperative: the file in hand finishes.
- **Clean-up** (players; end of every sync and of every import's listing, as long as it is still
  mounted; an import wrote nothing, so the `._` rule finds nothing): removes
  `.Spotlight-V100`, `.Trashes`, `.fseventsd`, `.TemporaryItems` and every `.Trash-*` folder
  (Linux's trash) from the root, and every `.DS_Store`, the same on both systems; removes `._X` only when this sync created `X` and `._X` starts with `00 05 16 07`.
  A failed clean-up is a notice and does not change the sync's result.
- **Eject**: after a completed sync to a player the state offers it for eject and the screen
  asks; `e` asks for the chosen plugged-in player. "Eject <device>?" counts down from 30 seconds
  and ejects at zero; Eject answers at once; Keep mounted cancels; either answer, or the player
  going, ends the offer. The countdown restarts when the question returns to the top. When
  songs imported from the player are not in the library yet, the question says how many.
- Clean-up and eject act only when the volume at the mount point is still that player (the
  seam's *same drive*).
- **Not:** no two-way merge, never deletes a song, removes nothing from a player but the items
  above, formats nothing, no folder per playlist, no rclone, no DiskArbitration, no `udisksctl`, no
  mount or eject by a raw system call, no players code outside the two adapters, no clean-up or
  eject for a folder, no caller that carries the list of written files.

## F11. The pipeline (`sdl-tasks`)
- **The runner** is the only thing the screen talks to, through a handle of two ends: a sender of
  **commands** and a `tokio::sync::watch` receiver of **the state**. Both types are in `sdl-core`.
- **Commands**: open and close the Sources form; continue to the browser sign-in or cancel it;
  say which player is chosen for import; start a sources sync (ticks, import choice); add links; open and close Review; apply review
  choices; open and close the attention list; pause and resume downloads; ask for genres again;
  choose a library; make a library; open and close the Destinations form, say which destination
  and choices are on show (which asks for a plan), start the sync out, stop it; eject, or keep
  mounted; dismiss a notice; install tools; quit.
- **The state**, all read from the store in one go:
  - the chosen library; each library, also an empty one, with its name, song total and whether
    its folder was found; the players plugged in, each with its size;
  - Sources: counts by state; each line (kind, name, counts, last sync, being listed or not); the
    songs in hand; downloads paused or not; songs finished lately;
  - Library: counts by genre state; the song in hand; songs finished lately;
  - Destinations: each line (kind, name, plugged in or not, the remembered choices, another
    library last synced there, songs its selection names, songs there, free space and size, last
    sync, last scan); songs waiting for a genre; whether a sync out runs; files written lately;
  - missing tools, whether an install runs and how one ended; whether an eject runs;
  - while the Sources form is open: the sign-in step, the lists and the chosen import player's
    folders;
  - while the Destinations form is open: the playlists, a player's folders, the plan or that it
    is being worked out;
  - while Review or the attention list is open: its songs;
  - the eject offer; the notices, oldest first, each with the number the store gave it, which
    is what a dismiss names.
  Large lists inside it are shared, not copied.
- The runner publishes the state after every change to the store, at most one read at a time:
  changes arriving meanwhile cause one more. While a stage finished a song in the last 30
  minutes it also publishes once a minute, so the rate falls when work stops.
- **The stage loop** (H4): given a queue, a job and a number, it claims up to that many items,
  runs the job on each, settles each outcome to the queue, and claims again; with an empty queue
  it waits until told there is more. *Abort* drops the jobs in hand and releases their items;
  *drain* lets them finish and claims no more. A job ending in a stage-stopping error: nothing
  more is claimed, items in hand are released, the error is a notice.
- **Download stage**: queue = the store's wanted songs (named by a ticked source, or decided),
  oldest first; job = intake; `download_jobs` at a time. **Paused when the app starts**; it runs
  when a sources sync starts, links are added, review choices are applied, or the owner resumes
  (`s`); `s` aborts it and songs in hand are wanted again.
- **Genre stage**: queue = downloaded songs waiting for a genre; job = *enrich*; one at a time;
  runs for the app's life.
- **Sync out**: queue = a destination sync's files; job = its *write*; `available_parallelism()`
  at a time; `s` drains it; one per destination at a time. Each settled file records the song at
  the destination; then the sync finishes itself, and a completed sync to a player sets the eject
  offer.
- **Start**: import the old settings files once (F14), make the owner's library folder when
  `music_root` is there, reconcile each library whose folder is found with its files on a
  blocking thread (F12 for one that is not), publish. The screen is usable meanwhile. Reconcile
  runs here only, before any stage exists, so no song can land during its walk.
- One copy runs at a time: a lock on `~/.config/sdl/lock` (the standard library's file lock); a
  second copy prints `sdl is already running` and exits before touching the terminal.
- **Leaving**: quit waits for a sync out's file in hand, and asks first while an eject or tools
  install runs. Downloads in hand are aborted and stay wanted. Hang-up and terminate take the
  same path. Nothing outlasts the app.
- **Not:** no event channel, no progress message, no state outside the store, no resume of
  half-finished files, no history of runs, no download starting by itself at start, no pacing
  beyond `download_jobs` (adaptive pacing is ruled and not designed; its home is the loop's
  number).

## F12. Libraries
- A **library** is a named folder directly under `music_root` whose name does not start with a
  dot. One is the owner's own (`my_library`, default `Me`) and always exists; the others are made
  by name in the app.
- **`music_root` is on the internal disk.** External drives are sources and destinations only,
  never where a library lives. The app makes the owner's library folder at start when `music_root`
  is there, and New library makes its folder at once, so a library's folder is only ever missing
  when something is wrong.
- **The store has a row per library** with its name: the owner's is saved at start, New library
  saves one, and the one-time import and reconcile save any they meet. The chooser lists them all,
  also an empty one, and the owner's by its name.
- **A folder that is missing is not an empty library.** When `music_root` or a library's folder is
  not there, that library is not reconciled and the store is left as it is; a notice names the
  folder that was not found, and no download into that library starts until it is back: no
  stage is handed a song of a library that was not marked found, whichever library is chosen.
- **One library is chosen for the whole screen.** `l`, or Enter on the Library card, opens the
  chooser: each library with its total, the chosen one marked, and **New library…** (a name, made
  FAT-safe; an existing name is refused under the field). The choice is remembered. Everything on
  screen, and every command, is for the chosen library.
- Each library has its own sources, ticks, held songs and "never" keys. The stages work through
  every library's songs.
- A song another library has at the same place is copied (`std::fs::copy`), not downloaded.
- A destination has no library level; the store records which library it was last synced from.
- **Not:** no "For me" toggle, no Library field in a form, no moving songs between libraries by
  hand, no deleting or renaming a library, no merged view.

## F13. Tools check
- At start the pipeline looks on `PATH` (`which`) for `yt-dlp`, `ffmpeg` and `deno` and records
  the missing ones. The home screen's first rows name them, wrapped, and offer `i`, which runs
  `mise install` for them (`yt-dlp`, `conda:ffmpeg`, `deno`) and looks again. The rows then say:
  nothing when all are found; installed but not on `PATH`, with `mise run tui`; or what mise said.
- **Not:** no download of tools by the app, no change to mise config, no check while a stage has
  a job in hand.

## F14. The store (`sdl-store`)
- One SQLite file, `~/.config/sdl/sdl.db`: `rusqlite` 0.43 (`bundled`), schema versions with
  `rusqlite_migration` 2.9. At open: `journal_mode=WAL`, `synchronous=FULL`, `fullfsync=ON`,
  `checkpoint_fullfsync=ON`, `foreign_keys=ON`. It can be opened in memory for tests.
- **Its interface is what happens to a song.** Tables and every rule about a song's state are
  private. One connection behind a lock; the runner is the only caller. A small commit is called
  directly from a task; a page, a reconcile, the import and a read of the state run on a blocking
  thread.
- **Durable and session.** What must outlast the app (songs, sources, destinations, never keys,
  the chosen library) is in the file. What belongs to one run (songs in hand, downloads paused,
  the source being listed, the sign-in step, what an open form shows, the eject offer, notices,
  the players seen, missing tools, whether an install or an eject runs, which libraries were
  found, the times songs were settled) is in SQLite temporary tables on the same connection: read in
  the same queries, never written to the file, gone when the app closes.
- **A song** is one row per library and place. It has a song ID (a random UUID, `uuid`), the
  wanted fields, every key it is known by, the sources that name it with its position in each, a
  state, and when downloaded its file's path, format, size, date and genre state.
- **States**: *wanted*, *held*, *failed*, *downloaded* (genre *waiting*, *has* or *none found*).
  "Never" is a remembered key per library, with no row.
- **Calls:**
  - **Listing**, three calls. *Begin* (library, the source: ID, kind, name and a link playlist's
    address) saves the source and marks it being listed. *Add a page* is one commit: per entry, a never key is left out; a song known
    by that key, else at the same place, is the same song (the key is added); else a new *wanted*
    row with the entry's route; a *failed* song becomes *wanted*; the source names it from now on. *Finish* makes the
    source's songs and order exactly what the pages gave: a song no longer listed is dropped from
    it, and one then named by no source and not downloaded leaves the store; the time is saved.
    For a collected source (F4) finish drops nothing: its songs are what it had and what the pages
    added.
    A listing abandoned before finish keeps its pages, drops nothing, and is no longer listed.
  - **Sources**: save the ticks of the listed sources (a collected source is never changed by
    it); a library's sources with their addresses and playlist file names; the keys a source has
    delivered; a source's songs in order, each with its place (the path under the library with no
    extension, at any depth: `sdl-core`'s one place type takes it) and real extension.
  - **Libraries**: save a library (ID, name); mark which were found at start.
  - **Claim** (stage, how many): the download stage gets *wanted* songs named by a ticked source
    or a collected one, or decided, oldest first, each with the route its entry gave or its
    decision set; the genre stage gets *downloaded*, *waiting*
    songs. Neither stage gets a song of a library not marked found (F12). Claimed songs are in
    hand and not given again. **Release** (song) undoes a claim.
  - **Settle** (song, outcome, the time), one commit; the time of a *landed* and of a genre
    *found* is noted for the session (F1's rate): *landed* → *downloaded*, genre *waiting*; *held* →
    *held*; *failed* → *failed*; genre *found* → *has*; *none* → *none found*; *file gone* → as
    reconcile treats a missing file.
  - **Decide** (held song, choice): a candidate, own audio or pasted link → *wanted* with that
    route; later → unchanged; never → the row leaves and its keys are never keys.
  - **Ask for genres again** (library).
  - **Reconcile** (library, files seen). The store first says which paths, sizes and dates it
    knows, so the caller reads tags only for new or changed files. Then per file: a row with that
    song ID follows the file; else a *downloaded* row at that path is refreshed; else a *wanted*,
    *held* or *failed* row at that place becomes *downloaded*; else a new *downloaded* row from
    its tags, named by no source. Genre state is *has* when the file has a genre, else *waiting*
    (*none found* stays). A *downloaded* row whose file was not seen becomes *wanted* when a
    source names it and leaves otherwise. It is called at start only (F11).
  - **Selection** (library, whole library or these sources): the downloaded songs it names, each
    once, with their files. This is what a destination is sent.
  - **Destinations**: remember one (identity, kind, name, choices, library last synced, free
    space and size); record, with the time, which of one library's songs a sync looked for there
    and found or wrote, and which it looked for and did not find: only those songs' records
    change, and songs it did not look for, and other libraries' songs, stay as recorded; note a file a sync out wrote, with the time.
  - **Review and attention**: held songs with candidates, reasons and sources (one source's on
    request); held and failed songs with reasons.
  - **Session**: set and clear each piece of session state; add and dismiss a notice.
  - **The state** (library, the time now): everything F11 lists, in one read. A destination's
    remembered choices, the library last synced there and the libraries' names are read from the
    durable rows; nobody writes them back as session state.
- **One-time import**: when `state.toml`, `review.toml` or `pending_enrichment.toml` are beside
  the store they are read (`serde`, `toml`) through the calls above (ticked lists → ticked
  sources; never songs → never keys; devices and the Convert choice → destinations; held songs
  with candidates and sources; queued songs' genre states) and each is renamed `<name>.imported`.
  One that cannot be read stops the app with an error naming it; nothing is renamed.
- **Not:** no trait over the store, no mock, no second writer, no table reached from outside, no
  stored path for a song not downloaded, no session state left in the file, no history, no
  storing of audio, no deleting of a music file.

## Systems
- `sdl` runs on macOS and Linux. Linux is supported for building and running it; development
  and testing are mainly on macOS. What differs between them lives in two places only: the secret
  store, which `keyring` picks (F4), and the players' adapters in `sdl-devices` (F10).
- Everything else is the same code on both: the browser is opened with the `open` crate, outside
  tools run through H1, the config and store are in `~/.config/sdl`, and `music_root` defaults
  to `~/Music`.
- **Not:** no code chosen by system outside those two places, no Windows.

## Shared helpers
- **H1. Process runner** (`sdl-core`): one function runs an outside tool and returns what it
  printed. `tokio::process::Command`, stdin closed, output piped, `.process_group(0)`,
  `.kill_on_drop(true)`, and a guard that kills the group (`rustix`) when dropped. Errors: not
  found (naming it); failed (the last `ERROR:` line of stderr, else its last non-empty line, else
  stdout's, else the exit code); I/O.
- **H2. Landing** (`sdl-core`): one function puts a finished temp file at its place and never
  replaces one: in the library `tempfile`'s `persist_noclobber`; at a destination, check then
  rename (FAT32 refuses the first, os error 45). Both answer *written* or *already there*. One
  function writes a small file whole (temp file in the same folder, synced, renamed over).
- **H4. Stage loop** (`sdl-tasks`): F11's one loop.
- **H5. Converter** (`sdl-library`): F9's one call.
- **H6. Sources** (`sdl-tasks`): F4's one question and sources sync.
- **H7. Scratch area** (`sdl-core`): one module owns `<music_root>/.sdl-tmp/`. It hands out a temp
  folder that removes itself when dropped, and removes the area when the last one goes.

## Config: `~/.config/sdl/config.toml`
`client_id`, `music_root` (default `~/Music`, `~` expanded), `my_library` (default `Me`),
`download_jobs` (default 4, 0 is an error), `animations` (default true). Unknown keys are ignored.
A missing or malformed file is a plain error naming the path, printed before the screen starts.
`config.example.toml` at the repo root.

## Workspace
Edition 2024, `resolver = "3"`. Each crate is one deep module with a small interface:
- `sdl-core`: the shared types (wanted song, source, page, stage, route, outcomes, destination,
  the state, the commands, the handle), config, place rules, H1, H2, H7.
- `sdl-store`: F14. `sdl-spotify`: F4's Spotify source. `sdl-youtube`: match, fetch, links.
- `sdl-library`: tags, genres, playlist writing, the converter. Its test helpers are not part of
  its public interface (a feature only tests turn on).
- `sdl-devices`: players, destination sync, import (uses `sdl-library`).
- `sdl-tasks`: the runner, the stage loop, sources sync, intake, sync out, the tools check.
- `sdl-form`: the form kit, knowing nothing of this app.
- `sdl`: screen, popups, forms, event loop, and `main`.
`sdl-store` and the leaf crates depend on `sdl-core` only (`sdl-devices` also on `sdl-library`);
`sdl-tasks` on all of them; `sdl`'s screen code on `sdl-form` and `sdl-core` only. `main` alone
uses `sdl-tasks`, to make the runner and hand its handle to the screen. Errors: `thiserror` in
libraries, `color-eyre` in the binary.

## Tests
- Tests check behaviour through a public interface and are written only at these seams: **the
  store's calls** (SQLite in memory, temp folders; never a table read directly); **the stage
  loop** (over a store in memory or a fixed list, plain functions as jobs); **the home screen**
  (build a state, draw it into ratatui's `TestBackend`, check what is drawn and where; send a key
  or click, check the commands); **the form kit** (a description and an input in, a reaction
  out); **the runner through its handle** (commands in, the state out, stand-in jobs and
  sources); and each leaf module's own interface (a source's pages from recorded tool output,
  intake's outcome, a destination sync in temp folders, tags, genres' parts that need no network,
  matching, the converter, playlist writing, place rules, and a players adapter's reading of its
  system's answers). A players adapter's tests are built and run only on its own system.
- A plain function as a job and a source that lists a fixed set of songs are allowed stand-ins.
  No test invents what Spotify, YouTube or MusicBrainz would answer.
- Expected values come from this spec or a worked example, never from the code's own arithmetic.
  Tests return `Result` and use `?`.

## Build standard (`fleet-47/Gen.v2`)
- Fenix stable. The global cargo config supplies profiles, rustflags, lint levels (in
  `build.rustflags`, so every build enforces them) and the clippy config; the repo's `.cargo/` is
  a copy without machine paths. No `rustfmt.toml`, no `[lints]` table, no other overrides.
- Gate: `cargo fmt --all`, `cargo lint`, `mise x -- cargo test --workspace --all-targets
  --all-features --locked`; `mise run gate` runs the same three, with the format step only
  checking, and is what CI runs. No lint flag is typed on a command. While a rebuild has the workspace
  broken, a lane gates its own crates with the same commands and `-p <crate>`.
- No `#[allow]`, no `#[expect]`, no `unsafe` in the workspace's own code.

## mise
- `.mise/config.toml` holds the tools (yt-dlp, ffmpeg, deno; all `latest`, no lock file) and
  every task. A task is defined once and is the only place its commands are written.
- **Where the toolchain comes from** is one value, `[vars] in_flake`, put before every `cargo`
  and `nix`-shell command of a task (`{{vars.in_flake}}cargo …`). It is empty in
  `.mise/config.toml`, so a task uses the toolchain already on the machine. The mise environment
  `flake` (`.mise/config.flake.toml`) sets it to `nix develop --no-write-lock-file --command `,
  and the environment `nixos` (`.mise/config.nixos.toml`) to `nix develop .#nixos
  --no-write-lock-file --command `. No task looks at
  which machine it is on.
- **Tasks:**
  - `tui`: runs `$SHIP_ROOT/outputs/cargo/target/release/sdl` with the tools on `PATH`.
  - `gate`: `cargo fmt --all --check`, `cargo lint`, `cargo test --workspace --all-targets
    --all-features --locked`, in that order, stopping at the first that fails.
  - `release-build`: `cargo build --release --locked -p sdl` with `RUSTFLAGS` set to the rustc
    lint levels alone (`-D warnings -F unsafe_code`). `RUSTFLAGS` replaces `build.rustflags`
    whole, which is how `target-cpu=native` is left out: a release binary is built for its
    target's generic baseline.
  - `release-package`: writes `dist/sdl-<tag>-<target triple>.tar.gz` holding the `sdl` binary,
    and its SHA-256 beside it as `<the same name>.sha256`.
  - `release-create`: creates the GitHub release for the tag (`gh release create`, notes
    generated by GitHub) when there is none (`gh release view` finds none). Its notes begin
    with how to allow the macOS binary, which is not notarized: `xattr -d com.apple.quarantine
    sdl` (`--notes`, which `gh` puts before the generated notes).
  - `release-upload`: uploads what is in `dist/` to the tag's release (`gh release upload`,
    replacing a file of the same name).
  - `release-tag <version>`: sets the tag `v<version>` on `main` and pushes it.
- **Not:** no task that detects CI or the system, no command of a task repeated in a workflow
  file, no pinned tool versions.

## Flake (`flake.nix`)
- Inputs, and no others: `nixpkgs` (`nixpkgs-unstable`), `fenix` (following `nixpkgs`), `crane`.
  Systems: `aarch64-darwin`, `x86_64-linux`.
- **Nothing is locked.** There is no `flake.lock` in the repo (`.gitignore` names it), so every
  run takes the newest of each input and the toolchain floats with fenix's updates.
- **The toolchain** is fenix nightly: `fenix.packages.<system>.complete.withComponents` (every component from one nightly) with
  `cargo`, `clippy`, `llvm-tools-preview`, `rust-src`, `rustc`, `rustfmt` (Gen.v2's component
  list, `Jefferies/nix/rust-toolchain.nix` there).
- `devShells.default`: the toolchain and nothing else (`mkShellNoCC`). The machine's own linker
  links, so what is built runs without Nix.
- `devShells.nixos`: the toolchain, mise and Nix's C compiler (`mkShell`), for a machine with no
  linker of its own.
- `packages.default`: `sdl`, built with `crane` on that toolchain (`overrideToolchain`,
  `buildDepsOnly`, then `buildPackage`), for its target's generic baseline (the same
  `RUSTFLAGS` as `release-build`), tests not run (the gate runs them). This is how a NixOS
  machine gets `sdl`. It does not hold yt-dlp, ffmpeg or deno: mise supplies them (F13).
- **Not:** no NixOS module, no overlay, no bundled tools, no fetch of Gen.v2.

## CI (`.github/workflows/`)
- Every job starts the same way: check out the repo, install Nix
  (`DeterminateSystems/nix-installer-action`), install mise and its tools (`jdx/mise-action`
  with `mise_env: flake`). Every step after that is `mise run <task>` and nothing else.
- **`ci.yml`**, on every push and pull request, on `macos-latest` and `ubuntu-24.04`:
  `mise run gate`.
- **`release.yml`**, on a pushed tag `v*`, and by hand with the tag as its input. First one job:
  `mise run release-create`. Then, on `macos-latest` (`aarch64-apple-darwin`) and `ubuntu-24.04`
  (`x86_64-unknown-linux-gnu`): `mise run release-build`, `mise run release-package`,
  `mise run release-upload`. mise's cache is off in this workflow (`cache: false`, as
  `mise-action` advises for releases).
- The release workflow asks for `contents: write` on GitHub's own per-run token. No
  stored secret is used anywhere.
- **Not:** no command in a workflow file other than `mise run`, no build cache, no other
  action, no secret, no notarizing, no publishing to crates.io, no ARM Linux or Intel macOS
  build.
