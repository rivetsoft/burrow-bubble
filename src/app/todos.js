"use strict";
// Todos: the todos in the person's vaults, as Rivet Notes' Todos page shows them, in smart groups
// (Today, Upcoming, Overdue, Anytime and Done) or on a board of To do, In progress and Done. A
// todo is a Markdown task with one of the todo tags (#task unless Rivet Notes syncs others), its
// due date and priority written in the line, and its notes in the lines indented under it:
// "- [ ] Send the invoice #task #work due:2026-12-01 priority:high". The server reads and writes
// them in the notes (/todos on each vault), so a todo added here shows in Rivet Notes on a
// computer and the other way round. One added on its own gets a note of its own in the vault's
// todos folder.
//
// A phone shows the groups as stickers over cards, with a line to add pinned over the tabs that
// reads dates, #tags and !priority as they're typed. A wide window has three panes: the groups,
// the list, and the todo picked, changed where it shows.

// The group shown, the board or the list, and the vault, kept on this device as Rivet Notes keeps
// its view per computer.
const TODO_VIEW = "rivet-cloud-todo-view";
let TDV = null;
function td() {
  if (!TDV) TDV = Object.assign({ board: false, group: "today", vault: "" }, recall(TODO_VIEW) || {}, { tag: "", query: "", find: false });
  if (!GROUPS.some((g) => g.id === TDV.group)) TDV.group = "today";
  return TDV;
}
const tdKeep = () => remember(TODO_VIEW, { board: td().board, group: td().group, vault: td().vault });

// Every vault: "*" for all of them together.
const ALL = "*";
// The todos read: { key: the vault or ALL, items, tags, readOnly: { vault: true } }. add is what's
// in the line to add and skip the words in it to keep as words; sel is the todo open beside the
// list in a wide window, and form what its fields hold.
const TD = { data: null, busy: false, add: "", skip: new Set(), sel: "", form: null, saving: Promise.resolve() };

const PRIORITY = ["None", "Low", "Medium", "High"];

// The vaults that hold todos: the person's own and those shared with them, not Rivet memories.
const todoVaults = () => (S.notes.vaults || []).filter((v) => !v.memories);
const canAddTo = (key) => todoVaults().some((v) => keyOf(v) === key && !v.read_only);

// The folder a todo added on its own goes in, as Preferences sets it.
const todoFolder = () => (S.web.todo_folder != null ? S.web.todo_folder : "todos");

// The vault new todos go in: the one Preferences names, else the one last open in Notes, else the
// first that takes them.
function defaultVault() {
  const own = todoVaults().filter((v) => !v.read_only).map(keyOf);
  for (const k of [S.web.todo_vault, recall(VAULT)]) if (k && own.includes(k)) return k;
  return own[0] || "";
}

// The vault the page shows: the one chosen here, else the default one.
function tdVault() {
  const v = td().vault;
  if (v === ALL || todoVaults().some((x) => keyOf(x) === v)) return v;
  return defaultVault() || (todoVaults()[0] ? keyOf(todoVaults()[0]) : "");
}

// The vault a todo added here goes in: the one shown, or the default one with every vault shown.
const addVault = () => (tdVault() === ALL || !canAddTo(tdVault()) ? defaultVault() : tdVault());

// Today as YYYY-MM-DD in this device's time, and the days from one such date to another.
function dayOf(at) {
  return at.getFullYear() + "-" + String(at.getMonth() + 1).padStart(2, "0") + "-" + String(at.getDate()).padStart(2, "0");
}
const tdToday = () => dayOf(new Date());
const utcOf = (d) => Date.UTC(+d.slice(0, 4), +d.slice(5, 7) - 1, +d.slice(8));
const tdDays = (a, b) => Math.round((utcOf(b) - utcOf(a)) / 86400000);
const dateOf = (d) => new Date(+d.slice(0, 4), +d.slice(5, 7) - 1, +d.slice(8));
const tdAdd = (d, n) => dayOf(new Date(dateOf(d).getTime() + n * 86400000 + 3600000 * 2));
const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
// The Monday after today: Next Week.
const nextWeek = () => tdAdd(tdToday(), ((8 - dateOf(tdToday()).getDay()) % 7) || 7);

// A due date in words, as Rivet Notes says it: Today, Tomorrow, Friday, 3 days late, 20 Nov.
function dueLabel(d) {
  const t = tdToday(), n = tdDays(t, d), at = dateOf(d);
  if (n === 0) return "Today";
  if (n === 1) return "Tomorrow";
  if (n === -1) return "Yesterday";
  if (n < -1) return -n + " days late";
  if (n < 7) return WEEKDAYS[at.getDay()];
  return at.getDate() + " " + MONTHS[at.getMonth()].slice(0, 3) + (d.slice(0, 4) === t.slice(0, 4) ? "" : " " + d.slice(0, 4));
}
// A date with its weekday, for a chip that says what a word was read as: Fri 4 Dec.
const dayWords = (d) => (d === tdToday() ? "Today" : WEEKDAYS[dateOf(d).getDay()].slice(0, 3) + " " + dateOf(d).getDate() + " " + MONTHS[dateOf(d).getMonth()].slice(0, 3));
function duePill(it) {
  const n = tdDays(tdToday(), it.due), at = dateOf(it.due);
  const cls = it.done ? "" : n < 0 ? "late" : n === 0 ? "today" : n <= 2 ? "soon" : "";
  return '<span class="tc tdue ' + cls + '" title="Due ' + WEEKDAYS[at.getDay()] + " " + at.getDate() + " " + MONTHS[at.getMonth()] + " " + at.getFullYear() + '">' + I("cal", "xs") + esc(dueLabel(it.due)) + "</span>";
}
const prioPill = (it) => (it.priority ? '<span class="tc tprio p' + it.priority + '">' + I("flag", "xs") + PRIORITY[it.priority] + "</span>" : "");

// Reads the vaults first if they aren't, then the todos of the vault shown, or of every vault.
async function loadTodos() {
  if (!S.notes.vaults) await loadVaults();
  const key = tdVault();
  if (!key) return (TD.data = { key, items: [], tags: ["task"], readOnly: {} });
  const keys = key === ALL ? todoVaults().map(keyOf) : [key];
  const got = await Promise.all(keys.map((k) => api("GET", vaultUrl(k) + "/todos").then((r) => [k, r], (e) => (keys.length > 1 && e.status !== 0 ? [k, null] : Promise.reject(e)))));
  const data = { key, items: [], tags: ["task"], readOnly: {} };
  for (const [k, r] of got) {
    if (!r) continue;
    data.tags = r.todo_tags || data.tags;
    data.readOnly[k] = Boolean(r.read_only);
    for (const t of r.todos) data.items.push(Object.assign(t, { vault: k, id: k + "\n" + t.path + "\n" + t.line }));
  }
  TD.data = data;
}

const todoTags = () => (TD.data ? TD.data.tags : ["task"]);
const plainTags = (it) => it.tags.filter((t) => !todoTags().includes(t.toLowerCase()));
const tdReadOnly = (it) => Boolean(TD.data && TD.data.readOnly[it.vault]);

