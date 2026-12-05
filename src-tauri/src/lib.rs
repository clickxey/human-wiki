//! Tauri commands: a thin layer over `hw-core`. The vault key and the open
//! database live only in this process; the web UI receives plain view data.
//!
//! Also runs the reminder agent, Wi-Fi sync and, on desktop, the tray icon.

mod agent;
mod messages;
mod sync;

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use hw_core::settings::keys;
use hw_core::{
    GiftInput, GroupFields, KdfParams, OccasionInput, Owner, PersonFields, RelationInput, Scope,
    ScopeSetting, Store, VaultDir,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;
use uuid::Uuid;

use agent::{AgentState, AppConfig};

struct AppState {
    dir: VaultDir,
    data_dir: PathBuf,
    store: Mutex<Option<Store>>,
    last_activity: Mutex<Instant>,
    /// Cached from the vault's settings so the idle check works without the database lock.
    idle_minutes: AtomicU64,
    config: Mutex<AppConfig>,
    sync: sync::Hub,
}

#[derive(Debug, Serialize)]
struct ApiError {
    code: String,
    message: String,
}

impl From<hw_core::Error> for ApiError {
    fn from(e: hw_core::Error) -> Self {
        ApiError {
            code: e.code().into(),
            message: e.to_string(),
        }
    }
}

fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError {
        code: "internal".into(),
        message: e.to_string(),
    }
}

type R<T> = Result<T, ApiError>;

impl AppState {
    fn touch(&self) {
        *self.last_activity.lock().unwrap() = Instant::now();
    }

    /// Runs a read-only operation on the open vault.
    fn with<T>(&self, f: impl FnOnce(&Store) -> hw_core::Result<T>) -> R<T> {
        self.touch();
        let guard = self.store.lock().unwrap();
        let store = guard.as_ref().ok_or(hw_core::Error::Locked)?;
        Ok(f(store)?)
    }

    /// Like `with`, but doesn't count as user activity (background work).
    fn with_store<T>(&self, f: impl FnOnce(&Store) -> hw_core::Result<T>) -> hw_core::Result<T> {
        let guard = self.store.lock().unwrap();
        f(guard.as_ref().ok_or(hw_core::Error::Locked)?)
    }

    /// Runs a change, then rewrites the reminder index so locked reminders stay current.
    fn with_mut<T>(&self, f: impl FnOnce(&Store) -> hw_core::Result<T>) -> R<T> {
        self.touch();
        let guard = self.store.lock().unwrap();
        let store = guard.as_ref().ok_or(hw_core::Error::Locked)?;
        let out = f(store)?;
        self.refresh(store);
        Ok(out)
    }

    /// Rewrites reminders.json and re-reads cached settings. Failures here must never
    /// block an edit, so they are only logged.
    fn refresh(&self, store: &Store) {
        match store.build_reminder_index(hw_core::today()) {
            Ok(index) => {
                if let Err(e) = self.dir.write_reminders(&index) {
                    eprintln!("could not write reminder index: {e}");
                }
            }
            Err(e) => eprintln!("could not build reminder index: {e}"),
        }
        if let Ok(snap) = store.settings_snapshot()
            && let Ok(v) = snap.global(keys::AUTO_LOCK_MINUTES)
            && let Some(m) = v.as_u64()
        {
            self.idle_minutes.store(m, Ordering::Relaxed);
        }
    }

    fn open(&self, store: Store) {
        self.refresh(&store);
        if store.device_info().is_ok_and(|d| d.name.is_empty()) {
            let _ = store.set_device_name(&default_device_name());
        }
        *self.store.lock().unwrap() = Some(store);
        self.touch();
        self.sync.start();
    }

    /// Drops the open database (wiping the key from memory). Returns whether it was open.
    fn lock(&self) -> bool {
        let was_open = {
            let mut guard = self.store.lock().unwrap();
            if let Some(store) = guard.as_ref() {
                self.refresh(store);
            }
            guard.take().is_some()
        };
        if was_open {
            self.sync.stop();
        }
        was_open
    }
}

