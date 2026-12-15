# Handoff: Spotify-DL (`sdl`)

Read first, end to end: `.agents/AGENTS.md` (rulings), `.fleet/docs/SPEC-tui.md` (the build
contract), `.fleet/docs/BACKLOG.md` (tasks waiting on a condition).

## Where it stands (2026-12-11)
- The rebuild is built: three stage cards (Sources → Library → Destinations), state in SQLite,
  one stage loop. Crates: `sdl-core` (contract), `sdl-store`, `sdl-spotify`, `sdl-youtube`,
  `sdl-library`, `sdl-devices`, `sdl-tasks`, `sdl-form`, `sdl` (screen).
- The gate passes: `cargo fmt --all`, `cargo lint`, and
  `mise x -- cargo test --workspace --all-targets --all-features --locked` (473 tests, five clean
  runs in a row on 2026-12-11).
- The release binary (`$SHIP_ROOT/outputs/cargo/target/release/sdl`, started with `mise run tui`)
  was built on 2026-12-11 from jj change `nvnykkrr`. Yazid is live-testing it. Everything since
  the rebuild is committed locally and **not pushed**.
- Yazid's first words on this build: the large digits are "fine i guess, but not as clean as i'd
  like. Acceptable for now."

## What moved since the rebuild (2026-12-07 to 12-11)
- Fixes for the red team's five defects and the "known and not fixed" list; start-up reconcile
  runs as a task; destination counts recorded per file as written.
- Deepening pass: `sdl-tasks` runner split into `runner/{ctx,destinations_form,eject,
  sources_form,stages,start,tools}.rs`; `Parts::live(config)`; the screen crate no longer depends
  on the store or devices crates.
- Visual pass, then the UI/UX red team of 2026-12-08, accepted as a whole and built (defects A1
  to A19, improvements B1 to B18, Review at one key per song, no key rows on cards). The spec's
  F1, F2, F8 and F10 describe what was built.
- Large totals: a digit widget of our own, shapes traced from a rounded bold typeface, drawn in
  sextant and smooth-wedge characters (`crates/sdl/src/view/digits.rs`).
- Matching (after live searches for 23 held songs): artists compared with accents folded and a
  leading "The" dropped, credit lines and featured names count, unlinked artists are read; held
  songs are searched again when a sources sync starts.
- A hang in the test run was a race in three sync-out tests (a pipe opened to write with no
  reader); fixed in the tests. The app was not affected.

## Open, in order

### 1. CI, release builds and Linux (ruled 2026-12-11, first order of business)
Ruling in `.agents/AGENTS.md` ("Linux, CI and releases"). Remote: `origin`,
`github.com/fleet-47/Music-Manager`; there is no `.github/` folder yet. Three parts:
- **CI on GitHub**: the gate on every push (`cargo fmt --all --check`, `cargo lint`, the
  workspace tests), on macOS and Linux runners. The tests need yt-dlp, ffmpeg and deno (mise
  supplies them locally). The repo's own `.cargo/config.toml` holds the lint levels and
  profiles, so a runner needs no machine config; the toolchain here is fenix stable, and what CI
  installs in its place is to be decided.
- **Release builds**: binaries for macOS and Linux attached to a GitHub release. Trigger (tag or
  manual), targets (which architectures) and whether the macOS binary is signed are not decided.
- **Linux compatibility**, by moving macOS-only code to crates that pick the system's service
  themselves. Read these first; they are every place that names macOS:
  - `crates/sdl-spotify/src/keychain.rs`: already on the `keyring` crate (4.2), which is
    cross-platform, but only the Apple store is installed. Linux needs its store enabled
    (Secret Service or the kernel keyring; check `keyring` 4's documentation for the feature
    and store names) and a ruling on what happens on a Linux machine with no secret service.
  - `crates/sdl-devices/src/{volumes,eject,lib}.rs`, `crates/sdl-core/src/device.rs`: drives
    are listed, mounted and ejected by running `diskutil`. Find a crate that lists removable
    drives and mounts and ejects on both systems. Not researched: no candidate is confirmed. If
    none covers mounting and ejecting, the fallback to put to Yazid is one seam in
    `sdl-devices` with an adapter per system (`diskutil`; UDisks2 on Linux).
  - `crates/sdl-core/src/process.rs`, `crates/sdl-tasks/src/outside.rs`, `crates/sdl/src/keys.rs`:
    other macOS mentions (opening the browser, key names, `caffeinate`); check each.
  - The device clean-up list (`.Spotlight-V100`, `.Trashes`, `.fseventsd`, `._` files) is
    about what macOS writes; on Linux it is harmless but its notes on the form may not apply.
  - Tool install is through mise on both; the default `music_root` (`~/Music/<library>`) and
    the config folder (`~/.config/sdl`) already suit Linux.
