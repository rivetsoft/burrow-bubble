"use strict";
// Home: the view the web app opens on, which gathers what matters today from every app that's
// on. A greeting, the day in up to four numbers, then a tile for each app that has something to
// show: what waits on the person, todos overdue and due today, today's and the next events, new
// replies and routines, the note last open and the notes changed last, bookmarks, and what's
// newly shared. The server's owner gets one quiet line about the server under them. A guest sees
// only what's shared with them. The server gathers the todos, notes and shares in one answer
// (/api/v1/home); the rest is what the other apps already read. Nothing here goes to a provider.

// When each conversation was last open on this device, to tell which have a new reply:
// { start, at: { conv: seconds } }. A conversation never opened here counts from start.
const SEEN = "burrow-bubble-seen";
// The shares this device has already shown as new, by id.
const SHARES_SEEN = "burrow-bubble-shares-seen";

const HM = { data: null, engines: null, seen: null, shares: null, kept: false };
// Reads what this device keeps, once.
function hmKept() {
  if (HM.kept) return;
  HM.kept = true;
  HM.seen = recall(SEEN);
  HM.shares = recall(SHARES_SEEN);
}

async function loadHome() {
  hmKept();
  if (!HM.seen) (HM.seen = { start: serverNow(), at: {} }), remember(SEEN, HM.seen);
  const quiet = (p) => p.catch((e) => { if (e.status === 401) throw e; });
  const jobs = [api("GET", "/api/v1/home?today=" + tdToday()).then((d) => {
    for (const t of d.todos) t.id = idOf(t.vault, t);
    HM.data = d;
    // Shares made before this device first opened Home aren't news.
    if (!HM.shares) (HM.shares = d.shared.map((s) => s.id)), remember(SHARES_SEEN, HM.shares);
  })];
  if (shown("calendar")) jobs.push(quiet(loadCalendar()));
  if (shown("bookmarks")) jobs.push(quiet(syncMarks()));
  if ((shown("todos") || shown("notes")) && !S.notes.vaults) jobs.push(quiet(loadVaults()));
  if (S.me.person.role === "owner") jobs.push(quiet(api("GET", "/api/v1/riveting/engines").then((e) => (HM.engines = e))));
  await Promise.all(jobs);
}

// --- New replies ----------------------------------------------------------------------------

const hmConvs = () => (S.ov ? rivets().filter((r) => !r.archived).concat(S.ov.rooms || [], S.shared) : []);
// A conversation is open in front of the person: what it holds is seen.
function hmSee(conv) {
  hmKept();
  if (!HM.seen) return;
  const it = hmConvs().find((x) => x.conv === conv);
  const last = (it && it.last && it.last.at) || 0;
  if (HM.seen.at[conv] && HM.seen.at[conv] >= last) return;
  HM.seen.at[conv] = Math.max(serverNow(), last);
  remember(SEEN, HM.seen);
}
function hmNew(it) {
  const l = it.last;
  if (!HM.seen || !l || !l.at || l.state === "working" || mine(l, it.conv)) return false;
  return l.at > (HM.seen.at[it.conv] || HM.seen.start);
}

// Leaving Home: the shares it showed as new have been seen.
function hmLeft() {
  if (!HM.data || guest()) return;
  HM.shares = HM.data.shared.map((s) => s.id);
  remember(SHARES_SEEN, HM.shares);
}

// --- The tiles ------------------------------------------------------------------------------

// How many items each section shows: 5 unless the person chose 3 or 8 from Home's options. It's
// one of Look's options, so it's kept with the person's look and follows them to their devices.
const hmN = () => Number(RivetLook.options().home_rows) || 5;
// How many rows of tiles Bookmarks shows for that many items: what fits the same height.
const hmMarkRows = () => ({ 3: 1, 5: 2, 8: 4 })[hmN()];
function hmOptions(el) {
  const b = el.getBoundingClientRect();
  const set = (n) => {
    const all = recall("burrow-bubble-options") || {};
    if (n === 5) delete all.home_rows;
    else all.home_rows = String(n);
    remember("burrow-bubble-options", Object.keys(all).length ? all : null);
    RivetLook.apply();
    sendLook();
    draw();
  };
  rvMenu(b.right - 200, b.bottom + 4, [{ label: "Each section shows" }].concat([3, 5, 8].map((n) => ({ text: "Up to " + n + " items", checked: hmN() === n, go: () => set(n) }))));
}

