// The web Calendar. Occurrences and edits come from the server (rivet-cal). This file only draws.
const CAL = {
  view: "month",
  day: null,
  face: null,
  editor: null,
  ask: null,
  settings: false,
  syncing: false,
  scrolled: "",
};

function calDay(d) {
  return d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-" + String(d.getDate()).padStart(2, "0");
}

function calToday() {
  const n = new Date();
  return new Date(n.getFullYear(), n.getMonth(), n.getDate());
}

function calParse(s) {
  if (!s) return null;
  // A date with no time is that day here, not UTC midnight, which is the evening before.
  const date = /^(\d{4})-(\d{2})-(\d{2})$/.exec(s);
  if (date) return new Date(+date[1], +date[2] - 1, +date[3]);
  const d = new Date(s);
  return Number.isNaN(+d) ? null : d;
}

function calStart() {
  if (!CAL.day) CAL.day = calToday();
  return CAL.day;
}

function calSpan() {
  const d = calStart();
  if (CAL.view === "day") return { from: d, days: 1 };
  if (CAL.view === "week") {
    const start = new Date(d);
    const monday = (start.getDay() + 6) % 7;
    start.setDate(start.getDate() - monday);
    return { from: start, days: 7 };
  }
  const first = new Date(d.getFullYear(), d.getMonth(), 1);
  const lead = (first.getDay() + 6) % 7;
  const start = new Date(first);
  start.setDate(1 - lead);
  return { from: start, days: 42 };
}

async function loadCalView() {
  const span = calSpan();
  const from = calDay(span.from);
  const days = CAL.view === "agenda" ? 16 : span.days;
  const askFrom = CAL.view === "agenda" ? calDay(new Date(Date.now() - 864e5)) : from;
  const [cal, accounts, face] = await Promise.all([
    api("GET", "/api/v1/calendar?from=" + askFrom + "&days=" + (CAL.view === "agenda" ? 16 : days)),
    api("GET", "/api/v1/calendar/accounts").catch(() => null),
    CAL.face ? Promise.resolve(CAL.face) : api("GET", "/api/v1/calendar/face"),
  ]);
  S.cal = cal;
  if (accounts) S.calAccounts = accounts;
  CAL.face = face;
}

function calHourPx() {
  return (CAL.face && CAL.face.hour) || 48;
}

function calHidden() {
  const raw = S.web && S.web.cal_hidden;
  return typeof raw === "string" && raw ? raw.split(",").filter(Boolean) : [];
}

function calEvents() {
  const hidden = calHidden();
  return ((S.cal && S.cal.events) || []).filter((ev) => !hidden.includes(ev.calendar_id || ""));
}

function calName(i) {
  const c = ((S.cal && S.cal.calendars) || [])[i] || {};
  return c.name || "Calendar";
}

function calColor(i) {
  const c = ((S.cal && S.cal.calendars) || [])[i] || {};
  return /^#[0-9a-f]{6}$/i.test(c.color || "") ? c.color : ((CAL.face && CAL.face.colors) || ["#7287fd"])[i % 8];
}

function calTitle() {
  const d = calStart();
  if (CAL.view === "day") return d.toLocaleDateString([], { weekday: "long", month: "long", day: "numeric" });
  if (CAL.view === "month" || CAL.view === "agenda") return d.toLocaleDateString([], { month: "long", year: "numeric" });
  const span = calSpan();
  const end = new Date(span.from);
  end.setDate(end.getDate() + 6);
  return span.from.toLocaleDateString([], { month: "short", day: "numeric" }) + " – " + end.toLocaleDateString([], { month: "short", day: "numeric" });
}

function calStep(n) {
  const d = calStart();
  if (CAL.view === "month" || CAL.view === "agenda") d.setMonth(d.getMonth() + n);
  else if (CAL.view === "week") d.setDate(d.getDate() + 7 * n);
  else d.setDate(d.getDate() + n);
  CAL.day = d;
}

