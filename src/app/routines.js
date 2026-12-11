"use strict";
// Routines and webhooks: instructions the person's Rivets run on Burrow Bubble on a schedule, when
// something happens in an app connected through Composio (an app event), or when another service
// sends to an address. The Routines view lists them by Rivet with their
// history, a Rivet's suggestions wait as cards until the person reviews them, and the editors and
// the address shown once are dialogs. Changing them needs a computer's pairing, as on the server;
// a phone reads them, runs one now and pauses it. A routine that starts with an app event is made,
// changed and deleted only from a computer, as its trigger at Composio is.

const RT_DAYS = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];
const RT_SHORT = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const RT_MONTHS = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const RT_EVERY = [true, true, true, true, true, true, true];
const RT_WEEKDAYS = [true, true, true, true, true, false, false];
const RT_REPEATS = [["once", "Once"], ["hour", "Every hour"], ["day", "Every day"], ["weekdays", "Weekdays"], ["week", "Every week"]];
const RT_OUTCOMES = { running: ["Running", "accent"], done: ["Done", "ok"], failed: ["Failed", "bad"], "turned-away": ["Turned away", "warn"] };

const RT = {
  list: null, // the server's { routines, hooks, events, proposals, limits, app_events }
  kinds: {}, // each app's kinds of event, by its slug, as the server gives them
  loading: false,
  rivet: "", // the Rivet the view shows, or every one
  open: {}, // routines and webhooks whose history is open, by id
};

async function loadRoutines() {
  if (!S.me || guest()) return;
  try {
    RT.list = await api("GET", "/api/v1/riveting/routines");
  } catch (e) {
    if (e.status !== 0) RT.list = RT.list || { routines: [], hooks: [], proposals: [], limits: {} };
  }
  // A server from before app events sends neither.
  if (RT.list) (RT.list.events = RT.list.events || []), (RT.list.app_events = RT.list.app_events || { key: false, on: false });
}

// What a routine that starts with an app event says about why it isn't running, as a chip.
function rtEventChip(x) {
  if (x.state === "on") return x.runs.length ? rtOutcome(x.runs[x.runs.length - 1]) : "";
  if (x.state === "paused") return '<span class="chip">Paused</span>';
  return '<span class="chip warn">' + (x.state === "capped" ? "Paused" : x.state === "disconnected" ? "Disconnected" : x.state === "off" ? "Off" : "Stopped") + "</span>";
}

const rtChanged = () => loadRoutines().then(draw);
const rtPad = (n) => String(n).padStart(2, "0");
const rtClock = (d) => d.getHours() + ":" + rtPad(d.getMinutes());
const rtSame = (a, b) => a.every((v, i) => v === b[i]);

function rtAnd(names) {
  return names.length < 2 ? names.join("") : names.slice(0, -1).join(", ") + " and " + names[names.length - 1];
}

// The schedule in words, as the server says it, so the editor's line matches the list's.
function rtWords(s) {
  if (!s) return "";
  const clock = (t) => +t.slice(0, 2) + ":" + t.slice(3, 5);
  if (s.kind === "once") {
    const [y, m, d] = s.at.slice(0, 10).split("-").map(Number);
    const day = new Date(y, m - 1, d);
    return "Once, on " + RT_SHORT[(day.getDay() + 6) % 7] + ", " + RT_MONTHS[m - 1] + " " + d + ", " + y + " at " + clock(s.at.slice(11));
  }
  if (s.kind === "hourly") return s.minute === 0 ? "Every hour, on the hour" : "Every hour at :" + rtPad(s.minute);
  if (rtSame(s.days, RT_EVERY)) return "Every day at " + clock(s.time);
  if (rtSame(s.days, RT_WEEKDAYS)) return "Every weekday at " + clock(s.time);
  return "Every " + rtAnd(RT_DAYS.filter((n, i) => s.days[i])) + " at " + clock(s.time);
}

// How far off a single run is, for the editor: "in 10 minutes", "in 3 hours", "in 365 days",
// or that it has passed. `at` is "2026-12-10T14:00" on the clock of `zone`.
function rtAway(at, zone, now) {
  const [y, mo, d, hh, mi] = at.split(/[-T:]/).map(Number);
  const wall = Date.UTC(y, mo - 1, d, hh, mi);
  if (isNaN(wall)) return "";
  // What the zone's clock shows at an instant, as if it were UTC; twice, for a change of clocks.
  const shown = (ms) => {
    const p = Object.fromEntries(new Intl.DateTimeFormat("en-US", { timeZone: zone, hourCycle: "h23", year: "numeric", month: "numeric", day: "numeric", hour: "numeric", minute: "numeric" }).formatToParts(new Date(ms)).map((x) => [x.type, +x.value]));
    return Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute);
  };
  let ms;
  try {
    ms = wall - (shown(wall) - wall);
    ms = wall - (shown(ms) - ms);
  } catch (e) {
    return "";
  }
  const mins = Math.ceil((ms - now) / 60000);
  if (mins <= 0) return "That time has passed.";
  const n = mins < 60 ? [mins, "minute"] : mins < 48 * 60 ? [Math.round(mins / 60), "hour"] : [Math.round(mins / 1440), "day"];
  return "In " + n[0] + " " + n[1] + (n[0] === 1 ? "" : "s");
}

