//! Burrow Bubble: the Rivet server you host yourself.
//!
//! `burrow-bubble serve` runs the server; `burrow-bubble health` asks a running one whether it's up,
//! for Docker's health check. This first version sets up the owner, pairs devices and keeps
//! their tokens; the apps' features (Riveting, sync, calendars) come in later versions, each
//! as a module beside `auth` with its routes in `http`.

mod agents;
mod ai;
mod app;
mod auth;
mod board;
mod bookmarks;
mod cal_accounts;
mod calendar;
mod composio;
mod computer_files;
mod computers;
mod conflicts;
mod dav;
mod engines;
mod favicons;
mod folders;
mod home;
mod http;
mod integrations;
mod look;
mod mcp;
mod note_links;
mod notes;
mod people;
mod picture;
mod push;
mod riveting;
mod routines;
mod screen;
mod secrets;
mod services;
mod settings;
mod shares;
mod shell_profiles;
mod store;
mod terminal;
mod todos;

use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const DEFAULT_LISTEN: &str = "127.0.0.1:8080";

const HELP: &str = "Burrow Bubble, the Rivet server you host yourself

Usage:
  burrow-bubble serve [--data FOLDER] [--listen ADDRESS:PORT]
  burrow-bubble health [--listen ADDRESS:PORT]
  burrow-bubble reset-owner-pairing [--data FOLDER]
  burrow-bubble --version

serve     Runs the server. The first time, it prints a setup code to its log: open the
          server's address and enter it to become the owner. The code is 24 letters and
          works for 30 minutes.
health    Exits 0 when the server on this machine answers, 1 when it doesn't.
reset-owner-pairing
          Prints a code that pairs a new computer as the owner's, for when the owner
          can't reach a paired computer. Run it where the server runs (in Docker, with
          docker exec), with the same data folder. The code works for 10 minutes, and the
          owner's other devices stay paired.

--data    Where the server keeps everything (BURROW_BUBBLE_DATA; by default
          ~/.local/share/burrow-bubble). Back up this folder.
--listen  The address and port to listen on (BURROW_BUBBLE_LISTEN; by default 127.0.0.1:8080).
          Put HTTPS in front of it: Coolify's proxy, Caddy, or tailscale serve.
--trusted-proxies
          How many proxies stand in front of the server (BURROW_BUBBLE_TRUSTED_PROXIES; by
          default 0). Wrong pairing, setup and invite codes lock out the address they came
          from; with a proxy in front, set 1 so that address is read from X-Forwarded-For.
          Never set it without a proxy, or a client could claim any address.

BURROW_BUBBLE_SETUP_TOKEN
          A setup code of your own, at least 20 letters and digits, used instead of the one
          printed to the log. It works until the server has an owner.
BURROW_BUBBLE_SHORT_SETUP_CODE
          1 prints a six-digit setup code instead, as earlier versions did: easier to type,
          and easier to guess.
BURROW_BUBBLE_ATTACHMENT_MB
          The biggest file a message to a Rivet may carry, in MB (by default 25).
BURROW_BUBBLE_REQUIRE_CONFINEMENT
          Whether Rivets' providers start where the server can't wall them off from the rest
          of its data (Linux 5.13 or later with Landlock). 1: never. 0: always. Unset: only
          while the server holds one person's data.
BURROW_BUBBLE_SECRET_KEY
          A long random secret the server seals integration keys with. Without it the server
          keeps no keys. Keep it out of the data folder, and keep it: changing it loses the keys.
BURROW_BUBBLE_COMPUTERS_SOCKET
          The rootless Podman socket of the machine the server runs on, so Rivets can have
          computers of their own there. Without it no Rivet has a computer. Never give it a
          Docker socket or a Podman that runs as root. compose.computers.yaml sets it.
