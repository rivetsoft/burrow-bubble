"use strict";
// Todos: the todos in the person's vaults, as Rivet Notes' Todos page shows them, in a list
// grouped by when they're due, their priority or their note, or on a board of To do, In progress
// and Done. A todo is a Markdown task with one of the todo tags (#task unless Rivet Notes syncs
// others), its due date and priority written in the line, and its notes in the lines indented
// under it: "- [ ] Send the invoice #task #work due:2026-12-01 priority:high". The server reads
// and writes them in the notes (/todos on each vault), so a todo added here shows in Rivet Notes
// on a computer and the other way round. One added on its own gets a note of its own in the
// vault's todos folder.

// How the page is sorted and filtered, and the vault it shows, kept on this device as Rivet Notes
// keeps its view per computer.
const TODO_VIEW = "rivet-cloud-todo-view";
let TDV = null;
function td() {
  if (!TDV) TDV = Object.assign({ board: false, show: "open", when: "any", sort: "due", vault: "" }, recall(TODO_VIEW) || {}, { tag: "", query: "" });
  return TDV;
}
const tdKeep = () => remember(TODO_VIEW, { board: td().board, show: td().show, when: td().when, sort: td().sort, vault: td().vault });

// Every vault: "*" for all of them together.
const ALL = "*";
// The todos read: { key: the vault or ALL, items, tags, readOnly: { vault: true } }.
const TD = { data: null, edit: null, busy: false };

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
const WEEKDAYS = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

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
function duePill(it) {
  const n = tdDays(tdToday(), it.due), at = dateOf(it.due);
  const cls = it.done ? "done" : n < 0 ? "late" : n === 0 ? "today" : n <= 2 ? "soon" : "";
  return '<span class="tdue ' + cls + '" title="Due ' + WEEKDAYS[at.getDay()] + " " + at.getDate() + " " + MONTHS[at.getMonth()] + " " + at.getFullYear() + '">' + I("cal", "xs") + esc(dueLabel(it.due)) + "</span>";
}
const prioFlag = (it) => (it.priority ? '<span class="tflag p' + it.priority + '" title="' + PRIORITY[it.priority] + ' priority">' + I("flag", "sm") + "</span>" : "");
const prioPill = (it) => (it.priority ? '<span class="tprio p' + it.priority + '">' + I("flag", "xs") + PRIORITY[it.priority] + "</span>" : "");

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

// The section a todo is in: when it's due, its priority, or its note, following the sort.
function todoGroup(it) {
  const v = td();
  if (it.done && v.sort !== "note") return "Done";
  if (v.sort === "priority") return it.priority ? PRIORITY[it.priority] + " priority" : "No priority";
  if (v.sort === "note") return noteLabel(it);
  if (!it.due) return "No date";
  const n = tdDays(tdToday(), it.due);
  return n < 0 ? "Overdue" : n === 0 ? "Today" : n <= 7 ? "Next 7 days" : "Later";
}

// The todos the filters let through, sorted as Rivet Notes sorts them.
function todoRows(all) {
  const v = td(), t0 = tdToday(), q = v.query.trim().toLowerCase();
  const rows = all.filter((i) => {
    if (!v.board && !(v.show === "open" ? !i.done : v.show === "doing" ? i.doing && !i.done : v.show === "done" ? i.done : true)) return false;
    const n = i.due ? tdDays(t0, i.due) : null;
    if (v.when === "overdue" && !(n != null && n < 0 && !i.done)) return false;
    if (v.when === "today" && n !== 0) return false;
    if (v.when === "week" && !(n != null && n >= 0 && n <= 7)) return false;
    if (v.when === "nodate" && i.due) return false;
    if (v.tag && !i.tags.some((x) => x.toLowerCase() === v.tag.toLowerCase())) return false;
    return !q || i.title.toLowerCase().includes(q) || i.note.toLowerCase().includes(q) || (i.notes || "").toLowerCase().includes(q);
  });
  const far = "9999-99-99";
  const by = {
    due: (a, b) => a.done - b.done || (a.due || far).localeCompare(b.due || far) || b.priority - a.priority,
    priority: (a, b) => a.done - b.done || b.priority - a.priority || (a.due || far).localeCompare(b.due || far),
    note: (a, b) => noteLabel(a).toLowerCase().localeCompare(noteLabel(b).toLowerCase()) || a.line - b.line,
  };
  return rows.sort(by[v.sort] || by.due);
}

