//! Calendars and contacts over CalDAV and CardDAV, at /dav.
//!
//! Each person's calendars and address books are plain folders in their instance, in the vdir
//! layout Rivet Calendar, khal, vdirsyncer and Radicale share: calendars/<name>/ and
//! contacts/<name>/, one .ics or .vcf file per item, with displayname and color beside them. An
//! item's ETag is the SHA-256 of its file, so a file changed by hand on the server is a new
//! version like any other. What the server last saw of each item, and the journal of changes
//! that sync tokens count through, are in the database; they're brought up to date with the
//! folder whenever a collection is read.
//!
//! Every address is the signed-in person's own: /dav/calendars/work/ is that person's Work
//! calendar. No address names a person or an instance, so one person can't ask for another's.
//! Apps sign in with a device's token (Authorization: Bearer, as Rivet Calendar does) or with the
//! person's name and an app password (Basic, as phones' calendar apps, DAVx5 and Thunderbird
//! do). The page's cookie isn't taken here.
//!
//! A calendar or an address book someone shares is in the other person's home too, named for the
//! share (/dav/calendars/@<share id>/), and reached in the sharer's instance through the share,
//! checked again on every request: ending the share ends it at once. Its journal is the sharer's,
//! so both see the same sync tokens. Changes count toward the sharer's storage, and a share to
//! read refuses them. A guest has no calendars of their own, only what's shared with them.
//!
//! The server's lock is taken for the database only, never while files are read, hashed or
//! written, and each request runs off the async workers, so a slow disk or a big address book
//! never holds up sign-in or anyone else's requests. Changes to one person's things take turns.
//!
//! What's kept is the protocols' common core: collections, items, multiget, sync-collection,
//! and calendar-query and addressbook-query by component. A calendar-query's time range for
//! events leaves out the events that have no occurrence near it, with a day to spare either
//! side, so the app still picks its own from what it gets; it isn't applied to tasks, and
//! events aren't expanded. Scheduling between people and free/busy aren't here.

use crate::auth::{Cloud, Error};
use crate::http::{App, Client, Shared, lock_cloud, now, session};
use crate::shares::Grant;
use crate::store;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Json, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get};
use ring::digest::{SHA256, digest};
use rivet_cal::xml;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// The largest item the server takes: a contact with a photo fits.
const MAX_BODY: usize = 4 * 1024 * 1024;
/// Sync tokens are this and the journal's version.
const SYNC: &str = "https://rivetsoft.github.io/ns/sync/";
/// How long a deleted calendar or address book is kept in the data folder's trash.
const TRASH_DAYS: i64 = 30;
/// What starts the name of a collection shared with the person, before the share's id. A person's
/// own collections can't start with it.
const LENT: char = '@';

pub fn routes() -> Router<App> {
    Router::new()
        .route("/.well-known/caldav", any(well_known))
        .route("/.well-known/carddav", any(well_known))
        .route("/dav", any(dav))
        .route("/dav/", any(dav))
        .route("/dav/{*path}", any(dav))
        .route("/api/v1/calendar", get(agenda))
        .route("/api/v1/contacts", get(contacts))
        .route("/api/v1/contacts/{book}/{item}", axum::routing::put(put_contact))
        .layer(DefaultBodyLimit::max(MAX_BODY))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Calendars,
    Contacts,
}

impl Kind {
    fn parse(s: &str) -> Option<Kind> {
        match s {
            "calendars" => Some(Kind::Calendars),
            "contacts" => Some(Kind::Contacts),
            _ => None,
        }
    }
    fn dir(self) -> &'static str {
        match self {
            Kind::Calendars => "calendars",
            Kind::Contacts => "contacts",
        }
    }
    fn ext(self) -> &'static str {
        match self {
            Kind::Calendars => ".ics",
            Kind::Contacts => ".vcf",
        }
    }
    fn mime(self) -> &'static str {
        match self {
            Kind::Calendars => "text/calendar; charset=utf-8",
            Kind::Contacts => "text/vcard; charset=utf-8",
        }
    }
    fn begins(self) -> &'static str {
        match self {
            Kind::Calendars => "BEGIN:VCALENDAR",
            Kind::Contacts => "BEGIN:VCARD",
        }
    }
    fn is_item(self, name: &str) -> bool {
        name.len() > 4 && name.to_ascii_lowercase().ends_with(self.ext())
    }
    fn noun(self) -> &'static str {
        match self {
            Kind::Calendars => "calendar",
            Kind::Contacts => "address book",
        }
    }
    /// The kind of share that gives one of these.
    fn share_kind(self) -> &'static str {
        match self {
            Kind::Calendars => "calendar",
            Kind::Contacts => "contacts",
        }
    }
}

/// A calendar's or an address book's name in someone's instance, for a share of kind "calendar"
/// or "contacts"; None when there's no such collection.
pub(crate) fn collection_name(data: &Path, instance: &str, kind: &str, thing: &str) -> Option<String> {
    let k = if kind == "calendar" { Kind::Calendars } else { Kind::Contacts };
    let dir = store::instance_dir(data, instance).join(k.dir()).join(thing);
    if !plain(thing) || thing.starts_with(LENT) || !real_dir(&dir) {
        return None;
    }
    Some(std::fs::read_to_string(dir.join("displayname")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| thing.to_string()))
}

/// A person's own calendars or address books, each as { id, name }, to choose one to share.
pub(crate) fn collections_of(data: &Path, instance: &str, kind: &str) -> Vec<Value> {
    let k = if kind == "calendar" { Kind::Calendars } else { Kind::Contacts };
    let mut ids: Vec<String> = std::fs::read_dir(store::instance_dir(data, instance).join(k.dir())).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).collect();
    ids.sort();
    ids.into_iter().filter_map(|id| collection_name(data, instance, kind, &id).map(|name| json!({ "id": id, "name": name }))).collect()
}

/// What an address under /dav names.
#[derive(Clone, Debug, PartialEq)]
enum Res {
    Root,
    Principal,
    Home(Kind),
    Collection(Kind, String),
    Item(Kind, String, String),
}

/// A name that is one plain folder or file inside its parent: not hidden, no slashes.
fn plain(s: &str) -> bool {
    !s.is_empty() && !s.starts_with('.') && s.len() <= 200 && !s.contains(['/', '\\']) && !s.chars().any(char::is_control)
}

fn resource(path: &str) -> Option<Res> {
    let rest = path.strip_prefix("/dav")?;
    if !rest.is_empty() && !rest.starts_with('/') {
        return None;
    }
    let parts: Vec<String> = rest.split('/').filter(|s| !s.is_empty()).map(percent_decode).collect::<Option<_>>()?;
    match parts.as_slice() {
        [] => Some(Res::Root),
        [p] if p == "principal" => Some(Res::Principal),
        [k] => Kind::parse(k).map(Res::Home),
        [k, c] if plain(c) => Some(Res::Collection(Kind::parse(k)?, c.clone())),
        [k, c, i] if plain(c) && plain(i) => Some(Res::Item(Kind::parse(k)?, c.clone(), i.clone())),
        _ => None,
    }
}

fn href(res: &Res) -> String {
    match res {
        Res::Root => "/dav/".into(),
        Res::Principal => "/dav/principal/".into(),
        Res::Home(k) => format!("/dav/{}/", k.dir()),
        Res::Collection(k, c) => format!("/dav/{}/{}/", k.dir(), percent_encode(c)),
        Res::Item(k, c, i) => format!("/dav/{}/{}/{}", k.dir(), percent_encode(c), percent_encode(i)),
    }
}

fn percent_encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~@".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub(crate) fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = std::str::from_utf8(b.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// An href's path, when a client sends a whole address.
fn path_of(h: &str) -> &str {
    match h.find("://") {
        Some(i) => h[i + 3..].find('/').map(|j| &h[i + 3 + j..]).unwrap_or("/"),
        None => h,
    }
}

fn etag_of(bytes: &[u8]) -> String {
    let d = digest(&SHA256, bytes);
    format!("\"{}\"", d.as_ref()[..16].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// A file's size and modification time: when they're the same, so is the file.
fn stamp(m: &std::fs::Metadata) -> String {
    let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0);
    format!("{}-{t}", m.len())
}

/// A folder or file that is itself, not a link to somewhere else.
fn real_dir(p: &Path) -> bool {
    p.symlink_metadata().is_ok_and(|m| m.is_dir())
}

fn real_file(p: &Path) -> bool {
    p.symlink_metadata().is_ok_and(|m| m.is_file())
}

/// A color as calendars write it, #rrggbb or #rrggbbaa, kept as #rrggbb.
fn color(s: &str) -> Option<String> {
    let s = s.trim();
    let hex = s.strip_prefix('#')?;
    ((hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit())).then(|| s[..7].to_ascii_lowercase())
}

fn said(status: StatusCode, text: &str) -> Response {
    (status, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text.to_string()).into_response()
}

fn refused(e: Error) -> Response {
    match e {
        Error::Unauthorized => {
            let mut r = said(StatusCode::UNAUTHORIZED, "Sign in with your name and an app password, or this device's token.");
            r.headers_mut().insert(header::WWW_AUTHENTICATE, header::HeaderValue::from_static("Basic realm=\"Burrow Bubble\", charset=\"UTF-8\""));
            r
        }
        // Calendar and contacts apps show a plain message as it is.
        Error::Forbidden(m) => said(StatusCode::FORBIDDEN, &m),
        Error::Conflict(m) => said(StatusCode::CONFLICT, &m),
        e => e.into_response(),
    }
}

fn multistatus(inner: &str, extra: &str) -> Response {
    let body =
        format!(r#"<?xml version="1.0" encoding="utf-8"?><d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:card="urn:ietf:params:xml:ns:carddav" xmlns:cs="http://calendarserver.org/ns/" xmlns:a="http://apple.com/ns/ical/" xmlns:r="{SYNC}">{inner}{extra}</d:multistatus>"#);
    (StatusCode::MULTI_STATUS, [(header::CONTENT_TYPE, "application/xml; charset=utf-8")], body).into_response()
}

fn found(href: &str, props: &str) -> String {
    format!("<d:response><d:href>{}</d:href><d:propstat><d:prop>{props}</d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>", xml::escape(href))
}

fn gone(href: &str) -> String {
    format!("<d:response><d:href>{}</d:href><d:status>HTTP/1.1 404 Not Found</d:status></d:response>", xml::escape(href))
}

const ALLPROP: &[&str] = &["resourcetype", "displayname", "getetag", "getcontenttype", "getcontentlength", "getctag", "sync-token", "calendar-color"];
/// What a person may do with a calendar or address book shared with them to read.
const READ_ONLY: &str = "<d:current-user-privilege-set><d:privilege><d:read/></d:privilege></d:current-user-privilege-set>";
const PRIVILEGES: &str = "<d:current-user-privilege-set><d:privilege><d:all/></d:privilege><d:privilege><d:read/></d:privilege><d:privilege><d:write/></d:privilege><d:privilege><d:write-properties/></d:privilege><d:privilege><d:write-content/></d:privilege><d:privilege><d:bind/></d:privilege><d:privilege><d:unbind/></d:privilege></d:current-user-privilege-set>";

/// The properties a PROPFIND or REPORT asks for, by local name; every common one for allprop
/// or no body.
fn wanted(doc: &xml::Node) -> Vec<String> {
    match doc.all("prop").first() {
        Some(p) if !p.children.is_empty() => p.children.iter().map(|c| c.name.clone()).collect(),
        _ => ALLPROP.iter().map(|s| s.to_string()).collect(),
    }
}

/// A collection deleted, or an account's calendars removed: the shares of them end, and so do
/// invites to them not yet used, so a calendar made later with the same name isn't shared by them.
pub(crate) fn collections_gone(cloud: &Shared, instance: &str, kind: &str, things: &[String]) -> Result<(), Error> {
    let c = lock_cloud(cloud);
    let mut ended = 0;
    for thing in things {
        ended += c.db().execute("DELETE FROM shares WHERE instance = ?1 AND kind = ?2 AND thing = ?3", params![instance, kind, thing])?;
        c.db().execute("DELETE FROM invites WHERE share IS NOT NULL AND json_extract(share, '$.kind') = ?2 AND json_extract(share, '$.thing') = ?3 AND by_person IN (SELECT id FROM people WHERE instance = ?1)", params![instance, kind, thing])?;
    }
    if ended > 0 {
        c.shares_ended.send_replace(());
    }
    Ok(())
}

/// The turn an instance's changes over /dav take, so two apps changing the same item at once
/// can't both pass its If-Match.
fn turn(instance: &str) -> Arc<Mutex<()>> {
    static TURNS: Mutex<Option<HashMap<String, Arc<Mutex<()>>>>> = Mutex::new(None);
    let mut all = TURNS.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_with(HashMap::new);
    all.retain(|_, t| Arc::strong_count(t) > 1);
    all.entry(instance.to_string()).or_default().clone()
}

/// The span a calendar-query asks events in: the time-range of its VEVENT filter, on this
/// computer's clock with a day to spare either side, which covers events with no zone and whole
/// days wherever the app is. None when it gives no range, or only one end of it.
fn event_span(doc: &xml::Node) -> Option<(chrono::NaiveDateTime, chrono::NaiveDateTime)> {
    let filters = doc.all("comp-filter");
    let range = filters.iter().filter(|f| f.attr("name").is_some_and(|n| n.eq_ignore_ascii_case("VEVENT"))).find_map(|f| f.children.iter().find(|c| c.name == "time-range"))?;
    let at = |end: &str| match rivet_cal::When::parse(range.attr(end)?, None)? {
        rivet_cal::When::Date(_) => None,
        w => Some(w.local()),
    };
    let day = chrono::Duration::days(1);
    let (from, to) = (at("start")?, at("end")?);
    (from < to).then(|| (from - day, to + day))
}

/// Whether an item has an event with an occurrence in the span. An item with no event, or one
/// that can't be read, counts: the range is only there to leave out what surely isn't wanted.
fn near(text: &str, from: chrono::NaiveDateTime, to: chrono::NaiveDateTime) -> bool {
    let calendars = rivet_cal::ics::parse(text);
    let mut events = calendars.iter().flat_map(|c| c.subs("VEVENT")).peekable();
    if events.peek().is_none() {
        return true;
    }
    events.any(|c| rivet_cal::Event::from_component(c).is_none_or(|ev| !rivet_cal::expand::hits(&ev, from, to).is_empty()))
}

/// A request's view of one person's calendars and contacts, and of those shared with them.
struct Dav<'a> {
    cloud: &'a Shared,
    data: PathBuf,
    /// The person's instance and its folder; a guest has neither.
    own: Option<(String, PathBuf)>,
    name: String,
    /// The calendars and address books shared with the person, each with its share's id.
    lent: Vec<(String, Kind, Grant)>,
}

/// Where a collection is kept: its instance, its folder, its name in the journal, and the share
/// it's reached through when it's someone else's.
struct Place<'a> {
    instance: &'a str,
    dir: PathBuf,
    key: String,
    lent: Option<&'a Grant>,
}

