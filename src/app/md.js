"use strict";
// Markdown commands on plain text, with no page: formatting, the slash menu's blocks, moving a
// block and making a super todo. Each does what Rivet Notes does on a computer and writes the same
// Markdown, checked against the vectors both are tested on (apps/rivet-notes/tests/
// editor-vectors.json). Positions count the text's UTF-16 units, as a browser's cursor does.

// --- Formatting ----------------------------------------------------------------------------------
// Wraps the selection (or the word at the cursor) in marks, or takes them off; makes links; sets
// headings; turns lines into lists, todos, quotes or a code block and back. Gives the text and the
// new selection. kind: bold, italic, strike, code, link, h0 (plain text) to h6, bullet, number,
// task, quote, tick, codeblock.

function mdFormat(t, a, b, kind) {
  if (a > b) [a, b] = [b, a];
  const word = (c) => /[\p{L}\p{N}_'-]/u.test(c || "");
  const wordAt = (at) => {
    let x = at, y = at;
    while (x > 0 && word(t[x - 1])) x--;
    while (y < t.length && word(t[y])) y++;
    return x < y ? [x, y] : null;
  };
  if (kind === "bold" || kind === "italic" || kind === "strike" || kind === "code") {
    const m = { bold: "**", italic: "*", strike: "~~", code: "\x60" }[kind];
    const n = m.length;
    if (a === b) {
      const w = wordAt(a);
      if (!w) return [t.slice(0, a) + m + m + t.slice(a), a + n, a + n];
      [a, b] = w;
    }
    while (a < b && /\s/.test(t[a])) a++;
    while (b > a && /\s/.test(t[b - 1])) b--;
    const run = (at, back) => {
      let k = 0;
      if (back) while (at - k > 0 && t[at - k - 1] === m[0]) k++;
      else while (at + k < t.length && t[at + k] === m[0]) k++;
      return k;
    };
    const has = (k) => (m === "*" ? k === 1 || k === 3 : m === "**" ? k === 2 || k === 3 : k >= n);
    const before = run(a, true), after = run(b, false);
    if (before === after && before >= n && has(before)) return [t.slice(0, a - n) + t.slice(a, b) + t.slice(b + n), a - n, b - n];
    const inner = t.slice(a, b);
    let ib = 0, ia = 0;
    while (ib < inner.length && inner[ib] === m[0]) ib++;
    while (ia < inner.length && inner[inner.length - 1 - ia] === m[0]) ia++;
    if (inner.length >= 2 * n && ib === ia && has(ib)) return [t.slice(0, a) + inner.slice(n, inner.length - n) + t.slice(b), a, b - 2 * n];
    return [t.slice(0, a) + m + inner + m + t.slice(b), a + n, b + n];
  }
  if (kind === "link") {
    if (a === b) {
      let x = a, y = a;
      while (x > 0 && !/\s/.test(t[x - 1])) x--;
      while (y < t.length && !/\s/.test(t[y])) y++;
      const w = x < y && t.slice(x, y).includes("://") ? [x, y] : wordAt(a);
      if (w) [a, b] = w;
    }
    const picked = t.slice(a, b);
    if (picked.includes("://")) return [t.slice(0, a) + "[](" + picked + ")" + t.slice(b), a + 1, a + 1];
    const at = picked ? a + picked.length + 3 : a + 1;
    return [t.slice(0, a) + "[" + picked + "]()" + t.slice(b), at, at];
  }
  if (kind === "codeblock") {
    const ls = mdLineStart(t, a);
    let le = t.indexOf("\n", b);
    if (le < 0) le = t.length;
    // The cursor goes after the opening fence, to type the language.
    return [t.slice(0, ls) + "\x60\x60\x60\n" + t.slice(ls, le) + "\n\x60\x60\x60" + t.slice(le), ls + 3, ls + 3];
  }
  // Whole lines: headings, bullets, todos, numbers, quotes and ticking.
  const head = /^h([0-6])$/.exec(kind);
  const level = head ? +head[1] : -1;
  const spans = [];
  let start = 0;
  for (let i = 0; i < t.length; i++) if (t[i] === "\n") spans.push([start, i]), (start = i + 1);
  spans.push([start, t.length]);
  const first = Math.max(0, spans.findIndex(([s, e]) => a >= s && a <= e));
  const lastAt = spans.findIndex(([s, e]) => b >= s && b <= e);
  const chosen = spans.slice(first, Math.max(lastAt < 0 ? first : lastAt, first) + 1);
  // A line's list or quote mark: its indent, the mark's length after it, and what it is.
  const marker = (l) => {
    const ind = /^[ \t]*/.exec(l)[0].length;
    const r = l.slice(ind);
    let m;
    if ((m = /^[-*+] \[[ xX\/]\] /.exec(r))) return [ind, m[0].length, "task"];
    if ((m = /^[-*+] /.exec(r))) return [ind, 2, "bullet"];
    if (r.startsWith("> ")) return [ind, 2, "quote"];
    if ((m = /^\d+[.)] /.exec(r))) return [ind, m[0].length, "number"];
    return [ind, 0, ""];
  };
  const headingLen = (l) => {
    const m = /^(#{1,6}) /.exec(l);
    return m ? [m[0].length, m[1].length] : [0, 0];
  };
  // Every line picked is this kind already, so the marks come off.
  const all = chosen.every(([s, e]) => (head ? headingLen(t.slice(s, e))[1] === level : kind === "tick" || marker(t.slice(s, e))[2] === kind));
  // For each line: where it starts, how much comes off its start, and what goes there.
  const edits = chosen.map(([s, e], k) => {
    const l = t.slice(s, e);
    const [ind, len, what] = marker(l);
    if (head) return [s, what ? ind + len : headingLen(l)[0], all || level === 0 ? "" : "#".repeat(level) + " "];
    if (kind === "tick") {
      const m = /^([-*+]) \[([ xX\/])\] /.exec(l.slice(ind));
      return m ? [s, ind + 6, l.slice(0, ind) + m[1] + " [" + (m[2] === "x" || m[2] === "X" ? " " : "x") + "] "] : [s, 0, ""];
    }
    if (l === "" && chosen.length > 1) return [s, 0, ""];
    if (all) return [s, ind + len, l.slice(0, ind)];
    const p = kind === "bullet" ? "- " : kind === "number" ? k + 1 + ". " : kind === "task" ? "- [ ] " : "> ";
    return [s, ind + (what ? len : 0), l.slice(0, ind) + p];
  });
  // The cursor moves with its line.
  const map = (p) => {
    let shift = 0;
    for (const [ls, rem, ins] of edits) {
      if (p >= ls + rem) shift += ins.length - rem;
      else if (p >= ls) return ls + shift + ins.length;
    }
    return Math.max(0, p + shift);
  };
  let out = "", pos = 0;
  for (const [ls, rem, ins] of edits) (out += t.slice(pos, ls) + ins), (pos = ls + rem);
  return [out + t.slice(pos), map(a), map(b)];
}

const mdLineStart = (t, at) => (at <= 0 ? 0 : t.lastIndexOf("\n", at - 1) + 1);

// --- The slash menu ------------------------------------------------------------------------------
// The blocks "/" offers, as Rivet Notes lists them: the same names, order, marks and hints.

const MD_BLOCKS = [
  { kind: "h1", label: "Heading 1", words: "h1 title big", mark: "H1", hint: "Big section heading" },
  { kind: "h2", label: "Heading 2", words: "h2 subtitle", mark: "H2", hint: "Medium heading" },
  { kind: "h3", label: "Heading 3", words: "h3", mark: "H3", hint: "Small heading" },
  { kind: "bullet", label: "Bulleted list", words: "ul bullet unordered list", mark: "\u2022", hint: "A simple list" },
  { kind: "numbered", label: "Numbered list", words: "ol ordered number list", mark: "1.", hint: "A list with numbers" },
  { kind: "journal", label: "Journal block", words: "bullet journal outline outliner bujo log fold", mark: "\u203a", hint: "Bullets that fold, move and link" },
  { kind: "task", label: "Todo", words: "task checkbox check todo", mark: "[ ]", hint: "A box to tick" },
  { kind: "supertodo", label: "Super todo", words: "task due priority todo", mark: "[!]", hint: "A todo with a due date and priority" },
  { kind: "quote", label: "Quote", words: "blockquote cite", mark: "\u201c", hint: "Set a passage apart" },
  { kind: "code", label: "Code block", words: "code fence snippet pre", mark: "</>", hint: "Code, colored for its language" },
  { kind: "divider", label: "Divider", words: "hr rule line separator", mark: "\u2014", hint: "A line across the page" },
  { kind: "link", label: "Link to note", words: "wiki link note [[", mark: "[[", hint: "Link another note" },
  { kind: "date", label: "Today's date", words: "date today now", mark: "D", hint: "Insert today's date" },
];

// A "/" being typed at the cursor: where the "/" is and what's typed after it, or null. It opens
// at the start of a line or after a space, for a short word or two, and never in a code block.
function mdSlashTyping(body, cursor) {
  cursor = Math.min(cursor, body.length);
  const ls = mdLineStart(body, cursor);
  const before = body.slice(ls, cursor);
  const slash = before.lastIndexOf("/");
  if (slash < 0) return null;
  const q = before.slice(slash + 1);
  let bytes = 0;
  for (const ch of q) bytes += ch.codePointAt(0) < 0x80 ? 1 : ch.codePointAt(0) < 0x800 ? 2 : ch.codePointAt(0) < 0x10000 ? 3 : 4;
  if (!(slash === 0 || /[ \t]$/.test(before.slice(0, slash))) || bytes > 20 || q.startsWith(" ") || q.includes("  ") || !/^[\p{Alphabetic}\p{N} ]*$/u.test(q)) return null;
  if (body.slice(0, ls).split("\n").filter((l) => l.trimStart().startsWith("\x60\x60\x60")).length % 2 === 1) return null;
  return [ls + slash, q];
}

// The blocks matching what's typed, best first. Super todo shows only where todos are on.
function mdSlashMatches(query, superTodos) {
  const q = query.trim().toLowerCase();
  return MD_BLOCKS.filter((i) => superTodos || i.kind !== "supertodo")
    .map((i) => {
      if (!q) return [0, i];
      const l = i.label.toLowerCase();
      if (l.startsWith(q)) return [300, i];
      if (l.split(" ").some((w) => w.startsWith(q)) || i.words.split(" ").some((w) => w.startsWith(q))) return [200, i];
      return l.includes(q) ? [100, i] : null;
    })
    .filter(Boolean)
    .sort((x, y) => y[0] - x[0])
    .map((x) => x[1]);
}

// The text with the "/words" from slash to end made into the block, and where the cursor goes.
// A block that takes a whole line starts a new one when the "/" was typed after other words.
function mdSlashApply(body, slash, end, kind, tag, today) {
  const nl = body.slice(mdLineStart(body, slash), slash).trim() ? "\n" : "";
  let back = 0;
  const ins = {
    h1: () => nl + "# ",
    h2: () => nl + "## ",
    h3: () => nl + "### ",
    bullet: () => nl + "- ",
    numbered: () => nl + "1. ",
    journal: () => (nl ? "\n\n- " : "- "),
    task: () => nl + "- [ ] ",
    supertodo: () => ((back = tag.length + 2), nl + "- [ ]  #" + tag),
    quote: () => nl + "> ",
    code: () => ((back = 4), nl + "\x60\x60\x60\n\n\x60\x60\x60"),
    divider: () => nl + "---\n",
    link: () => "[[",
    date: () => today,
  }[kind]();
  return [body.slice(0, slash) + ins + body.slice(end), slash + ins.length - back];
}

// --- Blocks --------------------------------------------------------------------------------------
// What moves with a line: a list item or a todo with the lines indented under it, a whole fenced
// code block, or else the line alone.

// The first and last line, counting from 0, of the block that starts at line n.
function mdBlockAt(body, n) {
  const lines = body.split("\n");
  if (n >= lines.length) return [n, n];
  const indent = (l) => l.length - l.trimStart().length;
  const t = lines[n].trimStart();
  if (t.startsWith("\x60\x60\x60") || t.startsWith("~~~")) {
    const fence = t.slice(0, 3);
    for (let k = n + 1; k < lines.length; k++) if (lines[k].trimStart().startsWith(fence)) return [n, k];
    return [n, lines.length - 1];
  }
  if (/^[-*+] /.test(t) || /^\d+[.)] /.test(t)) {
    const me = indent(lines[n]);
    let end = n;
    while (end + 1 < lines.length && lines[end + 1].trim() && indent(lines[end + 1]) > me) end++;
    return [n, end];
  }
  return [n, n];
}

