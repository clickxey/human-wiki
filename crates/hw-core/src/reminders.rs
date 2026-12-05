//! The reminder index: the only vault data stored unencrypted, so reminders can fire
//! while the vault is locked. It holds just what each person's or group's
//! "locked reminder level" allows:
//!
//! | level    | who it names                 | title / age |
//! |----------|------------------------------|-------------|
//! | full     | display name                 | yes         |
//! | label    | the person's own label, else nothing | no  |
//! | initials | initials                     | no          |
//! | generic  | nothing (just "a birthday")  | no          |
//! | off      | the entry is left out        |             |

use jiff::ToSpan;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::model::{Importance, Owner, UpcomingKind};
use crate::settings::{Scope, Source, keys};
use crate::store::Store;

pub const INDEX_FORMAT: u32 = 1;
/// How far ahead the index reaches. Re-written on every unlock and edit.
pub const HORIZON_DAYS: i32 = 366;
const MAX_ADVANCE_DAYS: i32 = 60;
/// People at or above this closeness (0–100) get the "close people" advance reminders.
pub const CLOSE_THRESHOLD: u8 = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReminderIndex {
    pub format: u32,
    pub generated_on: Date,
    /// "HH:MM" local time for the daily digest.
    pub digest_time: String,
    pub entries: Vec<ReminderEntry>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReminderEntry {
    /// The day the notification should appear.
    pub notify_on: Date,
    pub event_date: Date,
    pub days_before: i32,
    pub kind: UpcomingKind,
    /// `High` gets its own notification on the day; everything else goes into the digest.
    pub importance: Importance,
    /// Who it's about, as far as the level allows; `None` means "someone".
    pub label: Option<String>,
    /// Occasion name, only at level `full` (a name can itself be revealing).
    pub title: Option<String>,
    /// Age turned or years since, only at level `full`.
    pub count: Option<i32>,
}

impl ReminderIndex {
    pub fn due_on(&self, day: Date) -> impl Iterator<Item = &ReminderEntry> {
        self.entries.iter().filter(move |e| e.notify_on == day)
    }
}

pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let pick: Vec<&str> = match words.as_slice() {
        [] => vec![],
        [one] => vec![one],
        [first, .., last] => vec![first, last],
    };
    pick.iter()
        .filter_map(|w| w.chars().next())
        .flat_map(|c| c.to_uppercase())
        .map(|c| format!("{c}."))
        .collect()
}

impl Store {
    pub fn build_reminder_index(&self, today: Date) -> Result<ReminderIndex> {
        let snap = self.settings_snapshot()?;
        let opts = self.view_options()?;
        let digest_time = snap
            .global(keys::DIGEST_TIME)?
            .as_str()
            .unwrap_or("09:00")
            .to_string();
        let global_advance = int_list(&snap.global(keys::ADVANCE_DAYS)?);
        let close_advance = int_list(&snap.global(keys::ADVANCE_DAYS_CLOSE)?);
        let people: std::collections::HashMap<_, _> =
            self.list_people()?.into_iter().map(|p| (p.id, p)).collect();

        let horizon_end = today.checked_add(HORIZON_DAYS.days())?;
        let mut entries = Vec::new();
        for item in self.upcoming(today, HORIZON_DAYS + MAX_ADVANCE_DAYS, opts)? {
            let scope = match item.owner {
                Owner::Person(id) => Scope::Person(id),
                Owner::Group(id) => Scope::Group(id),
            };
            if snap.resolve(scope, keys::MUTED)?.value.as_bool() == Some(true) {
                continue;
            }
            let level = snap
                .resolve(scope, keys::LOCKED_LEVEL)?
                .value
                .as_str()
                .unwrap_or("generic")
                .to_string();
            if level == "off" {
                continue;
            }
            let importance = if item.kind == UpcomingKind::Birthday {
                Importance::parse(
                    snap.resolve(scope, keys::BIRTHDAY_IMPORTANCE)?
                        .value
                        .as_str()
                        .unwrap_or("normal"),
                )
                .unwrap_or_default()
            } else {
                item.importance
            };
            if importance == Importance::Low {
                continue;
            }

            let mut offsets = vec![0];
            if item.kind == UpcomingKind::Birthday {
                let r = snap.resolve(scope, keys::ADVANCE_DAYS)?;
                let set_specifically = matches!(r.source, Source::Group { .. } | Source::Person);
                if set_specifically {
                    offsets.extend(int_list(&r.value));
                } else {
                    offsets.extend(&global_advance);
                    let close = match item.owner {
                        Owner::Person(id) => people
                            .get(&id)
                            .is_some_and(|p| p.closeness >= CLOSE_THRESHOLD),
                        Owner::Group(_) => false,
                    };
                    if close {
                        offsets.extend(&close_advance);
                    }
                }
            }
            offsets.sort_unstable();
            offsets.dedup();

            let label = match level.as_str() {
                "full" => Some(item.owner_name.clone()),
                "label" => match item.owner {
                    Owner::Person(id) => self
                        .get_person(id)?
                        .fields
                        .notify_label
                        .trim()
                        .to_string()
                        .into_some_if_nonempty(),
                    // Groups have no separate label; their name is what you chose to call them.
                    Owner::Group(_) => Some(item.owner_name.clone()),
                },
                "initials" => Some(initials(&item.owner_name)).filter(|s| !s.is_empty()),
                _ => None,
            };
            let full = level == "full";

            for days_before in offsets {
                let notify_on = item.date.checked_sub((days_before as i64).days())?;
                if notify_on < today || notify_on >= horizon_end {
                    continue;
                }
                entries.push(ReminderEntry {
                    notify_on,
                    event_date: item.date,
                    days_before,
                    kind: item.kind,
                    importance,
                    label: label.clone(),
                    title: (full && item.kind != UpcomingKind::Birthday)
                        .then(|| item.title.clone()),
                    count: if full { item.count } else { None },
                });
            }
        }
        entries.sort_by(|a, b| {
            a.notify_on
                .cmp(&b.notify_on)
                .then(a.days_before.cmp(&b.days_before))
        });
        Ok(ReminderIndex {
            format: INDEX_FORMAT,
            generated_on: today,
            digest_time,
            entries,
        })
    }
}

fn int_list(v: &serde_json::Value) -> Vec<i32> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_i64())
                .map(|x| x as i32)
                .collect()
        })
        .unwrap_or_default()
}

trait NonEmpty {
    fn into_some_if_nonempty(self) -> Option<String>;
}

impl NonEmpty for String {
    fn into_some_if_nonempty(self) -> Option<String> {
        (!self.is_empty()).then_some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_from_names() {
        assert_eq!(initials("Anna Maria Petrova"), "A.P.");
        assert_eq!(initials("Kai"), "K.");
        assert_eq!(initials("élise durand"), "É.D.");
        assert_eq!(initials("  "), "");
    }
}
