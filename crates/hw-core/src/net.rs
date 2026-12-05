//! Device-to-device sync over a local network: pairing with a short code, then
//! encrypted sessions that exchange changes and photos.
//!
//! * **Pairing.** One device shows an 8-digit code, the other types it. The two run
//!   SPAKE2 with the code, so someone on the same Wi-Fi gets one guess per attempt and
//!   learns nothing from watching. Both sides confirm the shared key, then swap their
//!   long-term public keys and wiki ids over it.
//! * **Sessions.** Noise `IK` with those keys: both devices prove who they are, and
//!   everything after the handshake is encrypted and authenticated. A device that
//!   hasn't been paired can't complete the handshake.
//!
//! Nothing here opens sockets: callers pass any `Read + Write` stream (a TCP stream in
//! the app, either end of a local socket pair in tests).

use std::io::{Read, Write};
use std::sync::Mutex;

use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::crypto::SecretKey;
use crate::error::{Error, Result};
use crate::store::Store;
use crate::sync::{Peer, RowChange, unhex};

pub const NOISE_PARAMS: &str = "Noise_IK_25519_ChaChaPoly_BLAKE2s";
pub const PROTOCOL: u32 = 1;
/// First bytes on a connection: what the connecting device wants.
pub const MAGIC_PAIR: [u8; 4] = *b"HWP1";
pub const MAGIC_SYNC: [u8; 4] = *b"HWS1";
/// The port the apps listen on when it's free (otherwise any free port).
pub const DEFAULT_PORT: u16 = 47_381;

const PROLOGUE: &[u8] = b"human-wiki/sync/1";
const PAIR_ID: &[u8] = b"human-wiki/pair/1";
const MAX_MESSAGE: usize = 64 * 1024 * 1024;
const NOISE_MAX: usize = 65_535;
const CHUNK: usize = NOISE_MAX - 16;
const MAX_WANTED: usize = 100_000;

/// Gives the session access to the store, which the app keeps behind a lock. The
/// session takes it only for short steps, never while waiting on the network.
pub trait Host {
    fn store<R, F: FnOnce(&Store) -> Result<R>>(&self, f: F) -> Result<R>;
}

impl Host for Mutex<Store> {
    fn store<R, F: FnOnce(&Store) -> Result<R>>(&self, f: F) -> Result<R> {
        let guard = self
            .lock()
            .map_err(|_| Error::Sync("store lock poisoned".into()))?;
        f(&guard)
    }
}

fn io_closed(e: std::io::Error) -> Error {
    match e.kind() {
        std::io::ErrorKind::UnexpectedEof
        | std::io::ErrorKind::ConnectionReset
        | std::io::ErrorKind::BrokenPipe => Error::Sync("the other device disconnected".into()),
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
            Error::Sync("the other device stopped responding".into())
        }
        _ => Error::Io(e),
    }
}

fn noise_err(_: snow::Error) -> Error {
    Error::Sync("the secure connection couldn't be set up".into())
}

fn write_frame<W: Write>(w: &mut W, data: &[u8]) -> Result<()> {
    w.write_all(&(data.len() as u32).to_be_bytes())
        .map_err(io_closed)?;
    w.write_all(data).map_err(io_closed)?;
    w.flush().map_err(io_closed)
}

fn read_frame<R: Read>(r: &mut R, max: usize) -> Result<Vec<u8>> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len).map_err(io_closed)?;
    let len = u32::from_be_bytes(len) as usize;
    if len > max {
        return Err(Error::Sync("message too large".into()));
    }
    let mut buf = vec![0u8; len];
    r.read_exact(&mut buf).map_err(io_closed)?;
    Ok(buf)
}

/// What a connecting device asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Incoming {
    Pair,
    Sync,
}

pub fn read_request<R: Read>(r: &mut R) -> Result<Incoming> {
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic).map_err(io_closed)?;
    match magic {
        MAGIC_PAIR => Ok(Incoming::Pair),
        MAGIC_SYNC => Ok(Incoming::Sync),
        _ => Err(Error::Sync("not a Human Wiki device".into())),
    }
}

