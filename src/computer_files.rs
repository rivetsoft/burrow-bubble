//! The files in a Rivet's computer, for the person's devices: Show Files in Riveting.
//!
//! One folder's entries, one file read, one file written, all within the computer's home folder.
//! A path is resolved inside the computer and held to the home folder there, links followed and
//! checked ([rivet_computer::files]), so nothing outside it is listed, read or written. The
//! computer is reached only through its provider's pipe, as the plain user `rivet`.
//!
//! Who: reading is for any of the person's devices, as watching the screen is. Writing changes
//! what a Rivet works with, so it takes a paired computer. An agent's token and a guest reach
//! neither.
//!
//! Looking never wakes a computer: one that's asleep answers "asleep", and the person wakes it
//! as they do to watch its screen. While a request runs the computer holds its place among the
//! running computers, as a tool call does.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Json, Path as UrlPath, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use rivet_computer::Computer;
use rivet_computer::files::Trouble;
use serde_json::{Value, json};

use crate::auth::{Error, Scope};
use crate::computers::Computers;
use crate::http::{App, lock_cloud};
use crate::screen::{Who, who};

const TO: &str = "to see its files";
/// How long a folder may take to list, and a file to read or write.
const LIST: Duration = Duration::from_secs(30);
const CONTENT: Duration = Duration::from_secs(300);

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/riveting/rivets/{id}/files", get(list)).route("/api/v1/riveting/rivets/{id}/files/content", get(read).put(write).layer(axum::extract::DefaultBodyLimit::disable()))
}

/// A computer's place among the running ones for one request, given back when it's done.
struct Held {
    all: Arc<Computers>,
    instance: String,
    rivet: String,
    computer: Computer,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.all.unwatch(&self.instance, &self.rivet);
    }
}

/// The Rivet's computer when it's awake. Looking never wakes it.
fn held(w: &Who) -> Result<Held, Trouble> {
    match w.all.watch(&w.instance, &w.session.person, &w.rivet, &w.settings, false) {
        Ok(computer) => Ok(Held { all: w.all.clone(), instance: w.instance.clone(), rivet: w.rivet.clone(), computer }),
        Err(None) => Err(Trouble::Asleep),
        Err(Some(why)) => Err(Trouble::Failed(why)),
    }
}

/// What the person is told, for each reason a folder or file couldn't be reached.
fn said(name: &str, trouble: Trouble, most: u64) -> Error {
    match trouble {
        Trouble::Asleep => Error::Conflict(format!("{name}'s computer is asleep. Wake it to see its files.")),
        Trouble::Outside => Error::Forbidden(format!("That isn't in {name}'s home folder.")),
        Trouble::Missing => Error::NotFound,
        Trouble::NotAFolder => Error::BadRequest("That isn't a folder.".into()),
        Trouble::NotAFile => Error::BadRequest("That isn't a file.".into()),
        Trouble::TooBig => Error::BadRequest(format!("That file is over the {} this server takes.", crate::people::size(most))),
        Trouble::Denied => Error::Forbidden(format!("{name}'s computer doesn't let that be opened or changed.")),
        Trouble::Full => Error::Conflict(format!("{name}'s computer is out of disk space.")),
        Trouble::Failed(why) => Error::Conflict(format!("{name}'s files couldn't be reached. {why}")),
    }
}

fn path_of(q: &Option<String>) -> String {
    crate::riveting::decoded(q, "path").unwrap_or_default()
}

