// A Rivet's memories in its details, and the ways into the Memory and Routines views now that
// they have no tabs above the Rivets list. Starts a scratch server from the built binary with
// three Rivets (many memories, one, none), a room, a routine, a phone and two guests, and
// checks, in a wide window, a narrow one and on a phone: the tabs that are left and their
// tooltips, the Memories section's rows, count and See All Memories, a row opening the Memory
// view on its line, the Rivets heading's menu, a room's memory from its header, Home's
// routines line, the phone's header buttons and Back, a phone reading without changing, and
// what a guest sees of a shared room.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/memories.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_MEMORIES_SHOTS=FOLDER also saves pictures there, light and dark.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_MEMORIES_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-memories-"));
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
async function call(method, url, token, body, raw) {
  const headers = {};
  if (token) headers.Authorization = "Bearer " + token;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch(base + url, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  if (raw) return res.status;
  if (!res.ok) throw new Error(method + " " + url + ": " + res.status + " " + text);
  return text && text.startsWith("{") ? JSON.parse(text) : text;
}

const NOVA = ["Sam doesn't eat shellfish.", "Sam's passport is renewed in March.", "Lilia holds a table for 8 with a $50 deposit.", "Sam likes places a short walk from the G train.", "The dinner is Saturday at 7, for 8 people.", "Jo is bringing the cake.", "The florist closes at 5 on Fridays, and the order has to be picked up before then or it goes back on the shelf."];
const memory = (pinned, rest) => (pinned.length ? "## Pinned\n" + pinned.map((l) => "- " + l).join("\n") + "\n" : "") + (rest.length ? "## Remembered\n" + rest.map((l) => "- " + l).join("\n") + "\n" : "");

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  const rivets = {};
  for (const [name, title] of [["Nova", "Planner"], ["Kai", "Booker"], ["Ada", "Writer"]]) rivets[name] = (await call("POST", "/api/v1/riveting/rivets", token, { name, title, model: "claude" })).id;
  await call("POST", "/api/v1/riveting/rooms", token, { name: "Sam's birthday", members: ["Nova", "Kai"], lead: "Nova" });
  const room = (await call("GET", "/api/v1/riveting", token)).rooms[0].id;
  await call("PUT", "/api/v1/riveting/memory/rivet:" + rivets.Nova, token, { text: memory(NOVA.slice(0, 2), NOVA.slice(2)) });
  await call("PUT", "/api/v1/riveting/memory/rivet:" + rivets.Kai, token, { text: memory([], ["Lilia's host is called Bea."]) });
  await call("PUT", "/api/v1/riveting/memory/room:" + room, token, { text: memory(["Sam turns 30 on Saturday."], ["No gifts, no fuss."]) });
  await call("PUT", "/api/v1/riveting/memory/shared", token, { text: memory([], ["Sam writes in American English."]) });
  await call("POST", "/api/v1/riveting/routines", token, { rivet: rivets.Nova, name: "Morning plan", instruction: "Say what's on today.", zone: "UTC", schedule: { kind: "days", days: [true, true, true, true, true, true, true], time: "12:00" } });
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000000.0001.seed" }] });
  const p = await call("POST", "/api/v1/pairings", token, { kind: "phone" });
  const phone = (await call("POST", "/api/v1/pair", null, { code: p.code, device: "Pixel" })).token;
  // Jo reads the room and its memory; Lee talks in it and isn't shown its memory.
  const guests = {};
  for (const [name, access, mem] of [["Jo", "read", true], ["Lee", "edit", false]]) {
    const inv = await call("POST", "/api/v1/shares", token, { kind: "room", thing: room, access, memory: mem, name });
    guests[name] = (await call("POST", "/api/v1/join", null, { code: inv.code, name, device: "Phone" })).token;
  }
  return { token, phone, guests, rivets, room };
}

const failures = [];
let checked = 0;
const ok = (cond, what) => (checked++, cond || failures.push(what));

