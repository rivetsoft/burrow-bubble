//! Shares: one thing in someone's instance, so far a Notes vault, a Riveting room, a calendar,
//! an address book or a bookmark group, given to one other person to read or to edit.
//!
//! The thing stays in the sharer's instance. A share is a row (thing, person, access) checked on
//! every request that reaches the thing through it, so ending a share ends the access at once
//! and nothing is left in anyone else's instance. Someone already on the server gets the share
//! straight away; anyone else gets an invite, and joining with it makes them a guest: a person
//! with devices and shares and no instance of their own.

use crate::auth::{Cloud, Error, Scope, Session};
use crate::http::{Shared, lock_cloud, now, session};
use axum::Router;
use axum::extract::{Json, Path, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, put};
use rusqlite::{OptionalExtension, params};
use serde_json::{Value, json};

/// What can be shared so far: "contacts" is an address book.
const KINDS: [&str; 5] = ["vault", "room", "calendar", "contacts", "bookmarks"];

/// A share someone was given: where the thing is, what it is, whether they may change it, and
/// who gave it, by name and by id.
pub struct Grant {
    pub instance: String,
    pub thing: String,
    pub edit: bool,
    pub by: String,
    pub sharer: String,
    /// A room's share shows the room's memory, to read.
    pub memory: bool,
    /// A room's share shows the room's cards on the board; shared to talk in, the person may add one.
    pub board: bool,
    /// When it was shared.
    pub created: i64,
}

/// What a share of this kind shows besides the thing, from a share's JSON: for a room, its
/// memory and its board. Nothing else has either.
pub(crate) fn shows(kind: &str, share: &Value) -> (bool, bool) {
    if kind != "room" {
        return (false, false);
    }
    (share["memory"].as_bool().unwrap_or(false), share["board"].as_bool().unwrap_or(false))
}

/// The most messages a day a room's limit can be set to.
const PER_DAY_MAX: i64 = 10_000;

/// Today, as the day number the room limits count by: days since 1970, in UTC.
fn day(now: i64) -> i64 {
    now.div_euclid(86_400)
}

/// A Riveting room's name, read from its file in an instance; None when there's no such room.
pub(crate) fn room_name(data: &std::path::Path, instance: &str, id: &str) -> Option<String> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return None;
    }
    let text = std::fs::read_to_string(crate::store::instance_dir(data, instance).join("riveting").join("rooms").join(id)).ok()?;
    Some(rivet_team::store::parse_room(id, &text).name)
}

fn access_ok(access: &str) -> Result<(), Error> {
    if matches!(access, "read" | "edit") { Ok(()) } else { Err(Error::BadRequest("Choose read or edit.".into())) }
}

impl Cloud {
    /// A share given to this person, of this kind, by its id. Anything else, someone else's
    /// share included, is not found.
    pub fn granted(&self, by: &Session, id: &str, kind: &str) -> Result<Grant, Error> {
        self.db()
            .query_row("SELECT s.instance, s.thing, s.access, p.name, p.id, s.memory, s.board, s.created FROM shares s JOIN people p ON p.id = s.by_person WHERE s.id = ?1 AND s.person = ?2 AND s.kind = ?3", params![id, by.person, kind], |r| {
                Ok(Grant { instance: r.get(0)?, thing: r.get(1)?, edit: r.get::<_, String>(2)? == "edit", by: r.get(3)?, sharer: r.get(4)?, memory: r.get(5)?, board: r.get(6)?, created: r.get(7)? })
            })
            .optional()?
            .ok_or(Error::NotFound)
    }