// In a wide window the sections sit in rows of three, each as tall as the count chosen and never
// as tall as what it holds, so a row is even whatever loads. A section shows the rows that fit
// whole and leaves the rest to the app its header opens. Bookmarks keeps to its rows of tiles at
// any width. Run after each draw, and when the window changes size.
function hmFit() {
  const home = document.getElementById("home");
  if (!home) return;
  for (const el of home.querySelectorAll(".hm-tile [hidden]")) el.hidden = false;
  for (const grid of home.querySelectorAll(".hm-marks")) {
    const most = hmMarkRows() * getComputedStyle(grid).gridTemplateColumns.split(" ").length;
    [...grid.children].forEach((m, i) => (m.hidden = i >= most));
  }
  if (!home.querySelector(".hm-cols")) return;
  for (const body of home.querySelectorAll(".hm-tile > .hm-body")) {
    const foot = body.querySelector(":scope > .tqa");
    const end = body.getBoundingClientRect().bottom - (foot ? foot.offsetHeight : 0) + 0.5;
    const rows = [...body.querySelectorAll(":scope > :not(.tqa):not(.hm-marks), :scope > .hm-marks > :not([hidden])")];
    let cut = rows.findIndex((r) => r.getBoundingClientRect().bottom > end);
    if (cut < 0) continue;
    // A heading isn't left over nothing.
    if (cut > 0 && rows[cut - 1].classList.contains("hm-sub")) cut--;
    for (const r of rows.slice(cut)) r.hidden = true;
  }
}
addEventListener("resize", hmFit);

const hmChev = () => I("next", "sm hm-chev");
// A tile: a header that opens its app, over its rows.
function hmTile(id, tone, icon, name, sub, tab, body) {
  const head = '<span class="ci">' + I(icon, "sm") + '</span><span class="name">' + name + '</span><span class="sub grow ell">' + esc(sub || "") + "</span>";
  return '<section class="card hm-tile" id="hm-' + id + '">' + (tab ? '<button class="hm-th t-' + tone + '" data-act="tab" data-tab="' + tab + '" title="Open ' + name + '">' + head + hmChev() + "</button>" : '<div class="hm-th t-' + tone + '">' + head + "</div>") + '<div class="hm-body">' + body + "</div></section>";
}

// What waits on the person: a Rivet that needs a key or a provider, an integration's change, a
// new Rivet or a change to one a Rivet suggested, and a routine a Rivet suggested. A row opens
// its chat, where the whole card is; its button answers it here when one press can.
function hmWaiting() {
  if (guest() || !shown("rivets") || !S.ov) return [];
  const rows = [];
  const btn = (act, id, more, label) => '<button class="btn accent" data-act="' + act + '" data-id="' + esc(id) + '" ' + more + ">" + label + "</button>";
  for (const r of rivets()) {
    const a = askFor(r);
    if (!a) continue;
    rows.push({ r, conv: r.conv, title: a.kind === "integration" ? r.name + " asks to make a change" : r.name + " needs you", sub: a.sentence, btn: a.kind === "integration" ? btn("int-answer", a.id, 'data-answer="allow"', "Allow") : "" });
  }
  for (const o of offersIn()) rows.push({ r: rivetBy(o.from), conv: o.conv, title: nameOf(o.from) + " suggests a new Rivet", sub: o.name + ", " + o.title, btn: btn("offer", o.id, 'data-make="true"', "Make Rivet") });
  for (const c of changesIn()) rows.push({ r: rivetBy(c.from), conv: c.conv, title: nameOf(c.from) + " wants to " + c.asks, sub: c.why || "", btn: btn("change", c.id, 'data-apply="true"', "Apply Change") });
  for (const p of (RT.list && RT.list.proposals) || []) {
    const r = rivetBy(p.rivet);
    rows.push({ r, conv: p.conv, title: (r ? r.name : "A Rivet") + " suggests a routine", sub: p.name + (p.words ? " · " + p.words : ""), btn: ownsRivets() ? btn("rt-review", p.id, "", "Review…") : "" });
  }
  return rows;
}
const hmAskRow = (a) => '<div class="hm-askrow"><button class="hm-askgo" data-act="' + (a.conv ? "open" : "tab") + '" data-conv="' + esc(a.conv || "") + '" data-tab="rivets">' + face(a.r, true) + '<span class="grow"><span class="ttl block ell">' + esc(a.title) + '</span><span class="sub block ell">' + esc(a.sub) + "</span></span></button>" + a.btn + "</div>";

