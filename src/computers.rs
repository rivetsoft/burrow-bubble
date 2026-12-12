//! Computers for the Rivets that run on this server: one each, at a provider (`rivet_computer`),
//! off unless the owner sets it up. A computer runs in one of three places, which the owner
//! chooses in the web app (Preferences, Computers):
//!
//! - This server: rootless Podman on the machine Burrow Bubble runs on, reached over the socket the
//!   owner gives it (`BURROW_BUBBLE_COMPUTERS_SOCKET`). The default when the socket is there.
//! - Boat (boat.dev), recommended: a machine each, in the owner's own Boat account, with a key
//!   the owner pastes in, which is sealed at rest under `BURROW_BUBBLE_SECRET_KEY` as integration
//!   keys are, never sent back by any route, never logged and never put where a Rivet's
//!   provider can read it. Rivetsoft hosts nothing: the owner pays Boat directly.
//! - Incus: a container each (or a virtual machine), in one restricted project of the owner's own
//!   Incus, on this machine or another. The server joins it once with a trust token the owner
//!   makes for that project (`BURROW_BUBBLE_INCUS_TOKEN`), which leaves a client certificate in the
//!   data folder; one that reaches more than that project is refused.
//!
//! With none of them, no Rivet has a computer and nothing here runs, as before. Computers made in one
//! place stay there when the owner picks the other: their files don't move.
//!
//! Boat removes a stopped computer's disk after 14 days unused, so unless the owner turns it off,
//! the hourly pass wakes each Boat computer that has been stopped for 10 days for about a minute
//! (Boat bills for it), and never one whose Rivet is gone, archived or has its computer off.
//!
//! A Rivet's provider (claude, codex or grok) never reaches Podman. It gets one tool server,
//! `burrow-bubble computer-mcp SOCKET TOKEN`, which only passes its messages to this module over
//! the server's own socket, with a token kept in that Rivet's own folder. Everything else is
//! decided here: whose computer a token means, how many run at once, each person's hours for the
//! month, when an idle one stops, and which are removed because their Rivet is gone. The Podman
//! socket is hidden from every provider along with the rest of the server's data.
//!
//! A computer here has no folder of the server's or the person's in it and isn't given the
//! server's localhost, whatever its settings say, so nothing a person keeps from AI can be put in
//! one. Its network is otherwise the host's: pasta connects out as the Podman user, so without a
//! firewall rule on the host for that user (the README's "Close the private network") a computer
//! reaches the host's local network, its other containers and a cloud's metadata address. The
//! server checks that at start from a throwaway container ([NETWORK_CHECK]), and gives out no
//! computers here while it reaches any of them, unless the owner sets [OPEN_NETWORK_ENV].

use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use rivet_computer::boat::{self, Boat};
use rivet_computer::incus::{self, Incus};
use rivet_computer::{Computer, Image, Local, Provider, Runtime, Settings, State, mcp};
use serde_json::{Value, json};

use crate::auth::{Error, Scope, Session};
use crate::http::App;
use crate::integrations::Sealer;
use axum::Router;
use axum::extract::{Json, RawQuery, State as AxState};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post, put};

/// The rootless Podman socket of the machine the server runs on. Unset, Rivets have no computers.
pub const SOCKET_ENV: &str = "BURROW_BUBBLE_COMPUTERS_SOCKET";
/// How many computers run at once (by default 2).
pub const RUNNING_ENV: &str = "BURROW_BUBBLE_COMPUTERS_RUNNING";
/// The most memory one computer gets, in MB (by default 2048).
pub const MEMORY_ENV: &str = "BURROW_BUBBLE_COMPUTER_MEMORY_MB";
/// The most processors one computer gets (by default 2).
pub const CPUS_ENV: &str = "BURROW_BUBBLE_COMPUTER_CPUS";
/// The biggest home folder one computer may keep, in GB (by default 20).
pub const DISK_ENV: &str = "BURROW_BUBBLE_COMPUTER_DISK_GB";
/// The image computers are made from (by default the published image with the Rivet apps, at
/// the version this server was built with).
pub const IMAGE_ENV: &str = "BURROW_BUBBLE_COMPUTER_IMAGE";
/// How many computers run at once at Boat (by default 4).
pub const BOAT_RUNNING_ENV: &str = "BURROW_BUBBLE_BOAT_RUNNING";
/// The size of computers at Boat: small (by default), default or large.
pub const BOAT_SIZE_ENV: &str = "BURROW_BUBBLE_BOAT_SIZE";
/// Another address for Boat's API, for a fake Boat in tests and screenshots.
pub const BOAT_URL_ENV: &str = "BURROW_BUBBLE_BOAT_URL";
/// A trust token from the owner's Incus, made for one restricted project, which the server uses
/// once to join it. Unset, Rivets have no computers in Incus.
pub const INCUS_TOKEN_ENV: &str = "BURROW_BUBBLE_INCUS_TOKEN";
/// The Incus project computers are made in (by default rivet-computers).
pub const INCUS_PROJECT_ENV: &str = "BURROW_BUBBLE_INCUS_PROJECT";
/// How many computers run at once in Incus (by default 2).
pub const INCUS_RUNNING_ENV: &str = "BURROW_BUBBLE_INCUS_RUNNING";
/// The image computers in Incus are made from (by default images:debian/12).
pub const INCUS_IMAGE_ENV: &str = "BURROW_BUBBLE_INCUS_IMAGE";
/// 1 for virtual machines in Incus instead of containers.
pub const INCUS_VM_ENV: &str = "BURROW_BUBBLE_INCUS_VM";
/// 1 to give out computers on this server even when they reach its private network.
pub const OPEN_NETWORK_ENV: &str = "BURROW_BUBBLE_COMPUTERS_OPEN_NETWORK";
/// The incus command's folder, in the data folder: the remote and the server's client certificate.
const INCUS_DIR: &str = "incus";
/// The remote's name in that folder. From when the server was Rivet Cloud; an Incus already joined keeps it.
const INCUS_REMOTE: &str = "rivet-cloud";

const USAGE_FILE: &str = "computers-usage";
/// Where computers run, as the owner chose: server or boat.
const PLACE_FILE: &str = "computers-place";
/// The owner's Boat key, sealed.
const BOAT_KEY_FILE: &str = "computers-boat-key";
/// "off" when the owner turned the keep-alive off.
const KEEP_FILE: &str = "computers-keep-alive";
/// When each Boat computer was last kept alive: tag and seconds since 1970 on each line.
const KEPT_FILE: &str = "computers-kept";
/// What the Boat key is sealed with, besides the server's secret.
const BOAT_SEAL: &str = "computers.boat";
/// How long a Boat computer may stay stopped before it's kept alive, under Boat's 14 days.
const KEEP_EVERY: i64 = 10 * 86_400;
/// How long a Boat computer stays awake with no tool call: each wake is a start, which Boat
/// limits and may bill, so longer than on this server.
const BOAT_IDLE: Duration = Duration::from_secs(60 * 60);
const ID_FILE: &str = "computers-id";
const SOCKET_FILE: &str = "computers.sock";
const TOKEN_FILE: &str = "computer-token";
/// How long a tool call waits for a computer to stop when all that may run are in use.
const WAIT: Duration = Duration::from_secs(90);
const SWEEP: Duration = Duration::from_secs(30);
/// How often each awake computer's home folder is measured while no call runs in it.
const DISK_EVERY: Duration = Duration::from_secs(60);
/// There while the owner has asked for the Boat computers made before monitoring was turned off
/// to be made again.
const REMAKE_FILE: &str = "computers-remake";
/// How long until making them again is tried once more, when none could be made or one failed.
const REMAKE_EVERY: Duration = Duration::from_secs(5 * 60);
/// What a tool call is told while its Rivet's computer is being made again.
const REMAKING: &str = "Your computer is being made again at Boat, which takes a few minutes. Try again then.";
/// The least memory a computer on this server is made with when the server sizes them itself.
const FLOOR_MB: u32 = 1024;
/// Memory the server leaves for itself and the rest of the machine when it sizes them itself.
const SPARE_MB: u64 = 256;

/// What the server allows its computers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Caps {
    pub running: usize,
    pub memory_mb: u32,
    pub cpus: u32,
    /// The biggest home folder one computer may keep, in GB.
    pub disk_gb: u32,
    /// How long a computer stays awake with no tool call.
    pub idle: Duration,
    pub wait: Duration,
    /// What computers are made from: the Rivet image, pulled, with the plain image to fall back on.
    pub image: Image,
    /// How many run at once at Boat, how long one stays awake there with no tool call, and its size.
    pub boat_running: usize,
    pub boat_idle: Duration,
    pub boat_size: String,
    /// How many run at once in Incus. Each gets this server's memory and processors.
    pub incus_running: usize,
    /// How long a person's take-over of a screen lasts after the last sign of their view, and a
    /// terminal after the last sign of its window.
    pub lease: Duration,
    /// How long a person's terminal stays open with nothing typed.
    pub terminal_idle: Duration,
}

impl Default for Caps {
    fn default() -> Self {
        Caps { running: 2, memory_mb: 2048, cpus: 2, disk_gb: 20, idle: mcp::IDLE, wait: WAIT, image: Image::pulled(None), boat_running: 4, boat_idle: BOAT_IDLE, boat_size: boat::SIZES[0].into(), incus_running: 2, lease: crate::screen::LEASE, terminal_idle: crate::terminal::IDLE }
    }
}

/// A setting that is a number above zero, when the owner set it.
fn num(name: &str) -> Option<u32> {
    std::env::var(name).ok().and_then(|v| number(&v))
}

/// A setting's number. An empty value is a setting nobody set, which is what a compose file
/// passes for a variable left out, and so is 0 or anything that isn't a number.
fn number(value: &str) -> Option<u32> {
    value.trim().parse::<u32>().ok().filter(|n| *n > 0)
}

/// The memory this machine can still give out, in MB: MemAvailable in /proc/meminfo. None when
/// it can't be read. The server's own memory limit in a container isn't asked: computers run
/// beside the server, outside that limit, and a container reads the machine's own meminfo.
fn available_mb() -> Option<u64> {
    let meminfo = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb: u64 = meminfo.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.trim().trim_end_matches("kB").trim().parse().ok()?;
    Some(kb / 1024)
}

/// How many computers run at once on this server and the most memory one gets, from what the
/// owner set and the memory the machine has free, with a sentence for the log when there is one.
///
/// What the owner set always stands; when the two together are more than the machine has free,
/// the sentence warns and names both settings. With neither set, the server sizes itself: 2
/// computers with 2048 MB each when they fit, else one computer with what is free less
/// [SPARE_MB], in steps of 256 MB and 2048 MB at most. Under [FLOOR_MB], Err says why this
/// server gives Rivets no computers.
pub fn sized(running: Option<usize>, memory_mb: Option<u32>, available_mb: Option<u64>) -> Result<(usize, u32, Option<String>), String> {
    let d = Caps::default();
    let (most, each) = (running.unwrap_or(d.running), memory_mb.unwrap_or(d.memory_mb).max(256));
    let Some(free) = available_mb else { return Ok((most, each, None)) };
    let all = most as u64 * u64::from(each);
    if all <= free {
        return Ok((most, each, None));
    }
    if running.is_some() || memory_mb.is_some() {
        return Ok((most, each, Some(format!("WARNING: this machine has about {free} MB of memory free, and {most} computers with up to {each} MB each can use {all} MB. Lower {RUNNING_ENV} or {MEMORY_ENV} so they fit."))));
    }
    let one = (free.saturating_sub(SPARE_MB) / 256 * 256).min(u64::from(d.memory_mb)) as u32;
    if one < FLOOR_MB {
        return Err(format!("this machine has about {free} MB of memory free, and a Rivet's computer needs {FLOOR_MB} MB with {SPARE_MB} MB left for the rest. Free some memory and start the server again, or set {RUNNING_ENV} and {MEMORY_ENV} yourself."));
    }
    Ok((1, one, Some(format!("this machine has about {free} MB of memory free, so 1 computer runs at a time with up to {one} MB, instead of {} with up to {} MB each. Set {RUNNING_ENV} and {MEMORY_ENV} to choose yourself.", d.running, d.memory_mb))))
}

impl Caps {
    fn from_env() -> Caps {
        let d = Caps::default();
        let size = std::env::var(BOAT_SIZE_ENV).ok().map(|s| s.trim().to_string()).filter(|s| boat::SIZES.contains(&s.as_str()));
        Caps {
            running: num(RUNNING_ENV).map_or(d.running, |n| n as usize),
            memory_mb: num(MEMORY_ENV).unwrap_or(d.memory_mb).max(256),
            cpus: num(CPUS_ENV).unwrap_or(d.cpus),
            disk_gb: num(DISK_ENV).unwrap_or(d.disk_gb),
            image: Image::pulled(std::env::var(IMAGE_ENV).ok().as_deref()),
            boat_running: num(BOAT_RUNNING_ENV).map_or(d.boat_running, |n| n as usize),
            boat_size: size.unwrap_or(d.boat_size.clone()),
            incus_running: num(INCUS_RUNNING_ENV).map_or(d.incus_running, |n| n as usize),
            terminal_idle: num(crate::terminal::IDLE_TEST_ENV).map_or(d.terminal_idle, |s| Duration::from_secs(u64::from(s))),
            ..d
        }
    }
}

/// Whose computer a token means.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Seat {
    instance: String,
    person: String,
    rivet: String,
    settings: Settings,
}

impl Seat {
    /// The computer's Rivet tag at the provider: the instance and the Rivet, since two people's
    /// Rivets may share an id.
    fn tag(&self) -> String {
        tag(&self.instance, &self.rivet)
    }
}

fn tag(instance: &str, rivet: &str) -> String {
    format!("{instance}.{rivet}")
}

struct Awake {
    computer: Computer,
    place: Place,
    person: String,
    /// Tool calls running in it now.
    calls: usize,
    used: Instant,
    /// Since when its time is still to be counted.
    counted: Instant,
}

#[derive(Default)]
struct Inner {
    /// Seats by token, and each seat's token by its tag.
    seats: HashMap<String, Seat>,
    tokens: HashMap<String, String>,
    awake: HashMap<String, Awake>,
    /// The month the seconds are for, as 2026-12, and each person's seconds awake in it.
    month: String,
    seconds: HashMap<String, u64>,
    /// The computers whose last start failed, by tag, with what the runtime said, until a start
    /// works. Kept in memory only.
    failed: HashMap<String, String>,
    /// The computers being made again at Boat, by tag. No call enters one until it's done.
    remaking: BTreeSet<String>,
}

/// The Boat computers made before computers were made with monitoring off, which Boat keeps a
/// command history for until they're made again.
#[derive(Default)]
struct History {
    /// Their tags, as Boat last said. None until it was asked.
    keeping: Option<BTreeSet<String>>,
    /// The owner asked for them to be made again.
    wanted: bool,
    /// When that's tried next; None is now.
    again: Option<Instant>,
    /// What stopped the last try, for the owner.
    problem: Option<String>,
}

/// A person's computer hours for the month, when they have a limit.
type Hours = Box<dyn Fn(&str) -> Option<u64> + Send + Sync>;

/// What a Rivet's send_file is held to: the biggest file, in bytes, and whether an instance has
/// room for more, with a sentence for the Rivet when it's full.
type Sends = (u64, Box<dyn Fn(&str) -> Result<(), String> + Send + Sync>);

/// What a Rivet is told when its person's space on the server is used up.
pub const FULL: &str = "This person's Burrow Bubble is full, so nothing more can be sent into the conversation. Tell them: they can delete something or ask the server's owner for more space.";

/// Where Rivets' computers run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// This server, through its rootless Podman.
    Server,
    Boat,
    /// The owner's Incus, through a certificate for one restricted project.
    Incus,
}

impl Place {
    pub fn word(self) -> &'static str {
        match self {
            Place::Server => "server",
            Place::Boat => "boat",
            Place::Incus => "incus",
        }
    }

    fn parse(s: &str) -> Option<Place> {
        match s.trim() {
            "server" => Some(Place::Server),
            "boat" => Some(Place::Boat),
            "incus" => Some(Place::Incus),
            _ => None,
        }
    }
}

