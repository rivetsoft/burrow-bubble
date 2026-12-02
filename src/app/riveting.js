"use strict";
// Riveting in a wide window, laid out as the desktop window is: the views and the conversations
// down the left, the chat in the middle, and the open Rivet's details on the right, each change
// saved at once. Phones keep the simpler chat in app.js. Adding, changing and archiving Rivets,
// rooms and memories needs a computer's pairing, as it does on the server.

const DETAILS = "rivet-cloud-details";
const MODELS = [
  ["claude", "Claude", ["opus", "sonnet", "haiku"]],
  ["codex", "Codex", ["gpt-5.5", "gpt-5.5-codex", "o4-mini"]],
  ["grok", "Grok", ["grok-4.7", "grok-4.7-fast"]],
];
const REPLIES = [["", "Like the other Rivets"], ["stream", "As they're written"], ["wait", "When finished"]];
const FACE_COLORS = ["#e9dee5", "#e07aab", "#fff270", "#3ecf9a", "#40a3ca"];
const REACTIONS = [["👍", "Thumbs up"], ["❤", "Heart"], ["😂", "Laugh"], ["🎉", "Party"], ["👀", "Eyes"], ["🙏", "Thanks"], ["✅", "Done"], ["🤔", "Thinking"]];

const RV = {
  view: "chat", // chat, board or memory
  details: (() => {
    try {
      return localStorage.getItem(DETAILS) !== "false";
    } catch (e) {
      return true;
    }
  })(),
  archived: false, // the archived Rivets' list is open
  query: "", // the search in the conversation's header
  edit: null, // the open Rivet's details as typed: { id, name, title, soul }
  error: "",
  timer: 0,
  mem: {}, // whose -> { items, used, max, add, error }
  open: {}, // folded lines that are open, by conv key + index and kind
  react: "", // the line whose reactions are being picked, by conv key + index
  filter: "", // the board's conversation, or every one
  loading: {},
  token: "", // the API key being typed into a Needs you card
};

const computer = () => S.me && S.me.device.scope === "full";
const fitsDetails = () => matchMedia("(min-width: 1240px)").matches;
const openRivet = () => rivets().find((r) => r.conv === S.conv);
const openRoom = () => ((S.ov && S.ov.rooms) || []).find((r) => r.conv === S.conv);
const whoseOf = () => (openRivet() ? "rivet:" + openRivet().id : openRoom() ? "room:" + openRoom().id : null);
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
  const details = RV.details && r && fitsDetails() && RV.view !== "board";
  return '<div class="split">' + rvSide() + '<section class="pane">' + rvMain() + "</section>" + (details ? rvDetails(r) : "") + "</div>";
}

// --- The left column ---------------------------------------------------------------------------

