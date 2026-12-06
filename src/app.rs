//! Rivet Cloud's web app: an installable app the server serves at /app/, and at /, /pair,
//! /approve and /join for a browser. It sets the server up, pairs a browser or a phone with a
//! code, and then reads and writes through the same API and event stream as the window, so what
//! a device may do is what its token allows. A wide window gets a ribbon of apps and
//! Preferences; a phone gets tabs. A service worker keeps the app's own files for opening
//! without a connection; it never keeps the person's data or queues a write.

use crate::http::App;
use axum::Router;
use axum::extract::Path as UrlPath;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use std::sync::LazyLock;

/// The app's files: name under /app/, type, and bytes.
const FILES: &[(&str, &str, &[u8])] = &[
    ("", "text/html; charset=utf-8", include_bytes!("app/index.html")),
    ("look.js", "text/javascript; charset=utf-8", include_bytes!("app/look.js")),
    ("app.js", "text/javascript; charset=utf-8", include_bytes!("app/app.js")),
    ("md.js", "text/javascript; charset=utf-8", include_bytes!("app/md.js")),
    ("editor.js", "text/javascript; charset=utf-8", include_bytes!("app/editor.js")),
    ("prefs.js", "text/javascript; charset=utf-8", include_bytes!("app/prefs.js")),
    ("computer-tools.js", "text/javascript; charset=utf-8", include_bytes!("app/computer-tools.js")),
    ("composio.js", "text/javascript; charset=utf-8", include_bytes!("app/composio.js")),
    ("start.js", "text/javascript; charset=utf-8", include_bytes!("app/start.js")),
    ("riveting.js", "text/javascript; charset=utf-8", include_bytes!("app/riveting.js")),
    ("screen.js", "text/javascript; charset=utf-8", include_bytes!("app/screen.js")),
    ("routines.js", "text/javascript; charset=utf-8", include_bytes!("app/routines.js")),
    ("models.js", "text/javascript; charset=utf-8", include_bytes!("app/models.js")),
    ("schemes.js", "text/javascript; charset=utf-8", include_bytes!(concat!(env!("OUT_DIR"), "/schemes.js"))),
    ("todos.js", "text/javascript; charset=utf-8", include_bytes!("app/todos.js")),
    ("board.js", "text/javascript; charset=utf-8", include_bytes!("app/board.js")),
    ("home.js", "text/javascript; charset=utf-8", include_bytes!("app/home.js")),
    ("tree.js", "text/javascript; charset=utf-8", include_bytes!("app/tree.js")),
    ("conflicts.js", "text/javascript; charset=utf-8", include_bytes!("app/conflicts.js")),
    ("contacts.js", "text/javascript; charset=utf-8", include_bytes!("app/contacts.js")),
    ("qr.js", "text/javascript; charset=utf-8", include_bytes!("app/qr.js")),
    ("app.css", "text/css; charset=utf-8", include_bytes!("app/app.css")),
    ("sw.js", "text/javascript; charset=utf-8", include_bytes!("app/sw.js")),
    ("manifest.webmanifest", "application/manifest+json", include_bytes!("app/manifest.webmanifest")),
    ("icon.svg", "image/svg+xml", include_bytes!("../data/rivet-cloud.svg")),
    ("icon-192.png", "image/png", include_bytes!("app/icon-192.png")),
    ("icon-512.png", "image/png", include_bytes!("app/icon-512.png")),
    ("icon-maskable-512.png", "image/png", include_bytes!("app/icon-maskable-512.png")),
    ("apple-touch-icon.png", "image/png", include_bytes!("app/apple-touch-icon.png")),
];

/// The page may load only its own files and talk only to this server. Its `<base>` may point only
/// at this server too.
const POLICY: &str = "default-src 'self'; img-src 'self' data: blob:; style-src 'self'; script-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; base-uri 'self'; form-action 'self'; frame-ancestors 'none'";

