"use strict";
// Notes' Todos: the super todos across a vault, as Rivet Notes' Todos page shows them, in a list
// grouped by when they're due, their priority or their note, or on a board of To do, In progress
// and Done. A super todo is a Markdown task with one of the todo tags (#task unless Rivet Notes
// syncs others), its due date and priority written in the line:
// "- [ ] Send the invoice #task #work due:2026-12-01 priority:high". Ticking one writes the line
// back as Rivet Notes does and saves the note with the version it was read at, so the server
// merges it with a change made on another device.

// How the page is sorted and filtered, kept on this device as Rivet Notes keeps it per computer.
const TODO_VIEW = "rivet-cloud-todo-view";
let TDV = null;
function td() {
  if (!TDV) TDV = Object.assign({ board: false, show: "open", when: "any", sort: "due" }, recall(TODO_VIEW) || {}, { tag: "", query: "" });
  return TDV;
}
const tdKeep = () => remember(TODO_VIEW, { board: td().board, show: td().show, when: td().when, sort: td().sort });

const PRIORITY = ["None", "Low", "Medium", "High"];
const PRIORITY_WORD = { high: 3, h: 3, 1: 3, medium: 2, med: 2, m: 2, 2: 2, low: 1, l: 1, 3: 1 };

// One task line read as Rivet Notes reads it: its box, its words, its #tags, "due:" and
// "priority:". Null when the line isn't a task.
function parseTask(line, text) {
  text = text.replace(/[\r\n]+$/, "");
  const m = /^(\s*)[-*+] \[([ xX/])\](?: |$)/.exec(text);
  if (!m) return null;
  const it = { line, raw: text, done: m[2] === "x" || m[2] === "X", doing: m[2] === "/", tags: [], due: "", priority: 0 };
  const words = [];
  for (const w of text.slice(m[0].length).split(/\s+/).filter(Boolean)) {
    const t = w.startsWith("#") ? w.slice(1) : "";
    const d = /^due:(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(w);
    const p = w.startsWith("priority:") ? PRIORITY_WORD[w.slice(9).toLowerCase()] : undefined;
    if (t && /^[\p{L}\p{N}_\-/]+$/u.test(t) && !/^\d+$/.test(t)) {
      if (!it.tags.some((x) => x.toLowerCase() === t.toLowerCase())) it.tags.push(t);
    } else if (d && validDay(+d[1], +d[2], +d[3])) it.due = d[1] + "-" + d[2].padStart(2, "0") + "-" + d[3].padStart(2, "0");
    else if (p) it.priority = p;
    else words.push(w);
  }
  it.title = words.join(" ");
  return it;
}

function validDay(y, mo, d) {
  const x = new Date(Date.UTC(y, mo - 1, d));
  return x.getUTCFullYear() === y && x.getUTCMonth() === mo - 1 && x.getUTCDate() === d;
}

// The line written back with its box set to "mark" (" ", "/" or "x"), as Rivet Notes writes it:
// the indent and bullet, the words, then the tags, the due date and the priority.
function writeTask(text, mark) {
  const it = parseTask(0, text);
  if (!it) return text;
  const indent = /^\s*/.exec(text)[0];
  let s = indent + text[indent.length] + " [" + mark + "] " + it.title;
  for (const t of it.tags) s += " #" + t;
  if (it.due) s += " due:" + it.due;
  if (it.priority) s += " priority:" + PRIORITY[it.priority].toLowerCase();
  return s;
}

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

// The vault's todo tags and each note's task lines, read again from the server.
async function loadTodos() {
  const vault = S.vault;
  if (!vault) return;
  const got = await api("GET", vaultUrl(vault) + "/notes?tasks=1");
  S.notes.todos = { vault, tags: got.todo_tags || ["task"], notes: got.notes.map((n) => ({ path: n.path, title: n.title, tasks: n.tasks || [] })) };
  notesKept();
}

const todoTags = () => (S.notes.todos && S.notes.todos.vault === S.vault ? S.notes.todos.tags : ["task"]);
const plainTags = (it) => it.tags.filter((t) => !todoTags().includes(t.toLowerCase()));

// Every super todo in the open vault, or null until they're read.
function todoItems() {
  const t = S.notes.todos;
  if (!t || t.vault !== S.vault) return null;
  const out = [];
  for (const n of t.notes)
    for (const l of n.tasks) {
      const it = parseTask(l.line, l.text);
      if (it && it.tags.some((x) => t.tags.includes(x.toLowerCase()))) out.push(Object.assign(it, { path: n.path, note: n.title }));
    }
  return out;
}

// The section a task is in: when it's due, its priority, or its note, following the sort.
function todoGroup(it) {
  const v = td();
  if (it.done && v.sort !== "note") return "Done";
  if (v.sort === "priority") return it.priority ? PRIORITY[it.priority] + " priority" : "No priority";
  if (v.sort === "note") return it.note;
  if (!it.due) return "No date";
  const n = tdDays(tdToday(), it.due);
  return n < 0 ? "Overdue" : n === 0 ? "Today" : n <= 7 ? "Next 7 days" : "Later";
}

// The tasks the filters let through, sorted as Rivet Notes sorts them.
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
    return !q || i.title.toLowerCase().includes(q) || i.note.toLowerCase().includes(q);
  });
  const far = "9999-99-99";
  const by = {
    due: (a, b) => a.done - b.done || (a.due || far).localeCompare(b.due || far) || b.priority - a.priority,
    priority: (a, b) => a.done - b.done || b.priority - a.priority || (a.due || far).localeCompare(b.due || far),
    note: (a, b) => a.note.toLowerCase().localeCompare(b.note.toLowerCase()) || a.line - b.line,
  };
  return rows.sort(by[v.sort] || by.due);
}