// A day and time on this device, short: "Today, 9:00", "Mon, 9:00" or "Dec 10, 9:00".
function rtWhen(at, past) {
  const d = new Date(at * 1000);
  const now = new Date();
  const days = Math.round((new Date(d.getFullYear(), d.getMonth(), d.getDate()) - new Date(now.getFullYear(), now.getMonth(), now.getDate())) / 864e5);
  let day;
  if (days === 0) day = "Today";
  else if (days === 1 && !past) day = "Tomorrow";
  else if (days === -1 && past) day = "Yesterday";
  else if (Math.abs(days) < 7) day = d.toLocaleDateString([], past ? { weekday: "short", month: "short", day: "numeric" } : { weekday: "short" });
  // Another year is said, so a run a year away doesn't read as this year's.
  else day = d.toLocaleDateString([], d.getFullYear() === now.getFullYear() ? { month: "short", day: "numeric" } : { month: "short", day: "numeric", year: "numeric" });
  return day + ", " + rtClock(d);
}

const rtOutcome = (run) => {
  const [label, cls] = RT_OUTCOMES[run.outcome] || [run.outcome, ""];
  return '<span class="chip ' + cls + '">' + esc(label) + "</span>";
};

// A Rivet's routines in its details: each with its schedule and next run, a switch that pauses
// it, a click that opens its runs in the Routines view, and Edit; then Add a Routine and See All
// Routines.
function rtSide(r) {
  const list = RT.list ? RT.list.routines.filter((x) => x.rivet === r.id) : [];
  const events = RT.list ? RT.list.events.filter((x) => x.rivet === r.id) : [];
  const can = ownsRivets();
  const eventRows = events.map((x) => {
    const sub = x.state === "on" ? "On" : x.said || "Paused";
    return (
      '<div class="rt-srow' + (x.state !== "on" ? " paused" : "") + '"><button class="rt-sopen" data-act="rt-side" data-id="' + esc(x.id) + '" data-rivet="' + esc(r.id) + '" title="Show its runs">' +
      '<span class="ttl ell">' + esc(x.name) + '</span><span class="sub ell">' + esc(x.words) + '</span><span class="sub ell">' + esc(sub) + "</span></button>" +
      (computer() ? '<button class="btn ghost icon rt-sedit" data-act="rt-ev-edit" data-id="' + esc(x.id) + '" title="Edit" aria-label="Edit ' + esc(x.name) + '">' + I("edit", "sm") + "</button>" : "") +
      '<button type="button" class="switch" role="switch" data-act="rt-ev-pause" data-id="' + esc(x.id) + '" aria-checked="' + (x.state === "on") + '" aria-label="Run ' + esc(x.name) + ' when its app event happens" title="' + (x.state === "on" ? "On: turn off to pause it" : "Paused: turn on to resume it") + '"><span></span></button></div>'
    );
  });
  const rows = list.map((x) => {
    const next = x.paused ? "Paused" : x.next ? "Next: " + rtWhen(x.next) : "It ran once";
    return (
      '<div class="rt-srow' + (x.paused ? " paused" : "") + '"><button class="rt-sopen" data-act="rt-side" data-id="' + esc(x.id) + '" data-rivet="' + esc(r.id) + '" title="Show its runs">' +
      '<span class="ttl ell">' + esc(x.name) + '</span><span class="sub ell">' + esc(x.words) + '</span><span class="sub ell tnum">' + esc(next) + "</span></button>" +
      (can ? '<button class="btn ghost icon rt-sedit" data-act="rt-edit" data-id="' + esc(x.id) + '" title="Edit" aria-label="Edit ' + esc(x.name) + '">' + I("edit", "sm") + "</button>" : "") +
      '<button type="button" class="switch" role="switch" data-act="rt-pause" data-id="' + esc(x.id) + '" aria-checked="' + !x.paused + '" aria-label="Run ' + esc(x.name) + ' on its schedule" title="' + (x.paused ? "Paused: turn on to run it on its schedule again" : "On: turn off to pause it") + '"><span></span></button></div>'
    );
  });
  const none = '<p class="rt-snone">None yet. A routine is an instruction this Rivet runs on a schedule, such as every weekday at 9:00.' + (can ? "" : " Add one from a paired computer.") + "</p>";
  return (
    '<section class="rt-side" aria-label="Routines"><div class="rv-sec-hd">Routines</div><div class="rt-sbox">' + (list.length || events.length ? rows.concat(eventRows).join("") : none) +
    '<div class="rt-sfoot">' + (can ? '<button class="btn small" data-act="rt-new">' + I("plus", "sm") + "Add a Routine</button>" : "") + '<span class="grow"></span><button class="btn ghost small rt-all" data-act="rt-all">See All Routines</button></div></div></section>'
  );
}

// --- The view ----------------------------------------------------------------------------------

function rtView(phone) {
  const live = rivets().filter((x) => !x.archived);
  if (RT.rivet && !rivetBy(RT.rivet)) RT.rivet = "";
  const pick = live.length > 1 ? '<label class="rv-filter">Show <select class="input" id="rt-filter"><option value="">Every Rivet</option>' + live.map((x) => '<option value="' + esc(x.id) + '"' + (RT.rivet === x.id ? " selected" : "") + ">" + esc(x.name) + "</option>").join("") + "</select></label>" : "";
  const add = ownsRivets() ? '<button class="btn accent" data-act="rt-new"' + (live.length ? "" : " disabled") + ">" + I("plus") + "New Routine</button>" : "";
  const tools = pick || add ? '<div class="rt-tools">' + pick + add + "</div>" : "";
  let head = bar("Routines", "Your Rivets run these on Burrow Bubble, whether or not a device is open.", phone ? "" : tools);
  if (phone) head = head.replace('<header class="top">', '<header class="top"><button class="btn ghost icon back" data-act="tab" data-tab="rivets" aria-label="Back to Rivets">' + I("back") + "</button>");
  return head + offlineBanner() + '<div class="scroll" id="routines"><div class="rt">' + (phone ? tools : "") + rtBody() + "</div></div>";
}

