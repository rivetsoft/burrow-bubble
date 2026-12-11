"use strict";
// Riveting in a wide window, laid out as the desktop window is: the views and the conversations
// down the left, the chat in the middle, and the open Rivet's details on the right, each change
// saved at once. Phones keep the simpler chat in app.js. Adding, changing and archiving Rivets,
// rooms and memories needs a computer's pairing, as it does on the server.

const DETAILS = "burrow-bubble-details";
const SIDEBAR = "burrow-bubble-sidebar";
// The providers and their models that are on, as the server lists them.
const MODELS = () => ((S.ov && S.ov.engines) || []).map((e) => [e.id, e.name, (e.models || []).filter((m) => m.on !== false)]);
const REPLIES = [["", "Like the other Rivets"], ["stream", "As they're written"], ["wait", "When finished"]];
const FACE_COLORS = ["#e9dee5", "#e07aab", "#fff270", "#3ecf9a", "#40a3ca"];
const REACTIONS = [["👍", "Thumbs up"], ["❤", "Heart"], ["😂", "Laugh"], ["🎉", "Party"], ["👀", "Eyes"], ["🙏", "Thanks"], ["✅", "Done"], ["🤔", "Thinking"]];

const RV = {
  view: "chat", // chat, board, memory or routines
  details: (() => {
    try {
      return localStorage.getItem(DETAILS) !== "false";
    } catch (e) {
      return true;
    }
  })(),
  // The sidebar shows beside a chat; the views without a header to show it again always have it.
  side: (() => {
    try {
      return localStorage.getItem(SIDEBAR) !== "false";
    } catch (e) {
      return true;
    }
  })(),
  archived: false, // the archived Rivets' list is open
  query: "", // the search in the conversation's header
  edit: null, // the open Rivet's details as typed: { id, name, title, soul }
  inline: "", // the name or the title, while it's edited in place
  soul: false, // the Soul editor is open
  advanced: false, // Advanced is unfolded
  sheet: false, // the details are open over the chat, in a window too narrow for them beside it
  error: "",
  mem: {}, // whose -> { items, used, max, readers, add, error }
  shared: false, // the Memory view shows the shared memory rather than the conversation's own
  memFor: "", // whose memory a phone's Memory screen is for, as "rivet:ID"; none for the shared one alone
  memAt: null, // the line the Memory view was opened on, from a Rivet's details
  open: {}, // folded lines that are open, by conv key + index and kind
  react: "", // the line whose reactions are being picked, by conv key + index
  loading: {},
  token: "", // the API key being typed into a Needs you card
};

const computer = () => S.me && S.me.device.scope === "full";
// The person's own Rivets and routines, which any of their devices changes, a phone too. A guest
// has none here.
const ownsRivets = () => S.me && !guest();
const fitsDetails = () => matchMedia("(min-width: 1240px)").matches;
const openRivet = () => rivets().find((r) => r.conv === S.conv);
const openRoom = () => ((S.ov && S.ov.rooms) || []).find((r) => r.conv === S.conv);
const whoseOf = () => (openRivet() ? "rivet:" + openRivet().id : openRoom() ? "room:" + openRoom().id : null);
// The open room shared with this person, when its share shows its board or its memory.
const sharedShows = (what) => {
  const s = sharedRoom(S.conv);
  return s && s[what] ? s : null;
};
// Whose memory the Memory view is for: the open conversation's in a wide window, and on a phone
// the Rivet whose details opened it. With neither, the view shows the shared memory alone.
const memOwn = () => {
  const own = S.wide ? whoseOf() : RV.memFor;
  return own && (own.startsWith("rivet:") ? rivetBy(own.slice(6)) : ((S.ov && S.ov.rooms) || []).some((x) => "room:" + x.id === own)) ? own : null;
};
// The memory the Memory view shows: that one, or the shared one.
const memWhose = () => (RV.shared || !memOwn() ? "shared" : memOwn());
// The views that list every Rivet's things rather than the open conversation's.
const overview = () => RV.view === "board" || RV.view === "routines";
// A chat is open in the middle, with its header, where the sidebar shows and hides.
const chatShown = () => RV.view === "chat" && !!S.conv;
const detailsRivet = () => {
  const r = openRivet();
  return r && !r.archived ? r : null;
};
// The app's element; app.js names it `app`, but loads after this file.
const rvRoot = document.getElementById("app");
const conversationPath = (key) => "/api/v1/riveting/chats/" + encodeURIComponent(key);

// What the layout draws for the Rivets app in a wide window.
function rivetingScreen() {
  const r = detailsRivet();
  const details = RV.details && r && fitsDetails() && !overview();
  const side = RV.side || !chatShown();
  return '<div class="split">' + (side ? rvSide() : "") + '<section class="pane">' + rvMain() + "</section>" + (details ? rvDetails(r) : "") + "</div>" + (r && !overview() ? rvSheet() : "");
}

// --- The left column ---------------------------------------------------------------------------

function rvSide() {
  // Routines and memories open from a Rivet's details, and from the Rivets heading's menu.
  const views = [["chat", "chat", "Chat", !!S.conv], ["board", "board", "Board", !guest() || !!sharedShows("board")]];
  let h = '<aside class="pane side rv-side"><nav class="rv-views" aria-label="Views">';
  for (const [id, icon, label, on] of views) {
    const tab = id === "board" && !sharedShows("board") ? bdTab() : { label, count: "" };
    h += '<button class="btn ghost icon' + (id === "board" ? " bd-tab" : "") + '" data-act="rv-view" data-view="' + id + '" title="' + label + '" aria-label="' + tab.label + '"' + (on ? "" : " disabled") + ' aria-current="' + (RV.view === id) + '">' + I(icon) + tab.count + "</button>";
  }
  h += '</nav><div class="scroll" id="roster">';
  if (!S.ov) return h + '<div class="empty"><div class="spin"></div></div></div></aside>';
  if (guest()) return h + (S.shared.length ? rvShared() : '<p class="rv-none">Rooms people share with you show here.</p>') + "</div></aside>";
  if (S.ov.none) return h + '<p class="muted pad">' + esc(S.ov.none) + "</p></div></aside>";
  const shown = rivets().filter((x) => !x.archived);
  h += rvHeading("Rivets", 0, computer() ? ["rv-add", "Add a Rivet", true] : null, shown.length ? ["rv-section-new", "New Section", true, "folder-new"] : null, ["rv-more", "Routines and memories", true, "more", "menu"]);
  if (!shown.length) h += '<p class="rv-none">No Rivets yet. ' + (computer() ? "Add one to start a chat." : "Add one from a paired computer.") + "</p>";
  h += rvGrouped((x, group, i) => rvRow(x.conv, [x], x.name, x.title, x, askFor(x), false, [group, i, x.id]));
  const rooms = S.ov.rooms || [];
  h += rvHeading("Rooms", 1, computer() ? ["rv-room", shown.length >= 2 ? "New Room" : "A room needs two Rivets or more", shown.length >= 2] : null);
  if (!rooms.length) h += '<p class="rv-none">No rooms yet. A room is a chat with several Rivets at once.</p>';
  for (const room of rooms) {
    const members = [room.lead].concat(room.members || []).filter((v, i, a) => v && a.indexOf(v) === i).map(rivetBy).filter(Boolean).slice(0, 3);
    h += rvRow(room.conv, members, room.name, "", room);
  }
  const archived = rivets().filter((x) => x.archived);
  if (archived.length) {
    h += '<button class="rv-fold" data-act="rv-archived" aria-expanded="' + RV.archived + '">' + I(RV.archived ? "down" : "next", "sm") + "Archived (" + archived.length + ")</button>";
    if (RV.archived) for (const x of archived) h += rvRow(x.conv, [x], x.name, x.title, null, false, true);
  }
  return h + rvShared() + '<div class="gap"></div></div>' + rvFoot() + "</aside>";
}

// The rooms people share with this person, each with who shared it.
function rvShared() {
  if (!S.shared.length) return "";
  let h = rvHeading("Shared with me", 2, null);
  for (const room of S.shared) h += rvRow(room.conv, room.members || [], room.name, sharedSub(room), room);
  return h;
}

function rvHeading(text, n, add, more, menu) {
  const button = (b) => (b ? '<button class="btn ghost icon rv-plus" data-act="' + b[0] + '" title="' + esc(b[1]) + '" aria-label="' + esc(b[1]) + '"' + (b[4] ? ' aria-haspopup="' + b[4] + '"' : "") + (b[2] ? "" : " disabled") + ">" + I(b[3] || "plus") + "</button>" : "");
  return '<div class="hd c' + n + ' rv-hd"><span class="t">' + text + '</span><span class="grow"></span>' + button(menu) + button(more) + button(add) + "</div>";
}

// A row's place, [group, index, rivet id], makes it one that can be dragged and right-clicked.
function rvRow(conv, people, name, title, it, ask, dim, place) {
  const faces = people.length > 1 ? '<span class="faces">' + people.map((p) => face(p, true)).join("") + "</span>" : face(people[0] || null, true);
  const drag = place ? ' draggable="true" data-group="' + esc(place[0]) + '" data-i="' + place[1] + '" data-rivet="' + esc(place[2]) + '"' : "";
  return (
    '<button class="item rv-row' + (dim ? " dim" : "") + '" data-act="open" data-conv="' + esc(conv) + '"' + drag + ' aria-current="' + (S.conv === conv && !overview()) + '">' + faces +
    '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(name) + (place && rvTag(place[2]) ? ' <span class="rv-tag">' + rvTag(place[2]) + "</span>" : "") + (title ? ' <span class="sub">' + esc(title) + "</span>" : "") + "</span>" + (it ? '<span class="sub tnum">' + when(it.last && it.last.at) + "</span>" : "") + "</span>" +
    (it ? '<span class="row"><span class="sub ell grow">' + lastLine(it) + "</span>" + (ask ? '<span class="chip warn">Needs you</span>' : "") + "</span>" : "") + "</span></button>"
  );
}