// A task's box: empty, half (in progress) or ticked. It ticks the task, as on a computer.
function todoBox(it) {
  const state = it.done ? "true" : it.doing ? "mixed" : "false";
  return '<button class="tbox' + (it.done ? " done" : it.doing ? " doing" : "") + '" role="checkbox" aria-checked="' + state + '" aria-label="' + esc(it.title || "Task") + '" title="' + (it.done ? "Mark not done" : "Mark done") + '" data-act="td-tick" data-path="' + esc(it.path) + '" data-line="' + it.line + '"' + (readOnly(S.vault) ? " disabled" : "") + ">" + (it.done ? I("check", "sm") : "") + "</button>";
}

function todoRow(it) {
  const extra = plainTags(it).map((t) => "#" + t).join(" ");
  const sub = td().sort === "note" ? extra : [it.note, extra].filter(Boolean).join("  ·  ");
  const meta = (it.doing && !it.done ? '<span class="chip accent">In progress</span>' : "") + (it.due ? duePill(it) : "") + prioFlag(it);
  return '<div class="trow' + (it.done ? " done" : "") + '">' + todoBox(it) + '<button class="tmain" data-act="td-open" data-path="' + esc(it.path) + '" title="Open ' + esc(it.note) + '"><span class="ttl ell block">' + esc(it.title || "(no text)") + '</span><span class="sub ell block">' + esc(sub) + "</span></button>" + (meta ? '<span class="tmeta">' + meta + "</span>" : "") + "</div>";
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
  const ro = readOnly(S.vault);
  let h = '<div class="tcols">';
  COLUMNS.forEach((name, k) => {
    const cards = rows.filter((r) => colOf(r) === k);
    h += '<section class="tcol" data-col="' + k + '" aria-label="' + name + '"><div class="tcol-hd"><span class="tstate s' + k + '"></span><span class="ttl">' + name + '</span><span class="sub">' + cards.length + '</span></div><div class="tcards">';
    for (const it of cards) {
      const tags = plainTags(it).map((t) => '<span class="ttag">#' + esc(t) + "</span>").join("");
      const meta = (it.due ? duePill(it) : "") + prioPill(it);
      h += '<div class="tcard' + (it.done ? " done" : "") + '"' + (ro ? "" : ' draggable="true"') + ' tabindex="0" data-path="' + esc(it.path) + '" data-line="' + it.line + '" aria-label="' + esc((it.title || "Task") + ", " + name) + '" aria-description="Enter opens its note. Left and Right move it a column, Space ticks it.">' + '<span class="tcard-top">' + todoBox(it) + '<button class="tmain" data-act="td-open" data-path="' + esc(it.path) + '" tabindex="-1"><span class="ttl block">' + esc(it.title || "(no text)") + '</span><span class="sub ell block">' + esc(it.note) + "</span></button></span>" + (tags ? '<span class="ttags-in">' + tags + "</span>" : "") + (meta ? '<span class="tmeta">' + meta + "</span>" : "") + "</div>";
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
  if (!all.length) return '<div class="empty"><div class="big-ic">' + I("check") + '</div><div class="ttl">No todos yet</div><p class="muted">Tag a task in a note with #' + esc(todoTags()[0]) + " to list it here.</p></div>";
  const rows = todoRows(all);
  if (td().board) return todoBoard(rows) + '<div class="gap"></div>';
  if (!rows.length) return '<div class="empty"><div class="ttl">Nothing matches</div><p class="muted">Try other words or filters.</p></div>';
  return todoList(rows) + '<div class="gap"></div>';
}

function todosScreen() {
  const v = td(), all = todoItems();
  const open = all ? all.filter((i) => !i.done).length : 0;
  const back = S.wide ? "" : '<button class="btn ghost icon tall back" data-act="td-back" aria-label="Back">' + I("back") + "</button>";
  const on = (k) => v.board === (k === "board");
  const views = '<div class="seg tview" role="radiogroup" aria-label="View">' + [["list", "List"], ["board", "Board"]].map(([k, label]) => '<button role="radio" data-act="td-view" data-view="' + k + '" aria-checked="' + on(k) + '" aria-pressed="' + on(k) + '" title="' + label + '" aria-label="' + label + '">' + I(k, "sm") + "</button>").join("") + "</div>";
  const head = '<header class="top">' + back + '<h1 class="titles"><span class="ell">Todos</span><span class="muted ell">' + esc(vaultName(S.vault) + (all ? " · " + open + " open" : "")) + "</span></h1>" + views + "</header>";
  const select = (id, label, value, list) => '<select class="input tsel" id="' + id + '" aria-label="' + label + '">' + list.map(([k, l]) => '<option value="' + k + '"' + (k === value ? " selected" : "") + ">" + l + "</option>").join("") + "</select>";
  const shows = v.board ? "" : '<div class="seg" role="radiogroup" aria-label="Show">' + [["open", "Open"], ["doing", "In progress"], ["done", "Done"], ["all", "All"]].map(([k, l]) => '<button role="radio" data-act="td-show" data-show="' + k + '" aria-checked="' + (v.show === k) + '" aria-pressed="' + (v.show === k) + '">' + l + "</button>").join("") + "</div>";
  const tags = [];
  for (const it of all || []) for (const t of plainTags(it)) if (!tags.some((x) => x.toLowerCase() === t.toLowerCase())) tags.push(t);
  tags.sort((a, b) => a.toLowerCase().localeCompare(b.toLowerCase()));
  const picked = (t) => v.tag.toLowerCase() === t.toLowerCase();
  const chips = tags.length ? '<div class="ttags">' + tags.map((t) => '<button class="chip" data-act="td-tag" data-tag="' + esc(t) + '" aria-pressed="' + picked(t) + '" title="' + (picked(t) ? "Show every tag" : "Only this tag") + '">#' + esc(t) + "</button>").join("") + "</div>" : "";
  const filters =
    '<div class="tbar"><input id="td-q" class="input" type="search" placeholder="Search todos" aria-label="Search todos" autocomplete="off" value="' + esc(v.query) + '">' +
    '<div class="tfilters">' + shows + '<span class="grow"></span>' +
    select("td-when", "When", v.when, [["any", "Any time"], ["overdue", "Overdue"], ["today", "Due today"], ["week", "Next 7 days"], ["nodate", "No date"]]) +
    select("td-sort", "Sort", v.sort, [["due", "By due date"], ["priority", "By priority"], ["note", "By note"]]) +
    "</div>" + chips + "</div>";
  return head + offlineBanner() + filters + '<div class="scroll' + (v.board ? " tboard" : "") + '" id="todos">' + todoBody() + "</div>";
}

// The Todos row at the top of the notes column.
function todosEntry() {
  const all = todoItems();
  const sub = all ? all.filter((i) => !i.done).length + " open" : "Tasks tagged #" + todoTags()[0];
  return '<button class="nrow tentry" data-act="td-page" aria-current="' + Boolean(S.todos) + '">' + I("check", "sm") + '<span class="nbody"><span class="nline"><span class="ttl ell">Todos</span></span><span class="sub ell">' + esc(sub) + "</span></span></button>";
}

// Sets a task's box (" " to do, "/" in progress, "x" done) in its note on the server, if the line
// is still the one shown, and saves the note on the version it was read at.
async function setTodoMark(path, line, mark) {
  const vault = S.vault;
  const n = S.notes.todos && S.notes.todos.notes.find((x) => x.path === path);
  const l = n && n.tasks.find((x) => x.line === line);
  if (!l || readOnly(vault)) return;
  const raw = l.text.replace(/\r$/, "");
  const next = writeTask(raw, mark);
  if (next === raw) return;
  l.text = next;
  draw();
  try {
    const res = await noteFetch("GET", fileUrl(vault, path));
    if (!res.ok) throw new Failed(res.status, res.status === 404 ? "This note isn't on the server any more." : "The server couldn't open it (" + res.status + ").");
    const text = await res.text();
    const version = +res.headers.get("x-rivet-version") || 0;
    const lines = text.split("\n");
    if ((lines[line] || "").replace(/\r$/, "") !== raw) {
      toast("That task changed; showing it again.");
      return loadTodos().then(draw, () => draw());
    }
    lines[line] = next + (lines[line].endsWith("\r") ? "\r" : "");
    await saveNote(vault, path, version, lines.join("\n"));
  } catch (e) {
    l.text = raw;
    toast(e.message);
  }
  return loadTodos().then(draw, () => draw());
}

function tdItem(el) {
  const path = el.dataset.path, line = +el.dataset.line;
  return (todoItems() || []).find((i) => i.path === path && i.line === line);
}

async function openTodos() {
  S.todos = true;
  S.note = null;
  draw();
  return loadTodos().then(draw, (err) => (err.status === 0 && S.notes.todos ? draw() : toast(err.message)));
}

function tdClick(act, el) {
  const v = td();
  if (act === "td-page") return openTodos();
  if (act === "td-back") {
    S.todos = false;
    return draw();
  }
  if (act === "td-open") {
    S.todos = false;
    S.noteFrom = "todos";
    return openNote(S.vault, el.dataset.path);
  }
  if (act === "td-tick") {
    const it = tdItem(el);
    return it ? setTodoMark(it.path, it.line, it.done ? " " : "x") : undefined;
  }
  if (act === "td-view") v.board = el.dataset.view === "board";
  if (act === "td-show") v.show = el.dataset.show;
  if (act === "td-tag") v.tag = v.tag.toLowerCase() === el.dataset.tag.toLowerCase() ? "" : el.dataset.tag;
  tdKeep();
  draw();
}

document.addEventListener("change", (e) => {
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

// A card with the keyboard: Left and Right move it a column, Space ticks it, Enter opens its note.
document.addEventListener("keydown", (e) => {
  const card = e.target.classList && e.target.classList.contains("tcard") ? e.target : null;
  const it = card && tdItem(card);
  if (!it) return;
  const k = colOf(it);
  if (e.key === "Enter") {
    e.preventDefault();
    return tdClick("td-open", card);
  }
  const to = e.key === " " ? (k === 2 ? 0 : 2) : e.key === "ArrowLeft" && k > 0 ? k - 1 : e.key === "ArrowRight" && k < 2 ? k + 1 : null;
  if (to == null) return;
  e.preventDefault();
  setTodoMark(it.path, it.line, " /x"[to]);
});

// Dragging a card to another column.
document.addEventListener("dragstart", (e) => {
  const card = e.target.closest && e.target.closest(".tcard");
  if (!card) return;
  S.tdDrag = { path: card.dataset.path, line: +card.dataset.line };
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
  const d = S.tdDrag;
  S.tdDrag = null;
  const it = (todoItems() || []).find((i) => i.path === d.path && i.line === d.line);
  const to = +col.dataset.col;
  if (it && colOf(it) !== to) setTodoMark(it.path, it.line, " /x"[to]);
  else draw();
});
