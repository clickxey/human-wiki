use hw_core::*;
use jiff::civil::date;

fn new_store() -> (tempfile::TempDir, Store) {
    let t = tempfile::tempdir().unwrap();
    let (store, _) = VaultDir::new(t.path().join("v"))
        .create("test passphrase", KdfParams::INSECURE_FOR_TESTS)
        .unwrap();
    (t, store)
}

fn person(store: &Store, given: &str, birth: Option<PartialDate>, closeness: u8) -> Person {
    store
        .create_person(PersonFields {
            given_name: given.into(),
            birth_date: birth,
            closeness,
            ..Default::default()
        })
        .unwrap()
}

const OPTS: ViewOptions = ViewOptions {
    leap_day: LeapDayRule::Feb28,
};

#[test]
fn me_exists_and_cannot_be_deleted() {
    let (_t, s) = new_store();
    let me = s.me().unwrap();
    assert!(me.is_me);
    assert_eq!(me.display_name(), "Me");
    assert_eq!(s.me().unwrap().id, me.id, "me() must not create duplicates");
    assert!(s.delete_person(me.id).is_err());
}

#[test]
fn person_validation_and_update() {
    let (_t, s) = new_store();
    assert!(
        s.create_person(PersonFields::default()).is_err(),
        "nameless person rejected"
    );
    let bad_date = PersonFields {
        given_name: "X".into(),
        birth_date: Some(PartialDate {
            year: Some(2023),
            month: 2,
            day: 29,
        }),
        ..Default::default()
    };
    assert!(s.create_person(bad_date).is_err());

    let p = person(&s, "  Anna  ", None, 250);
    assert_eq!(p.fields.given_name, "Anna");
    assert_eq!(p.fields.closeness, 100, "closeness is clamped to 0–100");

    let mut f = p.fields.clone();
    f.family_name = "Petrova".into();
    f.death_date = Some(PartialDate {
        year: Some(2025),
        month: 1,
        day: 2,
    });
    let p = s.update_person(p.id, f).unwrap();
    assert_eq!(p.display_name(), "Anna Petrova");
    assert!(
        p.fields.is_deceased,
        "a death date marks the person deceased"
    );
}

#[test]
fn person_page_ages_zodiac_and_next_birthday() {
    let (_t, s) = new_store();
    let p = person(
        &s,
        "Anna",
        Some(PartialDate {
            year: Some(2000),
            month: 12,
            day: 5,
        }),
        80,
    );
    let page = s.person_page(p.id, date(2026, 11, 30), OPTS).unwrap();
    assert_eq!(page.age, Some(25));
    assert_eq!(page.zodiac, Some(Zodiac::Sagittarius));
    let nb = page.next_birthday.unwrap();
    assert_eq!(nb.date, date(2026, 12, 5));
    assert_eq!(nb.days_until, 5);
    assert_eq!(nb.turning, Some(26));
}

#[test]
fn deceased_people_get_no_birthday_reminders_but_keep_memorials() {
    let (_t, s) = new_store();
    let p = person(
        &s,
        "Grandpa",
        Some(PartialDate {
            year: Some(1940),
            month: 12,
            day: 3,
        }),
        100,
    );
    s.add_occasion(OccasionInput {
        owner: Owner::Person(p.id),
        kind: OccasionKind::Memorial,
        title: "Remembrance".into(),
        rule: DateRule::Fixed { month: 12, day: 10 },
        start_year: Some(2024),
        importance: Importance::Normal,
    })
    .unwrap();
    s.add_occasion(OccasionInput {
        owner: Owner::Person(p.id),
        kind: OccasionKind::NameDay,
        title: "Name day".into(),
        rule: DateRule::Fixed { month: 12, day: 6 },
        start_year: None,
        importance: Importance::Normal,
    })
    .unwrap();
    let today = date(2026, 11, 30);
    assert_eq!(s.upcoming(today, 30, OPTS).unwrap().len(), 3);

    let mut f = s.get_person(p.id).unwrap().fields;
    f.is_deceased = true;
    s.update_person(p.id, f).unwrap();
    let items = s.upcoming(today, 30, OPTS).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, UpcomingKind::Memorial);
    assert_eq!(items[0].count, Some(2));

    let page = s.person_page(p.id, today, OPTS).unwrap();
    assert_eq!(page.age, None);
    assert!(page.next_birthday.is_none());
}