// ---------- Encrypted channel ----------

struct Channel<'s, S> {
    s: &'s mut S,
    t: snow::TransportState,
    buf: Vec<u8>,
}

impl<S: Read + Write> Channel<'_, S> {
    fn send(&mut self, data: &[u8]) -> Result<()> {
        if data.len() > MAX_MESSAGE {
            return Err(Error::Sync("message too large".into()));
        }
        let mut plain = Vec::with_capacity(4 + data.len());
        plain.extend_from_slice(&(data.len() as u32).to_be_bytes());
        plain.extend_from_slice(data);
        for chunk in plain.chunks(CHUNK) {
            let n = self
                .t
                .write_message(chunk, &mut self.buf)
                .map_err(noise_err)?;
            self.s
                .write_all(&(n as u16).to_be_bytes())
                .map_err(io_closed)?;
            self.s.write_all(&self.buf[..n]).map_err(io_closed)?;
        }
        self.s.flush().map_err(io_closed)
    }

    fn recv_chunk(&mut self, out: &mut Vec<u8>) -> Result<()> {
        let mut len = [0u8; 2];
        self.s.read_exact(&mut len).map_err(io_closed)?;
        let mut ct = vec![0u8; u16::from_be_bytes(len) as usize];
        self.s.read_exact(&mut ct).map_err(io_closed)?;
        let n = self
            .t
            .read_message(&ct, &mut self.buf)
            .map_err(|_| Error::Sync("a message was tampered with".into()))?;
        out.extend_from_slice(&self.buf[..n]);
        Ok(())
    }

    fn recv(&mut self) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        self.recv_chunk(&mut data)?;
        if data.len() < 4 {
            return Err(Error::Sync("malformed message".into()));
        }
        let total = u32::from_be_bytes([data[0], data[1], data[2], data[3]]) as usize;
        if total > MAX_MESSAGE {
            return Err(Error::Sync("message too large".into()));
        }
        data.drain(..4);
        while data.len() < total {
            self.recv_chunk(&mut data)?;
        }
        if data.len() != total {
            return Err(Error::Sync("malformed message".into()));
        }
        Ok(data)
    }

    fn send_msg(&mut self, m: &Msg) -> Result<()> {
        self.send(&serde_json::to_vec(m)?)
    }

    fn recv_msg(&mut self) -> Result<Msg> {
        let m: Msg = serde_json::from_slice(&self.recv()?)?;
        if let Msg::Error { code, message } = &m {
            return Err(match code.as_str() {
                "different_wiki" => Error::DifferentWiki,
                "unknown_device" => Error::UnknownDevice,
                "busy" => Error::Busy,
                _ => Error::Sync(format!("the other device reported: {message}")),
            });
        }
        Ok(m)
    }

    /// Tells the other side why we're stopping, then returns the error.
    fn fail<T>(&mut self, e: Error) -> Result<T> {
        let _ = self.send_msg(&Msg::Error {
            code: e.code().into(),
            message: e.to_string(),
        });
        Err(e)
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Msg {
    Hello {
        protocol: u32,
        device_id: String,
        name: String,
        wiki_id: Option<String>,
    },
    Changes {
        rows: Vec<RowChange>,
        done: bool,
    },
    Ack,
    Want {
        ids: Vec<Uuid>,
    },
    /// Followed by two raw messages (full image, thumbnail) when `present`.
    Photo {
        id: Uuid,
        present: bool,
    },
    PhotosDone,
    Bye,
    Error {
        code: String,
        message: String,
    },
}

fn unexpected<T>(m: Msg) -> Result<T> {
    Err(Error::Sync(format!("unexpected message: {m:?}")))
}

// ---------- Pairing ----------

/// A fresh 8-digit pairing code, shown as two groups of four.
pub fn new_pairing_code() -> Result<String> {
    let mut b = [0u8; 8];
    crate::crypto::fill_random(&mut b)?;
    let n = u64::from_le_bytes(b) % 100_000_000;
    Ok(format!("{:04} {:04}", n / 10_000, n % 10_000))
}

pub fn normalize_code(code: &str) -> String {
    code.chars().filter(char::is_ascii_digit).collect()
}

#[derive(Debug, Serialize, Deserialize)]
struct PairInfo {
    device_id: String,
    name: String,
    public_key: String,
    wiki_id: Option<String>,
}

struct PairKeys {
    confirm_host: Zeroizing<[u8; 32]>,
    confirm_join: Zeroizing<[u8; 32]>,
    seal_host: SecretKey,
    seal_join: SecretKey,
}

fn pair_keys(shared: &[u8]) -> Result<PairKeys> {
    let hk = Hkdf::<Sha256>::new(Some(PAIR_ID), shared);
    let expand = |label: &[u8]| -> Result<[u8; 32]> {
        let mut out = [0u8; 32];
        hk.expand(label, &mut out).map_err(|_| Error::Crypto)?;
        Ok(out)
    };
    Ok(PairKeys {
        confirm_host: Zeroizing::new(expand(b"confirm host")?),
        confirm_join: Zeroizing::new(expand(b"confirm join")?),
        seal_host: SecretKey::from_bytes(expand(b"seal host")?),
        seal_join: SecretKey::from_bytes(expand(b"seal join")?),
    })
}

fn confirmation(key: &[u8; 32], transcript: &[u8]) -> Result<Vec<u8>> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).map_err(|_| Error::Crypto)?;
    mac.update(transcript);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn verify(key: &[u8; 32], transcript: &[u8], tag: &[u8]) -> Result<()> {
    let mut mac = <Hmac<Sha256> as KeyInit>::new_from_slice(key).map_err(|_| Error::Crypto)?;
    mac.update(transcript);
    mac.verify_slice(tag).map_err(|_| Error::WrongCode)
}

