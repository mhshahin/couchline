// Typed wrappers around the Rust commands in src-tauri/src/commands.rs.
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface ServerAddress {
  host: string;
  fingerprint: string | null;
}

export interface SavedServer extends ServerAddress {
  name: string;
}

export interface RecentRoom {
  host: string;
  room: string;
  last_used: number;
}

export interface Settings {
  name: string;
  servers: SavedServer[];
  recent_rooms: RecentRoom[];
  input_device: string | null;
  output_device: string | null;
  noise_suppression: boolean;
}

export type Quality = "excellent" | "good" | "poor" | "lost";

export interface Member {
  id: string;
  name: string;
  local: boolean;
  speaking: boolean;
  muted: boolean;
  muted_for_me: boolean;
  quality: Quality;
}

export interface RoomState {
  host: string;
  server_name: string;
  room: string;
  invite: string;
  members: Member[];
  muted: boolean;
  deafened: boolean;
}

export type ParsedLink = { kind: "server"; host: string } | { kind: "join"; host: string; room: string };

export interface Device {
  id: string;
  name: string;
}

export interface DeviceList {
  devices: Device[];
  /** The real device "System default" points at, when the OS says. */
  default_name: string | null;
}

export interface Devices {
  inputs: DeviceList;
  outputs: DeviceList;
  input: string | null;
  output: string | null;
  noise_suppression: boolean;
}

export type SessionEvent =
  | { kind: "members"; members: Member[] }
  | { kind: "connection"; state: "connected" | "reconnecting" }
  | { kind: "playback"; text: string; active: boolean }
  | { kind: "activity"; text: string }
  | { kind: "shared"; url: string; by: string }
  | { kind: "ended"; reason: string };

export const api = {
  getSettings: () => invoke<Settings>("get_settings"),
  setName: (name: string) => invoke<Settings>("set_name", { name }),
  pendingLinks: () => invoke<string[]>("pending_links"),
  addServer: (link: string) => invoke<Settings>("add_server", { link }),
  removeServer: (host: string) => invoke<Settings>("remove_server", { host }),
  updateServer: (host: string, name: string, address: string) =>
    invoke<Settings>("update_server", { host, name, address }),
  shareServer: (host: string) => invoke<string>("share_server", { host }),
  createRoom: (host: string) => invoke<string>("create_room", { host }),
  parseLink: (link: string) => invoke<ParsedLink>("parse_link", { link }),
  joinRoom: (host: string, room: string) => invoke<RoomState>("join_room", { host, room }),
  leaveRoom: () => invoke<void>("leave_room"),
  roomState: () => invoke<RoomState | null>("room_state"),
  setMuted: (muted: boolean) => invoke<void>("set_muted", { muted }),
  setDeafened: (deafened: boolean) => invoke<void>("set_deafened", { deafened }),
  setMutedForMe: (id: string, muted: boolean) => invoke<void>("set_muted_for_me", { id, muted }),
  startPlayback: (media: string) => invoke<void>("start_playback", { media }),
  stopPlayback: () => invoke<void>("stop_playback"),
  pushPosition: () => invoke<void>("push_position"),
  askForMedia: () => invoke<void>("ask_for_media"),
  audioDevices: () => invoke<Devices>("audio_devices"),
  setAudioDevice: (kind: "input" | "output", id: string | null) => invoke<void>("set_audio_device", { kind, id }),
  setNoiseSuppression: (enabled: boolean) => invoke<void>("set_noise_suppression", { enabled }),
  /** The version of a newer release, or null. */
  checkForUpdate: () => invoke<string | null>("check_for_update"),
  /** Installs the newest release and restarts the app. */
  installUpdate: (onPercent: (percent: number) => void) => {
    const progress = new Channel<number>();
    progress.onmessage = onPercent;
    return invoke<void>("install_update", { progress });
  },
};

export const onSession = (handler: (event: SessionEvent) => void): Promise<UnlistenFn> =>
  listen<SessionEvent>("session", (e) => handler(e.payload));

export const onDeepLink = (handler: (url: string) => void): Promise<UnlistenFn> =>
  listen<string>("deep-link", (e) => handler(e.payload));

/** Errors from commands are user-facing sentences; anything else gets a fallback. */
export function message(error: unknown): string {
  return typeof error === "string" && error.length > 0 ? error : "Something went wrong. Try again.";
}
