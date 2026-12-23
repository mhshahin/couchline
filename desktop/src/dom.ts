// Small DOM helpers. No framework: the app has four screens and a list.

type Child = Node | string | null | undefined | false;
type Props = Record<string, string | number | boolean | EventListener | undefined>;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Props = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props)) {
    if (value === undefined || value === false) continue;
    if (key.startsWith("on") && typeof value === "function") {
      el.addEventListener(key.slice(2).toLowerCase(), value);
    } else if (key in el && key !== "list" && typeof value !== "function") {
      (el as unknown as Record<string, unknown>)[key] = value;
    } else {
      el.setAttribute(key, value === true ? "" : String(value));
    }
  }
  el.append(...children.filter((c): c is Node | string => c !== null && c !== undefined && c !== false));
  return el;
}

// 24x24 stroke icons, drawn for this app.
const PATHS = {
  mic: "M12 3a3 3 0 0 1 3 3v6a3 3 0 0 1-6 0V6a3 3 0 0 1 3-3Z M5 11a7 7 0 0 0 14 0 M12 18v3",
  micOff: "M9 9V6a3 3 0 0 1 5.6-1.5 M15 10v2a3 3 0 0 1-4.5 2.6 M5 11a7 7 0 0 0 11.3 5.5 M19 11a7 7 0 0 1-.6 2.8 M12 18v3 M4 4l16 16",
  headphones: "M4 15v-3a8 8 0 0 1 16 0v3 M4 15h3v5H5a1 1 0 0 1-1-1v-4Z M20 15h-3v5h2a1 1 0 0 0 1-1v-4Z",
  headphonesOff: "M4 15v-3a8 8 0 0 1 12.7-6.5 M20 12v3 M4 15h3v5H5a1 1 0 0 1-1-1v-4Z M20 15h-3v5h2a1 1 0 0 0 1-1v-4Z M4 4l16 16",
  link: "M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1 M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1",
  gear: "M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6Z M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-2.9 1.2V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-2.9-1.2l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1A1.7 1.7 0 0 0 3 15H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.2-2.9l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1A1.7 1.7 0 0 0 10 3V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 2.9 1.2l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1A1.7 1.7 0 0 0 21 9h.1a2 2 0 1 1 0 4H21a1.7 1.7 0 0 0-1.6 2Z",
  leave: "M15 4h3a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2h-3 M10 17l-5-5 5-5 M5 12h11",
  plus: "M12 5v14 M5 12h14",
  file: "M14 3H7a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2V8Z M14 3v5h5",
  play: "M7 5l12 7-12 7Z",
  share: "M4 12v7a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-7 M12 3v12 M8 7l4-4 4 4",
  trash: "M4 7h16 M10 11v6 M14 11v6 M6 7l1 13h10l1-13 M9 7V4h6v3",
  more: "M5 12h.01 M12 12h.01 M19 12h.01",
  edit: "M4 20h4L19 9a2.8 2.8 0 0 0-4-4L4 16v4Z M13.5 6.5l4 4",
  check: "M5 12.5l4.5 4.5L19 7",
  chevrons: "M8 10l4-4 4 4 M8 14l4 4 4-4",
  alert: "M12 8v5 M12 16.5h.01 M10.3 3.9 2.4 17.6A2 2 0 0 0 4.1 20.6h15.8a2 2 0 0 0 1.7-3L13.7 3.9a2 2 0 0 0-3.4 0Z",
} as const;

export type IconName = keyof typeof PATHS;

export function icon(name: IconName): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 24 24");
  svg.setAttribute("class", `i i-${name}`);
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS("http://www.w3.org/2000/svg", "path");
  path.setAttribute("d", PATHS[name]);
  svg.append(path);
  return svg;
}

