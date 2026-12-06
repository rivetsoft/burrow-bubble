"use strict";
// The board: the Rivets' cards in four columns, each in the desktop's order, through a filter by
// conversation and by Rivet; a card's face; the card a click opens, in a sheet on a phone and a
// panel at the right of a wide window, with what it holds and its history; and New Card, changes,
// moves and Delete, which are the person's own hand on the board.
//
// Only what the server says this device may do is drawn (the overview's board: add, change,
// delete). A server from before the board's API says nothing there, and the board is then read
// only. Someone a room is shared with sees its cards' faces and opens none of them.
//
// A change shows at once and goes to the server; when the server refuses it the card goes back
// to how it was, under the server's own sentence.

const BD = {
  conv: "", // the filter's conversation, or every one
  rivet: "", // the filter's Rivet, by name, or every one
  older: false, // Done cards from more than a week ago show too
  open: "", // the card whose sheet or panel shows, by id
  panel: null, // that sheet's element
  seen: "", // what the panel last drew, so a redraw with nothing new leaves it alone
  answer: "", // what is typed to answer the open Needs you card
  error: "", // why the open card's last change was refused
  sending: false,
  building: false,
  layers: [], // the sheets and dialogs open, the top one last
  late: 0, // the Board tab's count when last drawn
};
const BD_STATES = [["todo", "To do"], ["working", "Working"], ["needs", "Needs you"], ["done", "Done"]];
const BD_PRIORITIES = [["urgent", "Urgent"], ["high", "High"], ["", "None"], ["low", "Low"]];
// Where a priority sorts, the most pressing highest: a low card sits under one with none.
const BD_RANK = { low: 0, "": 1, high: 2, urgent: 3 };
const BD_EMPTY = { todo: "Cards not started yet", working: "Cards a Rivet is on", needs: "Cards waiting on you", done: "Finished cards" };
const BD_MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const BD_DAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
// Done cards moved there longer ago than this, in seconds, wait behind Show Older.
const BD_OLDER = 7 * 24 * 3600;
const BD_TITLE_MAX = 80;
const BD_NOTES_MAX = 2000;

// Whether the server lets this device do that to a card: "add", "change" or "delete".
const bdMay = (what) => !guest() && !!(S.ov && S.ov.board && S.ov.board[what]);
// Whether the server has the board's API at all. One from before it gives the cards to read.
const bdKnown = () => !guest() && !!(S.ov && S.ov.board);
const bdCard = (id) => ((S.board && S.board.tasks) || []).find((t) => t.id === id);
const bdNow = () => new Date(serverNow() * 1000);
const bdConvName = (key) => (rivets().concat((S.ov && S.ov.rooms) || []).find((x) => x.conv === key) || {}).name || "";
const bdLabel = (list, value) => (list.find((x) => x[0] === (value || "")) || ["", ""])[1];
const bdRivets = () => rivets().filter((r) => !r.archived);
const bdPad = (n) => String(n).padStart(2, "0");
const bdOptions = (list, value) => list.map(([v, n]) => '<option value="' + esc(v) + '"' + (v === (value || "") ? " selected" : "") + ">" + esc(n) + "</option>").join("");

// --- Due days, ages and order, as the desktop reads them ----------------------------------------

// A due day as the server keeps it, "2026-12-10" or "2026-12-10 14:00", in its parts.
function bdDue(text) {
  const m = /^(\d{4})-(\d\d)-(\d\d)(?: (\d\d):(\d\d))?$/.exec(text || "");
  return m ? { y: +m[1], mo: +m[2], d: +m[3], time: m[4] == null ? null : [+m[4], +m[5]] } : null;
}

// Open and past its due day or time, at `now` on this device's clock.
function bdLate(t, now) {
  const due = bdDue(t.due);
  if (!due || t.state === "done") return false;
  const today = now.getFullYear() + "-" + bdPad(now.getMonth() + 1) + "-" + bdPad(now.getDate());
  if (!due.time) return today > t.due.slice(0, 10);
  return today + " " + bdPad(now.getHours()) + ":" + bdPad(now.getMinutes()) + ":" + bdPad(now.getSeconds()) > t.due + ":00";
}

// As a card shows it: Today, Tomorrow, Yesterday, the weekday within the week ahead, else the
// date, with its year when that isn't this one; and its time after it when it has one, written
// as the browser writes a time, so it reads like the time picker beside it.
function bdDueShown(due, now) {
  const days = Math.round((Date.UTC(due.y, due.mo - 1, due.d) - Date.UTC(now.getFullYear(), now.getMonth(), now.getDate())) / 864e5);
  let day = BD_MONTHS[due.mo - 1] + " " + due.d + (due.y === now.getFullYear() ? "" : ", " + due.y);
  if (days === 0) day = "Today";
  else if (days === 1) day = "Tomorrow";
  else if (days === -1) day = "Yesterday";
  else if (days >= 2 && days <= 6) day = BD_DAYS[new Date(Date.UTC(due.y, due.mo - 1, due.d)).getUTCDay()];
  return due.time ? day + " " + new Date(2000, 0, 1, due.time[0], due.time[1]).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : day;
}

