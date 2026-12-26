//! Todos: the Markdown todos in a vault's notes, for the web app's Todos, read and written the
//! way Rivet Notes reads and writes them, so a todo made on one shows on the other:
//!
//! "- [ ] Send the invoice #task #work due:2026-12-01 priority:high"
//!
//! A todo is a task line carrying one of the todo tags (#task unless Rivet Notes syncs others).
//! Its notes are the lines right under it, indented past its box and not a list item of their
//! own, which Markdown and Rivet Notes show as the rest of that item. A todo added on its own
//! gets a note of its own in the vault's todos folder, named after it; one added to a note goes
//! at its end. Every change is made on the note as the server has it, through the same versions
//! as a device's sync, and only when the todo's line is still the one the device was shown.

use crate::auth::Error;
use crate::http::{App, lock_cloud};
use crate::notes::{self, MEMORIES, Put, Target};
use axum::extract::{Json, Path, State};
use axum::http::{HeaderMap, Uri};
use chrono::NaiveDate;
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashMap;

/// The folder a todo added on its own goes in, unless the person chose another.
pub const FOLDER: &str = "todos";
/// The longest name a todo's own note gets from its words.
const NAME_MAX: usize = 80;
const PRIORITY: [&str; 4] = ["", "low", "medium", "high"];
/// A code fence, inside which nothing is a todo.
const FENCES: [&str; 2] = ["\x60\x60\x60", "~~~"];

/// One todo line, as Rivet Notes reads it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub line: usize,
    pub raw: String,
    pub indent: String,
    pub bullet: char,
    pub done: bool,
    pub doing: bool,
    pub title: String,
    pub tags: Vec<String>,
    pub due: Option<NaiveDate>,
    /// 0 none, 1 low, 2 medium, 3 high.
    pub priority: u8,
}

impl Todo {
    fn mark(&self) -> char {
        if self.done {
            'x'
        } else if self.doing {
            '/'
        } else {
            ' '
        }
    }

    /// The line written back as Rivet Notes writes it: the words, then the tags, the due date
    /// and the priority.
    pub fn write(&self) -> String {
        let mut s = format!("{}{} [{}] {}", self.indent, self.bullet, self.mark(), self.title);
        for t in &self.tags {
            s.push_str(&format!(" #{t}"));
        }
        if let Some(d) = self.due {
            s.push_str(&format!(" due:{}", d.format("%Y-%m-%d")));
        }
        if self.priority > 0 {
            s.push_str(&format!(" priority:{}", PRIORITY[self.priority.min(3) as usize]));
        }
        s
    }

    fn is_todo(&self, triggers: &[String]) -> bool {
        self.tags.iter().any(|t| triggers.iter().any(|g| g.eq_ignore_ascii_case(t)))
    }
}

fn priority_of(w: &str) -> Option<u8> {
    match w.to_ascii_lowercase().as_str() {
        "high" | "h" | "1" => Some(3),
        "medium" | "med" | "m" | "2" => Some(2),
        "low" | "l" | "3" => Some(1),
        _ => None,
    }
}

fn tag_ok(t: &str) -> bool {
    !t.is_empty() && t.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/')) && !t.chars().all(|c| c.is_ascii_digit())
}

/// Reads one line as a task, as Rivet Notes' tasks::parse_line does.
pub fn parse(line_no: usize, line: &str) -> Option<Todo> {
    let line = line.trim_end_matches(['\n', '\r']);
    if !notes::is_task(line) {
        return None;
    }
    let indent = &line[..line.len() - line.trim_start().len()];
    let b = &line.as_bytes()[indent.len()..];
    let rest = line.get(indent.len() + 6..).unwrap_or("");
    let mut t = Todo { line: line_no, raw: line.to_string(), indent: indent.to_string(), bullet: b[0] as char, done: matches!(b[3], b'x' | b'X'), doing: b[3] == b'/', title: String::new(), tags: Vec::new(), due: None, priority: 0 };
    let mut words = Vec::new();
    for w in rest.split_whitespace() {
        if let Some(tag) = w.strip_prefix('#').filter(|t| tag_ok(t)) {
            if !t.tags.iter().any(|x| x.eq_ignore_ascii_case(tag)) {
                t.tags.push(tag.to_string());
            }
        } else if let Some(d) = w.strip_prefix("due:").and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok()) {
            t.due = Some(d);
        } else if let Some(p) = w.strip_prefix("priority:").and_then(priority_of) {
            t.priority = p;
        } else {
            words.push(w);
        }
    }
    t.title = words.join(" ");
    Some(t)
}