/// A digest of every file, written into the service worker: a server with new files has a
/// new worker, which replaces the files the phone kept.
static VERSION: LazyLock<String> = LazyLock::new(|| {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (_, _, bytes) in FILES {
        for b in bytes.iter() {
            h = (h ^ *b as u64).wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{h:016x}")
});

pub fn routes() -> Router<App> {
    Router::new()
        .route("/app", get(|| async { Redirect::permanent("/app/") }))
        .route("/app/", get(|| async { file("") }))
        .route("/app/{name}", get(|UrlPath(name): UrlPath<String>| async move { file(&name) }))
        .route("/app/faces/{name}", get(|UrlPath(name): UrlPath<String>| async move { face(&name) }))
}

/// A Rivet's face, as the window draws it in the sidebar: the pixel snap with its paper shifted
/// to the Rivet's color (`rrggbb.svg`), and its shade a darker step of it.
fn face(name: &str) -> Response {
    let Some(color) = name.strip_suffix(".svg").filter(|c| c.len() == 6).and_then(|c| u32::from_str_radix(c, 16).ok()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let rgb = [(color >> 16) as u8, (color >> 8) as u8, color as u8];
    let hex = |c: [u8; 3]| format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2]);
    const INK: [u8; 3] = [0x24, 0x12, 0x1b];
    let shade = std::array::from_fn(|i| (rgb[i] as f32 + (INK[i] as f32 - rgb[i] as f32) * 0.3).round() as u8);
    let svg = std::str::from_utf8(FACE).expect("the face is text");
    let svg = if hex(rgb) == "#e9dee5" { svg.to_string() } else { svg.replace("#e9dee5", &hex(rgb)).replace("#b09aa2", &hex(shade)) };
    let mut res = svg.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/svg+xml"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("max-age=86400"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    res
}

/// The pixel snap from docs/mascot (which the image's build leaves out), kept here as is.
const FACE: &[u8] = include_bytes!("app/face.svg");

/// The app's page, for the server's own addresses outside /app/. Its `<base>` points its files
/// at /app/.
pub(crate) async fn index() -> Response {
    file("")
}

fn file(name: &str) -> Response {
    let Some((_, kind, bytes)) = FILES.iter().find(|(n, _, _)| *n == name && !(name.is_empty() && !n.is_empty())) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let body: Vec<u8> = if name == "sw.js" { String::from_utf8_lossy(bytes).replace("__VERSION__", &VERSION).into_bytes() } else { bytes.to_vec() };
    let mut res = body.into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(kind));
    // Always asked for again, so a new server's files arrive; the worker serves them offline.
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    if name.is_empty() {
        h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(POLICY));
        h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
        h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_in};
    use serde_json::{Value, json};
    use std::io::{Read, Write};

    /// A GET with the raw body, for files that aren't JSON.
    fn get_raw(addr: &str, path: &str) -> (u16, String, Vec<u8>) {
        let mut s = std::net::TcpStream::connect(addr).unwrap();
        write!(s, "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n").unwrap();
        let mut reply = Vec::new();
        s.read_to_end(&mut reply).unwrap();
        let at = reply.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let head = String::from_utf8_lossy(&reply[..at]).to_string();
        (head[9..12].parse().unwrap(), head, reply[at + 4..].to_vec())
    }

    // The folder tree Notes draws, built from the notes' paths by tree.js, run in Node where it's
    // installed (CI's runners have it); elsewhere the test says so and passes.
    #[test]
    fn notes_folders_are_built_from_their_paths() {
        let script = r#"
            const vm = require("vm");
            const ctx = { document: { addEventListener() {} }, recall: () => null, remember() {}, S: { vault: "Work", notes: { lists: {} } }, out: null };
            vm.createContext(ctx);
            vm.runInContext(process.argv[1], ctx);
            vm.runInContext('const t = ftTree([{ path: "b.md", title: "b" }, { path: "Projects/Site/Launch.md", title: "Launch" }, { path: "Projects/Plan.md", title: "Plan" }, { path: "a.md", title: "A" }, { path: "projects 2/x.md", title: "x" }], ["Projects/Drafts", "New"]); out = JSON.stringify({ top: t.root.folders.map((f) => f.name + ":" + f.count), notes: t.root.notes.map((n) => n.path), projects: t.at["Projects"].folders.map((f) => f.path + ":" + f.count), site: t.at["Projects/Site"].notes.map((n) => n.title), all: t.root.count, parent: [ftParent("a/b/c.md"), ftParent("c.md")], name: ftName("a/b/c.md") });', ctx);
            console.log(ctx.out);
        "#;
        let tree = std::str::from_utf8(include_bytes!("app/tree.js")).unwrap();
        let Ok(run) = std::process::Command::new("node").arg("-e").arg(script).arg(tree).output() else {
            eprintln!("node isn't installed, so the folder tree wasn't checked");
            return;
        };
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let got: Value = serde_json::from_slice(&run.stdout).unwrap();
        assert_eq!(
            got,
            json!({
                "top": ["New:0", "Projects:2", "projects 2:1"],
                "notes": ["a.md", "b.md"],
                "projects": ["Projects/Drafts:0", "Projects/Site:1"],
                "site": ["Launch"],
                "all": 5,
                "parent": ["a/b", ""],
                "name": "c.md",
            }),
            "folders first by name, with every note under them counted, then notes by title; new folders with nothing in them yet"
        );
    }

    // The line to add, read by todos.js in Node where it's installed (CI's runners have it);
    // elsewhere the test says so and passes. Days are checked against today's, so it holds on any
    // date.
    #[test]
    fn the_line_to_add_reads_days_tags_and_priority() {
        let script = r#"
            const vm = require("vm");
            const ctx = { document: { addEventListener() {} }, recall: () => null, remember() {}, S: { web: {}, notes: {} }, out: null };
            vm.createContext(ctx);
            vm.runInContext(process.argv[1], ctx);
            vm.runInContext(process.argv[2], ctx);
            console.log(ctx.out);
        "#;
        let check = r#"
            const t0 = tdToday(), dow = dateOf(t0).getDay(), fri = tdAdd(t0, (5 - dow + 7) % 7);
            const read = (s, skip) => { const p = parseAdd(s, skip); return [p.title, p.due, p.priority, p.tags.join(" "), p.spans.map((x) => x.kind + ":" + s.slice(x.a, x.b)).join("|")]; };
            out = JSON.stringify({
                sam: read("Call Sam fri 5pm #family !high"),
                days: [read("Call Sam fri")[1] === fri, read("Water the plants tomorrow")[1] === tdAdd(t0, 1), read("Pay rent today")[1] === t0,
                       read("Plan the trip next week")[1] === nextWeek(), dateOf(nextWeek()).getDay() === 1, read("Book it next fri")[1] === tdAdd(t0, ((5 - dow + 7) % 7 || 7) + 7),
                       read("Renew it in 3 days")[1] === tdAdd(t0, 3), read("Renew it in 2 weeks")[1] === tdAdd(t0, 14)],
                dec: read("Party dec 12th"), may: read("Pay 1 may"), feb: read("Pay feb 30")[1],
                colon: read("today: pay rent")[1], roast: read("Sunday roast in the monitor"),
                twice: read("Say hi #home #home !low !high"),
                kept: read("Buy sun cream sun", new Set(["4:sun"])),
            });
        "#;
        let todos = std::str::from_utf8(include_bytes!("app/todos.js")).unwrap();
        let Ok(run) = std::process::Command::new("node").arg("-e").arg(script).arg(todos).arg(check).output() else {
            eprintln!("node isn't installed, so the line to add wasn't checked");
            return;
        };
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let got: Value = serde_json::from_slice(&run.stdout).unwrap();
        let sam = &got["sam"];
        assert_eq!((&sam[0], &sam[2], &sam[3], &sam[4]), (&json!("Call Sam 5pm"), &json!(3), &json!("family"), &json!("date:fri|tag:#family|prio:!high")), "a time stays in the words, since a due date is a day");
        assert_eq!(got["days"], json!([true, true, true, true, true, true, true, true]), "fri, tomorrow, today, next week (a Monday), next fri, in 3 days, in 2 weeks");
        assert_eq!((&got["dec"][0], &got["dec"][1].as_str().unwrap()[5..]), (&json!("Party"), "12-12"));
        assert_eq!((&got["may"][0], &got["may"][1].as_str().unwrap()[5..]), (&json!("Pay"), "05-01"));
        assert!(got["feb"].is_null() && got["colon"].is_null(), "no 30 February, and a word stuck to a colon stays a word");
        assert_eq!((&got["roast"][0], &got["roast"][4]), (&json!("roast in the monitor"), &json!("date:Sunday")), "whole day names only; its chip lets it be kept as words");
        assert_eq!((&got["twice"][0], &got["twice"][2], &got["twice"][3]), (&json!("Say hi !high"), &json!(1), &json!("home")), "one priority, each tag once");
        assert_eq!((&got["kept"][0], &got["kept"][4]), (&json!("Buy sun cream"), &json!("date:sun")), "words kept as words aren't read");
    }

    // The web editor's Markdown commands (md.js) against the vectors Rivet Notes is tested on, so
    // the same command writes the same Markdown in both. Run in Node where it's installed (CI's
    // runners have it); elsewhere the test says so and passes.
    #[test]
    fn the_editor_writes_the_markdown_rivet_notes_does() {
        let script = r#"
            const vm = require("vm");
            const ctx = { out: null, V: JSON.parse(process.argv[2]) };
            vm.createContext(ctx);
            vm.runInContext(process.argv[1], ctx);
            vm.runInContext(process.argv[3], ctx);
            console.log(ctx.out);
        "#;
        let check = r#"
            const M = "\u25ae", bad = [];
            const marks = (s) => { const at = []; let out = ""; for (const c of s) c === M ? at.push(out.length) : (out += c); return [out, at]; };
            const put = (t, a, b) => (a === b ? t.slice(0, a) + M + t.slice(a) : t.slice(0, a) + M + t.slice(a, b) + M + t.slice(b));
            const same = (what, have, want) => { if (JSON.stringify(have) !== JSON.stringify(want)) bad.push(what + ": " + JSON.stringify(have) + ", not " + JSON.stringify(want)); };
            same("the blocks", MD_BLOCKS.map((i) => [i.kind, i.label, i.mark, i.hint]), V.items.map((i) => [i[0].toLowerCase(), i[1], i[2], i[3]]));
            for (const v of V.format) { const [t, at] = marks(v.in); const [o, a, b] = mdFormat(t, at[0], at[at.length - 1], v.cmd); same(v.cmd + " on " + v.in, put(o, a, b), v.out); }
            for (const [i, q] of V.typing) { const [t, at] = marks(i); const got = mdSlashTyping(t, at[0]); same("typing " + i, got ? got[1] : null, q); }
            for (const v of V.matches) same("matching " + v.q, mdSlashMatches(v.q, v.super).map((i) => i.kind), v.kinds.map((k) => k.toLowerCase()));
            for (const v of V.slash) { const [t, at] = marks(v.in); const [start] = mdSlashTyping(t, at[0]); const [o, c] = mdSlashApply(t, start, at[0], v.kind.toLowerCase(), v.tag, v.today); same(v.kind + " at " + v.in, put(o, c, c), v.out); }
            for (const v of V.blocks) same("the block at line " + v.line + " of " + v.in, mdBlockAt(v.in, v.line), v.block);
            for (const v of V.moves) same("moving in " + v.in, mdMoveBlock(v.in, v.a, v.b, v.gap), v.out);
            for (const [l, tag, want] of V.super) same("a super todo from " + l, mdSuperTodo(l, tag), want);
            // Move Up and Move Down, which only the web editor has: past the whole block beside it.
            const gap = (t, n, dir) => { const [a, b] = mdBlockAt(t, n); const g = mdMoveGap(t, a, b, dir); return g == null ? null : mdMoveBlock(t, a, b, g); };
            same("b up", gap("a\nb\nc\n", 1, -1), "b\na\nc\n");
            same("b down", gap("a\nb\nc\n", 1, 1), "a\nc\nb\n");
            same("a up", gap("a\nb\nc\n", 0, -1), null);
            same("c down", gap("a\nb\nc\n", 2, 1), null);
            same("z up past x and what's under it", gap("- x\n  - y\n- z", 2, -1), "- z\n- x\n  - y");
            same("x down with what's under it", gap("- x\n  - y\n- z", 0, 1), "- z\n- x\n  - y");
            same("a code block down", gap("\x60\x60\x60\ncode\n\x60\x60\x60\ntext", 0, 1), "text\n\x60\x60\x60\ncode\n\x60\x60\x60");
            out = JSON.stringify(bad);
        "#;
        let md = std::str::from_utf8(include_bytes!("app/md.js")).unwrap();
        let vectors = include_str!("../../rivet-notes/tests/editor-vectors.json");
        let Ok(run) = std::process::Command::new("node").arg("-e").arg(script).arg(md).arg(vectors).arg(check).output() else {
            eprintln!("node isn't installed, so the editor's commands weren't checked");
            return;
        };
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        let bad: Vec<String> = serde_json::from_slice(&run.stdout).unwrap();
        assert!(bad.is_empty(), "the web editor and Rivet Notes write different Markdown:\n{}", bad.join("\n"));
    }

    fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
        head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.trim()))
    }

    #[test]
    fn the_app_is_served_installable_and_locked_down() {
        let (addr, _, data) = start_in("app-files");
        let (status, head, _) = get_raw(&addr, "/app");
        assert_eq!((status, header(&head, "location")), (308, Some("/app/")));

        let (status, head, page) = get_raw(&addr, "/app/");
        let page = String::from_utf8(page).unwrap();
        assert_eq!(status, 200);
        assert!(header(&head, "content-security-policy").unwrap().contains("script-src 'self'"));
        assert_eq!(header(&head, "x-frame-options"), Some("DENY"));
        assert!(page.contains(r#"rel="manifest" href="manifest.webmanifest""#) && page.contains(r#"src="app.js""#));
        assert!(!page.contains("<script>") && !page.contains("style=\""), "nothing inline, so the policy can forbid it");
        assert!(page.contains(r#"<base href="/app/">"#), "its files are found from the server's other addresses too");
        for path in ["/", "/pair", "/approve", "/join"] {
            let (status, head, same) = get_raw(&addr, path);
            assert_eq!((status, same.as_slice()), (200, page.as_bytes()), "{path} is the app");
            assert_eq!(header(&head, "content-security-policy"), Some(POLICY), "{path}");
        }

        let (status, head, manifest) = get_raw(&addr, "/app/manifest.webmanifest");
        assert_eq!((status, header(&head, "content-type")), (200, Some("application/manifest+json")));
        let manifest: Value = serde_json::from_slice(&manifest).unwrap();
        assert_eq!((manifest["start_url"].as_str(), manifest["scope"].as_str(), manifest["display"].as_str()), (Some("/app/"), Some("/app/"), Some("standalone")));
        for icon in manifest["icons"].as_array().unwrap() {
            let path = icon["src"].as_str().unwrap();
            let (status, head, bytes) = get_raw(&addr, path);
            assert_eq!(status, 200, "{path}");
            assert_eq!(header(&head, "content-type"), icon["type"].as_str(), "{path}");
            if path.ends_with(".png") {
                assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
                let (w, h) = (u32::from_be_bytes(bytes[16..20].try_into().unwrap()), u32::from_be_bytes(bytes[20..24].try_into().unwrap()));
                assert_eq!(format!("{w}x{h}"), icon["sizes"].as_str().unwrap(), "{path}");
            }
        }
        // What Android needs to offer to install it: a 192 and a 512 icon, and one it may crop.
        let has = |sizes: &str, purpose: &str| manifest["icons"].as_array().unwrap().iter().any(|i| i["sizes"] == sizes && i["purpose"] == purpose);
        assert!(has("192x192", "any") && has("512x512", "any") && has("512x512", "maskable"));

        let (status, head, worker) = get_raw(&addr, "/app/sw.js");
        let worker = String::from_utf8(worker).unwrap();
        assert_eq!((status, header(&head, "cache-control")), (200, Some("no-cache")));
        assert!(worker.contains(VERSION.as_str()) && !worker.contains("__VERSION__"));
        assert!(worker.contains("/api/"), "the worker leaves the API alone");
        // The worker installs only if every file it keeps is there.
        let shell = worker.lines().find_map(|l| l.strip_prefix("const SHELL = ")).unwrap().trim_end_matches(';');
        for name in serde_json::from_str::<Vec<String>>(shell).unwrap() {
            assert_eq!(get_raw(&addr, &format!("/app/{}", name.trim_start_matches("./"))).0, 200, "the worker keeps {name}");
        }

        assert_eq!(get_raw(&addr, "/app/nothing.js").0, 404);
        assert_eq!(get_raw(&addr, "/app/../page.html").0, 404);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn preferences_add_elements_only_through_put() {
        let prefs = std::str::from_utf8(include_bytes!("app/prefs.js")).unwrap();
        let appends: Vec<_> = prefs.lines().filter(|l| l.contains(".append(") && !l.trim_start().starts_with("//")).collect();
        assert_eq!(appends, ["  for (const c of kids.flat(Infinity)) if (c != null && c !== false) el.append(c);"], "add with put(), which skips a missing piece, since append(null) shows \"null\"");
    }

    // A phone and a window too narrow for the details beside the chat once had no way to them.
    #[test]
    fn the_details_open_at_every_width() {
        let (app, rv) = (std::str::from_utf8(include_bytes!("app/app.js")).unwrap(), std::str::from_utf8(include_bytes!("app/riveting.js")).unwrap());
        let body = |src: &'static str, f: &str| src[src.find(&format!("function {f}(")).unwrap()..].split("\n}\n").next().unwrap();
        let phone = body(app, "chatPane");
        assert!(phone.contains("detailsButton()") && phone.contains(r#"data-act="rv-sheet""#), "a phone's chat header opens the Rivet's details");
        assert!(phone.contains(r#"data-act="rv-room-settings""#), "a phone's chat header opens a room's settings");
        assert!(body(app, "layout").contains("rvSheet()"), "a phone draws the details over the chat");
        assert!(body(rv, "rvHeader").contains("if (detailsRivet() && !beside) tools += detailsButton()"), "a window too narrow for the details beside the chat opens them over it");
        assert!(body(rv, "rivetingScreen").contains("rvSheet()"));
    }

    #[test]
    fn faces_are_the_mascot_set_in_each_rivets_color() {
        assert_eq!(FACE, include_bytes!("../../../docs/mascot/pixel/rivet-pixel.svg"), "copy docs/mascot/pixel/rivet-pixel.svg to apps/rivet-cloud/src/app/face.svg");
        let (addr, _, data) = start_in("app-faces");
        let (status, head, pink) = get_raw(&addr, "/app/faces/e07aab.svg");
        let pink = String::from_utf8(pink).unwrap();
        assert_eq!((status, header(&head, "content-type")), (200, Some("image/svg+xml")));
        assert!(pink.contains("#e07aab") && !pink.contains("#e9dee5") && !pink.contains("#b09aa2"));
        assert!(pink.contains("#a85b80"), "the shade is 30% toward ink");
        assert_eq!(get_raw(&addr, "/app/faces/e9dee5.svg").2, FACE, "paper is the drawing as it is");
        for bad in ["/app/faces/zzzzzz.svg", "/app/faces/e07aab.png", "/app/faces/e07a.svg"] {
            assert_eq!(get_raw(&addr, bad).0, 404, "{bad}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_phone_reads_and_writes_chats_but_nothing_more() {
        let (addr, code, data) = start_in("app-phone");
        let owner = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Laptop" }))).2;
        let o = bearer(&owner["token"]);
        let a = [("Authorization", o.as_str())];
        crate::riveting::tests::fake_claude(&data, "Hello from the server");
        let nova = call(&addr, "POST", "/api/v1/riveting/rivets", &a, Some(json!({ "name": "Nova", "title": "Travel", "model": "claude" }))).2;
        let p = call(&addr, "POST", "/api/v1/pairings", &a, Some(json!({ "kind": "phone" }))).2;
        let phone = call(&addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": "Pixel" }))).2;
        let t = bearer(&phone["token"]);
        let ph = [("Authorization", t.as_str())];
        let conv = nova["conv"].as_str().unwrap();

        let (status, _, overview) = call(&addr, "GET", "/api/v1/riveting", &ph, None);
        assert_eq!(status, 200);
        assert_eq!(overview["rivets"][0]["face"]["pose"], "hello");
        assert_eq!(overview["me"], rivet_team::desk::PERSON, "the name on the person's own lines");
        assert!(overview["rivets"][0]["face"]["color"].as_str().unwrap().starts_with('#'));
        assert_eq!(call(&addr, "GET", "/api/v1/riveting/board", &ph, None).0, 200);
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/messages"), &ph, Some(json!({ "text": "From the phone" }))).0, 202);
        let mut said = Value::Null;
        for _ in 0..100 {
            said = call(&addr, "GET", "/api/v1/riveting", &ph, None).2["rivets"][0]["last"].clone();
            if said["speaker"] == "Nova" && said["state"] == "said" {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert_eq!((said["speaker"].as_str(), said["text"].as_str()), (Some("Nova"), Some("Hello from the server")), "the roster shows the last line");
        assert_eq!(call(&addr, "POST", &format!("/api/v1/riveting/chats/{conv}/stop"), &ph, None).0, 204);
        assert_eq!(call(&addr, "GET", &format!("/api/v1/riveting/chats/{conv}/lines"), &ph, None).2["count"], 2);

        for (method, path, body) in [
            ("POST", "/api/v1/riveting/engines/claude/sign-in", None),
            ("POST", "/api/v1/riveting/engines/claude/install", None),
            ("POST", "/api/v1/riveting/rivets", Some(json!({ "name": "Kai" }))),
            ("PATCH", "/api/v1/riveting/rivets/nova", Some(json!({ "archived": true }))),
            ("DELETE", "/api/v1/riveting/rivets/nova", None),
            ("PATCH", "/api/v1/riveting/rivets/nova", Some(json!({ "may": { "own": true } }))),
            ("POST", "/api/v1/riveting/rivets/nova/token", Some(json!({ "token": "x" }))),
            ("POST", "/api/v1/pairings", Some(json!({ "kind": "phone" }))),
            ("GET", "/api/v1/riveting/export", None),
        ] {
            assert_eq!(call(&addr, method, path, &ph, body).0, 403, "{method} {path}");
        }
        let _ = std::fs::remove_dir_all(&data);
    }
}