// The words for a late or coming due day on a card's face and in its panel.
function bdDueWords(t, now) {
  const due = bdDue(t.due);
  if (!due) return null;
  const late = bdLate(t, now);
  const shown = bdDueShown(due, now);
  return { words: (late ? "Was due " : "Due ") + shown, shown, late };
}

// How long, in a card's few words: "3 min", "5 hr", "1 day", "2 weeks".
function bdAge(secs) {
  const plural = (n, one) => (n === 1 ? "1 " + one : n + " " + one + "s");
  if (secs < 60) return "just now";
  if (secs < 3600) return Math.floor(secs / 60) + " min";
  if (secs < 86400) return Math.floor(secs / 3600) + " hr";
  if (secs < 14 * 86400) return plural(Math.floor(secs / 86400), "day");
  return plural(Math.floor(secs / (7 * 86400)), "week");
}

// One column as it shows: the most pressing first, then the soonest due (cards with no due day
// after those with one), then the oldest. Done cards moved there more than a week ago are counted
// and left out unless Show Older is on; one with no time known stays.
function bdColumn(tasks, state, older, now) {
  const old = (t) => t.state === "done" && t.moved && now - t.moved > BD_OLDER;
  let cards = tasks.filter((t) => t.state === state);
  const hidden = cards.filter(old).length;
  if (!older) cards = cards.filter((t) => !old(t));
  const rank = (t) => (BD_RANK[t.priority || ""] == null ? 1 : BD_RANK[t.priority || ""]);
  const byDue = (a, b) => (!a.due) - (!b.due) || (a.due && b.due && a.due !== b.due ? (a.due < b.due ? -1 : 1) : 0);
  cards = cards
    .map((t, i) => [t, i])
    .sort(([a, i], [b, j]) => rank(b) - rank(a) || byDue(a, b) || (a.made || 0) - (b.made || 0) || i - j)
    .map((x) => x[0]);
  return { cards, older: hidden };
}

// --- The board ------------------------------------------------------------------------------------

// What a screen reader says for a card, as the desktop does.
function bdSpoken(t, due) {
  let label = [t.title, t.rivet, t.column || bdLabel(BD_STATES, t.state)].filter(Boolean).join(", ");
  if (t.priority) label += ", " + bdLabel(BD_PRIORITIES, t.priority) + " priority";
  if (due) label += (due.late ? ", Late" : "") + ", " + due.words;
  if (t.state === "needs" && t.waiting) label += ", asks: " + t.waiting;
  return label;
}

// A card's face: its title, on Needs you what it waits for, its priority and due day, its Rivet,
// and where it came from with how long it has been in its column. o.who finds a Rivet's face by
// name; o.guest is a shared room's card, which opens nothing.
function bdFace(t, o) {
  const due = bdDueWords(t, bdNow());
  const r = (o.who || rivetBy)(t.rivet);
  const cls = "bcard" + (t.state === "needs" ? " needs" : t.state === "working" ? " working" : t.state === "done" ? " done" : "") + (due && due.late ? " late" : "");
  let h = '<span class="ttl">' + esc(t.title) + "</span>";
  if (t.state === "needs" && t.waiting) h += '<span class="bd-ask">' + esc(t.waiting) + "</span>";
  if (t.priority || due) h += '<span class="bd-marks">' + (t.priority ? '<span class="bd-pri ' + esc(t.priority) + '">' + esc(bdLabel(BD_PRIORITIES, t.priority)) + "</span>" : "") + (due && due.late ? '<span class="bd-late-tag">Late</span>' : "") + (due ? '<span class="bd-due' + (due.late ? " late" : "") + '">' + esc(due.words) + "</span>" : "") + "</span>";
  if (t.rivet) h += '<span class="bd-who">' + (r ? face(r, true) : "") + '<span class="ell">' + esc(t.rivet) + "</span></span>";
  const foot = [o.guest ? "" : bdConvName(t.conv), t.moved ? bdAge(Math.max(0, serverNow() - t.moved)) : ""].filter(Boolean).join(" · ");
  if (foot) h += '<span class="bd-foot">' + esc(foot) + "</span>";
  const label = esc(bdSpoken(t, due));
  if (!o.guest && bdKnown() && t.id) return '<button class="' + cls + '" data-act="bd-open" data-id="' + esc(t.id) + '" aria-haspopup="dialog" aria-label="' + label + '">' + h + "</button>";
  if (!o.guest && t.conv) return '<button class="' + cls + '" data-act="open" data-conv="' + esc(t.conv) + '" aria-label="' + label + '">' + h + "</button>";
  return '<div class="' + cls + '" role="group" aria-label="' + label + '">' + h + "</div>";
}

