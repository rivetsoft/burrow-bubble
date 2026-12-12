"use strict";
// Burrow Bubble's web app, for phones and browsers. It pairs with a code, then shows the person's
// Rivets, rooms, board, notes, todos, calendar, contacts and bookmarks through the same API and event stream as
// Riveting's window. It opens on Home, which gathers what matters today from every app (home.js).
// A wide window has a ribbon of apps down its left edge and Preferences behind a cog at its foot;
// a phone has a bar of tabs: Home, the views the person pinned, and Menu, which lists them all. Chats come from the server each time, and a message is
// sent only while it answers. The device keeps only the look, which apps show, the Bookmarks
// app's last list, the Contacts app's last list, and the Notes app's last lists and the notes last read, with any edits to
// either that are waiting for the server. Setup, pairing and joining are in start.js,
// Preferences in prefs.js, the Rivets app in a wide window in riveting.js, Todos in todos.js,
// Notes' folders in tree.js, and Contacts in contacts.js.

const ICONS = {
  chat: '<path d="M4 5h16v11H9l-5 4z"/>',
  star: '<path d="M12 3.5l2.6 5.4 5.9.8-4.3 4.1 1 5.8L12 16.8l-5.2 2.8 1-5.8-4.3-4.1 5.9-.8z"/>',
  // Rivet's own marks for the AI providers, as rivet-look draws them: a spark for Claude, a
  // prompt in a window for Codex, a broken ring for Grok, angle brackets for OpenCode.
  pclaude: '<path d="M12 3.5v5.5M12 15v5.5M3.5 12H9M15 12h5.5M6 6l3.9 3.9M14.1 14.1L18 18M18 6l-3.9 3.9M9.9 14.1L6 18"/>',
  pcodex: '<rect x="3.5" y="4.5" width="17" height="15" rx="3.5"/><path d="M8 9.5l3 2.5-3 2.5M13.5 15h3"/>',
  pgrok: '<path d="M17.8 7.2A7.5 7.5 0 1 0 19.4 13"/><path d="M5.5 18.5l13-13"/>',
  popencode: '<path d="M9 6.5L3.5 12 9 17.5M15 6.5l5.5 5.5-5.5 5.5"/>',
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
  mail: '<rect x="3" y="5" width="18" height="14" rx="2"/><path d="M3.5 6.5l8.5 6.5 8.5-6.5"/>',
  pin: '<path d="M12 21s-6.5-6-6.5-11a6.5 6.5 0 0113 0c0 5-6.5 11-6.5 11z"/><circle cx="12" cy="10" r="2.5"/>',
  link: '<path d="M10 14a4 4 0 005.7 0l3-3a4 4 0 00-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 00-5.7 0l-3 3a4 4 0 005.7 5.7l1-1"/>',
  grid: '<rect x="4" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="4" width="6.5" height="6.5" rx="1.5"/><rect x="4" y="13.5" width="6.5" height="6.5" rx="1.5"/><rect x="13.5" y="13.5" width="6.5" height="6.5" rx="1.5"/>',
  clock: '<circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/>',
  palette: '<path d="M12 3.5a8.5 8.5 0 100 17c1.2 0 1.8-.8 1.8-1.7 0-1.3-1.1-1.6-1.1-2.7 0-1 .8-1.6 1.8-1.6H17a3.5 3.5 0 003.5-3.5c0-4.2-3.8-7.5-8.5-7.5z"/><path d="M7.5 12h.01M9.5 8h.01M14.5 8h.01"/>',
  globe: '<circle cx="12" cy="12" r="8.5"/><path d="M3.5 12h17M12 3.5c2.3 2.4 3.4 5.2 3.4 8.5s-1.1 6.1-3.4 8.5c-2.3-2.4-3.4-5.2-3.4-8.5S9.7 5.9 12 3.5z"/>',
  share: '<circle cx="6.5" cy="12" r="2.5"/><circle cx="17.5" cy="6" r="2.5"/><circle cx="17.5" cy="18" r="2.5"/><path d="M8.7 10.8l6.6-3.6M8.7 13.2l6.6 3.6"/>',
  close: '<path d="M6 6l12 12M18 6L6 18"/>',
  copy: '<rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V6a2 2 0 00-2-2H6a2 2 0 00-2 2v8a2 2 0 002 2h2"/>',
  // The note editor's formatting bar.
  bold: '<path d="M7 4.5h6a3.75 3.75 0 010 7.5H7zM7 12h7a3.75 3.75 0 010 7.5H7z"/>',
  task: '<rect x="4" y="4" width="16" height="16" rx="3"/><path d="M8 12.5l3 3 5-6"/>',
  pic: '<rect x="3.5" y="5" width="17" height="14" rx="2"/><path d="M3.5 16l5-5 4 4 3-3 5 5"/><circle cx="15.5" cy="9" r="1.3"/>',
  undo: '<path d="M9 7L4.5 11.5 9 16"/><path d="M4.5 11.5H14a5.5 5.5 0 010 11h-2" transform="translate(0 -3)"/>',
  redo: '<path d="M15 7l4.5 4.5L15 16"/><path d="M19.5 11.5H10a5.5 5.5 0 000 11h2" transform="translate(0 -3)"/>',
  "arrow-up": '<path d="M12 19V5M6 11l6-6 6 6"/>',
  "arrow-down": '<path d="M12 5v14M6 13l6 6 6-6"/>',
  indent: '<path d="M4 5.5h16M11.5 12H20M4 18.5h16M4 9.5l3.5 2.5L4 14.5"/>',
  outdent: '<path d="M4 5.5h16M11.5 12H20M4 18.5h16M7.5 9.5L4 12l3.5 2.5"/>',
  grip: '<path d="M9 6h.01M15 6h.01M9 12h.01M15 12h.01M9 18h.01M15 18h.01" stroke-width="2.6"/>',
  next: '<path d="M9 5l7 7-7 7"/>',
  brain: '<path d="M9 4.5a3 3 0 00-3 3 3 3 0 00-1.5 5.6A3 3 0 008 17.5a2.5 2.5 0 004 1V5.5a2.5 2.5 0 00-3-1z"/><path d="M15 4.5a3 3 0 013 3 3 3 0 011.5 5.6 3 3 0 01-3.5 4.4 2.5 2.5 0 01-4 1"/>',
  search: '<circle cx="10.5" cy="10.5" r="6"/><path d="M15 15l5 5"/>',
  sidebar: '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M14.5 4.5v15"/>',
  "sidebar-left": '<rect x="3.5" y="4.5" width="17" height="15" rx="2"/><path d="M9.5 4.5v15"/>',
  archive: '<rect x="3.5" y="4.5" width="17" height="4" rx="1"/><path d="M5 8.5v11h14v-11M10 12.5h4"/>',
  trash: '<path d="M4.5 7h15M9.5 7V4.5h5V7M6.5 7l1 13h9l1-13"/>',
  clip: '<path d="M19 11.5l-7.4 7.4a4.5 4.5 0 01-6.4-6.4l7.8-7.8a3 3 0 014.2 4.2l-7.8 7.8a1.5 1.5 0 01-2.1-2.1l7-7"/>',
  smile: '<circle cx="12" cy="12" r="8.5"/><path d="M8.5 14a4.5 4.5 0 007 0M9 9.5h.01M15 9.5h.01"/>',
  more: '<path d="M6 12h.01M12 12h.01M18 12h.01" stroke-width="2.6"/>',
  home: '<path d="M4 11.5L12 4.5l8 7"/><path d="M6 10v9.5h4.5v-5h3v5H18V10"/>',
  menu: '<path d="M4 7h16M4 12h16M4 17h16"/>',
  tack: '<path d="M9 4h6l-1 5.5 3 3V14H7v-1.5l3-3z"/><path d="M12 14v6"/>',
};
const I = (n, cls) => '<svg class="i' + (cls ? " " + cls : "") + '" viewBox="0 0 24 24" aria-hidden="true">' + (ICONS[n] || "") + "</svg>";
// Every search box in the app: the magnifier and the field in one raised box (.searchbox in app.css).
const searchBox = (id, label, value, cls) => '<label class="searchbox' + (cls ? " " + cls : "") + '">' + I("search", "sm") + '<input id="' + id + '" type="search" placeholder="' + label + '" aria-label="' + label + '" autocomplete="off" value="' + esc(value) + '"></label>';
const esc = (s) => String(s == null ? "" : s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);
const $ = (sel) => document.querySelector(sel);
const app = document.getElementById("app");

// The Bookmarks tab's copy on this phone, so it works without a connection.
const MARKS = "burrow-bubble-bookmarks";
const WAITING = "burrow-bubble-bookmarks-waiting";
const CLOCK = "burrow-bubble-bookmarks-clock";
// The Notes tab's copy: { vaults, lists: { vault: notes }, texts: { "vault/path": { version, text } } },
// and its saves waiting for the server.
const NOTES = "burrow-bubble-notes";
const NOTES_WAITING = "burrow-bubble-notes-waiting";
// The web app's own settings, as the server last gave them: which apps show, and whether the
// first-run guide was seen. Kept here so the right tabs show without a connection.
// Its name, from when the server was Rivet Cloud, is the server's key for them too, so it stays.
const WEB = "rivet-cloud-web";
// The look the person's computers sync (light or dark, the accent and the style), which Look's
// From Your Computer follows; look.js reads it before the page draws.
const SYNCED_LOOK = "burrow-bubble-synced-look";
// The desktop colors the person's computers sent (look.js reads it), and whether this device
// keeps a look of its own.
const DESKTOPS = "burrow-bubble-desktops";
const LOOK_OWN = "burrow-bubble-look-own";
// Whose picture for Home this browser keeps for opening without a connection.
const PICTURE_OF = "burrow-bubble-picture-of";
const dropPicture = () => ("caches" in window ? caches.delete("home-picture").catch(() => false) : Promise.resolve(false));
// The vault last open in Notes, to open again.
const VAULT = "burrow-bubble-vault";
// The note last open on this device, which Home offers to continue: { vault, path }.
const LAST_NOTE = "burrow-bubble-last-note";