pub struct Computers {
    /// This server's own provider, when the owner gave it a Podman socket.
    local: Option<Arc<dyn Provider>>,
    /// The owner's Incus, when the server joined it, and whether it makes virtual machines.
    incus: Option<Arc<dyn Provider>>,
    incus_vm: bool,
    /// Boat with the owner's key, when one is saved and opens.
    boat: Mutex<Option<Arc<Boat>>>,
    /// Boat's API, and what seals the owner's key; None when the server has no secret to seal with.
    boat_url: String,
    sealer: Option<Sealer>,
    /// Where the owner chose computers run. None until they chose: this server when it can.
    chosen: Mutex<Option<Place>>,
    /// Whether Boat computers are woken before Boat's 14 days, and when each last was, by tag.
    keep: Mutex<bool>,
    kept: Mutex<HashMap<String, i64>>,
    history: Mutex<History>,
    /// This server's tag on its computers.
    server: String,
    data: PathBuf,
    pub caps: Caps,
    /// The Podman socket, which no provider may reach.
    hidden: Option<PathBuf>,
    /// What the check of this server's computers' network found; None where there's no check.
    network: Mutex<Option<Reach>>,
    /// Whether the owner lets computers here reach the private network ([OPEN_NETWORK_ENV]).
    open_network: bool,
    inner: Mutex<Inner>,
    freed: Condvar,
    hours: OnceLock<Hours>,
    sends: OnceLock<Sends>,
    now: fn() -> i64,
    /// The screens being watched, by the computer's tag ([crate::screen]).
    pub(crate) screens: Mutex<HashMap<String, Arc<crate::screen::Hub>>>,
    /// The terminals open, by the computer's tag and the device ([crate::terminal]).
    pub(crate) terminals: Mutex<HashMap<(String, String), Arc<crate::terminal::Terminal>>>,
}

/// What a computer on this server reached of the private network, from a throwaway one.
#[derive(Clone, Debug, PartialEq)]
enum Reach {
    Checking,
    /// Nothing it tried.
    Closed,
    /// These addresses, as `address:port`.
    Open(Vec<String>),
    /// The check didn't run or didn't finish, and why.
    Unknown(String),
}

/// How long the network check may take, besides starting its container.
const CHECK_LIMIT: Duration = Duration::from_secs(20);

/// The check run in a throwaway computer: it tries to connect to each `address:port` it's given,
/// to a cloud's metadata address and to its own gateway's web ports (not DNS, which the README's
/// rule lets through), two seconds each, all at once, prints `reached ADDRESS:PORT` for each that
/// answers, and `checked` when it's done. The check is a sample, not a proof: a network can hold
/// private addresses it doesn't try.
const NETWORK_CHECK: &str = r#"try_one() { timeout 2 bash -c "exec 3<>/dev/tcp/${1%:*}/${1##*:}" 2>/dev/null && echo "reached $1"; }
gw=$(awk '$2 == "00000000" && $3 != "00000000" { print $3; exit }' /proc/net/route 2>/dev/null)
set -- "$@" 169.254.169.254:80
if [ ${#gw} = 8 ]; then g=$(printf '%d.%d.%d.%d' 0x${gw:6:2} 0x${gw:4:2} 0x${gw:2:2} 0x${gw:0:2}); set -- "$@" "$g:80" "$g:443"; fi
for t in "$@"; do try_one "$t" & done
wait
echo checked"#;

/// What the check found, from what it printed.
fn reach_of(ran: Result<rivet_computer::Ran, String>) -> Reach {
    let ran = match ran {
        Ok(ran) => ran,
        Err(e) => return Reach::Unknown(e),
    };
    let mut reached: Vec<String> = ran.output.lines().filter_map(|l| l.trim().strip_prefix("reached ")).map(str::to_string).collect();
    reached.sort();
    reached.dedup();
    if !reached.is_empty() {
        Reach::Open(reached)
    } else if ran.code == Some(0) && ran.output.lines().any(|l| l.trim() == "checked") {
        Reach::Closed
    } else {
        Reach::Unknown(ran.output.lines().map(str::trim).rfind(|l| !l.is_empty()).unwrap_or("The check didn't finish.").to_string())
    }
}

/// Whether computers on this server are given out after the check found `reach`.
fn allows(reach: &Reach, open_network: bool) -> bool {
    *reach == Reach::Closed || open_network
}

/// What the check tries besides its own: this server's own address on the port it listens on,
/// and its gateway's web ports, which in a container is the host.
fn own_targets(listen: &str) -> Vec<String> {
    let mut out = Vec::new();
    let port = listen.rsplit(':').next().and_then(|p| p.parse::<u16>().ok());
    let own = std::net::UdpSocket::bind("0.0.0.0:0").and_then(|s| s.connect("192.0.2.1:9").and_then(|_| s.local_addr())).ok().map(|a| a.ip());
    if let (Some(std::net::IpAddr::V4(ip)), Some(port)) = (own, port)
        && !ip.is_loopback()
        && !ip.is_unspecified()
    {
        out.push(format!("{ip}:{port}"));
    }
    if let Some(gw) = gateway(&std::fs::read_to_string("/proc/net/route").unwrap_or_default()) {
        out.extend([format!("{gw}:80"), format!("{gw}:443")]);
    }
    out
}

/// The default gateway in `/proc/net/route`'s text.
fn gateway(route: &str) -> Option<std::net::Ipv4Addr> {
    route
        .lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.get(1) == Some(&"00000000")).then(|| f.get(2).and_then(|g| u32::from_str_radix(g, 16).ok())).flatten()
        })
        .find(|g| *g != 0)
        .map(|g| std::net::Ipv4Addr::from(g.to_le_bytes()))
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn month_of(now: i64) -> String {
    chrono::DateTime::from_timestamp(now, 0).map(|t| t.format("%Y-%m").to_string()).unwrap_or_default()
}

