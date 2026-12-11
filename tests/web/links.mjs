// Sharing a note by link, from a browser: Share Note in a note's header opens the panel, which
// turns the link on, sets when it expires, makes a new link and turns it off, and the notes list
// marks the note Shared while it is. The page the link opens shows the note to anyone, with nothing
// else of the owner's, and stops when the link is turned off or made again. A browser paired as a
// phone, and a guest, see no Share Note. Starts a scratch server from the built binary.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/links.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_LINKS_SHOTS=FOLDER also saves pictures there: the panel wide (and at 127.0.0.1) and on a phone, and the
// page wide and on a phone, light and dark.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_LINKS_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-links-"));
const port = await freePort();
const base = "http://127.0.0.1:" + port;
// The browser reaches the server by a name, as people do: at 127.0.0.1 only this computer could
// open a link, so the panel turns sharing off there.
const web = "http://notes.test:" + port;
const here = (u) => u.replace(web, base);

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

const TRIP = "---\ntitle: Trip to Lisbon\ntags: [travel]\n---\n# Trip to Lisbon\n\nFlights are booked for the **14th**, back on the 21st. The hotel is near *Alfama*, a short walk from the [cathedral](https://example.org/se).\n\n## To do\n\n- [x] Book flights\n- [x] Find a hotel near Alfama\n- [ ] Renew the travel card\n- [ ] Pick up euros\n\n## Packing\n\nSee [[Packing list]] for the full list, and [[Budget]] for costs.\n\n> Trams fill up by 10, so start early.\n\n![Alfama at dusk](../Attachments/alfama.png)\n\n| Day | Plan |\n| --- | --- |\n| Sat | Belém and the river |\n| Sun | Sintra |\n";

// A small picture: a sky over hills, made here so the test needs no file.
function picture() {
  const zlib = require("node:zlib");
  const w = 480, h = 210;
  const rows = [];
  for (let y = 0; y < h; y++) {
    const row = [0];
    for (let x = 0; x < w; x++) {
      const t = y / h;
      const hill = y > h * 0.62 - 20 * Math.abs(((x / w) * 6) % 2 - 1);
      row.push(...(hill ? [70 - 30 * t, 50 - 20 * t, 80] : [240 - 90 * t, 150 - 60 * t, 110 + 40 * t]).map(Math.round));
    }
    rows.push(Buffer.from(row));
  }
  const crc = (b) => {
    let c = ~0;
    for (const x of b) {
      c ^= x;
      for (let k = 0; k < 8; k++) c = (c >>> 1) ^ (0xedb88320 & -(c & 1));
    }
    return ~c >>> 0;
  };
  const chunk = (t, d) => {
    const len = Buffer.alloc(4), sum = Buffer.alloc(4);
    len.writeUInt32BE(d.length);
    sum.writeUInt32BE(crc(Buffer.concat([Buffer.from(t), d])));
    return Buffer.concat([len, Buffer.from(t), d, sum]);
  };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w, 0);
  head.writeUInt32BE(h, 4);
  head.set([8, 2, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]), chunk("IHDR", head), chunk("IDAT", zlib.deflateSync(Buffer.concat(rows))), chunk("IEND", Buffer.alloc(0))]);
}

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  await call("POST", "/api/v1/notes", token, { name: "Notes" });
  const put = (p, body, type = "text/plain") => call("PUT", "/api/v1/notes/Notes/file?path=" + encodeURIComponent(p) + "&base=0", token, body, type);
  await put("Projects/Trip to Lisbon.md", TRIP);
  await put("Packing list.md", "# Packing list\n\n- Charger\n- Walking shoes\n- Sunscreen\n");
  await put("Budget.md", "# Budget\n\nPrivate numbers.\n");
  await put("Welcome.md", "# Welcome\n\nNotes from every device.\n");
  await put("Reading list.md", "# Reading list\n\n- A Pattern Language\n");
  await put("Attachments/alfama.png", picture(), "application/octet-stream");
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });
  // The packing list is shared already, so the trip's link to it opens its page.
  await call("POST", "/api/v1/note-links", token, { vault: "Notes", path: "Packing list.md" });
  const pairing = await call("POST", "/api/v1/pairings", token, { kind: "phone" });
  const phone = (await call("POST", "/api/v1/pair", null, { code: pairing.code, device: "Pixel" })).token;
  const invite = await call("POST", "/api/v1/shares", token, { kind: "vault", thing: "Notes", access: "edit", name: "Lee" });
  const guest = (await call("POST", "/api/v1/join", null, { code: invite.code, name: "Lee", device: "Desk" })).token;
  return { token, phone, guest };
}

const failures = [];
let checked = 0;
const ok = (label, cond, extra) => {
  checked++;
  if (!cond) failures.push(label + (extra ? ": " + extra : ""));
};