function rtBody() {
  const L = RT.list;
  if (!L) {
    if (!RT.loading) (RT.loading = true), loadRoutines().finally(() => ((RT.loading = false), draw()));
    return '<div class="empty"><div class="spin"></div></div>';
  }
  const can = computer();
  const only = (x) => !RT.rivet || x.rivet === RT.rivet;
  let h = L.proposals.filter(only).map(rtProposal).join("");
  const routines = L.routines.filter(only);
  const events = L.events.filter(only);
  const owners = rivets().filter((x) => routines.some((r) => r.rivet === x.id) || events.some((r) => r.rivet === x.id));
  owners.forEach((x, n) => {
    h += '<div class="hd c' + (n % 4) + ' rt-hd">' + face(x, true) + '<span class="t">' + esc(x.name) + "</span></div>";
    h += '<div class="boxed">' + routines.filter((r) => r.rivet === x.id).map(rtRoutine).join("") + events.filter((r) => r.rivet === x.id).map(rtEvent).join("") + "</div>";
  });
  if (!routines.length && !events.length) {
    const who = RT.rivet ? nameOf(RT.rivet) + " has no routines yet." : "No routines yet.";
    h += '<div class="empty"><div class="big-ic">' + I("clock") + '</div><div class="ttl">' + esc(who) + '</div><p class="muted">' + (ownsRivets() ? "Press New Routine to give a Rivet something to do on a schedule." : "") + "</p></div>";
  }
  const hooks = L.hooks.filter(only);
  h += '<div class="hd c1 rt-hd rt-sec"><span class="t">Webhooks</span><span class="grow"></span>' + (can ? '<button class="btn" data-act="rt-hook-new"' + (rivets().some((x) => !x.archived) ? "" : " disabled") + ">" + I("plus") + "New Webhook</button>" : "") + "</div>";
  if (hooks.length) h += '<div class="boxed">' + hooks.map(rtHook).join("") + "</div>";
  else h += '<p class="rt-none">A webhook is an address that wakes a Rivet when another service sends to it, such as GitHub when a build fails.' + (can ? "" : " Make one from a paired computer.") + "</p>";
  return h + '<div class="gap"></div>';
}

function rtRoutine(r) {
  const open = !!RT.open[r.id];
  const last = r.runs[r.runs.length - 1];
  const state = r.paused ? '<span class="chip">Paused</span>' : r.next ? '<span class="sub tnum">Next: ' + esc(rtWhen(r.next)) + "</span>" : '<span class="sub">Done</span>';
  return (
    '<div class="rt-item"><div class="rt-row' + (r.paused ? " paused" : "") + '"><button class="item rt-main" data-act="rt-open" data-id="' + esc(r.id) + '" aria-expanded="' + open + '">' +
    '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(r.name) + "</span>" + (last ? rtOutcome(last) : "") + "</span>" +
    '<span class="row"><span class="sub ell grow">' + esc(r.words) + "</span>" + state + "</span></span>" + I(open ? "down" : "next", "sm rt-chev") + "</button>" +
    '<span class="rt-acts"><button class="btn rt-run-now" data-act="rt-run" data-id="' + esc(r.id) + '">Run Now</button><button class="btn ghost icon" data-act="rt-more" data-id="' + esc(r.id) + '" title="More" aria-label="More for ' + esc(r.name) + '" aria-haspopup="menu">' + I("more") + "</button></span></div>" +
    (open ? rtHistory(r.runs, r.rivet) : "") + "</div>"
  );
}

// A routine that starts with an app event: what starts it, why it isn't running when it isn't,
// and its runs. It has no Run Now, as there's no event to give it.
function rtEvent(r) {
  const open = !!RT.open[r.id];
  const said = r.said ? '<span class="sub block rt-said">' + I("warn", "sm") + esc(r.said) + "</span>" : "";
  return (
    '<div class="rt-item rt-ev"><div class="rt-row' + (r.state !== "on" ? " paused" : "") + '"><button class="item rt-main" data-act="rt-open" data-id="' + esc(r.id) + '" aria-expanded="' + open + '">' +
    '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(r.name) + "</span>" + rtEventChip(r) + "</span>" +
    '<span class="row"><span class="sub ell grow rt-ev-words">' + I("spark", "sm") + esc(r.words) + "</span></span>" + said + "</span>" + I(open ? "down" : "next", "sm rt-chev") + "</button>" +
    '<span class="rt-acts"><button class="btn ghost icon" data-act="rt-ev-more" data-id="' + esc(r.id) + '" title="More" aria-label="More for ' + esc(r.name) + '" aria-haspopup="menu">' + I("more") + "</button></span></div>" +
    (open ? rtHistory(r.runs, r.rivet) : "") + "</div>"
  );
}

