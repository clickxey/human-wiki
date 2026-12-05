//! Creating, unlocking and re-keying a vault.
//!
//! A vault is a folder with two files:
//! - `vault.json`: the readable header: format version, KDF parameters, salts and the
//!   vault key wrapped once per unlock method. It reveals nothing about the people inside.
//! - `vault.db`: the SQLCipher database, encrypted with the vault key.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::crypto::{self, KdfParams, Sealed, SecretKey};
use crate::error::{Error, Result};
use crate::reminders::{INDEX_FORMAT, ReminderIndex};
use crate::store::{Store, now_ms};

pub const MIN_PASSPHRASE_CHARS: usize = 8;
const FORMAT: u32 = 1;
const HEADER_FILE: &str = "vault.json";
const DB_FILE: &str = "vault.db";
const REMINDERS_FILE: &str = "reminders.json";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Slot {
    salt: String,
    kdf: KdfParams,
    wrapped_key: Sealed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Header {
    format: u32,
    vault_id: Uuid,
    created_at: i64,
    passphrase: Slot,
    recovery: Slot,
}

/// Paths of a vault folder.
#[derive(Debug, Clone)]
pub struct VaultDir {
    dir: PathBuf,
}

/// What the app shows before unlocking.
#[derive(Debug, Clone, Serialize)]
pub struct VaultInfo {
    pub exists: bool,
    pub vault_id: Option<Uuid>,
    pub created_at: Option<i64>,
}

/// Returned once when a vault is created or its recovery code is replaced.
pub struct NewRecoveryCode(pub Zeroizing<String>);

impl VaultDir {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn path(&self) -> &Path {
        &self.dir
    }

    fn header_path(&self) -> PathBuf {
        self.dir.join(HEADER_FILE)
    }

    fn db_path(&self) -> PathBuf {
        self.dir.join(DB_FILE)
    }

    pub fn exists(&self) -> bool {
        self.header_path().exists()
    }

    pub fn info(&self) -> Result<VaultInfo> {
        if !self.exists() {
            return Ok(VaultInfo {
                exists: false,
                vault_id: None,
                created_at: None,
            });
        }
        let h = self.read_header()?;
        Ok(VaultInfo {
            exists: true,
            vault_id: Some(h.vault_id),
            created_at: Some(h.created_at),
        })
    }

    fn read_header(&self) -> Result<Header> {
        let raw = fs::read(self.header_path()).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => Error::NoVault,
            _ => Error::Io(e),
        })?;
        let h: Header = serde_json::from_slice(&raw)?;
        if h.format != FORMAT {
            return Err(Error::UnsupportedFormat(h.format));
        }
        Ok(h)
    }

    /// Writes the header atomically: a crash mid-write can never leave a half-written header.
    fn write_header(&self, h: &Header) -> Result<()> {
        self.write_atomic(HEADER_FILE, &serde_json::to_vec_pretty(h)?)
    }

    /// Writes a file via a temporary copy and a rename, so a crash never leaves it half-written.
    fn write_atomic(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let tmp = self.dir.join(format!("{name}.tmp"));
        {
            let mut f = fs::File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        fs::rename(&tmp, self.dir.join(name))?;
        Ok(())
    }

    /// Saves the unencrypted reminder index next to the vault (see `reminders`).
    pub fn write_reminders(&self, index: &ReminderIndex) -> Result<()> {
        self.write_atomic(REMINDERS_FILE, &serde_json::to_vec_pretty(index)?)
    }

    /// The reminder index, if one has been written and is in a format this build understands.
    pub fn read_reminders(&self) -> Result<Option<ReminderIndex>> {
        match fs::read(self.dir.join(REMINDERS_FILE)) {
            Ok(raw) => Ok(serde_json::from_slice::<ReminderIndex>(&raw)
                .ok()
                .filter(|i| i.format == INDEX_FORMAT)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn aad(vault_id: Uuid, slot: &str) -> Vec<u8> {
        format!("human-wiki/v{FORMAT}/{vault_id}/{slot}").into_bytes()
    }

    fn make_slot(
        secret: &[u8],
        vault_key: &SecretKey,
        vault_id: Uuid,
        name: &str,
        kdf: KdfParams,
    ) -> Result<Slot> {
        let salt = crypto::random_salt()?;
        let kek = crypto::derive_key(secret, &crypto::decode_salt(&salt)?, kdf)?;
        let wrapped_key = crypto::seal(&kek, vault_key.as_bytes(), &Self::aad(vault_id, name))?;
        Ok(Slot {
            salt,
            kdf,
            wrapped_key,
        })
    }

    fn unwrap_slot(slot: &Slot, secret: &[u8], vault_id: Uuid, name: &str) -> Result<SecretKey> {
        let kek = crypto::derive_key(secret, &crypto::decode_salt(&slot.salt)?, slot.kdf)?;
        let raw = crypto::open(&kek, &slot.wrapped_key, &Self::aad(vault_id, name))?;
        let bytes: [u8; crypto::KEY_LEN] = raw.as_slice().try_into().map_err(|_| Error::Crypto)?;
        Ok(SecretKey::from_bytes(bytes))
    }

    fn check_passphrase(p: &str) -> Result<()> {
        if p.chars().count() < MIN_PASSPHRASE_CHARS {
            return Err(Error::WeakPassphrase(MIN_PASSPHRASE_CHARS));
        }
        Ok(())
    }

    /// Creates a new vault and returns it unlocked, plus the recovery code to show once.
    pub fn create(&self, passphrase: &str, kdf: KdfParams) -> Result<(Store, NewRecoveryCode)> {
        self.create_inner(passphrase, kdf, false)
    }

    /// Creates an empty vault that waits to receive a wiki from a paired device.
    pub fn create_joining(
        &self,
        passphrase: &str,
        kdf: KdfParams,
    ) -> Result<(Store, NewRecoveryCode)> {
        self.create_inner(passphrase, kdf, true)
    }

    fn create_inner(
        &self,
        passphrase: &str,
        kdf: KdfParams,
        joining: bool,
    ) -> Result<(Store, NewRecoveryCode)> {
        Self::check_passphrase(passphrase)?;
        if self.exists() || self.db_path().exists() {
            return Err(Error::VaultExists);
        }
        fs::create_dir_all(&self.dir)?;
        // Only the owner may list or read the vault folder (the files are encrypted anyway).
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700))?;
        }
        let vault_id = Uuid::new_v4();
        let vault_key = SecretKey::random()?;
        let recovery = crypto::generate_recovery_code()?;
        let normalized = crypto::normalize_recovery_code(&recovery);
        let header = Header {
            format: FORMAT,
            vault_id,
            created_at: now_ms(),
            passphrase: Self::make_slot(
                passphrase.as_bytes(),
                &vault_key,
                vault_id,
                "passphrase",
                kdf,
            )?,
            recovery: Self::make_slot(
                normalized.as_bytes(),
                &vault_key,
                vault_id,
                "recovery",
                KdfParams::RECOVERY.min_for(kdf),
            )?,
        };
        let store = Store::open(&self.db_path(), &vault_key)?;
        if joining {
            store.mark_join_pending()?;
        } else {
            store.start_own_wiki()?;
            store.me()?;
        }
        self.write_header(&header)?;
        Ok((store, NewRecoveryCode(recovery)))
    }

    pub fn unlock(&self, passphrase: &str) -> Result<Store> {
        let h = self.read_header()?;
        let key = Self::unwrap_slot(
            &h.passphrase,
            passphrase.as_bytes(),
            h.vault_id,
            "passphrase",
        )?;
        Store::open(&self.db_path(), &key)
    }

    /// Unlocks with the recovery code and sets a new passphrase.
    pub fn recover(
        &self,
        recovery_code: &str,
        new_passphrase: &str,
        kdf: KdfParams,
    ) -> Result<Store> {
        Self::check_passphrase(new_passphrase)?;
        let mut h = self.read_header()?;
        let normalized = crypto::normalize_recovery_code(recovery_code);
        let key = Self::unwrap_slot(&h.recovery, normalized.as_bytes(), h.vault_id, "recovery")?;
        let store = Store::open(&self.db_path(), &key)?;
        h.passphrase = Self::make_slot(
            new_passphrase.as_bytes(),
            &key,
            h.vault_id,
            "passphrase",
            kdf,
        )?;
        self.write_header(&h)?;
        Ok(store)
    }

    /// Re-wraps the vault key under a new passphrase. Nothing else is re-encrypted.
    pub fn change_passphrase(&self, old: &str, new: &str, kdf: KdfParams) -> Result<()> {
        Self::check_passphrase(new)?;
        let mut h = self.read_header()?;
        let key = Self::unwrap_slot(&h.passphrase, old.as_bytes(), h.vault_id, "passphrase")?;
        h.passphrase = Self::make_slot(new.as_bytes(), &key, h.vault_id, "passphrase", kdf)?;
        self.write_header(&h)
    }

    /// Replaces the recovery code (e.g. if the old one was lost or seen by someone).
    pub fn replace_recovery_code(
        &self,
        passphrase: &str,
        kdf: KdfParams,
    ) -> Result<NewRecoveryCode> {
        let mut h = self.read_header()?;
        let key = Self::unwrap_slot(
            &h.passphrase,
            passphrase.as_bytes(),
            h.vault_id,
            "passphrase",
        )?;
        let recovery = crypto::generate_recovery_code()?;
        let normalized = crypto::normalize_recovery_code(&recovery);
        h.recovery = Self::make_slot(
            normalized.as_bytes(),
            &key,
            h.vault_id,
            "recovery",
            KdfParams::RECOVERY.min_for(kdf),
        )?;
        self.write_header(&h)?;
        Ok(NewRecoveryCode(recovery))
    }
}

