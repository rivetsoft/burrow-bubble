//! AI agents: who may use the MCP endpoint (/mcp) and with what rights. What an agent reaches is
//! also only what the person lets AI read (ai.rs), the same switches their Rivets follow. An agent signs in with OAuth, as MCP's
//! authorization spec has it (this server is its own small OAuth provider: metadata, client
//! registration, an approval page in a paired browser, and the code exchanged with PKCE), or
//! with a token the person makes by hand, shown once.
//!
//! An agent's token is kept apart from devices' (the agents table), so it opens /mcp and nothing
//! else: no device, pairing, engine or people route ever accepts it. Rights are per app, read or
//! change, and start unchecked.

use crate::auth::{Cloud, Error, Scope, Session, clean_name, hash};
use crate::http::{App, lock_cloud, now, session};
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Json, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{delete, get, post};
use ring::digest::{SHA256, digest};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;

/// What an agent may be given, per app.
pub const RIGHTS: &[&str] = &["notes:read", "notes:change"];
/// How long a sign-in's code works.
const CODE_SECONDS: i64 = 600;
/// The most sign-in apps that have never got a token kept; registering more is refused until
/// old ones are cleared.
const MAX_CLIENTS: i64 = 1000;
/// Sign-in apps one address may register in an hour, so one stranger can't fill the room every
/// agent's first connection needs.
const REGISTRATIONS_AN_HOUR: u32 = 20;

static REGISTERED: std::sync::Mutex<Option<HashMap<String, (i64, u32)>>> = std::sync::Mutex::new(None);

/// Counts a registration from an address, and says whether it's one too many this hour.
pub(crate) fn too_many_registrations(from: &str, at: i64) -> bool {
    let hour = at / 3600;
    let mut all = REGISTERED.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_with(HashMap::new);
    all.retain(|_, (h, _)| *h == hour);
    let n = all.entry(from.to_string()).or_insert((hour, 0));
    n.1 += 1;
    n.1 > REGISTRATIONS_AN_HOUR
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/.well-known/oauth-protected-resource", get(resource_metadata).options(preflight))
        .route("/.well-known/oauth-protected-resource/mcp", get(resource_metadata).options(preflight))
        .route("/.well-known/oauth-authorization-server", get(server_metadata).options(preflight))
        .route("/oauth/register", post(register).options(preflight))
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/token", post(exchange).options(preflight))
        .route("/api/v1/agents", get(list).post(make))
        .route("/api/v1/agents/{id}", delete(forget))
        .route("/api/v1/agents/request", post(request))
        .route("/api/v1/agents/approve", post(approve))
}

/// This server's address as the agent reached it, behind a proxy too.
pub fn origin(headers: &HeaderMap) -> String {
    let get = |k: &str| headers.get(k).and_then(|v| v.to_str().ok()).map(str::to_string);
    let proto = get("x-forwarded-proto").unwrap_or_else(|| "http".into());
    let host = get("x-forwarded-host").or_else(|| get("host")).unwrap_or_else(|| "localhost".into());
    format!("{proto}://{host}")
}

