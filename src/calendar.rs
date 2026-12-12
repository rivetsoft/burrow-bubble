//! Writes for the web Calendar. Reading stays in `dav` (the phone's agenda). Creating, changing
//! and deleting go through `rivet-cal`, which keeps the `.ics` files, so the web page never
//! parses a calendar itself. The server's lock is held only to find the person's folder and check
//! their storage, never while the files are read and written.

use crate::auth::Error;
use crate::http::{self, App};
use crate::store;
use axum::Router;
use axum::extract::{Json, Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use chrono::{NaiveDate, NaiveDateTime};
use rivet_cal::face;
use rivet_cal::{Event, Store, When};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/calendar/face", get(face_json))
        .route("/api/v1/calendar/events", post(create))
        .route("/api/v1/calendar/events/{cal}/{uid}", axum::routing::put(change).delete(remove))
        .route("/api/v1/calendar/calendars/{id}", axum::routing::patch(recolor))
        .route("/api/v1/calendar/sync", post(sync_now))
}

async fn face_json() -> Json<Value> {
    Json(face::json())
}

fn plain(s: &str) -> bool {
    !s.is_empty() && s.len() <= 120 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.' || b == b'@') && !s.contains("..")
}

/// The person's folder of calendars, with Personal made in it the first time. `incoming` is what
/// a write adds, checked against their storage; None for a delete.
fn own_dir(app: &App, who: &crate::auth::Session, incoming: Option<u64>) -> Result<PathBuf, Error> {
    let id = who.instance.clone().ok_or(Error::NotFound)?;
    if let Some(bytes) = incoming {
        crate::people::room_for(&app.cloud, &id, bytes)?;
    }
    let data = http::lock_cloud(&app.cloud).data.clone();
    let root = store::instance_dir(&data, &id).join("calendars");
    if !root.join("personal").is_dir() {
        let first = root.join("personal");
        store::make_private_dir(&first).map_err(Error::Internal)?;
        std::fs::write(first.join("displayname"), "Personal").map_err(|e| Error::Internal(e.to_string()))?;
        std::fs::write(first.join("color"), "#7287fd").map_err(|e| Error::Internal(e.to_string()))?;
    }
    Ok(root)
}

fn calendar_dir(root: &Path, id: &str) -> Result<PathBuf, Error> {
    if !plain(id) {
        return Err(Error::NotFound);
    }
    let dir = root.join(id);
    if !dir.is_dir() || dir.join(".read-only").exists() {
        return Err(Error::NotFound);
    }
    Ok(dir)
}

fn text<'a>(body: &'a Value, key: &str) -> &'a str {
    body.get(key).and_then(Value::as_str).unwrap_or("")
}

fn when_of(body: &Value, key: &str, all_day: bool, zone: &str) -> Result<When, Error> {
    let raw = text(body, key);
    if all_day {
        let date = NaiveDate::parse_from_str(raw, "%Y-%m-%d").map_err(|_| Error::BadRequest("Use a date, like 2026-12-08.".into()))?;
        return Ok(When::Date(date));
    }
    let t = NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M").or_else(|_| NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S")).map_err(|_| Error::BadRequest("Use a time, like 2026-12-08T15:00.".into()))?;
    if zone.is_empty() { Ok(When::Floating(t)) } else { Ok(When::Zoned(t, zone.to_string())) }
}

fn event_from(body: &Value, uid: Option<String>) -> Result<Event, Error> {
    let all_day = body.get("all_day").and_then(Value::as_bool).unwrap_or(false);
    let zone = text(body, "zone").trim().to_string();
    let start = when_of(body, "start", all_day, &zone)?;
    let end = when_of(body, "end", all_day, &zone)?;
    let mut ev = Event::new(text(body, "summary").trim(), start, end);
    if let Some(uid) = uid {
        ev.uid = uid;
    }
    ev.location = text(body, "location").trim().to_string();
    ev.description = text(body, "description").trim().to_string();
    let repeat = text(body, "repeat");
    ev.rrule = face::repeat_rule(if repeat.is_empty() { "never" } else { repeat }, body.get("rule").and_then(Value::as_str));
    if text(body, "scope") == "one" {
        ev.recurrence_id = Some(when_of(body, "original", all_day, &zone).unwrap_or(ev.start.clone()));
    }
    Ok(ev)
}

