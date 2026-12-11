// Routines that start with an app event, against a stand-in for Composio's API, so nothing here
// asks the network or needs a key that works. Starts a scratch server from the built binary, its
// owner on a computer and a phone, and a teammate, then checks, wide and on a phone:
//   1. the owner's App events switch in each state: unavailable with no BURROW_BUBBLE_SECRET_KEY,
//      unavailable at an address Composio can't reach, unavailable when the Composio project
//      already has a webhook (which is left exactly as it is), off, and on; turning it on from the
//      page makes one webhook, and the signing secret is never in the page;
//   2. New Routine's When: an app event chosen, its kind and its settings drawn from Composio's
//      fields, saved, and the routine's row saying what starts it;
//   3. a signed delivery runs the routine once, a replay doesn't, and a bad signature is refused;
//   4. a routine that paused itself at its hourly cap says so, and resumes;
//   5. the phone sees and pauses but doesn't make, change or delete one, and a teammate with no
//      connected apps is told so;
//   6. nothing is wider than the screen.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/events.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_EVENTS_SHOTS=FOLDER also saves pictures there, phone and wide, light and dark.

import { spawn } from "node:child_process";
import crypto from "node:crypto";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_EVENTS_SHOTS || "";
if (shots) fs.mkdirSync(shots, { recursive: true });
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-events-"));
const bare = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-events-bare-"));
const [port, barePort, fakePort] = [await freePort(), await freePort(), await freePort()];
const base = "http://127.0.0.1:" + port;
// A key that is no one's, made here so no file holds one.
const KEY = ["ak", "sample", "for", "checks"].join("_");
// What a proxy in front of the server says: the page is at its public https address.
const PUBLIC = { "X-Forwarded-Proto": "https", "X-Forwarded-Host": "rivet.example.org" };

// --- The stand-in for Composio's API -----------------------------------------------------------

