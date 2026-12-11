//! AI access: which of a person's things on the server AI may read. A Notes vault, a calendar,
//! an address book or a bookmark group each has a switch of its own, and each app has one
//! ("Allow AI providers to access my data") that every item without its own follows. An item
//! with neither follows [DEFAULT_AI_ACCESS]. Every way AI reaches the person's data on the
//! server asks [allowed] first, and a refusal is kept in the activity log.
//!
//! Where each switch is kept, with its item: a vault's in note_vaults.ai, a calendar's or an
//! address book's in a file `ai` in its folder beside `displayname` and `color` (`on` or
//! `off`), and a bookmark group's as its synced `ai` field (`yes` or `no`), which only the
//! server writes. The apps' switches are in ai_apps. A switch that isn't set is NULL, no file or
//! an empty field, so items already on the server and items synced later follow the same rule.
//!
//! Rivet memories is the exception: the person's Rivets always read it, since it's how they
//! remember, and AI agents never do (it isn't one of the vaults /mcp reaches).

use crate::auth::{Cloud, Error, Scope};
use crate::http::{App, lock_cloud, now, session};
use crate::notes::MEMORIES;
use crate::store;
use axum::Router;
use axum::extract::{Json, Path, State};
use axum::http::HeaderMap;
use axum::routing::{get, put};
use rivet_marks::sync::{Change, Clock};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

/// Whether AI may read an item whose switch, and whose app's switch, the person never set.
/// Off: AI access is opt-in (Aaron, 2026-12-03).
pub const DEFAULT_AI_ACCESS: bool = false;

/// The apps with things AI can be let into, as the API names them.
pub const APPS: [&str; 4] = ["notes", "calendar", "contacts", "bookmarks"];

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/ai", get(state)).route("/api/v1/ai/{app}", put(set_app)).route("/api/v1/ai/{app}/{id}", put(set_item))
}

fn app_ok(app: &str) -> Result<(), Error> {
    if APPS.contains(&app) { Ok(()) } else { Err(Error::NotFound) }
}

/// A calendar's or an address book's folder, when the id is one.
fn collection_dir(data: &std::path::Path, instance: &str, app: &str, id: &str) -> Option<std::path::PathBuf> {
    let kind = if app == "calendar" { "calendars" } else { "contacts" };
    crate::dav::collection_name(data, instance, app, id)?;
    Some(store::instance_dir(data, instance).join(kind).join(id))
}

fn app_switch(db: &Connection, instance: &str, app: &str) -> Option<bool> {
    db.query_row("SELECT allowed FROM ai_apps WHERE instance = ?1 AND app = ?2", params![instance, app], |r| r.get(0)).optional().ok().flatten()
}