/// A list item's start, which ends a todo's notes.
fn is_item(t: &str) -> bool {
    let digits = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") || matches!(t, "-" | "*" | "+") || (digits > 0 && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ")))
}

/// How many lines under line n are its notes: indented past its box, not blank, not a list
/// item of their own.
fn notes_len(lines: &[&str], n: usize, indent: usize) -> usize {
    lines[n + 1..]
        .iter()
        .take_while(|l| {
            let l = l.trim_end_matches('\r');
            let t = l.trim_start();
            !t.is_empty() && l.len() - t.len() > indent && !is_item(t) && !FENCES.iter().any(|f| t.starts_with(f))
        })
        .count()
}

/// A todo's notes as lines under a todo at this indent, each indented past its box.
fn notes_lines(indent: &str, notes: &str) -> Vec<String> {
    notes.lines().map(str::trim).filter(|l| !l.is_empty()).map(|l| format!("{indent}  {l}")).collect()
}

/// The notes as the answer gives them: their lines, without blank ones.
fn notes_text(notes: &str) -> String {
    notes.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n")
}

/// Every todo in a note's text (outside code), with its notes.
pub fn scan(text: &str, triggers: &[String]) -> Vec<(Todo, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut fence = false;
    let mut out = Vec::new();
    for (i, l) in lines.iter().enumerate() {
        if FENCES.iter().any(|f| l.trim_start().starts_with(f)) {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        if let Some(todo) = parse(i, l).filter(|t| t.is_todo(triggers)) {
            let n = notes_len(&lines, i, todo.indent.len());
            let notes = lines[i + 1..i + 1 + n].iter().map(|l| l.trim()).collect::<Vec<_>>().join("\n");
            out.push((todo, notes));
        }
    }
    out
}

/// What a device asks a todo to be: its words, notes, tags, due date, priority and box.
struct Wanted {
    title: String,
    notes: String,
    tags: Vec<String>,
    due: Option<NaiveDate>,
    priority: u8,
    mark: Option<char>,
}

fn mark_of(body: &Value) -> Option<char> {
    match body["mark"].as_str() {
        Some("x") => Some('x'),
        Some("/") => Some('/'),
        Some(" ") => Some(' '),
        _ => None,
    }
}

fn wanted(body: &Value, triggers: &[String]) -> Result<Wanted, Error> {
    let title = body["title"].as_str().unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
    if title.is_empty() {
        return Err(Error::BadRequest("Give the todo a few words.".into()));
    }
    let due = match body["due"].as_str().filter(|d| !d.is_empty()) {
        Some(d) => Some(NaiveDate::parse_from_str(d, "%Y-%m-%d").map_err(|_| Error::BadRequest("Write a due date like 2026-12-01.".into()))?),
        None => None,
    };
    let mut tags: Vec<String> = Vec::new();
    for t in body["tags"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let t = t.trim().trim_start_matches('#');
        if tag_ok(t) && !tags.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            tags.push(t.to_string());
        }
    }
    // A todo carries a todo tag: the first one, unless it has one already.
    if !tags.iter().any(|t| triggers.iter().any(|g| g.eq_ignore_ascii_case(t))) {
        tags.insert(0, triggers.first().cloned().unwrap_or_else(|| "task".into()));
    }
    Ok(Wanted { title, notes: body["notes"].as_str().unwrap_or_default().to_string(), tags, due, priority: body["priority"].as_u64().unwrap_or(0).min(3) as u8, mark: mark_of(body) })
}

