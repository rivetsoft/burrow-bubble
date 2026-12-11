"use strict";
// The note editor: the note's Markdown, styled as it's typed on one surface, as Rivet Notes does
// on a computer. The file is the source of truth and its text stays exactly as typed: each line
// is a block holding that line's text, with its Markdown marks wrapped so they fold away while
// the cursor is elsewhere and show on the line being edited. The front matter shows above as
// properties. Changes save a moment after typing stops, on the version they were made on, so the
// server merges them with what other devices changed.

const ED = { key: "", fm: "", lines: [], eol: "\n", root: null, hist: [], fut: [], snapAt: 0, snapKind: "", base: 0, dirty: false, sent: null, saving: false, again: false, timer: 0, state: "synced", pop: null, sel: null, focused: false };
const ED_SAVE_AFTER = 900;
const edHost = document.getElementById("app");

// --- The text ----------------------------------------------------------------------------------

const edBody = () => ED.lines.join(ED.eol);
const edText = () => ED.fm + edBody();
const edName = (path) => path.split("/").pop().replace(/\.md$/i, "");

// Front matter: the YAML block at the very top, kept as it's written.
function edSplit(text) {
  const m = /^---[ \t]*\r?\n(?:[\s\S]*?\r?\n)?---[ \t]*(?:\r?\n|$)/.exec(text);
  return m ? [m[0], text.slice(m[0].length)] : ["", text];
}

// The editor's text for a note, unless what's here has changes not saved yet.
function edLoad(n, force) {
  const key = n.vault + "/" + n.path;
  if (n.text == null || (ED.key === key && !force && (ED.dirty || ED.saving))) return;
  const [fm, body] = edSplit(n.text);
  const same = ED.key === key;
  ED.key = key;
  ED.fm = fm;
  ED.eol = /\r\n/.test(body) && !/[^\r]\n/.test(body.replace(/^\n/, "x")) ? "\r\n" : "\n";
  ED.lines = body.split(ED.eol);
  ED.base = n.version;
  ED.dirty = false;
  if (!same) Object.assign(ED, { hist: [], fut: [], state: "synced", sel: null });
}

// --- Drawing a line --------------------------------------------------------------------------

// Which lines open, close or sit inside a fenced code block.
function edFences() {
  const out = [];
  let open = null;
  ED.lines.forEach((l, i) => {
    const t = l.trimStart();
    if (open == null && /^(\x60\x60\x60|~~~)/.test(t)) (open = t.slice(0, 3)), out.push("open");
    else if (open != null && t.startsWith(open)) (open = null), out.push("close");
    else out.push(open != null ? "in" : "");
  });
  return out;
}

// The address of a picture when the line is only ![alt](address).
function edPicture(line) {
  const m = /^\s*!\[[^\]]*\]\(([^)\s]+)\)\s*$/.exec(line);
  return m ? m[1] : null;
}

// A link's target in the vault, from the note's folder: "../Attachments/a%20b.png" from
// "Projects" is "Attachments/a b.png". Null for anything outside the vault or on the web.
function edResolve(from, rel) {
  if (/^[a-z][a-z0-9+.-]*:/i.test(rel) || rel.startsWith("/")) return null;
  let r;
  try {
    r = decodeURIComponent(rel.split("#")[0]);
  } catch (e) {
    r = rel;
  }
  const parts = from ? from.split("/") : [];
  for (const p of r.split("/")) {
    if (p === "..") {
      if (!parts.length) return null;
      parts.pop();
    } else if (p && p !== ".") parts.push(p);
  }
  return parts.join("/");
}

const edDir = () => {
  const p = S.note ? S.note.path : "";
  return p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "";
};

