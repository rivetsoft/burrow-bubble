"use strict";
// Sharing a note by link: the Share button in the note's header opens a panel (a sheet on a phone,
// a panel at the right of a wide window) that turns the link on and off, copies it, sets how long
// it works and makes a new one. The server keeps the links (/api/v1/note-links); the page anyone
// with the link opens is the server's own (/s/…), not this app.

const LK = {
  data: null, // the server's answer: links, address, may_share
  panel: null, // the open panel's element
  note: null, // the note it's for: { vault, path }
  busy: false,
  error: "",
  copied: false,
};

const LK_DAYS = [[0, "Never"], [1, "In 1 day"], [7, "In 7 days"], [30, "In 30 days"]];

// Whether this device can share the note open in a vault by link: a paired computer, in a vault
// of the person's own (not one shared with them, not Rivet memories).
const lkMay = (key) => {
  const v = key && vaultOf(key);
  return Boolean(v && S.me && S.me.device.scope === "full" && !guest() && !v.share && !v.memories && !v.read_only);
};

async function lkLoad() {
  LK.data = await api("GET", "/api/v1/note-links");
  return LK.data;
}

const lkOf = (n) => n && LK.data && LK.data.links.find((l) => l.vault === n.vault && l.path === n.path);

function lkOpen() {
  const n = S.note;
  if (!n || !lkMay(n.vault)) return;
  if (LK.panel) lkClose();
  const wrap = document.createElement("div");
  wrap.className = "sheet-wrap bd-wrap lk-wrap";
  wrap.innerHTML = '<section class="bd-panel lk-panel" role="dialog" aria-modal="true" aria-labelledby="lk-h"></section>';
  LK.panel = wrap.firstChild;
  LK.note = { vault: n.vault, path: n.path, title: noteTitle(n) };
  LK.error = "";
  LK.copied = false;
  bdLayer(wrap, lkClose);
  wrap.addEventListener("click", (e) => {
    const b = e.target.closest("[data-lk]");
    if (b) lkAct(b.dataset.lk);
  });
  wrap.addEventListener("change", (e) => {
    if (e.target.id === "lk-days") lkSet({ days: Number(e.target.value) });
  });
  lkDraw();
  lkLoad().then(lkDraw, (e) => ((LK.error = e.message), lkDraw()));
}

function lkClose() {
  if (!LK.panel) return;
  const wrap = LK.panel.parentNode;
  LK.panel = null;
  bdUnlayer(wrap);
  const back = document.querySelector('[data-act="note-share"]');
  if (back) back.focus();
}

function lkDate(at) {
  return new Date(at * 1000).toLocaleDateString([], { month: "long", day: "numeric", hour: "numeric", minute: "2-digit" });
}