// The text with lines a to b moved to just before line gap (the number of lines puts them at the
// end), or null when that changes nothing.
function mdMoveBlock(body, a, b, gap) {
  const lines = body.split("\n");
  if (a > b || b >= lines.length || gap > lines.length || (gap >= a && gap <= b + 1)) return null;
  const block = lines.splice(a, b - a + 1);
  let g = gap > b ? gap - block.length : gap;
  // The text's last line break stays last.
  if (g === lines.length && lines[lines.length - 1] === "") g--;
  lines.splice(g, 0, ...block);
  const out = lines.join("\n");
  return out === body ? null : out;
}

// Where the block at lines a to b goes for Move Up (dir -1) or Move Down (dir 1): the gap for
// mdMoveBlock, past the whole block beside it, or null at the note's edge.
function mdMoveGap(body, a, b, dir) {
  const lines = body.split("\n");
  const indent = (l) => l.length - l.trimStart().length;
  if (dir > 0) {
    const last = lines[lines.length - 1] === "" ? lines.length - 2 : lines.length - 1;
    return b >= last ? null : mdBlockAt(body, b + 1)[1] + 1;
  }
  if (a === 0) return null;
  // The block just above may be a list item with lines under it: go above all of it.
  for (let s = a - 1; s >= 0 && lines[s].trim(); s--) if (indent(lines[s]) <= indent(lines[a]) && mdBlockAt(body, s)[1] >= a - 1) return s;
  return a - 1;
}

