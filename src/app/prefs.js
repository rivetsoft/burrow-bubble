"use strict";
// Preferences, behind the cog: the look and devices, then your data (the apps that show, app
// passwords, the start page and shares), then AI (providers, integrations and AI access), then the
// server (people, activity and about). Each page draws itself into #page from the same /api/v1
// routes, and draws itself again after each change, from P.
// The rest of the app redraws around it and leaves it as it is.

// What the open page is in the middle of: a form open, something made and shown once, a
// question asked before a button acts, a row being changed, and the last error.
let P = { form: "", made: null, sure: "", edit: "", error: "", pairing: null, fresh: "", auditAll: false };

// The pages, in the sidebar's sections, each with words a search finds it by besides its name.
// A page someone can't use isn't listed, and a section left with none gets no heading.
const SECTIONS = [["you", "You"], ["data", "Your data"], ["ai", "AI"], ["server", "Server"]];

function pages() {
  const g = guest(), full = S.me.device.scope === "full", owner = full && S.me.person.role === "owner";
  return [
    ["look", "Look", "palette", true, "you", "theme dark light colors palette accent wallpaper retro modern style"],
    ["devices", "Devices", "computer", true, "you", "pair phone computer browser code sign out forget"],
    ["shellprofiles", "Shell profiles", "archive", !g, "you", "rivet shell profile backup setup panels dock widgets wallpaper restore"],
    ["apps", "Apps", "grid", !g, "data", "sync notes calendar bookmarks todos rivets show hide"],
    ["todos", "Todos", "check", !g, "data", "default vault folder new todos tasks checkbox"],
    ["dav", "Calendars and contacts", "cal", !g || S.lent.includes("calendar") || S.lent.includes("contacts"), "data", "caldav carddav app password davx5 thunderbird sync"],
    ["start", "Start page", "globe", !g, "data", "bookmarks home page browser link"],
    ["shares", "Shares", "share", true, "data", "share vault room calendar address book bookmark group teammate guest"],
    ["providers", "Providers", "spark", full && !g, "ai", "claude codex grok opencode openrouter key models install sign in"],
    ["integrations", "Integrations", "link", !g, "ai", "tools mcp 1password composio activepieces keys"],
    ["agents", "AI access", "key", !g, "ai", "agents mcp token chatgpt claude rivets read notes calendar bookmarks"],
    ["people", "People", "people", true, "server", "teammates invite guests owner admin storage limits"],
    ["computers", "Computers", "computer", owner, "server", "rivets boat podman key service recommended keep alive where run"],
    ["activity", "Activity", "clock", true, "server", "audit log history"],
    ["about", "About", "info", true, "server", "version server"],
  ].filter((p) => p[3]);
}

// The page Preferences opens on in a wide window: Apps, or Devices for a guest.
const firstPage = () => (pages().some((p) => p[0] === "apps") ? "apps" : "devices");

// A page the search finds: every word typed starts a word of its name or its other words.
function pageFound(p, q) {
  const words = (p[1] + " " + p[5]).toLowerCase().split(/\s+/);
  return q.toLowerCase().split(/\s+/).filter(Boolean).every((t) => words.some((w) => w.startsWith(t)));
}

// The sidebar: the search, then each section's heading and its pages; what the search doesn't
// find is hidden rather than left out, so typing never redraws the field.
function prefsNav(list) {
  const q = S.prefsQuery || "";
  const item = (p) => '<button class="item" data-act="page" data-page="' + p[0] + '" aria-current="' + (S.wide && S.page === p[0]) + '"' + (pageFound(p, q) ? "" : " hidden") + ">" + I(p[2]) + '<span class="grow ttl">' + p[1] + "</span></button>";
  const sections = SECTIONS.map(([id, label]) => {
    const mine = list.filter((p) => p[4] === id);
    if (!mine.length) return "";
    return '<div class="pnav-sec" data-sec="' + id + '"' + (mine.some((p) => pageFound(p, q)) ? "" : " hidden") + '><div class="pnav-hd" role="heading" aria-level="2">' + label + "</div>" + mine.map(item).join("") + "</div>";
  }).join("");
  const none = '<p class="pnav-none muted small"' + (list.some((p) => pageFound(p, q)) ? " hidden" : "") + ">No page matches that.</p>";
  return '<div class="pnav-find">' + searchBox("pnav-find", "Search Preferences", q) + '</div><nav class="pnav">' + sections + none + "</nav>";
}

// Typing in the search shows only the pages it finds; Enter opens the first, Escape clears it.
function filterPages(q) {
  S.prefsQuery = q;
  const list = pages();
  for (const el of document.querySelectorAll(".pnav [data-page]")) el.hidden = !pageFound(list.find((p) => p[0] === el.dataset.page), q);
  for (const sec of document.querySelectorAll(".pnav-sec")) sec.hidden = !sec.querySelector("[data-page]:not([hidden])");
  const none = document.querySelector(".pnav-none");
  if (none) none.hidden = list.some((p) => pageFound(p, q));
}

document.addEventListener("input", (e) => e.target.id === "pnav-find" && filterPages(e.target.value));
document.addEventListener("keydown", (e) => {
  if (e.target.id !== "pnav-find") return;
  if (e.key === "Escape" && e.target.value) {
    e.target.value = "";
    filterPages("");
  } else if (e.key === "Enter") {
    const first = document.querySelector(".pnav [data-page]:not([hidden])");
    if (first) openPage(first.dataset.page);
  }
});

function prefsScreen() {
  const list = pages();
  const nav = prefsNav(list);
  const page = list.find((p) => p[0] === S.page);
  const body = '<div class="scroll" id="prefs"><div id="page" class="prefs"></div><div class="gap"></div></div>';
  if (S.wide) return '<div class="split"><aside class="pane side">' + bar("Preferences", S.me.person.name) + '<div class="scroll" id="prefs-nav"><div class="gap-s"></div>' + nav + '</div></aside><section class="pane">' + bar(page ? page[1] : "") + offlineBanner() + body + "</section></div>";
  if (!page) return bar("Preferences", S.me.person.name + " · " + location.host) + offlineBanner() + '<div class="scroll" id="prefs-nav"><div class="gap-s"></div>' + nav + '<div class="gap"></div></div>';
  return bar(page[1]).replace('<header class="top">', '<header class="top"><button class="btn ghost icon tall back" data-act="pages" aria-label="Preferences">' + I("back") + "</button>") + offlineBanner() + body;
}

// Leaves the open page: its pairing code stops, and what it was in the middle of is dropped.
function leavePage() {
  stopPairing();
  CP.view = "";
  P = { form: "", made: null, sure: "", edit: "", error: "", pairing: null, fresh: "", auditAll: false };
}

function openPage(id) {
  if (S.page !== id || S.tab !== "prefs") leavePage();
  S.tab = "prefs";
  S.page = id;
  draw();
}

// Draws the open page again, built aside and then swapped in, so it never flashes empty.
let pageRun = 0;
async function showPage() {
  if (!document.getElementById("page") || !S.page) return;
  const run = ++pageRun;
  const box = document.createElement("div");
  try {
    await PAGES[S.page](box);
  } catch (e) {
    if (e.status === 401) return signedOut();
    box.prepend(h("p", { class: "err pad-x", role: "alert", text: e.message }));
  }
  const now = document.getElementById("page");
  if (run !== pageRun || !now) return;
  if (P.error) box.prepend(h("p", { class: "err pad-x", role: "alert", text: P.error }));
  now.replaceChildren(...box.childNodes);
}

// --- Small pieces ----------------------------------------------------------------------------

function h(tag, props, kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props || {})) {
    if (v == null || v === false) continue;
    if (k === "class") e.className = v;
    else if (k === "text") e.textContent = v;
    else if (k === "html") e.innerHTML = v;
    else if (k.startsWith("on") || k === "value" || k === "checked") e[k] = v;
    else e.setAttribute(k, v === true ? "" : v);
  }
  return put(e, kids);
}

// Adds each piece to el, skipping a missing one: a section with nothing to list is null, and
// el.append(null) would show the word "null".
function put(el, ...kids) {
  for (const c of kids.flat(Infinity)) if (c != null && c !== false) el.append(c);
  return el;
}

const tile = (name) => h("span", { class: "tile", html: I(name) });

