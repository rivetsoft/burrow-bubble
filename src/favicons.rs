//! Site icons for the web app's bookmarks, fetched by the server and served from its own address,
//! so a browser never asks another site for one (which would tell that site who's looking, and
//! when). Rivet Bookmarks keeps the icons it fetches on each computer and never syncs them, so the
//! server finds its own as Rivet Bookmarks does: the link's icon when it's a web address, else the
//! icons its site's page names (the largest first), else the site's /favicon.ico.
//!
//! The addresses come from a person's bookmarks, so fetching is held in: http and https only, and
//! public addresses only. Each name is looked up here and curl is pinned to the address checked, so
//! a name can't turn private between the check and the fetch; redirects are followed here, each
//! checked again. A page is read up to 1 MiB and a picture up to 512 KiB, 8 seconds a request, and
//! only a picture (PNG, ICO, JPEG, GIF, WebP or SVG) is kept. Icons are kept in the data folder
//! (icons/), one per site or icon address, for 30 days; a site with none is asked again a day later.

use crate::auth::Error;
use crate::http::{App, lock_cloud, session};
use axum::Router;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use ring::digest::{SHA256, digest};
use std::io::{Read, Write};
use std::net::{IpAddr, ToSocketAddrs};
use std::path::{Path as FsPath, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime};

const MAX_PAGE: usize = 1024 * 1024;
const MAX_PICTURE: usize = 512 * 1024;
const SECONDS: u32 = 8;
/// How long a fetched icon is kept before it's fetched again.
const KEEP: Duration = Duration::from_secs(30 * 24 * 3600);
/// How long a site with no icon is left before it's asked again.
const RETRY: Duration = Duration::from_secs(24 * 3600);
/// The most redirects followed for one address.
const HOPS: usize = 4;
/// The most icon addresses a page's list is tried for.
const TRIES: usize = 6;
/// An icon is only ever a picture: nothing in it runs, even opened on its own.
const POLICY: &str = "default-src 'none'; style-src 'unsafe-inline'; sandbox";
/// The kinds of picture kept, by the name their file ends in.
const KINDS: [(&str, &str); 6] = [("png", "image/png"), ("ico", "image/x-icon"), ("jpg", "image/jpeg"), ("gif", "image/gif"), ("webp", "image/webp"), ("svg", "image/svg+xml")];

/// A few fetches at once, however many icons a list asks for.
static FETCHING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);

pub fn routes() -> Router<App> {
    Router::new().route("/api/v1/bookmarks/icons/{id}", get(icon))
}

/// Where a link's icon comes from: an address, and whether it's a site to look in (else the
/// picture itself). None for a link with no site, or whose icon is a picture on a computer.
fn wanted(link: &rivet_marks::Link) -> Option<(String, bool)> {
    let web = |u: &str| u.starts_with("http://") || u.starts_with("https://");
    let icon = link.icon.trim();
    if web(icon) {
        return Some((icon.to_string(), false));
    }
    (icon.is_empty() && web(&link.url) && !link.host().is_empty()).then(|| (rivet_marks::icons::origin(&link.url), true))
}

/// The file an address's icon is kept in, without its kind's ending.
fn kept_at(dir: &FsPath, address: &str) -> PathBuf {
    let h: String = digest(&SHA256, address.as_bytes()).as_ref()[..16].iter().map(|b| format!("{b:02x}")).collect();
    dir.join(h)
}

fn age(p: &FsPath) -> Option<Duration> {
    let t = std::fs::metadata(p).and_then(|m| m.modified()).ok()?;
    Some(SystemTime::now().duration_since(t).unwrap_or_default())
}

/// The kept icon, its kind and how old it is.
fn kept(base: &FsPath) -> Option<(PathBuf, &'static str, Duration)> {
    KINDS.iter().map(|(ext, kind)| (base.with_extension(ext), *kind)).find_map(|(p, kind)| age(&p).map(|a| (p, kind, a)))
}

fn serve(bytes: Vec<u8>, kind: &str) -> Response {
    ([(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, "private, max-age=86400"), (header::CONTENT_SECURITY_POLICY, POLICY), (header::X_CONTENT_TYPE_OPTIONS, "nosniff")], bytes).into_response()
}

