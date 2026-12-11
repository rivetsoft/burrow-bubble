// The web app's conflict copies: a note changed on two devices shows as two versions in the tree,
// the note says so with Resolve, and Resolve settles the ones that need no choice at once or opens
// the view comparing the two, where a version, both, or chosen parts are kept, with Undo. Starts a
// scratch server from the built binary, makes a vault with three conflicts (the same text, the note
// with everything in the copy, and two texts that differ in three places), and checks a wide window
// and a phone.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/conflicts.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_CONFLICT_SHOTS=FOLDER also saves pictures there: the tree, the banner and the
// compare view, wide (1280x800) and on a phone (390x844), light and dark, in both looks.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_CONFLICT_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-conflicts-"));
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

const Q1 = "# Q1 goals\n\n- Ship sync for Notes\n- Write the guide for vaults\n- Plan the spring release\n\n## Next\nReview on Friday with the team.\n";
const Q1_PIXEL = "# Q1 goals\n\n- Ship sync for Notes and Calendar\n- Write the guide for vaults\n- Plan the spring release\n- Try the new compare view\n\n## Next\nReview on Thursday with the team.\n";
const NOTES = {
  "Ideas.md": "# Ideas\n\nA calendar view for todos.\nPictures in the start page.\n",
  "Meeting notes.md": "# Meeting notes\n\n- Agree on the release date\n- Ask about the venue\n",
  "Reading list.md": "# Reading list\n\n- The Design of Everyday Things\n- A Pattern Language\n- Thinking in Systems\n",
  "Plans/Launch.md": "# Launch\n\nThe site goes live soon.\n\n- [ ] Book the venue\n- [x] Pick a date\n",
  "Plans/Q1 goals.md": Q1,
  "Recipes/Pancakes.md": "# Pancakes\n\n- 2 eggs\n- 1 cup of flour\n- 1 cup of milk\n",
};
// What another device, Pixel, kept beside each note.
const COPIES = {
  "Meeting notes (conflict, Pixel, 2026-12-02).md": "# Meeting notes\r\n\r\n- Agree on the release date \r\n- Ask about the venue\r\n",
  "Reading list (conflict, Pixel, 2026-12-02).md": "# Reading list\n\n- The Design of Everyday Things\n- Thinking in Systems\n",
  "Plans/Q1 goals (conflict, Pixel, 2026-12-01).md": Q1_PIXEL,
};
const fileUrl = (p) => "/api/v1/notes/Work/file?path=" + encodeURIComponent(p) + "&base=0";

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  await call("POST", "/api/v1/notes", token, { name: "Work" });
  for (const [p, t] of Object.entries(NOTES)) await call("PUT", fileUrl(p), token, t, "text/plain");
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });
  const pairing = await call("POST", "/api/v1/pairings", token, { kind: "phone" });
  const phone = (await call("POST", "/api/v1/pair", null, { code: pairing.code, device: "Pixel" })).token;
  for (const [p, t] of Object.entries(COPIES)) await call("PUT", fileUrl(p), phone, t, "text/plain");
  return { token, phone };
}

// A file in the vault, or null when it isn't there (the trash aside).
const onDisk = (rel) => {
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) {
        const hit = walk(p);
        if (hit) return hit;
      } else if (p.endsWith(path.sep + "notes" + path.sep + "Work" + path.sep + rel)) return p;
    }
    return null;
  };
  const p = walk(path.join(data, "instances"));
  return p ? fs.readFileSync(p, "utf8") : null;
};

const failures = [];
let checked = 0;
const ok = (label, cond, extra) => {
  checked++;
  if (!cond) failures.push(label + (extra ? ": " + extra : ""));
};

