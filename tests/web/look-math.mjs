// The web app's colors are the desktop's for the same choices, and its text reads on them.
//
// look.js does rivet-look's color maths again in JavaScript, because none of rivet-look runs in a
// browser. look-vectors.json is what rivet-look makes (rivetsoft/apps keeps it with crates/rivet-look/tests/web_look.rs, and tests/from_apps.rs
// keeps this copy equal to it); this holds look.js to it: every scheme as a palette, an accent and a surface as a
// palette, the surfaces an app draws from a palette, and the secondary and tertiary made from an
// accent. Then it checks what the desktop leaves to each palette: that text meets WCAG AA (4.5 to
// 1) on every surface it sits on, in both looks, for every built-in palette, every accent on
// every surface of the scale, and accents of any color.
//
// Needs nothing but Node:  node tests/web/look-math.mjs

import fs from "node:fs";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const L = createRequire(import.meta.url)(path.join(here, "../../src/app/look.js"));
const V = JSON.parse(fs.readFileSync(path.join(here, "look-vectors.json"), "utf8"));

let checks = 0;
const fails = [];
const same = (what, got, want) => {
  checks++;
  const flat = (x) => JSON.stringify(x && typeof x === "object" && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort()) : x);
  if (flat(got) !== flat(want)) fails.push(what + ": the web app makes " + JSON.stringify(got) + ", the desktop " + JSON.stringify(want));
};
const clean = (p) => Object.fromEntries(Object.entries(p).filter(([, v]) => v != null));
const theme = (p) => {
  const { view, chrome, pop, faint, fg, weak } = L.themeOf(p);
  return { view, chrome, pop, faint, fg, weak };
};

// ---- The same colors as the desktop ----

same("the usual surfaces", L.USUAL, V.surfaces.usual);
for (const s of V.schemes) {
  const p = L.schemePalette(s);
  same(s.name + " as a palette", p, clean(s.palette));
  same(s.name + " drawn", theme(p), s.theme);
  same(s.name + " is dark", L.isDark(p), s.dark);
}
for (const o of V.own) {
  const what = "accent " + o.accent + " on " + (o.chosen || "the usual") + (o.tint ? " tinted" : "") + (o.dark ? " (dark)" : " (light)");
  const surf = L.surface(o.accent, o.chosen, o.tint, o.dark);
  same(what + ": the surface", surf, o.surface);
  const p = L.ownPalette(o.dark, o.accent, surf);
  same(what + ": as a palette", p, clean(o.palette));
  same(what + ": drawn", theme(p), o.theme);
}
for (const r of V.roles) same("the colors made from " + r.accent, L.madeRoles(r.accent), [r.secondary, r.tertiary]);
for (const o of V.on_fill) {
  same("the text on " + o.fill, L.onFill(o.fill), o.text);
  checks++;
  if (L.ratio(o.text, o.fill) < 4.5) fails.push("the text on " + o.fill + " is " + L.ratio(o.text, o.fill).toFixed(2) + " to 1");
}

// ---- Text that reads ----