// --- Super todos ---------------------------------------------------------------------------------

// A line read as a todo: its indent, bullet and box, its words, #tags, due date and priority. Null
// when the line isn't one.
function mdTodo(line) {
  const m = /^(\s*)([-*+]) \[([ xX\/])\](?: (.*))?$/.exec(line);
  if (!m) return null;
  const same = (x, y) => x.replace(/[A-Z]/g, (c) => c.toLowerCase()) === y.replace(/[A-Z]/g, (c) => c.toLowerCase());
  const it = { indent: m[1], bullet: m[2], mark: m[3] === "X" ? "x" : m[3], words: [], tags: [], due: "", priority: "" };
  for (const w of (m[4] || "").split(/\s+/).filter(Boolean)) {
    let d;
    const p = w.startsWith("priority:") && { high: "high", h: "high", 1: "high", medium: "medium", med: "medium", m: "medium", 2: "medium", low: "low", l: "low", 3: "low" }[w.slice(9).replace(/[A-Z]/g, (c) => c.toLowerCase())];
    if (/^#[\p{Alphabetic}\p{N}_\/-]+$/u.test(w) && !/^#[0-9]+$/.test(w)) {
      if (!it.tags.some((x) => same(x, w.slice(1)))) it.tags.push(w.slice(1));
    } else if ((d = /^due:(\d{4})-(\d{1,2})-(\d{1,2})$/.exec(w)) && +d[2] >= 1 && +d[2] <= 12 && +d[3] >= 1 && +d[3] <= new Date(Date.UTC(+d[1], +d[2], 0)).getUTCDate()) it.due = d[1] + "-" + d[2].padStart(2, "0") + "-" + d[3].padStart(2, "0");
    else if (p) it.priority = p;
    else it.words.push(w);
  }
  return it;
}

// The line made a super todo: a todo carrying the todo tag, first among its tags. A todo keeps its
// box, words, other tags, due date and priority; any other line becomes a todo with its words.
function mdSuperTodo(line, tag) {
  const it = mdTodo(line);
  if (!it) {
    const indent = /^\s*/.exec(line)[0];
    const t = line.slice(indent.length).replace(/^[-*] /, "");
    return (indent + "- [ ] " + t.trimEnd() + " #" + tag).replace("[ ]  #", "[ ] #");
  }
  const lower = (x) => x.replace(/[A-Z]/g, (c) => c.toLowerCase());
  if (!it.tags.some((x) => lower(x) === lower(tag))) it.tags.unshift(tag);
  return it.indent + it.bullet + " [" + it.mark + "] " + it.words.join(" ") + it.tags.map((x) => " #" + x).join("") + (it.due ? " due:" + it.due : "") + (it.priority ? " priority:" + it.priority : "");
}