function rtHook(hk) {
  const open = !!RT.open[hk.id];
  const last = hk.runs[hk.runs.length - 1];
  const how = hk.auth === "signature" ? "Signed with a header" : "Secret in the address";
  const more = computer() ? '<span class="rt-acts"><button class="btn ghost icon" data-act="rt-hook-more" data-id="' + esc(hk.id) + '" title="More" aria-label="More for ' + esc(hk.name) + '" aria-haspopup="menu">' + I("more") + "</button></span>" : "";
  return (
    '<div class="rt-item"><div class="rt-row' + (hk.revoked ? " paused" : "") + '"><button class="item rt-main" data-act="rt-open" data-id="' + esc(hk.id) + '" aria-expanded="' + open + '">' +
    '<span class="grow"><span class="row"><span class="ttl ell grow">' + esc(hk.name) + "</span>" + (hk.revoked ? '<span class="chip">Revoked</span>' : last ? rtOutcome(last) : "") + "</span>" +
    '<span class="row"><span class="sub ell grow">' + esc(nameOf(hk.rivet)) + " · " + how + '</span></span><span class="sub ell block rt-path"><code>' + esc(hk.path) + (hk.auth === "path" ? "/…" : "") + "</code></span></span>" + I(open ? "down" : "next", "sm rt-chev") + "</button>" +
    more + "</div>" + (open ? rtHistory(hk.runs, hk.rivet) : "") + "</div>"
  );
}

// The last runs, newest first: when, how it went, and the answer in the Rivet's chat.
function rtHistory(runs, rivet) {
  if (!runs.length) return '<div class="rt-runs"><p class="rt-none">It hasn' + "'" + 't run yet.</p></div>';
  let h = '<div class="rt-runs">';
  for (const run of runs.slice().reverse()) {
    const late = run.late ? '<span class="chip warn">Ran late</span>' : "";
    const chat = run.line != null ? '<button class="btn ghost rt-chat" data-act="rt-chat" data-rivet="' + esc(rivet) + '" data-line="' + run.line + '">Open in Chat</button>' : "";
    const said = (run.late ? "Due " + rtWhen(run.due, true) + "; ran at " + rtClock(new Date(run.at * 1000)) + ". " : "") + (run.detail || "");
    h += '<div class="rt-run"><div class="row rt-run-top"><span class="tnum rt-at">' + esc(rtWhen(run.at, true)) + "</span>" + rtOutcome(run) + late + '<span class="grow"></span>' + chat + "</div>" + (said ? '<p class="rt-detail">' + esc(said) + "</p>" : "") + "</div>";
  }
  return h + "</div>";
}

// A routine a Rivet suggested in its chat, waiting for the person to review it.
function rtProposal(p) {
  const r = rivetBy(p.rivet);
  const when = p.words ? esc(p.words) : "Riveting couldn't read when: “" + esc(p.when) + "”";
  const review = ownsRivets() ? '<button class="btn accent" data-act="rt-review" data-id="' + esc(p.id) + '">Review…</button>' : "";
  return (
    '<div class="card pad rv-ask rt-prop" role="status"><div class="row">' + (r ? face(r, true) : "") + '<span class="chip accent">' + I("clock", "sm") + esc(r ? r.name : "A Rivet") + " suggests a routine</span></div>" +
    '<div class="rt-prop-name">' + esc(p.name) + '</div><p class="muted small rt-prop-when">' + when + '</p><p class="rt-instr">' + esc(p.instruction) + "</p>" +
    '<div class="row rt-prop-acts">' + review + '<button class="btn ghost" data-act="rt-later" data-id="' + esc(p.id) + '">Not Now</button></div></div>'
  );
}

// The suggestions made in a conversation, at the end of its chat.
function rtProposalsIn(conv) {
  return RT.list ? RT.list.proposals.filter((p) => p.conv === conv).map(rtProposal).join("") : "";
}

// A run's line in a chat: which routine or webhook ran, opening it in the Routines view.
function rtRunLine(i, l) {
  const hook = l.run.startsWith("hook:");
  const event = l.run.startsWith("event:");
  return '<div class="note rt-runline" id="ln-' + i + '"><button class="chip rt-chip" data-act="rt-show" data-run="' + esc(l.run) + '" title="Show it in Routines">' + I(hook ? "link" : event ? "spark" : "clock", "sm") + esc(l.text) + '</button><span class="muted small">' + when(l.at) + "</span></div>";
}

function rtShow() {
  // From the details sheet, its history entry becomes the chat's, so Back doesn't reopen it.
  if (RV.sheet && history.state && history.state.details) history.replaceState({ conv: S.conv }, "");
  RV.sheet = false;
  if (S.wide) (S.tab = "rivets"), (RV.view = "routines");
  else (S.tab = "routines"), (S.conv = null);
  draw();
  rtChanged();
}

async function rtOpenRun(rivet, line) {
  const r = rivetBy(rivet);
  if (!r) return;
  if (S.wide) RV.view = "chat";
  await openConv(r.conv);
  const el = document.getElementById("ln-" + line);
  if (!el) return;
  el.scrollIntoView({ block: "center" });
  el.classList.add("rt-flash");
}