- `linux` is a new spec section to write before building (build standard: nothing beyond the
  spec).

### 1b. Yazid's live test of the 2026-12-11 build
Feedback from it decides the next run. Things this build has never done live: held songs retried
at a sync (the `⚑` count drops at the start and climbs back); the new artist rule on the real
held list; sync-out progress on the Destinations card; Review at one key per song; `u` sync
again; the eject question's import count.

### 2. Candidates for the next run (to explore with Yazid, none ruled unless marked)
- **Large digits, cleaner.** Acceptable for now, not what he wants. The limit is the character
  grid: sextants give 2×3 cells per character, wedges smooth some diagonals. Not yet tried:
  octants (2×4, Rex draws them), taller digits, a different source typeface, or a terminal
  graphics protocol if Rex has one (not checked).
- **Recent-songs list** (wanted, ruled 2026-12-08, held until this build is tested): the most
  recently added songs, to sit beside Spotify. Needs a `recent` field in the state; where it
  goes on the screen is not designed.
- **Length gate 3 s → 5 s** (to weigh once the artist rule has been lived with). Of 23 held songs
  probed, 3 to 6 had only a length gap; "Bad, Bad Leroy Brown" is 183 s against 179 s.
- **Download pacing** (ruled 2026-11-23): stay a guest on YouTube, run as many downloads as go
  through, pull back on YouTube's rate-limit error ("This content isn't available, try again
  later"), then try more again. A search of `sdl-tasks` and the spec on 2026-12-11 found no such
  pull-back; treat it as not built until the stage loop is read.
- **Notice kinds, finished.** A Spotify rate limit is still recognised by comparing message text
  (`is_rate_limit` in `crates/sdl-tasks/src/sources_sync.rs`). The fix is a kind on `ErrorInfo`,
  set in `sdl-spotify`, with the struct literals in `sdl-youtube/src/link.rs` and
  `sdl-devices/src/import.rs` updated.
- **Mount at choose or at continue.** The build mounts a not-mounted player when it is chosen;
  the spec says at Continue. A design question, not decided.
- **Untagged imports** land at `Unsorted/<folder>/<file name>`: the orchestrator's choice, never
  confirmed by Yazid.
- **Test-first gaps.** Nine UI items were coded before their tests (A4, A7, A8, A9, A10, A19,
  B6, B7, B13). The tests exist and pass; none was seen red.
- **Sync-out progress calls** run SQLite work inside the stage loop's claim, settle and release
  on the async thread (as `note_written` and `record_holds` already did). Not measured as a
  problem.
- **The builders' open questions** (about 50, from the build runs) were never gone through. They
  are in the session transcripts only.
- The UI/UX red team's full report was in a session scratchpad and may be gone; its accepted
  items are in the spec and in the session transcript of 2026-12-08.

### 3. Housekeeping the rebuild left
- `.agents/AGENTS.md`: the Layout section still describes the crates before the rebuild.
- `.fleet/docs/architecture/architecture.ts` is not updated for the deepening pass (run
  `deno task build` there after editing).
- Instrumentals and other versions matching the vocal version: see `BACKLOG.md`.

### 4. Device work never run on the Disc
Carried from 2026-11-23; Yazid has since synced to a player with the rebuild, but these were not
checked one by one: the clean-up leaves no `.Trashes`, `.fseventsd`, `.Spotlight-V100` or new
`._` files; the eject countdown; a Finder eject during the countdown; mounting a "(not mounted)"
player from the form.
- Not confirmed on a real card: that an unmounted FAT volume reports the same UUID before and
  after mounting (remembered choices depend on it); the `EFI` filter; whether a card with no
  partition table is offered; whether an external macOS drive's system volumes are listed.
- If the card stays mounted after a sync, macOS can put `.fseventsd` or `.Spotlight-V100` back
  before a Finder eject.

### 5. Carried from the 2026-11-22 pre-release review (not rechecked against the rebuild)
- Two writers on one destination at once are not refused.
- Same-named playlists from separate runs sharing a file.
- An untagged file imported from a card's `Music` folder is copied back as
  `Music/Unsorted/Music/…`.
- Places that differ only in letter case count as two songs.
- Waiting for a measurement of yt-dlp's real answers (`sdl-youtube/src/link.rs`): several artists
  arriving as one "A, B"; items of a YouTube Music playlist link; a song link with `&list=`;
  `-f bestaudio` where only combined streams exist.
