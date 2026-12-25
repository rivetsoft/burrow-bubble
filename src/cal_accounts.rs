//! Calendar accounts the server holds and syncs itself: Google, Microsoft and CalDAV. A paired
//! computer can hand a sign-in over, one account at a time. Tokens and passwords are sealed with
//! `BURROW_BUBBLE_SECRET_KEY`, the same way integration keys are, and kept beside the instance
//! rather than in the calendars folder a Rivet may read.
//!
//! Synced calendars are ordinary folders in the instance, so CalDAV, the web app and a Rivet's
//! calendar tools all see the same events. Nothing on a desktop has to be open.

use crate::auth::Error;
use crate::http::{self, App};
use crate::integrations::Sealer;
use crate::store;
use axum::Router;
use axum::extract::{Json, Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode, Uri};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use rivet_accounts::http::Login;
use rivet_accounts::oauth::{self, Client, Provider, Service};
use rivet_cal::Store;
use rivet_cal::caldav::{self, Account};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// How often a healthy account syncs.
const EVERY: i64 = 15 * 60;
/// The first wait after a failure, doubled each time, up to [`BACKOFF_CAP`].
const BACKOFF_START: i64 = 5 * 60;
const BACKOFF_CAP: i64 = 6 * 60 * 60;
/// A sign-in started in the browser is forgotten after this long.
const PENDING_FOR: i64 = 10 * 60;

/// Set to 1, CalDAV accounts may be on private addresses: a Radicale on the owner's own network.
/// Off, the server reaches only public addresses for them, so an account can't point it at
/// itself, the machine it runs on or anything else behind it.
pub const PRIVATE_ENV: &str = "BURROW_BUBBLE_CALDAV_PRIVATE";

const NO_KEY: &str = "This server has no BURROW_BUBBLE_SECRET_KEY of 16 characters or more, so it can't keep account sign-ins. Its owner can set one, then move the account again.";

/// One account the server holds. The secret is not in here.
#[derive(Clone, Debug, PartialEq)]
struct Rec {
    id: String,
    kind: String,
    url: String,
    user: String,
    name: String,
    client: String,
    state: String,
    detail: String,
    synced: i64,
    next: i64,
    fails: u32,
}

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/calendar/accounts", get(list).post(adopt)).route("/api/v1/calendar/accounts/sign-in", get(sign_in_info).post(start_sign_in)).route("/api/v1/calendar/accounts/signed-in", get(signed_in)).route("/api/v1/calendar/accounts/{id}", axum::routing::delete(remove))
}

fn accounts_path(dir: &Path) -> PathBuf {
    dir.join("calendar-accounts")
}

fn secrets_path(dir: &Path) -> PathBuf {
    dir.join("calendar-secrets")
}

fn parse(text: &str) -> Vec<Rec> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(id) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            out.push(Rec { id: id.to_string(), name: id.to_string(), state: "ok".into(), ..empty() });
        } else if let (Some(a), Some((k, v))) = (out.last_mut(), line.split_once('=')) {
            let v = v.trim();
            match k.trim() {
                "kind" => a.kind = v.to_string(),
                "url" => a.url = v.to_string(),
                "user" => a.user = v.to_string(),
                "name" => a.name = v.to_string(),
                "client" => a.client = v.to_string(),
                "state" => a.state = v.to_string(),
                "detail" => a.detail = v.to_string(),
                "synced" => a.synced = v.parse().unwrap_or(0),
                "next" => a.next = v.parse().unwrap_or(0),
                "fails" => a.fails = v.parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    out.retain(|a| !a.id.is_empty() && !a.kind.is_empty());
    out
}

fn empty() -> Rec {
    Rec { id: String::new(), kind: String::new(), url: String::new(), user: String::new(), name: String::new(), client: String::new(), state: String::new(), detail: String::new(), synced: 0, next: 0, fails: 0 }
}

fn text_of(list: &[Rec]) -> String {
    list.iter().map(|a| format!("[{}]\nkind={}\nurl={}\nuser={}\nname={}\nclient={}\nstate={}\ndetail={}\nsynced={}\nnext={}\nfails={}\n\n", a.id, a.kind, a.url, a.user, a.name, a.client, a.state, a.detail.replace(['\n', '\r'], " "), a.synced, a.next, a.fails)).collect()
}

fn load(dir: &Path) -> Vec<Rec> {
    parse(&std::fs::read_to_string(accounts_path(dir)).unwrap_or_default())
}

fn save(dir: &Path, list: &[Rec]) -> Result<(), String> {
    let path = accounts_path(dir);
    if let Some(parent) = path.parent() {
        store::make_private_dir(parent)?;
    }
    let tmp = path.with_extension("new");
    std::fs::write(&tmp, text_of(list)).and_then(|()| std::fs::rename(&tmp, &path)).map_err(|e| e.to_string())
}

fn read_secrets(dir: &Path) -> HashMap<String, String> {
    std::fs::read_to_string(secrets_path(dir)).unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).map(|(k, v)| (k.to_string(), v.to_string())).collect()
}

fn write_secrets(dir: &Path, all: &HashMap<String, String>) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let path = secrets_path(dir);
    if let Some(parent) = path.parent() {
        store::make_private_dir(parent)?;
    }
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
    let mut keys: Vec<_> = all.keys().collect();
    keys.sort();
    for k in keys {
        writeln!(f, "{k} {}", all[k]).map_err(|e| e.to_string())?;
    }
    f.sync_all().map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
}