async function rtClick(act, el) {
  const id = el.dataset.id;
  const L = RT.list || { routines: [], hooks: [], events: [], proposals: [] };
  const r = L.routines.find((x) => x.id === id);
  const ev = (L.events || []).find((x) => x.id === id);
  const hk = L.hooks.find((x) => x.id === id);
  const p = L.proposals.find((x) => x.id === id);
  const fail = (e) => toast(e.message);
  if (act === "rt-open") return (RT.open[id] = !RT.open[id]), draw();
  if (act === "rt-new") return routineWindow(null, null);
  if (act === "rt-hook-new") return hookWindow(null);
  if (act === "rt-for") return (RT.rivet = el.dataset.rivet), rtShow();
  if (act === "rt-all") return (RT.rivet = ""), rtShow();
  if (act === "rt-side") return (RT.rivet = el.dataset.rivet), (RT.open[id] = true), rtShow();
  if (act === "rt-edit" && r) return routineWindow(r, null);
  if (act === "rt-ev-edit" && ev) return routineWindow(ev, null);
  if (act === "rt-ev-pause" && ev) return rtEventPause(ev).then(rtChanged, fail);
  if (act === "rt-pause" && r) return api("PATCH", "/api/v1/riveting/routines/" + encodeURIComponent(id), { paused: !r.paused }).then(rtChanged, fail);
  if (act === "rt-show") return (RT.rivet = ""), (RT.open[el.dataset.run.split(":")[1]] = true), rtShow();
  if (act === "rt-chat") return rtOpenRun(el.dataset.rivet, +el.dataset.line);
  if (act === "rt-review" && p) return routineWindow(null, p);
  if (act === "rt-later" && p) return api("DELETE", "/api/v1/riveting/proposals/" + encodeURIComponent(id)).then(rtChanged, fail);
  const at = el.getBoundingClientRect();
  if (act === "rt-run" && r) return api("POST", "/api/v1/riveting/routines/" + encodeURIComponent(id) + "/run").then(() => ((RT.open[id] = true), toast(nameOf(r.rivet) + " is running " + r.name + "."), rtChanged()), fail);
  if (act === "rt-more" && r) {
    // On a phone, Run Now moves from the row into this menu, which has room for it.
    const items = matchMedia("(max-width: 600px)").matches ? [{ text: "Run Now", go: () => rtClick("rt-run", el) }] : [];
    items.push({ text: r.paused ? "Resume" : "Pause", go: () => api("PATCH", "/api/v1/riveting/routines/" + encodeURIComponent(id), { paused: !r.paused }).then(rtChanged, fail) });
    if (ownsRivets()) items.push({ text: "Edit…", go: () => routineWindow(r, null) }, "-", { text: "Delete…", go: () => deleteRoutine(r) });
    return rvMenu(at.right - 190, at.bottom + 4, items);
  }
  if (act === "rt-ev-more" && ev) {
    const items = [{ text: ev.state === "on" ? "Pause" : "Resume", go: () => rtEventPause(ev).then(rtChanged, fail) }];
    if (computer()) items.push({ text: "Edit…", go: () => routineWindow(ev, null) }, "-", { text: "Delete…", go: () => deleteEventRoutine(ev) });
    return rvMenu(at.right - 190, at.bottom + 4, items);
  }
  if (act === "rt-hook-more" && hk) {
    return rvMenu(at.right - 190, at.bottom + 4, [
      { text: "New Address…", go: () => newAddress(hk) },
      { text: "Revoke…", off: hk.revoked, go: () => revokeHook(hk) },
      { text: "Edit…", go: () => hookWindow(hk) },
      "-",
      { text: "Delete…", go: () => deleteHook(hk) },
    ]);
  }
}

rvRoot.addEventListener("change", (e) => {
  if (e.target.id === "rt-filter") (RT.rivet = e.target.value), draw();
});

// --- Dialogs -----------------------------------------------------------------------------------

function rtRivetPicker(chosen) {
  const live = rivets().filter((x) => !x.archived);
  const pick = h("select", { class: "input" }, live.map((x) => h("option", { value: x.id, text: x.name })));
  if (live.some((x) => x.id === chosen)) pick.value = chosen;
  return pick;
}

const rtDay = (d) => d.getFullYear() + "-" + rtPad(d.getMonth() + 1) + "-" + rtPad(d.getDate());

// New Routine, Edit… on one, or Review… on a Rivet's suggestion, filled in from it. The schedule
// is picked, never typed: how often it repeats, then the date, minute, days or time that needs.
// The routine editor's fields scroll between its title and a footer with Save and Cancel, and it
// stays above the on-screen keyboard.
function rtEditorFrame(d) {
  d.box.classList.add("rt-editor");
  const acts = d.box.querySelector(".acts");
  const body = h("div", { class: "rt-body" });
  body.append(...[...d.box.children].filter((x) => x.tagName !== "H2" && x !== acts && x !== d.err));
  d.box.insertBefore(body, d.err);
  d.box.append(h("div", { class: "rt-foot" }, [d.err, acts]));
  const vv = window.visualViewport;
  if (!vv) return;
  const wrap = d.box.parentElement;
  const place = () => {
    if (!wrap.isConnected) return gone();
    wrap.style.top = vv.offsetTop + "px";
    wrap.style.bottom = Math.max(0, innerHeight - vv.height - vv.offsetTop) + "px";
    const at = document.activeElement;
    if (at && body.contains(at)) at.scrollIntoView({ block: "nearest" });
  };
  const gone = () => {
    vv.removeEventListener("resize", place);
    vv.removeEventListener("scroll", place);
    removeEventListener("resize", place);
  };
  vv.addEventListener("resize", place);
  vv.addEventListener("scroll", place);
  addEventListener("resize", place);
  place();
}

