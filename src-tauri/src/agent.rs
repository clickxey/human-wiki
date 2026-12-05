//! The reminder agent: reads the unencrypted reminder index (so it works while the
//! vault is locked) and posts at most one digest a day, plus one notification per
//! high-importance occasion on its day.

use std::fs;
use std::path::{Path, PathBuf};

use hw_core::{Importance, ReminderEntry, ReminderIndex, UpcomingKind};
use jiff::civil::{Date, Time};
use serde::{Deserialize, Serialize};

use crate::messages::{capitalize, t};

/// A notification ready to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub title: String,
    pub body: String,
}

const MAX_DIGEST_LINES: usize = 6;

fn what(e: &ReminderEntry) -> String {
    match e.kind {
        UpcomingKind::Birthday => match e.count {
            Some(n) => t("notify.what.birthday_turns", &[("count", &n.to_string())]),
            None => t("notify.what.birthday", &[]),
        },
        kind => {
            let name = e.title.clone().unwrap_or_else(|| {
                let key = match kind {
                    UpcomingKind::Anniversary => "notify.kind.anniversary",
                    UpcomingKind::NameDay => "notify.kind.name_day",
                    UpcomingKind::Holiday => "notify.kind.holiday",
                    UpcomingKind::Memorial => "notify.kind.memorial",
                    _ => "notify.kind.custom",
                };
                t(key, &[])
            });
            match e.count {
                Some(n) if n > 0 => t(
                    "notify.what.with_years",
                    &[("title", &name), ("count", &n.to_string())],
                ),
                _ => name,
            }
        }
    }
}

/// One line describing an entry, as specific as its privacy level allows.
pub fn line(e: &ReminderEntry) -> String {
    let what = what(e);
    match &e.label {
        Some(who) => t("notify.line", &[("who", who), ("what", &what)]),
        None => t("notify.line_generic", &[("what", &capitalize(&what))]),
    }
}

/// The notifications for `day`: one per high-importance occasion happening that day,
/// and a single digest for everything else (including advance reminders).
pub fn compose(index: &ReminderIndex, day: Date) -> Vec<Notice> {
    let mut notices = Vec::new();
    let mut today_lines = Vec::new();
    let mut soon_lines = Vec::new();
    for e in index.due_on(day) {
        if e.days_before == 0 && e.importance == Importance::High {
            notices.push(Notice {
                title: capitalize(&line(e)),
                body: t("notify.today", &[]),
            });
        } else if e.days_before == 0 {
            today_lines.push(line(e));
        } else {
            soon_lines.push(t(
                "notify.in_days",
                &[("count", &e.days_before.to_string()), ("line", &line(e))],
            ));
        }
    }
    if today_lines.is_empty() && soon_lines.is_empty() {
        return notices;
    }
    let title = if today_lines.is_empty() {
        t("notify.title_soon", &[])
    } else {
        t(
            "notify.title_today",
            &[("count", &today_lines.len().to_string())],
        )
    };
    let mut lines: Vec<String> = today_lines.into_iter().chain(soon_lines).collect();
    if lines.len() > MAX_DIGEST_LINES {
        let more = lines.len() - (MAX_DIGEST_LINES - 1);
        lines.truncate(MAX_DIGEST_LINES - 1);
        lines.push(t("notify.more", &[("count", &more.to_string())]));
    }
    notices.push(Notice {
        title,
        body: lines.join("\n"),
    });
    notices
}

/// Parses "HH:MM"; falls back to 09:00.
pub fn digest_time(s: &str) -> Time {
    s.split_once(':')
        .and_then(|(h, m)| Time::new(h.parse().ok()?, m.parse().ok()?, 0, 0).ok())
        .unwrap_or_else(|| Time::constant(9, 0, 0, 0))
}

/// Whether today's reminders should go out now: the digest time has passed and they
/// haven't been sent yet today (this also catches up when the app starts late).
pub fn due(now_date: Date, now_time: Time, at: Time, last_sent: Option<Date>) -> bool {
    now_time >= at && last_sent.is_none_or(|d| d < now_date)
}

/// Small unencrypted state file: the last day reminders were sent.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct AgentState {
    pub last_sent: Option<Date>,
}