// The foot, under an archived Rivet's chat: restoring or deleting it. A Rivet is archived from
// its row's menu, or from Destroy this Rivet in its details.
function rvFoot() {
  const r = openRivet();
  if (!r || !r.archived || !computer()) return "";
  return '<div class="rv-foot"><button class="btn" data-act="rv-restore">Restore</button><button class="btn dangertext" data-act="rv-delete">' + I("trash") + "Delete…</button></div>";
}

// --- Pins and sections -------------------------------------------------------------------------
// The person's own layout of the list, kept on the server with the Rivets so the desktop window,
// this page and a phone show the same one. Each change sends the whole layout.

const layoutNow = () => (S.ov && S.ov.layout) || { pinned: [], sections: [] };

// Teams: a section with a lead that is still in it and not archived. One Rivet may lead them all.
const liveRivet = (id) => rivets().some((x) => x.id === id && !x.archived);
const teamLead = (s) => (s.lead && s.rivets.includes(s.lead) && liveRivet(s.lead) ? s.lead : null);
function rvTag(id) {
  const L = layoutNow();
  if (L.overall === id && liveRivet(id)) return "Leads all";
  return L.sections.some((s) => teamLead(s) === id) ? "Lead" : "";
}

// The Rivets that show, in the layout's groups: pinned, each section, then the rest.
function rvGroups() {
  const L = layoutNow();
  const live = rivets().filter((x) => !x.archived);
  const by = (id) => live.find((x) => x.id === id);
  const pinned = L.pinned.map(by).filter(Boolean);
  const isPinned = (id) => L.pinned.includes(id);
  const sections = L.sections.map((s) => ({ s, rivets: s.rivets.map(by).filter((x) => x && !isPinned(x.id)) }));
  const unsorted = live.filter((x) => !isPinned(x.id) && !L.sections.some((s) => s.rivets.includes(x.id)));
  return { pinned, sections, unsorted };
}

// The list in its groups, each row drawn by `row(rivet, group, index)`. A group is "pinned",
// "s:" and a section's id, or "rest".
function rvGrouped(row) {
  const g = rvGroups();
  let h = "";
  if (g.pinned.length) h += '<div class="rv-group" data-group="pinned">Pinned</div>' + g.pinned.map((x, i) => row(x, "pinned", i)).join("");
  for (const { s, rivets: list } of g.sections) {
    const count = s.collapsed && list.length ? " (" + list.length + ")" : "";
    h += '<button class="rv-fold rv-section" data-act="rv-collapse" data-section="' + esc(s.id) + '" data-group="s:' + esc(s.id) + '" aria-expanded="' + !s.collapsed + '" title="' + (s.collapsed ? "Show its Rivets" : "Hide its Rivets") + '">' + I(s.collapsed ? "next" : "down", "sm") + esc(s.name + (teamLead(s) ? ", led by " + nameOf(teamLead(s)) : "")) + count + "</button>";
    if (s.collapsed) continue;
    if (!list.length) h += '<p class="rv-none">Drag a Rivet here, or right-click one and pick a section.</p>';
    h += list.map((x, i) => row(x, "s:" + s.id, i)).join("");
  }
  if (g.unsorted.length && (g.pinned.length || g.sections.length)) h += '<div class="rv-rest" data-group="rest"></div>';
  return h + g.unsorted.map((x, i) => row(x, "rest", i)).join("");
}

function slugOf(name) {
  return name.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/^-+|-+$/g, "") || "section";
}

// Changes a copy of the layout, shows it at once and sends it.
function changeLayout(change) {
  const L = JSON.parse(JSON.stringify(layoutNow()));
  if (change(L) === false) return;
  S.ov.layout = L;
  draw();
  api("PUT", "/api/v1/riveting/layout", L).catch((e) => (toast(e.message), refresh()));
}

const unpinIn = (L, id) => (L.pinned = L.pinned.filter((p) => p !== id));
function putIn(L, id, sid, at) {
  unpinIn(L, id);
  for (const s of L.sections) s.rivets = s.rivets.filter((r) => r !== id);
  const s = L.sections.find((x) => x.id === sid);
  if (s) s.rivets.splice(at == null ? s.rivets.length : at, 0, id);
}

// A name for a new section, or a section's new name; the problem with it, if any.
function sectionProblem(L, name, except) {
  if (!name) return "A section needs a name.";
  if (L.sections.some((s) => s.id !== except && s.name.toLowerCase() === name.toLowerCase())) return "A section is already named " + name + ". Pick another name.";
  return "";
}

function sectionWindow(section, rivet) {
  const name = input({ required: true, maxlength: 80, placeholder: "Dev", value: section ? section.name : "" });
  const d = dialog(section ? "Rename Section" : "New Section", [field("Name", name)], [h("button", { class: "btn accent", text: section ? "Rename" : "Make Section" }), btn("Cancel", "ghost")]);
  onSubmit(d, async () => {
    const text = name.value.replace(/\s+/g, " ").trim();
    const problem = sectionProblem(layoutNow(), text, section && section.id);
    if (problem) throw new Failed(400, problem);
    changeLayout((L) => {
      if (section) return void (L.sections.find((s) => s.id === section.id).name = text);
      let id = slugOf(text);
      for (let n = 2; L.sections.some((s) => s.id === id); n++) id = slugOf(text) + "-" + n;
      L.sections.push({ id, name: text, rivets: [], collapsed: false });
      if (rivet) putIn(L, rivet, id);
    });
  });
}

// The menu a right-click, or a long press on a phone, opens on a Rivet or a section.
function rvMenu(x, y, items) {
  closeMenu();
  const menu = h("div", { class: "rv-menu", role: "menu" });
  for (const it of items) {
    if (it === "-") menu.append(h("div", { class: "rv-menu-line", role: "separator" }));
    else if (it.label) menu.append(h("div", { class: "rv-menu-label", text: it.label }));
    else menu.append(h("button", { class: "rv-menu-item", role: it.checked != null ? "menuitemradio" : "menuitem", "aria-checked": it.checked != null ? String(it.checked) : null, disabled: !!it.off, text: it.text, onclick: () => (closeMenu(), it.go()) }));
  }
  document.body.append(menu);
  menu.style.left = Math.max(4, Math.min(x, innerWidth - menu.offsetWidth - 4)) + "px";
  menu.style.top = Math.max(4, Math.min(y, innerHeight - menu.offsetHeight - 4)) + "px";
  const first = menu.querySelector("button:not([disabled])");
  if (first) first.focus();
}

function closeMenu() {
  for (const m of document.querySelectorAll(".rv-menu")) m.remove();
}

function rivetMenu(id) {
  const L = layoutNow();
  const pinned = L.pinned.includes(id);
  const current = (L.sections.find((s) => s.rivets.includes(id)) || {}).id;
  const items = [{ text: pinned ? "Unpin" : "Pin", go: () => changeLayout((L) => (pinned ? unpinIn(L, id) : L.pinned.push(id))) }, "-", { label: "Move to section" }];
  for (const s of L.sections) items.push({ text: s.name, checked: s.id === current && !pinned, go: () => changeLayout((L) => putIn(L, id, s.id)) });
  if (current) items.push({ text: "No Section", go: () => changeLayout((L) => putIn(L, id, null)) });
  items.push({ text: "New Section…", go: () => sectionWindow(null, id) });
  const leads = L.overall === id;
  items.push("-", { text: leads ? "Stop Leading Every Team" : "Lead Every Team", off: !leads && !L.sections.some(teamLead), go: () => changeLayout((L) => void (L.overall = leads ? null : id)) });
  const r = rivetBy(id);
  if (r && !r.archived && computer()) items.push("-", { text: "Archive…", go: () => archiveRivet(r) });
  return items;
}

function sectionMenu(sid) {
  const L = layoutNow();
  const i = L.sections.findIndex((s) => s.id === sid);
  const swap = (j) => changeLayout((L) => void L.sections.splice(j, 0, L.sections.splice(i, 1)[0]));
  const s = L.sections[i];
  const lead = teamLead(s);
  const setLead = (id) => changeLayout((L) => void (L.sections[i].lead = id));
  const leads = [{ label: "Lead" }, ...s.rivets.filter(liveRivet).map((id) => ({ text: nameOf(id), checked: id === lead, go: () => setLead(id) }))];
  if (lead) leads.push({ text: "No Lead", go: () => setLead(null) });
  return [
    { text: "Rename…", go: () => sectionWindow(L.sections[i]) },
    { text: "Move Up", off: i === 0, go: () => swap(i - 1) },
    { text: "Move Down", off: i === L.sections.length - 1, go: () => swap(i + 1) },
    "-",
    ...leads,
    "-",
    { text: "Delete Section", go: () => changeLayout((L) => void L.sections.splice(i, 1)) },
  ];
}

// The menu for what's under the pointer, if it's a Rivet's row or a section's heading.
function menuAt(target, x, y) {
  const row = target.closest("[data-rivet]");
  const sec = target.closest(".rv-section");
  if (!row && !sec) return false;
  rvMenu(x, y, row ? rivetMenu(row.dataset.rivet) : sectionMenu(sec.dataset.section));
  return true;
}

// A Rivet dropped on a group, before the row that was at `at` in it; as the desktop window does.
function dropRivet(id, group, at) {
  const g = rvGroups();
  const shown = (group === "pinned" ? g.pinned : group.startsWith("s:") ? (g.sections.find((x) => "s:" + x.s.id === group) || { rivets: [] }).rivets : []).map((x) => x.id);
  const from = shown.indexOf(id);
  if (from >= 0 && from < at) at--;
  const before = shown.filter((r) => r !== id)[at];
  changeLayout((L) => {
    if (group === "pinned") {
      unpinIn(L, id);
      const i = L.pinned.indexOf(before);
      return void L.pinned.splice(i < 0 ? L.pinned.length : i, 0, id);
    }
    if (group === "rest") return putIn(L, id, null);
    const s = L.sections.find((x) => "s:" + x.id === group);
    const i = s.rivets.filter((r) => r !== id).indexOf(before);
    putIn(L, id, s.id, i < 0 ? null : i);
  });
}