/// Answers a browser's preflight for the endpoints agents call from a web page (MCP Inspector).
pub async fn preflight() -> Response {
    with_cors((StatusCode::NO_CONTENT, [(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, DELETE, OPTIONS"), (header::ACCESS_CONTROL_ALLOW_HEADERS, "authorization, content-type, mcp-protocol-version, mcp-session-id")]).into_response())
}

/// Any web page may call these: they carry no cookie, and a token is needed for anything else.
pub fn with_cors(mut res: Response) -> Response {
    res.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    res.headers_mut().insert(header::ACCESS_CONTROL_EXPOSE_HEADERS, HeaderValue::from_static("www-authenticate, mcp-session-id"));
    res
}

async fn resource_metadata(headers: HeaderMap) -> Response {
    let o = origin(&headers);
    with_cors(Json(json!({ "resource": format!("{o}/mcp"), "authorization_servers": [o], "bearer_methods_supported": ["header"], "scopes_supported": RIGHTS, "resource_name": "Burrow Bubble" })).into_response())
}

async fn server_metadata(headers: HeaderMap) -> Response {
    let o = origin(&headers);
    with_cors(
        Json(json!({
            "issuer": o,
            "authorization_endpoint": format!("{o}/oauth/authorize"),
            "token_endpoint": format!("{o}/oauth/token"),
            "registration_endpoint": format!("{o}/oauth/register"),
            "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code"],
            "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"],
            "scopes_supported": RIGHTS,
        }))
        .into_response(),
    )
}

fn oauth_error(status: StatusCode, error: &str, description: &str) -> Response {
    with_cors((status, [(header::CACHE_CONTROL, "no-store")], Json(json!({ "error": error, "error_description": description }))).into_response())
}

/// Where a sign-in may send the agent back: its own https page, or one on the computer it runs on.
fn redirect_ok(uri: &str) -> bool {
    // No user name or backslash before the host, so the host the approval page shows is the
    // one the browser goes to.
    let authority = uri.split_once("://").map_or("", |(_, rest)| rest.split(['/', '?']).next().unwrap_or_default());
    uri.len() <= 2000
        && !uri.contains('#')
        && !uri.chars().any(|c| c.is_control() || c.is_whitespace())
        && !authority.contains(['@', '\\'])
        && (uri.starts_with("https://") || ["http://localhost", "http://127.0.0.1", "http://[::1]"].iter().any(|l| uri.strip_prefix(l).is_some_and(|rest| rest.is_empty() || rest.starts_with([':', '/']))))
}

/// Dynamic client registration (RFC 7591): any agent may register, as MCP clients do on their
/// first connection. Registering grants nothing; the person approves each sign-in.
async fn register(State(app): State<App>, crate::http::Client(from): crate::http::Client, body: Bytes) -> Response {
    let Ok(body) = serde_json::from_slice::<Value>(&body) else { return oauth_error(StatusCode::BAD_REQUEST, "invalid_client_metadata", "The registration isn't JSON.") };
    let redirects: Vec<String> = body["redirect_uris"].as_array().into_iter().flatten().filter_map(|u| u.as_str().map(str::to_string)).collect();
    if redirects.is_empty() || redirects.len() > 10 || !redirects.iter().all(|u| redirect_ok(u)) {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_redirect_uri", "Each redirect URI must be https, or http on localhost.");
    }
    let name: String = body["client_name"].as_str().unwrap_or("An AI agent").trim().chars().filter(|c| !c.is_control()).take(100).collect();
    let name = if name.is_empty() { "An AI agent".to_string() } else { name };
    let at = now();
    if too_many_registrations(&from, at) {
        return oauth_error(StatusCode::TOO_MANY_REQUESTS, "invalid_client_metadata", "Too many sign-ins were started from this address. Try again in an hour.");
    }
    let cloud = lock_cloud(&app.cloud);
    let db = cloud.db();
    // Sign-in apps that never got a token are cleared after a day. One that has is kept: the
    // agent remembers its client id and signs in with it again.
    let _ = db.execute("DELETE FROM oauth_clients WHERE used = 0 AND created < ?1 AND id NOT IN (SELECT client FROM oauth_codes)", [at - 24 * 60 * 60]);
    let count: i64 = db.query_row("SELECT count(*) FROM oauth_clients WHERE used = 0", [], |r| r.get(0)).unwrap_or(MAX_CLIENTS);
    if count >= MAX_CLIENTS {
        return oauth_error(StatusCode::TOO_MANY_REQUESTS, "invalid_client_metadata", "Too many sign-ins are waiting. Try again tomorrow.");
    }
    let id = cloud.id();
    if db.execute("INSERT INTO oauth_clients (id, name, redirects, created) VALUES (?1, ?2, ?3, ?4)", params![id, name, redirects.join("\n"), at]).is_err() {
        return oauth_error(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "The server couldn't save the registration.");
    }
    with_cors((StatusCode::CREATED, Json(json!({ "client_id": id, "client_name": name, "redirect_uris": redirects, "token_endpoint_auth_method": "none", "grant_types": ["authorization_code"], "response_types": ["code"], "client_id_issued_at": at }))).into_response())
}

fn form(s: &str) -> HashMap<String, String> {
    s.split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), crate::dav::percent_decode(&v.replace('+', " ")).unwrap_or_default())).collect()
}

