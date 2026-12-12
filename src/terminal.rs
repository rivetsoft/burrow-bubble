//! A terminal in a Rivet's computer, for the person's paired computer: Open Terminal in Riveting.
//!
//! It has the screen's shape ([crate::screen]): an event stream out, posts in, and the computer
//! reached only through its provider's pipe, so it opens no port. The server runs a login shell
//! as the plain user `rivet` in a pseudo-terminal inside the computer
//! ([rivet_computer::terminal]), made with the `python3` every computer has, so no computer is
//! made again for it. The same pipe carries it at Boat, written from Boat's documentation and
//! checked against a stand-in for its API only.
//!
//! Who: a paired computer only, as Take Over is. A terminal runs anything the Rivet's user can,
//! so a phone, a guest and an agent's token are refused, and every open is written to the
//! activity log.
//!
//! Limits. A device has one terminal per Rivet: opening it again ends the one before. It ends
//! when its stream closes, [crate::screen::LEASE] after the last sign of its viewer (typing, a
//! new size, or the sign Riveting sends every few seconds), and [IDLE] after the last typing.
//! While it's open the computer holds its place among the running computers as a tool call
//! does, so it isn't stopped for being idle and its time counts toward the person's hours.
//! Opening never wakes a computer: one that's asleep says so, and the person wakes it.
//!
//! The Rivet's tools are not paused: a terminal is beside the Rivet, not instead of it.

use std::io::{BufReader, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Json, Path as UrlPath, RawQuery, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use rivet_computer::provider::{Piped, Stop};
use rivet_computer::terminal::{self, Said};
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};

use crate::auth::{Error, Scope};
use crate::computers::Computers;
use crate::http::{App, lock_cloud, now};
use crate::screen::{Who, chunk, event_stream, lock, who};

/// How long a terminal stays open with nothing typed.
pub const IDLE: Duration = Duration::from_secs(15 * 60);
/// For this server's live checks only: [IDLE] in seconds, so a check needn't wait 15 minutes.
/// Not a setting for a server people use.
pub const IDLE_TEST_ENV: &str = "BURROW_BUBBLE_TEST_TERMINAL_IDLE_SECONDS";
/// How often the program in the computer hears that the server is still there.
const PING: Duration = Duration::from_secs(5);
/// How often a terminal's stream checks that its device is still a paired computer.
const BEAT: Duration = Duration::from_secs(5);
/// The most typing one post carries, in bytes; a paste comes in several.
const INPUT_MAX: usize = 8 * 1024;
const TO: &str = "to open a terminal";
const STOPPED: &str = "The terminal stopped. Open it again to carry on.";

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/riveting/rivets/{id}/terminal", get(open)).route("/api/v1/riveting/rivets/{id}/terminal/input", post(input)).route("/api/v1/riveting/rivets/{id}/terminal/wake", post(wake))
}

struct Inner {
    stdin: Option<Box<dyn Write + Send>>,
    /// Ends the shell when dropped.
    child: Option<Stop>,
    /// The last sign of the viewer, and the last typing.
    sign: Instant,
    typed: Instant,
    /// Why it ended, once it has. Empty when its own stream closed.
    ended: Option<String>,
}

/// One terminal: a shell in one Rivet's computer, for one device.
pub(crate) struct Terminal {
    all: Arc<Computers>,
    instance: String,
    rivet: String,
    person: String,
    /// The Rivet's name, for sentences.
    name: String,
    device: String,
    inner: Mutex<Inner>,
    /// Set when it ended, for its stream.
    gone: watch::Sender<bool>,
}