let dragging = "";
let pressed = 0;
let longPressed = false;
rvRoot.addEventListener("contextmenu", (e) => {
  if (menuAt(e.target, e.clientX, e.clientY)) e.preventDefault();
});
// A long press on a phone, where there's no right-click.
rvRoot.addEventListener("touchstart", (e) => {
  const t = e.touches[0];
  clearTimeout(pressed);
  pressed = setTimeout(() => (longPressed = menuAt(e.target, t.clientX, t.clientY)), 550);
}, { passive: true });
// The press that opened a menu doesn't also open the chat.
rvRoot.addEventListener("click", (e) => {
  if (!longPressed) return;
  longPressed = false;
  e.preventDefault();
  e.stopImmediatePropagation();
}, true);
for (const ev of ["touchend", "touchmove", "touchcancel"]) rvRoot.addEventListener(ev, () => clearTimeout(pressed), { passive: true });
document.addEventListener("pointerdown", (e) => !e.target.closest(".rv-menu") && closeMenu());
document.addEventListener("keydown", (e) => e.key === "Escape" && closeMenu());
rvRoot.addEventListener("dragstart", (e) => {
  const row = e.target.closest && e.target.closest("[data-rivet]");
  if (!row) return;
  dragging = row.dataset.rivet;
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", row.querySelector(".ttl") ? row.querySelector(".ttl").textContent : dragging);
});
// Where a drop would go: the group, the place in it, and the element to mark.
function dropAt(e) {
  const el = e.target.closest && e.target.closest("[data-group]");
  if (!el || !dragging) return null;
  if (!el.dataset.rivet) return { group: el.dataset.group, at: Infinity, el, below: true };
  const r = el.getBoundingClientRect();
  const below = e.clientY > r.top + r.height / 2;
  return { group: el.dataset.group, at: +el.dataset.i + (below ? 1 : 0), el, below };
}
function unmark() {
  for (const m of rvRoot.querySelectorAll(".drop-above, .drop-below")) m.classList.remove("drop-above", "drop-below");
}
rvRoot.addEventListener("dragover", (e) => {
  const d = dropAt(e);
  unmark();
  if (!d) return;
  e.preventDefault();
  d.el.classList.add(d.below ? "drop-below" : "drop-above");
});
rvRoot.addEventListener("drop", (e) => {
  const d = dropAt(e);
  unmark();
  if (!d) return;
  e.preventDefault();
  const id = dragging;
  dragging = "";
  dropRivet(id, d.group, d.at);
});
rvRoot.addEventListener("dragend", () => ((dragging = ""), unmark()));

// --- The middle --------------------------------------------------------------------------------

function rvMain() {
  if (RV.view === "board" && sharedShows("board")) return rvHeader(false) + '<div class="scroll" id="board">' + sharedBoard(sharedShows("board")) + "</div>";
  if (RV.view === "memory" && sharedShows("memory")) return rvHeader(false) + '<div class="scroll" id="rv-mem">' + sharedMemory(sharedShows("memory")) + "</div>";
  if (RV.view === "board") return rvBoard();
  if (RV.view === "routines") return rtView(false);
  if (RV.view === "memory" && !guest() && S.ov && !S.ov.none) return (memOwn() ? rvHeader(false) : bar("Memories", "What your Rivets share")) + rvMemory();
  if (!S.conv) return emptyPane("chat", "Choose a chat", "Pick a Rivet or a room to read the chat and write to it.");
  return rvHeader(true) + offlineBanner() + rvChat();
}

function rvHeader(search) {
  const r = openRivet();
  const room = openRoom();
  const shared = sharedRoom(S.conv);
  const c = S.convs[S.conv];
  const title = r ? r.name : room ? room.name : shared ? shared.name : (c && c.title) || "Side conversation";
  const lead = room && room.lead ? rivetBy(room.lead) : null;
  const sub = r ? r.title : room ? (lead ? "Led by " + lead.name : (room.members || []).map(nameOf).join(", ")) : shared ? "Shared by " + shared.by + (shared.lead ? " · led by " + shared.lead : "") : "Between two Rivets";
  const members = room ? (room.members || []).map(rivetBy).filter(Boolean) : shared ? shared.members || [] : [];
  const faces = r ? face(r) : members.length ? '<span class="faces">' + members.slice(0, 4).map((m) => face(m, true)).join("") + "</span>" : "";
  let tools = "";
  if (search) tools += searchBox("rv-search", "Search this chat", RV.query, "rv-search");
  // A room has no details, so its memory opens from here; a shared room's does when its share shows it.
  if (room || sharedShows("memory")) tools += '<button class="btn ghost icon" data-act="rv-view" data-view="memory" title="Room memory" aria-label="Room memory" aria-pressed="' + (RV.view === "memory") + '">' + I("brain") + "</button>";
  if (room && computer()) tools += '<button class="btn ghost icon" data-act="rv-room-settings" title="Room Settings" aria-label="Room Settings">' + I("cog") + "</button>";
  // Beside the chat the details show and hide; in a narrower window they open over it.
  const beside = fitsDetails();
  if (detailsRivet() && beside) tools += '<button class="btn ghost icon" data-act="rv-details" title="' + (RV.details ? "Hide the details" : "Show the details") + '" aria-label="Details" aria-pressed="' + RV.details + '">' + I("sidebar") + "</button>";
  if (detailsRivet() && !beside) tools += detailsButton();
  let who = faces + '<h1 class="titles"><span class="ell">' + esc(title) + "</span>" + (sub ? '<span class="muted ell">' + esc(sub) + "</span>" : "") + "</h1>";
  // The sidebar's switch at the left, in a chat; the other views keep the sidebar.
  const left = search ? '<button class="btn ghost icon" data-act="rv-sidebar" title="' + (RV.side ? "Hide the sidebar" : "Show the sidebar") + '" aria-label="Sidebar" aria-pressed="' + RV.side + '">' + I("sidebar-left") + "</button>" : "";
  // The Rivet's name opens and closes its details, as the button at the right does.
  if (detailsRivet() && beside) who = '<button class="rv-who" data-act="rv-details" title="' + (RV.details ? "Hide the details" : "Show the details") + '" aria-expanded="' + RV.details + '">' + who + I(RV.details ? "next" : "down", "sm") + "</button>";
  if (detailsRivet() && !beside) who = '<button class="rv-who" data-act="rv-sheet" title="Show the details" aria-haspopup="dialog">' + who + "</button>";
  if (!who.startsWith("<button")) who = '<div class="rv-who">' + who + "</div>";
  // The name and title in a pill in the middle, as the desktop window has them.
  return '<header class="top rv-top"><div class="rv-ends">' + left + '</div>' + who + '<div class="rv-ends end">' + tools + "</div></header>";
}

function rvChat() {
  const key = S.conv;
  const r = openRivet();
  const room = openRoom();
  const c = S.convs[key];
  const side = !r && !room && !sharedRoom(key);
  const working = busy(key) || (c && Object.values(c.lines).some((l) => l.state === "working"));
  let h = '<div class="scroll" id="chat"><div class="conv rv-conv"' + mineColor(r) + ">";
  const q = RV.query.trim().toLowerCase();
  if (!c) h += '<div class="empty"><div class="spin"></div></div>';
  else {
    if (c.from > 0 && !q) h += '<div class="day">Older messages are kept on the server, and the newest 200 show here.</div>';
    const idx = Object.keys(c.lines).map(Number).sort((a, b) => a - b);
    const hits = q ? idx.filter((i) => (c.lines[i].text || "").toLowerCase().includes(q)) : idx;
    if (q) h += '<div class="day">' + (hits.length ? hits.length + (hits.length === 1 ? " message has " : " messages have ") + "“" + esc(RV.query.trim()) + "”" : "No message here has “" + esc(RV.query.trim()) + "”") + "</div>";
    else if (!idx.length) h += '<div class="empty"><div class="ttl">No messages yet</div><p class="muted">' + (r ? "Say hello to " + esc(r.name) + "." : "Name a Rivet with @, or write @everyone and the lead splits the work.") + "</p></div>";
    let prev = null;
    for (const i of hits) {
      h += bdLine(key, i, rvLine(key, i, c.lines[i], !q && prev && prev.speaker === c.lines[i].speaker && prev.state !== "note" && !prev.aside));
      prev = c.lines[i];
    }
  }
  const ask = r && askFor(r);
  if (ask) h += rvAsk(r, ask);
  h += rtProposalsIn(key);
  h += offersIn(key).map(offerCard).join("");
  h += changesIn(key).map(changeCard).join("");
  h += "</div></div>";
  return h + '<div class="rv-compose"><div class="rv-mentions" hidden></div>' + composer(key, side, working, r) + "</div>";
}

