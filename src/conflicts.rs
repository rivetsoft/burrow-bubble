//! Conflict copies in a vault, for the web app's Notes: each copy a device kept beside a note it
//! couldn't merge, compared with the note by the same rules as Rivet Notes on a computer
//! (rivet-merge), and resolved by keeping one, both, or chosen parts of each. Everything is done
//! through the same versions as a device's sync, so a computer syncing the vault sees ordinary
//! edits and deletes. What's removed goes to the server's trash for 30 days, the note's old text
//! included, and the answer says how to put it back with the tree's own Undo (restore, move).

use crate::auth::Error;
use crate::http::App;
use crate::notes::{self, Put, Target};
use axum::extract::{Json, Path, State};
use axum::http::HeaderMap;
use rivet_merge::compare::{self, Pick, Relation};
use rivet_merge::copy;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;

/// A file's row as a side of a conflict: its version, when it changed, the device or agent that
/// changed it (its name, when it's still paired) and whether that's the device asking.
fn side(db: &Connection, t: &Target, path: &str) -> Result<Option<Value>, Error> {
    let got = db
        .query_row(
            "SELECT f.version, f.modified, f.device, COALESCE((SELECT name FROM devices d WHERE d.id = f.device), (SELECT name FROM agents a WHERE 'agent:' || a.id = f.device))
             FROM note_files f WHERE f.instance = ?1 AND f.vault = ?2 AND f.path = ?3 AND f.deleted = 0",
            params![t.instance, t.vault, path],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, Option<String>>(3)?)),
        )
        .optional()?;
    Ok(got.map(|(version, modified, by, name)| json!({ "version": version, "modified": modified, "device": name.unwrap_or_default(), "this": by == t.who.device })))
}

/// A text as the comparison takes it: None when it isn't text, or is too long to compare.
fn text_of(bytes: &[u8]) -> Option<&str> {
    std::str::from_utf8(bytes).ok().filter(|s| s.len() <= notes::MAX_MERGED)
}

fn relation_word(r: Relation) -> &'static str {
    match r {
        Relation::Same => "same",
        Relation::FirstHasAll => "note_has_all",
        Relation::SecondHasAll => "copy_has_all",
        Relation::Differ => "differ",
    }
}

/// A block's lines without their endings, as the page shows them.
fn shown(lines: &[&str], range: std::ops::Range<usize>) -> Vec<String> {
    lines[range].iter().map(|l| l.trim_end_matches(['\n', '\r']).to_string()).collect()
}