// The cards in columns, in the board's own order.
function bdColumns(tasks, o) {
  const cols = BD_STATES.map(([state, label]) => ({ state, label }));
  for (const t of tasks) if (!cols.some((c) => c.state === t.state)) cols.push({ state: t.state, label: t.column || t.state });
  let h = '<div class="cols">';
  cols.forEach((col, n) => {
    const got = bdColumn(tasks, col.state, BD.older, serverNow());
    h += '<section class="col" aria-label="' + esc(col.label) + '"><div class="hd c' + (n % 4) + '"><span class="t">' + esc(col.label) + '</span><span class="sub">' + got.cards.length + '</span></div><div class="list">';
    if (!got.cards.length) h += '<p class="bd-none">' + esc(BD_EMPTY[col.state] || "") + "</p>";
    for (const t of got.cards) h += bdFace(t, o);
    if (got.older) h += '<button class="btn ghost bd-older" data-act="bd-older" aria-expanded="' + BD.older + '" title="Cards finished more than 7 days ago">' + (BD.older ? "Hide Older" : "Show Older (" + got.older + ")") + "</button>";
    h += "</div></section>";
  });
  return h + "</div>";
}

// How many cards are late on the person's own board, through its filters, as the Board tab counts
// them. A guest's shared rooms count nothing: they see the mark on a card's face only.
function bdLateCount() {
  if (guest() || !S.board) return 0;
  const now = bdNow();
  return (S.board.tasks || []).filter((t) => (!BD.conv || t.conv === BD.conv) && (!BD.rivet || t.rivet === BD.rivet) && bdLate(t, now)).length;
}

// The Board tab's name and count: its label for a screen reader, and the count drawn on it.
function bdTab() {
  const n = bdLateCount();
  return { label: n ? "Board, " + n + (n === 1 ? " late card" : " late cards") : "Board", count: n ? '<span class="bd-count" aria-hidden="true">' + (n > 99 ? "99+" : n) + "</span>" : "" };
}

// A notification about a late card opens the board, at that card when it names one.
async function bdShow(id) {
  BD.conv = BD.rivet = "";
  await openTab("board");
  if (id && bdCard(id)) bdOpen(id);
}

// The person's own board: the filters and New Card over the columns.
function bdBody() {
  if (!S.board) return '<div class="empty"><div class="spin"></div></div>';
  const tasks = S.board.tasks || [];
  const convs = [], names = [];
  for (const t of tasks) {
    if (t.rivet && !names.includes(t.rivet)) names.push(t.rivet);
    if (t.conv && !convs.includes(t.conv) && bdConvName(t.conv)) convs.push(t.conv);
  }
  if (BD.conv && !convs.includes(BD.conv)) BD.conv = "";
  if (BD.rivet && !names.includes(BD.rivet)) BD.rivet = "";
  const add = bdMay("add") && bdRivets().length > 0;
  let h = "";
  if (convs.length > 1 || names.length > 1 || add) {
    const pick = (id, label, every, now, list) => '<select class="input" id="' + id + '" aria-label="' + label + '"><option value="">' + every + "</option>" + bdOptions(list, now) + "</select>";
    h += '<div class="bd-tools">';
    if (convs.length > 1) h += pick("bd-f-conv", "Show cards from", "Every conversation", BD.conv, convs.map((k) => [k, bdConvName(k)]));
    if (names.length > 1) h += pick("bd-f-rivet", "Show cards for", "Every Rivet", BD.rivet, names.map((n) => [n, n]));
    h += '<span class="grow"></span>';
    if (add) h += '<button class="btn accent" data-act="bd-new" aria-haspopup="dialog">' + I("plus") + "New Card</button>";
    h += "</div>";
  }
  if (!tasks.length) return h + '<div class="empty"><div class="big-ic">' + I("board") + '</div><div class="ttl">No cards yet</div><p class="muted">' + (add ? "A Rivet adds one when it takes on work, and New Card gives one to a Rivet." : "A Rivet adds one when it takes on work.") + "</p></div>";
  return h + bdColumns(tasks.filter((t) => (!BD.conv || t.conv === BD.conv) && (!BD.rivet || t.rivet === BD.rivet)), {});
}

// A shared room's cards, as its guest sees them: faces only.
function bdShared(board, who) {
  if (!board) return '<div class="empty"><div class="spin"></div></div>';
  if (!(board.tasks || []).length) return '<div class="empty"><div class="big-ic">' + I("board") + '</div><div class="ttl">No cards yet</div><p class="muted">A Rivet adds one when it takes on work.</p></div>';
  return bdColumns(board.tasks, { guest: true, who });
}

