//! The engine commands on the server: installing claude, codex and grok into the data folder's
//! `tools`, and signing a person in with each command's own sign-in for computers with no browser.
//!
//! OpenCode is installed too, from its own releases (see `OPENCODE`), and has no sign-in: a
//! person gives it a key for a model service instead.
//!
//! Nothing is baked into the image. Install fetches the command's Linux build from its vendor's
//! own package on the npm registry (the file `npm install` would unpack, with no Node), checks it
//! against the registry's SHA-512, unpacks it with `tar` and links it as `tools/bin/NAME`, which is
//! on the image's `PATH`. Signing in runs `claude auth login`, `codex login --device-auth` or
//! `grok login --device-auth` with its folder set to the person's `signins/NAME`, sends the link
//! and code it prints to the person's devices, and passes back a code the person pastes. The
//! sign-in file is the command's own; the server never reads it.

use crate::auth::Error;
use crate::riveting::Events;
use rivet_engine::Protocol;
use rivet_team::providers::{Providers, catalog, id, label};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

pub const ALL: [Protocol; 4] = rivet_team::providers::ALL;

/// OpenCode's build, which comes from its releases on GitHub rather than npm, where the name
/// still holds the 1.x line a Rivet can't use. The version is pinned, and each download is
/// checked against the SHA-256 GitHub lists for it, taken when it was pinned. To move to a new
/// version, change all three together. The x64 build is the one for processors without AVX2 too.
const OPENCODE: (&str, [(&str, &str, &str); 2]) = ("2.4.4", [("x64", "opencode-linux-x64-baseline.tar.gz", "c70a43cb2fbbf9724aaba2c7fa47124f5af434f382083fab01508e08ed51c93c"), ("arm64", "opencode-linux-arm64.tar.gz", "dabc62db332545a43a8fa176fefd99294527ddf44d882772a6a9b527430a2e9a")]);

const REGISTRY: &str = "https://registry.npmjs.org";

/// How long a sign-in may wait for the person before it's ended.
const SIGN_IN_LIFE: Duration = Duration::from_secs(15 * 60);

pub fn parse(engine: &str) -> Option<Protocol> {
    ALL.into_iter().find(|p| id(*p) == engine)
}

/// The person's sign-in for an engine: the folder its own login writes, and every Rivet of
/// theirs reads.
pub fn sign_in_folder(signins: &Path, p: Protocol) -> PathBuf {
    signins.join(id(p))
}

/// Whether the command's own sign-in file is there. Only its presence is checked.
pub fn signed_in(signins: &Path, p: Protocol) -> bool {
    // OpenCode has no sign-in of its own: a key for a model service stands in for one.
    if p == Protocol::OpenCode {
        return crate::services::any_key(signins);
    }
    let file = if p == Protocol::Claude { ".credentials.json" } else { "auth.json" };
    sign_in_folder(signins, p).join(file).is_file()
}

/// A provider's models as the pickers and the Providers page read them: whether each is on, and
/// why it can't be turned off when it can't.
pub fn models(p: Protocol, providers: &Providers) -> Value {
    // Where the models are picked from a service's list, the ones here are the ones turned on.
    let all: Vec<&rivet_team::providers::Model> = if rivet_team::providers::picked(p) { providers.offered(p).collect() } else { catalog(p).iter().collect() };
    json!(all.iter().map(|m| json!({ "id": m.id, "name": m.name, "older": m.older, "reasoning": m.reasoning, "tools": m.tools, "on": providers.model_on(p, m.id), "locked": providers.locked(p, m.id) })).collect::<Vec<_>>())
}

/// A sign-in that is running: the command, and where a pasted code goes.
struct SignIn {
    child: Mutex<Child>,
    stdin: Mutex<Option<ChildStdin>>,
}

impl SignIn {
    fn kill(&self) {
        let _ = lock(&self.child).kill();
    }
}

