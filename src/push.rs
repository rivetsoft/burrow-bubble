//! Notifications on a person's phones and browsers, through the Web Push standard. The server
//! makes its own signing key (VAPID) at first start and keeps it in the data folder, so no
//! account anywhere is needed. Each notification is encrypted for the one browser that
//! subscribed (RFC 8291), so the browser's push service carries it without reading it, and it
//! says only which Rivet and what happened, never what a Rivet wrote.

use crate::auth::{Error, Session};
use crate::http::{App, Shared, lock_cloud, now, session};
use axum::Json;
use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{delete, get, post};
use ring::aead::{AES_128_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::agreement::{ECDH_P256, EphemeralPrivateKey, UnparsedPublicKey, agree_ephemeral};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use ring::rand::{SecureRandom, SystemRandom};
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, KeyPair};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Where one browser wants its notifications: the push service's address for it and the keys
/// to encrypt them with, as the browser gave them (base64url).
#[derive(Clone, Debug)]
pub struct Subscription {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub origin: String,
}

/// One notification for a person: the Rivet's name, a short line, and the conversation it opens.
#[derive(Clone, Debug)]
pub struct Note {
    pub person: String,
    pub title: String,
    pub body: String,
    pub conv: String,
    /// A newer notification with the same tag replaces the older one on the phone.
    pub tag: String,
    pub urgent: bool,
    /// For a late card, the board it opens: Some(id) at that card, Some("") the board itself.
    /// A device that turned late cards off doesn't get one.
    pub board: Option<String>,
}

/// How long a device that said it's looking at a conversation is taken at its word. The app
/// says so again every minute while it's on screen.
const LOOKING: Duration = Duration::from_secs(90);

pub struct Push {
    key: EcdsaKeyPair,
    public: Vec<u8>,
    tx: Mutex<mpsc::Sender<Note>>,
    /// The conversation each device has on screen, and when it said so: no notification for it.
    looking: Mutex<HashMap<String, (String, Instant)>>,
}

