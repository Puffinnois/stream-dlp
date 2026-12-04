# stream-dlp browser extension

A Manifest V3 extension for Chrome, Edge and Firefox on Windows. Its button sends the address of
the page in front to the stream-dlp app installed on the same computer, which finds the video
and saves it to the Downloads folder. It is not in a store: the app's **Settings → Download from
your browser** sets it up and shows how to load this folder.

Its options page holds the experimental YouTube session import for the app's Dev mode (Chrome
and Edge).

How it works, what it may do and the acceptance checklists:
[docs/reference/browser-extension.md](../docs/reference/browser-extension.md) and
[docs/reference/chrome-extension.md](../docs/reference/chrome-extension.md).

Tests: `deno test --no-config --no-remote --no-prompt extension/` (part of `cargo xtask check`).
