//! Integrations on Rivet Cloud: what a person's Rivets reach outside the server, as on the
//! desktop, from the same catalog and the same tool server (`rivet-integrations`).
//!
//! - The records are the desktop's file, in the instance's Riveting folder
//!   (`instances/<id>/riveting/integrations`). No key is ever in it.
//! - Each key is sealed with AES-256-GCM under a key made from `RIVET_CLOUD_SECRET_KEY`, which is
//!   in the server's environment and never on the volume, and kept in
//!   `instances/<id>/integration-keys`, beside Riveting's folder rather than in it, so Bring Them
//!   Back never carries it. Without that variable the server keeps no keys, and says so.
//! - A Rivet's provider starts `rivet-cloud integration-mcp`, which runs with no environment and
//!   asks the instance over its socket (`instances/<id>/asks.sock`) for a key when a call needs
//!   one, and before a change. The ask becomes an `integration_ask` event every device hears until
//!   it's answered at `/api/v1/integrations/asks/{id}`.
//! - Activepieces, when the server's compose file runs it beside the server
//!   (`RIVET_CLOUD_ACTIVEPIECES_URL`), is signed in to from the web app: the server registers
//!   itself with Activepieces' sign-in, the browser comes back to `/api/v1/integrations/signed-in`,
//!   and the sign-in is sealed like a key. The server renews it when a tool server asks for it,
//!   so the refresh token never leaves the server's own process.

use crate::auth::Error;
use crate::http::App;
use axum::Router;
use axum::extract::{Json, Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, patch, post, put};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use rivet_integrations::ask::{Answer, Listener, Pending};
use rivet_integrations::catalog::{self, Auth, Entry};
use rivet_integrations::signin::{self, Grant};
use rivet_integrations::{Changes, Integration, Who, activepieces, composio, onepassword, record};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

/// Where the server's sealing key comes from.
pub const KEY_ENV: &str = "RIVET_CLOUD_SECRET_KEY";
/// What's said when it isn't set.
const NO_KEY: &str = "This server has no RIVET_CLOUD_SECRET_KEY of 16 characters or more, so it can't keep keys. Its owner can set one, then add the key again.";
/// The line in the keys file that says which sealing key they were saved with: a known value
/// sealed under it. Not a safe id, so no integration can have it.
const CHECK: &str = "-check";
/// Keys are kept, and the server has no sealing key to open them.
const KEYS_LOCKED: &str = "Integration keys are saved on this server, but RIVET_CLOUD_SECRET_KEY isn't set, so they can't be opened. Set it to the key they were saved with.";
/// Keys are kept under a sealing key that isn't the server's now.
const KEY_CHANGED: &str = "This server's RIVET_CLOUD_SECRET_KEY has changed since its integration keys were saved, so they can't be opened. Set it back to the key they were saved with, or forget them and add each key again.";

/// Where Activepieces is, when the compose file runs it beside the server.
pub const ACTIVEPIECES_ENV: &str = "RIVET_CLOUD_ACTIVEPIECES_URL";

/// Activepieces' address, when this server has one.
pub fn activepieces_url() -> Option<String> {
    activepieces::address(&std::env::var(ACTIVEPIECES_ENV).unwrap_or_default())
}

/// Activepieces' address and whether it answers, for the Integrations page; null without one.
/// Asked at most every 30 seconds.
fn activepieces_state() -> Value {
    static SEEN: Mutex<Option<(i64, Value)>> = Mutex::new(None);
    let Some(url) = activepieces_url() else { return Value::Null };
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = seen.as_ref()
        && crate::http::now() - at < 30
    {
        return v.clone();
    }
    let up = signin::web("GET", &format!("{url}/api/v1/health"), &[("Accept", "application/json")], None).is_ok_and(|r| r.ok());
    let v = json!({ "url": url, "up": up });
    *seen = Some((crate::http::now(), v.clone()));
    v
}

/// Seals and opens integration keys with the server's key.
#[derive(Clone)]
pub struct Sealer([u8; 32]);

impl Sealer {
    /// From `RIVET_CLOUD_SECRET_KEY`, when it's set to something long enough to be a secret.
    pub fn from_env() -> Option<Sealer> {
        std::env::var(KEY_ENV).ok().map(|k| k.trim().to_string()).filter(|k| k.len() >= 16).map(|k| Sealer::new(&k))
    }

