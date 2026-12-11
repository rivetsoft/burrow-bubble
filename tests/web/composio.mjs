// Composio's apps on the Integrations page, against a stand-in for Composio's API, so nothing here
// asks the network or needs a key that works. Starts a scratch server from the built binary, its
// owner on a computer and a phone, and a teammate, then checks, wide and on a phone:
//   1. the owner adds the server's project key: a Connect key is refused with a sentence, and a
//      saved key is never in the page or sent back;
//   2. the library: its count, the search, a category, and Show apps that need setup;
//   3. an app's page: Connect goes to Composio's page and back, and the page then says Connected
//      as … with Disconnect, who can use it and a switch per tool;
//   4. an app that needs setup says so, with no Connect;
//   5. the phone sees the same and changes nothing, and the teammate sees none of the owner's apps
//      and no key;
//   6. nothing is wider than the screen.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/composio.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_COMPOSIO_SHOTS=FOLDER also saves pictures there, light and dark.

import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_COMPOSIO_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-composio-"));
const [port, fakePort] = [await freePort(), await freePort()];
const base = "http://127.0.0.1:" + port;
// Keys that are no one's, made here so no file holds one.
const KEY = ["ak", "sample", "for", "checks"].join("_");
const CONNECT_KEY = ["ck", "sample"].join("_");

// --- The stand-in for Composio's API -----------------------------------------------------------

const APPS = [
  ["gmail", "Gmail", "Read, send and sort mail in Gmail.", "communication", "composio", 12],
  ["slack", "Slack", "Post and read messages in Slack channels.", "communication", "composio", 9],
  ["googlecalendar", "Google Calendar", "Read and add events in Google Calendar.", "productivity", "composio", 8],
  ["notion", "Notion", "Read and write pages and databases in Notion.", "productivity", "composio", 14],
  ["github", "GitHub", "Issues, pull requests and code on GitHub.", "developer tools", "composio", 16],
  ["linear", "Linear", "Issues and projects in Linear.", "developer tools", "composio", 7],
  ["hackernews", "Hacker News", "Top stories, comments and users on Hacker News.", "news", "none", 5],
  ["weathermap", "Weather Map", "Forecasts and current weather for a place.", "news", "none", 3],
  ["todoist", "Todoist", "Tasks and projects in Todoist.", "productivity", "composio", 6],
  ["dropbox", "Dropbox", "Files and folders in Dropbox.", "storage", "composio", 10],
  ["salesforce", "Salesforce", "Accounts, contacts and deals in Salesforce.", "CRM", "own", 20],
  ["zendesk", "Zendesk", "Tickets and customers in Zendesk.", "support", "own", 11],
];
const COLORS = ["#d93025", "#4a154b", "#1a73e8", "#222222", "#24292f", "#5e6ad2", "#ff6600", "#e67e22", "#e44332", "#0061fe", "#00a1e0", "#03363d"];
const toolkit = ([slug, name, description, category, how, tools]) => ({
  slug, name, meta: { description, categories: [{ name: category }], tools_count: tools, logo: "https://marks.example.org/" + slug + ".svg" },
  ...(how === "none" ? { no_auth: true } : how === "composio" ? { composio_managed_auth_schemes: ["OAUTH2"], auth_schemes: ["OAUTH2"] } : { auth_schemes: ["OAUTH2"] }),
});
const toolsOf = (slug) => {
  const n = APPS.find((a) => a[0] === slug)[5];
  const verbs = [["List", true], ["Get", true], ["Search", true], ["Create", false], ["Update", false], ["Delete", false]];
  return Array.from({ length: n }, (_, i) => {
    const [verb, read] = verbs[i % verbs.length];
    const thing = ["messages", "labels", "drafts", "threads", "filters", "contacts", "settings", "attachments"][Math.floor(i / verbs.length) % 8];
    return { slug: (slug + "_" + verb + "_" + thing + "_" + i).toUpperCase(), name: verb + " " + thing, description: verb + " the " + thing + ".", tags: read ? ["readOnlyHint"] : verb === "Delete" ? ["destructiveHint"] : [] };
  });
};
const model = { accounts: [], sessions: [], next: 0, links: [] };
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
    const b = body ? JSON.parse(body) : {};
    const account = (a) => ({ id: a.id, toolkit: { slug: a.toolkit }, status: a.status, state: { val: { displayName: a.name } }, is_disabled: false });
    if (req.method === "GET" && route === "/toolkits") return send(200, { items: APPS.map(toolkit), next_cursor: null });
    if (req.method === "GET" && route === "/auth_configs") return send(200, { items: [], next_cursor: null });
    if (req.method === "GET" && route === "/tools") return send(200, { items: toolsOf(url.searchParams.get("toolkit_slug")), next_cursor: null });
    if (req.method === "GET" && route === "/connected_accounts") {
      const user = url.searchParams.get("user_ids");
      const only = url.searchParams.get("connected_account_ids");
      return send(200, { items: model.accounts.filter((a) => a.user === user && (!only || a.id === only)).map(account), next_cursor: null });
    }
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
      model.links.push({ id, callback: b.callback_url });
      return send(201, { link_token: "lt", redirect_url: "https://connect.example.org/link/" + id, connected_account_id: id });
    }
    if (req.method === "DELETE" && route.startsWith("/tool_router/session/")) return send(200, {});
    if (req.method === "DELETE" && route.startsWith("/connected_accounts/")) {
      model.accounts = model.accounts.filter((a) => a.id !== route.split("/").pop());
      return send(200, { success: true });
    }
    send(404, { error: { message: "no such route" } });
  });
});
await new Promise((ok) => fake.listen(fakePort, "127.0.0.1", ok));

