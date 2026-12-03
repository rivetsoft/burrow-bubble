"use strict";
// Conflict copies: when a note changed on two devices and couldn't be merged, the device kept the
// server's text as the note and saved its own beside it as "Note (conflict, Device, day).md". Here
// the tree marks a note that has a copy and the copy itself, the note shows a banner with Resolve,
// and Resolve either settles it at once (the two are the same, or one has everything in the other)
// or opens a view comparing the two: stacked on a phone, side by side when wide. The server does
// the comparing and the resolving with the same rules as Rivet Notes on a computer; what's removed
// goes to its trash for 30 days, and Undo puts it back as the tree's Undo does.

const CF = { lists: {}, readOnly: {}, open: null, picks: [], folded: {}, busy: false };

// A name Rivet Notes gives a conflict copy. Only a hint for whether to ask the server.
const CF_NAME = / \(conflict, .+, \d{4}-\d\d-\d\d( \d+)?\)(\.[^/]*)?$/;

// Reads the vault's conflicts, when its notes have a name like a copy's.
async function cfLoad(vault) {
  const list = S.notes.lists[vault] || [];
  if ((vaultOf(vault) || {}).memories || !list.some((n) => CF_NAME.test(n.path))) {
    CF.lists[vault] = [];
    return;
  }
  const got = await api("GET", vaultUrl(vault) + "/conflicts");
  CF.lists[vault] = got.conflicts;
  CF.readOnly[vault] = got.read_only;
}

const cfList = (vault) => CF.lists[vault || S.vault] || [];
const cfMayResolve = (vault) => !CF.readOnly[vault || S.vault] && !readOnly(vault || S.vault);
// The conflict a note is part of: as the note, or as its copy.
const cfOf = (vault, path) => cfList(vault).find((c) => c.copy === path) || cfList(vault).find((c) => c.note === path);
const cfTitle = (path) => {
  const n = (S.notes.lists[S.vault] || []).find((x) => x.path === path);
  return n ? n.title : path.split("/").pop().replace(/\.md$/, "");
};
const cfWho = (side) => (side && side.this ? "This device" : (side && side.device) || "Another device");

// --- In the tree ----------------------------------------------------------------------------

// The mark on a note's row: on the note that has a copy, and on the copy.
function cfMark(path) {
  const c = cfOf(S.vault, path);
  if (!c) return "";
  if (c.copy === path) return '<span class="chip warn cf-chip" title="A copy kept when the note changed on two devices">Copy</span>';
  return '<span class="chip warn cf-chip" title="Changed on two devices">2 versions</span>';
}

// The line under a copy's title: whose text it holds, and when.
function cfSub(path) {
  const c = cfList().find((x) => x.copy === path);
  return c ? "From " + c.device + ", " + c.day : "";
}

// Whether a folder has a conflict in it, for its row's mark.
const cfIn = (folder) => cfList().some((c) => c.copy.startsWith(folder + "/"));

// The line over the tree while the vault has conflicts: how many, and Resolve All for those
// that need no choice.
function cfLine() {
  const list = cfList();
  if (!list.length || S.noteQuery.trim()) return "";
  const easy = list.filter((c) => c.obvious).length;
  const act = !cfMayResolve() ? "" : easy ? '<button class="btn" data-act="cf-all">Resolve All</button>' : '<button class="btn" data-act="cf-resolve" data-copy="' + esc(list[0].copy) + '">Resolve</button>';
  return '<div class="cf-line" role="status">' + I("warn", "sm") + '<span class="grow" title="Changed on two devices, and both versions were kept. Choose what to keep.">' + (list.length === 1 ? "1 conflict" : list.length + " conflicts") + " to resolve</span>" + act + "</div>";
}

// --- The banner over a note ----------------------------------------------------------------

function cfBanner(n) {
  const c = cfOf(n.vault, n.path);
  if (!c) return "";
  const text = c.copy === n.path ? "This is a copy of " + cfTitle(c.note) + ", kept when the note changed on two devices." : "This note was changed on two devices, and both versions were kept.";
  const act = cfMayResolve(n.vault) ? '<button class="btn" data-act="cf-resolve" data-copy="' + esc(c.copy) + '">Resolve</button>' : "";
  return '<div class="banner cf-banner" role="status">' + I("warn") + '<div class="grow">' + esc(text) + "</div>" + act + "</div>";
}

// --- The compare view ----------------------------------------------------------------------

const cfOpen = () => CF.open && CF.open.vault === S.vault && cfList().find((c) => c.copy === CF.open.copy);
const cfDiffs = (c) => c.blocks.filter((b) => !b.same).length;
// Each differing part's choice from its tick boxes: one side, both (the note's lines, then the
// copy's), or none yet.
const cfPick = (t) => (t && t.a && t.b ? "both" : t && t.a ? "note" : t && t.b ? "copy" : "");
const cfPicks = () => CF.picks.map(cfPick);

