//! Wi-Fi sync between paired devices: a listener, local-network discovery (mDNS),
//! pairing codes, and background syncing while the vault is unlocked.
//!
//! The data only moves between two unlocked apps. Nothing is sent anywhere else, and
//! a locked app neither listens nor announces itself.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use hw_core::net::{self, Incoming};
use hw_core::{Error, Store, SyncReport};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::AppState;

const SERVICE: &str = "_humanwiki._tcp.local.";
const PAIRING_TTL: Duration = Duration::from_secs(5 * 60);
const MAX_CODE_FAILURES: u8 = 3;
const IO_TIMEOUT: Duration = Duration::from_secs(30);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the background loop looks for something to do.
const TICK: Duration = Duration::from_secs(15);
/// With local changes waiting, a reachable peer is synced this often at most...
const PUSH_EVERY: Duration = Duration::from_secs(20);
/// ...and otherwise this often, to pick up its changes.
const PULL_EVERY: Duration = Duration::from_secs(3 * 60);
/// A discovery announcement older than this no longer counts as "nearby".
const FOUND_TTL: Duration = Duration::from_secs(10 * 60);

/// Lets sessions use the app's store, which may be locked at any moment.
pub struct AppHost<'a>(pub &'a AppState);

impl hw_core::Host for AppHost<'_> {
    fn store<T, F: FnOnce(&Store) -> hw_core::Result<T>>(&self, f: F) -> hw_core::Result<T> {
        let guard = self.0.store.lock().unwrap();
        f(guard.as_ref().ok_or(Error::Locked)?)
    }
}

struct Pairing {
    code: String,
    until: Instant,
    failures: u8,
}

#[derive(Clone)]
struct Found {
    addrs: Vec<SocketAddr>,
    pairing: bool,
    at: Instant,
}

#[derive(Clone, Serialize)]
pub struct Outcome {
    /// Milliseconds since the epoch.
    pub at: i64,
    pub ok: bool,
    pub error: Option<String>,
    pub error_code: Option<String>,
    pub report: Option<SyncReport>,
}

#[derive(Default)]
pub struct Hub {
    app: OnceLock<AppHandle>,
    /// Bumped on every start and stop; threads of an older generation wind down.
    generation: AtomicU64,
    port: Mutex<Option<u16>>,
    pairing: Mutex<Option<Pairing>>,
    found: Mutex<HashMap<String, Found>>,
    busy: Mutex<HashSet<String>>,
    /// One session at a time, so two devices dialling each other don't collide.
    session: Mutex<()>,
    attempts: Mutex<HashMap<String, Instant>>,
    outcomes: Mutex<HashMap<String, Outcome>>,
    mdns: Mutex<Option<mdns_sd::ServiceDaemon>>,
}

#[derive(Serialize)]
pub struct PeerView {
    pub device_id: String,
    pub name: String,
    pub last_sync: Option<i64>,
    pub nearby: bool,
    pub syncing: bool,
    pub pending: i64,
    pub last: Option<Outcome>,
}

#[derive(Serialize)]
pub struct NearbyView {
    pub device_id: String,
    pub address: String,
}

#[derive(Serialize)]
pub struct SyncStatus {
    pub device_id: String,
    pub device_name: String,
    pub listening: bool,
    pub port: Option<u16>,
    /// This device's local addresses, for typing into the other device when discovery
    /// doesn't work (some hotspots and guest networks block it).
    pub addresses: Vec<String>,
    pub peers: Vec<PeerView>,
    pub pairing_code: Option<String>,
    pub pairing_seconds_left: Option<u64>,
    /// Devices offering a pairing code right now.
    pub joinable: Vec<NearbyView>,
}

fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