fn safe(id: &str) -> bool {
    !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

impl Computers {
    /// The computers the owner set up, or None when they set none up, which is how a server starts.
    /// A socket that's named but doesn't work is said in the log, and leaves computers off.
    /// With no Podman socket, the computers are there only to take a Boat key, and only on a
    /// server that has a secret to seal it with; a server with neither has none, as before.
    pub fn from_env(data: &Path, listen: &str) -> Option<Arc<Computers>> {
        let mut caps = Caps::from_env();
        let sealer = Sealer::from_env();
        let socket = std::env::var(SOCKET_ENV).ok().filter(|s| !s.trim().is_empty()).map(|s| PathBuf::from(s.trim()));
        let local = socket.as_ref().and_then(|socket| match Runtime::at_socket(socket) {
            Err(why) => {
                eprintln!("Burrow Bubble: {SOCKET_ENV} is set, but Rivets get no computers on this server: {why}");
                None
            }
            Ok(runtime) if runtime.rootless() != Some(true) => {
                eprintln!("Burrow Bubble: the Podman on {} runs as root, so Rivets get no computers on this server: a computer there could take over the machine. Give the server a rootless Podman socket instead.", socket.display());
                None
            }
            Ok(runtime) => match sized(num(RUNNING_ENV).map(|n| n as usize), num(MEMORY_ENV), available_mb()) {
                Ok((running, memory_mb, note)) => {
                    (caps.running, caps.memory_mb) = (running, memory_mb);
                    if let Some(note) = note {
                        eprintln!("Burrow Bubble: {note}");
                    }
                    Some(Local::new(runtime))
                }
                Err(why) => {
                    eprintln!("Burrow Bubble: Rivets get no computers on this server: {why}");
                    None
                }
            },
        });
        let incus = Computers::incus_from_env(data);
        if local.is_none() && incus.is_none() && sealer.is_none() {
            return None;
        }
        let vm = incus.as_ref().is_some_and(|i| i.is_vm());
        let incus = incus.map(|i| (i as Arc<dyn Provider>, vm));
        let hidden = local.as_ref().and(socket.clone());
        let mut all = Computers::assemble(local.clone().map(|l| Arc::new(l) as Arc<dyn Provider>), data, caps.clone(), hidden, sealer, incus);
        if let Some(only) = Arc::get_mut(&mut all) {
            only.open_network = std::env::var(OPEN_NETWORK_ENV).is_ok_and(|v| v.trim() == "1");
            if local.is_some() {
                *lock(&only.network) = Some(Reach::Checking);
            }
        }
        if let (Some(local), Some(socket)) = (local, socket) {
            eprintln!("Burrow Bubble: Rivets can have computers on this server, through the Podman on {}: {} at once, each with up to {} MB and {} processors, once their network is checked.", socket.display(), caps.running, caps.memory_mb, caps.cpus);
            // Fetched now rather than on a Rivet's first tool call. A pull that fails is said in the
            // log, and computers are made from the plain image until one works. Then a throwaway
            // computer checks what the network reaches.
            let image = caps.image.clone();
            let targets = own_targets(listen);
            let checked = all.clone();
            std::thread::spawn(move || {
                let reach = match local.image(&image) {
                    Err(e) => {
                        eprintln!("Burrow Bubble: no image for Rivets' computers yet: {e}");
                        Reach::Unknown("There's no image for computers yet.".into())
                    }
                    Ok(tag) => reach_of(local.try_network(&tag, NETWORK_CHECK, &targets, CHECK_LIMIT)),
                };
                checked.network_checked(reach);
            });
            if !rivet_engine::hides_sockets() {
                eprintln!(
                    "Burrow Bubble: WARNING: this kernel can't keep a provider from connecting to a socket, so a provider that got around its own limits could reach the Podman socket and through it every Rivet's computer. Rivets' providers run with their own tools off. Linux 7.1 or later closes this; until then, give the socket's user nothing else on the machine."
                );
            }
        }
        if all.incus.is_some() {
            eprintln!("Burrow Bubble: Rivets can have computers in Incus: {} at once, each with up to {} MB and {} processors.", caps.incus_running, caps.memory_mb, caps.cpus);
        }
        if all.local.is_none() && all.boat_here().is_some() {
            eprintln!("Burrow Bubble: Rivets can have computers at Boat, with the owner's key: {} at once, each of size {}.", all.caps.boat_running, all.caps.boat_size);
        }
        Some(all)
    }

    /// The owner's Incus, when `BURROW_BUBBLE_INCUS_TOKEN` is set: joined with the token the first
    /// time, and checked each start to reach one restricted, closed project and nothing more.
    /// What's wrong is said in the log, and leaves Incus out.
    fn incus_from_env(data: &Path) -> Option<Arc<Incus>> {
        let token = crate::secrets::incus_token().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())?;
        let conf = data.join(INCUS_DIR);
        if let Err(e) = crate::store::make_private_dir(&conf) {
            eprintln!("Burrow Bubble: {INCUS_TOKEN_ENV} is set, but Rivets get no computers in Incus: its folder couldn't be made: {e}");
            return None;
        }
        let program = "incus";
        if !Incus::joined(program, &conf, INCUS_REMOTE)
            && let Err(e) = Incus::join(program, &conf, INCUS_REMOTE, &token)
        {
            eprintln!("Burrow Bubble: {INCUS_TOKEN_ENV} is set, but this server couldn't join Incus with it: {e}. A token works once; make a new one with incus config trust add, as the README says.");
            return None;
        }
        let project = std::env::var(INCUS_PROJECT_ENV).ok().map(|p| p.trim().to_string()).filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')).unwrap_or_else(|| incus::PROJECT.into());
        let image = std::env::var(INCUS_IMAGE_ENV).ok().map(|i| i.trim().to_string()).filter(|i| !i.is_empty()).unwrap_or_else(|| incus::IMAGE.into());
        let vm = std::env::var(INCUS_VM_ENV).is_ok_and(|v| v.trim() == "1");
        let incus = Incus::new(program).at(&conf, INCUS_REMOTE).project(&project).image(&image).vm(vm);
        match incus.check() {
            Ok(_) => Some(Arc::new(incus)),
            Err(why) => {
                eprintln!("Burrow Bubble: {INCUS_TOKEN_ENV} is set, but Rivets get no computers in Incus: {why}");
                None
            }
        }
    }

    /// Computers on this server, through `provider`.
    pub fn new(provider: Arc<dyn Provider>, data: &Path, caps: Caps, hidden: Option<PathBuf>) -> Arc<Computers> {
        Computers::assemble(Some(provider), data, caps, hidden, None, None)
    }

    /// Computers on this server through `local`, when there is one, in Incus through `incus` (and
    /// whether it makes virtual machines), or at Boat with the key `sealer` opens, when one is saved.
    pub fn assemble(local: Option<Arc<dyn Provider>>, data: &Path, caps: Caps, hidden: Option<PathBuf>, sealer: Option<Sealer>, incus: Option<(Arc<dyn Provider>, bool)>) -> Arc<Computers> {
        let id_file = data.join(ID_FILE);
        let server = std::fs::read_to_string(&id_file).ok().map(|s| s.trim().to_string()).filter(|s| safe(s)).unwrap_or_else(|| {
            let id = format!("s{}", random_hex(5));
            let _ = std::fs::write(&id_file, &id);
            id
        });
        let (month, seconds) = read_usage(&data.join(USAGE_FILE));
        let chosen = std::fs::read_to_string(data.join(PLACE_FILE)).ok().and_then(|s| Place::parse(&s));
        let keep = std::fs::read_to_string(data.join(KEEP_FILE)).map_or(true, |s| s.trim() != "off");
        let kept = std::fs::read_to_string(data.join(KEPT_FILE)).unwrap_or_default().lines().filter_map(|l| l.split_once('\t')).filter_map(|(t, at)| Some((t.to_string(), at.trim().parse().ok()?))).collect();
        let boat_url = std::env::var(BOAT_URL_ENV).ok().map(|u| u.trim().to_string()).filter(|u| !u.is_empty()).unwrap_or_else(|| boat::API.to_string());
        let incus_vm = incus.as_ref().is_some_and(|(_, vm)| *vm);
        let all = Computers {
            local,
            incus: incus.map(|(p, _)| p),
            incus_vm,
            boat: Mutex::new(None),
            boat_url,
            sealer,
            chosen: Mutex::new(chosen),
            keep: Mutex::new(keep),
            kept: Mutex::new(kept),
            history: Mutex::new(History { wanted: data.join(REMAKE_FILE).is_file(), ..History::default() }),
            server,
            data: data.to_path_buf(),
            caps,
            hidden,
            network: Mutex::new(None),
            open_network: false,
            inner: Mutex::new(Inner { month, seconds, ..Inner::default() }),
            freed: Condvar::new(),
            hours: OnceLock::new(),
            sends: OnceLock::new(),
            now: crate::http::now,
            screens: Mutex::default(),
            terminals: Mutex::default(),
        };
        // The key saved before, opened with the server's secret. One that no longer opens is
        // left as it is, and the owner's Computers page says why.
        if let (Some(sealer), Ok(sealed)) = (&all.sealer, std::fs::read_to_string(data.join(BOAT_KEY_FILE)))
            && let Some(key) = sealer.open(BOAT_SEAL, sealed.trim())
        {
            *lock(&all.boat) = Some(Arc::new(all.boat_with(&key)));
        }
        Arc::new(all)
    }

    fn boat_with(&self, key: &str) -> Boat {
        Boat::new(key).at(&self.boat_url).size(&self.caps.boat_size)
    }

    fn boat_here(&self) -> Option<Arc<Boat>> {
        lock(&self.boat).clone()
    }

    /// Where computers run now, and the provider there; None when nowhere is set up.
    fn place(&self) -> Option<(Place, Arc<dyn Provider>)> {
        let local = || self.local.clone().filter(|_| self.network_allows()).map(|p| (Place::Server, p));
        let boat = || self.boat_here().map(|b| (Place::Boat, b as Arc<dyn Provider>));
        let incus = || self.incus.clone().map(|p| (Place::Incus, p));
        match *lock(&self.chosen) {
            Some(Place::Server) => local(),
            Some(Place::Boat) => boat(),
            Some(Place::Incus) => incus(),
            None => local().or_else(incus).or_else(boat),
        }
    }

    /// Whether computers on this server may be given out, as far as their network goes.
    fn network_allows(&self) -> bool {
        lock(&self.network).as_ref().is_none_or(|r| allows(r, self.open_network))
    }

    /// Keeps what the network check found, and says it in the log.
    fn network_checked(&self, reach: Reach) {
        match (&reach, self.open_network) {
            (Reach::Closed, _) => eprintln!("Burrow Bubble: computers on this server can't reach its private network. They're on."),
            (Reach::Open(reached), false) => eprintln!(
                "Burrow Bubble: WARNING: computers on this server reach its private network ({}), so Rivets get none here. Add the firewall rule in the README under \"Close the private network\" and start the server again, or set {OPEN_NETWORK_ENV}=1 to give them out anyway.",
                reached.join(", ")
            ),
            (Reach::Open(reached), true) => eprintln!("Burrow Bubble: WARNING: computers on this server reach its private network ({}), and {OPEN_NETWORK_ENV}=1 gives them out anyway.", reached.join(", ")),
            (Reach::Unknown(why), false) => eprintln!("Burrow Bubble: WARNING: couldn't check what computers on this server reach ({why}), so Rivets get none here. Set {OPEN_NETWORK_ENV}=1 to give them out anyway."),
            (Reach::Unknown(why), true) => eprintln!("Burrow Bubble: WARNING: couldn't check what computers on this server reach ({why}), and {OPEN_NETWORK_ENV}=1 gives them out anyway."),
            (Reach::Checking, _) => {}
        }
        *lock(&self.network) = Some(reach);
    }

    /// The network check for the owner's Computers page: null where there's none.
    fn network_json(&self) -> Value {
        let Some(reach) = lock(&self.network).clone() else { return Value::Null };
        let (state, reached) = match reach {
            Reach::Checking => ("checking", Vec::new()),
            Reach::Closed => ("closed", Vec::new()),
            Reach::Open(r) => ("open", r),
            Reach::Unknown(_) => ("unknown", Vec::new()),
        };
        json!({ "state": state, "reached": reached, "allowed": self.network_allows(), "override": self.open_network })
    }

    /// Whether Rivets can have computers now.
    pub fn active(&self) -> bool {
        self.place().is_some()
    }

    /// Every provider set up, for passes that look at all of this server's computers.
    fn providers(&self) -> Vec<Arc<dyn Provider>> {
        self.local.iter().cloned().chain(self.incus.iter().cloned()).chain(self.boat_here().map(|b| b as Arc<dyn Provider>)).collect()
    }

    fn running_cap(&self, place: Place) -> usize {
        match place {
            Place::Server => self.caps.running,
            Place::Boat => self.caps.boat_running,
            Place::Incus => self.caps.incus_running,
        }
    }

    fn idle_for(&self, place: Place) -> Duration {
        if place == Place::Boat { self.caps.boat_idle } else { self.caps.idle }
    }

    /// Where a person's hours for the month come from: their limits.
    pub fn hours_from(&self, hours: impl Fn(&str) -> Option<u64> + Send + Sync + 'static) {
        let _ = self.hours.set(Box::new(hours));
    }

    /// What a file a Rivet sends into its conversation is held to, as a person's attachment is:
    /// `max` bytes, and `room`, which refuses for an instance whose space is used up.
    pub fn sends_from(&self, max: u64, room: impl Fn(&str) -> Result<(), String> + Send + Sync + 'static) {
        let _ = self.sends.set((max, Box::new(room)));
    }

    /// The socket the tool servers talk to, which every provider may reach.
    pub fn socket(&self) -> PathBuf {
        self.data.join(SOCKET_FILE)
    }

    /// What no provider may reach: the Podman socket.
    pub fn hidden(&self) -> Option<&Path> {
        self.hidden.as_deref()
    }

    /// Starts listening for tool servers, stopping idle computers, and clearing out computers
    /// whose Rivets are gone: now, and each hour.
    pub fn start(self: &Arc<Computers>) {
        let path = self.socket();
        let _ = std::fs::remove_file(&path);
        match UnixListener::bind(&path) {
            Ok(listener) => {
                let all = self.clone();
                std::thread::spawn(move || {
                    for stream in listener.incoming().flatten() {
                        let all = all.clone();
                        std::thread::spawn(move || all.serve(stream));
                    }
                });
            }
            Err(e) => eprintln!("Burrow Bubble: Rivets' computers can't be reached: {e}"),
        }
        let all = self.clone();
        std::thread::spawn(move || {
            let mut tidied: Option<Instant> = None;
            let mut fetched: Option<Instant> = None;
            let mut measured = Instant::now();
            loop {
                if fetched.is_none_or(|t| t.elapsed() > Duration::from_secs(24 * 60 * 60)) {
                    if all.local.as_ref().is_some_and(|local| local.refresh(&all.caps.image)) {
                        eprintln!("Burrow Bubble: fetched a newer build of the image Rivets' computers are made from. Each computer is made again from it the next time it wakes, keeping its home folder.");
                    }
                    fetched = Some(Instant::now());
                }
                if tidied.is_none_or(|t| t.elapsed() > Duration::from_secs(60 * 60)) {
                    match all.tidy() {
                        Ok(gone) if !gone.is_empty() => eprintln!("Burrow Bubble: removed {} computers whose Rivets are gone.", gone.len()),
                        Ok(_) => {}
                        Err(e) => eprintln!("Burrow Bubble: couldn't look for computers to remove: {e}"),
                    }
                    let kept = all.keep_alive();
                    if !kept.is_empty() {
                        eprintln!("Burrow Bubble: woke {} computers at Boat for a minute, so Boat keeps their files.", kept.len());
                    }
                    all.look_history();
                    tidied = Some(Instant::now());
                }
                std::thread::sleep(SWEEP);
                all.sweep();
                if measured.elapsed() > DISK_EVERY {
                    all.stop_over_disk();
                    measured = Instant::now();
                }
                // One at a time, between sweeps, so a copy that takes minutes holds up nothing more.
                all.remake_next();
            }
        });
    }

    /// The settings a computer on this server is made from: the Rivet's, within the server's
    /// sizes, its disk included, with no folder shared and nothing of the server's own address.
    fn within(&self, s: &Settings) -> Settings {
        Settings { on: true, cpus: s.cpus.min(self.caps.cpus), memory_mb: s.memory_mb.min(self.caps.memory_mb), disk_gb: s.disk_gb.min(self.caps.disk_gb), network: s.network, host: false, shared: None, blocked: s.blocked.clone() }
    }

    /// The tool server for a Rivet whose computer is on, with its token written in the Rivet's
    /// own folder `home`, which only that Rivet's provider can read.
    pub fn tools_for(&self, instance: &str, person: &str, rivet: &str, settings: &Settings, home: &Path) -> Option<rivet_engine::Tools> {
        if !settings.on || !safe(instance) || !safe(rivet) || !self.active() {
            return None;
        }
        let seat = Seat { instance: instance.to_string(), person: person.to_string(), rivet: rivet.to_string(), settings: self.within(settings) };
        let token = {
            let mut inner = lock(&self.inner);
            let token = inner.tokens.entry(seat.tag()).or_insert_with(|| random_hex(32)).clone();
            inner.seats.insert(token.clone(), seat.clone());
            token
        };
        crate::store::make_private_dir(home).ok()?;
        let file = home.join(TOKEN_FILE);
        write_private(&file, token.as_bytes()).ok()?;
        let program = std::env::current_exe().ok()?;
        Some(rivet_engine::Tools { name: mcp::NAME.into(), program, args: vec!["computer-mcp".into(), self.socket().display().to_string(), file.display().to_string(), seat.settings.record()] })
    }

    /// A seat's computer, saving the tools it lists in its instance's Riveting folder, where only
    /// this server reads them.
    fn computer(&self, provider: Arc<dyn Provider>, seat: &Seat) -> Computer {
        let riveting = crate::store::instance_dir(&self.data, &seat.instance).join("riveting");
        let listed = rivet_team::store::computer_tools(&riveting, &seat.rivet);
        // What the Rivet sends with send_file is left in its outbox in its instance's Riveting
        // folder, where the instance takes it when the Rivet's turn ends.
        let outbox = (rivet_team::files::outbox(&riveting, &seat.rivet), self.sends.get().map_or(mcp::SEND_MAX, |s| s.0));
        Computer::at(provider, &self.server, &seat.tag(), seat.settings.clone(), None).with_image(self.caps.image.clone()).listing_to(Some(listed)).sending_to(Some(outbox))
    }

    /// One tool server's connection: its token, then its messages, each answered on a line.
    fn serve(&self, stream: UnixStream) {
        let Ok(mut out) = stream.try_clone() else { return };
        let mut lines = BufReader::new(stream).lines();
        let Some(Ok(token)) = lines.next() else { return };
        let used = Mutex::new(Instant::now());
        let mut tag = None;
        for line in lines {
            let Ok(line) = line else { break };
            let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
            // Looked up for each message, so a Rivet whose computer was turned off loses it at once.
            let Some(seat) = lock(&self.inner).seats.get(token.trim()).cloned() else { break };
            tag = Some(seat.tag());
            let method = message.get("method").and_then(Value::as_str);
            // With nowhere set up any more, the tool server is answered no more.
            let Some((_, provider)) = self.place() else { break };
            let computer = self.computer(provider, &seat);
            // The first listing of the Rivet apps' tools on an image wakes the computer to ask
            // them, so it waits its turn as a call does; when it can't have one, the Rivet gets
            // the tools that need no apps. Every listing after is answered from what was kept.
            // A call to a tool the person blocked is refused without waking anything.
            let blocked = message.pointer("/params/name").and_then(Value::as_str).is_some_and(|n| seat.settings.blocks(n));
            let wakes = (method == Some("tools/call") && !blocked) || (method == Some("tools/list") && mcp::listing_wakes(&computer));
            // A file sent into a conversation is kept in the person's space, so a full one takes
            // no more, as it takes no attachment from the person.
            let full = (method == Some("tools/call") && !blocked && message.pointer("/params/name").and_then(Value::as_str) == Some(mcp::SEND)).then(|| self.sends.get().and_then(|s| s.1(&seat.instance).err())).flatten();
            let said = |why: String| Some(json!({"jsonrpc": "2.0", "id": message.get("id").cloned().unwrap_or(Value::Null), "result": {"content": [{"type": "text", "text": why}], "isError": true}}));
            let reply = match (wakes && full.is_none()).then(|| self.enter(&seat)) {
                _ if full.is_some() => said(full.unwrap_or_default()),
                None => mcp::handle(&computer, &message, &used),
                Some(Ok(computer)) => {
                    let reply = mcp::handle(&computer, &message, &used);
                    self.leave(&seat.tag());
                    self.started(&seat.tag(), &computer);
                    reply
                }
                Some(Err(_)) if method == Some("tools/list") => mcp::handle(&computer.with_image(Image::Plain).listing_to(None), &message, &used),
                Some(Err(why)) => said(why),
            };
            if let Some(reply) = reply
                && writeln!(out, "{reply}").and_then(|_| out.flush()).is_err()
            {
                break;
            }
        }
        // The provider closed its tool server: the computer sleeps, as it does on a desktop.
        if let Some(tag) = tag {
            self.rest(&tag);
        }
    }

    /// Counts what awake computers ran since the last count, into this month's seconds.
    fn count(&self, inner: &mut Inner) {
        let month = month_of((self.now)());
        if inner.month != month {
            inner.month = month;
            inner.seconds.clear();
        }
        let mut changed = false;
        let Inner { awake, seconds, .. } = inner;
        for a in awake.values_mut() {
            let ran = a.counted.elapsed().as_secs();
            if ran > 0 {
                *seconds.entry(a.person.clone()).or_default() += ran;
                a.counted += Duration::from_secs(ran);
                changed = true;
            }
        }
        if changed {
            write_usage(&self.data.join(USAGE_FILE), &inner.month, &inner.seconds);
        }
    }

    /// The person's hours used this month, and their limit when they have one.
    pub fn hours(&self, person: &str) -> (f64, Option<u64>) {
        let mut inner = lock(&self.inner);
        self.count(&mut inner);
        (inner.seconds.get(person).copied().unwrap_or(0) as f64 / 3600.0, self.hours.get().and_then(|h| h(person)))
    }

    /// Takes a place among the running computers for a tool call, stopping the one unused the
    /// longest when all places are taken, or waiting for one. Err is a sentence for the Rivet.
    fn enter(&self, seat: &Seat) -> Result<Computer, String> {
        let Some((place, provider)) = self.place() else {
            return Err("This server has no computers for Rivets right now. Tell the person: the owner can set them up in Preferences, under Computers.".into());
        };
        let tag = seat.tag();
        let deadline = Instant::now() + self.caps.wait;
        let mut inner = lock(&self.inner);
        loop {
            self.count(&mut inner);
            if let Some(limit) = self.hours.get().and_then(|h| h(&seat.person))
                && inner.seconds.get(&seat.person).copied().unwrap_or(0) >= limit * 3600
            {
                return Err(match place {
                    Place::Server => "This month's computer time on this server is used up, so your computer stays off until next month. Tell the person.",
                    Place::Boat | Place::Incus => "This month's computer time is used up, so your computer stays off until next month. Tell the person.",
                }
                .into());
            }
            // A computer being made again is back in a few minutes, as another computer.
            if inner.remaking.contains(&tag) {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    return Err(REMAKING.into());
                }
                inner = self.freed.wait_timeout(inner, left).unwrap_or_else(|e| e.into_inner()).0;
                continue;
            }
            if let Some(a) = inner.awake.get_mut(&tag) {
                a.calls += 1;
                a.used = Instant::now();
                // New settings make the computer again on its next wake.
                a.computer = a.computer.with_settings(seat.settings.clone());
                return Ok(a.computer.clone());
            }
            if inner.awake.len() < self.running_cap(place) {
                let computer = self.computer(provider.clone(), seat);
                inner.awake.insert(tag, Awake { computer: computer.clone(), place, person: seat.person.clone(), calls: 1, used: Instant::now(), counted: Instant::now() });
                return Ok(computer);
            }
            let idle = inner.awake.iter().filter(|(_, a)| a.calls == 0).min_by_key(|(_, a)| a.used).map(|(t, _)| t.clone());
            if let Some(idle) = idle {
                let stopped = inner.awake.remove(&idle).expect("just found");
                drop(inner);
                let _ = stopped.computer.sleep();
                inner = lock(&self.inner);
                continue;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(match place {
                    Place::Server if self.sealer.is_some() => format!("This server runs {} computers at a time, and all of them are in use. Try again in a few minutes. The owner can run computers at Boat instead, in Preferences under Computers.", self.caps.running),
                    Place::Server => format!("This server runs {} computers at a time, and all of them are in use. Try again in a few minutes.", self.caps.running),
                    Place::Boat => format!("Burrow Bubble runs {} computers at a time at Boat, and all of them are in use. Try again in a few minutes.", self.caps.boat_running),
                    Place::Incus => format!("Burrow Bubble runs {} computers at a time in Incus, and all of them are in use. Try again in a few minutes.", self.caps.incus_running),
                });
            }
            inner = self.freed.wait_timeout(inner, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// A Rivet's computer for the live view, holding a place among the running computers for as
    /// long as the view is open, as a tool call does while it runs: so it isn't stopped for being
    /// idle, and its time counts toward the person's hours as any use does. An asleep computer is
    /// woken only when `wake` says the person asked; otherwise Err(None). Err(Some) is a sentence.
    pub(crate) fn watch(&self, instance: &str, person: &str, rivet: &str, settings: &Settings, wake: bool) -> Result<Computer, Option<String>> {
        let seat = Seat { instance: instance.to_string(), person: person.to_string(), rivet: rivet.to_string(), settings: self.within(settings) };
        if !wake && !lock(&self.inner).awake.contains_key(&seat.tag()) {
            return Err(None);
        }
        self.enter(&seat).map_err(Some)
    }

    /// The live view closed: its computer goes back to stopping when it's idle.
    pub(crate) fn unwatch(&self, instance: &str, rivet: &str) {
        self.leave(&tag(instance, rivet));
    }

    /// Whether the person's computer hours for the month are used up.
    pub(crate) fn over_hours(&self, person: &str) -> bool {
        let (used, limit) = self.hours(person);
        limit.is_some_and(|l| used >= l as f64)
    }

    fn leave(&self, tag: &str) {
        let mut inner = lock(&self.inner);
        if let Some(a) = inner.awake.get_mut(tag) {
            a.calls = a.calls.saturating_sub(1);
            a.used = Instant::now();
        }
        self.freed.notify_all();
    }

    /// After a computer was used: one that couldn't start is remembered with what the runtime
    /// said, said once in the log, and gives its place back; one that started is forgotten.
    pub(crate) fn started(&self, tag: &str, computer: &Computer) {
        let mut inner = lock(&self.inner);
        match computer.last_start() {
            Some(Err(said)) => {
                if inner.failed.insert(tag.to_string(), said.clone()).as_ref() != Some(&said) {
                    eprintln!("Burrow Bubble: a Rivet's computer couldn't start. {said}");
                }
                if inner.awake.get(tag).is_some_and(|a| a.calls == 0) {
                    self.count(&mut inner);
                    inner.awake.remove(tag);
                    self.freed.notify_all();
                }
            }
            Some(Ok(())) => {
                inner.failed.remove(tag);
            }
            None => {}
        }
    }

    /// Puts a computer to sleep when no call runs in it. One at Boat is left to the idle sweep,
    /// since waking it again is a start Boat limits. One in Incus sleeps as one here does.
    fn rest(&self, tag: &str) {
        let stopped = {
            let mut inner = lock(&self.inner);
            self.count(&mut inner);
            if inner.awake.get(tag).is_some_and(|a| a.calls == 0 && a.place != Place::Boat) { inner.awake.remove(tag) } else { None }
        };
        if let Some(a) = stopped {
            let _ = a.computer.sleep();
            self.freed.notify_all();
        }
    }

    /// Stops each awake computer with no call running whose home folder is over its size, and
    /// with it whatever was left writing there after the last call. A call that is running
    /// measures its own computer as it goes.
    pub fn stop_over_disk(&self) {
        let idle: Vec<(String, Computer)> = lock(&self.inner).awake.iter().filter(|(_, a)| a.calls == 0).map(|(t, a)| (t.clone(), a.computer.clone())).collect();
        let mut freed = false;
        for (tag, computer) in idle {
            if !computer.stop_if_over() {
                continue;
            }
            eprintln!("Burrow Bubble: stopped the computer {tag}: its home folder is over its {} GB.", computer.settings.disk_gb);
            let mut inner = lock(&self.inner);
            self.count(&mut inner);
            if inner.awake.get(&tag).is_some_and(|a| a.calls == 0) {
                inner.awake.remove(&tag);
                freed = true;
            }
        }
        if freed {
            self.freed.notify_all();
        }
    }

    /// Stops the computers nobody used for a while, and those of a person whose month is used up.
    pub fn sweep(&self) {
        let stopped: Vec<Awake> = {
            let mut inner = lock(&self.inner);
            self.count(&mut inner);
            let over = |inner: &Inner, person: &str| self.hours.get().and_then(|h| h(person)).is_some_and(|limit| inner.seconds.get(person).copied().unwrap_or(0) >= limit * 3600);
            let tags: Vec<String> = inner.awake.iter().filter(|(_, a)| a.calls == 0 && (a.used.elapsed() > self.idle_for(a.place) || over(&inner, &a.person))).map(|(t, _)| t.clone()).collect();
            tags.iter().filter_map(|t| inner.awake.remove(t)).collect()
        };
        for a in &stopped {
            let _ = a.computer.sleep();
        }
        if !stopped.is_empty() {
            self.freed.notify_all();
        }
    }

    /// A Rivet's computer is turned off or the Rivet is deleted: its provider's tool server stops
    /// being answered. `remove` also deletes the computer and its home folder.
    pub fn end(&self, instance: &str, rivet: &str, remove: bool) {
        let tag = tag(instance, rivet);
        let watched = lock(&self.screens).remove(&tag);
        if let Some(hub) = watched {
            hub.end(if remove { "This Rivet's computer was removed, so its screen closed." } else { "This Rivet's computer was turned off, so its screen closed." });
        }
        let open: Vec<_> = lock(&self.terminals).iter().filter(|((of, _), _)| *of == tag).map(|(_, t)| t.clone()).collect();
        for terminal in open {
            terminal.end(if remove { "This Rivet's computer was removed, so the terminal closed." } else { "This Rivet's computer was turned off, so the terminal closed." });
        }
        let awake = {
            let mut inner = lock(&self.inner);
            self.count(&mut inner);
            if let Some(token) = inner.tokens.remove(&tag) {
                inner.seats.remove(&token);
            }
            inner.failed.remove(&tag);
            inner.awake.remove(&tag)
        };
        if let Some(a) = awake {
            let _ = if remove { a.computer.remove() } else { a.computer.sleep() };
            self.freed.notify_all();
            return;
        }
        // Found by its tag, since only a provider that names its computers knows the id unasked,
        // wherever it was made.
        for provider in self.providers() {
            let Ok(tagged) = provider.list_tagged(&self.server) else { continue };
            for c in tagged.iter().filter(|c| c.rivet == tag) {
                let _ = if remove {
                    provider.delete(&c.id)
                } else if c.state == State::Awake {
                    provider.stop(&c.id)
                } else {
                    Ok(())
                };
            }
        }
    }

    /// Whether a Rivet's computer is running, by this server's own count.
    pub fn running(&self, instance: &str, rivet: &str) -> bool {
        lock(&self.inner).awake.contains_key(&tag(instance, rivet))
    }

    /// The Rivets an instance has, archived ones too. An instance whose folder is gone has none;
    /// None when its Rivets can't be read, and then none of its computers is touched.
    fn rivets_of(&self, instance: &str) -> Option<BTreeSet<String>> {
        let dir = crate::store::instance_dir(&self.data, instance);
        if !self.data.join("instances").is_dir() {
            return None;
        }
        if !dir.exists() {
            return Some(BTreeSet::new());
        }
        let riveting = dir.join("riveting");
        if !riveting.join("rivets.conf").is_file() {
            // No Rivets file: a person with no Rivets, whose folder still exists.
            return riveting.is_dir().then(BTreeSet::new);
        }
        let mut desk = rivet_team::desk::Desk::empty();
        rivet_team::store::read_data(&mut desk, rivet_team::store::Old::default(), &riveting);
        Some(desk.rivets.iter().map(|r| r.id.clone()).collect())
    }

    /// The cleanup pass: of the computers at the provider that carry this server's tag, stops
    /// those left running by a server that stopped, and deletes those whose Rivet is gone.
    /// Returns the ids deleted.
    pub fn tidy(&self) -> Result<Vec<String>, String> {
        let mut gone = Vec::new();
        for provider in self.providers() {
            for c in provider.list_tagged(&self.server)? {
                let Some((instance, rivet)) = c.rivet.split_once('.') else { continue };
                match self.rivets_of(instance) {
                    Some(rivets) if !rivets.contains(rivet) => {
                        lock(&self.inner).awake.remove(&c.rivet);
                        provider.delete(&c.id)?;
                        lock(&self.kept).remove(&c.rivet);
                        gone.push(c.id);
                    }
                    _ if c.state == State::Awake && !lock(&self.inner).awake.contains_key(&c.rivet) => {
                        let _ = provider.stop(&c.id);
                    }
                    _ => {}
                }
            }
        }
        Ok(gone)
    }

    /// The Rivets of an instance whose computers are kept alive: there, not archived, and with
    /// their computer on.
    fn rivets_on(&self, instance: &str) -> Option<BTreeSet<String>> {
        let riveting = crate::store::instance_dir(&self.data, instance).join("riveting");
        if !riveting.join("rivets.conf").is_file() {
            return None;
        }
        let mut desk = rivet_team::desk::Desk::empty();
        rivet_team::store::read_data(&mut desk, rivet_team::store::Old::default(), &riveting);
        Some(desk.rivets.iter().filter(|r| r.computer.on && !r.archived).map(|r| r.id.clone()).collect())
    }

    /// Wakes each Boat computer stopped for 10 days or more for as long as a command takes, so
    /// Boat keeps its disk past its 14 days, unless the owner turned this off. A computer whose
    /// Rivet is gone, archived or has its computer off is left alone. Returns the tags kept.
    pub fn keep_alive(&self) -> Vec<String> {
        let Some(boat) = self.boat_here().filter(|_| *lock(&self.keep)) else { return Vec::new() };
        let now = (self.now)();
        let list = match boat.list_tagged(&self.server) {
            Ok(list) => list,
            Err(e) => {
                eprintln!("Burrow Bubble: couldn't look for Boat computers to keep alive: {e}");
                return Vec::new();
            }
        };
        let mut done = Vec::new();
        for c in list.into_iter().filter(|c| c.state == State::Asleep && c.stopped_at.is_some_and(|t| now - t >= KEEP_EVERY)) {
            let Some((instance, rivet)) = c.rivet.split_once('.') else { continue };
            if !self.rivets_on(instance).is_some_and(|on| on.contains(rivet)) || lock(&self.inner).awake.contains_key(&c.rivet) {
                continue;
            }
            let woke = boat.start(&c.id).and_then(|_| boat.exec(&c.id, &["true"], None, &[], Duration::from_secs(60)).map(|_| ()));
            let _ = boat.stop(&c.id);
            match woke {
                Ok(()) => {
                    lock(&self.kept).insert(c.rivet.clone(), now);
                    done.push(c.rivet);
                }
                Err(e) => eprintln!("Burrow Bubble: couldn't keep a computer alive at Boat: {e}"),
            }
        }
        if !done.is_empty() {
            let mut lines: Vec<String> = lock(&self.kept).iter().map(|(t, at)| format!("{t}\t{at}")).collect();
            lines.sort();
            let _ = write_private(&self.data.join(KEPT_FILE), lines.join("\n").as_bytes());
        }
        done
    }

    /// Asks Boat which of this server's computers it still keeps a command history for, and
    /// remembers them for the Computers page and each Rivet's details. None when Boat has no
    /// key here or can't be asked.
    pub fn look_history(&self) -> Option<usize> {
        let boat = self.boat_here()?;
        match boat.keeping_history(&self.server) {
            Ok(list) => Some(self.note_history(list.into_iter().map(|c| c.rivet).collect(), true)),
            Err(e) => {
                eprintln!("Burrow Bubble: couldn't ask Boat which computers it keeps a history for: {e}");
                None
            }
        }
    }

    /// Remembers the computers Boat keeps a history for. With none left that can be made again,
    /// the owner's asking is over.
    fn note_history(&self, tags: BTreeSet<String>, more: bool) -> usize {
        let n = tags.len();
        let mut h = lock(&self.history);
        h.keeping = Some(tags);
        if h.wanted && (n == 0 || !more) {
            h.wanted = false;
            let _ = std::fs::remove_file(self.data.join(REMAKE_FILE));
        }
        n
    }

    /// The owner asked for the computers Boat keeps a history for to be made again, or for that
    /// to stop. It's kept, so a server that starts again goes on.
    pub fn set_remake(&self, on: bool) -> Result<(), String> {
        let file = self.data.join(REMAKE_FILE);
        if on {
            write_private(&file, b"on").map_err(|e| format!("The choice couldn't be saved: {e}"))?;
        } else {
            let _ = std::fs::remove_file(&file);
        }
        let mut h = lock(&self.history);
        h.wanted = on;
        h.again = None;
        h.problem = None;
        Ok(())
    }

    /// Makes one computer Boat keeps a history for again, as one it keeps none for, when the
    /// owner asked: one that's stopped at Boat and that no call or view has awake here, so never
    /// under a Rivet's tool call. Until it's done, a call for it waits. Its files are kept, since
    /// Boat copies a stopped computer whole. Returns the tag of the one made again; with none to
    /// make, or after one failed, the next try is 5 minutes on.
    pub fn remake_next(&self) -> Option<String> {
        {
            let h = lock(&self.history);
            if !h.wanted || h.again.is_some_and(|t| Instant::now() < t) {
                return None;
            }
        }
        let boat = self.boat_here()?;
        let later = |problem: Option<String>| {
            let mut h = lock(&self.history);
            h.again = Some(Instant::now() + REMAKE_EVERY);
            h.problem = problem;
        };
        let list = match boat.keeping_history(&self.server) {
            Ok(list) => list,
            Err(e) => {
                later(Some(e));
                return None;
            }
        };
        // Those that can still be made again later: awake now, or still stopping.
        let mut waiting = 0;
        for c in &list {
            if c.state != State::Asleep {
                waiting += 1;
                continue;
            }
            {
                let mut inner = lock(&self.inner);
                if inner.awake.contains_key(&c.rivet) {
                    waiting += 1;
                    continue;
                }
                inner.remaking.insert(c.rivet.clone());
            }
            let made = boat.remake_without_history(&c.id);
            lock(&self.inner).remaking.remove(&c.rivet);
            self.freed.notify_all();
            match made {
                Ok(_) => {
                    eprintln!("Burrow Bubble: made a computer at Boat again, so Boat keeps no history for it.");
                    lock(&self.history).problem = None;
                    self.look_history();
                    return Some(c.rivet.clone());
                }
                Err(e) if e == boat::NOT_STOPPED => waiting += 1,
                // Boat removed its files, so there's nothing to copy: its next tool call makes
                // it from scratch, with monitoring off.
                Err(e) if e == boat::EXPIRED => {}
                Err(e) => {
                    eprintln!("Burrow Bubble: couldn't make a computer at Boat again: {e}");
                    later(Some(e));
                    return None;
                }
            }
        }
        self.note_history(list.into_iter().map(|c| c.rivet).collect(), waiting > 0);
        later(None);
        None
    }

    /// What the web app shows about computers, for one person: null when none can run.
    pub fn status(&self, person: &str) -> Value {
        let Some((place, _)) = self.place() else { return Value::Null };
        let (used, limit) = self.hours(person);
        let running = lock(&self.inner).awake.len();
        let (memory_mb, cpus) = self.size(place, None);
        json!({ "where": place.word(), "running": running, "most": self.running_cap(place), "memory_mb": memory_mb, "cpus": cpus, "keep_alive": place == Place::Boat && *lock(&self.keep), "hours_used": (used * 10.0).round() / 10.0, "hours": limit })
    }

    /// A computer's memory and processors: within this server's limits here and in Incus, the
    /// size at Boat.
    fn size(&self, place: Place, settings: Option<&Settings>) -> (u32, u32) {
        match place {
            Place::Server | Place::Incus => settings.map_or((self.caps.memory_mb, self.caps.cpus), |s| (s.memory_mb.min(self.caps.memory_mb), s.cpus.min(self.caps.cpus))),
            Place::Boat => match self.caps.boat_size.as_str() {
                "large" => (16_384, 8),
                "default" => (8192, 4),
                _ => (4096, 2),
            },
        }
    }

    /// A Rivet's computer as the web app shows it: null when none can run. Whether it runs is
    /// this server's own count, never the provider's, so the overview doesn't wait on one.
    pub fn rivet_json(&self, instance: &str, rivet: &str, settings: &Settings) -> Value {
        let Some((place, _)) = self.place() else { return Value::Null };
        let (memory_mb, cpus) = self.size(place, Some(settings));
        let kept = (place == Place::Boat).then(|| lock(&self.kept).get(&tag(instance, rivet)).copied()).flatten();
        // Whether Boat keeps a command history for it: one made before monitoring was turned
        // off. Null when Boat hasn't been asked.
        let history = (place == Place::Boat).then(|| lock(&self.history).keeping.as_ref().map(|k| k.contains(&tag(instance, rivet)))).flatten();
        // What the runtime said when its last start failed, until one works.
        let failed = settings.on.then(|| lock(&self.inner).failed.get(&tag(instance, rivet)).cloned()).flatten();
        json!({ "on": settings.on, "memory_mb": memory_mb, "cpus": cpus, "network": settings.network, "running": settings.on && self.running(instance, rivet), "failed": failed, "where": place.word(), "keep_alive": place == Place::Boat && *lock(&self.keep), "kept": kept, "history": history })
    }

    /// What the owner's Computers page shows: where computers can run, and where they do.
    pub fn owner_json(&self) -> Value {
        let saved = self.data.join(BOAT_KEY_FILE).is_file();
        let opens = self.boat_here().is_some();
        let problem = match (saved, opens, self.sealer.is_some()) {
            (true, false, false) => Some("A Boat key is saved, but this server's BURROW_BUBBLE_SECRET_KEY isn't set, so it can't be opened. Set it to the secret the key was saved with."),
            (true, false, true) => Some("The saved Boat key can't be opened: BURROW_BUBBLE_SECRET_KEY has changed since it was saved. Set it back, or remove the key and add it again."),
            _ => None,
        };
        let (boat_mb, boat_cpus) = self.size(Place::Boat, None);
        let history = {
            let h = lock(&self.history);
            json!({ "keeping": h.keeping.as_ref().map(BTreeSet::len), "remaking": h.wanted, "problem": h.problem })
        };
        json!({
            "set_up": true,
            "where": self.place().map(|(p, _)| p.word()),
            "chosen": lock(&self.chosen).map(Place::word),
            "running": lock(&self.inner).awake.len(),
            "server": { "available": self.local.is_some(), "most": self.caps.running, "memory_mb": self.caps.memory_mb, "cpus": self.caps.cpus, "network": self.network_json() },
            "incus": { "available": self.incus.is_some(), "most": self.caps.incus_running, "memory_mb": self.caps.memory_mb, "cpus": self.caps.cpus, "vm": self.incus_vm },
            "boat": { "sealing": self.sealer.is_some(), "key": saved, "opens": opens, "problem": problem, "size": self.caps.boat_size, "memory_mb": boat_mb, "cpus": boat_cpus, "most": self.caps.boat_running, "keep_alive": *lock(&self.keep), "history": history },
        })
    }

    /// Stops every computer awake, as when where they run changes.
    fn sleep_all(&self) {
        let awake: Vec<Awake> = {
            let mut inner = lock(&self.inner);
            self.count(&mut inner);
            inner.awake.drain().map(|(_, a)| a).collect()
        };
        for a in &awake {
            let _ = a.computer.sleep();
        }
        self.freed.notify_all();
    }

    /// Where computers run from now on. Those awake stop first; each computer stays where it
    /// was made, with its files. Err is a sentence for the owner.
    pub fn choose(&self, place: Place) -> Result<(), String> {
        match place {
            Place::Server if self.local.is_none() => return Err("This server can't run computers itself yet: it needs a rootless Podman socket, as the README says under Computers for Rivets.".into()),
            Place::Boat if self.boat_here().is_none() => return Err("Add a Boat key first.".into()),
            Place::Incus if self.incus.is_none() => return Err("This server isn't joined to an Incus yet: it needs BURROW_BUBBLE_INCUS_TOKEN, as the README says under Computers for Rivets.".into()),
            _ => {}
        }
        if self.place().map(|(p, _)| p) != Some(place) {
            self.sleep_all();
            lock(&self.inner).failed.clear();
        }
        *lock(&self.chosen) = Some(place);
        write_private(&self.data.join(PLACE_FILE), place.word().as_bytes()).map_err(|e| format!("The choice couldn't be saved: {e}"))
    }

    /// Checks the key with Boat, then keeps it sealed. Computers already at Boat carry on with it.
    /// Err is a sentence for the owner.
    pub fn save_boat_key(&self, key: &str) -> Result<(), String> {
        let sealer = self.sealer.as_ref().ok_or(NO_SECRET)?;
        let key = boat::check_key(key)?;
        let fresh = self.boat_with(&key);
        // The owner is reading the form, so the key is the one in front of them.
        fresh.test(&self.server).map_err(|e| match e.as_str() {
            boat::KEY_REFUSED => "Boat didn't accept this key. Check that all of it was copied, or make a new one with the command above.".to_string(),
            boat::KEY_EXPIRED => "This key has expired. Make a new one with the command above.".to_string(),
            _ => e,
        })?;
        let sealed = sealer.seal(BOAT_SEAL, &key)?;
        write_private(&self.data.join(BOAT_KEY_FILE), sealed.as_bytes()).map_err(|e| format!("The key couldn't be saved: {e}"))?;
        if self.place().is_some_and(|(p, _)| p == Place::Boat) {
            // Awake ones were woken with the old key.
            self.sleep_all();
        }
        *lock(&self.boat) = Some(Arc::new(fresh));
        Ok(())
    }

    /// Asks Boat whether the saved key still works. Err is a sentence for the owner.
    pub fn test_boat(&self) -> Result<(), String> {
        self.boat_here().ok_or("No Boat key is saved, or it can't be opened.")?.test(&self.server)
    }

    /// Forgets the key. Computers at Boat stop first, and are removed there too with
    /// `remove_computers`; otherwise they stay in the Boat account, where Boat may remove them
    /// after 14 days unused. Returns how many were removed.
    pub fn remove_boat_key(&self, remove_computers: bool) -> Result<usize, String> {
        let mut removed = 0;
        if let Some(b) = self.boat_here() {
            if self.place().is_some_and(|(p, _)| p == Place::Boat) {
                self.sleep_all();
            }
            if remove_computers {
                for c in b.list_tagged(&self.server)? {
                    b.delete(&c.id)?;
                    removed += 1;
                }
                lock(&self.kept).clear();
                let _ = std::fs::remove_file(self.data.join(KEPT_FILE));
            }
        }
        let _ = std::fs::remove_file(self.data.join(BOAT_KEY_FILE));
        *lock(&self.boat) = None;
        let mut chosen = lock(&self.chosen);
        if *chosen == Some(Place::Boat) {
            *chosen = None;
            let _ = std::fs::remove_file(self.data.join(PLACE_FILE));
        }
        Ok(removed)
    }

    pub fn set_keep_alive(&self, on: bool) -> Result<(), String> {
        *lock(&self.keep) = on;
        write_private(&self.data.join(KEEP_FILE), if on { b"on" } else { b"off" }).map_err(|e| format!("The choice couldn't be saved: {e}"))
    }
}

/// Why the server can't keep a Boat key, for the owner.
pub const NO_SECRET: &str = "This server can't keep a key yet: it seals keys with BURROW_BUBBLE_SECRET_KEY, which isn't set. Set it to a long random string where the server runs, then add the key.";

/// The owner's routes: where computers run, the keep-alive, and the Boat key, which goes in once
/// and is never sent back.
pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/computers", get(overview).put(change)).route("/api/v1/computers/boat-key", put(save_key).delete(remove_key)).route("/api/v1/computers/boat-key/test", post(test_key))
}

fn owner(app: &App, headers: &HeaderMap) -> Result<Session, Error> {
    let s = crate::http::session(&app.cloud, headers)?;
    if s.role != "owner" || s.scope != Scope::Full {
        return Err(Error::Forbidden("Only the server's owner, on a computer, can change where Rivets' computers run.".into()));
    }
    Ok(s)
}

fn computers(app: &App) -> Result<Arc<Computers>, Error> {
    app.rivetings.computers.clone().ok_or_else(|| Error::Conflict(NO_SECRET.into()))
}

fn audit(app: &App, s: &Session, action: &str) {
    crate::http::lock_cloud(&app.cloud).audit(crate::http::now(), Some(&s.person), Some(&s.device), action, "");
}

/// Runs a call that may wait on Boat off the server's own threads. Err is a sentence for the owner.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, Error> {
    tokio::task::spawn_blocking(f).await.map_err(|e| Error::Internal(e.to_string()))?.map_err(Error::BadRequest)
}