impl Place<'_> {
    /// Refuses a change to something shared with the person to read only.
    fn writable(&self, k: Kind) -> Result<(), Error> {
        match self.lent {
            Some(g) if !g.edit => Err(Error::Forbidden(format!("{} shared this {} with you to read only, so it can't be changed.", g.by, k.noun()))),
            _ => Ok(()),
        }
    }
}

async fn well_known() -> Response {
    (StatusCode::MOVED_PERMANENTLY, [(header::LOCATION, "/dav/")]).into_response()
}

async fn dav(State(app): State<App>, Client(client): Client, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    if method == Method::OPTIONS {
        return (StatusCode::OK, [("DAV", "1, 3, calendar-access, addressbook, extended-mkcol"), ("Allow", "OPTIONS, GET, HEAD, PUT, DELETE, PROPFIND, PROPPATCH, REPORT, MKCOL, MKCALENDAR")]).into_response();
    }
    let cloud = app.cloud.clone();
    tokio::task::spawn_blocking(move || answer(&cloud, &client, &method, &uri, &headers, &body)).await.unwrap_or_else(|e| refused(Error::Internal(e.to_string())))
}

/// A /dav request, answered on a blocking thread.
fn answer(cloud: &Shared, client: &str, method: &Method, uri: &Uri, headers: &HeaderMap, body: &[u8]) -> Response {
    let signed = {
        let mut c = lock_cloud(cloud);
        signed_in(&mut c, headers, client).and_then(|(person, name, instance)| {
            let mut lent = Vec::new();
            for k in [Kind::Calendars, Kind::Contacts] {
                lent.extend(c.shared_with(&person, k.share_kind())?.into_iter().map(|(id, g)| (id, k, g)));
            }
            Ok((name, instance, lent, c.data.clone()))
        })
    };
    let (name, instance, lent, data) = match signed {
        Ok(w) => w,
        Err(e) => return refused(e),
    };
    let Some(res) = resource(uri.path()) else { return refused(Error::NotFound) };
    if matches!(method.as_str(), "PUT" | "MKCOL" | "MKCALENDAR") {
        // What's added to a shared calendar is kept in the sharer's Burrow Bubble and counts there.
        let to = match &res {
            Res::Collection(k, c) | Res::Item(k, c, _) => c.strip_prefix(LENT).and_then(|id| lent.iter().find(|(i, kind, _)| i == id && kind == k)),
            _ => None,
        };
        let incoming = body.len() as u64;
        let room = match (to, &instance) {
            (Some((_, _, g)), _) => crate::people::room_for(cloud, &g.instance, incoming).map_err(|_| Error::Forbidden(format!("{}'s Burrow Bubble is full, so nothing more fits in what they share. Ask them to make room.", g.by))),
            (None, Some(i)) => crate::people::room_for(cloud, i, incoming),
            (None, None) => Ok(()),
        };
        if let Err(e) = room {
            return refused(e);
        }
    }
    let own = instance.map(|i| {
        let home = store::instance_dir(&data, &i);
        (i, home)
    });
    let d = Dav { cloud, data, own, name, lent };
    let depth = if headers.get("Depth").and_then(|v| v.to_str().ok()).is_some_and(|v| v.trim() == "0") { 0 } else { 1 };
    let text = String::from_utf8_lossy(body);
    let result = match method.as_str() {
        "PROPFIND" => d.propfind(&res, depth, &text),
        "PROPPATCH" => d.proppatch(&res, &text),
        "REPORT" => d.report(&res, &text),
        "GET" | "HEAD" => d.get(&res, *method == Method::HEAD),
        "PUT" => d.put(&res, headers, body),
        "DELETE" => d.delete(&res, headers),
        "MKCOL" | "MKCALENDAR" => d.mkcol(&res, &text),
        _ => Ok(said(StatusCode::METHOD_NOT_ALLOWED, "That isn't something this server does.")),
    };
    result.unwrap_or_else(refused)
}

/// Who a request signs in as: a device's token, or a name and an app password. Gives the
/// person's id, name and instance (a guest has none). Wrong app passwords count against the
/// client's address.
fn signed_in(cloud: &mut Cloud, headers: &HeaderMap, client: &str) -> Result<(String, String, Option<String>), Error> {
    let auth = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or("");
    if let Some(token) = auth.strip_prefix("Bearer ") {
        let s = cloud.session(token.trim(), now())?;
        Ok((s.person, s.person_name, s.instance))
    } else if let Some(basic) = auth.strip_prefix("Basic ") {
        let text = crate::engines::unbase64(basic.trim()).and_then(|b| String::from_utf8(b).ok()).ok_or(Error::Unauthorized)?;
        let (user, password) = text.split_once(':').ok_or(Error::Unauthorized)?;
        cloud.app_password_login(user, password, client, now())
    } else {
        Err(Error::Unauthorized)
    }
}

/// An item as a collection's folder has it now: its name, its ETag and stamp (None: gone), and
/// whether that's a change.
type Seen = (String, Option<(String, String)>, bool);

/// Records an item as it is now (None: gone), with a change in the journal when it changed.
fn note_in(db: &Connection, instance: &str, key: &str, name: &str, now: Option<(&str, &str)>, changed: bool) -> Result<(), rusqlite::Error> {
    match now {
        Some((etag, stamp)) => db.execute(
            "INSERT INTO dav_items (instance, collection, name, etag, stamp) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (instance, collection, name) DO UPDATE SET etag = excluded.etag, stamp = excluded.stamp",
            params![instance, key, name, etag, stamp],
        )?,
        None => db.execute("DELETE FROM dav_items WHERE instance = ?1 AND collection = ?2 AND name = ?3", params![instance, key, name])?,
    };
    if changed {
        db.execute("INSERT INTO dav_changes (instance, collection, name, deleted) VALUES (?1, ?2, ?3, ?4)", params![instance, key, name, now.is_none()])?;
    }
    Ok(())
}