// A todo's box: empty, half (in progress) or ticked. It ticks the todo, as on a computer.
function todoBox(it) {
  const state = it.done ? "true" : it.doing ? "mixed" : "false";
  return '<button class="tbox' + (it.done ? " done" : it.doing ? " doing" : "") + '" role="checkbox" aria-checked="' + state + '" aria-label="' + esc(it.title || "Todo") + '" title="' + (it.done ? "Mark Not Done" : "Mark Done") + '" data-act="td-tick" data-id="' + esc(it.id) + '"' + (tdReadOnly(it) ? " disabled" : "") + ">" + (it.done ? I("check", "sm") : "") + "</button>";
}

function todoRow(it) {
  const extra = plainTags(it).map((t) => "#" + t).join(" ");
  const sub = (td().sort === "note" ? [extra] : [noteLabel(it), extra]).concat(it.notes ? [it.notes.split("\n")[0]] : []).filter(Boolean).join("  ·  ");
  const meta = (it.doing && !it.done ? '<span class="chip accent">In progress</span>' : "") + (it.due ? duePill(it) : "") + prioFlag(it);
  return '<div class="trow' + (it.done ? " done" : "") + '">' + todoBox(it) + '<button class="tmain" data-act="td-edit" data-id="' + esc(it.id) + '" aria-haspopup="dialog" title="' + (tdReadOnly(it) ? "Show this todo" : "Change this todo") + '"><span class="ttl ell block">' + esc(it.title || "(no words)") + '</span><span class="sub ell block">' + esc(sub) + "</span></button>" + (meta ? '<span class="tmeta">' + meta + "</span>" : "") + "</div>";
}

// The list: a section for each group, with how many are in it.
function todoList(rows) {
  let h = "", last = null;
  rows.forEach((it, k) => {
    const g = todoGroup(it);
    if (g !== last) {
      let n = 0;
      while (k + n < rows.length && todoGroup(rows[k + n]) === g) n++;
      if (last != null) h += "</div></section>";
      h += '<section class="group"><div class="hd' + (g === "Overdue" ? " late" : "") + '"><span class="t">' + esc(g) + '</span><span class="sub">' + n + '</span></div><div class="boxed">';
      last = g;
    }
    h += todoRow(it);
  });
  return '<div class="tgroups">' + h + (last != null ? "</div></section>" : "") + "</div>";
}

const COLUMNS = ["To do", "In progress", "Done"];
const colOf = (it) => (it.done ? 2 : it.doing ? 1 : 0);

// The board: To do, In progress and Done. Drag a card to another column to change its progress,
// or use Left and Right on it; Space ticks it.
function todoBoard(rows) {
  let h = '<div class="tcols">';
  COLUMNS.forEach((name, k) => {
    const cards = rows.filter((r) => colOf(r) === k);
    h += '<section class="tcol" data-col="' + k + '" aria-label="' + name + '"><div class="tcol-hd"><span class="tstate s' + k + '"></span><span class="ttl">' + name + '</span><span class="sub">' + cards.length + '</span></div><div class="tcards">';
    for (const it of cards) {
      const tags = plainTags(it).map((t) => '<span class="ttag">#' + esc(t) + "</span>").join("");
      const meta = (it.due ? duePill(it) : "") + prioPill(it);
      h += '<div class="tcard' + (it.done ? " done" : "") + '"' + (tdReadOnly(it) ? "" : ' draggable="true"') + ' tabindex="0" data-id="' + esc(it.id) + '" aria-label="' + esc((it.title || "Todo") + ", " + name) + '" aria-description="Enter opens it. Left and Right move it a column, Space ticks it.">' + '<span class="tcard-top">' + todoBox(it) + '<button class="tmain" data-act="td-edit" data-id="' + esc(it.id) + '" tabindex="-1"><span class="ttl block">' + esc(it.title || "(no words)") + '</span><span class="sub ell block">' + esc(noteLabel(it)) + "</span></button></span>" + (tags ? '<span class="ttags-in">' + tags + "</span>" : "") + (meta ? '<span class="tmeta">' + meta + "</span>" : "") + "</div>";
    }
    if (!cards.length) h += '<p class="muted small tnone">Nothing here</p>';
    h += "</div></section>";
  });
  return h + "</div>";
}

