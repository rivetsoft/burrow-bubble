//! Notes shared by link: a note of the person's own, readable by anyone with its link, on a plain
//! page of this server with nothing else of theirs on it.
//!
//! A link is a row (note_links): the note by its vault and path, and a token of 32 random bytes,
//! kept as it is so the owner can copy the link again. Its page, /s/TOKEN, reads the note as it
//! is saved now, so an edit shows the next time the page is opened. Pictures the note embeds from
//! its vault are served through the link (/s/TOKEN/file), and nothing else in the vault is: a link
//! to another note leads to that note's own page when it's shared too, and is plain text when it
//! isn't. Pictures from other sites are left out, so opening the page tells no one else.
//!
//! Only a paired computer of the person whose vault it is makes a link, changes how long it works
//! or makes a new one; any of their devices can list and end them. A guest has no vault of their
//! own, so has none. The pages say noindex, keep their address out of Referer headers, and are
//! limited per address, with a ceiling for the whole server.

use crate::auth::{Cloud, Error, Scope, Session};
use crate::http::{App, Client, lock_cloud, now, session};
use crate::notes::{self, MEMORIES};
use axum::Router;
use axum::extract::{Json, Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch};
use rivet_md::{Block, Inline, Style};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::IpAddr;

/// How long a link can work, in days; 0 is until it's turned off.
pub const DAYS: [i64; 4] = [0, 1, 7, 30];
/// The most requests one address makes to shared pages and their pictures in a minute.
const PER_MINUTE: u32 = 120;
/// The most the whole server answers in a minute, whoever asks.
const ALL_PER_MINUTE: u32 = 3000;
/// Addresses remembered before the ones from earlier minutes are dropped.
const CLIENTS: usize = 10_000;

/// The page may load its stylesheet and the note's pictures from this server, and nothing else.
const POLICY: &str = "default-src 'none'; style-src 'self'; img-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Requests to shared pages this minute, per address and for the whole server.
#[derive(Default)]
pub(crate) struct Hits {
    clients: HashMap<String, (i64, u32)>,
    all: (i64, u32),
}

impl Hits {
    /// Counts a request, and says whether it's under the limits.
    pub(crate) fn take(&mut self, client: &str, now: i64) -> bool {
        let minute = now.div_euclid(60);
        if self.clients.len() >= CLIENTS {
            self.clients.retain(|_, (m, _)| *m == minute);
        }
        let bump = |slot: &mut (i64, u32), limit: u32| {
            if slot.0 != minute {
                *slot = (minute, 0);
            }
            slot.1 = slot.1.saturating_add(1);
            slot.1 <= limit
        };
        let all = bump(&mut self.all, ALL_PER_MINUTE);
        let one = bump(self.clients.entry(client.to_string()).or_default(), PER_MINUTE);
        all && one
    }
}

/// Where a link's note is.
pub(crate) struct Shared {
    instance: String,
    vault: String,
    path: String,
}

fn days_ok(days: i64) -> Result<(), Error> {
    if DAYS.contains(&days) { Ok(()) } else { Err(Error::BadRequest("Choose never, 1 day, 7 days or 30 days.".into())) }
}

fn expires(days: i64, now: i64) -> Option<i64> {
    (days > 0).then(|| now + days * 86_400)
}

