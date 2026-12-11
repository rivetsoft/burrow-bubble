"use strict";
// Notes' folders: a vault's notes as a tree of folders, as Rivet Notes shows them on a computer.
// A wide window shows the tree, with folders that open and close; a phone shows one folder at a
// time, with the folders above it as a trail to go back up. Each folder says how many notes are
// in it, and the folder last shown and those left open are kept on this device for each vault.
// New notes and folders go in the folder shown. A note or a folder can be renamed, moved (dragged
// onto a folder in a wide window, or with Move To) and deleted, with Undo; the server does it file
// by file, so Rivet Notes on a computer gets the same change when it syncs. A vault's folders are
// only where its files are, so a new folder stays on this device until a note is put in it.

const TREE = "burrow-bubble-tree";
const FT = { places: null, drag: null, shown: "" };

// This vault's place: { folder, open: [folders], made: [new folders with nothing in them yet] }.
function ftPlace(vault) {
  vault = vault || S.vault;
  if (!FT.places) FT.places = recall(TREE) || {};
  if (!FT.places[vault]) FT.places[vault] = { folder: "", open: [], made: [] };
  return FT.places[vault];
}
const ftKeep = () => remember(TREE, FT.places);

const ftParent = (p) => (p.includes("/") ? p.slice(0, p.lastIndexOf("/")) : "");
const ftName = (p) => p.slice(p.lastIndexOf("/") + 1);
const ftMayChange = () => !readOnly(S.vault) && !(vaultOf(S.vault) || {}).memories;

// The vault's folders and notes as a tree: { path, name, folders: [], notes: [], count }.
function ftTree(notes, made) {
  const root = { path: "", name: "", folders: [], notes: [], count: 0 };
  const at = { "": root };
  const folder = (path) => {
    if (at[path]) return at[path];
    const f = { path, name: ftName(path), folders: [], notes: [], count: 0 };
    at[path] = f;
    folder(ftParent(path)).folders.push(f);
    return f;
  };
  for (const p of made) folder(p);
  for (const n of notes) {
    let f = folder(ftParent(n.path));
    f.notes.push(n);
    for (let p = f.path; ; p = ftParent(p)) {
      at[p].count++;
      if (!p) break;
    }
  }
  const order = (f) => {
    f.folders.sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
    f.notes.sort((a, b) => a.title.toLowerCase().localeCompare(b.title.toLowerCase()) || a.path.localeCompare(b.path));
    f.folders.forEach(order);
  };
  order(root);
  return { root, at };
}

// The tree for the vault open, its new folders kept only while they're still empty.
function ftTreeNow() {
  const list = S.notes.lists[S.vault] || [];
  const place = ftPlace();
  const has = (f) => list.some((n) => n.path.startsWith(f + "/"));
  const made = place.made.filter((f) => !has(f));
  if (made.length !== place.made.length) (place.made = made), ftKeep();
  const tree = ftTree(list, made);
  // The folder kept, or the nearest one above it while the list doesn't have it (yet).
  let shown = place.folder;
  while (!tree.at[shown]) shown = ftParent(shown);
  FT.shown = shown;
  return tree;
}

const countWords = (n) => (n === 1 ? "1 note" : n + " notes");

function ftMore(kind, path, name) {
  return ftMayChange() ? '<button class="btn ghost icon ft-more" data-act="ft-more" data-kind="' + kind + '" data-path="' + esc(path) + '" aria-label="More for ' + esc(name) + '" title="Rename, Move or Delete" aria-haspopup="dialog">' + I("more", "sm") + "</button>" : "";
}

function ftNote(n, depth) {
  const open = S.wide && S.note && S.note.vault === S.vault && S.note.path === n.path;
  const tags = (n.tags || []).slice(0, 3).map((t) => "#" + t).join(" ");
  const line = n.snippet || (tags ? "" : "Empty");
  return (
    '<div class="ft-row d' + Math.min(depth, 8) + '"' + (ftMayChange() && S.wide ? ' draggable="true"' : "") + ' data-kind="note" data-path="' + esc(n.path) + '">' +
    '<button class="nrow" data-act="note" data-path="' + esc(n.path) + '" aria-current="' + Boolean(open) + '">' + I("note", "sm") + '<span class="nbody"><span class="nline"><span class="ttl ell">' + esc(n.title) + "</span>" + (n.open_tasks ? '<span class="ntasks" title="' + (n.open_tasks === 1 ? "1 open todo" : n.open_tasks + " open todos") + '">' + I("check", "sm") + n.open_tasks + "</span>" : "") + lkChip(n) + cfMark(n.path) + '</span><span class="sub ell">' + (tags ? '<span class="ntag">' + esc(tags) + "</span> " : "") + esc(cfSub(n.path) || line) + "</span></span></button>" +
    ftMore("note", n.path, n.title) + "</div>"
  );
}

