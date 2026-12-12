//! Bookmarks: Rivet Bookmarks' groups and links synced between a person's computers, the start
//! page drawn from them at /start for any browser, and the list the phone app's Bookmarks tab
//! shows, whose edits come back through the same changes as a computer's.
//!
//! The server keeps each field of each group and link with the clock it was written at
//! (rivet-marks' sync), and writes the person's file from them, in Rivet Bookmarks' own format, to
//! instances/<id>/bookmarks/bookmarks. A device sends what changed on it and gets back every field
//! that changed since its last sync; a field keeps the value with the later clock. A clock more
//! than a minute ahead of the server's is moved back to the server's time, so a device whose time
//! is wrong can't keep winning.
//!
//! A group someone shares stays in their records and file. The person it's shared with gets it
//! through the share, checked on every request: in their list and start page, named with who
//! shared it, and at /api/v1/shared-bookmarks/<share>/changes, which changes only that group's
//! links, only on a share to edit, and counts toward the sharer's storage.

use crate::auth::{Cloud, Error, Session};
use crate::http::{App, lock_cloud, now, session};
use crate::shares::Grant;
use crate::store;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Json, Path, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{delete, get, post};
use rivet_marks::sync::{self, Change, Clock, Records};
use rivet_marks::{Book, Group};
use rusqlite::{Connection, params};
use serde_json::{Value, json};

/// A first sync of a few thousand bookmarks fits.
const MAX_BODY: usize = 4 * 1024 * 1024;
const MAX_CHANGES: usize = 20_000;
const MAX_VALUE: usize = 4096;
/// How far ahead of the server's clock a device's may be, in milliseconds.
const AHEAD: u64 = 60_000;

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/bookmarks", get(list))
        .route("/api/v1/bookmarks/changes", post(sync_with))
        .route("/api/v1/shared-bookmarks/{share}/changes", post(shared_sync))
        .route("/api/v1/start-links", get(links).post(make_link))
        .route("/api/v1/start-links/{id}", delete(revoke_link))
        .route("/start", get(start))
        .route("/start/stamp", get(start_stamp))
        .route("/start/{secret}", get(start_shared))
        .route("/start/{secret}/stamp", get(shared_stamp))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

fn records(db: &Connection, instance: &str) -> Result<Records, Error> {
    let mut stmt = db.prepare("SELECT record, field, value, clock FROM bookmark_fields WHERE instance = ?1")?;
    let mut out = Records::new();
    for row in stmt.query_map([instance], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))? {
        let (record, field, value, clock) = row?;
        out.entry(record).or_default().insert(field, (value, clock));
    }
    Ok(out)
}

fn version(db: &Connection, instance: &str) -> Result<i64, Error> {
    Ok(db.query_row("SELECT COALESCE(MAX(version), 0) FROM bookmark_fields WHERE instance = ?1", [instance], |r| r.get(0))?)
}

pub(crate) fn book(db: &Connection, instance: &str) -> Result<Book, Error> {
    Ok(sync::build(&records(db, instance)?, &Book::default()))
}

/// A bookmark group's name in someone's bookmarks; None when there's no such group.
pub(crate) fn group_name(db: &Connection, instance: &str, id: &str) -> Option<String> {
    Some(book(db, instance).ok()?.groups.into_iter().find(|g| g.id == id)?.name)
}

/// The groups shared with this person that are still there, each with its share's id and grant.
fn lent(cloud: &Cloud, who: &Session) -> Result<Vec<(String, Grant, Group)>, Error> {
    let mut out = Vec::new();
    for (id, g) in cloud.shared_with(&who.person, "bookmarks")? {
        if let Some(group) = book(cloud.db(), &g.instance)?.groups.into_iter().find(|x| x.id == g.thing) {
            out.push((id, g, group));
        }
    }
    Ok(out)
}

fn group_json(g: &Group, ai: bool) -> Value {
    json!({ "id": g.id, "name": g.name, "icon": g.icon, "ai": ai, "links": g.links.iter().map(|l| json!({ "id": l.id, "name": l.name, "title": l.title(), "url": l.url, "note": l.note, "host": l.host(), "tags": l.tags, "favorite": l.favorite })).collect::<Vec<_>>() })
}

fn latest_clock(db: &Connection, instance: &str) -> Result<String, Error> {
    Ok(db.query_row("SELECT COALESCE(MAX(clock), '') FROM bookmark_fields WHERE instance = ?1", [instance], |r| r.get(0))?)
}

fn change_of(v: &Value, now_ms: u64) -> Option<Change> {
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let (record, field, value, clock) = (text("record")?, text("field")?, text("value")?, text("clock")?);
    if !sync::allowed(&record, &field) || value.len() > MAX_VALUE || value.chars().any(char::is_control) {
        return None;
    }
    let mut c = Clock::parse(&clock).filter(|c| !c.device.is_empty() && c.device.len() <= 64)?;
    if c.ms > now_ms + AHEAD {
        c.ms = now_ms;
    }
    Some(Change { record, field, value, clock: c.text() })
}

