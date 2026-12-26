//! Folders in a vault, for the web app's Notes: moving or renaming a note or a whole folder, and
//! deleting one into the server's trash with a way to bring it back. A folder is only the files
//! under it, as in Rivet Notes' sync, so each is done file by file through the same versions as
//! a device's sync: a move writes each file at its new place and deletes it from the old one, and
//! a computer syncing the vault sees the same.

use crate::auth::Error;
use crate::http::App;
use crate::notes::{self, MEMORIES, Put, Target};
use axum::extract::{Json, Path, State};
use axum::http::HeaderMap;
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashMap;

fn target_for(app: &App, headers: &HeaderMap, at: &HashMap<String, String>) -> Result<Target, Error> {
    let t = notes::target(app, headers, at)?;
    t.may_change()?;
    // Rivet memories keep a file for each Rivet and each room, where Riveting looks for them.
    if t.vault == MEMORIES {
        return Err(Error::Forbidden("Rivet memories keep a file for each Rivet and each room, so their files stay where they are.".into()));
    }
    Ok(t)
}

fn place(body: &Value, key: &str) -> Result<String, Error> {
    let p = body[key].as_str().unwrap_or_default().trim().trim_matches('/').to_string();
    if notes::path_ok(&p) { Ok(p) } else { Err(Error::BadRequest("That name won't work. Use names with no slash at either end, none starting with a dot.".into())) }
}

