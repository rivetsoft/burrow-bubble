//! Notes: Rivet Notes' vaults synced between a person's devices as plain files, and the phone
//! app's Notes tab.
//!
//! Each vault is a folder in the instance (instances/<id>/notes/<vault>/), with each file's
//! version, SHA-256 and size kept in SQLite. A device sends a file with the version it last saw
//! (its base). If the server's copy of a note changed since, the server merges the two from the
//! version both started from, kept in note_past, or without one keeps the text that has every
//! line of the other (`rivet-merge`); when they changed the same lines, the answer
//! is 409 and the device keeps both copies, the server's as the note and its own beside it as a
//! conflict copy. A deleted file leaves a marker and goes to the server's trash for 30 days.
//!
//! A vault shared with someone is reached through the share, at /api/v1/shared-notes/<share>/,
//! with the same calls; the files stay in the sharer's instance, and a share to read refuses
//! every change.
//!
//! Rivet memories is a vault of its own kind: the instance's Riveting memory folder
//! (instances/<id>/riveting/memory/), a file per Rivet and per room, there once Riveting has run.
//! Its Rivets write those files themselves, so each read first takes in what changed on disk as
//! new versions. A change from a device is made on the instance's Riveting thread, where Rivets
//! keep what they remember, so neither can overwrite the other between reading and writing; it
//! merges with a Rivet's change like any note. Only a computer changes it, only the files of
//! Rivets and rooms that exist, and never past a memory's size. It can't be shared, and AI
//! agents don't see it.
//!
//! The server's one lock is for its records. A vault's files are read and written with that lock
//! let go, under a lock of the vault's own, so a slow disk or a big file holds up that vault and
//! nothing else. Every change to a vault's files and their records is made holding its vault
//! ([`hold`]), which is what keeps versions in order and a merge on the text it read.

use crate::auth::{Error, Scope};
use crate::http::{App, Shared, lock_cloud, now, session};
use crate::store;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Json, Path, State};
use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use ring::digest::{SHA256, digest};
use rivet_team::memory::{FILE_MAX, Memories, Unfit};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// The largest file a vault takes: a picture or a PDF dropped into a note fits.
const MAX_FILE: usize = 64 * 1024 * 1024;
/// How long a deleted note is kept in the data folder's trash.
const TRASH_DAYS: i64 = 30;
/// The most notes the phone's list reads for titles and search.
pub(crate) const MAX_LISTED: usize = 5000;
/// The largest note the server merges, and keeps past versions of to merge from.
pub(crate) const MAX_MERGED: usize = 1024 * 1024;
/// How many past versions of each note are kept to merge from.
const PAST_KEPT: i64 = 20;
/// A code fence, which isn't a note's first line of text.
const FENCE: &str = "\x60\x60\x60";
/// The vault that is the instance's Riveting memory folder.
pub const MEMORIES: &str = "Rivet memories";

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/notes", get(vaults).post(make_vault))
        .route("/api/v1/notes/events", get(events))
        .route("/api/v1/notes/{vault}/changes", get(changes))
        .route("/api/v1/notes/{vault}/notes", get(list))
        .route("/api/v1/notes/{vault}/file", get(read).put(write).delete(remove))
        .route("/api/v1/shared-notes/{share}/changes", get(changes))
        .route("/api/v1/shared-notes/{share}/notes", get(list))
        .route("/api/v1/shared-notes/{share}/file", get(read).put(write).delete(remove))
        .route("/api/v1/notes/{vault}/move", post(crate::folders::move_files))
        .route("/api/v1/notes/{vault}/remove", post(crate::folders::remove))
        .route("/api/v1/notes/{vault}/restore", post(crate::folders::restore))
        .route("/api/v1/shared-notes/{share}/move", post(crate::folders::move_files))
        .route("/api/v1/shared-notes/{share}/remove", post(crate::folders::remove))
        .route("/api/v1/shared-notes/{share}/restore", post(crate::folders::restore))
        .route("/api/v1/notes/{vault}/conflicts", get(crate::conflicts::list))
        .route("/api/v1/notes/{vault}/resolve", post(crate::conflicts::resolve))
        .route("/api/v1/shared-notes/{share}/conflicts", get(crate::conflicts::list))
        .route("/api/v1/shared-notes/{share}/resolve", post(crate::conflicts::resolve))
        .route("/api/v1/notes/{vault}/todos", get(crate::todos::list).post(crate::todos::add).put(crate::todos::edit).delete(crate::todos::remove))
        .route("/api/v1/shared-notes/{share}/todos", get(crate::todos::list).post(crate::todos::add).put(crate::todos::edit).delete(crate::todos::remove))
        .layer(DefaultBodyLimit::max(MAX_FILE))
}

/// A vault's name: one folder name, not hidden.
fn vault_ok(name: &str) -> bool {
    !name.is_empty() && name.len() <= 100 && !name.starts_with('.') && !name.contains(['/', '\\', '\0']) && name.trim() == name
}

/// A file's place in a vault: folders and a name, none hidden, as Rivet Notes lists them.
pub fn path_ok(path: &str) -> bool {
    path.len() <= 1024 && !path.ends_with(".rivet-tmp") && path.split('/').all(|c| !c.is_empty() && c.len() <= 255 && !c.starts_with('.') && !c.contains(['\\', '\0']))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub(crate) fn vault_dir(data: &std::path::Path, instance: &str, vault: &str) -> PathBuf {
    if vault == MEMORIES {
        return store::instance_dir(data, instance).join("riveting").join("memory");
    }
    store::instance_dir(data, instance).join("notes").join(vault)
}

/// Whether the instance has Rivet memories: Riveting has run in it.
fn has_memories(data: &std::path::Path, instance: &str) -> bool {
    store::instance_dir(data, instance).join("riveting").is_dir()
}

/// Runs a request's work off the async workers: it reads and writes files, and may wait for a
/// vault another request holds.
pub(crate) async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, Error> + Send + 'static) -> Result<T, Error> {
    tokio::task::spawn_blocking(work).await.map_err(|e| Error::Internal(e.to_string()))?
}

/// A lock for each vault, by its folder. A vault's lock is kept for as long as the server runs.
static VAULTS: Mutex<Option<HashMap<PathBuf, &'static RwLock<()>>>> = Mutex::new(None);

fn lock_of(dir: &std::path::Path) -> &'static RwLock<()> {
    let mut all = VAULTS.lock().unwrap_or_else(|e| e.into_inner());
    all.get_or_insert_with(HashMap::new).entry(dir.to_path_buf()).or_insert_with(|| Box::leak(Box::new(RwLock::new(()))))
}

/// A vault held for one piece of work, with the server's records. Nothing else changes the
/// vault's files or their records until it is let go, so what was read from either still stands
/// when the work writes. It reads as the server's records ([`crate::auth::Cloud`]); the server's
/// lock is let go for each read or write of a file ([`Held::off`]), where other requests go on.
///
/// The vault's lock is always taken before the server's: never hold the server's lock while
/// asking for a vault.
pub(crate) struct Held<'a> {
    shared: &'a Shared,
    cloud: Option<MutexGuard<'a, crate::auth::Cloud>>,
    _read: Option<RwLockReadGuard<'static, ()>>,
    _write: Option<RwLockWriteGuard<'static, ()>>,
    instance: String,
    vault: String,
    dir: PathBuf,
}

impl std::ops::Deref for Held<'_> {
    type Target = crate::auth::Cloud;

    fn deref(&self) -> &crate::auth::Cloud {
        self.cloud.as_ref().expect("the server's lock is held outside off")
    }
}

/// Holds a vault to change it. Rivet memories' changes on disk are taken in first.
pub(crate) fn hold<'a>(shared: &'a Shared, instance: &str, vault: &str) -> Result<Held<'a>, Error> {
    held(shared, instance, vault, true)
}

/// Holds a vault to read a file as its records have it. Others may read it at the same time.
pub(crate) fn look<'a>(shared: &'a Shared, instance: &str, vault: &str) -> Result<Held<'a>, Error> {
    held(shared, instance, vault, false)
}

fn held<'a>(shared: &'a Shared, instance: &str, vault: &str, change: bool) -> Result<Held<'a>, Error> {
    let memories = vault == MEMORIES;
    // Only a vault that is there gets a lock, so asking for names that aren't makes none.
    let data = {
        let cloud = lock_cloud(shared);
        if !memories {
            has_vault(cloud.db(), instance, vault)?;
        }
        cloud.data.clone()
    };
    if memories && !has_memories(&data, instance) {
        return Err(Error::NotFound);
    }
    let dir = vault_dir(&data, instance, vault);
    let lock = lock_of(&dir);
    // Taking in Rivet memories writes records, so they are always held to change.
    let (read, write) = if change || memories { (None, Some(lock.write().unwrap_or_else(|e| e.into_inner()))) } else { (Some(lock.read().unwrap_or_else(|e| e.into_inner())), None) };
    let mut held = Held { shared, cloud: Some(lock_cloud(shared)), _read: read, _write: write, instance: instance.to_string(), vault: vault.to_string(), dir };
    if memories {
        held.take_in_memories()?;
    }
    Ok(held)
}

/// Checks that the vault a request is for is there, taking in Rivet memories' changes first.
fn open_vault(shared: &Shared, instance: &str, vault: &str) -> Result<(), Error> {
    if vault == MEMORIES {
        return hold(shared, instance, vault).map(|_| ());
    }
    has_vault(lock_cloud(shared).db(), instance, vault)
}