impl Cloud {
    /// The instance a person shares notes from, when this device may make links.
    fn link_maker(by: &Session) -> Result<String, Error> {
        let instance = by.instance.clone().ok_or_else(|| Error::Forbidden("Only someone with their own Burrow Bubble on this server can share notes by link.".into()))?;
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("Share a note by link from a computer.".into()));
        }
        Ok(instance)
    }

    fn drop_expired(&self, now: i64) -> Result<(), Error> {
        self.db().execute("DELETE FROM note_links WHERE expires IS NOT NULL AND expires <= ?1", [now])?;
        Ok(())
    }

    /// A link as the owner sees it: the note, and whether the note is still there. Its title is
    /// the file's name here; [`titled`] reads the note for the title it has now.
    #[allow(clippy::too_many_arguments)]
    fn link_json(&self, instance: &str, id: &str, token: &str, vault: &str, path: &str, created: i64, expires: Option<i64>) -> Value {
        let here = matches!(notes::row(self.db(), instance, vault, path), Ok(Some((_, _, false))));
        let title = notes::summary(path, "").0;
        json!({ "id": id, "token": token, "vault": vault, "path": path, "title": title, "created": created, "expires": expires, "gone": !here })
    }

    /// The notes this person shares by link, by vault and place.
    pub fn note_links(&self, by: &Session, now: i64) -> Result<Vec<Value>, Error> {
        let Some(instance) = &by.instance else { return Ok(Vec::new()) };
        self.drop_expired(now)?;
        let mut stmt = self.db().prepare("SELECT id, token, vault, path, created, expires FROM note_links WHERE instance = ?1 ORDER BY vault COLLATE NOCASE, path COLLATE NOCASE")?;
        let rows: Vec<(String, String, String, String, i64, Option<i64>)> = stmt.query_map([instance], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<Result<_, _>>()?;
        Ok(rows.into_iter().map(|(id, token, vault, path, created, expires)| self.link_json(instance, &id, &token, &vault, &path, created, expires)).collect())
    }

    /// Shares a note by link, or sets how long its link works when it has one already.
    pub fn make_note_link(&mut self, by: &Session, vault: &str, path: &str, days: i64, now: i64) -> Result<Value, Error> {
        let instance = Self::link_maker(by)?;
        days_ok(days)?;
        if vault == MEMORIES {
            return Err(Error::Forbidden("Rivet memories can't be shared.".into()));
        }
        notes::has_vault(self.db(), &instance, vault)?;
        if !notes::path_ok(path) || !path.ends_with(".md") || !matches!(notes::row(self.db(), &instance, vault, path)?, Some((_, _, false))) {
            return Err(Error::NotFound);
        }
        self.drop_expired(now)?;
        let (id, token) = (self.id(), self.token());
        self.db().execute(
            "INSERT INTO note_links (id, token, by_person, instance, vault, path, created, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (instance, vault, path) DO UPDATE SET expires = excluded.expires",
            params![id, token, by.person, instance, vault, path, now, expires(days, now)],
        )?;
        self.audit(now, Some(&by.person), Some(&by.device), "shared a note by link", "");
        self.one_link(&instance, "vault = ?2 AND path = ?3", params![instance, vault, path])
    }

    fn one_link(&self, instance: &str, which: &str, p: impl rusqlite::Params) -> Result<Value, Error> {
        let row: Option<(String, String, String, String, i64, Option<i64>)> = self.db().query_row(&format!("SELECT id, token, vault, path, created, expires FROM note_links WHERE instance = ?1 AND {which}"), p, |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).optional()?;
        let (id, token, vault, path, created, expires) = row.ok_or(Error::NotFound)?;
        Ok(self.link_json(instance, &id, &token, &vault, &path, created, expires))
    }

    /// Changes a link: how long it works from now ("days"), or a new address in place of the old
    /// one ("regenerate"), which stops the old one working at once.
    pub fn change_note_link(&mut self, by: &Session, id: &str, change: &Value, now: i64) -> Result<Value, Error> {
        let instance = Self::link_maker(by)?;
        self.drop_expired(now)?;
        self.one_link(&instance, "id = ?2", params![instance, id])?;
        let days = change.get("days").map(|d| d.as_i64().ok_or_else(|| Error::BadRequest("Choose never, 1 day, 7 days or 30 days.".into()))).transpose()?;
        let regenerate = change.get("regenerate").and_then(Value::as_bool).unwrap_or(false);
        if days.is_none() && !regenerate {
            return Err(Error::BadRequest("Choose how long the link works, or make a new one.".into()));
        }
        if let Some(days) = days {
            days_ok(days)?;
            self.db().execute("UPDATE note_links SET expires = ?1 WHERE id = ?2", params![expires(days, now), id])?;
        }
        if regenerate {
            self.db().execute("UPDATE note_links SET token = ?1 WHERE id = ?2", params![self.token(), id])?;
            self.audit(now, Some(&by.person), Some(&by.device), "made a new link to a shared note", "");
        }
        self.one_link(&instance, "id = ?2", params![instance, id])
    }

    /// Stops sharing a note by link: the link stops working at once.
    pub fn end_note_link(&mut self, by: &Session, id: &str, now: i64) -> Result<(), Error> {
        let instance = by.instance.clone().ok_or(Error::NotFound)?;
        if self.db().execute("DELETE FROM note_links WHERE id = ?1 AND instance = ?2", params![id, instance])? == 0 {
            return Err(Error::NotFound);
        }
        self.audit(now, Some(&by.person), Some(&by.device), "stopped sharing a note by link", "");
        Ok(())
    }

    /// The note a link opens, while it works: while the note is there and the person who shared
    /// it is still on the server. Deleting a note or removing its person ends its link too; this
    /// holds for links left from before they did.
    pub(crate) fn link_target(&self, token: &str, now: i64) -> Result<Option<Shared>, Error> {
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(None);
        }
        Ok(self
            .db()
            .query_row(
                "SELECT l.instance, l.vault, l.path FROM note_links l JOIN people p ON p.id = l.by_person AND p.left_at IS NULL
                 WHERE l.token = ?1 AND (l.expires IS NULL OR l.expires > ?2)
                 AND EXISTS (SELECT 1 FROM note_files f WHERE f.instance = l.instance AND f.vault = l.vault AND f.path = l.path AND f.deleted = 0)",
                params![token, now],
                |r| Ok(Shared { instance: r.get(0)?, vault: r.get(1)?, path: r.get(2)? }),
            )
            .optional()?)
    }

    /// The notes of a vault shared by link now, by place, with each one's token.
    pub(crate) fn linked_in(&self, instance: &str, vault: &str, now: i64) -> Result<HashMap<String, String>, Error> {
        let mut stmt = self.db().prepare("SELECT path, token FROM note_links WHERE instance = ?1 AND vault = ?2 AND (expires IS NULL OR expires > ?3)")?;
        let rows = stmt.query_map(params![instance, vault, now], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        Ok(rows)
    }
}

/// A note deleted from its vault: its link ends, so a note written later at the same place isn't
/// shared by it.
pub(crate) fn deleted(db: &rusqlite::Connection, instance: &str, vault: &str, path: &str) -> Result<(), Error> {
    db.execute("DELETE FROM note_links WHERE instance = ?1 AND vault = ?2 AND path = ?3", params![instance, vault, path])?;
    Ok(())
}

/// A note moved in its vault: its link goes with it.
pub(crate) fn moved(db: &rusqlite::Connection, instance: &str, vault: &str, from: &str, to: &str) -> Result<(), Error> {
    db.execute("UPDATE OR REPLACE note_links SET path = ?4 WHERE instance = ?1 AND vault = ?2 AND path = ?3", params![instance, vault, from, to])?;
    Ok(())
}

/// The server's address as this request reached it, and whether anyone but this computer can
/// open a link made from it: not when it's localhost or a loopback address.
pub(crate) fn address(headers: &HeaderMap) -> (String, bool) {
    let origin = crate::agents::origin(headers);
    let host = origin.split_once("://").map_or(origin.as_str(), |(_, h)| h);
    let outside = !only_here(host);
    (origin, outside)
}

/// Whether a host (with its port, if any) names this computer only.
fn only_here(host: &str) -> bool {
    let bare = bare_host(host);
    match bare.parse::<IpAddr>() {
        Ok(ip) => ip.to_canonical().is_loopback() || ip.is_unspecified(),
        Err(_) => {
            let name = bare.trim_end_matches('.').to_ascii_lowercase();
            name == "localhost" || name.ends_with(".localhost")
        }
    }
}