/// What other devices call this one until it's renamed.
fn default_device_name() -> String {
    let key = if cfg!(target_os = "android") {
        "sync.default_name.android"
    } else if cfg!(target_os = "macos") {
        "sync.default_name.mac"
    } else if cfg!(target_os = "windows") {
        "sync.default_name.windows"
    } else {
        "sync.default_name.linux"
    };
    messages::t(key, &[])
}

/// Argon2 takes up to a second, so key derivation runs off the async workers.
async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> hw_core::Result<T> + Send + 'static,
) -> R<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(internal)?
        .map_err(Into::into)
}

// ---------- Vault ----------

#[derive(Serialize)]
struct VaultStatus {
    exists: bool,
    unlocked: bool,
    /// A new vault still waiting to receive a wiki from another device.
    joining: bool,
}

#[tauri::command]
async fn vault_status(state: State<'_, AppState>) -> R<VaultStatus> {
    let guard = state.store.lock().unwrap();
    Ok(VaultStatus {
        exists: state.dir.exists(),
        unlocked: guard.is_some(),
        joining: guard
            .as_ref()
            .is_some_and(|s| s.join_pending().unwrap_or(false)),
    })
}

/// A vault that will be filled from another device instead of starting empty.
#[tauri::command]
async fn vault_create_joining(state: State<'_, AppState>, passphrase: String) -> R<String> {
    let dir = state.dir.clone();
    let (store, code) =
        blocking(move || dir.create_joining(&passphrase, KdfParams::PASSPHRASE)).await?;
    state.open(store);
    Ok(code.0.to_string())
}

/// Gives up on joining and starts a wiki on this device.
#[tauri::command]
async fn vault_start_own(state: State<'_, AppState>) -> R<()> {
    state.with_mut(|s| {
        s.start_own_wiki()?;
        s.me().map(|_| ())
    })
}

#[tauri::command]
async fn vault_create(state: State<'_, AppState>, passphrase: String) -> R<String> {
    let dir = state.dir.clone();
    let (store, code) = blocking(move || dir.create(&passphrase, KdfParams::PASSPHRASE)).await?;
    state.open(store);
    Ok(code.0.to_string())
}

#[tauri::command]
async fn vault_unlock(state: State<'_, AppState>, passphrase: String) -> R<()> {
    let dir = state.dir.clone();
    let store = blocking(move || dir.unlock(&passphrase)).await?;
    state.open(store);
    Ok(())
}

#[tauri::command]
async fn vault_recover(state: State<'_, AppState>, code: String, passphrase: String) -> R<()> {
    let dir = state.dir.clone();
    let store = blocking(move || dir.recover(&code, &passphrase, KdfParams::PASSPHRASE)).await?;
    state.open(store);
    Ok(())
}

#[tauri::command]
async fn vault_change_passphrase(state: State<'_, AppState>, old: String, new: String) -> R<()> {
    state.touch();
    let dir = state.dir.clone();
    blocking(move || dir.change_passphrase(&old, &new, KdfParams::PASSPHRASE)).await
}

#[tauri::command]
async fn vault_new_recovery_code(state: State<'_, AppState>, passphrase: String) -> R<String> {
    state.touch();
    let dir = state.dir.clone();
    let code =
        blocking(move || dir.replace_recovery_code(&passphrase, KdfParams::PASSPHRASE)).await?;
    Ok(code.0.to_string())
}

#[tauri::command]
async fn vault_lock(state: State<'_, AppState>) -> R<()> {
    state.lock();
    Ok(())
}

#[tauri::command]
async fn vault_touch(state: State<'_, AppState>) -> R<()> {
    state.touch();
    Ok(())
}

// ---------- People ----------

#[tauri::command]
async fn me(state: State<'_, AppState>) -> R<hw_core::Person> {
    state.with(|s| s.me())
}

#[tauri::command]
async fn people_list(state: State<'_, AppState>) -> R<Vec<hw_core::PersonSummary>> {
    state.with(|s| s.list_people())
}

#[tauri::command]
async fn person_page(state: State<'_, AppState>, id: Uuid) -> R<hw_core::PersonPage> {
    state.with(|s| s.person_page(id, hw_core::today(), s.view_options()?))
}