/// GET .../files?path=: one folder's entries, without hidden ones: each one's name, kind
/// ("folder", "file", "link" or "other"), size and when it changed. `write` says whether this
/// device may write a file here. An asleep computer answers `{ "state": "asleep" }`.
async fn list(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, RawQuery(q): RawQuery) -> Result<Json<Value>, Error> {
    let w = who(&app, &headers, &id, TO).await?;
    let path = path_of(&q);
    let (name, write) = (w.name.clone(), w.session.scope == Scope::Full);
    let listed = tokio::task::spawn_blocking(move || held(&w).and_then(|h| h.computer.list_folder(&path, LIST))).await.map_err(|e| Error::Internal(e.to_string()))?;
    match listed {
        Ok(folder) => {
            let entries: Vec<Value> = folder.entries.iter().map(|e| json!({ "name": e.name, "kind": e.kind.word(), "size": e.size, "changed": e.changed })).collect();
            Ok(Json(json!({ "state": "listed", "rivet": name, "path": folder.path, "entries": entries, "more": folder.more, "write": write })))
        }
        Err(Trouble::Asleep) => Ok(Json(json!({ "state": "asleep", "rivet": name, "sentence": format!("{name}'s computer is asleep. Wake it to see its files.") }))),
        Err(trouble) => Err(said(&name, trouble, 0)),
    }
}

/// GET .../files/content?path=: one file's bytes, up to the server's attachment size, always as
/// a download, so a file can never run as a page of this server.
async fn read(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, RawQuery(q): RawQuery) -> Result<Response, Error> {
    let w = who(&app, &headers, &id, TO).await?;
    let (path, name, most) = (path_of(&q), w.name.clone(), app.rivetings.attachment_max);
    let got = tokio::task::spawn_blocking(move || held(&w).and_then(|h| h.computer.read_home_file(&path, most, CONTENT))).await.map_err(|e| Error::Internal(e.to_string()))?;
    let (path, bytes) = got.map_err(|t| said(&name, t, most))?;
    let file = path.rsplit('/').next().unwrap_or_default();
    let headers = [
        (header::CONTENT_TYPE, "application/octet-stream".to_string()),
        (header::CONTENT_DISPOSITION, format!("attachment; filename*=UTF-8''{}", crate::riveting::encoded(file))),
        (header::CACHE_CONTROL, "no-store".into()),
        (header::CONTENT_SECURITY_POLICY, "sandbox".into()),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into()),
    ];
    Ok((headers, bytes).into_response())
}