    /// The things of one kind shared with this person, each with its share's id.
    pub fn shared_with(&self, person: &str, kind: &str) -> Result<Vec<(String, Grant)>, Error> {
        let mut stmt = self.db().prepare("SELECT s.id, s.instance, s.thing, s.access, p.name, p.id, s.memory, s.board, s.created FROM shares s JOIN people p ON p.id = s.by_person WHERE s.person = ?1 AND s.kind = ?2 ORDER BY p.name COLLATE NOCASE, s.created")?;
        let rows = stmt.query_map(params![person, kind], |r| Ok((r.get(0)?, Grant { instance: r.get(1)?, thing: r.get(2)?, edit: r.get::<_, String>(3)? == "edit", by: r.get(4)?, sharer: r.get(5)?, memory: r.get(6)?, board: r.get(7)?, created: r.get(8)? })))?.collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Checks that a thing can be shared from a person's instance and gives where it is, its
    /// kind, the thing and the access: what a share invite holds, checked again when it's used.
    pub(crate) fn shareable(&self, person: &str, share: &Value) -> Result<(String, String, String, String), Error> {
        let (kind, thing, access) = (share["kind"].as_str().unwrap_or_default(), share["thing"].as_str().unwrap_or_default(), share["access"].as_str().unwrap_or_default());
        if !KINDS.contains(&kind) {
            return Err(Error::BadRequest("Only Notes vaults, Riveting rooms, calendars, address books and bookmark groups can be shared so far.".into()));
        }
        access_ok(access)?;
        let instance: Option<Option<String>> = self.db().query_row("SELECT instance FROM people WHERE id = ?1 AND left_at IS NULL", [person], |r| r.get(0)).optional()?;
        let instance = instance.flatten().ok_or_else(|| Error::Forbidden("Only someone with their own Burrow Bubble on this server can share things.".into()))?;
        match kind {
            "room" => room_name(&self.data, &instance, thing).map(drop).ok_or(Error::NotFound)?,
            "calendar" | "contacts" => crate::dav::collection_name(&self.data, &instance, kind, thing).map(drop).ok_or(Error::NotFound)?,
            "bookmarks" => crate::bookmarks::group_name(self.db(), &instance, thing).map(drop).ok_or(Error::NotFound)?,
            _ => crate::notes::has_vault(self.db(), &instance, thing).map_err(|_| Error::NotFound)?,
        }
        Ok((instance, kind.to_string(), thing.to_string(), access.to_string()))
    }

    /// What this person shares and what's shared with them, their invites to shares still
    /// open, and who on the server they can share with.
    pub fn shares(&self, by: &Session, now: i64) -> Result<Value, Error> {
        let db = self.db();
        let name = |instance: &str, kind: &str, thing: &str| self.share_name(instance, kind, thing);
        // A room's share also says whether it shows the room's memory and board, and, to its
        // owner, what the room's limit is, if it has one, and whether the Rivets use their tools
        // for the people it's shared with.
        let room = |v: &mut Value, memory: bool, board: bool, limit: Option<i64>, tools: Option<bool>| {
            if v["kind"] == "room" {
                v["memory"] = json!(memory);
                v["board"] = json!(board);
                if let Some(t) = tools {
                    v["tools"] = json!(t);
                }
                if limit.is_some() {
                    v["per_day"] = json!(limit);
                }
            }
        };
        let mut stmt = db.prepare("SELECT s.id, s.kind, s.thing, s.access, s.created, p.id, p.name, s.instance, s.memory, s.board, l.per_day, t.room IS NOT NULL FROM shares s JOIN people p ON p.id = s.person LEFT JOIN room_limits l ON s.kind = 'room' AND l.instance = s.instance AND l.room = s.thing LEFT JOIN room_tools t ON s.kind = 'room' AND t.instance = s.instance AND t.room = s.thing WHERE s.by_person = ?1 ORDER BY s.thing COLLATE NOCASE, p.name COLLATE NOCASE")?;
        let mine: Vec<Value> = stmt
            .query_map([&by.person], |r| {
                let (kind, thing) = (r.get::<_, String>(1)?, r.get::<_, String>(2)?);
                let mut v = json!({ "id": r.get::<_, String>(0)?, "name": name(&r.get::<_, String>(7)?, &kind, &thing), "kind": kind, "thing": thing, "access": r.get::<_, String>(3)?, "created": r.get::<_, i64>(4)?, "person": { "id": r.get::<_, String>(5)?, "name": r.get::<_, String>(6)? } });
                room(&mut v, r.get(8)?, r.get(9)?, r.get(10)?, Some(r.get(11)?));
                Ok(v)
            })?
            .collect::<Result<_, _>>()?;
        let mut stmt = db.prepare("SELECT s.id, s.kind, s.thing, s.access, s.created, p.name, s.instance, s.memory, s.board FROM shares s JOIN people p ON p.id = s.by_person WHERE s.person = ?1 ORDER BY s.thing COLLATE NOCASE, p.name COLLATE NOCASE")?;
        let with_me: Vec<Value> = stmt
            .query_map([&by.person], |r| {
                let (kind, thing) = (r.get::<_, String>(1)?, r.get::<_, String>(2)?);
                let mut v = json!({ "id": r.get::<_, String>(0)?, "name": name(&r.get::<_, String>(6)?, &kind, &thing), "kind": kind, "thing": thing, "access": r.get::<_, String>(3)?, "created": r.get::<_, i64>(4)?, "by": r.get::<_, String>(5)? });
                room(&mut v, r.get(7)?, r.get(8)?, None, None);
                Ok(v)
            })?
            .collect::<Result<_, _>>()?;
        let mut stmt = db.prepare("SELECT id, name, share, created, expires FROM invites WHERE by_person = ?1 AND share IS NOT NULL AND expires > ?2 ORDER BY created DESC, id")?;
        let invites: Vec<Value> = stmt
            .query_map(params![by.person, now], |r| {
                let share: Value = serde_json::from_str(&r.get::<_, String>(2)?).unwrap_or_default();
                Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "share": share, "created": r.get::<_, i64>(3)?, "expires": r.get::<_, i64>(4)? }))
            })?
            .collect::<Result<_, _>>()?;
        let mut stmt = db.prepare("SELECT id, name FROM people WHERE id != ?1 AND left_at IS NULL ORDER BY name COLLATE NOCASE")?;
        let people: Vec<Value> = stmt.query_map([&by.person], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)? })))?.collect::<Result<_, _>>()?;
        // The calendars and address books there are to share, as Notes and Riveting list theirs.
        let (calendars, address_books) = match &by.instance {
            Some(i) if by.scope == Scope::Full => (crate::dav::collections_of(&self.data, i, "calendar"), crate::dav::collections_of(&self.data, i, "contacts")),
            _ => (Vec::new(), Vec::new()),
        };
        let bookmark_groups: Vec<Value> = match &by.instance {
            Some(i) if by.scope == Scope::Full => crate::bookmarks::book(db, i)?.groups.iter().map(|g| json!({ "id": g.id, "name": g.name })).collect(),
            _ => Vec::new(),
        };
        Ok(json!({ "mine": mine, "with_me": with_me, "invites": invites, "people": people, "can_share": by.instance.is_some() && by.scope == Scope::Full, "calendars": calendars, "address_books": address_books, "bookmark_groups": bookmark_groups }))
    }

    /// Shares a thing with someone already on the server, or changes what they may do with it
    /// if it's shared with them already.
    pub fn share(&mut self, by: &Session, share: &Value, person: &str, now: i64) -> Result<Value, Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("Share things from a computer.".into()));
        }
        let (instance, kind, thing, access) = self.shareable(&by.person, share)?;
        if person == by.person {
            return Err(Error::BadRequest("Choose someone else to share it with.".into()));
        }
        let name: Option<String> = self.db().query_row("SELECT name FROM people WHERE id = ?1 AND left_at IS NULL", [person], |r| r.get(0)).optional()?;
        let name = name.ok_or(Error::NotFound)?;
        let id = self.id();
        let (memory, board) = shows(&kind, share);
        self.db().execute(
            "INSERT INTO shares (id, by_person, instance, kind, thing, person, access, created, memory, board) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (instance, kind, thing, person) DO UPDATE SET access = excluded.access, memory = excluded.memory, board = excluded.board",
            params![id, by.person, instance, kind, thing, person, access, now, memory, board],
        )?;
        let id: String = self.db().query_row("SELECT id FROM shares WHERE instance = ?1 AND kind = ?2 AND thing = ?3 AND person = ?4", params![instance, kind, thing, person], |r| r.get(0))?;
        self.audit(now, Some(&by.person), Some(&by.device), &format!("shared a {kind} to {access}"), person);
        let shown = self.share_name(&instance, &kind, &thing);
        let mut made = json!({ "id": id, "kind": kind, "thing": thing, "name": shown, "access": access, "person": { "id": person, "name": name } });
        if kind == "room" {
            made["memory"] = json!(memory);
            made["board"] = json!(board);
        }
        Ok(made)
    }

    /// An invite to a share, for someone not on the server yet. Joining with it makes them a
    /// guest with this share.
    pub fn invite_to_share(&mut self, by: &Session, share: &Value, name: &str, hours: i64, now: i64) -> Result<(Value, String, String), Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("Share things from a computer.".into()));
        }
        let (instance, kind, thing, access) = self.shareable(&by.person, share)?;
        let shown = shows(&kind, share);
        let mut share = json!({ "kind": kind, "thing": thing, "access": access });
        if kind != "vault" {
            share["name"] = json!(self.share_name(&instance, &kind, &thing));
        }
        if kind == "room" {
            (share["memory"], share["board"]) = (json!(shown.0), json!(shown.1));
        }
        let (mut made, code, secret) = self.make_invite(by, name, hours, "{}", Some(&share.to_string()), now)?;
        made["share"] = share;
        Ok((made, code, secret))
    }

    /// What a share is called: a vault by its name, a room, calendar, address book or bookmark
    /// group by the name it has now.
    fn share_name(&self, instance: &str, kind: &str, thing: &str) -> String {
        match kind {
            "room" => room_name(&self.data, instance, thing),
            "calendar" | "contacts" => crate::dav::collection_name(&self.data, instance, kind, thing),
            "bookmarks" => crate::bookmarks::group_name(self.db(), instance, thing),
            _ => None,
        }
        .unwrap_or_else(|| thing.to_string())
    }

    /// Changes what someone may do with a thing this person shared with them: `access`, and for
    /// a room whether they see its `memory` and its `board`. What the change leaves out stays.
    pub fn change_share(&mut self, by: &Session, id: &str, change: &Value, now: i64) -> Result<(), Error> {
        let row: Option<(String, String)> = self.db().query_row("SELECT person, kind FROM shares WHERE id = ?1 AND by_person = ?2", params![id, by.person], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let (person, kind) = row.ok_or(Error::NotFound)?;
        let access = change.get("access").and_then(Value::as_str);
        let shown = [("memory", change.get("memory").and_then(Value::as_bool)), ("board", change.get("board").and_then(Value::as_bool))];
        if access.is_none() && shown.iter().all(|(_, on)| on.is_none()) {
            return Err(Error::BadRequest("Choose read or edit.".into()));
        }
        if kind != "room" && shown.iter().any(|(_, on)| on.is_some()) {
            return Err(Error::BadRequest("Only a room's share can show its memory or its board.".into()));
        }
        if let Some(access) = access {
            access_ok(access)?;
            self.db().execute("UPDATE shares SET access = ?1 WHERE id = ?2", params![access, id])?;
            self.audit(now, Some(&by.person), Some(&by.device), &format!("changed a share to {access}"), &person);
        }
        for (column, on) in shown {
            if let Some(on) = on {
                self.db().execute(&format!("UPDATE shares SET {column} = ?1 WHERE id = ?2"), params![on, id])?;
                self.audit(now, Some(&by.person), Some(&by.device), &format!("{} a room's {column} in a share", if on { "showed" } else { "hid" }), &person);
            }
        }
        Ok(())
    }

    /// Sets the most messages a day the people one of this person's rooms is shared with may
    /// write in it, all of them together, or takes the limit off (None).
    pub fn set_room_limit(&mut self, by: &Session, room: &str, per_day: Option<i64>, now: i64) -> Result<(), Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("Change a room's limit from a computer.".into()));
        }
        let instance = by.instance.clone().ok_or(Error::NotFound)?;
        room_name(&self.data, &instance, room).ok_or(Error::NotFound)?;
        match per_day {
            Some(n) if !(1..=PER_DAY_MAX).contains(&n) => return Err(Error::BadRequest(format!("Choose from 1 to {PER_DAY_MAX} messages a day."))),
            Some(n) => self.db().execute("INSERT INTO room_limits (instance, room, per_day) VALUES (?1, ?2, ?3) ON CONFLICT (instance, room) DO UPDATE SET per_day = excluded.per_day", params![instance, room, n])?,
            None => self.db().execute("DELETE FROM room_limits WHERE instance = ?1 AND room = ?2", params![instance, room])?,
        };
        self.audit(now, Some(&by.person), Some(&by.device), "changed a shared room's limit", &per_day.map_or("none".into(), |n| format!("{n} a day")));
        Ok(())
    }

    /// Lets the Rivets in one of this person's rooms use their tools, calendars, computer and
    /// own memory when someone the room is shared with writes in it (`on`), or keeps those turns
    /// to chat (off, as every room starts).
    pub fn set_room_tools(&mut self, by: &Session, room: &str, on: bool, now: i64) -> Result<(), Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("Change what a shared room's Rivets use from a computer.".into()));
        }
        let instance = by.instance.clone().ok_or(Error::NotFound)?;
        room_name(&self.data, &instance, room).ok_or(Error::NotFound)?;
        if on {
            self.db().execute("INSERT OR IGNORE INTO room_tools (instance, room) VALUES (?1, ?2)", params![instance, room])?;
        } else {
            self.db().execute("DELETE FROM room_tools WHERE instance = ?1 AND room = ?2", params![instance, room])?;
        }
        self.audit(now, Some(&by.person), Some(&by.device), "changed what a shared room's Rivets use for guests", if on { "tools" } else { "chat only" });
        Ok(())
    }

    /// Whether the Rivets use their tools for the people a room is shared with.
    pub(crate) fn room_tools(&self, g: &Grant) -> Result<bool, Error> {
        Ok(self.db().query_row("SELECT 1 FROM room_tools WHERE instance = ?1 AND room = ?2", params![g.instance, g.thing], |_| Ok(())).optional()?.is_some())
    }

    /// Whether someone a room is shared with may write in it now, under the room's limit.
    pub(crate) fn room_send_allowed(&self, g: &Grant, now: i64) -> Result<(), Error> {
        let db = self.db();
        let limit: Option<i64> = db.query_row("SELECT per_day FROM room_limits WHERE instance = ?1 AND room = ?2", params![g.instance, g.thing], |r| r.get(0)).optional()?;
        let Some(limit) = limit else { return Ok(()) };
        let sent: i64 = db.query_row("SELECT count FROM room_sends WHERE instance = ?1 AND room = ?2 AND day = ?3", params![g.instance, g.thing, day(now)], |r| r.get(0)).optional()?.unwrap_or(0);
        if sent >= limit {
            let times = if limit == 1 { "once".to_string() } else { format!("{limit} times") };
            return Err(Error::TooMany(format!("{} lets the people this room is shared with write in it {times} a day, and today's are used. Write again tomorrow.", g.by)));
        }
        Ok(())
    }

    /// Counts a message someone a room is shared with wrote in it, toward today's limit.
    pub(crate) fn room_sent(&self, g: &Grant, now: i64) -> Result<(), Error> {
        let db = self.db();
        db.execute("INSERT INTO room_sends (instance, room, day, count) VALUES (?1, ?2, ?3, 1) ON CONFLICT (instance, room, day) DO UPDATE SET count = count + 1", params![g.instance, g.thing, day(now)])?;
        db.execute("DELETE FROM room_sends WHERE day < ?1", [day(now) - 1])?;
        Ok(())
    }

    /// Ends a share: the person who shared it stops sharing, or the person it was shared with
    /// leaves it. Either way the access ends with the row.
    pub fn end_share(&mut self, by: &Session, id: &str, now: i64) -> Result<(), Error> {
        let row: Option<(String, String)> = self.db().query_row("SELECT by_person, person FROM shares WHERE id = ?1 AND (by_person = ?2 OR person = ?2)", params![id, by.person], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let (sharer, person) = row.ok_or(Error::NotFound)?;
        self.db().execute("DELETE FROM shares WHERE id = ?1", [id])?;
        self.shares_ended.send_replace(());
        if sharer == by.person {
            self.audit(now, Some(&by.person), Some(&by.device), "stopped sharing", &person);
        } else {
            self.audit(now, Some(&by.person), Some(&by.device), "left a share", &sharer);
        }
        Ok(())
    }
}