function rvSide() {
  const views = [["chat", "chat", "Chat", !!S.conv], ["board", "board", "Board", !guest()], ["memory", "brain", "Memory", !!whoseOf()]];
  let h = '<aside class="pane side rv-side"><nav class="rv-views" aria-label="Views">';
  for (const [id, icon, label, on] of views) h += '<button class="btn ghost icon" data-act="rv-view" data-view="' + id + '" title="' + label + '" aria-label="' + label + '"' + (on ? "" : " disabled") + ' aria-current="' + (RV.view === id) + '">' + I(icon) + "</button>";
  h += '</nav><div class="scroll" id="roster">';
  if (!S.ov) return h + '<div class="empty"><div class="spin"></div></div></div></aside>';
  if (guest()) return h + (S.shared.length ? rvShared() : '<p class="rv-none">Rooms people share with you show here.</p>') + "</div></aside>";
  if (S.ov.none) return h + '<p class="muted pad">' + esc(S.ov.none) + "</p></div></aside>";
  const shown = rivets().filter((x) => !x.archived);
  h += rvHeading("Rivets", 0, computer() ? ["rv-add", "Add a Rivet", true] : null);
  if (!shown.length) h += '<p class="rv-none">No Rivets yet. ' + (computer() ? "Add one to start a chat." : "Add one from a paired computer.") + "</p>";
  for (const x of shown) h += rvRow(x.conv, [x], x.name, x.title, x, askFor(x));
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

function rvHeading(text, n, add) {
  const button = add ? '<button class="btn ghost icon rv-plus" data-act="' + add[0] + '" title="' + esc(add[1]) + '" aria-label="' + esc(add[1]) + '"' + (add[2] ? "" : " disabled") + ">" + I("plus") + "</button>" : "";
  return '<div class="hd c' + n + ' rv-hd"><span class="t">' + text + '</span><span class="grow"></span>' + button + "</div>";
}

function rvRow(conv, people, name, title, it, ask, dim) {
  const faces = people.length > 1 ? '<span class="faces">' + people.map((p) => face(p, true)).join("") + "</span>" : face(people[0] || null, true);
  return (
    '<button class="item rv-row' + (dim ? " dim" : "") + '" data-act="open" data-conv="' + esc(conv) + '" aria-current="' + (S.conv === conv && RV.view !== "board") + '">' + faces +
    '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(name) + (title ? ' <span class="sub">' + esc(title) + "</span>" : "") + "</span>" + (it ? '<span class="sub tnum">' + when(it.last && it.last.at) + "</span>" : "") + "</span>" +
    (it ? '<span class="row"><span class="sub ell grow">' + lastLine(it) + "</span>" + (ask ? '<span class="chip warn">Needs you</span>' : "") + "</span>" : "") + "</span></button>"
  );
}

// The foot: archiving the open Rivet, or restoring or deleting it once it's archived.
function rvFoot() {
  const r = openRivet();
  if (!r || !computer()) return "";
  if (!r.archived) return '<div class="rv-foot"><button class="btn ghost" data-act="rv-archive">' + I("archive") + "Archive " + esc(r.name) + "…</button></div>";
  return '<div class="rv-foot"><button class="btn" data-act="rv-restore">Restore</button><button class="btn dangertext" data-act="rv-delete">' + I("trash") + "Delete…</button></div>";
}

// --- The middle --------------------------------------------------------------------------------

function rvMain() {
  if (RV.view === "board") return rvBoard();
  if (!S.conv) return emptyPane("chat", "Choose a chat", "Pick a Rivet or a room to read the chat and write to it.");
  if (RV.view === "memory" && whoseOf()) return rvHeader(false) + rvMemory();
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
  if (search) tools += '<label class="rv-search">' + I("search", "sm") + '<input class="input" id="rv-search" type="search" placeholder="Search this chat" aria-label="Search this chat" value="' + esc(RV.query) + '"></label>';
  if (room && computer()) tools += '<button class="btn ghost icon" data-act="rv-room-settings" title="Room Settings" aria-label="Room Settings">' + I("cog") + "</button>";
  if (detailsRivet() && fitsDetails()) tools += '<button class="btn ghost icon" data-act="rv-details" title="' + (RV.details ? "Hide the details" : "Show the details") + '" aria-label="Details" aria-pressed="' + RV.details + '">' + I("sidebar") + "</button>";
  return '<header class="top rv-top">' + faces + '<h1 class="titles"><span class="ell">' + esc(title) + "</span>" + (sub ? '<span class="muted ell">' + esc(sub) + "</span>" : "") + "</h1>" + tools + "</header>";
}

function rvChat() {
  const key = S.conv;
  const r = openRivet();
  const room = openRoom();
  const c = S.convs[key];
  const side = !r && !room && !sharedRoom(key);
  const working = busy(key) || (c && Object.values(c.lines).some((l) => l.state === "working"));
  let h = '<div class="scroll" id="chat"><div class="conv rv-conv">';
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
      h += rvLine(key, i, c.lines[i], !q && prev && prev.speaker === c.lines[i].speaker && prev.state !== "note" && !prev.aside);
      prev = c.lines[i];
    }
  }
  const ask = r && askFor(r);
  if (ask) h += rvAsk(r, ask);
  h += "</div></div>";
  return h + '<div class="rv-compose"><div class="rv-mentions" hidden></div>' + composer(key, side, working, r) + "</div>";
}