// --- Sheets and dialogs: one at a time has the keyboard -----------------------------------------

// Puts a sheet or a dialog over the app. Tab stays inside it, Escape and a click beside it close
// it, and what is under it can't be reached until it goes.
function bdLayer(wrap, close) {
  const under = BD.layers[BD.layers.length - 1];
  (under ? under.wrap : app).inert = true;
  wrap.addEventListener("keydown", (e) => {
    if (e.key === "Escape") return e.stopPropagation(), e.preventDefault(), close();
    if (e.key !== "Tab") return;
    const stops = [...wrap.querySelectorAll("button, input, select, textarea, a[href]")].filter((x) => !x.disabled && x.offsetParent !== null);
    if (!stops.length) return e.preventDefault();
    const first = stops[0], last = stops[stops.length - 1];
    if (e.shiftKey && (document.activeElement === first || !wrap.contains(document.activeElement))) e.preventDefault(), last.focus();
    else if (!e.shiftKey && (document.activeElement === last || !wrap.contains(document.activeElement))) e.preventDefault(), first.focus();
  });
  wrap.addEventListener("click", (e) => e.target === wrap && close());
  document.body.append(wrap);
  BD.layers.push({ wrap });
}

function bdUnlayer(wrap) {
  BD.layers = BD.layers.filter((l) => l.wrap !== wrap);
  wrap.remove();
  const under = BD.layers[BD.layers.length - 1];
  (under ? under.wrap : app).inert = false;
}

// Gives the keyboard back to the board: the card that was open, else New Card, else its first card.
function bdFocusBoard(id) {
  const card = id && [...app.querySelectorAll(".bcard[data-id]")].find((c) => c.dataset.id === id);
  const to = card || app.querySelector('[data-act="bd-new"]') || app.querySelector("#board .bcard");
  if (to) to.focus();
}

// --- The open card ----------------------------------------------------------------------------------

// One step of a card's history as a sentence, with who did it first.
function bdStep(s) {
  const by = s.by || {};
  const who = by.who === "person" ? "You" : by.name || "Someone";
  const what = s.what || "";
  if (!what) return who + " moved it to " + bdLabel(BD_STATES, s.to);
  if (what === "title") return who + " changed the title";
  if (what === "notes") return who + " changed the notes";
  if (what.startsWith("priority:")) return what.length === 9 ? who + " took the priority off" : who + " set the priority to " + bdLabel(BD_PRIORITIES, what.slice(9));
  if (what.startsWith("due:")) {
    const due = bdDue(what.slice(4));
    return due ? who + " set the due date to " + BD_MONTHS[due.mo - 1] + " " + due.d + ", " + due.y + (due.time ? " " + due.time[0] + ":" + bdPad(due.time[1]) : "") : who + " took the due date off";
  }
  if (what.startsWith("rivet:")) return who + " gave it to " + what.slice(6);
  return who + " changed it";
}

// The conversation a card came from, when it is still there: its key, its name and whether it is
// a Rivet's chat.
function bdFrom(t) {
  const r = rivets().find((x) => x.conv === t.conv);
  const room = !r && ((S.ov && S.ov.rooms) || []).find((x) => x.conv === t.conv);
  if (!t.conv || (!r && !room)) return null;
  return { conv: t.conv, name: (r || room).name, chat: !!r, gone: !!(r && r.archived) };
}