/// A bookmark's icon, by the link's id: kept, or fetched now. 404 when it has none, and the web
/// app shows the link's first letter.
async fn icon(State(app): State<App>, headers: HeaderMap, Path(id): Path<String>) -> Result<Response, Error> {
    let instance = session(&app.cloud, &headers)?.instance.ok_or(Error::NotFound)?;
    let (address, site, dir) = {
        let cloud = lock_cloud(&app.cloud);
        let book = crate::bookmarks::book(cloud.db(), &instance)?;
        let link = book.groups.iter().flat_map(|g| &g.links).find(|l| !id.is_empty() && l.id == id).ok_or(Error::NotFound)?;
        let (address, site) = wanted(link).ok_or(Error::NotFound)?;
        (address, site, cloud.data.join("icons"))
    };
    let base = kept_at(&dir, &address);
    let fresh = |base: &FsPath| kept(base).filter(|k| k.2 < KEEP).and_then(|(p, kind, _)| std::fs::read(p).ok().map(|b| serve(b, kind)));
    if let Some(r) = fresh(&base) {
        return Ok(r);
    }
    if age(&base.with_extension("none")).is_some_and(|a| a < RETRY) {
        return Err(Error::NotFound);
    }
    let _turn = FETCHING.acquire().await.map_err(|e| Error::Internal(e.to_string()))?;
    // Another request may have fetched it while this one waited.
    if let Some(r) = fresh(&base) {
        return Ok(r);
    }
    let found = tokio::task::spawn_blocking(move || find(&address, site, public)).await.map_err(|e| Error::Internal(e.to_string()))?;
    crate::store::make_private_dir(&dir).map_err(Error::Internal)?;
    let Some((bytes, ext, kind)) = found else {
        // An old icon is better than none: keep it another while, else note that there's none.
        if let Some((p, kind, _)) = kept(&base)
            && let Ok(b) = std::fs::read(&p)
        {
            let _ = std::fs::write(&p, &b);
            return Ok(serve(b, kind));
        }
        let _ = std::fs::write(base.with_extension("none"), "");
        return Err(Error::NotFound);
    };
    for (old, _) in KINDS {
        let _ = std::fs::remove_file(base.with_extension(old));
    }
    let _ = std::fs::remove_file(base.with_extension("none"));
    let tmp = base.with_extension("part");
    std::fs::write(&tmp, &bytes).and_then(|_| std::fs::rename(&tmp, base.with_extension(ext))).map_err(|e| Error::Internal(e.to_string()))?;
    Ok(serve(bytes, kind))
}

/// What a picture is, by its first bytes: its file's ending and its type. None for anything else.
pub(crate) fn kind(b: &[u8]) -> Option<(&'static str, &'static str)> {
    if b.len() < 16 {
        return None;
    }
    let k = if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        0
    } else if b.starts_with(&[0, 0, 1, 0]) {
        1
    } else if b.starts_with(&[0xff, 0xd8, 0xff]) {
        2
    } else if b.starts_with(b"GIF87a") || b.starts_with(b"GIF89a") {
        3
    } else if b.starts_with(b"RIFF") && &b[8..12] == b"WEBP" {
        4
    } else {
        let head = String::from_utf8_lossy(&b[..b.len().min(1024)]).trim_start_matches('\u{feff}').trim_start().to_ascii_lowercase();
        if !((head.starts_with("<?xml") || head.starts_with("<svg") || head.starts_with("<!--")) && head.contains("<svg")) {
            return None;
        }
        5
    };
    Some(KINDS[k])
}

/// Whether an address is on the public internet: not this machine, its network, a link-local,
/// shared, reserved or documentation range, nor IPv6's ways of carrying one of those.
pub(crate) fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            !(a.is_private()
                || a.is_loopback()
                || a.is_link_local()
                || a.is_broadcast()
                || a.is_documentation()
                || a.is_unspecified()
                || a.is_multicast()
                || o[0] == 0
                || o[0] >= 240
                || (o[0] == 100 && (o[1] & 0xc0) == 64)
                || (o[0] == 192 && o[1] == 0 && o[2] == 0)
                || (o[0] == 198 && (o[1] & 0xfe) == 18))
        }
        IpAddr::V6(a) => {
            if let Some(v4) = a.to_ipv4_mapped() {
                return public(IpAddr::V4(v4));
            }
            let s = a.segments();
            !(a.is_loopback() || a.is_unspecified() || a.is_multicast() || s[0] == 0 || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80 || (s[0] == 0x2001 && s[1] == 0xdb8) || (s[0] == 0x64 && s[1] == 0xff9b) || s[0] == 0x2002)
        }
    }
}

