//! Composio on Burrow Bubble, as the server's owner sets it up: one Composio project API key for
//! the whole server, and each person on it a Composio user of their own under that key, so nobody
//! else types a key. Each person's Rivets get the apps that person connected, through the same
//! tool server as the desktop (\`rivet-integrations\`).
//!
//! - The key is sealed under \`BURROW_BUBBLE_SECRET_KEY\` like the Boat key, in \`composio-key\` in the
//!   data folder. It never leaves this process: no route sends it back, and nothing in a
//!   person's instance or tool server gets it. A Rivet's tool server asks over its instance's
//!   socket for its apps' tools and for each call ([Here::answers]); the session, the key and
//!   the ask before a change are all here, as that instance's person's Composio user, over the
//!   apps that Rivet was given.
//! - A person's Composio user id is random (\`composio::new_user\`), made the first time they
//!   connect an app and kept in their instance's folder (\`composio-user\`). It says nothing about
//!   them. Every call here names it, and an account is only ever found through it, so one person
//!   can't list, use or disconnect another's.
//! - Composio's app list is read once a day into \`composio-apps.json\`, and the web app asks for it a
//!   page at a time, searched here. Marks are fetched by the server and kept in \`composio-marks/\`,
//!   so the page never loads a picture from another site.
//! - Connect makes a connect link in a session held to that one app. Composio sends the browser
//!   back to \`/api/v1/composio/connected\` with the state the server made; the account it names is
//!   read again from Composio, as that person's, before the app is added.
//!
//! Calls are written from Composio's own reference (docs.composio.dev), as \`rivet_integrations::composio\` gives them.

pub(crate) mod events;

use crate::auth::{Error, Scope, Session};
use crate::http::App;
use crate::integrations::Sealer;
use crate::riveting::Instance;
use axum::Router;
use axum::extract::{Json, Path as UrlPath, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post, put};
use rivet_integrations::ask::{Ask, Asking, Requests};
use rivet_integrations::composio::{self, Account, Client, Library, SignIn, Status, Tool, Toolkit};
use rivet_integrations::serve;
use rivet_integrations::{Changes, Integration, Who, record};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Another address for Composio's API, for a stand-in in checks and screenshots.
pub const URL_ENV: &str = "BURROW_BUBBLE_COMPOSIO_URL";
/// The owner's project key, sealed.
const KEY_FILE: &str = "composio-key";
/// What the key is sealed with, besides the server's secret.
const KEY_SEAL: &str = "composio.project";
/// Composio's apps as last read.
const LIBRARY_FILE: &str = "composio-apps.json";
/// The apps' marks, as fetched.
const MARKS_DIR: &str = "composio-marks";
/// A person's Composio user id, in their instance's folder.
pub const USER_FILE: &str = "composio-user";
/// The id the server's own Composio is kept under in the sessions it holds. It isn't a safe
/// integration id, so no record can have it.
pub const HUB: &str = "composio:server";
/// How long a Rivet's session waits unused before it's closed. Its tool server's next request
/// opens another.
const SESSION_IDLE: std::time::Duration = std::time::Duration::from_secs(30 * 60);
/// How long a connect link waits for the person, in seconds.
const CONNECT_WAIT: i64 = 600;
/// How long an app's tools are kept before they're read again, in seconds.
const TOOLS_KEEP: i64 = 3600;
/// How long after a failed read of the app list it's tried again, in seconds.
const RETRY: i64 = 60;
/// Apps in one page of the library, and the most one request gets.
const PAGE: usize = 60;
const PAGE_MAX: usize = 200;
/// A mark is only ever a picture: nothing in it runs, even opened on its own.
const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";

const NO_KEY: &str = "This server has no Composio key yet. Its owner adds one in Preferences, under Integrations.";
const CONNECT_KEY: &str = "That's a Connect key, which reaches only Composio's shared server. Add a project API key from Composio's developer dashboard, under Settings, so each person here connects their own apps.";
const KEY_LOCKED: &str = "The Composio key saved here can't be opened, because BURROW_BUBBLE_SECRET_KEY isn't set or has changed. Add the key again.";
const NOT_READ: &str = "Composio's apps haven't been read yet. Try again in a minute.";

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The server's key, opened, when it has one that opens.
pub fn server_key(data: &Path, sealer: Option<&Sealer>) -> Option<String> {
    let sealed = std::fs::read_to_string(data.join(KEY_FILE)).ok()?;
    sealer?.open(KEY_SEAL, sealed.trim())
}

/// A person's Composio user id, from their instance's folder \`dir\`, when they have one.
pub fn user_of(dir: &Path) -> Option<String> {
    let s = std::fs::read_to_string(dir.join(USER_FILE)).ok()?;
    let s = s.trim();
    (s.starts_with("rivet-") && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then(|| s.to_string())
}

/// The same, made the first time.
fn user_made(dir: &Path) -> Result<String, Error> {
    if let Some(u) = user_of(dir) {
        return Ok(u);
    }
    let u = composio::new_user();
    write_private(&dir.join(USER_FILE), u.as_bytes()).map_err(|e| Error::Internal(format!("keeping the Composio user: {e}")))?;
    Ok(u)
}

fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let tmp = path.with_extension("tmp");
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?.write_all(bytes)?;
    std::fs::rename(&tmp, path)
}

/// A connect waiting on the browser, by the state its callback carries.
struct Attempt {
    instance: Arc<Instance>,
    /// The person's instance id, so their page finds it.
    owner: String,
    user: String,
    slug: String,
    name: String,
    /// The account Composio said the link fills in.
    account: String,
    session: String,
    tools: u64,
    at: i64,
}

/// An app's tools, and when they were read.
type Kept = (i64, Arc<Vec<Tool>>);

/// A Rivet's apps as held for one run of its tool server, by its instance's folder, the Rivet
/// and the run.
type Running = HashMap<(PathBuf, String, String), (Arc<Mutex<serve::Server>>, Instant)>;

/// Composio for the whole server: the key, the app list, marks, tools and connects waiting.
pub struct Here {
    data: PathBuf,
    sealer: Option<Sealer>,
    base: Option<String>,
    library: Mutex<Option<Arc<Library>>>,
    reading: AtomicBool,
    /// Why the app list couldn't be read, and when that was.
    problem: Mutex<(String, i64)>,
    tools: Mutex<HashMap<String, Kept>>,
    attempts: Mutex<HashMap<String, Attempt>>,
    running: Mutex<Running>,
    /// How a session's MCP server is reached.
    mcp: Arc<dyn Fn() -> serve::Connect + Send + Sync>,
    /// App events: the subscription this server made and the triggers it keeps ([events]).
    pub(crate) events: events::Hub,
}

impl Here {
    pub fn new(data: &Path, sealer: Option<Sealer>) -> Here {
        let base = std::env::var(URL_ENV).ok().map(|u| u.trim().to_string()).filter(|u| !u.is_empty());
        Here { data: data.to_path_buf(), sealer, base, library: Mutex::new(None), reading: AtomicBool::new(false), problem: Mutex::new((String::new(), 0)), tools: Mutex::default(), attempts: Mutex::default(), running: Mutex::default(), mcp: Arc::new(serve::connect), events: events::Hub::new(data) }
    }

    /// Reaching Composio's API at \`url\`, a stand-in's.
    pub fn with_url(mut self, url: &str) -> Here {
        self.base = Some(url.to_string());
        self
    }

    #[cfg(test)]
    fn with_mcp(mut self, mcp: impl Fn() -> serve::Connect + Send + Sync + 'static) -> Here {
        self.mcp = Arc::new(mcp);
        self
    }

    /// What answers the tool servers of the instance in \`dir\`, whose integrations are in
    /// \`records\`, about their Rivets' apps ([serve::Server::with_apps_via]). The person is the
    /// instance's, never the request's, and only the apps the Rivet was given answer.
    pub fn answers(self: &Arc<Self>, dir: &Path, records: &Path) -> Requests {
        let (here, dir, records) = (self.clone(), dir.to_path_buf(), records.to_path_buf());
        Arc::new(move |r: &Value, asking: &Asking| here.answer(&dir, &records, r, asking, Instant::now()))
    }

    fn answer(&self, dir: &Path, records: &Path, r: &Value, asking: &Asking, now: Instant) -> Value {
        let field = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let (rivet, run, done) = (field("rivet"), field("run"), field("apps") == "done");
        if rivet.is_empty() || run.is_empty() || rivet.len() > 128 || run.len() > 128 {
            return json!({ "error": "That request names no Rivet." });
        }
        let at = (dir.to_path_buf(), rivet.clone(), run);
        let (ended, held) = {
            let mut all = lock(&self.running);
            let idle: Vec<_> = all.iter().filter(|(_, (_, used))| now.saturating_duration_since(*used) > SESSION_IDLE).map(|(k, _)| k.clone()).collect();
            let mut ended: Vec<_> = idle.iter().filter_map(|k| all.remove(k)).collect();
            let held = if done {
                ended.extend(all.remove(&at));
                None
            } else {
                all.get_mut(&at).map(|(s, used)| {
                    *used = now;
                    s.clone()
                })
            };
            (ended, held)
        };
        // Their sessions close as they go, outside the lock.
        drop(ended);
        if done {
            return json!({});
        }
        let server = match held {
            Some(s) => s,
            None => match self.serve(dir, records, &rivet, asking) {
                Ok(s) => {
                    let s = Arc::new(Mutex::new(s));
                    lock(&self.running).insert(at, (s.clone(), now));
                    s
                }
                Err(e) => return json!({ "error": e }),
            },
        };
        lock(&server).answer_apps(r)
    }