impl KdfParams {
    /// Never use stronger settings for the recovery slot than for the passphrase slot.
    /// (Keeps tests fast; in normal use the recovery preset is already lighter.)
    fn min_for(self, other: KdfParams) -> KdfParams {
        KdfParams {
            m_cost_kib: self.m_cost_kib.min(other.m_cost_kib),
            t_cost: self.t_cost.min(other.t_cost),
            p_cost: self.p_cost.min(other.p_cost),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::PersonFields;

    const KDF: KdfParams = KdfParams::INSECURE_FOR_TESTS;

    fn tmp() -> (tempfile::TempDir, VaultDir) {
        let t = tempfile::tempdir().unwrap();
        let v = VaultDir::new(t.path().join("vault"));
        (t, v)
    }

    #[test]
    fn create_lock_unlock() {
        let (_t, v) = tmp();
        assert!(!v.exists());
        let (store, _code) = v.create("correct horse", KDF).unwrap();
        store
            .create_person(PersonFields {
                given_name: "Anna".into(),
                ..Default::default()
            })
            .unwrap();
        drop(store);
        assert!(v.exists());
        let store = v.unlock("correct horse").unwrap();
        assert_eq!(store.list_people().unwrap().len(), 2); // you + Anna
        assert!(matches!(v.unlock("wrong horse"), Err(Error::WrongSecret)));
    }

    #[test]
    fn database_file_is_not_plain_sqlite() {
        let (_t, v) = tmp();
        let (store, _) = v.create("correct horse", KDF).unwrap();
        store
            .create_person(PersonFields {
                given_name: "Secretname".into(),
                ..Default::default()
            })
            .unwrap();
        drop(store);
        let bytes = fs::read(v.db_path()).unwrap();
        assert!(!bytes.starts_with(b"SQLite format 3"));
        let wal = fs::read(v.dir.join("vault.db-wal")).unwrap_or_default();
        for file in [&bytes, &wal] {
            assert!(!file.windows(10).any(|w| w == b"Secretname"));
        }
        let header = fs::read_to_string(v.header_path()).unwrap();
        assert!(!header.contains("Secretname"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(&v.dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
    }

    #[test]
    fn weak_passphrase_and_existing_vault_rejected() {
        let (_t, v) = tmp();
        assert!(matches!(
            v.create("short", KDF),
            Err(Error::WeakPassphrase(_))
        ));
        v.create("long enough", KDF).unwrap();
        assert!(matches!(
            v.create("long enough", KDF),
            Err(Error::VaultExists)
        ));
    }

    #[test]
    fn recovery_resets_passphrase() {
        let (_t, v) = tmp();
        let (_s, code) = v.create("first passphrase", KDF).unwrap();
        let typed = code.0.to_lowercase().replace('-', " ");
        v.recover(&typed, "second passphrase", KDF).unwrap();
        assert!(v.unlock("first passphrase").is_err());
        v.unlock("second passphrase").unwrap();
        assert!(matches!(
            v.recover("0000-0000", "third passphrase", KDF),
            Err(Error::WrongSecret)
        ));
    }

    #[test]
    fn change_passphrase_and_replace_recovery() {
        let (_t, v) = tmp();
        let (_s, old_code) = v.create("first passphrase", KDF).unwrap();
        assert!(matches!(
            v.change_passphrase("nope nope", "x".repeat(9).as_str(), KDF),
            Err(Error::WrongSecret)
        ));
        v.change_passphrase("first passphrase", "second passphrase", KDF)
            .unwrap();
        v.unlock("second passphrase").unwrap();
        let new_code = v.replace_recovery_code("second passphrase", KDF).unwrap();
        assert!(v.recover(&old_code.0, "third passphrase", KDF).is_err());
        v.recover(&new_code.0, "third passphrase", KDF).unwrap();
    }
}
