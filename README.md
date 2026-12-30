<div align="center">

<img src="app/src-tauri/icons/128x128@2x.png" width="112" alt="Copycat logo">

# Copycat

**Copy on one device, paste on another.**<br>
Free, open-source clipboard sync over your local network. No account, no cloud, no tracking.

[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/TolgaRodoplu/Copycat?include_prereleases&label=download)](https://github.com/TolgaRodoplu/Copycat/releases/latest)
![Platforms](https://img.shields.io/badge/platforms-Windows%20%7C%20macOS%20%7C%20Linux%20%7C%20Android-informational)

[Download](#download) · [How to use it](#how-to-use-it) · [How it works](docs/HOW-IT-WORKS.md) · [Build from source](docs/BUILDING.md) · [Contributing](CONTRIBUTING.md)

</div>

<!-- Screenshots: add images under docs/screenshots/ and reference them here, e.g.
<p align="center"><img src="docs/screenshots/desktop.png" width="720" alt="Copycat on Windows"></p>
-->

Copycat keeps the clipboards of your computers and phone in sync, as long as they're on the same
Wi-Fi or wired network. Copy a link or a paragraph on your PC, then paste it on your laptop or
phone. Everything travels directly between your devices, end-to-end encrypted.
Nothing ever goes through a server.

## Features

- **Text and links.** Copycat is a clipboard for words: what you copy arrives instantly, ready to
  paste. Images and files are left alone; a tool like LocalSend is made for sending those.
- **Local network only.** Devices find each other automatically. There are no accounts, servers or
  telemetry, and syncing needs no internet connection.
- **Approved devices only.** A 4-digit group code brings devices together, but a new device syncs
  nothing until it's approved. Both screens show the same three words, and you confirm them on
  both, so you know the two devices are really talking to each other.
- **Encrypted and authenticated.** Every connection uses QUIC with TLS 1.3, and both sides prove
  their identity with a pinned Ed25519 key.
- **Skips passwords.** Copies that password managers mark as sensitive are not synced. You can
  also exclude specific apps.
- **History.** You can recopy anything from the last day, week, month or forever, and clear it
  on one device or on all of them.
- **Control per device.** Pause syncing entirely, or turn it off for one device.
- **Lives in the tray.** The desktop app runs from the system tray or menu bar and stays out of
  your way.
- **Android integration.** Send selected text straight from Android's text-selection menu or the
  Share sheet, or send what you just copied from Copycat's notification or a Quick Settings tile.

## Platform support

| Platform | Status |
|---|---|
| Windows 10 / 11 | 🧪 Beta |
| Android 7+ | 🧪 Beta |
| macOS 10.13+ | 🧪 Experimental: builds, not yet tested on hardware |
| Linux (X11, or Wayland via XWayland) | 🧪 Beta |
| iOS / iPadOS | 🗓️ Planned |

## Download

Get the latest version from the **[Releases page](https://github.com/TolgaRodoplu/Copycat/releases/latest)**
or from **[tolgarodoplu.com](https://tolgarodoplu.com)**.

### Windows

Download `Copycat_x.y.z_x64-setup.exe` (or the `.msi`) and run it.

> Builds are not code-signed yet, so Windows SmartScreen may show "Windows protected your PC".
> Click **More info → Run anyway**. The first time Copycat starts, allow it through Windows
> Firewall on **private networks**, or other devices won't be able to reach it.

### macOS

Download the `.dmg` for your Mac (`aarch64` for Apple silicon, `x64` for Intel), open it, and drag
Copycat into Applications.

> Builds are not notarized yet, so macOS will say the app "cannot be opened". Right-click Copycat
> in Applications and choose **Open**, or run
> `xattr -dr com.apple.quarantine /Applications/Copycat.app` once.

### Linux

Choose a package:

- **AppImage** (any distribution): `chmod +x Copycat_*.AppImage && ./Copycat_*.AppImage`
- **Debian / Ubuntu**: `sudo apt install ./copycat_*_amd64.deb`
- **Fedora / openSUSE**: `sudo dnf install ./copycat-*.x86_64.rpm`

Copycat reads the clipboard through X11. On Wayland it works through XWayland, which most desktops
run by default.

### Android

Download the `.apk` from the Releases page and open it. Your browser or file manager will ask you
to allow installing apps from that source. Google Play listing: coming soon.

### Updates

Copycat tells you when there's a new version. On Windows, macOS and the Linux AppImage it installs
the update when you click **Update**; elsewhere it opens the download page. Installing a new version
over the old one keeps your group and history.

### iOS

Planned. An App Store release will follow once the iOS app exists.

## How to use it

1. **Install Copycat on two or more devices** on the same network.
2. **On the first device, create a group.** Copycat suggests a 4-digit code; keep it or pick your
   own.
3. **On every other device, enter the same code.** The devices already in your group show three
   words. Check that the new one shows the same, then choose **Approve** on any device in the group
   and **They match** on the new one.
4. **Copy something.** It appears on your other devices within a moment. Paste as usual, or pick an
   older item from the history.

On **Android**, apps can't read the clipboard in the background (Android 10 and newer block it).
To send from your phone, do one of these:

- select text and choose **Copycat** in the selection menu (Samsung phones hide new entries until you turn
  Copycat on under the selection menu's **Manage apps**)
- share text to **Copycat** from any app's Share sheet
- copy text, then tap Copycat's notification or its Quick Settings tile
- open Copycat and tap **Send my clipboard**

Text sent *to* your phone lands on its clipboard while Copycat is running. You can also tap any
item in the history to copy it.

## Troubleshooting

**My devices don't see each other**
- Make sure they're on the same network. A guest network or "AP/client isolation" on the router
  keeps devices apart.
- Allow Copycat through your firewall on private networks. It needs local UDP traffic: mDNS on port
  5353 and QUIC on port 28420.
- A VPN can route local traffic away from your LAN. Try with the VPN off.
- Check that every device uses the same 4-digit code.

**A device says "Waiting for approval" forever.** Open Copycat on a device that's already in the
group; the approval dialog appears there. Requests expire after two minutes.

**"Update Copycat on this device".** Devices with different versions usually work together. When a
version changes how they talk to each other, Copycat tells you which device to update.

**I denied a device by mistake.** A denied device is blocked for ten minutes, then it can ask again.

**A password got synced.** Copycat only skips copies that the source app marks as sensitive. Add
that app to *Settings → Skip passwords & sensitive copies → Never sync from these apps* (Windows and
macOS), and please open an issue
naming the app.

## Privacy and security

Your clips never leave your local network. Discovery, pairing and transfers all happen directly
between your devices. The only server Copycat contacts is GitHub: once a day it asks for the latest
version, so GitHub sees your IP address, but nothing about your devices or clips. You can turn that
off in Settings. Your 4-digit code is never broadcast; devices advertise only a
keyed hash of it. History lives in a local database on each device, and you choose how long it's
kept.

The full design, including what an attacker on your network can and cannot do, is in
**[docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md)**. To report a vulnerability, see
[SECURITY.md](SECURITY.md).

## Building from source

Copycat is a [Tauri 2](https://tauri.app) app: a Rust core with a Svelte 5 interface.

```sh
git clone https://github.com/TolgaRodoplu/Copycat.git
cd Copycat/app
npm install
npm run tauri dev
```

Prerequisites for each platform, release builds, Android and testing are covered in
**[docs/BUILDING.md](docs/BUILDING.md)**.

## Contributing

Bug reports, testing on macOS and other Linux desktops, translations and pull requests are all welcome.
Start with [CONTRIBUTING.md](CONTRIBUTING.md); [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md) explains the
code, the project's direction and how changes are made.

## About this project

Copycat started with a simple need: I wanted to sync my clipboard between
my devices with a clean, good-looking UX, and none of the existing apps felt right. So I decided to
try building it myself.

Treat it like any young project: read the [security notes](docs/HOW-IT-WORKS.md),
and if something looks wrong, [open an issue](https://github.com/TolgaRodoplu/Copycat/issues).

## License

Copycat is free and open source under the [MIT License](LICENSE). You can use, copy, modify and
distribute it, including commercially.
