"use strict";
// The model picker under a Rivet's message field, as the desktop window has it: a chip with the
// provider's mark, the model and its reasoning level, opening a list of the models of each
// provider installed on the server, with a search, favorites at the top and older models apart.
// The model under the pointer, or the one in use on a phone, gets a card with its reasoning level
// and a favorite button. A pick is the Rivet's own model from its next message on.

const FAVORITES = "rivet-cloud-favorite-models";
const LEVELS = [["", "Default"], ["low", "Low"], ["medium", "Medium"], ["high", "High"]];
// The app's element; app.js names it `app`, but loads after this file.
const mpRoot = document.getElementById("app");

const MP = {
  open: false,
  q: "",
  flat: false, // "By provider" off
  card: "", // the model whose card shows, as provider:id
  older: false, // the Older models list is open
  favorites: (() => {
    try {
      return JSON.parse(localStorage.getItem(FAVORITES) || "[]");
    } catch (e) {
      return [];
    }
  })(),
};

// The providers installed on the server, with their models that are on.
function mpProviders() {
  return ((S.ov && S.ov.engines) || []).filter((e) => e.installed).map((e) => Object.assign({}, e, { models: (e.models || []).filter((m) => m.on !== false) })).filter((e) => e.models.length);
}

function mpFind(p, model) {
  const list = (((S.ov && S.ov.engines) || []).find((e) => e.id === p) || {}).models || [];
  const m = (model || "").trim().toLowerCase();
  return list.find((x) => x.id === m) || list.find((x) => !x.older && x.id.includes("-" + m + "-")) || null;
}

// What a Rivet's model setting names, as rivet-team reads it: provider, model and level.
function mpParse(setting) {
  const s = (setting || "").trim();
  const lower = s.toLowerCase();
  const ids = ["claude", "codex", "grok"];
  const split = (m) => {
    const at = m.lastIndexOf(":");
    const e = at < 0 ? "" : m.slice(at + 1).trim().toLowerCase();
    return LEVELS.some(([l]) => l && l === e) ? [m.slice(0, at).trim(), e] : [m.trim(), ""];
  };
  if (!s) return { p: "", model: "", effort: "" };
  if (ids.includes(lower)) return { p: lower, model: "", effort: "" };
  const at = s.indexOf(":");
  if (at > 0 && ids.includes(lower.slice(0, at))) {
    const [model, effort] = split(s.slice(at + 1));
    return { p: lower.slice(0, at), model, effort };
  }
  const p = /^(claude|opus|sonnet|haiku|fable)/.test(lower) ? "claude" : /^(codex|gpt|o1|o3|o4)/.test(lower) ? "codex" : lower.startsWith("grok") ? "grok" : "";
  const [model, effort] = split(s);
  return { p, model, effort };
}

const mpSetting = (p, model, effort) => p + (model ? ":" + model + (effort ? ":" + effort : "") : "");
const mpKey = (p, m) => p + ":" + m.id;
const mpMark = (p) => I("p" + p, "sm");

// The model a Rivet answers with: its own, else the first provider installed on the server.
function mpCurrent(r) {
  const pick = mpParse(r.model);
  if (!pick.p) pick.p = (mpProviders()[0] || {}).id || "";
  const engine = ((S.ov && S.ov.engines) || []).find((e) => e.id === pick.p);
  const known = pick.p && mpFind(pick.p, pick.model);
  pick.known = known;
  pick.name = known ? known.name : pick.model || (engine ? engine.name : "Pick a model");
  pick.level = known && known.reasoning && pick.effort ? LEVELS.find(([l]) => l === pick.effort)[1] : "";
  return pick;
}

