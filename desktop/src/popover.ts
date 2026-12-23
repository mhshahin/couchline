// Anchored popovers: an action menu and a select-style picker. Both keep
// keyboard paths (arrows, Home/End, Enter, Escape) and close on outside clicks.
import { h, icon, type IconName } from "./dom";

let closeOpen: (() => void) | undefined;

/**
 * Shows `panel` under `anchor`. Inside a modal dialog it must live in the
 * dialog (the top layer), elsewhere in the body. Returns a close function.
 */
function place(anchor: HTMLElement, panel: HTMLElement, onClose: () => void): () => void {
  closeOpen?.();
  const host = anchor.closest("dialog") ?? document.body;
  host.append(panel);

  const position = () => {
    const a = anchor.getBoundingClientRect();
    const origin = host === document.body ? { top: 0, left: 0 } : host.getBoundingClientRect();
    const room = window.innerHeight - a.bottom;
    const above = room < panel.offsetHeight + 16 && a.top > room;
    panel.style.minWidth = `${a.width}px`;
    const left = Math.min(a.left, window.innerWidth - panel.offsetWidth - 8);
    panel.style.left = `${Math.max(8, left) - origin.left}px`;
    panel.style.top = above
      ? `${a.top - panel.offsetHeight - 6 - origin.top}px`
      : `${a.bottom + 6 - origin.top}px`;
  };
  position();

  const outside = (event: PointerEvent) => {
    const target = event.target as Node;
    if (!panel.contains(target) && !anchor.contains(target)) close();
  };
  const close = () => {
    document.removeEventListener("pointerdown", outside, true);
    window.removeEventListener("resize", close);
    panel.remove();
    anchor.setAttribute("aria-expanded", "false");
    if (closeOpen === close) closeOpen = undefined;
    onClose();
  };
  document.addEventListener("pointerdown", outside, true);
  window.addEventListener("resize", close);
  anchor.setAttribute("aria-expanded", "true");
  closeOpen = close;
  return close;
}

/** Arrow keys, Home and End move focus through `items`. */
function roving(panel: HTMLElement, items: HTMLElement[], close: () => void, anchor: HTMLElement): void {
  panel.addEventListener("keydown", (event) => {
    const index = items.indexOf(document.activeElement as HTMLElement);
    const go = (i: number) => items[(i + items.length) % items.length]?.focus();
    switch (event.key) {
      case "ArrowDown": go(index + 1); break;
      case "ArrowUp": go(index - 1); break;
      case "Home": go(0); break;
      case "End": go(items.length - 1); break;
      case "Escape":
        // Inside a dialog, Escape would otherwise close the whole dialog.
        event.stopPropagation();
        close();
        anchor.focus();
        break;
      case "Tab": close(); return;
      default: return;
    }
    event.preventDefault();
  });
}

export interface MenuItem {
  label: string;
  icon: IconName;
  danger?: boolean;
  action: () => void;
}

/** A button that opens a small action menu. */
export function menuButton(label: string, items: MenuItem[]): HTMLButtonElement {
  const button = h("button", {
    class: "quiet icon",
    "aria-label": label,
    title: label,
    "aria-haspopup": "menu",
    "aria-expanded": "false",
  }, icon("more"));
  button.addEventListener("click", () => {
    if (button.getAttribute("aria-expanded") === "true") return closeOpen?.();
    const entries = items.map((item) => {
      const entry = h("button", { role: "menuitem", tabindex: -1, class: item.danger ? "danger" : "" }, icon(item.icon), item.label);
      entry.addEventListener("click", () => {
        close();
        item.action();
      });
      return entry;
    });
    const panel = h("div", { class: "popover", role: "menu", "aria-label": label }, ...entries);
    const close = place(button, panel, () => {});
    roving(panel, entries, close, button);
    entries[0]?.focus();
  });
  return button;
}

export interface Choice {
  value: string;
  label: string;
  detail?: string;
}

/**
 * A select replacement styled like the rest of the app. `load` runs every
 * time it opens, so the list is always current (devices come and go).
 */
export function picker(options: {
  id: string;
  load: () => Promise<Choice[]>;
  initial: Choice;
  onChange: (value: string) => void;
}): HTMLButtonElement {
  let current = options.initial;
  const text = h("span", { class: "picker-text" });
  const show = (choice: Choice) => {
    text.replaceChildren(choice.label, ...(choice.detail ? [h("span", { class: "picker-detail" }, choice.detail)] : []));
  };
  show(current);
  const button = h(
    "button",
    { id: options.id, type: "button", class: "picker", "aria-haspopup": "listbox", "aria-expanded": "false" },
    text,
    icon("chevrons"),
  );
  button.addEventListener("click", async () => {
    if (button.getAttribute("aria-expanded") === "true") return closeOpen?.();
    const choices = await options.load();
    const entries = choices.map((choice) => {
      const selected = choice.value === current.value;
      const entry = h(
        "div",
        { role: "option", tabindex: -1, "aria-selected": String(selected) },
        h("span", { class: "picker-text" }, choice.label, ...(choice.detail ? [h("span", { class: "picker-detail" }, choice.detail)] : [])),
        selected ? icon("check") : h("span", { class: "check-space" }),
      );
      const choose = () => {
        close();
        button.focus();
        if (choice.value === current.value) return;
        current = choice;
        show(choice);
        options.onChange(choice.value);
      };
      entry.addEventListener("click", choose);
      entry.addEventListener("keydown", (event) => {
        if (event.key === "Enter" || event.key === " ") {
          event.preventDefault();
          choose();
        }
      });
      return entry;
    });
    const labelledBy = document.querySelector(`label[for="${options.id}"]`)?.id;
    const panel = h("div", { class: "popover", role: "listbox", ...(labelledBy ? { "aria-labelledby": labelledBy } : {}) }, ...entries);
    const close = place(button, panel, () => {});
    roving(panel, entries, close, button);
    (entries.find((e) => e.getAttribute("aria-selected") === "true") ?? entries[0])?.focus();
  });
  button.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      button.click();
    }
  });
  return button;
}