function calAgo(secs) {
  if (secs < 60) return "just now";
  if (secs < 3600) return Math.floor(secs / 60) + " min ago";
  if (secs < 86400) return Math.floor(secs / 3600) + " h ago";
  return Math.floor(secs / 86400) + " days ago";
}

function calSyncFoot() {
  if (CAL.syncing) return { text: "Syncing…", problem: false, can: false };
  const accounts = (S.calAccounts && S.calAccounts.accounts) || [];
  if (!accounts.length) return null;
  const bad = accounts.find((a) => a.needs_sign_in || a.state === "error");
  if (bad && bad.needs_sign_in) return { text: "Needs signing in again", problem: true, can: true };
  if (bad) return { text: "Couldn't sync", problem: true, can: true };
  const synced = accounts.map((a) => a.synced || 0).filter(Boolean);
  if (!synced.length) return { text: "Not synced yet", problem: false, can: true };
  const secs = Math.max(0, Math.floor(Date.now() / 1000) - Math.max.apply(null, synced));
  return { text: "Synced " + calAgo(secs), problem: false, can: true };
}

function calGroups() {
  const cals = (S.cal && S.cal.calendars) || [];
  const accounts = (S.calAccounts && S.calAccounts.accounts) || [];
  const groups = [];
  const index = new Map();
  const group = (key, label) => {
    let g = index.get(key);
    if (!g) {
      g = { key, label, rows: [] };
      index.set(key, g);
      groups.push(g);
    }
    return g;
  };
  cals.forEach((c, i) => {
    if (c.shared_by) group("shared:" + c.shared_by, "Shared by " + c.shared_by).rows.push({ c, i });
    else if (c.account) {
      const a = accounts.find((x) => x.id === c.account);
      const label = a ? (a.user && a.user.includes("@") ? a.user : a.name || a.user || "Account") : "Account";
      group("acct:" + c.account, label).rows.push({ c, i });
    } else group("local", "On this server").rows.push({ c, i });
  });
  return groups;
}

// The sync line under the calendars. With nothing syncing, a phone gets Accounts here; a wide
// window has it beside Calendars already.
function calFootHtml() {
  const foot = calSyncFoot();
  if (!foot) return guest() || S.wide ? "" : '<div class="cal-foot"><span class="grow"></span><button class="btn ghost small" data-act="cal-settings">Accounts</button></div>';
  return '<div class="cal-foot"><button class="cal-sync' + (foot.problem ? " bad" : "") + '" data-act="cal-settings">' + esc(foot.text) + '</button><button class="btn ghost small" data-act="cal-sync"' + (foot.can ? "" : " disabled") + ">Sync Now</button></div>";
}

function calToolbar() {
  const views = (CAL.face && CAL.face.views) || [{ id: "month", label: "Month" }];
  const label = (views.find((v) => v.id === CAL.view) || views[0]).label;
  const opts = views.map((v) => '<button class="btn ghost" data-act="cal-view" data-view="' + v.id + '" aria-pressed="' + (v.id === CAL.view) + '">' + esc(v.label) + "</button>").join("");
  return '<div class="cal-bar"><div class="row">'
    + '<button class="btn" data-act="cal-today">Today</button>'
    + '<button class="btn icon" data-act="cal-prev" aria-label="Previous">‹</button>'
    + '<button class="btn icon" data-act="cal-next" aria-label="Next">›</button>'
    + '</div><h2 class="cal-title ell">' + esc(calTitle()) + '</h2><div class="row">'
    + '<details class="cal-views"><summary class="btn">' + esc(label) + '</summary><div class="cal-menu">' + opts + "</div></details>"
    + '<button class="btn accent icon" data-act="cal-new" aria-label="New Event">+</button>'
    + "</div></div>";
}