fn seal_secret(sealer: &Sealer, id: &str, which: &str, value: &str, secrets: &mut HashMap<String, String>) -> Result<(), String> {
    if value.is_empty() {
        secrets.remove(&format!("{id}.{which}"));
        return Ok(());
    }
    secrets.insert(format!("{id}.{which}"), sealer.seal(&format!("calendar:{id}:{which}"), value)?);
    Ok(())
}

fn open_secret(sealer: &Sealer, id: &str, which: &str, secrets: &HashMap<String, String>) -> Option<String> {
    sealer.open(&format!("calendar:{id}:{which}"), secrets.get(&format!("{id}.{which}"))?)
}

fn sealer_of() -> Result<Sealer, Error> {
    Sealer::from_env().ok_or_else(|| Error::BadRequest(NO_KEY.into()))
}

/// The person's instance folder and id. The server's lock is held only to read where the data
/// is, so a slow account's sync never holds up anyone else.
fn instance_of(app: &App, who: &crate::auth::Session) -> Result<(PathBuf, String), Error> {
    let id = who.instance.clone().ok_or(Error::NotFound)?;
    let data = http::lock_cloud(&app.cloud).data.clone();
    Ok((store::instance_dir(&data, &id), id))
}

fn json_of(a: &Rec) -> Value {
    json!({
        "id": a.id,
        "kind": a.kind,
        "name": a.name,
        "user": a.user,
        "url": a.url,
        "state": a.state,
        "detail": a.detail,
        "synced": a.synced,
        "needs_sign_in": a.state == "needs_sign_in",
    })
}

async fn list(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let who = http::session(&app.cloud, &headers)?;
    let (dir, _) = instance_of(&app, &who)?;
    let accounts: Vec<Value> = load(&dir).iter().map(json_of).collect();
    let web = oauth::web_sign_in_block(Provider::Google, "");
    Ok(Json(json!({ "accounts": accounts, "sign_in": { "web": web.is_none(), "reason": web.unwrap_or(""), "redirect": format!("{}/api/v1/calendar/accounts/signed-in", crate::agents::origin(&headers)) } })))
}

fn kind_ok(kind: &str) -> bool {
    matches!(kind, "google" | "microsoft" | "caldav")
}

fn fresh_id(list: &[Rec], name: &str) -> String {
    let base: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let mut id = base.trim_matches('-').to_string();
    if id.is_empty() {
        id = "account".into();
    }
    let start = id.clone();
    let mut k = 2;
    while list.iter().any(|a| a.id == id) {
        id = format!("{start}-{k}");
        k += 1;
    }
    id
}

/// How long to wait after `fails` failures, the first being [`BACKOFF_START`].
fn backoff(fails: u32) -> i64 {
    let shift = fails.saturating_sub(1).min(10);
    BACKOFF_START.saturating_mul(1_i64 << shift).min(BACKOFF_CAP)
}

fn account_of(a: &Rec) -> Account {
    Account { id: a.id.clone(), url: a.url.clone(), user: a.user.clone(), name: a.name.clone(), provider: Provider::from_key(&a.kind), client: a.client.clone(), cloud: false, ..Default::default() }
}

/// Where the server's requests for calendar accounts may go: public addresses, or anywhere when
/// the owner allows private ones.
fn reach() -> fn(std::net::IpAddr) -> bool {
    #[cfg(test)]
    if tests::PRIVATE.with(std::cell::Cell::get) {
        return rivet_accounts::net::anywhere;
    }
    if std::env::var(PRIVATE_ENV).is_ok_and(|v| v.trim() == "1") { rivet_accounts::net::anywhere } else { rivet_accounts::net::public }
}

fn login_of(a: &Rec, secret: &str, client_secret: &str, keep: impl FnOnce(&str)) -> Result<Login, String> {
    let Some(p) = Provider::from_key(&a.kind) else {
        return Ok(Login { user: a.user.clone(), pass: secret.to_string(), token: String::new(), reach: Some(reach()) });
    };
    let client =
        if a.client.is_empty() { p.builtin().ok_or_else(|| format!("This build has no {} client ID, so this account can't stay signed in here. Move it again from a build that has one, or use your own client.", p.name()))? } else { Client { id: a.client.clone(), secret: client_secret.to_string(), ..Default::default() } };
    let token = oauth::access_token(&format!("cloud:{}", a.id), p, &client, Service::Calendar, secret, keep)?;
    Ok(Login { token, reach: Some(reach()), ..Default::default() })
}

fn calendars_dir(dir: &Path) -> PathBuf {
    dir.join("calendars")
}

fn linked(dir: &Path, id: &str) -> Vec<PathBuf> {
    std::fs::read_dir(calendars_dir(dir)).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| caldav::link(p).is_some_and(|l| l.account == id)).collect()
}

/// What a hand-off or a web sign-in asks the server to keep.
struct Incoming<'a> {
    kind: &'a str,
    name: &'a str,
    user: &'a str,
    url: &'a str,
    client: &'a str,
    secret: &'a str,
    client_secret: &'a str,
}

