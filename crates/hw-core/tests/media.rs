use hw_core::*;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};
use jiff::civil::date;

fn photo(w: u32, h: u32) -> Vec<u8> {
    let img = RgbImage::from_fn(w, h, |x, y| Rgb([(x % 251) as u8, (y % 241) as u8, 120]));
    let mut plain = Vec::new();
    img.write_with_encoder(JpegEncoder::new_with_quality(&mut plain, 90))
        .unwrap();
    let payload = b"Exif\0\0GPSLatitude=43.65;Make=TestCam";
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
    out.extend_from_slice(&((payload.len() + 2) as u16).to_be_bytes());
    out.extend_from_slice(payload);
    out.extend_from_slice(&plain[2..]);
    out
}

#[test]
fn photos_are_encrypted_stripped_and_survive_reopening() {
    let t = tempfile::tempdir().unwrap();
    let dir = VaultDir::new(t.path().join("v"));
    let (s, _) = dir
        .create("test passphrase", KdfParams::INSECURE_FOR_TESTS)
        .unwrap();
    let anna = s
        .create_person(PersonFields {
            given_name: "Anna".into(),
            ..Default::default()
        })
        .unwrap();

    let m = s
        .add_media(Owner::Person(anna.id), &photo(800, 600), "  At the lake ")
        .unwrap();
    assert_eq!(
        (m.width, m.height, m.caption.as_str()),
        (800, 600, "At the lake")
    );

    // On disk: neither a JPEG nor anything from the original's metadata.
    let media_dir = dir.path().join("media");
    for entry in std::fs::read_dir(&media_dir).unwrap() {
        let bytes = std::fs::read(entry.unwrap().path()).unwrap();
        assert!(!bytes.starts_with(&[0xFF, 0xD8]), "a plain JPEG is on disk");
        assert!(!bytes.windows(4).any(|w| w == b"Exif" || w == b"JFIF"));
    }

    // Decrypted: a valid image without the EXIF block.
    let (mime, full) = s.read_media(m.id, false).unwrap();
    assert_eq!(mime, "image/jpeg");
    assert!(!full.windows(4).any(|w| w == b"Exif"));
    assert_eq!(image::load_from_memory(&full).unwrap().width(), 800);
    let (_, thumb) = s.read_media(m.id, true).unwrap();
    assert_eq!(image::load_from_memory(&thumb).unwrap().width(), 400);

    // The media key lives in the database, so photos open again after a re-unlock.
    drop(s);
    let s = dir.unlock("test passphrase").unwrap();
    assert!(s.read_media(m.id, true).is_ok());
    assert_eq!(s.list_media(Owner::Person(anna.id)).unwrap().len(), 1);
}

#[test]
fn portraits_captions_and_deletion() {
    let t = tempfile::tempdir().unwrap();
    let dir = VaultDir::new(t.path().join("v"));
    let (s, _) = dir
        .create("test passphrase", KdfParams::INSECURE_FOR_TESTS)
        .unwrap();
    let anna = s
        .create_person(PersonFields {
            given_name: "Anna".into(),
            ..Default::default()
        })
        .unwrap();
    let bob = s
        .create_person(PersonFields {
            given_name: "Bob".into(),
            ..Default::default()
        })
        .unwrap();
    let g = s
        .create_group(GroupFields {
            name: "Family".into(),
            ..Default::default()
        })
        .unwrap();

    let a1 = s
        .add_media(Owner::Person(anna.id), &photo(300, 300), "")
        .unwrap();
    let a2 = s
        .add_media(Owner::Person(anna.id), &photo(200, 100), "")
        .unwrap();
    let b1 = s
        .add_media(Owner::Person(bob.id), &photo(100, 100), "")
        .unwrap();
    let g1 = s
        .add_media(Owner::Group(g.id), &photo(100, 100), "Reunion 2019")
        .unwrap();

    s.set_avatar(Owner::Person(anna.id), Some(a1.id)).unwrap();
    assert!(
        s.set_avatar(Owner::Person(anna.id), Some(b1.id)).is_err(),
        "someone else's photo"
    );
    let page = s
        .person_page(anna.id, date(2026, 1, 1), ViewOptions::default())
        .unwrap();
    assert_eq!(page.avatar, Some(a1.id));
    s.set_avatar(Owner::Group(g.id), Some(g1.id)).unwrap();
    assert_eq!(
        s.group_page(g.id, date(2026, 1, 1), ViewOptions::default())
            .unwrap()
            .avatar,
        Some(g1.id)
    );

    assert_eq!(
        s.set_media_caption(a2.id, "Graduation").unwrap().caption,
        "Graduation"
    );

    // Deleting the portrait photo clears the portrait and removes the files.
    s.delete_media(a1.id).unwrap();
    assert_eq!(s.avatar(Owner::Person(anna.id)).unwrap(), None);
    assert!(s.read_media(a1.id, false).is_err());
    assert!(!dir.path().join(format!("media/{}.full", a1.id)).exists());

    // Deleting a person removes their photos too.
    s.delete_person(anna.id).unwrap();
    assert!(!dir.path().join(format!("media/{}.full", a2.id)).exists());
    assert!(
        s.read_media(b1.id, true).is_ok(),
        "other people's photos stay"
    );

    assert!(
        s.add_media(Owner::Person(bob.id), b"not an image", "")
            .is_err()
    );
}