/// A span of time in words: "15 minutes".
fn span(d: Duration) -> String {
    let s = d.as_secs();
    let (n, unit) = if s >= 60 { (s / 60, "minute") } else { (s, "second") };
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

impl Terminal {
    fn key(&self) -> (String, String) {
        (format!("{}.{}", self.instance, self.rivet), self.device.clone())
    }

    fn ended(&self) -> bool {
        lock(&self.inner).ended.is_some()
    }

    fn state(&self, state: &str, sentence: &str) -> Bytes {
        chunk(&json!({ "type": "state", "state": state, "rivet": self.name, "sentence": sentence }).to_string())
    }

    /// Sends a line to the program in the computer. False when it's gone.
    fn tell(&self, line: &str) -> bool {
        let mut i = lock(&self.inner);
        let Some(stdin) = i.stdin.as_mut() else { return false };
        stdin.write_all(line.as_bytes()).and_then(|_| stdin.flush()).is_ok()
    }

    /// Ends the shell and tells the stream why (nothing when the stream itself closed).
    pub(crate) fn end(self: &Arc<Self>, why: &str) {
        let (stdin, child) = {
            let mut i = lock(&self.inner);
            if i.ended.is_some() {
                return;
            }
            i.ended = Some(why.to_string());
            (i.stdin.take(), i.child.take())
        };
        {
            let mut all = lock(&self.all.terminals);
            if all.get(&self.key()).is_some_and(|t| Arc::ptr_eq(t, self)) {
                all.remove(&self.key());
            }
        }
        let _ = self.gone.send(true);
        drop(stdin);
        let term = self.clone();
        std::thread::spawn(move || {
            // Its input closed, the program hangs up on the shell and ends; this makes sure,
            // however the computer's provider carries it.
            drop(child);
            term.all.unwatch(&term.instance, &term.rivet);
        });
    }

    /// Reads what the program says and passes it on, until it ends. The stream takes it at its
    /// own speed: a viewer that's slow holds the shell back instead of losing what it printed.
    fn read(self: Arc<Self>, out: impl std::io::Read, tx: mpsc::Sender<Bytes>) {
        let mut from = BufReader::new(out);
        let mut started = false;
        let mut why = None;
        while let Some(said) = terminal::read(&mut from) {
            let event = match said {
                Said::Started => {
                    started = true;
                    self.state("open", "")
                }
                Said::Out(bytes) => chunk(&json!({ "type": "out", "bytes": crate::engines::base64(&bytes) }).to_string()),
                Said::Exited(_) => {
                    why = Some("The shell ended. Open the terminal again for a new one.");
                    break;
                }
            };
            if tx.blocking_send(event).is_err() {
                break;
            }
        }
        self.end(why.unwrap_or(if started { STOPPED } else { "The terminal couldn't start. Try again in a minute." }));
    }

    /// Tells the program the server is still there, and ends the terminal when its viewer went
    /// quiet, when nothing was typed for a while, and when the person's hours run out.
    fn keep(self: Arc<Self>) {
        let (mut pinged, mut counted) = (Instant::now(), Instant::now());
        let (lease, idle) = (self.all.caps.lease, self.all.caps.terminal_idle);
        while !self.ended() {
            std::thread::sleep(Duration::from_millis(250));
            if pinged.elapsed() >= PING {
                pinged = Instant::now();
                self.tell(terminal::STILL);
            }
            let (sign, typed) = {
                let i = lock(&self.inner);
                (i.sign, i.typed)
            };
            if sign.elapsed() > lease {
                self.end("The terminal closed because the window showing it stopped answering.");
            } else if typed.elapsed() > idle {
                self.end(&format!("The terminal closed after {} with nothing typed. Open it again to carry on.", span(idle)));
            } else if counted.elapsed() >= Duration::from_secs(30) {
                counted = Instant::now();
                if self.all.over_hours(&self.person) {
                    self.end("This month's computer time on this server is used up, so the terminal closed.");
                }
            }
        }
    }
}

/// A state the window shows instead of the terminal, with what to do.
fn shown(state: &str, rivet: &str, sentence: &str) -> Value {
    json!({ "type": "state", "state": state, "rivet": rivet, "sentence": sentence })
}

fn asleep(name: &str) -> Value {
    shown("asleep", name, &format!("{name}'s computer is asleep. Wake it to open a terminal."))
}

/// Starts the shell for this device. Err is what to show instead.
fn start(w: &Who, cols: u16, rows: u16) -> Result<(Arc<Terminal>, mpsc::Receiver<Bytes>), Value> {
    let key = (format!("{}.{}", w.instance, w.rivet), w.session.device.clone());
    let before = lock(&w.all.terminals).get(&key).cloned();
    if let Some(before) = before {
        before.end("This terminal was opened again on this computer, so this one closed.");
    }
    let computer = match w.all.watch(&w.instance, &w.session.person, &w.rivet, &w.settings, false) {
        Ok(c) => c,
        Err(None) => return Err(asleep(&w.name)),
        Err(Some(why)) => return Err(shown("refused", &w.name, &why)),
    };
    let argv = terminal::argv(cols, rows);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    let Piped { input, output, stop } = match computer.pipe(&argv, &[]) {
        Ok(p) => p,
        Err(e) => {
            w.all.unwatch(&w.instance, &w.rivet);
            // Stopped since this server last used it, by its provider or by hand: it stays stopped.
            return Err(match e.as_str() {
                rivet_computer::provider::ASLEEP => asleep(&w.name),
                rivet_computer::provider::NOT_HERE => shown("unavailable", &w.name, "A terminal isn't available yet for computers where this one runs."),
                _ => shown("refused", &w.name, &format!("The terminal couldn't be opened. {e}")),
            });
        }
    };
    let term = Arc::new(Terminal {
        all: w.all.clone(),
        instance: w.instance.clone(),
        rivet: w.rivet.clone(),
        person: w.session.person.clone(),
        name: w.name.clone(),
        device: w.session.device.clone(),
        inner: Mutex::new(Inner { stdin: Some(input), child: Some(stop), sign: Instant::now(), typed: Instant::now(), ended: None }),
        gone: watch::Sender::new(false),
    });
    lock(&w.all.terminals).insert(key, term.clone());
    let (tx, rx) = mpsc::channel(64);
    let reader = term.clone();
    std::thread::spawn(move || reader.read(output, tx));
    let keeper = term.clone();
    std::thread::spawn(move || keeper.keep());
    Ok((term, rx))
}

/// A stream's hold on its terminal, which ends with the stream however that ends.
struct Viewer(Arc<Terminal>);

impl Drop for Viewer {
    fn drop(&mut self) {
        self.0.end("");
    }
}

fn paired_computer(w: &Who) -> Result<(), Error> {
    crate::riveting::full(&w.session, "open a terminal in a Rivet's computer")
}

/// GET .../terminal?cols=&rows=: the terminal's event stream, for a paired computer. First its
/// state ("starting", then "open"), then "out" with what the shell printed, as base64, and
/// "ended" with why. A computer that's asleep gets one state saying so, and the stream ends:
/// opening a terminal wakes nothing.
async fn open(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, RawQuery(q): RawQuery) -> Result<Response, Error> {
    let w = who(&app, &headers, &id, TO).await?;
    paired_computer(&w)?;
    let token = crate::http::token_of(&headers).ok_or(Error::Unauthorized)?;
    let number = |key: &str, or: u16, most: u16| crate::riveting::decoded(&q, key).and_then(|v| v.parse::<u16>().ok()).unwrap_or(or).clamp(2, most);
    let (cols, rows) = (number("cols", 80, 1000), number("rows", 24, 500));
    let (person, device, name, rivet) = (w.session.person.clone(), w.session.device.clone(), w.name.clone(), w.rivet.clone());
    let started = tokio::task::spawn_blocking(move || start(&w, cols, rows)).await.map_err(|e| Error::Internal(e.to_string()))?;
    let (term, rx) = match started {
        Ok(started) => started,
        Err(state) => return Ok(event_stream(Body::from(chunk(&state.to_string())))),
    };
    lock_cloud(&app.cloud).audit(now(), Some(&person), Some(&device), "opened a terminal in a Rivet's computer", &format!("{name} ({rivet})"));
    let first = Some(term.state("starting", ""));
    let gone = term.gone.subscribe();
    let mut beat = tokio::time::interval(BEAT);
    beat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let state = (first, rx, gone, beat, Viewer(term), app.cloud.clone(), token, app.rivetings.stopping.subscribe(), false);
    let stream = futures_util::stream::unfold(state, |(mut first, mut rx, mut gone, mut beat, viewer, cloud, token, mut stopping, done)| async move {
        if done || *stopping.borrow_and_update() {
            return None;
        }
        if let Some(c) = first.take() {
            return Some((Ok::<_, std::convert::Infallible>(c), (first, rx, gone, beat, viewer, cloud, token, stopping, false)));
        }
        let ended = |t: &Terminal| t.state("ended", lock(&t.inner).ended.as_deref().unwrap_or(STOPPED));
        let (c, done) = tokio::select! {
            biased;
            _ = stopping.changed() => return None,
            // What the shell printed before it ended comes before its end.
            got = rx.recv() => match got {
                Some(event) => (event, false),
                None => (ended(&viewer.0), true),
            },
            _ = gone.changed() => (ended(&viewer.0), true),
            _ = beat.tick() => {
                if !lock_cloud(&cloud).session(&token, now()).is_ok_and(|s| s.scope == Scope::Full) {
                    return None;
                }
                (Bytes::from_static(b": still here\n\n"), false)
            }
        };
        Some((Ok(c), (first, rx, gone, beat, viewer, cloud, token, stopping, done)))
    });
    Ok(event_stream(Body::from_stream(stream)))
}

/// POST .../terminal/wake: wakes the computer, at the person's word, so a terminal can open.
async fn wake(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    let w = who(&app, &headers, &id, TO).await?;
    paired_computer(&w)?;
    tokio::task::spawn_blocking(move || crate::screen::wake_now(&w)).await.map_err(|e| Error::Internal(e.to_string()))??;
    Ok(StatusCode::NO_CONTENT)
}

/// POST .../terminal/input: `{ "bytes": base64 }` is typing, `{ "cols", "rows" }` a new size,
/// and anything else only a sign that the viewer is still there.
async fn input(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let w = who(&app, &headers, &id, TO).await?;
    paired_computer(&w)?;
    let term = lock(&w.all.terminals).get(&(format!("{}.{}", w.instance, w.rivet), w.session.device.clone())).cloned().filter(|t| !t.ended()).ok_or_else(|| Error::Conflict("Open the terminal on this computer first.".into()))?;
    let mut line = String::new();
    let typing = body.get("bytes").is_some();
    if typing {
        let bytes = body["bytes"].as_str().and_then(crate::engines::unbase64).filter(|b| b.len() <= INPUT_MAX).ok_or_else(|| Error::BadRequest("Typing comes as base64, 8 KB at a time at most.".into()))?;
        line.push_str(&terminal::typing(&bytes));
    }
    if body.get("cols").is_some() || body.get("rows").is_some() {
        let side = |key: &str, most: u64| body[key].as_u64().filter(|n| (2..=most).contains(n)).map(|n| n as u16).ok_or_else(|| Error::BadRequest("A terminal is from 2 to 1000 columns and 2 to 500 rows.".into()));
        line.push_str(&terminal::resizing(side("cols", 1000)?, side("rows", 500)?));
    }
    {
        let mut i = lock(&term.inner);
        i.sign = Instant::now();
        if typing {
            i.typed = i.sign;
        }
    }
    if !line.is_empty() && !term.tell(&line) {
        return Err(Error::Conflict(STOPPED.into()));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_all};
    use crate::screen::tests::{next, open_stream, until};
    use rivet_computer::fake::Fake;
    use std::io::BufReader;
    use std::net::TcpStream;

    fn has_python() -> bool {
        ["python3", "bash"].iter().all(|p| std::process::Command::new(p).arg("--version").stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status().is_ok_and(|s| s.success()))
    }

    /// Computers whose terminal really runs, here: the program the server would start in the
    /// computer, with a plain `bash` for its login shell and `home` as its home folder.
    fn real_shells(home: &std::path::Path) -> Arc<Fake> {
        let home = home.to_path_buf();
        std::fs::create_dir_all(&home).unwrap();
        Arc::new(Fake::new().spawning(move |argv| {
            assert_eq!((argv[0], argv[1], argv[2], &argv[6..]), ("python3", "-I", "-c", &["bash", "-l"][..]), "a login shell, through the python3 the computer has, kept from the home folder's Python files");
            let mut c = std::process::Command::new("python3");
            c.args(&argv[1..6]).args(["bash", "--norc", "--noprofile"]).env("HOME", &home).env("PS1", "$ ").env_remove("ENV").current_dir(&home);
            c
        }))
    }

    /// What the shell printed, read until it holds `want`.
    fn printed(view: &mut BufReader<TcpStream>, want: &str) -> String {
        let mut all = Vec::new();
        loop {
            let e = next(view, |e| e["type"] == "out" || e["state"] == "ended");
            assert_eq!(e["type"], "out", "the terminal ended before {want:?}: {e} after {:?}", String::from_utf8_lossy(&all));
            all.extend(crate::engines::unbase64(e["bytes"].as_str().unwrap()).unwrap());
            let text = String::from_utf8_lossy(&all);
            if text.contains(want) {
                return text.to_string();
            }
        }
    }

    fn logged(data: &std::path::Path, action: &str) -> Vec<String> {
        let db = rusqlite::Connection::open(crate::store::db_path(data)).unwrap();
        let mut q = db.prepare("SELECT detail FROM audit WHERE action = ?1 ORDER BY rowid").unwrap();
        q.query_map([action], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    struct Scene {
        addr: String,
        data: std::path::PathBuf,
        all: Arc<Computers>,
        fake: Arc<Fake>,
        laptop: String,
        phone: String,
        /// The Rivet Ada, whose computer is on.
        id: String,
    }

    fn scene(name: &str, caps: crate::computers::Caps) -> Scene {
        let home = std::env::temp_dir().join(format!("burrow-bubble-{name}-home-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let fake = real_shells(&home);
        let held = Arc::new(Mutex::new(None));
        let (addr, code, data) = {
            let (fake, held) = (fake.clone(), held.clone());
            start_all(name, None, move |data| {
                let all = Computers::new(fake, data, caps, None);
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
        let (_, _, made) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Ada", "title": "Researcher" })));
        let id = made["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{id}"), &a, Some(json!({ "computer": { "on": true } }))).0, 204);
        Scene { addr, data, all, fake, laptop, phone: bearer(&phone["token"]), id }
    }

    impl Scene {
        fn path(&self) -> String {
            format!("/api/v1/riveting/rivets/{}/terminal", self.id)
        }

        fn post(&self, auth: &str, what: &str, body: Option<Value>) -> (u16, Value) {
            let (status, _, said) = call(&self.addr, "POST", &format!("{}/{what}", self.path()), &[("Authorization", auth)], body);
            (status, said)
        }

        fn typed(&self, text: &str) {
            assert_eq!(self.post(&self.laptop, "input", Some(json!({ "bytes": crate::engines::base64(text.as_bytes()) }))).0, 204);
        }

        fn open(&self, size: &str) -> BufReader<TcpStream> {
            open_stream(&self.addr, &self.laptop, &format!("{}{size}", self.path()))
        }
    }

    #[test]
    fn only_a_paired_computer_opens_a_terminal_and_opening_wakes_nothing() {
        let s = scene("terminal-who", crate::computers::Caps { idle: Duration::ZERO, ..Default::default() });
        let a = [("Authorization", s.laptop.as_str())];

        // A phone, an agent's token, a guest and nobody are each refused, for every request.
        let (_, _, agent) = call(&s.addr, "POST", "/api/v1/agents", &a, Some(json!({ "name": "Script", "rights": ["notes:read", "notes:change"] })));
        assert!(agent["token"].is_string(), "{agent}");
        let agent = bearer(&agent["token"]);
        let (_, _, other) = call(&s.addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Bo", "title": "Writer" })));
        let (_, _, room) = call(&s.addr, "POST", "/api/v1/riveting/rooms", &a, Some(json!({ "name": "Trip", "members": [s.id, other["id"]], "lead": s.id })));
        let (_, _, invite) = call(&s.addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": room["id"], "access": "edit", "name": "Lee" })));
        let (_, _, guest) = call(&s.addr, "POST", "/api/v1/join", &[], Some(json!({ "code": invite["code"], "name": "Lee", "device": "Desk" })));
        assert!(guest["token"].is_string(), "{invite} {guest}");
        let guest = bearer(&guest["token"]);
        for (who, auth, status) in [("a phone", s.phone.as_str(), 403), ("an agent", agent.as_str(), 401), ("a guest", guest.as_str(), 403), ("nobody", "", 401)] {
            let h: Vec<(&str, &str)> = if auth.is_empty() { Vec::new() } else { vec![("Authorization", auth)] };
            for (method, path, body) in [("GET", s.path(), None), ("POST", format!("{}/wake", s.path()), None), ("POST", format!("{}/input", s.path()), Some(json!({ "bytes": "bHMK" })))] {
                assert_eq!(call(&s.addr, method, &path, &h, body).0, status, "{who}: {method} {path}");
            }
        }
        assert_eq!(call(&s.addr, "GET", &s.path(), &[("Authorization", s.phone.as_str())], None).2["error"], "Only a paired computer can open a terminal in a Rivet's computer.");
        assert!(s.fake.computers().is_empty(), "nothing was made or woken for any of them: {:?}", s.fake.calls());
        assert_eq!(call(&s.addr, "GET", "/api/v1/riveting/rivets/nobody/terminal", &a, None).0, 404, "a Rivet that isn't the person's");

        // The overview tells each device what it may do, so a window offers nothing it'd be refused.
        let may = |auth: &str| call(&s.addr, "GET", "/api/v1/riveting", &[("Authorization", auth)], None).2["computers"].clone();
        assert_eq!((may(&s.laptop)["terminal"].clone(), may(&s.laptop)["files"].clone()), (json!(true), json!("write")));
        assert_eq!((may(&s.phone)["terminal"].clone(), may(&s.phone)["files"].clone()), (json!(false), json!("read")));

        // Asleep, opening says so and wakes nothing; the person wakes it.
        let mut view = s.open("");
        assert_eq!(next(&mut view, |_| true), json!({ "type": "state", "state": "asleep", "rivet": "Ada", "sentence": "Ada's computer is asleep. Wake it to open a terminal." }));
        assert!(s.fake.computers().values().all(|c| !c.running), "{:?}", s.fake.calls());
        assert_eq!(s.post(&s.laptop, "input", Some(json!({ "bytes": "bHMK" }))), (409, json!({ "error": "Open the terminal on this computer first." })));
        assert!(logged(&s.data, "opened a terminal in a Rivet's computer").is_empty(), "a terminal that didn't open isn't logged as one");
        assert_eq!(s.post(&s.laptop, "wake", None).0, 204);
        assert!(s.fake.computers().values().all(|c| c.running));

        // A computer turned off says so.
        assert_eq!(call(&s.addr, "PATCH", &format!("/api/v1/riveting/rivets/{}", s.id), &a, Some(json!({ "computer": { "on": false } }))).0, 204);
        assert_eq!(call(&s.addr, "GET", &s.path(), &a, None).2["error"], "Ada's computer is off. Turn it on under Computer in Ada's details to open a terminal.");
    }

    #[test]
    fn a_command_typed_runs_in_the_computer_and_the_terminal_follows_its_size_and_ends_with_its_stream() {
        if !has_python() {
            eprintln!("skipped: no python3 or bash on this machine");
            return;
        }
        let s = scene("terminal", crate::computers::Caps { idle: Duration::ZERO, ..Default::default() });
        let a = [("Authorization", s.laptop.as_str())];
        assert_eq!(s.post(&s.laptop, "wake", None).0, 204);

        let mut view = s.open("?cols=100&rows=30");
        assert_eq!(next(&mut view, |_| true), json!({ "type": "state", "state": "starting", "rivet": "Ada", "sentence": "" }));
        assert_eq!(next(&mut view, |e| e["type"] == "state")["state"], "open");
        assert_eq!(logged(&s.data, "opened a terminal in a Rivet's computer"), [format!("Ada ({})", s.id)], "each open is in the activity log");
        s.typed("echo $((6*7)) in $(basename \"$PWD\"); stty size\n");
        let out = printed(&mut view, "30 100\r\n");
        assert!(out.contains(&format!("42 in burrow-bubble-terminal-home-{}\r\n", std::process::id())), "{out:?}");

        // A new size reaches the shell.
        assert_eq!(s.post(&s.laptop, "input", Some(json!({ "cols": 132, "rows": 43 }))).0, 204);
        s.typed("stty size\n");
        printed(&mut view, "43 132\r\n");
        assert_eq!(s.post(&s.laptop, "input", Some(json!({ "cols": 1, "rows": 43 }))).0, 400);
        assert_eq!(s.post(&s.laptop, "input", Some(json!({ "bytes": "not base64!" }))).0, 400);
        assert_eq!(s.post(&s.laptop, "input", Some(json!({ "bytes": crate::engines::base64(&vec![b'a'; INPUT_MAX + 1]) }))).0, 400, "too much typing at once");
        assert_eq!(s.post(&s.phone, "input", Some(json!({ "bytes": "bHMK" }))).0, 403, "a phone can't type in the computer's terminal");

        // The computer stays awake under a terminal.
        s.all.sweep();
        assert!(s.fake.computers().values().all(|c| c.running), "a computer with a terminal open isn't stopped for being idle");

        // Opened again on the same computer, the one before ends and the new one is its own shell.
        s.typed("MARK=first\n");
        let mut again = s.open("");
        assert_eq!(next(&mut view, |e| e["state"] == "ended")["sentence"], "This terminal was opened again on this computer, so this one closed.");
        assert_eq!(next(&mut again, |e| e["type"] == "state" && e["state"] != "starting")["state"], "open");
        s.typed("echo mark=$MARK.\n");
        printed(&mut again, "mark=.\r\n");
        assert_eq!(lock(&s.all.terminals).len(), 1);
        assert_eq!(logged(&s.data, "opened a terminal in a Rivet's computer").len(), 2);

        // The shell ending ends the terminal, after what it printed last.
        s.typed("echo bye; exit\n");
        printed(&mut again, "bye\r\n");
        assert_eq!(next(&mut again, |e| e["type"] == "state"), json!({ "type": "state", "state": "ended", "rivet": "Ada", "sentence": "The shell ended. Open the terminal again for a new one." }));
        assert!(until(|| lock(&s.all.terminals).is_empty()));

        // A stream that closes ends its shell, and the computer goes back to stopping when idle.
        let mut third = s.open("");
        assert_eq!(next(&mut third, |e| e["type"] == "state" && e["state"] != "starting")["state"], "open");
        let mark = s.data.join("hung-up");
        s.typed(&format!("trap 'echo yes > {}; exit' HUP; echo ready; while :; do sleep 0.1; done\n", mark.display()));
        printed(&mut third, "ready\r\n");
        drop(third);
        // The server sees a closed stream when it next writes to it, within a few seconds.
        assert!((0..4).any(|_| until(|| lock(&s.all.terminals).is_empty())), "the terminal ended when its stream closed");
        assert!(until(|| mark.exists()), "the shell got a hangup");
        assert!(
            until(|| {
                s.all.sweep();
                s.fake.computers().values().all(|c| !c.running)
            }),
            "with no terminal, the idle computer is stopped as before"
        );

        // Turning the computer off closes a terminal that's open.
        assert_eq!(s.post(&s.laptop, "wake", None).0, 204);
        let mut fourth = s.open("");
        assert_eq!(next(&mut fourth, |e| e["type"] == "state" && e["state"] != "starting")["state"], "open");
        assert_eq!(call(&s.addr, "PATCH", &format!("/api/v1/riveting/rivets/{}", s.id), &a, Some(json!({ "computer": { "on": false } }))).0, 204);
        assert_eq!(next(&mut fourth, |e| e["state"] == "ended")["sentence"], "This Rivet's computer was turned off, so the terminal closed.");
    }

    #[test]
    fn a_terminal_ends_when_its_viewer_goes_quiet_and_when_nothing_is_typed_for_a_while() {
        if !has_python() {
            eprintln!("skipped: no python3 or bash on this machine");
            return;
        }
        let s = scene("terminal-quiet", crate::computers::Caps { lease: Duration::from_millis(1500), terminal_idle: Duration::from_secs(6), ..Default::default() });
        assert_eq!(s.post(&s.laptop, "wake", None).0, 204);

        // Signs keep it past the lease; none end it, though its stream is still open.
        let mut view = s.open("");
        assert_eq!(next(&mut view, |e| e["type"] == "state" && e["state"] != "starting")["state"], "open");
        let opened = Instant::now();
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(500));
            assert_eq!(s.post(&s.laptop, "input", Some(json!({}))).0, 204, "a sign that the viewer is there");
        }
        assert_eq!(lock(&s.all.terminals).len(), 1, "kept by its signs past the lease");
        assert_eq!(next(&mut view, |e| e["state"] == "ended")["sentence"], "The terminal closed because the window showing it stopped answering.");
        assert!(opened.elapsed() < Duration::from_millis(5500), "it was the quiet that ended it");
        assert!(until(|| lock(&s.all.terminals).is_empty()));
        assert_eq!(s.post(&s.laptop, "input", Some(json!({}))).0, 409);

        // Signs alone don't count as typing: nothing typed for the limit closes it.
        let mut view = s.open("");
        assert_eq!(next(&mut view, |e| e["type"] == "state" && e["state"] != "starting")["state"], "open");
        s.typed("echo typed\n");
        let typed = Instant::now();
        let mut ended = None;
        while ended.is_none() && typed.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(400));
            if s.post(&s.laptop, "input", Some(json!({ "cols": 90, "rows": 30 }))).0 == 409 {
                ended = Some(typed.elapsed());
            }
        }
        let after = ended.expect("it closed");
        assert!(after >= Duration::from_secs(5), "not before the limit: {after:?}");
        assert_eq!(next(&mut view, |e| e["state"] == "ended")["sentence"], "The terminal closed after 6 seconds with nothing typed. Open it again to carry on.");
        assert_eq!(span(IDLE), "15 minutes");
    }
}