#[tauri::command]
async fn person_create(state: State<'_, AppState>, fields: PersonFields) -> R<hw_core::Person> {
    state.with_mut(|s| s.create_person(fields))
}

#[tauri::command]
async fn person_update(
    state: State<'_, AppState>,
    id: Uuid,
    fields: PersonFields,
) -> R<hw_core::Person> {
    state.with_mut(|s| s.update_person(id, fields))
}

#[tauri::command]
async fn person_delete(state: State<'_, AppState>, id: Uuid) -> R<()> {
    state.with_mut(|s| s.delete_person(id))
}

// ---------- Groups ----------

#[tauri::command]
async fn groups_list(state: State<'_, AppState>) -> R<Vec<hw_core::GroupSummary>> {
    state.with(|s| s.list_groups())
}

#[tauri::command]
async fn group_page(state: State<'_, AppState>, id: Uuid) -> R<hw_core::GroupPage> {
    state.with(|s| s.group_page(id, hw_core::today(), s.view_options()?))
}

#[tauri::command]
async fn group_create(state: State<'_, AppState>, fields: GroupFields) -> R<hw_core::Group> {
    state.with_mut(|s| s.create_group(fields))
}

#[tauri::command]
async fn group_update(
    state: State<'_, AppState>,
    id: Uuid,
    fields: GroupFields,
) -> R<hw_core::Group> {
    state.with_mut(|s| s.update_group(id, fields))
}

#[tauri::command]
async fn group_delete(state: State<'_, AppState>, id: Uuid) -> R<()> {
    state.with_mut(|s| s.delete_group(id))
}

#[tauri::command]
async fn membership_set(
    state: State<'_, AppState>,
    person_id: Uuid,
    group_id: Uuid,
    role: String,
) -> R<()> {
    state.with_mut(|s| s.set_membership(person_id, group_id, &role).map(|_| ()))
}

#[tauri::command]
async fn membership_remove(state: State<'_, AppState>, person_id: Uuid, group_id: Uuid) -> R<()> {
    state.with_mut(|s| s.remove_membership(person_id, group_id))
}

// ---------- Relations, occasions, gifts, fields ----------

#[tauri::command]
async fn relation_add(state: State<'_, AppState>, input: RelationInput) -> R<()> {
    state.with_mut(|s| s.add_relation(input).map(|_| ()))
}

#[tauri::command]
async fn relation_delete(state: State<'_, AppState>, id: Uuid) -> R<()> {
    state.with_mut(|s| s.delete_relation(id))
}

#[tauri::command]
async fn occasion_add(state: State<'_, AppState>, input: OccasionInput) -> R<()> {
    state.with_mut(|s| s.add_occasion(input).map(|_| ()))
}

#[tauri::command]
async fn occasion_update(state: State<'_, AppState>, id: Uuid, input: OccasionInput) -> R<()> {
    state.with_mut(|s| s.update_occasion(id, input).map(|_| ()))
}

#[tauri::command]
async fn occasion_delete(state: State<'_, AppState>, id: Uuid) -> R<()> {
    state.with_mut(|s| s.delete_occasion(id))
}

#[tauri::command]
async fn gift_add(state: State<'_, AppState>, input: GiftInput) -> R<hw_core::Gift> {
    state.with(|s| s.add_gift(input))
}

#[tauri::command]
async fn gift_update(state: State<'_, AppState>, id: Uuid, input: GiftInput) -> R<hw_core::Gift> {
    state.with(|s| s.update_gift(id, input))
}

#[tauri::command]
async fn gift_delete(state: State<'_, AppState>, id: Uuid) -> R<()> {
    state.with(|s| s.delete_gift(id))
}

#[tauri::command]
async fn fields_set(
    state: State<'_, AppState>,
    owner: Owner,
    fields: Vec<(String, String)>,
) -> R<()> {
    state.with(|s| s.set_fields(owner, fields).map(|_| ()))
}

// ---------- Settings ----------