/// A host without its port or an IPv6 address's brackets.
fn bare_host(host: &str) -> &str {
    match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(rest),
        None if host.matches(':').count() == 1 => host.split(':').next().unwrap_or(host),
        None => host,
    }
}

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/note-links", get(list).post(make)).route("/api/v1/note-links/{id}", patch(change).delete(end)).route("/s/{token}", get(page)).route("/s/{token}/file", get(file))
}

/// A link with its note's title as the note has it now. The note is read here, with the server's
/// lock let go.
fn titled(data: &std::path::Path, by: &Session, mut link: Value) -> Value {
    if let (Some(instance), Some(vault), Some(path)) = (&by.instance, link["vault"].as_str(), link["path"].as_str())
        && let Ok(text) = std::fs::read_to_string(notes::vault_dir(data, instance, vault).join(path))
    {
        link["title"] = json!(notes::summary(path, &text).0);
    }
    link
}

fn with_url(mut link: Value, origin: &str) -> Value {
    link["url"] = json!(format!("{origin}/s/{}", link["token"].as_str().unwrap_or_default()));
    link
}

/// The person's links, the server's address as the Share panel tells it, and whether this
/// device may make links.
async fn list(State(app): State<App>, headers: HeaderMap) -> Result<Response, Error> {
    let by = session(&app.cloud, &headers)?;
    let (origin, outside) = address(&headers);
    notes::blocking(move || {
        let (links, data) = {
            let cloud = lock_cloud(&app.cloud);
            (cloud.note_links(&by, now())?, cloud.data.clone())
        };
        let links: Vec<Value> = links.into_iter().map(|l| with_url(titled(&data, &by, l), &origin)).collect();
        let may = by.instance.is_some() && by.scope == Scope::Full;
        Ok(([(header::CACHE_CONTROL, "no-store")], Json(json!({ "links": links, "address": { "outside": outside }, "may_share": may }))).into_response())
    })
    .await
}

/// Shares a note by link ("vault", "path", "days"), or changes how long its link works.
async fn make(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let by = session(&app.cloud, &headers)?;
    let (origin, ..) = address(&headers);
    notes::blocking(move || {
        let text = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        let (link, data) = {
            let mut cloud = lock_cloud(&app.cloud);
            (cloud.make_note_link(&by, &text("vault"), &text("path"), body["days"].as_i64().unwrap_or(0), now())?, cloud.data.clone())
        };
        Ok((StatusCode::CREATED, [(header::CACHE_CONTROL, "no-store")], Json(with_url(titled(&data, &by, link), &origin))).into_response())
    })
    .await
}