async fn create(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<(StatusCode, Json<Value>), Error> {
    let who = http::session(&app.cloud, &headers)?;
    let root = own_dir(&app, &who, Some(body.to_string().len() as u64))?;
    let cal = text(&body, "calendar");
    let dir = calendar_dir(&root, cal)?;
    let ev = event_from(&body, None)?;
    if ev.summary.is_empty() {
        return Err(Error::BadRequest("An event needs a title.".into()));
    }
    let mut store = Store::open(&root);
    let uid = ev.uid.clone();
    store.save(&dir, &ev).map_err(|e| Error::Internal(e.to_string()))?;
    Ok((StatusCode::CREATED, Json(json!({ "uid": uid, "calendar": cal }))))
}

async fn change(State(app): State<App>, headers: HeaderMap, UrlPath((cal, uid)): UrlPath<(String, String)>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let who = http::session(&app.cloud, &headers)?;
    if !plain(&uid) {
        return Err(Error::NotFound);
    }
    let root = own_dir(&app, &who, Some(body.to_string().len() as u64))?;
    let dir = calendar_dir(&root, &cal)?;
    let mut ev = event_from(&body, Some(uid))?;
    if ev.summary.is_empty() {
        return Err(Error::BadRequest("An event needs a title.".into()));
    }
    let mut store = Store::open(&root);
    if text(&body, "scope") == "all" {
        ev.recurrence_id = None;
    }
    store.save(&dir, &ev).map_err(|e| Error::Internal(e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(State(app): State<App>, headers: HeaderMap, UrlPath((cal, uid)): UrlPath<(String, String)>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let who = http::session(&app.cloud, &headers)?;
    if !plain(&uid) {
        return Err(Error::NotFound);
    }
    let root = own_dir(&app, &who, None)?;
    let dir = calendar_dir(&root, &cal)?;
    let mut store = Store::open(&root);
    if text(&body, "scope") == "one" {
        let all_day = body.get("all_day").and_then(Value::as_bool).unwrap_or(false);
        let original = when_of(&body, "original", all_day, text(&body, "zone"))?;
        store.delete_occurrence(&dir, &uid, &original).map_err(|e| Error::Internal(e.to_string()))?;
    } else {
        store.delete(&dir, &uid).map_err(|e| Error::Internal(e.to_string()))?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn recolor(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let who = http::session(&app.cloud, &headers)?;
    let root = own_dir(&app, &who, Some(body.to_string().len() as u64))?;
    let dir = calendar_dir(&root, &id)?;
    let name = text(&body, "name").trim().to_string();
    let color = text(&body, "color");
    let rgb = store_color(color).ok_or_else(|| Error::BadRequest("Use a color like #7287fd.".into()))?;
    let mut s = Store::open(&root);
    let current = s.calendars.iter().find(|c| c.dir == dir).map(|c| c.name.clone()).unwrap_or_else(|| id.clone());
    s.set_calendar(&dir, if name.is_empty() { &current } else { &name }, rgb).map_err(|e| Error::Internal(e.to_string()))?;
    Ok(StatusCode::NO_CONTENT)
}

fn store_color(s: &str) -> Option<[u8; 3]> {
    let s = s.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    Some([u8::from_str_radix(&s[0..2], 16).ok()?, u8::from_str_radix(&s[2..4], 16).ok()?, u8::from_str_radix(&s[4..6], 16).ok()?])
}

async fn sync_now(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let who = http::session(&app.cloud, &headers)?;
    let Some(sealer) = crate::integrations::Sealer::from_env() else {
        return Err(Error::BadRequest("This server can't open account sign-ins until its owner sets a key.".into()));
    };
    let dir = {
        let cloud = http::lock_cloud(&app.cloud);
        let id = who.instance.clone().ok_or(Error::NotFound)?;
        store::instance_dir(&cloud.data, &id)
    };
    crate::cal_accounts::sync_instance_now(&dir, &sealer, http::now()).map_err(Error::BadRequest)?;
    let accounts: Vec<Value> = crate::cal_accounts::list_json(&dir);
    Ok(Json(json!({ "accounts": accounts })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_is_saved_moved_and_deleted_through_the_store() {
        let root = std::env::temp_dir().join(format!("burrow-bubble-cal-edit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut store = Store::open(&root);
        let dir = store.create_calendar("Personal", face::COLORS[0]).unwrap();
        let id = dir.file_name().unwrap().to_string_lossy().into_owned();
        let body = json!({"summary": "Standup", "start": "2026-12-08T15:00", "end": "2026-12-08T15:30", "zone": "America/Detroit", "repeat": "weekly", "all_day": false, "calendar": id});
        let ev = event_from(&body, None).unwrap();
        assert_eq!(ev.rrule.as_deref(), Some("FREQ=WEEKLY"));
        assert!(matches!(ev.start, When::Zoned(_, ref z) if z == "America/Detroit"));
        store.save(&dir, &ev).unwrap();
        let moved = json!({"summary": "Standup later", "start": "2026-12-08T16:00", "end": "2026-12-08T16:30", "zone": "America/Detroit", "repeat": "weekly"});
        let mut ev = event_from(&moved, Some(ev.uid.clone())).unwrap();
        ev.rrule = face::repeat_rule("weekly", None);
        store.save(&dir, &ev).unwrap();
        let again = Store::open(&root);
        let saved = again.calendars[0].items.iter().flat_map(|i| i.events.iter()).find(|e| e.uid == ev.uid).unwrap();
        assert_eq!(saved.summary, "Standup later");
        let mut store = Store::open(&root);
        store.delete(&dir, &ev.uid).unwrap();
        assert!(Store::open(&root).calendars[0].items.iter().all(|i| i.events.iter().all(|e| e.uid != ev.uid)));
        let _ = std::fs::remove_dir_all(&root);
    }
}