- No connect timeout on MusicBrainz: if IPv4 is the dead route and IPv6 the live one, the
  75-second wait returns. Offered on 2026-11-23, not ruled.
- The Wi-Fi fault of 2026-11-21 is closed unless it happens again. If it does, record the app's
  process tree, its connections (`lsof -i`) and the bytes on `en0` before and after Stop, with
  the link that was pasted, before naming a cause.

### 6. Opus on the Disc (Disco 3.6.1): covers and Now Playing
Measured with Disco's own scanner on a FAT32 image: title, artist, album, album artist and track
are read correctly from the library's Opus files. The faults are in Disco:
- Covers: Disco's art decoder reads MP3, FLAC, M4A and WAV only (`ui/tools/diskos_artdec.c:14`
  in `Snowsky-DAC/disco-v3.6.1/src`), so no cover inside an Opus file is shown.
- Now Playing: Yazid sees the file name with `.opus` as the title and no album. Disco's swap to
  the tag title (`ui/ipc.c:113`) is not taking effect on his Disc and none exists for album. The
  cause is not found; it needs the Disc's `song.db`.
- Yazid is open to patching Disco and keeping the patch as stacked jj changes. Not started;
  waiting for him to open it as its own thread.
- Without a patch, a device format of M4A gets covers at the cost of a re-encode.

### 7. Decisions waiting for Yazid
- Push the local commits to GitHub.
- MusicBrainz request count: exact genres (two requests a song plus one per album, the current
  code) or the search's top tag (one request, less exact).
- Whether the repo's `.cargo/config.toml` should be a literal copy of the global one.
- How `sdl` is installed and started, after the full live run.
- The 36 agent decisions listed in chat on 2026-11-21, parked until after live testing.

## Carried forward (not part of this build)
- **Global secret-provisioning task** (requested 2026-11-17): a global mise task that either
  creates a new Bitwarden item or takes an existing item name, and provisions it for the current
  project (reference in `.fnox.toml` plus the fnox sync cache). Findings: mise's global tasks dir
  here is `~/.config/mise/tasks/` and global tasks cannot list `secrets`; mise has no
  secret-provisioning command; fnox cannot add a vault reference and its Bitwarden provider is
  read-only, so creating items needs `bw create item`; one task process can run
  `BW_SESSION="$(bw unlock --raw)" fnox sync …; bw lock` without exporting the session.
  Unanswered: plain file or fleet flake (`bridge/`); task name. Requirement (2026-11-18): two
  pathways, select an existing Bitwarden secret, or generate one stored locally and in Bitwarden,
  both zero-trust. **Open question for Yazid: what "zero trust" means here.** Proposed reading,
  not confirmed: secret values never appear in agent context, command arguments, shell history,
  exported environment variables or plaintext files; a generated value is created inside the
  task process and piped straight to Bitwarden and to fnox's Secure Enclave cache; the Bitwarden
  session key lives only inside the one task process, which locks the vault on exit.
- `sdl` itself uses no secret: PKCE sign-in with the client ID only, refresh token in the
  Keychain.

## Working on this repo
- Toolchain: fenix nightly from the Nix profile, the `cargo` on `PATH` (ruled 2026-12-15). Nix
  commands may be run in this repo. The gate is `mise run gate`; tests need mise's tools (real
  ffmpeg).
- Never type lint flags on a cargo command; the gate is `cargo lint`.
- Run the workspace tests under a time limit (they take about a minute): a hung test otherwise
  waits for ever.
- Never run `cargo build --release` or touch `~/Music` and `~/.config/sdl` while an `sdl` is
  running. Reading them is fine; to query the store, copy `sdl.db` elsewhere first.
- VCS is jj; a hook blocks `git` commands. A hook refuses commit messages over 20 words.
  Described commits are immutable: fixes go in new changes.
- Driving the real binary: never start a sources sync (it can open Yazid's browser on Spotify's
  sign-in page), use a temp HOME, and check `diskutil list external` before opening the
  Destinations form. No agent runs a mutating `diskutil` or `hdiutil` verb on a real drive.
- No agent or workflow is dispatched without Yazid's explicit go. Sizing (2026-11-21): small
  fixes in session with a gate run; one feature is one or two builders on a short brief;
  workflows are for rebuilds only. Agents that touch the same files run one after another.
- Terminal is Rex: it draws quadrants, sextants, wedges and octants.
- Diagnosis: check the surface Yazid names first, measure before naming a cause, and say plainly
  when a cause is not found.
