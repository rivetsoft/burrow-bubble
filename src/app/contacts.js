"use strict";
// Contacts: the person's address books on the server, and those shared with them, as /dav keeps
// them for phones and other contacts apps. A contact is its vCard text: the page reads the lines
// it shows and, on a change, writes back only those, so every other line another app put in the
// card stays as it was. A save names the version it was read at, so a change made on another
// device since is never overwritten.

const CONTACTS = "rivet-cloud-contacts";
// The tab's own state: what's typed in the search, the contact open ("book/item"), the one being
// changed or added, and whether a save is on its way.
const CT = { query: "", open: null, edit: null, busy: false };

async function loadContacts() {
  S.contacts = await api("GET", "/api/v1/contacts");
  remember(CONTACTS, S.contacts);
  if (CT.open && !ctFind(CT.open)) CT.open = null;
}

// --- vCards ------------------------------------------------------------------------------------

// A card's lines, each as written (orig, folded) and unfolded, with its name, parameters and value.
function vLines(text) {
  return String(text || "")
    .split(/\r?\n(?![ \t])/)
    .map((orig) => {
      const raw = orig.replace(/\r?\n[ \t]/g, "");
      let q = false, at = raw.length;
      for (let i = 0; i < raw.length; i++) {
        if (raw[i] === '"') q = !q;
        else if (raw[i] === ":" && !q) {
          at = i;
          break;
        }
      }
      const parts = raw.slice(0, at).split(";");
      return { orig, raw, name: parts[0].replace(/^[^.]*\./, "").toUpperCase(), params: parts.slice(1), value: raw.slice(at + 1) };
    })
    .filter((l) => l.raw.length);
}
const vText = (v) => v.replace(/\\([nN])/g, "\n").replace(/\\(.)/g, "$1");
const vEsc = (v) => v.replace(/\\/g, "\\\\").replace(/\n/g, "\\n").replace(/([,;])/g, "\\$1");
const vSplit = (v) => v.split(/(?<!\\);/);
// A line's types, from TYPE=work,voice or a vCard 2.1 bare ;WORK.
const vTypes = (l) => l.params.flatMap((p) => (/^type=/i.test(p) ? p.slice(5).replace(/"/g, "").split(",") : p.includes("=") ? [] : [p])).map((t) => t.toLowerCase());
const vHead = (l) => l.raw.slice(0, l.raw.length - l.value.length - 1);

const PHONE_KINDS = [["cell", "Mobile"], ["home", "Home"], ["work", "Work"], ["other", "Other"]];
const EMAIL_KINDS = [["home", "Home"], ["work", "Work"], ["other", "Other"]];
const kindOf = (l, kinds) => (kinds.find(([k]) => vTypes(l).includes(k)) || kinds[kinds.length - 1])[0];
const kindName = (kinds, k) => (kinds.find((x) => x[0] === k) || kinds[kinds.length - 1])[1];

// What the page shows and changes of a card. Phones and emails keep the line each came from.
function vRead(text) {
  const lines = vLines(text);
  const one = (n) => lines.find((l) => l.name === n);
  const fn = one("FN"), n = one("N"), org = one("ORG"), bday = one("BDAY"), note = one("NOTE"), title = one("TITLE");
  let name = fn ? vText(fn.value).trim() : "";
  if (!name && n) name = ((p) => [p[3], p[1], p[2], p[0], p[4]].filter(Boolean).join(" "))(vSplit(n.value).map(vText)).trim();
  const day = bday ? bday.value.trim() : "";
  return {
    name,
    org: org ? vText(vSplit(org.value)[0]).trim() : "",
    title: title ? vText(title.value).trim() : "",
    phones: lines.filter((l) => l.name === "TEL").map((l) => ({ line: l.raw, value: vText(l.value).replace(/^tel:/i, "").trim(), kind: kindOf(l, PHONE_KINDS) })),
    emails: lines.filter((l) => l.name === "EMAIL").map((l) => ({ line: l.raw, value: vText(l.value).replace(/^mailto:/i, "").trim(), kind: kindOf(l, EMAIL_KINDS) })),
    urls: lines.filter((l) => l.name === "URL").map((l) => vText(l.value).trim()),
    addresses: lines.filter((l) => l.name === "ADR").map((l) => vSplit(l.value).slice(2).map((s) => vText(s).trim()).filter(Boolean).join(", ")).filter(Boolean),
    birthday: /^\d{4}-?\d{2}-?\d{2}/.test(day) ? day.replace(/^(\d{4})-?(\d{2})-?(\d{2}).*/, "$1-$2-$3") : "",
    note: note ? vText(note.value) : "",
  };
}

// A new line as a vCard wants it: folded at 75 bytes, never inside a character.
function vFold(line) {
  const enc = new TextEncoder();
  const out = [];
  let cur = "", size = 0;
  for (const ch of line) {
    const n = enc.encode(ch).length;
    if (size + n > (out.length ? 74 : 75)) {
      out.push(cur);
      cur = "";
      size = 0;
    }
    cur += ch;
    size += n;
  }
  out.push(cur);
  return out.join("\r\n ");
}

// The card with what the form changed. Every line the form didn't change is written back as it
// was, folds and all, in its place.
function vWrite(text, was, now) {
  const eol = text.includes("\r\n") || !text.includes("\n") ? "\r\n" : "\n";
  const lines = vLines(text);
  const old = vRead(text);
  const retype = (head, kind) => head.split(";").filter((p, i) => i === 0 || (p.includes("=") && !/^type=/i.test(p))).concat(kind === "other" ? [] : ["TYPE=" + kind]).join(";");
  const reach = (name, list, olds) =>
    list
      .filter((x) => x.value.trim())
      .map((x) => {
        const o = x.line && olds.find((y) => y.line === x.line);
        const at = o && lines.find((l) => l.raw === x.line);
        if (o && o.value === x.value.trim() && o.kind === x.kind) return at.orig;
        const prefix = at && /^(tel|mailto):/i.test(at.value) ? at.value.slice(0, at.value.indexOf(":") + 1) : "";
        return vFold(retype(at ? vHead(at) : name, x.kind) + ":" + prefix + vEsc(x.value.trim()));
      });
  const groups = { TEL: reach("TEL", now.phones, old.phones), EMAIL: reach("EMAIL", now.emails, old.emails) };
  const changed = (k) => (was[k] || "") !== (now[k] || "");
  const words = now.name.trim().split(/\s+/);
  const last = words.length > 1 ? words.pop() : "";
  // A field the form changed: its new value, or "" to leave it out. N stays, as vCard 3.0 needs it.
  const fields = {
    FN: changed("name") && vEsc(now.name.trim()),
    N: changed("name") && vEsc(last) + ";" + vEsc(words.join(" ")) + ";;;",
    ORG: changed("org") && vEsc(now.org.trim()),
    BDAY: changed("birthday") && now.birthday,
    NOTE: changed("note") && vEsc(now.note.replace(/\s+$/, "")),
  };
  const out = [], done = {};
  const flush = (k) => {
    if (!done[k]) out.push(...groups[k]);
    done[k] = true;
  };
  for (const l of lines) {
    if (l.name === "TEL" || l.name === "EMAIL") {
      flush(l.name);
      continue;
    }
    if (l.name === "END") {
      flush("TEL");
      flush("EMAIL");
      for (const [k, v] of Object.entries(fields)) if (v && !lines.some((x) => x.name === k)) out.push(vFold(k + ":" + v));
    }
    const v = fields[l.name];
    if (v === undefined || v === false) out.push(l.orig);
    else if (v) out.push(vFold(vHead(l) + ":" + (l.name === "ORG" ? [v, ...vSplit(l.value).slice(1)].join(";") : v)));
  }
  return out.join(eol) + eol;
}

function vNew(now) {
  const uid = crypto.randomUUID();
  return { uid, text: vWrite("BEGIN:VCARD\r\nVERSION:3.0\r\nPRODID:-//Rivet//Rivet Cloud//EN\r\nUID:" + uid + "\r\nEND:VCARD\r\n", {}, now) };
}

// --- The tab -------------------------------------------------------------------------------------

const ctKey = (c) => c.book + "/" + c.item;
const ctBooks = () => (S.contacts && S.contacts.books) || [];
const ctBook = (id) => ctBooks().find((b) => b.id === id);
const ctWritable = () => ctBooks().filter((b) => !b.read_only);
function ctFind(key) {
  const c = S.contacts && S.contacts.cards.find((c) => ctKey(c) === key);
  return c ? Object.assign({ shown: vRead(c.text) }, c) : null;
}
const ctName = (v) => v.name || v.org || (v.emails[0] && v.emails[0].value) || (v.phones[0] && v.phones[0].value) || "No name";
const ctInitials = (v) => (v.name || v.org || "").split(/\s+/).filter((w) => /\p{L}/u.test(w)).slice(0, 2).map((w) => [...w][0].toUpperCase()).join("") || "#";
const ctBookLine = (b) => (b.shared_by ? "Shared by " + b.shared_by + (b.read_only ? ", read only" : "") : b.ai === false ? "Hidden from AI" : "");

function contactsScreen() {
  const open = !CT.edit && CT.open ? ctFind(CT.open) : null;
  const pane = CT.edit ? ctForm() : open ? ctView(open) : null;
  if (!S.wide) return pane || ctList();
  return '<div class="split"><aside class="pane side">' + ctList() + '</aside><section class="pane">' + (pane || emptyPane("people", "Choose a contact", "It opens here, to read or to change.")) + "</section></div>";
}

function ctList() {
  const n = S.contacts ? S.contacts.cards.length : 0;
  const add = ctWritable().length ? '<button class="btn ghost icon tall" data-act="ct-new" aria-label="New Contact" title="New Contact">' + I("plus") + "</button>" : "";
  return (
    bar("Contacts", S.contacts ? n + (n === 1 ? " contact" : " contacts") : "", add) +
    offlineBanner() +
    '<div class="search"><input id="ct-q" class="input" type="search" placeholder="Search contacts" aria-label="Search contacts" autocomplete="off" value="' + esc(CT.query) + '"></div>' +
    '<div class="scroll" id="contacts">' + ctRows() + "</div>"
  );
}

function ctRows() {
  if (!S.contacts) return '<div class="empty"><div class="spin"></div></div>';
  const q = CT.query.trim().toLowerCase();
  const digits = q.replace(/[^0-9]/g, "");
  const books = ctBooks();
  let h = "", shown = 0;
  books.forEach((b, bi) => {
    const cards = S.contacts.cards
      .filter((c) => c.book === b.id)
      .map((c) => Object.assign({ shown: vRead(c.text) }, c))
      .filter(({ shown: v }) => !q || [v.name, v.org, v.title, v.note, ...v.emails.map((e) => e.value)].join(" ").toLowerCase().includes(q) || (digits.length > 2 && v.phones.some((p) => p.value.replace(/[^0-9]/g, "").includes(digits))))
      .sort((x, y) => ctName(x.shown).localeCompare(ctName(y.shown)));
    if (!cards.length && (q || books.length > 1)) return;
    shown += cards.length;
    const line = ctBookLine(b);
    h += books.length > 1 || line ? '<div class="hd c' + (bi % 4) + '"><span class="t">' + esc(b.name) + '</span><span class="sub">' + (line ? esc(line) + " · " : "") + cards.length + "</span></div>" : '<div class="gap-s"></div>';
    h += '<div class="boxed">';
    for (const c of cards) {
      const v = c.shown;
      const sub = [v.name && v.org ? v.org : "", (v.phones[0] || v.emails[0] || {}).value].filter(Boolean).join(" · ");
      h += '<button class="item ct-row" data-act="ct-open" data-key="' + esc(ctKey(c)) + '" aria-current="' + (S.wide && CT.open === ctKey(c)) + '"><span class="ct-av" aria-hidden="true">' + esc(ctInitials(v)) + '</span><span class="grow"><span class="ttl ell block">' + esc(ctName(v)) + '</span><span class="sub ell block">' + esc(sub) + "</span></span></button>";
    }
    h += "</div>";
  });
  if (!shown && q) return '<div class="empty"><div class="ttl">No contacts match</div><p class="muted">Try other words, or clear the search.</p></div>';
  if (!shown && guest() && !ctWritable().length) return '<div class="empty"><div class="big-ic">' + I("people") + '</div><div class="ttl">No contacts yet</div><p class="muted">Address books people share with you show here.</p></div>';
  if (!shown) return '<div class="empty"><div class="big-ic">' + I("people") + '</div><div class="ttl">No contacts yet</div><p class="muted">Add one here, or sync your phone\'s contacts with Rivet Cloud.</p><button class="btn accent" data-act="ct-new">' + I("plus") + "New Contact</button></div>";
  return h + '<p class="muted foot">Your phone and other contacts apps sync these through Calendars and contacts in Preferences.</p><div class="gap"></div>';
}

function ctView(c) {
  const v = c.shown, b = ctBook(c.book) || {};
  const back = S.wide ? "" : '<button class="btn ghost icon tall back" data-act="ct-back" aria-label="Back">' + I("back") + "</button>";
  const change = b.read_only ? '<span class="chip">To read</span>' : '<button class="btn ghost" data-act="ct-edit">' + I("edit") + "Change</button>";
  const row = (icon, text, sub, href) => {
    const inner = I(icon) + '<span class="grow"><span class="ttl block ct-val">' + esc(text) + "</span>" + (sub ? '<span class="sub block">' + esc(sub) + "</span>" : "") + "</span>";
    return href ? '<a class="item ct-line" href="' + esc(href) + '">' + inner + "</a>" : '<div class="item ct-line">' + inner + "</div>";
  };
  const rows = [
    ...v.phones.map((p) => row("phone", p.value, kindName(PHONE_KINDS, p.kind), "tel:" + p.value.replace(/[^0-9+*#,;]/g, ""))),
    ...v.emails.map((e) => row("mail", e.value, kindName(EMAIL_KINDS, e.kind), "mailto:" + e.value)),
    ...v.urls.map((u) => row("globe", u, "Website", /^https?:\/\//i.test(u) ? u : "")),
    ...v.addresses.map((a) => row("pin", a, "Address")),
    ...(v.birthday ? [row("cal", new Date(v.birthday + "T12:00").toLocaleDateString([], { year: "numeric", month: "long", day: "numeric" }), "Birthday")] : []),
    ...(v.note ? [row("note", v.note, "Note")] : []),
  ];
  const from = b.shared_by ? b.name + ", shared by " + b.shared_by : b.name || "";
  return (
    '<header class="top">' + back + '<h1 class="titles"><span class="ell">' + esc(ctName(v)) + '</span><span class="muted ell">' + esc(from) + "</span></h1>" + change + "</header>" +
    offlineBanner() +
    '<div class="scroll" id="contact"><div class="ct-head"><span class="ct-av big" aria-hidden="true">' + esc(ctInitials(v)) + '</span><div class="ct-name">' + esc(ctName(v)) + "</div>" + (v.title || (v.org && v.name) ? '<div class="muted">' + esc([v.title, v.name ? v.org : ""].filter(Boolean).join(", ")) + "</div>" : "") + "</div>" +
    (rows.length ? '<div class="boxed">' + rows.join("") + "</div>" : '<p class="muted foot">No phone numbers or email addresses yet.</p>') +
    '<div class="gap"></div></div>'
  );
}

function ctForm() {
  const e = CT.edit;
  const field = (id, label, value, extra) => '<label class="field"><span>' + label + '</span><input class="input" id="' + id + '" value="' + esc(value) + '"' + (extra || "") + "></label>";
  const reach = (what, list, kinds, label, type) =>
    '<div class="field ct-reach"><span>' + label + "</span>" +
    list.map((x, i) => '<div class="ct-pair" data-' + what + '="' + i + '"><input class="input" aria-label="' + label + '" value="' + esc(x.value) + '" type="' + type + '" autocomplete="off"' + (type === "tel" ? ' inputmode="tel"' : ' autocapitalize="off" spellcheck="false"') + '><select class="input ct-kind" aria-label="Kind of ' + label.toLowerCase() + '">' + kinds.map(([k, n]) => '<option value="' + k + '"' + (k === x.kind ? " selected" : "") + ">" + n + "</option>").join("") + '</select><button type="button" class="btn ghost icon" data-act="ct-drop" data-what="' + what + '" data-i="' + i + '" aria-label="Remove ' + label + '">' + I("close") + "</button></div>").join("") +
    '<button type="button" class="btn ghost ct-more" data-act="ct-more" data-what="' + what + '">' + I("plus") + "Add " + label + "</button></div>";
  const books = ctWritable();
  const pick = !e.item && books.length > 1 ? '<label class="field"><span>Address book</span><select class="input" id="ct-book">' + books.map((b) => '<option value="' + esc(b.id) + '"' + (b.id === e.book ? " selected" : "") + ">" + esc(b.shared_by ? b.name + " (shared by " + b.shared_by + ")" : b.name) + "</option>").join("") + "</select></label>" : "";
  const back = S.wide ? "" : '<button class="btn ghost icon tall back" data-act="ct-cancel" aria-label="Back">' + I("back") + "</button>";
  return (
    bar(e.item ? "Change contact" : "New contact").replace('<header class="top">', '<header class="top">' + back) +
    offlineBanner() +
    '<div class="scroll"><form class="mform" id="ct-form" novalidate>' +
    field("ct-name", "Name", e.now.name, ' autocomplete="off"') +
    field("ct-org", "Organization", e.now.org, ' autocomplete="off"') +
    reach("phones", e.now.phones, PHONE_KINDS, "Phone", "tel") +
    reach("emails", e.now.emails, EMAIL_KINDS, "Email", "email") +
    field("ct-bday", "Birthday", e.now.birthday, ' type="date"') +
    '<label class="field"><span>Note</span><textarea class="input ct-note" id="ct-note" rows="3">' + esc(e.now.note) + "</textarea></label>" +
    pick +
    '<p class="err" id="ct-err" role="alert"' + (e.err ? "" : " hidden") + ">" + esc(e.err || "") + "</p>" +
    '<div class="ends"><button type="button" class="btn ghost" data-act="ct-cancel">Cancel</button><button class="btn accent"' + (CT.busy ? " disabled" : "") + (CT.busy ? ' aria-busy="true"' : "") + ">Save</button></div>" +
    "</form></div>"
  );
}

// What's in the form, kept in the state so a redraw or another phone row doesn't lose it.
function ctTake() {
  const e = CT.edit;
  if (!e || !$("#ct-form")) return;
  const pairs = (what) => [...app.querySelectorAll("[data-" + what + "]")].map((row) => ({ line: (e.now[what][+row.dataset[what]] || {}).line, value: row.querySelector("input").value, kind: row.querySelector("select").value }));
  e.now = { name: $("#ct-name").value, org: $("#ct-org").value, phones: pairs("phones"), emails: pairs("emails"), birthday: $("#ct-bday").value, note: $("#ct-note").value };
  if ($("#ct-book")) e.book = $("#ct-book").value;
}

function ctRedraw() {
  app.dataset.view = "";
  draw();
}

function ctOpenForm(key) {
  const c = key && ctFind(key);
  const books = ctWritable();
  const now = c ? structuredClone(c.shown) : { name: "", org: "", phones: [{ value: "", kind: "cell" }], emails: [{ value: "", kind: "home" }], birthday: "", note: "" };
  CT.edit = c ? { book: c.book, item: c.item, etag: c.etag, text: c.text, was: c.shown, now } : { book: (books.find((b) => !b.shared_by) || books[0] || {}).id, item: "", was: {}, now };
  ctRedraw();
  const first = $("#ct-name");
  if (first) first.focus();
}

async function ctSave() {
  ctTake();
  const e = CT.edit;
  const v = e.now;
  const fail = (text) => {
    e.err = text;
    ctRedraw();
  };
  if (!v.name.trim() && !v.org.trim() && !v.phones.some((p) => p.value.trim()) && !v.emails.some((x) => x.value.trim())) return fail("Type a name, a phone number or an email address.");
  if (CT.busy || !e.book) return;
  const made = e.item ? null : vNew(v);
  const item = e.item || made.uid + ".vcf";
  const text = made ? made.text : vWrite(e.text, e.was, v);
  e.err = "";
  CT.busy = true;
  ctRedraw();
  let res;
  try {
    res = await fetch("/api/v1/contacts/" + encodeURIComponent(e.book) + "/" + encodeURIComponent(item), { method: "PUT", credentials: "same-origin", headers: Object.assign({ "Content-Type": "text/vcard; charset=utf-8" }, e.item ? { "If-Match": e.etag } : { "If-None-Match": "*" }), body: text });
  } catch (err) {
    CT.busy = false;
    setOnline(false);
    return fail("Rivet Cloud isn't reachable, so the contact wasn't saved. Save again when it answers.");
  }
  CT.busy = false;
  setOnline(true);
  if (res.status === 412) {
    // Changed on another device since it was opened: the form now shows that version with what
    // was changed here on top, so saving again keeps both.
    await loadContacts().catch(() => {});
    const fresh = ctFind(e.book + "/" + item);
    if (!fresh) return fail("This contact was deleted on another device.");
    const now = {};
    for (const k of ["name", "org", "phones", "emails", "birthday", "note"]) now[k] = JSON.stringify(v[k]) === JSON.stringify(e.was[k]) ? fresh.shown[k] : v[k];
    Object.assign(e, { etag: fresh.etag, text: fresh.text, was: fresh.shown, now });
    return fail("This contact changed on another device. Its changes are in the form now: save again to keep both.");
  }
  if (!res.ok) {
    const body = await res.json().catch(() => ({}));
    return fail(body.error || "The server couldn't save the contact (" + res.status + ").");
  }
  CT.edit = null;
  CT.open = e.book + "/" + item;
  await loadContacts().catch((err) => toast(err.message));
  ctRedraw();
}

function ctClick(act, el) {
  if (act === "ct-open" || act === "ct-back") {
    CT.open = act === "ct-open" ? el.dataset.key : null;
    return ctRedraw();
  }
  if (act === "ct-new" || act === "ct-edit") return ctOpenForm(act === "ct-edit" ? CT.open : "");
  if (act === "ct-cancel") {
    CT.edit = null;
    return ctRedraw();
  }
  if (act !== "ct-more" && act !== "ct-drop") return;
  ctTake();
  const what = el.dataset.what;
  if (act === "ct-more") CT.edit.now[what].push({ value: "", kind: what === "phones" ? "cell" : "home" });
  else CT.edit.now[what].splice(+el.dataset.i, 1);
  ctRedraw();
  const rows = app.querySelectorAll("[data-" + what + "] input");
  if (act === "ct-more" && rows.length) rows[rows.length - 1].focus();
}
