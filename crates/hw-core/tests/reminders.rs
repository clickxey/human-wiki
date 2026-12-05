use hw_core::settings::keys;
use hw_core::*;
use jiff::civil::date;
use serde_json::json;

fn new_vault() -> (tempfile::TempDir, VaultDir, Store) {
    let t = tempfile::tempdir().unwrap();
    let dir = VaultDir::new(t.path().join("v"));
    let (store, _) = dir
        .create("test passphrase", KdfParams::INSECURE_FOR_TESTS)
        .unwrap();
    (t, dir, store)
}

fn person(
    s: &Store,
    given: &str,
    family: &str,
    closeness: u8,
    birth: (Option<i16>, i8, i8),
) -> Person {
    s.create_person(PersonFields {
        given_name: given.into(),
        family_name: family.into(),
        closeness,
        birth_date: Some(PartialDate {
            year: birth.0,
            month: birth.1,
            day: birth.2,
        }),
        ..Default::default()
    })
    .unwrap()
}

const TODAY: jiff::civil::Date = date(2026, 11, 30);

#[test]
fn defaults_reveal_nothing_and_close_people_get_a_week_ahead() {
    let (_t, dir, s) = new_vault();
    person(&s, "Anna", "Petrova", 80, (Some(2000), 12, 20));
    person(&s, "Bob", "Stone", 20, (None, 12, 21));
    let idx = s.build_reminder_index(TODAY).unwrap();
    assert_eq!(idx.digest_time, "09:00");

    let anna: Vec<_> = idx
        .entries
        .iter()
        .filter(|e| e.event_date == date(2026, 12, 20))
        .collect();
    let mut days: Vec<i32> = anna.iter().map(|e| e.days_before).collect();
    days.sort();
    assert_eq!(days, vec![0, 7]);
    assert!(
        anna.iter()
            .all(|e| e.label.is_none() && e.count.is_none() && e.title.is_none())
    );
    let bob: Vec<_> = idx
        .entries
        .iter()
        .filter(|e| e.event_date == date(2026, 12, 21))
        .collect();
    assert_eq!(bob.len(), 1, "less close people only on the day");

    // The file written to disk must not contain any name.
    dir.write_reminders(&idx).unwrap();
    let raw = std::fs::read_to_string(dir.path().join("reminders.json")).unwrap();
    for name in ["Anna", "Petrova", "Bob", "Stone"] {
        assert!(!raw.contains(name), "{name} leaked into the reminder index");
    }
    assert_eq!(dir.read_reminders().unwrap().unwrap(), idx);
}

#[test]
fn levels_control_what_is_shown() {
    let (_t, _dir, s) = new_vault();
    let p = person(&s, "Anna", "Petrova", 20, (Some(2000), 12, 20));
    let only = |s: &Store| {
        let idx = s.build_reminder_index(TODAY).unwrap();
        idx.entries
            .into_iter()
            .find(|e| e.event_date == date(2026, 12, 20))
    };

    // Default "label" with a label set shows the label only.
    let mut f = p.fields.clone();
    f.notify_label = "A.".into();
    s.update_person(p.id, f).unwrap();
    let e = only(&s).unwrap();
    assert_eq!((e.label.as_deref(), e.count), (Some("A."), None));

    s.set_setting(
        Scope::Person(p.id),
        keys::LOCKED_LEVEL,
        Some(json!("initials")),
    )
    .unwrap();
    assert_eq!(only(&s).unwrap().label.as_deref(), Some("A.P."));

    s.set_setting(Scope::Global, keys::LOCKED_LEVEL, Some(json!("full")))
        .unwrap();
    s.set_setting(Scope::Person(p.id), keys::LOCKED_LEVEL, None)
        .unwrap();
    let e = only(&s).unwrap();
    assert_eq!(
        (e.label.as_deref(), e.count),
        (Some("Anna Petrova"), Some(26))
    );

    s.set_setting(Scope::Person(p.id), keys::LOCKED_LEVEL, Some(json!("off")))
        .unwrap();
    assert!(only(&s).is_none());
}

