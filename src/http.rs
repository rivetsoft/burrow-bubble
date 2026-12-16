//! The HTTP side: the routes, reading a device's token, and turning results into responses.
//!
//! Every route but the page, /health, setup and pairing needs a device token, from an
//! `Authorization: Bearer` header (apps, curl) or the page's cookie (a browser). The cookie is
//! HttpOnly and SameSite=Strict, so the page's script can't read it and other sites can't send it.

use crate::auth::{Cloud, Error, Joined, Kind, Session};
use axum::Router;
use axum::extract::{ConnectInfo, DefaultBodyLimit, FromRef, FromRequestParts, Json, Path, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use serde_json::{Value, json};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};

pub type Shared = Arc<Mutex<Cloud>>;

/// What every route can reach: the server's own records, and each person's Riveting.
#[derive(Clone)]
pub struct App {
    pub cloud: Shared,
    pub rivetings: Arc<crate::riveting::Rivetings>,
}

impl FromRef<App> for Shared {
    fn from_ref(app: &App) -> Shared {
        app.cloud.clone()
    }
}

const COOKIE: &str = "burrow_bubble";
/// The cookie's name while the server was Rivet Cloud, still taken so no browser is signed out.
const OLD_COOKIE: &str = "rivet_cloud";

pub fn router(cloud: Shared, rivetings: Arc<crate::riveting::Rivetings>) -> Router {
    let app = App { cloud, rivetings };
    Router::new()
        .route("/", get(crate::app::index))
        .route("/pair", get(crate::app::index))
        .route("/approve", get(crate::app::index))
        .route("/health", get(health))
        .route("/api/v1/setup", post(set_up))
        .route("/api/v1/pair", post(pair))
        .route("/api/v1/pairings", post(start_pairing))
        .route("/api/v1/me", get(me))
        .route("/api/v1/devices", get(devices))
        .route("/api/v1/devices/{id}", delete(forget).patch(change_device))
        .route("/api/v1/app-passwords", get(app_passwords).post(make_app_password))
        .route("/api/v1/app-passwords/{id}", delete(revoke_app_password))
        .merge(crate::riveting::routes())
        .merge(crate::board::routes())
        .merge(crate::screen::routes())
        .merge(crate::terminal::routes())
        .merge(crate::computer_files::routes())
        .merge(crate::routines::routes())
        .merge(crate::integrations::routes())
        .merge(crate::cal_accounts::routes())
        .merge(crate::calendar::routes())
        .merge(crate::composio::routes())
        .merge(crate::composio::events::routes())
        .merge(crate::computers::routes())
        .merge(crate::app::routes())
        .merge(crate::push::routes())
        .merge(crate::people::routes())
        .merge(crate::shares::routes())
        .merge(crate::note_links::routes())
        .layer(DefaultBodyLimit::max(16 * 1024))
        // Calendar and contacts items are larger than the API's bodies, so /dav has its own limit.
        .merge(crate::dav::routes())
        // So is a first sync of a few thousand bookmarks.
        .merge(crate::bookmarks::routes())
        .merge(crate::favicons::routes())
        .merge(crate::notes::routes())
        .merge(crate::home::routes())
        .merge(crate::settings::routes())
        .merge(crate::shell_profiles::routes())
        .merge(crate::look::routes())
        .merge(crate::picture::routes())
        .merge(crate::agents::routes())
        .merge(crate::ai::routes())
        .merge(crate::mcp::routes())
        .layer(axum::middleware::from_fn_with_state(app.clone(), crate::people::storage_gate))
        .with_state(app)
}

/// The address a request came from, so wrong codes lock out that address and not everyone.
pub(crate) struct Client(pub String);

impl<S: Send + Sync> FromRequestParts<S> for Client
where
    Shared: FromRef<S>,
{
    type Rejection = Error;
    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Client, Error> {
        let ConnectInfo(peer) = *parts.extensions.get::<ConnectInfo<SocketAddr>>().ok_or_else(|| Error::Internal("the connection's address is missing".into()))?;
        let proxies = lock_cloud(&Shared::from_ref(state)).proxies;
        Ok(Client(client(&parts.headers, peer.ip(), proxies)))
    }
}

