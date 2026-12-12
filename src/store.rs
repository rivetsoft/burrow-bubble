//! The data folder and the server's own database.
//!
//! A person's data (memory, notes, calendars) is kept as plain files under
//! `instances/<id>/`, one folder per instance, the way the desktop apps keep it. The database,
//! `burrow-bubble.db`, holds only the server's own records: people, devices, token digests,
//! pairings and the audit log. A backup is the whole folder.

use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// Each entry moves the database one version forward. The version is SQLite's `user_version`,
/// which counts the entries applied. Never change an entry once released; add a new one.
pub const MIGRATIONS: &[&str] = &[
    // 1: people, the devices they paired, pairings waiting for a device, and the audit log.
    "CREATE TABLE people (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        role TEXT NOT NULL CHECK (role IN ('owner', 'admin', 'teammate', 'guest')),
        instance TEXT UNIQUE,
        created INTEGER NOT NULL
    );
    CREATE UNIQUE INDEX one_owner ON people (role) WHERE role = 'owner';
    CREATE TABLE devices (
        id TEXT PRIMARY KEY,
        person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('computer', 'phone')),
        scope TEXT NOT NULL CHECK (scope IN ('full', 'phone')),
        token TEXT NOT NULL UNIQUE,
        created INTEGER NOT NULL,
        last_seen INTEGER NOT NULL
    );
    CREATE TABLE pairings (
        id TEXT PRIMARY KEY,
        person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        -- The device that made it: forgetting that device cancels its pairings.
        device TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
        secret TEXT NOT NULL UNIQUE,
        code TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('computer', 'phone')),
        expires INTEGER NOT NULL
    );
    CREATE TABLE audit (
        id INTEGER PRIMARY KEY,
        at INTEGER NOT NULL,
        person TEXT,
        device TEXT,
        action TEXT NOT NULL,
        detail TEXT NOT NULL DEFAULT ''
    );",
    // 2: a pairing made from the server's shell (burrow-bubble reset-owner-pairing) has no device.
    "CREATE TABLE pairings_2 (
        id TEXT PRIMARY KEY,
        person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        -- The device that made it: forgetting that device cancels its pairings. None when it
        -- was made from the server's shell.
        device TEXT REFERENCES devices (id) ON DELETE CASCADE,
        secret TEXT NOT NULL UNIQUE,
        code TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('computer', 'phone')),
        expires INTEGER NOT NULL
    );
    INSERT INTO pairings_2 SELECT id, person, device, secret, code, kind, expires FROM pairings;
    DROP TABLE pairings;
    ALTER TABLE pairings_2 RENAME TO pairings;",
    // 3: where to send a device's notifications (its browser's push subscription), one per
    // device. Forgetting the device drops it.
    "CREATE TABLE push (
        device TEXT PRIMARY KEY REFERENCES devices (id) ON DELETE CASCADE,
        endpoint TEXT NOT NULL,
        p256dh TEXT NOT NULL,
        auth TEXT NOT NULL,
        -- The server's address as the device saw it, the contact the push service is given.
        origin TEXT NOT NULL DEFAULT '',
        created INTEGER NOT NULL
    );",
    // 4: calendars and contacts (/dav). App passwords, which sign calendar and contacts apps in
    // to /dav only; what the server last saw of each item, and the journal of changes that sync
    // tokens count through. The items themselves are plain files under instances/<id>/.
    "CREATE TABLE app_passwords (
        id TEXT PRIMARY KEY,
        person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        digest TEXT NOT NULL UNIQUE,
        created INTEGER NOT NULL,
        last_used INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE dav_items (
        instance TEXT NOT NULL,
        -- calendars/<name> or contacts/<name>
        collection TEXT NOT NULL,
        name TEXT NOT NULL,
        etag TEXT NOT NULL,
        -- The file's size and modification time, so an unchanged file isn't read again.
        stamp TEXT NOT NULL,
        PRIMARY KEY (instance, collection, name)
    );
    CREATE TABLE dav_changes (
        version INTEGER PRIMARY KEY AUTOINCREMENT,
        instance TEXT NOT NULL,
        collection TEXT NOT NULL,
        name TEXT NOT NULL,
        deleted INTEGER NOT NULL
    );
    CREATE INDEX dav_changes_by_collection ON dav_changes (instance, collection, version);",
    // 5: bookmarks. Each field of each group and link with the clock it was written at and the
    // version it came in at, so a device asks for what changed since it last synced. A deleted
    // one keeps its deleted field. Start page links open one person's start page read only.
    "CREATE TABLE bookmark_fields (
        instance TEXT NOT NULL,
        record TEXT NOT NULL,
        field TEXT NOT NULL,
        value TEXT NOT NULL,
        clock TEXT NOT NULL,
        version INTEGER NOT NULL,
        PRIMARY KEY (instance, record, field)
    );
    CREATE INDEX bookmark_fields_by_version ON bookmark_fields (instance, version);
    CREATE TABLE start_links (
        id TEXT PRIMARY KEY,
        person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        digest TEXT NOT NULL UNIQUE,
        created INTEGER NOT NULL,
        last_used INTEGER NOT NULL DEFAULT 0
    );",
    // 6: Notes vaults. Each file's version (counted per vault), hash and size, and whether it
    // was deleted, so a device asks for what changed since it last synced.
    "CREATE TABLE note_vaults (
        instance TEXT NOT NULL,
        name TEXT NOT NULL,
        created INTEGER NOT NULL,
        PRIMARY KEY (instance, name)
    );
    CREATE TABLE note_files (
        instance TEXT NOT NULL,
        vault TEXT NOT NULL,
        path TEXT NOT NULL,
        version INTEGER NOT NULL,
        hash TEXT NOT NULL,
        size INTEGER NOT NULL,
        modified INTEGER NOT NULL,
        device TEXT NOT NULL,
        deleted INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (instance, vault, path)
    );
    CREATE INDEX note_files_by_version ON note_files (instance, vault, version);",
    // 7: The last versions of each note, so when two devices change one, the server has the
    // version both started from for a three-way merge.
    "CREATE TABLE note_past (
        instance TEXT NOT NULL,
        vault TEXT NOT NULL,
        path TEXT NOT NULL,
        version INTEGER NOT NULL,
        body BLOB NOT NULL,
        PRIMARY KEY (instance, vault, path, version)
    );",
    // 8: Settings sync: each app's portable keys, with the clock each was written at.
    "CREATE TABLE setting_keys (
        instance TEXT NOT NULL,
        app TEXT NOT NULL,
        key TEXT NOT NULL,
        value TEXT NOT NULL,
        clock TEXT NOT NULL,
        version INTEGER NOT NULL,
        PRIMARY KEY (instance, app, key)
    );",
    // 9: AI agents (the MCP endpoint): whether a person lets them in, the agents they let in
    // with what each may do, the agents' sign-in apps (OAuth clients) and their one-time codes.
    "CREATE TABLE agent_access (
        person TEXT PRIMARY KEY REFERENCES people (id) ON DELETE CASCADE,
        since INTEGER NOT NULL
    );
    CREATE TABLE agents (
        id TEXT PRIMARY KEY,
        person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        name TEXT NOT NULL,
        rights TEXT NOT NULL,
        digest TEXT NOT NULL UNIQUE,
        made TEXT NOT NULL CHECK (made IN ('sign-in', 'hand')),
        created INTEGER NOT NULL,
        last_used INTEGER NOT NULL DEFAULT 0
    );
    CREATE TABLE oauth_clients (
        id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        redirects TEXT NOT NULL,
        created INTEGER NOT NULL
    );
    CREATE TABLE oauth_codes (
        digest TEXT PRIMARY KEY,
        client TEXT NOT NULL REFERENCES oauth_clients (id) ON DELETE CASCADE,
        person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        rights TEXT NOT NULL,
        redirect TEXT NOT NULL,
        challenge TEXT NOT NULL,
        expires INTEGER NOT NULL
    );",
    // 10: teammates. Each person's limits (JSON, none for the owner), when someone removed or
    // gone was frozen and when what they left is deleted, the invites still open, and the
    // server's own settings (the limits the next invite starts from).
    "ALTER TABLE people ADD COLUMN limits TEXT;
    ALTER TABLE people ADD COLUMN left_at INTEGER;
    ALTER TABLE people ADD COLUMN delete_at INTEGER;
    CREATE TABLE invites (
        id TEXT PRIMARY KEY,
        by_person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        name TEXT NOT NULL DEFAULT '',
        secret TEXT NOT NULL UNIQUE,
        code TEXT NOT NULL UNIQUE,
        limits TEXT NOT NULL,
        created INTEGER NOT NULL,
        expires INTEGER NOT NULL
    );
    CREATE TABLE server (
        key TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );",
    // 11: shares. Each grant of one thing in someone's instance to one person, read or edit, and
    // what an invite to a share is for (JSON: kind, thing, access); NULL for a teammate's invite.
    "CREATE TABLE shares (
        id TEXT PRIMARY KEY,
        by_person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        instance TEXT NOT NULL,
        kind TEXT NOT NULL CHECK (kind IN ('vault', 'room', 'calendar', 'contacts', 'bookmarks')),
        thing TEXT NOT NULL,
        person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        access TEXT NOT NULL CHECK (access IN ('read', 'edit')),
        created INTEGER NOT NULL,
        UNIQUE (instance, kind, thing, person)
    );
    CREATE INDEX shares_person ON shares (person);
    ALTER TABLE invites ADD COLUMN share TEXT;",
    // 12: AI access (ai.rs). A vault's own switch, NULL until the person sets it, and each app's
    // switch, which items without their own follow. agent_access (9) is no longer read: what AI
    // agents reach is these switches.
    "ALTER TABLE note_vaults ADD COLUMN ai INTEGER;
    CREATE TABLE ai_apps (
        instance TEXT NOT NULL,
        app TEXT NOT NULL,
        allowed INTEGER NOT NULL,
        at INTEGER NOT NULL,
        PRIMARY KEY (instance, app)
    );",
    // 13: what a room's share shows besides the room (its memory, its board), and the most
    // messages a day the people a room is shared with may write in it, counted per day (UTC).
    "ALTER TABLE shares ADD COLUMN memory INTEGER NOT NULL DEFAULT 0;
    ALTER TABLE shares ADD COLUMN board INTEGER NOT NULL DEFAULT 0;
    CREATE TABLE room_limits (
        instance TEXT NOT NULL,
        room TEXT NOT NULL,
        per_day INTEGER NOT NULL,
        PRIMARY KEY (instance, room)
    );
    CREATE TABLE room_sends (
        instance TEXT NOT NULL,
        room TEXT NOT NULL,
        day INTEGER NOT NULL,
        count INTEGER NOT NULL,
        PRIMARY KEY (instance, room, day)
    );",
    // 14: Follow your desktop (look.rs). The colors each computer's desktop has now, as its Rivet
    // apps last sent them; gone with the computer.
    "CREATE TABLE desktop_looks (
        device TEXT PRIMARY KEY REFERENCES devices (id) ON DELETE CASCADE,
        colors TEXT NOT NULL,
        at INTEGER NOT NULL
    );",
    // 15: whether a device's notifications tell it when a card on the board is late.
    "ALTER TABLE push ADD COLUMN late INTEGER NOT NULL DEFAULT 1;",
    // 16: notes shared by link (note_links.rs). Each a note in a vault, by its place, with the
    // token its link carries and when it stops working (NULL: when it's turned off).
    "CREATE TABLE note_links (
        id TEXT PRIMARY KEY,
        token TEXT NOT NULL UNIQUE,
        by_person TEXT NOT NULL REFERENCES people (id) ON DELETE CASCADE,
        instance TEXT NOT NULL,
        vault TEXT NOT NULL,
        path TEXT NOT NULL,
        created INTEGER NOT NULL,
        expires INTEGER,
        UNIQUE (instance, vault, path)
    );",
    // 17: the shared rooms whose owner lets the Rivets use their tools, calendars, computer and
    // own memory when someone the room is shared with writes in it. Absent: chat only.
    "CREATE TABLE room_tools (
        instance TEXT NOT NULL,
        room TEXT NOT NULL,
        PRIMARY KEY (instance, room)
    );",
];

