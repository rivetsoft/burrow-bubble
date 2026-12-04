//! A person's own picture behind Home in the web app. The web app sends the file as it is; the
//! server reads it as a PNG, JPEG or WebP and nothing else, turns it the way its camera held it,
//! makes it no larger than [SIDE] on its longer side and keeps it as a JPEG of at most [KEPT]
//! bytes, which leaves the camera's details (where and when it was taken) behind.
//!
//! The picture is kept in the person's instance (instances/<id>/look/home-<stamp>.jpg), so it
//! counts toward their storage, and only their own devices are ever sent it: a teammate has
//! their own, and a guest, who has no instance, has none. Which picture Home wears, and how
//! much it's dimmed, travel with the look in the web app's settings; a picture is named by a
//! stamp of its bytes, so a device asks for exactly the one its look names. A device keeping its
//! own look may hold a different picture, so the newest [MOST] are kept.

use crate::auth::Error;
use crate::http::{App, lock_cloud, session};
use axum::Router;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Json, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, RgbImage};
use serde_json::{Value, json};
use std::path::PathBuf;

/// The largest file taken in: a phone's photo fits several times over.
const SENT: usize = 16 * 1024 * 1024;
/// The most pixels a picture may have, which bounds the memory reading it takes.
const PIXELS: u64 = 50_000_000;
/// The longer side of the picture that's kept, in pixels.
const SIDE: u32 = 2560;
/// The most bytes the kept picture takes.
const KEPT: usize = 1024 * 1024;
/// How many pictures a person keeps: the one their look names, and those of devices keeping
/// their own look.
const MOST: usize = 3;

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/look/picture", put(keep)).route("/api/v1/look/picture/{stamp}", get(send).delete(remove)).layer(DefaultBodyLimit::max(SENT))
}

fn stamp_ok(stamp: &str) -> bool {
    stamp.len() == 16 && stamp.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The folder a person's pictures are kept in. A guest has no instance, so no pictures.
fn folder(app: &App, headers: &HeaderMap) -> Result<(String, PathBuf), Error> {
    let who = session(&app.cloud, headers)?;
    let instance = who.instance.ok_or_else(|| Error::Forbidden("A guest's look stays on their device, so it has no picture.".into()))?;
    let dir = crate::store::instance_dir(&lock_cloud(&app.cloud).data, &instance).join("look");
    Ok((instance, dir))
}

/// The picture as it's kept: a JPEG, upright, no larger than [SIDE] and [KEPT], with nothing of
/// the file it came from but its pixels. Why not, in a sentence for the person, when it can't be.
fn prepare(sent: &[u8]) -> Result<Vec<u8>, String> {
    let kind = "Home's picture can be a PNG, JPEG or WebP file.";
    let format = image::guess_format(sent).ok().filter(|f| matches!(f, ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)).ok_or(kind)?;
    let unread = "That picture couldn't be read. Try another file.";
    let mut reader = ImageReader::with_format(std::io::Cursor::new(sent), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(PIXELS * 8);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| unread)?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > PIXELS {
        return Err("That picture is too large. Choose one under 50 megapixels.".into());
    }
    let turn = decoder.orientation().map_err(|_| unread)?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| unread)?;
    picture.apply_orientation(turn);
    if picture.width().max(picture.height()) > SIDE {
        picture = picture.resize(SIDE, SIDE, image::imageops::FilterType::CatmullRom);
    }
    // A see-through picture is laid on white, as a JPEG has no see-through.
    let mut flat = RgbImage::new(picture.width(), picture.height());
    for (to, from) in flat.pixels_mut().zip(picture.to_rgba8().pixels()) {
        let a = u32::from(from[3]);
        for i in 0..3 {
            to[i] = ((u32::from(from[i]) * a + 255 * (255 - a) + 127) / 255) as u8;
        }
    }
    // Plainer until it fits, then smaller.
    loop {
        for quality in [82, 72, 62, 50] {
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(&flat).map_err(|_| unread)?;
            if out.len() <= KEPT {
                return Ok(out);
            }
        }
        flat = image::imageops::resize(&flat, (flat.width() * 3 / 4).max(1), (flat.height() * 3 / 4).max(1), image::imageops::FilterType::CatmullRom);
    }
}

