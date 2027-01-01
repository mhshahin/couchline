// Reads the YouTube player's state a few times per second and applies the
// play/pause/seek/speed commands the Couchline app sends back.
(() => {
  const api = globalThis.browser ?? globalThis.chrome;
  const INTERVAL = 250;

  function player() {
    const video = document.querySelector("#movie_player video.html5-main-video")
      ?? document.querySelector("#movie_player video");
    return { box: document.querySelector("#movie_player"), video };
  }

  function videoId() {
    const url = new URL(location.href);
    return url.searchParams.get("v") ?? url.pathname.match(/^\/(?:shorts|live)\/([\w-]+)/)?.[1] ?? "";
  }

  function report() {
    const { box, video } = player();
    let state = "idle";
    if (video && video.readyState > 0 && videoId()) {
      if (box?.classList.contains("ad-showing")) state = "ad";
      else state = video.paused ? "paused" : "playing";
    }
    const length = video && Number.isFinite(video.duration) ? video.duration : 0;
    return {
      type: "couchline-report",
      state,
      t: state === "ad" || !video ? 0 : video.currentTime,
      length: state === "ad" ? 0 : length,
      rate: video?.playbackRate ?? 1,
      focused: document.visibilityState === "visible" && document.hasFocus(),
    };
  }

  // Browsers only let a page play sound after someone has clicked or typed in
  // it. A tab the app just opened has had neither, so the first remote "play"
  // is refused. Playing muted is always allowed: start muted to stay in sync,
  // and turn the sound on at the first click or key press in the tab.
  let soundPrompt = null;

  function restoreSound(event) {
    const { video } = player();
    if (video) video.muted = false;
    removeEventListener("pointerdown", restoreSound, true);
    removeEventListener("keydown", restoreSound, true);
    // A click on the prompt itself removes it in its click handler: removing
    // it now would let the click fall through to the video and pause it.
    if (event?.target !== soundPrompt) {
      soundPrompt?.remove();
      soundPrompt = null;
    }
  }

  function askForSound(box) {
    addEventListener("pointerdown", restoreSound, true);
    addEventListener("keydown", restoreSound, true);
    if (soundPrompt?.isConnected || !box) return;
    soundPrompt = document.createElement("button");
    soundPrompt.type = "button";
    soundPrompt.textContent = "Couchline started the video muted. Click to turn the sound on.";
    soundPrompt.style.cssText = [
      "position:absolute", "top:16px", "left:50%", "transform:translateX(-50%)", "z-index:100",
      "padding:10px 16px", "border:0", "border-radius:999px", "cursor:pointer",
      "font:500 14px/1.2 system-ui,sans-serif", "color:#1b1712", "background:#f2c46d",
      "box-shadow:0 6px 24px rgb(0 0 0 / .35)",
    ].join(";");
    // Keep the click away from YouTube, which would toggle pause.
    soundPrompt.addEventListener("click", (event) => {
      event.stopPropagation();
      restoreSound();
      soundPrompt?.remove();
      soundPrompt = null;
    });
    box.append(soundPrompt);
  }

  function play(box, video) {
    video.play().catch((error) => {
      if (error?.name !== "NotAllowedError") return;
      video.muted = true;
      video.play().then(() => askForSound(box), () => {});
    });
  }

  function apply(command) {
    const { box, video } = player();
    if (!video || box?.classList.contains("ad-showing")) return;
    if (command.cmd === "pause") video.pause();
    else if (command.cmd === "play") play(box, video);
    else if (command.cmd === "seek" && Number.isFinite(command.t)) video.currentTime = command.t;
    else if (command.cmd === "rate" && command.rate >= 0.0625 && command.rate <= 16) video.playbackRate = command.rate;
  }

  const timer = setInterval(async () => {
    let reply;
    try {
      reply = await api.runtime.sendMessage(report());
    } catch {
      // Extension was reloaded or removed; this copy of the script is orphaned.
      if (!api.runtime?.id) clearInterval(timer);
      return;
    }
    for (const command of reply?.commands ?? []) apply(command);
  }, INTERVAL);
})();
