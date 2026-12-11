// The web app's board, as the person runs it from a browser. Starts a scratch server from the
// built binary, with a paired computer, a phone and a guest a room is shared with, Rivets that
// answer through a stand-in engine, and checks that
//
// - a card's face shows its title, Rivet, priority, due day (late in the warning color, with a
//   Late tag and said to a screen reader) and, on Needs you, the question; each column is in the
//   desktop's order;
// - the Board tab counts the late cards, on a phone's Rivets screen and in a wide window's views,
//   following the board's filters; a Done card is never late, and a guest counts none;
// - a click opens the card, a panel at the right of a wide window and a sheet on a phone, with
//   its fields and history; Tab stays in it, Escape closes it and the card has the keyboard again;
// - the answer to a Needs you card is posted in its conversation, and Open Conversation goes to
//   the line the card came from;
// - New Card, a new title and notes, a move, a card given to another Rivet and Delete reach the
//   server; a phone has no Delete, a paired computer has;
// - a change made on another device shows on an open board and in the open card, and a change the
//   server refuses is put back under the server's own sentence;
// - a guest sees a shared room's cards' faces and nothing to open or change; a server from before
//   the board's API gives a board to read only;
// - the board and the open card read at AA contrast, in light and dark.
//
// With BOARD_SHOTS=FOLDER it also saves the board, an open card, a Needs you card and New Card,
// on a phone and wide, light and dark. Due days are set from today, so no check hangs on a date.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/board.mjs [target/debug/burrow-bubble]

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const here = path.dirname(fileURLToPath(import.meta.url));
const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BOARD_SHOTS ? path.resolve(process.env.BOARD_SHOTS) : "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-board-"));
const port = await freePort();
const base = "http://127.0.0.1:" + port;

// The stand-in engine: a Rivet's process answers each turn from what REPLY held when it started,
// one reply per turn split by \x1e (the last repeats), so the test says which turn of which Rivet
// asks the person something, as a Rivet's block. It sits beside the engine, where an engine reads.
const ASKS = "Which card do I pay the deposit with?";
const REPLY = path.join(data, "tools/bin/reply");
const reply = (text) => fs.writeFileSync(REPLY, text);
fs.mkdirSync(path.join(data, "tools/bin"), { recursive: true });
reply("On it.");
fs.writeFileSync(path.join(data, "tools/bin/claude"), "#!/bin/bash\nRIVET_ENGINE_FAKE_REPLY=\"$(cat '" + REPLY + "')\"\nexport RIVET_ENGINE_FAKE_REPLY\nexec python3 '" + path.resolve(here, "../../../../crates/rivet-engine/tests/fake.py") + "' claude talk \"$@\"\n", { mode: 0o755 });