// Bold, italics, strikethrough, code, links and #tags inside one line, as classes for each of its
// characters; marks get "mk" so they fold away off the edited line.
function edInline(t, from, cls, data) {
  const to = t.length;
  if (from >= to) return;
  const used = new Array(to).fill(false);
  const add = (a, b, c) => {
    for (let k = a; k < b; k++) cls[k] += " " + c;
  };
  const mark = (a, b) => {
    for (let k = a; k < b; k++) (used[k] = true), (cls[k] += " mk");
  };
  let p = from;
  while (p < to) {
    if (t[p] === "\x60") {
      const q = t.indexOf("\x60", p + 1);
      if (q > p + 1) {
        mark(p, p + 1);
        mark(q, q + 1);
        add(p + 1, q, "ecode");
        for (let k = p + 1; k < q; k++) used[k] = true;
        p = q + 1;
        continue;
      }
    }
    p++;
  }
  p = from;
  while (p < to) {
    if (used[p]) {
      p++;
      continue;
    }
    if (t.startsWith("[[", p)) {
      const q = t.indexOf("]]", p + 2);
      if (q > p + 2) {
        mark(p, p + 2);
        mark(q, q + 2);
        const inner = t.slice(p + 2, q);
        const shown = inner.indexOf("|");
        if (shown >= 0) mark(p + 2, p + 3 + shown);
        add(p + 2, q, "wiki");
        for (let k = p; k < q + 2; k++) data[k] = "w" + inner.split(/[|#]/)[0].trim();
        p = q + 2;
        continue;
      }
    }
    const img = t[p] === "!" && t[p + 1] === "[";
    const open = img ? p + 1 : p;
    if (t[open] === "[") {
      const mid = t.indexOf("](", open + 1);
      const close = mid > 0 ? t.indexOf(")", mid + 2) : -1;
      if (mid > 0 && close > 0 && !t.slice(open + 1, mid).includes("]")) {
        mark(p, open + 1);
        mark(mid, close + 1);
        add(open + 1, mid, "elink");
        const url = t.slice(mid + 2, close);
        for (let k = p; k <= close; k++) data[k] = "u" + url;
        p = close + 1;
        continue;
      }
    }
    if ((t.startsWith("https://", p) || t.startsWith("http://", p)) && (p === from || !/[A-Za-z0-9]/.test(t[p - 1]))) {
      let e = p;
      while (e < to && !/\s/.test(t[e])) e++;
      add(p, e, "elink");
      for (let k = p; k < e; k++) (used[k] = true), (data[k] = "u" + t.slice(p, e));
      p = e;
      continue;
    }
    p++;
  }
  const pairs = (m, c) => {
    const n = m.length;
    let p = from;
    while (p + n <= to) {
      const free = (a) => {
        for (let k = a; k < a + n; k++) if (used[k]) return false;
        return true;
      };
      if (t.startsWith(m, p) && free(p) && p + n < to && !/\s/.test(t[p + n]) && !(m[0] === "_" && p > from && /[A-Za-z0-9]/.test(t[p - 1]))) {
        let q = p + n + 1, found = -1;
        while (q + n <= to) {
          if (t.startsWith(m, q) && free(q) && !/\s/.test(t[q - 1]) && (n > 1 || t[q + 1] !== m[0]) && !(m[0] === "_" && q + n < to && /[A-Za-z0-9]/.test(t[q + n]))) {
            found = q;
            break;
          }
          q++;
        }
        if (found >= 0) {
          add(p + n, found, c);
          mark(p, p + n);
          mark(found, found + n);
          p = found + n;
          continue;
        }
      }
      p++;
    }
  };
  pairs("**", "b");
  pairs("__", "b");
  pairs("~~", "s");
  pairs("*", "it");
  pairs("_", "it");
  for (let p = from; p < to; p++) {
    if (t[p] === "#" && !used[p] && (p === from || /[\s(]/.test(t[p - 1]))) {
      let e = p + 1;
      while (e < to && /[\p{L}\p{N}_\/-]/u.test(t[e])) e++;
      if (e > p + 1 && !/^\d+$/.test(t.slice(p + 1, e))) {
        add(p, e, "tag");
        p = e - 1;
      }
    }
  }
}

// One line as the editor draws it: its classes and its text, in spans that keep every character.
function edLineHtml(t, fence) {
  const cls = new Array(t.length).fill("");
  const data = new Array(t.length).fill("");
  let line = "el";
  let pic = null;
  if (fence === "open" || fence === "close") {
    line += " fence";
    for (let k = 0; k < t.length; k++) cls[k] = "mk";
  } else if (fence === "in") line += " codeblk";
  else if ((pic = edPicture(t))) {
    line += " pic";
    for (let k = 0; k < t.length; k++) cls[k] = "mk";
  } else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(t)) {
    line += " hr";
    for (let k = 0; k < t.length; k++) cls[k] = "mk";
  } else {
    const ind = /^[ \t]*/.exec(t)[0].length;
    const r = t.slice(ind);
    let m, rest = ind;
    if ((m = /^(#{1,6}) /.exec(r))) {
      line += " h" + m[1].length;
      for (let k = ind; k < ind + m[0].length; k++) cls[k] = "mk";
      rest = ind + m[0].length;
    } else if ((m = /^> ?/.exec(r))) {
      line += " q";
      for (let k = ind; k < ind + m[0].length; k++) cls[k] = "mk";
      rest = ind + m[0].length;
    } else if ((m = /^[-*+] \[([ xX\/])\](?= |$)/.exec(r))) {
      const done = m[1] === "x" || m[1] === "X";
      cls[ind] = cls[ind + 1] = "mk";
      for (let k = ind + 2; k < ind + 5; k++) cls[k] = "box" + (done ? " x" : m[1] === "/" ? " half" : "");
      if (t[ind + 5] === " ") cls[ind + 5] = "mk";
      rest = Math.min(t.length, ind + 6);
      if (done) for (let k = rest; k < t.length; k++) cls[k] = "done";
      line += " task";
    } else if ((m = /^[-*+] /.exec(r))) {
      cls[ind] = "bul";
      cls[ind + 1] = "mk";
      rest = ind + 2;
      line += " li";
    } else if ((m = /^\d+[.)] /.exec(r))) {
      for (let k = ind; k < ind + m[0].length - 1; k++) cls[k] = "num";
      rest = ind + m[0].length;
      line += " li";
    }
    edInline(t, rest, cls, data);
  }
  let h = "";
  for (let a = 0; a < t.length; ) {
    let b = a + 1;
    while (b < t.length && cls[b] === cls[a] && data[b] === data[a]) b++;
    const c = cls[a].trim(), d = data[a];
    const text = esc(t.slice(a, b));
    h += c || d ? "<span" + (c ? ' class="' + c + '"' : "") + (d ? (d[0] === "w" ? ' data-w="' : ' data-u="') + esc(d.slice(1)) + '"' : "") + ">" + text + "</span>" : text;
    a = b;
  }
  if (!t.length) h = "<br>";
  if (pic) {
    const path = edResolve(edDir(), pic);
    if (path != null && S.note) h += '<img class="pic" contenteditable="false" draggable="false" alt="" src="' + esc(fileUrl(S.note.vault, path)) + '">';
  }
  return '<div class="' + line + '">' + h + "</div>";
}

function edPaint() {
  if (!ED.root) return;
  const f = edFences();
  ED.root.innerHTML = ED.lines.map((l, i) => edLineHtml(l, f[i])).join("");
  edActive();
}

function edPaintLine(i) {
  const f = edFences();
  const el = ED.root.children[i];
  if (!el || f[i] !== (el.classList.contains("fence") ? (f[i] === "close" ? "close" : "open") : el.classList.contains("codeblk") ? "in" : "") || /\x60\x60\x60|~~~/.test(ED.lines[i])) return edPaint();
  const tmp = document.createElement("div");
  tmp.innerHTML = edLineHtml(ED.lines[i], f[i]);
  el.replaceWith(tmp.firstChild);
  edActive();
}

// The lines the cursor or selection is on show their marks.
function edActive() {
  if (!ED.root) return;
  const s = ED.focused ? edGetSel() : null;
  const kids = ED.root.children;
  for (let i = 0; i < kids.length; i++) kids[i].classList.toggle("on", Boolean(s && i >= s.l1 && i <= s.l2));
}

// --- The cursor --------------------------------------------------------------------------------

function edLineEl(node) {
  while (node && node !== ED.root) {
    if (node.parentNode === ED.root) return node;
    node = node.parentNode;
  }
  return null;
}

function edPos(node, off) {
  const kids = ED.root.children;
  if (node === ED.root) {
    if (off >= kids.length) return { l: kids.length - 1, o: ED.lines[kids.length - 1].length };
    return { l: off, o: 0 };
  }
  const el = edLineEl(node);
  const l = Array.prototype.indexOf.call(kids, el);
  if (l < 0) return null;
  const r = document.createRange();
  r.selectNodeContents(el);
  try {
    r.setEnd(node, off);
  } catch (e) {
    return { l, o: 0 };
  }
  return { l, o: Math.min(r.toString().length, (ED.lines[l] || "").length) };
}

function edGetSel() {
  const s = getSelection();
  if (!ED.root || !s.rangeCount || !ED.root.contains(s.anchorNode)) return null;
  const a = edPos(s.anchorNode, s.anchorOffset), b = edPos(s.focusNode, s.focusOffset);
  if (!a || !b) return null;
  const fwd = a.l < b.l || (a.l === b.l && a.o <= b.o);
  const [x, y] = fwd ? [a, b] : [b, a];
  return { l1: x.l, o1: x.o, l2: y.l, o2: y.o, collapsed: x.l === y.l && x.o === y.o };
}

function edPoint(l, o) {
  const el = ED.root.children[Math.max(0, Math.min(l, ED.root.children.length - 1))];
  const w = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
  let n, acc = 0, last = null;
  while ((n = w.nextNode())) {
    const len = n.data.length;
    if (o <= acc + len) {
      // At the edge of a folded mark, the cursor goes after it, beside the text that shows.
      if (o === acc + len && n.parentNode.classList && n.parentNode.classList.contains("mk")) {
        acc += len;
        last = n;
        continue;
      }
      return [n, o - acc];
    }
    acc += len;
    last = n;
  }
  return last ? [last, last.data.length] : [el, 0];
}

function edSetSel(l1, o1, l2, o2) {
  if (!ED.root || !ED.root.children.length) return;
  const a = edPoint(l1, o1), b = l2 == null ? a : edPoint(l2, o2);
  getSelection().setBaseAndExtent(a[0], a[1], b[0], b[1]);
  ED.sel = { l1, o1, l2: l2 == null ? l1 : l2, o2: o2 == null ? o1 : o2 };
}

const edAbs = (l, o) => ED.lines.slice(0, l).reduce((n, x) => n + x.length + 1, 0) + o;
function edAt(abs) {
  let l = 0;
  while (l < ED.lines.length - 1 && abs > ED.lines[l].length) (abs -= ED.lines[l].length + 1), l++;
  return { l, o: Math.min(abs, ED.lines[l].length) };
}

// --- Changes -----------------------------------------------------------------------------------

// Keeps what the note was before a change, for Undo. Typing in a run is one step.
function edSnap(kind) {
  const now = Date.now();
  if (kind === "type" && ED.snapKind === "type" && now - ED.snapAt < 1200) return (ED.snapAt = now);
  const s = edGetSel() || ED.sel || { l1: 0, o1: 0 };
  ED.hist.push({ fm: ED.fm, body: edBody(), at: edAbs(s.l1, s.o1) });
  if (ED.hist.length > 200) ED.hist.shift();
  ED.fut = [];
  ED.snapAt = now;
  ED.snapKind = kind;
}

function edUndo(redo) {
  const from = redo ? ED.fut : ED.hist, to = redo ? ED.hist : ED.fut;
  const s = from.pop();
  if (!s) return;
  const cur = edGetSel() || { l1: 0, o1: 0 };
  to.push({ fm: ED.fm, body: edBody(), at: edAbs(cur.l1, cur.o1) });
  ED.fm = s.fm;
  ED.lines = s.body.split(ED.eol);
  ED.snapKind = "";
  edPaint();
  edProps();
  const p = edAt(s.at);
  edSetSel(p.l, p.o);
  edChanged();
}

// Replaces from (l1, o1) to (l2, o2) with text, and puts the cursor after it.
function edReplace(l1, o1, l2, o2, ins, kind) {
  edSnap(kind || "edit");
  const before = ED.lines[l1].slice(0, o1), after = ED.lines[l2].slice(o2);
  const parts = (before + ins + after).split("\n");
  ED.lines.splice(l1, l2 - l1 + 1, ...parts);
  const insParts = ins.split("\n");
  const l = l1 + insParts.length - 1;
  const o = (insParts.length === 1 ? o1 : 0) + insParts[insParts.length - 1].length;
  edPaint();
  edSetSel(l, o);
  edActive();
  edChanged();
}

// The text the browser changed in place (typing on one line, a word the keyboard put in): read
// back into the lines.
function edRead(paint) {
  if (!ED.root) return;
  const out = [];
  for (const n of ED.root.childNodes) {
    if (n.nodeType === 3) out.push(n.data);
    else if (n.nodeName === "DIV") {
      const inner = [...n.childNodes].filter((c) => c.nodeName === "DIV");
      if (inner.length) out.push(...n.innerText.replace(/\n$/, "").split("\n"));
      else out.push(n.textContent);
    } else if (n.nodeName === "BR") out.push("");
  }
  if (!out.length) out.push("");
  const changed = out.length !== ED.lines.length || out.some((l, i) => l !== ED.lines[i]);
  if (!changed) return;
  const one = out.length === ED.lines.length ? out.findIndex((l, i) => l !== ED.lines[i]) : -1;
  const only = one >= 0 && out.every((l, i) => i === one || l === ED.lines[i]);
  ED.lines = out;
  // Read after the lines, as a cursor is never past the end of its line.
  const s = edGetSel();
  edChanged();
  if (!paint) return;
  // The browser's own change already draws as the line would: left alone, so the cursor stays
  // where the browser put it (after a space at the end of a line, it can't be put back there).
  if (only) {
    const el = ED.root.children[one];
    const tmp = document.createElement("div");
    tmp.innerHTML = edLineHtml(ED.lines[one], edFences()[one]);
    const fresh = tmp.firstChild;
    if (el && fresh.innerHTML === el.innerHTML && fresh.className === el.className.replace(/ on$/, "")) return edActive();
  }
  if (only) edPaintLine(one);
  else edPaint();
  if (s) edSetSel(s.l1, s.o1, s.l2, s.o2);
  edActive();
}

// Enter: a new line, carrying on a list, a task or a quote; on an empty item, the item ends.
function edEnter() {
  const s = edGetSel();
  if (!s) return;
  if (!s.collapsed) edReplace(s.l1, s.o1, s.l2, s.o2, "", "edit");
  const { l1: l, o1: o } = s.collapsed ? s : edGetSel();
  const raw = ED.lines[l];
  if (edFences()[l] === "in") return edReplace(l, o, l, o, "\n" + /^[ \t]*/.exec(raw)[0]);
  const m = /^([ \t]*)([-*+] \[[ xX\/]\] |[-*+] |(\d+)([.)]) |> ?)/.exec(raw);
  if (!m || o < m[0].length) return edReplace(l, o, l, o, "\n");
  if (!raw.slice(m[0].length).trim() && o === raw.length) return edReplace(l, 0, l, raw.length, "");
  const next = m[3] ? String(+m[3] + 1) + m[4] + " " : /\[/.test(m[2]) ? m[2][0] + " [ ] " : m[2];
  edReplace(l, o, l, o, "\n" + m[1] + next);
}

// Tab and Shift+Tab: in and out a step, for each line of a list (or the lines picked); a tab
// where the cursor is on other lines, as on a computer.
function edIndent(out) {
  const s = edGetSel();
  if (!s) return;
  const list = (l) => /^[ \t]*([-*+] |\d+[.)] )/.test(ED.lines[l]);
  if (!out && s.collapsed && !list(s.l1)) return edReplace(s.l1, s.o1, s.l1, s.o1, "\t");
  edSnap("edit");
  const shift = [];
  for (let l = s.l1; l <= s.l2; l++) {
    const t = ED.lines[l];
    if (!out) (ED.lines[l] = "\t" + t), shift.push(1);
    else {
      const n = t.startsWith("\t") ? 1 : /^ {0,4}/.exec(t)[0].length;
      ED.lines[l] = t.slice(n);
      shift.push(-n);
    }
  }
  edPaint();
  edSetSel(s.l1, Math.max(0, s.o1 + shift[0]), s.l2, Math.max(0, s.o2 + shift[shift.length - 1]));
  edActive();
  edChanged();
}

// Formatting, as Rivet Notes' Format menu does it, on the selection or the word at the cursor.
function edFormat(kind) {
  const s = edGetSel() || ED.sel;
  if (!s) return;
  edSnap("edit");
  const [text, a, b] = mdFormat(edBody().replace(/\r\n/g, "\n"), edAbs(s.l1, s.o1), edAbs(s.l2, s.o2), kind);
  ED.lines = text.split("\n");
  edPaint();
  const x = edAt(a), y = edAt(b);
  edSetSel(x.l, x.o, y.l, y.o);
  edActive();
  edChanged();
}

// Ticks a task, or unticks it.
function edTick(l) {
  const m = /^(\s*[-*+] \[)([ xX\/])(\].*)$/.exec(ED.lines[l] || "");
  if (!m || readOnly(S.note.vault)) return;
  edSnap("edit");
  ED.lines[l] = m[1] + (m[2] === "x" || m[2] === "X" ? " " : "x") + m[3];
  edPaintLine(l);
  edChanged();
  edSave();
}

// --- Saving ------------------------------------------------------------------------------------

function edChanged() {
  ED.dirty = true;
  if (S.note) S.note.text = edText();
  edStatus();
  clearTimeout(ED.timer);
  ED.timer = setTimeout(edSave, ED_SAVE_AFTER);
  edSuggest();
}

// Sends the note on the version it was edited on. The server merges it with a change made on
// another device since; when both changed the same lines, this text is kept beside the note as a
// conflict copy and the note shows the server's text.
async function edSave() {
  clearTimeout(ED.timer);
  const n = S.note;
  if (!n || !ED.dirty || n.vault + "/" + n.path !== ED.key) return;
  if (ED.saving) return (ED.again = true);
  const { vault, path } = n;
  const key = ED.key, text = edText(), base = ED.base;
  ED.saving = true;
  ED.sent = text;
  edStatus();
  try {
    const res = await noteFetch("PUT", fileUrl(vault, path, base), text);
    const data = await res.json().catch(() => ({}));
    if (ED.key !== key) return;
    if (res.status === 409) {
      await edKeepCopy(vault, path, text);
      ED.dirty = false;
      ED.saving = false;
      await edReload(true);
      loadNotes().then(draw, () => {});
    } else if (!res.ok) {
      ED.state = "problem";
      toast(data.error || "The server couldn't save it (" + res.status + ").");
    } else {
      ED.state = "synced";
      if (ED.sent === edText()) ED.dirty = false;
      S.notesWaiting = S.notesWaiting.filter((w) => !(w.vault === vault && w.path === path));
      remember(NOTES_WAITING, S.notesWaiting.length ? S.notesWaiting : null);
      if (data.merged) {
        // Another device's change is in it now: read it, unless more was typed meanwhile, which
        // goes on the same version so the server merges it in too.
        if (!ED.dirty) {
          ED.saving = false;
          await edReload(true);
        }
      } else ED.base = data.version;
      S.notes.texts[key] = { version: ED.base, text: ED.sent };
      notesKept();
    }
  } catch (e) {
    if (e.status !== 0) {
      ED.state = "problem";
      toast(e.message || "The server couldn't save it.");
    } else {
      // Kept here and sent when Burrow Bubble answers, as a computer does.
      ED.state = "waiting";
      S.notesWaiting = S.notesWaiting.filter((w) => !(w.vault === vault && w.path === path)).concat([{ vault, path, base, text }]);
      remember(NOTES_WAITING, S.notesWaiting);
      ED.timer = setTimeout(edSave, 5000);
    }
  } finally {
    ED.saving = false;
    edStatus();
    if (ED.again) {
      ED.again = false;
      if (ED.dirty) edSave();
    }
  }
}

// This device's text, saved beside the note as Rivet Notes names a conflict copy.
async function edKeepCopy(vault, path, text) {
  const d = new Date();
  const stamp = d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-" + String(d.getDate()).padStart(2, "0");
  const dot = path.lastIndexOf(".");
  const stem = dot > path.lastIndexOf("/") ? path.slice(0, dot) : path;
  const ext = dot > path.lastIndexOf("/") ? path.slice(dot) : "";
  const who = ((S.me && S.me.device && S.me.device.name) || "Phone").replace(/[\/\\]/g, "-");
  for (let k = 1; k < 20; k++) {
    const copy = stem + " (conflict, " + who + ", " + stamp + (k > 1 ? " " + k : "") + ")" + ext;
    const res = await noteFetch("PUT", fileUrl(vault, copy, 0), text);
    if (res.ok) return copy;
    if (res.status !== 409) throw new Failed(res.status, ((await res.json().catch(() => ({}))).error) || "The server couldn't save it (" + res.status + ").");
  }
  return "";
}

// Reads the note again from the server and shows it in place. What's typed and not sent yet is
// never replaced: it goes up on the version it was typed on, and the server merges the two.
async function edReload(force) {
  const n = S.note;
  if (!n || (!force && (ED.dirty || ED.saving))) return;
  const path = n.path;
  const res = await noteFetch("GET", fileUrl(n.vault, path));
  if (!res.ok) return;
  const text = await res.text();
  const version = +res.headers.get("x-rivet-version") || 0;
  if (S.note !== n || n.path !== path || (!force && (ED.dirty || ED.saving))) return;
  Object.assign(n, { text, version });
  S.notes.texts[n.vault + "/" + n.path] = { version, text };
  notesKept();
  edTake(n);
  edStatus();
}

// Which line of the new text each line of the old one is, or -1 for a line that changed or went:
// the lines the two have in common, in order. Past a size where finding them all would hold up
// the page, only the lines that start and end both.
function edSame(old, now) {
  const to = new Array(old.length).fill(-1);
  let a = 0, z = 0;
  while (a < old.length && a < now.length && old[a] === now[a]) (to[a] = a), a++;
  while (z < old.length - a && z < now.length - a && old[old.length - 1 - z] === now[now.length - 1 - z]) (to[old.length - 1 - z] = now.length - 1 - z), z++;
  const n = old.length - a - z, m = now.length - a - z;
  if (!n || !m || n * m > 4000000) return to;
  // The longest run of lines in common, counted from the end so it reads off from the start.
  const w = m + 1, t = new Uint32Array((n + 1) * w);
  for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) t[i * w + j] = old[a + i] === now[a + j] ? t[(i + 1) * w + j + 1] + 1 : Math.max(t[(i + 1) * w + j], t[i * w + j + 1]);
  for (let i = 0, j = 0; i < n && j < m; ) {
    if (old[a + i] === now[a + j]) (to[a + i] = a + j), i++, j++;
    else if (t[(i + 1) * w + j] >= t[i * w + j + 1]) i++;
    else j++;
  }
  return to;
}

// Shows the note's new text without drawing the note again: only the lines that changed are
// replaced, so the rest (a picture among them) stays as it is, the cursor stays in its line, moved
// with it when lines came or went above, and the line at the top of the page stays where it was.
function edTake(n) {
  const old = ED.lines, fm = ED.fm, was = edFences();
  const s = ED.root && ED.focused ? edGetSel() : null;
  edLoad(n, true);
  if (!ED.root) return;
  const now = ED.lines, kids = ED.root.children;
  if (kids.length !== old.length) edPaint();
  else {
    const to = edSame(old, now);
    const page = document.getElementById("note");
    const top = page ? page.getBoundingClientRect().top : 0;
    const f = edFences(), els = Array.from(kids);
    // A code block opened or closed above a line changes how it reads, so it's drawn again too.
    const stays = (i) => to[i] >= 0 && f[to[i]] === was[i];
    // The first line in view that stays, to hold the page by.
    let hold = null;
    for (let i = 0; page && i < old.length && !hold; i++) if (stays(i) && els[i].getBoundingClientRect().bottom > top) hold = { el: els[i], y: els[i].getBoundingClientRect().top };
    const keep = new Array(now.length).fill(null);
    els.forEach((el, i) => (stays(i) ? (keep[to[i]] = el) : el.remove()));
    let next = ED.root.firstChild;
    for (let j = 0; j < now.length; j++) {
      if (keep[j]) next = keep[j].nextSibling;
      else {
        const tmp = document.createElement("div");
        tmp.innerHTML = edLineHtml(now[j], f[j]);
        ED.root.insertBefore(tmp.firstChild, next);
      }
    }
    if (hold) page.scrollTop += hold.el.getBoundingClientRect().top - hold.y;
    if (s) {
      // A line that's gone leaves the cursor where the line was.
      const at = (l, o) => {
        let j = to[l];
        for (let i = l - 1; j < 0 && i >= 0; i--) if (to[i] >= 0) j = to[i] + 1;
        j = Math.min(Math.max(j, 0), now.length - 1);
        return [j, Math.min(o, now[j].length)];
      };
      edSetSel(...at(s.l1, s.o1), ...at(s.l2, s.o2));
    }
    edActive();
  }
  if (ED.fm !== fm) edProps();
  edHead();
}

// The open note's title and folder in its header, and the banner over it when it has a conflict
// copy, set in place as they change on another device.
function edHead() {
  const n = S.note, h = document.getElementById("ed-title");
  if (!n || !h) return;
  h.firstChild.textContent = noteTitle(n);
  h.lastChild.textContent = edFolder(n);
  if (ED.root) ED.root.setAttribute("aria-label", noteTitle(n));
  const has = h.closest(".pane, #app").querySelector(".cf-banner"), banner = cfBanner(n);
  if (has && !banner) has.remove();
  else if (has) has.outerHTML = banner;
  else if (banner) (document.getElementById("ed-bar") && document.getElementById("ed-bar").classList.contains("inline") ? document.getElementById("ed-bar") : document.getElementById("note")).insertAdjacentHTML("beforebegin", banner);
}

// Before leaving the note: send what's waiting now.
function edFlush() {
  if (ED.dirty && !ED.saving) edSave();
}

// The note's state in its header, in the words every Rivet app uses for syncing.
function edStatus() {
  const el = document.getElementById("ed-state");
  if (!el || !S.note) return;
  const ro = readOnly(S.note.vault);
  const waiting = S.notesWaiting.filter((w) => w.vault === S.note.vault && w.path === S.note.path).length;
  const st = ro ? "read" : ED.saving || (ED.dirty && ED.state !== "waiting" && ED.state !== "problem") ? "syncing" : waiting || ED.state === "waiting" ? (S.online ? "waiting" : "offline") : ED.state === "problem" ? "problem" : "synced";
  el.dataset.state = st;
  el.textContent = { read: "To read", syncing: "Syncing…", waiting: "1 change waiting to send", offline: "Can't reach Burrow Bubble", problem: "Couldn't sync", synced: "Synced" }[st];
}

// --- Properties -------------------------------------------------------------------------------

// The front matter's properties, each with the lines it takes: tags as a list, a plain value as
// text, and anything nested as it's written.
function edPropsOf() {
  const lines = ED.fm.replace(/\r/g, "").split("\n");
  const out = [];
  for (let i = 1; i < lines.length - 1; i++) {
    const m = /^([A-Za-z0-9_][^:]*):[ \t]*(.*)$/.exec(lines[i]);
    if (!m) continue;
    let end = i;
    while (end + 1 < lines.length - 1 && /^(\s+\S|\s*-\s)/.test(lines[end + 1]) && !/^[A-Za-z0-9_][^:]*:/.test(lines[end + 1])) end++;
    const key = m[1].trim(), v = m[2].trim();
    const items = end > i ? lines.slice(i + 1, end + 1).map((l) => /^\s*-\s*(.*)$/.exec(l)).filter(Boolean).map((x) => x[1]) : null;
    const list = v.startsWith("[") && v.endsWith("]") ? v.slice(1, -1).split(",").map((x) => x.trim()).filter(Boolean) : items && items.length === end - i ? items : null;
    const unq = (x) => x.replace(/^["']|["']$/g, "");
    const tags = /^tags?$/i.test(key);
    out.push({ key, from: i, to: end, list: list ? list.map(unq) : tags && v && !v.includes(":") ? v.split(/[,\s]+/).filter(Boolean) : null, block: Boolean(items && items.length), value: unq(v), raw: end > i && !list, tags });
  }
  return out;
}

function edSetProp(p, list, value) {
  edSnap("edit");
  const lines = ED.fm.split("\n");
  const cr = /\r$/.test(lines[0]) ? "\r" : "";
  const quote = (x) => (/^[\w./ -]*$/.test(x) && !/^(true|false|yes|no|null|\d)/i.test(x) && x.trim() === x ? x : JSON.stringify(x));
  let put;
  if (list) put = p.block && list.length ? [p.key + ":" + cr].concat(list.map((x) => "  - " + quote(x) + cr)) : [p.key + ": [" + list.map(quote).join(", ") + "]" + cr];
  else put = [p.key + ": " + (value === "" ? "" : quote(value)) + cr];
  lines.splice(p.from, p.to - p.from + 1, ...put);
  ED.fm = lines.join("\n");
  edChanged();
  edProps();
}

// The vault's tags, most used first.
function edVaultTags() {
  const count = {};
  for (const n of S.notes.lists[S.note.vault] || []) for (const t of n.tags || []) count[t] = (count[t] || 0) + 1;
  return Object.keys(count).sort((a, b) => count[b] - count[a] || a.localeCompare(b));
}

function edProps() {
  const box = document.getElementById("ed-props");
  if (!box || !S.note) return;
  const ro = readOnly(S.note.vault);
  const props = edPropsOf().filter((p) => !/^(title|created)$/i.test(p.key));
  box.hidden = !props.length;
  box.replaceChildren();
  for (const p of props) {
    const val = document.createElement("div");
    val.className = "pv";
    if (p.tags && p.list) {
      for (const t of p.list) {
        const chip = document.createElement("span");
        chip.className = "chip tagc";
        chip.textContent = "#" + t.replace(/^#/, "");
        if (!ro) {
          const x = document.createElement("button");
          x.type = "button";
          x.setAttribute("aria-label", "Remove #" + t);
          x.innerHTML = I("close", "sm");
          x.onclick = () => edSetProp(p, p.list.filter((y) => y !== t));
          chip.append(x);
        }
        val.append(chip);
      }
      if (!ro) {
        const add = document.createElement("input");
        add.className = "tagin";
        add.placeholder = "Add a tag";
        add.setAttribute("aria-label", "Add a tag");
        add.autocomplete = "off";
        add.setAttribute("autocapitalize", "off");
        const commit = (t) => {
          t = t.trim().replace(/^#/, "").replace(/[\s,]+/g, "-");
          if (t && !p.list.includes(t)) edSetProp(p, p.list.concat([t]));
          else add.value = "";
          setTimeout(() => {
            const again = document.querySelector("#ed-props .tagin");
            if (again) again.focus();
          });
        };
        add.onkeydown = (e) => {
          if (ED.pop && ED.pop.input === add && edPopKey(e)) return;
          if (e.key === "Enter" || e.key === "," || e.key === " ") {
            e.preventDefault();
            commit(add.value);
          } else if (e.key === "Backspace" && !add.value && p.list.length) edSetProp(p, p.list.slice(0, -1));
        };
        add.oninput = () => {
          const q = add.value.replace(/^#/, "").toLowerCase();
          const got = q ? edVaultTags().filter((t) => t.toLowerCase().includes(q) && !p.list.includes(t)).slice(0, 8) : [];
          edPopShow(add, got.map((t) => ({ label: "#" + t, pick: () => commit(t) })), add.getBoundingClientRect());
        };
        add.onblur = () => setTimeout(() => edPopHide(add), 150);
        val.append(add);
      }
    } else if (p.raw) {
      const pre = document.createElement("span");
      pre.className = "muted";
      pre.textContent = "As written in the file";
      val.append(pre);
    } else {
      const inp = document.createElement("input");
      inp.className = "pin";
      inp.value = p.value;
      inp.readOnly = ro;
      inp.setAttribute("aria-label", p.key);
      inp.onchange = () => edSetProp(p, null, inp.value);
      val.append(inp);
    }
    const k = document.createElement("div");
    k.className = "pk";
    k.textContent = p.key;
    box.append(k, val);
  }
}

// --- Suggestions: [[notes]] and #tags as they're typed ---------------------------------------

// The list under the cursor: suggestions, or the slash menu's blocks (opts.blocks), which shows
// each block's mark, name and hint as Rivet Notes does and sits on the keyboard with touch.
// opts.hide runs when Esc hides it; opts.stick keeps it open while the cursor stays there.
function edPopShow(input, items, rect, opts = {}) {
  // The list is drawn again whenever the browser says the cursor moved, which can come a moment
  // after a key. The same list drawn again keeps the row that was picked.
  const names = (list) => list.map((it) => it.label).join("\n");
  const was = ED.pop && ED.pop.input === input && ED.pop.at ? { at: ED.pop.at, names: names(ED.pop.items) } : null;
  edPopHide();
  if (!items.length) return;
  const el = document.createElement("div");
  el.className = "edpop" + (opts.blocks ? " blocks" : "");
  const cap = (words) => {
    const c = document.createElement("div");
    c.className = "edpop-cap";
    c.textContent = words;
    el.append(c);
  };
  if (opts.blocks) cap("Blocks");
  const list = document.createElement("div");
  list.className = "edpop-list";
  list.setAttribute("role", "listbox");
  if (opts.blocks) list.setAttribute("aria-label", "Blocks");
  el.append(list);
  items.forEach((it, i) => {
    const b = document.createElement("button");
    b.type = "button";
    b.setAttribute("role", "option");
    b.setAttribute("aria-selected", String(i === 0));
    if (it.mark != null) {
      for (const [cls, words] of [["btile", it.mark], ["bname", it.label], ["bhint", it.hint]]) {
        const s = document.createElement("span");
        s.className = cls;
        s.textContent = words;
        b.append(s);
      }
      b.addEventListener("pointermove", () => ED.pop && ED.pop.at !== i && edPopPick(i));
    } else b.textContent = it.label;
    if (it.sub) {
      const s = document.createElement("span");
      s.className = "sub";
      s.textContent = it.sub;
      b.append(s);
    }
    b.addEventListener("pointerdown", (e) => e.preventDefault());
    b.onclick = () => {
      edPopHide();
      it.pick();
    };
    list.append(b);
  });
  if (opts.blocks && !edTouch()) cap("Enter to add  ·  Esc to hide");
  document.body.append(el);
  const vv = window.visualViewport;
  if (opts.blocks && edTouch()) {
    // Over the formatting bar, which sits on the keyboard.
    const bar = document.getElementById("ed-bar");
    el.classList.add("sheet");
    el.style.setProperty("bottom", (vv ? Math.max(0, innerHeight - vv.height - vv.offsetTop) : 0) + (bar && !bar.hidden ? bar.offsetHeight : 0) + 6 + "px");
  } else {
    const below = rect.bottom + 6, h = el.offsetHeight;
    const room = (vv ? vv.height + vv.offsetTop : innerHeight) - below;
    el.style.setProperty("top", (room < h && rect.top > h ? rect.top - h - 6 : below) + "px");
    el.style.setProperty("left", Math.max(8, Math.min(rect.left, innerWidth - el.offsetWidth - 8)) + "px");
  }
  ED.pop = { el, list, items, at: 0, input, hide: opts.hide, stick: opts.stick };
  if (was && was.names === names(items)) edPopPick(was.at);
}

// Marks one of the list's rows as the one Enter takes.
function edPopPick(i) {
  const p = ED.pop;
  p.at = i;
  [...p.list.children].forEach((b, k) => b.setAttribute("aria-selected", String(k === i)));
  p.list.children[i].scrollIntoView({ block: "nearest" });
}

function edPopHide(input) {
  if (!ED.pop || (input && ED.pop.input !== input)) return;
  ED.pop.el.remove();
  ED.pop = null;
}

// Arrow keys, Enter, Tab and Escape while suggestions show. True when the key was theirs.
function edPopKey(e) {
  const p = ED.pop;
  if (!p) return false;
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    edPopPick((p.at + (e.key === "ArrowDown" ? 1 : p.items.length - 1)) % p.items.length);
  } else if (e.key === "Enter" || e.key === "Tab") {
    const it = p.items[p.at];
    edPopHide();
    it.pick();
  } else if (e.key === "Escape") {
    if (p.hide) p.hide();
    edPopHide();
  } else return false;
  e.preventDefault();
  return true;
}

function edSuggest() {
  if (!ED.root || !ED.focused || !S.note) return edPopHide(ED.root);
  const s = edGetSel();
  if (!s || !s.collapsed) return edPopHide(ED.root);
  const at = edAbs(s.l1, s.o1);
  if (ED.pop && ED.pop.stick === at) return;
  const before = ED.lines[s.l1].slice(0, s.o1);
  const rect = edCaretRect(s);
  let m;
  if ((m = /\[\[([^\[\]|#]*)$/.exec(before))) {
    const q = m[1].toLowerCase();
    const from = s.o1 - m[1].length;
    const notes = (S.notes.lists[S.note.vault] || []).filter((n) => n.path !== S.note.path);
    const got = notes
      .map((n) => ({ n, name: edName(n.path), hit: (edName(n.path) + " " + (n.title || "")).toLowerCase() }))
      .filter((x) => !q || x.hit.includes(q))
      .sort((a, b) => Number(b.hit.startsWith(q)) - Number(a.hit.startsWith(q)) || a.name.localeCompare(b.name))
      .slice(0, 8);
    return edPopShow(ED.root, got.map((x) => ({ label: x.n.title || x.name, sub: x.n.path.includes("/") ? x.n.path.slice(0, x.n.path.lastIndexOf("/")) : "", pick: () => {
      const close = ED.lines[s.l1].slice(s.o1).startsWith("]]") ? "" : "]]";
      edReplace(s.l1, from, s.l1, s.o1, x.name + close, "edit");
      if (!close) edSetSel(s.l1, from + x.name.length + 2);
    } })), rect);
  }
  if ((m = /(?:^|[\s(])#([\p{L}\p{N}_\/-]+)$/u.exec(before))) {
    const q = m[1].toLowerCase();
    const got = edVaultTags().filter((t) => t.toLowerCase().startsWith(q) && t.toLowerCase() !== q).slice(0, 8);
    return edPopShow(ED.root, got.map((t) => ({ label: "#" + t, pick: () => edReplace(s.l1, s.o1 - m[1].length, s.l1, s.o1, t + " ", "edit") })), rect);
  }
  // The slash menu: "/" at the start of a line or after a space, narrowed by what's typed after it.
  const slash = mdSlashTyping(ED.lines.join("\n"), at);
  if (!slash) ED.slashHide = null;
  else if (ED.slashHide !== slash[0]) return edPopShow(ED.root, edBlockItems(slash[1], slash[0], at), rect, { blocks: true, hide: () => (ED.slashHide = slash[0]) });
  edPopHide(ED.root);
}

function edCaretRect(s) {
  const r = getSelection().getRangeAt(0).getBoundingClientRect();
  return r.height ? r : ED.root.children[s.l1].getBoundingClientRect();
}

// --- Blocks --------------------------------------------------------------------------------------

// Super todos are offered where the Todos app is on, and carry the vault's first todo tag.
const edSuperTodos = () => appsShown().some((a) => a.id === "todos");
const edTodoTag = () => todoTags()[0] || "task";

// The slash menu's rows for what's typed, each putting its block in from start to end.
function edBlockItems(query, start, end) {
  return mdSlashMatches(query, edSuperTodos()).map((i) => ({ label: i.label, mark: i.mark, hint: i.hint, pick: () => edSlash(start, end, i.kind) }));
}

// Puts a block in where the "/words" from start to end are (or at the cursor, when they're the same).
function edSlash(start, end, kind) {
  edSnap("edit");
  const d = new Date();
  const today = d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-" + String(d.getDate()).padStart(2, "0");
  const [text, cur] = mdSlashApply(ED.lines.join("\n"), start, end, kind, edTodoTag(), today);
  ED.lines = text.split("\n");
  ED.slashHide = null;
  edPaint();
  const p = edAt(cur);
  edSetSel(p.l, p.o);
  edActive();
  edChanged();
  edSuggest();
}

// Add Block on the bar: the slash menu at the cursor, with no "/" typed.
function edBlocksMenu() {
  if (ED.pop && ED.pop.stick != null) return edPopHide();
  const s = edGetSel();
  if (!s) return;
  if (!s.collapsed) edSetSel(s.l2, s.o2);
  const at = edAbs(s.l2, s.o2);
  edPopShow(ED.root, edBlockItems("", at, at), edCaretRect(s), { blocks: true, stick: at });
}

// Shift+Ctrl+T: the line at the cursor becomes a super todo.
function edSuper() {
  const s = edGetSel();
  if (!s || !edSuperTodos()) return;
  const line = mdSuperTodo(ED.lines[s.l1], edTodoTag());
  if (line === ED.lines[s.l1]) return;
  edSnap("edit");
  ED.lines[s.l1] = line;
  edPaintLine(s.l1);
  // The cursor goes after its words, before the tags; with no words yet, at the line's end.
  const it = mdTodo(line);
  edSetSel(s.l1, it.words.length ? it.indent.length + 6 + it.words.join(" ").length : line.length);
  edActive();
  edChanged();
}

// Moves lines a to b to just before line gap, as dragging the handle does in Rivet Notes.
function edMoveTo(a, b, gap, keep) {
  const first = ED.lines[a];
  const text = mdMoveBlock(ED.lines.join("\n"), a, b, gap);
  if (text == null) return;
  edSnap("edit");
  ED.lines = text.split("\n");
  edPaint();
  let at = gap > b ? gap - (b - a + 1) : gap;
  if (ED.lines[at] !== first) at--;
  if (ED.focused) edSetSel(at + keep.l, keep.o);
  edActive();
  edChanged();
}

// Move Up and Move Down: the block at the cursor goes past the block beside it.
function edMove(dir) {
  const s = edGetSel();
  if (!s) return;
  const body = ED.lines.join("\n");
  const [a, b] = mdBlockAt(body, s.l1);
  const gap = mdMoveGap(body, a, b, dir);
  if (gap != null) edMoveTo(a, b, gap, { l: 0, o: s.o1 });
}

// The line at a height on the page, or the nearest one.
function edLineAt(y) {
  const kids = ED.root.children;
  let lo = 0, hi = kids.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if (kids[mid].getBoundingClientRect().bottom <= y) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

// The handle in the margin follows the line under the pointer.
function edGripAt(e) {
  const grip = document.getElementById("ed-grip");
  if (!grip || !ED.root) return;
  const r = ED.root.getBoundingClientRect();
  if (e.pointerType === "touch" || !e.target.closest || !e.target.closest(".edwrap") || e.clientY < r.top || e.clientY > r.bottom) return void (grip.hidden = true);
  if (e.target.closest("#ed-grip")) return;
  const el = ED.root.children[(ED.gripLine = edLineAt(e.clientY))];
  grip.hidden = false;
  grip.style.setProperty("top", el.offsetTop + Math.max(0, (Math.min(el.offsetHeight, 44) - 24) / 2) + "px");
}

// Dragging the handle: the block's lines dim, and a line shows where they'd go.
function edDragMove(e) {
  const d = ED.drag, kids = ED.root.children, drop = document.getElementById("ed-drop");
  if (!d.on && Math.abs(e.clientY - d.y) < 4) return;
  if (!d.on) {
    d.on = true;
    for (let i = d.a; i <= d.b; i++) kids[i].classList.add("moving");
    document.body.classList.add("ed-dragging");
  }
  const n = edLineAt(e.clientY), r = kids[n].getBoundingClientRect();
  const gap = e.clientY < r.top + r.height / 2 ? n : mdBlockAt(ED.lines.join("\n"), n)[1] + 1;
  d.gap = gap >= d.a && gap <= d.b + 1 ? null : gap;
  drop.hidden = d.gap == null;
  if (d.gap != null) drop.style.setProperty("top", (gap < kids.length ? kids[gap].offsetTop : kids[kids.length - 1].offsetTop + kids[kids.length - 1].offsetHeight) - 1 + "px");
  const sc = document.getElementById("note"), sr = sc.getBoundingClientRect();
  if (e.clientY < sr.top + 40) sc.scrollTop -= 14;
  else if (e.clientY > sr.bottom - 40) sc.scrollTop += 14;
}

function edDragEnd() {
  const d = ED.drag;
  if (!d) return;
  ED.drag = null;
  document.body.classList.remove("ed-dragging");
  const drop = document.getElementById("ed-drop"), grip = document.getElementById("ed-grip");
  if (drop) drop.hidden = true;
  if (ED.root) for (const el of ED.root.querySelectorAll(".moving")) el.classList.remove("moving");
  if (!d.on || d.gap == null) return;
  if (grip) grip.hidden = true;
  edMoveTo(d.a, d.b, d.gap, { l: 0, o: 0 });
}

// --- Links and pictures ----------------------------------------------------------------------

// A [[link]] opens the note it names: by its file's name, its title or its path.
function edFollow(target) {
  const t = target.trim().toLowerCase().replace(/\.md$/, "");
  const notes = S.notes.lists[S.note.vault] || [];
  const hit = notes.find((n) => edName(n.path).toLowerCase() === t) || notes.find((n) => (n.title || "").toLowerCase() === t) || notes.find((n) => n.path.toLowerCase().replace(/\.md$/, "") === t);
  if (!hit) return toast("No note called " + target + " in this vault yet.");
  edFlush();
  openNote(S.note.vault, hit.path);
}

function edOpenUrl(url) {
  if (/^https?:\/\//i.test(url)) return window.open(url, "_blank", "noopener,noreferrer");
  if (/^mailto:/i.test(url)) return (location.href = url);
  const path = edResolve(edDir(), url);
  if (path && /\.md$/i.test(path)) {
    edFlush();
    return openNote(S.note.vault, path);
  }
}

const PICTURE_TYPES = { "image/png": ".png", "image/jpeg": ".jpg", "image/gif": ".gif", "image/webp": ".webp", "image/avif": ".avif", "image/bmp": ".bmp", "image/svg+xml": ".svg" };

// Pictures pasted, dropped or picked: each saved into the vault's attachments folder under a name
// not taken yet, as Rivet Notes does, and linked from the note on lines of their own.
async function edPictures(files) {
  const n = S.note;
  if (!n || readOnly(n.vault)) return;
  const pics = [...files].filter((f) => PICTURE_TYPES[f.type] || /\.(png|jpe?g|gif|webp|avif|bmp|svg)$/i.test(f.name || ""));
  if (!pics.length) return;
  if (!S.online) return toast("Pictures go to Burrow Bubble, which can't be reached. Add it again once it answers.");
  const folder = S.notes.attachments && S.notes.attachments[n.vault] != null ? S.notes.attachments[n.vault] : "Attachments";
  const s = edGetSel() || ED.sel || { l1: ED.lines.length - 1, o1: 0 };
  const links = [];
  for (const f of pics) {
    const ext = (/\.[A-Za-z0-9]+$/.exec(f.name || "") || [PICTURE_TYPES[f.type] || ".png"])[0].toLowerCase();
    const d = new Date(), two = (x) => String(x).padStart(2, "0");
    const pasted = !f.name || /^image\.\w+$/i.test(f.name);
    const stem = pasted ? "Pasted " + d.getFullYear() + "-" + two(d.getMonth() + 1) + "-" + two(d.getDate()) + " " + two(d.getHours()) + "." + two(d.getMinutes()) + "." + two(d.getSeconds()) : f.name.slice(0, f.name.length - ext.length);
    let saved = null;
    for (let k = 1; k < 50 && !saved; k++) {
      const path = (folder ? folder + "/" : "") + stem + (k > 1 ? " " + k : "") + ext;
      let res;
      try {
        res = await fetch(fileUrl(n.vault, path, 0), { method: "PUT", credentials: "same-origin", headers: { "Content-Type": "application/octet-stream" }, body: f });
      } catch (e) {
        return toast("Pictures go to Burrow Bubble, which can't be reached. Add it again once it answers.");
      }
      if (res.ok) saved = path;
      else if (res.status !== 409) return toast(((await res.json().catch(() => ({}))).error) || "The server couldn't save the picture (" + res.status + ").");
    }
    if (!saved) continue;
    const from = edDir() ? edDir().split("/") : [];
    const to = saved.split("/");
    let common = 0;
    while (common < from.length && common < to.length - 1 && from[common] === to[common]) common++;
    const rel = Array(from.length - common).fill("..").concat(to.slice(common)).join("/");
    links.push("![" + to[to.length - 1].replace(/\.[^.]+$/, "") + "](" + rel.replace(/ /g, "%20") + ")");
  }
  if (!links.length || S.note !== n) return;
  const line = ED.lines[s.l1];
  const at = s.o1;
  const lead = at === 0 ? "" : "\n";
  const trail = at < line.length || s.l1 === ED.lines.length - 1 ? "\n" : "";
  edReplace(s.l1, at, s.l1, at, lead + links.join("\n") + trail, "edit");
  edSave();
}

// --- The editor in the page ----------------------------------------------------------------------

const edFolder = (n) => vaultName(n.vault) + (n.path.includes("/") ? " › " + n.path.slice(0, n.path.lastIndexOf("/")) : "");

function edScreen() {
  const n = S.note;
  const ro = readOnly(n.vault);
  const back = S.wide ? "" : '<button class="btn ghost icon tall back" data-act="note-back" aria-label="Back">' + I("back") + "</button>";
  // With a mouse the formatting bar heads the note, always there. With touch it sits on the keyboard
  // while writing, and a pencil in the header starts writing.
  const inline = !edTouch();
  const write = ro ? '<span class="chip">To read</span>' : inline ? "" : '<button type="button" class="btn ghost icon tall" data-ed="write" aria-label="Edit Note" title="Edit Note">' + I("edit") + "</button>";
  const head = '<header class="top">' + back + '<h1 class="titles" id="ed-title"><span class="ell">' + esc(noteTitle(n)) + '</span><span class="muted ell">' + esc(edFolder(n)) + '</span></h1>' + (n.gone ? "" : '<span class="edstate" id="ed-state" role="status"></span>' + (lkMay(n.vault) ? '<button type="button" class="btn ghost icon tall" data-act="note-share" aria-label="Share Note" title="Share Note" aria-haspopup="dialog">' + I("share") + "</button>" : "") + write) + "</header>";
  // Deleted on another device while it was open here, with nothing typed that would bring it back.
  if (n.gone) return head + offlineBanner() + '<div class="scroll" id="note"><div class="empty" id="ed-gone"><div class="big-ic">' + I("note") + '</div><div class="ttl">This note was deleted</div><p class="muted">' + esc(n.gone.by || "Another device") + " deleted it, and it's in the server's trash for 30 days.</p></div></div>";
  if (n.text == null) return head + offlineBanner() + '<div class="scroll" id="note"><div class="empty"><div class="spin"></div></div></div>';
  const copy = cfBanner(n);
  const bar = ro
    ? ""
    : '<div class="edbar' + (inline ? " inline" : "") + '" id="ed-bar" role="toolbar" aria-label="Formatting"' + (inline ? "" : " hidden") + ">" +
      [["blocks", "plus", "Add Block"], ["bold", "bold", "Bold"], ["list", "list", "Bulleted List"], ["task", "task", "Todo List"], ["indent", "indent", "Indent"], ["outdent", "outdent", "Outdent"], ["up", "arrow-up", "Move Up"], ["down", "arrow-down", "Move Down"], ["link", "link", "Link"], ["pic", "pic", "Picture"], ["undo", "undo", "Undo"], ["redo", "redo", "Redo"]].map(([k, icon, label]) => '<button type="button" data-ed="' + k + '" aria-label="' + label + '" title="' + label + '">' + I(icon) + "</button>").join("") +
      '<input type="file" id="ed-file" accept="image/*" multiple hidden></div>';
  return head + offlineBanner() + copy + (inline ? bar : "") + '<div class="scroll" id="note"><div class="edwrap"><div class="ed-props" id="ed-props" hidden></div><div class="ed" id="ed" role="textbox" aria-multiline="true" aria-label="' + esc(noteTitle(n)) + '"' + (ro ? "" : ' contenteditable="true" spellcheck="true" autocapitalize="sentences"') + "></div>" + (inline && !ro ? '<div class="ed-grip" id="ed-grip" title="Drag to move" hidden>' + I("grip", "sm") + '</div><div class="ed-drop" id="ed-drop" hidden></div>' : "") + "</div><div class=\"gap\"></div></div>" + (inline ? "" : bar);
}

// A touch screen, where a keyboard covers part of the page while writing.
const edTouch = () => matchMedia("(pointer: coarse)").matches;

// Starts writing at the end of the note, without moving the page until something is typed.
function edWrite() {
  if (!ED.root || !S.note || readOnly(S.note.vault)) return;
  const l = ED.lines.length - 1;
  ED.focused = true;
  ED.sel = { l1: l, o1: ED.lines[l].length };
  ED.root.focus({ preventScroll: true });
  edSetSel(l, ED.lines[l].length);
  edActive();
  edBarPlace();
}

// The note open shows the text just read from the server, unless what's here isn't sent yet.
function edFresh(n) {
  if (ED.key === n.vault + "/" + n.path) edLoad(n, true);
}

// A new note: named first, made on the server at once, then opened to write in, as Rivet Notes
// does. Its front matter is the one Rivet Notes writes.
async function newNote() {
  const vault = S.vault;
  const title = await askText("New note", "Title", "", "Make Note");
  if (title == null || !title.trim()) return;
  const name = title.trim().replace(/[\/\\:*?"<>|#^[\]]/g, " ").split(/\s+/).filter(Boolean).join(" ") || "Untitled";
  const taken = new Set((S.notes.lists[vault] || []).map((x) => x.path));
  const folder = vault === S.vault && ftFolder() ? FT.shown + "/" : "";
  let path = folder + name + ".md";
  for (let k = 2; taken.has(path); k++) path = folder + name + " " + k + ".md";
  const d = new Date();
  const two = (x) => String(x).padStart(2, "0");
  const made = d.getFullYear() + "-" + two(d.getMonth() + 1) + "-" + two(d.getDate()) + " " + two(d.getHours()) + ":" + two(d.getMinutes());
  const text = "---\ntitle: " + JSON.stringify(title.trim()) + "\ncreated: " + made + "\ntags: []\n---\n\n";
  edFlush();
  S.noteFrom = null;
  S.note = { vault, path, version: 0, text };
  ED.focused = true;
  ED.sel = { l1: 0, o1: 0 };
  draw();
  await saveNote(vault, path, 0, text);
  if (S.note && S.note.path === path && !ED.dirty) edLoad(S.note, true);
}

// Puts the editor in its place after the page is drawn.
function edMount() {
  const el = document.getElementById("ed");
  if (!el || !S.note || S.note.text == null) return (ED.root = null);
  edLoad(S.note);
  ED.root = el;
  ED.drag = ED.gripLine = null;
  // The todo tag a super todo carries comes with the vault's todos.
  if (!TD.data && !readOnly(S.note.vault)) loadTodos().catch(() => {});
  edPaint();
  edProps();
  edStatus();
  if (ED.sel && ED.focused) {
    el.focus();
    const l = Math.min(ED.sel.l1, ED.lines.length - 1);
    edSetSel(l, Math.min(ED.sel.o1, ED.lines[l].length));
    edActive();
  } else ED.focused = false;
}

// Where the formatting bar sits with touch: just above the keyboard, while writing.
function edBarPlace() {
  const bar = document.getElementById("ed-bar");
  if (!bar) return;
  if (bar.classList.contains("inline")) return;
  const show = ED.focused;
  bar.hidden = !show;
  document.body.classList.toggle("editing", show);
  if (!show) return;
  const vv = window.visualViewport;
  const kb = vv ? Math.max(0, innerHeight - vv.height - vv.offsetTop) : 0;
  bar.style.setProperty("--kb", kb + "px");
}

function edBarAct(k) {
  if (k === "write") return edWrite();
  if (k === "undo" || k === "redo") return edUndo(k === "redo");
  if (!ED.focused) edWrite();
  if (k === "blocks") return edBlocksMenu();
  if (k === "indent" || k === "outdent") return edIndent(k === "outdent");
  if (k === "up" || k === "down") return edMove(k === "up" ? -1 : 1);
  if (k === "pic") return document.getElementById("ed-file").click();
  edFormat({ bold: "bold", list: "bullet", task: "task", link: "link" }[k]);
}

if (window.visualViewport) {
  visualViewport.addEventListener("resize", edBarPlace);
  visualViewport.addEventListener("scroll", edBarPlace);
}

document.addEventListener("selectionchange", () => {
  if (!ED.root || !ED.root.isConnected) return;
  const s = edGetSel();
  if (!s) return;
  ED.sel = s;
  edActive();
  edSuggest();
});

edHost.addEventListener("focusin", (e) => {
  if (e.target.id !== "ed") return;
  ED.focused = true;
  edActive();
  edBarPlace();
});

edHost.addEventListener("focusout", (e) => {
  if (e.target.id !== "ed") return;
  setTimeout(() => {
    if (document.activeElement === ED.root) return;
    ED.focused = false;
    edActive();
    edPopHide(ED.root);
    edBarPlace();
    document.body.classList.remove("editing");
    edFlush();
  }, 120);
});

edHost.addEventListener("pointermove", (e) => (ED.drag ? edDragMove(e) : edGripAt(e)));
edHost.addEventListener("pointerup", edDragEnd);
edHost.addEventListener("pointercancel", edDragEnd);

edHost.addEventListener("pointerdown", (e) => {
  const grip = e.target.closest && e.target.closest("#ed-grip");
  if (grip && ED.root && ED.gripLine != null && ED.gripLine < ED.lines.length) {
    e.preventDefault();
    const [a, b] = mdBlockAt(ED.lines.join("\n"), ED.gripLine);
    ED.drag = { a, b, y: e.clientY, on: false, gap: null };
    return grip.setPointerCapture(e.pointerId);
  }
  const b = e.target.closest && e.target.closest("[data-ed]");
  if (b) e.preventDefault();
  const ln = e.target.closest && e.target.closest(".ed > .el");
  // A tap on a link or a box on a line not being edited acts on it rather than moving the cursor.
  ED.tapOff = ln && !ln.classList.contains("on") ? ln : null;
});

edHost.addEventListener("click", (e) => {
  const b = e.target.closest("[data-ed]");
  if (b) return edBarAct(b.dataset.ed);
  if (!ED.root || !ED.root.contains(e.target)) return;
  const ln = edLineEl(e.target);
  const l = Array.prototype.indexOf.call(ED.root.children, ln);
  if (e.target.classList.contains("box") && (ED.tapOff === ln || readOnly(S.note.vault))) {
    e.preventDefault();
    return edTick(l);
  }
  const off = ED.tapOff === ln || readOnly(S.note.vault) || e.ctrlKey || e.metaKey;
  const w = e.target.closest("[data-w]"), u = e.target.closest("[data-u]");
  if (off && w) return edFollow(w.dataset.w);
  if (off && u) return edOpenUrl(u.dataset.u);
});

edHost.addEventListener("change", (e) => {
  if (e.target.id === "ed-file") {
    edPictures(e.target.files);
    e.target.value = "";
  }
});

edHost.addEventListener("beforeinput", (e) => {
  if (e.target !== ED.root) return;
  const t = e.inputType;
  if (e.isComposing || t === "insertCompositionText") return;
  if (t === "historyUndo" || t === "historyRedo") return e.preventDefault(), edUndo(t === "historyRedo");
  if (t === "formatBold" || t === "formatItalic" || t === "formatUnderline" || t === "formatStrikeThrough") return e.preventDefault(), edFormat({ formatBold: "bold", formatItalic: "italic", formatStrikeThrough: "strike" }[t] || "bold");
  if (t.startsWith("format")) return e.preventDefault();
  edRead(false);
  const s = edGetSel();
  if (!s) return;
  if (t === "insertParagraph" || t === "insertLineBreak") return e.preventDefault(), edEnter();
  if (t === "insertFromPaste" || t === "insertFromDrop" || t === "insertFromYank") {
    const text = e.dataTransfer && e.dataTransfer.getData("text/plain");
    e.preventDefault();
    if (text) edReplace(s.l1, s.o1, s.l2, s.o2, text.replace(/\r\n?/g, "\n"), "edit");
    return;
  }
  const multi = s.l1 !== s.l2;
  if (t.startsWith("delete")) {
    if (multi || (!s.collapsed && t === "deleteByCut")) return e.preventDefault(), edReplace(s.l1, s.o1, s.l2, s.o2, "", "edit");
    if (s.collapsed && t === "deleteContentBackward" && s.o1 === 0 && s.l1 > 0) return e.preventDefault(), edReplace(s.l1 - 1, ED.lines[s.l1 - 1].length, s.l1, 0, "", "edit");
    if (s.collapsed && t === "deleteContentForward" && s.o1 === ED.lines[s.l1].length && s.l1 < ED.lines.length - 1) return e.preventDefault(), edReplace(s.l1, s.o1, s.l1 + 1, 0, "", "edit");
    if (s.collapsed && (t === "deleteWordBackward" || t === "deleteSoftLineBackward" || t === "deleteHardLineBackward") && s.o1 === 0 && s.l1 > 0) return e.preventDefault(), edReplace(s.l1 - 1, ED.lines[s.l1 - 1].length, s.l1, 0, "", "edit");
    return edSnap("type");
  }
  if (t === "insertText" || t === "insertReplacementText") {
    const text = e.data != null ? e.data : e.dataTransfer ? e.dataTransfer.getData("text/plain") : "";
    if (multi || (text && text.includes("\n"))) return e.preventDefault(), edReplace(s.l1, s.o1, s.l2, s.o2, (text || "").replace(/\r\n?/g, "\n"), "edit");
    // A typed character goes in here rather than where the browser would put it, which can be
    // inside a mark beside the cursor.
    if (t === "insertText" && text) {
      e.preventDefault();
      edSnap("type");
      const line = ED.lines[s.l1];
      ED.lines[s.l1] = line.slice(0, s.o1) + text + line.slice(s.o2);
      edPaintLine(s.l1);
      edSetSel(s.l1, s.o1 + text.length);
      edActive();
      return edChanged();
    }
    return edSnap("type");
  }
});

edHost.addEventListener("input", (e) => {
  if (e.target !== ED.root) return;
  edRead(!e.isComposing);
});

edHost.addEventListener("compositionend", (e) => {
  if (e.target === ED.root) edRead(true);
});

edHost.addEventListener("keydown", (e) => {
  if (e.target !== ED.root) return;
  if (edPopKey(e)) return;
  const mod = e.ctrlKey || e.metaKey;
  if (e.key === "Tab" && !mod && !e.altKey) return e.preventDefault(), edIndent(e.shiftKey);
  if (!mod) return;
  const k = e.key.toLowerCase();
  const by = { b: "bold", i: "italic", e: "code", k: "link" }[k];
  if (by && !e.shiftKey) return e.preventDefault(), edFormat(by);
  const head = { Digit1: "h1", Digit2: "h2", Digit3: "h3", Digit0: "h0" }[e.code];
  if (head && !e.shiftKey && !e.altKey) return e.preventDefault(), edFormat(head);
  if (e.shiftKey && k === "e") return e.preventDefault(), edFormat("codeblock");
  if (e.shiftKey && k === "t" && edSuperTodos()) return e.preventDefault(), edSuper();
  if (e.shiftKey && (e.code === "Digit8" || e.code === "Digit7" || e.code === "Digit9" || k === "x" || k === "q")) return e.preventDefault(), edFormat({ Digit8: "bullet", Digit7: "number", Digit9: "task" }[e.code] || (k === "x" ? "strike" : "quote"));
  if (k === "enter") return e.preventDefault(), edFormat("tick");
  if (k === "z" || k === "y") return e.preventDefault(), edUndo(k === "y" || e.shiftKey);
  if (k === "s") return e.preventDefault(), edSave();
});

edHost.addEventListener("copy", (e) => edClip(e, false));
edHost.addEventListener("cut", (e) => edClip(e, true));

// Copying gives the note's own text, marks and all, rather than what shows.
function edClip(e, cut) {
  if (!ED.root || !ED.root.contains(e.target)) return;
  const s = edGetSel();
  if (!s || s.collapsed) return;
  const text = ED.lines.slice(s.l1, s.l2 + 1).join("\n");
  const end = s.l1 === s.l2 ? s.o2 - s.o1 : text.length - (ED.lines[s.l2].length - s.o2);
  e.clipboardData.setData("text/plain", text.slice(s.o1, end));
  e.preventDefault();
  if (cut && !readOnly(S.note.vault)) edReplace(s.l1, s.o1, s.l2, s.o2, "", "edit");
}

edHost.addEventListener("paste", (e) => {
  if (!ED.root || e.target !== ED.root && !ED.root.contains(e.target)) return;
  const files = e.clipboardData && e.clipboardData.files;
  if (files && files.length && [...files].some((f) => /^image\//.test(f.type))) {
    e.preventDefault();
    edPictures(files);
  }
});

edHost.addEventListener("dragover", (e) => {
  if (ED.root && ED.root.contains(e.target) && e.dataTransfer && [...e.dataTransfer.types].includes("Files")) e.preventDefault();
});

edHost.addEventListener("drop", (e) => {
  if (!ED.root || !ED.root.contains(e.target) || !e.dataTransfer || !e.dataTransfer.files.length) return;
  e.preventDefault();
  const at = document.caretPositionFromPoint ? document.caretPositionFromPoint(e.clientX, e.clientY) : document.caretRangeFromPoint && document.caretRangeFromPoint(e.clientX, e.clientY);
  if (at) {
    const p = edPos(at.offsetNode || at.startContainer, at.offset != null ? at.offset : at.startOffset);
    if (p) edSetSel(p.l, p.o);
  }
  edPictures(e.dataTransfer.files);
});

addEventListener("pagehide", edFlush);
document.addEventListener("visibilitychange", () => document.hidden && edFlush());