impl Wanted {
    fn onto(&self, mut t: Todo) -> Todo {
        t.title = self.title.clone();
        t.tags = self.tags.clone();
        t.due = self.due;
        t.priority = self.priority;
        if let Some(m) = self.mark {
            (t.done, t.doing) = (m == 'x', m == '/');
        }
        t
    }
}

/// The folder todos added on their own go in: the one asked for ("" is the top of the vault),
/// else the todos folder.
fn folder_of(v: Option<&str>) -> Result<String, Error> {
    let f = v.map(|f| f.trim().trim_matches('/').to_string()).unwrap_or_else(|| FOLDER.into());
    if !f.is_empty() && !notes::path_ok(&format!("{f}/a.md")) {
        return Err(Error::BadRequest("That folder name won't work. Use folder names with / between them, none starting with a dot.".into()));
    }
    Ok(f)
}

/// The name of a todo's own note: its words, without what a file's name can't hold.
pub fn note_name(title: &str) -> String {
    let clean: String = title.chars().map(|c| if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '#' | '[' | ']') || c.is_control() { ' ' } else { c }).collect();
    let name: String = clean.split_whitespace().collect::<Vec<_>>().join(" ").trim_start_matches('.').chars().take(NAME_MAX).collect();
    let name = name.trim();
    if name.is_empty() { "Todo".into() } else { name.to_string() }
}

/// A place for a new note in the folder, with a number after its name when that's taken.
fn free_path(cloud: &mut notes::Held, instance: &str, vault: &str, folder: &str, name: &str) -> Result<String, Error> {
    let mut n = 1;
    loop {
        let file = if n == 1 { format!("{name}.md") } else { format!("{name} {n}.md") };
        let path = if folder.is_empty() { file } else { format!("{folder}/{file}") };
        let taken = matches!(notes::row(cloud.db(), instance, vault, &path)?, Some((_, _, false))) || cloud.on_disk(&path);
        if !taken {
            return Ok(path);
        }
        n += 1;
    }
}

/// A note's text and version on the server: empty and the version of its delete, or 0, when it
/// isn't there.
fn read_note(cloud: &mut notes::Held, instance: &str, vault: &str, path: &str) -> Result<(String, i64), Error> {
    match notes::row(cloud.db(), instance, vault, path)? {
        Some((v, _, false)) => Ok((cloud.text(path).map_err(|_| Error::NotFound)?, v)),
        Some((v, _, true)) => Ok((String::new(), v)),
        None => Ok((String::new(), 0)),
    }
}

fn save(cloud: &mut notes::Held, t: &Target, path: &str, base: i64, text: String) -> Result<i64, Error> {
    match cloud.put(path, base, text.into_bytes(), &t.who.device)? {
        Put::Saved { version, .. } => Ok(version),
        Put::Conflict(_) => Err(changed()),
    }
}

fn changed() -> Error {
    Error::Conflict("This todo changed on another device. It shows as it is now.".into())
}

/// The line a device means: the one it names if it still reads as shown, else the one line
/// that does.
fn find(lines: &[&str], line: usize, raw: &str) -> Result<usize, Error> {
    let same = |l: &str| l.trim_end_matches('\r') == raw;
    if lines.get(line).is_some_and(|l| same(l)) {
        return Ok(line);
    }
    let all: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| same(l)).map(|(i, _)| i).collect();
    if all.len() == 1 { Ok(all[0]) } else { Err(changed()) }
}

/// The text with lines from..to replaced, keeping its line endings.
fn splice(text: &str, from: usize, to: usize, with: &[String]) -> String {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.lines().map(|l| l.trim_end_matches('\r').to_string()).collect();
    let to = to.min(lines.len());
    lines.splice(from..to, with.iter().cloned());
    let mut out = lines.join(end);
    if !lines.is_empty() && text.ends_with('\n') {
        out.push_str(end);
    }
    out
}