/// Every conflict copy in the vault, each with its note and how the two compare: the relation,
/// and the blocks where they're the same or differ, with their lines, so the page draws the
/// comparison without comparing anything itself. The note is the first side, the copy the second.
pub async fn list(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>) -> Result<Json<Value>, Error> {
    notes::blocking(move || {
        let t = notes::target(&app, &headers, &at)?;
        // The vault is held, so each copy and its note are read as the versions listed here, which
        // resolve is then given. Only the copies and their notes are read, never the whole vault.
        let mut cloud = notes::look(&app.cloud, &t.instance, &t.vault)?;
        notes::has_vault(cloud.db(), &t.instance, &t.vault)?;
        let paths: Vec<String> = {
            let mut stmt = cloud.db().prepare("SELECT path FROM note_files WHERE instance = ?1 AND vault = ?2 AND deleted = 0 ORDER BY path")?;
            stmt.query_map(params![t.instance, t.vault], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        let mut out = Vec::new();
        for path in paths.iter().filter(|p| p.to_ascii_lowercase().ends_with(".md")) {
            let Some(c) = copy::parse(path) else { continue };
            let Some(mut copy_side) = side(cloud.db(), &t, path)? else { continue };
            // The copy holds the text of the device in its name, whichever device last moved or wrote it.
            copy_side["device"] = json!(c.device);
            copy_side["this"] = json!(c.device == t.who.device_name.replace(['/', '\\'], "-"));
            let note_side = side(cloud.db(), &t, &c.note)?;
            let copy_bytes = cloud.read(path).unwrap_or_default();
            let note_bytes = if note_side.is_some() { cloud.read(&c.note).unwrap_or_default() } else { Vec::new() };
            let mut item = json!({ "copy": path, "note": c.note, "note_exists": note_side.is_some(), "device": c.device, "day": c.day, "sides": { "note": note_side, "copy": copy_side } });
            match (text_of(&note_bytes), text_of(&copy_bytes)) {
                (Some(note), Some(theirs)) => {
                    let relation = compare::relation(note, theirs);
                    let (a, b) = (rivet_merge::lines(note), rivet_merge::lines(theirs));
                    let blocks: Vec<Value> = compare::blocks(note, theirs).into_iter().map(|k| if k.same { json!({ "same": true, "lines": shown(&a, k.first) }) } else { json!({ "same": false, "note": shown(&a, k.first), "copy": shown(&b, k.second) }) }).collect();
                    item["relation"] = json!(relation_word(relation));
                    item["obvious"] = json!(relation != Relation::Differ);
                    item["comparable"] = json!(true);
                    item["blocks"] = json!(blocks);
                }
                _ => {
                    item["relation"] = json!("differ");
                    item["obvious"] = json!(false);
                    item["comparable"] = json!(false);
                    item["blocks"] = json!([]);
                }
            }
            out.push(item);
        }
        Ok(Json(json!({ "conflicts": out, "read_only": t.edit.is_some() })))
    })
    .await
}

fn pick_of(v: &Value) -> Option<Pick> {
    match v.as_str()? {
        "note" => Some(Pick::First),
        "copy" => Some(Pick::Second),
        "both" => Some(Pick::Both),
        _ => None,
    }
}

/// Resolves one conflict copy: keep "note" (the copy goes to the trash), "copy" (the note takes
/// the copy's text), "both" (the copy becomes an ordinary note beside it), "parts" (the note takes
/// the blocks chosen in picks, one per differing block: "note", "copy" or "both"), or "auto",
/// which settles one where nothing would be lost and refuses the rest. note_version and
/// copy_version are the versions the page read (0 for a note that isn't there); a file changed
/// since is refused, so nothing is decided on text the person didn't see.
///
/// Whenever the note's text is replaced, its old text goes to the trash first, as the copy does,
/// so the answer's undo is what the tree's Undo already sends: restore (files back from the trash),
/// remove (a note that wasn't there before) or move (the copy back from its new name).
pub async fn resolve(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    notes::blocking(move || {
        let t = notes::target(&app, &headers, &at)?;
        t.may_change()?;
        let path = body["copy"].as_str().unwrap_or_default().to_string();
        let c = copy::parse(&path).filter(|_| notes::path_ok(&path)).ok_or_else(|| Error::BadRequest("That isn't a conflict copy.".into()))?;
        let keep = body["keep"].as_str().unwrap_or_default();
        if !["note", "copy", "both", "parts", "auto"].contains(&keep) {
            return Err(Error::BadRequest("Say what to keep: note, copy, both, parts or auto.".into()));
        }
        let mut cloud = notes::hold(&app.cloud, &t.instance, &t.vault)?;
        notes::has_vault(cloud.db(), &t.instance, &t.vault)?;
        cloud.room_for(0)?;
        let changed = || Error::Conflict("This changed on another device since it was shown here. Look at it again, then choose.".into());
        let copy_v = match notes::row(cloud.db(), &t.instance, &t.vault, &path)? {
            Some((v, _, false)) => v,
            _ => return Err(Error::Conflict("This copy isn't there any more. It may have been resolved on another device.".into())),
        };
        let note_row = notes::row(cloud.db(), &t.instance, &t.vault, &c.note)?;
        let note_v = match note_row {
            Some((v, _, false)) => Some(v),
            _ => None,
        };
        if body["copy_version"].as_i64() != Some(copy_v) || body["note_version"].as_i64() != Some(note_v.unwrap_or(0)) {
            return Err(changed());
        }
        let copy_bytes = cloud.read(&path).map_err(|e| Error::Internal(e.to_string()))?;
        let note_bytes = if note_v.is_some() { cloud.read(&c.note).map_err(|e| Error::Internal(e.to_string()))? } else { Vec::new() };
        let texts = text_of(&note_bytes).zip(text_of(&copy_bytes));

        let relation = texts.map(|(a, b)| compare::relation(a, b));
        let keep = match (keep, relation) {
            ("auto", Some(Relation::Same | Relation::FirstHasAll)) => "note",
            ("auto", Some(Relation::SecondHasAll)) => "copy",
            ("auto", _) => return Err(Error::Conflict("The note and its copy each have lines the other doesn't, so choose what to keep.".into())),
            (k, _) => k,
        };
        let by = t.who.device.as_str();
        let mut restore = Vec::new();
        let mut undo = json!({});
        // The note's new text, for copy and parts: its old text goes to the trash, then the new is written.
        let new_note = match keep {
            "copy" => Some(copy_bytes.clone()),
            "parts" => {
                let (a, b) = texts.ok_or_else(|| Error::BadRequest("These are too long to compare, so keep one or both.".into()))?;
                let blocks = compare::blocks(a, b);
                let picks: Option<Vec<Pick>> = body["picks"].as_array().map(|p| p.iter().map(pick_of).collect()).unwrap_or(None);
                let picks = picks.filter(|p| p.len() == blocks.iter().filter(|k| !k.same).count()).ok_or_else(|| Error::BadRequest("Choose a side for each change, then keep the chosen parts.".into()))?;
                Some(compare::picked(a, b, &blocks, &picks).into_bytes())
            }
            _ => None,
        };
        let mut kept_as = None;
        if let Some(text) = new_note {
            let base = match note_v {
                Some(v) => match cloud.delete(&c.note, v, by)? {
                    Ok(gone) => Some((v, gone)),
                    Err(_) => return Err(changed()),
                },
                None => None,
            };
            let written = match cloud.put(&c.note, base.map_or(note_row.map_or(0, |r| r.0), |b| b.1), text, by)? {
                Put::Saved { version, .. } => version,
                Put::Conflict(_) => return Err(changed()),
            };
            match base {
                Some((was, _)) => restore.push(json!({ "path": c.note, "was": was, "version": written })),
                None => undo["remove"] = json!(c.note),
            }
        }
        if keep == "both" {
            let to = {
                let db = cloud.db();
                let taken = |p: &str| matches!(notes::row(db, &t.instance, &t.vault, p), Ok(Some((_, _, false))));
                copy::kept(&c, &taken)
            };
            let base = notes::row(cloud.db(), &t.instance, &t.vault, &to)?.map_or(0, |r| r.0);
            if let Put::Conflict(_) = cloud.put(&to, base, copy_bytes, by)? {
                return Err(changed());
            }
            undo["move"] = json!({ "from": to, "to": path });
            kept_as = Some(to);
        }
        match cloud.delete(&path, copy_v, by)? {
            Ok(gone) if keep != "both" => restore.push(json!({ "path": path, "was": copy_v, "version": gone })),
            Ok(_) => {}
            Err(_) => return Err(changed()),
        }
        if !restore.is_empty() {
            undo["restore"] = json!(restore);
        }
        Ok(Json(json!({ "kept": keep, "relation": relation.map(relation_word), "note": c.note, "kept_as": kept_as, "undo": undo })))
    })
    .await
}

#[cfg(test)]
mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use crate::notes::tests::raw;
    use serde_json::{Value, json};

    #[test]
    fn conflict_copies_are_listed_compared_and_resolved_with_undo() {
        let (addr, code, data) = start_in("conflicts");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let auth = bearer(&owner["token"]);
        let h = [("Authorization", auth.as_str())];
        call(&addr, "POST", "/api/v1/notes", &h, Some(json!({ "name": "Work" })));
        let put = |p: &str, b: &str| {
            let (s, _, _) = raw(&addr, "PUT", &format!("/api/v1/notes/Work/file?path={}&base=0", p.replace(' ', "%20").replace('/', "%2F").replace(',', "%2C")), &auth, b.as_bytes());
            assert_eq!(s, 200, "{p}");
        };
        for (p, b) in [
            ("Same.md", "# Same\nOne line\n"),
            ("Same (conflict, Pixel, 2026-12-01).md", "# Same\r\nOne line \n"),
            ("Has.md", "# Has\nOne\nTwo\n"),
            ("Has (conflict, Pixel, 2026-12-01).md", "# Has\nTwo\n"),
            ("More.md", "# More\nOne\n"),
            ("More (conflict, Pixel, 2026-12-01).md", "# More\nOne\nTwo\n"),
            ("Plans/Trip.md", "# Trip\nBook seats\nPack a charger\n"),
            ("Plans/Trip (conflict, Pixel, 2026-12-01).md", "# Trip\nBook an aisle seat\nPack a charger\nPack a passport\n"),
            ("Ideas.md", "# Ideas\n"),
        ] {
            put(p, b);
        }
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path().join("notes/Work");
        let list = || call(&addr, "GET", "/api/v1/notes/Work/conflicts", &h, None).2["conflicts"].as_array().unwrap().clone();
        let find = |all: &[Value], copy: &str| all.iter().find(|c| c["copy"] == copy).cloned().unwrap();
        let resolve = |c: &Value, keep: &str, picks: Value| call(&addr, "POST", "/api/v1/notes/Work/resolve", &h, Some(json!({ "copy": c["copy"], "keep": keep, "picks": picks, "note_version": c["sides"]["note"]["version"].as_i64().unwrap_or(0), "copy_version": c["sides"]["copy"]["version"] })));
        let undo = |u: &Value| {
            if let Some(p) = u["remove"].as_str() {
                assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/remove", &h, Some(json!({ "path": p }))).0, 200);
            }
            if u["restore"].is_array() {
                assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/restore", &h, Some(json!({ "items": u["restore"] }))).0, 200);
            }
            if u["move"].is_object() {
                assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/move", &h, Some(u["move"].clone())).0, 200);
            }
        };
        let text = |p: &str| std::fs::read_to_string(home.join(p)).ok();
        let trashed = |p: &str, body: &str| std::fs::read_dir(data.join("trash")).unwrap().flatten().any(|d| std::fs::read_to_string(d.path().join("Work").join(p)).is_ok_and(|t| t == body));

        // Every copy, by its name, with its note, both sides' devices and how the two compare.
        let all = list();
        assert_eq!(all.len(), 4);
        let rel = |copy: &str| find(&all, copy)["relation"].as_str().unwrap().to_string();
        assert_eq!(rel("Same (conflict, Pixel, 2026-12-01).md"), "same");
        assert_eq!(rel("Has (conflict, Pixel, 2026-12-01).md"), "note_has_all");
        assert_eq!(rel("More (conflict, Pixel, 2026-12-01).md"), "copy_has_all");
        let trip = find(&all, "Plans/Trip (conflict, Pixel, 2026-12-01).md");
        assert_eq!((trip["note"].as_str(), trip["note_exists"].as_bool(), trip["device"].as_str(), trip["day"].as_str()), (Some("Plans/Trip.md"), Some(true), Some("Pixel"), Some("2026-12-01")));
        assert_eq!((trip["relation"].as_str(), trip["obvious"].as_bool()), (Some("differ"), Some(false)));
        assert_eq!((trip["sides"]["note"]["device"].as_str(), trip["sides"]["note"]["this"].as_bool()), (Some("Latitude"), Some(true)));
        assert_eq!(
            trip["blocks"],
            json!([
                { "same": true, "lines": ["# Trip"] },
                { "same": false, "note": ["Book seats"], "copy": ["Book an aisle seat"] },
                { "same": true, "lines": ["Pack a charger"] },
                { "same": false, "note": [], "copy": ["Pack a passport"] },
            ])
        );

        // Nothing to choose: the same, or the note has it all, and the copy goes to the trash.
        let same = find(&all, "Same (conflict, Pixel, 2026-12-01).md");
        let (s, _, done) = resolve(&same, "auto", json!(null));
        assert_eq!((s, done["kept"].as_str()), (200, Some("note")));
        assert!(text("Same (conflict, Pixel, 2026-12-01).md").is_none() && trashed("Same (conflict, Pixel, 2026-12-01).md", "# Same\r\nOne line \n"));
        undo(&done["undo"]);
        assert_eq!(text("Same (conflict, Pixel, 2026-12-01).md").as_deref(), Some("# Same\r\nOne line \n"), "Undo brings the copy back");
        // The copy has it all: the note takes its text, and the old text and the copy go to the trash.
        let more = find(&all, "More (conflict, Pixel, 2026-12-01).md");
        let (s, _, done) = resolve(&more, "auto", json!(null));
        assert_eq!((s, done["kept"].as_str()), (200, Some("copy")));
        assert_eq!(text("More.md").as_deref(), Some("# More\nOne\nTwo\n"));
        assert!(text("More (conflict, Pixel, 2026-12-01).md").is_none() && trashed("More.md", "# More\nOne\n") && trashed("More (conflict, Pixel, 2026-12-01).md", "# More\nOne\nTwo\n"));
        undo(&done["undo"]);
        assert_eq!((text("More.md").as_deref(), text("More (conflict, Pixel, 2026-12-01).md").as_deref()), (Some("# More\nOne\n"), Some("# More\nOne\nTwo\n")));
        // Each has lines the other doesn't: auto won't choose.
        assert_eq!(resolve(&trip, "auto", json!(null)).0, 409);

        // Keep the note.
        let all = list();
        let (s, _, _) = resolve(&find(&all, "Has (conflict, Pixel, 2026-12-01).md"), "note", json!(null));
        assert_eq!(s, 200);
        assert_eq!((text("Has.md").as_deref(), text("Has (conflict, Pixel, 2026-12-01).md")), (Some("# Has\nOne\nTwo\n"), None));
        // Keep the copy.
        let (s, _, _) = resolve(&find(&all, "More (conflict, Pixel, 2026-12-01).md"), "copy", json!(null));
        assert_eq!((s, text("More.md").as_deref()), (200, Some("# More\nOne\nTwo\n")));

        // Keep both: the copy becomes an ordinary note, and Undo moves it back.
        let (s, _, done) = resolve(&find(&all, "Same (conflict, Pixel, 2026-12-01).md"), "both", json!(null));
        assert_eq!((s, done["kept_as"].as_str()), (200, Some("Same (copy from Pixel).md")));
        assert_eq!((text("Same (copy from Pixel).md").as_deref(), text("Same (conflict, Pixel, 2026-12-01).md")), (Some("# Same\r\nOne line \n"), None));
        assert!(list().iter().all(|c| c["copy"] != "Same (conflict, Pixel, 2026-12-01).md"), "it's no longer a copy to resolve");
        undo(&done["undo"]);
        assert!(text("Same (conflict, Pixel, 2026-12-01).md").is_some() && text("Same (copy from Pixel).md").is_none());

        // A file changed since the page read it is refused, and so are parts not all chosen.
        let trip = find(&list(), "Plans/Trip (conflict, Pixel, 2026-12-01).md");
        let mut stale = trip.clone();
        stale["sides"]["note"]["version"] = json!(1);
        assert_eq!(resolve(&stale, "note", json!(null)).0, 409);
        assert_eq!(resolve(&trip, "parts", json!(["copy"])).0, 400);
        assert_eq!(resolve(&trip, "parts", json!(["copy", "maybe"])).0, 400);
        // Chosen parts: the aisle seat from the copy, and both sides' lines where only it added one.
        let (s, _, done) = resolve(&trip, "parts", json!(["copy", "both"]));
        assert_eq!(s, 200);
        assert_eq!(text("Plans/Trip.md").as_deref(), Some("# Trip\nBook an aisle seat\nPack a charger\nPack a passport\n"));
        assert!(text("Plans/Trip (conflict, Pixel, 2026-12-01).md").is_none() && trashed("Plans/Trip.md", "# Trip\nBook seats\nPack a charger\n"));
        // Resolved already: the same request again finds no copy.
        assert_eq!(resolve(&trip, "parts", json!(["copy", "both"])).0, 409);
        undo(&done["undo"]);
        assert_eq!(text("Plans/Trip.md").as_deref(), Some("# Trip\nBook seats\nPack a charger\n"));
        // A computer syncing sees ordinary changes: the note's latest text, and the copy back.
        let (_, _, ch) = call(&addr, "GET", "/api/v1/notes/Work/changes?since=0", &h, None);
        assert!(ch["files"].as_array().unwrap().iter().any(|f| f["path"] == "Plans/Trip (conflict, Pixel, 2026-12-01).md"));

        // A copy whose note was deleted: keeping the copy makes the note again, and Undo removes it.
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/remove", &h, Some(json!({ "path": "Ideas.md" }))).0, 200);
        put("Ideas (conflict, Pixel, 2026-12-02).md", "# Ideas\nA calendar view\n");
        let ideas = find(&list(), "Ideas (conflict, Pixel, 2026-12-02).md");
        assert_eq!((ideas["note_exists"].as_bool(), ideas["relation"].as_str()), (Some(false), Some("copy_has_all")));
        let (s, _, done) = resolve(&ideas, "auto", json!(null));
        assert_eq!((s, text("Ideas.md").as_deref()), (200, Some("# Ideas\nA calendar view\n")));
        undo(&done["undo"]);
        assert!(text("Ideas.md").is_none() && text("Ideas (conflict, Pixel, 2026-12-02).md").is_some());

        // Not a copy, or not a known one.
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/resolve", &h, Some(json!({ "copy": "Ideas.md", "keep": "note" }))).0, 400);
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/resolve", &h, Some(json!({ "copy": "../x (conflict, A, 2026-12-01).md", "keep": "note" }))).0, 400);
        assert_eq!(call(&addr, "GET", "/api/v1/notes/Home/conflicts", &h, None).0, 404);

        // A vault shared to read shows its copies and refuses to resolve one.
        let (_, _, invite) = call(&addr, "POST", "/api/v1/shares", &h, Some(json!({ "kind": "vault", "thing": "Work", "access": "read", "name": "Lee" })));
        let (_, _, guest) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": invite["code"], "name": "Lee", "device": "Desk" })));
        let lee = bearer(&guest["token"]);
        let (_, _, shares) = call(&addr, "GET", "/api/v1/shares", &[("Authorization", &lee)], None);
        let id = shares["with_me"][0]["id"].as_str().unwrap().to_string();
        let (s, _, seen) = call(&addr, "GET", &format!("/api/v1/shared-notes/{id}/conflicts"), &[("Authorization", &lee)], None);
        assert_eq!((s, seen["read_only"].as_bool(), seen["conflicts"].as_array().unwrap().len()), (200, Some(true), 3));
        let trip = find(seen["conflicts"].as_array().unwrap(), "Plans/Trip (conflict, Pixel, 2026-12-01).md");
        assert_eq!(trip["sides"]["note"]["this"], false, "another person's device isn't this one");
        let body = json!({ "copy": trip["copy"], "keep": "note", "note_version": trip["sides"]["note"]["version"], "copy_version": trip["sides"]["copy"]["version"] });
        assert_eq!(call(&addr, "POST", &format!("/api/v1/shared-notes/{id}/resolve"), &[("Authorization", &lee)], Some(body)).0, 403);
        assert!(text("Plans/Trip (conflict, Pixel, 2026-12-01).md").is_some());
        let _ = std::fs::remove_dir_all(&data);
    }
}