pub struct Engines {
    tools: PathBuf,
    installing: Mutex<BTreeSet<&'static str>>,
    signing: Mutex<HashMap<(PathBuf, &'static str), Arc<SignIn>>>,
    /// Every instance's event stream, told when an engine is installed.
    listeners: Mutex<Vec<Weak<Events>>>,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Engines {
    pub fn new(tools: PathBuf) -> Engines {
        Engines { tools, installing: Mutex::new(BTreeSet::new()), signing: Mutex::new(HashMap::new()), listeners: Mutex::new(Vec::new()) }
    }

    /// The folder the engines are installed in, which a confined engine still reads.
    pub fn folder(&self) -> &Path {
        &self.tools
    }

    pub fn listen(&self, events: &Arc<Events>) {
        lock(&self.listeners).push(Arc::downgrade(events));
    }

    fn tell(&self, event: Value) {
        let mut listeners = lock(&self.listeners);
        listeners.retain(|l| {
            l.upgrade().is_some_and(|e| {
                e.send(event.clone());
                true
            })
        });
    }

    /// The installed command, when there is one.
    pub fn program(&self, p: Protocol) -> Option<PathBuf> {
        let link = self.tools.join("bin").join(id(p));
        link.exists().then_some(link)
    }

    pub fn first_installed(&self) -> Option<Protocol> {
        ALL.into_iter().find(|p| self.program(*p).is_some())
    }

    /// The version installed, from the folder `tools/bin/NAME` points into.
    pub fn version(&self, p: Protocol) -> Option<String> {
        let target = std::fs::read_link(self.tools.join("bin").join(id(p))).ok()?;
        let target = if target.is_absolute() { target } else { self.tools.join("bin").join(target) };
        let rest = target.strip_prefix(self.tools.join(id(p))).or_else(|_| target.strip_prefix(self.tools.join("bin/..").join(id(p)))).ok()?;
        rest.components().next().map(|c| c.as_os_str().to_string_lossy().into_owned())
    }

    fn status_of(&self, signins: &Path, p: Protocol, providers: &Providers) -> Value {
        let signing = lock(&self.signing).contains_key(&(signins.to_path_buf(), id(p)));
        json!({
            "id": id(p),
            "name": label(p),
            "installed": self.program(p).is_some(),
            "version": self.version(p),
            "installing": lock(&self.installing).contains(id(p)),
            "signed_in": signed_in(signins, p),
            "signing_in": signing,
            "models": models(p, providers),
            "services": if rivet_team::providers::picked(p) { crate::services::status(signins) } else { Value::Null },
        })
    }

    pub fn status(&self, signins: &Path, providers: &Providers) -> Value {
        Value::Array(ALL.into_iter().map(|p| self.status_of(signins, p, providers)).collect())
    }

    /// Installs the newest build of an engine, or updates it, on a thread of its own. Every
    /// instance hears when it's done.
    pub fn install(self: &Arc<Self>, p: Protocol) -> Result<(), Error> {
        if !lock(&self.installing).insert(id(p)) {
            return Err(Error::Conflict(format!("{} is already being installed.", label(p))));
        }
        self.tell(json!({ "type": "engine", "engine": id(p), "installing": true }));
        let me = self.clone();
        std::thread::spawn(move || {
            let result = fetch(&me.tools, p);
            lock(&me.installing).remove(id(p));
            match result {
                Ok(version) => me.tell(json!({ "type": "engine", "engine": id(p), "installing": false, "installed": true, "version": version })),
                Err(why) => {
                    eprintln!("Burrow Bubble: installing {} failed: {why}", id(p));
                    me.tell(json!({ "type": "engine", "engine": id(p), "installing": false, "installed": me.program(p).is_some(), "error": why }));
                }
            }
        });
        Ok(())
    }

    /// Starts the engine's own sign-in for one person, replacing one already running. What it
    /// prints goes to that person's devices as `sign-in` events.
    pub fn sign_in(self: &Arc<Self>, signins: &Path, p: Protocol, events: Arc<Events>) -> Result<(), Error> {
        if p == Protocol::OpenCode {
            return Err(Error::Conflict("OpenCode has no sign-in of its own. Add a key for its model service instead.".into()));
        }
        let program = self.program(p).ok_or_else(|| Error::Conflict(format!("Install {} on the server first.", label(p))))?;
        let key = (signins.to_path_buf(), id(p));
        if let Some(old) = lock(&self.signing).remove(&key) {
            old.kill();
        }
        let folder = sign_in_folder(signins, p);
        crate::store::make_private_dir(&folder).map_err(Error::Internal)?;
        let mut cmd = Command::new(&program);
        cmd.args(if p == Protocol::Claude { &["auth", "login"][..] } else { &["login", "--device-auth"][..] });
        cmd.env_clear().env("PATH", std::env::var_os("PATH").unwrap_or_default()).env("HOME", &folder).env("NO_COLOR", "1").env("TERM", "dumb").current_dir(&folder);
        match p {
            Protocol::Claude => cmd.env("CLAUDE_CONFIG_DIR", &folder).env("CLAUDE_SECURESTORAGE_CONFIG_DIR", &folder),
            Protocol::Codex => cmd.env("CODEX_HOME", &folder),
            Protocol::Grok => cmd.env("GROK_HOME", &folder).env("GROK_AUTH_PATH", folder.join("auth.json")),
            Protocol::OpenCode => &mut cmd,
        };
        let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| Error::Internal(format!("starting {}'s sign-in: {e}", id(p))))?;
        let pipes = [child.stdout.take().map(|o| Box::new(o) as Box<dyn Read + Send>), child.stderr.take().map(|e| Box::new(e) as Box<dyn Read + Send>)];
        let job = Arc::new(SignIn { stdin: Mutex::new(child.stdin.take()), child: Mutex::new(child) });
        lock(&self.signing).insert(key.clone(), job.clone());
        events.send(json!({ "type": "sign-in", "engine": id(p), "state": "starting" }));
        let said = Arc::new(Mutex::new((String::new(), Value::Null)));
        let readers: Vec<_> = pipes
            .into_iter()
            .flatten()
            .map(|mut pipe| {
                let (said, events) = (said.clone(), events.clone());
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    while let Ok(n) = pipe.read(&mut buf) {
                        if n == 0 {
                            break;
                        }
                        let mut s = lock(&said);
                        s.0.push_str(&plain(&String::from_utf8_lossy(&buf[..n])));
                        let found = prompt(&s.0);
                        if found != s.1 && !found["url"].is_null() {
                            s.1 = found.clone();
                            let mut event = json!({ "type": "sign-in", "engine": id(p), "state": "waiting" });
                            event.as_object_mut().expect("an object").extend(found.as_object().cloned().unwrap_or_default());
                            events.send(event);
                        }
                    }
                })
            })
            .collect();
        let me = self.clone();
        let signins = signins.to_path_buf();
        std::thread::spawn(move || {
            let started = Instant::now();
            let ok = loop {
                if let Ok(Some(status)) = lock(&job.child).try_wait() {
                    break status.success();
                }
                if started.elapsed() > SIGN_IN_LIFE {
                    job.kill();
                }
                std::thread::sleep(Duration::from_millis(250));
            };
            for r in readers {
                let _ = r.join();
            }
            {
                let mut signing = lock(&me.signing);
                if signing.get(&key).is_some_and(|j| Arc::ptr_eq(j, &job)) {
                    signing.remove(&key);
                }
            }
            let done = ok && signed_in(&signins, p);
            let mut event = json!({ "type": "sign-in", "engine": id(p), "state": if done { "done" } else { "failed" } });
            if !done {
                let text = lock(&said).0.clone();
                let tail: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
                event["text"] = Value::String(tail[tail.len().saturating_sub(4)..].join("\n"));
            }
            events.send(event);
            events.send(json!({ "type": "engine", "engine": id(p), "signed_in": signed_in(&signins, p) }));
        });
        Ok(())
    }

    /// Passes a code the person pasted to the sign-in that asked for it.
    pub fn code(&self, signins: &Path, p: Protocol, code: &str) -> Result<(), Error> {
        let code = code.trim();
        if code.is_empty() || code.len() > 4096 || code.contains(['\n', '\r']) {
            return Err(Error::BadRequest("Paste the code the sign-in page showed.".into()));
        }
        let job = lock(&self.signing).get(&(signins.to_path_buf(), id(p))).cloned().ok_or_else(|| Error::Conflict(format!("{} isn't signing in. Start the sign-in again.", label(p))))?;
        let mut stdin = lock(&job.stdin);
        let pipe = stdin.as_mut().ok_or_else(|| Error::Conflict("That sign-in already has its code.".into()))?;
        pipe.write_all(format!("{code}\n").as_bytes()).and_then(|_| pipe.flush()).map_err(|_| Error::Conflict(format!("{}'s sign-in ended. Start it again.", label(p))))?;
        stdin.take();
        Ok(())
    }

    /// Ends a sign-in that is running, and removes the person's sign-in for that engine.
    pub fn sign_out(&self, signins: &Path, p: Protocol) -> Result<(), Error> {
        if let Some(job) = lock(&self.signing).remove(&(signins.to_path_buf(), id(p))) {
            job.kill();
        }
        let folder = sign_in_folder(signins, p);
        for file in [".credentials.json", "auth.json"] {
            match std::fs::remove_file(folder.join(file)) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(Error::Internal(format!("signing out of {}: {e}", id(p)))),
                _ => {}
            }
        }
        Ok(())
    }
}