let log = "";
const server = spawn(bin, ["serve", "--data", data, "--listen", "127.0.0.1:" + port], { stdio: ["ignore", "pipe", "pipe"] });
server.stdout.on("data", (b) => (log += b));
server.stderr.on("data", (b) => (log += b));
const stop = () => {
  server.kill();
  fs.rmSync(data, { recursive: true, force: true });
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function send(method, url, token, body) {
  const headers = {};
  if (token) headers.Authorization = "Bearer " + token;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch(base + url, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch (e) {}
  return { status: res.status, text, json };
}
async function call(method, url, token, body) {
  const res = await send(method, url, token, body);
  if (res.status >= 400) throw new Error(method + " " + url + ": " + res.status + " " + res.text);
  return res.json;
}

const failures = [];
let checked = 0;
const ok = (label, cond, extra) => {
  checked++;
  if (!cond) failures.push(label + (extra ? ": " + extra : ""));
};
async function until(what, ms = 8000) {
  const t0 = Date.now();
  for (;;) {
    const got = await what();
    if (got) return got;
    if (Date.now() - t0 > ms) return null;
    await sleep(50);
  }
}

// A day counted from today on this computer's calendar, as the board's JSON keeps it.
const day = (n) => {
  const d = new Date();
  d.setDate(d.getDate() + n);
  return d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-" + String(d.getDate()).padStart(2, "0");
};

const CARDS = "/api/v1/riveting/board/cards";
const cards = async (token) => (await call("GET", "/api/v1/riveting/board", token)).tasks;
const cardOf = async (token, title) => (await cards(token)).find((t) => t.title === title);

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });
  const pair = async (kind, device) => (await call("POST", "/api/v1/pair", null, { code: (await call("POST", "/api/v1/pairings", token, { kind })).code, device })).token;
  const phone = await pair("phone", "Pixel");
  const ids = {};
  for (const [name, title] of [["Nova", "Travel"], ["Kai", "Errands"], ["Ada", "Writing"]]) ids[name] = (await call("POST", "/api/v1/riveting/rivets", token, { name, title, model: "claude" })).id;
  const room = await call("POST", "/api/v1/riveting/rooms", token, { name: "Sam's birthday", members: [ids.Nova, ids.Kai], lead: ids.Nova });
  const invite = await call("POST", "/api/v1/shares", token, { kind: "room", thing: room.id, access: "edit", board: true, name: "Ana" });
  const guest = (await call("POST", "/api/v1/join", null, { code: invite.code, name: "Ana", device: "Phone" })).token;

  // The board: the person's cards, a Rivet's question, a room's card and a finished one. Kai's and
  // Ada's first, so Nova's process starts with the replies that ask on its third turn.
  const add = (title, rivet, more) => call("POST", CARDS, token, Object.assign({ title, rivet }, more || {}));
  const quiet = async () => (await call("GET", "/api/v1/riveting", token)).busy.length === 0;
  const settle = async () => {
    await sleep(300);
    if (!(await until(quiet, 20000))) throw new Error("the Rivets never finished their turns:\n" + log.slice(-2000));
  };
  await add("Pick up the balloons", "Kai", { priority: "urgent", due: day(2) + " 17:00", notes: "Gold and white, a dozen.\nThe party shop on Court Street closes at 6." });
  await add("Write the toast", "Ada", { due: day(30) });
  await add("Find a playlist", "Ada", { priority: "low" });
  await add("Send the invites", "Ada", { priority: "high", due: day(9) });
  const done = await add("Rent the chairs", "Kai");
  await call("PATCH", CARDS + "/" + done.id, token, { state: "done" });
  await settle();
  reply(["On it.", "On it.", "The table for six is held until Friday.\n\n```tasks\nneeds you: Book the table | " + ASKS + "\n```", "On it."].join("\x1e"));
  await add("Order the cake", "Nova", { priority: "high", due: day(-3) });
  await settle();
  const working = await add("Plan the games", "Nova", { notes: "Something for the kids too." });
  await call("PATCH", CARDS + "/" + working.id, token, { state: "working" });
  await settle();
  const listed = await call("GET", "/api/v1/shared-rooms", guest);
  const share = (Array.isArray(listed) ? listed : listed.rooms || [])[0].share;
  await call("POST", "/api/v1/shared-rooms/" + share + "/board", guest, { title: "Bring the candles", rivet: "Kai" });
  await call("POST", "/api/v1/riveting/chats/" + encodeURIComponent("chat:" + ids.Nova) + "/messages", token, { text: "Can you book us a table for Saturday?", files: [] });
  const needs = await until(async () => (await cards(token)).find((t) => t.state === "needs" && t.waiting === ASKS), 20000);
  if (!needs) throw new Error("Nova's card waiting on the person never came:\n" + JSON.stringify((await call("GET", "/api/v1/riveting/chats/" + encodeURIComponent("chat:" + ids.Nova) + "/lines?from=0&limit=50", token)).lines) + "\n" + log.slice(-2000));
  await settle();
  reply("On it.");
  return { token, phone, guest, ids, room, share, needs };
}

