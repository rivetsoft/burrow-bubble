//! The MCP endpoint, /mcp: AI agents read and change the person's data through tools, with
//! MCP's Streamable HTTP transport (each request a JSON-RPC message, each answer plain JSON).
//! An agent signs in as agents.rs has it, and each tool needs a right the person ticked. Notes
//! are first: an agent's change is written through the same code a device's sync uses, so Rivet
//! Notes takes it like another device's edit, merged or kept as a conflict copy, never lost.
//! An agent reaches only the vaults the person lets AI read (ai.rs): every tool that names a
//! vault, and every list across vaults, asks first, and a vault hidden from AI is answered with a
//! sentence the agent can pass on, saying where to turn it on.

use crate::agents::{Agent, agent_of, origin, preflight, with_cors};
use crate::ai;
use crate::auth::Cloud;
use crate::http::{App, lock_cloud};
use crate::notes::{Held, Put, has_vault, hold, path_ok, row, summary, vault_dir};
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::post;
use rusqlite::params;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::Mutex;

/// The protocol versions this server speaks, newest first.
const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];
/// Calls an agent may make in a minute.
const PER_MINUTE: u32 = 120;
/// The most results a list or search gives.
const MAX_RESULTS: usize = 200;

static CALLS: Mutex<Option<HashMap<String, (i64, u32)>>> = Mutex::new(None);

pub fn routes() -> Router<App> {
    Router::new().route("/mcp", post(rpc).get(no_stream).delete(no_stream).options(preflight)).layer(axum::extract::DefaultBodyLimit::max(4 * 1024 * 1024))
}

/// This server answers each request on its own, with no stream to open or session to end.
async fn no_stream() -> Response {
    with_cors((StatusCode::METHOD_NOT_ALLOWED, [(header::ALLOW, "POST")]).into_response())
}

fn unauthorized(headers: &HeaderMap) -> Response {
    let meta = format!("Bearer resource_metadata=\"{}/.well-known/oauth-protected-resource\"", origin(headers));
    let mut res = (StatusCode::UNAUTHORIZED, Json(json!({ "error": "Sign in to this Burrow Bubble server to use its tools." }))).into_response();
    res.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_str(&meta).unwrap_or(HeaderValue::from_static("Bearer")));
    with_cors(res)
}

fn too_many(agent: &str) -> bool {
    let minute = crate::http::now() / 60;
    let mut calls = CALLS.lock().unwrap_or_else(|e| e.into_inner());
    let map = calls.get_or_insert_with(HashMap::new);
    map.retain(|_, (m, _)| *m == minute);
    let n = map.entry(agent.to_string()).or_insert((minute, 0));
    n.1 += 1;
    n.1 > PER_MINUTE
}

async fn rpc(State(app): State<App>, headers: HeaderMap, body: Bytes) -> Response {
    let Some(token) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(str::trim) else { return unauthorized(&headers) };
    let Some(agent) = agent_of(&lock_cloud(&app.cloud), token) else { return unauthorized(&headers) };
    if too_many(&agent.id) {
        return with_cors((StatusCode::TOO_MANY_REQUESTS, Json(json!({ "error": format!("At most {PER_MINUTE} calls a minute. Try again in a minute.") }))).into_response());
    }
    let Ok(msg) = serde_json::from_slice::<Value>(&body) else { return with_cors(Json(fail(Value::Null, -32700, "That isn't JSON.")).into_response()) };
    // Tools read and write files, so a request is answered off the async workers.
    let answered = tokio::task::spawn_blocking(move || {
        let answers: Vec<Value> = match &msg {
            Value::Array(batch) => batch.iter().filter_map(|m| one(&app, &agent, m)).collect(),
            m => one(&app, &agent, m).into_iter().collect(),
        };
        (msg.is_array(), answers)
    })
    .await;
    let Ok((batch, answers)) = answered else { return with_cors(StatusCode::INTERNAL_SERVER_ERROR.into_response()) };
    with_cors(match (batch, answers.len()) {
        (_, 0) => StatusCode::ACCEPTED.into_response(),
        (false, _) => Json(answers.into_iter().next().expect("one answer")).into_response(),
        (true, _) => Json(Value::Array(answers)).into_response(),
    })
}

fn fail(id: Value, code: i64, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } })
}