/// The changes a request sends, each checked.
fn changes_in(body: &Value) -> Result<Vec<Change>, Error> {
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let sent = body.get("changes").and_then(Value::as_array).cloned().unwrap_or_default();
    if sent.len() > MAX_CHANGES {
        return Err(Error::BadRequest(format!("Send at most {MAX_CHANGES} changes at once.")));
    }
    sent.iter().map(|c| change_of(c, now_ms)).collect::<Option<_>>().ok_or_else(|| Error::BadRequest("A change isn't one this server keeps.".into()))
}

/// Keeps the changes newer than what an instance has, and writes its file again. Gives how many
/// were kept.
pub(crate) fn take(cloud: &Cloud, instance: &str, changes: &[Change]) -> Result<usize, Error> {
    let db = cloud.db();
    let tx = db.unchecked_transaction()?;
    let mut next = version(db, instance)? + 1;
    let mut taken = 0;
    for c in changes {
        let current: Option<String> = db.query_row("SELECT clock FROM bookmark_fields WHERE instance = ?1 AND record = ?2 AND field = ?3", params![instance, c.record, c.field], |r| r.get(0)).ok();
        if current.is_some_and(|cur| c.clock <= cur) {
            continue;
        }
        db.execute(
            "INSERT INTO bookmark_fields (instance, record, field, value, clock, version) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (instance, record, field) DO UPDATE SET value = excluded.value, clock = excluded.clock, version = excluded.version",
            params![instance, c.record, c.field, c.value, c.clock, next],
        )?;
        next += 1;
        taken += 1;
    }
    tx.commit()?;
    if taken > 0 {
        let dir = store::instance_dir(&cloud.data, instance).join("bookmarks");
        store::make_private_dir(&dir).map_err(Error::Internal)?;
        rivet_marks::write_atomic(&dir.join("bookmarks"), &book(db, instance)?.text()).map_err(|e| Error::Internal(e.to_string()))?;
    }
    Ok(taken)
}

/// What a sync's changes add, in bytes, as the person's storage counts them: only those the
/// server will take, so a device sending what's already here isn't refused when the person is full.
fn incoming(db: &Connection, instance: &str, changes: &[Change]) -> u64 {
    changes
        .iter()
        .filter(|c| {
            let current: Option<String> = db.query_row("SELECT clock FROM bookmark_fields WHERE instance = ?1 AND record = ?2 AND field = ?3", params![instance, c.record, c.field], |r| r.get(0)).ok();
            !current.is_some_and(|cur| c.clock <= cur)
        })
        .map(|c| (c.record.len() + c.field.len() + c.value.len() + c.clock.len()) as u64)
        .sum()
}

/// Takes a device's changes and answers with every field changed since its last sync.
async fn sync_with(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let who = session(&app.cloud, &headers)?;
    let instance = who.instance.ok_or(Error::NotFound)?;
    let changes = changes_in(&body)?;
    let since = body.get("since").and_then(Value::as_i64).unwrap_or(0);
    let cloud = lock_cloud(&app.cloud);
    let adds = incoming(cloud.db(), &instance, &changes);
    if adds > 0 {
        cloud.has_room_for(&instance, adds)?;
    }
    let taken = take(&cloud, &instance, &changes)?;
    let db = cloud.db();
    let mut stmt = db.prepare("SELECT record, field, value, clock FROM bookmark_fields WHERE instance = ?1 AND version > ?2 ORDER BY version")?;
    let back: Vec<Value> = stmt.query_map(params![instance, since], |r| Ok(json!({ "record": r.get::<_, String>(0)?, "field": r.get::<_, String>(1)?, "value": r.get::<_, String>(2)?, "clock": r.get::<_, String>(3)? })))?.collect::<Result<_, _>>()?;
    Ok(Json(json!({ "version": version(db, &instance)?, "taken": taken, "changes": back })))
}

