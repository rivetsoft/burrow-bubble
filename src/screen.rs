//! Watching a Rivet's screen live from the web app, and Take Over.
//!
//! The screen comes through this server: the page talks only to it, signed in as the person whose
//! Rivet it is, and the server talks to the computer only through its provider, by running
//! "rivet-computer-session view" in it with its standard input and output piped. The computer
//! never has a port open for it. That holds wherever the computer runs: a container's pipe is
//! Podman's or Incus's own, and at Boat both directions cross Boat's command call
//! ([rivet_computer::Provider::pipe]), which is written from Boat's documentation and checked
//! against a stand-in for its API only. That program writes a PNG of what changed on the screen, at most
//! eight times a second and nothing while the screen is still; this server passes each one on in
//! the view's event stream, and the person's input, sent here with POSTs, back to it.
//!
//! One program runs for each computer being watched (a [Hub]), however many views are open: a
//! view that opens later is sent the whole screen first. While a view is open, the computer holds
//! its place among the running computers as a tool call does, so it isn't stopped for being idle
//! and its time counts toward the person's hours; the program keeps the screen from stopping.
//! When the last view closes, both go back to how they were.
//!
//! Take Over: a person's input reaches the screen only while they have it, and the Rivet's tools
//! wait meanwhile ([rivet_computer::Computer::take_over]). It's a lease. It ends when the
//! person hands it back, when the view that took it closes, and by itself [LEASE] after the last
//! sign of that view (input, or the ping its page sends every few seconds), so a tab that was
//! closed or lost its network never leaves a Rivet waiting. The mark it leaves for the tool server
//! is renewed while it lasts and runs out by itself if this server stops.
//!
//! Who: the person whose Rivet it is, on any of their devices, may watch. Only a paired computer
//! may take over, as only a computer changes a Rivet: a phone watches.

use std::collections::VecDeque;
use std::io::{BufReader, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Json, Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::Response;
use axum::routing::{get, post};
use rivet_computer::provider::{Piped, Stop};
use rivet_computer::{Computer, Settings};
use serde_json::{Value, json};
use tokio::sync::broadcast;

use crate::auth::{Error, Scope, Session};
use crate::computers::Computers;
use crate::http::{App, lock_cloud, now};

/// How long a take-over lasts after the last sign of the view that took it.
pub const LEASE: Duration = Duration::from_secs(20);
/// How often the program in the computer hears that the server is still there.
const PING: Duration = Duration::from_secs(5);
/// How often a view's stream checks that its device is still paired, and finds a view that went.
const BEAT: Duration = Duration::from_secs(5);
/// The biggest frame passed on; a whole 1280x800 screen is well under it.
const FRAME_MAX: u64 = 12 * 1024 * 1024;
/// What the view's program in the computer is.
const PROGRAM: [&str; 2] = ["rivet-computer-session", "view"];

pub(crate) const NO_COMPUTERS: &str = "This server has no computers for Rivets. Its owner can set them up.";

pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/v1/riveting/rivets/{id}/screen", get(watch))
        .route("/api/v1/riveting/rivets/{id}/screen/wake", post(wake))
        .route("/api/v1/riveting/rivets/{id}/screen/take-over", post(take_over))
        .route("/api/v1/riveting/rivets/{id}/screen/hand-back", post(hand_back))
        .route("/api/v1/riveting/rivets/{id}/screen/still", post(still))
        .route("/api/v1/riveting/rivets/{id}/screen/input", post(input))
}

pub(crate) fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Who has the screen.
#[derive(Clone)]
struct Holder {
    device: String,
    name: String,
    sign: Instant,
}

struct Inner {
    stdin: Option<Box<dyn Write + Send>>,
    /// Ends the program in the computer when dropped.
    child: Option<Stop>,
    /// The device of each view open, once per view.
    viewers: Vec<String>,
    holder: Option<Holder>,
    size: (u32, u32),
    /// "starting" until the screen answers, then "watching".
    state: &'static str,
    /// How long the screen took to start, when this view started it.
    started: Option<f64>,
    framed: bool,
    ended: bool,
}

/// One computer's screen, being watched.
pub(crate) struct Hub {
    all: Arc<Computers>,
    instance: String,
    rivet: String,
    person: String,
    /// The Rivet's name, for sentences.
    name: String,
    computer: Computer,
    tx: broadcast::Sender<Arc<str>>,
    inner: Mutex<Inner>,
}

impl Hub {
    fn state(&self) -> Value {
        let i = lock(&self.inner);
        let holder = i.holder.as_ref().map(|h| json!({ "device": h.device, "name": h.name }));
        json!({ "type": "state", "state": i.state, "rivet": self.name, "size": [i.size.0, i.size.1], "started": i.started, "holder": holder })
    }

    fn publish(&self) {
        let _ = self.tx.send(Arc::from(self.state().to_string()));
    }

    /// Sends a line to the program in the computer. False when it's gone.
    fn tell(&self, line: &Value) -> bool {
        let mut i = lock(&self.inner);
        let Some(stdin) = i.stdin.as_mut() else { return false };
        writeln!(stdin, "{line}").and_then(|_| stdin.flush()).is_ok()
    }

    fn ended(&self) -> bool {
        lock(&self.inner).ended
    }

