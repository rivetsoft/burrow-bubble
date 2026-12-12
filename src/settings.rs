//! Settings sync: each app's settings that make sense on another computer (its look, fonts,
//! keys), kept per key with the clock it was written at, so the later change to a key wins on
//! every computer. Only the keys an app lists as portable are ever sent; window sizes, folders
//! and paths stay on each computer.
//!
//! The server keeps each app's synced keys as a plain `key=value` file in the instance
//! (instances/<id>/settings/<app>), the same lines the app's own settings file has, and each
//! key's clock and version in SQLite. Computers only, as a phone has no app settings to share,
//! with one exception: the web app's own settings (which apps it shows, whether its first-run
//! guide was seen), which follow the person to every device, phones included.

use crate::auth::{Error, Scope};
use crate::http::{App, lock_cloud, session};
use crate::store;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Json, Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, post};
use rivet_marks::sync::Clock;
use rusqlite::{Connection, params};
use serde_json::{Value, json};

const MAX_BODY: usize = 1024 * 1024;
const MAX_CHANGES: usize = 1000;
const MAX_VALUE: usize = 4096;
/// How far ahead of the server's clock a device's may be, in milliseconds.
const AHEAD: u64 = 60_000;

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/settings", get(apps)).route("/api/v1/settings/look", get(look)).route("/api/v1/settings/{app}/changes", post(sync_with)).layer(DefaultBodyLimit::max(MAX_BODY))
}

