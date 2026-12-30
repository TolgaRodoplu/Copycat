# Developing Copycat

This is the guide to working on the code: what the project is for, how it's organised, how changes are
made, and which rules are easy to break without noticing. Read it before your first change.

- To install the tools, build and run, see [BUILDING.md](BUILDING.md).
- For the protocol and the security model, see [HOW-IT-WORKS.md](HOW-IT-WORKS.md).
- For issues and pull requests, see [CONTRIBUTING.md](../CONTRIBUTING.md).

## Direction

Copycat does one thing: it keeps the clipboards of your own devices in sync over your local network.

**Settled.** Please open an issue before working against any of these:

- **Text and links only.** Images and files are out of scope; other tools send those well.
- **Local network only.** No accounts, servers, relays or telemetry. The one exception is the update
  check, which asks GitHub for the latest version and can be turned off.
- **A person approves every device,** on both screens. The group code only helps devices find each
  other and is never treated as a secret.
- **One core, one interface.** The Rust core and the Svelte interface are shared by every platform.
- **The interface follows the system language.** English and Turkish today, with no language picker.

**Next:**

- Testing on macOS hardware and on more Linux desktops
- Signed Windows builds and notarized macOS builds
- Android on Google Play, and APKs built by the release workflow
- An iOS / iPadOS app

## Architecture

```
app/src/             Svelte 5 interface: renders state, sends commands
      │  Tauri commands ↓      ↑ events on "copycat://event"
app/src-tauri/       Tauri 2 shell: tray, windows, Android glue; forwards to the core
      │  Node methods ↓        ↑ SyncEvent channel
core/                copycat-core: all protocol, trust, storage and clipboard logic
```

`core/` has no Tauri dependency, so mobile extensions and headless tools can use it directly.

| File | Responsibility |
|---|---|
| `core/src/sync.rs` | The engine, `Node`: discovery, connections, pairing and clip traffic |
| `core/src/transport.rs` | QUIC, key pinning, the message types and the pairing exchange |
| `core/src/discovery.rs` | mDNS, the group tag and `PROTOCOL_VERSION` |
| `core/src/fingerprint.rs` | The three check words and the commitment behind them |
| `core/src/identity.rs` | The device's Ed25519 key |
| `core/src/clipboard.rs` | Watching and writing the clipboard, the echo guard, sensitive copies |
| `core/src/store.rs` | SQLite: trusted devices, history, settings |
| `core/src/state.rs` | The state the interface reads |
| `app/src-tauri/src/lib.rs` | Commands, tray, and the calls into Android |
| `app/src/lib/copycat.svelte.ts` | The only interface store |
| `app/src/lib/i18n.ts` | Every interface string, in English and Turkish |
| `app/src-tauri/gen/android/` | The Android project: activities, sync service, notifications |

## Making a change

1. **Find the right layer.** Protocol, trust or storage belongs in `core/`. If the interface seems to
   need protocol logic, the core is missing a method or an event.
2. **For a bug, write a failing test first.** Most bugs here look like a working app, so a test is
   the only lasting proof of a fix.
3. **Make the change,** following the rules below.
4. **Run the checks** from the repository root:

   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cd app && npm run check
   ```

5. **Try it for real.** Run two nodes on one machine
   ([how](BUILDING.md#testing-with-two-devices-on-one-machine)). Changes to discovery, pairing or
   Android need two physical devices. Test Android changes in a release build too, because R8 removes
   code that a debug build keeps.
6. **Update the docs** in the same change if behaviour changed: `HOW-IT-WORKS.md` for the protocol,
   `README.md` for anything users see.

Conventions:

- Commit messages follow `type(scope): what changed`, for example
  `fix(sync): keep the newer link when two overlap`.
- Comments explain why, not what.
- New interface text goes in `i18n.ts` in both languages; a missing translation fails
  `npm run check`. Android's own strings are in `res/values/` and `res/values-tr/`.
- Use invented names, addresses and codes in tests, docs, logs and screenshots. Never commit keys,
  databases, logs or signing files.
- Log device names and IDs if needed, but never clipboard text, the group code or private keys.

## Rules that fail silently

Breaking one of these produces an app that still looks fine.

### Versions

- **Old and new versions must keep working together.** Stores update devices on different days. Add
  new messages instead of changing old ones: a device skips a message it doesn't know. New fields
  need `#[serde(default)]`.
