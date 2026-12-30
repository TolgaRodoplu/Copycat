# Contributing to Copycat

Thanks for helping. Everything is welcome, small or large: bug reports, testing on hardware,
documentation fixes, translations, and code.

## Ways to help

- **Test on macOS and Linux.** macOS builds, but hasn't been tested on real hardware yet, and Linux
  has only been tried on a few setups. Install a release, try copying text and links both ways, and
  report what happens. Reports that everything works are useful too.
- **Report bugs** with the [bug report form](https://github.com/TolgaRodoplu/Copycat/issues/new/choose).
  Include your OS and version and the Copycat version, and say which devices were involved.
- **Suggest features** with the feature request form. Explain the problem it solves, not only the
  solution.
- **Send a pull request.** For anything larger than a small fix, open an issue first so we can agree
  on the approach before you spend time on it.

Security issues go through [SECURITY.md](SECURITY.md), not public issues.

## Development setup

Follow [docs/BUILDING.md](docs/BUILDING.md) to install the prerequisites and run the app. The
fastest loop is:

```sh
cd app
npm install
npm run tauri dev
```

Then read [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md): how the code is organised, where the project is
heading, and the rules that are easy to break without noticing.

## Project layout

```
core/                 copycat-core: identity, discovery, transport, sync, clipboard, storage.
                      Plain Rust, no Tauri, so mobile extensions can link it too.
  src/sync.rs         the sync engine; all protocol logic lives here
  tests/              integration tests, including real QUIC over loopback
  examples/           headless `sync` and `discover` tools for testing without the GUI
app/
  src/                Svelte 5 interface, shared by desktop and mobile
  src/lib/copycat.svelte.ts   the single UI store; the interface owns no protocol logic
  src-tauri/          the Tauri 2 shell: thin commands that forward to core
  src-tauri/gen/android/      the Android project (Kotlin activities, manifest)
docs/                 user and developer documentation
```

## Before you open a pull request

Run these from the repository root. CI runs the same checks.

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all --check
cd app && npm run check
```

Guidelines:

- **Keep protocol logic in `core`.** The Tauri layer and the UI only forward commands and render
  state.
- **Changes to discovery, pairing, transport or clipboard handling need a test** in `core/tests/`.
  These areas fail silently: a regression usually looks like a working app.
- **Match the surrounding code.** Comments explain *why*, not what. Keep the existing naming.
- **One change per pull request,** with a description of what changed and how you tested it, on
  which platforms.
- **Protocol changes must stay compatible,** or bump `PROTOCOL_VERSION` in `core/src/discovery.rs`
  and say so in the pull request.

## License

By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