function ftFolderRow(f, depth, open) {
  const here = FT.shown === f.path;
  const icon = S.wide ? '<span class="ft-chev' + (open ? " open" : "") + '">' + I("next", "sm") + "</span>" + I("folder", "sm") : I("folder", "sm");
  return (
    '<div class="ft-row ft-folder d' + Math.min(depth, 8) + '"' + (ftMayChange() && S.wide ? ' draggable="true"' : "") + ' data-kind="folder" data-path="' + esc(f.path) + '">' +
    '<button class="nrow" data-act="ft-folder" data-path="' + esc(f.path) + '"' + (S.wide ? ' aria-expanded="' + open + '"' : "") + ' aria-current="' + (S.wide && here) + '">' + icon + '<span class="nbody"><span class="nline"><span class="ttl ell">' + esc(f.name) + "</span>" + (cfIn(f.path) ? '<span class="cf-dot" title="Has notes changed on two devices">' + I("warn", "sm") + "</span>" : "") + '<span class="sub tnum ft-count" title="' + countWords(f.count) + '">' + f.count + "</span></span></span>" + (S.wide ? "" : '<span class="ft-go">' + I("next", "sm") + "</span>") + "</button>" +
    ftMore("folder", f.path, f.name) + "</div>"
  );
}

// A wide window's tree: each folder, then what's in it while it's open.
function ftWide(f, depth) {
  const open = ftPlace().open;
  let h = "";
  for (const sub of f.folders) {
    const on = open.includes(sub.path);
    h += ftFolderRow(sub, depth, on);
    if (on) h += ftWide(sub, depth + 1);
  }
  for (const n of f.notes) h += ftNote(n, depth);
  return h;
}

// A phone's trail: the vault, then each folder down to the one shown.
function ftTrail() {
  const folder = FT.shown;
  if (!folder) return "";
  let h = '<nav class="ft-trail" aria-label="Folders"><button class="ft-crumb" data-act="ft-go" data-path="" data-drop="">' + esc(vaultName(S.vault)) + "</button>";
  const parts = folder.split("/");
  parts.forEach((p, k) => {
    const path = parts.slice(0, k + 1).join("/");
    h += '<span class="ft-sep" aria-hidden="true">' + I("next", "xs") + "</span>" + (k === parts.length - 1 ? '<span class="ft-crumb here" aria-current="page">' + esc(p) + "</span>" : '<button class="ft-crumb" data-act="ft-go" data-path="' + esc(path) + '">' + esc(p) + "</button>");
  });
  return h + "</nav>";
}

// The folder new notes and folders go in: the one shown.
function ftFolder() {
  if (S.notes.lists[S.vault]) ftTreeNow();
  else FT.shown = "";
  return FT.shown;
}

// The folder tree, or what's in the folder shown on a phone.
function notesTree() {
  const list = S.notes.lists[S.vault];
  FT.shown = "";
  if (!list) return '<div class="empty"><div class="spin"></div></div>';
  const { root, at } = ftTreeNow();
  if (!list.length && !root.folders.length) return '<div class="empty"><div class="big-ic">' + I("note") + '</div><div class="ttl">No notes yet</div><p class="muted">Notes in this vault show here. Add one with +.</p></div>';
  if (S.wide) return '<div class="ft" role="tree" aria-label="' + esc(vaultName(S.vault)) + '">' + ftWide(root, 0) + '</div><div class="gap"></div>';
  const f = at[FT.shown];
  let h = "";
  for (const sub of f.folders) h += ftFolderRow(sub, 0, false);
  for (const n of f.notes) h += ftNote(n, 0);
  if (!h) h = '<div class="empty"><div class="big-ic">' + I("folder") + '</div><div class="ttl">Nothing in this folder yet</div><p class="muted">Add a note here with +.</p></div>';
  return '<div class="ft">' + h + '</div><div class="gap"></div>';
}

// A wide window's line over the tree saying which folder new notes go in, when it isn't the top.
function ftHere() {
  const folder = FT.shown;
  if (!folder || !S.wide || S.noteQuery.trim()) return "";
  return '<div class="ft-here"><span class="muted ell grow">New notes go in ' + esc(folder) + '</span><button class="btn ghost" data-act="ft-go" data-path="">Top of the Vault</button></div>';
}

// --- Changes: new folder, rename, move, delete ---------------------------------------------

async function ftSend(what, body) {
  return api("POST", vaultUrl(S.vault) + "/" + what, body);
}

// Opens the note again at its new place when it moved, or closes it when it was deleted.
function ftFollow(moved) {
  if (!S.note || S.note.vault !== S.vault) return;
  const m = moved.find((x) => x.from === S.note.path);
  if (m) {
    delete S.notes.texts[S.vault + "/" + S.note.path];
    openNote(S.vault, m.to);
  }
}

