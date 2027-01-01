import { api, message, type RecentRoom, type SavedServer, type Settings } from "../api";
import { askText, busy, confirmAction, h, icon, mark, toast } from "../dom";
import { nav, openLink } from "../main";
import { menuButton } from "../popover";
import { openSettings } from "./settings";

/** Rename a server, or point it at a new address or server link. */
function editServer(server: SavedServer): void {
  const name = h("input", { id: "server-name", value: server.name, maxLength: 48, autocomplete: "off", required: true });
  const address = h("input", { id: "server-address", value: server.host, autocomplete: "off", spellcheck: false });
  const error = h("p", { class: "error", role: "alert" });
  const save = h("button", { class: "primary", type: "submit" }, "Save");
  const cancel = h("button", { type: "button", class: "quiet" }, "Cancel");
  const form = h(
    "form",
    {},
    h("h1", { id: "edit-title" }, "Edit server"),
    h("div", { class: "stack" }, h("label", { for: "server-name" }, "Name"), name),
    h(
      "div",
      { class: "stack" },
      h("label", { for: "server-address" }, "Address"),
      address,
      h("p", { class: "hint" }, "Got a new server link? Paste it here."),
    ),
    error,
    h("div", { class: "row" }, h("span", { class: "grow" }), cancel, save),
  );
  const dialog = h("dialog", { "aria-labelledby": "edit-title" }, form);
  cancel.addEventListener("click", () => dialog.close());
  dialog.addEventListener("close", () => dialog.remove());
  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    error.textContent = "";
    try {
      const settings = await busy(save, "Checking…", () => api.updateServer(server.host, name.value, address.value));
      dialog.close();
      nav.settingsChanged(settings);
      toast("Server saved", "success");
    } catch (e) {
      error.textContent = message(e);
    }
  });
  document.body.append(dialog);
  dialog.showModal();
  name.select();
}

export function homeScreen(settings: Settings): HTMLElement {
  const serverName = (host: string) => settings.servers.find((s) => s.host === host)?.name ?? host;

  const latestRooms = new Map<string, RecentRoom>();
  const olderRooms: RecentRoom[] = [];
  for (const room of settings.recent_rooms) {
    const key = room.host.toLowerCase();
    if (latestRooms.has(key)) {
      olderRooms.push(room);
    } else {
      latestRooms.set(key, room);
    }
  }
  const lastJoined = (room: RecentRoom) =>
    new Date(room.last_used * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });

  async function rejoin(room: RecentRoom, trigger: HTMLButtonElement): Promise<void> {
    try {
      await busy(trigger, "Joining…", () => nav.room(room.host, room.room));
    } catch (e) {
      toast(message(e), "error");
      const refreshed = await api.getSettings().catch(() => undefined);
      if (refreshed && trigger.isConnected && !refreshed.recent_rooms.some((r) =>
        r.host.toLowerCase() === room.host.toLowerCase() && r.room === room.room
      )) {
        nav.settingsChanged(refreshed);
      }
    }
  }

  async function createRoom(host: string, trigger: HTMLButtonElement): Promise<void> {
    try {
      await busy(trigger, "Creating…", async () => {
        const room = await api.createRoom(host);
        await nav.room(host, room);
      });
    } catch (e) {
      toast(message(e), "error");
    }
  }

  const invite = h("input", {
    id: "invite",
    placeholder: "Paste an invite link",
    autocomplete: "off",
    spellcheck: false,
  });
  const joinButton = h("button", { type: "submit" }, "Join");
  const joinError = h("p", { class: "error", role: "alert" });
  const joinForm = h(
    "form",
    { class: "stack" },
    h("label", { for: "invite" }, "Join with a link"),
    h("div", { class: "row" }, h("div", { class: "grow" }, invite), joinButton),
    joinError,
  );
  joinForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const link = invite.value.trim();
    if (!link.startsWith("couchline://join")) {
      joinError.textContent = "That is not a room invite. It starts with couchline://join.";
      invite.focus();
      return;
    }
    joinError.textContent = "";
    await busy(joinButton, "Joining…", () => openLink(link));
  });

  const servers = h(
    "ul",
    { class: "list", "aria-label": "Servers" },
    ...settings.servers.map((server) => {
      const latest = latestRooms.get(server.host.toLowerCase());
      const connect = h("button", { class: "primary" }, latest ? "Rejoin room" : "New room");
      connect.addEventListener("click", () =>
        latest ? rejoin(latest, connect) : createRoom(server.host, connect),
      );
      const more = menuButton(`More for ${server.name}`, [
        ...(latest ? [{
          label: "New room",
          icon: "plus" as const,
          action: () => { if (!connect.disabled) void createRoom(server.host, connect); },
        }] : []),
        { label: "Edit server", icon: "edit", action: () => editServer(server) },
        {
          label: "Copy server link",
          icon: "link",
          action: async () => {
            await navigator.clipboard.writeText(await api.shareServer(server.host));
            toast("Server link copied", "success");
          },
        },
        {
          label: "Remove",
          icon: "trash",
          danger: true,
          action: async () => {
            const ok = await confirmAction(`Remove ${server.name}?`, "You can add it again from its link.", "Remove");
            if (ok) nav.settingsChanged(await api.removeServer(server.host));
          },
        },
      ]);
      return h(
        "li",
        {},
        h(
          "div",
          { class: "meta" },
          h("div", { class: "title" }, server.name),
          h("div", { class: latest ? "sub" : "sub mono" }, latest ? `Last joined ${lastJoined(latest)}` : server.host),
        ),
        more,
        connect,
      );
    }),
  );

  const addServer = h("button", { class: "quiet" }, icon("plus"), "Add server");
  addServer.addEventListener("click", async () => {
    const link = await askText("Add a server", "Server link or address", "couchline://server?host=…", "Add server");
    if (!link) return;
    try {
      nav.settingsChanged(await api.addServer(link));
      toast("Server added", "success");
    } catch (e) {
      toast(message(e), "error");
    }
  });

  const recent = olderRooms.length
    ? h(
        "details",
        { class: "room-history" },
        h("summary", {}, "Other recent rooms"),
        h(
          "div",
          { class: "card" },
          h(
            "ul",
            { class: "list", "aria-label": "Other recent rooms" },
            ...olderRooms.map((room) => {
              const button = h("button", {}, "Rejoin");
              button.addEventListener("click", () => rejoin(room, button));
              return h(
                "li",
                {},
                h(
                  "div",
                  { class: "meta" },
                  h("div", { class: "title" }, serverName(room.host)),
                  h("div", { class: "sub" }, `Last joined ${lastJoined(room)} · …${room.room.slice(-6)}`),
                ),
                button,
              );
            }),
          ),
        ),
      )
    : null;

  const settingsButton = h("button", { class: "quiet icon", "aria-label": "Settings", title: "Settings" }, icon("gear"));
  settingsButton.addEventListener("click", () => openSettings());

  return h(
    "main",
    { class: "screen" },
    h(
      "header",
      { class: "topbar" },
      mark(),
      h("div", { class: "grow" }, h("h1", { tabindex: -1 }, "Couchline"), h("p", { class: "subtitle" }, `Watching as ${settings.name}`)),
      settingsButton,
    ),
    h(
      "section",
      { class: "section" },
      h("div", { class: "row" }, h("h2", { class: "grow" }, "Your servers"), addServer),
      h("div", { class: "card" }, servers),
    ),
    h("section", { class: "card" }, joinForm),
    ...(recent ? [recent] : []),
  );
}
