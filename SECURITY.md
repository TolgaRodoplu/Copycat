# Security policy

Copycat moves clipboard contents between devices, and clipboards hold passwords, tokens and private
messages. Security reports are taken seriously.

## Reporting a vulnerability

**Please don't open a public issue for a vulnerability.** Report it privately through GitHub:
**Security → Report a vulnerability** on this repository
([direct link](https://github.com/TolgaRodoplu/Copycat/security/advisories/new)).

Please include:

- what an attacker can do, and from where (same LAN, same group, a paired device…)
- steps to reproduce, and the platform and Copycat version
- a proof of concept, if you have one

You'll get an answer within a week. Once a fix is released, the advisory will be published, with
credit to you if you'd like.

## Supported versions

Only the latest release receives security fixes.

## Scope

How Copycat is meant to protect your data, and what it deliberately does not defend against, is
described in [docs/HOW-IT-WORKS.md](docs/HOW-IT-WORKS.md#security-model). Anything that breaks
those guarantees is in scope. Examples:

- a device syncing or receiving clips without being approved
- the group code, or clip contents, being readable from the network
- a peer writing files on another device, or corrupting its data
- sensitive copies being synced while "Skip passwords & sensitive copies" is on