BURROW_BUBBLE_COMPUTERS_OPEN_NETWORK
          1 to give out computers on this server even when they reach its private network
          (local addresses, other containers, a cloud's metadata address). The server checks
          at start; the README's firewall rule closes it.
BURROW_BUBBLE_COMPUTERS_RUNNING
          How many computers run at once (by default 2). The next one waits for one to stop.
BURROW_BUBBLE_COMPUTER_MEMORY_MB, BURROW_BUBBLE_COMPUTER_CPUS
          The most memory and processors one computer gets (by default 2048 and 2).
BURROW_BUBBLE_COMPUTER_DISK_GB
          The biggest home folder one computer keeps, in GB (by default 20). One that grows
          past it is stopped. 4096 lets each Rivet's own size stand, as before.
BURROW_BUBBLE_INCUS_TOKEN
          A trust token from your Incus, made for one restricted project, so Rivets can have
          computers there. Used once to join it; a certificate with more power is refused.
BURROW_BUBBLE_INCUS_RUNNING, BURROW_BUBBLE_INCUS_IMAGE, BURROW_BUBBLE_INCUS_PROJECT, BURROW_BUBBLE_INCUS_VM
          How many run at once in Incus (2), its image (images:debian/12), its project
          (rivet-computers), and 1 for virtual machines instead of containers.
BURROW_BUBBLE_ACTIVEPIECES_URL
          Where Activepieces runs beside the server, as an https address, so the Rivets can use
          its apps. compose.activepieces.yaml sets it.
BURROW_BUBBLE_CALDAV_PRIVATE
          1 lets CalDAV accounts the server syncs be on private addresses, such as a Radicale
          on your own network. Without it the server reaches only public ones for them.
BURROW_BUBBLE_INTEGRATIONS_PRIVATE
          1 lets an integration's MCP server be on this machine or your own network, by
          address (localhost, 192.168.1.5). Without it they're refused.
";

fn main() {
    let old = carry_old_env();
    secrets::take();
    let args: Vec<String> = std::env::args().skip(1).collect();
    if !old.is_empty() && args.first().is_some_and(|a| a == "serve") {
        eprintln!("Burrow Bubble was called Rivet Cloud. These settings still use the old names and work for now: {}. Rename each to start with BURROW_BUBBLE_ instead.", old.join(", "));
    }
    let flag = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let listen = flag("--listen").or_else(|| std::env::var("BURROW_BUBBLE_LISTEN").ok()).unwrap_or_else(|| DEFAULT_LISTEN.to_string());
    let result = match args.first().map(String::as_str) {
        Some("serve") => trusted_proxies(flag("--trusted-proxies")).and_then(|proxies| serve(data_folder(flag("--data")), &listen, proxies)),
        Some("health") => health(&listen),
        Some("reset-owner-pairing") => reset_owner_pairing(data_folder(flag("--data"))),
        Some("integration-mcp") => integrations::serve_tools(&args[1..]),
        Some("calendar-mcp") => cal_accounts::serve_tools(&args[1..]),
        Some("computer-mcp") => computers::serve_tools(&args[1..]),
        Some("--version" | "-V") => {
            println!("burrow-bubble {VERSION}");
            Ok(())
        }
        Some("--help" | "-h" | "help") | None => {
            print!("{HELP}");
            Ok(())
        }
        Some(other) => Err(format!("Unknown command: {other}. Run burrow-bubble --help to see the commands.")),
    };
    if let Err(e) = result {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// Burrow Bubble was Rivet Cloud until December 2026. Each RIVET_CLOUD_* setting with no
/// BURROW_BUBBLE_* one of the same name is carried over, so an install set up under the old name
/// keeps working; the names carried are returned for the log. Runs first, before any thread.
fn carry_old_env() -> Vec<String> {
    let mut carried = Vec::new();
    for (name, value) in std::env::vars_os() {
        let Some(rest) = name.to_str().and_then(|n| n.strip_prefix("RIVET_CLOUD_")) else { continue };
        let new = format!("BURROW_BUBBLE_{rest}");
        if std::env::var_os(&new).is_none() {
            // SAFETY: called at the top of main, before the server starts any thread.
            unsafe { std::env::set_var(&new, value) };
        }
        carried.push(format!("RIVET_CLOUD_{rest}"));
    }
    carried.sort();
    carried
}

fn data_folder(flag: Option<String>) -> PathBuf {
    if let Some(dir) = flag.or_else(|| std::env::var("BURROW_BUBBLE_DATA").ok()).filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    let share = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/share"));
    default_folder(&share)
}

/// The folder in `share`: Rivet Cloud's, when it's there and Burrow Bubble's isn't yet.
fn default_folder(share: &std::path::Path) -> PathBuf {
    let (new, old) = (share.join("burrow-bubble"), share.join("rivet-cloud"));
    if !new.exists() && old.is_dir() { old } else { new }
}

fn trusted_proxies(flag: Option<String>) -> Result<usize, String> {
    match flag.or_else(|| std::env::var("BURROW_BUBBLE_TRUSTED_PROXIES").ok()).filter(|n| !n.is_empty()) {
        None => Ok(0),
        Some(n) => n.trim().parse().map_err(|_| format!("--trusted-proxies takes a number of proxies, such as 1, not {n}.")),
    }
}

fn serve(data: PathBuf, listen: &str, proxies: usize) -> Result<(), String> {
    let mut cloud = auth::Cloud::open(data.clone(), http::now())?;
    cloud.proxies = proxies;
    let setup = auth::SetupCode::from_settings(std::env::var("BURROW_BUBBLE_SETUP_TOKEN").ok().as_deref(), std::env::var("BURROW_BUBBLE_SHORT_SETUP_CODE").ok().as_deref())?;
    cloud.choose_setup(setup, http::now()).map_err(|e| format!("{e:?}"))?;
    let shared = Arc::new(Mutex::new(cloud));
    let push = push::Push::open(data.clone(), shared.clone())?;
    let computers = computers::Computers::from_env(&data, listen);
    if let Some(computers) = &computers {
        let limits = shared.clone();
        computers.hours_from(move |person| limits.lock().unwrap_or_else(|e| e.into_inner()).limits_of(person).ok().and_then(|l| l.computer_hours));
        let space = shared.clone();
        computers.sends_from(riveting::attachment_max(std::env::var(riveting::ATTACHMENT_ENV).ok().as_deref()), move |instance| space.lock().unwrap_or_else(|e| e.into_inner()).has_room(instance).map_err(|_| computers::FULL.to_string()));
        computers.start();
    }
    let rivetings = Arc::new(riveting::Rivetings::new(data.clone(), push).with_computers(computers));
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| format!("Couldn't start: {e}"))?;
    runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind(listen).await.map_err(|e| format!("Couldn't listen on {listen}: {e}"))?;
        eprintln!("Burrow Bubble {VERSION} is listening on {listen}, with its data in {}.", data.display());
        shared.lock().unwrap_or_else(|e| e.into_inner()).announce_setup();
        rivetings.open_scheduled(&shared);
        // App events' triggers are checked against Composio every hour.
        let checking = http::App { cloud: shared.clone(), rivetings: rivetings.clone() };
        tokio::spawn(async move {
            let mut hourly = tokio::time::interval(std::time::Duration::from_secs(60 * 60));
            loop {
                hourly.tick().await;
                composio::events::sweep(&checking).await;
            }
        });
        // Calendar accounts the server holds sync on their own, with backoff when one fails.
        let syncing = shared.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                tick.tick().await;
                let (data, frozen) = {
                    let cloud = syncing.lock().unwrap_or_else(|e| e.into_inner());
                    (cloud.data.clone(), cloud.frozen_instances())
                };
                let Ok(frozen) = frozen else { continue };
                tokio::task::spawn_blocking(move || cal_accounts::sync_due(&data, &frozen, http::now())).await.ok();
            }
        });
        // What removed people left is deleted after 30 days, and old audit lines after 90.
        let sweeping = shared.clone();
        tokio::spawn(async move {
            let mut hourly = tokio::time::interval(std::time::Duration::from_secs(60 * 60));
            loop {
                hourly.tick().await;
                if let Err(e) = sweeping.lock().unwrap_or_else(|e| e.into_inner()).sweep(http::now()) {
                    eprintln!("Burrow Bubble: tidying up: {e:?}");
                }
            }
        });
        axum::serve(listener, http::router(shared, rivetings.clone()).into_make_service_with_connect_info::<std::net::SocketAddr>())
            .with_graceful_shutdown(async move {
                stopped().await;
                rivetings.stop();
            })
            .await
            .map_err(|e| format!("The server stopped: {e}"))
    })
}