impl Push {
    /// Reads the server's signing key, or makes one the first time, and starts the thread that
    /// sends notifications.
    pub fn open(data: PathBuf, cloud: Shared) -> Result<Arc<Push>, String> {
        let rng = SystemRandom::new();
        let path = data.join("push-key");
        let pkcs8 = match std::fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => {
                let doc = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).map_err(|_| "Couldn't make the notification key.".to_string())?;
                write_private(&path, doc.as_ref())?;
                doc.as_ref().to_vec()
            }
        };
        let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &pkcs8, &rng).map_err(|e| format!("The notification key in {} can't be read ({e}). Delete it and restart to make a new one; phones then turn notifications on again.", path.display()))?;
        let public = key.public_key().as_ref().to_vec();
        let (tx, rx) = mpsc::channel::<Note>();
        let push = Arc::new(Push { key, public, tx: Mutex::new(tx), looking: Mutex::new(HashMap::new()) });
        let sender = push.clone();
        let tmp = data.join("push-tmp");
        std::thread::Builder::new()
            .name("push".into())
            .spawn(move || {
                while let Ok(note) = rx.recv() {
                    sender.deliver(&cloud, &tmp, &note);
                }
            })
            .map_err(|e| format!("Couldn't start sending notifications: {e}"))?;
        Ok(push)
    }

    /// The public half of the signing key, which a browser subscribes with.
    pub fn key(&self) -> String {
        b64url(&self.public)
    }

    pub fn notify(&self, note: Note) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(note);
    }

    fn looking_at(&self, device: &str, conv: &str) -> bool {
        self.looking.lock().unwrap_or_else(|e| e.into_inner()).get(device).is_some_and(|(c, at)| c == conv && at.elapsed() < LOOKING)
    }

    fn deliver(&self, cloud: &Shared, tmp: &std::path::Path, note: &Note) {
        let subs = match lock_cloud(cloud).subscriptions(&note.person) {
            Ok(subs) => subs,
            Err(e) => return eprintln!("Burrow Bubble: reading where to send notifications failed: {e:?}"),
        };
        let mut payload = json!({ "title": note.title, "body": note.body, "conv": note.conv, "tag": note.tag });
        if let Some(card) = &note.board {
            payload["card"] = json!(card);
        }
        let payload = payload.to_string();
        for (device, sub, late) in subs {
            // A late card isn't about the chat on screen, so it goes whatever the device shows.
            if if note.board.is_some() { !late } else { self.looking_at(&device, &note.conv) } {
                continue;
            }
            match self.send(&sub, payload.as_bytes(), note.urgent, tmp) {
                // The browser unsubscribed or the subscription expired: forget it.
                Ok(404 | 410) => {
                    let _ = lock_cloud(cloud).drop_subscription(&device, &sub.endpoint);
                }
                Ok(200..=299) => {}
                Ok(status) => eprintln!("Burrow Bubble: a push service answered {status} to a notification."),
                Err(e) => eprintln!("Burrow Bubble: sending a notification failed: {e}"),
            }
        }
    }

    /// Encrypts and posts one notification, and answers with the push service's status.
    fn send(&self, sub: &Subscription, payload: &[u8], urgent: bool, tmp: &std::path::Path) -> Result<u16, String> {
        let body = encrypt(payload, &b64url_decode(&sub.p256dh)?, &b64url_decode(&sub.auth)?)?;
        let audience = origin_of(&sub.endpoint).ok_or("The subscription's address isn't a web address.")?;
        let contact = if sub.origin.starts_with("https://") { sub.origin.clone() } else { "https://github.com/rivetsoft/apps".to_string() };
        let token = self.jwt(&audience, &contact)?;
        // The push service's name is looked up here and curl is held to the address checked, so a
        // name that leads to this server's own network gets nothing. Tests use a loopback service.
        let allow = if cfg!(test) { rivet_accounts::net::anywhere } else { rivet_accounts::net::public };
        let pin = rivet_accounts::net::pin(&sub.endpoint, allow)?;
        let resolve: Vec<String> = pin.split('"').nth(1).map(|r| vec!["--resolve".to_string(), r.to_string()]).unwrap_or_default();
        let headers = format!("Authorization: vapid t={token}, k={}\nTTL: 86400\nUrgency: {}\nContent-Encoding: aes128gcm\nContent-Type: application/octet-stream\n", self.key(), if urgent { "high" } else { "normal" });
        // The headers go to curl in a file only this server can read, never on its command line.
        crate::store::make_private_dir(tmp)?;
        let mut name = [0u8; 8];
        SystemRandom::new().fill(&mut name).map_err(|_| "no randomness")?;
        let file = tmp.join(b64url(&name));
        write_private(&file, headers.as_bytes())?;
        let out = Command::new("curl")
            .args(["-sS", "--max-time", "30", "--proto", "=https,http", "-o", "/dev/null", "-w", "%{http_code}", "-X", "POST", "-H"])
            .arg(format!("@{}", file.display()))
            .args(&resolve)
            .args(["--data-binary", "@-"])
            .arg(&sub.endpoint)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                child.stdin.take().expect("piped").write_all(&body)?;
                child.wait_with_output()
            });
        let _ = std::fs::remove_file(&file);
        let out = out.map_err(|e| format!("couldn't run curl: {e}"))?;
        String::from_utf8_lossy(&out.stdout).trim().parse().map_err(|_| format!("curl: {}", String::from_utf8_lossy(&out.stderr).trim()))
    }

    /// The signed claim a push service checks: this server sent it, for that service, for 12 hours.
    fn jwt(&self, audience: &str, contact: &str) -> Result<String, String> {
        let head = b64url(br#"{"typ":"JWT","alg":"ES256"}"#);
        let claims = b64url(json!({ "aud": audience, "exp": now() + 12 * 3600, "sub": contact }).to_string().as_bytes());
        let signed = format!("{head}.{claims}");
        let sig = self.key.sign(&SystemRandom::new(), signed.as_bytes()).map_err(|_| "Couldn't sign a notification.")?;
        Ok(format!("{signed}.{}", b64url(sig.as_ref())))
    }
}