/// Save an account and its sealed secret, find its calendars, and sync them once. A later sync
/// is scheduled even when this one fails.
fn hold(dir: &Path, sealer: &Sealer, incoming: &Incoming<'_>, now: i64) -> Result<Rec, String> {
    let Incoming { kind, name, user, url, client, secret, client_secret } = *incoming;
    if !kind_ok(kind) {
        return Err("Choose Google, Microsoft or a CalDAV server.".into());
    }
    if secret.is_empty() {
        return Err("The account has no sign-in to keep.".into());
    }
    if kind == "caldav" && (url.trim().is_empty() || user.trim().is_empty()) {
        return Err("A CalDAV account needs a server and a user name.".into());
    }
    let mut list = load(dir);
    let name = if name.trim().is_empty() { if user.trim().is_empty() { kind.to_string() } else { user.trim().to_string() } } else { name.trim().to_string() };
    let existing = list.iter().position(|a| a.kind == kind && a.user.eq_ignore_ascii_case(user.trim()) && (kind != "caldav" || a.url.trim_end_matches('/') == url.trim().trim_end_matches('/')));
    let id = match existing {
        Some(i) => list[i].id.clone(),
        None => fresh_id(&list, &name),
    };
    let mut rec = Rec { id: id.clone(), kind: kind.to_string(), url: url.trim().to_string(), user: user.trim().to_string(), name, client: client.trim().to_string(), state: "ok".into(), detail: String::new(), synced: 0, next: now, fails: 0 };
    if let Some(i) = existing {
        rec.synced = list[i].synced;
        list[i] = rec.clone();
    } else {
        list.push(rec.clone());
    }
    let mut secrets = read_secrets(dir);
    seal_secret(sealer, &id, "secret", secret, &mut secrets)?;
    seal_secret(sealer, &id, "client", client_secret, &mut secrets)?;
    write_secrets(dir, &secrets)?;
    save(dir, &list)?;
    match bring(&mut rec, dir, sealer, now) {
        Ok(()) => {}
        Err(e) if caldav::needs_sign_in(&e) => {
            rec.state = "needs_sign_in".into();
            rec.detail = "Sign in again to sync this account.".into();
            rec.next = 0;
        }
        Err(e) => {
            rec.state = "error".into();
            rec.detail = e.message.chars().take(240).collect();
            rec.fails = 1;
            rec.next = now + backoff(1);
        }
    }
    if let Some(slot) = load(dir).iter().position(|a| a.id == id) {
        let mut list = load(dir);
        list[slot] = rec.clone();
        save(dir, &list)?;
    }
    Ok(rec)
}

fn bring(rec: &mut Rec, dir: &Path, sealer: &Sealer, now: i64) -> Result<(), rivet_accounts::Error> {
    let secrets = read_secrets(dir);
    let secret = open_secret(sealer, &rec.id, "secret", &secrets).ok_or("Its sign-in couldn't be opened. Move the account again.")?;
    let client_secret = open_secret(sealer, &rec.id, "client", &secrets).unwrap_or_default();
    let mut rotated = String::new();
    let login = login_of(rec, &secret, &client_secret, |new| rotated = new.to_string())?;
    if !rotated.is_empty() {
        let mut secrets = secrets;
        seal_secret(sealer, &rec.id, "secret", &rotated, &mut secrets)?;
        write_secrets(dir, &secrets)?;
    }
    let acct = account_of(rec);
    if linked(dir, &rec.id).is_empty() {
        let (_, found) = caldav::remotes(&acct, &login)?;
        store::make_private_dir(&calendars_dir(dir))?;
        caldav::link_calendars(&calendars_dir(dir), &rec.id, &found)?;
    }
    let mut first = None;
    for folder in linked(dir, &rec.id) {
        if let Err(e) = caldav::sync_login(&folder, &acct, &login) {
            first = first.or(Some(e));
        }
    }
    if let Some(e) = first {
        return Err(e);
    }
    rec.state = "ok".into();
    rec.detail.clear();
    rec.synced = now;
    rec.fails = 0;
    rec.next = now + EVERY;
    Ok(())
}

async fn adopt(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let who = http::session(&app.cloud, &headers)?;
    let sealer = sealer_of()?;
    let (dir, instance) = instance_of(&app, &who)?;
    crate::people::room_for(&app.cloud, &instance, body.to_string().len() as u64)?;
    // Finding the account's calendars and syncing them reaches its server, which can be slow, so
    // it runs off the async workers and outside the server's lock.
    let rec = tokio::task::spawn_blocking(move || {
        let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let kind = text("kind").trim().to_string();
        let (name, user, url, client, secret, client_secret) = (text("name"), text("user"), text("url"), text("client"), text("secret"), text("client_secret"));
        hold(&dir, &sealer, &Incoming { kind: &kind, name: &name, user: &user, url: &url, client: &client, secret: &secret, client_secret: &client_secret }, http::now())
    })
    .await
    .map_err(|e| Error::Internal(e.to_string()))?
    .map_err(Error::BadRequest)?;
    Ok(Json(json_of(&rec)))
}

