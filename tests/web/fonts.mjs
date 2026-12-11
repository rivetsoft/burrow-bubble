// The web app draws every word in its own fonts: no element, a dropdown included, may fall back to
// the browser's serif or its small default size for form controls. Starts a scratch server from the
// built binary, sets it up with a little of everything, walks every view in both looks, light and
// dark, on a phone and a wide screen, and fails if any visible text isn't in the look's --font or
// --mono.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/fonts.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_FONT_SHOTS=FOLDER also saves a picture of each view there,
// BURROW_BUBBLE_FONT_OPTIONS='{"font":"system","note_font":"serif"}' checks with those of Look's
// options chosen (the fonts a person can choose are the app's too), and
// BURROW_BUBBLE_FONT_BROWSER=firefox (or webkit) checks in that browser instead of Chromium.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_FONT_SHOTS || "";
// Look's options to check with, as Look keeps them: '{"font":"system","note_font":"serif"}'.
const options = process.env.BURROW_BUBBLE_FONT_OPTIONS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-fonts-"));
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

// Setup: the owner, then a little of everything, so lists, rows and editors have something in them.
async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  const day = (n) => {
    const d = new Date(Date.now() + n * 864e5);
    return d.getFullYear() + "-" + String(d.getMonth() + 1).padStart(2, "0") + "-" + String(d.getDate()).padStart(2, "0");
  };
  await call("POST", "/api/v1/notes", token, { name: "Work" });
  const put = (p, text) => call("PUT", "/api/v1/notes/Work/file?path=" + encodeURIComponent(p) + "&base=0", token, text, "text/plain");
  await put("Plans/Launch.md", "# Launch\n\nThe site goes live with `burrow-bubble serve`.\n\n- [ ] Book the venue #task due:" + day(0) + " priority:high\n- [ ] Send invites #task #people due:" + day(4) + "\n- [x] Pick a date #task\n");
  await put("Ideas.md", "# Ideas\n\nA calendar view for todos.\n");
  let todos = null;
  for (let i = 0; i < 50 && !(todos && JSON.stringify(todos).includes("Book the venue")); i++) {
    todos = await call("GET", "/api/v1/notes/Work/todos", token);
    if (!JSON.stringify(todos).includes("Book the venue")) await sleep(200);
  }
  if (!JSON.stringify(todos).includes("Book the venue")) throw new Error("the server lists no todos from the seeded note: " + JSON.stringify(todos).slice(0, 300));
  const nova = await call("POST", "/api/v1/riveting/rivets", token, { name: "Nova", title: "Travel", model: "claude" });
  await call("POST", "/api/v1/riveting/rivets", token, { name: "Ada", title: "Invites", model: "claude" });
  await call("POST", "/api/v1/riveting/rooms", token, { name: "Trip", members: ["Nova", "Ada"], lead: "Nova" });
  await call("PUT", "/api/v1/contacts/contacts/jo-1.vcf", token, "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:jo-1\r\nFN:Jo Park\r\nN:Park;Jo;;;\r\nEMAIL;TYPE=work:jo@example.com\r\nTEL;TYPE=cell:+1 555 0100\r\nEND:VCARD\r\n", "text/vcard");
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });
  return { token, nova: nova.id };
}