pub fn db_path(data: &Path) -> PathBuf {
    data.join("burrow-bubble.db")
}

/// The database's name while the server was Rivet Cloud.
const OLD_DB: &str = "rivet-cloud.db";

/// Renames Rivet Cloud's database to Burrow Bubble's, with its write-ahead log and shared memory
/// file, before anything opens it. Only when the new one isn't there; the database itself moves
/// last, so a rename cut short is finished on the next start.
fn carry_old_db(data: &Path) -> Result<(), String> {
    let (old, new) = (data.join(OLD_DB), db_path(data));
    if new.exists() || !old.exists() {
        return Ok(());
    }
    for end in ["-wal", "-shm", ""] {
        let (from, to) = (data.join(format!("{OLD_DB}{end}")), data.join(format!("burrow-bubble.db{end}")));
        if from.exists() {
            std::fs::rename(&from, &to).map_err(|e| format!("Couldn't rename {} to {}: {e}", from.display(), to.display()))?;
        }
    }
    eprintln!("Renamed {OLD_DB} to burrow-bubble.db.");
    Ok(())
}

/// Where an instance keeps its files.
pub fn instance_dir(data: &Path, instance: &str) -> PathBuf {
    data.join("instances").join(instance)
}

/// Makes the data folder's layout, opens the database and brings it up to date.
pub fn open(data: &Path, now: i64) -> Result<Connection, String> {
    for dir in [data.to_path_buf(), data.join("instances"), data.join("backups")] {
        make_private_dir(&dir)?;
    }
    carry_old_db(data)?;
    let path = db_path(data);
    let conn = Connection::open(&path).map_err(|e| format!("Couldn't open {}: {e}", path.display()))?;
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;").map_err(|e| format!("Couldn't set up {}: {e}", path.display()))?;
    migrate(&conn, MIGRATIONS, &data.join("backups"), now)?;
    Ok(conn)
}

