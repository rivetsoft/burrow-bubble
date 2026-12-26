// The Todos tab. Starts a scratch server from the built binary, puts a week's todos in two
// vaults' notes, and checks a wide window and a phone: the groups and what each counts, the
// sections of Today, a todo added from the line with a day, a tag and a priority read out of
// its words, ticking with Undo, a change made beside the list, deleting with Undo, the board,
// search, every vault together, and a todo's sheet staying inside a phone's screen. Each change
// is checked in the note on the server, where Rivet Notes reads it.
//
//   cargo build
//   npm install --no-save playwright && npx playwright install chromium
//   node tests/web/todos.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_TODOS_SHOTS=FOLDER also saves pictures there.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_TODOS_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-todos-"));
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

// The page's clock stands at 9:41 this morning, so a day is the same day here and on the page.
const NOW = new Date();
NOW.setHours(9, 41, 0, 0);
const pad = (n) => String(n).padStart(2, "0");
const day = (n) => {
  const d = new Date(NOW.getFullYear(), NOW.getMonth(), NOW.getDate() + n);
  return d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate());
};
const LONG = "Renew the passport before the trip and book the appointment at the consulate downtown";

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
  for (const v of ["Home", "Work"]) await call("POST", "/api/v1/notes", token, { name: v });
  const put = (v, p, text) => call("PUT", "/api/v1/notes/" + v + "/file?path=" + encodeURIComponent(p) + "&base=0", token, text, "text/plain");
  const file = (v, p) => call("GET", "/api/v1/notes/" + v + "/file?path=" + encodeURIComponent(p), token).catch((e) => String(e));
  await put("Home", "Repairs.md", "# Repairs\n\nThe gate sticks in the cold.\n\n- [ ] Fix the gate latch #task #house due:" + day(-2) + " priority:high\n  The hinge side, not the latch side.\n- [ ] Paint the fence #task #house due:" + day(1) + "\n- [ ] Not a todo, only a task\n");
  await put("Home", "Groceries.md", "# Groceries\n\n- [ ] Coffee beans #task #shopping due:" + day(0) + "\n- [ ] Oat milk #task #shopping\n- [/] Sort the pantry #task\n- [x] Water the plants #task #house due:" + day(0) + "\n");
  await put("Home", "Trip.md", "- [ ] " + LONG + " #task due:" + day(0) + " priority:medium\n- [ ] Book the train #task due:" + day(9) + "\n");
  await put("Work", "Invoices.md", "# Invoices\n\n- [ ] Send the December invoice #task #work due:" + day(0) + "\n");
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000000.0001.seed" }, { key: "todo_vault", value: "Home", clock: "1764000000000.0002.seed" }] });

  const browser = await playwright.chromium.launch();
  const open = async (vw) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: 800 }, hasTouch: vw < 900, locale: "en-US" });
    await ctx.addCookies([{ name: "burrow_bubble", value: token, url: base }]);
    const page = await ctx.newPage();
    await page.clock.setFixedTime(NOW);
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + "/app/");
    await page.waitForSelector(".tabs, [data-tab]");
    await page.evaluate(() => { localStorage.removeItem("burrow-bubble-todo-view"); TDV = null; return openTab("todos"); });
    await page.waitForSelector(".trow");
    await page.waitForTimeout(300);
    return page;
  };
  const titles = (page, within) => page.locator((within || "") + " .trow .ttl").allTextContents();
  const heads = (page) => page.locator(".tsec .hd .t").allTextContents();
  const count = (page, g) => page.locator(".tgrp[data-group=" + g + "] .tgn").first().textContent();
  const counts = async (page) => { const out = {}; for (const g of ["today", "upcoming", "overdue", "anytime", "done"]) out[g] = +(await count(page, g)); return out; };
  const group = async (page, g) => { await page.locator(".tgrp[data-group=" + g + "]").first().click(); await page.waitForSelector('.tgrp[data-group=' + g + '][aria-selected="true"]'); };
  const said = (page) => page.locator("#toast").textContent();
  const wide = (page) => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  const until = async (what, test) => { for (let i = 0; i < 40; i++) { if (await test()) return true; await sleep(100); } return false; };

  // --- A wide window --------------------------------------------------------------------------
  let page = await open(1280);
  if (shots) await page.screenshot({ path: path.join(shots, "todos-1280.png") });
  ok(same(await counts(page), { today: 3, upcoming: 2, overdue: 1, anytime: 2, done: 1 }), "the groups count " + JSON.stringify(await counts(page)));
  ok(same(await heads(page), ["Overdue", "Today", "Done"]), "Today's sections are " + (await heads(page)));
  ok(same(await titles(page), ["Fix the gate latch", LONG, "Coffee beans", "Water the plants"]), "Today lists " + (await titles(page)));
  ok((await page.locator(".tcounts").textContent()) === "7 open·2 due today·1 overdue", "the header counts " + (await page.locator(".tcounts").textContent()));
  ok(!(await page.locator(".todos").textContent()).includes("Not a todo"), "a task without a todo tag is listed");
  ok(/2 days late/.test(await page.locator(".trow", { hasText: "Fix the gate latch" }).locator(".tdue").textContent()) && (await page.locator(".trow", { hasText: "Fix the gate latch" }).locator(".tdue.late").count()) === 1, "an overdue todo doesn't say how late it is");
  ok(/Repairs/.test(await page.locator(".trow", { hasText: "Fix the gate latch" }).locator(".tnote").textContent()), "a todo doesn't name its note");
  ok((await wide(page)) <= 0, "Todos makes a wide window scroll sideways by " + (await wide(page)));
  ok(/Pick a todo/.test(await page.locator(".tdetail").textContent()), "nothing says to pick a todo");

  await group(page, "upcoming");
  ok(same(await heads(page), ["Tomorrow", "Next week"]) && same(await titles(page), ["Paint the fence", "Book the train"]), "Upcoming shows " + (await heads(page)) + ": " + (await titles(page)));
  await group(page, "anytime");
  ok(same(await titles(page), ["Oat milk", "Sort the pantry"]), "Anytime lists " + (await titles(page)));
  ok((await page.locator(".trow", { hasText: "Sort the pantry" }).locator('.tbox[aria-checked="mixed"]').count()) === 1 && /In progress/.test(await page.locator(".trow", { hasText: "Sort the pantry" }).textContent()), "a todo in progress doesn't say so");
  await page.locator('.ttagbtn[data-tag="shopping"]').click();
  await page.waitForSelector('.ttagbtn[data-tag="shopping"][aria-pressed="true"]');
  ok(same(await titles(page), ["Oat milk"]) && (await count(page, "today")) === "1", "only #shopping shows " + (await titles(page)) + ", with " + (await count(page, "today")) + " for today");
  await page.locator('.ttagbtn[data-tag="shopping"]').click();
  await page.waitForSelector('.ttagbtn[data-tag="shopping"][aria-pressed="false"]');

  // The line to add reads a day, a tag and a priority out of the words.
  await group(page, "today");
  await page.fill("#td-add", "Call the vet tomorrow #pets !high");
  await page.waitForSelector("#td-add-chips .tc");
  const chips = await page.locator("#td-add-chips .tc").allTextContents();
  ok(chips.length === 3 && chips.some((c) => /High/.test(c)) && chips.some((c) => /#pets/.test(c)), "the line read its words as " + chips);
  if (shots) await page.screenshot({ path: path.join(shots, "todos-add-1280.png") });
  await page.press("#td-add", "Enter");
  ok(await until("add", async () => /Added to Upcoming\./.test(await said(page))), "adding one for tomorrow said: " + (await said(page)));
  const vet = await file("Home", "todos/Call the vet.md");
  ok(vet === "- [ ] Call the vet #task #pets due:" + day(1) + " priority:high\n", "a todo added from the line was written as: " + vet);
  ok((await page.inputValue("#td-add")) === "" && (await count(page, "upcoming")) === "3", "after adding, the line holds " + (await page.inputValue("#td-add")) + " and Upcoming counts " + (await count(page, "upcoming")));
  await page.locator("#toast button", { hasText: "Show" }).click();
  await page.waitForSelector('.tgrp[data-group=upcoming][aria-selected="true"]');
  ok((await titles(page)).includes("Call the vet"), "Show doesn't open the group the todo went to");

  // A word the line read can be kept as a word.
  await page.fill("#td-add", "Read today's paper today");
  await page.waitForSelector("#td-add-chips .tc");
  await page.locator("#td-add-chips .tx").first().click();
  ok((await page.locator("#td-add-chips .tc").count()) === 0, "a day kept as words is still read as a day");
  await page.fill("#td-add", "");

  // Ticking a todo ticks it in its note; Undo puts it back.
  await group(page, "today");
  await page.locator('.trow [data-act=td-tick][aria-label="Coffee beans"]').click();
  ok(await until("tick", async () => /Marked done\./.test(await said(page))), "ticking a todo said: " + (await said(page)));
  ok((await file("Home", "Groceries.md")).includes("- [x] Coffee beans #task #shopping due:" + day(0)), "a tick isn't in the note: " + (await file("Home", "Groceries.md")));
  ok(same(await titles(page, ".tsec.done"), ["Coffee beans", "Water the plants"]) && (await count(page, "today")) === "2", "a ticked todo didn't go under Done: " + (await titles(page)));
  await page.locator("#toast button", { hasText: "Undo" }).click();
  ok(await until("untick", async () => (await file("Home", "Groceries.md")).includes("- [ ] Coffee beans #task")), "Undo left the tick in the note");
  ok(await until("untick", async () => (await count(page, "today")) === "3"), "Undo left the todo ticked on the page");

  // A todo picked shows beside the list, and a change there is saved as it's made.
  await page.locator(".trow .tmain", { hasText: "Fix the gate latch" }).click();
  await page.waitForSelector(".tdetail #tf-title");
  ok((await page.inputValue(".tdetail #tf-title")) === "Fix the gate latch" && (await page.inputValue(".tdetail #tf-notes")) === "The hinge side, not the latch side.", "the todo opened as " + (await page.inputValue(".tdetail #tf-title")) + " with the notes " + (await page.inputValue(".tdetail #tf-notes")));
  ok((await page.locator('.tdetail [data-act=tf-prio][data-v="3"][aria-pressed="true"]').count()) === 1 && (await page.locator(".trow.sel").count()) === 1, "the open todo's priority or row isn't marked");
  if (shots) await page.screenshot({ path: path.join(shots, "todo-1280.png") });
  await page.locator('.tdetail [data-act=tf-due]', { hasText: "Tomorrow" }).click();
  ok(await until("due", async () => (await file("Home", "Repairs.md")).includes("- [ ] Fix the gate latch #task #house due:" + day(1) + " priority:high\n  The hinge side, not the latch side.\n")), "a new due date isn't in the note, or its notes went: " + (await file("Home", "Repairs.md")));
  ok(await until("due", async () => (await count(page, "overdue")) === "0" && (await count(page, "upcoming")) === "4"), "after a new due date the groups count " + JSON.stringify(await counts(page)));
  ok((await page.inputValue(".tdetail #tf-title").catch(() => "")) === "Fix the gate latch", "the todo closed when it left the group shown");
  await page.fill(".tdetail #tf-title", "Fix the gate hinge");
  await page.locator(".tdetail #tf-title").blur();
  ok(await until("title", async () => (await file("Home", "Repairs.md")).includes("- [ ] Fix the gate hinge #task #house due:" + day(1) + " priority:high")), "new words aren't in the note: " + (await file("Home", "Repairs.md")));
  ok((await file("Home", "Repairs.md")).includes("- [ ] Not a todo, only a task\n") && (await file("Home", "Repairs.md")).startsWith("# Repairs\n\nThe gate sticks in the cold.\n"), "changing a todo changed the rest of its note");

  // Deleting takes the todo and its notes out of the note; Undo puts them back.
  await page.locator(".tdetail [data-act=td-del]").click();
  ok(await until("delete", async () => /Todo deleted\./.test(await said(page))), "deleting a todo said: " + (await said(page)));
  ok(!(await file("Home", "Repairs.md")).includes("gate hinge") && !(await file("Home", "Repairs.md")).includes("hinge side"), "a deleted todo or its notes are still in the note: " + (await file("Home", "Repairs.md")));
  await page.locator("#toast button", { hasText: "Undo" }).click();
  ok(await until("undelete", async () => (await file("Home", "Repairs.md")).includes("- [ ] Fix the gate hinge #task #house due:" + day(1) + " priority:high\n  The hinge side, not the latch side.\n")), "Undo didn't put a deleted todo back: " + (await file("Home", "Repairs.md")));

  // A todo in a note of its own takes its note with it to the trash, and Undo brings the note back.
  await group(page, "upcoming");
  await page.locator(".trow .tmain", { hasText: "Call the vet" }).click();
  await page.waitForFunction(() => (document.querySelector(".tdetail #tf-title") || {}).value === "Call the vet");
  await page.locator(".tdetail [data-act=td-del]").click();
  ok(await until("delete", async () => /404/.test(await file("Home", "todos/Call the vet.md"))), "a note left empty by its only todo is still there: " + (await file("Home", "todos/Call the vet.md")));
  ok(await until("delete", async () => /Todo deleted\./.test(await said(page)) && !(await titles(page)).includes("Call the vet")), "a deleted todo is still listed: " + (await titles(page)));
  await page.locator("#toast button", { hasText: "Undo" }).click();
  ok(await until("undelete", async () => (await file("Home", "todos/Call the vet.md")) === "- [ ] Call the vet #task #pets due:" + day(1) + " priority:high\n"), "Undo didn't bring a todo's own note back: " + (await file("Home", "todos/Call the vet.md")));
  ok(await until("undelete", async () => (await titles(page)).includes("Call the vet")), "a todo brought back isn't listed: " + (await titles(page)));

  // The board: To do, In progress and Done.
  await page.locator("[data-act=td-view]").click();
  await page.waitForSelector(".tcol");
  const cols = await page.$$eval(".tcol", (els) => els.map((c) => c.querySelector(".tcol-hd .ttl").textContent + " " + c.querySelectorAll(".tcard").length));
  ok(same(cols, ["To do 7", "In progress 1", "Done 1"]), "the board's columns are " + cols);
  ok((await page.locator('.tcol[data-col="1"] .tcard .ttl').textContent()) === "Sort the pantry", "In progress doesn't hold the todo in progress");
  if (shots) await page.screenshot({ path: path.join(shots, "todos-board-1280.png") });
  ok((await wide(page)) <= 0, "the board makes a wide window scroll sideways by " + (await wide(page)));
  await page.locator('.tcol[data-col="1"] .tcard').focus();
  await page.keyboard.press("ArrowRight");
  ok(await until("board", async () => (await file("Home", "Groceries.md")).includes("- [x] Sort the pantry #task")), "moving a card to Done with the keyboard didn't tick it: " + (await file("Home", "Groceries.md")));
  await page.locator("[data-act=td-view]").click();
  await page.waitForSelector(".tgrp");

  // Search looks through every group, and All vaults brings the other vault's in.
  await page.locator("[data-act=td-find]").click();
  await page.fill("#td-q", "the");
  ok(await until("search", async () => same(await heads(page), ["Open", "Done"])), "searching shows the sections " + (await heads(page)));
  ok((await titles(page)).includes("Water the plants") && (await titles(page)).includes("Book the train") && !(await titles(page)).includes("Oat milk"), "searching for “the” found " + (await titles(page)));
  await page.fill("#td-q", "zzz");
  ok(await until("search", async () => /Nothing matches/.test(await page.locator("#todos").textContent())), "a search with nothing found says: " + (await page.locator("#todos").textContent()));
  await page.fill("#td-q", "");
  await group(page, "today");
  await page.selectOption("#td-vault", "*");
  ok(await until("vaults", async () => (await titles(page)).includes("Send the December invoice")), "All vaults doesn't show the other vault's todos: " + (await titles(page)));
  ok(/Work · Invoices/.test(await page.locator(".trow", { hasText: "Send the December invoice" }).locator(".tnote").textContent()), "with every vault shown a todo doesn't name its vault");
  await page.context().close();

  // --- A phone --------------------------------------------------------------------------------
  page = await open(390);
  if (shots) await page.screenshot({ path: path.join(shots, "todos-390.png") });
  ok((await wide(page)) <= 0, "Todos is " + (await wide(page)) + "px wider than a phone");
  ok((await page.locator(".tgroups.stickers .tgrp").count()) === 5 && (await page.locator(".tdetail").count()) === 0, "a phone doesn't show the groups as stickers over the list alone");
  ok(/open/.test(await page.locator(".tstamps").textContent()), "a phone's header doesn't count the todos: " + (await page.locator(".tstamps").textContent()));
  const pinned = await page.evaluate(() => { const a = document.querySelector("#td-add-form").getBoundingClientRect(), t = document.querySelector(".tabs").getBoundingClientRect(); return a.bottom <= t.top + 1 && a.left >= 0 && a.right <= innerWidth; });
  ok(pinned, "the line to add isn't pinned over the tabs");
  const row = page.locator(".trow", { hasText: LONG });
  const fit = await row.evaluate((r) => { const b = r.getBoundingClientRect(), t = r.querySelector(".ttl").getBoundingClientRect(); return b.left >= 0 && b.right <= innerWidth && t.right <= innerWidth; });
  ok(fit, "a long todo runs off a phone's screen");
  await row.locator(".tmain").click();
  await page.waitForSelector(".tsheet #tf-title");
  if (shots) await page.screenshot({ path: path.join(shots, "todo-390.png") });
  const sheet = await page.evaluate(() => { const r = document.querySelector(".tsheet .sheet").getBoundingClientRect(); const out = [...document.querySelectorAll(".tsheet .tf-prop, .tsheet .tf-foot, .tsheet .tf-title")].filter((p) => { const b = p.getBoundingClientRect(); return b.left < -1 || b.right > innerWidth + 1; }).length; return { in: r.left >= 0 && r.right <= innerWidth + 1 && r.bottom <= innerHeight + 1, out }; });
  ok(sheet.in && sheet.out === 0 && (await wide(page)) <= 0, "the todo's sheet runs off a phone's screen: " + JSON.stringify(sheet));
  ok((await page.locator('.tsheet [role=dialog][aria-label="Change Todo"]').count()) === 1, "the sheet isn't a dialog named Change Todo");
  await page.fill(".tsheet #tf-title", "");
  await page.locator(".tsheet #tf-save").click();
  ok(await until("words", async () => /Give the todo a few words\./.test(await page.locator(".tsheet .err").textContent())), "a todo with no words was saved, or nothing said why not");
  await page.fill(".tsheet #tf-title", "Renew the passport");
  await page.locator('.tsheet [data-act=tf-prio][data-v="1"]').click();
  await page.locator(".tsheet #tf-save").click();
  await page.waitForFunction(() => !document.querySelector(".tsheet"));
  ok((await file("Home", "Trip.md")).startsWith("- [ ] Renew the passport #task due:" + day(0) + " priority:low\n"), "a change saved from the sheet was written as: " + (await file("Home", "Trip.md")));
  ok((await titles(page)).includes("Renew the passport"), "a change saved from the sheet isn't in the list");

  // A new one with its details, from the sheet.
  await page.locator("[data-act=td-new]").click();
  await page.waitForSelector(".tsheet #tf-title");
  await page.fill(".tsheet #tf-title", "Order seeds");
  await page.locator(".tsheet [data-act=tf-due]", { hasText: "Today" }).click();
  await page.selectOption(".tsheet #tf-note", "Groceries.md");
  await page.locator(".tsheet #tf-save").click();
  await page.waitForFunction(() => !document.querySelector(".tsheet"));
  ok((await file("Home", "Groceries.md")).endsWith("- [ ] Order seeds #task due:" + day(0) + "\n"), "a todo added to a note was written as: " + (await file("Home", "Groceries.md")));
  ok(await until("new", async () => (await titles(page)).includes("Order seeds")), "a todo added from the sheet isn't in the list");

  // A group with nothing in it says so.
  await group(page, "overdue");
  ok(/Nothing overdue/.test(await page.locator(".tempty").textContent()), "an empty group says: " + (await page.locator("#todos").textContent()));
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
console.log("All " + checked + " checks of Todos passed.");
