# Develop, build and release — reference

## Set up

Requires Windows 10/11 x64, the Visual Studio C++ build tools / Windows SDK, and rustup: `rust-toolchain.toml` pins Rust 1.93.1 (what CI uses) with rustfmt and Clippy, and rustup installs it on first use. Keep the checkout outside OneDrive (the working copy is `C:\dev\stream-dlp`): `target/` and `dist/` grow to several GB. Download tools for development go in the gitignored `tools/` (a debug build falls back to it): use **Settings → Download tools** in the app, or `Setup tools.ps1`. Inno Setup for local installer builds goes in `tools/inno-setup`.

```powershell
cargo xtask check
cargo run
```

`cargo run` starts a debug build in Dev mode (see [dev-notes.md](dev-notes.md)). The UI and orchestration are Rust (`eframe`/`egui`); extraction is delegated to yt-dlp, media merging to FFmpeg, and JavaScript challenges to Deno. The app runs no web server or Electron runtime; the only hosted part is the optional [public feedback service](public-feedback.md).

## Build

```powershell
.\build.ps1
```

`cargo xtask check` runs formatting, Clippy, the Rust tests, and the Deno tests (`scripts/`, `services/` and the companion extension's `extension/`, using `tools/deno` or `deno` on PATH), exactly as CI does. `build.ps1` runs the Rust tests, then creates a ready-to-run portable folder, an app/setup ZIP, and `SHA256SUMS.txt` in `dist`. `-SkipTools` builds the app without downloading helpers; `-SkipTests` skips the tests. The portable folder and ZIP ship `README.md`, `LICENSE`, `THIRD-PARTY.md`, the Markdown files directly in `docs/` (the user guide and the Mac notes), not the subfolders, and the browser extension's folder `extension/` without its tests.

To also build the Windows installers, run `./build.ps1 -Installer -IsccPath 'tools\inno-setup\ISCC.exe'`. This builds the full installer and, from the same `installer/stream-dlp.iss` with `/DUpdateOnly`, the update installer without the tools, which refuses to install where stream-dlp is not installed yet. Uninstalling first runs `stream-dlp.exe --unregister-extension` to remove the companion extension's registration ([reference](chrome-extension.md#removal)). Installer builds require all helpers in the portable folder; `-SkipTools -Installer` reuses helpers already present there. The installer version comes from `Cargo.toml`. `scripts/make-icon.ps1` regenerates the multi-size app icon and PNG preview. `build.rs` embeds that icon and the app version into the Windows executable. Do not run the installers on a machine where stream-dlp is really installed; the Package check tests them.

If the existing portable executable is open, use `-PortableDirectory 'dist\stream-dlp-0.3.4'` to build a separate folder. Without `-SkipTools`, setup populates that folder's helpers as usual. The generated installer and ZIP use the selected portable folder.

## Develop and release

The Mac build produces a drag-to-Applications DMG and a fallback ZIP. To make a
DMG for an existing release on an Apple Silicon Mac, download that release's
trusted ZIP and use its published SHA-256 digest:

```sh
python3 scripts/build-macos.py --dmg-from-zip /path/to/release.zip --sha256 "$EXPECTED_SHA256"
```

This path preserves the app inside that ZIP, including its release version and
bundled tools. It runs the same mounted-image and copied-app checks as a fresh
build. See the [Mac installation and testing guide](../macos.md).

For v0.3.9, the Checks workflow has a manual `package_v039` option. It uses
the recorded digest of the published ZIP and uploads the verified image and
checksum in a separate `stream-dlp-v0.3.9-macOS-arm64-dmg` Actions artifact.

- Local pipeline: `cargo xtask pipeline` builds the app (`cargo build --bin stream-dlp`), then runs, one at a time by their exact names, the ignored tests that need only the bundled tools, the built app and localhost: `local_download_pipeline_saves_playable_file`, `other_sites_local_fixtures_inspect_and_download`, `scoped_cookies_follow_helper_request_rules`, `local_library_probe_checks_real_video_and_invalid_files`, `local_playback_decodes_seeks_and_stops`, `local_player_plays_pauses_seeks_and_ends` (the in-app player on generated clips, through the default sound output at no volume, [reference](in-app-playback.md#tests)) and `built_app_host_mode_relays_framed_messages` (runs the built executable in the extension's host mode, directly and through `cmd /d /c`; set `STREAM_DLP_HOST_EXE` when running it by hand to test another build, such as a release one). It removes every `STREAM_DLP_*` variable from their environment, so they never read a folder or link of yours, and fails if a listed test no longer exists or a run does not pass exactly one test. CI cannot run them (the Checks workflow has no helpers), so a change under `src/engine/` or `src/media/` needs a passing local run (AGENTS.md). Tests that need the network, an account, a browser profile, your own files or the local feedback service stay out; run those by name as described under Verification. So does `live_browser_extension_session`, which writes this user's real native messaging registration for a browser you drive by hand ([reference](chrome-extension.md#the-apps-side-without-the-window)).
- Tool versions: `cargo xtask tools` prints the versions of the bundled yt-dlp, FFmpeg, FFprobe and Deno, and the release notes' last line.
- Checks: `cargo xtask check`. The **Checks** workflow runs it (and the Mac build) on every pushed branch and pull request. The Mac build keeps its FFmpeg build in the Actions cache until `scripts/setup-macos.py` changes, and retries failed helper downloads; `scripts/build-macos.py` retries `hdiutil create` up to four times, as it sometimes fails with "Resource busy" on a runner.
- Try a change on Windows without releasing: push a branch named `check/<anything>`. The **Package check** workflow builds both installers, checks that the packaged and the silently installed app can run their bundled tools (`--check-tools`), that the update installer refuses a first installation and then updates that installation in place, and attaches the installers, ZIP, and checksums to the run.
- Release: on a clean `main` with the next version's notes merged (below), `cargo xtask release <patch|minor|major>` (or an explicit newer `X.Y.Z`) first checks those notes, then bumps `Cargo.toml` and `Cargo.lock`, commits `build: bump version to X.Y.Z`, and tags `vX.Y.Z`. Then `git push --follow-tags`. The **Release** workflow builds both platforms from that tag. It verifies the Apple Silicon DMG and ZIP, checks the tag against `Cargo.toml`, tests Windows Dev mode in the release configuration, and checks both Windows installers. The draft requires the Windows setup, update installer, portable ZIP and `SHA256SUMS.txt`, plus the Mac DMG, ZIP and their SHA-256 sidecars. The standard Windows installer includes Dev mode (Ctrl+Shift+D), so it receives every Windows update. Edit the notes (the app shows them in its update dialog) and press **Publish**; installed apps only see published releases. There are no prereleases: try changes through Package check instead.
- Changelog: the GitHub release notes, kept as `docs/releases/release-X.Y.Z.md` (0.3.4 onwards in [docs/releases/](../releases/)). For every release after 0.8.0, their last line names the yt-dlp the release was tested with, exactly `Tested with yt-dlp 2026.08.19.` (the version `tools/yt-dlp --version` reports; `cargo xtask tools` prints the line). The app shows it at the end of the update dialog. `cargo xtask release` refuses, before changing anything, when the notes for the next version are missing, do not end with that line, or name another version than the bundled yt-dlp. Publish them with `gh release edit vX.Y.Z --notes-file docs/releases/release-X.Y.Z.md --draft=false --latest`.
- Commits: Conventional Commits; feature branches merged with `merge: <branch> (<what>)`.

## Verification

See the [v0.3.4 release notes](../releases/release-0.3.4.md) for release validation and
known acceptance limits.

The [R-02 Streamable decision](../research/streamable-feasibility.md) selects the
browser-assisted sharing workflow. Authorized guest website uploads of synthetic
and existing downloaded clips processed and played successfully. Direct uploads
remain blocked by the official read-only API. Signed-in website acceptance
remains open.

`cargo test --locked local_library_probe -- --ignored --nocapture` checks a real
generated video and invalid files through FFprobe, including Unicode filenames
and cancellation. Set `STREAM_DLP_VIDEO_TEST_FOLDER` only to a folder you explicitly
want this test to read to additionally scan and probe its first two videos.

Browser-session research is recorded in [the R-01 spike](../research/browser-session-spike.md).
`python scripts/browser_session_spike.py --yt-dlp tools/yt-dlp.exe` probes only
disposable synthetic profiles without a media URL. It does not read your browser
profiles or establish automatic browser-import support. Repeat `--yt-dlp` with a
verified candidate executable to compare helper versions.

`cargo test --locked` checks URL validation (including mobile and shared Shorts links), format filtering and ordering, audio selection (each format's expected sound, `engine::Sound`: included, merged, none for a source whose every stream reports no audio, or unknown for a direct file; a saved file that should have sound but has no audio stream, checked with FFprobe, or a failed merge is `EngineError::MissingAudio`), progress parsing, session validation and domain filtering, temporary-file cleanup, and preservation of the original export. `cargo clippy --all-targets --locked -- -D warnings` checks code quality.

With the tools installed, `cargo test --locked local_download_pipeline -- --ignored --nocapture` generates a local DASH clip with separate audio/video, serves it on localhost, detects its formats, downloads and merges both streams through the production backend, and checks the saved MP4 with FFprobe. It then saves the same clip into a folder with non-ASCII names and into one whose path is longer than 260 characters, and checks both files. It supplies a synthetic YouTube session to both operations, checks those cookies are not sent to localhost, and verifies cancellation. Test artifacts remain in `test-output`.

Run `cargo test --locked scoped_cookies_follow_helper_request_rules -- --ignored` to exercise the production command builder and bundled yt-dlp against synthetic offline metadata. It checks domain, path, secure transport, and expiry when selecting cookies for a media URL.

The optional anonymous live YouTube test is `cargo test --locked youtube_download -- --ignored --nocapture`. Set `STREAM_DLP_TEST_URL` to override the short public test video. During development, YouTube required bot verification on this connection, so the anonymous live test could not finish. Authenticated YouTube access requires a real user-supplied session and has not been verified here. The local pipeline and synthetic session integration tests exercise the engine and session handling without reading any user's browser data.

X post inspection offers direct HTTPS MP4 variants from the Twitter extractor.
Playlist entries retain their one-based position and media ID. Download passes
both to yt-dlp so a changed post cannot silently save another entry. In v0.6.0,
X inspection and downloads can use an imported X session. The live test supplies
a synthetic YouTube session, which the command builder excludes for X. Set
`STREAM_DLP_X_TEST_URL` locally and `STREAM_DLP_X_TEST_CASE` to `single`,
`multi` (selects entry two), `photo`, `login` (expects an explicit X sign-in
error), or `animated` (checks for a silent,
multi-frame MP4). Run
`cargo test --locked x_authorized_production_pipeline -- --ignored`.

For a post or page with several videos, set `STREAM_DLP_BATCH_TEST_URL` to a permitted one (2 to 25 videos) and run `cargo test --locked live_post_saves_every_listed_video -- --ignored --nocapture`: it inspects the link and saves every listed video through the download-all batch ([reference](download-all.md#tests)).

For Facebook acceptance, set `STREAM_DLP_FACEBOOK_TEST_URL` to a permitted video with sound and run `cargo test --locked facebook_authorized_production_pipeline -- --ignored`. It inspects through the app backend, downloads one format and decodes both streams.

For Instagram, set `STREAM_DLP_INSTAGRAM_TEST_URL` to a permitted sample and run `cargo test --locked instagram_authorized_production_pipeline -- --ignored`. `STREAM_DLP_INSTAGRAM_TEST_CASE` accepts `single` (a clip with audio), `carousel` (save the second selectable video), or `photo` (expect no downloadable video). The app keeps the selected playlist position and verifies its media ID on download.

## Source layout

- `src/main.rs`: arguments (`--check-tools`, `--dev-mode`, `--unregister-extension` for the Windows uninstaller, and host mode when Chrome, Edge or Firefox starts the app for the extension) and the window.
- `src/app/`: the UI only. `mod.rs` holds the state, sidebar and frame loop; `theme.rs` the colors and shared widgets; one module per page or panel (`download`, `batch` for downloading every video of a multi-video post one after another ([reference](download-all.md)), `session_panel`, `extension_panel` for Dev mode's experimental Chrome/Edge extension connection, `settings`, `browser_extension` for the Settings card that sets up the browser button, `gif`, `videos`, and `recent` for the recent-downloads section and its setting), the `preview` widget for posters and thumbnails, and the `player` widget that plays a video in place ([reference](in-app-playback.md)); `dev/` Dev mode and the dev notes panel.
- `src/browser.rs` (no egui): downloads asked for by the browser extension, served by the app in host mode without a window: the requests and replies, and the conversation that inspects a page and saves a video to the Downloads folder ([reference](browser-extension.md)).
- `src/feedback.rs`: public feedback: the typed context, text rules and requests; its UI is `src/app/feedback.rs`, its service `services/feedback/` ([reference](public-feedback.md)).
- `src/usage.rs` (no pages): opt-in usage reports from the Mac version: the typed events, their counts and sending; its UI is `src/app/usage.rs`, its service `services/feedback/` ([reference](usage-reports.md)).
- `src/history.rs` (no egui): the optional recent-download list: `history.json`, its four-field entries, load, save, record, remove and clear; its UI is `src/app/recent.rs` ([reference](download-history.md)).
- `src/dev/` (no egui): the settings file, the Dev mode setting, the recent-errors log and the dev notes file.
- `src/engine/` (no egui): `sources/` has the per-site rules for YouTube, TikTok, X/Twitter, Facebook and Instagram (link normalization, share links, offered formats, error explanations), and `other.rs` for every other site: its link and destination policy, redirects and limits ([reference](other-sites.md)); `media.rs` the video details and formats; `ytdlp.rs` inspection, download and progress; `guard.rs` the destination guard, a loopback proxy that checks every request the helpers make for another site ([reference](other-sites.md#destination-guard-for-nested-requests)); `error.rs` the typed `EngineError`.
- `src/media/` (no egui): GIF encoding, preview frames, and listing and checking local videos with FFmpeg and FFprobe; `playback.rs` decodes a video's frames for the player and `audio.rs` plays its sound (the wave output on Windows, an Audio Queue on macOS).
- `src/process.rs`: how every helper runs: no console window, cancellation, time and output limits, and stopping the whole process tree; `Running` is a helper read while it runs, for playback.
- `src/tools/`: where the bundled helpers are, whether they are all there, and `--check-tools`; `update.rs` installs and updates them from their GitHub releases, as `Setup tools.ps1` does.
- `src/session/`: session cookie validation, per-platform domain filtering and disposable working files, with the startup sweep of files a crash left (`stale.rs`, [reference](session-files.md)); Firefox profile import (`firefox.rs`); the browser extension's host side (`chrome/`: frames, host mode and its callers, per-user registration with Chrome, Edge and Firefox, and for the experimental Chrome/Edge session import the messages, cookie re-filtering, the authenticated host ↔ app channel and the app's bridge, [reference](chrome-extension.md)); the export guide's folders (`export.rs`).
- `src/update/`: app updates. `release.rs` reads the latest GitHub release and picks the installer; `installer.rs` downloads and starts it; `mod.rs` holds the hourly check and background download.
- `src/net.rs`: HTTPS with the system's certificates and proxy, SHA-256-verified downloads, and the redirect probe for other sites.
- `src/streamable/`: the Streamable website handoff and experimental upload automation.
- `src/platform.rs`: opening folders, files and links.
- `Setup tools.ps1`: verified installation and update of external tools.
- `build.ps1`: tests, release build, portable packaging, checksums.
- `extension/`: the browser extension for Chrome, Edge and Firefox (Manifest V3), tested with Deno: downloading the video on the current page ([reference](browser-extension.md)) and the experimental session import ([reference](chrome-extension.md)). `build.ps1` ships it in the packages.
- `services/feedback/`: the hosted public feedback service (a Cloudflare Worker), tested with Deno.
- `xtask/`: `cargo xtask check`, `pipeline` (`pipeline.rs`), `tools` (`tools.rs`) and `release`, whose release notes check is `notes.rs`.
- `.github/workflows/`: Checks, Package check, and Release.