    /// Why integration keys are off, for the log at start; None when they're on. The server
    /// never makes a key of its own, which would change from one start to the next.
    pub fn off_reason() -> Option<&'static str> {
        match std::env::var(KEY_ENV).map(|k| k.trim().len()) {
            Ok(n) if n >= 16 => None,
            Ok(0) | Err(_) => Some("RIVET_CLOUD_SECRET_KEY isn't set, so integration keys are off: integrations that need a key can't be added until it is. Set it to a long random string, and keep it the same."),
            Ok(_) => Some("RIVET_CLOUD_SECRET_KEY is shorter than 16 characters, so integration keys are off until it's longer."),
        }
    }

    pub fn new(secret: &str) -> Sealer {
        let d = ring::digest::digest(&ring::digest::SHA256, format!("rivet-cloud integration keys\0{secret}").as_bytes());
        let mut k = [0u8; 32];
        k.copy_from_slice(d.as_ref());
        Sealer(k)
    }

    fn key(&self) -> LessSafeKey {
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &self.0).expect("a 32-byte key"))
    }

    /// The key for integration `id`, sealed: base64 of the nonce and what was sealed. The id is
    /// sealed in too, so a sealed key can't be moved to another integration.
    pub fn seal(&self, id: &str, value: &str) -> Result<String, String> {
        let mut nonce = [0u8; NONCE_LEN];
        SystemRandom::new().fill(&mut nonce).map_err(|_| "No random numbers to seal the key with.".to_string())?;
        let mut buf = value.as_bytes().to_vec();
        self.key().seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(id.as_bytes()), &mut buf).map_err(|_| "The key couldn't be sealed.".to_string())?;
        let mut out = nonce.to_vec();
        out.extend(buf);
        Ok(crate::engines::base64(&out))
    }

    pub fn open(&self, id: &str, sealed: &str) -> Option<String> {
        let bytes = crate::engines::unbase64(sealed)?;
        if bytes.len() < NONCE_LEN {
            return None;
        }
        let (nonce, rest) = bytes.split_at(NONCE_LEN);
        let mut buf = rest.to_vec();
        let plain = self.key().open_in_place(Nonce::try_assume_unique_for_key(nonce).ok()?, Aad::from(id.as_bytes()), &mut buf).ok()?;
        String::from_utf8(plain.to_vec()).ok()
    }
}

/// The sealed keys file: `id sealed` lines.
fn read_sealed(path: &Path) -> BTreeMap<String, String> {
    std::fs::read_to_string(path).unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).map(|(a, b)| (a.to_string(), b.to_string())).collect()
}

fn write_sealed(path: &Path, all: &BTreeMap<String, String>) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
    let text: String = all.iter().map(|(id, s)| format!("{id} {s}\n")).collect();
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Keeps the sealed keys file to one writer at a time: a key saved from the page, and a sign-in
/// renewed for a Rivet's tool server.
static KEYS_FILE: Mutex<()> = Mutex::new(());

/// The key a tool server asks for: a key as it was saved, or a sign-in's access token, renewed
/// first when it runs out within a minute and sealed again. The rest of the sign-in stays here.
fn fresh_key(keys: &Path, sealer: &Sealer, id: &str, fetch: &signin::Fetch<'_>) -> Option<String> {
    let _one = KEYS_FILE.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = read_sealed(keys);
    let saved = sealer.open(id, all.get(id)?)?;
    let Some(g) = Grant::read(&saved) else { return Some(saved) };
    if g.refresh.is_empty() || g.expires == 0 || g.expires as i64 > crate::http::now() + 60 {
        return Some(g.access);
    }
    match signin::refresh(id, &g, fetch) {
        Ok(n) => {
            match sealer.seal(id, &n.write()) {
                Ok(s) => {
                    all.insert(id.to_string(), s);
                    if let Err(e) = write_sealed(keys, &all) {
                        eprintln!("Rivet Cloud: keeping the renewed {id} sign-in: {e}");
                    }
                }
                Err(e) => eprintln!("Rivet Cloud: keeping the renewed {id} sign-in: {e}"),
            }
            Some(n.access)
        }
        Err(e) => {
            eprintln!("Rivet Cloud: renewing the {id} sign-in: {e}");
            Some(g.access)
        }
    }
}

/// Why the keys in `keys` can't be opened, if they can't.
fn key_problem(keys: &Path, sealer: Option<&Sealer>) -> Option<&'static str> {
    let all = read_sealed(keys);
    if !all.keys().any(|k| k != CHECK) {
        return None;
    }
    match (sealer, all.get(CHECK)) {
        (None, _) => Some(KEYS_LOCKED),
        (Some(s), Some(c)) if s.open(CHECK, c).is_none() => Some(KEY_CHANGED),
        _ => None,
    }
}

/// Where an instance's integrations are, for the jobs that start its Rivets' providers.
#[derive(Clone)]
pub struct Paths {
    records: PathBuf,
    socket: PathBuf,
    keys: PathBuf,
    sealer: Option<Sealer>,
}

/// The sources a Rivet on the server can use: an MCP server at an address, 1Password, Composio
/// (with a person's own key, or an app connected under the server's), and Activepieces. Signing
/// in to a vendor's server, or to Google, happens on a computer for now; Activepieces signs in
/// from the web app.
fn runs_here(i: &Integration) -> bool {
    let signs_in = catalog::get(&i.entry).is_some_and(|e| e.auth == Auth::McpOAuth);
    i.served()
        && match i.source.as_str() {
            "mcp" => !signs_in,
            s => [onepassword::SOURCE, composio::SOURCE, composio::APP_SOURCE, activepieces::SOURCE].contains(&s),
        }
}

/// Whether a library entry can be added on the server, given whether it runs Activepieces.
fn addable(e: &Entry, has_activepieces: bool) -> bool {
    match e.engine.as_str() {
        activepieces::SOURCE => has_activepieces,
        "mcp" => e.needs != "cloud" && matches!(e.auth, Auth::ApiKey | Auth::None),
        s => s == onepassword::SOURCE || s == composio::SOURCE,
    }
}

/// One person's integrations, held by their instance's thread.
pub struct Held {
    dir: PathBuf,
    records: PathBuf,
    keys: PathBuf,
    pub socket: PathBuf,
    sealer: Option<Sealer>,
    _listener: Option<Listener>,
    asks: Option<std::sync::mpsc::Receiver<Pending>>,
    /// Asks waiting for the person, by the id their event carries.
    pending: HashMap<String, Pending>,
}