function calSidebar() {
  const hidden = calHidden();
  const groups = calGroups();
  let rows = "";
  if (!groups.length) rows = '<p class="muted">No calendars yet.</p>';
  for (const g of groups) {
    rows += '<div class="cal-group">' + esc(g.label) + "</div>";
    for (const { c, i } of g.rows) {
      const id = c.id || "";
      const on = !hidden.includes(id);
      rows += '<button class="cal-cal" data-act="cal-toggle" data-id="' + esc(id) + '" aria-pressed="' + on + '"><span class="cal-box' + (on ? " on" : "") + '" data-color="' + calColor(i) + '"></span><span class="ell">' + esc(c.name || "Calendar") + "</span></button>";
    }
  }
  const accounts = guest() ? "" : '<button class="btn ghost small" data-act="cal-settings">Accounts</button>';
  return '<aside class="cal-side"><div class="pad grow scroll" id="cal-side"><div class="cal-side-head"><span>Calendars</span>' + accounts + "</div>" + rows + "</div>" + calFootHtml() + "</aside>";
}

function calOn(day, ev) {
  const start = calParse(ev.start);
  const end = calParse(ev.end);
  if (!start) return false;
  const a = new Date(day.getFullYear(), day.getMonth(), day.getDate());
  const b = new Date(a);
  b.setDate(b.getDate() + 1);
  if (ev.all_day) return start <= a && (!end || end > a);
  return start < b && (!end || end > a);
}

function calMonth() {
  const span = calSpan();
  const heads = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
  let h = '<div class="cal-heads">' + heads.map((n) => "<span>" + n + "</span>").join("") + "</div><div class=\"cal-month\">";
  for (let i = 0; i < 42; i++) {
    const day = new Date(span.from);
    day.setDate(span.from.getDate() + i);
    const here = day.getMonth() === calStart().getMonth();
    // A day shows three events, or two and how many more there are; the day itself opens them all.
    const all = calEvents().filter((ev) => calOn(day, ev));
    const events = all.length > 3 ? all.slice(0, 2) : all;
    const more = all.length > events.length ? '<span class="cal-more">' + (all.length - events.length) + " more</span>" : "";
    const chips = events.map((ev) => '<button class="cal-chip" data-act="cal-open" data-uid="' + esc(ev.uid || "") + '" data-cal="' + esc(ev.calendar_id || "") + '" data-color="' + calColor(ev.calendar) + '">' + esc(ev.summary || "Untitled event") + "</button>").join("") + more;
    const today = calDay(day) === calDay(new Date());
    h += '<div class="cal-cell' + (here ? "" : " dim") + (today ? " today" : "") + '"' + (today ? ' aria-current="date"' : "") + ' data-act="cal-day" data-day="' + calDay(day) + '"><span class="num">' + day.getDate() + "</span>" + chips + "</div>";
  }
  return h + "</div>";
}

function calChip(ev) {
  return '<button class="cal-chip" data-act="cal-open" data-uid="' + esc(ev.uid || "") + '" data-cal="' + esc(ev.calendar_id || "") + '" data-color="' + calColor(ev.calendar) + '">' + esc(ev.summary || "Untitled event") + "</button>";
}

function calDayBounds(day) {
  const a = new Date(day.getFullYear(), day.getMonth(), day.getDate());
  const b = new Date(a);
  b.setDate(b.getDate() + 1);
  return { a, b };
}

function calSpanPx(day, ev) {
  const start = calParse(ev.start);
  const end = calParse(ev.end) || (start && new Date(+start + 36e5));
  if (!start || !end) return null;
  const { a, b } = calDayBounds(day);
  const s = Math.max(+start, +a);
  const e = Math.min(+end, +b);
  if (e <= s) return null;
  const hour = calHourPx();
  return { top: ((s - +a) / 36e5) * hour, h: Math.max(((e - s) / 36e5) * hour, 22) };
}

function calColumns(items) {
  const sorted = items.slice().sort((a, b) => a.top - b.top || b.h - a.h);
  const out = [];
  let group = [];
  let cols = [];
  let groupEnd = -1;
  const flush = () => {
    const n = Math.max(cols.length, 1);
    for (const g of group) out.push(Object.assign({}, g, { cols: n }));
    group = [];
    cols = [];
  };
  for (const it of sorted) {
    if (group.length && it.top >= groupEnd - 0.5) flush();
    let c = cols.findIndex((end) => end <= it.top + 0.5);
    if (c < 0) {
      cols.push(it.top);
      c = cols.length - 1;
    }
    const end = it.top + it.h;
    cols[c] = end;
    groupEnd = Math.max(groupEnd, end);
    group.push(Object.assign({}, it, { col: c }));
  }
  flush();
  return out;
}

