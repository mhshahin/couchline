import { api, message, type Settings } from "../api";
import { busy, h, mark } from "../dom";
import { nav, openLink } from "../main";

/** First run: a name, then a server. One question at a time. */
export function onboardingScreen(settings: Settings): HTMLElement {
  const needsName = !settings.name;
  const error = h("p", { class: "error", role: "alert" });

  const field = needsName
    ? h("input", { id: "field", autocomplete: "nickname", maxLength: 48, placeholder: "Sam", required: true })
    : h("input", {
        id: "field",
        autocomplete: "off",
        spellcheck: false,
        placeholder: "couchline://server?host=… or watch.example.com",
        required: true,
      });

  const submit = h("button", { class: "primary", type: "submit" }, needsName ? "Continue" : "Add server");

  const form = h(
    "form",
    { class: "stack", novalidate: true },
    h("label", { for: "field" }, needsName ? "Your name" : "Server link or address"),
    field,
    h(
      "p",
      { class: "hint" },
      needsName
        ? "Friends see this in rooms."
        : "Paste the link from your server's page. Running your own server? Type its address.",
    ),
    error,
    submit,
  );

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const value = field.value.trim();
    if (!value) {
      error.textContent = needsName ? "Enter a name." : "Paste a server link or type an address.";
      field.focus();
      return;
    }
    error.textContent = "";
    try {
      await busy(submit, needsName ? "Saving…" : "Checking server…", async () => {
        if (needsName) {
          await api.setName(value);
        } else if (value.startsWith("couchline://join")) {
          await openLink(value);
          return;
        } else {
          await api.addServer(value);
        }
        await nav.home();
      });
    } catch (e) {
      error.textContent = message(e);
      field.focus();
    }
  });

  return h(
    "main",
    { class: "screen centered" },
    h("div", { class: "brand" }, mark(), h("h1", { tabindex: -1 }, "Couchline")),
    h(
      "div",
      { class: "section" },
      h("h2", {}, needsName ? "Watch together, from anywhere" : `Hi ${settings.name}. Where do you watch?`),
      form,
    ),
  );
}