/// Changes to a group shared with this person, then the group's fields changed since. Only its
/// links change here, and only on a share to edit: its name, icon and place stay with the person
/// who shared it.
async fn shared_sync(State(app): State<App>, headers: HeaderMap, Path(share): Path<String>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let who = session(&app.cloud, &headers)?;
    let changes = changes_in(&body)?;
    let since = body.get("since").and_then(Value::as_i64).unwrap_or(0);
    let cloud = lock_cloud(&app.cloud);
    let g = cloud.granted(&who, &share, "bookmarks")?;
    group_name(cloud.db(), &g.instance, &g.thing).ok_or(Error::NotFound)?;
    let mut taken = 0;
    if !changes.is_empty() {
        if !g.edit {
            return Err(Error::Forbidden(format!("{} shared this group with you to read only, so it can't be changed.", g.by)));
        }
        let have = records(cloud.db(), &g.instance)?;
        for c in &changes {
            if !c.record.starts_with("l:") {
                return Err(Error::Forbidden(format!("Only {} can rename, reorder or remove this group.", g.by)));
            }
            // A link that's in the group, or a new one going into it, and staying there.
            let inside = match have.get(&c.record).and_then(|f| f.get("group")) {
                Some((group, _)) => *group == g.thing,
                None => changes.iter().any(|o| o.record == c.record && o.field == "group" && o.value == g.thing),
            };
            if !inside || (c.field == "group" && c.value != g.thing) {
                return Err(Error::Forbidden("Only the links in the group shared with you can be changed here.".into()));
            }
        }
        cloud.has_room_for(&g.instance, incoming(cloud.db(), &g.instance, &changes)).map_err(|_| Error::Forbidden(format!("{}'s Burrow Bubble is full, so nothing more fits in what they share. Ask them to make room.", g.by)))?;
        taken = take(&cloud, &g.instance, &changes)?;
    }
    let db = cloud.db();
    let have = records(db, &g.instance)?;
    let group = format!("g:{}", g.thing);
    let ours = |record: &str| record == group || have.get(record).and_then(|f| f.get("group")).is_some_and(|(v, _)| *v == g.thing);
    let mut stmt = db.prepare("SELECT record, field, value, clock FROM bookmark_fields WHERE instance = ?1 AND version > ?2 ORDER BY version")?;
    let back: Vec<Value> = stmt
        .query_map(params![g.instance, since], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?)))?
        .filter_map(Result::ok)
        .filter(|(record, ..)| ours(record))
        .map(|(record, field, value, clock)| json!({ "record": record, "field": field, "value": value, "clock": clock }))
        .collect();
    Ok(Json(json!({ "version": version(db, &g.instance)?, "taken": taken, "changes": back })))
}

/// The bookmarks, for the phone app: groups with their links and ids, the version, and the latest
/// clock, which the phone's own clock starts after so its edits come after what it saw. Groups
/// shared with the person come in "shared", each with its share, who shared it and their access.
async fn list(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let who = session(&app.cloud, &headers)?;
    let cloud = lock_cloud(&app.cloud);
    let db = cloud.db();
    let mut shared = Vec::new();
    for (id, g, group) in lent(&cloud, &who)? {
        shared.push(json!({ "share": id, "by": g.by, "access": if g.edit { "edit" } else { "read" }, "clock": latest_clock(db, &g.instance)?, "group": group_json(&group, crate::ai::allowed(db, &cloud.data, &g.instance, "bookmarks", &group.id)) }));
    }
    // A guest has no bookmarks of their own, only the groups shared with them.
    let Some(instance) = &who.instance else { return Ok(Json(json!({ "groups": [], "version": 0, "clock": "", "shared": shared }))) };
    let groups: Vec<Value> = book(db, instance)?.groups.iter().map(|g| group_json(g, crate::ai::allowed(db, &cloud.data, instance, "bookmarks", &g.id))).collect();
    Ok(Json(json!({ "groups": groups, "version": version(db, instance)?, "clock": latest_clock(db, instance)?, "shared": shared })))
}

/// Rivet's own colors for the page, light and, when the browser asks, dark.
const VARS: &str = ":root{--bg:#f6f5f4;--card:#ffffff;--fg:#24232a;--weak:#6f6d75;--accent:#d53f8c;--on-accent:#ffffff;--line:#dcdce0;--ink:#24121b;--edge:#24121b;--b0:#d53f8c;--b1:#0084b8;--b2:#fff270;--on-b0:#ffffff;--on-b1:#ffffff;--on-b2:#24121b;color-scheme:light}@media (prefers-color-scheme: dark){:root{--bg:#1d1e23;--card:#26272d;--fg:#e6e5ea;--weak:#9c9aa3;--accent:#e07aab;--on-accent:#24121b;--line:#393a41;--ink:#000000;--edge:#e6e5ea;--b0:#d53f8c;--b1:#0084b8;--b2:#fff270;--on-b0:#ffffff;--on-b1:#ffffff;--on-b2:#24121b;color-scheme:dark}}";

fn page(book: &Book, stamp: &str, stamp_url: &str, uri: &Uri) -> Response {
    let retro = uri.query().unwrap_or("").split('&').any(|p| p == "look=retro");
    let look = rivet_marks::page::Look { vars: VARS.into(), retro, wallpaper: None };
    let none = |_: usize, _: usize, _: &rivet_marks::Link| None;
    let o = rivet_marks::page::Options { title: "Start", search: "https://duckduckgo.com/?q=%s", new_tab: false, favorites_first: false, stamp, stamp_url, favicon: "/app/icon.svg", icon: &none };
    let html = rivet_marks::page::page(book, &look, &o);
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-store"), (header::CONTENT_SECURITY_POLICY, rivet_marks::page::policy()), (header::REFERRER_POLICY, "no-referrer"), (header::X_FRAME_OPTIONS, "DENY")], html).into_response()
}

fn stamp_text(stamp: String) -> Response {
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "no-store")], stamp).into_response()
}

/// A person's start page: their own groups, then those shared with them, each named with who
/// shared it, and the stamp that changes when any of them does.
fn own_page(cloud: &Cloud, who: &Session) -> Result<(Book, String), Error> {
    let (mut b, mut stamp) = match &who.instance {
        Some(i) => (book(cloud.db(), i)?, version(cloud.db(), i)?.to_string()),
        None => (Book::default(), "0".to_string()),
    };
    for (_, g, mut group) in lent(cloud, who)? {
        stamp.push_str(&format!("-{}", version(cloud.db(), &g.instance)?));
        group.name = format!("{} ({})", group.name, g.by);
        b.groups.push(group);
    }
    Ok((b, stamp))
}