/// What a sign-in has asked for so far: the page to open, a code to confirm there, and whether
/// it waits for a code pasted back.
fn prompt(text: &str) -> Value {
    let url = text.split_whitespace().find(|w| w.starts_with("https://")).map(str::to_string);
    let code = text.lines().map(str::trim).find(|l| {
        let parts: Vec<&str> = l.split('-').collect();
        parts.len() == 2 && parts.iter().all(|p| (4..=6).contains(&p.len()) && p.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()))
    });
    json!({ "url": url, "code": code, "needs_code": text.contains("Paste code") })
}

/// Text with terminal colors and links taken out.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '\u{1b}' => match it.next() {
                Some('[') => {
                    for c in it.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    while let Some(c) = it.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && it.next_if_eq(&'\\').is_some()) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' | '\u{7}' => {}
            c => out.push(c),
        }
    }
    out
}

/// The npm package an engine's Linux build is in, and the platform package for this processor.
/// None for OpenCode, which isn't installed from npm.
fn packages(p: Protocol, arch: &str) -> Option<(&'static str, String)> {
    let main = match p {
        Protocol::Claude => "@anthropic-ai/claude-code",
        Protocol::Codex => "@openai/codex",
        Protocol::Grok => "@xai-official/grok",
        Protocol::OpenCode => return None,
    };
    Some((main, format!("{main}-linux-{arch}")))
}