/** The brand mark: the couch line with a play triangle. */
export function mark(): SVGSVGElement {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 48 48");
  svg.setAttribute("aria-hidden", "true");
  svg.innerHTML =
    '<rect width="48" height="48" rx="12" fill="#222638"/>' +
    '<path d="M10 30v-6a4 4 0 0 1 8 0v2h12v-2a4 4 0 0 1 8 0v6a3 3 0 0 1-3 3H13a3 3 0 0 1-3-3Z M14 33v3 M34 33v3" fill="none" stroke="#f2a541" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/>' +
    '<path d="M21.5 12.5l7 4.5-7 4.5Z" fill="#f2a541"/>';
  return svg;
}

const AVATAR = ["#f2a541", "#8ec5ff", "#5fd3a6", "#f59fc4", "#c3a6ff", "#ffcf70", "#7fd8d8", "#ff9f80"];

export function avatarColor(seed: string): string {
  let hash = 0;
  for (const ch of seed) hash = (hash * 31 + ch.codePointAt(0)!) | 0;
  return AVATAR[Math.abs(hash) % AVATAR.length];
}

export function initial(name: string): string {
  return [...name.trim()][0]?.toUpperCase() ?? "?";
}

export type Tone = "info" | "success" | "error";

let toastTimer = 0;
/** A short status message above the bottom edge. Errors stay up longer. */
export function toast(text: string, tone: Tone = "info"): void {
  const el = document.getElementById("toast")!;
  const mark = tone === "success" ? icon("check") : tone === "error" ? icon("alert") : null;
  el.replaceChildren(...(mark ? [h("span", { class: "toast-icon" }, mark)] : []), h("span", {}, text));
  el.dataset.tone = tone;
  el.setAttribute("role", tone === "error" ? "alert" : "status");
  el.hidden = false;
  // Restart the entrance animation when a toast replaces another.
  el.classList.remove("show");
  void el.offsetWidth;
  el.classList.add("show");
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    el.classList.remove("show");
    toastTimer = window.setTimeout(() => (el.hidden = true), 200);
  }, tone === "error" ? 5000 : 2600);
}

/** Runs an async action with its button disabled and a working label. */
export async function busy<T>(button: HTMLButtonElement, working: string, action: () => Promise<T>): Promise<T> {
  const label = button.innerHTML;
  button.disabled = true;
  button.textContent = working;
  try {
    return await action();
  } finally {
    button.disabled = false;
    button.innerHTML = label;
  }
}

/** A small modal form. Resolves with the entered text, or null if cancelled. */
export function askText(title: string, label: string, placeholder: string, action: string): Promise<string | null> {
  return new Promise((resolve) => {
    const input = h("input", { id: "ask", placeholder, autocomplete: "off", spellcheck: false, required: true });
    const cancel = h("button", { type: "button", class: "quiet" }, "Cancel");
    const dialog = h(
      "dialog",
      {},
      h(
        "form",
        { method: "dialog" },
        h("h1", {}, title),
        h("div", { class: "stack" }, h("label", { for: "ask" }, label), input),
        h("div", { class: "row" }, h("span", { class: "grow" }), cancel, h("button", { class: "primary", value: "ok" }, action)),
      ),
    );
    cancel.addEventListener("click", () => dialog.close(""));
    dialog.addEventListener("close", () => {
      resolve(dialog.returnValue === "ok" && input.value.trim() ? input.value.trim() : null);
      dialog.remove();
    });
    document.body.append(dialog);
    dialog.showModal();
  });
}

/** Asks before a destructive action. Resolves true when confirmed. */
export function confirmAction(title: string, detail: string, action: string): Promise<boolean> {
  return new Promise((resolve) => {
    const cancel = h("button", { type: "button", class: "quiet" }, "Cancel");
    const dialog = h(
      "dialog",
      {},
      h(
        "form",
        { method: "dialog" },
        h("h1", {}, title),
        h("p", { class: "hint" }, detail),
        h("div", { class: "row" }, h("span", { class: "grow" }), cancel, h("button", { class: "primary", value: "ok" }, action)),
      ),
    );
    cancel.addEventListener("click", () => dialog.close(""));
    dialog.addEventListener("close", () => {
      resolve(dialog.returnValue === "ok");
      dialog.remove();
    });
    document.body.append(dialog);
    dialog.showModal();
  });
}