// Every todo shown, or null until they're read.
const todoItems = () => (TD.data && TD.data.key === tdVault() ? TD.data.items : null);
const noteLabel = (it) => (tdVault() === ALL ? vaultName(it.vault) + " · " : "") + it.note;

// --- The smart groups ---------------------------------------------------------------------

const tdLate = (it) => !it.done && it.due && tdDays(tdToday(), it.due) < 0;
const GROUPS = [
  { id: "today", label: "Today", icon: "cal", tone: "accent", has: (it) => !it.done && it.due && tdDays(tdToday(), it.due) <= 0 },
  { id: "upcoming", label: "Upcoming", icon: "clock", tone: "blue", has: (it) => !it.done && it.due && tdDays(tdToday(), it.due) > 0 },
  { id: "overdue", label: "Overdue", icon: "warn", tone: "red", has: tdLate },
  { id: "anytime", label: "Anytime", icon: "list", tone: "yellow", has: (it) => !it.done && !it.due },
  { id: "done", label: "Done", icon: "check", tone: "green", has: (it) => it.done },
];
const groupOf = (id) => GROUPS.find((g) => g.id === id) || GROUPS[0];

// The tag picked and the words searched for.
function tdMatch(it) {
  const v = td(), q = v.query.trim().toLowerCase();
  if (v.tag && !it.tags.some((x) => x.toLowerCase() === v.tag.toLowerCase())) return false;
  return !q || it.title.toLowerCase().includes(q) || it.note.toLowerCase().includes(q) || (it.notes || "").toLowerCase().includes(q);
}
const groupCount = (id) => (todoItems() || []).filter((it) => groupOf(id).has(it) && tdMatch(it)).length;

const far = "9999-99-99";
const byDue = (a, b) => (a.due || far).localeCompare(b.due || far) || b.priority - a.priority || a.title.localeCompare(b.title);

// The sections of the group shown: Today splits into Overdue, Today and Done; Upcoming into days.
// While searching, every todo that matches, open ones first.
function sections() {
  const all = (todoItems() || []).filter(tdMatch), t0 = tdToday(), gid = td().group;
  if (td().query.trim()) return [["Open", all.filter((i) => !i.done).sort(byDue)], ["Done", all.filter((i) => i.done).sort(byDue), "", "done"]].filter((s) => s[1].length);
  const rows = all.filter(groupOf(gid).has).sort(gid === "done" ? (a, b) => (b.due || "").localeCompare(a.due || "") : byDue);
  if (gid === "today") {
    const done = all.filter((i) => i.done && i.due === t0);
    return [["Overdue", rows.filter(tdLate), "late"], ["Today", rows.filter((i) => i.due === t0)], ["Done", done, "", "done"]].filter((s) => s[1].length);
  }
  if (gid === "upcoming") {
    const by = new Map();
    for (const it of rows) {
      const n = tdDays(t0, it.due);
      const k = n === 1 ? "Tomorrow" : n < 7 ? WEEKDAYS[dateOf(it.due).getDay()] : n < 14 ? "Next week" : "Later";
      if (!by.has(k)) by.set(k, []);
      by.get(k).push(it);
    }
    return [...by.entries()];
  }
  return rows.length ? [[null, rows]] : [];
}

// "7 open", "2 due today", "1 overdue".
function tdCounts() {
  const all = todoItems() || [], t0 = tdToday();
  const open = all.filter((i) => !i.done).length, today = all.filter((i) => !i.done && i.due === t0).length, late = all.filter(tdLate).length;
  return [[open + " open", ""], today ? [today + " due today", "today"] : null, late ? [late + " overdue", "late"] : null].filter(Boolean);
}

// --- Rows ---------------------------------------------------------------------------------

const TICK = '<svg class="ttick" viewBox="0 0 24 24" aria-hidden="true"><path d="M6 12.5l4 4 8-9"/></svg>';

// A todo's round box: empty, half (in progress) or ticked, its ring in the priority's color.
function todoBox(it) {
  const state = it.done ? "true" : it.doing ? "mixed" : "false";
  return '<button class="tbox p' + (it.priority || 0) + (it.doing && !it.done ? " doing" : "") + '" role="checkbox" aria-checked="' + state + '" aria-label="' + esc(it.title || "Todo") + '" title="' + (it.done ? "Mark Not Done" : "Mark Done") + '" data-act="td-tick" data-id="' + esc(it.id) + '"' + (tdReadOnly(it) ? " disabled" : "") + ">" + TICK + "</button>";
}

function todoRow(it, hideDue) {
  const ro = tdReadOnly(it), id = esc(it.id);
  const meta = (it.doing && !it.done ? '<span class="tc tdoing">In progress</span>' : "") + (it.due && !hideDue ? duePill(it) : "") + prioPill(it) + plainTags(it).map((t) => '<span class="tc ttag">#' + esc(t) + "</span>").join("") + '<span class="tnote">' + I("note", "xs") + esc(noteLabel(it)) + "</span>";
  const act = (a, icon, label) => '<button class="tact" data-act="' + a + '" data-id="' + id + '" title="' + label + '" aria-label="' + label + '">' + I(icon, "sm") + "</button>";
  const acts = '<span class="tacts">' + (ro ? "" : act("td-tomorrow", "cal", "Due Tomorrow")) + act("td-open", "note", "Open Note") + act("td-edit", "edit", ro ? "Show" : "Change") + (ro ? "" : act("td-del", "trash", "Delete")) + "</span>";
  const under = ro ? "" : '<div class="tunder" aria-hidden="true"><span class="tul">' + I("check") + 'Done</span><span class="tur"><button class="tsw date" tabindex="-1" data-act="td-tomorrow" data-id="' + id + '">' + I("cal") + 'Tomorrow</button><button class="tsw move" tabindex="-1" data-act="td-move" data-id="' + id + '">' + I("folder") + 'Move</button><button class="tsw del" tabindex="-1" data-act="td-del" data-id="' + id + '">' + I("trash") + "Delete</button></span></div>";
  return '<div class="trow p' + (it.priority || 0) + (it.done ? " done" : "") + (S.wide && TD.sel === it.id ? " sel" : "") + '" data-id="' + id + '">' + under +
    '<div class="trow-in">' + todoBox(it) + '<button class="tmain" data-act="td-edit" data-id="' + id + '" aria-haspopup="dialog" title="' + (ro ? "Show This Todo" : "Change This Todo") + '"><span class="ttl">' + esc(it.title || "(no words)") + '</span><span class="tmeta">' + meta + "</span></button>" + acts + "</div></div>";
}

// The mascot and a line, for a group with nothing in it (Aaron asked for him here, 2026-12-03).
const tdEmpty = (title, line) => '<div class="tempty"><div class="tmascot"><img src="faces/e9dee5.svg" alt=""></div><div class="ttl">' + esc(title) + '</div><p class="muted">' + esc(line) + "</p></div>";
const EMPTY = {
  today: ["Nothing due today", "Add one below with “today” in its words."],
  upcoming: ["Nothing coming up", "Add one with a day in its words, such as “fri”."],
  overdue: ["Nothing overdue", "Todos past their due date show here."],
  anytime: ["No todos without a date", "Add one below with no day in its words."],
  done: ["Nothing done yet", "Todos you tick show here."],
};