    /// A view opened on a device. Once the screen has sent a frame, the whole screen is sent
    /// again for it.
    fn join(&self, device: &str) {
        let framed = {
            let mut i = lock(&self.inner);
            i.viewers.push(device.to_string());
            i.framed
        };
        if framed {
            self.tell(&json!({ "do": "full" }));
        }
    }

    /// A view closed. Its device loses the screen if no other view of it is open, and the
    /// program stops with the last view.
    fn leave(self: &Arc<Self>, device: &str) {
        let (dropped, last) = {
            let mut i = lock(&self.inner);
            if let Some(at) = i.viewers.iter().position(|d| d == device) {
                i.viewers.remove(at);
            }
            let dropped = i.holder.as_ref().is_some_and(|h| h.device == device) && !i.viewers.iter().any(|d| d == device);
            if dropped {
                i.holder = None;
            }
            (dropped, i.viewers.is_empty())
        };
        if dropped {
            let _ = self.computer.take_over(false);
            self.publish();
        }
        if last {
            self.end("");
        }
    }

    /// Stops the program, hands the screen back, and tells every view why (nothing when the
    /// last view closed).
    pub(crate) fn end(self: &Arc<Self>, why: &str) {
        let (stdin, child, held) = {
            let mut i = lock(&self.inner);
            if i.ended {
                return;
            }
            i.ended = true;
            (i.stdin.take(), i.child.take(), i.holder.take().is_some())
        };
        {
            let mut screens = lock(&self.all.screens);
            if screens.get(&self.tag()).is_some_and(|h| Arc::ptr_eq(h, self)) {
                screens.remove(&self.tag());
            }
        }
        if held {
            let _ = self.computer.take_over(false);
        }
        let _ = self.tx.send(Arc::from(json!({ "type": "state", "state": "ended", "rivet": self.name, "sentence": why }).to_string()));
        drop(stdin);
        let hub = self.clone();
        std::thread::spawn(move || {
            // Its standard input closed, the program ends by itself; this makes sure, however
            // the computer's provider carries it.
            drop(child);
            hub.all.unwatch(&hub.instance, &hub.rivet);
        });
    }

    fn tag(&self) -> String {
        format!("{}.{}", self.instance, self.rivet)
    }

    /// Reads the program's messages and passes them on, until it ends.
    fn read(self: Arc<Self>, out: impl Read) {
        let mut r = BufReader::new(out);
        // A line longer than any message starts with ends the view, unread.
        while let Some(line) = rivet_computer::line(&mut r, rivet_computer::view::HEAD_MAX) {
            let Ok(head) = serde_json::from_str::<Value>(line.trim()) else { break };
            let n = head["bytes"].as_u64().unwrap_or(0);
            if n > FRAME_MAX {
                break;
            }
            let mut bytes = vec![0; n as usize];
            if r.read_exact(&mut bytes).is_err() {
                break;
            }
            if let Some(size) = head["size"].as_array() {
                {
                    let mut i = lock(&self.inner);
                    i.size = (size.first().and_then(Value::as_u64).unwrap_or(1280) as u32, size.get(1).and_then(Value::as_u64).unwrap_or(800) as u32);
                    i.started = head["started"].as_f64();
                    i.state = "watching";
                }
                self.publish();
            } else if head.get("frame").is_some() {
                lock(&self.inner).framed = true;
                let frame = json!({ "type": "frame", "x": head["x"], "y": head["y"], "w": head["w"], "h": head["h"], "full": head["full"], "png": crate::engines::base64(&bytes) });
                let _ = self.tx.send(Arc::from(frame.to_string()));
            } else if let Some(why) = head["error"].as_str() {
                let _ = self.tx.send(Arc::from(json!({ "type": "error", "sentence": why }).to_string()));
            }
        }
        if !self.ended() {
            let why = if lock(&self.inner).framed { "The screen stopped. Watch again to start it." } else { "The screen couldn't start. Try again in a minute." };
            self.end(why);
        }
    }

    /// Pings the program, renews the take-over and ends it when its view has gone quiet, and
    /// closes the view when the person's hours run out.
    fn keep(self: Arc<Self>) {
        let (mut pinged, mut renewed, mut counted) = (Instant::now(), Instant::now(), Instant::now());
        let lease = self.all.caps.lease;
        while !self.ended() {
            std::thread::sleep(Duration::from_millis(250));
            if pinged.elapsed() >= PING {
                pinged = Instant::now();
                if !self.tell(&json!({ "do": "ping" })) {
                    continue;
                }
            }
            let held = lock(&self.inner).holder.clone();
            if let Some(h) = held {
                if h.sign.elapsed() > lease {
                    let cleared = {
                        let mut i = lock(&self.inner);
                        let same = i.holder.as_ref().is_some_and(|now| now.device == h.device && now.sign == h.sign);
                        if same {
                            i.holder = None;
                        }
                        same
                    };
                    if cleared {
                        let _ = self.computer.take_over(false);
                        self.publish();
                    }
                } else if renewed.elapsed() >= PING {
                    renewed = Instant::now();
                    let _ = self.computer.take_over(true);
                }
            }
            if counted.elapsed() >= Duration::from_secs(30) {
                counted = Instant::now();
                if self.all.over_hours(&self.person) {
                    self.end("This month's computer time on this server is used up, so the screen closed.");
                }
            }
        }
    }
}