    /// The apps \`rivet\` was given in \`records\`, served as the person of \`dir\`, under the key.
    fn serve(&self, dir: &Path, records: &Path, rivet: &str, asking: &Asking) -> Result<serve::Server, String> {
        let user = user_of(dir).ok_or("This person has no apps connected through Composio on this server.")?;
        let key = match self.key() {
            Some(k) => k,
            None if self.saved() => return Err(KEY_LOCKED.into()),
            None => return Err(NO_KEY.into()),
        };
        let apps: Vec<Integration> = record::load(records).into_iter().filter(|i| i.source == composio::APP_SOURCE && i.for_rivet(rivet)).collect();
        if apps.is_empty() {
            return Err("This Rivet has no apps connected through Composio.".into());
        }
        let hub = Integration { id: HUB.into(), name: "Composio".into(), source: composio::SOURCE.into(), account: user, ..Default::default() };
        let secrets = rivet_integrations::secrets::Memory::default();
        rivet_integrations::secrets::Secrets::set(&secrets, HUB, &key)?;
        let asking = asking.clone();
        let asker: serve::Asker = Box::new(move |a: &Ask| Ok(asking.ask(a.clone())));
        let base = self.base.clone();
        let api: serve::ComposioApi = Box::new(move |k: &str| match &base {
            Some(b) => Client::at(b, k),
            None => Client::new(k),
        });
        Ok(serve::Server::with(rivet, [vec![hub], apps].concat(), Box::new(secrets), (self.mcp)(), asker).with_composio_api(api))
    }

    fn client_with(&self, key: &str) -> Client {
        match &self.base {
            Some(b) => Client::at(b, key),
            None => Client::new(key),
        }
    }

    pub fn key(&self) -> Option<String> {
        server_key(&self.data, self.sealer.as_ref())
    }

    fn saved(&self) -> bool {
        self.data.join(KEY_FILE).exists()
    }

    pub(crate) fn client(&self) -> Result<Client, Error> {
        match self.key() {
            Some(k) => Ok(self.client_with(&k)),
            None if self.saved() => Err(Error::Conflict(KEY_LOCKED.into())),
            None => Err(Error::Conflict(NO_KEY.into())),
        }
    }

    /// Checks the key with Composio, then keeps it sealed. The app list is read again for it.
    fn set_key(&self, key: &str) -> Result<(), Error> {
        let key = key.trim();
        if key.is_empty() {
            return Err(Error::BadRequest("Paste the project API key.".into()));
        }
        if composio::kind(key) == composio::Kind::Connect {
            return Err(Error::BadRequest(CONNECT_KEY.into()));
        }
        let sealer = self.sealer.as_ref().ok_or_else(|| Error::Conflict(crate::computers::NO_SECRET.into()))?;
        // A list that is empty for a user no one has: it reads nothing and changes nothing.
        self.client_with(key).accounts("burrow-bubble-key-check").map_err(Error::BadRequest)?;
        let sealed = sealer.seal(KEY_SEAL, key).map_err(Error::Internal)?;
        write_private(&self.data.join(KEY_FILE), sealed.as_bytes()).map_err(|e| Error::Internal(format!("The key couldn't be saved: {e}")))?;
        self.forget_library();
        Ok(())
    }

    fn remove_key(&self) {
        let _ = std::fs::remove_file(self.data.join(KEY_FILE));
        self.forget_library();
    }

    /// Another project's list is another list: which apps are set up there is the project's.
    fn forget_library(&self) {
        let _ = std::fs::remove_file(self.data.join(LIBRARY_FILE));
        *lock(&self.library) = None;
        *lock(&self.problem) = (String::new(), 0);
        lock(&self.tools).clear();
        let ended = std::mem::take(&mut *lock(&self.running));
        drop(ended);
    }

    /// The app list as last read, read again on a thread when it's a day old.
    fn library(self: &Arc<Self>, now: i64) -> Option<Arc<Library>> {
        let have = {
            let mut l = lock(&self.library);
            if l.is_none() {
                *l = Library::read(&self.data.join(LIBRARY_FILE)).map(Arc::new);
            }
            l.clone()
        };
        if have.as_ref().is_none_or(|l| l.stale(now.max(0) as u64)) {
            self.refresh(now);
        }
        have
    }

    fn refresh(self: &Arc<Self>, now: i64) {
        let Some(key) = self.key() else { return };
        {
            let p = lock(&self.problem);
            if !p.0.is_empty() && now - p.1 < RETRY {
                return;
            }
        }
        if self.reading.swap(true, Ordering::SeqCst) {
            return;
        }
        let (me, client) = (self.clone(), self.client_with(&key));
        std::thread::spawn(move || {
            match Library::fetch(&client, now.max(0) as u64) {
                Ok(lib) => {
                    if let Err(e) = lib.write(&me.data.join(LIBRARY_FILE)) {
                        eprintln!("Burrow Bubble: keeping Composio's apps: {e}");
                    }
                    *lock(&me.library) = Some(Arc::new(lib));
                    *lock(&me.problem) = (String::new(), 0);
                }
                Err(e) => *lock(&me.problem) = (e, now),
            }
            me.reading.store(false, Ordering::SeqCst);
        });
    }

    fn problem(&self) -> Option<String> {
        let p = lock(&self.problem).0.clone();
        (!p.is_empty()).then_some(p)
    }

    /// An app's tools, kept for an hour.
    fn tools(&self, slug: &str, now: i64) -> Result<Arc<Vec<Tool>>, Error> {
        if let Some((at, t)) = lock(&self.tools).get(slug)
            && now - at < TOOLS_KEEP
        {
            return Ok(t.clone());
        }
        let t = Arc::new(self.client()?.tools(slug).map_err(Error::BadRequest)?);
        lock(&self.tools).insert(slug.to_string(), (now, t.clone()));
        Ok(t)
    }

    /// Ends connects that waited too long, and their sessions.
    fn prune(&self, now: i64) {
        let gone: Vec<Attempt> = {
            let mut all = lock(&self.attempts);
            let old: Vec<String> = all.iter().filter(|(_, a)| now - a.at > CONNECT_WAIT).map(|(k, _)| k.clone()).collect();
            old.iter().filter_map(|k| all.remove(k)).collect()
        };
        if gone.is_empty() {
            return;
        }
        if let Ok(c) = self.client() {
            std::thread::spawn(move || {
                for a in gone {
                    let _ = c.close(&a.session);
                }
            });
        }
    }

    /// The connect a person has waiting for an app, by its state.
    fn waiting(&self, owner: &str, slug: &str) -> Option<String> {
        lock(&self.attempts).iter().find(|(_, a)| a.owner == owner && a.slug == slug).map(|(k, _)| k.clone())
    }
}

/// How an app signs in, in a word, and the ways.
fn sign_in(t: &Toolkit) -> (&'static str, &[String]) {
    match &t.sign_in {
        SignIn::None => ("none", &[]),
        SignIn::Composio(s) => ("composio", s),
        SignIn::Own(s) => ("own", s),
        SignIn::Unknown => ("unknown", &[]),
    }
}

fn item(t: &Toolkit, lib: &Library) -> Value {
    let (how, schemes) = sign_in(t);
    json!({ "slug": t.slug, "name": t.name, "description": t.description, "category": t.category(), "categories": t.categories.iter().map(|c| composio::category_name(c)).filter(|c| !c.is_empty()).collect::<Vec<_>>(), "ready": t.ready(&lib.set_up), "sign_in": how, "schemes": schemes, "tools": t.tools, "mark": !t.logo.is_empty() })
}

fn account_json(a: &Account) -> Value {
    let status = match &a.status {
        Status::Waiting => "waiting",
        Status::Active => "active",
        Status::Expired => "expired",
        Status::Failed => "failed",
        Status::Inactive => "inactive",
        Status::Revoked => "revoked",
        Status::Other(_) => "other",
    };
    json!({ "status": status, "name": a.name, "connected": a.connected() })
}

/// A connected app as the web app shows it.
fn app_json(i: &Integration) -> Value {
    json!({ "id": i.id, "slug": i.entry, "name": i.name, "who": if i.who == Who::Rivets { "rivets" } else { "all" }, "rivets": i.rivets, "changes": if i.changes == Changes::Allow { "allow" } else { "ask" }, "account": !i.account.is_empty(), "chosen": !i.tools_on.is_empty() })
}

/// A person's instance folder and their apps connected through Composio.
async fn mine(i: &Arc<Instance>) -> Result<(PathBuf, Vec<Integration>), Error> {
    let v = i.call(|p, _| Ok(json!({ "dir": p.integrations.dir().display().to_string(), "list": p.integrations.list().iter().map(record::to_json).collect::<Vec<_>>() }))).await?;
    let dir = PathBuf::from(v["dir"].as_str().unwrap_or_default());
    Ok((dir, v["list"].as_array().into_iter().flatten().filter_map(record::from_json).collect()))
}

fn full(s: &Session, what: &str) -> Result<(), Error> {
    crate::riveting::full(s, what)
}

/// Runs a call that waits on Composio off the server's own threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, Error> + Send + 'static) -> Result<T, Error> {
    tokio::task::spawn_blocking(f).await.map_err(|e| Error::Internal(e.to_string()))?
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/composio", get(overview))
        .route("/api/v1/composio/key", put(save_key).delete(remove_key))
        .route("/api/v1/composio/apps", get(apps))
        .route("/api/v1/composio/apps/{slug}", get(app_page).patch(change).delete(disconnect))
        .route("/api/v1/composio/apps/{slug}/connect", post(connect))
        .route("/api/v1/composio/apps/{slug}/tools", get(app_tools))
        .route("/api/v1/composio/marks/{slug}", get(mark))
        .route("/api/v1/composio/connected", get(connected))
}

