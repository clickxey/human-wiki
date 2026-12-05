//! Sync bookkeeping: who changed what, when, and what each paired device has seen.
//!
//! Every column of every synced row has a clock entry in `sync_clock`:
//!
//! * `hlc` — a hybrid logical clock (wall time + counter + device id) of the last
//!   write. When two devices changed the same column, the later `hlc` wins. Different
//!   columns of one row merge, so editing a birthday on the phone and the page text on
//!   the laptop keeps both.
//! * `seq` — a local, increasing number. A paired device has "everything up to seq N",
//!   so the next sync only sends what changed after that.
//!
//! The entries are written by SQLite triggers, so the rest of the store doesn't need to
//! know about sync at all. While remote changes are being applied the triggers stay
//! quiet and the remote clocks are stored instead.
//!
//! Deletes are tombstones (`deleted = 1`), which sync like any other column.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use rusqlite::functions::FunctionFlags;
use rusqlite::types::Value;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{Error, Result};
use crate::store::{Store, now_ms};

/// Tables whose rows travel between devices. Everything else (meta, peers, clocks)
/// stays on the device.
pub const SYNCED_TABLES: &[&str] = &[
    "person",
    "grp",
    "membership",
    "relation",
    "occasion",
    "gift",
    "infobox_field",
    "setting_override",
    "media",
];

const HLC_LEN: usize = 12 + 4 + 32;
/// Upper bounds for one page of changes (cells, approximate bytes).
const PAGE_CELLS: usize = 4000;
const PAGE_BYTES: usize = 2 * 1024 * 1024;

/// Namespace for ids derived from content (memberships, infobox rows, settings), so two
/// devices that make "the same" record independently end up with one row, not two.
const ID_NAMESPACE: Uuid = Uuid::from_u128(0x3f0c_1d2a_8b7e_4c55_9a61_e2d4_b7f0_a913);

pub fn derived_id(parts: &[&str]) -> Uuid {
    Uuid::new_v5(&ID_NAMESPACE, parts.join("\u{1f}").as_bytes())
}

/// Shared between the store and the SQL functions the triggers call.
#[derive(Debug, Default)]
pub(crate) struct ClockState {
    device: String,
    ms: u64,
    counter: u16,
    seq: i64,
    applying: bool,
}

impl ClockState {
    fn tick(&mut self) -> String {
        let wall = now_ms().max(0) as u64;
        if wall > self.ms {
            self.ms = wall;
            self.counter = 0;
        } else if self.counter == u16::MAX {
            self.ms += 1;
            self.counter = 0;
        } else {
            self.counter += 1;
        }
        format!("{:012x}{:04x}{}", self.ms, self.counter, self.device)
    }

    fn next_seq(&mut self) -> i64 {
        self.seq += 1;
        self.seq
    }

    /// Moves the clock past a remote timestamp, so local edits made afterwards always
    /// count as newer than what was just received.
    fn observe(&mut self, hlc: &str) {
        if let Some((ms, counter)) = parse_hlc(hlc)
            && (ms, counter) > (self.ms, self.counter)
        {
            self.ms = ms;
            self.counter = counter;
        }
    }
}

fn parse_hlc(hlc: &str) -> Option<(u64, u16)> {
    if hlc.len() != HLC_LEN || !hlc.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    Some((
        u64::from_str_radix(&hlc[..12], 16).ok()?,
        u16::from_str_radix(&hlc[12..16], 16).ok()?,
    ))
}

fn hlc_device(hlc: &str) -> &str {
    hlc.get(16..).unwrap_or("")
}

pub(crate) type Clock = Arc<Mutex<ClockState>>;

fn lock(clock: &Clock) -> std::sync::MutexGuard<'_, ClockState> {
    clock.lock().unwrap_or_else(|e| e.into_inner())
}

/// Registers `hw_local()`, `hw_tick()` and `hw_seq()` for the triggers.
pub(crate) fn register_functions(conn: &Connection, clock: &Clock) -> Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8;
    let c = clock.clone();
    conn.create_scalar_function("hw_local", 0, flags, move |_| {
        Ok(i64::from(!lock(&c).applying))
    })?;
    let c = clock.clone();
    conn.create_scalar_function("hw_tick", 0, flags, move |_| Ok(lock(&c).tick()))?;
    let c = clock.clone();
    conn.create_scalar_function("hw_seq", 0, flags, move |_| Ok(lock(&c).next_seq()))?;
    Ok(())
}

