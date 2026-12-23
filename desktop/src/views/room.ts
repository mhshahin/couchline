import { open } from "@tauri-apps/plugin-dialog";
import { api, message, onSession, type Member, type RoomState } from "../api";
import { avatarColor, busy, h, icon, initial, toast } from "../dom";
import { nav } from "../main";
import { openSettings } from "./settings";

const QUALITY: Record<Member["quality"], string> = {
  excellent: "Excellent connection",
  good: "Good connection",
  poor: "Poor connection",
  lost: "Connection lost",
};

/** Short description of a shared link: "a YouTube video" or the file name. */
function describeLink(url: string): string {
  try {
    const parsed = new URL(url);
    if (/(^|\.)(youtube\.com|youtu\.be)$/i.test(parsed.hostname)) return "a YouTube video";
    const file = decodeURIComponent(parsed.pathname.split("/").filter(Boolean).pop() ?? "");
    return file ? `${file} · ${parsed.hostname}` : parsed.hostname;
  } catch {
    return "a video";
  }
}

const isYouTube = (value: string) => /^https?:\/\/([a-z]+\.)?(youtube\.com|youtu\.be)\//i.test(value.trim());

function seat(member: Member): HTMLLIElement {
  const avatar = h(
    "div",
    { class: "avatar", style: `background:${avatarColor(member.name)}`, "aria-hidden": "true" },
    initial(member.name),
  );
  if (member.muted || member.muted_for_me) {
    avatar.append(h("span", { class: "badge" }, icon(member.muted_for_me ? "headphonesOff" : "micOff")));
  }
  const bars = h("span", { class: "bars", "data-q": member.quality, title: QUALITY[member.quality] }, h("span"), h("span"), h("span"));
  const state = member.muted_for_me ? "Muted for you" : member.muted ? "Muted" : member.speaking ? "Talking" : "";
  const li = h(
    "li",
    {
      class: "seat",
      "data-speaking": String(member.speaking),
      "aria-label": [member.local ? `${member.name} (you)` : member.name, state, QUALITY[member.quality]].filter(Boolean).join(", "),
    },
    avatar,
    h("span", { class: "name" }, member.local ? `${member.name} (you)` : member.name),
    h("span", { class: "state" }, bars, state || " "),
  );
  if (!member.local) {
    const toggle = h("button", { class: "quiet" }, member.muted_for_me ? "Unmute for me" : "Mute for me");
    toggle.addEventListener("click", () => api.setMutedForMe(member.id, !member.muted_for_me).catch((e) => toast(message(e), "error")));
    li.append(toggle);
  }
  return li;
}

/** Explains an unexpected disconnect; `reason` is LiveKit's DisconnectReason name. */
function endedMessage(reason: string): string {
  switch (reason) {
    case "DuplicateIdentity":
      return "You joined this room somewhere else, so this window left it.";
    case "ServerShutdown":
      return "The server restarted. Rejoin from Recent rooms.";
    case "RoomDeleted":
      return "This room no longer exists.";
    default:
      return "Lost the connection to the room. Rejoin from Recent rooms.";
  }
}