impl Dav<'_> {
    /// Database work, under the server's lock for just as long as it takes.
    fn db<T>(&self, work: impl FnOnce(&Connection) -> Result<T, rusqlite::Error>) -> Result<T, Error> {
        Ok(work(lock_cloud(self.cloud).db())?)
    }

    /// The folder of a kind's collections, made with one collection to start with the first
    /// time it's asked for, as most phones can't make an address book of their own.
    fn kind_dir(&self, k: Kind) -> Result<PathBuf, Error> {
        let (_, home) = self.own.as_ref().ok_or(Error::NotFound)?;
        let dir = home.join(k.dir());
        if !dir.exists() {
            let (name, shown) = match k {
                Kind::Calendars => ("personal", "Personal"),
                Kind::Contacts => ("contacts", "Contacts"),
            };
            let first = dir.join(name);
            store::make_private_dir(&first).map_err(Error::Internal)?;
            std::fs::write(first.join("displayname"), shown).map_err(|e| Error::Internal(e.to_string()))?;
            if k == Kind::Calendars {
                std::fs::write(first.join("color"), "#7287fd").map_err(|e| Error::Internal(e.to_string()))?;
            }
        }
        Ok(dir)
    }

    /// Where a collection is, when it exists: one of the person's own, or one shared with them,
    /// found through its share.
    fn place(&self, k: Kind, c: &str) -> Result<Place<'_>, Error> {
        let (instance, dir, thing, lent) = match c.strip_prefix(LENT) {
            Some(id) => {
                let (_, _, g) = self.lent.iter().find(|(i, kind, _)| i == id && *kind == k).ok_or(Error::NotFound)?;
                (g.instance.as_str(), store::instance_dir(&self.data, &g.instance).join(k.dir()).join(&g.thing), g.thing.as_str(), Some(g))
            }
            None => (self.own.as_ref().ok_or(Error::NotFound)?.0.as_str(), self.kind_dir(k)?.join(c), c, None),
        };
        if real_dir(&dir) { Ok(Place { instance, dir, key: Self::key(k, thing), lent }) } else { Err(Error::NotFound) }
    }

    /// The person's own collections of a kind, then those shared with them.
    fn collections(&self, k: Kind) -> Result<Vec<String>, Error> {
        let mut out: Vec<String> = Vec::new();
        if self.own.is_some() {
            let dir = self.kind_dir(k)?;
            out = std::fs::read_dir(&dir).map_err(|e| Error::Internal(e.to_string()))?.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| plain(n) && !n.starts_with(LENT) && real_dir(&dir.join(n))).collect();
            out.sort();
        }
        out.extend(self.lent.iter().filter(|(_, kind, _)| *kind == k).map(|(id, _, _)| format!("{LENT}{id}")));
        Ok(out)
    }

    fn key(k: Kind, c: &str) -> String {
        format!("{}/{c}", k.dir())
    }

    /// A collection's items and their ETags, after bringing the journal up to date with its
    /// folder: a file added, changed or removed by hand is a change like one made over /dav.
    fn items(&self, k: Kind, c: &str) -> Result<Vec<(String, String)>, Error> {
        let Place { instance, dir, key, .. } = self.place(k, c)?;
        let mut known: HashMap<String, (String, String)> = self.db(|db| {
            let mut stmt = db.prepare("SELECT name, etag, stamp FROM dav_items WHERE instance = ?1 AND collection = ?2")?;
            stmt.query_map(params![instance, key], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, String>(1)?, r.get::<_, String>(2)?))))?.collect()
        })?;
        // The folder is read and its changed files hashed with no lock held; what changed is
        // written to the journal after, in one go.
        let mut seen: Vec<Seen> = Vec::new();
        let mut out = Vec::new();
        for entry in std::fs::read_dir(&dir).map_err(|e| Error::Internal(e.to_string()))?.flatten() {
            let Ok(name) = entry.file_name().into_string() else { continue };
            if !plain(&name) || !k.is_item(&name) {
                continue;
            }
            let Ok(m) = entry.path().symlink_metadata() else { continue };
            if !m.is_file() {
                continue;
            }
            let st = stamp(&m);
            let etag = match known.remove(&name) {
                Some((etag, s)) if s == st => etag,
                old => {
                    let Ok(bytes) = std::fs::read(entry.path()) else { continue };
                    let etag = etag_of(&bytes);
                    let changed = old.map(|o| o.0).as_deref() != Some(etag.as_str());
                    seen.push((name.clone(), Some((etag.clone(), st)), changed));
                    etag
                }
            };
            out.push((name, etag));
        }
        seen.extend(known.into_keys().map(|name| (name, None, true)));
        if !seen.is_empty() {
            self.db(|db| {
                let tx = db.unchecked_transaction()?;
                for (name, now, changed) in &seen {
                    note_in(db, instance, &key, name, now.as_ref().map(|(e, s)| (e.as_str(), s.as_str())), *changed)?;
                }
                tx.commit()
            })?;
        }
        out.sort();
        Ok(out)
    }

    /// Records an item as it is now (None: gone), with a change in the journal when it changed.
    fn note(&self, instance: &str, key: &str, name: &str, now: Option<(&str, &str)>, changed: bool) -> Result<(), Error> {
        self.db(|db| note_in(db, instance, key, name, now, changed))
    }

    /// The collection's place in the journal: its last change.
    fn version(&self, k: Kind, c: &str) -> i64 {
        let Ok(p) = self.place(k, c) else { return 0 };
        self.db(|db| db.query_row("SELECT COALESCE(MAX(version), 0) FROM dav_changes WHERE instance = ?1 AND collection = ?2", params![p.instance, p.key], |r| r.get(0))).unwrap_or(0)
    }

    fn meta(&self, k: Kind, c: &str, file: &str) -> Option<String> {
        std::fs::read_to_string(self.place(k, c).ok()?.dir.join(file)).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    /// An item's file, in its collection wherever that is.
    fn file(&self, k: Kind, c: &str, i: &str) -> Option<PathBuf> {
        Some(self.place(k, c).ok()?.dir.join(i))
    }

    fn prop(&self, res: &Res, name: &str, etag: Option<&str>) -> Option<String> {
        use Res::*;
        let me = "<d:href>/dav/principal/</d:href>";
        Some(match (name, res) {
            ("resourcetype", _) => format!(
                "<d:resourcetype>{}</d:resourcetype>",
                match res {
                    Root | Home(_) => "<d:collection/>",
                    Principal => "<d:collection/><d:principal/>",
                    Collection(Kind::Calendars, _) => "<d:collection/><c:calendar/>",
                    Collection(Kind::Contacts, _) => "<d:collection/><card:addressbook/>",
                    Item(..) => "",
                }
            ),
            ("displayname", Principal) => format!("<d:displayname>{}</d:displayname>", xml::escape(&self.name)),
            ("displayname", Collection(k, c)) => {
                let place = self.place(*k, c).ok();
                let name = self.meta(*k, c, "displayname").unwrap_or_else(|| place.as_ref().map(|p| p.key[k.dir().len() + 1..].to_string()).unwrap_or_else(|| c.clone()));
                // What's shared says who shared it, as the person's calendar app shows only the name.
                let name = match place.and_then(|p| p.lent) {
                    Some(g) => format!("{name} ({})", g.by),
                    None => name,
                };
                format!("<d:displayname>{}</d:displayname>", xml::escape(&name))
            }
            ("current-user-principal", _) => format!("<d:current-user-principal>{me}</d:current-user-principal>"),
            ("principal-url", Principal) => format!("<d:principal-URL>{me}</d:principal-URL>"),
            ("owner", Collection(..)) => format!("<d:owner>{me}</d:owner>"),
            ("calendar-home-set", Root | Principal) => "<c:calendar-home-set><d:href>/dav/calendars/</d:href></c:calendar-home-set>".into(),
            ("addressbook-home-set", Root | Principal) => "<card:addressbook-home-set><d:href>/dav/contacts/</d:href></card:addressbook-home-set>".into(),
            ("current-user-privilege-set", Collection(k, c) | Item(k, c, _)) if self.place(*k, c).ok().and_then(|p| p.lent).is_some_and(|g| !g.edit) => READ_ONLY.into(),
            ("current-user-privilege-set", _) => PRIVILEGES.into(),
            ("supported-report-set", Collection(k, _)) => {
                let (multiget, query) = match k {
                    Kind::Calendars => ("<c:calendar-multiget/>", "<c:calendar-query/>"),
                    Kind::Contacts => ("<card:addressbook-multiget/>", "<card:addressbook-query/>"),
                };
                format!("<d:supported-report-set><d:supported-report><d:report>{multiget}</d:report></d:supported-report><d:supported-report><d:report>{query}</d:report></d:supported-report><d:supported-report><d:report><d:sync-collection/></d:report></d:supported-report></d:supported-report-set>")
            }
            ("supported-calendar-component-set", Collection(Kind::Calendars, _)) => r#"<c:supported-calendar-component-set><c:comp name="VEVENT"/><c:comp name="VTODO"/></c:supported-calendar-component-set>"#.into(),
            ("supported-address-data", Collection(Kind::Contacts, _)) => r#"<card:supported-address-data><card:address-data-type content-type="text/vcard" version="3.0"/><card:address-data-type content-type="text/vcard" version="4.0"/></card:supported-address-data>"#.into(),
            ("calendar-color", Collection(Kind::Calendars, c)) => format!("<a:calendar-color>{}</a:calendar-color>", xml::escape(&self.meta(Kind::Calendars, c, "color")?)),
            // Whether AI may read it (ai.rs), so Rivet Calendar can show it. It's changed through
            // Burrow Bubble's API from a computer, never by PROPPATCH.
            ("ai-access", Collection(k, c)) => {
                let place = self.place(*k, c).ok()?;
                let on = crate::ai::allowed(lock_cloud(self.cloud).db(), &self.data, place.instance, k.share_kind(), &place.key[k.dir().len() + 1..]);
                format!("<r:ai-access>{}</r:ai-access>", if on { "on" } else { "off" })
            }
            ("getctag", Collection(k, c)) => format!("<cs:getctag>{SYNC}{}</cs:getctag>", self.version(*k, c)),
            ("sync-token", Collection(k, c)) => format!("<d:sync-token>{SYNC}{}</d:sync-token>", self.version(*k, c)),
            ("getetag", Item(..)) => format!("<d:getetag>{}</d:getetag>", xml::escape(etag?)),
            ("getcontenttype", Item(k, ..)) => format!("<d:getcontenttype>{}</d:getcontenttype>", k.mime()),
            ("getcontentlength", Item(k, c, i)) => format!("<d:getcontentlength>{}</d:getcontentlength>", self.file(*k, c, i)?.metadata().ok()?.len()),
            ("calendar-data", Item(Kind::Calendars, c, i)) => format!("<c:calendar-data>{}</c:calendar-data>", xml::escape(&std::fs::read_to_string(self.file(Kind::Calendars, c, i)?).ok()?)),
            ("address-data", Item(Kind::Contacts, c, i)) => format!("<card:address-data>{}</card:address-data>", xml::escape(&std::fs::read_to_string(self.file(Kind::Contacts, c, i)?).ok()?)),
            // Properties this server doesn't keep are left out of the answer.
            _ => return None,
        })
    }

    fn props(&self, res: &Res, want: &[String], etag: Option<&str>) -> String {
        want.iter().filter_map(|w| self.prop(res, w, etag)).collect()
    }

    fn propfind(&self, res: &Res, depth: u8, body: &str) -> Result<Response, Error> {
        let want = wanted(&xml::parse(body));
        let mut out = String::new();
        match res {
            Res::Root | Res::Principal => out.push_str(&found(&href(res), &self.props(res, &want, None))),
            Res::Home(k) => {
                out.push_str(&found(&href(res), &self.props(res, &want, None)));
                if depth > 0 {
                    for c in self.collections(*k)? {
                        // A shared collection its sharer deleted is left out.
                        if self.items(*k, &c).is_err() {
                            continue;
                        }
                        let r = Res::Collection(*k, c);
                        out.push_str(&found(&href(&r), &self.props(&r, &want, None)));
                    }
                }
            }
            Res::Collection(k, c) => {
                let items = self.items(*k, c)?;
                out.push_str(&found(&href(res), &self.props(res, &want, None)));
                if depth > 0 {
                    for (name, etag) in items {
                        let r = Res::Item(*k, c.clone(), name);
                        out.push_str(&found(&href(&r), &self.props(&r, &want, Some(&etag))));
                    }
                }
            }
            Res::Item(k, c, i) => {
                let items = self.items(*k, c)?;
                let (_, etag) = items.iter().find(|(n, _)| n == i).ok_or(Error::NotFound)?;
                out.push_str(&found(&href(res), &self.props(res, &want, Some(etag))));
            }
        }
        Ok(multistatus(&out, ""))
    }

    /// Renames or recolors a calendar or address book.
    fn proppatch(&self, res: &Res, body: &str) -> Result<Response, Error> {
        let Res::Collection(k, c) = res else {
            return Err(Error::Forbidden("Only a calendar's or address book's name and color can be changed.".into()));
        };
        let place = self.place(*k, c)?;
        if let Some(g) = place.lent {
            return Err(Error::Forbidden(format!("Only {} can rename or recolor this {}.", g.by, k.noun())));
        }
        let dir = place.dir;
        let doc = xml::parse(body);
        let io = |e: std::io::Error| Error::Internal(e.to_string());
        let mut done = String::new();
        for set in doc.all("set") {
            for p in set.all("prop") {
                for child in &p.children {
                    match (child.name.as_str(), k) {
                        ("displayname", _) => {
                            std::fs::write(dir.join("displayname"), child.text.trim()).map_err(io)?;
                            done.push_str("<d:displayname/>");
                        }
                        ("calendar-color", Kind::Calendars) => {
                            if let Some(c) = color(&child.text) {
                                std::fs::write(dir.join("color"), c).map_err(io)?;
                                done.push_str("<a:calendar-color/>");
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        for remove in doc.all("remove") {
            for p in remove.all("prop") {
                for child in &p.children {
                    let file = match child.name.as_str() {
                        "displayname" => "displayname",
                        "calendar-color" => "color",
                        _ => continue,
                    };
                    let _ = std::fs::remove_file(dir.join(file));
                    done.push_str(if file == "color" { "<a:calendar-color/>" } else { "<d:displayname/>" });
                }
            }
        }
        Ok(multistatus(&found(&href(res), &done), ""))
    }

    fn report(&self, res: &Res, body: &str) -> Result<Response, Error> {
        let doc = xml::parse(body);
        let want = wanted(&doc);
        let has = |n: &str| doc.name == n;
        let mut out = String::new();
        if has("sync-collection") {
            let Res::Collection(k, c) = res else { return Err(Error::Forbidden("Sync a calendar or an address book.".into())) };
            let items = self.items(*k, c)?;
            let current = self.version(*k, c);
            let given = doc.text_of("sync-token").unwrap_or_default();
            let names: Vec<String> = if given.is_empty() {
                items.iter().map(|(n, _)| n.clone()).collect()
            } else {
                let Some(since) = given.strip_prefix(SYNC).and_then(|n| n.parse::<i64>().ok()).filter(|n| *n <= current) else {
                    let body = r#"<?xml version="1.0" encoding="utf-8"?><d:error xmlns:d="DAV:"><d:valid-sync-token/></d:error>"#;
                    return Ok((StatusCode::FORBIDDEN, [(header::CONTENT_TYPE, "application/xml; charset=utf-8")], body).into_response());
                };
                let p = self.place(*k, c)?;
                self.db(|db| {
                    let mut stmt = db.prepare("SELECT DISTINCT name FROM dav_changes WHERE instance = ?1 AND collection = ?2 AND version > ?3 ORDER BY name")?;
                    stmt.query_map(params![p.instance, p.key, since], |r| r.get(0))?.collect::<Result<_, _>>()
                })?
            };
            let etags: HashMap<&str, &str> = items.iter().map(|(n, e)| (n.as_str(), e.as_str())).collect();
            for name in names {
                let etag = etags.get(name.as_str()).copied();
                let r = Res::Item(*k, c.clone(), name);
                match etag {
                    Some(etag) => out.push_str(&found(&href(&r), &self.props(&r, &want, Some(etag)))),
                    None => out.push_str(&gone(&href(&r))),
                }
            }
            return Ok(multistatus(&out, &format!("<d:sync-token>{SYNC}{current}</d:sync-token>")));
        }
        if has("calendar-multiget") || has("addressbook-multiget") {
            let mut listed: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
            for h in doc.all("href") {
                let h = h.text.trim();
                let Some(Res::Item(k, c, i)) = resource(path_of(h)) else {
                    out.push_str(&gone(h));
                    continue;
                };
                let entry = listed.entry((k.dir().to_string(), c.clone())).or_insert_with(|| self.items(k, &c).unwrap_or_default());
                let etag = entry.iter().find(|(n, _)| *n == i).map(|(_, e)| e.clone());
                let r = Res::Item(k, c, i);
                match etag {
                    Some(etag) => out.push_str(&found(&href(&r), &self.props(&r, &want, Some(&etag)))),
                    None => out.push_str(&gone(&href(&r))),
                }
            }
            return Ok(multistatus(&out, ""));
        }
        if has("calendar-query") || has("addressbook-query") {
            let Res::Collection(k, c) = res else { return Err(Error::Forbidden("Ask a calendar or an address book.".into())) };
            let comps: Vec<String> = doc.all("comp-filter").iter().filter_map(|n| n.attr("name")).map(str::to_ascii_uppercase).filter(|n| n != "VCALENDAR").collect();
            let dir = self.place(*k, c)?.dir;
            let span = if *k == Kind::Calendars { event_span(&doc) } else { None };
            for (name, etag) in self.items(*k, c)? {
                if !comps.is_empty() || span.is_some() {
                    let text = std::fs::read_to_string(dir.join(&name)).unwrap_or_default();
                    let upper = text.to_ascii_uppercase();
                    if !comps.is_empty() && !comps.iter().any(|comp| upper.contains(&format!("BEGIN:{comp}"))) {
                        continue;
                    }
                    if let Some((from, to)) = span
                        && !near(&text, from, to)
                    {
                        continue;
                    }
                }
                let r = Res::Item(*k, c.clone(), name);
                out.push_str(&found(&href(&r), &self.props(&r, &want, Some(&etag))));
            }
            return Ok(multistatus(&out, ""));
        }
        Err(Error::Forbidden("This server doesn't make that report.".into()))
    }

    fn get(&self, res: &Res, head: bool) -> Result<Response, Error> {
        match res {
            Res::Item(k, c, i) if k.is_item(i) => {
                let path = self.place(*k, c)?.dir.join(i);
                if !real_file(&path) {
                    return Err(Error::NotFound);
                }
                let bytes = std::fs::read(&path).map_err(|e| Error::Internal(e.to_string()))?;
                let etag = etag_of(&bytes);
                Ok((StatusCode::OK, [(header::CONTENT_TYPE, k.mime().to_string()), (header::ETAG, etag)], if head { Vec::new() } else { bytes }).into_response())
            }
            Res::Item(..) => Err(Error::NotFound),
            _ => Ok(said(StatusCode::OK, "This is Burrow Bubble's calendar and contacts server (CalDAV and CardDAV). Add this address to a calendar or contacts app with your name and an app password, made on a paired computer.")),
        }
    }

    /// Whether a request's If-Match and If-None-Match let it go ahead, given the item's ETag.
    fn allowed(headers: &HeaderMap, current: Option<&str>) -> bool {
        let get = |h| headers.get(h).and_then(|v: &header::HeaderValue| v.to_str().ok()).map(str::trim);
        if let Some(m) = get(header::IF_MATCH) {
            let ok = match current {
                Some(cur) => m == "*" || m.split(',').any(|t| t.trim() == cur),
                None => false,
            };
            if !ok {
                return false;
            }
        }
        if let Some(m) = get(header::IF_NONE_MATCH)
            && let Some(cur) = current
            && (m == "*" || m.split(',').any(|t| t.trim() == cur))
        {
            return false;
        }
        true
    }

    fn put(&self, res: &Res, headers: &HeaderMap, body: &[u8]) -> Result<Response, Error> {
        let Res::Item(k, c, i) = res else { return Ok(said(StatusCode::METHOD_NOT_ALLOWED, "Put an event or a contact inside a calendar or an address book.")) };
        if !k.is_item(i) {
            return Err(Error::Forbidden(format!("An item's name here ends in {}.", k.ext())));
        }
        let place = match self.place(*k, c) {
            Err(Error::NotFound) => return Err(Error::Conflict("There's no such calendar or address book. Make it first.".into())),
            other => other?,
        };
        place.writable(*k)?;
        let turn = turn(place.instance);
        let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
        let dir = &place.dir;
        let text = std::str::from_utf8(body).unwrap_or("");
        if !text.trim_start_matches('\u{feff}').trim_start().to_ascii_uppercase().starts_with(k.begins()) {
            return Ok(said(StatusCode::UNSUPPORTED_MEDIA_TYPE, &format!("This place takes {} items only.", if *k == Kind::Calendars { "iCalendar" } else { "vCard" })));
        }
        let path = dir.join(i);
        let old = if real_file(&path) {
            Some(etag_of(&std::fs::read(&path).map_err(|e| Error::Internal(e.to_string()))?))
        } else if path.symlink_metadata().is_ok() {
            return Err(Error::Forbidden("Something that isn't an item has that name.".into()));
        } else {
            None
        };
        if !Self::allowed(headers, old.as_deref()) {
            return Ok(said(StatusCode::PRECONDITION_FAILED, "It changed on the server since you last had it."));
        }
        let tmp = dir.join(format!(".{i}.rivet-tmp"));
        std::fs::write(&tmp, body).and_then(|_| std::fs::rename(&tmp, &path)).map_err(|e| Error::Internal(e.to_string()))?;
        let etag = etag_of(body);
        let m = path.metadata().map_err(|e| Error::Internal(e.to_string()))?;
        self.note(place.instance, &place.key, i, Some((&etag, &stamp(&m))), old.as_deref() != Some(etag.as_str()))?;
        let status = if old.is_some() { StatusCode::NO_CONTENT } else { StatusCode::CREATED };
        Ok((status, [(header::ETAG, etag)]).into_response())
    }

    fn delete(&self, res: &Res, headers: &HeaderMap) -> Result<Response, Error> {
        match res {
            Res::Item(k, c, i) => {
                let place = self.place(*k, c)?;
                let path = place.dir.join(i);
                if !k.is_item(i) || !real_file(&path) {
                    return Err(Error::NotFound);
                }
                place.writable(*k)?;
                let turn = turn(place.instance);
                let _turn = turn.lock().unwrap_or_else(|e| e.into_inner());
                let etag = etag_of(&std::fs::read(&path).map_err(|e| Error::Internal(e.to_string()))?);
                if !Self::allowed(headers, Some(&etag)) {
                    return Ok(said(StatusCode::PRECONDITION_FAILED, "It changed on the server since you last had it."));
                }
                std::fs::remove_file(&path).map_err(|e| Error::Internal(e.to_string()))?;
                self.note(place.instance, &place.key, i, None, true)?;
                Ok(StatusCode::NO_CONTENT.into_response())
            }
            Res::Collection(k, c) => {
                let place = self.place(*k, c)?;
                if let Some(g) = place.lent {
                    return Err(Error::Forbidden(format!("{} shared this {} with you, so only they can delete it. To stop seeing it, leave it under Shares in Burrow Bubble.", g.by, k.noun())));
                }
                let dir = &place.dir;
                let trash = self.data.join("trash");
                store::make_private_dir(&trash).map_err(Error::Internal)?;
                let at = now();
                // A calendar deleted by mistake can be put back from the trash for 30 days.
                for old in std::fs::read_dir(&trash).into_iter().flatten().flatten() {
                    let when = old.file_name().to_string_lossy().rsplit('-').next().and_then(|t| t.parse::<i64>().ok());
                    if when.is_some_and(|t| t < at - TRASH_DAYS * 24 * 60 * 60) {
                        let _ = std::fs::remove_dir_all(old.path());
                    }
                }
                std::fs::rename(dir, trash.join(format!("{}-{}-{c}-{at}", place.instance, k.dir()))).map_err(|e| Error::Internal(e.to_string()))?;
                self.db(|db| db.execute("DELETE FROM dav_items WHERE instance = ?1 AND collection = ?2", params![place.instance, place.key]))?;
                collections_gone(self.cloud, place.instance, k.share_kind(), std::slice::from_ref(c))?;
                Ok(StatusCode::NO_CONTENT.into_response())
            }
            _ => Err(Error::Forbidden("Only a calendar, an address book or an item can be deleted.".into())),
        }
    }

    /// Makes a calendar or an address book, with the name and color the request gives.
    fn mkcol(&self, res: &Res, body: &str) -> Result<Response, Error> {
        let Res::Collection(k, c) = res else { return Ok(said(StatusCode::METHOD_NOT_ALLOWED, "Make calendars in /dav/calendars/ and address books in /dav/contacts/.")) };
        if c.starts_with(LENT) {
            return Ok(said(StatusCode::METHOD_NOT_ALLOWED, "Names that start with @ are kept for what's shared with you. Choose another name."));
        }
        if self.own.is_none() {
            return Err(Error::Forbidden("As a guest you have only what's shared with you here, so you can't make calendars or address books.".into()));
        }
        let dir = self.kind_dir(*k)?.join(c);
        if dir.symlink_metadata().is_ok() {
            return Ok(said(StatusCode::METHOD_NOT_ALLOWED, "Something with that name is already here."));
        }
        store::make_private_dir(&dir).map_err(Error::Internal)?;
        let doc = xml::parse(body);
        if let Some(name) = doc.text_of("displayname").filter(|n| !n.is_empty()) {
            std::fs::write(dir.join("displayname"), name).map_err(|e| Error::Internal(e.to_string()))?;
        }
        if *k == Kind::Calendars
            && let Some(c) = doc.text_of("calendar-color").as_deref().and_then(color)
        {
            std::fs::write(dir.join("color"), c).map_err(|e| Error::Internal(e.to_string()))?;
        }
        Ok(StatusCode::CREATED.into_response())
    }
}

/// The next days' events for the phone's Calendar tab: from (a date), days (up to 62). Times
/// with a zone come as instants (UTC), so the phone shows them on its own clock; all-day and
/// floating events come as the day and time written.
async fn agenda(State(app): State<App>, headers: HeaderMap, uri: Uri) -> Result<Json<Value>, Error> {
    use chrono::{Local, NaiveDate};
    let who = session(&app.cloud, &headers)?;
    let (data, lent) = {
        let cloud = crate::http::lock_cloud(&app.cloud);
        (cloud.data.clone(), cloud.shared_with(&who.person, "calendar")?)
    };
    let query: HashMap<String, String> = uri.query().unwrap_or("").split('&').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_string(), percent_decode(v).unwrap_or_default())).collect();
    let from = query.get("from").and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()).unwrap_or_else(|| Local::now().date_naive());
    let days = query.get("days").and_then(|d| d.parse::<i64>().ok()).unwrap_or(14).clamp(1, 62);
    // Reading calendars and working out what repeats is slow work, so it runs off the async workers.
    tokio::task::spawn_blocking(move || Json(agenda_of(&data, who.instance.as_deref(), &lent, from, days))).await.map_err(|e| Error::Internal(e.to_string()))
}

/// The person's own calendars and those shared with them, and their events from `from` for `days`.
fn agenda_of(data: &Path, instance: Option<&str>, lent: &[(String, Grant)], from: chrono::NaiveDate, days: i64) -> Value {
    use chrono::{Local, TimeZone};
    let to = from + chrono::Duration::days(days);
    // The person's own calendars, then each one shared with them, which says who shared it.
    let mut stores: Vec<(rivet_cal::Store, Option<&str>)> = Vec::new();
    if let Some(instance) = instance {
        let root = store::instance_dir(data, instance).join("calendars");
        if !root.join("personal").is_dir() {
            let first = root.join("personal");
            let _ = store::make_private_dir(&first);
            let _ = std::fs::write(first.join("displayname"), "Personal");
            let _ = std::fs::write(first.join("color"), "#7287fd");
        }
        stores.push((rivet_cal::Store::open(&root), None));
    }
    for (_, g) in lent {
        let mut s = rivet_cal::Store::open(&store::instance_dir(data, &g.instance).join("calendars"));
        s.calendars.retain(|c| c.id == g.thing);
        stores.push((s, Some(&g.by)));
    }
    let instant = |t: chrono::NaiveDateTime| Local.from_local_datetime(&t).earliest().map(|t| t.with_timezone(&chrono::Utc).format("%Y-%m-%dT%H:%M:%SZ").to_string()).unwrap_or_else(|| t.format("%Y-%m-%dT%H:%M:%S").to_string());
    let (mut calendars, mut events) = (Vec::new(), Vec::new());
    for (store, by) in &stores {
        let first = calendars.len();
        calendars.extend(store.calendars.iter().map(|c| json!({ "id": c.id, "name": c.name, "color": c.color.map(|[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}")), "account": c.account, "shared_by": by })));
        events.extend(store.occurrences(from, to, &[]).iter().filter_map(|o| {
            let ev = store.event(o)?;
            if ev.cancelled() {
                return None;
            }
            let wall = o.all_day || matches!(o.original, rivet_cal::When::Floating(_) | rivet_cal::When::Date(_));
            let (start, end) = if o.all_day {
                (o.start.date().to_string(), o.end.date().to_string())
            } else if wall {
                (o.start.format("%Y-%m-%dT%H:%M:%S").to_string(), o.end.format("%Y-%m-%dT%H:%M:%S").to_string())
            } else {
                (instant(o.start), instant(o.end))
            };
            let zone = match &o.original {
                rivet_cal::When::Zoned(_, z) => Some(z.clone()),
                _ => None,
            };
            Some(json!({ "calendar": first + o.cal, "calendar_id": store.calendars.get(o.cal).and_then(|c| c.dir.file_name()).and_then(|n| n.to_str()), "uid": ev.uid, "summary": ev.summary, "location": ev.location, "description": ev.description, "start": start, "end": end, "all_day": o.all_day, "repeats": o.repeats, "repeat": rivet_cal::face::repeat_id(ev.rrule.as_deref()), "rule": ev.rrule, "zone": zone }))
        }));
    }
    json!({ "from": from.to_string(), "days": days, "calendars": calendars, "events": events })
}

/// The page's view of a person's address books, as /dav gives it to a contacts app: their own
/// and those shared with them, each checked through its share on every request.
fn web_dav<'a>(cloud: &'a Shared, who: &crate::auth::Session) -> Result<Dav<'a>, Error> {
    let (lent, data) = {
        let c = lock_cloud(cloud);
        (c.shared_with(&who.person, Kind::Contacts.share_kind())?.into_iter().map(|(id, g)| (id, Kind::Contacts, g)).collect(), c.data.clone())
    };
    let own = who.instance.as_ref().map(|i| (i.clone(), store::instance_dir(&data, i)));
    Ok(Dav { cloud, data, own, name: who.person_name.clone(), lent })
}

/// Every contact in the person's address books for the Contacts tab, as the vCard text kept on
/// the server, so the page shows and changes it without losing what it doesn't show. Each
/// address book says who shared it, whether it's to read only, and, for the person's own,
/// whether AI may read it.
async fn contacts(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let who = session(&app.cloud, &headers)?;
    let cloud = app.cloud.clone();
    tokio::task::spawn_blocking(move || contacts_of(&cloud, &who)).await.map_err(|e| Error::Internal(e.to_string()))?
}

fn contacts_of(cloud: &Shared, who: &crate::auth::Session) -> Result<Json<Value>, Error> {
    let d = web_dav(cloud, who)?;
    let (mut books, mut cards) = (Vec::new(), Vec::new());
    for c in d.collections(Kind::Contacts)? {
        let place = d.place(Kind::Contacts, &c)?;
        let name = std::fs::read_to_string(place.dir.join("displayname")).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| c.clone());
        let ai = match place.lent {
            Some(_) => None,
            None => Some(crate::ai::allowed(lock_cloud(cloud).db(), &d.data, place.instance, "contacts", &c)),
        };
        books.push(json!({ "id": c, "name": name, "shared_by": place.lent.map(|g| g.by.clone()), "read_only": place.lent.is_some_and(|g| !g.edit), "ai": ai }));
        for (item, etag) in d.items(Kind::Contacts, &c)? {
            let Ok(text) = std::fs::read_to_string(place.dir.join(&item)) else { continue };
            cards.push(json!({ "book": c, "item": item, "etag": etag, "text": text }));
        }
    }
    Ok(Json(json!({ "books": books, "cards": cards })))
}

/// Saves a contact from the Contacts tab: its whole vCard, on the version it was read at
/// (If-Match), or new (If-None-Match: *). The same rules as /dav: a read-only share refuses it,
/// and what goes into a shared address book counts toward the sharer's storage.
async fn put_contact(State(app): State<App>, axum::extract::Path((book, item)): axum::extract::Path<(String, String)>, headers: HeaderMap, body: Bytes) -> Result<Response, Error> {
    let who = session(&app.cloud, &headers)?;
    let cloud = app.cloud.clone();
    tokio::task::spawn_blocking(move || {
        let d = web_dav(&cloud, &who)?;
        if !plain(&book) || !plain(&item) {
            return Err(Error::NotFound);
        }
        let incoming = body.len() as u64;
        match book.strip_prefix(LENT).and_then(|id| d.lent.iter().find(|(i, _, _)| i == id)) {
            Some((_, _, g)) => crate::people::room_for(&cloud, &g.instance, incoming).map_err(|_| Error::Forbidden(format!("{}'s Burrow Bubble is full, so nothing more fits in what they share. Ask them to make room.", g.by)))?,
            None => crate::people::room_for(&cloud, who.instance.as_deref().ok_or(Error::NotFound)?, incoming)?,
        }
        d.put(&Res::Item(Kind::Contacts, book, item), &headers, &body)
    })
    .await
    .map_err(|e| Error::Internal(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_in};
    use std::io::{Read, Write};

    /// A request with a plain body, as calendar apps send.
    fn raw(addr: &str, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String, String) {
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Length: {}\r\n", body.len());
        for (k, v) in headers {
            req.push_str(&format!("{k}: {v}\r\n"));
        }
        req.push_str("\r\n");
        req.push_str(body);
        s.write_all(req.as_bytes()).unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).unwrap();
        let (head, rest) = reply.split_once("\r\n\r\n").unwrap();
        (head[9..12].parse().unwrap(), head.to_string(), rest.to_string())
    }

    fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
        head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
    }

    const EVENT: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//EN\r\nBEGIN:VEVENT\r\nUID:standup-1\r\nDTSTAMP:20261202T090000Z\r\nDTSTART:20261203T140000Z\r\nDTEND:20261203T143000Z\r\nSUMMARY:Standup\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    const CARD: &str = "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:sam-1\r\nFN:Sam Rivera\r\nEMAIL:sam@example.com\r\nEND:VCARD\r\n";

    fn owner(addr: &str, code: &str) -> String {
        let (_, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        bearer(&owner["token"])
    }

    #[test]
    fn well_known_addresses_lead_to_dav_and_dav_needs_a_sign_in() {
        let (addr, code, _) = start_in("dav-signin");
        let auth = owner(&addr, &code);
        for path in ["/.well-known/caldav", "/.well-known/carddav"] {
            let (status, head, _) = raw(&addr, "PROPFIND", path, &[], "");
            assert_eq!((status, header(&head, "location")), (301, Some("/dav/")));
        }
        let (status, head, _) = raw(&addr, "PROPFIND", "/dav/", &[], "");
        assert_eq!(status, 401);
        assert!(header(&head, "www-authenticate").unwrap().starts_with("Basic"));
        // The page's cookie isn't taken at /dav, and a wrong token isn't either.
        assert_eq!(raw(&addr, "PROPFIND", "/dav/", &[("Cookie", "burrow_bubble=whatever")], "").0, 401);
        assert_eq!(raw(&addr, "PROPFIND", "/dav/", &[("Authorization", "Bearer nope")], "").0, 401);
        let ask = r#"<d:propfind xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:card="urn:ietf:params:xml:ns:carddav"><d:prop><d:current-user-principal/><c:calendar-home-set/><card:addressbook-home-set/></d:prop></d:propfind>"#;
        let (status, _, body) = raw(&addr, "PROPFIND", "/dav/", &[("Authorization", &auth), ("Depth", "0")], ask);
        assert_eq!(status, 207);
        assert!(body.contains("<d:href>/dav/principal/</d:href>") && body.contains("/dav/calendars/") && body.contains("/dav/contacts/"), "{body}");
    }

    #[test]
    fn calendars_and_contacts_are_vdir_folders_with_etags_from_their_files() {
        let (addr, code, data) = start_in("dav-vdir");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str()), ("Depth", "1")];
        // The first look makes one calendar and one address book.
        let (status, _, body) = raw(&addr, "PROPFIND", "/dav/calendars/", &a, "");
        assert_eq!(status, 207);
        assert!(body.contains("/dav/calendars/personal/") && body.contains("<c:calendar/>") && body.contains("<a:calendar-color>#7287fd</a:calendar-color>"), "{body}");
        let (_, _, body) = raw(&addr, "PROPFIND", "/dav/contacts/", &a, "");
        assert!(body.contains("/dav/contacts/contacts/") && body.contains("<card:addressbook/>"), "{body}");

        // An event goes in as a file, its ETag the hash of that file.
        let ev = [("Authorization", auth.as_str()), ("Content-Type", "text/calendar"), ("If-None-Match", "*")];
        let (status, head, _) = raw(&addr, "PUT", "/dav/calendars/personal/standup-1.ics", &ev, EVENT);
        assert_eq!(status, 201);
        let etag = header(&head, "etag").unwrap().to_string();
        let home = crate::store::instance_dir(&data, &std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().file_name().to_string_lossy());
        let file = home.join("calendars/personal/standup-1.ics");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), EVENT);
        assert_eq!(etag, etag_of(EVENT.as_bytes()));
        assert_eq!(std::fs::read_to_string(home.join("calendars/personal/displayname")).unwrap(), "Personal");
        // The same name again with If-None-Match is refused; a change over an old ETag too.
        assert_eq!(raw(&addr, "PUT", "/dav/calendars/personal/standup-1.ics", &ev, EVENT).0, 412);
        let changed = EVENT.replace("Standup", "Standup moved");
        let over = [("Authorization", auth.as_str()), ("If-Match", "\"0000\"")];
        assert_eq!(raw(&addr, "PUT", "/dav/calendars/personal/standup-1.ics", &over, &changed).0, 412);
        let over = [("Authorization", auth.as_str()), ("If-Match", etag.as_str())];
        let (status, head, _) = raw(&addr, "PUT", "/dav/calendars/personal/standup-1.ics", &over, &changed);
        assert_eq!(status, 204);
        let etag2 = header(&head, "etag").unwrap().to_string();
        assert_eq!(etag2, etag_of(changed.as_bytes()));
        // Not a calendar item, a name without .ics, or a missing calendar.
        assert_eq!(raw(&addr, "PUT", "/dav/calendars/personal/x.ics", &[("Authorization", &auth)], CARD).0, 415);
        assert_eq!(raw(&addr, "PUT", "/dav/calendars/personal/displayname", &[("Authorization", &auth)], EVENT).0, 403);
        assert_eq!(raw(&addr, "PUT", "/dav/calendars/nope/x.ics", &[("Authorization", &auth)], EVENT).0, 409);
        assert_eq!(raw(&addr, "GET", "/dav/calendars/personal/displayname", &[("Authorization", &auth)], "").0, 404);
        assert_eq!(raw(&addr, "GET", "/dav/calendars/..%2F..%2Fx/a.ics", &[("Authorization", &auth)], "").0, 404);

        // GET gives the file back; multiget gives it with its ETag.
        let (status, head, body) = raw(&addr, "GET", "/dav/calendars/personal/standup-1.ics", &[("Authorization", &auth)], "");
        assert_eq!((status, header(&head, "etag"), body.as_str()), (200, Some(etag2.as_str()), changed.as_str()));
        let multiget = r#"<c:calendar-multiget xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/><c:calendar-data/></d:prop><d:href>/dav/calendars/personal/standup-1.ics</d:href><d:href>/dav/calendars/personal/gone.ics</d:href></c:calendar-multiget>"#;
        let (status, _, body) = raw(&addr, "REPORT", "/dav/calendars/personal/", &a, multiget);
        assert_eq!(status, 207);
        assert!(body.contains("Standup moved") && body.contains(&xml::escape(&etag2)) && body.contains("404 Not Found"), "{body}");

        // A contact, and a new calendar made by the app with its name and color.
        let (status, _, _) = raw(&addr, "PUT", "/dav/contacts/contacts/sam-1.vcf", &[("Authorization", &auth)], CARD);
        assert_eq!(status, 201);
        assert_eq!(std::fs::read_to_string(home.join("contacts/contacts/sam-1.vcf")).unwrap(), CARD);
        let mk = r#"<c:mkcalendar xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" xmlns:a="http://apple.com/ns/ical/"><d:set><d:prop><d:displayname>Work</d:displayname><a:calendar-color>#40A02BFF</a:calendar-color></d:prop></d:set></c:mkcalendar>"#;
        assert_eq!(raw(&addr, "MKCALENDAR", "/dav/calendars/work/", &[("Authorization", &auth)], mk).0, 201);
        assert_eq!(std::fs::read_to_string(home.join("calendars/work/color")).unwrap(), "#40a02b");
        assert_eq!(raw(&addr, "MKCALENDAR", "/dav/calendars/work/", &[("Authorization", &auth)], mk).0, 405);
        let patch = r#"<d:propertyupdate xmlns:d="DAV:"><d:set><d:prop><d:displayname>Work things</d:displayname></d:prop></d:set></d:propertyupdate>"#;
        assert_eq!(raw(&addr, "PROPPATCH", "/dav/calendars/work/", &[("Authorization", &auth)], patch).0, 207);
        assert_eq!(std::fs::read_to_string(home.join("calendars/work/displayname")).unwrap(), "Work things");
        // Deleting a calendar puts its folder in the server's trash.
        assert_eq!(raw(&addr, "DELETE", "/dav/calendars/work/", &[("Authorization", &auth)], "").0, 204);
        assert!(!home.join("calendars/work").exists());
        assert_eq!(std::fs::read_dir(data.join("trash")).unwrap().count(), 1);
    }

    #[test]
    fn sync_tokens_count_changes_made_here_and_by_hand() {
        let (addr, code, data) = start_in("dav-sync");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str()), ("Depth", "1")];
        let sync = |token: &str| format!(r#"<d:sync-collection xmlns:d="DAV:"><d:sync-token>{token}</d:sync-token><d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>"#);
        let token_of = |body: &str| body.rsplit("<d:sync-token>").next().unwrap().split('<').next().unwrap().to_string();
        let (_, _, body) = raw(&addr, "REPORT", "/dav/calendars/personal/", &a, &sync(""));
        let t0 = token_of(&body);
        raw(&addr, "PUT", "/dav/calendars/personal/a.ics", &a, EVENT);
        raw(&addr, "PUT", "/dav/calendars/personal/b.ics", &a, &EVENT.replace("standup-1", "b"));
        let (status, _, body) = raw(&addr, "REPORT", "/dav/calendars/personal/", &a, &sync(&t0));
        assert_eq!(status, 207);
        assert!(body.contains("/a.ics") && body.contains("/b.ics"), "{body}");
        let t1 = token_of(&body);
        // Nothing since: an empty list and the same token.
        let (_, _, body) = raw(&addr, "REPORT", "/dav/calendars/personal/", &a, &sync(&t1));
        assert!(!body.contains(".ics") && token_of(&body) == t1, "{body}");
        // A file edited and one removed on the server by hand are changes too.
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        std::fs::write(home.join("calendars/personal/a.ics"), EVENT.replace("Standup", "Edited by hand")).unwrap();
        std::fs::remove_file(home.join("calendars/personal/b.ics")).unwrap();
        let (_, _, body) = raw(&addr, "REPORT", "/dav/calendars/personal/", &a, &sync(&t1));
        assert!(body.contains("/a.ics") && body.contains("/b.ics</d:href><d:status>HTTP/1.1 404"), "{body}");
        assert_ne!(token_of(&body), t1);
        // The ctag moves with it; a token from nowhere is refused, so the app starts over.
        let (_, _, body) = raw(&addr, "PROPFIND", "/dav/calendars/personal/", &[("Authorization", &auth), ("Depth", "0")], "");
        assert!(body.contains(&format!("<cs:getctag>{}</cs:getctag>", token_of(&body.replace("cs:getctag", "d:sync-token")))), "{body}");
        let (status, _, body) = raw(&addr, "REPORT", "/dav/calendars/personal/", &a, &sync(&format!("{SYNC}999999")));
        assert!(status == 403 && body.contains("valid-sync-token"), "{body}");
        // calendar-query by component: events, not tasks.
        let q = r#"<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="VTODO"/></c:comp-filter></c:filter></c:calendar-query>"#;
        let (_, _, body) = raw(&addr, "REPORT", "/dav/calendars/personal/", &a, q);
        assert!(!body.contains("a.ics"), "{body}");
        let (_, _, body) = raw(&addr, "REPORT", "/dav/calendars/personal/", &a, &q.replace("VTODO", "VEVENT"));
        assert!(body.contains("a.ics"), "{body}");
    }

    #[test]
    fn a_calendar_query_with_a_time_range_leaves_out_events_far_from_it() {
        let (addr, code, _) = start_in("dav-range");
        let auth = owner(&addr, &code);
        let a = [("Authorization", auth.as_str())];
        raw(&addr, "PROPFIND", "/dav/calendars/", &[("Authorization", &auth), ("Depth", "1")], "");
        let put = |name: &str, text: &str| assert_eq!(raw(&addr, "PUT", &format!("/dav/calendars/personal/{name}.ics"), &a, text).0, 201, "{name}");
        put("standup", EVENT);
        put("long-ago", &EVENT.replace("standup-1", "long-ago").replace("20261203T14", "20200610T14"));
        put("weekly", &EVENT.replace("standup-1", "weekly").replace("20261203T14", "20260105T14").replace("SUMMARY:", "RRULE:FREQ=WEEKLY\r\nSUMMARY:"));
        put("ended", &EVENT.replace("standup-1", "ended").replace("20261203T14", "20260105T14").replace("SUMMARY:", "RRULE:FREQ=WEEKLY;UNTIL=20260301T000000Z\r\nSUMMARY:"));
        put("whole-day", "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:whole-day\r\nDTSTART;VALUE=DATE:20261207\r\nDTEND;VALUE=DATE:20261208\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n");
        put("task", "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VTODO\r\nUID:task\r\nDUE:20200101T090000Z\r\nSUMMARY:File taxes\r\nEND:VTODO\r\nEND:VCALENDAR\r\n");
        let asked = |comp: &str, range: &str| {
            let q = format!(r#"<c:calendar-query xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav"><d:prop><d:getetag/></d:prop><c:filter><c:comp-filter name="VCALENDAR"><c:comp-filter name="{comp}">{range}</c:comp-filter></c:comp-filter></c:filter></c:calendar-query>"#);
            let (status, _, body) = raw(&addr, "REPORT", "/dav/calendars/personal/", &a, &q);
            assert_eq!(status, 207, "{body}");
            let mut names: Vec<&str> = ["standup", "long-ago", "weekly", "ended", "whole-day", "task"].into_iter().filter(|n| body.contains(&format!("/{n}.ics"))).collect();
            names.sort();
            names.join(" ")
        };
        // The first week of December 2026: what happens in it, and the repeat still running.
        assert_eq!(asked("VEVENT", r#"<c:time-range start="20261201T000000Z" end="20261208T000000Z"/>"#), "standup weekly whole-day");
        // June 2020, before the repeats began.
        assert_eq!(asked("VEVENT", r#"<c:time-range start="20200601T000000Z" end="20200701T000000Z"/>"#), "long-ago");
        // February 2026: both repeats; a year on, only the one that never ends.
        assert_eq!(asked("VEVENT", r#"<c:time-range start="20260201T000000Z" end="20260208T000000Z"/>"#), "ended weekly");
        assert_eq!(asked("VEVENT", r#"<c:time-range start="20270201T000000Z" end="20270208T000000Z"/>"#), "weekly");
        // No range, or half of one, leaves nothing out; and a range is never applied to tasks.
        assert_eq!(asked("VEVENT", ""), "ended long-ago standup weekly whole-day");
        assert_eq!(asked("VEVENT", r#"<c:time-range start="20270201T000000Z"/>"#), "ended long-ago standup weekly whole-day");
        assert_eq!(asked("VTODO", r#"<c:time-range start="20270201T000000Z" end="20270208T000000Z"/>"#), "task");
    }

    #[test]
    fn app_passwords_sign_in_to_dav_only_and_each_person_sees_their_own() {
        let (addr, code, data) = start_in("dav-people");
        let auth = owner(&addr, &code);
        // A phone can't make app passwords; a computer can, and sees it once.
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &[("Authorization", &auth)], Some(json!({ "kind": "phone" })));
        let (_, _, phone) = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" })));
        let phone_auth = bearer(&phone["token"]);
        assert_eq!(call(&addr, "POST", "/api/v1/app-passwords", &[("Authorization", &phone_auth)], Some(json!({ "name": "iPhone" }))).0, 403);
        let (status, _, made) = call(&addr, "POST", "/api/v1/app-passwords", &[("Authorization", &auth)], Some(json!({ "name": "iPhone" })));
        assert_eq!(status, 201);
        let password = made["password"].as_str().unwrap().to_string();
        assert_eq!((password.len(), made["user"].as_str()), (29, Some("Aaron")));
        let (_, _, list) = call(&addr, "GET", "/api/v1/app-passwords", &[("Authorization", &auth)], None);
        assert_eq!(list["app_passwords"].as_array().unwrap().len(), 1);
        assert!(!list.to_string().contains(&password), "the password is shown once");

        let basic = |user: &str, pass: &str| format!("Basic {}", crate::engines::base64(format!("{user}:{pass}").as_bytes()));
        let good = basic("aaron", &password);
        assert_eq!(raw(&addr, "PROPFIND", "/dav/", &[("Authorization", &good), ("Depth", "0")], "").0, 207);
        // The phone's own token works at /dav too.
        assert_eq!(raw(&addr, "PROPFIND", "/dav/", &[("Authorization", &phone_auth), ("Depth", "0")], "").0, 207);
        // The wrong name, and anything outside /dav.
        assert_eq!(raw(&addr, "PROPFIND", "/dav/", &[("Authorization", &basic("sam", &password))], "").0, 401);
        assert_eq!(call(&addr, "GET", "/api/v1/me", &[("Authorization", &good)], None).0, 401);
        assert_eq!(call(&addr, "GET", "/api/v1/me", &[("Authorization", &format!("Bearer {password}"))], None).0, 401);

        // Another person on the server sees only their own calendars, and none of Aaron's.
        let db = rusqlite::Connection::open(crate::store::db_path(&data)).unwrap();
        db.execute("INSERT INTO people (id, name, role, instance, created) VALUES ('sam', 'Sam', 'teammate', 'sam-instance', 0)", []).unwrap();
        db.execute("INSERT INTO devices (id, person, name, kind, scope, token, created, last_seen) VALUES ('sam-pc', 'sam', 'PC', 'computer', 'full', ?1, 0, 0)", [crate::auth::hash("sam-token")]).unwrap();
        crate::store::make_private_dir(&crate::store::instance_dir(&data, "sam-instance")).unwrap();
        raw(&addr, "PUT", "/dav/calendars/personal/mine.ics", &[("Authorization", &auth)], EVENT);
        let sam = "Bearer sam-token";
        assert_eq!(raw(&addr, "GET", "/dav/calendars/personal/mine.ics", &[("Authorization", sam)], "").0, 404);
        let (_, _, body) = raw(&addr, "PROPFIND", "/dav/calendars/personal/", &[("Authorization", sam), ("Depth", "1")], "");
        assert!(!body.contains("mine.ics"), "{body}");
        assert!(crate::store::instance_dir(&data, "sam-instance").join("calendars/personal").is_dir());

        // Revoked: the app is signed out at once. Wrong passwords lock that name out for a while.
        let id = made["id"].as_str().unwrap();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/app-passwords/{id}"), &[("Authorization", &phone_auth)], None).0, 403);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/app-passwords/{id}"), &[("Authorization", &auth)], None).0, 204);
        assert_eq!(raw(&addr, "PROPFIND", "/dav/", &[("Authorization", &good)], "").0, 401);
        for _ in 0..5 {
            raw(&addr, "PROPFIND", "/dav/", &[("Authorization", &basic("aaron", "wrong"))], "");
        }
        assert_eq!(raw(&addr, "PROPFIND", "/dav/", &[("Authorization", &basic("aaron", "wrong"))], "").0, 429);
    }

    #[test]
    fn the_phone_gets_the_next_days_events() {
        let (addr, code, _) = start_in("dav-agenda");
        let auth = owner(&addr, &code);
        raw(&addr, "PUT", "/dav/calendars/personal/standup-1.ics", &[("Authorization", &auth)], EVENT);
        let all_day = EVENT.replace("DTSTART:20261203T140000Z", "DTSTART;VALUE=DATE:20261204").replace("DTEND:20261203T143000Z", "DTEND;VALUE=DATE:20261205").replace("standup-1", "trip").replace("Standup", "Trip");
        raw(&addr, "PUT", "/dav/calendars/personal/trip.ics", &[("Authorization", &auth)], &all_day);
        let (status, _, a) = call(&addr, "GET", "/api/v1/calendar?from=2026-12-01&days=7", &[("Authorization", &auth)], None);
        assert_eq!(status, 200);
        assert_eq!(a["calendars"][0]["name"], "Personal");
        let events = a["events"].as_array().unwrap();
        let standup = events.iter().find(|e| e["summary"] == "Standup").unwrap();
        assert_eq!((standup["start"].as_str(), standup["all_day"].as_bool()), (Some("2026-12-03T14:00:00Z"), Some(false)));
        let trip = events.iter().find(|e| e["summary"] == "Trip").unwrap();
        assert_eq!((trip["start"].as_str(), trip["all_day"].as_bool()), (Some("2026-12-04"), Some(true)));
        assert_eq!(call(&addr, "GET", "/api/v1/calendar", &[], None).0, 401);
    }

    #[test]
    fn the_contacts_tab_reads_and_saves_address_books_as_dav_does() {
        let (addr, code, _) = start_in("dav-contacts-tab");
        let aaron = owner(&addr, &code);
        raw(&addr, "PROPFIND", "/dav/contacts/", &[("Authorization", &aaron), ("Depth", "1")], "");
        assert_eq!(raw(&addr, "PUT", "/dav/contacts/contacts/sam-1.vcf", &[("Authorization", &aaron)], CARD).0, 201);

        // The list: the address book, hidden from AI until it's let in, and the card as written.
        let (s, _, got) = call(&addr, "GET", "/api/v1/contacts", &[("Authorization", &aaron)], None);
        assert_eq!(s, 200, "{got}");
        assert_eq!(got["books"], json!([{ "id": "contacts", "name": "Contacts", "shared_by": null, "read_only": false, "ai": false }]));
        assert_eq!((got["cards"][0]["item"].as_str(), got["cards"][0]["text"].as_str()), (Some("sam-1.vcf"), Some(CARD)));
        let etag = got["cards"][0]["etag"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "PUT", "/api/v1/ai/contacts/contacts", &[("Authorization", &aaron)], Some(json!({ "on": true }))).0, 200);
        assert_eq!(call(&addr, "GET", "/api/v1/contacts", &[("Authorization", &aaron)], None).2["books"][0]["ai"], true);

        // A change on the version it was read at is kept and is what /dav gives; a stale one isn't.
        let changed = CARD.replace("Sam Rivera", "Sam Rivera-Lee");
        let (s, head, _) = raw(&addr, "PUT", "/api/v1/contacts/contacts/sam-1.vcf", &[("Authorization", &aaron), ("If-Match", &etag)], &changed);
        assert_eq!(s, 204, "{head}");
        assert_eq!(raw(&addr, "GET", "/dav/contacts/contacts/sam-1.vcf", &[("Authorization", &aaron)], "").2, changed);
        assert_eq!(raw(&addr, "PUT", "/api/v1/contacts/contacts/sam-1.vcf", &[("Authorization", &aaron), ("If-Match", &etag)], CARD).0, 412);
        // A new one only where nothing has that name, and only a vCard.
        let jo = CARD.replace("sam-1", "jo-1").replace("Sam Rivera", "Jo Park");
        assert_eq!(raw(&addr, "PUT", "/api/v1/contacts/contacts/jo-1.vcf", &[("Authorization", &aaron), ("If-None-Match", "*")], &jo).0, 201);
        assert_eq!(raw(&addr, "PUT", "/api/v1/contacts/contacts/jo-1.vcf", &[("Authorization", &aaron), ("If-None-Match", "*")], &jo).0, 412);
        assert_eq!(raw(&addr, "PUT", "/api/v1/contacts/contacts/x.vcf", &[("Authorization", &aaron)], "hello").0, 415);
        assert_eq!(raw(&addr, "PUT", "/api/v1/contacts/..%2Fcalendars/x.vcf", &[("Authorization", &aaron)], CARD).0, 404);
        assert_eq!(call(&addr, "GET", "/api/v1/contacts", &[], None).0, 401);

        // Shared to read: listed with who shared it, and a change is refused.
        let (sam, share) = join_share(&addr, &aaron, json!({ "kind": "contacts", "thing": "contacts", "access": "read", "name": "Sam" }), "Sam");
        let id = share["id"].as_str().unwrap().to_string();
        let (_, _, got) = call(&addr, "GET", "/api/v1/contacts", &[("Authorization", &sam)], None);
        assert_eq!(got["books"], json!([{ "id": format!("@{id}"), "name": "Contacts", "shared_by": "Aaron", "read_only": true, "ai": null }]));
        assert_eq!(got["cards"].as_array().unwrap().len(), 2);
        let theirs = format!("/api/v1/contacts/@{id}/new.vcf");
        let (s, _, body) = raw(&addr, "PUT", &theirs, &[("Authorization", &sam), ("If-None-Match", "*")], CARD);
        assert!(s == 403 && body.contains("to read only"), "{s} {body}");
        // To edit: Sam's new contact is in Aaron's address book.
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &[("Authorization", &aaron)], Some(json!({ "access": "edit" }))).0, 204);
        assert_eq!(raw(&addr, "PUT", &theirs, &[("Authorization", &sam), ("If-None-Match", "*")], CARD).0, 201);
        assert_eq!(raw(&addr, "GET", "/dav/contacts/contacts/new.vcf", &[("Authorization", &aaron)], "").2, CARD);
    }

    /// A share's invite, used by someone new: they join as a guest. Gives their token and the share.
    fn join_share(addr: &str, by: &str, share: Value, name: &str) -> (String, Value) {
        let (s, _, inv) = call(addr, "POST", "/api/v1/shares", &[("Authorization", by)], Some(share));
        assert_eq!(s, 201, "{inv}");
        let (_, _, look) = call(addr, "POST", "/api/v1/join/look", &[], Some(json!({ "code": inv["code"] })));
        assert_eq!(look["role"], "guest");
        let (s, _, joined) = call(addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": name, "device": "Laptop" })));
        assert_eq!(s, 201, "{joined}");
        let auth = bearer(&joined["token"]);
        let (_, _, shares) = call(addr, "GET", "/api/v1/shares", &[("Authorization", &auth)], None);
        (auth, shares["with_me"][0].clone())
    }

    fn sync(addr: &str, auth: &str, path: &str, token: &str) -> (u16, String) {
        let ask = format!(r#"<d:sync-collection xmlns:d="DAV:"><d:sync-token>{token}</d:sync-token><d:sync-level>1</d:sync-level><d:prop><d:getetag/></d:prop></d:sync-collection>"#);
        let (s, _, body) = raw(addr, "REPORT", path, &[("Authorization", auth)], &ask);
        (s, body)
    }

    fn token_of(body: &str) -> String {
        body.rsplit_once("<d:sync-token>").unwrap().1.split_once('<').unwrap().0.to_string()
    }

    #[test]
    fn a_share_ends_with_the_calendar_and_a_new_one_of_the_same_name_isnt_shared() {
        let (addr, code, _data) = start_in("dav-share-deleted");
        let aaron = owner(&addr, &code);
        raw(&addr, "PROPFIND", "/dav/calendars/", &[("Authorization", &aaron), ("Depth", "1")], "");
        let (sam, share) = join_share(&addr, &aaron, json!({ "kind": "calendar", "thing": "personal", "access": "read", "name": "Sam" }), "Sam");
        let col = format!("/dav/calendars/@{}/", share["id"].as_str().unwrap());
        assert_eq!(raw(&addr, "PROPFIND", &col, &[("Authorization", &sam), ("Depth", "0")], "").0, 207);
        assert_eq!(raw(&addr, "DELETE", "/dav/calendars/personal/", &[("Authorization", &aaron)], "").0, 204);
        // The web Calendar makes Personal again; what Aaron puts in it stays his.
        let (_, _, mine) = call(&addr, "GET", "/api/v1/calendar?from=2026-12-01&days=7", &[("Authorization", &aaron)], None);
        assert_eq!(mine["calendars"][0]["id"], "personal");
        assert_eq!(raw(&addr, "PUT", "/dav/calendars/personal/secret.ics", &[("Authorization", &aaron)], &EVENT.replace("Standup", "Secret")).0, 201);
        assert_eq!(raw(&addr, "PROPFIND", &col, &[("Authorization", &sam), ("Depth", "1")], "").0, 404);
        let (_, _, theirs) = call(&addr, "GET", "/api/v1/calendar?from=2026-12-01&days=7", &[("Authorization", &sam)], None);
        assert_eq!(theirs["calendars"], json!([]));
    }

    #[test]
    fn an_event_repeating_every_second_from_the_year_one_doesnt_stall_the_agenda() {
        let (addr, code, _data) = start_in("dav-off-lock");
        let aaron = owner(&addr, &code);
        raw(&addr, "PROPFIND", "/dav/calendars/", &[("Authorization", &aaron), ("Depth", "1")], "");
        // An event that repeats every second from the year one, as a shared calendar could hold.
        let busy = EVENT.replace("DTSTART:20261203T140000Z", "DTSTART:00010101T000000Z").replace("DTEND:20261203T143000Z", "DTEND:00010101T000001Z").replace("SUMMARY:Standup", "RRULE:FREQ=SECONDLY\r\nSUMMARY:Busy");
        assert!(busy.contains("FREQ=SECONDLY") && busy.contains("00010101"), "{busy}");
        assert_eq!(raw(&addr, "PUT", "/dav/calendars/personal/busy.ics", &[("Authorization", &aaron)], &busy).0, 201);
        let started = std::time::Instant::now();
        let (s, _, agenda) = call(&addr, "GET", "/api/v1/calendar?from=2026-12-01&days=2", &[("Authorization", &aaron)], None);
        assert_eq!(s, 200);
        assert!(!agenda["events"].as_array().unwrap().is_empty());
        assert!(started.elapsed() < std::time::Duration::from_secs(10), "took {:?}", started.elapsed());
        assert_eq!(call(&addr, "GET", "/api/v1/me", &[("Authorization", &aaron)], None).0, 200);
    }

    #[test]
    fn a_shared_calendar_is_in_the_guests_home_to_read_or_edit_and_nothing_else_is() {
        let (addr, code, data) = start_in("dav-shares");
        let aaron = owner(&addr, &code);
        raw(&addr, "PROPFIND", "/dav/calendars/", &[("Authorization", &aaron), ("Depth", "1")], "");
        raw(&addr, "PROPFIND", "/dav/contacts/", &[("Authorization", &aaron), ("Depth", "1")], "");
        let mk = r#"<d:mkcol xmlns:d="DAV:"><d:set><d:prop><d:displayname>Work</d:displayname></d:prop></d:set></d:mkcol>"#;
        assert_eq!(raw(&addr, "MKCOL", "/dav/calendars/work/", &[("Authorization", &aaron)], mk).0, 201);
        assert_eq!(raw(&addr, "PUT", "/dav/calendars/work/standup-1.ics", &[("Authorization", &aaron)], EVENT).0, 201);
        assert_eq!(raw(&addr, "PUT", "/dav/calendars/personal/secret.ics", &[("Authorization", &aaron)], &EVENT.replace("Standup", "Secret")).0, 201);
        assert_eq!(raw(&addr, "PUT", "/dav/contacts/contacts/sam-1.vcf", &[("Authorization", &aaron)], CARD).0, 201);

        // The Shares page offers Aaron's calendars and address books by name.
        let (_, _, list) = call(&addr, "GET", "/api/v1/shares", &[("Authorization", &aaron)], None);
        assert_eq!(list["calendars"], json!([{ "id": "personal", "name": "Personal" }, { "id": "work", "name": "Work" }]));
        assert_eq!(list["address_books"], json!([{ "id": "contacts", "name": "Contacts" }]));
        assert_eq!(call(&addr, "POST", "/api/v1/shares", &[("Authorization", &aaron)], Some(json!({ "kind": "calendar", "thing": "nope", "access": "read", "name": "x" }))).0, 404);
        assert_eq!(call(&addr, "POST", "/api/v1/shares", &[("Authorization", &aaron)], Some(json!({ "kind": "contacts", "thing": "work", "access": "read", "name": "x" }))).0, 404);

        // Sam joins as a guest with Work to read: it's in their home, named for the share.
        let (sam, share) = join_share(&addr, &aaron, json!({ "kind": "calendar", "thing": "work", "access": "read", "name": "Sam" }), "Sam");
        assert_eq!((share["name"].as_str(), share["kind"].as_str(), share["by"].as_str()), (Some("Work"), Some("calendar"), Some("Aaron")));
        let id = share["id"].as_str().unwrap().to_string();
        let col = format!("/dav/calendars/@{id}/");
        let item = format!("{col}standup-1.ics");
        let sa = [("Authorization", sam.as_str()), ("Depth", "1")];
        let (s, _, body) = raw(&addr, "PROPFIND", "/dav/calendars/", &sa, "");
        assert_eq!(s, 207);
        assert!(body.contains(&col) && body.contains("<d:displayname>Work (Aaron)</d:displayname>"), "{body}");
        assert!(!body.contains("personal") && !body.contains("/work/"), "{body}");
        let (_, _, body) = raw(&addr, "PROPFIND", "/dav/contacts/", &sa, "");
        assert!(!body.contains("/dav/contacts/contacts/"), "{body}");
        let privs = r#"<d:propfind xmlns:d="DAV:"><d:prop><d:current-user-privilege-set/></d:prop></d:propfind>"#;
        let (_, _, body) = raw(&addr, "PROPFIND", &col, &[("Authorization", &sam), ("Depth", "0")], privs);
        assert!(body.contains(READ_ONLY), "{body}");
        let (s, _, body) = raw(&addr, "GET", &item, &[("Authorization", &sam)], "");
        assert_eq!((s, body.as_str()), (200, EVENT));
        let (s, body) = sync(&addr, &sam, &col, "");
        assert!(s == 207 && body.contains("standup-1.ics"), "{body}");
        let since = token_of(&body);
        let (_, _, agenda) = call(&addr, "GET", "/api/v1/calendar?from=2026-12-01&days=7", &[("Authorization", &sam)], None);
        assert_eq!(agenda["calendars"], json!([{ "id": "work", "name": "Work", "color": null, "account": null, "shared_by": "Aaron" }]));
        assert_eq!(agenda["events"][0]["summary"], "Standup");

        // To read: no changes, each refused with a plain message.
        let (s, head, body) = raw(&addr, "PUT", &format!("{col}new.ics"), &[("Authorization", &sam)], EVENT);
        assert_eq!(s, 403);
        assert!(header(&head, "content-type").unwrap().starts_with("text/plain") && body.contains("Aaron shared this calendar with you to read only"), "{body}");
        assert_eq!(raw(&addr, "PUT", &item, &[("Authorization", &sam)], EVENT).0, 403);
        assert_eq!(raw(&addr, "DELETE", &item, &[("Authorization", &sam)], "").0, 403);
        assert_eq!(raw(&addr, "DELETE", &col, &[("Authorization", &sam)], "").0, 403);
        assert_eq!(raw(&addr, "PROPPATCH", &col, &[("Authorization", &sam)], r#"<d:propertyupdate xmlns:d="DAV:"><d:set><d:prop><d:displayname>Mine</d:displayname></d:prop></d:set></d:propertyupdate>"#).0, 403);
        assert_eq!(raw(&addr, "MKCOL", "/dav/calendars/mine/", &[("Authorization", &sam)], "").0, 403);
        assert_eq!(raw(&addr, "MKCOL", "/dav/calendars/@mine/", &[("Authorization", &aaron)], "").0, 405);

        // Nothing else of Aaron's: not his other calendar, his address book or another's share.
        for path in ["/dav/calendars/personal/secret.ics", "/dav/calendars/work/standup-1.ics", "/dav/contacts/contacts/sam-1.vcf", "/dav/calendars/@nope/standup-1.ics"] {
            assert_eq!(raw(&addr, "GET", path, &[("Authorization", &sam)], "").0, 404, "{path}");
        }
        assert_eq!(raw(&addr, "GET", &item, &[("Authorization", &aaron)], "").0, 404, "a share is the guest's address, not the sharer's");

        // Sam's calendar app signs in with Sam's own app password.
        let (s, _, pw) = call(&addr, "POST", "/api/v1/app-passwords", &[("Authorization", &sam)], Some(json!({ "name": "Thunderbird" })));
        assert_eq!(s, 201, "{pw}");
        let basic = format!("Basic {}", crate::engines::base64(format!("Sam:{}", pw["password"].as_str().unwrap()).as_bytes()));
        assert_eq!(raw(&addr, "GET", &item, &[("Authorization", &basic)], "").0, 200);
        // Rivet Calendar finds it at /dav, as its accounts do, and keeps it read only.
        let login = rivet_cal::caldav::Login { user: "Sam".into(), pass: pw["password"].as_str().unwrap().into(), token: String::new(), reach: None };
        let found = rivet_cal::caldav::discover(&format!("http://{addr}/dav/"), &login).unwrap();
        assert_eq!(found.iter().map(|r| (r.name.as_str(), r.read_only)).collect::<Vec<_>>(), [("Work (Aaron)", true)]);

        // To edit: Sam's change lands in Aaron's calendar, and both syncs see it.
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &[("Authorization", &aaron)], Some(json!({ "access": "edit" }))).0, 204);
        let (_, _, body) = raw(&addr, "PROPFIND", &col, &[("Authorization", &sam), ("Depth", "0")], privs);
        assert!(!body.contains(READ_ONLY), "{body}");
        assert!(!rivet_cal::caldav::discover(&format!("http://{addr}/dav/"), &login).unwrap()[0].read_only);
        let lunch = EVENT.replace("standup-1", "lunch-1").replace("Standup", "Lunch");
        assert_eq!(raw(&addr, "PUT", &format!("{col}lunch-1.ics"), &[("Authorization", &basic)], &lunch).0, 201);
        assert_eq!(raw(&addr, "GET", "/dav/calendars/work/lunch-1.ics", &[("Authorization", &aaron)], "").2, lunch);
        let (_, body) = sync(&addr, &sam, &col, &since);
        assert!(body.contains("lunch-1.ics") && !body.contains("standup-1.ics"), "{body}");
        let (_, body) = sync(&addr, &aaron, "/dav/calendars/work/", &since);
        assert!(body.contains("lunch-1.ics"), "the journal is the sharer's: {body}");
        assert_eq!(raw(&addr, "DELETE", &format!("{col}lunch-1.ics"), &[("Authorization", &sam)], "").0, 204);
        assert_eq!(raw(&addr, "GET", "/dav/calendars/work/lunch-1.ics", &[("Authorization", &aaron)], "").0, 404);

        // Aaron stops sharing: gone from Sam's home at once.
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shares/{id}"), &[("Authorization", &aaron)], None).0, 204);
        assert_eq!(raw(&addr, "GET", &item, &[("Authorization", &basic)], "").0, 404);
        assert_eq!(sync(&addr, &sam, &col, &since).0, 404);
        let (_, _, body) = raw(&addr, "PROPFIND", "/dav/calendars/", &sa, "");
        assert!(!body.contains('@'), "{body}");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_shared_address_book_ends_when_left_and_changes_count_toward_the_sharer() {
        let (addr, code, data) = start_in("dav-share-rules");
        let aaron = owner(&addr, &code);
        let (_, _, inv) = call(&addr, "POST", "/api/v1/invites", &[("Authorization", &aaron)], Some(json!({ "name": "Kim", "limits": { "storage": 20000 } })));
        let (_, _, kim) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Kim", "device": "Desk" })));
        let kim = bearer(&kim["token"]);
        raw(&addr, "PROPFIND", "/dav/contacts/", &[("Authorization", &kim), ("Depth", "1")], "");
        raw(&addr, "PROPFIND", "/dav/contacts/", &[("Authorization", &aaron), ("Depth", "1")], "");
        assert_eq!(raw(&addr, "PUT", "/dav/contacts/contacts/sam-1.vcf", &[("Authorization", &kim)], CARD).0, 201);

        // Kim shares her address book with Aaron, a teammate, to edit: it's beside his own.
        let (_, _, list) = call(&addr, "GET", "/api/v1/shares", &[("Authorization", &kim)], None);
        let aaron_id = list["people"].as_array().unwrap().iter().find(|p| p["name"] == "Aaron").unwrap()["id"].as_str().unwrap().to_string();
        let (s, _, made) = call(&addr, "POST", "/api/v1/shares", &[("Authorization", &kim)], Some(json!({ "kind": "contacts", "thing": "contacts", "access": "edit", "person": aaron_id })));
        assert_eq!(s, 201, "{made}");
        assert_eq!(made["name"], "Contacts");
        let id = made["id"].as_str().unwrap().to_string();
        let col = format!("/dav/contacts/@{id}/");
        let (_, _, body) = raw(&addr, "PROPFIND", "/dav/contacts/", &[("Authorization", &aaron), ("Depth", "1")], "");
        assert!(body.contains("/dav/contacts/contacts/") && body.contains(&col) && body.contains("Contacts (Kim)"), "{body}");
        let lee = CARD.replace("sam-1", "lee-1").replace("Sam Rivera", "Lee Park");
        assert_eq!(raw(&addr, "PUT", &format!("{col}lee-1.vcf"), &[("Authorization", &aaron)], &lee).0, 201);
        assert_eq!(raw(&addr, "GET", "/dav/contacts/contacts/lee-1.vcf", &[("Authorization", &kim)], "").2, lee);

        // Once Kim's Burrow Bubble is full, nothing more goes in, whoever writes it. A card
        // bigger than what's left is refused before it's written.
        let big = CARD.replace("sam-1", "big-1").replace("Sam Rivera", &"x".repeat(30000));
        assert_eq!(raw(&addr, "PUT", "/dav/contacts/contacts/big-1.vcf", &[("Authorization", &kim)], &big).0, 403);
        for i in std::fs::read_dir(data.join("instances")).unwrap().flatten() {
            std::fs::write(i.path().join("filler"), vec![b'x'; 30000]).unwrap();
            crate::people::remeasure(&i.file_name().to_string_lossy());
        }
        let (s, _, body) = raw(&addr, "PUT", &format!("{col}more.vcf"), &[("Authorization", &aaron)], CARD);
        assert_eq!(s, 403);
        assert!(body.contains("Kim's Burrow Bubble is full"), "{body}");
        assert_eq!(raw(&addr, "PUT", "/dav/contacts/contacts/mine.vcf", &[("Authorization", &aaron)], CARD).0, 201, "Aaron's own still has room");

        // Aaron leaves it: gone at once, Kim's address book as it was.
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shares/{id}"), &[("Authorization", &aaron)], None).0, 204);
        assert_eq!(raw(&addr, "GET", &format!("{col}lee-1.vcf"), &[("Authorization", &aaron)], "").0, 404);
        assert_eq!(raw(&addr, "GET", "/dav/contacts/contacts/lee-1.vcf", &[("Authorization", &kim)], "").0, 200);

        // Kim shares it with a guest; removing Kim ends it.
        let (sam, share) = join_share(&addr, &kim, json!({ "kind": "contacts", "thing": "contacts", "access": "read", "name": "Sam" }), "Sam");
        let col = format!("/dav/contacts/@{}/", share["id"].as_str().unwrap());
        assert_eq!(raw(&addr, "GET", &format!("{col}sam-1.vcf"), &[("Authorization", &sam)], "").0, 200);
        let (_, _, people) = call(&addr, "GET", "/api/v1/people", &[("Authorization", &aaron)], None);
        let kim_id = people["people"].as_array().unwrap().iter().find(|p| p["name"] == "Kim").unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/people/{kim_id}"), &[("Authorization", &aaron)], None).0, 204);
        assert_eq!(raw(&addr, "GET", &format!("{col}sam-1.vcf"), &[("Authorization", &sam)], "").0, 404);
        let (_, _, body) = raw(&addr, "PROPFIND", "/dav/contacts/", &[("Authorization", &sam), ("Depth", "1")], "");
        assert!(!body.contains('@'), "{body}");
        let _ = std::fs::remove_dir_all(&data);
    }
}
