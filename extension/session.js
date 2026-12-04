// The experimental YouTube session page (the extension's options). Connect first asks the
// browser for the cookie permission, which the extension does not have until then.
const status = document.getElementById("status");
const show = (reply) => { if (reply?.detail) status.textContent = reply.detail; };
const ask = (type) => chrome.runtime.sendMessage({ type }).then(show, () => {});
const NEEDS = { permissions: ["cookies"], origins: ["*://*.youtube.com/*"] };

chrome.runtime.onMessage.addListener((message, sender) => {
  if (sender.id === chrome.runtime.id && message?.type === "state") show(message);
});
document.getElementById("connect").addEventListener("click", async () => {
  const granted = await chrome.permissions.request(NEEDS).catch(() => false);
  if (granted) ask("connect");
  else status.textContent = "Not connected: the permission to read YouTube cookies was not given.";
});
document.getElementById("disconnect").addEventListener("click", () => ask("disconnect"));
ask("status");
