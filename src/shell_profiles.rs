//! Rivet Shell profiles: named snapshots of a computer's Rivet Shell setup (its panels, dock,
//! widgets, launcher, look, wallpaper and plugin choices), saved from one computer and pulled
//! down on another. Each is the profile file Rivet Shell exports, kept in the person's instance
//! (instances/<id>/shell-profiles/<profile>.json) with a small record beside it (<profile>.meta:
//! its name, the computer it came from, when, and its size), so the list never reads the files.
//! Only a computer saves one; any of the person's devices lists and deletes them, and a guest,
//! who has no instance, has none. This is apart from settings sync: nothing here changes a
//! computer until the person pulls a profile down and applies it in Rivet Shell.

use crate::auth::{Error, Scope};
use crate::http::{App, lock_cloud, now, session};
use crate::store;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Json, Path, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{Map, Value, json};

/// The largest profile kept: a wallpaper of 20 MB and two icons, as base64, with room to spare.
pub(crate) const MAX_PROFILE: usize = 40 * 1024 * 1024;
const MAX_BODY: usize = MAX_PROFILE + 1024 * 1024;
const MAX_PROFILES: usize = 30;
const MAX_NAME: usize = 60;
const MAX_SETTINGS: usize = 512 * 1024;
const KIND: &str = "rivet-shell-profile";
/// The settings whose picture may go along in a profile.
const PICTURES: &[&str] = &["wallpaper", "launcher_custom", "appmenu_custom"];

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/shell-profiles", get(list).post(save)).route("/api/v1/shell-profiles/{id}", get(fetch).delete(remove)).layer(DefaultBodyLimit::max(MAX_BODY))
}

/// The instance whose profiles a device reaches, and the device's name: a computer's to save,
/// any of the person's devices' to list, fetch and delete.
fn mine(app: &App, headers: &HeaderMap, saving: bool) -> Result<(std::path::PathBuf, String, String), Error> {
    let who = session(&app.cloud, headers)?;
    if saving && who.scope != Scope::Full {
        return Err(Error::Forbidden("Save a profile from Rivet Shell on a computer.".into()));
    }
    let instance = who.instance.ok_or_else(|| Error::Forbidden("Shell profiles are kept in a Burrow of your own, and a guest has none.".into()))?;
    let dir = store::instance_dir(&lock_cloud(&app.cloud).data, &instance).join("shell-profiles");
    Ok((dir, instance, who.device_name))
}

/// A profile's id as the server makes them: 32 lowercase hex digits.
fn id_ok(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn new_id() -> String {
    let mut b = [0u8; 16];
    SystemRandom::new().fill(&mut b).expect("the system's random numbers");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// A name on one line, without control characters, at most `most` characters.
fn one_line(v: &str, most: usize) -> String {
    v.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").chars().take(most).collect()
}

fn is_base64(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

/// The profile as it's kept: only the fields Rivet Shell writes, each checked, with the name
/// given, the computer it came from and the server's time.
fn checked(body: &Value, computer: &str, made: i64) -> Result<(String, Value), Error> {
    let bad = |m: &str| Error::BadRequest(m.to_string());
    let o = body.as_object().ok_or_else(|| bad("Send a Rivet Shell profile."))?;
    if o.get("kind").and_then(Value::as_str) != Some(KIND) || !o.get("format").and_then(Value::as_u64).is_some_and(|f| (1..=99).contains(&f)) {
        return Err(bad("That isn't a Rivet Shell profile."));
    }
    let raw = o.get("name").and_then(Value::as_str).unwrap_or_default();
    let name = one_line(raw, MAX_NAME + 1);
    if name.is_empty() || name.chars().count() > MAX_NAME {
        return Err(bad("Name the profile in up to 60 characters."));
    }
    let settings = o.get("settings").and_then(Value::as_str).ok_or_else(|| bad("That profile has no settings."))?;
    if settings.len() > MAX_SETTINGS {
        return Err(bad("That profile's settings are too long."));
    }
    let mut pictures = Map::new();
    for (k, p) in o.get("pictures").and_then(Value::as_object).into_iter().flatten() {
        let (Some(file), Some(data)) = (p.get("name").and_then(Value::as_str), p.get("data").and_then(Value::as_str)) else { return Err(bad("A picture in that profile has no name or data.")) };
        if !PICTURES.contains(&k.as_str()) || file.len() > 200 || !is_base64(data) {
            return Err(bad("That profile has a picture Rivet Shell doesn't take."));
        }
        pictures.insert(k.clone(), json!({ "name": one_line(file, 120), "data": data }));
    }
    let strings = |k: &str, most: usize| -> Vec<Value> { o.get(k).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).take(most).map(|s| Value::String(one_line(s, 64))).collect() };
    let word = |k: &str| o.get(k).and_then(Value::as_str).filter(|s| s.len() <= 16 && s.bytes().all(|b| b.is_ascii_lowercase())).map(str::to_string);
    let kept = json!({
        "kind": KIND,
        "format": o["format"],
        "name": name,
        "computer": one_line(computer, MAX_NAME),
        "made": made,
        "style": word("style"),
        "strength": word("strength"),
        "screens": strings("screens", 16),
        "settings": settings,
        "pictures": pictures,
        "left": strings("left", PICTURES.len()),
    });
    Ok((name, kept))
}

/// The profiles' records in a folder, newest first.
fn records(dir: &std::path::Path) -> Vec<Value> {
    let mut out: Vec<Value> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let id = name.strip_suffix(".meta").filter(|id| id_ok(id))?;
            let v: Value = serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()?;
            (v["id"].as_str() == Some(id)).then_some(v)
        })
        .collect();
    out.sort_by(|a, b| b["made"].as_i64().cmp(&a["made"].as_i64()).then_with(|| a["name"].as_str().cmp(&b["name"].as_str())));
    out
}