/// A folder only this server's user can open.
pub fn make_private_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    if !dir.is_dir() {
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| format!("Couldn't make {}: {e}", dir.display()))?;
    }
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("Couldn't make {} private to this server: {e}", dir.display()))?;
    Ok(())
}

/// Applies the migrations the database hasn't had. A database that already has records is
/// copied into `backups` first, so an upgrade that goes wrong can be undone. A database from a
/// newer Burrow Bubble is refused rather than guessed at.
pub fn migrate(conn: &Connection, migrations: &[&str], backups: &Path, now: i64) -> Result<(), String> {
    let version: usize = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).map_err(|e| e.to_string())? as usize;
    if version > migrations.len() {
        return Err(format!("This data folder was written by a newer Burrow Bubble (database version {version}, this one knows {}). Run that version again, or restore a backup.", migrations.len()));
    }
    if version == migrations.len() {
        return Ok(());
    }
    if version > 0 {
        let to = backups.join(format!("burrow-bubble-v{version}-{now}.db"));
        conn.execute("VACUUM INTO ?1", [to.to_string_lossy()]).map_err(|e| format!("Couldn't back up the database before upgrading it: {e}"))?;
    }
    for (i, sql) in migrations.iter().enumerate().skip(version) {
        let step = || -> rusqlite::Result<()> {
            conn.execute_batch("BEGIN IMMEDIATE")?;
            conn.execute_batch(sql)?;
            conn.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
            conn.execute_batch("COMMIT")
        };
        if let Err(e) = step() {
            let _ = conn.execute_batch("ROLLBACK");
            return Err(format!("Couldn't upgrade the database to version {}: {e}", i + 1));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(conn: &Connection) -> i64 {
        conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap()
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("burrow-bubble-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn rivet_clouds_database_is_renamed_with_its_records() {
        let data = scratch("old-name");
        drop(open(&data, 100).unwrap());
        std::fs::rename(db_path(&data), data.join(OLD_DB)).unwrap();
        Connection::open(data.join(OLD_DB)).unwrap().execute_batch("PRAGMA journal_mode = WAL; CREATE TABLE kept (x); INSERT INTO kept VALUES (7);").unwrap();
        let conn = open(&data, 200).unwrap();
        assert!(!data.join(OLD_DB).exists(), "the old database is gone");
        assert_eq!(conn.query_row("SELECT x FROM kept", [], |r| r.get::<_, i64>(0)).unwrap(), 7, "its records came along");
        assert_eq!(version(&conn), MIGRATIONS.len() as i64);
        drop(conn);
        std::fs::write(data.join(OLD_DB), b"stale").unwrap();
        let conn = open(&data, 300).unwrap();
        assert_eq!(conn.query_row("SELECT x FROM kept", [], |r| r.get::<_, i64>(0)).unwrap(), 7, "an old file never replaces the new one");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_new_folder_gets_every_migration_and_its_layout() {
        let data = scratch("new");
        let conn = open(&data, 100).unwrap();
        assert_eq!(version(&conn), MIGRATIONS.len() as i64);
        assert!(data.join("instances").is_dir() && data.join("backups").is_dir());
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&data).unwrap().permissions().mode() & 0o777, 0o700);
        drop(conn);
        // Opening again changes nothing and makes no backup.
        let conn = open(&data, 200).unwrap();
        assert_eq!(version(&conn), MIGRATIONS.len() as i64);
        assert_eq!(std::fs::read_dir(data.join("backups")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn an_upgrade_backs_up_first_and_keeps_the_records() {
        let data = scratch("upgrade");
        let conn = Connection::open_in_memory().unwrap();
        let first = ["CREATE TABLE notes (text TEXT); INSERT INTO notes VALUES ('kept');"];
        migrate(&conn, &first, &data, 1).unwrap();
        assert_eq!(version(&conn), 1);
        let both = [first[0], "ALTER TABLE notes ADD COLUMN at INTEGER NOT NULL DEFAULT 0;"];
        migrate(&conn, &both, &data, 2).unwrap();
        assert_eq!(version(&conn), 2);
        let text: String = conn.query_row("SELECT text FROM notes", [], |r| r.get(0)).unwrap();
        assert_eq!(text, "kept");
        let backup = Connection::open(data.join("burrow-bubble-v1-2.db")).unwrap();
        assert_eq!(version(&backup), 1);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_failed_migration_leaves_the_version_where_it_was() {
        let data = scratch("failed");
        let conn = Connection::open_in_memory().unwrap();
        let steps = ["CREATE TABLE a (x INTEGER);", "CREATE TABLE b (y INTEGER); THIS IS NOT SQL;"];
        assert!(migrate(&conn, &steps, &data, 1).is_err());
        assert_eq!(version(&conn), 1);
        let b: i64 = conn.query_row("SELECT count(*) FROM sqlite_master WHERE name = 'b'", [], |r| r.get(0)).unwrap();
        assert_eq!(b, 0);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_database_from_a_newer_server_is_refused() {
        let data = scratch("newer");
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("PRAGMA user_version = 99").unwrap();
        let err = migrate(&conn, MIGRATIONS, &data, 1).unwrap_err();
        assert!(err.contains("newer Burrow Bubble"), "{err}");
        assert_eq!(version(&conn), 99);
        let _ = std::fs::remove_dir_all(&data);
    }
}