/// The files at a place: the file itself, or every file in the folder, with their versions.
fn files_at(db: &rusqlite::Connection, t: &Target, at: &str) -> Result<Vec<(String, i64)>, Error> {
    let mut stmt = db.prepare("SELECT path, version FROM note_files WHERE instance = ?1 AND vault = ?2 AND deleted = 0 ORDER BY path")?;
    let all: Vec<(String, i64)> = stmt.query_map(params![t.instance, t.vault], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let inside = format!("{at}/");
    Ok(all.into_iter().filter(|(p, _)| p == at || p.starts_with(&inside)).collect())
}

/// Moves or renames a note or a folder (from, to): each file goes to its new place. Refused
/// when something is there already, or a folder would go inside itself.
pub async fn move_files(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    notes::blocking(move || {
        let t = target_for(&app, &headers, &at)?;
        let (from, to) = (place(&body, "from")?, place(&body, "to")?);
        let mut cloud = notes::hold(&app.cloud, &t.instance, &t.vault)?;
        cloud.room_for(0)?;
        if from == to {
            return Ok(Json(json!({ "moved": [] })));
        }
        if to.starts_with(&format!("{from}/")) {
            return Err(Error::BadRequest("A folder can't go inside itself.".into()));
        }
        let files = files_at(cloud.db(), &t, &from)?;
        if files.is_empty() {
            return Err(Error::NotFound);
        }
        let new_of = |p: &str| format!("{to}{}", &p[from.len()..]);
        for (p, _) in &files {
            let n = new_of(p);
            if !notes::path_ok(&n) {
                return Err(Error::BadRequest("That name won't work. Use names with no slash at either end, none starting with a dot.".into()));
            }
            if matches!(notes::row(cloud.db(), &t.instance, &t.vault, &n)?, Some((_, _, false))) || !files_at(cloud.db(), &t, &to)?.is_empty() {
                return Err(Error::Conflict(format!("There's already something called {} there. Choose another name.", to.rsplit('/').next().unwrap_or(&to))));
            }
        }
        let mut moved = Vec::new();
        for (p, v) in files {
            let n = new_of(&p);
            let bytes = cloud.read(&p).map_err(|e| Error::Internal(e.to_string()))?;
            let base = notes::row(cloud.db(), &t.instance, &t.vault, &n)?.map_or(0, |r| r.0);
            if let Put::Conflict(_) = cloud.put(&n, base, bytes, &t.who.device)? {
                return Err(Error::Conflict(format!("{n} changed on another device while it moved.")));
            }
            // The link goes with the note before its old place is deleted, which would end it.
            crate::note_links::moved(cloud.db(), &t.instance, &t.vault, &p, &n)?;
            if cloud.delete(&p, v, &t.who.device)?.is_err() {
                return Err(Error::Conflict(format!("{p} changed on another device while it moved, so it's kept in both places.")));
            }
            moved.push(json!({ "from": p, "to": n }));
        }
        Ok(Json(json!({ "moved": moved })))
    })
    .await
}

/// Deletes a note or a folder (path) into the server's trash. The answer lists each file with
/// the version it had and the version of its delete, which restore takes to bring it back.
pub async fn remove(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    notes::blocking(move || {
        let t = target_for(&app, &headers, &at)?;
        let path = place(&body, "path")?;
        let mut cloud = notes::hold(&app.cloud, &t.instance, &t.vault)?;
        let files = files_at(cloud.db(), &t, &path)?;
        if files.is_empty() {
            return Err(Error::NotFound);
        }
        let mut undo = Vec::new();
        for (p, v) in files {
            match cloud.delete(&p, v, &t.who.device)? {
                Ok(gone) => undo.push(json!({ "path": p, "was": v, "version": gone })),
                Err(_) => return Err(Error::Conflict(format!("{p} changed on another device, so it's kept."))),
            }
        }
        Ok(Json(json!({ "undo": undo })))
    })
    .await
}

/// Brings back files deleted with remove, from the server's trash, each at its place: items as
/// remove listed them. Through a share, only files deleted since it was shared.
pub async fn restore(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    notes::blocking(move || {
        let t = target_for(&app, &headers, &at)?;
        let mut cloud = notes::hold(&app.cloud, &t.instance, &t.vault)?;
        cloud.room_for(0)?;
        let since = t.shared.unwrap_or(i64::MIN);
        let deleted_at = |d: &std::path::Path| d.file_name().and_then(|n| n.to_str()?.rsplit('-').next()?.parse::<i64>().ok());
        let trash_dir = cloud.data.join("trash");
        let trash: Vec<std::path::PathBuf> = cloud.off(|| std::fs::read_dir(trash_dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|d| deleted_at(d).is_some_and(|when| when >= since)).collect());
        let mut back = Vec::new();
        for item in body["items"].as_array().into_iter().flatten() {
            let path = place(item, "path")?;
            let (was, version) = (item["was"].as_i64().unwrap_or(-1), item["version"].as_i64().unwrap_or(-1));
            let kept = format!("{}-note-{was}-", t.instance);
            let bytes = cloud.off(|| trash.iter().filter(|d| d.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&kept))).find_map(|d| std::fs::read(d.join(&t.vault).join(&path)).ok())).ok_or_else(|| Error::Conflict(format!("{path} isn't in the server's trash any more.")))?;
            match cloud.put(&path, version, bytes, &t.who.device)? {
                Put::Saved { version, .. } => back.push(json!({ "path": path, "version": version })),
                Put::Conflict(_) => return Err(Error::Conflict(format!("{path} was made again on another device, so it's kept as it is."))),
            }
        }
        Ok(Json(json!({ "restored": back })))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_in};
    use crate::notes::tests::raw;

    #[test]
    fn notes_and_folders_move_and_come_back_from_the_trash() {
        let (addr, code, data) = start_in("folders");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let auth = bearer(&owner["token"]);
        let h = [("Authorization", auth.as_str())];
        call(&addr, "POST", "/api/v1/notes", &h, Some(json!({ "name": "Work" })));
        for (p, b) in [("Projects/Plan.md", "# Plan\n"), ("Projects/Site/Launch.md", "# Launch\n"), ("Projects/Site/logo.png", "\x7fPNG"), ("Ideas.md", "# Ideas\n")] {
            assert_eq!(raw(&addr, "PUT", &format!("/api/v1/notes/Work/file?path={}&base=0", p.replace('/', "%2F")), &auth, b.as_bytes()).0, 200);
        }
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path().join("notes/Work");
        let mv = |from: &str, to: &str| call(&addr, "POST", "/api/v1/notes/Work/move", &h, Some(json!({ "from": from, "to": to })));

        // A note renamed, then a folder moved with everything in it, pictures too.
        assert_eq!(mv("Ideas.md", "Someday.md").0, 200);
        assert!(home.join("Someday.md").exists() && !home.join("Ideas.md").exists());
        let (s, _, m) = mv("Projects/Site", "Archive/Site");
        assert_eq!((s, m["moved"].as_array().unwrap().len()), (200, 2));
        assert_eq!(std::fs::read_to_string(home.join("Archive/Site/Launch.md")).unwrap(), "# Launch\n");
        assert!(home.join("Archive/Site/logo.png").exists() && !home.join("Projects/Site").join("Launch.md").exists());
        // A computer syncing sees the old places deleted and the new ones made.
        let (_, _, ch) = call(&addr, "GET", "/api/v1/notes/Work/changes?since=4", &h, None);
        let gone: Vec<&str> = ch["files"].as_array().unwrap().iter().filter(|f| f["deleted"] == true).map(|f| f["path"].as_str().unwrap()).collect();
        assert_eq!(gone, ["Ideas.md", "Projects/Site/Launch.md", "Projects/Site/logo.png"]);

        assert_eq!(mv("Projects", "Projects/Old").0, 400, "not inside itself");
        assert_eq!(mv("Projects/Plan.md", "Someday.md").0, 409, "not over another note");
        assert_eq!(mv("Projects", "Archive").0, 409, "not onto a folder that's there");
        assert_eq!(mv("Nothing.md", "x.md").0, 404);
        assert_eq!(mv("Plan.md", "../x.md").0, 400);

        // A folder deleted goes to the trash, and comes back as it was.
        let (s, _, del) = call(&addr, "POST", "/api/v1/notes/Work/remove", &h, Some(json!({ "path": "Archive" })));
        assert_eq!((s, del["undo"].as_array().unwrap().len()), (200, 2));
        assert!(!home.join("Archive/Site/Launch.md").exists());
        let (s, _, back) = call(&addr, "POST", "/api/v1/notes/Work/restore", &h, Some(json!({ "items": del["undo"] })));
        assert_eq!((s, back["restored"].as_array().unwrap().len()), (200, 2));
        assert_eq!(std::fs::read(home.join("Archive/Site/logo.png")).unwrap(), b"\x7fPNG");
        assert_eq!(std::fs::read_to_string(home.join("Archive/Site/Launch.md")).unwrap(), "# Launch\n");

        // Someone the vault is shared with to edit brings back what they deleted, never what
        // was deleted before it was shared.
        let (s, _, before) = call(&addr, "POST", "/api/v1/notes/Work/remove", &h, Some(json!({ "path": "Someday.md" })));
        assert_eq!(s, 200);
        // Deleted a minute before it was shared.
        for d in std::fs::read_dir(data.join("trash")).unwrap().flatten() {
            let name = d.file_name().to_string_lossy().to_string();
            let (rest, at) = name.rsplit_once('-').unwrap();
            if d.path().join("Work/Someday.md").exists() {
                std::fs::rename(d.path(), data.join("trash").join(format!("{rest}-{}", at.parse::<i64>().unwrap() - 60))).unwrap();
            }
        }
        let (_, _, inv) = call(&addr, "POST", "/api/v1/shares", &h, Some(json!({ "kind": "vault", "thing": "Work", "access": "edit", "name": "Sam" })));
        let (_, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Phone" })));
        let sam = bearer(&joined["token"]);
        let sh = [("Authorization", sam.as_str())];
        let (_, _, shares) = call(&addr, "GET", "/api/v1/shares", &sh, None);
        let shared = format!("/api/v1/shared-notes/{}", shares["with_me"][0]["id"].as_str().unwrap());
        let (s, _, e) = call(&addr, "POST", &format!("{shared}/restore"), &sh, Some(json!({ "items": before["undo"] })));
        assert_eq!((s, e["error"].as_str()), (409, Some("Someday.md isn't in the server's trash any more.")));
        assert!(!home.join("Someday.md").exists());
        let (s, _, mine) = call(&addr, "POST", &format!("{shared}/remove"), &sh, Some(json!({ "path": "Projects/Plan.md" })));
        assert_eq!(s, 200);
        let (s, _, back) = call(&addr, "POST", &format!("{shared}/restore"), &sh, Some(json!({ "items": mine["undo"] })));
        assert_eq!((s, back["restored"].as_array().unwrap().len()), (200, 1));
        assert!(home.join("Projects/Plan.md").exists());
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/restore", &h, Some(json!({ "items": before["undo"] }))).0, 200, "the owner still can");

        // Rivet memories stay where Riveting keeps them.
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Rivet%20memories/remove", &h, Some(json!({ "path": "rivets" }))).0, 403);
        let _ = std::fs::remove_dir_all(&data);
    }
}