/// A pairing code for the owner, printed where only someone with the server's shell sees it.
fn reset_owner_pairing(data: PathBuf) -> Result<(), String> {
    let mut cloud = auth::Cloud::open(data, http::now())?;
    let pairing = cloud.owner_pairing(http::now()).map_err(|e| match e {
        auth::Error::Conflict(m) => m,
        other => format!("Couldn't make a pairing code: {other:?}"),
    })?;
    println!("On the computer you want to use, open this server's address and enter {} under Pair this device. The code works for 10 minutes. Your other devices stay paired.", pairing.code);
    Ok(())
}

/// Docker stops a container with SIGTERM, and a terminal with Ctrl+C.
async fn stopped() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("a SIGTERM handler");
    tokio::select! {
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    eprintln!("Burrow Bubble is stopping.");
}

/// Asks the server on this machine for /health. A server listening on every address
/// (0.0.0.0) is asked on 127.0.0.1.
fn health(listen: &str) -> Result<(), String> {
    let port = listen.rsplit(':').next().unwrap_or("8080");
    let host = listen.rsplit_once(':').map(|(h, _)| h).filter(|h| !h.is_empty() && *h != "0.0.0.0" && *h != "[::]").unwrap_or("127.0.0.1");
    let addr = format!("{host}:{port}");
    let mut stream = std::net::TcpStream::connect(&addr).map_err(|e| format!("Burrow Bubble isn't answering on {addr}: {e}"))?;
    stream.set_read_timeout(Some(std::time::Duration::from_secs(5))).ok();
    write!(stream, "GET /health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").map_err(|e| e.to_string())?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).map_err(|e| e.to_string())?;
    if reply.starts_with("HTTP/1.1 200") && reply.contains("\"status\":\"ok\"") { Ok(()) } else { Err(format!("Burrow Bubble on {addr} answered, but not as healthy: {}", reply.lines().next().unwrap_or(""))) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rivet_cloud_settings_carry_over_without_replacing_new_ones() {
        // SAFETY: names only this test uses.
        unsafe {
            std::env::set_var("RIVET_CLOUD_CARRY_TEST_OLD", "old");
            std::env::set_var("RIVET_CLOUD_CARRY_TEST_BOTH", "old");
            std::env::set_var("BURROW_BUBBLE_CARRY_TEST_BOTH", "new");
        }
        let carried = carry_old_env();
        assert!(carried.contains(&"RIVET_CLOUD_CARRY_TEST_OLD".to_string()) && carried.contains(&"RIVET_CLOUD_CARRY_TEST_BOTH".to_string()), "the log names them");
        assert_eq!(std::env::var("BURROW_BUBBLE_CARRY_TEST_OLD").as_deref(), Ok("old"));
        assert_eq!(std::env::var("BURROW_BUBBLE_CARRY_TEST_BOTH").as_deref(), Ok("new"), "a new name set too wins");
    }

    #[test]
    fn rivet_clouds_data_folder_is_used_until_there_is_a_new_one() {
        let share = std::env::temp_dir().join(format!("burrow-bubble-share-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&share);
        std::fs::create_dir_all(&share).unwrap();
        assert_eq!(default_folder(&share), share.join("burrow-bubble"), "a new install");
        std::fs::create_dir(share.join("rivet-cloud")).unwrap();
        assert_eq!(default_folder(&share), share.join("rivet-cloud"), "an install from before the rename");
        std::fs::create_dir(share.join("burrow-bubble")).unwrap();
        assert_eq!(default_folder(&share), share.join("burrow-bubble"));
        let _ = std::fs::remove_dir_all(&share);
    }
}
