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
base64 -i debug.keystore | pbcopy   # macOS: copies it to the clipboard
```

Then in the repo on GitHub: **Settings → Secrets and variables → Actions → New
repository secret**, name `DEBUG_KEYSTORE_B64`, paste. Keep `debug.keystore` out of
the repo.

Until the app has backups and sync, treat data on a test build as disposable.

## First run on the phone

- Allow notifications when asked (Android 13 and later ask once).
- Samsung phones put apps to sleep aggressively. To keep reminders arriving, go to
  **Settings → Battery → Background usage limits → Never sleeping apps** and add
  Human Wiki. Other brands have similar settings.
- Screenshots of the app are blocked and the recent-apps preview is blank, on purpose.
- The vault is excluded from Google's cloud backup and from phone-to-phone transfer.

## Building locally (optional)

Needs JDK 17+, the Android SDK command-line tools with an NDK, and the
`aarch64-linux-android` Rust target. Expect several GB of downloads.

```sh
export ANDROID_HOME=~/Library/Android/sdk NDK_HOME=$ANDROID_HOME/ndk/<version>
cd ui && npx tauri android build --debug --target aarch64 --apk
```

To try it on a connected phone with live reload: `npx tauri android dev`.
