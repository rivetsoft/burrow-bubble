"use strict";
// Composio on the Integrations page, when the server's owner added a Composio project key: the
// person's connected apps, the library of Composio's apps (searched and paged on the server), and
// an app's page with Connect, its account, who can use it and a switch per tool. Each person is a
// Composio user of their own, so nobody here types a key but the owner. A phone looks and changes
// nothing, as with the rest of the page, and the overview says what this device may change.

// What the section is showing: the page (or the library, or an app's page), the library's
// search, category and Show apps that need setup, the apps listed so far, and an app's tools.
const CP = { view: "", slug: "", q: "", cat: "", all: false, apps: [], total: 0, cats: [], needing: 0, reading: false, tq: "", run: 0 };
// Composio's dashboard, where an app's own sign-in is set up.
const CP_DASHBOARD = "https://platform.composio.dev";

const cpPath = (slug) => "/api/v1/composio/apps/" + encodeURIComponent(slug);

// An app's tile: its mark, fetched by this server, or its letters until it loads or when it has none.
function cpTile(app, big) {
  const letters = (app.name || app.slug || "?").split(/\s+/).filter(Boolean).slice(0, 2).map((w) => w[0].toUpperCase()).join("");
  const t = h("span", { class: "tile cp-tile" + (big ? " big" : ""), "aria-hidden": "true" }, h("span", { class: "cp-letters", text: letters }));
  if (app.mark) {
    const img = h("img", { class: "cp-mark", alt: "", src: "/api/v1/composio/marks/" + encodeURIComponent(app.slug), loading: "lazy" });
    img.onload = () => t.classList.add("has-mark");
    img.onerror = () => img.remove();
    t.append(img);
  }
  return t;
}

// Who can use a connected app, in a few words.
function cpWho(x) {
  return x.who === "all" ? "Every Rivet" : x.rivets.length === 1 ? "1 Rivet" : x.rivets.length + " Rivets";
}

function cpOpen(view, slug) {
  CP.view = view;
  CP.slug = slug || "";
  CP.tq = "";
  P.error = "";
  P.sure = "";
  showPage();
}

// The section on the Integrations page, or the library or an app's page in its place. Returns
// true when it drew a view of its own, so the page leaves the rest out.
async function composioSection(box) {
  let cp;
  try {
    cp = await api("GET", "/api/v1/composio");
  } catch (e) {
    // A server from before Composio's library has no such route.
    if (e.status === 404) return { shown: false, key: false, known: false, covered: [] };
    throw e;
  }
  if (CP.view === "library" && cp.key) {
    await cpLibrary(box, cp);
    return { shown: true, key: true, known: true, covered: [] };
  }
  if (CP.view === "app" && cp.key) {
    await cpApp(box, cp);
    return { shown: true, key: true, known: true, covered: [] };
  }
  CP.view = "";
  if (!cp.key && !cp.can.key) {
    // The owner on a phone is told where to add it, not to ask themselves.
    const mine = S.me.person.role === "owner";
    put(box, intro("Apps through Composio", mine ? "Add your Composio project key from a paired computer. Then everyone on this server can connect apps such as Gmail and Slack." : "Ask " + cp.owner + " to add a Composio key to this server. Then you can connect apps such as Gmail and Slack here.", null, 2));
    return { shown: false, key: false, known: true, covered: [] };
  }
  const browse = cp.key ? btn("", "", () => cpOpen("library"), { html: I("plus") + "Browse Apps" }) : null;
  put(box, intro("Apps through Composio", cp.key ? "Connect an app once, and choose which Rivets use it. Composio keeps each sign-in." : "Add your Composio project key, and everyone on this server can connect their own apps.", browse, 2));
  if (cp.problem) put(box, h("p", { class: "err pad-x", role: "alert", text: cp.problem }));
  if (cp.can.key) put(box, cpKeyRow(cp));
  if (cp.can.key && cp.events && (cp.key || cp.events.state === "no-secret")) put(box, cpEventsRow(cp));
  put(box, list(cp.connected.map((x) => {
    const st = x.state;
    const tag = !x.account ? null : st && st.connected ? chip("Connected", "ok") : st ? chip("Needs connecting again", "warn") : null;
    const sub = (st && st.connected && st.name ? "Connected as " + st.name + " · " : "") + cpWho(x);
    return row(cpTile(x.app || x), x.name, tag, sub, btn("Open", "", () => cpOpen("app", x.slug)));
  })));
  return { shown: false, key: cp.key, known: true, covered: cp.covered || [] };
}