#[tauri::command]
async fn settings_get(state: State<'_, AppState>, scope: Scope) -> R<Vec<ScopeSetting>> {
    state.with(|s| s.scope_settings(scope))
}

#[tauri::command]
async fn setting_set(
    state: State<'_, AppState>,
    scope: Scope,
    key: String,
    value: Option<serde_json::Value>,
) -> R<()> {
    state.with_mut(|s| s.set_setting(scope, &key, value))
}

/// "desktop" or "mobile", so the UI can hide desktop-only options.
#[tauri::command]
fn platform() -> &'static str {
    if cfg!(mobile) { "mobile" } else { "desktop" }
}

#[tauri::command]
async fn app_config_get(state: State<'_, AppState>) -> R<AppConfig> {
    Ok(state.config.lock().unwrap().clone())
}

#[tauri::command]
async fn app_config_set(app: AppHandle, state: State<'_, AppState>, config: AppConfig) -> R<()> {
    config.save(&state.data_dir).map_err(internal)?;
    *state.config.lock().unwrap() = config.clone();
    apply_autostart(&app, &config);
    Ok(())
}

// ---------- Photos ----------

/// Upload: the image bytes arrive as the raw request body (no JSON encoding), the
/// owner in headers. Re-encoding and encryption happen here, off the UI thread.
#[tauri::command]
async fn media_add(
    state: State<'_, AppState>,
    request: tauri::ipc::Request<'_>,
) -> R<hw_core::Media> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(ApiError {
            code: "invalid".into(),
            message: "expected image bytes".into(),
        });
    };
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    };
    let id = Uuid::parse_str(header("x-owner-id")).map_err(|_| ApiError {
        code: "invalid".into(),
        message: "missing owner".into(),
    })?;
    let owner = if header("x-owner-kind") == "group" {
        Owner::Group(id)
    } else {
        Owner::Person(id)
    };
    state.with(|s| s.add_media(owner, bytes, ""))
}

#[tauri::command]
async fn media_list(state: State<'_, AppState>, owner: Owner) -> R<Vec<hw_core::Media>> {
    state.with(|s| s.list_media(owner))
}

#[tauri::command]
async fn media_caption(state: State<'_, AppState>, id: Uuid, caption: String) -> R<hw_core::Media> {
    state.with(|s| s.set_media_caption(id, &caption))
}

#[tauri::command]
async fn media_delete(state: State<'_, AppState>, id: Uuid) -> R<()> {
    state.with(|s| s.delete_media(id))
}

#[tauri::command]
async fn avatar_set(state: State<'_, AppState>, owner: Owner, media: Option<Uuid>) -> R<()> {
    state.with(|s| s.set_avatar(owner, media))
}

/// `hwmedia://localhost/<id>[?thumb]`: decrypts a photo in memory for an <img>.
/// Nothing is written to disk, and nothing is served while the vault is locked.
fn serve_media(
    app: &AppHandle,
    request: &tauri::http::Request<Vec<u8>>,
) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{Response, StatusCode, header};
    let respond = |status: StatusCode| Response::builder().status(status).body(Vec::new()).unwrap();
    let uri = request.uri();
    let Ok(id) = Uuid::parse_str(uri.path().trim_start_matches('/')) else {
        return respond(StatusCode::NOT_FOUND);
    };
    let thumb = uri.query().is_some_and(|q| {
        q.split('&')
            .any(|p| p == "thumb" || p.starts_with("thumb="))
    });
    let state = app.state::<AppState>();
    let guard = state.store.lock().unwrap();
    let Some(store) = guard.as_ref() else {
        return respond(StatusCode::FORBIDDEN);
    };
    match store.read_media(id, thumb) {
        Ok((mime, bytes)) => Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            // Keep decrypted photos out of the webview's disk cache.
            .header(header::CACHE_CONTROL, "no-store")
            .body(bytes.to_vec())
            .unwrap(),
        Err(_) => respond(StatusCode::NOT_FOUND),
    }
}

// ---------- Sync ----------

#[tauri::command]
async fn sync_status(state: State<'_, AppState>) -> R<sync::SyncStatus> {
    Ok(state.sync.status(&state)?)
}