/// A browser's subscription as it gives it, checked: an https address with no credentials in
/// it, and keys of the right sizes.
fn subscription(body: &Value, headers: &HeaderMap) -> Result<Subscription, Error> {
    let get = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let endpoint = get(&body["endpoint"]);
    let bad = || Error::BadRequest("That isn't a notification subscription this server can use.".into());
    let host = endpoint.strip_prefix("https://").or_else(|| endpoint.strip_prefix("http://127.0.0.1:").filter(|_| cfg!(test)).map(|_| "127.0.0.1")).ok_or_else(bad)?;
    let host = host.split(['/', '?', '#']).next().unwrap_or_default();
    if endpoint.len() > 1024 || !public_host(host) {
        return Err(bad());
    }
    let sub = Subscription { endpoint, p256dh: get(&body["keys"]["p256dh"]), auth: get(&body["keys"]["auth"]), origin: headers.get("origin").and_then(|v| v.to_str().ok()).unwrap_or_default().chars().take(200).collect() };
    let sizes = (b64url_decode(&sub.p256dh).map(|k| k.len()), b64url_decode(&sub.auth).map(|k| k.len()));
    if sizes != (Ok(65), Ok(16)) {
        return Err(bad());
    }
    Ok(sub)
}

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/push", get(state).put(subscribe).patch(choose).delete(unsubscribe)).route("/api/v1/push/looking", post(looking)).route("/api/v1/devices/{id}/push", delete(unsubscribe_device))
}

async fn state(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let s = session(&app.cloud, &headers)?;
    let c = lock_cloud(&app.cloud);
    let on = c.subscribed(&s)?;
    let late = c.late_notes(&s)?.unwrap_or(true);
    Ok(Json(json!({ "key": app.rivetings.push.key(), "on": on, "late": late })))
}

/// Which notifications this device takes: `late`, whether it's told when a card is late.
async fn choose(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let s = session(&app.cloud, &headers)?;
    let late = body["late"].as_bool().ok_or_else(|| Error::BadRequest("Say whether late cards notify this device, as \"late\": true or false.".into()))?;
    lock_cloud(&app.cloud).set_late_notes(&s, late, now())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn subscribe(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let s = session(&app.cloud, &headers)?;
    let sub = subscription(&body, &headers)?;
    lock_cloud(&app.cloud).subscribe(&s, &sub, now())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unsubscribe(State(app): State<App>, headers: HeaderMap) -> Result<StatusCode, Error> {
    let s = session(&app.cloud, &headers)?;
    let device = s.device.clone();
    lock_cloud(&app.cloud).unsubscribe(&s, &device, now())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn unsubscribe_device(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let s: Session = session(&app.cloud, &headers)?;
    lock_cloud(&app.cloud).unsubscribe(&s, &id, now())?;
    Ok(StatusCode::NO_CONTENT)
}

/// The conversation this device has on screen ("conv"), or none: no notification is sent to it
/// for that conversation while it's there.
async fn looking(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let s = session(&app.cloud, &headers)?;
    let mut looking = app.rivetings.push.looking.lock().unwrap_or_else(|e| e.into_inner());
    match body["conv"].as_str().filter(|c| !c.is_empty() && c.len() < 200) {
        Some(conv) => looking.insert(s.device, (conv.to_string(), Instant::now())),
        None => looking.remove(&s.device),
    };
    Ok(StatusCode::NO_CONTENT)
}

/// Encrypts a notification for one browser, as RFC 8291 says: a key agreed with the browser's
/// key, mixed with its secret, then AES-128-GCM in one record.
pub(crate) fn encrypt(plain: &[u8], ua_public: &[u8], auth: &[u8]) -> Result<Vec<u8>, String> {
    let rng = SystemRandom::new();
    let fail = |_| "Couldn't encrypt a notification.".to_string();
    let mine = EphemeralPrivateKey::generate(&ECDH_P256, &rng).map_err(fail)?;
    let as_public = mine.compute_public_key().map_err(fail)?.as_ref().to_vec();
    let shared = agree_ephemeral(mine, &UnparsedPublicKey::new(&ECDH_P256, ua_public), |s| s.to_vec()).map_err(fail)?;
    let mut salt = [0u8; 16];
    rng.fill(&mut salt).map_err(fail)?;
    let (cek, nonce) = keys(&shared, auth, ua_public, &as_public, &salt)?;
    let mut buf = plain.to_vec();
    buf.push(2);
    let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).map_err(fail)?);
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut buf).map_err(fail)?;
    let mut out = Vec::with_capacity(86 + buf.len());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&4096u32.to_be_bytes());
    out.push(as_public.len() as u8);
    out.extend_from_slice(&as_public);
    out.extend_from_slice(&buf);
    Ok(out)
}