/// An app's name as its settings folder has it: rivet-terminal, riveting.
fn app_ok(app: &str) -> bool {
    !app.is_empty() && app.len() <= 40 && app.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn key_ok(key: &str) -> bool {
    !key.is_empty() && key.len() <= 100 && key.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

/// The web app's settings, kept as an app of its own. The name is from when the server was Rivet Cloud;
/// people's settings are kept under it, so it stays.
const WEB: &str = "rivet-cloud-web";

/// The instance whose settings a device may sync: a computer's for any app, a phone's for the
/// web app's only.
fn computer(app: &App, headers: &HeaderMap, name: &str) -> Result<String, Error> {
    let who = session(&app.cloud, headers)?;
    if who.scope != Scope::Full && name != WEB {
        return Err(Error::Forbidden("Settings sync between computers. Turn it on in an app's Preferences on a computer.".into()));
    }
    who.instance.ok_or(Error::NotFound)
}

fn version(db: &Connection, instance: &str, app: &str) -> Result<i64, Error> {
    Ok(db.query_row("SELECT COALESCE(MAX(version), 0) FROM setting_keys WHERE instance = ?1 AND app = ?2", params![instance, app], |r| r.get(0))?)
}

/// The look the person's computers sync: light or dark, the accent and the style, each as last
/// set in any Rivet app that syncs its settings (Rivet Notes, Rivet Edit, Rivet Terminal). The web
/// app's "From your computer" follows it, so any of the person's devices may read it, phones
/// included. A key no app syncs, or one left to follow the desktop, is left out.
async fn look(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let who = session(&app.cloud, &headers)?;
    let Some(instance) = who.instance else { return Ok(Json(json!({}))) };
    let cloud = lock_cloud(&app.cloud);
    let mut stmt = cloud.db().prepare("SELECT key, value, app FROM setting_keys WHERE instance = ?1 AND app != ?2 AND key IN ('theme', 'accent', 'style') ORDER BY clock DESC")?;
    let rows: Vec<(String, String, String)> = stmt.query_map(params![instance, WEB], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    let mut out = serde_json::Map::new();
    for (key, value, from) in rows {
        let ok = match key.as_str() {
            "theme" => matches!(value.as_str(), "light" | "dark" | "system"),
            "accent" => value.len() == 7 && value.starts_with('#') && value[1..].bytes().all(|b| b.is_ascii_hexdigit()),
            _ => matches!(value.as_str(), "modern" | "retro"),
        };
        if ok && !out.contains_key(&key) {
            out.entry("app").or_insert(Value::String(from));
            out.insert(key, Value::String(value.to_ascii_lowercase()));
        }
    }
    Ok(Json(Value::Object(out)))
}

/// The apps whose settings sync, with how many keys each has.
async fn apps(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let instance = computer(&app, &headers, "")?;
    let cloud = lock_cloud(&app.cloud);
    let db = cloud.db();
    let mut stmt = db.prepare("SELECT app, COUNT(*), MAX(version) FROM setting_keys WHERE instance = ?1 GROUP BY app ORDER BY app")?;
    let list: Vec<Value> = stmt.query_map([&instance], |r| Ok(json!({ "app": r.get::<_, String>(0)?, "keys": r.get::<_, i64>(1)?, "version": r.get::<_, i64>(2)? })))?.collect::<Result<_, _>>()?;
    Ok(Json(json!({ "apps": list })))
}

/// Takes a computer's changed keys and answers with every key changed since its last sync, and
/// the value kept for each key it sent (a change with an older clock than the server's loses).
async fn sync_with(State(app): State<App>, headers: HeaderMap, Path(name): Path<String>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let instance = computer(&app, &headers, &name)?;
    if !app_ok(&name) {
        return Err(Error::NotFound);
    }
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let sent = body.get("changes").and_then(Value::as_array).cloned().unwrap_or_default();
    if sent.len() > MAX_CHANGES {
        return Err(Error::BadRequest(format!("Send at most {MAX_CHANGES} changes at once.")));
    }
    let mut changes: Vec<(String, String, String)> = Vec::new();
    for c in &sent {
        let text = |k: &str| c.get(k).and_then(Value::as_str).map(str::to_string);
        let (Some(key), Some(value), Some(clock)) = (text("key"), text("value"), text("clock")) else { return Err(Error::BadRequest("A change has a key, a value and a clock.".into())) };
        let mut clock = Clock::parse(&clock).filter(|c| !c.device.is_empty() && c.device.len() <= 64).ok_or_else(|| Error::BadRequest("A change's clock isn't one this server reads.".into()))?;
        if !key_ok(&key) || value.len() > MAX_VALUE || value.contains(['\n', '\r']) {
            return Err(Error::BadRequest(format!("{key} isn't a setting this server keeps.")));
        }
        if clock.ms > now_ms + AHEAD {
            clock.ms = now_ms;
        }
        changes.push((key, value, clock.text()));
    }
    let since = body.get("since").and_then(Value::as_i64).unwrap_or(0);
    let cloud = lock_cloud(&app.cloud);
    if !changes.is_empty() {
        cloud.has_room_for(&instance, changes.iter().map(|(k, v, c)| (k.len() + v.len() + c.len()) as u64).sum())?;
    }
    let db = cloud.db();
    let tx = db.unchecked_transaction()?;
    let mut next = version(db, &instance, &name)? + 1;
    let mut taken = 0;
    let mut took: Vec<Value> = Vec::new();
    for (key, value, clock) in &changes {
        let current: Option<String> = db.query_row("SELECT clock FROM setting_keys WHERE instance = ?1 AND app = ?2 AND key = ?3", params![instance, name, key], |r| r.get(0)).ok();
        if current.is_some_and(|cur| *clock <= cur) {
            continue;
        }
        db.execute(
            "INSERT INTO setting_keys (instance, app, key, value, clock, version) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (instance, app, key) DO UPDATE SET value = excluded.value, clock = excluded.clock, version = excluded.version",
            params![instance, name, key, value, clock, next],
        )?;
        next += 1;
        taken += 1;
        took.push(json!({ "key": key, "value": value }));
    }
    tx.commit()?;
    let mut stmt = db.prepare("SELECT key, value, clock, version FROM setting_keys WHERE instance = ?1 AND app = ?2 ORDER BY key")?;
    let all: Vec<(String, String, String, i64)> = stmt.query_map(params![instance, name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
    if taken > 0 {
        let dir = store::instance_dir(&cloud.data, &instance).join("settings");
        store::make_private_dir(&dir).map_err(Error::Internal)?;
        let text: String = all.iter().map(|(k, v, _, _)| format!("{k}={v}\n")).collect();
        rivet_marks::write_atomic(&dir.join(&name), &text).map_err(|e| Error::Internal(e.to_string()))?;
    }
    let back: Vec<Value> = all.iter().filter(|(k, _, _, v)| *v > since || changes.iter().any(|c| c.0 == *k)).map(|(k, v, c, _)| json!({ "key": k, "value": v, "clock": c })).collect();
    let answer = json!({ "version": version(db, &instance, &name)?, "taken": taken, "changes": back });
    drop(stmt);
    drop(cloud);
    // The web app's own settings (the person's look among them) change on their other devices at
    // once: each hears what changed, in the order it was taken, and from which device.
    if taken > 0 && name == WEB {
        let who = session(&app.cloud, &headers)?;
        if let Ok(i) = app.rivetings.instance(&who) {
            i.events.send(json!({ "type": "web-settings", "device": who.device, "changes": took }));
        }
    }
    Ok(Json(answer))
}

#[cfg(test)]
mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use serde_json::json;

    fn owner(addr: &str, code: &str) -> String {
        let (_, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        bearer(&owner["token"])
    }

    #[test]
    fn the_later_change_to_a_key_wins_and_the_server_keeps_a_plain_file() {
        let (addr, code, data) = start_in("settings-sync");
        let auth = owner(&addr, &code);
        let sync = |since: i64, changes: serde_json::Value| call(&addr, "POST", "/api/v1/settings/rivet-terminal/changes", &[("Authorization", &auth)], Some(json!({ "since": since, "changes": changes })));
        let (s, _, b) = sync(0, json!([{ "key": "font_size", "value": "14", "clock": "1764000000000.0000.laptop" }, { "key": "scheme", "value": "Rivet Night", "clock": "1764000000000.0001.laptop" }]));
        assert_eq!((s, b["version"].as_i64(), b["taken"].as_i64()), (200, Some(2), Some(2)));

        // A later change wins; an older one loses and is told the value kept.
        let (_, _, b) = sync(2, json!([{ "key": "font_size", "value": "16", "clock": "1764000005000.0000.desk" }]));
        assert_eq!(b["changes"], json!([{ "key": "font_size", "value": "16", "clock": "1764000005000.0000.desk" }]));
        let (_, _, b) = sync(3, json!([{ "key": "font_size", "value": "12", "clock": "1764000001000.0000.laptop" }]));
        assert_eq!((b["taken"].as_i64(), b["changes"][0]["value"].as_str()), (Some(0), Some("16")));
        let (_, _, b) = sync(0, json!([]));
        assert_eq!(b["changes"].as_array().unwrap().len(), 2, "a computer joining gets every key");

        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::read_to_string(home.join("settings/rivet-terminal")).unwrap(), "font_size=16\nscheme=Rivet Night\n");
        let (_, _, list) = call(&addr, "GET", "/api/v1/settings", &[("Authorization", &auth)], None);
        assert_eq!(list["apps"], json!([{ "app": "rivet-terminal", "keys": 2, "version": 3 }]));

        // A clock far in the future is brought back to the server's time, so it can't keep winning.
        let (_, _, b) = sync(3, json!([{ "key": "scheme", "value": "Ahead", "clock": "9999999999999.0000.broken" }]));
        assert!(b["changes"][0]["clock"].as_str().unwrap() < "2000000000000", "{b}");

        // What isn't a setting, and who can't sync.
        for bad in [json!([{ "key": "a=b", "value": "1", "clock": "1764000000000.0000.x" }]), json!([{ "key": "a", "value": "1\n2", "clock": "1764000000000.0000.x" }]), json!([{ "key": "a", "value": "1", "clock": "yesterday" }])] {
            assert_eq!(sync(0, bad.clone()).0, 400, "{bad}");
        }
        assert_eq!(call(&addr, "POST", "/api/v1/settings/Not-An-App/changes", &[("Authorization", &auth)], Some(json!({ "changes": [] }))).0, 404);
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &auth)], Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        assert_eq!(call(&addr, "GET", "/api/v1/settings", &[("Authorization", &bearer(&phone["token"]))], None).0, 403);
    }

    #[test]
    fn a_phone_syncs_the_web_apps_settings_and_no_others() {
        let (addr, code, _) = start_in("settings-web");
        let auth = owner(&addr, &code);
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &auth)], Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        let phone = bearer(&phone["token"]);
        let off = json!({ "since": 0, "changes": [{ "key": "board", "value": "off", "clock": "1764000000000.0000.pixel" }] });
        let (s, _, b) = call(&addr, "POST", "/api/v1/settings/rivet-cloud-web/changes", &[("Authorization", &phone)], Some(off));
        assert_eq!((s, b["taken"].as_i64()), (200, Some(1)));
        let (_, _, b) = call(&addr, "POST", "/api/v1/settings/rivet-cloud-web/changes", &[("Authorization", &auth)], Some(json!({ "since": 0, "changes": [] })));
        assert_eq!(b["changes"], json!([{ "key": "board", "value": "off", "clock": "1764000000000.0000.pixel" }]), "the computer sees the phone's switch");
        assert_eq!(call(&addr, "POST", "/api/v1/settings/rivet-terminal/changes", &[("Authorization", &phone)], Some(json!({ "changes": [] }))).0, 403);
    }

    #[test]
    fn every_device_reads_the_look_the_computers_sync() {
        let (addr, code, _) = start_in("settings-look");
        let auth = owner(&addr, &code);
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &auth)], Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        let phone = bearer(&phone["token"]);
        assert_eq!(call(&addr, "GET", "/api/v1/settings/look", &[("Authorization", &phone)], None).2, json!({}), "nothing synced yet");

        let sync = |app: &str, changes: serde_json::Value| call(&addr, "POST", &format!("/api/v1/settings/{app}/changes"), &[("Authorization", &auth)], Some(json!({ "since": 0, "changes": changes })));
        sync("rivet-notes", json!([{ "key": "theme", "value": "dark", "clock": "1764000000000.0000.laptop" }, { "key": "accent", "value": "#3584E4", "clock": "1764000000000.0001.laptop" }, { "key": "style", "value": "retro", "clock": "1764000000000.0002.laptop" }]));
        // Later, Rivet Terminal on another computer: light, and a style left to the desktop.
        sync("rivet-terminal", json!([{ "key": "theme", "value": "light", "clock": "1764000009000.0000.desk" }, { "key": "style", "value": "follow", "clock": "1764000009000.0001.desk" }, { "key": "font_size", "value": "14", "clock": "1764000009000.0002.desk" }]));
        // The web app's own settings aren't a computer's look.
        call(&addr, "POST", "/api/v1/settings/rivet-cloud-web/changes", &[("Authorization", &phone)], Some(json!({ "since": 0, "changes": [{ "key": "theme", "value": "dark", "clock": "1764000099000.0000.pixel" }] })));
        let (s, _, look) = call(&addr, "GET", "/api/v1/settings/look", &[("Authorization", &phone)], None);
        assert_eq!((s, look), (200, json!({ "theme": "light", "accent": "#3584e4", "style": "retro", "app": "rivet-terminal" })));
        assert_eq!(call(&addr, "GET", "/api/v1/settings/look", &[], None).0, 401);
    }
}