// The todos Home shows: overdue first, then today's by priority, then what was ticked today.
function hmTodos() {
  const rank = (t) => (t.done ? 2 : t.due < tdToday() ? 0 : 1);
  return HM.data.todos.slice().sort((a, b) => rank(a) - rank(b) || a.due.localeCompare(b.due) || b.priority - a.priority || a.title.localeCompare(b.title));
}
function hmTodoRow(it) {
  const tags = it.tags.filter((t) => !HM.data.todo_tags.some((g) => g.toLowerCase() === t.toLowerCase()));
  const where = (HM.data.todos.some((t) => t.vault !== it.vault) ? vaultName(it.vault) + " · " : "") + it.note;
  const meta = duePill(it) + prioPill(it) + tags.map((t) => '<span class="tc ttag">#' + esc(t) + "</span>").join("") + '<span class="tnote">' + I("note", "xs") + esc(where) + "</span>";
  return '<div class="trow hm-trow' + (it.done ? " done" : "") + '"><button class="tbox p' + (it.priority || 0) + (it.doing && !it.done ? " doing" : "") + '" role="checkbox" aria-checked="' + (it.done ? "true" : it.doing ? "mixed" : "false") + '" aria-label="' + esc(it.title || "Todo") + '" title="' + (it.done ? "Mark Not Done" : "Mark Done") + '" data-act="hm-tick" data-id="' + esc(it.id) + '"' + (HM.data.read_only.includes(it.vault) ? " disabled" : "") + ">" + TICK + '</button><button class="tmain" data-act="hm-todos" title="Open Todos"><span class="ttl">' + esc(it.title || "(no words)") + '</span><span class="tmeta">' + meta + "</span></button></div>";
}

// Today's events that haven't ended, then the next few of the week.
function hmEvents() {
  if (!S.cal) return [];
  const now = new Date(), t0 = new Date(now.getFullYear(), now.getMonth(), now.getDate());
  const local = (s) => (s.length === 10 ? new Date(s + "T00:00:00") : new Date(s));
  const out = [];
  for (const ev of S.cal.events || []) {
    const start = local(ev.start), end = local(ev.end);
    if (ev.all_day) {
      for (let i = 0; i < 7; i++) {
        const d = new Date(t0.getFullYear(), t0.getMonth(), t0.getDate() + i);
        if ((d >= start && d < end) || +d === +start) out.push({ ev, day: i, at: +d });
      }
    } else {
      const day = Math.round((new Date(start.getFullYear(), start.getMonth(), start.getDate()) - t0) / 864e5);
      if (day >= 0 && day < 7 && end > now) out.push({ ev, day, at: +start });
    }
  }
  out.sort((a, b) => a.day - b.day || (b.ev.all_day ? 1 : 0) - (a.ev.all_day ? 1 : 0) || a.at - b.at);
  const today = out.filter((e) => e.day === 0).slice(0, hmN());
  return today.concat(out.filter((e) => e.day > 0).slice(0, hmN() - today.length));
}
function hmEventRow(e) {
  const cal = (S.cal.calendars || [])[e.ev.calendar] || {};
  const color = /^#[0-9a-f]{6}$/i.test(cal.color || "") ? cal.color : "";
  const at = new Date(e.at);
  const time = e.ev.all_day ? "All day" : at.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  // Another day's event says the day over the time, so neither is cut in two.
  const when = e.day === 0 ? esc(time) : "<span>" + esc(WEEKDAYS[at.getDay()].slice(0, 3)) + "</span>" + (e.ev.all_day ? "" : "<span>" + esc(time) + "</span>");
  const from = cal.shared_by ? cal.name + ", shared by " + cal.shared_by : cal.name;
  return '<div class="item calev"><span class="when">' + when + '</span><span class="dot" data-color="' + color + '"></span><span class="grow"><span class="ttl ell block">' + esc(e.ev.summary || "Untitled event") + '</span><span class="sub ell block">' + esc([e.ev.location, from].filter(Boolean).join(" · ")) + "</span></span></div>";
}

