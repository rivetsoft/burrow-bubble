"use strict";
// Rivet Cloud's web app, for phones and browsers. It pairs with a code, then shows the person's
// Rivets, rooms, board, notes, calendar and bookmarks through the same API and event stream as
// Riveting's window. A wide window has a ribbon of apps down its left edge and Preferences behind
// a cog at its foot; a phone has tabs. Chats come from the server each time, and a message is
// sent only while it answers. The device keeps only the look, which apps show, the Bookmarks
// app's last list, and the Notes app's last lists and the notes last read, with any edits to
// either that are waiting for the server. Setup, pairing and joining are in start.js,
// Preferences in prefs.js, the Rivets app in a wide window in riveting.js, and Notes' Todos in
// todos.js.

const ICONS = {
  chat: '<path d="M4 5h16v11H9l-5 4z"/>',
  star: '<path d="M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.8L12 16.8l-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z"/>',
  // Rivet's own marks for the AI providers, as rivet-look draws them: a spark for Claude, a
  // prompt in a window for Codex, a broken ring for Grok.
  pclaude: '<path d="M12 3.5v5.5M12 15v5.5M3.5 12H9M15 12h5.5M6 6l3.9 3.9M14.1 14.1L18 18M18 6l-3.9 3.9M9.9 14.1L6 18"/>',
  pcodex: '<rect x="3.5" y="4.5" width="17" height="15" rx="3.5"/><path d="M8 9.5l3 2.5-3 2.5M13.5 15h3"/>',
  pgrok: '<path d="M17.8 7.2A7.5 7.5 0 1 0 19.4 13"/><path d="M5.5 18.5l13-13"/>',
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
  flag: '<path d="M6 21V4h11l-2.5 4 2.5 4H6"/>',
  list: '<path d="M9.5 6.5H20M9.5 12H20M9.5 17.5H20M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01"/>',
  cal: '<rect x="4" y="5" width="16" height="15" rx="2"/><path d="M4 10h16M8 3v4M16 3v4"/>',
  mark: '<path d="M6.5 4h11v16l-5.5-4-5.5 4z"/>',
  note: '<path d="M6 3.5h8.5L19 8v12.5H6z"/><path d="M14 3.5V8h5M9 12.5h7M9 16h5"/>',
  folder: '<path d="M3.5 6.5h6l2 2h9v10h-17z"/>',
  "folder-new": '<path d="M3.5 6.5h6l2 2h9v10h-17z"/><path d="M12 11v5M9.5 13.5h5"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  edit: '<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="M13.5 6.5l4 4"/>',
  cog: '<circle cx="12" cy="12" r="3"/><path d="M12 3v2.5M12 18.5V21M3 12h2.5M18.5 12H21M5.6 5.6l1.8 1.8M16.6 16.6l1.8 1.8M5.6 18.4l1.8-1.8M16.6 7.4l1.8-1.8"/><circle cx="12" cy="12" r="6.5"/>',
  computer: '<rect x="4" y="5" width="16" height="11" rx="1.5"/><path d="M2.5 19.5h19"/>',
  key: '<circle cx="8" cy="15" r="4"/><path d="M11 12l8-8M16 7l3 3M14 9l2 2"/>',
  spark: '<path d="M12 3l2.2 6.8L21 12l-6.8 2.2L12 21l-2.2-6.8L3 12l6.8-2.2z"/>',
  person: '<circle cx="12" cy="8" r="4"/><path d="M4 21a8 8 0 0116 0"/>',
  link: '<path d="M10 14a4 4 0 005.7 0l3-3a4 4 0 00-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 00-5.7 0l-3 3a4 4 0 005.7 5.7l1-1"/>',
  grid: '<rect x="4" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5"/>',
  clock: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
  palette: '<path d="M12 3.5a8.5 8.5 0 100 17c1.2 0 1.8-.8 1.8-1.7 0-1.3-1.1-1.6-1.1-2.7 0-1 .8-1.6 1.8-1.6H17a3.5 3.5 0 003.5-3.5c0-4.2-3.8-7.5-8.5-7.5z"/><path d="M7.5 12h.01M9.5 8h.01M14.5 8h.01"/>',
  globe: '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.3 2.4 3.4 5.2 3.4 8.5s-1.1 6.1-3.4 8.5c-2.3-2.4-3.4-5.2-3.4-8.5S9.7 5.9 12 3.5z"/>',
  share: '<circle cx="6.5" cy="12" r="2.5"/><circle cx="17.5" cy="6" r="2.5"/><circle cx="17.5" cy="18" r="2.5"/><path d="M8.7 10.8l6.6-3.6M8.7 13.2l6.6 3.6"/>',
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  next: '<path d="M9 5l7 7-7 7"/>',
  brain: '<path d="M9 4.5a3 3 0 00-3 3 3 3 0 00-1.5 5.6A3 3 0 008 17.5a2.5 2.5 0 004 1V5.5a2.5 2.5 0 00-3-1z"/><path d="M15 4.5a3 3 0 013 3 3 3 0 011.5 5.6 3 3 0 01-3.5 4.4 2.5 2.5 0 01-4 1"/>',
  search: '<circle cx="10.5" cy="10.5" r="6"/><path d="M15 15l5 5"/>',
  sidebar: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M14.5 4.5v15"/>',
  archive: '<rect x="3.5" y="4.5" width="17" height="4" rx="1"/><path d="M5 8.5v11h14v-11M10 12.5h4"/>',
  trash: '<path d="M4.5 7h15M9.5 7V4.5h5V7M6.5 7l1 13h9l1-13"/>',
  clip: '<path d="M19 11.5l-7.4 7.4a4.5 4.5 0 01-6.4-6.4l7.8-7.8a3 3 0 014.2 4.2l-7.8 7.8a1.5 1.5 0 01-2.1-2.1l7-7"/>',
  smile: '<circle cx="12" cy="12" r="8.5"/><path d="M8.5 14a4.5 4.5 0 007 0M9 9.5h.01M15 9.5h.01"/>',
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
// The web app's own settings, as the server last gave them: which apps show, and whether the
// first-run guide was seen. Kept here so the right tabs show without a connection.
const WEB = "rivet-cloud-web";
// The look the person's computers sync (light or dark, the accent and the style), which Look's
// From Your Computer follows; look.js reads it before the page draws.
const SYNCED_LOOK = "rivet-cloud-synced-look";
// The vault last open in Notes, to open again.
const VAULT = "rivet-cloud-vault";

// The apps, in the ribbon's and the tabs' order.
const APPS = [
  { id: "rivets", icon: "chat", label: "Rivets", about: "Chat with your Rivets and your rooms." },
  { id: "notes", icon: "note", label: "Notes", about: "Read and change the vaults you sync." },
  { id: "calendar", icon: "cal", label: "Calendar", about: "The next two weeks from your calendars on the server." },
  { id: "bookmarks", icon: "mark", label: "Bookmarks", about: "The bookmarks Rivet Bookmarks syncs." },
];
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
  shared: [], // rooms people share with this person: { share, conv, name, by, access, members, last, event }
  lent: [], // for a guest, the kinds of what's shared with them: "vault", "room", "calendar", "contacts"
  sharedEvents: [], // a stream per shared room
  board: null,
  cal: null, // the next two weeks: { calendars, events }
  convs: {}, // conv key -> { title, count, lines: { index: line }, from }
  asks: {}, // Rivet id or name -> { sentence, kind }
  tab: "rivets",
  conv: null,
  aside: {}, // conv key + index -> open
  drafts: {},
  attach: {}, // conv key -> files waiting to go with the next message: [{ file, name, url }]
  online: true,
  events: null,
  installer: null,
  installed: false,
  sending: false,
  reg: null, // the service worker's registration, once it's registered
  push: null, // this phone's notifications: { key, state: on, off, blocked or unsupported }
  marks: recall(MARKS), // the bookmarks last seen: { groups, version, clock }
  waiting: recall(WAITING) || [], // bookmark edits not yet taken by the server
  markQuery: "",
  markEdit: null, // the bookmark being added or changed: { id, name, url, note, group }
  favs: {}, // a link's id -> whether its icon loaded, once it has
  notes: recall(NOTES) || { vaults: null, lists: {}, texts: {} },
  notesWaiting: recall(NOTES_WAITING) || [], // saves not yet taken: { vault, path, base, text }
  vault: null, // the vault open in the Notes tab
  vaultMenu: false, // the vault picker's menu is open
  noteQuery: "",
  note: null, // the note open: { vault, path, version, text, editing, isNew }
  todos: false, // the Todos page is open in Notes, in place of a note
  noteFrom: null, // "todos" when the note open was opened from Todos, to go back to it
  web: recall(WEB) || {}, // the web app's settings: an app's id -> "off", welcome -> "done"
  wide: matchMedia("(min-width: 900px)").matches, // the ribbon and panes side by side
  page: null, // the Preferences page open
  skew: 0, // how far the server's clock is ahead of this one, in seconds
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
  const date = Date.parse(res.headers.get("Date"));
  if (date) S.skew = date / 1000 - Date.now() / 1000;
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

const serverNow = () => Date.now() / 1000 + S.skew;

async function boot() {
  if ("serviceWorker" in navigator && !S.reg) S.reg = navigator.serviceWorker.register("sw.js", { scope: "./" }).catch(() => null);
  const path = location.pathname;
  try {
    S.me = await api("GET", "/api/v1/me");
  } catch (e) {
    S.me = null;
    if (e.status !== 401) return drawUnreachable();
    const health = await api("GET", "/health").catch(() => null);
    if (health && !health.set_up) return drawSetup();
    if (path === "/join") return drawJoin();
    return drawPair();
  }
  if (path === "/join") return drawJoin();
  if (path === "/approve") return drawApprove();
  // A phone's place is the installed app, which lives under /app/.
  if (S.me.device.scope === "phone" && !path.startsWith("/app/")) return location.replace("/app/");
  if (path === "/pair") history.replaceState(null, "", "/");
  await loadWeb();
  loadLook();
  if (!shown(S.tab)) S.tab = (appsShown()[0] || { id: "prefs" }).id;
  await refresh();
  if (S.tab === "prefs" && S.wide) openPage(S.page || pages()[0][0]);
  if (S.welcome || (S.me.device.scope === "full" && S.me.person.role !== "guest" && S.web.welcome !== "done" && (await firstDevice()))) openWelcome();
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
  // Back from signing in to an integration: its page, with what went wrong if something did.
  if (location.hash.startsWith("#integrations")) {
    const said = decodeURIComponent(location.hash.slice("#integrations=".length));
    history.replaceState(null, "", location.pathname + location.search);
    openPage("integrations");
    P.error = said;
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
    S.shared = (await api("GET", "/api/v1/shared-rooms")).rooms;
    let ov;
    try {
      ov = await api("GET", "/api/v1/riveting");
    } catch (e) {
      // A guest has no Rivets of their own, only the rooms shared with them.
      if (e.status !== 403) throw e;
      ov = { rivets: [], rooms: [], busy: [], none: guest() ? "" : e.message };
    }
    for (const r of S.shared) if (r.busy) ov.busy.push(r.conv);
    S.ov = ov;
    S.asks = {};
    for (const a of ov.asks || []) S.asks[a.rivet] = a.type === "integration_ask" ? integrationAsk(a) : { sentence: a.sentence, kind: a.type === "ask" ? "token" : "missing" };
    for (const key of Object.keys(S.convs)) if (key !== S.conv) delete S.convs[key];
    if (S.conv) await loadConv(S.conv);
    if (S.tab === "board" || (S.tab === "rivets" && S.wide && RV.view === "board")) await loadBoard();
    if (S.tab === "calendar") await loadCalendar();
    if (S.tab === "bookmarks" || S.waiting.length) await syncMarks().catch((e) => { if (e.status !== 0) throw e; });
    if (S.tab === "notes" || S.notesWaiting.length) await loadNotes().catch((e) => { if (e.status !== 0) throw e; });
    if (ov.event != null) follow(ov.event);
    followShared();
  } catch (e) {
    if (e.status === 401) return signedOut();
    if (e.status === 403) S.ov = { rivets: [], rooms: [], busy: [], none: e.message };
  }
  draw();
}

// Each shared room's own stream: its lines and whether it's working. It ends when the share
// does, and the list is read again.
function followShared() {
  for (const es of S.sharedEvents) es.close();
  S.sharedEvents = S.shared.map((r) => {
    const es = new EventSource("/api/v1/shared-rooms/" + encodeURIComponent(r.share) + "/events?last=" + encodeURIComponent(r.event));
    es.onopen = () => setOnline(true);
    es.onmessage = (m) => {
      try {
        onEvent(JSON.parse(m.data));
      } catch (e) {}
    };
    es.onerror = () => {
      if (es.readyState === EventSource.CLOSED) setTimeout(() => S.sharedEvents.includes(es) && refresh(), 3000);
    };
    return es;
  });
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
    case "integration_ask":
      if (!S.asks[ev.rivet]) toast(nameOf(ev.rivet) + " needs you.");
      S.asks[ev.rivet] = integrationAsk(ev);
      break;
    case "integration_answered":
      for (const k of Object.keys(S.asks)) if (S.asks[k].id === ev.id) delete S.asks[k];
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
    case "layout":
      ov.layout = ev.layout;
      break;
    case "reload":
      return refresh();
    case "engine":
    case "sign-in":
      return providerEvent(ev);
    default:
      return;
  }
  draw();
}

