"use strict";
// The Rivet app for phones. It pairs with a code, then shows the person's Rivets, rooms and board
// through the same API and event stream as Riveting's window. Chats come from the server each
// time, and a message is sent only while it answers. The phone keeps only the look and the
// Bookmarks tab's last list, and the Notes tab's last lists and the notes last read, with any
// edits to either that are waiting for the server.

const ICONS = {
  chat: '<path d="M4 5h16v11H9l-5 4z"/>',
  board: '<rect x="3.5" y="4" width="5" height="16" rx="1.5"/><rect x="10" y="4" width="5" height="11" rx="1.5"/><rect x="16.5" y="4" width="4" height="7" rx="1.5"/>',
  server: '<rect x="4" y="4" width="16" height="7" rx="1.5"/><rect x="4" y="13" width="16" height="7" rx="1.5"/><path d="M8 7.5h.01M8 16.5h.01"/>',
  back: '<path d="M15 5l-7 7 7 7"/>',
  send: '<path d="M4 12l16-8-6 16-2.5-6.5z"/>',
  stop: '<rect x="6" y="6" width="12" height="12" rx="2"/>',
  lock: '<rect x="5" y="11" width="14" height="9" rx="2"/><path d="M8 11V8a4 4 0 018 0v3"/>',
  phone: '<rect x="7" y="3" width="10" height="18" rx="2"/><path d="M11 18h2"/>',
  people: '<circle cx="9" cy="8.5" r="3.5"/><path d="M3 20c0-3.3 2.7-6 6-6s6 2.7 6 6"/><path d="M16 4.6a3.5 3.5 0 010 7.8M21 20c0-2.8-1.7-5-4-5.7"/>',
  off: '<path d="M3 3l18 18"/><path d="M8.5 16.5a5 5 0 017 0M5 12.5a10 10 0 014.2-2.4M19 12.5a10 10 0 00-3.3-2.1M2 8.8a15 15 0 015.1-2.6M22 8.8a15 15 0 00-9.3-3.7"/><path d="M12 20h.01"/>',
  warn: '<path d="M12 4l9 16H3z"/><path d="M12 10v4M12 17h.01"/>',
  info: '<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5M12 8h.01"/>',
  refresh: '<path d="M20 11a8 8 0 10-2.3 5.7"/><path d="M20 4v7h-7"/>',
  door: '<path d="M14 4h5v16h-5M10 8l-4 4 4 4M6 12h10"/>',
  down: '<path d="M6 9l6 6 6-6"/>',
  check: '<path d="M5 12.5l4.5 4.5L19 7.5"/>',
  cal: '<rect x="4" y="5" width="16" height="15" rx="2"/><path d="M4 10h16M8 3v4M16 3v4"/>',
  mark: '<path d="M6.5 4h11v16l-5.5-4-5.5 4z"/>',
  note: '<path d="M6 3.5h8.5L19 8v12.5H6z"/><path d="M14 3.5V8h5M9 12.5h7M9 16h5"/>',
  folder: '<path d="M3.5 6.5h6l2 2h9v10h-17z"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  edit: '<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="M13.5 6.5l4 4"/>',
};
const I = (n, cls) => '<svg class="i' + (cls ? " " + cls : "") + '" viewBox="0 0 24 24" aria-hidden="true">' + (ICONS[n] || "") + "</svg>";
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const $ = (sel) => document.querySelector(sel);
const app = document.getElementById("app");

// The Bookmarks tab's copy on this phone, so it works without a connection.
const MARKS = "rivet-cloud-bookmarks";
const WAITING = "rivet-cloud-bookmarks-waiting";
const CLOCK = "rivet-cloud-bookmarks-clock";
// The Notes tab's copy: { vaults, lists: { vault: notes }, texts: { "vault/path": { version, text } } },
// and its saves waiting for the server.
const NOTES = "rivet-cloud-notes";
const NOTES_WAITING = "rivet-cloud-notes-waiting";
function remember(key, value) {
  try {
    if (value == null) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(value));
  } catch (e) {}
}
function recall(key) {
  try {
    return JSON.parse(localStorage.getItem(key) || "null");
  } catch (e) {
    return null;
  }
}

const S = {
  me: null, // { person, device }
  ov: null, // the overview: person, rivets, rooms, busy
  board: null,
  cal: null, // the next two weeks: { calendars, events }
  convs: {}, // conv key -> { title, count, lines: { index: line }, from }
  asks: {}, // Rivet id or name -> { sentence, kind }
  tab: "rivets",
  conv: null,
  aside: {}, // conv key + index -> open
  drafts: {},
  online: true,
  events: null,
  installer: null,
  sending: false,
  reg: null, // the service worker's registration, once it's registered
  push: null, // this phone's notifications: { key, state: on, off, blocked or unsupported }
  marks: recall(MARKS), // the bookmarks last seen: { groups, version, clock }
  waiting: recall(WAITING) || [], // bookmark edits not yet taken by the server
  markQuery: "",
  markEdit: null, // the bookmark being added or changed: { id, name, url, note, group }
  notes: recall(NOTES) || { vaults: null, lists: {}, texts: {} },
  notesWaiting: recall(NOTES_WAITING) || [], // saves not yet taken: { vault, path, base, text }
  vault: null, // the vault open in the Notes tab
  noteQuery: "",
  note: null, // the note open: { vault, path, version, text, editing, isNew }
};

// --- Talking to the server ---------------------------------------------------------------

class Failed extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

async function api(method, path, body) {
  let res;
  try {
    res = await fetch(path, { method, credentials: "same-origin", headers: body ? { "Content-Type": "application/json" } : {}, body: body ? JSON.stringify(body) : undefined });
  } catch (e) {
    setOnline(false);
    throw new Failed(0, "Rivet Cloud isn't reachable. Check your connection, then try again.");
  }
  setOnline(true);
  if (res.status === 204) return null;
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Failed(res.status, data.error || "The server couldn't do that (" + res.status + ").");
  return data;
}

function setOnline(on) {
  if (S.online === on) return;
  S.online = on;
  if (on && S.me) refresh();
  else draw();
}

async function boot() {
  if ("serviceWorker" in navigator && !S.reg) S.reg = navigator.serviceWorker.register("sw.js", { scope: "./" }).catch(() => null);
  try {
    S.me = await api("GET", "/api/v1/me");
  } catch (e) {
    S.me = null;
    if (e.status === 401) return drawPair();
    return drawUnreachable();
  }
  await refresh();
  // The share sheet sent a page: add it as a bookmark.
  const shared = new URLSearchParams(location.search);
  if (shared.has("url") || shared.has("text")) {
    const url = shared.get("url") || ((shared.get("text") || "").match(/https?:\/\/\S+/) || [""])[0];
    history.replaceState(null, "", location.pathname);
    if (url) {
      S.tab = "bookmarks";
      await syncMarks().catch(() => {});
      openMark("", { name: shared.get("title") || "", url });
    }
  }
  // A notification opened the app: show its conversation.
  const linked = location.hash.startsWith("#conv=") ? decodeURIComponent(location.hash.slice(6)) : "";
  if (linked) {
    history.replaceState(null, "", location.pathname + location.search);
    openConv(linked);
  }
}

// Everything again: after starting, after the connection comes back, or when the server says
// the stream missed too much.
async function refresh() {
  try {
    const ov = await api("GET", "/api/v1/riveting");
    S.ov = ov;
    S.asks = {};
    for (const a of ov.asks || []) S.asks[a.rivet] = { sentence: a.sentence, kind: a.type === "ask" ? "token" : "missing" };
    for (const key of Object.keys(S.convs)) if (key !== S.conv) delete S.convs[key];
    if (S.conv) await loadConv(S.conv);
    if (S.tab === "board") await loadBoard();
    if (S.tab === "calendar") await loadCalendar();
    if (S.tab === "bookmarks" || S.waiting.length) await syncMarks().catch((e) => { if (e.status !== 0) throw e; });
    if (S.tab === "notes" || S.notesWaiting.length) await loadNotes().catch((e) => { if (e.status !== 0) throw e; });
    follow(ov.event);
  } catch (e) {
    if (e.status === 401) return signedOut();
    if (e.status === 403) S.ov = { rivets: [], rooms: [], busy: [], none: e.message };
  }
  draw();
}

function follow(last) {
  if (S.events) S.events.close();
  const es = new EventSource("/api/v1/events" + (last != null ? "?last=" + encodeURIComponent(last) : ""));
  S.events = es;
  es.onopen = () => setOnline(true);
  es.onmessage = (m) => {
    let ev;
    try {
      ev = JSON.parse(m.data);
    } catch (e) {
      return;
    }
    onEvent(ev);
  };
  es.onerror = () => {
    // The browser reconnects on its own; ask the server whether it's there at all.
    if (es.readyState === EventSource.CLOSED) setTimeout(() => S.events === es && boot(), 3000);
    api("GET", "/api/v1/me").catch((e) => e.status === 401 && signedOut());
  };
}