/// An item's own switch, when it's set.
fn own(db: &Connection, data: &std::path::Path, instance: &str, app: &str, id: &str) -> Option<bool> {
    match app {
        "notes" => db.query_row("SELECT ai FROM note_vaults WHERE instance = ?1 AND name = ?2", params![instance, id], |r| r.get::<_, Option<bool>>(0)).optional().ok().flatten().flatten(),
        "calendar" | "contacts" => match std::fs::read_to_string(collection_dir(data, instance, app, id)?.join("ai")).ok()?.trim() {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        },
        "bookmarks" => match db.query_row("SELECT value FROM bookmark_fields WHERE instance = ?1 AND record = ?2 AND field = 'ai'", params![instance, format!("g:{id}")], |r| r.get::<_, String>(0)).optional().ok().flatten()?.as_str() {
            "yes" => Some(true),
            "no" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// Whether AI may read this item: its own switch, else its app's, else [DEFAULT_AI_ACCESS].
pub fn allowed(db: &Connection, data: &std::path::Path, instance: &str, app: &str, id: &str) -> bool {
    own(db, data, instance, app, id).or_else(|| app_switch(db, instance, app)).unwrap_or(DEFAULT_AI_ACCESS)
}

fn noun(app: &str) -> &'static str {
    match app {
        "notes" => "vault",
        "calendar" => "calendar",
        "contacts" => "address book",
        _ => "bookmark group",
    }
}

/// Where the person turns AI on for an item of this app, as a Rivet or an agent tells them.
fn turned_on_in(app: &str) -> &'static str {
    match app {
        "notes" => "in Rivet Notes, on the Vaults page of Preferences, or in Burrow Bubble's Preferences, on the AI access page",
        "calendar" => "in Rivet Calendar, in the calendar's menu, or in Burrow Bubble's Preferences, on the AI access page",
        "contacts" => "in Burrow Bubble's Preferences, on the AI access page",
        _ => "in Rivet Bookmarks, in the group's menu, or in Burrow Bubble's Preferences, on the AI access page",
    }
}

/// Says no to AI for an item and keeps it in the activity log, with who asked. The answer is
/// written for the AI to pass on, so the person learns why and where to change it.
pub fn refused(cloud: &Cloud, instance: &str, asker: &str, app: &str, name: &str) -> String {
    let person: Option<String> = cloud.db().query_row("SELECT id FROM people WHERE instance = ?1", [instance], |r| r.get(0)).optional().ok().flatten();
    cloud.audit(now(), person.as_deref(), None, "kept from AI", &format!("{} {name}, asked by {asker}", noun(app)));
    format!("The {} {name} is hidden from AI, so it can't be read or changed here. The person can let AI read it {}.", noun(app), turned_on_in(app))
}

/// A line for a list that leaves out the items AI can't see, saying how many there are.
pub fn hidden(app: &str, n: usize) -> Option<String> {
    (n > 0).then(|| format!("{n} {}{} hidden from AI and not listed. The person can let AI read {} {}.", noun(app), if n == 1 { " is" } else { "s are" }, if n == 1 { "it" } else { "them" }, turned_on_in(app)))
}

/// Every switch of the person's: each app's, and each item's with whether AI may read it.
pub fn answer(cloud: &Cloud, instance: &str) -> Result<Value, Error> {
    let (db, data) = (cloud.db(), &cloud.data);
    let item = |app: &str, id: &str, name: &str| json!({ "id": id, "name": name, "ai": allowed(db, data, instance, app, id), "set": own(db, data, instance, app, id).is_some() });
    let mut stmt = db.prepare("SELECT name FROM note_vaults WHERE instance = ?1 ORDER BY name COLLATE NOCASE")?;
    let mut notes: Vec<Value> = stmt.query_map([instance], |r| r.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?.iter().map(|v| item("notes", v, v)).collect();
    if store::instance_dir(data, instance).join("riveting").is_dir() {
        notes.push(json!({ "id": MEMORIES, "name": MEMORIES, "ai": true, "set": false, "memories": true }));
    }
    let collections = |app: &str| crate::dav::collections_of(data, instance, app).iter().map(|c| item(app, c["id"].as_str().unwrap_or_default(), c["name"].as_str().unwrap_or_default())).collect::<Vec<_>>();
    let groups: Vec<Value> = crate::bookmarks::book(db, instance)?.groups.iter().map(|g| item("bookmarks", &g.id, &g.name)).collect();
    let apps: serde_json::Map<String, Value> = APPS.iter().map(|a| (a.to_string(), json!({ "on": app_switch(db, instance, a).unwrap_or(DEFAULT_AI_ACCESS), "set": app_switch(db, instance, a).is_some() }))).collect();
    Ok(json!({ "apps": apps, "items": { "notes": notes, "calendar": collections("calendar"), "contacts": collections("contacts"), "bookmarks": groups } }))
}

async fn state(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let who = session(&app.cloud, &headers)?;
    let Some(instance) = who.instance else { return Ok(Json(json!({ "apps": {}, "items": {} }))) };
    Ok(Json(answer(&lock_cloud(&app.cloud), &instance)?))
}

/// The person's own instance, from a computer: a phone can't let AI into their data.
fn computer(app: &App, headers: &HeaderMap) -> Result<(String, crate::auth::Session), Error> {
    let who = session(&app.cloud, headers)?;
    if who.scope != Scope::Full {
        return Err(Error::Forbidden("Change what AI can read from a computer.".into()));
    }
    Ok((who.instance.clone().ok_or(Error::NotFound)?, who))
}

/// Writes a bookmark group's `ai` field with the server's clock, after every clock it has, so it
/// wins over what devices sent before and reaches them like any other change.
fn group_field(cloud: &Cloud, instance: &str, id: &str, value: &str) -> Result<(), Error> {
    let latest: String = cloud.db().query_row("SELECT COALESCE(MAX(clock), '') FROM bookmark_fields WHERE instance = ?1", [instance], |r| r.get(0))?;
    let mut clock = Clock { device: "server".into(), ..Default::default() };
    clock.saw(&latest);
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    crate::bookmarks::take(cloud, instance, &[Change { record: format!("g:{id}"), field: "ai".into(), value: value.into(), clock: clock.tick(ms) }])?;
    Ok(())
}

/// Sets one item's own switch: Some(on), or None to follow its app's.
fn set_own(cloud: &Cloud, instance: &str, app: &str, id: &str, on: Option<bool>) -> Result<(), Error> {
    match app {
        "notes" => {
            if cloud.db().execute("UPDATE note_vaults SET ai = ?3 WHERE instance = ?1 AND name = ?2", params![instance, id, on])? == 0 {
                return Err(Error::NotFound);
            }
        }
        "calendar" | "contacts" => {
            let file = collection_dir(&cloud.data, instance, app, id).ok_or(Error::NotFound)?.join("ai");
            match on {
                Some(on) => std::fs::write(file, if on { "on" } else { "off" }).map_err(|e| Error::Internal(e.to_string()))?,
                None => {
                    let _ = std::fs::remove_file(file);
                }
            }
        }
        _ => {
            if !crate::bookmarks::book(cloud.db(), instance)?.groups.iter().any(|g| g.id == id) {
                return Err(Error::NotFound);
            }
            group_field(
                cloud,
                instance,
                id,
                match on {
                    Some(true) => "yes",
                    Some(false) => "no",
                    None => "",
                },
            )?;
        }
    }
    Ok(())
}

/// The app's switch, from a computer. Every item of the app then follows it, including items
/// synced later, until one is turned the other way on its own.
async fn set_app(State(app): State<App>, headers: HeaderMap, Path(which): Path<String>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    app_ok(&which)?;
    let (instance, who) = computer(&app, &headers)?;
    let on = body["on"].as_bool().ok_or_else(|| Error::BadRequest("Say on or off.".into()))?;
    let cloud = lock_cloud(&app.cloud);
    cloud.db().execute("INSERT INTO ai_apps (instance, app, allowed, at) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (instance, app) DO UPDATE SET allowed = excluded.allowed, at = excluded.at", params![instance, which, on, now()])?;
    let items = answer(&cloud, &instance)?;
    for item in items["items"][which.as_str()].as_array().into_iter().flatten() {
        if item["set"].as_bool() == Some(true) {
            set_own(&cloud, &instance, &which, item["id"].as_str().unwrap_or_default(), None)?;
        }
    }
    cloud.audit(now(), Some(&who.person), Some(&who.device), if on { "let AI read" } else { "hid from AI" }, &format!("all of {which}"));
    Ok(Json(answer(&cloud, &instance)?))
}

/// One item's switch, from a computer: on, off, or null to follow the app's.
async fn set_item(State(app): State<App>, headers: HeaderMap, Path((which, id)): Path<(String, String)>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    app_ok(&which)?;
    let (instance, who) = computer(&app, &headers)?;
    let on = match &body["on"] {
        Value::Bool(b) => Some(*b),
        Value::Null => None,
        _ => return Err(Error::BadRequest("Say on, off or null.".into())),
    };
    if which == "notes" && id == MEMORIES {
        return Err(Error::Forbidden("Your Rivets always read their memories here, and AI agents never do, so this can't be changed.".into()));
    }
    let cloud = lock_cloud(&app.cloud);
    set_own(&cloud, &instance, &which, &id, on)?;
    let action = match on {
        Some(true) => "let AI read",
        Some(false) => "hid from AI",
        None => "set to follow the app",
    };
    cloud.audit(now(), Some(&who.person), Some(&who.device), action, &format!("{} {id}", noun(&which)));
    Ok(Json(answer(&cloud, &instance)?))
}

#[cfg(test)]
mod tests {
    use super::DEFAULT_AI_ACCESS;
    use crate::http::tests::{bearer, call, start_in};
    use serde_json::{Value, json};

    fn raw(addr: &str, method: &str, path: &str, auth: &str, body: &str) -> (u16, String) {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAuthorization: {auth}\r\nDepth: 1\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).unwrap();
        (reply[9..12].parse().unwrap(), reply.split_once("\r\n\r\n").unwrap().1.to_string())
    }

    fn owner(addr: &str, code: &str) -> String {
        bearer(&call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" }))).2["token"])
    }

    fn put(addr: &str, auth: &str, path: &str, body: Value) -> (u16, Value) {
        let (s, _, b) = call(addr, "PUT", path, &[("Authorization", auth)], Some(body));
        (s, b)
    }

    fn logged(data: &std::path::Path, action: &str) -> Vec<String> {
        let db = rusqlite::Connection::open(crate::store::db_path(data)).unwrap();
        let mut q = db.prepare("SELECT detail FROM audit WHERE action = ?1 ORDER BY rowid").unwrap();
        q.query_map([action], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    fn item<'a>(state: &'a Value, app: &str, id: &str) -> &'a Value {
        state["items"][app].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap_or_else(|| panic!("{app} {id} in {state}"))
    }

    fn rpc_tool(addr: &str, auth: &str, name: &str, args: Value) -> (bool, String) {
        let (_, _, b) = call(addr, "POST", "/mcp", &[("Authorization", auth)], Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name, "arguments": args } })));
        (b["result"]["isError"].as_bool().unwrap_or(false), b["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string())
    }

    #[test]
    fn items_follow_their_own_switch_then_their_apps_then_the_default() {
        let (addr, code, _) = start_in("ai-rule");
        let me = owner(&addr, &code);
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &me)], Some(json!({ "name": "Work" })));
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &me)], Some(json!({ "name": "Diary" })));
        let state = call(&addr, "GET", "/api/v1/ai", &[("Authorization", &me)], None).2;
        assert_eq!(state["apps"]["notes"], json!({ "on": DEFAULT_AI_ACCESS, "set": false }));
        assert_eq!((item(&state, "notes", "Work")["ai"].as_bool(), item(&state, "notes", "Work")["set"].as_bool()), (Some(DEFAULT_AI_ACCESS), Some(false)), "a vault nobody set follows the default");

        // The app's switch: every vault follows it, and so does one synced later.
        let (s, state) = put(&addr, &me, "/api/v1/ai/notes", json!({ "on": true }));
        assert_eq!(s, 200);
        assert_eq!(item(&state, "notes", "Diary")["ai"], true);
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &me)], Some(json!({ "name": "Later" })));
        let vaults = call(&addr, "GET", "/api/v1/notes", &[("Authorization", &me)], None).2;
        assert!(vaults["vaults"].as_array().unwrap().iter().all(|v| v["ai"] == true), "{vaults}");

        // One vault turned the other way keeps its own switch until the app's is changed again.
        let state = put(&addr, &me, "/api/v1/ai/notes/Diary", json!({ "on": false })).1;
        assert_eq!((item(&state, "notes", "Diary")["ai"].as_bool(), item(&state, "notes", "Diary")["set"].as_bool()), (Some(false), Some(true)));
        let state = put(&addr, &me, "/api/v1/ai/notes", json!({ "on": false })).1;
        assert_eq!((item(&state, "notes", "Diary")["set"].as_bool(), item(&state, "notes", "Work")["ai"].as_bool()), (Some(false), Some(false)), "the app's switch clears each vault's own");
        let state = put(&addr, &me, "/api/v1/ai/notes/Work", json!({ "on": true })).1;
        assert_eq!(item(&state, "notes", "Work")["ai"], true);
        let state = put(&addr, &me, "/api/v1/ai/notes/Work", json!({ "on": null })).1;
        assert_eq!(item(&state, "notes", "Work")["ai"], false, "back to following the app");

        assert_eq!(put(&addr, &me, "/api/v1/ai/notes/Nope", json!({ "on": true })).0, 404);
        assert_eq!(put(&addr, &me, "/api/v1/ai/photos", json!({ "on": true })).0, 404);

        // A phone sees the switches and can't change them.
        let p = call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &me)], Some(json!({ "kind": "phone" }))).2;
        let phone = bearer(&call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" }))).2["token"]);
        assert_eq!(call(&addr, "GET", "/api/v1/ai", &[("Authorization", &phone)], None).0, 200);
        assert_eq!(put(&addr, &phone, "/api/v1/ai/notes/Work", json!({ "on": true })).0, 403);
        assert_eq!(put(&addr, &phone, "/api/v1/ai/notes", json!({ "on": true })).0, 403);
    }

    #[test]
    fn an_agent_is_refused_a_hidden_vault_by_every_tool_and_the_refusal_is_logged() {
        let (addr, code, data) = start_in("ai-mcp");
        let me = owner(&addr, &code);
        let post = |path: &str, body: Value| call(&addr, "POST", path, &[("Authorization", &me)], Some(body));
        let agent = format!("Bearer {}", post("/api/v1/agents", json!({ "name": "Claude", "rights": ["notes:read", "notes:change"] })).2["token"].as_str().unwrap());
        post("/api/v1/notes", json!({ "name": "Work" }));
        post("/api/v1/notes", json!({ "name": "Private" }));
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        let secret = "# Secret\n- [ ] Call the doctor\nSee [[Plan]].\n";
        put(&addr, &me, "/api/v1/ai/notes/Work", json!({ "on": true }));
        put(&addr, &me, "/api/v1/ai/notes/Private", json!({ "on": true }));
        assert!(!rpc_tool(&addr, &agent, "notes_create", json!({ "vault": "Work", "path": "Plan.md", "text": "- [ ] Call the doctor\n" })).0);
        assert!(!rpc_tool(&addr, &agent, "notes_create", json!({ "vault": "Private", "path": "Secret.md", "text": secret })).0);
        put(&addr, &me, "/api/v1/ai/notes/Private", json!({ "on": false }));

        // Listing: only Work, and a line saying one vault is hidden and where to turn it on.
        let (_, listed) = rpc_tool(&addr, &agent, "notes_list_vaults", json!({}));
        assert!(listed.contains("Work") && !listed.contains("Private"), "{listed}");
        assert!(listed.contains("1 vault is hidden from AI") && listed.contains("Vaults page"), "{listed}");
        // Across vaults: nothing from Private, and the same line.
        for (name, args) in [("notes_search", json!({ "query": "doctor" })), ("notes_open_tasks", json!({}))] {
            let (err, text) = rpc_tool(&addr, &agent, name, args);
            assert!(!err && text.contains("Plan.md") && !text.contains("Secret") && text.contains("hidden from AI"), "{name}: {text}");
        }
        // Every tool that names the vault is refused, reading and changing alike.
        let p = json!("Secret.md");
        let calls = [
            ("notes_list", json!({ "vault": "Private" })),
            ("notes_read", json!({ "vault": "Private", "path": p })),
            ("notes_search", json!({ "vault": "Private", "query": "doctor" })),
            ("notes_open_tasks", json!({ "vault": "Private" })),
            ("notes_backlinks", json!({ "vault": "Private", "path": p })),
            ("notes_create", json!({ "vault": "Private", "path": "New.md", "text": "x" })),
            ("notes_edit", json!({ "vault": "Private", "path": p, "text": "gone" })),
            ("notes_move", json!({ "vault": "Private", "path": p, "to": "Moved.md" })),
            ("notes_add_task", json!({ "vault": "Private", "path": p, "text": "x" })),
            ("notes_tick_task", json!({ "vault": "Private", "path": p, "task": "doctor" })),
        ];
        for (name, args) in &calls {
            let (err, text) = rpc_tool(&addr, &agent, name, args.clone());
            assert!(err && text.contains("The vault Private is hidden from AI") && text.contains("Rivet Notes") && !text.contains("doctor"), "{name}: {text}");
        }
        assert_eq!(std::fs::read_to_string(home.join("notes/Private/Secret.md")).unwrap(), secret, "nothing changed");
        assert!(!home.join("notes/Private/New.md").exists());
        let refusals = logged(&data, "kept from AI");
        assert_eq!(refusals.len(), calls.len(), "{refusals:?}");
        assert!(refusals.iter().all(|d| d == "vault Private, asked by the AI agent Claude"), "{refusals:?}");

        // Rivet memories stays out of agents' reach and can't be turned on for them.
        assert_eq!(put(&addr, &me, &format!("/api/v1/ai/notes/{}", "Rivet%20memories"), json!({ "on": true })).0, 403);
        assert!(rpc_tool(&addr, &agent, "notes_read", json!({ "vault": "Rivet memories", "path": "shared.md" })).0);

        // Turned on, the vault opens.
        put(&addr, &me, "/api/v1/ai/notes/Private", json!({ "on": true }));
        assert!(rpc_tool(&addr, &agent, "notes_read", json!({ "vault": "Private", "path": p })).1.contains("Call the doctor"));
        assert_eq!(logged(&data, "let AI read"), ["vault Work", "vault Private", "vault Private"]);
        assert_eq!(logged(&data, "hid from AI"), ["vault Private"]);
    }

    #[test]
    fn calendars_and_address_books_keep_their_switch_in_their_folder_and_say_it_over_dav() {
        let (addr, code, data) = start_in("ai-dav");
        let me = owner(&addr, &code);
        let ask = r#"<d:propfind xmlns:d="DAV:" xmlns:r="https://rivetsoft.github.io/ns/sync/"><d:prop><r:ai-access/></d:prop></d:propfind>"#;
        raw(&addr, "PROPFIND", "/dav/calendars/", &me, ask);
        raw(&addr, "PROPFIND", "/dav/contacts/", &me, ask);
        let state = call(&addr, "GET", "/api/v1/ai", &[("Authorization", &me)], None).2;
        let cal = state["items"]["calendar"][0]["id"].as_str().expect("the first calendar").to_string();
        let book = state["items"]["contacts"][0]["id"].as_str().expect("the first address book").to_string();
        let shown = |kind: &str, id: &str| raw(&addr, "PROPFIND", &format!("/dav/{kind}/{id}/"), &me, ask).1;
        let off = if DEFAULT_AI_ACCESS { "on" } else { "off" };
        assert!(shown("calendars", &cal).contains(&format!("<r:ai-access>{off}</r:ai-access>")), "{}", shown("calendars", &cal));

        put(&addr, &me, &format!("/api/v1/ai/calendar/{cal}"), json!({ "on": true }));
        assert!(shown("calendars", &cal).contains("<r:ai-access>on</r:ai-access>"));
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::read_to_string(home.join("calendars").join(&cal).join("ai")).unwrap(), "on", "kept with the calendar");
        // The file isn't an event, and PROPPATCH can't change the switch.
        assert!(!raw(&addr, "PROPFIND", &format!("/dav/calendars/{cal}/"), &me, "").1.contains("/ai<"));
        let patch = r#"<d:propertyupdate xmlns:d="DAV:" xmlns:r="https://rivetsoft.github.io/ns/sync/"><d:set><d:prop><r:ai-access>off</r:ai-access></d:prop></d:set></d:propertyupdate>"#;
        raw(&addr, "PROPPATCH", &format!("/dav/calendars/{cal}/"), &me, patch);
        assert!(shown("calendars", &cal).contains("<r:ai-access>on</r:ai-access>"));

        let state = put(&addr, &me, "/api/v1/ai/contacts", json!({ "on": true })).1;
        assert_eq!(item(&state, "contacts", &book)["ai"], true);
        assert!(shown("contacts", &book).contains("<r:ai-access>on</r:ai-access>"));
        put(&addr, &me, &format!("/api/v1/ai/contacts/{book}"), json!({ "on": false }));
        assert!(shown("contacts", &book).contains("<r:ai-access>off</r:ai-access>"));
        assert_eq!(put(&addr, &me, "/api/v1/ai/calendar/..%2Fnotes", json!({ "on": true })).0, 404);
    }

    #[test]
    fn a_bookmark_groups_switch_is_written_by_the_server_and_synced_to_devices() {
        let (addr, code, _) = start_in("ai-bookmarks");
        let me = owner(&addr, &code);
        let sync = |changes: Value, since: i64| call(&addr, "POST", "/api/v1/bookmarks/changes", &[("Authorization", &me)], Some(json!({ "since": since, "changes": changes })));
        let clock = "0000000001000.0000.laptop";
        sync(json!([{ "record": "g:work", "field": "name", "value": "Work", "clock": clock }, { "record": "g:work", "field": "order", "value": "000000", "clock": clock }]), 0);
        let since = sync(json!([]), 0).2["version"].as_i64().unwrap();
        // A device can't send the switch itself.
        assert_eq!(sync(json!([{ "record": "g:work", "field": "ai", "value": "yes", "clock": clock }]), since).0, 400);

        let state = put(&addr, &me, "/api/v1/ai/bookmarks/work", json!({ "on": true })).1;
        assert_eq!(item(&state, "bookmarks", "work")["ai"], true);
        let back = sync(json!([]), since).2;
        assert!(back["changes"].as_array().unwrap().iter().any(|c| c["record"] == "g:work" && c["field"] == "ai" && c["value"] == "yes"), "{back}");
        let groups = call(&addr, "GET", "/api/v1/bookmarks", &[("Authorization", &me)], None).2;
        assert_eq!(groups["groups"][0]["ai"], true);

        // The app's switch clears it, and devices hear that too.
        let since = back["version"].as_i64().unwrap();
        put(&addr, &me, "/api/v1/ai/bookmarks", json!({ "on": false }));
        let back = sync(json!([]), since).2;
        assert!(back["changes"].as_array().unwrap().iter().any(|c| c["field"] == "ai" && c["value"] == ""), "{back}");
        assert_eq!(call(&addr, "GET", "/api/v1/bookmarks", &[("Authorization", &me)], None).2["groups"][0]["ai"], false);
        assert_eq!(put(&addr, &me, "/api/v1/ai/bookmarks/nope", json!({ "on": true })).0, 404);
    }
}
