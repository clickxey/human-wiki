//! The UI (ui/src/lib/types.ts) and this crate exchange JSON. These tests pin the
//! shapes on both sides so a rename on one side fails here instead of at runtime.

use hw_core::*;
use serde_json::{Value, json};

fn keys(v: &Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

#[test]
fn ui_payloads_deserialize() {
    // Exactly what the UI sends for a new person (emptyPerson() plus a birthday).
    let person: PersonFields = serde_json::from_value(json!({
        "given_name": "Anna", "middle_name": "", "family_name": "", "native_name": "",
        "nicknames": ["Annie"], "notify_label": "", "gender": "", "pronouns": "",
        "birth_date": { "year": null, "month": 3, "day": 12 }, "death_date": null,
        "is_deceased": false, "closeness": 60, "body": ""
    }))
    .unwrap();
    assert_eq!(person.birth_date.unwrap().year, None);

    let id = "6f1c2c8e-8a0e-4f4b-9b7e-2a2f1d7c9e11";
    let occ: OccasionInput = serde_json::from_value(json!({
        "owner": { "kind": "group", "id": id }, "kind": "name_day", "title": "Name day",
        "rule": { "type": "nth_weekday", "month": 5, "weekday": 6, "nth": -1 },
        "start_year": null, "importance": "high"
    }))
    .unwrap();
    assert!(matches!(occ.owner, Owner::Group(_)));
    assert!(matches!(occ.rule, DateRule::NthWeekday { nth: -1, .. }));

    let rel: RelationInput = serde_json::from_value(json!({
        "person_a": id, "person_b": id, "kind": "parent_of", "label": "",
        "since": null, "until": { "year": 2024, "month": 5, "day": 1 }
    }))
    .unwrap();
    assert_eq!(rel.kind, RelationKind::ParentOf);

    let gift: GiftInput = serde_json::from_value(json!({
        "person_id": id, "text": "Book", "link": "", "status": "given", "year": 2025
    }))
    .unwrap();
    assert_eq!(gift.status, GiftStatus::Given);

    let group: GroupFields = serde_json::from_value(json!({
        "name": "Family", "color": "#b4507d", "icon": "", "parent_id": null,
        "closeness_default": 20, "priority": 0, "body": ""
    }))
    .unwrap();
    assert_eq!(group.name, "Family");
}

#[test]
fn views_have_the_fields_the_ui_reads() {
    let t = tempfile::tempdir().unwrap();
    let (s, _) = VaultDir::new(t.path().join("v"))
        .create("test passphrase", KdfParams::INSECURE_FOR_TESTS)
        .unwrap();
    let p = s
        .create_person(PersonFields {
            given_name: "Anna".into(),
            birth_date: Some(PartialDate {
                year: Some(2000),
                month: 12,
                day: 5,
            }),
            ..Default::default()
        })
        .unwrap();
    s.add_occasion(OccasionInput {
        owner: Owner::Person(p.id),
        kind: OccasionKind::Anniversary,
        title: "Met".into(),
        rule: DateRule::Fixed { month: 12, day: 6 },
        start_year: Some(2020),
        importance: Importance::Normal,
    })
    .unwrap();
    let today = jiff::civil::date(2026, 11, 30);

    let page =
        serde_json::to_value(s.person_page(p.id, today, ViewOptions::default()).unwrap()).unwrap();
    assert_eq!(
        keys(&page),
        [
            "age",
            "age_at_death",
            "avatar",
            "backlinks",
            "display_name",
            "fields",
            "gifts",
            "groups",
            "next_birthday",
            "occasions",
            "person",
            "relations",
            "zodiac"
        ]
    );
    assert_eq!(page["zodiac"], "sagittarius");
    assert_eq!(page["next_birthday"]["date"], "2026-12-05");
    assert!(
        page["person"]["given_name"].is_string(),
        "person fields are flattened"
    );
    let occ = &page["occasions"][0];
    assert_eq!(
        occ["owner"],
        json!({ "kind": "person", "id": p.id.to_string() })
    );
    assert_eq!(
        occ["rule"],
        json!({ "type": "fixed", "month": 12, "day": 6 })
    );
    assert_eq!(occ["next_date"], "2026-12-06");
    assert_eq!(occ["count"], 6);

    let summary = serde_json::to_value(&s.list_people().unwrap()[1]).unwrap();
    assert_eq!(
        keys(&summary),
        [
            "birth_date",
            "closeness",
            "display_name",
            "group_ids",
            "id",
            "is_deceased",
            "is_me",
            "nicknames"
        ]
    );

    let up =
        serde_json::to_value(&s.upcoming(today, 30, ViewOptions::default()).unwrap()[0]).unwrap();
    assert_eq!(
        keys(&up),
        [
            "count",
            "date",
            "days_until",
            "importance",
            "kind",
            "occasion_id",
            "owner",
            "owner_name",
            "title"
        ]
    );
    assert_eq!(up["kind"], "birthday");

    let g = serde_json::to_value(s.graph().unwrap()).unwrap();
    assert_eq!(
        keys(&g["nodes"][0]),
        [
            "closeness",
            "color",
            "degree",
            "id",
            "is_deceased",
            "is_me",
            "name"
        ]
    );
    assert_eq!(keys(&g["links"][0]), ["ended", "kind", "source", "target"]);
}
