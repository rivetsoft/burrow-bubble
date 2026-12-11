// Answering a Rivet's suggestion of a new Rivet from a browser. Starts a scratch server from the
// built binary with a stand-in provider whose Rivet suggests a new Rivet, and clicks Make Rivet on
// the card, paired as a computer in a wide window and paired as a phone on a phone: each time the
// Rivet the card showed is made, the card is gone and the chat says so. A guest of a shared room
// sees no card and makes nothing by asking the server.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/offers.mjs [target/debug/burrow-bubble]

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const fake = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../../../crates/rivet-engine/tests/fake.py");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-offers-"));
const port = await freePort();
const base = "http://127.0.0.1:" + port;

let log = "";
const server = spawn(bin, ["serve", "--data", data, "--listen", "127.0.0.1:" + port], { stdio: ["ignore", "pipe", "pipe"] });
server.stdout.on("data", (b) => (log += b));
server.stderr.on("data", (b) => (log += b));
const stop = () => {
  server.kill();
  fs.rmSync(data, { recursive: true, force: true });
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function call(method, url, token, body) {
  const headers = {};
  if (token) headers.Authorization = "Bearer " + token;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch(base + url, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  return { status: res.status, body: text && text.startsWith("{") ? JSON.parse(text) : text };
}
async function must(method, url, token, body) {
  const got = await call(method, url, token, body);
  if (got.status >= 300) throw new Error(method + " " + url + ": " + got.status + " " + JSON.stringify(got.body));
  return got.body;
}

// The stand-in provider: every reply suggests a Rivet with this name.
function suggests(name) {
  const reply = "Reviews need someone.\n```rivet\nname: " + name + "\ntitle: Reviews\nsoul: Careful.\nwhy: Nobody reads reviews.\n```";
  const file = path.join(data, "tools/bin/claude");
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, "#!/bin/sh\nexport RIVET_ENGINE_FAKE_REPLY='" + reply + "'\nexec python3 '" + fake + "' claude ok \"$@\"\n", { mode: 0o755 });
}

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await must("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  const nova = (await must("POST", "/api/v1/riveting/rivets", token, { name: "Nova", title: "Travel", model: "claude" })).id;
  await must("POST", "/api/v1/riveting/rivets", token, { name: "Kai", title: "Booker", model: "claude" });
  await must("POST", "/api/v1/riveting/rooms", token, { name: "Trip", members: ["Nova", "Kai"], lead: "Nova" });
  const room = (await must("GET", "/api/v1/riveting", token)).rooms[0].id;
  await must("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000000.0001.seed" }] });
  const p = await must("POST", "/api/v1/pairings", token, { kind: "phone" });
  const phone = (await must("POST", "/api/v1/pair", null, { code: p.code, device: "Pixel" })).token;
  const inv = await must("POST", "/api/v1/shares", token, { kind: "room", thing: room, access: "edit", name: "Jo" });
  const guest = (await must("POST", "/api/v1/join", null, { code: inv.code, name: "Jo", device: "Phone" })).token;
  return { token, phone, guest, nova };
}

const failures = [];
let checked = 0;
const ok = (cond, what) => {
  checked++;
  if (!cond) failures.push(what);
};

async function main() {
  const { token, phone, guest, nova } = await seed();
  const browser = await playwright.chromium.launch();
  const open = async (vw, vh, who) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, hasTouch: vw < 900, isMobile: vw < 900 });
    await ctx.addCookies([{ name: "burrow_bubble", value: who, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + "/app/");
    await page.waitForSelector("[data-act=tab], [data-act=menu]");
    await page.waitForTimeout(300);
    if (!(await page.locator("[data-act=tab][data-tab=rivets]:visible").count())) {
      await page.locator(".tabs [data-act=menu]").click();
      await page.locator('.dr-go[data-id="rivets"]').click();
    } else await page.locator("[data-act=tab][data-tab=rivets]:visible").first().click();
    await page.waitForTimeout(450);
    await page.locator("[data-act=open][data-conv='chat:" + nova + "']").first().click();
    await page.waitForTimeout(450);
    return page;
  };
  const rivets = async () => (await must("GET", "/api/v1/riveting", token)).rivets;
  const offers = async () => (await must("GET", "/api/v1/riveting", token)).offers;

  for (const [vw, vh, who, pairing, name] of [[1400, 900, token, "a computer", "Juno"], [390, 844, phone, "a phone", "Mira"]]) {
    suggests(name);
    const page = await open(vw, vh, who);
    await must("POST", "/api/v1/riveting/chats/chat:" + nova + "/messages", who, { text: "Make me a Rivet for reviews." });
    for (let i = 0; i < 100 && !(await offers()).length; i++) await sleep(100);
    ok((await offers()).some((o) => o.name === name), pairing + ": no card for " + name);
    const make = page.locator("[data-act=offer][data-make=true]").first();
    await make.waitFor({ timeout: 10000 }).catch(() => {});
    ok(await make.count(), pairing + ": the page shows no Make Rivet");
    if (await make.count()) await make.click();
    for (let i = 0; i < 50 && !(await rivets()).some((r) => r.name === name); i++) await sleep(100);
    const made = (await rivets()).find((r) => r.name === name);
    ok(made && made.title === "Reviews" && made.soul === "Careful.", pairing + ": Make Rivet didn't make " + name + " as the card showed (" + JSON.stringify((await offers()).map((o) => o.name)) + " still waiting)");
    ok(!(await offers()).length, pairing + ": the card is still waiting");
    await page.waitForTimeout(500);
    ok(await page.getByText("You made " + name + ", as Nova suggested.").count(), pairing + ": the chat doesn't say " + name + " was made");
    ok(!(await page.locator("[data-act=offer]").count()), pairing + ": the card still shows");
    await page.context().close();
  }

  // Jo, a guest of Trip, never sees a card and can't answer one.
  suggests("Pia");
  await must("POST", "/api/v1/riveting/chats/chat:" + nova + "/messages", token, { text: "One more?" });
  for (let i = 0; i < 100 && !(await offers()).length; i++) await sleep(100);
  const card = (await offers())[0];
  ok(card && card.name === "Pia", "no card for Pia");
  const seen = await call("GET", "/api/v1/riveting", guest);
  ok(!(seen.body.offers || []).length, "a guest sees a card");
  const answered = await call("POST", "/api/v1/riveting/offers/" + (card ? card.id : "pia"), guest, { make: true });
  ok([401, 403, 404].includes(answered.status), "a guest answered a card: " + answered.status);
  ok(!(await rivets()).some((r) => r.name === "Pia"), "a guest made Pia");

  await browser.close();
}

main()
  .then(() => {
    stop();
    if (failures.length) {
      console.error(failures.length + " of " + checked + " checks failed:\n- " + failures.join("\n- "));
      process.exit(1);
    }
    console.log("Answering a Rivet's suggestion: " + checked + " checks passed");
  })
  .catch((e) => {
    stop();
    console.error(e.stack || e.message, "\n", log.slice(-2000));
    process.exit(1);
  });