/// Where a build is downloaded from, and the sum it must match: npm's SHA-512, or a pinned SHA-256.
fn download(p: Protocol, arch: &str) -> Result<(String, String, String), String> {
    let Some((main, plat)) = packages(p, arch) else {
        let (version, builds) = OPENCODE;
        let (_, file, sum) = builds.into_iter().find(|b| b.0 == arch).ok_or("no build for this processor")?;
        return Ok((version.to_string(), format!("https://github.com/anomalyco/opencode/releases/download/v{version}/{file}"), sum.to_string()));
    };
    let latest = get_json(&format!("{}/latest", registry(main)))?;
    let spec = latest["optionalDependencies"][&plat].as_str().ok_or_else(|| format!("{main} has no Linux build for this processor"))?;
    let (name, version) = platform(spec, &plat, main)?;
    let meta = get_json(&format!("{}/{version}", registry(&name)))?;
    let url = meta["dist"]["tarball"].as_str().filter(|u| u.starts_with(&format!("{REGISTRY}/"))).ok_or("the registry gave no download")?;
    let integrity = meta["dist"]["integrity"].as_str().filter(|i| i.starts_with("sha512-")).ok_or("the registry gave no SHA-512")?;
    Ok((version, url.to_string(), integrity.to_string()))
}

/// The SHA-256 of a file, in hex.
fn sha256(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    Ok(ring::digest::digest(&ring::digest::SHA256, &bytes).as_ref().iter().map(|b| format!("{b:02x}")).collect())
}