// What's under the filters: the list or the board, or why there's nothing.
function todoBody() {
  const all = todoItems();
  if (!all) return '<div class="empty"><div class="spin"></div></div>';
  if (!all.length) return '<div class="empty"><div class="big-ic">' + I("check") + '</div><div class="ttl">No todos yet</div><p class="muted">' + (addVault() ? "Add one above, or tag a todo in a note with #" + esc(todoTags()[0]) + "." : "Tag a todo in a note with #" + esc(todoTags()[0]) + " to list it here.") + "</p></div>";
  const rows = todoRows(all);
  if (td().board) return todoBoard(rows) + '<div class="gap"></div>';
  if (!rows.length) return '<div class="empty"><div class="ttl">Nothing matches</div><p class="muted">Try other words or filters.</p></div>';
  return todoList(rows) + '<div class="gap"></div>';
}

// The vault picker: each vault, and All vaults when there's more than one.
function tdVaultSelect() {
  const vaults = todoVaults(), on = tdVault();
  const opt = (k, label) => '<option value="' + esc(k) + '"' + (k === on ? " selected" : "") + ">" + esc(label) + "</option>";
  return '<select class="input tsel tvault" id="td-vault" aria-label="Vault">' + (vaults.length > 1 ? opt(ALL, "All vaults") : "") + vaults.map((v) => opt(keyOf(v), v.name + (v.share ? " (from " + v.by + ")" : ""))).join("") + "</select>";
}

function todosScreen() {
  if (!S.notes.vaults) return bar("Todos") + offlineBanner() + '<div class="scroll"><div class="empty"><div class="spin"></div></div></div>';
  if (!todoVaults().length) return bar("Todos") + offlineBanner() + emptyPane("check", "No vaults yet", guest() ? "Vaults people share with you show here, with their todos." : "Todos live in your vaults. Turn on Sync with Rivet Cloud for a vault in Rivet Notes on a computer.");
  const v = td(), all = todoItems();
  const open = all ? all.filter((i) => !i.done).length : 0;
  const on = (k) => v.board === (k === "board");
  const views = '<div class="seg tview" role="radiogroup" aria-label="View">' + [["list", "List"], ["board", "Board"]].map(([k, label]) => '<button role="radio" data-act="td-view" data-view="' + k + '" aria-checked="' + on(k) + '" aria-pressed="' + on(k) + '" title="' + label + '" aria-label="' + label + '">' + I(k, "sm") + "</button>").join("") + "</div>";
  const head = '<header class="top"><h1 class="titles"><span class="ell">Todos</span><span class="muted ell">' + esc(all ? (open === 1 ? "1 open" : open + " open") : "") + "</span></h1>" + views + "</header>";
  const into = addVault();
  const add = into
    ? '<form class="tadd" id="td-add-form"><input id="td-add" class="input" placeholder="Add a todo' + (tdVault() === ALL && todoVaults().length > 1 ? " to " + esc(vaultName(into)) : "") + '" aria-label="Add a todo" autocomplete="off" enterkeyhint="done" maxlength="500"><button type="button" class="btn ghost icon" data-act="td-new" title="Add with Details" aria-label="Add with Details" aria-haspopup="dialog">' + I("more") + "</button></form>"
    : "";
  const select = (id, label, value, list) => '<select class="input tsel" id="' + id + '" aria-label="' + label + '">' + list.map(([k, l]) => '<option value="' + k + '"' + (k === value ? " selected" : "") + ">" + l + "</option>").join("") + "</select>";
  const shows = v.board ? "" : '<div class="seg" role="radiogroup" aria-label="Show">' + [["open", "Open"], ["doing", "In progress"], ["done", "Done"], ["all", "All"]].map(([k, l]) => '<button role="radio" data-act="td-show" data-show="' + k + '" aria-checked="' + (v.show === k) + '" aria-pressed="' + (v.show === k) + '">' + l + "</button>").join("") + "</div>";
  const tags = [];
  for (const it of all || []) for (const t of plainTags(it)) if (!tags.some((x) => x.toLowerCase() === t.toLowerCase())) tags.push(t);
  tags.sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
  const picked = (t) => v.tag.toLowerCase() === t.toLowerCase();
  const chips = tags.length ? '<div class="ttags">' + tags.map((t) => '<button class="chip" data-act="td-tag" data-tag="' + esc(t) + '" aria-pressed="' + picked(t) + '" title="' + (picked(t) ? "Show Every Tag" : "Only This Tag") + '">#' + esc(t) + "</button>").join("") + "</div>" : "";
  const filters =
    '<div class="tbar"><div class="tfind">' + tdVaultSelect() + '<input id="td-q" class="input" type="search" placeholder="Search todos" aria-label="Search todos" autocomplete="off" value="' + esc(v.query) + '"></div>' + add +
    '<div class="tfilters">' + shows + '<span class="grow"></span>' +
    select("td-when", "When", v.when, [["any", "Any time"], ["overdue", "Overdue"], ["today", "Due today"], ["week", "Next 7 days"], ["nodate", "No date"]]) +
    select("td-sort", "Sort", v.sort, [["due", "By due date"], ["priority", "By priority"], ["note", "By note"]]) +
    "</div>" + chips + "</div>";
  return head + offlineBanner() + filters + '<div class="scroll' + (v.board ? " tboard" : "") + '" id="todos">' + todoBody() + "</div>";
}