fn my_pair_info<H: Host>(host: &H) -> Result<PairInfo> {
    host.store(|s| {
        let d = s.device_info()?;
        Ok(PairInfo {
            device_id: d.device_id,
            name: d.name,
            public_key: d.public_key,
            wiki_id: d.wiki_id,
        })
    })
}

fn check_info(info: &PairInfo) -> Result<Vec<u8>> {
    let key = unhex(&info.public_key)
        .filter(|k| k.len() == 32)
        .ok_or_else(|| Error::Sync("bad device key".into()))?;
    if info.device_id.len() != 32 || !info.device_id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::Sync("bad device id".into()));
    }
    Ok(key)
}

/// The paired device, as the pairing left it.
#[derive(Debug, Clone, Serialize)]
pub struct Paired {
    pub device_id: String,
    pub name: String,
}

/// The device showing the code. Call after `read_request` returned `Pair`; on success
/// carry on with [`respond_sync`] on the same stream.
pub fn pair_host<S: Read + Write, H: Host>(s: &mut S, host: &H, code: &str) -> Result<Paired> {
    let code = normalize_code(code);
    let msg_j = read_frame(s, 1024)?;
    let (spake, msg_h) = Spake2::<Ed25519Group>::start_symmetric(
        &Password::new(code.as_bytes()),
        &Identity::new(PAIR_ID),
    );
    write_frame(s, &msg_h)?;
    let shared = Zeroizing::new(spake.finish(&msg_j).map_err(|_| Error::WrongCode)?);
    let keys = pair_keys(&shared)?;
    let transcript = [msg_j.as_slice(), msg_h.as_slice()].concat();

    write_frame(s, &confirmation(&keys.confirm_host, &transcript)?)?;
    let tag = read_frame(s, 64).map_err(|_| Error::WrongCode)?;
    verify(&keys.confirm_join, &transcript, &tag)?;

    let mine = my_pair_info(host)?;
    let Some(my_wiki) = mine.wiki_id.clone() else {
        return Err(Error::Sync("this device has no wiki to share yet".into()));
    };
    write_frame(
        s,
        &crate::media::seal_bytes(&keys.seal_host, &serde_json::to_vec(&mine)?, PAIR_ID)?,
    )?;
    let theirs: PairInfo = serde_json::from_slice(&crate::media::open_bytes(
        &keys.seal_join,
        &read_frame(s, 4096)?,
        PAIR_ID,
    )?)?;
    let key = check_info(&theirs)?;
    if theirs.wiki_id.as_ref().is_some_and(|w| *w != my_wiki) {
        return Err(Error::DifferentWiki);
    }
    host.store(|st| st.add_peer(&theirs.device_id, &theirs.name, &key))?;
    Ok(Paired {
        device_id: theirs.device_id,
        name: theirs.name,
    })
}