function onEvent(ev) {
  const ov = S.ov;
  if (!ov) return;
  switch (ev.type) {
    case "line":
    case "ended": {
      const c = S.convs[ev.conv];
      if (c) {
        c.lines[ev.index] = ev.line;
        c.count = Math.max(c.count, ev.index + 1);
      }
      setLast(ev.conv, ev.line);
      if (ev.type === "ended") clearAsk(ev.line.speaker);
      break;
    }
    case "count": {
      const c = S.convs[ev.conv];
      if (c && ev.count < c.count) loadConv(ev.conv).then(draw);
      else if (c) c.count = ev.count;
      break;
    }
    case "busy":
    case "idle": {
      const busy = new Set(ov.busy || []);
      if (ev.type === "busy") busy.add(ev.conv);
      else busy.delete(ev.conv);
      ov.busy = [...busy];
      break;
    }
    case "ask":
      if (!S.asks[ev.rivet]) toast(nameOf(ev.rivet) + " needs you.");
      S.asks[ev.rivet] = { sentence: ev.sentence, kind: "token" };
      break;
    case "missing":
      S.asks[ev.rivet] = { sentence: ev.sentence, kind: "missing" };
      break;
    case "answered":
      delete S.asks[ev.rivet];
      break;
    case "refused":
      toast(ev.name + " asked to run something on the server, and Rivet Cloud refused.");
      break;
    case "rivets":
      ov.rivets = ev.rivets;
      break;
    case "rooms":
      ov.rooms = ev.rooms;
      break;
    case "reload":
      return refresh();
    default:
      return;
  }
  draw();
}

function setLast(conv, line) {
  const it = (S.ov.rivets || []).concat(S.ov.rooms || []).find((x) => x.conv === conv);
  if (!it || !line || (!line.text && line.state !== "working")) return;
  const text = line.text.length > 140 ? line.text.slice(0, 139) + "…" : line.text;
  it.last = { speaker: line.speaker, text, at: line.at, state: line.state };
}

async function loadConv(key) {
  const head = await api("GET", "/api/v1/riveting/chats/" + encodeURIComponent(key) + "/lines?from=0&limit=1");
  const from = Math.max(0, head.count - 200);
  const page = from ? await api("GET", "/api/v1/riveting/chats/" + encodeURIComponent(key) + "/lines?from=" + from + "&limit=200") : await api("GET", "/api/v1/riveting/chats/" + encodeURIComponent(key) + "/lines?from=0&limit=200");
  const lines = {};
  for (const l of page.lines) lines[l.index] = l.line;
  S.convs[key] = { title: page.title, count: page.count, lines, from };
}

// The next two weeks of the person's calendars on the server, read only. The server is asked from
// the day before, as its days may start hours before or after this phone's.
async function loadCalendar() {
  const from = new Date(Date.now() - 864e5);
  const day = from.getFullYear() + "-" + String(from.getMonth() + 1).padStart(2, "0") + "-" + String(from.getDate()).padStart(2, "0");
  S.cal = await api("GET", "/api/v1/calendar?from=" + day + "&days=16");
}

// Sends the bookmark edits waiting here, then reads the list again. While the server can't be
// reached the edits stay waiting and the list stays as this phone left it.
async function syncMarks() {
  if (S.waiting.length) {
    const sending = S.waiting.slice();
    try {
      await api("POST", "/api/v1/bookmarks/changes", { since: (S.marks && S.marks.version) || 0, changes: sending });
    } catch (e) {
      if (e.status === 0 || e.status === 401) throw e;
      toast(e.message);
    }
    S.waiting = S.waiting.slice(sending.length);
    remember(WAITING, S.waiting.length ? S.waiting : null);
  }
  S.marks = await api("GET", "/api/v1/bookmarks");
  remember(MARKS, S.marks);
}

async function loadBoard() {
  S.board = await api("GET", "/api/v1/riveting/board");
}

function signedOut() {
  if (S.events) S.events.close();
  S.events = null;
  S.me = S.ov = S.marks = null;
  S.waiting = [];
  for (const k of [MARKS, WAITING, CLOCK, NOTES, NOTES_WAITING]) remember(k, null);
  S.notes = { vaults: null, lists: {}, texts: {} };
  S.notesWaiting = [];
  S.vault = S.note = null;
  drawPair("This phone was signed out. Pair it again with a new code.");
}

// --- Words and small pieces --------------------------------------------------------------

const rivets = () => (S.ov && S.ov.rivets) || [];
const rivetBy = (idOrName) => rivets().find((r) => r.id === idOrName || r.name === idOrName);
const nameOf = (idOrName) => (rivetBy(idOrName) || { name: idOrName }).name;
const askFor = (r) => S.asks[r.id] || S.asks[r.name];
function clearAsk(name) {
  const r = rivetBy(name);
  if (r) delete S.asks[r.id], delete S.asks[r.name];
}
// The name the person's own lines carry.
const mine = (l) => l.speaker === ((S.ov && S.ov.me) || "Rivet");
const busy = (conv) => (S.ov && S.ov.busy || []).includes(conv);

function face(r, small) {
  const color = r && r.face && /^#[0-9a-f]{6}$/i.test(r.face.color) ? r.face.color.slice(1).toLowerCase() : "e9dee5";
  return '<span class="face' + (small ? " s" : "") + '"><img src="faces/' + color + '.svg" alt=""></span>';
}

function when(at) {
  if (!at) return "";
  const d = new Date(at > 1e12 ? at : at * 1000);
  const now = new Date();
  const time = d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  if (d.toDateString() === now.toDateString()) return time;
  const days = (now - d) / 864e5;
  if (days < 6) return d.toLocaleDateString([], { weekday: "short" }) + " " + time;
  return d.toLocaleDateString([], { month: "short", day: "numeric" });
}