async function main() {
  const { token, phone, guest } = await seed();
  const browser = await playwright.chromium.launch({ args: ["--host-resolver-rules=MAP notes.test 127.0.0.1"] });
  if (shots) fs.mkdirSync(shots, { recursive: true });
  const sizes = { wide: { viewport: { width: 1400, height: 900 } }, phone: { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, deviceScaleFactor: 2 } };
  const open = async (size, tok, theme = "dark", at = web) => {
    const ctx = await browser.newContext(sizes[size]);
    await ctx.addCookies([{ name: "burrow_bubble", value: tok, url: at }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(size + ": page error " + e.message));
    await page.goto(at + "/app/?theme=" + theme);
    await page.waitForSelector("[data-act=tab]");
    await page.locator("[data-act=tab][data-tab=notes]:visible").first().click();
    await page.click("[data-act=ft-folder][data-path=Projects]");
    await page.click('[data-act=note][data-path="Projects/Trip to Lisbon.md"]');
    await page.waitForSelector("#ed .el");
    await page.waitForTimeout(300);
    return { ctx, page };
  };

  // The owner's computer, wide: Share Note, on, expiry, a new link, the marker, off.
  {
    const { ctx, page } = await open("wide", token);
    const share = page.locator("[data-act=note-share]");
    ok("wide: Share Note is in the note's header", (await share.count()) === 1);
    await share.click();
    await page.waitForSelector(".lk-panel [data-lk=toggle]");
    ok("wide: the panel opens off", (await page.getAttribute(".lk-panel [data-lk=toggle]", "aria-checked")) === "false");
    await page.click(".lk-panel [data-lk=toggle]");
    await page.waitForSelector("#lk-url");
    const first = await page.inputValue("#lk-url");
    ok("wide: the link is the server's page", first.startsWith(web + "/s/") && first.length === web.length + 3 + 64, first);
    await page.selectOption("#lk-days", "7");
    await page.waitForFunction(() => document.getElementById("lk-days").selectedOptions[0].textContent !== "Never");
    const listed = await call("GET", "/api/v1/note-links", token);
    const trip = listed.links.find((l) => l.path === "Projects/Trip to Lisbon.md");
    ok("wide: the expiry reached the server", trip && trip.expires > Date.now() / 1000 + 6 * 86400, JSON.stringify(trip));
    ok("wide: the panel is labels and one line", (await page.locator(".lk-panel .banner, .lk-panel .hint").count()) === 0 && (await page.locator(".lk-panel .sub").innerText()) === "Anyone with the link can read it");
    const covered = await page.evaluate(() => {
      app.inert = false;
      const r = document.querySelector(".lk-panel").getBoundingClientRect();
      const hit = document.elementFromPoint(r.left + 40, r.top + 70);
      app.inert = true;
      return !document.querySelector(".lk-panel").contains(hit) && hit.outerHTML.slice(0, 80);
    });
    ok("wide: nothing of the note lies over the panel", !covered, covered);
    if (shots) await page.screenshot({ path: path.join(shots, "panel-wide-dark.png") });
    await page.click(".lk-panel [data-lk=regenerate]");
    await page.waitForFunction((old) => document.getElementById("lk-url") && document.getElementById("lk-url").value !== old, first);
    const second = await page.inputValue("#lk-url");
    ok("wide: New Link stops the old one", (await fetch(here(first))).status === 404 && (await fetch(here(second))).status === 200);
    await page.keyboard.press("Escape");
    ok("wide: Esc closes the panel", (await page.locator(".lk-panel").count()) === 0);
    const chip = page.locator('[data-act=note][data-path="Projects/Trip to Lisbon.md"] .nshared');
    ok("wide: the notes list marks it Shared", (await chip.count()) === 1);
    if (shots) await page.screenshot({ path: path.join(shots, "list-wide-dark.png") });

    // The page: the note, its picture, its shared link, and nothing of Sam's.
    const pub = await browser.newContext(sizes.wide);
    const view = await pub.newPage();
    const res = await view.goto(second + "?theme=light");
    ok("page: opens without signing in", res.status() === 200);
    ok("page: says noindex", (res.headers()["x-robots-tag"] || "").includes("noindex"));
    const text = await view.locator("body").innerText();
    ok("page: shows the note", text.includes("Trip to Lisbon") && text.includes("Renew the travel card"));
    ok("page: nothing of the owner's", !text.includes("Sam") && !text.includes("Laptop") && !text.includes("Notes"), text);
    ok("page: the footer", text.includes("Shared from Burrow Bubble"));
    ok("page: a note not shared is plain text", (await view.locator("a:has-text('Budget')").count()) === 0 && text.includes("Budget"));
    ok("page: a shared note is a link", (await view.locator("a:has-text('Packing list')").count()) === 1);
    ok("page: its picture shows", await view.locator("img").evaluate((i) => i.complete && i.naturalWidth > 0));
    await view.click("a:has-text('Packing list')");
    ok("page: the link opens the other note's page", (await view.locator("h1").innerText()) === "Packing list");
    if (shots) {
      for (const [size, theme] of [["wide", "light"], ["wide", "dark"], ["phone", "light"], ["phone", "dark"]]) {
        const c = await browser.newContext(sizes[size]);
        const p = await c.newPage();
        await p.goto(second + "?theme=" + theme);
        await p.waitForLoadState("networkidle");
        await p.screenshot({ path: path.join(shots, "page-" + size + "-" + theme + ".png"), fullPage: size === "phone" });
        const over = await p.evaluate(() => document.documentElement.scrollWidth > innerWidth);
        ok("page " + size + ": fits the width", !over);
        await c.close();
      }
    }
    await pub.close();

    await share.click();
    await page.waitForSelector("#lk-url");
    await page.click(".lk-panel [data-lk=toggle]");
    await page.waitForSelector(".lk-panel [data-lk=toggle][aria-checked=false]");
    ok("wide: off stops the link", (await fetch(here(second))).status === 404);
    await page.keyboard.press("Escape");
    ok("wide: the marker goes", (await chip.count()) === 0);
    await ctx.close();
  }

  // At 127.0.0.1 only this computer could open a link, so the switch is off and says why.
  {
    const { ctx, page } = await open("wide", token, "dark", base);
    await page.click("[data-act=note-share]");
    await page.waitForSelector(".lk-panel [data-lk=toggle]");
    ok("loopback: the switch can't be turned on", await page.isDisabled(".lk-panel [data-lk=toggle]"));
    ok("loopback: its row says why", (await page.getAttribute(".lk-panel .setrow", "title")) === "Only this computer can open this server's address");
    if (shots) await page.screenshot({ path: path.join(shots, "panel-wide-loopback.png") });
    await ctx.close();
  }

  // The owner's computer at a phone's width: the panel is a sheet.
  {
    const ctx = await browser.newContext(sizes.phone);
    await ctx.addCookies([{ name: "burrow_bubble", value: token, url: web }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push("phone: page error " + e.message));
    await page.goto(web + "/app/?theme=light");
    await page.waitForSelector("[data-act=tab]");
    await page.locator("[data-act=tab][data-tab=notes]:visible").first().click();
    await page.click("[data-act=ft-folder][data-path=Projects]");
    await page.click('[data-act=note][data-path="Projects/Trip to Lisbon.md"]');
    await page.waitForSelector("[data-act=note-share]");
    await page.click("[data-act=note-share]");
    await page.click(".lk-panel [data-lk=toggle]");
    await page.waitForSelector("#lk-url");
    const fits = await page.evaluate(() => {
      const r = document.querySelector(".lk-panel").getBoundingClientRect();
      return r.left >= 0 && r.right <= innerWidth + 0.5 && document.querySelector("#lk-url").getBoundingClientRect().width > 120;
    });
    ok("phone: the sheet fits the screen", fits);
    // A tip the app shows once on a phone stays out of the picture.
    if (shots) await page.evaluate(() => (document.getElementById("toast").hidden = true));
    if (shots) await page.screenshot({ path: path.join(shots, "panel-phone-light.png") });
    await page.click(".lk-panel [data-lk=toggle]");
    await page.waitForSelector(".lk-panel [data-lk=toggle][aria-checked=false]");
    await ctx.close();
  }

  // A browser paired as a phone, and a guest the vault is shared with: no Share Note.
  for (const [who, tok] of [["phone device", phone], ["guest", guest]]) {
    const ctx = await browser.newContext(sizes.wide);
    await ctx.addCookies([{ name: "burrow_bubble", value: tok, url: web }]);
    const page = await ctx.newPage();
    await page.goto(web + "/app/");
    await page.waitForSelector("[data-act=tab]");
    await page.locator("[data-act=tab][data-tab=notes]:visible").first().click();
    await page.click("[data-act=ft-folder][data-path=Projects]");
    await page.click('[data-act=note][data-path="Projects/Trip to Lisbon.md"]');
    await page.waitForSelector("#ed .el");
    ok(who + ": no Share Note", (await page.locator("[data-act=note-share]").count()) === 0);
    await ctx.close();
  }
  await browser.close();
}

try {
  await main();
} catch (e) {
  failures.push(String((e && e.stack) || e));
}
stop();
if (failures.length) {
  console.error("Sharing notes by link: " + failures.length + " of " + checked + " checks failed:\n- " + failures.join("\n- "));
  process.exit(1);
}
console.log("Sharing notes by link: " + checked + " checks passed.");