pub fn routes() -> Router<crate::http::App> {
    Router::new().route("/api/v1/shares", get(list).post(make)).route("/api/v1/shares/{id}", delete(end).patch(change)).route("/api/v1/room-limits/{room}", put(room_limit)).route("/api/v1/room-tools/{room}", put(room_tools))
}

async fn list(State(cloud): State<Shared>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let by = session(&cloud, &headers)?;
    Ok(Json(lock_cloud(&cloud).shares(&by, now())?))
}

/// Shares a thing ("kind", "thing", "access") with someone on the server ("person"), or makes
/// an invite to it ("name", "hours"), whose code and link are in this reply only.
async fn make(State(cloud): State<Shared>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Response, Error> {
    let by = session(&cloud, &headers)?;
    let mut cloud = lock_cloud(&cloud);
    if let Some(person) = body.get("person").and_then(Value::as_str) {
        return Ok((StatusCode::CREATED, Json(cloud.share(&by, &body, person, now())?)).into_response());
    }
    let name = body.get("name").and_then(Value::as_str).unwrap_or_default();
    let (mut made, code, secret) = cloud.invite_to_share(&by, &body, name, body["hours"].as_i64().unwrap_or(0), now())?;
    made["code"] = Value::String(code);
    made["path"] = Value::String(format!("/join#{secret}"));
    Ok((StatusCode::CREATED, [(header::CACHE_CONTROL, "no-store")], Json(made)).into_response())
}

async fn change(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let by = session(&cloud, &headers)?;
    lock_cloud(&cloud).change_share(&by, &id, &body, now())?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sets a shared room's limit: `{"per_day": N}`, or `{"per_day": null}` for none.
async fn room_limit(State(cloud): State<Shared>, headers: HeaderMap, Path(room): Path<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let by = session(&cloud, &headers)?;
    let per_day = match body.get("per_day") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.as_i64().ok_or_else(|| Error::BadRequest(format!("Choose from 1 to {PER_DAY_MAX} messages a day.")))?),
    };
    lock_cloud(&cloud).set_room_limit(&by, &room, per_day, now())?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sets whether a shared room's Rivets use their tools for the people it's shared with:
/// `{"tools": true}` or `{"tools": false}`.
async fn room_tools(State(cloud): State<Shared>, headers: HeaderMap, Path(room): Path<String>, Json(body): Json<Value>) -> Result<StatusCode, Error> {
    let by = session(&cloud, &headers)?;
    let on = body.get("tools").and_then(Value::as_bool).ok_or_else(|| Error::BadRequest("Say whether the Rivets use their tools here: true or false.".into()))?;
    lock_cloud(&cloud).set_room_tools(&by, &room, on, now())?;
    Ok(StatusCode::NO_CONTENT)
}

async fn end(State(cloud): State<Shared>, headers: HeaderMap, Path(id): Path<String>) -> Result<StatusCode, Error> {
    let by = session(&cloud, &headers)?;
    lock_cloud(&cloud).end_share(&by, &id, now())?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use crate::notes::tests::raw;
    use serde_json::{Value, json};

    fn owner(addr: &str, code: &str) -> String {
        let (_, _, owner) = call(addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        bearer(&owner["token"])
    }

    /// Makes an invite to a share of the vault and joins with it as a guest.
    fn guest(addr: &str, by: &str, vault: &str, access: &str, name: &str) -> (String, Value) {
        let (s, _, inv) = call(addr, "POST", "/api/v1/shares", &[("Authorization", by)], Some(json!({ "kind": "vault", "thing": vault, "access": access, "name": name })));
        assert_eq!(s, 201, "{inv}");
        let (_, _, look) = call(addr, "POST", "/api/v1/join/look", &[], Some(json!({ "code": inv["code"] })));
        assert_eq!(look["role"], "guest");
        assert_eq!(look["share"], json!({ "kind": "vault", "thing": vault, "access": access }));
        let (s, _, joined) = call(addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": name, "device": "Phone" })));
        assert_eq!(s, 201, "{joined}");
        let auth = bearer(&joined["token"]);
        let (_, _, shares) = call(addr, "GET", "/api/v1/shares", &[("Authorization", &auth)], None);
        (auth, shares["with_me"][0].clone())
    }

    #[test]
    fn a_guest_reaches_only_the_vault_shared_with_them_and_only_as_allowed() {
        let (addr, code, data) = start_in("shares-guest");
        let aaron = owner(&addr, &code);
        for v in ["Recipes", "Diary"] {
            call(&addr, "POST", "/api/v1/notes", &[("Authorization", &aaron)], Some(json!({ "name": v })));
            assert_eq!(raw(&addr, "PUT", &format!("/api/v1/notes/{v}/file?path=a.md&base=0"), &aaron, b"# A\n").0, 200);
        }
        let (sam, share) = guest(&addr, &aaron, "Recipes", "read", "Sam");
        assert_eq!((share["thing"].as_str(), share["by"].as_str(), share["access"].as_str()), (Some("Recipes"), Some("Aaron"), Some("read")));
        let id = share["id"].as_str().unwrap().to_string();
        let file = |base: i64| format!("/api/v1/shared-notes/{id}/file?path=a.md&base={base}");

        // Sam is a guest with no instance of their own: the vault is listed as shared with them.
        let (_, _, me) = call(&addr, "GET", "/api/v1/me", &[("Authorization", &sam)], None);
        assert_eq!(me["person"]["role"], "guest");
        let (_, _, vaults) = call(&addr, "GET", "/api/v1/notes", &[("Authorization", &sam)], None);
        assert_eq!(vaults["vaults"], json!([]));
        assert_eq!((vaults["shared"][0]["name"].as_str(), vaults["shared"][0]["notes"].as_i64(), vaults["shared"][0]["by"].as_str()), (Some("Recipes"), Some(1), Some("Aaron")));

        // Read: the files and changes, not a change.
        assert_eq!(raw(&addr, "GET", &file(0), &sam, b"").2, b"# A\n");
        let (_, _, ch) = call(&addr, "GET", &format!("/api/v1/shared-notes/{id}/changes?since=0"), &[("Authorization", &sam)], None);
        assert_eq!(ch["files"][0]["path"], "a.md");
        let (s, _, b) = raw(&addr, "PUT", &file(1), &sam, b"# Mine\n");
        assert_eq!(s, 403);
        assert!(String::from_utf8_lossy(&b).contains("Aaron shared this vault with you to read"));
        assert_eq!(raw(&addr, "DELETE", &file(1), &sam, b"").0, 403);

        // Nothing else of Aaron's: not by name, not his Rivets, not another vault, not sharing.
        assert_eq!(raw(&addr, "GET", "/api/v1/notes/Diary/file?path=a.md", &sam, b"").0, 404);
        assert_eq!(raw(&addr, "GET", "/api/v1/notes/Recipes/file?path=a.md", &sam, b"").0, 404);
        assert_eq!(raw(&addr, "GET", "/api/v1/shared-notes/nope/file?path=a.md", &sam, b"").0, 404);
        assert!(matches!(call(&addr, "GET", "/api/v1/riveting", &[("Authorization", &sam)], None).0, 403 | 404));
        let (_, _, marks) = call(&addr, "GET", "/api/v1/bookmarks", &[("Authorization", &sam)], None);
        assert_eq!((&marks["groups"], &marks["shared"]), (&json!([]), &json!([])), "a guest has no bookmarks of their own");
        let (s, _, _) = call(&addr, "POST", "/api/v1/shares", &[("Authorization", &sam)], Some(json!({ "kind": "vault", "thing": "Recipes", "access": "read", "name": "Lee" })));
        assert_eq!(s, 403);
        assert_eq!(call(&addr, "POST", "/api/v1/invites", &[("Authorization", &sam)], Some(json!({ "name": "Lee" }))).0, 403);

        // Another guest can't use Sam's share.
        let (lee, _) = guest(&addr, &aaron, "Diary", "edit", "Lee");
        assert_eq!(raw(&addr, "GET", &file(0), &lee, b"").0, 404);

        // Aaron lets Sam change it: the change lands in Aaron's vault.
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &[("Authorization", &aaron)], Some(json!({ "access": "edit" }))).0, 204);
        assert_eq!(raw(&addr, "PUT", &file(1), &sam, b"# Sam's\n").0, 200);
        assert_eq!(raw(&addr, "GET", "/api/v1/notes/Recipes/file?path=a.md", &aaron, b"").2, b"# Sam's\n");
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/shares/{id}"), &[("Authorization", &sam)], Some(json!({ "access": "read" }))).0, 404, "only the sharer changes access");

        // Sam leaves it, and it's gone at once.
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shares/{id}"), &[("Authorization", &sam)], None).0, 204);
        assert_eq!(raw(&addr, "GET", &file(0), &sam, b"").0, 404);

        // Now Sam is on the server, Aaron shares with them directly, then stops.
        let (_, _, list) = call(&addr, "GET", "/api/v1/shares", &[("Authorization", &aaron)], None);
        let sam_id = list["people"].as_array().unwrap().iter().find(|p| p["name"] == "Sam").unwrap()["id"].as_str().unwrap().to_string();
        let (s, _, made) = call(&addr, "POST", "/api/v1/shares", &[("Authorization", &aaron)], Some(json!({ "kind": "vault", "thing": "Recipes", "access": "read", "person": sam_id })));
        assert_eq!(s, 201, "{made}");
        let again = made["id"].as_str().unwrap();
        assert_eq!(raw(&addr, "GET", &format!("/api/v1/shared-notes/{again}/file?path=a.md"), &sam, b"").0, 200);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/shares/{again}"), &[("Authorization", &aaron)], None).0, 204);
        assert_eq!(raw(&addr, "GET", &format!("/api/v1/shared-notes/{again}/file?path=a.md"), &sam, b"").0, 404);
        let (_, _, vaults) = call(&addr, "GET", "/api/v1/notes", &[("Authorization", &sam)], None);
        assert_eq!(vaults["shared"], json!([]));

        // The log says who shared with whom, never what.
        let (_, _, audit) = call(&addr, "GET", "/api/v1/audit", &[("Authorization", &aaron)], None);
        let lines: Vec<String> = audit["audit"].as_array().unwrap().iter().map(|a| format!("{} {}: {}", a["person"].as_str().unwrap_or("?"), a["action"].as_str().unwrap(), a["detail"].as_str().unwrap())).collect();
        assert!(lines.contains(&"Aaron stopped sharing: Sam".to_string()), "{lines:?}");
        assert!(lines.contains(&"Sam left a share: Aaron".to_string()), "{lines:?}");
        assert!(lines.contains(&"Sam joined as a guest: invited by Aaron".to_string()), "{lines:?}");
        assert!(!lines.iter().any(|l| l.contains("Recipes") || l.contains("Diary")), "{lines:?}");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn only_your_own_vaults_can_be_shared_and_removing_someone_ends_their_shares() {
        let (addr, code, data) = start_in("shares-rules");
        let aaron = owner(&addr, &code);
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &aaron)], Some(json!({ "name": "Recipes" })));
        let share = |by: &str, body: Value| call(&addr, "POST", "/api/v1/shares", &[("Authorization", by)], Some(body)).0;
        assert_eq!(share(&aaron, json!({ "kind": "vault", "thing": "Nope", "access": "read", "name": "x" })), 404);
        assert_eq!(share(&aaron, json!({ "kind": "wallpaper", "thing": "Recipes", "access": "read", "name": "x" })), 400);
        assert_eq!(share(&aaron, json!({ "kind": "calendar", "thing": "Recipes", "access": "read", "name": "x" })), 404);
        assert_eq!(share(&aaron, json!({ "kind": "bookmarks", "thing": "Recipes", "access": "read", "name": "x" })), 404);
        assert_eq!(share(&aaron, json!({ "kind": "room", "thing": "Recipes", "access": "read", "name": "x" })), 404);
        assert_eq!(share(&aaron, json!({ "kind": "vault", "thing": "Recipes", "access": "own", "name": "x" })), 400);

        // A teammate can share their own vault, and only theirs.
        let (_, _, inv) = call(&addr, "POST", "/api/v1/invites", &[("Authorization", &aaron)], Some(json!({ "name": "Kim", "limits": {} })));
        let (_, _, kim) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": inv["code"], "name": "Kim", "device": "Desk" })));
        let kim = bearer(&kim["token"]);
        assert_eq!(share(&kim, json!({ "kind": "vault", "thing": "Recipes", "access": "read", "name": "x" })), 404);
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &kim)], Some(json!({ "name": "Garden" })));
        let (sam, got) = guest(&addr, &kim, "Garden", "edit", "Sam");
        assert_eq!(got["by"], "Kim");
        let id = got["id"].as_str().unwrap().to_string();
        assert_eq!(raw(&addr, "PUT", &format!("/api/v1/shared-notes/{id}/file?path=b.md&base=0"), &sam, b"seeds").0, 200);
        assert_eq!(raw(&addr, "GET", &format!("/api/v1/shared-notes/{id}/file?path=b.md"), &aaron, b"").0, 404, "the owner can't reach a teammate's vault");

        // An invite to a share is cancelled by the one who made it.
        let (_, _, inv) = call(&addr, "POST", "/api/v1/shares", &[("Authorization", &kim)], Some(json!({ "kind": "vault", "thing": "Garden", "access": "read", "name": "Lee" })));
        let (_, _, list) = call(&addr, "GET", "/api/v1/shares", &[("Authorization", &kim)], None);
        assert_eq!(list["invites"][0]["share"]["thing"], "Garden");
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/invites/{}", inv["id"].as_str().unwrap()), &[("Authorization", &sam)], None).0, 404);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/invites/{}", inv["id"].as_str().unwrap()), &[("Authorization", &kim)], None).0, 204);

        // Removing Kim ends what Kim shared.
        let (_, _, people) = call(&addr, "GET", "/api/v1/people", &[("Authorization", &aaron)], None);
        let kim_id = people["people"].as_array().unwrap().iter().find(|p| p["name"] == "Kim").unwrap()["id"].as_str().unwrap().to_string();
        assert!(people["people"].as_array().unwrap().iter().any(|p| p["name"] == "Sam" && p["role"] == "guest"));
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/people/{kim_id}"), &[("Authorization", &aaron)], None).0, 204);
        assert_eq!(raw(&addr, "GET", &format!("/api/v1/shared-notes/{id}/file?path=b.md"), &sam, b"").0, 404);

        // A guest has no role or limits to change, and removing one leaves nothing to keep.
        let sam_id = people["people"].as_array().unwrap().iter().find(|p| p["name"] == "Sam").unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "PATCH", &format!("/api/v1/people/{sam_id}"), &[("Authorization", &aaron)], Some(json!({ "role": "admin" }))).0, 403);
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/people/{sam_id}"), &[("Authorization", &aaron)], None).0, 204);
        let (_, _, people) = call(&addr, "GET", "/api/v1/people", &[("Authorization", &aaron)], None);
        assert!(!people["people"].as_array().unwrap().iter().any(|p| p["name"] == "Sam"));
        assert_eq!(call(&addr, "GET", "/api/v1/me", &[("Authorization", &sam)], None).0, 401);
        let _ = std::fs::remove_dir_all(&data);
    }
}