/// One JSON-RPC message; a notification gets no answer.
fn one(app: &App, agent: &Agent, m: &Value) -> Option<Value> {
    let id = m.get("id").cloned()?;
    let method = m["method"].as_str().unwrap_or_default();
    let result = match method {
        "initialize" => {
            let asked = m["params"]["protocolVersion"].as_str().unwrap_or_default();
            let version = VERSIONS.iter().find(|v| **v == asked).unwrap_or(&VERSIONS[0]);
            json!({
                "protocolVersion": version,
                "capabilities": { "tools": { "listChanged": false } },
                "serverInfo": { "name": "burrow-bubble", "title": "Burrow Bubble", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "The person's own data on their Burrow Bubble server. Notes are Markdown files in vaults, the same files Rivet Notes shows on their computers; a change you make reaches those computers within seconds.",
            })
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools_for(&lock_cloud(&app.cloud), agent) }),
        "tools/call" => {
            let name = m["params"]["name"].as_str().unwrap_or_default();
            let args = m["params"]["arguments"].clone();
            if !tools_for(&lock_cloud(&app.cloud), agent).iter().any(|t| t["name"] == name) {
                return Some(fail(id, -32602, &format!("There's no tool {name} for this agent.")));
            }
            let answer = if READS_MANY.contains(&name) { read_many(&app.cloud, agent, name, &args) } else { call(&app.cloud, agent, name, &args) };
            match answer {
                Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
                Err(e) => json!({ "content": [{ "type": "text", "text": e }], "isError": true }),
            }
        }
        _ => return Some(fail(id, -32601, &format!("This server has no method {method}."))),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn tool(name: &str, title: &str, description: &str, props: Value, required: &[&str], read_only: bool) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": description,
        "inputSchema": { "type": "object", "properties": props, "required": required },
        "annotations": { "readOnlyHint": read_only, "destructiveHint": false, "idempotentHint": read_only, "openWorldHint": false },
    })
}

/// The tools an agent's rights allow, for the apps whose data is on the server.
fn tools_for(cloud: &Cloud, agent: &Agent) -> Vec<Value> {
    let has_vaults = cloud.db().query_row("SELECT 1 FROM note_vaults WHERE instance = ?1 LIMIT 1", [&agent.instance], |_| Ok(())).is_ok();
    let mut out = Vec::new();
    if !has_vaults {
        return out;
    }
    let vault = json!({ "type": "string", "description": "The vault's name, as notes_list_vaults gives it." });
    let path = json!({ "type": "string", "description": "The note's place in the vault, such as \"Projects/Plan.md\"." });
    if agent.may("notes:read") {
        out.push(tool("notes_list_vaults", "List vaults", "The person's Rivet Notes vaults on the server, with how many notes each has.", json!({}), &[], true));
        out.push(tool("notes_list", "List notes", "The notes in a vault (or one folder of it), newest first, with their titles and tags.", json!({ "vault": vault, "folder": { "type": "string", "description": "Only notes in this folder, such as \"Projects\"." } }), &["vault"], true));
        out.push(tool("notes_read", "Read a note", "A note's Markdown text.", json!({ "vault": vault, "path": path }), &["vault", "path"], true));
        out.push(tool(
            "notes_search",
            "Search notes",
            "Notes whose title, tags or text have every word of the query, in one vault or all of them.",
            json!({ "query": { "type": "string" }, "vault": vault, "tag": { "type": "string", "description": "Only notes with this tag, without #." } }),
            &["query"],
            true,
        ));
        out.push(tool("notes_open_tasks", "Open todos", "Todos not ticked yet (\"- [ ]\" lines), with the note and line each is on.", json!({ "vault": vault }), &[], true));
        out.push(tool("notes_backlinks", "Backlinks", "The notes that link to a note, by [[its name]] or a Markdown link.", json!({ "vault": vault, "path": path }), &["vault", "path"], true));
    }
    if agent.may("notes:change") {
        out.push(tool("notes_create", "Create a note", "Makes a new note. Its path ends in .md; folders are made as needed.", json!({ "vault": vault, "path": path, "text": { "type": "string", "description": "The note's Markdown." } }), &["vault", "path", "text"], false));
        out.push(tool(
            "notes_edit",
            "Edit a note",
            "Replaces a note's text, or only what's under one heading (to the next heading of the same level or higher) when section is given.",
            json!({ "vault": vault, "path": path, "text": { "type": "string" }, "section": { "type": "string", "description": "The heading's words, without #." } }),
            &["vault", "path", "text"],
            false,
        ));
        out.push(tool("notes_move", "Move or rename a note", "Moves a note to a new path in the same vault. Links to it in other notes aren't changed.", json!({ "vault": vault, "path": path, "to": { "type": "string" } }), &["vault", "path", "to"], false));
        out.push(tool("notes_add_task", "Add a todo", "Adds \"- [ ] text\" at the end of a note.", json!({ "vault": vault, "path": path, "text": { "type": "string" } }), &["vault", "path", "text"], false));
        out.push(tool(
            "notes_tick_task",
            "Tick a todo",
            "Ticks the todo whose text matches (or unticks it with done: false).",
            json!({ "vault": vault, "path": path, "task": { "type": "string", "description": "The todo's words." }, "done": { "type": "boolean" } }),
            &["vault", "path", "task"],
            false,
        ));
    }
    out
}

fn arg(args: &Value, k: &str) -> Result<String, String> {
    args[k].as_str().map(str::to_string).ok_or_else(|| format!("Give {k}."))
}