pub(crate) fn table_columns(conn: &Connection, table: &str) -> Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
    let cols = stmt.query_map([], |r| r.get::<_, String>(1))?;
    Ok(cols
        .collect::<rusqlite::Result<Vec<_>>>()?
        .into_iter()
        .filter(|c| c != "id")
        .collect())
}

fn quote(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

fn meta_get(conn: &Connection, key: &str) -> Result<Option<String>> {
    Ok(conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [key], |r| r.get(0))
        .optional()?)
}

fn meta_set(conn: &Connection, key: &str, value: &str) -> Result<()> {
    conn.execute(
        "INSERT INTO meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![key, value],
    )?;
    Ok(())
}

/// Runs after migrations on every open: device identity, clock state, triggers and
/// clock entries for rows that don't have them yet.
pub(crate) fn setup(conn: &Connection, clock: &Clock, upgraded_from: i64) -> Result<()> {
    let device = match meta_get(conn, "device_id")? {
        Some(d) => d,
        None => {
            let d = Uuid::new_v4().simple().to_string();
            meta_set(conn, "device_id", &d)?;
            d
        }
    };
    if meta_get(conn, "noise_key")?.is_none() {
        let kp = snow::Builder::new(noise_params())
            .generate_keypair()
            .map_err(|_| Error::Crypto)?;
        meta_set(conn, "noise_key", &hex(&kp.private))?;
        meta_set(conn, "noise_public", &hex(&kp.public))?;
    }
    // Vaults made before sync existed are their own wiki.
    if (1..3).contains(&upgraded_from) {
        meta_set(conn, "wiki_id", &Uuid::new_v4().to_string())?;
        derive_existing_ids(conn)?;
    }
    {
        let (seq, hlc): (i64, Option<String>) = conn.query_row(
            "SELECT coalesce(max(seq), 0), max(hlc) FROM sync_clock",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let mut st = lock(clock);
        st.device = device;
        st.seq = seq;
        if let Some(h) = hlc {
            st.observe(&h);
        }
    }

    // Triggers follow the current columns; when they change, give the new columns
    // (and any rows from before sync) their first clock entries.
    let mut signature = String::new();
    let mut columns = Vec::new();
    for t in SYNCED_TABLES {
        let cols = table_columns(conn, t)?;
        signature.push_str(&format!("{t}:{};", cols.join(",")));
        columns.push((*t, cols));
    }
    if meta_get(conn, "sync_signature")?.as_deref() == Some(signature.as_str()) {
        return Ok(());
    }
    let tx = conn.unchecked_transaction()?;
    for (t, cols) in &columns {
        let mut ins = String::new();
        let mut upd = String::new();
        for c in cols {
            let qc = quote(c);
            let upsert = "ON CONFLICT(tbl, row_id, col) DO UPDATE SET hlc = excluded.hlc, seq = excluded.seq;";
            ins.push_str(&format!(
                "INSERT INTO sync_clock (tbl, row_id, col, hlc, seq) SELECT '{t}', NEW.id, '{c}', hw_tick(), hw_seq() WHERE 1 {upsert}\n"
            ));
            upd.push_str(&format!(
                "INSERT INTO sync_clock (tbl, row_id, col, hlc, seq) SELECT '{t}', NEW.id, '{c}', hw_tick(), hw_seq() WHERE OLD.{qc} IS NOT NEW.{qc} {upsert}\n"
            ));
            tx.execute(
                &format!(
                    "INSERT INTO sync_clock (tbl, row_id, col, hlc, seq) \
                     SELECT '{t}', r.id, '{c}', hw_tick(), hw_seq() FROM {t} r \
                     WHERE NOT EXISTS (SELECT 1 FROM sync_clock k WHERE k.tbl = '{t}' AND k.row_id = r.id AND k.col = '{c}')"
                ),
                [],
            )?;
        }
        tx.execute_batch(&format!(
            "DROP TRIGGER IF EXISTS hw_sync_{t}_i;
             DROP TRIGGER IF EXISTS hw_sync_{t}_u;
             CREATE TRIGGER hw_sync_{t}_i AFTER INSERT ON {t} WHEN hw_local() BEGIN
             {ins} END;
             CREATE TRIGGER hw_sync_{t}_u AFTER UPDATE ON {t} WHEN hw_local() BEGIN
             {upd} END;"
        ))?;
    }
    meta_set(&tx, "sync_signature", &signature)?;
    tx.commit()?;
    Ok(())
}

/// Before sync, memberships, infobox rows and settings had random ids. Give them the
/// derived ones, dropping old tombstones (no other device has seen them).
fn derive_existing_ids(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM membership WHERE deleted = 1; DELETE FROM infobox_field WHERE deleted = 1;",
    )?;
    let rewrite = |sql: &str, table: &str| -> Result<()> {
        let rows: Vec<(String, Vec<String>)> = {
            let mut stmt = conn.prepare(sql)?;
            let n = stmt.column_count();
            stmt.query_map([], |r| {
                let mut parts = Vec::new();
                for i in 1..n {
                    let v: Value = r.get(i)?;
                    parts.push(match v {
                        Value::Text(s) => s,
                        Value::Integer(i) => i.to_string(),
                        _ => String::new(),
                    });
                }
                Ok((r.get(0)?, parts))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        for (old, parts) in rows {
            let refs: Vec<&str> = parts.iter().map(String::as_str).collect();
            let new = derived_id(&refs).to_string();
            if new != old {
                // A duplicate (same person twice in one group) collapses into one.
                let taken: bool = conn.query_row(
                    &format!("SELECT count(*) > 0 FROM {table} WHERE id = ?1"),
                    [&new],
                    |r| r.get(0),
                )?;
                if taken {
                    conn.execute(&format!("DELETE FROM {table} WHERE id = ?1"), [&old])?;
                } else {
                    conn.execute(
                        &format!("UPDATE {table} SET id = ?2 WHERE id = ?1"),
                        [&old, &new],
                    )?;
                }
            }
        }
        Ok(())
    };
    rewrite(
        "SELECT id, 'membership', person_id, group_id FROM membership",
        "membership",
    )?;
    rewrite(
        "SELECT id, 'field', owner_kind, owner_id, position FROM infobox_field",
        "infobox_field",
    )?;
    rewrite(
        "SELECT id, 'setting', scope_kind, scope_id, key FROM setting_override",
        "setting_override",
    )?;
    Ok(())
}

pub fn membership_id(person: Uuid, group: Uuid) -> Uuid {
    derived_id(&["membership", &person.to_string(), &group.to_string()])
}

pub fn field_id(owner_kind: &str, owner_id: Uuid, position: usize) -> Uuid {
    derived_id(&[
        "field",
        owner_kind,
        &owner_id.to_string(),
        &position.to_string(),
    ])
}

pub fn setting_id(scope_kind: &str, scope_id: &str, key: &str) -> Uuid {
    derived_id(&["setting", scope_kind, scope_id, key])
}

pub(crate) fn noise_params() -> snow::params::NoiseParams {
    crate::net::NOISE_PARAMS
        .parse()
        .expect("valid noise parameters")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

// ---------- Wire types ----------

/// One column value and the clock of its last write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cell {
    pub v: serde_json::Value,
    pub h: String,
}

/// Changed columns of one row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RowChange {
    pub t: String,
    pub id: String,
    pub c: BTreeMap<String, Cell>,
}

#[derive(Debug, Clone, Default)]
pub struct ChangePage {
    pub rows: Vec<RowChange>,
    /// The last local `seq` this page looked at.
    pub upto: i64,
    pub more: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct ApplyStats {
    pub rows: usize,
    pub cells: usize,
    pub skipped: usize,
}

fn to_json(v: Value) -> serde_json::Value {
    match v {
        Value::Null => serde_json::Value::Null,
        Value::Integer(i) => i.into(),
        Value::Real(f) => serde_json::Number::from_f64(f)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        Value::Text(s) => s.into(),
        // No blob columns exist; keep the shape explicit if one ever appears.
        Value::Blob(b) => serde_json::json!({ "hex": hex(&b) }),
    }
}

fn from_json(v: &serde_json::Value) -> Result<Value> {
    Ok(match v {
        serde_json::Value::Null => Value::Null,
        serde_json::Value::Bool(b) => Value::Integer(i64::from(*b)),
        serde_json::Value::Number(n) => match n.as_i64() {
            Some(i) => Value::Integer(i),
            None => Value::Real(n.as_f64().unwrap_or(0.0)),
        },
        serde_json::Value::String(s) => Value::Text(s.clone()),
        serde_json::Value::Object(o) => match o.get("hex").and_then(|h| h.as_str()) {
            Some(h) => Value::Blob(unhex(h).ok_or_else(|| Error::Sync("bad blob".into()))?),
            None => return Err(Error::Sync("unexpected value".into())),
        },
        serde_json::Value::Array(_) => return Err(Error::Sync("unexpected value".into())),
    })
}

/// A photo's full image and thumbnail, decrypted.
pub type PhotoPair = (Zeroizing<Vec<u8>>, Zeroizing<Vec<u8>>);

// ---------- Devices ----------

/// A device this one has been paired with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Peer {
    pub device_id: String,
    pub name: String,
    pub public_key: String,
    /// Everything up to this local `seq` has reached the peer.
    pub sent_upto: i64,
    pub last_sync: Option<i64>,
    pub last_address: Option<String>,
    pub paired_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeviceInfo {
    pub device_id: String,
    pub name: String,
    pub public_key: String,
    pub wiki_id: Option<String>,
    pub join_pending: bool,
}

const PEER_COLS: &str =
    "device_id, name, public_key, sent_upto, last_sync, last_address, paired_at";

fn peer_from_row(r: &rusqlite::Row) -> rusqlite::Result<Peer> {
    Ok(Peer {
        device_id: r.get(0)?,
        name: r.get(1)?,
        public_key: r.get(2)?,
        sent_upto: r.get(3)?,
        last_sync: r.get(4)?,
        last_address: r.get(5)?,
        paired_at: r.get(6)?,
    })
}

/// Restores the triggers when dropped, even if applying fails half-way.
struct Applying<'a>(&'a Clock);

impl<'a> Applying<'a> {
    fn start(clock: &'a Clock) -> Self {
        lock(clock).applying = true;
        Applying(clock)
    }
}

impl Drop for Applying<'_> {
    fn drop(&mut self) {
        lock(self.0).applying = false;
    }
}

impl Store {
    pub fn device_info(&self) -> Result<DeviceInfo> {
        Ok(DeviceInfo {
            device_id: self.device_id()?,
            name: meta_get(self.conn(), "device_name")?.unwrap_or_default(),
            public_key: hex(&self.noise_public_key()?),
            wiki_id: self.wiki_id()?,
            join_pending: self.join_pending()?,
        })
    }

    pub fn device_id(&self) -> Result<String> {
        meta_get(self.conn(), "device_id")?.ok_or_else(|| Error::Sync("no device id".into()))
    }

    pub fn set_device_name(&self, name: &str) -> Result<()> {
        let name: String = name.trim().chars().take(60).collect();
        meta_set(self.conn(), "device_name", &name)
    }

    pub fn wiki_id(&self) -> Result<Option<String>> {
        meta_get(self.conn(), "wiki_id")
    }

    /// Starts a wiki of its own (a new vault, or a joining one that gave up on joining).
    pub fn start_own_wiki(&self) -> Result<()> {
        if self.wiki_id()?.is_none() {
            meta_set(self.conn(), "wiki_id", &Uuid::new_v4().to_string())?;
        }
        self.conn()
            .execute("DELETE FROM meta WHERE key = 'join_pending'", [])?;
        Ok(())
    }

    /// Marks a new, empty vault as waiting to receive a wiki from another device.
    pub fn mark_join_pending(&self) -> Result<()> {
        meta_set(self.conn(), "join_pending", "1")
    }

    pub fn join_pending(&self) -> Result<bool> {
        Ok(meta_get(self.conn(), "join_pending")?.is_some())
    }

    /// Takes on another device's wiki. Only a joining (empty) vault may do this; its
    /// placeholder "you" is dropped so the incoming one takes its place.
    pub(crate) fn adopt_wiki(&self, wiki_id: &str) -> Result<()> {
        match self.wiki_id()? {
            Some(w) if w == wiki_id => return Ok(()),
            Some(_) => return Err(Error::DifferentWiki),
            None => {}
        }
        if !self.join_pending()? {
            return Err(Error::DifferentWiki);
        }
        let tx = self.conn().unchecked_transaction()?;
        let ids: Vec<String> = {
            let mut stmt = tx.prepare("SELECT id FROM person WHERE is_me = 1")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        for id in ids {
            tx.execute("DELETE FROM person WHERE id = ?1", [&id])?;
            tx.execute(
                "DELETE FROM sync_clock WHERE tbl = 'person' AND row_id = ?1",
                [&id],
            )?;
        }
        meta_set(&tx, "wiki_id", wiki_id)?;
        tx.execute("DELETE FROM meta WHERE key = 'join_pending'", [])?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn noise_private_key(&self) -> Result<Zeroizing<Vec<u8>>> {
        let h = Zeroizing::new(
            meta_get(self.conn(), "noise_key")?.ok_or_else(|| Error::Sync("no key".into()))?,
        );
        unhex(&h).map(Zeroizing::new).ok_or(Error::Crypto)
    }

    pub(crate) fn noise_public_key(&self) -> Result<Vec<u8>> {
        meta_get(self.conn(), "noise_public")?
            .and_then(|h| unhex(&h))
            .ok_or(Error::Crypto)
    }

    pub fn peers(&self) -> Result<Vec<Peer>> {
        let mut stmt = self.conn().prepare(&format!(
            "SELECT {PEER_COLS} FROM sync_peer ORDER BY paired_at"
        ))?;
        let rows = stmt.query_map([], peer_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn peer(&self, device_id: &str) -> Result<Peer> {
        self.conn()
            .query_row(
                &format!("SELECT {PEER_COLS} FROM sync_peer WHERE device_id = ?1"),
                [device_id],
                peer_from_row,
            )
            .optional()?
            .ok_or(Error::UnknownDevice)
    }

    pub(crate) fn peer_by_key(&self, public_key: &[u8]) -> Result<Peer> {
        self.conn()
            .query_row(
                &format!("SELECT {PEER_COLS} FROM sync_peer WHERE public_key = ?1"),
                [hex(public_key)],
                peer_from_row,
            )
            .optional()?
            .ok_or(Error::UnknownDevice)
    }

    /// Records a newly paired device. Pairing again starts its history from scratch.
    pub(crate) fn add_peer(&self, device_id: &str, name: &str, public_key: &[u8]) -> Result<()> {
        if device_id == self.device_id()? {
            return Err(Error::Sync("a device can't pair with itself".into()));
        }
        self.conn().execute(
            "DELETE FROM sync_peer WHERE device_id = ?1 OR public_key = ?2",
            params![device_id, hex(public_key)],
        )?;
        self.conn().execute(
            "INSERT INTO sync_peer (device_id, name, public_key, sent_upto, paired_at) VALUES (?1, ?2, ?3, 0, ?4)",
            params![device_id, clip(name), hex(public_key), now_ms()],
        )?;
        Ok(())
    }

    pub fn remove_peer(&self, device_id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM sync_peer WHERE device_id = ?1", [device_id])?;
        Ok(())
    }

    pub fn rename_peer(&self, device_id: &str, name: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE sync_peer SET name = ?2 WHERE device_id = ?1",
            params![device_id, clip(name)],
        )?;
        Ok(())
    }

    pub(crate) fn set_peer_sent(&self, device_id: &str, upto: i64) -> Result<()> {
        self.conn().execute(
            "UPDATE sync_peer SET sent_upto = max(sent_upto, ?2) WHERE device_id = ?1",
            params![device_id, upto],
        )?;
        Ok(())
    }

    pub fn set_peer_seen(&self, device_id: &str, address: Option<&str>) -> Result<()> {
        self.conn().execute(
            "UPDATE sync_peer SET last_sync = ?2, last_address = coalesce(?3, last_address) WHERE device_id = ?1",
            params![device_id, now_ms(), address],
        )?;
        Ok(())
    }

    /// How many changed fields haven't reached a peer yet (not counting the ones that
    /// came from that peer).
    pub fn pending_for(&self, device_id: &str) -> Result<i64> {
        let peer = self.peer(device_id)?;
        Ok(self.conn().query_row(
            "SELECT count(*) FROM sync_clock WHERE seq > ?1 AND substr(hlc, 17) != ?2",
            params![peer.sent_upto, device_id],
            |r| r.get(0),
        )?)
    }

    // ---------- Changes ----------

    /// Changes after `after` (a local seq), leaving out writes the peer made itself.
    pub fn changes_since(&self, after: i64, peer_device: &str) -> Result<ChangePage> {
        let clocks: Vec<(i64, String, String, String, String)> = {
            let mut stmt = self.conn().prepare(
                "SELECT seq, tbl, row_id, col, hlc FROM sync_clock WHERE seq > ?1 ORDER BY seq LIMIT ?2",
            )?;
            stmt.query_map(params![after, PAGE_CELLS as i64 + 1], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?
            .collect::<rusqlite::Result<_>>()?
        };
        let mut page = ChangePage {
            upto: after,
            ..Default::default()
        };
        let mut rows: BTreeMap<(String, String), BTreeMap<String, Cell>> = BTreeMap::new();
        let mut bytes = 0usize;
        for (i, (seq, tbl, row_id, _, _)) in clocks.iter().enumerate() {
            if i == PAGE_CELLS || bytes > PAGE_BYTES {
                page.more = true;
                break;
            }
            page.upto = *seq;
            let key = (tbl.clone(), row_id.clone());
            if rows.contains_key(&key) || !SYNCED_TABLES.contains(&tbl.as_str()) {
                continue;
            }
            // A row travels whole: every column changed since `after`, even ones whose
            // clocks fall in a later page. Otherwise a new row could arrive in halves
            // that can't be inserted.
            let Some(values) = self.read_row(tbl, row_id)? else {
                continue;
            };
            let changed: Vec<(String, String)> = {
                let mut stmt = self.conn().prepare_cached(
                    "SELECT col, hlc FROM sync_clock WHERE tbl = ?1 AND row_id = ?2 AND seq > ?3",
                )?;
                stmt.query_map(params![tbl, row_id, after], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?
            };
            let mut cells = BTreeMap::new();
            for (col, hlc) in changed {
                if hlc_device(&hlc) == peer_device {
                    continue;
                }
                let Some(v) = values.get(&col) else { continue };
                let v = to_json(v.clone());
                bytes += v.to_string().len() + 80;
                cells.insert(col, Cell { v, h: hlc });
            }
            rows.insert(key, cells);
        }
        rows.retain(|_, c| !c.is_empty());
        page.rows = rows
            .into_iter()
            .map(|((t, id), c)| RowChange { t, id, c })
            .collect();
        Ok(page)
    }

    fn read_row(&self, table: &str, id: &str) -> Result<Option<HashMap<String, Value>>> {
        let mut stmt = self
            .conn()
            .prepare(&format!("SELECT * FROM {table} WHERE id = ?1"))?;
        let names: Vec<String> = stmt.column_names().map(|s| s.to_string()).collect();
        Ok(stmt
            .query_row([id], |r| {
                let mut m = HashMap::new();
                for (i, n) in names.iter().enumerate() {
                    m.insert(n.clone(), r.get::<_, Value>(i)?);
                }
                Ok(m)
            })
            .optional()?)
    }

    /// Applies a peer's changes: per column, the later clock wins.
    pub fn apply_changes(&self, rows: &[RowChange]) -> Result<ApplyStats> {
        let mut stats = ApplyStats::default();
        let mut columns: HashMap<&str, Vec<String>> = HashMap::new();
        let mut removed_media = Vec::new();
        let tx = self.conn().unchecked_transaction()?;
        {
            let _quiet = Applying::start(self.clock());
            for row in rows {
                let Some(table) = SYNCED_TABLES.iter().find(|t| **t == row.t) else {
                    stats.skipped += 1;
                    continue;
                };
                if Uuid::parse_str(&row.id).is_err() {
                    stats.skipped += 1;
                    continue;
                }
                if !columns.contains_key(table) {
                    columns.insert(table, table_columns(&tx, table)?);
                }
                let known = &columns[table];
                let mut winners: Vec<(&str, Value, &str)> = Vec::new();
                for (col, cell) in &row.c {
                    // Columns this version doesn't have are ignored (a newer app on
                    // the other side); bad clocks are refused.
                    let Some(col) = known.iter().find(|k| *k == col) else {
                        continue;
                    };
                    if parse_hlc(&cell.h).is_none() {
                        return Err(Error::Sync("malformed clock".into()));
                    }
                    let local: Option<String> = tx
                        .query_row(
                            "SELECT hlc FROM sync_clock WHERE tbl = ?1 AND row_id = ?2 AND col = ?3",
                            params![table, row.id, col],
                            |r| r.get(0),
                        )
                        .optional()?;
                    lock(self.clock()).observe(&cell.h);
                    if local.as_deref().is_none_or(|l| cell.h.as_str() > l) {
                        winners.push((col.as_str(), from_json(&cell.v)?, cell.h.as_str()));
                    }
                }
                if winners.is_empty() {
                    continue;
                }
                let exists: bool = tx.query_row(
                    &format!("SELECT count(*) > 0 FROM {table} WHERE id = ?1"),
                    [&row.id],
                    |r| r.get(0),
                )?;
                let mut values: Vec<Value> = winners.iter().map(|w| w.1.clone()).collect();
                values.push(Value::Text(row.id.clone()));
                let ok = if exists {
                    let set = winners
                        .iter()
                        .enumerate()
                        .map(|(i, w)| format!("{} = ?{}", quote(w.0), i + 1))
                        .collect::<Vec<_>>()
                        .join(", ");
                    tx.execute(
                        &format!("UPDATE {table} SET {set} WHERE id = ?{}", winners.len() + 1),
                        rusqlite::params_from_iter(values.iter()),
                    )
                } else {
                    let cols = winners
                        .iter()
                        .map(|w| quote(w.0))
                        .chain(std::iter::once("id".to_string()))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let marks = (1..=values.len())
                        .map(|i| format!("?{i}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    tx.execute(
                        &format!("INSERT INTO {table} ({cols}) VALUES ({marks})"),
                        rusqlite::params_from_iter(values.iter()),
                    )
                };
                if ok.is_err() {
                    // A partial row for something this device never had (it can't be
                    // inserted). Skip it; a full resend from the peer fixes it.
                    stats.skipped += 1;
                    continue;
                }
                for (col, _, hlc) in &winners {
                    let seq = lock(self.clock()).next_seq();
                    tx.execute(
                        "INSERT INTO sync_clock (tbl, row_id, col, hlc, seq) VALUES (?1, ?2, ?3, ?4, ?5) \
                         ON CONFLICT(tbl, row_id, col) DO UPDATE SET hlc = excluded.hlc, seq = excluded.seq",
                        params![table, row.id, col, hlc, seq],
                    )?;
                }
                if *table == "media"
                    && winners
                        .iter()
                        .any(|w| w.0 == "deleted" && w.1 == Value::Integer(1))
                {
                    removed_media.push(row.id.clone());
                }
                stats.rows += 1;
                stats.cells += winners.len();
            }
        }
        tx.commit()?;
        for id in removed_media {
            if let Ok(id) = Uuid::parse_str(&id) {
                self.remove_media_files(id);
            }
        }
        Ok(stats)
    }

    // ---------- Photos ----------

    /// Photos whose record arrived but whose files haven't (yet).
    pub fn media_missing(&self) -> Result<Vec<Uuid>> {
        let ids: Vec<String> = {
            let mut stmt = self
                .conn()
                .prepare("SELECT id FROM media WHERE deleted = 0 ORDER BY created_at")?;
            stmt.query_map([], |r| r.get(0))?
                .collect::<rusqlite::Result<_>>()?
        };
        Ok(ids
            .iter()
            .filter_map(|s| Uuid::parse_str(s).ok())
            .filter(|id| !self.media_files_present(*id))
            .collect())
    }

    /// Both versions of a photo, decrypted, for sending to a paired device.
    pub fn media_for_transfer(
        &self,
        id: Uuid,
    ) -> Result<Option<PhotoPair>> {
        if self.get_media(id).is_err() || !self.media_files_present(id) {
            return Ok(None);
        }
        let (_, full) = self.read_media(id, false)?;
        let (_, thumb) = self.read_media(id, true)?;
        Ok(Some((full, thumb)))
    }

    /// Stores a photo received from a paired device, encrypted with this device's key.
    /// The full image must match the checksum its record carries.
    pub fn receive_media(&self, id: Uuid, full: &[u8], thumb: &[u8]) -> Result<()> {
        let expected: String = self
            .conn()
            .query_row(
                "SELECT sha256 FROM media WHERE id = ?1 AND deleted = 0",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("photo {id}")))?;
        let actual = {
            use sha2::Digest;
            hex(&sha2::Sha256::digest(full))
        };
        if actual != expected {
            return Err(Error::Sync("a photo arrived damaged".into()));
        }
        self.write_media_files(id, full, thumb)
    }
}

fn clip(name: &str) -> String {
    name.trim().chars().take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clocks_order_and_survive_skew() {
        let mut c = ClockState {
            device: "a".repeat(32),
            ..Default::default()
        };
        let a = c.tick();
        let b = c.tick();
        assert!(b > a);
        assert_eq!(a.len(), HLC_LEN);
        // A remote clock far in the future pulls ours forward.
        let future = format!("{:012x}{:04x}{}", c.ms + 60_000, 5, "b".repeat(32));
        c.observe(&future);
        assert!(c.tick() > future);
        assert!(parse_hlc("nope").is_none());
    }

    #[test]
    fn vaults_from_before_sync_are_upgraded() {
        use crate::crypto::SecretKey;
        use crate::model::*;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("vault.db");
        let key = SecretKey::random().unwrap();
        let (anna, family) = {
            let s = Store::open(&path, &key).unwrap();
            let anna = s
                .create_person(PersonFields {
                    given_name: "Anna".into(),
                    ..Default::default()
                })
                .unwrap();
            let family = s
                .create_group(GroupFields {
                    name: "Family".into(),
                    ..Default::default()
                })
                .unwrap();
            s.set_membership(anna.id, family.id, "").unwrap();
            // Turn it back into a version-2 vault: random ids, no sync tables.
            let c = s.conn();
            for t in SYNCED_TABLES {
                c.execute_batch(&format!(
                    "DROP TRIGGER hw_sync_{t}_i; DROP TRIGGER hw_sync_{t}_u;"
                ))
                .unwrap();
            }
            c.execute_batch(
                "DROP TABLE sync_clock; DROP TABLE sync_peer; \
                 DELETE FROM meta WHERE key IN ('sync_signature', 'wiki_id', 'device_id', 'noise_key', 'noise_public'); \
                 PRAGMA user_version = 2;",
            )
            .unwrap();
            c.execute(
                "UPDATE membership SET id = ?1",
                [Uuid::new_v4().to_string()],
            )
            .unwrap();
            (anna, family)
        };
        let s = Store::open(&path, &key).unwrap();
        assert_eq!(s.schema_version().unwrap(), 3);
        let info = s.device_info().unwrap();
        assert!(info.wiki_id.is_some() && !info.join_pending);
        let id: String = s
            .conn()
            .query_row("SELECT id FROM membership", [], |r| r.get(0))
            .unwrap();
        assert_eq!(id, membership_id(anna.id, family.id).to_string());
        let page = s.changes_since(0, "nobody").unwrap();
        assert!(
            page.rows
                .iter()
                .any(|r| r.t == "person" && r.id == anna.id.to_string())
        );
        assert!(page.rows.iter().any(|r| r.t == "membership" && r.id == id));
    }

    #[test]
    fn derived_ids_are_stable() {
        let p = Uuid::new_v4();
        let g = Uuid::new_v4();
        assert_eq!(membership_id(p, g), membership_id(p, g));
        assert_ne!(membership_id(p, g), membership_id(g, p));
        assert_eq!(
            setting_id("global", "", "notify.muted"),
            setting_id("global", "", "notify.muted")
        );
    }
}
