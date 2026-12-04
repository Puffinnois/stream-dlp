import { badge, createDownloader, handleDownloadMessage, HOST, IDLE_MS, PROTOCOL } from "./download.js";

function assert(value, message = "assertion failed") { if (!value) throw new Error(message); }
function equal(a, b) { assert(JSON.stringify(a) === JSON.stringify(b), `${JSON.stringify(a)} !== ${JSON.stringify(b)}`); }

const PAGE = "https://videos.example.test/watch?id=7";
const VIDEO = { title: "Synthetic video", creator: "Someone", duration: "1:15", site: "YouTube", qualities: ["Best quality · 1080p", "360p"] };

/// A fake `chrome` whose native port records what is posted, and timers the test fires.
function fake({ missing = false } = {}) {
  const api = {
    connects: [],
    posted: [],
    port: null,
    timers: [],
    runtime: {
      id: "edngekgkkjhaoohkfddejaoohfaggiac",
      lastError: undefined,
      connectNative(name) {
        api.connects.push(name);
        const listeners = { message: [], disconnect: [] };
        api.port = {
          disconnected: false,
          postMessage: (m) => api.posted.push(JSON.parse(JSON.stringify(m))),
          disconnect() { this.disconnected = true; },
          onMessage: { addListener: (f) => listeners.message.push(f) },
          onDisconnect: { addListener: (f) => listeners.disconnect.push(f) },
          receive: (m) => listeners.message.forEach((f) => f(m)),
          drop: (error) => {
            api.runtime.lastError = error ? { message: error } : undefined;
            listeners.disconnect.forEach((f) => f());
          },
        };
        if (missing) queueMicrotask(() => api.port.drop("Specified native messaging host not found."));
        return api.port;
      },
    },
  };
  const timers = {
    set: (run, ms) => { api.timers.push({ run, ms }); return api.timers.length; },
    clear: (id) => { api.timers[id - 1] = null; },
  };
  const views = [];
  const downloader = createDownloader(api, (view) => views.push(view), timers);
  return { api, downloader, views };
}

Deno.test("opening the popup on a page asks the app for that page once", () => {
  const { api, downloader } = fake();
  downloader.open(PAGE);
  equal(api.connects, [HOST]);
  equal(api.posted, [{ type: "inspect", protocol: PROTOCOL, url: PAGE }]);
  equal(downloader.view(), { phase: "looking", url: PAGE });
  // Opening it again while the app looks changes nothing.
  downloader.open(PAGE);
  equal(api.posted.length, 1);
  api.port.receive({ type: "found", videos: [VIDEO] });
  equal(downloader.view(), { phase: "ready", url: PAGE, videos: [VIDEO] });
  // The same page again: what was found is still there, nothing is asked.
  downloader.open(PAGE);
  equal(api.posted.length, 1);
  // Another page is looked up afresh.
  downloader.open(PAGE + "8");
  equal(api.posted[1], { type: "inspect", protocol: PROTOCOL, url: PAGE + "8" });
});

Deno.test("a download shows progress, the saved file and its actions", () => {
  const { api, downloader, views } = fake();
  downloader.open(PAGE);
  api.port.receive({ type: "found", videos: [VIDEO] });
  // A video or quality that is not listed sends nothing.
  downloader.start(1, 0);
  downloader.start(0, 2);
  downloader.start(0, "0");
  equal(api.posted.length, 1);
  downloader.start(0, 1);
  equal(api.posted[1], { type: "download", video: 0, quality: 1 });
  equal(badge(downloader.view()).text, "0%");
  api.port.receive({ type: "progress", fraction: 0.42, detail: "1.00MiB/s · 00:05 remaining" });
  equal(downloader.view().fraction, 0.42);
  equal(badge(downloader.view()).text, "42%");
  // Another page cannot replace a running download.
  downloader.open(PAGE + "8");
  equal(api.posted.length, 2);
  api.port.receive({ type: "finishing" });
  equal(downloader.view().phase, "finishing");
  api.port.receive({ type: "working" });
  api.port.receive({ type: "saved", name: "video.mp4", folder: "C:\\Downloads" });
  equal(downloader.view(), { phase: "saved", url: PAGE, name: "video.mp4", folder: "C:\\Downloads" });
  equal(badge(downloader.view()).text, "✓");
  downloader.play();
  downloader.show();
  equal(api.posted.slice(2), [{ type: "play" }, { type: "show" }]);
  assert(views.length >= 5);
});

