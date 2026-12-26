// Preferences, Devices. Starts a scratch server from the built binary, pairs a phone and a second
// computer with it, and checks the page from a computer and from the phone: this device and the
// list, renaming, forgetting with its second step, a computer made a phone, the last computer
// kept, a pairing code with its countdown and the device that used it marked New, and what a
// phone may and may not do there.
//
//   cargo build
//   npm install --no-save playwright && npx playwright install chromium
//   node tests/web/devices.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_DEVICES_SHOTS=FOLDER also saves pictures there.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_DEVICES_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-devices-"));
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
async function ask(method, url, token, body) {
  const headers = {};
  if (token) headers.Authorization = "Bearer " + token;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch(base + url, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  return { status: res.status, body: text && text.startsWith("{") ? JSON.parse(text) : text };
}
async function call(method, url, token, body) {
  const got = await ask(method, url, token, body);
  if (got.status >= 400) throw new Error(method + " " + url + ": " + got.status + " " + JSON.stringify(got.body));
  return got.body;
}

const LONG = "Samira's ThinkPad X1 Carbon in the upstairs office (work)";

const failures = [];
let checked = 0;
const ok = (cond, what) => (checked++, cond || failures.push(what));
const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);

async function main() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/paste (\S+) to become/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  const pair = async (kind, device) => (await call("POST", "/api/v1/pair", null, { code: (await call("POST", "/api/v1/pairings", token, { kind })).code, device })).token;
  // A second apart, so the list's order, newest first, is theirs.
  await sleep(1100);
  const phone = await pair("phone", "Pixel");
  await sleep(1100);
  const tower = await pair("computer", "Tower");
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000000.0001.seed" }] });
  const devices = async () => (await call("GET", "/api/v1/devices", token)).devices;

  const browser = await playwright.chromium.launch();
  const open = async (vw, who) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: 800 }, hasTouch: vw < 900, locale: "en-US" });
    await ctx.addCookies([{ name: "burrow_bubble", value: who, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + "/app/");
    await page.waitForSelector(".tabs, [data-tab]");
    await page.evaluate(() => openPage("devices"));
    await page.waitForSelector("#page .prow");
    await page.waitForTimeout(300);
    return page;
  };
  const rows = (page) => page.$$eval("#page .prow", (els) => els.map((r) => r.querySelector(".ttl").firstChild.textContent));
  const row = (page, name) => page.locator("#page .prow", { hasText: name });
  const press = (page, name, label) => row(page, name).locator("button", { hasText: label }).first().click();
  const wide = (page) => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  const inside = (page) => page.evaluate(() => [...document.querySelectorAll("#page .prow, #page .prow .btn, #page .pairing, #page .pcard, #page input")].filter((e) => { const r = e.getBoundingClientRect(); return r.width && (r.left < -1 || r.right > innerWidth + 1); }).length);
  const until = async (test) => { for (let i = 0; i < 60; i++) { if (await test()) return true; await sleep(100); } return false; };
  const error = (page) => page.locator("#page .err").first().textContent().catch(() => "");

  // --- A computer, in a wide window -----------------------------------------------------------
  let page = await open(1280, token);
  if (shots) await page.screenshot({ path: path.join(shots, "devices-1280.png") });
  const mine = await page.locator("#page .boxed .setrow").first().textContent();
  ok(/Laptop/.test(mine) && mine.includes("127.0.0.1:" + port + " · Sam") && /Computer/.test(mine), "this device's card says: " + mine);
  ok(same(await rows(page), ["Tower", "Pixel", "Laptop"]), "the devices are listed as " + (await rows(page)));
  ok(/^Phone · seen now$/.test(await row(page, "Pixel").locator(".sub").textContent()) && /^Computer · seen now$/.test(await row(page, "Tower").locator(".sub").textContent()), "a device's line says: " + (await row(page, "Pixel").locator(".sub").textContent()) + " / " + (await row(page, "Tower").locator(".sub").textContent()));
  ok((await row(page, "Laptop").locator(".chip", { hasText: "This device" }).count()) === 1 && (await page.locator("#page .prow .chip", { hasText: "This device" }).count()) === 1, "this device isn't the one marked in the list");
  ok((await page.locator("#page .prow button", { hasText: "Rename" }).count()) === 3 && (await page.locator("#page .prow button", { hasText: "Forget" }).count()) === 3, "a computer can't rename and forget each device");
  ok((await wide(page)) <= 0 && (await inside(page)) === 0, "Devices runs off a wide window");

  // Renaming: a name is needed, Cancel leaves it, and a new name reaches the server.
  await press(page, "Pixel", "Rename");
  await page.waitForSelector("#page .pedit input");
  ok((await page.inputValue("#page .pedit input")) === "Pixel" && (await page.evaluate(() => document.activeElement === document.querySelector("#page .pedit input"))), "the name to change isn't in the field, ready to type over");
  if (shots) await page.screenshot({ path: path.join(shots, "devices-rename-1280.png") });
  await page.fill("#page .pedit input", "   ");
  await page.locator("#page .pedit button", { hasText: "Save" }).click();
  await page.waitForTimeout(400);
  ok((await page.locator("#page .pedit").count()) === 1 && (await devices()).some((d) => d.name === "Pixel"), "a device was renamed to nothing");
  ok(/name/i.test(await error(page)), "nothing says a device needs a name: " + (await error(page)));
  await page.locator("#page .pedit button", { hasText: "Cancel" }).click();
  await page.waitForFunction(() => !document.querySelector("#page .pedit"));
  ok(same(await rows(page), ["Tower", "Pixel", "Laptop"]), "Cancel changed the list to " + (await rows(page)));
  await press(page, "Pixel", "Rename");
  await page.fill("#page .pedit input", "Pixel 9");
  await page.press("#page .pedit input", "Enter");
  ok(await until(async () => same(await rows(page), ["Tower", "Pixel 9", "Laptop"])), "after a rename the list is " + (await rows(page)));
  ok((await devices()).some((d) => d.name === "Pixel 9" && d.kind === "phone"), "a new name isn't on the server");
  ok((await page.locator("#page .pedit").count()) === 0 && (await page.locator("#page .prow", { hasText: "Pixel 9" }).locator("p", { hasText: "can't become a computer" }).count()) === 0, "the rename form stayed open");

  // A long name stays inside the page.
  await press(page, "Tower", "Rename");
  await page.fill("#page .pedit input", LONG);
  await page.press("#page .pedit input", "Enter");
  ok(await until(async () => (await rows(page))[0] === LONG), "a long name wasn't kept: " + (await rows(page)));
  ok((await wide(page)) <= 0 && (await inside(page)) === 0, "a long name runs off a wide window");
  await press(page, LONG, "Rename");
  await page.fill("#page .pedit input", "Tower");
  await page.press("#page .pedit input", "Enter");
  await until(async () => (await rows(page))[0] === "Tower");

  // Forgetting asks first; Keep It keeps it, and a forgotten device is signed out at once.
  await press(page, "Pixel 9", "Forget");
  await page.waitForSelector("#page .prow.sure");
  const sure = await row(page, "Pixel 9").textContent();
  ok(/Forget Pixel 9\?/.test(sure) && /Pixel 9 will need a new code to connect again\./.test(sure) && /Keep It/.test(sure) && /Forget Device/.test(sure), "before forgetting, the row says: " + sure);
  if (shots) await page.screenshot({ path: path.join(shots, "devices-forget-1280.png") });
  ok((await page.locator("#page .prow.sure").count()) === 1 && (await ask("GET", "/api/v1/me", phone)).status === 200, "asking forgot the device already");
  await press(page, "Pixel 9", "Keep It");
  await page.waitForFunction(() => !document.querySelector("#page .prow.sure"));
  ok(same(await rows(page), ["Tower", "Pixel 9", "Laptop"]) && (await ask("GET", "/api/v1/me", phone)).status === 200, "Keep It didn't keep the device");
  await press(page, "Pixel 9", "Forget");
  await press(page, "Pixel 9", "Forget Device");
  ok(await until(async () => same(await rows(page), ["Tower", "Laptop"])), "after forgetting the phone the list is " + (await rows(page)));
  ok((await ask("GET", "/api/v1/me", phone)).status === 401, "a forgotten phone is still signed in");

  // A computer can be made a phone, after a second step, and then can't pair or forget others.
  await press(page, "Tower", "Rename");
  await page.locator("#page .pedit button", { hasText: "Make It a Phone" }).click();
  await page.waitForSelector('#page .pedit button:has-text("Make It a Phone Now")');
  ok(/Make Tower a phone\? It stops being able to pair or forget devices at once\./.test(await page.locator("#page .pedit").textContent()) && (await devices()).find((d) => d.name === "Tower").kind === "computer", "making a computer a phone doesn't ask first: " + (await page.locator("#page .pedit").textContent()));
  await page.locator("#page .pedit button", { hasText: "Make It a Phone Now" }).click();
  ok(await until(async () => /^Phone · seen/.test(await row(page, "Tower").locator(".sub").textContent().catch(() => ""))), "a computer made a phone still says: " + (await row(page, "Tower").locator(".sub").textContent().catch(() => "")));
  ok((await ask("POST", "/api/v1/pairings", tower, { kind: "phone" })).status === 403, "a computer made a phone can still pair devices");
  ok((await page.locator("#page .pedit").count()) === 0, "the form stayed open after the change");

  // The last computer can't be forgotten or made a phone, and the page says why.
  await press(page, "Laptop", "Forget");
  await page.waitForSelector("#page .prow.sure");
  ok(/Forget this device\?/.test(await page.locator("#page .prow.sure").textContent()), "forgetting this device asks: " + (await page.locator("#page .prow.sure").textContent()));
  await page.locator("#page .prow.sure button", { hasText: "Forget Device" }).click();
  ok(await until(async () => /This is your last computer/.test(await error(page))), "forgetting the last computer said: " + (await error(page)));
  ok((await ask("GET", "/api/v1/me", token)).status === 200 && same(await rows(page), ["Tower", "Laptop"]), "the last computer was forgotten");
  await press(page, "Laptop", "Rename");
  await page.locator("#page .pedit button", { hasText: "Make It a Phone" }).click();
  await page.locator("#page .pedit button", { hasText: "Make It a Phone Now" }).click();
  ok(await until(async () => /last computer/i.test(await error(page))), "making the last computer a phone said: " + (await error(page)));
  ok((await devices()).find((d) => d.name === "Laptop").kind === "computer", "the last computer was made a phone");

  // Pairing: what to pair, then a code with its countdown; the device that uses it is marked New.
  await page.locator("#page button", { hasText: "Pair a Device" }).click();
  await page.waitForSelector("#page .kinds");
  ok((await page.locator("#page .pedit").count()) === 0, "a rename left open stays open under the pairing card");
  ok(same(await page.$$eval("#page .kind b", (els) => els.map((e) => e.textContent)), ["Phone", "Computer"]), "the kinds to pair are " + (await page.$$eval("#page .kind b", (els) => els.map((e) => e.textContent))));
  await page.locator("#page .pcard button", { hasText: "Cancel" }).click();
  await page.waitForFunction(() => !document.querySelector("#page .kinds"));
  await page.locator("#page button", { hasText: "Pair a Device" }).click();
  await page.locator("#page .kind", { hasText: "Computer" }).click();
  await page.waitForSelector("#page .pairing .code");
  const shown = (await page.locator("#page .pairing .code").textContent()).trim();
  const link = (await page.locator("#page .pairing .link").textContent()).trim();
  ok(/^\S{3} \S{3,}$/.test(shown) && link.startsWith(base + "/") && (await page.locator("#page .pairing .qr-box svg").count()) === 1, "the pairing box shows the code " + shown + " and the link " + link);
  ok(/^Works once, for [0-2]:\d\d$/.test(await page.locator("#page .pairing .timer").textContent()) && /Pair a computer/.test(await page.locator("#page .pcard h3").textContent()), "the pairing card says: " + (await page.locator("#page .pcard").textContent()));
  if (shots) await page.screenshot({ path: path.join(shots, "devices-pairing-1280.png") });
  ok((await wide(page)) <= 0 && (await inside(page)) === 0, "the pairing card runs off a wide window");
  const desk = (await call("POST", "/api/v1/pair", null, { code: shown.replace(/\s/g, ""), device: "Desk" })).token;
  ok(await until(async () => (await rows(page))[0] === "Desk" && (await page.locator("#page .pairing").count()) === 0), "a device that used the code didn't show, or the code stayed up: " + (await rows(page)));
  ok((await row(page, "Desk").locator(".chip", { hasText: "New" }).count()) === 1, "the device just paired isn't marked New");
  ok((await ask("POST", "/api/v1/pair", null, { code: shown.replace(/\s/g, ""), device: "Again" })).status >= 400, "a pairing code worked twice");
  await page.context().close();

  // --- A phone --------------------------------------------------------------------------------
  const pixel = await pair("phone", "Pixel");
  page = await open(390, pixel);
  if (shots) await page.screenshot({ path: path.join(shots, "devices-390.png") });
  const own = await page.locator("#page .boxed .setrow").first().textContent();
  ok(/Pixel/.test(own) && /Phone/.test(own), "a phone's own card says: " + own);
  ok(same(await rows(page), ["Pixel", "Desk", "Tower", "Laptop"]), "a phone lists the devices as " + (await rows(page)));
  ok((await page.locator("#page button", { hasText: "Pair a Device" }).count()) === 0 && (await page.locator("#page .prow button", { hasText: "Rename" }).count()) === 0, "a phone is offered pairing or renaming");
  ok((await page.locator("#page .prow button", { hasText: "Forget" }).count()) === 1 && (await row(page, "Pixel").locator("button", { hasText: "Forget" }).count()) === 1, "a phone can forget something other than itself");
  ok((await wide(page)) <= 0 && (await inside(page)) === 0, "Devices is " + (await wide(page)) + "px wider than a phone, with " + (await inside(page)) + " parts off its screen");
  await press(page, "Pixel", "Forget");
  await page.waitForSelector("#page .prow.sure");
  ok((await wide(page)) <= 0 && (await inside(page)) === 0, "the question before forgetting runs off a phone's screen");
  if (shots) await page.screenshot({ path: path.join(shots, "devices-forget-390.png") });
  await page.locator("#page .prow.sure button", { hasText: "Forget Device" }).click();
  ok(await until(async () => (await ask("GET", "/api/v1/me", pixel)).status === 401), "a phone that forgot itself is still signed in");
  ok(await until(async () => (await page.locator("#page").count()) === 0 && (await page.locator("input").count()) > 0), "a phone that forgot itself still shows Preferences");
  ok((await ask("GET", "/api/v1/me", desk)).status === 200, "forgetting one device signed another out");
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
console.log("All " + checked + " checks of Devices passed.");