// A folder made here with nothing in it yet, which only this device knows.
const ftOnlyHere = (path) => ftPlace().made.includes(path) && !(S.notes.lists[S.vault] || []).some((n) => n.path.startsWith(path + "/"));

async function ftMove(from, to) {
  if (from === to) return;
  if (ftOnlyHere(from)) {
    const place = ftPlace();
    const re = (p) => (p === from ? to : p.startsWith(from + "/") ? to + p.slice(from.length) : p);
    place.made = place.made.map(re);
    place.folder = re(place.folder);
    ftKeep();
    return draw();
  }
  try {
    edFlush();
    const got = await ftSend("move", { from, to });
    const place = ftPlace();
    const re = (p) => (p === from ? to : p.startsWith(from + "/") ? to + p.slice(from.length) : p);
    place.open = place.open.map(re);
    place.made = place.made.map(re);
    place.folder = re(place.folder);
    ftKeep();
    ftFollow(got.moved);
    await loadNotes();
    draw();
    toast("Moved to " + (ftParent(to) || "the top of the vault") + ".", { label: "Undo", go: () => ftMove(to, from) });
  } catch (e) {
    toast(e.message);
  }
}

async function ftDelete(kind, path) {
  if (kind === "folder" && ftOnlyHere(path)) {
    const place = ftPlace();
    place.made = place.made.filter((p) => p !== path && !p.startsWith(path + "/"));
    if (place.folder === path || place.folder.startsWith(path + "/")) place.folder = ftParent(path);
    ftKeep();
    return draw();
  }
  try {
    edFlush();
    const vault = S.vault;
    const got = await ftSend("remove", { path });
    if (S.note && S.note.vault === vault && (S.note.path === path || S.note.path.startsWith(path + "/"))) S.note = null;
    await loadNotes();
    draw();
    toast((kind === "folder" ? "Folder " : "Note ") + ftName(path).replace(/\.md$/, "") + " deleted.", {
      label: "Undo",
      go: async () => {
        try {
          await api("POST", vaultUrl(vault) + "/restore", { items: got.undo });
        } catch (e) {
          toast(e.message);
        }
        await loadNotes().catch(() => {});
        draw();
      },
    });
  } catch (e) {
    toast(e.message);
  }
}

async function ftRename(kind, path) {
  const was = ftName(path).replace(kind === "note" ? /\.md$/ : /$^/, "");
  const name = await askText(kind === "note" ? "Rename note" : "Rename folder", "Name", was, "Rename");
  if (name == null) return;
  const clean = name.trim().replace(/[\/\\]/g, " ").replace(/^\.+/, "").trim();
  if (!clean || clean === was) return;
  const dir = ftParent(path);
  const to = (dir ? dir + "/" : "") + clean + (kind === "note" ? ".md" : "");
  return ftMove(path, to);
}

async function ftNewFolder() {
  const name = await askText("New folder", "Name", "", "Make Folder", "It's kept on this device until a note is in it, then it syncs.");
  if (name == null) return;
  const clean = name.trim().replace(/[\/\\]/g, " ").replace(/^\.+/, "").trim();
  if (!clean) return;
  const place = ftPlace();
  const here = ftFolder();
  const path = (here ? here + "/" : "") + clean;
  if (!place.made.includes(path)) place.made.push(path);
  if (here && !place.open.includes(here)) place.open.push(here);
  place.folder = path;
  ftKeep();
  draw();
}

// A sheet of choices for a note or a folder: Rename, Move To and Delete.
function ftActions(kind, path) {
  const wrap = document.createElement("div");
  wrap.className = "sheet-wrap" + (S.wide ? " rv-dialog" : "");
  const name = ftName(path).replace(/\.md$/, "");
  wrap.innerHTML =
    '<div class="sheet ft-acts" role="dialog" aria-modal="true" aria-labelledby="ft-acts-h">' + (S.wide ? "" : '<div class="grab"></div>') + '<h2 id="ft-acts-h" class="ell">' + esc(name) + "</h2>" +
    '<button class="btn ghost" data-go="rename">' + I("edit", "sm") + "Rename…</button>" +
    '<button class="btn ghost" data-go="move">' + I("folder", "sm") + "Move To…</button>" +
    '<button class="btn dangertext" data-go="delete">' + I("trash", "sm") + (kind === "folder" ? "Delete Folder" : "Delete Note") + "</button>" +
    '<button class="btn ghost" data-go="">Cancel</button></div>';
  const end = () => wrap.remove();
  wrap.addEventListener("click", (e) => {
    const b = e.target.closest("[data-go]");
    if (e.target !== wrap && !b) return;
    end();
    const go = b ? b.dataset.go : "";
    if (go === "rename") ftRename(kind, path);
    if (go === "move") ftMoveTo(kind, path);
    if (go === "delete") ftDelete(kind, path);
  });
  wrap.addEventListener("keydown", (e) => e.key === "Escape" && end());
  document.body.append(wrap);
  wrap.querySelector("[data-go]").focus();
}