function todoList() {
  const secs = sections();
  if (!secs.length) return td().query.trim() ? '<div class="empty"><div class="ttl">Nothing matches</div><p class="muted">Try other words or another tag.</p></div>' : tdEmpty(...EMPTY[td().group]);
  const t0 = tdToday();
  return '<div class="tlist">' + secs.map(([label, rows, cls, kind], k) => '<section class="tsec' + (kind ? " " + kind : "") + '">' + (label ? '<div class="hd ' + (cls || "") + " c" + (k % 4) + '"><span class="t">' + esc(label) + '</span><span class="sub">' + rows.length + "</span></div>" : "") + '<div class="trows">' + rows.map((it) => todoRow(it, td().group === "today" && !td().query.trim() && it.due === t0)).join("") + "</div></section>").join("") + "</div>";
}

const COLUMNS = ["To do", "In progress", "Done"];
const colOf = (it) => (it.done ? 2 : it.doing ? 1 : 0);

// The board: To do, In progress and Done. Drag a card to another column to change its progress,
// or use Left and Right on it; Space ticks it.
function todoBoard() {
  const rows = (todoItems() || []).filter(tdMatch).sort(byDue);
  let h = '<div class="tcols">';
  COLUMNS.forEach((name, k) => {
    const cards = rows.filter((r) => colOf(r) === k);
    h += '<section class="tcol" data-col="' + k + '" aria-label="' + name + '"><div class="tcol-hd"><span class="tstate s' + k + '"></span><span class="ttl">' + name + '</span><span class="sub">' + cards.length + '</span></div><div class="tcards">';
    for (const it of cards) {
      const tags = plainTags(it).map((t) => '<span class="tc ttag">#' + esc(t) + "</span>").join("");
      const meta = (it.due ? duePill(it) : "") + prioPill(it) + tags;
      h += '<div class="tcard' + (it.done ? " done" : "") + '"' + (tdReadOnly(it) ? "" : ' draggable="true"') + ' tabindex="0" data-id="' + esc(it.id) + '" aria-label="' + esc((it.title || "Todo") + ", " + name) + '" aria-description="Enter opens it. Left and Right move it a column, Space ticks it.">' + '<span class="tcard-top">' + todoBox(it) + '<button class="tmain" data-act="td-edit" data-id="' + esc(it.id) + '" tabindex="-1"><span class="ttl">' + esc(it.title || "(no words)") + '</span><span class="tnote">' + esc(noteLabel(it)) + "</span></button></span>" + (meta ? '<span class="tmeta">' + meta + "</span>" : "") + "</div>";
    }
    if (!cards.length) h += '<p class="muted small tnone">Nothing here</p>';
    h += "</div></section>";
  });
  return h + "</div>";
}

// What's under the header: the list or the board, or why there's nothing.
function todoBody() {
  const all = todoItems();
  if (!all) return '<div class="empty"><div class="spin"></div></div>';
  if (!all.length) return tdEmpty("No todos yet", addVault() ? "Add one below, or tag a todo in a note with #" + todoTags()[0] + "." : "Tag a todo in a note with #" + todoTags()[0] + " to list it here.");
  return (td().board ? todoBoard() : todoList()) + '<div class="gap"></div>';
}

// --- The line to add: dates, #tags and !priority read as they're typed --------------------

const DAYS3 = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];
const MONTHS3 = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
function weekdayOf(w) {
  w = w.replace(/[.,]$/, "");
  const k = DAYS3.indexOf(w.slice(0, 3));
  return w.length >= 3 && k >= 0 && (WEEKDAYS[k].toLowerCase().startsWith(w) || ["tues", "thur", "thurs"].includes(w)) ? k : -1;
}
function monthOf(w) {
  w = w.replace(/[.,]$/, "");
  const k = MONTHS3.indexOf(w.slice(0, 3));
  return w.length >= 3 && k >= 0 && MONTHS[k].toLowerCase().startsWith(w) ? k : -1;
}
// A day of a month: this year's, or next year's once it has gone.
function monthDay(m, d) {
  if (d < 1 || d > 31) return null;
  const t0 = tdToday(), y = +t0.slice(0, 4);
  const at = new Date(y, m, d);
  if (at.getMonth() !== m) return null;
  const s = dayOf(at);
  return tdDays(t0, s) < 0 ? dayOf(new Date(y + 1, m, d)) : s;
}
const PRIO_WORDS = { "!h": 3, "!high": 3, "!3": 3, "!m": 2, "!med": 2, "!medium": 2, "!2": 2, "!l": 1, "!low": 1, "!1": 1 };

// Reads the line to add: its words, a due date (today, tomorrow, fri, next fri, next week, in 3
// days, dec 12, 12 dec), #tags and !high, !medium or !low. Each is a span of the line, so it
// shows highlighted and as a chip. A time such as 5pm stays in the words, since a todo's due date
// in Rivet Notes is a day. Words in skip ("start:word") stay words.
function parseAdd(s, skip) {
  const toks = [...s.matchAll(/\S+/g)].map((m) => ({ w: m[0], lo: m[0].toLowerCase(), a: m.index, b: m.index + m[0].length }));
  const out = { due: null, priority: 0, tags: [], spans: [] };
  const t0 = tdToday(), dow = dateOf(t0).getDay();
  const span = (i, n, kind) => out.spans.push({ a: toks[i].a, b: toks[i + n - 1].b, kind });
  const kept = (i, n) => toks.slice(i, i + n).some((t) => skip && skip.has(t.a + ":" + t.w));
  for (let i = 0; i < toks.length; i++) {
    if (kept(i, 1)) continue;
    const t = toks[i].lo, nx = toks[i + 1] ? toks[i + 1].lo : "", nx2 = toks[i + 2] ? toks[i + 2].lo : "";
    if (/^#[\p{L}\p{N}_\-/]+$/u.test(toks[i].w)) {
      if (!out.tags.some((x) => x.toLowerCase() === t.slice(1))) out.tags.push(toks[i].w.slice(1));
      span(i, 1, "tag");
      continue;
    }
    if (PRIO_WORDS[t] && !out.priority) {
      out.priority = PRIO_WORDS[t];
      span(i, 1, "prio");
      continue;
    }
    if (out.due) continue;
    let due = null, n = 1;
    if (t === "today" || t === "tonight") due = t0;
    else if (t === "tomorrow" || t === "tmr" || t === "tmrw") due = tdAdd(t0, 1);
    else if (t === "next" && nx === "week") (due = nextWeek()), (n = 2);
    else if (t === "next" && weekdayOf(nx) >= 0) (due = tdAdd(t0, ((weekdayOf(nx) - dow + 7) % 7 || 7) + 7)), (n = 2);
    else if (weekdayOf(t) >= 0) due = tdAdd(t0, (weekdayOf(t) - dow + 7) % 7);
    else if (t === "in" && /^\d{1,3}$/.test(nx) && /^(days?|weeks?)$/.test(nx2)) (due = tdAdd(t0, +nx * (nx2[0] === "w" ? 7 : 1))), (n = 3);
    else if (monthOf(t) >= 0 && /^\d{1,2}(st|nd|rd|th)?$/.test(nx)) (due = monthDay(monthOf(t), parseInt(nx, 10))), (n = 2);
    else if (/^\d{1,2}(st|nd|rd|th)?$/.test(t) && monthOf(nx) >= 0) (due = monthDay(monthOf(nx), parseInt(t, 10))), (n = 2);
    if (!due || kept(i, n)) continue;
    out.due = due;
    span(i, n, "date");
    i += n - 1;
  }
  let title = "", at = 0;
  for (const sp of out.spans.slice().sort((x, y) => x.a - y.a)) (title += s.slice(at, sp.a)), (at = sp.b);
  out.title = (title + s.slice(at)).replace(/\s+/g, " ").trim();
  return out;
}