// The owner's key: added once for the whole server, replaced or removed here.
function cpKeyRow(cp) {
  if (P.form === "cpkey") {
    const key = input({ type: "password", placeholder: "ak_…", required: true });
    return form("Composio project key", "Make it in Composio's developer dashboard, under Settings. Everyone on this server connects their apps under it.", [field("Project API key", key, "Saved on this server, encrypted. Nobody here sees it, and no Rivet does.")], "Save Key", () => api("PUT", "/api/v1/composio/key", { key: key.value }));
  }
  const acts = [];
  if (P.sure !== "cpkey" && cp.sealing) acts.push(btn(cp.key ? "Replace Key" : "Add Key", cp.key ? "" : "accent", () => ((P.form = "cpkey"), (P.sure = ""), showPage())));
  if (cp.key || P.sure === "cpkey") acts.push(sureBtn("cpkey", "Remove", "Remove Key", () => api("DELETE", "/api/v1/composio/key")));
  const sub = P.sure === "cpkey" ? "Nobody here can use their apps until a key is added again. The apps stay connected in your Composio project." : !cp.sealing ? "This server can't keep keys, because BURROW_BUBBLE_SECRET_KEY isn't set." : cp.key ? (cp.library ? cp.library.apps.toLocaleString() + " apps, " + cp.library.ready.toLocaleString() + " ready to connect" : "Reading Composio's apps…") : "Only you can see this. Nobody else types a key.";
  return list([row("key", P.sure === "cpkey" ? "Remove the Composio key?" : "Composio project key", cp.key ? chip("Key saved", "ok") : null, sub, acts)]);
}

// The owner's App events switch. Turning it on makes the one webhook this server adds to the
// Composio project; off deletes it and the app events made under it. When it can't be turned on,
// it says why and stays off.
function cpEventsRow(cp) {
  const ev = cp.events;
  const on = ev.state === "on";
  if (P.sure === "cpevents") {
    const acts = [btn("Keep It", "ghost", () => ((P.sure = ""), showPage())), btn("Turn Off", "danger", () => act(async () => ((P.sure = ""), await api("DELETE", "/api/v1/composio/events"))))];
    return list([row("spark", "Turn off app events?", null, "Routines that start with an app event pause, and the webhook this server added to your Composio project is deleted.", acts)]);
  }
  const can = on || ev.state === "off";
  const sw = h("button", { type: "button", class: "switch", role: "switch", "aria-checked": String(on), "aria-label": "App events", disabled: !can, onclick: () => (on ? ((P.sure = "cpevents"), showPage()) : act(() => api("PUT", "/api/v1/composio/events"))) }, h("span"));
  const sub = on ? "Composio sends app events to " + ev.address + "." : ev.state === "off" ? "Turning this on adds a webhook to your Composio project, so routines can start when something happens in a connected app." : ev.said;
  return list([row("spark", "App events", on ? chip("On", "ok") : can ? null : chip("Unavailable", "warn"), sub, sw)]);
}