function bdPanelHtml(t) {
  const mine = bdMay("change");
  const due = bdDueWords(t, bdNow());
  const from = bdFrom(t);
  const dueParts = bdDue(t.due);
  const row = (label, forId, body) => '<div class="bd-row">' + (forId ? '<label for="' + forId + '">' + label + "</label>" : '<span class="bd-key">' + label + "</span>") + '<div class="bd-val">' + body + "</div></div>";
  let h = '<header class="bd-top"><h2 id="bd-h">Card</h2><button type="button" class="btn ghost icon" data-bd="close" aria-label="Close" title="Close (Esc)">' + I("close") + "</button></header>";
  h += mine ? '<input class="input bd-title" id="bd-title" maxlength="' + BD_TITLE_MAX + '" autocomplete="off" aria-label="Title" placeholder="Title" value="' + esc(t.title) + '">' : '<p class="bd-title">' + esc(t.title) + "</p>";
  if (t.state === "needs") {
    const answers = !!from && !from.gone && bdRivets().some((r) => r.name === t.rivet);
    const posts = from && (from.chat ? "your chat with " + from.name : from.name);
    h += '<div class="bd-asks"><div class="bd-asks-hd">' + esc(t.waiting ? t.rivet + " asks" : t.rivet + " is waiting on you") + "</div>";
    if (t.waiting) h += '<p class="bd-question">' + esc(t.waiting) + "</p>";
    if (answers) h += '<textarea class="input" id="bd-answer" rows="2" placeholder="Answer ' + esc(t.rivet) + '" aria-label="Answer ' + esc(t.rivet) + '" aria-describedby="bd-posts">' + esc(BD.answer) + '</textarea><div class="bd-send"><button type="button" class="btn accent" data-bd="answer"' + (BD.answer.trim() && !BD.sending ? "" : " disabled") + '>Send Answer</button><span class="hint" id="bd-posts">Posts in ' + esc(posts) + ".</span></div>";
    h += "</div>";
  }
  h += '<div class="bd-fields">';
  h += mine ? row("Column", "bd-state", '<select class="input" id="bd-state">' + bdOptions(BD_STATES.some((x) => x[0] === t.state) ? BD_STATES : BD_STATES.concat([[t.state, t.column || t.state]]), t.state) + "</select>") : row("Column", "", esc(t.column || bdLabel(BD_STATES, t.state)));
  const names = bdRivets().map((r) => r.name);
  if (t.rivet && !names.includes(t.rivet)) names.unshift(t.rivet);
  h += mine ? row("Rivet", "bd-rivet", '<select class="input" id="bd-rivet">' + bdOptions(names.map((n) => [n, n]), t.rivet) + "</select>") : row("Rivet", "", esc(t.rivet));
  if (mine) h += row("Priority", "bd-priority", '<select class="input" id="bd-priority">' + bdOptions(BD_PRIORITIES, t.priority) + "</select>");
  else if (t.priority) h += row("Priority", "", esc(bdLabel(BD_PRIORITIES, t.priority)));
  if (mine) h += row("Due", "bd-due", '<span class="bd-when"><input class="input" type="date" id="bd-due" max="9999-12-31" value="' + esc(dueParts ? t.due.slice(0, 10) : "") + '"><input class="input" type="time" id="bd-time" aria-label="Due time" value="' + esc(dueParts && dueParts.time ? t.due.slice(11) : "") + '"' + (dueParts ? "" : " disabled") + "></span>" + (due && due.late ? '<span class="bd-late">This card is late.</span>' : ""));
  else if (due) h += row("Due", "", '<span class="' + (due.late ? "bd-late" : "") + '">' + esc(due.shown) + "</span>");
  if (from) h += row("From", "", '<span class="ell">' + esc(from.chat ? "Chat with " + from.name : from.name) + "</span>");
  if (t.moved && t.state !== "done") h += row("Here for", "", esc(bdAge(Math.max(0, serverNow() - t.moved)).replace("just now", "under a minute")));
  h += "</div>";
  h += '<p class="err" role="alert">' + esc(BD.error) + "</p>";
  if (from) h += '<button type="button" class="btn bd-conv" data-bd="conv" title="' + (t.line != null ? "Goes to the message this card came from" : "Goes to where this card came from") + '">' + I("chat") + "Open Conversation</button>";
  if (mine) h += '<label class="bd-sec" for="bd-notes">Notes</label><textarea class="input" id="bd-notes" rows="4" maxlength="' + BD_NOTES_MAX + '" placeholder="What ' + esc(t.rivet || "the Rivet") + ' should know">' + esc(t.notes || "") + "</textarea>";
  else if (t.notes) h += '<h3 class="bd-sec">Notes</h3><p class="bd-notes">' + esc(t.notes) + "</p>";
  const steps = (t.history || []).slice().reverse().map((s) => [bdStep(s), s.at]);
  const by = t.by || {};
  const made = by.who === "person" ? "You made the card" : by.name ? by.name + " made the card" : "";
  if (made) steps.push([made, t.made]);
  if (steps.length) h += '<h3 class="bd-sec">History</h3><ul class="bd-history">' + steps.map(([text, at]) => "<li><span>" + esc(text) + "</span>" + (at ? '<span class="bd-at">' + esc(when(at)) + "</span>" : "") + "</li>").join("") + "</ul>";
  if (bdMay("delete")) h += '<button type="button" class="btn danger bd-delete" data-bd="delete" aria-haspopup="dialog">Delete Card…</button>';
  return h;
}

