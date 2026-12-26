//! People on one server: teammates, the invites that bring them, roles, limits, and removing or
//! leaving.
//!
//! A teammate gets an instance of their own, kept apart from everyone else's like the owner's:
//! the owner and admins see that it exists, how much it holds and when it was last seen, never
//! what's in it. An invite is a link, with its secret after # so it never reaches a proxy's log,
//! or an eight-letter code; either works once. Someone who is removed, or leaves, is frozen:
//! their devices are forgotten at once and their instance stays for 30 days, to be exported,
//! and is then deleted.

use crate::auth::{Cloud, Error, Joined, Kind, Scope, Session, clean_name, hash};
use crate::http::{App, Client, Shared, lock_cloud, now, session};
use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Json, Path, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path as FsPath;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// How long an invite may last: a day unless the inviter picks longer, and never over a week.
pub const INVITE_LIFE: i64 = 24 * 60 * 60;
const INVITE_LIFE_MAX: i64 = 7 * 24 * 60 * 60;
/// How long a frozen instance waits to be exported before it's deleted.
pub const FROZEN_FOR: i64 = 30 * 24 * 60 * 60;
/// How long the audit log keeps a line.
const AUDIT_FOR: i64 = 90 * 24 * 60 * 60;
/// An invite code's letters: no 0, O, 1, I or L, so it can be read aloud.
const LETTERS: &[u8] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
const PROVIDERS: [&str; 3] = ["claude", "codex", "grok"];
/// How long a measured instance size is trusted before the folder is walked again.
const USAGE_AGE: Duration = Duration::from_secs(60);

/// What a teammate may use. None is no limit; the owner has none.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Limits {
    /// Bytes in the instance's folder.
    pub storage: Option<u64>,
    pub devices: Option<i64>,
    /// Rivets that aren't archived.
    pub rivets: Option<usize>,
    /// The providers they may sign in to, by id.
    pub providers: Option<Vec<String>>,
    /// Hours their Rivets' computers may run in a month.
    pub computer_hours: Option<u64>,
}

impl Limits {
    pub fn parse(v: &Value) -> Result<Limits, Error> {
        let count = |key: &str, what: &str| -> Result<Option<u64>, Error> {
            match &v[key] {
                Value::Null => Ok(None),
                n => n.as_u64().filter(|n| *n > 0).map(Some).ok_or_else(|| Error::BadRequest(format!("{what} must be a number above 0, or no limit."))),
            }
        };
        let providers = match &v["providers"] {
            Value::Null => None,
            Value::Array(list) => {
                let ids: Vec<String> = list.iter().filter_map(Value::as_str).filter(|p| PROVIDERS.contains(p)).map(str::to_string).collect();
                Some(ids)
            }
            _ => return Err(Error::BadRequest("Providers must be a list of claude, codex and grok, or no limit.".into())),
        };
        Ok(Limits { storage: count("storage", "Storage")?, devices: count("devices", "Devices")?.map(|n| n as i64), rivets: count("rivets", "Rivets")?.map(|n| n as usize), providers, computer_hours: count("computer_hours", "Computer hours")? })
    }

    pub fn to_json(&self) -> Value {
        json!({ "storage": self.storage, "devices": self.devices, "rivets": self.rivets, "providers": self.providers, "computer_hours": self.computer_hours })
    }

    fn read(text: Option<String>) -> Limits {
        text.and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| Limits::parse(&v).ok()).unwrap_or_default()
    }

    /// Whether these limits let a person sign in to a provider.
    pub fn allows(&self, provider: &str) -> bool {
        self.providers.as_ref().is_none_or(|p| p.iter().any(|x| x == provider))
    }
}

/// A size as people read it: 512 MB, 5 GB, 1.5 GB.
pub fn size(bytes: u64) -> String {
    const GB: f64 = 1e9;
    if bytes as f64 >= GB {
        let gb = bytes as f64 / GB;
        if (gb - gb.round()).abs() < 0.05 { format!("{} GB", gb.round()) } else { format!("{gb:.1} GB") }
    } else {
        format!("{} MB", (bytes as f64 / 1e6).round().max(1.0))
    }
}

/// Each instance's size as last measured, and when.
static SEEN: Mutex<Option<HashMap<String, (Instant, u64)>>> = Mutex::new(None);

/// How many bytes an instance's files hold: its folder, and what it has in the server's trash
/// (whose entries start with the instance's id). Walked at most once a minute; a write let in
/// since is added on until the next walk.
pub fn usage(data: &FsPath, instance: &str) -> u64 {
    {
        let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, bytes)) = seen.get_or_insert_with(HashMap::new).get(instance)
            && at.elapsed() < USAGE_AGE
        {
            return *bytes;
        }
    }
    fn walk(dir: &FsPath) -> u64 {
        let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
        entries
            .flatten()
            .map(|e| match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path()),
                Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => 0,
            })
            .sum()
    }
    let mut bytes = walk(&crate::store::instance_dir(data, instance));
    for entry in trash_of(data, instance) {
        bytes += match entry.file_type() {
            Ok(t) if t.is_dir() => walk(&entry.path()),
            Ok(t) if t.is_file() => entry.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        };
    }
    SEEN.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(instance.to_string(), (Instant::now(), bytes));
    bytes
}

/// An instance's entries in the server's trash, whose names start with its id.
fn trash_of(data: &FsPath, instance: &str) -> impl Iterator<Item = std::fs::DirEntry> {
    let mine = format!("{instance}-");
    std::fs::read_dir(data.join("trash")).into_iter().flatten().flatten().filter(move |e| e.file_name().to_string_lossy().starts_with(&mine))
}

/// Whether a write of `incoming` bytes fits beside `used` within `most`. A write of no known size
/// fits while anything is left.
fn fits(used: u64, incoming: u64, most: u64) -> bool {
    used.saturating_add(incoming.max(1)) <= most
}

/// Adds a write that was let in to an instance's measured size, so writes in the minute before
/// the next walk count too.
fn grow(instance: &str, bytes: u64) {
    if let Some((_, size)) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut().and_then(|seen| seen.get_mut(instance)) {
        *size += bytes;
    }
}

/// How many bytes an instance's rows in the database hold: past versions of notes, bookmarks,
/// the calendar and contacts journal, and synced settings.
fn rows(db: &rusqlite::Connection, instance: &str) -> Result<u64, Error> {
    let bytes: i64 = db.query_row(
        "SELECT (SELECT COALESCE(SUM(length(body) + length(path) + length(vault)), 0) FROM note_past WHERE instance = ?1)
              + (SELECT COALESCE(SUM(length(record) + length(field) + length(value) + length(clock)), 0) FROM bookmark_fields WHERE instance = ?1)
              + (SELECT COALESCE(SUM(length(collection) + length(name) + 16), 0) FROM dav_changes WHERE instance = ?1)
              + (SELECT COALESCE(SUM(length(app) + length(key) + length(value) + length(clock)), 0) FROM setting_keys WHERE instance = ?1)",
        [instance],
        |r| r.get(0),
    )?;
    Ok(bytes.max(0) as u64)
}

