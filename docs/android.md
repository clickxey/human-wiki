# Android test builds

The Android app is the same Rust core and UI as the desktop app, plus a small
native part (`src-tauri/gen/android/app/src/main/java/app/humanwiki/reminders/`)
that sends reminders while the app is closed and after a restart.

## Getting a test APK without installing the Android SDK

1. Push the repo to GitHub (a private repo is fine).
2. Open **Actions → Android APK → Run workflow**.
3. When it finishes, download **human-wiki-debug-apk** from the run's page and
   unzip it (about 20–40 MB). On the phone, open the `.apk` and allow installing
   from that app when asked.

Test builds use the debug signature. Android only installs an update over an
existing install if both were signed with the same key, so set a stable key once:

```sh
keytool -genkeypair -v -keystore debug.keystore -storepass android -alias androiddebugkey \
  -keypass android -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
base64 < debug.keystore   # prints it; copy the output
```

Then in the repo on GitHub: **Settings → Secrets and variables → Actions → New
repository secret**, name `DEBUG_KEYSTORE_B64`, paste. Keep `debug.keystore` out of
the repo.

The app has no backups yet: keep your wiki on a second, paired device too, or treat
data on a test build as disposable.

## First run on the phone

- Allow notifications when asked (Android 13 and later ask once).
- Some phone makers put apps to sleep aggressively, which can delay reminders. If
  that happens, exempt Human Wiki from battery optimisation in the phone's battery
  settings; [dontkillmyapp.com](https://dontkillmyapp.com) has steps per brand.
- Screenshots of the app are blocked and the recent-apps preview is blank, on purpose.
- The vault is excluded from Google's cloud backup and from phone-to-phone transfer.

## Building locally (optional)

Needs JDK 17+, the Android SDK command-line tools with an NDK, and the
`aarch64-linux-android` Rust target. Expect several GB of downloads.

```sh
export ANDROID_HOME=<path to the Android SDK> NDK_HOME=$ANDROID_HOME/ndk/<version>
ui/node_modules/.bin/tauri android build --debug --target aarch64 --apk   # from the repo root
```

To try it on a connected phone with live reload: `ui/node_modules/.bin/tauri android dev`.