const AA = 4.5;
const rgba = (c) => {
  const m = /^rgba\((\d+), (\d+), (\d+), ([\d.]+)\)$/.exec(c);
  return ["#" + [m[1], m[2], m[3]].map((x) => Number(x).toString(16).padStart(2, "0")).join(""), Number(m[4])];
};
// Every pairing of text and surface app.css draws, from one set of variables.
function reads(what, v) {
  const surfaces = ["--view", "--chrome", "--pop", "--faint", "--field", "--bubble", "--surface", "--btn"].filter((s) => v[s]);
  const need = (text, on, label) => {
    checks++;
    const r = L.ratio(text, on);
    if (r < AA) fails.push(what + ": " + label + " is " + r.toFixed(2) + " to 1 (" + text + " on " + on + ")");
  };
  for (const s of surfaces) {
    for (const t of ["--fg", "--strong", "--weak", "--link", "--bad", "--warn", "--ok"]) if (v[t]) need(v[t], v[s], t + " on " + s);
    if (v["--tint"] && v["--link"]) {
      const [c, a] = rgba(v["--tint"]);
      need(v["--link"], L.over(c, a, v[s]), "--link on the tint over " + s);
    }
  }
  if (v["--sel"] && v["--fg"]) for (const t of ["--fg", "--strong", "--weak"]) if (v[t]) need(v[t], v["--sel"], t + " on a selected row");
  for (const [fill, on] of [["--accent", "--on-accent"], ["--pink", "--on-pink"], ["--blue", "--on-blue"], ["--yellow", "--on-yellow"]]) if (v[fill] && v[on]) need(v[on], v[fill], on + " on " + fill);
}
const OWN = {
  "modern dark": { "--view": "#242424", "--chrome": "#303030", "--pop": "#3a3a3a", "--faint": "#2b2b2b", "--field": "#2d2d2d", "--bubble": "#303030", "--surface": "#303030", "--btn": "#3e3e3e" },
  "modern light": { "--view": "#ffffff", "--chrome": "#eaeaec", "--pop": "#fbfbfc", "--faint": "#f3f3f5", "--field": "#f2f2f4", "--bubble": "#f0f0f2", "--surface": "#ffffff", "--btn": "#e2e2e5" },
  "retro dark": { "--view": "#24121b", "--chrome": "#2c1822", "--pop": "#3a2530", "--faint": "#2a1620", "--field": "#301c26", "--bubble": "#2c1822", "--surface": "#2c1822", "--btn": "#3a2530" },
  "retro light": { "--view": "#f7f2f4", "--chrome": "#e9dee5", "--pop": "#ffffff", "--faint": "#efe6eb", "--field": "#ffffff", "--bubble": "#ffffff", "--surface": "#ffffff", "--btn": "#ffffff" },
};
const base = { palette: null, accent: "", secondary: "", tertiary: "", surface_dark: "", surface_light: "", tint: false, desktop: "", desktops: {}, synced: {}, has: false };
const many = V.roles.map((r) => r.accent);
for (const look of ["modern", "retro"]) {
  // Every built-in palette.
  for (const s of V.schemes) {
    const r = L.resolve({ ...base, source: "palette", palette: s }, { look });
    same(s.name + " picks light or dark", r.theme, s.dark ? "dark" : "light");
    same(s.name + " keeps its background", r.vars["--view"], s.colors[0]);
    reads(s.name + " in " + look, r.vars);
  }
  for (const themeName of ["dark", "light"]) {
    const dark = themeName === "dark";
    const own = OWN[look + " " + themeName];
    // Every accent on offer and accents of any color, on the look's own surfaces: only the
    // accent's own variables are set, so they're read against app.css's surfaces.
    for (const accent of many) {
      const r = L.resolve({ ...base, source: "accent", accent }, { look, theme: themeName });
      same("an accent alone leaves the surfaces to the look", Object.keys(r.vars).filter((k) => own[k]), []);
      reads("accent " + accent + " in " + look + " " + themeName, { ...own, ...r.vars, "--fg": undefined, "--weak": undefined });
    }
    // Every accent on every surface of the scale, plain and tinted, and with colors chosen for
    // the secondary and tertiary.
    const scale = V.surfaces[themeName].map((s) => s.color);
    for (const accent of many.slice(0, 40)) {
      for (const chosen of scale) {
        for (const tint of [false, true]) {
          if (!chosen && !tint) continue;
          const r = L.resolve({ ...base, source: "accent", accent, tint, ["surface_" + themeName]: chosen || "", secondary: tint ? "#e5a50a" : "", tertiary: tint ? "#777777" : "" }, { look, theme: themeName });
          same("a surface keeps its light or dark", r.theme, themeName);
          same("the chosen surface is the bars' color", r.vars["--chrome"], L.surface(accent, chosen, tint, dark));
          reads("accent " + accent + " on " + (chosen || "the usual") + (tint ? " tinted" : "") + " in " + look + " " + themeName, r.vars);
        }
      }
    }
  }
  // A computer's desktop: its colors as sent, a sparse one, and one with no accent of its own.
  const sent = [V.schemes[7].palette, { window_bg: "#101418", accent: "#7fd1ff" }, { view_bg: "#fbf7f0", window_fg: "#3a3a3a" }, { accent: "#00ff88" }, { window_bg: "#808080", window_fg: "#8a8a8a", accent: "#808080" }];
  sent.forEach((colors, i) => {
    const r = L.resolve({ ...base, source: "desktop", desktop: "d", desktops: { d: { name: "Latitude", colors } } }, { look });
    checks++;
    if (!r.vars["--view"]) fails.push("a followed desktop (" + i + ") set no colors");
    reads("a followed desktop (" + i + ") in " + look, r.vars);
  });
}
// Look's options: what's kept is what's offered, and the usual is empty.
same("no options", L.options({}), { density: "", size: "", font: "", note_font: "", width: "", retro: "", chat: "", bubbles: "", faces: "", pattern: "", home_rows: "", motion: "", round: 1, light_at: "07:00", dark_at: "19:00", picture: "", dim: 30 });
same("options are kept to what's offered", L.options({ density: "compact", size: "huge", round: 7, light_at: "25:00", chat: "flat", bubbles: "pink", faces: 3 }), { ...L.options({}), density: "compact", chat: "flat" });
same("your messages in the Rivet's color", L.options({ bubbles: "rivet" }).bubbles, "rivet");
same("square corners", L.options({ round: 0 }).round, 0);
for (const [now, light, dark, want] of [["12:00", "07:00", "19:00", "light"], ["19:00", "07:00", "19:00", "dark"], ["06:59", "07:00", "19:00", "dark"], ["07:00", "07:00", "19:00", "light"], ["23:30", "22:00", "06:00", "light"], ["12:00", "22:00", "06:00", "dark"], ["05:00", "22:00", "06:00", "light"]]) same("at " + now + ", light from " + light + " and dark from " + dark, L.scheduled(now, light, dark), want);
// Loud gives a palette's outlines the ink line.
{
  const p = L.schemePalette(V.schemes[0]);
  const loud = L.paletteVars(p, true, "", "", "", true)[0];
  same("Loud's outline is the ink line", loud["--outline"], loud["--ink-line"]);
  same("Calm's isn't", L.paletteVars(p, true, "", "", "")[0]["--outline"] === loud["--ink-line"], false);
}
// Text size reaches every font size in app.css: each is multiplied by --ts.
{
  const css = fs.readFileSync(path.join(here, "../../src/app/app.css"), "utf8");
  const plain = css.split("\n").map((l, i) => [i + 1, l]).filter(([, l]) => /font-size: [0-9.]+px|font: (?:[0-9]{3} )?[0-9.]+px/.test(l)).map(([i]) => i);
  same("font sizes in app.css that leave out --ts (write calc(NNpx * var(--ts))), at lines", plain.join(", "), "");
}
// Nothing chosen changes nothing.
same("no choice sets no colors", L.resolve({ ...base, source: "accent" }, { look: "retro", theme: "dark" }).vars, {});
// A followed computer that's gone falls back to the accent.
same("following a computer that's gone", L.resolve({ ...base, source: "accent", accent: "#3584e4" }, {}).vars["--accent"], "#3584e4");

if (fails.length) {
  console.error(fails.slice(0, 60).join("\n"));
  console.error("\n" + fails.length + " of " + checks + " checks failed.");
  process.exit(1);
}
console.log("look-math: " + checks + " checks passed (" + V.schemes.length + " palettes, " + V.own.length + " accents and surfaces, " + V.roles.length + " made colors).");
