// Relays player reports from the YouTube tab to the Couchline app on this
// laptop, and hands the app's play/pause/seek/speed commands back to the tab.
// Requests go from here, not the page, so YouTube's CORS and local-network
// rules do not apply; the host permission covers 127.0.0.1.
const api = globalThis.browser ?? globalThis.chrome;
const BRIDGE = "http://127.0.0.1:47480/state";

// Only one tab is synced: the YouTube tab you are looking at, with a video in it.
let controlled = null;
let badge = { tab: null, text: null };

function setBadge(tab, text) {
  if (badge.tab === tab && badge.text === text) return;
  badge = { tab, text };
  api.action.setBadgeText({ tabId: tab, text }).catch?.(() => {});
  if (text) api.action.setBadgeBackgroundColor({ tabId: tab, color: "#2f9e6b" }).catch?.(() => {});
}

api.runtime.onMessage.addListener((report, sender, sendResponse) => {
  const tab = sender.tab?.id;
  if (tab === undefined || report?.type !== "couchline-report") return false;
  if (controlled === null || (report.focused && report.state !== "idle")) controlled = tab;
  if (tab !== controlled) {
    setBadge(tab, "");
    sendResponse({ commands: [] });
    return false;
  }
  fetch(BRIDGE, {
    method: "POST",
    headers: { "Content-Type": "application/json", "X-Couchline": "1" },
    body: JSON.stringify({ state: report.state, t: report.t, length: report.length, rate: report.rate }),
  })
    .then((reply) => (reply.ok ? reply.json() : Promise.reject(reply.status)))
    .then((data) => {
      setBadge(tab, "ON");
      sendResponse({ commands: Array.isArray(data.commands) ? data.commands : [] });
    })
    .catch(() => {
      setBadge(tab, "");
      sendResponse({ commands: [] });
    });
  return true; // answer asynchronously
});

api.tabs.onRemoved.addListener((tab) => {
  if (tab === controlled) controlled = null;
});