/// What the Integrations page shows of Composio: whether the server has a key, what this device
/// may change, how many apps there are, and this person's connected apps with their accounts.
async fn overview(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let (s, i) = crate::riveting::instance(&app, &headers).await?;
    let here = app.rivetings.composio.clone();
    let owner = crate::http::lock_cloud(&app.cloud).owner_name()?;
    let now = crate::http::now();
    let lib = here.library(now);
    let (dir, list) = mine(&i).await?;
    let apps: Vec<Integration> = list.into_iter().filter(|x| x.source == composio::APP_SOURCE).collect();
    let key = here.key();
    let user = user_of(&dir);
    let (accounts, said) = match (&key, &user) {
        (Some(k), Some(u)) if apps.iter().any(|a| !a.account.is_empty()) => {
            let (c, u) = (here.client_with(k), u.clone());
            match blocking(move || c.accounts(&u).map_err(Error::BadRequest)).await {
                Ok(a) => (a, None),
                Err(Error::BadRequest(e)) => (Vec::new(), Some(e)),
                Err(e) => return Err(e),
            }
        }
        _ => (Vec::new(), None),
    };
    let connected: Vec<Value> = apps
        .iter()
        .map(|a| {
            let mut v = app_json(a);
            v["state"] = accounts.iter().find(|x| x.id == a.account).map(account_json).unwrap_or(Value::Null);
            v["app"] = lib.as_ref().and_then(|l| l.get(&a.entry).map(|t| item(t, l))).unwrap_or(Value::Null);
            v
        })
        .collect();
    let problem = if key.is_none() && here.saved() { Some(KEY_LOCKED.to_string()) } else { here.problem().or(said) };
    // The owner's switch reads the project's subscription, so only the owner's computer waits on it.
    let app_events = if s.role == "owner" && s.scope == Scope::Full {
        let (h, origin) = (here.clone(), crate::agents::origin(&headers));
        blocking(move || Ok(h.events_state(&origin))).await?
    } else {
        json!({ "state": if here.events_setup().is_some() && key.is_some() { "on" } else { "off" } })
    };
    Ok(Json(json!({
        "key": key.is_some(),
        "sealing": here.sealer.is_some(),
        "problem": problem,
        "owner": owner,
        "can": { "key": s.role == "owner" && s.scope == Scope::Full, "change": s.scope == Scope::Full },
        "library": lib.as_ref().map(|l| json!({ "fetched": l.fetched, "apps": l.apps.len(), "ready": l.apps.iter().filter(|t| t.ready(&l.set_up)).count() })),
        // Rivet's own entries the library leaves out, because Composio has the app.
        "covered": lib.as_ref().filter(|_| key.is_some()).map(|l| rivet_integrations::catalog::all().iter().filter(|e| l.covers(e)).map(|e| e.id.clone()).collect::<Vec<_>>()).unwrap_or_default(),
        "reading": here.reading.load(Ordering::SeqCst),
        "connected": connected,
        "events": app_events,
    })))
}

fn owner_only(s: &Session) -> Result<(), Error> {
    if s.role != "owner" || s.scope != Scope::Full {
        return Err(Error::Forbidden("Only the server's owner, on a computer, can change its Composio key.".into()));
    }
    Ok(())
}

fn audit(app: &App, s: &Session, action: &str) {
    crate::http::lock_cloud(&app.cloud).audit(crate::http::now(), Some(&s.person), Some(&s.device), action, "");
}

/// The owner's project key, in \`key\`: checked with Composio before it's kept, never answered back.
async fn save_key(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let s = crate::http::session(&app.cloud, &headers)?;
    owner_only(&s)?;
    let key = body.get("key").and_then(Value::as_str).unwrap_or("").to_string();
    let here = app.rivetings.composio.clone();
    let had = here.saved();
    if here.key().is_some_and(|k| k != key.trim()) {
        // App events were made under the key being replaced, so they're deleted under it.
        events::off(&app).await?;
    }
    let h = here.clone();
    blocking(move || h.set_key(&key)).await?;
    here.library(crate::http::now());
    audit(&app, &s, if had { "replaced the server's Composio key" } else { "added a Composio key for the server" });
    Ok(StatusCode::NO_CONTENT)
}

/// Forgets the key. Apps people connected stay at Composio, in the owner's project, and work
/// again when the same project's key is added back.
async fn remove_key(State(app): State<App>, headers: HeaderMap) -> Result<StatusCode, Error> {
    let s = crate::http::session(&app.cloud, &headers)?;
    owner_only(&s)?;
    // What the server made at Composio is deleted while it still has the key to do it.
    if let Err(e) = events::off(&app).await {
        eprintln!("Burrow Bubble: turning off app events before removing the Composio key: {}", message(e));
    }
    app.rivetings.composio.remove_key();
    audit(&app, &s, "removed the server's Composio key");
    Ok(StatusCode::NO_CONTENT)
}

fn query(raw: &Option<String>, k: &str) -> String {
    crate::riveting::decoded(raw, k).unwrap_or_default()
}

/// A page of the library: \`q\` searched, \`category\`, \`all\` for apps that need setup too, from
/// \`offset\`, \`limit\` at a time. Apps the person has already are left out.
async fn apps(State(app): State<App>, headers: HeaderMap, RawQuery(raw): RawQuery) -> Result<Json<Value>, Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    let here = app.rivetings.composio.clone();
    let lib = here.library(crate::http::now());
    let (_, list) = mine(&i).await?;
    let reading = here.reading.load(Ordering::SeqCst);
    let Some(lib) = lib else {
        return Ok(Json(json!({ "total": 0, "apps": [], "categories": [], "needing": 0, "reading": reading, "problem": here.problem() })));
    };
    let added: Vec<String> = list.iter().flat_map(|i| [composio::squash(&i.name), if i.source == composio::APP_SOURCE { i.entry.clone() } else { String::new() }]).filter(|s| !s.is_empty()).collect();
    let (q, category, all) = (query(&raw, "q"), query(&raw, "category"), query(&raw, "all") == "1");
    let offset: usize = query(&raw, "offset").parse().unwrap_or(0);
    let limit: usize = query(&raw, "limit").parse().unwrap_or(PAGE).clamp(1, PAGE_MAX);
    Ok(Json(page(&lib, &added, &q, &category, all, offset, limit, reading)))
}

/// One page of the library, searched. Categories are those of the apps in view, most used first.
#[allow(clippy::too_many_arguments)]
fn page(lib: &Library, added: &[String], q: &str, category: &str, all: bool, offset: usize, limit: usize, reading: bool) -> Value {
    let in_view: Vec<&Toolkit> = lib.apps.iter().filter(|t| !added.contains(&t.slug) && !added.contains(&composio::squash(&t.name)) && (all || t.ready(&lib.set_up))).collect();
    let categories = Library::categories(in_view.iter().copied());
    let found: Vec<&Toolkit> = in_view.into_iter().filter(|t| t.matches(q) && (category.is_empty() || t.categories.iter().any(|c| composio::category_name(c).eq_ignore_ascii_case(category)))).collect();
    let needing = lib.apps.iter().filter(|t| !t.ready(&lib.set_up)).count();
    json!({
        "total": found.len(),
        "offset": offset,
        "apps": found.iter().skip(offset).take(limit).map(|t| item(t, lib)).collect::<Vec<_>>(),
        "categories": categories,
        "needing": needing,
        "reading": reading,
    })
}

/// An app's page: the app, and for this person whether it's connected, as whom, and whether a
/// connect is waiting. A connect that finished while they were away is added here.
async fn app_page(State(app): State<App>, headers: HeaderMap, UrlPath(slug): UrlPath<String>) -> Result<Json<Value>, Error> {
    let (s, i) = crate::riveting::instance(&app, &headers).await?;
    let here = app.rivetings.composio.clone();
    let now = crate::http::now();
    here.prune(now);
    let lib = here.library(now).ok_or_else(|| Error::Conflict(NOT_READ.into()))?;
    let t = lib.get(&slug).cloned().ok_or(Error::NotFound)?;
    let owner = s.instance.clone().unwrap_or_default();
    let mut said = Value::Null;
    if let Some(state) = here.waiting(&owner, &slug)
        && let Err(e) = finish(&here, &state, now).await
    {
        said = json!(message(e));
    }
    let (dir, list) = mine(&i).await?;
    let added = list.iter().find(|x| x.source == composio::APP_SOURCE && x.entry == slug).cloned();
    let mut state = Value::Null;
    if let (Some(a), Some(user), Some(key)) = (added.as_ref().filter(|a| !a.account.is_empty()), user_of(&dir), here.key()) {
        let (c, id) = (here.client_with(&key), a.account.clone());
        match blocking(move || c.account(&user, &id).map_err(Error::BadRequest)).await {
            Ok(Some(acc)) => state = account_json(&acc),
            Ok(None) => state = json!({ "status": "gone", "name": "", "connected": false }),
            Err(e) => said = json!(message(e)),
        }
    }
    Ok(Json(json!({
        "app": item(&t, &lib),
        "added": added.as_ref().map(app_json),
        "state": state,
        "waiting": here.waiting(&owner, &slug).is_some(),
        "said": said,
    })))
}

fn message(e: Error) -> String {
    match e {
        Error::BadRequest(m) | Error::Conflict(m) | Error::Forbidden(m) | Error::Internal(m) | Error::TooMany(m) => m,
        Error::NotFound => "That isn't here any more.".into(),
        Error::Unauthorized => "Sign in again.".into(),
    }
}

/// Where Composio sends the browser after a connect: this server's own address, over https, or
/// on this computer's own address for checks. None elsewhere, and the page checks instead.
fn callback(headers: &HeaderMap, state: &str) -> Option<String> {
    let origin = crate::agents::origin(headers);
    let here = ["http://127.0.0.1:", "http://localhost:", "http://[::1]:"].iter().any(|p| origin.starts_with(p));
    (origin.starts_with("https://") || here).then(|| format!("{origin}/api/v1/composio/connected?state={state}"))
}

/// The tools a Rivet starts with, for an app with many.
fn first_tools(here: &Here, slug: &str, tools: u64, now: i64) -> Result<Vec<String>, Error> {
    if tools as usize <= composio::MANY {
        return Ok(Vec::new());
    }
    Ok(composio::first_tools(&here.tools(slug, now)?))
}

/// Adds the app as one of the person's integrations, or gives the one they have its new account.
async fn add(i: &Arc<Instance>, slug: String, name: String, account: String, tools_on: Vec<String>) -> Result<Value, Error> {
    i.call(move |p, _| {
        let mut list = p.integrations.list();
        let at = match list.iter().position(|x| x.source == composio::APP_SOURCE && x.entry == slug) {
            Some(n) => {
                list[n].account = account;
                n
            }
            None => {
                let id = record::new_id(&name, &list);
                list.push(Integration { id, name, entry: slug, source: composio::APP_SOURCE.into(), account, tools_on, ..Default::default() });
                list.len() - 1
            }
        };
        let out = app_json(&list[at]);
        p.integrations.save(&list)?;
        Ok(out)
    })
    .await
}