/// Keeps the picture sent as the person's, and answers with its stamp for their look to name.
async fn keep(State(app): State<App>, headers: HeaderMap, body: Body) -> Result<Json<Value>, Error> {
    // The file is read before anything is refused, so the browser sending it hears why.
    let sent = axum::body::to_bytes(body, SENT).await.map_err(|_| Error::BadRequest("That picture is over 16 MB. Choose a smaller one.".into()))?;
    let (instance, dir) = folder(&app, &headers)?;
    lock_cloud(&app.cloud).has_room(&instance)?;
    let kept = tokio::task::spawn_blocking(move || prepare(&sent)).await.map_err(|e| Error::Internal(e.to_string()))?.map_err(Error::BadRequest)?;
    let stamp: String = ring::digest::digest(&ring::digest::SHA256, &kept).as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect();
    let io = |e: std::io::Error| Error::Internal(e.to_string());
    std::fs::create_dir_all(&dir).map_err(io)?;
    std::fs::write(dir.join(format!("home-{stamp}.jpg")), &kept).map_err(io)?;
    // The oldest go once there are more than a person's devices would name.
    let mut all: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir).map_err(io)?.flatten().filter(|e| e.file_name() != format!("home-{stamp}.jpg").as_str()).filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    all.sort();
    for (_, old) in all.iter().rev().skip(MOST - 1) {
        let _ = std::fs::remove_file(old);
    }
    crate::people::remeasure(&instance);
    Ok(Json(json!({ "stamp": stamp, "bytes": kept.len() })))
}

/// The person's picture with that stamp, to their own devices only. Another person's stamp
/// answers as one that was never there. A browser may keep it but asks each time before using
/// it, so someone else signed in on the same browser is never shown it from the browser's cache.
async fn send(State(app): State<App>, headers: HeaderMap, Path(stamp): Path<String>) -> Result<Response, Error> {
    let (_, dir) = folder(&app, &headers)?;
    if !stamp_ok(&stamp) {
        return Err(Error::NotFound);
    }
    let file = dir.join(format!("home-{stamp}.jpg"));
    let tag = format!("\"{stamp}\"");
    let answer = [(header::CONTENT_TYPE, "image/jpeg".to_string()), (header::CACHE_CONTROL, "private, no-cache".to_string()), (header::ETAG, tag.clone()), (header::CONTENT_SECURITY_POLICY, "sandbox".to_string()), (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string())];
    if file.is_file() && headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(tag.as_str()) {
        return Ok((StatusCode::NOT_MODIFIED, answer).into_response());
    }
    let bytes = std::fs::read(file).map_err(|_| Error::NotFound)?;
    Ok((answer, bytes).into_response())
}