fn plain_id(s: &str) -> bool {
    !s.is_empty() && s.len() <= 80 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

async fn remove(State(app): State<App>, headers: HeaderMap, UrlPath(id): UrlPath<String>) -> Result<StatusCode, Error> {
    if !plain_id(&id) {
        return Err(Error::NotFound);
    }
    let who = http::session(&app.cloud, &headers)?;
    let (dir, instance) = instance_of(&app, &who)?;
    let list = load(&dir);
    if !list.iter().any(|a| a.id == id) {
        return Err(Error::NotFound);
    }
    let trash = http::lock_cloud(&app.cloud).data.join("trash");
    store::make_private_dir(&trash).map_err(Error::Internal)?;
    let at = http::now();
    let folders = linked(&dir, &id);
    // Shares of the account's calendars end with them, so a calendar made later with the same
    // name isn't shared by them.
    let things: Vec<String> = folders.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
    crate::dav::collections_gone(&app.cloud, &instance, "calendar", &things)?;
    for (n, folder) in folders.iter().enumerate() {
        let _ = std::fs::rename(folder, trash.join(format!("{instance}-calendars-{id}-{n}-{at}")));
    }
    let list: Vec<Rec> = list.into_iter().filter(|a| a.id != id).collect();
    save(&dir, &list).map_err(Error::Internal)?;
    let mut secrets = read_secrets(&dir);
    secrets.remove(&format!("{id}.secret"));
    secrets.remove(&format!("{id}.client"));
    write_secrets(&dir, &secrets).map_err(Error::Internal)?;
    Ok(StatusCode::NO_CONTENT)
}

async fn sign_in_info(headers: HeaderMap) -> Json<Value> {
    let reason = oauth::web_sign_in_block(Provider::Google, "").unwrap_or("");
    Json(json!({ "web": reason.is_empty(), "reason": reason, "redirect": format!("{}/api/v1/calendar/accounts/signed-in", crate::agents::origin(&headers)) }))
}

fn pending_dir(data: &Path) -> PathBuf {
    data.join("calendar-pending")
}

fn write_pending(data: &Path, state: &str, body: &str) -> Result<(), String> {
    let dir = pending_dir(data);
    store::make_private_dir(&dir)?;
    use std::os::unix::fs::OpenOptionsExt;
    let path = dir.join(state);
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&path).map_err(|e| e.to_string())?;
    f.write_all(body.as_bytes()).map_err(|e| e.to_string())
}

async fn start_sign_in(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let who = http::session(&app.cloud, &headers)?;
    let sealer = sealer_of()?;
    let kind = body.get("kind").and_then(Value::as_str).unwrap_or("google");
    let provider = Provider::from_key(kind).ok_or_else(|| Error::BadRequest("Choose Google or Microsoft.".into()))?;
    let client_id = body.get("client").and_then(Value::as_str).unwrap_or("").trim().to_string();
    if let Some(why) = oauth::web_sign_in_block(provider, &client_id) {
        return Err(Error::BadRequest(why.into()));
    }
    let client_secret = body.get("client_secret").and_then(Value::as_str).unwrap_or("").to_string();
    if provider.wants_secret() && client_secret.is_empty() {
        return Err(Error::BadRequest("Google also needs the client secret that goes with that client.".into()));
    }
    let instance = who.instance.clone().ok_or(Error::NotFound)?;
    let (verifier, challenge) = oauth::pkce();
    let state = oauth::pkce().0;
    let redirect = format!("{}/api/v1/calendar/accounts/signed-in", crate::agents::origin(&headers));
    let client = Client { id: client_id.clone(), secret: client_secret.clone(), ..Default::default() };
    let url = oauth::authorize_url(provider, &client, Service::Calendar, &redirect, &state, &challenge);
    let sealed_verifier = sealer.seal(&format!("pending:{state}:verifier"), &verifier).map_err(Error::Internal)?;
    let sealed_secret = sealer.seal(&format!("pending:{state}:client"), &client_secret).map_err(Error::Internal)?;
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    let record = format!("instance={instance}\nkind={kind}\nclient={client_id}\nname={name}\nredirect={redirect}\nverifier={sealed_verifier}\nsecret={sealed_secret}\nexpires={}\n", http::now() + PENDING_FOR);
    let data = http::lock_cloud(&app.cloud).data.clone();
    write_pending(&data, &state, &record).map_err(Error::Internal)?;
    Ok(Json(json!({ "url": url, "redirect": redirect })))
}

fn pending_value(text: &str, key: &str) -> String {
    text.lines().find_map(|l| l.strip_prefix(&format!("{key}=")).map(str::trim).map(str::to_string)).unwrap_or_default()
}

fn page(ok: bool, line: &str) -> Response {
    let title = if ok { "Signed in" } else { "Not signed in" };
    let body = format!("<!doctype html><meta charset=utf-8><title>{title}</title><body style=\"font:16px system-ui,sans-serif;display:grid;place-items:center;height:90vh;margin:0\"><div><h1 style=\"font-size:22px\">{title}</h1><p>{}</p></div>", html_escape(line));
    Html(body).into_response()
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn query_map(uri: &Uri) -> HashMap<String, String> {
    uri.query().unwrap_or("").split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), rivet_xdg_decode(v))).collect()
}