function calHours() {
  const span = calSpan();
  const n = CAL.view === "day" ? 1 : 7;
  const cols = n === 1 ? " days-1" : "";
  const days = [];
  for (let i = 0; i < n; i++) {
    const day = new Date(span.from);
    day.setDate(span.from.getDate() + i);
    days.push(day);
  }
  let allday = '<div class="cal-allday' + cols + '"><span></span>';
  for (const day of days) allday += "<span>" + calEvents().filter((ev) => ev.all_day && calOn(day, ev)).map(calChip).join("") + "</span>";
  allday += "</div>";
  let head = '<div class="cal-week-head' + cols + '"><span></span>';
  for (const day of days) head += "<span>" + esc(day.toLocaleDateString([], { weekday: "short", day: "numeric" })) + "</span>";
  head += "</div>";
  let lines = "";
  for (let h = 0; h < 24; h++) {
    lines += '<div class="cal-hour"><span class="gutter">' + (h === 0 ? "" : h) + "</span>";
    for (const day of days) lines += '<div class="cal-slot" data-act="cal-slot" data-day="' + calDay(day) + '" data-hour="' + h + '"></div>';
    lines += "</div>";
  }
  let columns = '<div class="cal-cols' + cols + '">';
  for (const day of days) {
    const placed = [];
    for (const ev of calEvents()) {
      if (ev.all_day || !calOn(day, ev)) continue;
      const box = calSpanPx(day, ev);
      if (box) placed.push(Object.assign({ ev }, box));
    }
    columns += '<div class="cal-col">';
    for (const it of calColumns(placed)) {
      const ev = it.ev;
      columns += '<button class="cal-block" data-act="cal-open" data-uid="' + esc(ev.uid || "") + '" data-cal="' + esc(ev.calendar_id || "") + '" data-color="' + calColor(ev.calendar) + '" data-top="' + it.top + '" data-h="' + it.h + '" data-col="' + it.col + '" data-cols="' + it.cols + '">' + esc(ev.summary || "Untitled event") + "</button>";
    }
    columns += "</div>";
  }
  return head + allday + '<div class="cal-hours scroll" id="cal-hours"><div class="cal-hours-body">' + lines + columns + "</div></div></div>";
}

function calAgenda() {
  const events = calEvents().slice().sort((a, b) => String(a.start).localeCompare(String(b.start)));
  if (!events.length) return '<div class="empty"><div class="big-ic">' + I("cal") + '</div><div class="ttl">Nothing in this span</div><p class="muted">Events from calendars on this server show here.</p></div>';
  let h = "";
  let last = "";
  for (const ev of events) {
    const start = calParse(ev.start);
    const end = calParse(ev.end);
    const day = start ? start.toLocaleDateString([], { weekday: "long", month: "long", day: "numeric" }) : "Undated";
    if (day !== last) {
      if (last) h += "</div>";
      h += '<div class="hd"><span class="t">' + esc(day) + '</span></div><div class="boxed">';
      last = day;
    }
    const when = ev.all_day ? "All day" : (start ? start.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : "") + (end ? " – " + end.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : "");
    h += '<button class="item calev" data-act="cal-open" data-uid="' + esc(ev.uid || "") + '" data-cal="' + esc(ev.calendar_id || "") + '"><span class="dot" data-color="' + calColor(ev.calendar) + '"></span><span class="grow"><span class="ttl ell block">' + esc(ev.summary || "Untitled event") + '</span><span class="sub ell block">' + esc([when, calName(ev.calendar)].filter(Boolean).join(" · ")) + "</span></span></button>";
  }
  return h + "</div>";
}

function calGrid() {
  if (CAL.view === "agenda") return calAgenda();
  if (CAL.view === "month") return calMonth();
  return calHours();
}

