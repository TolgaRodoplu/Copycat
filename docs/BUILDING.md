# Building Copycat from source

Copycat is a [Tauri 2](https://v2.tauri.app) app. The sync engine is a plain Rust crate (`core/`),
the interface is Svelte 5 (`app/src/`), and Tauri (`app/src-tauri/`) joins the two into native
apps.

## Prerequisites

Everyone needs:

- **Rust 1.90 or newer**, installed with [rustup](https://rustup.rs)
- **Node.js 22.12 or newer**, with npm

Then, for your platform:

### Windows

- **Microsoft C++ Build Tools**, with the *Desktop development with C++* workload:
  `winget install Microsoft.VisualStudio.2022.BuildTools`
- **WebView2**: already installed on Windows 10 (since 2021) and Windows 11.

> Build from **PowerShell** or `cmd`, not Git Bash. Git Bash puts GNU coreutils' `link.exe` ahead
> of the MSVC linker on `PATH`, which fails with a confusing `link: extra operand` error.

### macOS

- **Xcode Command Line Tools**: `xcode-select --install`

### Linux

The WebKitGTK runtime and build tools. On Debian, Ubuntu 24.04+ and Linux Mint 22+:

```sh
sudo apt install build-essential curl wget file libwebkit2gtk-4.1-dev libxdo-dev libssl-dev \
  libayatana-appindicator3-dev librsvg2-dev patchelf
```

(On Ubuntu 22.04, use `libappindicator3-dev` in place of `libayatana-appindicator3-dev`.)

For other distributions, see [Tauri's prerequisites](https://v2.tauri.app/start/prerequisites/#linux).

## Run in development

```sh
git clone https://github.com/TolgaRodoplu/Copycat.git
cd Copycat/app
npm install
npm run tauri dev
```

This starts the Vite dev server on port 1420 and opens the app with hot reload for the interface.
Rust changes rebuild automatically.

## Build installers

```sh
cd app
npm run tauri build
```

The installers appear in `target/release/bundle/`:

| Platform | Output |
|---|---|
| Windows | `nsis/Copycat_x.y.z_x64-setup.exe`, `msi/Copycat_x.y.z_x64_en-US.msi` |
| macOS | `dmg/Copycat_x.y.z_aarch64.dmg`, `macos/Copycat.app` |
| Linux | `appimage/*.AppImage`, `deb/*.deb`, `rpm/*.rpm` |

Each platform normally builds its own installers, which is why releases are built on GitHub Actions
(see [Releases](#releases)).

### The Windows installer from Linux

Tauri can cross-build the NSIS installer (not the MSI) on Linux. With Nix, the `windows` shell has
everything: the Rust MSVC target, `cargo-xwin`, NSIS, and LLVM's `clang-cl`, `lld-link` and
`llvm-rc`.

```sh
nix develop .#windows
cd app
npm run tauri build -- --runner cargo-xwin --target x86_64-pc-windows-msvc
```

The installer lands in `target/x86_64-pc-windows-msvc/release/bundle/nsis/`. On first use,
`cargo-xwin` downloads Microsoft's CRT and Windows SDK libraries, under Microsoft's license terms.
The installer is unsigned, so Windows SmartScreen warns before running it ("More info", then
"Run anyway"). The `LNK4099` warnings during linking are about debug symbols missing from those
libraries and are harmless.

## Android

You'll need:

- **JDK 17 or newer**, with `JAVA_HOME` set
- **Android SDK** with platforms 36 and 37, build-tools and the **NDK**, with `ANDROID_HOME` and `NDK_HOME`
  set. Android Studio's SDK Manager installs all of them.
- The Rust Android targets:
  `rustup target add aarch64-linux-android armv7-linux-androideabi i686-linux-android x86_64-linux-android`

On Windows, also turn on **Developer Mode** (*Settings → System → For developers*). The build
symlinks the Rust library into the Android project, and Windows only allows symlinks with Developer
Mode on.

```sh
cd app
npm run tauri android dev                                  # run on a connected phone or emulator
npm run tauri android build -- --apk --target aarch64 --target armv7   # arm64 and 32-bit ARM phones
```

The APK is written to
`app/src-tauri/gen/android/app/build/outputs/apk/universal/release/`. Release APKs must be signed
before Android will install them. Create a keystore anywhere outside the repository:

```sh
keytool -genkeypair -keystore ~/.config/copycat/android-release.jks -storetype PKCS12 \
  -keyalg RSA -keysize 4096 -validity 10000 -alias copycat
```

Then point the build at it with `app/src-tauri/gen/android/keystore.properties`:

```properties
storeFile=/home/you/.config/copycat/android-release.jks
storePassword=...
keyAlias=copycat
keyPassword=...
```

That file is in `.gitignore`. Without it the release build still runs, unsigned. Back up the
keystore: an installed app only accepts updates signed with the same key.

Release builds are shrunk by R8. Anything only the web page or Rust calls (the
`@JavascriptInterface` bridge, and `JoinRequests` over JNI) needs a keep rule in
`app/proguard-rules.pro`, or it disappears from release builds without any error.

> The Android emulator sits behind NAT, so it can't discover devices on your LAN. Use a real phone
> to test pairing and sync. `adb install path/to/app.apk` sideloads a build.

The Android project in `app/src-tauri/gen/android/` is checked in, because `MainActivity.kt`,
`ShareActivity.kt` and the manifest contain Copycat's own code (multicast lock, the
text-selection and Share entries, and sensitive-clipboard detection).

## Tests and checks

From the repository root:

```sh
cargo test --workspace                                  # unit and integration tests
cargo clippy --workspace --all-targets -- -D warnings   # lints
cargo fmt --all --check                                 # formatting
cd app && npm run check                                 # Svelte and TypeScript type checks
```

The integration tests in `core/tests/` run real QUIC connections over loopback, so they need no
network or second machine.

> Compiling the app crate needs the built interface in `app/dist`. If `cargo` complains that the
> frontend path doesn't exist, run `npm run build` in `app/` once.

## Testing with two devices on one machine

Two instances can run side by side if each gets its own data directory and name:

```sh
# terminal 1
COPYCAT_DATA_DIR=./.dev/a COPYCAT_NAME="Desk PC" cargo run -p copycat-core --example sync -- 4827
# terminal 2
COPYCAT_DATA_DIR=./.dev/b COPYCAT_NAME="Laptop"  cargo run -p copycat-core --example sync -- 4827
```

In PowerShell, set the variables first: `$env:COPYCAT_DATA_DIR="./.dev/a"; $env:COPYCAT_NAME="Desk PC"`.

The `sync` example is a headless node that prints every sync event. Confirm the words in both (or
set `COPYCAT_AUTO_APPROVE=1`), then copy something. Both instances share one system clipboard, so
the second one sees the copy too. To watch one instance receive, give it `COPYCAT_EXCLUDE=<the app
you copy from>` so it doesn't pick up the copy itself.

To run two **GUI** instances, start Vite once (`npm run dev` in `app/`), build with `cargo build`,
and launch `target/debug/copycat` twice with different `COPYCAT_DATA_DIR` and `COPYCAT_NAME`. Two
`npm run tauri dev` processes would fight over port 1420.

### Environment variables

| Variable | Used by | Effect |
|---|---|---|
| `COPYCAT_DATA_DIR` | app, examples | Where the identity key and database live |
| `COPYCAT_NAME` | app, examples | The device name other devices see |
| `COPYCAT_AUTO_APPROVE` | `sync` example | Confirm the words without asking |
| `COPYCAT_JOINING` | `sync` example | Start as a new device asking to join, not as a member |
| `COPYCAT_PORT` | `sync` example | Listen on this port, such as 28420, instead of a random one |
| `COPYCAT_EXCLUDE` | `sync` example | Comma-separated apps to never sync from |

By default the app keeps its data in the platform's app-data folder: `%APPDATA%\dev.copycat.app` on
Windows, `~/Library/Application Support/dev.copycat.app` on macOS, and
`~/.local/share/dev.copycat.app` on Linux.

## Releases

Pushing a tag like `v0.2.0` runs `.github/workflows/release.yml`. It builds Windows, macOS (Apple
silicon and Intel) and Linux installers and attaches them to a **draft** GitHub release, which you
review and publish. Bump the version first in `app/src-tauri/tauri.conf.json`, `Cargo.toml`
(`workspace.package.version`) and `app/package.json`.

The workflow signs desktop updates with the updater key, stored as the repository secrets
`TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`. Installed apps read
`latest.json` from the newest **published** release, so nobody is offered an update until you publish
the draft. For a fork, create your own key with `npx tauri signer generate` and put its public half
and your repository's address in `app/src-tauri/tauri.conf.json`, and change `RELEASES` in
`app/src/lib/copycat.svelte.ts`.

Android APKs need your signing key, so they're built and uploaded by hand for now.

Rust stores the build machine's file paths in the binary, including your home folder and so your user
name. The Nix shells replace them. Anywhere else, set this before building something you'll share:

```sh
export RUSTFLAGS="--remap-path-prefix=$HOME=/build"
```

In PowerShell: `$env:RUSTFLAGS="--remap-path-prefix=$env:USERPROFILE=/build"`.