/// An http or https address's host (an IPv6 one without its brackets) and port. None for any other
/// kind of address, or one with a name and password in it.
fn host_port(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.split_once("://")?;
    let default = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return None,
    };
    let auth = rest.split(['/', '?', '#']).next()?;
    if auth.contains('@') || auth.is_empty() || !auth.bytes().all(|b| b.is_ascii_alphanumeric() || b".-:[]_".contains(&b)) {
        return None;
    }
    let (host, port) = match auth.strip_prefix('[') {
        Some(v6) => {
            let (h, after) = v6.split_once(']')?;
            (h, after.strip_prefix(':'))
        }
        None => match auth.split_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (auth, None),
        },
    };
    let port = match port {
        Some(p) => p.parse().ok()?,
        None => default,
    };
    (!host.is_empty()).then(|| (host.to_ascii_lowercase(), port))
}

/// One address's body, up to `max` bytes, with the address it ended at after redirects. Every
/// address on the way must pass `allow`, and curl connects to the one checked.
pub(crate) fn download(url: &str, max: usize, allow: fn(IpAddr) -> bool) -> Option<(Vec<u8>, String)> {
    let mut url = url.to_string();
    for _ in 0..=HOPS {
        let (host, port) = host_port(&url)?;
        let ips: Vec<IpAddr> = (host.as_str(), port).to_socket_addrs().ok()?.map(|a| a.ip()).collect();
        if ips.is_empty() || !ips.iter().all(|ip| allow(*ip)) {
            return None;
        }
        let pin = if host.parse::<IpAddr>().is_ok() {
            String::new()
        } else {
            let ip = match ips[0] {
                IpAddr::V6(a) => format!("[{a}]"),
                a => a.to_string(),
            };
            format!("resolve = \"{host}:{port}:{ip}\"\n")
        };
        let quoted = format!("\"{}\"", url.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], ""));
        let cfg = format!("url = {quoted}\n{pin}silent\nproto = \"=http,https\"\nmax-time = {SECONDS}\nconnect-timeout = 4\nmax-filesize = {max}\nuser-agent = \"Mozilla/5.0 (X11; Linux x86_64) RivetCloud/{}\"\nwrite-out = \"\\n%{{http_code}} %{{redirect_url}}\"\n", env!("CARGO_PKG_VERSION"));
        let mut child = Command::new("curl").args(["-K", "-"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        child.stdin.take()?.write_all(cfg.as_bytes()).ok()?;
        let room = max + 2048;
        let mut out = Vec::new();
        let read = child.stdout.take()?.take(room as u64 + 1).read_to_end(&mut out);
        if read.is_err() || out.len() > room {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        if !child.wait().ok()?.success() {
            return None;
        }
        let cut = out.iter().rposition(|b| *b == b'\n')?;
        let tail = String::from_utf8_lossy(&out[cut + 1..]).to_string();
        out.truncate(cut);
        let (code, next) = tail.split_once(' ').unwrap_or((tail.as_str(), ""));
        match code {
            "200" if out.len() <= max => return Some((out, url)),
            "301" | "302" | "303" | "307" | "308" if !next.trim().is_empty() => url = next.trim().to_string(),
            _ => return None,
        }
    }
    None
}

/// A link's icon from the web: the picture at `address`, or for a site, the first picture among
/// the icons its page names and its /favicon.ico. With the picture's ending and type.
pub(crate) fn find(address: &str, site: bool, allow: fn(IpAddr) -> bool) -> Option<(Vec<u8>, &'static str, &'static str)> {
    let tries = if site {
        let mut t: Vec<String> = download(&format!("{address}/"), MAX_PAGE, allow).map(|(page, at)| rivet_marks::icons::icons_in_page(&String::from_utf8_lossy(&page), &at)).unwrap_or_default();
        t.truncate(TRIES);
        t.push(format!("{address}/favicon.ico"));
        t
    } else {
        vec![address.to_string()]
    };
    tries.iter().find_map(|u| download(u, MAX_PICTURE, allow).and_then(|(b, _)| kind(&b).map(|(ext, k)| (b, ext, k))))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::tests::{bearer, call, start_in};
    use serde_json::json;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89";

    /// A small web server on this machine: each path's status, headers and body. Counts requests.
    fn site(pages: Vec<(&'static str, &'static str, Vec<u8>)>) -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}", l.local_addr().unwrap());
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                h.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let mut r = BufReader::new(s.try_clone().unwrap());
                let mut first = String::new();
                r.read_line(&mut first).unwrap();
                let path = first.split(' ').nth(1).unwrap_or("/").to_string();
                loop {
                    let mut l = String::new();
                    if r.read_line(&mut l).unwrap_or(0) == 0 || l == "\r\n" {
                        break;
                    }
                }
                let (status, head, body) = pages.iter().find(|p| p.0 == path).map(|p| (if p.1.starts_with("Location") { "301 Moved" } else { "200 OK" }, p.1, p.2.clone())).unwrap_or(("404 Not Found", "", Vec::new()));
                let mut s = s;
                let _ = s.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n{head}\r\n", body.len()).as_bytes());
                let _ = s.write_all(&body);
            }
        });
        (addr, hits)
    }

    #[test]
    fn only_public_addresses_are_fetched() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "224.0.0.1", "255.255.255.255", "::1", "::", "fd00::1", "fe80::1", "::ffff:127.0.0.1", "::ffff:10.0.0.1", "64:ff9b::a00:1", "2001:db8::1", "2002:a00:1::1"] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["93.184.215.14", "1.1.1.1", "2606:4700::1111", "::ffff:8.8.8.8"] {
            assert!(public(ip.parse().unwrap()), "{ip}");
        }
        assert_eq!(host_port("https://Example.org/x?y"), Some(("example.org".into(), 443)));
        assert_eq!(host_port("http://[2606:4700::1111]:8080/"), Some(("2606:4700::1111".into(), 8080)));
        for bad in ["ftp://example.org/", "file:///etc/passwd", "https://user:pw@example.org/", "https://", "javascript:alert(1)", "https://exa mple.org/"] {
            assert_eq!(host_port(bad), None, "{bad}");
        }
        // Loopback is refused before anything is asked of it.
        let (addr, hits) = site(vec![("/", "", b"<link rel=icon href=/i.png>".to_vec()), ("/i.png", "", PNG.to_vec())]);
        assert!(find(&addr, true, public).is_none());
        assert!(download(&format!("{addr}/i.png"), MAX_PICTURE, public).is_none());
        assert_eq!(hits.load(std::sync::atomic::Ordering::SeqCst), 0);
    }

    #[test]
    fn a_site_icon_is_found_through_its_page_and_only_pictures_are_kept() {
        let allow = |_: IpAddr| true;
        let (addr, _) = site(vec![
            ("/", "Location: /home\r\n", Vec::new()),
            ("/home", "", b"<html><head><link rel=\"stylesheet\" href=\"a.css\"><link rel=\"icon\" sizes=\"64x64\" href=\"/big.png\"><link rel=\"icon\" href=\"/page.html\"><link rel=\"shortcut icon\" href=\"/i.png\"></head></html>".to_vec()),
            ("/big.png", "", [PNG, &vec![0u8; MAX_PICTURE]].concat()),
            ("/page.html", "", b"<html><body>not a picture at all</body></html>".to_vec()),
            ("/i.png", "", PNG.to_vec()),
            ("/favicon.ico", "", [&[0u8, 0, 1, 0][..], &[7u8; 40][..]].concat()),
        ]);
        // The redirect is followed, the picture over the limit and the page that isn't a picture
        // are passed over, and the page's last icon is taken.
        assert_eq!(find(&addr, true, allow).map(|f| (f.0, f.1)), Some((PNG.to_vec(), "png")));
        assert!(download(&format!("{addr}/big.png"), MAX_PICTURE, allow).is_none(), "too big");
        // A picture by its address, and a site whose page names none falls back to /favicon.ico.
        assert_eq!(find(&format!("{addr}/i.png"), false, allow).map(|f| f.2), Some("image/png"));
        let (bare, _) = site(vec![("/", "", b"<html></html>".to_vec()), ("/favicon.ico", "", [&[0u8, 0, 1, 0][..], &[7u8; 40][..]].concat())]);
        assert_eq!(find(&bare, true, allow).map(|f| f.2), Some("image/x-icon"));
        assert_eq!(kind(b"<?xml version=\"1.0\"?>\n<svg xmlns=\"http://www.w3.org/2000/svg\"/>"), Some(("svg", "image/svg+xml")));
        assert_eq!(kind(b"<html><script>alert(1)</script></html>"), None);
    }

    #[test]
    fn the_web_app_gets_each_links_icon_from_this_server() {
        let (addr, code, data) = start_in("favicons");
        let (_, _, owner) = call(&addr, "POST", "/api/v1/setup", &[], Some(json!({ "code": code, "name": "Aaron", "device": "Latitude" })));
        let auth = bearer(&owner["token"]);
        let local = site(vec![("/", "", b"<link rel=icon href=/i.png>".to_vec()), ("/i.png", "", PNG.to_vec())]).0;
        let clock = |n: u32| format!("1800000000000.{n:04}.pc");
        let changes = json!([
            { "record": "g:g1", "field": "name", "value": "Daily", "clock": clock(1) },
            { "record": "l:mail", "field": "group", "value": "g1", "clock": clock(2) },
            { "record": "l:mail", "field": "url", "value": "https://mail.example.org/inbox", "clock": clock(3) },
            { "record": "l:nas", "field": "group", "value": "g1", "clock": clock(4) },
            { "record": "l:nas", "field": "url", "value": local, "clock": clock(5) },
            { "record": "l:notes", "field": "group", "value": "g1", "clock": clock(6) },
            { "record": "l:notes", "field": "url", "value": "mailto:aaron@example.org", "clock": clock(7) },
        ]);
        assert_eq!(call(&addr, "POST", "/api/v1/bookmarks/changes", &[("Authorization", &auth)], Some(json!({ "since": 0, "changes": changes }))).0, 200);

        // An icon kept for the site is served from here, as a picture that can't run anything.
        let dir = data.join("icons");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(kept_at(&dir, "https://mail.example.org").with_extension("png"), PNG).unwrap();
        let (status, head, body) = crate::notes::tests::raw(&addr, "GET", "/api/v1/bookmarks/icons/mail", &auth, b"");
        let head = head.to_ascii_lowercase();
        assert_eq!((status, body.as_slice()), (200, PNG));
        assert!(head.contains("content-type: image/png") && head.contains("sandbox") && head.contains("nosniff") && head.contains("cache-control: private"), "{head}");

        // A link on this network gets no icon, a link with no site has none to get, and the
        // icons are only for the person's own links.
        assert_eq!(crate::notes::tests::raw(&addr, "GET", "/api/v1/bookmarks/icons/nas", &auth, b"").0, 404);
        assert!(kept_at(&dir, &rivet_marks::icons::origin(&local)).with_extension("none").exists(), "noted, and asked again a day later");
        assert_eq!(crate::notes::tests::raw(&addr, "GET", "/api/v1/bookmarks/icons/notes", &auth, b"").0, 404);
        assert_eq!(crate::notes::tests::raw(&addr, "GET", "/api/v1/bookmarks/icons/nope", &auth, b"").0, 404);
        assert_eq!(crate::notes::tests::raw(&addr, "GET", "/api/v1/bookmarks/icons/mail", "Bearer nope", b"").0, 401);

        // A kept icon knows its age, so one past 30 days is fetched again.
        let old = kept_at(&dir, "https://mail.example.org").with_extension("png");
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(SystemTime::now() - KEEP - Duration::from_secs(60)).unwrap();
        let base = kept_at(&dir, "https://mail.example.org");
        assert!(kept(&base).unwrap().2 > KEEP);
    }
}