/// The client's address. Behind proxies, each adds the address it was reached from to
/// X-Forwarded-For, so the client is that many places from the right; with no proxies set the
/// header is ignored, since a client can write anything in it. An IPv6 address counts as its
/// /64, which one home or server usually has to itself.
pub(crate) fn client(headers: &HeaderMap, peer: IpAddr, proxies: usize) -> String {
    let forwarded: Vec<&str> = headers.get_all("x-forwarded-for").iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(',')).map(str::trim).filter(|s| !s.is_empty()).collect();
    let told = if proxies == 0 { None } else { forwarded.get(forwarded.len().saturating_sub(proxies)).and_then(|s| s.parse::<IpAddr>().ok()) };
    match told.unwrap_or(peer).to_canonical() {
        IpAddr::V6(ip) => format!("{}/64", Ipv6Addr::from(u128::from(ip) & !(u64::MAX as u128))),
        ip => ip.to_string(),
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, message) = match self {
            Error::BadRequest(m) => (StatusCode::BAD_REQUEST, m),
            Error::Unauthorized => (StatusCode::UNAUTHORIZED, "This device isn't paired with this server. Pair it with a code from a paired device.".to_string()),
            Error::Forbidden(m) => (StatusCode::FORBIDDEN, m),
            Error::NotFound => (StatusCode::NOT_FOUND, "Not found.".to_string()),
            Error::Conflict(m) => (StatusCode::CONFLICT, m),
            Error::TooMany(m) => (StatusCode::TOO_MANY_REQUESTS, m),
            Error::Internal(detail) => {
                eprintln!("Burrow Bubble: {detail}");
                (StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on the server. Its log has the details.".to_string())
            }
        };
        (status, Json(json!({ "error": message }))).into_response()
    }
}

pub(crate) fn lock_cloud(cloud: &Shared) -> std::sync::MutexGuard<'_, Cloud> {
    cloud.lock().unwrap_or_else(|e| e.into_inner())
}

fn text(body: &Value, key: &str) -> String {
    body.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

pub(crate) fn token_of(headers: &HeaderMap) -> Option<String> {
    if let Some(bearer) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")) {
        return Some(bearer.trim().to_string());
    }
    let jar = || headers.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';'));
    [COOKIE, OLD_COOKIE].into_iter().find_map(|name| jar().find_map(|c| c.trim().strip_prefix(&format!("{name}=")).filter(|t| !t.is_empty()).map(str::to_string)))
}

/// Signs this browser out: the cookie emptied, under its old name too.
pub(crate) fn clear_cookies(headers: &HeaderMap, res: &mut Response) {
    res.headers_mut().insert(header::SET_COOKIE, cookie(headers, "", 0));
    let old = cookie(headers, "", 0).to_str().expect("a plain cookie").replacen(COOKIE, OLD_COOKIE, 1);
    res.headers_mut().append(header::SET_COOKIE, HeaderValue::from_str(&old).expect("a plain cookie"));
}

pub(crate) fn session(cloud: &Shared, headers: &HeaderMap) -> Result<Session, Error> {
    let token = token_of(headers).ok_or(Error::Unauthorized)?;
    lock_cloud(cloud).session(&token, now())
}

/// Behind HTTPS (Coolify's proxy, Caddy, tailscale serve), the cookie is marked Secure.
pub(crate) fn cookie(headers: &HeaderMap, value: &str, max_age: i64) -> HeaderValue {
    let https = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) == Some("https");
    let secure = if https { "; Secure" } else { "" };
    HeaderValue::from_str(&format!("{COOKIE}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={max_age}{secure}")).expect("a plain cookie")
}

