<p align="center">
  <img src="desktop/src-tauri/icons/128x128@2x.png" width="128" alt="Couchline logo">
</p>

<h1 align="center">Couchline</h1>

<p align="center">Watch together from different homes, with synced playback and voice chat.</p>

<p align="center">
  <a href="https://github.com/mhshahin/couchline/releases/latest"><img src="https://img.shields.io/github/v/release/mhshahin/couchline" alt="Latest release"></a>
  <a href="https://github.com/mhshahin/couchline/actions/workflows/build.yml"><img src="https://github.com/mhshahin/couchline/actions/workflows/build.yml/badge.svg" alt="Build status"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT license"></a>
</p>

Couchline is a desktop app for macOS, Windows and Linux. Up to 8 people join a room and talk while they watch. Everyone plays the video on their own computer, either in VLC or on YouTube in the browser. When one person pauses or seeks, it happens for everyone.

There is no central service. A small server that you or a friend runs carries the voice call and the sync messages. The video itself never goes through it.

> [!NOTE]
> Couchline is young. If something breaks, please [open an issue](https://github.com/mhshahin/couchline/issues).

## Install

Download the file for your system from the [latest release](https://github.com/mhshahin/couchline/releases/latest).

| System | File |
|---|---|
| macOS 12 or later, Apple silicon | `Couchline_*_aarch64.dmg` |
| macOS 12 or later, Intel | `Couchline_*_x64.dmg` |
| Windows (64-bit) | `Couchline_*_x64-setup.exe` |
| Ubuntu 22.04 or later, Debian 12 or later | `Couchline_*_amd64.deb` |
| Arch, Manjaro | `couchline-*-x86_64.pkg.tar.zst` |
| Fedora | `Couchline-*.x86_64.rpm` |
| Other 64-bit Linux | `Couchline_*_amd64.AppImage` |

To watch files and direct video links you also need [VLC](https://www.videolan.org/vlc/).

### macOS

Open the DMG and drag Couchline to Applications. The app is not notarized by Apple, so macOS blocks the first launch. Run this once in Terminal:

```sh
xattr -dr com.apple.quarantine /Applications/Couchline.app
```

You can also open System Settings > Privacy & Security and click **Open Anyway**. Allow the microphone when macOS asks.

### Windows

Run the installer. It is not code-signed, so SmartScreen may show a warning. Click **More info**, then **Run anyway**.

### Ubuntu and Debian

```sh
sudo apt install ./Couchline_*_amd64.deb
```

### Arch and Manjaro

```sh
sudo pacman -U couchline-*-x86_64.pkg.tar.zst
sudo pacman -S --needed vlc vlc-plugin-lua vlc-plugin-ffmpeg
```

### AppImage

```sh
chmod +x Couchline_*_amd64.AppImage
./Couchline_*_amd64.AppImage
```

## Updates

Couchline checks for a new version each time you open it. If there is one, a banner appears with an **Update and restart** button. The app downloads the update, checks its signature, installs it and starts again. On Linux, the deb, rpm and Arch packages ask for your password first.

## Watch together

1. Open the server link you were given (`couchline://server?...`), or paste it into the app. If nobody has a server yet, see [Run a server](#run-a-server).
2. Create a room, click **Invite** and send the link to your friends privately. Anyone with the link can join.
3. Pick a file or paste a link. A web or YouTube link opens for everyone in the room. For a local file, each person needs their own copy.

To reuse the same invite after reopening Couchline, choose **Rejoin room** on your server. Older rooms are under **Other recent rooms**. A new room has a new invite. By default, the server removes rooms after about 30 days without a join.

### YouTube

Each person needs the Couchline browser extension. Download `couchline-browser-extension.zip` from the [latest release](https://github.com/mhshahin/couchline/releases/latest) and unpack it.

- Chrome: open `chrome://extensions`, turn on **Developer mode**, click **Load unpacked** and choose the folder.
- Firefox: open `about:debugging#/runtime/this-firefox`, click **Load Temporary Add-on...** and choose `manifest.json`. Firefox removes temporary add-ons when it quits, so you have to load it again next time.

## Run a server

You need a 64-bit Linux server with systemd and a public IP address. With a domain that points to it:

```sh
curl -fsSL https://github.com/mhshahin/couchline/releases/latest/download/install.sh | sudo sh -s -- --domain watch.example.com
```

Without a domain:

```sh
curl -fsSL https://github.com/mhshahin/couchline/releases/latest/download/install.sh | sudo sh
```

In that case the server uses its IP address and a self-signed certificate. The server link contains the certificate's fingerprint, and the app accepts only that certificate.

The installer sets up `couchline-server` and [LiveKit](https://livekit.io), then prints the server link to share. Anyone with that link can create rooms on your server. Run the same command again to update.

The installer opens these ports in UFW or firewalld. If your hosting provider has its own firewall, open them there too.

| Port | Used for |
|---|---|
| TCP 443 and 80 with a domain, TCP 47443 without | HTTPS and certificates |
| TCP 7881 | Voice, when UDP is blocked |
| UDP 443 | Voice relay (TURN) |
| UDP 50000-60000 | Voice |

### Server admin panel

With a release that includes the panel, add `--admin-port 47481` to your install or update command. If you run the binary directly, start it with `-admin-port 47481`. The panel listens on the server's loopback address. Open an SSH tunnel from your computer:

```sh
ssh -N -L 127.0.0.1:47481:127.0.0.1:47481 YOUR_SSH_HOST
```

In your browser, open `http://127.0.0.1:47481/` and sign in as `admin`. The server generates the password in `admin-password.txt` inside its data directory. With the standard install, read it on the server with `sudo cat /var/lib/couchline/admin-password.txt`. Keep the admin port off the public network.

The panel shows room usage and the server link. Open **Room invite** to copy a link. Choose **Delete room** to remove a saved room and stop Couchline from issuing new join tokens for it. Current calls can continue, and LiveKit tokens already issued can still be used until they expire.

## Build from source

You need Node.js, Rust 1.90 or later, and the [Tauri prerequisites](https://tauri.app/start/prerequisites/). Linux also needs clang 21 or later; the full list is in [`.github/actions/linux-deps`](.github/actions/linux-deps/action.yml).

```sh
git clone https://github.com/mhshahin/couchline
cd couchline/desktop
npm ci
npm run tauri dev
```

The server needs only Go:

```sh
cd server
go build -o couchline-server .
```

## Repository

| Path | What |
|---|---|
| [`desktop/`](desktop) | The app (Tauri: Rust core, TypeScript UI) |
| [`server/`](server) | `couchline-server` (Go) and its installer |
| [`browser_extension/`](browser_extension) | YouTube extension for Chrome and Firefox |
| [`docs/`](docs) | Architecture and protocol notes |

[`AGENTS.md`](AGENTS.md) has the development rules, test commands and release steps.

## License

[MIT](LICENSE). Couchline is not affiliated with VideoLAN, YouTube or LiveKit.