function calHereZone() {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  } catch (e) {
    return "UTC";
  }
}

function calParts(raw) {
  const d = calParse(raw);
  if (!d) return { date: "", time: "09:00", label: "", clock: "" };
  const p = (n) => String(n).padStart(2, "0");
  return {
    date: d.getFullYear() + "-" + p(d.getMonth() + 1) + "-" + p(d.getDate()),
    time: p(d.getHours()) + ":" + p(d.getMinutes()),
    label: d.toLocaleDateString([], { weekday: "short", month: "short", day: "numeric" }),
    clock: d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }),
  };
}

function calWhen(name, raw) {
  const part = calParts(raw);
  const machine = part.date ? part.date + "T" + part.time : "";
  return '<label class="field"><span>' + (name === "start" ? "Starts" : "Ends") + '</span><span class="cal-when-row">'
    + '<button type="button" class="input" data-act="cal-pick" data-part="' + name + '" data-kind="date">' + esc(part.label) + "</button>"
    + '<button type="button" class="input cal-time" data-act="cal-pick" data-part="' + name + '" data-kind="time">' + esc(part.clock) + "</button>"
    + '</span><input type="hidden" name="' + name + '" value="' + esc(machine) + '"></label>';
}

function calZoneRows(q, selected) {
  const zones = typeof Intl.supportedValuesOf === "function" ? Intl.supportedValuesOf("timeZone") : [selected];
  const n = (q || "").trim().toLowerCase();
  const hit = (z) => !n || z.toLowerCase().replace(/_/g, " ").includes(n) || z.toLowerCase().includes(n.replace(/\s+/g, "_"));
  let found = zones.filter(hit);
  if (!n) {
    const region = selected.split("/")[0] + "/";
    const same = zones.filter((z) => z !== selected && z.startsWith(region));
    found = [selected].concat(same);
  }
  return found.slice(0, 4).map((z) => '<button type="button" data-act="cal-zone" data-zone="' + esc(z) + '" aria-selected="' + (z === selected) + '">' + esc(z.replace(/_/g, " ")) + "</button>").join("") || '<p class="muted">No time zones match.</p>';
}

function calEditor() {
  const e = CAL.editor;
  if (!e) return "";
  const repeats = (CAL.face && CAL.face.repeats) || [];
  const cals = (S.cal && S.cal.calendars) || [];
  const opts = cals.map((c) => '<option value="' + esc(c.id || "") + '"' + (c.id === e.calendar ? " selected" : "") + ">" + esc(c.name || "Calendar") + "</option>").join("");
  const ropts = repeats.filter((r) => r.id !== "custom").map((r) => '<option value="' + r.id + '"' + (r.id === e.repeat ? " selected" : "") + ">" + esc(r.label) + "</option>").join("");
  const face = CAL.face || {};
  const scope = e.scope || (e.repeats ? "one" : "all");
  const zone = e.zone || calHereZone();
  const choice = e.repeats ? '<div class="row cal-scope"><span class="muted">' + esc(face.change || "Change") + '</span><button type="button" class="btn" data-act="cal-scope" data-scope="one" aria-pressed="' + (scope === "one") + '">' + esc(face.this_event || "This Event") + '</button><button type="button" class="btn" data-act="cal-scope" data-scope="all" aria-pressed="' + (scope === "all") + '">' + esc(face.all_repeats || "All Repeats") + "</button></div>" : "";
  const ask = CAL.ask ? '<div class="row"><span class="grow"></span><button class="btn danger" data-act="cal-delete" data-scope="one">' + esc(face.this_event || "This Event") + '</button><button class="btn danger" data-act="cal-delete" data-scope="all">' + esc(face.all_repeats || "All Repeats") + '</button><button class="btn ghost" data-act="cal-ask-no">' + esc(face.keep || "Keep It") + "</button></div>" : "";
  return '<form class="cal-edit card' + (e.all_day ? " all-day" : "") + '" data-cal="edit" onsubmit="return false"><h3>' + esc(e.uid ? "Event" : (face.new_event || "New Event")) + "</h3>" + choice
    + '<label class="field"><span>Title</span><input class="input" name="summary" value="' + esc(e.summary || "") + '" required></label>'
    + '<label class="field"><span>Location</span><input class="input" name="location" value="' + esc(e.location || "") + '"></label>'
    + '<label class="check"><input type="checkbox" name="all_day"' + (e.all_day ? " checked" : "") + "> All day</label>"
    + '<div class="cal-when">' + calWhen("start", e.start) + calWhen("end", e.end) + "</div>"
    + '<label class="field"><span>Time zone</span><div class="searchbox"><input class="input" data-cal="zone" role="combobox" aria-autocomplete="list" aria-expanded="true" autocomplete="off" value="' + esc(zone.replace(/_/g, " ")) + '" placeholder="Search time zones"></div><input type="hidden" name="zone" value="' + esc(zone) + '"><div class="cal-zones">' + calZoneRows("", zone) + "</div></label>"
    + '<label class="field"><span>Calendar</span><select class="input" name="calendar">' + opts + "</select></label>"
    + '<label class="field"><span>Repeats</span><select class="input" name="repeat">' + ropts + "</select></label>"
    + '<label class="field"><span>Notes</span><textarea class="input" name="description">' + esc(e.description || "") + "</textarea></label>"
    + '<div class="row"><button type="button" class="btn ghost" data-act="cal-close">Cancel</button><span class="grow"></span>'
    + (e.uid && e.repeats ? '<button type="button" class="btn dangertext" data-act="cal-ask">Delete</button>' : e.uid ? '<button type="button" class="btn dangertext" data-act="cal-delete" data-scope="all">Delete</button>' : "")
    + '<button type="button" class="btn accent" data-act="cal-save">Save</button></div>' + ask + "</form>";
}