// The apps, in the ribbon's and the tabs' order.
const APPS = [
  { id: "rivets", icon: "chat", label: "Rivets", about: "Chat with your Rivets and your rooms." },
  { id: "notes", icon: "note", label: "Notes", about: "Read and change the vaults you sync." },
  { id: "todos", icon: "check", label: "Todos", about: "Add, change and tick off the todos in your vaults." },
  { id: "calendar", icon: "cal", label: "Calendar", about: "Day, week, month and agenda from your calendars on the server." },
  { id: "contacts", icon: "people", label: "Contacts", about: "Look up, change and add the contacts in your address books." },
  { id: "bookmarks", icon: "mark", label: "Bookmarks", about: "The bookmarks Rivet Bookmarks syncs." },
];
// Home is always first on the ribbon and the bar, and isn't an app to turn off. Preferences is
// the last thing Menu lists.
const HOME = { id: "home", icon: "home", label: "Home" };
const PREFS = { id: "prefs", icon: "cog", label: "Preferences" };
// How many views the bar on a phone holds between Home and Menu: six slots keep their names
// readable at 360 wide.
const BAR_PINS = 4;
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
  calAccounts: null, // accounts the server syncs: { accounts, sign_in }
  calAdd: false, // the Add a CalDAV Account form
  calOwn: false, // sign in with a client of the person's own
  calRemove: null, // an account id waiting on Remove Account / Keep It
  convs: {}, // conv key -> { title, count, lines: { index: line }, from }
  asks: {}, // Rivet id or name -> { sentence, kind }
  tab: "home",
  conv: null,
  aside: {}, // conv key + index -> open
  drafts: {},
  attach: {}, // conv key -> files waiting to go with the next message: [{ file, name, url }]
  sharedMax: 0, // the biggest attachment the server takes in a shared room, in bytes
  extra: {}, // a shared room's conv key -> { board, memory } as the server gave them, when its share shows them
  pane: {}, // a shared room's conv key -> "board" or "memory" while that shows instead of the chat, on a phone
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
  contacts: recall(CONTACTS), // the address books last seen: { books, cards }
  favs: {}, // a link's id -> whether its icon loaded, once it has
  notes: recall(NOTES) || { vaults: null, lists: {}, texts: {} },
  notesWaiting: recall(NOTES_WAITING) || [], // saves not yet taken: { vault, path, base, text }
  vault: null, // the vault open in the Notes tab
  vaultMenu: false, // the vault picker's menu is open
  noteQuery: "",
  note: null, // the note open: { vault, path, version, text }
  noteFrom: null, // "todos" when the note open was opened from Todos, to go back to it
  web: recall(WEB) || {}, // the web app's settings: an app's id -> "off", welcome -> "done"
  wide: matchMedia("(min-width: 900px)").matches, // the ribbon and panes side by side
  page: null, // the Preferences page open
  prefsQuery: "", // what's typed in the Preferences search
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
    throw new Failed(0, "Burrow Bubble isn't reachable. Check your connection, then try again.");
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
    // Home's picture is kept for opening without a connection, for the person it belongs to
    // only: someone else signing in here starts without it.
    if (recall(PICTURE_OF) !== S.me.person.id) dropPicture().then(() => S.me && remember(PICTURE_OF, S.me.person.id));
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
  takeLook();
  loadLook();
  loadDesktops();
  if (!shown(S.tab)) S.tab = (appsShown()[0] || { id: "prefs" }).id;
  await refresh();
  if (S.tab === "prefs" && S.wide) openPage(S.page || firstPage());
  menuMoved();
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
  // The server sends a word, and only these sentences are ever shown, so a link can't put words
  // of its own on the page.
  const BACK = {
    expired: "That sign-in ran out or was already used. Sign in again.",
    failed: "The sign-in didn't finish. Try again.",
    removed: "That integration was removed while you signed in.",
    "connect-expired": "That connect link ran out or was already used. Connect again.",
  };
  if (location.hash.startsWith("#integrations")) {
    const said = location.hash.slice("#integrations=".length);
    history.replaceState(null, "", location.pathname + location.search);
    openPage("integrations");
    P.error = Object.hasOwn(BACK, said) ? BACK[said] : "";
  }
  // Back from connecting an app at Composio: its page, with what went wrong if something did.
  const CONNECTED = {
    other: "That connection isn't the one started here. Connect again.",
    failed: "The connection couldn't be finished. Connect again.",
  };
  if (location.hash.startsWith("#composio=")) {
    const back = new URLSearchParams(location.hash.slice(1));
    history.replaceState(null, "", location.pathname + location.search);
    openPage("integrations");
    cpOpen("app", back.get("composio") || "");
    const said = back.get("said") || "";
    P.error = Object.hasOwn(CONNECTED, said) ? CONNECTED[said] : "";
  }
  // A notification opened the app: show its conversation, or the board at a late card.
  const linked = location.hash.startsWith("#conv=") ? decodeURIComponent(location.hash.slice(6)) : "";
  if (linked) {
    history.replaceState(null, "", location.pathname + location.search);
    openConv(linked);
  }
  if (location.hash.startsWith("#card")) {
    const card = decodeURIComponent(location.hash.slice("#card=".length));
    history.replaceState(null, "", location.pathname + location.search);
    if (!guest()) bdShow(card);
  }
}