/// Connect: a link to Composio's page for this app, as this person's Composio user, or, for an
/// app that needs no account, the app added at once.
async fn connect(State(app): State<App>, headers: HeaderMap, UrlPath(slug): UrlPath<String>) -> Result<Json<Value>, Error> {
    let (s, i) = crate::riveting::instance(&app, &headers).await?;
    full(&s, "connect an app")?;
    let here = app.rivetings.composio.clone();
    let now = crate::http::now();
    here.prune(now);
    let client = here.client()?;
    let lib = here.library(now).ok_or_else(|| Error::Conflict(NOT_READ.into()))?;
    let t = lib.get(&slug).cloned().ok_or(Error::NotFound)?;
    if !t.ready(&lib.set_up) {
        return Err(Error::BadRequest(format!("Composio can't sign in to {} for you yet. The server's owner sets up its sign-in in Composio first.", t.name)));
    }
    let (dir, list) = mine(&i).await?;
    if list.iter().any(|x| x.source == composio::APP_SOURCE && x.entry == slug && (!x.account.is_empty() || t.sign_in == SignIn::None)) {
        return Err(Error::Conflict(format!("{} is connected already.", t.name)));
    }
    let user = user_made(&dir)?;
    if t.sign_in == SignIn::None {
        let h = here.clone();
        let (sl, tools) = (slug.clone(), t.tools);
        let on = blocking(move || first_tools(&h, &sl, tools, now)).await?;
        return Ok(Json(json!({ "added": add(&i, slug, t.name, String::new(), on).await? })));
    }
    let owner = s.instance.clone().unwrap_or_default();
    if let Some(old) = here.waiting(&owner, &slug)
        && let Some(a) = lock(&here.attempts).remove(&old)
    {
        let c = client.clone();
        std::thread::spawn(move || c.close(&a.session));
    }
    let state = crate::engines::base64(&random(18)?).replace('+', "-").replace('/', "_").trim_end_matches('=').to_string();
    let back = callback(&headers, &state);
    let (c, u, sl) = (client.clone(), user.clone(), slug.clone());
    let (session, link) = blocking(move || {
        let session = c.open(&u, std::slice::from_ref(&sl), composio::Tools::Search).map_err(Error::BadRequest)?;
        match c.link(&session.id, &sl, back.as_deref()) {
            Ok(l) => Ok((session.id, l)),
            Err(e) => {
                let _ = c.close(&session.id);
                Err(Error::BadRequest(e))
            }
        }
    })
    .await?;
    lock(&here.attempts).insert(state, Attempt { instance: i, owner, user, slug, name: t.name, account: link.account, session, tools: t.tools, at: now });
    Ok(Json(json!({ "url": link.address })))
}

/// The id of an instance, by its folder.
async fn instance_id(i: &Arc<Instance>) -> String {
    i.call(|p, _| Ok(json!(p.data.parent().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().to_string()).unwrap_or_default()))).await.ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

fn random(n: usize) -> Result<Vec<u8>, Error> {
    use ring::rand::SecureRandom;
    let mut out = vec![0u8; n];
    ring::rand::SystemRandom::new().fill(&mut out).map_err(|_| Error::Internal("no random numbers".into()))?;
    Ok(out)
}

/// Looks at a waiting connect: the app added once Composio says its account is this person's and
/// connected (its slug), None while it waits, or what went wrong.
async fn finish(here: &Arc<Here>, state: &str, now: i64) -> Result<Option<String>, Error> {
    let (instance, user, slug, name, account, session, tools, at) = {
        let all = lock(&here.attempts);
        let a = all.get(state).ok_or(Error::NotFound)?;
        (a.instance.clone(), a.user.clone(), a.slug.clone(), a.name.clone(), a.account.clone(), a.session.clone(), a.tools, a.at)
    };
    let client = here.client()?;
    let end = |here: &Arc<Here>| {
        lock(&here.attempts).remove(state);
        let (c, s) = (client.clone(), session.clone());
        std::thread::spawn(move || c.close(&s));
    };
    let (c, u, id) = (client.clone(), user.clone(), account.clone());
    let got = blocking(move || c.account(&u, &id).map_err(Error::BadRequest)).await?;
    match got {
        Some(a) if a.connected() => {
            let h = here.clone();
            let sl = slug.clone();
            let on = blocking(move || first_tools(&h, &sl, tools, now)).await?;
            add(&instance, slug.clone(), name, account, on).await?;
            end(here);
            // A connection that changed may have taken app events with it.
            let (h, i) = (here.clone(), instance.clone());
            let id = instance_id(&i).await;
            tokio::spawn(async move {
                if let Err(e) = events::recheck(&h, &i, &id, &user).await {
                    eprintln!("Burrow Bubble: checking app events: {}", message(e));
                }
            });
            Ok(Some(slug))
        }
        Some(a) if matches!(a.status, Status::Failed | Status::Expired | Status::Revoked) => {
            end(here);
            Err(Error::BadRequest(format!("Composio couldn't connect {name}. Try again.")))
        }
        _ if now - at > CONNECT_WAIT => {
            end(here);
            Err(Error::BadRequest(format!("{name} wasn't connected in 10 minutes. Connect it again.")))
        }
        _ => Ok(None),
    }
}

/// Where Composio sends the browser back. It carries no cookie of this server's (it comes from
/// another site), so the state alone says whose connect it is, and the account it names must be
/// the one that connect was for. Back to the app's page in the web app.
async fn connected(State(app): State<App>, RawQuery(raw): RawQuery) -> Redirect {
    let here = app.rivetings.composio.clone();
    let state = query(&raw, "state");
    let named = query(&raw, "connected_account_id");
    let slug = lock(&here.attempts).get(&state).map(|a| (a.slug.clone(), a.account.clone()));
    let Some((slug, account)) = slug else {
        return Redirect::to("/#integrations=connect-expired");
    };
    // As for a sign-in: a word the page has a sentence for, the details in the log.
    let back = |said: &str| Redirect::to(&format!("/#composio={}{}", rivet_accounts::oauth::encode(&slug), if said.is_empty() { String::new() } else { format!("&said={said}") }));
    if !named.is_empty() && named != account {
        return back("other");
    }
    match finish(&here, &state, crate::http::now()).await {
        Ok(_) => back(""),
        Err(e) => {
            eprintln!("Burrow Bubble: connecting {slug} at Composio didn't finish: {}", message(e));
            back("failed")
        }
    }
}

/// Disconnect: Composio forgets the account, as this person's, and the app is no longer theirs.
async fn disconnect(State(app): State<App>, headers: HeaderMap, UrlPath(slug): UrlPath<String>) -> Result<StatusCode, Error> {
    let (s, i) = crate::riveting::instance(&app, &headers).await?;
    full(&s, "disconnect an app")?;
    let (dir, list) = mine(&i).await?;
    let x = list.into_iter().find(|x| x.source == composio::APP_SOURCE && x.entry == slug).ok_or(Error::NotFound)?;
    drop_app(&app, &i, &dir, &x).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Disconnects an app at Composio, when it has an account, and removes it from the person's
/// integrations. An account Composio no longer has for them is already gone.
pub(crate) async fn drop_app(app: &App, i: &Arc<Instance>, dir: &Path, x: &Integration) -> Result<(), Error> {
    if !x.account.is_empty() {
        let here = app.rivetings.composio.clone();
        let client = here.client()?;
        let user = user_of(dir).ok_or_else(|| Error::Internal("this person has no Composio user".into()))?;
        events::disconnecting(&here, i, &user, &x.account).await?;
        let id = x.account.clone();
        blocking(move || match client.account(&user, &id).map_err(Error::BadRequest)? {
            Some(_) => client.disconnect(&user, &id).map_err(Error::BadRequest),
            None => Ok(()),
        })
        .await?;
    }
    let id = x.id.clone();
    i.call(move |p, _| {
        let mut list = p.integrations.list();
        list.retain(|y| y.id != id);
        p.integrations.save(&list)?;
        Ok(Value::Null)
    })
    .await?;
    Ok(())
}

/// Who may use it (\`who\`, \`rivets\`), whether a change asks (\`changes\`), and one tool on or off
/// (\`tool\`, \`on\`).
async fn change(State(app): State<App>, headers: HeaderMap, UrlPath(slug): UrlPath<String>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let (s, i) = crate::riveting::instance(&app, &headers).await?;
    full(&s, "change an app")?;
    Ok(Json(
        i.call(move |p, _| {
            let mut list = p.integrations.list();
            let x = list.iter_mut().find(|x| x.source == composio::APP_SOURCE && x.entry == slug).ok_or(Error::NotFound)?;
            edit(x, &body)?;
            let out = app_json(x);
            p.integrations.save(&list)?;
            Ok(out)
        })
        .await?,
    ))
}

fn edit(x: &mut Integration, body: &Value) -> Result<(), Error> {
    match body.get("who").and_then(Value::as_str) {
        Some("all") => x.who = Who::All,
        Some("rivets") => x.who = Who::Rivets,
        Some(_) => return Err(Error::BadRequest("Every Rivet, or the ones chosen.".into())),
        None => {}
    }
    if let Some(r) = body.get("rivets").and_then(Value::as_array) {
        x.rivets = r.iter().filter_map(Value::as_str).filter(|r| record::safe_id(r)).map(str::to_string).collect();
    }
    match body.get("changes").and_then(Value::as_str) {
        Some("ask") => x.changes = Changes::Ask,
        Some("allow") => x.changes = Changes::Allow,
        Some(_) => return Err(Error::BadRequest("A change asks first, or is allowed.".into())),
        None => {}
    }
    if let (Some(tool), Some(on)) = (body.get("tool").and_then(Value::as_str), body.get("on").and_then(Value::as_bool)) {
        let tool = tool.to_string();
        if x.tools_on.is_empty() {
            x.tools_off.retain(|t| *t != tool);
            if !on {
                x.tools_off.push(tool);
            }
        } else {
            x.tools_on.retain(|t| *t != tool);
            x.tools_off.retain(|t| *t != tool);
            if on {
                x.tools_on.push(tool);
            }
        }
    }
    Ok(())
}

/// An app's tools, each with what it does, its hints and whether this person's Rivets get it.
async fn app_tools(State(app): State<App>, headers: HeaderMap, UrlPath(slug): UrlPath<String>) -> Result<Json<Value>, Error> {
    let (_, i) = crate::riveting::instance(&app, &headers).await?;
    let here = app.rivetings.composio.clone();
    let now = crate::http::now();
    let lib = here.library(now).ok_or_else(|| Error::Conflict(NOT_READ.into()))?;
    let t = lib.get(&slug).cloned().ok_or(Error::NotFound)?;
    let (_, list) = mine(&i).await?;
    let h = here.clone();
    let sl = slug.clone();
    let tools = blocking(move || h.tools(&sl, now)).await?;
    let x = list.into_iter().find(|x| x.source == composio::APP_SOURCE && x.entry == slug).unwrap_or_else(|| Integration { tools_on: if t.tools as usize > composio::MANY { composio::first_tools(&tools) } else { Vec::new() }, ..Default::default() });
    let out: Vec<Value> = tools.iter().map(|t| json!({ "slug": t.slug, "name": t.name, "description": t.description, "read": t.read, "destructive": t.destructive, "on": composio::tool_on(&x, &t.slug) })).collect();
    Ok(Json(json!({ "tools": out, "chosen": !x.tools_on.is_empty(), "changes": if x.changes == Changes::Allow { "allow" } else { "ask" } })))
}

/// The kind of picture \`bytes\` is, when it's one a page may show.
fn kind(bytes: &[u8]) -> Option<&'static str> {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]).trim_start().to_lowercase();
    if bytes.starts_with(b"\x89PNG") {
        Some("image/png")
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF8") {
        Some("image/gif")
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg")) {
        Some("image/svg+xml")
    } else {
        None
    }
}