impl Held {
    /// The integrations of the instance in `dir`, whose Riveting folder is `data`, on the server
    /// whose data folder is `root`. Asks arriving call `wake`. The server's Composio key is
    /// answered as [crate::composio::HUB], to a person who has a Composio user here.
    pub fn open(dir: &Path, data: &Path, root: &Path, sealer: Option<Sealer>, wake: impl Fn() + Send + Sync + 'static) -> Held {
        let (records, keys, socket) = (data.join("integrations"), dir.join("integration-keys"), dir.join("asks.sock"));
        let answers: rivet_integrations::ask::Keys = {
            let (keys, sealer, root, dir) = (keys.clone(), sealer.clone(), root.to_path_buf(), dir.to_path_buf());
            Arc::new(move |id: &str| {
                if id == crate::composio::HUB {
                    return crate::composio::user_of(&dir).and_then(|_| crate::composio::server_key(&root, sealer.as_ref()));
                }
                fresh_key(&keys, sealer.as_ref()?, id, &signin::web)
            })
        };
        if let Some(why) = key_problem(&keys, sealer.as_ref()) {
            eprintln!("Rivet Cloud: {}: {why}", dir.display());
        }
        let mut listener = Listener::bind_with(&socket, wake, Some(answers)).map_err(|e| eprintln!("Rivet Cloud: integrations can't ask before a change: {e}")).ok();
        let asks = listener.as_mut().map(|l| std::mem::replace(&mut l.asks, std::sync::mpsc::channel().1));
        Held { dir: dir.to_path_buf(), records, keys, socket, sealer, _listener: listener, asks, pending: HashMap::new() }
    }

    pub fn list(&self) -> Vec<Integration> {
        record::load(&self.records)
    }

    /// The instance's folder.
    pub(crate) fn dir(&self) -> &Path {
        &self.dir
    }

    pub(crate) fn save(&self, list: &[Integration]) -> Result<(), Error> {
        record::save(&self.records, list).map_err(|e| Error::Internal(format!("saving integrations: {e}")))
    }

    fn has_key(&self, id: &str) -> bool {
        read_sealed(&self.keys).contains_key(id)
    }

    /// Why the kept keys can't be opened, if they can't.
    pub fn problem(&self) -> Option<&'static str> {
        key_problem(&self.keys, self.sealer.as_ref())
    }

    fn set_key(&self, id: &str, value: &str) -> Result<(), Error> {
        let _one = KEYS_FILE.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = read_sealed(&self.keys);
        if value.trim().is_empty() {
            all.remove(id);
        } else {
            let sealer = self.sealer.as_ref().ok_or_else(|| Error::Conflict(NO_KEY.into()))?;
            if let Some(why) = self.problem() {
                return Err(Error::Conflict(why.into()));
            }
            all.insert(id.to_string(), sealer.seal(id, value.trim()).map_err(Error::Internal)?);
            if !all.contains_key(CHECK) {
                all.insert(CHECK.into(), sealer.seal(CHECK, "rivet-cloud").map_err(Error::Internal)?);
            }
        }
        if !all.keys().any(|k| k != CHECK) {
            all.clear();
        }
        write_sealed(&self.keys, &all).map_err(|e| Error::Internal(format!("saving a key: {e}")))
    }

    /// Forgets every kept key, for keys sealed under a key the server no longer has.
    fn forget_keys(&self) -> Result<(), Error> {
        let _one = KEYS_FILE.lock().unwrap_or_else(|e| e.into_inner());
        write_sealed(&self.keys, &BTreeMap::new()).map_err(|e| Error::Internal(format!("forgetting the keys: {e}")))
    }

    /// Where the records, the socket and the keys are, for the instance's jobs.
    pub fn paths(&self) -> Paths {
        Paths { records: self.records.clone(), socket: self.socket.clone(), keys: self.keys.clone(), sealer: self.sealer.clone() }
    }

    /// Asks that arrived since the last look, as events, each with an id to answer it by.
    pub fn take_asks(&mut self) -> Vec<Value> {
        let Some(rx) = &self.asks else { return Vec::new() };
        let new: Vec<Pending> = rx.try_iter().collect();
        new.into_iter()
            .map(|p| {
                let mut bytes = [0u8; 8];
                let _ = SystemRandom::new().fill(&mut bytes);
                let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                let a = &p.ask;
                let tile = self.list().iter().find(|i| i.name == a.integration).map_or_else(|| tile_json(&Entry { name: a.integration.clone(), color: "#555555".into(), ..Default::default() }), |i| tile_json(&entry_of(i)));
                let event = json!({ "type": "integration_ask", "id": id, "rivet": a.rivet, "integration": a.integration, "tile": tile, "tool": a.tool, "detail": a.detail, "once": a.once });
                self.pending.insert(id, p);
                event
            })
            .collect()
    }

    /// Answers an ask. False when it's gone (answered elsewhere, or its provider stopped).
    pub fn answer(&mut self, id: &str, answer: Answer) -> bool {
        self.pending.remove(id).map(|p| p.answer(answer)).is_some()
    }
}

impl Paths {
    /// What the tool server, started by a confined engine, reads: the integrations file and the
    /// socket it asks over.
    pub fn read_by_tools(&self) -> Vec<PathBuf> {
        vec![self.records.clone(), self.socket.clone()]
    }
}