async fn overview(AxState(app): AxState<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    owner(&app, &headers)?;
    Ok(Json(match &app.rivetings.computers {
        Some(all) => all.owner_json(),
        None => json!({ "set_up": false, "where": null, "server": { "available": false }, "incus": { "available": false }, "boat": { "sealing": false, "key": false } }),
    }))
}

/// Where computers run (`where`: server, incus or boat), the keep-alive (`keep_alive`), and
/// making the Boat computers Boat keeps a history for again (`remake_history`).
async fn change(AxState(app): AxState<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let s = owner(&app, &headers)?;
    let all = computers(&app)?;
    if let Some(on) = body.get("keep_alive").and_then(Value::as_bool) {
        all.set_keep_alive(on).map_err(Error::Internal)?;
        audit(&app, &s, if on { "turned the computers' keep-alive on" } else { "turned the computers' keep-alive off" });
    }
    if let Some(on) = body.get("remake_history").and_then(Value::as_bool) {
        all.set_remake(on).map_err(Error::Internal)?;
        audit(&app, &s, if on { "asked for computers at Boat to be made again without Boat's history" } else { "stopped computers at Boat being made again" });
    }
    if let Some(w) = body.get("where").and_then(Value::as_str) {
        let place = Place::parse(w).ok_or_else(|| Error::BadRequest("Computers run on this server, in Incus or at Boat.".into()))?;
        let a = all.clone();
        blocking(move || a.choose(place)).await?;
        audit(
            &app,
            &s,
            match place {
                Place::Boat => "made Rivets' computers run at Boat",
                Place::Incus => "made Rivets' computers run in Incus",
                Place::Server => "made Rivets' computers run on this server",
            },
        );
    }
    Ok(Json(all.owner_json()))
}