impl AgentState {
    pub fn load(path: &Path) -> AgentState {
        fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, path: &Path) {
        if let Ok(json) = serde_json::to_vec(self) {
            let _ = fs::write(path, json);
        }
    }
}

/// App preferences that must be readable while the vault is locked. Nothing personal.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct AppConfig {
    /// Closing the window keeps reminders running in the tray / menu bar.
    pub keep_in_tray: bool,
    /// Start the agent when you log in, so reminders arrive without opening the app.
    pub start_at_login: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            keep_in_tray: true,
            start_at_login: true,
        }
    }
}

impl AppConfig {
    pub fn path(data_dir: &Path) -> PathBuf {
        data_dir.join("app.json")
    }
    pub fn load(data_dir: &Path) -> AppConfig {
        fs::read(Self::path(data_dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, data_dir: &Path) -> std::io::Result<()> {
        fs::create_dir_all(data_dir)?;
        fs::write(Self::path(data_dir), serde_json::to_vec_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    fn entry(
        days_before: i32,
        importance: Importance,
        label: Option<&str>,
        kind: UpcomingKind,
    ) -> ReminderEntry {
        ReminderEntry {
            notify_on: date(2026, 12, 1),
            event_date: date(2026, 12, 1),
            days_before,
            kind,
            importance,
            label: label.map(String::from),
            title: None,
            count: None,
        }
    }

    fn index(entries: Vec<ReminderEntry>) -> ReminderIndex {
        ReminderIndex {
            format: 1,
            generated_on: date(2026, 11, 30),
            digest_time: "09:00".into(),
            entries,
        }
    }

    #[test]
    fn one_digest_plus_separate_high_importance() {
        let mut full = entry(
            0,
            Importance::Normal,
            Some("Anna Petrova"),
            UpcomingKind::Birthday,
        );
        full.count = Some(26);
        let idx = index(vec![
            full,
            entry(0, Importance::Normal, None, UpcomingKind::Birthday),
            entry(7, Importance::Normal, Some("Mom"), UpcomingKind::Birthday),
            entry(0, Importance::High, Some("Family"), UpcomingKind::Holiday),
        ]);
        let n = compose(&idx, date(2026, 12, 1));
        assert_eq!(n.len(), 2);
        assert_eq!(
            n[0],
            Notice {
                title: "Family: holiday".into(),
                body: "Today".into()
            }
        );
        assert_eq!(n[1].title, "Today: 2 occasions");
        assert_eq!(
            n[1].body,
            "Anna Petrova: birthday, turns 26\nBirthday (unlock to see whose)\nIn 7 days: Mom: birthday"
        );
    }

    #[test]
    fn advance_only_and_long_digests() {
        let n = compose(
            &index(vec![entry(
                1,
                Importance::High,
                Some("A."),
                UpcomingKind::NameDay,
            )]),
            date(2026, 12, 1),
        );
        assert_eq!(
            n,
            vec![Notice {
                title: "Coming up".into(),
                body: "In 1 day: A.: name day".into()
            }]
        );

        let many = (0..9)
            .map(|_| entry(0, Importance::Normal, None, UpcomingKind::Anniversary))
            .collect();
        let n = compose(&index(many), date(2026, 12, 1));
        let lines: Vec<&str> = n[0].body.lines().collect();
        assert_eq!(lines.len(), 6);
        assert_eq!(lines[5], "and 4 more");
        assert!(compose(&index(vec![]), date(2026, 12, 1)).is_empty());
    }

    #[test]
    fn schedule_and_catch_up() {
        let at = digest_time("09:00");
        let today = date(2026, 12, 1);
        assert!(!due(today, time(8, 59, 0, 0), at, None));
        assert!(due(today, time(9, 0, 0, 0), at, None));
        assert!(
            due(today, time(17, 0, 0, 0), at, Some(date(2026, 11, 28))),
            "late start still delivers today's"
        );
        assert!(
            !due(today, time(17, 0, 0, 0), at, Some(today)),
            "never twice a day"
        );
        assert_eq!(digest_time("nonsense"), time(9, 0, 0, 0));
        assert_eq!(digest_time("7:30"), time(7, 30, 0, 0));
    }
}