fn forget(dir: &std::path::Path, id: &str) -> bool {
    let had = dir.join(format!("{id}.meta")).is_file();
    let _ = std::fs::remove_file(dir.join(format!("{id}.meta")));
    let _ = std::fs::remove_file(dir.join(format!("{id}.json")));
    had
}

/// The person's profiles: each one's id, name, the computer it came from, when and its size.
async fn list(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let (dir, _, _) = mine(&app, &headers, false)?;
    Ok(Json(json!({ "profiles": records(&dir) })))
}

/// Saves a profile from a computer. One with the same name is replaced.
async fn save(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let (dir, instance, computer) = mine(&app, &headers, true)?;
    let (name, kept) = checked(&body, &computer, now())?;
    let text = kept.to_string();
    if text.len() > MAX_PROFILE {
        return Err(Error::BadRequest("That profile is too big. Choose a smaller wallpaper and save it again.".into()));
    }
    let all = records(&dir);
    let same: Vec<String> = all.iter().filter(|r| r["name"].as_str().is_some_and(|n| n.to_lowercase() == name.to_lowercase())).filter_map(|r| r["id"].as_str().map(str::to_string)).collect();
    if all.len() - same.len() >= MAX_PROFILES {
        return Err(Error::Conflict(format!("You have {MAX_PROFILES} profiles here. Delete one, then save again.")));
    }
    lock_cloud(&app.cloud).has_room_for(&instance, text.len() as u64)?;
    store::make_private_dir(&dir).map_err(Error::Internal)?;
    let id = new_id();
    let record = json!({ "id": id, "name": name, "computer": kept["computer"], "made": kept["made"], "size": text.len() });
    rivet_marks::write_atomic(&dir.join(format!("{id}.json")), &text).map_err(|e| Error::Internal(e.to_string()))?;
    rivet_marks::write_atomic(&dir.join(format!("{id}.meta")), &record.to_string()).map_err(|e| Error::Internal(e.to_string()))?;
    for old in same {
        forget(&dir, &old);
    }
    Ok(Json(record))
}

/// One profile, as it was saved.
async fn fetch(State(app): State<App>, headers: HeaderMap, Path(id): Path<String>) -> Result<Response, Error> {
    let (dir, _, _) = mine(&app, &headers, false)?;
    if !id_ok(&id) {
        return Err(Error::NotFound);
    }
    let bytes = std::fs::read(dir.join(format!("{id}.json"))).map_err(|_| Error::NotFound)?;
    Ok(([(header::CONTENT_TYPE, "application/json")], bytes).into_response())
}

async fn remove(State(app): State<App>, headers: HeaderMap, Path(id): Path<String>) -> Result<Json<Value>, Error> {
    let (dir, _, _) = mine(&app, &headers, false)?;
    if !id_ok(&id) || !forget(&dir, &id) {
        return Err(Error::NotFound);
    }
    Ok(Json(json!({ "deleted": id })))
}