/// The key, in `key`. It's checked with Boat before it's kept, and never answered back.
async fn save_key(AxState(app): AxState<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let s = owner(&app, &headers)?;
    let all = computers(&app)?;
    let key = body.get("key").and_then(Value::as_str).unwrap_or("").to_string();
    let a = all.clone();
    blocking(move || a.save_boat_key(&key)).await?;
    audit(&app, &s, "added a Boat key");
    Ok(Json(all.owner_json()))
}

async fn test_key(AxState(app): AxState<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    owner(&app, &headers)?;
    let all = computers(&app)?;
    blocking(move || all.test_boat()).await?;
    Ok(Json(json!({ "ok": true })))
}

/// Forgets the key; with `?computers=remove`, removes this server's computers at Boat first.
async fn remove_key(AxState(app): AxState<App>, headers: HeaderMap, RawQuery(q): RawQuery) -> Result<(StatusCode, Json<Value>), Error> {
    let s = owner(&app, &headers)?;
    let all = computers(&app)?;
    let remove = q.unwrap_or_default().split('&').any(|p| p == "computers=remove");
    let a = all.clone();
    let removed = blocking(move || a.remove_boat_key(remove)).await?;
    audit(&app, &s, if remove { "removed the Boat key and its computers" } else { "removed the Boat key" });
    Ok((StatusCode::OK, Json(json!({ "removed": removed, "computers": all.owner_json() }))))
}

/// `n` random bytes as hex.
fn random_hex(n: usize) -> String {
    use ring::rand::SecureRandom;
    let mut b = vec![0u8; n];
    ring::rand::SystemRandom::new().fill(&mut b).expect("the system's random numbers");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Writes a file only this server's user can read.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(path)?.write_all(bytes)
}

fn read_usage(path: &Path) -> (String, HashMap<String, u64>) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines = text.lines();
    let month = lines.next().unwrap_or("").to_string();
    (month, lines.filter_map(|l| l.split_once('\t')).filter_map(|(p, s)| Some((p.to_string(), s.parse().ok()?))).collect())
}

fn write_usage(path: &Path, month: &str, seconds: &HashMap<String, u64>) {
    let mut people: Vec<_> = seconds.iter().collect();
    people.sort();
    let text: String = std::iter::once(month.to_string()).chain(people.iter().map(|(p, s)| format!("{p}\t{s}"))).collect::<Vec<_>>().join("\n");
    let _ = write_private(path, text.as_bytes());
}