// An integration's tile, as HTML: its service's mark, or its letters, in one color on its
// color. The colors are set by paintTiles, since the page's policy allows no inline styles.
function intTileHtml(t) {
  const hex = (c) => (/^#[0-9a-f]{6}$/i.test(c || "") ? c : "");
  const inner = t && t.mark ? t.mark.replace("<svg ", '<svg fill="currentColor" aria-hidden="true" focusable="false" ') : esc((t && t.letters) || "");
  return '<span class="tile itile' + (t && t.mark ? " has-mark" : "") + '" data-fill="' + hex(t && t.fill) + '" data-ink="' + hex(t && t.ink) + '">' + inner + "</span>";
}

function paintTiles(root) {
  for (const t of root.querySelectorAll(".itile[data-fill]")) {
    if (t.dataset.fill) t.style.background = t.dataset.fill;
    if (t.dataset.ink) t.style.color = t.dataset.ink;
  }
}

function intTile(t) {
  const box = h("span", { html: intTileHtml(t) });
  paintTiles(box);
  return box.firstChild;
}

// Runs a change, then draws the page again; an error shows at its top.
async function act(go) {
  P.error = "";
  try {
    await go();
  } catch (e) {
    if (e.status === 401) return signedOut();
    P.error = e.message;
  }
  showPage();
}

function btn(label, cls, go, props) {
  return h("button", Object.assign({ type: "button", class: "btn " + (cls || ""), text: label, onclick: go }, props || {}));
}

// A button that asks first: the row says what will happen, with Keep It beside the button.
function sureBtn(key, label, sureLabel, go) {
  if (P.sure !== key) return btn(label, "", () => ((P.sure = key), (P.edit = ""), showPage()));
  return [btn("Keep It", "ghost", () => ((P.sure = ""), showPage())), btn(sureLabel, "danger", () => act(async () => ((P.sure = ""), await go())))];
}

function row(icon, title, chip, sub, acts, more) {
  const ttl = h("span", { class: "ttl" }, [title, chip ? " " : null, chip]);
  return h("div", { class: "prow" }, [typeof icon === "string" ? tile(icon) : icon, h("span", { class: "grow" }, [ttl, sub ? h("span", { class: "sub block", text: sub }) : null]), h("span", { class: "acts" }, acts), more]);
}

const chip = (text, cls) => h("span", { class: "chip " + (cls || ""), text });
const heading = (text, n) => h("div", { class: "hd c" + (n || 0) }, h("span", { class: "t", text }));
const list = (rows) => (rows.length ? h("div", { class: "boxed" }, rows) : null);

// The top of a section: its heading, what it's for, and its buttons.
function intro(title, text, buttons, n) {
  return h("div", { class: "pintro" }, [title ? heading(title, n) : null, h("div", { class: "row pintro-body" }, [text ? h("p", { class: "pnote grow", text }) : h("span", { class: "grow" }), h("span", { class: "acts" }, buttons)])]);
}

function field(label, input, hint) {
  return h("label", { class: "field" }, [h("span", { text: label }), input, hint ? h("span", { class: "hint", text: hint }) : null]);
}

const input = (props) => h("input", Object.assign({ class: "input", autocomplete: "off" }, props));

// A form in a card: its fields, the error it gets, and Cancel and its button.
function form(title, text, fields, label, go) {
  const err = h("p", { class: "err", role: "alert" });
  const go_ = h("button", { class: "btn accent", text: label });
  const f = h("form", { class: "card pad stack pcard", novalidate: true }, [Array.isArray(title) ? h("h3", { class: "ihead" }, title) : h("h3", { text: title }), text ? h("p", { class: "muted small", text }) : null, ...fields, err, h("div", { class: "ends" }, [btn("Cancel", "ghost", () => ((P.form = ""), showPage())), go_])]);
  f.onsubmit = async (e) => {
    e.preventDefault();
    go_.setAttribute("aria-busy", "true");
    err.textContent = "";
    try {
      await go(f);
      P.form = "";
      showPage();
    } catch (x) {
      if (x.status === 401) return signedOut();
      err.textContent = x.message;
      go_.removeAttribute("aria-busy");
    }
  };
  setTimeout(() => {
    const first = f.querySelector("input:not([type=checkbox]), select");
    if (first) first.focus();
  });
  return f;
}

// Something made and shown this once: a tag, a title, what to do with it, and its details.
function made(tag, title, text, kids) {
  return h("div", { class: "card pad stack pcard made" }, [chip(tag, "warn"), h("h3", { text: title }), h("p", { class: "muted small", text }), ...kids, h("div", { class: "ends" }, btn("Done", "", () => ((P.made = null), showPage())))]);
}

function creds(pairs) {
  return h("dl", { class: "creds" }, pairs.flatMap(([k, v]) => [h("dt", { text: k }), h("dd", { class: "secret", text: v })]));
}

function ago(seconds) {
  const s = Math.max(0, serverNow() - seconds);
  if (s < 90) return "now";
  if (s < 5400) return Math.round(s / 60) + " minutes ago";
  if (s < 129600) return Math.round(s / 3600) + " hours ago";
  return Math.round(s / 86400) + " days ago";
}

function switchBtn(on, label, go, disabled) {
  return h("button", { type: "button", class: "switch", role: "switch", "aria-checked": String(on), "aria-label": label, disabled, onclick: () => go(!on) }, h("span"));
}

const manages = () => S.me.device.scope === "full" && (S.me.person.role === "owner" || S.me.person.role === "admin");
const full = () => S.me.device.scope === "full";

// --- Pairing ---------------------------------------------------------------------------------

const PAIRING = { timer: 0, watch: 0 };
function stopPairing() {
  clearInterval(PAIRING.timer);
  clearInterval(PAIRING.watch);
}

// Makes a pairing code and draws it: a QR code of its link, the code, its countdown and the
// link. While it's up the device list is checked every 3 seconds, and added() gets the device
// that paired with it.
async function pairingBox(kind, added) {
  const before = new Set((await api("GET", "/api/v1/devices")).devices.map((d) => d.id));
  const p = await api("POST", "/api/v1/pairings", { kind });
  const link = location.origin + p.path;
  const timer = h("p", { class: "timer", role: "status" });
  const box = h("div", { class: "pairing" }, [h("div", { class: "qr-box", html: qrSvg(link) }), h("div", { class: "grow stack-s" }, [h("p", { class: "code", text: p.code.slice(0, 3) + " " + p.code.slice(3) }), timer, h("p", { class: "link", text: link })])]);
  const tick = () => {
    const left = Math.round(p.expires - serverNow());
    if (left > 0) return (timer.textContent = "Works once, for " + Math.floor(left / 60) + ":" + String(left % 60).padStart(2, "0"));
    stopPairing();
    box.classList.add("expired");
    timer.textContent = "This code has expired. Make a new one.";
  };
  stopPairing();
  PAIRING.timer = setInterval(tick, 1000);
  tick();
  PAIRING.watch = setInterval(async () => {
    try {
      const d = (await api("GET", "/api/v1/devices")).devices.find((x) => !before.has(x.id));
      if (!d) return;
      stopPairing();
      added(d);
    } catch (e) {}
  }, 3000);
  return box;
}

// --- The pages -------------------------------------------------------------------------------

const PAGES = {};

PAGES.apps = async (box) => {
  put(box, intro("", "Choose the apps that show here. It's the same on every device you use with Burrow Bubble."));
  put(box, list(APPS.map((a) => row(a.icon, a.label, null, a.about, switchBtn(S.web[a.id] !== "off", a.label, (on) => act(async () => {
    await setWeb(a.id, on ? "on" : "off");
    drawNav();
  }))))));
};

// Rivet Shell profiles saved from the person's computers: listed here, pulled down in Rivet
// Shell's Settings, and deleted from either.
PAGES.shellprofiles = async (box) => {
  put(box, intro("", "Setups saved from Rivet Shell on your computers. To use one, open Settings in Rivet Shell, then Import / Export."));
  const { profiles } = await api("GET", "/api/v1/shell-profiles");
  if (!profiles.length) return put(box, h("p", { class: "pnote pad-x", text: "No profiles yet. Save one from Rivet Shell's Settings, under Import / Export." }));
  const when = (at) => new Date(at * 1000).toLocaleDateString([], { year: "numeric", month: "long", day: "numeric" });
  put(box, list(profiles.map((p) => {
    const sure = P.sure === "profile:" + p.id;
    const r = row("archive", sure ? "Delete " + p.name + "?" : p.name, null, sure ? "Your computers keep the setup they have now." : "From " + p.computer + " · " + when(p.made), sureBtn("profile:" + p.id, "Delete", "Delete Profile", () => api("DELETE", "/api/v1/shell-profiles/" + p.id)));
    if (sure) r.classList.add("sure");
    return r;
  })));
};

// Where todos added in Todos go: the vault, and the folder of the note each gets.
PAGES.todos = async (box) => {
  if (!S.notes.vaults) await loadVaults();
  const vaults = todoVaults().filter((v) => !v.read_only);
  put(box, intro("", "Todos live in your notes, so Rivet Notes shows them too. A todo you add on its own gets a note of its own in this folder."));
  if (!vaults.length) return put(box, h("p", { class: "pnote pad-x", text: "No vaults yet. Turn on Sync with Burrow Bubble for a vault in Rivet Notes on a computer." }));
  const vault = h("select", { class: "input", "aria-label": "Vault for new todos" }, vaults.map((v) => new Option(v.name, keyOf(v), false, keyOf(v) === defaultVault())));
  vault.onchange = () => act(() => setWeb("todo_vault", vault.value));
  const folder = input({ value: todoFolder(), placeholder: "Top of the vault", "aria-label": "Folder for new todos", maxlength: "200" });
  const hint = h("span", { class: "hint", text: folder.value.trim() ? "New todos go in " + folder.value.trim().replace(/^\/+|\/+$/g, "") + "/. It's made with the first one." : "New todos go at the top of the vault." });
  folder.oninput = () => (hint.textContent = folder.value.trim() ? "New todos go in " + folder.value.trim().replace(/^\/+|\/+$/g, "") + "/. It's made with the first one." : "New todos go at the top of the vault.");
  folder.onchange = () => {
    const f = folder.value.trim().replace(/^\/+|\/+$/g, "");
    if (f.split("/").some((c) => !c || c.startsWith(".")) && f) return (P.error = "Use folder names with / between them, none starting with a dot."), showPage();
    act(() => setWeb("todo_folder", f));
  };
  put(box, h("div", { class: "card pad stack pcard" }, [h("label", { class: "field" }, [h("span", { text: "Vault for new todos" }), vault]), h("label", { class: "field" }, [h("span", { text: "Folder for new todos" }), folder, hint])]));
};

PAGES.devices = async (box) => {
  const me = S.me;
  if (!S.push) await loadPush().catch(() => (S.push = { state: "unsupported" }));
  const d = me.device;
  const card = h("div", { class: "boxed", html:
    '<div class="setrow"><span class="tile">' + I(d.scope === "phone" ? "phone" : "computer") + '</span><div class="grow"><div class="ttl ell">' + esc(d.name) + '</div><div class="sub ell">' + esc(location.host) + " · " + esc(me.person.name) + "</div></div>" + (d.scope === "phone" ? '<span class="chip accent">Phone</span>' : '<span class="chip">Computer</span>') + "</div>" +
    pushRow() +
    installRow() });
  put(box, heading("This device", 2), card);

  put(box, intro("Devices", "Everything paired with this server, at " + location.origin + ". Forget one and it's signed out at once.", full() ? btn("", "accent", () => ((P.form = "kinds"), (P.pairing = null), (P.edit = P.sure = P.error = ""), stopPairing(), showPage()), { html: I("plus") + "Pair a Device" }) : null));
  if (P.form === "kinds") {
    const kind = (k, icon, label, sub) => h("button", { type: "button", class: "kind", onclick: () => act(async () => {
      P.form = "";
      P.pairing = { kind: k, el: await pairingBox(k, (added) => ((P.fresh = added.id), (P.pairing = null), showPage())) };
    }) }, [tile(icon), h("b", { text: label }), h("span", { class: "sub", text: sub })]);
    put(box, h("div", { class: "card pad stack pcard" }, [h("h3", { text: "Pair a device" }), h("p", { class: "muted small", text: "Choose what you're pairing. The code works once, for 2 minutes." }), h("div", { class: "kinds" }, [kind("phone", "phone", "Phone", "Can't pair or forget other devices"), kind("computer", "computer", "Computer", "Can pair and forget devices")]), h("div", { class: "ends" }, btn("Cancel", "ghost", () => ((P.form = ""), showPage())))]));
  }
  if (P.pairing) {
    const phone = P.pairing.kind === "phone";
    put(box, h("div", { class: "card pad stack pcard" }, [chip(phone ? "Phone" : "Computer", "warn"), h("h3", { text: phone ? "Pair a phone" : "Pair a computer" }), h("p", { class: "muted small", text: phone ? "Scan this with the phone's camera, or open this server on the phone and enter the code." : "On the computer, open this server and enter the code, or open the link." }), P.pairing.el, h("div", { class: "ends" }, btn("Done", "", () => ((P.pairing = null), stopPairing(), showPage())))]));
  }
  const { devices } = await api("GET", "/api/v1/devices");
  put(box, list(devices.map((x) => deviceRow(x))));
};

function deviceRow(d) {
  const sure = P.sure === "forget:" + d.id;
  const acts = [];
  if (sure) acts.push(...sureBtn("forget:" + d.id, "", "Forget Device", () => forgetDevice(d)));
  else if (P.edit !== "dev:" + d.id) {
    if (d.push && !d.this_device && full()) acts.push(btn("Turn Off Notifications", "ghost", () => act(() => api("DELETE", "/api/v1/devices/" + d.id + "/push"))));
    if (full()) acts.push(btn("Rename…", "ghost", () => ((P.edit = "dev:" + d.id), (P.sure = ""), showPage())));
    if (full() || d.this_device) acts.push(sureBtn("forget:" + d.id, "Forget", "Forget Device", () => forgetDevice(d)));
  }
  const title = sure ? (d.this_device ? "Forget this device?" : "Forget " + d.name + "?") : d.name;
  const sub = sure ? (d.this_device ? "This device" : d.name) + " will need a new code to connect again." : (d.kind === "phone" ? "Phone" : "Computer") + " · seen " + ago(d.last_seen) + (d.push ? " · notifications on" : "");
  const c = sure ? null : d.this_device ? chip("This device") : d.id === P.fresh ? chip("New", "ok") : null;
  const r = row(d.kind === "phone" ? "phone" : "computer", title, c, sub, acts, P.edit === "dev:" + d.id ? renameForm(d) : null);
  if (sure) r.classList.add("sure");
  return r;
}

async function forgetDevice(d) {
  await api("DELETE", "/api/v1/devices/" + d.id);
  if (d.this_device) signedOut();
}

// A device's new name and, below it, its kind: a computer can be made a phone, a phone only
// paired again.
function renameForm(d) {
  const name = input({ value: d.name, required: true, maxlength: 60, "aria-label": "Name" });
  const err = h("p", { class: "err", role: "alert" });
  const sure = P.sure === "phone:" + d.id;
  const kind = d.kind === "phone"
    ? [h("p", { class: "muted small", text: "A phone can't become a computer here. Pair it again as a computer, then forget this phone." })]
    : [h("p", { class: "muted small", text: sure ? (d.this_device ? "Make this device a phone? It" : "Make " + d.name + " a phone? It") + " stops being able to pair or forget devices at once. Only pairing it again can undo this." : "Is this a phone? Make it one, and it can no longer pair or forget devices." }), h("div", { class: "row" }, sure ? btn("Make It a Phone Now", "accent", () => act(async () => { await api("PATCH", "/api/v1/devices/" + d.id, { kind: "phone" }); P.edit = P.sure = ""; })) : btn("Make It a Phone", "", () => ((P.sure = "phone:" + d.id), showPage())))];
  const f = h("form", { class: "pedit stack" }, [h("div", { class: "row" }, [name, h("button", { class: "btn accent", text: "Save" }), btn("Cancel", "ghost", () => ((P.edit = P.sure = ""), showPage()))]), ...kind, err]);
  f.onsubmit = async (e) => {
    e.preventDefault();
    try {
      await api("PATCH", "/api/v1/devices/" + d.id, { name: name.value });
      P.edit = "";
      showPage();
    } catch (x) {
      err.textContent = x.message;
    }
  };
  setTimeout(() => name.focus());
  return f;
}

// People: everyone with a Burrow Bubble on this server, the invites still open, and each one's
// limits. The owner and admins see everyone's size and limits, never what's in a Burrow Bubble;
// anyone else sees only themselves.
const PROVIDER_NAMES = { claude: "Claude", codex: "Codex", grok: "Grok", opencode: "OpenCode" };
const GB = 1e9;

function size(bytes) {
  if (bytes >= GB) {
    const gb = bytes / GB;
    return (Math.abs(gb - Math.round(gb)) < 0.05 ? Math.round(gb) : gb.toFixed(1)) + " GB";
  }
  return bytes < 1e6 ? "less than 1 MB" : Math.round(bytes / 1e6) + " MB";
}

function limitsBox(limits) {
  const num = (key, label, value) => h("label", { class: "field" }, [h("span", { text: label }), input({ type: "number", min: key === "storage" ? "0.1" : "1", step: key === "storage" ? "0.1" : "1", placeholder: "No limit", "data-key": key, value: value == null ? "" : key === "storage" ? String(+(value / GB).toFixed(1)) : String(value) })]);
  return h("div", { class: "limits" }, [
    num("storage", "Storage, GB", limits.storage),
    num("devices", "Devices", limits.devices),
    num("rivets", "Rivets", limits.rivets),
    num("computer_hours", "Computer hours a month", limits.computer_hours),
    h("div", { class: "provs" }, [h("span", { class: "muted small", text: "Providers they can sign in to" }), ...Object.keys(PROVIDER_NAMES).map((id) => h("label", { class: "check" }, [h("input", { type: "checkbox", value: id, checked: !limits.providers || limits.providers.includes(id) }), PROVIDER_NAMES[id]]))]),
  ]);
}

function readLimits(box) {
  const num = (key) => {
    const v = box.querySelector("[data-key=" + key + "]").value.trim();
    if (!v) return null;
    return key === "storage" ? Math.round(parseFloat(v) * GB) : parseInt(v, 10);
  };
  const on = [...box.querySelectorAll(".provs input:checked")].map((i) => i.value);
  return { storage: num("storage"), devices: num("devices"), rivets: num("rivets"), computer_hours: num("computer_hours"), providers: on.length === Object.keys(PROVIDER_NAMES).length ? null : on };
}

function limitWords(p) {
  const l = p.limits;
  const bits = [size(p.usage) + (l.storage ? " of " + size(l.storage) : "")];
  bits.push(p.devices + (l.devices ? " of " + l.devices : "") + (p.devices === 1 && !l.devices ? " device" : " devices"));
  if (l.rivets) bits.push("up to " + l.rivets + " Rivets");
  if (l.providers) bits.push(l.providers.length ? l.providers.map((id) => PROVIDER_NAMES[id]).join(" and ") + " only" : "no providers");
  return bits.join(" · ");
}

// An invite's code, link and QR code, shown once it's made.
function inviteMade(v, tag, title) {
  const link = location.origin + v.path;
  const hours = Math.round((v.expires - serverNow()) / 3600);
  return made(tag, title, "Send them the link, or have them open this server's address followed by /join and enter the code. It works once.", [h("div", { class: "pairing" }, [h("div", { class: "qr-box", html: qrSvg(link) }), h("div", { class: "grow stack-s" }, [h("p", { class: "code", text: v.code }), h("p", { class: "timer", text: "Works once, for " + (hours < 48 ? Math.max(1, hours) + " hours" : Math.round(hours / 24) + " days") }), h("p", { class: "link", text: link })])])]);
}

PAGES.people = async (box) => {
  const me = S.me;
  const got = await api("GET", "/api/v1/people");
  const text = manages()
    ? "Everyone on this server. You see how much each one keeps, never what's in it."
    : me.person.role === "guest"
      ? "You're a guest on " + got.owner + "'s server, and see only what people share with you."
      : "Your own Burrow Bubble, on " + got.owner + "'s server. " + got.owner + " sets its limits.";
  put(box, intro("", text, manages() ? btn("", "", () => ((P.form = "inv"), (P.made = null), showPage()), { html: I("plus") + "Invite a Teammate" }) : null));
  if (P.form === "inv") {
    const name = input({ placeholder: "Sam" });
    const days = input({ type: "number", min: "1", max: "7", value: "1", required: true });
    const limits = limitsBox(got.defaults);
    put(box, form("Invite a teammate", "They get their own Rivets, notes, calendars and bookmarks on this server, kept apart from yours. Their Rivets answer on their own provider sign-ins, never yours.", [field("Who it's for", name), field("Days the invite works, 1 to 7", days), limits], "Make Invite", async () => {
      const v = await api("POST", "/api/v1/invites", { name: name.value, hours: Math.min(7, Math.max(1, parseInt(days.value, 10) || 1)) * 24, limits: readLimits(limits) });
      P.made = { kind: "inv", v };
    }));
  }
  if (P.made && P.made.kind === "inv") put(box, inviteMade(P.made.v, "Teammate", P.made.v.name ? "Invite for " + P.made.v.name : "Invite a teammate"));
  const rows = got.people.map((p) => personRow(p));
  // Your own invites to shares are listed under Shares.
  for (const v of got.invites) if (!(v.share && v.by === me.person.name)) rows.push(inviteRow(v));
  put(box, list(rows));
};

function personRow(p) {
  const me = S.me;
  const sure = P.sure.startsWith("p:" + p.id + ":") ? P.sure.split(":")[2] : "";
  const days = p.delete_at ? Math.max(1, Math.ceil((p.delete_at - serverNow()) / 86400)) : 0;
  let title = p.name;
  let sub = p.left ? "Gone · what they kept here is deleted in " + days + (days === 1 ? " day" : " days") : (p.role === "guest" ? "Guest · " + p.devices + (p.devices === 1 ? " device" : " devices") : limitWords(p)) + (p.last_seen ? " · seen " + ago(p.last_seen) : "");
  const c = p.this_person || p.role !== "teammate" ? chip(p.this_person ? "You" : { owner: "Owner", admin: "Admin", teammate: "Teammate", guest: "Guest" }[p.role], p.role === "owner" ? "ok" : "") : null;
  const acts = [];
  const ask = (key, label, sureLabel, t, s, go) => {
    if (sure === key) [title, sub] = [t, s];
    if (!sure || sure === key) acts.push(...[].concat(sureBtn("p:" + p.id + ":" + key, label, sureLabel, go)));
  };
  let more = null;
  if (p.left && manages()) {
    if (!sure) acts.push(h("a", { class: "btn", href: "/api/v1/people/" + p.id + "/export", text: "Export" }));
    ask("delete", "Delete Now", "Delete Everything", "Delete everything " + p.name + " kept here?", "Their Rivets, chats, notes, calendars and bookmarks on this server are deleted for good. Export them first if they want a copy.", () => api("DELETE", "/api/v1/people/" + p.id + "/instance"));
  } else if (p.this_person && p.role !== "owner" && full()) {
    if (!sure && p.role !== "guest") acts.push(h("a", { class: "btn ghost", href: "/api/v1/me/export", text: "Export My Things" }));
    const then = p.role === "guest" ? "Every device of yours is signed out at once, and nothing shared with you can be reached from them." : "Every device of yours is signed out at once. What you keep here is deleted in 30 days, so export it first.";
    ask("leave", "Leave This Server", "Leave", "Leave this server?", then, async () => {
      await api("POST", "/api/v1/me/leave", {});
      location.replace("/pair");
    });
  } else if (manages() && !p.this_person && p.role !== "owner") {
    const editing = P.edit === "limits:" + p.id;
    // A guest has no Burrow Bubble here, so no limits or role to change.
    if (!sure && !editing && p.role !== "guest") {
      acts.push(btn("Limits…", "ghost", () => ((P.edit = "limits:" + p.id), (P.sure = ""), showPage())));
      acts.push(btn(p.role === "admin" ? "Make Teammate" : "Make Admin", "ghost", () => act(() => api("PATCH", "/api/v1/people/" + p.id, { role: p.role === "admin" ? "teammate" : "admin" }))));
    }
    if (!editing) {
      if (me.person.role === "owner" && p.role === "admin") ask("owner", "Make Owner", "Make " + p.name + " the Owner", "Make " + p.name + " the owner?", "They can then do everything you can, and you become an admin. Only they can hand it back.", () => api("POST", "/api/v1/people/" + p.id + "/owner"));
      ask("remove", "Remove", "Remove " + p.name, "Remove " + p.name + "?", "Their devices are signed out at once. What they keep here stays for 30 days, for you to export for them, then it's deleted.", () => api("DELETE", "/api/v1/people/" + p.id));
    } else {
      const limits = limitsBox(p.limits);
      const err = h("p", { class: "err", role: "alert" });
      more = h("form", { class: "pedit stack" }, [limits, h("div", { class: "row" }, [h("button", { class: "btn accent", text: "Save" }), btn("Cancel", "ghost", () => ((P.edit = ""), showPage()))]), err]);
      more.onsubmit = async (e) => {
        e.preventDefault();
        try {
          await api("PATCH", "/api/v1/people/" + p.id, { limits: readLimits(limits) });
          P.edit = "";
          showPage();
        } catch (x) {
          err.textContent = x.message;
        }
      };
    }
  }
  const r = row("person", title, sure ? null : c, sub, acts, more);
  if (sure) r.classList.add("sure");
  return r;
}

function inviteRow(v, title) {
  const hours = Math.max(1, Math.round((v.expires - serverNow()) / 3600));
  return row("link", title || (v.share ? "Invite to a share" : "Invite") + (v.name ? " for " + v.name : ""), null, "Made by " + v.by + " · works for " + (hours < 48 ? hours + (hours === 1 ? " more hour" : " more hours") : Math.round(hours / 24) + " more days"), btn("Cancel Invite", "ghost", () => act(() => api("DELETE", "/api/v1/invites/" + v.id))));
}

// Shares: a vault or a room given to someone else to read or change, and what others share with
// this person.
const CHANGE = { read: "can read", edit: "can read and change" };
const ACCESS_WORDS = { vault: CHANGE, calendar: CHANGE, contacts: CHANGE, bookmarks: CHANGE, room: { read: "can read", edit: "can read and write" } };
// What a share is called in a list: a vault by its name, a room, calendar or address book by the
// name it has now.
const shareName = (s) => s.name || s.thing;
const shareIcon = (s) => ({ room: "chat", calendar: "cal", contacts: "people", bookmarks: "mark" })[s.kind] || "folder";
// The providers a room's Rivets answer on, as words ("Claude and Grok"), or "" when one of them
// uses the default provider, which this page can't name.
function roomProviders(room, rivets) {
  const names = [];
  for (const id of [room.lead].concat(room.members || [])) {
    const r = rivets.find((x) => x.id === id);
    if (!r) continue;
    const name = PROVIDER_NAMES[(r.model || "").split(":")[0]];
    if (!name) return "";
    if (!names.includes(name)) names.push(name);
  }
  return names.join(" and ");
}
PAGES.shares = async (box) => {
  const me = S.me;
  const got = await api("GET", "/api/v1/shares");
  const vaults = got.can_share ? (await api("GET", "/api/v1/notes")).vaults.filter((v) => !v.memories) : [];
  const riveting = got.can_share ? await api("GET", "/api/v1/riveting").catch(() => ({ rooms: [], rivets: [] })) : { rooms: [], rivets: [] };
  const rooms = riveting.rooms || [];
  const calendars = got.calendars || [], books = got.address_books || [], groups = got.bookmark_groups || [];
  const rows = [];
  for (const s of got.with_me) rows.push(row(shareIcon(s), shareName(s), null, "Shared with you by " + s.by + " · you " + ACCESS_WORDS[s.kind][s.access], btn("Leave", "ghost", () => act(() => api("DELETE", "/api/v1/shares/" + s.id)))));
  // A room's share also shows its memory or its board when the owner ticks them, which takes
  // effect at once.
  const shows = (s) => ["memory", "board"].map((what) => {
    const box = h("input", { type: "checkbox", checked: !!s[what] });
    box.addEventListener("change", () => act(() => api("PATCH", "/api/v1/shares/" + s.id, { [what]: box.checked })));
    return h("label", { class: "check", title: what === "memory" ? "They read the room's memory" : "They see the room's cards, and add some when they can write" }, [box, what === "memory" ? "Memory" : "Board"]);
  });
  // Whether the Rivets use their tools when they answer someone a room is shared with. It's the
  // room's, so it changes every share of the room at once.
  const toolsBox = (s) => {
    const box = h("input", { type: "checkbox", checked: !!s.tools });
    box.addEventListener("change", () => act(() => api("PUT", "/api/v1/room-tools/" + encodeURIComponent(s.thing), { tools: box.checked })));
    return h("label", { class: "check", title: "Rivets use their tools, calendars, computer and own memory when they answer guests" }, [box, "Tools"]);
  };
  for (const s of got.mine) {
    const other = s.access === "read" ? "edit" : "read";
    const widen = s.kind === "room" ? "Let Them Write" : "Let Them Change It";
    const limit = s.per_day ? " · " + s.per_day + (s.per_day === 1 ? " message" : " messages") + " a day from others" : "";
    const acts = [btn(other === "edit" ? widen : "Make It Read Only", "ghost", () => act(() => api("PATCH", "/api/v1/shares/" + s.id, { access: other }))), btn("Stop Sharing", "ghost", () => act(() => api("DELETE", "/api/v1/shares/" + s.id)))];
    rows.push(row(shareIcon(s), shareName(s), null, "Shared with " + s.person.name + " · they " + ACCESS_WORDS[s.kind][s.access] + limit, s.kind === "room" ? shows(s).concat([toolsBox(s)], acts) : acts));
  }
  // Notes shared by link: anyone with the link reads them, so each says which and offers to stop.
  const links = guest() ? null : await api("GET", "/api/v1/note-links").catch(() => null);
  for (const l of (links && links.links) || []) {
    const until = l.expires ? " · until " + new Date(l.expires * 1000).toLocaleDateString([], { month: "short", day: "numeric" }) : "";
    const copy = btn("Copy Link", "ghost", () => (navigator.clipboard ? navigator.clipboard.writeText(l.url).then(() => toast("Link copied."), () => toast(l.url)) : toast(l.url)));
    rows.push(row("link", l.title, null, l.vault + " · " + (l.gone ? "the note was deleted, so the link opens nothing" : "anyone with the link can read it") + until, [copy, btn("Stop Sharing", "ghost", () => act(() => api("DELETE", "/api/v1/note-links/" + encodeURIComponent(l.id))))]));
  }
  for (const v of got.invites) rows.push(inviteRow(Object.assign({}, v, { by: me.person.name }), "Invite to " + shareName(v.share) + (v.name ? " for " + v.name : "")));
  const text = got.can_share
    ? vaults.length || rooms.length || calendars.length || books.length || groups.length ? "Share a vault, a room, a calendar, an address book or a bookmark group with someone. Stop sharing and their access ends at once." : "Turn on sync for a vault in Rivet Notes, make a room in Rivets, or add a calendar or bookmarks, and you can share it from here."
    : rows.length ? "What people share with you. Calendars and address books show in your calendar and contacts apps, bookmark groups in Bookmarks, the rest under Shared with me." : "Nothing is shared with you yet. Ask someone on this server to share a vault, a room, a calendar, an address book or a bookmark group with you.";
  const open = (form) => () => ((P.form = form), (P.made = null), showPage());
  put(box, intro("", text, got.can_share ? [vaults.length ? btn("", "", open("sh"), { html: I("plus") + "Share a Vault" }) : null, rooms.length ? btn("", "", open("shr"), { html: I("plus") + "Share a Room" }) : null, calendars.length ? btn("", "", open("shc"), { html: I("plus") + "Share a Calendar" }) : null, books.length ? btn("", "", open("sha"), { html: I("plus") + "Share an Address Book" }) : null, groups.length ? btn("", "", open("shb"), { html: I("plus") + "Share a Bookmark Group" }) : null] : null));
  const who = () => h("select", { class: "input" }, [...got.people.map((p) => new Option(p.name, p.id)), new Option("Someone new, with an invite", "")]);
  const invite = (who) => {
    const name = input({ placeholder: "Sam" });
    const days = input({ type: "number", min: "1", max: "7", value: "1" });
    const fresh = h("div", { class: "stack" }, [h("div", { class: "two" }, [field("Who it's for", name), field("Days the invite works, 1 to 7", days)]), h("p", { class: "hint", text: "They join as a guest, with no Burrow Bubble of their own." })]);
    fresh.hidden = who.value !== "";
    who.addEventListener("change", () => (fresh.hidden = who.value !== ""));
    const send = async (what) => {
      if (who.value) return api("POST", "/api/v1/shares", Object.assign(what, { person: who.value }));
      const v = await api("POST", "/api/v1/shares", Object.assign(what, { name: name.value, hours: Math.min(7, Math.max(1, parseInt(days.value, 10) || 1)) * 24 }));
      P.made = { kind: "sh", v };
    };
    return { fresh, send };
  };
  if (P.form === "shr") {
    const room = h("select", { class: "input" }, rooms.map((r) => new Option(r.name, r.id)));
    const access = h("select", { class: "input" }, [new Option("Read it", "read"), new Option("Read and write in it", "edit")]);
    const with_ = who();
    const { fresh, send } = invite(with_);
    // Who pays (design 5.6): said before the share is made, for the room chosen.
    const pays = h("p", { class: "hint pays" });
    const memory = h("input", { type: "checkbox" });
    const board = h("input", { type: "checkbox" });
    const also = h("div", { class: "also" }, [h("span", { class: "muted small", text: "They also see" }), h("label", { class: "check" }, [memory, "The room's memory, to read"]), h("label", { class: "check" }, [board, "The room's cards on the board, and add cards when they can write"])]);
    // Off, the Rivets only chat with them. The room's setting, so it shows what's set already.
    const useTools = h("input", { type: "checkbox" });
    const toolsOf = () => !!(got.mine.find((s) => s.kind === "room" && s.thing === room.value) || {}).tools;
    const toolsRow = h("label", { class: "check" }, [useTools, "Rivets use their tools, calendars, computer and own memory when they answer guests"]);
    // The room's limit covers everyone it's shared with, so it shows what's set already.
    const perDay = input({ type: "number", min: "1", max: "10000", placeholder: "No limit" });
    const limitOf = () => (got.mine.find((s) => s.kind === "room" && s.thing === room.value && s.per_day) || {}).per_day;
    const say = () => {
      const chosen = rooms.find((r) => r.id === room.value) || {};
      pays.textContent = "Rivets in this room answer on your " + (roomProviders(chosen, riveting.rivets || []) || "provider") + " sign-ins, so everyone you share it with uses your subscription when they write here.";
      perDay.value = limitOf() || "";
      useTools.checked = toolsOf();
    };
    room.addEventListener("change", say);
    say();
    const share = async () => {
      const n = parseInt(perDay.value, 10) || null;
      if (n !== (limitOf() || null)) await api("PUT", "/api/v1/room-limits/" + encodeURIComponent(room.value), { per_day: n });
      if (useTools.checked !== toolsOf()) await api("PUT", "/api/v1/room-tools/" + encodeURIComponent(room.value), { tools: useTools.checked });
      return send({ kind: "room", thing: room.value, access: access.value, memory: memory.checked, board: board.checked });
    };
    put(box, form("Share a room", "They see this room and nothing else of yours: not your other chats, your Rivets' own memory or your provider sign-ins.", [h("div", { class: "two" }, [field("Room", room), field("They can", access)]), also, toolsRow, pays, field("Most messages a day from everyone it's shared with", perDay), field("With", with_), fresh], "Share", share));
  }
  if (P.form === "sh") {
    const vault = h("select", { class: "input" }, vaults.map((v) => new Option(v.name, v.name)));
    const access = h("select", { class: "input" }, [new Option("Read it", "read"), new Option("Read and change it", "edit")]);
    const with_ = who();
    const { fresh, send } = invite(with_);
    put(box, form("Share a vault", "They see this vault and nothing else of yours: not your Rivets, chats or provider sign-ins. It stays in your Burrow and counts toward your storage.", [h("div", { class: "two" }, [field("Vault", vault), field("They can", access)]), field("With", with_), fresh], "Share", () => send({ kind: "vault", thing: vault.value, access: access.value })));
  }
  // A calendar, an address book or a bookmark group: it shows in their apps, with who shared it.
  const collection = (kind, items, noun, about) => {
    const thing = h("select", { class: "input" }, items.map((c) => new Option(c.name, c.id)));
    const access = h("select", { class: "input" }, [new Option("Read it", "read"), new Option("Read and change it", "edit")]);
    const with_ = who();
    const { fresh, send } = invite(with_);
    const label = noun[0].toUpperCase() + noun.slice(1);
    put(box, form("Share " + (/^[aeiou]/.test(noun) ? "an " : "a ") + noun, about, [h("div", { class: "two" }, [field(label, thing), field("They can", access)]), field("With", with_), fresh], "Share", () => send({ kind, thing: thing.value, access: access.value })));
  };
  if (P.form === "shc") collection("calendar", calendars, "calendar", "They see this calendar in their calendar apps and nothing else of yours. It stays in your Burrow and counts toward your storage.");
  if (P.form === "sha") collection("contacts", books, "address book", "They see this address book in their contacts apps and nothing else of yours. It stays in your Burrow and counts toward your storage.");
  if (P.form === "shb") collection("bookmarks", groups, "bookmark group", "They see this group in Bookmarks and on their start page, and nothing else of yours. It stays in your Burrow and counts toward your storage.");
  if (P.made && P.made.kind === "sh") put(box, inviteMade(P.made.v, "Share", "Invite to " + shareName(P.made.v.share) + (P.made.v.name ? " for " + P.made.v.name : "")));
  if (rows.length) put(box, list(rows));
};

// Providers: the claude, codex, grok and opencode commands the Rivets answer through. The owner
// installs them, each person signs in, and only from a computer. OpenCode has no sign-in: the
// person gives it their key for a model service and turns on models from the service's list. What each sign-in last asked for comes
// from the event stream: the page to open, a code to confirm there, whether it waits for a code
// pasted back.
const SIGNING = {};
let PROVIDERS = [];
// The providers whose models are listed open, by id.
const MODELS_OPEN = {};
// OpenCode's model services, by id: the service's models as last fetched, what the search holds,
// and what the last key test said.
const SERVICE = {};
// How many of a service's models are drawn at once; the search finds the rest.
const SERVICE_ROWS = 40;

function providerEvent(ev) {
  if (ev.type === "engine" && ev.models) {
    for (const list of [PROVIDERS, (S.ov && S.ov.engines) || []]) {
      const e = list.find((p) => p.id === ev.engine);
      if (e) e.models = ev.models;
    }
    if (S.tab !== "prefs") draw();
  }
  if (ev.type === "engine" && ev.services) {
    for (const list of [PROVIDERS, (S.ov && S.ov.engines) || []]) {
      const e = list.find((p) => p.id === ev.engine);
      if (e) Object.assign(e, { services: ev.services, signed_in: ev.signed_in });
    }
  }
  const name = (PROVIDERS.find((p) => p.id === ev.engine) || { name: PROVIDER_NAMES[ev.engine] || ev.engine }).name;
  if (ev.type === "engine" && ev.error) P.error = name + " couldn't be installed on the server. Its log has the details.";
  if (ev.type === "sign-in" && (ev.state === "starting" || ev.state === "waiting")) SIGNING[ev.engine] = Object.assign({}, SIGNING[ev.engine], ev);
  else if (ev.type === "sign-in") {
    delete SIGNING[ev.engine];
    if (ev.state === "failed") P.error = "Signing in to " + name + " didn't finish. " + (ev.text || "").split("\n").pop();
  }
  if (S.tab === "prefs" && S.page === "providers") showPage();
}

PAGES.providers = async (box) => {
  const owner = S.me.person.role === "owner" || S.me.person.role === "admin";
  const got = await api("GET", "/api/v1/riveting/engines");
  PROVIDERS = got.engines;
  put(box, intro("", "Your Rivets answer through Claude, Codex, Grok or OpenCode on this server. Install one and sign in to it before you move your Rivets here."));
  if (got.walled_off === false) put(box, h("div", { class: "card pad stack", role: "status" }, [chip("Not walled off", "warn"), h("p", { text: got.start_unwalled === false ? "Providers don't start on this server, because it can't wall them off from other people's files. Its owner can fix this by running it on Linux 5.13 or later with Landlock turned on." : "Providers on this server can read every file on it, other people's included, because the server can't wall them off. Its owner can fix this by running it on Linux 5.13 or later with Landlock turned on." })]));
  put(box, list(PROVIDERS.map((p) => {
    const asked = SIGNING[p.id];
    const busy = p.signing_in || asked;
    const version = p.version ? "Version " + p.version + " · " : "";
    // OpenCode's model service, whose key stands in for a sign-in.
    const svc = (p.services || [])[0];
    const sub = p.installing ? "Installing…" : !p.installed ? (owner ? "Not installed. Install it to use it here." : "Not installed. The server's owner or an admin installs it.") : busy ? version + "signing in…" : version + (p.signed_in ? "your Rivets can use it" : svc ? "needs your " + svc.name + " key" : "not signed in");
    const call = (label, cls, method, path, body) => btn(label, cls, () => act(async () => {
      if (method === "DELETE") delete SIGNING[p.id];
      await api(method, "/api/v1/riveting/engines/" + p.id + path, body);
    }));
    const acts = [];
    let more = null;
    if (!p.installing && !p.installed) {
      if (owner) acts.push(call("Install", "accent", "POST", "/install"));
    } else if (!p.installing) {
      if (owner && !busy) acts.push(call("Update", "ghost", "POST", "/install"));
      if (svc) more = serviceKey(svc);
      else if (busy) acts.push(call("Cancel", "ghost", "DELETE", "/sign-in"));
      else if (p.signed_in) acts.push(call("Sign Out", "", "DELETE", "/sign-in"));
      else acts.push(call("Sign In", "accent", "POST", "/sign-in"));
    }
    if (asked && (asked.url || asked.code || asked.needs_code)) {
      more = h("form", { class: "pedit stack signin" });
      if (asked.url) put(more, h("p", {}, ["Open ", h("a", { href: asked.url, target: "_blank", rel: "noopener noreferrer", text: asked.url }), " and sign in with your account."]));
      if (asked.code) put(more, h("p", {}, ["Then enter this code there: ", h("b", { text: asked.code })]));
      if (asked.needs_code) {
        const code = input({ placeholder: "The code the page shows", required: true });
        put(more, h("div", { class: "row" }, [code, h("button", { class: "btn accent", text: "Send Code" })]));
        more.onsubmit = (e) => {
          e.preventDefault();
          act(async () => {
            await api("POST", "/api/v1/riveting/engines/" + p.id + "/sign-in/code", { code: code.value.trim() });
            SIGNING[p.id] = Object.assign({}, asked, { needs_code: false });
          });
        };
      } else more.onsubmit = (e) => e.preventDefault();
    }
    const r = row("spark", p.name, p.installed && p.signed_in && !busy ? chip(svc ? "Key saved" : "Signed in", "ok") : null, sub, acts, more);
    if (p.installed && svc) serviceModels(r, p, svc);
    else if (p.installed && (p.models || []).length) modelSwitches(r, p);
    return r;
  })));
};

// Under an installed provider: "Models · 4 of 5 on", opening a switch for each model. A model
// that's off is offered in no picker; the server says which one can't be turned off, and why.
function modelSwitches(r, p) {
  const open = !!MODELS_OPEN[p.id];
  const on = p.models.filter((m) => m.on !== false).length;
  const fold = h("button", { type: "button", class: "rv-fold small", "aria-expanded": String(open), html: I(open ? "down" : "next", "sm") + "Models · " + on + " of " + p.models.length + " on", onclick: () => ((MODELS_OPEN[p.id] = !open), showPage()) });
  put(r.querySelector(".grow"), h("span", { class: "block" }, fold));
  if (!open) return;
  const set = (m, want) => act(() => api("PUT", "/api/v1/riveting/engines/" + p.id + "/models/" + encodeURIComponent(m.id), { on: want }));
  put(r, h("div", { class: "pmodels", role: "group", "aria-label": p.name + " models" }, p.models.map((m) => {
    const lit = m.on !== false;
    const sw = switchBtn(lit, m.name, (want) => set(m, want), !full() || (lit && !!m.locked));
    if (lit && m.locked) sw.title = m.locked;
    return h("div", { class: "pmodel" }, [h("span", { class: "grow" }, [m.name, m.older ? h("span", { class: "muted small", text: " · older" }) : null]), sw]);
  })));
}

// Under OpenCode: who is paid, and the person's key for its model service. The key goes to the
// server once, which seals it and never sends it back.
function serviceKey(svc) {
  const st = (SERVICE[svc.id] = SERVICE[svc.id] || {});
  const path = "/api/v1/riveting/services/" + svc.id + "/key";
  const box = h("form", { class: "pedit stack signin" }, h("p", { class: "muted small", text: "You pay " + svc.name + " for what your Rivets use, at its prices. Nothing goes through Rivetsoft." }));
  box.onsubmit = (e) => e.preventDefault();
  if (svc.key) {
    const acts = full() ? [btn("Test", "", () => act(async () => (st.test = await api("POST", path + "/test")))), btn("Remove Key", "ghost", () => act(async () => ((st.test = null), await api("DELETE", path))))] : null;
    put(box, h("div", { class: "row" }, [h("span", { class: "grow", text: "Your " + svc.name + " key is sealed on this server." }), acts]));
    if (st.test) put(box, h("p", { class: st.test.ok ? "small" : "err", role: "status", text: st.test.sentence }));
  } else if (full()) {
    const key = input({ type: "password", placeholder: "Your " + svc.name + " key", required: true, "aria-label": svc.name + " key" });
    put(box, h("div", { class: "row" }, [key, h("button", { class: "btn accent", text: "Save Key" })]), h("p", { class: "muted small", text: "The server seals the key and never shows it again." }));
    box.onsubmit = (e) => {
      e.preventDefault();
      const value = key.value.trim();
      key.value = "";
      st.test = null;
      if (value) act(() => api("PUT", path, { key: value }));
    };
  } else put(box, h("p", { class: "muted small", text: "Add your " + svc.name + " key from a paired computer." }));
  return box;
}

// Under OpenCode: "Models · 2 on", opening the service's whole list with a search. Every model
// is off until the person turns it on; the ones on come first. Each says what the service
// charges, and one that can't call tools says so.
function serviceModels(r, p, svc) {
  const st = (SERVICE[svc.id] = SERVICE[svc.id] || {});
  const open = !!MODELS_OPEN[p.id];
  const fold = h("button", { type: "button", class: "rv-fold small", "aria-expanded": String(open), html: I(open ? "down" : "next", "sm") + "Models · " + (p.models || []).length + " on", onclick: () => ((MODELS_OPEN[p.id] = !open), showPage()) });
  put(r.querySelector(".grow"), h("span", { class: "block" }, fold));
  if (!open) return;
  const path = "/api/v1/riveting/services/" + svc.id + "/models";
  const box = h("div", { class: "pmodels", role: "group", "aria-label": svc.name + " models" });
  put(r, box);
  const load = async (fresh) => {
    try {
      st.models = (await api("GET", path + (fresh ? "?fresh=1" : ""))).models;
      st.error = "";
    } catch (e) {
      if (e.status === 401) return signedOut();
      st.error = e.message;
    }
    if (S.tab === "prefs" && S.page === "providers") showPage();
  };
  if (!st.models && !st.error) {
    put(box, h("p", { class: "muted small", role: "status", text: "Getting " + svc.name + "'s models…" }));
    load(false);
    return;
  }
  if (!st.models) return put(box, h("p", { class: "err", role: "alert", text: st.error }), h("div", {}, btn("Try Again", "", () => ((st.error = ""), showPage()))));
  const set = (m, want) => act(async () => {
    await api("PUT", path, { id: m.id, on: want });
    st.models = (await api("GET", path)).models;
  });
  const rows = h("div", { class: "pmlist" });
  const draw = () => {
    const words = (st.search || "").toLowerCase().split(/\s+/).filter(Boolean);
    const hit = st.models.filter((m) => words.every((w) => (m.name + " " + m.id).toLowerCase().includes(w)));
    const shown = [...hit.filter((m) => m.on), ...hit.filter((m) => !m.on)].slice(0, SERVICE_ROWS);
    rows.replaceChildren();
    put(rows, shown.map((m) => {
      const sw = switchBtn(m.on, m.name, (want) => set(m, want), !full() || (m.on && !!m.locked));
      if (m.on && m.locked) sw.title = m.locked;
      const no_tools = m.tools ? null : h("span", { class: "chip warn", text: "No tools", title: "It can't call tools, so it isn't for a Rivet with a computer or integrations." });
      return h("div", { class: "pmodel" }, [h("span", { class: "grow" }, [m.name, no_tools ? " " : null, no_tools, h("span", { class: "sub block", text: m.price })]), sw]);
    }));
    if (!hit.length) put(rows, h("p", { class: "muted small", text: "No model matches. Try fewer words." }));
    else if (hit.length > shown.length) put(rows, h("p", { class: "muted small", text: "Showing " + shown.length + " of " + hit.length + ". Search to find the rest." }));
  };
  const search = input({ type: "search", placeholder: "Search " + st.models.length + " models", value: st.search || "", "aria-label": "Search " + svc.name + "'s models" });
  search.oninput = () => ((st.search = search.value), draw());
  put(box, h("div", { class: "row pmsearch" }, [search, btn("Refresh", "ghost", () => load(true))]), rows);
  draw();
}

// A list of things made for another app or browser, each revoked from a computer after a
// second click.
function revocable(items, o) {
  return list(items.map((p) => {
    const key = o.key + ":" + p.id;
    const sure = P.sure === key;
    const r = row(o.icon, sure ? o.ask(p) : p.name, null, sure ? o.then(p) : "Made " + ago(p.created) + " · " + (p.last_used ? "used " + ago(p.last_used) : "not used yet"), full() ? sureBtn(key, "Revoke", o.button, () => api("DELETE", o.path(p))) : null);
    if (sure) r.classList.add("sure");
    return r;
  }));
}

// Calendars and contacts: where other apps sign in, and their app passwords. Rivet Calendar on a
// paired computer needs none.
PAGES.dav = async (box) => {
  const { app_passwords } = await api("GET", "/api/v1/app-passwords");
  put(box, intro("", "Calendar and contacts apps, DAVx5 and Thunderbird sign in at " + location.origin + "/dav with your name and an app password. Rivet Calendar on a paired computer needs none: add a Burrow Bubble account in it.", full() ? btn("", "", () => ((P.form = "pw"), (P.made = null), showPage()), { html: I("plus") + "Make an App Password" }) : null));
  if (P.form === "pw") {
    const name = input({ placeholder: "iPhone Calendar", required: true });
    put(box, form("Make an app password", "One for each app, so you can revoke one without the others.", [field("App", name)], "Make Password", async () => {
      P.made = { kind: "pw", v: await api("POST", "/api/v1/app-passwords", { name: name.value }) };
    }));
  }
  if (P.made && P.made.kind === "pw") put(box, made("App password", "For " + P.made.v.name, "Type these into the app's CalDAV or CardDAV account. The password is shown this once.", [creds([["Server", location.origin + "/dav"], ["User name", P.made.v.user], ["Password", P.made.v.password]])]));
  put(box, revocable(app_passwords, { key: "pw", icon: "key", button: "Revoke Password", ask: (p) => "Revoke the password for " + p.name + "?", then: (p) => p.name + " is signed out at once and needs a new password to sync again.", path: (p) => "/api/v1/app-passwords/" + p.id }));
};

// The start page: the bookmarks Rivet Bookmarks syncs, as a home page, and links for browsers
// that aren't paired.
PAGES.start = async (box) => {
  const { start_links } = await api("GET", "/api/v1/start-links");
  put(box, intro("", "Rivet Bookmarks keeps your bookmarks here once its Sync bookmarks switch is on. A paired browser opens them at " + location.origin + "/start; any other needs a link.", [h("a", { class: "btn", href: "/start", target: "_blank", rel: "noopener", text: "Open Start Page" }), full() ? btn("", "", () => ((P.form = "sl"), (P.made = null), showPage()), { html: I("plus") + "Make a Link" }) : null]));
  if (P.form === "sl") {
    const name = input({ placeholder: "Work laptop", required: true });
    put(box, form("Make a start page link", "For a browser that isn't paired, such as one at work. Anyone with the link sees your bookmarks but can't change them.", [field("Browser", name)], "Make Link", async () => {
      P.made = { kind: "sl", v: await api("POST", "/api/v1/start-links", { name: name.value }) };
    }));
  }
  if (P.made && P.made.kind === "sl") put(box, made("Start page link", "For " + P.made.v.name, "Set it as that browser's home page. The link is shown this once.", [h("p", { class: "link secret", text: location.origin + P.made.v.path })]));
  put(box, revocable(start_links, { key: "sl", icon: "link", button: "Revoke Link", ask: (p) => "Revoke the link for " + p.name + "?", then: (p) => p.name + " stops showing your start page at once.", path: (p) => "/api/v1/start-links/" + p.id }));
};

// What an agent may be given, as the person reads it.
const RIGHT_NAMES = { notes: "Notes", read: "Read", change: "Change" };

// Checkboxes for each app's rights, all unchecked, in a grid: Notes  [ ] Read  [ ] Change.
function rightsBoxes(rights) {
  const box = h("div", { class: "rights" });
  for (const a of [...new Set(rights.map((r) => r.split(":")[0]))]) {
    put(box, h("span", { class: "ttl", text: RIGHT_NAMES[a] || a }));
    for (const kind of ["read", "change"]) {
      const l = h("label", { class: "check" }, [h("input", { type: "checkbox", value: a + ":" + kind }), RIGHT_NAMES[kind]]);
      l.hidden = !rights.includes(a + ":" + kind);
      put(box, l);
    }
  }
  return box;
}
const ticked = (box) => [...box.querySelectorAll("input:checked")].map((i) => i.value);

// AI agents: the switch, the agents let in, and tokens made by hand.
// AI access: what AI may read, for each app and each vault, calendar, address book and bookmark
// group, then the AI agents let in through /mcp. The server keeps the switches with the items
// and checks them on every read, so this page only shows and changes them.
const AI_APPS = [
  ["notes", "Notes", "note", "folder"],
  ["calendar", "Calendars", "cal", "cal"],
  ["contacts", "Contacts", "people", "people"],
  ["bookmarks", "Bookmarks", "globe", "globe"],
];

function aiRows(state, app, icon) {
  const sw = state.apps[app] || { on: false };
  const off = full() ? null : "Change this on a computer.";
  const rows = [row("spark", "Allow AI providers to access my data", null, off, switchBtn(sw.on, "Allow AI providers to access my data", (on) => act(() => api("PUT", "/api/v1/ai/" + app, { on })), !full()))];
  for (const it of state.items[app] || []) {
    if (it.memories) {
      rows.push(row(icon, it.name, null, "Your Rivets always read their memories here. AI agents never do.", switchBtn(true, "AI can read " + it.name, () => {}, true)));
      continue;
    }
    rows.push(row(icon, it.name || "Bookmarks", it.ai ? null : chip("Hidden from AI"), null, switchBtn(it.ai, "AI can read " + (it.name || "Bookmarks"), (on) => act(() => api("PUT", "/api/v1/ai/" + app + "/" + encodeURIComponent(it.id), { on })), !full())));
  }
  return rows;
}

PAGES.agents = async (box) => {
  const [state, got] = await Promise.all([api("GET", "/api/v1/ai"), api("GET", "/api/v1/agents")]);
  put(box, intro("", "Your Rivets and the AI agents you let in read only what's turned on here."));
  AI_APPS.forEach(([app, label, , icon], n) => {
    if (!(state.items[app] || []).length) return;
    put(box, heading(label, n), list(aiRows(state, app, icon)));
  });
  put(box, intro("AI agents", "Agents such as Claude or ChatGPT reach what's turned on above through " + location.origin + "/mcp, each with only what you tick.", full() ? btn("", "", () => ((P.form = "ag"), (P.made = null), showPage()), { html: I("plus") + "Make an Agent Token" }) : null, 1));
  if (P.form === "ag") {
    const name = input({ placeholder: "Claude Code", required: true });
    const rights = rightsBoxes(got.rights);
    put(box, form("Make an agent token", "For an agent that can't sign in, such as a script. Anyone with the token can do what you tick here.", [field("Agent", name), rights], "Make Token", async () => {
      P.made = { kind: "ag", v: await api("POST", "/api/v1/agents", { name: name.value, rights: ticked(rights) }) };
    }));
  }
  if (P.made && P.made.kind === "ag") put(box, made("Agent token", "For " + P.made.v.name, "Give the agent this address, with the token as a Bearer header. The token is shown this once.", [creds([["Address", P.made.v.url], ["Token", P.made.v.token]])]));
  if (got.agents.length) put(box, heading("Agents let in", 1));
  put(box, revocable(got.agents.map((a) => Object.assign({}, a, { label: a.name, name: a.name + " · " + a.rights.map((r) => (RIGHT_NAMES[r.split(":")[0]] || r) + " " + RIGHT_NAMES[r.split(":")[1]].toLowerCase()).join(", ") })), { key: "ag", icon: "key", button: "Forget Agent", ask: (a) => "Forget " + a.label + "?", then: (a) => a.label + " can't use your data any more, and needs to sign in again.", path: (a) => "/api/v1/agents/" + a.id }));
};

// Integrations: what the Rivets reach outside Burrow Bubble, from the desktop's own library. A key
// goes up once and is kept sealed on the server; the page is never sent one back.
const INT_HOW = { api_key: "API key", none: "No key", oauth: "Sign in", mcp_oauth: "Sign in" };

// Signs in to an added integration in this tab: the sign-in page comes back to the Integrations
// page when it's done.
async function integrationSignIn(id) {
  const { url } = await api("POST", "/api/v1/integrations/" + encodeURIComponent(id) + "/sign-in");
  location.assign(url);
}

function integrationRow(x, e, keys, ap) {
  const isAp = x.source === "activepieces";
  const needsKey = e && e.key && !e.asks_address && !x.key && !x.key_ref;
  const needsSignIn = isAp && !x.key;
  let sub = x.who === "all" ? "Every Rivet" : x.rivets.length === 1 ? "1 Rivet" : x.rivets.length + " Rivets";
  const keyWords = e && e.key.split(" ").map((w) => (/[A-Z].*[A-Z]/.test(w) ? w : w.toLowerCase())).join(" ");
  if (!x.runs_here) sub = "Added on a computer, and used by Rivets there. It signs in, so it can't run here yet.";
  else if (needsKey) sub = keys ? "Needs its " + keyWords + " before a Rivet can use it." : "Needs its " + keyWords + ", and this server can't keep keys.";
  else if (needsSignIn) sub = keys ? "Sign in to Activepieces before a Rivet can use it." : "Needs a sign-in, and this server can't keep one.";
  else if (isAp && e) sub = e.note;
  const tag = !x.runs_here ? chip("On a computer") : needsKey ? chip("Needs a key", "warn") : needsSignIn ? chip("Needs a sign-in", "warn") : null;
  const acts = [];
  if (full() && x.runs_here && e && e.key && keys && P.sure !== "int:" + x.id) acts.push(btn(x.key ? "Change Key" : "Add Key", needsKey ? "accent" : "", () => ((P.form = "key:" + x.id), (P.sure = ""), showPage())));
  if (isAp && ap && P.sure !== "int:" + x.id) acts.push(h("a", { class: "btn", href: ap.url, target: "_blank", rel: "noopener", text: "Open Activepieces" }));
  if (full() && isAp && keys && P.sure !== "int:" + x.id) acts.push(btn(x.key ? "Sign In Again" : "Sign In", needsSignIn ? "accent" : "", () => act(() => integrationSignIn(x.id))));
  if (full()) acts.push(sureBtn("int:" + x.id, "Remove", "Remove " + x.name, () => api("DELETE", "/api/v1/integrations/" + encodeURIComponent(x.id))));
  const more = full() && x.runs_here && P.sure !== "int:" + x.id ? h("div", { class: "setrow" }, [h("span", { class: "grow sub", text: "Ask me before a change" }), switchBtn(x.changes === "ask", "Ask me before a change", (on) => act(() => api("PATCH", "/api/v1/integrations/" + encodeURIComponent(x.id), { changes: on ? "ask" : "allow" })))]) : null;
  return row(intTile(x.tile), P.sure === "int:" + x.id ? "Remove " + x.name + "?" : x.name, tag, P.sure === "int:" + x.id ? "Your Rivets can't reach it any more, and its key is deleted from this server." : sub, acts, more);
}

PAGES.integrations = async (box) => {
  // Composio's library or one of its apps, in place of the page.
  if (CP.view) {
    if ((await composioSection(box)).shown) return;
    box.replaceChildren();
  }
  const got = await api("GET", "/api/v1/integrations");
  const entries = Object.fromEntries(got.catalog.map((e) => [e.id, e]));
  put(box, intro("", "What your Rivets on this server can reach: they use each one through their tools, and ask you before a change."));
  if (got.key_problem) put(box, h("div", { class: "banner", role: "alert" }, [h("span", { html: I("lock") }), h("div", { class: "grow", text: got.key_problem }), full() && got.keys ? sureBtn("forget-keys", "Forget Old Keys", "Forget Every Key", () => api("DELETE", "/api/v1/integration-keys")) : null]));
  else if (!got.keys) put(box, h("div", { class: "banner", role: "status", html: I("info") + '<div class="grow">This server can\'t keep keys, because its owner hasn\'t set BURROW_BUBBLE_SECRET_KEY. Integrations without a key still work.</div>' }));
  const ap = got.activepieces;
  if (ap && !ap.up) put(box, h("div", { class: "banner", role: "alert" }, [h("span", { html: I("info") }), h("div", { class: "grow", text: "Activepieces isn't answering at " + ap.url + ", so your Rivets can't use it. Its owner can check that it's running." })]));
  const keyFor = P.form.startsWith("key:") && got.added.find((x) => "key:" + x.id === P.form);
  if (keyFor) {
    const e = entries[keyFor.entry];
    const key = input({ type: "password", placeholder: e.key, required: true });
    put(box, form([intTile(e.tile), e.key + " for " + keyFor.name], e.key_help, [field(e.key, key, "Saved on your Burrow, encrypted. Your Rivets never see it, and it isn't in any chat.")], "Save Key", () => api("PUT", "/api/v1/integrations/" + encodeURIComponent(keyFor.id) + "/secret", { key: key.value })));
  }
  const adding = P.form.startsWith("add:") && entries[P.form.slice(4)];
  if (adding) {
    const name = input({ placeholder: "Home Assistant", required: true });
    const address = input({ type: "url", placeholder: "https://", required: true });
    put(box, form([intTile(adding.tile), "Add " + adding.name], adding.about, [field("Name", name), field("Address", address, "The MCP server's address, starting with https://.")], "Add Integration", async () => {
      const x = await api("POST", "/api/v1/integrations", { entry: adding.id, name: name.value, address: address.value });
      if (adding.key && got.keys) setTimeout(() => ((P.form = "key:" + x.id), showPage()));
    }));
  }
  // Composio's apps come first: they are most of what there is to connect. Apps connected
  // through the server's Composio are listed there, not under Added.
  const cp = await composioSection(box);
  const added = got.added.filter((x) => x.source !== "composio-app");
  if (added.length) put(box, heading("Added", 1));
  put(box, list(added.map((x) => integrationRow(x, entries[x.entry], got.keys, ap))));
  await computerTools(box);
  // Composio is the owner's one key for the server (cp.known), so nobody adds it with a key of
  // their own. A server from before that still offers it. With the key, an app Composio has
  // shows once, as Composio's (cp.covered).
  const free = got.catalog.filter((e) => e.here && (e.asks_address || !got.added.some((x) => x.entry === e.id)) && !(cp.known && e.id === "composio") && !cp.covered.includes(e.id));
  if (free.length) put(box, heading("Library", 2));
  put(box, list(free.map((e) => row(intTile(e.tile), e.name, chip(INT_HOW[e.auth] || ""), e.about, full() ? btn("Add", "", () => act(async () => {
    if (e.asks_address) return (P.form = "add:" + e.id);
    const x = await api("POST", "/api/v1/integrations", { entry: e.id });
    if (e.engine === "activepieces" && got.keys) return integrationSignIn(x.id);
    if (e.key && got.keys) P.form = "key:" + x.id;
  })) : null))));
  put(box, intro("", full() ? "Integrations you sign in to, such as Google Calendar, are added in Riveting on a computer, and work for the Rivets there." : "Add and change integrations on a computer."));
};

// Activity: who did what on the server, never what anyone wrote.
PAGES.activity = async (box) => {
  put(box, intro("", manages() ? "Who did what on this server in the last 90 days: devices, invites, people and access, never what anyone wrote." : "What you and your devices did on this server in the last 90 days."));
  const { audit } = await api("GET", "/api/v1/audit");
  // Ids mean nothing to a person, so a line about one says only what happened.
  put(box, list((P.auditAll ? audit : audit.slice(0, 12)).map((a) => {
    const detail = /^[0-9a-f]{32}$/.test(a.detail) ? "" : a.detail;
    return row("clock", (a.person || "Someone") + " " + a.action + (detail ? ": " + detail : ""), null, (a.device ? a.device + " · " : "") + ago(a.at), null);
  })));
  if (!P.auditAll && audit.length > 12) put(box, h("div", { class: "ends pad-x" }, btn("Show All", "ghost", () => ((P.auditAll = true), showPage()))));
};

// Look: a preview, then Colors (where they come from: the apps on your computer, a computer's
// desktop, a palette, or an accent and a surface; and light or dark), Text, Layout, Style and
// Motion. Every change shows at once, here and on the person's other devices unless this one
// keeps a look of its own. An option nobody has chosen changes nothing.
PAGES.look = async (box) => {
  const ch = RivetLook.choice();
  const html = document.documentElement;
  const store = (k, v) => {
    try {
      if (v == null || v === "") localStorage.removeItem(k);
      else localStorage.setItem(k, typeof v === "string" ? v : JSON.stringify(v));
    } catch (e) {}
    RivetLook.apply();
  };
  // Keeps a change, draws the page again, and sends the look to the person's other devices.
  const keep = (k, v) => {
    store(k, v);
    showPage();
    sendLook();
  };
  const now = () => ({ source: ch.source, palette: ch.palette, accent: ch.accent, secondary: ch.secondary, tertiary: ch.tertiary, surface_dark: ch.surface_dark, surface_light: ch.surface_light, tint: ch.tint, desktop: ch.desktop });
  const colors = (change) => keep("burrow-bubble-colors", Object.assign(now(), change));
  const read = (k) => {
    try {
      return localStorage.getItem(k) || "";
    } catch (e) {
      return "";
    }
  };
  const seg = (label, opts, on, go) => h("div", { class: "seg", role: "group", "aria-label": label }, opts.map(([value, text]) => h("button", { type: "button", "aria-pressed": String(on === value), text, onclick: () => go(value) })));
  const setrow = (title, control, cls) => h("div", { class: "setrow " + (cls || "") }, [h("div", { class: "grow ttl", text: title }), control]);
  const accentName = (c) => (RIVET_ACCENTS.find((a) => a.color === (c || "").toLowerCase()) || { name: "" }).name;
  const dark = html.dataset.theme === "dark";
  const retro = html.dataset.look === "retro";
  // Look's other options: one is kept only once it's chosen, and choosing the usual forgets it.
  const o = RivetLook.options();
  const optsWith = (k, v) => {
    const all = recall("burrow-bubble-options") || {};
    if (v === "" || v == null) delete all[k];
    else all[k] = v;
    return Object.keys(all).length ? all : null;
  };
  const opt = (k, v) => keep("burrow-bubble-options", optsWith(k, v));
  const pickOne = (title, k, list, sub) => h("div", { class: "setrow wrap" }, [h("div", { class: "grow" }, [h("div", { class: "ttl", text: title })].concat(sub ? [h("div", { class: "sub", text: sub })] : [])), seg(title, list, o[k], (v) => opt(k, v))]);

  // Swatches to choose one color from: each { name, color, value, auto }, then any color. A
  // swatch marked auto shows the color that's made when none is chosen.
  const swatches = (label, list, on, key) => {
    const known = list.some((s) => s.value === on);
    const pick = h("input", { type: "color", "aria-label": label + ": any color", title: "Any color", value: on || list[0].color });
    // While the picker is open the page isn't drawn again, which would close it.
    pick.oninput = () => store("burrow-bubble-colors", Object.assign(now(), { [key]: pick.value }));
    pick.onchange = () => colors({ [key]: pick.value });
    const any = h("label", { class: "swatch any" + (known ? "" : " on") }, pick);
    if (!known) any.style.setProperty("--c", on);
    return h("div", { class: "swatches", role: "radiogroup", "aria-label": label }, list.map((s) => {
      const b = h("button", { type: "button", class: "swatch" + (s.auto ? " auto" : "") + (s.rim ? " rim" : ""), role: "radio", "aria-checked": String(s.value === on), "aria-label": s.name, title: s.name, onclick: () => colors({ [key]: s.value }) });
      b.style.setProperty("--c", s.color);
      return b;
    }).concat(any));
  };
  const accents = RIVET_ACCENTS.map((a) => ({ name: a.name, color: a.color, value: a.color }));

  // The colors as they're used: each surface a step above the last with text on it, and on the
  // top one a button in each of the three colors.
  const level = (name, cls, inner) => h("div", { class: "lp " + cls }, [h("div", { class: "lp-words" }, [h("span", { class: "lp-n", text: name }), h("span", { class: "lp-t", text: "Text" }), h("span", { class: "lp-m", text: "Muted" })]), inner]);
  const pill = (cls, text) => h("span", { class: "lp-btn " + cls, text });
  const top = h("div", { class: "lp lp-pop" }, [
    h("div", { class: "lp-words" }, [h("span", { class: "lp-n", text: "Pop-up" })]),
    h("div", { class: "lp-row" }, [pill("a", "Primary"), pill("b", "Secondary"), pill("c", "Tertiary")]),
    h("div", { class: "lp-row" }, [pill("o", "Button"), h("span", { class: "switch", "aria-checked": "true" }, h("span")), h("span", { class: "lp-link", text: "A link" }), h("span", { class: "chip accent", text: "Tag" })]),
  ]);
  put(box, intro("", guest() || lookOwn() ? "How Burrow Bubble looks on this device." : "How Burrow Bubble looks on your devices."));
  // Two lines of a chat, so faces, bubbles, rows, corners and text show as they're changed.
  const sample = { name: "Nova", face: { color: "#e07aab" } };
  const talk = h("div", { class: "conv lp-talk", html: '<div class="ln them">' + face(sample, true) + '<div class="body"><div class="who">Nova</div><div class="bub">The train is booked for Friday.</div></div></div><div class="ln me"><div class="body"><div class="bub">Thanks. Two seats?</div></div></div>' });
  if (o.bubbles === "rivet") {
    talk.style.setProperty("--mine", sample.face.color);
    talk.style.setProperty("--on-mine", RivetLook.onFill(sample.face.color));
  }
  put(box, h("div", { class: "lookprev", role: "img", "aria-label": "The look as it's used" }, [level("Base", "lp-base", level("Card", "lp-card", level("Panel", "lp-panel", top))), talk]));

  // Where the colors come from, and a line on what that gives.
  const APP = { "rivet-notes": "Rivet Notes", "rivet-edit": "Rivet Edit", "rivet-terminal": "Rivet Terminal" };
  const s = ch.synced;
  const parts = [s.theme === "light" ? "light" : s.theme === "dark" ? "dark" : "", s.style === "retro" ? "Retro" : s.style === "modern" ? "Modern" : "", s.accent ? (accentName(s.accent) ? "a " + accentName(s.accent).toLowerCase() + " accent" : "its own accent") : ""].filter(Boolean);
  const desktops = Object.entries(ch.desktops).filter(([, d]) => d && d.colors).sort((a, b) => String(a[1].name).localeCompare(String(b[1].name)));
  const on = ch.source === "desktop" ? "desktop:" + ch.desktop : ch.source;
  const note = {
    computer: ch.has ? "As " + (APP[s.app] || "Rivet") + " on your computer: " + parts.join(", ") + "." : "Turn on Sync settings with Burrow Bubble in Rivet Notes, Rivet Edit or Rivet Terminal to use their look here.",
    desktop: "The colors of that computer's desktop. They change here when its wallpaper does.",
    palette: "The color schemes every Rivet app offers. Each sets light or dark too.",
    accent: "Light or dark, an accent and a surface color.",
  }[ch.source];
  const sources = [["computer", "From Your Computer"]].concat(desktops.map(([id, d]) => ["desktop:" + id, "Follow " + d.name + "’s Desktop"]), [["palette", "A Palette"], ["accent", "An Accent"]]);
  const choose = (v) => {
    if (v.startsWith("desktop:")) return colors({ source: "desktop", desktop: v.slice(8) });
    colors({ source: v, palette: v === "palette" ? ch.palette || { name: RIVET_SCHEMES[0].name, dark: RIVET_SCHEMES[0].dark, colors: RIVET_SCHEMES[0].colors } : ch.palette });
  };
  const rows = [h("div", { class: "setrow stack-row" + (sources.length > 3 ? " tall" : "") }, [h("div", { class: "ttl", text: "Colors" }), seg("Colors", sources, on, choose), h("p", { class: "pnote", text: note })])];
  if (ch.source === "accent" || (ch.source === "computer" && !s.theme)) {
    const theme = read("burrow-bubble-theme");
    rows.push(h("div", { class: "setrow wrap" }, [h("div", { class: "grow" }, [h("div", { class: "ttl", text: "Light or dark" }), h("div", { class: "sub", text: theme === "schedule" ? "Light and dark at the times you set." : theme ? "" : "Auto follows this device." })]), seg("Light or dark", [["", "Auto"], ["light", "Light"], ["dark", "Dark"], ["schedule", "Schedule"]], theme, (v) => keep("burrow-bubble-theme", v))]));
    if (theme === "schedule") {
      const time = (label, k) => {
        const t = h("input", { type: "time", class: "input time", "aria-label": label, value: o[k] });
        t.onchange = () => t.value && opt(k, t.value);
        return h("label", { class: "timed" }, [h("span", { text: label }), t]);
      };
      rows.push(setrow("Times", h("div", { class: "times" }, [time("Light from", "light_at"), time("Dark from", "dark_at")]), "wrap"));
    }
  }
  if (ch.source === "accent") {
    const accent = ch.accent || "#d53f8c";
    const made = RivetLook.madeRoles(accent);
    rows.push(setrow("Accent", swatches("Accent", accents, accent, "accent"), "wrap"));
    for (const [i, key, label] of [[0, "secondary", "Secondary"], [1, "tertiary", "Tertiary"]]) rows.push(setrow(label, swatches(label, [{ name: "From the accent", color: made[i], value: "", auto: true }].concat(accents), ch[key], key), "wrap"));
    const usual = RivetLook.USUAL[dark ? 0 : 1];
    const key = dark ? "surface_dark" : "surface_light";
    rows.push(setrow("Surface", swatches("Surface", RIVET_SURFACES[dark ? "dark" : "light"].map((x) => ({ name: x.name, color: x.color || usual, value: x.color || "", rim: true })), ch[key], key), "wrap"));
    rows.push(setrow("Tint the surface with the accent", switchBtn(ch.tint, "Tint the surface with the accent", (v) => colors({ tint: v }))));
  }
  put(box, h("div", { class: "boxed" }, rows));
  if (ch.source === "palette") palettes();

  put(box, intro("Text", ""));
  put(box, h("div", { class: "boxed" }, [
    pickOne("Text size", "size", [["s", "Small"], ["", "Default"], ["l", "Large"], ["xl", "Larger"]]),
    pickOne("Font", "font", [["", "Rivet’s"], ["system", "This Device’s"]]),
    pickOne("Notes’ text", "note_font", [["", "As the App"], ["mono", "Mono"], ["serif", "Serif"]]),
  ]));

  put(box, intro("Layout", ""));
  const round = h("input", { type: "range", class: "range", min: "0", max: "2", step: "0.25", value: String(o.round), "aria-label": "Corners" });
  // While the slider is held the page isn't drawn again, which would let go of it.
  round.oninput = () => store("burrow-bubble-options", optsWith("round", Number(round.value) === 1 ? "" : Number(round.value)));
  round.onchange = () => opt("round", Number(round.value) === 1 ? "" : Number(round.value));
  put(box, h("div", { class: "boxed" }, [
    pickOne("Rows", "density", [["", "Comfortable"], ["compact", "Compact"]], "Lists, chat, Todos and Notes."),
    pickOne("Reading width", "width", [["narrow", "Narrow"], ["", "Medium"], ["full", "Full"]], "How wide notes and a chat run in a wide window."),
    h("div", { class: "setrow wrap" }, [h("div", { class: "grow" }, [h("div", { class: "ttl", text: "Corners" }), h("div", { class: "sub", text: "Square to round." })]), round]),
  ]));

  put(box, intro("Style", ""));
  const style = [];
  if (!(ch.source === "computer" && s.style)) style.push(setrow("Style", seg("Style", [["modern", "Modern"], ["retro", "Retro"]], retro ? "retro" : "modern", (v) => keep("burrow-bubble-look", v))));
  if (retro) style.push(pickOne("Retro", "retro", [["", "Calm"], ["loud", "Loud"]], o.retro === "loud" ? "Ink outlines, hard shadows and stickers everywhere." : "Quiet borders, with stickers kept for a few accents."));
  style.push(pickOne("Chat", "chat", [["", "Bubbles"], ["flat", "Flat"]], o.chat === "flat" ? "Lines one under another, like a transcript." : ""));
  style.push(pickOne("Your messages", "bubbles", [["", "Accent"], ["rivet", "Rivet’s Color"]], o.bubbles === "rivet" ? "In a room, they keep the accent." : ""));
  style.push(pickOne("Rivets’ faces", "faces", [["", "Pictures"], ["initials", "Initials"]], o.faces === "initials" ? "Each Rivet’s initial on its color." : ""));
  // Behind Home: nothing, a pattern, or a picture of the person's own, which the server keeps for
  // their devices. A guest has no server of their own to keep one on. Choosing Picture with none
  // yet opens the file chooser, and the choice is made once the picture is kept.
  const file = h("input", { type: "file", accept: "image/png,image/jpeg,image/webp", hidden: true, "aria-label": "Home’s picture" });
  file.onchange = async () => {
    const f = file.files[0];
    if (!f) return;
    if (!["image/png", "image/jpeg", "image/webp"].includes(f.type)) return toast("Home’s picture can be a PNG, JPEG or WebP file.");
    if (f.size > 16 * 1024 * 1024) return toast("That picture is over 16 MB. Choose a smaller one.");
    let res;
    try {
      res = await fetch("/api/v1/look/picture", { method: "PUT", credentials: "same-origin", headers: { "Content-Type": f.type }, body: f });
    } catch (e) {
      return toast("Burrow Bubble isn’t reachable. Check your connection, then try again.");
    }
    const kept = await res.json().catch(() => ({}));
    if (!res.ok) return toast(kept.error || "The server couldn’t keep that picture (" + res.status + ").");
    keep("burrow-bubble-options", Object.assign(recall("burrow-bubble-options") || {}, { pattern: "picture", picture: kept.stamp }));
  };
  const behind = [["", "Plain"], ["rays", "Rays"], ["dots", "Dots"]].concat(guest() ? [] : [["picture", "Picture"]]);
  style.push(h("div", { class: "setrow wrap" }, [h("div", { class: "grow ttl", text: "Behind Home" }), file, seg("Behind Home", behind, o.pattern === "picture" && !o.picture ? "" : o.pattern, (v) => (v === "picture" && !o.picture ? file.click() : opt("pattern", v)))]));
  if (o.pattern === "picture" && o.picture && !guest()) {
    const removePicture = async () => {
      await api("DELETE", "/api/v1/look/picture/" + o.picture).catch((e) => {
        if (e.status !== 404) throw e;
      });
      const all = recall("burrow-bubble-options") || {};
      for (const k of ["pattern", "picture", "dim"]) delete all[k];
      keep("burrow-bubble-options", Object.keys(all).length ? all : null);
    };
    style.push(h("div", { class: "setrow wrap" }, [
      h("img", { class: "hp-thumb", src: "/api/v1/look/picture/" + o.picture, alt: "" }),
      h("div", { class: "grow" }, [h("div", { class: "ttl", text: "Your picture" }), h("div", { class: "sub", text: "Kept on your server and shown only to you." })]),
      h("div", { class: "hp-acts" }, [btn("Change…", "", () => file.click()), btn("Remove", "", () => removePicture().catch((e) => toast(e.message)))]),
    ]));
    const dim = h("input", { type: "range", class: "range", min: "0", max: "80", step: "5", value: String(o.dim), "aria-label": "Dim the picture" });
    // While the slider is held the page isn't drawn again, which would let go of it.
    // Kept as a word when it's none, since an option that's empty is one nobody chose.
    const dimmed = () => (Number(dim.value) === 30 ? "" : String(Number(dim.value)));
    dim.oninput = () => store("burrow-bubble-options", optsWith("dim", dimmed()));
    dim.onchange = () => opt("dim", dimmed());
    style.push(setrow("Dim the picture", dim, "wrap"));
  }
  put(box, h("div", { class: "boxed" }, style));

  put(box, intro("Motion", ""));
  put(box, h("div", { class: "boxed" }, [
    h("div", { class: "setrow" }, [
      h("div", { class: "grow" }, [h("div", { class: "ttl", text: "Reduce motion" }), h("div", { class: "sub", text: o.motion === "reduce" ? "Nothing slides or fades here." : "Off, motion follows this device’s setting." })]),
      switchBtn(o.motion === "reduce", "Reduce motion", (v) => opt("motion", v ? "reduce" : "")),
    ]),
  ]));

  // A guest has no Burrow Bubble of their own to keep a look in, so theirs is this device's.
  if (!guest()) {
    put(box, intro("This device", ""));
    put(box, h("div", { class: "boxed" }, [
      h("div", { class: "setrow" }, [
        h("div", { class: "grow" }, [h("div", { class: "ttl", text: "Keep this device’s look to itself" }), h("div", { class: "sub", text: lookOwn() ? "Your other devices keep the look you set on them." : "Off, a change here shows on your other devices too." })]),
        switchBtn(lookOwn(), "Keep this device’s look to itself", (v) => setLookOwn(v).then(showPage)),
      ]),
    ]));
  }

  // The palettes, as tiles in their own colors, under a filter.
  function palettes() {
  const show = P.palettes || "all";
  put(box, intro("Palettes", "", seg("Show", [["all", "All"], ["dark", "Dark"], ["light", "Light"]], show, (v) => ((P.palettes = v), showPage()))));
  put(box, h("div", { class: "ptiles", role: "radiogroup", "aria-label": "Palettes" }, RIVET_SCHEMES.filter((p) => show === "all" || p.dark === (show === "dark")).map((p) => {
    const [bg, fg, , keyword, string, , fn, type] = p.colors;
    const t = h("button", { type: "button", class: "ptile", role: "radio", "aria-checked": String(Boolean(ch.palette && ch.palette.name === p.name)), onclick: () => colors({ palette: { name: p.name, dark: p.dark, colors: p.colors } }) }, [
      h("span", { class: "ell", text: p.name }),
      h("span", { class: "dots" }, [keyword, string, fn, type].map((c) => {
        const d = h("i");
        d.style.background = c;
        return d;
      })),
    ]);
    t.style.background = bg;
    t.style.color = fg;
    t.style.setProperty("--edge", RivetLook.mix(bg, fg, 0.16));
    return t;
  })));
  }
};

// Where Rivets' computers run, for the owner: this server, the owner's own Incus when the server
// was joined to one, or Boat, a computer service the owner pays directly. The Boat key goes up
// once and is kept sealed on the server; no route sends it back, so the page only knows whether
// one is saved.
const BOAT_KEY_COMMAND = "boat api-key create burrow-bubble --ttl never --actions sandbox.create,sandbox.read,sandbox.update,sandbox.stop,sandbox.resume,sandbox.delete-own,exec,network.write";

const banner = (text, alert) => h("div", { class: "banner" + (alert ? "" : " info"), role: alert ? "alert" : "status" }, [h("span", { html: I("info") }), h("div", { class: "grow", text })]);

function boatKeyForm(replacing) {
  const key = input({ type: "password", placeholder: "boat_", required: true, spellcheck: "false" });
  const says = (text, cls) => h("p", { class: cls || "muted small", text });
  return form(replacing ? "Replace the Boat key" : "Add a Boat key", null, [
    says("Rivetsoft doesn't host computers. Boat runs them in your own account and bills you directly: plans start at $20 a month, and a running computer is billed by the second."),
    says("Your Rivets' computers run in Boat's data centers in Germany, Finland or France."),
    says("With the key, this server can make, start, stop and remove computers in your Boat account and run programs in them. Make one with Boat's command:"),
    says(BOAT_KEY_COMMAND, "link"),
    field("Boat key", key, "Checked with Boat, then kept encrypted on this server. It's never shown again and never given to a Rivet."),
  ], "Save Key", () => api("PUT", "/api/v1/computers/boat-key", { key: key.value }));
}

// The line under This server, with what the check of its computers' network found.
function serverNote(server, shares) {
  const net = server.network;
  if (!net || net.state === "closed") return shares;
  if (net.state === "checking") return "Checking that computers here can't reach this server's private network.";
  const why = net.state === "open" ? "computers here can reach this server's private network (" + net.reached.join(", ") + ")" : "this server couldn't check what its computers can reach";
  return net.allowed ? shares + " Note: " + why + "." : "Off: " + why + ". Burrow Bubble's README says how to close it.";
}

PAGES.computers = async (box) => {
  const c = await api("GET", "/api/v1/computers");
  const b = c.boat || {}, server = c.server || {}, incus = c.incus || {};
  const gb = (mb) => +(mb / 1024).toFixed(1);
  const use = (where, label) => btn(label, "", () => act(() => api("PUT", "/api/v1/computers", { where })));
  put(box, intro("", "Each Rivet with its computer on gets a Linux computer of its own. Choose where they run."));
  put(box, heading("Where they run", 0), list([
    row("computer", "This server", c.where === "server" ? chip("In use") : null, server.available ? serverNote(server, "Shares this server's memory and processors: " + server.most + " at a time, up to " + gb(server.memory_mb) + " GB each.") : "Needs a rootless Podman socket on this server, as Burrow Bubble's README says.", server.available && (!server.network || server.network.allowed) && c.where !== "server" ? use("server", "Use This Server") : null),
    incus.available ? row("server", "Incus", c.where === "incus" ? chip("In use") : null, (incus.vm ? "A virtual machine" : "A container") + " of its own for each Rivet, in your own Incus: " + incus.most + " at a time, up to " + gb(incus.memory_mb) + " GB each.", c.where !== "incus" ? use("incus", "Use Incus") : null) : null,
    row("globe", "Boat", [chip("Recommended", "accent"), c.where === "boat" ? chip("In use") : null], "A machine of its own for each Rivet, with " + gb(b.memory_mb || 4096) + " GB and " + (b.cpus || 2) + " processors, in your own Boat account.", b.opens && c.where !== "boat" ? use("boat", "Use Boat") : null),
  ].filter(Boolean)));
  if (!c.where) put(box, intro("", "No Rivet has a computer until one of these is set up."));
  put(box, heading("Boat", 1));
  if (!b.sealing) return put(box, banner("This server can't keep a key yet: it seals keys with BURROW_BUBBLE_SECRET_KEY, which isn't set. Set it to a long random string where the server runs, then add the key here.", true));
  if (b.problem) put(box, banner(b.problem, true));
  if (P.form === "boat-key") put(box, boatKeyForm(b.key));
  const rows = [];
  if (P.sure === "boat-remove") {
    const sure = row("key", "Remove the Boat key?", null, "Your Rivets' computers at Boat stop first. Kept, they wait in your Boat account with their files until Boat removes them after 14 days unused.", [
      btn("Keep It", "ghost", () => ((P.sure = ""), showPage())),
      btn("Remove Key Only", "", () => act(async () => ((P.sure = ""), await api("DELETE", "/api/v1/computers/boat-key")))),
      btn("Remove Key and Computers", "danger", () => act(async () => ((P.sure = ""), await api("DELETE", "/api/v1/computers/boat-key?computers=remove")))),
    ]);
    sure.classList.add("sure");
    rows.push(sure);
  } else if (!b.key) {
    rows.push(row("key", "Boat key", null, "Not added yet.", P.form === "boat-key" ? null : btn("Add Key", "accent", () => ((P.form = "boat-key"), (P.made = null), showPage()))));
  } else {
    const tested = P.made && P.made.kind === "boat-test";
    rows.push(row("key", "Boat key", tested ? chip("Boat accepted it") : null, "Saved and encrypted on this server. It's never shown again.", P.form === "boat-key" ? null : [
      btn("Test", "", () => act(async () => ((P.made = null), await api("POST", "/api/v1/computers/boat-key/test"), (P.made = { kind: "boat-test" })))),
      btn("Replace", "", () => ((P.form = "boat-key"), (P.made = null), showPage())),
      btn("Remove", "", () => ((P.sure = "boat-remove"), (P.form = ""), (P.made = null), showPage())),
    ]));
  }
  if (b.key && b.opens) rows.push(row("clock", "Keep unused computers", null, "Wakes each one for about a minute every 10 days, so Boat keeps its files. Boat bills for that minute.", switchBtn(b.keep_alive, "Keep unused computers", (keep_alive) => act(() => api("PUT", "/api/v1/computers", { keep_alive })))));
  if (b.key && b.opens) rows.push(row("lock", "No history at Boat", null, "Boat's dashboard has no command history, process list or usage graphs for these computers, so nothing a Rivet's commands print or its screen shows is kept at Boat.", null));
  // The computers made before that, which Boat keeps a history for until they're made again.
  const hist = b.history || {}, n = hist.keeping || 0, one = n === 1;
  if (b.key && b.opens && n) {
    const title = one ? "1 computer still has a history at Boat" : n + " computers still have a history at Boat";
    if (P.sure === "boat-remake") {
      const sure = row("archive", one ? "Make 1 computer again?" : "Make " + n + " computers again?", null, "Boat copies each one with all its files, one at a time, once it's asleep. Each copy counts as a start at Boat and takes a few minutes, and its Rivet waits for it.", [
        btn(one ? "Keep It" : "Keep Them", "ghost", () => ((P.sure = ""), showPage())),
        btn("Make Again", "accent", () => act(async () => ((P.sure = ""), await api("PUT", "/api/v1/computers", { remake_history: true })))),
      ]);
      rows.push(sure);
    } else if (hist.remaking) {
      rows.push(row("archive", title, chip("Making again"), hist.problem ? "The last copy didn't work, and it's tried again in 5 minutes. " + hist.problem : one ? "It's made again once it's asleep." : "Each one is made again once it's asleep, one at a time.", btn("Stop", "", () => act(() => api("PUT", "/api/v1/computers", { remake_history: false })))));
    } else {
      rows.push(row("archive", title, null, one ? "It was made before Burrow Bubble turned that off. Boat keeps what it prints, and its screen while watched, for 7 days." : "They were made before Burrow Bubble turned that off. Boat keeps what they print, and their screens while watched, for 7 days.", btn("Make Again", "", () => ((P.sure = "boat-remake"), (P.form = ""), (P.made = null), showPage()))));
    }
  }
  put(box, list(rows), intro("", "Boat may remove a computer that goes unused for 14 days, with its files."));
};

PAGES.about = async (box) => {
  const health = await api("GET", "/health");
  const role = { owner: "Owner", admin: "Admin", teammate: "Teammate", guest: "Guest" }[S.me.person.role] || "";
  put(box, h("div", { class: "about" }, [h("img", { src: "icon.svg", alt: "" }), h("div", {}, [h("div", { class: "ttl", text: "Burrow Bubble" }), h("div", { class: "muted small", text: "Version " + health.version + " · early alpha" })])]));
  put(box, list([row("globe", "Server", null, location.host, null), row("person", S.me.person.name, chip(role), "Signed in on " + S.me.device.name, null)]));
  if (full() && !guest()) put(box, intro("Your devices", "A walk-through for pairing your computers and your phone.", btn("Set Up Devices", "accent", openWelcome), 1));
};
