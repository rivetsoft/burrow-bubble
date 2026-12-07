// The web Calendar. Occurrences and edits come from the server (rivet-cal). This file only draws.
const CAL = {
  view: "month",
  day: null,
  face: null,
  editor: null,
  ask: null,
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

function calEvents() {
  return (S.cal && S.cal.events) || [];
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

function calSyncLine() {
  const accounts = (S.calAccounts && S.calAccounts.accounts) || [];
  const bad = accounts.find((a) => a.needs_sign_in || a.state === "error");
  if (bad && bad.needs_sign_in) return "Needs signing in again";
  if (bad) return bad.detail || "Couldn't sync";
  if (!accounts.length) return "";
  return "Synced";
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
  const cals = (S.cal && S.cal.calendars) || [];
  let rows = cals.map((c, i) => '<div class="item"><span class="dot" data-color="' + calColor(i) + '"></span><span class="grow ell">' + esc(c.name || "Calendar") + (c.shared_by ? " · " + esc(c.shared_by) : "") + "</span></div>").join("");
  if (!rows) rows = '<p class="muted">No calendars yet.</p>';
  const sync = calSyncLine();
  return '<aside class="cal-side"><div class="pad grow">' + rows + "</div>" + (sync ? '<button class="cal-sync" data-act="cal-sync">' + esc(sync) + "</button>" : "") + "</aside>";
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
    const events = calEvents().filter((ev) => calOn(day, ev)).slice(0, 3);
    const chips = events.map((ev) => '<button class="cal-chip" data-act="cal-open" data-uid="' + esc(ev.uid || "") + '" data-cal="' + esc(ev.calendar_id || "") + '" data-color="' + calColor(ev.calendar) + '">' + esc(ev.summary || "Untitled event") + "</button>").join("");
    h += '<div class="cal-cell' + (here ? "" : " dim") + '" data-act="cal-day" data-day="' + calDay(day) + '"><span class="num">' + day.getDate() + "</span>" + chips + "</div>";
  }
  return h + "</div>";
}

function calHours() {
  const span = calSpan();
  const n = CAL.view === "day" ? 1 : 7;
  const cols = n === 1 ? " days-1" : "";
  let allday = '<div class="cal-allday' + cols + '"><span></span>';
  for (let i = 0; i < n; i++) {
    const day = new Date(span.from);
    day.setDate(span.from.getDate() + i);
    const chips = calEvents().filter((ev) => calOn(day, ev)).slice(0, 2).map((ev) => '<button class="cal-chip" data-act="cal-open" data-uid="' + esc(ev.uid || "") + '" data-cal="' + esc(ev.calendar_id || "") + '" data-color="' + calColor(ev.calendar) + '">' + esc(ev.summary || "Untitled event") + "</button>").join("");
    allday += "<span>" + chips + "</span>";
  }
  allday += "</div>";
  let head = '<div class="cal-week-head' + cols + '"><span></span>';
  for (let i = 0; i < n; i++) {
    const day = new Date(span.from);
    day.setDate(span.from.getDate() + i);
    head += "<span>" + esc(day.toLocaleDateString([], { weekday: "short", day: "numeric" })) + "</span>";
  }
  head += "</div>";
  let body = '<div class="cal-week' + cols + '">';
  for (let h = 0; h < 24; h++) {
    body += '<div class="cal-hour"><span class="gutter">' + (h === 0 ? "" : h) + "</span>";
    for (let i = 0; i < n; i++) {
      const day = new Date(span.from);
      day.setDate(span.from.getDate() + i);
      const events = calEvents().filter((ev) => !ev.all_day && calOn(day, ev));
      const chips = events.map((ev) => {
        const start = calParse(ev.start);
        if (!start || start.getHours() !== h) return "";
        return '<button class="cal-chip" data-act="cal-open" data-uid="' + esc(ev.uid || "") + '" data-cal="' + esc(ev.calendar_id || "") + '" data-color="' + calColor(ev.calendar) + '">' + esc(ev.summary || "Untitled event") + "</button>";
      }).join("");
      body += '<div class="cal-slot" data-act="cal-slot" data-day="' + calDay(day) + '" data-hour="' + h + '">' + chips + "</div>";
    }
    body += "</div>";
  }
  return head + allday + body + "</div>";
}

function calAgenda() {
  if (typeof agenda === "function") return agenda();
  return "";
}

function calGrid() {
  if (CAL.view === "agenda") return calAgenda();
  if (CAL.view === "month") return calMonth();
  return calHours();
}

function calEditor() {
  const e = CAL.editor;
  if (!e) return "";
  const repeats = (CAL.face && CAL.face.repeats) || [];
  const cals = (S.cal && S.cal.calendars) || [];
  const opts = cals.map((c, i) => '<option value="' + esc(c.id || "") + '"' + (c.id === e.calendar ? " selected" : "") + ">" + esc(c.name || "Calendar") + "</option>").join("");
  const ropts = repeats.filter((r) => r.id !== "custom").map((r) => '<option value="' + r.id + '"' + (r.id === e.repeat ? " selected" : "") + ">" + esc(r.label) + "</option>").join("");
  const ask = CAL.ask ? '<div class="row"><span class="grow"></span><button class="btn danger" data-act="cal-delete" data-scope="one">This Event</button><button class="btn danger" data-act="cal-delete" data-scope="all">All Events</button><button class="btn ghost" data-act="cal-ask-no">Keep It</button></div>' : "";
  return '<form class="cal-edit card" data-cal="edit" onsubmit="return false"><h3>' + esc(e.uid ? "Event" : ((CAL.face && CAL.face.new_event) || "New Event")) + '</h3>'
    + '<label class="field"><span>Title</span><input name="summary" value="' + esc(e.summary || "") + '" required></label>'
    + '<label class="field"><span>Location</span><input name="location" value="' + esc(e.location || "") + '"></label>'
    + '<label class="check"><input type="checkbox" name="all_day"' + (e.all_day ? " checked" : "") + "> All day</label>"
    + '<div class="row"><label class="field grow"><span>Starts</span><input name="start" value="' + esc(e.start || "") + '" required></label><label class="field grow"><span>Ends</span><input name="end" value="' + esc(e.end || "") + '" required></label></div>'
    + '<label class="field"><span>Time zone</span><input name="zone" value="' + esc(e.zone || "") + '" placeholder="America/Detroit"></label>'
    + '<label class="field"><span>Calendar</span><select name="calendar">' + opts + "</select></label>"
    + '<label class="field"><span>Repeats</span><select name="repeat">' + ropts + "</select></label>"
    + '<label class="field"><span>Notes</span><textarea name="description">' + esc(e.description || "") + "</textarea></label>"
    + '<div class="row"><button type="button" class="btn ghost" data-act="cal-close">Cancel</button><span class="grow"></span>'
    + (e.uid && e.repeats ? '<button type="button" class="btn dangertext" data-act="cal-ask">Delete</button>' : e.uid ? '<button type="button" class="btn dangertext" data-act="cal-delete" data-scope="all">Delete</button>' : "")
    + '<button type="button" class="btn accent" data-act="cal-save">Save</button></div>' + ask + "</form>";
}

function calScreen() {
  const wide = S.wide;
  const main = calToolbar() + '<div class="cal-grid">' + calGrid() + "</div>" + calEditor() + calAccounts();
  if (!wide) return bar("Calendar", calTitle()) + offlineBanner() + '<div class="scroll cal-app">' + main + "</div>";
  return '<div class="cal-wide">' + calSidebar() + '<section class="cal-main scroll">' + main + "</section></div>";
}

function calOpen(uid, id) {
  const ev = calEvents().find((e) => e.uid === uid && (e.calendar_id || "") === id) || calEvents().find((e) => e.uid === uid);
  if (!ev) return;
  const start = ev.all_day ? (ev.start || "").slice(0, 10) : (ev.start || "").slice(0, 16);
  const end = ev.all_day ? (ev.end || "").slice(0, 10) : (ev.end || "").slice(0, 16);
  CAL.editor = { uid: ev.uid, calendar: ev.calendar_id, summary: ev.summary, location: ev.location, description: ev.description, all_day: ev.all_day, start, end, zone: ev.zone || "", repeat: ev.repeat || "never", repeats: ev.repeats, original: start };
  CAL.ask = null;
  draw();
}

function calNew(day, hour) {
  const d = day || calDay(calStart());
  const h = hour == null ? 9 : hour;
  const start = d + "T" + String(h).padStart(2, "0") + ":00";
  const end = d + "T" + String(h + 1).padStart(2, "0") + ":00";
  const cals = (S.cal && S.cal.calendars) || [];
  CAL.editor = { summary: "", start, end, all_day: false, zone: "", repeat: "never", calendar: (cals[0] && cals[0].id) || "" };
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
  data.scope = e.repeats ? "all" : "";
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
    return api("POST", "/api/v1/calendar/sync", {}).then(() => loadCalView()).then(draw, (err) => toast(err.message));
  }
  return false;
}