// What the line read, as chips: each with an x that keeps its words as words.
function addChips(p) {
  return p.spans.map((sp) => {
    const words = TD.add.slice(sp.a, sp.b);
    const x = '<button class="tx" type="button" data-act="td-unchip" data-a="' + sp.a + '" title="Keep as Words" aria-label="Keep ' + esc(words) + ' as words">' + I("close", "xs") + "</button>";
    if (sp.kind === "date") return '<span class="tc tdue today">' + I("cal", "xs") + esc(dayWords(p.due)) + x + "</span>";
    if (sp.kind === "prio") return '<span class="tc tprio p' + p.priority + '">' + I("flag", "xs") + PRIORITY[p.priority] + x + "</span>";
    return '<span class="tc ttag">' + esc(words) + x + "</span>";
  }).join("");
}
function addMirror(p) {
  let h = "", at = 0;
  for (const sp of p.spans.slice().sort((x, y) => x.a - y.a)) (h += esc(TD.add.slice(at, sp.a)) + '<mark class="k-' + sp.kind + '">' + esc(TD.add.slice(sp.a, sp.b)) + "</mark>"), (at = sp.b);
  return h + esc(TD.add.slice(at));
}
// On Home a todo with no day in its words is due today, so it shows there.
function addLine() {
  const into = addVault();
  if (!into) return "";
  const p = parseAdd(TD.add, TD.skip);
  const label = S.tab === "home" ? "Add a todo for today" : "Add a todo" + (tdVault() === ALL && todoVaults().length > 1 ? " to " + vaultName(into) : "");
  return '<form class="tqa' + (TD.add.trim() ? " has" : "") + '" id="td-add-form"><div class="tqa-chips" id="td-add-chips">' + addChips(p) + "</div>" +
    '<div class="tqa-line"><span class="tqa-plus">' + I("plus") + '</span><span class="tqa-field"><span class="tqa-mirror" id="td-add-mirror" aria-hidden="true">' + addMirror(p) + '</span><input id="td-add" placeholder="' + esc(label) + '" aria-label="' + esc(label) + '" aria-describedby="td-add-chips" autocomplete="off" spellcheck="false" enterkeyhint="done" maxlength="500" value="' + esc(TD.add) + '"></span>' +
    '<button type="button" class="tqa-more" data-act="td-new" title="Add with Details" aria-label="Add with Details" aria-haspopup="dialog">' + I("more") + '</button><button class="tqa-send" title="Add" aria-label="Add">' + I("send", "sm") + "</button></div></form>";
}
// Redraws the chips and the highlight as the line changes, leaving the field alone.
function addRefresh() {
  const p = parseAdd(TD.add, TD.skip);
  const chips = $("#td-add-chips"), mirror = $("#td-add-mirror"), form = $("#td-add-form");
  if (chips) chips.innerHTML = addChips(p);
  if (mirror) mirror.innerHTML = addMirror(p);
  if (form) form.classList.toggle("has", Boolean(TD.add.trim()));
}

// Adds the todo the line describes, in a note of its own, and says which group it went to.
async function quickAdd(field) {
  const p = parseAdd(field.value, TD.skip);
  const vault = addVault();
  if (!p.title || !vault || TD.busy) return;
  const was = TD.add;
  TD.add = "";
  TD.skip = new Set();
  field.value = "";
  addRefresh();
  try {
    const home = S.tab === "home", due = p.due || (home ? tdToday() : "");
    await tdSend(vault, "POST", "", { title: p.title, due, priority: p.priority, tags: p.tags, folder: todoFolder() });
    const g = !due ? "Anytime" : tdDays(tdToday(), due) <= 0 ? "Today" : "Upcoming";
    const here = home ? g === "Today" : g === groupOf(td().group).label;
    toast(here ? "Todo added." : "Added to " + g + ".", here ? null : { label: "Show", go: () => ((td().group = g.toLowerCase()), tdKeep(), home ? openTab("todos") : draw()) });
    const again = $("#td-add");
    if (again) again.focus();
  } catch (e) {
    TD.add = was;
    const again = $("#td-add");
    if (again) (again.value = was), addRefresh();
    toast(e.message);
  }
}

// --- The header, the groups and the tags --------------------------------------------------

const CHEV = '<svg class="i xs" viewBox="0 0 24 24" aria-hidden="true"><path d="M7 10l5 5 5-5"/></svg>';

// The vault picker: each vault, and All vaults when there's more than one.
function tdVaultSelect() {
  const vaults = todoVaults(), on = tdVault();
  const opt = (k, label) => '<option value="' + esc(k) + '"' + (k === on ? " selected" : "") + ">" + esc(label) + "</option>";
  return '<span class="tvault">' + I("folder", "sm") + '<select id="td-vault" aria-label="Vault">' + (vaults.length > 1 ? opt(ALL, "All vaults") : "") + vaults.map((v) => opt(keyOf(v), v.name + (v.share ? " (from " + v.by + ")" : ""))).join("") + "</select>" + CHEV + "</span>";
}
const tdTools = () => '<span class="ttools"><button class="btn ghost icon" data-act="td-find" title="Search Todos" aria-label="Search Todos" aria-pressed="' + td().find + '">' + I("search") + '</button><button class="btn ghost icon" data-act="td-view" title="' + (td().board ? "List" : "Board") + '" aria-label="' + (td().board ? "List" : "Board") + '">' + I(td().board ? "list" : "board") + "</button></span>";
const tdStamps = () => '<div class="tstamps">' + tdCounts().map(([w, cls], k) => '<span class="tstamp s' + k + " " + cls + '">' + w + "</span>").join("") + "</div>";
const tdFind = () => (td().find || td().query ? '<div class="tfind"><input id="td-q" class="input" type="search" placeholder="Search todos" aria-label="Search todos" autocomplete="off" value="' + esc(td().query) + '"></div>' : "");

function tdGroups(cls) {
  return '<div class="tgroups ' + cls + '" role="tablist" aria-label="Groups">' + GROUPS.map((g, k) => '<button role="tab" class="tgrp t-' + g.tone + " k" + k + '" aria-selected="' + (!td().board && !td().query.trim() && td().group === g.id) + '" data-act="td-group" data-group="' + g.id + '"><span class="tgi">' + I(g.icon, "sm") + '</span><span class="tgl">' + g.label + '</span><span class="tgn">' + groupCount(g.id) + "</span></button>").join("") + "</div>";
}
function tdTagChips() {
  const tags = [];
  for (const it of todoItems() || []) for (const t of plainTags(it)) if (!tags.some((x) => x.toLowerCase() === t.toLowerCase())) tags.push(t);
  tags.sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
  const picked = (t) => td().tag.toLowerCase() === t.toLowerCase();
  return tags.length ? '<div class="ttags" role="group" aria-label="Tags">' + tags.map((t, k) => '<button class="tc ttagbtn k' + (k % 4) + '" data-act="td-tag" data-tag="' + esc(t) + '" aria-pressed="' + picked(t) + '" title="' + (picked(t) ? "Show Every Tag" : "Only This Tag") + '">#' + esc(t) + "</button>").join("") + "</div>" : "";
}