// Marks, as if the server had fetched them: plain shapes of our own, kept where it keeps them.
fs.mkdirSync(path.join(data, "composio-marks"), { recursive: true });
APPS.forEach(([slug, name], i) => {
  const letter = name[0];
  fs.writeFileSync(path.join(data, "composio-marks", slug), '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="8" fill="' + COLORS[i] + '"/><text x="16" y="22" font-family="sans-serif" font-size="17" font-weight="700" fill="#fff" text-anchor="middle">' + letter + "</text></svg>");
});

let log = "";
const env = Object.assign({}, process.env, { BURROW_BUBBLE_SECRET_KEY: "a server secret for checks only", BURROW_BUBBLE_COMPOSIO_URL: "http://127.0.0.1:" + fakePort + "/api/v3.1" });
const server = spawn(bin, ["serve", "--data", data, "--listen", "127.0.0.1:" + port], { stdio: ["ignore", "pipe", "pipe"], env });
server.stdout.on("data", (b) => (log += b));
server.stderr.on("data", (b) => (log += b));
const stop = () => {
  server.kill();
  fake.close();
  fs.rmSync(data, { recursive: true, force: true });
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function call(method, url, token, body) {
  const headers = {};
  if (token) headers.Authorization = "Bearer " + token;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch(base + url, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  if (!res.ok) throw new Error(method + " " + url + ": " + res.status + " " + text);
  return text && text.startsWith("{") ? JSON.parse(text) : text;
}

const failures = [];
let checked = 0;
const ok = (cond, what) => (checked++, cond || failures.push(what));
const seen = (token) => call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000001.0000.seed" }] });

async function main() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  await seen(token);
  for (const [name, title] of [["Nova", "Researcher"], ["Atlas", "Planner"]]) await call("POST", "/api/v1/riveting/rivets", token, { name, title });
  const p = await call("POST", "/api/v1/pairings", token, { kind: "phone" });
  const phone = (await call("POST", "/api/v1/pair", null, { code: p.code, device: "Pixel" })).token;
  const inv = await call("POST", "/api/v1/invites", token, { name: "Kim", hours: 48 });
  const kim = (await call("POST", "/api/v1/join", null, { code: inv.code, name: "Kim", device: "ThinkPad" })).token;
  await seen(kim);

  const browser = await playwright.chromium.launch();
  const open = async (as, vw, vh, scheme) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, hasTouch: vw < 900, colorScheme: scheme || "dark" });
    await ctx.addCookies([{ name: "burrow_bubble", value: as, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    // Composio's page, as the person finishing it: the account connects, and Composio sends the
    // browser back to the server with what it adds to the address.
    await page.route("https://connect.example.org/**", async (route) => {
      const id = route.request().url().split("/").pop();
      const a = model.accounts.find((x) => x.id === id);
      a.status = "ACTIVE";
      a.name = "sam@example.org";
      const back = model.links.find((l) => l.id === id).callback;
      await route.fulfill({ status: 302, headers: { Location: back + "&status=success&connected_account_id=" + id } });
    });
    await page.goto(base + "/app/");
    await page.waitForSelector("[data-act=tab]");
    await page.evaluate(() => openPage("integrations"));
    await page.waitForSelector("#page .pintro");
    return page;
  };
  const fits = (page) => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  const shot = async (page, name) => {
    if (!shots) return;
    await page.mouse.move(1, 1);
    await page.waitForTimeout(150);
    await page.screenshot({ path: path.join(shots, name + ".png") });
  };
  const section = (page) => page.locator(".pintro", { hasText: "Apps through Composio" });

  // 0. Before the owner adds a key: everyone is told who adds it and where, at the top of the
  // page, and nobody is offered Composio with a key of their own.
  for (const [who, as, says] of [["the owner's phone", phone, "Add your Composio project key from a paired computer."], ["a teammate", kim, "Ask Sam to add a Composio key to this server."]]) {
    const pg = await open(as, 390, 844);
    await section(pg).waitFor();
    ok((await section(pg).locator(".pnote", { hasText: says }).count()) === 1, who + " is told how the key gets added");
    ok(await pg.evaluate(() => document.querySelector("#page .hd .t").textContent === "Apps through Composio"), "Composio's section is the first on the page for " + who);
    ok((await pg.locator(".prow", { hasText: "through your own Composio account" }).count()) === 0, who + " isn't offered Composio with a key of their own");
    ok((await pg.locator(".prow", { hasText: "Issues, pull requests and code in your repositories." }).count()) === 1, "with no key, Rivet's own GitHub is offered to " + who);
    ok((await fits(pg)) <= 0, "the page with no key fits a phone for " + who);
    await pg.context().close();
  }

  // 1. The owner's key.
  const wide = await open(token, 1400, 900);
  ok((await section(wide).count()) === 1, "the owner sees Composio's section");
  await wide.getByRole("button", { name: "Add Key" }).click();
  await wide.locator("input[type=password]").fill(CONNECT_KEY);
  await wide.getByRole("button", { name: "Save Key" }).click();
  await wide.locator(".err", { hasText: "That's a Connect key" }).waitFor();
  ok(true, "a Connect key is refused with a sentence");
  await wide.locator("input[type=password]").fill("");
  await shot(wide, "owner-key-dark");
  await wide.locator("input[type=password]").fill(KEY);
  await wide.getByRole("button", { name: "Save Key" }).click();
  await wide.locator(".chip.ok", { hasText: "Key saved" }).waitFor();
  ok(!(await wide.content()).includes(KEY), "a saved key isn't in the page");
  ok(!JSON.stringify(await call("GET", "/api/v1/composio", token)).includes(KEY), "a saved key isn't sent back");
  for (let i = 0; i < 50 && !(await call("GET", "/api/v1/composio", token)).library; i++) await sleep(100);

  // 2. The library.
  await wide.evaluate(() => showPage());
  await wide.getByRole("button", { name: "Browse Apps" }).click();
  await wide.locator(".cp-card").first().waitFor();
  ok((await wide.locator(".cp-card").count()) === 10, "the apps ready to connect: " + (await wide.locator(".cp-card").count()));
  ok((await wide.locator(".cp-count").textContent()) === "10 apps", "the count");
  await wide.locator(".cp-card").first().locator(".cp-tile.has-mark").waitFor();
  ok(true, "a mark from the server's own cache");
  await shot(wide, "library-dark");
  await wide.locator("#cp-q").fill("mail");
  await wide.locator(".cp-count", { hasText: "1 app" }).waitFor();
  ok((await wide.locator(".cp-card .cp-name").allTextContents()).join() === "Gmail", "the search narrows the list");
  await shot(wide, "search-dark");
  await wide.locator("#cp-q").fill("");
  await wide.locator(".cp-count", { hasText: "10 apps" }).waitFor();
  await wide.locator(".cp-cat", { hasText: "Developer tools" }).click();
  await wide.locator(".cp-count", { hasText: "2 apps" }).waitFor();
  ok(true, "a category narrows the list");
  await wide.locator(".cp-cat", { hasText: "All" }).click();
  await wide.getByLabel(/Show apps that need setup/).check();
  await wide.locator(".cp-count", { hasText: "12 apps" }).waitFor();
  ok((await wide.locator(".cp-line.warn").count()) === 2, "apps that need setup say so");

  // 4. An app that needs setup.
  await wide.locator(".cp-card", { hasText: "Salesforce" }).click();
  await wide.locator(".cp-warn").waitFor();
  ok((await wide.getByRole("button", { name: "Connect" }).count()) === 0, "no Connect for an app that needs setup");
  ok((await wide.getByRole("link", { name: "Open Composio" }).count()) === 1, "the owner is shown where to set it up");
  await shot(wide, "needs-setup-dark");

  // 3. Connect, and back.
  await wide.getByRole("button", { name: "All Apps" }).click();
  await wide.locator(".cp-card", { hasText: "Gmail" }).click();
  await wide.getByRole("button", { name: "Connect" }).waitFor();
  await shot(wide, "app-connect-dark");
  await wide.getByRole("button", { name: "Connect" }).click();
  await wide.locator(".prow", { hasText: "Connected as sam@example.org" }).waitFor();
  ok((await wide.getByRole("button", { name: "Disconnect" }).count()) === 1, "a connected app has Disconnect");
  ok(model.sessions[0].user.startsWith("rivet-") && !model.sessions[0].user.includes("sam"), "the person's Composio user says nothing about them");
  await shot(wide, "connected-dark");
  await wide.locator(".hd", { hasText: "Tools" }).scrollIntoViewIfNeeded();
  ok((await wide.locator(".cp-tool").count()) === 12, "a switch per tool");
  ok((await wide.locator("#cp-tq").count()) === 0, "no search for an app with 12 tools");
  await wide.locator(".cp-tool", { hasText: "Create messages" }).locator(".switch").click();
  await wide.locator(".cp-tool", { hasText: "Create messages" }).locator(".switch[aria-checked=false]").waitFor();
  ok(true, "a tool turned off stays off");
  await wide.locator(".prow", { hasText: "Every Rivet" }).locator(".switch").click();
  await wide.locator(".prow", { hasText: "Nova" }).waitFor();
  await wide.locator(".prow", { hasText: "Nova" }).locator(".switch").click();
  await wide.locator(".prow", { hasText: "Nova" }).locator(".switch[aria-checked=true]").waitFor();
  const gmail = (await call("GET", "/api/v1/composio", token)).connected[0];
  ok(gmail.who === "rivets" && gmail.rivets.length === 1, "chosen Rivets are kept");
  await shot(wide, "tools-dark");
  ok((await fits(wide)) <= 0, "nothing is wider than a wide window");

  // 5. The phone and the teammate.
  for (const [vw, vh] of [[390, 844], [360, 800]]) {
    const ph = await open(phone, vw, vh);
    ok((await ph.getByRole("button", { name: "Add Key" }).count()) + (await ph.getByRole("button", { name: "Replace Key" }).count()) === 0, "a phone has no key controls");
    await ph.locator(".prow", { hasText: "Hugging Face" }).waitFor();
    ok((await ph.locator(".prow", { hasText: "Issues, pull requests and code in your repositories." }).count()) === 0, "with the key, an app Composio has isn't offered as Rivet's own too");
    ok((await ph.locator(".prow", { hasText: "1Password" }).count()) === 1 && (await ph.locator(".prow", { hasText: "MCP server" }).count()) === 1, "what Composio doesn't have stays in the Library");
    await ph.getByRole("button", { name: "Open" }).first().click();
    await ph.locator(".prow", { hasText: "Connected as" }).waitFor();
    ok((await ph.getByRole("button", { name: "Disconnect" }).count()) === 0, "a phone doesn't disconnect");
    ok((await ph.locator(".cp-tool .switch:not([disabled])").count()) === 0, "a phone's tool switches only show");
    ok((await fits(ph)) <= 0, "nothing is wider than a phone " + vw + " wide");
    await ph.getByRole("button", { name: "All Apps" }).click();
    await ph.locator(".cp-card").first().waitFor();
    ok((await fits(ph)) <= 0, "the library fits a phone " + vw + " wide");
    await ph.locator(".cp-card", { hasText: "Slack" }).click();
    await ph.locator(".pnote", { hasText: "Connect apps on a paired computer." }).waitFor();
    ok((await ph.getByRole("button", { name: "Connect" }).count()) === 0, "a phone has no Connect");
    await ph.context().close();
  }
  const k = await open(kim, 1400, 900);
  ok((await k.getByRole("button", { name: "Add Key" }).count()) + (await k.getByRole("button", { name: "Replace Key" }).count()) === 0, "a teammate has no key controls");
  ok((await k.locator(".prow", { hasText: "Gmail" }).count()) === 0, "a teammate sees none of the owner's apps");
  ok((await call("GET", "/api/v1/composio", kim)).connected.length === 0, "and the server sends none");
  await k.context().close();

  // Pictures of each, phone and wide, light and dark.
  if (shots) {
    for (const scheme of ["light", "dark"]) {
      for (const [w, hgt, tag] of [[1400, 900, "wide"], [390, 844, "phone"]]) {
        const pg = await open(token, w, hgt, scheme);
        const name = (n) => n + "-" + tag + "-" + scheme;
        await shot(pg, name("owner-key"));
        await pg.getByRole("button", { name: "Browse Apps" }).click();
        await pg.locator(".cp-card").first().waitFor();
        await shot(pg, name("library"));
        await pg.locator("#cp-q").fill("notion");
        await pg.locator(".cp-count", { hasText: "1 app" }).waitFor();
        await shot(pg, name("search"));
        await pg.locator("#cp-q").fill("");
        await pg.locator(".cp-count", { hasText: "9 apps" }).waitFor();
        await pg.locator(".cp-card", { hasText: "Notion" }).click();
        await pg.getByRole("button", { name: "Connect" }).waitFor();
        await shot(pg, name("app-connect"));
        await pg.getByRole("button", { name: "All Apps" }).click();
        await pg.getByLabel(/Show apps that need setup/).check();
        await pg.locator(".cp-card", { hasText: "Zendesk" }).click();
        await pg.locator(".cp-warn").waitFor();
        await shot(pg, name("needs-setup"));
        await pg.getByRole("button", { name: "All Apps" }).click();
        await pg.evaluate(() => cpOpen("app", "gmail"));
        await pg.locator(".prow", { hasText: "Connected as" }).waitFor();
        await shot(pg, name("connected"));
        await pg.locator(".hd", { hasText: "Tools" }).evaluate((e) => e.scrollIntoView({ block: "start" }));
        await shot(pg, name("tools"));
        await pg.context().close();
      }
    }
  }
  await wide.context().close();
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
  console.error(failures.length + " of " + checked + " checks failed:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("Composio's apps on the Integrations page: " + checked + " checks passed.");