/// The tool server for a Rivet's provider, when it has an integration that runs here:
/// `rivet-cloud integration-mcp RIVET SOCKET RECORDS STAMP`, and what the Rivet is told about it.
pub fn for_rivet(paths: &Paths, rivet: &str) -> (Option<rivet_engine::Tools>, String) {
    let (records, socket) = (&paths.records, &paths.socket);
    let list: Vec<Integration> = record::load(records).into_iter().filter(runs_here).collect();
    let mut line = rivet_integrations::system_line(&list, rivet);
    if let Some(why) = key_problem(&paths.keys, paths.sealer.as_ref()) {
        line.push_str(&format!("\nIntegration keys on this server can't be opened, so a tool that needs a key will fail. When one does, tell the person: {why}"));
    }
    if !list.iter().any(|i| i.for_rivet(rivet)) {
        return (None, line);
    }
    let tools = std::env::current_exe().ok().map(|program| {
        let mut args = vec!["integration-mcp".into(), rivet.to_string(), socket.display().to_string(), records.display().to_string(), record::stamp(&list, rivet)];
        // The person's Composio user, when this Rivet has apps connected under the server's key.
        if list.iter().any(|i| i.source == composio::APP_SOURCE && i.for_rivet(rivet))
            && let Some(user) = paths.keys.parent().and_then(crate::composio::user_of)
        {
            args.push(user);
        }
        rivet_engine::Tools { name: rivet_integrations::NAME.into(), program, args }
    });
    (tools, line)
}

/// `rivet-cloud integration-mcp RIVET SOCKET RECORDS [STAMP [COMPOSIO_USER]]`: the tool server a
/// Rivet's provider starts. Keys and asks go over the instance's socket; STAMP only makes the
/// provider start again when the integrations change. With COMPOSIO_USER, the apps connected
/// under the server's Composio key are served as that person's.
pub fn serve_tools(args: &[String]) -> Result<(), String> {
    let (Some(rivet), Some(socket), Some(records)) = (args.first(), args.get(1), args.get(2)) else {
        return Err("integration-mcp needs a Rivet, the instance's socket and its integrations file.".into());
    };
    let socket = PathBuf::from(socket);
    let all = served_here(record::load(Path::new(records)), args.get(4).map(String::as_str));
    let secrets = Box::new(rivet_integrations::secrets::Socket(socket.clone()));
    rivet_integrations::serve::Server::new(rivet, all, secrets, Some(socket)).serve(std::io::stdin().lock(), std::io::stdout().lock());
    Ok(())
}

/// What a Rivet's tool server serves of the records: what runs here, and, for a person with a
/// Composio user here, the server's Composio as the one their apps are connected under. A
/// Composio with a user of its own from a computer is that computer's, so it's left out.
pub(crate) fn served_here(records: Vec<Integration>, composio_user: Option<&str>) -> Vec<Integration> {
    let mut all: Vec<Integration> = records.into_iter().filter(runs_here).filter(|i| !(i.source == composio::SOURCE && !i.account.is_empty())).collect();
    if let Some(user) = composio_user.filter(|u| !u.is_empty()) {
        all.insert(0, Integration { id: crate::composio::HUB.into(), name: "Composio".into(), source: composio::SOURCE.into(), account: user.to_string(), ..Default::default() });
    }
    all
}

/// What the web app and a computer read: the library, what's added, and Activepieces' address
/// and state (`activepieces`, null when this server doesn't run it).
fn listing(h: &Held, activepieces: Value) -> Value {
    let entries: Vec<Value> = catalog::all().iter().map(|e| entry_json(e, !activepieces.is_null())).collect();
    let added: Vec<Value> = h.list().iter().map(|i| integration_json(i, h.has_key(&i.id))).collect();
    json!({ "keys": h.sealer.is_some(), "key_problem": h.problem(), "catalog": entries, "added": added, "activepieces": activepieces })
}

fn entry_json(e: &Entry, has_activepieces: bool) -> Value {
    let auth = match e.auth {
        Auth::ApiKey => "api_key",
        Auth::OAuth => "oauth",
        Auth::McpOAuth => "mcp_oauth",
        Auth::None => "none",
    };
    json!({ "id": e.id, "name": e.name, "category": e.category, "about": e.about, "auth": auth, "engine": e.engine, "address": e.address, "asks_address": e.asks_address(), "key": e.key, "key_help": e.key_help, "note": e.note, "color": e.color, "tile": tile_json(e), "here": addable(e, has_activepieces) })
}

/// The library entry an integration was added from, under the integration's own name.
fn entry_of(i: &Integration) -> Entry {
    catalog::get(&i.entry).map(|e| Entry { name: i.name.clone(), ..e }).unwrap_or_else(|| Entry { name: i.name.clone(), color: "#555555".into(), ..Default::default() })
}

/// An entry's tile for the web app: its colors, and its mark's SVG or its letters.
fn tile_json(e: &Entry) -> Value {
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    let t = e.tile();
    json!({ "fill": hex(t.fill), "ink": hex(t.ink), "mark": e.mark(), "letters": e.letters() })
}

pub fn integration_json(i: &Integration, key: bool) -> Value {
    let mut v = record::to_json(i);
    v["key"] = json!(key);
    v["runs_here"] = json!(runs_here(i));
    v["tile"] = tile_json(&entry_of(i));
    v
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/integrations", get(list).post(add))
        .route("/api/v1/integrations/import", post(import))
        .route("/api/v1/integration-keys", axum::routing::delete(forget_keys))
        .route("/api/v1/integrations/asks/{id}", post(answer))
        .route("/api/v1/integrations/{id}", patch(edit).delete(remove))
        .route("/api/v1/integrations/{id}/secret", put(secret))
        .route("/api/v1/integrations/{id}/sign-in", post(sign_in))
        .route("/api/v1/integrations/signed-in", get(signed_in))
}