fn rivet_xdg_decode(s: &str) -> String {
    let s = s.replace('+', " ");
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
            if let Some(b) = hex {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or(s)
}

async fn signed_in(State(app): State<App>, uri: Uri) -> Response {
    let q = query_map(&uri);
    let state = q.get("state").cloned().unwrap_or_default();
    let code = q.get("code").cloned().unwrap_or_default();
    if let Some(err) = q.get("error") {
        let line = if err == "access_denied" { "Signing in was turned down.".into() } else { format!("Signing in didn't finish: {err}") };
        return page(false, &line);
    }
    if !plain_id(&state) || code.is_empty() {
        return page(false, "Signing in didn't finish. Try again from the Calendar page.");
    }
    let data = http::lock_cloud(&app.cloud).data.clone();
    let path = pending_dir(&data).join(&state);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let _ = std::fs::remove_file(&path);
    if text.is_empty() {
        return page(false, "That sign-in has expired. Try again from the Calendar page.");
    }
    let expires: i64 = pending_value(&text, "expires").parse().unwrap_or(0);
    if http::now() > expires {
        return page(false, "That sign-in has expired. Try again from the Calendar page.");
    }
    let Some(sealer) = Sealer::from_env() else { return page(false, NO_KEY) };
    let Some(verifier) = sealer.open(&format!("pending:{state}:verifier"), &pending_value(&text, "verifier")) else {
        return page(false, "That sign-in couldn't be opened. Try again from the Calendar page.");
    };
    let client_secret = sealer.open(&format!("pending:{state}:client"), &pending_value(&text, "secret")).unwrap_or_default();
    let kind = pending_value(&text, "kind");
    let Some(provider) = Provider::from_key(&kind) else { return page(false, "Choose Google or Microsoft.") };
    let client = Client { id: pending_value(&text, "client"), secret: client_secret.clone(), ..Default::default() };
    let redirect = pending_value(&text, "redirect");
    let tokens = match oauth::exchange(provider, &client, &code, &verifier, &redirect) {
        Ok(t) => t,
        Err(e) => return page(false, &e),
    };
    let dir = store::instance_dir(&data, &pending_value(&text, "instance"));
    let user = if tokens.email.is_empty() { pending_value(&text, "name") } else { tokens.email };
    let name = pending_value(&text, "name");
    match hold(&dir, &sealer, &Incoming { kind: &kind, name: &name, user: &user, url: "", client: &client.id, secret: &tokens.refresh, client_secret: &client_secret }, http::now()) {
        Ok(_) => page(true, "Signed in. This account now syncs from the server. You can close this tab."),
        Err(e) => page(false, &e),
    }
}

/// Sync every account that is due. An account that needs signing in again is left until a new
/// sign-in arrives. One sync at a time, so a slow account doesn't start twice.
static SYNCING: AtomicBool = AtomicBool::new(false);

struct SyncGuard;

impl Drop for SyncGuard {
    fn drop(&mut self) {
        SYNCING.store(false, Ordering::Release);
    }
}

pub fn sync_due(data: &Path, frozen: &HashSet<String>, now: i64) {
    if SYNCING.swap(true, Ordering::AcqRel) {
        return;
    }
    let _guard = SyncGuard;
    if let Some(sealer) = Sealer::from_env() {
        for dir in with_accounts(data, frozen) {
            let _ = sync_instance(&dir, &sealer, now);
        }
    }
}

/// The instances with calendar accounts, but those of people who were removed or left.
fn with_accounts(data: &Path, frozen: &HashSet<String>) -> Vec<PathBuf> {
    std::fs::read_dir(data.join("instances")).into_iter().flatten().flatten().filter(|e| !frozen.contains(&*e.file_name().to_string_lossy())).map(|e| e.path()).filter(|d| accounts_path(d).is_file()).collect()
}

/// Sync this instance's accounts now. The web Calendar's Sync Now calls it.
pub(crate) fn sync_instance_now(dir: &Path, sealer: &Sealer, now: i64) -> Result<(), String> {
    sync_instance(dir, sealer, now)
}

/// Accounts as the web page lists them, without secrets.
pub(crate) fn list_json(dir: &Path) -> Vec<Value> {
    load(dir).iter().map(json_of).collect()
}

fn sync_instance(dir: &Path, sealer: &Sealer, now: i64) -> Result<(), String> {
    let mut list = load(dir);
    let mut changed = false;
    for rec in list.iter_mut() {
        if rec.state == "needs_sign_in" || rec.next > now {
            continue;
        }
        changed = true;
        match bring(rec, dir, sealer, now) {
            Ok(()) => {}
            Err(e) if caldav::needs_sign_in(&e) => {
                rec.state = "needs_sign_in".into();
                rec.detail = "Sign in again to sync this account.".into();
                rec.next = 0;
                eprintln!("Burrow Bubble: calendar {}: needs signing in again", rec.name);
            }
            Err(e) => {
                rec.fails = rec.fails.saturating_add(1);
                rec.state = "error".into();
                rec.detail = e.message.chars().take(240).collect();
                rec.next = now + backoff(rec.fails);
                eprintln!("Burrow Bubble: calendar {}: {e}", rec.name);
            }
        }
    }
    if changed {
        save(dir, &list)?;
    }
    Ok(())
}

/// The calendar tool a Rivet gets when at least one calendar is shared with AI, and a line for
/// its instructions. None when this instance has no calendars.
pub fn tool_for(data: &Path, instance: &str) -> Option<(rivet_engine::Tools, String)> {
    let root = store::instance_dir(data, instance).join("calendars");
    let store = Store::open(&root);
    if store.calendars.is_empty() {
        return None;
    }
    let db = rusqlite::Connection::open(store::db_path(data)).ok()?;
    let allowed: Vec<String> = store
        .calendars
        .iter()
        .filter_map(|c| {
            let id = c.dir.file_name()?.to_str()?.to_string();
            crate::ai::allowed(&db, data, instance, "calendar", &id).then_some(id)
        })
        .collect();
    let line = if allowed.is_empty() {
        "This server has calendars, and none are shared with you. The person can turn that on in Rivet Calendar, in a calendar's menu, or in Preferences, on the AI access page.\n".into()
    } else {
        "Calendar tools read the person's calendars on this server, including accounts the server syncs. A calendar hidden from you isn't in them.\n".into()
    };
    let program = std::env::current_exe().ok()?;
    let tools = rivet_engine::Tools { name: "calendar".into(), program, args: vec!["calendar-mcp".into(), root.display().to_string(), allowed.join(",")] };
    Some((tools, line))
}

/// `burrow-bubble calendar-mcp FOLDER IDS`: events from the calendars AI may read, over the same
/// wire as the other tool servers.
pub fn serve_tools(args: &[String]) -> Result<(), String> {
    let (Some(dir), Some(ids)) = (args.first(), args.get(1)) else {
        return Err("calendar-mcp needs the calendars folder and the calendars it may read.".into());
    };
    let allowed: Vec<String> = ids.split(',').filter(|s| !s.is_empty()).map(str::to_string).collect();
    let stdin = std::io::stdin();
    let mut out = std::io::stdout();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let Some(id) = message.get("id").cloned() else { continue };
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => {
                let version = params.get("protocolVersion").and_then(Value::as_str).unwrap_or("2025-06-18");
                json!({"protocolVersion": version, "capabilities": {"tools": {}}, "serverInfo": {"name": "calendar", "version": env!("CARGO_PKG_VERSION")}, "instructions": "The person's calendars on this server."})
            }
            "ping" => json!({}),
            "tools/list" => json!({"tools": calendar_tools()}),
            "tools/call" => call_tool(Path::new(dir), &allowed, &params),
            _ => {
                let reply = json!({"jsonrpc": "2.0", "id": id, "error": {"code": -32601, "message": format!("There's no {method} here.")}});
                if writeln!(out, "{reply}").and_then(|_| out.flush()).is_err() {
                    break;
                }
                continue;
            }
        };
        if writeln!(out, "{}", json!({"jsonrpc": "2.0", "id": id, "result": result})).and_then(|_| out.flush()).is_err() {
            break;
        }
    }
    Ok(())
}

