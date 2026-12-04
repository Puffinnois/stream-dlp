// The background script: a service worker in Chrome and Edge, a page in Firefox. An open
// native messaging port keeps the service worker running (Chrome 105+).
import { createBridge, handlePopupMessage } from "./bridge.js";
import { badge, createDownloader, handleDownloadMessage } from "./download.js";

const downloader = createDownloader(chrome, (view) => {
  const { text, color } = badge(view);
  chrome.action.setBadgeText({ text });
  if (color) chrome.action.setBadgeBackgroundColor({ color });
  // Updates an open popup; nothing listens when it is closed.
  chrome.runtime.sendMessage({ type: "dl:view", view }).catch(() => {});
});

const bridge = createBridge(chrome, (status) => {
  chrome.runtime.sendMessage({ type: "state", ...status }).catch(() => {});
});

chrome.runtime.onMessage.addListener((message, sender, reply) => {
  if (handleDownloadMessage(downloader, chrome, message, sender, reply)) return false;
  return handlePopupMessage(bridge, chrome, message, sender, reply);
});