// Every visible element that draws text of its own, or is a form control, and the font it gets.
// A font is the look's when its family is --font or --mono, and its size isn't a form control's
// default (13.3333px).
function strays() {
  const norm = (f) => f.replace(/["']/g, "").replace(/\s*,\s*/g, ",").trim().toLowerCase();
  const root = getComputedStyle(document.documentElement);
  // --note-font is Look's mono or serif for notes' text, when one is chosen.
  const ours = new Set([root.getPropertyValue("--font"), root.getPropertyValue("--mono"), root.getPropertyValue("--note-font")].filter((f) => f.trim()).map(norm));
  const out = [];
  for (const el of document.querySelectorAll("body *")) {
    if (el.closest("svg") || ["SCRIPT", "STYLE", "OPTION", "OPTGROUP", "BR"].includes(el.tagName)) continue;
    const control = ["INPUT", "SELECT", "TEXTAREA", "BUTTON"].includes(el.tagName);
    const words = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
    if (!control && !words) continue;
    const r = el.getBoundingClientRect();
    const st = getComputedStyle(el);
    if (r.width === 0 || r.height === 0 || st.visibility === "hidden" || el.closest("[hidden]")) continue;
    const family = norm(st.fontFamily);
    if (ours.has(family) && st.fontSize !== "13.3333px") continue;
    const name = el.tagName.toLowerCase() + (el.id ? "#" + el.id : "") + (typeof el.className === "string" && el.className.trim() ? "." + el.className.trim().split(/\s+/).join(".") : "");
    out.push(name + ' "' + (el.value || el.textContent || "").trim().slice(0, 30) + '": ' + st.fontFamily + " " + st.fontSize);
  }
  return [...new Set(out)];
}

const failures = [];
let checked = 0;
async function check(page, label) {
  await page.waitForTimeout(350);
  const bad = await page.evaluate(strays);
  checked++;
  if (bad.length) failures.push(label + "\n    " + bad.join("\n    "));
  if (shots) await page.screenshot({ path: path.join(shots, label.replace(/[^a-z0-9]+/gi, "-") + ".png") });
}

async function main() {
  const { token, nova } = await seed();
  const browser = await playwright[process.env.BURROW_BUBBLE_FONT_BROWSER || "chromium"].launch();
  if (shots) fs.mkdirSync(shots, { recursive: true });
  for (const [vw, vh, size] of [[390, 844, "phone"], [1400, 900, "wide"]]) {
    for (const look of ["modern", "retro"]) {
      for (const theme of ["light", "dark"]) {
        const tag = size + " " + look + " " + theme;
        const q = "?look=" + look + "&theme=" + theme;

        // Signed out: the server is set up, so a new browser is asked to pair.
        const out = await browser.newContext({ viewport: { width: vw, height: vh } });
        const op = await out.newPage();
        await op.goto(base + "/app/" + q);
        await check(op, tag + " pair");
        await out.close();

        const ctx = await browser.newContext({ viewport: { width: vw, height: vh } });
        await ctx.addCookies([{ name: "burrow_bubble", value: token, url: base }]);
        if (options) await ctx.addInitScript((o) => (localStorage.setItem("burrow-bubble-look-own", "true"), localStorage.setItem("burrow-bubble-options", o)), options);
        const page = await ctx.newPage();
        page.on("pageerror", (e) => failures.push(tag + ": page error " + e.message));
        // Waits up to "wait" ms for the element, as lists load after the view draws.
        const click = async (sel, wait = 0) => {
          const el = page.locator(sel).first();
          if (wait) await el.waitFor({ state: "visible", timeout: wait }).catch(() => {});
          if (!(await el.count()) || !(await el.isVisible())) return false;
          await el.click();
          await page.waitForTimeout(400);
          return true;
        };
        const tab = async (id) => {
          await page.goto(base + "/app/" + q);
          await page.waitForSelector("[data-act=tab]");
          if (await click("[data-act=tab][data-tab=" + id + "]:visible")) return;
          // A view that isn't pinned to a phone's bar opens from Menu.
          if (await click(".tabs [data-act=menu]:visible")) {
            if (await click('.dr-go[data-id="' + id + '"]')) return;
            await page.keyboard.press("Escape");
          }
          // Board and Routines: buttons on Rivets' header on a phone. On a wide screen Board is one
          // of its column's views, and Routines is in the Rivets heading's menu.
          await click("[data-act=tab][data-tab=rivets]:visible");
          if ((await click("[data-act=tab][data-tab=" + id + "]:visible")) || (await click("[data-act=rv-view][data-view=" + id + "]:visible"))) return;
          if (id === "routines" && (await click("[data-act=rv-more]:visible"))) await click(".rv-menu-item");
        };
        // Each view, then what opens from it.
        const screens = {
          home: [["menu", ".tabs [data-act=menu]", "phone"]],
          rivets: [["chat", "[data-act=open][data-conv='chat:" + nova + "']"], ["room", "[data-act=open][data-conv^='room:']"], ["new Rivet", "[data-act=rv-add]", "wide"], ["new room", "[data-act=rv-room]", "wide"]],
          board: [],
          routines: [["new routine", "[data-act=rt-new]"]],
          notes: [["note", "[data-act=note]"], ["new note", "[data-act=note-new]"], ["vaults", "[data-act=vault-menu]"]],
          todos: [["todo", "[data-act=td-edit]"], ["new todo", "[data-act=td-new]"]],
          calendar: [],
          contacts: [["contact", "[data-act=ct-open]"], ["new contact", "[data-act=ct-new]"]],
          bookmarks: [["new bookmark", "[data-act=mark-new]"]],
          prefs: [],
        };
        for (const [id, openers] of Object.entries(screens)) {
          await tab(id);
          await check(page, tag + " " + id);
          for (const [name, sel, only] of openers) {
            if (only && only !== size) continue;
            await tab(id);
            if (await click(sel, 5000)) await check(page, tag + " " + id + " " + name);
            else failures.push(tag + " " + id + ": nothing to open for " + name + " (" + sel + ")");
          }
        }
        // A chat's details and memory.
        await tab("rivets");
        if (await click("[data-act=open][data-conv='chat:" + nova + "']")) {
          if ((await click("[data-act=rv-sheet]:visible")) || (await click("[data-act=rv-details]:visible"))) await check(page, tag + " rivet details");
        }
        await tab("rivets");
        if (await click("[data-act=open][data-conv='chat:" + nova + "']")) {
          // Its details are where See All Memories is: a sheet on a phone, and beside the chat on a
          // wide screen unless they were hidden above.
          if (!(await page.locator(".rv-details [data-act=rv-mem-all]:visible").count())) (await click("[data-act=rv-sheet]:visible")) || (await click("[data-act=rv-details]:visible"));
          if (await click(".rv-details [data-act=rv-mem-all]:visible", 5000)) await check(page, tag + " rivet memory");
          else failures.push(tag + ": no way to open a Rivet's memory");
        }
        // Every Preferences page, and the forms a page opens: sharing, inviting, pairing, adding.
        await tab("prefs");
        const pages = await page.$$eval("[data-act=page]", (els) => [...new Set(els.map((e) => e.dataset.page))]);
        const buttons = "#page .btn:visible";
        for (const p of pages) {
          await tab("prefs");
          await click("[data-act=page][data-page='" + p + "']");
          await check(page, tag + " prefs " + p);
          const n = await page.locator(buttons).count();
          for (let i = 0; i < n; i++) {
            await tab("prefs");
            await click("[data-act=page][data-page='" + p + "']");
            const b = page.locator(buttons).nth(i);
            if (!(await b.count())) continue;
            const words = ((await b.textContent()) || "").trim();
            if (!/^(share|invite|pair|add|new|make|connect)/i.test(words)) continue;
            await b.click();
            await page.waitForTimeout(400);
            await check(page, tag + " prefs " + p + " " + words);
          }
        }
        await ctx.close();
      }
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
  console.error(failures.length + " of " + checked + " views draw text outside the app's fonts:\n  " + failures.join("\n  "));
  process.exit(1);
}
console.log("Every one of " + checked + " views draws its text in the app's fonts.");