/// The start page for a paired browser; any other goes to the server's page to pair.
async fn start(State(app): State<App>, headers: HeaderMap, uri: Uri) -> Response {
    let Ok(who) = session(&app.cloud, &headers) else { return Redirect::to("/").into_response() };
    match own_page(&lock_cloud(&app.cloud), &who) {
        Ok((b, stamp)) => page(&b, &stamp, "/start/stamp", &uri),
        Err(e) => e.into_response(),
    }
}

async fn start_stamp(State(app): State<App>, headers: HeaderMap) -> Result<Response, Error> {
    let who = session(&app.cloud, &headers)?;
    Ok(stamp_text(own_page(&lock_cloud(&app.cloud), &who)?.1))
}

/// The start page through a link made for a browser that isn't paired: read only.
async fn start_shared(State(app): State<App>, Path(secret): Path<String>, uri: Uri) -> Result<Response, Error> {
    let cloud = lock_cloud(&app.cloud);
    let instance = cloud.start_link_instance(&secret, now())?;
    let b = book(cloud.db(), &instance)?;
    Ok(page(&b, &version(cloud.db(), &instance)?.to_string(), &format!("/start/{secret}/stamp"), &uri))
}

async fn shared_stamp(State(app): State<App>, Path(secret): Path<String>) -> Result<Response, Error> {
    let cloud = lock_cloud(&app.cloud);
    let instance = cloud.start_link_instance(&secret, now())?;
    Ok(stamp_text(version(cloud.db(), &instance)?.to_string()))
}

async fn links(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let by = session(&app.cloud, &headers)?;
    Ok(Json(json!({ "start_links": lock_cloud(&app.cloud).start_links(&by)? })))
}

/// Makes a start page link. Its address is in this reply only.
async fn make_link(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let by = session(&app.cloud, &headers)?;
    let name = body.get("name").and_then(Value::as_str).unwrap_or_default();
    let (mut made, secret) = lock_cloud(&app.cloud).make_start_link(&by, name, now())?;
    made["path"] = Value::String(format!("/start/{secret}"));
    Ok((StatusCode::CREATED, [(header::CACHE_CONTROL, "no-store")], Json(made)).into_response())
}