// Opens a card, in a sheet on a phone and a panel at the right of a wide window.
function bdOpen(id) {
  const t = bdCard(id);
  if (!t) return;
  if (BD.panel) bdClose(true);
  const wrap = document.createElement("div");
  wrap.className = "sheet-wrap bd-wrap";
  wrap.innerHTML = '<section class="bd-panel" role="dialog" aria-modal="true" aria-labelledby="bd-h"></section>';
  BD.open = id;
  BD.panel = wrap.firstChild;
  BD.seen = "";
  BD.answer = "";
  BD.error = "";
  bdLayer(wrap, () => bdClose());
  wrap.addEventListener("click", (e) => {
    const b = e.target.closest("[data-bd]");
    const card = bdCard(BD.open);
    if (!b || b.disabled || !card) return;
    if (b.dataset.bd === "close") bdClose();
    if (b.dataset.bd === "answer") bdAnswer(card);
    if (b.dataset.bd === "conv") bdOpenConv(card);
    if (b.dataset.bd === "delete") bdDelete(card);
  });
  wrap.addEventListener("change", (e) => {
    if (BD.building) return;
    const v = e.target.value;
    // What is typed in the title and the notes goes first, as leaving them would send it.
    if (e.target.tagName === "SELECT" || e.target.type === "date" || e.target.type === "time") bdTitle(), bdNotes();
    switch (e.target.id) {
      case "bd-title": return bdTitle();
      case "bd-notes": return bdNotes();
      case "bd-state": return bdChange(BD.open, { state: v }, { state: v, column: bdLabel(BD_STATES, v) });
      case "bd-rivet": return bdChange(BD.open, { rivet: v });
      case "bd-priority": return bdChange(BD.open, { priority: v || "none" }, { priority: v });
      case "bd-due":
      case "bd-time": return bdDueTyped(false, e.target.id);
    }
  });
  wrap.addEventListener("focusout", (e) => {
    const due = (el) => el && (el.id === "bd-due" || el.id === "bd-time");
    if (!BD.building && due(e.target) && !due(e.relatedTarget)) bdDueTyped(true, e.target.id);
  });
  wrap.addEventListener("input", (e) => {
    if (e.target.id === "bd-due") {
      const time = BD.panel && BD.panel.querySelector("#bd-time");
      if (time) time.disabled = !e.target.value;
    }
    if (e.target.id !== "bd-answer") return;
    BD.answer = e.target.value;
    const send = wrap.querySelector('[data-bd="answer"]');
    if (send) send.disabled = !BD.answer.trim() || BD.sending;
  });
  wrap.addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    if (e.target.id === "bd-title") e.preventDefault(), bdTitle();
    if (e.target.id === "bd-answer" && (e.ctrlKey || e.metaKey)) e.preventDefault(), bdAnswer(bdCard(BD.open));
  });
  bdSync(true);
  const first = BD.panel.querySelector(t.state === "needs" ? "#bd-answer" : '[data-bd="close"]') || BD.panel.querySelector('[data-bd="close"]');
  if (first) first.focus();
}

// Closes the open card, keeping what was typed in it first, and gives the keyboard back to its
// face on the board.
function bdClose(quiet) {
  if (!BD.panel) return;
  const id = BD.open;
  if (bdCard(id) && bdMay("change")) bdTitle(), bdNotes(), bdDueTyped(true, "");
  const wrap = BD.panel.parentNode;
  BD.panel = null;
  BD.open = "";
  BD.error = "";
  bdUnlayer(wrap);
  if (!quiet) bdFocusBoard(id);
}

// Draws the open card again when it changed, on this device or another. A field being typed in
// keeps what is in it, unless the server refused a change and the card is put back (force).
function bdSync(force) {
  if (!BD.panel) return;
  const t = bdCard(BD.open);
  if (!t) {
    const id = BD.open;
    bdClose(true);
    bdFocusBoard(id);
    return toast("This card is no longer on the board.");
  }
  const html = bdPanelHtml(t);
  if (html === BD.seen && !force) return;
  const active = BD.panel.contains(document.activeElement) ? document.activeElement : null;
  const at = active ? (active.id ? "#" + active.id : active.dataset.bd ? '[data-bd="' + active.dataset.bd + '"]' : "") : "";
  const typed = !force && active && /^bd-(title|notes|due|time)$/.test(active.id) ? active.value : null;
  const sel = active && typeof active.selectionStart === "number" && active.type !== "date" && active.type !== "time" ? [active.selectionStart, active.selectionEnd] : null;
  const top = BD.panel.scrollTop;
  BD.building = true;
  BD.panel.innerHTML = html;
  BD.seen = html;
  BD.panel.scrollTop = top;
  const back = at && BD.panel.querySelector(at);
  if (back && !back.disabled) {
    if (typed != null) back.value = typed;
    back.focus();
    if (sel) try { back.setSelectionRange(sel[0], sel[1]); } catch (e) {}
  } else if (active) {
    const close = BD.panel.querySelector('[data-bd="close"]');
    if (close) close.focus();
  }
  BD.building = false;
}

// Makes a change to a card: it shows at once, and goes back with the server's sentence when the
// server refuses it. `local` is how the change reads on the card when that isn't `patch` itself.
async function bdChange(id, patch, local) {
  const t = bdCard(id);
  if (!t) return;
  const was = Object.assign({}, t);
  Object.assign(t, local || patch);
  if (BD.open === id) BD.error = "";
  draw();
  // Only where this change still shows: a board event since then already says what is so.
  const put = (card) => {
    const tasks = (S.board && S.board.tasks) || [];
    const at = tasks.indexOf(t);
    if (at >= 0) tasks[at] = card;
  };
  try {
    const got = await api("PATCH", "/api/v1/riveting/board/cards/" + encodeURIComponent(id), patch);
    if (got && got.card) put(got.card);
    draw();
  } catch (e) {
    put(was);
    if (BD.open === id) BD.error = e.message;
    else toast(e.message);
    draw();
    bdSync(true);
  }
}