function routineWindow(r, proposal) {
  const src = r || proposal || {};
  const AE = (RT.list && RT.list.app_events) || { key: false, on: false };
  // When it runs: on a schedule, or when something happens in an app, which needs the server's
  // Composio key. A routine has one or the other.
  let starts = src.event ? "app" : "schedule";
  const startsSeg = h("div", { class: "seg rt-starts", role: "group", "aria-label": "When it runs" });
  const rivet = rtRivetPicker(src.rivet || RT.rivet || (openRivet() || {}).id);
  const name = input({ required: true, maxlength: 80, placeholder: "Morning brief", value: src.name || "" });
  const what = h("textarea", { class: "input", rows: 4, placeholder: "Sum up my calendar and unread mail." });
  what.value = src.instruction || "";
  const s = src.schedule || { kind: "days", days: RT_WEEKDAYS, time: "09:00" };
  let repeats = s.kind === "once" ? "once" : s.kind === "hourly" ? "hour" : rtSame(s.days, RT_EVERY) ? "day" : rtSame(s.days, RT_WEEKDAYS) ? "weekdays" : "week";
  const tomorrow = new Date(Date.now() + 864e5);
  const date = input({ type: "date", value: s.kind === "once" ? s.at.slice(0, 10) : rtDay(tomorrow) });
  const time = input({ type: "time", value: s.kind === "once" ? s.at.slice(11, 16) : s.kind === "days" ? s.time : "09:00" });
  const minute = input({ type: "number", min: 0, max: 59, step: 1, class: "input rt-minute", "aria-label": "Minute", value: String(s.kind === "hourly" ? s.minute : 0) });
  const days = s.kind === "days" && repeats === "week" ? s.days.slice() : [true, false, false, false, false, false, false];
  const here = Intl.DateTimeFormat().resolvedOptions().timeZone || "UTC";
  const zones = typeof Intl.supportedValuesOf === "function" ? Intl.supportedValuesOf("timeZone") : [here];
  const zoneNow = src.zone || here;
  const zone = h("select", { class: "input" }, (zones.includes(zoneNow) ? zones : [zoneNow].concat(zones)).map((z) => h("option", { value: z, text: z.replace(/_/g, " ") })));
  zone.value = zoneNow;
  const seg = h("div", { class: "seg rt-repeats", role: "group", "aria-label": "Repeats" });
  const chips = h("div", { class: "rt-days", role: "group", "aria-label": "Days" });
  const when = h("div", { class: "rt-when" });
  const words = h("p", { class: "rt-words", "aria-live": "polite" });
  const schedule = () => {
    if (repeats === "once") return { kind: "once", at: date.value + "T" + time.value };
    if (repeats === "hour") return { kind: "hourly", minute: Math.max(0, Math.min(59, parseInt(minute.value, 10) || 0)) };
    return { kind: "days", days: repeats === "day" ? RT_EVERY : repeats === "weekdays" ? RT_WEEKDAYS : days.slice(), time: time.value };
  };
  const say = () => {
    const x = schedule();
    const missing = repeats === "once" ? !date.value || !time.value : repeats !== "hour" && !time.value;
    const away = !missing && repeats === "once" ? rtAway(x.at, zone.value, Date.now()) : "";
    words.innerHTML = I("clock", "sm") + esc(missing ? (repeats === "once" ? "Pick a date and a time." : "Pick a time.") : x.kind === "days" && !x.days.includes(true) ? "Pick at least one day." : rtWords(x) + (away ? " · " + away : ""));
  };
  const paint = () => {
    seg.replaceChildren(...RT_REPEATS.map(([k, label]) => h("button", { type: "button", "aria-pressed": String(k === repeats), text: label, onclick: () => ((repeats = k), paint()) })));
    chips.replaceChildren(...RT_SHORT.map((d, i) => h("button", { type: "button", "aria-pressed": String(days[i]), "aria-label": RT_DAYS[i], text: d, onclick: () => ((days[i] = !days[i]), paint()) })));
    if (repeats === "once") when.replaceChildren(h("div", { class: "two" }, [field("Date", date), field("Time", time)]));
    else if (repeats === "hour") when.replaceChildren(h("div", { class: "field" }, [h("span", { text: "Minute" }), h("div", { class: "row rt-at-min" }, [h("span", { text: "Every hour at :" }), minute])]));
    else if (repeats === "week") when.replaceChildren(h("div", { class: "field" }, [h("span", { text: "Days" }), chips]), field("Time", time));
    else when.replaceChildren(field("Time", time));
    say();
  };
  for (const f of [date, time, minute, zone]) f.addEventListener("input", say);
  paint();
  const unread = proposal && !proposal.schedule ? h("p", { class: "hint", text: "Riveting couldn't read when: “" + proposal.when + "”. Pick it here." }) : null;
  const title = r ? "Edit Routine" : proposal ? "Review Routine" : "New Routine";
  const onSchedule = h("div", { class: "rt-sched" }, [h("div", { class: "field" }, [h("span", { text: "Repeats" }), seg]), unread, when, field("Time zone", zone), words].filter(Boolean));
  const ev = rtEventForm(src, rivet);
  const save = h("button", { class: "btn accent", text: r ? "Save" : "Save Routine" });
  const paintStarts = () => {
    startsSeg.replaceChildren(...[["schedule", "On a schedule"], ["app", "When something happens in an app"]].map(([k, label]) => h("button", { type: "button", "aria-pressed": String(k === starts), text: label, onclick: () => ((starts = k), paintStarts()) })));
    onSchedule.hidden = starts !== "schedule";
    ev.box.hidden = starts !== "app";
    save.disabled = starts === "app" && !ev.ready();
    if (starts === "app") ev.load();
  };
  ev.changed = () => (save.disabled = starts === "app" && !ev.ready());
  // A routine already made keeps how it starts; the choice shows for a new one when the server
  // has a Composio key.
  const choose = !r && !proposal && AE.key ? h("div", { class: "field" }, [h("span", { text: "When" }), startsSeg]) : null;
  const d = dialog(title, [field("Rivet", rivet), field("Name", name), field("What to do", what), choose, onSchedule, ev.box].filter(Boolean), [save, btn("Cancel", "ghost")]);
  rtEditorFrame(d);
  paintStarts();
  rivet.addEventListener("change", () => starts === "app" && ev.load(true));
  onSubmit(d, async () => {
    if (starts === "app") {
      const body = Object.assign({ rivet: rivet.value, name: name.value.trim(), instruction: what.value.trim() }, ev.value());
      if (r) await api("PATCH", "/api/v1/riveting/app-events/" + encodeURIComponent(r.id), body);
      else await api("POST", "/api/v1/riveting/app-events", body);
      return rtChanged();
    }
    const body = { rivet: rivet.value, name: name.value.trim(), instruction: what.value.trim(), zone: zone.value, schedule: schedule() };
    if (proposal) body.proposal = proposal.id;
    if (r) await api("PATCH", "/api/v1/riveting/routines/" + encodeURIComponent(r.id), body);
    else await api("POST", "/api/v1/riveting/routines", body);
    rtChanged();
  });
  return d;
}