#[tauri::command]
async fn sync_device_name(state: State<'_, AppState>, name: String) -> R<()> {
    state.with(|s| s.set_device_name(&name))
}

#[tauri::command]
async fn sync_pair_open(state: State<'_, AppState>) -> R<String> {
    state.touch();
    Ok(state.sync.pair_open()?)
}

#[tauri::command]
async fn sync_pair_close(state: State<'_, AppState>) -> R<()> {
    state.sync.pair_close();
    Ok(())
}

/// `target` is a nearby device's id or an address typed by the user.
#[tauri::command]
async fn sync_pair_join(app: AppHandle, target: String, code: String) -> R<hw_core::SyncReport> {
    app.state::<AppState>().touch();
    blocking(move || {
        let state = app.state::<AppState>();
        state.sync.pair_join(&state, &target, &code)
    })
    .await
}

#[tauri::command]
async fn sync_now(app: AppHandle, device_id: String) -> R<hw_core::SyncReport> {
    app.state::<AppState>().touch();
    blocking(move || {
        let state = app.state::<AppState>();
        state.sync.sync_with(&state, &device_id)
    })
    .await
}

#[tauri::command]
async fn sync_forget(state: State<'_, AppState>, device_id: String) -> R<()> {
    state.with(|s| s.remove_peer(&device_id))
}

// ---------- Views ----------

#[tauri::command]
async fn upcoming(state: State<'_, AppState>, days: Option<i32>) -> R<Vec<hw_core::UpcomingItem>> {
    state.with(|s| {
        let days = match days {
            Some(d) => d,
            None => s
                .settings_snapshot()?
                .global(keys::UPCOMING_DAYS)?
                .as_i64()
                .unwrap_or(60) as i32,
        };
        s.upcoming(hw_core::today(), days.clamp(0, 400), s.view_options()?)
    })
}

#[tauri::command]
async fn graph(state: State<'_, AppState>) -> R<hw_core::GraphData> {
    state.with(|s| s.graph())
}

// ---------- Background work ----------

/// Every 30 seconds: auto-lock when idle, keep the index fresh across midnight,
/// and send the day's reminders once the digest time has passed.
fn spawn_agent(app: AppHandle) {
    thread::spawn(move || {
        let state_path = app.state::<AppState>().data_dir.join("agent.json");
        loop {
            let state = app.state::<AppState>();

            let idle_limit =
                Duration::from_secs(state.idle_minutes.load(Ordering::Relaxed).max(1) * 60);
            if state.last_activity.lock().unwrap().elapsed() >= idle_limit && state.lock() {
                let _ = app.emit("vault-locked", ());
            }

            let today = hw_core::today();
            if let Some(store) = state.store.lock().unwrap().as_ref() {
                let stale = state
                    .dir
                    .read_reminders()
                    .ok()
                    .flatten()
                    .is_none_or(|i| i.generated_on != today);
                if stale {
                    state.refresh(store);
                }
            }

            if let Ok(Some(index)) = state.dir.read_reminders() {
                let mut sent = AgentState::load(&state_path);
                let now = jiff::ZonedDateTime::now();
                if agent::due(
                    today,
                    now.time(),
                    agent::digest_time(&index.digest_time),
                    sent.last_sent,
                ) {
                    for notice in agent::compose(&index, today) {
                        let _ = app
                            .notification()
                            .builder()
                            .title(&notice.title)
                            .body(&notice.body)
                            .show();
                    }
                    sent.last_sent = Some(today);
                    sent.save(&state_path);
                }
            }
            thread::sleep(Duration::from_secs(30));
        }
    });
}

#[cfg(desktop)]
fn apply_autostart(app: &AppHandle, config: &AppConfig) {
    use tauri_plugin_autostart::ManagerExt;
    // Debug builds would register the throwaway dev binary, so only release builds do this.
    if cfg!(debug_assertions) {
        return;
    }
    let launcher = app.autolaunch();
    let enabled = launcher.is_enabled().unwrap_or(false);
    let result = match (config.start_at_login, enabled) {
        (true, false) => launcher.enable(),
        (false, true) => launcher.disable(),
        _ => Ok(()),
    };
    if let Err(e) = result {
        eprintln!("could not change start-at-login: {e}");
    }
}