/// `burrow-bubble computer-mcp SOCKET TOKEN [STAMP]`: the tool server a Rivet's provider starts for
/// its computer. It holds nothing and decides nothing: it sends the token in the file TOKEN, then
/// passes every message to the server and every answer back. STAMP only makes the provider start
/// again when the computer's settings change.
pub fn serve_tools(args: &[String]) -> Result<(), String> {
    let (Some(socket), Some(token)) = (args.first(), args.get(1)) else {
        return Err("computer-mcp needs the server's socket and the Rivet's token file.".into());
    };
    let token = std::fs::read_to_string(token).map_err(|_| "computer-mcp couldn't read the Rivet's token.".to_string())?;
    let mut stream = UnixStream::connect(socket).map_err(|e| format!("computer-mcp couldn't reach the server: {e}"))?;
    writeln!(stream, "{}", token.trim()).map_err(|e| e.to_string())?;
    let back = stream.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || {
        let mut out = std::io::stdout().lock();
        for line in BufReader::new(back).lines().map_while(Result::ok) {
            if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        if writeln!(stream, "{line}").is_err() {
            break;
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Write);
    // The answers still on their way are written by the other thread, which then ends the program.
    std::thread::sleep(Duration::from_secs(5));
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_all};
    use rivet_computer::fake::Fake;
    use rivet_computer::fake_boat::FakeBoat;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-computers-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("instances")).unwrap();
        dir
    }

    fn on() -> Settings {
        Settings { on: true, ..Settings::default() }
    }

    /// A Rivet with its computer on, in an instance whose Rivets file names it.
    fn seat(all: &Computers, data: &Path, instance: &str, person: &str, rivet: &str) -> String {
        let home = data.join("instances").join(instance).join("riveting/engines").join(rivet);
        let tools = all.tools_for(instance, person, rivet, &on(), &home).expect("a tool server");
        assert_eq!(tools.args[0], "computer-mcp");
        std::fs::read_to_string(&tools.args[2]).unwrap()
    }

    /// What a tool server with this token gets back for these messages.
    fn ask(all: &Arc<Computers>, token: &str, messages: &[Value]) -> Vec<Value> {
        let (mut ours, theirs) = UnixStream::pair().unwrap();
        let server = {
            let all = all.clone();
            std::thread::spawn(move || all.serve(theirs))
        };
        writeln!(ours, "{token}").unwrap();
        for m in messages {
            writeln!(ours, "{m}").unwrap();
        }
        ours.shutdown(std::net::Shutdown::Write).unwrap();
        let replies = BufReader::new(ours).lines().map_while(Result::ok).map(|l| serde_json::from_str(&l).unwrap()).collect();
        server.join().unwrap();
        replies
    }

    fn run(n: u64, command: &str) -> Value {
        json!({"jsonrpc": "2.0", "id": n, "method": "tools/call", "params": {"name": "run", "arguments": {"command": command}}})
    }

    fn said(reply: &Value) -> (String, bool) {
        (reply["result"]["content"][0]["text"].as_str().unwrap_or_default().to_string(), reply["result"]["isError"].as_bool().unwrap_or(false))
    }

    #[test]
    fn the_network_check_reads_what_the_throwaway_computer_reached() {
        let ran = |code, output: &str| Ok(rivet_computer::Ran { code, output: output.into() });
        assert_eq!(reach_of(ran(Some(0), "checked\n")), Reach::Closed);
        assert_eq!(reach_of(ran(Some(0), "reached 169.254.169.254:80\nreached 10.0.2.2:443\nreached 10.0.2.2:443\nchecked\n")), Reach::Open(vec!["10.0.2.2:443".into(), "169.254.169.254:80".into()]));
        assert_eq!(reach_of(ran(None, "reached 192.168.1.1:80\n")), Reach::Open(vec!["192.168.1.1:80".into()]), "one address reached is enough, even when the check ran out of time");
        assert_eq!(reach_of(ran(None, "")), Reach::Unknown("The check didn't finish.".into()));
        assert_eq!(reach_of(ran(Some(127), "bash: not found\n")), Reach::Unknown("bash: not found".into()));
        assert_eq!(reach_of(Err("Podman couldn't be run".into())), Reach::Unknown("Podman couldn't be run".into()));
        assert!(allows(&Reach::Closed, false));
        for reach in [Reach::Checking, Reach::Open(vec!["10.0.0.1:80".into()]), Reach::Unknown("no".into())] {
            assert!(!allows(&reach, false), "{reach:?} gives out nothing");
            assert!(allows(&reach, true), "unless the owner lets computers reach the private network");
        }
        let route = "Iface\tDestination\tGateway \tFlags\nveth0\t0000A8C0\t00000000\t0001\neth0\t00000000\t0100A8C0\t0003\n";
        assert_eq!(gateway(route), Some(std::net::Ipv4Addr::new(192, 168, 0, 1)));
        assert_eq!(gateway("Iface\tDestination\tGateway\n"), None);
        assert!(NETWORK_CHECK.contains("169.254.169.254:80") && NETWORK_CHECK.ends_with("echo checked"));
    }

    #[test]
    fn computers_here_are_given_out_only_once_their_network_is_closed() {
        let data = folder("network");
        let all = Computers::new(Arc::new(Fake::new()), &data, Caps::default(), None);
        assert!(all.active() && all.owner_json()["server"]["network"].is_null(), "no check, as in tests and with no Podman");
        *lock(&all.network) = Some(Reach::Checking);
        assert!(!all.active(), "none while it's checked");
        assert_eq!(all.owner_json()["server"]["network"]["state"], "checking");
        all.network_checked(Reach::Open(vec!["169.254.169.254:80".into()]));
        assert!(!all.active());
        let net = &all.owner_json()["server"]["network"];
        assert_eq!((net["state"].as_str(), net["allowed"].as_bool(), net["reached"][0].as_str()), (Some("open"), Some(false), Some("169.254.169.254:80")));
        all.network_checked(Reach::Closed);
        assert!(all.active() && all.owner_json()["server"]["network"]["allowed"] == true);
    }

    #[test]
    fn a_tool_call_runs_in_the_tokens_own_computer_and_no_other() {
        let data = folder("token");
        let fake = Arc::new(Fake::new());
        let all = Computers::new(fake.clone(), &data, Caps::default(), None);
        let ada = seat(&all, &data, "i1", "p1", "ada");
        let kim = seat(&all, &data, "i2", "p2", "ada");
        assert_ne!(ada, kim, "two people's Rivets of one id have a token each");
        let replies = ask(&all, &ada, &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), run(2, "ls")]);
        let names: Vec<&str> = replies[0]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        let screen: Vec<&str> = ["run", "read_file", "write_file", mcp::SEND, "screenshot"].into_iter().chain(rivet_computer::mcp::SCREEN_TOOLS).chain(rivet_computer::mcp::BROWSER_TOOLS).collect();
        assert_eq!(names, screen, "the fake's apps have no tool servers, so only send_file, screenshot, the screen tools and the browser tools are added");
        assert_eq!(said(&replies[1]), ("bash -lc ls".to_string(), false));
        let made: Vec<_> = fake.computers().into_values().map(|c| (c.spec.server, c.spec.rivet, c.running)).collect();
        assert_eq!(made, [(all.server.clone(), "i1.ada".to_string(), false)], "only Ada's computer was made, and it sleeps once its tool server closes");
        assert!(ask(&all, "not-a-token", &[run(1, "ls")]).is_empty(), "a token the server didn't make is answered nothing");
        assert!(ask(&all, "", &[run(1, "ls")]).is_empty());
        all.end("i1", "ada", false);
        assert!(ask(&all, &ada, &[run(1, "ls")]).is_empty(), "a computer turned off stops answering its old token");
        assert_eq!(fake.computers().len(), 1, "and turning it off keeps its files");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_file_a_rivet_sends_is_held_to_the_servers_size_and_the_persons_space() {
        let data = folder("send");
        // A computer with one file, chart.png, which the check before sending finds.
        let fake = Fake::scripted(|argv, _| match argv {
            ["sh", "-c", _, "sh", "chart.png", _, _] => rivet_computer::Ran { code: Some(0), output: "ok\n7\nchart.png\n".into() },
            ["sh", "-c", _, "sh", _, _, _] => rivet_computer::Ran { code: Some(0), output: "missing\n".into() },
            _ => rivet_computer::Ran { code: Some(0), output: argv.join(" ") },
        })
        .writing(|argv| match argv {
            ["sh", "-c", _, "sh", "chart.png", _, stage] => vec![(format!("{stage}/file"), b"a chart".to_vec())],
            _ => Vec::new(),
        });
        let fake = Arc::new(fake);
        let all = Computers::new(fake.clone(), &data, Caps::default(), None);
        let send = |n: u64, path: &str| json!({"jsonrpc": "2.0", "id": n, "method": "tools/call", "params": {"name": mcp::SEND, "arguments": {"path": path}}});
        let ada = seat(&all, &data, "i1", "p1", "ada");
        let replies = ask(&all, &ada, &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), send(2, "chart.png")]);
        let tool = replies[0]["result"]["tools"].as_array().unwrap().iter().find(|t| t["name"] == mcp::SEND).expect("a Rivet on a server can send").clone();
        assert!(tool["description"].as_str().unwrap().contains("Up to 25 MB each, 10 a reply."), "the size people attach by default: {tool}");
        assert!(!said(&replies[1]).1, "{:?}", replies[1]);
        let outbox = data.join("instances/i1/riveting/outbox/ada");
        assert_eq!(rivet_computer::mcp::sent(&outbox), [outbox.join("01/chart.png")], "left in its own instance, for its own conversation");
        assert_eq!(std::fs::read(outbox.join("01/chart.png")).unwrap(), b"a chart");
        let _ = std::fs::remove_dir_all(&data);

        // With the owner's size and each person's space: a full one takes nothing more, and
        // its computer isn't woken to find that out.
        let data = folder("send-full");
        let all = Computers::new(fake.clone(), &data, Caps::default(), None);
        all.sends_from(1_000_000, |instance| if instance == "i2" { Err(FULL.to_string()) } else { Ok(()) });
        let (ada, kim) = (seat(&all, &data, "i1", "p1", "ada"), seat(&all, &data, "i2", "p2", "kim"));
        let replies = ask(&all, &ada, &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), send(2, "chart.png")]);
        assert!(replies[0].to_string().contains("Up to 1 MB each"), "the owner's size");
        assert!(!said(&replies[1]).1);
        let before = fake.calls().len();
        let replies = ask(&all, &kim, &[send(1, "chart.png"), run(2, "ls")]);
        assert_eq!(said(&replies[0]), (FULL.to_string(), true));
        assert!(!data.join("instances/i2/riveting/outbox").exists(), "nothing is kept for a full instance");
        assert!(!fake.calls()[before..].iter().any(|c| c.contains("chart.png")), "and nothing was copied: {:?}", &fake.calls()[before..]);
        assert_eq!(said(&replies[1]), ("bash -lc ls".to_string(), false), "its other tools still work");

        // Blocked by the person, it's refused before the space is looked at, like any tool.
        let off = Settings { on: true, blocked: vec![mcp::SEND.into()], ..Settings::default() };
        all.tools_for("i2", "p2", "kim", &off, &data.join("instances/i2/riveting/engines/kim")).unwrap();
        assert_eq!(said(&ask(&all, &kim, &[send(1, "chart.png")])[0]), (mcp::blocked(mcp::SEND), true));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_computer_that_cant_start_says_so_to_the_rivet_and_on_its_row_until_a_start_works() {
        let line = r#"lookup init binary: exec: "catatonit": executable file not found in $PATH"#;
        let data = folder("cant-start");
        let fake = Arc::new(Fake::new());
        fake.fails_in_its_own_words();
        let all = Computers::new(fake.clone(), &data, Caps::default(), None);
        let ada = seat(&all, &data, "i1", "p1", "ada");
        assert!(all.rivet_json("i1", "ada", &on())["failed"].is_null());
        fake.fail_next("create", line);
        let replies = ask(&all, &ada, &[run(1, "ls")]);
        assert_eq!(said(&replies[0]), (format!("Your computer couldn't start. Tell the person that their server's owner needs to look at it. Fake said: {line}"), true));
        let row = all.rivet_json("i1", "ada", &on());
        assert_eq!((row["on"].as_bool(), row["running"].as_bool(), row["failed"].as_str()), (Some(true), Some(false), Some(format!("Fake said: {line}").as_str())));
        assert_eq!(all.status("p1")["running"], 0, "a computer that couldn't start holds no place");
        assert!(all.rivet_json("i1", "ada", &Settings::default())["failed"].is_null(), "a computer that's off shows nothing of it");
        assert!(all.rivet_json("i1", "kai", &on())["failed"].is_null(), "and no other Rivet's does");
        fake.fail_next("start", line);
        ask(&all, &ada, &[run(2, "ls")]);
        assert_eq!(all.rivet_json("i1", "ada", &on())["failed"].as_str(), Some(format!("Fake said: {line}").as_str()), "it stays until a start works");
        assert_eq!(said(&ask(&all, &ada, &[run(3, "ls")])[0]), ("bash -lc ls".to_string(), false));
        assert!(all.rivet_json("i1", "ada", &on())["failed"].is_null());
        fake.fail_next("start", line);
        ask(&all, &ada, &[run(4, "ls")]);
        all.end("i1", "ada", false);
        assert!(all.rivet_json("i1", "ada", &on())["failed"].is_null(), "turning it off forgets it");
        let _ = std::fs::remove_dir_all(&data);
    }

    /// A compose file that gave either setting a default would set it on every server, and the
    /// server would take that as the owner's choice and never size itself.
    #[test]
    fn no_compose_file_sets_how_many_computers_run_or_their_memory_by_default() {
        let files = [
            ("compose.yaml", include_str!("../deploy/compose.yaml")),
            ("compose.computers.yaml", include_str!("../deploy/compose.computers.yaml")),
            ("compose.local.yaml", include_str!("../deploy/compose.local.yaml")),
            ("compose.build.yaml", include_str!("../deploy/compose.build.yaml")),
            ("compose.activepieces.yaml", include_str!("../deploy/compose.activepieces.yaml")),
            ("compose.activepieces.local.yaml", include_str!("../deploy/compose.activepieces.local.yaml")),
        ];
        let mut seen = 0;
        for (file, text) in files {
            for line in text.lines().map(str::trim).filter(|l| !l.starts_with('#')) {
                for name in [RUNNING_ENV, MEMORY_ENV] {
                    let Some((_, value)) = line.split_once(&format!("{name}=")) else { continue };
                    seen += 1;
                    let old = name.replacen("BURROW_BUBBLE_", "RIVET_CLOUD_", 1);
                    assert_eq!(value, format!("${{{name}:-${{{old}:-}}}}"), "{file} passes {name} (or its old name) through with nothing when it isn't set");
                }
            }
        }
        assert_eq!(seen, 2, "compose.computers.yaml passes both");
        assert_eq!((number(""), number(" 3 "), number("0"), number("two")), (None, Some(3), None, None), "and the server takes nothing as not set");
    }

    #[test]
    fn the_server_sizes_its_computers_to_the_memory_free_unless_the_owner_set_them() {
        assert_eq!(sized(None, None, Some(16_000)), Ok((2, 2048, None)), "the defaults when they fit");
        assert_eq!(sized(None, None, None), Ok((2, 2048, None)), "and when the memory free can't be read");
        assert_eq!(sized(None, None, Some(4096)), Ok((2, 2048, None)));
        let (most, each, note) = sized(None, None, Some(3000)).unwrap();
        assert_eq!((most, each), (1, 2048), "one at the usual size when two don't fit");
        assert_eq!(note.as_deref(), Some("this machine has about 3000 MB of memory free, so 1 computer runs at a time with up to 2048 MB, instead of 2 with up to 2048 MB each. Set BURROW_BUBBLE_COMPUTERS_RUNNING and BURROW_BUBBLE_COMPUTER_MEMORY_MB to choose yourself."));
        let (most, each, note) = sized(None, None, Some(1600)).unwrap();
        assert_eq!((most, each), (1, 1280), "what's free less 256 MB, in steps of 256 MB");
        assert!(note.unwrap().starts_with("this machine has about 1600 MB of memory free, so 1 computer runs at a time with up to 1280 MB,"));
        assert_eq!(sized(None, None, Some(1280)).unwrap().1, 1024, "down to the floor");
        assert_eq!(
            sized(None, None, Some(1279)),
            Err("this machine has about 1279 MB of memory free, and a Rivet's computer needs 1024 MB with 256 MB left for the rest. Free some memory and start the server again, or set BURROW_BUBBLE_COMPUTERS_RUNNING and BURROW_BUBBLE_COMPUTER_MEMORY_MB yourself.".to_string())
        );
        // What the owner set always stands, with a warning that names both settings when it doesn't fit.
        assert_eq!(sized(Some(1), Some(512), Some(600)), Ok((1, 512, None)));
        let (most, each, note) = sized(Some(2), None, Some(1600)).unwrap();
        assert_eq!((most, each), (2, 2048));
        assert_eq!(note.as_deref(), Some("WARNING: this machine has about 1600 MB of memory free, and 2 computers with up to 2048 MB each can use 4096 MB. Lower BURROW_BUBBLE_COMPUTERS_RUNNING or BURROW_BUBBLE_COMPUTER_MEMORY_MB so they fit."));
        let (most, each, note) = sized(None, Some(512), Some(700)).unwrap();
        assert_eq!((most, each), (2, 512), "one setting is enough for the server to leave both alone");
        assert!(note.unwrap().starts_with("WARNING: "));
        assert_eq!(sized(Some(3), Some(4096), Some(100)).map(|(m, e, _)| (m, e)), Ok((3, 4096)), "never refused when the owner chose");
    }

    #[test]
    fn a_servers_computers_are_made_from_the_rivet_image_it_names() {
        let data = folder("image");
        let fake = Arc::new(Fake::new());
        let all = Computers::new(fake.clone(), &data, Caps::default(), None);
        let ada = seat(&all, &data, "i1", "p1", "ada");
        let init = ask(&all, &ada, &[json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"}), run(2, "ls")]);
        assert!(init[0]["result"]["instructions"].as_str().unwrap().contains("rivet-notes (Rivet Notes)"), "the Rivet is told which apps it has");
        let made = fake.computers().into_values().next().unwrap();
        assert_eq!(made.spec.image, Image::Rivet { name: rivet_computer::image::published(), pull: true }, "the published image, pulled");
        assert!(fake.calls().iter().any(|c| c.starts_with("read_file") && c.ends_with(rivet_computer::image::VERSION_FILE)), "its version is checked before the first tool call: {:?}", fake.calls());
        let named = Caps { image: Image::pulled(Some("registry.example/computer:9")), ..Caps::default() };
        let other = Computers::new(fake.clone(), &data, named, None);
        let token = seat(&other, &data, "i2", "p2", "kai");
        ask(&other, &token, &[run(1, "ls")]);
        assert!(fake.computers().into_values().any(|c| c.spec.image == Image::Rivet { name: "registry.example/computer:9".into(), pull: true }));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn listing_the_apps_tools_waits_its_turn_and_gets_the_plain_tools_when_none_is_free() {
        let data = folder("apps");
        let fake = Arc::new(Fake::scripted(|argv, input| match argv {
            ["rivet-notes", "mcp"] => {
                let asked = String::from_utf8_lossy(input.unwrap_or_default()).to_string();
                let tools = if asked.contains("tools/list") { r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"search","inputSchema":{"type":"object"}}]}}"# } else { r#"{"jsonrpc":"2.0","id":2,"result":{"content":[{"type":"text","text":"found"}],"isError":false}}"# };
                rivet_computer::Ran { code: Some(0), output: format!("{}\n{tools}", r#"{"jsonrpc":"2.0","id":1,"result":{}}"#) }
            }
            _ => rivet_computer::Ran { code: Some(127), output: String::new() },
        }));
        let all = Computers::new(fake.clone(), &data, Caps { running: 1, wait: Duration::from_millis(100), ..Caps::default() }, None);
        let ada = seat(&all, &data, "i1", "p1", "ada");
        let kai = seat(&all, &data, "i1", "p1", "kai");
        let list = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let names = |reply: &Value| reply["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let busy = Seat { instance: "i1".into(), person: "p1".into(), rivet: "ada".into(), settings: on() };
        all.enter(&busy).unwrap().wake().unwrap();
        assert_eq!(names(&ask(&all, &kai, std::slice::from_ref(&list))[0]), ["run", "read_file", "write_file", mcp::SEND], "with no computer free, listing wakes none");
        assert!(!fake.computers().values().any(|c| c.spec.rivet == "i1.kai"));
        all.leave("i1.ada");
        let replies = ask(&all, &ada, &[list, json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "notes_search", "arguments": {"query": "plan"}}})]);
        let want: Vec<&str> = ["run", "read_file", "write_file", mcp::SEND, "screenshot"].into_iter().chain(rivet_computer::mcp::SCREEN_TOOLS).chain(rivet_computer::mcp::BROWSER_TOOLS).chain(["notes_search"]).collect();
        assert_eq!(names(&replies[0]), want);
        assert_eq!(said(&replies[1]), ("found".to_string(), false));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_servers_computer_shares_no_folder_and_stays_within_the_servers_sizes() {
        let data = folder("within");
        let fake = Arc::new(Fake::new());
        let all = Computers::new(fake.clone(), &data, Caps { memory_mb: 1024, cpus: 1, ..Caps::default() }, None);
        let wide = Settings { on: true, cpus: 8, memory_mb: 16_384, host: true, shared: Some(rivet_computer::Shared { path: data.join("instances"), writable: true }), ..Settings::default() };
        let tools = all.tools_for("i1", "p1", "ada", &wide, &data.join("home")).unwrap();
        let token = std::fs::read_to_string(&tools.args[2]).unwrap();
        ask(&all, &token, &[run(1, "ls")]);
        let made = fake.computers().into_values().next().unwrap().spec.settings;
        assert_eq!((made.cpus, made.memory_mb, made.host, made.shared), (1, 1024, false, None));
        assert!(all.tools_for("i1", "p1", "ada", &Settings::default(), &data.join("home")).is_none(), "a Rivet whose computer is off gets no tool server");
        assert!(all.tools_for("../i1", "p1", "ada", &on(), &data.join("home")).is_none());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_servers_computer_keeps_within_its_disk_and_one_over_it_is_stopped() {
        let data = folder("disk");
        let home_mb = Arc::new(std::sync::atomic::AtomicU64::new(100));
        let fake = {
            let home_mb = home_mb.clone();
            Arc::new(Fake::scripted(move |argv, _| match argv {
                ["du", ..] => rivet_computer::Ran { code: Some(0), output: format!("{}\t/home/rivet\n", home_mb.load(std::sync::atomic::Ordering::Relaxed)) },
                _ => rivet_computer::Ran { code: Some(0), output: "done".into() },
            }))
        };
        let all = Computers::new(fake.clone(), &data, Caps { disk_gb: 4, ..Caps::default() }, None);
        let tools = all.tools_for("i1", "p1", "ada", &Settings { on: true, disk_gb: 4096, ..Settings::default() }, &data.join("home")).unwrap();
        let token = std::fs::read_to_string(&tools.args[2]).unwrap();
        ask(&all, &token, &[run(1, "ls")]);
        assert_eq!(fake.computers().into_values().next().unwrap().spec.settings.disk_gb, 4, "a Rivet's own size is held to the server's");
        assert_eq!(Caps::default().disk_gb, 20);
        let seat = Seat { instance: "i1".into(), person: "p1".into(), rivet: "kai".into(), settings: all.within(&Settings { on: true, ..Settings::default() }) };
        assert_eq!(seat.settings.disk_gb, 4);
        all.enter(&seat).unwrap().wake().unwrap();
        all.leave("i1.kai");
        all.stop_over_disk();
        assert!(all.running("i1", "kai"), "one within its size runs on");
        home_mb.store(5000, std::sync::atomic::Ordering::Relaxed);
        all.stop_over_disk();
        assert!(!all.running("i1", "kai") && fake.computers().values().all(|c| !c.running), "one over it is stopped, files kept");
        assert_eq!(fake.computers().len(), 2);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn only_so_many_run_at_once_and_the_one_unused_longest_makes_room() {
        let data = folder("cap");
        let fake = Arc::new(Fake::new());
        let all = Computers::new(fake.clone(), &data, Caps { running: 2, wait: Duration::from_millis(300), ..Caps::default() }, None);
        let seats: Vec<Seat> = ["ada", "kai", "nova"].iter().map(|r| Seat { instance: "i1".into(), person: "p1".into(), rivet: r.to_string(), settings: on() }).collect();
        let running = || fake.computers().into_values().filter(|c| c.running).map(|c| c.spec.rivet).collect::<Vec<_>>();
        for s in &seats[..2] {
            all.enter(s).unwrap().wake().unwrap();
        }
        assert_eq!(running(), ["i1.ada", "i1.kai"]);
        let busy = all.enter(&seats[2]).unwrap_err();
        assert_eq!(busy, "This server runs 2 computers at a time, and all of them are in use. Try again in a few minutes.");
        all.leave("i1.ada");
        all.enter(&seats[2]).unwrap().wake().unwrap();
        assert_eq!(running(), ["i1.kai", "i1.nova"], "Ada's, which no call was using, was stopped to make room");
        all.leave("i1.kai");
        all.leave("i1.nova");
        assert_eq!(all.status("p1")["running"], 2);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_call_waits_for_a_place_and_takes_it_when_one_frees() {
        let data = folder("wait");
        let fake = Arc::new(Fake::new());
        let all = Computers::new(fake.clone(), &data, Caps { running: 1, wait: Duration::from_secs(20), ..Caps::default() }, None);
        let seat = |r: &str| Seat { instance: "i1".into(), person: "p1".into(), rivet: r.into(), settings: on() };
        all.enter(&seat("ada")).unwrap().wake().unwrap();
        let waiting = {
            let (all, kai) = (all.clone(), seat("kai"));
            std::thread::spawn(move || all.enter(&kai).map(|c| c.wake()))
        };
        std::thread::sleep(Duration::from_millis(200));
        all.leave("i1.ada");
        assert!(waiting.join().unwrap().is_ok());
        assert!(all.running("i1", "kai") && !all.running("i1", "ada"));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn idle_computers_stop_and_their_time_counts_toward_the_persons_month() {
        let data = folder("hours");
        let fake = Arc::new(Fake::new());
        let all = Computers::new(fake.clone(), &data, Caps { idle: Duration::ZERO, ..Caps::default() }, None);
        all.hours_from(|person| (person == "p2").then_some(1));
        let seat = |p: &str, r: &str| Seat { instance: "i1".into(), person: p.into(), rivet: r.into(), settings: on() };
        all.enter(&seat("p2", "kai")).unwrap().wake().unwrap();
        all.sweep();
        assert!(fake.computers().values().all(|c| c.running), "a computer with a call running isn't stopped");
        all.leave("i1.kai");
        std::thread::sleep(Duration::from_millis(5));
        all.sweep();
        assert!(fake.computers().values().all(|c| !c.running), "one nobody uses is");
        lock(&all.inner).seconds.insert("p2".into(), 3600);
        assert_eq!(all.enter(&seat("p2", "kai")).unwrap_err(), "This month's computer time on this server is used up, so your computer stays off until next month. Tell the person.");
        assert!(all.enter(&seat("p1", "ada")).is_ok(), "someone with no limit, or hours left, carries on");
        assert_eq!(all.hours("p2"), (1.0, Some(1)));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_months_seconds_are_kept_and_start_over_next_month() {
        let data = folder("usage");
        fn november() -> i64 {
            1_796_000_000
        }
        fn january() -> i64 {
            1_799_000_000
        }
        assert_eq!((month_of(november()), month_of(january())), ("2026-11".to_string(), "2027-01".to_string()));
        write_usage(&data.join(USAGE_FILE), "2026-11", &HashMap::from([("p1".to_string(), 7200)]));
        let mut all = Computers::new(Arc::new(Fake::new()), &data, Caps::default(), None);
        Arc::get_mut(&mut all).unwrap().now = november;
        assert_eq!(all.hours("p1").0, 2.0, "what was counted before the server stopped is still counted");
        Arc::get_mut(&mut all).unwrap().now = january;
        assert_eq!(all.hours("p1").0, 0.0);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_cleanup_pass_removes_computers_whose_rivets_are_gone_and_no_others() {
        let data = folder("tidy");
        let fake = Arc::new(Fake::new());
        let all = Computers::new(fake.clone(), &data, Caps::default(), None);
        let spec = |server: &str, rivet: &str| rivet_computer::Spec { server: server.into(), rivet: rivet.into(), settings: on(), image: Image::Plain };
        // Kept: a Rivet that's there, one whose instance can't be read, and another server's.
        let riveting = data.join("instances/i1/riveting");
        std::fs::create_dir_all(&riveting).unwrap();
        let mut desk = rivet_team::desk::Desk::empty();
        desk.add(rivet_team::desk::NewRivet { name: "Ada".into(), title: "Researcher".into(), ..Default::default() }).unwrap();
        let ada = desk.rivets[0].id.clone();
        rivet_team::store::write_data(&desk, &riveting).unwrap();
        assert!(riveting.join("rivets.conf").is_file());
        std::fs::create_dir_all(data.join("instances/i3")).unwrap();
        let kept = [fake.create(&spec(&all.server, &format!("i1.{ada}"))).unwrap().id, fake.create(&spec(&all.server, "i3.kai")).unwrap().id, fake.create(&spec("another-server", "i9.nova")).unwrap().id];
        fake.start(&kept[0]).unwrap();
        // Gone: a deleted Rivet's, and one whose person's folder was removed.
        let gone = [fake.create(&spec(&all.server, "i1.deleted")).unwrap().id, fake.create(&spec(&all.server, "i2.ada")).unwrap().id];
        assert_eq!(all.tidy().unwrap(), gone);
        assert_eq!(fake.computers().into_keys().collect::<Vec<_>>(), kept);
        assert!(!fake.computer(&kept[0]).unwrap().running, "one left running by a server that stopped is put to sleep");
        assert!(all.tidy().unwrap().is_empty(), "nothing tagged with a Rivet that's gone is left");
        // A data folder that didn't mount removes nothing.
        std::fs::rename(data.join("instances"), data.join("elsewhere")).unwrap();
        assert!(all.tidy().unwrap().is_empty());
        assert_eq!(fake.computers().len(), 3);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_server_with_no_computers_set_up_is_as_it_was() {
        let (addr, code, _) = start_all("computers-off", None, |_| None);
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        let auth = bearer(&owner["token"]);
        let a = [("Authorization", auth.as_str())];
        let (status, _, made) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Ada", "title": "Researcher" })));
        assert_eq!(status, 201);
        let id = made["id"].as_str().unwrap();
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert!(overview["computers"].is_null() && overview["rivets"][0]["computer"].is_null());
        let (status, _, why) = call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{id}"), &a, Some(json!({ "computer": { "on": true } })));
        assert_eq!((status, why["error"].as_str().unwrap_or_default()), (409, "This server has no computers for Rivets. Its owner can set them up."));
    }

    #[test]
    fn a_person_blocks_a_computers_tools_from_a_computer_and_the_rivet_is_refused_them() {
        let fake = Arc::new(Fake::new());
        let held = Arc::new(Mutex::new(None));
        let (addr, code, data) = {
            let (fake, held) = (fake.clone(), held.clone());
            start_all("computers-blocked", None, move |data| {
                let all = Computers::new(fake, data, Caps { image: Image::Plain, ..Caps::default() }, None);
                *lock(&held) = Some(all.clone());
                Some(all)
            })
        };
        let all = lock(&held).clone().unwrap();
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        let auth = bearer(&owner["token"]);
        let a = [("Authorization", auth.as_str())];
        let (_, _, made) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Ada", "title": "Researcher" })));
        let id = made["id"].as_str().unwrap().to_string();
        let rivet = format!("/api/v1/riveting/rivets/{id}");
        let computer = || call(&addr, "GET", "/api/v1/riveting", &a, None).2["rivets"][0]["computer"].clone();
        assert_eq!(call(&addr, "PATCH", &rivet, &a, Some(json!({ "computer": { "on": true, "blocked": ["write_file", "run", "not a tool", "run"] } }))).0, 204);
        assert_eq!((computer()["blocked"].clone(), computer()["tools"].clone()), (json!(["run", "write_file"]), Value::Null), "only tool names, once each, and no list before the computer lists its tools");
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Phone" })));
        let phone = bearer(&phone["token"]);
        assert_eq!(call(&addr, "PATCH", &rivet, &[("Authorization", phone.as_str())], Some(json!({ "computer": { "blocked": [] } }))).0, 403, "a phone can't change what a Rivet may use");
        assert_eq!(computer()["blocked"], json!(["run", "write_file"]));

        // The Rivet's tool server, as its provider gets it with these settings.
        let instance = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().file_name().to_string_lossy().to_string();
        let settings = Settings { on: true, blocked: vec!["run".into(), "write_file".into()], ..Settings::default() };
        let home = data.join("instances").join(&instance).join("riveting/engines").join(&id);
        let tools = all.tools_for(&instance, "p", &id, &settings, &home).unwrap();
        let token = std::fs::read_to_string(&tools.args[2]).unwrap();
        let replies = ask(&all, &token, &[json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}), run(2, "ls")]);
        let names: Vec<&str> = replies[0]["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["read_file", mcp::SEND]);
        assert_eq!(said(&replies[1]), (mcp::blocked("run"), true));
        assert!(fake.computers().is_empty(), "a blocked call wakes and makes nothing");
        let listed: Vec<Value> = computer()["tools"].as_array().unwrap().clone();
        assert_eq!(listed.iter().map(|t| t["name"].as_str().unwrap()).collect::<Vec<_>>(), ["run", "read_file", "write_file", mcp::SEND], "every tool is saved for the switches, blocked ones too");
        assert_eq!(listed[1], json!({ "app": "", "name": "read_file", "about": "Read a text file in your computer." }));
        let saved = rivet_team::store::computer_tools(&data.join("instances").join(&instance).join("riveting"), &id);
        assert!(saved.is_file() && !saved.starts_with(&home), "kept with the instance's data, outside the Rivet's own folder");
        assert_eq!(call(&addr, "PATCH", &rivet, &a, Some(json!({ "computer": { "blocked": [] } }))).0, 204);
        assert_eq!(computer()["blocked"], json!([]));
    }

    #[test]
    fn a_rivet_whose_computer_was_on_elsewhere_is_told_it_has_none_on_a_server_without_computers() {
        let mut desk = rivet_team::desk::Desk::sample();
        desk.rivets[0].computer.on = true;
        let id = desk.rivets[0].id.clone();
        assert!(!desk.system_for(&id).contains("You have no computer of your own here"));
        desk.no_computers = true;
        assert!(desk.system_for(&id).contains("You have no computer of your own here"));
        assert!(!desk.system_for(&id).contains("You have a computer of your own"));
    }

    #[test]
    fn a_person_turns_a_rivets_computer_on_from_a_computer_and_deleting_the_rivet_removes_it() {
        let fake = Arc::new(Fake::new());
        let held = Arc::new(Mutex::new(None));
        let (addr, code, data) = {
            let (fake, held) = (fake.clone(), held.clone());
            start_all("computers-on", None, move |data| {
                let all = Computers::new(fake, data, Caps::default(), None);
                *lock(&held) = Some(all.clone());
                Some(all)
            })
        };
        let all = lock(&held).clone().unwrap();
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        let auth = bearer(&owner["token"]);
        let a = [("Authorization", auth.as_str())];
        let (_, _, made) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Ada", "title": "Researcher" })));
        let id = made["id"].as_str().unwrap().to_string();
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!(overview["rivets"][0]["computer"]["on"], false, "off until a person turns it on");
        assert_eq!(overview["computers"]["most"], 2);
        let (status, _, _) = call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{id}"), &a, Some(json!({ "computer": { "on": true, "memory_mb": 99_999, "network": false } })));
        assert_eq!(status, 204);
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!(overview["rivets"][0]["computer"], json!({ "on": true, "memory_mb": 2048, "cpus": 2, "network": false, "running": false, "failed": null, "where": "server", "keep_alive": false, "kept": null, "history": null, "blocked": [], "tools": null }));
        // The Rivet's provider would get this tool server on its next turn.
        let instance = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().file_name().to_string_lossy().to_string();
        let token = seat(&all, &data, &instance, "p", &id);
        assert_eq!(said(&ask(&all, &token, &[run(1, "ls")])[0]), ("bash -lc ls".to_string(), false));
        assert_eq!(fake.computers().len(), 1);
        let (status, _, _) = call(&addr, "DELETE", &format!("/api/v1/riveting/rivets/{id}"), &a, None);
        assert_eq!(status, 204);
        for _ in 0..100 {
            if fake.computers().is_empty() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(fake.computers().is_empty(), "the computer goes with its Rivet");
    }

    /// A guest's line in a shared room reaches no integration or computer of the owner's Rivets,
    /// until the owner lets the room's Rivets use their tools for its guests.
    #[test]
    fn a_guests_turn_gets_no_integration_or_computer_until_the_owner_widens_the_room() {
        use crate::riveting::tests::{follow_at, owner, program, rivet, room, until};
        let fake = Arc::new(Fake::new());
        let (addr, code, data) = start_all("computers-guest", None, move |data| Some(Computers::new(fake, data, Caps::default(), None)));
        let aaron = owner(&addr, &code);
        let a = [("Authorization", aaron.as_str())];
        let log = data.with_extension("claude.log");
        std::fs::write(&log, "").unwrap();
        let py = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/rivet-engine/tests/fake.py");
        program(&data.join("tools/bin/claude"), &format!("#!/bin/sh\nexport RIVET_ENGINE_FAKE_REPLY='Sure.' RIVET_ENGINE_FAKE_LOG='{}'\nexec python3 '{}' claude ok \"$@\"\n", log.display(), py.display()));
        let ada = rivet(&addr, &aaron, "Ada");
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{ada}"), &a, Some(json!({ "computer": { "on": true } }))).0, 204);
        let (s, _, added) = call(&addr, "POST", "/api/v1/integrations", &a, Some(json!({ "entry": "github" })));
        assert_eq!(s, 201, "{added}");
        let nova = rivet(&addr, &aaron, "Nova");
        let trip = room(&addr, &aaron, "Trip", &[&ada, &nova]);
        let (_, _, inv) = call(&addr, "POST", "/api/v1/shares", &a, Some(json!({ "kind": "room", "thing": trip, "access": "edit", "name": "Sam" })));
        let (_, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Phone" })));
        let sam = bearer(&joined["token"]);
        let sa = [("Authorization", sam.as_str())];
        let (_, _, list) = call(&addr, "GET", "/api/v1/shares", &sa, None);
        let id = list["with_me"][0]["id"].as_str().unwrap().to_string();
        let mut events = follow_at(&addr, &sam, &format!("/api/v1/shared-rooms/{id}/events"), None);
        let mut turn = |text: &str| {
            let before = std::fs::read_to_string(&log).unwrap_or_default().len();
            assert_eq!(call(&addr, "POST", &format!("/api/v1/shared-rooms/{id}/messages"), &sa, Some(json!({ "text": text }))).0, 202);
            until(&mut events, |e| e["type"] == "idle");
            std::fs::read_to_string(&log).unwrap()[before..].to_string()
        };

        let said = turn("@Ada what's in Aaron's repos?");
        assert!(said.contains("prompt="), "Ada answered: {said}");
        assert!(!said.contains("integration-mcp") && !said.contains("computer-mcp"), "a guest's turn gets no integration or computer: {said}");
        let (_, _, mine) = call(&addr, "GET", "/api/v1/shares", &a, None);
        assert_eq!(mine["mine"][0]["tools"], false, "every room starts chat only");

        assert!(matches!(call(&addr, "PUT", &format!("/api/v1/room-tools/{trip}"), &sa, Some(json!({ "tools": true }))).0, 403 | 404), "a guest can't widen the room");
        assert_eq!(call(&addr, "PUT", &format!("/api/v1/room-tools/{trip}"), &a, Some(json!({ "tools": "yes" }))).0, 400);
        assert_eq!(call(&addr, "PUT", &format!("/api/v1/room-tools/{trip}"), &a, Some(json!({ "tools": true }))).0, 204);
        let (_, _, mine) = call(&addr, "GET", "/api/v1/shares", &a, None);
        assert_eq!(mine["mine"][0]["tools"], true);
        let said = turn("@Ada and now?");
        assert!(said.contains("integration-mcp") && said.contains("computer-mcp"), "once Aaron widens the room, Ada has both: {said}");

        assert_eq!(call(&addr, "PUT", &format!("/api/v1/room-tools/{trip}"), &a, Some(json!({ "tools": false }))).0, 204);
        let said = turn("@Ada one more?");
        assert!(!said.contains("integration-mcp") && !said.contains("computer-mcp"), "and narrowing it again takes them away: {said}");
    }

    pub(crate) const BOAT_KEY: &str = "boat_live_like_0123456789abcdef";
    const SECRET: &str = "a server secret that is long enough";

    /// Computers that can only run at Boat, the fake one, as on a server with a secret and no
    /// Podman socket.
    pub(crate) fn at_boat(data: &Path, fake: &FakeBoat, caps: Caps) -> Arc<Computers> {
        let mut all = Computers::assemble(None, data, caps, None, Some(Sealer::new(SECRET)), None);
        Arc::get_mut(&mut all).unwrap().boat_url = fake.url.clone();
        all
    }

    /// Every file under `dir` that holds `text`.
    fn files_holding(dir: &Path, text: &str) -> Vec<PathBuf> {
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
    fn the_owner_adds_a_boat_key_once_and_rivets_computers_run_there() {
        let fake = FakeBoat::start(BOAT_KEY);
        fake.polls(0);
        let held = Arc::new(Mutex::new(None));
        let (addr, code, data) = {
            let (held, url) = (held.clone(), fake.url.clone());
            start_all("computers-boat", None, move |data| {
                let mut all = Computers::assemble(None, data, Caps { boat_idle: Duration::ZERO, ..Caps::default() }, None, Some(Sealer::new(SECRET)), None);
                Arc::get_mut(&mut all).unwrap().boat_url = url;
                *lock(&held) = Some(all.clone());
                Some(all)
            })
        };
        let all = lock(&held).clone().unwrap();
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" })));
        let auth = bearer(&owner["token"]);
        let a = [("Authorization", auth.as_str())];
        let (_, _, made) = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Ada", "title": "Researcher" })));
        let id = made["id"].as_str().unwrap().to_string();
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert!(overview["computers"].is_null() && overview["rivets"][0]["computer"].is_null(), "with no key yet, nothing changes for Rivets");
        let (status, _, page) = call(&addr, "GET", "/api/v1/computers", &a, None);
        assert_eq!((status, page["where"].clone(), page["boat"]["key"].clone(), page["boat"]["sealing"].clone(), page["server"]["available"].clone()), (200, Value::Null, json!(false), json!(true), json!(false)));

        // A phone can't see or change it.
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        let phone_auth = bearer(&phone["token"]);
        assert_eq!(call(&addr, "PUT", "/api/v1/computers/boat-key", &[("Authorization", phone_auth.as_str())], Some(json!({ "key": BOAT_KEY }))).0, 403);
        assert_eq!(call(&addr, "GET", "/api/v1/computers", &[("Authorization", phone_auth.as_str())], None).0, 403);

        let (status, _, why) = call(&addr, "PUT", "/api/v1/computers/boat-key", &a, Some(json!({ "key": "boat_not_the_right_one" })));
        assert_eq!((status, why["error"].as_str().unwrap_or_default()), (400, "Boat didn't accept this key. Check that all of it was copied, or make a new one with the command above."));
        let (status, _, why) = call(&addr, "PUT", "/api/v1/computers/boat-key", &a, Some(json!({ "key": "sk-something-else" })));
        assert_eq!((status, why["error"].as_str().unwrap_or_default()), (400, "That doesn't look like a Boat key: a key starts with boat_."));
        assert!(!data.join(BOAT_KEY_FILE).exists(), "a key Boat refused isn't kept");
        let (status, _, page) = call(&addr, "PUT", "/api/v1/computers/boat-key", &a, Some(json!({ "key": format!(" {BOAT_KEY}\n") })));
        assert_eq!((status, page["where"].as_str(), page["boat"]["key"].as_bool()), (200, Some("boat"), Some(true)));
        assert!(!page.to_string().contains(BOAT_KEY));
        let (_, _, page) = call(&addr, "GET", "/api/v1/computers", &a, None);
        assert!(!page.to_string().contains(BOAT_KEY), "no route sends the key back");
        assert!(files_holding(&data, BOAT_KEY).is_empty(), "the key is sealed at rest: {:?}", files_holding(&data, BOAT_KEY));
        assert_eq!(call(&addr, "POST", "/api/v1/computers/boat-key/test", &a, None).0, 200);

        let (status, _, _) = call(&addr, "PATCH", &format!("/api/v1/riveting/rivets/{id}"), &a, Some(json!({ "computer": { "on": true } })));
        assert_eq!(status, 204);
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert_eq!(overview["rivets"][0]["computer"]["where"], "boat");
        assert_eq!((overview["computers"]["where"].as_str(), overview["computers"]["memory_mb"].as_u64(), overview["computers"]["keep_alive"].as_bool()), (Some("boat"), Some(4096), Some(true)));
        let instance = std::fs::read_dir(data.join("instances")).unwrap().flatten().next().unwrap().file_name().to_string_lossy().to_string();
        let token = seat(&all, &data, &instance, "p", &id);
        assert_eq!(said(&ask(&all, &token, &[run(1, "ls")])[0]), ("bash -lc ls".to_string(), false));
        let made = fake.sandboxes();
        assert_eq!(made.len(), 1);
        let s = &made[0];
        assert_eq!((s.labels.get(boat::SERVER_LABEL), s.labels.get(boat::RIVET_LABEL), s.inbound.as_str(), s.no_env), (Some(&all.server), Some(&format!("{instance}.{id}")), "boat-only", true));
        assert_eq!(s.state, "ready", "its tool server closing doesn't stop a Boat computer: the next wake would be a start");
        all.sweep();
        assert!(fake.sandbox(&s.id).unwrap().stopped_at.is_some(), "the idle sweep stops it");

        let (status, _, gone) = call(&addr, "DELETE", "/api/v1/computers/boat-key?computers=remove", &a, None);
        assert_eq!((status, gone["removed"].as_u64()), (200, Some(1)));
        assert!(fake.sandboxes().is_empty() && !data.join(BOAT_KEY_FILE).exists());
        let (_, _, overview) = call(&addr, "GET", "/api/v1/riveting", &a, None);
        assert!(overview["computers"].is_null() && overview["rivets"][0]["computer"].is_null(), "with the key gone, it's as it was");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_saved_key_opens_only_with_the_secret_it_was_sealed_with() {
        let data = folder("boat-reopen");
        let fake = FakeBoat::start(BOAT_KEY);
        fake.polls(0);
        let all = at_boat(&data, &fake, Caps::default());
        all.save_boat_key(BOAT_KEY).unwrap();
        assert!(at_boat(&data, &fake, Caps::default()).active(), "the next start of the server opens it");
        let mut other = Computers::assemble(None, &data, Caps::default(), None, Some(Sealer::new("another secret, also long enough")), None);
        Arc::get_mut(&mut other).unwrap().boat_url = fake.url.clone();
        assert!(!other.active());
        assert!(other.owner_json()["boat"]["problem"].as_str().unwrap().contains("BURROW_BUBBLE_SECRET_KEY has changed"));
        let none = Computers::assemble(None, &data, Caps::default(), None, None, None);
        assert_eq!(none.save_boat_key(BOAT_KEY).unwrap_err(), NO_SECRET);
        assert_eq!(all.remove_boat_key(false).unwrap(), 0);
        assert!(!all.active());
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn where_computers_run_is_the_owners_choice_and_this_server_stays_the_default() {
        let data = folder("boat-choice");
        let fake = FakeBoat::start(BOAT_KEY);
        fake.polls(0);
        let local = Arc::new(Fake::new());
        let mut all = Computers::assemble(Some(local.clone()), &data, Caps::default(), None, Some(Sealer::new(SECRET)), None);
        Arc::get_mut(&mut all).unwrap().boat_url = fake.url.clone();
        assert_eq!(all.owner_json()["where"], "server");
        assert_eq!(all.choose(Place::Boat).unwrap_err(), "Add a Boat key first.");
        all.save_boat_key(BOAT_KEY).unwrap();
        assert_eq!(all.owner_json()["where"], "server", "adding a key doesn't move anything");
        let seat = Seat { instance: "i1".into(), person: "p1".into(), rivet: "ada".into(), settings: on() };
        all.enter(&seat).unwrap().wake().unwrap();
        assert_eq!(local.computers().len(), 1);
        all.choose(Place::Boat).unwrap();
        assert!(local.computers().values().all(|c| !c.running), "what ran on this server stops first");
        all.leave("i1.ada");
        all.enter(&seat).unwrap().wake().unwrap();
        assert_eq!((local.computers().len(), fake.sandboxes().len()), (1, 1), "and the Rivet gets a new computer at Boat");
        assert_eq!(std::fs::read_to_string(data.join(PLACE_FILE)).unwrap(), "boat");
        all.remove_boat_key(false).unwrap();
        assert_eq!((all.owner_json()["where"].as_str(), fake.sandboxes().len()), (Some("server"), 1), "without the key it's this server again, and the Boat computer stays there");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn incus_is_a_third_place_with_its_own_cap_and_this_server_stays_the_default() {
        let data = folder("incus-choice");
        let local = Arc::new(Fake::new());
        let incus = Arc::new(Fake::new());
        let caps = Caps { incus_running: 1, wait: Duration::from_millis(50), ..Caps::default() };
        let all = Computers::assemble(Some(local.clone()), &data, caps, None, None, Some((incus.clone(), false)));
        let o = all.owner_json();
        assert_eq!((o["where"].as_str(), o["incus"]["available"].as_bool(), o["incus"]["most"].as_u64(), o["incus"]["vm"].as_bool()), (Some("server"), Some(true), Some(1), Some(false)));
        all.choose(Place::Incus).unwrap();
        assert_eq!(std::fs::read_to_string(data.join(PLACE_FILE)).unwrap(), "incus");
        let ada = Seat { instance: "i1".into(), person: "p1".into(), rivet: "ada".into(), settings: on() };
        all.enter(&ada).unwrap().wake().unwrap();
        assert_eq!((local.computers().len(), incus.computers().len()), (0, 1), "made in Incus");
        assert_eq!(all.status("p1")["where"], "incus");
        assert_eq!(all.rivet_json("i1", "ada", &on())["where"], "incus");
        let kai = Seat { rivet: "kai".into(), ..ada.clone() };
        let full = all.enter(&kai).unwrap_err();
        assert!(full.contains("1 computers at a time in Incus"), "{full}");
        all.leave("i1.ada");
        all.rest("i1.ada");
        assert!(incus.computers().values().all(|c| !c.running), "it sleeps as soon as its tool server closes, as one on this server does");
        // Ada's instance is there, though its Rivets can't be read, so her computer stays.
        std::fs::create_dir_all(data.join("instances/i1")).unwrap();
        let gone = incus.create(&rivet_computer::Spec { server: all.server.clone(), rivet: "i2.gone".into(), settings: on(), image: Image::Plain }).unwrap().id;
        assert_eq!(all.tidy().unwrap(), [gone], "the cleanup pass looks in Incus too");
        all.end("i1", "ada", true);
        assert!(incus.computers().is_empty(), "deleting the Rivet removes its computer in Incus");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_server_without_incus_shows_it_as_not_there_and_cant_choose_it() {
        let data = folder("incus-none");
        let all = Computers::new(Arc::new(Fake::new()), &data, Caps::default(), None);
        assert_eq!(all.owner_json()["incus"]["available"], false);
        assert!(all.choose(Place::Incus).unwrap_err().contains(INCUS_TOKEN_ENV));
        assert_eq!(all.owner_json()["where"], "server");
        assert_eq!(Place::parse("incus"), Some(Place::Incus));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn computers_boat_keeps_a_history_for_are_counted_and_made_again_once_asleep_and_unused() {
        let data = folder("boat-history");
        let fake = FakeBoat::start(BOAT_KEY);
        fake.polls(0);
        let all = at_boat(&data, &fake, Caps { boat_idle: Duration::ZERO, wait: Duration::from_millis(50), ..Caps::default() });
        all.save_boat_key(BOAT_KEY).unwrap();
        let b = Boat::new(BOAT_KEY).at(&fake.url).patience(Duration::from_secs(5), Duration::from_millis(5));
        let spec = |rivet: &str| rivet_computer::Spec { server: all.server.clone(), rivet: format!("i1.{rivet}"), settings: on(), image: Image::Plain };
        // Ada's and Kai's were made before monitoring was turned off, Bo's after. Kai's runs.
        let made: Vec<String> = ["ada", "kai", "bo"].iter().map(|r| b.create(&spec(r)).unwrap().id).collect();
        fake.made_with_monitoring(&made[0]);
        fake.made_with_monitoring(&made[1]);
        b.stop(&made[0]).unwrap();
        b.stop(&made[2]).unwrap();
        assert_eq!(all.owner_json()["boat"]["history"], json!({ "keeping": null, "remaking": false, "problem": null }), "Boat hasn't been asked yet");
        assert_eq!(all.look_history(), Some(2));
        assert_eq!(all.owner_json()["boat"]["history"]["keeping"], 2);
        assert_eq!([all.rivet_json("i1", "ada", &on())["history"].clone(), all.rivet_json("i1", "bo", &on())["history"].clone()], [json!(true), json!(false)], "each Rivet's computer says which it is");
        assert_eq!(all.remake_next(), None, "nothing is made again until the owner asks");
        assert_eq!(fake.requests().iter().filter(|r| r.ends_with("/fork")).count(), 0);

        all.set_remake(true).unwrap();
        assert!(data.join(REMAKE_FILE).is_file() && all.owner_json()["boat"]["history"]["remaking"] == true);
        // Someone has Ada's computer in use here, and Kai's runs at Boat: neither is touched.
        assert!(all.watch("i1", "p1", "ada", &on(), true).is_ok());
        assert_eq!(all.remake_next(), None);
        assert_eq!(fake.requests().iter().filter(|r| r.ends_with("/fork")).count(), 0, "never under a call or a view");
        assert!(lock(&all.history).wanted, "it waits for them");
        all.unwatch("i1", "ada");
        all.sweep();
        assert_eq!(all.remake_next(), None, "and tries again 5 minutes on, not at every sweep");
        lock(&all.history).again = None;
        assert_eq!(all.remake_next(), Some("i1.ada".to_string()));
        assert!(fake.sandbox(&made[0]).is_none(), "the old one is removed");
        let copy = fake.sandboxes().into_iter().find(|s| s.labels.get(boat::RIVET_LABEL).map(String::as_str) == Some("i1.ada")).unwrap();
        assert!(!copy.monitoring && copy.state.starts_with("archiv"));
        assert_eq!((all.owner_json()["boat"]["history"]["keeping"].clone(), all.rivet_json("i1", "ada", &on())["history"].clone()), (json!(1), json!(false)));
        assert_eq!(all.remake_next(), None, "Kai's still runs, so it waits");
        assert!(fake.sandbox(&made[1]).is_some() && lock(&all.history).wanted);

        // While one is being made again, a call for it waits, then says so.
        lock(&all.inner).remaking.insert("i1.kai".into());
        assert_eq!(all.watch("i1", "p1", "kai", &on(), true).err(), Some(Some(REMAKING.to_string())));
        lock(&all.inner).remaking.clear();

        b.stop(&made[1]).unwrap();
        lock(&all.history).again = None;
        assert_eq!(all.remake_next(), Some("i1.kai".to_string()));
        assert_eq!(all.owner_json()["boat"]["history"], json!({ "keeping": 0, "remaking": false, "problem": null }), "with none left, the asking is over");
        assert!(!data.join(REMAKE_FILE).exists());
        assert_eq!(fake.requests().iter().filter(|r| r.ends_with("/fork")).count(), 2);
        assert!(fake.sandbox(&made[2]).is_some(), "Bo's, made without history, is left alone");

        // A copy Boat refuses is said to the owner and tried again later.
        let cy = b.create(&spec("cy")).unwrap().id;
        fake.made_with_monitoring(&cy);
        b.stop(&cy).unwrap();
        all.set_remake(true).unwrap();
        fake.fail_next("POST", "/fork", 403, "api_key_action_forbidden");
        assert_eq!(all.remake_next(), None);
        let page = all.owner_json();
        assert!(page["boat"]["history"]["problem"].is_string() && page["boat"]["history"]["remaking"] == true, "{page}");
        assert!(fake.sandbox(&cy).is_some(), "and the computer is as it was");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn boat_computers_stopped_ten_days_are_kept_alive_unless_their_rivet_is_gone_or_off() {
        let data = folder("keep-alive");
        let fake = FakeBoat::start(BOAT_KEY);
        fake.polls(0);
        let all = at_boat(&data, &fake, Caps::default());
        all.save_boat_key(BOAT_KEY).unwrap();
        let riveting = data.join("instances/i1/riveting");
        std::fs::create_dir_all(&riveting).unwrap();
        let mut desk = rivet_team::desk::Desk::empty();
        for name in ["Ada", "Kai", "Bo", "Cy"] {
            desk.add(rivet_team::desk::NewRivet { name: name.into(), title: "Researcher".into(), ..Default::default() }).unwrap();
        }
        let ids: Vec<String> = desk.rivets.iter().map(|r| r.id.clone()).collect();
        desk.rivets[0].computer.on = true;
        desk.rivets[2].computer.on = true;
        desk.rivets[3].computer.on = true;
        desk.rivets[3].archived = true;
        rivet_team::store::write_data(&desk, &riveting).unwrap();
        let b = Boat::new(BOAT_KEY).at(&fake.url).patience(Duration::from_secs(5), Duration::from_millis(5));
        let spec = |rivet: &str| rivet_computer::Spec { server: all.server.clone(), rivet: format!("i1.{rivet}"), settings: on(), image: Image::Plain };
        // Ada: due. Kai: computer off. Bo: stopped 3 days ago. Cy: archived. A Rivet that's gone.
        let made: Vec<String> = [ids[0].as_str(), &ids[1], &ids[2], &ids[3], "gone"].iter().map(|r| b.create(&spec(r)).unwrap().id).collect();
        for (id, days) in made.iter().zip([11, 11, 3, 11, 11]) {
            b.stop(id).unwrap();
            fake.stopped_days_ago(id, days);
        }
        assert_eq!(all.keep_alive(), [format!("i1.{}", ids[0])]);
        let starts: Vec<u32> = made.iter().map(|id| fake.sandbox(id).unwrap().starts).collect();
        assert_eq!(starts, [2, 1, 1, 1, 1], "only Ada's was woken");
        assert!(fake.sandbox(&made[0]).unwrap().stopped_at.is_some_and(|t| t > crate::http::now() - 60), "and stopped again");
        let kept = all.rivet_json("i1", &ids[0], &on())["kept"].as_i64().unwrap();
        assert!(kept > crate::http::now() - 60);
        assert!(std::fs::read_to_string(data.join(KEPT_FILE)).unwrap().contains(&format!("i1.{}\t{kept}", ids[0])));
        assert!(all.keep_alive().is_empty(), "not again until it has been stopped 10 days more");
        all.set_keep_alive(false).unwrap();
        fake.stopped_days_ago(&made[0], 11);
        assert!(all.keep_alive().is_empty(), "the owner turned it off");
        assert_eq!(all.owner_json()["boat"]["keep_alive"], false);
        let _ = std::fs::remove_dir_all(&data);
    }
}