/// The package and version a main package's `optionalDependencies` entry names: a plain version,
/// or `npm:NAME@VERSION` for a build published under the main package's own name.
fn platform(spec: &str, plat: &str, main: &str) -> Result<(String, String), String> {
    let (name, version) = match spec.strip_prefix("npm:") {
        Some(s) => s.rsplit_once('@').map(|(n, v)| (n.to_string(), v.to_string())).ok_or("an unreadable package")?,
        None => (plat.to_string(), spec.to_string()),
    };
    if (name != plat && name != main) || version.is_empty() || !version.chars().all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c)) {
        return Err(format!("an unexpected package, {name}@{version}"));
    }
    Ok((name, version))
}

fn registry(name: &str) -> String {
    format!("{REGISTRY}/{}", name.replace('/', "%2f"))
}

fn run(cmd: &mut Command, what: &str) -> Result<Vec<u8>, String> {
    let out = cmd.stdin(Stdio::null()).output().map_err(|e| format!("{what}: {e}"))?;
    if out.status.success() { Ok(out.stdout) } else { Err(format!("{what}: {}", String::from_utf8_lossy(&out.stderr).trim())) }
}

fn get_json(url: &str) -> Result<Value, String> {
    let body = run(Command::new("curl").args(["-fsSL", "--max-time", "60", url]), "asking the npm registry")?;
    serde_json::from_slice(&body).map_err(|e| format!("reading the npm registry's answer: {e}"))
}

/// Bytes as standard base64, with padding.
pub(crate) fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16 | (*chunk.get(1).unwrap_or(&0) as u32) << 8 | *chunk.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

/// Standard base64 back to bytes. None when it isn't base64.
pub(crate) fn unbase64(text: &str) -> Option<Vec<u8>> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let text = text.trim_end_matches('=').as_bytes();
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.chunks(4) {
        let n = chunk.iter().try_fold(0u32, |n, c| Some(n << 6 | value(*c)? as u32))? << (6 * (4 - chunk.len()));
        let bytes = [(n >> 16) as u8, (n >> 8) as u8, n as u8];
        match chunk.len() {
            4 => out.extend_from_slice(&bytes),
            3 => out.extend_from_slice(&bytes[..2]),
            2 => out.push(bytes[0]),
            _ => return None,
        }
    }
    Some(out)
}

/// The SHA-512 of a file, as npm writes it in `integrity`.
fn sha512(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA512);
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        ctx.update(&buf[..n]);
    }
    Ok(format!("sha512-{}", base64(ctx.finish().as_ref())))
}

