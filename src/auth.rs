//! Who may use the server: the owner's setup code, pairing new devices, and device tokens.
//!
//! There are no passwords. On first start the server prints a setup code to its log; whoever
//! enters it becomes the owner, and that browser or computer becomes their first device. Every
//! other device pairs with a short code, or a link, made on a device that's already paired. A
//! device keeps a random token; the server keeps only its SHA-256 digest.
//!
//! Wrong codes lock out the address they came from for a while, and a typed code that's short
//! enough to guess (pairing, invites, a six-digit setup code) locks for everyone once a crowd of
//! addresses has tried too many. A secret too long to guess (a link's, a long setup code, an app
//! password) never meets that ceiling, so no stranger can keep the right one from working.

use crate::store;
use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::path::PathBuf;

/// How long a setup code is good for, in seconds.
pub const SETUP_LIFE: i64 = 30 * 60;
/// How long a pairing code or link is good for, in seconds.
pub const PAIRING_LIFE: i64 = 2 * 60;
/// How long a pairing code made from the server's shell is good for: long enough to walk to a
/// browser.
pub const RECOVERY_LIFE: i64 = 10 * 60;
/// Wrong codes in a row before codes are refused for a while.
const MISSES: u32 = 5;
const LOCKOUT: i64 = 15 * 60;
/// Wrong codes of one kind from every address together, within LOCKOUT, that lock that kind of
/// code for everyone: a backstop against guesses spread over many addresses, set high so one
/// stranger can't reach it.
const CEILING: u32 = 100;
/// Addresses with wrong codes kept before the ones whose misses have run out are dropped.
const CLIENTS: usize = 4096;
/// How stale "last seen" and "last used" may be, in seconds. They're written at most this
/// often, so a device's requests read the database without each one writing to it.
pub(crate) const SEEN_EVERY: i64 = 60;
/// The longest name a person or device may have, in characters.
const NAME_MAX: usize = 60;
/// The fewest letters and digits a setup token of the owner's own may have.
pub const SETUP_TOKEN_MIN: usize = 20;

/// How the owner's setup code is made: 24 letters (the default), six digits as before
/// (BURROW_BUBBLE_SHORT_SETUP_CODE=1), or the owner's own token (BURROW_BUBBLE_SETUP_TOKEN),
/// which never expires.
#[derive(Clone, Debug, PartialEq)]
pub enum SetupCode {
    Long,
    Short,
    Given(String),
}

impl SetupCode {
    /// From the two settings: a token wins, then the short code, else the long one.
    pub fn from_settings(token: Option<&str>, short: Option<&str>) -> Result<SetupCode, String> {
        if let Some(token) = token.map(str::trim).filter(|t| !t.is_empty()) {
            if plain_code(token).len() < SETUP_TOKEN_MIN {
                return Err(format!("BURROW_BUBBLE_SETUP_TOKEN needs at least {SETUP_TOKEN_MIN} letters and digits."));
            }
            return Ok(SetupCode::Given(token.to_string()));
        }
        Ok(if short.map(str::trim).is_some_and(|s| s == "1") { SetupCode::Short } else { SetupCode::Long })
    }
}

#[derive(Debug, PartialEq)]
pub enum Error {
    BadRequest(String),
    /// No token, or one the server doesn't know.
    Unauthorized,
    Forbidden(String),
    /// Also what another person's things answer, so their ids can't be probed.
    NotFound,
    Conflict(String),
    TooMany(String),
    Internal(String),
}

impl From<rusqlite::Error> for Error {
    fn from(e: rusqlite::Error) -> Self {
        Error::Internal(e.to_string())
    }
}

/// What a device may do. A computer has the person's full rights; a phone reads and writes the
/// person's things but can't pair devices or change the server.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scope {
    Full,
    Phone,
}

impl Scope {
    fn as_str(self) -> &'static str {
        match self {
            Scope::Full => "full",
            Scope::Phone => "phone",
        }
    }
    fn parse(s: &str) -> Scope {
        if s == "full" { Scope::Full } else { Scope::Phone }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Computer,
    Phone,
}

impl Kind {
    pub fn parse(s: &str) -> Option<Kind> {
        match s {
            "computer" => Some(Kind::Computer),
            "phone" => Some(Kind::Phone),
            _ => None,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Kind::Computer => "computer",
            Kind::Phone => "phone",
        }
    }
    fn scope(self) -> Scope {
        match self {
            Kind::Computer => Scope::Full,
            Kind::Phone => Scope::Phone,
        }
    }
}

/// The device a request came from, and whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub person: String,
    pub person_name: String,
    pub role: String,
    pub instance: Option<String>,
    pub device: String,
    pub device_name: String,
    pub scope: Scope,
}

impl Session {
    pub fn to_json(&self) -> Value {
        json!({
            "person": { "id": self.person, "name": self.person_name, "role": self.role },
            "device": { "id": self.device, "name": self.device_name, "scope": self.scope.as_str() },
        })
    }
}

/// A device that has just joined: the token is shown to it once and never again.
#[derive(Debug)]
pub struct Joined {
    pub token: String,
    pub session: Session,
}

/// A pairing a paired device made for a new one.
#[derive(Debug)]
pub struct Pairing {
    pub code: String,
    pub secret: String,
    pub expires: i64,
}

#[derive(Default)]
pub(crate) struct Misses {
    count: u32,
    since: i64,
    locked_until: i64,
}

impl Misses {
    pub(crate) fn check(&mut self, now: i64) -> Result<(), Error> {
        match self.wait(now) {
            Some(minutes) => Err(Error::TooMany(format!("Too many wrong codes. Try again in {minutes} minutes."))),
            None => Ok(()),
        }
    }
    /// The minutes left while locked. A lock that has ended starts the count over.
    fn wait(&mut self, now: i64) -> Option<i64> {
        if now < self.locked_until {
            return Some((self.locked_until - now + 59) / 60);
        }
        if self.locked_until != 0 {
            *self = Misses::default();
        }
        None
    }
    /// Counts a wrong code, and says whether it locked. Misses spread over longer than a
    /// lockout start over, so a few typos a week never add up to one.
    pub(crate) fn miss(&mut self, now: i64, limit: u32) -> bool {
        if self.count > 0 && now - self.since >= LOCKOUT {
            *self = Misses::default();
        }
        if self.count == 0 {
            self.since = now;
        }
        self.count += 1;
        if self.count >= limit && self.locked_until <= now {
            self.locked_until = now + LOCKOUT;
            return true;
        }
        false
    }
    fn spent(&self, now: i64) -> bool {
        now >= self.locked_until && now - self.since >= LOCKOUT
    }
}

/// What a wrong code locked, for the audit log.
#[derive(Debug, PartialEq)]
pub(crate) enum Locked {
    /// The address it came from.
    Client,
    /// Everyone, at the server-wide ceiling.
    All,
}

/// Wrong codes of one kind (setup, pairing or invites), counted per client address, so a
/// stranger at the pairing screen locks out only their own address, and across the server as a
/// backstop.
#[derive(Default)]
pub(crate) struct Lockout {
    clients: std::collections::HashMap<String, Misses>,
    all: Misses,
}