// The library: search, Show apps that need setup, categories, and the apps a page at a time.
async function cpLibrary(box, cp) {
  const back = btn("", "ghost", () => cpOpen(""), { html: I("back") + "Integrations" });
  put(box, h("div", { class: "cp-bar" }, back));
  const search = h("div", { class: "cp-search", html: searchBox("cp-q", "Search apps", CP.q) });
  const needs = h("input", { type: "checkbox", checked: CP.all });
  const needsLabel = h("label", { class: "check cp-all" }, [needs, h("span", { class: "cp-all-t" })]);
  const cats = h("div", { class: "cp-cats", role: "group", "aria-label": "Categories" });
  const count = h("p", { class: "pnote cp-count", role: "status" });
  const grid = h("div", { class: "cp-grid" });
  const more = h("div", { class: "ends pad-x" });
  put(box, search, h("div", { class: "cp-filters" }, [cats, needsLabel]), count, grid, more);

  const card = (a) => {
    const line = !a.ready ? h("span", { class: "cp-line warn", text: "Needs setup in Composio" }) : h("span", { class: "cp-line", text: a.sign_in === "none" ? "No account needed" : a.category });
    return h("button", { type: "button", class: "cp-card", onclick: () => cpOpen("app", a.slug) }, [cpTile(a), h("span", { class: "cp-text" }, [h("span", { class: "cp-name", text: a.name }), h("span", { class: "cp-about", text: a.description }), line])]);
  };
  const draw = () => {
    needsLabel.querySelector(".cp-all-t").textContent = "Show apps that need setup" + (CP.needing ? " (" + CP.needing.toLocaleString() + ")" : "");
    const top = CP.cats.slice(0, 8);
    const chips = [["", "All"]].concat(top.map((c) => [c[0], c[0]]));
    cats.replaceChildren(...chips.map(([v, label]) => h("button", { type: "button", class: "cp-cat", "aria-pressed": String(CP.cat === v), text: label, onclick: () => ((CP.cat = v), load(false)) })));
    if (CP.cats.length > 8) {
      const sel = h("select", { class: "input cp-more", "aria-label": "More categories" }, [new Option("More", "")].concat(CP.cats.slice(8).map((c) => new Option(c[0] + " (" + c[1] + ")", c[0], false, CP.cat === c[0]))));
      if (top.some((c) => c[0] === CP.cat)) sel.value = "";
      sel.onchange = () => ((CP.cat = sel.value), load(false));
      cats.append(sel);
    }
    count.textContent = CP.reading && !CP.total ? "Reading Composio's apps…" : CP.total ? CP.total.toLocaleString() + (CP.total === 1 ? " app" : " apps") : CP.q.trim() ? "No apps match that." : "No apps in this category.";
    grid.replaceChildren(...CP.apps.map(card));
    more.replaceChildren(...(CP.apps.length < CP.total ? [btn("Show More", "", () => load(true))] : []));
  };
  const load = async (append) => {
    const run = ++CP.run;
    const q = new URLSearchParams({ q: CP.q, category: CP.cat, all: CP.all ? "1" : "0", offset: append ? String(CP.apps.length) : "0", limit: "60" });
    const got = await api("GET", "/api/v1/composio/apps?" + q);
    if (run !== CP.run) return;
    CP.apps = append ? CP.apps.concat(got.apps) : got.apps;
    Object.assign(CP, { total: got.total, cats: got.categories, needing: got.needing, reading: got.reading });
    draw();
    if (got.reading && !got.total) setTimeout(() => run === CP.run && document.getElementById("cp-q") && load(false), 2000);
  };
  let typing = 0;
  search.querySelector("input").oninput = (e) => {
    CP.q = e.target.value;
    clearTimeout(typing);
    typing = setTimeout(() => load(false).catch(() => {}), 200);
  };
  needs.onchange = () => ((CP.all = needs.checked), load(false));
  await load(false);
}

// An app's page: Connect, or what it needs first; once connected, its account, who can use it,
// whether a change asks, its tools and Disconnect.
async function cpApp(box, cp) {
  const [page, ov] = await Promise.all([api("GET", cpPath(CP.slug)), api("GET", "/api/v1/riveting").catch(() => ({ rivets: [] }))]);
  const a = page.app;
  const can = cp.can.change;
  put(box, h("div", { class: "cp-bar" }, btn("", "ghost", () => cpOpen("library"), { html: I("back") + "All Apps" })));
  put(box, h("div", { class: "cp-head" }, [cpTile(a, true), h("div", { class: "grow" }, [h("h2", { class: "cp-title", text: a.name }), h("p", { class: "sub", text: (a.category ? a.category + " · " : "") + "through Composio" })])]));
  if (a.description) put(box, h("p", { class: "pnote cp-note cp-desc", text: a.description }));
  if (page.said) put(box, h("p", { class: "err pad-x", role: "alert", text: page.said }));
  const x = page.added;
  if (!x) return cpConnect(box, a, page, cp);

  const st = page.state;
  const acct = !x.account ? a.name + " needs no account." : st && st.connected ? (st.name ? "Connected as " + st.name : "Connected") : st && st.status === "gone" ? "Composio no longer has this connection. Disconnect it, then connect it again." : st ? "Composio says " + a.name + " needs connecting again." : "Connected through Composio.";
  put(box, heading("Account", 1));
  put(box, list([row(cpTile(a), acct, st && st.connected ? chip("Connected", "ok") : null, x.account ? "Composio keeps the sign-in. No Rivet sees it." : null, can ? sureBtn("cpoff", x.account ? "Disconnect" : "Remove", x.account ? "Disconnect " + a.name : "Remove " + a.name, async () => {
    await api("DELETE", cpPath(a.slug));
    CP.view = "library";
  }) : null)]));
  if (P.sure === "cpoff") put(box, h("p", { class: "pnote cp-note", text: x.account ? "Composio forgets the connection, and your Rivets lose its tools." : "Your Rivets lose its tools." }));

  const save = (body) => act(() => api("PATCH", cpPath(a.slug), body));
  put(box, heading("Who can use it", 2));
  const rivets = (ov.rivets || []).filter((r) => !r.archived);
  const rows = [row("people", "Every Rivet", null, null, switchBtn(x.who === "all", "Every Rivet", (on) => save(on ? { who: "all" } : { who: "rivets", rivets: x.rivets }), !can))];
  if (x.who === "rivets") for (const r of rivets) rows.push(row("person", r.name, null, null, switchBtn(x.rivets.includes(r.id), r.name, (on) => save({ who: "rivets", rivets: on ? x.rivets.concat(r.id) : x.rivets.filter((id) => id !== r.id) }), !can)));
  rows.push(row("lock", "Ask me before a change", null, null, switchBtn(x.changes === "ask", "Ask me before a change", (on) => save({ changes: on ? "ask" : "allow" }), !can)));
  put(box, list(rows));
  if (!can) put(box, h("p", { class: "pnote cp-note", text: "Change these on a paired computer." }));
  await cpTools(box, a, can);
}