async fn revoke_link(State(app): State<App>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, Error> {
    let by = session(&app.cloud, &headers)?;
    lock_cloud(&app.cloud).revoke_start_link(&by, &id, now())?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use rivet_marks::sync::{self, Clock, Records};
    use rivet_marks::{Book, Group, Link};
    use serde_json::{Value, json};
    use std::io::{Read, Write};

    fn get(addr: &str, path: &str, auth: Option<&str>) -> (u16, String, String) {
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        let auth = auth.map(|a| format!("Authorization: {a}\r\n")).unwrap_or_default();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n{auth}\r\n").as_bytes()).unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).unwrap();
        let (head, body) = reply.split_once("\r\n\r\n").unwrap();
        (head[9..12].parse().unwrap(), head.to_string(), body.to_string())
    }

    fn owner(addr: &str, code: &str) -> String {
        let (_, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        bearer(&owner["token"])
    }

    /// A computer with Rivet Bookmarks, syncing as the app does.
    struct Device {
        book: Book,
        base: Records,
        clock: Clock,
        version: i64,
    }

    impl Device {
        fn new(name: &str, book: Book) -> Device {
            Device { book, base: Records::new(), clock: Clock { device: name.into(), ..Default::default() }, version: 0 }
        }
        fn sync(&mut self, addr: &str, auth: &str, now: u64) -> Value {
            let mut n = 0;
            let name = self.clock.device.clone();
            sync::ensure_ids(&mut self.book, || {
                n += 1;
                format!("{name}-{n}")
            });
            let changes: Vec<Value> = sync::diff(&self.base, &self.book, &mut self.clock, now).into_iter().map(|c| json!({ "record": c.record, "field": c.field, "value": c.value, "clock": c.clock })).collect();
            let (status, _, back) = call(addr, "POST", "/api/v1/bookmarks/changes", &[("Authorization", auth)], Some(json!({ "since": self.version, "changes": changes })));
            assert_eq!(status, 200, "{back}");
            let got: Vec<sync::Change> = back["changes"].as_array().unwrap().iter().map(|c| sync::Change { record: c["record"].as_str().unwrap().into(), field: c["field"].as_str().unwrap().into(), value: c["value"].as_str().unwrap().into(), clock: c["clock"].as_str().unwrap().into() }).collect();
            sync::apply(&mut self.base, &got);
            for c in &got {
                self.clock.saw(&c.clock);
            }
            self.version = back["version"].as_i64().unwrap();
            self.book = sync::build(&self.base, &self.book);
            back
        }
    }

    fn sample() -> Book {
        Book {
            groups: vec![
                Group { name: "Daily".into(), icon: "☀".into(), links: vec![Link::new("Mail", "https://mail.example.org"), Link::new("News", "https://news.example.org")], ..Default::default() },
                Group { name: "Work".into(), links: vec![Link::new("Docs", "https://docs.example.com")], ..Default::default() },
            ],
        }
    }

    const NOW: u64 = 1_800_000_000_000;

    #[test]
    fn two_computers_sync_field_by_field_and_the_server_keeps_the_same_file() {
        let (addr, code, data) = start_in("bookmarks-sync");
        let auth = owner(&addr, &code);
        let mut a = Device::new("a", sample());
        let mut b = Device::new("b", Book::default());
        a.sync(&addr, &auth, NOW);
        b.sync(&addr, &auth, NOW + 1);
        assert_eq!(b.book.link_count(), 3);
        assert_eq!(b.book.groups[0].icon, "☀");

        // The server's copy is Rivet Bookmarks' own file.
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        let file = std::fs::read_to_string(home.join("bookmarks/bookmarks")).unwrap();
        assert_eq!(Book::parse(&file), a.book);
        assert!(file.contains("[Daily]") && file.contains("link=Mail") && file.contains("url=https://mail.example.org"));

        // Different fields of one link both win; the same field keeps the later.
        a.book.groups[0].links[0].name = "Webmail".into();
        b.book.groups[0].links[0].url = "https://mail.example.net".into();
        b.book.groups[1].name = "Office".into();
        a.book.groups[1].name = "Job".into();
        a.sync(&addr, &auth, NOW + 1000);
        b.sync(&addr, &auth, NOW + 2000);
        a.sync(&addr, &auth, NOW + 3000);
        for d in [&a, &b] {
            let l = &d.book.groups[0].links[0];
            assert_eq!((l.name.as_str(), l.url.as_str(), d.book.groups[1].name.as_str()), ("Webmail", "https://mail.example.net", "Office"));
        }

        // A delete stays a delete, even on a computer that hadn't synced since.
        a.book.groups[0].links.remove(1);
        a.sync(&addr, &auth, NOW + 4000);
        b.sync(&addr, &auth, NOW + 4001);
        a.sync(&addr, &auth, NOW + 4002);
        assert_eq!((a.book.link_count(), b.book.link_count()), (2, 2));
        // Nothing new: nothing comes back.
        let back = a.sync(&addr, &auth, NOW + 5000);
        assert_eq!((back["taken"].as_i64(), back["changes"].as_array().map(Vec::len)), (Some(0), Some(0)));
    }

    #[test]
    fn a_clock_from_the_future_cant_keep_winning_and_bad_changes_are_refused() {
        let (addr, code, _) = start_in("bookmarks-clock");
        let auth = owner(&addr, &code);
        let mut a = Device::new("a", sample());
        a.sync(&addr, &auth, NOW);
        let real = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        // A computer set a year ahead renames Mail…
        let mut wrong = Device::new("wrong", Book::default());
        wrong.sync(&addr, &auth, real);
        wrong.book.groups[0].links[0].name = "From the future".into();
        wrong.sync(&addr, &auth, real + 365 * 24 * 3600 * 1000);
        // …and a later rename from a right clock still wins.
        a.sync(&addr, &auth, real + 1);
        a.book.groups[0].links[0].name = "Now".into();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let right = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
        a.sync(&addr, &auth, right + 1000);
        wrong.sync(&addr, &auth, real + 365 * 24 * 3600 * 1000 + 1);
        assert_eq!(wrong.book.groups[0].links[0].name, "Now");

        for bad in [
            json!({ "record": "l:x", "field": "colour", "value": "red", "clock": "0000000000001.0000.a" }),
            json!({ "record": "../x", "field": "name", "value": "x", "clock": "0000000000001.0000.a" }),
            json!({ "record": "l:x", "field": "name", "value": "x", "clock": "soon" }),
            json!({ "record": "l:x", "field": "name", "value": "two\nlines", "clock": "0000000000001.0000.a" }),
            json!({ "record": "l:x", "field": "url", "value": "java\tscript:alert(1)", "clock": "0000000000001.0000.a" }),
            json!({ "record": "l:x", "field": "url", "value": "\u{1}javascript:alert(1)", "clock": "0000000000001.0000.a" }),
        ] {
            assert_eq!(call(&addr, "POST", "/api/v1/bookmarks/changes", &[("Authorization", &auth)], Some(json!({ "since": 0, "changes": [bad] }))).0, 400);
        }
        assert_eq!(call(&addr, "POST", "/api/v1/bookmarks/changes", &[], Some(json!({ "since": 0, "changes": [] }))).0, 401);
    }

    #[test]
    fn the_start_page_and_its_links_and_each_persons_own() {
        let (addr, code, data) = start_in("bookmarks-start");
        let auth = owner(&addr, &code);
        let mut a = Device::new("a", sample());
        a.book.groups[1].links[0].name = "<b>Docs</b>".into();
        a.book.groups[1].links.push(Link::new("Trap", "javascript:alert(1)"));
        a.sync(&addr, &auth, NOW);

        // A paired browser gets the page; another goes to the server's page to pair.
        let (status, head, html) = get(&addr, "/start", Some(&auth));
        assert_eq!(status, 200);
        assert!(head.to_ascii_lowercase().contains("content-security-policy: default-src 'none'"));
        assert!(head.contains("script-src 'sha256-") && !head.contains("script-src 'unsafe-inline'"), "{head}");
        assert!(html.contains("Mail") && html.contains("&lt;b&gt;Docs&lt;/b&gt;") && !html.contains("<b>Docs") && html.contains("href=\"#\"") && !html.contains("href=\"javascript"), "{html}");
        assert!(html.contains("data-stamp-url=\"/start/stamp\"") && !html.contains("src=\"http"));
        assert!(get(&addr, "/start?look=retro", Some(&auth)).2.contains("data-style=\"retro\""));
        let (status, head, _) = get(&addr, "/start", None);
        assert!(status == 303 && head.contains("location: /"), "{head}");
        assert_eq!(get(&addr, "/start/stamp", Some(&auth)).2, a.version.to_string());

        // The phone app's list.
        let (_, _, list) = call(&addr, "GET", "/api/v1/bookmarks", &[("Authorization", &auth)], None);
        assert_eq!(list["groups"][0]["links"][0]["url"], "https://mail.example.org");
        assert_eq!(list["groups"][0]["links"][0]["id"], "a-2");
        assert_eq!(list["version"].as_i64(), Some(a.version));
        assert!(list["clock"].as_str().unwrap().ends_with(".a"));

        // A start page link: made on a computer, shown once, opens the page read only, revoked.
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &auth)], Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        let phone = bearer(&phone["token"]);
        assert_eq!(call(&addr, "POST", "/api/v1/start-links", &[("Authorization", &phone)], Some(json!({ "name": "Work laptop" }))).0, 403);
        assert_eq!(call(&addr, "GET", "/api/v1/bookmarks", &[("Authorization", &phone)], None).0, 200, "a phone reads them");
        let (status, _, made) = call(&addr, "POST", "/api/v1/start-links", &[("Authorization", &auth)], Some(json!({ "name": "Work laptop" })));
        assert_eq!(status, 201);
        let path = made["path"].as_str().unwrap().to_string();
        let (_, _, listed) = call(&addr, "GET", "/api/v1/start-links", &[("Authorization", &auth)], None);
        assert!(!listed.to_string().contains(path.trim_start_matches("/start/")), "the link is shown once");
        let (status, _, html) = get(&addr, &path, None);
        assert!(status == 200 && html.contains("Mail") && html.contains(&format!("data-stamp-url=\"{path}/stamp\"")));
        assert_eq!(get(&addr, &format!("{path}/stamp"), None).0, 200);
        assert_eq!(call(&addr, "POST", "/api/v1/bookmarks/changes", &[("Authorization", &format!("Bearer {}", path.trim_start_matches("/start/")))], Some(json!({ "changes": [] }))).0, 401, "a start link can't sync");
        assert_eq!(get(&addr, "/start/0000", None).0, 404);
        let id = made["id"].as_str().unwrap();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/start-links/{id}"), &[("Authorization", &auth)], None).0, 204);
        assert_eq!(get(&addr, &path, None).0, 404);

        // Another person on the server has none of these.
        let db = rusqlite::Connection::open(crate::store::db_path(&data)).unwrap();
        db.execute("INSERT INTO people (id, name, role, instance, created) VALUES ('sam', 'Sam', 'teammate', 'sam-instance', 0)", []).unwrap();
        db.execute("INSERT INTO devices (id, person, name, kind, scope, token, created, last_seen) VALUES ('sam-pc', 'sam', 'PC', 'computer', 'full', ?1, 0, 0)", [crate::auth::hash("sam-token")]).unwrap();
        let (_, _, theirs) = call(&addr, "GET", "/api/v1/bookmarks", &[("Authorization", "Bearer sam-token")], None);
        assert_eq!(theirs["groups"].as_array().map(Vec::len), Some(0));
        let mut sam = Device::new("sam", Book::default());
        sam.sync(&addr, "Bearer sam-token", NOW);
        assert_eq!(sam.book.link_count(), 0);
        assert!(get(&addr, "/start", Some("Bearer sam-token")).2.contains("No bookmarks yet"));
    }
    /// A share's invite, used by someone new: they join as a guest. Gives their token and the share.
    fn join_share(addr: &str, by: &str, share: Value, name: &str) -> (String, Value) {
        let (s, _, inv) = call(addr, "POST", "/api/v1/shares", &[("Authorization", by)], Some(share));
        assert_eq!(s, 201, "{inv}");
        let (s, _, joined) = call(addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": name, "device": "Laptop" })));
        assert_eq!(s, 201, "{joined}");
        let auth = bearer(&joined["token"]);
        let (_, _, shares) = call(addr, "GET", "/api/v1/shares", &[("Authorization", &auth)], None);
        (auth, shares["with_me"][0].clone())
    }

    fn link(record: &str, fields: &[(&str, &str)]) -> Vec<Value> {
        fields.iter().map(|(f, v)| json!({ "record": record, "field": f, "value": v, "clock": format!("{NOW}.0000.web") })).collect()
    }

    fn send(addr: &str, auth: &str, share: &str, changes: Vec<Value>) -> (u16, Value) {
        let (s, _, back) = call(addr, "POST", &format!("/api/v1/shared-bookmarks/{share}/changes"), &[("Authorization", auth)], Some(json!({ "since": 0, "changes": changes })));
        (s, back)
    }

    #[test]
    fn a_shared_group_reaches_the_guest_to_read_or_edit_and_nothing_else_does() {
        let (addr, code, data) = start_in("bookmarks-share");
        let aaron = owner(&addr, &code);
        let mut a = Device::new("a", sample());
        a.sync(&addr, &aaron, NOW);
        let (daily, work) = (a.book.groups[0].id.clone(), a.book.groups[1].id.clone());
        let mail = a.book.groups[0].links[0].id.clone();
        let docs = a.book.groups[1].links[0].id.clone();
        assert_eq!(call(&addr, "POST", "/api/v1/shares", &[("Authorization", &aaron)], Some(json!({ "kind": "bookmarks", "thing": "nope", "access": "read", "name": "x" }))).0, 404);

        // Sam joins as a guest with Work to read: that group, named, and nothing else.
        let (sam, share) = join_share(&addr, &aaron, json!({ "kind": "bookmarks", "thing": work, "access": "read", "name": "Sam" }), "Sam");
        assert_eq!((share["name"].as_str(), share["kind"].as_str(), share["by"].as_str()), (Some("Work"), Some("bookmarks"), Some("Aaron")));
        let id = share["id"].as_str().unwrap().to_string();
        let (s, _, list) = call(&addr, "GET", "/api/v1/bookmarks", &[("Authorization", &sam)], None);
        assert_eq!(s, 200);
        assert_eq!(list["groups"], json!([]));
        assert_eq!((list["shared"][0]["share"].as_str(), list["shared"][0]["by"].as_str(), list["shared"][0]["access"].as_str()), (Some(id.as_str()), Some("Aaron"), Some("read")));
        assert_eq!(list["shared"][0]["group"]["links"][0]["name"], "Docs");
        assert!(!list.to_string().contains("mail.example.org") && !list.to_string().contains("Daily"), "{list}");
        let (_, back) = send(&addr, &sam, &id, vec![]);
        let records: Vec<&str> = back["changes"].as_array().unwrap().iter().map(|c| c["record"].as_str().unwrap()).collect();
        assert!(records.contains(&format!("g:{work}").as_str()) && records.contains(&format!("l:{docs}").as_str()), "{back}");
        assert!(!records.iter().any(|r| *r == format!("g:{daily}") || *r == format!("l:{mail}")), "{back}");
        let (s, _, page) = get(&addr, "/start", Some(&sam));
        assert_eq!(s, 200);
        assert!(page.contains("Work (Aaron)") && page.contains("docs.example.com") && !page.contains("mail.example.org"), "{page}");

        // To read: no changes. Not through the share, not through Sam's own bookmarks.
        let (s, back) = send(&addr, &sam, &id, link("l:sam-1", &[("group", &work), ("name", "Wiki"), ("url", "https://wiki.example.com")]));
        assert_eq!(s, 403);
        assert!(back["error"].as_str().unwrap().contains("Aaron shared this group with you to read only"), "{back}");
        assert_eq!(call(&addr, "POST", "/api/v1/bookmarks/changes", &[("Authorization", &sam)], Some(json!({ "since": 0, "changes": [] }))).0, 404);
        assert_eq!(send(&addr, &sam, "nope", vec![]).0, 404);
        assert_eq!(send(&addr, &aaron, &id, vec![]).0, 404, "a share is the guest's, not the sharer's");

        // To edit: Sam's new link lands in Aaron's file and on Aaron's computer.
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &[("Authorization", &aaron)], Some(json!({ "access": "edit" }))).0, 204);
        let (s, back) = send(&addr, &sam, &id, link("l:sam-1", &[("group", &work), ("order", "000001"), ("name", "Wiki"), ("url", "https://wiki.example.com")]));
        assert_eq!((s, back["taken"].as_i64()), (200, Some(4)), "{back}");
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        assert!(std::fs::read_to_string(home.join("bookmarks/bookmarks")).unwrap().contains("url=https://wiki.example.com"));
        a.sync(&addr, &aaron, NOW + 1000);
        assert_eq!(a.book.groups[1].links.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), ["Docs", "Wiki"]);

        // Only the group's links: not the group itself, not a link moving in or out of it.
        for (changes, says) in [
            (link(&format!("g:{work}"), &[("name", "Mine")]), "Only Aaron can rename"),
            (link(&format!("l:{docs}"), &[("group", &daily)]), "Only the links in the group"),
            (link(&format!("l:{mail}"), &[("name", "Webmail")]), "Only the links in the group"),
            (link(&format!("l:{mail}"), &[("group", &work)]), "Only the links in the group"),
            (link("l:sam-2", &[("group", &daily), ("url", "https://x.example")]), "Only the links in the group"),
        ] {
            let (s, back) = send(&addr, &sam, &id, changes);
            assert_eq!(s, 403, "{back}");
            assert!(back["error"].as_str().unwrap().contains(says), "{back}");
        }
        assert_eq!(send(&addr, &sam, &id, link("l:sam-1", &[("deleted", "yes")])).0, 200);
        a.sync(&addr, &aaron, NOW + 2000);
        assert_eq!(a.book.groups[1].links.len(), 1);
        assert_eq!(a.book.groups[0].links.len(), 2, "Daily as it was");

        // Aaron stops sharing: gone at once.
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shares/{id}"), &[("Authorization", &aaron)], None).0, 204);
        assert_eq!(send(&addr, &sam, &id, vec![]).0, 404);
        let (_, _, list) = call(&addr, "GET", "/api/v1/bookmarks", &[("Authorization", &sam)], None);
        assert_eq!(list["shared"], json!([]));
        assert!(!get(&addr, "/start", Some(&sam)).2.contains("docs.example.com"));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_shared_group_counts_toward_the_sharer_and_ends_when_left_or_the_sharer_is_removed() {
        let (addr, code, data) = start_in("bookmarks-share-rules");
        let aaron = owner(&addr, &code);
        let (_, _, inv) = call(&addr, "POST", "/api/v1/invites", &[("Authorization", &aaron)], Some(json!({ "name": "Kim", "limits": { "storage": 20000 } })));
        let (_, _, kim) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Kim", "device": "Desk" })));
        let kim = bearer(&kim["token"]);
        let mut k = Device::new("k", sample());
        k.sync(&addr, &kim, NOW);
        let daily = k.book.groups[0].id.clone();

        // Kim shares Daily with Aaron, a teammate, to edit: it's beside his own groups.
        let (_, _, list) = call(&addr, "GET", "/api/v1/shares", &[("Authorization", &kim)], None);
        let aaron_id = list["people"].as_array().unwrap().iter().find(|p| p["name"] == "Aaron").unwrap()["id"].as_str().unwrap().to_string();
        let (s, _, made) = call(&addr, "POST", "/api/v1/shares", &[("Authorization", &kim)], Some(json!({ "kind": "bookmarks", "thing": daily, "access": "edit", "person": aaron_id })));
        assert_eq!((s, made["name"].as_str()), (201, Some("Daily")), "{made}");
        let id = made["id"].as_str().unwrap().to_string();
        assert_eq!(send(&addr, &aaron, &id, link("l:aaron-1", &[("group", &daily), ("url", "https://maps.example.org")])).0, 200);
        k.sync(&addr, &kim, NOW + 1000);
        assert_eq!(k.book.groups[0].links.len(), 3);

        // Once Kim's Burrow Bubble is full, nothing more goes in, whoever adds it.
        for i in std::fs::read_dir(data.join("instances")).unwrap().flatten() {
            std::fs::write(i.path().join("filler"), vec![b'x'; 30000]).unwrap();
            crate::people::remeasure(&i.file_name().to_string_lossy());
        }
        let (s, back) = send(&addr, &aaron, &id, link("l:aaron-2", &[("group", &daily), ("url", "https://more.example.org")]));
        assert_eq!(s, 403);
        assert!(back["error"].as_str().unwrap().contains("Kim's Burrow Bubble is full"), "{back}");

        // Aaron leaves it: gone at once, Kim's group as it was. Kim makes room first, as her own
        // sync adds fields too.
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shares/{id}"), &[("Authorization", &aaron)], None).0, 204);
        assert_eq!(send(&addr, &aaron, &id, vec![]).0, 404);
        for i in std::fs::read_dir(data.join("instances")).unwrap().flatten() {
            std::fs::remove_file(i.path().join("filler")).unwrap();
            crate::people::remeasure(&i.file_name().to_string_lossy());
        }
        k.sync(&addr, &kim, NOW + 2000);
        assert_eq!(k.book.groups[0].links.len(), 3);

        // Kim shares it with a guest; removing Kim ends it.
        let (sam, share) = join_share(&addr, &kim, json!({ "kind": "bookmarks", "thing": daily, "access": "read", "name": "Sam" }), "Sam");
        let sid = share["id"].as_str().unwrap().to_string();
        assert_eq!(send(&addr, &sam, &sid, vec![]).0, 200);
        let (_, _, people) = call(&addr, "GET", "/api/v1/people", &[("Authorization", &aaron)], None);
        let kim_id = people["people"].as_array().unwrap().iter().find(|p| p["name"] == "Kim").unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/people/{kim_id}"), &[("Authorization", &aaron)], None).0, 204);
        assert_eq!(send(&addr, &sam, &sid, vec![]).0, 404);
        let (_, _, list) = call(&addr, "GET", "/api/v1/bookmarks", &[("Authorization", &sam)], None);
        assert_eq!(list["shared"], json!([]));
        let _ = std::fs::remove_dir_all(&data);
    }
}
