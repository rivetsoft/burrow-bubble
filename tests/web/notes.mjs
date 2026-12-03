// The web app's note editor is somewhere a person lands and can type: a note opened from the
// folder tree takes typing and saves it to the vault's file. Starts a scratch server from the built
// binary, makes a vault with a note in a folder, shares it to read with a guest, and checks a wide
// window with a mouse and a phone with touch.
//
//   cargo build -p rivet-cloud
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/rivet-cloud/tests/web/notes.mjs [target/debug/rivet-cloud]
//
// RIVET_CLOUD_NOTES_SHOTS=FOLDER also saves pictures there, in both looks, light and dark.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/rivet-cloud");
const shots = process.env.RIVET_CLOUD_NOTES_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "rivet-cloud-notes-"));
const port = 47000 + Math.floor(Math.random() * 900);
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
    await ctx.addCookies([{ name: "rivet_cloud", value: tok, url: base }]);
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

  if (shots) {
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
console.log("All " + checked + " checks passed: a note opened from the tree takes typing and saves it.");