async fn remove(State(app): State<App>, headers: HeaderMap, Path(stamp): Path<String>) -> Result<StatusCode, Error> {
    let (instance, dir) = folder(&app, &headers)?;
    if !stamp_ok(&stamp) {
        return Err(Error::NotFound);
    }
    std::fs::remove_file(dir.join(format!("home-{stamp}.jpg"))).map_err(|_| Error::NotFound)?;
    crate::people::remeasure(&instance);
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_in};
    use crate::notes::tests::raw;
    use image::{ImageEncoder, Rgba, RgbaImage};

    /// A picture of that size with something in every corner, as a file of that kind.
    fn file(w: u32, h: u32, format: ImageFormat) -> Vec<u8> {
        let picture = RgbaImage::from_fn(w, h, |x, y| Rgba([(x * 255 / w.max(1)) as u8, (y * 255 / h.max(1)) as u8, ((x * 7 + y * 13) % 256) as u8, 255]));
        let mut out = std::io::Cursor::new(Vec::new());
        match format {
            ImageFormat::Jpeg => DynamicImage::ImageRgba8(picture).to_rgb8().write_to(&mut out, format).unwrap(),
            _ => picture.write_to(&mut out, format).unwrap(),
        }
        out.into_inner()
    }

    fn size(jpeg: &[u8]) -> (u32, u32) {
        assert_eq!(image::guess_format(jpeg).unwrap(), ImageFormat::Jpeg);
        let p = image::load_from_memory(jpeg).unwrap();
        (p.width(), p.height())
    }

    #[test]
    fn a_picture_is_kept_small_upright_and_without_its_cameras_details() {
        // Each kind that's taken comes out a JPEG, no larger than the cap, in its own shape.
        for format in [ImageFormat::Png, ImageFormat::Jpeg, ImageFormat::WebP] {
            let kept = prepare(&file(4000, 1000, format)).unwrap();
            assert_eq!(size(&kept), (SIDE, SIDE / 4), "{format:?}");
            assert!(kept.len() <= KEPT);
        }
        assert_eq!(size(&prepare(&file(300, 200, ImageFormat::Png)).unwrap()), (300, 200), "a small one isn't made larger");

        // A photo taken on its side, with where it was taken written in it: an Exif block that
        // says to turn it (orientation 6), and a place name.
        let plain = file(400, 200, ImageFormat::Jpeg);
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0".to_vec();
        exif.extend_from_slice(b"Taken at 12 Harbor Lane");
        let mut photo = plain[..2].to_vec();
        photo.extend_from_slice(&[0xff, 0xe1]);
        photo.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        photo.extend_from_slice(&exif);
        photo.extend_from_slice(&plain[2..]);
        let kept = prepare(&photo).unwrap();
        assert_eq!(size(&kept), (200, 400), "turned the way the camera held it");
        let has = |bytes: &[u8], what: &[u8]| bytes.windows(what.len()).any(|w| w == what);
        assert!(has(&photo, b"Harbor Lane") && !has(&kept, b"Harbor Lane") && !has(&kept, b"Exif"), "the camera's details stay behind");

        // A see-through picture is laid on white.
        let mut clear = std::io::Cursor::new(Vec::new());
        RgbaImage::from_pixel(8, 8, Rgba([0, 0, 0, 0])).write_to(&mut clear, ImageFormat::Png).unwrap();
        let white = image::load_from_memory(&prepare(&clear.into_inner()).unwrap()).unwrap().to_rgb8();
        assert!(white.pixels().all(|p| p.0.iter().all(|c| *c > 250)));

        // Noise, which a JPEG keeps badly, still fits: plainer, then smaller.
        let mut seed = 7u32;
        let noise = RgbaImage::from_fn(2560, 1600, |_, _| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            Rgba([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8, 255])
        });
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out).write_image(&noise, 2560, 1600, image::ExtendedColorType::Rgba8).unwrap();
        assert!(prepare(&out).unwrap().len() <= KEPT);
    }

    #[test]
    fn anything_else_is_refused_in_a_sentence() {
        let kind = "Home's picture can be a PNG, JPEG or WebP file.";
        for other in [b"GIF89a\x01\0\x01\0\0\0\0;".to_vec(), b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>".to_vec(), b"%PDF-1.7".to_vec(), Vec::new()] {
            assert_eq!(prepare(&other).unwrap_err(), kind);
        }
        // A file that starts like a PNG and isn't one.
        assert_eq!(prepare(b"\x89PNG\r\n\x1a\nnot a picture").unwrap_err(), "That picture couldn't be read. Try another file.");
        // A picture claiming more pixels than are read: a PNG header for 60,000 by 60,000.
        let mut huge = file(1, 1, ImageFormat::Png);
        huge[16..24].copy_from_slice(&[0, 0, 0xea, 0x60, 0, 0, 0xea, 0x60]);
        assert!(prepare(&huge).is_err());
    }

    #[test]
    fn a_picture_is_its_persons_alone_and_counts_toward_their_storage() {
        let (addr, code, data) = start_in("picture");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let aaron = bearer(&owner["token"]);
        let a = [("Authorization", aaron.as_str())];
        let put = |who: &str, bytes: &[u8]| {
            let (s, _, b) = raw(&addr, "PUT", "/api/v1/look/picture", who, bytes);
            (s, serde_json::from_slice::<Value>(&b).unwrap_or(Value::Null))
        };
        let (s, kept) = put(&aaron, &file(640, 480, ImageFormat::Png));
        assert_eq!(s, 200, "{kept}");
        let stamp = kept["stamp"].as_str().unwrap().to_string();
        let at = format!("/api/v1/look/picture/{stamp}");
        let (s, head, bytes) = raw(&addr, "GET", &at, &aaron, b"");
        assert_eq!((s, size(&bytes)), (200, (640, 480)));
        assert!(head.contains("content-type: image/jpeg") && head.contains("cache-control: private, no-cache") && head.contains("etag: \"") && head.contains("nosniff") && head.contains("content-security-policy: sandbox"), "{head}");
        // It's in the person's instance, so it's part of what they store.
        let instances: Vec<_> = std::fs::read_dir(data.join("instances")).unwrap().flatten().collect();
        assert!(instances.iter().any(|i| i.path().join("look").join(format!("home-{stamp}.jpg")).is_file()));

        // The person's phone gets it. No one signed out does.
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" })));
        let (_, _, d) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        assert_eq!(raw(&addr, "GET", &at, &bearer(&d["token"]), b"").0, 200);
        assert_eq!(raw(&addr, "GET", &at, "Bearer nobody", b"").0, 401);

        // A teammate has their own: the owner's stamp is nothing to them, and theirs counts
        // toward their storage, so a full one takes no picture.
        let (_, _, inv) = call(&addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": "Sam", "hours": 48, "limits": { "storage": 200_000 } })));
        let (s, _, sam) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Laptop" })));
        assert_eq!(s, 201, "{sam}");
        let sam = bearer(&sam["token"]);
        assert_eq!(raw(&addr, "GET", &at, &sam, b"").0, 404);
        assert_eq!(raw(&addr, "DELETE", &at, &sam, b"").0, 404);
        let mut seed = 3u32;
        let busy = RgbaImage::from_fn(1200, 900, |_, _| {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            Rgba([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8, 255])
        });
        let mut big = std::io::Cursor::new(Vec::new());
        busy.write_to(&mut big, ImageFormat::Png).unwrap();
        let (s, theirs) = put(&sam, big.get_ref());
        assert_eq!(s, 200, "there's room until it's kept: {theirs}");
        assert!(theirs["bytes"].as_u64().unwrap() > 200_000);
        assert_eq!(raw(&addr, "GET", &format!("/api/v1/look/picture/{}", theirs["stamp"].as_str().unwrap()), &aaron, b"").0, 404);
        let (s, full) = put(&sam, &file(64, 64, ImageFormat::Png));
        assert_eq!(s, 403, "{full}");
        assert!(full["error"].as_str().unwrap().starts_with("Your Rivet Cloud is full"), "{full}");

        // A guest has no picture, and is sent no one's.
        call(&addr, "POST", "/api/v1/notes", &a, Some(json!({ "name": "Home" })));
        let (_, _, inv) = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "vault", "thing": "Home", "access": "read", "name": "Jo" })));
        let (s, _, jo) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Jo", "device": "Phone" })));
        assert_eq!(s, 201, "{jo}");
        let jo = bearer(&jo["token"]);
        assert_eq!(raw(&addr, "GET", &at, &jo, b"").0, 403);
        assert_eq!(put(&jo, &file(64, 64, ImageFormat::Png)).0, 403);

        // Something that isn't a picture is refused, and says why.
        let (s, why) = put(&aaron, b"GIF89a");
        assert_eq!((s, why["error"].as_str()), (400, Some("Home's picture can be a PNG, JPEG or WebP file.")));

        // The newest few are kept, for devices keeping their own look. Removing one frees it.
        let mut stamps = vec![stamp.clone()];
        for w in [100, 110, 120] {
            std::thread::sleep(std::time::Duration::from_millis(20));
            stamps.push(put(&aaron, &file(w, 80, ImageFormat::Png)).1["stamp"].as_str().unwrap().to_string());
        }
        let got = |stamp: &str| raw(&addr, "GET", &format!("/api/v1/look/picture/{stamp}"), &aaron, b"").0;
        assert_eq!(stamps.iter().map(|s| got(s)).collect::<Vec<_>>(), [404, 200, 200, 200]);
        assert_eq!(raw(&addr, "DELETE", &format!("/api/v1/look/picture/{}", stamps[3]), &aaron, b"").0, 204);
        assert_eq!(got(&stamps[3]), 404);
        assert_eq!(raw(&addr, "GET", "/api/v1/look/picture/..%2F..%2Fcloud.db", &aaron, b"").0, 404);
    }
}