function calSettings() {
  if (!CAL.settings || guest()) return "";
  return '<div class="cal-sheet">' + calAccounts() + "</div>";
}

function calScreen() {
  const wide = S.wide;
  const main = calToolbar() + '<div class="cal-grid">' + calGrid() + "</div>" + calEditor() + calSettings();
  if (!wide) return bar("Calendar", calTitle()) + offlineBanner() + '<div class="scroll cal-app">' + main + calFootHtml() + "</div>";
  return '<div class="cal-wide">' + calSidebar() + '<section class="cal-main">' + main + "</section></div>";
}

function calLocal(raw, allDay) {
  if (allDay) return (raw || "").slice(0, 10);
  const d = calParse(raw);
  if (!d) return (raw || "").slice(0, 16);
  const p = (n) => String(n).padStart(2, "0");
  return d.getFullYear() + "-" + p(d.getMonth() + 1) + "-" + p(d.getDate()) + "T" + p(d.getHours()) + ":" + p(d.getMinutes());
}

function calOpen(uid, id) {
  const ev = calEvents().find((e) => e.uid === uid && (e.calendar_id || "") === id) || calEvents().find((e) => e.uid === uid);
  if (!ev) return;
  const start = calLocal(ev.start, ev.all_day);
  const end = calLocal(ev.end, ev.all_day);
  CAL.editor = { uid: ev.uid, calendar: ev.calendar_id, summary: ev.summary, location: ev.location, description: ev.description, all_day: ev.all_day, start, end, zone: ev.zone || calHereZone(), repeat: ev.repeat || "never", repeats: ev.repeats, scope: ev.repeats ? "one" : "all", original: start };
  CAL.ask = null;
  CAL.settings = false;
  draw();
}

function calNew(day, hour) {
  const d = day || calDay(calStart());
  const h = hour == null ? 9 : hour;
  const start = d + "T" + String(h).padStart(2, "0") + ":00";
  const end = d + "T" + String(h + 1).padStart(2, "0") + ":00";
  const cals = (S.cal && S.cal.calendars) || [];
  CAL.editor = { summary: "", start, end, all_day: false, zone: calHereZone(), repeat: "never", calendar: (cals[0] && cals[0].id) || "" };
  CAL.ask = null;
  draw();
}

