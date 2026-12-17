//! The files Burrow Bubble keeps from rivetsoft/apps, held to that repository at the commit
//! Cargo.toml pins. The web app shows the same palettes and accents as every Rivet app, so
//! src/app/schemes.js is made from rivet-look's scheme table (crates/rivet-look/src/schemes.rs) and
//! its accents and surfaces (theme.rs); the server doesn't depend on rivet-look, which would build a
//! whole interface toolkit into it. The rest are copies the tests read: rivet-engine's stand-in for
//! the engines, Rivet Notes' editor vectors, rivet-team's sample services and the colors rivet-look
//! makes for the web app's look.
//!
//! RIVET_APPS names a checkout of rivetsoft/apps at the pinned commit; without it this test has
//! nothing to compare with and passes. RIVET_APPS_WRITE=1 writes the files from that checkout
//! instead (scripts/bump-apps.sh does both).

use std::fmt::Write;
use std::path::{Path, PathBuf};

/// Each kept file, and where it is in rivetsoft/apps (the first of the places that exists).
const COPIES: &[(&str, &[&str])] = &[
    ("tests/from-apps/fake.py", &["crates/rivet-engine/tests/fake.py"]),
    ("tests/from-apps/editor-vectors.json", &["apps/rivet-notes/tests/editor-vectors.json"]),
    ("tests/from-apps/services_sample.json", &["crates/rivet-team/src/services_sample.json"]),
    ("tests/web/look-vectors.json", &["crates/rivet-look/tests/web-look-vectors.json", "apps/burrow-bubble/tests/web/look-vectors.json"]),
];

#[test]
fn the_files_from_rivetsoft_apps_match_the_pin() {
    let Some(apps) = std::env::var_os("RIVET_APPS").map(PathBuf::from) else {
        eprintln!("RIVET_APPS isn't set: nothing to compare the files from rivetsoft/apps with");
        return;
    };
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let write = std::env::var_os("RIVET_APPS_WRITE").is_some_and(|v| v == "1");
    let mut made = vec![("src/app/schemes.js", schemes_js(&apps))];
    for (kept, places) in COPIES {
        let from = places.iter().map(|p| apps.join(p)).find(|p| p.exists()).unwrap_or_else(|| panic!("{kept}: none of {places:?} in {}", apps.display()));
        made.push((kept, std::fs::read_to_string(&from).unwrap()));
    }
    let mut stale = Vec::new();
    for (kept, text) in made {
        let path = here.join(kept);
        if write {
            std::fs::write(&path, &text).unwrap();
        } else if std::fs::read_to_string(&path).ok().as_deref() != Some(text.as_str()) {
            stale.push(kept);
        }
    }
    assert!(stale.is_empty(), "{stale:?} differ from rivetsoft/apps at {}. Write them again with RIVET_APPS_WRITE=1 (scripts/bump-apps.sh).", apps.display());
}