const APPS = [
  ["gmail", "Gmail", "Read, send and sort mail in Gmail.", "communication"],
  ["slack", "Slack", "Post and read messages in Slack channels.", "communication"],
];
const toolkit = ([slug, name, description, category]) => ({ slug, name, meta: { description, categories: [{ name: category }], tools_count: 3, logo: "" }, composio_managed_auth_schemes: ["OAUTH2"], auth_schemes: ["OAUTH2"] });
const TYPES = {
  gmail: [
    {
      slug: "GMAIL_NEW_GMAIL_MESSAGE", name: "New Gmail Message Received Trigger", description: "Starts when a new message arrives in the inbox.", toolkit: { slug: "gmail" }, types: ["webhook", "poll"], requires_webhook_endpoint_setup: true,
      config: { type: "object", properties: {
        query: { type: "string", title: "Query", description: "Gmail search words, such as from:boss -from:me. Leave it empty for every message." },
        labelIds: { type: "array", title: "Label ids" },
        userId: { type: "string", default: "me" },
        interval: { type: "integer", deprecated: true, default: 1 },
      } },
    },
    {
      slug: "GMAIL_EMAIL_SENT_TRIGGER", name: "Email Sent Trigger", description: "Starts when you send a message.", toolkit: { slug: "gmail" }, types: ["poll"],
      config: { type: "object", properties: { attachments: { type: "boolean", title: "Only with attachments", description: "Only messages that carry a file." } } },
    },
  ],
  slack: [],
};
const model = { accounts: [], sessions: [], next: 0, triggers: [], subscriptions: [] };
const fake = http.createServer((req, res) => {
  let body = "";
  req.on("data", (c) => (body += c));
  req.on("end", () => {
    const send = (status, v) => {
      res.writeHead(status, { "Content-Type": "application/json" });
      res.end(JSON.stringify(v));
    };
    if (req.headers["x-api-key"] !== KEY) return send(401, { error: { message: "bad key" } });
    const url = new URL(req.url, "http://x");
    const route = url.pathname.replace("/api/v3.1", "");
    const q = (k) => url.searchParams.get(k);
    const b = body ? JSON.parse(body) : {};
    const account = (a) => ({ id: a.id, toolkit: { slug: a.toolkit }, status: a.status, state: { val: { displayName: a.name } }, is_disabled: false });
    if (req.method === "GET" && route === "/toolkits") return send(200, { items: APPS.map(toolkit), next_cursor: null });
    if (req.method === "GET" && route === "/auth_configs") return send(200, { items: [], next_cursor: null });
    if (req.method === "GET" && route === "/tools") return send(200, { items: [{ slug: "GMAIL_FETCH_EMAILS", name: "Fetch emails", tags: ["readOnlyHint"] }], next_cursor: null });
    if (req.method === "GET" && route === "/connected_accounts") return send(200, { items: model.accounts.filter((a) => a.user === q("user_ids") && (!q("connected_account_ids") || a.id === q("connected_account_ids"))).map(account), next_cursor: null });
    if (req.method === "POST" && route === "/tool_router/session") {
      const id = "trs_" + ++model.next;
      model.sessions.push({ id, user: b.user_id });
      return send(201, { session_id: id, mcp: { type: "http", url: "https://mcp.example.org/" + id + "/mcp" } });
    }
    const link = route.match(/^\/tool_router\/session\/([^/]+)\/link$/);
    if (req.method === "POST" && link) {
      const s = model.sessions.find((x) => x.id === link[1]);
      const id = "ca_" + ++model.next;
      model.accounts.push({ id, user: s.user, toolkit: b.toolkit, status: "INITIATED", name: "" });
      return send(201, { link_token: "lt", redirect_url: "https://connect.example.org/link/" + id, connected_account_id: id });
    }
    if (req.method === "DELETE" && route.startsWith("/tool_router/session/")) return send(200, {});
    if (req.method === "GET" && route === "/triggers_types") return send(200, { items: TYPES[q("toolkit_slugs")] || [], next_cursor: null });
    const upsert = route.match(/^\/trigger_instances\/([^/]+)\/upsert$/);
    if (req.method === "POST" && upsert) {
      const same = model.triggers.find((t) => t.user_id === b.user_id && t.connected_account_id === b.connected_account_id && t.trigger_name === upsert[1] && JSON.stringify(t.trigger_config) === JSON.stringify(b.trigger_config));
      if (same) return (same.disabled_at = null), send(200, { trigger_id: same.id, type: "poll" });
      const id = "ti_" + ++model.next;
      model.triggers.push({ id, trigger_name: upsert[1], user_id: b.user_id, connected_account_id: b.connected_account_id, trigger_config: b.trigger_config, egress_url: b.egress_url, disabled_at: null, type: "poll" });
      return send(201, { trigger_id: id, type: "poll", polling_interval: 2 });
    }
    if (req.method === "GET" && route === "/trigger_instances/active") return send(200, { items: model.triggers.filter((t) => (q("user_ids") || "").split(",").includes(t.user_id) && (!q("trigger_ids") || t.id === q("trigger_ids"))), next_cursor: null });
    const manage = route.match(/^\/trigger_instances\/manage\/(.+)$/);
    if (manage && req.method === "PATCH") {
      const t = model.triggers.find((x) => x.id === manage[1]);
      if (!t) return send(404, { error: { message: "no such trigger" } });
      t.disabled_at = b.status === "disable" ? "2026-12-06T00:00:00Z" : null;
      return send(200, { status: "success" });
    }
    if (manage && req.method === "DELETE") return (model.triggers = model.triggers.filter((x) => x.id !== manage[1])), send(200, { trigger_id: manage[1] });
    if (req.method === "GET" && route === "/webhook_subscriptions") return send(200, { items: model.subscriptions, next_cursor: null });
    if (req.method === "POST" && route === "/webhook_subscriptions") {
      const s = { id: "ws_" + ++model.next, webhook_url: b.webhook_url, version: b.version, enabled_events: b.enabled_events, secret: crypto.randomBytes(18).toString("hex") };
      model.subscriptions.push(s);
      return send(201, s);
    }
    if (req.method === "DELETE" && route.startsWith("/webhook_subscriptions/")) return (model.subscriptions = model.subscriptions.filter((s) => s.id !== route.split("/").pop())), send(200, {});
    send(404, { error: { message: "no such route" } });
  });
});
await new Promise((ok) => fake.listen(fakePort, "127.0.0.1", ok));