/// The Rivet asked about, for one of the person's devices.
pub(crate) struct Who {
    pub(crate) all: Arc<Computers>,
    pub(crate) session: Session,
    pub(crate) instance: String,
    pub(crate) rivet: String,
    pub(crate) name: String,
    pub(crate) settings: Settings,
}

/// `to` ends the sentence for a computer that's off: "to watch its screen".
pub(crate) async fn who(app: &App, headers: &HeaderMap, id: &str, to: &str) -> Result<Who, Error> {
    let (session, i) = crate::riveting::instance(app, headers).await?;
    let all = app.rivetings.computers.clone().ok_or_else(|| Error::Conflict(NO_COMPUTERS.into()))?;
    let rivet = id.to_string();
    let found = i
        .call(move |p, _| {
            let r = p.desk.rivet(&rivet).filter(|r| !r.archived).ok_or(Error::NotFound)?;
            Ok(json!({ "name": r.name, "settings": r.computer.record() }))
        })
        .await?;
    let name = found["name"].as_str().unwrap_or_default().to_string();
    let settings = Settings::parse(found["settings"].as_str().unwrap_or_default());
    if !settings.on {
        return Err(Error::Conflict(format!("{name}'s computer is off. Turn it on under Computer in {name}'s details {to}.")));
    }
    let instance = session.instance.clone().ok_or(Error::NotFound)?;
    Ok(Who { all, session, instance, rivet: id.to_string(), name, settings })
}

/// A state the view shows instead of the screen, with what to do.
fn shown(state: &str, rivet: &str, sentence: &str) -> Value {
    json!({ "type": "state", "state": state, "rivet": rivet, "sentence": sentence })
}

/// The screen being watched, or the program started for it. Err is what to show instead.
fn open(w: &Who) -> Result<Arc<Hub>, Value> {
    let tag = format!("{}.{}", w.instance, w.rivet);
    let mut screens = lock(&w.all.screens);
    if let Some(h) = screens.get(&tag).filter(|h| !h.ended()) {
        return Ok(h.clone());
    }
    let computer = match w.all.watch(&w.instance, &w.session.person, &w.rivet, &w.settings, false) {
        Ok(c) => c,
        Err(None) => return Err(shown("asleep", &w.name, &format!("{}'s computer is asleep. Wake it to watch its screen.", w.name))),
        Err(Some(why)) => return Err(shown("refused", &w.name, &why)),
    };
    let refused = |state: &str, sentence: String| {
        w.all.unwatch(&w.instance, &w.rivet);
        Err(shown(state, &w.name, &sentence))
    };
    if !computer.has_screen() {
        return refused("no-screen", format!("{}'s computer has no screen: it was made without the Rivet apps.", w.name));
    }
    let Piped { input: stdin, output: stdout, stop: child } = match computer.pipe(&PROGRAM, &[]) {
        Ok(p) => p,
        // Stopped since this server last used it, by its provider or by hand: it stays stopped.
        Err(e) if e == rivet_computer::provider::ASLEEP => return refused("asleep", format!("{}'s computer is asleep. Wake it to watch its screen.", w.name)),
        Err(e) if e == rivet_computer::provider::NOT_HERE => return refused("unavailable", "Watching isn't available yet for computers where this one runs.".into()),
        Err(e) => return refused("refused", format!("The screen couldn't be opened. {e}")),
    };
    let hub = Arc::new(Hub {
        all: w.all.clone(),
        instance: w.instance.clone(),
        rivet: w.rivet.clone(),
        person: w.session.person.clone(),
        name: w.name.clone(),
        computer,
        tx: broadcast::channel(64).0,
        inner: Mutex::new(Inner { stdin: Some(stdin), child: Some(child), viewers: Vec::new(), holder: None, size: (1280, 800), state: "starting", started: None, framed: false, ended: false }),
    });
    screens.insert(tag, hub.clone());
    drop(screens);
    let reader = hub.clone();
    std::thread::spawn(move || reader.read(stdout));
    let keeper = hub.clone();
    std::thread::spawn(move || keeper.keep());
    Ok(hub)
}

/// A view's place among a hub's views, given up when its stream ends however it ends.
struct Viewer {
    hub: Arc<Hub>,
    device: String,
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.hub.leave(&self.device);
    }
}

pub(crate) fn chunk(data: &str) -> Bytes {
    Bytes::from(format!("data: {data}\n\n"))
}

pub(crate) fn event_stream(body: Body) -> Response {
    let mut res = Response::new(body);
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, header::HeaderValue::from_static("text/event-stream"));
    h.insert(header::CACHE_CONTROL, header::HeaderValue::from_static("no-cache"));
    h.insert("x-accel-buffering", header::HeaderValue::from_static("no"));
    res
}