// One line as the desktop draws it: the face and name, how long it thought (opening the
// reasoning), the reply, its attachments and reactions, and the messages between two Rivets
// folded under one line.
function rvLine(key, i, l, follows) {
  const id = key + ":" + i;
  if (l.state === "note") {
    const undo = l.noted && !l.noted.undone && computer() ? '<button class="btn ghost" data-act="rv-undo" data-i="' + i + '">Undo</button>' : "";
    return '<div class="note' + (l.noted && l.noted.undone ? " undone" : "") + '">' + I("info", "sm") + esc(l.text) + undo + "</div>";
  }
  if (l.aside) return rvAside(key, i, l);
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
  const files = (l.files || []).length ? '<div class="rv-files">' + l.files.map((f) => '<span class="chip">' + I("clip", "sm") + esc(String(f).split("/").pop()) + "</span>").join("") + "</div>" : "";
  const reacts = (l.reactions || []).map((x) => key.startsWith("share:") ? '<span class="rv-react">' + esc(x) + "</span>" : '<button class="rv-react" data-act="rv-react-toggle" data-i="' + i + '" data-emoji="' + esc(x) + '" title="Take it off">' + esc(x) + "</button>").join("");
  const add = key.startsWith("side:") || key.startsWith("share:") ? "" : '<button class="rv-react add" data-act="rv-react" data-i="' + i + '" title="React" aria-label="React">' + I("smile", "sm") + "</button>";
  const picker = RV.react === id ? '<div class="rv-picker" role="group" aria-label="Reactions">' + REACTIONS.map(([e, name]) => '<button data-act="rv-react-toggle" data-i="' + i + '" data-emoji="' + e + '" title="' + name + '" aria-label="' + name + '">' + e + "</button>").join("") + "</div>" : "";
  const foot = '<div class="reacts rv-reacts">' + reacts + add + "</div>" + picker;
  if (me) return '<div class="ln me' + (l.state === "failed" ? " failed" : "") + '"><div class="body"><div class="bub">' + body + "</div>" + files + foot + '<span class="muted small">' + when(l.at) + "</span></div></div>";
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
  let acts = '<button class="btn ghost small" data-act="dismiss" data-rivet="' + esc(r.id) + '">Dismiss</button>';
  let form = "";
  if (computer() && ask.kind === "token") form = '<form class="row rv-token" data-rivet="' + esc(r.id) + '"><input class="input" id="rv-token" type="password" autocomplete="off" placeholder="API key" aria-label="API key" value="' + esc(RV.token || "") + '"><button class="btn accent">Give Key</button></form>';
  else if (computer()) acts = '<button class="btn small" data-act="page" data-page="providers">Open Providers</button>' + acts;
  else acts = '<span class="muted small">Answer it from a paired computer.</span>' + acts;
  return '<div class="card pad rv-ask" role="status"><div class="row"><span class="chip warn">' + I("lock", "sm") + 'Needs you</span><span class="grow"></span>' + acts + "</div><p>" + esc(ask.sentence) + "</p>" + form + "</div>";
}

function rvBoard() {
  const tasks = (S.board && S.board.tasks) || [];
  const convs = [];
  for (const t of tasks) if (t.conv && !convs.includes(t.conv)) convs.push(t.conv);
  const titleOf = (k) => (rivets().concat((S.ov && S.ov.rooms) || []).find((x) => x.conv === k) || {}).name || "";
  const named = convs.filter(titleOf);
  if (RV.filter && !named.includes(RV.filter)) RV.filter = "";
  const pick = named.length > 1 ? '<label class="rv-filter">Show cards from <select class="input" id="rv-filter"><option value="">Every conversation</option>' + named.map((k) => '<option value="' + esc(k) + '"' + (RV.filter === k ? " selected" : "") + ">" + esc(titleOf(k)) + "</option>").join("") + "</select></label>" : "";
  return bar("Board", "Cards move as your Rivets work on them.", pick) + offlineBanner() + '<div class="scroll" id="board">' + boardList(RV.filter) + "</div>";
}