/// The device the code was typed into. Takes on the host's wiki if it's still empty,
/// then runs the first sync on the same connection.
pub fn pair_join<S: Read + Write, H: Host>(
    s: &mut S,
    host: &H,
    code: &str,
) -> Result<(Paired, SyncReport)> {
    let code = normalize_code(code);
    if code.len() != 8 {
        return Err(Error::WrongCode);
    }
    s.write_all(&MAGIC_PAIR).map_err(io_closed)?;
    let (spake, msg_j) = Spake2::<Ed25519Group>::start_symmetric(
        &Password::new(code.as_bytes()),
        &Identity::new(PAIR_ID),
    );
    write_frame(s, &msg_j)?;
    let msg_h = read_frame(s, 1024)?;
    let shared = Zeroizing::new(spake.finish(&msg_h).map_err(|_| Error::WrongCode)?);
    let keys = pair_keys(&shared)?;
    let transcript = [msg_j.as_slice(), msg_h.as_slice()].concat();

    let tag = read_frame(s, 64).map_err(|_| Error::WrongCode)?;
    verify(&keys.confirm_host, &transcript, &tag)?;
    write_frame(s, &confirmation(&keys.confirm_join, &transcript)?)?;

    let theirs: PairInfo = serde_json::from_slice(&crate::media::open_bytes(
        &keys.seal_host,
        &read_frame(s, 4096)?,
        PAIR_ID,
    )?)?;
    let key = check_info(&theirs)?;
    let mine = my_pair_info(host)?;
    write_frame(
        s,
        &crate::media::seal_bytes(&keys.seal_join, &serde_json::to_vec(&mine)?, PAIR_ID)?,
    )?;
    let Some(wiki) = theirs.wiki_id.clone() else {
        return Err(Error::Sync(
            "the other device has no wiki to share yet".into(),
        ));
    };
    host.store(|st| {
        st.adopt_wiki(&wiki)?;
        st.add_peer(&theirs.device_id, &theirs.name, &key)
    })?;
    let report = initiate(s, host, &theirs.device_id)?;
    Ok((
        Paired {
            device_id: theirs.device_id,
            name: theirs.name,
        },
        report,
    ))
}

// ---------- Sessions ----------

#[derive(Debug, Clone, Default, Serialize)]
pub struct SyncReport {
    pub peer: String,
    pub peer_name: String,
    /// Rows sent and received (a row may carry several changed fields).
    pub sent: usize,
    pub received: usize,
    pub photos_sent: usize,
    pub photos_received: usize,
}

/// Connects to a paired device and syncs. The stream must be fresh.
pub fn connect_sync<S: Read + Write, H: Host>(
    s: &mut S,
    host: &H,
    peer_device: &str,
) -> Result<SyncReport> {
    s.write_all(&MAGIC_SYNC).map_err(io_closed)?;
    initiate(s, host, peer_device)
}

