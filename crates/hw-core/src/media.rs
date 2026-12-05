//! Photos: re-encoded (which drops EXIF, GPS and other camera data), resized, and
//! stored as encrypted files next to the database.
//!
//! Files are `media/<id>.full` and `media/<id>.thumb`, each `nonce || ciphertext`
//! (XChaCha20-Poly1305). The media key is random and lives inside the encrypted
//! database, so it's protected by the vault key and changes nothing about unlocking.

use std::io::Cursor;

use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::PngEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader, Limits};
use zeroize::Zeroizing;

use crate::crypto::{SecretKey, fill_random};
use crate::error::{Error, Result};

/// Longest edge kept for the full image; plenty for a phone or laptop screen.
pub const FULL_MAX_EDGE: u32 = 2560;
pub const THUMB_MAX_EDGE: u32 = 400;
/// Refuse uploads bigger than this before decoding anything.
pub const MAX_UPLOAD_BYTES: usize = 40 * 1024 * 1024;
const NONCE_LEN: usize = 24;

pub struct ProcessedImage {
    pub full: Vec<u8>,
    pub thumb: Vec<u8>,
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Decodes, applies the camera's rotation, shrinks, and re-encodes. Only pixels survive.
pub fn process_image(bytes: &[u8]) -> Result<ProcessedImage> {
    if bytes.len() > MAX_UPLOAD_BYTES {
        return Err(Error::Invalid(format!(
            "image is larger than {} MB",
            MAX_UPLOAD_BYTES / 1024 / 1024
        )));
    }
    let bad = |e: &dyn std::fmt::Display| Error::Invalid(format!("not a supported image: {e}"));
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| bad(&e))?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(20_000);
    limits.max_image_height = Some(20_000);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|e| bad(&e))?;
    let orientation = decoder.orientation().map_err(|e| bad(&e))?;
    let mut img = DynamicImage::from_decoder(decoder).map_err(|e| bad(&e))?;
    img.apply_orientation(orientation);

    let full = if img.width().max(img.height()) > FULL_MAX_EDGE {
        img.resize(FULL_MAX_EDGE, FULL_MAX_EDGE, FilterType::Lanczos3)
    } else {
        img
    };
    let (width, height) = (full.width(), full.height());
    let has_alpha = full.color().has_alpha();
    let (full_bytes, mime) = if has_alpha {
        (encode_png(&full)?, "image/png")
    } else {
        (encode_jpeg(&full, 88)?, "image/jpeg")
    };
    let thumb = full.thumbnail(THUMB_MAX_EDGE, THUMB_MAX_EDGE);
    let thumb_bytes = if has_alpha {
        encode_png(&thumb)?
    } else {
        encode_jpeg(&thumb, 80)?
    };
    Ok(ProcessedImage {
        full: full_bytes,
        thumb: thumb_bytes,
        mime,
        width,
        height,
    })
}

fn encode_jpeg(img: &DynamicImage, quality: u8) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    img.to_rgb8()
        .write_with_encoder(JpegEncoder::new_with_quality(&mut out, quality))
        .map_err(|e| Error::Invalid(format!("could not encode image: {e}")))?;
    Ok(out)
}

fn encode_png(img: &DynamicImage) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    img.to_rgba8()
        .write_with_encoder(PngEncoder::new(&mut out))
        .map_err(|e| Error::Invalid(format!("could not encode image: {e}")))?;
    Ok(out)
}

/// `nonce || ciphertext`, bound to `aad` (the media id and variant).
pub fn seal_bytes(key: &SecretKey, plaintext: &[u8], aad: &[u8]) -> Result<Vec<u8>> {
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_bytes()).map_err(|_| Error::Crypto)?;
    let mut nonce = [0u8; NONCE_LEN];
    fill_random(&mut nonce)?;
    let xnonce = XNonce::try_from(&nonce[..]).map_err(|_| Error::Crypto)?;
    let ct = cipher
        .encrypt(
            &xnonce,
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| Error::Crypto)?;
    let mut out = Vec::with_capacity(NONCE_LEN + ct.len());
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

pub fn open_bytes(key: &SecretKey, sealed: &[u8], aad: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    if sealed.len() < NONCE_LEN {
        return Err(Error::Crypto);
    }
    let cipher = XChaCha20Poly1305::new_from_slice(key.as_bytes()).map_err(|_| Error::Crypto)?;
    let xnonce = XNonce::try_from(&sealed[..NONCE_LEN]).map_err(|_| Error::Crypto)?;
    cipher
        .decrypt(
            &xnonce,
            Payload {
                msg: &sealed[NONCE_LEN..],
                aad,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| Error::Crypto)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    pub fn jpeg_with_exif(w: u32, h: u32) -> Vec<u8> {
        let img = RgbImage::from_fn(w, h, |x, y| Rgb([(x % 255) as u8, (y % 255) as u8, 90]));
        let mut plain = Vec::new();
        img.write_with_encoder(JpegEncoder::new_with_quality(&mut plain, 90))
            .unwrap();
        // Splice an APP1 "Exif" segment with a fake GPS marker in right after SOI,
        // the way cameras do.
        let payload = b"Exif\0\0GPSLatitude=43.6532;GPSLongitude=-79.3832;Make=TestCam";
        let len = (payload.len() + 2) as u16;
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(payload);
        out.extend_from_slice(&plain[2..]);
        out
    }

    #[test]
    fn strips_metadata_and_resizes() {
        let input = jpeg_with_exif(3000, 1000);
        assert!(input.windows(4).any(|w| w == b"Exif"));
        let p = process_image(&input).unwrap();
        assert_eq!((p.width, p.height), (2560, 853));
        assert_eq!(p.mime, "image/jpeg");
        for out in [&p.full, &p.thumb] {
            assert!(!out.windows(4).any(|w| w == b"Exif"), "EXIF survived");
            assert!(!out.windows(3).any(|w| w == b"GPS"), "GPS survived");
        }
        let thumb = image::load_from_memory(&p.thumb).unwrap();
        assert_eq!(thumb.width().max(thumb.height()), THUMB_MAX_EDGE);
    }

    #[test]
    fn keeps_transparency_as_png_and_rejects_junk() {
        let img = RgbaImage::from_fn(50, 40, |_, _| Rgba([10, 20, 30, 128]));
        let mut png = Vec::new();
        img.write_with_encoder(PngEncoder::new(&mut png)).unwrap();
        let p = process_image(&png).unwrap();
        assert_eq!((p.mime, p.width, p.height), ("image/png", 50, 40));
        assert!(process_image(b"definitely not an image").is_err());
        assert!(process_image(&vec![0u8; MAX_UPLOAD_BYTES + 1]).is_err());
    }

    #[test]
    fn sealed_bytes_need_the_right_key_and_label() {
        let key = SecretKey::random().unwrap();
        let sealed = seal_bytes(&key, b"pixels", b"a/full").unwrap();
        assert_eq!(&*open_bytes(&key, &sealed, b"a/full").unwrap(), b"pixels");
        assert!(open_bytes(&key, &sealed, b"a/thumb").is_err());
        assert!(open_bytes(&SecretKey::random().unwrap(), &sealed, b"a/full").is_err());
    }
}