fn vault_of(cloud: &Cloud, agent: &Agent, args: &Value) -> Result<String, String> {
    let v = arg(args, "vault")?;
    has_vault(cloud.db(), &agent.instance, &v).map_err(|_| format!("There's no vault called {v}. notes_list_vaults lists them."))?;
    if !ai::allowed(cloud.db(), &cloud.data, &agent.instance, "notes", &v) {
        return Err(ai::refused(cloud, &agent.instance, &format!("the AI agent {}", agent.name), "notes", &v));
    }
    Ok(v)
}

/// The person's vaults AI may read, and how many it may not.
fn vaults(cloud: &Cloud, agent: &Agent) -> Result<(Vec<String>, usize), String> {
    let mut stmt = cloud.db().prepare("SELECT name FROM note_vaults WHERE instance = ?1 ORDER BY name COLLATE NOCASE").map_err(|e| e.to_string())?;
    let all: Vec<String> = stmt.query_map([&agent.instance], |r| r.get(0)).map_err(|e| e.to_string())?.filter_map(Result::ok).collect();
    let open: Vec<String> = all.iter().filter(|v| ai::allowed(cloud.db(), &cloud.data, &agent.instance, "notes", v)).cloned().collect();
    let hidden = all.len() - open.len();
    Ok((open, hidden))
}

/// An answer across every vault, with a line saying how many vaults AI can't see.
fn with_hidden(text: String, cloud: &Cloud, agent: &Agent, across: bool) -> Result<String, String> {
    let hidden = if across { vaults(cloud, agent)?.1 } else { 0 };
    Ok(match ai::hidden("notes", hidden) {
        Some(line) => format!("{text}\n\n{line}"),
        None => text,
    })
}

fn note_path(args: &Value, k: &str) -> Result<String, String> {
    let p = arg(args, k)?.trim_start_matches('/').to_string();
    if !path_ok(&p) || !p.to_ascii_lowercase().ends_with(".md") {
        return Err(format!("{p} isn't a note's place: a path in the vault ending in .md, with no part starting with a dot."));
    }
    Ok(p)
}

/// A note's text and version, if it's there.
fn read(cloud: &mut Held, agent: &Agent, vault: &str, path: &str) -> Result<(String, i64), String> {
    match row(cloud.db(), &agent.instance, vault, path).map_err(|_| "The server couldn't read its records.".to_string())? {
        Some((v, _, false)) => Ok((cloud.text(path).map_err(|_| format!("{path} isn't text."))?, v)),
        _ => Err(format!("There's no note {path} in {vault}.")),
    }
}

fn save(cloud: &mut Held, agent: &Agent, vault: &str, path: &str, base: i64, text: String) -> Result<String, String> {
    match cloud.put(path, base, text.into_bytes(), &format!("agent:{}", agent.id)).map_err(|_| "The server couldn't save it.".to_string())? {
        Put::Saved { .. } => Ok(format!("Saved {path} in {vault}. Rivet Notes shows it on the person's computers once they sync.")),
        Put::Conflict(_) => Err(format!("{path} changed while this was being saved. Read it again and redo the change.")),
    }
}

/// Where the notes of the vaults asked for are: each one's vault, its place in it and its file.
fn places(cloud: &Cloud, agent: &Agent, vault: Option<&str>) -> Result<Vec<(String, String, std::path::PathBuf)>, String> {
    let mut stmt = cloud.db().prepare("SELECT vault, path FROM note_files WHERE instance = ?1 AND (?2 IS NULL OR vault = ?2) AND deleted = 0 AND path LIKE '%.md' ORDER BY modified DESC, path LIMIT 5000").map_err(|e| e.to_string())?;
    let open = vaults(cloud, agent)?.0;
    let rows: Vec<(String, String)> = stmt.query_map(params![agent.instance, vault], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|e| e.to_string())?.filter_map(Result::ok).filter(|(v, _)| open.contains(v)).collect();
    Ok(rows.into_iter().map(|(v, p)| (vault_dir(&cloud.data, &agent.instance, &v).join(&p), v, p)).map(|(file, v, p)| (v, p, file)).collect())
}

/// The tools that read every note of a vault, or of all of them.
const READS_MANY: &[&str] = &["notes_list", "notes_search", "notes_open_tasks", "notes_backlinks"];