fn initiate<S: Read + Write, H: Host>(
    s: &mut S,
    host: &H,
    peer_device: &str,
) -> Result<SyncReport> {
    let (private, peer) = host.store(|st| Ok((st.noise_private_key()?, st.peer(peer_device)?)))?;
    let remote = unhex(&peer.public_key).ok_or(Error::Crypto)?;
    let params = crate::sync::noise_params();
    let mut hs = snow::Builder::new(params)
        .local_private_key(&private)
        .and_then(|b| b.remote_public_key(&remote))
        .and_then(|b| b.prologue(PROLOGUE))
        .and_then(|b| b.build_initiator())
        .map_err(noise_err)?;
    let mut buf = vec![0u8; NOISE_MAX];
    let n = hs.write_message(&[], &mut buf).map_err(noise_err)?;
    write_frame(s, &buf[..n])?;
    let reply = read_frame(s, NOISE_MAX)?;
    hs.read_message(&reply, &mut buf)
        .map_err(|_| Error::Sync("the other device isn't the one that was paired".into()))?;
    let t = hs.into_transport_mode().map_err(noise_err)?;
    let mut ch = Channel { s, t, buf };
    session(&mut ch, host, peer, true)
}

/// Answers a sync from a paired device. Call after `read_request` returned `Sync`
/// (or right after a successful [`pair_host`]). Unknown devices are turned away
/// before anything is sent.
pub fn respond_sync<S: Read + Write, H: Host>(s: &mut S, host: &H) -> Result<SyncReport> {
    let private = host.store(|st| st.noise_private_key())?;
    let params = crate::sync::noise_params();
    let mut hs = snow::Builder::new(params)
        .local_private_key(&private)
        .and_then(|b| b.prologue(PROLOGUE))
        .and_then(|b| b.build_responder())
        .map_err(noise_err)?;
    let mut buf = vec![0u8; NOISE_MAX];
    let first = read_frame(s, NOISE_MAX)?;
    hs.read_message(&first, &mut buf).map_err(noise_err)?;
    let remote = hs
        .get_remote_static()
        .ok_or_else(|| Error::Sync("no device key".into()))?
        .to_vec();
    let peer = host.store(|st| st.peer_by_key(&remote))?;
    let n = hs.write_message(&[], &mut buf).map_err(noise_err)?;
    write_frame(s, &buf[..n])?;
    let t = hs.into_transport_mode().map_err(noise_err)?;
    let mut ch = Channel { s, t, buf };
    session(&mut ch, host, peer, false)
}

fn session<S: Read + Write, H: Host>(
    ch: &mut Channel<'_, S>,
    host: &H,
    peer: Peer,
    initiator: bool,
) -> Result<SyncReport> {
    let mine = my_pair_info(host)?;
    let hello = Msg::Hello {
        protocol: PROTOCOL,
        device_id: mine.device_id.clone(),
        name: mine.name.clone(),
        wiki_id: mine.wiki_id.clone(),
    };
    let theirs = if initiator {
        ch.send_msg(&hello)?;
        ch.recv_msg()?
    } else {
        let m = ch.recv_msg()?;
        ch.send_msg(&hello)?;
        m
    };
    let Msg::Hello {
        protocol,
        device_id,
        name,
        wiki_id,
    } = theirs
    else {
        return unexpected(theirs);
    };
    if protocol != PROTOCOL {
        return ch.fail(Error::Sync(
            "the two apps are different versions; update both".into(),
        ));
    }
    if device_id != peer.device_id {
        return ch.fail(Error::UnknownDevice);
    }
    if wiki_id.is_none() || wiki_id != mine.wiki_id {
        return ch.fail(Error::DifferentWiki);
    }
    if !name.is_empty() && name != peer.name {
        host.store(|st| st.rename_peer(&peer.device_id, &name))?;
    }

    let mut report = SyncReport {
        peer: peer.device_id.clone(),
        peer_name: if name.is_empty() {
            peer.name.clone()
        } else {
            name
        },
        ..Default::default()
    };
    let step = |ch: &mut Channel<'_, S>, report: &mut SyncReport, push: bool| -> Result<()> {
        let r = if push {
            push_changes(ch, host, &peer).map(|n| report.sent += n)
        } else {
            pull_changes(ch, host).map(|n| report.received += n)
        };
        match r {
            Err(e @ Error::Sync(_)) | Err(e @ Error::Io(_)) => Err(e),
            Err(e) => ch.fail(e),
            Ok(()) => Ok(()),
        }
    };
    // Changes one way, then the other; then each side asks for photos it lacks.
    step(ch, &mut report, initiator)?;
    step(ch, &mut report, !initiator)?;
    if initiator {
        report.photos_received = want_photos(ch, host)?;
        report.photos_sent = serve_photos(ch, host)?;
        ch.send_msg(&Msg::Bye)?;
        match ch.recv_msg()? {
            Msg::Bye => {}
            m => return unexpected(m),
        }
    } else {
        report.photos_sent = serve_photos(ch, host)?;
        report.photos_received = want_photos(ch, host)?;
        match ch.recv_msg()? {
            Msg::Bye => {}
            m => return unexpected(m),
        }
        ch.send_msg(&Msg::Bye)?;
    }
    host.store(|st| st.set_peer_seen(&peer.device_id, None))?;
    Ok(report)
}