// Connect, or what the app needs first.
function cpConnect(box, a, page, cp) {
  const card = h("div", { class: "card pad stack pcard" });
  if (!a.ready) {
    const how = a.schemes.length ? a.schemes.map((s) => s.replace(/_/g, " ").replace("OAUTH", "OAuth ")).join(" or ") : "details of its own";
    put(card, h("p", { class: "cp-warn", text: "Composio can't sign in to " + a.name + " for you yet." }), h("p", { class: "muted small", text: cp.can.key ? a.name + " signs in with " + how + ". Add it under Auth Configs in Composio's dashboard, then come back." : "The server's owner sets up its sign-in in Composio first." }));
    if (cp.can.key) put(card, h("div", { class: "ends" }, [h("a", { class: "btn", href: CP_DASHBOARD, target: "_blank", rel: "noopener", text: "Open Composio" })]));
    return put(box, card);
  }
  const none = a.sign_in === "none";
  put(card, h("p", { class: "muted small", text: none ? a.name + " needs no account. Your Rivets reach it through Composio." : "You connect " + a.name + " on Composio's page. Composio keeps the sign-in, and no Rivet sees it." }));
  if (a.tools > 100) put(card, h("p", { class: "muted small", text: "It has " + a.tools.toLocaleString() + " tools. Rivets start with its main ones, and you can turn on more." }));
  if (page.waiting) put(card, h("p", { class: "cp-wait", role: "status", text: "Finish connecting " + a.name + " on Composio's page, then come back here." }));
  if (!cp.can.change) put(card, h("p", { class: "pnote", text: "Connect apps on a paired computer." }));
  else put(card, h("div", { class: "ends" }, [page.waiting ? btn("Check Again", "", () => act(async () => {})) : null, btn(none ? "Add App" : page.waiting ? "Connect Again" : "Connect", "accent", () => act(async () => {
    const got = await api("POST", cpPath(a.slug) + "/connect");
    if (got.url) location.assign(got.url);
  }))]));
  put(box, card);
}

// The app's tools, a switch each, with a search for apps with many.
async function cpTools(box, a, can) {
  let got;
  try {
    got = await api("GET", cpPath(a.slug) + "/tools");
  } catch (e) {
    return put(box, h("p", { class: "err pad-x", role: "alert", text: e.message }));
  }
  const on = got.tools.filter((t) => t.on);
  const reads = on.filter((t) => t.read).length;
  put(box, heading("Tools", 3));
  put(box, h("p", { class: "pnote cp-note", text: on.length + " of " + got.tools.length + " on: " + reads + " read, " + (on.length - reads) + " change" + (got.chosen ? ". It has too many tools to give a Rivet all of them, so only the ones you turn on are used." : "") }));
  const ask = got.changes === "ask";
  const rows = h("div", { class: "boxed cp-tools" });
  const draw = () => {
    const q = CP.tq.trim().toLowerCase();
    const shown = got.tools.filter((t) => !q || t.name.toLowerCase().includes(q) || t.slug.toLowerCase().includes(q));
    rows.replaceChildren(...shown.map((t) => {
      const what = t.read ? "Reads" : t.destructive ? (ask ? "Deletes, asks first" : "Deletes") : ask ? "Changes, asks first" : "Changes";
      return h("div", { class: "ct-tool cp-tool" }, [h("span", { class: "grow" }, [h("span", { class: "ttl block", text: t.name }), h("span", { class: "sub block" + (t.destructive && !t.read ? " cp-del" : ""), text: what + (t.description ? " · " + t.description : "") })]), switchBtn(t.on, t.name, (v) => act(() => api("PATCH", cpPath(a.slug), { tool: t.slug, on: v })), !can)]);
    }));
    if (!shown.length) rows.append(h("p", { class: "pnote pad", text: "No tools match that." }));
  };
  if (got.tools.length > 12) {
    const s = h("div", { class: "cp-search", html: searchBox("cp-tq", "Search its tools", CP.tq) });
    s.querySelector("input").oninput = (e) => ((CP.tq = e.target.value), draw());
    put(box, s);
  }
  draw();
  put(box, rows);
}