impl Held<'_> {
    /// Does file work with the server's lock let go, and takes it again after. The vault stays
    /// held throughout.
    pub(crate) fn off<T>(&mut self, work: impl FnOnce() -> T) -> T {
        self.cloud = None;
        let out = work();
        self.cloud = Some(lock_cloud(self.shared));
        out
    }

    /// A file's bytes.
    pub(crate) fn read(&mut self, path: &str) -> std::io::Result<Vec<u8>> {
        let file = self.dir.join(path);
        self.off(|| std::fs::read(file))
    }

    /// A note's text.
    pub(crate) fn text(&mut self, path: &str) -> std::io::Result<String> {
        let file = self.dir.join(path);
        self.off(|| std::fs::read_to_string(file))
    }

    /// Whether something is on disk at a place, in the records or not.
    pub(crate) fn on_disk(&mut self, path: &str) -> bool {
        let file = self.dir.join(path);
        self.off(|| file.exists())
    }

    /// Refuses a write of `incoming` bytes that wouldn't fit in the storage limit of the instance
    /// the vault is in. A vault shared with someone fills the sharer's instance, so the limit is
    /// the sharer's.
    pub(crate) fn room_for(&mut self, incoming: u64) -> Result<(), Error> {
        let (shared, instance) = (self.shared, self.instance.clone());
        self.off(|| crate::people::room_for(shared, &instance, incoming))
    }

    /// Takes in what changed in the memory folder since it was last read: a file a Rivet wrote
    /// gets a new version (kept to merge from), and one deleted is marked so.
    fn take_in_memories(&mut self) -> Result<(), Error> {
        let dir = self.dir.clone();
        let found: Vec<(String, Vec<u8>, String)> = self.off(|| {
            let mut found = Vec::new();
            for kind in ["rivets", "rooms"] {
                for e in std::fs::read_dir(dir.join(kind)).into_iter().flatten().flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let path = format!("{kind}/{name}");
                    if Memories::whose_of(&path).is_none() {
                        continue;
                    }
                    let Ok(bytes) = std::fs::read(e.path()) else { continue };
                    let hash = hex(digest(&SHA256, &bytes).as_ref());
                    found.push((path, bytes, hash));
                }
            }
            found
        });
        let instance = self.instance.as_str();
        let db = self.db();
        let mut seen = Vec::new();
        for (path, bytes, hash) in found {
            seen.push(path.clone());
            if matches!(row(db, instance, MEMORIES, &path)?, Some((_, h, false)) if h == hash) {
                continue;
            }
            let next = version(db, instance, MEMORIES)? + 1;
            db.execute(
                "INSERT INTO note_files (instance, vault, path, version, hash, size, modified, device, deleted) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'Riveting', 0)
                 ON CONFLICT (instance, vault, path) DO UPDATE SET version = excluded.version, hash = excluded.hash, size = excluded.size, modified = excluded.modified, device = excluded.device, deleted = 0",
                params![instance, MEMORIES, path, next, hash, bytes.len() as i64, now()],
            )?;
            db.execute("INSERT OR REPLACE INTO note_past (instance, vault, path, version, body) VALUES (?1, ?2, ?3, ?4, ?5)", params![instance, MEMORIES, path, next, bytes])?;
            db.execute("DELETE FROM note_past WHERE instance = ?1 AND vault = ?2 AND path = ?3 AND version NOT IN (SELECT version FROM note_past WHERE instance = ?1 AND vault = ?2 AND path = ?3 ORDER BY version DESC LIMIT ?4)", params![instance, MEMORIES, path, PAST_KEPT])?;
            changed(self, instance, MEMORIES, next);
        }
        let mut stmt = db.prepare("SELECT path FROM note_files WHERE instance = ?1 AND vault = ?2 AND deleted = 0")?;
        let gone: Vec<String> = stmt.query_map(params![instance, MEMORIES], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?.into_iter().filter(|p| !seen.contains(p)).collect();
        for path in gone {
            let next = version(db, instance, MEMORIES)? + 1;
            db.execute("UPDATE note_files SET version = ?4, deleted = 1, modified = ?5, device = 'Riveting' WHERE instance = ?1 AND vault = ?2 AND path = ?3", params![instance, MEMORIES, path, next, now()])?;
            changed(self, instance, MEMORIES, next);
        }
        Ok(())
    }
}

fn instance_of(app: &App, headers: &HeaderMap) -> Result<(String, crate::auth::Session), Error> {
    let who = session(&app.cloud, headers)?;
    Ok((who.instance.clone().ok_or(Error::NotFound)?, who))
}

/// The vault a request is for: one of the person's own, by name, or one shared with them, by
/// the share's id. With whether they may change it, and who shared it.
pub(crate) struct Target {
    pub(crate) instance: String,
    pub(crate) vault: String,
    pub(crate) edit: Option<String>,
    pub(crate) who: crate::auth::Session,
    /// Through a share, when it was made.
    pub(crate) shared: Option<i64>,
}

pub(crate) fn target(app: &App, headers: &HeaderMap, at: &HashMap<String, String>) -> Result<Target, Error> {
    let who = session(&app.cloud, headers)?;
    if let Some(id) = at.get("share") {
        let g = lock_cloud(&app.cloud).granted(&who, id, "vault")?;
        return Ok(Target { instance: g.instance, vault: g.thing, edit: if g.edit { None } else { Some(g.by) }, who, shared: Some(g.created) });
    }
    let instance = who.instance.clone().ok_or(Error::NotFound)?;
    Ok(Target { instance, vault: at.get("vault").cloned().unwrap_or_default(), edit: None, who, shared: None })
}

impl Target {
    /// Refuses a change to a vault shared to read only.
    pub(crate) fn may_change(&self) -> Result<(), Error> {
        match &self.edit {
            Some(by) => Err(Error::Forbidden(format!("{by} shared this vault with you to read. Ask them if you need to change it."))),
            None => Ok(()),
        }
    }
}

pub(crate) fn has_vault(db: &Connection, instance: &str, vault: &str) -> Result<(), Error> {
    if !vault_ok(vault) {
        return Err(Error::NotFound);
    }
    db.query_row("SELECT 1 FROM note_vaults WHERE instance = ?1 AND name = ?2", params![instance, vault], |_| Ok(())).optional()?.ok_or(Error::NotFound)
}

fn version(db: &Connection, instance: &str, vault: &str) -> Result<i64, Error> {
    Ok(db.query_row("SELECT COALESCE(MAX(version), 0) FROM note_files WHERE instance = ?1 AND vault = ?2", params![instance, vault], |r| r.get(0))?)
}

/// A file's row: version, hash and whether it's deleted.
pub(crate) fn row(db: &Connection, instance: &str, vault: &str, path: &str) -> Result<Option<(i64, String, bool)>, Error> {
    Ok(db.query_row("SELECT version, hash, deleted FROM note_files WHERE instance = ?1 AND vault = ?2 AND path = ?3", params![instance, vault, path], |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0))).optional()?)
}

/// Tells the devices following notes that a vault changed. Nobody following is no error.
fn changed(cloud: &crate::auth::Cloud, instance: &str, vault: &str, version: i64) {
    let _ = cloud.notes_changed.send((instance.to_string(), vault.to_string(), version));
}

/// The notes' event stream (Server-Sent Events): `{"type":"notes","vault":…,"version":…}` each
/// time a file changes in a vault this person can see, their own by its name and one shared with
/// them by "/" and the share's id, as the web app knows them. It says only that a vault changed;
/// the device then asks for the changes since the version it has, so events carry no ids and a
/// device that was away asks once when it's back. A share to read gets them like any other. The
/// stream ends when the device is forgotten.
async fn events(State(app): State<App>, headers: HeaderMap) -> Result<Response, Error> {
    let who = session(&app.cloud, &headers)?;
    let token = crate::http::token_of(&headers).ok_or(Error::Unauthorized)?;
    let rx = lock_cloud(&app.cloud).notes_changed.subscribe();
    let mut beat = tokio::time::interval(crate::riveting::HEARTBEAT);
    beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let state = (rx, beat, app.cloud.clone(), token, who, app.rivetings.stopping());
    let stream = futures_util::stream::unfold(state, |(mut rx, mut beat, cloud, token, who, mut stopping)| async move {
        loop {
            if *stopping.borrow_and_update() {
                return None;
            }
            let chunk = tokio::select! {
                _ = stopping.changed() => return None,
                got = rx.recv() => match got {
                    Ok((instance, vault, version)) => {
                        let key = if who.instance.as_deref() == Some(instance.as_str()) {
                            Some(vault)
                        } else {
                            let cloud = lock_cloud(&cloud);
                            cloud.db().query_row("SELECT id FROM shares WHERE person = ?1 AND kind = 'vault' AND instance = ?2 AND thing = ?3", params![who.person, instance, vault], |r| r.get::<_, String>(0)).optional().ok().flatten().map(|id| format!("/{id}"))
                        };
                        let Some(key) = key else { continue };
                        Bytes::from(format!("data: {}\n\n", json!({ "type": "notes", "vault": key, "version": version })))
                    }
                    // Too far behind to say which: every vault may have changed.
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => Bytes::from(format!("data: {}\n\n", json!({ "type": "notes" }))),
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
                },
                _ = beat.tick() => {
                    if lock_cloud(&cloud).session(&token, now()).is_err() {
                        return None;
                    }
                    Bytes::from_static(b": still here\n\n")
                }
            };
            return Some((Ok::<_, std::convert::Infallible>(chunk), (rx, beat, cloud, token, who, stopping)));
        }
    });
    let mut res = Response::new(axum::body::Body::from_stream(stream));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("text/event-stream"));
    h.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
    h.insert("x-accel-buffering", header::HeaderValue::from_static("no"));
    Ok(res)
}

fn conflict(current: i64) -> Response {
    (StatusCode::CONFLICT, Json(json!({ "error": "This file changed on another device since this one last synced.", "version": current }))).into_response()
}