function setLast(conv, line) {
  const it = (S.ov.rivets || []).concat(S.ov.rooms || [], S.shared).find((x) => x.conv === conv);
  if (!it || !line || (!line.text && line.state !== "working")) return;
  const text = line.text.length > 140 ? line.text.slice(0, 139) + "…" : line.text;
  it.last = { speaker: line.speaker, text, at: line.at, state: line.state };
}

async function loadConv(key) {
  const head = await api("GET", convPath(key) + "/lines?from=0&limit=1");
  const from = Math.max(0, head.count - 200);
  const page = await api("GET", convPath(key) + "/lines?from=" + from + "&limit=200");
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
      // A change to a group shared with this person goes through its share.
      const own = sending.filter((c) => !c.share);
      if (own.length) await api("POST", "/api/v1/bookmarks/changes", { since: (S.marks && S.marks.version) || 0, changes: own });
      for (const share of new Set(sending.filter((c) => c.share).map((c) => c.share))) {
        const changes = sending.filter((c) => c.share === share).map(({ record, field, value, clock }) => ({ record, field, value, clock }));
        await api("POST", "/api/v1/shared-bookmarks/" + encodeURIComponent(share) + "/changes", { since: 0, changes });
      }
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

// The web app's settings, from the settings the server keeps for this person. A guest has no
// Rivet Cloud of their own to keep them in, and sees only the apps for what's shared with them.
async function loadWeb() {
  if (S.me.person.role === "guest") {
    S.lent = await api("GET", "/api/v1/shares").then((got) => got.with_me.map((s) => s.kind), () => []);
    return;
  }
  try {
    const got = await api("POST", "/api/v1/settings/" + WEB + "/changes", { since: 0, changes: [] });
    S.web = {};
    for (const c of got.changes || []) S.web[c.key] = c.value;
    remember(WEB, S.web);
  } catch (e) {}
}

// Changes one of them here at once, and on the server for every device of this person's.
// The look the person's computers sync, kept here for the next start, and the look drawn again
// with it when it changed.
async function loadLook() {
  const got = await api("GET", "/api/v1/settings/look").catch(() => null);
  if (!got || JSON.stringify(got) === JSON.stringify(recall(SYNCED_LOOK) || {})) return;
  remember(SYNCED_LOOK, got);
  RivetLook.apply();
  if (S.tab === "prefs" && S.page === "look") showPage();
}

async function setWeb(key, value) {
  const was = S.web[key];
  S.web[key] = value;
  remember(WEB, S.web);
  const device = String(S.me.device.id || "").replace(/[^A-Za-z0-9]/g, "").slice(0, 32) || "web";
  const clock = String(Math.floor(Date.now() + S.skew * 1000)).padStart(13, "0") + ".0000." + device;
  try {
    await api("POST", "/api/v1/settings/" + WEB + "/changes", { since: 0, changes: [{ key, value, clock }] });
  } catch (e) {
    if (was == null) delete S.web[key];
    else S.web[key] = was;
    remember(WEB, S.web);
    throw e;
  }
}

const guest = () => S.me && S.me.person.role === "guest";
const appsShown = () => APPS.filter((a) => (guest() ? a.id === "notes" || (a.id === "rivets" && S.shared.length > 0) || (a.id === "calendar" && S.lent.includes("calendar")) || (a.id === "bookmarks" && S.lent.includes("bookmarks")) : S.web[a.id] !== "off"));
// The board is part of Rivets: a view in a wide window, a screen of its own on a phone.
const shown = (id) => id === "prefs" || appsShown().some((a) => a.id === (id === "board" ? "rivets" : id));
// The app the ribbon and the tabs mark, which is Rivets while its board is open.
const tabOf = () => (S.tab === "board" ? "rivets" : S.tab);

// Whether this browser is the person's only device, as on the day the server was set up.
async function firstDevice() {
  try {
    return (await api("GET", "/api/v1/devices")).devices.length <= 1;
  } catch (e) {
    return false;
  }
}

function signedOut() {
  if (S.events) S.events.close();
  S.events = null;
  for (const es of S.sharedEvents) es.close();
  S.sharedEvents = [];
  S.shared = [];
  S.lent = [];
  S.me = S.ov = S.marks = null;
  S.waiting = [];
  for (const k of [MARKS, WAITING, CLOCK, NOTES, NOTES_WAITING]) remember(k, null);
  S.notes = { vaults: null, lists: {}, texts: {} };
  S.notesWaiting = [];
  S.vault = S.note = null;
  S.web = {};
  remember(WEB, null);
  closeWelcome();
  drawPair("This device was signed out. Pair it again with a new code.");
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
// A room shared with this person, by its conversation key ("share:" and the share's id).
const sharedRoom = (key) => S.shared.find((r) => r.conv === key);
// Where a conversation is on the server: one of the person's own, or a room shared with them.
const convPath = (key) => (key.startsWith("share:") ? "/api/v1/shared-rooms/" + encodeURIComponent(key.slice(6)) : "/api/v1/riveting/chats/" + encodeURIComponent(key));
// The name the person's own lines carry: in a shared room their own name, with "(guest)" after
// it when the room already has someone by that name.
const mine = (l, key) => (key && key.startsWith("share:") ? l.speaker === S.me.person.name || l.speaker === S.me.person.name + " (guest)" : l.speaker === ((S.ov && S.ov.me) || "Rivet"));
// Who said a line, for their face: a Rivet of the person's own, or of a shared room's.
const speaker = (key, name) => (sharedRoom(key) ? (sharedRoom(key).members || []).find((m) => m.name === name) : rivetBy(name));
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

// Asks for one line of text in a sheet: the text, or null when it's cancelled.
function askText(title, label, value, button, hint) {
  return new Promise((done) => {
    const wrap = document.createElement("div");
    wrap.className = "sheet-wrap";
    wrap.innerHTML = '<form class="sheet" role="dialog" aria-modal="true" aria-labelledby="ask-title"><h2 id="ask-title">' + esc(title) + '</h2><label class="field"><span>' + esc(label) + '</span><input class="input" id="ask-text" autocomplete="off" maxlength="100" required></label>' + (hint ? '<p class="hint">' + esc(hint) + "</p>" : "") + '<div class="acts"><button class="btn accent">' + esc(button) + '</button><button type="button" class="btn ghost">Cancel</button></div></form>';
    const field = wrap.querySelector("input");
    field.value = value || "";
    const end = (v) => {
      wrap.remove();
      done(v);
    };
    wrap.querySelector("form").onsubmit = (e) => {
      e.preventDefault();
      if (field.value.trim()) end(field.value);
    };
    wrap.querySelector(".ghost").onclick = () => end(null);
    wrap.addEventListener("click", (e) => e.target === wrap && end(null));
    wrap.addEventListener("keydown", (e) => e.key === "Escape" && end(null));
    document.body.append(wrap);
    field.focus();
  });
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

function drawUnreachable() {
  app.innerHTML =
    '<div class="app"><div class="banner">' + I("off") + '<div class="grow">Rivet Cloud isn\'t reachable. Your Rivets are still on the server.</div></div>' +
    '<div class="scroll"><div class="empty"><div class="big-ic">' + I("server") + '</div><div class="ttl">Waiting for the server</div><p class="muted">This opens your Rivets as soon as your server answers.</p>' +
    '<button class="btn accent" data-act="retry">' + I("refresh") + "Try Again</button></div></div></div>";
}

// Which screen the state shows, so a redraw of the same one can keep its scroll and fields.
function viewKey() {
  if (!S.wide && S.conv) return "c:" + S.conv;
  if (S.tab === "prefs") return "p:" + (S.page || "");
  if (S.wide && S.tab === "rivets") return "r:" + RV.view + ":" + (S.conv || "");
  if (S.tab === "bookmarks" && S.markEdit) return "m:" + (S.markEdit.id || "new");
  if (S.tab === "notes" && S.todos) return "d:" + (S.vault || "");
  if (S.tab === "notes" && S.note) return (S.note.editing ? "e:" : "n:") + S.note.vault + "/" + S.note.path + "|" + (S.vault || "");
  if (S.tab === "notes") return "t:notes/" + (S.vault || "");
  return "t:" + S.tab;
}

// Lists that keep their place when what's beside them changes.
const KEEP = ["roster", "notes", "prefs-nav", "rv-details"];

// Draws the whole app from the state. Each list keeps its scroll, a chat stays at the bottom if it
// was there, and what's in the composer survives because the draft is kept as it's typed. A form
// and a Preferences page keep what's in them: a redraw changes only the ribbon or the tabs.
function draw() {
  if (!S.me) return;
  const view = (S.wide ? "w" : "n") + viewKey();
  const same = app.dataset.view === view;
  if (same && /^[wn](m:|e:|p:.)/.test(view)) return drawNav();
  const scrolls = {};
  for (const el of app.querySelectorAll(".scroll[id]")) scrolls[el.id] = [el.scrollTop, el.scrollHeight - el.scrollTop - el.clientHeight < 60];
  const active = document.activeElement;
  const focused = active && (active.id === "say" || active.id === "mark-q" || active.id === "note-q" || active.id === "td-q" || active.id.startsWith("rv-")) ? active.id : "";
  const sel = focused && "selectionStart" in active ? [active.selectionStart, active.selectionEnd] : null;
  const card = active && active.classList.contains("tcard") ? [active.dataset.path, active.dataset.line] : null;

  app.innerHTML = layout();
  app.dataset.view = view;
  // Each calendar's color, set here since the page's policy allows no inline styles.
  for (const dot of app.querySelectorAll(".dot[data-color]")) if (dot.dataset.color) dot.style.background = dot.dataset.color;
  rvPaint();

  for (const el of app.querySelectorAll(".scroll[id]")) {
    const was = scrolls[el.id];
    if (el.id === "chat") el.scrollTop = !was || was[1] || !same ? el.scrollHeight : was[0];
    else if (was && (same || KEEP.includes(el.id))) el.scrollTop = was[0];
  }
  const say = $("#say");
  if (say) grow(say);
  const back = focused && document.getElementById(focused);
  if (back) {
    back.focus();
    if (sel) try { back.setSelectionRange(sel[0], sel[1]); } catch (e) {}
    if (focused === "say" && S.wide) mentions(back);
  }
  const again = card && [...app.querySelectorAll(".tcard")].find((c) => c.dataset.path === card[0] && c.dataset.line === card[1]);
  if (again) again.focus();
  const first = $("#m-name") || $("#note-title") || $("#note-text");
  if (first && !same) first.focus();
  if (S.tab === "prefs" && S.page && !(!S.wide && S.conv)) showPage();
}

// The ribbon or the tabs alone, for a badge that changed while a form or a page is open.
function drawNav() {
  const nav = app.querySelector(".ribbon, .tabs");
  if (nav) nav.outerHTML = S.wide ? ribbon() : tabBar();
}

function layout() {
  if (!S.wide && S.conv) return '<div class="app"><div class="main">' + chatPane() + "</div></div>";
  const body = S.tab === "prefs" ? prefsScreen() : appScreen();
  if (S.wide) return '<div class="app wide">' + ribbon() + '<div class="main">' + body + "</div></div>";
  return '<div class="app"><div class="main">' + body + "</div>" + tabBar() + "</div>";
}

function offlineBanner() {
  return S.online ? "" : '<div class="banner" role="status">' + I("off") + "<div class=\"grow\">Rivet Cloud isn't reachable. This shows the last you saw, and sending is off until it answers.</div></div>";
}

const asking = () => rivets().filter((r) => askFor(r)).length;

// The wide window's apps, down its left edge, with Preferences at the foot.
function ribbon() {
  const item = (id, icon, label, badge, cls) =>
    '<button class="' + (cls || "") + '" data-act="tab" data-tab="' + id + '" aria-current="' + (tabOf() === id ? "page" : "false") + '" title="' + label + '" aria-label="' + label + '"><span class="ic">' + I(icon) + "</span>" + (cls ? "" : '<span class="lbl">' + label + "</span>") + (badge ? '<span class="badge">' + badge + "</span>" : "") + "</button>";
  return '<nav class="ribbon" aria-label="Apps"><img class="logo" src="icon.svg" alt="">' + appsShown().map((a) => item(a.id, a.icon, a.label, a.id === "rivets" ? asking() : 0)).join("") + '<span class="grow"></span>' + item("prefs", "cog", "Preferences", 0, "cog") + "</nav>";
}

function tabBar() {
  const tab = (id, icon, label, badge) => '<button role="tab" data-act="tab" data-tab="' + id + '" aria-selected="' + (tabOf() === id) + '"><span class="ic">' + I(icon) + "</span>" + label + (badge ? '<span class="badge">' + badge + "</span>" : "") + "</button>";
  return '<nav class="tabs" role="tablist">' + appsShown().map((a) => tab(a.id, a.icon, a.label, a.id === "rivets" ? asking() : 0)).join("") + tab("prefs", "cog", "Preferences") + "</nav>";
}

function bar(title, sub, extra) {
  return '<header class="top"><h1 class="titles"><span class="ell">' + esc(title) + "</span>" + (sub ? '<span class="muted ell">' + esc(sub) + "</span>" : "") + "</h1>" + (extra || "") + "</header>";
}

const emptyPane = (icon, title, text) => '<div class="scroll"><div class="empty"><div class="big-ic">' + I(icon) + '</div><div class="ttl">' + esc(title) + '</div><p class="muted">' + esc(text) + "</p></div></div>";

function appScreen() {
  if (!appsShown().length) return bar("Rivet Cloud") + '<div class="scroll"><div class="empty"><div class="big-ic">' + I("grid") + '</div><div class="ttl">Every app is off</div><p class="muted">Turn one on in Preferences, on the Apps page.</p><button class="btn accent" data-act="page" data-page="apps">' + I("cog") + "Open Apps</button></div></div>";
  if (S.tab === "board" && S.wide) (S.tab = "rivets"), (RV.view = "board");
  if (S.tab === "board") return bar("Board", "Cards move as your Rivets work on them.").replace('<header class="top">', '<header class="top"><button class="btn ghost icon back" data-act="tab" data-tab="rivets" aria-label="Back to Rivets">' + I("back") + "</button>") + offlineBanner() + '<div class="scroll" id="board">' + boardList() + "</div>";
  if (S.tab === "calendar") return bar("Calendar", "The next two weeks") + offlineBanner() + '<div class="scroll" id="cal">' + agenda() + "</div>";
  if (S.tab === "bookmarks") return S.markEdit ? markForm() : bookmarks();
  if (S.tab === "notes") {
    const note = S.todos ? todosScreen() : S.note ? (S.note.editing ? noteForm() : noteScreen()) : null;
    if (!S.vault) return S.wide ? '<div class="split"><section class="pane">' + noVaults() + "</section></div>" : noVaults();
    if (!S.wide) return note || noteList();
    return '<div class="split"><aside class="pane side">' + noteList() + '</aside><section class="pane">' + (note || emptyPane("note", "Choose a note", "It opens here, to read or to change.")) + "</section></div>";
  }
  const head = bar("Rivets", S.ov && S.ov.person ? "Hi, " + S.ov.person : "", guest() ? "" : '<button class="btn ghost icon" data-act="tab" data-tab="board" title="Board" aria-label="Board">' + I("board") + "</button>") + offlineBanner() + '<div class="scroll" id="roster">' + roster() + "</div>";
  return S.wide ? rivetingScreen() : head;
}
function lastLine(it) {
  const l = it.last;
  if (busy(it.conv) || (l && l.state === "working")) return '<span class="working">Working <span class="dots"><i></i><i></i><i></i></span></span>';
  if (!l) return "No messages yet";
  return esc((mine(l, it.conv) ? "You: " : it.members ? l.speaker + ": " : "") + l.text.replace(/\s+/g, " "));
}

// What a shared room's row says under its name: who shared it, and the last line.
const sharedSub = (room) => room.by + (room.access === "edit" ? "" : " · to read");

function roster() {
  if (!S.ov) return '<div class="empty"><div class="spin"></div></div>';
  if (guest()) return S.shared.length ? sharedRoster() + '<div class="gap"></div>' : '<div class="empty"><div class="big-ic">' + I("people") + '</div><div class="ttl">No rooms yet</div><p class="muted">Rooms people share with you show here.</p></div>';
  if (S.ov.none) return '<div class="empty"><div class="big-ic">' + I("people") + '</div><div class="ttl">No Rivets here</div><p class="muted">' + esc(S.ov.none) + "</p></div>";
  const shown = rivets().filter((r) => !r.archived);
  if (!shown.length) return '<div class="empty"><div class="big-ic">' + I("chat") + '</div><div class="ttl">No Rivets yet</div><p class="muted">Add one in Riveting on a computer, and it shows up here.</p></div>';
  let h = '<div class="hd"><span class="t">Rivets</span></div><div class="boxed">';
  // Pinned Rivets and sections as Riveting lays them out; a long press opens a row's menu.
  h += rvGrouped((r, group, i) => {
    const ask = askFor(r);
    return (
      '<button class="item" data-act="open" data-conv="' + esc(r.conv) + '" data-group="' + esc(group) + '" data-i="' + i + '" data-rivet="' + esc(r.id) + '" aria-current="' + (S.wide && S.conv === r.conv) + '">' + face(r) +
      '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(r.name) + (r.title ? ' <span class="sub">' + esc(r.title) + "</span>" : "") + '</span><span class="sub tnum">' + when(r.last && r.last.at) + "</span></span>" +
      '<span class="row"><span class="sub ell grow">' + lastLine(r) + "</span>" + (ask ? '<span class="chip warn">Needs you</span>' : "") + "</span></span></button>"
    );
  });
  h += "</div>";
  const rooms = (S.ov.rooms || []);
  if (rooms.length) {
    h += '<div class="hd c1"><span class="t">Rooms</span></div><div class="boxed">';
    for (const room of rooms) {
      const members = (room.members || []).map(rivetBy).filter(Boolean).slice(0, 3);
      h +=
        '<button class="item" data-act="open" data-conv="' + esc(room.conv) + '" aria-current="' + (S.wide && S.conv === room.conv) + '"><span class="faces">' + (members.map((m) => face(m, true)).join("") || face(null, true)) + "</span>" +
        '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(room.name) + '</span><span class="sub tnum">' + when(room.last && room.last.at) + "</span></span>" +
        '<span class="sub ell block">' + lastLine(room) + "</span></span></button>";
    }
    h += "</div>";
  }
  return h + sharedRoster() + '<div class="gap"></div>';
}

// The rooms people share with this person, under Shared with me.
function sharedRoster() {
  if (!S.shared.length) return "";
  let h = '<div class="hd c2"><span class="t">Shared with me</span></div><div class="boxed">';
  for (const room of S.shared) {
    h +=
      '<button class="item" data-act="open" data-conv="' + esc(room.conv) + '" aria-current="' + (S.wide && S.conv === room.conv) + '"><span class="faces">' + ((room.members || []).slice(0, 3).map((m) => face(m, true)).join("") || face(null, true)) + "</span>" +
      '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(room.name) + ' <span class="sub">' + esc(sharedSub(room)) + '</span></span><span class="sub tnum">' + when(room.last && room.last.at) + "</span></span>" +
      '<span class="sub ell block">' + lastLine(room) + "</span></span></button>";
  }
  return h + "</div>";
}

// The cards in columns, from one conversation (its key) or from every one.
function boardList(only) {
  if (!S.board) return '<div class="empty"><div class="spin"></div></div>';
  const tasks = (S.board.tasks || []).filter((t) => !only || t.conv === only);
  if (!tasks.length) return '<div class="empty"><div class="big-ic">' + I("board") + '</div><div class="ttl">No cards yet</div><p class="muted">Cards appear here when a Rivet puts one on the board.</p></div>';
  // The columns in the board's own order, as the desktop shows them.
  const rank = ["todo", "working", "needs", "done"];
  const order = [];
  for (const t of tasks) if (!order.some((c) => c.column === t.column)) order.push({ column: t.column, state: t.state });
  order.sort((a, b) => (rank.indexOf(a.state) + 5) % 5 - (rank.indexOf(b.state) + 5) % 5);
  let h = '<div class="cols">';
  order.forEach((col, n) => {
    const these = tasks.filter((t) => t.column === col.column);
    h += '<section class="col"><div class="hd c' + (n % 4) + '"><span class="t">' + esc(col.column) + '</span><span class="sub">' + these.length + '</span></div><div class="list">';
    for (const t of these) {
      const r = rivetBy(t.rivet);
      const cls = /need|wait|block/i.test(t.state) ? "needs" : /work|doing|progress/i.test(t.state) ? "working" : /done/i.test(t.state) ? "done" : "";
      h += '<button class="bcard ' + cls + '"' + (t.conv ? ' data-act="open" data-conv="' + esc(t.conv) + '"' : "") + '><span class="ttl">' + esc(t.title) + "</span>" + (r ? '<span class="row small muted">' + face(r, true) + esc(r.name) + "</span>" : "") + "</button>";
    }
    h += "</div></section>";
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
      const from = cal.shared_by ? cal.name + ", shared by " + cal.shared_by : cal.name;
      h += '<div class="item calev"><span class="dot" data-color="' + color + '"></span><span class="grow"><span class="ttl ell block">' + esc(ev.summary || "Untitled event") + '</span><span class="sub ell block">' + esc([when, ev.location, from].filter(Boolean).join(" · ")) + "</span></span></div>";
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
// Every group shown: the person's own, then those shared with them, each with its share.
function markGroups() {
  const own = ((S.marks && S.marks.groups) || []).map((g) => ({ g }));
  return own.concat(((S.marks && S.marks.shared) || []).map((s) => ({ g: s.group, share: s })));
}
function findMark(id) {
  for (const { g, share } of markGroups()) for (const l of g.links) if (l.id === id) return { g, l, share };
  return null;
}

// The next clock for an edit made here: after this phone's last one and after the newest the
// server has, so an edit made now wins over what this phone saw. The server moves one from the
// future back to its own time.
function markClock() {
  const device = String((S.me && S.me.device && S.me.device.id) || "").replace(/[^A-Za-z0-9]/g, "").slice(0, 32) || "phone";
  const c = recall(CLOCK) || { ms: 0, n: 0 };
  const latest = [(S.marks && S.marks.clock) || ""].concat(((S.marks && S.marks.shared) || []).map((s) => s.clock || "")).sort().pop();
  const seen = /^(\d{13})\.(\d{4})\./.exec(latest);
  if (seen && (+seen[1] > c.ms || (+seen[1] === c.ms && +seen[2] > c.n))) [c.ms, c.n] = [+seen[1], +seen[2]];
  const now = Date.now();
  if (now > c.ms) [c.ms, c.n] = [now, 0];
  else if (c.n >= 9999) [c.ms, c.n] = [c.ms + 1, 0];
  else c.n++;
  remember(CLOCK, c);
  return String(c.ms).padStart(13, "0") + "." + String(c.n).padStart(4, "0") + "." + device;
}

// Fields changed here, waiting to be sent, each as one change the way a computer sends it.
function change(record, fields, share) {
  for (const [field, value] of Object.entries(fields)) S.waiting.push(Object.assign({ record, field, value: String(value).replace(/[\r\n]+/g, " "), clock: markClock() }, share ? { share } : {}));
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

// A vault is known by its name, or one shared with this person by "/" and the share's id, as a
// vault's name has no slash.
const vaultUrl = (key) => (key.startsWith("/") ? "/api/v1/shared-notes/" + encodeURIComponent(key.slice(1)) : "/api/v1/notes/" + encodeURIComponent(key));
const fileUrl = (vault, path, base) => vaultUrl(vault) + "/file?path=" + encodeURIComponent(path) + (base == null ? "" : "&base=" + base);
const keyOf = (v) => v.key || v.name;
const vaultOf = (key) => (S.notes.vaults || []).find((v) => keyOf(v) === key);
const vaultName = (key) => (vaultOf(key) || { name: key }).name;
const readOnly = (key) => Boolean((vaultOf(key) || {}).read_only);

// Sends the saves waiting here, then reads the vaults and the open vault's notes again.
async function loadNotes() {
  while (S.notesWaiting.length) {
    const w = S.notesWaiting[0];
    await putNote(w.vault, w.path, w.base, w.text);
    S.notesWaiting.shift();
    remember(NOTES_WAITING, S.notesWaiting.length ? S.notesWaiting : null);
  }
  const got = await api("GET", "/api/v1/notes");
  S.notes.vaults = got.vaults.map((v) => Object.assign(v, { key: v.name })).concat((got.shared || []).map((v) => Object.assign(v, { key: "/" + v.share, read_only: v.access !== "edit" })));
  if (S.vault && !vaultOf(S.vault)) S.vault = S.note = null;
  if (!S.vault && S.notes.vaults.length) S.vault = vaultOf(recall(VAULT)) ? recall(VAULT) : keyOf(S.notes.vaults[0]);
  if (S.vault) {
    const q = S.noteQuery.trim();
    const got = await api("GET", vaultUrl(S.vault) + "/notes" + (q ? "?q=" + encodeURIComponent(q) : ""));
    if (!q) S.notes.lists[S.vault] = got.notes;
    else S.found = got.notes;
    if (S.todos) await loadTodos();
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

// A computer adds vaults; a phone and a guest only use them.
const makesVaults = () => S.me.device.scope === "full" && !guest();

// What Notes shows with no vault to open: a spinner until the vaults are read, then how to get
// the first one.
function noVaults() {
  const vaults = S.notes.vaults;
  let h = bar("Notes") + offlineBanner() + '<div class="scroll" id="notes">';
  if (!vaults) return h + '<div class="empty"><div class="spin"></div></div></div>';
  return h + '<div class="empty"><div class="big-ic">' + I("note") + '</div><div class="ttl">No vaults yet</div><p class="muted">' + (guest() ? "Vaults people share with you show here." : "Turn on Sync with Rivet Cloud for a vault in Rivet Notes\' Preferences on a computer" + (makesVaults() ? ", or make one here." : ".")) + "</p>" + (makesVaults() ? '<button class="btn accent" data-act="vault-new">' + I("plus") + "New Vault</button>" : "") + "</div></div>";
}

// The vault picker in the notes column's header: the open vault's name, which opens a menu of the
// vaults to switch to, those shared with this person under their own heading, and New Vault on a
// computer.
function vaultPicker() {
  const v = vaultOf(S.vault);
  const list = S.notes.lists[S.vault];
  const count = list ? (list.length === 1 ? "1 note" : list.length + " notes") : "";
  const from = v && v.share ? "from " + v.by + (v.read_only ? ", to read" : "") : "";
  let h = '<div class="vpick"><button class="vpick-btn" data-act="vault-menu" aria-haspopup="menu" aria-expanded="' + Boolean(S.vaultMenu) + '" title="Switch vaults"><span class="titles"><span class="vname"><span class="ell">' + esc(v ? v.name : "Notes") + "</span>" + I("down", "sm") + '</span><span class="muted ell">' + esc([count, from].filter(Boolean).join(" · ")) + "</span></span></button>";
  if (!S.vaultMenu) return h + "</div>";
  const vaults = S.notes.vaults || [];
  const row = (x) => '<button class="vrow" role="menuitemradio" aria-checked="' + (keyOf(x) === S.vault) + '" data-act="vault" data-vault="' + esc(keyOf(x)) + '">' + I(x.share ? "share" : "folder", "sm") + '<span class="ell grow">' + esc(x.name) + (x.share ? '<span class="sub"> from ' + esc(x.by) + "</span>" : "") + '</span><span class="sub tnum">' + x.notes + "</span></button>";
  const mine = vaults.filter((x) => !x.share), theirs = vaults.filter((x) => x.share);
  h += '<div class="vmenu" role="menu" aria-label="Vaults">' + mine.map(row).join("");
  if (theirs.length) h += '<div class="vmenu-hd">Shared with me</div>' + theirs.map(row).join("");
  if (makesVaults()) h += '<div class="vmenu-sep"></div><button class="vrow" role="menuitem" data-act="vault-new">' + I("plus", "sm") + '<span class="grow">New Vault…</span></button>';
  return h + "</div></div>";
}

// Makes a vault on the server. Rivet Notes on a computer syncs with it once a vault of the same
// name there has Sync with Rivet Cloud on.
async function newVault() {
  const name = await askText("New vault", "Name", "", "Make Vault", "To have it on a computer too, turn on Sync with Rivet Cloud for a vault of the same name in Rivet Notes.");
  if (name == null) return;
  try {
    const made = await api("POST", "/api/v1/notes", { name: name.trim() });
    S.vault = made.name;
    remember(VAULT, S.vault);
    S.note = null;
    S.noteQuery = "";
    await loadNotes();
    draw();
  } catch (e) {
    toast(e.message);
  }
}

// The notes as Rivet Notes lists them on a computer: a row each, its title, then its tags, folder
// and first words on one line, so every row is the same height whatever the note holds.
function noteRows(notes) {
  if (!notes.length) return S.noteQuery.trim() ? '<div class="empty"><div class="ttl">No notes match</div><p class="muted">Try other words, or clear the search.</p></div>' : '<div class="empty"><div class="big-ic">' + I("note") + '</div><div class="ttl">No notes yet</div><p class="muted">Notes in this vault show here. Add one with +.</p></div>';
  let h = '<div class="nlist">';
  for (const n of notes) {
    const tags = (n.tags || []).slice(0, 3).map((t) => "#" + t).join(" ");
    const folder = n.path.includes("/") ? n.path.slice(0, n.path.lastIndexOf("/")) : "";
    const line = [folder, n.snippet].filter(Boolean).join(" · ") || (tags ? "" : "Empty");
    const open = S.wide && S.note && S.note.vault === S.vault && S.note.path === n.path;
    h += '<button class="nrow" data-act="note" data-path="' + esc(n.path) + '" aria-current="' + Boolean(open) + '">' + I("note", "sm") + '<span class="nbody"><span class="nline"><span class="ttl ell">' + esc(n.title) + "</span>" + (n.open_tasks ? '<span class="ntasks" title="' + (n.open_tasks === 1 ? "1 open task" : n.open_tasks + " open tasks") + '">' + I("check", "sm") + n.open_tasks + "</span>" : "") + '</span><span class="sub ell">' + (tags ? '<span class="ntag">' + esc(tags) + "</span> " : "") + esc(line) + "</span></span></button>";
  }
  return h + '</div><div class="gap"></div>';
}

function noteList() {
  const add = readOnly(S.vault) ? '<span class="chip">To read</span>' : '<button class="btn ghost icon tall" data-act="note-new" aria-label="New Note" title="New Note">' + I("plus") + "</button>";
  const list = S.notes.lists[S.vault];
  const waiting = S.notesWaiting.length ? '<div class="banner info" role="status">' + I("info") + '<div class="grow">' + (S.notesWaiting.length === 1 ? "1 note waits" : S.notesWaiting.length + " notes wait") + " for Rivet Cloud, and syncs when it answers.</div></div>" : "";
  const rows = S.noteQuery.trim() ? (S.found ? noteRows(S.found) : '<div class="empty"><div class="spin"></div></div>') : list ? noteRows(list) : '<div class="empty"><div class="spin"></div></div>';
  return (
    '<header class="top">' + vaultPicker() + add + "</header>" +
    offlineBanner() + waiting +
    '<div class="search"><input id="note-q" class="input" type="search" placeholder="Search notes" aria-label="Search notes" autocomplete="off" value="' + esc(S.noteQuery) + '"></div>' +
    '<div class="scroll" id="notes">' + (S.noteQuery.trim() ? "" : todosEntry()) + rows + "</div>"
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
  const back = S.wide ? "" : '<button class="btn ghost icon tall back" data-act="note-back" aria-label="Back">' + I("back") + "</button>";
  const head = '<header class="top">' + back + '<h1 class="titles"><span class="ell">' + esc(noteTitle(n)) + '</span><span class="muted ell">' + esc(vaultName(n.vault) + (n.path.includes("/") ? " › " + n.path.slice(0, n.path.lastIndexOf("/")) : "")) + '</span></h1><button class="btn ghost icon tall" data-act="note-edit" aria-label="Edit" title="Edit"' + (n.text == null || readOnly(n.vault) ? " disabled" : "") + ">" + I("edit") + "</button></header>";
  const body = n.text == null ? '<div class="empty"><div class="spin"></div></div>' : readOnly(n.vault) ? markdown(n.text).replace(/data-act="tick"/g, 'data-act="tick" disabled') : markdown(n.text);
  return head + offlineBanner() + '<div class="scroll" id="note"><article class="md">' + body + '</article><div class="gap"></div></div>';
}

function noteForm() {
  const n = S.note;
  return (
    bar(n.isNew ? "New note" : noteTitle(n), n.isNew ? vaultName(n.vault) : "Editing") +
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

async function tickTask(line) {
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
  const n = markGroups().reduce((t, x) => t + x.g.links.length, 0);
  const add = !canAddMark() ? "" : '<button class="btn ghost icon tall" data-act="mark-new" aria-label="Add a Bookmark">' + I("plus") + "</button>";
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
  markGroups().forEach(({ g, share }, gi) => {
    const links = g.links.filter((l) => !q || [l.title, l.url, l.note, (l.tags || []).join(" ")].join(" ").toLowerCase().includes(q));
    if (!links.length) return;
    shown += links.length;
    const from = share ? "Shared by " + share.by + (share.access === "edit" ? "" : ", read only") : "";
    h += '<section class="group"><div class="hd c' + (gi % 4) + '"><span class="t">' + esc((g.icon ? g.icon + " " : "") + (g.name || "Bookmarks")) + '</span><span class="sub">' + (from ? esc(from) + " · " : "") + links.length + '</span></div><div class="boxed">';
    for (const l of links) {
      const title = l.title || l.url;
      const inner = markTile(l, title, gi) + '<span class="grow"><span class="ttl ell block">' + esc(title) + '</span><span class="sub ell block">' + esc([l.host, l.note].filter(Boolean).join(" · ")) + "</span></span>";
      const open = /^(https?|ftp):\/\//i.test(l.url) ? '<a class="go" href="' + esc(l.url) + '" target="_blank" rel="noopener noreferrer">' + inner + "</a>" : '<span class="go">' + inner + "</span>";
      const editable = !share || share.access === "edit";
      h += '<div class="item mark">' + open + (editable ? '<button class="btn ghost icon" data-act="mark-edit" data-id="' + esc(l.id) + '" aria-label="Change ' + esc(title) + '">' + I("edit") + "</button>" : "") + "</div>";
    }
    h += "</div></section>";
  });
  if (!shown && q) return '<div class="empty"><div class="ttl">No bookmarks match</div><p class="muted">Try other words, or clear the search.</p></div>';
  if (!shown && guest()) return '<div class="empty"><div class="big-ic">' + I("mark") + '</div><div class="ttl">No bookmarks yet</div><p class="muted">Groups people share with you show here.</p></div>';
  if (!shown) return '<div class="empty"><div class="big-ic">' + I("mark") + '</div><div class="ttl">No bookmarks yet</div><p class="muted">Turn on Sync bookmarks in Rivet Bookmarks\' Preferences, or add one here.</p><button class="btn accent" data-act="mark-new">' + I("plus") + "Add a Bookmark</button></div>";
  return '<div class="groups">' + h + '</div><p class="muted foot">Your start page with these bookmarks is at ' + esc(location.host) + '/start.</p><div class="gap"></div>';
}

// A link's tile: its site's icon, fetched and kept by the server so this browser never asks the site
// itself, over its first letter, which shows while the icon loads and when there's none.
function markTile(l, title, gi) {
  const letter = esc(([...title.trim()][0] || "?").toUpperCase());
  const fav = S.favs[l.id];
  const img = l.id && /^https?:\/\//i.test(l.url) && fav !== false ? '<img class="fav" src="/api/v1/bookmarks/icons/' + encodeURIComponent(l.id) + '" alt="" loading="lazy" data-id="' + esc(l.id) + '">' : "";
  return '<span class="tile c' + (gi % 4) + (fav ? " has-fav" : "") + '">' + letter + img + "</span>";
}

// Groups a bookmark can go in here: a guest's are only those shared with them to change.
function markTargets() {
  return markGroups().filter((x) => !x.share || x.share.access === "edit");
}
const canAddMark = () => !guest() || markTargets().length > 0;

function openMark(id, given) {
  if (!id && !canAddMark()) return;
  const found = id && findMark(id);
  const first = (markTargets()[0] || {}).g;
  S.markEdit = found ? { id, name: found.l.name, url: found.l.url, note: found.l.note, group: found.g.id } : Object.assign({ id: "", name: "", url: "", note: "", group: first ? first.id : "" }, given || {});
  draw();
}

function markForm() {
  const e = S.markEdit;
  // A bookmark moves only between groups of the same person's: one of a shared group stays in it.
  const at = e.id && findMark(e.id);
  const groups = markTargets().filter((x) => !at || (at.share ? x.share && x.share.share === at.share.share : !x.share)).map((x) => Object.assign({}, x.g, { name: x.share ? x.g.name + " (shared by " + x.share.by + ")" : x.g.name }));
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
  if (!S.marks) S.marks = { groups: [], version: 0, clock: "", shared: [] };
  const target = markTargets().find((x) => x.g.id === ($("#m-group") ? $("#m-group").value : ""));
  let g = target && target.g;
  const share = target && target.share ? target.share.share : "";
  if (!g && guest()) return;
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
  change("l:" + l.id, fields, share);
  await afterMarkEdit();
}

async function removeMark() {
  const found = S.markEdit && findMark(S.markEdit.id);
  if (!found || !confirm("Remove " + (found.l.title || found.l.url) + "? It's removed from every device that syncs your bookmarks.")) return;
  found.g.links.splice(found.g.links.indexOf(found.l), 1);
  change("l:" + found.l.id, { deleted: "yes" }, found.share && found.share.share);
  await afterMarkEdit();
}

function chatPane() {
  const key = S.conv;
  const r = rivets().find((x) => x.conv === key);
  const room = !r && ((S.ov && S.ov.rooms) || []).find((x) => x.conv === key);
  const shared = sharedRoom(key);
  const c = S.convs[key];
  const side = !r && !room && !shared;
  const title = r ? r.name : room ? room.name : shared ? shared.name : (c && c.title) || "Side conversation";
  const sub = r ? r.title : room ? (room.members || []).map(nameOf).join(", ") : shared ? "Shared by " + shared.by : "Between two Rivets";
  const working = busy(key) || (c && Object.values(c.lines).some((l) => l.state === "working"));
  let h = bar(title, sub) + offlineBanner();
  h = h.replace('<header class="top">', '<header class="top"><button class="btn ghost icon back" data-act="back" aria-label="Back">' + I("back") + "</button>" + (r ? face(r, true) : ""));
  h += '<div class="scroll" id="chat"><div class="conv">';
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
  return h + composer(key, side, working, r);
}

// A Rivet asking before it changes something through an integration, answered from any device.
const integrationAsk = (a) => ({ kind: "integration", id: a.id, once: a.once, detail: a.detail, sentence: nameOf(a.rivet) + " wants to use " + a.integration + ": " + a.tool });

function integrationCard(ask) {
  const b = (answer, label, cls) => '<button class="btn small ' + cls + '" data-act="int-answer" data-id="' + esc(ask.id) + '" data-answer="' + answer + '">' + label + "</button>";
  const buttons = b("allow", "Allow", "accent") + (ask.once ? "" : b("always", "Allow for This Chat", "")) + b("deny", "Don't Allow", "");
  return '<div class="card pad rv-ask" role="status"><div class="row"><span class="chip warn">' + I("lock", "sm") + "Allow a change?</span></div><p>" + esc(ask.sentence) + "</p>" + (ask.detail ? '<p class="muted small"><code>' + esc(ask.detail) + "</code></p>" : "") + '<div class="row int-acts">' + buttons + "</div></div>";
}

function askCard(r, ask) {
  if (ask.kind === "integration") return integrationCard(ask);
  const words = ask.kind === "token" ? "Answer it in Riveting on a paired computer. A phone can't give providers keys." : "Fix it in Riveting on a paired computer.";
  return '<div class="card pad" role="status"><div class="row"><span class="chip warn">' + I("lock", "sm") + 'Needs you</span><span class="grow"></span><button class="btn ghost small" data-act="dismiss" data-rivet="' + esc(r.id) + '">Dismiss</button></div><p>' + esc(ask.sentence) + '</p><p class="muted small">' + words + "</p></div>";
}

function lineHtml(key, i, l) {
  const me = mine(l, key);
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
  const files = filesHtml(key, l.files);
  if (me) return '<div class="ln me' + (l.state === "failed" ? " failed" : "") + '"><div class="body">' + (l.text || l.state !== "said" ? '<div class="bub">' + body + "</div>" : "") + files + reacts + '<span class="muted small">' + when(l.at) + "</span></div></div>";
  const r = speaker(key, l.speaker);
  return '<div class="ln them' + (l.state === "failed" ? " failed" : "") + '">' + face(r, true) + '<div class="body"><div class="who">' + esc(l.speaker) + '<span class="muted">' + when(l.at) + '</span></div><div class="bub">' + body + "</div>" + files + reacts + "</div></div>";
}

// --- Attachments ---------------------------------------------------------------------------

const PICTURE = /\.(png|jpe?g|gif|webp)$/i;
const attachmentUrl = (key, name) => "/api/v1/riveting/chats/" + encodeURIComponent(key) + "/files/" + encodeURIComponent(name);

// A line's attachments: each picture shown, opening full size, and any other file as a chip
// that downloads it.
function filesHtml(key, files) {
  if (!files || !files.length) return "";
  return '<div class="att">' + files.map((f) => {
    const name = String(f).split("/").pop();
    const url = attachmentUrl(key, name);
    if (PICTURE.test(name)) return '<a class="att-pic" href="' + url + '" target="_blank" rel="noopener" title="' + esc(name) + '"><img src="' + url + '" alt="' + esc(name) + '" loading="lazy"></a>';
    return '<a class="chip att-file" href="' + url + '" download="' + esc(name) + '" title="Download ' + esc(name) + '">' + I("clip", "sm") + '<span class="ell">' + esc(name) + "</span></a>";
  }).join("") + "</div>";
}

// Files the person picked, pasted or dropped, waiting under the message field. One over the
// server's limit is turned away here, with the limit.
function addFiles(list) {
  const key = S.conv;
  if (!key || !list || !list.length || sharedRoom(key)) return;
  const max = (S.ov && S.ov.attachment_max) || 0;
  const q = (S.attach[key] = S.attach[key] || []);
  for (const file of list) {
    const name = file.name || "Pasted picture.png";
    if (max && file.size > max) {
      toast(name + " is over the " + Math.round(max / 1e6) + " MB Rivet Cloud takes. Send a smaller file.");
      continue;
    }
    q.push({ file, name, url: PICTURE.test(name) || /^image\//.test(file.type) ? URL.createObjectURL(file) : "" });
  }
  draw();
  const say = $("#say");
  if (say) say.focus();
}

function dropFile(i) {
  const q = S.attach[S.conv] || [];
  const [gone] = q.splice(i, 1);
  if (gone && gone.url) URL.revokeObjectURL(gone.url);
  draw();
}

function queueHtml(key) {
  const q = S.attach[key] || [];
  if (!q.length) return "";
  return '<div class="att-q" role="list" aria-label="Files to send">' + q.map((a, i) => {
    const look = a.url ? '<img src="' + a.url + '" alt="">' : '<span class="att-ic">' + I("clip") + "</span>";
    return '<div class="att-item' + (a.url ? " pic" : "") + '" role="listitem" title="' + esc(a.name) + '">' + look + (a.url ? "" : '<span class="att-name">' + esc(a.name) + "</span>") + '<button class="att-x" data-act="unattach" data-i="' + i + '" aria-label="Don\'t attach ' + esc(a.name) + '" title="Don\'t attach ' + esc(a.name) + '">' + I("close", "sm") + "</button></div>";
  }).join("") + "</div>";
}

function composer(key, side, working, r) {
  if (side) return '<div class="composer"><div class="off">' + I("lock", "sm") + "Only the two Rivets write here.</div></div>";
  const shared = sharedRoom(key);
  if (shared && shared.access !== "edit") return '<div class="composer ro"><p class="ro-note">' + I("lock", "sm") + esc(shared.by) + ' shared this room with you to read.</p><textarea class="input" rows="1" placeholder="Message the room" aria-label="Message" disabled></textarea><button class="btn tall icon accent" aria-label="Send" disabled>' + I("send") + "</button></div>";
  if (r && r.archived) return '<div class="composer"><div class="off">' + I("lock", "sm") + "This Rivet is archived. Restore it to write to it.</div></div>";
  if (!S.online) return '<div class="composer"><div class="off">' + I("off", "sm") + "Sending is off while Rivet Cloud isn't reachable.</div>" + (working ? "" : "") + "</div>";
  const draft = S.drafts[key] || "";
  const ready = draft.trim() || (S.attach[key] || []).length;
  const button = working && !ready && !shared
    ? '<button class="btn tall icon danger" data-act="stop" aria-label="Stop">' + I("stop") + "</button>"
    : '<button class="btn tall icon accent" data-act="send" aria-label="Send"' + (ready && !S.sending ? "" : " disabled") + ">" + I("send") + "</button>";
  const attach = shared ? "" : '<label class="btn tall icon ghost att-add" title="Attach files" aria-label="Attach files">' + I("clip") + '<input type="file" id="attach-input" multiple hidden></label>';
  return '<div class="composer">' + queueHtml(key) + attach + '<textarea class="input" id="say" rows="1" placeholder="' + (r ? "Message " + esc(r.name) : "Message the room") + '" aria-label="Message">' + esc(draft) + "</textarea>" + button + mpBar(r) + "</div>";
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
  showPage();
  try {
    if (!reg.active) {
      const w = reg.installing || reg.waiting;
      await new Promise((done) => w.addEventListener("statechange", () => w.state === "activated" && done()));
    }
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
    toast(e instanceof Failed ? e.message : "Notifications couldn't be turned " + (on ? "on" : "off") + " on this device.");
  }
  S.push.busy = false;
  showPage();
}

function pushRow() {
  const p = S.push;
  const row = (sub, button) => '<div class="setrow"><div class="grow"><div class="ttl">Notifications</div><div class="sub">' + sub + "</div></div>" + (button || "") + "</div>";
  if (!p) return row('<span class="spin"></span>');
  if (p.state === "unsupported") return row(S.me.device.scope === "phone" ? "Add this app to your home screen to turn on notifications." : "This browser can't show notifications from Rivet Cloud.");
  if (p.state === "blocked") return row("Notifications are blocked here. Allow them in your browser's or phone's settings.");
  const attrs = (p.busy || !S.online ? " disabled" : "") + (p.busy ? ' aria-busy="true"' : "");
  if (p.state === "on") return row("When a Rivet answers or needs you.", '<button class="btn" data-act="push-off"' + attrs + ">Turn Off</button>");
  return row("When a Rivet answers or needs you.", '<button class="btn accent" data-act="push-on"' + attrs + ">Turn On</button>");
}

// Adding the app to the home screen: the browser's own prompt where it offers one, Share on an
// iPhone or iPad, where Safari has no prompt, and the browser's menu on any other phone. Nothing
// once it runs from the home screen.
function installRow() {
  if (S.installed || matchMedia("(display-mode: standalone)").matches || navigator.standalone) return "";
  const row = (sub, button) => '<div class="setrow"><div class="grow"><div class="ttl">Add to home screen</div><div class="sub">' + sub + "</div></div>" + (button || "") + "</div>";
  if (S.installer) return row("Opens full screen, with its own icon.", '<button class="btn accent" data-act="install">Install</button>');
  const apple = /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  if (!apple && S.me.device.scope !== "phone") return "";
  if (!isSecureContext) return row("Open this server at its https:// address to add it to your home screen.");
  if (apple) return row("Tap Share, then Add to Home Screen.");
  return row("In your browser's menu, choose Add to Home Screen or Install App.");
}

function grow(t) {
  t.style.height = "auto";
  t.style.height = Math.min(Math.ceil(t.scrollHeight + t.offsetHeight - t.clientHeight) + 1, 140) + "px";
}

// --- Doing things ------------------------------------------------------------------------

async function openConv(key) {
  if (S.conv !== key) history.pushState({ conv: key }, "");
  S.conv = key;
  if (S.wide) S.tab = "rivets", rvOpened();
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

// Sends the message: each waiting file first, which the server keeps under the name it answers
// with, then the message naming them.
async function send() {
  const key = S.conv;
  const text = (S.drafts[key] || "").trim();
  const q = (S.attach[key] || []).slice();
  if ((!text && !q.length) || S.sending) return;
  S.sending = true;
  draw();
  try {
    const files = [];
    for (const a of q) {
      let res;
      try {
        res = await fetch("/api/v1/riveting/chats/" + encodeURIComponent(key) + "/files?name=" + encodeURIComponent(a.name), { method: "POST", credentials: "same-origin", headers: { "Content-Type": "application/octet-stream" }, body: a.file });
      } catch (e) {
        throw new Failed(0, "Rivet Cloud isn't reachable, so " + a.name + " wasn't sent. Try again.");
      }
      const data = await res.json().catch(() => ({}));
      if (!res.ok) throw new Failed(res.status, data.error || a.name + " wasn't sent (" + res.status + ").");
      files.push(data.name);
    }
    await api("POST", convPath(key) + "/messages", { text, files });
    S.drafts[key] = "";
    for (const a of q) if (a.url) URL.revokeObjectURL(a.url);
    S.attach[key] = (S.attach[key] || []).filter((a) => !q.includes(a));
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
  // A click anywhere but on the vault picker closes its menu.
  if (S.vaultMenu && !(el && el.dataset.act === "vault-menu")) {
    S.vaultMenu = false;
    if (!el || el.dataset.act === "vault" || el.dataset.act === "vault-new") draw();
  }
  if (!el || el.disabled) return;
  const act = el.dataset.act;
  if (act.startsWith("rv-")) return rvClick(act, el);
  if (act.startsWith("td-")) return tdClick(act, el);
  if (act.startsWith("mp-")) return mpClick(act, el);
  if (act === "open") return openConv(el.dataset.conv);
  if (act === "back") return history.back();
  if (act === "tab") {
    if (S.tab === el.dataset.tab && S.tab === "prefs" && !S.wide && S.page) S.page = null;
    S.tab = el.dataset.tab;
    if (S.tab === "prefs" && S.wide && !S.page) S.page = pages()[0][0];
    draw();
    if (S.tab === "board") await loadBoard().then(draw, (err) => toast(err.message));
    if (S.tab === "rivets" && S.wide && S.conv) await loadConv(S.conv).then(draw, () => {});
    if (S.tab === "calendar") await loadCalendar().then(draw, (err) => toast(err.message));
    if (S.tab === "bookmarks") await syncMarks().then(draw, (err) => (err.status === 0 && S.marks ? draw() : toast(err.message)));
    if (S.tab === "notes") await loadNotes().then(draw, (err) => (err.status === 0 && S.notes.vaults ? draw() : toast(err.message)));
    return;
  }
  if (act === "vault-menu") {
    S.vaultMenu = !S.vaultMenu;
    draw();
    const first = S.vaultMenu && app.querySelector('.vrow[aria-checked="true"]');
    return first ? first.focus() : undefined;
  }
  if (act === "vault") {
    if (el.dataset.vault !== S.vault) S.note = S.noteFrom = null;
    S.vault = el.dataset.vault;
    remember(VAULT, S.vault);
    S.noteQuery = "";
    S.found = null;
    draw();
    return loadNotes().then(draw, (err) => (err.status === 0 ? draw() : toast(err.message)));
  }
  if (act === "note") {
    S.todos = false;
    S.noteFrom = null;
    return openNote(S.vault, el.dataset.path);
  }
  if (act === "vault-new") return newVault();
  if (act === "push-on" || act === "push-off") return setPush(act === "push-on");
  if (act === "install" && S.installer) {
    const prompt = S.installer;
    S.installer = null;
    prompt.prompt();
    prompt.userChoice.then((c) => ((S.installed = S.installed || c.outcome === "accepted"), showPage()), () => {});
    return showPage();
  }
  if (act === "page") return openPage(el.dataset.page);
  if (act === "pages") {
    S.page = null;
    return draw();
  }
  if (act === "note-back") {
    S.note = null;
    S.todos = S.noteFrom === "todos";
    S.noteFrom = null;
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
  if (act === "tick") return tickTask(+el.dataset.line);
  if (act === "mark-new" || act === "mark-edit") return openMark(act === "mark-edit" ? el.dataset.id : "");
  if (act === "mark-cancel") {
    S.markEdit = null;
    return draw();
  }
  if (act === "mark-remove") return removeMark();
  if (act === "send") return send();
  if (act === "unattach") return dropFile(+el.dataset.i);
  if (act === "stop") return stopConv();
  if (act === "retry") return boot();
  if (act === "aside") return openConv(el.dataset.conv);
  if (act === "int-answer") {
    const id = el.dataset.id;
    el.setAttribute("aria-busy", "true");
    api("POST", "/api/v1/integrations/asks/" + encodeURIComponent(id), { answer: el.dataset.answer })
      .catch((e) => e.status === 409 && toast(e.message))
      .finally(() => {
        for (const k of Object.keys(S.asks)) if (S.asks[k].id === id) delete S.asks[k];
        draw();
      });
    return;
  }
  if (act === "dismiss") {
    const r = rivetBy(el.dataset.rivet);
    if (r) delete S.asks[r.id], delete S.asks[r.name];
    return draw();
  }
});

// A bookmark's icon that loads covers its letter; one the server hasn't got is left out, and not
// asked for again until the app opens again.
for (const type of ["load", "error"])
  app.addEventListener(
    type,
    (e) => {
      const img = e.target;
      if (!img.classList || !img.classList.contains("fav")) return;
      S.favs[img.dataset.id] = type === "load";
      if (type === "load") img.parentElement.classList.add("has-fav");
      else img.remove();
    },
    true,
  );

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
  const has = e.target.value.trim().length > 0 || (S.attach[S.conv] || []).length > 0;
  const btn = c && c.querySelector("[data-act=send], [data-act=stop]");
  if (btn && (btn.dataset.act === "stop") === has) draw();
  else if (btn) btn.disabled = !has || S.sending;
});

app.addEventListener("change", (e) => {
  if (e.target.id !== "attach-input") return;
  addFiles([...e.target.files]);
  e.target.value = "";
});

// A picture or file pasted into the message field is attached; pasted text stays text.
app.addEventListener("paste", (e) => {
  if (e.target.id !== "say" || !e.clipboardData) return;
  const files = [...e.clipboardData.files];
  if (!files.length) return;
  if (!e.clipboardData.getData("text/plain")) e.preventDefault();
  addFiles(files);
});

// Files dropped anywhere on an open chat are attached to the message being written.
const carriesFiles = (e) => S.conv && $(".composer textarea") && e.dataTransfer && [...e.dataTransfer.types].includes("Files");
app.addEventListener("dragover", (e) => {
  if (!carriesFiles(e)) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = "copy";
  $(".composer").classList.add("dropping");
});
app.addEventListener("dragleave", (e) => {
  const c = $(".composer");
  if (c && !app.contains(e.relatedTarget)) c.classList.remove("dropping");
});
app.addEventListener("drop", (e) => {
  if (!carriesFiles(e)) return;
  e.preventDefault();
  $(".composer").classList.remove("dropping");
  addFiles([...e.dataTransfer.files]);
});

app.addEventListener("keydown", (e) => {
  if (S.vaultMenu && e.key === "Escape") {
    S.vaultMenu = false;
    draw();
    const picker = $(".vpick-btn");
    if (picker) picker.focus();
    return;
  }
  if (S.vaultMenu && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
    const rows = [...app.querySelectorAll(".vmenu .vrow")];
    const at = rows.indexOf(document.activeElement);
    e.preventDefault();
    if (rows.length) rows[(at + (e.key === "ArrowDown" ? 1 : rows.length - 1)) % rows.length].focus();
    return;
  }
  if (e.target.id === "say" && e.key === "Enter" && (e.ctrlKey || e.metaKey || (!e.shiftKey && matchMedia("(pointer: fine)").matches))) {
    e.preventDefault();
    send();
  }
});

window.addEventListener("beforeinstallprompt", (e) => {
  e.preventDefault();
  S.installer = e;
  if (S.tab === "prefs") showPage();
});
window.addEventListener("appinstalled", () => {
  S.installer = null;
  S.installed = true;
  if (S.tab === "prefs") showPage();
});
// A window made wide or narrow changes between the ribbon and the tabs.
matchMedia("(min-width: 900px)").addEventListener("change", (m) => {
  S.wide = m.matches;
  if (S.wide && S.tab === "prefs" && !S.page) S.page = pages()[0][0];
  draw();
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
// Light or dark left to the device follows it as it changes.
matchMedia("(prefers-color-scheme: light)").addEventListener("change", () => {
  const was = document.documentElement.dataset.theme;
  RivetLook.apply();
  if (document.documentElement.dataset.theme !== was) draw();
});

boot();