// Routines that ran today, newest first, then the ones due next.
function hmRoutines() {
  const all = ((RT.list && RT.list.routines) || []).filter((r) => !r.paused);
  const t0 = new Date().setHours(0, 0, 0, 0) / 1000;
  const last = (r) => r.runs[r.runs.length - 1];
  const ran = all.filter((r) => last(r) && last(r).at >= t0).sort((a, b) => last(b).at - last(a).at);
  const next = all.filter((r) => r.next && !ran.includes(r)).sort((a, b) => a.next - b.next);
  return ran.slice(0, 2).map((r) => [r, last(r)]).concat(next.slice(0, 3 - Math.min(2, ran.length)).map((r) => [r, null]));
}
const hmRoutineRow = ([r, run]) => '<button class="item" data-act="tab" data-tab="routines"><span class="hm-ic">' + I("clock") + '</span><span class="grow"><span class="ttl ell block">' + esc(r.name) + '</span><span class="sub ell block">' + esc(nameOf(r.rivet) + " · " + (run ? "Ran " + rtWhen(run.at, true) : "Next: " + rtWhen(r.next))) + "</span></span>" + (run ? rtOutcome(run) : "") + "</button>";
const hmChatRow = (it) => '<button class="item" data-act="open" data-conv="' + esc(it.conv) + '">' + (rivetBy(it.id) && it.conv.startsWith("chat:") ? face(it) : '<span class="hm-ic">' + I("people") + "</span>") + '<span class="grow"><span class="ttl ell block">' + esc(it.name) + '</span><span class="sub ell block">' + lastLine(it) + '</span></span><span class="chip accent">New</span></button>';

