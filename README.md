# Human Wiki

An encrypted, local-first wiki of the people you know: a page per person with an
infobox, group pages, a live graph of your connections, and reminders for
birthdays and other occasions. Nothing leaves your device.

Status: early MVP. Desktop and Android, synced over Wi-Fi.

## What works now

- **Vault**: create, unlock, lock, recover with a recovery code, change passphrase,
  replace the recovery code, auto-lock when idle (10 minutes by default). The database is SQLCipher (whole-file encryption);
  the vault key is wrapped with Argon2id + XChaCha20-Poly1305.
- **People**: names, nicknames, name in original script, gender, pronouns, birthday
  (year optional), death date, closeness (six levels, stored 0–100), Markdown page
  with `[[wiki links]]`, extra infobox rows, backlinks ("Mentioned on").
- **Groups**: nestable, colour, badge, priority, their own page, members with roles.
- **Relations**: parent/child, sibling, partner, spouse, friend, colleague, classmate,
  other; can be marked as ended.
- **Occasions**: for people and groups; fixed date or "nth weekday of a month";
  first year for anniversary counts; importance.
- **Gift ideas** with status, and a warning when an idea repeats a past gift.
- **Photos** for people and groups, with captions and a portrait. Each photo is
  re-encoded when added, which removes location and camera details, then stored
  encrypted; the app decrypts it in memory to show it and refuses while locked.
- **Upcoming**: the next 60 days (adjustable), deceased people's birthdays left out
  (memorials kept).
- **Reminders**: one daily digest at a time you choose, plus a separate notification
  for high-importance occasions; reminders ahead of birthdays (7 days for close people
  by default). They work while the vault is locked, from `reminders.json`, which holds
  only what each person's or group's *locked reminder level* allows (full, label,
  initials, generic, off; default: their label, else nothing personal).
- **Settings** with a Global → Group → Person cascade. When someone's groups disagree,
  the most private level and the most attentive importance win, and one muted group
  can't silence someone. Edit pages show the inherited value, where it comes from,
  and a preview of the locked reminder text.
- **Desktop**: tray icon, closing the window keeps reminders running, start at login
  (release builds only).
- **Graph**: force-directed, you in the centre, closeness rings, hover highlights,
  filters.

- **Android**: project and native reminder code (alarm once a day, survives restarts,
  no backups to Google). Test APKs are built by GitHub Actions; see
  [docs/android.md](docs/android.md).

- **Wi-Fi sync** between your devices, with no server: pair a new device by typing an
  8-digit code shown on one you already use; after that they sync on their own
  whenever both apps are unlocked on the same network (or on demand). Edits to
  different fields of the same page merge; photos travel too. Devices find each other
  automatically, or by typing an address on networks that block that. See
  [docs/sync.md](docs/sync.md).

Not yet: import/export, holiday packs, contacts import, backups.

## Layout

```
crates/hw-core   Rust core: crypto, vault, data model, dates, settings, reminders,
                 sync bookkeeping (sync.rs) and the pairing/sync protocol (net.rs)
.github          CI: tests on every push; Android APK on demand
src-tauri        Tauri 2 app: commands over hw-core, reminder agent, tray,
                 sync service (listener, discovery, background syncing)
  gen/android    Android project; reminders/ holds the native reminder code
ui               Svelte 5 + TypeScript front end
  src/lib/mock.ts  in-memory demo backend used only in a plain browser
  src/locales      translation catalogs (English for now)
```

## Running it

Prerequisites: Rust (stable), Node 20+, and Tauri's
[system prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS
(on macOS, `xcode-select --install` is enough for desktop builds).

```sh
cd ui
npm install                   # once
npm run app                   # run the desktop app with hot reload
npm run app:build             # build an installer into target/release/bundle
```

(These run the Tauri CLI from the repository root: it looks for `src-tauri/` below
the folder it's started in, so a plain `npx tauri dev` inside `ui/` fails with
"Couldn't recognize the current folder as a Tauri project".)

The first Rust build compiles SQLCipher and OpenSSL from source and takes a few
minutes; later builds are incremental. The `target/` folder grows to several GB;
`cargo clean` frees it.

UI-only preview with fictional demo data, no Rust needed:

```sh
cd ui && npm run dev          # open http://localhost:1420, any passphrase unlocks
```

## Checks

```sh
cargo test -p hw-core         # core tests, incl. "no plaintext names on disk"
cd ui && npm run check        # Svelte/TypeScript type check
```

`e2e/` drives the real app (Rust backend and encrypted database) through
[tauri-driver](https://v2.tauri.app/develop/tests/webdriver/): create a vault, add a
person, group, occasion, relation and gift, lock, unlock, recover.
`e2e/sync.e2e.mjs` runs two copies side by side (separate `HUMAN_WIKI_DATA_DIR`s) and
pairs and syncs them. tauri-driver runs on Linux and Windows only, so these are meant
for CI rather than macOS.

## Where data lives

The vault is a folder in the app's local data directory:

- macOS: `~/Library/Application Support/app.humanwiki/vault`
- Windows: `%LOCALAPPDATA%\app.humanwiki\vault`
- Linux: `~/.local/share/app.humanwiki/vault`

`vault.json` holds only salts, KDF settings and the wrapped key; `vault.db` is
encrypted, and so are the photos in `media/`. Each device has its own vault with its
own passphrase; sync copies the contents, never the keys. Losing both your passphrase and recovery code means the data is gone.

## Licence

Not chosen yet; all rights reserved until then.
