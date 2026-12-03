//! Follow your desktop: the colors each of a person's paired computers has now, for the web app
//! and the phone to wear. A Rivet app on a paired computer sends its desktop's palette (what
//! rivet-look reads from the desktop's color files) whenever it changes, and every device of that
//! person's hears it at once on the event stream, so a new wallpaper there recolors the web app
//! here.
//!
//! Only colors are kept, one row per computer, and only that person's devices read them. A
//! computer that's forgotten takes its colors with it.

use crate::auth::{Error, Scope};
use crate::http::{App, lock_cloud, now};
use crate::riveting::instance;
use axum::Router;
use axum::extract::{DefaultBodyLimit, Json, State};
use axum::http::HeaderMap;
use axum::routing::{get, put};
use rusqlite::{OptionalExtension, params};
use serde_json::{Map, Value, json};

/// The colors a palette holds, as rivet-look names them.
const COLORS: [&str; 11] = ["accent", "accent_fg", "window_bg", "window_fg", "view_bg", "view_fg", "headerbar_bg", "sidebar_bg", "popover_bg", "secondary", "tertiary"];

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/look/desktop", put(send)).route("/api/v1/look/desktops", get(list)).layer(DefaultBodyLimit::max(4096))
}

fn is_color(v: &str) -> bool {
    v.len() == 7 && v.starts_with('#') && v[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

/// What was sent, kept to a palette's colors in one order, so the same colors are the same text.
fn colors_of(body: &Value) -> Result<Map<String, Value>, Error> {
    let sent = body.get("colors").and_then(Value::as_object).ok_or_else(|| Error::BadRequest("Send the desktop's colors.".into()))?;
    let mut out = Map::new();
    for name in COLORS {
        match sent.get(name) {
            None | Some(Value::Null) => {}
            Some(Value::String(c)) if is_color(c) => {
                out.insert(name.to_string(), Value::String(c.to_ascii_lowercase()));
            }
            Some(_) => return Err(Error::BadRequest(format!("{name} isn't a color this server reads."))),
        }
    }
    if !["accent", "window_bg", "view_bg"].iter().any(|k| out.contains_key(*k)) {
        return Err(Error::BadRequest("Send at least the accent or a background.".into()));
    }
    Ok(out)
}

/// A computer's desktop colors, from a Rivet app on it. The same colors again change nothing and
/// tell no one.
async fn send(State(app): State<App>, headers: HeaderMap, Json(body): Json<Value>) -> Result<Json<Value>, Error> {
    let (s, i) = instance(&app, &headers).await?;
    if s.scope != Scope::Full {
        return Err(Error::Forbidden("Only a computer sends its desktop's colors.".into()));
    }
    let colors = colors_of(&body)?;
    let text = Value::Object(colors.clone()).to_string();
    let at = now();
    {
        let cloud = lock_cloud(&app.cloud);
        let db = cloud.db();
        let kept: Option<String> = db.query_row("SELECT colors FROM desktop_looks WHERE device = ?1", [&s.device], |r| r.get(0)).optional()?;
        if kept.as_deref() == Some(text.as_str()) {
            return Ok(Json(json!({ "changed": false })));
        }
        db.execute("INSERT INTO desktop_looks (device, colors, at) VALUES (?1, ?2, ?3) ON CONFLICT (device) DO UPDATE SET colors = excluded.colors, at = excluded.at", params![s.device, text, at])?;
    }
    i.events.send(json!({ "type": "desktop-look", "device": s.device, "name": s.device_name, "colors": colors, "at": at }));
    Ok(Json(json!({ "changed": true })))
}

/// The person's computers that have sent colors, for any of their devices to follow.
async fn list(State(app): State<App>, headers: HeaderMap) -> Result<Json<Value>, Error> {
    let s = crate::http::session(&app.cloud, &headers)?;
    let cloud = lock_cloud(&app.cloud);
    let mut stmt = cloud.db().prepare("SELECT d.id, d.name, l.colors, l.at FROM desktop_looks l JOIN devices d ON d.id = l.device WHERE d.person = ?1 ORDER BY d.name, d.id")?;
    let rows: Vec<(String, String, String, i64)> = stmt.query_map([&s.person], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<Result<_, _>>()?;
    let desktops: Vec<Value> = rows.into_iter().map(|(device, name, colors, at)| json!({ "device": device, "name": name, "colors": serde_json::from_str::<Value>(&colors).unwrap_or(Value::Null), "at": at, "this_device": device == s.device })).collect();
    Ok(Json(json!({ "desktops": desktops })))
}

#[cfg(test)]
mod tests {
    use crate::http::tests::{bearer, call, start_in};
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    fn pair(addr: &str, auth: &str, kind: &str, name: &str) -> (String, String) {
        let (_, _, p) = call(addr, "POST", "/api/v1/pairings", &[("Authorization", auth)], Some(json!({ "kind": kind })));
        let (_, _, d) = call(addr, "POST", "/api/v1/pair", &[], Some(json!({ "code": p["code"], "device": name })));
        (bearer(&d["token"]), d["device"]["id"].as_str().unwrap_or_default().to_string())
    }

    /// The event stream, and the next event of one type on it.
    fn follow(addr: &str, auth: &str) -> BufReader<TcpStream> {
        let mut s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        write!(s, "GET /api/v1/events HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {auth}\r\n\r\n").unwrap();
        let mut r = BufReader::new(s);
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        assert!(line.starts_with("HTTP/1.1 200"), "{line}");
        while line != "\r\n" {
            line.clear();
            r.read_line(&mut line).unwrap();
        }
        r
    }

    fn next(r: &mut BufReader<TcpStream>, kind: &str) -> Value {
        loop {
            let mut line = String::new();
            assert!(r.read_line(&mut line).unwrap() > 0, "the stream ended");
            if let Some(data) = line.strip_prefix("data: ") {
                let event: Value = serde_json::from_str(data.trim()).unwrap();
                if event["type"] == kind {
                    return event;
                }
            }
        }
    }

    #[test]
    fn a_computers_desktop_colors_reach_the_persons_devices_and_no_one_elses() {
        let (addr, code, _) = start_in("look-desktop");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let auth = bearer(&owner["token"]);
        let (phone, _) = pair(&addr, &auth, "phone", "Pixel");
        let (tower, _) = pair(&addr, &auth, "computer", "Tower");
        let list = |who: &str| call(&addr, "GET", "/api/v1/look/desktops", &[("Authorization", who)], None).2;
        assert_eq!(list(&phone), json!({ "desktops": [] }), "no computer has sent colors yet");

        // The phone is listening when the laptop's wallpaper changes.
        let mut heard = follow(&addr, &phone);
        let send = |who: &str, colors: Value| call(&addr, "PUT", "/api/v1/look/desktop", &[("Authorization", who)], Some(json!({ "colors": colors })));
        let (s, _, b) = send(&auth, json!({ "accent": "#88C0D0", "window_bg": "#2e3440", "window_fg": "#d8dee9", "view_bg": "#272c36", "secondary": "#81a1c1", "tertiary": null, "not_a_color": "#ffffff" }));
        assert_eq!((s, &b), (200, &json!({ "changed": true })));
        let event = next(&mut heard, "desktop-look");
        assert_eq!((event["name"].as_str(), event["colors"]["accent"].as_str(), event["colors"]["view_bg"].as_str()), (Some("Latitude"), Some("#88c0d0"), Some("#272c36")));
        assert!(event["colors"].get("not_a_color").is_none() && event["colors"].get("tertiary").is_none(), "{event}");

        // The same colors again are no change, and no event: the next one heard is the new wallpaper's.
        assert_eq!(send(&auth, json!({ "accent": "#88c0d0", "window_bg": "#2e3440", "window_fg": "#d8dee9", "view_bg": "#272c36", "secondary": "#81a1c1" })).2, json!({ "changed": false }));
        send(&auth, json!({ "accent": "#d08770", "window_bg": "#2e3440" }));
        assert_eq!(next(&mut heard, "desktop-look")["colors"], json!({ "accent": "#d08770", "window_bg": "#2e3440" }));

        // The person's look, changed on one device, is heard by the others as it's saved.
        call(&addr, "POST", "/api/v1/settings/rivet-cloud-web/changes", &[("Authorization", &auth)], Some(json!({ "since": 0, "changes": [{ "key": "look", "value": "{\"source\":\"palette\",\"palette\":\"Nord\"}", "clock": "1764000000000.0000.latitude" }] })));
        let event = next(&mut heard, "web-settings");
        assert_eq!(event["changes"], json!([{ "key": "look", "value": "{\"source\":\"palette\",\"palette\":\"Nord\"}" }]));
        assert_eq!(event["device"], owner["device"]["id"], "so the device that made the change can tell it's its own");

        // Each computer keeps its own, and the person picks which to follow.
        send(&tower, json!({ "accent": "#3584e4", "view_bg": "#ffffff" }));
        let both = list(&phone);
        let names: Vec<&str> = both["desktops"].as_array().unwrap().iter().map(|d| d["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["Latitude", "Tower"]);
        assert_eq!(both["desktops"][0]["colors"], json!({ "accent": "#d08770", "window_bg": "#2e3440" }));
        assert_eq!(list(&auth)["desktops"][0]["this_device"], true);

        // What isn't colors, and who can't send: a phone has no desktop.
        for bad in [json!({ "accent": "red" }), json!({ "accent": 7 }), json!({ "secondary": "#112233" }), json!({})] {
            assert_eq!(send(&auth, bad.clone()).0, 400, "{bad}");
        }
        assert_eq!(send(&phone, json!({ "accent": "#112233" })).0, 403);
        assert_eq!(call(&addr, "GET", "/api/v1/look/desktops", &[], None).0, 401);

        // Someone else on the server sees none of it.
        let (_, _, invite) = call(&addr, "POST", "/api/v1/invites", &[("Authorization", &auth)], Some(json!({ "name": "Sam" })));
        let (status, _, sam) = call(&addr, "POST", "/api/v1/join", &[], Some(json!({ "code": invite["code"], "name": "Sam", "device": "ThinkPad" })));
        assert_eq!(status, 201, "{sam}");
        let sam = bearer(&sam["token"]);
        assert_eq!(list(&sam), json!({ "desktops": [] }));
        send(&sam, json!({ "accent": "#26a269", "view_bg": "#101010" }));
        assert_eq!(list(&phone)["desktops"].as_array().unwrap().len(), 2, "Sam's colors aren't Aaron's to follow");

        // Forgetting a computer forgets its colors.
        let tower_id = both["desktops"][1]["device"].as_str().unwrap().to_string();
        assert_eq!(call(&addr, "DELETE", &format!("/api/v1/devices/{tower_id}"), &[("Authorization", &auth)], None).0, 204);
        assert_eq!(list(&phone)["desktops"].as_array().unwrap().len(), 1);
    }
}