/// One of [`READS_MANY`]. The server's lock is held to check the vault and read its records,
/// then let go while the notes' files are read, so a search through a big vault never holds up
/// anyone else's requests.
fn read_many(shared: &crate::http::Shared, agent: &Agent, name: &str, args: &Value) -> Result<String, String> {
    let (vault, places) = {
        let cloud = lock_cloud(shared);
        let vault = if args["vault"].is_string() || matches!(name, "notes_list" | "notes_backlinks") { Some(vault_of(&cloud, agent, args)?) } else { None };
        let places = places(&cloud, agent, vault.as_deref())?;
        (vault, places)
    };
    let notes = places.into_iter().map(|(v, p, file)| (v, p, std::fs::read_to_string(file).unwrap_or_default()));
    let text = match name {
        "notes_list" => {
            let folder = args["folder"].as_str().map(|f| format!("{}/", f.trim_matches('/')));
            let list: Vec<Value> = notes
                .filter(|(_, p, _)| folder.as_ref().is_none_or(|f| p.starts_with(f.as_str())))
                .take(MAX_RESULTS)
                .map(|(_, p, t)| {
                    let (title, _, tags) = summary(&p, &t);
                    json!({ "path": p, "title": title, "tags": tags })
                })
                .collect();
            return Ok(pretty(json!(list)));
        }
        "notes_search" => {
            let words: Vec<String> = arg(args, "query")?.to_lowercase().split_whitespace().map(String::from).collect();
            let tag = args["tag"].as_str().map(|t| t.trim_start_matches('#').to_lowercase());
            let found: Vec<Value> = notes
                .filter_map(|(v, p, t)| {
                    let (title, snippet, tags) = summary(&p, &t);
                    let hay = format!("{title}\n{}\n{t}", tags.join(" ")).to_lowercase();
                    (words.iter().all(|w| hay.contains(w.as_str())) && tag.as_ref().is_none_or(|g| tags.iter().any(|x| x.to_lowercase() == *g))).then(|| json!({ "vault": v, "path": p, "title": title, "snippet": snippet, "tags": tags }))
                })
                .take(MAX_RESULTS)
                .collect();
            if found.is_empty() { "No notes match.".into() } else { pretty(json!(found)) }
        }
        "notes_open_tasks" => {
            let tasks: Vec<Value> = notes.flat_map(|(v, p, t)| t.lines().enumerate().filter_map(|(i, l)| l.trim_start().strip_prefix("- [ ]").map(|task| json!({ "vault": v, "path": p, "line": i + 1, "task": task.trim() }))).collect::<Vec<_>>()).take(MAX_RESULTS * 2).collect();
            if tasks.is_empty() { "No open todos.".into() } else { pretty(json!(tasks)) }
        }
        _ => {
            let path = note_path(args, "path")?;
            let stem = path.rsplit('/').next().unwrap_or(&path).trim_end_matches(".md").to_lowercase();
            let wiki = [format!("[[{stem}]]"), format!("[[{stem}|"), format!("[[{stem}#")];
            let md = [format!("]({})", path.to_lowercase()), format!("]({})", path.to_lowercase().replace(' ', "%20"))];
            let links: Vec<Value> = notes
                .filter(|(_, p, t)| {
                    *p != path && {
                        let low = t.to_lowercase();
                        wiki.iter().chain(md.iter()).any(|l| low.contains(l.as_str()))
                    }
                })
                .map(|(_, p, t)| json!({ "path": p, "title": summary(&p, &t).0 }))
                .collect();
            return Ok(if links.is_empty() { format!("No notes link to {path}.") } else { pretty(json!(links)) });
        }
    };
    with_hidden(text, &lock_cloud(shared), agent, vault.is_none())
}