function lkDraw() {
  if (!LK.panel) return;
  const link = lkOf(LK.note);
  const on = Boolean(link);
  let h = '<div class="lk-top"><h2 id="lk-h">Share note</h2><button type="button" class="btn ghost icon" data-lk="close" aria-label="Close" title="Close">' + I("close") + "</button></div>";
  h += '<p class="muted lk-note ell">' + esc(LK.note.title) + "</p>";
  if (!LK.data && !LK.error) return (LK.panel.innerHTML = h + '<div class="empty"><div class="spin"></div></div>');
  h += '<div class="setrow"><div class="grow"><div class="ttl">Share by link</div><div class="sub">Anyone with the link can read this note, but not change it.</div></div><button type="button" class="switch" role="switch" data-lk="toggle" aria-checked="' + on + '" aria-label="Share by link"' + (LK.busy ? " disabled" : "") + "><span></span></button></div>";
  if (on) {
    h += '<div class="lk-url"><input class="input" id="lk-url" readonly value="' + esc(link.url) + '" aria-label="Link"><button type="button" class="btn accent" data-lk="copy">' + I(LK.copied ? "check" : "copy") + (LK.copied ? "Copied" : "Copy Link") + "</button></div>";
    const days = link.expires == null ? 0 : null;
    h += '<label class="field lk-days"><span>Link expires</span><select class="input" id="lk-days"' + (LK.busy ? " disabled" : "") + ">" + LK_DAYS.map(([d, label]) => '<option value="' + d + '"' + (d === days ? " selected" : "") + ">" + label + "</option>").join("") + (days == null ? '<option value="" selected hidden>' + esc(lkDate(link.expires)) + "</option>" : "") + "</select></label>";
    if (link.expires != null) h += '<p class="hint">Stops working ' + esc(lkDate(link.expires)) + ".</p>";
    h += '<div class="lk-new"><button type="button" class="btn ghost" data-lk="regenerate"' + (LK.busy ? " disabled" : "") + ">" + I("refresh") + 'New Link</button><p class="hint">The old link stops working.</p></div>';
  }
  const a = LK.data && LK.data.address;
  if (a && !a.https) h += '<div class="banner lk-warn" role="note">' + I("warn") + '<div class="grow">This server\'s address doesn\'t use https, so the note can be read on its way to whoever opens it. Set up https before sharing.</div></div>';
  else if (a && !a.public) h += '<div class="banner lk-warn" role="note">' + I("warn") + '<div class="grow">Only devices that can reach this server\'s address, such as those on your network, can open the link.</div></div>';
  if (LK.error) h += '<p class="lk-error" role="alert">' + esc(LK.error) + "</p>";
  const focus = document.activeElement && document.activeElement.dataset ? document.activeElement.dataset.lk || document.activeElement.id : "";
  LK.panel.innerHTML = h;
  const back = focus && (LK.panel.querySelector('[data-lk="' + focus + '"]') || document.getElementById(focus));
  (back || LK.panel.querySelector('[data-lk="toggle"]') || LK.panel.querySelector('[data-lk="close"]')).focus();
}

async function lkRun(work) {
  LK.busy = true;
  LK.error = "";
  lkDraw();
  try {
    await work();
    await lkLoad();
  } catch (e) {
    LK.error = e.message;
  }
  LK.busy = false;
  lkDraw();
  lkMark();
}

const lkSet = (change) => {
  const link = lkOf(LK.note);
  if (link) lkRun(() => api("PATCH", "/api/v1/note-links/" + encodeURIComponent(link.id), change));
};

function lkAct(k) {
  const link = lkOf(LK.note);
  if (k === "close") return lkClose();
  if (k === "toggle" && !LK.busy) return lkRun(() => (link ? api("DELETE", "/api/v1/note-links/" + encodeURIComponent(link.id)) : api("POST", "/api/v1/note-links", { vault: LK.note.vault, path: LK.note.path, days: 0 })));
  if (k === "regenerate" && !LK.busy) return lkSet({ regenerate: true });
  if (k === "copy" && link) {
    const done = () => ((LK.copied = true), lkDraw(), setTimeout(() => ((LK.copied = false), lkDraw()), 2000));
    if (navigator.clipboard) return navigator.clipboard.writeText(link.url).then(done, () => lkSelect());
    return lkSelect();
  }
}

// With no clipboard (a page served over plain http), the link is selected to copy by hand.
function lkSelect() {
  const f = document.getElementById("lk-url");
  if (f) f.select();
  toast("Press Ctrl+C to copy the link.");
}

// The notes list's Shared marker follows the change without reading the list again.
function lkMark() {
  const list = LK.note && S.notes.lists[LK.note.vault];
  const n = list && list.find((x) => x.path === LK.note.path);
  if (!n) return;
  n.link = Boolean(lkOf(LK.note));
  draw();
}

// The marker in a notes list row.
const lkChip = (n) => (n.link ? '<span class="chip accent nshared" title="Anyone with the link can read it">' + I("link", "sm") + "Shared</span>" : "");