async function main() {
  const { token, phone, guests, rivets, room } = await seed();
  const browser = await playwright.chromium.launch();
  const open = async (vw, vh, who, q) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, hasTouch: vw < 900 });
    await ctx.addCookies([{ name: "burrow_bubble", value: who, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + "/app/" + (q || ""));
    await page.waitForSelector("[data-act=tab], [data-act=menu]");
    await page.waitForTimeout(300);
    return page;
  };
  const settle = (page) => page.waitForTimeout(450);
  const rivetsTab = async (page) => {
    if (!(await page.locator("[data-act=tab][data-tab=rivets]:visible").count())) {
      await page.locator(".tabs [data-act=menu]").click();
      await page.locator('.dr-go[data-id="rivets"]').click();
    } else await page.locator("[data-act=tab][data-tab=rivets]:visible").first().click();
    await settle(page);
  };
  const chat = async (page, name) => {
    await page.locator("[data-act=open][data-conv='chat:" + rivets[name] + "']").first().click();
    await settle(page);
  };
  const text = (page, sel) => page.locator(sel).first().textContent();
  const rows = (page) => page.$$eval(".rv-mside .rv-mtext", (els) => els.map((e) => e.textContent));
  const lines = (page) => page.$$eval("#rv-mem .rv-mem-line:not(.rv-mem-add)", (els) => els.map((e) => (e.querySelector("input") ? e.querySelector("input").value : e.textContent)));
  const newest = NOVA.slice(2).reverse();

  // --- A wide window ----------------------------------------------------------------------
  {
    const page = await open(1400, 900, token);
    await rivetsTab(page);
    // Two tabs are left, and each one's tooltip is its own name.
    const tabs = await page.$$eval(".rv-views button", (els) => els.map((e) => [e.dataset.view, e.title, e.getAttribute("aria-label")].join("|")));
    ok(JSON.stringify(tabs) === JSON.stringify(["chat|Chat|Chat", "board|Board|Board"]), "the tabs above the Rivets list are " + tabs);

    // With no chat open, the heading's menu still reaches both views.
    ok((await page.evaluate(() => S.conv)) === null, "a chat is open before one is picked");
    await page.locator("[data-act=rv-more]").click();
    const items = await page.$$eval(".rv-menu-item", (els) => els.map((e) => e.textContent));
    ok(JSON.stringify(items) === JSON.stringify(["Routines", "Memories"]), "the Rivets heading's menu lists " + items);
    await page.locator(".rv-menu-item", { hasText: "Memories" }).click();
    await settle(page);
    ok(/Shared memory/.test(await text(page, "#rv-mem h2")) && (await page.locator(".rv-mem-tabs").count()) === 0 && (await lines(page)).includes("Sam writes in American English."), "Memories with no chat open doesn't show the shared memory");
    await page.locator("[data-act=rv-more]").click();
    await page.locator(".rv-menu-item", { hasText: "Routines" }).click();
    await settle(page);
    ok((await page.locator("#routines").count()) === 1 && /Morning plan/.test(await text(page, "#routines")), "Routines in the heading's menu doesn't open the Routines view");

    // Nova, with many: the pinned lines, then the newest, four in all, and how many there are.
    await chat(page, "Nova");
    ok(JSON.stringify(await rows(page)) === JSON.stringify(NOVA.slice(0, 2).concat(newest.slice(0, 2))), "Nova's details list " + (await rows(page)));
    ok((await text(page, ".rv-mside .rv-sec-n")) === "(7)" && (await text(page, ".rv-mside .rv-mmore")) === "3 more" && (await page.locator(".rv-mside .rv-mpin").count()) === 2, "Nova's count, what's left over or the pinned marks are wrong");
    const side = await page.evaluate(() => {
      const d = document.querySelector("#rv-details"), tall = [...document.querySelectorAll(".rv-mside .rv-mtext")].map((e) => e.getBoundingClientRect().height);
      return { over: d.scrollWidth - d.clientWidth, tall: Math.max(...tall) };
    });
    ok(side.over <= 0 && side.tall < 44, "the Memories section is wider than the details, or a row runs past two lines: " + JSON.stringify(side));
    if (shots) await shot(page, "wide-many");

    // A row opens the Memory view on its line.
    await page.locator(".rv-mside .rv-mrow").nth(2).click();
    await settle(page);
    ok((await page.locator('.rv-mem-tabs [data-shared="0"][aria-pressed="true"]').count()) === 1 && /Nova's memory/.test(await text(page, "#rv-mem h2")), "a row doesn't open Nova's memory");
    ok((await page.locator(".rv-mem-line.at input").inputValue()) === newest[0] && (await page.evaluate(() => document.activeElement && document.activeElement.value)) === newest[0], "the Memory view isn't on the line that was picked");
    ok(JSON.stringify(await lines(page)) === JSON.stringify(NOVA.slice(0, 2).concat(newest)), "the Memory view lists " + (await lines(page)));
    if (shots) await shot(page, "wide-memory-view");

    // A line added in the view shows in the details.
    await page.locator("#rv-mem-add").fill("Bea holds the corner table.");
    await page.locator("#rv-mem-form button").click();
    await settle(page);
    await page.locator("[data-act=rv-view][data-view=chat]").click();
    await settle(page);
    ok((await text(page, ".rv-mside .rv-sec-n")) === "(8)" && (await rows(page))[2] === "Bea holds the corner table.", "a line added in the Memory view isn't in the details: " + (await rows(page)));

    // See All Memories and See All Routines.
    await page.locator(".rv-mside [data-act=rv-mem-all]").click();
    await settle(page);
    ok((await lines(page)).length === 8 && (await page.locator(".rv-mem-line.at").count()) === 0, "See All Memories doesn't open Nova's whole memory");
    await page.locator("[data-act=rv-view][data-view=chat]").click();
    await settle(page);
    await page.locator("[data-act=rt-all]").click();
    await settle(page);
    ok((await page.locator("#routines").count()) === 1, "See All Routines doesn't open the Routines view");

    // One memory, and none.
    await chat(page, "Kai");
    ok(JSON.stringify(await rows(page)) === JSON.stringify(["Lilia's host is called Bea."]) && (await text(page, ".rv-mside .rv-sec-n")) === "(1)" && (await page.locator(".rv-mside .rv-mmore").count()) === 0, "Kai's one memory shows as " + (await rows(page)));
    if (shots) await shot(page, "wide-one");
    await chat(page, "Ada");
    ok(/Nothing remembered yet\. Ada adds a line while it works\./.test(await text(page, ".rv-mside .rt-snone")) && (await page.locator(".rv-mside .rv-sec-n").count()) === 0 && (await page.locator(".rv-mside [data-act=rv-mem-all]").count()) === 1, "Ada's empty Memories section reads: " + (await text(page, ".rv-mside")));
    if (shots) await shot(page, "wide-none");

    // The menu with a chat open goes to that Rivet's memory.
    await chat(page, "Kai");
    await page.locator("[data-act=rv-more]").click();
    await page.locator(".rv-menu-item", { hasText: "Memories" }).click();
    await settle(page);
    ok(/Kai's memory/.test(await text(page, "#rv-mem h2")), "Memories with Kai's chat open doesn't show Kai's memory");

    // A room has no details: its memory opens from its header, and the button goes back.
    await page.locator("[data-act=open][data-conv='room:" + room + "']").click();
    await settle(page);
    ok(/Room memory/.test(await text(page, "#rv-mem h2")), "the Memory view doesn't follow from Kai to the room");
    await page.locator('.rv-top [data-act=rv-view][aria-pressed="true"]').click();
    await settle(page);
    ok((await page.locator("#rv-mem").count()) === 0 && (await page.locator("#chat").count()) === 1, "the room's memory button doesn't go back to its chat");
    await page.locator('.rv-top [data-act=rv-view][data-view=memory]').click();
    await settle(page);
    ok(/Room memory/.test(await text(page, "#rv-mem h2")) && (await lines(page)).includes("Sam turns 30 on Saturday."), "the room's header doesn't open its memory");

    // Home's routines line still lands in the Routines view.
    await page.locator("[data-act=tab][data-tab=home]").click();
    await page.waitForSelector("#home .hm-tile");
    const line = page.locator("#home [data-act=tab][data-tab=routines]").first();
    ok((await line.count()) === 1, "Home has no routines line to follow");
    if (await line.count()) {
      await line.click();
      await settle(page);
      ok((await page.locator("#routines").count()) === 1 && (await page.locator('.ribbon [data-tab=rivets][aria-current="page"]').count()) === 1, "Home's routines line doesn't open the Routines view");
    }
    // A link to a chat still opens it.
    await page.context().close();
    const linked = await open(1400, 900, token, "#conv=" + encodeURIComponent("chat:" + rivets.Nova));
    await settle(linked);
    ok((await linked.evaluate(() => S.conv)) === "chat:" + rivets.Nova && (await linked.locator(".rv-mside").count()) === 1, "a link to a chat doesn't open it with its details");
    await linked.context().close();
  }

  // --- A window too narrow for the details beside the chat -----------------------------------
  {
    const page = await open(1000, 800, token);
    await rivetsTab(page);
    await chat(page, "Nova");
    await page.locator("[data-act=rv-sheet]").first().click();
    await settle(page);
    ok((await page.locator(".rv-sheet .rv-mside .rv-mrow").count()) === 4, "the details over the chat have no Memories section");
    await page.locator(".rv-sheet [data-act=rv-mem-all]").click();
    await settle(page);
    ok((await page.locator(".rv-sheet").count()) === 0 && /Nova's memory/.test(await text(page, "#rv-mem h2")), "See All Memories from the details over the chat doesn't open the Memory view");
    await page.context().close();
  }

  // --- A phone --------------------------------------------------------------------------------
  for (const [who, can] of [[token, true], [phone, false]]) {
    const tag = can ? "390, a computer's pairing: " : "390, a phone's pairing: ";
    const page = await open(390, 844, who);
    await rivetsTab(page);
    const head = await page.$$eval("header.top .btn.icon", (els) => els.map((e) => e.getAttribute("aria-label")));
    ok(JSON.stringify(head) === JSON.stringify(["Board", "Routines and memories"]), tag + "the Rivets header has " + head);
    // The menu beside Board opens Routines, and fits the phone.
    await page.locator("header.top [data-act=rv-more]").click();
    const menu = await page.evaluate(() => {
      const m = document.querySelector(".rv-menu").getBoundingClientRect();
      return { items: [...document.querySelectorAll(".rv-menu-item")].map((e) => e.textContent), in: m.left >= 0 && m.right <= innerWidth };
    });
    ok(JSON.stringify(menu.items) === JSON.stringify(["Routines", "Memories"]) && menu.in, tag + "the header's menu is " + JSON.stringify(menu));
    if (shots && can) await shot(page, "phone-rivets-menu");
    await page.locator(".rv-menu-item", { hasText: "Routines" }).click();
    await settle(page);
    ok((await page.locator("#routines").count()) === 1, tag + "the header's menu doesn't open Routines");
    await page.locator("header.top .back").click();
    await settle(page);
    // Memories, with no Rivet picked, is the shared memory; Back returns to the list.
    await page.locator("header.top [data-act=rv-more]").click();
    await page.locator(".rv-menu-item", { hasText: "Memories" }).click();
    await settle(page);
    ok(/Shared memory/.test(await text(page, "#rv-mem h2")) && (await lines(page)).includes("Sam writes in American English."), tag + "Memories in the header's menu doesn't show the shared memory");
    await page.goBack();
    await settle(page);
    ok((await page.locator("#roster").count()) === 1 && (await page.locator("#rv-mem").count()) === 0, tag + "Back from Memories doesn't return to the list");

    // The details sheet has the section, and a row opens that line.
    await chat(page, "Nova");
    await page.locator("[data-act=rv-sheet]").first().click();
    await settle(page);
    ok((await page.locator(".rv-sheet .rv-mside .rv-mrow").count()) === 4 && (await text(page, ".rv-sheet .rv-sec-n")) === "(8)", tag + "the details sheet has no Memories section");
    const fit = await page.evaluate(() => {
      const d = document.querySelector("#rv-details");
      return { side: d.scrollWidth - d.clientWidth, page: document.documentElement.scrollWidth - innerWidth };
    });
    ok(fit.side <= 0 && fit.page <= 0, tag + "the details sheet is wider than the phone: " + JSON.stringify(fit));
    if (shots && can) {
      await page.locator(".rv-sheet .rv-mside").scrollIntoViewIfNeeded();
      await shot(page, "phone-many");
    }
    await page.locator(".rv-sheet .rv-mrow").nth(0).click();
    await settle(page);
    ok((await page.locator(".rv-sheet").count()) === 0 && /Nova's memory/.test(await text(page, "#rv-mem h2")) && (await page.locator(".rv-mem-line.at").count()) === 1, tag + "a row in the sheet doesn't open Nova's memory on its line");
    ok((await page.locator("#rv-mem input.input").count() > 0) === can && (await page.locator("#rv-mem [data-act=rv-pin]").count() > 0) === can && (await page.locator("#rv-mem-form").count() === 1) === can, tag + (can ? "a computer's pairing can't change the memory" : "a phone can change the memory"));
    ok((await lines(page))[0] === NOVA[0], tag + "the phone's Memory screen lists " + (await lines(page)));
    if (shots && can) await shot(page, "phone-memory-view");
    // Back returns to the chat the details were opened from.
    await page.goBack();
    await settle(page);
    ok((await page.locator("#chat").count()) === 1 && (await page.evaluate(() => S.conv)) === "chat:" + rivets.Nova && (await page.locator(".rv-sheet").count()) === 0, tag + "Back from a Rivet's memory doesn't return to its chat");
    if (shots && can) for (const name of ["Kai", "Ada"]) {
      await page.goBack();
      await settle(page);
      await chat(page, name);
      await page.locator("[data-act=rv-sheet]").first().click();
      await settle(page);
      await page.locator(".rv-sheet .rv-mside").scrollIntoViewIfNeeded();
      await shot(page, "phone-" + (name === "Kai" ? "one" : "none"));
      await page.goBack();
      await settle(page);
    }
    await page.context().close();
  }
  ok((await call("PUT", "/api/v1/riveting/memory/rivet:" + rivets.Nova, phone, { text: "- mine" }, true)) === 403, "the server lets a phone change a memory");

  // --- Guests see a shared room as before ---------------------------------------------------
  for (const [name, shown] of [["Jo", true], ["Lee", false]]) {
    for (const vw of [1400, 390]) {
      const tag = name + " at " + vw + ": ";
      const page = await open(vw, 844, guests[name]);
      await rivetsTab(page);
      ok((await page.locator("[data-act=rv-more], [data-act=rv-mem-all], [data-tab=routines]").count()) === 0, tag + "a guest is offered Routines or Memories");
      await page.locator("[data-act=open]").first().click();
      await settle(page);
      ok((await page.locator(".rv-mside, .rv-details").count()) === 0, tag + "a guest sees a Rivet's details");
      const button = page.locator(vw > 900 ? ".rv-top [data-act=rv-view][data-view=memory]" : "[data-act=pane][data-pane=memory]");
      ok(((await button.count()) === 1) === shown, tag + (shown ? "no way to the room's memory" : "the room's memory is offered without being shared"));
      if (shown) {
        await button.click();
        await settle(page);
        const all = await page.locator(".main").textContent();
        ok(/Sam turns 30 on Saturday\./.test(all) && /shares it with you to read/.test(all), tag + "the shared room's memory doesn't show");
        ok(!/shellfish|American English/.test(all) && (await page.locator(".rv-mem input, .rv-mem [data-act=rv-pin], .rv-mem-tabs").count()) === 0, tag + "a guest sees a Rivet's or the shared memory, or can change the room's");
        if (shots && vw > 900) await shot(page, "wide-guest-room-memory");
      }
      await page.context().close();
    }
    ok([403, 404].includes(await call("GET", "/api/v1/riveting/memory/rivet:" + rivets.Nova, guests[name], undefined, true)), name + " can read a Rivet's memory from the server");
  }

  // --- Pictures in the light theme and the retro look -----------------------------------------
  if (shots) {
    for (const [q, tag] of [["?theme=light", "light"], ["?look=retro&theme=dark", "retro"]]) {
      const page = await open(1400, 900, token, q);
      await rivetsTab(page);
      await chat(page, "Nova");
      await shot(page, "wide-many-" + tag);
      await page.context().close();
    }
  }
  await browser.close();
}

async function shot(page, name) {
  fs.mkdirSync(shots, { recursive: true });
  await page.waitForTimeout(200);
  await page.screenshot({ path: path.join(shots, "web-" + name + ".png") });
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
console.log("All " + checked + " checks of memories in a Rivet's details passed.");