async function main() {
  const { token, phone } = await seed();
  const browser = await playwright.chromium.launch();
  if (shots) fs.mkdirSync(shots, { recursive: true });
  const sizes = { wide: { viewport: { width: 1280, height: 800 } }, phone: { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true } };
  const open = async (size, look, theme, tok = token) => {
    const ctx = await browser.newContext(sizes[size]);
    await ctx.addCookies([{ name: "burrow_bubble", value: tok, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(size + ": page error " + e.message));
    await page.goto(base + "/app/?look=" + look + "&theme=" + theme);
    await page.waitForSelector("[data-act=tab]");
    await page.locator("[data-act=tab][data-tab=notes]:visible").first().click();
    await page.waitForSelector(".cf-line");
    return { ctx, page };
  };
  const over = (page) => page.evaluate(() => document.documentElement.scrollWidth > innerWidth || [...document.querySelectorAll(".cf-acts .btn, .cf-head, .cf-side, .cf-line, .cf-banner")].some((e) => e.getBoundingClientRect().right > innerWidth + 0.5));
  // The message at the bottom, once it says this.
  const toastText = async (page, want) => {
    for (let i = 0; i < 40 && want && !(await page.locator("#toast").textContent()).includes(want); i++) await sleep(100);
    return page.locator("#toast").textContent();
  };
  const openQ1 = async (page, size) => {
    if (size === "phone") await page.click("[data-act=ft-folder][data-path=Plans]");
    else if (!(await page.locator('[data-act=note][data-path="Plans/Q1 goals.md"]').count())) await page.click("[data-act=ft-folder][data-path=Plans]");
    await page.click('[data-act=note][data-path="Plans/Q1 goals.md"]');
    await page.waitForSelector(".cf-banner");
  };

  // The tree, the banner and the compare view, in every size, look and theme.
  for (const size of ["wide", "phone"]) for (const look of ["modern", "retro"]) for (const theme of ["light", "dark"]) {
    const { ctx, page } = await open(size, look, theme, size === "wide" ? token : phone);
    const name = (what) => path.join(shots, what + "-" + size + "-" + look + "-" + theme + ".png");
    ok(size + " " + look + " " + theme + ": the line over the tree counts the conflicts", (await page.locator(".cf-line").textContent()).includes("3 conflicts to resolve"));
    ok(size + ": a note with a copy, and the copy, are marked", (await page.locator(".cf-chip", { hasText: "2 versions" }).count()) >= 2 && (await page.locator(".cf-chip", { hasText: "Copy" }).count()) >= 2);
    ok(size + ": the folder with a conflict in it is marked", (await page.locator('[data-path="Plans"] .cf-dot').count()) === 1);
    if (size === "wide") await page.click("[data-act=ft-folder][data-path=Plans]");
    ok(size + " " + look + " " + theme + ": the tree fits the screen", !(await over(page)));
    if (shots) await page.screenshot({ path: name("tree") });
    await openQ1(page, size);
    ok(size + ": the note says what happened", (await page.locator(".cf-banner").textContent()).includes("This note was changed on two devices, and both versions were kept."));
    ok(size + " " + look + " " + theme + ": the banner fits the screen", !(await over(page)));
    if (shots) await page.screenshot({ path: name("banner") });
    await page.click(".cf-banner [data-act=cf-resolve]");
    await page.waitForSelector(".cf-diff");
    ok(size + ": three parts that differ to choose from", (await page.locator(".cf-diff").count()) === 3);
    const heads = [await page.locator(".cf-head.a b").textContent(), await page.locator(".cf-head.b b").textContent()];
    ok(size + ": each side is headed by its device, this one by This device", JSON.stringify(heads) === JSON.stringify(size === "wide" ? ["This device", "Pixel"] : ["Laptop", "This device"]), JSON.stringify(heads));
    ok(size + ": Keep Chosen Parts waits for a choice in every part", (await page.locator("[data-keep=parts]").isDisabled()) && (await page.locator(".cf-status").textContent()) === "3 of 3 parts that differ still need a choice.");
    await page.click('[data-k="0"][data-side=b]');
    await page.click('[data-k="1"][data-side=a]');
    await page.click('[data-k="1"][data-side=b]');
    ok(size + " " + look + " " + theme + ": the compare view fits the screen", !(await over(page)));
    if (size === "wide") {
      const [a, b] = await Promise.all([page.locator('[data-k="0"][data-side=a]').boundingBox(), page.locator('[data-k="0"][data-side=b]').boundingBox()]);
      ok("wide: the two sides are side by side", Math.abs(a.y - b.y) < 2 && b.x > a.x + a.width - 1, JSON.stringify([a, b]));
    } else {
      const [a, b] = await Promise.all([page.locator('[data-k="0"][data-side=a]').boundingBox(), page.locator('[data-k="0"][data-side=b]').boundingBox()]);
      ok("phone: the two sides are stacked", b.y >= a.y + a.height - 1 && Math.abs(a.x - b.x) < 2, JSON.stringify([a, b]));
    }
    if (shots) await page.screenshot({ path: name("compare") });
    await ctx.close();
  }

  // Resolving on a phone: Resolve All settles the two that need no choice, with Undo.
  {
    const { ctx, page } = await open("phone", "modern", "dark", phone);
    await page.click("[data-act=cf-all]");
    await page.waitForFunction(() => document.querySelector(".cf-line") && document.querySelector(".cf-line").textContent.includes("1 conflict "));
    ok("Resolve All says what happened", (await toastText(page, "Resolved 2 conflicts where nothing would be lost. 1 needs your choice.")).includes("Resolved 2 conflicts where nothing would be lost. 1 needs your choice."), await toastText(page));
    ok("Resolve All removes the copies that needed no choice", onDisk("Meeting notes (conflict, Pixel, 2026-12-02).md") === null && onDisk("Reading list (conflict, Pixel, 2026-12-02).md") === null && onDisk("Meeting notes.md") === NOTES["Meeting notes.md"]);
    await page.click("#toast .toast-act");
    await page.waitForFunction(() => document.querySelector(".cf-line") && document.querySelector(".cf-line").textContent.includes("3 conflicts"));
    ok("Undo puts them back", onDisk("Reading list (conflict, Pixel, 2026-12-02).md") === COPIES["Reading list (conflict, Pixel, 2026-12-02).md"]);

    // The banner's Resolve on one that needs no choice settles it in one line.
    await page.click('[data-act=note][data-path="Reading list.md"]');
    await page.waitForSelector(".cf-banner");
    await page.click(".cf-banner [data-act=cf-resolve]");
    await page.waitForFunction(() => !document.querySelector(".cf-banner"));
    ok("an obvious one says why nothing was lost", (await toastText(page, "The note already had everything in the copy, so the copy is in the server's trash for 30 days.")).includes("The note already had everything in the copy, so the copy is in the server's trash for 30 days."), await toastText(page));
    await page.click("[data-act=note-back]");

    // Chosen parts, from the compare view.
    await openQ1(page, "phone");
    await page.click(".cf-banner [data-act=cf-resolve]");
    await page.waitForSelector(".cf-diff");
    await page.click('[data-k="0"][data-side=b]');
    await page.click('[data-k="1"][data-side=a]');
    await page.click('[data-k="1"][data-side=b]');
    await page.click('[data-k="2"][data-side=a]');
    ok("Keep Chosen Parts is there once every part has a choice", await page.locator("[data-keep=parts]").isEnabled());
    await page.click("[data-keep=parts]");
    await page.waitForSelector(".cf-diff", { state: "detached" });
    const want = "# Q1 goals\n\n- Ship sync for Notes and Calendar\n- Write the guide for vaults\n- Plan the spring release\n- Try the new compare view\n\n## Next\nReview on Friday with the team.\n";
    ok("the note has the chosen parts", onDisk("Plans/Q1 goals.md") === want, JSON.stringify(onDisk("Plans/Q1 goals.md")));
    ok("the copy is gone, and the message says where", onDisk("Plans/Q1 goals (conflict, Pixel, 2026-12-01).md") === null && (await toastText(page, "Kept the parts you chose. Both earlier versions are in the server's trash for 30 days.")).includes("Kept the parts you chose. Both earlier versions are in the server's trash for 30 days."), await toastText(page));
    ok("the count went down", (await page.locator(".cf-banner").count()) === 0);
    await page.click("#toast .toast-act");
    // Undo puts back two files, one after the other, so wait for both.
    const undone = () => onDisk("Plans/Q1 goals.md") === Q1 && onDisk("Plans/Q1 goals (conflict, Pixel, 2026-12-01).md") === Q1_PIXEL;
    for (let i = 0; i < 100 && !undone(); i++) await sleep(100);
    ok("Undo puts the note and its copy back", undone(), JSON.stringify([onDisk("Plans/Q1 goals.md"), onDisk("Plans/Q1 goals (conflict, Pixel, 2026-12-01).md")]));
    await ctx.close();
  }

  // Keep Both, and Keep This One on the copy's side, in a wide window.
  {
    const { ctx, page } = await open("wide", "modern", "light");
    await openQ1(page, "wide");
    await page.click(".cf-banner [data-act=cf-resolve]");
    await page.waitForSelector(".cf-diff");
    await page.click("[data-keep=both]");
    await page.waitForSelector(".cf-diff", { state: "detached" });
    ok("Keep Both makes the copy an ordinary note", onDisk("Plans/Q1 goals (copy from Pixel).md") === Q1_PIXEL && onDisk("Plans/Q1 goals.md") === Q1 && (await toastText(page, "Kept both. The other version is now the note Q1 goals (copy from Pixel).")).includes("Kept both. The other version is now the note Q1 goals (copy from Pixel)."), await toastText(page));
    await page.click("#toast .toast-act");
    await page.waitForSelector(".cf-banner");
    await page.click(".cf-banner [data-act=cf-resolve]");
    await page.waitForSelector(".cf-diff");
    await page.click(".cf-head.b [data-keep=copy]");
    await page.waitForSelector(".cf-diff", { state: "detached" });
    ok("Keep This One on the copy's side gives the note the copy's text", onDisk("Plans/Q1 goals.md") === Q1_PIXEL && (await toastText(page, "Kept Pixel's version. The other is in the server's trash for 30 days.")).includes("Kept Pixel's version. The other is in the server's trash for 30 days."), (await toastText(page)) + " " + JSON.stringify(onDisk("Plans/Q1 goals.md")));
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
console.log("All " + checked + " checks passed: conflict copies are marked, compared and resolved, with Undo.");
