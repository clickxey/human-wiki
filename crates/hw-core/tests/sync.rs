//! Two (or three) vaults syncing over real local TCP connections.

use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use hw_core::net::{self, Incoming};
use hw_core::*;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};
use jiff::civil::date;

struct Device {
    _dir: tempfile::TempDir,
    vault: VaultDir,
    store: Mutex<Store>,
}

fn device(name: &str, joining: bool) -> Device {
    let dir = tempfile::tempdir().unwrap();
    let vault = VaultDir::new(dir.path().join("v"));
    let (store, _) = if joining {
        vault.create_joining("test passphrase", KdfParams::INSECURE_FOR_TESTS)
    } else {
        vault.create("test passphrase", KdfParams::INSECURE_FOR_TESTS)
    }
    .unwrap();
    store.set_device_name(name).unwrap();
    Device {
        _dir: dir,
        vault,
        store: Mutex::new(store),
    }
}

impl Device {
    fn s(&self) -> std::sync::MutexGuard<'_, Store> {
        self.store.lock().unwrap()
    }
}

/// `host` shows `code`, `joiner` types `typed`.
fn pair(
    host: &Device,
    joiner: &Device,
    code: &str,
    typed: &str,
) -> (Result<SyncReport>, Result<SyncReport>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::scope(|sc| {
        let h = sc.spawn(|| {
            let (mut s, _) = listener.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            assert_eq!(net::read_request(&mut s).unwrap(), Incoming::Pair);
            net::pair_host(&mut s, &host.store, code)?;
            net::respond_sync(&mut s, &host.store)
        });
        let mut c = TcpStream::connect(addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let j = net::pair_join(&mut c, &joiner.store, typed).map(|(_, r)| r);
        drop(c);
        (h.join().unwrap(), j)
    })
}

/// `a` connects to `b`.
fn sync(a: &Device, b: &Device) -> (Result<SyncReport>, Result<SyncReport>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let b_id = b.s().device_info().unwrap().device_id;
    thread::scope(|sc| {
        let h = sc.spawn(|| {
            let (mut s, _) = listener.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            assert_eq!(net::read_request(&mut s).unwrap(), Incoming::Sync);
            net::respond_sync(&mut s, &b.store)
        });
        let mut c = TcpStream::connect(addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let r = net::connect_sync(&mut c, &a.store, &b_id);
        drop(c);
        (r, h.join().unwrap())
    })
}

fn person(s: &Store, name: &str) -> Person {
    s.create_person(PersonFields {
        given_name: name.into(),
        birth_date: Some(PartialDate {
            year: Some(1990),
            month: 5,
            day: 17,
        }),
        ..Default::default()
    })
    .unwrap()
}

fn names(s: &Store) -> Vec<String> {
    let mut v: Vec<String> = s
        .list_people()
        .unwrap()
        .into_iter()
        .filter(|p| !p.is_me)
        .map(|p| p.display_name)
        .collect();
    v.sort();
    v
}

fn photo() -> Vec<u8> {
    let img = RgbImage::from_fn(320, 200, |x, y| Rgb([(x % 251) as u8, (y % 241) as u8, 60]));
    let mut out = Vec::new();
    img.write_with_encoder(JpegEncoder::new_with_quality(&mut out, 90))
        .unwrap();
    out
}

#[test]
fn a_new_device_joins_and_gets_everything() {
    let laptop = device("Laptop", false);
    let phone = device("Phone", true);

    let (anna, family, pic) = {
        let s = laptop.s();
        let me = s.me().unwrap();
        s.update_person(
            me.id,
            PersonFields {
                given_name: "Robin".into(),
                closeness: CLOSENESS_MAX,
                ..Default::default()
            },
        )
        .unwrap();
        let anna = person(&s, "Anna");
        let family = s
            .create_group(GroupFields {
                name: "Family".into(),
                ..Default::default()
            })
            .unwrap();
        s.set_membership(anna.id, family.id, "cousin").unwrap();
        s.set_fields(Owner::Person(anna.id), vec![("Job".into(), "Pilot".into())])
            .unwrap();
        s.set_setting(Scope::Global, "notify.digest_time", Some("08:30".into()))
            .unwrap();
        let pic = s
            .add_media(Owner::Person(anna.id), &photo(), "Lake")
            .unwrap();
        s.set_avatar(Owner::Person(anna.id), Some(pic.id)).unwrap();
        (anna, family, pic)
    };
    assert!(phone.s().me().is_err(), "a joining vault has no 'you' yet");

    let code = net::new_pairing_code().unwrap();
    let (host, join) = pair(&laptop, &phone, &code, &code.replace(' ', "-"));
    let (host, join) = (host.unwrap(), join.unwrap());
    assert!(join.received > 0 && host.received == 0, "{host:?} {join:?}");
    assert_eq!(join.photos_received, 1);
    assert_eq!(host.peer_name, "Phone");
    assert_eq!(join.peer_name, "Laptop");

    let p = phone.s();
    assert_eq!(p.me().unwrap().id, laptop.s().me().unwrap().id);
    assert_eq!(names(&p), names(&laptop.s()));
    let page = p
        .person_page(anna.id, date(2026, 1, 1), ViewOptions::default())
        .unwrap();
    assert_eq!(page.groups[0].id, family.id);
    assert_eq!(page.fields[0].value, "Pilot");
    assert_eq!(page.avatar, Some(pic.id));
    assert_eq!(
        p.settings_snapshot()
            .unwrap()
            .global("notify.digest_time")
            .unwrap(),
        serde_json::json!("08:30")
    );
    let (_, bytes) = p.read_media(pic.id, false).unwrap();
    assert_eq!(&*bytes, &*laptop.s().read_media(pic.id, false).unwrap().1);
    assert!(!p.device_info().unwrap().join_pending);
    assert_eq!(
        p.device_info().unwrap().wiki_id,
        laptop.s().device_info().unwrap().wiki_id
    );
    drop(p);

    // Nothing new: nothing travels, in either direction (no echoes).
    let (a, b) = sync(&phone, &laptop);
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!((a.sent, a.received, b.sent, b.received), (0, 0, 0, 0));
    let laptop_id = laptop.s().device_info().unwrap().device_id;
    let phone_id = phone.s().device_info().unwrap().device_id;
    assert_eq!(phone.s().pending_for(&laptop_id).unwrap(), 0);
    assert_eq!(laptop.s().pending_for(&phone_id).unwrap(), 0);
    person(&laptop.s(), "Cleo");
    assert!(laptop.s().pending_for(&phone_id).unwrap() > 0);
    assert_eq!(phone.s().peers().unwrap().len(), 1);
}

#[test]
fn edits_on_both_sides_merge_by_field() {
    let a = device("A", false);
    let b = device("B", true);
    let anna = person(&a.s(), "Anna");
    let code = net::new_pairing_code().unwrap();
    let (h, j) = pair(&a, &b, &code, &code);
    h.unwrap();
    j.unwrap();

    // Different fields of the same person, plus the same field on both.
    {
        let s = a.s();
        let mut f = s.get_person(anna.id).unwrap().fields;
        f.family_name = "Petrova".into();
        f.pronouns = "she/her".into();
        s.update_person(anna.id, f).unwrap();
    }
    thread::sleep(Duration::from_millis(5));
    {
        let s = b.s();
        let mut f = s.get_person(anna.id).unwrap().fields;
        f.body = "Met at the climbing gym.".into();
        f.pronouns = "she/they".into();
        s.update_person(anna.id, f).unwrap();
        person(&s, "Bo");
    }
    let (x, y) = sync(&a, &b);
    x.unwrap();
    y.unwrap();
    for d in [&a, &b] {
        let p = d.s().get_person(anna.id).unwrap().fields;
        assert_eq!(p.family_name, "Petrova");
        assert_eq!(p.body, "Met at the climbing gym.");
        assert_eq!(p.pronouns, "she/they", "the later edit wins");
        assert_eq!(names(&d.s()), vec!["Anna Petrova", "Bo"]);
    }

    // Both add the same membership and set the same setting independently: one row.
    let g = a
        .s()
        .create_group(GroupFields {
            name: "Climbing".into(),
            ..Default::default()
        })
        .unwrap();
    let (x, y) = sync(&b, &a);
    x.unwrap();
    y.unwrap();
    a.s().set_membership(anna.id, g.id, "belayer").unwrap();
    a.s()
        .set_setting(Scope::Group(g.id), "notify.muted", Some(true.into()))
        .unwrap();
    thread::sleep(Duration::from_millis(5));
    b.s().set_membership(anna.id, g.id, "partner").unwrap();
    b.s()
        .set_setting(Scope::Group(g.id), "notify.muted", Some(false.into()))
        .unwrap();
    let (x, y) = sync(&a, &b);
    x.unwrap();
    y.unwrap();
    for d in [&a, &b] {
        let page = d
            .s()
            .group_page(g.id, date(2026, 1, 1), ViewOptions::default())
            .unwrap();
        assert_eq!(page.members.len(), 1);
        assert_eq!(page.members[0].role, "partner");
        let set = d.s().scope_settings(Scope::Group(g.id)).unwrap();
        let muted = set.iter().find(|s| s.key == "notify.muted").unwrap();
        assert_eq!(muted.own, Some(serde_json::json!(false)));
    }
}

#[test]
fn deletions_travel_and_remove_photos() {
    let a = device("A", false);
    let b = device("B", true);
    let (anna, bo, pic) = {
        let s = a.s();
        let anna = person(&s, "Anna");
        let bo = person(&s, "Bo");
        let pic = s.add_media(Owner::Person(bo.id), &photo(), "").unwrap();
        (anna, bo, pic)
    };
    let code = net::new_pairing_code().unwrap();
    let (h, j) = pair(&a, &b, &code, &code);
    h.unwrap();
    j.unwrap();
    assert!(b.s().read_media(pic.id, true).is_ok());

    b.s().delete_person(bo.id).unwrap();
    a.s().delete_person(anna.id).unwrap();
    let (x, y) = sync(&b, &a);
    x.unwrap();
    y.unwrap();
    for d in [&a, &b] {
        assert_eq!(names(&d.s()), Vec::<String>::new());
        assert!(d.s().read_media(pic.id, false).is_err());
        assert!(
            !d.vault
                .path()
                .join(format!("media/{}.full", pic.id))
                .exists()
        );
    }
}

#[test]
fn changes_hop_through_a_middle_device() {
    let a = device("A", false);
    let b = device("B", true);
    let c = device("C", true);
    let code = net::new_pairing_code().unwrap();
    let (h, j) = pair(&a, &b, &code, &code);
    h.unwrap();
    j.unwrap();
    let code = net::new_pairing_code().unwrap();
    let (h, j) = pair(&b, &c, &code, &code);
    h.unwrap();
    j.unwrap();

    let anna = person(&a.s(), "Anna");
    let (x, y) = sync(&a, &b);
    x.unwrap();
    y.unwrap();
    let (x, y) = sync(&c, &b);
    x.unwrap();
    y.unwrap();
    assert_eq!(c.s().get_person(anna.id).unwrap().fields.given_name, "Anna");

    // And back: C's edit reaches A through B, and A isn't sent it twice.
    {
        let s = c.s();
        let mut f = s.get_person(anna.id).unwrap().fields;
        f.nicknames = vec!["Annie".into()];
        s.update_person(anna.id, f).unwrap();
    }
    let (x, y) = sync(&c, &b);
    x.unwrap();
    y.unwrap();
    let (x, y) = sync(&b, &a);
    let (x, _) = (x.unwrap(), y.unwrap());
    assert!(x.sent > 0);
    assert_eq!(
        a.s().get_person(anna.id).unwrap().fields.nicknames,
        vec!["Annie".to_string()]
    );
    let (x, y) = sync(&a, &b);
    let (x, y) = (x.unwrap(), y.unwrap());
    assert_eq!((x.sent, y.sent), (0, 0));
}

#[test]
fn wrong_codes_strangers_and_other_wikis_are_refused() {
    let a = device("A", false);
    let b = device("B", true);
    let (h, j) = pair(&a, &b, "1111 2222", "1111 2223");
    assert!(matches!(h, Err(Error::WrongCode)), "{h:?}");
    assert!(matches!(j, Err(Error::WrongCode)), "{j:?}");
    assert!(a.s().peers().unwrap().is_empty());
    assert!(
        b.s().device_info().unwrap().join_pending,
        "nothing was adopted"
    );

    // Two separate wikis can't be merged by pairing.
    let c = device("C", false);
    let (h, j) = pair(&a, &c, "1234 5678", "12345678");
    assert!(h.is_err() || j.is_err());
    assert!(matches!(j, Err(Error::DifferentWiki)), "{j:?}");

    // A device that was never paired can't sync, even if it knows the address.
    let code = net::new_pairing_code().unwrap();
    let (h, j) = pair(&a, &b, &code, &code);
    h.unwrap();
    j.unwrap();
    a.s()
        .remove_peer(&b.s().device_info().unwrap().device_id)
        .unwrap();
    let (x, y) = sync(&b, &a);
    assert!(x.is_err());
    assert!(matches!(y, Err(Error::UnknownDevice)), "{y:?}");
}

#[test]
fn big_wikis_travel_in_pages() {
    let a = device("A", false);
    let b = device("B", true);
    {
        let s = a.s();
        let long = "Lorem ipsum dolor sit amet. ".repeat(400);
        for i in 0..400 {
            s.create_person(PersonFields {
                given_name: format!("Person {i:03}"),
                body: long.clone(),
                ..Default::default()
            })
            .unwrap();
        }
    }
    let code = net::new_pairing_code().unwrap();
    let (h, j) = pair(&a, &b, &code, &code);
    h.unwrap();
    let j = j.unwrap();
    assert_eq!(j.received, 401);
    assert_eq!(names(&b.s()), names(&a.s()));
}
