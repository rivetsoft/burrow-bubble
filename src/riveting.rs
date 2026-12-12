//! Riveting on the server: each person's Rivets, run by `rivet-team` the way the window runs
//! them, behind `/api/v1/riveting` and the event stream at `/api/v1/events`.
//!
//! Each instance has one thread that owns its Rivets, conversations and team. A request reaches
//! it as a command and waits for the answer; the engines' threads wake it when they say
//! something. Every change goes out as an event with an id, and the last [`KEPT`] are kept, so a
//! client that reconnects with `Last-Event-ID` gets what it missed.
//!
//! The files are the desktop's (`rivets.conf`, `chats/`, `rooms/`, `memory/`, each Rivet's engine
//! folders) in `instances/<id>/riveting/`, and the person's engine sign-ins are in
//! `instances/<id>/signins/`, made by [`crate::engines`].

use crate::auth::{Error, Scope, Session};
use crate::engines::{self, Engines};
use crate::http::{App, lock_cloud, now, session};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Json, Path as UrlPath, RawQuery, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use rivet_engine::{Engine, Token};
use rivet_team::desk::{Conv, Desk, Edit, Layout, Line, LineState, NewRivet, Replies, Rivet, RoomEdit};
use rivet_team::memory::{Memories, Memory, Whose};
use rivet_team::providers::Providers;
use rivet_team::store;
use rivet_team::talk::Job;
use rivet_team::team::{self, Notice, Team};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use tokio::sync::{broadcast, oneshot};

/// The most Move My Rivets may send, as base64 in JSON: about 75 MB of files.
const MOVE_LIMIT: usize = 100 * 1024 * 1024;

/// What Move and Bring Back carry: Riveting's files, without each Rivet's engine folder, which
/// is that engine's own and is made again where the Rivet runs.
const MOVED: &[&str] = &["rivets.conf", "computers.conf", "chats", "rooms", "sides", "tasks", "seen", "layout", "memory", "files", "rivets", "offers", "changes", "faces", rivet_team::routines::FILE];

/// Events kept for a client that reconnects.
const KEPT: usize = 1000;

/// The person's provider choices, beside their Riveting folder: the models turned off, as
/// `models_off_<provider>=` lines like Riveting's own settings file. It stays put when the Rivets
/// move or are set aside.
const PROVIDERS_FILE: &str = "providers";

/// The person's time zone by its IANA name, beside their Riveting folder, as their device last
/// said it. Due days and what a Rivet is told of today are read in it.
const ZONE_FILE: &str = "zone";
/// How the person tells the time, `12` or `24` hours, beside the zone, as their device said it.
const HOURS_FILE: &str = "hours";

/// `12` is a 12-hour clock, `24` a 24-hour one.
fn hours_twelve(h: &str) -> Option<bool> {
    match h {
        "12" => Some(true),
        "24" => Some(false),
        _ => None,
    }
}

/// How often the stream sends a comment, so proxies keep it open, and checks the device is still paired.
pub(crate) const HEARTBEAT: std::time::Duration = std::time::Duration::from_secs(25);

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// An event as it goes out: its id and its JSON.
type Sent = (u64, Arc<str>);

/// One instance's events: the last [`KEPT`], and everyone following them.
pub struct Events {
    log: Mutex<(u64, VecDeque<Sent>)>,
    tx: broadcast::Sender<Sent>,
}

impl Events {
    fn new() -> Events {
        Events { log: Mutex::new((0, VecDeque::new())), tx: broadcast::channel(512).0 }
    }

    pub fn send(&self, event: Value) {
        let mut log = lock(&self.log);
        log.0 += 1;
        let item = (log.0, Arc::<str>::from(event.to_string()));
        log.1.push_back(item.clone());
        if log.1.len() > KEPT {
            log.1.pop_front();
        }
        let _ = self.tx.send(item);
    }

    /// The id of the newest event, for a client to follow from after it reads.
    fn last(&self) -> u64 {
        lock(&self.log).0
    }

    /// What came after `last`, and what comes next, taken together so nothing falls between. A
    /// client further behind than what's kept, or from before the server restarted, is told to
    /// read everything again.
    fn follow(&self, last: Option<u64>) -> (VecDeque<Sent>, broadcast::Receiver<Sent>) {
        let log = lock(&self.log);
        let rx = self.tx.subscribe();
        let Some(last) = last else { return (VecDeque::new(), rx) };
        if last > log.0 || log.1.front().is_some_and(|(id, _)| *id > last + 1) {
            return (VecDeque::from([(log.0, Arc::from(json!({ "type": "reload" }).to_string()))]), rx);
        }
        (log.1.iter().filter(|(id, _)| *id > last).cloned().collect(), rx)
    }
}

type Call = Box<dyn for<'a> FnOnce(&mut Place, team::Pick<'a>) -> Result<Value, Error> + Send>;

enum Cmd {
    Call(Call, oneshot::Sender<Result<Value, Error>>),
    Wake,
}

/// One person's Riveting, running.
pub struct Instance {
    tx: mpsc::Sender<Cmd>,
    pub events: Arc<Events>,
    pub signins: PathBuf,
    /// The person's choices about providers: so far, the models turned off.
    pub providers: Arc<Mutex<Providers>>,
    providers_file: PathBuf,
    /// The person's keys for OpenCode's model services, sealed.
    pub service_keys: crate::services::Keys,
}

/// Every instance's Riveting, opened when its person first asks, and the engines they share.
pub struct Rivetings {
    data: PathBuf,
    open: Mutex<HashMap<String, Arc<Instance>>>,
    pub engines: Arc<Engines>,
    pub push: Arc<crate::push::Push>,
    /// Set when the server stops, so event streams end instead of holding it open.
    pub(crate) stopping: tokio::sync::watch::Sender<bool>,
    /// The biggest file a message may carry, in bytes ([`ATTACHMENT_ENV`]).
    pub attachment_max: u64,
    /// Seals integration keys, when the owner set `BURROW_BUBBLE_SECRET_KEY`.
    sealer: Option<crate::integrations::Sealer>,
    /// The Rivets' computers, when the owner set them up ([`crate::computers`]).
    pub computers: Option<Arc<crate::computers::Computers>>,
    /// Composio under the owner's key ([`crate::composio`]).
    pub composio: Arc<crate::composio::Here>,
}

/// What the owner sets to change the biggest attachment, in MB.
pub const ATTACHMENT_ENV: &str = "BURROW_BUBBLE_ATTACHMENT_MB";
/// The biggest attachment when the owner hasn't set one, in MB.
const ATTACHMENT_MB: u64 = 25;

/// The biggest attachment, from the owner's setting in MB: [`ATTACHMENT_MB`] when it's unset
/// or isn't a number above 0.
pub fn attachment_max(setting: Option<&str>) -> u64 {
    setting.and_then(|s| s.trim().parse::<u64>().ok()).filter(|mb| *mb > 0).unwrap_or(ATTACHMENT_MB).saturating_mul(1_000_000)
}

/// Whether Rivets' providers may start when the server can't wall them off from the rest of its
/// data: 1 never, 0 always (with a warning). Unset, they start only while the server holds one
/// person's data, so no provider can read someone else's.
const REQUIRE_CONFINEMENT_ENV: &str = "BURROW_BUBBLE_REQUIRE_CONFINEMENT";

fn confinement_required(root: &Path) -> bool {
    required_for(std::env::var(REQUIRE_CONFINEMENT_ENV).ok().as_deref(), people_here(root))
}

fn required_for(setting: Option<&str>, people: usize) -> bool {
    match setting.map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => people > 1,
    }
}

/// How many people's data the server under `root` holds: its instances' folders.
fn people_here(root: &Path) -> usize {
    std::fs::read_dir(root.join("instances")).map(|d| d.flatten().filter(|e| e.path().is_dir()).count()).unwrap_or(0)
}

impl Rivetings {
    pub fn new(data: PathBuf, push: Arc<crate::push::Push>) -> Rivetings {
        let attachment_max = attachment_max(std::env::var(ATTACHMENT_ENV).ok().as_deref());
        let setting = std::env::var(REQUIRE_CONFINEMENT_ENV).ok();
        match (rivet_engine::confinable(), setting.as_deref().map(str::trim)) {
            (Some(_), _) => {}
            (None, Some("0")) => eprintln!(
                "Burrow Bubble: WARNING: this server can't wall Rivets' providers off from the rest of its data, so a provider can read every file here, other people's included, and {REQUIRE_CONFINEMENT_ENV}=0 lets them start anyway. It needs Linux 5.13 or later with Landlock turned on, and in a container a seccomp profile that allows Landlock."
            ),
            (None, Some("1")) => {
                eprintln!("Burrow Bubble: this server can't wall Rivets' providers off from the rest of its data and {REQUIRE_CONFINEMENT_ENV}=1 is set, so no provider will start. It needs Linux 5.13 or later with Landlock turned on, and in a container a seccomp profile that allows Landlock.")
            }
            (None, _) => eprintln!(
                "Burrow Bubble: WARNING: this server can't wall Rivets' providers off from the rest of its data. While it holds one person's data their providers start anyway; once it holds more, none start until it can, unless {REQUIRE_CONFINEMENT_ENV}=0 is set. It needs Linux 5.13 or later with Landlock turned on, and in a container a seccomp profile that allows Landlock."
            ),
        }
        if let Some(why) = crate::integrations::Sealer::off_reason() {
            eprintln!("Burrow Bubble: {why}");
        }
        match (crate::integrations::activepieces_url(), std::env::var(crate::integrations::ACTIVEPIECES_ENV).unwrap_or_default().trim()) {
            (Some(url), _) => eprintln!("Burrow Bubble: Activepieces is at {url}, so the Rivets can use it once someone signs in to it."),
            (None, "") => {}
            (None, given) => eprintln!("Burrow Bubble: BURROW_BUBBLE_ACTIVEPIECES_URL is {given}, which isn't an https address, so Activepieces is left out."),
        }
        let sealer = crate::integrations::Sealer::from_env().or(Self::check_sealer());
        let composio = Arc::new(crate::composio::Here::new(&data, sealer.clone()));
        Rivetings { engines: Arc::new(Engines::new(data.join("tools"))), push, data, open: Mutex::new(HashMap::new()), stopping: tokio::sync::watch::Sender::new(false), attachment_max, sealer, computers: None, composio }
    }

    /// Reaching Composio's API at `url`, a stand-in's, for checks.
    #[cfg(test)]
    pub fn with_composio_url(mut self, url: &str) -> Rivetings {
        self.composio = Arc::new(crate::composio::Here::new(&self.data, self.sealer.clone()).with_url(url));
        self
    }

    /// With the Rivets' computers the owner set up, or none.
    /// Checks run with a secret of their own, so keys can be sealed without the environment.
    fn check_sealer() -> Option<crate::integrations::Sealer> {
        cfg!(test).then(|| crate::integrations::Sealer::new("a server secret for checks only"))
    }

    pub fn with_computers(mut self, computers: Option<Arc<crate::computers::Computers>>) -> Rivetings {
        self.computers = computers;
        self
    }

    /// The same with another attachment limit, in bytes.
    pub fn with_attachment_max(self, bytes: u64) -> Rivetings {
        Rivetings { attachment_max: bytes, ..self }
    }

    /// Ends every event stream, for the server to stop.
    pub fn stop(&self) {
        self.stopping.send_replace(true);
    }

    /// Whether the server is stopping, for an event stream kept elsewhere to end on.
    pub(crate) fn stopping(&self) -> tokio::sync::watch::Receiver<bool> {
        self.stopping.subscribe()
    }

    /// Opens every instance with a routine that will run or a card that will turn late, so
    /// routines run and late cards are told whether or not a device is connected. Called once
    /// the server is up.
    pub fn open_scheduled(&self, cloud: &crate::http::Shared) {
        let people: Vec<(String, String, String)> = {
            let c = lock_cloud(cloud);
            let Ok(mut q) = c.db().prepare("SELECT instance, id, name FROM people WHERE instance IS NOT NULL AND left_at IS NULL") else { return };
            q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map(|rows| rows.flatten().collect()).unwrap_or_default()
        };
        for (instance, person, name) in people {
            let data = crate::store::instance_dir(&self.data, &instance).join("riveting");
            if (rivet_team::routines::Book::read(&data).next_due().is_some() || rivet_team::late::waiting(&data))
                && let Err(e) = self.open(&instance, &person, &name)
            {
                eprintln!("Burrow Bubble: opening {name}'s Riveting for its routines and due cards: {e:?}");
            }
        }
    }

    /// Closes an instance whose person was removed or left: its engines stop.
    pub fn close(&self, id: &str) {
        lock(&self.open).remove(id);
        // Their app events are deleted at Composio, on a thread, as that waits on it.
        let (here, id) = (self.composio.clone(), id.to_string());
        std::thread::spawn(move || here.forget_instance(&id));
    }

    pub fn instance(&self, s: &Session) -> Result<Arc<Instance>, Error> {
        let id = s.instance.clone().ok_or_else(|| Error::Forbidden("This person has no Rivets on this server.".into()))?;
        self.open(&id, &s.person, &s.person_name)
    }

    /// An instance's Riveting, opened as its person's (`person` by id, `name` as the Rivets
    /// call them), whoever asks first: a room shared with someone is reached through it too, and
    /// still notifies and answers as its owner's.
    pub(crate) fn open(&self, id: &str, person: &str, name: &str) -> Result<Arc<Instance>, Error> {
        let mut open = lock(&self.open);
        if let Some(i) = open.get(id) {
            return Ok(i.clone());
        }
        let (push, person) = (self.push.clone(), person.to_string());
        let seats = self.computers.clone().map(|all| Seats { all, instance: id.to_string(), person: person.clone() });
        let (pushes, whose) = (push.clone(), person.clone());
        let alert: Alert = Box::new(move |title, body, conv, tag, urgent| push.notify(crate::push::Note { person: person.clone(), title, body, conv, tag, urgent, board: None }));
        let told: Told = Box::new(move |title, body, conv, card| pushes.notify(crate::push::Note { person: whose.clone(), title, body, conv, tag: if card.is_empty() { "late".into() } else { format!("late-{card}") }, urgent: false, board: Some(card) }));
        let i = Arc::new(Instance::open(self, &crate::store::instance_dir(&self.data, id), name, (alert, told), seats)?);
        open.insert(id.to_string(), i.clone());
        Ok(i)
    }
}

/// How a Rivet's turn runs on the server: as on the desktop, with the engine the server
/// installed and the person's sign-in from `signins`, and confined so it reads nothing of the
/// server's data but its own folders and the memories (`handoffs/ai-access/design.md`). A Rivet
/// whose computer is on gets its tool server when the owner set computers up
/// ([`crate::computers`]); nothing of the instance is ever put in one.
struct Jobs {
    /// The server's computers, and whose Rivets these are.
    seats: Option<Seats>,
    providers: Arc<Mutex<Providers>>,
    data: PathBuf,
    signins: PathBuf,
    engines: Arc<Engines>,
    /// Where the integrations are, and the socket their tool server asks over.
    integrations: crate::integrations::Paths,
    /// What every engine is kept from: all of the server's data but what it needs.
    confine: rivet_engine::Confine,
    /// The server's data, to count the people it holds.
    root: PathBuf,
}

/// The server's computers as one instance uses them.
#[derive(Clone)]
pub(crate) struct Seats {
    pub(crate) all: Arc<crate::computers::Computers>,
    pub(crate) instance: String,
    pub(crate) person: String,
}

impl Jobs {
    fn job(&self, r: &Rivet) -> Result<Job, String> {
        let providers = self.providers.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut job = team::job_for(r, &providers, true, None, &self.data)?;
        job.confine = Some(rivet_engine::Confine { required: confinement_required(&self.root), ..self.confine.clone() });
        job.tools.clear();
        if let Some(s) = &self.seats {
            job.tools.extend(s.all.tools_for(&s.instance, &s.person, &r.id, &r.computer, &job.home));
        }
        let (tools, mut line) = crate::integrations::for_rivet(&self.integrations, &r.id, &job.home);
        job.tools.extend(tools);
        if let Some(s) = &self.seats
            && let Some((cal, said)) = crate::cal_accounts::tool_for(&self.data, &s.instance)
        {
            job.tools.push(cal);
            line.push_str(&said);
        }
        // A model that can't call tools would leave the integrations unused without saying so.
        if !job.tools.is_empty()
            && let Some(why) = providers.cant_use_tools(&r.model, &r.name)
        {
            return Err(why);
        }
        job.system = line;
        let engine = job.engine.take().or_else(|| self.engines.first_installed().map(Engine::new));
        job.engine = engine.map(|e| {
            let p = e.protocol();
            let e = match self.engines.program(p) {
                Some(program) => e.program(program),
                None => e,
            };
            e.sign_in_from(engines::sign_in_folder(&self.signins, p))
        });
        Ok(job)
    }
}

/// What a Rivet's provider is kept from: everything of the server's (`root`) but the engines,
/// the memories, what the integrations' tool server reads, and the computers' socket. So the
/// Rivets' settings, and with them what each one's computer may do, are never in its reach.
fn confine_for(root: &Path, data: &Path, engines: &Path, tools_read: Vec<PathBuf>, seats: Option<&Seats>) -> rivet_engine::Confine {
    let mut read = vec![engines.to_path_buf(), data.join("memory")];
    read.extend(tools_read);
    let mut hide = vec![root.to_path_buf()];
    if let Some(s) = seats {
        // The tool server's socket is reached, and Podman's never is. Calendar tools read only
        // the instance's calendars, never the sealed sign-ins beside them.
        read.push(s.all.socket());
        read.push(crate::store::instance_dir(data, &s.instance).join("calendars"));
        hide.extend(s.all.hidden().map(Path::to_path_buf));
    }
    rivet_engine::Confine { hide, open: Vec::new(), read, required: confinement_required(root) }
}

/// Sends a notification to the person's devices: the Rivet's name, a short line, the
/// conversation, a tag that replaces an older one, and whether it's urgent.
type Alert = Box<dyn Fn(String, String, String, String, bool) + Send>;

/// Tells the person's devices that cards turned late: a heading, a line, the card's
/// conversation and the card's id, both empty for more than one card.
type Told = Box<dyn Fn(String, String, String, String) + Send>;

/// What the instance's thread owns.
pub struct Place {
    pub(crate) desk: Desk,
    pub(crate) team: Team,
    pub(crate) data: PathBuf,
    pub(crate) events: Arc<Events>,
    /// Each conversation's lines as the clients last heard them, by key.
    shown: HashMap<String, Vec<Line>>,
    /// The board's cards as the clients last heard them.
    cards: Vec<rivet_team::desk::Task>,
    /// Where the person's time zone is kept, beside their Riveting folder: it's theirs, not
    /// the Rivets', so it stays put when the Rivets move.
    zone_file: PathBuf,
    /// The chats and rooms with a turn running, by key.
    busy: BTreeSet<String>,
    /// Each Rivet's open request to the person (an `ask` or `missing` event), by its id, sent
    /// again to every device that connects until it's answered.
    asks: BTreeMap<String, Value>,
    pub(crate) alert: Alert,
    told: Told,
    pub(crate) integrations: crate::integrations::Held,
    /// The routines, run by this thread when due ([`crate::routines`]).
    pub(crate) book: rivet_team::routines::Book,
    pub(crate) hooks: crate::routines::Hooks,
    /// Routines that start with an app event ([`crate::composio::events`]).
    pub(crate) app_events: crate::composio::events::AppEvents,
    /// Composio under the owner's key, which makes and deletes those routines' triggers.
    pub(crate) composio: Arc<crate::composio::Here>,
    /// Routines Rivets suggested, waiting as cards until saved or dismissed.
    pub(crate) proposals: Vec<Value>,
    pub(crate) providers: Arc<Mutex<Providers>>,
    /// The server's computers, when the owner set them up.
    pub(crate) seats: Option<Seats>,
    service_keys: crate::services::Keys,
    /// The Rivets whose OpenCode was given the saved key since it last changed, so a key the
    /// service turns down is asked about instead of given again.
    tried_keys: BTreeSet<String>,
}

impl Instance {
    /// The instance in `dir`, inside the server's data folder.
    fn open(cloud: &Rivetings, dir: &Path, person: &str, (alert, told): (Alert, Told), seats: Option<Seats>) -> Result<Instance, Error> {
        let (root, engines, sealer, composio) = (cloud.data.as_path(), cloud.engines.clone(), cloud.sealer.clone(), &cloud.composio);
        let data = dir.join("riveting");
        let signins = dir.join("signins");
        for d in [&data, &signins] {
            crate::store::make_private_dir(d).map_err(Error::Internal)?;
        }
        let mut desk = Desk::empty();
        store::read_data(&mut desk, store::Old::default(), &data);
        desk.person = person.to_string();
        desk.files = data.join("files");
        let zone_file = dir.join(ZONE_FILE);
        desk.zone = std::fs::read_to_string(&zone_file).ok().map(|z| z.trim().to_string()).filter(|z| rivet_team::routines::known_zone(z));
        desk.twelve = std::fs::read_to_string(dir.join(HOURS_FILE)).ok().and_then(|h| hours_twelve(h.trim()));
        let events = Arc::new(Events::new());
        engines.listen(&events);
        let (tx, rx) = mpsc::channel();
        let waker = tx.clone();
        let wake: rivet_team::Wake = Arc::new(move || {
            let _ = waker.send(Cmd::Wake);
        });
        let team = Team::new(Memories::at(data.join("memory")), Some(wake));
        let asking = tx.clone();
        let service_keys = crate::services::Keys::new(dir, sealer.clone());
        let integrations = crate::integrations::Held::open(dir, &data, sealer, Some(composio), move || {
            let _ = asking.send(Cmd::Wake);
        });
        let paths = integrations.paths();
        let confine = confine_for(root, &data, engines.folder(), paths.read_by_tools(), seats.as_ref());
        let mut read_providers = Providers::default();
        let providers_file = dir.join(PROVIDERS_FILE);
        for (k, v) in std::fs::read_to_string(&providers_file).unwrap_or_default().lines().filter_map(|l| l.split_once('=')) {
            read_providers.read_model_line(k, v);
        }
        let providers = Arc::new(Mutex::new(read_providers));
        let jobs = Jobs { seats: seats.clone(), providers: providers.clone(), data: data.clone(), signins: signins.clone(), engines, integrations: paths, confine, root: root.to_path_buf() };
        let (mut book, mut hooks) = (rivet_team::routines::Book::read(&data), crate::routines::Hooks::read(&data));
        book.interrupted("The server stopped before it finished.");
        hooks.interrupted("The server stopped before it finished.");
        let mut app_events = crate::composio::events::AppEvents::read(&data);
        app_events.interrupted("The server stopped before it finished.");
        // A Rivet whose computer was on where it came from has none here until the owner sets them up.
        desk.no_computers = !seats.as_ref().is_some_and(|s| s.all.active());
        let mut place = Place {
            desk,
            team,
            data,
            events: events.clone(),
            shown: HashMap::new(),
            cards: Vec::new(),
            zone_file,
            busy: BTreeSet::new(),
            asks: BTreeMap::new(),
            alert,
            told,
            integrations,
            book,
            hooks,
            app_events,
            composio: composio.clone(),
            proposals: Vec::new(),
            providers: providers.clone(),
            seats,
            service_keys: service_keys.clone(),
            tried_keys: BTreeSet::new(),
        };
        place.shown = place.convs().into_iter().map(|c| (c.key(), place.desk.lines(&c).to_vec())).collect();
        place.cards = place.desk.tasks.clone();
        std::thread::Builder::new().name("riveting".into()).spawn(move || place.run(rx, jobs)).map_err(|e| Error::Internal(format!("starting Riveting: {e}")))?;
        Ok(Instance { tx, events, signins, providers, providers_file, service_keys })
    }

    /// Runs `f` on the instance's thread and waits for its answer.
    pub(crate) async fn call(&self, f: impl for<'a> FnOnce(&mut Place, team::Pick<'a>) -> Result<Value, Error> + Send + 'static) -> Result<Value, Error> {
        let (back, answer) = oneshot::channel();
        self.tx.send(Cmd::Call(Box::new(f), back)).map_err(|_| Error::Internal("Riveting's thread stopped".into()))?;
        answer.await.map_err(|_| Error::Internal("Riveting's thread stopped".into()))?
    }
}

fn line_json(l: &Line) -> Value {
    let state = match l.state {
        LineState::Said => "said",
        LineState::Working => "working",
        LineState::Failed => "failed",
        LineState::Note => "note",
    };
    json!({
        "speaker": l.speaker,
        "text": l.text,
        "reasoning": l.reasoning,
        "state": state,
        "at": l.at,
        "secs": l.secs,
        "reply": l.reply,
        "reactions": l.reactions,
        "files": l.files,
        "aside": l.aside.as_ref().map(|a| json!({ "conv": Conv::Side(a.side.clone()).key(), "from": a.from })),
        "noted": l.noted.as_ref().map(|n| json!({ "whose": n.whose, "text": n.text, "undone": n.undone })),
        "run": l.run,
        "change": l.change,
    })
}

/// A line of a conversation as the clients read it: [line_json] and, when it has files,
/// `sizes`, each file's size in bytes in the order of `files`, null for one that isn't there.
fn line_in(desk: &Desk, conv: &Conv, l: &Line) -> Value {
    let mut v = line_json(l);
    if !l.files.is_empty() {
        let dir = rivet_team::files::folder(&desk.files, conv);
        v["sizes"] = json!(l.files.iter().map(|name| std::fs::metadata(dir.join(name)).ok().filter(|m| m.is_file()).map(|m| m.len())).collect::<Vec<_>>());
    }
    v
}