#[cfg(not(desktop))]
fn apply_autostart(_app: &AppHandle, _config: &AppConfig) {}

#[cfg(desktop)]
fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

#[cfg(desktop)]
fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    use messages::t;
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

    let open = MenuItem::with_id(app, "open", t("tray.open", &[]), true, None::<&str>)?;
    let lock = MenuItem::with_id(app, "lock", t("tray.lock", &[]), true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", t("tray.quit", &[]), true, None::<&str>)?;
    let menu = Menu::with_items(
        app,
        &[&open, &lock, &PredefinedMenuItem::separator(app)?, &quit],
    )?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Human Wiki")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => show_main(app),
            "lock" => {
                if app.state::<AppState>().lock() {
                    let _ = app.emit("vault-locked", ());
                }
            }
            "quit" => {
                app.state::<AppState>().lock();
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default().plugin(tauri_plugin_notification::init());

    #[cfg(desktop)]
    {
        builder = builder
            .plugin(tauri_plugin_autostart::init(
                tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                Some(vec!["--background"]),
            ))
            .on_window_event(|window, event| {
                // Closing the window keeps the reminder agent running in the tray.
                if let tauri::WindowEvent::CloseRequested { api, .. } = event
                    && window
                        .app_handle()
                        .state::<AppState>()
                        .config
                        .lock()
                        .unwrap()
                        .keep_in_tray
                {
                    api.prevent_close();
                    let _ = window.hide();
                }
            });
    }

    builder
        .register_uri_scheme_protocol("hwmedia", |ctx, request| {
            serve_media(ctx.app_handle(), &request)
        })
        .setup(|app| {
            // HUMAN_WIKI_DATA_DIR lets two copies run side by side (sync testing).
            let data_dir = match std::env::var_os("HUMAN_WIKI_DATA_DIR") {
                Some(d) => PathBuf::from(d),
                None => app.path().app_local_data_dir()?,
            };
            let config = AppConfig::load(&data_dir);
            app.manage(AppState {
                dir: VaultDir::new(data_dir.join("vault")),
                data_dir,
                store: Mutex::new(None),
                last_activity: Mutex::new(Instant::now()),
                idle_minutes: AtomicU64::new(10),
                config: Mutex::new(config.clone()),
                sync: sync::Hub::default(),
            });
            app.state::<AppState>().sync.init(app.handle().clone());

            if app.notification().permission_state()? != tauri::plugin::PermissionState::Granted {
                let _ = app.notification().request_permission();
            }

            #[cfg(desktop)]
            {
                build_tray(app)?;
                apply_autostart(app.handle(), &config);
                // Started at login: stay in the tray until opened.
                if std::env::args().any(|a| a == "--background")
                    && let Some(w) = app.get_webview_window("main")
                {
                    let _ = w.hide();
                }
            }

            spawn_agent(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            vault_status,
            vault_create,
            vault_create_joining,
            vault_start_own,
            vault_unlock,
            vault_recover,
            vault_change_passphrase,
            vault_new_recovery_code,
            vault_lock,
            vault_touch,
            me,
            people_list,
            person_page,
            person_create,
            person_update,
            person_delete,
            groups_list,
            group_page,
            group_create,
            group_update,
            group_delete,
            membership_set,
            membership_remove,
            relation_add,
            relation_delete,
            occasion_add,
            occasion_update,
            occasion_delete,
            gift_add,
            gift_update,
            gift_delete,
            fields_set,
            settings_get,
            setting_set,
            app_config_get,
            app_config_set,
            platform,
            media_add,
            media_list,
            media_caption,
            media_delete,
            avatar_set,
            upcoming,
            graph,
            sync_status,
            sync_device_name,
            sync_pair_open,
            sync_pair_close,
            sync_pair_join,
            sync_now,
            sync_forget,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Human Wiki")
        .run(|_app, _event| {
            // Clicking the dock icon after closing the window brings it back.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main(_app);
            }
        });
}