function todosScreen() {
  if (!S.notes.vaults) return bar("Todos") + offlineBanner() + '<div class="scroll"><div class="empty"><div class="spin"></div></div></div>';
  if (!todoVaults().length) return bar("Todos") + offlineBanner() + emptyPane("check", "No vaults yet", guest() ? "Vaults people share with you show here, with their todos." : "Todos live in your vaults. Turn on Sync with Rivet Cloud for a vault in Rivet Notes on a computer.");
  const all = todoItems();
  const counts = all ? tdStamps() : "";
  if (!S.wide) {
    const now = new Date();
    const head = '<header class="thead"><div class="thead-row"><span class="tdate">' + WEEKDAYS[now.getDay()] + " " + now.getDate() + " " + MONTHS[now.getMonth()] + '</span><span class="grow"></span>' + tdTools() + '</div><div class="thead-row"><h1 class="tbig">Todos</h1><span class="grow"></span>' + tdVaultSelect() + "</div>" + counts + "</header>";
    const top = all && all.length ? (td().board ? "" : tdGroups("stickers")) + tdTagChips() : "";
    return '<div class="todos phone">' + head + offlineBanner() + tdFind() + '<div class="scroll' + (td().board ? " tboard" : "") + '" id="todos">' + top + todoBody() + "</div>" + addLine() + "</div>";
  }
  const g = groupOf(td().group);
  const side = '<aside class="tside"><div class="tside-top">' + tdVaultSelect() + "</div>" + tdGroups("rail") + (tdTagChips() ? '<div class="tside-hd">Tags</div>' + tdTagChips() : "") + "</aside>";
  const title = td().board ? "Board" : td().query.trim() ? "Search" : g.label;
  const pane = '<section class="tpane"><header class="thead"><div class="thead-row"><div class="grow"><h1 class="tbig">' + title + '</h1><div class="tcounts">' + tdCounts().map(([w, cls]) => '<span class="' + cls + '">' + w + "</span>").join('<span class="tsep">·</span>') + "</div></div>" + tdTools() + "</div></header>" + offlineBanner() + tdFind() + '<div class="scroll' + (td().board ? " tboard" : "") + '" id="todos">' + todoBody() + "</div>" + addLine() + "</section>";
  return '<div class="todos wide' + (td().board ? " board" : "") + '">' + side + pane + (td().board ? "" : '<aside class="tdetail" aria-label="Todo">' + tdDetail() + "</aside>") + "</div>";
}

// The Todos row at the top of the notes column, which opens Todos on that vault.
function todosEntry() {
  if (!shown("todos") || (vaultOf(S.vault) || {}).memories) return "";
  return '<button class="nrow tentry" data-act="td-page">' + I("check", "sm") + '<span class="nbody"><span class="nline"><span class="ttl ell">Todos</span></span><span class="sub ell">The todos in this vault</span></span></button>';
}

const tdItem = (id) => (todoItems() || []).find((i) => i.id === id);

// --- Talking to the server ------------------------------------------------------------------

// One change to a todo on the server, then the todos read again. Gives the server's answer.
async function tdSend(vault, method, path, body) {
  TD.busy = true;
  try {
    return await api(method, vaultUrl(vault) + "/todos" + (path || ""), body);
  } finally {
    TD.busy = false;
    await loadTodos().catch(() => {});
    if (S.tab === "home") await loadHome().catch(() => {});
    if (S.tab === "todos" || S.tab === "home") draw();
  }
}

// Puts notes back as the server had them before a change, which undoes it.
async function tdUndo(vault, undo) {
  try {
    for (const u of undo.slice().reverse()) {
      const res = await noteFetch("PUT", fileUrl(vault, u.path, u.version), u.text);
      if (!res.ok) throw new Failed(res.status, ((await res.json().catch(() => ({}))).error) || "The server couldn't undo it (" + res.status + ").");
    }
  } catch (e) {
    toast(e.message);
  }
  await loadTodos().catch(() => {});
  if (S.tab === "home") await loadHome().catch(() => {});
  draw();
}

const idOf = (vault, t) => vault + "\n" + t.path + "\n" + t.line;

// Ticks a todo, or sets it to " " to do, "/" in progress or "x" done, with Undo.
async function setTodoMark(it, mark) {
  if (tdReadOnly(it)) return;
  const was = it.done ? "x" : it.doing ? "/" : " ";
  if (was === mark) return;
  Object.assign(it, { done: mark === "x", doing: mark === "/" });
  draw();
  try {
    const got = await tdSend(it.vault, "PUT", "", { path: it.path, line: it.line, raw: it.raw, mark, folder: todoFolder() });
    if (TD.sel === it.id && got.todo) TD.sel = idOf(it.vault, got.todo);
    toast(mark === "x" ? "Marked done." : mark === "/" ? "Marked in progress." : "Marked not done.", { label: "Undo", go: () => tdUndo(it.vault, got.undo) });
  } catch (e) {
    toast(e.message);
  }
}

// Ticking from a row: the box pops and draws its check, a ring goes out, the words are struck
// through, then the row folds away. With reduced motion the row only fades.
function tickRow(it, box) {
  const row = box && box.closest(".trow");
  if (it.done || !row || td().board || td().group === "done") return setTodoMark(it, it.done ? " " : "x");
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  box.setAttribute("aria-checked", "true");
  row.classList.add("done", "ticking");
  setTimeout(() => row.classList.add("leaving"), still ? 300 : 650);
  setTimeout(() => setTodoMark(it, "x"), still ? 600 : 1000);
}

// The todo as it is, to change one thing in it: the server takes the whole todo.
const tdBody = (it, more) => Object.assign({ path: it.path, line: it.line, raw: it.raw, title: it.title, notes: it.notes || "", tags: it.tags, due: it.due || "", priority: it.priority || 0, folder: todoFolder() }, more);

async function tdChange(it, more, said) {
  try {
    const got = await tdSend(it.vault, "PUT", "", tdBody(it, more));
    if (TD.sel === it.id && got.todo) TD.sel = idOf(it.vault, got.todo);
    toast(said, { label: "Undo", go: () => tdUndo(it.vault, got.undo) });
  } catch (e) {
    toast(e.message);
  }
}

async function deleteTodo(it) {
  try {
    const got = await tdSend(it.vault, "DELETE", "?path=" + encodeURIComponent(it.path) + "&line=" + it.line + "&raw=" + encodeURIComponent(it.raw) + "&folder=" + encodeURIComponent(todoFolder()));
    if (TD.sel === it.id) (TD.sel = ""), (TD.form = null);
    toast("Todo deleted.", { label: "Undo", go: () => tdUndo(it.vault, got.undo) });
  } catch (e) {
    toast(e.message);
  }
}