/// A browser gets its token as a cookie it can't read; anything else gets it in the reply, once.
pub(crate) fn joined(headers: &HeaderMap, body: &Value, j: Joined) -> Response {
    let mut reply = j.session.to_json();
    if body.get("browser").and_then(Value::as_bool) == Some(true) {
        let mut res = (StatusCode::CREATED, Json(reply)).into_response();
        res.headers_mut().insert(header::SET_COOKIE, cookie(headers, &j.token, 400 * 24 * 60 * 60));
        return res;
    }
    reply["token"] = Value::String(j.token);
    (StatusCode::CREATED, Json(reply)).into_response()
}

async fn health(State(cloud): State<Shared>) -> Result<Json<Value>, Error> {
    let owner = lock_cloud(&cloud).has_owner()?;
    Ok(Json(json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION"), "set_up": owner })))
}

async fn set_up(State(cloud): State<Shared>, headers: HeaderMap, Client(from): Client, Json(body): Json<Value>) -> Result<Response, Error> {
    let j = lock_cloud(&cloud).set_up(&text(&body, "code"), &text(&body, "name"), &text(&body, "device"), &from, now())?;
    Ok(joined(&headers, &body, j))
}

async fn pair(State(cloud): State<Shared>, headers: HeaderMap, Client(from): Client, Json(body): Json<Value>) -> Result<Response, Error> {
    let j = lock_cloud(&cloud).pair(&text(&body, "code"), &text(&body, "device"), &from, now())?;
    Ok(joined(&headers, &body, j))
}

async fn start_pairing(State(cloud): State<Shared>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let by = session(&cloud, &headers)?;
    let kind = Kind::parse(&text(&body, "kind")).ok_or_else(|| Error::BadRequest("Choose computer or phone.".into()))?;
    let p = lock_cloud(&cloud).start_pairing(&by, kind, now())?;
    // The secret goes after # in the link, so it never reaches a proxy's log.
    Ok((StatusCode::CREATED, Json(json!({ "code": p.code, "secret": p.secret, "path": format!("/pair#{}", p.secret), "expires": p.expires }))).into_response())
}

async fn me(State(cloud): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    Ok(Json(session(&cloud, &headers)?.to_json()))
}

async fn devices(State(cloud): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let by = session(&cloud, &headers)?;
    Ok(Json(json!({ "devices": lock_cloud(&cloud).devices(&by)? })))
}

async fn forget(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Result<Response, Error> {
    let by = session(&cloud, &headers)?;
    lock_cloud(&cloud).forget(&by, &id, now())?;
    let mut res = StatusCode::NO_CONTENT.into_response();
    if id == by.device {
        clear_cookies(&headers, &mut res);
    }
    Ok(res)
}

/// Renames a device ("name") or makes a computer a phone ("kind"), and answers with the list.
async fn change_device(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let by = session(&cloud, &headers)?;
    let mut cloud = lock_cloud(&cloud);
    let name = body.get("name").and_then(Value::as_str);
    let kind = body.get("kind").and_then(Value::as_str);
    if name.is_none() && kind.is_none() {
        return Err(Error::BadRequest("Send a new name or kind for the device.".into()));
    }
    if let Some(kind) = kind {
        let kind = Kind::parse(kind).ok_or_else(|| Error::BadRequest("Choose computer or phone.".into()))?;
        cloud.set_kind(&by, &id, kind, now())?;
    }
    if let Some(name) = name {
        cloud.rename(&by, &id, name, now())?;
    }
    Ok(Json(json!({ "devices": cloud.devices(&by)? })))
}

async fn app_passwords(State(cloud): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let by = session(&cloud, &headers)?;
    Ok(Json(json!({ "app_passwords": lock_cloud(&cloud).app_passwords(&by)? })))
}

/// Makes an app password for a calendar or contacts app. The password is in this reply only.
async fn make_app_password(State(cloud): State<Shared>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let by = session(&cloud, &headers)?;
    let (mut made, password) = lock_cloud(&cloud).make_app_password(&by, &text(&body, "name"), now())?;
    made["password"] = Value::String(password);
    made["user"] = Value::String(by.person_name);
    Ok((StatusCode::CREATED, [(header::CACHE_CONTROL, "no-store")], Json(made)).into_response())
}

async fn revoke_app_password(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, Error> {
    let by = session(&cloud, &headers)?;
    lock_cloud(&cloud).revoke_app_password(&by, &id, now())?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::{Read, Write};

    #[test]
    fn a_browser_signed_in_as_rivet_cloud_stays_signed_in_and_signs_out_of_both() {
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, HeaderValue::from_static("theme=dark; rivet_cloud=old-token"));
        assert_eq!(token_of(&headers).as_deref(), Some("old-token"));
        headers.insert(header::COOKIE, HeaderValue::from_static("rivet_cloud=old-token; burrow_bubble=new-token"));
        assert_eq!(token_of(&headers).as_deref(), Some("new-token"), "the new name wins");
        let mut res = StatusCode::NO_CONTENT.into_response();
        clear_cookies(&headers, &mut res);
        let set: Vec<_> = res.headers().get_all(header::SET_COOKIE).iter().map(|v| v.to_str().unwrap().to_string()).collect();
        assert!(set.iter().any(|c| c.starts_with("burrow_bubble=;") && c.contains("Max-Age=0")) && set.iter().any(|c| c.starts_with("rivet_cloud=;") && c.contains("Max-Age=0")), "{set:?}");
    }

    /// A real server on a free port, in its own runtime, for the life of the test. Returns its
    /// address and the setup code it would print.
    fn start(name: &str) -> (String, String) {
        let (addr, code, _) = start_in(name);
        (addr, code)
    }

    /// The same, with the server's data folder.
    pub(crate) fn start_in(name: &str) -> (String, String, std::path::PathBuf) {
        start_with(name, None)
    }

    /// The same, taking attachments up to `attachment_max` bytes when it's set.
    pub(crate) fn start_with(name: &str, attachment_max: Option<u64>) -> (String, String, std::path::PathBuf) {
        start_all(name, attachment_max, |_| None)
    }

    /// The same, with the Rivets' computers `computers` makes for the data folder.
    pub(crate) fn start_all(name: &str, attachment_max: Option<u64>, computers: impl FnOnce(&std::path::Path) -> Option<Arc<crate::computers::Computers>>) -> (String, String, std::path::PathBuf) {
        start_shaped(name, move |r, dir| {
            let r = r.with_computers(computers(dir));
            match attachment_max {
                Some(max) => r.with_attachment_max(max),
                None => r,
            }
        })
    }

    /// The same, with the Rivets' side shaped by `shape` for the data folder.
    pub(crate) fn start_shaped(name: &str, shape: impl FnOnce(crate::riveting::Rivetings, &std::path::Path) -> crate::riveting::Rivetings) -> (String, String, std::path::PathBuf) {
        let (addr, code, dir, _) = start_app(name, shape);
        (addr, code, dir)
    }

    /// The same, giving the server's state too, for checks that run its background work.
    pub(crate) fn start_app(name: &str, shape: impl FnOnce(crate::riveting::Rivetings, &std::path::Path) -> crate::riveting::Rivetings) -> (String, String, std::path::PathBuf, App) {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-http-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let cloud = Cloud::open(dir.clone(), now()).unwrap();
        let code = cloud.setup_code().unwrap().to_string();
        let cloud = Arc::new(Mutex::new(cloud));
        let rivetings = crate::riveting::Rivetings::new(dir.clone(), crate::push::Push::open(dir.clone(), cloud.clone()).unwrap());
        let rivetings = Arc::new(shape(rivetings, &dir));
        let app = App { cloud: cloud.clone(), rivetings: rivetings.clone() };
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        listener.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
            rt.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                axum::serve(listener, router(cloud, rivetings).into_make_service_with_connect_info::<SocketAddr>()).await.unwrap();
            });
        });
        (addr, code, dir, app)
    }

    pub(crate) fn call(addr: &str, method: &str, path: &str, headers: &[(&str, &str)], body: Option<Value>) -> (u16, String, Value) {
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
        if !body.is_empty() {
            req.push_str("Content-Type: application/json\r\n");
        }
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        req.push_str(&body);
        s.write_all(req.as_bytes()).unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).unwrap();
        let (head, rest) = reply.split_once("\r\n\r\n").unwrap();
        let status = head[9..12].parse().unwrap();
        (status, head.to_string(), serde_json::from_str(rest).unwrap_or(Value::Null))
    }

    pub(crate) fn bearer(token: &Value) -> String {
        format!("Bearer {}", token.as_str().unwrap())
    }

    #[test]
    fn a_client_is_its_connection_unless_a_proxy_is_trusted() {
        let peer: IpAddr = "172.18.0.5".parse().unwrap();
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", HeaderValue::from_static("6.6.6.6, 198.51.100.7"));
        assert_eq!(client(&h, peer, 0), "172.18.0.5", "with no proxy, the header is only the client's word");
        assert_eq!(client(&h, peer, 1), "198.51.100.7", "the entry the proxy added");
        assert_eq!(client(&h, peer, 2), "6.6.6.6");
        assert_eq!(client(&h, peer, 3), "6.6.6.6", "fewer entries than proxies: the first");
        assert_eq!(client(&HeaderMap::new(), peer, 1), "172.18.0.5");
        h.insert("x-forwarded-for", HeaderValue::from_static("not an address"));
        assert_eq!(client(&h, peer, 1), "172.18.0.5");
        assert_eq!(client(&HeaderMap::new(), "2001:db8:1:2:3:4:5:6".parse().unwrap(), 0), "2001:db8:1:2::/64");
        assert_eq!(client(&HeaderMap::new(), "::ffff:198.51.100.7".parse().unwrap(), 0), "198.51.100.7");
    }

    #[test]
    fn setup_pairing_and_scopes_over_http() {
        let (addr, code) = start("flow");
        let (status, _, health) = call(&addr, "GET", "/health", &[], None);
        assert_eq!((status, &health["set_up"]), (200, &Value::Bool(false)));

        // Only the page, /health, setup and pairing answer without a token.
        assert_eq!(call(&addr, "GET", "/", &[], None).0, 200);
        assert_eq!(call(&addr, "GET", "/api/v1/me", &[], None).0, 401);
        assert_eq!(call(&addr, "GET", "/api/v1/me", &[("Authorization", "Bearer nope")], None).0, 401);
        assert_eq!(call(&addr, "POST", "/api/v1/pairings", &[], Some(json!({ "kind": "phone" }))).0, 401);

        let wrong = if code == "000-000" { "111-111" } else { "000-000" };
        assert_eq!(call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": wrong, "name": "Aaron", "device": "Latitude" }))).0, 403);
        let (status, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        assert_eq!(status, 201);
        assert_eq!(owner["person"]["role"], "owner");
        let owner_auth = bearer(&owner["token"]);
        assert_eq!(call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "B", "device": "C" }))).0, 409);
        assert_eq!(call(&addr, "GET", "/health", &[], None).2["set_up"], true);

        // The owner's computer makes a phone pairing; the phone joins with the code.
        let (status, _, p) = call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &owner_auth)], Some(json!({ "kind": "phone" })));
        assert_eq!(status, 201);
        assert_eq!(p["path"].as_str().unwrap(), format!("/pair#{}", p["secret"].as_str().unwrap()));
        let (status, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        assert_eq!(status, 201);
        assert_eq!(phone["device"]["scope"], "phone");
        let phone_auth = bearer(&phone["token"]);

        // A phone can't pair devices or forget the computer.
        assert_eq!(call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &phone_auth)], Some(json!({ "kind": "computer" }))).0, 403);
        let owner_device = owner["device"]["id"].as_str().unwrap();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/devices/{owner_device}"), &[("Authorization", &phone_auth)], None).0, 403);

        // A browser pairs with the link's secret and gets a cookie instead of a token.
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &owner_auth)], Some(json!({ "kind": "computer" })));
        let (status, head, browser) = call(&addr, "POST", "/api/v1/pair", &[("X-Forwarded-Proto", "https")], Some(json!({ "code": p["secret"], "device": "Firefox", "browser": true })));
        assert_eq!(status, 201);
        assert!(browser.get("token").is_none());
        let cookie_line = head.lines().find(|l| l.to_ascii_lowercase().starts_with("set-cookie:")).unwrap();
        assert!(cookie_line.contains("HttpOnly") && cookie_line.contains("SameSite=Strict") && cookie_line.contains("Secure"), "{cookie_line}");
        let cookie = cookie_line.split_once(':').unwrap().1.trim().split(';').next().unwrap().to_string();
        let (status, _, me) = call(&addr, "GET", "/api/v1/me", &[("Cookie", &cookie)], None);
        assert_eq!((status, me["device"]["name"].as_str()), (200, Some("Firefox")));

        // The owner sees three devices, forgets the phone, and the phone's token stops working.
        let (_, _, list) = call(&addr, "GET", "/api/v1/devices", &[("Authorization", &owner_auth)], None);
        assert_eq!(list["devices"].as_array().unwrap().len(), 3);
        let phone_device = phone["device"]["id"].as_str().unwrap();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/devices/{phone_device}"), &[("Authorization", &owner_auth)], None).0, 204);
        assert_eq!(call(&addr, "GET", "/api/v1/me", &[("Authorization", &phone_auth)], None).0, 401);
        assert_eq!(call(&addr, "DELETE", "/api/v1/devices/unknown", &[("Authorization", &owner_auth)], None).0, 404);

        // The browser was paired as a computer by mistake: the owner renames it and makes it a
        // phone, after which it can't pair devices; it can't be made a computer again.
        let browser_device = browser["device"]["id"].as_str().unwrap();
        let path = format!("/api/v1/devices/{browser_device}");
        let (status, _, list) = call(&addr, "PATCH", &path, &[("Authorization", &owner_auth)], Some(json!({ "name": "Pixel 9" })));
        assert_eq!(status, 200);
        assert!(list["devices"].as_array().unwrap().iter().any(|d| d["name"] == "Pixel 9"));
        let (status, _, list) = call(&addr, "PATCH", &path, &[("Authorization", &owner_auth)], Some(json!({ "kind": "phone" })));
        assert_eq!(status, 200);
        assert!(list["devices"].as_array().unwrap().iter().any(|d| d["id"] == browser_device && d["scope"] == "phone"));
        assert_eq!(call(&addr, "POST", "/api/v1/pairings", &[("Cookie", &cookie)], Some(json!({ "kind": "phone" }))).0, 403);
        assert_eq!(call(&addr, "PATCH", &path, &[("Authorization", &owner_auth)], Some(json!({ "kind": "computer" }))).0, 403);
        assert_eq!(call(&addr, "PATCH", &path, &[("Cookie", &cookie)], Some(json!({ "name": "Mine" }))).0, 403);
        assert_eq!(call(&addr, "PATCH", &path, &[("Authorization", &owner_auth)], Some(json!({}))).0, 400);
        let owner_path = format!("/api/v1/devices/{owner_device}");
        assert_eq!(call(&addr, "PATCH", &owner_path, &[("Authorization", &owner_auth)], Some(json!({ "kind": "phone" }))).0, 403, "the last computer");
    }

    #[test]
    fn a_body_too_large_is_refused() {
        let (addr, _) = start("large");
        let big = json!({ "code": "x".repeat(20_000), "device": "Pixel" });
        assert_eq!(call(&addr, "POST", "/api/v1/pair", &[], Some(big)).0, 413);
    }
}