#[cfg(test)]
mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use serde_json::{Value, json};

    fn owner(addr: &str, code: &str) -> String {
        let (_, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        bearer(&owner["token"])
    }

    fn profile(name: &str) -> Value {
        json!({
            "kind": "rivet-shell-profile", "format": 1, "name": name, "computer": "made up", "made": 1,
            "style": "retro", "strength": "loud", "screens": ["DP-1"],
            "settings": "accent=#3584e4\npanel_count=1\n",
            "pictures": { "wallpaper": { "name": "hills.png", "data": "iVBORw0KGgo=" } },
            "extra": "dropped",
        })
    }

    #[test]
    fn a_computer_saves_lists_fetches_replaces_and_deletes_its_profiles() {
        let (addr, code, data) = start_in("shell-profiles");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let (s, _, list) = call(&addr, "GET", "/api/v1/shell-profiles", &a, None);
        assert_eq!((s, list), (200, json!({ "profiles": [] })));

        let (s, _, desk) = call(&addr, "POST", "/api/v1/shell-profiles", &a, Some(profile("  Desk\n")));
        assert_eq!((s, desk["name"].as_str(), desk["computer"].as_str()), (200, Some("Desk"), Some("Latitude")), "{desk}");
        let id = desk["id"].as_str().unwrap().to_string();
        let (s, _, kept) = call(&addr, "GET", &format!("/api/v1/shell-profiles/{id}"), &a, None);
        assert_eq!((s, kept["computer"].as_str(), kept["settings"].as_str()), (200, Some("Latitude"), Some("accent=#3584e4\npanel_count=1\n")), "the computer is the device that saved it, whatever the profile says");
        assert_eq!(kept["pictures"]["wallpaper"]["data"], "iVBORw0KGgo=");
        assert!(kept.get("extra").is_none(), "only what Rivet Shell writes is kept");
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        assert!(home.join(format!("shell-profiles/{id}.json")).is_file(), "kept in the person's instance");

        // The same name again replaces it; another name is another profile.
        let (_, _, again) = call(&addr, "POST", "/api/v1/shell-profiles", &a, Some(profile("desk")));
        call(&addr, "POST", "/api/v1/shell-profiles", &a, Some(profile("Laptop")));
        let (_, _, list) = call(&addr, "GET", "/api/v1/shell-profiles", &a, None);
        let names: Vec<&str> = list["profiles"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect();
        assert_eq!(names.len(), 2, "{list}");
        assert!(names.contains(&"desk") && names.contains(&"Laptop"));
        assert_eq!(call(&addr, "GET", &format!("/api/v1/shell-profiles/{id}"), &a, None).0, 404, "the one replaced is gone");

        let gone = again["id"].as_str().unwrap();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shell-profiles/{gone}"), &a, None).0, 200);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shell-profiles/{gone}"), &a, None).0, 404);
        assert_eq!(call(&addr, "GET", "/api/v1/shell-profiles", &a, None).2["profiles"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn what_isnt_a_profile_is_refused() {
        let (addr, code, data) = start_in("shell-profiles-bad");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let with = |k: &str, v: Value| {
            let mut p = profile("Desk");
            p[k] = v;
            p
        };
        for bad in [
            json!("text"),
            with("kind", json!("rivet-notes")),
            with("format", json!(0)),
            with("name", json!("")),
            with("name", json!("x".repeat(61))),
            with("settings", json!(null)),
            with("settings", json!("a".repeat(600 * 1024))),
            with("pictures", json!({ "lock_cmd": { "name": "x.png", "data": "AAAA" } })),
            with("pictures", json!({ "wallpaper": { "name": "x.png", "data": "<script>" } })),
        ] {
            assert_eq!(call(&addr, "POST", "/api/v1/shell-profiles", &a, Some(bad.clone())).0, 400, "{}", &bad.to_string()[..bad.to_string().len().min(200)]);
        }
        for path in ["/api/v1/shell-profiles/..%2F..%2Fburrow-bubble.db", "/api/v1/shell-profiles/0123456789abcdef0123456789ABCDEF", "/api/v1/shell-profiles/nope"] {
            assert_eq!(call(&addr, "GET", path, &a, None).0, 404, "{path}");
            assert_eq!(call(&addr, "DELETE", path, &a, None).0, 404, "{path}");
        }
        assert!(data.join("burrow-bubble.db").is_file());
        assert_eq!(call(&addr, "GET", "/api/v1/shell-profiles", &[], None).0, 401);
    }

    #[test]
    fn one_persons_profiles_are_never_anothers() {
        let (addr, code, _) = start_in("shell-profiles-people");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let (_, _, desk) = call(&addr, "POST", "/api/v1/shell-profiles", &a, Some(profile("Desk")));
        let id = desk["id"].as_str().unwrap();

        // A teammate, with a Burrow of their own.
        let (_, _, inv) = call(&addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": "Sam", "hours": 24, "limits": {} })));
        let (s, _, sam) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "ThinkPad" })));
        assert_eq!(s, 201, "{inv} {sam}");
        let sam = bearer(&sam["token"]);
        let b = [("Authorization", sam.as_str())];
        assert_eq!(call(&addr, "GET", "/api/v1/shell-profiles", &b, None).2, json!({ "profiles": [] }));
        assert_eq!(call(&addr, "GET", &format!("/api/v1/shell-profiles/{id}"), &b, None).0, 404);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shell-profiles/{id}"), &b, None).0, 404);
        call(&addr, "POST", "/api/v1/shell-profiles", &b, Some(profile("Desk")));
        let mine = call(&addr, "GET", "/api/v1/shell-profiles", &a, None).2;
        assert_eq!(mine["profiles"].as_array().unwrap().len(), 1, "Sam's Desk replaces nothing of Aaron's: {mine}");
        assert_eq!(mine["profiles"][0]["id"].as_str(), Some(id));

        // A phone lists and deletes, but doesn't save.
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        let phone = bearer(&phone["token"]);
        let c = [("Authorization", phone.as_str())];
        assert_eq!(call(&addr, "POST", "/api/v1/shell-profiles", &c, Some(profile("Phone"))).0, 403);
        assert_eq!(call(&addr, "GET", "/api/v1/shell-profiles", &c, None).2["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shell-profiles/{id}"), &c, None).0, 200);
    }
}