/// A sign-in as the agent asked for it, checked against its registration.
struct Ask {
    client: String,
    name: String,
    redirect: String,
    challenge: String,
    state: Option<String>,
    rights: Vec<String>,
}

fn ask_of(cloud: &Cloud, q: &HashMap<String, String>) -> Result<Ask, String> {
    let client = q.get("client_id").cloned().unwrap_or_default();
    let Some((name, redirects)) = cloud.db().query_row("SELECT name, redirects FROM oauth_clients WHERE id = ?1", [&client], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))).optional().ok().flatten() else {
        return Err("This sign-in comes from an agent this server doesn't know. Connect the agent to the server again.".into());
    };
    let redirect = q.get("redirect_uri").cloned().unwrap_or_default();
    if !redirect_ok(&redirect) || !redirects.lines().any(|r| r == redirect) {
        return Err("This sign-in would send you somewhere the agent didn't register. Connect the agent to the server again.".into());
    }
    let challenge = q.get("code_challenge").cloned().unwrap_or_default();
    if q.get("response_type").map(String::as_str) != Some("code") || q.get("code_challenge_method").map(String::as_str) != Some("S256") || challenge.len() < 43 || challenge.len() > 128 {
        return Err("This sign-in isn't one this server accepts: it needs a code with PKCE (S256).".into());
    }
    let rights = q.get("scope").map(|s| s.split_whitespace().filter(|r| RIGHTS.contains(r)).map(str::to_string).collect()).unwrap_or_default();
    Ok(Ask { client, name, redirect, challenge, state: q.get("state").cloned(), rights })
}

