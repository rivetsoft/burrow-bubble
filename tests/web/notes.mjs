// The web app's note editor is somewhere a person lands and can type: a note opened from the
// folder tree takes typing and saves it to the vault's file. Starts a scratch server from the built
// binary, makes a vault with a note in a folder, shares it to read with a guest, and checks a wide
// window with a mouse and a phone with touch.
//
// It also checks the editor's commands as a person gives them: the slash menu, the shortcuts, the
// handle that drags a block, and the bar's Add Block, Move Up and Move Down on a phone. Each
// command is typed or pressed in the page and must leave the Markdown and the cursor that Rivet
// Notes' vectors say (apps/rivet-notes/tests/editor-vectors.json).
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/notes.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_NOTES_SHOTS=FOLDER also saves pictures there, in both looks, light and dark.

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
const shots = process.env.BURROW_BUBBLE_NOTES_SHOTS || "";
const V = JSON.parse(fs.readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), "../../../rivet-notes/tests/editor-vectors.json"), "utf8"));
const M = "▮";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-notes-"));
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
  return text ? JSON.parse(text) : null;
}

const NOTE = "# Launch\n\nThe site goes live soon.\n\n- [ ] Book the venue\n- [x] Pick a date\n";

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  await call("POST", "/api/v1/notes", token, { name: "Work" });
  await call("PUT", "/api/v1/notes/Work/file?path=" + encodeURIComponent("Plans/Launch.md") + "&base=0", token, NOTE, "text/plain");
  await call("PUT", "/api/v1/notes/Work/file?path=Ideas.md&base=0", token, "# Ideas\n\nA calendar view for todos.\n", "text/plain");
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });
  const pairing = await call("POST", "/api/v1/pairings", token, { kind: "phone" });
  const phone = (await call("POST", "/api/v1/pair", null, { code: pairing.code, device: "Pixel" })).token;
  const invite = await call("POST", "/api/v1/shares", token, { kind: "vault", thing: "Work", access: "read", name: "Lee" });
  const guest = (await call("POST", "/api/v1/join", null, { code: invite.code, name: "Lee", device: "Desk" })).token;
  return { token, phone, guest };
}

// The note's file in the server's data folder.
function onDisk() {
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) {
        const hit = walk(p);
        if (hit) return hit;
      } else if (e.name === "Launch.md" && !p.includes(path.sep + "trash" + path.sep)) return p;
    }
    return null;
  };
  return fs.readFileSync(walk(path.join(data, "instances")), "utf8");
}
const findFile = (name) => {
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      const hit = e.isDirectory() ? walk(p) : e.name === name && !p.includes(path.sep + "trash" + path.sep) ? p : null;
      if (hit) return hit;
    }
    return null;
  };
  return walk(path.join(data, "instances"));
};
async function saved(word) {
  for (let i = 0; i < 40; i++) {
    if (onDisk().includes(word)) return true;
    await sleep(150);
  }
  return false;
}

const failures = [];
let checked = 0;
const ok = (label, cond, extra) => {
  checked++;
  if (!cond) failures.push(label + (extra ? ": " + extra : ""));
};