async fn vaults(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    blocking(move || {
        let who = session(&app.cloud, &headers)?;
        let instance = who.instance.clone().unwrap_or_default();
        // Holding Rivet memories takes in what the Rivets wrote, before anything is counted.
        let memories = !instance.is_empty() && hold(&app.cloud, &instance, MEMORIES).is_ok();
        let cloud = lock_cloud(&app.cloud);
        let db = cloud.db();
        let mut stmt = db.prepare(
            "SELECT v.name, (SELECT COUNT(*) FROM note_files f WHERE f.instance = v.instance AND f.vault = v.name AND f.deleted = 0 AND f.path LIKE '%.md'),
                (SELECT COALESCE(MAX(version), 0) FROM note_files f WHERE f.instance = v.instance AND f.vault = v.name)
         FROM note_vaults v WHERE v.instance = ?1 ORDER BY v.name COLLATE NOCASE",
        )?;
        let mut list: Vec<Value> = stmt.query_map([&instance], |r| Ok(json!({ "name": r.get::<_, String>(0)?, "notes": r.get::<_, i64>(1)?, "version": r.get::<_, i64>(2)? })))?.collect::<Result<_, _>>()?;
        drop(stmt);
        for v in &mut list {
            v["ai"] = json!(crate::ai::allowed(db, &cloud.data, &instance, "notes", v["name"].as_str().unwrap_or_default()));
        }
        if memories {
            let notes: i64 = db.query_row("SELECT COUNT(*) FROM note_files WHERE instance = ?1 AND vault = ?2 AND deleted = 0", params![instance, MEMORIES], |r| r.get(0))?;
            list.push(json!({ "name": MEMORIES, "notes": notes, "version": version(db, &instance, MEMORIES)?, "memories": true, "read_only": who.scope != Scope::Full, "ai": true }));
        }
        let mut stmt = db.prepare(
            "SELECT s.id, s.thing, s.access, p.name, (SELECT COUNT(*) FROM note_files f WHERE f.instance = s.instance AND f.vault = s.thing AND f.deleted = 0 AND f.path LIKE '%.md'),
                (SELECT COALESCE(MAX(version), 0) FROM note_files f WHERE f.instance = s.instance AND f.vault = s.thing)
         FROM shares s JOIN people p ON p.id = s.by_person WHERE s.person = ?1 AND s.kind = 'vault' ORDER BY s.thing COLLATE NOCASE, p.name COLLATE NOCASE",
        )?;
        let shared: Vec<Value> =
            stmt.query_map([&who.person], |r| Ok(json!({ "share": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "access": r.get::<_, String>(2)?, "by": r.get::<_, String>(3)?, "notes": r.get::<_, i64>(4)?, "version": r.get::<_, i64>(5)? })))?.collect::<Result<_, _>>()?;
        Ok(Json(json!({ "vaults": list, "shared": shared })))
    })
    .await
}

/// Makes a vault on the server, or says it's there. Only a computer adds vaults.
async fn make_vault(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let (instance, who) = instance_of(&app, &headers)?;
    if who.scope != Scope::Full {
        return Err(Error::Forbidden("A phone can't add vaults. Turn on sync for a vault in Rivet Notes on a computer.".into()));
    }
    let name = body.get("name").and_then(Value::as_str).unwrap_or_default().trim().to_string();
    if !vault_ok(&name) {
        return Err(Error::BadRequest("A vault's name is a folder's name: not empty, with no slash, and not starting with a dot.".into()));
    }
    blocking(move || {
        // A computer turning on sync for a folder named Rivet memories joins the Riveting memory folder.
        if name == MEMORIES {
            let cloud = hold(&app.cloud, &instance, MEMORIES).map_err(|_| Error::BadRequest("Rivet memories is the name kept for your Rivets' memories on the server. Choose another name.".into()))?;
            return Ok((StatusCode::OK, Json(json!({ "name": name, "version": version(cloud.db(), &instance, MEMORIES)? }))).into_response());
        }
        let (made, data) = {
            let cloud = lock_cloud(&app.cloud);
            (cloud.db().execute("INSERT OR IGNORE INTO note_vaults (instance, name, created) VALUES (?1, ?2, ?3)", params![instance, name, now()])?, cloud.data.clone())
        };
        store::make_private_dir(&vault_dir(&data, &instance, &name)).map_err(Error::Internal)?;
        let v = version(lock_cloud(&app.cloud).db(), &instance, &name)?;
        Ok((if made > 0 { StatusCode::CREATED } else { StatusCode::OK }, Json(json!({ "name": name, "version": v }))).into_response())
    })
    .await
}

/// Every file changed since a version: what a device takes on each pass. From 0, deleted files
/// are left out.
async fn changes(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, uri: Uri) -> Result<Json<Value>, Error> {
    let Target { instance, vault, edit, who, .. } = target(&app, &headers, &at)?;
    let q = query(&uri);
    let since: i64 = q.get("since").and_then(|s| s.parse().ok()).unwrap_or(0);
    blocking(move || {
        open_vault(&app.cloud, &instance, &vault)?;
        let cloud = lock_cloud(&app.cloud);
        let db = cloud.db();
        // Only a computer changes Rivet memories; a phone reads them.
        let read_only = edit.is_some() || (vault == MEMORIES && who.scope != Scope::Full);
        // Each file with the name of the device, or the AI agent, that last changed it.
        let mut stmt = db.prepare(
            "SELECT f.path, f.version, f.hash, f.size, f.modified, f.deleted, COALESCE((SELECT name FROM devices d WHERE d.id = f.device), (SELECT name FROM agents a WHERE 'agent:' || a.id = f.device))
         FROM note_files f WHERE f.instance = ?1 AND f.vault = ?2 AND f.version > ?3 AND (?3 > 0 OR f.deleted = 0) ORDER BY f.version",
        )?;
        let files: Vec<Value> = stmt
            .query_map(params![instance, vault, since], |r| {
                Ok(json!({ "path": r.get::<_, String>(0)?, "version": r.get::<_, i64>(1)?, "hash": r.get::<_, String>(2)?, "size": r.get::<_, i64>(3)?, "modified": r.get::<_, i64>(4)?, "deleted": r.get::<_, i64>(5)? != 0, "device": r.get::<_, Option<String>>(6)?.unwrap_or_default() }))
            })?
            .collect::<Result<_, _>>()?;
        Ok(Json(json!({ "version": version(db, &instance, &vault)?, "files": files, "read_only": read_only })))
    })
    .await
}

/// A note's title, its first lines and its tags, for the phone's list: the frontmatter's title,
/// else the file's name, as Rivet Notes shows them.
pub(crate) fn summary(path: &str, text: &str) -> (String, String, Vec<String>) {
    let stem = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".md").to_string();
    let mut title = String::new();
    let mut tags = Vec::new();
    let mut body = text;
    if let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))
        && let Some(end) = rest.find("\n---")
    {
        let mut in_tags = false;
        for line in rest[..end].lines() {
            if let Some(t) = line.strip_prefix("title:") {
                title = t.trim().trim_matches(['"', '\'']).to_string();
            }
            if let Some(t) = line.strip_prefix("tags:") {
                let t = t.trim().trim_start_matches('[').trim_end_matches(']');
                tags.extend(t.split(',').map(|x| x.trim().trim_matches(['"', '\'']).trim_start_matches('#').to_string()).filter(|x| !x.is_empty()));
                in_tags = t.is_empty();
            } else if in_tags && let Some(t) = line.trim_start().strip_prefix("- ") {
                tags.push(t.trim().trim_matches(['"', '\'']).trim_start_matches('#').to_string());
            } else {
                in_tags = false;
            }
        }
        body = rest[end + 4..].trim_start_matches(['-', '\r', '\n']);
    }
    let snippet: String = body.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with(FENCE)).take(3).map(|l| plain(&crate::todos::parse(0, l).map_or(l.to_string(), |t| t.title))).collect::<Vec<_>>().join(" ").chars().take(160).collect();
    (if title.is_empty() { stem } else { title }, snippet, tags)
}

/// A line's words without its Markdown: no quote or list marks, no task box, no emphasis.
fn plain(line: &str) -> String {
    let mut l = line.trim_start_matches('>').trim_start();
    let digits = l.len() - l.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if let Some(rest) = l.strip_prefix(['-', '*', '+']).filter(|r| r.starts_with(' ')) {
        l = rest.trim_start();
    } else if digits > 0
        && let Some(rest) = l[digits..].strip_prefix(['.', ')']).filter(|r| r.starts_with(' '))
    {
        l = rest.trim_start();
    }
    for box_ in ["[ ] ", "[x] ", "[X] "] {
        if let Some(rest) = l.strip_prefix(box_) {
            l = rest;
        }
    }
    l.replace("**", "").replace("__", "").replace('`', "")
}

/// A Markdown task's line (`- [ ] …`, `- [/] …` or `- [x] …`), as Rivet Notes reads one.
pub(crate) fn is_task(line: &str) -> bool {
    let b = line.trim_start().as_bytes();
    b.len() >= 5 && matches!(b[0], b'-' | b'*' | b'+') && b[1] == b' ' && b[2] == b'[' && matches!(b[3], b' ' | b'x' | b'X' | b'/') && b[4] == b']' && (b.len() == 5 || b[5] == b' ')
}

/// A note's task lines outside code blocks, each with its line in the file (counting from 0),
/// for the web app's Todos to read and tick the way Rivet Notes does.
fn task_lines(text: &str) -> Vec<Value> {
    let mut fence = false;
    let mut out = Vec::new();
    for (i, l) in text.lines().enumerate() {
        let t = l.trim_start();
        if t.starts_with(FENCE) || t.starts_with("~~~") {
            fence = !fence;
        } else if !fence && is_task(l) {
            out.push(json!({ "line": i, "text": l.trim_end_matches('\r') }));
        }
    }
    out
}

/// One of Rivet Notes' settings, when a computer of this person's syncs them.
fn notes_setting(db: &Connection, instance: Option<&str>, key: &str) -> Option<String> {
    instance.and_then(|i| db.query_row("SELECT value FROM setting_keys WHERE instance = ?1 AND app = 'rivet-notes' AND key = ?2", params![i, key], |r| r.get(0)).optional().ok().flatten())
}