/// Downloads, checks and unpacks the newest build, then points `tools/bin/NAME` at it and
/// removes the builds before it. Returns the version.
fn fetch(tools: &Path, p: Protocol) -> Result<String, String> {
    let arch = match std::env::consts::ARCH {
        "x86_64" => "x64",
        "aarch64" => "arm64",
        other => return Err(format!("{} has no build for {other} processors.", label(p))),
    };
    let (version, url, sum) = download(p, arch)?;
    let home = tools.join(id(p));
    std::fs::create_dir_all(&home).map_err(|e| e.to_string())?;
    let tgz = home.join(format!(".{version}.tgz"));
    let partial = home.join(format!(".{version}.partial"));
    let _ = std::fs::remove_dir_all(&partial);
    std::fs::create_dir_all(&partial).map_err(|e| e.to_string())?;
    let unpacked = (|| {
        run(Command::new("curl").args(["-fsSL", "--max-time", "900", "-o"]).arg(&tgz).arg(&url), "downloading")?;
        if sum.starts_with("sha512-") {
            if sha512(&tgz)? != sum {
                return Err("the download didn't match the registry's SHA-512, so it wasn't installed".to_string());
            }
        } else if sha256(&tgz)? != sum {
            return Err("the download didn't match the SHA-256 it was pinned to, so it wasn't installed".to_string());
        }
        let mut tar = Command::new("tar");
        tar.arg("-xzf").arg(&tgz).arg("-C").arg(&partial);
        if p == Protocol::Codex {
            // The package also carries a voice helper and its libraries, which Rivets don't use.
            tar.args(["--wildcards", "*/bin/*", "*/codex-resources/bwrap"]);
        }
        run(&mut tar, "unpacking")?;
        let bin = match p {
            Protocol::Claude => PathBuf::from("package/claude"),
            Protocol::Codex => std::fs::read_dir(partial.join("package/vendor")).map_err(|e| e.to_string())?.flatten().map(|d| Path::new("package/vendor").join(d.file_name()).join("bin/codex")).find(|b| partial.join(b).is_file()).ok_or("the package has no codex program")?,
            Protocol::Grok => {
                // Its npm package ships the program compressed, for its install script to unpack.
                run(Command::new("brotli").args(["-d", "-f", "-o"]).arg(partial.join("package/bin/grok")).arg(partial.join("package/bin/grok.br")), "unpacking grok")?;
                std::fs::remove_file(partial.join("package/bin/grok.br")).map_err(|e| e.to_string())?;
                PathBuf::from("package/bin/grok")
            }
            // Its archive is the one program.
            Protocol::OpenCode => PathBuf::from("opencode"),
        };
        std::fs::set_permissions(partial.join(&bin), std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| e.to_string())?;
        run(Command::new(partial.join(&bin)).arg("--version"), "checking the program runs")?;
        Ok(bin)
    })();
    let _ = std::fs::remove_file(&tgz);
    let bin = unpacked.inspect_err(|_| {
        let _ = std::fs::remove_dir_all(&partial);
    })?;
    let dir = home.join(&version);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&partial, &dir).map_err(|e| e.to_string())?;
    let links = tools.join("bin");
    std::fs::create_dir_all(&links).map_err(|e| e.to_string())?;
    let fresh = links.join(format!(".{}.new", id(p)));
    let _ = std::fs::remove_file(&fresh);
    std::os::unix::fs::symlink(dir.join(&bin), &fresh).map_err(|e| e.to_string())?;
    std::fs::rename(&fresh, links.join(id(p))).map_err(|e| e.to_string())?;
    for old in std::fs::read_dir(&home).map_err(|e| e.to_string())?.flatten() {
        if old.file_name() != version.as_str() {
            let _ = std::fs::remove_dir_all(old.path());
        }
    }
    Ok(version)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_npms_integrity() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        for s in [&b""[..], b"f", b"fo", b"foo", b"foob", &[0, 255, 128, 7, 9]] {
            assert_eq!(unbase64(&base64(s)).unwrap(), s);
        }
        assert!(unbase64("no!").is_none());
        assert_eq!(base64(ring::digest::digest(&ring::digest::SHA512, b"abc").as_ref()), "3a81oZNherrMQXNJriBBMRLm+k6JqX6iCp7u5ktV05ohkpkqJ0/BqDa6PCOj/uu9RU1EI2Q86A4qmslPpUyknw==");
    }

    #[test]
    fn a_platform_build_is_its_own_package_or_the_main_one_under_npm() {
        assert_eq!(platform("2.1.334", "@anthropic-ai/claude-code-linux-x64", "@anthropic-ai/claude-code").unwrap(), ("@anthropic-ai/claude-code-linux-x64".into(), "2.1.334".into()));
        assert_eq!(platform("npm:@openai/codex@0.173.0-linux-x64", "@openai/codex-linux-x64", "@openai/codex").unwrap(), ("@openai/codex".into(), "0.173.0-linux-x64".into()));
        assert!(platform("npm:@evil/thing@1.0.0", "@openai/codex-linux-x64", "@openai/codex").is_err());
        assert!(platform("1.0.0/../../x", "@a/b-linux-x64", "@a/b").is_err());
    }

    #[test]
    fn a_sign_in_prompt_is_read_from_what_each_command_prints() {
        let codex = plain("Follow these steps\n1. Open this link\n   \u{1b}[94mhttps://auth.openai.com/codex/device\u{1b}[0m\n2. Enter this one-time code \u{1b}[90m(expires in 15 minutes)\u{1b}[0m\n   \u{1b}[94mEE6S-JNXQP\u{1b}[0m\n");
        assert_eq!(prompt(&codex), json!({ "url": "https://auth.openai.com/codex/device", "code": "EE6S-JNXQP", "needs_code": false }));
        let claude = plain("Opening browser to sign in…\r\nIf the browser didn't open, visit:\n\u{1b}]8;;https://claude.ai/oauth/authorize?x=1\u{7}https://claude.ai/oauth/authorize?x=1\u{1b}]8;;\u{7}\nPaste code here if prompted > ");
        assert_eq!(prompt(&claude), json!({ "url": "https://claude.ai/oauth/authorize?x=1", "code": null, "needs_code": true }));
        let grok = plain("To sign in, open this URL in your browser:\n  https://accounts.x.ai/oauth2/device?user_code=FM9H-CN23\nConfirm this code in your browser:\n  FM9H-CN23\n");
        assert_eq!(prompt(&grok), json!({ "url": "https://accounts.x.ai/oauth2/device?user_code=FM9H-CN23", "code": "FM9H-CN23", "needs_code": false }));
    }

    /// Downloads OpenCode's pinned build for this processor (about 130 MB), so it only runs when
    /// asked for: cargo test -p burrow-bubble the_pinned_opencode -- --ignored
    #[test]
    #[ignore]
    fn the_pinned_opencode_downloads_matches_its_sum_and_runs() {
        let tools = std::env::temp_dir().join(format!("burrow-bubble-opencode-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tools);
        assert_eq!(fetch(&tools, Protocol::OpenCode).as_deref(), Ok(OPENCODE.0));
        let engines = Engines::new(tools.clone());
        assert_eq!(engines.version(Protocol::OpenCode).as_deref(), Some(OPENCODE.0));
        assert!(rivet_engine::Engine::opencode().program(engines.program(Protocol::OpenCode).unwrap()).installed());
        let _ = std::fs::remove_dir_all(&tools);
    }

    #[test]
    fn opencode_comes_from_its_pinned_release_and_the_others_from_npm() {
        let (version, url, sum) = download(Protocol::OpenCode, "arm64").unwrap();
        assert_eq!((version.as_str(), url.as_str(), sum.len()), ("2.4.4", "https://github.com/anomalyco/opencode/releases/download/v2.4.4/opencode-linux-arm64.tar.gz", 64));
        assert!(download(Protocol::OpenCode, "x64").unwrap().1.ends_with("/opencode-linux-x64-baseline.tar.gz"));
        assert!(download(Protocol::OpenCode, "riscv64").is_err());
        assert_eq!(packages(Protocol::Grok, "x64"), Some(("@xai-official/grok", "@xai-official/grok-linux-x64".to_string())));
    }
}
