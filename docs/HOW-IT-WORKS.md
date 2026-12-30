# How Copycat works

This document covers how devices find each other, how they decide to trust each other, how clips
travel, and what Copycat does and doesn't protect against. The code lives in `core/src/`; each
section names the file to read.

## Overview

```
 ┌──────────── your local network ────────────┐
 │                                            │
 │   Laptop ◄──── QUIC + TLS 1.3 ────► PC     │
 │     ▲          (pinned keys)        ▲      │
 │     │                               │      │
 │     └──────────── Phone ────────────┘      │
 │                                            │
 │   mDNS: "_copycat._tcp", group tag only    │
 └────────────────────────────────────────────┘
             no servers · no accounts
```

Every device runs the same node (`core/src/sync.rs`). Each node watches the local clipboard,
advertises itself on the LAN, keeps one live connection to every approved device in its group, and
sends each new copy to all of them.

## Identity

On first launch each device generates an **Ed25519 key pair** (`core/src/identity.rs`). The private
key is stored in `identity.key` in the app's data folder. On macOS and Linux the file is readable by
your user only; on Windows it inherits your user profile's permissions. The public key *is* the
device's identity. The short device ID that other devices see is the first 8 bytes of its BLAKE3
hash.

## Discovery

Devices announce themselves over **mDNS** as `_copycat._tcp` (`core/src/discovery.rs`). The
announcement carries the device name, platform, public key, QUIC port and a **group tag**:

```
groupTag = HMAC-SHA256(key = group code, message = "copycat")[0..8]
```

A device ignores every announcement whose tag differs from its own. The 4-digit code itself is
never sent.

The tag keeps strangers' devices from showing up in your list, but **it is not a secret**. There
are only 10,000 possible codes, and anyone on your network can work out a code from its tag
instantly. The code is just a meeting point. Trust comes entirely from approval, described next.

## Pairing and approval

Finding a device with a matching tag only means it's worth talking to. Before anything syncs:

1. The new device picks one device in the group, connects over QUIC and sends a **join request**
   (`core/src/transport.rs`). It includes a **commitment**: a BLAKE3 hash of a random number it has picked but not disclosed.
2. The device in the group answers with a random number of its own. Only then does the new device
   disclose the first one, which is checked against the commitment.
3. Both show the same **three words**, for example *blue · otter · 41*. The device in the group
   passes the request and its words on to the others, over their encrypted connections, so every
   device you own shows the same words.
4. You confirm the words on **two** screens: **Approve** on any device in the group, and **They
   match** on the new one. The first answer in the group closes the request on all of them. Then,
   and only then, the two devices **pin** each other's public key. From then on, each refuses a
   connection from that device under any other key.

The device that let the new one in introduces it to the rest of the group, so you only do this once.
Two members that missed each other's introduction go through the same steps when they first meet.

**Why the random numbers.** The words are a BLAKE3 hash of both public keys and both random numbers.
They carry about 18.6 bits (32 colours × 128 animals × 100 numbers), which is easy to compare but
also small enough to search. If the words depended on the keys alone, an attacker in the middle
could generate keys until both screens agreed. The commitment prevents that: each side is bound to
its number before it learns the other's, so an attacker is left with luck, about 1 in 400,000 per
attempt. Each device also takes part in at most ten exchanges a minute in each direction, so
retrying doesn't help either.

**Why both sides confirm.** Anyone can answer a join request and claim to approve it. Your
confirmation on the asking device is what proves that the answer came from the screen in front of
you.

**Refusing.** **Deny** on any device refuses for the whole group, and blocks that key for **ten
minutes** on all of them. If the words differ, a stranger may have answered in your group's place:
choose **They don't** on the new device, and it blocks that key and tries the next device.

A request nobody answers expires after **two minutes** without blocking anything. The new device
then waits for you to choose **Ask again**. Until it's let in, it answers no join requests itself.

**Leaving.** **Change** next to the group code, or **Leave group** in Settings, takes a device out of
its group: it tells the others, which remove it, then forgets the code, the devices and its own key.
Its history stays. A device that was off at the time hears it from the others once it's back. If
there are no others, it keeps the old entry until the device that left joins again, or until you
remove it; the key it trusts no longer exists. **Use a different code** does the same while joining.