function mpBar(r) {
  if (!r || r.archived) return "";
  const c = mpCurrent(r);
  const ro = computer() ? "" : " disabled";
  const chip =
    '<button class="mp-chip" data-act="mp-open" aria-expanded="' + MP.open + '" title="' + (ro ? "Changing a Rivet's model needs a computer's pairing" : "Pick the model this Rivet answers with") + '"' + ro + ">" +
    (c.p ? mpMark(c.p) : "") + '<span class="ell">' + esc(c.name) + "</span>" + (c.level ? '<span class="muted">' + c.level + "</span>" : "") + I("down", "sm mp-caret") + "</button>";
  return '<div class="mp-bar">' + chip + (MP.open && !ro ? mpPop(r, c) : "") + "</div>";
}

function mpPop(r, c) {
  return (
    '<div class="mp-pop" role="dialog" aria-label="Models"><div class="mp-list">' +
    '<div class="mp-head">' + I("search", "sm") + '<input id="rv-mp-q" placeholder="Search models" aria-label="Search models" autocomplete="off" value="' + esc(MP.q) + '">' +
    '<button class="mp-by" data-act="mp-flat" aria-pressed="' + !MP.flat + '" title="Group the models under their provider">By provider</button></div>' +
    '<div class="mp-items">' + mpItems(c) + "</div></div>" +
    '<div class="mp-side">' + mpSide(c) + "</div></div>"
  );
}

function mpRow(p, m, c) {
  const on = c.known && c.p === p && c.known.id === m.id;
  return '<button class="mp-row" data-act="mp-pick" data-key="' + esc(mpKey(p, m)) + '"' + (on ? ' aria-current="true"' : "") + ">" + mpMark(p) + '<span class="grow ell">' + esc(m.name) + "</span>" + (on ? I("check", "sm") : "") + "</button>";
}

function mpItems(c) {
  const q = MP.q.trim().toLowerCase();
  const providers = mpProviders();
  const matches = (e, m) => !q || m.name.toLowerCase().includes(q) || m.id.includes(q) || e.name.toLowerCase().includes(q);
  let h = "";
  const favs = MP.favorites.map((k) => mpParse(k)).map((f) => [providers.find((e) => e.id === f.p), f]).filter(([e]) => e).map(([e, f]) => [e, mpFind(f.p, f.model)]).filter(([e, m]) => m && matches(e, m));
  if (favs.length) h += '<div class="mp-h">' + I("star", "sm") + "Favorites</div>" + favs.map(([e, m]) => mpRow(e.id, m, c)).join("");
  for (const e of providers) {
    const list = e.models.filter((m) => (q || !m.older) && matches(e, m) && (q || !MP.favorites.includes(mpKey(e.id, m))));
    if (!list.length) continue;
    if (!MP.flat) h += '<div class="mp-h">' + mpMark(e.id) + esc(e.name) + "</div>";
    h += list.map((m) => mpRow(e.id, m, c)).join("");
  }
  if (!providers.length) h += '<p class="muted mp-none">Install a provider on the server, in Preferences under Providers, to pick a model.</p>';
  else if (!h) h += '<p class="muted mp-none">No models match “' + esc(MP.q.trim()) + "”.</p>";
  if (!q && providers.some((e) => e.models.some((m) => m.older))) h += '<button class="mp-row mp-older" data-act="mp-older" aria-expanded="' + MP.older + '">' + I("clock", "sm") + '<span class="grow">Older models</span>' + I("next", "sm") + "</button>";
  return h;
}