/// GET .../screen: the view's event stream. First the state (who has the screen), then a frame
/// whenever the screen changes, and the state again whenever it changes. A computer that's
/// asleep, or can't be watched, gets one state saying so, and the stream ends.
async fn watch(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<Response, Error> {
    let w = who(&app, &headers, &id, "to watch its screen").await?;
    let token = crate::http::token_of(&headers).ok_or(Error::Unauthorized)?;
    let device = w.session.device.clone();
    let opened = tokio::task::spawn_blocking(move || open(&w)).await.map_err(|e| Error::Internal(e.to_string()))?;
    let hub = match opened {
        Ok(hub) => hub,
        Err(state) => return Ok(event_stream(Body::from(chunk(&state.to_string())))),
    };
    let rx = hub.tx.subscribe();
    hub.join(&device);
    let first = VecDeque::from([chunk(&hub.state().to_string())]);
    let viewer = Viewer { hub, device };
    let mut beat = tokio::time::interval(BEAT);
    beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let state = (first, rx, beat, viewer, app.cloud.clone(), token, app.rivetings.stopping.subscribe(), false);
    let stream = futures_util::stream::unfold(state, |(mut first, mut rx, mut beat, viewer, cloud, token, mut stopping, done)| async move {
        if done || *stopping.borrow_and_update() {
            return None;
        }
        if let Some(c) = first.pop_front() {
            return Some((Ok::<_, std::convert::Infallible>(c), (first, rx, beat, viewer, cloud, token, stopping, false)));
        }
        let (c, done) = tokio::select! {
            _ = stopping.changed() => return None,
            got = rx.recv() => match got {
                Ok(data) => (chunk(&data), data.contains(r#""state":"ended""#)),
                // Too far behind to follow what changed: who has the screen, and the whole
                // screen, again.
                Err(broadcast::error::RecvError::Lagged(_)) => {
                    viewer.hub.tell(&json!({ "do": "full" }));
                    (chunk(&viewer.hub.state().to_string()), false)
                }
                Err(broadcast::error::RecvError::Closed) => return None,
            },
            _ = beat.tick() => {
                if lock_cloud(&cloud).session(&token, now()).is_err() {
                    return None;
                }
                (Bytes::from_static(b": still here\n\n"), false)
            }
        };
        Some((Ok(c), (first, rx, beat, viewer, cloud, token, stopping, done)))
    });
    Ok(event_stream(Body::from_stream(stream)))
}

/// POST .../screen/wake: wakes the computer, at the person's word, so it can be watched.
async fn wake(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let w = who(&app, &headers, &id, "to watch its screen").await?;
    tokio::task::spawn_blocking(move || wake_now(&w)).await.map_err(|e| Error::Internal(e.to_string()))??;
    Ok(StatusCode::NO_CONTENT)
}

/// Wakes the computer at the person's word, making it first when it was never made. It takes a
/// place among the running computers as a tool call does, and waits for one when all are taken.
pub(crate) fn wake_now(w: &Who) -> Result<(), Error> {
    let computer = w.all.watch(&w.instance, &w.session.person, &w.rivet, &w.settings, true).map_err(|why| Error::Conflict(why.unwrap_or_default()))?;
    let woken = computer.wake();
    w.all.unwatch(&w.instance, &w.rivet);
    w.all.started(&format!("{}.{}", w.instance, w.rivet), &computer);
    woken.map_err(|e| match computer.last_start() {
        Some(Err(said)) => Error::Conflict(format!("{}'s computer couldn't start, and the server's owner needs to look at it. {said}", w.name)),
        _ => Error::Conflict(format!("{}'s computer couldn't wake. {e}", w.name)),
    })
}

/// The hub of a screen this device is watching.
fn watched(w: &Who) -> Result<Arc<Hub>, Error> {
    let hub = lock(&w.all.screens).get(&format!("{}.{}", w.instance, w.rivet)).cloned().filter(|h| !h.ended());
    hub.filter(|h| lock(&h.inner).viewers.contains(&w.session.device)).ok_or_else(|| Error::Conflict("Open the screen on this device first.".into()))
}

/// Whether this device has the screen, marking a sign of it when it does.
fn holds(hub: &Hub, device: &str) -> bool {
    let mut i = lock(&hub.inner);
    match i.holder.as_mut() {
        Some(h) if h.device == device => {
            h.sign = Instant::now();
            true
        }
        _ => false,
    }
}

/// POST .../screen/take-over: this device has the screen from now, and the Rivet's screen tools
/// wait. A paired computer only.
async fn take_over(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let w = who(&app, &headers, &id, "to watch its screen").await?;
    if w.session.scope != Scope::Full {
        return Err(Error::Forbidden("Only a paired computer can take over a Rivet's screen. A phone can watch it.".into()));
    }
    let hub = watched(&w)?;
    lock(&hub.inner).holder = Some(Holder { device: w.session.device.clone(), name: w.session.device_name.clone(), sign: Instant::now() });
    hub.computer.take_over(true).map_err(|e| Error::Internal(format!("marking a take-over: {e}")))?;
    hub.publish();
    Ok(StatusCode::NO_CONTENT)
}

/// POST .../screen/hand-back: the Rivet has its screen again. Any of the person's devices may.
async fn hand_back(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let w = who(&app, &headers, &id, "to watch its screen").await?;
    let hub = lock(&w.all.screens).get(&format!("{}.{}", w.instance, w.rivet)).cloned();
    if let Some(hub) = hub
        && lock(&hub.inner).holder.take().is_some()
    {
        let _ = hub.computer.take_over(false);
        hub.publish();
    }
    Ok(StatusCode::NO_CONTENT)
}

/// POST .../screen/still: the page that has the screen is still there, which keeps the lease.
async fn still(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let w = who(&app, &headers, &id, "to watch its screen").await?;
    let hub = watched(&w)?;
    if holds(&hub, &w.session.device) { Ok(StatusCode::NO_CONTENT) } else { Err(Error::Conflict(format!("{} has the screen again.", w.name))) }
}

/// POST .../screen/input: a click, a key or typing, for the device that has the screen.
async fn input(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let w = who(&app, &headers, &id, "to watch its screen").await?;
    if w.session.scope != Scope::Full {
        return Err(Error::Forbidden("Only a paired computer can use a Rivet's screen. A phone can watch it.".into()));
    }
    let hub = watched(&w)?;
    if !holds(&hub, &w.session.device) {
        return Err(Error::Conflict("Take over the screen first.".into()));
    }
    let size = lock(&hub.inner).size;
    let line = checked(&body, size)?;
    if !hub.tell(&line) {
        return Err(Error::Conflict("The screen stopped. Watch again to start it.".into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The input passed to the computer, rebuilt from only what each kind takes, within the screen.
fn checked(e: &Value, (w, h): (u32, u32)) -> Result<Value, Error> {
    let bad = |what: &str| Error::BadRequest(what.to_string());
    let place = || -> Result<(i64, i64), Error> {
        let (x, y) = (e["x"].as_i64().ok_or_else(|| bad("Say where on the screen."))?, e["y"].as_i64().ok_or_else(|| bad("Say where on the screen."))?);
        if x < 0 || y < 0 || x >= i64::from(w) || y >= i64::from(h) {
            return Err(bad("That place is off the screen."));
        }
        Ok((x, y))
    };
    let button = || -> Result<&str, Error> {
        match e["button"].as_str().unwrap_or("left") {
            b @ ("left" | "right" | "middle") => Ok(b),
            _ => Err(bad("A button is left, right or middle.")),
        }
    };
    let what = e["do"].as_str().unwrap_or_default();
    Ok(match what {
        "move" => {
            let (x, y) = place()?;
            json!({ "do": what, "x": x, "y": y })
        }
        "down" | "up" => {
            let (x, y) = place()?;
            json!({ "do": what, "x": x, "y": y, "button": button()? })
        }
        "click" => {
            let (x, y) = place()?;
            json!({ "do": what, "x": x, "y": y, "button": button()?, "count": e["count"].as_u64().unwrap_or(1).clamp(1, 3) })
        }
        "scroll" => {
            let (x, y) = place()?;
            json!({ "do": what, "x": x, "y": y, "down": e["down"].as_i64().unwrap_or(0).clamp(-20, 20), "right": e["right"].as_i64().unwrap_or(0).clamp(-20, 20) })
        }
        "type" => {
            let text = e["text"].as_str().filter(|t| !t.is_empty() && t.chars().count() <= 4000).ok_or_else(|| bad("Type from 1 to 4000 characters at a time."))?;
            json!({ "do": what, "text": text })
        }
        "key" => {
            let keys = e["keys"].as_str().filter(|k| !k.is_empty() && k.len() <= 200 && k.chars().all(|c| c.is_ascii_graphic() || c == ' ')).ok_or_else(|| bad("Name keys like ctrl+s or Return."))?;
            json!({ "do": what, "keys": keys })
        }
        _ => return Err(bad("That isn't input the screen takes.")),
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_all};
    use rivet_computer::fake::Fake;
    use std::io::BufRead;
    use std::net::TcpStream;

    /// The event stream of a screen, read a line at a time.
    fn open_view(addr: &str, auth: &str, rivet: &str) -> BufReader<TcpStream> {
        open_stream(addr, auth, &format!("/api/v1/riveting/rivets/{rivet}/screen"))
    }

    /// An event stream at `path`, read a line at a time.
    pub(crate) fn open_stream(addr: &str, auth: &str, path: &str) -> BufReader<TcpStream> {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {auth}\r\n\r\n").unwrap();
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

    /// The next event that matches, skipping the others.
    pub(crate) fn next(r: &mut BufReader<TcpStream>, want: impl Fn(&Value) -> bool) -> Value {
        loop {
            let mut line = String::new();
            assert!(r.read_line(&mut line).unwrap() > 0, "the stream ended");
            if let Some(data) = line.strip_prefix("data: ") {
                let e: Value = serde_json::from_str(data.trim()).unwrap();
                if want(&e) {
                    return e;
                }
            }
        }
    }

    pub(crate) fn until(what: impl Fn() -> bool) -> bool {
        for _ in 0..200 {
            if what() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// A stand-in for the view's program in the computer: it says the screen's size, sends a whole
    /// frame and one again when asked, a changed part after each click, and writes down each line.
    /// Asked for text, as at Boat, each message is a line of base64.
    fn stand_in(dir: &std::path::Path) -> std::path::PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let (script, said) = (dir.join("view.sh"), dir.join("said"));
        let whole = r#"printf '{"frame":0,"x":0,"y":0,"w":1280,"h":800,"full":true,"bytes":5}\nwhole' | say"#;
        std::fs::write(&script, format!("say() {{ if [ \"$RIVET_COMPUTER_PIPE\" = base64 ]; then base64 -w0; echo; else cat; fi; }}\nprintf '{{\"size\":[1280,800],\"started\":0.5,\"bytes\":0}}\\n' | say\n{whole}\nwhile IFS= read -r line; do\n  echo \"$line\" >> '{}'\n  case \"$line\" in\n    *'\"do\":\"full\"'*) {whole} ;;\n    *'\"do\":\"click\"'*) printf '{{\"frame\":1,\"x\":40,\"y\":50,\"w\":2,\"h\":2,\"full\":false,\"bytes\":4}}\\npart' | say ;;\n  esac\ndone\n", said.display())).unwrap();
        said
    }

    #[test]
    fn a_server_with_no_computers_answers_a_viewer_plainly() {
        let (addr, code, _) = start_all("screen-off", None, |_| None);
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        let auth = bearer(&owner["token"]);
        let a = [("Authorization", auth.as_str())];
        let (_, _, made) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Ada", "title": "Researcher" })));
        let screen = format!("/api/v1/riveting/rivets/{}/screen", made["id"].as_str().unwrap());
        for (method, path) in [("GET", screen.clone()), ("POST", format!("{screen}/take-over")), ("POST", format!("{screen}/wake"))] {
            let (status, _, why) = call(&addr, method, &path, &a, None);
            assert_eq!((status, why["error"].as_str().unwrap_or_default()), (409, NO_COMPUTERS), "{method} {path}");
        }
        assert_eq!(call(&addr, "GET", &screen, &[], None).0, 401);
    }

    #[test]
    fn a_person_watches_takes_over_and_hands_back_and_the_lease_and_a_closed_view_end_a_take_over() {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-screen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let said = stand_in(&dir);
        let script = dir.join("view.sh");
        let fake = Arc::new(Fake::new().spawning(move |argv| {
            assert_eq!(argv, PROGRAM);
            let mut c = std::process::Command::new("sh");
            c.arg(&script);
            c
        }));
        let held = Arc::new(Mutex::new(None));
        let (addr, code, _) = {
            let (fake, held) = (fake.clone(), held.clone());
            start_all("screen", None, move |data| {
                let all = Computers::new(fake, data, crate::computers::Caps { idle: Duration::ZERO, lease: Duration::from_millis(1500), ..Default::default() }, None);
                *lock(&held) = Some(all.clone());
                Some(all)
            })
        };
        let all: Arc<Computers> = lock(&held).clone().unwrap();
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        let laptop = bearer(&owner["token"]);
        let a = [("Authorization", laptop.as_str())];
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Phone" })));
        let phone = bearer(&phone["token"]);
        let ph = [("Authorization", phone.as_str())];
        let (_, _, made) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Ada", "title": "Researcher" })));
        let id = made["id"].as_str().unwrap().to_string();
        let screen = format!("/api/v1/riveting/rivets/{id}/screen");
        let post = |auth: &[(&str, &str)], what: &str, body: Option<Value>| call(&addr, "POST", &format!("{screen}/{what}"), auth, body);

        assert_eq!(call(&addr, "GET", "/api/v1/riveting/rivets/nobody/screen", &a, None).0, 404, "a Rivet that isn't the person's");
        let (status, _, off) = call(&addr, "GET", &screen, &a, None);
        assert_eq!((status, off["error"].as_str().unwrap()), (409, "Ada's computer is off. Turn it on under Computer in Ada's details to watch its screen."));
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{id}"), &a, Some(json!({ "computer": { "on": true } }))).0, 204);

        // Asleep, watching wakes nothing; the person wakes it.
        let mut view = open_view(&addr, &laptop, &id);
        assert_eq!(next(&mut view, |_| true), json!({ "type": "state", "state": "asleep", "rivet": "Ada", "sentence": "Ada's computer is asleep. Wake it to watch its screen." }));
        assert!(fake.computers().values().all(|c| !c.running), "watching an asleep computer doesn't wake it: {:?}", fake.calls());
        assert_eq!(post(&ph, "wake", None).0, 204, "a phone may wake it to watch");
        assert!(fake.computers().values().all(|c| c.running));

        // A phone watches, and can't take over or send input.
        let mut on_phone = open_view(&addr, &phone, &id);
        let state = next(&mut on_phone, |e| e["type"] == "state");
        assert_eq!((state["holder"].clone(), state["rivet"].clone()), (Value::Null, json!("Ada")));
        assert_eq!(next(&mut on_phone, |e| e["type"] == "frame")["png"], crate::engines::base64(b"whole"));
        assert_eq!(post(&ph, "take-over", None).0, 403);
        assert_eq!(post(&ph, "input", Some(json!({ "do": "click", "x": 1, "y": 1 }))).0, 403);
        let tag = lock(&all.screens).keys().next().cloned().unwrap();
        let hub = lock(&all.screens)[&tag].clone();

        // The computer stays awake under a viewer, its time counted.
        all.sweep();
        assert!(fake.computers().values().all(|c| c.running), "a watched computer isn't stopped for being idle");

        // The laptop opens the screen too, gets the whole screen, and takes over.
        assert_eq!(post(&a, "take-over", None).0, 409, "the screen is open on the phone, not here");
        let mut view = open_view(&addr, &laptop, &id);
        assert_eq!(next(&mut view, |e| e["type"] == "frame")["full"], true, "a view that comes later gets the whole screen");
        assert_eq!(post(&a, "input", Some(json!({ "do": "click", "x": 1, "y": 1 }))).2["error"], "Take over the screen first.");
        assert_eq!(post(&a, "take-over", None).0, 204);
        let state = next(&mut on_phone, |e| e["type"] == "state");
        assert_eq!(state["holder"]["name"], "Laptop", "every view sees who has the screen");
        assert!(hub.computer.taken_over(), "the Rivet's screen tools wait");
        assert_eq!(post(&a, "input", Some(json!({ "do": "click", "x": 1280, "y": 1 }))).0, 400);
        assert_eq!(post(&a, "input", Some(json!({ "do": "click", "x": 40, "y": 50, "button": "right" }))).0, 204);
        assert_eq!(next(&mut view, |e| e["type"] == "frame"), json!({ "type": "frame", "x": 40, "y": 50, "w": 2, "h": 2, "full": false, "png": crate::engines::base64(b"part") }));
        assert!(until(|| std::fs::read_to_string(&said).unwrap_or_default().contains(r#"{"button":"right","count":1,"do":"click","x":40,"y":50}"#)), "{:?}", std::fs::read_to_string(&said));

        // Hand Back.
        assert_eq!(post(&ph, "hand-back", None).0, 204, "any of the person's devices may hand it back");
        next(&mut view, |e| e["type"] == "state" && e["holder"].is_null());
        assert!(!hub.computer.taken_over());
        assert_eq!(post(&a, "still", None).0, 409);

        // The lease: a take-over nobody keeps up ends by itself, and pings keep it.
        assert_eq!(post(&a, "take-over", None).0, 204);
        for _ in 0..4 {
            std::thread::sleep(Duration::from_millis(500));
            assert_eq!(post(&a, "still", None).0, 204);
        }
        assert!(hub.computer.taken_over(), "kept by its pings past the lease");
        assert!(until(|| !hub.computer.taken_over()), "and ends a lease after the last one");
        next(&mut view, |e| e["type"] == "state" && e["holder"].is_null());

        // A view that closes ends its device's take-over at once.
        assert_eq!(post(&a, "take-over", None).0, 204);
        drop(view);
        assert!(until(|| !hub.computer.taken_over() && lock(&hub.inner).holder.is_none()), "the closed view's take-over ended");
        assert_eq!(lock(&hub.inner).viewers.len(), 1, "the phone still watches");

        // The last view closes: the program stops and the computer goes back to stopping when idle.
        drop(on_phone);
        assert!(until(|| lock(&all.screens).is_empty() && hub.ended()));
        assert!(
            until(|| {
                all.sweep();
                fake.computers().values().all(|c| !c.running)
            }),
            "with no view, the idle computer is stopped as before"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The whole path at Boat, against the stand-in for Boat's API: the view's program really runs
    /// (the stand-in above, in a home folder of its own), started, written to and stopped by the
    /// commands the server sends the fake Boat. Nothing here ran at Boat.
    #[test]
    fn a_computer_at_boat_is_watched_and_taken_over_across_boats_command_call_and_never_woken_by_looking() {
        use crate::computers::tests::{BOAT_KEY, at_boat};
        use rivet_computer::Provider;
        use rivet_computer::boat::Boat;
        use rivet_computer::fake_boat::FakeBoat;
        let dir = std::env::temp_dir().join(format!("burrow-bubble-screen-boat-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let said = stand_in(&dir);
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let program = dir.join("bin").join(PROGRAM[0]);
        rivet_computer::fake::program(&program, &format!("#!/bin/sh\nexec sh '{}'\n", dir.join("view.sh").display()));
        let pipes = dir.join("home/.cache/rivet-computer/pipes");
        let fake = FakeBoat::start(BOAT_KEY);
        fake.polls(0);
        {
            let d = dir.clone();
            fake.running(move |command, env| {
                if !command.contains("/pipes/") {
                    return None;
                }
                let mut c = std::process::Command::new("sh");
                c.arg("-c").arg(command).envs(env.iter().map(|(k, v)| (k, v))).env("HOME", d.join("home")).env("PATH", format!("{}:{}", d.join("bin").display(), std::env::var("PATH").unwrap_or_default()));
                Some(c)
            });
        }
        let held = Arc::new(Mutex::new(None));
        let (addr, code, _) = {
            let held = held.clone();
            start_all("screen-boat", None, |data| {
                let all = at_boat(data, &fake, crate::computers::Caps { boat_idle: Duration::ZERO, lease: Duration::from_millis(1500), ..Default::default() });
                *lock(&held) = Some(all.clone());
                Some(all)
            })
        };
        let all: Arc<Computers> = lock(&held).clone().unwrap();
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        let laptop = bearer(&owner["token"]);
        let a = [("Authorization", laptop.as_str())];
        assert_eq!(call(&addr, "PUT", "/api/v1/computers/boat-key", &a, Some(json!({ "key": BOAT_KEY }))).0, 200);
        let (_, _, made) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Ada", "title": "Researcher" })));
        let id = made["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{id}"), &a, Some(json!({ "computer": { "on": true } }))).0, 204);
        let post = |what: &str, body: Option<Value>| call(&addr, "POST", &format!("/api/v1/riveting/rivets/{id}/screen/{what}"), &a, body);
        let asleep = json!({ "type": "state", "state": "asleep", "rivet": "Ada", "sentence": "Ada's computer is asleep. Wake it to watch its screen." });
        let resumes = || fake.requests().iter().filter(|r| r.ends_with("/resume")).count();

        // Looking makes and starts nothing at Boat; the person's Wake does.
        assert_eq!(next(&mut open_view(&addr, &laptop, &id), |_| true), asleep);
        assert!(fake.sandboxes().is_empty(), "watching made no computer at Boat: {:?}", fake.requests());
        assert_eq!(post("wake", None).0, 204);
        let at = fake.sandboxes()[0].id.clone();
        assert_eq!((fake.sandboxes().len(), fake.sandbox(&at).unwrap().starts), (1, 1));

        // The screen crosses Boat's command call as text and arrives as the bytes it was.
        let mut view = open_view(&addr, &laptop, &id);
        assert_eq!(next(&mut view, |e| e["type"] == "state" && e["state"] == "watching")["size"], json!([1280, 800]));
        assert_eq!(next(&mut view, |e| e["type"] == "frame")["png"], crate::engines::base64(b"whole"));
        all.sweep();
        assert!(fake.sandbox(&at).unwrap().stopped_at.is_none(), "a watched computer at Boat isn't stopped for being idle");

        // Take Over: a click goes in as one short command and the changed part comes back.
        assert_eq!(post("input", Some(json!({ "do": "click", "x": 1, "y": 1 }))).2["error"], "Take over the screen first.");
        assert_eq!(post("take-over", None).0, 204);
        assert_eq!(post("input", Some(json!({ "do": "click", "x": 40, "y": 50 }))).0, 204);
        assert_eq!(next(&mut view, |e| e["type"] == "frame" && e["full"] == false)["png"], crate::engines::base64(b"part"));
        assert!(until(|| std::fs::read_to_string(&said).unwrap_or_default().contains(r#"{"button":"left","count":1,"do":"click","x":40,"y":50}"#)), "{:?}", std::fs::read_to_string(&said));
        let tag = lock(&all.screens).keys().next().cloned().unwrap();
        let hub = lock(&all.screens)[&tag].clone();
        assert!(hub.computer.taken_over());
        assert_eq!(fake.sandbox(&at).unwrap().inbound, "boat-only", "the computer is closed to incoming connections throughout");

        // The computer stops under the view (Boat's own timer, or its dashboard): the view ends,
        // the take-over with it, and looking again doesn't start it.
        Boat::new(BOAT_KEY).at(&fake.url).stop(&at).unwrap();
        assert_eq!(next(&mut view, |e| e["state"] == "ended")["sentence"], "The screen stopped. Watch again to start it.");
        assert!(until(|| lock(&all.screens).is_empty() && !hub.computer.taken_over()));
        assert_eq!(next(&mut open_view(&addr, &laptop, &id), |_| true), asleep);
        assert_eq!((fake.sandbox(&at).unwrap().starts, resumes()), (1, 0), "nothing but the person's Wake starts it: {:?}", fake.requests());

        // Woken again and watched, then closed: the program in the computer is stopped, and the
        // idle computer is stopped as before.
        assert_eq!(post("wake", None).0, 204);
        assert_eq!((fake.sandbox(&at).unwrap().starts, resumes()), (2, 1));
        let mut view = open_view(&addr, &laptop, &id);
        next(&mut view, |e| e["type"] == "frame");
        assert_eq!(std::fs::read_dir(&pipes).unwrap().count(), 1, "one program runs for the screen");
        drop(view);
        assert!(until(|| lock(&all.screens).is_empty() && std::fs::read_dir(&pipes).unwrap().count() == 0), "closing the view ends the program at Boat");
        assert!(
            until(|| {
                all.sweep();
                fake.sandbox(&at).unwrap().stopped_at.is_some()
            }),
            "with no view, the idle computer is stopped as before"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn input_is_rebuilt_from_what_each_kind_takes_and_kept_on_the_screen() {
        let size = (1280, 800);
        assert_eq!(checked(&json!({ "do": "click", "x": 10, "y": 20, "count": 9, "extra": "dropped" }), size).unwrap(), json!({ "do": "click", "x": 10, "y": 20, "button": "left", "count": 3 }));
        assert_eq!(checked(&json!({ "do": "scroll", "x": 1, "y": 1, "down": -99 }), size).unwrap()["down"], -20);
        assert_eq!(checked(&json!({ "do": "type", "text": "héllo" }), size).unwrap(), json!({ "do": "type", "text": "héllo" }));
        assert_eq!(checked(&json!({ "do": "key", "keys": "ctrl+s Return" }), size).unwrap()["keys"], "ctrl+s Return");
        for bad in [
            json!({ "do": "click", "x": 1280, "y": 0 }),
            json!({ "do": "move", "x": -1, "y": 0 }),
            json!({ "do": "down", "x": 1, "y": 1, "button": "fourth" }),
            json!({ "do": "type", "text": "" }),
            json!({ "do": "type", "text": "x".repeat(4001) }),
            json!({ "do": "key", "keys": "ctrl+s\n" }),
            json!({ "do": "run", "command": "ls" }),
        ] {
            assert!(matches!(checked(&bad, size), Err(Error::BadRequest(_))), "{bad}");
        }
    }
}