## Transport

All traffic uses **QUIC** ([quinn](https://github.com/quinn-rs/quinn)) with **TLS 1.3**
([rustls](https://github.com/rustls/rustls)):

- Each device presents a self-signed certificate carrying its Ed25519 key. TLS verifies the
  handshake signature as usual; trust comes from the pinned key, not from a certificate authority.
- Both sides authenticate (mutual TLS). An outgoing connection to a known device only accepts that
  device's pinned key.
- The listener accepts any well-formed key, but a key it hasn't pinned can only send a join request.
  It can't send or receive clips.
- One connection per device stays open, with keep-alives, so a copy arrives immediately.

## How a clip travels

The clipboard is checked every 300 ms (`core/src/clipboard.rs`). When it changes:

- **Text and links** (up to 1 MB) are sent inline, in one message.
- Each clip carries the **BLAKE3 hash** of its text. The receiver recomputes it and drops a clip
  that doesn't match, so nothing corrupted or tampered with reaches your clipboard.
- Images and files are not synced. While a copied file is on the clipboard, Copycat sends nothing,
  even though some file managers also put the file's name there as text.
- An **echo guard** remembers what Copycat itself just wrote, so a received clip isn't sent straight
  back.

## Sensitive copies

With **Skip passwords & sensitive copies** on (the default), Copycat doesn't sync a copy when:

| Platform | Signal |
|---|---|
| Windows | The clipboard carries `ExcludeClipboardContentFromMonitorProcessing` (set by 1Password, Bitwarden, KeePassXC and others), or the owning app is on your exclude list |
| macOS | The pasteboard carries the `org.nspasteboard.ConcealedType` or `TransientType` marker, or the frontmost app is on your exclude list |
| Linux | The clipboard owner offers `x-kde-passwordManagerHint` (KeePassXC) |
| Android 13+ | The copying app marked the clip `EXTRA_IS_SENSITIVE` |

## What's stored on each device

| What | Where |
|---|---|
| Identity key | `identity.key` in the app data folder |
| History, trusted devices, settings | `copycat.db` (SQLite) in the app data folder |

History is deleted on the schedule you choose (a day, a week, a month, or never). **Clear this device**
removes it from one device, and **Clear on all devices** from every device in the group.

## Updates

Once a day, unless turned off in Settings, Copycat asks GitHub for the latest release. That request
says nothing about you beyond what any download does: your IP address and that it comes from
Copycat. Builds from source and copies from an app store don't ask at all.

Desktop updates are signed (`plugins.updater` in `app/src-tauri/tauri.conf.json`). The app installs
one only if the signature matches the public key it was built with, and only if the signature names
the version it was offered, so an old release can't be passed off as a new one.

Devices also announce their protocol version over mDNS. If two can't talk to each other, both say
which one to update. That announcement isn't authenticated, so it never does more than show a message.

## Security model

Copycat is designed to protect against:

- **Eavesdroppers on your network.** Everything after discovery is encrypted with TLS 1.3.
- **Impersonation and man-in-the-middle attacks.** Keys are pinned, and the approval words come from
  both keys.
- **Strangers who know or guess your group code.** They can ask to join, or pose as a member, but
  sync nothing unless you confirm their words.
- **A malicious or broken peer sending bad data.** Hashes are verified, and oversized messages are
  refused.

Copycat does **not** protect against:

- **An approved device.** Every device in your group receives every clip. Remove devices you no
  longer use from the device list.
- **Malware running as your user.** It can read the clipboard directly anyway, as well as the
  identity key and the history database, which are protected only by your operating system's file
  permissions and not encrypted at rest.
- **Someone on your network sending join requests over and over.** Each one appears as a dialog;
  denying blocks that key for ten minutes. Someone doing this can also use up the ten exchanges a
  minute and keep new devices from pairing while it lasts. Devices already paired aren't affected.
- **Hiding that Copycat is in use.** mDNS announcements reveal that a Copycat device exists on the
  network, along with its name and platform.

Found a gap? Please report it privately, as described in [SECURITY.md](../SECURITY.md).