function cfLines(lines) {
  if (!lines.length) return '<span class="cf-none">Not in this version</span>';
  return lines.map((l) => '<div class="cf-l">' + (l ? esc(l) : "&#8203;") + "</div>").join("");
}

function cfHead(side, which, ro) {
  const at = side ? when(side.modified) : "";
  return '<div class="cf-head ' + which + '"><span class="cf-sw ' + which + '"></span><span class="grow ell"><b>' + esc(cfWho(side)) + '</b> <span class="muted">' + esc(at) + "</span></span>" + (ro ? "" : '<button class="btn" data-act="cf-keep" data-keep="' + (which === "a" ? "note" : "copy") + '">Keep This One</button>') + "</div>";
}

function cfScreen() {
  const c = cfOpen();
  if (!c) return null;
  const ro = !cfMayResolve();
  const head = '<header class="top"><h1 class="titles"><span class="ell">Two versions of ' + esc(cfTitle(c.note)) + '</span></h1><button class="btn ghost" data-act="cf-close">Not Now</button></header>';
  const note = c.sides.note, copy = c.sides.copy;
  let body = '<div class="cf' + (S.wide ? " wide" : "") + '">';
  body += '<p class="cf-lead">' + (c.comparable ? "Keep one version, keep both, or tick the parts to keep from each." : "These are too long to compare here, so keep one version or both.") + "</p>";
  if (!c.note_exists) body += '<p class="cf-lead">The note was deleted on another device, so its side is empty.</p>';
  body += '<div class="cf-heads">' + cfHead(note, "a", ro) + cfHead(copy, "b", ro) + "</div>";
  body += '<div class="cf-blocks">';
  let k = 0;
  c.blocks.forEach((b, i) => {
    if (b.same) {
      const long = b.lines.length > 6 && !CF.folded[i];
      const shown = long ? b.lines.slice(0, 2) : b.lines;
      body += '<div class="cf-same cf-text">' + cfLines(shown) + (long ? '<button class="cf-fold" data-act="cf-fold" data-i="' + i + '">' + (b.lines.length - 2) + " more lines, the same in both</button>" : "") + "</div>";
      return;
    }
    const t = CF.picks[k] || {};
    const side = (which, lines, who) =>
      '<button class="cf-side ' + which + '" role="checkbox" data-act="cf-tick" data-k="' + k + '" data-side="' + which + '" aria-checked="' + Boolean(t[which]) + '"' + (ro ? " disabled" : "") + ">" +
      '<span class="cf-who"><span class="cf-box">' + I("check", "sm") + '</span><span class="cf-sw ' + which + '"></span>' + esc(who) + "</span>" + '<span class="cf-text">' + cfLines(lines) + "</span></button>";
    body += '<div class="cf-diff' + (cfPick(t) ? " picked" : "") + '">' + side("a", b.note, cfWho(note)) + side("b", b.copy, cfWho(copy)) + "</div>";
    k++;
  });
  body += "</div></div>";
  const n = cfDiffs(c), left = n - cfPicks().filter(Boolean).length;
  const parts = c.comparable && n > 0 ? '<button class="btn accent" data-act="cf-keep" data-keep="parts"' + (left ? " disabled" : "") + ">Keep Chosen Parts</button>" : "";
  const status = '<span class="cf-status">' + (c.comparable && left ? left + " of " + n + (n === 1 ? " part that differs still needs" : " parts that differ still need") + " a choice." : "") + "</span>";
  const acts = ro ? "" : '<div class="cf-acts">' + status + '<button class="btn" data-act="cf-keep" data-keep="both">Keep Both</button>' + parts + "</div>";
  return head + offlineBanner() + '<div class="scroll" id="cf">' + body + '<div class="gap"></div></div>' + acts;
}

// --- Resolving -----------------------------------------------------------------------------

const CF_TRASH = "the server's trash for 30 days";

// What happened, in one line, for each way a conflict is settled.
function cfSaid(c, got) {
  if (got.kept === "both") return "Kept both. The other version is now the note " + (got.kept_as || "").split("/").pop().replace(/\.md$/, "") + ".";
  if (got.kept === "parts") return "Kept the parts you chose. Both earlier versions are in " + CF_TRASH + ".";
  if (got.relation === "same" && got.how === "auto") return "Both versions were the same, so the copy is in " + CF_TRASH + ".";
  if (got.relation === "note_has_all" && got.how === "auto") return "The note already had everything in the copy, so the copy is in " + CF_TRASH + ".";
  if (!c.note_exists && got.kept === "copy") return "The note was deleted on another device, so the copy is the note again.";
  if (got.relation === "copy_has_all" && got.how === "auto") return "The copy had everything in the note, so the note took its text. The old text is in " + CF_TRASH + ".";
  const side = got.kept === "copy" ? c.sides.copy : c.sides.note;
  return "Kept " + (side && side.this ? "this device's" : cfWho(side) + "'s") + " version. The other is in " + CF_TRASH + ".";
}

