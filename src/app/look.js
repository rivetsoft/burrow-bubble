"use strict";
// The look, set before the page draws so it never flashes another one: Modern or Retro, light or
// dark, and the colors. The colors come from one of three places, as in Rivet Shell's Settings:
// your computer (the look Rivet Notes, Rivet Edit or Rivet Terminal sync, which the server gives
// as /api/v1/settings/look), a palette (one of the color schemes every Rivet app offers, from
// rivet-look by way of schemes.js), or an accent. The choice is kept on this device, with the
// palette's colors, so nothing waits on the server here. ?look=retro and ?theme=light pick for one
// visit (and screenshots). Preferences, Look changes them and calls RivetLook.apply().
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
  const rgb = (c) => [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16));
  // As rivet-look's palette::mix and palette::luminance.
  const mix = (a, b, t) => "#" + rgb(a).map((x, i) => Math.min(255, Math.max(0, Math.round(x + (rgb(b)[i] - x) * t))).toString(16).padStart(2, "0")).join("");
  const luminance = (c) => (0.2126 * rgb(c)[0] + 0.7152 * rgb(c)[1] + 0.0722 * rgb(c)[2]) / 255;
  const NAMES = ["--view", "--chrome", "--pop", "--faint", "--field", "--bubble", "--surface", "--fg", "--strong", "--weak", "--line", "--btn", "--btn-h", "--sel", "--tint", "--accent", "--on-accent", "--link", "--outline", "--ink-line", "--ink-hard", "--hard", "--shadow", "--pink", "--blue", "--yellow"];
  // Each look's view color, which an accent's selection is mixed with.
  const VIEW = { "modern dark": "#242424", "modern light": "#ffffff", "retro dark": "#24121b", "retro light": "#f7f2f4" };

  // A scheme as a palette, as rivet-look's Scheme::palette_css makes it: its function color is the
  // accent, its keyword and type colors the secondary and tertiary, and the surfaces are steps from
  // its background toward its text.
  function paletteVars(p, retro) {
    const [bg, fg, , keyword, , , fn, type] = p.colors;
    const dark = p.dark;
    const hard = dark ? "#000000" : fg;
    const v = {
      "--view": bg,
      "--chrome": mix(bg, fg, 0.05),
      "--pop": mix(bg, fg, 0.1),
      "--faint": mix(bg, fg, 0.04),
      "--field": mix(bg, fg, dark ? 0.06 : 0.03),
      "--bubble": mix(bg, fg, 0.08),
      "--surface": dark ? mix(bg, fg, 0.05) : mix(bg, "#ffffff", 0.6),
      "--fg": fg,
      "--strong": mix(fg, dark ? "#ffffff" : "#000000", 0.5),
      "--weak": mix(bg, fg, 0.58),
      "--line": mix(bg, fg, 0.14),
      "--btn": mix(bg, fg, 0.11),
      "--btn-h": mix(bg, fg, 0.18),
      "--outline": retro ? mix(bg, fg, dark ? 0.2 : 0.24) : mix(bg, fg, 0.14),
      "--blue": keyword,
      "--yellow": type,
    };
    if (retro) Object.assign(v, { "--ink-line": dark ? mix(bg, fg, 0.45) : fg, "--ink-hard": hard });
    return [v, fn, bg];
  }

  function accentVars(a, dark, retro, view) {
    const tint = "rgba(" + rgb(a).join(", ") + ", " + (retro ? 0.2 : dark ? 0.16 : 0.1) + ")";
    return {
      "--accent": a,
      "--pink": a,
      "--on-accent": luminance(a) > 0.6 ? "#000000" : "#ffffff",
      "--link": dark ? mix(a, "#ffffff", 0.4) : mix(a, "#000000", 0.15),
      "--sel": mix(view, a, dark ? 0.35 : retro ? 0.55 : 0.3),
      "--tint": tint,
    };
  }

  // What's chosen: where the colors come from, the palette or accent, and what the computers sync.
  function choice() {
    const c = json("rivet-cloud-colors") || {};
    const synced = json("rivet-cloud-synced-look") || {};
    const has = Boolean(synced.theme || synced.accent || synced.style);
    const source = c.source === "palette" && c.palette ? "palette" : c.source === "accent" ? "accent" : c.source === "computer" || has ? "computer" : "accent";
    return { source, palette: c.palette || null, accent: c.accent || "", synced, has };
  }

  function apply() {
    const html = document.documentElement;
    const q = new URLSearchParams(location.search);
    const ch = choice();
    const comp = ch.source === "computer" ? ch.synced : {};
    let look = q.get("look") || comp.style || read("rivet-cloud-look");
    let theme = ch.source === "palette" ? (ch.palette.dark ? "dark" : "light") : q.get("theme") || comp.theme || read("rivet-cloud-theme");
    if (look !== "retro") look = "modern";
    if (theme !== "light" && theme !== "dark") theme = matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark";
    html.dataset.look = look;
    html.dataset.theme = theme;
    for (const n of NAMES) html.style.removeProperty(n);
    let vars = {}, accent = ch.source === "computer" ? comp.accent : ch.accent, view = VIEW[look + " " + theme];
    if (ch.source === "palette") [vars, accent, view] = paletteVars(ch.palette, look === "retro");
    if (accent && /^#[0-9a-f]{6}$/i.test(accent)) Object.assign(vars, accentVars(accent.toLowerCase(), theme === "dark", look === "retro", view));
    for (const [n, v] of Object.entries(vars)) html.style.setProperty(n, v);
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta) meta.content = vars["--chrome"] || (look === "retro" ? (theme === "dark" ? "#2c1822" : "#e9dee5") : theme === "dark" ? "#303030" : "#eaeaec");
  }

  apply();
  return { apply, choice, mix };
})();