/// The tags that make a task a super todo, from Rivet Notes' synced settings, else its default.
pub(crate) fn todo_tags(db: &Connection, instance: Option<&str>) -> Vec<String> {
    let tags: Vec<String> = notes_setting(db, instance, "todo_tags").unwrap_or_default().split(',').map(|t| t.trim().trim_start_matches('#').to_lowercase()).filter(|t| !t.is_empty()).collect();
    if tags.is_empty() { vec!["task".into()] } else { tags }
}

/// The folder pictures pasted into a note go in, as Rivet Notes keeps them: its synced setting
/// ("" is the top of the vault), else its default.
fn attachments_folder(db: &Connection, instance: Option<&str>) -> String {
    let folder = notes_setting(db, instance, "attachments_folder").map(|f| f.trim().trim_matches('/').to_string());
    folder.filter(|f| f.is_empty() || path_ok(&format!("{f}/a.png"))).unwrap_or_else(|| "Attachments".into())
}

/// The vault's notes for the phone, newest first, each with its title, first lines and tags, and
/// the folder pictures pasted into a note go in.
/// With ?q=, only the notes whose title, tags or text has every word. With ?tasks=1, each note's
/// task lines too, and the tags that make a task a super todo.
async fn list(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, uri: Uri) -> Result<Json<Value>, Error> {
    let Target { instance, vault, who, .. } = target(&app, &headers, &at)?;
    let q = query(&uri);
    let with_tasks = q.get("tasks").is_some_and(|t| t == "1");
    let words: Vec<String> = q.get("q").map(|s| s.to_lowercase().split_whitespace().map(String::from).collect()).unwrap_or_default();
    blocking(move || {
        open_vault(&app.cloud, &instance, &vault)?;
        // The server's lock is held to read the vault's records, then let go while its files are read.
        let (dir, rows, linked, mut out) = {
            let cloud = lock_cloud(&app.cloud);
            let db = cloud.db();
            let dir = vault_dir(&cloud.data, &instance, &vault);
            let mut stmt = db.prepare("SELECT path, version, modified, size FROM note_files WHERE instance = ?1 AND vault = ?2 AND deleted = 0 AND path LIKE '%.md' ORDER BY modified DESC, path LIMIT ?3")?;
            let rows: Vec<(String, i64, i64, i64)> = stmt.query_map(params![instance, vault, MAX_LISTED as i64], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
            // The person's own notes say which are shared by link, for the list's Shared marker.
            let linked = if who.instance.as_deref() == Some(instance.as_str()) { cloud.linked_in(&instance, &vault, now())? } else { HashMap::new() };
            let mut out = json!({ "version": version(db, &instance, &vault)?, "attachments": attachments_folder(db, who.instance.as_deref()) });
            if with_tasks {
                out["todo_tags"] = json!(todo_tags(db, who.instance.as_deref()));
            }
            (dir, rows, linked, out)
        };
        let mut notes = Vec::new();
        for (path, v, modified, size) in rows {
            let text = std::fs::read_to_string(dir.join(&path)).unwrap_or_default();
            let (title, snippet, tags) = summary(&path, &text);
            if !words.is_empty() {
                let hay = format!("{title}\n{}\n{text}", tags.join(" ")).to_lowercase();
                if !words.iter().all(|w| hay.contains(w.as_str())) {
                    continue;
                }
            }
            let open_tasks = text.lines().filter(|l| l.trim_start().starts_with("- [ ]")).count();
            let mut note = json!({ "path": path, "version": v, "modified": modified, "size": size, "title": title, "snippet": snippet, "tags": tags, "open_tasks": open_tasks });
            if with_tasks {
                note["tasks"] = Value::Array(task_lines(&text));
            }
            if linked.contains_key(&path) {
                note["link"] = json!(true);
            }
            notes.push(note);
        }
        out["notes"] = Value::Array(notes);
        Ok(Json(out))
    })
    .await
}

/// The request's ?key=value pairs, decoded.
pub(crate) fn query(uri: &Uri) -> HashMap<String, String> {
    uri.query().unwrap_or("").split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), crate::dav::percent_decode(v).unwrap_or_default())).collect()
}

fn path_of(q: &HashMap<String, String>) -> Result<String, Error> {
    let p = q.get("path").cloned().unwrap_or_default();
    if path_ok(&p) { Ok(p) } else { Err(Error::BadRequest("That isn't a place a vault keeps files.".into())) }
}

/// A file's bytes. A note comes as plain text, a picture as its kind so a note can show it, and
/// anything else as a download. Each is sandboxed, so a file in a vault never runs as a page of
/// this server.
async fn read(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, uri: Uri) -> Result<Response, Error> {
    let Target { instance, vault, .. } = target(&app, &headers, &at)?;
    let q = query(&uri);
    let path = path_of(&q)?;
    blocking(move || {
        // The vault is held while the file is read, so the bytes are the version its records say.
        let (v, hash, bytes) = {
            let mut cloud = look(&app.cloud, &instance, &vault)?;
            let Some((v, hash, false)) = row(cloud.db(), &instance, &vault, &path)? else { return Err(Error::NotFound) };
            (v, hash, cloud.read(&path).map_err(|_| Error::NotFound)?)
        };
        let md = path.ends_with(".md");
        let kind = if md { "text/plain; charset=utf-8" } else { picture_kind(&path).unwrap_or("application/octet-stream") };
        let mut res = ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "no-store"), (header::CONTENT_SECURITY_POLICY, "sandbox"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes).into_response();
        let h = res.headers_mut();
        h.insert("x-rivet-version", v.into());
        h.insert(header::ETAG, format!("\"{hash}\"").parse().expect("a hex hash"));
        if !md {
            h.insert(header::CONTENT_DISPOSITION, "attachment".parse().expect("a plain header"));
        }
        Ok(res)
    })
    .await
}

/// A picture's type by its file's ending, as Rivet Notes takes them into a vault.
pub(crate) fn picture_kind(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        _ => return None,
    })
}

fn base_of(q: &HashMap<String, String>) -> Result<i64, Error> {
    q.get("base").and_then(|b| b.parse().ok()).ok_or_else(|| Error::BadRequest("Say which version this change was made on (base).".into()))
}

fn mergeable(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".md")
}