export function roomScreen(initialState: RoomState): { screen: HTMLElement; dispose: () => void } {
  let state = initialState;
  // Set when the user leaves on purpose, so the session's "ended" event does
  // not navigate a second time or announce what they just did.
  let leaving = false;

  // ---- Header ----
  const leave = h("button", { class: "quiet icon", "aria-label": "Leave room", title: "Leave room" }, icon("leave"));
  leave.addEventListener("click", async () => {
    leaving = true;
    // Go home right away; disconnecting takes a moment and the core
    // serialises it with any join that follows.
    const left = api.leaveRoom();
    await nav.home();
    await left.catch((e) => toast(message(e), "error"));
  });
  const copy = async () => {
    await navigator.clipboard.writeText(state.invite);
    toast("Invite copied. Send it privately.", "success");
  };
  const copyInvite = h("button", { title: "Copy the room invite" }, icon("link"), "Invite");
  copyInvite.addEventListener("click", copy);
  const title = h("h1", { tabindex: -1 });
  const subtitle = h("p", { class: "subtitle" });

  // ---- Couch ----
  const couch = h("ul", { class: "couch", "aria-label": "People in this room" });

  // ---- Playback ----
  const media = h("input", {
    id: "media",
    placeholder: "Paste a YouTube or video link",
    autocomplete: "off",
    spellcheck: false,
  });
  const HINT = "Links open for everyone in the room. A file from your computer stays private, so everyone picks their own copy.";
  const hint = h("p", { class: "hint" }, HINT);
  media.addEventListener("input", () => {
    hint.textContent = isYouTube(media.value)
      ? "Opens for everyone in their browser. Each person needs the Couchline extension."
      : HINT;
  });
  const choose = h("button", { type: "button", class: "icon", "aria-label": "Choose a video file", title: "Choose a video file" }, icon("file"));
  choose.addEventListener("click", async () => {
    const file = await open({ multiple: false, directory: false, title: "Choose a video" });
    if (typeof file === "string") media.value = file;
  });
  const openButton = h("button", { class: "primary", type: "submit" }, icon("play"), "Open and sync");
  const playbackError = h("p", { class: "error", role: "alert" });
  // Someone is already watching a link: one click to join them where they are.
  const sharedWho = h("strong", {});
  const sharedWhat = h("span", { class: "sub" });
  const joinIn = h("button", { class: "primary", type: "button" }, icon("play"), "Join in");
  const shared = h(
    "div",
    { class: "shared", hidden: true },
    h("div", { class: "meta" }, sharedWho, sharedWhat),
    joinIn,
  );
  let sharedUrl = "";
  joinIn.addEventListener("click", async () => {
    try {
      await busy(joinIn, "Opening…", () => api.startPlayback(sharedUrl));
      shared.hidden = true;
    } catch (e) {
      toast(message(e), "error");
    }
  });

  const idle = h(
    "form",
    { class: "stack" },
    shared,
    h("label", { for: "media" }, "Watch"),
    h("div", { class: "row" }, h("div", { class: "grow" }, media), choose),
    hint,
    playbackError,
    openButton,
  );
  idle.addEventListener("submit", async (event) => {
    event.preventDefault();
    playbackError.textContent = "";
    try {
      await busy(openButton, "Opening…", () => api.startPlayback(media.value));
    } catch (e) {
      playbackError.textContent = message(e);
    }
  });

  const playStatus = h("span", {});
  const push = h("button", {}, "Send my position");
  push.title = "Moves everyone to where you are";
  // The activity feed confirms it ("You sent your position").
  push.addEventListener("click", () => api.pushPosition().catch((e) => toast(message(e), "error")));
  const stop = h("button", { class: "quiet" }, "Stop syncing");
  stop.addEventListener("click", () => api.stopPlayback());
  const active = h(
    "div",
    { class: "stack", hidden: true },
    h("div", { class: "status-line" }, h("span", { class: "dot", "data-on": "true" }), playStatus),
    h("div", { class: "row" }, push, stop),
  );
  // ---- Activity: what happened in the room, newest first, like a chat log ----
  const feed = h("ol", { class: "feed", "aria-live": "polite", "aria-label": "Room activity" });
  const feedEmpty = h("p", { class: "empty" }, "Plays, pauses, jumps and who comes and goes show up here.");
  const log = (text: string) => {
    const time = new Date().toLocaleTimeString(undefined, { hour: "2-digit", minute: "2-digit" });
    feed.prepend(h("li", {}, h("time", {}, time), h("span", {}, text)));
    while (feed.children.length > 50) feed.lastElementChild!.remove();
    feedEmpty.hidden = true;
  };
  const activity = h(
    "section",
    { class: "section" },
    h("h2", {}, "Activity"),
    h("div", { class: "card feed-card" }, feedEmpty, feed),
  );

  // ---- Dock ----
  const who = h("div", { class: "who" });
  const mic = h("button", { class: "icon" });
  const deafen = h("button", { class: "icon" });
  mic.addEventListener("click", () => api.setMuted(!state.muted).catch((e) => toast(message(e), "error")));
  deafen.addEventListener("click", () => api.setDeafened(!state.deafened).catch((e) => toast(message(e), "error")));
  const settings = h("button", { class: "icon quiet", "aria-label": "Audio settings", title: "Audio settings" }, icon("gear"));
  settings.addEventListener("click", () => openSettings());

  function render(): void {
    const others = state.members.length - 1;
    title.textContent = state.server_name || state.host;
    subtitle.textContent = others === 0 ? "Waiting for friends" : `${state.members.length} watching`;
    const seats = state.members.map(seat);
    if (state.members.length < 8) {
      const invite = h("button", { class: "avatar", "aria-label": "Copy invite to fill this seat" }, icon("plus"));
      invite.addEventListener("click", copy);
      seats.push(
        h("li", { class: "seat free" }, invite, h("span", { class: "name" }, "Empty seat"), h("span", { class: "state" }, "Copy invite")),
      );
    }
    couch.replaceChildren(...seats);
    const me = state.members.find((m) => m.local);
    who.replaceChildren(
      h("strong", {}, me?.name ?? "You"),
      state.deafened ? "Deafened" : state.muted ? "Mic muted" : "Mic on",
    );
    mic.replaceChildren(icon(state.muted ? "micOff" : "mic"));
    mic.setAttribute("aria-pressed", String(state.muted));
    mic.setAttribute("aria-label", state.muted ? "Unmute microphone" : "Mute microphone");
    mic.title = mic.getAttribute("aria-label")!;
    deafen.replaceChildren(icon(state.deafened ? "headphonesOff" : "headphones"));
    deafen.setAttribute("aria-pressed", String(state.deafened));
    deafen.setAttribute("aria-label", state.deafened ? "Undeafen" : "Deafen");
    deafen.title = state.deafened ? "Undeafen" : "Deafen: silence everyone and mute your mic";
  }
  render();
  log("You joined the room");

  const unlisten = onSession((event) => {
    switch (event.kind) {
      case "members":
        state = { ...state, members: event.members };
        void api.roomState().then((s) => s && ((state = s), render()));
        render();
        break;
      case "connection":
        if (event.state === "reconnecting") {
          toast("Reconnecting…");
          log("Connection lost, reconnecting");
        } else {
          log("Reconnected");
        }
        break;
      case "shared":
        sharedUrl = event.url;
        sharedWho.textContent = `${event.by} is watching`;
        sharedWhat.textContent = describeLink(event.url);
        shared.hidden = false;
        log(`${event.by} is watching ${describeLink(event.url)}`);
        break;
      case "playback":
        if (event.active) shared.hidden = true;
        if (event.active !== !active.hidden) log(event.active ? "You started syncing" : "Syncing stopped");
        idle.hidden = event.active;
        active.hidden = !event.active;
        playStatus.textContent = event.text;
        break;
      case "activity":
        log(event.text);
        break;
      case "ended":
        if (leaving) break;
        toast(endedMessage(event.reason), "error");
        void nav.home();
        break;
    }
  });

  const screen = h(
    "main",
    { class: "screen" },
    h(
      "header",
      { class: "topbar" },
      leave,
      h("div", { class: "grow" }, title, subtitle),
      copyInvite,
    ),
    couch,
    h("section", { class: "card" }, idle, active),
    activity,
    h("footer", { class: "dock" }, who, mic, deafen, settings),
  );
  // Ask what the room is watching only once events are heard, so the answer
  // (a "shared" event) cannot arrive before this screen listens.
  void unlisten.then(() => api.askForMedia()).catch(() => {});
  return { screen, dispose: () => void unlisten.then((f) => f()) };
}