fn local_addresses() -> Vec<IpAddr> {
    let mut v: Vec<IpAddr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .map(|i| i.ip())
        .filter(|ip| match ip {
            IpAddr::V4(a) => !a.is_link_local(),
            IpAddr::V6(_) => false,
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// "192.168.1.20", "192.168.1.20:47381" or "[fe80::1]:47381".
fn parse_address(s: &str) -> Result<Vec<SocketAddr>, Error> {
    let s = s.trim();
    let with_port = if s.parse::<IpAddr>().is_ok() || !s.contains(':') {
        format!("{s}:{}", net::DEFAULT_PORT)
    } else {
        s.to_string()
    };
    let addrs: Vec<SocketAddr> = with_port
        .to_socket_addrs()
        .map_err(|_| Error::Invalid(format!("not an address: {s}")))?
        .collect();
    if addrs.is_empty() {
        return Err(Error::Invalid(format!("not an address: {s}")));
    }
    Ok(addrs)
}

fn connect(addrs: &[SocketAddr]) -> Result<(TcpStream, SocketAddr), Error> {
    let mut last = None;
    for a in addrs {
        match TcpStream::connect_timeout(a, CONNECT_TIMEOUT) {
            Ok(s) => {
                s.set_read_timeout(Some(IO_TIMEOUT))?;
                s.set_write_timeout(Some(IO_TIMEOUT))?;
                let _ = s.set_nodelay(true);
                return Ok((s, *a));
            }
            Err(e) => last = Some(e),
        }
    }
    Err(match last {
        Some(e) if e.kind() == ErrorKind::ConnectionRefused => {
            Error::Sync("the other device isn't accepting connections; is its app unlocked?".into())
        }
        _ => Error::Sync("couldn't reach the other device".into()),
    })
}

impl Hub {
    pub fn init(&self, app: AppHandle) {
        let _ = self.app.set(app.clone());
        thread::spawn(move || {
            loop {
                thread::sleep(TICK);
                app.state::<AppState>().sync.tick();
            }
        });
    }

    fn app(&self) -> Option<&AppHandle> {
        self.app.get()
    }

    fn state(&self) -> Option<tauri::State<'_, AppState>> {
        self.app().map(|a| a.state::<AppState>())
    }

    fn emit_status(&self) {
        if let Some(app) = self.app() {
            let _ = app.emit("sync-status", ());
        }
    }

    // ---------- Listening and discovery ----------

    /// Called when the vault opens.
    pub fn start(&self) {
        let Some(app) = self.app().cloned() else {
            return;
        };
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let listener = TcpListener::bind(("0.0.0.0", net::DEFAULT_PORT))
            .or_else(|_| TcpListener::bind(("0.0.0.0", 0)));
        let listener = match listener {
            Ok(l) => l,
            Err(e) => {
                eprintln!("sync: can't listen: {e}");
                return;
            }
        };
        let port = listener.local_addr().map(|a| a.port()).ok();
        *self.port.lock().unwrap() = port;
        if listener.set_nonblocking(true).is_err() {
            return;
        }
        let app2 = app.clone();
        thread::spawn(move || accept_loop(app2, listener, generation));
        if let Some(port) = port {
            self.start_mdns(&app, port, generation);
        }
        self.emit_status();
    }

    /// Called when the vault locks: stop listening, stop announcing, forget codes.
    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.port.lock().unwrap() = None;
        *self.pairing.lock().unwrap() = None;
        self.found.lock().unwrap().clear();
        if let Some(d) = self.mdns.lock().unwrap().take() {
            let _ = d.shutdown();
        }
        self.emit_status();
    }

    fn device_id(&self) -> Option<String> {
        let state = self.state()?;
        let guard = state.store.lock().unwrap();
        guard.as_ref()?.device_info().ok().map(|d| d.device_id)
    }

    fn start_mdns(&self, app: &AppHandle, port: u16, generation: u64) {
        let Some(me) = self.device_id() else { return };
        let daemon = match mdns_sd::ServiceDaemon::new() {
            Ok(d) => d,
            Err(e) => {
                eprintln!("sync: discovery unavailable: {e}");
                return;
            }
        };
        let browse = daemon.browse(SERVICE);
        *self.mdns.lock().unwrap() = Some(daemon);
        self.announce(port);
        let Ok(events) = browse else { return };
        let app = app.clone();
        thread::spawn(move || {
            let hub = &app.state::<AppState>().sync;
            while let Ok(event) = events.recv() {
                if hub.generation.load(Ordering::SeqCst) != generation {
                    break;
                }
                match event {
                    mdns_sd::ServiceEvent::ServiceResolved(info) => {
                        let Some(id) = info.get_property_val_str("id").map(str::to_string) else {
                            continue;
                        };
                        if id == me {
                            continue;
                        }
                        let addrs: Vec<SocketAddr> = info
                            .addresses
                            .iter()
                            .map(|a| SocketAddr::new(a.to_ip_addr(), info.port))
                            .collect();
                        let pairing = info.get_property_val_str("p") == Some("1");
                        hub.found.lock().unwrap().insert(
                            id,
                            Found {
                                addrs,
                                pairing,
                                at: Instant::now(),
                            },
                        );
                        hub.emit_status();
                    }
                    mdns_sd::ServiceEvent::ServiceRemoved(_, fullname) => {
                        let gone = instance_id(&fullname);
                        hub.found
                            .lock()
                            .unwrap()
                            .retain(|id, _| !id.starts_with(&gone) || gone.is_empty());
                        hub.emit_status();
                    }
                    _ => {}
                }
            }
        });
    }

    /// (Re-)announces this device. The announcement carries only a random device id
    /// and whether a pairing code is open; no names.
    fn announce(&self, port: u16) {
        let Some(me) = self.device_id() else { return };
        let guard = self.mdns.lock().unwrap();
        let Some(daemon) = guard.as_ref() else { return };
        let instance = format!("hw-{}", &me[..12]);
        let mut props = HashMap::new();
        props.insert("id".to_string(), me.clone());
        props.insert("v".to_string(), net::PROTOCOL.to_string());
        if self.pairing_code().is_some() {
            props.insert("p".to_string(), "1".to_string());
        }
        let info = mdns_sd::ServiceInfo::new(
            SERVICE,
            &instance,
            &format!("{instance}.local."),
            "",
            port,
            props,
        )
        .map(|i| i.enable_addr_auto());
        match info {
            Ok(i) => {
                if let Err(e) = daemon.register(i) {
                    eprintln!("sync: can't announce: {e}");
                }
            }
            Err(e) => eprintln!("sync: bad announcement: {e}"),
        }
    }

    // ---------- Pairing ----------

    fn pairing_code(&self) -> Option<String> {
        let mut p = self.pairing.lock().unwrap();
        if p.as_ref().is_some_and(|p| p.until <= Instant::now()) {
            *p = None;
        }
        p.as_ref().map(|p| p.code.clone())
    }

    pub fn pair_open(&self) -> Result<String, Error> {
        if self.port.lock().unwrap().is_none() {
            return Err(Error::Sync(
                "this device can't accept connections right now".into(),
            ));
        }
        let code = net::new_pairing_code()?;
        *self.pairing.lock().unwrap() = Some(Pairing {
            code: code.clone(),
            until: Instant::now() + PAIRING_TTL,
            failures: 0,
        });
        if let Some(port) = *self.port.lock().unwrap() {
            self.announce(port);
        }
        self.emit_status();
        Ok(code)
    }

    pub fn pair_close(&self) {
        *self.pairing.lock().unwrap() = None;
        if let Some(port) = *self.port.lock().unwrap() {
            self.announce(port);
        }
        self.emit_status();
    }

    /// The joining side: reach the device showing the code (found nearby or typed
    /// in), pair, and receive the wiki.
    pub fn pair_join(
        &self,
        state: &AppState,
        target: &str,
        code: &str,
    ) -> Result<SyncReport, Error> {
        let addrs = match self.found.lock().unwrap().get(target) {
            Some(f) => f.addrs.clone(),
            None => parse_address(target)?,
        };
        let _one = self.session.lock().unwrap();
        let (mut stream, addr) = connect(&addrs)?;
        let (paired, report) = net::pair_join(&mut stream, &AppHost(state), code)?;
        self.finish(state, &paired.device_id, Some(addr), Ok(&report));
        Ok(report)
    }

    // ---------- Sessions ----------

    /// Syncs with one paired device now.
    pub fn sync_with(&self, state: &AppState, device_id: &str) -> Result<SyncReport, Error> {
        let peer = state.with_store(|s| s.peer(device_id))?;
        let mut addrs = self
            .found
            .lock()
            .unwrap()
            .get(device_id)
            .map(|f| f.addrs.clone())
            .unwrap_or_default();
        if let Some(a) = peer.last_address.as_deref().and_then(|a| a.parse().ok())
            && !addrs.contains(&a)
        {
            addrs.push(a);
        }
        if addrs.is_empty() {
            return Err(Error::Sync(
                "the other device isn't on this network (or its app is locked)".into(),
            ));
        }
        if !self.busy.lock().unwrap().insert(device_id.to_string()) {
            return Err(Error::Busy);
        }
        self.attempts
            .lock()
            .unwrap()
            .insert(device_id.to_string(), Instant::now());
        self.emit_status();
        let result = (|| {
            let _one = self.session.lock().unwrap();
            let (mut stream, addr) = connect(&addrs)?;
            net::connect_sync(&mut stream, &AppHost(state), device_id).map(|r| (r, addr))
        })();
        self.busy.lock().unwrap().remove(device_id);
        let addr = result.as_ref().ok().map(|(_, a)| *a);
        self.finish(state, device_id, addr, result.as_ref().map(|(r, _)| r));
        result.map(|(r, _)| r)
    }

    /// Records how a session went, and refreshes everything that depends on the data.
    fn finish(
        &self,
        state: &AppState,
        device_id: &str,
        addr: Option<SocketAddr>,
        result: Result<&SyncReport, &Error>,
    ) {
        let outcome = match result {
            Ok(r) => Outcome {
                at: now_ms(),
                ok: true,
                error: None,
                error_code: None,
                report: Some((*r).clone()),
            },
            Err(e) => Outcome {
                at: now_ms(),
                ok: false,
                error: Some(e.to_string()),
                error_code: Some(e.code().to_string()),
                report: None,
            },
        };
        self.outcomes
            .lock()
            .unwrap()
            .insert(device_id.to_string(), outcome);
        if let Ok(r) = result {
            let guard = state.store.lock().unwrap();
            if let Some(store) = guard.as_ref() {
                if let Some(a) = addr {
                    let _ = store.set_peer_seen(device_id, Some(&a.to_string()));
                }
                if r.received > 0 {
                    state.refresh(store);
                }
            }
            drop(guard);
            if (r.received > 0 || r.photos_received > 0)
                && let Some(app) = self.app()
            {
                let _ = app.emit("sync-changed", ());
            }
        }
        self.emit_status();
    }

    /// Background: sync with nearby paired devices now and then.
    fn tick(&self) {
        let Some(state) = self.state() else { return };
        if self.port.lock().unwrap().is_none() {
            return;
        }
        let (me, peers) = {
            let guard = state.store.lock().unwrap();
            let Some(store) = guard.as_ref() else { return };
            let Ok(info) = store.device_info() else {
                return;
            };
            let peers: Vec<(String, bool, i64)> = store
                .peers()
                .unwrap_or_default()
                .into_iter()
                .map(|p| {
                    let pending = store.pending_for(&p.device_id).unwrap_or(0);
                    (p.device_id, p.last_address.is_some(), pending)
                })
                .collect();
            (info.device_id, peers)
        };
        let found = self.found.lock().unwrap().clone();
        for (id, known_address, pending) in peers {
            let nearby = found.get(&id).is_some_and(|f| f.at.elapsed() <= FOUND_TTL);
            // Without discovery (some hotspots block it), fall back to the address
            // the last sync used.
            if !nearby && !known_address {
                continue;
            }
            let since = self
                .attempts
                .lock()
                .unwrap()
                .get(&id)
                .map(|t| t.elapsed())
                .unwrap_or(Duration::MAX);
            let failed = self
                .outcomes
                .lock()
                .unwrap()
                .get(&id)
                .is_some_and(|o| !o.ok);
            // The device with the smaller id does the periodic pulls, so the two don't
            // dial each other at the same moment; either side pushes its own changes.
            // A device only reachable by address can't count on being dialled, so it
            // pulls too. After a failure, back off.
            let pull = me < id || !nearby;
            let due = if failed {
                since >= PULL_EVERY
            } else {
                (pending > 0 && since >= PUSH_EVERY) || (pull && since >= PULL_EVERY)
            };
            if due {
                let _ = self.sync_with(&state, &id);
            }
        }
    }

    pub fn status(&self, state: &AppState) -> Result<SyncStatus, Error> {
        let (info, peers) = state.with_store(|s| {
            let peers = s
                .peers()?
                .into_iter()
                .map(|p| {
                    let pending = s.pending_for(&p.device_id).unwrap_or(0);
                    (p, pending)
                })
                .collect::<Vec<_>>();
            Ok((s.device_info()?, peers))
        })?;
        let found = self.found.lock().unwrap().clone();
        let busy = self.busy.lock().unwrap().clone();
        let outcomes = self.outcomes.lock().unwrap().clone();
        let port = *self.port.lock().unwrap();
        let (pairing_code, pairing_seconds_left) = match self.pairing_code() {
            Some(c) => {
                let left = self
                    .pairing
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|p| p.until.saturating_duration_since(Instant::now()).as_secs());
                (Some(c), left)
            }
            None => (None, None),
        };
        let paired: HashSet<&str> = peers.iter().map(|(p, _)| p.device_id.as_str()).collect();
        Ok(SyncStatus {
            device_id: info.device_id,
            device_name: info.name,
            listening: port.is_some(),
            port,
            addresses: local_addresses()
                .into_iter()
                .map(|ip| match port {
                    Some(p) if p != net::DEFAULT_PORT => format!("{ip}:{p}"),
                    _ => ip.to_string(),
                })
                .collect(),
            joinable: found
                .iter()
                .filter(|(id, f)| f.pairing && !paired.contains(id.as_str()))
                .map(|(id, f)| NearbyView {
                    device_id: id.clone(),
                    address: f.addrs.first().map(|a| a.to_string()).unwrap_or_default(),
                })
                .collect(),
            peers: peers
                .into_iter()
                .map(|(p, pending)| PeerView {
                    nearby: found
                        .get(&p.device_id)
                        .is_some_and(|f| f.at.elapsed() < FOUND_TTL),
                    syncing: busy.contains(&p.device_id),
                    last: outcomes.get(&p.device_id).cloned(),
                    device_id: p.device_id,
                    name: p.name,
                    last_sync: p.last_sync,
                    pending,
                })
                .collect(),
            pairing_code,
            pairing_seconds_left,
        })
    }
}