// Text that doesn't reach AA against what's behind it, in the open page. The same reading as
// look.mjs: each element's own text, over its own and its ancestors' backgrounds.
// Accent buttons are left out: their colors are the whole app's, set by the look.
function lowContrast(scope) {
  const parse = (s) => {
    const m = /rgba?\(([^)]+)\)/.exec(s || "");
    if (!m) return null;
    const p = m[1].split(/[ ,/]+/).filter(Boolean).map(Number);
    return [p[0], p[1], p[2], p.length > 3 ? p[3] : 1];
  };
  const lum = (c) => {
    const [r, g, b] = c.map((v) => {
      const x = v / 255;
      return x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4);
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const over = (top, under) => [0, 1, 2].map((i) => top[i] * top[3] + under[i] * (1 - top[3]));
  const behind = (el) => {
    const layers = [];
    for (let e = el; e; e = e.parentElement) {
      const st = getComputedStyle(e);
      if (st.backgroundImage !== "none" && e !== document.body && e !== document.documentElement) return null;
      const c = parse(st.backgroundColor);
      if (c && c[3] > 0) {
        layers.push(c);
        if (c[3] === 1) break;
      }
    }
    let bg = [255, 255, 255];
    for (const l of layers.reverse()) bg = over(l, bg);
    return bg;
  };
  const out = [];
  for (const el of document.querySelectorAll(scope + " *")) {
    if (el.closest("svg, [disabled], [hidden]") || ["SCRIPT", "STYLE", "OPTION", "BR"].includes(el.tagName)) continue;
    const text = [...el.childNodes].filter((n) => n.nodeType === 3 && n.textContent.trim()).map((n) => n.textContent.trim()).join(" ") || (["INPUT", "TEXTAREA"].includes(el.tagName) ? el.value : "");
    if (!text) continue;
    const r = el.getBoundingClientRect();
    const st = getComputedStyle(el);
    if (r.width === 0 || r.height === 0 || st.visibility === "hidden" || r.bottom < 0 || r.top > innerHeight) continue;
    const color = parse(st.color);
    const bg = behind(el);
    if (!color || !bg || el.closest(".btn.accent")) continue;
    const fg = over(color, bg);
    const [a, b] = [lum(fg), lum(bg)];
    const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    const px = parseFloat(st.fontSize);
    if (ratio < (px >= 24 || (px >= 18.66 && Number(st.fontWeight) >= 700) ? 3 : 4.5) - 0.005) out.push(el.tagName.toLowerCase() + "." + String(el.className).trim().replace(/\s+/g, ".") + ' "' + text.slice(0, 24) + '" ' + ratio.toFixed(2));
  }
  return [...new Set(out)];
}

async function main() {
  const { token, phone, guest, ids, share, needs } = await seed();
  const browser = await playwright.chromium.launch();
  const sizes = { wide: { viewport: { width: 1400, height: 900 } }, phone: { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 } };
  const pages = [];
  // A page on the board: the wide window's Board view, or the phone's Board screen.
  const open = async (size, tok, theme = "light", init) => {
    const ctx = await browser.newContext(Object.assign({ colorScheme: theme }, sizes[size]));
    await ctx.addCookies([{ name: "burrow_bubble", value: tok, url: base }]);
    if (init) await init(ctx);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(size + ": page error " + e.message));
    await page.goto(base + "/app/?look=modern&theme=" + theme);
    await page.waitForFunction(() => typeof S !== "undefined" && S.ov);
    if (tok !== guest) {
      await page.evaluate(async (wide) => {
        if (wide) {
          await openTab("rivets");
          document.querySelector('[data-act="rv-view"][data-view="board"]').click();
        } else await openTab("board");
      }, size === "wide");
      await page.waitForFunction(() => S.board && document.querySelector("#board .cols"));
    }
    pages.push(ctx);
    return page;
  };
  // A render once the sheet has faded in, with no passing toast and no card left focused from a check.
  const shoot = async (page, name) => {
    await page.evaluate(async () => {
      await Promise.all(document.getAnimations().map((x) => x.finished));
      document.getElementById("toast").hidden = true;
      if (document.activeElement && document.activeElement.classList.contains("bcard")) document.activeElement.blur();
    });
    await page.screenshot({ path: path.join(shots, name) });
  };
  const columnOf = (page, title) => page.evaluate((t) => [...document.querySelectorAll("#board .col")].filter((c) => [...c.querySelectorAll(".bcard .ttl")].some((x) => x.textContent === t)).map((c) => c.querySelector(".hd .t").textContent).join(), title);
  const face = (page, title) => page.locator("#board .bcard", { has: page.locator(".ttl", { hasText: new RegExp("^" + title + "$") }) });
  // The Board tab: a wide window's Board view button, or the Board button on a phone's Rivets screen.
  const boardTab = (page) => page.evaluate(() => {
    const b = document.querySelector(".bd-tab");
    return b && { label: b.getAttribute("aria-label"), count: (b.querySelector(".bd-count") || {}).textContent || "" };
  });
  const panelOpen = (page) => page.evaluate(() => !!document.querySelector(".bd-panel"));

  // --- A card's face, and the order of each column ---
  const w = await open("wide", token);
  const faces = await w.evaluate(() => Object.fromEntries([...document.querySelectorAll("#board .col")].map((c) => [c.querySelector(".hd .t").textContent, [...c.querySelectorAll(".bcard")].map((b) => b.querySelector(".ttl").textContent)])));
  ok("the columns are To do, Working, Needs you and Done", JSON.stringify(Object.keys(faces)) === JSON.stringify(["To do", "Working", "Needs you", "Done"]), JSON.stringify(faces));
  ok("To do is in the desktop's order: urgent, high by due day, then none, then low", JSON.stringify(faces["To do"]) === JSON.stringify(["Pick up the balloons", "Order the cake", "Send the invites", "Write the toast", "Bring the candles", "Find a playlist"]), JSON.stringify(faces["To do"]));
  const cake = face(w, "Order the cake");
  ok("a card shows its priority", (await cake.locator(".bd-pri").textContent()) === "High");
  ok("a late card says it was due, in the warning color", /^Was due /.test(await cake.locator(".bd-due").textContent()) && (await cake.locator(".bd-due.late").count()) === 1);
  ok("a late card is marked in words too, not color alone", (await cake.locator(".bd-late-tag").textContent()) === "Late");
  ok("a card due later has no late mark", (await face(w, "Write the toast").locator(".bd-late-tag").count()) === 0);
  ok("a card due later says when", /^Due /.test(await face(w, "Write the toast").locator(".bd-due").textContent()) && (await face(w, "Write the toast").locator(".bd-due.late").count()) === 0);
  const five = await w.evaluate(() => new Date(2000, 0, 1, 17, 0).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }));
  const dueShown = await face(w, "Pick up the balloons").locator(".bd-due").textContent();
  ok("a card due in two days shows its weekday and its time as the browser writes one", /^Due [A-Z][a-z]+day /.test(dueShown) && dueShown.endsWith(" " + five), dueShown + " / " + five);
  ok("a card shows its Rivet and where it came from", (await cake.locator(".bd-who").textContent()) === "Nova" && /^Nova/.test(await cake.locator(".bd-foot").textContent()));
  const book = face(w, "Book the table");
  ok("a Needs you card shows the question", (await book.locator(".bd-ask").textContent()) === ASKS);
  ok("a card says all of it to a screen reader", (await cake.getAttribute("aria-label")).startsWith("Order the cake, Nova, To do, High priority, Late, Was due "));
  ok("New Card shows on a paired computer", (await w.locator('[data-act="bd-new"]').count()) === 1);

  // --- The Rivet filter, and Show Older ---
  ok("the Board view counts the late cards, and says so to a screen reader", JSON.stringify(await boardTab(w)) === JSON.stringify({ label: "Board, 1 late card", count: "1" }), JSON.stringify(await boardTab(w)));
  await w.selectOption("#bd-f-rivet", "Ada");
  ok("the count follows the board's filter, and goes when none are late", JSON.stringify(await boardTab(w)) === JSON.stringify({ label: "Board", count: "" }), JSON.stringify(await boardTab(w)));
  ok("the Rivet filter shows that Rivet's cards only", JSON.stringify(await w.evaluate(() => [...new Set([...document.querySelectorAll("#board .bd-who")].map((x) => x.textContent))])) === '["Ada"]');
  await w.selectOption("#bd-f-rivet", "");
  await w.evaluate(() => {
    S.board.tasks.find((t) => t.title === "Rent the chairs").moved = Math.floor(serverNow()) - 8 * 86400;
    draw();
  });
  ok("a card finished over a week ago waits behind Show Older", (await columnOf(w, "Rent the chairs")) === "" && (await w.locator('[data-act="bd-older"]').textContent()) === "Show Older (1)");
  await w.click('[data-act="bd-older"]');
  ok("and Show Older shows it", (await columnOf(w, "Rent the chairs")) === "Done" && (await w.locator('[data-act="bd-older"]').textContent()) === "Hide Older");
  await w.click('[data-act="bd-older"]');

  // --- A Done card is never late ---
  const cakeId = (await cardOf(token, "Order the cake")).id;
  await call("PATCH", CARDS + "/" + cakeId, token, { state: "done" });
  ok("a late card moved to Done has no mark and isn't counted", !!(await until(async () => (await columnOf(w, "Order the cake")) === "Done" && (await face(w, "Order the cake").locator(".bd-late-tag").count()) === 0 && (await boardTab(w)).count === "")));
  await call("PATCH", CARDS + "/" + cakeId, token, { state: "todo" });
  ok("opened again, it's late and counted again", !!(await until(async () => (await columnOf(w, "Order the cake")) === "To do" && (await boardTab(w)).count === "1")));

  // --- Opening a card: a panel at the right of a wide window ---
  await face(w, "Pick up the balloons").click();
  await w.waitForSelector(".bd-panel");
  const box = await w.evaluate(() => {
    const r = document.querySelector(".bd-panel").getBoundingClientRect();
    return { right: r.right, width: r.width, height: r.height };
  });
  ok("a wide window opens the card as a panel at the right", box.right === 1400 && box.width === 400 && box.height === 900, JSON.stringify(box));
  const fields = await w.evaluate(() => ({ title: $("#bd-title").value, notes: $("#bd-notes").value, state: $("#bd-state").value, rivet: $("#bd-rivet").value, priority: $("#bd-priority").value, due: $("#bd-due").value, time: $("#bd-time").value, history: [...document.querySelectorAll(".bd-history li span:first-child")].map((x) => x.textContent), from: !!document.querySelector('[data-bd="conv"]'), del: !!document.querySelector('[data-bd="delete"]') }));
  ok("the card shows its title, notes, column, Rivet, priority and due day", fields.title === "Pick up the balloons" && /^Gold and white/.test(fields.notes) && fields.state === "todo" && fields.rivet === "Kai" && fields.priority === "urgent" && fields.due === day(2) && fields.time === "17:00", JSON.stringify(fields));
  ok("and its history, down to who made it", fields.history[fields.history.length - 1] === "You made the card", JSON.stringify(fields.history));
  ok("a paired computer has Delete and Open Conversation", fields.del && fields.from);
  ok("the board under it can't be reached", await w.evaluate(() => app.inert));
  for (let i = 0; i < 25; i++) await w.keyboard.press("Tab");
  ok("Tab stays in the card", await w.evaluate(() => document.querySelector(".bd-panel").contains(document.activeElement)));
  for (let i = 0; i < 25; i++) await w.keyboard.press("Shift+Tab");
  ok("Shift+Tab too", await w.evaluate(() => document.querySelector(".bd-panel").contains(document.activeElement)));
  ok("the open card reads at AA in light", JSON.stringify(await w.evaluate(lowContrast, ".bd-panel")) === "[]", JSON.stringify(await w.evaluate(lowContrast, ".bd-panel")));
  if (shots) await shoot(w, "wide-light-card.png");
  await w.keyboard.press("Escape");
  ok("Escape closes it and the card has the keyboard again", !(await panelOpen(w)) && (await w.evaluate(() => document.activeElement.classList.contains("bcard") && document.activeElement.querySelector(".ttl").textContent)) === "Pick up the balloons" && !(await w.evaluate(() => app.inert)));
  ok("the board reads at AA in light", JSON.stringify(await w.evaluate(lowContrast, "#board")) === "[]", JSON.stringify(await w.evaluate(lowContrast, "#board")));
  if (shots) await shoot(w, "wide-light-board.png");

  // --- Edit: a new title with Enter, notes kept on close, a priority, a move and a give ---
  await face(w, "Write the toast").click();
  await w.fill("#bd-title", "Write the birthday toast");
  await w.press("#bd-title", "Enter");
  await w.fill("#bd-notes", "Two minutes at most.");
  await w.selectOption("#bd-priority", "high");
  await w.selectOption("#bd-state", "working");
  await w.selectOption("#bd-rivet", "Nova");
  const toast = await until(async () => {
    const c = await cardOf(token, "Write the birthday toast");
    return c && c.notes === "Two minutes at most." && c.priority === "high" && c.state === "working" && c.rivet === "Nova" && c;
  });
  ok("a new title, notes, a priority, a move and a new Rivet reach the server", !!toast, JSON.stringify(await cardOf(token, "Write the birthday toast")));
  ok("the card's history says it was given and moved", await until(() => w.evaluate(() => [...document.querySelectorAll(".bd-history li")].map((x) => x.textContent).join("|")).then((h) => h.includes("You gave it to Nova") && h.includes("You moved it to Working"))));
  ok("the face moved to Working with it", (await columnOf(w, "Write the birthday toast")) === "Working");
  const told = await until(async () => (await call("GET", "/api/v1/riveting/chats/" + encodeURIComponent("chat:" + ids.Nova) + "/lines?from=0&limit=200", token)).lines.some((l) => /This card on the board is yours now: Write the birthday toast/.test(l.line.text)));
  ok("the Rivet it was given to is told in its chat", !!told);

  // --- Put back on refusal: a title longer than the server takes ---
  await w.evaluate(() => $("#bd-title").removeAttribute("maxlength"));
  await w.fill("#bd-title", "A title ".repeat(15).trim());
  await w.press("#bd-title", "Enter");
  ok("a change the server refuses is put back, with the server's sentence", !!(await until(() => w.evaluate(() => $(".bd-panel .err").textContent === "A card's title can be 80 characters at most." && $("#bd-title").value === "Write the birthday toast" && !!document.querySelector('#board .bcard[aria-label^="Write the birthday toast,"]')))));
  await w.keyboard.press("Escape");

  // --- Live: a change on another device shows on the open board and in the open card ---
  const balloons = await cardOf(token, "Pick up the balloons");
  await face(w, "Pick up the balloons").click();
  await w.waitForSelector(".bd-panel");
  await w.focus("#bd-notes");
  await call("PATCH", CARDS + "/" + balloons.id, phone, { state: "working", priority: "high" });
  ok("a move made on another device shows on the open board", !!(await until(async () => (await columnOf(w, "Pick up the balloons")) === "Working")));
  ok("and in the open card, which keeps the field being typed in", !!(await until(() => w.evaluate(() => $("#bd-state").value === "working" && $("#bd-priority").value === "high" && document.activeElement.id === "bd-notes"))));
  await w.keyboard.press("Escape");
  const p = await open("phone", phone, "light");
  await call("POST", CARDS, token, { title: "Buy sparklers", rivet: "Kai" });
  ok("a card added on another device shows on a phone's open board", !!(await until(async () => (await columnOf(p, "Buy sparklers")) === "To do")));

  // --- A phone: the count on the Board button of its Rivets screen ---
  await p.evaluate(() => openTab("rivets"));
  ok("a phone's Board button counts the late cards", JSON.stringify(await boardTab(p)) === JSON.stringify({ label: "Board, 1 late card", count: "1" }), JSON.stringify(await boardTab(p)));
  ok("a phone's Board button reads at AA with the count", JSON.stringify(await p.evaluate(lowContrast, ".bd-tab")) === "[]", JSON.stringify(await p.evaluate(lowContrast, ".bd-tab")));
  if (shots) await shoot(p, "phone-light-rivets.png");
  await p.evaluate(() => openTab("board"));
  await p.waitForSelector("#board .cols");

  // --- A phone: the card as a sheet, with no Delete ---
  await face(p, "Plan the games").click();
  await p.waitForSelector(".bd-panel");
  const sheet = await p.evaluate(() => {
    const r = document.querySelector(".bd-panel").getBoundingClientRect();
    return { bottom: Math.round(r.bottom), width: r.width, h: innerHeight };
  });
  ok("a phone opens the card as a sheet from the foot", sheet.bottom === sheet.h && sheet.width === 390, JSON.stringify(sheet));
  ok("a phone has no Delete", (await p.locator('[data-bd="delete"]').count()) === 0);
  ok("but changes the card", (await p.locator("#bd-state").count()) === 1);
  if (shots) await shoot(p, "phone-light-card.png");
  await p.keyboard.press("Escape");

  // --- Needs you: the answer goes to its conversation; Open Conversation goes to its line ---
  await face(p, "Book the table").click();
  await p.waitForSelector("#bd-answer");
  ok("a Needs you card shows the question, ready to answer", (await p.locator(".bd-question").textContent()) === ASKS && (await p.evaluate(() => document.activeElement.id)) === "bd-answer");
  if (shots) await shoot(p, "phone-light-needs.png");
  await p.fill("#bd-answer", "The blue one, ending in 4040.");
  await p.click('[data-bd="answer"]');
  const answered = await until(async () => (await call("GET", "/api/v1/riveting/chats/" + encodeURIComponent("chat:" + ids.Nova) + "/lines?from=0&limit=200", token)).lines.some((l) => l.line.text === "The blue one, ending in 4040."));
  ok("the answer is posted in the card's conversation", !!answered);
  await p.click('[data-bd="conv"]');
  const landed = await until(() => p.evaluate((line) => S.conv && S.conv.startsWith("chat:") && (document.querySelector("[data-from-card]") || {}).dataset?.line === String(line) && document.activeElement === document.querySelector("[data-from-card]"), needs.line));
  ok("Open Conversation goes to the line the card was made in", !!landed, JSON.stringify(await p.evaluate(() => [S.conv, (document.querySelector("[data-from-card]") || {}).outerHTML])));

  // --- New Card ---
  await w.click('[data-act="bd-new"]');
  await w.waitForSelector("#bn-title");
  ok("New Card says who is told", /Nova is told in its chat/.test(await w.locator("#bn-hint").textContent()));
  await w.fill("#bn-title", "Wrap the present");
  await w.selectOption("#bn-rivet", "Ada");
  await w.selectOption("#bn-priority", "high");
  await w.fill("#bn-due", day(5));
  await w.fill("#bn-notes", "The paper with stars.");
  await w.click(".bd-new button.accent");
  const made = await until(() => cardOf(token, "Wrap the present"));
  ok("New Card puts the card on the board with its Rivet, priority, due day and notes", made && made.rivet === "Ada" && made.priority === "high" && made.due === day(5) && made.notes === "The paper with stars." && made.state === "todo", JSON.stringify(made));
  ok("and it shows in To do with the keyboard on it", !!(await until(async () => (await columnOf(w, "Wrap the present")) === "To do" && (await w.evaluate(() => (document.activeElement.querySelector(".ttl") || {}).textContent)) === "Wrap the present")));
  ok("New Card with no title says so and adds nothing", await (async () => {
    await w.click('[data-act="bd-new"]');
    await w.click(".bd-new button.accent");
    const said = await w.locator(".bd-new .err").textContent();
    await w.keyboard.press("Escape");
    return said === "A card needs a title." && !(await w.evaluate(() => !!document.querySelector(".bd-new")));
  })());

  // --- Delete, from a paired computer ---
  await face(w, "Buy sparklers").click();
  await w.click('[data-bd="delete"]');
  await w.waitForSelector(".bd-confirm");
  await w.click(".bd-confirm button.danger");
  ok("Delete takes the card off the server's board", !!(await until(async () => !(await cardOf(token, "Buy sparklers")))));
  ok("and off the boards that are open, closing its card", !!(await until(async () => (await columnOf(w, "Buy sparklers")) === "" && !(await panelOpen(w)) && (await columnOf(p, "Buy sparklers")) === "")) || (await p.evaluate(() => !S.board)));

  // --- A guest of a shared room: faces only, nothing to open or change ---
  const g = await open("phone", guest, "light");
  await g.evaluate(async () => {
    const key = S.shared[0].conv;
    await openConv(key);
    S.pane[key] = "board";
    await loadExtra(key, "board");
    draw();
  });
  await g.waitForSelector("#board .bcard");
  ok("a guest sees the room's cards", (await face(g, "Bring the candles").count()) === 1);
  ok("a guest counts no late cards", await g.evaluate(() => bdLateCount() === 0 && !document.querySelector(".bd-count")));
  ok("as faces that open nothing", (await g.locator('#board [data-act="bd-open"], #board button.bcard').count()) === 0 && (await g.locator('[data-act="bd-new"]').count()) === 0);
  await g.locator("#board .bcard").first().click();
  ok("a click on one opens no card", !(await panelOpen(g)));
  const held = await g.evaluate(() => JSON.stringify([S.extra, S.board]));
  ok("the guest's page holds no notes and no history", !/notes|history|Gold and white|Something for the kids/.test(held), held.slice(0, 300));

  // --- A server from before the board's API: a board to read ---
  const old = await open("wide", token, "light", (ctx) =>
    ctx.route(/\/api\/v1\/riveting$/, async (route) => {
      const res = await route.fetch();
      const body = await res.json();
      delete body.board;
      route.fulfill({ response: res, json: body });
    })
  );
  ok("a server from before the board's API has no New Card and no card to open", (await old.locator('[data-act="bd-new"]').count()) === 0 && (await old.locator('#board [data-act="bd-open"]').count()) === 0);
  ok("and a card opens its conversation, as before", (await face(old, "Order the cake").getAttribute("data-act")) === "open");

  // --- Dark ---
  const wd = await open("wide", token, "dark");
  ok("the board reads at AA in dark", JSON.stringify(await wd.evaluate(lowContrast, "#board")) === "[]", JSON.stringify(await wd.evaluate(lowContrast, "#board")));
  if (shots) await shoot(wd, "wide-dark-board.png");
  await face(wd, "Book the table").click();
  await wd.waitForSelector(".bd-panel");
  ok("a Needs you card reads at AA in dark", JSON.stringify(await wd.evaluate(lowContrast, ".bd-panel")) === "[]", JSON.stringify(await wd.evaluate(lowContrast, ".bd-panel")));
  if (shots) await shoot(wd, "wide-dark-needs.png");
  await wd.keyboard.press("Escape");
  await wd.click('[data-act="bd-new"]');
  await wd.waitForSelector("#bn-title");
  ok("New Card reads at AA in dark", JSON.stringify(await wd.evaluate(lowContrast, ".bd-new")) === "[]", JSON.stringify(await wd.evaluate(lowContrast, ".bd-new")));
  if (shots) await shoot(wd, "wide-dark-new.png");
  const pd = await open("phone", phone, "dark");
  ok("a phone's board reads at AA in dark", JSON.stringify(await pd.evaluate(lowContrast, "#board")) === "[]", JSON.stringify(await pd.evaluate(lowContrast, "#board")));
  if (shots) await shoot(pd, "phone-dark-board.png");
  await pd.evaluate(() => openTab("rivets"));
  ok("a phone's Board button reads at AA with the count in dark", JSON.stringify(await pd.evaluate(lowContrast, ".bd-tab")) === "[]" && (await boardTab(pd)).count === "1", JSON.stringify(await pd.evaluate(lowContrast, ".bd-tab")));
  if (shots) await shoot(pd, "phone-dark-rivets.png");
  await pd.evaluate(() => openTab("board"));
  await pd.waitForSelector("#board .cols");
  await face(pd, "Pick up the balloons").click();
  await pd.waitForSelector(".bd-panel");
  ok("a phone's open card reads at AA in dark", JSON.stringify(await pd.evaluate(lowContrast, ".bd-panel")) === "[]", JSON.stringify(await pd.evaluate(lowContrast, ".bd-panel")));
  if (shots) await shoot(pd, "phone-dark-card.png");
  if (shots) {
    const pl = await open("phone", phone, "light");
    await shoot(pl, "phone-light-board.png");
    await pl.click('[data-act="bd-new"]');
    await pl.waitForSelector("#bn-title");
    await shoot(pl, "phone-light-new.png");
    await w.click('[data-act="bd-new"]');
    await w.waitForSelector("#bn-title");
    await shoot(w, "wide-light-new.png");
  }
  for (const ctx of pages) await ctx.close();
  await browser.close();
}

if (shots) fs.mkdirSync(shots, { recursive: true });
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
console.log("All " + checked + " checks passed: the board's cards, opened, added, changed, moved, given and deleted from a browser, followed live and put back when refused, with a guest seeing faces only.");