// Beside the list: the older models when they're open, and the card.
function mpSide(c) {
  let h = "";
  if (MP.older && !MP.q.trim()) {
    h += '<div class="mp-olders">';
    for (const e of mpProviders()) {
      const old = e.models.filter((m) => m.older);
      if (old.length) h += '<div class="mp-h">' + mpMark(e.id) + esc(e.name) + "</div>" + old.map((m) => mpRow(e.id, m, c)).join("");
    }
    h += "</div>";
  }
  const key = MP.card || (c.known ? mpKey(c.p, c.known) : "");
  const f = key && mpParse(key);
  const m = f && mpFind(f.p, f.model);
  if (!m) return h;
  const current = c.known && c.p === f.p && c.known.id === m.id;
  const effort = current ? c.effort : "";
  const fav = MP.favorites.includes(key);
  h += '<div class="mp-card"><div class="mp-name">' + mpMark(f.p) + esc(m.name) + "</div>";
  if (m.reasoning) {
    const at = Math.max(0, LEVELS.findIndex(([l]) => l === effort));
    h += '<div class="mp-kv"><span class="muted">Reasoning</span><span>' + LEVELS[at][1] + "</span></div>" +
      '<input type="range" class="mp-range" id="mp-effort" data-key="' + esc(key) + '" min="0" max="3" step="1" value="' + at + '" aria-label="Reasoning" aria-valuetext="' + LEVELS[at][1] + '" title="How long the model thinks before it answers. Higher is slower.">';
  }
  h += '<button class="btn mp-fav" data-act="mp-fav" data-key="' + esc(key) + '" aria-pressed="' + fav + '">' + I("star", "sm") + (fav ? "Remove from Favorites" : "Add to Favorites") + "</button></div>";
  return h;
}

function mpRefresh(part) {
  const r = openRivet() || rivets().find((x) => x.conv === S.conv);
  const box = mpRoot.querySelector(".mp-pop");
  if (!r || !box) return draw();
  const c = mpCurrent(r);
  if (part !== "side") box.querySelector(".mp-items").innerHTML = mpItems(c);
  box.querySelector(".mp-side").innerHTML = mpSide(c);
}

function mpChoose(key, effortIndex) {
  const r = rivets().find((x) => x.conv === S.conv);
  if (!r) return;
  const f = mpParse(key);
  const m = mpFind(f.p, f.model);
  const c = mpCurrent(r);
  const effort = effortIndex != null ? LEVELS[effortIndex][0] : m && m.reasoning ? c.effort : "";
  const setting = mpSetting(f.p, m ? m.id : f.model, m && m.reasoning ? effort : "");
  r.model = setting;
  if (effortIndex == null) MP.open = false;
  draw();
  api("PATCH", "/api/v1/riveting/rivets/" + encodeURIComponent(r.id), { model: setting }).catch((e) => toast(e.message));
}

function mpClick(act, el) {
  if (act === "mp-open") {
    Object.assign(MP, { open: !MP.open, q: "", card: "", older: false });
    draw();
    const q = $("#rv-mp-q");
    if (q && matchMedia("(hover: hover)").matches) q.focus();
    return;
  }
  if (act === "mp-flat") return (MP.flat = !MP.flat), mpRefresh();
  if (act === "mp-older") return (MP.older = !MP.older), (MP.card = ""), mpRefresh("side");
  if (act === "mp-pick") return mpChoose(el.dataset.key);
  if (act === "mp-fav") {
    const k = el.dataset.key;
    MP.favorites = MP.favorites.includes(k) ? MP.favorites.filter((x) => x !== k) : MP.favorites.concat([k]);
    remember(FAVORITES, MP.favorites);
    return mpRefresh();
  }
}

mpRoot.addEventListener("input", (e) => {
  if (e.target.id === "rv-mp-q") return (MP.q = e.target.value), mpRefresh();
});
mpRoot.addEventListener("change", (e) => {
  if (e.target.id === "mp-effort") mpChoose(e.target.dataset.key, +e.target.value);
});
// On a computer, the model under the pointer gets the card; a phone shows the one in use.
mpRoot.addEventListener("mouseover", (e) => {
  const row = e.target.closest(".mp-row[data-key]");
  if (!row || !matchMedia("(hover: hover)").matches || MP.card === row.dataset.key) return;
  MP.card = row.dataset.key;
  if (!row.closest(".mp-olders")) MP.older = false;
  mpRefresh("side");
});
// The path is the one the click had when it happened, so a part of the picker redrawn by the
// click still counts as inside.
document.addEventListener("click", (e) => {
  if (MP.open && !e.composedPath().some((n) => n.classList && n.classList.contains("mp-bar"))) (MP.open = false), draw();
});
document.addEventListener("keydown", (e) => {
  if (MP.open && e.key === "Escape") (MP.open = false), draw();
});