// One line as the desktop draws it: the face and name, how long it thought (opening the
// reasoning), the reply, its attachments and reactions, and the messages between two Rivets
// folded under one line.
function rvLine(key, i, l, follows) {
  const id = key + ":" + i;
  if (l.state === "note" && l.run) return rtRunLine(i, l);
  if (l.aside) return rvAside(key, i, l);
  if (l.state === "note" && l.change) return changeNote(i, l);
  if (l.state === "note") {
    const undo = l.noted && !l.noted.undone && computer() ? '<button class="btn ghost" data-act="rv-undo" data-i="' + i + '">Undo</button>' : "";
    return '<div class="note' + (l.noted && l.noted.undone ? " undone" : "") + '">' + I("info", "sm") + esc(l.text) + undo + "</div>";
  }
  const me = mine(l, key);
  let body;
  if (l.state === "working" && !l.text) body = '<span class="working"><span class="dots"><i></i><i></i><i></i></span></span>';
  else body = rich(l.text) + (l.state === "working" ? '<span class="caret"></span>' : "");
  if (l.state === "failed" && !l.text) body = '<p class="muted">This reply didn\'t finish.</p>';
  let thought = "";
  if ((l.reasoning || "").trim()) {
    const open = RV.open["r:" + id];
    const label = l.state === "working" ? "Thinking" : "Thought for " + rvDuration(l.secs || 0);
    thought = '<button class="rv-fold small" data-act="rv-fold" data-key="r:' + esc(id) + '" aria-expanded="' + !!open + '">' + I(open ? "down" : "next", "sm") + label + "</button>" + (open ? '<div class="rv-reason">' + esc(l.reasoning.trim()) + "</div>" : "");
  }
  const files = filesHtml(key, l.files, l.sizes);
  const reacts = (l.reactions || []).map((x) => key.startsWith("share:") ? '<span class="rv-react">' + esc(x) + "</span>" : '<button class="rv-react" data-act="rv-react-toggle" data-i="' + i + '" data-emoji="' + esc(x) + '" title="Take it off">' + esc(x) + "</button>").join("");
  const add = key.startsWith("side:") || key.startsWith("share:") ? "" : '<button class="rv-react add" data-act="rv-react" data-i="' + i + '" title="React" aria-label="React">' + I("smile", "sm") + "</button>";
  const picker = RV.react === id ? '<div class="rv-picker" role="group" aria-label="Reactions">' + REACTIONS.map(([e, name]) => '<button data-act="rv-react-toggle" data-i="' + i + '" data-emoji="' + e + '" title="' + name + '" aria-label="' + name + '">' + e + "</button>").join("") + "</div>" : "";
  const foot = '<div class="reacts rv-reacts">' + reacts + add + "</div>" + picker;
  if (me) return '<div class="ln me' + (l.state === "failed" ? " failed" : "") + '"><div class="body">' + (l.text || l.state !== "said" ? '<div class="bub">' + body + "</div>" : "") + files + foot + '<span class="muted small">' + when(l.at) + "</span></div></div>";
  const r = speaker(key, l.speaker);
  const head = follows ? "" : '<div class="who">' + esc(l.speaker) + '<span class="muted">' + when(l.at) + "</span></div>";
  return '<div class="ln them rv-them' + (follows ? " follows" : "") + (l.state === "failed" ? " failed" : "") + '">' + (follows ? '<span class="face s ghost"></span>' : face(r, true)) + '<div class="body">' + head + thought + '<div class="bub">' + body + "</div>" + files + foot + "</div></div>";
}

// "Nova messaged Kai", opening to what they said to each other from that point.
function rvAside(key, i, l) {
  const id = "a:" + key + ":" + i;
  const open = RV.open[id];
  const side = l.aside.conv;
  const c = S.convs[side];
  const to = c && c.title ? c.title.replace(l.speaker, "").replace(/^\s*(and|&|,)\s*|\s*(and|&|,)\s*$/g, "").trim() : "";
  const label = l.text || l.speaker + " messaged " + (to || "another Rivet");
  let inner = "";
  if (open) {
    if (!c) {
      if (!RV.loading[side]) (RV.loading[side] = 1), loadConv(side).then(() => delete RV.loading[side]).then(draw, () => delete RV.loading[side]);
      inner = '<div class="rv-inner"><span class="spin"></span></div>';
    } else {
      const own = S.convs[key];
      const later = Object.keys(own.lines).map(Number).filter((j) => j > i && own.lines[j].aside && own.lines[j].aside.conv === side).sort((a, b) => a - b)[0];
      const end = later != null ? own.lines[later].aside.from : c.count;
      const idx = Object.keys(c.lines).map(Number).filter((j) => j >= l.aside.from && j < end).sort((a, b) => a - b);
      inner = '<div class="rv-inner">' + (idx.length ? idx.map((j) => rvLine(side, j, c.lines[j], false)).join("") : '<p class="muted small">Nothing said yet.</p>') + "</div>";
    }
  }
  return '<div class="aside rv-aside"><button data-act="rv-fold" data-key="' + esc(id) + '" aria-expanded="' + !!open + '">' + I("people", "sm") + esc(label) + I(open ? "down" : "next", "sm") + "</button>" + inner + "</div>";
}

function rvDuration(s) {
  s = Math.round(s);
  if (s < 1) return "under a second";
  return s < 60 ? s + (s === 1 ? " second" : " seconds") : Math.round(s / 60) + (Math.round(s / 60) === 1 ? " minute" : " minutes");
}

// A Rivet's request to the person. A computer can give the key here; a provider that isn't
// installed or signed in is fixed on the Providers page.
function rvAsk(r, ask) {
  if (ask.kind === "integration") return integrationCard(ask);
  let acts = '<button class="btn ghost small" data-act="dismiss" data-rivet="' + esc(r.id) + '">Dismiss</button>';
  let form = "";
  if (computer() && ask.kind === "token") form = '<form class="row rv-token" data-rivet="' + esc(r.id) + '"><input class="input" id="rv-token" type="password" autocomplete="off" placeholder="API key" aria-label="API key" value="' + esc(RV.token || "") + '"><button class="btn accent">Give Key</button></form>';
  else if (computer()) acts = '<button class="btn small" data-act="page" data-page="providers">Open Providers</button>' + acts;
  else acts = '<span class="muted small">Answer it from a paired computer.</span>' + acts;
  return '<div class="card pad rv-ask" role="status"><div class="row"><span class="chip warn">' + I("lock", "sm") + 'Needs you</span><span class="grow"></span>' + acts + "</div><p>" + esc(ask.sentence) + "</p>" + form + "</div>";
}

function rvBoard() {
  return bar("Board", "Cards move as your Rivets work on them.") + offlineBanner() + '<div class="scroll" id="board">' + bdBody() + "</div>";
}

// --- Memory ------------------------------------------------------------------------------------

function rvMemory() {
  const own = memOwn();
  const whose = memWhose();
  const shared = whose === "shared";
  const m = RV.mem[whose];
  const r = own && own.startsWith("rivet:") ? rivetBy(own.slice(6)) : null;
  const name = r ? r.name : own ? ((S.ov && S.ov.rooms) || []).find((x) => "room:" + x.id === own).name : "";
  const tab = (on, text, title) => '<button type="button" data-act="rv-mem-tab" data-shared="' + (text === "Shared" ? 1 : 0) + '" aria-pressed="' + on + '" title="' + title + '">' + esc(text) + "</button>";
  let h = '<div class="scroll" id="rv-mem"><div class="rv-mem">';
  if (own) h += '<div class="seg rv-mem-tabs" role="group" aria-label="Which memory">' + tab(!shared, r ? name : "Room", r ? name + "'s own memory" : "This room's own memory") + tab(shared, "Shared", "The memory your Rivets share") + "</div>";
  const [title, hint] = shared
    ? ["Shared memory", "The Rivets you choose read this before every answer, for what all of them should know."]
    : r
      ? [name + "'s memory", name + " reads this before every answer, pinned and newest lines first."]
      : ["Room memory", "Every Rivet in the room reads this before it answers there, pinned and newest lines first."];
  h += "<h2>" + esc(title) + '</h2><p class="muted">' + esc(hint) + "</p>";
  if (!m) {
    if (!RV.loading[whose]) loadMemory(whose);
    return h + '<div class="empty"><div class="spin"></div></div></div></div>';
  }
  const ro = !computer() || (!shared && r && r.archived);
  if (shared) h += rvReaders(m, ro);
  h += '<p class="muted small tnum">' + (m.used / 1024).toFixed(1) + " KB of " + Math.round(m.max / 1024) + " KB</p>";
  const writer = shared ? "a Rivet that reads it" : r ? esc(name) : "a Rivet in it";
  if (!m.items.length) h += '<p class="muted">Nothing remembered yet. ' + (ro ? "" : "Add a line here, or " + writer + " adds one while it works.") + "</p>";
  const order = memOrder(m);
  order.forEach((i, n) => {
    const it = m.items[i];
    const at = !shared && RV.memAt === i ? " at" : "";
    if (n === 0 || it.pinned !== m.items[order[n - 1]].pinned) h += '<div class="hd rv-mem-hd">' + (it.pinned ? "Pinned" : "Newest first") + "</div>";
    h += ro
      ? '<div class="rv-mem-line' + at + '" id="rv-mem-' + i + '" tabindex="-1"><span class="grow">' + esc(it.text) + "</span></div>"
      : '<div class="rv-mem-line' + at + '"><input class="input" id="rv-mem-' + i + '" data-i="' + i + '" value="' + esc(m.drafts[i] != null ? m.drafts[i] : it.text) + '" aria-label="Memory line">' +
        '<button class="btn ghost" data-act="rv-pin" data-i="' + i + '" title="' + (it.pinned ? "Stop putting this line first" : "Show this line first, and keep Rivets from forgetting it") + '">' + (it.pinned ? "Unpin" : "Pin") + "</button>" +
        '<button class="btn ghost" data-act="rv-forget" data-i="' + i + '" title="Take this line out of the memory">Forget</button></div>';
  });
  if (!ro) h += '<form class="rv-mem-line rv-mem-add" id="rv-mem-form"><input class="input" id="rv-mem-add" placeholder="Something to remember" aria-label="New memory line" value="' + esc(m.add || "") + '"><button class="btn accent">Add</button></form>';
  if (m.error) h += '<p class="err" role="alert">' + esc(m.error) + "</p>";
  return h + "</div></div>";
}

// A memory's lines in the order they show: the pinned ones, then the newest first.
const memOrder = (m) => m.items.map((it, i) => i).filter((i) => m.items[i].pinned).concat(m.items.map((it, i) => i).filter((i) => !m.items[i].pinned).reverse());