/// Last dot-separated label before the service type: "hw-3f0c1d2a8b7e._humanwiki..."
fn instance_id(fullname: &str) -> String {
    fullname
        .split('.')
        .next()
        .and_then(|s| s.strip_prefix("hw-"))
        .unwrap_or("")
        .to_string()
}

fn accept_loop(app: AppHandle, listener: TcpListener, generation: u64) {
    loop {
        let hub = &app.state::<AppState>().sync;
        if hub.generation.load(Ordering::SeqCst) != generation {
            return;
        }
        match listener.accept() {
            Ok((stream, peer_addr)) => {
                let app = app.clone();
                thread::spawn(move || handle(app, stream, peer_addr));
            }
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(150));
            }
            Err(e) => {
                eprintln!("sync: accept failed: {e}");
                thread::sleep(Duration::from_secs(1));
            }
        }
    }
}

fn handle(app: AppHandle, mut stream: TcpStream, peer_addr: SocketAddr) {
    let state = app.state::<AppState>();
    let hub = &state.sync;
    if stream.set_nonblocking(false).is_err()
        || stream.set_read_timeout(Some(IO_TIMEOUT)).is_err()
        || stream.set_write_timeout(Some(IO_TIMEOUT)).is_err()
    {
        return;
    }
    let Ok(request) = net::read_request(&mut stream) else {
        return;
    };
    // One session at a time; a device that's mid-sync turns others away for now.
    let Ok(_one) = hub.session.try_lock() else {
        return;
    };
    let host = AppHost(&state);
    match request {
        Incoming::Pair => {
            let Some(code) = hub.pairing_code() else {
                return;
            };
            match net::pair_host(&mut stream, &host, &code) {
                Ok(paired) => {
                    hub.pair_close();
                    if let Some(app) = hub.app() {
                        let _ = app.emit("sync-paired", &paired);
                    }
                    hub.busy.lock().unwrap().insert(paired.device_id.clone());
                    let r = net::respond_sync(&mut stream, &host);
                    hub.busy.lock().unwrap().remove(&paired.device_id);
                    hub.finish(&state, &paired.device_id, None, r.as_ref());
                }
                Err(Error::WrongCode) => {
                    let mut p = hub.pairing.lock().unwrap();
                    if let Some(slot) = p.as_mut() {
                        slot.failures += 1;
                        if slot.failures >= MAX_CODE_FAILURES {
                            // Too many wrong guesses: this code is burnt.
                            *p = None;
                        }
                    }
                    drop(p);
                    if let Some(app) = hub.app() {
                        let _ = app.emit("sync-pair-failed", "wrong_code");
                    }
                    hub.emit_status();
                }
                Err(e) => {
                    eprintln!("sync: pairing with {peer_addr} failed: {e}");
                    if let Some(app) = hub.app() {
                        let _ = app.emit("sync-pair-failed", e.code());
                    }
                }
            }
        }
        Incoming::Sync => {
            let r = net::respond_sync(&mut stream, &host);
            match r {
                Ok(report) => hub.finish(&state, &report.peer, None, Ok(&report)),
                Err(e) => eprintln!("sync: session from {peer_addr} failed: {e}"),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_parse_with_and_without_ports() {
        assert_eq!(
            parse_address("192.168.1.20").unwrap()[0],
            "192.168.1.20:47381".parse().unwrap()
        );
        assert_eq!(
            parse_address(" 10.0.0.2:5000 ").unwrap()[0],
            "10.0.0.2:5000".parse().unwrap()
        );
        assert!(parse_address("not an address at all:").is_err());
        assert_eq!(
            instance_id("hw-3f0c1d2a8b7e._humanwiki._tcp.local."),
            "3f0c1d2a8b7e"
        );
    }
}