// The engine crate's stand-in for claude, installed where the server installs engines, so a run
// ends with a reply instead of asking for an engine.
const fakeEngine = path.resolve(path.dirname(new URL(import.meta.url).pathname), "../../../../crates/rivet-engine/tests/fake.py");
fs.mkdirSync(path.join(data, "tools", "bin"), { recursive: true });
fs.writeFileSync(path.join(data, "tools", "bin", "claude"), "#!/bin/bash\nexport RIVET_ENGINE_FAKE_REPLY='Two mails from the boss. The Q4 numbers need an answer today.'\nexec python3 '" + fakeEngine + "' claude ok \"$@\"\n", { mode: 0o755 });

let log = "";
const servers = [];
const serve = (dir, at, secret) => {
  const env = Object.assign({}, process.env, { BURROW_BUBBLE_COMPOSIO_URL: "http://127.0.0.1:" + fakePort + "/api/v3.1" });
  delete env.BURROW_BUBBLE_SECRET_KEY;
  if (secret) env.BURROW_BUBBLE_SECRET_KEY = "a server secret for checks only";
  const s = spawn(bin, ["serve", "--data", dir, "--listen", "127.0.0.1:" + at], { stdio: ["ignore", "pipe", "pipe"], env });
  s.stdout.on("data", (b) => (log += b));
  s.stderr.on("data", (b) => (log += b));
  servers.push(s);
  return s;
};
let server = serve(data, port, true);
const bareServer = serve(bare, barePort, false);
const stop = () => {
  for (const s of servers) s.kill();
  fake.close();
  fs.rmSync(data, { recursive: true, force: true });
  fs.rmSync(bare, { recursive: true, force: true });
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function call(method, url, token, body, extra, at) {
  const headers = Object.assign({}, extra || {});
  if (token) headers.Authorization = "Bearer " + token;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch((at || base) + url, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  if (!res.ok) throw new Error(method + " " + url + ": " + res.status + " " + text);
  return text && text.startsWith("{") ? JSON.parse(text) : text;
}
async function deliver(id, trigger, account, subject, secret) {
  const body = JSON.stringify({ id, type: "composio.trigger.message", timestamp: new Date().toISOString(), metadata: { trigger_id: trigger, trigger_slug: "GMAIL_NEW_GMAIL_MESSAGE", toolkit_slug: "gmail", connected_account_id: account }, data: { subject, from: "boss@example.org" } });
  const at = String(Math.floor(Date.now() / 1000));
  const sig = crypto.createHmac("sha256", secret).update(id + "." + at + "." + body).digest("base64");
  const res = await fetch(base + "/composio/events", { method: "POST", headers: { "Content-Type": "application/json", "webhook-id": id, "webhook-timestamp": at, "webhook-signature": "v1," + sig }, body });
  await res.text();
  return res.status;
}

const failures = [];
let checked = 0;
const ok = (cond, what) => (checked++, cond || failures.push(what));
const seen = (token, at) => call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000001.0000.seed" }] }, undefined, at);
async function codeOf(at) {
  for (let i = 0; i < 100; i++) {
    const all = [...log.matchAll(/enter ([0-9]{3}-[0-9]{3})/gi)].map((m) => m[1]);
    for (const code of all) {
      try {
        return (await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" }, undefined, at)).token;
      } catch (e) {}
    }
    await sleep(200);
  }
  throw new Error("the server gave no setup code:\n" + log);
}

async function main() {
  const token = await codeOf(base);
  await seen(token);
  const bareToken = await codeOf("http://127.0.0.1:" + barePort);
  await seen(bareToken, "http://127.0.0.1:" + barePort);
  for (const [name, title] of [["Nova", "Researcher"], ["Atlas", "Planner"]]) await call("POST", "/api/v1/riveting/rivets", token, { name, title });
  const p = await call("POST", "/api/v1/pairings", token, { kind: "phone" });
  const phone = (await call("POST", "/api/v1/pair", null, { code: p.code, device: "Pixel" })).token;
  const inv = await call("POST", "/api/v1/invites", token, { name: "Kim", hours: 48 });
  const kim = (await call("POST", "/api/v1/join", null, { code: inv.code, name: "Kim", device: "ThinkPad" })).token;
  await seen(kim);
  await call("POST", "/api/v1/riveting/rivets", kim, { name: "Juno", title: "Helper" });
  await call("PUT", "/api/v1/composio/key", token, { key: KEY });
  for (let i = 0; i < 50 && !(await call("GET", "/api/v1/composio", token)).library; i++) await sleep(100);
  // Gmail connected, as Composio's page would finish it.
  const link = await call("POST", "/api/v1/composio/apps/gmail/connect", token);
  const account = link.url.split("/").pop();
  Object.assign(model.accounts.find((a) => a.id === account), { status: "ACTIVE", name: "sam@example.org" });
  await call("GET", "/api/v1/composio/apps/gmail", token);

  const browser = await playwright.chromium.launch();
  const open = async (as, vw, vh, scheme, opts) => {
    const o = opts || {};
    const at = o.at || base;
    const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, hasTouch: vw < 900, colorScheme: scheme || "dark", extraHTTPHeaders: o.public ? PUBLIC : {} });
    await ctx.addCookies([{ name: "burrow_bubble", value: as, url: at }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(at + "/app/");
    await page.waitForSelector("[data-act=tab]");
    if (o.routines) {
      await page.evaluate(() => rtShow());
      await page.locator("#routines .rt").waitFor();
    } else {
      await page.evaluate(() => openPage("integrations"));
      await page.waitForSelector("#page .pintro");
    }
    return page;
  };
  const fits = (page) => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  const shot = async (page, name) => {
    if (!shots) return;
    await page.mouse.move(1, 1);
    await page.waitForTimeout(200);
    await page.screenshot({ path: path.join(shots, name + ".png") });
  };
  // The routine editor's Save and Cancel are on screen and uncovered, and its last field scrolls
  // fully into view above them. Says what's wrong, or nothing.
  const footer = (page) =>
    page.evaluate(async () => {
      const box = document.querySelector(".rv-dialog .rt-editor");
      const body = box.querySelector(".rt-body");
      const bad = [];
      for (const b of box.querySelectorAll(".rt-foot .acts button")) {
        const r = b.getBoundingClientRect();
        const x = r.left + r.width / 2, y = r.top + r.height / 2;
        if (r.top < 0 || r.left < 0 || r.bottom > innerHeight || r.right > innerWidth) bad.push(b.textContent + " is off the screen");
        else if (!b.contains(document.elementFromPoint(x, y))) bad.push(b.textContent + " is covered");
      }
      body.scrollTop = body.scrollHeight;
      await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
      const shown = [...body.querySelectorAll("*")].filter((e) => e.getClientRects().length && e.offsetHeight);
      const last = shown.reduce((a, e) => (e.getBoundingClientRect().bottom > a.getBoundingClientRect().bottom ? e : a), shown[0]);
      const end = last.getBoundingClientRect().bottom;
      const foot = box.querySelector(".rt-foot").getBoundingClientRect().top;
      if (end > body.getBoundingClientRect().bottom + 0.5 || end > foot + 0.5) bad.push("the last field ends at " + Math.round(end) + ", under the footer at " + Math.round(foot));
      const tabs = [...box.querySelectorAll("input, select, textarea, button")].filter((e) => !e.disabled && e.getClientRects().length);
      if (!tabs.at(-1).closest(".rt-foot")) bad.push("the footer isn't last in focus order");
      body.scrollTop = 0;
      return bad.join("; ");
    });
  const evRow = (page) => page.locator(".prow", { hasText: "App events" });
  const sizes = [[1400, 900, "wide"], [390, 844, "phone"]];
  const schemes = ["light", "dark"];
  const every = async (as, opts, go) => {
    for (const scheme of schemes) for (const [w, hgt, tag] of sizes) {
      const pg = await open(as, w, hgt, scheme, opts);
      await go(pg, tag + "-" + scheme, w);
      await pg.context().close();
    }
  };

  // 1. The switch in each state. No BURROW_BUBBLE_SECRET_KEY:
  await every(bareToken, { at: "http://127.0.0.1:" + barePort }, async (pg, name, w) => {
    await evRow(pg).waitFor();
    ok((await evRow(pg).textContent()).includes("Set BURROW_BUBBLE_SECRET_KEY on this server to turn on app events."), "no secret: says so");
    ok(await evRow(pg).locator(".switch").isDisabled(), "no secret: the switch is off and can't be turned on");
    ok((await fits(pg)) <= 0, "no secret: fits " + w);
    await shot(pg, "switch-no-secret-" + name);
  });
  // Over plain http, as here: Composio couldn't reach it.
  await every(token, {}, async (pg, name, w) => {
    await evRow(pg).waitFor();
    ok((await evRow(pg).textContent()).includes("Open this page at the server's https address to turn on app events."), "no address: says so");
    ok(await evRow(pg).locator(".switch").isDisabled(), "no address: the switch can't be turned on");
    ok((await fits(pg)) <= 0, "no address: fits " + w);
    await shot(pg, "switch-no-address-" + name);
  });
  // The project has a webhook of its own.
  const theirs = { id: "ws_theirs", webhook_url: "https://elsewhere.example.org/hook", version: "V3", enabled_events: ["composio.trigger.message"], secret: crypto.randomBytes(8).toString("hex") };
  model.subscriptions.push(theirs);
  await every(token, { public: true }, async (pg, name, w) => {
    await evRow(pg).waitFor();
    ok((await evRow(pg).textContent()).includes("already has a webhook this server didn't add"), "foreign: says so plainly");
    ok(await evRow(pg).locator(".switch").isDisabled(), "foreign: no way to take it over");
    ok((await fits(pg)) <= 0, "foreign: fits " + w);
    await shot(pg, "switch-foreign-" + name);
  });
  ok(JSON.stringify(model.subscriptions) === JSON.stringify([theirs]), "their webhook is left exactly as it is");
  model.subscriptions = [];
  // Off, at the public address, then on from the page.
  await every(token, { public: true }, async (pg, name) => {
    await evRow(pg).waitFor();
    ok((await evRow(pg).textContent()).includes("Turning this on adds a webhook to your Composio project"), "off: says what turning it on does");
    await shot(pg, "switch-off-" + name);
  });
  const wide = await open(token, 1400, 900, "dark", { public: true });
  await evRow(wide).locator(".switch").click();
  await evRow(wide).locator(".switch[aria-checked=true]").waitFor();
  ok(model.subscriptions.length === 1 && model.subscriptions[0].webhook_url === "https://rivet.example.org/composio/events", "on makes one webhook at the public address");
  const secret = model.subscriptions[0].secret;
  ok(!(await wide.content()).includes(secret), "the signing secret isn't in the page");
  ok(!JSON.stringify(await call("GET", "/api/v1/composio", token)).includes(secret), "nor sent back");
  await wide.context().close();
  await every(token, { public: true }, async (pg, name, w) => {
    await evRow(pg).locator(".switch[aria-checked=true]").waitFor();
    ok((await evRow(pg).textContent()).includes("Composio sends app events to https://rivet.example.org."), "on: says where");
    ok((await fits(pg)) <= 0, "on: fits " + w);
    await shot(pg, "switch-on-" + name);
    if (name.endsWith("light") && name.startsWith("wide")) {
      await evRow(pg).locator(".switch").click();
      await pg.locator(".prow", { hasText: "Turn off app events?" }).waitFor();
      await shot(pg, "switch-turn-off-" + name);
      await pg.getByRole("button", { name: "Keep It" }).click();
    }
  });

  // 2. New Routine, started by an app event.
  const ed = await open(token, 1400, 900, "dark", { routines: true });
  await ed.getByRole("button", { name: "New Routine" }).click();
  await ed.locator(".rt-starts").getByRole("button", { name: "When something happens in an app" }).click();
  await ed.locator(".rt-evform select").first().waitFor();
  await ed.locator(".rt-evform input[type=text]").waitFor();
  const kinds = await ed.locator(".rt-evform select").nth(1).locator("option").allTextContents();
  ok(kinds.join("|") === "New Gmail Message Received|Email Sent", "the kinds of event, named plainly: " + kinds.join("|"));
  ok((await ed.locator(".rt-evform .field", { hasText: "Label ids" }).count()) === 0, "a setting a form can't draw is left out");
  await ed.locator(".rv-dialog input[placeholder='Morning brief']").fill("Mail from the boss");
  await ed.locator(".rv-dialog textarea").fill("Sum up each mail from the boss and say if it needs an answer today.");
  await ed.locator(".rt-evform .field", { hasText: "Query" }).locator("input").fill("from:boss -from:me");
  for (const scheme of schemes) for (const [w, hgt, tag] of sizes) {
    const pg = await open(token, w, hgt, scheme, { routines: true });
    await pg.getByRole("button", { name: "New Routine" }).click();
    await pg.locator(".rt-starts").getByRole("button", { name: "When something happens in an app" }).click();
    await pg.locator(".rt-evform input[type=text]").waitFor();
    await pg.locator(".rv-dialog input[placeholder='Morning brief']").fill("Mail from the boss");
    await pg.locator(".rv-dialog textarea").fill("Sum up each mail from the boss and say if it needs an answer today.");
    await pg.locator(".rt-evform .field", { hasText: "Query" }).locator("input").fill("from:boss -from:me");
    ok((await fits(pg)) <= 0, "the editor fits " + w);
    let wrong = await footer(pg);
    ok(!wrong, "Save and Cancel stay in view and the last field scrolls above them, " + tag + " " + scheme + (wrong ? ": " + wrong : ""));
    await shot(pg, "editor-app-event-" + tag + "-" + scheme);
    if (scheme === "light") {
      await pg.evaluate(() => (document.documentElement.dataset.size = "xl"));
      wrong = await footer(pg);
      ok(!wrong, "and at the largest text size, " + tag + (wrong ? ": " + wrong : ""));
      await shot(pg, "editor-app-event-" + tag + "-largest-text");
      await pg.evaluate(() => (document.querySelector(".rt-body").scrollTop = 1e6));
      await shot(pg, "editor-app-event-" + tag + "-largest-text-end");
      await pg.evaluate(() => (document.querySelector(".rt-body").scrollTop = 0));
      // An on-screen keyboard leaves a phone's window this short.
      if (tag === "phone") {
        await pg.locator(".rt-evform .field", { hasText: "Query" }).locator("input").focus();
        await pg.setViewportSize({ width: w, height: 420 });
        await pg.waitForTimeout(150);
        const typing = await pg.evaluate(() => {
          const r = document.activeElement.getBoundingClientRect(), b = document.querySelector(".rt-body").getBoundingClientRect();
          return r.top >= b.top - 1 && r.bottom <= b.bottom + 1 ? true : [document.activeElement.tagName, r.top, r.bottom, b.top, b.bottom, innerHeight, visualViewport.height].join(",");
        });
        ok(typing === true, "the field being typed in stays in view with the keyboard up" + (typing === true ? "" : ": " + typing));
        await shot(pg, "editor-app-event-phone-keyboard");
        wrong = await footer(pg);
        ok(!wrong, "and with the keyboard up, phone" + (wrong ? ": " + wrong : ""));
      }
    }
    await pg.context().close();
  }
  await ed.locator(".rv-dialog button", { hasText: "Save Routine" }).click();
  await ed.locator(".rt-ev .rt-ev-words", { hasText: "When Gmail: New Gmail Message Received" }).waitFor();
  ok(true, "the row says what starts it");
  ok((await ed.locator(".rt-ev [data-act=rt-run]").count()) === 0, "no Run Now, as there's no event to give it");
  const made = model.triggers[0];
  ok(model.triggers.length === 1 && made.trigger_config.query === "from:boss -from:me" && made.egress_url === "https://rivet.example.org/composio/events", "one trigger, with its settings, sent here");
  await ed.context().close();

  // 3. A delivery.
  ok((await deliver("msg_1", made.id, account, "Numbers for Q4", secret)) === 202, "a signed delivery starts the routine");
  ok((await deliver("msg_1", made.id, account, "Numbers for Q4", secret)) === 200, "a replay does nothing more");
  ok((await deliver("msg_2", made.id, account, "Numbers", "not-the-secret")) === 401, "a bad signature is refused");
  let ev;
  for (let i = 0; i < 100; i++) {
    ev = (await call("GET", "/api/v1/riveting/routines", token)).events[0];
    if (ev.runs.length && ev.runs.every((r) => r.outcome !== "running")) break;
    await sleep(100);
  }
  ok(ev.runs.length === 1 && ev.runs[0].outcome === "done", "it ran once: " + JSON.stringify(ev.runs));
  await every(token, { routines: true }, async (pg, name, w) => {
    await pg.locator(".rt-ev").waitFor();
    await pg.locator(".rt-ev .rt-main").click();
    await pg.locator(".rt-ev .rt-runs .rt-run").first().waitFor();
    ok((await fits(pg)) <= 0, "the row fits " + w);
    await shot(pg, "row-" + name);
  });

  // 4. Paused by its hourly cap: as the server keeps it, then shown and resumed.
  server.kill();
  await new Promise((r) => server.once("exit", r));
  const inst = fs.readdirSync(path.join(data, "instances")).map((d) => path.join(data, "instances", d, "riveting", "app-events")).find((f) => fs.existsSync(f));
  const SEP = "\u001f";
  fs.writeFileSync(inst, fs.readFileSync(inst, "utf8").replace(SEP + "on" + SEP, SEP + "capped" + SEP));
  server = serve(data, port, true);
  for (let i = 0; i < 100; i++) {
    try {
      await call("GET", "/api/v1/me", token);
      break;
    } catch (e) {
      await sleep(100);
    }
  }
  await every(token, { routines: true }, async (pg, name, w) => {
    await pg.locator(".rt-ev .rt-said", { hasText: "Paused after 30 runs in an hour. Check what started them, then resume it." }).waitFor();
    ok((await fits(pg)) <= 0, "the paused routine fits " + w);
    await shot(pg, "capped-" + name);
  });

  // 5. The phone pauses and resumes, and makes, changes and deletes nothing.
  for (const [vw, vh] of [[390, 844], [360, 800]]) {
    const ph = await open(phone, vw, vh, "dark", { routines: true });
    await ph.locator(".rt-ev [data-act=rt-ev-more]").click();
    const items = await ph.locator(".rv-menu .rv-menu-item").allTextContents();
    ok(items.join("|") === "Resume", "a phone's menu only resumes: " + items.join("|"));
    await ph.keyboard.press("Escape");
    await ph.evaluate(() => closeMenu());
    await ph.getByRole("button", { name: "New Routine" }).click();
    await ph.locator(".rt-starts").getByRole("button", { name: "When something happens in an app" }).click();
    await ph.locator(".rt-ev-say", { hasText: "Make one from a paired computer." }).waitFor();
    ok(await ph.locator(".rv-dialog .btn.accent").isDisabled(), "a phone can't save one");
    ok((await fits(ph)) <= 0, "the phone's editor fits " + vw);
    if (vw === 390) await shot(ph, "phone-editor-dark");
    await ph.context().close();
  }
  const ph = await open(phone, 390, 844, "dark", { routines: true });
  await ph.locator(".rt-ev [data-act=rt-ev-more]").click();
  await ph.locator(".rv-menu .rv-menu-item", { hasText: "Resume" }).click();
  await ph.locator(".rt-ev .rt-row:not(.paused)").waitFor();
  ok(model.triggers.length === 1 && !model.triggers[0].disabled_at, "resumed from the phone, on at Composio");
  await ph.context().close();
  // A teammate with no apps connected.
  const k = await open(kim, 1400, 900, "dark", { routines: true });
  await k.getByRole("button", { name: "New Routine" }).click();
  await k.locator(".rt-starts").getByRole("button", { name: "When something happens in an app" }).click();
  await k.locator(".rt-ev-say", { hasText: "has no connected apps yet" }).waitFor();
  ok(true, "a teammate with no apps is told how to get one");
  await k.context().close();
  // Deleting it from a computer deletes its trigger.
  const del = await open(token, 1400, 900, "dark", { routines: true });
  await del.locator(".rt-ev [data-act=rt-ev-more]").click();
  await del.locator(".rv-menu .rv-menu-item", { hasText: "Delete…" }).click();
  await del.locator(".rv-dialog", { hasText: "Gmail stops sending its events here." }).waitFor();
  await del.getByRole("button", { name: "Delete Routine" }).click();
  for (let i = 0; i < 50 && model.triggers.length; i++) await sleep(100);
  ok(model.triggers.length === 0, "deleted, its trigger is gone at Composio");
  await del.context().close();
  await browser.close();
}

try {
  await main();
} catch (e) {
  failures.push("the check stopped: " + (e.stack || e));
} finally {
  stop();
}
if (failures.length) {
  console.error(failures.length + " of " + checked + " checks failed:\n- " + failures.join("\n- ") + "\n" + log.slice(-2000));
  process.exit(1);
}
console.log("Routines that start with an app event: " + checked + " checks passed.");