Deno.test("cancel goes to the app and returns to the found video", () => {
  const { api, downloader } = fake();
  downloader.cancel();
  equal(api.posted, []);
  downloader.open(PAGE);
  downloader.cancel();
  equal(api.posted[1], { type: "cancel" });
  api.port.receive({ type: "cancelled" });
  equal(downloader.view().phase, "failed");
  downloader.retry();
  api.port.receive({ type: "found", videos: [VIDEO] });
  downloader.start(0, 0);
  downloader.cancel();
  api.port.receive({ type: "cancelled" });
  equal(downloader.view(), { phase: "ready", url: PAGE, videos: [VIDEO] });
});

Deno.test("failures are shown with their message and can be tried again", async () => {
  const { api, downloader } = fake();
  downloader.open("chrome://extensions");
  equal(api.connects, []);
  equal(downloader.view().phase, "failed");
  assert(!downloader.view().url, "a page without an address cannot be retried");
  downloader.retry();
  equal(api.connects, []);

  downloader.open(PAGE);
  api.port.receive({ type: "failed", message: "This video is unavailable." });
  equal(downloader.view(), { phase: "failed", url: PAGE, message: "This video is unavailable." });
  equal(badge(downloader.view()).text, "!");
  downloader.retry();
  equal(api.posted[1], { type: "inspect", protocol: PROTOCOL, url: PAGE });
  // The app's process ending in the middle is a failure, not a hang.
  api.port.drop();
  equal(downloader.view().phase, "failed");
  assert(/unexpectedly/.test(downloader.view().message));

  // The app is not installed or not set up: the message says what to do.
  const unset = fake({ missing: true });
  unset.downloader.open(PAGE);
  await Promise.resolve();
  equal(unset.downloader.view().phase, "failed");
  assert(/Set up the browser button/.test(unset.downloader.view().message));
});

Deno.test("an idle connection is closed after a while, never during a download", () => {
  const { api, downloader } = fake();
  downloader.open(PAGE);
  equal(api.timers.filter(Boolean).length, 0);
  api.port.receive({ type: "found", videos: [VIDEO] });
  const waiting = api.timers.filter(Boolean);
  equal(waiting.map((t) => t.ms), [IDLE_MS]);
  downloader.start(0, 0);
  equal(api.timers.filter(Boolean).length, 0);
  api.port.receive({ type: "saved", name: "video.mp4", folder: "x" });
  const port = api.port;
  api.timers.filter(Boolean)[0].run();
  assert(port.disconnected);
  equal(downloader.view(), { phase: "idle" });
  // Nothing saved is remembered: play and show do nothing.
  downloader.play();
  equal(api.posted.length, 2);
});

Deno.test("only this extension's own popup messages are handled", () => {
  const { api, downloader } = fake();
  const replies = [];
  const reply = (view) => replies.push(view);
  const own = { id: api.runtime.id };
  assert(!handleDownloadMessage(downloader, api, { type: "dl:open", url: PAGE }, { id: "other" }, reply));
  assert(!handleDownloadMessage(downloader, api, { type: "connect" }, own, reply));
  assert(!handleDownloadMessage(downloader, api, null, own, reply));
  equal(api.posted, []);
  assert(handleDownloadMessage(downloader, api, { type: "dl:open", url: PAGE }, own, reply));
  equal(replies, [{ phase: "looking", url: PAGE }]);
  assert(handleDownloadMessage(downloader, api, { type: "dl:view" }, own, reply));
  equal(api.posted.length, 1);
});
