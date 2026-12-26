//! Home: what the web app's first view gathers from a person's vaults and shares, in one answer,
//! so a phone asks once where it would ask each vault in turn. It holds the todos that are
//! overdue, due today or ticked today, the notes changed last, what's shared with the person,
//! and for the server's owner its version and how much it stores. Every vault here is one the
//! person may read: their own, and those shared with them. Nothing is sent to a provider.

use crate::auth::Error;
use crate::http::{App, lock_cloud, now, session};
use crate::notes::{self, MEMORIES};
use axum::Router;
use axum::extract::{Json, State};
use axum::http::{HeaderMap, Uri};
use axum::routing::get;
use rusqlite::params;
use serde_json::{Value, json};

/// How many of the notes changed last Home is sent: as many as its sections show at most.
const NOTES: usize = 8;

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/home", get(home))
}

/// today is the day on the device asking (YYYY-MM-DD), since its day may start hours before or
/// after the server's.
async fn home(State(app): State<App>, headers: HeaderMap, uri: Uri) -> Result<Json<Value>, Error> {
    let who = session(&app.cloud, &headers)?;
    let today = notes::query(&uri).get("today").filter(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").is_ok()).cloned().unwrap_or_else(|| chrono::Local::now().date_naive().to_string());
    notes::blocking(move || {
        // The server's lock is held for its records only, and let go while notes are read.
        let cloud = lock_cloud(&app.cloud);
        let db = cloud.db();
        // Each vault as the web app knows it: its own by name, a shared one by "/" and its share.
        let mut vaults: Vec<(String, String, String, bool)> = Vec::new();
        if let Some(i) = &who.instance {
            let mut stmt = db.prepare("SELECT name FROM note_vaults WHERE instance = ?1 ORDER BY name COLLATE NOCASE")?;
            let names: Vec<String> = stmt.query_map([i], |r| r.get(0))?.collect::<Result<_, _>>()?;
            vaults.extend(names.into_iter().filter(|n| n != MEMORIES).map(|n| (n.clone(), i.clone(), n, false)));
        }
        for (id, g) in cloud.shared_with(&who.person, "vault")? {
            vaults.push((format!("/{id}"), g.instance, g.thing, !g.edit));
        }
        let triggers = notes::todo_tags(db, who.instance.as_deref());
        let mut newest = Vec::new();
        for (_, instance, vault, _) in &vaults {
            let mut stmt = db.prepare("SELECT path, modified FROM note_files WHERE instance = ?1 AND vault = ?2 AND deleted = 0 AND path LIKE '%.md' ORDER BY modified DESC, path LIMIT ?3")?;
            let rows: Vec<(String, i64)> = stmt.query_map(params![instance, vault, NOTES as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
            newest.push(rows);
        }
        let shared = cloud.shares(&who, now())?["with_me"].take();
        let instances: Vec<(String, u64)> = if who.role == "owner" {
            let mut stmt = db.prepare("SELECT instance FROM people WHERE instance IS NOT NULL")?;
            let all: Vec<String> = stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
            all.into_iter().map(|i| (cloud.rows_of(&i), i)).map(|(rows, i)| (i, rows)).collect()
        } else {
            Vec::new()
        };
        let data = cloud.data.clone();
        drop(cloud);
        let (mut todos, mut recent, mut read_only) = (Vec::new(), Vec::new(), Vec::new());
        for ((key, instance, vault, to_read), rows) in vaults.iter().zip(newest) {
            if *to_read {
                read_only.push(key.clone());
            }
            for mut t in crate::todos::in_vault(&app.cloud, instance, vault, &triggers)? {
                let due = t["due"].as_str().unwrap_or_default();
                if due.is_empty() || due > today.as_str() || (t["done"] == true && due != today) {
                    continue;
                }
                t["vault"] = json!(key);
                todos.push(t);
            }
            let dir = notes::vault_dir(&data, instance, vault);
            for (path, modified) in rows {
                let text = std::fs::read_to_string(dir.join(&path)).unwrap_or_default();
                let (title, snippet, _) = notes::summary(&path, &text);
                recent.push(json!({ "vault": key, "path": path, "title": title, "snippet": snippet, "modified": modified }));
            }
        }
        recent.sort_by_key(|n| std::cmp::Reverse(n["modified"].as_i64().unwrap_or(0)));
        recent.truncate(NOTES);
        let mut out = json!({ "todos": todos, "todo_tags": triggers, "read_only": read_only, "notes": recent, "shared": shared });
        if who.role == "owner" {
            out["server"] = json!({ "version": env!("CARGO_PKG_VERSION"), "usage": instances.iter().map(|(i, rows)| crate::people::usage(&data, i) + rows).sum::<u64>() });
        }
        Ok(Json(out))
    })
    .await
}

#[cfg(test)]
mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use crate::notes::tests::raw;
    use serde_json::{Value, json};

    fn titles(got: &Value) -> Vec<&str> {
        let mut t: Vec<&str> = got["todos"].as_array().unwrap().iter().map(|t| t["title"].as_str().unwrap()).collect();
        t.sort();
        t
    }

    #[test]
    fn home_gathers_todays_todos_the_last_notes_and_what_is_shared() {
        let (addr, code, data) = start_in("home");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let auth = bearer(&owner["token"]);
        let h = [("Authorization", auth.as_str())];
        for v in ["Work", "Home"] {
            call(&addr, "POST", "/api/v1/notes", &h, Some(json!({ "name": v })));
        }
        raw(
            &addr,
            "PUT",
            "/api/v1/notes/Work/file?path=Plans.md&base=0",
            &auth,
            b"# Plans\n- [ ] Late #task due:2026-12-02\n- [ ] Now #task due:2026-12-03\n- [ ] Later #task due:2026-12-04\n- [ ] Some day #task\n- [x] Ticked #task due:2026-12-03\n- [x] Long done #task due:2026-12-01\n- [ ] Not a todo due:2026-12-03\n",
        );
        raw(&addr, "PUT", "/api/v1/notes/Home/file?path=Trip.md&base=0", &auth, b"# Winter trip\nTrains leave at 7:40.\n- [ ] Pack #task due:2026-12-03\n");

        let (s, _, got) = call(&addr, "GET", "/api/v1/home?today=2026-12-03", &h, None);
        assert_eq!(s, 200, "{got}");
        assert_eq!(titles(&got), ["Late", "Now", "Pack", "Ticked"], "overdue, due today and ticked today, from every vault");
        let pack = got["todos"].as_array().unwrap().iter().find(|t| t["title"] == "Pack").unwrap();
        assert_eq!((pack["vault"].as_str(), pack["path"].as_str(), pack["note"].as_str()), (Some("Home"), Some("Trip.md"), Some("Trip")), "as a vault's own todos list them, with the vault");
        let notes: Vec<(&str, &str)> = got["notes"].as_array().unwrap().iter().map(|n| (n["vault"].as_str().unwrap(), n["title"].as_str().unwrap())).collect();
        assert!(notes.contains(&("Work", "Plans")) && notes.contains(&("Home", "Trip")), "{notes:?}");
        assert_eq!((got["server"]["version"].as_str(), got["server"]["usage"].as_u64().is_some_and(|b| b > 0)), (Some(env!("CARGO_PKG_VERSION")), true), "the owner sees the server");
        assert_eq!(got["shared"], json!([]));
        assert_eq!(titles(&call(&addr, "GET", "/api/v1/home?today=2026-12-01", &h, None).2), ["Long done"], "the day is the device's");
        assert_eq!(call(&addr, "GET", "/api/v1/home", &[], None).0, 401);

        // A guest sees only the vault shared with them, and nothing of the server.
        let (s, _, inv) = call(&addr, "POST", "/api/v1/shares", &h, Some(json!({ "kind": "vault", "thing": "Home", "access": "read", "name": "Sam" })));
        assert_eq!(s, 201, "{inv}");
        let (s, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Laptop" })));
        assert_eq!(s, 201, "{joined}");
        let sam = bearer(&joined["token"]);
        let (s, _, got) = call(&addr, "GET", "/api/v1/home?today=2026-12-03", &[("Authorization", &sam)], None);
        assert_eq!(s, 200, "{got}");
        assert_eq!(titles(&got), ["Pack"]);
        let share = got["shared"][0]["id"].as_str().unwrap();
        assert_eq!((got["todos"][0]["vault"].as_str(), got["read_only"][0].as_str()), (Some(format!("/{share}").as_str()), Some(format!("/{share}").as_str())), "a shared vault by its share, to read");
        assert_eq!((got["shared"][0]["kind"].as_str(), got["shared"][0]["by"].as_str(), got["notes"].as_array().unwrap().len()), (Some("vault"), Some("Aaron"), 1));
        assert!(got.get("server").is_none(), "only the owner sees the server");
        let _ = std::fs::remove_dir_all(&data);
    }
}