/// PUT .../files/content?path=: writes the request's body as one file, making its folders and
/// replacing it if it's there. A paired computer only, up to the server's attachment size, and
/// refused when the person's space on the server is used up.
async fn write(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, RawQuery(q): RawQuery, body: Body) -> Result<Response, Error> {
    let w = who(&app, &headers, &id, TO).await?;
    crate::riveting::full(&w.session, "change the files in a Rivet's computer")?;
    lock_cloud(&app.cloud).has_room(&w.instance)?;
    let (path, name, most) = (path_of(&q), w.name.clone(), app.rivetings.attachment_max);
    let bytes = axum::body::to_bytes(body, usize::try_from(most).unwrap_or(usize::MAX)).await.map_err(|_| said(&name, Trouble::TooBig, most))?;
    let size = bytes.len();
    let wrote = tokio::task::spawn_blocking(move || held(&w).and_then(|h| h.computer.write_home_file(&path, &bytes, most, CONTENT))).await.map_err(|e| Error::Internal(e.to_string()))?;
    let path = wrote.map_err(|t| said(&name, t, most))?;
    Ok((StatusCode::CREATED, Json(json!({ "path": path, "size": size }))).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_all};
    use rivet_computer::fake::Fake;
    use std::sync::Mutex;

    fn has_python() -> bool {
        std::process::Command::new("python3").arg("--version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success())
    }

    #[test]
    fn files_are_listed_and_read_by_the_persons_devices_written_by_a_paired_computer_and_held_to_the_home_folder() {
        if !has_python() {
            eprintln!("skipped: no python3 on this machine");
            return;
        }
        let dir = std::env::temp_dir().join(format!("burrow-bubble-computer-files-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        std::fs::create_dir_all(home.join("notes")).unwrap();
        std::fs::create_dir_all(dir.join("elsewhere")).unwrap();
        std::fs::write(dir.join("elsewhere/secret.json"), r#"{"secret":true}"#).unwrap();
        std::fs::write(home.join("notes/plan.json"), r#"{"plan":"ship it"}"#).unwrap();
        std::fs::write(home.join("big.json"), format!("\"{}\"", "x".repeat(2000))).unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere"), home.join("way-out")).unwrap();
        std::os::unix::fs::symlink(dir.join("elsewhere/secret.json"), home.join("notes/borrowed.json")).unwrap();
        // The program the server would start in the computer really runs, here, in that home folder.
        let fake = {
            let home = home.clone();
            Arc::new(Fake::new().spawning(move |argv| {
                let mut c = std::process::Command::new(argv[0]);
                c.args(&argv[1..]).env("HOME", &home);
                c
            }))
        };
        let held = Arc::new(Mutex::new(None));
        let (addr, code, _) = {
            let (fake, held) = (fake.clone(), held.clone());
            start_all("computer-files", Some(1000), move |data| {
                let all = Computers::new(fake, data, crate::computers::Caps { idle: std::time::Duration::ZERO, ..Default::default() }, None);
                *held.lock().unwrap() = Some(all.clone());
                Some(all)
            })
        };
        let all: Arc<Computers> = held.lock().unwrap().clone().unwrap();
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        let laptop = bearer(&owner["token"]);
        let a = [("Authorization", laptop.as_str())];
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Phone" })));
        let phone = bearer(&phone["token"]);
        let ph = [("Authorization", phone.as_str())];
        let (_, _, made) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Ada", "title": "Researcher" })));
        let id = made["id"].as_str().unwrap().to_string();
        let files = format!("/api/v1/riveting/rivets/{id}/files");
        let list = |auth: &[(&str, &str)], path: &str| call(&addr, "GET", &format!("{files}?path={path}"), auth, None);
        let read = |auth: &[(&str, &str)], path: &str| call(&addr, "GET", &format!("{files}/content?path={path}"), auth, None);
        let write = |auth: &[(&str, &str)], path: &str, body: Value| call(&addr, "PUT", &format!("{files}/content?path={path}"), auth, Some(body));

        assert_eq!(list(&a, "").2["error"], "Ada's computer is off. Turn it on under Computer in Ada's details to see its files.");
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{id}"), &a, Some(json!({ "computer": { "on": true } }))).0, 204);

        // An agent's token, a guest and nobody reach nothing.
        let (_, _, agent) = call(&addr, "POST", "/api/v1/agents", &a, Some(json!({ "name": "Script", "rights": ["notes:read", "notes:change"] })));
        let agent = bearer(&agent["token"]);
        let (_, _, other) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Bo", "title": "Writer" })));
        let (_, _, room) = call(&addr, "POST", "/api/v1/riveting/rooms", &a, Some(json!({ "name": "Trip", "members": [id, other["id"]], "lead": id })));
        let (_, _, invite) = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": room["id"], "access": "edit", "name": "Lee" })));
        let (_, _, guest) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": invite["code"], "name": "Lee", "device": "Desk" })));
        let guest = bearer(&guest["token"]);
        for (who, auth, status) in [("an agent", agent.as_str(), 401), ("a guest", guest.as_str(), 403), ("nobody", "", 401)] {
            let h: Vec<(&str, &str)> = if auth.is_empty() { Vec::new() } else { vec![("Authorization", auth)] };
            assert_eq!((list(&h, "").0, read(&h, "notes%2Fplan.json").0, write(&h, "new.json", json!(1)).0), (status, status, status), "{who}");
        }

        // Asleep, looking says so and wakes nothing. The person wakes it, as to watch its screen.
        assert_eq!(list(&ph, "").2, json!({ "state": "asleep", "rivet": "Ada", "sentence": "Ada's computer is asleep. Wake it to see its files." }));
        assert_eq!((read(&a, "notes%2Fplan.json").0, write(&a, "new.json", json!(1)).0), (409, 409));
        assert!(fake.computers().values().all(|c| !c.running), "{:?}", fake.calls());
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/rivets/{id}/screen/wake"), &ph, None).0, 204);

        // A phone lists and reads; only a paired computer writes.
        let (status, _, top) = list(&ph, "");
        assert_eq!((status, top["state"].as_str(), top["path"].as_str(), top["write"].as_bool()), (200, Some("listed"), Some(""), Some(false)));
        let names: Vec<(&str, &str)> = top["entries"].as_array().unwrap().iter().map(|e| (e["name"].as_str().unwrap(), e["kind"].as_str().unwrap())).collect();
        assert_eq!(names, [("notes", "folder"), ("big.json", "file"), ("way-out", "link")]);
        let (status, head, plan) = read(&ph, "notes%2Fplan.json");
        assert_eq!((status, plan), (200, json!({ "plan": "ship it" })));
        assert!(head.contains("content-disposition: attachment; filename*=UTF-8''plan.json") && head.contains("content-security-policy: sandbox") && head.contains("content-type: application/octet-stream"), "{head}");
        let (status, _, said) = write(&ph, "notes%2Fnew.json", json!({ "from": "a phone" }));
        assert_eq!((status, said), (403, json!({ "error": "Only a paired computer can change the files in a Rivet's computer." })));
        assert!(!home.join("notes/new.json").exists());
        assert_eq!(list(&a, "notes").2["write"], true);
        let (status, _, wrote) = write(&a, "made%2Fhere%2Fnew.json", json!({ "from": "the laptop" }));
        assert_eq!((status, wrote), (201, json!({ "path": "made/here/new.json", "size": 21 })));
        assert_eq!(std::fs::read_to_string(home.join("made/here/new.json")).unwrap(), r#"{"from":"the laptop"}"#);
        assert_eq!(read(&a, "made%2Fhere%2Fnew.json").2["from"], "the laptop");

        // The server's size holds both ways.
        let (status, _, said) = read(&a, "big.json");
        assert_eq!((status, said), (400, json!({ "error": "That file is over the 1 MB this server takes." })));
        assert_eq!(write(&a, "too-big.json", json!("y".repeat(2000))).0, 400);
        assert!(!home.join("too-big.json").exists());

        // Nothing outside the home folder, by dots or by a link.
        for path in ["..", "..%2Felsewhere", "notes%2F..%2F..%2Felsewhere", "way-out", "%2Fetc"] {
            let (status, _, said) = list(&a, path);
            assert_eq!((status, said), (403, json!({ "error": "That isn't in Ada's home folder." })), "listing {path}");
        }
        for path in ["..%2Felsewhere%2Fsecret.json", "way-out%2Fsecret.json", "notes%2Fborrowed.json", "%2Fetc%2Fhostname"] {
            assert_eq!(read(&a, path).0, 403, "reading {path}");
            assert_eq!(read(&ph, path).0, 403, "reading {path} from a phone");
        }
        for path in ["..%2Felsewhere%2Fnew.json", "way-out%2Fnew.json", "notes%2Fborrowed.json", "way-out%2Fdeeper%2Fnew.json"] {
            assert_eq!(write(&a, path, json!({ "mine": "now" })).0, 403, "writing {path}");
        }
        assert_eq!(std::fs::read_to_string(dir.join("elsewhere/secret.json")).unwrap(), r#"{"secret":true}"#);
        assert_eq!(std::fs::read_dir(dir.join("elsewhere")).unwrap().count(), 1, "nothing was made outside");
        assert_eq!((list(&a, "nowhere").0, read(&a, "nothing.json").0, list(&a, "big.json").0, read(&a, "notes").0), (404, 404, 400, 400));

        // Looking holds the computer only while it looks: idle, it's stopped as before.
        all.sweep();
        assert!(fake.computers().values().all(|c| !c.running));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