/// The content key and nonce both sides derive from the agreed secret.
fn keys(shared: &[u8], auth: &[u8], ua_public: &[u8], as_public: &[u8], salt: &[u8]) -> Result<([u8; 16], [u8; 12]), String> {
    struct Len(usize);
    impl KeyType for Len {
        fn len(&self) -> usize {
            self.0
        }
    }
    let expand = |prk: &ring::hkdf::Prk, info: &[&[u8]], out: &mut [u8]| prk.expand(info, Len(out.len())).and_then(|okm| okm.fill(out)).map_err(|_| "Couldn't derive a notification key.".to_string());
    let mut ikm = [0u8; 32];
    expand(&Salt::new(HKDF_SHA256, auth).extract(shared), &[b"WebPush: info\0", ua_public, as_public], &mut ikm)?;
    let prk = Salt::new(HKDF_SHA256, salt).extract(&ikm);
    let (mut cek, mut nonce) = ([0u8; 16], [0u8; 12]);
    expand(&prk, &[b"Content-Encoding: aes128gcm\0"], &mut cek)?;
    expand(&prk, &[b"Content-Encoding: nonce\0"], &mut nonce)?;
    Ok((cek, nonce))
}

/// A push service's host: a name, never credentials, this machine or a bare address (which a
/// person could point at something on the server's own network). Tests use a loopback service.
fn public_host(host: &str) -> bool {
    let name = host.split(':').next().unwrap_or_default();
    if host.is_empty() || host.contains('@') {
        return false;
    }
    cfg!(test) || !(host.starts_with('[') || name == "localhost" || name.parse::<std::net::Ipv4Addr>().is_ok())
}

fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    Some(format!("{scheme}://{host}"))
}

fn write_private(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path).map_err(|e| format!("Couldn't write {}: {e}", path.display()))?;
    f.write_all(bytes).map_err(|e| format!("Couldn't write {}: {e}", path.display()))
}

const B64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

pub(crate) fn b64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 4 / 3 + 3);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (*b as u32) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(B64URL[(n >> (18 - 6 * i) & 63) as usize] as char);
        }
    }
    out
}