// Everything again: after starting, after the connection comes back, or when the server says
// the stream missed too much.
async function refresh() {
  try {
    const shared = await api("GET", "/api/v1/shared-rooms");
    S.shared = shared.rooms;
    S.sharedMax = shared.attachment_max || 0;
    S.extra = {};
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
    // The server reads a due day such as "tomorrow" on the person's clock, and tells the Rivets
    // the time, so it's told the time zone this device is in and whether it tells the time in
    // 12 or 24 hours. One from before it kept a zone isn't asked.
    const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
    const cycle = new Intl.DateTimeFormat([], { hour: "numeric" }).resolvedOptions().hourCycle;
    const hours = cycle ? (cycle === "h11" || cycle === "h12" ? 12 : 24) : null;
    if (ov.board && zone && (ov.zone !== zone || (hours && ov.hours !== hours))) api("PUT", "/api/v1/riveting/zone", hours ? { zone, hours } : { zone }).then(() => ((ov.zone = zone), (ov.hours = hours)), () => {});
    S.asks = {};
    for (const a of ov.asks || []) S.asks[a.rivet] = a.type === "integration_ask" ? integrationAsk(a) : { sentence: a.sentence, kind: a.type === "ask" ? "token" : "missing" };
    for (const key of Object.keys(S.convs)) if (key !== S.conv) delete S.convs[key];
    if (S.conv) await loadConv(S.conv);
    // The board is read whatever shows, for the count of late cards on its tab.
    if (S.tab === "board" || (S.tab === "rivets" && S.wide && RV.view === "board") || bdKnown()) await loadBoard();
    await loadRoutines();
    if (S.tab === "calendar") await loadCalView();
    if (S.tab === "contacts") await loadContacts().catch((e) => { if (e.status !== 0) throw e; });
    if (S.tab === "bookmarks" || S.waiting.length) await syncMarks().catch((e) => { if (e.status !== 0) throw e; });
    if (S.tab === "notes" || S.notesWaiting.length) await loadNotes().catch((e) => { if (e.status !== 0) throw e; });
    if (S.tab === "todos") await loadTodos().catch((e) => { if (e.status !== 0) throw e; });
    if (S.tab === "home") await loadHome().catch((e) => { if (e.status !== 0) throw e; });
    if (ov.event != null) follow(ov.event);
    followShared();
    followNotes();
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
  // A computer's desktop changed its colors: kept, and worn at once when this device follows it.
  if (ev.type === "desktop-look") {
    const all = recall(DESKTOPS) || {};
    all[ev.device] = { name: ev.name, colors: ev.colors, at: ev.at };
    remember(DESKTOPS, all);
    RivetLook.apply();
    if (S.tab === "prefs" && S.page === "look") showPage();
    return;
  }
  // The web app's settings changed on another of this person's devices: the look among them.
  // Its own changes are already here.
  if (ev.type === "web-settings") {
    if (!S.me || ev.device === S.me.device.id) return;
    for (const c of ev.changes || []) S.web[c.key] = c.value;
    remember(WEB, S.web);
    if ((ev.changes || []).some((c) => c.key === "look")) takeLook();
    else draw();
    return;
  }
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
      if (ev.type === "ended") clearAsk(ev.line.speaker), rvMemStale();
      // A Rivet moves its cards as it finishes, so a shared room's board is read again then.
      if (ev.type === "ended" && S.extra[ev.conv] && S.extra[ev.conv].board) loadExtra(ev.conv, "board").then(draw, () => {});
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
      toast(ev.name + " asked to run something on the server, and Burrow Bubble refused.");
      break;
    case "offers":
      for (const o of ev.offers || []) if (!(ov.offers || []).some((x) => x.id === o.id)) toast(nameOf(o.from) + " suggested a new Rivet.");
      ov.offers = ev.offers || [];
      break;
    case "changes":
      for (const c of ev.changes || []) if (c.state === "waiting" && !(ov.changes || []).some((x) => x.id === c.id)) toast(nameOf(c.from) + " wants to " + c.asks + ".");
      ov.changes = ev.changes || [];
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
    case "routines":
      return void loadRoutines().then(draw);
    // Cards changed, by a Rivet or on any device. The person's own board takes the cards the
    // event carries; a shared room's is read again, as its share shows it now.
    case "board": {
      if (ev.conv) return void (S.extra[ev.conv] && S.extra[ev.conv].board && loadExtra(ev.conv, "board").then(draw, () => {}));
      if (!S.board) return;
      const gone = (ev.gone || []).map((g) => g.id);
      const tasks = (S.board.tasks || []).filter((t) => !gone.includes(t.id));
      for (const card of ev.cards || []) {
        const at = tasks.findIndex((t) => t.id === card.id);
        if (at < 0) tasks.push(card);
        else tasks[at] = card;
      }
      S.board.tasks = tasks;
      break;
    }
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

function calState(a) {
  if (a.needs_sign_in) return "Needs signing in again";
  if (a.state === "error") return a.detail || "Couldn't sync";
  if (!a.synced) return "Waiting to sync";
  return "";
}

function calAccounts() {
  const box = S.calAccounts;
  if (!box || guest()) return "";
  const accounts = box.accounts || [];
  let h = '<div class="card cal-accounts"><div class="pad">';
  h += '<div class="row"><span class="ttl">Accounts</span><span class="grow"></span>' + (typeof CAL !== "undefined" && CAL.settings ? '<button class="btn ghost small" data-act="cal-settings-close">Close</button>' : "") + '<button class="btn ghost small" data-act="cal-add">' + (S.calAdd ? "Cancel" : "Add CalDAV Account") + "</button></div>";
  if (!accounts.length) h += '<p class="muted">No accounts yet. Move one from Rivet Calendar on a paired computer, or add a CalDAV account here.</p>';
  for (const a of accounts) {
    const who = a.user ? a.name + " · " + a.user : a.name;
    const state = calState(a);
    h += '<div class="item"><span class="grow"><span class="ttl ell block">' + esc(who) + "</span>" + (state ? '<span class="sub ell block">' + esc(state) + "</span>" : "") + "</span>";
    if (S.calRemove === a.id) {
      h += '<button class="btn small danger" data-act="cal-remove" data-id="' + esc(a.id) + '">Remove Account</button><button class="btn small ghost" data-act="cal-keep">Keep It</button>';
    } else {
      h += '<button class="btn ghost small" data-act="cal-ask-remove" data-id="' + esc(a.id) + '">Remove</button>';
    }
    h += "</div>";
    if (a.needs_sign_in) h += '<p class="muted">Sign in again from Rivet Calendar on a paired computer.</p>';
  }
  if (S.calAdd) {
    h += '<form class="stack" data-cal="add" onsubmit="return false">';
    h += '<label class="field"><span>Server</span><input name="url" placeholder="nextcloud.example.org" required></label>';
    h += '<label class="field"><span>User name</span><input name="user" required></label>';
    h += '<label class="field"><span>Password</span><input name="secret" type="password" required></label>';
    h += '<label class="field"><span>Name</span><input name="name" placeholder="Optional"></label>';
    h += '<button class="btn accent" data-act="cal-save" type="button">Add Account</button></form>';
  }
  const sign = box.sign_in || {};
  if (sign.reason) h += '<p class="muted">' + esc(sign.reason) + "</p>";
  h += '<button class="btn ghost small" data-act="cal-own">' + (S.calOwn ? "Cancel" : "Use Your Client") + "</button>";
  if (S.calOwn) {
    h += '<form class="stack" data-cal="own" onsubmit="return false">';
    h += '<label class="field"><span>Provider</span><select name="kind"><option value="google">Google</option><option value="microsoft">Microsoft</option></select></label>';
    h += '<label class="field"><span>Client ID</span><input name="client" required></label>';
    h += '<label class="field"><span>Client secret</span><input name="client_secret" type="password"></label>';
    if (sign.redirect) h += '<p class="muted">Your client has to list this address: ' + esc(sign.redirect) + "</p>";
    h += '<button class="btn accent" data-act="cal-sign" type="button">Sign In</button></form>';
  }
  return h + "</div></div>";
}

async function saveCalAccount() {
  const form = document.querySelector('[data-cal="add"]');
  if (!form) return;
  const data = Object.fromEntries(new FormData(form).entries());
  data.kind = "caldav";
  try {
    await api("POST", "/api/v1/calendar/accounts", data);
    S.calAdd = false;
    await loadCalendar();
    draw();
  } catch (e) {
    toast(e.message);
  }
}

async function startCalSignIn() {
  const form = document.querySelector('[data-cal="own"]');
  if (!form) return;
  const data = Object.fromEntries(new FormData(form).entries());
  try {
    const out = await api("POST", "/api/v1/calendar/accounts/sign-in", data);
    if (out.url) location.href = out.url;
  } catch (e) {
    toast(e.message);
  }
}

async function removeCalAccount(id) {
  try {
    await api("DELETE", "/api/v1/calendar/accounts/" + encodeURIComponent(id));
    S.calRemove = null;
    await loadCalendar();
    draw();
  } catch (e) {
    toast(e.message);
  }
}

// The next two weeks of the person's calendars on the server, read only. The server is asked from
// the day before, as its days may start hours before or after this phone's.
async function loadCalendar() {
  const from = new Date(Date.now() - 864e5);
  const day = from.getFullYear() + "-" + String(from.getMonth() + 1).padStart(2, "0") + "-" + String(from.getDate()).padStart(2, "0");
  const [cal, accounts] = await Promise.all([api("GET", "/api/v1/calendar?from=" + day + "&days=16"), api("GET", "/api/v1/calendar/accounts").catch(() => null)]);
  S.cal = cal;
  if (accounts) S.calAccounts = accounts;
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
// Burrow Bubble of their own to keep them in, and sees only the apps for what's shared with them.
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

// The computers of this person's that have sent their desktop's colors, for Look's "Follow
// NAME's Desktop". Kept here so the colors are there before the page draws next time.
async function loadDesktops() {
  const got = await api("GET", "/api/v1/look/desktops").catch(() => null);
  if (!got) return;
  const all = {};
  for (const d of got.desktops || []) all[d.device] = { name: d.name, colors: d.colors, at: d.at };
  if (JSON.stringify(all) === JSON.stringify(recall(DESKTOPS) || {})) return;
  remember(DESKTOPS, all);
  RivetLook.apply();
  if (S.tab === "prefs" && S.page === "look") showPage();
}

// The person's look is kept on the server with the web app's other settings, and every device
// of theirs wears it, unless a device keeps a look of its own (Look's switch, kept on the device).
const lookOwn = () => recall(LOOK_OWN) === true;
// Look's other options as they're kept and sent: only the ones chosen, in one order, so a look
// with none reads the same on every device.
const lookOptions = () => {
  const o = RivetLook.options();
  const out = {};
  for (const k of Object.keys(o).sort()) if (o[k] !== "" && !(k === "round" && o[k] === 1) && !(k === "light_at" && o[k] === "07:00") && !(k === "dark_at" && o[k] === "19:00") && !(k === "dim" && o[k] === 30)) out[k] = o[k];
  return out;
};
const lookText = () => {
  const c = recall("burrow-bubble-colors") || {};
  const text = (k) => {
    try {
      return localStorage.getItem(k) || "";
    } catch (e) {
      return "";
    }
  };
  // A palette goes by its name: every device has the colors.
  return JSON.stringify({ source: c.source || "", palette: (c.palette && c.palette.name) || "", accent: c.accent || "", secondary: c.secondary || "", tertiary: c.tertiary || "", surface_dark: c.surface_dark || "", surface_light: c.surface_light || "", tint: Boolean(c.tint), desktop: c.desktop || "", theme: text("burrow-bubble-theme"), style: text("burrow-bubble-look"), options: lookOptions() });
};
// Sends this device's look to the person's others, after a change in Look.
function sendLook() {
  if (!S.me || guest() || lookOwn()) return;
  const text = lookText();
  if (text !== S.web.look) setWeb("look", text).catch((e) => toast(e.message));
}
// Wears the person's look here. A device that had a look before the person did gives them its own.
function takeLook() {
  if (!S.me || guest() || lookOwn()) return;
  if (!S.web.look) {
    if (recall("burrow-bubble-colors") || recall("burrow-bubble-synced-look") || recall("burrow-bubble-options")) sendLook();
    return;
  }
  if (S.web.look === lookText()) return;
  let l;
  try {
    l = JSON.parse(S.web.look);
  } catch (e) {
    return;
  }
  const scheme = RIVET_SCHEMES.find((p) => p.name === l.palette);
  remember("burrow-bubble-colors", { source: l.source, palette: scheme ? { name: scheme.name, dark: scheme.dark, colors: scheme.colors } : null, accent: l.accent, secondary: l.secondary, tertiary: l.tertiary, surface_dark: l.surface_dark, surface_light: l.surface_light, tint: Boolean(l.tint), desktop: l.desktop });
  remember("burrow-bubble-options", l.options && Object.keys(l.options).length ? l.options : null);
  try {
    for (const [k, v] of [["burrow-bubble-theme", l.theme], ["burrow-bubble-look", l.style]]) v ? localStorage.setItem(k, v) : localStorage.removeItem(k);
  } catch (e) {}
  RivetLook.apply();
  draw();
  if (S.tab === "prefs" && S.page === "look") showPage();
}
// Turning the switch off takes the person's look, when they have one, or gives them this one.
async function setLookOwn(own) {
  remember(LOOK_OWN, own ? true : null);
  if (!own) takeLook();
}


// The time and count of the last change made here, so two in one millisecond keep their order.
const WEB_LAST = { ms: 0, n: 0 };
async function setWeb(key, value) {
  const was = S.web[key];
  S.web[key] = value;
  remember(WEB, S.web);
  // A guest has no settings on the server, so theirs stay on this device.
  if (guest()) return;
  const device = String(S.me.device.id || "").replace(/[^A-Za-z0-9]/g, "").slice(0, 32) || "web";
  const ms = Math.floor(Date.now() + S.skew * 1000);
  WEB_LAST.n = ms > WEB_LAST.ms ? 0 : WEB_LAST.n + 1;
  WEB_LAST.ms = Math.max(ms, WEB_LAST.ms);
  const stamp = () => String(WEB_LAST.ms).padStart(13, "0") + "." + String(WEB_LAST.n).padStart(4, "0") + "." + device;
  try {
    // The server keeps the change with the later clock. This device's clock is the server's to
    // the second only, so a change made a moment after another device's can carry the earlier
    // one and be left out. The server answers with the clock it kept: a change it left out is
    // sent again from just after that one, as the later change it is.
    for (let tries = 0; tries < 3; tries++) {
      const clock = stamp();
      const got = await api("POST", "/api/v1/settings/" + WEB + "/changes", { since: 0, changes: [{ key, value, clock }] });
      const kept = ((got && got.changes) || []).find((c) => c.key === key);
      if (!kept || kept.clock <= clock || S.web[key] !== value) break;
      WEB_LAST.ms = Math.max(WEB_LAST.ms, parseInt(kept.clock, 10) || 0);
      WEB_LAST.n = (parseInt(kept.clock.split(".")[1], 10) || 0) + 1;
    }
  } catch (e) {
    if (was == null) delete S.web[key];
    else S.web[key] = was;
    remember(WEB, S.web);
    throw e;
  }
}

const guest = () => S.me && S.me.person.role === "guest";
const appsShown = () => APPS.filter((a) => (guest() ? a.id === "notes" || (a.id === "todos" && S.lent.includes("vault")) || (a.id === "rivets" && S.shared.length > 0) || (a.id === "calendar" && S.lent.includes("calendar")) || (a.id === "contacts" && S.lent.includes("contacts")) || (a.id === "bookmarks" && S.lent.includes("bookmarks")) : S.web[a.id] !== "off"));
// The board, the routines and the memories are part of Rivets: views in a wide window, screens
// of their own on a phone.
const inRivets = (id) => id === "board" || id === "routines" || id === "memory";
const shown = (id) => id === "prefs" || id === "home" || appsShown().some((a) => a.id === (inRivets(id) ? "rivets" : id));
// The app the ribbon and the tabs mark, which is Rivets while its board or routines are open.
const tabOf = () => (inRivets(S.tab) ? "rivets" : S.tab);

// Everything Menu lists: Home, each app that's on, and Preferences.
const menuItems = () => [HOME].concat(appsShown(), [PREFS]);
// The views pinned to the bar, in Menu's order: the person's choice, or the first that fit.
function pins() {
  const can = menuItems().slice(1).map((a) => a.id);
  const kept = typeof S.web.pins === "string" ? S.web.pins.split(",") : can;
  return can.filter((id) => kept.includes(id)).slice(0, BAR_PINS);
}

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
  if (NL.es) NL.es.close();
  NL.es = null;
  S.shared = [];
  S.lent = [];
  S.me = S.ov = S.marks = S.contacts = null;
  dropPicture();
  remember(PICTURE_OF, null);
  HM.data = HM.engines = null;
  CT.open = CT.edit = null;
  S.waiting = [];
  for (const k of [MARKS, WAITING, CLOCK, NOTES, NOTES_WAITING, CONTACTS]) remember(k, null);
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
  // A picture face, by its stamp, so a new one is fetched and the old one stays cached.
  const pic = r && r.id && r.face && /^[0-9a-f]{16}$/.test(r.face.picture || "");
  if (pic && document.documentElement.dataset.faces !== "initials") return '<span class="face pic' + (small ? " s" : "") + '"><img src="/api/v1/riveting/rivets/' + encodeURIComponent(r.id) + "/face?v=" + r.face.picture + '" alt=""></span>';
  const color = r && r.face && /^#[0-9a-f]{6}$/i.test(r.face.color) ? r.face.color.slice(1).toLowerCase() : "e9dee5";
  // Look's Initials: the first letter of the name on the Rivet's color, for pictures and poses alike.
  if (document.documentElement.dataset.faces === "initials") return '<span class="face ini' + (small ? " s" : "") + '"><svg viewBox="0 0 40 40" aria-hidden="true"><rect width="40" height="40" fill="#' + color + '"/><text x="20" y="26.5" text-anchor="middle" font-size="18" fill="' + RivetLook.onFill("#" + color) + '">' + esc(((r && r.name) || "").trim().slice(0, 1).toUpperCase()) + "</text></svg></span>";
  return '<span class="face bot' + (small ? " s" : "") + '"><img src="bots/' + color + '.svg" alt=""></span>';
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
// A message at the bottom, with a button such as Undo when there's one. Nothing shows for an empty
// one, and a raw script error is put in plain words first, with the error after them for anyone
// reporting it.
function toast(text, action) {
  if (text == null || String(text).trim() === "" || /^(null|undefined|NaN)$/.test(String(text).trim())) return;
  text = String(text);
  if (/Cannot read propert|is not a function|is not defined|is (null|undefined)|^\w*Error\b/.test(text)) text = "Something went wrong on this page. Go back and try again. (" + text + ")";
  const t = document.getElementById("toast");
  t.textContent = text;
  if (action) {
    const b = document.createElement("button");
    b.className = "toast-act";
    b.textContent = action.label;
    b.onclick = () => {
      t.hidden = true;
      action.go();
    };
    t.append(" ", b);
  }
  t.hidden = false;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => (t.hidden = true), action ? 7000 : 4000);
}

// --- Screens -----------------------------------------------------------------------------

function drawUnreachable() {
  app.innerHTML =
    '<div class="app"><div class="banner">' + I("off") + '<div class="grow">Burrow Bubble isn\'t reachable. Your Rivets are still on the server.</div></div>' +
    '<div class="scroll"><div class="empty"><div class="big-ic">' + I("server") + '</div><div class="ttl">Waiting for the server</div><p class="muted">This opens your Rivets as soon as your server answers.</p>' +
    '<button class="btn accent" data-act="retry">' + I("refresh") + "Try Again</button></div></div></div>";
}

// Which screen the state shows, so a redraw of the same one can keep its scroll and fields.
function viewKey() {
  if (!S.wide && S.conv) return "c:" + S.conv;
  if (S.tab === "prefs") return "p:" + (S.page || "");
  if (S.wide && S.tab === "rivets") return "r:" + RV.view + ":" + (S.conv || "");
  if (S.tab === "bookmarks" && S.markEdit) return "m:" + (S.markEdit.id || "new");
  if (S.tab === "contacts" && CT.edit) return "k:" + (CT.edit.item || "new");
  if (S.tab === "contacts") return "t:contacts/" + (CT.open || "");
  if (S.tab === "todos") return "d:" + tdVault();
  if (S.tab === "home") return "h:";
  if (S.tab === "notes" && cfOpen()) return "x:" + CF.open.vault + "/" + CF.open.copy;
  if (S.tab === "notes" && S.note) return "n:" + S.note.vault + "/" + S.note.path + "|" + (S.vault || "");
  if (S.tab === "notes") return "t:notes/" + (S.vault || "") + (S.vault && !S.wide ? "/" + ftPlace().folder : "");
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
  if (same && /^[wn](m:|e:|k:|p:.)/.test(view)) return drawNav();
  const scrolls = {};
  for (const el of app.querySelectorAll(".scroll[id]")) scrolls[el.id] = [el.scrollTop, el.scrollHeight - el.scrollTop - el.clientHeight < 60];
  const active = document.activeElement;
  const focused = active && (active.id === "say" || active.id === "mark-q" || active.id === "ct-q" || active.id === "note-q" || active.id === "td-q" || active.id === "td-add" || active.id === "tf-title" || active.id === "tf-notes" || active.id === "tf-tag" || active.id.startsWith("rv-")) ? active.id : "";
  const sel = focused && "selectionStart" in active ? [active.selectionStart, active.selectionEnd] : null;
  const card = active && active.classList.contains("tcard") ? [active.dataset.path, active.dataset.line] : null;
  const onBoard = bdFocused();

  if (S.conv && (!S.wide || S.tab === "rivets")) hmSee(S.conv);
  app.innerHTML = layout();
  app.dataset.view = view;
  // Each calendar's color, set here since the page's policy allows no inline styles.
  for (const dot of app.querySelectorAll(".dot[data-color], .cal-chip[data-color]")) if (dot.dataset.color) dot.style.background = dot.dataset.color;
  if (typeof calPaint === "function") calPaint();
  rvPaint();
  hmFit();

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
  bdDrawn(onBoard);
  edMount();
  const first = $("#m-name");
  if (first && !same) first.focus();
  if (S.tab === "prefs" && S.page && !(!S.wide && S.conv)) showPage();
}

// The ribbon or the tabs alone, for a badge that changed while a form or a page is open.
function drawNav() {
  const nav = app.querySelector(".ribbon, .tabs");
  if (nav) nav.outerHTML = S.wide ? ribbon() : tabBar();
}

function layout() {
  if (!S.wide && S.conv) return '<div class="app"><div class="main">' + chatPane() + "</div>" + rvSheet() + "</div>";
  const body = S.tab === "prefs" ? prefsScreen() : appScreen();
  if (S.wide) return '<div class="app wide">' + ribbon() + '<div class="main">' + body + "</div></div>";
  return '<div class="app"><div class="main">' + body + "</div>" + tabBar() + "</div>";
}

function offlineBanner() {
  return S.online ? "" : '<div class="banner" role="status">' + I("off") + "<div class=\"grow\">Burrow Bubble isn't reachable. This shows the last you saw, and sending is off until it answers.</div></div>";
}

const asking = () => rivets().filter((r) => askFor(r)).length + offersIn().length + changesIn().length;
// New Rivets a Rivet suggested, waiting for the person: all of them, or one conversation's.
const offersIn = (key) => ((S.ov && S.ov.offers) || []).filter((o) => !key || o.conv === key);
// Rivets' changes to Rivets waiting as cards: all of them, or one conversation's.
const changesIn = (key) => ((S.ov && S.ov.changes) || []).filter((c) => c.state === "waiting" && (!key || c.conv === key));
const changeOf = (id) => ((S.ov && S.ov.changes) || []).find((c) => c.id === id);

// The wide window's apps, down its left edge, with Preferences at the foot.
function ribbon() {
  const item = (id, icon, label, badge, cls) =>
    '<button class="' + (cls || "") + '" data-act="tab" data-tab="' + id + '" aria-current="' + (tabOf() === id ? "page" : "false") + '" title="' + label + '" aria-label="' + label + '"><span class="ic">' + I(icon) + "</span>" + (cls ? "" : '<span class="lbl">' + label + "</span>") + (badge ? '<span class="badge">' + badge + "</span>" : "") + "</button>";
  return '<nav class="ribbon" aria-label="Apps"><img class="logo" src="icon.svg" alt="">' + [HOME].concat(appsShown()).map((a) => item(a.id, a.icon, a.label, a.id === "rivets" ? asking() : 0)).join("") + '<span class="grow"></span>' + item("prefs", "cog", "Preferences", 0, "cog") + "</nav>";
}

// The bar on a phone: Home, the pinned views, and Menu, which is marked while the view open isn't
// on the bar and carries Rivets' badge while Rivets isn't.
function tabBar() {
  const on = pins(), here = tabOf();
  const bar = menuItems().filter((a) => a.id === "home" || on.includes(a.id));
  const badge = (n) => (n ? '<span class="badge">' + n + "</span>" : "");
  const tab = (a) => '<button role="tab" data-act="tab" data-tab="' + a.id + '" aria-selected="' + (here === a.id) + '"><span class="ic">' + I(a.icon) + "</span>" + a.label + badge(a.id === "rivets" ? asking() : 0) + "</button>";
  const menu = '<button role="tab" data-act="menu" aria-haspopup="dialog" aria-selected="' + !bar.some((a) => a.id === here) + '"><span class="ic">' + I("menu") + "</span>Menu" + badge(on.includes("rivets") || !shown("rivets") ? 0 : asking()) + "</button>";
  return '<nav class="tabs' + (bar.length > 4 ? " many" : "") + '" role="tablist">' + bar.map(tab).join("") + menu + "</nav>";
}

// --- Menu -----------------------------------------------------------------------------------
// A drawer over the app on a phone, listing every view: a row opens it, and its pin puts it on
// the bar or takes it off. Home is always on the bar. It's drawn outside #app, so a form or a
// page under it keeps what's in it.

let MENU = null;
function menuHtml(said) {
  const on = pins(), here = tabOf(), full = on.length >= BAR_PINS;
  const row = (a) => {
    const pinned = on.includes(a.id);
    const pin = a.id === "home" ? '<span class="dr-fixed" title="Home is always on the bar">' + I("tack", "sm") + "</span>" : '<button class="btn ghost icon dr-pin' + (full && !pinned ? " full" : "") + '" data-menu="pin" data-id="' + a.id + '" aria-pressed="' + pinned + '" title="' + (pinned ? "Take Off the Bar" : "Pin to the Bar") + '" aria-label="' + (pinned ? "Take " + a.label + " off the bar" : "Pin " + a.label + " to the bar") + '">' + I("tack", "sm") + "</button>";
    return '<div class="dr-row"><button class="item dr-go" data-menu="go" data-id="' + a.id + '" aria-current="' + (here === a.id ? "page" : "false") + '"><span class="ic">' + I(a.icon) + '</span><span class="grow ttl">' + a.label + "</span>" + (a.id === "rivets" && asking() ? '<span class="dr-n">' + asking() + "</span>" : "") + "</button>" + pin + "</div>";
  };
  const note = said || (full ? "The bar is full. Take one off to pin another." : on.length + " of " + BAR_PINS + " pinned to the bar.");
  return '<div class="dr-scrim" data-menu="close"></div><aside class="drawer" role="dialog" aria-modal="true" aria-label="Menu"><header class="dr-top"><img class="logo" src="icon.svg" alt=""><span class="grow dr-name">Burrow Bubble</span><button class="btn ghost icon" data-menu="close" title="Close" aria-label="Close Menu">' + I("close") + '</button></header><nav class="dr-list" aria-label="Views">' + menuItems().map(row).join("") + '</nav><p class="dr-note' + (said ? " said" : "") + '" id="dr-note" role="status">' + esc(note) + "</p></aside>";
}

function openDrawer() {
  if (MENU || S.wide) return;
  MENU = document.createElement("div");
  MENU.className = "dr opening";
  MENU.innerHTML = menuHtml();
  MENU.addEventListener("click", (e) => {
    const el = e.target.closest("[data-menu]");
    if (!el) return;
    if (el.dataset.menu === "close") return closeDrawer();
    if (el.dataset.menu === "go") return closeDrawer(), openTab(el.dataset.id);
    setPin(el.dataset.id, el.getAttribute("aria-pressed") !== "true");
  });
  MENU.addEventListener("keydown", (e) => e.key === "Escape" && closeDrawer());
  document.body.append(MENU);
  (MENU.querySelector('.dr-go[aria-current="page"]') || MENU.querySelector(".dr-go")).focus();
}

function closeDrawer() {
  if (!MENU) return;
  MENU.remove();
  MENU = null;
  const back = app.querySelector('[data-act="menu"]');
  if (back) back.focus();
}

// Pins a view to the bar or takes it off, here at once and on the person's other devices.
function setPin(id, on) {
  const now = pins().filter((x) => x !== id);
  let said = "";
  if (on && now.length >= BAR_PINS) said = "The bar is full. Take one off to pin another.";
  else {
    if (on) now.push(id);
    setWeb("pins", now.join(",")).catch((e) => (toast(e.message), drawNav(), MENU && (MENU.innerHTML = menuHtml())));
    drawNav();
  }
  if (!MENU) return;
  MENU.classList.remove("opening");
  MENU.innerHTML = menuHtml(said);
  const again = MENU.querySelector('.dr-pin[data-id="' + id + '"]');
  if (again) again.focus();
}

// Someone who had every view on the bar is told once where the ones that left it went.
function menuMoved() {
  if (S.wide || guest() || typeof S.web.pins === "string" || S.web.menu === "seen" || S.web.welcome !== "done") return;
  const off = menuItems().slice(1).filter((a) => !pins().includes(a.id)).map((a) => a.label);
  if (!off.length) return;
  toast(rtAnd(off) + (off.length > 1 ? " are" : " is") + " in Menu now. Pin the ones you want on the bar.", { label: "Open Menu", go: openDrawer });
  setWeb("menu", "seen").catch(() => {});
}

function bar(title, sub, extra) {
  return '<header class="top"><h1 class="titles"><span class="ell">' + esc(title) + "</span>" + (sub ? '<span class="muted ell">' + esc(sub) + "</span>" : "") + "</h1>" + (extra || "") + "</header>";
}

const emptyPane = (icon, title, text) => '<div class="scroll"><div class="empty"><div class="big-ic">' + I(icon) + '</div><div class="ttl">' + esc(title) + '</div><p class="muted">' + esc(text) + "</p></div></div>";

function appScreen() {
  if (S.tab === "home") return homeScreen();
  if (!appsShown().length) return bar("Burrow Bubble") + '<div class="scroll"><div class="empty"><div class="big-ic">' + I("grid") + '</div><div class="ttl">Every app is off</div><p class="muted">Turn one on in Preferences, on the Apps page.</p><button class="btn accent" data-act="page" data-page="apps">' + I("cog") + "Open Apps</button></div></div>";
  if (inRivets(S.tab) && S.wide) (RV.view = S.tab), (S.tab = "rivets");
  if (S.tab === "routines") return rtView(true);
  if (S.tab === "memory") return rvMemScreen();
  if (S.tab === "board") return bar("Board", "Cards move as your Rivets work on them.").replace('<header class="top">', '<header class="top"><button class="btn ghost icon back" data-act="tab" data-tab="rivets" aria-label="Back to Rivets">' + I("back") + "</button>") + offlineBanner() + '<div class="scroll" id="board">' + bdBody() + "</div>";
  if (S.tab === "calendar") return typeof calScreen === "function" ? calScreen() : bar("Calendar") + agenda();
  if (S.tab === "bookmarks") return S.markEdit ? markForm() : bookmarks();
  if (S.tab === "contacts") return contactsScreen();
  if (S.tab === "todos") return todosScreen();
  if (S.tab === "notes") {
    const note = cfScreen() || (S.note ? edScreen() : null);
    if (!S.vault) return S.wide ? '<div class="split"><section class="pane">' + noVaults() + "</section></div>" : noVaults();
    if (!S.wide) return note || noteList();
    return '<div class="split"><aside class="pane side">' + noteList() + '</aside><section class="pane">' + (note || emptyPane("note", "Choose a note", "It opens here, to read or to change.")) + "</section></div>";
  }
  const head = bar("Rivets", S.ov && S.ov.person ? "Hi, " + S.ov.person : "", guest() ? "" : '<button class="btn ghost icon bd-tab" data-act="tab" data-tab="board" title="Board" aria-label="' + bdTab().label + '">' + I("board") + bdTab().count + '</button><button class="btn ghost icon" data-act="rv-more" title="Routines and memories" aria-label="Routines and memories" aria-haspopup="menu">' + I("more") + "</button>") + offlineBanner() + '<div class="scroll" id="roster">' + roster() + "</div>";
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
      '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(r.name) + (rvTag(r.id) ? ' <span class="rv-tag">' + rvTag(r.id) + "</span>" : "") + (r.title ? ' <span class="sub">' + esc(r.title) + "</span>" : "") + '</span><span class="sub tnum">' + when(r.last && r.last.at) + "</span></span>" +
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

// --- A shared room's memory and board, when its share shows them ------------------------------

async function loadExtra(key, what) {
  const room = sharedRoom(key);
  if (!room || !room[what]) return;
  const got = await api("GET", convPath(key) + "/" + what);
  (S.extra[key] = S.extra[key] || {})[what] = got;
}

// A shared room's cards, and on a share to write in, a form to add one for one of its Rivets.
function sharedBoard(room) {
  const got = (S.extra[room.conv] || {}).board;
  let h = "";
  if (room.access === "edit") {
    const pick = '<option value="">For any of them</option>' + (room.members || []).map((m) => '<option value="' + esc(m.name) + '">For ' + esc(m.name) + "</option>").join("");
    h += '<form class="card-add" id="card-form"><input class="input" id="card-title" maxlength="80" placeholder="A card for this room" aria-label="Card title"><select class="input" id="card-rivet" aria-label="Which Rivet">' + pick + '</select><button class="btn accent"' + (S.sending ? " disabled" : "") + ">Add Card</button></form>";
  }
  return h + bdShared(got, (name) => (room.members || []).find((m) => m.name === name));
}

// A shared room's memory, to read: pinned lines first, then the newest.
function sharedMemory(room) {
  const m = (S.extra[room.conv] || {}).memory;
  let h = '<div class="rv-mem"><h2>Room memory</h2><p class="muted">Every Rivet in the room reads this before it answers there. ' + esc(room.by) + " shares it with you to read.</p>";
  if (!m) return h + '<div class="empty"><div class="spin"></div></div></div>';
  if (!m.items.length) h += '<p class="muted">Nothing remembered yet.</p>';
  const order = m.items.map((it, i) => i).filter((i) => m.items[i].pinned).concat(m.items.map((it, i) => i).filter((i) => !m.items[i].pinned).reverse());
  order.forEach((i, n) => {
    const it = m.items[i];
    if (n === 0 || it.pinned !== m.items[order[n - 1]].pinned) h += '<div class="hd rv-mem-hd">' + (it.pinned ? "Pinned" : "Newest first") + "</div>";
    h += '<div class="rv-mem-line"><span class="grow">' + esc(it.text) + "</span></div>";
  });
  return h + "</div>";
}

async function addCard() {
  const key = S.conv;
  const title = ($("#card-title") || {}).value || "";
  if (!title.trim() || S.sending) return;
  S.sending = true;
  try {
    await api("POST", convPath(key) + "/board", { title, rivet: ($("#card-rivet") || {}).value || "" });
    await loadExtra(key, "board");
  } catch (e) {
    toast(e.message);
  }
  S.sending = false;
  draw();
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
  if (!h) return '<div class="empty"><div class="big-ic">' + I("cal") + '</div><div class="ttl">Nothing in the next two weeks</div><p class="muted">Events from calendars on this server show here, including accounts the server syncs.</p></div>';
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
    throw new Failed(0, "Burrow Bubble isn't reachable. Check your connection, then try again.");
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

// The vaults: the person's own, then those shared with them, which are known by "/" and the share.
async function loadVaults() {
  const got = await api("GET", "/api/v1/notes");
  S.notes.vaults = got.vaults.map((v) => Object.assign(v, { key: v.name })).concat((got.shared || []).map((v) => Object.assign(v, { key: "/" + v.share, read_only: v.access !== "edit" })));
}

// Sends the saves waiting here, then reads the vaults and the open vault's notes again.
async function loadNotes() {
  for (const w of S.notesWaiting.slice()) {
    if (ED.key === w.vault + "/" + w.path) continue;
    await putNote(w.vault, w.path, w.base, w.text);
    S.notesWaiting = S.notesWaiting.filter((x) => x !== w);
    remember(NOTES_WAITING, S.notesWaiting.length ? S.notesWaiting : null);
  }
  await loadVaults();
  if (S.vault && !vaultOf(S.vault)) S.vault = S.note = null;
  if (!S.vault && S.notes.vaults.length) S.vault = vaultOf(recall(VAULT)) ? recall(VAULT) : keyOf(S.notes.vaults[0]);
  if (S.vault) {
    const q = S.noteQuery.trim();
    const got = await api("GET", vaultUrl(S.vault) + "/notes" + (q ? "?q=" + encodeURIComponent(q) : ""));
    if (!q) S.notes.lists[S.vault] = got.notes;
    if (!q) await cfLoad(S.vault).catch(() => {});
    S.notes.attachments = Object.assign(S.notes.attachments || {}, { [S.vault]: got.attachments != null ? got.attachments : "Attachments" });
    const open = S.note && S.note.vault === S.vault && got.notes.find((x) => x.path === S.note.path);
    if (open && open.version > ED.base && ED.key === S.vault + "/" + open.path) edReload(false);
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
  remember(LAST_NOTE, { vault, path });
  edFlush();
  S.note = { vault, path, version: kept ? kept.version : 0, text: kept ? kept.text : null };
  draw();
  try {
    const res = await noteFetch("GET", fileUrl(vault, path));
    if (!res.ok) throw new Failed(res.status, res.status === 404 ? "This note isn't on the server any more." : "The server couldn't open it (" + res.status + ").");
    const text = await res.text();
    const version = +res.headers.get("x-rivet-version") || 0;
    S.notes.texts[key] = { version, text };
    notesKept();
    if (S.note && S.note.vault === vault && S.note.path === path && !(ED.key === key && (ED.dirty || ED.saving))) {
      Object.assign(S.note, { version, text });
      edFresh(S.note);
    }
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
    toast("Saved on this phone. It syncs when Burrow Bubble answers.");
  }
  loadNotes().then(draw, () => draw());
}

// --- Notes, as they change elsewhere ---------------------------------------------------------
// The server says when a vault changed, on a stream of its own that reaches a guest too. It says
// only which vault, so what changed is read from the server: the note open takes its new text in
// place, follows the note to a new name or folder, or says it was deleted, and the tree, Todos and
// Home are read again. The stream opening again, after the phone slept or the connection dropped,
// reads the same way, which is how a device that was away catches up.

const NL = { es: null, timer: 0, all: false, vaults: new Set(), busy: false };

function followNotes() {
  if (NL.es) NL.es.close();
  const es = (NL.es = new EventSource("/api/v1/notes/events"));
  es.onopen = () => notesChanged();
  es.onmessage = (m) => {
    try {
      notesChanged(JSON.parse(m.data).vault);
    } catch (e) {}
  };
  es.onerror = () => {
    if (es.readyState === EventSource.CLOSED) setTimeout(() => NL.es === es && S.me && followNotes(), 3000);
  };
}

// A vault changed, or with no vault any of them may have. A folder moved is many changes at
// once, so they're read together a moment later.
function notesChanged(vault) {
  if (vault == null) NL.all = true;
  else NL.vaults.add(vault);
  clearTimeout(NL.timer);
  NL.timer = setTimeout(notesCatchUp, 150);
}

async function notesCatchUp() {
  if (!S.me) return;
  if (NL.busy) return void (NL.timer = setTimeout(notesCatchUp, 150));
  const all = NL.all, vaults = NL.vaults;
  const hit = (key) => Boolean(key) && (all || vaults.has(key));
  NL.all = false;
  NL.vaults = new Set();
  NL.busy = true;
  try {
    if (S.note && hit(S.note.vault)) await noteCatchUp(S.note);
    if (S.tab === "notes" && (hit(S.vault) || !S.vault)) {
      await loadNotes();
      notesShow();
    }
    if (S.tab === "todos" && TD.data && !TD.busy && (TD.data.key === ALL ? all || vaults.size : hit(TD.data.key))) {
      await loadTodos();
      draw();
    }
    if (S.tab === "home" && HM.data) {
      await loadHome();
      draw();
    }
  } catch (e) {
    // Not reachable now: the stream opening again reads everything.
    if (e.status === 401) signedOut();
  } finally {
    NL.busy = false;
  }
}

// The note open, after its vault changed. What's typed and not yet sent is never replaced: it
// goes up on the version it was typed on, and the server merges it or it's kept as a conflict
// copy. Typing on a note deleted elsewhere saves it again, as an edit wins over a delete.
async function noteCatchUp(n) {
  // A save on its way gives the note a new version: wait for it, so its own change isn't read as another's.
  for (let i = 0; ED.saving && i < 50; i++) await new Promise((r) => setTimeout(r, 100));
  if (S.note !== n || (n.text == null && !n.gone)) return;
  const path = n.path, key = n.vault + "/" + path;
  const since = n.gone ? n.gone.version - 1 : ED.key === key ? ED.base : n.version;
  if (!since) return;
  const got = await api("GET", vaultUrl(n.vault) + "/changes?since=" + since);
  if (S.note !== n || n.path !== path) return;
  const f = got.files.find((x) => x.path === path);
  if (!f) return;
  if (!f.deleted) {
    // Put back after it was deleted, or changed.
    if (!n.gone) return edReload(false);
    delete n.gone;
    return openNote(n.vault, path);
  }
  if (n.gone) return;
  // Moved or renamed: the same text is at another place, put there as this one was deleted.
  const to = got.files.filter((x) => !x.deleted && x.hash === f.hash).sort((a, b) => Math.abs(a.version - f.version) - Math.abs(b.version - f.version))[0];
  if (to) return noteMoved(n, to);
  if (ED.key === key && ED.dirty) return;
  delete S.notes.texts[key];
  notesKept();
  n.gone = { version: f.version, by: f.device };
  n.text = null;
  if (ED.key === key) ED.key = "";
  draw();
}

// The note open is at a new place: it stays open, under its new name and folder.
async function noteMoved(n, to) {
  const from = n.path, old = n.vault + "/" + from, kept = S.notes.texts[old];
  const typing = ED.key === old && ED.dirty;
  let base = to.version;
  if (typing) {
    // What's typed goes to the note at its new place, on the version it was typed on. When that
    // isn't the text that moved, the server is left to merge the two from nothing in common.
    const res = await noteFetch("GET", fileUrl(n.vault, to.path));
    const text = res.ok ? await res.text() : null;
    if (S.note !== n || n.path !== from) return;
    base = kept && text === kept.text ? +res.headers.get("x-rivet-version") || 0 : 0;
  }
  delete S.notes.texts[old];
  S.notesWaiting = S.notesWaiting.filter((w) => !(w.vault === n.vault && w.path === from));
  remember(NOTES_WAITING, S.notesWaiting.length ? S.notesWaiting : null);
  Object.assign(n, { path: to.path, version: base });
  if (ED.key === old) Object.assign(ED, { key: n.vault + "/" + to.path, base });
  if ((recall(LAST_NOTE) || {}).path === from) remember(LAST_NOTE, { vault: n.vault, path: to.path });
  // The same note, so the page keeps its place when it's next drawn.
  if (app.dataset.view) app.dataset.view = (S.wide ? "w" : "n") + viewKey();
  edHead();
  if (typing) edSave();
  else await edReload(false);
}

// Shows the Notes tab's new lists. With a note open only the tree beside it and the note's
// header change, so the note isn't drawn again under the person reading or typing in it.
function notesShow() {
  if (S.tab !== "notes") return;
  if (!S.note || !S.vault || cfOpen() || !document.getElementById("ed-title")) return draw();
  edHead();
  const side = S.wide && app.querySelector(".pane.side");
  if (!side || FT.drag) return;
  const list = side.querySelector("#notes");
  const at = list ? list.scrollTop : 0;
  // A search being typed, or the vaults' menu, keeps its place: only the rows change.
  if (list && (S.vaultMenu || side.contains(document.activeElement))) {
    const query = S.noteQuery.trim();
    list.innerHTML = (query ? "" : todosEntry()) + (query ? noteRows(S.found || []) : notesTree());
  } else side.innerHTML = noteList();
  const now = side.querySelector("#notes");
  if (now) now.scrollTop = at;
}

// A computer adds vaults; a phone and a guest only use them.
const makesVaults = () => S.me.device.scope === "full" && !guest();

// What Notes shows with no vault to open: a spinner until the vaults are read, then how to get
// the first one.
function noVaults() {
  const vaults = S.notes.vaults;
  let h = bar("Notes") + offlineBanner() + '<div class="scroll" id="notes">';
  if (!vaults) return h + '<div class="empty"><div class="spin"></div></div></div>';
  return h + '<div class="empty"><div class="big-ic">' + I("note") + '</div><div class="ttl">No vaults yet</div><p class="muted">' + (guest() ? "Vaults people share with you show here." : "Turn on Sync with Burrow Bubble for a vault in Rivet Notes\' Preferences on a computer" + (makesVaults() ? ", or make one here." : ".")) + "</p>" + (makesVaults() ? '<button class="btn accent" data-act="vault-new">' + I("plus") + "New Vault</button>" : "") + "</div></div>";
}

// The vault picker in the notes column's header: the open vault's name, which opens a menu of the
// vaults to switch to, those shared with this person under their own heading, and New Vault on a
// computer.
function vaultPicker() {
  const v = vaultOf(S.vault);
  const list = S.notes.lists[S.vault];
  const count = list ? (list.length === 1 ? "1 note" : list.length + " notes") : "";
  const from = v && v.share ? "from " + v.by + (v.read_only ? ", to read" : "") : v && v.ai === false ? "Hidden from AI" : "";
  let h = '<div class="vpick"><button class="vpick-btn" data-act="vault-menu" aria-haspopup="menu" aria-expanded="' + Boolean(S.vaultMenu) + '" title="Switch vaults"><span class="titles"><span class="vname"><span class="ell">' + esc(v ? v.name : "Notes") + "</span>" + I("down", "sm") + '</span><span class="muted ell">' + esc([count, from].filter(Boolean).join(" · ")) + "</span></span></button>";
  if (!S.vaultMenu) return h + "</div>";
  const vaults = S.notes.vaults || [];
  const row = (x) => '<button class="vrow" role="menuitemradio" aria-checked="' + (keyOf(x) === S.vault) + '" data-act="vault" data-vault="' + esc(keyOf(x)) + '">' + I(x.share ? "share" : "folder", "sm") + '<span class="ell grow">' + esc(x.name) + (x.share ? '<span class="sub"> from ' + esc(x.by) + "</span>" : x.ai === false ? '<span class="sub"> · Hidden from AI</span>' : "") + '</span><span class="sub tnum">' + x.notes + "</span></button>";
  const mine = vaults.filter((x) => !x.share), theirs = vaults.filter((x) => x.share);
  h += '<div class="vmenu" role="menu" aria-label="Vaults">' + mine.map(row).join("");
  if (theirs.length) h += '<div class="vmenu-hd">Shared with me</div>' + theirs.map(row).join("");
  if (makesVaults()) h += '<div class="vmenu-sep"></div><button class="vrow" role="menuitem" data-act="vault-new">' + I("plus", "sm") + '<span class="grow">New Vault…</span></button>';
  return h + "</div></div>";
}

// Makes a vault on the server. Rivet Notes on a computer syncs with it once a vault of the same
// name there has Sync with Burrow Bubble on.
async function newVault() {
  const name = await askText("New vault", "Name", "", "Make Vault", "To have it on a computer too, turn on Sync with Burrow Bubble for a vault of the same name in Rivet Notes.");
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
    h += '<button class="nrow" data-act="note" data-path="' + esc(n.path) + '" aria-current="' + Boolean(open) + '">' + I("note", "sm") + '<span class="nbody"><span class="nline"><span class="ttl ell">' + esc(n.title) + "</span>" + (n.open_tasks ? '<span class="ntasks" title="' + (n.open_tasks === 1 ? "1 open todo" : n.open_tasks + " open todos") + '">' + I("check", "sm") + n.open_tasks + "</span>" : "") + lkChip(n) + cfMark(n.path) + '</span><span class="sub ell">' + (tags ? '<span class="ntag">' + esc(tags) + "</span> " : "") + esc(cfSub(n.path) || line) + "</span></span></button>";
  }
  return h + '</div><div class="gap"></div>';
}

function noteList() {
  const add = readOnly(S.vault) ? '<span class="chip">To read</span>' : (ftMayChange() ? '<button class="btn ghost icon tall" data-act="ft-new-folder" aria-label="New Folder" title="New Folder">' + I("folder-new") + "</button>" : "") + '<button class="btn ghost icon tall" data-act="note-new" aria-label="New Note" title="New Note">' + I("plus") + "</button>";
  const list = S.notes.lists[S.vault];
  const waiting = S.notesWaiting.length ? '<div class="banner info" role="status">' + I("info") + '<div class="grow">' + (S.notesWaiting.length === 1 ? "1 note waits" : S.notesWaiting.length + " notes wait") + " for Burrow Bubble, and syncs when it answers.</div></div>" : "";
  const query = S.noteQuery.trim();
  const rows = query ? (S.found ? noteRows(S.found) : '<div class="empty"><div class="spin"></div></div>') : notesTree();
  const top = !query && (S.wide || !FT.shown);
  return (
    '<header class="top">' + vaultPicker() + add + "</header>" +
    offlineBanner() + waiting +
    '<div class="search">' + searchBox("note-q", "Search notes", S.noteQuery) + "</div>" +
    (query || S.wide ? "" : ftTrail()) + ftHere() + cfLine() +
    '<div class="scroll" id="notes">' + (top ? todosEntry() : "") + rows + "</div>"
  );
}

function noteTitle(n) {
  const fm = /^---\r?\n[\s\S]*?^title:\s*(.+)$/m.exec(n.text || "");
  return fm ? fm[1].trim().replace(/^["']|["']$/g, "") : n.path.split("/").pop().replace(/\.md$/, "");
}

function bookmarks() {
  const n = markGroups().reduce((t, x) => t + x.g.links.length, 0);
  const add = !canAddMark() ? "" : '<button class="btn ghost icon tall" data-act="mark-new" aria-label="Add a Bookmark">' + I("plus") + "</button>";
  const waiting = S.waiting.length ? '<div class="banner info" role="status">' + I("info") + '<div class="grow">' + (S.waiting.length === 1 ? "1 change waits" : S.waiting.length + " changes wait") + " for Burrow Bubble, and syncs when it answers.</div></div>" : "";
  return (
    bar("Bookmarks", S.marks ? n + (n === 1 ? " link" : " links") : "", add) +
    offlineBanner() +
    waiting +
    '<div class="search">' + searchBox("mark-q", "Search bookmarks", S.markQuery) + "</div>" +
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
    const from = share ? "Shared by " + share.by + (share.access === "edit" ? "" : ", read only") : g.ai === false ? "Hidden from AI" : "";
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
  // A shared room's board and memory, when its share shows them, open in place of the chat.
  const pane = shared && shared[S.pane[key]] ? S.pane[key] : "";
  const panes = shared ? [["board", "board", "Board"], ["memory", "brain", "Memory"]].filter((p) => shared[p[0]]) : [];
  const tabs = panes.map(([id, icon, label]) => '<button class="btn ghost icon" data-act="pane" data-pane="' + id + '" title="' + label + '" aria-label="' + label + '" aria-pressed="' + (pane === id) + '">' + I(icon) + "</button>").join("");
  // The Rivet's face and name open its details, and a room's name its settings, as the buttons at the right do.
  const details = r && !r.archived;
  const settings = room && computer();
  const tools = tabs + (settings ? '<button class="btn ghost icon" data-act="rv-room-settings" title="Room Settings" aria-label="Room Settings">' + I("cog") + "</button>" : "") + (details ? detailsButton() : "");
  let who = (r ? face(r, true) : "") + '<h1 class="titles"><span class="ell">' + esc(title) + "</span>" + (sub ? '<span class="muted ell">' + esc(sub) + "</span>" : "") + "</h1>";
  if (details) who = '<button class="rv-who" data-act="rv-sheet" title="Show the details" aria-haspopup="dialog">' + who + "</button>";
  else if (settings) who = '<button class="rv-who" data-act="rv-room-settings" title="Room Settings" aria-haspopup="dialog">' + who + "</button>";
  let h = '<header class="top rv-phone-top"><button class="btn ghost icon back" data-act="back" aria-label="Back">' + I("back") + "</button>" + who + tools + "</header>" + offlineBanner();
  if (pane) return h + '<div class="scroll" id="board">' + (pane === "board" ? sharedBoard(shared) : sharedMemory(shared)) + "</div>";
  h += '<div class="scroll" id="chat"><div class="conv"' + mineColor(r) + ">";
  if (!c) h += '<div class="empty"><div class="spin"></div></div>';
  else {
    if (c.from > 0) h += '<div class="day">Earlier messages are in Riveting on a computer.</div>';
    const idx = Object.keys(c.lines).map(Number).sort((a, b) => a - b);
    if (!idx.length) h += '<div class="empty"><div class="ttl">No messages yet</div><p class="muted">' + (r ? "Say hello to " + esc(r.name) + "." : "Write to the room to start.") + "</p></div>";
    for (const i of idx) h += bdLine(key, i, lineHtml(key, i, c.lines[i]));
  }
  const ask = r && askFor(r);
  if (ask) h += askCard(r, ask);
  h += rtProposalsIn(key);
  h += offersIn(key).map(offerCard).join("");
  h += changesIn(key).map(changeCard).join("");
  h += "</div></div>";
  return h + composer(key, side, working, r);
}

// A Rivet asking before it changes something through an integration, answered from any device.
const integrationAsk = (a) => ({ kind: "integration", id: a.id, once: a.once, detail: a.detail, tile: a.tile, sentence: nameOf(a.rivet) + " wants to use " + a.integration + ": " + a.tool });

function integrationCard(ask) {
  const b = (answer, label, cls) => '<button class="btn small ' + cls + '" data-act="int-answer" data-id="' + esc(ask.id) + '" data-answer="' + answer + '">' + label + "</button>";
  const buttons = b("allow", "Allow", "accent") + (ask.once ? "" : b("always", "Allow for This Chat", "")) + b("deny", "Don't Allow", "");
  return '<div class="card pad rv-ask" role="status"><div class="row"><span class="chip warn">' + I("lock", "sm") + 'Allow a change?</span></div><div class="row int-who">' + intTileHtml(ask.tile) + "<p>" + esc(ask.sentence) + "</p></div>" + (ask.detail ? '<p class="muted small"><code>' + esc(ask.detail) + "</code></p>" : "") + '<div class="row int-acts">' + buttons + "</div></div>";
}

// A Rivet suggesting a new Rivet. Only Make Rivet, here or on any other device, makes it.
function offerCard(o) {
  const from = nameOf(o.from);
  const b = (make, label, cls) => '<button class="btn small ' + cls + '" data-act="offer" data-id="' + esc(o.id) + '" data-make="' + make + '">' + label + "</button>";
  return (
    '<div class="card pad rv-ask" role="status"><div class="row"><span class="chip">' + I("people", "sm") + "Make a new Rivet?</span></div>" +
    "<p><strong>" + esc(from + " suggests " + o.name + ", " + o.title) + "</strong></p>" +
    (o.why ? "<p><em>“" + esc(o.why) + "”</em></p>" : "") +
    (o.soul ? '<p class="small">Soul: ' + esc(o.soul) + "</p>" : "") +
    '<p class="muted small">' + (o.model ? "Answers with " + esc(o.model) + "." : "Answers with the default model.") + "</p>" +
    (o.first ? '<p class="muted small">Once it\'s made, ' + esc(from) + " asks it: “" + esc(o.first) + "”</p>" : "") +
    '<div class="row int-acts">' + b(true, "Make Rivet", "accent") + b(false, "No Thanks", "") + "</div></div>"
  );
}

// A Rivet as it is, or as a change would make it: its face, name and title. A new picture is the
// one kept with the card until it's applied.
function lookHtml(c, look, label) {
  const parts = ["name", "title"].filter((k) => c.before[k] !== c.after[k]);
  const newPic = look === c.after && look.face.picture && look.face.picture !== c.before.face.picture;
  const pic = /^[0-9a-f]{16}$/.test(look.face.picture || "") ? (newPic ? "/api/v1/riveting/changes/" + encodeURIComponent(c.id) + "/face" : "/api/v1/riveting/rivets/" + encodeURIComponent(c.rivet) + "/face") + "?v=" + look.face.picture : "";
  const color = /^#[0-9a-f]{6}$/i.test(look.face.color || "") ? look.face.color.slice(1).toLowerCase() : "e9dee5";
  const img = pic ? '<span class="face pic"><img src="' + pic + '" alt=""></span>' : '<span class="face bot"><img src="bots/' + color + '.svg" alt=""></span>';
  const hl = (k) => (look === c.after && parts.includes(k) ? " on" : "");
  return '<div class="ch-look" role="group" aria-label="' + label + ": " + esc(look.name) + ", " + esc(look.title) + '">' + img + '<div class="ch-words"><span class="muted small">' + label + '</span><span class="ch-name' + hl("name") + '">' + esc(look.name) + '</span><span class="ch-title' + hl("title") + '">' + esc(look.title) + "</span></div></div>";
}

// A Rivet asking to change a Rivet's name, title or face. Only Apply Change, here or on any
// other device, makes it.
function changeCard(c) {
  const b = (apply, label, cls) => '<button class="btn small ' + cls + '" data-act="change" data-id="' + esc(c.id) + '" data-apply="' + apply + '">' + label + "</button>";
  return (
    '<div class="card pad rv-ask" role="status"><div class="row"><span class="chip">' + I("edit", "sm") + "Change " + esc(c.before.name) + "?</span></div>" +
    "<p><strong>" + esc(nameOf(c.from) + " wants to " + c.asks) + "</strong></p>" +
    (c.why ? "<p><em>“" + esc(c.why) + "”</em></p>" : "") +
    '<div class="ch-pair">' + lookHtml(c, c.before, "Now") + '<span class="ch-arrow" aria-hidden="true">→</span>' + lookHtml(c, c.after, "After") + "</div>" +
    '<div class="row int-acts">' + b(true, "Apply Change", "accent") + b(false, "No Thanks", "") + "</div></div>"
  );
}

// A conversation's own line saying a Rivet's change was made, with Undo while it can be undone.
function changeNote(i, l) {
  const c = changeOf(l.change);
  const undone = c && c.state === "undone";
  const undo = c && c.state === "applied" ? '<button class="btn ghost" data-act="change-undo" data-id="' + esc(c.id) + '">Undo</button>' : "";
  return '<div class="note' + (undone ? " undone" : "") + '">' + I("info", "sm") + esc(l.text) + undo + "</div>";
}

function askCard(r, ask) {
  if (ask.kind === "integration") return integrationCard(ask);
  const words = ask.kind === "token" ? "Answer it in Riveting on a paired computer. A phone can't give providers keys." : "Fix it in Riveting on a paired computer.";
  return '<div class="card pad waits" role="status"><div class="row"><span class="chip warn">' + I("lock", "sm") + 'Needs you</span><span class="grow"></span><button class="btn ghost small" data-act="dismiss" data-rivet="' + esc(r.id) + '">Dismiss</button></div><p>' + esc(ask.sentence) + '</p><p class="muted small">' + words + "</p></div>";
}

function lineHtml(key, i, l) {
  const me = mine(l, key);
  if (l.state === "note" && l.run) return rtRunLine(i, l);
  if (l.aside) {
    const open = S.aside[key + ":" + i];
    return '<div class="aside"><button data-act="aside" data-conv="' + esc(l.aside.conv) + '">' + I("people", "sm") + esc(l.text || l.speaker + " talked to another Rivet") + I("down", "sm") + "</button>" + (open ? '<div class="inner">' + esc(l.text) + "</div>" : "") + "</div>";
  }
  if (l.state === "note" && l.change) return changeNote(i, l);
  if (l.state === "note") {
    const noted = l.noted;
    return '<div class="note' + (noted && noted.undone ? " undone" : "") + '">' + I("info", "sm") + esc(l.text) + "</div>";
  }
  let body;
  if (l.state === "working" && !l.text) body = '<span class="working"><span class="dots"><i></i><i></i><i></i></span></span>';
  else body = rich(l.text) + (l.state === "working" ? '<span class="caret"></span>' : "");
  if (l.state === "failed" && !l.text) body = '<p class="muted">This reply didn\'t finish.</p>';
  const reacts = (l.reactions || []).length ? '<div class="reacts">' + l.reactions.map((x) => "<span>" + esc(x.emoji || x) + "</span>").join("") + "</div>" : "";
  const files = filesHtml(key, l.files, l.sizes);
  if (me) return '<div class="ln me' + (l.state === "failed" ? " failed" : "") + '"><div class="body">' + (l.text || l.state !== "said" ? '<div class="bub">' + body + "</div>" : "") + files + reacts + '<span class="muted small">' + when(l.at) + "</span></div></div>";
  const r = speaker(key, l.speaker);
  return '<div class="ln them' + (l.state === "failed" ? " failed" : "") + '">' + face(r, true) + '<div class="body"><div class="who">' + esc(l.speaker) + '<span class="muted">' + when(l.at) + '</span></div><div class="bub">' + body + "</div>" + files + reacts + "</div></div>";
}

// --- Attachments ---------------------------------------------------------------------------

const PICTURE = /\.(png|jpe?g|gif|webp)$/i;
const attachmentUrl = (key, name) => convPath(key) + "/files/" + encodeURIComponent(name);

// Whether files can go with a message here: a chat or room of the person's own, or a room
// shared with them to talk in.
const takesFiles = (key) => !sharedRoom(key) || sharedRoom(key).access === "edit";

// A file's size as Riveting's window writes it: "240 KB".
function fileSize(bytes) {
  if (bytes === 1) return "1 byte";
  if (bytes < 1024) return bytes + " bytes";
  if (bytes < 1024 * 1024) return Math.ceil(bytes / 1024) + " KB";
  return (bytes / (1024 * 1024)).toFixed(1) + " MB";
}

// A line's attachments: each picture shown, opening full size, and any other file as a chip
// that downloads it, with its size beside its name when the server gave one.
function filesHtml(key, files, sizes) {
  if (!files || !files.length) return "";
  return '<div class="att">' + files.map((f, n) => {
    const name = String(f).split("/").pop();
    const url = attachmentUrl(key, name);
    if (PICTURE.test(name)) return '<a class="att-pic" href="' + url + '" target="_blank" rel="noopener" title="' + esc(name) + '"><img src="' + url + '" alt="' + esc(name) + '" loading="lazy"></a>';
    const size = sizes && Number.isFinite(sizes[n]) ? '<span class="muted att-size">' + fileSize(sizes[n]) + "</span>" : "";
    return '<a class="chip att-file" href="' + url + '" download="' + esc(name) + '" title="Download ' + esc(name) + '">' + I("clip", "sm") + '<span class="ell">' + esc(name) + "</span>" + size + "</a>";
  }).join("") + "</div>";
}

// Files the person picked, pasted or dropped, waiting under the message field. One over the
// server's limit is turned away here, with the limit.
function addFiles(list) {
  const key = S.conv;
  if (!key || !list || !list.length || !takesFiles(key)) return;
  const max = (sharedRoom(key) ? S.sharedMax : S.ov && S.ov.attachment_max) || 0;
  const q = (S.attach[key] = S.attach[key] || []);
  for (const file of list) {
    const name = file.name || "Pasted picture.png";
    if (max && file.size > max) {
      toast(name + " is over the " + Math.round(max / 1e6) + " MB Burrow Bubble takes. Send a smaller file.");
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
  if (!S.online) return '<div class="composer"><div class="off">' + I("off", "sm") + "Sending is off while Burrow Bubble isn't reachable.</div>" + (working ? "" : "") + "</div>";
  const draft = S.drafts[key] || "";
  const ready = draft.trim() || (S.attach[key] || []).length;
  const button = working && !ready && !shared
    ? '<button class="btn tall icon danger" data-act="stop" aria-label="Stop">' + I("stop") + "</button>"
    : '<button class="btn tall icon accent" data-act="send" aria-label="Send"' + (ready && !S.sending ? "" : " disabled") + ">" + I("send") + "</button>";
  const attach = !takesFiles(key) ? "" : '<label class="btn tall icon ghost att-add" title="Attach files" aria-label="Attach files">' + I("clip") + '<input type="file" id="attach-input" multiple hidden></label>';
  // Attach and the model in a row above, and the field under them, across the bottom edge to edge.
  const tools = attach + mpBar(r);
  return '<div class="composer cm">' + queueHtml(key) + (tools ? '<div class="cm-tools">' + tools + "</div>" : "") + '<div class="cm-field"><textarea class="input" id="say" rows="1" placeholder="' + (r ? "Message " + esc(r.name) : "Message the room") + '" aria-label="Message">' + esc(draft) + "</textarea>" + button + "</div></div>";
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
  // late: whether late cards notify this device, from a server that can tell; undefined before.
  S.push = { key: p.key, late: p.late, state: Notification.permission === "denied" ? "blocked" : p.on && sub ? "on" : "off" };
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

// Turns this device's notifications about late cards on or off.
async function setLate(on) {
  S.push.busy = true;
  showPage();
  try {
    await api("PATCH", "/api/v1/push", { late: on });
    S.push.late = on;
  } catch (e) {
    toast(e.message || "Late cards couldn't be turned " + (on ? "on" : "off") + " on this device.");
  }
  S.push.busy = false;
  showPage();
}

function pushRow() {
  const p = S.push;
  const row = (sub, button) => '<div class="setrow"><div class="grow"><div class="ttl">Notifications</div><div class="sub">' + sub + "</div></div>" + (button || "") + "</div>";
  if (!p) return row('<span class="spin"></span>');
  if (p.state === "unsupported") return row(S.me.device.scope === "phone" ? "Add this app to your home screen to turn on notifications." : "This browser can't show notifications from Burrow Bubble.");
  if (p.state === "blocked") return row("Notifications are blocked here. Allow them in your browser's or phone's settings.");
  const attrs = (p.busy || !S.online ? " disabled" : "") + (p.busy ? ' aria-busy="true"' : "");
  // A server from before late cards were told about has no switch for them, so none is drawn.
  const late = typeof p.late !== "boolean" ? "" : '<div class="setrow"><div class="grow"><div class="ttl">Late cards</div><div class="sub">When a card on the board passes its due date.</div></div><button type="button" class="switch" role="switch" data-act="push-late" aria-checked="' + p.late + '" aria-label="Late cards"' + attrs + "><span></span></button></div>";
  if (p.state === "on") return row("When a Rivet answers or needs you.", '<button class="btn" data-act="push-off"' + attrs + ">Turn Off</button>") + late;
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
  if (S.conv !== key) history.pushState({ conv: key }, ""), (RV.sheet = false);
  S.conv = key;
  hmSee(key);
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
        res = await fetch(convPath(key) + "/files?name=" + encodeURIComponent(a.name), { method: "POST", credentials: "same-origin", headers: { "Content-Type": "application/octet-stream" }, body: a.file });
      } catch (e) {
        throw new Failed(0, "Burrow Bubble isn't reachable, so " + a.name + " wasn't sent. Try again.");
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

// Shows an app, or Preferences, and reads what it shows again.
async function openTab(id) {
  if (S.tab === "home" && id !== "home") hmLeft();
  S.tab = id;
  if (S.tab === "prefs" && S.wide && !S.page) S.page = firstPage();
  draw();
  if (S.tab === "board") await loadBoard().then(draw, (err) => toast(err.message));
  if (S.tab === "routines") await rtChanged();
  if (S.tab === "rivets" && S.wide && S.conv) await loadConv(S.conv).then(draw, () => {});
  if (S.tab === "calendar") await loadCalView().then(draw, (err) => toast(err.message));
  if (S.tab === "contacts") await loadContacts().then(draw, (err) => (err.status === 0 && S.contacts ? draw() : toast(err.message)));
  if (S.tab === "bookmarks") await syncMarks().then(draw, (err) => (err.status === 0 && S.marks ? draw() : toast(err.message)));
  if (S.tab === "notes") await loadNotes().then(draw, (err) => (err.status === 0 && S.notes.vaults ? draw() : toast(err.message)));
  if (S.tab === "todos") await loadTodos().then(draw, (err) => (err.status === 0 && TD.data ? draw() : toast(err.message)));
  if (S.tab === "home") await loadHome().then(draw, (err) => (err.status === 0 && HM.data ? draw() : toast(err.message)));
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
  if (act.startsWith("td-") || act.startsWith("tf-")) return tdClick(act, el);
  if (act.startsWith("ft-")) return ftClick(act, el);
  if (act.startsWith("cf-")) return cfClick(act, el);
  if (act.startsWith("ct-")) return ctClick(act, el);
  if (act.startsWith("mp-")) return mpClick(act, el);
  if (act.startsWith("rt-")) return rtClick(act, el);
  if (act.startsWith("hm-")) return hmClick(act, el);
  if (act.startsWith("bd-")) return bdClick(act, el);
  if (act === "menu") return openDrawer();
  if (act === "open") return (S.cardLine = null), openConv(el.dataset.conv);
  if (act === "back") return history.back();
  if (act === "pane") {
    const what = el.dataset.pane;
    S.pane[S.conv] = S.pane[S.conv] === what ? "" : what;
    draw();
    if (S.pane[S.conv]) await loadExtra(S.conv, what).then(draw, (err) => toast(err.message));
    return;
  }
  if (act === "tab") {
    if (S.tab === el.dataset.tab && S.tab === "prefs" && !S.wide && S.page) S.page = null;
    return openTab(el.dataset.tab);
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
    S.noteFrom = null;
    // With a mouse the note opens ready to type in. With touch that would raise the keyboard over a
    // note someone may only want to read, so the pencil or a tap in the text starts it.
    return openNote(S.vault, el.dataset.path).then(() => !edTouch() && !ED.focused && S.note && S.note.path === el.dataset.path && edWrite());
  }
  if (act === "vault-new") return newVault();
  if (act === "push-on" || act === "push-off") return setPush(act === "push-on");
  if (act === "push-late") return setLate(!S.push.late);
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
    edFlush();
    S.note = null;
    const from = S.noteFrom;
    S.noteFrom = null;
    if (from === "todos") return openTab("todos");
    draw();
    return loadNotes().then(draw, () => draw());
  }
  if (act === "note-new") return newNote();
  if (act === "note-share") return lkOpen();
  if (act.startsWith("cal-") && act !== "cal-add" && act !== "cal-own" && act !== "cal-save" && act !== "cal-sign" && act !== "cal-ask-remove" && act !== "cal-keep" && act !== "cal-remove") {
    const handled = calClick(act, el);
    if (handled !== false) return;
  }
  if (act === "cal-add") {
    S.calAdd = !S.calAdd;
    S.calOwn = false;
    return draw();
  }
  if (act === "cal-own") {
    S.calOwn = !S.calOwn;
    S.calAdd = false;
    return draw();
  }
  if (act === "cal-save") return el.closest('[data-cal="edit"]') ? calSave() : saveCalAccount();
  if (act === "cal-sign") return startCalSignIn();
  if (act === "cal-ask-remove") {
    S.calRemove = el.dataset.id;
    return draw();
  }
  if (act === "cal-keep") {
    S.calRemove = null;
    return draw();
  }
  if (act === "cal-remove") return removeCalAccount(el.dataset.id);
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
  if (act === "offer") {
    const id = el.dataset.id;
    el.setAttribute("aria-busy", "true");
    api("POST", "/api/v1/riveting/offers/" + encodeURIComponent(id), { make: el.dataset.make === "true" })
      .then(() => S.ov && (S.ov.offers = (S.ov.offers || []).filter((o) => o.id !== id)))
      .catch((e) => (e.status === 404 ? S.ov && (S.ov.offers = (S.ov.offers || []).filter((o) => o.id !== id)) : toast(e.message || "The suggestion wasn't answered. Try again.")))
      .finally(() => {
        el.removeAttribute("aria-busy");
        draw();
      });
    return;
  }
  if (act === "change" || act === "change-undo") {
    const id = el.dataset.id;
    el.setAttribute("aria-busy", "true");
    const path = "/api/v1/riveting/changes/" + encodeURIComponent(id) + (act === "change-undo" ? "/undo" : "");
    api("POST", path, act === "change" ? { apply: el.dataset.apply === "true" } : undefined)
      .catch((e) => toast(e.message))
      .finally(draw);
    return;
  }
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
  if (e.target.id === "card-form") return e.preventDefault(), addCard();
  if (e.target.id !== "mark-form" && e.target.id !== "ct-form") return;
  e.preventDefault();
  if (e.target.id === "ct-form") ctSave();
  else saveMark();
});

app.addEventListener("input", (e) => {
  if (e.target.id === "note-q") {
    S.noteQuery = e.target.value;
    S.found = null;
    clearTimeout(S.noteTimer);
    S.noteTimer = setTimeout(() => loadNotes().then(() => ($("#notes") ? ($("#notes").innerHTML = S.noteQuery.trim() ? noteRows(S.found || []) : noteRows(S.notes.lists[S.vault] || [])) : null), (err) => toast(err.message)), 250);
    return;
  }
  if (e.target.id === "ct-q") {
    CT.query = e.target.value;
    $("#contacts").innerHTML = ctRows();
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
  closeDrawer();
  if (S.wide && S.tab === "prefs" && !S.page) S.page = firstPage();
  draw();
});
window.addEventListener("online", () => S.me && refresh());
document.addEventListener("visibilitychange", looking);
// Back in front after a while behind: the stream may have gone quiet without ending.
document.addEventListener("visibilitychange", () => !document.hidden && S.me && NL.es && notesChanged());
setInterval(() => document.visibilityState === "visible" && S.conv && looking(), 60000);
if ("serviceWorker" in navigator)
  navigator.serviceWorker.addEventListener("message", (e) => {
    if (!e.data || !S.me) return;
    if (e.data.open) openConv(e.data.open);
    if (typeof e.data.card === "string" && !guest()) bdShow(e.data.card);
  });
// A card turns late as the clock passes its due time, with no event: the Board tab's count is
// checked each minute.
setInterval(() => {
  const n = bdLateCount();
  if (n !== BD.late) (BD.late = n), draw();
}, 60000);
window.addEventListener("offline", () => setOnline(false));
// Back on the phone, or the back button, leaves a chat for the one before it or the list.
window.addEventListener("popstate", (e) => {
  const key = (e.state && e.state.conv) || null;
  const sheet = !!(e.state && e.state.details);
  // Back from a phone's Memory screen leaves it, for the chat it was opened from or the list.
  const left = !S.wide && S.tab === "memory" && !(e.state && e.state.memory);
  if (left) S.tab = "rivets";
  if (key === S.conv && sheet === RV.sheet && !left) return;
  RV.sheet = sheet;
  if (key === S.conv) return draw();
  S.conv = key;
  looking();
  draw();
  if (key) loadConv(key).then(draw, (err) => toast(err.message));
});
// Light and dark on a schedule turn at their times, checked each minute.
setInterval(() => {
  const was = document.documentElement.dataset.theme;
  RivetLook.apply();
  if (document.documentElement.dataset.theme !== was) draw();
}, 60000);
// Light or dark left to the device follows it as it changes.
matchMedia("(prefers-color-scheme: light)").addEventListener("change", () => {
  const was = document.documentElement.dataset.theme;
  RivetLook.apply();
  if (document.documentElement.dataset.theme !== was) draw();
});

boot();