/// The text with a todo and its notes added at its end.
fn append(text: &str, block: &[String]) -> String {
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for l in block {
        out.push_str(l);
        out.push('\n');
    }
    out
}

fn target_for(app: &App, headers: &HeaderMap, at: &HashMap<String, String>) -> Result<Target, Error> {
    let t = notes::target(app, headers, at)?;
    // Rivet memories are what Rivets remember, not a vault for todos.
    if t.vault == MEMORIES {
        return Err(Error::NotFound);
    }
    Ok(t)
}

fn todo_json(path: &str, note: &str, version: i64, t: &Todo, notes: &str) -> Value {
    json!({
        "path": path, "note": note, "version": version, "line": t.line, "raw": t.raw,
        "title": t.title, "done": t.done, "doing": t.doing, "tags": t.tags,
        "due": t.due.map(|d| d.format("%Y-%m-%d").to_string()), "priority": t.priority, "notes": notes,
    })
}

fn note_path(v: &str) -> Result<String, Error> {
    if notes::path_ok(v) && v.ends_with(".md") { Ok(v.to_string()) } else { Err(Error::BadRequest("A todo goes in a note: a .md file in the vault.".into())) }
}

/// Every todo in a vault, each with its note's path, title and version. The server's lock is
/// held to read the vault's records, then let go while its notes are read.
pub(crate) fn in_vault(shared: &crate::http::Shared, instance: &str, vault: &str, triggers: &[String]) -> Result<Vec<Value>, Error> {
    let (dir, rows) = {
        let cloud = lock_cloud(shared);
        let mut stmt = cloud.db().prepare("SELECT path, version FROM note_files WHERE instance = ?1 AND vault = ?2 AND deleted = 0 AND path LIKE '%.md' ORDER BY path LIMIT ?3")?;
        let rows: Vec<(String, i64)> = stmt.query_map(params![instance, vault, notes::MAX_LISTED as i64], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
        (notes::vault_dir(&cloud.data, instance, vault), rows)
    };
    let mut todos = Vec::new();
    for (path, version) in rows {
        let text = std::fs::read_to_string(dir.join(&path)).unwrap_or_default();
        let found = scan(&text, triggers);
        if found.is_empty() {
            continue;
        }
        let (title, _, _) = notes::summary(&path, &text);
        todos.extend(found.iter().map(|(todo, n)| todo_json(&path, &title, version, todo, n)));
    }
    Ok(todos)
}

/// Every todo in the vault asked for.
pub async fn list(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>) -> Result<Json<Value>, Error> {
    notes::blocking(move || {
        let t = target_for(&app, &headers, &at)?;
        let triggers = {
            let cloud = lock_cloud(&app.cloud);
            notes::has_vault(cloud.db(), &t.instance, &t.vault)?;
            notes::todo_tags(cloud.db(), t.who.instance.as_deref())
        };
        let todos = in_vault(&app.cloud, &t.instance, &t.vault, &triggers)?;
        Ok(Json(json!({ "todos": todos, "todo_tags": triggers, "read_only": t.edit.is_some() })))
    })
    .await
}

/// Adds a todo: at the end of the note asked for (path), else in a note of its own in the
/// todos folder (folder), which is made then.
pub async fn add(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    notes::blocking(move || {
        let t = target_for(&app, &headers, &at)?;
        t.may_change()?;
        let mut cloud = notes::hold(&app.cloud, &t.instance, &t.vault)?;
        cloud.room_for(0)?;
        let triggers = notes::todo_tags(cloud.db(), t.who.instance.as_deref());
        let w = wanted(&body, &triggers)?;
        let path = match body["path"].as_str().filter(|p| !p.is_empty()) {
            Some(p) => note_path(p)?,
            None => free_path(&mut cloud, &t.instance, &t.vault, &folder_of(body["folder"].as_str())?, &note_name(&w.title))?,
        };
        let (text, base) = read_note(&mut cloud, &t.instance, &t.vault, &path)?;
        let todo = w.onto(Todo { line: 0, raw: String::new(), indent: String::new(), bullet: '-', done: false, doing: false, title: String::new(), tags: Vec::new(), due: None, priority: 0 });
        let mut block = vec![todo.write()];
        block.extend(notes_lines("", &w.notes));
        let text = append(&text, &block);
        let version = save(&mut cloud, &t, &path, base, text.clone())?;
        let todo = parse(text.lines().count() - block.len(), &block[0]).expect("a todo line");
        let (title, _, _) = notes::summary(&path, &text);
        Ok(Json(json!({ "todo": todo_json(&path, &title, version, &todo, &notes_text(&w.notes)) })))
    })
    .await
}

/// Saves what's left of a note a todo left. A note of the todos folder with nothing left goes
/// to the trash. Gives the note's version after.
fn put_or_trash(cloud: &mut notes::Held, t: &Target, path: &str, base: i64, left: String, folder: &str) -> Result<i64, Error> {
    let own = path.rsplit_once('/').map(|(f, _)| f).unwrap_or("") == folder;
    if own && left.trim().is_empty() {
        return cloud.delete(path, base, &t.who.device)?.map_err(|_| changed());
    }
    save(cloud, t, path, base, left)
}

/// Changes a todo, if its line still reads as shown: its words, notes, tags, due date, priority
/// and box, and with to, the note it's in ("" for a note of its own in the todos folder). A
/// note of the todos folder left with nothing in it goes to the trash. The answer has each note
/// as it was, to undo it.
pub async fn edit(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    notes::blocking(move || {
        let t = target_for(&app, &headers, &at)?;
        t.may_change()?;
        let mut cloud = notes::hold(&app.cloud, &t.instance, &t.vault)?;
        cloud.room_for(0)?;
        let triggers = notes::todo_tags(cloud.db(), t.who.instance.as_deref());
        let path = note_path(body["path"].as_str().unwrap_or_default())?;
        let folder = folder_of(body["folder"].as_str())?;
        let (text, base) = read_note(&mut cloud, &t.instance, &t.vault, &path)?;
        let lines: Vec<&str> = text.lines().collect();
        let n = find(&lines, body["line"].as_u64().unwrap_or(0) as usize, body["raw"].as_str().unwrap_or_default())?;
        let was = parse(n, lines[n]).ok_or_else(changed)?;
        let len = notes_len(&lines, n, was.indent.len());
        // A tick sends only the box, and everything else stays as it is.
        let w = if body.get("title").is_some() { wanted(&body, &triggers)? } else { Wanted { title: was.title.clone(), notes: lines[n + 1..n + 1 + len].iter().map(|l| l.trim()).collect::<Vec<_>>().join("\n"), tags: was.tags.clone(), due: was.due, priority: was.priority, mark: mark_of(&body) } };
        let to = match body.get("to").and_then(Value::as_str) {
            None => path.clone(),
            Some("") => free_path(&mut cloud, &t.instance, &t.vault, &folder, &note_name(&w.title))?,
            Some(p) => note_path(p)?,
        };
        let todo = w.onto(was);
        if to == path {
            let mut block = vec![todo.write()];
            block.extend(notes_lines(&todo.indent, &w.notes));
            let after = splice(&text, n, n + 1 + len, &block);
            let version = save(&mut cloud, &t, &path, base, after.clone())?;
            let (title, _, _) = notes::summary(&path, &after);
            return Ok(Json(json!({ "todo": todo_json(&path, &title, version, &Todo { line: n, raw: block[0].clone(), ..todo }, &notes_text(&w.notes)), "undo": [{ "path": path, "text": text, "version": version }] })));
        }
        // Moved: out of one note, onto the end of the other.
        let (into, into_base) = read_note(&mut cloud, &t.instance, &t.vault, &to)?;
        let moved = Todo { indent: String::new(), ..todo };
        let mut block = vec![moved.write()];
        block.extend(notes_lines("", &w.notes));
        let into_text = append(&into, &block);
        let into_version = save(&mut cloud, &t, &to, into_base, into_text.clone())?;
        let from_version = put_or_trash(&mut cloud, &t, &path, base, splice(&text, n, n + 1 + len, &[]), &folder)?;
        let (title, _, _) = notes::summary(&to, &into_text);
        let line = into_text.lines().count() - block.len();
        Ok(Json(json!({
            "todo": todo_json(&to, &title, into_version, &Todo { line, raw: block[0].clone(), ..moved }, &notes_text(&w.notes)),
            "undo": [{ "path": path, "text": text, "version": from_version }, { "path": to, "text": into, "version": into_version }],
        })))
    })
    .await
}

/// Deletes a todo and its notes, if its line still reads as shown. A note of the todos folder
/// left with nothing in it goes to the trash. The answer has the note as it was, to undo it.
pub async fn remove(State(app): State<App>, headers: HeaderMap, Path(at): Path<HashMap<String, String>>, uri: Uri) -> Result<Json<Value>, Error> {
    notes::blocking(move || {
        let t = target_for(&app, &headers, &at)?;
        t.may_change()?;
        let q = notes::query(&uri);
        let mut cloud = notes::hold(&app.cloud, &t.instance, &t.vault)?;
        let path = note_path(q.get("path").map(String::as_str).unwrap_or_default())?;
        let folder = folder_of(q.get("folder").map(String::as_str))?;
        let (text, base) = read_note(&mut cloud, &t.instance, &t.vault, &path)?;
        let lines: Vec<&str> = text.lines().collect();
        let n = find(&lines, q.get("line").and_then(|l| l.parse().ok()).unwrap_or(0), q.get("raw").map(String::as_str).unwrap_or_default())?;
        let was = parse(n, lines[n]).ok_or_else(changed)?;
        let len = notes_len(&lines, n, was.indent.len());
        let version = put_or_trash(&mut cloud, &t, &path, base, splice(&text, n, n + 1 + len, &[]), &folder)?;
        Ok(Json(json!({ "undo": [{ "path": path, "text": text, "version": version }] })))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_in};
    use crate::notes::tests::raw;

    // The lines Rivet Notes' own tests read and write (apps/rivet-notes/src/tasks.rs), read and
    // written the same here.
    #[test]
    fn reads_and_writes_todos_as_rivet_notes_does() {
        let t = parse(3, "  - [ ] Send the invoice #task #work due:2026-12-01 priority:high").unwrap();
        assert_eq!((t.title.as_str(), t.tags.clone(), t.due, t.priority), ("Send the invoice", vec!["task".to_string(), "work".to_string()], NaiveDate::from_ymd_opt(2026, 12, 1), 3));
        assert_eq!(t.write(), "  - [ ] Send the invoice #task #work due:2026-12-01 priority:high", "read and written back unchanged");
        let mut x = t.clone();
        (x.done, x.tags, x.due, x.priority) = (true, vec!["task".into()], NaiveDate::from_ymd_opt(2027, 1, 2), 1);
        assert_eq!(x.write(), "  - [x] Send the invoice #task due:2027-01-02 priority:low", "as Notes' write_line writes it");
        let d = parse(0, "- [/] half way #task").unwrap();
        assert!(d.doing && !d.done && d.write() == "- [/] half way #task");
        assert!(parse(0, "- [X] done").unwrap().done);
        assert!(parse(0, "- not a task").is_none() && parse(0, "- [ ]x").is_none());
        // Details anywhere in the line, as Notes reads them; a number isn't a tag, nor a date that isn't one.
        let m = parse(0, "* [ ] call #task priority:m Sam due:2026-02-30 #42").unwrap();
        assert_eq!((m.title.as_str(), m.priority, m.due, m.bullet), ("call Sam due:2026-02-30 #42", 2, None, '*'));
    }

    #[test]
    fn notes_are_the_indented_lines_under_a_todo() {
        let text = "# Plans\n- [ ] Ship #task\n  Call the printer first\n  then the bank\n  - [ ] a step #task\n- [x] plain\n\x60\x60\x60\n- [ ] in code #task\n\x60\x60\x60\n\t- [ ] Nested #todo\n";
        let found = scan(text, &["task".into(), "todo".into()]);
        assert_eq!(found.iter().map(|(t, n)| (t.line, t.title.as_str(), n.as_str())).collect::<Vec<_>>(), [(1, "Ship", "Call the printer first\nthen the bank"), (4, "a step", ""), (9, "Nested", "")]);
        assert_eq!(splice(text, 1, 4, &["- [x] Ship #task".into()]).lines().take(3).collect::<Vec<_>>(), ["# Plans", "- [x] Ship #task", "  - [ ] a step #task"]);
        assert_eq!(splice("a\r\nb\r\n", 0, 1, &[]), "b\r\n", "a note's line endings stay");
        assert_eq!(note_name("  Send: the/invoice #now? "), "Send the invoice now");
        assert_eq!(note_name("..."), "Todo");
    }

    fn file(path: &str) -> String {
        format!("/api/v1/notes/Work/file?path={}", path.replace(' ', "%20").replace('/', "%2F"))
    }

    #[test]
    fn todos_are_added_changed_moved_and_deleted_in_the_notes() {
        let (addr, code, data) = start_in("todos");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let auth = bearer(&owner["token"]);
        let h = [("Authorization", auth.as_str())];
        call(&addr, "POST", "/api/v1/notes", &h, Some(json!({ "name": "Work" })));
        raw(&addr, "PUT", &(file("Plans.md") + "&base=0"), &auth, b"---\ntitle: Plans\n---\n- [ ] Send the invoice #task due:2026-12-01 priority:high\n  Ask for the PO first\n- [ ] not a todo\n");

        let (_, _, got) = call(&addr, "GET", "/api/v1/notes/Work/todos", &h, None);
        assert_eq!(got["todos"].as_array().unwrap().len(), 1, "only tasks with a todo tag");
        let t = &got["todos"][0];
        assert_eq!((t["note"].as_str(), t["line"].as_u64(), t["notes"].as_str(), t["priority"].as_u64(), t["due"].as_str()), (Some("Plans"), Some(3), Some("Ask for the PO first"), Some(3), Some("2026-12-01")));

        // One line and Enter: a note of its own in the todos folder, made then.
        let (s, _, made) = call(&addr, "POST", "/api/v1/notes/Work/todos", &h, Some(json!({ "title": "Buy milk" })));
        assert_eq!((s, made["todo"]["path"].as_str()), (200, Some("todos/Buy milk.md")));
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::read_to_string(home.join("notes/Work/todos/Buy milk.md")).unwrap(), "- [ ] Buy milk #task\n");
        let (_, _, again) = call(&addr, "POST", "/api/v1/notes/Work/todos", &h, Some(json!({ "title": "Buy milk", "folder": "Inbox/Errands", "tags": ["#home", "bad tag"], "due": "2026-12-05", "priority": 1, "notes": "Oat\n\n2 litres" })));
        assert_eq!(again["todo"]["path"], "Inbox/Errands/Buy milk.md", "the folder Preferences sets");
        assert_eq!(std::fs::read_to_string(home.join("notes/Work/Inbox/Errands/Buy milk.md")).unwrap(), "- [ ] Buy milk #task #home due:2026-12-05 priority:low\n  Oat\n  2 litres\n");
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/todos", &h, Some(json!({ "title": "Buy milk" }))).2["todo"]["path"], "todos/Buy milk 2.md", "a name taken gets a number");
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/todos", &h, Some(json!({ "title": "x", "folder": "" }))).2["todo"]["path"], "x.md", "the top of the vault");
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/todos", &h, Some(json!({ "title": " " }))).0, 400);
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/todos", &h, Some(json!({ "title": "a", "due": "Friday" }))).0, 400);
        assert_eq!(call(&addr, "POST", "/api/v1/notes/Work/todos", &h, Some(json!({ "title": "a", "folder": "../up" }))).0, 400);
        // Added to a note: at its end.
        let (_, _, into) = call(&addr, "POST", "/api/v1/notes/Work/todos", &h, Some(json!({ "title": "Book a room", "path": "Plans.md" })));
        assert_eq!(into["todo"]["line"], 6);

        // A tick changes only the box; an edit the rest, notes included.
        let tick = json!({ "path": "Plans.md", "line": 3, "raw": "- [ ] Send the invoice #task due:2026-12-01 priority:high", "mark": "x" });
        assert_eq!(call(&addr, "PUT", "/api/v1/notes/Work/todos", &h, Some(tick.clone())).0, 200);
        assert_eq!(call(&addr, "PUT", "/api/v1/notes/Work/todos", &h, Some(tick)).0, 409, "a line that changed isn't guessed at");
        let (s, _, ed) = call(&addr, "PUT", "/api/v1/notes/Work/todos", &h, Some(json!({ "path": "Plans.md", "line": 3, "raw": "- [x] Send the invoice #task due:2026-12-01 priority:high", "title": "Send the invoice to Sam", "notes": "PO 4471", "tags": ["work"], "due": "", "priority": 2 })));
        assert_eq!(s, 200);
        assert_eq!(std::fs::read_to_string(home.join("notes/Work/Plans.md")).unwrap(), "---\ntitle: Plans\n---\n- [x] Send the invoice to Sam #task #work priority:medium\n  PO 4471\n- [ ] not a todo\n- [ ] Book a room #task\n");
        assert_eq!(ed["undo"][0]["text"].as_str().unwrap().lines().nth(4), Some("  Ask for the PO first"), "the note as it was, to undo");

        // Moved to a note of its own: out of Plans, into the todos folder.
        let (_, _, mv) = call(&addr, "PUT", "/api/v1/notes/Work/todos", &h, Some(json!({ "path": "Plans.md", "line": 6, "raw": "- [ ] Book a room #task", "title": "Book a room", "to": "" })));
        assert_eq!(mv["todo"]["path"], "todos/Book a room.md");
        assert!(!std::fs::read_to_string(home.join("notes/Work/Plans.md")).unwrap().contains("Book a room"));
        // Deleted: its note of its own goes to the trash, and the answer can bring it back.
        let (s, _, del) = call(&addr, "DELETE", "/api/v1/notes/Work/todos?path=todos%2FBook%20a%20room.md&line=0&raw=-%20%5B%20%5D%20Book%20a%20room%20%23task", &h, None);
        assert_eq!(s, 200);
        assert!(!home.join("notes/Work/todos/Book a room.md").exists());
        let undo = &del["undo"][0];
        let back = format!("{}&base={}", file("todos/Book a room.md"), undo["version"]);
        assert_eq!(raw(&addr, "PUT", &back, &auth, undo["text"].as_str().unwrap().as_bytes()).0, 200);
        assert_eq!(std::fs::read_to_string(home.join("notes/Work/todos/Book a room.md")).unwrap(), "- [ ] Book a room #task\n");
        // A todo deleted from a note of the person's own leaves the rest of it.
        call(&addr, "DELETE", "/api/v1/notes/Work/todos?path=Plans.md&line=3&raw=-%20%5Bx%5D%20Send%20the%20invoice%20to%20Sam%20%23task%20%23work%20priority%3Amedium", &h, None);
        assert_eq!(std::fs::read_to_string(home.join("notes/Work/Plans.md")).unwrap(), "---\ntitle: Plans\n---\n- [ ] not a todo\n");
        // Rivet memories hold no todos.
        assert_eq!(call(&addr, "GET", "/api/v1/notes/Rivet%20memories/todos", &h, None).0, 404);
        let _ = std::fs::remove_dir_all(&data);
    }
}