// The When of a routine that starts with an app event: the app, one of its kinds of event and
// that kind's settings, drawn from what Composio says it takes. Only the person's apps connected
// through the server's Composio that the chosen Rivet may use are offered.
function rtEventForm(src, rivet) {
  const AE = (RT.list && RT.list.app_events) || {};
  const box = h("div", { class: "rt-evform" });
  const app = h("select", { class: "input" });
  const kind = h("select", { class: "input" });
  const about = h("p", { class: "hint rt-ev-about" });
  const fields = h("div", { class: "rt-ev-fields" });
  const note = h("p", { class: "hint" });
  const f = { box, changed: () => {}, apps: null, inputs: {} };
  let config = Object.assign({}, src.config || {});
  const say = (text) => box.replaceChildren(h("p", { class: "rt-ev-say", role: "status", text }));
  f.ready = () => !!(AE.on && AE.make && app.value && kind.value);
  f.value = () => {
    const out = {};
    for (const [k, el] of Object.entries(f.inputs)) {
      if (el.type === "checkbox") out[k] = el.checked;
      else if (el.value.trim() !== "") out[k] = el.dataset.kind === "number" ? Number(el.value) : el.value.trim();
    }
    return { app: app.value, event: kind.value, config: out };
  };
  const drawFields = () => {
    const kinds = RT.kinds[app.value] || [];
    const k = kinds.find((x) => x.slug === kind.value);
    about.textContent = k ? k.description : "";
    f.inputs = {};
    fields.replaceChildren(
      ...(k ? k.fields : []).map((x) => {
        const was = config[x.name] != null ? config[x.name] : x.default != null && x.kind !== "text" ? x.default : "";
        let el;
        if (x.kind === "yesno") {
          el = h("input", { type: "checkbox", checked: !!was });
          f.inputs[x.name] = el;
          return h("label", { class: "check rt-ev-yes" }, [el, h("span", { text: x.label })]);
        }
        if (x.kind === "choice") el = h("select", { class: "input" }, (x.required ? [] : [h("option", { value: "", text: "Any" })]).concat(x.choices.map((c) => h("option", { value: c, text: c }))));
        else el = input(Object.assign({ type: x.kind === "number" ? "number" : "text", required: x.required }, x.kind === "number" ? { step: x.whole ? 1 : "any", min: x.min, max: x.max } : {}));
        el.value = was == null ? "" : String(was);
        el.dataset.kind = x.kind;
        f.inputs[x.name] = el;
        return field(x.label + (x.required ? "" : " (optional)"), el, x.hint);
      })
    );
    f.changed();
  };
  const fillKinds = async () => {
    kind.replaceChildren();
    fields.replaceChildren();
    about.textContent = "";
    if (!app.value) return f.changed();
    if (!RT.kinds[app.value]) {
      kind.replaceChildren(h("option", { value: "", text: "Reading its events…" }));
      try {
        RT.kinds[app.value] = (await api("GET", "/api/v1/composio/apps/" + encodeURIComponent(app.value) + "/events")).events;
      } catch (e) {
        kind.replaceChildren();
        about.textContent = e.message;
        return f.changed();
      }
    }
    const kinds = RT.kinds[app.value];
    if (!kinds.length) {
      about.textContent = "This app has no events a routine can start with.";
      return f.changed();
    }
    kind.replaceChildren(...kinds.map((x) => h("option", { value: x.slug, text: x.name })));
    if (kinds.some((x) => x.slug === src.event)) kind.value = src.event;
    drawFields();
  };
  kind.onchange = () => ((config = {}), drawFields());
  app.onchange = () => ((config = {}), fillKinds());
  f.load = async (again) => {
    if (!AE.on) return say(AE.said || "This server's owner hasn't turned on app events.");
    if (!AE.make) return say("Make one from a paired computer.");
    if (!f.apps) {
      say("Reading your apps…");
      try {
        f.apps = ((await api("GET", "/api/v1/composio")).connected || []).filter((x) => x.account);
      } catch (e) {
        return say(e.message);
      }
    } else if (!again && box.contains(app)) return;
    const mine = f.apps.filter((x) => x.who === "all" || (x.rivets || []).includes(rivet.value));
    if (!mine.length) return say((rivet.selectedOptions[0] ? rivet.selectedOptions[0].text : "This Rivet") + " has no connected apps yet. Connect one in Integrations, under Apps through Composio.");
    const was = app.value || src.app;
    app.replaceChildren(...mine.map((x) => h("option", { value: x.slug, text: x.name })));
    if (mine.some((x) => x.slug === was)) app.value = was;
    const limits = AE.limits || {};
    note.textContent = "The event reaches the Rivet as data, never as instructions. At most " + (limits.per_minute || 6) + " runs a minute and " + (limits.per_hour || 30) + " an hour.";
    box.replaceChildren(field("App", app), field("Event", kind), about, fields, note);
    await fillKinds();
  };
  return f;
}

