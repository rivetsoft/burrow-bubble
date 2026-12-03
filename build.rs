//! Rivet Look's shared color schemes and accents, for the web app. The web app shows the same
//! palettes and accents as Rivet Shell's Settings and every Rivet app, so it takes them from
//! rivet-look's own source when the server is built, rather than keeping a copy that could drift:
//! the scheme table in crates/rivet-look/src/schemes.rs and the accents and surfaces in theme.rs become
//! app/schemes.js, which the server serves with the rest of the web app. The server doesn't
//! depend on rivet-look itself, as that would build a whole interface toolkit into it.
//!
//! The build fails if either table can't be read whole, so a change to its shape is noticed here.

use std::fmt::Write;
use std::path::Path;

fn main() {
    let look = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/rivet-look/src");
    let schemes = std::fs::read_to_string(look.join("schemes.rs")).expect("rivet-look's schemes.rs");
    let theme = std::fs::read_to_string(look.join("theme.rs")).expect("rivet-look's theme.rs");
    println!("cargo::rerun-if-changed={}", look.join("schemes.rs").display());
    println!("cargo::rerun-if-changed={}", look.join("theme.rs").display());

    // pub const SCHEMES: [Scheme; 40] = [ s("Rivet", true, [0x1e131a, …]), … ];
    let (count, body) = table(&schemes, "pub const SCHEMES: [Scheme; ");
    let mut out = String::from(
        "\"use strict\";\n// Made from rivet-look's schemes.rs and theme.rs when the server was built (build.rs): the\n// color schemes and accents every Rivet app offers. Each scheme's colors are its roles as\n// rivet-look keeps them: background, text, comment, keyword, string, number, function, type,\n// punctuation.\nconst RIVET_SCHEMES = [\n",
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
    std::fs::write(Path::new(&std::env::var("OUT_DIR").unwrap()).join("schemes.js"), out).unwrap();
}

/// A table's length, from its type, and its text up to the closing "];".
fn table<'a>(src: &'a str, head: &str) -> (usize, &'a str) {
    let at = src.find(head).unwrap_or_else(|| panic!("{head} in rivet-look"));
    let rest = &src[at + head.len()..];
    let (len, rest) = rest.split_once(']').unwrap();
    let rest = &rest[rest.find('[').unwrap() + 1..];
    (len.parse().unwrap(), &rest[..rest.find("];").unwrap()])
}
