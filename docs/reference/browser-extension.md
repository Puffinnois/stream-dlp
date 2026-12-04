# Download from the browser (extension) — reference

Roadmap item B-01. The extension in `extension/` adds a stream-dlp button to Chrome, Edge and
Firefox. Clicking it on a page sends that page's address to the stream-dlp installed on the same
computer, which finds the video and saves it to the Downloads folder. The app's window does not
open and the app need not be running. Windows only.

Status (2026-12-04): **built, not yet run in a real browser.** The Rust and Deno tests pass and
the built app was driven by hand in host mode ([below](#tests)). Nobody has loaded this version
in Chrome, Edge or Firefox, and no video has been saved through it from a browser. The
[acceptance checklist](#acceptance-checklist) is open.

The same extension still carries the experimental YouTube session import for Dev mode
([chrome-extension.md](chrome-extension.md)), now on its options page.

## How it works

```
Browser (Chrome, Edge, Firefox)              stream-dlp.exe (host mode, started by the browser)
popup ── background script ── connectNative ──▶ stdin/stdout, framed JSON
 the active tab's address                        engine: yt-dlp, FFmpeg → Downloads folder
```

1. Once, in the app: **Settings → Download from your browser → Set up the browser button**
   registers the app's executable as a native messaging host for the current Windows user, for
   all three browsers (`session::chrome::registry`), and shows the steps to add the button.
2. The person clicks the button on a video page. The popup reads the active tab's address
   (`activeTab`, granted by the click) and hands it to the background script (`download.js`),
   which opens a native messaging port and sends `inspect`.
3. The browser starts `stream-dlp.exe` in host mode (`session::chrome::host`). The first message
   decides what the host does: a download request is served by the host itself
   (`src/browser.rs`); the session import's `hello` is relayed to the running app as before.
4. The host validates the address with `engine::parse_link` (the same rules as a pasted link),
   inspects it with `engine::inspect`, and answers `found`: each video's title, creator,
   duration, site and its qualities (one per resolution, best first).
5. **Download** sends `download` with the positions of the video and quality in that list. The
   host saves it with `engine::download` into the user's Downloads folder, reports `progress`,
   `finishing` (merging) and `saved`, and records it in recent downloads when that list is on.
6. **Play** and **Show in folder** act on the file the host just saved. The background script
   closes the port five minutes after the last activity; the host then exits.

A download continues with the popup closed, as long as the browser stays open: the open port
keeps Chrome's service worker alive, and closing the port (browser exit) cancels the download and
stops the helpers.

## Messages

Frames as in [chrome-extension.md](chrome-extension.md#messages). Unknown types and fields are
refused, and anything that is not a request ends the host.

- Extension → host: `{"type":"inspect","protocol":1,"url":"…"}`,
  `{"type":"download","video":0,"quality":0}`, `{"type":"cancel"}`, `{"type":"show"}`,
  `{"type":"play"}`.
- Host → extension: `found` (`videos`: `title`, `creator`, `duration`, `site`, `qualities`),
  `working` (a heartbeat every 5 s while busy and silent), `progress` (`fraction` 0–1,
  `detail`), `finishing`, `saved` (`name`, `folder`), `failed` (`message`), `cancelled`.

`PROTOCOL` in `src/browser.rs` and `extension/download.js` must match (a test checks); a
different version is refused with a message.

## What the extension may do

- Permissions at install: `activeTab` and `nativeMessaging`. No host permissions, no content
  scripts, no storage, no network requests, no remote code. It learns a page's address only when
  its button is clicked on that page. `cookies` and `*://*.youtube.com/*` are optional and asked
  for only by the Dev mode session page.
- The extension never sends a path, a folder, a format ID or a command. `download`, `show` and
  `play` refer to what the host itself listed or saved.
- The host is outside the browser's sandbox, so it treats the extension as untrusted: the
  address goes through the link policy (http/https, no credentials or ports, lookalikes refused,
  Other sites through the destination guard and never with a session).
- No session is used. A video that needs sign-in fails with a message pointing at the app.
- The host writes no log. The only files are the download itself and, when the person keeps
  one, the recent-downloads entry.

## Callers and registration

One host name (`com.stream_dlp.youtube_session`, kept from the prototype), two manifests in
`%LOCALAPPDATA%\stream-dlp\native-host\`:

| Browser | Key under `HKCU\Software\` | Manifest | Allows |
| --- | --- | --- | --- |
| Chrome | `Google\Chrome\NativeMessagingHosts\<name>` | `<name>.json` | `allowed_origins`: `chrome-extension://edngekgkkjhaoohkfddejaoohfaggiac/` |
| Edge | `Microsoft\Edge\NativeMessagingHosts\<name>` | the same | the same |
| Firefox | `Mozilla\NativeMessagingHosts\<name>` | `<name>.firefox.json` | `allowed_extensions`: `extension@stream-dlp` |

Chrome and Edge start the host with the origin and `--parent-window=<n>`; Firefox with the
manifest's path and the add-on ID ([MDN](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/Native_messaging)).
`host::caller` accepts exactly those forms and nothing else. A Firefox caller may only download.

**Disconnect my browsers** in Settings, and uninstalling ([removal](chrome-extension.md#removal)),
delete the three keys and both manifests. Dev mode's Connect still registers; its Disconnect no
longer removes the registration, because downloads use it.

## One folder for three browsers

`extension/manifest.json` is Manifest V3 with `background.service_worker` (Chrome, Edge) and
`background.page` (Firefox, which has no extension service workers; Chrome 121+ ignores the
key), `browser_specific_settings.gecko.id` for Firefox (Chrome ignores it) and the public `key`
that fixes the Chrome and Edge ID. Minimum versions: Chrome and Edge 121, Firefox 128.

`build.ps1` copies the folder (without tests and README) into the portable folder and ZIP, and
the installer puts it in `{app}\extension`. `session::chrome::extension_folder` finds it next to
the executable; a debug build falls back to the source checkout.

## Limits

- **Installing it is not simple.** Chrome and Edge need Developer mode and **Load unpacked**,
  and warn about developer-mode extensions. Release Firefox installs only extensions signed by
  Mozilla, so the folder can only be loaded as a temporary add-on that Firefox removes when it
  closes. One-click installation needs a signed Firefox add-on (a Mozilla account) and store
  listings for Chrome and Edge, whose policies restrict video downloaders
  ([estimate](chrome-extension.md#distribution-and-maintenance-estimate-november-20-2026)).
- **Sign-in.** On 2026-12-04 YouTube answered a public video with its sign-in check on this
  connection, so YouTube downloads from the extension may often end with the message to use the
  app. Using the browser's own session for the download is the open design question.
- Files go to the Downloads folder; there is no folder choice.
- One download at a time per browser profile; no download-all for multi-video posts.
- Firefox: whether the background page stays awake for a whole inspection and download is
  untested. The heartbeat and progress messages are meant to keep it awake.
- Windows only. The Mac app has no registration.
- An unpacked extension does not update itself: after an app update that changes `extension/`,
  the person reloads it on the browser's extensions page.

## Tests

- `src/browser.rs`: the conversation with stand-in engines (found list, download without a
  session, several videos, refused links and versions, missing tools, sign-in message, cancel,
  exact request shapes).
- `session::chrome::host` and `registry`: both callers' arguments, the three keys and two
  manifests, removal.
- `extension/download.test.js` (Deno, in `cargo xtask check`): the background logic with a fake
  browser.
- By hand, 2026-12-04, debug build on Windows 11: started with Chrome's and with Firefox's
  arguments, an address that is not a link answered `failed` and the host exited with 0 when its
  input closed; a session `hello` from a Firefox caller ended it with 1; a live inspection of a
  public YouTube video ran yt-dlp and returned the sign-in message.

## Acceptance checklist

Only a person can run this. Record browser and app versions; keep links, titles and screenshots
out of the repository (AGENTS.md).

1. Install a build that ships `extension/` (not on the development machine: use a Package check
   artifact on another machine or a portable folder).
2. Settings → **Set up the browser button**. Expect the steps to appear.
3. Chrome: follow the steps. Expect the stream-dlp button, and the ID
   `edngekgkkjhaoohkfddejaoohfaggiac` on `chrome://extensions`.
4. On a public video page of each supported site, click the button: expect the title and
   **Download**; press it; expect progress, then **Saved**, and the file in Downloads. Try
   **Play** and **Show in folder**.
5. Close the popup during a download and reopen it: expect the progress to continue.
6. Cancel a download: expect the popup to return to the video.
7. Click the button on a page without a video and on a browser page (`chrome://…`): expect a
   plain message.
8. A page with several videos: expect **Which video?**.
9. Close stream-dlp's window before all of the above: nothing may depend on it.
10. **Disconnect my browsers**, then click the button: expect the "not connected" message.
11. Repeat 3–10 in Edge and in Firefox (temporary add-on). In Firefox, also let a long download
    run with the popup closed.