fn pretty(v: Value) -> String {
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

/// The heading's level and words, for a Markdown heading line.
fn heading(line: &str) -> Option<(usize, &str)> {
    let level = line.bytes().take_while(|b| *b == b'#').count();
    (1..=6).contains(&level).then(|| line[level..].strip_prefix(' ').map(str::trim)).flatten().map(|w| (level, w))
}

/// Puts `text` under the heading `section`, up to the next heading at its level or higher.
fn replace_section(note: &str, section: &str, text: &str) -> Option<String> {
    let lines: Vec<&str> = note.split_inclusive('\n').collect();
    let start = lines.iter().position(|l| heading(l.trim_end()).is_some_and(|(_, w)| w.eq_ignore_ascii_case(section.trim().trim_start_matches('#').trim())))?;
    let level = heading(lines[start].trim_end())?.0;
    let end = lines.iter().enumerate().skip(start + 1).find(|(_, l)| heading(l.trim_end()).is_some_and(|(n, _)| n <= level)).map_or(lines.len(), |(i, _)| i);
    let mut body = text.trim_end_matches('\n').to_string();
    body.push('\n');
    if end < lines.len() {
        body.push('\n');
    }
    Some(format!("{}{body}{}", lines[..=start].concat(), lines[end..].concat()))
}

/// One of the tools that read or change one note. The note's vault is held for the whole of it,
/// so a change is made to the text it read; the server's lock is let go around each file.
fn call(shared: &crate::http::Shared, agent: &Agent, name: &str, args: &Value) -> Result<String, String> {
    if name == "notes_list_vaults" {
        let cloud = &lock_cloud(shared);
        return {
            let mut stmt = cloud.db().prepare("SELECT v.name, (SELECT COUNT(*) FROM note_files f WHERE f.instance = v.instance AND f.vault = v.name AND f.deleted = 0 AND f.path LIKE '%.md') FROM note_vaults v WHERE v.instance = ?1 ORDER BY v.name COLLATE NOCASE").map_err(|e| e.to_string())?;
            let open = vaults(cloud, agent)?.0;
            let list: Vec<Value> = stmt.query_map([&agent.instance], |r| Ok(json!({ "vault": r.get::<_, String>(0)?, "notes": r.get::<_, i64>(1)? }))).map_err(|e| e.to_string())?.filter_map(Result::ok).filter(|v| open.iter().any(|o| v["vault"] == o.as_str())).collect();
            with_hidden(if list.is_empty() { "No vaults AI can read.".into() } else { pretty(json!(list)) }, cloud, agent, true)
        };
    }
    if !["notes_read", "notes_create", "notes_edit", "notes_move", "notes_add_task", "notes_tick_task"].contains(&name) {
        return Err(format!("There's no tool {name}."));
    }
    let vault = vault_of(&lock_cloud(shared), agent, args)?;
    let cloud = &mut hold(shared, &agent.instance, &vault).map_err(|_| format!("There's no vault called {vault}. notes_list_vaults lists them."))?;
    match name {
        "notes_read" => Ok(read(cloud, agent, &vault, &note_path(args, "path")?)?.0),
        "notes_create" => {
            let path = note_path(args, "path")?;
            if read(cloud, agent, &vault, &path).is_ok() {
                return Err(format!("{path} is there already. Use notes_edit to change it."));
            }
            let base = row(cloud.db(), &agent.instance, &vault, &path).ok().flatten().map_or(0, |r| r.0);
            save(cloud, agent, &vault, &path, base, arg(args, "text")?)
        }
        "notes_edit" => {
            let path = note_path(args, "path")?;
            let (now, v) = read(cloud, agent, &vault, &path)?;
            let text = arg(args, "text")?;
            let new = match args["section"].as_str() {
                Some(s) => replace_section(&now, s, &text).ok_or_else(|| format!("{path} has no heading \"{s}\"."))?,
                None => text,
            };
            save(cloud, agent, &vault, &path, v, new)
        }
        "notes_move" => {
            let (from, to) = (note_path(args, "path")?, note_path(args, "to")?);
            let (text, v) = read(cloud, agent, &vault, &from)?;
            if read(cloud, agent, &vault, &to).is_ok() {
                return Err(format!("{to} is there already."));
            }
            let base = row(cloud.db(), &agent.instance, &vault, &to).ok().flatten().map_or(0, |r| r.0);
            save(cloud, agent, &vault, &to, base, text)?;
            cloud.delete(&from, v, &format!("agent:{}", agent.id)).map_err(|_| "The server couldn't remove the old note.".to_string())?.map_err(|_| format!("{from} changed while it was moved; both are kept."))?;
            Ok(format!("Moved {from} to {to} in {vault}."))
        }
        "notes_add_task" => {
            let path = note_path(args, "path")?;
            let (mut now, v) = read(cloud, agent, &vault, &path)?;
            if !now.is_empty() && !now.ends_with('\n') {
                now.push('\n');
            }
            now.push_str(&format!("- [ ] {}\n", arg(args, "text")?.trim().replace('\n', " ")));
            save(cloud, agent, &vault, &path, v, now)
        }
        "notes_tick_task" => {
            let path = note_path(args, "path")?;
            let (now, v) = read(cloud, agent, &vault, &path)?;
            let done = args["done"].as_bool().unwrap_or(true);
            let want = arg(args, "task")?.to_lowercase();
            let (from, to) = if done { ("- [ ]", "- [x]") } else { ("- [x]", "- [ ]") };
            let lines: Vec<&str> = now.split_inclusive('\n').collect();
            let hits: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| l.trim_start().strip_prefix(from).is_some_and(|t| t.trim().to_lowercase().contains(want.trim()))).map(|(i, _)| i).collect();
            let exact = hits.iter().copied().filter(|i| lines[*i].trim_start()[from.len()..].trim().to_lowercase() == want.trim()).collect::<Vec<_>>();
            let i = match (exact.as_slice(), hits.as_slice()) {
                ([i], _) | (_, [i]) => *i,
                (_, []) => return Err(format!("No {} todo in {path} matches \"{want}\".", if done { "open" } else { "ticked" })),
                _ => return Err(format!("{} todos in {path} match \"{want}\". Give more of the todo's words.", hits.len())),
            };
            let mut out: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
            out[i] = out[i].replacen(from, to, 1);
            save(cloud, agent, &vault, &path, v, out.concat())
        }
        _ => Err(format!("There's no tool {name}.")),
    }
}