// --- Memory ------------------------------------------------------------------------------------

function rvMemory() {
  const whose = whoseOf();
  const m = RV.mem[whose];
  const r = openRivet();
  const name = r ? r.name : openRoom().name;
  let h = '<div class="scroll" id="rv-mem"><div class="rv-mem">';
  h += "<h2>" + (r ? esc(name) + "'s memory" : "Room memory") + '</h2><p class="muted">' + (r ? esc(name) + " reads this before every answer, pinned and newest lines first." : "Every Rivet in the room reads this before it answers there, pinned and newest lines first.") + "</p>";
  if (!m) {
    if (!RV.loading[whose]) loadMemory(whose);
    return h + '<div class="empty"><div class="spin"></div></div></div></div>';
  }
  h += '<p class="muted small tnum">' + (m.used / 1024).toFixed(1) + " KB of " + Math.round(m.max / 1024) + " KB</p>";
  const ro = !computer() || (r && r.archived);
  if (!m.items.length) h += '<p class="muted">Nothing remembered yet. ' + (ro ? "" : "Add a line here, or " + (r ? esc(name) : "a Rivet in it") + " adds one while it works.") + "</p>";
  const order = m.items.map((it, i) => i).filter((i) => m.items[i].pinned).concat(m.items.map((it, i) => i).filter((i) => !m.items[i].pinned).reverse());
  order.forEach((i, n) => {
    const it = m.items[i];
    if (n === 0 || it.pinned !== m.items[order[n - 1]].pinned) h += '<div class="hd rv-mem-hd">' + (it.pinned ? "Pinned" : "Newest first") + "</div>";
    h += ro
      ? '<div class="rv-mem-line"><span class="grow">' + esc(it.text) + "</span></div>"
      : '<div class="rv-mem-line"><input class="input" id="rv-mem-' + i + '" data-i="' + i + '" value="' + esc(m.drafts[i] != null ? m.drafts[i] : it.text) + '" aria-label="Memory line">' +
        '<button class="btn ghost" data-act="rv-pin" data-i="' + i + '" title="' + (it.pinned ? "Stop putting this line first" : "Show this line first, and keep Rivets from forgetting it") + '">' + (it.pinned ? "Unpin" : "Pin") + "</button>" +
        '<button class="btn ghost" data-act="rv-forget" data-i="' + i + '" title="Take this line out of the memory">Forget</button></div>';
  });
  if (!ro) h += '<form class="rv-mem-line rv-mem-add" id="rv-mem-form"><input class="input" id="rv-mem-add" placeholder="Something to remember" aria-label="New memory line" value="' + esc(m.add || "") + '"><button class="btn accent">Add</button></form>';
  if (m.error) h += '<p class="err" role="alert">' + esc(m.error) + "</p>";
  return h + "</div></div>";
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
async function putMemory(whose, items) {
  const m = RV.mem[whose];
  const part = (pinned, head) => {
    const here = items.filter((it) => it.pinned === pinned);
    return here.length ? "## " + head + "\n" + here.map((it) => "- " + it.text.replace(/\s+/g, " ").trim()).join("\n") + "\n" : "";
  };
  try {
    await api("PUT", "/api/v1/riveting/memory/" + encodeURIComponent(whose), { text: part(true, "Pinned") + part(false, "Remembered") });
    m.error = "";
    await loadMemory(whose);
  } catch (e) {
    m.error = e.message;
    draw();
  }
}

// --- The details sidebar ----------------------------------------------------------------------

function rvDetails(r) {
  if (!RV.edit || RV.edit.id !== r.id) RV.edit = { id: r.id, name: r.name, title: r.title || "", soul: r.soul || "" }, (RV.error = "");
  const ro = computer() ? "" : " disabled";
  const color = (r.face && r.face.color) || FACE_COLORS[0];
  let models = '<option value="">' + "Default provider</option>";
  const engines = (S.ov && S.ov.engines) || [];
  const known = [""];
  for (const [id, label, list] of MODELS) {
    const e = engines.find((x) => x.id === id);
    if (engines.length && !e) continue;
    const note = e && !e.installed ? " (not installed)" : e && !e.signed_in ? " (not signed in)" : "";
    models += '<optgroup label="' + label + note + '"><option value="' + id + '">' + label + ", its default model</option>" + list.map((m) => '<option value="' + id + ":" + m + '">' + label + " " + m + "</option>").join("") + "</optgroup>";
    known.push(id, ...list.map((m) => id + ":" + m));
  }
  if (!known.includes(r.model || "")) models += '<option value="' + esc(r.model) + '">' + esc(r.model) + "</option>";
  models = models.replace('value="' + esc(r.model || "") + '"', 'value="' + esc(r.model || "") + '" selected');
  const replies = REPLIES.map(([v, label]) => '<option value="' + v + '"' + ((r.replies || "") === v ? " selected" : "") + ">" + label + "</option>").join("");
  const swatches = FACE_COLORS.map((c) => '<button class="rv-swatch" data-act="rv-color" data-color="' + c + '" aria-label="Color ' + c + '" aria-pressed="' + (c === color.toLowerCase()) + '"' + ro + "></button>").join("");
  return (
    '<aside class="pane side rv-details" aria-label="' + esc(r.name) + '\'s details"><div class="scroll" id="rv-details"><div class="rv-dbody">' +
    '<div class="rv-me">' + face(r) + '<div class="ttl">' + esc(r.name) + "</div>" + (r.title ? '<div class="muted">' + esc(r.title) + "</div>" : "") + '<div class="rv-swatches" role="group" aria-label="Color">' + swatches + "</div></div>" +
    '<label class="field"><span>Name</span><input class="input" id="rv-name" placeholder="What you call this Rivet" value="' + esc(RV.edit.name) + '"' + ro + "></label>" +
    '<label class="field"><span>Title</span><input class="input" id="rv-title" placeholder="What this Rivet does" value="' + esc(RV.edit.title) + '"' + ro + "></label>" +
    '<label class="field"><span>Provider</span><select class="input" id="rv-model"' + ro + ">" + models + "</select></label>" +
    '<label class="field"><span>Replies</span><select class="input" id="rv-replies"' + ro + ">" + replies + "</select></label>" +
    (RV.error ? '<p class="err" role="alert">' + esc(RV.error) + "</p>" : "") +
    '<label class="field"><span>Soul</span><textarea class="input" id="rv-soul" rows="6" placeholder="How this Rivet thinks and talks"' + ro + ">" + esc(RV.edit.soul) + '</textarea><span class="hint">This Rivet reads it, with its title, before every answer.</span></label>' +
    (computer()
      ? '<div class="field"><span>Archive</span><p class="hint">' + esc(r.name) + ' leaves the sidebar. Its chat and memory are kept, and you can restore it.</p><button class="btn dangertext" data-act="rv-archive">Archive Rivet…</button></div>'
      : '<p class="hint">Change this Rivet from a paired computer.</p>') +
    "</div></div></aside>"
  );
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
  const model = h("select", { class: "input" }, [h("option", { value: "", text: "Default provider" })].concat(MODELS.map(([id, label]) => h("option", { value: id, text: label }))));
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

function archiveRivet(r) {
  const leads = ((S.ov && S.ov.rooms) || []).filter((room) => room.lead === r.id).map((room) => room.name);
  const more = leads.length ? " " + leads.join(" and ") + (leads.length === 1 ? " needs" : " need") + " a new lead." : "";
  confirmDialog("Archive " + r.name + "?", r.name + " leaves the sidebar. Its chat and memory are kept, and you can restore it." + more, "Archive", () => api("PATCH", "/api/v1/riveting/rivets/" + encodeURIComponent(r.id), { archived: true }));
}

function deleteRivet(r) {
  confirmDialog("Delete " + r.name + "?", r.name + "'s chat, its messages with other Rivets, its cards and its memory are deleted. Rooms keep what " + r.name + " said. This can't be undone.", "Delete Rivet", async () => {
    await api("DELETE", "/api/v1/riveting/rivets/" + encodeURIComponent(r.id));
    S.conv = null;
    draw();
  });
}

// Colors the swatches, which the page's policy can't do with a style attribute.
function rvPaint(root) {
  for (const s of (root || app).querySelectorAll(".rv-swatch[data-color]")) s.style.background = s.dataset.color;
}

// --- What app.js hands over --------------------------------------------------------------------

// A conversation was opened from the list.
function rvOpened() {
  if (RV.view === "board") RV.view = "chat";
  RV.react = "";
  RV.query = "";
}

async function rvClick(act, el) {
  const r = openRivet();
  if (act === "rv-view") {
    RV.view = el.dataset.view;
    draw();
    if (RV.view === "board") await loadBoard().then(draw, (e) => toast(e.message));
    if (RV.view === "memory") loadMemory(whoseOf());
    if (RV.view === "chat" && S.conv) await loadConv(S.conv).then(draw, () => {});
    return;
  }
  if (act === "rv-add") return addRivet();
  if (act === "rv-room") return roomWindow(null);
  if (act === "rv-room-settings") return roomWindow(openRoom());
  if (act === "rv-archived") return (RV.archived = !RV.archived), draw();
  if (act === "rv-details") return (RV.details = !RV.details), remember(DETAILS, RV.details), draw();
  if (act === "rv-archive" && r) return archiveRivet(r);
  if (act === "rv-restore" && r) return saveRivet(r.id, { archived: false });
  if (act === "rv-delete" && r) return deleteRivet(r);
  if (act === "rv-color" && r) return saveRivet(r.id, { face: { color: el.dataset.color } });
  if (act === "rv-fold") return (RV.open[el.dataset.key] = !RV.open[el.dataset.key]), draw();
  const i = +el.dataset.i;
  if (act === "rv-react") return (RV.react = RV.react === S.conv + ":" + i ? "" : S.conv + ":" + i), draw();
  if (act === "rv-react-toggle") {
    RV.react = "";
    draw();
    return api("POST", conversationPath(S.conv) + "/lines/" + i + "/reactions", { emoji: el.dataset.emoji }).catch((e) => toast(e.message));
  }
  if (act === "rv-undo") return api("POST", conversationPath(S.conv) + "/lines/" + i + "/undo-note").catch((e) => toast(e.message));
  const whose = whoseOf();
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
  if (t.id === "rv-mem-add") return (RV.mem[whoseOf()].add = t.value);
  if (t.id.startsWith("rv-mem-") && t.dataset.i != null) return (RV.mem[whoseOf()].drafts[t.dataset.i] = t.value);
  if (t.id === "rv-token") return (RV.token = t.value);
  if (t.id === "say" && S.wide) return mentions(t);
  if (!RV.edit || !["rv-name", "rv-title", "rv-soul"].includes(t.id)) return;
  const key = t.id.slice(3);
  RV.edit[key] = t.value;
  clearTimeout(RV.timer);
  const id = RV.edit.id;
  RV.timer = setTimeout(() => saveRivet(id, { [key]: RV.edit[key] }), 600);
});

rvRoot.addEventListener("change", (e) => {
  const t = e.target;
  const r = detailsRivet();
  if (t.id === "rv-model" && r) return saveRivet(r.id, { model: t.value });
  if (t.id === "rv-replies" && r) return saveRivet(r.id, { replies: t.value });
  if (t.id === "rv-filter") return (RV.filter = t.value), draw();
  if (t.id && t.id.startsWith("rv-mem-") && t.dataset.i != null) {
    const whose = whoseOf();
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
    const whose = whoseOf();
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

rvRoot.addEventListener("keydown", (e) => {
  if (e.target.id !== "say" || e.key !== "Tab" || !S.wide) return;
  const m = mentionMatch(e.target);
  if (!m) return;
  e.preventDefault();
  complete(e.target, m.names[0]);
});

matchMedia("(min-width: 1240px)").addEventListener("change", () => S.me && S.wide && draw());