// --- The todo's fields: a sheet on a phone, the pane beside the list in a wide window --------

// The notes of a vault a todo can go in, read when the fields open.
async function tdNotesOf(vault) {
  if (S.notes.lists[vault]) return S.notes.lists[vault];
  const got = await api("GET", vaultUrl(vault) + "/notes").catch(() => ({ notes: [] }));
  return got.notes;
}

// What the fields hold, from a todo, or empty for a new one.
function tdForm(it, pane) {
  const vault = it ? it.vault : addVault();
  return { it, pane, vault, ro: it ? tdReadOnly(it) : false, title: it ? it.title : TD.add.trim(), notes: it ? it.notes || "" : "", due: it ? it.due || "" : "", priority: it ? it.priority || 0 : 0, tags: it ? plainTags(it) : [], into: it ? it.path : "", mark: it ? (it.done ? "x" : it.doing ? "/" : " ") : " ", list: null, err: "", state: "" };
}

function formHtml(F) {
  const dis = F.ro ? " disabled" : "";
  const pick = (act, val, on, label, extra) => '<button type="button" class="tc tpick ' + (extra || "") + '" data-act="' + act + '" data-v="' + esc(val) + '" aria-pressed="' + on + '"' + dis + ">" + label + "</button>";
  const quick = [["Today", tdToday()], ["Tomorrow", tdAdd(tdToday(), 1)], ["Next Week", nextWeek()]];
  const other = F.due && !quick.some((q) => q[1] === F.due);
  const own = todoFolder() ? "A note of its own in " + todoFolder() : "A note of its own";
  const opt = (k, l, on) => '<option value="' + esc(k) + '"' + (on ? " selected" : "") + ">" + esc(l) + "</option>";
  const list = (F.list || []).slice().sort((a, b) => a.path.localeCompare(b.path));
  if (F.it && !list.some((n) => n.path === F.it.path)) list.unshift({ path: F.it.path });
  const notesOpts = (F.it ? "" : opt("", own, !F.into)) + list.map((n) => opt(n.path, n.path.replace(/\.md$/, ""), F.into === n.path)).join("");
  const vaults = todoVaults().filter((v) => !v.read_only);
  const prop = (icon, label, body) => '<div class="tf-prop"><span class="tf-k">' + icon + "<span>" + label + '</span></span><div class="tf-v">' + body + "</div></div>";
  return (
    '<div class="tf-title">' + (F.it ? todoBox(F.it) : '<span class="tf-new">' + I("plus") + "</span>") + '<textarea id="tf-title" class="tf-words" rows="1" maxlength="500" placeholder="What to do" aria-label="Words"' + dis + ">" + esc(F.title) + "</textarea>" + (F.pane ? "" : '<button type="button" class="btn ghost icon" data-act="tf-close" title="Close" aria-label="Close">' + I("close") + "</button>") + "</div>" +
    (F.ro ? '<p class="hint tf-ro">' + esc(vaultName(F.vault)) + " is shared with you to read.</p>" : "") +
    '<textarea id="tf-notes" class="tf-notes" rows="2" placeholder="Notes" aria-label="Notes"' + dis + ">" + esc(F.notes) + "</textarea>" +
    '<div class="tf-props">' +
    prop(I("cal", "sm"), "Due", quick.map(([l, d]) => pick("tf-due", d, F.due === d, l)).join("") + '<label class="tc tpick tf-date' + (other ? " on" : "") + '">' + I("cal", "xs") + "<span>" + (other ? esc(dayWords(F.due)) : "Pick a Date") + '</span><input type="date" id="tf-due" aria-label="Due date" value="' + esc(F.due) + '"' + dis + "></label>" + (F.due ? pick("tf-due", "", false, I("close", "xs") + "No Date", "tf-clear") : "")) +
    prop(I("flag", "sm"), "Priority", PRIORITY.map((p, k) => pick("tf-prio", k, F.priority === k, (k ? I("flag", "xs") : "") + p, "tf-p p" + k)).join("")) +
    prop('<span class="tf-hash" aria-hidden="true">#</span>', "Tags", F.tags.map((t, k) => '<span class="tc ttag">#' + esc(t) + (F.ro ? "" : '<button type="button" class="tx" data-act="tf-untag" data-v="' + k + '" title="Remove Tag" aria-label="Remove #' + esc(t) + '">' + I("close", "xs") + "</button>") + "</span>").join("") + (F.ro ? "" : '<input id="tf-tag" class="tf-tag" placeholder="Add tag" aria-label="Add a tag" autocomplete="off" enterkeyhint="done">')) +
    (!F.it && vaults.length > 1 ? prop(I("folder", "sm"), "Vault", '<select id="tf-vault" class="input tf-sel">' + vaults.map((v) => opt(keyOf(v), v.name, keyOf(v) === F.vault)).join("") + "</select>") : "") +
    prop(I("note", "sm"), "Note", '<select id="tf-note" class="input tf-sel" aria-label="Note"' + dis + ">" + notesOpts + "</select>") +
    (F.it ? prop(I("refresh", "sm"), "Progress", '<div class="seg tf-seg" role="radiogroup" aria-label="Progress">' + [[" ", "To Do"], ["/", "In Progress"], ["x", "Done"]].map(([m, l]) => '<button type="button" role="radio" data-act="tf-mark" data-v="' + m + '" aria-checked="' + (F.mark === m) + '" aria-pressed="' + (F.mark === m) + '"' + dis + ">" + l + "</button>").join("") + "</div>") : "") +
    "</div>" +
    '<p class="err" role="alert">' + esc(F.err) + "</p>" +
    '<div class="tf-foot">' + (F.it ? '<button type="button" class="btn ghost" data-act="td-open" data-id="' + esc(F.it.id) + '">' + I("note", "sm") + "Open Note</button>" + (F.ro ? "" : '<button type="button" class="btn dangertext" data-act="td-del" data-id="' + esc(F.it.id) + '">' + I("trash", "sm") + "Delete</button>") : "") + '<span class="grow"></span>' +
    (F.pane ? '<span class="muted small tf-state" role="status">' + esc(F.state) + "</span>" : F.ro ? '<button type="button" class="btn" data-act="tf-close">Close</button>' : '<button class="btn accent" id="tf-save">' + (F.it ? "Save" : "Add Todo") + "</button>") +
    "</div>"
  );
}

// The pane beside the list: the todo picked, or a line saying how to pick one.
function tdDetail() {
  const it = tdItem(TD.sel);
  if (!it) return '<div class="tdetail-none"><p class="muted">Pick a todo to see and change it here.</p></div>';
  if (!TD.form || !TD.form.pane || !TD.form.it || TD.form.it.id !== it.id) {
    const keep = TD.form && TD.form.pane && TD.form.list && TD.form.vault === it.vault ? TD.form.list : null;
    TD.form = tdForm(it, true);
    TD.form.list = keep;
  } else TD.form.it = it;
  if (!TD.form.list) tdNotesOf(it.vault).then((l) => { if (TD.form && TD.form.it && TD.form.it.id === it.id) (TD.form.list = l), draw(); });
  return '<form class="tform pane" id="tf" novalidate>' + formHtml(TD.form) + "</form>";
}

