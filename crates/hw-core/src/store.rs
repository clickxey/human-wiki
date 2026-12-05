//! The encrypted SQLite (SQLCipher) store: schema, migrations, records and views.
//!
//! Every table carries `id` (UUID text), `updated_at` (ms) and `deleted` so the
//! later sync layer can exchange changes and tombstones without a schema change.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use jiff::civil::Date;
use rusqlite::{Connection, OptionalExtension, Row, params};
use uuid::Uuid;

use crate::crypto::SecretKey;
use crate::dates::{self, DateRule, LeapDayRule, PartialDate};
use crate::error::{Error, Result};
use crate::media;
use crate::model::*;
use crate::settings::{self, Layers, Resolved, Scope};

const MIGRATIONS: &[&str] = &[
    // v1
    r#"
    CREATE TABLE person (
        id TEXT PRIMARY KEY,
        is_me INTEGER NOT NULL DEFAULT 0,
        given_name TEXT NOT NULL DEFAULT '',
        middle_name TEXT NOT NULL DEFAULT '',
        family_name TEXT NOT NULL DEFAULT '',
        native_name TEXT NOT NULL DEFAULT '',
        nicknames TEXT NOT NULL DEFAULT '[]',
        notify_label TEXT NOT NULL DEFAULT '',
        gender TEXT NOT NULL DEFAULT '',
        pronouns TEXT NOT NULL DEFAULT '',
        birth_year INTEGER, birth_month INTEGER, birth_day INTEGER,
        death_year INTEGER, death_month INTEGER, death_day INTEGER,
        is_deceased INTEGER NOT NULL DEFAULT 0,
        closeness INTEGER NOT NULL DEFAULT 20,
        avatar_media_id TEXT,
        body TEXT NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE grp (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        color TEXT NOT NULL DEFAULT '',
        icon TEXT NOT NULL DEFAULT '',
        parent_id TEXT,
        closeness_default INTEGER NOT NULL DEFAULT 20,
        priority INTEGER NOT NULL DEFAULT 0,
        body TEXT NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE membership (
        id TEXT PRIMARY KEY,
        person_id TEXT NOT NULL,
        group_id TEXT NOT NULL,
        role TEXT NOT NULL DEFAULT '',
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX membership_person ON membership(person_id);
    CREATE INDEX membership_group ON membership(group_id);
    CREATE TABLE relation (
        id TEXT PRIMARY KEY,
        person_a TEXT NOT NULL,
        person_b TEXT NOT NULL,
        kind TEXT NOT NULL,
        label TEXT NOT NULL DEFAULT '',
        since TEXT,
        until TEXT,
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE occasion (
        id TEXT PRIMARY KEY,
        owner_kind TEXT NOT NULL,
        owner_id TEXT NOT NULL,
        kind TEXT NOT NULL,
        title TEXT NOT NULL,
        rule TEXT NOT NULL,
        start_year INTEGER,
        importance TEXT NOT NULL DEFAULT 'normal',
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX occasion_owner ON occasion(owner_kind, owner_id);
    CREATE TABLE gift (
        id TEXT PRIMARY KEY,
        person_id TEXT NOT NULL,
        text TEXT NOT NULL,
        link TEXT NOT NULL DEFAULT '',
        status TEXT NOT NULL DEFAULT 'idea',
        year INTEGER,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE infobox_field (
        id TEXT PRIMARY KEY,
        owner_kind TEXT NOT NULL,
        owner_id TEXT NOT NULL,
        key TEXT NOT NULL,
        value TEXT NOT NULL,
        position INTEGER NOT NULL DEFAULT 0,
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE setting_override (
        id TEXT PRIMARY KEY,
        scope_kind TEXT NOT NULL,
        scope_id TEXT NOT NULL DEFAULT '',
        key TEXT NOT NULL,
        value TEXT NOT NULL,
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0,
        UNIQUE(scope_kind, scope_id, key)
    );
    CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
    "#,
    // v2: photos
    r#"
    CREATE TABLE media (
        id TEXT PRIMARY KEY,
        owner_kind TEXT NOT NULL,
        owner_id TEXT NOT NULL,
        mime TEXT NOT NULL,
        width INTEGER NOT NULL,
        height INTEGER NOT NULL,
        bytes INTEGER NOT NULL,
        sha256 TEXT NOT NULL,
        caption TEXT NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0
    );
    CREATE INDEX media_owner ON media(owner_kind, owner_id);
    ALTER TABLE grp ADD COLUMN avatar_media_id TEXT;
    "#,
    // v3: sync (see sync.rs)
    r#"
    CREATE TABLE sync_clock (
        tbl TEXT NOT NULL,
        row_id TEXT NOT NULL,
        col TEXT NOT NULL,
        hlc TEXT NOT NULL,
        seq INTEGER NOT NULL,
        PRIMARY KEY (tbl, row_id, col)
    ) WITHOUT ROWID;
    CREATE INDEX sync_clock_seq ON sync_clock(seq);
    CREATE TABLE sync_peer (
        device_id TEXT PRIMARY KEY,
        name TEXT NOT NULL DEFAULT '',
        public_key TEXT NOT NULL UNIQUE,
        sent_upto INTEGER NOT NULL DEFAULT 0,
        last_sync INTEGER,
        last_address TEXT,
        paired_at INTEGER NOT NULL
    );
"#,
];

pub fn now_ms() -> i64 {
    jiff::Timestamp::now().as_millisecond()
}

fn new_id() -> Uuid {
    Uuid::new_v4()
}

fn parse_uuid(s: &str) -> rusqlite::Result<Uuid> {
    Uuid::parse_str(s).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

fn json_err(e: serde_json::Error) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
}

fn partial_from_cols(y: Option<i16>, m: Option<i8>, d: Option<i8>) -> Option<PartialDate> {
    Some(PartialDate {
        year: y,
        month: m?,
        day: d?,
    })
}

fn partial_to_json(p: &Option<PartialDate>) -> Result<Option<String>> {
    Ok(match p {
        Some(p) => Some(serde_json::to_string(p)?),
        None => None,
    })
}

fn partial_from_json(s: Option<String>) -> rusqlite::Result<Option<PartialDate>> {
    s.map(|s| serde_json::from_str(&s).map_err(json_err))
        .transpose()
}

const PERSON_COLS: &str = "id, is_me, given_name, middle_name, family_name, native_name, nicknames, \
    notify_label, gender, pronouns, birth_year, birth_month, birth_day, death_year, death_month, \
    death_day, is_deceased, closeness, body, created_at, updated_at";

fn person_from_row(r: &Row) -> rusqlite::Result<Person> {
    person_from_row_offset(r, 0)
}

const GROUP_COLS: &str =
    "id, name, color, icon, parent_id, closeness_default, priority, body, created_at, updated_at";

fn group_from_row(r: &Row) -> rusqlite::Result<Group> {
    let parent: Option<String> = r.get(4)?;
    Ok(Group {
        id: parse_uuid(&r.get::<_, String>(0)?)?,
        fields: GroupFields {
            name: r.get(1)?,
            color: r.get(2)?,
            icon: r.get(3)?,
            parent_id: parent.as_deref().map(parse_uuid).transpose()?,
            closeness_default: r.get(5)?,
            priority: r.get(6)?,
            body: r.get(7)?,
        },
        created_at: r.get(8)?,
        updated_at: r.get(9)?,
    })
}

const OCCASION_COLS: &str = "id, owner_kind, owner_id, kind, title, rule, start_year, importance";

fn occasion_from_row(r: &Row) -> rusqlite::Result<Occasion> {
    let owner_kind: String = r.get(1)?;
    let owner_id = parse_uuid(&r.get::<_, String>(2)?)?;
    let kind: String = r.get(3)?;
    let rule: String = r.get(5)?;
    let importance: String = r.get(7)?;
    let bad = |what: &str| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Text,
            format!("unknown {what}").into(),
        )
    };
    Ok(Occasion {
        id: parse_uuid(&r.get::<_, String>(0)?)?,
        input: OccasionInput {
            owner: match owner_kind.as_str() {
                "person" => Owner::Person(owner_id),
                "group" => Owner::Group(owner_id),
                _ => return Err(bad("owner kind")),
            },
            kind: OccasionKind::parse(&kind).ok_or_else(|| bad("occasion kind"))?,
            title: r.get(4)?,
            rule: serde_json::from_str(&rule).map_err(json_err)?,
            start_year: r.get(6)?,
            importance: Importance::parse(&importance).ok_or_else(|| bad("importance"))?,
        },
    })
}

fn clean(s: &str) -> String {
    s.trim().to_string()
}

fn validate_person(f: &mut PersonFields, is_me: bool) -> Result<()> {
    for s in [
        &mut f.given_name,
        &mut f.middle_name,
        &mut f.family_name,
        &mut f.native_name,
        &mut f.notify_label,
        &mut f.gender,
        &mut f.pronouns,
    ] {
        *s = clean(s);
    }
    f.nicknames = f
        .nicknames
        .iter()
        .map(|n| clean(n))
        .filter(|n| !n.is_empty())
        .collect();
    f.closeness = f.closeness.min(CLOSENESS_MAX);
    if let Some(d) = &f.birth_date {
        d.validate()?;
    }
    if let Some(d) = &f.death_date {
        d.validate()?;
        f.is_deceased = true;
    }
    let has_name = !f.given_name.is_empty()
        || !f.family_name.is_empty()
        || !f.native_name.is_empty()
        || !f.nicknames.is_empty();
    if !has_name && !is_me {
        return Err(Error::Invalid("a person needs a name or a nickname".into()));
    }
    Ok(())
}

fn validate_group(f: &mut GroupFields) -> Result<()> {
    f.name = clean(&f.name);
    f.color = clean(&f.color);
    f.icon = clean(&f.icon);
    f.closeness_default = f.closeness_default.min(CLOSENESS_MAX);
    if f.name.is_empty() {
        return Err(Error::Invalid("a group needs a name".into()));
    }
    Ok(())
}

/// Options that affect computed views. Later these come from the settings cascade.
#[derive(Debug, Clone, Copy, Default)]
pub struct ViewOptions {
    pub leap_day: LeapDayRule,
}

pub struct Store {
    conn: Connection,
    clock: crate::sync::Clock,
    /// Encrypted photo files live here, next to the database.
    media_dir: std::path::PathBuf,
    media_key: std::sync::OnceLock<SecretKey>,
}

impl Store {
    /// Opens (or creates) the SQLCipher database with a raw 256-bit key.
    pub fn open(path: &Path, key: &SecretKey) -> Result<Store> {
        let conn = Connection::open(path)?;
        let hex = key.to_hex();
        let pragma = zeroize::Zeroizing::new(format!("PRAGMA key = \"x'{}'\";", hex.as_str()));
        conn.execute_batch(&pragma)?;
        // Reading the schema fails here if the key is wrong.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(|_| Error::WrongSecret)?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA secure_delete = ON;",
        )?;
        let media_dir = path.parent().unwrap_or(Path::new(".")).join("media");
        let clock = crate::sync::Clock::default();
        crate::sync::register_functions(&conn, &clock)?;
        let mut store = Store {
            conn,
            clock,
            media_dir,
            media_key: std::sync::OnceLock::new(),
        };
        let from = store.migrate()?;
        crate::sync::setup(&store.conn, &store.clock, from)?;
        Ok(store)
    }

    /// Runs pending migrations and returns the version the database was at before.
    fn migrate(&mut self) -> Result<i64> {
        let version: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
            tx.commit()?;
        }
        Ok(version)
    }

    pub(crate) fn conn(&self) -> &Connection {
        &self.conn
    }

    pub(crate) fn clock(&self) -> &crate::sync::Clock {
        &self.clock
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    // ---------- People ----------

    /// Your own record, created on first use.
    pub fn me(&self) -> Result<Person> {
        let found = self
            .conn
            .query_row(
                &format!("SELECT {PERSON_COLS} FROM person WHERE is_me = 1 AND deleted = 0"),
                [],
                person_from_row,
            )
            .optional()?;
        if let Some(p) = found {
            return Ok(p);
        }
        if self.join_pending()? {
            return Err(Error::Invalid(
                "this device is still joining a wiki from another device".into(),
            ));
        }
        let fields = PersonFields {
            closeness: CLOSENESS_MAX,
            ..Default::default()
        };
        self.insert_person(fields, true)
    }

    pub fn create_person(&self, fields: PersonFields) -> Result<Person> {
        self.insert_person(fields, false)
    }

    fn insert_person(&self, mut f: PersonFields, is_me: bool) -> Result<Person> {
        validate_person(&mut f, is_me)?;
        let id = new_id();
        let now = now_ms();
        let b = f.birth_date;
        let d = f.death_date;
        self.conn.execute(
            &format!(
                "INSERT INTO person ({PERSON_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)"
            ),
            params![
                id.to_string(),
                is_me,
                f.given_name,
                f.middle_name,
                f.family_name,
                f.native_name,
                serde_json::to_string(&f.nicknames)?,
                f.notify_label,
                f.gender,
                f.pronouns,
                b.and_then(|b| b.year),
                b.map(|b| b.month),
                b.map(|b| b.day),
                d.and_then(|d| d.year),
                d.map(|d| d.month),
                d.map(|d| d.day),
                f.is_deceased,
                f.closeness,
                f.body,
                now,
                now
            ],
        )?;
        self.get_person(id)
    }

    pub fn get_person(&self, id: Uuid) -> Result<Person> {
        self.conn
            .query_row(
                &format!("SELECT {PERSON_COLS} FROM person WHERE id = ?1 AND deleted = 0"),
                [id.to_string()],
                person_from_row,
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("person {id}")))
    }

    pub fn update_person(&self, id: Uuid, mut f: PersonFields) -> Result<Person> {
        let existing = self.get_person(id)?;
        validate_person(&mut f, existing.is_me)?;
        let b = f.birth_date;
        let d = f.death_date;
        self.conn.execute(
            "UPDATE person SET given_name=?2, middle_name=?3, family_name=?4, native_name=?5, nicknames=?6, \
             notify_label=?7, gender=?8, pronouns=?9, birth_year=?10, birth_month=?11, birth_day=?12, \
             death_year=?13, death_month=?14, death_day=?15, is_deceased=?16, closeness=?17, body=?18, updated_at=?19 \
             WHERE id = ?1",
            params![
                id.to_string(),
                f.given_name,
                f.middle_name,
                f.family_name,
                f.native_name,
                serde_json::to_string(&f.nicknames)?,
                f.notify_label,
                f.gender,
                f.pronouns,
                b.and_then(|b| b.year),
                b.map(|b| b.month),
                b.map(|b| b.day),
                d.and_then(|d| d.year),
                d.map(|d| d.month),
                d.map(|d| d.day),
                f.is_deceased && !existing.is_me,
                if existing.is_me { CLOSENESS_MAX } else { f.closeness },
                f.body,
                now_ms()
            ],
        )?;
        self.get_person(id)
    }

    /// Soft-deletes a person and everything that hangs off them (tombstones for sync).
    pub fn delete_person(&self, id: Uuid) -> Result<()> {
        let p = self.get_person(id)?;
        if p.is_me {
            return Err(Error::Invalid("you can't delete yourself".into()));
        }
        self.remove_owner_media(Owner::Person(id))?;
        let now = now_ms();
        let id = id.to_string();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE person SET deleted=1, updated_at=?2 WHERE id=?1",
            params![id, now],
        )?;
        tx.execute(
            "UPDATE membership SET deleted=1, updated_at=?2 WHERE person_id=?1",
            params![id, now],
        )?;
        tx.execute(
            "UPDATE relation SET deleted=1, updated_at=?2 WHERE person_a=?1 OR person_b=?1",
            params![id, now],
        )?;
        tx.execute(
            "UPDATE occasion SET deleted=1, updated_at=?2 WHERE owner_kind='person' AND owner_id=?1",
            params![id, now],
        )?;
        tx.execute(
            "UPDATE gift SET deleted=1, updated_at=?2 WHERE person_id=?1",
            params![id, now],
        )?;
        tx.execute(
            "UPDATE infobox_field SET deleted=1, updated_at=?2 WHERE owner_kind='person' AND owner_id=?1",
            params![id, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn all_people(&self) -> Result<Vec<Person>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {PERSON_COLS} FROM person WHERE deleted = 0"
        ))?;
        let rows = stmt.query_map([], person_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn memberships_by_person(&self) -> Result<HashMap<Uuid, Vec<(Uuid, String)>>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.person_id, m.group_id, m.role FROM membership m \
             JOIN grp g ON g.id = m.group_id AND g.deleted = 0 WHERE m.deleted = 0",
        )?;
        let mut map: HashMap<Uuid, Vec<(Uuid, String)>> = HashMap::new();
        let rows = stmt.query_map([], |r| {
            Ok((
                parse_uuid(&r.get::<_, String>(0)?)?,
                parse_uuid(&r.get::<_, String>(1)?)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (p, g, role) = row?;
            map.entry(p).or_default().push((g, role));
        }
        Ok(map)
    }

    /// Everyone, sorted by name, you first.
    pub fn list_people(&self) -> Result<Vec<PersonSummary>> {
        let groups = self.memberships_by_person()?;
        let mut out: Vec<PersonSummary> = self
            .all_people()?
            .into_iter()
            .map(|p| PersonSummary {
                id: p.id,
                is_me: p.is_me,
                display_name: p.display_name(),
                nicknames: p.fields.nicknames.clone(),
                closeness: p.fields.closeness,
                birth_date: p.fields.birth_date,
                is_deceased: p.fields.is_deceased,
                group_ids: groups
                    .get(&p.id)
                    .map(|v| v.iter().map(|(g, _)| *g).collect())
                    .unwrap_or_default(),
            })
            .collect();
        out.sort_by(|a, b| {
            b.is_me.cmp(&a.is_me).then_with(|| {
                a.display_name
                    .to_lowercase()
                    .cmp(&b.display_name.to_lowercase())
            })
        });
        Ok(out)
    }

    // ---------- Groups ----------

    pub fn create_group(&self, mut f: GroupFields) -> Result<Group> {
        validate_group(&mut f)?;
        if let Some(parent) = f.parent_id {
            self.get_group(parent)?;
        }
        let id = new_id();
        let now = now_ms();
        self.conn.execute(
            &format!("INSERT INTO grp ({GROUP_COLS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"),
            params![
                id.to_string(),
                f.name,
                f.color,
                f.icon,
                f.parent_id.map(|p| p.to_string()),
                f.closeness_default,
                f.priority,
                f.body,
                now,
                now
            ],
        )?;
        self.get_group(id)
    }

    pub fn get_group(&self, id: Uuid) -> Result<Group> {
        self.conn
            .query_row(
                &format!("SELECT {GROUP_COLS} FROM grp WHERE id = ?1 AND deleted = 0"),
                [id.to_string()],
                group_from_row,
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("group {id}")))
    }

    pub fn update_group(&self, id: Uuid, mut f: GroupFields) -> Result<Group> {
        self.get_group(id)?;
        validate_group(&mut f)?;
        if let Some(parent) = f.parent_id {
            // Refuse cycles: walking up from the new parent must never reach this group.
            let mut cursor = Some(parent);
            while let Some(c) = cursor {
                if c == id {
                    return Err(Error::Invalid("a group can't be inside itself".into()));
                }
                cursor = self.get_group(c)?.fields.parent_id;
            }
        }
        self.conn.execute(
            "UPDATE grp SET name=?2, color=?3, icon=?4, parent_id=?5, closeness_default=?6, priority=?7, body=?8, updated_at=?9 WHERE id=?1",
            params![
                id.to_string(),
                f.name,
                f.color,
                f.icon,
                f.parent_id.map(|p| p.to_string()),
                f.closeness_default,
                f.priority,
                f.body,
                now_ms()
            ],
        )?;
        self.get_group(id)
    }

    pub fn delete_group(&self, id: Uuid) -> Result<()> {
        let g = self.get_group(id)?;
        self.remove_owner_media(Owner::Group(id))?;
        let now = now_ms();
        let sid = id.to_string();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE grp SET deleted=1, updated_at=?2 WHERE id=?1",
            params![sid, now],
        )?;
        // Subgroups move up one level rather than disappearing.
        tx.execute(
            "UPDATE grp SET parent_id=?2, updated_at=?3 WHERE parent_id=?1 AND deleted=0",
            params![sid, g.fields.parent_id.map(|p| p.to_string()), now],
        )?;
        tx.execute(
            "UPDATE membership SET deleted=1, updated_at=?2 WHERE group_id=?1",
            params![sid, now],
        )?;
        tx.execute(
            "UPDATE occasion SET deleted=1, updated_at=?2 WHERE owner_kind='group' AND owner_id=?1",
            params![sid, now],
        )?;
        tx.execute(
            "UPDATE infobox_field SET deleted=1, updated_at=?2 WHERE owner_kind='group' AND owner_id=?1",
            params![sid, now],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn list_groups(&self) -> Result<Vec<GroupSummary>> {
        let mut stmt = self.conn.prepare(
            "SELECT g.id, g.name, g.color, g.icon, g.parent_id, \
             (SELECT count(*) FROM membership m JOIN person p ON p.id = m.person_id AND p.deleted = 0 \
              WHERE m.group_id = g.id AND m.deleted = 0) \
             FROM grp g WHERE g.deleted = 0 ORDER BY lower(g.name)",
        )?;
        let rows = stmt.query_map([], |r| {
            let parent: Option<String> = r.get(4)?;
            Ok(GroupSummary {
                id: parse_uuid(&r.get::<_, String>(0)?)?,
                name: r.get(1)?,
                color: r.get(2)?,
                icon: r.get(3)?,
                parent_id: parent.as_deref().map(parse_uuid).transpose()?,
                member_count: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Adds a person to a group, or updates their role if already a member.
    pub fn set_membership(
        &self,
        person_id: Uuid,
        group_id: Uuid,
        role: &str,
    ) -> Result<Membership> {
        self.get_person(person_id)?;
        self.get_group(group_id)?;
        let role = clean(role);
        // Derived id: the same person in the same group is one row on every device.
        let id = crate::sync::membership_id(person_id, group_id);
        self.conn.execute(
            "INSERT INTO membership (id, person_id, group_id, role, updated_at, deleted) VALUES (?1,?2,?3,?4,?5,0) \
             ON CONFLICT(id) DO UPDATE SET role = excluded.role, updated_at = excluded.updated_at, deleted = 0 \
             WHERE role IS NOT excluded.role OR deleted = 1",
            params![id.to_string(), person_id.to_string(), group_id.to_string(), role, now_ms()],
        )?;
        Ok(Membership {
            id,
            person_id,
            group_id,
            role,
        })
    }

    pub fn remove_membership(&self, person_id: Uuid, group_id: Uuid) -> Result<()> {
        self.conn.execute(
            "UPDATE membership SET deleted=1, updated_at=?3 WHERE person_id=?1 AND group_id=?2 AND deleted=0",
            params![person_id.to_string(), group_id.to_string(), now_ms()],
        )?;
        Ok(())
    }

    // ---------- Relations ----------

    pub fn add_relation(&self, mut input: RelationInput) -> Result<Relation> {
        if input.person_a == input.person_b {
            return Err(Error::Invalid(
                "a relation needs two different people".into(),
            ));
        }
        self.get_person(input.person_a)?;
        self.get_person(input.person_b)?;
        for d in [&input.since, &input.until].into_iter().flatten() {
            d.validate()?;
        }
        input.label = clean(&input.label);
        let id = new_id();
        self.conn.execute(
            "INSERT INTO relation (id, person_a, person_b, kind, label, since, until, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                id.to_string(),
                input.person_a.to_string(),
                input.person_b.to_string(),
                input.kind.as_str(),
                input.label,
                partial_to_json(&input.since)?,
                partial_to_json(&input.until)?,
                now_ms()
            ],
        )?;
        Ok(Relation { id, input })
    }

    pub fn update_relation(&self, id: Uuid, mut input: RelationInput) -> Result<Relation> {
        let n = self.conn.query_row(
            "SELECT count(*) FROM relation WHERE id=?1 AND deleted=0",
            [id.to_string()],
            |r| r.get::<_, i64>(0),
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("relation {id}")));
        }
        for d in [&input.since, &input.until].into_iter().flatten() {
            d.validate()?;
        }
        input.label = clean(&input.label);
        self.conn.execute(
            "UPDATE relation SET person_a=?2, person_b=?3, kind=?4, label=?5, since=?6, until=?7, updated_at=?8 WHERE id=?1",
            params![
                id.to_string(),
                input.person_a.to_string(),
                input.person_b.to_string(),
                input.kind.as_str(),
                input.label,
                partial_to_json(&input.since)?,
                partial_to_json(&input.until)?,
                now_ms()
            ],
        )?;
        Ok(Relation { id, input })
    }

    pub fn delete_relation(&self, id: Uuid) -> Result<()> {
        self.conn.execute(
            "UPDATE relation SET deleted=1, updated_at=?2 WHERE id=?1",
            params![id.to_string(), now_ms()],
        )?;
        Ok(())
    }

    fn all_relations(&self) -> Result<Vec<Relation>> {
        let mut stmt = self.conn.prepare(
            "SELECT r.id, r.person_a, r.person_b, r.kind, r.label, r.since, r.until FROM relation r \
             JOIN person a ON a.id = r.person_a AND a.deleted = 0 \
             JOIN person b ON b.id = r.person_b AND b.deleted = 0 WHERE r.deleted = 0",
        )?;
        let rows = stmt.query_map([], |r| {
            let kind: String = r.get(3)?;
            Ok(Relation {
                id: parse_uuid(&r.get::<_, String>(0)?)?,
                input: RelationInput {
                    person_a: parse_uuid(&r.get::<_, String>(1)?)?,
                    person_b: parse_uuid(&r.get::<_, String>(2)?)?,
                    kind: RelationKind::parse(&kind).unwrap_or(RelationKind::Other),
                    label: r.get(4)?,
                    since: partial_from_json(r.get(5)?)?,
                    until: partial_from_json(r.get(6)?)?,
                },
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---------- Occasions ----------

    fn check_owner(&self, owner: Owner) -> Result<()> {
        match owner {
            Owner::Person(id) => self.get_person(id).map(|_| ()),
            Owner::Group(id) => self.get_group(id).map(|_| ()),
        }
    }

    fn validate_occasion(&self, input: &mut OccasionInput) -> Result<()> {
        self.check_owner(input.owner)?;
        input.rule.validate()?;
        input.title = clean(&input.title);
        if input.title.is_empty() {
            return Err(Error::Invalid("an occasion needs a title".into()));
        }
        Ok(())
    }

    pub fn add_occasion(&self, mut input: OccasionInput) -> Result<Occasion> {
        self.validate_occasion(&mut input)?;
        let id = new_id();
        self.conn.execute(
            &format!("INSERT INTO occasion ({OCCASION_COLS}, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)"),
            params![
                id.to_string(),
                input.owner.kind_str(),
                input.owner.id().to_string(),
                input.kind.as_str(),
                input.title,
                serde_json::to_string(&input.rule)?,
                input.start_year,
                input.importance.as_str(),
                now_ms()
            ],
        )?;
        Ok(Occasion { id, input })
    }

    pub fn update_occasion(&self, id: Uuid, mut input: OccasionInput) -> Result<Occasion> {
        self.validate_occasion(&mut input)?;
        let n = self.conn.execute(
            "UPDATE occasion SET owner_kind=?2, owner_id=?3, kind=?4, title=?5, rule=?6, start_year=?7, importance=?8, updated_at=?9 \
             WHERE id=?1 AND deleted=0",
            params![
                id.to_string(),
                input.owner.kind_str(),
                input.owner.id().to_string(),
                input.kind.as_str(),
                input.title,
                serde_json::to_string(&input.rule)?,
                input.start_year,
                input.importance.as_str(),
                now_ms()
            ],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("occasion {id}")));
        }
        Ok(Occasion { id, input })
    }

    pub fn delete_occasion(&self, id: Uuid) -> Result<()> {
        self.conn.execute(
            "UPDATE occasion SET deleted=1, updated_at=?2 WHERE id=?1",
            params![id.to_string(), now_ms()],
        )?;
        Ok(())
    }

    fn occasions_where(
        &self,
        filter: &str,
        args: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<Occasion>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {OCCASION_COLS} FROM occasion WHERE deleted = 0 {filter}"
        ))?;
        let rows = stmt.query_map(args, occasion_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    fn occasion_view(o: Occasion, today: Date, opts: ViewOptions) -> OccasionView {
        let next = o.input.rule.next_on_or_after(today, opts.leap_day);
        OccasionView {
            next_date: next,
            days_until: next.and_then(|n| dates::days_between(today, n).ok()),
            count: match (o.input.start_year, next) {
                (Some(start), Some(n)) => Some(n.year() as i32 - start as i32).filter(|c| *c >= 0),
                _ => None,
            },
            occasion: o,
        }
    }

    // ---------- Gifts ----------

    pub fn add_gift(&self, mut input: GiftInput) -> Result<Gift> {
        self.get_person(input.person_id)?;
        input.text = clean(&input.text);
        input.link = clean(&input.link);
        if input.text.is_empty() {
            return Err(Error::Invalid("a gift idea needs some text".into()));
        }
        let id = new_id();
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO gift (id, person_id, text, link, status, year, created_at, updated_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![id.to_string(), input.person_id.to_string(), input.text, input.link, input.status.as_str(), input.year, now, now],
        )?;
        self.gift(id)
    }

    pub fn update_gift(&self, id: Uuid, mut input: GiftInput) -> Result<Gift> {
        input.text = clean(&input.text);
        input.link = clean(&input.link);
        if input.text.is_empty() {
            return Err(Error::Invalid("a gift idea needs some text".into()));
        }
        let n = self.conn.execute(
            "UPDATE gift SET text=?2, link=?3, status=?4, year=?5, updated_at=?6 WHERE id=?1 AND deleted=0",
            params![id.to_string(), input.text, input.link, input.status.as_str(), input.year, now_ms()],
        )?;
        if n == 0 {
            return Err(Error::NotFound(format!("gift {id}")));
        }
        self.gift(id)
    }

    pub fn delete_gift(&self, id: Uuid) -> Result<()> {
        self.conn.execute(
            "UPDATE gift SET deleted=1, updated_at=?2 WHERE id=?1",
            params![id.to_string(), now_ms()],
        )?;
        Ok(())
    }

    fn gift(&self, id: Uuid) -> Result<Gift> {
        let person: String = self
            .conn
            .query_row(
                "SELECT person_id FROM gift WHERE id=?1 AND deleted=0",
                [id.to_string()],
                |r| r.get(0),
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("gift {id}")))?;
        let person = Uuid::parse_str(&person).map_err(|_| Error::Invalid("bad id".into()))?;
        self.gifts_for(person)?
            .into_iter()
            .find(|g| g.id == id)
            .ok_or_else(|| Error::NotFound(format!("gift {id}")))
    }

    /// Gifts for a person, newest first; `given_before` flags repeats of something already given.
    pub fn gifts_for(&self, person_id: Uuid) -> Result<Vec<Gift>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, text, link, status, year, created_at FROM gift WHERE person_id=?1 AND deleted=0 ORDER BY created_at",
        )?;
        let rows = stmt.query_map([person_id.to_string()], |r| {
            let status: String = r.get(3)?;
            Ok(Gift {
                id: parse_uuid(&r.get::<_, String>(0)?)?,
                input: GiftInput {
                    person_id,
                    text: r.get(1)?,
                    link: r.get(2)?,
                    status: GiftStatus::parse(&status).unwrap_or_default(),
                    year: r.get(4)?,
                },
                given_before: false,
            })
        })?;
        let mut gifts: Vec<Gift> = rows.collect::<rusqlite::Result<_>>()?;
        let mut given: HashSet<String> = HashSet::new();
        for g in gifts.iter_mut() {
            let key = g.input.text.to_lowercase();
            g.given_before = given.contains(&key);
            if g.input.status == GiftStatus::Given {
                given.insert(key);
            }
        }
        gifts.reverse();
        Ok(gifts)
    }

    // ---------- Infobox fields ----------

    /// Replaces all custom infobox fields of a person or group, in the given order.
    pub fn set_fields(
        &self,
        owner: Owner,
        fields: Vec<(String, String)>,
    ) -> Result<Vec<InfoboxField>> {
        self.check_owner(owner)?;
        let now = now_ms();
        let kept: Vec<(String, String)> = fields
            .iter()
            .map(|(k, v)| (clean(k), clean(v)))
            .filter(|(k, _)| !k.is_empty())
            .collect();
        let tx = self.conn.unchecked_transaction()?;
        // Rows are keyed by position, so editing on two devices merges instead of
        // duplicating the list.
        tx.execute(
            "UPDATE infobox_field SET deleted=1, updated_at=?3 WHERE owner_kind=?1 AND owner_id=?2 AND position >= ?4 AND deleted=0",
            params![owner.kind_str(), owner.id().to_string(), now, kept.len() as i64],
        )?;
        for (pos, (key, value)) in kept.iter().enumerate() {
            let id = crate::sync::field_id(owner.kind_str(), owner.id(), pos);
            tx.execute(
                "INSERT INTO infobox_field (id, owner_kind, owner_id, key, value, position, updated_at, deleted) VALUES (?1,?2,?3,?4,?5,?6,?7,0) \
                 ON CONFLICT(id) DO UPDATE SET key = excluded.key, value = excluded.value, updated_at = excluded.updated_at, deleted = 0 \
                 WHERE key IS NOT excluded.key OR value IS NOT excluded.value OR deleted = 1",
                params![id.to_string(), owner.kind_str(), owner.id().to_string(), key, value, pos as i32, now],
            )?;
        }
        tx.commit()?;
        self.fields_for(owner)
    }

    pub fn fields_for(&self, owner: Owner) -> Result<Vec<InfoboxField>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, key, value, position FROM infobox_field WHERE owner_kind=?1 AND owner_id=?2 AND deleted=0 ORDER BY position",
        )?;
        let rows = stmt.query_map(params![owner.kind_str(), owner.id().to_string()], |r| {
            Ok(InfoboxField {
                id: parse_uuid(&r.get::<_, String>(0)?)?,
                owner,
                key: r.get(1)?,
                value: r.get(2)?,
                position: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---------- Pages ----------

    pub fn person_page(&self, id: Uuid, today: Date, opts: ViewOptions) -> Result<PersonPage> {
        let person = self.get_person(id)?;
        let people: HashMap<Uuid, Person> =
            self.all_people()?.into_iter().map(|p| (p.id, p)).collect();
        let name_of = |id: &Uuid| people.get(id).map(|p| p.display_name()).unwrap_or_default();
        let f = &person.fields;

        let alive = !f.is_deceased;
        let age = f
            .birth_date
            .filter(|_| alive)
            .and_then(|b| dates::age_on(b, today, opts.leap_day));
        let age_at_death = match (f.birth_date, f.death_date) {
            (Some(b), Some(d)) if !alive => {
                d.to_date().and_then(|d| dates::age_on(b, d, opts.leap_day))
            }
            _ => None,
        };
        let next_birthday = f.birth_date.filter(|_| alive).and_then(|b| {
            let rule = DateRule::Fixed {
                month: b.month,
                day: b.day,
            };
            let date = rule.next_on_or_after(today, opts.leap_day)?;
            Some(NextBirthday {
                date,
                days_until: dates::days_between(today, date).ok()?,
                turning: b.year.map(|y| date.year() as i32 - y as i32),
            })
        });

        let memberships = self.memberships_by_person()?;
        let groups_by_id: HashMap<Uuid, GroupSummary> =
            self.list_groups()?.into_iter().map(|g| (g.id, g)).collect();
        let mut groups: Vec<GroupRef> = memberships
            .get(&id)
            .into_iter()
            .flatten()
            .filter_map(|(gid, role)| {
                groups_by_id.get(gid).map(|g| GroupRef {
                    id: g.id,
                    name: g.name.clone(),
                    color: g.color.clone(),
                    role: role.clone(),
                })
            })
            .collect();
        groups.sort_by_key(|x| x.name.to_lowercase());

        let mut relations: Vec<RelationView> = self
            .all_relations()?
            .into_iter()
            .filter(|r| r.input.person_a == id || r.input.person_b == id)
            .map(|r| {
                let other = if r.input.person_a == id {
                    r.input.person_b
                } else {
                    r.input.person_a
                };
                let role = match r.input.kind {
                    RelationKind::ParentOf if r.input.person_a == id => "child",
                    RelationKind::ParentOf => "parent",
                    _ => "mutual",
                };
                RelationView {
                    id: r.id,
                    other: PersonRef {
                        id: other,
                        display_name: name_of(&other),
                    },
                    kind: r.input.kind,
                    role: role.into(),
                    label: r.input.label,
                    since: r.input.since,
                    until: r.input.until,
                }
            })
            .collect();
        relations.sort_by_key(|x| x.other.display_name.to_lowercase());

        let mut occasions: Vec<OccasionView> = self
            .occasions_where(
                "AND owner_kind='person' AND owner_id=?1",
                &[&id.to_string()],
            )?
            .into_iter()
            .map(|o| Self::occasion_view(o, today, opts))
            .collect();
        occasions.sort_by_key(|o| o.days_until.unwrap_or(i32::MAX));

        let backlinks = backlinks_to(&person, people.values());

        Ok(PersonPage {
            avatar: self.avatar(Owner::Person(id))?,
            display_name: person.display_name(),
            zodiac: f
                .birth_date
                .and_then(|b| dates::western_zodiac(b.month, b.day)),
            age,
            age_at_death,
            next_birthday,
            groups,
            relations,
            occasions,
            gifts: self.gifts_for(id)?,
            fields: self.fields_for(Owner::Person(id))?,
            backlinks,
            person,
        })
    }

    pub fn group_page(&self, id: Uuid, today: Date, opts: ViewOptions) -> Result<GroupPage> {
        let group = self.get_group(id)?;
        let all = self.list_groups()?;
        let parent = group
            .fields
            .parent_id
            .and_then(|p| all.iter().find(|g| g.id == p).cloned());
        let subgroups = all
            .iter()
            .filter(|g| g.parent_id == Some(id))
            .cloned()
            .collect();

        let mut stmt = self.conn.prepare(&format!(
            "SELECT m.id, m.role, {} FROM membership m JOIN person p ON p.id = m.person_id AND p.deleted = 0 \
             WHERE m.group_id = ?1 AND m.deleted = 0",
            PERSON_COLS.split(", ").map(|c| format!("p.{c}")).collect::<Vec<_>>().join(", ")
        ))?;
        let rows = stmt.query_map([id.to_string()], |r| {
            let membership_id = parse_uuid(&r.get::<_, String>(0)?)?;
            let role: String = r.get(1)?;
            // Person columns start at index 2.
            let p = person_from_row_offset(r, 2)?;
            Ok(MemberView {
                membership_id,
                role,
                is_deceased: p.fields.is_deceased,
                person: PersonRef {
                    id: p.id,
                    display_name: p.display_name(),
                },
            })
        })?;
        let mut members: Vec<MemberView> = rows.collect::<rusqlite::Result<_>>()?;
        members.sort_by_key(|x| x.person.display_name.to_lowercase());

        let mut occasions: Vec<OccasionView> = self
            .occasions_where("AND owner_kind='group' AND owner_id=?1", &[&id.to_string()])?
            .into_iter()
            .map(|o| Self::occasion_view(o, today, opts))
            .collect();
        occasions.sort_by_key(|o| o.days_until.unwrap_or(i32::MAX));

        Ok(GroupPage {
            avatar: self.avatar(Owner::Group(id))?,
            fields: self.fields_for(Owner::Group(id))?,
            group,
            parent,
            subgroups,
            members,
            occasions,
        })
    }

    // ---------- Upcoming ----------

    /// Birthdays and occasions from `today` through `today + days`, soonest first.
    /// Deceased people's birthdays and occasions are skipped, except memorials.
    pub fn upcoming(&self, today: Date, days: i32, opts: ViewOptions) -> Result<Vec<UpcomingItem>> {
        let people: HashMap<Uuid, Person> =
            self.all_people()?.into_iter().map(|p| (p.id, p)).collect();
        let groups: HashMap<Uuid, GroupSummary> =
            self.list_groups()?.into_iter().map(|g| (g.id, g)).collect();
        let mut out = Vec::new();
        let in_window = |d: Date| -> Option<i32> {
            let n = dates::days_between(today, d).ok()?;
            (0..=days).contains(&n).then_some(n)
        };

        for p in people.values() {
            let Some(b) = p.fields.birth_date else {
                continue;
            };
            if p.fields.is_deceased {
                continue;
            }
            let rule = DateRule::Fixed {
                month: b.month,
                day: b.day,
            };
            let Some(date) = rule.next_on_or_after(today, opts.leap_day) else {
                continue;
            };
            let Some(n) = in_window(date) else { continue };
            out.push(UpcomingItem {
                date,
                days_until: n,
                kind: UpcomingKind::Birthday,
                title: "Birthday".into(),
                owner: Owner::Person(p.id),
                owner_name: p.display_name(),
                count: b.year.map(|y| date.year() as i32 - y as i32),
                importance: Importance::Normal,
                occasion_id: None,
            });
        }

        for o in self.occasions_where("", &[])? {
            let owner_name = match o.input.owner {
                Owner::Person(pid) => match people.get(&pid) {
                    Some(p) if p.fields.is_deceased && o.input.kind != OccasionKind::Memorial => {
                        continue;
                    }
                    Some(p) => p.display_name(),
                    None => continue,
                },
                Owner::Group(gid) => match groups.get(&gid) {
                    Some(g) => g.name.clone(),
                    None => continue,
                },
            };
            let Some(date) = o.input.rule.next_on_or_after(today, opts.leap_day) else {
                continue;
            };
            let Some(n) = in_window(date) else { continue };
            out.push(UpcomingItem {
                date,
                days_until: n,
                kind: o.input.kind.into(),
                title: o.input.title.clone(),
                owner: o.input.owner,
                owner_name,
                count: o
                    .input
                    .start_year
                    .map(|s| date.year() as i32 - s as i32)
                    .filter(|c| *c >= 0),
                importance: o.input.importance,
                occasion_id: Some(o.id),
            });
        }

        out.sort_by(|a, b| {
            a.date.cmp(&b.date).then_with(|| {
                a.owner_name
                    .to_lowercase()
                    .cmp(&b.owner_name.to_lowercase())
            })
        });
        Ok(out)
    }

    // ---------- Graph ----------

    pub fn graph(&self) -> Result<GraphData> {
        let me = self.me()?;
        let people = self.all_people()?;
        let memberships = self.memberships_by_person()?;
        let groups: HashMap<Uuid, Group> = {
            let mut stmt = self
                .conn
                .prepare(&format!("SELECT {GROUP_COLS} FROM grp WHERE deleted = 0"))?;
            let rows = stmt.query_map([], group_from_row)?;
            rows.map(|g| g.map(|g| (g.id, g)))
                .collect::<rusqlite::Result<_>>()?
        };
        // A person's colour comes from their highest-priority group.
        let color_for = |pid: &Uuid| -> Option<String> {
            memberships
                .get(pid)?
                .iter()
                .filter_map(|(gid, _)| groups.get(gid))
                .filter(|g| !g.fields.color.is_empty())
                .max_by(|a, b| {
                    a.fields
                        .priority
                        .cmp(&b.fields.priority)
                        .then_with(|| b.fields.name.cmp(&a.fields.name))
                })
                .map(|g| g.fields.color.clone())
        };

        let relations = self.all_relations()?;
        let mut links: Vec<GraphLink> = Vec::new();
        let mut my_link_kind: HashMap<Uuid, (String, bool)> = HashMap::new();
        for r in &relations {
            let ended = r.input.until.is_some();
            let kind = r.input.kind.as_str().to_string();
            if r.input.person_a == me.id || r.input.person_b == me.id {
                let other = if r.input.person_a == me.id {
                    r.input.person_b
                } else {
                    r.input.person_a
                };
                my_link_kind.insert(other, (kind, ended));
            } else {
                links.push(GraphLink {
                    source: r.input.person_a,
                    target: r.input.person_b,
                    kind,
                    ended,
                });
            }
        }
        for p in people.iter().filter(|p| !p.is_me) {
            let (kind, ended) = my_link_kind
                .remove(&p.id)
                .unwrap_or_else(|| ("me".into(), false));
            links.push(GraphLink {
                source: me.id,
                target: p.id,
                kind,
                ended,
            });
        }

        let mut degree: HashMap<Uuid, u32> = HashMap::new();
        for l in &links {
            *degree.entry(l.source).or_default() += 1;
            *degree.entry(l.target).or_default() += 1;
        }
        let nodes = people
            .iter()
            .map(|p| GraphNode {
                id: p.id,
                name: p.display_name(),
                is_me: p.is_me,
                is_deceased: p.fields.is_deceased,
                closeness: p.fields.closeness,
                color: color_for(&p.id),
                degree: degree.get(&p.id).copied().unwrap_or(0),
            })
            .collect();
        Ok(GraphData { nodes, links })
    }
}

fn person_from_row_offset(r: &Row, o: usize) -> rusqlite::Result<Person> {
    let nicknames: String = r.get(o + 6)?;
    Ok(Person {
        id: parse_uuid(&r.get::<_, String>(o)?)?,
        is_me: r.get(o + 1)?,
        fields: PersonFields {
            given_name: r.get(o + 2)?,
            middle_name: r.get(o + 3)?,
            family_name: r.get(o + 4)?,
            native_name: r.get(o + 5)?,
            nicknames: serde_json::from_str(&nicknames).map_err(json_err)?,
            notify_label: r.get(o + 7)?,
            gender: r.get(o + 8)?,
            pronouns: r.get(o + 9)?,
            birth_date: partial_from_cols(r.get(o + 10)?, r.get(o + 11)?, r.get(o + 12)?),
            death_date: partial_from_cols(r.get(o + 13)?, r.get(o + 14)?, r.get(o + 15)?),
            is_deceased: r.get(o + 16)?,
            closeness: r.get(o + 17)?,
            body: r.get(o + 18)?,
        },
        created_at: r.get(o + 19)?,
        updated_at: r.get(o + 20)?,
    })
}

/// People whose page body links to `target` with `[[Name]]` (display name or a nickname).
fn backlinks_to<'a>(target: &Person, people: impl Iterator<Item = &'a Person>) -> Vec<PersonRef> {
    let mut names: Vec<String> = vec![target.display_name().to_lowercase()];
    names.extend(target.fields.nicknames.iter().map(|n| n.to_lowercase()));
    let mut out: Vec<PersonRef> = people
        .filter(|p| p.id != target.id)
        .filter(|p| {
            wiki_links(&p.fields.body)
                .iter()
                .any(|l| names.contains(&l.to_lowercase()))
        })
        .map(|p| PersonRef {
            id: p.id,
            display_name: p.display_name(),
        })
        .collect();
    out.sort_by_key(|x| x.display_name.to_lowercase());
    out
}

/// Targets of `[[Target]]` and `[[Target|shown text]]` links in Markdown.
pub fn wiki_links(body: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        let Some(end) = after.find("]]") else { break };
        let inner = &after[..end];
        if !inner.contains('\n') {
            let target = inner.split('|').next().unwrap_or("").trim();
            if !target.is_empty() {
                out.push(target.to_string());
            }
        }
        rest = &after[end + 2..];
    }
    out
}

// ---------- Settings ----------

/// Every setting override in the vault, read once so many people can be resolved cheaply.
pub struct SettingsSnapshot {
    global: std::collections::BTreeMap<String, serde_json::Value>,
    groups: HashMap<
        Uuid,
        (
            String,
            i32,
            std::collections::BTreeMap<String, serde_json::Value>,
        ),
    >,
    people: HashMap<Uuid, std::collections::BTreeMap<String, serde_json::Value>>,
    memberships: HashMap<Uuid, Vec<Uuid>>,
}

impl SettingsSnapshot {
    pub fn layers(&self, scope: Scope) -> Layers {
        match scope {
            Scope::Global => Layers {
                global: self.global.clone(),
                ..Default::default()
            },
            Scope::Group(id) => Layers {
                global: self.global.clone(),
                groups: self
                    .groups
                    .get(&id)
                    .map(|(name, _, m)| vec![(id, name.clone(), m.clone())])
                    .unwrap_or_default(),
                own: Default::default(),
            },
            Scope::Person(id) => {
                let mut groups: Vec<(
                    i32,
                    Uuid,
                    String,
                    std::collections::BTreeMap<String, serde_json::Value>,
                )> = self
                    .memberships
                    .get(&id)
                    .into_iter()
                    .flatten()
                    .filter_map(|g| {
                        self.groups
                            .get(g)
                            .map(|(name, prio, m)| (*prio, *g, name.clone(), m.clone()))
                    })
                    .collect();
                // Highest priority first, so it is the one named as the source when values tie.
                groups.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2)));
                Layers {
                    global: self.global.clone(),
                    groups: groups
                        .into_iter()
                        .map(|(_, id, name, m)| (id, name, m))
                        .collect(),
                    own: self.people.get(&id).cloned().unwrap_or_default(),
                }
            }
        }
    }

    pub fn resolve(&self, scope: Scope, key: &str) -> Result<Resolved> {
        self.layers(scope).resolve(key)
    }

    pub fn global(&self, key: &str) -> Result<serde_json::Value> {
        Ok(self.resolve(Scope::Global, key)?.value)
    }
}

/// A setting as shown on a settings screen for one scope.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct ScopeSetting {
    pub key: String,
    /// Set at exactly this scope; `None` means inherited.
    pub own: Option<serde_json::Value>,
    pub effective: Resolved,
    /// What would apply if `own` were cleared.
    pub inherited: Resolved,
}

impl Store {
    /// Sets (`Some`) or clears (`None`, i.e. inherit) a setting at a scope.
    pub fn set_setting(
        &self,
        scope: Scope,
        key: &str,
        value: Option<serde_json::Value>,
    ) -> Result<()> {
        let d = settings::def(key)?;
        if !d.allows(&scope) {
            return Err(Error::Invalid(format!(
                "{key} can't be set for a {}",
                scope.kind_str()
            )));
        }
        match scope {
            Scope::Global => {}
            Scope::Group(id) => {
                self.get_group(id)?;
            }
            Scope::Person(id) => {
                self.get_person(id)?;
            }
        }
        let now = now_ms();
        match value {
            Some(v) => {
                let v = d.validate(&v)?;
                self.conn.execute(
                    "INSERT INTO setting_override (id, scope_kind, scope_id, key, value, updated_at, deleted) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0) \
                     ON CONFLICT(scope_kind, scope_id, key) DO UPDATE SET value = excluded.value, \
                     updated_at = excluded.updated_at, deleted = 0",
                    params![
                        crate::sync::setting_id(scope.kind_str(), &scope.id_str(), key).to_string(),
                        scope.kind_str(),
                        scope.id_str(),
                        key,
                        v.to_string(),
                        now
                    ],
                )?;
            }
            None => {
                self.conn.execute(
                    "UPDATE setting_override SET deleted = 1, updated_at = ?4 \
                     WHERE scope_kind = ?1 AND scope_id = ?2 AND key = ?3",
                    params![scope.kind_str(), scope.id_str(), key, now],
                )?;
            }
        }
        Ok(())
    }

    pub fn settings_snapshot(&self) -> Result<SettingsSnapshot> {
        let mut snap = SettingsSnapshot {
            global: Default::default(),
            groups: HashMap::new(),
            people: HashMap::new(),
            memberships: HashMap::new(),
        };
        {
            let mut stmt = self
                .conn
                .prepare("SELECT id, name, priority FROM grp WHERE deleted = 0")?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    parse_uuid(&r.get::<_, String>(0)?)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i32>(2)?,
                ))
            })?;
            for row in rows {
                let (id, name, prio) = row?;
                snap.groups.insert(id, (name, prio, Default::default()));
            }
        }
        for (person, groups) in self.memberships_by_person()? {
            snap.memberships
                .insert(person, groups.into_iter().map(|(g, _)| g).collect());
        }
        let mut stmt = self.conn.prepare(
            "SELECT scope_kind, scope_id, key, value FROM setting_override WHERE deleted = 0",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for row in rows {
            let (kind, id, key, value) = row?;
            let value: serde_json::Value = serde_json::from_str(&value)?;
            // Ignore overrides the registry no longer knows or no longer accepts.
            let Ok(d) = settings::def(&key) else { continue };
            let Ok(value) = d.validate(&value) else {
                continue;
            };
            match kind.as_str() {
                "global" => {
                    snap.global.insert(key, value);
                }
                "group" => {
                    if let Some(g) = Uuid::parse_str(&id)
                        .ok()
                        .and_then(|id| snap.groups.get_mut(&id))
                    {
                        g.2.insert(key, value);
                    }
                }
                "person" => {
                    if let Ok(id) = Uuid::parse_str(&id) {
                        snap.people.entry(id).or_default().insert(key, value);
                    }
                }
                _ => {}
            }
        }
        Ok(snap)
    }

    /// The settings that can be set at `scope`, with what is set there and what applies.
    pub fn scope_settings(&self, scope: Scope) -> Result<Vec<ScopeSetting>> {
        let snap = self.settings_snapshot()?;
        let layers = snap.layers(scope);
        settings::REGISTRY
            .iter()
            .filter(|d| d.allows(&scope))
            .map(|d| {
                let own = match scope {
                    Scope::Global => layers.global.get(d.key).cloned(),
                    Scope::Group(_) => layers.groups.first().and_then(|g| g.2.get(d.key).cloned()),
                    Scope::Person(_) => layers.own.get(d.key).cloned(),
                };
                // The same layers minus this scope's own value.
                let mut parent = snap.layers(scope);
                match scope {
                    Scope::Global => {
                        parent.global.remove(d.key);
                    }
                    Scope::Group(_) => parent.groups.clear(),
                    Scope::Person(_) => {
                        parent.own.remove(d.key);
                    }
                }
                Ok(ScopeSetting {
                    key: d.key.into(),
                    own,
                    inherited: parent.resolve(d.key)?,
                    effective: layers.resolve(d.key)?,
                })
            })
            .collect()
    }

    /// View options taken from the global settings.
    pub fn view_options(&self) -> Result<ViewOptions> {
        let snap = self.settings_snapshot()?;
        Ok(ViewOptions {
            leap_day: match snap.global(settings::keys::LEAP_DAY)?.as_str() {
                Some("mar1") => LeapDayRule::Mar1,
                _ => LeapDayRule::Feb28,
            },
        })
    }
}

// ---------- Photos ----------

const MEDIA_COLS: &str =
    "id, owner_kind, owner_id, mime, width, height, bytes, caption, created_at";

fn media_from_row(r: &Row) -> rusqlite::Result<Media> {
    let kind: String = r.get(1)?;
    let owner_id = parse_uuid(&r.get::<_, String>(2)?)?;
    Ok(Media {
        id: parse_uuid(&r.get::<_, String>(0)?)?,
        owner: if kind == "group" {
            Owner::Group(owner_id)
        } else {
            Owner::Person(owner_id)
        },
        mime: r.get(3)?,
        width: r.get(4)?,
        height: r.get(5)?,
        bytes: r.get::<_, i64>(6)? as u64,
        caption: r.get(7)?,
        created_at: r.get(8)?,
    })
}

fn media_aad(id: Uuid, thumb: bool) -> Vec<u8> {
    format!(
        "human-wiki/media/{id}/{}",
        if thumb { "thumb" } else { "full" }
    )
    .into_bytes()
}

impl Store {
    /// The random key photos are encrypted with, created on first use and kept in the
    /// (encrypted) database.
    fn media_key(&self) -> Result<&SecretKey> {
        if let Some(k) = self.media_key.get() {
            return Ok(k);
        }
        let hex: Option<String> = self
            .conn
            .query_row("SELECT value FROM meta WHERE key = 'media_key'", [], |r| {
                r.get(0)
            })
            .optional()?;
        let key = match hex {
            Some(h) => {
                let mut bytes = [0u8; crate::crypto::KEY_LEN];
                for (i, b) in bytes.iter_mut().enumerate() {
                    *b = u8::from_str_radix(h.get(i * 2..i * 2 + 2).ok_or(Error::Crypto)?, 16)
                        .map_err(|_| Error::Crypto)?;
                }
                SecretKey::from_bytes(bytes)
            }
            None => {
                let k = SecretKey::random()?;
                self.conn.execute(
                    "INSERT INTO meta (key, value) VALUES ('media_key', ?1)",
                    [k.to_hex().as_str()],
                )?;
                k
            }
        };
        Ok(self.media_key.get_or_init(|| key))
    }

    pub(crate) fn write_media_files(&self, id: Uuid, full: &[u8], thumb: &[u8]) -> Result<()> {
        let key = self.media_key()?;
        std::fs::create_dir_all(&self.media_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&self.media_dir, std::fs::Permissions::from_mode(0o700))?;
        }
        std::fs::write(
            self.media_path(id, false),
            media::seal_bytes(key, full, &media_aad(id, false))?,
        )?;
        std::fs::write(
            self.media_path(id, true),
            media::seal_bytes(key, thumb, &media_aad(id, true))?,
        )?;
        Ok(())
    }

    pub(crate) fn media_files_present(&self, id: Uuid) -> bool {
        self.media_path(id, false).exists() && self.media_path(id, true).exists()
    }

    pub(crate) fn remove_media_files(&self, id: Uuid) {
        for thumb in [false, true] {
            let _ = std::fs::remove_file(self.media_path(id, thumb));
        }
    }

    fn media_path(&self, id: Uuid, thumb: bool) -> std::path::PathBuf {
        self.media_dir
            .join(format!("{id}.{}", if thumb { "thumb" } else { "full" }))
    }

    /// Adds a photo to a person or group. The original is never stored: only a
    /// re-encoded copy without camera metadata, encrypted.
    pub fn add_media(&self, owner: Owner, bytes: &[u8], caption: &str) -> Result<Media> {
        self.check_owner(owner)?;
        let processed = media::process_image(bytes)?;
        let id = new_id();
        self.write_media_files(id, &processed.full, &processed.thumb)?;
        let digest = {
            use sha2::Digest;
            sha2::Sha256::digest(&processed.full)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect::<String>()
        };
        let now = now_ms();
        self.conn.execute(
            "INSERT INTO media (id, owner_kind, owner_id, mime, width, height, bytes, sha256, caption, created_at, updated_at) \
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            params![
                id.to_string(),
                owner.kind_str(),
                owner.id().to_string(),
                processed.mime,
                processed.width,
                processed.height,
                processed.full.len() as i64,
                digest,
                clean(caption),
                now,
                now
            ],
        )?;
        self.get_media(id)
    }

    pub fn get_media(&self, id: Uuid) -> Result<Media> {
        self.conn
            .query_row(
                &format!("SELECT {MEDIA_COLS} FROM media WHERE id = ?1 AND deleted = 0"),
                [id.to_string()],
                media_from_row,
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("photo {id}")))
    }

    /// Photos of a person or group, oldest first.
    pub fn list_media(&self, owner: Owner) -> Result<Vec<Media>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {MEDIA_COLS} FROM media WHERE owner_kind = ?1 AND owner_id = ?2 AND deleted = 0 ORDER BY created_at"
        ))?;
        let rows = stmt.query_map(
            params![owner.kind_str(), owner.id().to_string()],
            media_from_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Decrypts a photo (or its thumbnail) into memory. Returns its MIME type and bytes.
    pub fn read_media(
        &self,
        id: Uuid,
        thumb: bool,
    ) -> Result<(String, zeroize::Zeroizing<Vec<u8>>)> {
        let m = self.get_media(id)?;
        let sealed = std::fs::read(self.media_path(id, thumb))?;
        let plain = media::open_bytes(self.media_key()?, &sealed, &media_aad(id, thumb))?;
        let mime = if thumb && m.mime == "image/png" {
            "image/png"
        } else if thumb {
            "image/jpeg"
        } else {
            &m.mime
        };
        Ok((mime.to_string(), plain))
    }

    pub fn set_media_caption(&self, id: Uuid, caption: &str) -> Result<Media> {
        self.get_media(id)?;
        self.conn.execute(
            "UPDATE media SET caption = ?2, updated_at = ?3 WHERE id = ?1",
            params![id.to_string(), clean(caption), now_ms()],
        )?;
        self.get_media(id)
    }

    /// Removes a photo: its files are deleted, the record becomes a tombstone, and it
    /// stops being anyone's portrait.
    pub fn delete_media(&self, id: Uuid) -> Result<()> {
        self.get_media(id)?;
        self.tombstone_media("id = ?1", &id.to_string())
    }

    fn tombstone_media(&self, filter: &str, arg: &str) -> Result<()> {
        let ids: Vec<String> = {
            let mut stmt = self.conn.prepare(&format!(
                "SELECT id FROM media WHERE deleted = 0 AND {filter}"
            ))?;
            let rows = stmt.query_map([arg], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let now = now_ms();
        for id in ids {
            if let Ok(uuid) = Uuid::parse_str(&id) {
                self.remove_media_files(uuid);
            }
            self.conn.execute(
                "UPDATE media SET deleted = 1, updated_at = ?2 WHERE id = ?1",
                params![id, now],
            )?;
            self.conn.execute(
                "UPDATE person SET avatar_media_id = NULL, updated_at = ?2 WHERE avatar_media_id = ?1",
                params![id, now],
            )?;
            self.conn.execute(
                "UPDATE grp SET avatar_media_id = NULL, updated_at = ?2 WHERE avatar_media_id = ?1",
                params![id, now],
            )?;
        }
        Ok(())
    }

    /// Uses one of the owner's photos as their portrait, or clears it with `None`.
    pub fn set_avatar(&self, owner: Owner, media: Option<Uuid>) -> Result<()> {
        self.check_owner(owner)?;
        if let Some(m) = media
            && self.get_media(m)?.owner != owner
        {
            return Err(Error::Invalid(
                "the portrait must be one of their own photos".into(),
            ));
        }
        let table = match owner {
            Owner::Person(_) => "person",
            Owner::Group(_) => "grp",
        };
        self.conn.execute(
            &format!("UPDATE {table} SET avatar_media_id = ?2, updated_at = ?3 WHERE id = ?1"),
            params![
                owner.id().to_string(),
                media.map(|m| m.to_string()),
                now_ms()
            ],
        )?;
        Ok(())
    }

    pub fn avatar(&self, owner: Owner) -> Result<Option<Uuid>> {
        let table = match owner {
            Owner::Person(_) => "person",
            Owner::Group(_) => "grp",
        };
        let v: Option<String> = self.conn.query_row(
            &format!("SELECT avatar_media_id FROM {table} WHERE id = ?1"),
            [owner.id().to_string()],
            |r| r.get(0),
        )?;
        Ok(v.and_then(|s| Uuid::parse_str(&s).ok()))
    }

    /// Photos owned by deleted people or groups, removed from disk.
    pub(crate) fn remove_owner_media(&self, owner: Owner) -> Result<()> {
        self.tombstone_media(
            &format!("owner_kind = '{}' AND owner_id = ?1", owner.kind_str()),
            &owner.id().to_string(),
        )
    }
}
