# Couchline architecture

## Goals

- Rooms of up to 8 people (couples most of the time, friend groups sometimes).
- No hard-coded server. Users add a server from a link the owner publishes, or run their own.
- Small installers for macOS, Windows and Linux with signed in-app updates.
- Production-grade voice with echo cancellation and noise removal, working behind home NATs and strict firewalls.

## Pieces

```
desktop app (Tauri, Rust)                        server (one host, fixed public IP)
┌───────────────────────────────┐                ┌──────────────────────────────────────┐
│ UI (HTML/TS in system webview)│                │ couchline-server (Go)                │
│ Rust core                     │   HTTPS/WSS    │  - HTTPS: Let's Encrypt with a domain,│
│  - LiveKit Rust SDK  ─────────┼───────────────►│    or self-signed + pinned fingerprint│
│    voice + data channel (sync)│                │  - /api/info, /api/rooms, /api/join   │
│  - audio: cpal capture/playback│               │    (mints LiveKit tokens)             │
│    WebRTC APM (AEC, AGC, NS)  │                │  - /rtc → proxied to LiveKit signaling│
│    optional RNNoise (strong)  │   UDP media    │  - supervises livekit-server          │
│  - VLC control (HTTP iface)   ├───────────────►│ livekit-server (SFU + embedded TURN)  │
│  - YouTube bridge :47480      │  TURN/UDP 443, │  - room.max_participants = 8          │
│  - updater (tauri-plugin)     │  ICE/TCP, TURN/TLS (domain only)                       │
└───────────────────────────────┘                └──────────────────────────────────────┘
        ▲ 127.0.0.1:47480
browser extension (YouTube tab)
```

## Why these choices

- **Tauri** over Flutter and Electron: smallest installers, built-in signed updater on all three OSes.
- **Voice in Rust, not in the webview**: Linux WebKitGTK often ships without WebRTC. The LiveKit Rust SDK bundles Chrome's libwebrtc, so every OS gets the same engine, including the audio processing module (`libwebrtc::native::apm::AudioProcessingModule`: echo canceller, gain controller, high-pass filter, noise suppression; 10 ms frames).
- **RNNoise** (`nnnoiseless`, pure Rust) as the "Strong" noise removal setting for fans and keyboards.
- **LiveKit** over a hand-written SFU: production-grade (Pion-based), Apache-2.0, embedded TURN, room size limits, data channels. Our Go server stays small: rooms, tokens, TLS, proxy.
- **Sync over LiveKit reliable data packets**: one connection per person, presence for free, TURN fallback also covers sync.

## Servers and links

- **Server link** (owner publishes it in a tutorial): `couchline://server?host=watch.example.com` or, without a domain, `couchline://server?host=203.0.113.5:47443&fp=<sha256 of the certificate>`. The server's `/` page shows the same link with an "Open in Couchline" button.
- **Room invite**: `couchline://join?host=…[&fp=…]&room=<id>`. Room IDs are 128 random bits; the ID is the room secret.
- Anyone with the server link may create rooms. Limits per IP on room creation and joins; rooms expire after 30 days unused.
- The app keeps a list of servers; users add a server from a link, or by typing the host.

## Sync protocol (data packets, topic `sync`)

Messages: `{type: "sync", state, t, sent, reason, rate}` and `{type: "hello"}`. `rate` is the playback speed (1 is normal); changing it sends `reason: "rate"`. Older apps leave `rate` out, and the receiver then keeps its own speed. Groups add:

- A newcomer sends `{type: "state-request"}`. Only the participant who joined earliest among the others answers, so 7 peers do not all seek the newcomer.
- After an ad ends, the player sends `state-request` instead of a play event.
- If a newcomer hears no `sync` within 3 s (the earliest member may not be watching), it sends `{type: "state-request", reason: "any"}` once, and everyone watching answers.

Shared links (same topic):

- Opening an http(s) link (YouTube or a movie on a web server) sends `{type: "media", url, reason: "open"}`. Everyone in the room who is not already watching that link opens it. Local files are never sent.
- A newcomer's room screen sends `{type: "media-request"}` once it listens for events. Everyone watching a shared link answers `{type: "media", url, reason: "current"}`; the newcomer sees "<name> is watching … Join in", which opens the link and then catches up through `state-request`.
- Received links pass the same check as local ones (`player::shareable`: http/https with a host, at most 2048 bytes). VLC gets the URL after `--`, so it cannot become an option.

## Self-hosting

`install.sh` on any 64-bit Linux with systemd: downloads `couchline-server` and `livekit-server`, writes config with fresh keys, opens ports, starts one systemd unit, and prints the server link. Docker Compose file for people who prefer containers.

Ports: TCP 443 (or 47443 without a domain) for HTTPS/WSS; UDP 443 for TURN/UDP (when 443 is free); TCP 7881 ICE/TCP; UDP 50000–60000 media.

## Updates

The app checks for a newer release on every launch and shows a banner. Nothing installs until the user clicks **Update and restart**.

`tauri-plugin-updater` with a minisign key. GitHub Actions (`tauri-action`) builds dmg (arm64, x86_64), NSIS exe (Windows) and AppImage/deb/rpm (Linux), and uploads them with `latest.json` to GitHub Releases. All of them update in the app; deb and rpm ask for the user's password. The Arch package is made from the deb and has its own `latest.json` entry. The plugin downloads and verifies it, and the app runs `pkexec pacman -U` on it.