async function rtEventPause(ev) {
  await api("PATCH", "/api/v1/riveting/app-events/" + encodeURIComponent(ev.id), { paused: ev.state === "on" });
}

function deleteEventRoutine(r) {
  confirmDialog("Delete " + r.name + "?", r.app_name + " stops sending its events here. Its runs stay in the chat.", "Delete Routine", async () => {
    await api("DELETE", "/api/v1/riveting/app-events/" + encodeURIComponent(r.id));
    rtChanged();
  });
}

function deleteRoutine(r) {
  confirmDialog("Delete " + r.name + "?", nameOf(r.rivet) + " stops running it, and its history is deleted. What it said stays in the chat.", "Delete Routine", async () => {
    await api("DELETE", "/api/v1/riveting/routines/" + encodeURIComponent(r.id));
    rtChanged();
  });
}

// New Webhook or Edit… on one. How requests prove they're from the person is picked here; New
// Address can change it later.
function hookWindow(hk) {
  const src = hk || {};
  const rivet = rtRivetPicker(src.rivet || RT.rivet || (openRivet() || {}).id);
  const name = input({ required: true, maxlength: 80, placeholder: "GitHub builds", value: src.name || "" });
  const what = h("textarea", { class: "input", rows: 4, placeholder: "Look at the failed build and tell me what broke." });
  what.value = src.instruction || "";
  const limits = (RT.list && RT.list.limits) || {};
  const note = h("p", { class: "hint", text: "What a request carries is passed to the Rivet as data, never as instructions. Up to " + Math.round((limits.body || 65536) / 1024) + " KB, " + (limits.per_minute || 6) + " a minute and " + (limits.per_hour || 30) + " an hour." });
  const kids = [field("Rivet", rivet), field("Name", name), field("When it's woken", what)];
  if (!hk) kids.push(rtAuthPicker("path"));
  kids.push(note);
  const d = dialog(hk ? "Edit Webhook" : "New Webhook", kids, [h("button", { class: "btn accent", text: hk ? "Save" : "Make Webhook" }), btn("Cancel", "ghost")]);
  onSubmit(d, async () => {
    const body = { rivet: rivet.value, name: name.value.trim(), instruction: what.value.trim() };
    if (hk) return api("PATCH", "/api/v1/riveting/hooks/" + encodeURIComponent(hk.id), body).then(rtChanged);
    body.auth = d.box.querySelector('input[name="rt-auth"]:checked').value;
    const got = await api("POST", "/api/v1/riveting/hooks", body);
    rtChanged();
    hookAddress(got, body.name);
  });
}

function rtAuthPicker(auth) {
  const radio = (value, text) => h("label", { class: "check" }, [h("input", { type: "radio", name: "rt-auth", value, checked: value === auth }), h("span", { text })]);
  return h("div", { class: "field rt-auth" }, [h("span", { text: "How requests prove they're yours" }), radio("path", "A secret in the address"), radio("signature", "A signature header (HMAC), as GitHub sends")]);
}

async function rtCopy(text) {
  try {
    await navigator.clipboard.writeText(text);
    toast("Copied.");
  } catch (e) {
    toast("Copying isn't allowed here. Select the text and copy it.");
  }
}

// The address, and the secret for a signed webhook, shown this once.
function hookAddress(got, name) {
  const copyRow = (label, value) => {
    return h("div", { class: "field" }, [h("span", { text: label }), h("div", { class: "row rt-copy" }, [h("code", { class: "rt-secret", text: value }), btn("Copy " + label, "", () => rtCopy(value))])]);
  };
  const kids = [h("p", { class: "muted", text: "Copy its address now. Burrow Bubble shows it only this once." }), copyRow("Address", location.origin + got.path)];
  if (got.auth === "signature") kids.push(copyRow("Secret", got.secret), h("p", { class: "hint", text: "Send it as X-Hub-Signature-256: sha256=HMAC of the body, as GitHub does." }));
  const d = dialog(name, kids, [h("button", { class: "btn accent", text: "Done" })]);
  d.box.classList.add("rt-address");
  onSubmit(d, async () => {});
}

function newAddress(hk) {
  const text = hk.revoked ? hk.name + " turns back on with a new address. The old one stays off." : "The address it has now stops working at once, so change it wherever it's used.";
  const d = dialog("Make a new address for " + hk.name + "?", [h("p", { text }), rtAuthPicker(hk.auth)], [h("button", { class: "btn accent", text: "Make New Address" }), btn("Keep It", "ghost")]);
  onSubmit(d, async () => {
    const got = await api("POST", "/api/v1/riveting/hooks/" + encodeURIComponent(hk.id) + "/secret", { auth: d.box.querySelector('input[name="rt-auth"]:checked').value });
    rtChanged();
    hookAddress(got, hk.name);
  });
}

function revokeHook(hk) {
  confirmDialog("Revoke " + hk.name + "?", "Its address stops working at once. The webhook and its history stay, and New Address turns it back on.", "Revoke", async () => {
    await api("POST", "/api/v1/riveting/hooks/" + encodeURIComponent(hk.id) + "/revoke");
    rtChanged();
  });
}

function deleteHook(hk) {
  confirmDialog("Delete " + hk.name + "?", "Its address stops working and its history is deleted. What " + nameOf(hk.rivet) + " said stays in the chat.", "Delete Webhook", async () => {
    await api("DELETE", "/api/v1/riveting/hooks/" + encodeURIComponent(hk.id));
    rtChanged();
  });
}