impl Lockout {
    pub(crate) fn check(&mut self, client: &str, now: i64) -> Result<(), Error> {
        if let Some(minutes) = self.all.wait(now) {
            return Err(Error::TooMany(format!("Too many wrong codes have been tried on this server. Try again in {minutes} minutes.")));
        }
        self.check_address(client, now)
    }
    /// The lock on one address only, for a secret too long to guess, which the ceiling never holds back.
    pub(crate) fn check_address(&mut self, client: &str, now: i64) -> Result<(), Error> {
        self.clients.get_mut(client).map_or(Ok(()), |m| m.check(now))
    }
    pub(crate) fn miss(&mut self, client: &str, now: i64) -> Option<Locked> {
        let one = self.miss_address(client, now);
        if self.all.miss(now, CEILING) { Some(Locked::All) } else { one }
    }
    /// A wrong secret too long to guess: it counts against its address, never toward the ceiling.
    pub(crate) fn miss_address(&mut self, client: &str, now: i64) -> Option<Locked> {
        if self.clients.len() >= CLIENTS {
            self.clients.retain(|_, m| !m.spent(now));
        }
        self.clients.entry(client.to_string()).or_default().miss(now, MISSES).then_some(Locked::Client)
    }
    /// The right code: that address starts over. The server-wide count stays.
    pub(crate) fn clear(&mut self, client: &str) {
        self.clients.remove(client);
    }
}

pub struct Cloud {
    pub data: PathBuf,
    db: Connection,
    random: SystemRandom,
    /// The setup code and when it stops working, while the server has no owner. Kept only in
    /// memory: a restart prints a new one.
    setup: Option<(String, i64)>,
    setup_how: SetupCode,
    setup_misses: Lockout,
    pair_misses: Lockout,
    /// Wrong invite codes, which lock invites the way wrong pairing codes lock pairing.
    pub(crate) invite_misses: Lockout,
    /// How many proxies stand in front of the server (BURROW_BUBBLE_TRUSTED_PROXIES), so the
    /// client's address is read from X-Forwarded-For. With none, the header is ignored.
    pub proxies: usize,
    /// Wrong app passwords, per client address, so a stranger who knows a person's name can't
    /// lock out their calendar and contacts apps.
    password_misses: Lockout,
    /// Told whenever shares end, so event streams through a share can close at once.
    pub(crate) shares_ended: tokio::sync::watch::Sender<()>,
    /// Told each time a file in a vault changes: the instance, the vault and its new version.
    /// The notes' event stream passes it on to the devices that can see that vault.
    pub(crate) notes_changed: tokio::sync::broadcast::Sender<(String, String, i64)>,
    /// Requests to notes shared by link this minute, which are limited per address.
    pub(crate) link_hits: crate::note_links::Hits,
}

impl Cloud {
    pub fn open(data: PathBuf, now: i64) -> Result<Cloud, String> {
        let db = store::open(&data, now)?;
        let mut cloud = Cloud {
            data,
            db,
            random: SystemRandom::new(),
            setup: None,
            setup_how: SetupCode::Long,
            setup_misses: Lockout::default(),
            pair_misses: Lockout::default(),
            invite_misses: Lockout::default(),
            proxies: 0,
            password_misses: Default::default(),
            shares_ended: tokio::sync::watch::Sender::new(()),
            notes_changed: tokio::sync::broadcast::channel(256).0,
            link_hits: Default::default(),
        };
        if !cloud.has_owner().map_err(|e| format!("{e:?}"))? {
            cloud.new_setup_code(now, false);
        }
        Ok(cloud)
    }

    pub fn has_owner(&self) -> Result<bool, Error> {
        Ok(self.db.query_row("SELECT count(*) FROM people WHERE role = 'owner'", [], |r| r.get::<_, i64>(0))? > 0)
    }

    /// The setup code to print, while there is no owner.
    pub fn setup_code(&self) -> Option<&str> {
        self.setup.as_ref().map(|(c, _)| c.as_str())
    }

    /// Chooses how the setup code is made, from the server's settings, with a new code made
    /// that way while there's no owner.
    pub fn choose_setup(&mut self, how: SetupCode, now: i64) -> Result<(), Error> {
        self.setup_how = how;
        if !self.has_owner()? {
            self.new_setup_code(now, false);
        }
        Ok(())
    }

    /// A new setup code. The server prints the first one once it's listening.
    fn new_setup_code(&mut self, now: i64, announce: bool) {
        self.setup = Some(match &self.setup_how {
            SetupCode::Long => (self.letters(24), now + SETUP_LIFE),
            SetupCode::Short => {
                let n = self.number(1_000_000);
                (format!("{:03}-{:03}", n / 1000, n % 1000), now + SETUP_LIFE)
            }
            SetupCode::Given(token) => (token.clone(), i64::MAX),
        });
        if announce {
            self.announce_setup();
        }
    }

    /// Prints the setup code to the log, which is where the owner finds it. A token of the
    /// owner's own isn't printed: they have it.
    pub fn announce_setup(&self) {
        match (&self.setup_how, self.setup_code()) {
            (_, None) => {}
            (SetupCode::Given(_), Some(_)) => eprintln!("Burrow Bubble is ready to set up. Open this server's address and enter your BURROW_BUBBLE_SETUP_TOKEN to become its owner."),
            (_, Some(code)) => eprintln!("Burrow Bubble is ready to set up. Open this server's address and paste {code} to become its owner. The code works for 30 minutes."),
        }
    }

    /// Makes the owner, their instance and their first device, from the code in the log.
    pub fn set_up(&mut self, code: &str, person_name: &str, device_name: &str, client: &str, now: i64) -> Result<Joined, Error> {
        if self.has_owner()? {
            return Err(Error::Conflict("This server already has an owner. Pair this device from one of theirs.".into()));
        }
        // Only a six-digit code can be guessed, so only it is held back by the ceiling.
        let short = self.setup_how == SetupCode::Short;
        if short {
            self.setup_misses.check(client, now)?
        } else {
            self.setup_misses.check_address(client, now)?
        }
        let (want, until) = self.setup.clone().ok_or_else(|| Error::Internal("no setup code".into()))?;
        if now >= until {
            self.new_setup_code(now, true);
            return Err(Error::Forbidden("That setup code has expired. There's a new one in the server's log.".into()));
        }
        if hash(&plain_code(code)) != hash(&plain_code(&want)) {
            let locked = if short { self.setup_misses.miss(client, now) } else { self.setup_misses.miss_address(client, now) };
            self.audit_lockout(locked, "setup", client, now);
            return Err(Error::Forbidden("That isn't the setup code. Check the server's log for the current one.".into()));
        }
        let person_name = clean_name(person_name, "Your name")?;
        let device_name = clean_name(device_name, "The device's name")?;
        let (person, instance, device, token) = (self.id(), self.id(), self.id(), self.token());
        store::make_private_dir(&store::instance_dir(&self.data, &instance)).map_err(Error::Internal)?;
        // The owner and their first device are made together, so a failed write leaves the
        // server with no owner and the same setup code still working.
        let tx = self.db.transaction()?;
        tx.execute("INSERT INTO people (id, name, role, instance, created) VALUES (?1, ?2, 'owner', ?3, ?4)", params![person, person_name, instance, now])?;
        insert_device(&tx, &device, &token, &person, &device_name, Kind::Computer, now)?;
        tx.commit()?;
        self.setup = None;
        self.audit(now, Some(&person), Some(&device), "set up", "");
        Ok(Joined { session: self.session(&token, now)?, token })
    }