/// Base64url, with or without padding, as browsers give keys.
pub(crate) fn b64url_decode(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut n, mut bits) = (0u32, 0);
    for c in text.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'-' | b'+' => 62,
            b'_' | b'/' => 63,
            _ => return Err("not base64".into()),
        };
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
        }
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// What a browser does with a notification: agree the same key from its own and the
    /// server's, and open the record.
    pub(crate) fn decrypt(body: &[u8], ua: EphemeralPrivateKey, ua_public: &[u8], auth: &[u8]) -> Vec<u8> {
        let (salt, rest) = body.split_at(16);
        assert_eq!(u32::from_be_bytes(rest[..4].try_into().unwrap()), 4096);
        let idlen = rest[4] as usize;
        let (as_public, sealed) = rest[5..].split_at(idlen);
        let shared = agree_ephemeral(ua, &UnparsedPublicKey::new(&ECDH_P256, as_public), |s| s.to_vec()).unwrap();
        let (cek, nonce) = keys(&shared, auth, ua_public, as_public, salt).unwrap();
        let mut buf = sealed.to_vec();
        let key = LessSafeKey::new(UnboundKey::new(&AES_128_GCM, &cek).unwrap());
        let plain = key.open_in_place(Nonce::assume_unique_for_key(nonce), Aad::empty(), &mut buf).unwrap();
        assert_eq!(plain.last(), Some(&2), "one record, marked last");
        plain[..plain.len() - 1].to_vec()
    }

    #[test]
    fn base64url_round_trips() {
        for n in 0..40 {
            let bytes: Vec<u8> = (0..n).map(|i| (i * 37 + 11) as u8).collect();
            assert_eq!(b64url_decode(&b64url(&bytes)).unwrap(), bytes);
        }
        assert_eq!(b64url(b"\xfb\xff"), "-_8");
    }

    #[test]
    fn a_notification_opens_only_with_the_browsers_keys() {
        let rng = SystemRandom::new();
        let ua = EphemeralPrivateKey::generate(&ECDH_P256, &rng).unwrap();
        let ua_public = ua.compute_public_key().unwrap().as_ref().to_vec();
        let auth = [7u8; 16];
        let body = encrypt(b"{\"title\":\"Nova\"}", &ua_public, &auth).unwrap();
        assert!(!body.windows(4).any(|w| w == b"Nova"), "the words aren't readable on the way");
        assert_eq!(decrypt(&body, ua, &ua_public, &auth), b"{\"title\":\"Nova\"}");
    }

    /// Each request the push service got: its head and its body.
    type Requests = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

    /// A push service on this machine: keeps each request and answers with the status set.
    struct Service {
        url: String,
        got: Requests,
        status: Arc<std::sync::atomic::AtomicU16>,
    }

    fn service() -> Service {
        use std::io::{BufRead, BufReader, Read};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/push/sub-1", listener.local_addr().unwrap());
        let got = Arc::new(Mutex::new(Vec::new()));
        let status = Arc::new(std::sync::atomic::AtomicU16::new(201));
        let (g, st) = (got.clone(), status.clone());
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(mut conn) = conn else { continue };
                let mut r = BufReader::new(conn.try_clone().unwrap());
                let mut head = String::new();
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                        break;
                    }
                    head.push_str(&line);
                }
                let len = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                g.lock().unwrap().push((head, body));
                let code = st.load(std::sync::atomic::Ordering::SeqCst);
                let _ = write!(conn, "HTTP/1.1 {code} Done\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        Service { url, got, status }
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        for _ in 0..200 {
            if done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out waiting for {what}");
    }

    #[test]
    fn notifications_go_encrypted_to_the_push_service_and_say_only_who() {
        use crate::http::tests::{bearer, call, start_in};
        let (addr, code, data) = start_in("push");
        let owner = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" }))).2;
        let o = bearer(&owner["token"]);
        let a = [("Authorization", o.as_str())];
        // A claude that stays up and answers every message, as the real one does.
        let fake = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/rivet-engine/tests/fake.py");
        crate::riveting::tests::program(&data.join("tools/bin/claude"), &format!("#!/bin/sh\nexport RIVET_ENGINE_FAKE_REPLY='The secret plan is ready'\nexec python3 '{}' claude talk \"$@\"\n", fake.display()));
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Travel", "model": "claude" }))).2;
        let conv = nova["conv"].as_str().unwrap().to_string();
        let p = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" }))).2;
        let phone = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" }))).2;
        let t = bearer(&phone["token"]);
        let ph = [("Authorization", t.as_str()), ("Origin", "https://cloud.example.com")];
        let phone_id = phone["device"]["id"].as_str().unwrap().to_string();

        let (status, _, state) = call(&addr, "GET", "/api/v1/push", &ph, None);
        assert_eq!((status, state["on"].as_bool()), (200, Some(false)));
        let server_key = b64url_decode(state["key"].as_str().unwrap()).unwrap();
        assert_eq!(server_key.len(), 65, "an uncompressed P-256 key, as browsers want it");

        let svc = service();
        let rng = SystemRandom::new();
        let ua = EphemeralPrivateKey::generate(&ECDH_P256, &rng).unwrap();
        let ua_public = ua.compute_public_key().unwrap().as_ref().to_vec();
        let auth = [9u8; 16];
        let keys = json!({ "p256dh": b64url(&ua_public), "auth": b64url(&auth) });
        for bad in [json!({ "endpoint": "ftp://push.example.com/x", "keys": keys }), json!({ "endpoint": svc.url, "keys": { "p256dh": "AAAA", "auth": b64url(&auth) } })] {
            assert_eq!(call(&addr, "PUT", "/api/v1/push", &ph, Some(bad)).0, 400);
        }
        assert_eq!(call(&addr, "PUT", "/api/v1/push", &ph, Some(json!({ "endpoint": svc.url, "keys": keys }))).0, 204);
        assert_eq!(call(&addr, "GET", "/api/v1/push", &ph, None).2["on"], true);
        let devices = call(&addr, "GET", "/api/v1/devices", &a, None).2;
        assert!(devices["devices"].as_array().unwrap().iter().any(|d| d["id"] == phone_id.as_str() && d["push"] == true), "{devices}");

        // Nova answers: the phone hears that she did, sealed for it alone, and not what she said.
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "Plan the trip" }))).0, 202);
        wait_for("the notification", || !svc.got.lock().unwrap().is_empty());
        let (head, body) = svc.got.lock().unwrap()[0].clone();
        let header = |name: &str| head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim().to_string()));
        assert!(head.starts_with("POST /push/sub-1 "), "{head}");
        assert_eq!(header("content-encoding").as_deref(), Some("aes128gcm"));
        assert_eq!(header("urgency").as_deref(), Some("normal"));
        assert!(header("ttl").is_some());
        let vapid = header("authorization").unwrap();
        let (jwt, k) = vapid.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        assert_eq!(b64url_decode(k).unwrap(), server_key);
        let (signed, sig) = jwt.rsplit_once('.').unwrap();
        ring::signature::UnparsedPublicKey::new(&ring::signature::ECDSA_P256_SHA256_FIXED, &server_key).verify(signed.as_bytes(), &b64url_decode(sig).unwrap()).expect("signed with the server's key");
        let claims: Value = serde_json::from_slice(&b64url_decode(signed.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(claims["aud"], svc.url.trim_end_matches("/push/sub-1"));
        assert_eq!(claims["sub"], "https://cloud.example.com");
        assert!(claims["exp"].as_i64().unwrap() > now());
        assert!(!body.windows(4).any(|w| w == b"Nova"));
        let note: Value = serde_json::from_slice(&tests::decrypt(&body, ua, &ua_public, &auth)).unwrap();
        assert_eq!((note["title"].as_str(), note["body"].as_str(), note["conv"].as_str()), (Some("Nova"), Some("Answered you."), Some(conv.as_str())));
        assert!(!note.to_string().contains("secret plan"), "never what the Rivet wrote");

        // While the phone has Nova's chat on screen, it gets nothing for it.
        assert_eq!(call(&addr, "POST", "/api/v1/push/looking", &ph, Some(json!({ "conv": conv }))).0, 204);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "Again" }))).0, 202);
        wait_for("Nova's second answer", || call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines"), &a, None).2["lines"].as_array().unwrap().iter().filter(|l| l["line"]["state"] == "said" && l["line"]["speaker"] == "Nova").count() == 2);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(svc.got.lock().unwrap().len(), 1);

        // A subscription the push service says is gone is dropped.
        assert_eq!(call(&addr, "POST", "/api/v1/push/looking", &ph, Some(json!({ "conv": null }))).0, 204);
        svc.status.store(410, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "Once more" }))).0, 202);
        wait_for("the subscription to go", || call(&addr, "GET", "/api/v1/push", &ph, None).2["on"] == false);

        // A computer turns another device's notifications off; a phone can't touch another's.
        let keys = json!({ "endpoint": svc.url, "keys": keys });
        assert_eq!(call(&addr, "PUT", "/api/v1/push", &ph, Some(keys.clone())).0, 204);
        let owner_id = owner["device"]["id"].as_str().unwrap();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/devices/{owner_id}/push"), &ph, None).0, 403);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/devices/{phone_id}/push"), &a, None).0, 204);
        assert_eq!(call(&addr, "GET", "/api/v1/push", &ph, None).2["on"], false);
        assert_eq!(call(&addr, "PUT", "/api/v1/push", &ph, Some(keys)).0, 204);
        assert_eq!(call(&addr, "DELETE", "/api/v1/push", &ph, None).0, 204);
        assert_eq!(call(&addr, "GET", "/api/v1/push", &ph, None).2["on"], false);
        let _ = std::fs::remove_dir_all(&data);
    }
    #[test]
    fn a_reminder_coming_due_is_pushed_to_the_phone_as_it_starts() {
        use crate::http::tests::{bearer, call, start_in};
        let (addr, code, data) = start_in("push-reminder");
        let o = crate::riveting::tests::owner(&addr, &code);
        let a = [("Authorization", o.as_str())];
        crate::riveting::tests::fake_claude(&data, "Time to check your mail.");
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Mail", "model": "claude" }))).2;
        let conv = nova["conv"].as_str().unwrap().to_string();
        let p = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" }))).2;
        let phone = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" }))).2;
        let t = bearer(&phone["token"]);
        let ph = [("Authorization", t.as_str()), ("Origin", "https://cloud.example.com")];
        let svc = service();
        let ua = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).unwrap();
        let ua_public = ua.compute_public_key().unwrap().as_ref().to_vec();
        assert_eq!(call(&addr, "PUT", "/api/v1/push", &ph, Some(json!({ "endpoint": svc.url, "keys": { "p256dh": b64url(&ua_public), "auth": b64url(&[5u8; 16]) } }))).0, 204);
        let draft = json!({ "rivet": "Nova", "name": "Check my mail", "instruction": "Remind me to check my mail.", "zone": "America/Detroit", "schedule": { "kind": "once", "at": "2099-01-01T09:00" } });
        let made = call(&addr, "POST", "/api/v1/riveting/routines", &a, Some(draft)).2;
        let id = made["id"].as_str().unwrap().to_string();
        // Run Now starts it as its time does: the same start_routine run_due calls.
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/routines/{id}/run"), &a, None).0, 202);
        wait_for("the reminder's notification", || !svc.got.lock().unwrap().is_empty());
        let (head, body) = svc.got.lock().unwrap()[0].clone();
        assert!(head.to_ascii_lowercase().contains("urgency: high"), "a reminder is urgent: {head}");
        let note: Value = serde_json::from_slice(&decrypt(&body, ua, &ua_public, &[5u8; 16])).unwrap();
        assert_eq!(note, json!({ "title": "Nova", "body": "Reminder: Check my mail", "conv": conv, "tag": format!("routine:{id}") }));
        wait_for("Nova's answer, pushed as well", || svc.got.lock().unwrap().len() == 2);
        let lines = call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines?from=0"), &a, None).2;
        let texts: Vec<&str> = lines["lines"].as_array().unwrap().iter().filter_map(|l| l["line"]["text"].as_str()).collect();
        assert_eq!(texts, ["Reminder: Check my mail", "Time to check your mail."]);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_late_card_is_pushed_once_for_each_due_date_to_the_devices_that_take_them() {
        use crate::http::tests::{bearer, call, start_in};
        use crate::riveting::tests::{fake_claude, follow, owner, rivet, until};
        let (addr, code, data) = start_in("push-late");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        fake_claude(&data, "On it.");
        let nova = rivet(&addr, &aaron, "Nova");
        let pair = |name: &str| {
            let p = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" }))).2;
            bearer(&call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": name }))).2["token"])
        };
        let (pixel, tablet) = (pair("Pixel"), pair("Tablet"));
        let ph = [("Authorization", pixel.as_str()), ("Origin", "https://cloud.example.com")];
        let tb = [("Authorization", tablet.as_str()), ("Origin", "https://cloud.example.com")];
        assert_eq!(call(&addr, "PATCH", "/api/v1/push", &tb, Some(json!({ "late": false }))).0, 404, "a device with no notifications has none to choose");
        // Each push is sealed for one key, which opens it once, so the phone subscribes again
        // with a new key before each one it reads.
        let (svc, other) = (service(), service());
        let subscribe = |who: &[(&str, &str)], svc: &Service| {
            let ua = EphemeralPrivateKey::generate(&ECDH_P256, &SystemRandom::new()).unwrap();
            let public = ua.compute_public_key().unwrap().as_ref().to_vec();
            assert_eq!(call(&addr, "PUT", "/api/v1/push", who, Some(json!({ "endpoint": svc.url, "keys": { "p256dh": b64url(&public), "auth": b64url(&[7u8; 16]) } }))).0, 204);
            (ua, public)
        };
        let open = |(ua, public): (EphemeralPrivateKey, Vec<u8>), body: &[u8]| -> Value { serde_json::from_slice(&decrypt(body, ua, &public, &[7u8; 16])).unwrap() };
        let mut key = subscribe(&ph, &svc);
        let _ = subscribe(&tb, &other);
        assert_eq!(call(&addr, "GET", "/api/v1/push", &tb, None).2["late"], true, "on unless the device turns it off");
        assert_eq!(call(&addr, "PATCH", "/api/v1/push", &tb, Some(json!({ "late": "no" }))).0, 400);
        assert_eq!(call(&addr, "PATCH", "/api/v1/push", &tb, Some(json!({ "late": false }))).0, 204);
        assert_eq!(call(&addr, "GET", "/api/v1/push", &tb, None).2["late"], false);
        // Both have Nova's chat on screen, so her answers notify neither; a late card isn't
        // about the chat, and still goes.
        let chat = format!("chat:{nova}");
        for who in [&ph, &tb] {
            assert_eq!(call(&addr, "POST", "/api/v1/push/looking", who, Some(json!({ "conv": chat }))).0, 204);
        }
        let mut heard = follow(&addr, &pixel, None);

        // A card due on a day long gone is late the moment it's made.
        let (s, _, made) = call(&addr, "POST", "/api/v1/riveting/board/cards", &a, Some(json!({ "title": "Order the cake", "rivet": nova, "due": "2001-02-03" })));
        assert_eq!(s, 201, "{made}");
        let id = made["id"].as_str().unwrap().to_string();
        wait_for("the late card's notification", || svc.got.lock().unwrap().len() == 1);
        let note = open(key, &svc.got.lock().unwrap()[0].1);
        assert_eq!(note, json!({ "title": "Nova", "body": "Late: Order the cake", "conv": chat, "tag": format!("late-{id}"), "card": id }));
        let events = until(&mut heard, |e| e["type"] == "board" && e["cards"].as_array().is_some_and(|c| c.iter().any(|c| c["told"] == "2001-02-03")));
        assert_eq!(events.last().unwrap().1["cards"][0]["id"], id.as_str(), "the board event carries the mark, for a paired desktop to notify from");

        // Told once: the server wakes and looks again, and sends nothing more.
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(svc.got.lock().unwrap().len(), 1);
        // A new due date that has passed too is told again; one ahead isn't.
        key = subscribe(&ph, &svc);
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/board/cards/{id}"), &a, Some(json!({ "due": "2001-02-04 09:30" }))).0, 200);
        wait_for("the second notification", || svc.got.lock().unwrap().len() == 2);
        assert_eq!(open(key, &svc.got.lock().unwrap()[1].1)["card"], id.as_str());
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/board/cards/{id}"), &a, Some(json!({ "due": "2999-01-01" }))).0, 200);
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(svc.got.lock().unwrap().len(), 2);
        assert!(other.got.lock().unwrap().is_empty(), "the tablet turned late cards off");
        let _ = std::fs::remove_dir_all(&data);
    }
}
