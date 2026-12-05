//! Human Wiki core: the encrypted vault, the data model and the computed views.
//!
//! This crate has no UI or Tauri dependency so it can be unit-tested on its own and
//! reused by the desktop app and the Android app.

pub mod crypto;
pub mod dates;
pub mod error;
pub mod media;
pub mod model;
pub mod net;
pub mod reminders;
pub mod settings;
pub mod store;
pub mod sync;
pub mod vault;

pub use crypto::KdfParams;
pub use dates::{DateRule, LeapDayRule, PartialDate, Zodiac};
pub use error::{Error, Result};
pub use model::*;
pub use net::{Host, Incoming, Paired, SyncReport};
pub use reminders::{ReminderEntry, ReminderIndex};
pub use settings::{Resolved, Scope, Source};
pub use store::{ScopeSetting, SettingsSnapshot, Store, ViewOptions, wiki_links};
pub use sync::{ApplyStats, DeviceInfo, Peer};
pub use vault::{NewRecoveryCode, VaultDir, VaultInfo};

/// Today's date in the device's time zone.
pub fn today() -> jiff::civil::Date {
    jiff::ZonedDateTime::now().date()
}