    /// Checks a device's token and notes that it was seen, to the minute.
    pub fn session(&self, token: &str, now: i64) -> Result<Session, Error> {
        let session = self
            .db
            .query_row(
                "SELECT p.id, p.name, p.role, p.instance, d.id, d.name, d.scope
                 FROM devices d JOIN people p ON p.id = d.person WHERE d.token = ?1",
                [hash(token)],
                |r| Ok(Session { person: r.get(0)?, person_name: r.get(1)?, role: r.get(2)?, instance: r.get(3)?, device: r.get(4)?, device_name: r.get(5)?, scope: Scope::parse(&r.get::<_, String>(6)?) }),
            )
            .optional()?
            .ok_or(Error::Unauthorized)?;
        self.db.execute("UPDATE devices SET last_seen = ?1 WHERE id = ?2 AND last_seen <= ?3", params![now, session.device, now - SEEN_EVERY])?;
        Ok(session)
    }

    /// A code and a link a new device can pair with, for the next two minutes.
    pub fn start_pairing(&mut self, by: &Session, kind: Kind, now: i64) -> Result<Pairing, Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("A phone can't pair other devices. Pair from a computer.".into()));
        }
        let pairing = self.make_pairing(&by.person, Some(&by.device), kind, now, PAIRING_LIFE)?;
        self.audit(now, Some(&by.person), Some(&by.device), "started pairing", kind.as_str());
        Ok(pairing)
    }

    /// A code that pairs a new computer for the owner, made from the server's shell for an owner
    /// who can't reach a paired computer. Their other devices stay as they are.
    pub fn owner_pairing(&mut self, now: i64) -> Result<Pairing, Error> {
        let owner: Option<String> = self.db.query_row("SELECT id FROM people WHERE role = 'owner'", [], |r| r.get(0)).optional()?;
        let Some(owner) = owner else {
            return Err(Error::Conflict("This server has no owner yet. Start it and enter the setup code from its log.".into()));
        };
        let pairing = self.make_pairing(&owner, None, Kind::Computer, now, RECOVERY_LIFE)?;
        self.audit(now, Some(&owner), None, "started pairing from the server's shell", Kind::Computer.as_str());
        Ok(pairing)
    }

    fn make_pairing(&mut self, person: &str, device: Option<&str>, kind: Kind, now: i64, life: i64) -> Result<Pairing, Error> {
        self.db.execute("DELETE FROM pairings WHERE expires <= ?1", [now])?;
        let expires = now + life;
        let code = loop {
            let n = self.number(1_000_000);
            let code = format!("{n:06}");
            let taken: i64 = self.db.query_row("SELECT count(*) FROM pairings WHERE code = ?1", [hash(&code)], |r| r.get(0))?;
            if taken == 0 {
                break code;
            }
        };
        let secret = self.token();
        self.db.execute("INSERT INTO pairings (id, person, device, secret, code, kind, expires) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)", params![self.id(), person, device, hash(&secret), hash(&code), kind.as_str(), expires])?;
        Ok(Pairing { code, secret, expires })
    }

    /// Pairs a new device with a code or the secret from a pairing link. Either works once. A
    /// link's secret is too long to guess, so it's looked up before any lock: wrong codes from
    /// a crowd of addresses can't keep a link from working.
    pub fn pair(&mut self, code_or_secret: &str, device_name: &str, client: &str, now: i64) -> Result<Joined, Error> {
        let given = code_or_secret.trim();
        let link = given.len() == 64;
        if !link {
            self.pair_misses.check(client, now)?;
        }
        let found: Option<(String, String, String)> = if link {
            self.db.query_row("SELECT id, person, kind FROM pairings WHERE secret = ?1 AND expires > ?2", params![hash(given), now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?
        } else {
            self.db.query_row("SELECT id, person, kind FROM pairings WHERE code = ?1 AND expires > ?2", params![hash(&digits(given)), now], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).optional()?
        };
        let Some((pairing, person, kind)) = found else {
            let locked = if link { self.pair_misses.miss_address(client, now) } else { self.pair_misses.miss(client, now) };
            self.audit_lockout(locked, "pairing", client, now);
            return Err(Error::Forbidden("That code doesn't match a pairing, or it has expired. Make a new one on a paired device.".into()));
        };
        let device_name = clean_name(device_name, "The device's name")?;
        self.has_device_room(&person)?;
        let (device, token) = (self.id(), self.token());
        // The pairing is used up in the same step that makes the device.
        let tx = self.db.transaction()?;
        tx.execute("DELETE FROM pairings WHERE id = ?1", [&pairing])?;
        insert_device(&tx, &device, &token, &person, &device_name, Kind::parse(&kind).unwrap_or(Kind::Phone), now)?;
        tx.commit()?;
        self.pair_misses.clear(client);
        self.audit(now, Some(&person), Some(&device), "paired", &kind);
        Ok(Joined { session: self.session(&token, now)?, token })
    }

    /// The person's devices, newest first.
    pub fn devices(&self, by: &Session) -> Result<Value, Error> {
        let mut stmt = self.db.prepare("SELECT id, name, kind, scope, created, last_seen, EXISTS (SELECT 1 FROM push WHERE push.device = devices.id) FROM devices WHERE person = ?1 ORDER BY created DESC, id")?;
        let rows = stmt.query_map([&by.person], |r| {
            let id: String = r.get(0)?;
            Ok(json!({
                "id": id,
                "name": r.get::<_, String>(1)?,
                "kind": r.get::<_, String>(2)?,
                "scope": r.get::<_, String>(3)?,
                "created": r.get::<_, i64>(4)?,
                "last_seen": r.get::<_, i64>(5)?,
                "this_device": id == by.device,
                "push": r.get::<_, bool>(6)?,
            }))
        })?;
        Ok(Value::Array(rows.collect::<Result<_, _>>()?))
    }

    /// Sends this device's notifications to its browser's push subscription, replacing any it had.
    pub fn subscribe(&mut self, by: &Session, sub: &crate::push::Subscription, now: i64) -> Result<(), Error> {
        self.db.execute(
            "INSERT INTO push (device, endpoint, p256dh, auth, origin, created) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT (device) DO UPDATE SET endpoint = excluded.endpoint, p256dh = excluded.p256dh, auth = excluded.auth, origin = excluded.origin, created = excluded.created",
            params![by.device, sub.endpoint, sub.p256dh, sub.auth, sub.origin, now],
        )?;
        self.audit(now, Some(&by.person), Some(&by.device), "turned on notifications", &by.device);
        Ok(())
    }

    /// Stops a device's notifications. A phone may stop only its own.
    pub fn unsubscribe(&mut self, by: &Session, device: &str, now: i64) -> Result<(), Error> {
        if by.scope != Scope::Full && device != by.device {
            return Err(Error::Forbidden("A phone can turn off only its own notifications.".into()));
        }
        let mine: bool = self.db.query_row("SELECT EXISTS (SELECT 1 FROM devices WHERE id = ?1 AND person = ?2)", params![device, by.person], |r| r.get(0))?;
        if !mine {
            return Err(Error::NotFound);
        }
        self.db.execute("DELETE FROM push WHERE device = ?1", [device])?;
        self.audit(now, Some(&by.person), Some(&by.device), "turned off notifications", device);
        Ok(())
    }

    /// Whether this device gets notifications.
    pub fn subscribed(&self, by: &Session) -> Result<bool, Error> {
        Ok(self.db.query_row("SELECT EXISTS (SELECT 1 FROM push WHERE device = ?1)", [&by.device], |r| r.get(0))?)
    }

    /// Whether this device's notifications tell it about late cards. None when it gets none.
    pub fn late_notes(&self, by: &Session) -> Result<Option<bool>, Error> {
        Ok(self.db.query_row("SELECT late FROM push WHERE device = ?1", [&by.device], |r| r.get(0)).optional()?)
    }

    /// Turns this device's notifications about late cards on or off. NotFound when it gets no
    /// notifications at all.
    pub fn set_late_notes(&mut self, by: &Session, on: bool, now: i64) -> Result<(), Error> {
        if self.db.execute("UPDATE push SET late = ?2 WHERE device = ?1", params![by.device, on])? == 0 {
            return Err(Error::NotFound);
        }
        self.audit(now, Some(&by.person), Some(&by.device), if on { "turned on late card notifications" } else { "turned off late card notifications" }, &by.device);
        Ok(())
    }

    /// Every subscription of a person's devices, with the device each belongs to and whether it
    /// takes notifications about late cards.
    pub fn subscriptions(&self, person: &str) -> Result<Vec<(String, crate::push::Subscription, bool)>, Error> {
        let mut stmt = self.db.prepare("SELECT push.device, endpoint, p256dh, auth, origin, late FROM push JOIN devices ON devices.id = push.device WHERE devices.person = ?1")?;
        let rows = stmt.query_map([person], |r| Ok((r.get(0)?, crate::push::Subscription { endpoint: r.get(1)?, p256dh: r.get(2)?, auth: r.get(3)?, origin: r.get(4)? }, r.get(5)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Drops a subscription the push service says is gone.
    pub fn drop_subscription(&self, device: &str, endpoint: &str) -> Result<(), Error> {
        self.db.execute("DELETE FROM push WHERE device = ?1 AND endpoint = ?2", [device, endpoint])?;
        Ok(())
    }

    /// Forgets a device: its token stops working at once. A phone may forget only itself, and
    /// no one may forget their last computer, which would leave no device that can pair another.
    pub fn forget(&mut self, by: &Session, device: &str, now: i64) -> Result<(), Error> {
        if by.scope != Scope::Full && device != by.device {
            return Err(Error::Forbidden("A phone can forget only itself. Forget other devices from a computer.".into()));
        }
        let tx = self.db.transaction()?;
        let scope: Option<String> = tx.query_row("SELECT scope FROM devices WHERE id = ?1 AND person = ?2", params![device, by.person], |r| r.get(0)).optional()?;
        let Some(scope) = scope else {
            return Err(Error::NotFound);
        };
        let computers: i64 = tx.query_row("SELECT count(*) FROM devices WHERE person = ?1 AND scope = 'full'", [&by.person], |r| r.get(0))?;
        if Scope::parse(&scope) == Scope::Full && computers <= 1 {
            return Err(Error::Forbidden("This is your last computer, and only a computer can pair new devices. Pair another computer first, then forget this one.".into()));
        }
        tx.execute("DELETE FROM devices WHERE id = ?1 AND person = ?2", params![device, by.person])?;
        tx.commit()?;
        self.audit(now, Some(&by.person), Some(&by.device), "forgot a device", device);
        Ok(())
    }

    /// Gives one of the person's devices a new name. Only a computer may.
    pub fn rename(&mut self, by: &Session, device: &str, name: &str, now: i64) -> Result<(), Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("A phone can't rename devices. Rename them from a computer.".into()));
        }
        let name = clean_name(name, "The device's name")?;
        let old: Option<String> = self.db.query_row("SELECT name FROM devices WHERE id = ?1 AND person = ?2", params![device, by.person], |r| r.get(0)).optional()?;
        let Some(old) = old else {
            return Err(Error::NotFound);
        };
        self.db.execute("UPDATE devices SET name = ?1 WHERE id = ?2 AND person = ?3", params![name, device, by.person])?;
        self.audit(now, Some(&by.person), Some(&by.device), "renamed a device", &format!("{device}: {old} to {name}"));
        Ok(())
    }

    /// Changes what kind of device one of the person's devices is. Only a computer may, and only
    /// toward less access: a computer can become a phone, whose token then has a phone's scope,
    /// but a phone can't become a computer in place, since that would widen what its token can do.
    pub fn set_kind(&mut self, by: &Session, device: &str, kind: Kind, now: i64) -> Result<(), Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("A phone can't change devices. Change them from a computer.".into()));
        }
        let tx = self.db.transaction()?;
        let current: Option<String> = tx.query_row("SELECT kind FROM devices WHERE id = ?1 AND person = ?2", params![device, by.person], |r| r.get(0)).optional()?;
        let Some(current) = current.and_then(|k| Kind::parse(&k)) else {
            return Err(Error::NotFound);
        };
        if current == kind {
            return Ok(());
        }
        if kind == Kind::Computer {
            return Err(Error::Forbidden("A phone can't become a computer, since that would give it more access. Pair it again as a computer, then forget the phone.".into()));
        }
        let computers: i64 = tx.query_row("SELECT count(*) FROM devices WHERE person = ?1 AND scope = 'full'", [&by.person], |r| r.get(0))?;
        if computers <= 1 {
            return Err(Error::Forbidden("This is your last computer, and only a computer can pair new devices. Pair another computer first, then make this one a phone.".into()));
        }
        tx.execute("UPDATE devices SET kind = ?1, scope = ?2 WHERE id = ?3 AND person = ?4", params![kind.as_str(), kind.scope().as_str(), device, by.person])?;
        // A phone can't make pairings, so any the device made as a computer stop working too.
        tx.execute("DELETE FROM pairings WHERE device = ?1", [device])?;
        tx.commit()?;
        self.audit(now, Some(&by.person), Some(&by.device), "made a device a phone", device);
        Ok(())
    }

    /// Makes an app password for a calendar or contacts app, shown once: 24 random letters in
    /// groups of four, easy to type on a phone. Only a computer may make one, as only a computer
    /// may pair a device.
    pub fn make_app_password(&mut self, by: &Session, name: &str, now: i64) -> Result<(Value, String), Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("A phone can't make app passwords. Make them from a computer.".into()));
        }
        let name = clean_name(name, "The app's name")?;
        let password = self.letters(24);
        let id = self.id();
        self.db.execute("INSERT INTO app_passwords (id, person, name, digest, created) VALUES (?1, ?2, ?3, ?4, ?5)", params![id, by.person, name, hash(&password), now])?;
        self.audit(now, Some(&by.person), Some(&by.device), "made an app password", &name);
        Ok((json!({ "id": id, "name": name, "created": now, "last_used": 0 }), password))
    }

    /// The person's app passwords, newest first, without the passwords.
    pub fn app_passwords(&self, by: &Session) -> Result<Value, Error> {
        let mut stmt = self.db.prepare("SELECT id, name, created, last_used FROM app_passwords WHERE person = ?1 ORDER BY created DESC, id")?;
        let rows = stmt.query_map([&by.person], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "created": r.get::<_, i64>(2)?, "last_used": r.get::<_, i64>(3)? })))?;
        Ok(Value::Array(rows.collect::<Result<_, _>>()?))
    }

    /// Revokes an app password: the app using it is signed out at once.
    pub fn revoke_app_password(&mut self, by: &Session, id: &str, now: i64) -> Result<(), Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("A phone can't revoke app passwords. Revoke them from a computer.".into()));
        }
        if self.db.execute("DELETE FROM app_passwords WHERE id = ?1 AND person = ?2", params![id, by.person])? == 0 {
            return Err(Error::NotFound);
        }
        self.audit(now, Some(&by.person), Some(&by.device), "revoked an app password", id);
        Ok(())
    }

    /// The name and instance of the person a user name and app password sign in as, for /dav
    /// only. The user name is the person's name, in any case. An app password is too long to
    /// guess, so the right one always works; wrong ones lock out the address they came from.
    pub fn app_password_login(&mut self, user: &str, password: &str, client: &str, now: i64) -> Result<(String, String, Option<String>), Error> {
        let key = user.trim().to_lowercase();
        let found: Option<(String, Option<String>, String, String)> = self.db.query_row("SELECT a.id, p.instance, p.name, p.id FROM app_passwords a JOIN people p ON p.id = a.person WHERE a.digest = ?1", [hash(password.trim())], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
        if let Some((id, instance, name, person)) = found
            && name.to_lowercase() == key
        {
            self.password_misses.clear(client);
            self.db.execute("UPDATE app_passwords SET last_used = ?1 WHERE id = ?2 AND last_used <= ?3", params![now, id, now - SEEN_EVERY])?;
            return Ok((person, name, instance));
        }
        self.password_misses.check_address(client, now)?;
        if self.password_misses.miss_address(client, now).is_some() {
            self.audit(now, None, None, &format!("locked app passwords for an address after {MISSES} wrong ones"), client);
        }
        Err(Error::Unauthorized)
    }

    /// Makes a link that opens the person's start page read only, for a browser that isn't paired
    /// (a work computer's home page). The link is shown once. Only a computer may make one.
    pub fn make_start_link(&mut self, by: &Session, name: &str, now: i64) -> Result<(Value, String), Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("A phone can't make start page links. Make them from a computer.".into()));
        }
        let name = clean_name(name, "The link's name")?;
        let (id, secret) = (self.id(), self.token());
        self.db.execute("INSERT INTO start_links (id, person, name, digest, created) VALUES (?1, ?2, ?3, ?4, ?5)", params![id, by.person, name, hash(&secret), now])?;
        self.audit(now, Some(&by.person), Some(&by.device), "made a start page link", &name);
        Ok((json!({ "id": id, "name": name, "created": now, "last_used": 0 }), secret))
    }

    /// The person's start page links, newest first, without their secrets.
    pub fn start_links(&self, by: &Session) -> Result<Value, Error> {
        let mut stmt = self.db.prepare("SELECT id, name, created, last_used FROM start_links WHERE person = ?1 ORDER BY created DESC, id")?;
        let rows = stmt.query_map([&by.person], |r| Ok(json!({ "id": r.get::<_, String>(0)?, "name": r.get::<_, String>(1)?, "created": r.get::<_, i64>(2)?, "last_used": r.get::<_, i64>(3)? })))?;
        Ok(Value::Array(rows.collect::<Result<_, _>>()?))
    }

    /// Revokes a start page link: it stops opening the page at once.
    pub fn revoke_start_link(&mut self, by: &Session, id: &str, now: i64) -> Result<(), Error> {
        if by.scope != Scope::Full {
            return Err(Error::Forbidden("A phone can't revoke start page links. Revoke them from a computer.".into()));
        }
        if self.db.execute("DELETE FROM start_links WHERE id = ?1 AND person = ?2", params![id, by.person])? == 0 {
            return Err(Error::NotFound);
        }
        self.audit(now, Some(&by.person), Some(&by.device), "revoked a start page link", id);
        Ok(())
    }

    /// The instance a start page link opens.
    pub fn start_link_instance(&self, secret: &str, now: i64) -> Result<String, Error> {
        let found: Option<(String, Option<String>)> = self.db.query_row("SELECT s.id, p.instance FROM start_links s JOIN people p ON p.id = s.person WHERE s.digest = ?1", [hash(secret)], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
        let (id, instance) = found.ok_or(Error::NotFound)?;
        self.db.execute("UPDATE start_links SET last_used = ?1 WHERE id = ?2", params![now, id])?;
        instance.ok_or(Error::NotFound)
    }

    /// The database, for the parts of the server that keep their own bookkeeping in it (/dav's
    /// sync journal, the bookmarks' fields).
    pub(crate) fn db(&self) -> &Connection {
        &self.db
    }

    /// A lockout a wrong code caused, in the audit log with the address it came from.
    pub(crate) fn audit_lockout(&self, locked: Option<Locked>, what: &str, client: &str, now: i64) {
        match locked {
            Some(Locked::Client) => self.audit(now, None, None, &format!("locked {what} for an address after {MISSES} wrong codes"), client),
            Some(Locked::All) => self.audit(now, None, None, &format!("locked {what} for everyone after {CEILING} wrong codes in 15 minutes"), client),
            None => {}
        }
    }

    pub(crate) fn audit(&self, now: i64, person: Option<&str>, device: Option<&str>, action: &str, detail: &str) {
        let _ = self.db.execute("INSERT INTO audit (at, person, device, action, detail) VALUES (?1, ?2, ?3, ?4, ?5)", params![now, person, device, action, detail]);
    }

    fn bytes<const N: usize>(&self) -> [u8; N] {
        let mut b = [0u8; N];
        self.random.fill(&mut b).expect("the system's random number source");
        b
    }

    /// 32 random bytes as hex: a device token or a pairing secret.
    pub(crate) fn token(&self) -> String {
        hex(&self.bytes::<32>())
    }

    /// Random letters in groups of four, easy to type: "abcd-efgh-…".
    fn letters(&self, n: usize) -> String {
        let letters: Vec<char> = (0..n).map(|_| (b'a' + self.number(26) as u8) as char).collect();
        letters.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
    }

    /// 16 random bytes as hex: an id for a person, instance, device or pairing.
    pub(crate) fn id(&self) -> String {
        hex(&self.bytes::<16>())
    }

    /// A random number below `below`, without the bias a plain remainder has.
    pub(crate) fn number(&self, below: u64) -> u64 {
        let zone = u64::MAX - u64::MAX % below;
        loop {
            let n = u64::from_le_bytes(self.bytes::<8>());
            if n < zone {
                return n % below;
            }
        }
    }
}

