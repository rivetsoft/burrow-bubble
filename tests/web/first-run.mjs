// The first minutes with a new server, in a browser: setting it up with the code from its log,
// then pairing a phone with a code and a computer with a link. Starts a scratch server from the
// built binary and checks what each screen says for a code that's too short, wrong, used or
// right, that the browser is signed in with a cookie its script can't read, what a phone may
// not do, and that a forgotten device is signed out.
//
//   cargo build
//   npm install --no-save playwright && npx playwright install chromium
//   node tests/web/first-run.mjs [target/debug/burrow-bubble]

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-first-run-"));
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

const failures = [];
let checked = 0;
const ok = (cond, what) => (checked++, cond || failures.push(what));

async function main() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/paste (\S+) to become/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);

  const browser = await playwright.chromium.launch();
  const open = async (vw, at) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: 800 }, hasTouch: vw < 900 });
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + (at || "/"));
    return page;
  };
  // What the page's own script gets from the server, with the browser's cookie.
  const ask = (page, method, url, body) =>
    page.evaluate(async ([method, url, body]) => {
      const res = await fetch(url, { method, headers: body ? { "Content-Type": "application/json" } : {}, body: body ? JSON.stringify(body) : undefined });
      const text = await res.text();
      return { status: res.status, body: text.startsWith("{") ? JSON.parse(text) : text };
    }, [method, url, body]);
  const fits = (page) => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  const inApp = (page) => page.waitForSelector("#welcome, .tabs, .ribbon, nav", { timeout: 10000 }).then(() => true, () => false);

  // --- Setting the server up ----------------------------------------------------------------
  const owner = await open(1280);
  await owner.waitForSelector("#setup-code");
  ok(/Set up Burrow Bubble/.test(await owner.locator("#setup h2").first().textContent()), "a server with no owner doesn't open on setup");
  await owner.fill("#setup-code", "abc");
  await owner.keyboard.press("Enter");
  ok(/too short/.test(await owner.locator("#setup-err").textContent()), "a code too short to be one isn't said so: " + (await owner.locator("#setup-err").textContent()));
  ok(await owner.locator("#setup-2").isHidden(), "a code too short went on to step 2");

  await owner.fill("#setup-code", "aaaa-bbbb-cccc-dddd-eeee-ffff");
  await owner.keyboard.press("Enter");
  ok(await owner.locator("#setup-2").isVisible(), "a code long enough doesn't go on to step 2");
  ok((await owner.inputValue("#setup-device")).length > 0, "the device has no name to start with");
  await owner.fill("#setup-name", "Sam");
  await owner.click("#setup-go");
  await owner.waitForFunction(() => document.querySelector("#setup-err").textContent.length > 0);
  ok(/isn't the setup code/.test(await owner.locator("#setup-err").textContent()), "a wrong code says: " + (await owner.locator("#setup-err").textContent()));
  ok(await owner.locator("#setup-1").isVisible(), "a wrong code doesn't go back to the code");
  ok((await ask(owner, "GET", "/api/v1/me")).status === 401, "a wrong code signed the browser in");

  // The right code, typed the way people type it: capitals, spaces for dashes.
  await owner.fill("#setup-code", code.toUpperCase().replace(/-/g, " "));
  await owner.keyboard.press("Enter");
  await owner.fill("#setup-name", "Sam");
  await owner.fill("#setup-device", "Desk");
  await owner.click("#setup-go");
  ok(await inApp(owner), "the right code doesn't open the app");
  const me = await ask(owner, "GET", "/api/v1/me");
  ok(me.status === 200 && me.body.person.name === "Sam" && me.body.person.role === "owner" && me.body.device.name === "Desk" && me.body.device.scope === "full", "the owner is " + JSON.stringify(me.body));
  const cookies = await owner.context().cookies();
  const cookie = cookies.find((c) => c.name === "burrow_bubble");
  ok(cookie && cookie.httpOnly && cookie.sameSite === "Strict", "the sign-in cookie is " + JSON.stringify(cookie));
  ok(!(await owner.evaluate(() => document.cookie)).includes("burrow_bubble"), "the page's script can read the sign-in cookie");
  ok(!/token/.test(JSON.stringify(me.body)), "the browser was handed its token");
  ok(new URL(owner.url()).pathname === "/", "after setup the address is " + owner.url());
  await owner.reload();
  ok(await inApp(owner), "the browser isn't signed in after a reload");
  ok((await owner.locator("#setup").count()) === 0, "setup shows again after a reload");
  const again = await ask(owner, "POST", "/api/v1/setup", { code, name: "Jo", device: "Other", browser: true });
  ok(again.status === 409, "setup ran twice: " + again.status);

  // --- A phone, with a code -----------------------------------------------------------------
  const phone = await open(390);
  await phone.waitForSelector("#pair #code");
  ok(/Pair this device/.test(await phone.locator("#pair h2").textContent()), "a server with an owner doesn't ask a new browser to pair");
  ok((await fits(phone)) <= 0, "the pairing screen is wider than a phone");
  await phone.fill("#code", "000000");
  ok((await phone.inputValue("#code")) === "000 000", "the code isn't shown in two groups: " + (await phone.inputValue("#code")));
  await phone.fill("#device", "Pocket");
  await phone.click("#pair-go");
  await phone.waitForFunction(() => document.querySelector("#pair-err").textContent.length > 0);
  ok(/doesn't match a pairing/.test(await phone.locator("#pair-err").textContent()), "a wrong pairing code says: " + (await phone.locator("#pair-err").textContent()));
  const made = await ask(owner, "POST", "/api/v1/pairings", { kind: "phone" });
  ok(made.status === 201 && /^\d{6}$/.test(made.body.code) && made.body.path.startsWith("/pair#"), "a pairing is " + JSON.stringify(made.body));
  await phone.fill("#code", made.body.code);
  await phone.click("#pair-go");
  ok(await inApp(phone), "the right pairing code doesn't open the app");
  const pocket = await ask(phone, "GET", "/api/v1/me");
  ok(pocket.status === 200 && pocket.body.person.name === "Sam" && pocket.body.device.name === "Pocket" && pocket.body.device.scope === "phone", "the phone is " + JSON.stringify(pocket.body));
  ok((await fits(phone)) <= 0, "the app is wider than a phone after pairing");
  ok((await ask(phone, "POST", "/api/v1/pairings", { kind: "phone" })).status === 403, "a phone made a pairing");

  // --- A computer, with a link --------------------------------------------------------------
  const link = await ask(owner, "POST", "/api/v1/pairings", { kind: "computer" });
  const laptop = await open(1280, link.body.path);
  await laptop.waitForSelector("#pair #device");
  ok((await laptop.locator("#code").count()) === 0, "a pairing link still asks for a code");
  await laptop.fill("#device", "Laptop");
  await laptop.click("#pair-go");
  ok(await inApp(laptop), "a pairing link doesn't open the app");
  ok(new URL(laptop.url()).pathname === "/" && !laptop.url().includes(link.body.secret), "after pairing the address is " + laptop.url());
  ok((await ask(laptop, "GET", "/api/v1/me")).body.device.scope === "full", "a computer paired by link isn't a computer");
  // The same link, a second time: it worked once, so the screen asks for a code.
  const late = await open(1280, link.body.path);
  await late.waitForSelector("#pair #device");
  await late.fill("#device", "Late");
  await late.click("#pair-go");
  await late.waitForSelector("#pair #code");
  ok(/doesn't match a pairing/.test(await late.locator("#pair-err").textContent()), "a used link says: " + (await late.locator("#pair-err").textContent()));
  ok(!late.url().includes(link.body.secret), "a used link's secret stays in the address");

  // --- The devices, and forgetting one -------------------------------------------------------
  const devices = (await ask(owner, "GET", "/api/v1/devices")).body.devices;
  ok(JSON.stringify(devices.map((d) => d.name + ":" + d.kind).sort()) === JSON.stringify(["Desk:computer", "Laptop:computer", "Pocket:phone"]), "the devices are " + JSON.stringify(devices.map((d) => d.name + ":" + d.kind)));
  const gone = devices.find((d) => d.name === "Pocket");
  ok((await ask(owner, "DELETE", "/api/v1/devices/" + gone.id)).status === 204, "the phone couldn't be forgotten");
  ok((await ask(phone, "GET", "/api/v1/me")).status === 401, "a forgotten phone is still signed in");
  await phone.reload();
  await phone.waitForSelector("#pair #code");
  ok(true, "a forgotten phone is asked to pair again");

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
  console.error(failures.length + " of " + checked + " checks failed:\n  " + failures.join("\n  "));
  process.exit(1);
}
console.log("All " + checked + " checks of setup and pairing passed.");