async function main() {
  const { token, phone, guest } = await seed();
  const browser = await playwright.chromium.launch();
  if (shots) fs.mkdirSync(shots, { recursive: true });
  const sizes = { wide: { viewport: { width: 1400, height: 900 } }, phone: { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true } };
  const open = async (size, tok, look, theme) => {
    const ctx = await browser.newContext(sizes[size]);
    await ctx.addCookies([{ name: "burrow_bubble", value: tok, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(size + ": page error " + e.message));
    await page.goto(base + "/app/?look=" + look + "&theme=" + theme);
    await page.waitForSelector("[data-act=tab]");
    await page.locator("[data-act=tab][data-tab=notes]:visible").first().click();
    await page.click("[data-act=ft-folder][data-path=Plans]");
    await page.click('[data-act=note][data-path="Plans/Launch.md"]');
    await page.waitForSelector("#ed .el");
    await page.waitForTimeout(500);
    return { ctx, page };
  };
  const state = (page) =>
    page.evaluate(() => {
      const bar = document.getElementById("ed-bar");
      const r = bar && !bar.hidden ? bar.getBoundingClientRect() : null;
      return { editable: document.getElementById("ed").isContentEditable, focused: document.activeElement === document.getElementById("ed"), bar: Boolean(r && r.height > 0), barTop: r ? r.top : -1, pencil: Boolean(document.querySelector("[data-ed=write]")), over: document.documentElement.scrollWidth > innerWidth };
    });

  // A wide window, with a mouse: the note opens with the cursor in it and the bar over it, and
  // typing with no click first lands in the file.
  {
    const { ctx, page } = await open("wide", token, "retro", "dark");
    const s = await state(page);
    ok("wide: the note opens ready to type in", s.editable && s.focused, JSON.stringify(s));
    ok("wide: the formatting bar shows before any click", s.bar && s.barTop < 200, JSON.stringify(s));
    await page.keyboard.type(" typed-wide");
    ok("wide: typing with no click first is saved", await saved("typed-wide"));
    await page.locator("#ed .el").first().click();
    await page.keyboard.press("End");
    await page.keyboard.type(" plan");
    ok("wide: typing where the pointer clicked is saved", (await saved("# Launch plan")) && onDisk().startsWith("# Launch plan\n"), onDisk());
    await page.click('[data-act=note][data-path="Ideas.md"]');
    await page.waitForTimeout(600);
    await page.click("[data-ed=task]");
    await page.keyboard.type("From the bar");
    await page.waitForTimeout(1500);
    ok("wide: the bar's Todo starts a todo in a note just opened", await page.evaluate(() => ED.lines.join("\n").includes("- [ ] ") && ED.lines.join("\n").includes("From the bar")));
    await ctx.close();
  }

  // A phone, with touch: the note opens to read with no keyboard, the pencil starts writing at
  // the end, and the bar comes up with it.
  {
    const { ctx, page } = await open("phone", phone, "retro", "dark");
    let s = await state(page);
    ok("phone: the note opens without the keyboard", s.editable && !s.focused && !s.bar, JSON.stringify(s));
    ok("phone: Edit Note is in the header", s.pencil);
    ok("phone: nothing is wider than the screen", !s.over);
    await page.tap("[data-ed=write]");
    await page.waitForTimeout(300);
    s = await state(page);
    ok("phone: Edit Note starts writing, with the bar", s.focused && s.bar, JSON.stringify(s));
    await page.keyboard.type(" typed-phone");
    ok("phone: typing after Edit Note is saved", await saved("typed-phone"));
    await ctx.close();
  }
  {
    const { ctx, page } = await open("phone", phone, "modern", "light");
    await page.locator("#ed .el").nth(2).tap();
    await page.waitForTimeout(300);
    const s = await state(page);
    ok("phone: a tap in the text starts writing", s.focused && s.bar, JSON.stringify(s));
    await page.keyboard.type(" tapped");
    ok("phone: typing after a tap is saved", await saved("tapped"));
    await ctx.close();
  }

  // A vault shared to read: the note says so and takes no typing.
  for (const size of ["wide", "phone"]) {
    const { ctx, page } = await open(size, guest, "modern", "dark");
    const s = await state(page);
    const chip = await page.locator("header.top .chip", { hasText: "To read" }).count();
    const before = onDisk();
    await page.locator("#ed .el").nth(2).click();
    await page.keyboard.type("nope");
    await page.waitForTimeout(1500);
    ok(size + ": a note shared to read says so and can't be typed in", !s.editable && !s.bar && !s.pencil && chip > 0 && onDisk() === before, JSON.stringify(s) + " chip " + chip);
    await ctx.close();
  }

  // The note's text and cursor put as a vector has them, and read back the same way.
  const marks = (s) => {
    const at = [];
    let out = "";
    for (const c of s) c === M ? at.push(out.length) : (out += c);
    return [out, at];
  };
  const set = async (page, text, a, b) => {
    await page.evaluate(([text, a, b]) => {
      ED.lines = text.split("\n");
      ED.slashHide = null;
      edPaint();
      ED.root.focus();
      const x = edAt(a), y = edAt(b);
      edSetSel(x.l, x.o, y.l, y.o);
      edActive();
    }, [text, a, b]);
    await page.waitForTimeout(40);
  };
  const get = (page) =>
    page.evaluate((M) => {
      const s = edGetSel(), t = ED.lines.join("\n");
      const a = edAbs(s.l1, s.o1), b = edAbs(s.l2, s.o2);
      return a === b ? t.slice(0, a) + M + t.slice(a) : t.slice(0, a) + M + t.slice(a, b) + M + t.slice(b);
    }, M);
  const rows = (page) => page.$$eval(".edpop.blocks [role=option] .bname", (els) => els.map((e) => e.textContent));
  // Arrow keys to the row with this name, then Enter.
  const choose = async (page, label) => {
    for (let i = 0; i < 14; i++) {
      if ((await page.$eval(".edpop.blocks [aria-selected=true] .bname", (e) => e.textContent)) === label) break;
      await page.keyboard.press("ArrowDown");
    }
    await page.keyboard.press("Enter");
    await page.waitForTimeout(40);
  };
  const d = new Date();
  const today = d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-" + String(d.getDate()).padStart(2, "0");
  const labels = Object.fromEntries(V.items.map((i) => [i[0], i[1]]));

  // A wide window: the slash menu, the shortcuts and the handle.
  {
    const { ctx, page } = await open("wide", token, "modern", "dark");
    await page.click('[data-act=note][data-path="Ideas.md"]');
    await page.waitForTimeout(600);

    // The menu: every block Rivet Notes lists, in its order, narrowed by what's typed, hidden by Esc.
    await set(page, "", 0, 0);
    await page.keyboard.type("/");
    ok("slash: the menu lists Rivet Notes' blocks in its order", JSON.stringify(await rows(page)) === JSON.stringify(V.items.map((i) => i[1])), JSON.stringify(await rows(page)));
    ok("slash: the menu says how to add and hide", (await page.locator(".edpop.blocks").textContent()).includes("Enter to add  ·  Esc to hide"));
    await page.keyboard.type("he");
    // The browser says the cursor moved a moment after a key, and the menu is drawn again then.
    // A row picked in between must stay picked, or Enter adds the first block instead.
    await page.keyboard.press("ArrowDown");
    const picked = () => page.$eval(".edpop.blocks [aria-selected=true] .bname", (e) => e.textContent);
    const second = await picked();
    await page.evaluate(() => document.dispatchEvent(new Event("selectionchange")));
    ok("slash: a picked row stays picked when the menu is drawn again", second === "Heading 2" && (await picked()) === second, second + ", then " + (await picked()));
    await page.keyboard.press("ArrowUp");
    ok("slash: typing narrows it", JSON.stringify(await rows(page)) === JSON.stringify(["Heading 1", "Heading 2", "Heading 3"]), JSON.stringify(await rows(page)));
    await page.keyboard.press("Escape");
    await page.keyboard.type("a");
    ok("slash: Esc hides it until the slash is gone", (await page.locator(".edpop").count()) === 0 && (await get(page)) === "/hea" + M, await get(page));
    await set(page, "", 0, 0);
    await page.keyboard.type("/quo");
    await page.locator(".edpop.blocks [role=option]").first().click();
    ok("slash: a click adds the block", (await get(page)) === "> " + M, await get(page));

    // Each vector, typed: the text before the slash is there, "/words" is typed, and the block chosen.
    for (const v of V.slash) {
      if (v.tag !== "task") continue;
      const [text, at] = marks(v.in);
      const slash = text.lastIndexOf("/", at[0] - 1);
      await set(page, text.slice(0, slash) + text.slice(at[0]), slash, slash);
      await page.keyboard.type(text.slice(slash, at[0]));
      await choose(page, labels[v.kind]);
      const want = v.out.replace(v.today, today);
      ok("slash: " + v.kind + " at " + JSON.stringify(v.in), (await get(page)) === want, JSON.stringify(await get(page)) + ", not " + JSON.stringify(want));
    }
    await set(page, "see ", 4, 4);
    await page.keyboard.type("/li");
    await choose(page, "Link to note");
    await page.waitForTimeout(150);
    ok("slash: Link to note goes on to the vault's notes", (await page.locator(".edpop:not(.blocks) [role=option]").count()) > 0);
    await page.keyboard.press("Escape");

    // Each formatting vector, by its shortcut.
    const keys = { bold: "Control+b", italic: "Control+i", strike: "Control+Shift+X", code: "Control+e", link: "Control+k", h0: "Control+0", h1: "Control+1", h2: "Control+2", h3: "Control+3", bullet: "Control+Shift+8", number: "Control+Shift+7", task: "Control+Shift+9", tick: "Control+Enter", quote: "Control+Shift+Q", codeblock: "Control+Shift+E" };
    for (const v of V.format) {
      const [text, at] = marks(v.in);
      await set(page, text, at[0], at[at.length - 1]);
      await page.keyboard.press(keys[v.cmd]);
      await page.waitForTimeout(30);
      ok("keys: " + v.cmd + " on " + JSON.stringify(v.in), (await get(page)) === v.out, JSON.stringify(await get(page)) + ", not " + JSON.stringify(v.out));
    }
    for (const [line, tag, want] of V.super) {
      if (tag !== "task") continue;
      await set(page, line, 0, 0);
      await page.keyboard.press("Control+Shift+T");
      await page.waitForTimeout(30);
      const got = await page.evaluate(() => ED.lines.join("\n"));
      ok("keys: a super todo from " + JSON.stringify(line), got === want, JSON.stringify(got) + ", not " + JSON.stringify(want));
    }

    // The handle: it shows beside the line under the pointer and drags the item with what's under it.
    await set(page, "# Head\n- a\n  - a1\n- b\ntext", 0, 0);
    const line = async (n) => page.locator("#ed .el").nth(n).boundingBox();
    const a = await line(1);
    await page.mouse.move(a.x + 40, a.y + a.height / 2);
    await page.waitForTimeout(60);
    const grip = await page.locator("#ed-grip").boundingBox();
    ok("handle: it shows in the margin beside the line under the pointer", grip && Math.abs(grip.y + grip.height / 2 - (a.y + a.height / 2)) < 8 && grip.x + grip.width <= a.x + 1, JSON.stringify([grip, a]));
    if (grip) {
      const last = await line(4);
      await page.mouse.move(grip.x + grip.width / 2, grip.y + grip.height / 2);
      await page.mouse.down();
      await page.mouse.move(grip.x + grip.width / 2, last.y - 30, { steps: 4 });
      await page.mouse.move(grip.x + grip.width / 2, last.y + last.height - 3, { steps: 4 });
      ok("handle: a line shows where the block would go, and the block dims", (await page.locator("#ed-drop:visible").count()) === 1 && (await page.locator("#ed .el.moving").count()) === 2);
      if (shots) await page.screenshot({ path: path.join(shots, "wide-modern-dark-dragging.png") });
      await page.mouse.up();
      await page.waitForTimeout(60);
      const got = await page.evaluate(() => ED.lines.join("\n"));
      ok("handle: the item moves with what's under it", got === "# Head\n- b\ntext\n- a\n  - a1", JSON.stringify(got));
      ok("handle: the move is saved", await (async () => { for (let i = 0; i < 40; i++) { if (fs.readFileSync(findFile("Ideas.md"), "utf8") === "# Head\n- b\ntext\n- a\n  - a1") return true; await sleep(150); } return false; })());
      await page.keyboard.press("Control+z");
      ok("handle: Undo puts it back", (await page.evaluate(() => ED.lines.join("\n"))) === "# Head\n- a\n  - a1\n- b\ntext");
    }
    await ctx.close();
  }

  // A phone: the menu sits over the bar, and the bar adds blocks and moves them.
  {
    const { ctx, page } = await open("phone", phone, "modern", "dark");
    await page.tap("[data-ed=write]");
    await set(page, "- a\n  - a1\n- b", 14, 14);
    const over = async () =>
      page.evaluate(() => {
        const p = document.querySelector(".edpop.blocks"), b = document.getElementById("ed-bar");
        return Boolean(p && b && !b.hidden && p.getBoundingClientRect().bottom <= b.getBoundingClientRect().top + 1 && p.getBoundingClientRect().top >= 0 && document.documentElement.scrollWidth <= innerWidth);
      });
    await page.keyboard.type("\n/");
    await page.waitForTimeout(80);
    ok("phone: the slash menu opens over the bar", await over());
    await page.locator(".edpop.blocks [role=option]", { hasText: "Heading 2" }).tap();
    ok("phone: a tap adds the block, on a line of its own after the list's mark", (await get(page)) === "- a\n  - a1\n- b\n- \n## " + M, await get(page));
    await set(page, "- a\n  - a1\n- b", 14, 14);
    await page.tap("[data-ed=blocks]");
    await page.waitForTimeout(80);
    ok("phone: Add Block opens the menu over the bar", (await over()) && (await rows(page)).length === V.items.length);
    await page.locator(".edpop.blocks [role=option]", { hasText: "Super todo" }).tap();
    ok("phone: Add Block puts the block on a new line", (await get(page)) === "- a\n  - a1\n- b\n- [ ] " + M + " #task", await get(page));
    await set(page, "- a\n  - a1\n- b", 14, 14);
    await page.tap("[data-ed=up]");
    ok("phone: Move Up takes the item past the one above and what's under it", (await get(page)) === "- b" + M + "\n- a\n  - a1", await get(page));
    await page.tap("[data-ed=down]");
    ok("phone: Move Down puts it back", (await get(page)) === "- a\n  - a1\n- b" + M, await get(page));
    await set(page, "- a\n- b", 7, 7);
    await page.locator("[data-ed=indent]").tap();
    ok("phone: Indent puts an item under the one above", (await page.evaluate(() => ED.lines.join("\n"))) === "- a\n\t- b");
    await page.locator("[data-ed=outdent]").tap();
    ok("phone: Outdent brings it back", (await page.evaluate(() => ED.lines.join("\n"))) === "- a\n- b");
    await ctx.close();
  }

  if (shots) {
    for (const look of ["modern", "retro"]) for (const theme of ["light", "dark"]) {
      const sample = "# Launch\n\nThe site goes live soon.\n\n- [ ] Book the venue\n  - Ask about parking\n- [x] Pick a date\n\n";
      const w = await open("wide", token, look, theme);
      await set(w.page, sample, sample.length, sample.length);
      await w.page.keyboard.type("/");
      await w.page.waitForTimeout(150);
      const b = await w.page.locator("#ed .el").nth(4).boundingBox();
      await w.page.mouse.move(b.x + 60, b.y + b.height / 2);
      await w.page.screenshot({ path: path.join(shots, "wide-" + look + "-" + theme + "-slash.png") });
      await w.ctx.close();
      const p = await open("phone", phone, look, theme);
      await p.page.tap("[data-ed=write]");
      await set(p.page, sample, sample.length, sample.length);
      await p.page.keyboard.type("/to");
      await p.page.waitForTimeout(150);
      await p.page.screenshot({ path: path.join(shots, "phone-" + look + "-" + theme + "-slash.png") });
      await set(p.page, sample, sample.length, sample.length);
      await p.page.tap("[data-ed=blocks]");
      await p.page.waitForTimeout(150);
      await p.page.screenshot({ path: path.join(shots, "phone-" + look + "-" + theme + "-add-block.png") });
      await p.ctx.close();
    }
    for (const size of ["wide", "phone"]) for (const look of ["modern", "retro"]) for (const theme of ["light", "dark"]) {
      const { ctx, page } = await open(size, size === "wide" ? token : phone, look, theme);
      await page.screenshot({ path: path.join(shots, size + "-" + look + "-" + theme + "-opened.png") });
      if (size === "phone") {
        await page.tap("[data-ed=write]");
        await page.waitForTimeout(300);
        await page.screenshot({ path: path.join(shots, size + "-" + look + "-" + theme + "-writing.png") });
      }
      await ctx.close();
    }
  }
  // A narrow screen, 360 and 390 px across: the formatting bar stays inside it. With a mouse the
  // bar heads the note and wraps onto a second row; with touch it sits over the keyboard and
  // scrolls along itself. Either way the page never scrolls sideways.
  for (const width of [360, 390]) for (const touch of [false, true]) {
    const ctx = await browser.newContext(touch ? { viewport: { width, height: 800 }, hasTouch: true, isMobile: true } : { viewport: { width, height: 800 } });
    await ctx.addCookies([{ name: "burrow_bubble", value: touch ? phone : token, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(width + ": page error " + e.message));
    await page.goto(base + "/app/?look=modern&theme=light");
    await page.waitForSelector("[data-act=tab]");
    await page.locator("[data-act=tab][data-tab=notes]:visible").first().click();
    await page.click("[data-act=ft-folder][data-path=Plans]");
    await page.click('[data-act=note][data-path="Plans/Launch.md"]');
    await page.waitForSelector("#ed .el");
    if (touch) await page.tap("[data-ed=write]");
    await page.waitForTimeout(300);
    const tag = width + " px with " + (touch ? "touch" : "a mouse") + ": ";
    const fits = () =>
      page.evaluate(() => {
        const bar = document.getElementById("ed-bar").getBoundingClientRect();
        const buttons = [...document.querySelectorAll("#ed-bar button")].map((b) => b.getBoundingClientRect());
        return { page: document.documentElement.scrollWidth, screen: innerWidth, bar: [bar.left, bar.right], out: buttons.filter((b) => b.left < -0.5 || b.right > innerWidth + 0.5).length, n: buttons.length, last: buttons[buttons.length - 1].right, x: scrollX };
      });
    let f = await fits();
    ok(tag + "the page is no wider than the screen with the bar showing", f.page <= f.screen && f.bar[0] >= 0 && f.bar[1] <= f.screen + 0.5, JSON.stringify(f));
    if (!touch) ok(tag + "every button of the bar is on the screen", f.n === 12 && f.out === 0, JSON.stringify(f));
    else {
      // The buttons past the edge are reached by scrolling the bar, which moves nothing else.
      await page.evaluate(() => (document.getElementById("ed-bar").scrollLeft = 10000));
      f = await fits();
      ok(tag + "the bar scrolls along itself to its last button, and the page stays put", f.last <= f.screen + 0.5 && f.page <= f.screen && f.x === 0, JSON.stringify(f));
    }
    await ctx.close();
  }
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
console.log("All " + checked + " checks passed: a note opened from the tree takes typing and saves it, and its commands write what Rivet Notes writes.");