async function calSave() {
  const form = document.querySelector('[data-cal="edit"]');
  if (!form) return;
  const data = Object.fromEntries(new FormData(form).entries());
  data.all_day = form.querySelector('[name="all_day"]').checked;
  if (data.all_day) {
    data.start = (data.start || "").slice(0, 10);
    data.end = (data.end || "").slice(0, 10);
  }
  const e = CAL.editor || {};
  data.rule = e.rule;
  data.scope = e.repeats ? (e.scope || "one") : "";
  try {
    if (e.uid) await api("PUT", "/api/v1/calendar/events/" + encodeURIComponent(e.calendar || data.calendar) + "/" + encodeURIComponent(e.uid), data);
    else await api("POST", "/api/v1/calendar/events", data);
    CAL.editor = null;
    await loadCalView();
    draw();
  } catch (err) {
    toast(err.message);
  }
}

async function calDelete(scope) {
  const e = CAL.editor;
  if (!e || !e.uid) return;
  try {
    await api("DELETE", "/api/v1/calendar/events/" + encodeURIComponent(e.calendar) + "/" + encodeURIComponent(e.uid), { scope, original: e.original, all_day: e.all_day, zone: e.zone });
    CAL.editor = null;
    CAL.ask = null;
    await loadCalView();
    draw();
  } catch (err) {
    toast(err.message);
  }
}

function calClick(act, el) {
  if (act === "cal-view") {
    CAL.view = el.dataset.view;
    return loadCalView().then(draw, (err) => toast(err.message));
  }
  if (act === "cal-today") {
    CAL.day = calToday();
    return loadCalView().then(draw, (err) => toast(err.message));
  }
  if (act === "cal-prev" || act === "cal-next") {
    calStep(act === "cal-next" ? 1 : -1);
    return loadCalView().then(draw, (err) => toast(err.message));
  }
  if (act === "cal-day") {
    CAL.day = new Date(el.dataset.day + "T12:00:00");
    CAL.view = "day";
    return loadCalView().then(draw, (err) => toast(err.message));
  }
  if (act === "cal-slot") return calNew(el.dataset.day, +el.dataset.hour);
  if (act === "cal-new") return calNew();
  if (act === "cal-open") return calOpen(el.dataset.uid, el.dataset.cal);
  if (act === "cal-close") {
    CAL.editor = null;
    CAL.ask = null;
    return draw();
  }
  if (act === "cal-pick") return calPick(el);
  if (act === "cal-zone") return calZonePick(el);
  if (act === "cal-scope") {
    if (CAL.editor) CAL.editor.scope = el.dataset.scope;
    const row = el.parentElement;
    if (row) for (const b of row.querySelectorAll("[data-act=cal-scope]")) b.setAttribute("aria-pressed", b === el ? "true" : "false");
    return;
  }
  if (act === "cal-save") return calSave();
  if (act === "cal-ask") {
    CAL.ask = true;
    return draw();
  }
  if (act === "cal-ask-no") {
    CAL.ask = null;
    return draw();
  }
  if (act === "cal-delete") return calDelete(el.dataset.scope || "all");
  if (act === "cal-sync") {
    CAL.syncing = true;
    draw();
    return api("POST", "/api/v1/calendar/sync", {}).then(() => loadCalView()).then(() => {
      CAL.syncing = false;
      draw();
    }, (err) => {
      CAL.syncing = false;
      toast(err.message);
      draw();
    });
  }
  if (act === "cal-settings") {
    CAL.settings = true;
    CAL.editor = null;
    return draw();
  }
  if (act === "cal-settings-close") {
    CAL.settings = false;
    return draw();
  }
  if (act === "cal-toggle") return calToggle(el.dataset.id || "");
  return false;
}

function calToggle(id) {
  if (!id) return;
  const hidden = calHidden().filter((x) => x !== id);
  if (!calHidden().includes(id)) hidden.push(id);
  return setWeb("cal_hidden", hidden.join(",")).then(draw, (err) => toast(err.message));
}