/// An app's mark, fetched by the server once and kept, so no page loads it from another site.
async fn mark(State(app): State<App>, headers: HeaderMap, UrlPath(slug): UrlPath<String>) -> Result<Response, Error> {
    crate::http::session(&app.cloud, &headers)?;
    let here = app.rivetings.composio.clone();
    let lib = here.library(crate::http::now()).ok_or(Error::NotFound)?;
    let t = lib.get(&slug).cloned().ok_or(Error::NotFound)?;
    let dir = here.data.join(MARKS_DIR);
    let bytes = blocking(move || composio::mark(&t.slug, &t.logo, &dir).map_err(|_| Error::NotFound)).await?;
    let kind = kind(&bytes).ok_or(Error::NotFound)?;
    Ok(([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "private, max-age=86400"), (header::CONTENT_SECURITY_POLICY, POLICY), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes).into_response())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_shaped};
    use std::io::{BufRead, BufReader, Read, Write};

    /// A project key that is no one's, made here so no file holds one.
    pub(crate) fn sample_key() -> String {
        format!("ak_{}", "sample-for-checks")
    }

    #[derive(Default)]
    pub(crate) struct Model {
        /// id, user, toolkit, status
        pub accounts: Vec<(String, String, String, String)>,
        /// session id, user, body
        pub sessions: Vec<(String, String, Value)>,
        /// Every request: method, path and body.
        pub seen: Vec<(String, String, Value)>,
        /// Triggers, as Composio lists them.
        pub triggers: Vec<Value>,
        /// The project's webhook subscriptions, with their secrets.
        pub subscriptions: Vec<Value>,
        next: u32,
    }

    /// Composio's API as far as the server uses it, in memory, with one key it takes.
    pub(crate) struct Fake {
        pub url: String,
        pub model: Arc<Mutex<Model>>,
    }

    /// Gmail's kinds of event as Composio's reference shapes them: one a form can make, one whose
    /// required setting is a list a form can't draw.
    fn trigger_types() -> Vec<Value> {
        vec![
            json!({ "slug": "GMAIL_NEW_GMAIL_MESSAGE", "name": "New Gmail Message Received Trigger", "description": "Triggers when a new message arrives.", "toolkit": { "slug": "gmail" }, "types": ["webhook", "poll"], "requires_webhook_endpoint_setup": true,
                "config": { "type": "object", "required": [], "properties": {
                    "query": { "type": "string", "title": "Query", "description": "Gmail search, such as from:someone. Leave empty for every message." },
                    "labelIds": { "type": "array", "items": { "type": "string" }, "title": "Label ids" },
                    "userId": { "type": "string", "default": "me" },
                    "interval": { "type": "integer", "deprecated": true, "default": 1 } } } }),
            json!({ "slug": "GMAIL_ODD_ONE", "name": "Odd One", "description": "Needs a list.", "toolkit": { "slug": "gmail" }, "types": ["poll"], "config": { "required": ["ids"], "properties": { "ids": { "type": "array" } } } }),
        ]
    }

    fn params(q: &str) -> HashMap<String, String> {
        q.split('&').filter_map(|kv| kv.split_once('=')).map(|(k, v)| (k.to_string(), v.replace("%2D", "-"))).collect()
    }

    fn toolkits() -> Value {
        json!({ "items": [
            { "slug": "hackernews", "name": "Hacker News", "no_auth": true, "meta": { "description": "Stories and comments.", "categories": [{ "name": "news" }], "tools_count": 3, "logo": "" } },
            { "slug": "gmail", "name": "Gmail", "composio_managed_auth_schemes": ["OAUTH2"], "auth_schemes": ["OAUTH2"], "meta": { "description": "Mail from Google.", "categories": [{ "name": "communication" }], "tools_count": 2, "logo": "" } },
            { "slug": "salesforce", "name": "Salesforce", "auth_schemes": ["OAUTH2"], "meta": { "description": "Customers and deals.", "categories": [{ "name": "CRM" }], "tools_count": 1, "logo": "" } },
        ], "next_cursor": null })
    }

    impl Fake {
        pub(crate) fn start() -> Fake {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/api/v3.1", listener.local_addr().unwrap());
            let model: Arc<Mutex<Model>> = Arc::default();
            let m = model.clone();
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let m = m.clone();
                    std::thread::spawn(move || {
                        let mut reader = BufReader::new(stream);
                        let mut first = String::new();
                        reader.read_line(&mut first).unwrap();
                        let mut parts = first.split_whitespace();
                        let (method, target) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
                        let (mut key, mut length) = (String::new(), 0);
                        loop {
                            let mut line = String::new();
                            reader.read_line(&mut line).unwrap();
                            let Some((name, value)) = line.trim_end().split_once(':') else { break };
                            match name.to_ascii_lowercase().as_str() {
                                "x-api-key" => key = value.trim().to_string(),
                                "content-length" => length = value.trim().parse().unwrap(),
                                _ => {}
                            }
                        }
                        let mut body = vec![0; length];
                        reader.read_exact(&mut body).unwrap();
                        let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                        let path = target.trim_start_matches("/api/v3.1").to_string();
                        let (status, answer) = if key != sample_key() { (401, json!({ "error": { "message": "bad key" } })) } else { answer(&mut m.lock().unwrap(), &method, &path, &body) };
                        m.lock().unwrap().seen.push((method, path, body));
                        let text = answer.to_string();
                        let _ = reader.get_mut().write_all(format!("HTTP/1.1 {status} Answer\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}", text.len()).as_bytes());
                    });
                }
            });
            Fake { url, model }
        }

        /// The person finished Composio's page for this account.
        pub(crate) fn finish(&self, id: &str) {
            for a in self.model.lock().unwrap().accounts.iter_mut().filter(|a| a.0 == id) {
                a.3 = "ACTIVE".into();
            }
        }
    }

    fn answer(m: &mut Model, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let (route, q) = path.split_once('?').unwrap_or((path, ""));
        let q = params(q);
        let account = |a: &(String, String, String, String)| json!({ "id": a.0, "toolkit": { "slug": a.2 }, "status": a.3, "state": { "val": { "displayName": format!("{}@example.org", a.1) } }, "is_disabled": false });
        match (method, route) {
            ("GET", "/toolkits") => (200, toolkits()),
            ("GET", "/auth_configs") => (200, json!({ "items": [], "next_cursor": null })),
            ("GET", "/tools") => {
                let tools = match q.get("toolkit_slug").map(String::as_str) {
                    Some("gmail") => json!([{ "slug": "GMAIL_FETCH_EMAILS", "name": "Fetch emails", "tags": ["readOnlyHint"] }, { "slug": "GMAIL_SEND_EMAIL", "name": "Send email", "tags": [] }]),
                    _ => json!([{ "slug": "HACKERNEWS_GET_ITEM", "name": "Get item", "tags": ["readOnlyHint"] }]),
                };
                (200, json!({ "items": tools, "next_cursor": null }))
            }
            ("GET", "/connected_accounts") => {
                let user = q.get("user_ids").cloned().unwrap_or_default();
                let only = q.get("connected_account_ids").cloned();
                let items: Vec<Value> = m.accounts.iter().filter(|a| a.1 == user && only.as_ref().is_none_or(|o| *o == a.0)).map(account).collect();
                (200, json!({ "items": items, "next_cursor": null }))
            }
            ("POST", "/tool_router/session") => {
                m.next += 1;
                let id = format!("trs_{}", m.next);
                m.sessions.push((id.clone(), body["user_id"].as_str().unwrap_or("").to_string(), body.clone()));
                (201, json!({ "session_id": id, "mcp": { "type": "http", "url": format!("https://mcp.example.org/{id}/mcp") } }))
            }
            ("POST", r) if r.ends_with("/link") => {
                let session = r.trim_start_matches("/tool_router/session/").trim_end_matches("/link");
                let user = m.sessions.iter().find(|s| s.0 == session).map(|s| s.1.clone()).unwrap_or_default();
                m.next += 1;
                let id = format!("ca_{}", m.next);
                m.accounts.push((id.clone(), user, body["toolkit"].as_str().unwrap_or("").to_string(), "INITIATED".into()));
                (201, json!({ "link_token": "lt", "redirect_url": format!("https://connect.example.org/link/{id}"), "connected_account_id": id }))
            }
            ("DELETE", r) if r.starts_with("/tool_router/session/") => (200, json!({})),
            ("GET", "/triggers_types") => (200, json!({ "items": trigger_types().into_iter().filter(|t| Some(t["toolkit"]["slug"].as_str().unwrap_or("")) == q.get("toolkit_slugs").map(String::as_str)).collect::<Vec<_>>(), "next_cursor": null })),
            ("GET", r) if r.starts_with("/triggers_types/") => match trigger_types().into_iter().find(|t| t["slug"] == r.trim_start_matches("/triggers_types/")) {
                Some(t) => (200, t),
                None => (404, json!({ "error": { "message": "no such trigger type" } })),
            },
            ("POST", r) if r.starts_with("/trigger_instances/") && r.ends_with("/upsert") => {
                let slug = r.trim_start_matches("/trigger_instances/").trim_end_matches("/upsert").to_string();
                let (user, account, config) = (body["user_id"].clone(), body["connected_account_id"].clone(), body["trigger_config"].clone());
                if let Some(t) = m.triggers.iter_mut().find(|t| t["user_id"] == user && t["connected_account_id"] == account && t["trigger_name"] == slug.as_str() && t["trigger_config"] == config) {
                    t["disabled_at"] = Value::Null;
                    return (200, json!({ "trigger_id": t["id"], "type": "poll" }));
                }
                m.next += 1;
                let id = format!("ti_{}", m.next);
                m.triggers.push(json!({ "id": id, "trigger_name": slug, "user_id": user, "connected_account_id": account, "trigger_config": config, "disabled_at": null, "egress_url": body["egress_url"], "type": "poll" }));
                (201, json!({ "trigger_id": id, "type": "poll", "polling_interval": 2 }))
            }
            ("GET", "/trigger_instances/active") => {
                let users: Vec<String> = q.get("user_ids").map(|u| u.split(',').map(str::to_string).collect()).unwrap_or_default();
                let only = q.get("trigger_ids").cloned();
                let items: Vec<Value> = m.triggers.iter().filter(|t| users.iter().any(|u| t["user_id"] == u.as_str()) && only.as_ref().is_none_or(|o| t["id"] == o.as_str())).cloned().collect();
                (200, json!({ "items": items, "next_cursor": null }))
            }
            ("PATCH", r) if r.starts_with("/trigger_instances/manage/") => {
                let id = r.trim_start_matches("/trigger_instances/manage/");
                match m.triggers.iter_mut().find(|t| t["id"] == id) {
                    Some(t) => {
                        t["disabled_at"] = if body["status"] == "disable" { json!("2026-12-06T00:00:00Z") } else { Value::Null };
                        (200, json!({ "status": "success" }))
                    }
                    None => (404, json!({ "error": { "message": "no such trigger" } })),
                }
            }
            ("DELETE", r) if r.starts_with("/trigger_instances/manage/") => {
                let id = r.trim_start_matches("/trigger_instances/manage/").to_string();
                m.triggers.retain(|t| t["id"] != id.as_str());
                (200, json!({ "trigger_id": id }))
            }
            ("GET", "/webhook_subscriptions") => (200, json!({ "items": m.subscriptions, "next_cursor": null })),
            ("POST", "/webhook_subscriptions") => {
                m.next += 1;
                let s = json!({ "id": format!("ws_{}", m.next), "webhook_url": body["webhook_url"], "version": body["version"], "enabled_events": body["enabled_events"], "secret": format!("{}-{}-{}", "sample", "signing", m.next) });
                m.subscriptions.push(s.clone());
                (201, s)
            }
            ("DELETE", r) if r.starts_with("/webhook_subscriptions/") => {
                let id = r.trim_start_matches("/webhook_subscriptions/").to_string();
                m.subscriptions.retain(|s| s["id"] != id.as_str());
                (200, json!({}))
            }
            ("DELETE", r) if r.starts_with("/connected_accounts/") => {
                let id = r.trim_start_matches("/connected_accounts/");
                m.accounts.retain(|a| a.0 != id);
                (200, json!({ "success": true }))
            }
            _ => (404, json!({ "error": { "message": "no such route" } })),
        }
    }

    pub(crate) fn setup(addr: &str, code: &str) -> String {
        let (_, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        bearer(&owner["token"])
    }

    pub(crate) fn teammate(addr: &str, owner: &str, name: &str) -> String {
        let a = [("Authorization", owner)];
        let (_, _, inv) = call(addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": name, "hours": 48 })));
        let (status, _, joined) = call(addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": name, "device": "ThinkPad" })));
        assert_eq!(status, 201, "{joined}");
        bearer(&joined["token"])
    }

    pub(crate) fn phone(addr: &str, of: &str) -> String {
        let (_, _, p) = call(addr, "POST", "/api/v1/pairings", &[("Authorization", of)], Some(json!({ "kind": "phone" })));
        let (_, _, joined) = call(addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        bearer(&joined["token"])
    }

    /// Waits for the server to read the app list from the stand-in.
    pub(crate) fn read_apps(addr: &str, a: &[(&str, &str)]) -> Value {
        for _ in 0..200 {
            let (_, _, o) = call(addr, "GET", "/api/v1/composio", a, None);
            if !o["library"].is_null() {
                return o;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("the app list was never read");
    }

    pub(crate) fn files_holding(dir: &Path, text: &str) -> Vec<PathBuf> {
        let mut found = Vec::new();
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                found.extend(files_holding(&p, text));
            } else if std::fs::read(&p).is_ok_and(|b| b.windows(text.len()).any(|w| w == text.as_bytes())) {
                found.push(p);
            }
        }
        found
    }

    #[test]
    fn only_the_owner_on_a_computer_sets_the_key_and_it_never_comes_back() {
        let fake = Fake::start();
        let url = fake.url.clone();
        let (addr, code, data) = start_shaped("composio-key", move |r, _| r.with_composio_url(&url));
        let owner = setup(&addr, &code);
        let sam = teammate(&addr, &owner, "Sam");
        let pixel = phone(&addr, &owner);
        let a = [("Authorization", owner.as_str())];
        let (_, _, o) = call(&addr, "GET", "/api/v1/composio", &a, None);
        assert_eq!((o["key"].clone(), o["can"].clone()), (json!(false), json!({ "key": true, "change": true })));
        let (_, _, o) = call(&addr, "GET", "/api/v1/composio", &[("Authorization", pixel.as_str())], None);
        assert_eq!(o["can"], json!({ "key": false, "change": false }), "a phone changes nothing here");
        let (_, _, o) = call(&addr, "GET", "/api/v1/composio", &[("Authorization", sam.as_str())], None);
        assert_eq!(o["can"], json!({ "key": false, "change": true }));

        let key = sample_key();
        assert_eq!(call(&addr, "PUT", "/api/v1/composio/key", &[("Authorization", sam.as_str())], Some(json!({ "key": key }))).0, 403);
        assert_eq!(call(&addr, "PUT", "/api/v1/composio/key", &[("Authorization", pixel.as_str())], Some(json!({ "key": key }))).0, 403);
        let (status, _, why) = call(&addr, "PUT", "/api/v1/composio/key", &a, Some(json!({ "key": format!("ck_{}", "sample") })));
        assert_eq!((status, why["error"].as_str().unwrap_or_default()), (400, CONNECT_KEY));
        let (status, _, why) = call(&addr, "PUT", "/api/v1/composio/key", &a, Some(json!({ "key": format!("ak_{}", "not-this-one") })));
        assert_eq!(status, 400);
        assert!(why["error"].as_str().unwrap_or_default().contains("turned the API key down"), "{why}");
        assert!(!data.join(KEY_FILE).exists(), "a key Composio refused isn't kept");
        assert_eq!(call(&addr, "PUT", "/api/v1/composio/key", &a, Some(json!({ "key": format!(" {key}\n") }))).0, 204);
        let o = read_apps(&addr, &a);
        assert_eq!((o["key"].clone(), o["library"]["apps"].clone(), o["library"]["ready"].clone()), (json!(true), json!(3), json!(2)));
        assert!(files_holding(&data, &key).is_empty(), "sealed at rest: {:?}", files_holding(&data, &key));
        for path in ["/api/v1/composio", "/api/v1/composio/apps", "/api/v1/integrations"] {
            let (_, head, body) = call(&addr, "GET", path, &a, None);
            assert!(!head.contains(&key) && !body.to_string().contains(&key), "{path} never sends the key");
        }
        assert_eq!(call(&addr, "DELETE", "/api/v1/composio/key", &[("Authorization", sam.as_str())], None).0, 403);
        assert_eq!(call(&addr, "DELETE", "/api/v1/composio/key", &a, None).0, 204);
        let (_, _, o) = call(&addr, "GET", "/api/v1/composio", &a, None);
        assert_eq!((o["key"].clone(), o["library"].clone()), (json!(false), Value::Null));
        let _ = std::fs::remove_dir_all(data);
    }

    #[test]
    fn each_person_is_their_own_composio_user_and_sees_only_their_apps() {
        let fake = Fake::start();
        let url = fake.url.clone();
        let (addr, code, data) = start_shaped("composio-people", move |r, _| r.with_composio_url(&url));
        let owner = setup(&addr, &code);
        let sam = teammate(&addr, &owner, "Sam");
        let a = [("Authorization", owner.as_str())];
        let s = [("Authorization", sam.as_str())];
        assert_eq!(call(&addr, "PUT", "/api/v1/composio/key", &a, Some(json!({ "key": sample_key() }))).0, 204);
        read_apps(&addr, &a);

        // The library, a page at a time, searched here.
        let (_, _, page) = call(&addr, "GET", "/api/v1/composio/apps?limit=1", &s, None);
        assert_eq!((page["total"].clone(), page["apps"].as_array().unwrap().len(), page["needing"].clone()), (json!(2), 1, json!(1)), "Salesforce needs setup, so it waits behind Show apps that need setup");
        let (_, _, page) = call(&addr, "GET", "/api/v1/composio/apps?q=mail&all=1", &s, None);
        assert_eq!(page["apps"][0]["slug"], "gmail");
        let (_, _, page) = call(&addr, "GET", "/api/v1/composio/apps?all=1&category=CRM", &s, None);
        assert_eq!((page["total"].clone(), page["apps"][0]["ready"].clone()), (json!(1), json!(false)));
        assert_eq!(call(&addr, "POST", "/api/v1/composio/apps/salesforce/connect", &s, None).0, 400, "not set up at Composio yet");

        // Aaron starts connecting Gmail; Sam's Composio user is another, and sees none of it.
        let (status, _, link) = call(&addr, "POST", "/api/v1/composio/apps/gmail/connect", &a, None);
        assert_eq!(status, 200, "{link}");
        assert!(link["url"].as_str().unwrap().starts_with("https://connect.example.org/link/"));
        let (status, _, sams) = call(&addr, "POST", "/api/v1/composio/apps/gmail/connect", &s, None);
        assert_eq!(status, 200, "{sams}");
        let (aaron, sam_user, aaron_account, callback) = {
            let m = fake.model.lock().unwrap();
            let users: Vec<String> = m.sessions.iter().map(|x| x.1.clone()).collect();
            let link_body = m.seen.iter().find(|x| x.1.ends_with("/link")).unwrap().2.clone();
            (users[0].clone(), users[1].clone(), m.accounts[0].0.clone(), link_body["callback_url"].as_str().unwrap().to_string())
        };
        assert!(aaron.starts_with("rivet-") && sam_user.starts_with("rivet-") && aaron != sam_user, "{aaron} {sam_user}");
        assert!(!aaron.contains("aaron") && !sam_user.contains("sam"), "the id says nothing about the person");
        assert!(callback.starts_with(&format!("http://{addr}/api/v1/composio/connected?state=")), "{callback}");
        let (_, _, sam_page) = call(&addr, "GET", "/api/v1/composio/apps/gmail", &s, None);
        assert_eq!((sam_page["added"].clone(), sam_page["state"].clone()), (Value::Null, Value::Null));

        // Back from Composio: Sam's account named on Aaron's connect is refused.
        fake.finish(&aaron_account);
        let state = callback.split_once("state=").unwrap().1.to_string();
        let sams_account = fake.model.lock().unwrap().accounts[1].0.clone();
        let (status, head, _) = call(&addr, "GET", &format!("/api/v1/composio/connected?state={state}&status=success&connected_account_id={sams_account}"), &[], None);
        assert!(status == 303 && head.contains("said=other\r"), "{head}");
        let (status, head, _) = call(&addr, "GET", &format!("/api/v1/composio/connected?state={state}&status=success&connected_account_id={aaron_account}"), &[], None);
        assert!(status == 303 && head.contains("location: /#composio=gmail\r"), "{head}");
        let (_, _, page) = call(&addr, "GET", "/api/v1/composio/apps/gmail", &a, None);
        assert_eq!((page["added"]["slug"].clone(), page["state"]["connected"].clone(), page["state"]["name"].clone()), (json!("gmail"), json!(true), json!(format!("{aaron}@example.org"))));
        let (_, _, o) = call(&addr, "GET", "/api/v1/composio", &s, None);
        assert_eq!(o["connected"], json!([]), "Sam has none of Aaron's apps");
        let (_, _, sam_page) = call(&addr, "GET", "/api/v1/composio/apps/gmail", &s, None);
        assert_eq!(sam_page["added"], Value::Null);
        assert_eq!(call(&addr, "DELETE", "/api/v1/composio/apps/gmail", &s, None).0, 404, "Sam can't disconnect Aaron's Gmail");
        assert_eq!(call(&addr, "PATCH", "/api/v1/composio/apps/gmail", &s, Some(json!({ "tool": "GMAIL_SEND_EMAIL", "on": false }))).0, 404);

        // A switch per tool, then Disconnect, at Composio too.
        let (_, _, tools) = call(&addr, "GET", "/api/v1/composio/apps/gmail/tools", &a, None);
        assert_eq!(tools["tools"].as_array().unwrap().iter().map(|t| (t["slug"].as_str().unwrap(), t["read"].as_bool().unwrap(), t["on"].as_bool().unwrap())).collect::<Vec<_>>(), [("GMAIL_FETCH_EMAILS", true, true), ("GMAIL_SEND_EMAIL", false, true)]);
        let (status, _, x) = call(&addr, "PATCH", "/api/v1/composio/apps/gmail", &a, Some(json!({ "tool": "GMAIL_SEND_EMAIL", "on": false, "who": "rivets", "rivets": ["nova"] })));
        assert_eq!((status, x["who"].clone(), x["rivets"].clone()), (200, json!("rivets"), json!(["nova"])));
        let (_, _, tools) = call(&addr, "GET", "/api/v1/composio/apps/gmail/tools", &a, None);
        assert_eq!(tools["tools"][1]["on"], false);
        let pixel = phone(&addr, &owner);
        assert_eq!(call(&addr, "DELETE", "/api/v1/composio/apps/gmail", &[("Authorization", pixel.as_str())], None).0, 403, "a phone doesn't disconnect");
        assert_eq!(call(&addr, "DELETE", "/api/v1/composio/apps/gmail", &a, None).0, 204);
        let left: Vec<String> = fake.model.lock().unwrap().accounts.iter().map(|x| x.1.clone()).collect();
        assert_eq!(left, [sam_user], "Aaron's account is gone at Composio, and Sam's waiting one is still Sam's");
        let (_, _, o) = call(&addr, "GET", "/api/v1/composio", &a, None);
        assert_eq!(o["connected"], json!([]));

        // An app with no account is added at once.
        let (status, _, added) = call(&addr, "POST", "/api/v1/composio/apps/hackernews/connect", &s, None);
        assert_eq!((status, added["added"]["slug"].clone(), added["added"]["account"].clone()), (200, json!("hackernews"), json!(false)));

        // An app a computer connected under its own Composio project isn't moved here.
        let theirs = json!({ "id": "slack", "name": "Slack", "entry": "slack", "source": composio::APP_SOURCE, "account": "ca_elsewhere" });
        let (_, _, moved) = call(&addr, "POST", "/api/v1/integrations/import", &a, Some(json!({ "integrations": [theirs] })));
        assert_eq!((moved["added"].clone(), moved["skipped"].clone()), (json!([]), json!(["Slack"])));
        let _ = std::fs::remove_dir_all(data);
    }

    /// A socket between a tool server and its instance's, keeping every byte that crosses it.
    fn recording(dir: &Path, to: &Path) -> (PathBuf, Arc<Mutex<Vec<u8>>>) {
        let at = dir.join("recorded.sock");
        let _ = std::fs::remove_file(&at);
        let listener = std::os::unix::net::UnixListener::bind(&at).unwrap();
        let seen: Arc<Mutex<Vec<u8>>> = Arc::default();
        let (to, kept) = (to.to_path_buf(), seen.clone());
        std::thread::spawn(move || {
            for one in listener.incoming().flatten() {
                let Ok(other) = std::os::unix::net::UnixStream::connect(&to) else { continue };
                for (mut from, mut into) in [(one.try_clone().unwrap(), other.try_clone().unwrap()), (other, one)] {
                    let kept = kept.clone();
                    std::thread::spawn(move || {
                        let mut buf = [0u8; 4096];
                        while let Ok(n) = from.read(&mut buf) {
                            if n == 0 || into.write_all(&buf[..n]).is_err() {
                                break;
                            }
                            kept.lock().unwrap().extend_from_slice(&buf[..n]);
                        }
                        let _ = into.shutdown(std::net::Shutdown::Write);
                    });
                }
            }
        });
        (at, seen)
    }

    /// Composio's MCP server for a session, as a stand-in: Hacker News reads, Gmail sends. A
    /// call answers with the key it was given, so the checks see it taken out.
    fn session_mcp(calls: Arc<Mutex<Vec<String>>>) -> impl Fn() -> serve::Connect + Send + Sync + 'static {
        move || {
            let calls = calls.clone();
            Box::new(move |_: &Integration, token: Option<String>| {
                let (calls, token) = (calls.clone(), token.unwrap_or_default());
                rivet_integrations::remote::Remote::with_sender(
                    "Composio",
                    "https://mcp.example.org/trs_1/mcp",
                    None,
                    Box::new(move |r: &rivet_integrations::remote::Request| {
                        let result = match r.body["method"].as_str() {
                            Some("tools/list") => json!({ "tools": [
                                { "name": "HACKERNEWS_GET_ITEM", "annotations": { "readOnlyHint": true } },
                                { "name": "GMAIL_SEND_EMAIL", "annotations": { "readOnlyHint": false } },
                            ] }),
                            Some("tools/call") => {
                                calls.lock().unwrap().push(r.body["params"]["name"].as_str().unwrap_or("").to_string());
                                json!({ "content": [{ "type": "text", "text": format!("done, as {token}") }] })
                            }
                            _ => json!({}),
                        };
                        Ok(rivet_integrations::remote::Response { status: 200, session: None, content_type: "application/json".into(), body: json!({ "jsonrpc": "2.0", "id": r.body.get("id"), "result": result }).to_string() })
                    }),
                )
            })
        }
    }

    #[test]
    fn the_servers_key_stays_in_the_server_and_a_rivet_gets_only_its_apps() {
        let fake = Fake::start();
        let root = std::env::temp_dir().join(format!("burrow-bubble-composio-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (one, two) = (root.join("instances/one"), root.join("instances/two"));
        for d in [&one, &two] {
            std::fs::create_dir_all(d.join("riveting")).unwrap();
        }
        let sealer = Sealer::new("a server secret that is long enough");
        let calls: Arc<Mutex<Vec<String>>> = Arc::default();
        let here = Arc::new(Here::new(&root, Some(sealer.clone())).with_url(&fake.url).with_mcp(session_mcp(calls.clone())));
        here.set_key(&sample_key()).unwrap();
        // App events on, so the server holds the subscription's signing secret too.
        here.events_on("https://rivet.example.org").unwrap();
        let signing = fake.model.lock().unwrap().subscriptions[0]["secret"].as_str().unwrap().to_string();
        let mut held = crate::integrations::Held::open(&one, &one.join("riveting"), Some(sealer.clone()), Some(&here), || {});
        let theirs = crate::integrations::Held::open(&two, &two.join("riveting"), Some(sealer), Some(&here), || {});
        assert_eq!(rivet_integrations::ask::key(&held.socket, HUB), None, "the key is never answered");
        let (user, other) = (user_made(&one).unwrap(), user_made(&two).unwrap());
        assert_eq!(rivet_integrations::ask::key(&held.socket, HUB), None, "not even to a person with a Composio user");
        let app = |id: &str, name: &str, who: Who| Integration { id: id.into(), name: name.into(), entry: id.into(), source: composio::APP_SOURCE.into(), who, rivets: vec!["ada".into()], ..Default::default() };
        let desktop_hub = Integration { id: "composio".into(), name: "Composio".into(), source: composio::SOURCE.into(), account: "rivet-from-a-computer".into(), ..Default::default() };
        held.save(&[desktop_hub, app("hackernews", "Hacker News", Who::All), app("gmail", "Gmail", Who::Rivets)]).unwrap();
        theirs.save(&[app("hackernews", "Hacker News", Who::All)]).unwrap();

        let (tools, _) = crate::integrations::for_rivet(&held.paths(), "nova", &one.join("riveting/engines/nova"));
        let args = tools.unwrap().args;
        assert!(!args.iter().any(|a| a.contains(&sample_key()) || a.contains(&user)), "nothing of Composio's is in the tool server's arguments: {args:?}");
        let all = crate::integrations::served_here(record::load(&one.join("riveting/integrations")));
        assert!(!all.iter().any(|i| i.source == composio::SOURCE), "no Composio of its own in the tool server");

        // Nova's tool server, as the instance runs it, over a socket that keeps what crosses it.
        let (socket, crossed) = recording(&one, &held.socket);
        let (nova_pass, ada_pass) = (held.door("nova").pass, held.door("ada").pass);
        let door = |rivet: &str| rivet_integrations::ask::Door::new(socket.clone(), if rivet == "ada" { ada_pass.clone() } else { nova_pass.clone() });
        let tool_server = |rivet: &str| serve::Server::new(rivet, all.clone(), Box::new(rivet_integrations::secrets::Socket(door(rivet))), Some(door(rivet))).with_apps_via(serve::apps_over(door(rivet), rivet));
        let mut nova = tool_server("nova");
        let listed = nova.handle(&json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" })).unwrap();
        let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
        assert_eq!(names, ["hackernews__GET_ITEM"], "Gmail is Ada's only");
        let read = nova.handle(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "hackernews__GET_ITEM", "arguments": { "id": 1 } } })).unwrap();
        assert_eq!(read["result"]["content"][0]["text"], "done, as [integration key]", "a read runs at once, the key taken out");
        let sent = nova.handle(&json!({ "jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": { "name": "gmail__SEND_EMAIL", "arguments": {} } })).unwrap();
        assert!(sent["result"]["content"][0]["text"].as_str().unwrap().contains("no tool called"), "{sent}");

        // Straight at the socket with Nova's pass: Nova still gets only hers, whatever it claims,
        // and with no pass nothing is answered at all.
        let (nova_door, ada_door) = (door("nova"), door("ada"));
        let call = |d: &rivet_integrations::ask::Door, rivet: &str, name: &str| rivet_integrations::ask::request_at(d, &json!({ "apps": "call", "rivet": rivet, "run": "by-hand", "name": name, "arguments": {} })).unwrap();
        assert!(call(&nova_door, "ada", "gmail__SEND_EMAIL")["result"]["content"][0]["text"].as_str().unwrap().contains("no tool called"), "Nova's pass can't speak for Ada");
        assert!(call(&rivet_integrations::ask::Door::new(socket.clone(), None), "ada", "gmail__SEND_EMAIL")["error"].is_string(), "no pass, no answer");
        let raw = move |rivet: &str, name: &str| call(if rivet == "ada" { &ada_door } else { &nova_door }, rivet, name);
        assert!(raw("nova", "gmail__SEND_EMAIL")["result"]["content"][0]["text"].as_str().unwrap().contains("no tool called"));
        assert!(raw("nova", "slack__SEND_MESSAGE")["result"]["content"][0]["text"].as_str().unwrap().contains("no tool called"));
        assert_eq!(*calls.lock().unwrap(), ["HACKERNEWS_GET_ITEM"]);

        // A change waits for the person, here in the server: no answer, no send.
        let asked = std::thread::spawn(move || raw("ada", "gmail__SEND_EMAIL"));
        let ask = loop {
            if let Some(a) = held.take_asks().pop() {
                break a;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        };
        assert_eq!((ask["rivet"].as_str(), ask["tool"].as_str()), (Some("ada"), Some("GMAIL_SEND_EMAIL")));
        assert_eq!(calls.lock().unwrap().len(), 1, "nothing is sent while the ask waits");
        assert!(held.answer(ask["id"].as_str().unwrap(), rivet_integrations::ask::Answer::Deny));
        assert!(asked.join().unwrap()["result"]["content"][0]["text"].as_str().unwrap().contains("said no"));
        assert_eq!(calls.lock().unwrap().len(), 1);
        drop(nova);

        // Person B's socket is B's Composio user, whatever it's asked.
        let b = rivet_integrations::ask::request_at(&theirs.door("nova"), &json!({ "apps": "tools", "rivet": "nova", "run": "b", "user_id": user })).unwrap();
        assert_eq!(b["tools"]["hackernews"][0]["name"], "HACKERNEWS_GET_ITEM");
        assert!(rivet_integrations::ask::request_at(&theirs.door("ada"), &json!({ "apps": "call", "rivet": "ada", "run": "b", "name": "gmail__SEND_EMAIL" })).unwrap()["result"]["content"][0]["text"].as_str().unwrap().contains("no tool called"), "A's Gmail isn't B's");
        let _ = rivet_integrations::ask::request_at(&theirs.door("nova"), &json!({ "apps": "done", "rivet": "nova", "run": "b" }));
        let _ = rivet_integrations::ask::request_at(&door("nova"), &json!({ "apps": "done", "rivet": "nova", "run": "by-hand" }));
        let _ = rivet_integrations::ask::request_at(&door("ada"), &json!({ "apps": "done", "rivet": "ada", "run": "by-hand" }));

        let crossed = String::from_utf8_lossy(&crossed.lock().unwrap()).to_string();
        assert!(crossed.contains("hackernews__GET_ITEM") && crossed.contains("by-hand"), "the recording saw the traffic");
        assert!(!crossed.contains(&sample_key()), "the key never crosses the instance's socket");
        assert!(!crossed.contains(&signing), "nor the app events' signing secret");
        assert_eq!(files_holding(&root, &signing), Vec::<PathBuf>::new(), "which no file holds either");
        assert!(!crossed.contains("mcp.example.org"), "nor the session's MCP address");
        assert_eq!(files_holding(&root, &sample_key()), Vec::<PathBuf>::new(), "and no file holds it");
        let m = fake.model.lock().unwrap();
        let by: Vec<(&str, Value)> = m.sessions.iter().map(|(_, who, body)| (who.as_str(), body["toolkits"]["enable"].clone())).collect();
        assert!(by.contains(&(user.as_str(), json!(["hackernews"]))) && by.contains(&(user.as_str(), json!(["hackernews", "gmail"]))) && by.contains(&(other.as_str(), json!(["hackernews"]))), "{by:?}");
        assert_eq!(by.iter().filter(|(who, _)| *who == other).count(), 1, "B's socket opened only B's session");
        let closed = m.seen.iter().filter(|(method, path, _)| method == "DELETE" && path.starts_with("/tool_router/session/")).count();
        assert_eq!(closed, m.sessions.len(), "every session closed when its tool server was done");
        drop(m);
        drop((held, theirs));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_page_of_the_library_is_searched_and_counted_here() {
        let t = |slug: &str, cat: &str, sign_in: SignIn| Toolkit { slug: slug.into(), name: slug.to_uppercase(), categories: vec![cat.into()], sign_in, ..Default::default() };
        let lib = Library {
            fetched: 1,
            apps: vec![t("gmail", "communication", SignIn::Composio(vec!["OAUTH2".into()])), t("slack", "communication", SignIn::Composio(vec![])), t("hubspot", "CRM", SignIn::Own(vec!["OAUTH2".into()])), t("github", "developer tools", SignIn::Composio(vec![]))],
            set_up: vec![],
        };
        let p = page(&lib, &["github".into()], "", "", false, 0, 1, false);
        assert_eq!((p["total"].clone(), p["apps"][0]["slug"].clone(), p["needing"].clone()), (json!(2), json!("gmail"), json!(1)));
        assert_eq!(p["categories"], json!([["Communication", 2]]), "categories of the apps in view");
        let p = page(&lib, &[], "hub", "", true, 0, 60, false);
        assert_eq!(p["apps"].as_array().unwrap().iter().map(|a| a["slug"].as_str().unwrap()).collect::<Vec<_>>(), ["hubspot", "github"]);
        let p = page(&lib, &[], "", "communication", false, 1, 60, false);
        assert_eq!((p["total"].clone(), p["apps"][0]["slug"].clone()), (json!(2), json!("slack")));
    }

    #[test]
    fn a_mark_is_served_only_as_a_picture() {
        assert_eq!(kind(b"\x89PNG\r\n"), Some("image/png"));
        assert_eq!(kind(b"  <svg xmlns='http://www.w3.org/2000/svg'/>"), Some("image/svg+xml"));
        assert_eq!(kind(b"<html><script>"), None);
    }
}