// A Rivet's memories in its details: the first few lines, pinned ones before the newest, each a
// row that opens the Memory view on that line, with how many there are and See All Memories.
const MEM_ROWS = 4;
function rvMemSide(r) {
  const whose = "rivet:" + r.id;
  const m = RV.mem[whose];
  if (!m && !RV.loading[whose]) loadMemory(whose);
  const n = m ? m.items.length : 0;
  const rows = (m ? memOrder(m) : []).slice(0, MEM_ROWS).map((i) => {
    const it = m.items[i];
    return '<button class="rt-sopen rv-mrow" data-act="rv-mem-open" data-whose="' + esc(whose) + '" data-i="' + i + '" title="Open this line in ' + esc(r.name) + "'s memory" + '">' + (it.pinned ? '<span class="rv-mpin">' + I("tack", "sm") + "Pinned</span>" : "") + '<span class="rv-mtext">' + esc(it.text) + "</span></button>";
  });
  const none = m ? '<p class="rt-snone">Nothing remembered yet. ' + esc(r.name) + " adds a line while it works.</p>" : '<p class="rt-snone">' + (RV.loading[whose] ? "Reading…" : "") + "</p>";
  const more = n > MEM_ROWS ? '<span class="rv-mmore tnum">' + (n - MEM_ROWS) + " more</span>" : "";
  return (
    '<section class="rv-mside" aria-label="Memories"><div class="rv-sec-hd">Memories' + (n ? '<span class="rv-sec-n tnum" aria-label="' + n + (n === 1 ? " line" : " lines") + '">(' + n + ")</span>" : "") + '</div><div class="rt-sbox">' + (n ? rows.join("") : none) +
    '<div class="rt-sfoot">' + more + '<span class="grow"></span><button class="btn ghost small rt-all" data-act="rv-mem-all" data-whose="' + esc(whose) + '">See All Memories</button></div></div></section>'
  );
}

// Opens the Memory view on a Rivet's or a room's own memory, or on the shared one, with the line
// `at` brought into view. On a phone it's a screen of its own, and Back returns to the chat.
async function rvShowMemory(whose, at) {
  const sheet = RV.sheet && history.state && history.state.details;
  RV.sheet = false;
  RV.shared = whose === "shared";
  RV.memAt = at == null ? null : at;
  if (S.wide) {
    // From the details sheet, its history entry becomes the chat's, so Back doesn't reopen it.
    if (sheet) history.replaceState({ conv: S.conv }, "");
    S.tab = "rivets";
    RV.view = "memory";
  } else {
    history[sheet ? "replaceState" : "pushState"]({ conv: null, memory: true }, "");
    RV.memFor = RV.shared ? "" : whose;
    S.tab = "memory";
    S.conv = null;
  }
  draw();
  await loadMemory(memWhose());
  const line = at != null && document.getElementById("rv-mem-" + at);
  if (line) line.scrollIntoView({ block: "center" }), line.focus();
}

// The Memory view as a phone's screen, under a bar with Back.
function rvMemScreen() {
  const own = memOwn();
  return bar("Memories", own ? "" : "What your Rivets share").replace('<header class="top">', '<header class="top"><button class="btn ghost icon back" data-act="back" aria-label="Back">' + I("back") + "</button>") + offlineBanner() + rvMemory();
}

// A Rivet finished a turn and may have kept a line: the open Rivet's memories are read again for
// its details, unless the Memory view is open, where a read would take what's being typed.
function rvMemStale() {
  const r = detailsRivet();
  if (r && RV.mem["rivet:" + r.id] && RV.view !== "memory" && S.tab !== "memory" && !RV.loading["rivet:" + r.id]) loadMemory("rivet:" + r.id);
}

// Who reads the shared memory: every Rivet, or the ones chosen, as on a computer.
function rvReaders(m, ro) {
  const chosen = Array.isArray(m.readers);
  const off = ro ? " disabled" : "";
  const radio = (value, text) => '<label class="check"><input type="radio" name="rv-readers" value="' + value + '"' + ((value === "chosen") === chosen ? " checked" : "") + off + "> " + text + "</label>";
  let h = '<div class="field rv-readers"><span>Who reads it</span>' + radio("all", "Every Rivet, and new ones") + radio("chosen", "Chosen Rivets");
  if (chosen) {
    h += '<div class="rv-members">';
    for (const x of rivets().filter((x) => !x.archived)) h += '<label class="rv-member"><input type="checkbox" class="rv-reader" data-rivet="' + esc(x.id) + '"' + (m.readers.includes(x.id) ? " checked" : "") + off + "> " + esc(x.name) + "</label>";
    h += "</div>";
  }
  return h + "</div>";
}

// Turns reading the shared memory on or off for one Rivet; turning one off while every Rivet
// reads it keeps it for the others there are now.
function setReader(m, id, on) {
  const ids = rivets().filter((x) => !x.archived).map((x) => x.id);
  const now = Array.isArray(m.readers) ? m.readers.slice() : ids;
  return on ? (now.includes(id) ? now : now.concat([id])) : now.filter((x) => x !== id);
}

async function loadMemory(whose) {
  RV.loading[whose] = 1;
  try {
    const got = await api("GET", "/api/v1/riveting/memory/" + encodeURIComponent(whose));
    RV.mem[whose] = Object.assign({ add: "", error: "" }, RV.mem[whose] || {}, got, { drafts: {} });
  } catch (e) {
    RV.mem[whose] = { items: [], used: 0, max: 4096, add: "", error: e.message, drafts: {} };
  }
  delete RV.loading[whose];
  draw();
}

// Writes the lines back as the memory file's own text, then reads what the server kept.
async function putMemory(whose, items, readers) {
  const m = RV.mem[whose];
  const part = (pinned, head) => {
    const here = items.filter((it) => it.pinned === pinned);
    return here.length ? "## " + head + "\n" + here.map((it) => "- " + it.text.replace(/\s+/g, " ").trim()).join("\n") + "\n" : "";
  };
  try {
    const body = { text: part(true, "Pinned") + part(false, "Remembered") };
    if (readers !== undefined) body.readers = readers;
    await api("PUT", "/api/v1/riveting/memory/" + encodeURIComponent(whose), body);
    m.error = "";
    await loadMemory(whose);
  } catch (e) {
    m.error = e.message;
    draw();
  }
}

// --- The details sidebar ----------------------------------------------------------------------

// The button that opens the details over the chat, in a phone's header and a narrow window's.
const detailsButton = () => '<button class="btn ghost icon" data-act="rv-sheet" title="Show the details" aria-label="Details" aria-haspopup="dialog">' + I("sidebar") + "</button>";

// The details over the chat, with Back to close them: the whole screen on a phone, a panel at the
// right with the chat dimmed behind it in a wider window. Back on the phone closes them too.
function rvSheet() {
  const r = detailsRivet();
  return RV.sheet && r && !fitsDetails() ? '<div class="rv-sheet-back" data-act="rv-sheet-close"></div>' + rvDetails(r, true) : "";
}

function openSheet() {
  RV.sheet = true;
  history.pushState({ conv: S.conv, details: true }, "");
  draw();
  const back = $(".rv-sheet-top .btn");
  if (back) back.focus();
}

// Closing goes back past the entry opening them made, so Back afterwards leaves the chat.
function closeSheet() {
  if (history.state && history.state.details) return history.back();
  RV.sheet = false;
  draw();
}

function rvDetails(r, sheet) {
  if (!RV.edit || RV.edit.id !== r.id) (RV.edit = { id: r.id, name: r.name, title: r.title || "", soul: r.soul || "" }), (RV.error = ""), (RV.inline = ""), (RV.soul = false);
  const can = ownsRivets();
  const ro = can ? "" : " disabled";
  const color = (r.face && r.face.color) || FACE_COLORS[0];
  const swatches = FACE_COLORS.map((c) => '<button class="rv-swatch" data-act="rv-color" data-color="' + c + '" aria-label="Color ' + c + '" aria-pressed="' + (c === color.toLowerCase()) + '"' + ro + "></button>").join("");
  // The name and the title are edited where they show: a click turns either into a field.
  const inline = (key, cls, text, empty, label, max) => {
    if (RV.inline === key) return '<input class="rv-inline-input ' + cls + '" id="rv-' + key + '" maxlength="' + max + '" aria-label="' + label + '" placeholder="' + empty + '" value="' + esc(RV.edit[key]) + '">';
    if (!can) return text ? '<div class="' + cls + '">' + esc(text) + "</div>" : "";
    return '<button class="rv-inline ' + cls + (text ? "" : " empty") + '" data-act="rv-inline" data-key="' + key + '" title="' + label + '">' + '<span class="ell">' + esc(text || empty) + "</span>" + I("edit", "sm rv-pen") + "</button>";
  };
  const soul = (r.soul || "").split("\n").find((l) => l.trim()) || "";
  const prop = (act, label, value, open) => '<button class="rv-prop" data-act="' + act + '"' + (open != null ? ' aria-haspopup="' + open + '"' : "") + ro + '><span class="rv-prop-k">' + label + '</span><span class="rv-prop-v ell">' + value + "</span>" + (can ? I("down", "sm") : "") + "</button>";
  return (
    '<aside class="pane side rv-details' + (sheet ? ' rv-sheet" role="dialog" aria-modal="true"' : '"') + ' aria-label="' + esc(r.name) + '\'s details">' +
    (sheet ? '<header class="top rv-sheet-top"><button class="btn ghost icon" data-act="rv-sheet-close" title="Back to the chat" aria-label="Back">' + I("back") + '</button><h1 class="titles"><span class="ell">Details</span></h1></header>' : "") +
    '<div class="scroll" id="rv-details"><div class="rv-dbody">' +
    '<div class="rv-me">' + (can ? '<button class="rv-face" data-act="rv-face" aria-haspopup="menu" title="Change the face" aria-label="Change the face">' + face(r) + "</button>" : face(r)) + inline("name", "ttl", r.name, "Name", "Rename", 40) + inline("title", "muted", r.title || "", "Add a title", "Change the title", 60) + (r.face && r.face.picture ? "" : '<div class="rv-swatches" role="group" aria-label="Color">' + swatches + "</div>") + "</div>" +
    (RV.error ? '<p class="err" role="alert">' + esc(RV.error) + "</p>" : "") +
    '<div class="rv-props">' +
    prop("rv-provider", "Provider", esc(rvModelName(r.model)), "menu") +
    prop("rv-replies", "Replies", esc((REPLIES.find(([v]) => v === (r.replies || "")) || REPLIES[0])[1]), "menu") +
    (r.computer ? prop("rv-computer", "Computer", r.computer.on ? (r.computer.failed ? '<span class="rv-bad">Couldn\'t start</span>' : r.computer.running ? "Running" : "On") : "Off", "menu") : "") +
    (r.computer && r.computer.on && r.computer.failed ? '<p class="hint rv-failed">' + esc("The server's owner needs to look at it. " + r.computer.failed) + "</p>" : "") +
    (r.computer && r.computer.on && r.computer.where === "boat" ? '<p class="hint rv-boat">' + esc(boatLine(r.computer)) + "</p>" : "") +
    (r.computer && r.computer.on ? '<button class="btn rv-watch" data-act="rv-watch">' + I("computer", "sm") + "Watch Screen</button>" : "") +
    '<div class="rv-soul-at">' + prop("rv-soul", "Soul", soul ? esc(soul) : '<span class="muted">Not set</span>', "dialog") + (RV.soul && can ? rvSoulPop() : "") + "</div>" +
    "</div>" +
    rtSide(r) +
    rvMemSide(r) +
    (computer() ? rvAdvanced(r) : '<p class="hint">Destroy this Rivet, or choose what it may change without asking, on a paired computer.</p>') +
    "</div></div></aside>"
  );
}

