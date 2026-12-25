// The Calendar tab. Starts a scratch server from the built binary, puts a month's events in
// its calendar over CalDAV, and checks a wide window and a phone: the month fills the window in
// weeks of one height, a busy day says how many more events it has and opens them, the list of
// calendars and its one Accounts button, stepping through months, and an event made on the page
// reaching the server.
//
//   cargo build
//   npm install --no-save playwright && npx playwright install chromium
//   node tests/web/calendar.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_CALENDAR_SHOTS=FOLDER also saves pictures there.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_CALENDAR_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-calendar-"));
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
async function call(method, url, token, body, type = "application/json") {
  const headers = {};
  if (token) headers.Authorization = "Bearer " + token;
  if (body !== undefined) headers["Content-Type"] = type;
  const res = await fetch(base + url, { method, headers, body: body === undefined ? undefined : type === "application/json" ? JSON.stringify(body) : body });
  const text = await res.text();
  if (!res.ok) throw new Error(method + " " + url + ": " + res.status + " " + text);
  return text && text.startsWith("{") ? JSON.parse(text) : text;
}

// The page's clock stands at 9:41 on the 10th of this month; the busy day is the 15th.
const NOW = new Date();
NOW.setDate(10);
NOW.setHours(9, 41, 0, 0);
const at = (d, h, m) => new Date(NOW.getFullYear(), NOW.getMonth(), d, h, m).toISOString().replace(/[-:]/g, "").slice(0, 15) + "Z";
const event = (uid, summary, d, h, mins) => "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//EN\r\nBEGIN:VEVENT\r\nUID:" + uid + "\r\nDTSTAMP:20261201T090000Z\r\nDTSTART:" + at(d, h, 0) + "\r\nDTEND:" + at(d, h, mins) + "\r\nSUMMARY:" + summary + "\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
const MONTH = NOW.toLocaleDateString("en-US", { month: "long", year: "numeric" });
const NEXT = new Date(NOW.getFullYear(), NOW.getMonth() + 1, 1).toLocaleDateString("en-US", { month: "long", year: "numeric" });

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
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  await call("GET", "/api/v1/calendar", token);
  const busy = ["Standup", "Design review", "Lunch with Jo", "Dentist", "School pickup"];
  for (const [i, s] of busy.entries()) await call("PUT", "/dav/calendars/personal/busy" + i + ".ics", token, event("busy" + i, s, 15, 9 + 2 * i, 45), "text/calendar");
  for (const [i, s] of ["Farmers market", "Haircut", "Call the bank"].entries()) await call("PUT", "/dav/calendars/personal/three" + i + ".ics", token, event("three" + i, s, 16, 10 + 2 * i, 30), "text/calendar");
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });

  const browser = await playwright.chromium.launch();
  const open = async (vw) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: 800 }, hasTouch: vw < 900, locale: "en-US" });
    await ctx.addCookies([{ name: "burrow_bubble", value: token, url: base }]);
    const page = await ctx.newPage();
    await page.clock.setFixedTime(NOW);
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + "/app/");
    await page.waitForSelector(".tabs, [data-tab]");
    await page.evaluate(() => { S.tab = "calendar"; return refresh(); });
    await page.waitForSelector(".cal-month .cal-cell");
    await page.waitForTimeout(300);
    return page;
  };
  const cell = (page, d) => page.locator('.cal-cell:not(.dim)[data-day$="-' + String(d).padStart(2, "0") + '"]');

  // --- A wide window --------------------------------------------------------------------------
  let page = await open(1280);
  if (shots) await page.screenshot({ path: path.join(shots, "calendar-month-1280.png") });
  ok((await page.locator(".cal-cell").count()) === 42, "the month isn't six weeks of days");
  ok((await page.locator(".cal-title").textContent()) === MONTH, "the month is titled " + (await page.locator(".cal-title").textContent()));
  const fill = await page.evaluate(() => {
    const cells = [...document.querySelectorAll(".cal-cell")].map((c) => c.getBoundingClientRect());
    const heights = cells.map((r) => Math.round(r.height));
    return { gap: Math.round(innerHeight - Math.max(...cells.map((r) => r.bottom))), min: Math.min(...heights), max: Math.max(...heights), page: document.documentElement.scrollHeight - innerHeight };
  });
  ok(fill.gap >= 0 && fill.gap <= 40, "the month leaves " + fill.gap + "px empty under it");
  ok(fill.max - fill.min <= 1, "the weeks are " + fill.min + " to " + fill.max + "px tall");
  ok(fill.page <= 0, "the month makes the page scroll");
  ok(JSON.stringify(await cell(page, 15).locator(".cal-chip").allTextContents()) === JSON.stringify(busy.slice(0, 2)), "the busy day shows " + (await cell(page, 15).locator(".cal-chip").allTextContents()));
  ok((await cell(page, 15).locator(".cal-more").textContent().catch(() => "")) === "3 more", "the busy day doesn't say how many more it has");
  ok((await cell(page, 16).locator(".cal-chip").count()) === 3 && (await cell(page, 16).locator(".cal-more").count()) === 0, "a day with three events doesn't show the three");
  ok((await page.locator(".cal-cell.today").count()) === 1 && (await page.locator('.cal-cell.today[aria-current="date"] .num').textContent()) === "10", "today isn't marked in the month");
  ok((await page.locator('.cal-side [data-act="cal-settings"]').count()) === 1 && (await page.locator(".cal-foot").count()) === 0, "Accounts is in the sidebar more than once");
  ok((await page.locator(".cal-group").allTextContents()).join() === "On this server", "the calendars are grouped under " + (await page.locator(".cal-group").allTextContents()));
  ok((await page.locator(".cal-cal .ell").allTextContents()).join() === "Personal", "the calendars are " + (await page.locator(".cal-cal .ell").allTextContents()));

  // How many more opens the day, with every event in it.
  await cell(page, 15).locator(".cal-more").click();
  await page.waitForSelector(".cal-hours");
  ok((await page.locator(".cal-block").count()) === 5, "the day opened with " + (await page.locator(".cal-block").count()) + " of its 5 events");
  if (shots) await page.screenshot({ path: path.join(shots, "calendar-day-1280.png") });
  await page.locator(".cal-views summary").click();
  await page.locator('[data-act="cal-view"][data-view="month"]').click();
  await page.waitForSelector(".cal-month");

  // Next month and back.
  await page.locator('[data-act="cal-next"]').click();
  await page.waitForFunction((t) => document.querySelector(".cal-title").textContent === t, NEXT);
  ok((await page.locator(".cal-cell:not(.dim) .cal-chip").count()) === 0, "next month shows this month's events");
  await page.locator('[data-act="cal-today"]').click();
  await page.waitForFunction((t) => document.querySelector(".cal-title").textContent === t, MONTH);
  ok((await cell(page, 16).locator(".cal-chip").count()) === 3, "Today doesn't bring the month back");

  // An event made here is on the server and in the month.
  await page.locator('[data-act="cal-new"]').click();
  await page.waitForSelector('.cal-edit [name="summary"]');
  await page.fill('.cal-edit [name="summary"]', "Dinner with Ana");
  await page.locator('.cal-edit [data-act="cal-save"]').click();
  await page.waitForFunction(() => !document.querySelector(".cal-edit"));
  await page.waitForFunction(() => [...document.querySelectorAll(".cal-chip")].some((c) => c.textContent === "Dinner with Ana"));
  const from = NOW.getFullYear() + "-" + String(NOW.getMonth() + 1).padStart(2, "0") + "-01";
  const kept = await call("GET", "/api/v1/calendar?from=" + from + "&days=40", token);
  ok(kept.events.some((e) => e.summary === "Dinner with Ana"), "an event made on the page isn't on the server");
  await page.context().close();

  // --- A phone --------------------------------------------------------------------------------
  page = await open(390);
  if (shots) await page.screenshot({ path: path.join(shots, "calendar-month-390.png") });
  const phone = await page.evaluate(() => ({ wide: document.documentElement.scrollWidth - innerWidth, title: getComputedStyle(document.querySelector(".cal-title")).display, cut: [...document.querySelectorAll(".cal-heads span")].filter((s) => s.scrollWidth > s.clientWidth + 1).length }));
  ok(phone.wide <= 0, "the month is " + phone.wide + "px wider than a phone");
  ok(phone.title === "none", "a phone names the month twice");
  ok(/Calendar/.test(await page.locator(".bar, header").first().textContent()) && (await page.locator(".bar, header").first().textContent()).includes(MONTH), "a phone's bar doesn't name the month");
  ok((await page.locator('[data-act="cal-settings"]').count()) === 1, "a phone has no way to its accounts, or two");
  ok((await cell(page, 15).locator(".cal-more").textContent().catch(() => "")) === "3 more", "a phone's busy day doesn't say how many more it has");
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
console.log("All " + checked + " checks of Calendar passed.");