async fn list(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    let activepieces = tokio::task::spawn_blocking(activepieces_state).await.unwrap_or(Value::Null);
    Ok(Json(i.call(move |p, _| Ok(listing(&p.integrations, activepieces))).await?))
}

/// Adds an integration from the library. Its key, if it has one, comes next, in its own request.
async fn add(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<(StatusCode, Json<Value>), Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let e = catalog::get(&text("entry")).ok_or_else(|| Error::BadRequest("There's no such integration in the library.".into()))?;
    let ap = activepieces_url();
    if e.engine == activepieces::SOURCE && ap.is_none() {
        return Err(Error::BadRequest("This server doesn't run Activepieces. Its owner can add it beside the server.".into()));
    }
    if !addable(&e, ap.is_some()) {
        return Err(Error::BadRequest(format!("{} is added on a computer for now: signing in happens there.", e.name)));
    }
    let (name, address) = match ap.filter(|_| e.engine == activepieces::SOURCE) {
        Some(url) => (e.name.clone(), activepieces::mcp_address(&url)),
        None if e.asks_address() => (text("name"), text("address")),
        None => (e.name.clone(), e.address.clone()),
    };
    if name.is_empty() {
        return Err(Error::BadRequest("Give it a name.".into()));
    }
    if e.engine == "mcp" && !address.starts_with("https://") {
        return Err(Error::BadRequest("The address starts with https://.".into()));
    }
    let added = i
        .call(move |p, _| {
            let mut list = p.integrations.list();
            let id = record::new_id(&name, &list);
            let tools_off = if e.engine == onepassword::SOURCE { onepassword::OFF_AT_FIRST.iter().map(|t| t.to_string()).collect() } else { Vec::new() };
            let new = Integration { id, name, entry: e.id.clone(), source: e.engine.clone(), address, tools_off, ..Default::default() };
            list.push(new.clone());
            p.integrations.save(&list)?;
            Ok(integration_json(&new, false))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(added)))
}

/// Who it's for, whether a change asks, its tools turned off, and where its key is in 1Password.
async fn edit(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    Ok(Json(
        i.call(move |p, _| {
            let mut list = p.integrations.list();
            let x = list.iter_mut().find(|x| x.id == id).ok_or(Error::NotFound)?;
            let strings = |k: &str| body.get(k).and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect::<Vec<_>>());
            match body.get("who").and_then(Value::as_str) {
                Some("all") => x.who = Who::All,
                Some("rivets") => x.who = Who::Rivets,
                _ => {}
            }
            if let Some(r) = strings("rivets") {
                x.rivets = r;
            }
            match body.get("changes").and_then(Value::as_str) {
                Some("ask") => x.changes = Changes::Ask,
                Some("allow") => x.changes = Changes::Allow,
                _ => {}
            }
            if let Some(t) = strings("tools_off") {
                x.tools_off = t;
            }
            if let Some(r) = body.get("key_ref").and_then(Value::as_str) {
                if !r.is_empty() && !onepassword::is_reference(r) {
                    return Err(Error::BadRequest("That isn't a 1Password reference, which looks like op://vault/item/field.".into()));
                }
                x.key_ref = r.to_string();
            }
            let out = integration_json(x, p.integrations.has_key(&id));
            p.integrations.save(&list)?;
            Ok(out)
        })
        .await?,
    ))
}