pub(crate) fn insert_device(db: &Connection, device: &str, token: &str, person: &str, name: &str, kind: Kind, now: i64) -> Result<(), Error> {
    db.execute("INSERT INTO devices (id, person, name, kind, scope, token, created, last_seen) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)", params![device, person, name, kind.as_str(), kind.scope().as_str(), hash(token), now])?;
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn hash(s: &str) -> String {
    hex(digest(&SHA256, s.as_bytes()).as_ref())
}

/// Only the digits of a code, so "482-913", "482 913" and "482913" are the same.
fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// A setup code's letters and digits in lower case, so dashes, spaces and capitals don't matter.
fn plain_code(s: &str) -> String {
    s.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect()
}

pub(crate) fn clean_name(name: &str, what: &str) -> Result<String, Error> {
    let name: String = name.trim().chars().filter(|c| !c.is_control()).collect();
    if name.is_empty() {
        return Err(Error::BadRequest(format!("{what} can't be empty.")));
    }
    if name.chars().count() > NAME_MAX {
        return Err(Error::BadRequest(format!("{what} can be at most {NAME_MAX} characters.")));
    }
    Ok(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn cloud(name: &str) -> (Cloud, Scratch) {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-auth-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        (Cloud::open(dir.clone(), 1000).unwrap(), Scratch(dir))
    }

    fn owner(c: &mut Cloud) -> Joined {
        let code = c.setup_code().unwrap().to_string();
        c.set_up(&code, "Aaron", "Latitude", "203.0.113.5", 1000).unwrap()
    }

    #[test]
    fn setup_makes_the_owner_their_instance_and_first_device() {
        let (mut c, _s) = cloud("setup");
        assert!(!c.has_owner().unwrap());
        let code = c.setup_code().unwrap().to_string();
        assert_eq!(code.len(), 29, "24 letters in groups of four");
        let joined = c.set_up(&code.replace('-', " ").to_uppercase(), " Aaron ", "Latitude", "203.0.113.5", 1000).unwrap();
        assert_eq!(joined.token.len(), 64);
        let s = c.session(&joined.token, 1001).unwrap();
        assert_eq!((s.person_name.as_str(), s.role.as_str(), s.scope), ("Aaron", "owner", Scope::Full));
        assert!(store::instance_dir(&c.data, s.instance.as_deref().unwrap()).is_dir());
        assert!(c.setup_code().is_none());
        // The token itself is never stored.
        let stored: String = c.db.query_row("SELECT token FROM devices", [], |r| r.get(0)).unwrap();
        assert_ne!(stored, joined.token);
    }

    #[test]
    fn a_device_is_noted_as_seen_once_a_minute() {
        let (mut c, _s) = cloud("seen");
        let token = owner(&mut c).token;
        let seen = |c: &Cloud| c.db.query_row("SELECT last_seen FROM devices", [], |r| r.get::<_, i64>(0)).unwrap();
        let changes = |c: &Cloud| c.db.query_row("SELECT total_changes()", [], |r| r.get::<_, i64>(0)).unwrap();
        let before = changes(&c);
        for at in 1001..1060 {
            c.session(&token, at).unwrap();
        }
        assert_eq!((seen(&c), changes(&c)), (1000, before), "a minute's requests write nothing");
        c.session(&token, 1060).unwrap();
        assert_eq!((seen(&c), changes(&c)), (1060, before + 1));
    }

    #[test]
    fn setup_happens_once() {
        let (mut c, _s) = cloud("once");
        owner(&mut c);
        let again = c.set_up("000-000", "Someone", "Laptop", "203.0.113.5", 1002).unwrap_err();
        assert!(matches!(again, Error::Conflict(_)));
    }

    #[test]
    fn wrong_setup_codes_lock_setup_for_a_while() {
        let (mut c, _s) = cloud("lock");
        let code = c.setup_code().unwrap().to_string();
        let wrong = if code == "000-000" { "111-111" } else { "000-000" };
        for _ in 0..5 {
            assert!(matches!(c.set_up(wrong, "A", "B", "203.0.113.5", 1000), Err(Error::Forbidden(_))));
        }
        // Even the right code waits out the lock.
        assert!(matches!(c.set_up(&code, "A", "B", "203.0.113.5", 1000), Err(Error::TooMany(_))));
        assert!(c.set_up(&code, "A", "B", "203.0.113.5", 1000 + LOCKOUT).is_ok());
    }

    #[test]
    fn an_expired_setup_code_is_replaced() {
        let (mut c, _s) = cloud("expired");
        let code = c.setup_code().unwrap().to_string();
        assert!(matches!(c.set_up(&code, "A", "B", "203.0.113.5", 1000 + SETUP_LIFE), Err(Error::Forbidden(_))));
        let fresh = c.setup_code().unwrap().to_string();
        assert!(c.set_up(&fresh, "A", "B", "203.0.113.5", 1000 + SETUP_LIFE + 1).is_ok());
    }

    #[test]
    fn a_new_device_pairs_once_with_the_code_or_the_link() {
        let (mut c, _s) = cloud("pair");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        assert_eq!(p.code.len(), 6);
        let phone = c.pair(&p.code, "Pixel", "203.0.113.5", 1010).unwrap();
        assert_eq!(phone.session.scope, Scope::Phone);
        assert_eq!(phone.session.person, me.person);
        // A code works once.
        assert!(matches!(c.pair(&p.code, "Again", "203.0.113.5", 1011), Err(Error::Forbidden(_))));
        let p = c.start_pairing(&me, Kind::Computer, 1020).unwrap();
        let laptop = c.pair(&p.secret, "Tower", "203.0.113.5", 1030).unwrap();
        assert_eq!(laptop.session.scope, Scope::Full);
        assert_eq!(c.devices(&me).unwrap().as_array().unwrap().len(), 3);
    }

    #[test]
    fn a_pairing_expires_after_two_minutes() {
        let (mut c, _s) = cloud("pair-expiry");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        assert!(matches!(c.pair(&p.code, "Pixel", "203.0.113.5", 1000 + PAIRING_LIFE), Err(Error::Forbidden(_))));
    }

    #[test]
    fn wrong_pairing_codes_lock_pairing() {
        let (mut c, _s) = cloud("pair-lock");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        let wrong = if p.code == "000000" { "111111" } else { "000000" };
        for _ in 0..5 {
            assert!(matches!(c.pair(wrong, "Pixel", "203.0.113.5", 1001), Err(Error::Forbidden(_))));
        }
        assert!(matches!(c.pair(&p.code, "Pixel", "203.0.113.5", 1002), Err(Error::TooMany(_))));
    }

    fn lockouts(c: &Cloud) -> Vec<String> {
        let mut q = c.db().prepare("SELECT action || ': ' || detail FROM audit WHERE action LIKE 'locked %' ORDER BY rowid").unwrap();
        q.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect()
    }

    #[test]
    fn a_strangers_wrong_codes_lock_out_only_their_address() {
        let (mut c, _s) = cloud("pair-stranger");
        let code = c.setup_code().unwrap().to_string();
        let wrong = if code == "000-000" { "111-111" } else { "000-000" };
        for _ in 0..MISSES {
            assert!(matches!(c.set_up(wrong, "A", "B", "198.51.100.7", 1000), Err(Error::Forbidden(_))));
        }
        assert!(matches!(c.set_up(&code, "A", "B", "198.51.100.7", 1000), Err(Error::TooMany(_))));
        let me = c.set_up(&code, "Aaron", "Latitude", "203.0.113.5", 1000).unwrap().session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        let wrong = if p.code == "000000" { "111111" } else { "000000" };
        for _ in 0..MISSES {
            assert!(matches!(c.pair(wrong, "Pixel", "198.51.100.7", 1001), Err(Error::Forbidden(_))));
        }
        assert!(matches!(c.pair(&p.code, "Pixel", "198.51.100.7", 1002), Err(Error::TooMany(_))), "the stranger waits");
        assert!(c.pair(&p.code, "Pixel", "203.0.113.5", 1002).is_ok(), "the owner pairs from their own address");
        assert_eq!(lockouts(&c), ["locked setup for an address after 5 wrong codes: 198.51.100.7", "locked pairing for an address after 5 wrong codes: 198.51.100.7"]);
    }

    #[test]
    fn wrong_codes_from_many_addresses_lock_pairing_for_everyone() {
        let (mut c, _s) = cloud("pair-ceiling");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        let wrong = if p.code == "000000" { "111111" } else { "000000" };
        for i in 0..CEILING {
            assert!(matches!(c.pair(wrong, "Pixel", &format!("198.51.100.{}", i % 50), 1001), Err(Error::Forbidden(_))));
        }
        assert!(matches!(c.pair(&p.code, "Pixel", "203.0.113.5", 1002), Err(Error::TooMany(m)) if m.contains("on this server")));
        assert_eq!(lockouts(&c), ["locked pairing for everyone after 100 wrong codes in 15 minutes: 198.51.100.49"]);
        let later = c.start_pairing(&me, Kind::Phone, 1001 + LOCKOUT).unwrap();
        assert!(c.pair(&later.code, "Pixel", "203.0.113.5", 1001 + LOCKOUT).is_ok(), "the lock ends");
    }

    #[test]
    fn wrong_setup_codes_from_a_crowd_never_lock_the_long_code_for_everyone() {
        let (mut c, _s) = cloud("setup-crowd");
        let code = c.setup_code().unwrap().to_string();
        for i in 0..CEILING * 2 {
            assert!(matches!(c.set_up("aaaa-aaaa-aaaa-aaaa-aaaa-aaaa", "A", "B", &format!("198.51.100.{}", i % 200), 1000), Err(Error::Forbidden(_) | Error::TooMany(_))));
        }
        assert!(c.set_up(&code, "Aaron", "Latitude", "203.0.113.5", 1001).is_ok());
    }

    #[test]
    fn the_six_digit_setup_code_is_kept_behind_a_setting_with_its_ceiling() {
        let (mut c, _s) = cloud("setup-short");
        c.choose_setup(SetupCode::from_settings(None, Some("1")).unwrap(), 1000).unwrap();
        let code = c.setup_code().unwrap().to_string();
        assert!(code.len() == 7 && code.chars().all(|ch| ch.is_ascii_digit() || ch == '-'));
        let wrong = if code == "000-000" { "111-111" } else { "000-000" };
        for i in 0..CEILING {
            assert!(matches!(c.set_up(wrong, "A", "B", &format!("198.51.100.{}", i % 50), 1000), Err(Error::Forbidden(_))));
        }
        assert!(matches!(c.set_up(&code, "Aaron", "Latitude", "203.0.113.5", 1001), Err(Error::TooMany(m)) if m.contains("on this server")));
        assert!(c.set_up(&code, "Aaron", "Latitude", "203.0.113.5", 1000 + LOCKOUT).is_ok());
    }

    #[test]
    fn a_setup_token_of_the_owners_own_works_and_never_expires() {
        assert!(SetupCode::from_settings(Some("too-short"), None).is_err());
        assert_eq!(SetupCode::from_settings(Some("  "), None), Ok(SetupCode::Long), "an empty one is no token");
        let (mut c, _s) = cloud("setup-token");
        let token = "Correct-Horse-Battery-Staple-42";
        c.choose_setup(SetupCode::from_settings(Some(token), Some("1")).unwrap(), 1000).unwrap();
        assert!(matches!(c.set_up("correct horse battery staple", "A", "B", "203.0.113.5", 1000 + SETUP_LIFE * 10), Err(Error::Forbidden(m)) if m.contains("isn't")));
        assert!(c.set_up("correct horse battery staple 42", "Aaron", "Latitude", "203.0.113.5", 1000 + SETUP_LIFE * 10).is_ok());
    }

    #[test]
    fn a_pairing_link_works_while_wrong_codes_have_locked_pairing_for_everyone() {
        let (mut c, _s) = cloud("pair-link-ceiling");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        let wrong = if p.code == "000000" { "111111" } else { "000000" };
        for i in 0..CEILING {
            let _ = c.pair(wrong, "Pixel", &format!("198.51.100.{}", i % 50), 1001);
        }
        assert!(matches!(c.pair(&p.code, "Pixel", "203.0.113.5", 1002), Err(Error::TooMany(_))), "a typed code waits");
        // Wrong link secrets count against their own address only.
        for _ in 0..MISSES {
            assert!(matches!(c.pair(&"0".repeat(64), "Pixel", "198.51.100.1", 1002), Err(Error::Forbidden(_))));
        }
        assert!(c.pair(&p.secret, "Pixel", "198.51.100.1", 1002).is_ok(), "the link works even from a locked address");
    }

    #[test]
    fn wrong_app_passwords_lock_out_their_address_and_never_the_right_password() {
        let (mut c, _s) = cloud("app-passwords");
        let me = owner(&mut c).session;
        let (_, password) = c.make_app_password(&me, "Phone", 1000).unwrap();
        for _ in 0..MISSES {
            assert_eq!(c.app_password_login("Aaron", "wrong", "198.51.100.7", 1001), Err(Error::Unauthorized));
        }
        assert!(matches!(c.app_password_login("Aaron", "wrong", "198.51.100.7", 1001), Err(Error::TooMany(_))), "the stranger waits");
        assert!(c.app_password_login("aaron", &password, "203.0.113.5", 1002).is_ok(), "the person's own apps still sign in");
        assert!(c.app_password_login("Aaron", &password, "198.51.100.7", 1002).is_ok(), "even from the locked address");
        assert_eq!(c.app_password_login("Someone", &password, "203.0.113.5", 1002), Err(Error::Unauthorized), "the password is only its person's");
    }

    #[test]
    fn app_password_misses_are_kept_for_a_limited_number_of_addresses() {
        let (mut c, _s) = cloud("app-password-map");
        for i in 0..CLIENTS + 10 {
            let _ = c.app_password_login(&format!("user{i}"), "wrong", &format!("10.0.{}.{}", i / 256, i % 256), 1000);
        }
        let _ = c.app_password_login("late", "wrong", "203.0.113.5", 1000 + LOCKOUT);
        assert!(c.password_misses.clients.len() < CLIENTS, "spent addresses are dropped");
    }

    #[test]
    fn misses_spread_out_never_lock() {
        let mut m = Misses::default();
        for i in 0..10 {
            assert!(m.check(1000 + i * LOCKOUT).is_ok());
            assert!(!m.miss(1000 + i * LOCKOUT, MISSES), "a miss a quarter hour starts over each time");
        }
    }

    #[test]
    fn a_phone_cant_pair_devices_or_forget_others() {
        let (mut c, _s) = cloud("scopes");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        let phone = c.pair(&p.code, "Pixel", "203.0.113.5", 1001).unwrap().session;
        assert!(matches!(c.start_pairing(&phone, Kind::Computer, 1002), Err(Error::Forbidden(_))));
        assert!(matches!(c.forget(&phone, &me.device, 1003), Err(Error::Forbidden(_))));
        c.forget(&phone, &phone.device, 1004).unwrap();
    }

    #[test]
    fn the_last_computer_cant_be_forgotten() {
        let (mut c, _s) = cloud("last-computer");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        let phone = c.pair(&p.code, "Pixel", "203.0.113.5", 1001).unwrap().session;
        assert!(matches!(c.forget(&me, &me.device, 1002), Err(Error::Forbidden(_))), "not from itself, though a phone is left");
        let p = c.start_pairing(&me, Kind::Computer, 1003).unwrap();
        let laptop = c.pair(&p.code, "Laptop", "203.0.113.5", 1004).unwrap().session;
        c.forget(&laptop, &me.device, 1005).unwrap();
        assert!(matches!(c.forget(&laptop, &laptop.device, 1006), Err(Error::Forbidden(_))), "the laptop is the last one now");
        c.forget(&phone, &phone.device, 1007).unwrap();
    }

    #[test]
    fn a_computer_renames_any_device_and_a_phone_none() {
        let (mut c, _s) = cloud("rename");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        let phone = c.pair(&p.code, "Pixel", "203.0.113.5", 1001).unwrap().session;
        c.rename(&me, &phone.device, "  Pixel 9 ", 1002).unwrap();
        c.rename(&me, &me.device, "Tower", 1003).unwrap();
        let names: Vec<String> = c.devices(&me).unwrap().as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap().to_string()).collect();
        assert_eq!(names, ["Pixel 9", "Tower"]);
        assert!(matches!(c.rename(&me, &phone.device, " ", 1005), Err(Error::BadRequest(_))));
        assert!(matches!(c.rename(&me, &phone.device, &"x".repeat(NAME_MAX + 1), 1005), Err(Error::BadRequest(_))));
        assert!(matches!(c.rename(&me, "unknown", "Nope", 1005), Err(Error::NotFound)));
        assert!(matches!(c.rename(&phone, &phone.device, "Mine", 1006), Err(Error::Forbidden(_))));
        let logged: i64 = c.db.query_row("SELECT count(*) FROM audit WHERE action = 'renamed a device'", [], |r| r.get(0)).unwrap();
        assert_eq!(logged, 2);
    }

    #[test]
    fn a_computer_can_become_a_phone_and_its_token_narrows_at_once() {
        let (mut c, _s) = cloud("narrow");
        let me = owner(&mut c);
        let p = c.start_pairing(&me.session, Kind::Computer, 1000).unwrap();
        let laptop = c.pair(&p.code, "Pixel by mistake", "203.0.113.5", 1001).unwrap();
        let pending = c.start_pairing(&laptop.session, Kind::Computer, 1002).unwrap();
        c.set_kind(&me.session, &laptop.session.device, Kind::Phone, 1003).unwrap();
        let now_phone = c.session(&laptop.token, 1004).unwrap();
        assert_eq!(now_phone.scope, Scope::Phone);
        assert!(matches!(c.start_pairing(&now_phone, Kind::Computer, 1005), Err(Error::Forbidden(_))));
        assert!(c.pair(&pending.code, "Sneaky", "203.0.113.5", 1006).is_err(), "pairings it made as a computer are cancelled");
        let logged: i64 = c.db.query_row("SELECT count(*) FROM audit WHERE action = 'made a device a phone'", [], |r| r.get(0)).unwrap();
        assert_eq!(logged, 1);
    }

    #[test]
    fn a_phone_cant_become_a_computer_in_place() {
        let (mut c, _s) = cloud("widen");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        let phone = c.pair(&p.code, "Pixel", "203.0.113.5", 1001).unwrap();
        assert!(matches!(c.set_kind(&me, &phone.session.device, Kind::Computer, 1002), Err(Error::Forbidden(_))));
        assert!(matches!(c.set_kind(&phone.session, &phone.session.device, Kind::Computer, 1002), Err(Error::Forbidden(_))));
        assert_eq!(c.session(&phone.token, 1003).unwrap().scope, Scope::Phone);
        c.set_kind(&me, &phone.session.device, Kind::Phone, 1004).unwrap();
    }

    #[test]
    fn the_last_computer_cant_become_a_phone() {
        let (mut c, _s) = cloud("last-to-phone");
        let me = owner(&mut c);
        assert!(matches!(c.set_kind(&me.session, &me.session.device, Kind::Phone, 1000), Err(Error::Forbidden(_))));
        assert_eq!(c.session(&me.token, 1001).unwrap().scope, Scope::Full);
        let p = c.start_pairing(&me.session, Kind::Computer, 1002).unwrap();
        let laptop = c.pair(&p.code, "Laptop", "203.0.113.5", 1003).unwrap().session;
        c.set_kind(&laptop, &me.session.device, Kind::Phone, 1004).unwrap();
        assert!(matches!(c.set_kind(&laptop, &laptop.device, Kind::Phone, 1005), Err(Error::Forbidden(_))), "the laptop is the last one now");
    }

    #[test]
    fn the_owner_can_pair_a_computer_from_the_servers_shell() {
        let (mut c, _s) = cloud("shell-pairing");
        assert!(matches!(c.owner_pairing(1000), Err(Error::Conflict(_))), "no owner yet: the setup code is the way in");
        let me = owner(&mut c).session;
        let p = c.owner_pairing(1000).unwrap();
        assert_eq!(p.expires, 1000 + RECOVERY_LIFE);
        let new = c.pair(&p.code, "New laptop", "203.0.113.5", 1000 + RECOVERY_LIFE - 1).unwrap().session;
        assert_eq!((new.person.as_str(), new.role.as_str(), new.scope), (me.person.as_str(), "owner", Scope::Full));
        assert!(matches!(c.pair(&p.code, "Again", "203.0.113.5", 1000 + RECOVERY_LIFE - 1), Err(Error::Forbidden(_))), "a code works once");
        let late = c.owner_pairing(2000).unwrap();
        assert!(matches!(c.pair(&late.code, "Late", "203.0.113.5", 2000 + RECOVERY_LIFE), Err(Error::Forbidden(_))), "and expires");
    }

    #[test]
    fn forgetting_a_device_cancels_the_pairings_it_made() {
        let (mut c, _s) = cloud("forget-pairings");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Computer, 1000).unwrap();
        let laptop = c.pair(&p.code, "Laptop", "203.0.113.5", 1001).unwrap().session;
        // A stolen laptop makes a pairing just before it's forgotten; the pairing goes with it.
        let stolen = c.start_pairing(&laptop, Kind::Computer, 1002).unwrap();
        c.forget(&me, &laptop.device, 1003).unwrap();
        assert!(matches!(c.pair(&stolen.secret, "Again", "203.0.113.5", 1004), Err(Error::Forbidden(_))));
    }

    #[test]
    fn a_forgotten_token_stops_working() {
        let (mut c, _s) = cloud("forget");
        let me = owner(&mut c).session;
        let p = c.start_pairing(&me, Kind::Phone, 1000).unwrap();
        let phone = c.pair(&p.code, "Pixel", "203.0.113.5", 1001).unwrap();
        c.forget(&me, &phone.session.device, 1002).unwrap();
        assert_eq!(c.session(&phone.token, 1003), Err(Error::Unauthorized));
        assert_eq!(c.session("not a token", 1003), Err(Error::Unauthorized));
    }

    #[test]
    fn another_persons_device_is_not_found() {
        let (mut c, _s) = cloud("others");
        let me = owner(&mut c).session;
        c.db.execute("INSERT INTO people (id, name, role, instance, created) VALUES ('sam', 'Sam', 'teammate', 'sam-instance', 1)", []).unwrap();
        insert_device(&c.db, "sams-phone", "sams-token", "sam", "Sam's phone", Kind::Phone, 1).unwrap();
        let sam = c.session("sams-token", 1).unwrap();
        assert_eq!(c.forget(&me, &sam.device, 1005), Err(Error::NotFound));
        let mine = c.devices(&me).unwrap();
        assert!(mine.as_array().unwrap().iter().all(|d| d["id"] != sam.device.as_str()));
    }

    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(clean_name("  Pixel\u{7}  ", "Name").unwrap(), "Pixel");
        assert!(clean_name("   ", "Name").is_err());
        assert!(clean_name(&"x".repeat(61), "Name").is_err());
    }
}