function bdTitle() {
  const field = BD.panel && BD.panel.querySelector("#bd-title");
  const t = bdCard(BD.open);
  if (!field || !t) return;
  const title = field.value.split(/\s+/).filter(Boolean).join(" ");
  if (title !== t.title) bdChange(t.id, { title });
}

function bdNotes() {
  const field = BD.panel && BD.panel.querySelector("#bd-notes");
  const t = bdCard(BD.open);
  if (field && t && field.value.trim() !== (t.notes || "")) bdChange(t.id, { notes: field.value.trim() });
}

// The due day and time as typed. A date half typed waits until the fields are left (final).
function bdDueTyped(final, from) {
  const day = BD.panel && BD.panel.querySelector("#bd-due");
  const time = BD.panel && BD.panel.querySelector("#bd-time");
  const t = bdCard(BD.open);
  if (!day || !time || !t) return;
  if (!final && (!day.value || (from === "bd-time" && !time.value))) return;
  if (day.value && !/^[1-9]\d{3}-\d\d-\d\d$/.test(day.value)) return;
  const due = day.value ? day.value + (time.value && !time.disabled ? " " + time.value.slice(0, 5) : "") : null;
  if (due !== (t.due || null)) bdChange(t.id, { due });
}

// Sends what is typed under a Needs you card's question, as the person's message in the card's
// conversation. In a room it names the card's Rivet, so that Rivet answers.
async function bdAnswer(t) {
  const from = t && bdFrom(t);
  const typed = BD.answer.trim();
  if (!from || !typed || BD.sending) return;
  BD.sending = true;
  bdSync(true);
  try {
    await api("POST", convPath(from.conv) + "/messages", { text: !from.chat && !typed.includes("@") ? "@" + t.rivet + " " + typed : typed, files: [] });
    BD.answer = "";
    BD.error = "";
    toast("Your answer is in " + (from.chat ? "your chat with " + from.name : from.name) + ".");
  } catch (e) {
    BD.error = e.message;
  }
  BD.sending = false;
  bdSync(true);
}

// Open Conversation: the card's conversation, at the line the card came from when it shows there.
async function bdOpenConv(t) {
  bdClose(true);
  S.cardLine = t.line == null ? null : { conv: t.conv, line: t.line };
  await openConv(t.conv);
  const line = S.conv === t.conv && t.line != null && app.querySelector('#chat [data-line="' + t.line + '"]');
  if (line) line.scrollIntoView({ block: "center" }), line.focus();
}

// Marks a chat's line with its place, and the one a card came from while Open Conversation
// shows it, so the keyboard and the eye land there.
function bdLine(key, i, html) {
  const from = S.cardLine && S.cardLine.conv === key && S.cardLine.line === i;
  return html.replace(/^<div /, '<div data-line="' + i + '" ' + (from ? 'data-from-card tabindex="-1" ' : ""));
}

// --- New Card and Delete ---------------------------------------------------------------------------

// A small dialog over the app or over the open card: a form with its own error line.
function bdDialog(cls, title, body, buttons, go, back) {
  const wrap = document.createElement("div");
  wrap.className = "sheet-wrap rv-dialog " + cls;
  wrap.innerHTML = '<form class="sheet" role="dialog" aria-modal="true" aria-labelledby="bd-dialog-h" novalidate><h2 id="bd-dialog-h">' + esc(title) + "</h2>" + body + '<p class="err" role="alert"></p><div class="acts">' + buttons + "</div></form>";
  const close = () => (bdUnlayer(wrap), back());
  bdLayer(wrap, close);
  const form = wrap.firstChild;
  form.querySelector("button.ghost").addEventListener("click", close);
  form.addEventListener("submit", async (e) => {
    e.preventDefault();
    const button = form.querySelector("button.accent, button.danger");
    if (button.disabled) return;
    button.disabled = true;
    form.querySelector(".err").textContent = "";
    try {
      await go(form);
      if (wrap.isConnected) bdUnlayer(wrap);
    } catch (err) {
      form.querySelector(".err").textContent = err.message;
      button.disabled = false;
    }
  });
  const first = form.querySelector("input, select, textarea, button");
  if (first) first.focus();
  return form;
}

