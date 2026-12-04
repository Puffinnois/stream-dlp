// Downloading the video on the current page through the stream-dlp app on this computer.
// Kept free of the global `chrome` so Deno can test it with a fake. The extension only sends
// the page's address, when the person opens the popup; the app finds and saves the video.
// No page content is read, nothing is stored, and no network request is made from here.

export const HOST = "com.stream_dlp.youtube_session";
export const PROTOCOL = 1;
/// After this long with nothing running, the connection to the app is closed.
export const IDLE_MS = 5 * 60 * 1000;

const MESSAGES = {
  noPage: "Open a page with a video, then click this button again.",
  notSetUp: "stream-dlp is not connected to this browser yet. Open the stream-dlp app, go to Settings and press “Set up the browser button”. If you do not have the app, install it first.",
  cancelled: "Cancelled.",
  stopped: "stream-dlp stopped unexpectedly. Please try again.",
};

const BUSY = ["looking", "downloading", "finishing"];

/// The badge on the toolbar button for a view.
export function badge(view) {
  switch (view.phase) {
    case "downloading": return { text: `${Math.round((view.fraction ?? 0) * 100)}%`, color: "#2563eb" };
    case "finishing": return { text: "…", color: "#2563eb" };
    case "saved": return { text: "✓", color: "#15803d" };
    case "failed": return { text: "!", color: "#b91c1c" };
    default: return { text: "" };
  }
}

/// One download at a time. `onChange` receives the view the popup shows:
/// `{phase, url, videos, video, fraction, detail, name, folder, message}`.
export function createDownloader(api, onChange = () => {}, timers = { set: setTimeout, clear: clearTimeout }) {
  let port = null;
  let view = { phase: "idle" };
  let idle = null;

  const rest = () => {
    if (idle !== null) timers.clear(idle);
    idle = null;
    if (port && !BUSY.includes(view.phase)) {
      idle = timers.set(() => { idle = null; close(); set({ phase: "idle" }); }, IDLE_MS);
    }
  };

  const set = (next) => {
    view = next;
    rest();
    onChange(view);
  };

  const close = () => {
    if (port) {
      const old = port;
      port = null;
      try { old.disconnect(); } catch { /* already closed */ }
    }
  };

  function onMessage(message) {
    if (!message || typeof message !== "object") return;
    switch (message.type) {
      case "found":
        if (Array.isArray(message.videos) && message.videos.length > 0) {
          set({ phase: "ready", url: view.url, videos: message.videos });
        }
        break;
      case "progress":
        if (view.phase === "downloading" || view.phase === "finishing") {
          set({ ...view, phase: "downloading", fraction: Number(message.fraction) || 0, detail: String(message.detail ?? "") });
        }
        break;
      case "finishing":
        if (view.phase === "downloading") set({ ...view, phase: "finishing" });
        break;
      case "saved":
        set({ phase: "saved", url: view.url, name: String(message.name ?? ""), folder: String(message.folder ?? "") });
        break;
      case "failed":
        set({ phase: "failed", url: view.url, message: String(message.message ?? MESSAGES.stopped) });
        break;
      case "cancelled":
        if (view.videos) set({ phase: "ready", url: view.url, videos: view.videos });
        else set({ phase: "failed", url: view.url, message: MESSAGES.cancelled });
        break;
    }
  }

  function onDisconnect() {
    const error = api.runtime.lastError?.message ?? "";
    port = null;
    if (!BUSY.includes(view.phase)) return rest();
    const missing = /not found|forbidden|no such native application|not registered/i.test(error);
    set({ phase: "failed", url: view.url, message: missing ? MESSAGES.notSetUp : MESSAGES.stopped });
  }

  function post(message) {
    if (!port) {
      try {
        port = api.runtime.connectNative(HOST);
      } catch {
        port = null;
        set({ phase: "failed", url: view.url, message: MESSAGES.notSetUp });
        return false;
      }
      port.onMessage.addListener(onMessage);
      port.onDisconnect.addListener(onDisconnect);
    }
    try {
      port.postMessage(message);
    } catch {
      close();
      set({ phase: "failed", url: view.url, message: MESSAGES.stopped });
      return false;
    }
    return true;
  }

  function look(url) {
    view = { phase: "looking", url };
    if (post({ type: "inspect", protocol: PROTOCOL, url })) set(view);
  }

  /// The popup opened on a page. A running download, or what was already found or saved for
  /// this same page, stays as it is.
  function open(url) {
    if (BUSY.includes(view.phase)) return;
    if (typeof url !== "string" || !/^https?:\/\//i.test(url)) {
      if (view.phase !== "saved") set({ phase: "failed", message: MESSAGES.noPage });
      return;
    }
    if (view.url === url && (view.phase === "ready" || view.phase === "saved")) return rest();
    look(url);
  }

  function start(video, quality) {
    if (view.phase !== "ready") return;
    const chosen = view.videos[video];
    if (!Number.isInteger(quality) || !chosen || !(quality in chosen.qualities)) return;
    const next = { ...view, phase: "downloading", video, fraction: 0, detail: "" };
    if (post({ type: "download", video, quality })) set(next);
  }

  function cancel() {
    if (BUSY.includes(view.phase)) post({ type: "cancel" });
  }

  function retry() {
    if (view.phase === "failed" && view.url) look(view.url);
  }

  const act = (type) => () => {
    if (view.phase === "saved" && port) { post({ type }); rest(); }
  };

  return { open, start, cancel, retry, show: act("show"), play: act("play"), view: () => view };
}

/// Messages from the popup: only from this extension, only these requests. Returns whether the
/// message was one of them.
export function handleDownloadMessage(downloader, api, message, sender, reply) {
  if (sender?.id !== api.runtime.id || !message || typeof message !== "object") return false;
  switch (message.type) {
    case "dl:open": downloader.open(message.url); break;
    case "dl:start": downloader.start(message.video, message.quality); break;
    case "dl:cancel": downloader.cancel(); break;
    case "dl:retry": downloader.retry(); break;
    case "dl:show": downloader.show(); break;
    case "dl:play": downloader.play(); break;
    case "dl:view": break;
    default: return false;
  }
  reply(downloader.view());
  return true;
}