- **Raise `PROTOCOL_VERSION` and `ALPN` only as a last resort,** and always together. Devices with
  different numbers can't connect, and only tell the user which one to update.
- **The mDNS record keeps its keys in every version.** It's how an older device recognises a newer one.
- **Losing the updater's private key strands every installed desktop app.** They accept only updates
  signed with it.

### Trust and pairing

- **The listener accepts any well-formed key,** and `transport::admit` then sorts it into trusted or
  pairing-only. Pinning at the listener would make pairing impossible. Outgoing connections to known
  devices do pin.
- **`PinnedVerifier` must really verify the TLS signature.** Returning success there would let anyone
  who has seen a public key pose as its owner.
- **Neither side pins before both people confirm.** The approver pins on `JoinConfirm`, the new device
  on `JoinDone`. Never pin on `JoinResponse` alone: anyone can send one.
- **The challenge goes out only once the commitment has arrived.** Otherwise the check words can be
  forged.
- **`EXCHANGES_PER_MINUTE` is a security limit,** not a performance setting. It stops an attacker from
  retrying until the words happen to match.
- **A device joining asks one member at a time.** That member passes the request on (`JoinRelay`), so
  every screen shows the same words. Asking several at once would show a different set for each.
- **An answer from another member names the words it was given for.** Without that check, a late answer
  could approve an exchange nobody looked at.
- **A refusal reaches the whole group before the new device hears of it.** Otherwise it asks the next
  member, and the dialog comes straight back.
- **A device that leaves gets a new key.** A member that was out of reach still trusts the old one, and
  hangs up on a join request from a key it trusts.
- **Members remember the keys that left** and tell anyone who connects (`PeersLeft`). Otherwise a
  device that was off would introduce the dead entry to every device it lets in.
- **Everything a node starts must end when it leaves.** A task that keeps the old node alive keeps its
  port too, and the next group then runs on a random port a firewall may block.
- **Approving a device introduces it to the whole group.** The approver tells every member about the
  new device, connecting to them if necessary, and tells the new device about every member. An
  introduction for an already trusted key is ignored, so it can't undo a rename or a sync setting.

### Network

- **The transport and mDNS are IPv4-only, together.** `sort_addrs` drops IPv6 because the QUIC
  socket is bound to `0.0.0.0`. Change all three or none. On Windows, a `[::]` socket silently
  receives no IPv4 traffic.
- **mDNS reports a device repeatedly, with a growing address list,** and may not repeat a peer whose
  first attempt failed. Treat reports as updates, and leave retries to the 30-second `reconcile`.
- **Every connection we open must also be served.** The other side sends over it, and those clips are
  lost if nobody is reading.
- **Remove a link only when that same connection ends** (`forget_link`). Otherwise a closing connection
  takes its replacement down with it.
- **`MAX_MESSAGE` is derived from `MAX_TEXT`** and allows for the worst case of JSON escaping. Keep
  them tied, or long clips disappear.
- **A wire format change must stay compatible or bump the version:** both `PROTOCOL_VERSION` in
  `discovery.rs` and `ALPN` in `transport.rs`.

### Clipboard

- **Register a clip with the echo guard before writing it.** Otherwise the watcher sends it straight
  back, forever.
- **The first reading at startup and the polling loop share `sample()`.** Otherwise whatever the first
  one skips is sent again at every launch.
- **Nothing is read while files are on the clipboard,** because file managers also put the file's
  name there as text.
- **Clipboard handles stay on their own thread.** X11 and Windows tie them to it.

### Android

- **Code called only from Rust or the web page needs a keep rule** in `proguard-rules.pro`. Without it,
  release builds lose the code with no error.
- **`ExitRequested` stays prevented,** or swiping the app away also stops background sync.
- **`MainActivity` restarts the process if its screen was closed.** Tauri can't rebuild its web view in
  the same process, and the new screen would be blank.
- **`SyncService` stays `START_NOT_STICKY`.** Only `MainActivity` can start the node, so a service
  restarted by Android would run without one.