// New Card: its title and Rivet, and when it has them a priority, a due day and notes. The card
// goes in To do and its Rivet is told in its chat.
function bdNew() {
  const names = bdRivets().map((r) => r.name);
  if (!names.length) return;
  const rivet = names.includes(BD.rivet) ? BD.rivet : names[0];
  const body =
    '<label class="field"><span>Title</span><input class="input" id="bn-title" maxlength="' + BD_TITLE_MAX + '" autocomplete="off" placeholder="What needs doing" required></label>' +
    '<div class="bn-two"><label class="field"><span>Rivet</span><select class="input" id="bn-rivet">' + bdOptions(names.map((n) => [n, n]), rivet) + "</select></label>" +
    '<label class="field"><span>Priority</span><select class="input" id="bn-priority">' + bdOptions(BD_PRIORITIES, "") + "</select></label></div>" +
    '<div class="field"><span id="bn-due-l">Due</span><span class="bd-when"><input class="input" type="date" id="bn-due" max="9999-12-31" aria-labelledby="bn-due-l"><input class="input" type="time" id="bn-time" aria-label="Due time" disabled></span></div>' +
    '<label class="field"><span>Notes</span><textarea class="input" id="bn-notes" rows="3" maxlength="' + BD_NOTES_MAX + '" placeholder="What the Rivet should know"></textarea></label>' +
    '<p class="hint" id="bn-hint"></p>';
  let made = "";
  const form = bdDialog("bd-new", "New Card", body, '<button class="btn accent">Add Card</button><button type="button" class="btn ghost">Cancel</button>', async (f) => {
    const val = (sel) => f.querySelector(sel).value;
    const title = val("#bn-title").split(/\s+/).filter(Boolean).join(" ");
    if (!title) throw new Error("A card needs a title.");
    const day = val("#bn-due");
    const got = await api("POST", "/api/v1/riveting/board/cards", { title, rivet: val("#bn-rivet"), priority: val("#bn-priority") || "none", due: day ? day + (val("#bn-time") ? " " + val("#bn-time").slice(0, 5) : "") : null, notes: val("#bn-notes") });
    if (got && got.card && S.board && !bdCard(got.card.id)) S.board.tasks.push(got.card);
    made = (got && got.id) || "";
    bdUnlayer(f.parentNode);
    draw();
    bdFocusBoard(made);
  }, () => bdFocusBoard(""));
  const say = () => (form.querySelector("#bn-hint").textContent = "The card goes in To do, and " + form.querySelector("#bn-rivet").value + " is told in its chat so it can start.");
  form.querySelector("#bn-rivet").addEventListener("change", say);
  form.querySelector("#bn-due").addEventListener("input", (e) => (form.querySelector("#bn-time").disabled = !e.target.value));
  say();
}

function bdDelete(t) {
  const id = t.id;
  const back = () => {
    const b = BD.panel && BD.panel.querySelector('[data-bd="delete"]');
    if (b) b.focus();
  };
  bdDialog("bd-confirm", "Delete this card?", "<p>" + esc("“" + t.title + "” comes off the board with its notes and history. This can't be undone.") + "</p>", '<button class="btn danger">Delete Card</button><button type="button" class="btn ghost">Keep It</button>', async (f) => {
    await api("DELETE", "/api/v1/riveting/board/cards/" + encodeURIComponent(id));
    bdUnlayer(f.parentNode);
    if (S.board) S.board.tasks = S.board.tasks.filter((x) => x.id !== id);
    if (BD.open === id) bdClose(true);
    draw();
    bdFocusBoard("");
  }, back);
}

// --- Clicks, the filters and redraws ---------------------------------------------------------------

function bdClick(act, el) {
  if (act === "bd-open") return bdOpen(el.dataset.id);
  if (act === "bd-new") return bdNew();
  if (act === "bd-older") {
    BD.older = !BD.older;
    draw();
    const again = app.querySelector('[data-act="bd-older"]') || app.querySelector("#board .bcard");
    if (again) again.focus();
  }
}

document.addEventListener("change", (e) => {
  if (e.target.id === "bd-f-conv") (BD.conv = e.target.value), draw();
  if (e.target.id === "bd-f-rivet") (BD.rivet = e.target.value), draw();
});

// What on the board has the keyboard before a redraw, so the redraw can give it back.
function bdFocused() {
  const a = document.activeElement;
  if (!a || !app.contains(a)) return "";
  if (a.classList.contains("bcard") && a.dataset.id) return '.bcard[data-id="' + a.dataset.id + '"]';
  if (a.id === "bd-f-conv" || a.id === "bd-f-rivet") return "#" + a.id;
  return a.dataset && (a.dataset.act === "bd-new" || a.dataset.act === "bd-older") ? '[data-act="' + a.dataset.act + '"]' : "";
}

// After a redraw: the board's focus goes back where it was, and the open card follows its card.
function bdDrawn(focused) {
  const back = focused && !BD.layers.length && app.querySelector(focused);
  if (back) back.focus();
  bdSync(false);
}
