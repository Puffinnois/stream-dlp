// The popup: shows the background script's view and sends it the person's clicks.
const $ = (id) => document.getElementById(id);
let view = { phase: "idle" };

const send = (type, extra = {}) =>
  chrome.runtime.sendMessage({ type, ...extra }).then(render, () => {});

function options(select, labels) {
  select.replaceChildren(...labels.map((label, index) => {
    const option = document.createElement("option");
    option.value = String(index);
    option.textContent = label;
    return option;
  }));
}

function showVideo(index) {
  const video = view.videos[index];
  $("title").textContent = video.title || "Video";
  $("about").textContent = [video.site, video.creator, video.duration].filter(Boolean).join(" · ");
  options($("quality"), video.qualities);
}

function render(next) {
  if (!next || typeof next !== "object") return;
  const changed = next.phase !== view.phase || next.videos !== view.videos;
  view = next;
  const section = { looking: "looking", ready: "ready", downloading: "downloading", finishing: "downloading", saved: "saved", failed: "failed" }[view.phase] ?? "looking";
  for (const element of document.querySelectorAll("section")) {
    element.classList.toggle("on", element.id === section);
  }
  if (view.phase === "ready" && changed) {
    options($("video"), view.videos.map((video, index) => `${index + 1}. ${video.title || "Video"}`));
    $("video-row").style.display = view.videos.length > 1 ? "" : "none";
    showVideo(0);
  } else if (view.phase === "downloading") {
    $("status").textContent = `Downloading… ${Math.round(view.fraction * 100)}%`;
    $("bar").value = view.fraction;
    $("detail").textContent = view.detail;
  } else if (view.phase === "finishing") {
    $("status").textContent = "Almost done: putting the video and sound together…";
    $("bar").removeAttribute("value");
    $("detail").textContent = "";
  } else if (view.phase === "saved") {
    $("name").textContent = view.name;
  } else if (view.phase === "failed") {
    $("message").textContent = view.message;
    $("retry").style.display = view.url ? "" : "none";
  }
}

chrome.runtime.onMessage.addListener((message, sender) => {
  if (sender.id === chrome.runtime.id && message?.type === "dl:view") render(message.view);
});
$("video").addEventListener("change", () => showVideo(Number($("video").value)));
$("download").addEventListener("click", () =>
  send("dl:start", { video: Number($("video").value) || 0, quality: Number($("quality").value) || 0 }));
$("cancel").addEventListener("click", () => send("dl:cancel"));
$("stop-looking").addEventListener("click", () => send("dl:cancel"));
$("retry").addEventListener("click", () => send("dl:retry"));
$("play").addEventListener("click", () => send("dl:play"));
$("show").addEventListener("click", () => send("dl:show"));

// Opening the popup is the request: the address of the page in front goes to the app.
chrome.tabs.query({ active: true, currentWindow: true }).then(
  ([tab]) => send("dl:open", { url: tab?.url ?? "" }),
  () => send("dl:open", { url: "" }),
);