#[test]
fn mute_importance_and_advance_overrides() {
    let (_t, _dir, s) = new_vault();
    let p = person(&s, "Anna", "Petrova", 100, (None, 12, 20));
    let family = s
        .create_group(GroupFields {
            name: "Family".into(),
            ..Default::default()
        })
        .unwrap();
    let gym = s
        .create_group(GroupFields {
            name: "Gym".into(),
            ..Default::default()
        })
        .unwrap();
    s.set_membership(p.id, family.id, "").unwrap();
    s.set_membership(p.id, gym.id, "").unwrap();
    let count = |s: &Store| s.build_reminder_index(TODAY).unwrap().entries.len();
    assert_eq!(count(&s), 2);

    s.set_setting(Scope::Group(gym.id), keys::MUTED, Some(json!(true)))
        .unwrap();
    assert_eq!(count(&s), 2, "one muted group can't silence someone");
    s.set_setting(Scope::Group(family.id), keys::MUTED, Some(json!(true)))
        .unwrap();
    assert_eq!(count(&s), 0);
    s.set_setting(Scope::Person(p.id), keys::MUTED, Some(json!(false)))
        .unwrap();
    assert_eq!(count(&s), 2, "the person's own setting wins");

    s.set_setting(Scope::Person(p.id), keys::ADVANCE_DAYS, Some(json!([3, 1])))
        .unwrap();
    let mut days: Vec<i32> = s
        .build_reminder_index(TODAY)
        .unwrap()
        .entries
        .iter()
        .map(|e| e.days_before)
        .collect();
    days.sort();
    assert_eq!(
        days,
        vec![0, 1, 3],
        "a specific list replaces the closeness-based default"
    );

    s.set_setting(
        Scope::Group(family.id),
        keys::BIRTHDAY_IMPORTANCE,
        Some(json!("high")),
    )
    .unwrap();
    assert!(
        s.build_reminder_index(TODAY)
            .unwrap()
            .entries
            .iter()
            .all(|e| e.importance == Importance::High)
    );
    s.set_setting(
        Scope::Person(p.id),
        keys::BIRTHDAY_IMPORTANCE,
        Some(json!("low")),
    )
    .unwrap();
    assert_eq!(count(&s), 0, "low importance only shows in Upcoming");
}

#[test]
fn group_occasions_and_deceased_people() {
    let (_t, _dir, s) = new_vault();
    let g = s
        .create_group(GroupFields {
            name: "Family".into(),
            ..Default::default()
        })
        .unwrap();
    s.add_occasion(OccasionInput {
        owner: Owner::Group(g.id),
        kind: OccasionKind::Holiday,
        title: "Reunion".into(),
        rule: DateRule::Fixed { month: 12, day: 26 },
        start_year: Some(2016),
        importance: Importance::High,
    })
    .unwrap();
    let e = &s.build_reminder_index(TODAY).unwrap().entries[0];
    assert_eq!(
        (e.label.as_deref(), e.title.as_deref(), e.count),
        (Some("Family"), None, None)
    );
    assert_eq!(e.importance, Importance::High);

    s.set_setting(Scope::Group(g.id), keys::LOCKED_LEVEL, Some(json!("full")))
        .unwrap();
    let e = &s.build_reminder_index(TODAY).unwrap().entries[0];
    assert_eq!((e.title.as_deref(), e.count), (Some("Reunion"), Some(10)));

    let p = person(&s, "Grandpa", "Old", 100, (Some(1940), 12, 10));
    let mut f = p.fields.clone();
    f.is_deceased = true;
    s.update_person(p.id, f).unwrap();
    assert_eq!(s.build_reminder_index(TODAY).unwrap().entries.len(), 1);
}

#[test]
fn settings_screens_report_sources() {
    let (_t, _dir, s) = new_vault();
    let p = person(&s, "Anna", "Petrova", 20, (None, 1, 1));
    let g = s
        .create_group(GroupFields {
            name: "Work".into(),
            priority: 3,
            ..Default::default()
        })
        .unwrap();
    s.set_membership(p.id, g.id, "").unwrap();
    s.set_setting(
        Scope::Group(g.id),
        keys::LOCKED_LEVEL,
        Some(json!("generic")),
    )
    .unwrap();

    let person_view = s.scope_settings(Scope::Person(p.id)).unwrap();
    let lvl = person_view
        .iter()
        .find(|x| x.key == keys::LOCKED_LEVEL)
        .unwrap();
    assert_eq!(lvl.own, None);
    assert_eq!(lvl.inherited, lvl.effective);
    assert_eq!(
        lvl.effective.source,
        Source::Group {
            id: g.id,
            name: "Work".into()
        }
    );
    assert!(
        person_view.iter().all(|x| x.key != keys::DIGEST_TIME),
        "global-only settings aren't offered per person"
    );

    s.set_setting(Scope::Person(p.id), keys::LOCKED_LEVEL, Some(json!("full")))
        .unwrap();
    let lvl = s
        .scope_settings(Scope::Person(p.id))
        .unwrap()
        .into_iter()
        .find(|x| x.key == keys::LOCKED_LEVEL)
        .unwrap();
    assert_eq!(lvl.effective.value, json!("full"));
    assert_eq!(
        lvl.inherited.value,
        json!("generic"),
        "what it would fall back to"
    );

    let global = s.scope_settings(Scope::Global).unwrap();
    assert!(
        global
            .iter()
            .any(|x| x.key == keys::DIGEST_TIME && x.effective.source == Source::Default)
    );

    assert!(
        s.set_setting(Scope::Person(p.id), keys::DIGEST_TIME, Some(json!("08:00")))
            .is_err()
    );
    assert!(
        s.set_setting(Scope::Global, keys::LOCKED_LEVEL, Some(json!("loud")))
            .is_err()
    );
    s.set_setting(Scope::Global, keys::LEAP_DAY, Some(json!("mar1")))
        .unwrap();
    assert_eq!(s.view_options().unwrap().leap_day, LeapDayRule::Mar1);
}