// The Rivet's provider and model as its row says it: the default and what it comes to, a
// provider, or a model. A Rivet with no provider answers on the first one installed on the server.
function rvModelName(setting) {
  const f = mpParse(setting);
  if (!f.p) {
    const d = ((S.ov && S.ov.engines) || []).find((e) => e.installed);
    return d ? "Default (" + d.name + ")" : "Default provider";
  }
  const e = MODELS().find(([id]) => id === f.p);
  if (!e) return setting;
  const m = f.model && mpFind(f.p, f.model);
  return m ? m.name : f.model || e[1];
}

// The Soul row's editor, over the details in a wide window and as a sheet on a narrow one.
function rvSoulPop() {
  return (
    '<div class="rv-pop-back" data-act="rv-soul-back"></div><div class="rv-pop" role="dialog" aria-label="Soul">' +
    '<div class="rv-pop-hd">Soul</div><textarea class="input" id="rv-soul" rows="8" placeholder="How this Rivet thinks and talks">' + esc(RV.edit.soul) + "</textarea>" +
    '<p class="hint">This Rivet reads it, with its title, before every answer.</p>' +
    '<div class="row rv-pop-acts"><button class="btn ghost" data-act="rv-soul-cancel">Cancel</button><button class="btn accent" data-act="rv-soul-save">Save</button></div></div>'
  );
}

// Advanced, folded at the bottom: the danger zone, one box of actions that can't be taken back
// lightly, each with what it does and its button. More go in it as items of their own.
function rvAdvanced(r) {
  const items = [["Destroy this Rivet", esc(r.name) + " leaves the sidebar. Its chat and memory are kept, and you can restore it.", "rv-destroy", "Destroy Rivet…"]];
  // What this Rivet's changes to Rivets' names, titles and faces may do without a card. Only the
  // person turns these on, from a paired computer.
  const may = r.may || {};
  const box = (key, label) => '<label class="rv-may"><input type="checkbox" class="rv-may-box" data-key="' + key + '"' + (may[key] ? " checked" : "") + "> " + label + "</label>";
  const team = (((S.ov && S.ov.layout) || {}).sections || []).some((s) => s.lead && s.rivets.includes(s.lead) && s.rivets.includes(r.id)) && ((S.ov && S.ov.layout) || {}).overall !== r.id;
  const switches =
    '<div class="rv-mays">' + box("own", "Can change its own name, title and face") + box("others", "Can change other Rivets' name, title and face") +
    '<p class="hint">When off, each change waits in the chat as a card for you.' + (team ? " On a team, it changes only its own team's Rivets." : "") + "</p></div>";
  return (
    '<div class="rv-adv"><button class="rv-fold" data-act="rv-advanced" aria-expanded="' + !!RV.advanced + '">' + I(RV.advanced ? "down" : "next", "sm") + "Advanced</button>" +
    (RV.advanced ? switches : "") +
    (RV.advanced ? '<div class="rv-danger" role="group" aria-label="Danger zone">' + items.map(([t, what, act, b]) => '<div class="rv-danger-item"><div class="rv-danger-t">' + t + '</div><p class="hint">' + what + '</p><button class="btn danger-line" data-act="' + act + '">' + b + "</button></div>").join("") + "</div>" : "") +
    "</div>"
  );
}

// The Provider row's menu: the default, then each provider with its own default and its models.
function providerMenu(el, r) {
  const f = mpParse(r.model);
  const base = f.effort ? mpSetting(f.p, f.model, "") : r.model || "";
  const engines = (S.ov && S.ov.engines) || [];
  const pick = (model) => ({ go: () => saveRivet(r.id, { model }) });
  const items = [{ text: rvModelName(""), checked: base === "", ...pick("") }];
  for (const [id, label, list] of MODELS()) {
    const e = engines.find((x) => x.id === id);
    const note = e && !e.installed ? ", not installed" : e && !e.signed_in ? ", not signed in" : "";
    items.push("-", { label: label + note }, { text: label + "'s default model", checked: base === id, ...pick(id) });
    for (const m of list) items.push({ text: m.name, checked: base === id + ":" + m.id, ...pick(id + ":" + m.id) });
  }
  const b = el.getBoundingClientRect();
  rvMenu(b.right - 240, b.bottom + 4, items);
}

// Where a computer at Boat stands with Boat's 14 days: when Burrow Bubble last woke it so Boat
// keeps its files, which Boat bills for, or that Boat may remove it.
function boatLine(c) {
  // One made before computers were made with Boat's monitoring off.
  const history = c.history ? " Boat keeps a 7-day history of what it prints until the owner makes it again." : "";
  if (!c.keep_alive) return "At Boat, which may remove it after 14 days unused." + history;
  if (!c.kept) return "At Boat. Woken for a minute every 10 days unused, which Boat bills for." + history;
  return "At Boat. Last kept alive " + new Date(c.kept * 1000).toLocaleDateString(undefined, { month: "short", day: "numeric" }) + "; Boat bills for that minute." + history;
}

// A Rivet's own computer, on a server whose owner set computers up: on or off, and whether it
// reaches the internet. It runs beside the server or at Boat, and holds none of the person's files.
function computerMenu(el, r) {
  const b = el.getBoundingClientRect();
  const c = r.computer;
  const gb = +(c.memory_mb / 1024).toFixed(1);
  const set = (change) => saveRivet(r.id, { computer: change });
  rvMenu(b.right - 260, b.bottom + 4, [
    { label: (c.on && c.failed ? "Couldn't start. " : "") + "Its own Linux computer " + (c.where === "boat" ? "at Boat" : c.where === "incus" ? "in your Incus" : "on this server") + ", with " + gb + " GB of memory" },
    { text: "On", checked: c.on, go: () => set({ on: true }) },
    { text: "Off", checked: !c.on, go: () => set({ on: false }) },
    "-",
    { text: "Internet", checked: c.network, off: !c.on || !computer(), go: () => set({ network: !c.network }) },
  ]);
}

function repliesMenu(el, r) {
  const b = el.getBoundingClientRect();
  rvMenu(b.right - 200, b.bottom + 4, REPLIES.map(([v, label]) => ({ text: label, checked: (r.replies || "") === v, go: () => saveRivet(r.id, { replies: v }) })));
}

// Ends the name or title being edited in place: kept when saved, else put back.
function endInline(save) {
  const key = RV.inline;
  const r = detailsRivet();
  if (!key || !r) return;
  RV.inline = "";
  const text = RV.edit[key].trim();
  const was = key === "name" ? r.name : r.title || "";
  RV.edit[key] = was;
  if (save && text !== was && (text || key === "title")) {
    RV.edit[key] = text;
    saveRivet(r.id, { [key]: text });
  }
  draw();
}

// A click on the face: a picture in place of the drawing, or the drawing back.
function faceMenu(el, r) {
  const b = el.getBoundingClientRect();
  const items = [{ text: "Choose a Picture…", go: () => choosePicture(r.id) }];
  if (r.face && r.face.picture) items.push({ text: "Use the Drawing", go: () => putFace(r.id, null) });
  rvMenu(b.left, b.bottom + 4, items);
}

// The picture is cut to its middle square and made 256 pixels wide here, as the window does,
// so only a small PNG is sent.
function choosePicture(id) {
  const input = h("input", { type: "file", accept: "image/*", hidden: true });
  input.onchange = async () => {
    const file = input.files[0];
    input.remove();
    if (!file) return;
    try {
      const img = await createImageBitmap(file);
      const side = Math.min(img.width, img.height);
      const out = Math.min(256, side);
      const canvas = h("canvas", { width: out, height: out });
      canvas.getContext("2d").drawImage(img, (img.width - side) / 2, (img.height - side) / 2, side, side, 0, 0, out, out);
      putFace(id, await new Promise((done) => canvas.toBlob(done, "image/png")));
    } catch (e) {
      RV.error = "That picture couldn't be read. Pick a PNG, JPEG or WebP picture.";
      draw();
    }
  };
  input.addEventListener("cancel", () => input.remove());
  document.body.append(input);
  input.click();
}

async function putFace(id, png) {
  try {
    const res = await fetch("/api/v1/riveting/rivets/" + encodeURIComponent(id) + "/face", { method: png ? "PUT" : "DELETE", credentials: "same-origin", body: png || undefined });
    if (!res.ok) throw new Error((await res.json().catch(() => ({}))).error || "The face couldn't be changed (" + res.status + ").");
    RV.error = "";
  } catch (e) {
    RV.error = e.message;
    draw();
  }
}

async function saveRivet(id, change) {
  try {
    await api("PATCH", "/api/v1/riveting/rivets/" + encodeURIComponent(id), change);
    RV.error = "";
  } catch (e) {
    RV.error = e.message;
    draw();
  }
}

// --- Dialogs -----------------------------------------------------------------------------------