fn schemes_js(apps: &Path) -> String {
    let look = apps.join("crates/rivet-look/src");
    let schemes = std::fs::read_to_string(look.join("schemes.rs")).expect("rivet-look's schemes.rs");
    let theme = std::fs::read_to_string(look.join("theme.rs")).expect("rivet-look's theme.rs");

    // pub const SCHEMES: [Scheme; 40] = [ s("Rivet", true, [0x1e131a, …]), … ];
    let (count, body) = table(&schemes, "pub const SCHEMES: [Scheme; ");
    let mut out = String::from(
        "\"use strict\";\n// Made from rivet-look's schemes.rs and theme.rs by tests/from_apps.rs, at the rivetsoft/apps commit Cargo.toml pins: the\n// color schemes and accents every Rivet app offers. Each scheme's colors are its roles as\n// rivet-look keeps them: background, text, comment, keyword, string, number, function, type,\n// punctuation.\nconst RIVET_SCHEMES = [\n",
    );
    let mut n = 0;
    for line in body.lines().map(str::trim).filter(|l| l.starts_with("s(\"")) {
        let rest = &line[3..];
        let (name, rest) = rest.split_once('"').expect("a scheme's name");
        let (dark, rest) = rest.trim_start_matches(", ").split_once(", [").expect("a scheme's dark");
        let colors: Vec<String> = rest.split(']').next().unwrap().split(',').map(|c| format!("\"#{:06x}\"", u32::from_str_radix(c.trim().trim_start_matches("0x"), 16).expect("a color"))).collect();
        assert!(dark == "true" || dark == "false", "{name}: {dark}");
        assert_eq!(colors.len(), 9, "{name}");
        writeln!(out, "  {{ name: {name:?}, dark: {dark}, colors: [{}] }},", colors.join(", ")).unwrap();
        n += 1;
    }
    assert_eq!(n, count, "every scheme in schemes.rs is read");
    out.push_str("];\nconst RIVET_ACCENTS = [\n");

    // pub const ACCENTS: [([u8; 3], &str); 9] = [([0x35, 0x84, 0xe4], "Blue"), …];
    let (count, body) = table(&theme, "pub const ACCENTS: [([u8; 3], &str); ");
    let mut n = 0;
    for item in body.split("([").skip(1) {
        let (rgb, rest) = item.split_once("],").expect("an accent's color");
        let name = rest.split('"').nth(1).expect("an accent's name");
        let c: Vec<u8> = rgb.split(',').map(|x| u8::from_str_radix(x.trim().trim_start_matches("0x"), 16).expect("a byte")).collect();
        writeln!(out, "  {{ name: {name:?}, color: \"#{:02x}{:02x}{:02x}\" }},", c[0], c[1], c[2]).unwrap();
        n += 1;
    }
    assert_eq!(n, count, "every accent in theme.rs is read");
    out.push_str("];\n");

    // pub const SURFACES_DARK: [(Option<[u8; 3]>, &str); 6] = [(Some([0x00, 0x00, 0x00]), "Black"), (None, "Default"), …];
    out.push_str("// The surface colors on offer, most contrast first. null is the usual gray.\nconst RIVET_SURFACES = {\n");
    for (key, head) in [("dark", "pub const SURFACES_DARK: [(Option<[u8; 3]>, &str); "), ("light", "pub const SURFACES_LIGHT: [(Option<[u8; 3]>, &str); ")] {
        let (count, body) = table(&theme, head);
        let mut items = Vec::new();
        for item in body.split("\")").map(str::trim).filter(|i| i.contains('"')) {
            let name = item.rsplit('"').next().expect("a surface's name");
            let color = match item.split_once("Some([") {
                Some((_, rest)) => {
                    let c: Vec<u8> = rest.split(']').next().unwrap().split(',').map(|x| u8::from_str_radix(x.trim().trim_start_matches("0x"), 16).expect("a byte")).collect();
                    assert_eq!(c.len(), 3, "{name}");
                    format!("\"#{:02x}{:02x}{:02x}\"", c[0], c[1], c[2])
                }
                None => {
                    assert!(item.contains("None"), "{name}: {item}");
                    "null".to_string()
                }
            };
            items.push(format!("{{ name: {name:?}, color: {color} }}"));
        }
        assert_eq!(items.len(), count, "every {key} surface in theme.rs is read");
        writeln!(out, "  {key}: [{}],", items.join(", ")).unwrap();
    }
    out.push_str("};\n");
    out
}

/// A table's length, from its type, and its text up to the closing "];".
fn table<'a>(src: &'a str, head: &str) -> (usize, &'a str) {
    let at = src.find(head).unwrap_or_else(|| panic!("{head} in rivet-look"));
    let rest = &src[at + head.len()..];
    let (len, rest) = rest.split_once(']').unwrap();
    let rest = &rest[rest.find('[').unwrap() + 1..];
    (len.parse().unwrap(), &rest[..rest.find("];").unwrap()])
}