async function cfSend(vault, c, keep, picks) {
  const got = await api("POST", vaultUrl(vault) + "/resolve", { copy: c.copy, keep, picks, note_version: c.sides.note ? c.sides.note.version : 0, copy_version: c.sides.copy.version });
  got.how = keep;
  return got;
}

// Puts things back as they were: the tree's own restore, remove and move.
async function cfUndo(vault, undos) {
  try {
    for (const u of undos.slice().reverse()) {
      if (u.remove) await api("POST", vaultUrl(vault) + "/remove", { path: u.remove });
      if (u.restore) await api("POST", vaultUrl(vault) + "/restore", { items: u.restore });
      if (u.move) await api("POST", vaultUrl(vault) + "/move", u.move);
    }
  } catch (e) {
    toast(e.message);
  }
  await loadNotes().catch(() => {});
  draw();
}

// After a conflict is settled: the note open (the copy is gone), and the lists read again.
async function cfAfter(vault, c, said, undos) {
  CF.open = null;
  CF.picks = [];
  if (S.note && S.note.vault === vault && (S.note.path === c.copy || S.note.path === c.note)) {
    delete S.notes.texts[vault + "/" + c.note];
    delete S.notes.texts[vault + "/" + c.copy];
    S.note = null;
    await loadNotes().catch(() => {});
    await openNote(vault, c.note);
  } else {
    await loadNotes().catch(() => {});
    draw();
  }
  toast(said, { label: "Undo", go: () => cfUndo(vault, undos) });
}

async function cfKeep(keep) {
  const c = cfOpen();
  if (!c || CF.busy) return;
  const vault = S.vault;
  CF.busy = true;
  try {
    const got = await cfSend(vault, c, keep, keep === "parts" ? cfPicks() : undefined);
    await cfAfter(vault, c, cfSaid(c, got), [got.undo]);
  } catch (e) {
    toast(e.message);
    if (e.status === 409) await loadNotes().then(draw, () => {});
  } finally {
    CF.busy = false;
  }
}

// Resolve: settles one that needs no choice at once, or opens the compare view.
async function cfResolve(copy) {
  const vault = S.vault;
  const c = cfList(vault).find((x) => x.copy === copy);
  if (!c || CF.busy) return;
  if (!c.obvious) {
    edFlush();
    CF.open = { vault, copy };
    CF.picks = Array.from({ length: cfDiffs(c) }, () => ({}));
    CF.folded = {};
    return draw();
  }
  CF.busy = true;
  try {
    edFlush();
    const got = await cfSend(vault, c, "auto");
    await cfAfter(vault, c, cfSaid(c, got), [got.undo]);
  } catch (e) {
    toast(e.message);
  } finally {
    CF.busy = false;
  }
}

// Resolve All: every conflict that needs no choice, one after another, with one Undo.
async function cfAll() {
  const vault = S.vault;
  const easy = cfList(vault).filter((c) => c.obvious);
  if (!easy.length || CF.busy) return;
  CF.busy = true;
  edFlush();
  const undos = [];
  let failed = "";
  for (const c of easy) {
    try {
      undos.push((await cfSend(vault, c, "auto")).undo);
    } catch (e) {
      failed = e.message;
    }
  }
  CF.busy = false;
  if (S.note && S.note.vault === vault && easy.some((c) => c.copy === S.note.path)) S.note = null;
  await loadNotes().catch(() => {});
  draw();
  if (!undos.length) return toast(failed);
  const n = undos.length, rest = cfList(vault).length;
  toast("Resolved " + (n === 1 ? "1 conflict" : n + " conflicts") + " where nothing would be lost." + (rest ? " " + rest + (rest === 1 ? " needs" : " need") + " your choice." : ""), { label: "Undo", go: () => cfUndo(vault, undos) });
}

function cfClick(act, el) {
  if (act === "cf-resolve") return cfResolve(el.dataset.copy);
  if (act === "cf-all") return cfAll();
  if (act === "cf-close") {
    CF.open = null;
    return draw();
  }
  if (act === "cf-fold") {
    CF.folded[el.dataset.i] = true;
    return draw();
  }
  if (act === "cf-tick") {
    const t = CF.picks[+el.dataset.k];
    if (t) t[el.dataset.side] = !t[el.dataset.side];
    return draw();
  }
  if (act === "cf-keep") return cfKeep(el.dataset.keep);
}