// The Todos row at the top of the notes column, which opens Todos on that vault.
function todosEntry() {
  if (!shown("todos") || (vaultOf(S.vault) || {}).memories) return "";
  return '<button class="nrow tentry" data-act="td-page">' + I("check", "sm") + '<span class="nbody"><span class="nline"><span class="ttl ell">Todos</span></span><span class="sub ell">The todos in this vault</span></span></button>';
}

const tdItem = (id) => (todoItems() || []).find((i) => i.id === id);

// One change to a todo on the server, then the todos read again. Gives the server's answer.
async function tdSend(vault, method, path, body) {
  TD.busy = true;
  try {
    return await api(method, vaultUrl(vault) + "/todos" + (path || ""), body);
  } finally {
    TD.busy = false;
    await loadTodos().catch(() => {});
    if (S.tab === "todos") draw();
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
  draw();
}

// Ticks a todo, or sets it to " " to do, "/" in progress or "x" done, with Undo.
async function setTodoMark(it, mark) {
  if (tdReadOnly(it)) return;
  const was = it.done ? "x" : it.doing ? "/" : " ";
  if (was === mark) return;
  Object.assign(it, { done: mark === "x", doing: mark === "/" });
  draw();
  try {
    const got = await tdSend(it.vault, "PUT", "", { path: it.path, line: it.line, raw: it.raw, mark, folder: todoFolder() });
    toast(mark === "x" ? "Marked done." : mark === "/" ? "Marked in progress." : "Marked not done.", { label: "Undo", go: () => tdUndo(it.vault, got.undo) });
  } catch (e) {
    toast(e.message);
  }
}

async function deleteTodo(it) {
  try {
    const got = await tdSend(it.vault, "DELETE", "?path=" + encodeURIComponent(it.path) + "&line=" + it.line + "&raw=" + encodeURIComponent(it.raw) + "&folder=" + encodeURIComponent(todoFolder()));
    toast("Todo deleted.", { label: "Undo", go: () => tdUndo(it.vault, got.undo) });
  } catch (e) {
    toast(e.message);
  }
}

// Adds a todo from the one line at the top: its words only, in a note of its own.
async function quickAdd(field) {
  const title = field.value.trim();
  const vault = addVault();
  if (!title || !vault || TD.busy) return;
  field.value = "";
  try {
    await tdSend(vault, "POST", "", { title, folder: todoFolder() });
    const again = $("#td-add");
    if (again) again.focus();
  } catch (e) {
    field.value = title;
    toast(e.message);
  }
}

// --- The todo's sheet: add with details, or change one -------------------------------------

// The notes of a vault a todo can go in, read when the sheet opens.
async function tdNotesOf(vault) {
  if (S.notes.lists[vault]) return S.notes.lists[vault];
  const got = await api("GET", vaultUrl(vault) + "/notes").catch(() => ({ notes: [] }));
  return got.notes;
}

// Opens the sheet: a bottom sheet on a phone, a dialog in a wide window. With no todo, it adds one.
async function openTodo(it) {
  const vault = it ? it.vault : addVault();
  if (!vault) return;
  const ro = it ? tdReadOnly(it) : false;
  const notes = await tdNotesOf(vault);
  const folder = todoFolder();
  const wrap = document.createElement("div");
  wrap.className = "sheet-wrap tsheet" + (S.wide ? " rv-dialog" : "");
  const today = tdToday();
  const tomorrow = dayOf(new Date(Date.now() + 86400000));
  const opt = (k, l, on) => '<option value="' + esc(k) + '"' + (on ? " selected" : "") + ">" + esc(l) + "</option>";
  const own = folder ? "A note of its own in " + folder : "A note of its own";
  const noteOpts = opt("", own, !it) + notes.slice().sort((a, b) => a.path.localeCompare(b.path)).map((n) => opt(n.path, n.path.replace(/\.md$/, ""), it && it.path === n.path)).join("");
  const vaultOpts = todoVaults().filter((v) => !v.read_only).map((v) => opt(keyOf(v), v.name, keyOf(v) === vault)).join("");
  const prio = (it && it.priority) || 0;
  wrap.innerHTML =
    '<form class="sheet" role="dialog" aria-modal="true" aria-labelledby="td-title-h" novalidate>' + (S.wide ? "" : '<div class="grab"></div>') +
    '<h2 id="td-title-h">' + (ro ? "Todo" : it ? "Change Todo" : "New Todo") + "</h2>" +
    (ro ? '<p class="hint">' + esc(vaultName(vault)) + " is shared with you to read.</p>" : "") +
    '<label class="field"><span>Todo</span><input class="input" id="tde-title" autocomplete="off" maxlength="500" required></label>' +
    '<label class="field"><span>Notes</span><textarea class="input" id="tde-notes" rows="2" placeholder="Optional"></textarea></label>' +
    '<div class="tde-row"><label class="field"><span>Due</span><input class="input" type="date" id="tde-due"></label>' +
    '<div class="tde-quick"><div class="seg" role="group" aria-label="Due soon"><button type="button" data-due="' + today + '">Today</button><button type="button" data-due="' + tomorrow + '">Tomorrow</button><button type="button" data-due="">None</button></div></div></div>' +
    '<div class="field"><span id="tde-prio-l">Priority</span><div class="seg tde-prio" role="radiogroup" aria-labelledby="tde-prio-l">' + PRIORITY.map((p, k) => '<button type="button" role="radio" data-prio="' + k + '" aria-checked="' + (k === prio) + '" aria-pressed="' + (k === prio) + '">' + p + "</button>").join("") + "</div></div>" +
    '<label class="field"><span>Tags</span><input class="input" id="tde-tags" autocomplete="off" placeholder="#work #home"></label>' +
    (it ? "" : '<label class="field"><span>Vault</span><select class="input" id="tde-vault">' + vaultOpts + "</select></label>") +
    '<label class="field"><span>Note</span><select class="input" id="tde-note">' + noteOpts + "</select></label>" +
    '<p class="err" role="alert"></p>' +
    '<div class="acts">' + (ro ? "" : '<button class="btn accent" id="tde-save">' + (it ? "Save" : "Add Todo") + "</button>") + '<button type="button" class="btn ghost" id="tde-cancel">' + (ro ? "Close" : "Cancel") + "</button>" +
    (it ? '<span class="tde-more"><button type="button" class="btn ghost" id="tde-open">' + I("note", "sm") + "Open Note</button>" + (ro ? "" : '<button type="button" class="btn dangertext" id="tde-delete">' + I("trash", "sm") + "Delete</button>") + "</span>" : "") +
    "</div></form>";
  const f = wrap.querySelector("form");
  const q = (s) => wrap.querySelector(s);
  q("#tde-title").value = it ? it.title : ($("#td-add") || { value: "" }).value.trim();
  q("#tde-notes").value = it ? it.notes || "" : "";
  q("#tde-due").value = it ? it.due || "" : "";
  q("#tde-tags").value = it ? plainTags(it).map((t) => "#" + t).join(" ") : "";
  if (it && !notes.some((n) => n.path === it.path)) q("#tde-note").insertAdjacentHTML("beforeend", opt(it.path, it.path.replace(/\.md$/, ""), true));
  if (ro) for (const el of f.querySelectorAll("input, textarea, select, .seg button")) el.disabled = true;
  let priority = prio;
  const end = () => {
    wrap.remove();
    TD.edit = null;
  };
  for (const b of f.querySelectorAll("[data-due]")) b.onclick = () => (q("#tde-due").value = b.dataset.due);
  for (const b of f.querySelectorAll("[data-prio]"))
    b.onclick = () => {
      priority = +b.dataset.prio;
      for (const o of f.querySelectorAll("[data-prio]")) o.setAttribute("aria-checked", String(o === b)), o.setAttribute("aria-pressed", String(o === b));
    };
  if (!it)
    q("#tde-vault").onchange = async (e) => {
      const list = await tdNotesOf(e.target.value);
      q("#tde-note").innerHTML = opt("", own, true) + list.map((n) => opt(n.path, n.path.replace(/\.md$/, ""), false)).join("");
    };
  q("#tde-cancel").onclick = end;
  wrap.addEventListener("click", (e) => e.target === wrap && end());
  wrap.addEventListener("keydown", (e) => e.key === "Escape" && end());
  if (it) {
    q("#tde-open").onclick = () => {
      end();
      tdClick("td-open", { dataset: { id: it.id } });
    };
    if (!ro)
      q("#tde-delete").onclick = () => {
        end();
        deleteTodo(it);
      };
  }
  f.onsubmit = async (e) => {
    e.preventDefault();
    if (ro) return;
    const title = q("#tde-title").value.trim();
    if (!title) return (q(".err").textContent = "Give the todo a few words."), q("#tde-title").focus();
    const body = {
      title,
      notes: q("#tde-notes").value,
      due: q("#tde-due").value,
      priority,
      tags: q("#tde-tags").value.split(/[\s,]+/).map((t) => t.replace(/^#/, "")).filter(Boolean),
      folder,
    };
    const into = q("#tde-note").value;
    q("#tde-save").setAttribute("aria-busy", "true");
    try {
      if (it) await tdSend(vault, "PUT", "", Object.assign(body, { path: it.path, line: it.line, raw: it.raw }, into !== it.path ? { to: into } : {}));
      else {
        await tdSend(q("#tde-vault").value, "POST", "", Object.assign(body, into ? { path: into } : {}));
        const top = $("#td-add");
        if (top) top.value = "";
      }
      end();
    } catch (x) {
      q(".err").textContent = x.message;
      q("#tde-save").removeAttribute("aria-busy");
    }
  };
  TD.edit = wrap;
  document.body.append(wrap);
  if (!ro) q("#tde-title").focus();
}

function tdClick(act, el) {
  const v = td();
  if (act === "td-page") {
    v.vault = S.vault;
    tdKeep();
    return openTab("todos");
  }
  if (act === "td-open") {
    const it = tdItem(el.dataset.id);
    if (!it) return;
    S.tab = "notes";
    S.vault = it.vault;
    remember(VAULT, S.vault);
    S.noteFrom = "todos";
    loadNotes().catch(() => {});
    return openNote(it.vault, it.path);
  }
  if (act === "td-tick") {
    const it = tdItem(el.dataset.id);
    return it ? setTodoMark(it, it.done ? " " : "x") : undefined;
  }
  if (act === "td-edit") {
    const it = tdItem(el.dataset.id);
    return it ? openTodo(it) : undefined;
  }
  if (act === "td-new") return openTodo(null);
  if (act === "td-view") v.board = el.dataset.view === "board";
  if (act === "td-show") v.show = el.dataset.show;
  if (act === "td-tag") v.tag = v.tag.toLowerCase() === el.dataset.tag.toLowerCase() ? "" : el.dataset.tag;
  tdKeep();
  draw();
}

document.addEventListener("submit", (e) => {
  if (e.target.id !== "td-add-form") return;
  e.preventDefault();
  quickAdd($("#td-add"));
});
document.addEventListener("change", (e) => {
  if (e.target.id === "td-vault") {
    td().vault = e.target.value;
    td().tag = "";
    tdKeep();
    draw();
    return loadTodos().then(draw, (err) => toast(err.message));
  }
  if (e.target.id !== "td-when" && e.target.id !== "td-sort") return;
  td()[e.target.id === "td-when" ? "when" : "sort"] = e.target.value;
  tdKeep();
  draw();
});
document.addEventListener("input", (e) => {
  if (e.target.id !== "td-q") return;
  td().query = e.target.value;
  const body = document.getElementById("todos");
  if (body) body.innerHTML = todoBody();
});

// A card with the keyboard: Left and Right move it a column, Space ticks it, Enter opens it.
document.addEventListener("keydown", (e) => {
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