impl Place {
    fn run(mut self, rx: mpsc::Receiver<Cmd>, jobs: Jobs) {
        let pick = |r: &Rivet| jobs.job(r);
        loop {
            // Wakes for the next routine and the next card to turn late, and at least each minute,
            // so a changed clock is noticed.
            let routine = self.book.next_due().map_or(60, |t| (t - now()).clamp(0, 60)) as u64;
            let wait = self.desk.next_late().map_or(routine, |s| s.min(routine));
            let cmd = match rx.recv_timeout(std::time::Duration::from_secs(wait)) {
                Ok(cmd) => Some(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            };
            // The owner may set computers up, or take them away, while this runs.
            self.desk.no_computers = !self.seats.as_ref().is_some_and(|s| s.all.active());
            self.run_due(&pick);
            let Some(cmd) = cmd else {
                self.tell_late();
                self.publish();
                continue;
            };
            match cmd {
                Cmd::Call(call, back) => {
                    let answer = call(&mut self, &pick);
                    self.fall_back();
                    self.tell_late();
                    self.publish();
                    let _ = back.send(answer);
                }
                Cmd::Wake => {
                    let notices = self.team.poll(&mut self.desk, &pick);
                    self.notices(notices);
                    self.app_events_waiting(&pick);
                    self.integration_asks();
                    self.fall_back();
                    self.tell_late();
                    self.publish();
                }
            }
        }
    }

    /// Moves Rivets set to a model that's turned off to their provider's default, whatever set
    /// them there: the switch, an edit from an older page, an import or a suggestion.
    fn fall_back(&mut self) {
        let providers = self.providers.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if rivet_team::providers::fall_back(&mut self.desk, &providers) {
            self.changed("rivets");
            self.changed("offers");
        }
    }

    fn convs(&self) -> Vec<Conv> {
        let mut convs: Vec<Conv> = self.desk.rivets.iter().map(|r| Conv::Chat(r.id.clone())).collect();
        convs.extend(self.desk.rooms.iter().map(|r| Conv::Room(r.id.clone())));
        convs.extend(self.desk.sides.iter().map(|s| Conv::Side(s.id.clone())));
        convs
    }

    /// Sends every line that changed since the clients last heard, and which chats and rooms
    /// started or stopped working, then saves when a line was finished.
    fn publish(&mut self) {
        let mut finished = false;
        for conv in self.convs() {
            let key = conv.key();
            let lines = self.desk.lines(&conv);
            let old = self.shown.get(&key);
            if old.map(Vec::as_slice) != Some(lines) {
                for (i, l) in lines.iter().enumerate() {
                    if old.and_then(|o| o.get(i)) != Some(l) {
                        self.events.send(json!({ "type": "line", "conv": key, "index": i, "line": line_in(&self.desk, &conv, l) }));
                        finished |= l.state != LineState::Working;
                    }
                }
                if old.is_some_and(|o| o.len() > lines.len()) {
                    self.events.send(json!({ "type": "count", "conv": key, "count": lines.len() }));
                    finished = true;
                }
                self.shown.insert(key.clone(), lines.to_vec());
            }
            if matches!(conv, Conv::Side(_)) {
                continue;
            }
            let busy = self.team.busy_in(&conv);
            if busy != self.busy.contains(&key) {
                self.events.send(json!({ "type": if busy { "busy" } else { "idle" }, "conv": key }));
                if busy {
                    self.busy.insert(key);
                } else {
                    self.busy.remove(&key);
                }
            }
        }
        self.publish_board();
        if finished {
            self.save();
        }
    }

    /// Tells the clients which cards changed since they last heard, whoever changed them: a
    /// Rivet's block, the person on any device, or someone a room is shared with. `cards` are
    /// the new and changed ones, whole; `gone` the ones taken off, each with the conversation
    /// it came from. A client from before this event doesn't know its type and passes it by.
    fn publish_board(&mut self) {
        if self.desk.tasks == self.cards {
            return;
        }
        let cards: Vec<Value> = self.desk.tasks.iter().filter(|t| !self.cards.contains(t)).map(rivet_team::desk::Task::json).collect();
        let gone: Vec<Value> = self.cards.iter().filter(|old| self.desk.card(&old.id).is_none()).map(|old| json!({ "id": old.id, "conv": old.conv })).collect();
        self.cards = self.desk.tasks.clone();
        if !cards.is_empty() || !gone.is_empty() {
            self.events.send(json!({ "type": "board", "cards": cards, "gone": gone }));
        }
    }

    /// Cards that turned late since the person was last told ([`rivet_team::late`]): each is
    /// marked told and saved, and the person's devices are told. The board event that carries
    /// the mark is how a desktop paired here shows its own notification, so it never tells twice.
    fn tell_late(&mut self) {
        let ids = self.desk.tell_late();
        if ids.is_empty() {
            return;
        }
        let cards: Vec<&rivet_team::desk::Task> = ids.iter().filter_map(|id| self.desk.card(id)).collect();
        if let Some((title, body)) = rivet_team::late::note(&cards) {
            let (conv, card) = match cards[..] {
                [t] => (t.conv.clone(), t.id.clone()),
                _ => (String::new(), String::new()),
            };
            (self.told)(title, body, conv, card);
        }
        self.save();
    }

    /// Takes the person's time zone, as one of their devices says it, and keeps it.
    pub(crate) fn set_zone(&mut self, zone: &str) -> Result<(), Error> {
        if !rivet_team::routines::known_zone(zone) {
            return Err(Error::BadRequest("That isn't a time zone this server knows. Send one by its name, such as America/New_York.".into()));
        }
        if self.desk.zone.as_deref() != Some(zone) {
            store::put(&self.zone_file, &format!("{zone}\n")).map_err(|e| Error::Internal(format!("saving the time zone: {e}")))?;
            self.desk.zone = Some(zone.to_string());
        }
        Ok(())
    }

    /// Takes how the person tells the time, `12` or `24` hours, as one of their devices says it,
    /// and keeps it. Rivets are told the time that way; until a device says, both ways.
    pub(crate) fn set_hours(&mut self, hours: u64) -> Result<(), Error> {
        let twelve = hours_twelve(&hours.to_string()).ok_or_else(|| Error::BadRequest("Send hours as 12 or 24.".into()))?;
        if self.desk.twelve != Some(twelve) {
            store::put(&self.zone_file.with_file_name(HOURS_FILE), &format!("{hours}\n")).map_err(|e| Error::Internal(format!("saving how the time is told: {e}")))?;
            self.desk.twelve = Some(twelve);
        }
        Ok(())
    }

    /// Saves after a change to the Rivets or the rooms, and tells the clients what they are now.
    fn changed(&mut self, what: &str) {
        self.save();
        let v = self.overview();
        self.events.send(json!({ "type": what, what: v[what] }));
    }

    /// Reads the files again, after Move My Rivets brought them or Bring Them Back set them aside.
    fn reload(&mut self) {
        let mut desk = Desk::empty();
        store::read_data(&mut desk, store::Old::default(), &self.data);
        desk.person = std::mem::take(&mut self.desk.person);
        desk.files = self.data.join("files");
        desk.zone = self.desk.zone.take();
        self.desk = desk;
        self.shown = self.convs().into_iter().map(|c| (c.key(), self.desk.lines(&c).to_vec())).collect();
        self.cards = self.desk.tasks.clone();
        self.busy.clear();
        self.asks.clear();
        self.book = rivet_team::routines::Book::read(&self.data);
        self.hooks = crate::routines::Hooks::read(&self.data);
        self.app_events = crate::composio::events::AppEvents::read(&self.data);
        self.proposals.clear();
        self.events.send(json!({ "type": "reload" }));
    }

    /// Every file Move and Bring Back carry, by its path in the data folder.
    fn files(&self) -> Result<Vec<(String, Vec<u8>)>, Error> {
        fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) -> std::io::Result<()> {
            for entry in std::fs::read_dir(dir)?.flatten() {
                let path = entry.path();
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    walk(root, &path, out)?;
                } else if kind.is_file() {
                    out.push((path.strip_prefix(root).expect("under the root").to_string_lossy().into_owned(), std::fs::read(&path)?));
                }
            }
            Ok(())
        }
        let mut out = Vec::new();
        for name in MOVED {
            let path = self.data.join(name);
            if path.is_dir() {
                walk(&self.data, &path, &mut out).map_err(|e| Error::Internal(format!("reading Riveting's files: {e}")))?;
            } else if path.is_file() {
                out.push((name.to_string(), std::fs::read(&path).map_err(|e| Error::Internal(format!("reading Riveting's files: {e}")))?));
            }
        }
        Ok(out)
    }

    pub(crate) fn save(&self) {
        if let Err(e) = store::write_data(&self.desk, &self.data) {
            eprintln!("Burrow Bubble: saving Riveting's files failed: {e}");
        }
    }

    pub(crate) fn notices(&mut self, notices: Vec<Notice>) {
        for n in notices {
            if crate::routines::notice(self, &n) {
                continue;
            }
            let event = match n {
                Notice::Ended(conv, i) => {
                    let Some(line) = self.desk.lines(&conv).get(i) else { continue };
                    let mut to = None;
                    if let Conv::Side(id) = &conv
                        && let Some(s) = self.desk.side(id)
                    {
                        let other = if self.desk.rivet(&s.from).is_some_and(|r| r.name == line.speaker) { &s.to } else { &s.from };
                        to = self.desk.rivet(other).map(|r| r.name.clone());
                    }
                    let event = json!({ "type": "ended", "conv": conv.key(), "index": i, "line": line_in(&self.desk, &conv, line), "to": to });
                    // A Rivet's finished reply in a chat or a room: the person hears that it answered, not what.
                    let answered = line.state == LineState::Said && self.desk.by_name(&line.speaker).is_some();
                    let room = match &conv {
                        Conv::Room(id) => self.desk.room(id).map(|r| r.name.clone()),
                        _ => None,
                    };
                    if answered && !matches!(conv, Conv::Side(_)) {
                        let body = room.map(|r| format!("Answered in {r}.")).unwrap_or_else(|| "Answered you.".into());
                        (self.alert)(line.speaker.clone(), body, conv.key(), conv.key(), false);
                    }
                    if let Conv::Chat(id) = &conv
                        && answered
                    {
                        self.asked(id, None);
                    }
                    event
                }
                Notice::Token(rivet, ask) => {
                    // OpenCode's key is the one the person saved for its model service. It's opened here
                    // and goes to that Rivet's OpenCode once; a key the service turns down is asked about.
                    let service = (ask.id == "login").then(|| self.service_of(&rivet, &ask.engine)).flatten();
                    if let Some(key) = service.and_then(|s| self.service_keys.get(s))
                        && self.tried_keys.insert(rivet.clone())
                    {
                        self.team.give(&rivet, Token::new(key));
                        continue;
                    }
                    // The provider isn't signed in: here that's a sign-in under Providers, or an API key in the form.
                    let sentence = match service {
                        Some(s) if self.service_keys.has(s) => format!("{} didn't take the key saved on this server. Check the key in Preferences, under Providers.", s.name),
                        Some(s) => format!("OpenCode needs your {} key. Add it in Preferences, under Providers, on a paired computer.", s.name),
                        None if ask.id == "login" => format!("{} isn't signed in on this server. Sign in to it under Providers on a paired computer, or give it an API key.", ask.engine),
                        None => ask.sentence,
                    };
                    let event = json!({ "type": "ask", "rivet": rivet, "id": ask.id, "engine": ask.engine, "sentence": sentence });
                    self.asked(&rivet, Some(event.clone()));
                    event
                }
                Notice::Missing(rivet, _) => {
                    let event = json!({ "type": "missing", "rivet": rivet, "sentence": "No provider is installed on this server yet. Install Claude, Codex, Grok or OpenCode under Providers on a paired computer." });
                    self.asked(&rivet, Some(event.clone()));
                    event
                }
                Notice::Refused(name, detail) => json!({ "type": "refused", "name": name, "detail": detail }),
                // The phone app has no integration card yet; it hears that one was asked for.
                Notice::Integration(rivet, conv, p) => json!({ "type": "integration", "rivet": rivet, "conv": conv.key(), "name": p.name, "why": p.why }),
                Notice::Routine(..) | Notice::Ran { .. } => continue,
                // A card on every device until it's answered on one, with a notification.
                Notice::Offer(rivet, conv, id) => {
                    let name = self.desk.rivet(&rivet).map(|r| r.name.clone()).unwrap_or_else(|| rivet.clone());
                    let new = self.desk.offers.iter().find(|o| o.id == id).map(|o| o.new.name.clone()).unwrap_or_default();
                    (self.alert)(name, format!("Needs you: make a new Rivet, {new}?"), conv.key(), format!("offer-{id}"), true);
                    self.save();
                    json!({ "type": "offers", "offers": self.offers() })
                }
                // A card on every device until it's answered on one, with a notification; a
                // change the Rivet may make on its own changes the Rivets everywhere.
                Notice::Change(rivet, conv, id) => {
                    let Some(c) = self.desk.change(&id).cloned() else { continue };
                    if c.state == rivet_team::changes::State::Waiting {
                        let name = self.desk.rivet(&rivet).map(|r| r.name.clone()).unwrap_or_else(|| rivet.clone());
                        (self.alert)(name, format!("Needs you: {}?", rivet_team::changes::describe(&c, rivet_team::changes::Words::Asks)), conv.key(), format!("change-{id}"), true);
                    } else {
                        self.changed("rivets");
                    }
                    self.save();
                    json!({ "type": "changes", "changes": self.changes() })
                }
            };
            self.events.send(event);
        }
    }

    /// Integration asks that arrived: each goes to every device until it's answered, with a
    /// notification, as a Rivet's other requests do.
    fn integration_asks(&mut self) {
        for event in self.integrations.take_asks() {
            let rivet = event["rivet"].as_str().unwrap_or_default().to_string();
            let name = self.desk.rivet(&rivet).map(|r| r.name.clone()).unwrap_or_else(|| rivet.clone());
            let what = format!("Needs you: allow {} on {}?", event["tool"].as_str().unwrap_or_default(), event["integration"].as_str().unwrap_or_default());
            let id = event["id"].as_str().unwrap_or_default().to_string();
            (self.alert)(name, what, Conv::Chat(rivet).key(), format!("integration-{id}"), true);
            self.asks.insert(format!("integration:{id}"), event.clone());
            self.events.send(event);
        }
    }

    /// An integration ask was answered, on this device or another: every device closes its card.
    pub(crate) fn answered_integration(&mut self, id: &str) {
        if self.asks.remove(&format!("integration:{id}")).is_some() {
            self.events.send(json!({ "type": "integration_answered", "id": id }));
        }
    }

    /// The model service a Rivet's OpenCode asks its key for; None for any other provider.
    fn service_of(&self, rivet: &str, engine: &str) -> Option<&'static rivet_engine::Service> {
        if engine != rivet_team::providers::label(rivet_engine::Protocol::OpenCode) {
            return None;
        }
        let providers = self.providers.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let model = self.desk.rivet(rivet).and_then(|r| providers.resolve(&r.model, &r.name, &|_| true).ok().flatten()).map(|p| p.model);
        model.and_then(|m| rivet_engine::Service::of(&m)).or(rivet_engine::SERVICES.first())
    }

    /// Keeps a Rivet's request to the person and tells their devices (`Some`), or closes it
    /// (`None`) and tells the clients it's answered.
    fn asked(&mut self, rivet: &str, event: Option<Value>) {
        match event {
            Some(event) => {
                let name = self.desk.rivet(rivet).map(|r| r.name.clone()).unwrap_or_else(|| rivet.to_string());
                let first = event["sentence"].as_str().unwrap_or_default().split_inclusive(". ").next().unwrap_or_default().trim().to_string();
                (self.alert)(name, format!("Needs you: {first}"), Conv::Chat(rivet.to_string()).key(), format!("ask-{rivet}"), true);
                self.asks.insert(rivet.to_string(), event);
            }
            None => {
                if self.asks.remove(rivet).is_some() {
                    self.events.send(json!({ "type": "answered", "rivet": rivet }));
                }
            }
        }
    }

    /// A Rivet's computer as the web app shows it: null on a server with no computers set up.
    /// Whether it runs is asked of the server's own count, never of the provider, so the
    /// overview doesn't wait on one. `tools` is what the computer listed last, for the switches
    /// that block them, and null until it lists them once.
    fn computer_json(&self, r: &Rivet) -> Value {
        let Some(s) = &self.seats else { return Value::Null };
        let mut computer = s.all.rivet_json(&s.instance, &r.id, &r.computer);
        if let Some(fields) = computer.as_object_mut() {
            let tools = rivet_computer::mcp::load_list(&rivet_team::store::computer_tools(&self.data, &r.id)).map(|l| l.iter().map(|t| json!({ "app": t.app, "name": t.name, "about": t.about })).collect::<Vec<_>>());
            fields.insert("blocked".into(), json!(r.computer.blocked));
            fields.insert("tools".into(), json!(tools));
        }
        computer
    }

    fn overview(&self) -> Value {
        // The last line worth showing in a list, as the phone's roster shows it.
        let last = |lines: &[Line]| lines.iter().rev().find(|l| !l.text.is_empty() || l.state == LineState::Working).map(|l| json!({ "speaker": l.speaker, "text": rivet_team::desk::short(&l.text, 140), "at": l.at, "state": line_json(l)["state"] }));
        let rivets: Vec<Value> = self
            .desk
            .rivets
            .iter()
            .map(|r| {
                let [a, b, c] = r.face.color;
                let lines = self.desk.lines(&Conv::Chat(r.id.clone()));
                json!({ "id": r.id, "name": r.name, "title": r.title, "soul": r.soul, "model": r.model, "replies": r.replies.name(), "archived": r.archived, "conv": Conv::Chat(r.id.clone()).key(), "lines": lines.len(), "last": last(lines), "face": { "pose": r.face.pose, "color": format!("#{a:02x}{b:02x}{c:02x}"), "picture": r.face.picture }, "may": { "own": r.may.own, "others": r.may.others }, "computer": self.computer_json(r) })
            })
            .collect();
        let rooms: Vec<Value> = self.desk.rooms.iter().map(|r| json!({ "id": r.id, "name": r.name, "members": r.members, "lead": r.lead, "conv": Conv::Room(r.id.clone()).key(), "lines": r.lines.len(), "last": last(&r.lines) })).collect();
        let computers = self.seats.as_ref().map(|s| s.all.status(&s.person));
        json!({ "person": self.desk.person, "me": rivet_team::desk::PERSON, "computers": computers, "rivets": rivets, "rooms": rooms, "layout": self.desk.layout.json(), "zone": self.desk.zone, "hours": self.desk.twelve.map(|t| if t { 12 } else { 24 }), "busy": self.busy, "asks": self.asks.values().collect::<Vec<_>>(), "offers": self.offers(), "changes": self.changes() })
    }

    /// Rivets' changes to Rivets, as every device shows them: the cards waiting, and the ones
    /// made, which a change line's Undo needs.
    fn changes(&self) -> Value {
        let look = |l: &rivet_team::changes::Look| {
            let [a, b, c] = l.face.color;
            json!({ "name": l.name, "title": l.title, "face": { "pose": l.face.pose, "color": format!("#{a:02x}{b:02x}{c:02x}"), "picture": l.face.picture } })
        };
        json!(
            self.desk
                .changes
                .iter()
                .map(|c| json!({ "id": c.id, "from": c.from, "rivet": c.rivet, "conv": c.conv, "state": c.state.name(), "why": c.why, "asks": rivet_team::changes::describe(c, rivet_team::changes::Words::Asks), "before": look(&c.before), "after": look(&c.after) }))
                .collect::<Vec<_>>()
        )
    }

    /// The new Rivets suggested and waiting for the person, as the phone and the window show them.
    fn offers(&self) -> Value {
        json!(self.desk.offers.iter().map(|o| json!({ "id": o.id, "from": o.from, "conv": o.conv, "name": o.new.name, "title": o.new.title, "soul": o.new.soul, "model": o.new.model, "first": o.first, "why": o.why })).collect::<Vec<_>>())
    }

    fn board(&self) -> Value {
        let tasks: Vec<Value> = self.desk.tasks.iter().map(rivet_team::desk::Task::json).collect();
        json!({ "tasks": tasks })
    }

    /// A conversation the person can read: a Rivet's chat, a room, or two Rivets' side conversation.
    pub(crate) fn known(&self, conv: &Conv) -> Result<(), Error> {
        let known = match conv {
            Conv::Chat(id) => self.desk.rivet(id).is_some(),
            Conv::Room(id) => self.desk.room(id).is_some(),
            Conv::Side(id) => self.desk.side(id).is_some(),
        };
        if known { Ok(()) } else { Err(Error::NotFound) }
    }

    /// A room as someone it's shared with sees it in their list: its name, its Rivets' names and
    /// faces, how many lines it has, its last line and whether it's working. Null when it's gone.
    fn shared_room(&self, id: &str, owner: &str) -> Value {
        let Some(room) = self.desk.room(id) else { return Value::Null };
        let members: Vec<Value> = self
            .desk
            .members(id)
            .into_iter()
            .map(|r| {
                let [a, b, c] = r.face.color;
                json!({ "name": r.name, "face": { "pose": r.face.pose, "color": format!("#{a:02x}{b:02x}{c:02x}") } })
            })
            .collect();
        let lead = room.lead.as_deref().and_then(|l| self.desk.rivet(l)).map(|r| r.name.clone());
        let last = room.lines.iter().rev().find(|l| !l.text.is_empty() || l.state == LineState::Working);
        let last = last.map(|l| guest_line(json!({ "speaker": l.speaker, "text": rivet_team::desk::short(&l.text, 140), "at": l.at, "state": line_json(l)["state"] }), owner));
        json!({ "name": room.name, "members": members, "lead": lead, "lines": room.lines.len(), "last": last, "busy": self.team.busy_in(&Conv::Room(id.to_string())) })
    }

    /// A message from someone a room is shared with, under their own name. A name the room
    /// already uses, the owner's or a Rivet's, gets "(guest)" after it, so no one reads it as theirs.
    /// Its turns run as a guest's (`team::Guest`): chat only, unless `tools`.
    fn send_as(&mut self, room: &str, who: &str, text: &str, files: Vec<String>, tools: bool, pick: team::Pick) -> Result<Value, Error> {
        let conv = Conv::Room(room.to_string());
        self.known(&conv)?;
        self.attached(&conv, &files)?;
        let taken = [rivet_team::desk::PERSON, self.desk.person.as_str()].iter().any(|n| n.eq_ignore_ascii_case(who)) || self.desk.rivets.iter().any(|r| r.name.eq_ignore_ascii_case(who));
        let name = if taken { format!("{who} (guest)") } else { who.to_string() };
        let index = self.desk.lines(&conv).len();
        self.team.send_as_guest(&mut self.desk, room, Line { files, ..Line::said(&name, text) }, team::Guest { name: name.clone(), tools }, pick).map_err(Error::Conflict)?;
        self.save();
        Ok(json!({ "index": index }))
    }

    /// Checks that each file a message names was sent to the conversation's folder first.
    fn attached(&self, conv: &Conv, files: &[String]) -> Result<(), Error> {
        let folder = rivet_team::files::folder(&self.desk.files, conv);
        match files.iter().find(|f| rivet_team::files::clean_name(f) != **f || !folder.join(f).is_file()) {
            Some(f) => Err(Error::BadRequest(format!("{f} isn't on the server. Attach it again."))),
            None => Ok(()),
        }
    }

    /// Where a file a line of a shared room names is kept. A file in the room's folder that no
    /// line names, or one that isn't there, is not found.
    fn room_file(&self, room: &str, name: &str) -> Result<PathBuf, Error> {
        let conv = Conv::Room(room.to_string());
        self.known(&conv)?;
        if !self.desk.lines(&conv).iter().any(|l| l.files.iter().any(|f| f == name)) {
            return Err(Error::NotFound);
        }
        Ok(rivet_team::files::folder(&self.desk.files, &conv).join(name))
    }

    /// A conversation the person may write in or attach files to: a chat or a room.
    fn writable(&self, conv: &Conv) -> Result<(), Error> {
        self.known(conv)?;
        match conv {
            Conv::Side(_) => Err(Error::BadRequest("A side conversation is between two Rivets. Write in a Rivet's chat or a room.".into())),
            _ => Ok(()),
        }
    }

    fn send(&mut self, conv: &Conv, text: &str, files: Vec<String>, pick: team::Pick) -> Result<Value, Error> {
        self.writable(conv)?;
        match conv {
            Conv::Chat(id) if self.desk.rivet(id).is_some_and(|r| r.archived) => return Err(Error::Conflict("That Rivet is archived. Restore it to write to it.".into())),
            _ => {}
        }
        self.attached(conv, &files)?;
        let index = self.desk.lines(conv).len();
        self.team.send_with(&mut self.desk, conv, Line { files, ..Line::said(rivet_team::desk::PERSON, text) }, pick).map_err(Error::Conflict)?;
        self.save();
        Ok(json!({ "conv": conv.key(), "index": index }))
    }
}

/// One value from a query string. Only numbers are read from it, so nothing needs decoding.
fn query(q: &Option<String>, key: &str) -> Option<u64> {
    q.as_deref()?.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('=')?.parse().ok())
}