async fn change(State(app): State<App>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Result<Response, Error> {
    let by = session(&app.cloud, &headers)?;
    let (origin, ..) = address(&headers);
    notes::blocking(move || {
        let (link, data) = {
            let mut cloud = lock_cloud(&app.cloud);
            (cloud.change_note_link(&by, &id, &body, now())?, cloud.data.clone())
        };
        Ok(([(header::CACHE_CONTROL, "no-store")], Json(with_url(titled(&data, &by, link), &origin))).into_response())
    })
    .await
}

async fn end(State(app): State<App>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, Error> {
    let by = session(&app.cloud, &headers)?;
    lock_cloud(&app.cloud).end_note_link(&by, &id, now())?;
    Ok(StatusCode::NO_CONTENT)
}

/// The headers every shared page and picture has: never indexed, never cached, never framed.
fn private(res: &mut Response) {
    let h = res.headers_mut();
    h.insert("x-robots-tag", HeaderValue::from_static("noindex, nofollow, noarchive"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
}

fn theme_of(uri: &Uri) -> &'static str {
    match notes::query(uri).get("theme").map(String::as_str) {
        Some("light") => " data-theme=\"light\"",
        Some("dark") => " data-theme=\"dark\"",
        _ => "",
    }
}

/// A whole page: the head every shared page has, then its body.
fn html(status: StatusCode, theme: &str, title: &str, body: &str) -> Response {
    let page = format!(
        "<!doctype html>\n<html lang=\"en\"{theme}>\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width, initial-scale=1, viewport-fit=cover\">\n<meta name=\"robots\" content=\"noindex, nofollow, noarchive\">\n<meta name=\"referrer\" content=\"no-referrer\">\n<title>{}</title>\n<link rel=\"icon\" href=\"/app/icon.svg\" type=\"image/svg+xml\">\n<link rel=\"stylesheet\" href=\"/app/shared.css\">\n</head>\n<body>\n<main class=\"page\">\n{body}\n</main>\n<footer class=\"foot\">Shared from Burrow Bubble</footer>\n</body>\n</html>\n",
        esc(title)
    );
    let mut res = (status, [(header::CONTENT_TYPE, "text/html; charset=utf-8")], page).into_response();
    res.headers_mut().insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
    private(&mut res);
    res
}

fn notice(status: StatusCode, theme: &str, title: &str, text: &str) -> Response {
    html(status, theme, title, &format!("<section class=\"notice\"><h1>{}</h1><p>{}</p></section>", esc(title), esc(text)))
}

fn gone(theme: &str) -> Response {
    notice(StatusCode::NOT_FOUND, theme, "This link doesn't work", "It was turned off, it expired or the note was deleted. Ask the person who shared it for a new link.")
}

fn busy(theme: &str) -> Response {
    notice(StatusCode::TOO_MANY_REQUESTS, theme, "Too many requests", "Wait a minute, then reload the page.")
}

/// A shared note's page: its title, when it was last saved, and its text.
async fn page(State(app): State<App>, Client(from): Client, Path(token): Path<String>, uri: Uri) -> Response {
    let theme = theme_of(&uri);
    let now = now();
    let made = tokio::task::spawn_blocking(move || {
        // The server's lock is held for the link and its vault's records, then let go while the note is read.
        let mut cloud = lock_cloud(&app.cloud);
        if !cloud.link_hits.take(&from, now) {
            return busy(theme);
        }
        let Ok(Some(s)) = cloud.link_target(&token, now) else { return gone(theme) };
        let Ok(Some((_, _, false))) = notes::row(cloud.db(), &s.instance, &s.vault, &s.path) else { return gone(theme) };
        let file = notes::vault_dir(&cloud.data, &s.instance, &s.vault).join(&s.path);
        let modified: i64 = cloud.db().query_row("SELECT modified FROM note_files WHERE instance = ?1 AND vault = ?2 AND path = ?3", params![s.instance, s.vault, s.path], |r| r.get(0)).unwrap_or(0);
        let Ok(vault) = Vault::read(&cloud, &s, now) else { return gone(theme) };
        drop(cloud);
        let Ok(text) = std::fs::read_to_string(file) else { return gone(theme) };
        let title = notes::summary(&s.path, &text).0;
        let (body, _) = render(&text, &title, &s.path, &token, &vault);
        let when = chrono::DateTime::from_timestamp(modified, 0).map(|d| format!("<p class=\"when\">Updated {}</p>", d.format("%B %-d, %Y"))).unwrap_or_default();
        html(StatusCode::OK, theme, &title, &format!("<article class=\"note\">\n<header><h1>{}</h1>{when}</header>\n{body}</article>", esc(&title)))
    })
    .await;
    made.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// A picture the shared note shows, and nothing else in its vault.
async fn file(State(app): State<App>, Client(from): Client, Path(token): Path<String>, uri: Uri) -> Response {
    let now = now();
    let made = tokio::task::spawn_blocking(move || {
        let mut cloud = lock_cloud(&app.cloud);
        if !cloud.link_hits.take(&from, now) {
            let mut res = StatusCode::TOO_MANY_REQUESTS.into_response();
            private(&mut res);
            return res;
        }
        let missing = || {
            let mut res = StatusCode::NOT_FOUND.into_response();
            private(&mut res);
            res
        };
        let Ok(Some(s)) = cloud.link_target(&token, now) else { return missing() };
        let want = notes::query(&uri).get("path").cloned().unwrap_or_default();
        let dir = notes::vault_dir(&cloud.data, &s.instance, &s.vault);
        let Ok(vault) = Vault::read(&cloud, &s, now) else { return missing() };
        drop(cloud);
        let Ok(text) = std::fs::read_to_string(dir.join(&s.path)) else { return missing() };
        let (_, pictures) = render(&text, "", &s.path, &token, &vault);
        if !pictures.contains(&want) {
            return missing();
        }
        let (Some(kind), Ok(bytes)) = (notes::picture_kind(&want), std::fs::read(dir.join(&want))) else { return missing() };
        let mut res = ([(header::CONTENT_TYPE, kind), (header::CONTENT_SECURITY_POLICY, "sandbox")], bytes).into_response();
        private(&mut res);
        res
    })
    .await;
    made.unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

/// What a shared note's page needs to know about its vault: its notes, which of them are shared
/// by link, and which pictures are in it.
pub(crate) struct Vault {
    notes: Vec<String>,
    linked: HashMap<String, String>,
    pictures: std::collections::HashSet<String>,
}

impl Vault {
    fn read(cloud: &Cloud, s: &Shared, now: i64) -> Result<Vault, Error> {
        let mut stmt = cloud.db().prepare("SELECT path FROM note_files WHERE instance = ?1 AND vault = ?2 AND deleted = 0")?;
        let paths: Vec<String> = stmt.query_map(params![s.instance, s.vault], |r| r.get(0))?.collect::<Result<_, _>>()?;
        let (notes, pictures) = paths.into_iter().partition::<Vec<_>, _>(|p| p.ends_with(".md"));
        Ok(Vault { notes, linked: cloud.linked_in(&s.instance, &s.vault, now)?, pictures: pictures.into_iter().filter(|p| notes::picture_kind(p).is_some()).collect() })
    }
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// A place in the vault a note points to, from the note's folder: None for another site, or a
/// place outside the vault.
fn resolve(folder: &str, target: &str) -> Option<String> {
    let target = target.split(['#', '?']).next().unwrap_or_default();
    if target.is_empty() || target.contains("://") || target.contains(':') {
        return None;
    }
    let target = crate::dav::percent_decode(target).unwrap_or_else(|| target.to_string());
    let mut at: Vec<&str> = if target.starts_with('/') { Vec::new() } else { folder.split('/').filter(|s| !s.is_empty()).collect() };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                at.pop()?;
            }
            p => at.push(p),
        }
    }
    let path = at.join("/");
    notes::path_ok(&path).then_some(path)
}

/// Draws a note as HTML, from its Markdown, and gives the pictures it shows from its vault.
fn render(text: &str, title: &str, path: &str, token: &str, vault: &Vault) -> (String, Vec<String>) {
    let mut body = text;
    if let Some(rest) = text.strip_prefix("---\n").or_else(|| text.strip_prefix("---\r\n"))
        && let Some(end) = rest.find("\n---")
    {
        body = rest[end + 4..].trim_start_matches(['-', '\r', '\n']);
    }
    let mut blocks = rivet_md::parse(body);
    // The note's own first heading when it says the title the page already shows.
    if let Some(Block::Heading(1, t)) = blocks.first()
        && t.trim().eq_ignore_ascii_case(title.trim())
    {
        blocks.remove(0);
    }
    let folder = path.rsplit_once('/').map_or("", |(f, _)| f);
    let mut r = Draw { folder, token, vault, pictures: Vec::new(), out: String::new() };
    for b in &blocks {
        r.block(b);
    }
    (r.out, r.pictures)
}

struct Draw<'a> {
    folder: &'a str,
    token: &'a str,
    vault: &'a Vault,
    pictures: Vec<String>,
    out: String,
}

impl Draw<'_> {
    fn block(&mut self, b: &Block) {
        match b {
            Block::Heading(n, t) => {
                let n = (n + 1).min(6);
                self.out.push_str(&format!("<h{n}>"));
                self.inline(t);
                self.out.push_str(&format!("</h{n}>\n"));
            }
            Block::Para(lines) => {
                self.out.push_str("<p>");
                for (i, (line, hard)) in lines.iter().enumerate() {
                    self.inline(line);
                    if i + 1 < lines.len() {
                        self.out.push_str(if *hard { "<br>\n" } else { "\n" });
                    }
                }
                self.out.push_str("</p>\n");
            }
            Block::Code { text, .. } => self.out.push_str(&format!("<pre><code>{}</code></pre>\n", esc(text))),
            Block::Quote(inner) => {
                self.out.push_str("<blockquote>\n");
                for b in inner {
                    self.block(b);
                }
                self.out.push_str("</blockquote>\n");
            }
            Block::List(items) => {
                self.out.push_str("<ul class=\"list\">\n");
                for it in items {
                    let done = it.task == Some(true) || it.sign == Some(rivet_md::Sign::Cancelled);
                    let id = it.id.as_ref().map(|id| format!(" id=\"^{}\"", esc(id))).unwrap_or_default();
                    self.out.push_str(&format!("<li class=\"d{}{}\"{id}>", it.depth.min(5), if done { " done" } else { "" }));
                    match (it.task, it.number, it.sign) {
                        (Some(true), _, _) => self.out.push_str("<span class=\"box x\" role=\"img\" aria-label=\"Done\"></span>"),
                        (Some(false), _, _) => self.out.push_str(&format!("<span class=\"box{}\" role=\"img\" aria-label=\"{}\"></span>", if it.doing { " half" } else { "" }, if it.doing { "Started" } else { "To do" })),
                        (None, _, Some(sign)) => {
                            let glyph = match sign {
                                rivet_md::Sign::Migrated => "&gt;",
                                rivet_md::Sign::Scheduled => "&lt;",
                                rivet_md::Sign::Cancelled => "&times;",
                                rivet_md::Sign::Event => "&#9675;",
                                rivet_md::Sign::Note => "&ndash;",
                            };
                            self.out.push_str(&format!("<span class=\"num\" role=\"img\" aria-label=\"{}\">{glyph}</span>", sign.label()));
                        }
                        (None, Some(n), None) => self.out.push_str(&format!("<span class=\"num\">{n}.</span>")),
                        (None, None, None) => self.out.push_str("<span class=\"bul\" aria-hidden=\"true\"></span>"),
                    }
                    match (it.heading, it.quote) {
                        (0, false) => self.out.push_str("<span class=\"it\">"),
                        (0, true) => self.out.push_str("<span class=\"it q\">"),
                        (n, _) => self.out.push_str(&format!("<span class=\"it h{}\">", n.min(6))),
                    }
                    self.inline(&it.text);
                    self.out.push_str("</span>");
                    if !it.more.is_empty() {
                        self.out.push_str("<div class=\"more\">\n");
                        for b in &it.more {
                            self.block(b);
                        }
                        self.out.push_str("</div>");
                    }
                    self.out.push_str("</li>\n");
                }
                self.out.push_str("</ul>\n");
            }
            Block::Table { head, rows } => {
                self.out.push_str("<div class=\"table\"><table>\n<thead><tr>");
                for c in head {
                    self.out.push_str("<th>");
                    self.inline(c);
                    self.out.push_str("</th>");
                }
                self.out.push_str("</tr></thead>\n<tbody>\n");
                for row in rows {
                    self.out.push_str("<tr>");
                    for c in row {
                        self.out.push_str("<td>");
                        self.inline(c);
                        self.out.push_str("</td>");
                    }
                    self.out.push_str("</tr>\n");
                }
                self.out.push_str("</tbody></table></div>\n");
            }
            Block::Rule => self.out.push_str("<hr>\n"),
        }
    }

    fn styled(&mut self, text: &str, st: &Style) {
        if st.code {
            self.out.push_str(&format!("<code>{}</code>", esc(text)));
            return;
        }
        let tags: Vec<&str> = [(st.bold, "strong"), (st.italic, "em"), (st.strike, "s")].into_iter().filter(|(on, _)| *on).map(|(_, t)| t).collect();
        for t in &tags {
            self.out.push_str(&format!("<{t}>"));
        }
        self.out.push_str(&esc(text));
        for t in tags.iter().rev() {
            self.out.push_str(&format!("</{t}>"));
        }
    }

    /// Another note's page, when it's shared by link too.
    fn note_page(&self, path: &str) -> Option<String> {
        self.vault.linked.get(path).map(|t| format!("/s/{t}"))
    }

    /// The note a wiki link names: by its file's name or its place, as Rivet Notes finds it.
    fn wiki(&self, target: &str) -> Option<String> {
        let t = target.split('#').next().unwrap_or_default().trim().trim_end_matches(".md").to_lowercase();
        let stem = |p: &str| p.rsplit('/').next().unwrap_or(p).trim_end_matches(".md").to_lowercase();
        self.vault.notes.iter().find(|p| stem(p) == t).or_else(|| self.vault.notes.iter().find(|p| p.trim_end_matches(".md").to_lowercase() == t)).cloned()
    }

    fn inline(&mut self, s: &str) {
        for part in rivet_md::inlines(s) {
            match part {
                Inline::Text(t, st) => self.styled(&t, &st),
                Inline::Tag(t) => self.out.push_str(&format!("<span class=\"tag\">#{}</span>", esc(&t))),
                Inline::Link(label, url, st) => {
                    let href = if let Some(web) = rivet_marks::page::safe_url(&url) {
                        Some((web, true))
                    } else if let Some(name) = url.strip_prefix("[[").and_then(|u| u.strip_suffix("]]")) {
                        self.wiki(name).and_then(|p| self.note_page(&p)).map(|h| (h, false))
                    } else {
                        resolve(self.folder, &url).and_then(|p| self.note_page(&p)).map(|h| (h, false))
                    };
                    match &href {
                        Some((h, true)) => self.out.push_str(&format!("<a href=\"{}\" rel=\"noopener noreferrer nofollow ugc\">", esc(h))),
                        Some((h, false)) => self.out.push_str(&format!("<a href=\"{}\">", esc(h))),
                        None => self.out.push_str("<span class=\"nolink\">"),
                    }
                    self.styled(&label, &st);
                    self.out.push_str(if href.is_some() { "</a>" } else { "</span>" });
                }
                Inline::Image { alt, src } => {
                    let Some(path) = resolve(self.folder, &src).filter(|p| self.vault.pictures.contains(p)) else { continue };
                    self.out.push_str(&format!("<img src=\"/s/{}/file?path={}\" alt=\"{}\" loading=\"lazy\">", self.token, enc(&path), esc(&alt)));
                    self.pictures.push(path);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_in};
    use crate::notes::tests::raw;

    fn owner(addr: &str, code: &str) -> String {
        let (_, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        bearer(&owner["token"])
    }

    fn put(addr: &str, auth: &str, vault: &str, path: &str, body: &[u8]) {
        assert_eq!(raw(addr, "PUT", &format!("/api/v1/notes/{vault}/file?path={}&base=0", enc(path).replace('/', "%2F")), auth, body).0, 200, "{path}");
    }

    /// A page without a token: what anyone on the internet sees.
    fn open(addr: &str, path: &str) -> (u16, String, Vec<u8>) {
        raw(addr, "GET", path, "none", b"")
    }

    fn page_path(link: &Value) -> String {
        format!("/s/{}", link["token"].as_str().unwrap())
    }

    #[test]
    fn a_note_shared_by_link_opens_for_anyone_until_it_is_turned_off() {
        let (addr, code, _data) = start_in("note-links");
        let aaron = owner(&addr, &code);
        let auth = [("Authorization", aaron.as_str())];
        call(&addr, "POST", "/api/v1/notes", &auth, Some(json!({ "name": "Work" })));
        put(
            &addr,
            &aaron,
            "Work",
            "Plans/Trip.md",
            b"---\ntitle: Trip\ntags: [travel]\n---\n# Trip\n\nSee [[Packing]], [[Diary]] and [the site](https://example.org).\n\n- [x] Book <script>alert(1)</script>\n- [ ] Pack\n\n![map](../Attachments/map%20one.png)\n![far](https://tracker.example/pixel.png)\n",
        );
        put(&addr, &aaron, "Work", "Packing.md", b"# Packing\n\n- Charger\n");
        put(&addr, &aaron, "Work", "Diary.md", b"# Private\n\nSecret words.\n");
        put(&addr, &aaron, "Work", "Attachments/map one.png", b"\x89PNG\r\n\x1a\nmap");
        put(&addr, &aaron, "Work", "Attachments/other.png", b"\x89PNG\r\n\x1a\nother");

        // Nothing shared yet: the list is empty and the person's computer may share.
        let (s, _, got) = call(&addr, "GET", "/api/v1/note-links", &auth, None);
        assert_eq!((s, &got["links"], &got["may_share"]), (200, &json!([]), &json!(true)));
        assert_eq!(got["address"], json!({ "outside": false }), "127.0.0.1 is this computer only");

        // Share the trip for 7 days, then the packing list.
        let (s, _, trip) = call(&addr, "POST", "/api/v1/note-links", &auth, Some(json!({ "vault": "Work", "path": "Plans/Trip.md", "days": 7 })));
        assert_eq!(s, 201, "{trip}");
        assert_eq!((trip["title"].as_str(), trip["gone"].as_bool()), (Some("Trip"), Some(false)));
        assert!(trip["expires"].as_i64().unwrap() > now() + 6 * 86_400);
        assert_eq!(trip["url"].as_str().unwrap(), format!("http://{addr}{}", page_path(&trip)));
        assert_eq!(trip["token"].as_str().unwrap().len(), 64);
        let (_, _, packing) = call(&addr, "POST", "/api/v1/note-links", &auth, Some(json!({ "vault": "Work", "path": "Packing.md" })));
        assert_eq!(packing["expires"], Value::Null, "never, by default");

        // The page: the note, read only, with nothing about whose it is.
        let (s, head, body) = open(&addr, &page_path(&trip));
        let html = String::from_utf8(body).unwrap();
        assert_eq!(s, 200, "{html}");
        let head = head.to_lowercase();
        for h in ["x-robots-tag: noindex", "referrer-policy: no-referrer", "cache-control: no-store", "content-security-policy: default-src 'none'", "x-frame-options: deny"] {
            assert!(head.contains(h), "{h} in {head}");
        }
        assert!(html.contains("<meta name=\"robots\" content=\"noindex"));
        assert!(html.contains("<h1>Trip</h1>") && html.matches("Trip</h").count() == 1, "the note's own heading isn't shown twice: {html}");
        assert!(html.contains("Shared from Burrow Bubble"));
        assert!(!html.contains("Aaron") && !html.contains("Latitude") && !html.contains("Work"), "no account details: {html}");
        assert!(html.contains("Book &lt;script&gt;alert(1)&lt;/script&gt;") && !html.contains("<script"), "text is never markup");
        assert!(html.contains(&format!("<a href=\"{}\">Packing</a>", page_path(&packing))), "a shared note links to its page");
        assert!(html.contains("<span class=\"nolink\">Diary</span>") && !html.contains("Secret"), "a note not shared is plain text");
        assert!(html.contains("<a href=\"https://example.org\" rel=\"noopener noreferrer nofollow ugc\">the site</a>"));
        assert!(!html.contains("tracker.example"), "pictures from other sites are left out");
        let pic = format!("{}/file?path=Attachments/map%20one.png", page_path(&trip));
        assert!(html.contains(&format!("<img src=\"{pic}\" alt=\"map\"")), "{html}");

        // Its picture comes through the link; nothing else in the vault does.
        let (s, head, bytes) = open(&addr, &pic);
        assert_eq!((s, bytes.as_slice()), (200, b"\x89PNG\r\n\x1a\nmap".as_slice()));
        assert!(head.to_lowercase().contains("content-type: image/png") && head.to_lowercase().contains("x-robots-tag: noindex"));
        for other in ["Attachments/other.png", "Diary.md", "Plans/Trip.md", "../x"] {
            assert_eq!(open(&addr, &format!("{}/file?path={}", page_path(&trip), enc(other))).0, 404, "{other}");
        }

        // The page follows edits: it reads the note as it's saved now.
        let (_, _, ch) = call(&addr, "GET", "/api/v1/notes/Work/changes?since=0", &auth, None);
        let v = ch["files"].as_array().unwrap().iter().find(|f| f["path"] == "Plans/Trip.md").unwrap()["version"].as_i64().unwrap();
        assert_eq!(raw(&addr, "PUT", &format!("/api/v1/notes/Work/file?path=Plans%2FTrip.md&base={v}"), &aaron, b"# Trip\n\nChanged plans.\n").0, 200);
        assert!(String::from_utf8(open(&addr, &page_path(&trip)).2).unwrap().contains("Changed plans."));

        // The notes list marks what's shared.
        let (_, _, list) = call(&addr, "GET", "/api/v1/notes/Work/notes", &auth, None);
        let marked: Vec<&str> = list["notes"].as_array().unwrap().iter().filter(|n| n["link"] == true).map(|n| n["path"].as_str().unwrap()).collect();
        assert_eq!(marked.len(), 2, "{marked:?}");

        // A new link: the old address stops working at once.
        let (s, _, again) = call(&addr, "PATCH", &format!("/api/v1/note-links/{}", trip["id"].as_str().unwrap()), &auth, Some(json!({ "regenerate": true, "days": 0 })));
        assert_eq!(s, 200, "{again}");
        assert_ne!(again["token"], trip["token"]);
        assert_eq!(again["expires"], Value::Null);
        assert_eq!(open(&addr, &page_path(&trip)).0, 404);
        assert_eq!(open(&addr, &page_path(&again)).0, 200);
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/note-links/{}", trip["id"].as_str().unwrap()), &auth, Some(json!({ "days": 3 }))).0, 400);

        // Moving the note takes its link along.
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/move", &auth, Some(json!({ "from": "Plans", "to": "Trips" }))).0, 200);
        let (_, _, got) = call(&addr, "GET", "/api/v1/note-links", &auth, None);
        assert!(got["links"].as_array().unwrap().iter().any(|l| l["path"] == "Trips/Trip.md"), "{got}");
        assert_eq!(open(&addr, &page_path(&again)).0, 200);

        // Turned off: the page says the link doesn't work, and so does a made-up one.
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/note-links/{}", again["id"].as_str().unwrap()), &auth, None).0, 204);
        let (s, _, body) = open(&addr, &page_path(&again));
        assert_eq!(s, 404);
        assert!(String::from_utf8(body).unwrap().contains("This link doesn&#39;t work"));
        assert_eq!(open(&addr, &format!("/s/{}", "0".repeat(64))).0, 404);
        assert_eq!(open(&addr, "/s/nope").0, 404);

        // What can't be shared.
        for (vault, path) in [("Work", "Missing.md"), ("Work", "Attachments/map one.png"), ("Nope", "a.md"), ("Rivet memories", "rivets/x.md")] {
            assert!(matches!(call(&addr, "POST", "/api/v1/note-links", &auth, Some(json!({ "vault": vault, "path": path }))).0, 403 | 404), "{vault}/{path}");
        }
        assert_eq!(call(&addr, "POST", "/api/v1/note-links", &auth, Some(json!({ "vault": "Work", "path": "Packing.md", "days": 2 }))).0, 400);
        assert_eq!(call(&addr, "GET", "/api/v1/note-links", &[], None).0, 401);

        // The log says a note was shared, never which.
        let (_, _, audit) = call(&addr, "GET", "/api/v1/audit", &auth, None);
        let text = audit.to_string();
        assert!(text.contains("shared a note by link") && text.contains("stopped sharing a note by link") && !text.contains("Trip"), "{text}");
    }

    #[test]
    fn a_phone_or_a_guest_makes_no_links() {
        let (addr, code, _data) = start_in("note-links-scope");
        let aaron = owner(&addr, &code);
        let auth = [("Authorization", aaron.as_str())];
        call(&addr, "POST", "/api/v1/notes", &auth, Some(json!({ "name": "Recipes" })));
        put(&addr, &aaron, "Recipes", "Soup.md", b"# Soup\n");
        let (_, _, link) = call(&addr, "POST", "/api/v1/note-links", &auth, Some(json!({ "vault": "Recipes", "path": "Soup.md" })));

        // A phone lists the links and turns one off, but makes and changes none.
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &auth, Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        let phone = bearer(&phone["token"]);
        let ph = [("Authorization", phone.as_str())];
        let (_, _, got) = call(&addr, "GET", "/api/v1/note-links", &ph, None);
        assert_eq!((got["links"].as_array().unwrap().len(), &got["may_share"]), (1, &json!(false)));
        assert_eq!(call(&addr, "POST", "/api/v1/note-links", &ph, Some(json!({ "vault": "Recipes", "path": "Soup.md" }))).0, 403);
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/note-links/{}", link["id"].as_str().unwrap()), &ph, Some(json!({ "regenerate": true }))).0, 403);

        // A guest the vault is shared with sees none of the owner's links and makes none.
        let (_, _, inv) = call(&addr, "POST", "/api/v1/shares", &auth, Some(json!({ "kind": "vault", "thing": "Recipes", "access": "edit", "name": "Sam" })));
        let (_, _, joined) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "Laptop" })));
        let sam = bearer(&joined["token"]);
        let sa = [("Authorization", sam.as_str())];
        let (_, _, got) = call(&addr, "GET", "/api/v1/note-links", &sa, None);
        assert_eq!((&got["links"], &got["may_share"]), (&json!([]), &json!(false)));
        assert_eq!(call(&addr, "POST", "/api/v1/note-links", &sa, Some(json!({ "vault": "Recipes", "path": "Soup.md" }))).0, 403);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/note-links/{}", link["id"].as_str().unwrap()), &sa, None).0, 404);
        let (_, _, shared) = call(&addr, "GET", "/api/v1/shares", &sa, None);
        let (_, _, list) = call(&addr, "GET", &format!("/api/v1/shared-notes/{}/notes", shared["with_me"][0]["id"].as_str().unwrap()), &sa, None);
        assert_eq!(list["notes"][0]["link"], Value::Null, "only the owner sees the Shared marker");

        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/note-links/{}", link["id"].as_str().unwrap()), &ph, None).0, 204);
        assert_eq!(open(&addr, &page_path(&link)).0, 404);
    }

    #[test]
    fn a_link_moves_with_its_note_and_ends_when_the_note_is_deleted() {
        let (addr, code, _data) = start_in("note-links-deleted");
        let aaron = owner(&addr, &code);
        let auth = [("Authorization", aaron.as_str())];
        call(&addr, "POST", "/api/v1/notes", &auth, Some(json!({ "name": "Notes" })));
        put(&addr, &aaron, "Notes", "Today.md", b"# Today\n\nShared plans.\n");
        let (_, _, link) = call(&addr, "POST", "/api/v1/note-links", &auth, Some(json!({ "vault": "Notes", "path": "Today.md" })));
        assert_eq!(open(&addr, &page_path(&link)).0, 200);

        // Moved: the link goes along.
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Notes/move", &auth, Some(json!({ "from": "Today.md", "to": "Plans.md" }))).0, 200);
        let (s, _, body) = open(&addr, &page_path(&link));
        assert!(s == 200 && String::from_utf8_lossy(&body).contains("Shared plans."));

        // Deleted, then a private note written in its place: the old link shows nothing.
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Notes/remove", &auth, Some(json!({ "path": "Plans.md" }))).0, 200);
        assert_eq!(open(&addr, &page_path(&link)).0, 404);
        put(&addr, &aaron, "Notes", "Plans.md", b"# Private\n\nSecret words.\n");
        let (s, _, body) = open(&addr, &page_path(&link));
        assert!(s == 404 && !String::from_utf8_lossy(&body).contains("Secret"));
        let (_, _, got) = call(&addr, "GET", "/api/v1/note-links", &auth, None);
        assert_eq!(got["links"], json!([]));
    }

    #[test]
    fn an_expired_link_stops_working() {
        let (addr, code, _data) = start_in("note-links-expiry");
        let aaron = owner(&addr, &code);
        let auth = [("Authorization", aaron.as_str())];
        call(&addr, "POST", "/api/v1/notes", &auth, Some(json!({ "name": "Notes" })));
        put(&addr, &aaron, "Notes", "a.md", b"# A\n");
        let (_, _, link) = call(&addr, "POST", "/api/v1/note-links", &auth, Some(json!({ "vault": "Notes", "path": "a.md", "days": 1 })));
        assert_eq!(open(&addr, &page_path(&link)).0, 200);
        let db = rusqlite::Connection::open(crate::store::db_path(&_data)).unwrap();
        db.execute("UPDATE note_links SET expires = ?1", [now() - 1]).unwrap();
        assert_eq!(open(&addr, &page_path(&link)).0, 404);
        let (_, _, got) = call(&addr, "GET", "/api/v1/note-links", &auth, None);
        assert_eq!(got["links"], json!([]), "gone from the list too");
    }

    #[test]
    fn requests_are_limited_per_address_and_for_the_server() {
        let mut h = Hits::default();
        let t = 1_000_020;
        assert!((0..PER_MINUTE).all(|_| h.take("a", t)));
        assert!(!h.take("a", t), "over the minute's limit");
        assert!(h.take("b", t), "another address is counted on its own");
        assert!(h.take("a", t + 60), "the next minute starts over");
        let mut h = Hits::default();
        let busy = (0..ALL_PER_MINUTE + 1).filter(|i| !h.take(&format!("x{i}"), t)).count();
        assert_eq!(busy, 1, "the server's ceiling");
    }

    #[test]
    fn addresses_only_this_computer_reaches() {
        for host in ["localhost:8080", "LOCALHOST.", "notes.localhost", "127.0.0.1", "127.1.2.3:80", "[::1]:8080", "0.0.0.0", "[::ffff:127.0.0.1]"] {
            assert!(only_here(host), "{host}");
        }
        for host in ["192.168.5.151:8080", "box.lan", "rivet.tail1234.ts.net", "cloud.example.org", "[fd12::1]"] {
            assert!(!only_here(host), "{host}");
        }
    }

    #[test]
    fn places_a_note_points_to() {
        assert_eq!(resolve("Plans", "../Attachments/map%20one.png").as_deref(), Some("Attachments/map one.png"));
        assert_eq!(resolve("Plans", "Next.md#Later").as_deref(), Some("Plans/Next.md"));
        assert_eq!(resolve("", "/Top.md").as_deref(), Some("Top.md"));
        for outside in ["../x.png", "https://a.b/c.png", "file:///etc/passwd", "javascript:alert(1)", ".hidden/x.png", ""] {
            assert_eq!(resolve("", outside), None, "{outside}");
        }
    }
}