// A dialog over the app: its title, what's in it, and its buttons. It goes on Escape, on Cancel
// and on a click beside it.
function dialog(title, kids, buttons) {
  const wrap = h("div", { class: "sheet-wrap rv-dialog" });
  const err = h("p", { class: "err", role: "alert" });
  const box = h("form", { class: "sheet", role: "dialog", "aria-modal": "true", "aria-label": title, novalidate: true }, [h("h2", { text: title }), ...kids, err, h("div", { class: "acts" }, buttons)]);
  wrap.append(box);
  const close = () => wrap.remove();
  wrap.addEventListener("click", (e) => e.target === wrap && close());
  wrap.addEventListener("keydown", (e) => e.key === "Escape" && close());
  for (const b of box.querySelectorAll("button.ghost")) b.addEventListener("click", close);
  document.body.append(wrap);
  const first = box.querySelector("input, select, textarea, button");
  if (first) first.focus();
  return { box, err, close };
}

// Runs a dialog's change: it closes when it's done, or shows what went wrong.
function onSubmit(d, go) {
  d.box.addEventListener("submit", async (e) => {
    e.preventDefault();
    const button = d.box.querySelector("button.accent, button.danger");
    if (button) button.disabled = true;
    d.err.textContent = "";
    try {
      await go();
      d.close();
    } catch (err) {
      d.err.textContent = err.message;
      if (button) button.disabled = false;
    }
  });
}

function addRivet() {
  const used = rivets().filter((x) => !x.archived).map((x) => ((x.face && x.face.color) || "").toLowerCase());
  let color = FACE_COLORS.find((c) => !used.includes(c)) || FACE_COLORS[rivets().length % FACE_COLORS.length];
  const name = input({ required: true, maxlength: 40, placeholder: "Nova" });
  const title = input({ maxlength: 60, placeholder: "Travel" });
  const soul = h("textarea", { class: "input", rows: 4, placeholder: "How this Rivet thinks and talks" });
  const model = h("select", { class: "input" }, [h("option", { value: "", text: "Default provider" })].concat(MODELS().map(([id, label]) => h("option", { value: id, text: label }))));
  const swatches = h("div", { class: "rv-swatches", role: "group", "aria-label": "Color" });
  const paint = () => swatches.replaceChildren(...FACE_COLORS.map((c) => h("button", { type: "button", class: "rv-swatch", "data-color": c, "aria-label": "Color " + c, "aria-pressed": String(c === color), onclick: () => ((color = c), paint()) })));
  paint();
  const d = dialog("Add a Rivet", [h("div", { class: "two" }, [field("Name", name), field("Title", title, "What this Rivet does")]), field("Provider", model), field("Soul", soul), h("div", { class: "field" }, [h("span", { text: "Color" }), swatches])], [h("button", { class: "btn accent", text: "Add Rivet" }), btn("Cancel", "ghost")]);
  rvPaint(d.box);
  swatches.addEventListener("click", () => rvPaint(d.box));
  onSubmit(d, async () => {
    if (!name.value.trim()) throw new Failed(400, "Give this Rivet a name.");
    const made = await api("POST", "/api/v1/riveting/rivets", { name: name.value.trim(), title: title.value.trim(), soul: soul.value, model: model.value });
    await api("PATCH", "/api/v1/riveting/rivets/" + encodeURIComponent(made.id), { face: { color } }).catch(() => {});
    RV.view = "chat";
    RV.details = true;
    openConv(made.conv);
  });
}

// New Room, or Room Settings for the room open.
function roomWindow(room) {
  const shown = rivets().filter((x) => !x.archived);
  const name = input({ required: true, maxlength: 60, placeholder: "What the room is for", value: room ? room.name : "" });
  const picked = new Set(room ? room.members || [] : []);
  const lead = h("select", { class: "input" });
  const fillLead = () => {
    const was = lead.value || (room && room.lead) || "";
    lead.replaceChildren(h("option", { value: "", text: "No lead" }), ...shown.filter((x) => picked.has(x.id)).map((x) => h("option", { value: x.id, text: x.name, selected: x.id === was })));
    lead.value = picked.has(was) ? was : "";
  };
  const boxes = shown.map((x) => {
    const box = h("input", { type: "checkbox", checked: picked.has(x.id), onchange: (e) => (e.target.checked ? picked.add(x.id) : picked.delete(x.id), fillLead()) });
    return h("label", { class: "rv-member" }, [box, h("span", { html: face(x, true) }), h("span", { class: "grow", text: x.name + (x.title ? " · " + x.title : "") })]);
  });
  fillLead();
  const buttons = [h("button", { class: "btn accent", text: room ? "Save" : "Make Room" }), btn("Cancel", "ghost")];
  if (room) buttons.push(btn("Delete Room…", "dangertext", () => (d.close(), deleteRoom(room))));
  const d = dialog(room ? "Room Settings" : "New Room", [field("Name", name), h("div", { class: "field" }, [h("span", { text: "Rivets in the room" }), h("div", { class: "rv-members" }, boxes)]), field("Lead", lead, "The lead answers a message that names no one, and splits the work.")], buttons);
  onSubmit(d, async () => {
    if (!name.value.trim()) throw new Failed(400, "Give the room a name.");
    if (picked.size < 2) throw new Failed(400, "Pick two Rivets or more.");
    const body = { name: name.value.trim(), members: shown.filter((x) => picked.has(x.id)).map((x) => x.id), lead: lead.value };
    if (room) return api("PATCH", "/api/v1/riveting/rooms/" + encodeURIComponent(room.id), body);
    const made = await api("POST", "/api/v1/riveting/rooms", body);
    RV.view = "chat";
    openConv(made.conv);
  });
}

function confirmDialog(title, text, label, go) {
  const d = dialog(title, [h("p", { text })], [h("button", { class: "btn danger", text: label }), btn("Keep It", "ghost")]);
  onSubmit(d, go);
}

function deleteRoom(room) {
  confirmDialog("Delete " + room.name + "?", "Everything said in the room and its memory are deleted. Its cards stay on the board, and each Rivet keeps its chat. This can't be undone.", "Delete Room", async () => {
    await api("DELETE", "/api/v1/riveting/rooms/" + encodeURIComponent(room.id));
    S.conv = null;
    draw();
  });
}

// Archives a Rivet. Destroy this Rivet in the details asks the same, under its own name.
function archiveRivet(r, destroy) {
  const leads = ((S.ov && S.ov.rooms) || []).filter((room) => room.lead === r.id).map((room) => room.name);
  const more = leads.length ? " " + leads.join(" and ") + (leads.length === 1 ? " needs" : " need") + " a new lead." : "";
  confirmDialog((destroy ? "Destroy " : "Archive ") + r.name + "?", r.name + " leaves the sidebar. Its chat and memory are kept, and you can restore it." + more, destroy ? "Destroy Rivet" : "Archive", () => api("PATCH", "/api/v1/riveting/rivets/" + encodeURIComponent(r.id), { archived: true }));
}

function deleteRivet(r) {
  confirmDialog("Delete " + r.name + "?", r.name + "'s chat, its messages with other Rivets, its cards and its memory are deleted. Rooms keep what " + r.name + " said. This can't be undone.", "Delete Rivet", async () => {
    await api("DELETE", "/api/v1/riveting/rivets/" + encodeURIComponent(r.id));
    S.conv = null;
    draw();
  });
}

// Colors the swatches, which the page's policy can't do with a style attribute.
// Your messages' color in a Rivet's own chat when Look asks for the Rivet's: the attribute rvPaint
// makes into --mine and --on-mine, which app.css uses before the accent. Rooms keep the accent.
function mineColor(r) {
  const c = r && r.face && r.face.color;
  return RivetLook.options().bubbles === "rivet" && /^#[0-9a-f]{6}$/i.test(c || "") ? ' data-mine="' + c.toLowerCase() + '"' : "";
}

function rvPaint(root) {
  for (const s of (root || app).querySelectorAll(".rv-swatch[data-color]")) s.style.background = s.dataset.color;
  for (const c of (root || app).querySelectorAll(".conv[data-mine]")) {
    c.style.setProperty("--mine", c.dataset.mine);
    c.style.setProperty("--on-mine", RivetLook.onFill(c.dataset.mine));
  }
  paintTiles(root || app);
}

// --- What app.js hands over --------------------------------------------------------------------

// A conversation was opened from the list.
function rvOpened() {
  if (overview()) RV.view = "chat";
  // The Memory view follows to a Rivet or a room, and gives way to a conversation with no memory.
  if (RV.view === "memory" && !whoseOf() && !sharedShows("memory")) RV.view = "chat";
  if (RV.view === "memory" && sharedShows("memory")) loadExtra(S.conv, "memory").then(draw, () => {});
  RV.memAt = null;
  RV.react = "";
  RV.query = "";
}