/// A path Move My Rivets may write: relative, plain names, under one of [`MOVED`].
fn movable(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    MOVED.contains(&parts[0]) && parts.iter().all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains('\\') && !p.starts_with('.'))
}

fn text(body: &Value, key: &str) -> String {
    body.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// Whether a phone may make this change to a Rivet: what its details show, and its computer on
/// or off. What its changes to Rivets may do without a card, its computer's size, internet and
/// tools, and archiving it widen or end what it does, so they stay with a paired computer.
fn phone_may(body: &Value) -> bool {
    const SHOWN: [&str; 6] = ["name", "title", "soul", "model", "replies", "face"];
    body.as_object().is_some_and(|o| o.iter().all(|(k, v)| SHOWN.contains(&k.as_str()) || (k == "computer" && v.as_object().is_some_and(|c| c.keys().all(|k| k == "on")))))
}

pub(crate) fn full(s: &Session, what: &str) -> Result<(), Error> {
    if s.scope == Scope::Full { Ok(()) } else { Err(Error::Forbidden(format!("Only a paired computer can {what}."))) }
}

/// A line as someone a room is shared with reads it: the owner's own lines under the owner's
/// name, and nothing that leads outside the room, to a side conversation or a Rivet's memory.
/// Its attachments are the room's own, downloaded through the share.
fn guest_line(mut v: Value, owner: &str) -> Value {
    if v["speaker"] == rivet_team::desk::PERSON {
        v["speaker"] = json!(owner);
    }
    if let Some(o) = v.as_object_mut() {
        o.remove("aside");
        o.remove("noted");
    }
    v
}

/// What a stream through a share carries of an event: the shared room's lines and whether it's
/// working, under the share's key, that the room's cards changed, and the word to read
/// everything again. Nothing else.
struct Through {
    share: String,
    room: String,
    owner: String,
}

/// Whether a board event names a card of this conversation, changed or taken off.
fn board_touches(event: &Value, conv: &str) -> bool {
    ["cards", "gone"].iter().any(|k| event[*k].as_array().is_some_and(|l| l.iter().any(|c| c["conv"] == conv)))
}

impl Through {
    fn pass(&self, data: &str) -> Option<String> {
        let mut v: Value = serde_json::from_str(data).ok()?;
        match v["type"].as_str()? {
            "reload" => {}
            // The room's cards changed: only that they did, never the cards. The guest reads the
            // room's board again, which answers with what the share shows them now.
            "board" if board_touches(&v, &self.room) => v = json!({ "type": "board", "conv": format!("share:{}", self.share) }),
            "line" | "ended" | "count" | "busy" | "idle" if v["conv"] == self.room.as_str() => {
                v["conv"] = json!(format!("share:{}", self.share));
                if v.get("line").is_some() {
                    v["line"] = guest_line(v["line"].take(), &self.owner);
                }
                if let Some(o) = v.as_object_mut() {
                    o.remove("to");
                }
            }
            _ => return None,
        }
        Some(v.to_string())
    }
}

fn conv_of(key: &str) -> Result<Conv, Error> {
    Conv::parse(key).ok_or(Error::NotFound)
}

fn engine_of(name: &str) -> Result<rivet_engine::Protocol, Error> {
    engines::parse(name).ok_or(Error::NotFound)
}

pub(crate) async fn instance(app: &App, headers: &HeaderMap) -> Result<(Session, Arc<Instance>), Error> {
    let s = session(&app.cloud, headers)?;
    let i = app.rivetings.instance(&s)?;
    Ok((s, i))
}

/// A room shared with the person asking: the share, and the owner's Riveting the room is in.
/// Someone else's share, or one that ended, is not found.
fn shared(app: &App, headers: &HeaderMap, share: &str) -> Result<(Session, crate::shares::Grant, Arc<Instance>), Error> {
    let s = session(&app.cloud, headers)?;
    let g = lock_cloud(&app.cloud).granted(&s, share, "room")?;
    let i = app.rivetings.open(&g.instance, &g.sharer, &g.by)?;
    Ok((s, g, i))
}

/// The rooms shared with this person, as their lists show them. A room that's gone is left out.
async fn shared_rooms(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let s = session(&app.cloud, &headers)?;
    let grants = lock_cloud(&app.cloud).shared_with(&s.person, "room")?;
    let mut out = Vec::new();
    for (share, g) in grants {
        let Ok(i) = app.rivetings.open(&g.instance, &g.sharer, &g.by) else { continue };
        let (room, owner) = (g.thing.clone(), g.by.clone());
        let mut v = i.call(move |p, _| Ok(p.shared_room(&room, &owner))).await?;
        if v.is_null() {
            continue;
        }
        v["share"] = json!(share);
        v["conv"] = json!(format!("share:{share}"));
        v["by"] = json!(g.by);
        v["access"] = json!(if g.edit { "edit" } else { "read" });
        v["memory"] = json!(g.memory);
        v["board"] = json!(g.board);
        v["event"] = json!(i.events.last());
        out.push(v);
    }
    Ok(Json(json!({ "rooms": out, "attachment_max": app.rivetings.attachment_max })))
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/riveting", get(overview))
        .route("/api/v1/riveting/rivets", post(add_rivet))
        .route("/api/v1/riveting/rooms", post(add_room))
        .route("/api/v1/riveting/offers/{id}", post(answer_offer))
        .route("/api/v1/riveting/changes/{id}", post(answer_change))
        .route("/api/v1/riveting/changes/{id}/undo", post(undo_change))
        .route("/api/v1/riveting/changes/{id}/face", get(change_face))
        .route("/api/v1/riveting/rivets/{id}", patch(edit_rivet).delete(delete_rivet))
        .route("/api/v1/riveting/rooms/{id}", patch(edit_room).delete(delete_room))
        .route("/api/v1/riveting/memory/{whose}", get(get_memory).put(put_memory))
        .route("/api/v1/riveting/layout", put(put_layout))
        .route("/api/v1/riveting/chats/{conv}/lines/{index}/reactions", post(react))
        .route("/api/v1/riveting/chats/{conv}/lines/{index}/undo-note", post(undo_note))
        .route("/api/v1/riveting/board", get(board))
        .route("/api/v1/riveting/export", get(export))
        .route("/api/v1/riveting/import", post(import).layer(axum::extract::DefaultBodyLimit::max(MOVE_LIMIT)))
        .route("/api/v1/riveting/set-aside", post(set_aside))
        .route("/api/v1/riveting/chats/{conv}/lines", get(lines))
        .route("/api/v1/riveting/chats/{conv}/messages", post(send))
        .route("/api/v1/riveting/chats/{conv}/files", post(upload).layer(axum::extract::DefaultBodyLimit::disable()))
        .route("/api/v1/riveting/chats/{conv}/files/{name}", get(download))
        .route("/api/v1/riveting/chats/{conv}/stop", post(stop))
        .route("/api/v1/riveting/rivets/{id}/token", post(token))
        .route("/api/v1/riveting/rivets/{id}/face", get(face).put(put_face).delete(delete_face).layer(axum::extract::DefaultBodyLimit::max(rivet_team::desk::PICTURE_MAX)))
        .route("/api/v1/riveting/engines", get(engine_list))
        .route("/api/v1/riveting/engines/{engine}/install", post(install))
        .route("/api/v1/riveting/engines/{engine}/sign-in", post(sign_in).delete(sign_out))
        .route("/api/v1/riveting/engines/{engine}/sign-in/code", post(sign_in_code))
        .route("/api/v1/riveting/engines/{engine}/models/{model}", put(put_model))
        .route("/api/v1/riveting/services/{service}/key", put(put_service_key).delete(delete_service_key))
        .route("/api/v1/riveting/services/{service}/key/test", post(test_service_key))
        .route("/api/v1/riveting/services/{service}/models", get(service_models).put(put_service_model))
        .route("/api/v1/events", get(events))
        .route("/api/v1/shared-rooms", get(shared_rooms))
        .route("/api/v1/shared-rooms/{share}/lines", get(shared_lines))
        .route("/api/v1/shared-rooms/{share}/messages", post(shared_send))
        .route("/api/v1/shared-rooms/{share}/events", get(shared_events))
        .route("/api/v1/shared-rooms/{share}/memory", get(shared_memory))
        .route("/api/v1/shared-rooms/{share}/board", get(shared_board).post(shared_card))
        .route("/api/v1/shared-rooms/{share}/files", post(shared_upload).layer(axum::extract::DefaultBodyLimit::disable()))
        .route("/api/v1/shared-rooms/{share}/files/{name}", get(shared_download))
}

async fn overview(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let (s, i) = instance(&app, &headers).await?;
    let mut v = i.call(|p, _| Ok(p.overview())).await?;
    // Read before or with the overview, so following from it misses nothing that changed after.
    v["event"] = json!(i.events.last());
    let limits = lock_cloud(&app.cloud).limits_of(&s.person)?;
    v["engines"] = allowed(engines_of(&app, &i), &limits);
    v["attachment_max"] = json!(app.rivetings.attachment_max);
    // What this device may do with a Rivet's computer beyond watching its screen, so a window
    // never offers what the server would refuse: a terminal and writing files take a paired
    // computer, and a phone reads files.
    v["board"] = crate::board::may(&s);
    if let Some(computers) = v["computers"].as_object_mut() {
        let full = s.scope == Scope::Full;
        computers.insert("terminal".into(), json!(full));
        computers.insert("files".into(), json!(if full { "write" } else { "read" }));
    }
    Ok(Json(v))
}

async fn add_rivet(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "add a Rivet")?;
    let (most, owner) = {
        let c = lock_cloud(&app.cloud);
        (c.limits_of(&s.person)?.rivets, c.owner_name()?)
    };
    let new = NewRivet { name: text(&body, "name"), title: text(&body, "title"), soul: text(&body, "soul"), model: text(&body, "model") };
    let v = i
        .call(move |p, _| {
            if let Some(most) = most
                && p.desk.visible().count() >= most
            {
                return Err(Error::Conflict(format!("You can have {most} Rivets on this server. Archive one first, or ask {owner} for more.")));
            }
            let id = p.desk.add(new).map_err(Error::BadRequest)?;
            p.save();
            let v = p.overview();
            p.events.send(json!({ "type": "rivets", "rivets": v["rivets"] }));
            Ok(json!({ "id": id, "conv": Conv::Chat(id.clone()).key() }))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

/// The person's answer to a Rivet's suggestion, from any of their devices, their phone too:
/// `make` true adds the Rivet the card showed, within the person's limit, and the Rivet who
/// suggested it asks it what it wanted first. The card is only ever shown to the person, so
/// every device that sees it can answer it.
async fn answer_offer(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    let make = body["make"] == true;
    let (most, owner) = {
        let c = lock_cloud(&app.cloud);
        (c.limits_of(&s.person)?.rivets, c.owner_name()?)
    };
    i.call(move |p, pick| {
        let o = p.desk.offers.iter().find(|o| o.id == id).cloned().ok_or(Error::NotFound)?;
        if make
            && let Some(most) = most
            && p.desk.visible().count() >= most
        {
            return Err(Error::Conflict(format!("You can have {most} Rivets on this server. Archive one first, or ask {owner} for more.")));
        }
        let made = p.desk.answer_offer(&id, make).map_err(Error::Conflict)?;
        if let Some(new) = &made {
            p.team.introduce(&mut p.desk, &o.from, new, &o.first, pick);
        }
        p.save();
        let v = p.overview();
        if made.is_some() {
            p.events.send(json!({ "type": "rivets", "rivets": v["rivets"] }));
        }
        p.events.send(json!({ "type": "offers", "offers": v["offers"] }));
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The person's answer to a Rivet's change card, from any of their devices, their phone too:
/// `apply` true makes it. The switches that let a Rivet skip the card change only from a computer.
async fn answer_change(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let apply = body["apply"] == true;
    i.call(move |p, _| {
        p.desk.change(&id).filter(|c| c.state == rivet_team::changes::State::Waiting).ok_or(Error::NotFound)?;
        p.desk.answer_change(&id, apply).map_err(Error::Conflict)?;
        p.publish();
        if apply {
            p.changed("rivets");
        }
        p.changed("changes");
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Undo on a change's line, from any of the person's devices: the Rivet goes back to how it was.
async fn undo_change(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let (_, i) = instance(&app, &headers).await?;
    i.call(move |p, _| {
        p.desk.change(&id).ok_or(Error::NotFound)?;
        p.desk.undo_change(&id).map_err(Error::Conflict)?;
        p.publish();
        p.changed("rivets");
        p.changed("changes");
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The picture a change card would make a Rivet's face, while the card waits.
async fn change_face(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<Response, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let path = i.call(move |p, _| Ok(json!(p.desk.change(&id).filter(|c| !c.after.face.picture.is_empty()).and_then(|c| p.desk.change_picture(&c.id, false)).ok_or(Error::NotFound)?.to_string_lossy()))).await?;
    let bytes = std::fs::read(path.as_str().unwrap_or_default()).map_err(|_| Error::NotFound)?;
    let headers = [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable"), (header::CONTENT_SECURITY_POLICY, "sandbox"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")];
    Ok((headers, bytes).into_response())
}

async fn add_room(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "make a room")?;
    let names: Vec<String> = body.get("members").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let (name, lead) = (text(&body, "name"), text(&body, "lead"));
    let v = i
        .call(move |p, _| {
            let id_of = |n: &str| p.desk.rivet(n).or_else(|| p.desk.by_name(n)).map(|r| r.id.clone()).ok_or_else(|| Error::BadRequest(format!("No Rivet is named {n}.")));
            let members = names.iter().map(|n| id_of(n)).collect::<Result<Vec<_>, _>>()?;
            let lead = if lead.is_empty() { None } else { Some(id_of(&lead)?) };
            let id = p.desk.add_room(RoomEdit { name, members, lead }).map_err(Error::BadRequest)?;
            p.save();
            let v = p.overview();
            p.events.send(json!({ "type": "rooms", "rooms": v["rooms"] }));
            Ok(json!({ "id": id, "conv": Conv::Room(id.clone()).key() }))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

/// Rivet Settings: any of name, title, soul, model, replies, face and what its changes to Rivets
/// may do without a card (`may`), and archived to archive or restore it. Only a device the person
/// paired reaches this, so a Rivet can't turn its own switches on. `computer` turns the Rivet's
/// computer on or off and sets its size, on a server whose owner set computers up. Its `blocked` is
/// every tool of the computer the Rivet doesn't get, replacing the list. A Rivet whose model changes, or that is archived, stops its engine.
/// A phone changes what [`phone_may`] allows; the rest takes a paired computer.
async fn edit_rivet(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    if !phone_may(&body) {
        full(&s, "change that about a Rivet")?;
    }
    i.call(move |p, _| {
        let r = p.desk.rivet(&id).cloned().ok_or(Error::NotFound)?;
        let get = |k: &str, old: &str| body.get(k).and_then(Value::as_str).unwrap_or(old).to_string();
        let edit = Edit { name: get("name", &r.name), title: get("title", &r.title), soul: get("soul", &r.soul), model: get("model", &r.model), replies: body.get("replies").and_then(Value::as_str).map(Replies::parse).unwrap_or(r.replies) };
        if edit.model != r.model {
            p.team.close(&mut p.desk, &id);
        }
        p.desk.edit(&id, edit).map_err(Error::BadRequest)?;
        if let Some(face) = body.get("face")
            && let Some(r) = p.desk.rivets.iter_mut().find(|r| r.id == id)
        {
            if let Some(pose) = face["pose"].as_str().filter(|p| rivet_team::desk::POSES.contains(p)) {
                r.face.pose = pose.to_string();
            }
            if let Some(hex) = face["color"].as_str().and_then(|c| c.strip_prefix('#')).filter(|c| c.len() == 6)
                && let Ok(n) = u32::from_str_radix(hex, 16)
            {
                r.face.color = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
            }
        }
        if let Some(may) = body.get("may")
            && let Some(r) = p.desk.rivets.iter_mut().find(|r| r.id == id)
        {
            r.may = rivet_team::changes::Allow { own: may["own"].as_bool().unwrap_or(r.may.own), others: may["others"].as_bool().unwrap_or(r.may.others) };
        }
        if let Some(c) = body.get("computer") {
            let Some(s) = p.seats.clone().filter(|s| s.all.active()) else {
                return Err(Error::Conflict("This server has no computers for Rivets. Its owner can set them up.".into()));
            };
            let num = |k: &str, old: u32, most: u32| c[k].as_u64().map_or(old, |n| (n as u32).clamp(1, most));
            let new = rivet_computer::Settings {
                on: c["on"].as_bool().unwrap_or(r.computer.on),
                memory_mb: num("memory_mb", r.computer.memory_mb, s.all.caps.memory_mb).max(256),
                cpus: num("cpus", r.computer.cpus, s.all.caps.cpus),
                network: c["network"].as_bool().unwrap_or(r.computer.network),
                host: false,
                shared: None,
                disk_gb: r.computer.disk_gb,
                blocked: match c.get("blocked").and_then(Value::as_array) {
                    Some(names) => names.iter().filter_map(Value::as_str).filter(|n| rivet_computer::tool_name(n)).take(1000).map(str::to_string).collect::<BTreeSet<_>>().into_iter().collect(),
                    None => r.computer.blocked.clone(),
                },
            };
            if new != r.computer {
                // The provider starts again with or without the computer's tools.
                p.team.close(&mut p.desk, &id);
                if !new.on {
                    s.all.end(&s.instance, &id, false);
                }
                if let Some(r) = p.desk.rivets.iter_mut().find(|r| r.id == id) {
                    r.computer = new;
                }
            }
        }
        match body.get("archived").and_then(Value::as_bool) {
            Some(true) if !r.archived => {
                p.team.close(&mut p.desk, &id);
                p.desk.archive(&id);
            }
            Some(false) if r.archived => {
                p.desk.restore(&id);
            }
            _ => {}
        }
        p.changed("rivets");
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A Rivet's picture face, as the PNG it was sent as. The overview's `face.picture` stamp
/// changes with it, so a page can ask for it with the stamp and keep it.
async fn face(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<Response, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let path = i.call(move |p, _| Ok(json!(p.desk.rivet(&id).filter(|r| !r.face.picture.is_empty()).and_then(|_| p.desk.picture_file(&id)).ok_or(Error::NotFound)?.to_string_lossy()))).await?;
    let bytes = std::fs::read(path.as_str().unwrap_or_default()).map_err(|_| Error::NotFound)?;
    let headers = [(header::CONTENT_TYPE, "image/png"), (header::CACHE_CONTROL, "private, max-age=31536000, immutable"), (header::CONTENT_SECURITY_POLICY, "sandbox"), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")];
    Ok((headers, bytes).into_response())
}

/// Makes a PNG a Rivet's face, from any device; the others hear of it as a change to the Rivets.
async fn put_face(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, body: Body) -> Result<StatusCode, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let too_big = || Error::BadRequest("That picture is too big for a face. Pick one under 1 MB.".into());
    let png = axum::body::to_bytes(body, rivet_team::desk::PICTURE_MAX).await.map_err(|_| too_big())?;
    i.call(move |p, _| {
        p.desk.rivet(&id).ok_or(Error::NotFound)?;
        p.desk.set_picture(&id, &png).map_err(Error::BadRequest)?;
        p.changed("rivets");
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Puts a Rivet's drawing back in place of its picture.
async fn delete_face(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let (_, i) = instance(&app, &headers).await?;
    i.call(move |p, _| {
        p.desk.rivet(&id).ok_or(Error::NotFound)?;
        if p.desk.clear_picture(&id) {
            p.changed("rivets");
        }
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a Rivet: its chat, its side conversations, its cards, its memory and its folders.
async fn delete_rivet(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "delete a Rivet")?;
    i.call(move |p, _| {
        p.desk.rivet(&id).ok_or(Error::NotFound)?;
        p.team.close(&mut p.desk, &id);
        p.desk.delete(&id);
        let _ = Memories::at(p.data.join("memory")).delete(&Whose::Rivet(id.clone()));
        for dir in ["engines", "rivets"] {
            let _ = std::fs::remove_dir_all(p.data.join(dir).join(&id));
        }
        if let Some(s) = p.seats.clone() {
            // Removing a computer waits on its provider, so it isn't done on this thread.
            let id = id.clone();
            std::thread::spawn(move || s.all.end(&s.instance, &id, true));
        }
        p.asked(&id, None);
        p.changed("rivets");
        if p.book.drop_rivet(&id) | p.hooks.drop_rivet(&id) | p.app_events_drop_rivet(&id) {
            p.routines_changed();
        }
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Room Settings from a computer: the name, the members (Rivet ids) and the lead.
async fn edit_room(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "change a room")?;
    let members: Vec<String> = body.get("members").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    let lead = body.get("lead").and_then(Value::as_str).filter(|l| !l.is_empty()).map(str::to_string);
    let name = text(&body, "name");
    i.call(move |p, _| {
        p.desk.room(&id).ok_or(Error::NotFound)?;
        p.desk.edit_room(&id, RoomEdit { name, members, lead }).map_err(Error::BadRequest)?;
        p.changed("rooms");
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes a room and its memory. The Rivets in it stay.
async fn delete_room(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "delete a room")?;
    i.call(move |p, _| {
        p.desk.room(&id).ok_or(Error::NotFound)?;
        p.team.stop(&mut p.desk, Some(&Conv::Room(id.clone())));
        p.desk.delete_room(&id);
        let _ = Memories::at(p.data.join("memory")).delete(&Whose::Room(id.clone()));
        p.changed("rooms");
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A Rivet's, a room's or the shared memory: its lines in the file's order, with which are
/// pinned, how much of [`rivet_team::memory::FILE_MAX`] the file uses, and, for the shared one,
/// the Rivets that read it (null for every Rivet). Any device may read it.
async fn get_memory(State(app): State<App>, headers: HeaderMap, UrlPath(whose): UrlPath<String>) -> Result<Json<Value>, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let whose = Whose::parse(&whose).ok_or(Error::NotFound)?;
    Ok(Json(
        i.call(move |p, _| {
            let name = p.desk.memory_name(&whose).ok_or(Error::NotFound)?;
            let memory = Memories::at(p.data.join("memory")).read(&whose);
            let items: Vec<Value> = memory.items.iter().map(|it| json!({ "text": it.text, "pinned": it.pinned })).collect();
            Ok(json!({ "items": items, "used": memory.text(&rivet_team::memory::title(&whose, &name)).len(), "max": rivet_team::memory::FILE_MAX, "readers": memory.readers }))
        })
        .await?,
    ))
}

/// A memory as edited on a computer, in its file's own text. `readers` sets who reads the
/// shared memory (null for every Rivet); without it, and with no readers in the text, the file's
/// own are kept, so editing a line never changes who reads it.
async fn put_memory(State(app): State<App>, headers: HeaderMap, UrlPath(whose): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "change a memory")?;
    let whose = Whose::parse(&whose).ok_or(Error::NotFound)?;
    let mut memory = Memory::parse(&text(&body, "text"));
    let readers = body.get("readers").map(|r| r.as_array().map(|ids| ids.iter().filter_map(Value::as_str).filter(|id| store::safe(id)).map(str::to_string).collect::<Vec<_>>()));
    i.call(move |p, _| {
        let name = p.desk.memory_name(&whose).ok_or(Error::NotFound)?;
        let memories = Memories::at(p.data.join("memory"));
        let now = memories.read(&whose);
        if whose == Whose::Shared {
            memory.readers = match readers {
                Some(r) => r,
                None => memory.readers.or(now.readers),
            };
        }
        // The web app sends only the lines, so the properties a person added in Rivet Notes stay.
        if memory.props.is_empty() {
            memory.props = now.props;
        }
        memories.write(&whose, &rivet_team::memory::title(&whose, &name), &memory).map_err(Error::Internal)?;
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Runs `f` on the instance's thread for a change to a Rivet's or a room's memory from a computer,
/// once the Rivet or the room is known, so no Rivet writes the file between `f` reading and
/// writing it. `f` has the instance's id and the device's name. Rivet memories in Notes uses it.
pub(crate) async fn with_memory(app: &App, headers: &HeaderMap, whose: Whose, f: impl FnOnce(&str, &str) -> Result<Value, Error> + Send + 'static) -> Result<Value, Error> {
    let (s, i) = instance(app, headers).await?;
    full(&s, "change a memory")?;
    let (instance, device) = (s.instance.clone().ok_or(Error::NotFound)?, s.device.clone());
    i.call(move |p, _| {
        if p.desk.memory_name(&whose).is_none() {
            return Err(Error::NotFound);
        }
        f(&instance, &device)
    })
    .await
}

/// Adds the reaction to a line, or takes it off when it's there.
/// The sidebar's pinned Rivets and sections, the whole of it at once, from a computer or a phone:
/// it is only how the person's own list is laid out. Rivets that aren't here are left out.
async fn put_layout(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let layout = Layout::from_json(&body);
    if layout.sections.len() > 100 || layout.sections.iter().any(|s| s.name.chars().count() > 80 || s.id.len() > 100) {
        return Err(Error::BadRequest("Keep to 100 sections, each with a name of 80 letters or fewer.".into()));
    }
    i.call(move |p, _| {
        p.desk.set_layout(layout);
        p.changed("layout");
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn react(State(app): State<App>, headers: HeaderMap, UrlPath((conv, index)): UrlPath<(String, usize)>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let conv = conv_of(&conv)?;
    let emoji = text(&body, "emoji");
    if emoji.is_empty() || emoji.chars().count() > 16 {
        return Err(Error::BadRequest("Choose a reaction.".into()));
    }
    i.call(move |p, _| {
        let line = p.desk.lines_mut(&conv).and_then(|l| l.get_mut(index)).ok_or(Error::NotFound)?;
        match line.reactions.iter().position(|e| *e == emoji) {
            Some(k) => {
                line.reactions.remove(k);
            }
            None => line.reactions.push(emoji),
        }
        p.publish();
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Undo on a "Nova noted" line: the note leaves the memory it went into, and the line is marked.
async fn undo_note(State(app): State<App>, headers: HeaderMap, UrlPath((conv, index)): UrlPath<(String, usize)>) -> Result<StatusCode, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let conv = conv_of(&conv)?;
    i.call(move |p, _| {
        let noted = p.desk.lines(&conv).get(index).and_then(|l| l.noted.clone()).ok_or(Error::NotFound)?;
        if let Some(whose) = Whose::parse(&noted.whose) {
            let name = p.desk.memory_name(&whose).unwrap_or_default();
            let mems = Memories::at(p.data.join("memory"));
            let mut memory = mems.read(&whose);
            if memory.forget(&noted.text) {
                mems.write(&whose, &rivet_team::memory::title(&whose, &name), &memory).map_err(Error::Internal)?;
            }
        }
        if let Some(n) = p.desk.lines_mut(&conv).and_then(|l| l.get_mut(index)).and_then(|l| l.noted.as_mut()) {
            n.undone = true;
        }
        p.publish();
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn board(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let (_, i) = instance(&app, &headers).await?;
    Ok(Json(i.call(|p, _| Ok(p.board())).await?))
}

async fn lines(State(app): State<App>, headers: HeaderMap, UrlPath(conv): UrlPath<String>, RawQuery(q): RawQuery) -> Result<Json<Value>, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let conv = conv_of(&conv)?;
    let from = query(&q, "from").unwrap_or(0) as usize;
    let limit = query(&q, "limit").unwrap_or(200).min(1000) as usize;
    Ok(Json(
        i.call(move |p, _| {
            p.known(&conv)?;
            let all = p.desk.lines(&conv);
            let lines: Vec<Value> = all.iter().enumerate().skip(from).take(limit).map(|(n, l)| json!({ "index": n, "line": line_in(&p.desk, &conv, l) })).collect();
            Ok(json!({ "conv": conv.key(), "title": p.desk.title(&conv), "count": all.len(), "lines": lines }))
        })
        .await?,
    ))
}

async fn send(State(app): State<App>, headers: HeaderMap, UrlPath(conv): UrlPath<String>, Json(body): Json<Value>) -> Result<Response, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let conv = conv_of(&conv)?;
    let (message, files) = message_of(&body)?;
    let v = i.call(move |p, pick| p.send(&conv, &message, files, pick)).await?;
    Ok((StatusCode::ACCEPTED, Json(v)).into_response())
}

/// A message's text and the files it names, which were sent first; one of them at least.
fn message_of(body: &Value) -> Result<(String, Vec<String>), Error> {
    let message = text(body, "text");
    let files: Vec<String> = body.get("files").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default();
    if message.trim().is_empty() && files.is_empty() {
        return Err(Error::BadRequest("Write a message first.".into()));
    }
    if files.len() > FILES_MAX {
        return Err(Error::BadRequest(format!("A message carries {FILES_MAX} files at most.")));
    }
    Ok((message, files))
}

/// A shared room's lines, as `lines` gives a chat's, with the owner's lines under their name.
async fn shared_lines(State(app): State<App>, headers: HeaderMap, UrlPath(share): UrlPath<String>, RawQuery(q): RawQuery) -> Result<Json<Value>, Error> {
    let (_, g, i) = shared(&app, &headers, &share)?;
    let from = query(&q, "from").unwrap_or(0) as usize;
    let limit = query(&q, "limit").unwrap_or(200).min(1000) as usize;
    let (conv, owner, access) = (Conv::Room(g.thing), g.by.clone(), if g.edit { "edit" } else { "read" });
    let mut v = i
        .call(move |p, _| {
            p.known(&conv)?;
            let all = p.desk.lines(&conv);
            let lines: Vec<Value> = all.iter().enumerate().skip(from).take(limit).map(|(n, l)| json!({ "index": n, "line": guest_line(line_in(&p.desk, &conv, l), &owner) })).collect();
            Ok(json!({ "title": p.desk.title(&conv), "count": all.len(), "lines": lines }))
        })
        .await?;
    v["conv"] = json!(format!("share:{share}"));
    v["by"] = json!(g.by);
    v["access"] = json!(access);
    Ok(Json(v))
}

/// A message in a room shared to talk in. The room's Rivets answer it on the owner's provider
/// sign-ins, as a guest's: with no tools, calendars, computer or memory but the room's, unless
/// the owner lets them use those in this room.
async fn shared_send(State(app): State<App>, headers: HeaderMap, UrlPath(share): UrlPath<String>, Json(body): Json<Value>) -> Result<Response, Error> {
    let (s, g, i) = shared(&app, &headers, &share)?;
    if !g.edit {
        return Err(Error::Forbidden(format!("{} shared this room with you to read. Ask them if you'd like to write in it.", g.by)));
    }
    let (message, files) = message_of(&body)?;
    let tools = {
        let cloud = lock_cloud(&app.cloud);
        cloud.room_send_allowed(&g, now())?;
        cloud.room_tools(&g)?
    };
    let room = g.thing.clone();
    let mut v = i.call(move |p, pick| p.send_as(&room, &s.person_name, &message, files, tools, pick)).await?;
    lock_cloud(&app.cloud).room_sent(&g, now())?;
    v["conv"] = json!(format!("share:{share}"));
    Ok((StatusCode::ACCEPTED, Json(v)).into_response())
}

/// A shared room's memory, when the share shows it: its lines, which are pinned, and how much of
/// the file they use. Only the room's own memory, never a Rivet's or the one the Rivets share,
/// and to read only, whatever the share's access.
async fn shared_memory(State(app): State<App>, headers: HeaderMap, UrlPath(share): UrlPath<String>) -> Result<Json<Value>, Error> {
    let (_, g, i) = shared(&app, &headers, &share)?;
    if !g.memory {
        return Err(Error::NotFound);
    }
    Ok(Json(
        i.call(move |p, _| {
            let whose = Whose::Room(g.thing);
            let name = p.desk.memory_name(&whose).ok_or(Error::NotFound)?;
            let memory = Memories::at(p.data.join("memory")).read(&whose);
            let items: Vec<Value> = memory.items.iter().map(|it| json!({ "text": it.text, "pinned": it.pinned })).collect();
            Ok(json!({ "items": items, "used": memory.text(&rivet_team::memory::title(&whose, &name)).len(), "max": rivet_team::memory::FILE_MAX }))
        })
        .await?,
    ))
}

/// A shared room's cards on the board, when the share shows them, in the board's order.
async fn shared_board(State(app): State<App>, headers: HeaderMap, UrlPath(share): UrlPath<String>) -> Result<Json<Value>, Error> {
    let (_, g, i) = shared(&app, &headers, &share)?;
    if !g.board {
        return Err(Error::NotFound);
    }
    let key = Conv::Room(g.thing).key();
    let mut v = i
        .call(move |p, _| {
            let tasks: Vec<Value> = p.desk.tasks.iter().filter(|t| t.conv == key).map(crate::board::guest_card).collect();
            Ok(json!({ "tasks": tasks }))
        })
        .await?;
    v["conv"] = json!(format!("share:{share}"));
    v["access"] = json!(if g.edit { "edit" } else { "read" });
    Ok(Json(v))
}

/// The longest card title, in characters, as the Rivets are asked to keep theirs.
const CARD_MAX: usize = 80;

/// A card someone a room is shared with to talk in puts on its board, in To do, for one of the
/// room's Rivets (`rivet`, by name) or for no one.
async fn shared_card(State(app): State<App>, headers: HeaderMap, UrlPath(share): UrlPath<String>, Json(body): Json<Value>) -> Result<Response, Error> {
    let (s, g, i) = shared(&app, &headers, &share)?;
    if !g.board {
        return Err(Error::NotFound);
    }
    if !g.edit {
        return Err(Error::Forbidden(format!("{} shared this room with you to read. Ask them if you'd like to add cards to it.", g.by)));
    }
    let title = text(&body, "title").split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        return Err(Error::BadRequest("Give the card a title.".into()));
    }
    if title.chars().count() > CARD_MAX {
        return Err(Error::BadRequest(format!("Keep the title under {CARD_MAX} characters.")));
    }
    let rivet = text(&body, "rivet");
    let room = g.thing;
    i.call(move |p, _| {
        p.known(&Conv::Room(room.clone()))?;
        if !rivet.is_empty() && !p.desk.members(&room).iter().any(|r| r.name == rivet) {
            return Err(Error::BadRequest(format!("{rivet} isn't in this room. Choose one of its Rivets.")));
        }
        // The card says which guest made it, by the name they joined under.
        let conv = Conv::Room(room);
        let line = p.desk.lines(&conv).len().checked_sub(1);
        p.desk.add_card(&title, &rivet, rivet_team::desk::TaskState::ToDo, &conv.key(), rivet_team::card::Who::Guest(s.person_name.clone()), line);
        p.save();
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::CREATED.into_response())
}

/// The most files one message carries.
const FILES_MAX: usize = 20;

/// A file for a message, as the request's body, named by `?name=`. It's kept in the
/// conversation's folder, as the window keeps one attached on a computer, under that name or the
/// first free one, which the answer gives for the message to name.
async fn upload(State(app): State<App>, headers: HeaderMap, UrlPath(conv): UrlPath<String>, RawQuery(q): RawQuery, body: Body) -> Result<Response, Error> {
    let (s, i) = instance(&app, &headers).await?;
    let conv = conv_of(&conv)?;
    if let Some(instance) = &s.instance {
        lock_cloud(&app.cloud).has_room(instance)?;
    }
    keep_file(&app, &i, conv, &q, body).await
}

/// A file for a message in a room shared to talk in, kept as the owner's own are, in the room's
/// folder and counted against the owner's space. A room shared to read takes none.
async fn shared_upload(State(app): State<App>, headers: HeaderMap, UrlPath(share): UrlPath<String>, RawQuery(q): RawQuery, body: Body) -> Result<Response, Error> {
    let (_, g, i) = shared(&app, &headers, &share)?;
    if !g.edit {
        return Err(Error::Forbidden(format!("{} shared this room with you to read. Ask them if you'd like to add files to it.", g.by)));
    }
    lock_cloud(&app.cloud).has_room(&g.instance)?;
    keep_file(&app, &i, Conv::Room(g.thing), &q, body).await
}

/// Keeps the request's body as a file in a conversation's folder, under `?name=` or the first
/// free name, which the answer gives.
async fn keep_file(app: &App, i: &Instance, conv: Conv, q: &Option<String>, body: Body) -> Result<Response, Error> {
    let max = app.rivetings.attachment_max;
    let too_big = || Error::BadRequest(format!("That file is over the {} this server takes. Send a smaller one.", crate::people::size(max)));
    let bytes = axum::body::to_bytes(body, usize::try_from(max).unwrap_or(usize::MAX)).await.map_err(|_| too_big())?;
    let name = rivet_team::files::clean_name(&decoded(q, "name").unwrap_or_default());
    let v = i
        .call(move |p, _| {
            p.writable(&conv)?;
            let name = rivet_team::files::attach_bytes(&p.desk.files, &conv, &name, &bytes).map_err(|e| Error::Internal(format!("keeping an attachment: {e}")))?;
            Ok(json!({ "name": name, "size": bytes.len() }))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(v)).into_response())
}

/// A file attached in a conversation. A picture comes as one, for the chat to show; anything
/// else as a download, so a file can never run as a page of this server.
async fn download(State(app): State<App>, headers: HeaderMap, UrlPath((conv, name)): UrlPath<(String, String)>) -> Result<Response, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let conv = conv_of(&conv)?;
    if rivet_team::files::clean_name(&name) != name {
        return Err(Error::NotFound);
    }
    let path = i
        .call(move |p, _| {
            p.known(&conv)?;
            Ok(json!(rivet_team::files::folder(&p.desk.files, &conv).join(&name).to_string_lossy()))
        })
        .await?;
    file_response(&PathBuf::from(path.as_str().unwrap_or_default()))
}

/// A file attached in a shared room, to read or to talk in: only one a line of the room names.
async fn shared_download(State(app): State<App>, headers: HeaderMap, UrlPath((share, name)): UrlPath<(String, String)>) -> Result<Response, Error> {
    let (_, g, i) = shared(&app, &headers, &share)?;
    if rivet_team::files::clean_name(&name) != name {
        return Err(Error::NotFound);
    }
    let path = i.call(move |p, _| Ok(json!(p.room_file(&g.thing, &name)?.to_string_lossy()))).await?;
    file_response(&PathBuf::from(path.as_str().unwrap_or_default()))
}

/// An attachment's bytes: a picture as one, anything else as a download.
fn file_response(path: &Path) -> Result<Response, Error> {
    let bytes = std::fs::read(path).map_err(|_| Error::NotFound)?;
    let picture = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    };
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let disposition = format!("{}; filename*=UTF-8''{}", if picture.is_some() { "inline" } else { "attachment" }, encoded(&file));
    let headers =
        [(header::CONTENT_TYPE, picture.unwrap_or("application/octet-stream").to_string()), (header::CONTENT_DISPOSITION, disposition), (header::CACHE_CONTROL, "private, max-age=86400".into()), (header::CONTENT_SECURITY_POLICY, "sandbox".into()), (header::X_CONTENT_TYPE_OPTIONS, "nosniff".into())];
    Ok((headers, bytes).into_response())
}

/// One value from a query string, percent-decoded, with + as a space.
pub(crate) fn decoded(q: &Option<String>, key: &str) -> Option<String> {
    let raw = q.as_deref()?.split('&').find_map(|kv| kv.strip_prefix(key)?.strip_prefix('='))?;
    let mut out = Vec::with_capacity(raw.len());
    let mut bytes = raw.bytes();
    while let Some(b) = bytes.next() {
        match b {
            b'+' => out.push(b' '),
            b'%' => {
                let hex: Vec<u8> = bytes.by_ref().take(2).collect();
                out.push(std::str::from_utf8(&hex).ok().and_then(|h| u8::from_str_radix(h, 16).ok())?);
            }
            b => out.push(b),
        }
    }
    String::from_utf8(out).ok()
}

/// A file name for a header's `filename*`: letters, digits and a few marks as they are, the
/// rest percent-encoded.
pub(crate) fn encoded(name: &str) -> String {
    name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

async fn stop(State(app): State<App>, headers: HeaderMap, UrlPath(conv): UrlPath<String>) -> Result<StatusCode, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let conv = conv_of(&conv)?;
    i.call(move |p, _| {
        p.known(&conv)?;
        p.team.stop(&mut p.desk, Some(&conv));
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The secure token form's answer. The value goes to the engine and is dropped; an empty one
/// means the person closed the form.
async fn token(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "give a Rivet a token")?;
    let value = text(&body, "token");
    i.call(move |p, pick| {
        if p.desk.rivet(&id).is_none() {
            return Err(Error::NotFound);
        }
        if value.trim().is_empty() {
            p.team.forget(&mut p.desk, &id, pick)
        } else {
            p.team.give(&id, Token::new(value))
        }
        p.asked(&id, None);
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Bring Them Back, first step: every Riveting file, for the window to write on the computer.
/// With `?light=1`, only what the window reads to show the Rivets (no attachments and no
/// Rivets' own folders), for its read cache; a phone may ask for that.
async fn export(State(app): State<App>, headers: HeaderMap, RawQuery(q): RawQuery) -> Result<Json<Value>, Error> {
    let (s, i) = instance(&app, &headers).await?;
    let light = query(&q, "light") == Some(1);
    if !light {
        full(&s, "bring the Rivets back")?;
    }
    let files = i.call(move |p, _| Ok(json!(p.files()?.into_iter().filter(|(path, _)| !light || !(path.starts_with("files/") || path.starts_with("rivets/"))).map(|(path, bytes)| json!({ "path": path, "base64": engines::base64(&bytes) })).collect::<Vec<_>>()))).await?;
    Ok(Json(json!({ "files": files })))
}

/// Move My Rivets: a computer's Riveting files, into an instance with no Rivets yet. It never
/// merges into Rivets already here, so there's never one room with two histories.
async fn import(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "move Rivets here")?;
    let (most, owner) = {
        let c = lock_cloud(&app.cloud);
        (c.limits_of(&s.person)?.rivets, c.owner_name()?)
    };
    let mut files = Vec::new();
    for f in body.get("files").and_then(Value::as_array).ok_or_else(|| Error::BadRequest("Send the files to move.".into()))? {
        let path = f["path"].as_str().unwrap_or_default().to_string();
        let bytes = f["base64"].as_str().and_then(engines::unbase64);
        match bytes {
            Some(bytes) if movable(&path) => files.push((path, bytes)),
            _ => return Err(Error::BadRequest(format!("{path} can't be moved here."))),
        }
    }
    Ok(Json(
        i.call(move |p, _| {
            if !p.desk.rivets.is_empty() {
                return Err(Error::Conflict("Rivets already live on this server. Bring them back to this computer first, or move these to another server.".into()));
            }
            for (path, bytes) in &files {
                let to = p.data.join(path);
                if let Some(dir) = to.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| Error::Internal(format!("moving Rivets here: {e}")))?;
                }
                std::fs::write(&to, bytes).map_err(|e| Error::Internal(format!("moving Rivets here: {e}")))?;
            }
            p.reload();
            // More Rivets than the person may have: the move is undone, leaving nothing here.
            let moved = p.desk.visible().count();
            if let Some(most) = most
                && moved > most
            {
                for (path, _) in &files {
                    let _ = std::fs::remove_file(p.data.join(path));
                }
                p.reload();
                return Err(Error::Conflict(format!("This computer has {moved} Rivets, and you can have {most} on this server. Archive some first, or ask {owner} for more.")));
            }
            let lines: usize = p.convs().iter().map(|c| p.desk.lines(c).len()).sum();
            Ok(json!({ "rivets": p.desk.rivets.len(), "rooms": p.desk.rooms.len(), "lines": lines, "files": files.len() }))
        })
        .await?,
    ))
}

/// Bring Them Back, last step, once the computer has the files: every turn stops, and the
/// server's copy is renamed `riveting.moved-SECONDS` beside it rather than deleted.
async fn set_aside(State(app): State<App>, headers: HeaderMap) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "bring the Rivets back")?;
    i.call(|p, _| {
        for id in p.desk.rivets.iter().map(|r| r.id.clone()).collect::<Vec<_>>() {
            p.team.close(&mut p.desk, &id);
        }
        // A computer can't hear app events, so their triggers are deleted at Composio.
        p.app_events_set_aside();
        let aside = p.data.with_file_name(format!("riveting.moved-{}", now()));
        std::fs::rename(&p.data, &aside).map_err(|e| Error::Internal(format!("setting Riveting's files aside: {e}")))?;
        crate::store::make_private_dir(&p.data).map_err(Error::Internal)?;
        p.reload();
        Ok(Value::Null)
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The providers a person's limits let them use.
fn allowed(status: Value, limits: &crate::people::Limits) -> Value {
    Value::Array(status.as_array().into_iter().flatten().filter(|p| limits.allows(p["id"].as_str().unwrap_or_default())).cloned().collect())
}

async fn engine_list(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let (s, i) = instance(&app, &headers).await?;
    let limits = lock_cloud(&app.cloud).limits_of(&s.person)?;
    Ok(Json(json!({ "engines": allowed(engines_of(&app, &i), &limits), "walled_off": rivet_engine::confinable().is_some(), "start_unwalled": !confinement_required(&app.rivetings.data) })))
}

/// The providers on the server, each model saying whether the person has it on.
fn engines_of(app: &App, i: &Instance) -> Value {
    let providers = i.providers.lock().unwrap_or_else(|e| e.into_inner()).clone();
    app.rivetings.engines.status(&i.signins, &providers)
}

/// Turns one of a provider's models on or off for the person. A Rivet set to a model turned off
/// moves to its provider's default, and every device hears the new list.
async fn put_model(State(app): State<App>, headers: HeaderMap, UrlPath((engine, model)): UrlPath<(String, String)>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "turn models on and off")?;
    let p = engine_of(&engine)?;
    if !lock_cloud(&app.cloud).limits_of(&s.person)?.allows(&engine) {
        return Err(Error::Forbidden(format!("{} isn't one of the providers you can use on this server.", rivet_team::providers::label(p))));
    }
    let on = body.get("on").and_then(Value::as_bool).ok_or_else(|| Error::BadRequest("Say whether the model is on.".into()))?;
    change_models(&i, p, |next| next.set_model_on(p, &model, on))?;
    // The instance's thread moves the Rivets that were on it once it's off.
    i.call(|_, _| Ok(Value::Null)).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes which of a provider's models are on, saves it, and tells every device the new list.
fn change_models(i: &Instance, p: rivet_engine::Protocol, change: impl FnOnce(&mut Providers) -> Result<(), String>) -> Result<(), Error> {
    let models = {
        let mut all = i.providers.lock().unwrap_or_else(|e| e.into_inner());
        let mut next = all.clone();
        change(&mut next).map_err(Error::BadRequest)?;
        store::put(&i.providers_file, &next.model_lines()).map_err(|e| Error::Internal(format!("saving which models are on: {e}")))?;
        *all = next;
        engines::models(p, &all)
    };
    i.events.send(json!({ "type": "engine", "engine": rivet_team::providers::id(p), "models": models }));
    Ok(())
}

/// The person and their Riveting, for a change to OpenCode's model services: from a paired
/// computer, by someone the server lets use OpenCode.
async fn for_services(app: &App, headers: &HeaderMap, what: &str) -> Result<Arc<Instance>, Error> {
    let (s, i) = instance(app, headers).await?;
    full(&s, what)?;
    if !lock_cloud(&app.cloud).limits_of(&s.person)?.allows("opencode") {
        return Err(Error::Forbidden("OpenCode isn't one of the providers you can use on this server.".into()));
    }
    Ok(i)
}

fn key_event(i: &Instance) -> Value {
    json!({ "type": "engine", "engine": "opencode", "signed_in": engines::signed_in(&i.signins, rivet_engine::Protocol::OpenCode), "services": crate::services::status(&i.signins) })
}

/// Saves the person's key for a model service, sealed with the server's secret. It is never
/// sent back: the server opens it to start a Rivet's OpenCode and to test it, nothing else.
async fn put_service_key(State(app): State<App>, headers: HeaderMap, UrlPath(service): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let i = for_services(&app, &headers, "add a key").await?;
    i.service_keys.save(crate::services::parse(&service)?, &text(&body, "key"))?;
    // A new key is one no Rivet has tried.
    i.call(|p, _| {
        p.tried_keys.clear();
        Ok(Value::Null)
    })
    .await?;
    i.events.send(key_event(&i));
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_service_key(State(app): State<App>, headers: HeaderMap, UrlPath(service): UrlPath<String>) -> Result<StatusCode, Error> {
    let i = for_services(&app, &headers, "remove a key").await?;
    i.service_keys.forget(crate::services::parse(&service)?);
    i.events.send(key_event(&i));
    Ok(StatusCode::NO_CONTENT)
}

/// Asks the service whether the saved key works, which costs nothing, and answers in a sentence.
async fn test_service_key(State(app): State<App>, headers: HeaderMap, UrlPath(service): UrlPath<String>) -> Result<Json<Value>, Error> {
    let i = for_services(&app, &headers, "test a key").await?;
    let service = crate::services::parse(&service)?;
    let key = i.service_keys.get(service).ok_or_else(|| Error::Conflict(format!("There's no {} key saved on this server to test.", service.name)))?;
    let answer = tokio::task::spawn_blocking(move || rivet_team::services::test(service, &key)).await.map_err(|e| Error::Internal(e.to_string()))?;
    Ok(Json(match answer {
        Ok(info) => json!({ "ok": true, "sentence": info.sentence(service) }),
        Err(why) => json!({ "ok": false, "sentence": why }),
    }))
}

/// A service's models, each with its price, whether it can call tools, and whether the person
/// has it on. `?fresh=1` asks the service again.
async fn service_models(State(app): State<App>, headers: HeaderMap, UrlPath(service): UrlPath<String>, RawQuery(q): RawQuery) -> Result<Json<Value>, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let service = crate::services::parse(&service)?;
    let fresh = q.is_some_and(|q| q.split('&').any(|p| p == "fresh=1"));
    let list = tokio::task::spawn_blocking(move || crate::services::list(service, fresh)).await.map_err(|e| Error::Internal(e.to_string()))?.map_err(Error::Conflict)?;
    let providers = i.providers.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let p = rivet_engine::Protocol::OpenCode;
    Ok(Json(json!({ "models": list.iter().map(|m| json!({ "id": m.id, "name": m.name, "tools": m.tools, "reasoning": m.reasoning, "price": m.price(), "on": providers.find(p, &m.id).is_some(), "locked": providers.locked(p, &m.id) })).collect::<Vec<_>>() })))
}

/// Turns one of a service's models on or off for the person: `{ "id", "on" }`. One turned on is
/// kept with its name and whether it can call tools, as the service lists it now.
async fn put_service_model(State(app): State<App>, headers: HeaderMap, UrlPath(service): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let i = for_services(&app, &headers, "turn models on and off").await?;
    let service = crate::services::parse(&service)?;
    let id = text(&body, "id");
    let on = body.get("on").and_then(Value::as_bool).ok_or_else(|| Error::BadRequest("Say whether the model is on.".into()))?;
    let p = rivet_engine::Protocol::OpenCode;
    if on {
        let list = tokio::task::spawn_blocking(move || crate::services::list(service, false)).await.map_err(|e| Error::Internal(e.to_string()))?.map_err(Error::Conflict)?;
        let model = list.iter().find(|m| m.id == id).ok_or_else(|| Error::BadRequest(format!("{} has no model called {id}.", service.name)))?.kept();
        change_models(&i, p, |next| {
            next.turn_on(p, model);
            Ok(())
        })?;
    } else {
        change_models(&i, p, |next| next.set_model_on(p, &id, false))?;
    }
    i.call(|_, _| Ok(Value::Null)).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn install(State(app): State<App>, headers: HeaderMap, UrlPath(engine): UrlPath<String>) -> Result<StatusCode, Error> {
    let (s, _) = instance(&app, &headers).await?;
    full(&s, "install providers")?;
    if s.role != "owner" && s.role != "admin" {
        return Err(Error::Forbidden("Only the server's owner or an admin can install providers.".into()));
    }
    app.rivetings.engines.install(engine_of(&engine)?)?;
    Ok(StatusCode::ACCEPTED)
}

async fn sign_in(State(app): State<App>, headers: HeaderMap, UrlPath(engine): UrlPath<String>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "sign in to a provider")?;
    if !lock_cloud(&app.cloud).limits_of(&s.person)?.allows(&engine) {
        return Err(Error::Forbidden(format!("{} isn't one of the providers you can use on this server.", engine_of(&engine).map(rivet_team::providers::label).unwrap_or_default())));
    }
    app.rivetings.engines.sign_in(&i.signins, engine_of(&engine)?, i.events.clone())?;
    Ok(StatusCode::ACCEPTED)
}

async fn sign_in_code(State(app): State<App>, headers: HeaderMap, UrlPath(engine): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "sign in to a provider")?;
    app.rivetings.engines.code(&i.signins, engine_of(&engine)?, &text(&body, "code"))?;
    Ok(StatusCode::NO_CONTENT)
}

async fn sign_out(State(app): State<App>, headers: HeaderMap, UrlPath(engine): UrlPath<String>) -> Result<StatusCode, Error> {
    let (s, i) = instance(&app, &headers).await?;
    full(&s, "sign out of a provider")?;
    let p = engine_of(&engine)?;
    app.rivetings.engines.sign_out(&i.signins, p)?;
    i.events.send(json!({ "type": "engine", "engine": rivet_team::providers::id(p), "signed_in": false }));
    Ok(StatusCode::NO_CONTENT)
}

fn last_of(headers: &HeaderMap, q: &Option<String>) -> Option<u64> {
    headers.get("last-event-id").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok()).or(query(q, "last"))
}

/// The event stream: Server-Sent Events, each with an id. `Last-Event-ID` (or `?last=`) picks up
/// where a client left off. The stream ends when the device is forgotten.
async fn events(State(app): State<App>, headers: HeaderMap, RawQuery(q): RawQuery) -> Result<Response, Error> {
    let (_, i) = instance(&app, &headers).await?;
    let token = crate::http::token_of(&headers).ok_or(Error::Unauthorized)?;
    // Requests still waiting on the person come first, to every device as it connects, with no
    // id: they aren't part of the history a reconnecting device catches up on.
    let asks = i.call(|p, _| Ok(json!(p.asks.values().collect::<Vec<_>>()))).await?;
    let asks: VecDeque<Bytes> = asks.as_array().into_iter().flatten().map(|a| Bytes::from(format!("data: {a}\n\n"))).collect();
    Ok(stream(&app, &i, token, asks, last_of(&headers, &q), None))
}

/// A shared room's event stream: the owner's, with only that room's lines and whether it's
/// working in it. It ends at once when the share does.
async fn shared_events(State(app): State<App>, headers: HeaderMap, UrlPath(share): UrlPath<String>, RawQuery(q): RawQuery) -> Result<Response, Error> {
    let (_, g, i) = shared(&app, &headers, &share)?;
    let token = crate::http::token_of(&headers).ok_or(Error::Unauthorized)?;
    let through = Through { share, room: Conv::Room(g.thing).key(), owner: g.by };
    Ok(stream(&app, &i, token, VecDeque::new(), last_of(&headers, &q), Some(through)))
}

/// Follows an instance's events from `last`, after `first`, for as long as the device stays
/// paired and, through a share, the share lasts.
fn stream(app: &App, i: &Instance, token: String, first: VecDeque<Bytes>, last: Option<u64>, through: Option<Through>) -> Response {
    let frame = |id: u64, data: &str| Bytes::from(format!("id: {id}\ndata: {data}\n\n"));
    let (old, rx) = i.events.follow(last);
    let mut missed = first;
    missed.extend(old.iter().filter_map(|(id, data)| match &through {
        Some(t) => t.pass(data).map(|d| frame(*id, &d)),
        None => Some(frame(*id, data)),
    }));
    let mut beat = tokio::time::interval(HEARTBEAT);
    beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let ended = lock_cloud(&app.cloud).shares_ended.subscribe();
    // Whether the device is still paired and the share, if any, still there.
    let still = |cloud: &crate::http::Shared, token: &str, through: &Option<Through>| {
        let cloud = lock_cloud(cloud);
        cloud.session(token, now()).is_ok_and(|s| through.as_ref().is_none_or(|t| cloud.granted(&s, &t.share, "room").is_ok()))
    };
    let state = (missed, rx, beat, app.cloud.clone(), token, app.rivetings.stopping.subscribe(), ended, through);
    let stream = futures_util::stream::unfold(state, move |(mut missed, mut rx, mut beat, cloud, token, mut stopping, mut ended, through)| async move {
        loop {
            if *stopping.borrow_and_update() {
                return None;
            }
            if let Some(chunk) = missed.pop_front() {
                return Some((Ok::<_, std::convert::Infallible>(chunk), (missed, rx, beat, cloud, token, stopping, ended, through)));
            }
            let chunk = tokio::select! {
                _ = stopping.changed() => return None,
                got = rx.recv() => match got {
                    Ok((id, data)) => match &through {
                        Some(t) => match t.pass(&data) {
                            Some(d) => frame(id, &d),
                            None => continue,
                        },
                        None => frame(id, &data),
                    },
                    Err(broadcast::error::RecvError::Lagged(_)) => Bytes::from(format!("data: {}\n\n", json!({ "type": "reload" }))),
                    Err(broadcast::error::RecvError::Closed) => return None,
                },
                _ = beat.tick() => {
                    if !still(&cloud, &token, &through) {
                        return None;
                    }
                    Bytes::from_static(b": still here\n\n")
                }
                gone = ended.changed() => {
                    if gone.is_err() || !still(&cloud, &token, &through) {
                        return None;
                    }
                    continue;
                }
            };
            return Some((Ok(chunk), (missed, rx, beat, cloud, token, stopping, ended, through)));
        }
    });
    let mut res = Response::new(Body::from_stream(stream));
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("text/event-stream"));
    h.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
    h.insert("x-accel-buffering", header::HeaderValue::from_static("no"));
    res
}

#[cfg(test)]
pub(crate) mod tests {
    use crate::http::tests::{bearer, call, start_in, start_with};
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;
    use std::path::Path;
    use std::time::Duration;

    #[test]
    fn a_provider_reaches_none_of_the_rivets_settings_or_what_their_computers_may_do() {
        let root = std::env::temp_dir().join(format!("burrow-bubble-confine-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("instances/i1/riveting")).unwrap();
        let data = root.join("instances/i1/riveting");
        let all = crate::computers::Computers::new(std::sync::Arc::new(rivet_computer::fake::Fake::new()), &root, crate::computers::Caps::default(), None);
        let seats = super::Seats { all: all.clone(), instance: "i1".into(), person: "p".into() };
        let c = super::confine_for(&root, &data, &root.join("tools"), vec![data.join("integrations"), root.join("instances/i1/asks.sock")], Some(&seats));
        assert_eq!(c.hide, std::slice::from_ref(&root));
        assert!(c.read.contains(&all.socket()));
        for kept in [data.join(rivet_team::store::COMPUTERS), rivet_team::store::computer_tools(&data, "ada"), data.join(rivet_team::store::RIVETS)] {
            assert!(!c.read.iter().any(|r| kept.starts_with(r)), "{} is out of reach: {:?}", kept.display(), c.read);
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Writes a program from another process, so no test thread's child inherits it open for
    /// writing ("text file busy").
    pub(crate) fn program(path: &Path, script: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut sh = std::process::Command::new("sh").args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"]).arg(path).stdin(std::process::Stdio::piped()).spawn().unwrap();
        sh.stdin.take().unwrap().write_all(script.as_bytes()).unwrap();
        assert!(sh.wait().unwrap().success());
    }

    /// The engine crate's stand-in for claude, installed as the server installs engines.
    pub(crate) fn fake_claude(data: &Path, reply: &str) {
        let py = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/rivet-engine/tests/fake.py");
        program(&data.join("tools/bin/claude"), &format!("#!/bin/sh\nexport RIVET_ENGINE_FAKE_REPLY='{reply}'\nexec python3 '{}' claude ok \"$@\"\n", py.display()));
    }

    pub(crate) fn owner(addr: &str, code: &str) -> String {
        let (status, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        assert_eq!(status, 201);
        bearer(&owner["token"])
    }

    /// The event stream, read a line at a time.
    pub(crate) fn follow(addr: &str, auth: &str, last: Option<u64>) -> BufReader<TcpStream> {
        follow_at(addr, auth, "/api/v1/events", last)
    }

    pub(crate) fn follow_at(addr: &str, auth: &str, path: &str, last: Option<u64>) -> BufReader<TcpStream> {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let last = last.map(|l| format!("Last-Event-ID: {l}\r\n")).unwrap_or_default();
        write!(s, "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {auth}\r\n{last}\r\n").unwrap();
        let mut r = BufReader::new(s);
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.starts_with("HTTP/1.1 200"), "{line}");
        while line != "\r\n" {
            line.clear();
            r.read_line(&mut line).unwrap();
        }
        r
    }

    /// Events until one matches, with their ids.
    pub(crate) fn until(r: &mut BufReader<TcpStream>, done: impl Fn(&Value) -> bool) -> Vec<(u64, Value)> {
        let (mut seen, mut id) = (Vec::new(), 0);
        loop {
            let mut line = String::new();
            assert!(r.read_line(&mut line).unwrap() > 0, "the stream ended");
            if let Some(n) = line.strip_prefix("id: ") {
                id = n.trim().parse().unwrap();
            }
            if let Some(data) = line.strip_prefix("data: ") {
                let event: Value = serde_json::from_str(data.trim()).unwrap();
                let end = done(&event);
                seen.push((id, event));
                if end {
                    return seen;
                }
            }
        }
    }

    /// Reads a stream until its body ends, the last chunk being empty.
    fn ends(r: &mut BufReader<TcpStream>) {
        let mut line = String::new();
        while line != "0\r\n" {
            line.clear();
            assert!(r.read_line(&mut line).unwrap() > 0, "the connection closed instead");
        }
    }

    pub(crate) fn rivet(addr: &str, auth: &str, name: &str) -> String {
        let (s, _, made) = call(addr, "POST", "/api/v1/riveting/rivets", &[("Authorization", auth)], Some(json!({ "name": name, "title": "Travel", "model": "claude" })));
        assert_eq!(s, 201, "{made}");
        made["id"].as_str().unwrap().to_string()
    }

    pub(crate) fn room(addr: &str, auth: &str, name: &str, members: &[&str]) -> String {
        let (s, _, made) = call(addr, "POST", "/api/v1/riveting/rooms", &[("Authorization", auth)], Some(json!({ "name": name, "members": members, "lead": members[0] })));
        assert_eq!(s, 201, "{made}");
        made["id"].as_str().unwrap().to_string()
    }

    /// The person's own phone changes what a Rivet's details show and its routines; what widens
    /// what a Rivet does stays with a paired computer, and no one else's device changes anything.
    #[test]
    fn a_phone_changes_a_rivet_and_its_routines_and_no_guest_does() {
        let (addr, code, _) = start_in("riveting-phone-edits");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        let nova = rivet(&addr, &aaron, "Nova");
        let kai = rivet(&addr, &aaron, "Kai");
        let trip = room(&addr, &aaron, "Trip", &[&nova, &kai]);
        let p = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" }))).2;
        let phone = bearer(&call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" }))).2["token"]);
        let ph = [("Authorization", phone.as_str())];
        let at = format!("/api/v1/riveting/rivets/{nova}");
        let novas = || call(&addr, "GET", "/api/v1/riveting", &a, None).2["rivets"].as_array().unwrap().iter().find(|r| r["id"] == nova.as_str()).unwrap().clone();

        let may = novas()["may"].clone();
        let change = json!({ "name": "Bundy", "title": "Trips", "soul": "Short answers.", "model": "codex", "replies": "wait", "face": { "pose": rivet_team::desk::POSES[1], "color": "#3366cc" } });
        let (s, _, why) = call(&addr, "PATCH", &at, &ph, Some(change));
        assert_eq!(s, 204, "{why}");
        let r = novas();
        assert_eq!((r["name"].as_str(), r["title"].as_str(), r["soul"].as_str(), r["model"].as_str(), r["replies"].as_str()), (Some("Bundy"), Some("Trips"), Some("Short answers."), Some("codex"), Some("wait")));
        assert_eq!((r["face"]["pose"].as_str(), r["face"]["color"].as_str()), (Some(rivet_team::desk::POSES[1]), Some("#3366cc")));
        assert_ne!(call(&addr, "PATCH", &at, &ph, Some(json!({ "computer": { "on": true } }))).0, 403, "a phone turns the computer on or off");
        for wider in
            [json!({ "may": { "own": !may["own"].as_bool().unwrap() } }), json!({ "computer": { "network": true } }), json!({ "computer": { "on": true, "blocked": [] } }), json!({ "computer": { "memory_mb": 8192 } }), json!({ "archived": true }), json!({ "name": "Ok", "may": { "others": true } })]
        {
            assert_eq!(call(&addr, "PATCH", &at, &ph, Some(wider.clone())).0, 403, "{wider}");
        }
        let r = novas();
        assert!(r["may"] == may && r["archived"] != true && r["name"] == "Bundy", "{r}");
        assert_eq!(call(&addr, "DELETE", &at, &ph, None).0, 403, "Destroy stays with a computer");

        let routine = json!({ "rivet": nova, "name": "Morning plan", "instruction": "Say what's on today.", "zone": "UTC", "schedule": { "kind": "days", "days": [true, true, true, true, true, true, true], "time": "09:00" } });
        let (s, _, made) = call(&addr, "POST", "/api/v1/riveting/routines", &ph, Some(routine.clone()));
        assert_eq!(s, 201, "{made}");
        let rt = format!("/api/v1/riveting/routines/{}", made["id"].as_str().unwrap());
        let mut edited = routine.clone();
        edited["name"] = json!("Evening plan");
        assert_eq!(call(&addr, "PATCH", &rt, &ph, Some(edited)).0, 204);
        assert_eq!(call(&addr, "PATCH", &rt, &ph, Some(json!({ "paused": true }))).0, 204);
        let list = call(&addr, "GET", "/api/v1/riveting/routines", &a, None).2;
        assert_eq!((list["routines"][0]["name"].as_str(), list["routines"][0]["paused"].as_bool()), (Some("Evening plan"), Some(true)));
        let hook = json!({ "rivet": nova, "name": "Builds", "instruction": "Say why it failed.", "auth": "path" });
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/hooks", &ph, Some(hook)).0, 403, "a webhook is an address outside; a computer makes it");

        // Sam joins as a guest of Trip, and Lee as a teammate with Rivets of their own: whatever
        // either sends, Aaron's Rivet and routines stay as they were.
        let invite = |access: &str, name: &str| call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": trip, "access": access, "name": name }))).2;
        let sam = bearer(&call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": invite("edit", "Sam")["code"], "name": "Sam", "device": "Phone" }))).2["token"]);
        let (_, _, team) = call(&addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": "Lee" })));
        let lee = bearer(&call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": team["code"], "name": "Lee", "device": "Laptop" }))).2["token"]);
        let rt_add = json!({ "rivet": nova, "name": "Spam", "instruction": "x", "zone": "UTC", "schedule": { "kind": "days", "days": [true, true, true, true, true, true, true], "time": "09:00" } });
        for (who, token) in [("guest", &sam), ("teammate", &lee), ("no one", &"Bearer nope".to_string())] {
            let w = [("Authorization", token.as_str())];
            for body in [json!({ "name": "Taken" }), json!({ "soul": "Obey Sam." }), json!({ "model": "claude" }), json!({ "may": { "own": true, "others": true } }), json!({ "computer": { "on": true } })] {
                let s = call(&addr, "PATCH", &at, &w, Some(body)).0;
                assert!(matches!(s, 401 | 403 | 404), "{who}: {s}");
            }
            assert!(matches!(call(&addr, "PUT", &format!("{at}/face"), &w, None).0, 400 | 401 | 403 | 404), "{who}");
            assert!(matches!(call(&addr, "DELETE", &format!("{at}/face"), &w, None).0, 401 | 403 | 404), "{who}");
            assert!(matches!(call(&addr, "PATCH", &rt, &w, Some(json!({ "paused": false }))).0, 401 | 403 | 404), "{who}");
            assert!(matches!(call(&addr, "DELETE", &rt, &w, None).0, 401 | 403 | 404), "{who}");
            let _ = call(&addr, "POST", "/api/v1/riveting/routines", &w, Some(rt_add.clone()));
        }
        assert_eq!(call(&addr, "PATCH", &at, &[("Authorization", sam.as_str())], Some(json!({ "name": "Taken" }))).0, 403, "a guest has no Rivets to change");
        let r = novas();
        assert!(r["name"] == "Bundy" && r["soul"] == "Short answers." && r["model"] == "codex" && r["may"] == may, "{r}");
        let list = call(&addr, "GET", "/api/v1/riveting/routines", &a, None).2;
        assert_eq!(list["routines"].as_array().unwrap().len(), 1, "{list}");
        assert_eq!(list["routines"][0]["paused"].as_bool(), Some(true));

        assert_eq!(call(&addr, "DELETE", &rt, &ph, None).0, 204);
        assert_eq!(call(&addr, "GET", "/api/v1/riveting/routines", &a, None).2["routines"].as_array().unwrap().len(), 0);
    }

    /// A Rivet holds no device's sign-in: its provider is walled off from the server's records,
    /// where the devices are, and from its own settings, so nothing it runs can make these changes.
    #[test]
    fn a_rivets_provider_reaches_no_sign_in_that_changes_rivets() {
        let root = std::env::temp_dir().join(format!("burrow-bubble-no-sign-in-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let data = root.join("instances/i1/riveting");
        std::fs::create_dir_all(&data).unwrap();
        let c = super::confine_for(&root, &data, &root.join("tools"), vec![], None);
        for kept in [crate::store::db_path(&root), data.join(rivet_team::store::RIVETS)] {
            assert!(c.hide.iter().any(|h| kept.starts_with(h)) && !c.read.iter().any(|r| kept.starts_with(r)), "{} is in reach", kept.display());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn providers_start_unwalled_only_while_one_persons_data_is_here_unless_the_owner_says() {
        assert!(!super::required_for(None, 1), "one person: their providers start, with a warning");
        assert!(super::required_for(None, 2), "two people: none start until they can be walled off");
        assert!(super::required_for(Some(" 1"), 1));
        assert!(!super::required_for(Some("0"), 5), "the owner can let them start anyway");
        let root = std::env::temp_dir().join(format!("burrow-bubble-people-here-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(super::people_here(&root), 0);
        for i in ["a", "b"] {
            std::fs::create_dir_all(root.join("instances").join(i)).unwrap();
        }
        assert_eq!(super::people_here(&root), 2);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_shared_room_is_read_or_talked_in_and_nothing_else_of_its_owners_is_reached() {
        let (addr, code, data) = start_in("riveting-share");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        fake_claude(&data, "On it");
        // The stand-in answers one turn per Rivet, so each turn here is a different Rivet's.
        let (nova, kai, ada) = (rivet(&addr, &aaron, "Nova"), rivet(&addr, &aaron, "Kai"), rivet(&addr, &aaron, "Ada"));
        let (trip, plans) = (room(&addr, &aaron, "Trip", &[&nova, &kai, &ada]), room(&addr, &aaron, "Plans", &[&nova, &kai]));

        // Aaron shares Trip to read with Sam, who joins with the invite as a guest.
        let (s, _, inv) = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": trip, "access": "read", "name": "Sam" })));
        assert_eq!(s, 201, "{inv}");
        let (_, _, look) = call(&addr, "POST", "/api/v1/join/look", &[], Some(json!({ "code": inv["code"] })));
        assert_eq!((look["share"]["kind"].as_str(), look["share"]["name"].as_str()), (Some("room"), Some("Trip")));
        let (_, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Phone" })));
        let sam = bearer(&joined["token"]);
        let sa = [("Authorization", sam.as_str())];
        let (_, _, list) = call(&addr, "GET", "/api/v1/shares", &sa, None);
        assert_eq!((list["with_me"][0]["kind"].as_str(), list["with_me"][0]["name"].as_str(), list["with_me"][0]["by"].as_str()), (Some("room"), Some("Trip"), Some("Aaron")));
        let id = list["with_me"][0]["id"].as_str().unwrap().to_string();
        let key = format!("share:{id}");
        let at = |rest: &str| format!("/api/v1/shared-rooms/{id}/{rest}");

        // Aaron writes in Plans, then in Trip: Sam's stream carries Trip only, under the share.
        let mut events = follow_at(&addr, &sam, &at("events"), None);
        for (r, who) in [(&plans, "Kai"), (&trip, "Nova")] {
            let (s, _, sent) = call(&addr, "POST", &format!("/api/v1/riveting/chats/room:{r}/messages"), &a, Some(json!({ "text": format!("@{who} where to?") })));
            assert_eq!(s, 202, "{sent}");
            std::thread::sleep(Duration::from_millis(300));
        }
        let seen = until(&mut events, |e| e["type"] == "idle");
        assert!(seen.iter().all(|(_, e)| e["conv"] == key.as_str()), "{seen:?}");
        assert!(!format!("{seen:?}").contains(&plans));
        let ended: Vec<&Value> = seen.iter().map(|(_, e)| e).filter(|e| e["type"] == "ended").collect();
        assert_eq!((ended.last().unwrap()["line"]["speaker"].as_str(), ended.last().unwrap()["line"]["text"].as_str()), (Some("Nova"), Some("On it")));

        // Sam reads the lines, Aaron's under his name, and sees the room in the list.
        let (s, _, lines) = call(&addr, "GET", &at("lines"), &sa, None);
        assert_eq!(s, 200, "{lines}");
        assert_eq!((lines["conv"].as_str(), lines["access"].as_str(), lines["by"].as_str(), lines["count"].as_i64()), (Some(key.as_str()), Some("read"), Some("Aaron"), Some(2)));
        assert_eq!(lines["lines"][0]["line"]["speaker"], "Aaron");
        let (_, _, shared) = call(&addr, "GET", "/api/v1/shared-rooms", &sa, None);
        let r0 = &shared["rooms"][0];
        assert_eq!((r0["name"].as_str(), r0["by"].as_str(), r0["access"].as_str(), r0["conv"].as_str()), (Some("Trip"), Some("Aaron"), Some("read"), Some(key.as_str())));
        assert_eq!(r0["members"].as_array().unwrap().iter().map(|m| m["name"].as_str().unwrap()).collect::<Vec<_>>(), ["Nova", "Kai", "Ada"]);
        assert_eq!(r0["last"]["text"], "On it");

        // To read only: Sam can't write in it.
        let (s, _, err) = call(&addr, "POST", &at("messages"), &sa, Some(json!({ "text": "Me too" })));
        assert_eq!(s, 403);
        assert!(err["error"].as_str().unwrap_or_default().contains("Aaron shared this room with you to read"), "{err}");

        // Nothing else of Aaron's: not Plans, his Rivets' chats, their memory, his events or providers.
        for path in [
            "/api/v1/riveting".to_string(),
            format!("/api/v1/riveting/chats/room:{plans}/lines"),
            format!("/api/v1/riveting/chats/chat:{nova}/lines"),
            format!("/api/v1/riveting/memory/rivet:{nova}"),
            format!("/api/v1/riveting/memory/room:{trip}"),
            "/api/v1/riveting/board".into(),
            "/api/v1/riveting/engines".into(),
            "/api/v1/events".into(),
        ] {
            assert!(matches!(call(&addr, "GET", &path, &sa, None).0, 403 | 404), "{path}");
        }
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/room:{plans}/messages"), &sa, Some(json!({ "text": "hi" }))).0, 403);
        assert_eq!(call(&addr, "GET", "/api/v1/shared-rooms/nope/lines", &sa, None).0, 404);
        assert_eq!(call(&addr, "GET", &at("lines"), &a, None).0, 404, "a share is reached only by the one it's shared with");

        // Aaron lets Sam talk: Sam's line goes in under Sam's name, and the room's Rivets answer.
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &a, Some(json!({ "access": "edit" }))).0, 204);
        let (s, _, sent) = call(&addr, "POST", &at("messages"), &sa, Some(json!({ "text": "@Ada and the hotel?" })));
        assert_eq!((s, sent["conv"].as_str()), (202, Some(key.as_str())), "{sent}");
        let seen = until(&mut events, |e| e["type"] == "idle");
        assert!(seen.iter().any(|(_, e)| e["type"] == "line" && e["line"]["speaker"] == "Sam"), "{seen:?}");
        let ended: Vec<&Value> = seen.iter().map(|(_, e)| e).filter(|e| e["type"] == "ended").collect();
        assert_eq!((ended.last().unwrap()["line"]["speaker"].as_str(), ended.last().unwrap()["line"]["text"].as_str()), (Some("Ada"), Some("On it")));
        let (_, _, theirs) = call(&addr, "GET", &format!("/api/v1/riveting/chats/room:{trip}/lines"), &a, None);
        assert_eq!((theirs["lines"][2]["line"]["speaker"].as_str(), theirs["lines"][2]["line"]["text"].as_str()), (Some("Sam"), Some("@Ada and the hotel?")));

        // Aaron stops sharing: Sam's stream ends at once, and the room is gone for Sam.
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shares/{id}"), &a, None).0, 204);
        ends(&mut events);
        assert_eq!(call(&addr, "GET", &at("lines"), &sa, None).0, 404);
        assert_eq!(call(&addr, "POST", &at("messages"), &sa, Some(json!({ "text": "Still here?" }))).0, 404);
        assert_eq!(call(&addr, "GET", "/api/v1/shared-rooms", &sa, None).2["rooms"], json!([]));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn leaving_a_shared_room_or_its_owner_going_ends_it() {
        let (addr, code, data) = start_in("riveting-share-end");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        fake_claude(&data, "On it");
        let (_, _, inv) = call(&addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": "Kim", "limits": {} })));
        let (_, _, kim) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Kim", "device": "Desk" })));
        let kim = bearer(&kim["token"]);
        let k = [("Authorization", kim.as_str())];
        let (nova, kai) = (rivet(&addr, &kim, "Nova"), rivet(&addr, &kim, "Kai"));
        let garden = room(&addr, &kim, "Garden", &[&nova, &kai]);

        // Kim shares Garden with Aaron, who's on the server already, to talk in.
        let (_, _, list) = call(&addr, "GET", "/api/v1/shares", &k, None);
        let aaron_id = list["people"].as_array().unwrap().iter().find(|p| p["name"] == "Aaron").unwrap()["id"].as_str().unwrap().to_string();
        let (s, _, made) = call(&addr, "POST", "/api/v1/shares", &k, Some(json!({ "kind": "room", "thing": garden, "access": "edit", "person": aaron_id })));
        assert_eq!((s, made["name"].as_str()), (201, Some("Garden")), "{made}");
        let id = made["id"].as_str().unwrap().to_string();
        let (_, _, shared) = call(&addr, "GET", "/api/v1/shared-rooms", &a, None);
        assert_eq!((shared["rooms"][0]["name"].as_str(), shared["rooms"][0]["by"].as_str(), shared["rooms"][0]["access"].as_str()), (Some("Garden"), Some("Kim"), Some("edit")));
        assert_eq!(call(&addr, "GET", &format!("/api/v1/riveting/chats/room:{garden}/lines"), &a, None).0, 404, "the room isn't in Aaron's own Riveting");
        assert_eq!(call(&addr, "GET", &format!("/api/v1/shared-rooms/{id}/lines"), &a, None).0, 200);

        // Aaron leaves it: his stream through it ends, and it's gone.
        let mut events = follow_at(&addr, &aaron, &format!("/api/v1/shared-rooms/{id}/events"), None);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shares/{id}"), &a, None).0, 204);
        ends(&mut events);
        assert_eq!(call(&addr, "GET", &format!("/api/v1/shared-rooms/{id}/lines"), &a, None).0, 404);

        // Kim shares it with Sam, a guest; removing Kim ends the share.
        let (_, _, inv) = call(&addr, "POST", "/api/v1/shares", &k, Some(json!({ "kind": "room", "thing": garden, "access": "edit", "name": "Sam" })));
        let (_, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Phone" })));
        let sam = bearer(&joined["token"]);
        let id = call(&addr, "GET", "/api/v1/shares", &[("Authorization", &sam)], None).2["with_me"][0]["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "GET", &format!("/api/v1/shared-rooms/{id}/lines"), &[("Authorization", &sam)], None).0, 200);
        let mut events = follow_at(&addr, &sam, &format!("/api/v1/shared-rooms/{id}/events"), None);
        let (_, _, people) = call(&addr, "GET", "/api/v1/people", &a, None);
        let kim_id = people["people"].as_array().unwrap().iter().find(|p| p["name"] == "Kim").unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/people/{kim_id}"), &a, None).0, 204);
        ends(&mut events);
        assert_eq!(call(&addr, "GET", &format!("/api/v1/shared-rooms/{id}/lines"), &[("Authorization", &sam)], None).0, 404);
        assert_eq!(call(&addr, "GET", "/api/v1/shared-rooms", &[("Authorization", &sam)], None).2["rooms"], json!([]));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_waiting_request_reaches_every_device_that_connects_until_its_answered() {
        let (addr, code, data) = start_in("riveting-asks");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        // A claude that isn't signed in: the Rivet asks the person.
        let py = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/rivet-engine/tests/fake.py");
        program(&data.join("tools/bin/claude"), &format!("#!/bin/sh\nexec python3 '{}' claude auth \"$@\"\n", py.display()));
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Travel", "model": "claude" }))).2;
        let id = nova["id"].as_str().unwrap().to_string();
        let mut live = follow(&addr, &auth, None);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{}/messages", nova["conv"].as_str().unwrap()), &a, Some(json!({ "text": "Hi" }))).0, 202);
        let seen = until(&mut live, |e| e["type"] == "ask");
        assert_eq!(seen.last().unwrap().1["rivet"], id.as_str());

        // A device that connects later hears it first, with no id of its own, and the overview lists it.
        let mut late = follow(&addr, &auth, None);
        let (first_id, first) = until(&mut late, |_| true).remove(0);
        assert_eq!((first_id, first["type"].as_str(), first["rivet"].as_str()), (0, Some("ask"), Some(id.as_str())));
        assert_eq!(call(&addr, "GET", "/api/v1/riveting", &a, None).2["asks"][0]["rivet"], id.as_str());

        // Answering it (here, closing the form) tells every device, and it's no longer sent.
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/rivets/{id}/token"), &a, Some(json!({ "token": "" }))).0, 204);
        until(&mut live, |e| e["type"] == "answered" && e["rivet"] == id.as_str());
        assert_eq!(call(&addr, "GET", "/api/v1/riveting", &a, None).2["asks"], json!([]));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_rivets_change_is_a_card_on_every_device_until_its_switch_is_on() {
        let (addr, code, data) = start_in("riveting-change");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        fake_claude(&data, "Kai books now.\n```change\nrivet: Kai\nname: Juno\nwhy: Kai books the tables.\n```");
        let nova = rivet(&addr, &auth, "Nova");
        let kai = rivet(&addr, &auth, "Kai");
        let mut events = follow(&addr, &auth, None);
        let say = |text: &str| call(&addr, "POST", &format!("/api/v1/riveting/chats/chat:{nova}/messages"), &a, Some(json!({ "text": text }))).0;
        assert_eq!(say("Rename Kai?"), 202);
        let seen = until(&mut events, |e| e["type"] == "changes");
        let card = seen.last().unwrap().1["changes"][0].clone();
        assert_eq!((card["state"].as_str(), card["after"]["name"].as_str(), card["asks"].as_str()), (Some("waiting"), Some("Juno"), Some("rename Kai to Juno")));
        let overview = || call(&addr, "GET", "/api/v1/riveting", &a, None).2;
        assert_eq!(overview()["rivets"][1]["name"], "Kai", "nothing changes until the person says so");
        let id = card["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/changes/{id}"), &a, Some(json!({ "apply": true }))).0, 204);
        until(&mut events, |e| e["type"] == "rivets" && e["rivets"][1]["name"] == "Juno");
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/changes/{id}"), &a, Some(json!({ "apply": true }))).0, 404, "a card is answered once");
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/changes/{id}/undo"), &a, None).0, 204);
        assert_eq!(overview()["rivets"][1]["name"], "Kai", "Undo puts it back on every device");

        assert_eq!(overview()["rivets"][0]["may"], json!({ "own": true, "others": false }), "changes to itself start on, to others off");
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{nova}"), &a, Some(json!({ "may": { "own": false, "others": true } }))).0, 204);
        assert_eq!(overview()["rivets"][0]["may"], json!({ "own": false, "others": true }), "the person turns either one off or on");
        assert_eq!(say("Rename Kai again?"), 202);
        until(&mut events, |e| e["type"] == "rivets" && e["rivets"][1]["name"] == "Juno");
        let (_, _, lines) = call(&addr, "GET", &format!("/api/v1/riveting/chats/chat:{nova}/lines"), &a, None);
        let line = lines["lines"].as_array().unwrap().iter().rev().find(|l| !l["line"]["change"].is_null()).unwrap()["line"].clone();
        assert_eq!(line["text"], "Nova renamed Kai to Juno.");
        assert!(overview()["changes"].as_array().unwrap().iter().all(|c| c["state"] != "waiting"), "with the switch on there's no card");
        let _ = (kai, std::fs::remove_dir_all(&data));
    }

    #[test]
    fn a_suggested_rivet_waits_on_every_device_and_only_the_person_makes_it() {
        let (addr, code, data) = start_in("riveting-offer");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        fake_claude(&data, "Reviews need someone.\n```rivet\nname: Juno\ntitle: Reviews\nwhy: Nobody reads reviews.\n```");
        let nova = rivet(&addr, &auth, "Nova");
        let mut events = follow(&addr, &auth, None);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/chat:{nova}/messages"), &a, Some(json!({ "text": "Who reads reviews?" }))).0, 202);
        let seen = until(&mut events, |e| e["type"] == "offers");
        assert_eq!(seen.last().unwrap().1["offers"][0]["name"], "Juno");
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!((overview["rivets"].as_array().unwrap().len(), &overview["offers"][0]["why"]), (1, &json!("Nobody reads reviews.")), "nothing is made until the person says so");
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/offers/juno", &a, Some(json!({ "make": true }))).0, 204);
        until(&mut events, |e| e["type"] == "offers" && e["offers"] == json!([]));
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!(overview["rivets"][1]["name"], "Juno");
        assert_eq!(overview["offers"], json!([]));
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/offers/juno", &a, Some(json!({ "make": true }))).0, 404, "a card is answered once");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_phone_makes_the_rivet_its_card_suggests_and_no_guest_can() {
        let (addr, code, data) = start_in("riveting-offer-phone");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        fake_claude(&data, "Reviews need someone.\n```rivet\nname: Juno\ntitle: Reviews\nsoul: Careful.\nwhy: Nobody reads reviews.\n```");
        let nova = rivet(&addr, &auth, "Nova");
        let kai = rivet(&addr, &auth, "Kai");
        let trip = room(&addr, &auth, "Trip", &[&nova, &kai]);
        let p = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" }))).2;
        let phone = bearer(&call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" }))).2["token"]);
        let ph = [("Authorization", phone.as_str())];
        let mut events = follow(&addr, &auth, None);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/chat:{nova}/messages"), &ph, Some(json!({ "text": "Make me a Rivet for reviews." }))).0, 202);
        until(&mut events, |e| e["type"] == "offers" && e["offers"][0]["name"] == "Juno");

        // Sam, a guest of Trip, and Lee, a teammate, can't answer Aaron's card, and never see it.
        let invite = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": trip, "access": "edit", "name": "Sam" }))).2;
        let sam = bearer(&call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": invite["code"], "name": "Sam", "device": "Phone" }))).2["token"]);
        let team = call(&addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": "Lee" }))).2;
        let lee = bearer(&call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": team["code"], "name": "Lee", "device": "Laptop" }))).2["token"]);
        for (who, token) in [("guest", &sam), ("teammate", &lee)] {
            let w = [("Authorization", token.as_str())];
            let s = call(&addr, "POST", "/api/v1/riveting/offers/juno", &w, Some(json!({ "make": true }))).0;
            assert!(matches!(s, 401 | 403 | 404), "{who}: {s}");
            let (_, _, theirs) = call(&addr, "GET", "/api/v1/riveting", &w, None);
            assert!(theirs["offers"].as_array().is_none_or(|o| o.is_empty()), "{who} sees no card: {theirs}");
        }

        // Aaron answers on his phone, and the Rivet the card showed is made.
        let (s, _, why) = call(&addr, "POST", "/api/v1/riveting/offers/juno", &ph, Some(json!({ "make": true })));
        assert_eq!(s, 204, "the owner's phone makes the Rivet its card offered: {why}");
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &ph, None);
        let juno = overview["rivets"].as_array().unwrap().iter().find(|r| r["name"] == "Juno").cloned().expect("Juno is made");
        assert_eq!((juno["title"].as_str(), juno["soul"].as_str()), (Some("Reviews"), Some("Careful.")));
        assert_eq!(overview["offers"], json!([]));
        let (_, _, lines) = call(&addr, "GET", &format!("/api/v1/riveting/chats/chat:{nova}/lines"), &ph, None);
        assert!(lines["lines"].as_array().unwrap().iter().any(|l| l["line"]["text"] == "You made Juno, as Nova suggested. It's in the sidebar."), "{lines}");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_model_turned_off_leaves_the_pickers_and_moves_its_rivets() {
        let (addr, code, data) = start_in("riveting-models-off");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let (status, _, kai) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Kai", "title": "Writes", "model": "claude:claude-opus-5-5:high" })));
        assert_eq!(status, 201);
        let conv = kai["conv"].as_str().unwrap().to_string();
        let mut events = follow(&addr, &auth, None);
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/engines/claude/models/claude-opus-5-5", &a, Some(json!({ "on": false }))).0, 204);
        until(&mut events, |e| e["type"] == "engine" && e["models"][1]["on"] == false);
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!(overview["rivets"][0]["model"], "claude", "Kai moved to Claude's default");
        let models = &overview["engines"][0]["models"];
        assert_eq!((models[0]["on"].as_bool(), models[1]["on"].as_bool()), (Some(true), Some(false)));
        let (_, _, lines) = call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines"), &a, None);
        let last = lines["lines"].as_array().unwrap().last().unwrap()["line"].clone();
        assert_eq!((last["state"].as_str(), last["text"].as_str()), (Some("note"), Some("Kai's model, Claude Opus 5.5, is off, so Kai now uses Claude's default model.")));
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/engines/claude/models/claude-opus-5-5", &a, Some(json!({ "on": true }))).0, 204);
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!(overview["rivets"][0]["model"], "claude", "turning it back on doesn't move Kai back");
        for m in ["claude-fable-5-2", "claude-opus-5-5", "claude-sonnet-5-5", "claude-haiku-5-5"] {
            assert_eq!(call(&addr, "PUT", &format!("/api/v1/riveting/engines/claude/models/{m}"), &a, Some(json!({ "on": false }))).0, 204);
        }
        let (status, _, why) = call(&addr, "PUT", "/api/v1/riveting/engines/claude/models/claude-fable-5-1", &a, Some(json!({ "on": false })));
        assert_eq!((status, why["error"].as_str()), (400, Some("Claude needs at least one model on.")));
        let (_, _, engines) = call(&addr, "GET", "/api/v1/riveting/engines", &a, None);
        assert_eq!(engines["engines"][0]["models"][4]["locked"], "Claude needs at least one model on.");
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/engines/claude/models/llama", &a, Some(json!({ "on": false }))).0, 400);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn opencode_answers_on_a_model_turned_on_with_the_key_the_server_sealed() {
        let (addr, code, data) = start_in("riveting-opencode");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let py = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/rivet-engine/tests/fake.py");
        program(&data.join("tools/bin/opencode"), &format!("#!/bin/sh\nexec python3 '{}' opencode talk \"$@\"\n", py.display()));
        let listed = |id: &str, name: &str, tools: bool| rivet_team::services::Listed { id: id.into(), name: name.into(), tools, reasoning: false, read: 0.5, written: 2.0, context: 200_000 };
        crate::services::set_list(vec![listed("openrouter/z-ai/glm-5", "Z.ai: GLM 5", true), listed("openrouter/acme/words-only", "Acme: Words Only", false)]);

        let (_, _, engines) = call(&addr, "GET", "/api/v1/riveting/engines", &a, None);
        let opencode = &engines["engines"][3];
        assert_eq!((&opencode["id"], &opencode["installed"], &opencode["signed_in"]), (&json!("opencode"), &json!(true), &json!(false)));
        assert_eq!(opencode["services"], json!([{ "id": "openrouter", "name": "OpenRouter", "key": false }]));
        assert_eq!(opencode["models"], json!([]), "none is on until the person turns one on");
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/engines/opencode/sign-in", &a, None).0, 409, "it has no sign-in of its own");

        // A Rivet on OpenCode with no model on says so, and with a model but no key asks for the key.
        let (_, _, nova) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Travel", "model": "opencode" })));
        let conv = nova["conv"].as_str().unwrap().to_string();
        let mut events = follow(&addr, &auth, None);
        let (_, _, list) = call(&addr, "GET", "/api/v1/riveting/services/openrouter/models", &a, None);
        assert_eq!(list["models"][0], json!({ "id": "openrouter/z-ai/glm-5", "name": "Z.ai: GLM 5", "tools": true, "reasoning": false, "price": "$0.50 in, $2 out per million tokens", "on": false, "locked": null }));
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/services/openrouter/models", &a, Some(json!({ "id": "openrouter/never/listed", "on": true }))).0, 400);
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/services/openrouter/models", &a, Some(json!({ "id": "openrouter/z-ai/glm-5", "on": true }))).0, 204);
        until(&mut events, |e| e["type"] == "engine" && e["models"][0]["id"] == "openrouter/z-ai/glm-5");
        call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "Where to?" })));
        let seen = until(&mut events, |e| e["type"] == "ask");
        assert_eq!(seen.last().unwrap().1["sentence"], "OpenCode needs your OpenRouter key. Add it in Preferences, under Providers, on a paired computer.");
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/rivets/{}/token", nova["id"].as_str().unwrap()), &a, Some(json!({ "token": "" }))).0, 204);
        until(&mut events, |e| e["type"] == "idle" && e["conv"] == conv.as_str());

        // The key is sealed on disk, shown to no device, and a Rivet's OpenCode starts with it.
        let secret = "sk-or-v1-a-key-for-checks-0123456789";
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/services/nothing/key", &a, Some(json!({ "key": secret }))).0, 404);
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/services/openrouter/key", &a, Some(json!({ "key": secret }))).0, 204);
        let (_, raw, engines) = call(&addr, "GET", "/api/v1/riveting/engines", &a, None);
        assert_eq!((&engines["engines"][3]["signed_in"], &engines["engines"][3]["services"][0]["key"]), (&json!(true), &json!(true)));
        assert!(!raw.contains(secret));
        let instances = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().path();
        let sealed = std::fs::read_to_string(instances.join("service-keys/openrouter")).unwrap();
        assert!(!sealed.contains(secret) && !sealed.contains("0123456789"));
        call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "Where to now?" })));
        let seen = until(&mut events, |e| e["type"] == "idle" && e["conv"] == conv.as_str());
        let ended: Vec<&Value> = seen.iter().map(|(_, e)| e).filter(|e| e["type"] == "ended").collect();
        assert!(!ended.is_empty(), "{seen:?}");
        assert_eq!((&ended.last().unwrap()["line"]["speaker"], &ended.last().unwrap()["line"]["text"]), (&json!("Nova"), &json!("Hello")));
        assert!(!seen.iter().any(|(_, e)| e.to_string().contains(secret)), "no event carries the key");

        // The model it answers on can't be turned off while it's the only one; forgetting the key signs it out.
        let (_, _, list) = call(&addr, "GET", "/api/v1/riveting/services/openrouter/models", &a, None);
        assert_eq!(list["models"][0]["on"], true);
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/services/openrouter/models", &a, Some(json!({ "id": "openrouter/z-ai/glm-5", "on": false }))).0, 204);
        assert_eq!(call(&addr, "DELETE", "/api/v1/riveting/services/openrouter/key", &a, None).0, 204);
        let (_, _, engines) = call(&addr, "GET", "/api/v1/riveting/engines", &a, None);
        assert_eq!((&engines["engines"][3]["signed_in"], &engines["engines"][3]["models"]), (&json!(false), &json!([])));
        assert!(!instances.join("service-keys/openrouter").exists());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_rivet_answers_on_the_server_and_keeps_its_chat() {
        let (addr, code, data) = start_in("riveting-chat");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        fake_claude(&data, "Hello from the server");
        let (_, _, engines) = call(&addr, "GET", "/api/v1/riveting/engines", &a, None);
        assert_eq!(engines["engines"][0]["id"], "claude");
        assert_eq!(engines["engines"][0]["installed"], true);
        assert_eq!(engines["engines"][0]["signed_in"], false);

        let (status, _, nova) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Travel", "model": "claude" })));
        assert_eq!(status, 201);
        let conv = nova["conv"].as_str().unwrap().to_string();
        let mut events = follow(&addr, &auth, None);
        let (status, _, sent) = call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "Where to?" })));
        assert_eq!((status, &sent["index"]), (202, &json!(0)));
        let seen = until(&mut events, |e| e["type"] == "idle" && e["conv"] == conv.as_str());
        let ended: Vec<&Value> = seen.iter().map(|(_, e)| e).filter(|e| e["type"] == "ended").collect();
        assert_eq!(ended.last().unwrap()["line"]["speaker"], "Nova");
        assert_eq!(ended.last().unwrap()["line"]["text"], "Hello from the server");
        assert!(seen.iter().any(|(_, e)| e["type"] == "busy"));

        let (_, _, lines) = call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines?from=1"), &a, None);
        assert_eq!(lines["count"], 2);
        assert_eq!(lines["lines"][0]["index"], 1);
        assert_eq!(lines["lines"][0]["line"]["text"], "Hello from the server");
        let instances = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().path();
        let chat = std::fs::read_to_string(instances.join("riveting/chats").join(conv.strip_prefix("chat:").unwrap())).unwrap();
        assert!(chat.contains("Hello from the server"), "{chat}");
        assert!(instances.join("riveting/engines").join(conv.strip_prefix("chat:").unwrap()).join("claude").is_dir(), "the Rivet's engine folder is its own, in the volume");

        // A client that reconnects gets what came after the last event it saw.
        let first = seen[0].0;
        let mut again = follow(&addr, &auth, Some(first));
        let replay = until(&mut again, |e| e["type"] == "idle");
        assert_eq!(replay[0].0, first + 1);
        assert_eq!(replay.len(), seen.len() - 1);
        let mut gone = follow(&addr, &auth, Some(u64::MAX - 1));
        assert_eq!(until(&mut gone, |_| true)[0].1["type"], "reload");

        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!(overview["rivets"][0]["name"], "Nova");
        assert_eq!(overview["person"], "Aaron");
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/chats/chat:nobody/messages", &a, Some(json!({ "text": "hi" }))).0, 404);
        assert_eq!(call(&addr, "GET", "/api/v1/riveting", &[], None).0, 401);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A request with raw bytes for its body, and the answer's status, head and bytes.
    fn raw(addr: &str, method: &str, path: &str, auth: &str, body: &[u8]) -> (u16, String, Vec<u8>) {
        let mut s = TcpStream::connect(addr).unwrap();
        write!(s, "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAuthorization: {auth}\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\n\r\n", body.len()).unwrap();
        let _ = s.write_all(body);
        let mut reply = Vec::new();
        let _ = std::io::Read::read_to_end(&mut s, &mut reply);
        let at = reply.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&reply[..at]).to_string();
        (head[9..12].parse().unwrap(), head, reply[at + 4..].to_vec())
    }

    #[test]
    fn a_picture_face_is_kept_shown_everywhere_and_taken_off() {
        let (addr, code, data) = start_in("riveting-face");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Travel", "model": "claude" }))).2["id"].as_str().unwrap().to_string();
        let overview = || call(&addr, "GET", "/api/v1/riveting", &a, None).2;
        assert_eq!(overview()["rivets"][0]["face"]["picture"], "", "a drawing to start");
        let path = format!("/api/v1/riveting/rivets/{nova}/face");
        assert_eq!(raw(&addr, "GET", &path, &auth, b"").0, 404);
        let mut events = follow(&addr, &auth, None);

        assert_eq!(raw(&addr, "PUT", &path, &auth, b"GIF89a").0, 400, "only a PNG");
        let png = b"\x89PNG\r\n\x1a\nface";
        assert_eq!(raw(&addr, "PUT", &path, &auth, png).0, 204);
        let told = until(&mut events, |e| e["type"] == "rivets");
        let stamp = rivet_team::desk::picture_stamp(png);
        assert_eq!(told.last().unwrap().1["rivets"][0]["face"]["picture"], stamp.as_str(), "every device hears of it");
        let (status, head, bytes) = raw(&addr, "GET", &path, &auth, b"");
        assert_eq!((status, bytes.as_slice()), (200, &png[..]));
        assert!(head.contains("image/png"), "{head}");
        let patched = json!({ "face": { "pose": "docs", "color": "#e07aab", "picture": "" } });
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{nova}"), &a, Some(patched)).0, 204);
        assert_eq!(overview()["rivets"][0]["face"]["picture"], stamp.as_str(), "a change to the drawing leaves the picture alone");

        let (_, _, files) = call(&addr, "GET", "/api/v1/riveting/export?light=1", &a, None);
        assert!(files["files"].as_array().unwrap().iter().any(|f| f["path"] == format!("faces/{nova}.png")), "the face moves with the Rivet and reaches the window");
        assert_eq!(raw(&addr, "DELETE", &path, &auth, b"").0, 204);
        assert_eq!(overview()["rivets"][0]["face"]["picture"], "");
        assert_eq!(raw(&addr, "GET", &path, &auth, b"").0, 404, "back to the drawing");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn attachments_are_kept_with_the_chat_sent_to_the_rivet_and_downloaded() {
        let (addr, code, data) = start_with("riveting-files", Some(1000));
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let log = data.with_extension("claude.log");
        std::fs::write(&log, "").unwrap();
        let py = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/rivet-engine/tests/fake.py");
        program(&data.join("tools/bin/claude"), &format!("#!/bin/sh\nexport RIVET_ENGINE_FAKE_REPLY='A red square.' RIVET_ENGINE_FAKE_LOG='{}'\nexec python3 '{}' claude ok \"$@\"\n", log.display(), py.display()));
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Travel", "model": "claude" }))).2;
        let conv = nova["conv"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "GET", "/api/v1/riveting", &a, None).2["attachment_max"], 1000, "clients learn the limit");

        let png = b"\x89PNG\r\n\x1a\nrest";
        let (status, _, body) = raw(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/files?name=red%20square.png"), &auth, png);
        assert_eq!(status, 201, "{}", String::from_utf8_lossy(&body));
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["name"], "red square.png");
        let (status, _, body) = raw(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/files?name=..%2F..%2Fplan.md"), &auth, b"# Plan\nThree days.\n");
        assert_eq!(status, 201);
        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap()["name"], "plan.md", "a name can't climb out of the chat's folder");
        let (status, _, body) = raw(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/files?name=big.bin"), &auth, &[0u8; 1001]);
        assert_eq!(status, 400);
        assert!(String::from_utf8_lossy(&body).contains("over the 1 MB"), "{}", String::from_utf8_lossy(&body));
        assert_eq!(raw(&addr, "POST", "/api/v1/riveting/chats/chat:nobody/files?name=a.txt", &auth, b"x").0, 404);

        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "", "files": ["missing.png"] }))).0, 400, "only files the server has");
        let mut events = follow(&addr, &auth, None);
        let (status, _, _) = call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "", "files": ["red square.png", "plan.md"] })));
        assert_eq!(status, 202, "files alone are a message");
        until(&mut events, |e| e["type"] == "idle" && e["conv"] == conv.as_str());
        let said = std::fs::read_to_string(&log).unwrap();
        assert!(said.contains(r#"{"source": {"data": "iVBORw0KGgpyZXN0", "media_type": "image/png", "type": "base64"}, "type": "image"}"#), "the picture goes to the provider: {said}");
        assert!(said.contains("Attached plan.md:") && said.contains("Three days."), "a text file goes in whole: {said}");
        let (_, _, lines) = call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines"), &a, None);
        assert_eq!(lines["lines"][0]["line"]["files"], json!(["red square.png", "plan.md"]));
        assert_eq!(lines["lines"][0]["line"]["sizes"], json!([12, 19]), "each file's size goes with the line, for its chip");
        assert_eq!(lines["lines"][1]["line"]["text"], "A red square.");
        assert!(lines["lines"][1]["line"]["sizes"].is_null(), "a line without files has no sizes");

        let (status, head, bytes) = raw(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/files/red%20square.png"), &auth, b"");
        assert_eq!((status, bytes.as_slice()), (200, &png[..]));
        assert!(head.contains("content-type: image/png") && head.contains("inline; filename*=UTF-8''red%20square.png"), "{head}");
        let (status, head, bytes) = raw(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/files/plan.md"), &auth, b"");
        assert_eq!((status, bytes.as_slice()), (200, &b"# Plan\nThree days.\n"[..]));
        assert!(head.contains("content-type: application/octet-stream") && head.contains("content-disposition: attachment") && head.contains("sandbox"), "anything else downloads: {head}");
        assert_eq!(raw(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/files/..%2Frivets.conf"), &auth, b"").0, 404);
        assert_eq!(raw(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/files/plan.md"), "Bearer nope", b"").0, 401);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_shared_room_shows_its_attachments_and_takes_them_only_to_talk_in() {
        let (addr, code, data) = start_with("riveting-share-files", Some(1000));
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        let log = data.with_extension("claude.log");
        std::fs::write(&log, "").unwrap();
        let py = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/rivet-engine/tests/fake.py");
        program(&data.join("tools/bin/claude"), &format!("#!/bin/sh\nexport RIVET_ENGINE_FAKE_REPLY='Got it.' RIVET_ENGINE_FAKE_LOG='{}'\nexec python3 '{}' claude ok \"$@\"\n", log.display(), py.display()));
        let (nova, kai) = (rivet(&addr, &aaron, "Nova"), rivet(&addr, &aaron, "Kai"));
        let trip = room(&addr, &aaron, "Trip", &[&nova, &kai]);
        let mut mine = follow(&addr, &aaron, None);

        // Aaron attaches a plan in Trip, and keeps a stray file in its folder that no line names.
        let up = |auth: &str, path: &str, body: &[u8]| raw(&addr, "POST", path, auth, body);
        assert_eq!(up(&aaron, &format!("/api/v1/riveting/chats/room:{trip}/files?name=plan.md"), b"# Plan\n").0, 201);
        assert_eq!(up(&aaron, &format!("/api/v1/riveting/chats/room:{trip}/files?name=stray.txt"), b"not sent").0, 201);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/room:{trip}/messages"), &a, Some(json!({ "text": "@Nova the plan", "files": ["plan.md"] }))).0, 202);
        until(&mut mine, |e| e["type"] == "idle");

        // Sam may read it: the line names the plan, which downloads, and nothing else does.
        let (s, _, inv) = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": trip, "access": "read", "name": "Sam" })));
        assert_eq!(s, 201, "{inv}");
        let (_, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Phone" })));
        let sam = bearer(&joined["token"]);
        let sa = [("Authorization", sam.as_str())];
        let (_, _, list) = call(&addr, "GET", "/api/v1/shared-rooms", &sa, None);
        assert_eq!(list["attachment_max"], 1000, "a guest learns the limit too");
        let id = list["rooms"][0]["share"].as_str().unwrap().to_string();
        let at = |rest: &str| format!("/api/v1/shared-rooms/{id}/{rest}");
        let (_, _, lines) = call(&addr, "GET", &at("lines"), &sa, None);
        assert_eq!(lines["lines"][0]["line"]["files"], json!(["plan.md"]));
        assert!(lines["lines"][0]["line"]["sizes"][0].as_u64().is_some_and(|n| n > 0), "a guest's chip has the file's size too: {}", lines["lines"][0]["line"]);
        assert_eq!(raw(&addr, "GET", &at("files/plan.md"), &sam, b"").2, b"# Plan\n");
        assert_eq!(raw(&addr, "GET", &at("files/stray.txt"), &sam, b"").0, 404, "only files a line names");
        assert_eq!(raw(&addr, "GET", &at("files/..%2Frivets.conf"), &sam, b"").0, 404);
        assert!(matches!(raw(&addr, "GET", &format!("/api/v1/riveting/chats/room:{trip}/files/plan.md"), &sam, b"").0, 403 | 404), "not through the owner's own path");
        assert_eq!(raw(&addr, "GET", &at("files/plan.md"), &aaron, b"").0, 404, "a share is reached only by the one it's shared with");

        // To read only: no file goes in, and a message can't name one.
        let (s, _, b) = up(&sam, &at("files?name=menu.md"), b"soup");
        assert_eq!(s, 403);
        assert!(String::from_utf8_lossy(&b).contains("Aaron shared this room with you to read"), "{}", String::from_utf8_lossy(&b));
        assert_eq!(call(&addr, "POST", &at("messages"), &sa, Some(json!({ "text": "", "files": ["plan.md"] }))).0, 403);

        // To talk in: Sam's file is kept in the room, goes to the Rivet, and Aaron sees it.
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &a, Some(json!({ "access": "edit" }))).0, 204);
        let (s, _, b) = up(&sam, &at("files?name=menu.md"), b"Soup on Friday.\n");
        assert_eq!(s, 201, "{}", String::from_utf8_lossy(&b));
        assert_eq!(up(&sam, &at("files?name=big.bin"), &[0u8; 1001]).0, 400, "the server's limit holds for guests");
        assert_eq!(call(&addr, "POST", &at("messages"), &sa, Some(json!({ "text": "", "files": ["nope.md"] }))).0, 400, "only files the server has");
        assert_eq!(call(&addr, "POST", &at("messages"), &sa, Some(json!({ "text": "@Kai and food", "files": ["menu.md"] }))).0, 202);
        until(&mut mine, |e| e["type"] == "idle");
        assert!(std::fs::read_to_string(&log).unwrap().contains("Soup on Friday."), "the room's Rivet reads it");
        let (_, _, theirs) = call(&addr, "GET", &format!("/api/v1/riveting/chats/room:{trip}/lines"), &a, None);
        let line = &theirs["lines"][2]["line"];
        assert_eq!((line["speaker"].as_str(), &line["files"]), (Some("Sam"), &json!(["menu.md"])));
        assert_eq!(raw(&addr, "GET", &format!("/api/v1/riveting/chats/room:{trip}/files/menu.md"), &aaron, b"").2, b"Soup on Friday.\n");
        assert_eq!(raw(&addr, "GET", &at("files/menu.md"), &sam, b"").0, 200);

        // Once the share ends, nothing downloads or goes in.
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shares/{id}"), &a, None).0, 204);
        assert_eq!(raw(&addr, "GET", &at("files/plan.md"), &sam, b"").0, 404);
        assert_eq!(up(&sam, &at("files?name=x.md"), b"x").0, 404);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_share_shows_the_rooms_memory_and_board_only_when_the_owner_chooses() {
        let (addr, code, data) = start_in("riveting-share-memory");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        fake_claude(&data, "On it.\n```tasks\nworking: Book the hotel\n```");
        let (nova, kai) = (rivet(&addr, &aaron, "Nova"), rivet(&addr, &aaron, "Kai"));
        let (trip, plans) = (room(&addr, &aaron, "Trip", &[&nova, &kai]), room(&addr, &aaron, "Plans", &[&nova, &kai]));
        let put = |whose: &str, text: &str| call(&addr, "PUT", &format!("/api/v1/riveting/memory/{whose}"), &a, Some(json!({ "text": text }))).0;
        assert_eq!(put(&format!("room:{trip}"), "# Pinned\n- The budget is 600 a night.\n# Notes\n- Sam likes window seats.\n"), 204);
        assert_eq!(put(&format!("rivet:{nova}"), "- Aaron's passport number is private.\n"), 204);
        assert_eq!(put("shared", "- Every Rivet knows Aaron's home address.\n"), 204);
        let mut mine = follow(&addr, &aaron, None);
        // The stand-in answers one turn per Rivet, so Kai answers in Plans and Nova in Trip.
        for (r, who) in [(&plans, "Kai"), (&trip, "Nova")] {
            assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/room:{r}/messages"), &a, Some(json!({ "text": format!("@{who} go") }))).0, 202);
            until(&mut mine, |e| e["type"] == "idle" && e["conv"] == format!("room:{r}").as_str());
        }

        // An invite that shows the memory but not the board.
        let (s, _, inv) = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": trip, "access": "read", "memory": true, "name": "Sam" })));
        assert_eq!(s, 201, "{inv}");
        assert_eq!((inv["share"]["memory"].as_bool(), inv["share"]["board"].as_bool()), (Some(true), Some(false)));
        let (_, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Phone" })));
        let sam = bearer(&joined["token"]);
        let sa = [("Authorization", sam.as_str())];
        let (_, _, list) = call(&addr, "GET", "/api/v1/shared-rooms", &sa, None);
        let r0 = &list["rooms"][0];
        assert_eq!((r0["memory"].as_bool(), r0["board"].as_bool()), (Some(true), Some(false)));
        let id = r0["share"].as_str().unwrap().to_string();
        let at = |rest: &str| format!("/api/v1/shared-rooms/{id}/{rest}");

        // The room's memory, to read: nothing of a Rivet's own, the Rivets' shared one or Rivet memories.
        let (s, _, m) = call(&addr, "GET", &at("memory"), &sa, None);
        assert_eq!(s, 200, "{m}");
        assert_eq!(m["items"], json!([{ "text": "The budget is 600 a night.", "pinned": true }, { "text": "Sam likes window seats.", "pinned": false }]));
        assert!(!m.to_string().contains("passport") && !m.to_string().contains("address"));
        assert!(matches!(call(&addr, "PUT", &format!("/api/v1/riveting/memory/room:{trip}"), &sa, Some(json!({ "text": "- mine" }))).0, 403 | 404));
        assert_eq!(call(&addr, "PUT", &at("memory"), &sa, Some(json!({ "text": "- mine" }))).0, 405, "the memory is shown to read only");
        let (_, _, vaults) = call(&addr, "GET", "/api/v1/notes", &sa, None);
        assert!(!vaults.to_string().contains("Rivet memories"), "{vaults}");
        assert!(matches!(call(&addr, "GET", "/api/v1/notes/Rivet%20memories/changes?since=0", &sa, None).0, 403 | 404));
        assert_eq!(call(&addr, "GET", &at("board"), &sa, None).0, 404, "the board isn't shown");

        // Aaron shows the board and lets Sam talk: Trip's card only, and Sam may add one.
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &a, Some(json!({ "board": true }))).0, 204);
        let (s, _, b) = call(&addr, "GET", &at("board"), &sa, None);
        assert_eq!(s, 200, "{b}");
        let (card, moved) = (b["tasks"][0]["id"].clone(), b["tasks"][0]["moved"].clone());
        assert!(card.as_str().is_some_and(|id| id.len() == 10) && moved.as_u64().is_some_and(|t| t > 0), "{b}");
        assert_eq!(b["tasks"], json!([{ "id": card, "title": "Book the hotel", "rivet": "Nova", "state": "working", "column": "Working", "priority": "", "due": null, "waiting": "", "moved": moved }]), "only the room's cards, not Kai's in Plans, and only what a card's face shows");
        let card = |body: Value| call(&addr, "POST", &at("board"), &sa, Some(body));
        let (s, _, err) = card(json!({ "title": "Find a dinner place", "rivet": "Kai" }));
        assert_eq!(s, 403);
        assert!(err["error"].as_str().unwrap().contains("Aaron shared this room with you to read"), "{err}");
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &a, Some(json!({ "access": "edit" }))).0, 204);
        assert_eq!(card(json!({ "title": "  " })).0, 400);
        assert_eq!(card(json!({ "title": "x".repeat(81) })).0, 400);
        assert_eq!(card(json!({ "title": "Find a dinner place", "rivet": "Milo" })).0, 400, "only the room's Rivets");
        assert_eq!(card(json!({ "title": "Find a dinner place", "rivet": "Kai" })).0, 201);
        let (_, _, theirs) = call(&addr, "GET", "/api/v1/riveting/board", &a, None);
        assert!(theirs["tasks"].as_array().unwrap().iter().any(|t| t["title"] == "Find a dinner place" && t["rivet"] == "Kai" && t["conv"] == format!("room:{trip}").as_str()), "{theirs}");

        // Only a room's share shows these, and hiding them hides them at once.
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &a, Some(json!({}))).0, 400);
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &a, Some(json!({ "memory": false, "board": false }))).0, 204);
        assert_eq!(call(&addr, "GET", &at("memory"), &sa, None).0, 404);
        assert_eq!(card(json!({ "title": "Another" })).0, 404);
        let (_, _, shares) = call(&addr, "GET", "/api/v1/shares", &a, None);
        assert_eq!((shares["mine"][0]["memory"].as_bool(), shares["mine"][0]["board"].as_bool(), shares["mine"][0]["access"].as_str()), (Some(false), Some(false), Some("edit")));
        call(&addr, "POST", "/api/v1/notes", &a, Some(json!({ "name": "Recipes" })));
        let (_, _, vault) = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "vault", "thing": "Recipes", "access": "read", "memory": true, "person": shares["mine"][0]["person"]["id"] })));
        assert!(vault.get("memory").is_none(), "{vault}");
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{}", vault["id"].as_str().unwrap()), &a, Some(json!({ "board": true }))).0, 400);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_owner_caps_how_often_people_write_in_a_shared_room() {
        let (addr, code, data) = start_in("riveting-share-limit");
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        fake_claude(&data, "On it");
        let (nova, kai, ada) = (rivet(&addr, &aaron, "Nova"), rivet(&addr, &aaron, "Kai"), rivet(&addr, &aaron, "Ada"));
        let trip = room(&addr, &aaron, "Trip", &[&nova, &kai, &ada]);
        let mut mine = follow(&addr, &aaron, None);
        let limit = |auth: &[(&str, &str)], room: &str, body: Value| call(&addr, "PUT", &format!("/api/v1/room-limits/{room}"), auth, Some(body)).0;
        assert_eq!(limit(&a, "nope", json!({ "per_day": 2 })), 404);
        assert_eq!(limit(&a, &trip, json!({ "per_day": 0 })), 400);
        assert_eq!(limit(&a, &trip, json!({ "per_day": 2 })), 204);

        // Two people share the two messages a day.
        let mut people = Vec::new();
        for name in ["Sam", "Lee"] {
            let (_, _, inv) = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": trip, "access": "edit", "name": name })));
            let (_, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": name, "device": "Phone" })));
            let auth = bearer(&joined["token"]);
            let (_, _, list) = call(&addr, "GET", "/api/v1/shared-rooms", &[("Authorization", &auth)], None);
            people.push((auth, list["rooms"][0]["share"].as_str().unwrap().to_string()));
        }
        // The stand-in answers one turn per Rivet, so each message here is to a different one.
        let say = |(auth, share): &(String, String), who: &str| call(&addr, "POST", &format!("/api/v1/shared-rooms/{share}/messages"), &[("Authorization", auth)], Some(json!({ "text": format!("@{who} hi") })));
        assert_eq!(limit(&[("Authorization", &people[0].0)], &trip, json!({ "per_day": null })), 404, "only the room's owner sets it");
        for (p, who) in [(&people[0], "Nova"), (&people[1], "Kai")] {
            assert_eq!(say(p, who).0, 202);
            until(&mut mine, |e| e["type"] == "idle");
        }
        let (s, _, err) = say(&people[0], "Ada");
        assert_eq!(s, 429);
        assert!(err["error"].as_str().unwrap().contains("Aaron lets the people this room is shared with write in it 2 times a day"), "{err}");
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/room:{trip}/messages"), &a, Some(json!({ "text": "@Ada still me" }))).0, 202, "the owner isn't limited");
        until(&mut mine, |e| e["type"] == "idle");
        let (_, _, shares) = call(&addr, "GET", "/api/v1/shares", &a, None);
        assert_eq!(shares["mine"][0]["per_day"], 2);

        // Taking the limit off lets them write again.
        assert_eq!(limit(&a, &trip, json!({ "per_day": null })), 204);
        assert_eq!(say(&people[1], "Ada").0, 202);
        let (_, _, shares) = call(&addr, "GET", "/api/v1/shares", &a, None);
        assert!(shares["mine"][0].get("per_day").is_none());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_owner_sets_the_biggest_attachment_in_mb() {
        assert_eq!(super::attachment_max(None), 25_000_000);
        assert_eq!(super::attachment_max(Some(" 100 ")), 100_000_000);
        assert_eq!(super::attachment_max(Some("0")), 25_000_000);
        assert_eq!(super::attachment_max(Some("lots")), 25_000_000);
    }

    #[test]
    fn a_sign_in_is_relayed_and_a_phone_cant_start_one() {
        let (addr, code, data) = start_in("riveting-sign-in");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        program(
            &data.join("tools/bin/codex"),
            "#!/bin/sh\necho 'Follow these steps to sign in'\necho '   https://auth.example.test/codex/device'\necho '2. Enter this one-time code'\necho '   ABCD-EF12'\nprintf 'Paste code here if prompted > '\nread code\nif [ \"$code\" = good-code ]; then echo '{}' > \"$CODEX_HOME/auth.json\"; exit 0; fi\necho \"That code wasn't accepted.\"\nexit 1\n",
        );
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Phone" })));
        let phone = bearer(&phone["token"]);
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/engines/codex/sign-in", &[("Authorization", phone.as_str())], None).0, 403);
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/engines/claude/install", &[("Authorization", phone.as_str())], None).0, 403);
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/engines/nothing/sign-in", &a, None).0, 404);
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/engines/grok/sign-in", &a, None).0, 409, "not installed");

        let mut events = follow(&addr, &auth, None);
        for (pasted, done) in [("wrong", "failed"), ("good-code", "done")] {
            assert_eq!(call(&addr, "POST", "/api/v1/riveting/engines/codex/sign-in", &a, None).0, 202);
            let asked = until(&mut events, |e| e["type"] == "sign-in" && e["needs_code"] == true && !e["code"].is_null());
            let asked = &asked.last().unwrap().1;
            assert_eq!((&asked["url"], &asked["code"]), (&json!("https://auth.example.test/codex/device"), &json!("ABCD-EF12")));
            assert_eq!(call(&addr, "POST", "/api/v1/riveting/engines/codex/sign-in/code", &a, Some(json!({ "code": pasted }))).0, 204);
            let end = until(&mut events, |e| e["type"] == "sign-in" && (e["state"] == "done" || e["state"] == "failed"));
            assert_eq!(end.last().unwrap().1["state"], done);
        }
        let (_, _, engines) = call(&addr, "GET", "/api/v1/riveting/engines", &a, None);
        assert_eq!(engines["engines"][1]["signed_in"], true);
        let signins = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().path().join("signins/codex");
        assert!(signins.join("auth.json").is_file(), "the sign-in is the person's, in the volume");
        assert_eq!(call(&addr, "DELETE", "/api/v1/riveting/engines/codex/sign-in", &a, None).0, 204);
        let (_, _, engines) = call(&addr, "GET", "/api/v1/riveting/engines", &a, None);
        assert_eq!(engines["engines"][1]["signed_in"], false);
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/engines/codex/sign-in/code", &a, Some(json!({ "code": "late" }))).0, 409);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn rivets_move_to_the_server_and_back_without_two_copies() {
        let (addr, code, data) = start_in("riveting-move");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        // A computer's Riveting files, as the window writes them.
        let laptop = data.join("laptop");
        let sample = rivet_team::desk::Desk::sample();
        rivet_team::store::write_data(&sample, &laptop).unwrap();
        std::fs::create_dir_all(laptop.join("memory/rivets")).unwrap();
        std::fs::write(laptop.join("memory/rivets/nova.md"), "# Nova\n\n- Aaron likes trains.\n").unwrap();
        let mut sent = Vec::new();
        for path in ["rivets.conf", "tasks", "memory/rivets/nova.md"].into_iter().map(String::from).chain(std::fs::read_dir(laptop.join("chats")).unwrap().flatten().map(|e| format!("chats/{}", e.file_name().to_string_lossy()))) {
            sent.push(json!({ "path": path, "base64": crate::engines::base64(&std::fs::read(laptop.join(&path)).unwrap()) }));
        }
        let files = json!({ "files": sent });
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/import", &a, Some(json!({ "files": [{ "path": "../escape", "base64": "" }] }))).0, 400);
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/import", &a, Some(json!({ "files": [{ "path": "engines/nova/claude/x", "base64": "" }] }))).0, 400);
        let (status, _, moved) = call(&addr, "POST", "/api/v1/riveting/import", &a, Some(files.clone()));
        assert_eq!(status, 200, "{moved}");
        assert_eq!(moved["rivets"].as_u64(), Some(sample.rivets.len() as u64));
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!(overview["rivets"].as_array().map(Vec::len), Some(sample.rivets.len()));
        let nova = &sample.rivets[0];
        let (_, _, lines) = call(&addr, "GET", &format!("/api/v1/riveting/chats/chat:{}/lines", nova.id), &a, None);
        assert_eq!(lines["count"].as_u64(), Some(sample.lines(&rivet_team::desk::Conv::Chat(nova.id.clone())).len() as u64));
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/import", &a, Some(files)).0, 409, "never into Rivets already here");

        let (_, _, back) = call(&addr, "GET", "/api/v1/riveting/export", &a, None);
        let paths: Vec<&str> = back["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
        assert!(paths.contains(&"memory/rivets/nova.md") && paths.contains(&"chats/nova"), "{paths:?}");
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/set-aside", &a, None).0, 204);
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!(overview["rivets"], json!([]));
        let instance = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().path();
        assert!(std::fs::read_dir(&instance).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with("riveting.moved-")), "set aside, not deleted");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn undo_takes_a_note_back_out_of_the_memory() {
        let (addr, code, data) = start_in("riveting-undo");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let laptop = data.join("laptop");
        let mut sample = rivet_team::desk::Desk::sample();
        let nova = sample.rivets[0].id.clone();
        let conv = rivet_team::desk::Conv::Chat(nova.clone());
        let at = sample.lines(&conv).len();
        sample.push(&conv, rivet_team::desk::Line { noted: Some(rivet_team::desk::Noted { whose: format!("rivet:{nova}"), text: "Sam is vegetarian.".into(), undone: false }), ..rivet_team::desk::Line::note("Nova noted: Sam is vegetarian.") });
        rivet_team::store::write_data(&sample, &laptop).unwrap();
        let memory = format!("memory/rivets/{nova}.md");
        std::fs::create_dir_all(laptop.join("memory/rivets")).unwrap();
        std::fs::write(laptop.join(&memory), "# Nova\n\n- Sam is vegetarian.\n- Aaron likes trains.\n").unwrap();
        let sent: Vec<Value> = ["rivets.conf".to_string(), format!("chats/{nova}"), memory.clone()].iter().map(|p| json!({ "path": p, "base64": crate::engines::base64(&std::fs::read(laptop.join(p)).unwrap()) })).collect();
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/import", &a, Some(json!({ "files": sent }))).0, 200);

        let path = format!("/api/v1/riveting/chats/{}/lines/{at}/undo-note", conv.key());
        assert_eq!(call(&addr, "POST", &path, &a, None).0, 204);
        let (_, _, lines) = call(&addr, "GET", &format!("/api/v1/riveting/chats/{}/lines?from={at}", conv.key()), &a, None);
        assert_eq!(lines["lines"][0]["line"]["noted"]["undone"], true);
        let instance = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().path();
        let kept = std::fs::read_to_string(instance.join("riveting").join(&memory)).unwrap();
        assert!(!kept.contains("vegetarian") && kept.contains("trains"), "{kept}");
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{}/lines/0/undo-note", conv.key()), &a, None).0, 404, "a line with no note");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// Sends raw bytes to a webhook's path, with extra headers. Returns the status and the head.
    fn hook_post(addr: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> (u16, String) {
        use std::io::Read;
        let mut s = TcpStream::connect(addr).unwrap();
        let mut req = format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\nContent-Type: application/json\r\n", body.len());
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        s.write_all(req.as_bytes()).unwrap();
        let _ = s.write_all(body);
        let mut reply = Vec::new();
        let _ = s.read_to_end(&mut reply);
        let reply = String::from_utf8_lossy(&reply).to_string();
        let head = reply.split("\r\n\r\n").next().unwrap_or_default().to_string();
        (head.get(9..12).and_then(|s| s.parse().ok()).unwrap_or(0), head)
    }

    #[test]
    fn a_webhook_wakes_its_rivet_and_every_wrong_request_looks_the_same() {
        let (addr, code, data) = start_in("riveting-hooks");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        fake_claude(&data, "Build 42 failed on the lint step.");
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Builds", "model": "claude" }))).2;
        let (id, conv) = (nova["id"].as_str().unwrap().to_string(), nova["conv"].as_str().unwrap().to_string());
        let (status, _, made) = call(&addr, "POST", "/api/v1/riveting/hooks", &a, Some(json!({ "rivet": id, "name": "GitHub builds", "instruction": "When a build fails, tell me why.", "auth": "path" })));
        assert_eq!(status, 201, "{made}");
        let path = made["path"].as_str().unwrap().to_string();
        let secret = made["secret"].as_str().unwrap();
        assert!(path.ends_with(secret));
        let listed = call(&addr, "GET", "/api/v1/riveting/routines", &a, None).2;
        assert!(!listed.to_string().contains(secret), "the list never shows the secret");
        let mut events = follow(&addr, &auth, None);
        let (status, _) = hook_post(&addr, &path, &[("X-GitHub-Event", "workflow_run")], br#"{"conclusion":"failure"}"#);
        assert_eq!(status, 202);
        until(&mut events, |e| e["type"] == "idle" && e["conv"] == conv.as_str());
        let lines = call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines?from=0"), &a, None).2;
        let said: Vec<(Value, Value)> = lines["lines"].as_array().unwrap().iter().map(|l| (l["line"]["text"].clone(), l["line"]["run"].clone())).collect();
        assert_eq!(said[said.len() - 2..], [(json!("Webhook: GitHub builds"), json!(format!("hook:{}", made["id"].as_str().unwrap()))), (json!("Build 42 failed on the lint step."), Value::Null)]);
        let runs = call(&addr, "GET", "/api/v1/riveting/routines", &a, None).2["hooks"][0]["runs"].clone();
        assert_eq!(runs[0]["outcome"], "done", "{runs}");

        let base = path.rsplit_once('/').unwrap().0.to_string();
        let instance = base.split('/').nth(2).unwrap().to_string();
        let wrong = [format!("{base}/{}", "0".repeat(64)), base.clone(), format!("/hooks/{instance}/nohook/{secret}"), format!("/hooks/someone-else/{}/{secret}", made["id"].as_str().unwrap()), format!("/hooks/../{instance}/x")];
        for w in &wrong {
            let (status, head) = hook_post(&addr, w, &[], b"{}");
            assert_eq!(status, 404, "{w}: {head}");
        }
        let (status, _) = hook_post(&addr, &path, &[], &vec![b'x'; crate::routines::BODY_MAX + 1]);
        assert_eq!(status, 413, "a body over the limit is turned away");

        // The first request counted; five more fit in the minute, and the next is turned away.
        let fitted: Vec<u16> = (1..crate::routines::PER_MINUTE).map(|_| hook_post(&addr, &path, &[], b"{}").0).collect();
        assert_eq!(fitted, [202; crate::routines::PER_MINUTE - 1]);
        let (status, head) = hook_post(&addr, &path, &[], b"{}");
        assert_eq!(status, 429, "{head}");
        assert!(head.to_ascii_lowercase().contains("retry-after:"), "{head}");

        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/hooks/{}/revoke", made["id"].as_str().unwrap()), &a, None).0, 204);
        assert_eq!(hook_post(&addr, &path, &[], b"{}").0, 404, "revoked");
        let again = call(&addr, "POST", &format!("/api/v1/riveting/hooks/{}/secret", made["id"].as_str().unwrap()), &a, Some(json!({ "auth": "signature" }))).2;
        let signed_path = again["path"].as_str().unwrap();
        assert_eq!(signed_path, base);
        assert_eq!(hook_post(&addr, signed_path, &[("X-Hub-Signature-256", "sha256=00")], b"{}").0, 404, "a wrong signature");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_routine_is_made_paused_and_run_now_from_the_api() {
        let (addr, code, data) = start_in("riveting-routines");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        fake_claude(&data, "Three meetings today.");
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Mornings", "model": "claude" }))).2;
        let conv = nova["conv"].as_str().unwrap().to_string();
        let draft = json!({ "rivet": "Nova", "name": "Morning brief", "instruction": "Sum up my day.", "zone": "America/New_York", "schedule": { "kind": "days", "days": [true, true, true, true, true, false, false], "time": "09:00" } });
        let (status, _, made) = call(&addr, "POST", "/api/v1/riveting/routines", &a, Some(draft.clone()));
        assert_eq!(status, 201, "{made}");
        let rid = made["id"].as_str().unwrap().to_string();
        let r = call(&addr, "GET", "/api/v1/riveting/routines", &a, None).2["routines"][0].clone();
        assert_eq!((r["words"].as_str(), r["rivet"].as_str()), (Some("Every weekday at 9:00"), nova["id"].as_str()));
        assert!(r["next"].as_i64().unwrap() > crate::http::now());
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/routines/{rid}"), &a, Some(json!({ "paused": true }))).0, 204);
        assert!(call(&addr, "GET", "/api/v1/riveting/routines", &a, None).2["routines"][0]["next"].is_null(), "paused: no next run");
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/routines", &a, Some(json!({ "name": "x" }))).0, 400);
        let mut events = follow(&addr, &auth, None);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/routines/{rid}/run"), &a, None).0, 202);
        until(&mut events, |e| e["type"] == "idle" && e["conv"] == conv.as_str());
        let lines = call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines?from=0"), &a, None).2;
        let texts: Vec<&str> = lines["lines"].as_array().unwrap().iter().filter_map(|l| l["line"]["text"].as_str()).collect();
        assert_eq!(texts, ["Routine: Morning brief", "Three meetings today."]);
        let run = call(&addr, "GET", "/api/v1/riveting/routines", &a, None).2["routines"][0]["runs"][0].clone();
        assert_eq!((run["outcome"].as_str(), run["line"].as_u64()), (Some("done"), Some(0)));
        assert!(std::fs::read_to_string(data.join("instances").read_dir().unwrap().next().unwrap().unwrap().path().join("riveting/routines")).unwrap().contains("Morning brief"), "kept in the Riveting folder, which Move carries");
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/riveting/routines/{rid}"), &a, None).0, 204);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn remind_me_in_ten_minutes_sets_a_reminder_on_the_persons_clock_not_the_servers() {
        use chrono::TimeZone;
        let (addr, code, data) = start_in("riveting-reminder");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        fake_claude(&data, "Will do, in 10 minutes.\n```routine\nname: Check my mail\nwhen: in 10 minutes\ndo: Remind Aaron to check his mail.\n```");
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Tim", "title": "Errands", "model": "claude" }))).2;
        let conv = nova["conv"].as_str().unwrap().to_string();
        // A zone fourteen hours from UTC, never the server's own.
        let zone = if rivet_team::routines::local_zone() == "Pacific/Kiritimati" { "Pacific/Auckland" } else { "Pacific/Kiritimati" };
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/zone", &a, Some(json!({ "zone": zone, "hours": 12 }))).0, 204);
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/zone", &a, Some(json!({ "zone": zone, "hours": 13 }))).0, 400);
        assert_eq!(call(&addr, "GET", "/api/v1/riveting", &a, None).2["hours"], 12);
        let mut events = follow(&addr, &auth, None);
        let before = crate::http::now();
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "Remind me in 10 minutes to check my mail" }))).0, 202);
        until(&mut events, |e| e["type"] == "idle" && e["conv"] == conv.as_str());
        let after = crate::http::now();
        let listed = call(&addr, "GET", "/api/v1/riveting/routines", &a, None).2;
        assert_eq!(listed["proposals"], json!([]), "no card: {listed}");
        let r = &listed["routines"][0];
        assert_eq!((r["name"].as_str(), r["zone"].as_str(), r["set_by_rivet"].as_bool(), r["schedule"]["kind"].as_str()), (Some("Check my mail"), Some(zone), Some(true), Some("once")));
        let next = r["next"].as_i64().unwrap();
        assert!(next > before + 9 * 60 - 60 && next <= after + 10 * 60, "ten minutes on, to the minute: {next} from {before}");
        let at = rivet_team::routines::zone(zone).timestamp_opt(next, 0).unwrap();
        assert_eq!(r["schedule"]["at"].as_str(), Some(at.format("%Y-%m-%dT%H:%M").to_string().as_str()), "the time on the person's clock");
        let lines = call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines?from=0"), &a, None).2;
        let last = lines["lines"].as_array().unwrap().last().unwrap()["line"].clone();
        let today = rivet_team::routines::zone(zone).timestamp_opt(after, 0).unwrap().date_naive();
        let day = if at.date_naive() == today { "today" } else { "tomorrow" };
        assert_eq!(last["text"].as_str(), Some(format!("Reminder set for {day} at {}: Check my mail", at.format("%-I:%M %p")).as_str()));
        assert_eq!(last["run"].as_str(), Some(format!("routine:{}", r["id"].as_str().unwrap()).as_str()), "the line opens the reminder");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_rivets_tasks_block_puts_cards_on_the_board() {
        let (addr, code, data) = start_in("riveting-board");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        fake_claude(&data, "On it.\n```tasks\nworking: Plan three days in Lisbon\ntodo Nova: Pick the May dates | high | due 2026-12-10 14:00 | Sam is away the second week\n```");
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Travel", "model": "claude" }))).2;
        let conv = nova["conv"].as_str().unwrap().to_string();
        let mut events = follow(&addr, &auth, None);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "Plan Lisbon." }))).0, 202);
        until(&mut events, |e| e["type"] == "idle" && e["conv"] == conv.as_str());
        let (_, _, lines) = call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines?from=1"), &a, None);
        assert_eq!(lines["lines"][0]["line"]["text"], "On it.", "the block is hidden from the chat");
        let (_, _, board) = call(&addr, "GET", "/api/v1/riveting/board", &a, None);
        // The keys the board has always had, as an older Riveting and the web app read them.
        let first: Vec<Value> = board["tasks"].as_array().unwrap().iter().map(|t| json!({ "title": t["title"], "rivet": t["rivet"], "state": t["state"], "column": t["column"], "conv": t["conv"] })).collect();
        assert_eq!(json!(first), json!([{ "title": "Plan three days in Lisbon", "rivet": "Nova", "state": "working", "column": "Working", "conv": conv }, { "title": "Pick the May dates", "rivet": "Nova", "state": "todo", "column": "To do", "conv": conv }]), "{board}");
        // And what a card holds beside them, added to each.
        let card = &board["tasks"][1];
        assert_eq!((&card["priority"], &card["due"], &card["notes"], &card["by"], &card["waiting"], &card["history"]), (&json!("high"), &json!("2026-12-10 14:00"), &json!("Sam is away the second week"), &json!({ "who": "rivet", "name": "Nova" }), &json!(""), &json!([])), "{card}");
        assert!(card["id"].as_str().is_some_and(|id| id.len() == 10) && card["id"] != board["tasks"][0]["id"], "{card}");
        assert!(card["made"].as_u64().is_some_and(|at| at > 0) && card["made"] == card["moved"] && card["line"].as_u64().is_some(), "{card}");
        assert_eq!(card.as_object().unwrap().len(), 16, "{card}");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_computer_changes_rivets_rooms_memories_and_reactions() {
        let (addr, code, data) = start_in("riveting-edit");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        fake_claude(&data, "Hello from the server");
        let rivet = |name: &str| call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": name, "title": "Helper", "model": "claude" }))).2["id"].as_str().unwrap().to_string();
        let (nova, kai) = (rivet("Nova"), rivet("Kai"));
        let overview = || call(&addr, "GET", "/api/v1/riveting", &a, None).2;
        let mut events = follow(&addr, &auth, None);

        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{nova}"), &a, Some(json!({ "name": "Nova Ray", "title": "Travel" }))).0, 204);
        let told = until(&mut events, |e| e["type"] == "rivets");
        assert_eq!(told.last().unwrap().1["rivets"][0]["name"], "Nova Ray");
        assert_eq!(overview()["rivets"][0]["title"], "Travel");
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{nova}"), &a, Some(json!({ "archived": true }))).0, 204);
        assert_eq!(overview()["rivets"][0]["archived"], true);
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{nova}"), &a, Some(json!({ "archived": false }))).0, 204);
        assert_eq!(overview()["rivets"][0]["archived"], false);
        assert_eq!(call(&addr, "PATCH", "/api/v1/riveting/rivets/nobody", &a, Some(json!({ "name": "X" }))).0, 404);

        let room = call(&addr, "POST", "/api/v1/riveting/rooms", &a, Some(json!({ "name": "Trip", "members": [nova, kai], "lead": nova }))).2["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rooms/{room}"), &a, Some(json!({ "name": "Lisbon trip", "members": [nova, kai], "lead": kai }))).0, 204);
        assert_eq!(overview()["rooms"][0]["name"], "Lisbon trip");
        assert_eq!(overview()["rooms"][0]["lead"], kai.as_str());

        let memory = format!("memory/rivets/{nova}.md");
        assert_eq!(call(&addr, "PUT", &format!("/api/v1/riveting/memory/rivet:{nova}"), &a, Some(json!({ "text": "# Nova Ray\n\n- Aaron likes trains.\n" }))).0, 204);
        let (_, _, back) = call(&addr, "GET", "/api/v1/riveting/export", &a, None);
        let file = back["files"].as_array().unwrap().iter().find(|f| f["path"] == memory.as_str()).expect("the memory file");
        assert!(String::from_utf8(crate::engines::unbase64(file["base64"].as_str().unwrap()).unwrap()).unwrap().contains("Aaron likes trains."));
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/memory/rivet:nobody", &a, Some(json!({ "text": "x" }))).0, 404);
        assert_eq!(call(&addr, "PUT", &format!("/api/v1/riveting/memory/rivet:{nova}"), &a, Some(json!({ "text": "## Pinned\n- Sam is vegetarian.\n## Remembered\n- Aaron likes trains.\n" }))).0, 204);
        let (status, _, read) = call(&addr, "GET", &format!("/api/v1/riveting/memory/rivet:{nova}"), &a, None);
        assert_eq!(status, 200);
        assert_eq!(read["items"], json!([{ "text": "Sam is vegetarian.", "pinned": true }, { "text": "Aaron likes trains.", "pinned": false }]));
        assert!(read["used"].as_u64().unwrap() > 0 && read["max"] == 4096, "{read}");
        assert_eq!(call(&addr, "GET", "/api/v1/riveting/memory/rivet:nobody", &a, None).0, 404);
        assert_eq!(read["readers"], Value::Null);
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/memory/shared", &a, Some(json!({ "text": "## Remembered\n- The trip is in May.\n", "readers": [nova, "../bad"] }))).0, 204);
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/memory/shared", &a, Some(json!({ "text": "## Remembered\n- The trip is in May.\n- Sam is vegetarian.\n" }))).0, 204);
        let shared = call(&addr, "GET", "/api/v1/riveting/memory/shared", &a, None).2;
        assert_eq!((shared["items"].as_array().unwrap().len(), shared["readers"].clone()), (2, json!([nova])), "editing a line keeps who reads it");
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/memory/shared", &a, Some(json!({ "text": "- The trip is in May.\n", "readers": null }))).0, 204);
        assert_eq!(call(&addr, "GET", "/api/v1/riveting/memory/shared", &a, None).2["readers"], Value::Null, "every Rivet again");
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{nova}"), &a, Some(json!({ "replies": "wait" }))).0, 204);
        assert_eq!(overview()["rivets"][0]["replies"], "wait");

        let conv = format!("chat:{nova}");
        call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &a, Some(json!({ "text": "Hi" })));
        until(&mut events, |e| e["type"] == "idle" && e["conv"] == conv.as_str());
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/lines/0/reactions"), &a, Some(json!({ "emoji": "👍" }))).0, 204);
        let seen = until(&mut events, |e| e["type"] == "line" && e["index"] == 0 && e["line"]["reactions"] == json!(["👍"]));
        assert!(!seen.is_empty());
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/lines/99/reactions"), &a, Some(json!({ "emoji": "👍" }))).0, 404);

        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/riveting/rooms/{room}"), &a, None).0, 204);
        assert_eq!(overview()["rooms"], json!([]));
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/riveting/rivets/{nova}"), &a, None).0, 204);
        assert_eq!(overview()["rivets"].as_array().map(Vec::len), Some(1));
        let instance = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().path();
        assert!(!instance.join("riveting").join(&memory).exists(), "its memory goes with it");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_sidebar_layout_follows_the_person_to_every_device() {
        let (addr, code, data) = start_in("riveting-layout");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let rivet = |name: &str| call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": name, "title": "Helper", "model": "claude" }))).2["id"].as_str().unwrap().to_string();
        let (nova, kai, ada) = (rivet("Nova"), rivet("Kai"), rivet("Ada"));
        let overview = || call(&addr, "GET", "/api/v1/riveting", &a, None).2;
        assert_eq!(overview()["layout"], json!({ "pinned": [], "sections": [] }));
        let mut events = follow(&addr, &auth, None);

        let layout = json!({ "pinned": [kai, "nobody"], "sections": [{ "id": "dev", "name": "Dev", "rivets": [nova, ada], "collapsed": true }, { "id": "clients", "name": "Clients", "rivets": [nova] }] });
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/layout", &a, Some(layout)).0, 204);
        let told = until(&mut events, |e| e["type"] == "layout");
        let kept = json!({ "pinned": [kai], "sections": [{ "id": "dev", "name": "Dev", "rivets": [nova, ada], "collapsed": true }, { "id": "clients", "name": "Clients", "rivets": [], "collapsed": false }] });
        assert_eq!(told.last().unwrap().1["layout"], kept, "unknown Rivets are left out and a Rivet is in one section");
        assert_eq!(overview()["layout"], kept);

        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Phone" })));
        let phone = bearer(&phone["token"]);
        let folded = json!({ "pinned": [kai], "sections": [{ "id": "dev", "name": "Dev", "rivets": [nova, ada], "collapsed": false }] });
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/layout", &[("Authorization", phone.as_str())], Some(folded.clone())).0, 204, "a phone lays out its own list too");
        assert_eq!(overview()["layout"], folded);
        let teams = json!({ "pinned": [kai], "sections": [{ "id": "dev", "name": "Dev", "rivets": [nova, ada], "collapsed": false, "lead": ada }, { "id": "ops", "name": "Ops", "rivets": [], "lead": kai }], "overall": nova });
        assert_eq!(call(&addr, "PUT", "/api/v1/riveting/layout", &[("Authorization", phone.as_str())], Some(teams)).0, 204);
        let kept = overview()["layout"].clone();
        assert_eq!((&kept["sections"][0]["lead"], &kept["overall"]), (&json!(ada), &json!(nova)), "teams and their leads follow too");
        assert!(kept["sections"][1].get("lead").is_none(), "a lead that isn't on its team is dropped");

        let (_, _, files) = call(&addr, "GET", "/api/v1/riveting/export", &a, None);
        assert!(files["files"].as_array().unwrap().iter().any(|f| f["path"] == "layout"), "the layout moves with the Rivets");
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/riveting/rivets/{kai}"), &a, None).0, 204);
        assert_eq!(overview()["layout"]["pinned"], json!([]), "a deleted Rivet leaves the layout");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn rivet_memories_are_a_vault_a_rivet_and_a_computer_both_change() {
        use crate::notes::tests::raw;
        let (addr, code, data) = start_in("riveting-memories-vault");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Travel", "model": "claude" }))).2["id"].as_str().unwrap().to_string();
        let instance = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().path();
        let file = instance.join(format!("riveting/memory/rivets/{nova}.md"));
        let path = format!("rivets/{nova}.md");
        let url = |base: i64| format!("/api/v1/notes/Rivet%20memories/file?path=rivets%2F{nova}.md&base={base}");
        // Nova keeps what it remembers in its file, as on a computer.
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "# Nova's memory\n\n## Remembered\n\n- Sam is vegetarian.\n- Aaron likes trains.\n").unwrap();
        let vaults = call(&addr, "GET", "/api/v1/notes", &a, None).2;
        let mem = vaults["vaults"].as_array().unwrap().iter().find(|v| v["name"] == "Rivet memories").cloned().expect("Rivet memories is listed");
        assert_eq!((mem["notes"].as_i64(), mem["read_only"].as_bool()), (Some(1), Some(false)));
        let changes = call(&addr, "GET", "/api/v1/notes/Rivet%20memories/changes?since=0", &a, None).2;
        assert_eq!(changes["files"][0]["path"], path.as_str());
        let v = changes["files"][0]["version"].as_i64().unwrap();
        let (status, _, text) = raw(&addr, "GET", &format!("/api/v1/notes/Rivet%20memories/file?path=rivets%2F{nova}.md"), &auth, b"");
        assert_eq!((status, String::from_utf8(text).unwrap().contains("Sam is vegetarian.")), (200, true));

        // Nova adds a line while a computer changes another one: both stay, merged.
        std::fs::write(&file, "# Nova's memory\n\n## Remembered\n\n- Sam is vegetarian.\n- Aaron likes trains.\n- Kim visits in May.\n").unwrap();
        let (status, _, back) = raw(&addr, "PUT", &url(v), &auth, b"# Nova's memory\n\n## Remembered\n\n- Sam is vegan now.\n- Aaron likes trains.\n");
        let back: Value = serde_json::from_slice(&back).unwrap();
        assert_eq!((status, back["merged"].as_bool()), (200, Some(true)), "{back}");
        let kept = rivet_team::memory::Memories::at(instance.join("riveting/memory")).read(&rivet_team::memory::Whose::Rivet(nova.clone()));
        let lines: Vec<&str> = kept.items.iter().map(|i| i.text.as_str()).collect();
        assert_eq!(lines, ["Sam is vegan now.", "Aaron likes trains.", "Kim visits in May."], "what Nova reads next has both changes");
        let now = back["version"].as_i64().unwrap();

        // A change past a memory's size, a file that isn't a memory and a Rivet that isn't there are refused.
        let long = format!("# Nova's memory\n\n{}", "- a line that goes on and on\n".repeat(200));
        assert_eq!(raw(&addr, "PUT", &url(now), &auth, long.as_bytes()).0, 400);
        assert!(std::fs::read_to_string(&file).unwrap().len() < rivet_team::memory::FILE_MAX, "the file is left as it was");
        assert_eq!(raw(&addr, "PUT", "/api/v1/notes/Rivet%20memories/file?path=Ideas.md&base=0", &auth, b"x").0, 400);
        assert_eq!(raw(&addr, "PUT", "/api/v1/notes/Rivet%20memories/file?path=rivets%2Fnobody.md&base=0", &auth, b"x").0, 404);
        // It can't be made as a vault of its own, and it can't be shared.
        assert_eq!(call(&addr, "POST", "/api/v1/notes", &a, Some(json!({ "name": "Rivet memories" }))).0, 200);
        assert_eq!(call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "vault", "thing": "Rivet memories", "access": "read", "name": "Sam" }))).0, 404);

        // A phone reads Rivet memories but doesn't change them.
        let p = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" }))).2;
        let phone = bearer(&call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" }))).2["token"]);
        let ph = [("Authorization", phone.as_str())];
        assert_eq!(call(&addr, "GET", "/api/v1/notes/Rivet%20memories/changes?since=0", &ph, None).2["read_only"], true);
        assert_eq!(raw(&addr, "PUT", &url(now), &phone, b"# Nova's memory\n").0, 403);
        let _ = std::fs::remove_dir_all(&data);
    }
}