fn calendar_tools() -> Vec<Value> {
    vec![
        json!({"name": "list_calendars", "description": "The person's calendars on this server: each one's name and color.", "inputSchema": {"type": "object", "properties": {}}, "annotations": {"readOnlyHint": true}}),
        json!({"name": "list_events", "description": "Events on this server between two days, repeating events as each time they happen.", "inputSchema": {"type": "object", "properties": {"calendar": {"type": "string", "description": "A calendar's name from list_calendars. Every calendar when left out."}, "from": {"type": "string", "description": "A date, like 2026-12-07. Today when left out."}, "days": {"type": "integer", "description": "How many days, up to 62. 7 when left out."}}}, "annotations": {"readOnlyHint": true}}),
    ]
}

fn call_tool(dir: &Path, allowed: &[String], params: &Value) -> Value {
    let name = params.get("name").and_then(Value::as_str).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or(json!({}));
    let store = Store::open(dir);
    let shown: Vec<_> = store.calendars.iter().enumerate().filter(|(_, c)| c.dir.file_name().and_then(|n| n.to_str()).is_some_and(|id| allowed.iter().any(|a| a == id))).collect();
    match name {
        "list_calendars" => {
            let calendars: Vec<Value> = shown.iter().map(|(_, c)| json!({"name": c.name, "color": c.color.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"))})).collect();
            json!({"content": [{"type": "text", "text": serde_json::to_string(&calendars).unwrap_or_default()}]})
        }
        "list_events" => {
            let from = args.get("from").and_then(Value::as_str).and_then(|d| chrono::NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).unwrap_or_else(|| chrono::Local::now().date_naive());
            let days = args.get("days").and_then(Value::as_i64).unwrap_or(7).clamp(1, 62);
            let want = args.get("calendar").and_then(Value::as_str).unwrap_or("");
            let indexes: Vec<usize> = shown.iter().filter(|(_, c)| want.is_empty() || c.name == want).map(|(i, _)| *i).collect();
            let events: Vec<Value> = store
                .occurrences(from, from + chrono::Duration::days(days), &[])
                .iter()
                .filter(|o| indexes.contains(&o.cal))
                .filter_map(|o| {
                    let ev = store.event(o)?;
                    if ev.cancelled() {
                        return None;
                    }
                    Some(json!({"calendar": store.calendars.get(o.cal).map(|c| c.name.clone()).unwrap_or_default(), "summary": ev.summary, "location": ev.location, "start": o.start.format("%Y-%m-%dT%H:%M:%S").to_string(), "end": o.end.format("%Y-%m-%dT%H:%M:%S").to_string(), "all_day": o.all_day}))
                })
                .collect();
            json!({"content": [{"type": "text", "text": json!({"from": from.to_string(), "days": days, "events": events}).to_string()}]})
        }
        _ => json!({"content": [{"type": "text", "text": format!("There's no tool called {name} here.")}], "isError": true}),
    }
}

/// Events a Rivet would be given for these calendars. Tests use it; the tool server calls the
/// same read.
#[cfg(test)]
pub fn events_text(dir: &Path, allowed: &[String], from: chrono::NaiveDate, days: i64) -> Value {
    let params = json!({"name": "list_events", "arguments": {"from": from.to_string(), "days": days}});
    call_tool(dir, allowed, &params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

    thread_local! {
        /// The stand-in servers here are on this machine, so these tests allow private addresses
        /// unless one turns it off.
        pub(super) static PRIVATE: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
    }

    #[test]
    fn a_frozen_instances_accounts_dont_sync() {
        let data = std::env::temp_dir().join(format!("burrow-bubble-cal-frozen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        for (instance, accounts) in [("ada", true), ("kim", true), ("lee", false)] {
            let dir = data.join("instances").join(instance);
            std::fs::create_dir_all(&dir).unwrap();
            if accounts {
                std::fs::write(accounts_path(&dir), "[]").unwrap();
            }
        }
        let mut all = with_accounts(&data, &HashSet::new());
        all.sort();
        assert_eq!(all, [data.join("instances/ada"), data.join("instances/kim")]);
        assert_eq!(with_accounts(&data, &["kim".to_string()].into()), [data.join("instances/ada")]);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_caldav_account_cant_point_the_server_at_a_private_address() {
        PRIVATE.with(|p| p.set(false));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        listener.set_nonblocking(true).unwrap();
        let dir = std::env::temp_dir().join(format!("burrow-bubble-cal-private-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sealer = Sealer::new("a server secret that is long enough");
        for url in [format!("http://{addr}/dav/"), format!("http://localhost:{}/dav/", addr.port()), "http://169.254.169.254/latest/meta-data/".into(), format!("gopher://{addr}/")] {
            let rec = hold(&dir, &sealer, &Incoming { kind: "caldav", name: "Work", user: "sam", url: &url, client: "", secret: "pw", client_secret: "" }, 1_700_000_000).unwrap();
            assert_eq!(rec.state, "error", "{url}");
        }
        assert!(listener.accept().is_err(), "nothing was asked of the private address");
        assert!(load(&dir).iter().any(|a| a.detail.contains("private network")), "{:?}", load(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backoff_grows_and_stops() {
        assert_eq!(backoff(1), 5 * 60);
        assert_eq!(backoff(2), 10 * 60);
        assert_eq!(backoff(3), 20 * 60);
        assert_eq!(backoff(20), BACKOFF_CAP);
    }

    #[test]
    fn rivets_client_cannot_sign_in_from_the_web() {
        let why = oauth::web_sign_in_block(Provider::Google, "").unwrap();
        assert!(why.contains("this computer"));
        assert!(why.contains("Rivet Calendar"));
        assert!(oauth::web_sign_in_block(Provider::Google, "a-persons-own-client").is_none());
    }

    /// A CalDAV server with one calendar and one event, enough for discovery and a sync.
    fn stand_in() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let events: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(vec![("/cal/work/meet.ics".into(), "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:meet\r\nSUMMARY:Standup\r\nDTSTART:20261208T150000Z\r\nDTEND:20261208T153000Z\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n".into())]));
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = answer(stream, &events);
            }
        });
        format!("http://{addr}/dav/")
    }

    fn answer(mut stream: std::net::TcpStream, events: &Arc<Mutex<Vec<(String, String)>>>) -> std::io::Result<()> {
        let mut reader = std::io::BufReader::new(stream.try_clone()?);
        let mut line = String::new();
        reader.read_line(&mut line)?;
        let mut parts = line.split_whitespace();
        let (method, path) = (parts.next().unwrap_or("").to_string(), parts.next().unwrap_or("").to_string());
        let mut headers = HashMap::new();
        loop {
            line.clear();
            reader.read_line(&mut line)?;
            match line.trim().split_once(':') {
                Some((k, v)) => headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string()),
                None => break,
            };
        }
        let mut body = vec![0; headers.get("content-length").and_then(|n| n.parse().ok()).unwrap_or(0)];
        if !body.is_empty() {
            reader.read_exact(&mut body)?;
        }
        if headers.get("authorization").is_some_and(|h| h.contains("bad-token")) {
            return stream.write_all(b"HTTP/1.1 401 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        }
        let events = events.lock().unwrap();
        let calendar = "<d:response><d:href>/cal/work/</d:href><d:propstat><d:prop><d:resourcetype><d:collection/><c:calendar xmlns:c=\"urn:ietf:params:xml:ns:caldav\"/></d:resourcetype><d:displayname>Work</d:displayname></d:prop></d:propstat></d:response>";
        let items: String = events.iter().map(|(p, _)| format!("<d:response><d:href>{p}</d:href><d:propstat><d:prop><d:getetag>\"v1\"</d:getetag></d:prop></d:propstat></d:response>")).collect();
        let (status, answer) = if method == "PROPFIND" && path.starts_with("/cal/work") {
            (207, format!("<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\">{items}</d:multistatus>"))
        } else if method == "PROPFIND" {
            (207, format!("<?xml version=\"1.0\"?><d:multistatus xmlns:d=\"DAV:\">{calendar}</d:multistatus>"))
        } else if method == "GET" {
            (200, events.iter().find(|(p, _)| path.ends_with(p.rsplit('/').next().unwrap_or(p))).map(|(_, t)| t.clone()).unwrap_or_default())
        } else {
            (405, String::new())
        };
        stream.write_all(format!("HTTP/1.1 {status} Answer\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}", answer.len()).as_bytes())
    }

    #[test]
    fn a_caldav_account_is_sealed_and_its_events_land_in_the_store() {
        let url = stand_in();
        let dir = std::env::temp_dir().join(format!("burrow-bubble-cal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sealer = Sealer::new("a server secret that is long enough");
        let rec = hold(&dir, &sealer, &Incoming { kind: "caldav", name: "Work", user: "sam", url: &url, client: "", secret: "secret-pass", client_secret: "" }, 1_700_000_000).unwrap();
        assert_eq!(rec.state, "ok", "{}", rec.detail);
        let secrets = std::fs::read_to_string(secrets_path(&dir)).unwrap();
        assert!(!secrets.contains("secret-pass"), "the password is sealed, not written out");
        assert!(open_secret(&sealer, &rec.id, "secret", &read_secrets(&dir)).as_deref() == Some("secret-pass"));
        let store = Store::open(&calendars_dir(&dir));
        assert!(store.calendars.iter().any(|c| c.name == "Work"), "{:?}", store.calendars.iter().map(|c| &c.name).collect::<Vec<_>>());
        let text = std::fs::read_dir(store.calendars[0].dir.parent().unwrap()).unwrap().flatten().find_map(|e| {
            let p = e.path().join("meet.ics");
            std::fs::read_to_string(p).ok()
        });
        // The event file is inside the calendar folder.
        let found = store.calendars.iter().any(|c| std::fs::read_dir(&c.dir).unwrap().flatten().any(|e| e.file_name() == "meet.ics"));
        assert!(found, "the stand-in event was synced");
        let _ = text;
        let allowed = store.calendars.iter().filter_map(|c| c.dir.file_name().map(|n| n.to_string_lossy().into_owned())).collect::<Vec<_>>();
        let events = events_text(&calendars_dir(&dir), &allowed, chrono::NaiveDate::from_ymd_opt(2026, 12, 8).unwrap(), 1);
        let body = events["content"][0]["text"].as_str().unwrap_or("");
        assert!(body.contains("Standup"), "{body}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_refused_password_needs_signing_in_again() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.write_all(b"HTTP/1.1 401 No\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        });
        let dir = std::env::temp_dir().join(format!("burrow-bubble-cal-401-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sealer = Sealer::new("a server secret that is long enough");
        let folder = calendars_dir(&dir).join("work");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".rivet-caldav"), format!("account=work\nurl=http://{addr}/cal/\n")).unwrap();
        let mut secrets = HashMap::new();
        seal_secret(&sealer, "work", "secret", "pw", &mut secrets).unwrap();
        write_secrets(&dir, &secrets).unwrap();
        let mut rec = Rec { id: "work".into(), kind: "caldav".into(), url: format!("http://{addr}/"), user: "sam".into(), name: "Work".into(), client: String::new(), state: "ok".into(), detail: String::new(), synced: 0, next: 0, fails: 0 };
        save(&dir, &[rec.clone()]).unwrap();
        let err = bring(&mut rec, &dir, &sealer, 50).unwrap_err();
        assert!(caldav::needs_sign_in(&err), "{err}");
        rec.state = "needs_sign_in".into();
        rec.detail = "Sign in again to sync this account.".into();
        rec.next = 0;
        save(&dir, &[rec]).unwrap();
        sync_instance(&dir, &sealer, 9_000_000_000).unwrap();
        let after = load(&dir);
        assert_eq!(after[0].state, "needs_sign_in");
        assert_eq!(after[0].fails, 0, "a sign-in that was turned down is not retried");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_turned_down_sign_in_is_shown_and_not_retried() {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-cal-down-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sealer = Sealer::new("a server secret that is long enough");
        let mut rec = Rec { id: "work".into(), kind: "caldav".into(), url: "http://127.0.0.1:1/".into(), user: "sam".into(), name: "Work".into(), client: String::new(), state: "ok".into(), detail: String::new(), synced: 0, next: 0, fails: 0 };
        // A calendar already linked, so sync runs and the dead port fails closed.
        let root = calendars_dir(&dir);
        std::fs::create_dir_all(&root).unwrap();
        let folder = root.join("work");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join(".rivet-caldav"), "account=work\nurl=http://127.0.0.1:1/cal/\n").unwrap();
        let mut secrets = HashMap::new();
        seal_secret(&sealer, "work", "secret", "pw", &mut secrets).unwrap();
        write_secrets(&dir, &secrets).unwrap();
        save(&dir, &[rec.clone()]).unwrap();
        let err = bring(&mut rec, &dir, &sealer, 50).unwrap_err();
        assert!(!caldav::needs_sign_in(&err), "{err}");
        rec.fails = 1;
        rec.next = 50 + backoff(1);
        rec.state = "error".into();
        save(&dir, &[rec]).unwrap();
        sync_instance(&dir, &sealer, 50).unwrap();
        let after = load(&dir);
        assert_eq!(after[0].fails, 1, "not due yet, so it wasn't tried again");
        assert_eq!(after[0].state, "error");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
