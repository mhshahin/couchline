import { getVersion } from "@tauri-apps/api/app";
import { api, message, type DeviceList } from "../api";
import { h, toast } from "../dom";
import { picker, type Choice } from "../popover";

type Kind = "input" | "output";

/** "System default" first (with what it points at), then each device. */
function choices(list: DeviceList): Choice[] {
  return [
    { value: "", label: "System default", detail: list.default_name ?? undefined },
    ...list.devices.map((d) => ({ value: d.id, label: d.name })),
  ];
}

function devicePicker(id: string, kind: Kind, list: DeviceList, current: string | null): HTMLButtonElement {
  const all = choices(list);
  // A saved device that is unplugged right now still shows by its id.
  const initial = all.find((c) => c.value === (current ?? "")) ?? { value: current ?? "", label: "Unplugged device" };
  return picker({
    id,
    initial,
    load: async () => {
      const fresh = await api.audioDevices();
      return choices(kind === "input" ? fresh.inputs : fresh.outputs);
    },
    onChange: (value) => api.setAudioDevice(kind, value || null).catch((e) => toast(message(e), "error")),
  });
}

/** Name and audio settings. Changes apply immediately; there is no Save step. */
export async function openSettings(): Promise<void> {
  const [settings, version] = await Promise.all([api.getSettings(), getVersion()]);
  let devices;
  try {
    devices = await api.audioDevices();
  } catch (e) {
    toast(message(e), "error");
    return;
  }

  const name = h("input", { id: "name", value: settings.name, maxLength: 48, autocomplete: "nickname" });
  name.addEventListener("change", async () => {
    if (!name.value.trim()) return;
    await api.setName(name.value);
    toast("Name saved. It shows from the next room you join.", "success");
  });

  const input = devicePicker("input", "input", devices.inputs, devices.input);
  const output = devicePicker("output", "output", devices.outputs, devices.output);

  const noise = h("input", { id: "noise", type: "checkbox", role: "switch", class: "switch", checked: devices.noise_suppression });
  noise.addEventListener("change", () =>
    api.setNoiseSuppression(noise.checked).catch((e) => toast(message(e), "error")),
  );

  const done = h("button", { class: "primary", value: "done" }, "Done");
  const dialog = h(
    "dialog",
    { "aria-labelledby": "settings-title" },
    h(
      "form",
      { method: "dialog" },
      h("h1", { id: "settings-title" }, "Settings"),
      h("div", { class: "stack" }, h("label", { for: "name" }, "Your name"), name),
      h("div", { class: "stack" }, h("label", { for: "input", id: "input-label" }, "Microphone"), input),
      h("div", { class: "stack" }, h("label", { for: "output", id: "output-label" }, "Speakers or headphones"), output),
      h(
        "div",
        { class: "toggle" },
        h(
          "div",
          { class: "grow" },
          h("label", { for: "noise" }, "Reduce background noise"),
          h("p", { class: "hint" }, "Echo cancellation stays on. Headphones keep the movie out of your mic."),
        ),
        noise,
      ),
      h("div", { class: "row" }, h("p", { class: "hint grow" }, `Couchline ${version}`), done),
    ),
  );
  dialog.addEventListener("close", () => dialog.remove());
  document.body.append(dialog);
  dialog.showModal();
}