// Opens the sheet: a bottom sheet on a phone, a dialog in a wide window. With no todo, it adds one.
async function openTodo(it, focus) {
  const F = tdForm(it, false);
  if (!F.vault) return;
  F.list = await tdNotesOf(F.vault);
  TD.sheet = F;
  const wrap = document.createElement("div");
  wrap.className = "sheet-wrap tsheet" + (S.wide ? " rv-dialog" : "");
  wrap.innerHTML = '<form class="sheet tform" id="tf" role="dialog" aria-modal="true" aria-label="' + (F.ro ? "Todo" : it ? "Change Todo" : "New Todo") + '" novalidate>' + (S.wide ? "" : '<div class="grab"></div>') + formHtml(F) + "</form>";
  wrap.addEventListener("click", (e) => e.target === wrap && tfClose());
  wrap.addEventListener("keydown", (e) => e.key === "Escape" && tfClose());
  document.body.append(wrap);
  F.wrap = wrap;
  const first = wrap.querySelector(focus || "#tf-title");
  if (first && !F.ro) first.focus();
}
const tfOf = (el) => (el.closest(".tsheet") ? TD.sheet : TD.form);
function tfClose() {
  if (TD.sheet && TD.sheet.wrap) TD.sheet.wrap.remove();
  TD.sheet = null;
}
// Draws the fields again after a pick, keeping what's typed.
function tfRedraw(F) {
  const f = F.pane ? $("#tf") : F.wrap && F.wrap.querySelector("form");
  if (!f) return;
  f.innerHTML = (F.pane || S.wide ? "" : '<div class="grab"></div>') + formHtml(F);
}

// What the server is asked to make the todo, from the fields.
function tfBody(F) {
  const body = { title: F.title.trim(), notes: F.notes, due: F.due, priority: F.priority, tags: F.tags, folder: todoFolder(), mark: F.mark };
  if (!F.it) return Object.assign(body, F.into ? { path: F.into } : {});
  return Object.assign(body, { path: F.it.path, line: F.it.line, raw: F.it.raw, tags: F.it.tags.filter((t) => todoTags().includes(t.toLowerCase())).concat(F.tags) }, F.into && F.into !== F.it.path ? { to: F.into } : {});
}

// Saves the sheet, or a change in the pane as soon as it's made.
function tfSave(F) {
  if (F.ro) return;
  if (!F.title.trim()) {
    F.err = "Give the todo a few words.";
    tfRedraw(F);
    return;
  }
  F.err = "";
  if (!F.pane) {
    const b = F.wrap.querySelector("#tf-save");
    if (b) b.setAttribute("aria-busy", "true");
    return tdSend(F.it ? F.it.vault : F.vault, F.it ? "PUT" : "POST", "", tfBody(F)).then(
      () => {
        tfClose();
        if (!F.it) (TD.add = ""), (TD.skip = new Set());
      },
      (e) => ((F.err = e.message), tfRedraw(F))
    );
  }
  F.state = "Saving…";
  const st = $(".tf-state");
  if (st) st.textContent = F.state;
  TD.saving = TD.saving.then(async () => {
    try {
      const it = tdItem(TD.sel) || F.it;
      F.it = it;
      const got = await tdSend(it.vault, "PUT", "", tfBody(F));
      if (got.todo) TD.sel = idOf(it.vault, got.todo);
      const now = tdItem(TD.sel);
      if (now) (F.it = now), (F.into = now.path);
      F.state = "Saved";
    } catch (e) {
      F.state = "";
      F.err = e.message;
    }
    if (TD.form === F) draw();
  });
}

function tfClick(act, el) {
  const F = tfOf(el);
  if (!F) return;
  if (act === "tf-close") return tfClose();
  if (F.ro) return;
  if (act === "tf-due") F.due = el.dataset.v;
  if (act === "tf-prio") F.priority = +el.dataset.v;
  if (act === "tf-untag") F.tags.splice(+el.dataset.v, 1);
  if (act === "tf-mark") F.mark = el.dataset.v;
  if (F.pane) return tfSave(F);
  tfRedraw(F);
}

// --- Acting -----------------------------------------------------------------------------

function tdClick(act, el) {
  const v = td();
  if (act.startsWith("tf-")) return tfClick(act, el);
  if (act === "td-page") {
    v.vault = S.vault;
    tdKeep();
    return openTab("todos");
  }
  const it = el.dataset && el.dataset.id ? tdItem(el.dataset.id) : null;
  if (act === "td-open") {
    if (!it) return;
    tfClose();
    S.tab = "notes";
    S.vault = it.vault;
    remember(VAULT, S.vault);
    S.noteFrom = "todos";
    loadNotes().catch(() => {});
    return openNote(it.vault, it.path);
  }
  if (act === "td-tick") return it ? tickRow(it, el.closest ? el : null) : undefined;
  if (act === "td-edit") {
    if (!it) return;
    if (S.wide && !v.board) return (TD.sel = it.id), draw();
    return openTodo(it);
  }
  if (act === "td-move") return it ? openTodo(it, "#tf-note") : undefined;
  if (act === "td-del") return it ? (tfClose(), deleteTodo(it)) : undefined;
  if (act === "td-tomorrow") return it ? tdChange(it, { due: tdAdd(tdToday(), 1) }, "Due tomorrow.") : undefined;
  if (act === "td-new") return openTodo(null);
  if (act === "td-unchip") {
    const sp = parseAdd(TD.add, TD.skip).spans.find((s) => s.a === +el.dataset.a);
    if (sp) for (const m of TD.add.matchAll(/\S+/g)) if (m.index >= sp.a && m.index < sp.b) TD.skip.add(m.index + ":" + m[0]);
    addRefresh();
    const f = $("#td-add");
    return f && f.focus();
  }
  if (act === "td-view") v.board = !v.board;
  if (act === "td-group") (v.group = el.dataset.group), (v.board = false), (v.query = ""), (v.find = false);
  if (act === "td-find") {
    v.find = !v.find || Boolean(v.query);
    if (!v.find) v.query = "";
  }
  if (act === "td-tag") v.tag = v.tag.toLowerCase() === el.dataset.tag.toLowerCase() ? "" : el.dataset.tag;
  tdKeep();
  draw();
  if (act === "td-find" && v.find) $("#td-q").focus();
}

// The sheet sits outside the app, so its buttons are heard here.
document.addEventListener("click", (e) => {
  const el = e.target.closest && e.target.closest(".tsheet [data-act]");
  if (el && !el.disabled) tdClick(el.dataset.act, el);
});