fn push_changes<S: Read + Write, H: Host>(
    ch: &mut Channel<'_, S>,
    host: &H,
    peer: &Peer,
) -> Result<usize> {
    let mut cursor = host.store(|st| st.peer(&peer.device_id).map(|p| p.sent_upto))?;
    let mut sent = 0;
    loop {
        let page = host.store(|st| st.changes_since(cursor, &peer.device_id))?;
        cursor = page.upto;
        sent += page.rows.len();
        ch.send_msg(&Msg::Changes {
            rows: page.rows,
            done: !page.more,
        })?;
        if !page.more {
            break;
        }
    }
    match ch.recv_msg()? {
        Msg::Ack => {}
        m => return unexpected(m),
    }
    host.store(|st| st.set_peer_sent(&peer.device_id, cursor))?;
    Ok(sent)
}

fn pull_changes<S: Read + Write, H: Host>(ch: &mut Channel<'_, S>, host: &H) -> Result<usize> {
    let mut received = 0;
    loop {
        match ch.recv_msg()? {
            Msg::Changes { rows, done } => {
                let stats = host.store(|st| st.apply_changes(&rows))?;
                received += stats.rows;
                if done {
                    break;
                }
            }
            m => return unexpected(m),
        }
    }
    ch.send_msg(&Msg::Ack)?;
    Ok(received)
}

fn want_photos<S: Read + Write, H: Host>(ch: &mut Channel<'_, S>, host: &H) -> Result<usize> {
    let ids = host.store(|st| st.media_missing())?;
    ch.send_msg(&Msg::Want { ids })?;
    let mut got = 0;
    loop {
        match ch.recv_msg()? {
            Msg::Photo { id, present } => {
                if present {
                    let full = Zeroizing::new(ch.recv()?);
                    let thumb = Zeroizing::new(ch.recv()?);
                    // A photo deleted here meanwhile is simply dropped.
                    match host.store(|st| st.receive_media(id, &full, &thumb)) {
                        Ok(()) => got += 1,
                        Err(Error::NotFound(_)) => {}
                        Err(e) => return ch.fail(e),
                    }
                }
            }
            Msg::PhotosDone => return Ok(got),
            m => return unexpected(m),
        }
    }
}

fn serve_photos<S: Read + Write, H: Host>(ch: &mut Channel<'_, S>, host: &H) -> Result<usize> {
    let ids = match ch.recv_msg()? {
        Msg::Want { ids } => ids,
        m => return unexpected(m),
    };
    if ids.len() > MAX_WANTED {
        return ch.fail(Error::Sync("too many photos requested".into()));
    }
    let mut sent = 0;
    for id in ids {
        match host.store(|st| st.media_for_transfer(id))? {
            Some((full, thumb)) => {
                ch.send_msg(&Msg::Photo { id, present: true })?;
                ch.send(&full)?;
                ch.send(&thumb)?;
                sent += 1;
            }
            None => ch.send_msg(&Msg::Photo { id, present: false })?,
        }
    }
    ch.send_msg(&Msg::PhotosDone)?;
    Ok(sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_look_right() {
        let c = new_pairing_code().unwrap();
        assert_eq!(c.len(), 9);
        assert_eq!(normalize_code(&c).len(), 8);
        assert_eq!(normalize_code(" 1234-5678 "), "12345678");
    }
}
