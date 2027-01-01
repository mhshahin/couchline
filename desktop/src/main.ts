// Couchline: screen routing, deep links and update checks.
import { api, message, onDeepLink, type Settings } from "./api";
import { h, toast } from "./dom";
import { onboardingScreen } from "./views/onboarding";
import { homeScreen } from "./views/home";
import { roomScreen } from "./views/room";

const app = document.getElementById("app")!;
let cleanup: (() => void) | undefined;
let current: { screen: HTMLElement; depth: number } | undefined;
const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");

/** How far into the app a screen sits. Moving deeper slides forward, moving out slides back. */
const DEPTH = { welcome: 0, addServer: 0.5, home: 1, room: 2 } as const;

/**
 * Replaces the current screen. Screens at a different depth slide in while the
 * old one slides out on top of the same spot; same-depth refreshes swap in place
 * so a list update never flickers.
 */
function mount(screen: HTMLElement, depth: number, dispose?: () => void): void {
  cleanup?.();
  cleanup = dispose;
  const previous = current;
  current = { screen, depth };

  // A screen still leaving from a quick earlier switch goes right away.
  app.querySelectorAll(".screen[data-leave]").forEach((el) => el.remove());

  if (!previous) {
    screen.dataset.enter = "fade";
    app.replaceChildren(screen);
  } else if (previous.depth === depth || reducedMotion.matches) {
    app.replaceChildren(screen);
  } else {
    const direction = depth > previous.depth ? "forward" : "back";
    const old = previous.screen;
    old.dataset.leave = direction;
    old.setAttribute("aria-hidden", "true");
    old.inert = true;
    screen.dataset.enter = direction;
    app.append(screen);
    old.addEventListener("animationend", (e) => e.target === old && old.remove());
    setTimeout(() => old.remove(), 300); // in case the animation never runs
  }
  screen.addEventListener("animationend", (e) => e.target === screen && delete screen.dataset.enter);
  // Move focus to the screen's first heading so keyboard and screen reader
  // users land at the top of the new screen.
  screen.querySelector<HTMLElement>("h1")?.focus({ preventScroll: true });
}

export const nav = {
  async home(afterName?: () => Promise<void>): Promise<void> {
    const settings = await api.getSettings();
    if (!settings.name) {
      mount(onboardingScreen(settings, afterName), DEPTH.welcome);
    } else if (settings.servers.length === 0) {
      mount(onboardingScreen(settings), DEPTH.addServer);
    } else {
      mount(homeScreen(settings), DEPTH.home);
    }
  },
  async room(host: string, room: string): Promise<void> {
    const state = await api.joinRoom(host, room);
    const { screen, dispose } = roomScreen(state);
    mount(screen, DEPTH.room, dispose);
  },
  settingsChanged(settings: Settings): void {
    mount(homeScreen(settings), DEPTH.home);
  },
};

/** Handles couchline:// links from the OS, the clipboard or a text field. */
export async function openLink(link: string): Promise<void> {
  try {
    const parsed = await api.parseLink(link);
    if (parsed.kind === "join") {
      const settings = await api.getSettings();
      if (!settings.name) {
        await nav.home(async () => {
          try {
            await nav.room(parsed.host, parsed.room);
          } catch (error) {
            await nav.home();
            toast(message(error), "error");
          }
        });
        return;
      }
      await nav.room(parsed.host, parsed.room);
    } else {
      toast("Server added", "success");
      await nav.home();
    }
  } catch (error) {
    toast(message(error), "error");
  }
}

/** Runs at every launch. Offers a newer release in a banner; never interrupts. */
async function checkForUpdate(): Promise<void> {
  let version: string | null;
  try {
    version = await api.checkForUpdate();
  } catch {
    return; // Offline, or the release feed is unreachable: try again next launch.
  }
  if (!version) return;

  const label = "Update and restart";
  const install = h("button", { class: "primary" }, label);
  const later = h("button", { class: "quiet" }, "Later");
  const banner = h("div", { class: "banner", role: "status" }, h("p", {}, `Couchline ${version} is available.`), later, install);
  later.addEventListener("click", () => banner.remove());
  install.addEventListener("click", async () => {
    install.disabled = later.disabled = true;
    install.textContent = "Downloading…";
    try {
      await api.installUpdate((percent) => {
        install.textContent = percent < 100 ? `Downloading ${percent}%` : "Installing…";
      });
    } catch (error) {
      toast(message(error), "error");
      install.textContent = label;
      install.disabled = later.disabled = false;
    }
  });
  document.body.prepend(banner);
}

async function start(): Promise<void> {
  await onDeepLink((url) => void openLink(url));
  const existing = await api.roomState();
  if (existing) {
    const { screen, dispose } = roomScreen(existing);
    mount(screen, DEPTH.room, dispose);
  } else {
    await nav.home();
  }
  for (const link of await api.pendingLinks()) await openLink(link);
  void checkForUpdate();
}

void start();