/// Checks a write of `incoming` bytes against an instance's limit, taking the server's lock only
/// for the database, never while its folder is walked.
pub(crate) fn room_for(cloud: &Shared, instance: &str, incoming: u64) -> Result<(), Error> {
    let (limit, data) = {
        let c = lock_cloud(cloud);
        (c.limit_and_rows(instance)?, c.data.clone())
    };
    let Some((most, rows)) = limit else { return Ok(()) };
    if !fits(usage(&data, instance) + rows, incoming, most) {
        return Err(lock_cloud(cloud).full(most));
    }
    grow(instance, incoming);
    Ok(())
}

/// Forgets an instance's measured size, so the next look walks its folder again.
pub(crate) fn remeasure(instance: &str) {
    if let Some(seen) = SEEN.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
        seen.remove(instance);
    }
}

fn invite_code(cloud: &Cloud) -> String {
    (0..8).map(|_| LETTERS[cloud.number(LETTERS.len() as u64) as usize] as char).collect()
}

/// An invite code without its dash, spaces or case.
fn letters(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

/// An open invite: its id, who made it, the limits a teammate gets and, for a share, what it
/// shares.
struct Invite {
    id: String,
    by: String,
    by_name: String,
    limits: String,
    share: Option<Value>,
}

pub(crate) fn manager(by: &Session, what: &str) -> Result<(), Error> {
    if by.scope != Scope::Full || !matches!(by.role.as_str(), "owner" | "admin") {
        return Err(Error::Forbidden(format!("Only the server's owner or an admin, on a computer, can {what}.")));
    }
    Ok(())
}

impl Cloud {
    /// The owner's name, for messages that say whom to ask.
    pub fn owner_name(&self) -> Result<String, Error> {
        Ok(self.db().query_row("SELECT name FROM people WHERE role = 'owner'", [], |r| r.get(0)).optional()?.unwrap_or_else(|| "the server's owner".into()))
    }

    /// A person's limits. The owner has none.
    pub fn limits_of(&self, person: &str) -> Result<Limits, Error> {
        let row: Option<(String, Option<String>)> = self.db().query_row("SELECT role, limits FROM people WHERE id = ?1", [person], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        Ok(match row {
            Some((role, limits)) if role != "owner" => Limits::read(limits),
            _ => Limits::default(),
        })
    }

    /// Refuses a write to an instance whose storage limit is reached. Reads and deletes still work.
    pub fn has_room(&self, instance: &str) -> Result<(), Error> {
        self.has_room_for(instance, 0)
    }

    /// Refuses a write of `incoming` bytes that wouldn't fit in an instance's storage limit,
    /// which counts its folder, what it has in the trash and its rows in the database.
    pub fn has_room_for(&self, instance: &str, incoming: u64) -> Result<(), Error> {
        let Some((most, rows)) = self.limit_and_rows(instance)? else { return Ok(()) };
        if !fits(usage(&self.data, instance) + rows, incoming, most) {
            return Err(self.full(most));
        }
        grow(instance, incoming);
        Ok(())
    }

    /// An instance's storage limit and what its rows in the database hold; None with no limit.
    fn limit_and_rows(&self, instance: &str) -> Result<Option<(u64, u64)>, Error> {
        let row: Option<(String, Option<String>)> = self.db().query_row("SELECT role, limits FROM people WHERE instance = ?1", [instance], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let Some((role, limits)) = row else { return Ok(None) };
        if role == "owner" {
            return Ok(None);
        }
        let Some(most) = Limits::read(limits).storage else { return Ok(None) };
        Ok(Some((most, rows(self.db(), instance)?)))
    }

    fn full(&self, most: u64) -> Error {
        let owner = self.owner_name().unwrap_or_else(|_| "the server's owner".into());
        Error::Forbidden(format!("Your Burrow is full ({}). Delete something or ask {owner} for more.", size(most)))
    }

    /// What an instance's rows in the database hold, the part of [`Cloud::stored`] that needs the
    /// server's lock; [`usage`] is the rest.
    pub(crate) fn rows_of(&self, instance: &str) -> u64 {
        rows(self.db(), instance).unwrap_or(0)
    }

    /// How much an instance holds, as its limit counts it.
    pub fn stored(&self, instance: &str) -> u64 {
        usage(&self.data, instance) + rows(self.db(), instance).unwrap_or(0)
    }

    /// Refuses another device once a person has as many as their limit allows.
    pub fn has_device_room(&self, person: &str) -> Result<(), Error> {
        let Some(most) = self.limits_of(person)?.devices else { return Ok(()) };
        let have: i64 = self.db().query_row("SELECT count(*) FROM devices WHERE person = ?1", [person], |r| r.get(0))?;
        if have >= most {
            return Err(Error::Forbidden(format!("This person can pair {most} devices, and has. Forget one first, or ask {} for more.", self.owner_name()?)));
        }
        Ok(())
    }

    /// Everyone on the server with their usage and limits, and the invites still open, for the
    /// owner and admins. Anyone else sees only themselves.
    pub fn people(&self, by: &Session, now: i64) -> Result<Value, Error> {
        let all = by.scope == Scope::Full && matches!(by.role.as_str(), "owner" | "admin");
        let mut stmt = self.db().prepare(
            "SELECT p.id, p.name, p.role, p.instance, p.created, p.limits, p.left_at, p.delete_at, (SELECT max(last_seen) FROM devices d WHERE d.person = p.id), (SELECT count(*) FROM devices d WHERE d.person = p.id)
             FROM people p WHERE ?1 OR p.id = ?2 ORDER BY p.role = 'owner' DESC, p.left_at IS NOT NULL, p.created, p.id",
        )?;
        let rows = stmt.query_map(params![all, by.person], |r| {
            let instance: Option<String> = r.get(3)?;
            let role: String = r.get(2)?;
            let limits = if role == "owner" { Limits::default() } else { Limits::read(r.get(5)?) };
            let id: String = r.get(0)?;
            Ok(json!({
                "id": id,
                "name": r.get::<_, String>(1)?,
                "role": role,
                "this_person": id == by.person,
                "created": r.get::<_, i64>(4)?,
                "limits": limits.to_json(),
                "left": r.get::<_, Option<i64>>(6)?,
                "delete_at": r.get::<_, Option<i64>>(7)?,
                "last_seen": r.get::<_, Option<i64>>(8)?,
                "devices": r.get::<_, i64>(9)?,
                "usage": instance.map(|i| self.stored(&i)).unwrap_or(0),
            }))
        })?;
        let people: Vec<Value> = rows.collect::<Result<_, _>>()?;
        let invites = if all {
            self.db().execute("DELETE FROM invites WHERE expires <= ?1", [now])?;
            let mut stmt = self.db().prepare("SELECT i.id, i.name, i.limits, i.created, i.expires, p.name, i.share IS NOT NULL FROM invites i JOIN people p ON p.id = i.by_person ORDER BY i.created DESC, i.id")?;
            let rows = stmt.query_map([], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "limits": Limits::read(r.get(2)?).to_json(), "created": r.get::<_, i64>(3)?, "expires": r.get::<_, i64>(4)?, "by": r.get::<_, String>(5)?, "share": r.get::<_, bool>(6)? })))?;
            rows.collect::<Result<Vec<_>, _>>()?
        } else {
            Vec::new()
        };
        let defaults: Option<String> = self.db().query_row("SELECT value FROM server WHERE key = 'invite_limits'", [], |r| r.get(0)).optional()?;
        Ok(json!({ "people": people, "invites": invites, "defaults": Limits::read(defaults).to_json(), "owner": self.owner_name()? }))
    }

    /// An invite to join as a teammate, with its limits. The code and the link's secret are in
    /// this answer only. The limits become the next invite's starting point.
    pub fn invite(&mut self, by: &Session, name: &str, hours: i64, limits: &Limits, now: i64) -> Result<(Value, String, String), Error> {
        manager(by, "invite teammates")?;
        let text = limits.to_json().to_string();
        let (mut made, code, secret) = self.make_invite(by, name, hours, &text, None, now)?;
        self.db().execute("INSERT INTO server (key, value) VALUES ('invite_limits', ?1) ON CONFLICT (key) DO UPDATE SET value = excluded.value", [&text])?;
        made["limits"] = limits.to_json();
        Ok((made, code, secret))
    }

    /// Stores an invite, for a teammate (with their limits) or to a share (what it shares, as
    /// JSON). Gives it as people see it, its code with a dash and the link's secret.
    pub(crate) fn make_invite(&mut self, by: &Session, name: &str, hours: i64, limits: &str, share: Option<&str>, now: i64) -> Result<(Value, String, String), Error> {
        let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
        let life = if hours <= 0 { INVITE_LIFE } else { (hours * 3600).min(INVITE_LIFE_MAX) };
        self.db().execute("DELETE FROM invites WHERE expires <= ?1", [now])?;
        let code = loop {
            let code = invite_code(self);
            let taken: i64 = self.db().query_row("SELECT count(*) FROM invites WHERE code = ?1", [hash(&code)], |r| r.get(0))?;
            if taken == 0 {
                break code;
            }
        };
        let (id, secret) = (self.id(), self.token());
        self.db().execute("INSERT INTO invites (id, by_person, name, secret, code, limits, created, expires, share) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)", params![id, by.person, name, hash(&secret), hash(&code), limits, now, now + life, share])?;
        self.audit(now, Some(&by.person), Some(&by.device), if share.is_some() { "made an invite to a share" } else { "made an invite" }, &name);
        Ok((json!({ "id": id, "name": name, "created": now, "expires": now + life }), format!("{}-{}", &code[..4], &code[4..]), secret))
    }

    /// Cancels an invite: the owner or an admin any invite, anyone else only their own.
    pub fn cancel_invite(&mut self, by: &Session, id: &str, now: i64) -> Result<(), Error> {
        let all = manager(by, "cancel invites").is_ok();
        if self.db().execute("DELETE FROM invites WHERE id = ?1 AND (?2 OR by_person = ?3)", params![id, all, by.person])? == 0 {
            return Err(Error::NotFound);
        }
        self.audit(now, Some(&by.person), Some(&by.device), "cancelled an invite", id);
        Ok(())
    }

    /// The invite a code or link's secret is for, still open. A wrong one counts toward the
    /// lockout that pairing codes have. A link's secret is too long to guess, so it's looked up
    /// before any lock, and a wrong one counts against its address only.
    fn open_invite(&mut self, given: &str, client: &str, now: i64) -> Result<Invite, Error> {
        let given = given.trim();
        let link = given.len() == 64;
        if !link {
            self.invite_misses.check(client, now)?;
        }
        let (column, key) = if link { ("secret", hash(given)) } else { ("code", hash(&letters(given))) };
        let found: Option<Invite> = self
            .db()
            .query_row(&format!("SELECT i.id, i.by_person, p.name, i.limits, i.share FROM invites i JOIN people p ON p.id = i.by_person WHERE i.{column} = ?1 AND i.expires > ?2"), params![key, now], |r| {
                Ok(Invite { id: r.get(0)?, by: r.get(1)?, by_name: r.get(2)?, limits: r.get(3)?, share: r.get::<_, Option<String>>(4)?.and_then(|t| serde_json::from_str(&t).ok()) })
            })
            .optional()?;
        found.ok_or_else(|| {
            let locked = if link { self.invite_misses.miss_address(client, now) } else { self.invite_misses.miss(client, now) };
            self.audit(now, None, None, "tried a wrong invite code", client);
            self.audit_lockout(locked, "invites", client, now);
            Error::Forbidden("That invite doesn't work. It may have been used, cancelled or expired: ask for a new one.".into())
        })
    }

    /// What an invite is for, before it's used: who made it, and for a share what it shares.
    pub fn look_invite(&mut self, given: &str, client: &str, now: i64) -> Result<Value, Error> {
        let invite = self.open_invite(given, client, now)?;
        Ok(match &invite.share {
            Some(share) => json!({ "by": invite.by_name, "role": "guest", "share": share }),
            None => json!({ "by": invite.by_name, "role": "teammate" }),
        })
    }

    /// Uses an invite: makes the person and this device, a computer, so they can pair their other
    /// devices from it. A teammate gets their own instance; a guest gets none, only the share.
    pub fn join(&mut self, given: &str, person_name: &str, device_name: &str, client: &str, now: i64) -> Result<Joined, Error> {
        let Invite { id: invite, by: by_person, by_name, limits, share } = self.open_invite(given, client, now)?;
        let grant = match &share {
            Some(share) => Some(self.shareable(&by_person, share).map_err(|e| match e {
                Error::NotFound | Error::Forbidden(_) => Error::Forbidden(format!("What {by_name} shared is gone. Ask them for a new invite.")),
                e => e,
            })?),
            None => None,
        };
        let person_name = clean_name(person_name, "Your name")?;
        let device_name = clean_name(device_name, "The device's name")?;
        let taken: i64 = self.db().query_row("SELECT count(*) FROM people WHERE lower(name) = lower(?1) AND left_at IS NULL", [&person_name], |r| r.get(0))?;
        if taken > 0 {
            return Err(Error::Conflict(format!("Someone on this server is already called {person_name}. Pick another name.")));
        }
        let (person, device, token, share_id) = (self.id(), self.id(), self.token(), self.id());
        let instance = if grant.is_none() { Some(self.id()) } else { None };
        if let Some(instance) = &instance {
            crate::store::make_private_dir(&crate::store::instance_dir(&self.data, instance)).map_err(Error::Internal)?;
        }
        let tx = self.db().unchecked_transaction()?;
        if tx.execute("DELETE FROM invites WHERE id = ?1", [&invite])? == 0 {
            return Err(Error::Forbidden("That invite was just used.".into()));
        }
        let role = if grant.is_some() { "guest" } else { "teammate" };
        tx.execute("INSERT INTO people (id, name, role, instance, created, limits) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![person, person_name, role, instance, now, if grant.is_some() { None } else { Some(limits) }])?;
        crate::auth::insert_device(&tx, &device, &token, &person, &device_name, Kind::Computer, now)?;
        if let (Some((instance, kind, thing, access)), Some(share)) = (&grant, &share) {
            let (memory, board) = crate::shares::shows(kind, share);
            tx.execute("INSERT INTO shares (id, by_person, instance, kind, thing, person, access, created, memory, board) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)", params![share_id, by_person, instance, kind, thing, person, access, now, memory, board])?;
        }
        tx.commit()?;
        self.invite_misses.clear(client);
        self.audit(now, Some(&person), Some(&device), if grant.is_some() { "joined as a guest" } else { "joined as a teammate" }, &format!("invited by {by_name}"));
        Ok(Joined { session: self.session(&token, now)?, token })
    }

    /// Changes a teammate's role (admin or teammate) or limits. The owner's are fixed, and no one
    /// changes their own limits.
    pub fn change_person(&mut self, by: &Session, id: &str, role: Option<&str>, limits: Option<&Limits>, now: i64) -> Result<(), Error> {
        manager(by, "change people")?;
        let current: Option<String> = self.db().query_row("SELECT role FROM people WHERE id = ?1 AND left_at IS NULL", [id], |r| r.get(0)).optional()?;
        let current = current.ok_or(Error::NotFound)?;
        if current == "guest" {
            return Err(Error::Forbidden("A guest has no Burrow Bubble here, so no role or limits to change.".into()));
        }
        if current == "owner" {
            return Err(Error::Forbidden("The owner's role and limits can't be changed. The owner can make an admin the owner instead.".into()));
        }
        if let Some(role) = role {
            if !matches!(role, "admin" | "teammate") {
                return Err(Error::BadRequest("Choose admin or teammate.".into()));
            }
            if role != current {
                self.db().execute("UPDATE people SET role = ?1 WHERE id = ?2", params![role, id])?;
                self.audit(now, Some(&by.person), Some(&by.device), if role == "admin" { "made an admin" } else { "made a teammate" }, id);
            }
        }
        if let Some(limits) = limits {
            if id == by.person {
                return Err(Error::Forbidden("You can't change your own limits. Ask the owner or another admin.".into()));
            }
            self.db().execute("UPDATE people SET limits = ?1 WHERE id = ?2", params![limits.to_json().to_string(), id])?;
            self.audit(now, Some(&by.person), Some(&by.device), "changed limits", id);
        }
        Ok(())
    }

    /// Makes an admin the owner; the owner becomes an admin. Only the owner may.
    pub fn transfer(&mut self, by: &Session, id: &str, now: i64) -> Result<(), Error> {
        if by.scope != Scope::Full || by.role != "owner" {
            return Err(Error::Forbidden("Only the owner, on a computer, can hand the server to someone else.".into()));
        }
        let role: Option<String> = self.db().query_row("SELECT role FROM people WHERE id = ?1 AND left_at IS NULL", [id], |r| r.get(0)).optional()?;
        if role.ok_or(Error::NotFound)? != "admin" {
            return Err(Error::Forbidden("Make them an admin first. Only an admin can become the owner.".into()));
        }
        let tx = self.db().unchecked_transaction()?;
        tx.execute("UPDATE people SET role = 'admin' WHERE id = ?1", [&by.person])?;
        tx.execute("UPDATE people SET role = 'owner', limits = NULL WHERE id = ?1", [id])?;
        tx.commit()?;
        self.audit(now, Some(&by.person), Some(&by.device), "made someone the owner", id);
        Ok(())
    }

    /// Freezes a person: their devices, pairings, app passwords, start page links, agents and
    /// invites end at once, and their instance is kept for 30 days. Gives the instance's id.
    fn freeze(&mut self, id: &str, now: i64) -> Result<Option<String>, Error> {
        let tx = self.db().unchecked_transaction()?;
        let instance: Option<Option<String>> = tx.query_row("SELECT instance FROM people WHERE id = ?1 AND left_at IS NULL", [id], |r| r.get(0)).optional()?;
        let instance = instance.ok_or(Error::NotFound)?;
        for table in ["devices", "pairings", "app_passwords", "start_links", "agents", "oauth_codes", "agent_access", "shares"] {
            tx.execute(&format!("DELETE FROM {table} WHERE person = ?1"), [id])?;
        }
        tx.execute("DELETE FROM invites WHERE by_person = ?1", [id])?;
        tx.execute("DELETE FROM shares WHERE by_person = ?1", [id])?;
        tx.execute("DELETE FROM note_links WHERE by_person = ?1 OR instance = ?2", params![id, instance])?;
        tx.execute("UPDATE people SET left_at = ?1, delete_at = ?2 WHERE id = ?3", params![now, now + FROZEN_FOR, id])?;
        tx.commit()?;
        self.shares_ended.send_replace(());
        Ok(instance)
    }

    /// Removes a teammate or admin. An admin can't remove the owner, and no one removes
    /// themselves this way: they leave.
    pub fn remove(&mut self, by: &Session, id: &str, now: i64) -> Result<Option<String>, Error> {
        manager(by, "remove people")?;
        if id == by.person {
            return Err(Error::Forbidden("To go, choose Leave This Server.".into()));
        }
        let role: Option<String> = self.db().query_row("SELECT role FROM people WHERE id = ?1 AND left_at IS NULL", [id], |r| r.get(0)).optional()?;
        if role.ok_or(Error::NotFound)? == "owner" {
            return Err(Error::Forbidden("The owner can't be removed.".into()));
        }
        let instance = self.freeze(id, now)?;
        self.audit(now, Some(&by.person), Some(&by.device), "removed someone", id);
        Ok(instance)
    }

    /// Leaves the server. The owner can't: they hand it to an admin first.
    pub fn leave(&mut self, by: &Session, now: i64) -> Result<Option<String>, Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("Leave from a computer, where you can export your things first.".into()));
        }
        if by.role == "owner" {
            return Err(Error::Forbidden("The owner can't leave. Make an admin the owner first.".into()));
        }
        let instance = self.freeze(&by.person, now)?;
        self.audit(now, Some(&by.person), Some(&by.device), "left", "");
        Ok(instance)
    }

    /// The instances of everyone frozen, kept until they're deleted.
    pub fn frozen_instances(&self) -> Result<std::collections::HashSet<String>, Error> {
        let mut stmt = self.db().prepare("SELECT instance FROM people WHERE left_at IS NOT NULL AND instance IS NOT NULL")?;
        Ok(stmt.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)
    }

    /// A frozen person's instance, for the owner or an admin to export or delete.
    pub fn frozen(&self, by: &Session, id: &str) -> Result<String, Error> {
        manager(by, "export or delete what someone left")?;
        let row: Option<Option<String>> = self.db().query_row("SELECT instance FROM people WHERE id = ?1 AND left_at IS NOT NULL", [id], |r| r.get(0)).optional()?;
        row.ok_or(Error::NotFound)?.ok_or(Error::NotFound)
    }

    /// Deletes a frozen person and everything in their instance, now.
    pub fn delete_person(&mut self, by: &Session, id: &str, now: i64) -> Result<(), Error> {
        self.frozen(by, id)?;
        self.purge(id)?;
        self.audit(now, Some(&by.person), Some(&by.device), "deleted what someone left", id);
        Ok(())
    }

    /// Deletes a person, their instance's folder, what it has in the trash, and its rows.
    fn purge(&mut self, id: &str) -> Result<(), Error> {
        let instance: Option<String> = self.db().query_row("SELECT instance FROM people WHERE id = ?1", [id], |r| r.get(0)).optional()?.flatten();
        if let Some(instance) = &instance {
            let dir = crate::store::instance_dir(&self.data, instance);
            if dir.exists() {
                std::fs::remove_dir_all(&dir).map_err(|e| Error::Internal(format!("deleting {}: {e}", dir.display())))?;
            }
            for entry in trash_of(&self.data, instance) {
                let gone = if entry.file_type().is_ok_and(|t| t.is_dir()) { std::fs::remove_dir_all(entry.path()) } else { std::fs::remove_file(entry.path()) };
                gone.map_err(|e| Error::Internal(format!("deleting {}: {e}", entry.path().display())))?;
            }
            for table in ["dav_items", "dav_changes", "bookmark_fields", "note_vaults", "note_files", "note_past", "setting_keys"] {
                self.db().execute(&format!("DELETE FROM {table} WHERE instance = ?1"), [instance])?;
            }
            remeasure(instance);
        }
        self.db().execute("DELETE FROM people WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Deletes what frozen people left once their 30 days are up, invites that expired, and audit
    /// lines past 90 days.
    pub fn sweep(&mut self, now: i64) -> Result<(), Error> {
        let due: Vec<String> = {
            let mut stmt = self.db().prepare("SELECT id FROM people WHERE delete_at IS NOT NULL AND delete_at <= ?1")?;
            stmt.query_map([now], |r| r.get(0))?.collect::<Result<_, _>>()?
        };
        for id in due {
            self.purge(&id)?;
            self.audit(now, None, None, "deleted what someone left after 30 days", &id);
        }
        self.db().execute("DELETE FROM invites WHERE expires <= ?1", [now])?;
        self.db().execute("DELETE FROM audit WHERE at < ?1", [now - AUDIT_FOR])?;
        Ok(())
    }

    /// The audit log, newest first: everything for the owner and admins, a person's own lines
    /// for anyone else. Never content, only who did what.
    pub fn audit_log(&self, by: &Session, limit: i64) -> Result<Value, Error> {
        let all = by.scope == Scope::Full && matches!(by.role.as_str(), "owner" | "admin");
        let mut stmt = self.db().prepare(
            "SELECT a.at, a.action, a.detail, p.name, d.name, a.person FROM audit a LEFT JOIN people p ON p.id = a.person LEFT JOIN devices d ON d.id = a.device
             WHERE ?1 OR a.person = ?2 ORDER BY a.id DESC LIMIT ?3",
        )?;
        let names: HashMap<String, String> = {
            let mut s = self.db().prepare("SELECT id, name FROM people")?;
            s.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?
        };
        let rows = stmt.query_map(params![all, by.person, limit.clamp(1, 500)], |r| {
            let detail: String = r.get(2)?;
            // A line about a person names them rather than their id.
            let detail = names.get(&detail).cloned().unwrap_or(detail);
            Ok(json!({ "at": r.get::<_, i64>(0)?, "action": r.get::<_, String>(1)?, "detail": detail, "person": r.get::<_, Option<String>>(3)?, "device": r.get::<_, Option<String>>(4)? }))
        })?;
        Ok(Value::Array(rows.collect::<Result<_, _>>()?))
    }
}

pub fn routes() -> Router<App> {
    Router::new()
        .route("/join", get(crate::app::index))
        .route("/api/v1/people", get(people))
        .route("/api/v1/people/{id}", axum::routing::patch(change).delete(remove))
        .route("/api/v1/people/{id}/owner", post(transfer))
        .route("/api/v1/people/{id}/export", get(export_frozen))
        .route("/api/v1/people/{id}/instance", delete(delete_frozen))
        .route("/api/v1/invites", post(invite))
        .route("/api/v1/invites/{id}", delete(cancel))
        .route("/api/v1/join", post(join))
        .route("/api/v1/join/look", post(look))
        .route("/api/v1/me/export", get(export_mine))
        .route("/api/v1/me/leave", post(leave))
        .route("/api/v1/audit", get(audit))
}

fn text(body: &Value, key: &str) -> String {
    body.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

async fn people(State(cloud): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let by = session(&cloud, &headers)?;
    Ok(Json(lock_cloud(&cloud).people(&by, now())?))
}

/// Makes an invite. The code and the link are in this reply only.
async fn invite(State(cloud): State<Shared>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let by = session(&cloud, &headers)?;
    let limits = Limits::parse(&body["limits"])?;
    let (mut made, code, secret) = lock_cloud(&cloud).invite(&by, &text(&body, "name"), body["hours"].as_i64().unwrap_or(0), &limits, now())?;
    made["code"] = Value::String(code);
    made["path"] = Value::String(format!("/join#{secret}"));
    Ok((StatusCode::CREATED, [(header::CACHE_CONTROL, "no-store")], Json(made)).into_response())
}

async fn cancel(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, Error> {
    let by = session(&cloud, &headers)?;
    lock_cloud(&cloud).cancel_invite(&by, &id, now())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn look(State(cloud): State<Shared>, Client(from): Client, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    Ok(Json(lock_cloud(&cloud).look_invite(&text(&body, "code"), &from, now())?))
}

async fn join(State(cloud): State<Shared>, headers: HeaderMap, Client(from): Client, Json(body): Json<Value>) -> Result<Response, Error> {
    let j = lock_cloud(&cloud).join(&text(&body, "code"), &text(&body, "name"), &text(&body, "device"), &from, now())?;
    Ok(crate::http::joined(&headers, &body, j))
}

/// Changes a teammate's role ("role") or limits ("limits").
async fn change(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let by = session(&cloud, &headers)?;
    let limits = match body.get("limits") {
        Some(v) => Some(Limits::parse(v)?),
        None => None,
    };
    let mut cloud = lock_cloud(&cloud);
    cloud.change_person(&by, &id, body.get("role").and_then(Value::as_str), limits.as_ref(), now())?;
    Ok(Json(cloud.people(&by, now())?))
}

async fn transfer(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, Error> {
    let by = session(&cloud, &headers)?;
    lock_cloud(&cloud).transfer(&by, &id, now())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn remove(State(app): State<App>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, Error> {
    let by = session(&app.cloud, &headers)?;
    let mut cloud = lock_cloud(&app.cloud);
    let instance = cloud.remove(&by, &id, now())?;
    // A guest keeps nothing here, so nothing waits 30 days to be exported.
    if instance.is_none() {
        cloud.purge(&id)?;
    }
    drop(cloud);
    if let Some(i) = instance {
        app.rivetings.close(&i);
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Leaves the server; with "now", what was left is deleted at once instead of in 30 days.
async fn leave(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let by = session(&app.cloud, &headers)?;
    let mut cloud = lock_cloud(&app.cloud);
    let instance = cloud.leave(&by, now())?;
    if body["now"].as_bool() == Some(true) || instance.is_none() {
        cloud.purge(&by.person)?;
    }
    drop(cloud);
    if let Some(i) = instance {
        app.rivetings.close(&i);
    }
    let mut res = StatusCode::NO_CONTENT.into_response();
    crate::http::clear_cookies(&headers, &mut res);
    Ok(res)
}

async fn delete_frozen(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, Error> {
    let by = session(&cloud, &headers)?;
    lock_cloud(&cloud).delete_person(&by, &id, now())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn export_frozen(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Result<Response, Error> {
    let by = session(&cloud, &headers)?;
    let (data, instance, name) = {
        let cloud = lock_cloud(&cloud);
        let instance = cloud.frozen(&by, &id)?;
        let name: String = cloud.db().query_row("SELECT name FROM people WHERE id = ?1", [&id], |r| r.get(0))?;
        cloud.audit(now(), Some(&by.person), Some(&by.device), "exported what someone left", &id);
        (cloud.data.clone(), instance, name)
    };
    export(&data, &instance, &name)
}

async fn export_mine(State(cloud): State<Shared>, headers: HeaderMap) -> Result<Response, Error> {
    let by = session(&cloud, &headers)?;
    if by.scope != Scope::Full {
        return Err(Error::Forbidden("Export from a computer.".into()));
    }
    let instance = by.instance.clone().ok_or(Error::NotFound)?;
    let data = lock_cloud(&cloud).data.clone();
    lock_cloud(&cloud).audit(now(), Some(&by.person), Some(&by.device), "exported their things", "");
    export(&data, &instance, &by.person_name)
}

/// An instance's folder as a .tar.gz, streamed from the system's tar as it's written.
fn export(data: &FsPath, instance: &str, name: &str) -> Result<Response, Error> {
    let mut child = std::process::Command::new("tar").args(["-czf", "-", "-C"]).arg(data.join("instances")).arg(instance).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().map_err(|e| Error::Internal(format!("starting tar: {e}")))?;
    let mut out = child.stdout.take().ok_or_else(|| Error::Internal("tar gave no output".into()))?;
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(8);
    std::thread::spawn(move || {
        use std::io::Read;
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match out.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.blocking_send(Ok(Bytes::copy_from_slice(&buf[..n]))).is_err() {
                        let _ = child.kill();
                        break;
                    }
                }
                Err(e) => {
                    let _ = tx.blocking_send(Err(e));
                    break;
                }
            }
        }
        let _ = child.wait();
    });
    let stream = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|c| (c, rx)) });
    let file: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    let disposition = format!("attachment; filename=\"burrow-bubble-{file}.tar.gz\"");
    Ok(([(header::CONTENT_TYPE, "application/gzip".to_string()), (header::CONTENT_DISPOSITION, disposition), (header::CACHE_CONTROL, "no-store".to_string())], Body::from_stream(stream)).into_response())
}

async fn audit(State(cloud): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let by = session(&cloud, &headers)?;
    Ok(Json(json!({ "audit": lock_cloud(&cloud).audit_log(&by, 200)? })))
}

/// Refuses writes that add to a full instance: new notes and vaults, messages, Rivets, rooms,
/// memory and moving Rivets here. /dav checks for itself, since it signs in its own way.
pub async fn storage_gate(State(app): State<App>, req: Request, next: Next) -> Response {
    let (m, p) = (req.method().as_str(), req.uri().path());
    let adds = match m {
        "PUT" => p.starts_with("/api/v1/notes/") || p.starts_with("/api/v1/riveting/memory/"),
        "POST" => p == "/api/v1/notes" || p == "/api/v1/riveting/rivets" || p == "/api/v1/riveting/rooms" || p == "/api/v1/riveting/import" || p.starts_with("/api/v1/riveting/offers/") || (p.starts_with("/api/v1/riveting/chats/") && p.ends_with("/messages")),
        _ => false,
    };
    if adds
        && let Ok(s) = session(&app.cloud, req.headers())
        && let Some(instance) = &s.instance
        && let Err(e) = lock_cloud(&app.cloud).has_room(instance)
    {
        return e.into_response();
    }
    next.run(req).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_in};

    fn owner(addr: &str, code: &str) -> String {
        let (_, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        bearer(&owner["token"])
    }

    #[test]
    fn limits_read_and_say_themselves() {
        let l = Limits::parse(&json!({ "storage": 5_000_000_000u64, "devices": 3, "rivets": null, "providers": ["claude", "nothing"] })).unwrap();
        assert_eq!(l, Limits { storage: Some(5_000_000_000), devices: Some(3), rivets: None, providers: Some(vec!["claude".into()]), computer_hours: None });
        assert!(l.allows("claude") && !l.allows("grok"));
        assert!(Limits::default().allows("grok"));
        assert!(Limits::parse(&json!({ "devices": 0 })).is_err());
        assert_eq!(Limits::read(Some(l.to_json().to_string())), l);
        assert_eq!((size(5_000_000_000), size(1_500_000_000), size(20_000)), ("5 GB".into(), "1.5 GB".into(), "1 MB".into()));
    }

    #[test]
    fn a_teammate_joins_with_their_own_instance_and_limits() {
        let (addr, code, data) = start_in("teammates");
        crate::riveting::tests::fake_claude(&data, "Hello");
        let a = owner(&addr, &code);
        let a = [("Authorization", a.as_str())];

        // The owner invites Sam, with two devices, no Grok, and a small store.
        let limits = json!({ "storage": 2000, "devices": 2, "rivets": 1, "providers": ["claude", "codex"] });
        let (status, _, inv) = call(&addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": "Sam", "hours": 48, "limits": limits })));
        assert_eq!(status, 201);
        let code8 = inv["code"].as_str().unwrap().to_string();
        assert_eq!(code8.len(), 9);
        let secret = inv["path"].as_str().unwrap().strip_prefix("/join#").unwrap().to_string();
        let (_, _, list) = call(&addr, "GET", "/api/v1/people", &a, None);
        assert_eq!(list["invites"][0]["name"], "Sam");
        assert_eq!(list["defaults"]["devices"], 2, "the next invite starts from these limits");

        // The link shows who invited, and joining with the code (any case) makes Sam's computer.
        let (_, _, look) = call(&addr, "POST", "/api/v1/join/look", &[], Some(json!({ "code": secret })));
        assert_eq!(look["by"], "Aaron");
        assert_eq!(call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": code8.to_lowercase(), "name": "aaron", "device": "Mac" }))).0, 409, "a name already taken");
        let (status, _, sam) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": code8.to_lowercase(), "name": "Sam", "device": "ThinkPad" })));
        assert_eq!(status, 201, "{sam}");
        assert_eq!(sam["person"]["role"], "teammate");
        let s = bearer(&sam["token"]);
        let s = [("Authorization", s.as_str())];
        assert_eq!(call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": secret, "name": "Kim", "device": "Mac" }))).0, 403, "used once");

        // Sam has an instance of their own, sees only themselves and can't manage anyone.
        let (_, _, mine) = call(&addr, "GET", "/api/v1/people", &s, None);
        assert_eq!(mine["people"].as_array().unwrap().len(), 1);
        assert_eq!(mine["owner"], "Aaron");
        assert_eq!(call(&addr, "POST", "/api/v1/invites", &s, Some(json!({ "name": "Kim" }))).0, 403);
        let (_, _, everyone) = call(&addr, "GET", "/api/v1/people", &a, None);
        let row = everyone["people"].as_array().unwrap().iter().find(|p| p["name"] == "Sam").unwrap().clone();
        assert_eq!((row["role"].as_str(), row["devices"].as_i64(), row["limits"]["rivets"].as_i64()), (Some("teammate"), Some(1), Some(1)));
        assert_eq!(call(&addr, "POST", "/api/v1/notes", &s, Some(json!({ "name": "Mine" }))).0, 201);
        let instances: Vec<_> = std::fs::read_dir(data.join("instances")).unwrap().flatten().collect();
        assert_eq!(instances.len(), 2, "the owner's and Sam's");

        // Limits: one more device, then no more; Grok isn't offered; one Rivet only.
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &s, Some(json!({ "kind": "phone" })));
        assert_eq!(call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" }))).0, 201);
        let (_, _, p) = call(&addr, "POST", "/api/v1/pairings", &s, Some(json!({ "kind": "phone" })));
        assert_eq!(call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "iPad" }))).0, 403);
        let (_, _, engines) = call(&addr, "GET", "/api/v1/riveting/engines", &s, None);
        assert!(engines["engines"].as_array().unwrap().iter().all(|e| e["id"] != "grok"));
        assert_eq!(call(&addr, "POST", "/api/v1/riveting/engines/grok/sign-in", &s, None).0, 403);
        let (status, _, nova) = call(&addr, "POST", "/api/v1/riveting/rivets", &s, Some(json!({ "name": "Nova", "title": "Travel" })));
        assert_eq!(status, 201, "{nova}");
        let (status, _, said) = call(&addr, "POST", "/api/v1/riveting/rivets", &s, Some(json!({ "name": "Kai", "title": "Errands" })));
        assert_eq!(status, 409);
        assert!(said["error"].as_str().unwrap().contains("ask Aaron"), "{said}");

        // A full store refuses new notes and keeps reading them.
        let path = "/api/v1/notes/Mine/file?path=a.md&base=0";
        let big = "x".repeat(1500);
        assert_eq!(call(&addr, "PUT", path, &s, Some(json!(big))).0, 200);
        for i in crate::people::tests::instances(&data) {
            remeasure(&i);
        }
        let (status, _, full) = call(&addr, "PUT", "/api/v1/notes/Mine/file?path=b.md&base=0", &s, Some(json!("more")));
        assert_eq!(status, 403);
        assert!(full["error"].as_str().unwrap().starts_with("Your Burrow is full"), "{full}");
        assert_eq!(call(&addr, "GET", path, &s, None).0, 200);

        // Sam becomes an admin, then the owner; Aaron is an admin and can't remove Sam's role.
        let sam_id = sam["person"]["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "POST", &format!("/api/v1/people/{sam_id}/owner"), &a, None).0, 403, "only an admin");
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/people/{sam_id}"), &a, Some(json!({ "role": "admin" }))).0, 200);
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/people/{sam_id}"), &s, Some(json!({ "limits": {} }))).0, 403, "not their own limits");
        assert_eq!(call(&addr, "POST", &format!("/api/v1/people/{sam_id}/owner"), &a, None).0, 204);
        let (_, _, me) = call(&addr, "GET", "/api/v1/me", &a, None);
        assert_eq!(me["person"]["role"], "admin");
        let aaron_id = me["person"]["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/people/{sam_id}"), &a, None).0, 403, "an admin can't remove the owner");

        // Sam removes Aaron: Aaron's devices stop at once, and what he kept waits to be exported.
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/people/{aaron_id}"), &s, None).0, 204);
        assert_eq!(call(&addr, "GET", "/api/v1/me", &a, None).0, 401);
        let export = raw_get(&addr, &format!("/api/v1/people/{aaron_id}/export"), s[0].1);
        let head = String::from_utf8_lossy(&export[..export.windows(4).position(|w| w == b"\r\n\r\n").unwrap()]).to_ascii_lowercase();
        assert!(head.starts_with("http/1.1 200") && head.contains("application/gzip"), "{head}");
        assert!(export.windows(2).any(|w| w == [0x1f, 0x8b]), "a gzip stream");
        let (_, _, log) = call(&addr, "GET", "/api/v1/audit", &s, None);
        let actions: Vec<&str> = log["audit"].as_array().unwrap().iter().map(|l| l["action"].as_str().unwrap()).collect();
        assert!(actions.contains(&"joined as a teammate") && actions.contains(&"removed someone") && actions.contains(&"made someone the owner"), "{actions:?}");
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/people/{aaron_id}/instance"), &s, None).0, 204);
        let (_, _, everyone) = call(&addr, "GET", "/api/v1/people", &s, None);
        assert_eq!(everyone["people"].as_array().unwrap().len(), 1);
        assert_eq!(std::fs::read_dir(data.join("instances")).unwrap().count(), 1);
    }

    #[test]
    fn wrong_invite_codes_lock_and_frozen_people_go_after_30_days() {
        let (addr, code, data) = start_in("invite-codes");
        let a = owner(&addr, &code);
        let a = [("Authorization", a.as_str())];
        for _ in 0..5 {
            assert_eq!(call(&addr, "POST", "/api/v1/join/look", &[], Some(json!({ "code": "AAAA-AAAA" }))).0, 403);
        }
        let (_, _, inv) = call(&addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": "Kim" })));
        assert_eq!(call(&addr, "POST", "/api/v1/join/look", &[], Some(json!({ "code": inv["code"] }))).0, 429, "locked for a while");

        let mut cloud = Cloud::open(data.clone(), now()).unwrap();
        let (_, code, _) = {
            let by = cloud.db().query_row("SELECT p.id FROM people p", [], |r| r.get::<_, String>(0)).unwrap();
            let s = Session { person: by, person_name: "Aaron".into(), role: "owner".into(), instance: None, device: String::new(), device_name: String::new(), scope: Scope::Full };
            cloud.invite(&s, "Lee", 0, &Limits::default(), now()).unwrap()
        };
        let lee = cloud.join(&code, "Lee", "Laptop", "203.0.113.5", now()).unwrap().session;
        let trashed = |instance: &str| data.join("trash").join(format!("{instance}-note-3-1000"));
        let (lees, others) = (trashed(lee.instance.as_deref().unwrap()), trashed("someone-else"));
        for t in [&lees, &others] {
            std::fs::create_dir_all(t.join("Work")).unwrap();
            std::fs::write(t.join("Work/a.md"), "# A\n").unwrap();
        }
        assert!(cloud.frozen_instances().unwrap().is_empty());
        cloud.leave(&lee, now()).unwrap();
        assert_eq!(cloud.frozen_instances().unwrap(), [lee.instance.clone().unwrap()].into(), "their calendar accounts stop syncing");
        assert!(cloud.session("anything", now()).is_err());
        cloud.sweep(now() + FROZEN_FOR - 10).unwrap();
        assert_eq!(cloud.db().query_row("SELECT count(*) FROM people WHERE id = ?1", [&lee.person], |r| r.get::<_, i64>(0)).unwrap(), 1, "kept for 30 days");
        cloud.sweep(now() + FROZEN_FOR + 10).unwrap();
        assert_eq!(cloud.db().query_row("SELECT count(*) FROM people WHERE id = ?1", [&lee.person], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert!(!crate::store::instance_dir(&data, lee.instance.as_deref().unwrap()).exists());
        assert!(!lees.exists() && others.exists(), "their trash goes with them, and only theirs");
    }

    #[test]
    fn a_removed_persons_note_links_end_at_once() {
        let (addr, code, _data) = start_in("removed-links");
        let a = owner(&addr, &code);
        let a = [("Authorization", a.as_str())];
        let (_, _, inv) = call(&addr, "POST", "/api/v1/invites", &a, Some(json!({ "name": "Sam" })));
        let (_, _, sam) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Sam", "device": "ThinkPad" })));
        let s = bearer(&sam["token"]);
        let s = [("Authorization", s.as_str())];
        call(&addr, "POST", "/api/v1/notes", &s, Some(json!({ "name": "Mine" })));
        assert_eq!(call(&addr, "PUT", "/api/v1/notes/Mine/file?path=a.md&base=0", &s, Some(json!("# A"))).0, 200);
        let (_, _, link) = call(&addr, "POST", "/api/v1/note-links", &s, Some(json!({ "vault": "Mine", "path": "a.md" })));
        let page = format!("/s/{}", link["token"].as_str().unwrap());
        assert_eq!(call(&addr, "GET", &page, &[], None).0, 200);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/people/{}", sam["person"]["id"].as_str().unwrap()), &a, None).0, 204);
        assert_eq!(call(&addr, "GET", &page, &[], None).0, 404);
    }

    #[test]
    fn an_invite_link_works_while_wrong_codes_have_locked_invites_for_everyone() {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-invite-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cloud = Cloud::open(dir.clone(), 1000).unwrap();
        let code = cloud.setup_code().unwrap().to_string();
        let me = cloud.set_up(&code, "Aaron", "Latitude", "203.0.113.5", 1000).unwrap().session;
        let (_, typed, secret) = cloud.invite(&me, "Kim", 0, &Limits::default(), 1000).unwrap();
        for i in 0..100 {
            let _ = cloud.look_invite("AAAA-AAAA", &format!("198.51.100.{}", i % 50), 1001);
        }
        assert!(matches!(cloud.look_invite(&typed, "203.0.113.9", 1002), Err(Error::TooMany(_))), "typed codes wait");
        assert!(cloud.join(&secret, "Kim", "Laptop", "198.51.100.1", 1002).is_ok(), "the link works, even from a locked address");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn storage_counts_the_trash_the_database_and_what_comes_in() {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-storage-counts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut cloud = Cloud::open(dir.clone(), 1000).unwrap();
        let code = cloud.setup_code().unwrap().to_string();
        let me = cloud.set_up(&code, "Aaron", "Latitude", "203.0.113.5", 1000).unwrap().session;
        let limits = Limits::parse(&json!({ "storage": 10_000 })).unwrap();
        let (_, typed, _) = cloud.invite(&me, "Sam", 0, &limits, 1000).unwrap();
        let sam = cloud.join(&typed, "Sam", "Laptop", "203.0.113.5", 1000).unwrap().session;
        let instance = sam.instance.clone().unwrap();
        assert!(cloud.has_room_for(&instance, 11_000).is_err(), "a write bigger than what's left");
        assert!(cloud.has_room_for(&instance, 9_000).is_ok());
        // What was let in counts until the folder is walked again.
        assert!(cloud.has_room_for(&instance, 2_000).is_err(), "the 9 kB let in a moment ago counts");
        remeasure(&instance);
        // The trash and the database count as the person's.
        let trash = dir.join("trash").join(format!("{instance}-calendars-work-1000"));
        std::fs::create_dir_all(&trash).unwrap();
        std::fs::write(trash.join("big.ics"), vec![b'x'; 6_000]).unwrap();
        cloud.db().execute("INSERT INTO bookmark_fields (instance, record, field, value, clock, version) VALUES (?1, 'l:1', 'url', ?2, 'c', 1)", params![instance, "y".repeat(3_000)]).unwrap();
        assert!(cloud.stored(&instance) >= 9_000);
        assert!(cloud.has_room_for(&instance, 2_000).is_err());
        assert!(cloud.has_room(&instance).is_ok(), "a little is still left");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A GET whose answer isn't text, as bytes, headers included.
    fn raw_get(addr: &str, path: &str, auth: &str) -> Vec<u8> {
        use std::io::{Read, Write};
        let mut c = std::net::TcpStream::connect(addr).unwrap();
        c.write_all(format!("GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nAuthorization: {auth}\r\n\r\n").as_bytes()).unwrap();
        let mut out = Vec::new();
        c.read_to_end(&mut out).unwrap();
        out
    }

    pub(crate) fn instances(data: &FsPath) -> Vec<String> {
        std::fs::read_dir(data.join("instances")).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()
    }
}