#[cfg(test)]
mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use serde_json::{Value, json};

    #[test]
    fn a_section_is_replaced_up_to_the_next_heading_at_its_level() {
        let note = "# Trip\n\n## Flights\n- Book seats\n\n## Packing\n- Charger\n";
        assert_eq!(super::replace_section(note, "flights", "- Book seats by the window").unwrap(), "# Trip\n\n## Flights\n- Book seats by the window\n\n## Packing\n- Charger\n");
        assert_eq!(super::replace_section(note, "## Packing", "- Charger\n- Passport\n").unwrap(), "# Trip\n\n## Flights\n- Book seats\n\n## Packing\n- Charger\n- Passport\n");
        assert!(super::replace_section(note, "Hotel", "x").is_none());
    }

    /// A form-encoded POST, as OAuth's token request is.
    fn form_post(addr: &str, path: &str, body: &str) -> (u16, Value) {
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        s.write_all(format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
        let mut reply = String::new();
        s.read_to_string(&mut reply).unwrap();
        let (head, body) = reply.split_once("\r\n\r\n").unwrap();
        (head[9..12].parse().unwrap(), serde_json::from_str(body).unwrap_or(Value::Null))
    }

    fn rpc(addr: &str, auth: &str, method: &str, params: Value) -> (u16, Value) {
        let (s, _, b) = call(addr, "POST", "/mcp", &[("Authorization", auth)], Some(json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params })));
        (s, b)
    }

    fn tool(addr: &str, auth: &str, name: &str, args: Value) -> (bool, String) {
        let (_, b) = rpc(addr, auth, "tools/call", json!({ "name": name, "arguments": args }));
        (b["error"].is_object() || b["result"]["isError"].as_bool().unwrap_or(false), b["result"]["content"][0]["text"].as_str().or(b["error"]["message"].as_str()).unwrap_or_default().to_string())
    }

    /// A search that is still reading a vault's files holds nobody else up: the note here is a
    /// pipe nothing has written to yet, so the search waits on it for as long as the test likes.
    #[test]
    fn a_search_reading_a_big_vault_holds_up_no_other_request() {
        let (addr, code, data) = start_in("mcp-lock");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let me = bearer(&owner["token"]);
        let (_, _, agent) = call(&addr, "POST", "/api/v1/agents", &[("Authorization", &me)], Some(json!({ "name": "Claude", "rights": ["notes:read", "notes:change"] })));
        let agent = format!("Bearer {}", agent["token"].as_str().unwrap());
        call(&addr, "POST", "/api/v1/notes", &[("Authorization", &me)], Some(json!({ "name": "Work" })));
        call(&addr, "PUT", "/api/v1/ai/notes/Work", &[("Authorization", &me)], Some(json!({ "on": true })));
        assert!(!tool(&addr, &agent, "notes_create", json!({ "vault": "Work", "path": "Slow.md", "text": "x" })).0);
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        let note = home.join("notes/Work/Slow.md");
        std::fs::remove_file(&note).unwrap();
        assert!(std::process::Command::new("mkfifo").arg(&note).status().unwrap().success());

        let (a, g) = (addr.clone(), agent.clone());
        let search = std::thread::spawn(move || tool(&a, &g, "notes_search", json!({ "query": "lisbon" })));
        std::thread::sleep(std::time::Duration::from_millis(300));
        let (tx, rx) = std::sync::mpsc::channel();
        let (a, m) = (addr.clone(), me.clone());
        std::thread::spawn(move || tx.send(call(&a, "GET", "/api/v1/me", &[("Authorization", &m)], None).0));
        let answered = rx.recv_timeout(std::time::Duration::from_secs(5));
        // Lets the search finish, whatever happened.
        std::fs::write(&note, "A week in Lisbon.\n").unwrap();
        assert_eq!(answered, Ok(200), "another request waited for the search");
        let (failed, found) = search.join().unwrap();
        assert!(!failed && found.contains("Slow.md"), "{found}");
    }

    #[test]
    fn an_agent_only_gets_the_tools_it_was_given() {
        let (addr, code, data) = start_in("mcp-notes");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let me = bearer(&owner["token"]);
        let post = |a: &str, path: &str, body: Value| call(&addr, "POST", path, &[("Authorization", a)], Some(body));

        // No token: told where to sign in.
        let (s, head, _) = call(&addr, "POST", "/mcp", &[], Some(json!({ "jsonrpc": "2.0", "id": 1, "method": "ping" })));
        assert_eq!(s, 401);
        assert!(head.to_ascii_lowercase().contains("www-authenticate: bearer resource_metadata=\"http://"), "{head}");

        let (s, _, reader) = post(&me, "/api/v1/agents", json!({ "name": "Reader", "rights": ["notes:read"] }));
        assert_eq!(s, 201);
        let reader = format!("Bearer {}", reader["token"].as_str().unwrap());
        let (_, _, writer) = post(&me, "/api/v1/agents", json!({ "name": "Claude", "rights": ["notes:read", "notes:change"] }));
        let writer = format!("Bearer {}", writer["token"].as_str().unwrap());
        // An agent's token opens nothing but /mcp.
        assert_eq!(call(&addr, "GET", "/api/v1/devices", &[("Authorization", &reader)], None).0, 401);

        let (_, init) = rpc(&addr, &reader, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "test", "version": "1" } }));
        assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
        assert_eq!(rpc(&addr, &reader, "tools/list", json!({})).1["result"]["tools"], json!([]), "no vaults on the server, no notes tools");

        // A vault synced from a computer, with a note.
        post(&me, "/api/v1/notes", json!({ "name": "Work" }));
        call(&addr, "PUT", "/api/v1/ai/notes/Work", &[("Authorization", &me)], Some(json!({ "on": true })));
        let note = "# Trip\n\n## Flights\n- [ ] Book seats\n\n## Packing\n- [ ] Charger\n";
        let names = |a: &str| rpc(&addr, a, "tools/list", json!({})).1["result"]["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert!(names(&reader).contains(&"notes_read".to_string()) && !names(&reader).contains(&"notes_edit".to_string()));
        assert!(names(&writer).contains(&"notes_edit".to_string()));
        assert!(tool(&addr, &reader, "notes_create", json!({ "vault": "Work", "path": "x.md", "text": "x" })).0, "a reader can't write");

        assert!(!tool(&addr, &writer, "notes_create", json!({ "vault": "Work", "path": "Plans/Trip.md", "text": note })).0);
        assert!(tool(&addr, &writer, "notes_create", json!({ "vault": "Work", "path": "Plans/Trip.md", "text": "again" })).1.contains("is there already"));
        assert!(tool(&addr, &writer, "notes_create", json!({ "vault": "Work", "path": "../escape.md", "text": "x" })).0);
        assert!(!tool(&addr, &writer, "notes_edit", json!({ "vault": "Work", "path": "Plans/Trip.md", "section": "Packing", "text": "- [ ] Charger\n- [ ] Passport" })).0);
        assert!(!tool(&addr, &writer, "notes_tick_task", json!({ "vault": "Work", "path": "Plans/Trip.md", "task": "book seats" })).0);
        tool(&addr, &writer, "notes_add_task", json!({ "vault": "Work", "path": "Plans/Trip.md", "text": "Print the tickets" }));
        let text = tool(&addr, &reader, "notes_read", json!({ "vault": "Work", "path": "Plans/Trip.md" })).1;
        assert_eq!(text, "# Trip\n\n## Flights\n- [x] Book seats\n\n## Packing\n- [ ] Charger\n- [ ] Passport\n- [ ] Print the tickets\n");
        let home = std::fs::read_dir(data.join("instances")).unwrap().next().unwrap().unwrap().path();
        assert_eq!(std::fs::read_to_string(home.join("notes/Work/Plans/Trip.md")).unwrap(), text, "a plain file, like a device's");
        assert!(tool(&addr, &reader, "notes_open_tasks", json!({})).1.contains("Passport"));
        assert!(tool(&addr, &reader, "notes_search", json!({ "query": "PASSPORT trip" })).1.contains("Plans/Trip.md"));

        // A computer syncing sees the agent's change like another device's.
        let (_, _, ch) = call(&addr, "GET", "/api/v1/notes/Work/changes?since=0", &[("Authorization", &me)], None);
        assert!(ch["files"].as_array().unwrap().iter().any(|f| f["path"] == "Plans/Trip.md"));

        tool(&addr, &writer, "notes_create", json!({ "vault": "Work", "path": "Index.md", "text": "See [[Trip]].\n" }));
        assert!(tool(&addr, &reader, "notes_backlinks", json!({ "vault": "Work", "path": "Plans/Trip.md" })).1.contains("Index.md"));
        assert!(!tool(&addr, &writer, "notes_move", json!({ "vault": "Work", "path": "Plans/Trip.md", "to": "Trips/Lisbon.md" })).0);
        assert!(tool(&addr, &reader, "notes_read", json!({ "vault": "Work", "path": "Plans/Trip.md" })).0);
        assert!(data.join("trash").exists(), "the old place goes to the trash");

        // Forgetting an agent ends its token.
        let (_, _, list) = call(&addr, "GET", "/api/v1/agents", &[("Authorization", &me)], None);
        let id = list["agents"].as_array().unwrap().iter().find(|a| a["name"] == "Claude").unwrap()["id"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/agents/{id}"), &[("Authorization", &me)], None).0, 204);
        assert_eq!(rpc(&addr, &writer, "ping", json!({})).0, 401);
        assert_eq!(rpc(&addr, &reader, "ping", json!({})).0, 200);
    }

    #[test]
    fn an_agent_signs_in_with_oauth_and_pkce() {
        let (addr, code, _) = start_in("mcp-oauth");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let me = bearer(&owner["token"]);
        let (_, _, meta) = call(&addr, "GET", "/.well-known/oauth-authorization-server", &[], None);
        assert_eq!(meta["code_challenge_methods_supported"], json!(["S256"]));
        let (s, _, client) = call(&addr, "POST", "/oauth/register", &[], Some(json!({ "client_name": "Claude", "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"] })));
        assert_eq!(s, 201);
        assert_eq!(call(&addr, "POST", "/oauth/register", &[], Some(json!({ "redirect_uris": ["http://evil.example/cb"] }))).0, 400);
        let id = client["client_id"].as_str().unwrap();
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        let query = format!("response_type=code&client_id={id}&redirect_uri=https%3A%2F%2Fclaude.ai%2Fapi%2Fmcp%2Fauth_callback&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256&state=xyz&scope=notes%3Aread%20notes%3Achange");
        let (s, head, _) = call(&addr, "GET", &format!("/oauth/authorize?{query}"), &[], None);
        assert_eq!(s, 302);
        assert!(head.contains(&format!("/approve?{query}")), "{head}");
        let (_, _, asked) = call(&addr, "POST", "/api/v1/agents/request", &[("Authorization", &me)], Some(json!({ "query": query })));
        assert_eq!((asked["name"].as_str(), asked["returns_to"].as_str(), asked["readable"].as_u64()), (Some("Claude"), Some("claude.ai"), Some(0)));
        let (_, _, no) = call(&addr, "POST", "/api/v1/agents/approve", &[("Authorization", &me)], Some(json!({ "query": query, "rights": [], "approve": false })));
        assert_eq!(no["go"], "https://claude.ai/api/mcp/auth_callback?error=access_denied&state=xyz");
        let (_, _, yes) = call(&addr, "POST", "/api/v1/agents/approve", &[("Authorization", &me)], Some(json!({ "query": query, "rights": ["notes:read"], "approve": true })));
        let go = yes["go"].as_str().unwrap();
        let code = go.split("code=").nth(1).unwrap().split('&').next().unwrap().to_string();
        assert!(go.contains("&state=xyz&iss=http"), "{go}");

        let token = |verifier: &str, code: &str| {
            let body = format!("grant_type=authorization_code&code={code}&redirect_uri=https%3A%2F%2Fclaude.ai%2Fapi%2Fmcp%2Fauth_callback&client_id={id}&code_verifier={verifier}");
            form_post(&addr, "/oauth/token", &body)
        };
        assert_eq!(token("wrong-verifier-wrong-verifier-wrong-verifier", &code).0, 400);
        assert_eq!(token(verifier, &code).0, 400, "a code works once, right or wrong");
        let (_, _, yes) = call(&addr, "POST", "/api/v1/agents/approve", &[("Authorization", &me)], Some(json!({ "query": query, "rights": ["notes:read"], "approve": true })));
        let code = yes["go"].as_str().unwrap().split("code=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let (s, got) = token(verifier, &code);
        assert_eq!((s, got["scope"].as_str()), (200, Some("notes:read")));
        let auth = format!("Bearer {}", got["access_token"].as_str().unwrap());
        assert_eq!(rpc(&addr, &auth, "ping", json!({})).1["result"], json!({}));
        let (_, _, list) = call(&addr, "GET", "/api/v1/agents", &[("Authorization", &me)], None);
        assert_eq!((list["agents"][0]["name"].as_str(), list["agents"][0]["made"].as_str()), (Some("Claude"), Some("sign-in")));
    }

    #[test]
    fn an_agent_that_signed_in_can_sign_in_again_with_the_client_id_it_kept() {
        let (addr, code, _, app) = crate::http::tests::start_app("mcp-oauth-again", |r, _| r);
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let me = bearer(&owner["token"]);
        let register = |name: &str| call(&addr, "POST", "/oauth/register", &[], Some(json!({ "client_name": name, "redirect_uris": ["https://claude.ai/api/mcp/auth_callback"] }))).2["client_id"].as_str().unwrap().to_string();
        let query = |id: &str| format!("response_type=code&client_id={id}&redirect_uri=https%3A%2F%2Fclaude.ai%2Fapi%2Fmcp%2Fauth_callback&code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256&scope=notes%3Aread");
        let asks = |id: &str| call(&addr, "GET", &format!("/oauth/authorize?{}", query(id)), &[], None).0;
        let (kept, never) = (register("Claude"), register("Passing by"));
        let (_, _, yes) = call(&addr, "POST", "/api/v1/agents/approve", &[("Authorization", &me)], Some(json!({ "query": query(&kept), "rights": ["notes:read"], "approve": true })));
        let code = yes["go"].as_str().unwrap().split("code=").nth(1).unwrap().split('&').next().unwrap().to_string();
        let body = format!("grant_type=authorization_code&code={code}&redirect_uri=https%3A%2F%2Fclaude.ai%2Fapi%2Fmcp%2Fauth_callback&client_id={kept}&code_verifier=dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        assert_eq!(form_post(&addr, "/oauth/token", &body).0, 200);
        // Two days on, another agent's first connection clears what was never used.
        crate::http::lock_cloud(&app.cloud).db().execute("UPDATE oauth_clients SET created = created - 2 * 24 * 60 * 60", []).unwrap();
        register("Another");
        assert_eq!(asks(&never), 400, "a sign-in app that never got a token is cleared after a day");
        assert_eq!(asks(&kept), 302, "the agent signs in again with the client id it kept");
    }

    #[test]
    fn one_address_registers_only_so_many_sign_in_apps_an_hour() {
        let at = 1_800_000_000;
        assert!((0..20).all(|_| !crate::agents::too_many_registrations("203.0.113.9", at)));
        assert!(crate::agents::too_many_registrations("203.0.113.9", at + 60));
        assert!(!crate::agents::too_many_registrations("203.0.113.10", at + 60), "another address isn't held back");
        assert!(!crate::agents::too_many_registrations("203.0.113.9", at + 3600), "the next hour starts over");
    }
}