// A reply's text as the window shows it: paragraphs, code, links and @mentions, all escaped first.
function rich(text) {
  const names = rivets().map((r) => r.name).filter(Boolean);
  return String(text || "")
    .split(/\n{2,}/)
    .map((para) => {
      let h = esc(para);
      h = h.replace(/`([^`\n]+)`/g, "<code>$1</code>");
      h = h.replace(/\*\*([^*\n]+)\*\*/g, "<b>$1</b>");
      h = h.replace(/(^|[\s(])(https?:\/\/[^\s<)]+)/g, '$1<a href="$2" target="_blank" rel="noopener noreferrer">$2</a>');
      h = h.replace(/(^|[\s(])@([\p{L}\p{N}_-]+)/gu, (m, pre, n) => (names.includes(n) || n === "everyone" ? pre + '<span class="mention">@' + n + "</span>" : m));
      return "<p>" + h.replace(/\n/g, "<br>") + "</p>";
    })
    .join("");
}

let toastTimer = 0;
function toast(text) {
  const t = document.getElementById("toast");
  t.textContent = text;
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.hidden = true), 4000);
}

// --- Screens -----------------------------------------------------------------------------

function drawPair(note) {
  app.innerHTML =
    '<div class="site"><div class="site-top"><img src="icon.svg" alt=""><span class="name">Rivet Cloud</span></div><main>' +
    '<form id="pair" class="card pad stack" autocomplete="off">' +
    "<div><h2>Pair This Phone</h2><p class=\"muted\">On a paired computer, open Devices and choose Pair a Device, then Phone. Type the code it shows.</p></div>" +
    '<label class="field"><span>Pairing code</span><input class="input code" id="code" inputmode="numeric" autocomplete="one-time-code" placeholder="000 000" maxlength="9" required></label>' +
    '<label class="field"><span>This phone\'s name</span><input class="input" id="device" maxlength="60" required></label>' +
    '<button class="btn accent big wide" id="pair-go">' + I("phone") + "Pair Phone</button>" +
    '<div class="err" id="pair-err" role="alert">' + esc(note || "") + "</div>" +
    "</form>" +
    '<p class="hint">The code works once, for 2 minutes. A phone can read and write to your Rivets, but can\'t pair devices or sign in to providers.</p>' +
    "</main></div>";
  const device = $("#device");
  device.value = /iPhone/.test(navigator.userAgent) ? "iPhone" : /iPad/.test(navigator.userAgent) ? "iPad" : /Android/.test(navigator.userAgent) ? "Android phone" : "Phone";
  $("#code").addEventListener("input", (e) => {
    const d = e.target.value.replace(/\D/g, "").slice(0, 6);
    e.target.value = d.length > 3 ? d.slice(0, 3) + " " + d.slice(3) : d;
  });
  $("#pair").addEventListener("submit", async (e) => {
    e.preventDefault();
    const go = $("#pair-go");
    go.disabled = true;
    go.setAttribute("aria-busy", "true");
    try {
      await api("POST", "/api/v1/pair", { code: $("#code").value.replace(/\s/g, ""), device: device.value.trim(), browser: true });
      await boot();
    } catch (err) {
      $("#pair-err").textContent = err.message;
      go.disabled = false;
      go.removeAttribute("aria-busy");
    }
  });
}

function drawUnreachable() {
  app.innerHTML =
    '<div class="app"><div class="banner">' + I("off") + '<div class="grow">Rivet Cloud isn\'t reachable. Your Rivets are still on the server.</div></div>' +
    '<div class="scroll"><div class="empty"><div class="big-ic">' + I("server") + '</div><div class="ttl">Waiting for the server</div><p class="muted">This opens your Rivets as soon as your server answers.</p>' +
    '<button class="btn accent" data-act="retry">' + I("refresh") + "Try Again</button></div></div></div>";
}

// Draws the whole app from the state. A chat keeps its scroll at the bottom if it was there, and
// what's in the composer survives because the draft is kept as it's typed.
function draw() {
  if (!S.me) return;
  const old = $(".scroll");
  const pinned = !old || old.scrollHeight - old.scrollTop - old.clientHeight < 60;
  const keep = old ? old.scrollTop : 0;
  const view = S.conv ? "c:" + S.conv : S.tab === "bookmarks" && S.markEdit ? "m:" + (S.markEdit.id || "new") : S.tab === "notes" && S.note ? (S.note.editing ? "e:" : "n:") + S.note.vault + "/" + S.note.path : S.tab === "notes" ? "t:notes/" + (S.vault || "") : "t:" + S.tab;
  // A form keeps what's typed in it: nothing redraws it until it's closed.
  if ((view.startsWith("m:") || view.startsWith("e:")) && app.dataset.view === view) return;
  const active = document.activeElement;
  const focused = active && (active.id === "say" || active.id === "mark-q" || active.id === "note-q") ? active.id : "";
  const sel = focused ? [active.selectionStart, active.selectionEnd] : null;
  const sameView = app.dataset.view === view;

  app.innerHTML = S.conv ? chatScreen() : '<div class="app"><div class="main">' + tabScreen() + "</div>" + tabBar() + "</div>";
  app.dataset.view = view;
  // Each calendar's color, set here since the page's policy allows no inline styles.
  for (const dot of app.querySelectorAll(".dot[data-color]")) if (dot.dataset.color) dot.style.background = dot.dataset.color;

  const scroll = $(".scroll");
  if (scroll) scroll.scrollTop = S.conv && (pinned || !sameView) ? scroll.scrollHeight : sameView ? keep : 0;
  const say = $("#say");
  if (say) grow(say);
  const back = focused && document.getElementById(focused);
  if (back) {
    back.focus();
    back.setSelectionRange(sel[0], sel[1]);
  }
  const first = $("#m-name") || $("#note-title") || $("#note-text");
  if (first && !sameView) first.focus();
}

function offlineBanner() {
  return S.online ? "" : '<div class="banner" role="status">' + I("off") + "<div class=\"grow\">Rivet Cloud isn't reachable. This shows the last you saw, and sending is off until it answers.</div></div>";
}

function tabBar() {
  const asks = rivets().filter((r) => askFor(r)).length;
  const tab = (id, icon, label, badge) => '<button role="tab" data-act="tab" data-tab="' + id + '" aria-selected="' + (S.tab === id) + '"><span class="ic">' + I(icon) + "</span>" + label + (badge ? '<span class="badge">' + badge + "</span>" : "") + "</button>";
  return '<nav class="tabs" role="tablist">' + tab("rivets", "chat", "Rivets", asks) + tab("board", "board", "Board") + tab("calendar", "cal", "Calendar") + tab("notes", "note", "Notes") + tab("bookmarks", "mark", "Bookmarks") + tab("server", "server", "Server") + "</nav>";
}

function bar(title, sub, extra) {
  return '<header class="top"><h1 class="titles"><span class="ell">' + esc(title) + "</span>" + (sub ? '<span class="muted ell">' + esc(sub) + "</span>" : "") + "</h1>" + (extra || "") + "</header>";
}

function tabScreen() {
  if (S.tab === "board") return bar("Board") + offlineBanner() + '<div class="scroll">' + boardList() + "</div>";
  if (S.tab === "calendar") return bar("Calendar") + offlineBanner() + '<div class="scroll">' + agenda() + "</div>";
  if (S.tab === "bookmarks") return S.markEdit ? markForm() : bookmarks();
  if (S.tab === "notes") return S.note ? (S.note.editing ? noteForm() : noteScreen()) : S.vault ? noteList() : vaultList();
  if (S.tab === "server") return bar("Server") + offlineBanner() + '<div class="scroll">' + serverPage() + "</div>";
  return bar("Rivets", S.ov && S.ov.person ? "Hi, " + S.ov.person : "") + offlineBanner() + '<div class="scroll">' + roster() + "</div>";
}

function lastLine(it) {
  const l = it.last;
  if (busy(it.conv) || (l && l.state === "working")) return '<span class="working">Working <span class="dots"><i></i><i></i><i></i></span></span>';
  if (!l) return "No messages yet";
  return esc((mine(l) ? "You: " : it.members ? l.speaker + ": " : "") + l.text.replace(/\s+/g, " "));
}

function roster() {
  if (!S.ov) return '<div class="empty"><div class="spin"></div></div>';
  if (S.ov.none) return '<div class="empty"><div class="big-ic">' + I("people") + '</div><div class="ttl">No Rivets here</div><p class="muted">' + esc(S.ov.none) + "</p></div>";
  const shown = rivets().filter((r) => !r.archived);
  if (!shown.length) return '<div class="empty"><div class="big-ic">' + I("chat") + '</div><div class="ttl">No Rivets yet</div><p class="muted">Add one in Riveting on a computer, and it shows up here.</p></div>';
  let h = '<div class="hd"><span class="t">Rivets</span></div><div class="boxed">';
  for (const r of shown) {
    const ask = askFor(r);
    h +=
      '<button class="item" data-act="open" data-conv="' + esc(r.conv) + '">' + face(r) +
      '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(r.name) + (r.title ? ' <span class="sub">' + esc(r.title) + "</span>" : "") + '</span><span class="sub tnum">' + when(r.last && r.last.at) + "</span></span>" +
      '<span class="row"><span class="sub ell grow">' + lastLine(r) + "</span>" + (ask ? '<span class="chip warn">Needs you</span>' : "") + "</span></span></button>";
  }
  h += "</div>";
  const rooms = (S.ov.rooms || []);
  if (rooms.length) {
    h += '<div class="hd c1"><span class="t">Rooms</span></div><div class="boxed">';
    for (const room of rooms) {
      const members = (room.members || []).map(rivetBy).filter(Boolean).slice(0, 3);
      h +=
        '<button class="item" data-act="open" data-conv="' + esc(room.conv) + '"><span class="faces">' + (members.map((m) => face(m, true)).join("") || face(null, true)) + "</span>" +
        '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(room.name) + '</span><span class="sub tnum">' + when(room.last && room.last.at) + "</span></span>" +
        '<span class="sub ell block">' + lastLine(room) + "</span></span></button>";
    }
    h += "</div>";
  }
  return h + '<div class="gap"></div>';
}

function boardList() {
  if (!S.board) return '<div class="empty"><div class="spin"></div></div>';
  const tasks = S.board.tasks || [];
  if (!tasks.length) return '<div class="empty"><div class="big-ic">' + I("board") + '</div><div class="ttl">No cards yet</div><p class="muted">Cards appear here when a Rivet puts one on the board.</p></div>';
  const order = [];
  for (const t of tasks) if (!order.some((c) => c.column === t.column)) order.push({ column: t.column, state: t.state });
  let h = '<div class="cols">';
  order.forEach((col, n) => {
    const these = tasks.filter((t) => t.column === col.column);
    h += '<div class="hd c' + (n % 4) + '"><span class="t">' + esc(col.column) + '</span><span class="sub">' + these.length + '</span></div><div class="list">';
    for (const t of these) {
      const r = rivetBy(t.rivet);
      const cls = /need|wait|block/i.test(t.state) ? "needs" : /work|doing|progress/i.test(t.state) ? "working" : /done/i.test(t.state) ? "done" : "";
      h += '<button class="bcard ' + cls + '"' + (t.conv ? ' data-act="open" data-conv="' + esc(t.conv) + '"' : "") + '><span class="ttl">' + esc(t.title) + "</span>" + (r ? '<span class="row small muted">' + face(r, true) + esc(r.name) + "</span>" : "") + "</button>";
    }
    h += "</div>";
  });
  return h + "</div>";
}

// Events by this phone's days: all-day ones on each day they cover, timed ones at this phone's
// time (the server sends those as instants), floating ones at the time written.
function agenda() {
  if (!S.cal) return '<div class="empty"><div class="spin"></div></div>';
  const key = (d) => d.getFullYear() * 10000 + (d.getMonth() + 1) * 100 + d.getDate();
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const days = new Map();
  for (let i = 0; i < 14; i++) days.set(key(new Date(today.getFullYear(), today.getMonth(), today.getDate() + i)), []);
  const local = (s) => (s.length === 10 ? new Date(s + "T00:00:00") : new Date(s));
  for (const ev of S.cal.events || []) {
    const start = local(ev.start), end = local(ev.end);
    if (ev.all_day) {
      for (const d = new Date(start); d < end || +d === +start; d.setDate(d.getDate() + 1)) if (days.has(key(d))) days.get(key(d)).push({ ev, start });
    } else if (days.has(key(start))) days.get(key(start)).push({ ev, start, end });
  }
  const time = (d) => d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  let h = "", n = 0;
  for (const [k, list] of days) {
    if (!list.length) continue;
    list.sort((a, b) => (b.ev.all_day - a.ev.all_day) || a.start - b.start);
    const d = new Date(Math.floor(k / 10000), (Math.floor(k / 100) % 100) - 1, k % 100);
    const offset = Math.round((d - today) / 864e5);
    const name = d.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" });
    h += '<div class="hd c' + (n++ % 4) + '"><span class="t">' + esc(offset === 0 ? "Today · " + name : offset === 1 ? "Tomorrow · " + name : name) + '</span></div><div class="boxed">';
    for (const { ev, start, end } of list) {
      const cal = (S.cal.calendars || [])[ev.calendar] || {};
      const color = /^#[0-9a-f]{6}$/i.test(cal.color || "") ? cal.color : "";
      const when = ev.all_day ? "All day" : time(start) + " – " + time(end);
      h += '<div class="item calev"><span class="dot" data-color="' + color + '"></span><span class="grow"><span class="ttl ell block">' + esc(ev.summary || "Untitled event") + '</span><span class="sub ell block">' + esc([when, ev.location, cal.name].filter(Boolean).join(" · ")) + "</span></span></div>";
    }
    h += "</div>";
  }
  if (!h) return '<div class="empty"><div class="big-ic">' + I("cal") + '</div><div class="ttl">Nothing in the next two weeks</div><p class="muted">Events from Rivet Calendar\'s Rivet Cloud account, and from calendar apps signed in with an app password, show here.</p></div>';
  return h + '<p class="muted foot">Add and change events in Rivet Calendar or your phone\'s calendar app.</p><div class="gap"></div>';
}

const pad6 = (n) => String(n).padStart(6, "0");
function hostOf(url) {
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch (e) {
    return "";
  }
}
// An address as typed, made whole: https unless it's this network's.
function fullUrl(t) {
  t = t.trim();
  if (!t) return "";
  if (/^(localhost|[\d.]+|[^/:]*\.(local|lan|home))(:\d+)?(\/|$)/i.test(t)) return "http://" + t;
  return /^[a-z][a-z0-9+.-]*:/i.test(t) ? t : "https://" + t;
}
function newId() {
  const b = new Uint8Array(8);
  crypto.getRandomValues(b);
  return Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
}
function findMark(id) {
  for (const g of (S.marks && S.marks.groups) || []) for (const l of g.links) if (l.id === id) return { g, l };
  return null;
}

// The next clock for an edit made here: after this phone's last one and after the newest the
// server has, so an edit made now wins over what this phone saw. The server moves one from the
// future back to its own time.
function tick() {
  const device = String((S.me && S.me.device && S.me.device.id) || "").replace(/[^A-Za-z0-9]/g, "").slice(0, 32) || "phone";
  const c = recall(CLOCK) || { ms: 0, n: 0 };
  const seen = /^(\d{13})\.(\d{4})\./.exec((S.marks && S.marks.clock) || "");
  if (seen && (+seen[1] > c.ms || (+seen[1] === c.ms && +seen[2] > c.n))) [c.ms, c.n] = [+seen[1], +seen[2]];
  const now = Date.now();
  if (now > c.ms) [c.ms, c.n] = [now, 0];
  else if (c.n >= 9999) [c.ms, c.n] = [c.ms + 1, 0];
  else c.n++;
  remember(CLOCK, c);
  return String(c.ms).padStart(13, "0") + "." + String(c.n).padStart(4, "0") + "." + device;
}

// Fields changed here, waiting to be sent, each as one change the way a computer sends it.
function change(record, fields) {
  for (const [field, value] of Object.entries(fields)) S.waiting.push({ record, field, value: String(value).replace(/[\r\n]+/g, " "), clock: tick() });
  remember(WAITING, S.waiting);
}

// --- Notes ---------------------------------------------------------------------------------
// The vaults Rivet Notes syncs. Lists and the notes last read are kept on this phone, so the tab
// reads without a connection; a save sends the note with the version it was edited on. When
// another device changed it since, the server merges the two, or when they changed the same
// lines this phone's text is saved beside it as a conflict copy, as on a computer.

const notesKept = () => {
  const keys = Object.keys(S.notes.texts);
  for (const k of keys.slice(0, Math.max(0, keys.length - 40))) delete S.notes.texts[k];
  remember(NOTES, S.notes);
};

// Raw requests for a note's text.
async function noteFetch(method, path, body) {
  let res;
  try {
    res = await fetch(path, { method, credentials: "same-origin", headers: body != null ? { "Content-Type": "text/markdown; charset=utf-8" } : {}, body: body != null ? body : undefined });
  } catch (e) {
    setOnline(false);
    throw new Failed(0, "Rivet Cloud isn't reachable. Check your connection, then try again.");
  }
  setOnline(true);
  return res;
}

const fileUrl = (vault, path, base) => "/api/v1/notes/" + encodeURIComponent(vault) + "/file?path=" + encodeURIComponent(path) + (base == null ? "" : "&base=" + base);

// Sends the saves waiting here, then reads the vaults and the open vault's notes again.
async function loadNotes() {
  while (S.notesWaiting.length) {
    const w = S.notesWaiting[0];
    await putNote(w.vault, w.path, w.base, w.text);
    S.notesWaiting.shift();
    remember(NOTES_WAITING, S.notesWaiting.length ? S.notesWaiting : null);
  }
  S.notes.vaults = (await api("GET", "/api/v1/notes")).vaults;
  if (!S.vault && S.notes.vaults.length === 1) S.vault = S.notes.vaults[0].name;
  if (S.vault) {
    const q = S.noteQuery.trim();
    const got = await api("GET", "/api/v1/notes/" + encodeURIComponent(S.vault) + "/notes" + (q ? "?q=" + encodeURIComponent(q) : ""));
    if (!q) S.notes.lists[S.vault] = got.notes;
    else S.found = got.notes;
  }
  notesKept();
}

// Saves a note on the server. Changed on another device since: the server merges the two, or
// this text goes beside it as a conflict copy. Gives the version saved, or null when the note
// should be read again.
async function putNote(vault, path, base, text) {
  const res = await noteFetch("PUT", fileUrl(vault, path, base), text);
  const data = await res.json().catch(() => ({}));
  if (res.status === 409) {
    const day = new Date();
    const stamp = day.getFullYear() + "-" + String(day.getMonth() + 1).padStart(2, "0") + "-" + String(day.getDate()).padStart(2, "0");
    const dot = path.lastIndexOf(".");
    const copy = path.slice(0, dot > path.lastIndexOf("/") ? dot : path.length) + " (conflict, " + ((S.me && S.me.device && S.me.device.name) || "Phone").replace(/[\/\\]/g, "-") + ", " + stamp + ")" + (dot > path.lastIndexOf("/") ? path.slice(dot) : "");
    const again = await noteFetch("PUT", fileUrl(vault, copy, 0), text);
    if (!again.ok) throw new Failed(again.status, ((await again.json().catch(() => ({}))).error) || "The server couldn't save it (" + again.status + ").");
    toast("This note changed on another device too. Yours is saved beside it as " + copy.split("/").pop() + ".");
    return null;
  }
  if (res.status === 401) throw new Failed(401, data.error || "");
  if (!res.ok) throw new Failed(res.status, data.error || "The server couldn't save it (" + res.status + ").");
  if (data.merged) {
    toast("This note changed on another device too. Both changes are in it now.");
    return null;
  }
  return data.version;
}

async function openNote(vault, path) {
  const key = vault + "/" + path;
  const kept = S.notes.texts[key];
  S.note = { vault, path, version: kept ? kept.version : 0, text: kept ? kept.text : null, editing: false };
  draw();
  try {
    const res = await noteFetch("GET", fileUrl(vault, path));
    if (!res.ok) throw new Failed(res.status, res.status === 404 ? "This note isn't on the server any more." : "The server couldn't open it (" + res.status + ").");
    const text = await res.text();
    const version = +res.headers.get("x-rivet-version") || 0;
    S.notes.texts[key] = { version, text };
    notesKept();
    if (S.note && S.note.vault === vault && S.note.path === path && !S.note.editing) Object.assign(S.note, { version, text });
  } catch (e) {
    if (e.status !== 0 || !kept) toast(e.message);
  }
  draw();
}

// Saves a note's new text: now, or when the server answers again.
async function saveNote(vault, path, base, text) {
  const key = vault + "/" + path;
  S.notes.texts[key] = { version: base, text };
  notesKept();
  try {
    const v = await putNote(vault, path, base, text);
    if (v != null) S.notes.texts[key] = { version: v, text };
    else delete S.notes.texts[key];
    notesKept();
    if (S.note && S.note.path === path) {
      if (v == null) return openNote(vault, path);
      S.note.version = v;
    }
  } catch (e) {
    if (e.status !== 0) return toast(e.message);
    S.notesWaiting.push({ vault, path, base, text });
    remember(NOTES_WAITING, S.notesWaiting);
    toast("Saved on this phone. It syncs when Rivet Cloud answers.");
  }
  loadNotes().then(draw, () => draw());
}

function vaultList() {
  const vaults = S.notes.vaults;
  let h = bar("Notes") + offlineBanner() + '<div class="scroll">';
  if (!vaults) return h + '<div class="empty"><div class="spin"></div></div></div>';
  if (!vaults.length) return h + '<div class="empty"><div class="big-ic">' + I("note") + '</div><div class="ttl">No vaults yet</div><p class="muted">Turn on Sync with Rivet Cloud for a vault in Rivet Notes\' Preferences on a computer.</p></div></div>';
  h += '<div class="hd"><span class="t">Vaults</span></div><div class="boxed">';
  for (const v of vaults) h += '<button class="item" data-act="vault" data-vault="' + esc(v.name) + '"><span class="tile">' + I("folder") + '</span><span class="grow"><span class="ttl ell block">' + esc(v.name) + '</span><span class="sub block">' + (v.notes === 1 ? "1 note" : v.notes + " notes") + "</span></span></button>";
  return h + "</div></div>";
}

function noteRows(notes) {
  if (!notes.length) return S.noteQuery.trim() ? '<div class="empty"><div class="ttl">No notes match</div><p class="muted">Try other words, or clear the search.</p></div>' : '<div class="empty"><div class="big-ic">' + I("note") + '</div><div class="ttl">No notes yet</div><p class="muted">Notes in this vault show here. Add one with +.</p></div>';
  let h = '<div class="boxed nlist">';
  for (const n of notes) {
    const tags = (n.tags || []).slice(0, 3).map((t) => '<span class="chip">#' + esc(t) + "</span>").join("");
    const folder = n.path.includes("/") ? n.path.slice(0, n.path.lastIndexOf("/")) : "";
    h += '<button class="item nrow" data-act="note" data-path="' + esc(n.path) + '"><span class="grow"><span class="ttl ell block">' + esc(n.title) + '</span><span class="sub clamp">' + esc(n.snippet || (folder ? folder : "Empty")) + "</span>" + (tags || n.open_tasks ? '<span class="meta">' + tags + (n.open_tasks ? '<span class="chip accent">' + I("check") + n.open_tasks + "</span>" : "") + "</span>" : "") + "</span></button>";
  }
  return h + '</div><div class="gap"></div>';
}

function noteList() {
  const many = (S.notes.vaults || []).length > 1;
  const back = many ? '<button class="btn ghost icon tall back" data-act="vaults" aria-label="Vaults">' + I("back") + "</button>" : "";
  const add = '<button class="btn ghost icon tall" data-act="note-new" aria-label="New Note">' + I("plus") + "</button>";
  const list = S.notes.lists[S.vault];
  const waiting = S.notesWaiting.length ? '<div class="banner info" role="status">' + I("info") + '<div class="grow">' + (S.notesWaiting.length === 1 ? "1 note waits" : S.notesWaiting.length + " notes wait") + " for Rivet Cloud, and syncs when it answers.</div></div>" : "";
  const rows = S.noteQuery.trim() ? (S.found ? noteRows(S.found) : '<div class="empty"><div class="spin"></div></div>') : list ? noteRows(list) : '<div class="empty"><div class="spin"></div></div>';
  return (
    '<header class="top">' + back + '<h1 class="titles"><span class="ell">' + esc(S.vault) + '</span><span class="muted ell">' + (list ? (list.length === 1 ? "1 note" : list.length + " notes") : "") + "</span></h1>" + add + "</header>" +
    offlineBanner() + waiting +
    '<div class="search"><input id="note-q" class="input" type="search" placeholder="Search notes" aria-label="Search notes" autocomplete="off" value="' + esc(S.noteQuery) + '"></div>' +
    '<div class="scroll" id="notes">' + rows + "</div>"
  );
}

// A note's Markdown, drawn: headings, paragraphs, lists, tasks to tick, quotes, code and links.
function inline(t) {
  return esc(t)
    .replace(/\x60([^\x60]+)\x60/g, "<code>$1</code>")
    .replace(/\*\*([^*]+)\*\*/g, "<b>$1</b>")
    .replace(/(^|[^*])\*([^*\s][^*]*)\*/g, "$1<i>$2</i>")
    .replace(/\[\[([^\]|]+)(?:\|([^\]]+))?\]\]/g, (_, a, b) => '<span class="wiki">' + (b || a) + "</span>")
    .replace(/\[([^\]]+)\]\((https?:\/\/[^)\s]+)\)/g, '<a href="$2" target="_blank" rel="noopener noreferrer">$1</a>');
}

function markdown(text) {
  let body = text, tags = [];
  const fm = /^---\r?\n([\s\S]*?)\r?\n---\r?\n?/.exec(text);
  let first = 0;
  if (fm) {
    body = text.slice(fm[0].length);
    first = fm[0].split("\n").length - 1;
    const t = /^tags:\s*\[(.*)\]\s*$/m.exec(fm[1]);
    if (t) tags = t[1].split(",").map((x) => x.trim().replace(/^["']|["']$/g, "").replace(/^#/, "")).filter(Boolean);
  }
  let h = tags.length ? '<p class="tags">' + tags.map((t) => '<span class="chip">#' + esc(t) + "</span>").join(" ") + "</p>" : "";
  const lines = body.split("\n");
  let para = [], code = null, list = null;
  const flush = () => {
    if (para.length) h += "<p>" + para.map(inline).join("<br>") + "</p>";
    para = [];
    if (list) h += "</" + list + ">";
    list = null;
  };
  lines.forEach((line, i) => {
    const at = first + i;
    if (code != null) {
      if (/^\s*\x60\x60\x60/.test(line)) {
        h += "<pre><code>" + esc(code) + "</code></pre>";
        code = null;
      } else code += (code ? "\n" : "") + line;
      return;
    }
    if (/^\s*\x60\x60\x60/.test(line)) {
      flush();
      code = "";
      return;
    }
    let m;
    if ((m = /^(#{1,6})\s+(.*)$/.exec(line))) {
      flush();
      h += "<h" + Math.min(6, m[1].length + 1) + ">" + inline(m[2]) + "</h" + Math.min(6, m[1].length + 1) + ">";
    } else if ((m = /^(\s*)[-*+]\s+\[([ xX])\]\s+(.*)$/.exec(line))) {
      if (list !== "ul") {
        flush();
        list = "ul";
        h += '<ul class="tasks">';
      }
      const done = m[2] !== " ";
      h += '<li class="' + (done ? "done" : "") + '"><button class="tick" data-act="tick" data-line="' + at + '" role="checkbox" aria-checked="' + done + '" aria-label="' + esc(m[3]) + '">' + (done ? I("check") : "") + "</button><span>" + inline(m[3]) + "</span></li>";
    } else if ((m = /^\s*([-*+]|\d+[.)])\s+(.*)$/.exec(line))) {
      const kind = /\d/.test(m[1]) ? "ol" : "ul";
      if (list !== kind) {
        flush();
        list = kind;
        h += "<" + kind + ">";
      }
      h += "<li>" + inline(m[2]) + "</li>";
    } else if ((m = /^>\s?(.*)$/.exec(line))) {
      flush();
      h += "<blockquote>" + inline(m[1]) + "</blockquote>";
    } else if (/^\s*(---|\*\*\*)\s*$/.test(line)) {
      flush();
      h += "<hr>";
    } else if (!line.trim()) flush();
    else {
      if (list) flush();
      para.push(line);
    }
  });
  if (code != null) h += "<pre><code>" + esc(code) + "</code></pre>";
  flush();
  return h || '<p class="muted">This note is empty.</p>';
}

function noteTitle(n) {
  const fm = /^---\r?\n[\s\S]*?^title:\s*(.+)$/m.exec(n.text || "");
  return fm ? fm[1].trim().replace(/^["']|["']$/g, "") : n.path.split("/").pop().replace(/\.md$/, "");
}

function noteScreen() {
  const n = S.note;
  const head = '<header class="top"><button class="btn ghost icon tall back" data-act="note-back" aria-label="Back">' + I("back") + '</button><h1 class="titles"><span class="ell">' + esc(noteTitle(n)) + '</span><span class="muted ell">' + esc(n.vault + (n.path.includes("/") ? " › " + n.path.slice(0, n.path.lastIndexOf("/")) : "")) + '</span></h1><button class="btn ghost icon tall" data-act="note-edit" aria-label="Edit"' + (n.text == null ? " disabled" : "") + ">" + I("edit") + "</button></header>";
  return head + offlineBanner() + '<div class="scroll"><article class="md">' + (n.text == null ? '<div class="empty"><div class="spin"></div></div>' : markdown(n.text)) + '</article><div class="gap"></div></div>';
}

function noteForm() {
  const n = S.note;
  return (
    bar(n.isNew ? "New note" : noteTitle(n), n.isNew ? n.vault : "Editing") +
    offlineBanner() +
    '<form class="mform nform" id="note-form" novalidate>' +
    (n.isNew ? '<label class="field"><span>Title</span><input class="input" id="note-title" autocomplete="off"></label>' : "") +
    '<textarea class="input" id="note-text" aria-label="The note\'s text" spellcheck="true">' + esc(n.isNew ? "" : n.text) + "</textarea>" +
    '<p class="err" id="note-err" role="alert" hidden></p>' +
    '<div class="ends"><button type="button" class="btn ghost" data-act="note-cancel">Cancel</button><button class="btn accent">Save</button></div>' +
    "</form>"
  );
}

async function submitNote() {
  const n = S.note;
  const text = $("#note-text").value;
  if (n.isNew) {
    const title = $("#note-title").value.trim();
    if (!title) {
      $("#note-err").textContent = "Give the note a title.";
      $("#note-err").hidden = false;
      return;
    }
    let base = title.replace(/[\/\\:*?"<>|#^[\]]/g, " ").split(/\s+/).filter(Boolean).join(" ") || "Untitled";
    const taken = new Set((S.notes.lists[n.vault] || []).map((x) => x.path));
    let path = base + ".md";
    for (let k = 2; taken.has(path); k++) path = base + " " + k + ".md";
    const now = new Date();
    const made = now.getFullYear() + "-" + String(now.getMonth() + 1).padStart(2, "0") + "-" + String(now.getDate()).padStart(2, "0") + " " + String(now.getHours()).padStart(2, "0") + ":" + String(now.getMinutes()).padStart(2, "0");
    const full = "---\ntitle: " + JSON.stringify(title) + "\ncreated: " + made + "\ntags: []\n---\n" + (text ? text + (text.endsWith("\n") ? "" : "\n") : "\n");
    S.note = { vault: n.vault, path, version: 0, text: full, editing: false };
    draw();
    return saveNote(n.vault, path, 0, full);
  }
  S.note = Object.assign({}, n, { text, editing: false });
  draw();
  if (text !== n.text) return saveNote(n.vault, n.path, n.version, text);
}

async function tick(line) {
  const n = S.note;
  if (!n || n.text == null) return;
  const lines = n.text.split("\n");
  const m = /^(\s*[-*+]\s+\[)([ xX])(\].*)$/.exec(lines[line] || "");
  if (!m) return;
  lines[line] = m[1] + (m[2] === " " ? "x" : " ") + m[3];
  n.text = lines.join("\n");
  draw();
  return saveNote(n.vault, n.path, n.version, n.text);
}

function bookmarks() {
  const n = S.marks ? S.marks.groups.reduce((t, g) => t + g.links.length, 0) : 0;
  const add = '<button class="btn ghost icon tall" data-act="mark-new" aria-label="Add a Bookmark">' + I("plus") + "</button>";
  const waiting = S.waiting.length ? '<div class="banner info" role="status">' + I("info") + '<div class="grow">' + (S.waiting.length === 1 ? "1 change waits" : S.waiting.length + " changes wait") + " for Rivet Cloud, and syncs when it answers.</div></div>" : "";
  return (
    bar("Bookmarks", S.marks ? n + (n === 1 ? " link" : " links") : "", add) +
    offlineBanner() +
    waiting +
    '<div class="search"><input id="mark-q" class="input" type="search" placeholder="Search bookmarks" aria-label="Search bookmarks" autocomplete="off" value="' + esc(S.markQuery) + '"></div>' +
    '<div class="scroll" id="marks">' + markList() + "</div>"
  );
}

function markList() {
  if (!S.marks) return '<div class="empty"><div class="spin"></div></div>';
  const q = S.markQuery.trim().toLowerCase();
  let h = "", shown = 0;
  S.marks.groups.forEach((g, gi) => {
    const links = g.links.filter((l) => !q || [l.title, l.url, l.note, (l.tags || []).join(" ")].join(" ").toLowerCase().includes(q));
    if (!links.length) return;
    shown += links.length;
    h += '<div class="hd c' + (gi % 4) + '"><span class="t">' + esc((g.icon ? g.icon + " " : "") + (g.name || "Bookmarks")) + '</span><span class="sub">' + links.length + '</span></div><div class="boxed">';
    for (const l of links) {
      const title = l.title || l.url;
      const inner = '<span class="tile c' + (gi % 4) + '">' + esc(([...title.trim()][0] || "?").toUpperCase()) + '</span><span class="grow"><span class="ttl ell block">' + esc(title) + '</span><span class="sub ell block">' + esc([l.host, l.note].filter(Boolean).join(" · ")) + "</span></span>";
      const open = /^(https?|ftp):\/\//i.test(l.url) ? '<a class="go" href="' + esc(l.url) + '" target="_blank" rel="noopener noreferrer">' + inner + "</a>" : '<span class="go">' + inner + "</span>";
      h += '<div class="item mark">' + open + '<button class="btn ghost icon" data-act="mark-edit" data-id="' + esc(l.id) + '" aria-label="Change ' + esc(title) + '">' + I("edit") + "</button></div>";
    }
    h += "</div>";
  });
  if (!shown && q) return '<div class="empty"><div class="ttl">No bookmarks match</div><p class="muted">Try other words, or clear the search.</p></div>';
  if (!shown) return '<div class="empty"><div class="big-ic">' + I("mark") + '</div><div class="ttl">No bookmarks yet</div><p class="muted">Turn on Sync bookmarks in Rivet Bookmarks\' Preferences, or add one here.</p><button class="btn accent" data-act="mark-new">' + I("plus") + "Add a Bookmark</button></div>";
  return h + '<p class="muted foot">Your start page with these bookmarks is at ' + esc(location.host) + '/start.</p><div class="gap"></div>';
}

function openMark(id, given) {
  const found = id && findMark(id);
  const first = S.marks && S.marks.groups[0];
  S.markEdit = found ? { id, name: found.l.name, url: found.l.url, note: found.l.note, group: found.g.id } : Object.assign({ id: "", name: "", url: "", note: "", group: first ? first.id : "" }, given || {});
  draw();
}

function markForm() {
  const e = S.markEdit;
  const groups = (S.marks && S.marks.groups) || [];
  const field = (id, label, value, extra) => '<label class="field"><span>' + label + '</span><input class="input" id="' + id + '" value="' + esc(value) + '"' + (extra || "") + "></label>";
  return (
    bar(e.id ? "Change bookmark" : "New bookmark") +
    offlineBanner() +
    '<div class="scroll"><form class="mform" id="mark-form" novalidate>' +
    field("m-name", "Name", e.name, ' placeholder="The page\'s address if empty"') +
    field("m-url", "Address", e.url, ' type="url" inputmode="url" autocapitalize="off" autocorrect="off" spellcheck="false" placeholder="example.org"') +
    field("m-note", "Note", e.note) +
    (groups.length ? '<label class="field"><span>Group</span><select class="input" id="m-group">' + groups.map((g) => '<option value="' + esc(g.id) + '"' + (g.id === e.group ? " selected" : "") + ">" + esc(g.name || "Bookmarks") + "</option>").join("") + "</select></label>" : "") +
    '<p class="err" id="m-err" role="alert" hidden></p>' +
    '<div class="ends">' + (e.id ? '<button type="button" class="btn dangertext" data-act="mark-remove">Remove</button><span class="grow"></span>' : "") + '<button type="button" class="btn ghost" data-act="mark-cancel">Cancel</button><button class="btn accent">Save</button></div>' +
    "</form></div>"
  );
}

async function afterMarkEdit() {
  S.markEdit = null;
  remember(MARKS, S.marks);
  draw();
  await syncMarks().then(draw, (err) => (err.status === 0 ? draw() : toast(err.message)));
}

async function saveMark() {
  const e = S.markEdit;
  const name = $("#m-name").value.trim(), url = fullUrl($("#m-url").value), note = $("#m-note").value.trim();
  if (!url) {
    $("#m-err").textContent = "Type the page's address.";
    $("#m-err").hidden = false;
    return;
  }
  if (!S.marks) S.marks = { groups: [], version: 0, clock: "" };
  let g = S.marks.groups.find((x) => x.id === ($("#m-group") ? $("#m-group").value : ""));
  if (!g) {
    g = { id: newId(), name: "Bookmarks", icon: "", links: [] };
    S.marks.groups.push(g);
    change("g:" + g.id, { name: g.name, order: pad6(S.marks.groups.length - 1) });
  }
  const found = e.id && findMark(e.id);
  const l = found ? found.l : { id: newId(), name: "", url: "", note: "", tags: [] };
  const fields = {};
  if (!found || found.g !== g) {
    fields.group = g.id;
    fields.order = pad6(g.links.length);
    if (found) found.g.links.splice(found.g.links.indexOf(l), 1);
    g.links.push(l);
  }
  if (l.name !== name) fields.name = name;
  if (l.url !== url) fields.url = url;
  if (l.note !== note) fields.note = note;
  Object.assign(l, { name, url, note, host: hostOf(url), title: name || hostOf(url) || url });
  change("l:" + l.id, fields);
  await afterMarkEdit();
}

async function removeMark() {
  const found = S.markEdit && findMark(S.markEdit.id);
  if (!found || !confirm("Remove " + (found.l.title || found.l.url) + "? It's removed from every device that syncs your bookmarks.")) return;
  found.g.links.splice(found.g.links.indexOf(found.l), 1);
  change("l:" + found.l.id, { deleted: "yes" });
  await afterMarkEdit();
}

function serverPage() {
  const d = (S.me && S.me.device) || {};
  const look = document.documentElement.dataset.look, theme = document.documentElement.dataset.theme;
  let saved = null;
  try {
    saved = localStorage.getItem("rivet-cloud-theme");
  } catch (e) {}
  const seg = (act, value, label, on) => '<button data-act="' + act + '" data-value="' + value + '" aria-pressed="' + on + '">' + label + "</button>";
  return (
    '<div class="hd"><span class="t">This phone</span></div><div class="boxed">' +
    '<div class="setrow"><span class="face">' + I("phone") + '</span><div class="grow"><div class="ttl ell">' + esc(d.name || "This phone") + '</div><div class="sub ell">' + esc(location.host) + (S.me && S.me.person ? " · " + esc(S.me.person.name || "") : "") + "</div></div>" + (d.scope === "phone" ? '<span class="chip accent">Phone</span>' : '<span class="chip">Computer</span>') + "</div>" +
    pushRow() +
    (S.installer ? '<div class="setrow"><div class="grow"><div class="ttl">Add to home screen</div><div class="sub">Opens full screen, with its own icon.</div></div><button class="btn accent" data-act="install">Install</button></div>' : "") +
    "</div>" +
    '<div class="hd c2"><span class="t">Look</span></div><div class="boxed">' +
    '<div class="setrow"><div class="grow ttl">Style</div><div class="seg">' + seg("look", "modern", "Modern", look === "modern") + seg("look", "retro", "Retro", look === "retro") + "</div></div>" +
    '<div class="setrow"><div class="grow ttl">Theme</div><div class="seg">' + seg("theme", "", "Auto", !saved) + seg("theme", "light", "Light", saved === "light") + seg("theme", "dark", "Dark", saved === "dark") + "</div></div>" +
    "</div>" +
    '<div class="hd c3"><span class="t">Leave</span></div><div class="boxed"><div class="setrow"><div class="grow"><div class="ttl">Forget this phone</div><div class="sub">Signs this phone out. Pair it again with a new code.</div></div><button class="btn dangertext" data-act="forget">' + I("door") + "Forget</button></div></div>" +
    '<div class="gap"></div>'
  );
}

function chatScreen() {
  const key = S.conv;
  const r = rivets().find((x) => x.conv === key);
  const room = !r && (S.ov && S.ov.rooms || []).find((x) => x.conv === key);
  const c = S.convs[key];
  const side = !r && !room;
  const title = r ? r.name : room ? room.name : (c && c.title) || "Side conversation";
  const sub = r ? r.title : room ? (room.members || []).map(nameOf).join(", ") : "Between two Rivets";
  const working = busy(key) || (c && Object.values(c.lines).some((l) => l.state === "working"));
  let h = '<div class="app"><div class="main">' + bar(title, sub) + offlineBanner();
  h = h.replace('<header class="top">', '<header class="top"><button class="btn ghost icon back" data-act="back" aria-label="Back">' + I("back") + "</button>" + (r ? face(r, true) : ""));
  h += '<div class="scroll"><div class="conv">';
  if (!c) h += '<div class="empty"><div class="spin"></div></div>';
  else {
    if (c.from > 0) h += '<div class="day">Earlier messages are in Riveting on a computer.</div>';
    const idx = Object.keys(c.lines).map(Number).sort((a, b) => a - b);
    if (!idx.length) h += '<div class="empty"><div class="ttl">No messages yet</div><p class="muted">' + (r ? "Say hello to " + esc(r.name) + "." : "Write to the room to start.") + "</p></div>";
    for (const i of idx) h += lineHtml(key, i, c.lines[i]);
  }
  const ask = r && askFor(r);
  if (ask) h += askCard(r, ask);
  h += "</div></div>";
  h += composer(key, side, working, r);
  return h + "</div></div>";
}

function askCard(r, ask) {
  const words = ask.kind === "token" ? "Answer it in Riveting on a paired computer. A phone can't give providers keys." : "Fix it in Riveting on a paired computer.";
  return '<div class="card pad" role="status"><div class="row"><span class="chip warn">' + I("lock", "sm") + 'Needs you</span><span class="grow"></span><button class="btn ghost small" data-act="dismiss" data-rivet="' + esc(r.id) + '">Dismiss</button></div><p>' + esc(ask.sentence) + '</p><p class="muted small">' + words + "</p></div>";
}

function lineHtml(key, i, l) {
  const me = mine(l);
  if (l.state === "note") {
    const noted = l.noted;
    return '<div class="note' + (noted && noted.undone ? " undone" : "") + '">' + I("info", "sm") + esc(l.text) + "</div>";
  }
  if (l.aside) {
    const open = S.aside[key + ":" + i];
    return '<div class="aside"><button data-act="aside" data-conv="' + esc(l.aside.conv) + '">' + I("people", "sm") + esc(l.text || l.speaker + " talked to another Rivet") + I("down", "sm") + "</button>" + (open ? '<div class="inner">' + esc(l.text) + "</div>" : "") + "</div>";
  }
  let body;
  if (l.state === "working" && !l.text) body = '<span class="working"><span class="dots"><i></i><i></i><i></i></span></span>';
  else body = rich(l.text) + (l.state === "working" ? '<span class="caret"></span>' : "");
  if (l.state === "failed" && !l.text) body = '<p class="muted">This reply didn\'t finish.</p>';
  const reacts = (l.reactions || []).length ? '<div class="reacts">' + l.reactions.map((x) => "<span>" + esc(x.emoji || x) + "</span>").join("") + "</div>" : "";
  if (me) return '<div class="ln me' + (l.state === "failed" ? " failed" : "") + '"><div class="body"><div class="bub">' + body + "</div>" + reacts + '<span class="muted small">' + when(l.at) + "</span></div></div>";
  const r = rivetBy(l.speaker);
  return '<div class="ln them' + (l.state === "failed" ? " failed" : "") + '">' + face(r, true) + '<div class="body"><div class="who">' + esc(l.speaker) + '<span class="muted">' + when(l.at) + '</span></div><div class="bub">' + body + "</div>" + reacts + "</div></div>";
}

function composer(key, side, working, r) {
  if (side) return '<div class="composer"><div class="off">' + I("lock", "sm") + "Only the two Rivets write here.</div></div>";
  if (r && r.archived) return '<div class="composer"><div class="off">' + I("lock", "sm") + "This Rivet is archived. Restore it in Riveting to write to it.</div></div>";
  if (!S.online) return '<div class="composer"><div class="off">' + I("off", "sm") + "Sending is off while Rivet Cloud isn't reachable.</div>" + (working ? "" : "") + "</div>";
  const draft = S.drafts[key] || "";
  const button = working && !draft.trim()
    ? '<button class="btn tall icon danger" data-act="stop" aria-label="Stop">' + I("stop") + "</button>"
    : '<button class="btn tall icon accent" data-act="send" aria-label="Send"' + (draft.trim() && !S.sending ? "" : " disabled") + ">" + I("send") + "</button>";
  return '<div class="composer"><textarea class="input" id="say" rows="1" placeholder="' + (r ? "Message " + esc(r.name) : "Message the room") + '" aria-label="Message">' + esc(draft) + "</textarea>" + button + "</div>";
}

// Tells the server which conversation is on screen, so it sends no notification for it.
function looking() {
  if (!S.me || !S.online) return;
  const conv = document.visibilityState === "visible" ? S.conv : null;
  fetch("/api/v1/push/looking", { method: "POST", credentials: "same-origin", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ conv }) }).catch(() => {});
}

async function loadPush() {
  const reg = await S.reg;
  if (!reg || !("PushManager" in window) || !("Notification" in window)) {
    S.push = { state: "unsupported" };
    return;
  }
  const p = await api("GET", "/api/v1/push");
  const sub = await reg.pushManager.getSubscription();
  S.push = { key: p.key, state: Notification.permission === "denied" ? "blocked" : p.on && sub ? "on" : "off" };
}

function b64bytes(s) {
  const bin = atob(s.replace(/-/g, "+").replace(/_/g, "/") + "===".slice((s.length + 3) % 4));
  return Uint8Array.from(bin, (c) => c.charCodeAt(0));
}

async function setPush(on) {
  const reg = await S.reg;
  S.push.busy = true;
  draw();
  try {
    const old = await reg.pushManager.getSubscription();
    if (on) {
      if ((await Notification.requestPermission()) !== "granted") {
        S.push.state = "blocked";
      } else {
        if (old) await old.unsubscribe();
        const sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: b64bytes(S.push.key) });
        await api("PUT", "/api/v1/push", sub.toJSON());
        S.push.state = "on";
      }
    } else {
      if (old) await old.unsubscribe();
      await api("DELETE", "/api/v1/push");
      S.push.state = "off";
    }
  } catch (e) {
    toast(e instanceof Failed ? e.message : "Notifications couldn't be turned " + (on ? "on" : "off") + " on this phone.");
  }
  S.push.busy = false;
  draw();
}

function pushRow() {
  const p = S.push;
  const row = (sub, button) => '<div class="setrow"><div class="grow"><div class="ttl">Notifications</div><div class="sub">' + sub + "</div></div>" + (button || "") + "</div>";
  if (!p) return row('<span class="spin"></span>');
  if (p.state === "unsupported") return row("Add this app to your home screen to turn on notifications.");
  if (p.state === "blocked") return row("Notifications are blocked for this app. Allow them in your phone's settings.");
  const attrs = (p.busy || !S.online ? " disabled" : "") + (p.busy ? ' aria-busy="true"' : "");
  if (p.state === "on") return row("When a Rivet answers or needs you.", '<button class="btn" data-act="push-off"' + attrs + ">Turn Off</button>");
  return row("When a Rivet answers or needs you.", '<button class="btn accent" data-act="push-on"' + attrs + ">Turn On</button>");
}

function grow(t) {
  t.style.height = "auto";
  t.style.height = Math.min(t.scrollHeight + t.offsetHeight - t.clientHeight, 140) + "px";
}

// --- Doing things ------------------------------------------------------------------------

async function openConv(key) {
  if (S.conv !== key) history.pushState({ conv: key }, "");
  S.conv = key;
  looking();
  draw();
  try {
    await loadConv(key);
  } catch (e) {
    S.conv = null;
    toast(e.message);
  }
  draw();
}

async function send() {
  const key = S.conv;
  const text = (S.drafts[key] || "").trim();
  if (!text || S.sending) return;
  S.sending = true;
  try {
    await api("POST", "/api/v1/riveting/chats/" + encodeURIComponent(key) + "/messages", { text });
    S.drafts[key] = "";
  } catch (e) {
    toast(e.message);
  }
  S.sending = false;
  draw();
}

async function stopConv() {
  try {
    await api("POST", "/api/v1/riveting/chats/" + encodeURIComponent(S.conv) + "/stop");
  } catch (e) {
    toast(e.message);
  }
}

app.addEventListener("click", async (e) => {
  const el = e.target.closest("[data-act]");
  if (!el || el.disabled) return;
  const act = el.dataset.act;
  if (act === "open") return openConv(el.dataset.conv);
  if (act === "back") return history.back();
  if (act === "tab") {
    S.tab = el.dataset.tab;
    draw();
    if (S.tab === "board") await loadBoard().then(draw, (err) => toast(err.message));
    if (S.tab === "server") await loadPush().then(draw, () => {});
    if (S.tab === "calendar") await loadCalendar().then(draw, (err) => toast(err.message));
    if (S.tab === "bookmarks") await syncMarks().then(draw, (err) => (err.status === 0 && S.marks ? draw() : toast(err.message)));
    if (S.tab === "notes") await loadNotes().then(draw, (err) => (err.status === 0 && S.notes.vaults ? draw() : toast(err.message)));
    return;
  }
  if (act === "vault" || act === "vaults") {
    S.vault = act === "vault" ? el.dataset.vault : null;
    S.noteQuery = "";
    S.found = null;
    draw();
    return loadNotes().then(draw, (err) => (err.status === 0 ? draw() : toast(err.message)));
  }
  if (act === "note") return openNote(S.vault, el.dataset.path);
  if (act === "note-back") {
    S.note = null;
    draw();
    return loadNotes().then(draw, () => draw());
  }
  if (act === "note-edit" && S.note) {
    S.note.editing = true;
    return draw();
  }
  if (act === "note-new") {
    S.note = { vault: S.vault, path: "", version: 0, text: "", editing: true, isNew: true };
    return draw();
  }
  if (act === "note-cancel") {
    S.note = S.note && !S.note.isNew ? Object.assign({}, S.note, { editing: false }) : null;
    return draw();
  }
  if (act === "tick") return tick(+el.dataset.line);
  if (act === "mark-new" || act === "mark-edit") return openMark(act === "mark-edit" ? el.dataset.id : "");
  if (act === "mark-cancel") {
    S.markEdit = null;
    return draw();
  }
  if (act === "mark-remove") return removeMark();
  if (act === "send") return send();
  if (act === "stop") return stopConv();
  if (act === "retry") return boot();
  if (act === "aside") return openConv(el.dataset.conv);
  if (act === "dismiss") {
    const r = rivetBy(el.dataset.rivet);
    if (r) delete S.asks[r.id], delete S.asks[r.name];
    return draw();
  }
  if (act === "look" || act === "theme") {
    const html = document.documentElement;
    try {
      if (el.dataset.value) localStorage.setItem("rivet-cloud-" + act, el.dataset.value);
      else localStorage.removeItem("rivet-cloud-" + act);
    } catch (err) {}
    if (act === "look") html.dataset.look = el.dataset.value;
    else html.dataset.theme = el.dataset.value || (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark");
    return draw();
  }
  if (act === "install" && S.installer) {
    S.installer.prompt();
    S.installer = null;
    return draw();
  }
  if (act === "push-on" || act === "push-off") return setPush(act === "push-on");
  if (act === "forget") {
    if (!confirm("Forget this phone? It's signed out, and pairing it again needs a new code.")) return;
    try {
      await api("DELETE", "/api/v1/devices/" + encodeURIComponent(S.me.device.id));
      signedOut();
    } catch (err) {
      toast(err.message);
    }
  }
});

app.addEventListener("submit", (e) => {
  if (e.target.id === "note-form") {
    e.preventDefault();
    return submitNote();
  }
  if (e.target.id !== "mark-form") return;
  e.preventDefault();
  saveMark();
});

app.addEventListener("input", (e) => {
  if (e.target.id === "note-q") {
    S.noteQuery = e.target.value;
    S.found = null;
    clearTimeout(S.noteTimer);
    S.noteTimer = setTimeout(() => loadNotes().then(() => ($("#notes") ? ($("#notes").innerHTML = S.noteQuery.trim() ? noteRows(S.found || []) : noteRows(S.notes.lists[S.vault] || [])) : null), (err) => toast(err.message)), 250);
    return;
  }
  if (e.target.id === "mark-q") {
    S.markQuery = e.target.value;
    $("#marks").innerHTML = markList();
    return;
  }
  if (e.target.id !== "say") return;
  S.drafts[S.conv] = e.target.value;
  grow(e.target);
  const c = $(".composer");
  const has = e.target.value.trim().length > 0;
  const btn = c && c.querySelector("[data-act]");
  if (btn && (btn.dataset.act === "stop") === has) draw();
  else if (btn) btn.disabled = !has || S.sending;
});

app.addEventListener("keydown", (e) => {
  if (e.target.id === "say" && e.key === "Enter" && (e.ctrlKey || e.metaKey || (!e.shiftKey && matchMedia("(pointer: fine)").matches))) {
    e.preventDefault();
    send();
  }
});

window.addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  S.installer = e;
  if (S.tab === "server") draw();
});
window.addEventListener("online", () => S.me && refresh());
document.addEventListener("visibilitychange", looking);
setInterval(() => document.visibilityState === "visible" && S.conv && looking(), 60000);
if ("serviceWorker" in navigator) navigator.serviceWorker.addEventListener("message", (e) => e.data && e.data.open && S.me && openConv(e.data.open));
window.addEventListener("offline", () => setOnline(false));
// Back on the phone, or the back button, leaves a chat for the one before it or the list.
window.addEventListener("popstate", (e) => {
  const key = (e.state && e.state.conv) || null;
  if (key === S.conv) return;
  S.conv = key;
  looking();
  draw();
  if (key) loadConv(key).then(draw, (err) => toast(err.message));
});
matchMedia("(prefers-color-scheme: light)").addEventListener("change", (m) => {
  let saved = null;
  try {
    saved = localStorage.getItem("rivet-cloud-theme");
  } catch (e) {}
  if (!saved) {
    document.documentElement.dataset.theme = m.matches ? "light" : "dark";
    draw();
  }
});

boot();