async function rvClick(act, el) {
  const r = openRivet();
  if (act === "rv-more") {
    const at = el.getBoundingClientRect();
    return rvMenu(at.left, at.bottom + 4, [{ text: "Routines", go: () => ((RT.rivet = ""), rtShow()) }, { text: "Memories", go: () => rvShowMemory(whoseOf() || "shared") }]);
  }
  if (act === "rv-mem-all") return rvShowMemory(el.dataset.whose);
  if (act === "rv-mem-open") return rvShowMemory(el.dataset.whose, +el.dataset.i);
  if (act === "rv-view") {
    // A room's memory button, pressed again, goes back to its chat.
    RV.view = el.getAttribute("aria-pressed") === "true" ? "chat" : el.dataset.view;
    if (RV.view === "memory") (RV.shared = false), (RV.memAt = null);
    draw();
    const lent = sharedShows(RV.view);
    if (lent) return loadExtra(S.conv, RV.view).then(draw, (e) => toast(e.message));
    if (RV.view === "board") await loadBoard().then(draw, (e) => toast(e.message));
    if (RV.view === "routines") await rtChanged();
    if (RV.view === "memory") loadMemory(memWhose());
    if (RV.view === "chat" && S.conv) await loadConv(S.conv).then(draw, () => {});
    return;
  }
  if (act === "rv-add") return addRivet();
  if (act === "rv-room") return roomWindow(null);
  if (act === "rv-room-settings") return roomWindow(openRoom());
  if (act === "rv-archived") return (RV.archived = !RV.archived), draw();
  if (act === "rv-section-new") return sectionWindow(null);
  if (act === "rv-collapse") return changeLayout((L) => {
    const s = L.sections.find((x) => x.id === el.dataset.section);
    if (s) s.collapsed = !s.collapsed;
  });
  if (act === "rv-details") return (RV.details = !RV.details), remember(DETAILS, RV.details), draw();
  if (act === "rv-sidebar") return (RV.side = !RV.side), remember(SIDEBAR, RV.side), draw();
  if (act === "rv-sheet") return openSheet();
  if (act === "rv-sheet-close") return closeSheet();
  if (act === "rv-destroy" && r) return archiveRivet(r, true);
  if (act === "rv-inline" && r) {
    RV.inline = el.dataset.key;
    RV.edit[RV.inline] = RV.inline === "name" ? r.name : r.title || "";
    draw();
    const field = $("#rv-" + RV.inline);
    if (field) field.focus(), field.select();
    return;
  }
  if (act === "rv-provider" && r) return providerMenu(el, r);
  if (act === "rv-replies" && r) return repliesMenu(el, r);
  if (act === "rv-computer" && r) return computerMenu(el, r);
  if (act === "rv-watch" && r) return watchScreen(r);
  if (act === "rv-soul" && r) {
    RV.edit.soul = r.soul || "";
    RV.soul = true;
    draw();
    const field = $("#rv-soul");
    if (field) field.focus();
    return;
  }
  // A click beside the Soul editor closes it only when nothing typed would be lost.
  if (act === "rv-soul-back" && r && RV.edit.soul !== (r.soul || "")) return;
  if ((act === "rv-soul-cancel" || act === "rv-soul-back") && r) return (RV.soul = false), (RV.edit.soul = r.soul || ""), draw();
  if (act === "rv-soul-save" && r) {
    RV.soul = false;
    draw();
    return saveRivet(r.id, { soul: RV.edit.soul });
  }
  if (act === "rv-advanced") return (RV.advanced = !RV.advanced), draw();
  if (act === "rv-restore" && r) return saveRivet(r.id, { archived: false });
  if (act === "rv-delete" && r) return deleteRivet(r);
  if (act === "rv-color" && r) return saveRivet(r.id, { face: { color: el.dataset.color } });
  if (act === "rv-face" && r) return faceMenu(el, r);
  if (act === "rv-fold") return (RV.open[el.dataset.key] = !RV.open[el.dataset.key]), draw();
  const i = +el.dataset.i;
  if (act === "rv-react") return (RV.react = RV.react === S.conv + ":" + i ? "" : S.conv + ":" + i), draw();
  if (act === "rv-react-toggle") {
    RV.react = "";
    draw();
    return api("POST", conversationPath(S.conv) + "/lines/" + i + "/reactions", { emoji: el.dataset.emoji }).catch((e) => toast(e.message));
  }
  if (act === "rv-undo") return api("POST", conversationPath(S.conv) + "/lines/" + i + "/undo-note").catch((e) => toast(e.message));
  if (act === "rv-mem-tab") {
    RV.shared = el.dataset.shared === "1";
    draw();
    return loadMemory(memWhose());
  }
  const whose = memWhose();
  const m = whose && RV.mem[whose];
  if (!m) return;
  if (act === "rv-pin") return putMemory(whose, m.items.map((it, j) => (j === i ? { text: it.text, pinned: !it.pinned } : it)));
  if (act === "rv-forget") return putMemory(whose, m.items.filter((it, j) => j !== i));
}

rvRoot.addEventListener("input", (e) => {
  const t = e.target;
  if (t.id === "rv-search") {
    RV.query = t.value;
    return draw();
  }
  if (t.id === "rv-mem-add") return (RV.mem[memWhose()].add = t.value);
  if (t.id.startsWith("rv-mem-") && t.dataset.i != null) return (RV.mem[memWhose()].drafts[t.dataset.i] = t.value);
  if (t.id === "rv-token") return (RV.token = t.value);
  if (t.id === "say" && S.wide) return mentions(t);
  // The name, the title and the soul are kept as typed until they're saved.
  if (RV.edit && ["rv-name", "rv-title", "rv-soul"].includes(t.id)) RV.edit[t.id.slice(3)] = t.value;
});

rvRoot.addEventListener("change", (e) => {
  const t = e.target;
  const sm = RV.mem.shared;
  if (t.name === "rv-readers" && sm) return putMemory("shared", sm.items, t.value === "chosen" ? rivets().filter((x) => !x.archived).map((x) => x.id) : null);
  if (t.classList.contains("rv-reader") && sm) return putMemory("shared", sm.items, setReader(sm, t.dataset.rivet, t.checked));
  const r = detailsRivet();
  if (t.classList.contains("rv-may-box") && r) return saveRivet(r.id, { may: { [t.dataset.key]: t.checked } });
  if (t.id && t.id.startsWith("rv-mem-") && t.dataset.i != null) {
    const whose = memWhose();
    const m = RV.mem[whose];
    const text = t.value.replace(/\s+/g, " ").trim();
    const i = +t.dataset.i;
    if (!m || text === m.items[i].text) return;
    putMemory(whose, text ? m.items.map((it, j) => (j === i ? { text, pinned: it.pinned } : it)) : m.items.filter((it, j) => j !== i));
  }
});

rvRoot.addEventListener("submit", (e) => {
  if (e.target.id === "rv-mem-form") {
    e.preventDefault();
    const whose = memWhose();
    const m = RV.mem[whose];
    const text = (m.add || "").replace(/\s+/g, " ").trim();
    if (!text) return;
    if (m.items.some((it) => it.text.toLowerCase() === text.toLowerCase())) return (m.add = ""), draw();
    if (m.used + text.length + 4 > m.max) return (m.error = "This memory is full. Forget a line, then add this one."), draw();
    m.add = "";
    return putMemory(whose, m.items.concat([{ text, pinned: false }]));
  }
  if (e.target.classList.contains("rv-token")) {
    e.preventDefault();
    const id = e.target.dataset.rivet;
    const token = e.target.querySelector("input").value;
    if (!token.trim()) return;
    RV.token = "";
    api("POST", "/api/v1/riveting/rivets/" + encodeURIComponent(id) + "/token", { token }).catch((err) => toast(err.message));
  }
});

// @names in a room: the Rivets in it whose names start with what's typed after the @, offered
// above the composer. Tab or a click completes the name.
function mentionMatch(t) {
  const room = openRoom();
  if (!room) return null;
  const m = t.value.slice(0, t.selectionStart).match(/(^|\s)@([\p{L}\p{N}_-]*)$/u);
  if (!m) return null;
  const typed = m[2].toLowerCase();
  const names = (room.members || []).map(rivetBy).filter(Boolean).map((x) => x.name).concat(["everyone"]).filter((n) => n.toLowerCase().startsWith(typed) && n.toLowerCase() !== typed);
  return names.length ? { at: t.selectionStart - m[2].length, end: t.selectionStart, names } : null;
}

function mentions(t) {
  const box = app.querySelector(".rv-mentions");
  if (!box) return;
  const m = mentionMatch(t);
  box.hidden = !m;
  box.innerHTML = m ? m.names.map((n) => '<button type="button" data-name="' + esc(n) + '">' + (rivetBy(n) ? face(rivetBy(n), true) : "") + "@" + esc(n) + "</button>").join("") : "";
}

function complete(t, name) {
  const m = mentionMatch(t);
  if (!m) return;
  t.value = t.value.slice(0, m.at) + name + " " + t.value.slice(m.end);
  const at = m.at + name.length + 1;
  t.setSelectionRange(at, at);
  S.drafts[S.conv] = t.value;
  t.focus();
  mentions(t);
}

// The list goes when the field loses focus; pressing a name keeps the focus in the field.
rvRoot.addEventListener("mousedown", (e) => e.target.closest(".rv-mentions button") && e.preventDefault());
rvRoot.addEventListener("focusout", (e) => {
  const box = e.target.id === "say" && rvRoot.querySelector(".rv-mentions");
  if (box) box.hidden = true;
});

rvRoot.addEventListener("click", (e) => {
  const b = e.target.closest(".rv-mentions button");
  const t = $("#say");
  if (b && t) complete(t, b.dataset.name);
});

// The name or title edited in place: Enter keeps it, Escape puts it back, and so does leaving
// the field, which keeps it. The Soul editor closes on Escape without saving.
rvRoot.addEventListener("keydown", (e) => {
  const id = e.target.id;
  if ((id === "rv-name" || id === "rv-title") && (e.key === "Enter" || e.key === "Escape")) return e.preventDefault(), endInline(e.key === "Enter");
  if (id === "rv-soul" && e.key === "Escape" && RV.soul) {
    const r = detailsRivet();
    RV.soul = false;
    if (r) RV.edit.soul = r.soul || "";
    return draw();
  }
  if (id === "rv-soul" && e.key === "Enter" && (e.ctrlKey || e.metaKey)) return e.preventDefault(), rvClick("rv-soul-save", e.target);
  if (e.key === "Escape" && RV.sheet && e.target.closest(".rv-sheet") && !RV.inline && !RV.soul) return closeSheet();
});
rvRoot.addEventListener("focusout", (e) => {
  // A field taken away by a redraw isn't being left.
  if ((e.target.id === "rv-name" || e.target.id === "rv-title") && RV.inline && e.target.isConnected) endInline(true);
});

rvRoot.addEventListener("keydown", (e) => {
  if (e.target.id !== "say" || e.key !== "Tab" || !S.wide) return;
  const m = mentionMatch(e.target);
  if (!m) return;
  e.preventDefault();
  complete(e.target, m.names[0]);
});

matchMedia("(min-width: 1240px)").addEventListener("change", () => S.me && S.wide && draw());
