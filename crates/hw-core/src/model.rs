//! Records stored in the vault, plus the read-only views the UI shows.

use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::dates::{DateRule, PartialDate, Zodiac};

/// Closeness is stored as 0–100 so a finer scale later needs no migration;
/// the MVP UI shows six levels (0–5), i.e. steps of 20.
pub const CLOSENESS_MAX: u8 = 100;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersonFields {
    pub given_name: String,
    pub middle_name: String,
    pub family_name: String,
    /// Name in its original script, if different.
    pub native_name: String,
    pub nicknames: Vec<String>,
    /// Shown in notifications while the vault is locked (if allowed).
    pub notify_label: String,
    pub gender: String,
    pub pronouns: String,
    pub birth_date: Option<PartialDate>,
    pub death_date: Option<PartialDate>,
    pub is_deceased: bool,
    pub closeness: u8,
    /// Markdown page body.
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Person {
    pub id: Uuid,
    pub is_me: bool,
    #[serde(flatten)]
    pub fields: PersonFields,
    pub created_at: i64,
    pub updated_at: i64,
}

impl Person {
    pub fn display_name(&self) -> String {
        display_name(&self.fields, self.is_me)
    }
}

pub fn display_name(f: &PersonFields, is_me: bool) -> String {
    let full = [f.given_name.trim(), f.family_name.trim()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    if !full.is_empty() {
        return full;
    }
    if let Some(n) = f.nicknames.iter().find(|n| !n.trim().is_empty()) {
        return n.trim().to_string();
    }
    if !f.native_name.trim().is_empty() {
        return f.native_name.trim().to_string();
    }
    if is_me { "Me".into() } else { "Unnamed".into() }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersonSummary {
    pub id: Uuid,
    pub is_me: bool,
    pub display_name: String,
    /// Also resolve `[[wiki links]]`.
    pub nicknames: Vec<String>,
    pub closeness: u8,
    pub birth_date: Option<PartialDate>,
    pub is_deceased: bool,
    pub group_ids: Vec<Uuid>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct GroupFields {
    pub name: String,
    /// CSS colour, e.g. `#4f7cff`.
    pub color: String,
    pub icon: String,
    pub parent_id: Option<Uuid>,
    /// Closeness suggested for new members (0–100).
    pub closeness_default: u8,
    /// Higher wins when a person's groups disagree on a setting.
    pub priority: i32,
    /// Markdown page body: the group's history, notes, traditions.
    pub body: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Group {
    pub id: Uuid,
    #[serde(flatten)]
    pub fields: GroupFields,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GroupSummary {
    pub id: Uuid,
    pub name: String,
    pub color: String,
    pub icon: String,
    pub parent_id: Option<Uuid>,
    pub member_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Membership {
    pub id: Uuid,
    pub person_id: Uuid,
    pub group_id: Uuid,
    pub role: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RelationKind {
    /// Directed: `person_a` is a parent of `person_b`.
    ParentOf,
    Sibling,
    Partner,
    Spouse,
    Friend,
    Colleague,
    Classmate,
    Other,
}

impl RelationKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RelationKind::ParentOf => "parent_of",
            RelationKind::Sibling => "sibling",
            RelationKind::Partner => "partner",
            RelationKind::Spouse => "spouse",
            RelationKind::Friend => "friend",
            RelationKind::Colleague => "colleague",
            RelationKind::Classmate => "classmate",
            RelationKind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "parent_of" => RelationKind::ParentOf,
            "sibling" => RelationKind::Sibling,
            "partner" => RelationKind::Partner,
            "spouse" => RelationKind::Spouse,
            "friend" => RelationKind::Friend,
            "colleague" => RelationKind::Colleague,
            "classmate" => RelationKind::Classmate,
            "other" => RelationKind::Other,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RelationInput {
    pub person_a: Uuid,
    pub person_b: Uuid,
    pub kind: RelationKind,
    /// Free text for `Other`, or a nuance like "step-sister".
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub since: Option<PartialDate>,
    #[serde(default)]
    pub until: Option<PartialDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Relation {
    pub id: Uuid,
    #[serde(flatten)]
    pub input: RelationInput,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Owner {
    Person(Uuid),
    Group(Uuid),
}

impl Owner {
    pub fn kind_str(&self) -> &'static str {
        match self {
            Owner::Person(_) => "person",
            Owner::Group(_) => "group",
        }
    }
    pub fn id(&self) -> Uuid {
        match self {
            Owner::Person(id) | Owner::Group(id) => *id,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OccasionKind {
    Anniversary,
    NameDay,
    Holiday,
    Memorial,
    Custom,
}

impl OccasionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OccasionKind::Anniversary => "anniversary",
            OccasionKind::NameDay => "name_day",
            OccasionKind::Holiday => "holiday",
            OccasionKind::Memorial => "memorial",
            OccasionKind::Custom => "custom",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "anniversary" => OccasionKind::Anniversary,
            "name_day" => OccasionKind::NameDay,
            "holiday" => OccasionKind::Holiday,
            "memorial" => OccasionKind::Memorial,
            "custom" => OccasionKind::Custom,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum Importance {
    High,
    #[default]
    Normal,
    Low,
}

impl Importance {
    pub fn as_str(self) -> &'static str {
        match self {
            Importance::High => "high",
            Importance::Normal => "normal",
            Importance::Low => "low",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "high" => Importance::High,
            "normal" => Importance::Normal,
            "low" => Importance::Low,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OccasionInput {
    pub owner: Owner,
    pub kind: OccasionKind,
    pub title: String,
    pub rule: DateRule,
    /// First year it happened (lets the UI say "10th anniversary").
    #[serde(default)]
    pub start_year: Option<i16>,
    #[serde(default)]
    pub importance: Importance,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Occasion {
    pub id: Uuid,
    #[serde(flatten)]
    pub input: OccasionInput,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum GiftStatus {
    #[default]
    Idea,
    Bought,
    Given,
}

impl GiftStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            GiftStatus::Idea => "idea",
            GiftStatus::Bought => "bought",
            GiftStatus::Given => "given",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "idea" => GiftStatus::Idea,
            "bought" => GiftStatus::Bought,
            "given" => GiftStatus::Given,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GiftInput {
    pub person_id: Uuid,
    pub text: String,
    #[serde(default)]
    pub link: String,
    #[serde(default)]
    pub status: GiftStatus,
    #[serde(default)]
    pub year: Option<i16>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Gift {
    pub id: Uuid,
    #[serde(flatten)]
    pub input: GiftInput,
    /// True if an earlier gift with the same text was already given.
    pub given_before: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct InfoboxField {
    pub id: Uuid,
    pub owner: Owner,
    pub key: String,
    pub value: String,
    pub position: i32,
}

// ---------- Views ----------

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NextBirthday {
    pub date: Date,
    pub days_until: i32,
    /// Age they turn, when the birth year is known.
    pub turning: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GroupRef {
    pub id: Uuid,
    pub name: String,
    pub color: String,
    pub role: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersonRef {
    pub id: Uuid,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RelationView {
    pub id: Uuid,
    pub other: PersonRef,
    pub kind: RelationKind,
    /// How the *other* person relates to the page's person: for `ParentOf`,
    /// "parent" or "child"; otherwise "mutual".
    pub role: String,
    pub label: String,
    pub since: Option<PartialDate>,
    pub until: Option<PartialDate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct OccasionView {
    #[serde(flatten)]
    pub occasion: Occasion,
    pub next_date: Option<Date>,
    pub days_until: Option<i32>,
    /// E.g. 10 for a 10th anniversary, when `start_year` is known.
    pub count: Option<i32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PersonPage {
    pub person: Person,
    /// Photo used as their portrait.
    pub avatar: Option<Uuid>,
    pub display_name: String,
    pub age: Option<i32>,
    /// Age at death, or the age they would have turned this year.
    pub age_at_death: Option<i32>,
    pub zodiac: Option<Zodiac>,
    pub next_birthday: Option<NextBirthday>,
    pub groups: Vec<GroupRef>,
    pub relations: Vec<RelationView>,
    pub occasions: Vec<OccasionView>,
    pub gifts: Vec<Gift>,
    pub fields: Vec<InfoboxField>,
    pub backlinks: Vec<PersonRef>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MemberView {
    pub membership_id: Uuid,
    pub person: PersonRef,
    pub role: String,
    pub is_deceased: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GroupPage {
    pub group: Group,
    pub avatar: Option<Uuid>,
    pub parent: Option<GroupSummary>,
    pub subgroups: Vec<GroupSummary>,
    pub members: Vec<MemberView>,
    pub occasions: Vec<OccasionView>,
    pub fields: Vec<InfoboxField>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UpcomingKind {
    Birthday,
    Anniversary,
    NameDay,
    Holiday,
    Memorial,
    Custom,
}

impl From<OccasionKind> for UpcomingKind {
    fn from(k: OccasionKind) -> Self {
        match k {
            OccasionKind::Anniversary => UpcomingKind::Anniversary,
            OccasionKind::NameDay => UpcomingKind::NameDay,
            OccasionKind::Holiday => UpcomingKind::Holiday,
            OccasionKind::Memorial => UpcomingKind::Memorial,
            OccasionKind::Custom => UpcomingKind::Custom,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpcomingItem {
    pub date: Date,
    pub days_until: i32,
    pub kind: UpcomingKind,
    pub title: String,
    pub owner: Owner,
    pub owner_name: String,
    /// Age turned, or the anniversary count.
    pub count: Option<i32>,
    pub importance: Importance,
    pub occasion_id: Option<Uuid>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphNode {
    pub id: Uuid,
    pub name: String,
    pub is_me: bool,
    pub is_deceased: bool,
    pub closeness: u8,
    pub color: Option<String>,
    pub degree: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphLink {
    pub source: Uuid,
    pub target: Uuid,
    /// "me" for your own links, otherwise a relation kind.
    pub kind: String,
    pub ended: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct GraphData {
    pub nodes: Vec<GraphNode>,
    pub links: Vec<GraphLink>,
}

/// A photo attached to a person or group. The pixels are fetched separately.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Media {
    pub id: Uuid,
    pub owner: Owner,
    pub mime: String,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub caption: String,
    pub created_at: i64,
}