// Move To: every folder it can go in, the top of the vault first.
function ftMoveTo(kind, path) {
  const { root } = ftTreeNow();
  const here = ftParent(path);
  const rows = [];
  const walk = (f, depth) => {
    if (kind === "folder" && (f.path === path || f.path.startsWith(path + "/"))) return;
    rows.push('<button class="nrow ft-dest d' + Math.min(depth, 8) + '" data-to="' + esc(f.path) + '"' + (f.path === here ? ' disabled aria-current="true"' : "") + ">" + I("folder", "sm") + '<span class="ell grow">' + esc(f.path ? f.name : "Top of the vault") + "</span>" + (f.path === here ? '<span class="sub">Here now</span>' : "") + "</button>");
    for (const s of f.folders) walk(s, depth + 1);
  };
  walk(root, 0);
  const wrap = document.createElement("div");
  wrap.className = "sheet-wrap" + (S.wide ? " rv-dialog" : "");
  wrap.innerHTML = '<div class="sheet ft-move" role="dialog" aria-modal="true" aria-labelledby="ft-move-h">' + (S.wide ? "" : '<div class="grab"></div>') + '<h2 id="ft-move-h">Move ' + esc(ftName(path).replace(/\.md$/, "")) + ' to</h2><div class="ft-dests">' + rows.join("") + '</div><div class="acts"><button class="btn ghost" data-to-cancel>Cancel</button></div></div>';
  const end = () => wrap.remove();
  wrap.addEventListener("click", (e) => {
    const b = e.target.closest("[data-to]");
    if (b && !b.disabled) {
      end();
      return ftMove(path, (b.dataset.to ? b.dataset.to + "/" : "") + ftName(path));
    }
    if (e.target === wrap || e.target.closest("[data-to-cancel]")) end();
  });
  wrap.addEventListener("keydown", (e) => e.key === "Escape" && end());
  document.body.append(wrap);
  (wrap.querySelector("[data-to]:not([disabled])") || wrap.querySelector("button")).focus();
}

function ftClick(act, el) {
  const place = ftPlace();
  if (act === "ft-folder") {
    const p = el.dataset.path;
    if (S.wide) {
      const open = place.open.includes(p);
      place.open = open ? place.open.filter((x) => x !== p && !x.startsWith(p + "/")) : place.open.concat(p);
      place.folder = open ? ftParent(p) : p;
    } else place.folder = p;
    ftKeep();
    return draw();
  }
  if (act === "ft-go") {
    place.folder = el.dataset.path;
    ftKeep();
    return draw();
  }
  if (act === "ft-more") return ftActions(el.dataset.kind, el.dataset.path);
  if (act === "ft-new-folder") return ftNewFolder();
}

// Dragging a note or a folder onto a folder, or onto the space under the tree for the top.
const ftDropAt = (e) => {
  const row = e.target.closest && e.target.closest(".ft-folder, .ft-crumb[data-drop], #notes");
  if (!row) return null;
  return row.id === "notes" ? "" : row.dataset.path != null ? row.dataset.path : null;
};
document.addEventListener("dragstart", (e) => {
  const row = e.target.closest && e.target.closest(".ft-row[draggable]");
  if (!row) return;
  FT.drag = { kind: row.dataset.kind, path: row.dataset.path };
  row.classList.add("dragging");
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", ftName(row.dataset.path));
});
document.addEventListener("dragend", () => {
  FT.drag = null;
  for (const el of document.querySelectorAll(".ft-row.dragging, .ft-over")) el.classList.remove("dragging", "ft-over");
});
document.addEventListener("dragover", (e) => {
  if (!FT.drag) return;
  const to = ftDropAt(e);
  if (to == null || to === ftParent(FT.drag.path) || (FT.drag.kind === "folder" && (to === FT.drag.path || to.startsWith(FT.drag.path + "/")))) return;
  e.preventDefault();
  const el = e.target.closest(".ft-folder") || document.getElementById("notes");
  for (const c of document.querySelectorAll(".ft-over")) if (c !== el) c.classList.remove("ft-over");
  el.classList.add("ft-over");
});
document.addEventListener("drop", (e) => {
  if (!FT.drag) return;
  const to = ftDropAt(e);
  const d = FT.drag;
  FT.drag = null;
  for (const el of document.querySelectorAll(".ft-over")) el.classList.remove("ft-over");
  if (to == null) return;
  e.preventDefault();
  if (to !== ftParent(d.path)) ftMove(d.path, (to ? to + "/" : "") + ftName(d.path));
});