/// A note changed on the server since `base`, merged with this device's text. From the version
/// both started from, when the server still has it, each side's changes are kept unless they
/// changed the same lines differently. Without it (a device that just joined the vault sends
/// base 0, and only the last versions are kept), a text that is an earlier version of the note
/// is a device that's behind, so the note stands; otherwise the one that has every line of the
/// other is kept. None when each has lines the other doesn't: the device keeps both copies.
fn merged(held: &mut Held, path: &str, base: i64, mine: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    if !mergeable(path) || mine.len() > MAX_MERGED {
        return Ok(None);
    }
    let theirs = held.read(path).map_err(|e| Error::Internal(e.to_string()))?;
    let (Ok(theirs), Ok(mine)) = (String::from_utf8(theirs), std::str::from_utf8(mine)) else { return Ok(None) };
    let (instance, vault) = (held.instance.clone(), held.vault.clone());
    let was = held.db().query_row("SELECT body FROM note_past WHERE instance = ?1 AND vault = ?2 AND path = ?3 AND version = ?4", params![instance, vault, path, base], |r| r.get::<_, Vec<u8>>(0)).optional()?;
    if let Some(was) = was.and_then(|b| String::from_utf8(b).ok()) {
        return Ok(held.off(|| rivet_merge::merge3(&was, &theirs, mine).or_else(|| rivet_merge::merge2(&theirs, mine).map(String::from)).map(String::into_bytes)));
    }
    let past: Vec<Vec<u8>> = {
        let mut stmt = held.db().prepare("SELECT body FROM note_past WHERE instance = ?1 AND vault = ?2 AND path = ?3")?;
        stmt.query_map(params![instance, vault, path], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    Ok(held.off(|| {
        if past.iter().filter_map(|b| std::str::from_utf8(b).ok()).any(|old| rivet_merge::compare::relation(old, mine) == rivet_merge::compare::Relation::Same) {
            return Some(theirs.into_bytes());
        }
        rivet_merge::merge2(&theirs, mine).map(|kept| kept.as_bytes().to_vec())
    }))
}

/// Writes a file made or changed on a device. Its base is the version the device last had (0
/// for a new file). When the server's copy changed since, a note is merged with it if the two
/// changed different lines (the answer says `merged`, and the device reads the note again);
/// otherwise nothing is written and the answer is 409. A file deleted on the server can always
/// be written again: an edit wins over a delete.
async fn write(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, uri: Uri, bytes: Bytes) -> Result<Response, Error> {
    let t = target(&app, &headers, &at)?;
    t.may_change()?;
    let Target { instance, vault, who, .. } = t;
    let q = query(&uri);
    let path = path_of(&q)?;
    let base = base_of(&q)?;
    if vault == MEMORIES && !at.contains_key("share") {
        return change_memory(&app, &headers, path, base, Some(bytes.to_vec())).await;
    }
    blocking(move || {
        let mut cloud = hold(&app.cloud, &instance, &vault)?;
        cloud.room_for(bytes.len() as u64)?;
        Ok(match cloud.put(&path, base, bytes.to_vec(), &who.device)? {
            Put::Saved { version, hash, merged } => Json(json!({ "version": version, "hash": hash, "merged": merged })).into_response(),
            Put::Conflict(v) => conflict(v),
        })
    })
    .await
}

/// A file in Rivet memories written (`bytes`) or deleted from a computer. It's done on the
/// instance's Riveting thread with what the Rivets wrote taken in first, so a Rivet keeping a line
/// at the same moment either comes before it, and is merged, or after it, and reads it. A memory
/// past its size is refused rather than cut.
async fn change_memory(app: &App, headers: &HeaderMap, path: String, base: i64, bytes: Option<Vec<u8>>) -> Result<Response, Error> {
    let not_a_memory = || Error::BadRequest("Rivet memories has a file for each Rivet and each room, and nothing else.".into());
    let whose = match &bytes {
        None => Memories::whose_of(&path).ok_or_else(not_a_memory)?,
        Some(b) => Memories::check(&path, b).map_err(|unfit| match unfit {
            Unfit::NotAMemory => not_a_memory(),
            Unfit::TooLong => Error::BadRequest(format!("A memory holds up to {} KB. Take some lines out, then save it again.", FILE_MAX / 1024)),
            Unfit::NotText => Error::BadRequest("A memory is plain text.".into()),
        })?,
    };
    let shared = app.cloud.clone();
    let done = crate::riveting::with_memory(app, headers, whose, move |instance, device| {
        // Holding the vault takes in what the Rivets wrote.
        let mut cloud = hold(&shared, instance, MEMORIES)?;
        Ok(match bytes {
            Some(b) => match cloud.put(&path, base, b, device)? {
                Put::Saved { version, hash, merged } => json!({ "version": version, "hash": hash, "merged": merged }),
                Put::Conflict(v) => json!({ "conflict": v }),
            },
            None => match cloud.delete(&path, base, device)? {
                Ok(v) => json!({ "version": v }),
                Err(v) => json!({ "conflict": v }),
            },
        })
    })
    .await?;
    Ok(match done["conflict"].as_i64() {
        Some(v) => conflict(v),
        None => Json(done).into_response(),
    })
}

/// What a write did: saved (perhaps merged with a change made elsewhere), or refused because
/// the file changed since `base` on lines this change touches too.
pub(crate) enum Put {
    Saved { version: i64, hash: String, merged: bool },
    Conflict(i64),
}

impl Held<'_> {
    /// Writes a file in the vault, as a device's sync or an agent does: the same versions, merge
    /// and past versions either way. `by` is the device or agent that made the change.
    pub(crate) fn put(&mut self, path: &str, base: i64, bytes: Vec<u8>, by: &str) -> Result<Put, Error> {
        let (instance, vault) = (self.instance.clone(), self.vault.clone());
        let file = self.dir.join(path);
        let mut bytes = bytes;
        let mut hash = self.off(|| hex(digest(&SHA256, &bytes).as_ref()));
        let mut merge = false;
        let current = row(self.db(), &instance, &vault, path)?;
        let was_there = matches!(current, Some((_, _, false)));
        match current {
            Some((v, h, false)) if h == hash => return Ok(Put::Saved { version: v, hash: h, merged: false }),
            Some((v, h, false)) if v != base => {
                let Some(both) = merged(self, path, base, &bytes)? else { return Ok(Put::Conflict(v)) };
                hash = hex(digest(&SHA256, &both).as_ref());
                (bytes, merge) = (both, true);
                if hash == h {
                    return Ok(Put::Saved { version: v, hash: h, merged: true });
                }
            }
            _ => {}
        }
        self.off(|| {
            let parent = file.parent().expect("a file in a folder");
            std::fs::create_dir_all(parent)?;
            let tmp = parent.join(format!(".{}.rivet-upload", file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
            std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, &file))
        })
        .map_err(|e| Error::Internal(e.to_string()))?;
        let db = self.db();
        // A new note where one was deleted is a note of its own: no link left from the old one
        // shares it.
        if !was_there {
            crate::note_links::deleted(db, &instance, &vault, path)?;
        }
        let next = version(db, &instance, &vault)? + 1;
        db.execute(
            "INSERT INTO note_files (instance, vault, path, version, hash, size, modified, device, deleted) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)
             ON CONFLICT (instance, vault, path) DO UPDATE SET version = excluded.version, hash = excluded.hash, size = excluded.size, modified = excluded.modified, device = excluded.device, deleted = 0",
            params![instance, vault, path, next, hash, bytes.len() as i64, now(), by],
        )?;
        if mergeable(path) && bytes.len() <= MAX_MERGED {
            db.execute("INSERT OR REPLACE INTO note_past (instance, vault, path, version, body) VALUES (?1, ?2, ?3, ?4, ?5)", params![instance, vault, path, next, bytes])?;
            db.execute("DELETE FROM note_past WHERE instance = ?1 AND vault = ?2 AND path = ?3 AND version NOT IN (SELECT version FROM note_past WHERE instance = ?1 AND vault = ?2 AND path = ?3 ORDER BY version DESC LIMIT ?4)", params![instance, vault, path, PAST_KEPT])?;
        }
        changed(self, &instance, &vault, next);
        Ok(Put::Saved { version: next, hash, merged: merge })
    }

    /// Deletes a file into the trash, unless it changed since `base` (then the server's version,
    /// as the error). Gives the version of the delete.
    pub(crate) fn delete(&mut self, path: &str, base: i64, by: &str) -> Result<Result<i64, i64>, Error> {
        let (instance, vault) = (self.instance.clone(), self.vault.clone());
        let v = match row(self.db(), &instance, &vault, path)? {
            None => return Err(Error::NotFound),
            Some((v, _, true)) => return Ok(Ok(v)),
            Some((v, _, false)) if v != base => return Ok(Err(v)),
            Some((v, _, false)) => v,
        };
        let file = self.dir.join(path);
        let trash = self.data.join("trash");
        let at = now();
        // A note deleted by mistake can be put back from the trash for 30 days, at its place in its vault.
        let kept = trash.join(format!("{instance}-note-{v}-{at}")).join(&vault).join(path);
        self.off(|| {
            store::make_private_dir(&trash)?;
            for old in std::fs::read_dir(&trash).into_iter().flatten().flatten() {
                let when = old.file_name().to_string_lossy().rsplit('-').next().and_then(|t| t.parse::<i64>().ok());
                if when.is_some_and(|t| t < at - TRASH_DAYS * 24 * 60 * 60) {
                    let _ = std::fs::remove_dir_all(old.path());
                }
            }
            std::fs::create_dir_all(kept.parent().expect("a file in a folder")).map_err(|e| e.to_string())?;
            if file.exists() {
                std::fs::rename(&file, &kept).map_err(|e| e.to_string())?;
            }
            Ok(())
        })
        .map_err(Error::Internal)?;
        let db = self.db();
        let next = version(db, &instance, &vault)? + 1;
        db.execute("UPDATE note_files SET version = ?4, deleted = 1, modified = ?5, device = ?6 WHERE instance = ?1 AND vault = ?2 AND path = ?3", params![instance, vault, path, next, at, by])?;
        crate::note_links::deleted(db, &instance, &vault, path)?;
        changed(self, &instance, &vault, next);
        Ok(Ok(next))
    }
}

/// Deletes a file deleted on a device, if it hasn't changed on the server since (else 409: an
/// edit wins over a delete). The file goes to the server's trash for 30 days.
async fn remove(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, uri: Uri) -> Result<Response, Error> {
    let t = target(&app, &headers, &at)?;
    t.may_change()?;
    let Target { instance, vault, who, .. } = t;
    let q = query(&uri);
    let path = path_of(&q)?;
    let base = base_of(&q)?;
    if vault == MEMORIES && !at.contains_key("share") {
        return change_memory(&app, &headers, path, base, None).await;
    }
    blocking(move || {
        let mut cloud = hold(&app.cloud, &instance, &vault)?;
        Ok(match cloud.delete(&path, base, &who.device)? {
            Ok(v) => Json(json!({ "version": v })).into_response(),
            Err(v) => conflict(v),
        })
    })
    .await
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use serde_json::{Value, json};
    use std::io::{Read, Write};

    /// One request with a raw body: status, head and body.
    pub(crate) fn raw(addr: &str, method: &str, path: &str, auth: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAuthorization: {auth}\r\nContent-Length: {}\r\n\r\n", body.len()).as_bytes()).unwrap();
        s.write_all(body).unwrap();
        let mut reply = Vec::new();
        s.read_to_end(&mut reply).unwrap();
        let at = reply.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&reply[..at]).to_string();
        (head[9..12].parse().unwrap(), head, reply[at + 4..].to_vec())
    }

    /// Follows the notes' event stream, from past its headers.
    fn follow(addr: &str, auth: &str) -> std::io::BufReader<std::net::TcpStream> {
        use std::io::BufRead;
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(20))).unwrap();
        write!(s, "GET /api/v1/notes/events HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {auth}\r\n\r\n").unwrap();
        let mut r = std::io::BufReader::new(s);
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.starts_with("HTTP/1.1 200"), "{line}");
        while line != "\r\n" {
            line.clear();
            r.read_line(&mut line).unwrap();
        }
        r
    }

    /// The stream's next event.
    fn told(r: &mut std::io::BufReader<std::net::TcpStream>) -> Value {
        use std::io::BufRead;
        loop {
            let mut line = String::new();
            assert!(r.read_line(&mut line).unwrap() > 0, "the stream ended");
            if let Some(data) = line.strip_prefix("data: ") {
                return serde_json::from_str(data.trim()).unwrap();
            }
        }
    }

    #[test]
    fn a_change_in_a_vault_is_told_to_those_who_can_see_it_and_nobody_else() {
        let (addr, code, _) = start_in("notes-events");
        let auth = owner(&addr, &code);
        for vault in ["Work", "Private"] {
            call(&addr, "POST", "/api/v1/notes", &[("Authorization", &auth)], Some(json!({ "name": vault })));
        }
        // Sam is a guest, with Work shared to read.
        let (s, _, inv) = call(&addr, "POST", "/api/v1/shares", &[("Authorization", &auth)], Some(json!({ "kind": "vault", "thing": "Work", "access": "read", "name": "Sam" })));
        assert_eq!(s, 201, "{inv}");
        let (_, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Phone" })));
        let sam = bearer(&joined["token"]);
        let share = call(&addr, "GET", "/api/v1/shares", &[("Authorization", &sam)], None).2["with_me"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(raw(&addr, "GET", "/api/v1/notes/events", "Bearer nobody", b"").0, 401);

        let (mut mine, mut sams) = (follow(&addr, &auth), follow(&addr, &sam));
        assert_eq!(raw(&addr, "PUT", &file("Plan.md", 0), &auth, b"# Plan\n").0, 200);
        assert_eq!(told(&mut mine), json!({ "type": "notes", "vault": "Work", "version": 1 }));
        assert_eq!(told(&mut sams), json!({ "type": "notes", "vault": format!("/{share}"), "version": 1 }), "a share is known by its id, as the web app knows it");

        // A vault that isn't shared is told to its owner only, and a delete is told like a change.
        assert_eq!(raw(&addr, "PUT", "/api/v1/notes/Private/file?path=Diary.md&base=0", &auth, b"Dear diary\n").0, 200);
        assert_eq!(raw(&addr, "DELETE", &file("Plan.md", 1), &auth, b"").0, 200);
        assert_eq!(told(&mut mine), json!({ "type": "notes", "vault": "Private", "version": 1 }));
        assert_eq!(told(&mut mine), json!({ "type": "notes", "vault": "Work", "version": 2 }));
        assert_eq!(told(&mut sams), json!({ "type": "notes", "vault": format!("/{share}"), "version": 2 }), "nothing of Private reached Sam");

        // Hearing about changes doesn't let a share to read make them.
        assert_eq!(raw(&addr, "PUT", &format!("/api/v1/shared-notes/{share}/file?path=Plan.md&base=2"), &sam, b"# Mine\n").0, 403);
    }

    fn json_of(b: &[u8]) -> Value {
        serde_json::from_slice(b).unwrap_or(Value::Null)
    }

    fn owner(addr: &str, code: &str) -> String {
        let (_, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        bearer(&owner["token"])
    }

    fn file(path: &str, base: i64) -> String {
        format!("/api/v1/notes/Work/file?path={}&base={base}", path.replace(' ', "%20").replace('/', "%2F"))
    }

    #[test]
    fn a_file_changed_elsewhere_is_refused_and_a_delete_goes_to_the_trash() {
        let (addr, code, data) = start_in("notes-sync");
        let auth = owner(&addr, &code);
        assert_eq!(call(&addr, "POST", "/api/v1/notes", &[("Authorization", &auth)], Some(json!({ "name": "Work" }))).0, 201);
        assert_eq!(call(&addr, "POST", "/api/v1/notes", &[("Authorization", &auth)], Some(json!({ "name": "Work" }))).0, 200, "again is fine");

        let (s, _, b) = raw(&addr, "PUT", &file("Plans/Q1 goals.md", 0), &auth, b"# Q1\n- [ ] Ship\n");
        assert_eq!((s, json_of(&b)["version"].as_i64()), (200, Some(1)));
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::read_to_string(home.join("notes/Work/Plans/Q1 goals.md")).unwrap(), "# Q1\n- [ ] Ship\n", "a plain file");

        // Another device that hadn't seen it makes its own: refused, with the server's version.
        let (s, _, b) = raw(&addr, "PUT", &file("Plans/Q1 goals.md", 0), &auth, b"# Q1\nmine\n");
        assert_eq!((s, json_of(&b)["version"].as_i64()), (409, Some(1)));
        // The same bytes are no change at all.
        assert_eq!(json_of(&raw(&addr, "PUT", &file("Plans/Q1 goals.md", 0), &auth, b"# Q1\n- [ ] Ship\n").2)["version"].as_i64(), Some(1));
        assert_eq!(json_of(&raw(&addr, "PUT", &file("Plans/Q1 goals.md", 1), &auth, b"# Q1\n- [x] Ship\n").2)["version"].as_i64(), Some(2));

        let (s, head, b) = raw(&addr, "GET", "/api/v1/notes/Work/file?path=Plans%2FQ1%20goals.md", &auth, b"");
        assert_eq!((s, b.as_slice()), (200, b"# Q1\n- [x] Ship\n".as_slice()));
        let head = head.to_ascii_lowercase();
        assert!(head.contains("content-type: text/plain") && head.contains("x-rivet-version: 2") && head.contains("content-security-policy: sandbox"), "{head}");
        raw(&addr, "PUT", &file("Attachments/page.html", 0), &auth, b"<script>alert(1)</script>");
        let (_, head, _) = raw(&addr, "GET", "/api/v1/notes/Work/file?path=Attachments%2Fpage.html", &auth, b"");
        assert!(head.to_ascii_lowercase().contains("content-disposition: attachment") && head.contains("application/octet-stream"), "a file in a vault never runs as a page: {head}");

        // A delete made on an old version loses to the edit; on the latest, it goes to the trash.
        assert_eq!(raw(&addr, "DELETE", &file("Plans/Q1 goals.md", 1), &auth, b"").0, 409);
        assert_eq!(json_of(&raw(&addr, "DELETE", &file("Plans/Q1 goals.md", 2), &auth, b"").2)["version"].as_i64(), Some(4));
        assert!(!home.join("notes/Work/Plans/Q1 goals.md").exists());
        let kept = std::fs::read_dir(data.join("trash")).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::read_to_string(kept.join("Work/Plans/Q1 goals.md")).unwrap(), "# Q1\n- [x] Ship\n");

        let (_, _, ch) = call(&addr, "GET", "/api/v1/notes/Work/changes?since=2", &[("Authorization", &auth)], None);
        assert_eq!(ch["version"], 4);
        assert_eq!(ch["files"].as_array().unwrap().iter().map(|f| (f["path"].as_str().unwrap(), f["deleted"].as_bool().unwrap())).collect::<Vec<_>>(), vec![("Attachments/page.html", false), ("Plans/Q1 goals.md", true)]);
        let (_, _, fresh) = call(&addr, "GET", "/api/v1/notes/Work/changes?since=0", &[("Authorization", &auth)], None);
        assert_eq!(fresh["files"].as_array().unwrap().len(), 1, "a new device isn't told about deletes");
        // An edit on a device that hadn't seen the delete brings the note back.
        assert_eq!(raw(&addr, "PUT", &file("Plans/Q1 goals.md", 2), &auth, b"# Q1\nstill here\n").0, 200);

        // A picture pasted into a note comes back as a picture, so the note can show it.
        assert_eq!(raw(&addr, "PUT", &file("Attachments/Pasted 2026-12-02 10.00.00.png", 0), &auth, b"\x89PNG\r\n").0, 200);
        let (s, head, b) = raw(&addr, "GET", "/api/v1/notes/Work/file?path=Attachments%2FPasted%202026-12-02%2010.00.00.png", &auth, b"");
        let head = head.to_ascii_lowercase();
        assert!(s == 200 && b == b"\x89PNG\r\n" && head.contains("content-type: image/png") && head.contains("content-security-policy: sandbox"), "{head}");

        // Places a vault doesn't keep, and vaults that aren't there.
        for bad in ["..%2Fsecret.md", ".rivet%2Fsync", "a%2F.hidden.md", "", "a%2F%2Fb.md", "note.md.rivet-tmp"] {
            assert_eq!(raw(&addr, "PUT", &format!("/api/v1/notes/Work/file?path={bad}&base=0"), &auth, b"x").0, 400, "{bad}");
        }
        assert_eq!(raw(&addr, "PUT", "/api/v1/notes/Home/file?path=a.md&base=0", &auth, b"x").0, 404);
        assert_eq!(raw(&addr, "PUT", "/api/v1/notes/Work/file?path=a.md", &auth, b"x").0, 400, "no base");
        assert_eq!(raw(&addr, "PUT", "/api/v1/notes/Work/file?path=a.md&base=0", "Bearer nope", b"x").0, 401);
    }

    #[test]
    fn a_note_changed_on_two_devices_is_merged_unless_the_same_lines_changed() {
        let (addr, code, _) = start_in("notes-merge");
        let auth = owner(&addr, &code);
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &auth)], Some(json!({ "name": "Work" })));
        let put = |path: &str, base: i64, body: &str| {
            let (s, _, b) = raw(&addr, "PUT", &file(path, base), &auth, body.as_bytes());
            (s, json_of(&b))
        };
        let get = |path: &str| String::from_utf8(raw(&addr, "GET", &format!("/api/v1/notes/Work/file?path={}", path.replace(' ', "%20")), &auth, b"").2).unwrap();
        let start = "# Trip\n\n- Book seats\n\n- Pack a charger\n";
        assert_eq!(put("Trip.md", 0, start).1["version"], 1);
        assert_eq!(put("Trip.md", 1, "# Trip\n\n- Book seats by the window\n\n- Pack a charger\n").1["merged"], false);

        // Made on version 1 too, changing another line: both changes are kept.
        let (s, m) = put("Trip.md", 1, "# Trip\n\n- Book seats\n\n- Pack a charger\n- Pack a passport\n");
        assert_eq!((s, m["version"].as_i64(), m["merged"].as_bool()), (200, Some(3), Some(true)));
        assert_eq!(get("Trip.md"), "# Trip\n\n- Book seats by the window\n\n- Pack a charger\n- Pack a passport\n");

        // The same line changed two ways: refused, and the note stays as it was.
        let (s, m) = put("Trip.md", 1, "# Trip\n\n- Book an aisle seat\n\n- Pack a charger\n");
        assert_eq!((s, m["version"].as_i64()), (409, Some(3)));
        assert_eq!(get("Trip.md"), "# Trip\n\n- Book seats by the window\n\n- Pack a charger\n- Pack a passport\n");
        // A change that's already in the note merges to no change.
        assert_eq!(put("Trip.md", 2, "# Trip\n\n- Book seats by the window\n\n- Pack a charger\n- Pack a passport\n").1["version"], 3);
        let (_, m) = put("Trip.md", 1, "# Trip\n\n- Book seats by the window\n\n- Pack a charger\n");
        assert_eq!((m["version"].as_i64(), m["merged"].as_bool()), (Some(3), Some(true)));

        // Only notes merge; another file changed on two devices is refused as before.
        assert_eq!(put("todo.txt", 0, "a\nb\nc\n").1["version"], 4);
        assert_eq!(put("todo.txt", 4, "A\nb\nc\n").0, 200);
        assert_eq!(put("todo.txt", 4, "a\nb\nC\n").0, 409);
    }

    /// Two devices that were apart and come back: what each sends is merged whenever nothing
    /// would be lost, and refused (for a conflict copy) only when the same lines changed.
    #[test]
    fn devices_that_were_apart_merge_when_nothing_would_be_lost() {
        let (addr, code, _) = start_in("notes-apart");
        let auth = owner(&addr, &code);
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &auth)], Some(json!({ "name": "Work" })));
        let put = |path: &str, base: i64, body: &str| {
            let (s, _, b) = raw(&addr, "PUT", &file(path, base), &auth, body.as_bytes());
            let m = json_of(&b);
            (s, m["version"].as_i64().unwrap_or(0), m["merged"].as_bool().unwrap_or(false))
        };
        let get = |path: &str| String::from_utf8(raw(&addr, "GET", &format!("/api/v1/notes/Work/file?path={}", path.replace(' ', "%20")), &auth, b"").2).unwrap();

        // Both add to the end of a daily note while apart: both lines stay, the first to sync first.
        let day = "2026-08-17.md";
        let v = put(day, 0, "# Monday\n- [ ] Call the bank\n").1;
        let laptop = put(day, v, "# Monday\n- [ ] Call the bank\n- [ ] Buy stamps\n").1;
        assert_eq!(put(day, v, "# Monday\n- [ ] Call the bank\n- [ ] Water the plants\n"), (200, laptop + 1, true));
        assert_eq!(get(day), "# Monday\n- [ ] Call the bank\n- [ ] Buy stamps\n- [ ] Water the plants\n");
        // Each changes a line next to the other's.
        let v = laptop + 1;
        let laptop = put(day, v, "# Monday\n- [x] Call the bank\n- [ ] Buy stamps\n- [ ] Water the plants\n").1;
        assert_eq!(put(day, v, "# Monday\n- [ ] Call the bank\n- [x] Buy stamps\n- [ ] Water the plants\n"), (200, laptop + 1, true));
        assert_eq!(get(day), "# Monday\n- [x] Call the bank\n- [x] Buy stamps\n- [ ] Water the plants\n");
        // The same line changed two ways is still refused, and the note stays.
        assert_eq!(put(day, v, "# Monday\n- [ ] Call the bank tomorrow\n- [ ] Buy stamps\n- [ ] Water the plants\n").0, 409);
        assert_eq!(get(day), "# Monday\n- [x] Call the bank\n- [x] Buy stamps\n- [ ] Water the plants\n");

        // A device that joins the vault again has no version to say its text was made on (base 0).
        let now = laptop + 1;
        // The same text but for line endings, trailing spaces and blank lines at the end: no change.
        assert_eq!(put(day, 0, "# Monday\r\n- [x] Call the bank \r\n- [x] Buy stamps\r\n- [ ] Water the plants\r\n\r\n"), (200, now, true));
        // An earlier version of the note: the device is behind, and the note stands.
        assert_eq!(put(day, 0, "# Monday\n- [ ] Call the bank\n- [ ] Buy stamps\n"), (200, now, true));
        assert_eq!(get(day), "# Monday\n- [x] Call the bank\n- [x] Buy stamps\n- [ ] Water the plants\n");
        // A text with every line of the note and more is kept, and one with fewer changes nothing.
        let more = "# Monday\n- [x] Call the bank\n- [x] Buy stamps\nRain all day\n- [ ] Water the plants\n";
        assert_eq!(put(day, 0, more), (200, now + 1, true));
        assert_eq!(get(day), more);
        assert_eq!(put(day, 0, "# Monday\n- [x] Buy stamps\nRain all day\n"), (200, now + 1, true));
        assert_eq!(get(day), more);
        // Each has a line the other doesn't, and nothing says which came first: refused.
        assert_eq!(put(day, 0, "# Monday\n- [x] Call the bank\nSunny\n").0, 409);
        assert_eq!(get(day), more);

        // A version too old to be kept is handled the same way as none.
        let mut v = put("test.md", 0, "one\n").1;
        let first = v;
        for n in 0..25 {
            v = put("test.md", v, &format!("one\nedit {n}\n")).1;
        }
        assert_eq!(put("test.md", first, "one\nedit 24\nand more\n"), (200, v + 1, true));
        assert_eq!(put("test.md", first, "one\nsomething else\n").0, 409);
    }

    /// Reading or writing a vault's files holds nobody else up. The note here is a pipe nothing has
    /// written to yet, so each request that reads it waits for as long as the test likes; while it
    /// waits, the server answers who's asking, lists the vaults, and saves a note in another vault.
    #[test]
    fn a_request_waiting_on_a_vaults_files_holds_up_no_other_request() {
        let (addr, code, data) = start_in("notes-lock");
        let auth = owner(&addr, &code);
        for vault in ["Work", "Other"] {
            call(&addr, "POST", "/api/v1/notes", &[("Authorization", &auth)], Some(json!({ "name": vault })));
        }
        let copy = "Slow (conflict, Pixel, 2026-12-01).md";
        assert_eq!(raw(&addr, "PUT", &file("Slow.md", 0), &auth, b"- [ ] Ship #task\n").0, 200);
        assert_eq!(raw(&addr, "PUT", &file(copy, 0), &auth, b"- [ ] Ship it #task\n").0, 200);
        let (_, _, link) = call(&addr, "POST", "/api/v1/note-links", &[("Authorization", &auth)], Some(json!({ "vault": "Work", "path": "Slow.md" })));
        let shared = format!("/s/{}", link["token"].as_str().unwrap());
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        let note = home.join("notes/Work/Slow.md");

        let todo = json!({ "path": "Slow.md", "line": 0, "raw": "- [ ] Ship #task", "done": true }).to_string();
        let resolve = json!({ "copy": copy, "keep": "note", "copy_version": "COPY", "note_version": "NOTE" }).to_string();
        let moved = json!({ "from": "Slow.md", "to": "Fast.md" }).to_string();
        let waits: Vec<(&str, &str, String, String)> = vec![
            ("reading a note", "GET", "/api/v1/notes/Work/file?path=Slow.md".into(), String::new()),
            ("merging a note", "PUT", file("Slow.md", 0), "- [ ] Ship #task\n- [ ] Rest #task\n".into()),
            ("listing notes", "GET", "/api/v1/notes/Work/notes?q=ship".into(), String::new()),
            ("listing todos", "GET", "/api/v1/notes/Work/todos".into(), String::new()),
            ("ticking a todo", "PUT", "/api/v1/notes/Work/todos".into(), todo),
            ("Home", "GET", "/api/v1/home".into(), String::new()),
            ("listing conflict copies", "GET", "/api/v1/notes/Work/conflicts".into(), String::new()),
            ("resolving a conflict copy", "POST", "/api/v1/notes/Work/resolve".into(), resolve),
            ("listing shared links", "GET", "/api/v1/note-links".into(), String::new()),
            ("a shared note's page", "GET", shared, String::new()),
            ("moving a note", "POST", "/api/v1/notes/Work/move".into(), moved),
        ];
        for (n, (what, method, path, body)) in waits.into_iter().enumerate() {
            let _ = std::fs::remove_file(&note);
            assert!(std::process::Command::new("mkfifo").arg(&note).status().unwrap().success());
            // The versions the page would have read, for the one that sends them.
            let (_, _, ch) = call(&addr, "GET", "/api/v1/notes/Work/changes?since=0", &[("Authorization", &auth)], None);
            let version = |path: &str| ch["files"].as_array().unwrap().iter().find(|f| f["path"] == path).map_or(0, |f| f["version"].as_i64().unwrap()).to_string();
            let body = body.replace("\"COPY\"", &version(copy)).replace("\"NOTE\"", &version("Slow.md"));
            let (a, m, json) = (addr.clone(), auth.clone(), body.starts_with('{'));
            let (tx, waiting) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let auth = if json { format!("{m}\r\nContent-Type: application/json") } else { m };
                tx.send(raw(&a, method, &path, &auth, body.as_bytes()).0)
            });
            std::thread::sleep(std::time::Duration::from_millis(300));
            let (tx, others) = std::sync::mpsc::channel();
            let (a, m) = (addr.clone(), auth.clone());
            std::thread::spawn(move || {
                let me = call(&a, "GET", "/api/v1/me", &[("Authorization", &m)], None).0;
                let vaults = call(&a, "GET", "/api/v1/notes", &[("Authorization", &m)], None).0;
                let saved = raw(&a, "PUT", &format!("/api/v1/notes/Other/file?path=n{n}.md&base=0"), &m, b"x\n").0;
                tx.send((me, vaults, saved))
            });
            let answered = others.recv_timeout(std::time::Duration::from_secs(5));
            // Lets the request finish, whatever happened: the pipe is fed for as long as something
            // reads it (Home reads a note twice), and never waits where nothing does.
            let (pipe, done) = (note.clone(), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
            let fed = done.clone();
            std::thread::spawn(move || {
                use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};
                // Linux's, where the server and its checks run: opening fails at once with no reader.
                const O_NONBLOCK: i32 = 0o4000;
                while !fed.load(std::sync::atomic::Ordering::Relaxed) {
                    if std::fs::symlink_metadata(&pipe).is_ok_and(|m| m.file_type().is_fifo())
                        && let Ok(mut f) = std::fs::OpenOptions::new().write(true).custom_flags(O_NONBLOCK).open(&pipe)
                    {
                        let _ = f.write_all(b"- [ ] Ship #task\n");
                    }
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            });
            assert_eq!(answered, Ok((200, 200, 200)), "other requests waited for {what}");
            let status = waiting.recv_timeout(std::time::Duration::from_secs(10));
            done.store(true, std::sync::atomic::Ordering::Relaxed);
            assert!(matches!(status, Ok(200)), "{what} read the note: {status:?}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Devices writing to one vault at the same moment: every change gets a version of its own,
    /// in order with no gaps, each file on disk is the text its record has, and no line is lost
    /// from a note they all add to.
    #[test]
    fn writes_at_the_same_moment_keep_versions_in_order_and_lose_nothing() {
        use ring::digest::{SHA256, digest};
        let (addr, code, data) = start_in("notes-together");
        let auth = owner(&addr, &code);
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &auth)], Some(json!({ "name": "Work" })));
        assert_eq!(raw(&addr, "PUT", &file("Shared.md", 0), &auth, b"# Shared\n").0, 200);
        let devices: Vec<_> = (0..6)
            .map(|d| {
                let (addr, auth) = (addr.clone(), auth.clone());
                std::thread::spawn(move || {
                    let mut versions = Vec::new();
                    let (mut own, mut text) = (0, String::new());
                    for i in 0..8 {
                        // A note of its own, each change made on the last.
                        text.push_str(&format!("line {i}\n"));
                        let (s, _, b) = raw(&addr, "PUT", &file(&format!("Device {d}.md"), own), &auth, text.as_bytes());
                        assert_eq!(s, 200);
                        own = json_of(&b)["version"].as_i64().unwrap();
                        versions.push(own);
                        // A line of its own in the note they share: read, add, send, and again
                        // when another device got there first on the same lines.
                        loop {
                            let (_, head, now) = raw(&addr, "GET", "/api/v1/notes/Work/file?path=Shared.md", &auth, b"");
                            let base: i64 = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("x-rivet-version: ").map(|v| v.trim().parse().unwrap())).unwrap();
                            let mine = format!("{}device {d} line {i}\n", String::from_utf8(now).unwrap());
                            let (s, _, b) = raw(&addr, "PUT", &file("Shared.md", base), &auth, mine.as_bytes());
                            if s == 200 {
                                versions.push(json_of(&b)["version"].as_i64().unwrap());
                                break;
                            }
                            assert_eq!(s, 409);
                        }
                    }
                    versions
                })
            })
            .collect();
        let mut versions: Vec<i64> = devices.into_iter().flat_map(|d| d.join().unwrap()).collect();
        versions.sort();
        assert_eq!(versions, (2..=97).collect::<Vec<i64>>(), "a version for each change, none twice and none missing");

        let (_, _, ch) = call(&addr, "GET", "/api/v1/notes/Work/changes?since=0", &[("Authorization", &auth)], None);
        assert_eq!(ch["version"], 97);
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path().join("notes/Work");
        for f in ch["files"].as_array().unwrap() {
            let bytes = std::fs::read(home.join(f["path"].as_str().unwrap())).unwrap();
            assert_eq!(super::hex(digest(&SHA256, &bytes).as_ref()), f["hash"].as_str().unwrap(), "{} on disk is what its record says", f["path"]);
        }
        let shared = std::fs::read_to_string(home.join("Shared.md")).unwrap();
        for d in 0..6 {
            for i in 0..8 {
                assert_eq!(shared.matches(&format!("device {d} line {i}\n")).count(), 1, "{shared}");
            }
        }
        assert_eq!(std::fs::read_dir(&home).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".rivet-upload")).count(), 0);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_phone_lists_searches_and_edits_and_each_persons_vaults_are_their_own() {
        let (addr, code, data) = start_in("notes-phone");
        let auth = owner(&addr, &code);
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &auth)], Some(json!({ "name": "Work" })));
        raw(&addr, "PUT", &file("Standup.md", 0), &auth, b"---\ntitle: Daily standup\ntags: [team, \"#meetings\"]\n---\n# Notes\nTalked about the release.\n- [ ] Write the notes\n- [x] Book a room\n");
        raw(&addr, "PUT", &file("Ideas.md", 0), &auth, b"---\ntags:\n  - garden\n---\nPlant tomatoes in April.\n");

        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &auth)], Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        let phone = bearer(&phone["token"]);
        assert_eq!(call(&addr, "POST", "/api/v1/notes", &[("Authorization", &phone)], Some(json!({ "name": "Phone" }))).0, 403, "a phone doesn't add vaults");
        let (_, _, v) = call(&addr, "GET", "/api/v1/notes", &[("Authorization", &phone)], None);
        assert_eq!((v["vaults"][0]["name"].as_str(), v["vaults"][0]["notes"].as_i64()), (Some("Work"), Some(2)));

        let (_, _, list) = call(&addr, "GET", "/api/v1/notes/Work/notes", &[("Authorization", &phone)], None);
        let standup = list["notes"].as_array().unwrap().iter().find(|n| n["path"] == "Standup.md").unwrap().clone();
        assert_eq!(standup["title"], "Daily standup");
        assert_eq!(standup["tags"], json!(["team", "meetings"]));
        assert_eq!(standup["snippet"], "Talked about the release. Write the notes Book a room");
        assert_eq!(standup["open_tasks"], 1);
        assert_eq!(crate::notes::summary("Shop.md", "- [ ] Coffee **beans** #task #shopping due:2026-12-01 priority:high\nA #tag in a sentence stays.\n").1, "Coffee beans A #tag in a sentence stays.", "a todo's line is its title, not its tags and dates");
        let ideas = list["notes"].as_array().unwrap().iter().find(|n| n["path"] == "Ideas.md").unwrap().clone();
        assert_eq!((ideas["title"].as_str(), ideas["tags"].clone()), (Some("Ideas"), json!(["garden"])));
        let (_, _, found) = call(&addr, "GET", "/api/v1/notes/Work/notes?q=TOMATOES%20april", &[("Authorization", &phone)], None);
        assert_eq!(found["notes"].as_array().unwrap().iter().map(|n| n["path"].as_str().unwrap()).collect::<Vec<_>>(), vec!["Ideas.md"]);

        // The phone ticks a task: a change like a computer's.
        let base = standup["version"].as_i64().unwrap();
        assert_eq!(raw(&addr, "PUT", &file("Standup.md", base), &phone, b"ticked").0, 200);

        // The web app's Todos: each note's task lines (outside code), at their line in the file, and
        // the todo tags Rivet Notes syncs, else its own default.
        raw(&addr, "PUT", &file("Plans.md", 0), &auth, b"---\ntitle: Plans\n---\n- [ ] Send the invoice #task due:2026-12-01 priority:high\n\x60\x60\x60\n- [ ] not a task #task\n\x60\x60\x60\n  - [/] Draft the post #todo\r\n- [x] Book a room\n- not a task\n");
        let (_, _, list) = call(&addr, "GET", "/api/v1/notes/Work/notes?tasks=1", &[("Authorization", &phone)], None);
        let plans = list["notes"].as_array().unwrap().iter().find(|n| n["path"] == "Plans.md").unwrap().clone();
        assert_eq!(plans["tasks"], json!([{ "line": 3, "text": "- [ ] Send the invoice #task due:2026-12-01 priority:high" }, { "line": 7, "text": "  - [/] Draft the post #todo" }, { "line": 8, "text": "- [x] Book a room" }]));
        assert_eq!(list["todo_tags"], json!(["task"]));
        let (_, _, plain) = call(&addr, "GET", "/api/v1/notes/Work/notes", &[("Authorization", &phone)], None);
        assert!(plain["notes"][0].get("tasks").is_none() && plain.get("todo_tags").is_none(), "only when asked");
        assert_eq!(plain["attachments"], "Attachments", "Rivet Notes' own folder for pictures");
        let clock = format!("{:013}.0000.pc", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis());
        assert_eq!(call(&addr, "POST", "/api/v1/settings/rivet-notes/changes", &[("Authorization", &auth)], Some(json!({ "since": 0, "changes": [{ "key": "todo_tags", "value": "#Todo, task", "clock": clock }] }))).0, 200);
        assert_eq!(call(&addr, "GET", "/api/v1/notes/Work/notes?tasks=1", &[("Authorization", &phone)], None).2["todo_tags"], json!(["todo", "task"]));
        for (folder, kept) in [("Media/Pictures/", "Media/Pictures"), ("", ""), ("../out", "Attachments")] {
            let clock = format!("{:013}.0001.pc", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis());
            call(&addr, "POST", "/api/v1/settings/rivet-notes/changes", &[("Authorization", &auth)], Some(json!({ "since": 0, "changes": [{ "key": "attachments_folder", "value": folder, "clock": clock }] })));
            assert_eq!(call(&addr, "GET", "/api/v1/notes/Work/notes", &[("Authorization", &phone)], None).2["attachments"], kept, "{folder}");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }

        // Another person on the server sees none of it.
        let db = rusqlite::Connection::open(crate::store::db_path(&data)).unwrap();
        db.execute("INSERT INTO people (id, name, role, instance, created) VALUES ('sam', 'Sam', 'teammate', 'sam-instance', 0)", []).unwrap();
        db.execute("INSERT INTO devices (id, person, name, kind, scope, token, created, last_seen) VALUES ('sam-pc', 'sam', 'PC', 'computer', 'full', ?1, 0, 0)", [crate::auth::hash("sam-token")]).unwrap();
        assert_eq!(call(&addr, "GET", "/api/v1/notes", &[("Authorization", "Bearer sam-token")], None).2["vaults"], json!([]));
        assert_eq!(raw(&addr, "GET", "/api/v1/notes/Work/file?path=Standup.md", "Bearer sam-token", b"").0, 404);
        assert_eq!(call(&addr, "GET", "/api/v1/notes/Work/changes", &[("Authorization", "Bearer sam-token")], None).0, 404);
    }
}
