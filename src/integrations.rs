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
use rivet_integrations::{Changes, Integration, Who, onepassword, record};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// Where the server's sealing key comes from.
pub const KEY_ENV: &str = "RIVET_CLOUD_SECRET_KEY";
/// What's said when it isn't set.
const NO_KEY: &str = "This server has no RIVET_CLOUD_SECRET_KEY, so it can't keep keys. Its owner can set one, then add the key again.";

/// Seals and opens integration keys with the server's key.
#[derive(Clone)]
pub struct Sealer([u8; 32]);

impl Sealer {
    /// From `RIVET_CLOUD_SECRET_KEY`, when it's set to something long enough to be a secret.
    pub fn from_env() -> Option<Sealer> {
        std::env::var(KEY_ENV).ok().map(|k| k.trim().to_string()).filter(|k| k.len() >= 16).map(|k| Sealer::new(&k))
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

/// The sources a Rivet on the server can use: an MCP server at an address, and 1Password.
/// Signing in (to a vendor's server, or to Google) happens on a computer for now.
fn runs_here(i: &Integration) -> bool {
    let signs_in = catalog::get(&i.entry).is_some_and(|e| e.auth == Auth::McpOAuth);
    i.served() && !signs_in && (i.source == "mcp" || i.source == onepassword::SOURCE)
}

/// Whether a library entry can be added on the server.
fn addable(e: &Entry) -> bool {
    e.needs != "cloud" && ((e.engine == "mcp" && matches!(e.auth, Auth::ApiKey | Auth::None)) || e.engine == onepassword::SOURCE)
}

/// One person's integrations, held by their instance's thread.
pub struct Held {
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
    /// The integrations of the instance in `dir`, whose Riveting folder is `data`. Asks arriving
    /// call `wake`.
    pub fn open(dir: &Path, data: &Path, sealer: Option<Sealer>, wake: impl Fn() + Send + Sync + 'static) -> Held {
        let (records, keys, socket) = (data.join("integrations"), dir.join("integration-keys"), dir.join("asks.sock"));
        let answers: rivet_integrations::ask::Keys = {
            let (keys, sealer) = (keys.clone(), sealer.clone());
            std::sync::Arc::new(move |id: &str| sealer.as_ref()?.open(id, read_sealed(&keys).get(id)?))
        };
        let mut listener = Listener::bind_with(&socket, wake, Some(answers)).map_err(|e| eprintln!("Rivet Cloud: integrations can't ask before a change: {e}")).ok();
        let asks = listener.as_mut().map(|l| std::mem::replace(&mut l.asks, std::sync::mpsc::channel().1));
        Held { records, keys, socket, sealer, _listener: listener, asks, pending: HashMap::new() }
    }

    pub fn list(&self) -> Vec<Integration> {
        record::load(&self.records)
    }

    fn save(&self, list: &[Integration]) -> Result<(), Error> {
        record::save(&self.records, list).map_err(|e| Error::Internal(format!("saving integrations: {e}")))
    }

    fn has_key(&self, id: &str) -> bool {
        read_sealed(&self.keys).contains_key(id)
    }

    fn set_key(&self, id: &str, value: &str) -> Result<(), Error> {
        let mut all = read_sealed(&self.keys);
        if value.trim().is_empty() {
            all.remove(id);
        } else {
            let sealer = self.sealer.as_ref().ok_or_else(|| Error::Conflict(NO_KEY.into()))?;
            all.insert(id.to_string(), sealer.seal(id, value.trim()).map_err(Error::Internal)?);
        }
        write_sealed(&self.keys, &all).map_err(|e| Error::Internal(format!("saving a key: {e}")))
    }

    /// Where the records and the socket are, for the instance's jobs.
    pub fn paths(&self) -> (PathBuf, PathBuf) {
        (self.records.clone(), self.socket.clone())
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
                let event = json!({ "type": "integration_ask", "id": id, "rivet": a.rivet, "integration": a.integration, "tool": a.tool, "detail": a.detail, "once": a.once });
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

/// The tool server for a Rivet's provider, when it has an integration that runs here:
/// `rivet-cloud integration-mcp RIVET SOCKET RECORDS STAMP`, and what the Rivet is told about it.
pub fn for_rivet(records: &Path, socket: &Path, rivet: &str) -> (Option<rivet_engine::Tools>, String) {
    let list: Vec<Integration> = record::load(records).into_iter().filter(runs_here).collect();
    let line = rivet_integrations::system_line(&list, rivet);
    if !list.iter().any(|i| i.for_rivet(rivet)) {
        return (None, line);
    }
    let tools = std::env::current_exe().ok().map(|program| {
        let args = vec!["integration-mcp".into(), rivet.to_string(), socket.display().to_string(), records.display().to_string(), record::stamp(&list, rivet)];
        rivet_engine::Tools { name: rivet_integrations::NAME.into(), program, args }
    });
    (tools, line)
}

/// `rivet-cloud integration-mcp RIVET SOCKET RECORDS [STAMP]`: the tool server a Rivet's
/// provider starts. Keys and asks go over the instance's socket; STAMP only makes the provider
/// start again when the integrations change.
pub fn serve_tools(args: &[String]) -> Result<(), String> {
    let (Some(rivet), Some(socket), Some(records)) = (args.first(), args.get(1), args.get(2)) else {
        return Err("integration-mcp needs a Rivet, the instance's socket and its integrations file.".into());
    };
    let socket = PathBuf::from(socket);
    let all: Vec<Integration> = record::load(Path::new(records)).into_iter().filter(runs_here).collect();
    let secrets = Box::new(rivet_integrations::secrets::Socket(socket.clone()));
    rivet_integrations::serve::Server::new(rivet, all, secrets, Some(socket)).serve(std::io::stdin().lock(), std::io::stdout().lock());
    Ok(())
}

/// What the web app and a computer read: the library and what's added.
fn listing(h: &Held) -> Value {
    let entries: Vec<Value> = catalog::all().iter().map(entry_json).collect();
    let added: Vec<Value> = h.list().iter().map(|i| integration_json(i, h.has_key(&i.id))).collect();
    json!({ "keys": h.sealer.is_some(), "catalog": entries, "added": added })
}

fn entry_json(e: &Entry) -> Value {
    let auth = match e.auth {
        Auth::ApiKey => "api_key",
        Auth::OAuth => "oauth",
        Auth::McpOAuth => "mcp_oauth",
        Auth::None => "none",
    };
    json!({ "id": e.id, "name": e.name, "category": e.category, "about": e.about, "auth": auth, "engine": e.engine, "address": e.address, "asks_address": e.asks_address(), "key": e.key, "key_help": e.key_help, "color": e.color, "letters": e.letters(), "here": addable(e) })
}

pub fn integration_json(i: &Integration, key: bool) -> Value {
    let mut v = record::to_json(i);
    v["key"] = json!(key);
    v["runs_here"] = json!(runs_here(i));
    v
}

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/integrations", get(list).post(add)).route("/api/v1/integrations/import", post(import)).route("/api/v1/integrations/asks/{id}", post(answer)).route("/api/v1/integrations/{id}", patch(edit).delete(remove)).route("/api/v1/integrations/{id}/secret", put(secret))
}

async fn list(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    Ok(Json(i.call(|p, _| Ok(listing(&p.integrations))).await?))
}

/// Adds an integration from the library. Its key, if it has one, comes next, in its own request.
async fn add(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<(StatusCode, Json<Value>), Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let e = catalog::get(&text("entry")).ok_or_else(|| Error::BadRequest("There's no such integration in the library.".into()))?;
    if !addable(&e) {
        return Err(Error::BadRequest(format!("{} is added on a computer for now: signing in happens there.", e.name)));
    }
    let (name, address) = if e.asks_address() { (text("name"), text("address")) } else { (e.name.clone(), e.address.clone()) };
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
                if !runs_here(&x) {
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
        let h = Held::open(&dir, &data, Some(Sealer::new("a server secret that is long enough")), || {});
        let gh = Integration { id: "github".into(), name: "GitHub".into(), entry: "github".into(), source: "mcp".into(), address: "https://example.org/mcp".into(), ..Default::default() };
        let linear = Integration { id: "linear".into(), name: "Linear".into(), entry: "linear".into(), source: "mcp".into(), address: "https://mcp.linear.app/mcp".into(), ..Default::default() };
        h.save(&[gh, linear]).unwrap();
        h.set_key("github", "ghp_sample-not-a-key").unwrap();
        assert!(!std::fs::read_to_string(dir.join("integration-keys")).unwrap().contains("ghp_sample"));
        assert_eq!(rivet_integrations::ask::key(&h.socket, "github").as_deref(), Some("ghp_sample-not-a-key"));
        assert_eq!(rivet_integrations::ask::key(&h.socket, "linear"), None);
        assert!(!std::fs::read_to_string(data.join("integrations")).unwrap().contains("ghp_sample"), "the records have no key");
        let (records, socket) = h.paths();
        let (t, line) = for_rivet(&records, &socket, "nova");
        assert_eq!(t.unwrap().args[0], "integration-mcp");
        assert!(line.contains("through their tools: GitHub."), "Linear signs in, so it's a computer's for now: {line}");
        let listed = listing(&h);
        assert_eq!(listed["added"][0]["key"], true);
        assert!(!listed.to_string().contains("ghp_sample"), "a key is never sent back");
        h.set_key("github", "").unwrap();
        assert_eq!(rivet_integrations::ask::key(&h.socket, "github"), None);
        drop(h);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn without_the_servers_key_no_key_is_kept() {
        let dir = std::env::temp_dir().join(format!("rivet-cloud-integrations-nokey-{}", std::process::id()));
        let h = Held::open(&dir, &dir.join("riveting"), None, || {});
        std::fs::create_dir_all(dir.join("riveting")).unwrap();
        assert!(matches!(h.set_key("github", "x"), Err(Error::Conflict(m)) if m.contains("RIVET_CLOUD_SECRET_KEY")));
        drop(h);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_what_runs_here_is_added_or_moved_here() {
        assert!(addable(&catalog::get("github").unwrap()) && addable(&catalog::get("1password").unwrap()) && addable(&catalog::get("mcp").unwrap()));
        assert!(!addable(&catalog::get("linear").unwrap()) && !addable(&catalog::get("google-calendar").unwrap()) && !addable(&catalog::get("rivet-cloud").unwrap()));
        let moved = record::from_json(&json!({"id": "github", "name": "GitHub", "source": "mcp", "address": "https://example.org/mcp", "who": "rivets", "rivets": ["nova"], "key": "ghp_sample"})).unwrap();
        assert_eq!((moved.who, moved.rivets.clone()), (Who::Rivets, vec!["nova".to_string()]));
        assert!(runs_here(&moved));
        assert!(record::from_json(&json!({"id": "Bad Id", "name": "x"})).is_none());
        assert!(!runs_here(&Integration { id: "g".into(), name: "G".into(), source: "account".into(), account: "google:a@b".into(), ..Default::default() }));
    }
}
