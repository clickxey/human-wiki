//! Settings with a cascade: Global → Group → Person. The most specific level that
//! sets a value wins. When a person's groups disagree, each setting's merge rule
//! decides (e.g. the most private reminder level wins).
//!
//! Every setting is declared once in [`REGISTRY`]; validation, the UI's controls and
//! resolution all come from that one entry.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::error::{Error, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Scope {
    Global,
    Group(Uuid),
    Person(Uuid),
}

impl Scope {
    pub fn kind_str(&self) -> &'static str {
        match self {
            Scope::Global => "global",
            Scope::Group(_) => "group",
            Scope::Person(_) => "person",
        }
    }
    pub fn id_str(&self) -> String {
        match self {
            Scope::Global => String::new(),
            Scope::Group(id) | Scope::Person(id) => id.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ValueType {
    /// One of the listed options. For merges, a later option outranks an earlier one.
    Choice {
        options: &'static [&'static str],
    },
    Bool,
    Int {
        min: i64,
        max: i64,
    },
    /// A set of whole numbers, e.g. "remind 7 and 1 days before".
    IntList {
        min: i64,
        max: i64,
    },
    /// "HH:MM", 24-hour.
    Time,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Merge {
    /// The option furthest down the list wins (used for "most private" and "most attentive").
    LastOption,
    /// True only if every group says true (so one group can't silence someone).
    AllTrue,
    /// Lists are combined.
    Union,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct SettingDef {
    pub key: &'static str,
    pub ty: ValueType,
    pub global: bool,
    pub group: bool,
    pub person: bool,
    pub merge: Merge,
    #[serde(skip)]
    default: fn() -> Value,
}

impl SettingDef {
    pub fn default_value(&self) -> Value {
        (self.default)()
    }

    pub fn allows(&self, scope: &Scope) -> bool {
        match scope {
            Scope::Global => self.global,
            Scope::Group(_) => self.group,
            Scope::Person(_) => self.person,
        }
    }

    /// Checks a value and returns it in canonical form (e.g. lists sorted, deduplicated).
    pub fn validate(&self, v: &Value) -> Result<Value> {
        let bad = || Error::Invalid(format!("bad value for {}: {v}", self.key));
        match self.ty {
            ValueType::Choice { options } => {
                let s = v.as_str().ok_or_else(bad)?;
                options.contains(&s).then(|| v.clone()).ok_or_else(bad)
            }
            ValueType::Bool => v.as_bool().map(Value::Bool).ok_or_else(bad),
            ValueType::Int { min, max } => {
                let n = v.as_i64().ok_or_else(bad)?;
                (min..=max).contains(&n).then(|| json!(n)).ok_or_else(bad)
            }
            ValueType::IntList { min, max } => {
                let mut list: Vec<i64> = v
                    .as_array()
                    .ok_or_else(bad)?
                    .iter()
                    .map(|x| {
                        x.as_i64()
                            .filter(|n| (min..=max).contains(n))
                            .ok_or_else(bad)
                    })
                    .collect::<Result<_>>()?;
                list.sort_unstable();
                list.dedup();
                Ok(json!(list))
            }
            ValueType::Time => {
                let s = v.as_str().ok_or_else(bad)?;
                let (h, m) = s.split_once(':').ok_or_else(bad)?;
                let (h, m): (u32, u32) =
                    (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
                (h < 24 && m < 60)
                    .then(|| json!(format!("{h:02}:{m:02}")))
                    .ok_or_else(bad)
            }
        }
    }

    fn rank(&self, v: &Value) -> usize {
        match self.ty {
            ValueType::Choice { options } => v
                .as_str()
                .and_then(|s| options.iter().position(|o| *o == s))
                .unwrap_or(0),
            _ => 0,
        }
    }
}

pub mod keys {
    pub const LOCKED_LEVEL: &str = "notify.locked_level";
    pub const BIRTHDAY_IMPORTANCE: &str = "notify.birthday_importance";
    pub const MUTED: &str = "notify.muted";
    pub const ADVANCE_DAYS: &str = "notify.advance_days";
    pub const ADVANCE_DAYS_CLOSE: &str = "notify.advance_days_close";
    pub const DIGEST_TIME: &str = "notify.digest_time";
    pub const AUTO_LOCK_MINUTES: &str = "security.auto_lock_minutes";
    pub const LEAP_DAY: &str = "dates.leap_day";
    pub const UPCOMING_DAYS: &str = "upcoming.window_days";
}

/// Locked-reminder levels, from least to most private.
pub const LOCKED_LEVELS: &[&str] = &["full", "label", "initials", "generic", "off"];
/// Importance, from least to most attentive.
pub const IMPORTANCE_LEVELS: &[&str] = &["low", "normal", "high"];

pub static REGISTRY: &[SettingDef] = &[
    SettingDef {
        key: keys::LOCKED_LEVEL,
        ty: ValueType::Choice {
            options: LOCKED_LEVELS,
        },
        global: true,
        group: true,
        person: true,
        merge: Merge::LastOption,
        default: || json!("label"),
    },
    SettingDef {
        key: keys::BIRTHDAY_IMPORTANCE,
        ty: ValueType::Choice {
            options: IMPORTANCE_LEVELS,
        },
        global: true,
        group: true,
        person: true,
        merge: Merge::LastOption,
        default: || json!("normal"),
    },
    SettingDef {
        key: keys::MUTED,
        ty: ValueType::Bool,
        global: true,
        group: true,
        person: true,
        merge: Merge::AllTrue,
        default: || json!(false),
    },
    SettingDef {
        key: keys::ADVANCE_DAYS,
        ty: ValueType::IntList { min: 1, max: 60 },
        global: true,
        group: true,
        person: true,
        merge: Merge::Union,
        default: || json!([]),
    },
    SettingDef {
        key: keys::ADVANCE_DAYS_CLOSE,
        ty: ValueType::IntList { min: 1, max: 60 },
        global: true,
        group: false,
        person: false,
        merge: Merge::Union,
        default: || json!([7]),
    },
    SettingDef {
        key: keys::DIGEST_TIME,
        ty: ValueType::Time,
        global: true,
        group: false,
        person: false,
        merge: Merge::Union,
        default: || json!("09:00"),
    },
    SettingDef {
        key: keys::AUTO_LOCK_MINUTES,
        ty: ValueType::Int { min: 1, max: 240 },
        global: true,
        group: false,
        person: false,
        merge: Merge::Union,
        default: || json!(10),
    },
    SettingDef {
        key: keys::LEAP_DAY,
        ty: ValueType::Choice {
            options: &["feb28", "mar1"],
        },
        global: true,
        group: false,
        person: false,
        merge: Merge::LastOption,
        default: || json!("feb28"),
    },
    SettingDef {
        key: keys::UPCOMING_DAYS,
        ty: ValueType::Int { min: 7, max: 366 },
        global: true,
        group: false,
        person: false,
        merge: Merge::Union,
        default: || json!(60),
    },
];

pub fn def(key: &str) -> Result<&'static SettingDef> {
    REGISTRY
        .iter()
        .find(|d| d.key == key)
        .ok_or_else(|| Error::Invalid(format!("unknown setting {key}")))
}

/// Where an effective value came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    Default,
    Global,
    Group { id: Uuid, name: String },
    Person,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Resolved {
    pub value: Value,
    pub source: Source,
}

/// Raw overrides that apply to one person or group, gathered by the store.
#[derive(Debug, Default)]
pub struct Layers {
    pub global: BTreeMap<String, Value>,
    /// (group id, group name, overrides) for each group the person belongs to.
    pub groups: Vec<(Uuid, String, BTreeMap<String, Value>)>,
    pub own: BTreeMap<String, Value>,
}

impl Layers {
    pub fn resolve(&self, key: &str) -> Result<Resolved> {
        let d = def(key)?;
        if let Some(v) = self.own.get(key) {
            return Ok(Resolved {
                value: v.clone(),
                source: Source::Person,
            });
        }
        let fallback = match self.global.get(key) {
            Some(v) => Resolved {
                value: v.clone(),
                source: Source::Global,
            },
            None => Resolved {
                value: d.default_value(),
                source: Source::Default,
            },
        };
        if !self.groups.iter().any(|(_, _, m)| m.contains_key(key)) {
            return Ok(fallback);
        }
        // A group that doesn't set the key takes part in the merge with the inherited value,
        // so e.g. one muted group can't silence someone who is also in an unmuted group.
        let candidates: Vec<Resolved> = self
            .groups
            .iter()
            .map(|(id, name, m)| match m.get(key) {
                Some(v) => Resolved {
                    value: v.clone(),
                    source: Source::Group {
                        id: *id,
                        name: name.clone(),
                    },
                },
                None => fallback.clone(),
            })
            .collect();
        Ok(match d.merge {
            Merge::LastOption => {
                // max_by_key keeps the last of equal ranks; reverse so the first (highest
                // priority) group is named when several agree.
                candidates
                    .into_iter()
                    .rev()
                    .max_by_key(|c| d.rank(&c.value))
                    .unwrap_or(fallback)
            }
            Merge::AllTrue => {
                let all = candidates.iter().all(|c| c.value.as_bool() == Some(true));
                candidates
                    .into_iter()
                    .find(|c| c.value.as_bool() == Some(all))
                    .unwrap_or(fallback)
            }
            Merge::Union => {
                let mut all: Vec<i64> = candidates
                    .iter()
                    .flat_map(|c| c.value.as_array().cloned().unwrap_or_default())
                    .filter_map(|v| v.as_i64())
                    .collect();
                all.sort_unstable();
                all.dedup();
                let source = candidates
                    .iter()
                    .find(|c| matches!(c.source, Source::Group { .. }))
                    .map(|c| c.source.clone())
                    .unwrap_or(fallback.source);
                Resolved {
                    value: json!(all),
                    source,
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layers() -> Layers {
        Layers::default()
    }

    #[test]
    fn validation_canonicalises() {
        assert_eq!(
            def(keys::DIGEST_TIME)
                .unwrap()
                .validate(&json!("9:05"))
                .unwrap(),
            json!("09:05")
        );
        assert!(
            def(keys::DIGEST_TIME)
                .unwrap()
                .validate(&json!("24:00"))
                .is_err()
        );
        assert_eq!(
            def(keys::ADVANCE_DAYS)
                .unwrap()
                .validate(&json!([7, 1, 7]))
                .unwrap(),
            json!([1, 7])
        );
        assert!(
            def(keys::ADVANCE_DAYS)
                .unwrap()
                .validate(&json!([0]))
                .is_err()
        );
        assert!(
            def(keys::LOCKED_LEVEL)
                .unwrap()
                .validate(&json!("shout"))
                .is_err()
        );
        assert!(
            def(keys::AUTO_LOCK_MINUTES)
                .unwrap()
                .validate(&json!(0))
                .is_err()
        );
        assert!(def("nope").is_err());
    }

    #[test]
    fn most_specific_wins() {
        let mut l = layers();
        assert_eq!(
            l.resolve(keys::LOCKED_LEVEL).unwrap(),
            Resolved {
                value: json!("label"),
                source: Source::Default
            }
        );
        l.global.insert(keys::LOCKED_LEVEL.into(), json!("generic"));
        assert_eq!(
            l.resolve(keys::LOCKED_LEVEL).unwrap().source,
            Source::Global
        );
        let g = Uuid::new_v4();
        l.groups.push((
            g,
            "Family".into(),
            BTreeMap::from([(keys::LOCKED_LEVEL.into(), json!("full"))]),
        ));
        assert_eq!(l.resolve(keys::LOCKED_LEVEL).unwrap().value, json!("full"));
        l.own.insert(keys::LOCKED_LEVEL.into(), json!("off"));
        assert_eq!(
            l.resolve(keys::LOCKED_LEVEL).unwrap(),
            Resolved {
                value: json!("off"),
                source: Source::Person
            }
        );
    }

    #[test]
    fn group_conflicts_use_merge_rules() {
        let (a, b) = (Uuid::new_v4(), Uuid::new_v4());
        let mut l = layers();
        l.groups.push((
            a,
            "Family".into(),
            BTreeMap::from([
                (keys::LOCKED_LEVEL.into(), json!("full")),
                (keys::BIRTHDAY_IMPORTANCE.into(), json!("high")),
                (keys::MUTED.into(), json!(false)),
                (keys::ADVANCE_DAYS.into(), json!([7])),
            ]),
        ));
        l.groups.push((
            b,
            "Work".into(),
            BTreeMap::from([
                (keys::LOCKED_LEVEL.into(), json!("generic")),
                (keys::BIRTHDAY_IMPORTANCE.into(), json!("low")),
                (keys::MUTED.into(), json!(true)),
                (keys::ADVANCE_DAYS.into(), json!([1, 7])),
            ]),
        ));
        let r = l.resolve(keys::LOCKED_LEVEL).unwrap();
        assert_eq!(r.value, json!("generic"), "most private wins");
        assert_eq!(
            r.source,
            Source::Group {
                id: b,
                name: "Work".into()
            }
        );
        assert_eq!(
            l.resolve(keys::BIRTHDAY_IMPORTANCE).unwrap().value,
            json!("high"),
            "most attentive wins"
        );
        assert_eq!(
            l.resolve(keys::MUTED).unwrap().value,
            json!(false),
            "one group can't mute someone"
        );
        assert_eq!(l.resolve(keys::ADVANCE_DAYS).unwrap().value, json!([1, 7]));
    }
}
