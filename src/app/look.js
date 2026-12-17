"use strict";
// Burrow Bubble was Rivet Cloud until December 2026: what this device kept under the old names
// moves to the new ones once, before anything reads them.
(function () {
  try {
    for (const k of Object.keys(localStorage)) {
      if (!k.startsWith("rivet-cloud-") || k === "rivet-cloud-web") continue;
      const now = "burrow-bubble-" + k.slice("rivet-cloud-".length);
      if (localStorage.getItem(now) === null) localStorage.setItem(now, localStorage.getItem(k));
      localStorage.removeItem(k);
    }
  } catch (_) {}
})();
// The look, set before the page draws so it never flashes another one: Modern or Retro, light or
// dark, and the colors. The colors come from one of four places, as in Rivet Shell's Settings:
// your computer's apps (the look Rivet Notes, Rivet Edit or Rivet Terminal sync, which the server
// gives as /api/v1/settings/look), a computer's desktop (the colors a paired computer sends as its
// wallpaper changes), a palette (one of the color schemes every Rivet app offers, from rivet-look
// by way of schemes.js), or an accent with a surface. The choice is kept on this device, with the
// colors it needs, so nothing waits on the server here. ?look=retro and ?theme=light pick for one
// visit (and screenshots). Preferences, Look changes them and calls RivetLook.apply().
//
// The maths is rivet-look's, in the same single-precision steps, so the same choices give the
// same colors here as on the desktop: tests/web/look-math.mjs holds it to what rivet-look makes
// (tests/web/look-vectors.json). What the desktop doesn't do is done after: text is moved until
// it reads on every surface it sits on (WCAG AA, 4.5 to 1).
const RivetLook = (function () {
  const read = (k) => {
    try {
      return localStorage.getItem(k);
    } catch (e) {
      return null;
    }
  };
  const json = (k) => {
    try {
      return JSON.parse(read(k) || "null");
    } catch (e) {
      return null;
    }
  };
  const isHex = (c) => typeof c === "string" && /^#[0-9a-f]{6}$/i.test(c);
  const f = Math.fround;
  const rgb = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
  const hex = (v) => "#" + v.map((x) => Math.min(255, Math.max(0, x)).toString(16).padStart(2, "0")).join("");

  // ---- As rivet-look's palette.rs, theme.rs and schemes.rs ----

  const mix = (a, b, t) => {
    const [x, y] = [rgb(a), rgb(b)];
    return hex(x.map((v, i) => Math.round(f(v + f(f(y[i] - v) * f(t))))));
  };
  const luminance = (c) => {
    const [r, g, b] = rgb(c);
    return f(f(f(f(f(0.2126) * r) + f(f(0.7152) * g)) + f(f(0.0722) * b)) / 255);
  };
  const on = (c) => (luminance(c) > f(0.6) ? "#000000" : "#ffffff");

  // Hue, saturation and value in linear light, as egui's Hsva.
  const linear = (s) => {
    const x = f(s / 255);
    return x < f(0.04045) ? f(x / f(12.92)) : f(Math.pow(f(f(x + f(0.055)) / f(1.055)), f(2.4)));
  };
  const gamma = (l) => (l <= 0 ? 0 : l <= f(0.0031308) ? Math.trunc(f(f(f(3294.6) * l) + 0.5)) : l <= 1 ? Math.trunc(f(f(f(f(269.025) * f(Math.pow(l, f(1 / 2.4)))) - f(14.025)) + 0.5)) : 255);
  const fract = (x) => f(x - Math.trunc(x));
  function hsv(c) {
    const [r, g, b] = rgb(c).map(linear);
    const min = Math.min(r, g, b), max = Math.max(r, g, b), range = f(max - min);
    const third = f(1 / 3), two = f(2 / 3);
    let h = max === min ? 0 : max === r ? f(f(g - b) / f(6 * range)) : max === g ? f(f(f(b - r) / f(6 * range)) + third) : f(f(f(r - g) / f(6 * range)) + two);
    h = fract(f(h + 1));
    return [h, max === 0 ? 0 : f(1 - f(min / max)), max];
  }
  function fromHsv(h, s, v) {
    h = fract(f(fract(h) + 1));
    s = Math.min(1, Math.max(0, s));
    const h6 = f(h * 6), fl = Math.floor(h6), x = f(h6 - fl);
    const p = f(v * f(1 - s)), q = f(v * f(1 - f(x * s))), t = f(v * f(1 - f(f(1 - x) * s)));
    return hex([[v, t, p], [q, v, p], [p, v, t], [p, q, v], [t, p, v], [v, p, q]][fl % 6].map(gamma));
  }
  // The secondary and tertiary made from an accent (palette::made_roles).
  function madeRoles(accent) {
    const [h, s, v] = hsv(accent);
    return [fromHsv(h, f(s * f(0.4)), v), fromHsv(fract(f(h + f(1 / 6))), f(s * f(0.6)), f(v * f(0.85)))];
  }

  // The usual surface grays, dark and light (theme::SURFACES).
  const USUAL = ["#303030", "#eaeaec"];
  // A surface in a dark look or a light one: the chosen one, else the usual, with a little of the
  // accent when tinted. null: the usual, untouched (palette::surface).
  function surface(accent, chosen, tint, dark) {
    if (!chosen && !tint) return null;
    const base = chosen || USUAL[dark ? 0 : 1];
    return tint ? mix(base, accent, dark ? 0.12 : 0.07) : base;
  }
  // An accent and a surface as a desktop palette (palette::own_css).
  function ownPalette(dark, accent, surf) {
    const text = (bg) => (luminance(bg) < 0.5 ? "#d6d6d6" : "#2a2a2a");
    const [chrome, view, pop] = surf ? [surf, mix(surf, text(surf), 0.035), mix(surf, text(surf), 0.06)] : dark ? ["#303030", "#242424", "#3a3a3a"] : ["#eaeaec", "#ffffff", "#fbfbfc"];
    const fg = luminance(chrome) < 0.5 ? "#d6d6d6" : "#2a2a2a";
    return { accent, accent_fg: on(accent), window_bg: chrome, window_fg: fg, headerbar_bg: chrome, view_bg: view, view_fg: fg, popover_bg: pop };
  }
  // A scheme as a desktop palette (Scheme::palette_css): its function color is the accent, its
  // keyword and type colors the secondary and tertiary.
  function schemePalette(p) {
    const [bg, fg, , keyword, , , fn, type] = p.colors;
    return { accent: fn, accent_fg: on(fn), window_bg: mix(bg, fg, 0.05), window_fg: fg, headerbar_bg: mix(bg, fg, 0.05), sidebar_bg: mix(bg, fg, 0.03), view_bg: bg, view_fg: fg, popover_bg: mix(bg, fg, 0.1), secondary: keyword, tertiary: type };
  }
  const isDark = (p) => luminance(p.window_bg || p.view_bg || "#000000") < 0.5;
  // The surfaces and text an app draws with a palette (theme::apply): content lowest, bars and
  // panels above it, and pop-ups kept a clear step above both.
  function themeOf(p) {
    const dark = isDark(p);
    const bg = p.window_bg || p.view_bg || USUAL[dark ? 0 : 1];
    const fg = p.window_fg || p.view_fg || (dark ? "#e1e1e1" : "#1e1e1e");
    const view = p.view_bg || bg;
    let chrome = p.headerbar_bg || p.sidebar_bg || mix(bg, fg, 0.05);
    if (chrome === view) chrome = mix(view, fg, 0.05);
    let pop = p.popover_bg && p.popover_bg !== chrome && p.popover_bg !== view ? p.popover_bg : mix(chrome, fg, 0.07);
    const top = Math.max(luminance(chrome), luminance(view));
    const [toward, target] = dark ? [fg, f(top + f(0.05))] : ["#ffffff", Math.min(f(top + f(0.03)), f(0.985))];
    let raised = null;
    for (let i = 0; i <= 30 && !raised; i++) {
      const c = mix(pop, toward, f(i / 100));
      if (luminance(c) >= target) raised = c;
    }
    pop = raised || mix(pop, toward, 0.3);
    const faint = mix(view, fg, 0.035);
    // Secondary text, moved toward the text until it reads on all four surfaces, never past it
    // (theme::readable).
    const surfaces = [view, faint, chrome, pop];
    const ok = (c) => surfaces.every((s) => ratio(c, s) >= AA);
    const start = mix(fg, view, dark ? 0.4 : 0.32);
    let weak = fg;
    for (let i = 0; i <= 100; i++) {
      const c = mix(start, fg, f(i / 100));
      if (ok(c)) {
        weak = c;
        break;
      }
    }
    return { dark, view, chrome, pop, faint, fg, weak };
  }

  // ---- Reading: WCAG contrast, which the desktop leaves to each palette ----

  const AA = 4.5;
  const rel = (c) => {
    const [r, g, b] = rgb(c).map((v) => {
      const x = v / 255;
      return x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4);
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const ratio = (a, b) => {
    const [x, y] = [rel(a), rel(b)];
    return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
  };
  // Text that reads on a fill: the website's ink or white, or black when ink isn't enough.
  const onFill = (fill) => [ "#ffffff", "#24121b", "#000000"].find((c) => ratio(c, fill) >= AA) || (rel(fill) > 0.18 ? "#000000" : "#ffffff");
  // A text color moved toward white or black, as little as it takes to read on every one of
  // these surfaces.
  function readable(c, surfaces, min) {
    min = min || AA;
    const ok = (x) => surfaces.every((s) => ratio(x, s) >= min);
    if (ok(c)) return c;
    const toward = surfaces.reduce((n, s) => n + rel(s), 0) / surfaces.length < 0.18 ? "#ffffff" : "#000000";
    for (let i = 1; i <= 40; i++) {
      const m = mix(c, toward, i / 40);
      if (ok(m)) return m;
    }
    return toward;
  }
  // A see-through color as it shows over a surface.
  const over = (c, alpha, under) => mix(under, c, alpha);

  const NAMES = ["--view", "--chrome", "--pop", "--faint", "--field", "--bubble", "--surface", "--fg", "--strong", "--weak", "--line", "--btn", "--btn-h", "--sel", "--tint", "--accent", "--on-accent", "--link", "--outline", "--ink-line", "--ink-hard", "--hard", "--shadow", "--pink", "--blue", "--yellow", "--on-pink", "--on-blue", "--on-yellow", "--bad", "--warn", "--ok"];
  // Each look's own surfaces and text, as app.css has them, for an accent with no surface chosen.
  const OWN = {
    "modern dark": { view: "#242424", chrome: "#303030", pop: "#3a3a3a", faint: "#2b2b2b", field: "#2d2d2d", bubble: "#303030", surface: "#303030", btn: "#3e3e3e", fg: "#d6d6d6" },
    "modern light": { view: "#ffffff", chrome: "#eaeaec", pop: "#fbfbfc", faint: "#f3f3f5", field: "#f2f2f4", bubble: "#f0f0f2", surface: "#ffffff", btn: "#e2e2e5", fg: "#2a2a2a" },
    "retro dark": { view: "#24121b", chrome: "#2c1822", pop: "#3a2530", faint: "#2a1620", field: "#301c26", bubble: "#2c1822", surface: "#2c1822", btn: "#3a2530", fg: "#e9dee5" },
    "retro light": { view: "#f7f2f4", chrome: "#e9dee5", pop: "#ffffff", faint: "#efe6eb", field: "#ffffff", bubble: "#ffffff", surface: "#ffffff", btn: "#ffffff", fg: "#24121b" },
  };
  const TINT = (dark, retro) => (retro ? 0.2 : dark ? 0.16 : 0.1);

  // What an accent, and the two colors that go with it, set on surfaces s.
  function accentVars(a, second, third, dark, retro, s) {
    const all = [s.view, s.chrome, s.pop, s.faint, s.field, s.bubble, s.surface, s.btn];
    // The accent as text: on every surface, and on the tint over each. A pale accent on a soft
    // dark surface tints it to a middle gray nothing reads on, so there the tint is thinner.
    const base = dark ? mix(a, "#ffffff", 0.4) : mix(a, "#000000", 0.15);
    let alpha = TINT(dark, retro), link = "";
    for (; ; alpha = Math.round((alpha - 0.02) * 100) / 100) {
      const under = all.concat(all.map((x) => over(a, alpha, x)));
      link = readable(base, under);
      if (alpha <= 0.06 || under.every((x) => ratio(link, x) >= AA)) break;
    }
    // The selection behind a row: as much of the accent as leaves the row's text readable.
    let sel = null;
    for (let t = dark ? 0.35 : retro ? 0.55 : 0.3; t > 0.04 && !sel; t -= 0.05) {
      const c = mix(s.view, a, t);
      if (ratio(s.weak || s.fg, c) >= AA && ratio(s.fg, c) >= AA) sel = c;
    }
    sel = sel || mix(s.view, s.fg, 0.12);
    const v = {
      "--accent": a,
      "--pink": a,
      "--on-accent": onFill(a),
      "--on-pink": onFill(a),
      "--sel": sel,
      "--tint": "rgba(" + rgb(a).join(", ") + ", " + alpha + ")",
      "--link": link,
    };
    if (second) Object.assign(v, { "--blue": second, "--on-blue": onFill(second) });
    if (third) Object.assign(v, { "--yellow": third, "--on-yellow": onFill(third) });
    return v;
  }

  // Every color of the page from a desktop palette: a scheme's, an accent and surface's, or the
  // colors a computer sent. The surfaces are the desktop's; text is moved until it reads.
  function paletteVars(p, retro, accent, second, third, loud) {
    const t = themeOf(p);
    const dark = t.dark;
    const s = { view: t.view, chrome: t.chrome, pop: t.pop, faint: t.faint, field: mix(t.view, t.fg, 0.05), bubble: mix(t.view, t.fg, 0.08), surface: dark ? t.chrome : mix(t.view, "#ffffff", 0.6), btn: mix(t.view, t.fg, 0.11) };
    const all = Object.values(s);
    s.fg = readable(t.fg, all, 7);
    s.weak = readable(t.weak, all);
    const status = (c) => readable(c, all);
    const v = {
      "--view": s.view, "--chrome": s.chrome, "--pop": s.pop, "--faint": s.faint, "--field": s.field, "--bubble": s.bubble, "--surface": s.surface,
      "--fg": s.fg,
      "--strong": mix(s.fg, dark ? "#ffffff" : "#000000", 0.5),
      "--weak": s.weak,
      "--line": mix(t.view, t.fg, 0.14),
      "--btn": s.btn,
      "--btn-h": mix(t.view, t.fg, 0.18),
      "--outline": retro ? mix(t.view, t.fg, dark ? 0.2 : 0.24) : mix(t.view, t.fg, 0.14),
      "--bad": status(dark ? "#f0626a" : "#c01c28"),
      "--warn": status(dark ? "#e5a50a" : "#9a6a00"),
      "--ok": status(dark ? "#3fbf83" : "#1c7d50"),
    };
    if (retro) Object.assign(v, { "--ink-line": dark ? mix(t.view, t.fg, 0.45) : t.fg, "--ink-hard": dark ? "#000000" : t.fg });
    // Loud: every outline is the ink line, with the hard shadow under it.
    if (retro && loud) Object.assign(v, { "--outline": v["--ink-line"], "--hard": v["--ink-hard"], "--shadow": "6px 6px 0 " + v["--ink-hard"] });
    const a = accent || p.accent || "#d53f8c";
    const made = madeRoles(a);
    Object.assign(v, accentVars(a, second || p.secondary || made[0], third || p.tertiary || made[1], dark, retro, s));
    return [v, dark, s.chrome];
  }

  // What's chosen: where the colors come from, with the palette, accent, surface or computer, and
  // what the computers sync.
  function choice() {
    const c = json("burrow-bubble-colors") || {};
    const synced = json("burrow-bubble-synced-look") || {};
    const desktops = json("burrow-bubble-desktops") || {};
    const has = Boolean(synced.theme || synced.accent || synced.style);
    const col = (k) => (isHex(c[k]) ? c[k].toLowerCase() : "");
    const desktop = c.source === "desktop" && desktops[c.desktop] && desktops[c.desktop].colors ? c.desktop : "";
    const source = desktop ? "desktop" : c.source === "palette" && c.palette ? "palette" : c.source === "accent" ? "accent" : c.source === "computer" || (has && c.source !== "desktop") ? "computer" : "accent";
    return { source, palette: c.palette || null, accent: col("accent"), secondary: col("secondary"), tertiary: col("tertiary"), surface_dark: col("surface_dark"), surface_light: col("surface_light"), tint: Boolean(c.tint), desktop, desktops, synced, has };
  }

  // A computer's colors as it sent them, kept to the ones that are colors.
  function sentPalette(colors) {
    const p = {};
    for (const k of ["accent", "accent_fg", "window_bg", "window_fg", "view_bg", "view_fg", "headerbar_bg", "sidebar_bg", "popover_bg", "secondary", "tertiary"]) if (isHex(colors[k])) p[k] = colors[k].toLowerCase();
    return p.accent || p.window_bg || p.view_bg ? p : null;
  }

  // Look's other options, each empty until it's chosen: rows, text, widths, corners, the light
  // and dark hours, Retro's Loud, chat without bubbles, your messages in a Rivet's color, faces as
  // initials, Home's pattern, how many items each of Home's sections shows (5 unless chosen), motion.
  const OPTIONS = { density: ["compact"], size: ["s", "l", "xl"], font: ["system"], note_font: ["mono", "serif"], width: ["narrow", "full"], retro: ["loud"], chat: ["flat"], bubbles: ["rivet"], faces: ["initials"], pattern: ["rays", "dots", "picture"], home_rows: ["3", "8"], motion: ["reduce"] };
  const isTime = (t) => typeof t === "string" && /^([01][0-9]|2[0-3]):[0-5][0-9]$/.test(t);
  function options(from) {
    const o = from || json("burrow-bubble-options") || {};
    const out = {};
    for (const [k, values] of Object.entries(OPTIONS)) out[k] = values.includes(o[k]) ? o[k] : "";
    const round = Number(o.round);
    out.round = o.round != null && o.round !== "" && round >= 0 && round <= 2 ? round : 1;
    out.light_at = isTime(o.light_at) ? o.light_at : "07:00";
    out.dark_at = isTime(o.dark_at) ? o.dark_at : "19:00";
    // The person's own picture behind Home, by the stamp the server gave it, and how much of the
    // view's color lies over it, in hundredths.
    out.picture = /^[0-9a-f]{16}$/.test(o.picture || "") ? o.picture : "";
    const dim = Number(o.dim);
    out.dim = o.dim != null && o.dim !== "" && dim >= 0 && dim <= 80 ? Math.round(dim) : 30;
    return out;
  }
  // Light or dark at a time of day ("HH:MM"), on a schedule that turns light at one time and
  // dark at another.
  function scheduled(now, lightAt, darkAt) {
    if (lightAt === darkAt) return "light";
    return lightAt < darkAt ? (now >= lightAt && now < darkAt ? "light" : "dark") : now >= darkAt && now < lightAt ? "dark" : "light";
  }
  // Is motion off: the system's setting, or Look's.
  const still = () => options().motion === "reduce" || matchMedia("(prefers-reduced-motion: reduce)").matches;

  // The look and the colors a choice gives: { look, theme, vars, chrome }.
  function resolve(ch, opts) {
    const comp = ch.source === "computer" ? ch.synced : {};
    let look = opts.look || comp.style || opts.ownLook;
    let theme = opts.theme || comp.theme || opts.ownTheme;
    if (look !== "retro") look = "modern";
    if (theme !== "light" && theme !== "dark") theme = opts.systemLight ? "light" : "dark";
    const retro = look === "retro";
    let pal = null, accent = "", second = "", third = "";
    if (ch.source === "palette") pal = schemePalette(ch.palette);
    else if (ch.source === "desktop") pal = sentPalette(ch.desktops[ch.desktop].colors);
    else {
      accent = ch.source === "computer" ? (isHex(comp.accent) ? comp.accent.toLowerCase() : "") : ch.accent;
      if (ch.source === "accent") {
        [second, third] = [ch.secondary, ch.tertiary];
        const dark = theme === "dark";
        const surf = surface(accent || "#d53f8c", dark ? ch.surface_dark : ch.surface_light, ch.tint, dark);
        if (surf) pal = ownPalette(dark, accent || "#d53f8c", surf);
      }
    }
    if (pal) {
      const [vars, dark, chrome] = paletteVars(pal, retro, accent, second, third, opts.loud);
      return { look, theme: dark ? "dark" : "light", vars, chrome };
    }
    // The look's own surfaces: nothing is set unless an accent or one of its two colors was chosen.
    const dark = theme === "dark";
    let vars = {};
    if (accent || second || third) {
      const a = accent || "#d53f8c";
      const made = accent ? madeRoles(a) : ["", ""];
      vars = accentVars(a, second || made[0], third || made[1], dark, retro, OWN[look + " " + theme]);
      if (!accent) for (const k of ["--accent", "--pink", "--on-accent", "--on-pink", "--sel", "--tint", "--link"]) delete vars[k];
    }
    return { look, theme, vars, chrome: "" };
  }

  function apply() {
    const html = document.documentElement;
    const q = new URLSearchParams(location.search);
    const o = options();
    let own = read("burrow-bubble-theme");
    if (own === "schedule") {
      const d = new Date();
      own = scheduled(String(d.getHours()).padStart(2, "0") + ":" + String(d.getMinutes()).padStart(2, "0"), o.light_at, o.dark_at);
    }
    const r = resolve(choice(), { look: q.get("look"), theme: q.get("theme"), ownLook: read("burrow-bubble-look"), ownTheme: own, systemLight: matchMedia("(prefers-color-scheme: light)").matches, loud: o.retro === "loud" });
    html.dataset.look = r.look;
    html.dataset.theme = r.theme;
    const data = { density: o.density, size: o.size, font: o.font, noteFont: o.note_font, width: o.width, retro: r.look === "retro" ? o.retro : "", chat: o.chat, faces: o.faces, pattern: o.pattern === "picture" && !o.picture ? "" : o.pattern, homeRows: o.home_rows, motion: o.motion };
    for (const [k, v] of Object.entries(data)) v ? (html.dataset[k] = v) : delete html.dataset[k];
    o.round === 1 ? html.style.removeProperty("--round") : html.style.setProperty("--round", String(o.round));
    if (data.pattern === "picture") {
      html.style.setProperty("--home-picture", 'url("/api/v1/look/picture/' + o.picture + '")');
      html.style.setProperty("--home-dim", o.dim + "%");
    } else for (const n of ["--home-picture", "--home-dim"]) html.style.removeProperty(n);
    for (const n of NAMES) html.style.removeProperty(n);
    for (const [n, v] of Object.entries(r.vars)) html.style.setProperty(n, v);
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.content = r.chrome || (r.look === "retro" ? (r.theme === "dark" ? "#2c1822" : "#e9dee5") : r.theme === "dark" ? "#303030" : "#eaeaec");
  }

  if (typeof document !== "undefined") apply();
  return { apply, choice, resolve, options, scheduled, still, mix, madeRoles, surface, ownPalette, schemePalette, themeOf, paletteVars, sentPalette, ratio, over, onFill, isDark, USUAL };
})();
if (typeof module !== "undefined") module.exports = RivetLook;
