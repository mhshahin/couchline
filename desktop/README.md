# Couchline desktop

Tauri 2 app for macOS, Windows and Linux. Up to 8 people share a room: voice
through LiveKit with echo cancellation and noise suppression, and play, pause
and seek kept in sync for VLC files or YouTube (through the browser extension).

## Layout

| Path | What |
|---|---|
| `src/main.ts` | Screen routing, deep links, update banner |
| `src/views/` | `onboarding`, `home`, `room`, `settings` screens |
| `src/api.ts` | Typed wrappers for the Rust commands and session events |
| `src/dom.ts` | `h()` element helper, icons, toasts |
| `src/styles.css` | Design tokens (top of file) and all styles |
| `src-tauri/src/session.rs` | LiveKit room: mic, deafen, "mute for me", speaking, quality |
| `src-tauri/src/sync.rs` | Playback sync rules over LiveKit data packets |
| `src-tauri/src/player/` | VLC HTTP control and the YouTube extension bridge (port 47480) |
| `src-tauri/src/net.rs` | Server API client, pinned-certificate TLS, local TLS tunnel for LiveKit |
| `src-tauri/src/links.rs` | `couchline://server` and `couchline://join` links |
| `src-tauri/src/settings.rs` | Name, servers, recent rooms, audio devices |
| `src-tauri/src/updates.rs` | Update check at launch and install, including pacman |
| `src-tauri/src/commands.rs` | Tauri commands the UI calls |
| `packaging/arch/` | Arch and Manjaro package, made from the `.deb` |

See `../docs/architecture.md` for the protocol and security model.

## Develop

```sh
npm ci
npm run tauri dev
```

Checks, as CI runs them:

```sh
npx tsc --noEmit && npm run build
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Linux builds need WebKitGTK and clang 21+ (`CXX=clang++-21`); the list is in
`../.github/actions/linux-deps/action.yml`.

## Release

Bump `version` in `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` and `package.json`, then
push a matching tag (`v1.0.1`). CI signs the update bundles with the
`TAURI_SIGNING_PRIVATE_KEY` secret; the public key is in `tauri.conf.json`.
Details are in `../AGENTS.md`.