document.addEventListener("submit", (e) => {
  if (e.target.id === "td-add-form") {
    e.preventDefault();
    return quickAdd($("#td-add"));
  }
  if (e.target.id === "tf" && TD.sheet) {
    e.preventDefault();
    tfSave(TD.sheet);
  }
});
document.addEventListener("change", (e) => {
  const id = e.target.id;
  if (id === "td-vault") {
    td().vault = e.target.value;
    td().tag = "";
    TD.sel = "";
    tdKeep();
    draw();
    return loadTodos().then(draw, (err) => toast(err.message));
  }
  if (!id.startsWith("tf-")) return;
  const F = tfOf(e.target);
  if (!F || F.ro) return;
  if (id === "tf-due") F.due = e.target.value;
  if (id === "tf-note") F.into = e.target.value;
  if (id === "tf-vault") {
    F.vault = e.target.value;
    F.into = "";
    return tdNotesOf(F.vault).then((l) => ((F.list = l), tfRedraw(F)));
  }
  if (id === "tf-title" || id === "tf-notes" || id === "tf-tag") return F.pane && (id !== "tf-tag") ? tfSave(F) : undefined;
  if (F.pane) return tfSave(F);
  tfRedraw(F);
});
document.addEventListener("input", (e) => {
  const id = e.target.id;
  if (id === "td-q") {
    td().query = e.target.value;
    const body = document.getElementById("todos");
    if (body) body.innerHTML = (S.wide || td().board ? "" : tdGroups("stickers") + tdTagChips()) + todoBody();
    return;
  }
  if (id === "td-add") {
    TD.add = e.target.value;
    for (const k of [...TD.skip]) if (TD.add.slice(+k.split(":")[0]).split(/\s/)[0] !== k.slice(k.indexOf(":") + 1)) TD.skip.delete(k);
    return addRefresh();
  }
  if (id === "tf-title" || id === "tf-notes") {
    const F = tfOf(e.target);
    if (F) F[id === "tf-title" ? "title" : "notes"] = e.target.value;
  }
});
document.addEventListener("scroll", (e) => {
  if (e.target.id === "td-add") $("#td-add-mirror").scrollLeft = e.target.scrollLeft;
}, true);

// Keys: a tag typed in the fields goes in on Enter or a comma; Escape clears the line to add; a
// board card moves with Left and Right, ticks with Space and opens with Enter.
document.addEventListener("keydown", (e) => {
  if (e.target.id === "tf-tag" && (e.key === "Enter" || e.key === ",")) {
    e.preventDefault();
    const F = tfOf(e.target), t = e.target.value.trim().replace(/^#/, "");
    if (!F || !t || !/^[\p{L}\p{N}_\-/]+$/u.test(t)) return;
    if (!F.tags.some((x) => x.toLowerCase() === t.toLowerCase())) F.tags.push(t);
    if (F.pane) return tfSave(F);
    tfRedraw(F);
    const again = F.wrap.querySelector("#tf-tag");
    if (again) again.focus();
    return;
  }
  if (e.target.id === "tf-title" && e.key === "Enter") {
    e.preventDefault();
    const F = tfOf(e.target);
    if (F && F.pane) return e.target.blur();
    if (F) tfSave(F);
    return;
  }
  if (e.target.id === "td-add" && e.key === "Escape") {
    TD.add = "";
    TD.skip = new Set();
    e.target.value = "";
    return addRefresh();
  }
  const card = e.target.classList && e.target.classList.contains("tcard") ? e.target : null;
  const it = card && tdItem(card.dataset.id);
  if (!it) return;
  const k = colOf(it);
  if (e.key === "Enter") {
    e.preventDefault();
    return openTodo(it);
  }
  const to = e.key === " " ? (k === 2 ? 0 : 2) : e.key === "ArrowLeft" && k > 0 ? k - 1 : e.key === "ArrowRight" && k < 2 ? k + 1 : null;
  if (to == null) return;
  e.preventDefault();
  setTodoMark(it, " /x"[to]);
});

// Swiping a row on a touch screen: right past the line ticks it, left shows Tomorrow, Move and
// Delete under it until it's swiped back or another row is touched.
const SW = { row: null, x: 0, y: 0, dx: 0, open: 0, lock: "" };
function swipeClose(except) {
  for (const r of document.querySelectorAll(".trow.open")) if (r !== except) r.classList.remove("open"), (r.querySelector(".trow-in").style.transform = "");
}
document.addEventListener("pointerdown", (e) => {
  const inner = e.pointerType !== "mouse" && e.target.closest && e.target.closest(".todos.phone .trow-in");
  SW.lock = "";
  swipeClose(inner && inner.parentNode);
  if (!inner || !inner.parentNode.querySelector(".tunder")) return (SW.row = null);
  Object.assign(SW, { row: inner.parentNode, x: e.clientX, y: e.clientY, open: inner.parentNode.classList.contains("open") ? -204 : 0, lock: "" });
  SW.dx = SW.open;
});
document.addEventListener("pointermove", (e) => {
  if (!SW.row) return;
  const mx = e.clientX - SW.x, my = e.clientY - SW.y;
  if (!SW.lock && Math.abs(mx) + Math.abs(my) > 10) SW.lock = Math.abs(mx) > Math.abs(my) * 1.3 ? "x" : "y";
  if (SW.lock !== "x") return;
  SW.dx = Math.max(-230, Math.min(170, SW.open + mx));
  SW.row.querySelector(".trow-in").style.transform = "translateX(" + SW.dx + "px)";
  SW.row.classList.add("swiping");
  SW.row.classList.toggle("go", SW.dx > 90);
});
function swipeEnd() {
  const row = SW.row;
  SW.row = null;
  if (!row || SW.lock !== "x") return;
  row.classList.remove("swiping", "go");
  const inner = row.querySelector(".trow-in");
  const it = tdItem(row.dataset.id);
  if (SW.dx > 90 && it) {
    inner.style.transform = "";
    return tickRow(it, row.querySelector(".tbox"));
  }
  const open = SW.dx < -70;
  row.classList.toggle("open", open);
  inner.style.transform = open ? "translateX(-204px)" : "";
}
document.addEventListener("pointerup", swipeEnd);
document.addEventListener("pointercancel", swipeEnd);
// A swipe that moved the row isn't a tap on it.
document.addEventListener("click", (e) => {
  if (SW.lock === "x" && e.target.closest && e.target.closest(".trow-in")) {
    e.stopPropagation();
    e.preventDefault();
    SW.lock = "";
  }
}, true);

// Dragging a card to another column.
document.addEventListener("dragstart", (e) => {
  const card = e.target.closest && e.target.closest(".tcard");
  if (!card) return;
  S.tdDrag = card.dataset.id;
  card.classList.add("dragging");
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", card.querySelector(".ttl").textContent);
});
document.addEventListener("dragend", () => {
  S.tdDrag = null;
  for (const el of document.querySelectorAll(".tcard.dragging, .tcol.over")) el.classList.remove("dragging", "over");
});
document.addEventListener("dragover", (e) => {
  const col = S.tdDrag && e.target.closest && e.target.closest(".tcol");
  if (!col) return;
  e.preventDefault();
  for (const c of document.querySelectorAll(".tcol.over")) if (c !== col) c.classList.remove("over");
  col.classList.add("over");
});
document.addEventListener("drop", (e) => {
  const col = S.tdDrag && e.target.closest && e.target.closest(".tcol");
  if (!col) return;
  e.preventDefault();
  const it = tdItem(S.tdDrag);
  S.tdDrag = null;
  const to = +col.dataset.col;
  if (it && colOf(it) !== to) setTodoMark(it, " /x"[to]);
  else draw();
});