#[test]
fn group_occasions_appear_once_and_groups_nest() {
    let (_t, s) = new_store();
    let family = s
        .create_group(GroupFields {
            name: "Family".into(),
            color: "#e66".into(),
            priority: 10,
            ..Default::default()
        })
        .unwrap();
    let cousins = s
        .create_group(GroupFields {
            name: "Cousins".into(),
            parent_id: Some(family.id),
            ..Default::default()
        })
        .unwrap();
    for name in ["A", "B", "C"] {
        let p = person(&s, name, None, 60);
        s.set_membership(p.id, family.id, "").unwrap();
    }
    s.add_occasion(OccasionInput {
        owner: Owner::Group(family.id),
        kind: OccasionKind::Holiday,
        title: "Family reunion".into(),
        rule: DateRule::NthWeekday {
            month: 12,
            weekday: 5,
            nth: 2,
        },
        start_year: Some(2015),
        importance: Importance::High,
    })
    .unwrap();
    let items = s.upcoming(date(2026, 11, 30), 30, OPTS).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].date, date(2026, 12, 12));
    assert_eq!(items[0].owner_name, "Family");

    let page = s.group_page(family.id, date(2026, 11, 30), OPTS).unwrap();
    assert_eq!(page.members.len(), 3);
    assert_eq!(page.subgroups.len(), 1);
    assert_eq!(page.occasions[0].count, Some(11));

    // A group can't become its own ancestor.
    let mut f = family.fields.clone();
    f.parent_id = Some(cousins.id);
    assert!(s.update_group(family.id, f).is_err());

    // Deleting the parent moves the subgroup up.
    s.delete_group(family.id).unwrap();
    assert_eq!(s.get_group(cousins.id).unwrap().fields.parent_id, None);
    assert!(s.upcoming(date(2026, 11, 30), 30, OPTS).unwrap().is_empty());
}

#[test]
fn memberships_are_idempotent() {
    let (_t, s) = new_store();
    let g = s
        .create_group(GroupFields {
            name: "Work".into(),
            ..Default::default()
        })
        .unwrap();
    let p = person(&s, "Bob", None, 40);
    let m1 = s.set_membership(p.id, g.id, "").unwrap();
    let m2 = s.set_membership(p.id, g.id, "Team lead").unwrap();
    assert_eq!(m1.id, m2.id);
    let page = s.person_page(p.id, date(2026, 1, 1), OPTS).unwrap();
    assert_eq!(page.groups.len(), 1);
    assert_eq!(page.groups[0].role, "Team lead");
    s.remove_membership(p.id, g.id).unwrap();
    assert!(
        s.person_page(p.id, date(2026, 1, 1), OPTS)
            .unwrap()
            .groups
            .is_empty()
    );
    assert_eq!(s.list_groups().unwrap()[0].member_count, 0);
}

#[test]
fn relations_roles_and_graph() {
    let (_t, s) = new_store();
    let me = s.me().unwrap();
    let mom = person(&s, "Mom", None, 100);
    let sis = person(&s, "Sis", None, 100);
    let ex = person(&s, "Ex", None, 20);
    s.add_relation(RelationInput {
        person_a: mom.id,
        person_b: me.id,
        kind: RelationKind::ParentOf,
        label: "".into(),
        since: None,
        until: None,
    })
    .unwrap();
    s.add_relation(RelationInput {
        person_a: mom.id,
        person_b: sis.id,
        kind: RelationKind::ParentOf,
        label: "".into(),
        since: None,
        until: None,
    })
    .unwrap();
    s.add_relation(RelationInput {
        person_a: me.id,
        person_b: ex.id,
        kind: RelationKind::Partner,
        label: "".into(),
        since: None,
        until: Some(PartialDate {
            year: Some(2024),
            month: 5,
            day: 1,
        }),
    })
    .unwrap();
    assert!(
        s.add_relation(RelationInput {
            person_a: me.id,
            person_b: me.id,
            kind: RelationKind::Friend,
            label: "".into(),
            since: None,
            until: None
        })
        .is_err()
    );

    let page = s.person_page(sis.id, date(2026, 1, 1), OPTS).unwrap();
    assert_eq!(page.relations.len(), 1);
    assert_eq!(page.relations[0].role, "parent");
    let page = s.person_page(mom.id, date(2026, 1, 1), OPTS).unwrap();
    assert!(page.relations.iter().all(|r| r.role == "child"));

    let g = s.graph().unwrap();
    assert_eq!(g.nodes.len(), 4);
    // me→mom (parent_of), me→sis (me), me→ex (partner, ended), mom→sis
    assert_eq!(g.links.len(), 4);
    let to_ex = g.links.iter().find(|l| l.target == ex.id).unwrap();
    assert_eq!(to_ex.kind, "partner");
    assert!(to_ex.ended);
    assert!(
        g.links
            .iter()
            .any(|l| l.source == mom.id && l.target == sis.id)
    );
    let me_node = g.nodes.iter().find(|n| n.is_me).unwrap();
    assert_eq!(me_node.degree, 3);
}