fn back_to(redirect: &str, params: &[(&str, &str)]) -> String {
    let joined: Vec<String> = params.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect();
    format!("{redirect}{}{}", if redirect.contains('?') { "&" } else { "?" }, joined.join("&"))
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The agent sends the person here; a paired browser approves it on the server's page.
async fn authorize(State(app): State<App>, uri: Uri) -> Response {
    let query = uri.query().unwrap_or_default().to_string();
    let checked = ask_of(&lock_cloud(&app.cloud), &form(&query));
    match checked {
        Ok(_) => (StatusCode::FOUND, [(header::LOCATION, format!("/approve?{query}")), (header::CACHE_CONTROL, "no-store".to_string())]).into_response(),
        Err(why) => (StatusCode::BAD_REQUEST, [(header::CACHE_CONTROL, "no-store")], Html(format!("<!doctype html><meta charset=utf-8><title>Burrow Bubble</title><p style=\"font:16px system-ui;margin:3em auto;max-width:32em\">{}</p>", why.replace('<', "&lt;")))).into_response(),
    }
}

fn computer(app: &App, headers: &HeaderMap) -> Result<Session, Error> {
    let who = session(&app.cloud, headers)?;
    if who.scope != Scope::Full {
        return Err(Error::Forbidden("Let agents in from a computer: a phone can't give access to your data.".into()));
    }
    Ok(who)
}

fn rights_of(body: &Value) -> Result<Vec<String>, Error> {
    let rights: Vec<String> = body["rights"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(str::to_string)).collect();
    if rights.iter().any(|r| !RIGHTS.contains(&r.as_str())) {
        return Err(Error::BadRequest("That isn't something an agent can be given.".into()));
    }
    Ok(rights)
}

/// The approval page asks what a sign-in is for.
async fn request(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let who = computer(&app, &headers)?;
    let cloud = lock_cloud(&app.cloud);
    let ask = ask_of(&cloud, &form(body["query"].as_str().unwrap_or_default())).map_err(Error::BadRequest)?;
    let host = ask.redirect.split("://").nth(1).and_then(|r| r.split(['/', '?']).next()).unwrap_or_default().to_string();
    let readable = match &who.instance {
        Some(i) => crate::ai::answer(&cloud, i)?["items"]["notes"].as_array().into_iter().flatten().filter(|v| v["ai"] == true && v["memories"] != true).count(),
        None => 0,
    };
    Ok(Json(json!({ "name": ask.name, "returns_to": host, "asked": ask.rights, "readable": readable })))
}

/// The person approves (with the rights they ticked) or declines; the answer is where the
/// browser goes next, back to the agent.
async fn approve(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let who = computer(&app, &headers)?;
    let rights = rights_of(&body)?;
    let cloud = lock_cloud(&app.cloud);
    let ask = ask_of(&cloud, &form(body["query"].as_str().unwrap_or_default())).map_err(Error::BadRequest)?;
    let state = ask.state.clone().unwrap_or_default();
    let mut answer: Vec<(&str, &str)> = Vec::new();
    if rights.is_empty() || body["approve"].as_bool() != Some(true) {
        answer.push(("error", "access_denied"));
        if !state.is_empty() {
            answer.push(("state", &state));
        }
        return Ok(Json(json!({ "go": back_to(&ask.redirect, &answer) })));
    }
    let code = cloud.token();
    cloud.db().execute("INSERT INTO oauth_codes (digest, client, person, rights, redirect, challenge, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![hash(&code), ask.client, who.person, rights.join(" "), ask.redirect, ask.challenge, now() + CODE_SECONDS])?;
    let iss = origin(&headers);
    answer.push(("code", &code));
    if !state.is_empty() {
        answer.push(("state", &state));
    }
    answer.push(("iss", &iss));
    Ok(Json(json!({ "go": back_to(&ask.redirect, &answer) })))
}

fn b64url(bytes: &[u8]) -> String {
    const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..=chunk.len() {
            out.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

/// Makes an agent's token, kept as its digest.
fn add_agent(cloud: &Cloud, person: &str, name: &str, rights: &[String], made: &str, at: i64) -> Result<(String, String), Error> {
    let (id, token) = (cloud.id(), format!("rca_{}", cloud.token()));
    cloud.db().execute("INSERT INTO agents (id, person, name, rights, digest, made, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![id, person, name, rights.join(" "), hash(&token), made, at])?;
    cloud.audit(at, Some(person), None, "let an agent in", &format!("{name} ({})", rights.join(" ")));
    Ok((id, token))
}

/// The code from an approved sign-in, exchanged for the agent's token (PKCE checked).
async fn exchange(State(app): State<App>, body: Bytes) -> Response {
    let f = form(&String::from_utf8_lossy(&body));
    if f.get("grant_type").map(String::as_str) != Some("authorization_code") {
        return oauth_error(StatusCode::BAD_REQUEST, "unsupported_grant_type", "Only an approved sign-in's code is exchanged here.");
    }
    let cloud = lock_cloud(&app.cloud);
    let code = f.get("code").cloned().unwrap_or_default();
    let found: Option<(String, String, String, String, String, i64)> =
        cloud.db().query_row("SELECT client, person, rights, redirect, challenge, expires FROM oauth_codes WHERE digest = ?1", [hash(&code)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).optional().ok().flatten();
    // A code works once, right or wrong.
    let _ = cloud.db().execute("DELETE FROM oauth_codes WHERE digest = ?1 OR expires < ?2", params![hash(&code), now()]);
    let Some((client, person, rights, redirect, challenge, expires)) = found else { return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", "That code isn't one this server gave, or it was used already.") };
    let verifier = f.get("code_verifier").cloned().unwrap_or_default();
    let ok = expires >= now() && f.get("client_id") == Some(&client) && f.get("redirect_uri") == Some(&redirect) && b64url(digest(&SHA256, verifier.as_bytes()).as_ref()) == challenge;
    if !ok {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant", "That code doesn't match this sign-in, or it expired.");
    }
    let name: String = cloud.db().query_row("SELECT name FROM oauth_clients WHERE id = ?1", [&client], |r| r.get(0)).unwrap_or_else(|_| "An AI agent".into());
    let rights: Vec<String> = rights.split_whitespace().map(str::to_string).collect();
    match add_agent(&cloud, &person, &name, &rights, "sign-in", now()) {
        Ok((_, token)) => {
            let _ = cloud.db().execute("UPDATE oauth_clients SET used = ?1 WHERE id = ?2", params![now(), client]);
            with_cors(([(header::CACHE_CONTROL, "no-store")], Json(json!({ "access_token": token, "token_type": "Bearer", "scope": rights.join(" ") }))).into_response())
        }
        Err(_) => oauth_error(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "The server couldn't save the agent."),
    }
}

/// The switch and the agents let in, for the server's page.
async fn list(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let who = session(&app.cloud, &headers)?;
    let cloud = lock_cloud(&app.cloud);
    let mut stmt = cloud.db().prepare("SELECT id, name, rights, made, created, last_used FROM agents WHERE person = ?1 ORDER BY created DESC, id")?;
    let agents: Vec<Value> = stmt
        .query_map([&who.person], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "rights": r.get::<_, String>(2)?.split_whitespace().collect::<Vec<_>>(), "made": r.get::<_, String>(3)?, "created": r.get::<_, i64>(4)?, "last_used": r.get::<_, i64>(5)? })))?
        .collect::<Result<_, _>>()?;
    Ok(Json(json!({ "agents": agents, "rights": RIGHTS })))
}

/// A token made by hand, for an agent that can't sign in (a script, or a header in Claude Code).
async fn make(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let who = computer(&app, &headers)?;
    let rights = rights_of(&body)?;
    if rights.is_empty() {
        return Err(Error::BadRequest("Tick at least one thing the agent may do.".into()));
    }
    let name = clean_name(body["name"].as_str().unwrap_or_default(), "The agent's name")?;
    let cloud = lock_cloud(&app.cloud);
    let (id, token) = add_agent(&cloud, &who.person, &name, &rights, "hand", now())?;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "name": name, "rights": rights, "token": token, "url": format!("{}/mcp", origin(&headers)) }))).into_response())
}