async fn remove(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    // An app connected under the server's Composio key is disconnected there too.
    let wanted = id.clone();
    let found = i.call(move |p, _| Ok(json!({ "dir": p.integrations.dir().display().to_string(), "x": p.integrations.list().iter().find(|x| x.id == wanted).map(record::to_json) }))).await?;
    if let Some(x) = record::from_json(&found["x"]).filter(|x| x.source == composio::APP_SOURCE) {
        crate::composio::drop_app(&app, &i, Path::new(found["dir"].as_str().unwrap_or_default()), &x).await?;
        return Ok(StatusCode::NO_CONTENT);
    }
    i.call(move |p, _| {
        let mut list = p.integrations.list();
        let before = list.len();
        list.retain(|x| x.id != id);
        if list.len() == before {
            return Err(Error::NotFound);
        }
        p.integrations.set_key(&id, "")?;
        p.integrations.save(&list)?;
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// An integration's key: sealed and kept, or cleared when it's empty. It's never sent back.
async fn secret(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    let value = body.get("key").and_then(Value::as_str).unwrap_or("").to_string();
    i.call(move |p, _| {
        if !p.integrations.list().iter().any(|x| x.id == id) {
            return Err(Error::NotFound);
        }
        p.integrations.set_key(&id, &value)?;
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Forgets every key this person kept here, once they can't be opened.
async fn forget_keys(State(app): State<App>, headers: HeaderMap) -> Result<StatusCode, Error> {
    let (s, i) = crate::riveting::instance(&app, &headers).await?;
    crate::riveting::full(&s, "forget integration keys")?;
    i.call(|p, _| p.integrations.forget_keys().map(|_| Value::Null)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Move My Rivets: a computer's integration records, those that run here and aren't here yet.
/// Their keys come one by one, each after the person said yes on the computer.
async fn import(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let (s, i) = crate::riveting::instance(&app, &headers).await?;
    crate::riveting::full(&s, "move integrations here")?;
    let incoming: Vec<Integration> = body.get("integrations").and_then(Value::as_array).into_iter().flatten().filter_map(record::from_json).collect();
    Ok(Json(
        i.call(move |p, _| {
            let mut list = p.integrations.list();
            let mut added = Vec::new();
            let mut skipped = Vec::new();
            for x in incoming {
                if list.iter().any(|y| y.id == x.id) {
                    continue;
                }
                // Apps connected through a computer's own Composio are that project's, not the server's.
                if !runs_here(&x) || x.source == composio::APP_SOURCE {
                    skipped.push(x.name.clone());
                    continue;
                }
                added.push(x.id.clone());
                list.push(x);
            }
            p.integrations.save(&list)?;
            Ok(json!({ "added": added, "skipped": skipped }))
        })
        .await?,
    ))
}

async fn answer(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    let answer = match body.get("answer").and_then(Value::as_str) {
        Some("allow") => Answer::Allow,
        Some("always") => Answer::Always,
        Some("deny") => Answer::Deny,
        _ => return Err(Error::BadRequest("Answer allow, always or deny.".into())),
    };
    i.call(move |p, _| {
        let found = p.integrations.answer(&id, answer);
        p.answered_integration(&id);
        if found { Ok(Value::Null) } else { Err(Error::Conflict("That request was already answered, or its Rivet stopped.".into())) }
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A sign-in started from the web app, waiting for the browser to come back, by its state.
struct Started {
    instance: Arc<crate::riveting::Instance>,
    id: String,
    name: String,
    server: signin::Server,
    client: (String, String),
    redirect: String,
    verifier: String,
    at: i64,
}

/// How long a started sign-in waits for the browser, in seconds.
const SIGN_IN_WAIT: i64 = 600;

static STARTED: LazyLock<Mutex<HashMap<String, Started>>> = LazyLock::new(Mutex::default);

/// Random bytes as base64url without padding, as PKCE and a state want them.
fn b64url(bytes: &[u8]) -> String {
    crate::engines::base64(bytes).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string()
}

fn random(n: usize) -> Result<Vec<u8>, Error> {
    let mut out = vec![0u8; n];
    SystemRandom::new().fill(&mut out).map_err(|_| Error::Internal("no random numbers for a sign-in".into()))?;
    Ok(out)
}

/// Starts signing in to an added integration whose server has its own sign-in: Activepieces,
/// for now. Gives back the address of the sign-in page for the browser to open.
async fn sign_in(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<Json<Value>, Error> {
    let (s, i) = crate::riveting::instance(&app, &headers).await?;
    crate::riveting::full(&s, "sign in to an integration")?;
    let wanted = id.clone();
    let found = i.call(move |p, _| Ok(p.integrations.list().into_iter().find(|x| x.id == wanted).map(|x| record::to_json(&x)).unwrap_or(Value::Null))).await?;
    let x = record::from_json(&found).ok_or(Error::NotFound)?;
    if x.source != activepieces::SOURCE {
        return Err(Error::BadRequest(format!("Sign in to {} in Riveting on a computer: only Activepieces signs in here for now.", x.name)));
    }
    let redirect = format!("{}/api/v1/integrations/signed-in", crate::agents::origin(&headers));
    let (verifier, state) = (b64url(&random(32)?), b64url(&random(16)?));
    let challenge = b64url(ring::digest::digest(&ring::digest::SHA256, verifier.as_bytes()).as_ref());
    let (name, address, back) = (x.name.clone(), x.address.clone(), redirect.clone());
    let (server, client) = tokio::task::spawn_blocking(move || {
        let server = signin::discover(&name, &address, &signin::web)?;
        let client = signin::register(&name, &server, &back, &signin::web)?;
        Ok::<_, String>((server, client))
    })
    .await
    .map_err(|e| Error::Internal(e.to_string()))?
    .map_err(Error::BadRequest)?;
    let url = signin::authorize_address(&server, &client.0, &redirect, &state, &challenge);
    let now = crate::http::now();
    let mut started = STARTED.lock().unwrap_or_else(|e| e.into_inner());
    started.retain(|_, s| now - s.at < SIGN_IN_WAIT);
    started.insert(state, Started { instance: i, id: x.id, name: x.name, server, client, redirect, verifier, at: now });
    Ok(Json(json!({ "url": url })))
}

/// Where the browser comes back from a sign-in. It carries no cookie of this server's (it comes
/// from another site), so the state alone says whose sign-in it is. Back to the Integrations
/// page, with what went wrong when something did.
async fn signed_in(axum::extract::RawQuery(raw): axum::extract::RawQuery) -> axum::response::Redirect {
    let q: HashMap<String, String> = ["state", "code", "error", "error_description"].into_iter().filter_map(|k| Some((k.to_string(), crate::riveting::decoded(&raw, k)?))).collect();
    let back = |said: &str| axum::response::Redirect::to(&format!("/#integrations{}", if said.is_empty() { String::new() } else { format!("={}", rivet_accounts::oauth::encode(said)) }));
    let state = q.get("state").cloned().unwrap_or_default();
    let started = STARTED.lock().unwrap_or_else(|e| e.into_inner()).remove(&state).filter(|s| crate::http::now() - s.at < SIGN_IN_WAIT);
    let Some(s) = started else { return back("That sign-in ran out or was already used. Sign in again.") };
    if let Some(e) = q.get("error") {
        let why = q.get("error_description").unwrap_or(e);
        return back(&format!("{} didn't sign in: {}", s.name, why.lines().next().unwrap_or(e)));
    }
    let code = q.get("code").cloned().unwrap_or_default();
    let Started { instance, id, name, server, client, redirect, verifier, .. } = s;
    let got = tokio::task::spawn_blocking(move || signin::exchange(&name, &server, (&client.0, &client.1), &redirect, &code, &verifier, &signin::web)).await;
    let grant = match got {
        Ok(Ok(g)) => g,
        Ok(Err(e)) => return back(&e),
        Err(e) => return back(&e.to_string()),
    };
    let kept = instance
        .call(move |p, _| {
            if !p.integrations.list().iter().any(|x| x.id == id) {
                return Err(Error::NotFound);
            }
            p.integrations.set_key(&id, &grant.write()).map(|_| Value::Null)
        })
        .await;
    match kept {
        Ok(_) => back(""),
        Err(Error::NotFound) => back("That integration was removed while you signed in."),
        Err(Error::Conflict(m) | Error::BadRequest(m) | Error::Internal(m)) => back(&m),
        Err(_) => back("The sign-in couldn't be kept. Try again."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_sealed_to_its_integration_and_the_servers_key() {
        let s = Sealer::new("a server secret that is long enough");
        let sealed = s.seal("github", "ghp_sample-not-a-key").unwrap();
        assert!(!sealed.contains("ghp_sample"));
        assert_eq!(s.open("github", &sealed).as_deref(), Some("ghp_sample-not-a-key"));
        assert_eq!(s.open("linear", &sealed), None, "moved to another integration, it won't open");
        assert_eq!(Sealer::new("another server's secret, also long").open("github", &sealed), None);
        assert_ne!(s.seal("github", "ghp_sample-not-a-key").unwrap(), sealed, "a new nonce each time");
    }

    #[test]
    fn keys_reach_the_tool_server_over_the_socket_and_nowhere_else() {
        let dir = std::env::temp_dir().join(format!("rivet-cloud-integrations-{}", std::process::id()));
        let data = dir.join("riveting");
        std::fs::create_dir_all(&data).unwrap();
        let h = Held::open(&dir, &data, &dir, Some(Sealer::new("a server secret that is long enough")), || {});
        let gh = Integration { id: "github".into(), name: "GitHub".into(), entry: "github".into(), source: "mcp".into(), address: "https://example.org/mcp".into(), ..Default::default() };
        let linear = Integration { id: "linear".into(), name: "Linear".into(), entry: "linear".into(), source: "mcp".into(), address: "https://mcp.linear.app/mcp".into(), ..Default::default() };
        h.save(&[gh, linear]).unwrap();
        h.set_key("github", "ghp_sample-not-a-key").unwrap();
        assert!(!std::fs::read_to_string(dir.join("integration-keys")).unwrap().contains("ghp_sample"));
        assert_eq!(rivet_integrations::ask::key(&h.socket, "github").as_deref(), Some("ghp_sample-not-a-key"));
        assert_eq!(rivet_integrations::ask::key(&h.socket, "linear"), None);
        assert!(!std::fs::read_to_string(data.join("integrations")).unwrap().contains("ghp_sample"), "the records have no key");
        let (t, line) = for_rivet(&h.paths(), "nova");
        assert_eq!(t.unwrap().args[0], "integration-mcp");
        assert!(line.contains("through their tools: GitHub."), "Linear signs in, so it's a computer's for now: {line}");
        let listed = listing(&h, Value::Null);
        assert_eq!(listed["added"][0]["key"], true);
        assert!(!listed.to_string().contains("ghp_sample"), "a key is never sent back");
        h.set_key("github", "").unwrap();
        assert_eq!(rivet_integrations::ask::key(&h.socket, "github"), None);
        assert_eq!(std::fs::read_to_string(dir.join("integration-keys")).unwrap(), "", "with no keys left, nothing is kept");
        drop(h);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_changed_or_missing_server_key_says_so() {
        let dir = std::env::temp_dir().join(format!("rivet-cloud-integrations-changed-{}", std::process::id()));
        let data = dir.join("riveting");
        std::fs::create_dir_all(&data).unwrap();
        let h = Held::open(&dir, &data, &dir, Some(Sealer::new("the first server secret")), || {});
        h.save(&[Integration { id: "github".into(), name: "GitHub".into(), entry: "github".into(), source: "mcp".into(), address: "https://example.org/mcp".into(), ..Default::default() }]).unwrap();
        h.set_key("github", "ghp_sample-not-a-key").unwrap();
        assert_eq!(h.problem(), None);
        drop(h);

        let h = Held::open(&dir, &data, &dir, Some(Sealer::new("a second server secret")), || {});
        assert_eq!(h.problem(), Some(KEY_CHANGED));
        assert_eq!(listing(&h, Value::Null)["key_problem"], KEY_CHANGED);
        assert!(for_rivet(&h.paths(), "nova").1.contains("RIVET_CLOUD_SECRET_KEY has changed"), "the Rivet can tell the person why a tool failed");
        assert!(matches!(h.set_key("github", "x"), Err(Error::Conflict(m)) if m == KEY_CHANGED), "a new key isn't mixed in with ones that can't be opened");
        drop(h);

        let h = Held::open(&dir, &data, &dir, None, || {});
        assert_eq!(h.problem(), Some(KEYS_LOCKED));
        drop(h);

        let h = Held::open(&dir, &data, &dir, Some(Sealer::new("a second server secret")), || {});
        h.forget_keys().unwrap();
        assert_eq!(h.problem(), None);
        h.set_key("github", "ghp_sample-not-a-key").unwrap();
        assert_eq!(rivet_integrations::ask::key(&h.socket, "github").as_deref(), Some("ghp_sample-not-a-key"));
        drop(h);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn without_the_servers_key_no_key_is_kept() {
        let dir = std::env::temp_dir().join(format!("rivet-cloud-integrations-nokey-{}", std::process::id()));
        let h = Held::open(&dir, &dir.join("riveting"), &dir, None, || {});
        std::fs::create_dir_all(dir.join("riveting")).unwrap();
        assert!(matches!(h.set_key("github", "x"), Err(Error::Conflict(m)) if m.contains("RIVET_CLOUD_SECRET_KEY")));
        drop(h);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_sign_in_is_renewed_here_and_only_its_access_token_goes_out() {
        let dir = std::env::temp_dir().join(format!("rivet-cloud-integrations-renew-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let keys = dir.join("integration-keys");
        let sealer = Sealer::new("a server secret that is long enough");
        let g = Grant { access: "old-access".into(), refresh: "sample-refresh".into(), expires: (crate::http::now() + 10) as u64, client: "rivet-cloud-1".into(), token_url: "https://automations.example.org/token".into(), resource: "https://automations.example.org/mcp".into(), ..Default::default() };
        write_sealed(&keys, &BTreeMap::from([("activepieces".to_string(), sealer.seal("activepieces", &g.write()).unwrap())])).unwrap();
        let asked = std::cell::Cell::new(0);
        let token = |_: &str, url: &str, _: &[(&str, &str)], body: Option<&str>| {
            asked.set(asked.get() + 1);
            assert_eq!(url, "https://automations.example.org/token");
            assert!(body.unwrap_or("").contains("refresh_token=sample-refresh"));
            Ok(rivet_accounts::http::Resp { status: 200, headers: Vec::new(), body: json!({"access_token": "new-access", "expires_in": 3600}).to_string() })
        };
        assert_eq!(fresh_key(&keys, &sealer, "activepieces", &token).as_deref(), Some("new-access"), "about to run out, so renewed");
        assert_eq!(fresh_key(&keys, &sealer, "activepieces", &token).as_deref(), Some("new-access"), "the renewed one was kept");
        assert_eq!(asked.get(), 1);
        let kept = Grant::read(&sealer.open("activepieces", &read_sealed(&keys)["activepieces"]).unwrap()).unwrap();
        assert_eq!((kept.access.as_str(), kept.refresh.as_str()), ("new-access", "sample-refresh"));
        write_sealed(&keys, &BTreeMap::from([("github".to_string(), sealer.seal("github", "ghp_sample-not-a-key").unwrap())])).unwrap();
        assert_eq!(fresh_key(&keys, &sealer, "github", &token).as_deref(), Some("ghp_sample-not-a-key"), "a key goes as it was saved");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_activepieces_compose_file_runs_the_same_server_with_activepieces_oauth_off() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("deploy");
        let server = |file: &str| {
            let text = std::fs::read_to_string(dir.join(file)).unwrap();
            text.split_once("  rivet-cloud:\n").unwrap().1.split("\n\n").next().unwrap().to_string()
        };
        let added = "      # Where Activepieces is, so the Rivets can use it.\n      - RIVET_CLOUD_ACTIVEPIECES_URL=${ACTIVEPIECES_URL:-${SERVICE_URL_ACTIVEPIECES:-}}\n";
        let with = server("compose.activepieces.yaml");
        assert!(with.contains(added));
        assert_eq!(with.replace(added, ""), server("compose.yaml"), "change compose.yaml's rivet-cloud service in both files");
        let all = std::fs::read_to_string(dir.join("compose.activepieces.yaml")).unwrap();
        assert!(all.contains("      - AP_CLOUD_AUTH_ENABLED=false\n"), "Activepieces' own OAuth apps stay off: they'd send every token refresh through its cloud");
    }

    #[test]
    fn only_what_runs_here_is_added_or_moved_here() {
        let add = |id: &str| addable(&catalog::get(id).unwrap(), false);
        assert!(add("github") && add("1password") && add("mcp"));
        assert!(!add("linear") && !add("google-calendar") && !add("rivet-cloud"));
        assert!(!add("activepieces") && addable(&catalog::get("activepieces").unwrap(), true), "Activepieces only on a server that runs it");
        let ap = Integration { id: "activepieces".into(), name: "Activepieces".into(), entry: "activepieces".into(), source: activepieces::SOURCE.into(), address: "https://automations.example.org/mcp".into(), ..Default::default() };
        assert!(runs_here(&ap), "it signs in, but from the web app");
        let linear = Integration { id: "linear".into(), name: "Linear".into(), entry: "linear".into(), source: "mcp".into(), address: "https://mcp.linear.app/mcp".into(), ..Default::default() };
        assert!(!runs_here(&linear));
        let moved = record::from_json(&json!({"id": "github", "name": "GitHub", "source": "mcp", "address": "https://example.org/mcp", "who": "rivets", "rivets": ["nova"], "key": "ghp_sample"})).unwrap();
        assert_eq!((moved.who, moved.rivets.clone()), (Who::Rivets, vec!["nova".to_string()]));
        assert!(runs_here(&moved));
        assert!(record::from_json(&json!({"id": "Bad Id", "name": "x"})).is_none());
        assert!(!runs_here(&Integration { id: "g".into(), name: "G".into(), source: "account".into(), account: "google:a@b".into(), ..Default::default() }));
    }
}
