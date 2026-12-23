# AGENTS.md

Guide for AI coding assistants (and humans) working in this repo. Read `docs/architecture.md` before changing code.

## Layout

| Path | What | Stack |
|---|---|---|
| `browser_extension/` | YouTube sync extension (MV3, Chrome + Firefox) | plain JS |
| `server/` | `couchline-server`: rooms, LiveKit tokens, HTTPS, `/rtc` proxy | Go |
| `desktop/` | Desktop app | Tauri 2 (Rust core, TypeScript UI) |
| `docs/` | design notes | |

## Rules

- **The extension protocol is shared.** `POST http://127.0.0.1:47480/state` with `X-Couchline: 1`; reply `{"commands": [...]}`. Changing it means changing `desktop/src-tauri/src/player/browser.rs` and `browser_extension/` together.
- **Secrets**: room IDs are secrets (they are the invite). Never log them, the LiveKit API secret, or tokens.
- No hard-coded servers. Servers come from server links or user input.

## Commands

```sh
# server
cd server && gofmt -l . && go vet ./... && go test -race ./...
go build -trimpath -ldflags "-s -w -X main.version=dev" -o couchline-server .

# desktop
cd desktop && npm ci && npm run tauri dev
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test   # in desktop/src-tauri
desktop/scripts/build-linux.sh   # Linux AppImage via Docker, from any OS
```

## Conventions

- Go: standard library first, `log/slog`, errors returned not panicked, small focused tests next to the code (table-driven when cases repeat), `gofmt`.
- Rust: `rustfmt`, `clippy -D warnings`, `thiserror` for error types, no `unwrap()` outside tests.
- TypeScript: strict mode, no framework unless it pays for itself, accessible markup (labels, focus states, keyboard paths).
- UI: minimal and calm. One primary action per screen, 8 px spacing grid, WCAG AA contrast, respects reduced motion and the OS light/dark setting. Colors and type live as CSS variables at the top of `desktop/src/styles.css` ("lamp-lit living room": amber lamp accent, green for speaking); titles use the bundled Bricolage Grotesque, body text the system font. People appear as seats on a couch (`.couch`, `.seat`); keep that the one signature element.
- Commit messages: imperative mood, explain why.

## Releases

Tag `vX.Y.Z` matching `desktop/src-tauri/tauri.conf.json` `version` (bump `Cargo.toml` too). `.github/workflows/build.yml` builds macOS (arm64, x86_64), Windows and Linux (AppImage, deb, rpm, Arch package) installers plus `latest.json`, the server tarballs, `SHA256SUMS` and `install.sh` into one release, then publishes it. The updater and the server installer both read `releases/latest/download/`, so never publish a release without those assets.

Updates: the app checks on every launch (`desktop/src-tauri/src/updates.rs`). `tauri-plugin-updater` installs every format except the Arch package, which `updates.rs` hands to `pacman -U`. That package is the `.deb` repackaged by `desktop/packaging/arch/`; it has its own `linux-x86_64-pacman` entry in `latest.json`.

Needs repo secrets `TAURI_SIGNING_PRIVATE_KEY` (+ `_PASSWORD`). The private key never goes in the repo. Installers are not code-signed yet: macOS Gatekeeper and Windows SmartScreen warn on first launch.

LiveKit's `webrtc-sys` needs clang 21+ on Linux (`CXX=clang++-21`; see `.github/actions/linux-deps`) and the link flags in `desktop/.cargo/config.toml`.

## Testing a server locally

```sh
git clone --depth 1 https://github.com/livekit/livekit /tmp/lk && (cd /tmp/lk && go build -o /tmp/livekit-server ./cmd/server)  # or download a release
cd server && go run . -public-host 127.0.0.1 -listen 127.0.0.1:47443 -data /tmp/cl-data \
  -livekit-bin /tmp/livekit-server -turn-udp-port 0
```

The log prints the server link. `curl -k https://127.0.0.1:47443/api/info` checks it.
