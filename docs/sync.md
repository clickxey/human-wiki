# Wi-Fi sync

Devices sync directly with each other on the local network. There is no server and
no account; data never leaves the devices you paired.

## Using it

1. On the device that has your wiki: **Settings → Devices → Add a device**. It shows
   an 8-digit code for five minutes, and this device's address.
2. On the new device: install Human Wiki, choose **Join it** on the first screen, pick
   a passphrase for this device, then pick the device offering a code (or type its
   address) and enter the code.
3. The new device receives everything, photos included. From then on both sync
   whenever they're unlocked on the same network: changes are pushed within about
   half a minute, and the devices check each other every few minutes. **Sync now**
   does it immediately.

Both apps need to be open and unlocked: a locked app neither listens nor announces
itself, because its database can't be read without your passphrase.

Only a new, empty device can join. Two wikis that were started separately can't be
merged by pairing (that's a later "import" feature).

### When devices don't find each other

Discovery uses mDNS (Bonjour). Some guest networks and phone hotspots block it. Type
the address shown under the code instead (e.g. `192.168.43.1`, or `192.168.43.1:51234`
when the usual port 47381 was taken). After the first sync the address is remembered,
and background syncing falls back to it.

Firewalls: the desktop app listens on TCP port 47381 (any free port if that one is
taken). On macOS 15 and later, the app asks for *Local Network* access the first time
it looks for devices; allow it (System Settings → Privacy & Security → Local Network
if you missed the prompt). Apple notes this works best for properly signed apps, so a
self-built, unsigned copy may need that toggle switched on by hand. If the macOS
firewall is on, it may also ask whether to accept incoming connections.

Android 17 and later ask for the *nearby devices / local network* permission; sync
needs it.

## How it works

**Change tracking.** Every column of every synced row has a clock entry
(`sync_clock`): a hybrid logical clock (wall time, counter, device id) and a local
sequence number. SQLite triggers write these, so the rest of the code doesn't know
about sync. Deletes are tombstones and sync like any other change.

**Merging.** Per column, the later clock wins. Editing a birthday on the phone and the
page text on the laptop keeps both; editing the same field on both keeps the later
edit. Memberships, infobox rows and settings have ids derived from their content, so
the same record made on two devices independently becomes one row.

**What gets sent.** Each device remembers, per paired device, the last local sequence
number that device has acknowledged, and sends only newer changes, leaving out
changes that came from that device. Rows travel whole within a page, so a new record
never arrives in unusable halves.

**Pairing.** SPAKE2 (a password-authenticated key exchange) with the 8-digit code: an
attacker on the network gets one guess per attempt and learns nothing by watching.
Both sides confirm the shared key, then exchange long-term X25519 public keys and the
wiki id over it. Three wrong codes burn the code.

**Sessions.** Noise `IK` (X25519, ChaCha20-Poly1305, BLAKE2s) with those keys. Both
devices prove their identity; an unpaired device can't complete the handshake. After
the handshake each side sends its changes, then asks for photos it lacks. Photos are
decrypted for sending, checked against the checksum in their record on arrival, and
re-encrypted with the receiving device's own key.

**Discovery.** The mDNS announcement carries only a random device id and whether a
pairing code is open; no names.

## Limits (for now)

- Both apps must be unlocked at the same time.
- Same-field conflicts are resolved by time; there's no "keep both" view yet.
- If two devices' clocks are far apart, the one ahead tends to win same-field
  conflicts (the clocks then stay in step, so this doesn't drift further).
- Restoring a copy of one device's vault onto another device makes them share a device
  id; pair fresh devices instead.