function calPaint() {
  const hour = calHourPx();
  const body = app.querySelector(".cal-hours-body");
  if (body) body.style.setProperty("--cal-hour", hour + "px");
  for (const el of app.querySelectorAll(".cal-block, .cal-box.on")) if (el.dataset.color) el.style.background = el.dataset.color;
  for (const el of app.querySelectorAll(".cal-box:not(.on)")) {
    if (!el.dataset.color) continue;
    el.style.borderColor = el.dataset.color;
    el.style.background = "transparent";
  }
  for (const el of app.querySelectorAll(".cal-block")) {
    const n = +el.dataset.cols || 1;
    const col = +el.dataset.col || 0;
    el.style.top = (+el.dataset.top || 0) + "px";
    el.style.height = Math.max(+el.dataset.h || 22, 22) + "px";
    el.style.left = "calc(" + (col / n) * 100 + "% + 1px)";
    el.style.width = "calc(" + 100 / n + "% - 2px)";
  }
  calEditorBind();
  const box = document.getElementById("cal-hours");
  if (!box || CAL.view === "month" || CAL.view === "agenda") return;
  const key = CAL.view + ":" + calDay(calSpan().from);
  if (CAL.scrolled === key) return;
  const block = box.querySelector(".cal-block");
  if (block && box.clientHeight > 0 && box.scrollHeight > box.clientHeight + 8) box.scrollTop = Math.max(0, block.offsetTop - hour);
  else if (block) block.scrollIntoView({ block: "center" });
  CAL.scrolled = key;
}

function calEditorBind() {
  const form = document.querySelector('[data-cal="edit"]');
  if (!form || form.dataset.bound) return;
  form.dataset.bound = "1";
  const all = form.querySelector('[name="all_day"]');
  if (all) all.addEventListener("change", () => {
    form.classList.toggle("all-day", all.checked);
    if (CAL.editor) CAL.editor.all_day = all.checked;
  });
  const q = form.querySelector('[data-cal="zone"]');
  const list = form.querySelector(".cal-zones");
  if (!q || !list) return;
  const show = () => {
    const selected = (form.querySelector('[name="zone"]') || {}).value || calHereZone();
    list.innerHTML = calZoneRows(q.value === selected.replace(/_/g, " ") ? "" : q.value, selected);
    list.hidden = false;
    q.setAttribute("aria-expanded", "true");
  };
  q.addEventListener("focus", show);
  q.addEventListener("input", show);
}

function calPick(el) {
  const form = el.closest("form");
  const hidden = form && form.querySelector('[name="' + el.dataset.part + '"]');
  if (!hidden) return;
  const kind = el.dataset.kind;
  const current = hidden.value || "";
  const input = document.createElement("input");
  input.type = kind;
  input.className = "cal-native";
  input.value = kind === "date" ? current.slice(0, 10) : current.slice(11, 16);
  el.after(input);
  const apply = () => {
    if (!input.value) return;
    const date = kind === "date" ? input.value : current.slice(0, 10);
    const time = kind === "time" ? input.value : (current.slice(11, 16) || "09:00");
    const next = date + "T" + time;
    hidden.value = next;
    if (CAL.editor) CAL.editor[el.dataset.part] = next;
    const shown = calParts(next);
    el.textContent = kind === "date" ? shown.label : shown.clock;
  };
  input.addEventListener("change", () => (apply(), input.remove()));
  input.addEventListener("blur", () => setTimeout(() => input.remove(), 300));
  if (input.showPicker) input.showPicker();
  else input.focus();
}

function calZonePick(el) {
  const form = el.closest("form");
  if (!form) return;
  const id = el.dataset.zone || "";
  const hidden = form.querySelector('[name="zone"]');
  const q = form.querySelector('[data-cal="zone"]');
  const list = form.querySelector(".cal-zones");
  if (hidden) hidden.value = id;
  if (q) {
    q.value = id.replace(/_/g, " ");
    q.setAttribute("aria-expanded", "false");
  }
  if (CAL.editor) CAL.editor.zone = id;
  if (list) {
    list.innerHTML = calZoneRows("", id);
    list.hidden = true;
  }
}