#[test]
fn deleting_a_person_cleans_up() {
    let (_t, s) = new_store();
    let me = s.me().unwrap();
    let p = person(
        &s,
        "Temp",
        Some(PartialDate {
            year: None,
            month: 12,
            day: 1,
        }),
        20,
    );
    let g = s
        .create_group(GroupFields {
            name: "G".into(),
            ..Default::default()
        })
        .unwrap();
    s.set_membership(p.id, g.id, "").unwrap();
    s.add_relation(RelationInput {
        person_a: me.id,
        person_b: p.id,
        kind: RelationKind::Friend,
        label: "".into(),
        since: None,
        until: None,
    })
    .unwrap();
    s.add_gift(GiftInput {
        person_id: p.id,
        text: "Book".into(),
        link: "".into(),
        status: GiftStatus::Idea,
        year: None,
    })
    .unwrap();
    s.delete_person(p.id).unwrap();
    assert!(s.get_person(p.id).is_err());
    assert_eq!(s.list_people().unwrap().len(), 1);
    assert_eq!(s.graph().unwrap().links.len(), 0);
    assert!(s.upcoming(date(2026, 11, 30), 30, OPTS).unwrap().is_empty());
    assert_eq!(s.list_groups().unwrap()[0].member_count, 0);
}

#[test]
fn gifts_flag_repeats() {
    let (_t, s) = new_store();
    let p = person(&s, "Anna", None, 60);
    let first = s
        .add_gift(GiftInput {
            person_id: p.id,
            text: "Scarf".into(),
            link: "".into(),
            status: GiftStatus::Given,
            year: Some(2024),
        })
        .unwrap();
    assert!(!first.given_before);
    let again = s
        .add_gift(GiftInput {
            person_id: p.id,
            text: "scarf".into(),
            link: "".into(),
            status: GiftStatus::Idea,
            year: None,
        })
        .unwrap();
    assert!(again.given_before);
    assert!(
        s.add_gift(GiftInput {
            person_id: p.id,
            text: "  ".into(),
            link: "".into(),
            status: GiftStatus::Idea,
            year: None
        })
        .is_err()
    );
}

#[test]
fn wiki_links_and_backlinks() {
    assert_eq!(
        wiki_links("Met [[Anna Petrova]] and [[Bob|Bobby]], not [[\n]] or [[ ]]"),
        vec!["Anna Petrova", "Bob"]
    );
    let (_t, s) = new_store();
    let anna = s
        .create_person(PersonFields {
            given_name: "Anna".into(),
            family_name: "Petrova".into(),
            nicknames: vec!["Annie".into()],
            ..Default::default()
        })
        .unwrap();
    let mut f = PersonFields {
        given_name: "Bob".into(),
        body: "Introduced by [[annie]].".into(),
        ..Default::default()
    };
    s.create_person(f.clone()).unwrap();
    f.given_name = "Carl".into();
    f.body = "Nothing here".into();
    s.create_person(f).unwrap();
    let page = s.person_page(anna.id, date(2026, 1, 1), OPTS).unwrap();
    assert_eq!(page.backlinks.len(), 1);
    assert_eq!(page.backlinks[0].display_name, "Bob");
}

#[test]
fn infobox_fields_replace_in_order() {
    let (_t, s) = new_store();
    let p = person(&s, "Anna", None, 60);
    s.set_fields(
        Owner::Person(p.id),
        vec![
            ("Hometown".into(), "Springfield".into()),
            ("Shoe size".into(), "38".into()),
        ],
    )
    .unwrap();
    let f = s
        .set_fields(
            Owner::Person(p.id),
            vec![
                ("Shoe size".into(), "39".into()),
                ("".into(), "ignored".into()),
            ],
        )
        .unwrap();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].value, "39");
}