// The note last open on this device, then the notes changed last.
function hmNotes() {
  const last = recall(LAST_NOTE), list = HM.data.notes;
  const same = (n) => last && n.vault === last.vault && n.path === last.path;
  const known = last && (!S.notes.vaults || vaultOf(last.vault));
  const cont = known ? list.find(same) || { vault: last.vault, path: last.path, title: last.path.replace(/^.*\//, "").replace(/\.md$/, "") } : null;
  return (cont ? [Object.assign({ cont: true }, cont)] : []).concat(list.filter((n) => !same(n))).slice(0, hmN());
}
function hmNoteRow(n) {
  const v = vaultOf(n.vault);
  const where = (v ? v.name + (v.by ? ", from " + v.by : "") : "") + (n.modified ? " · " + when(n.modified) : "");
  return '<button class="item" data-act="hm-note" data-vault="' + esc(n.vault) + '" data-path="' + esc(n.path) + '"><span class="hm-ic">' + I("note") + '</span><span class="grow"><span class="ttl ell block">' + esc(n.title) + '</span><span class="sub ell block">' + esc(where.replace(/^ · /, "")) + "</span></span>" + (n.cont ? '<span class="chip">Continue</span>' : "") + "</button>";
}

function hmMarks() {
  const links = [];
  markGroups().forEach(({ g }, gi) => g.links.forEach((l) => links.push([l, gi])));
  // More than any width shows in its rows: hmFit keeps the ones that fill them.
  return links.filter(([l]) => /^https?:\/\//i.test(l.url)).slice(0, 80);
}
const hmMark = ([l, gi]) => '<a class="hm-mark" href="' + esc(l.url) + '" target="_blank" rel="noopener noreferrer">' + markTile(l, l.title || l.url, gi) + '<span class="ell">' + esc(l.title || l.host || l.url) + "</span></a>";

const SHARE_KINDS = { vault: ["the vault", "notes", "note"], room: ["the room", "rivets", "chat"], calendar: ["the calendar", "calendar", "cal"], contacts: ["the address book", "contacts", "people"], bookmarks: ["the bookmark group", "bookmarks", "mark"] };
// What's shared with a guest, or what's newly shared with anyone else.
const hmShared = () => HM.data.shared.filter((s) => SHARE_KINDS[s.kind] && (guest() || !(HM.shares || []).includes(s.id)));
function hmSharedRow(s) {
  const [word, tab, icon] = SHARE_KINDS[s.kind];
  const how = s.access === "read" ? "To read." : s.kind === "room" ? "You can talk in it." : "You can change it.";
  const fresh = !(HM.shares || []).includes(s.id);
  return '<button class="item" data-act="tab" data-tab="' + tab + '"><span class="hm-ic">' + I(icon) + '</span><span class="grow"><span class="ttl ell block">' + esc(s.by + " shared " + word + " " + s.name) + '</span><span class="sub ell block">' + how + "</span></span>" + (fresh ? '<span class="chip accent">New</span>' : "") + "</button>";
}

// The server in one line, for its owner: whether this device has sent everything, how much the
// server stores, the providers signed in and whether they're walled off, and its version.
function hmServer() {
  const sv = HM.data.server;
  if (!sv) return "";
  const waiting = S.waiting.length + S.notesWaiting.length;
  const bits = [!S.online ? "Not reachable" : waiting ? waiting + (waiting === 1 ? " change" : " changes") + " waiting to send" : "In sync", size(sv.usage) + " stored"];
  const eng = HM.engines, open = eng && eng.walled_off === false;
  if (eng) {
    const on = eng.engines.filter((p) => p.signed_in).map((p) => p.name || p.id);
    bits.push(on.length ? rtAnd(on) + " signed in" : "No provider signed in");
  }
  bits.push("Version " + sv.version);
  return '<button class="hm-server" data-act="page" data-page="' + (open ? "providers" : "about") + '" title="Open Preferences">' + I("server", "sm") + '<span class="bits"><span class="okdot' + (open || !S.online ? " warn" : "") + '"></span>' + esc(bits.join(" · ")) + (open ? ' <span class="chip warn">Not walled off</span>' : "") + "</span>" + hmChev() + "</button>";
}

function homeScreen() {
  const now = new Date(), h = now.getHours();
  const hello = (h >= 5 && h < 12 ? "Good morning" : h >= 12 && h < 18 ? "Good afternoon" : "Good evening") + ", " + S.me.person.name;
  // Rivet is in this greeting because Aaron asked for him here (2026-12-03).
  const head = '<header class="hm-hello"><div class="hm-mascot"><img src="bots/e9dee5.svg" alt=""></div><div class="grow"><div class="tdate">' + WEEKDAYS[now.getDay()] + " " + now.getDate() + " " + MONTHS[now.getMonth()] + '</div><h1 class="tbig">' + esc(hello) + '</h1></div><button class="btn ghost icon" data-act="hm-options" title="Home Options" aria-label="Home Options" aria-haspopup="menu">' + I("more") + "</button></header>";
  const page = (body) => '<div class="hm">' + offlineBanner() + '<div class="scroll" id="home"><div class="hm-wrap">' + head + body + "</div></div></div>";
  if (!HM.data) return page('<div class="empty">' + (S.online ? '<div class="spin"></div>' : '<p class="muted">Home shows again once Burrow Bubble answers.</p>') + "</div>");

  const waiting = hmWaiting();
  const todos = shown("todos") ? hmTodos() : [], due = todos.filter((t) => !t.done), late = due.filter((t) => t.due < tdToday()).length;
  const events = shown("calendar") ? hmEvents() : [], today = events.filter((e) => e.day === 0);
  const fresh = shown("rivets") ? hmConvs().filter(hmNew).sort((a, b) => b.last.at - a.last.at) : [];
  const routines = shown("rivets") && !guest() ? hmRoutines() : [];
  const notes = shown("notes") ? hmNotes() : [];
  const marks = shown("bookmarks") && S.marks ? hmMarks() : [];
  const shared = hmShared();

  const count = (tone, icon, n, label, attrs) => (n ? '<button class="hm-count t-' + tone + '" ' + attrs + '><span class="top2"><span class="ci">' + I(icon) + '</span><span class="num tnum">' + n + '</span></span><span class="lbl">' + label + "</span></button>" : "");
  const counts = count("accent", "lock", waiting.length, "Waiting on you", 'data-act="hm-jump"') + count("green", "check", due.length, due.length === 1 ? "Todo due" : "Todos due", 'data-act="hm-todos"') + count("blue", "cal", today.length, today.length === 1 ? "Event today" : "Events today", 'data-act="tab" data-tab="calendar"') + count("yellow", "chat", fresh.length, fresh.length === 1 ? "New reply" : "New replies", 'data-act="tab" data-tab="rivets"');

  const tiles = [];
  const n = hmN();
  if (waiting.length) tiles.push(hmTile("wait", "yellow", "lock", "Waiting on you", waiting.length, "rivets", waiting.slice(0, n).map(hmAskRow).join("")));
  const add = shown("todos") ? addLine() : "";
  if (todos.length || add) tiles.push(hmTile("todos", "green", "check", "Todos", due.length ? [due.length - late ? due.length - late + " due today" : "", late ? late + " overdue" : ""].filter(Boolean).join(", ") : "Nothing due", "todos", todos.slice(0, n).map(hmTodoRow).join("") + add));
  if (events.length) {
    const next = events.findIndex((e) => e.day > 0);
    tiles.push(hmTile("cal", "blue", "cal", "Calendar", today.length ? today.length + " today" : "Nothing today", "calendar", events.map((e, i) => (i === next ? '<div class="hm-sub">Next</div>' : "") + hmEventRow(e)).join("")));
  }
  if (fresh.length || routines.length) tiles.push(hmTile("rivets", "accent", "chat", "Rivets", fresh.length ? fresh.length + (fresh.length === 1 ? " new reply" : " new replies") : "", "rivets", fresh.slice(0, n).map(hmChatRow).join("") + (routines.length && fresh.length < n ? '<div class="hm-sub">Routines</div>' + routines.slice(0, n - fresh.length).map(hmRoutineRow).join("") : "")));
  if (notes.length) tiles.push(hmTile("notes", "blue", "note", "Notes", "", "notes", notes.map(hmNoteRow).join("")));
  if (marks.length) tiles.push(hmTile("marks", "yellow", "mark", "Bookmarks", "", "bookmarks", '<div class="hm-marks">' + marks.map(hmMark).join("") + "</div>"));
  if (shared.length) tiles.push(hmTile("shared", "accent", "share", "Shared with you", "", "", shared.slice(0, n).map(hmSharedRow).join("")));

  let body;
  if (!tiles.length) body = '<div class="empty"><div class="ttl">Nothing needs you today</div><p class="muted">' + (appsShown().length ? "Todos that are due, events and new replies show here." : "Turn an app on in Preferences, on the Apps page.") + "</p></div>";
  else if (!S.wide) body = '<div class="hm-tiles">' + tiles.join("") + "</div>";
  // Rows of three, filled in turn, so the first row holds what matters most.
  else body = '<div class="hm-cols">' + tiles.join("") + "</div>";
  return page((counts ? '<div class="hm-counts">' + counts + "</div>" : "") + body + hmServer());
}

function hmClick(act, el) {
  if (act === "hm-options") return hmOptions(el);
  if (act === "hm-jump") {
    const tile = document.getElementById("hm-wait");
    return tile ? tile.scrollIntoView({ block: "start", behavior: RivetLook.still() ? "auto" : "smooth" }) : undefined;
  }
  if (act === "hm-todos") return (td().group = "today"), tdKeep(), openTab("todos");
  if (act === "hm-note") {
    hmLeft();
    S.tab = "notes";
    S.vault = el.dataset.vault;
    remember(VAULT, S.vault);
    S.noteQuery = "";
    S.found = S.noteFrom = null;
    openNote(S.vault, el.dataset.path);
    return loadNotes().then(draw, () => {});
  }
  if (act === "hm-tick") {
    const it = HM.data && HM.data.todos.find((t) => t.id === el.dataset.id);
    if (!it) return;
    if (it.done) return setTodoMark(it, " ");
    // The box pops and draws its check and the words are struck through, then it's saved.
    const still = RivetLook.still();
    el.setAttribute("aria-checked", "true");
    el.closest(".trow").classList.add("done", "ticking");
    setTimeout(() => setTodoMark(it, "x"), still ? 200 : 650);
  }
}