async fn forget(State(app): State<App>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, Error> {
    let who = computer(&app, &headers)?;
    let cloud = lock_cloud(&app.cloud);
    if cloud.db().execute("DELETE FROM agents WHERE id = ?1 AND person = ?2", params![id, who.person])? == 0 {
        return Err(Error::NotFound);
    }
    cloud.audit(now(), Some(&who.person), Some(&who.device), "forgot an agent", &id);
    Ok(StatusCode::NO_CONTENT)
}

/// An agent signed in with its token, and what it may do.
pub struct Agent {
    pub id: String,
    pub name: String,
    pub instance: String,
    pub rights: Vec<String>,
}

impl Agent {
    pub fn may(&self, right: &str) -> bool {
        self.rights.iter().any(|r| r == right)
    }
}

/// The agent a bearer token belongs to, or None when the token isn't an agent's.
pub fn agent_of(cloud: &Cloud, token: &str) -> Option<Agent> {
    let (id, name, rights, instance): (String, String, String, Option<String>) =
        cloud.db().query_row("SELECT a.id, a.name, a.rights, p.instance FROM agents a JOIN people p ON p.id = a.person WHERE a.digest = ?1", [hash(token)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional().ok().flatten()?;
    let _ = cloud.db().execute("UPDATE agents SET last_used = ?1 WHERE id = ?2 AND last_used <= ?3", params![now(), id, now() - crate::auth::SEEN_EVERY]);
    Some(Agent { id, name, instance: instance?, rights: rights.split_whitespace().map(str::to_string).collect() })
}

#[cfg(test)]
mod tests {
    #[test]
    fn pkce_challenges_are_base64url_of_the_sha256() {
        // RFC 7636's example.
        let v = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(super::b64url(ring::digest::digest(&ring::digest::SHA256, v.as_bytes()).as_ref()), "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
    }

    #[test]
    fn only_https_or_this_computer_is_a_redirect() {
        for ok in ["https://claude.ai/api/mcp/auth_callback", "http://localhost:6274/oauth/callback", "http://127.0.0.1/cb"] {
            assert!(super::redirect_ok(ok), "{ok}");
        }
        for bad in
            ["http://example.com/cb", "http://localhost.evil.com/cb", "javascript:alert(1)", "https://a.b/#x", "https://claude.ai.callback@evil.example/cb", "https://claude.ai\\@evil.example/cb", "https://claude.ai\\.evil.example/cb", "https://claude.ai /cb", "http://localhost@evil.example/cb"]
        {
            assert!(!super::redirect_ok(bad), "{bad}");
        }
    }
}
