// The person's own picture behind Home. Starts a scratch server from the built binary and, in
// headless Chromium:
//   1. chooses a picture in Preferences, Look, and checks the server keeps it smaller, as a JPEG,
//      and Home wears it;
//   2. checks it reaches the person's other device, and not one keeping its own look, and that
//      Dim the picture and a changed picture follow the same way;
//   3. checks a file that isn't a picture is refused in a sentence and changes nothing;
//   4. checks a guest is offered no picture and is sent no one's;
//   5. checks Home keeps the picture when the connection drops, and that the kept copy goes when
//      someone else signs in on the same browser;
//   6. checks the picture stays still while Home scrolls, with motion reduced;
//   7. walks Home over a bright, a dark and a busy picture, light and dark, in both looks, wide
//      and at 390x844, with the picture not dimmed at all: every piece of text against the
//      pixels actually drawn behind it, at WCAG AA (4.5 to 1, or 3 to 1 for large text);
//   8. removes the picture and checks Home is drawn exactly as it was before one was chosen.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/picture.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_PICTURE_SHOTS=FOLDER also saves pictures of Home and of Look there.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_PICTURE_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-picture-"));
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
const status = async (url, token) => (await fetch(base + url, { headers: { Authorization: "Bearer " + token } })).status;

const NOW = new Date();
NOW.setHours(9, 30, 0, 0);
const pad = (n) => String(n).padStart(2, "0");
const day = (n) => {
  const d = new Date(NOW.getFullYear(), NOW.getMonth(), NOW.getDate() + n);
  return d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate());
};
const utc = (n, h, m) => new Date(NOW.getFullYear(), NOW.getMonth(), NOW.getDate() + n, h, m).toISOString().replace(/[-:]/g, "").slice(0, 15) + "Z";
const event = (uid, summary, n, h, m, mins, where) => "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//EN\r\nBEGIN:VEVENT\r\nUID:" + uid + "\r\nDTSTAMP:20261201T090000Z\r\nDTSTART:" + utc(n, h, m) + "\r\nDTEND:" + utc(n, h, m + mins) + "\r\nSUMMARY:" + summary + (where ? "\r\nLOCATION:" + where : "") + "\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

// A day's worth of Home: todos, notes, events, bookmarks and Rivets, a phone, and a guest.
async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  const phone = (await call("POST", "/api/v1/pair", null, { code: (await call("POST", "/api/v1/pairings", token, { kind: "phone" })).code, device: "Pixel" })).token;
  await call("POST", "/api/v1/notes", token, { name: "Home" });
  const put = (p, text) => call("PUT", "/api/v1/notes/Home/file?path=" + encodeURIComponent(p) + "&base=0", token, text, "text/plain");
  await put("Repairs.md", "# Repairs\n\nThe gate sticks in the cold.\n\n- [ ] Fix the gate latch #task #house due:" + day(-1) + " priority:high\n- [ ] Paint the fence #task #house due:" + day(5) + "\n");
  await put("Groceries.md", "# Groceries\n\n- [ ] Coffee beans #task #shopping due:" + day(0) + "\n- [x] Water the plants #task #house due:" + day(0) + "\n");
  await put("Reading list.md", "# Reading list\n\nThe long one about bridges.\n");
  await put("Winter trip plan.md", "# Winter trip plan\n\nTrains leave at 7:40 and 9:15.\n");
  for (const [uid, s, n, h, m, mins, where] of [["standup", "Standup", 0, 10, 0, 30], ["lunch", "Lunch with Jo", 0, 13, 0, 60, "Café Lumen"], ["dentist", "Dentist", 1, 14, 0, 45]]) await call("PUT", "/dav/calendars/personal/" + uid + ".ics", token, event(uid, s, n, h, m, mins, where), "text/calendar");
  const marks = [{ record: "g:daily", field: "name", value: "Daily" }, { record: "g:daily", field: "order", value: "000000" }];
  ["Mail|https://mail.example.com", "Weather|https://weather.example.com", "News|https://news.example.com", "Bank|https://bank.example.com", "Maps|https://maps.example.com", "Trains|https://trains.example.com"].forEach((l, i) => {
    const [name, url] = l.split("|");
    for (const [field, value] of [["name", name], ["url", url], ["group", "daily"], ["order", String(i).padStart(6, "0")]]) marks.push({ record: "l:m" + i, field, value });
  });
  await call("POST", "/api/v1/bookmarks/changes", token, { since: 0, changes: marks.map((c, i) => Object.assign(c, { clock: "17640000000" + pad(i) + ".0000.seed" })) });
  const rivets = {};
  for (const [name, title] of [["James", "Chief of Staff"], ["Davis", "Planner"], ["Mara", "Inbox"]]) rivets[name] = (await call("POST", "/api/v1/riveting/rivets", token, { name, title, model: "claude" })).id;
  await call("POST", "/api/v1/riveting/routines", token, { rivet: rivets.Mara, name: "Inbox sweep", instruction: "Sort the inbox.", zone: "UTC", schedule: { kind: "days", days: [true, true, true, true, true, true, true], time: "12:00" } }).catch(() => {});
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });
  const inv = await call("POST", "/api/v1/shares", token, { kind: "vault", thing: "Home", access: "read", name: "Jo" });
  const jo = await call("POST", "/api/v1/join", null, { code: inv.code, name: "Jo", device: "Phone" });
  return { token, phone, guest: jo.token, rivets };
}

const failures = [];
let checked = 0;
const expect = (what, got, want) => {
  checked++;
  if (got !== want) failures.push(what + ": got " + JSON.stringify(got) + ", wanted " + JSON.stringify(want));
};
const ok = (cond, what) => (checked++, cond || failures.push(what));

// A test picture, drawn in the page and handed back as a file's bytes: a bright sky as a PNG,
// a night sky as a WebP, and a busy mosaic of every color with stripes as a JPEG.
function drawn([kind, w, h]) {
  const c = document.createElement("canvas");
  c.width = w;
  c.height = h;
  const x = c.getContext("2d");
  let seed = 11;
  const rnd = () => ((seed = (seed * 1664525 + 1013904223) >>> 0) / 4294967296);
  if (kind === "bright") {
    const g = x.createLinearGradient(0, 0, 0, h);
    g.addColorStop(0, "#ffffff");
    g.addColorStop(0.6, "#eaf4ff");
    g.addColorStop(1, "#fff6d8");
    x.fillStyle = g;
    x.fillRect(0, 0, w, h);
    x.fillStyle = "#fffbe6";
    x.beginPath();
    x.arc(w * 0.72, h * 0.3, h * 0.16, 0, 7);
    x.fill();
    x.fillStyle = "#ffffff";
    for (let i = 0; i < 14; i++) x.fillRect(rnd() * w, rnd() * h * 0.6, w * 0.12, h * 0.03);
  } else if (kind === "dark") {
    const g = x.createLinearGradient(0, 0, 0, h);
    g.addColorStop(0, "#000000");
    g.addColorStop(1, "#0b1026");
    x.fillStyle = g;
    x.fillRect(0, 0, w, h);
    x.fillStyle = "#101a3a";
    x.beginPath();
    x.moveTo(0, h);
    for (let i = 0; i <= 12; i++) x.lineTo((w * i) / 12, h * (0.78 - 0.12 * rnd()));
    x.lineTo(w, h);
    x.fill();
    x.fillStyle = "#3a4568";
    for (let i = 0; i < 160; i++) x.fillRect(rnd() * w, rnd() * h * 0.7, 2, 2);
  } else {
    const colors = ["#ffffff", "#000000", "#ff2d55", "#ffd60a", "#30d158", "#0a84ff", "#bf5af2", "#ff9f0a", "#64d2ff"];
    const s = Math.round(w / 48);
    for (let j = 0; j * s < h; j++) for (let i = 0; i * s < w; i++) {
      x.fillStyle = colors[Math.floor(rnd() * colors.length)];
      x.fillRect(i * s, j * s, s, s);
    }
    x.lineWidth = s / 3;
    for (let i = -h; i < w; i += s * 2) {
      x.strokeStyle = (i / s) % 4 ? "#000000" : "#ffffff";
      x.beginPath();
      x.moveTo(i, 0);
      x.lineTo(i + h, h);
      x.stroke();
    }
  }
  return c.toDataURL(kind === "bright" ? "image/png" : kind === "dark" ? "image/webp" : "image/jpeg", 0.92).split(",")[1];
}
const FILES = { bright: ["sky.png", "image/png"], dark: ["night.webp", "image/webp"], busy: ["mosaic.jpg", "image/jpeg"] };

// Before the picture is taken for the walk: the letters are made see-through, so the picture
// shows only what's behind them. Lines through and under text go the same way.
function hideText() {
  document.documentElement.style.setProperty("-webkit-text-fill-color", "transparent");
  for (const el of document.querySelectorAll(".hm *")) if (getComputedStyle(el).textDecorationLine !== "none") el.style.textDecorationColor = "transparent";
}
function showText() {
  document.documentElement.style.removeProperty("-webkit-text-fill-color");
  for (const el of document.querySelectorAll(".hm *")) el.style.removeProperty("text-decoration-color");
}
// Every visible piece of text on Home against the pixels drawn behind it, from a picture of the
// page taken with the letters see-through. The worst pixel under each piece counts. Text is
// large (3 to 1) from 24px, or 18.66px bold, as WCAG has it. Left out, as in the look check:
// what's disabled or faded as a whole.
async function unreadable(png) {
  const bytes = Uint8Array.from(atob(png), (c) => c.charCodeAt(0));
  const bmp = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
  const cv = new OffscreenCanvas(bmp.width, bmp.height);
  const cx = cv.getContext("2d", { willReadFrequently: true });
  cx.drawImage(bmp, 0, 0);
  const px = cx.getImageData(0, 0, bmp.width, bmp.height).data;
  const parse = (c) => {
    const m = /rgba?\(([\d.]+), ([\d.]+), ([\d.]+)(?:, ([\d.]+))?\)/.exec(c);
    return m ? [Number(m[1]), Number(m[2]), Number(m[3]), m[4] === undefined ? 1 : Number(m[4])] : null;
  };
  const lin = (v) => {
    const x = v / 255;
    return x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4);
  };
  const lum = (r, g, b) => 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b);
  const hex = (c) => "#" + c.map((x) => Math.round(x).toString(16).padStart(2, "0")).join("");
  const out = [];
  for (const el of document.querySelectorAll(".hm *")) {
    if (el.closest("svg, [disabled], [aria-disabled=true], [hidden]") || ["SCRIPT", "STYLE", "OPTION", "OPTGROUP", "BR"].includes(el.tagName)) continue;
    const nodes = [...el.childNodes].filter((n) => n.nodeType === 3 && n.textContent.trim());
    if (!nodes.length) continue;
    const st = getComputedStyle(el);
    if (st.visibility === "hidden") continue;
    let faded = false;
    // What the text shows through: the window, and every box above it that cuts what overflows.
    let clip = [0, 0, innerWidth, innerHeight];
    for (let e = el; e; e = e.parentElement) {
      const s = getComputedStyle(e);
      if (Number(s.opacity) < 1) faded = true;
      if (e !== el && (s.overflowX !== "visible" || s.overflowY !== "visible")) {
        const r = e.getBoundingClientRect();
        clip = [Math.max(clip[0], r.left), Math.max(clip[1], r.top), Math.min(clip[2], r.right), Math.min(clip[3], r.bottom)];
      }
    }
    const color = parse(st.color);
    if (faded || !color || color[3] === 0) continue;
    let worst = null;
    for (const node of nodes) {
      const range = document.createRange();
      range.selectNodeContents(node);
      for (const r of range.getClientRects()) {
        const [x0, y0, x1, y1] = [Math.ceil(Math.max(r.left, clip[0])), Math.ceil(Math.max(r.top, clip[1])), Math.floor(Math.min(r.right, clip[2])), Math.floor(Math.min(r.bottom, clip[3]))];
        for (let y = y0; y < y1; y++) for (let x = x0; x < x1; x++) {
          const i = (y * bmp.width + x) * 4;
          const bg = [px[i], px[i + 1], px[i + 2]];
          const fg = [0, 1, 2].map((k) => color[k] * color[3] + bg[k] * (1 - color[3]));
          const [a, b] = [lum(...fg), lum(...bg)];
          const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
          if (!worst || ratio < worst[0]) worst = [ratio, fg, bg];
        }
      }
    }
    if (!worst) continue;
    const size = parseFloat(st.fontSize);
    const large = size >= 24 || (size >= 18.66 && Number(st.fontWeight) >= 700);
    const name = el.tagName.toLowerCase() + (typeof el.className === "string" && el.className.trim() ? "." + el.className.trim().split(/\s+/).join(".") : "");
    out.push({ what: name + ' "' + nodes.map((n) => n.textContent.trim()).join(" ").slice(0, 24) + '"', ratio: worst[0], need: large ? 3 : 4.5, colors: hex(worst[1]) + " on " + hex(worst[2]) });
  }
  return out;
}

async function main() {
  const { token, phone, guest, rivets } = await seed();
  const browser = await playwright.chromium.launch();
  if (shots) fs.mkdirSync(shots, { recursive: true });
  const open = async (who, vw, vh, init, more) => {
    const ctx = await browser.newContext(Object.assign({ viewport: { width: vw, height: vh }, colorScheme: "dark", hasTouch: vw < 900 }, more || {}));
    await ctx.addCookies([{ name: "burrow_bubble", value: who, url: base }]);
    if (init) await ctx.addInitScript(init.fn, init.arg);
    const page = await ctx.newPage();
    await page.clock.setFixedTime(NOW);
    page.on("pageerror", (e) => failures.push("page error: " + e.message));
    await page.goto(base + "/app/");
    await page.waitForSelector("#home .hm-tile, #home .empty .ttl");
    await page.waitForTimeout(300);
    return page;
  };
  const toTab = async (page, id) => {
    const there = page.locator("[data-act=tab][data-tab=" + id + "]:visible");
    if (await there.count()) return there.first().click();
    await page.locator(".tabs [data-act=menu]:visible").click();
    await page.locator('.dr-go[data-id="' + id + '"]').click();
  };
  const toLook = async (page) => {
    await toTab(page, "prefs");
    await page.locator("[data-act=page][data-page=look]").first().click();
    await page.waitForSelector(".lookprev");
  };
  const toHome = async (page) => {
    await toTab(page, "home");
    await page.waitForSelector("#home .hm-tile");
    await page.waitForTimeout(250);
  };
  const data = (page, k) => page.evaluate((k) => document.documentElement.dataset[k] || "", k);
  const VAR = (page, name) => page.evaluate((n) => document.documentElement.style.getPropertyValue(n), name);
  const stampOf = async (page) => (/picture\/([0-9a-f]{16})/.exec(await VAR(page, "--home-picture")) || [])[1] || "";
  const until = async (fn, ms = 6000) => {
    for (const end = Date.now() + ms; Date.now() < end; await sleep(100)) if (await fn()) return true;
    return false;
  };
  const group = (page) => page.getByRole("group", { name: "Behind Home" });
  // Chooses a file from the row's button, or from Picture when there's none yet.
  const choose = async (page, button, file) => {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), button.click()]);
    await chooser.setFiles(file);
  };

  const wide = await open(token, 1400, 900);
  const files = {};
  for (const [kind, [name, mimeType]] of Object.entries(FILES)) files[kind] = { name, mimeType, buffer: Buffer.from(await wide.evaluate(drawn, [kind, 3000, 2000]), "base64") };

  // ---- 1. Choosing a picture ----
  // The two pictures of Home compared at the end are taken the same way: the pointer resting on
  // the greeting's empty top edge, where nothing reacts to it (by the end it would otherwise rest
  // on the ribbon's Home tab, and before the first click nowhere), and transitions run to their end
  // (buttons ease their background and shadow over a tenth of a second).
  const still = async () => {
    await wide.mouse.move(700, 8);
    return wide.screenshot({ animations: "disabled" });
  };
  // Home as it is with nothing chosen, taken once it has stopped changing: its lists load after
  // the first tile shows, and a picture taken in between is one Home never returns to.
  let plain = await still();
  for (let i = 0; i < 40; i++) {
    await wide.waitForTimeout(150);
    const again = await still();
    if (again.equals(plain)) break;
    plain = again;
  }
  expect("nothing chosen: no attribute", await wide.evaluate(() => Object.keys(document.documentElement.dataset).sort().join(",")), "look,theme");
  await toLook(wide);
  expect("Behind Home offers", (await group(wide).getByRole("button").allTextContents()).join(","), "Plain,Rays,Dots,Picture");
  if (shots) await wide.screenshot({ path: path.join(shots, "look-before.png") });
  await choose(wide, group(wide).getByRole("button", { name: "Picture" }), files.bright);
  ok(await until(async () => (await data(wide, "pattern")) === "picture"), "choosing a picture didn't put it behind Home");
  const first = await stampOf(wide);
  ok(/^[0-9a-f]{16}$/.test(first), "the look names no picture: " + (await VAR(wide, "--home-picture")));
  expect("Picture is the choice", await group(wide).getByRole("button", { name: "Picture" }).getAttribute("aria-pressed"), "true");
  ok((await wide.locator(".hp-thumb").count()) === 1 && (await wide.getByRole("button", { name: "Remove", exact: true }).count()) === 1 && (await wide.getByRole("slider", { name: "Dim the picture" }).count()) === 1, "Look doesn't show the picture with Change, Remove and Dim");
  // What the server kept: a JPEG, no larger than 2560 on its longer side and 1 MB.
  const kept = await wide.evaluate(async (s) => {
    const res = await fetch("/api/v1/look/picture/" + s);
    const blob = await res.blob();
    const bmp = await createImageBitmap(blob);
    return { status: res.status, type: res.headers.get("content-type"), cache: res.headers.get("cache-control"), w: bmp.width, h: bmp.height, bytes: blob.size };
  }, first);
  ok(kept.status === 200 && kept.type === "image/jpeg" && /private/.test(kept.cache) && kept.w === 2560 && kept.h === 1707 && kept.bytes <= 1024 * 1024, "the server kept " + JSON.stringify(kept));
  expect("no one signed out is sent it", (await fetch(base + "/api/v1/look/picture/" + first)).status, 401);
  if (shots) {
    await wide.evaluate(() => (document.querySelector("#page, .scroll").scrollTop = 0));
    await wide.locator(".hp-thumb").scrollIntoViewIfNeeded();
    await wide.waitForTimeout(300);
    await wide.screenshot({ path: path.join(shots, "look-wide-modern-dark.png") });
  }
  await toHome(wide);
  ok((await wide.evaluate(() => getComputedStyle(document.querySelector(".hm")).backgroundImage)).includes(first), "Home isn't drawn over the picture");
  ok(!(await wide.screenshot()).equals(plain), "Home with a picture looks as it did without one");

  // ---- 2. The person's other device, and one with its own look ----
  const small = await open(phone, 390, 844);
  ok(await until(async () => (await stampOf(small)) === first), "the picture didn't reach the person's phone: " + (await VAR(small, "--home-picture")));
  expect("the phone can fetch it", await small.evaluate(async (s) => (await fetch("/api/v1/look/picture/" + s)).status, first), 200);
  const own = await open(token, 1200, 800, { fn: () => localStorage.setItem("burrow-bubble-look-own", "true") });
  expect("a device keeping its own look has no picture", await data(own, "pattern"), "");
  await toLook(wide);
  await choose(wide, wide.getByRole("button", { name: "Change…" }), files.dark);
  ok(await until(async () => (await stampOf(wide)) !== first && (await stampOf(wide)) !== ""), "Change kept the old picture");
  const second = await stampOf(wide);
  ok(await until(async () => (await stampOf(small)) === second), "a changed picture didn't reach the phone");
  await wide.getByRole("slider", { name: "Dim the picture" }).fill("80");
  await wide.getByRole("slider", { name: "Dim the picture" }).dispatchEvent("change");
  expect("Dim the picture", await VAR(wide, "--home-dim"), "80%");
  ok(await until(async () => (await VAR(small, "--home-dim")) === "80%"), "Dim the picture didn't reach the phone");
  await own.reload();
  await own.waitForSelector("#home .hm-tile");
  expect("and the device with its own look still has none", await data(own, "pattern"), "");
  // The device with its own look chooses its own, which stays there.
  await toLook(own);
  await choose(own, group(own).getByRole("button", { name: "Picture" }), files.busy);
  ok(await until(async () => (await data(own, "pattern")) === "picture"), "a device with its own look couldn't choose a picture");
  await sleep(700);
  expect("its picture stays off the person's other devices", await stampOf(small), second);
  expect("and theirs is still kept", await status("/api/v1/look/picture/" + second, token), 200);
  await own.context().close();

  // ---- 3. A file that isn't a picture ----
  const toast = async (page) => ((await page.locator("#toast").textContent()) || "").trim();
  await choose(wide, wide.getByRole("button", { name: "Change…" }), { name: "clip.gif", mimeType: "image/gif", buffer: Buffer.from("GIF89a\u0001\u0000\u0001\u0000\u0000\u0000\u0000;", "latin1") });
  ok(await until(async () => /Home’s picture can be a PNG, JPEG or WebP file\./.test(await toast(wide))), "a GIF isn't refused in a sentence: " + (await toast(wide)));
  await choose(wide, wide.getByRole("button", { name: "Change…" }), { name: "notes.png", mimeType: "image/png", buffer: Buffer.from("this was never a picture") });
  ok(await until(async () => /Home's picture can be a PNG, JPEG or WebP file\./.test(await toast(wide))), "a file that only says it's a PNG isn't refused by the server: " + (await toast(wide)));
  expect("a refused file changes nothing", await stampOf(wide), second);

  // ---- 4. A guest ----
  {
    const page = await open(guest, 390, 844);
    expect("a guest's Home has no picture", await data(page, "pattern"), "");
    await toLook(page);
    expect("a guest is offered", (await group(page).getByRole("button").allTextContents()).join(","), "Plain,Rays,Dots");
    expect("a guest is sent no one's picture", await page.evaluate(async (s) => (await fetch("/api/v1/look/picture/" + s)).status, second), 403);
    await page.context().close();
  }

  // ---- 5. Without a connection, and someone else on the same browser ----
  {
    const page = await open(token, 1400, 900);
    await page.evaluate(() => navigator.serviceWorker.ready);
    await page.reload();
    await page.waitForSelector("#home .hm-tile");
    const cached = () => page.evaluate(async () => (await (await caches.open("home-picture")).keys()).map((r) => new URL(r.url).pathname));
    ok(await until(async () => (await cached()).join() === "/api/v1/look/picture/" + second), "the picture isn't kept for opening without a connection: " + (await cached()));
    // The connection drops while the app is open: going to another view and back to Home asks
    // for the picture again, past the browser's own cache, and the kept copy answers.
    await page.context().setOffline(true);
    await toTab(page, "notes");
    await toTab(page, "home");
    await page.waitForSelector("#home");
    expect("Home still wears the picture offline", await stampOf(page), second);
    const off = await page.evaluate(async (s) => {
      const res = await fetch("/api/v1/look/picture/" + s, { cache: "no-store" }).catch(() => null);
      return res && res.ok ? (await createImageBitmap(await res.blob())).width : 0;
    }, second);
    expect("and the picture is drawn from the kept copy", off, 2560);
    if (shots) await page.screenshot({ path: path.join(shots, "home-offline-wide.png") });
    await page.context().setOffline(false);
    // Someone else signs in here: the kept copy goes, and the server gives them nothing.
    await page.context().clearCookies();
    await page.context().addCookies([{ name: "burrow_bubble", value: guest, url: base }]);
    await page.reload();
    await page.waitForSelector("#home");
    ok(await until(async () => (await cached()).length === 0), "the kept picture stayed for the next person on this browser: " + (await cached()));
    await page.context().close();
  }

  // ---- 6. The picture stays still, with motion reduced ----
  {
    const page = await open(phone, 390, 844, null, { reducedMotion: "reduce" });
    const at = () => page.evaluate(() => {
      const hm = document.querySelector(".hm"), st = getComputedStyle(hm);
      return JSON.stringify([Math.round(hm.getBoundingClientRect().top), st.backgroundPositionY, st.backgroundAttachment, hm.getAnimations().length, document.querySelector("#home").scrollTop > 0]);
    });
    const before = JSON.parse(await at());
    await page.evaluate(() => (document.querySelector("#home").scrollTop = 600));
    await page.waitForTimeout(200);
    const after = JSON.parse(await at());
    ok(after[4] === true && JSON.stringify(before.slice(0, 4)) === JSON.stringify(after.slice(0, 4)) && after[3] === 0, "the picture moves as Home scrolls: " + JSON.stringify([before, after]));
    await page.context().close();
  }

  // ---- 7. Text reads over any picture ----
  // The three pictures are the person's newest, so the server has them all. Each device here
  // keeps its own look, which names one of them at the least dim Look allows.
  const stamps = {};
  const already = new Set();
  for (const kind of ["bright", "dark", "busy"]) stamps[kind] = (await (await fetch(base + "/api/v1/look/picture", { method: "PUT", headers: { Authorization: "Bearer " + token, "Content-Type": files[kind].mimeType }, body: files[kind].buffer })).json()).stamp;
  const stage = (rivets) => {
    S.ov.offers = [{ id: "o1", from: rivets.Davis, conv: "chat:" + rivets.Davis, name: "Scout", title: "Researcher", model: "claude", why: "" }];
    const james = S.ov.rivets.find((r) => r.id === rivets.James);
    james.last = { speaker: "James", text: "The invoice draft is ready when you are.", at: Date.now() / 1000 + S.skew + 5, state: "said" };
    draw();
  };
  for (const [vw, vh, size] of [[1400, 900, "wide"], [390, 844, "phone"]]) for (const look of ["modern", "retro"]) for (const theme of ["dark", "light"]) for (const kind of ["bright", "dark", "busy"]) {
    const tag = size + " " + look + " " + theme + ", " + kind + " picture";
    const page = await open(token, vw, vh, {
      fn: ([look, theme, picture]) => {
        localStorage.setItem("burrow-bubble-look-own", "true");
        localStorage.setItem("burrow-bubble-look", look);
        localStorage.setItem("burrow-bubble-theme", theme);
        localStorage.setItem("burrow-bubble-options", JSON.stringify({ pattern: "picture", picture, dim: "0" }));
      },
      arg: [look, theme, stamps[kind]],
    });
    await page.evaluate(stage, rivets);
    await page.waitForTimeout(250);
    expect(tag + ": Home wears it", await stampOf(page), stamps[kind]);
    const walk = async () => {
      await page.evaluate(hideText);
      const png = (await page.screenshot()).toString("base64");
      await page.evaluate(showText);
      return page.evaluate(unreadable, png);
    };
    let seen = 0;
    for (const where of ["top", "end"]) {
      if (where === "end") await page.evaluate(() => (document.querySelector("#home").scrollTop = 99999));
      const over = await walk();
      // The same Home with no picture, to tell what the picture costs from what the look's own
      // colors already lack (the look check holds those to AA in the palettes it walks).
      await page.evaluate(() => (document.documentElement.dataset.pattern = ""));
      const without = new Map((await walk()).map((t) => [t.what, t.ratio]));
      await page.evaluate(() => (document.documentElement.dataset.pattern = "picture"));
      checked++;
      seen += over.length;
      const bad = over.filter((t) => t.ratio < t.need - 0.005 && t.ratio < (without.get(t.what) ?? Infinity) - 0.05);
      for (const t of over) if (t.ratio < t.need - 0.005 && !bad.includes(t)) already.add(t.what.replace(/ ".*/, "") + " " + t.ratio.toFixed(2) + " (" + t.colors + "), " + look + " " + theme);
      if (bad.length) failures.push(tag + ", " + where + ": text under AA\n    " + [...new Set(bad.map((t) => t.what + " " + t.ratio.toFixed(2) + " (" + t.colors + "), " + (without.get(t.what) || 0).toFixed(2) + " with no picture"))].join("\n    "));
    }
    ok(seen > 40, tag + ": the walk read only " + seen + " pieces of text");
    expect(tag + ": Home fits its width", await page.evaluate(() => document.querySelector("#home").scrollWidth <= document.querySelector("#home").clientWidth && document.documentElement.scrollWidth <= innerWidth), true);
    if (shots && look === "modern") {
      // The pictures are of the usual dim.
      await page.evaluate(() => {
        localStorage.setItem("burrow-bubble-options", JSON.stringify(Object.assign(JSON.parse(localStorage.getItem("burrow-bubble-options")), { dim: "30" })));
        RivetLook.apply();
        document.querySelector("#home").scrollTop = 0;
      });
      await page.waitForTimeout(200);
      await page.screenshot({ path: path.join(shots, "home-" + kind + "-" + theme + "-" + size + ".png") });
    }
    if (shots && look === "retro" && kind === "busy") {
      await page.evaluate(() => (document.querySelector("#home").scrollTop = 0));
      await page.screenshot({ path: path.join(shots, "home-busy-" + theme + "-" + size + "-retro-least-dim.png") });
    }
    await page.context().close();
  }

  if (already.size) console.log("Under AA with or without a picture, in the look's own colors:\n  " + [...already].sort().join("\n  "));

  // ---- 8. Removing it ----
  await wide.getByRole("button", { name: "Remove", exact: true }).click();
  ok(await until(async () => (await data(wide, "pattern")) === ""), "Remove left the picture behind Home");
  expect("Plain is the choice again", await group(wide).getByRole("button", { name: "Plain" }).getAttribute("aria-pressed"), "true");
  expect("nothing is kept of it on the device", await wide.evaluate(() => localStorage.getItem("burrow-bubble-options")), null);
  expect("nor on the server", await status("/api/v1/look/picture/" + second, token), 404);
  ok(await until(async () => (await data(small, "pattern")) === ""), "the phone still has the picture after it was removed");
  await toHome(wide);
  expect("no attribute is left", await wide.evaluate(() => Object.keys(document.documentElement.dataset).sort().join(",")), "look,theme");
  // Home is drawn again after the tab opens (its lists load, a fade ends), so this waits until
  // it is drawn as it was instead of taking one picture a fixed moment after the click.
  const same = await until(async () => (await still()).equals(plain));
  if (!same) {
    const now = await wide.evaluate(() => ({ focus: document.activeElement && document.activeElement.tagName + "." + document.activeElement.className, scroll: document.querySelector("#home").scrollTop, moving: document.getAnimations().length, tiles: document.querySelectorAll("#home .hm-tile").length }));
    console.log("  Home as it is now: " + JSON.stringify(now));
    // Where the two pictures differ, and what is drawn there.
    const where = await wide.evaluate(
      async ([a, b]) => {
        const read = async (b64) => {
          const bmp = await createImageBitmap(new Blob([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], { type: "image/png" }));
          const c = new OffscreenCanvas(bmp.width, bmp.height);
          const g = c.getContext("2d");
          g.drawImage(bmp, 0, 0);
          return g.getImageData(0, 0, bmp.width, bmp.height);
        };
        const [x, y] = [await read(a), await read(b)];
        if (x.width !== y.width || x.height !== y.height) return { sizes: [x.width, x.height, y.width, y.height] };
        let [l, t, r, d, n] = [x.width, x.height, -1, -1, 0];
        const name = (el) => (el ? el.tagName + "." + el.className + " " + JSON.stringify((el.textContent || "").trim().slice(0, 40)) : "");
        const hex = (v, i) => "#" + [v[i], v[i + 1], v[i + 2]].map((c) => c.toString(16).padStart(2, "0")).join("");
        const each = [];
        for (let i = 0; i < x.data.length; i += 4) {
          if (x.data[i] === y.data[i] && x.data[i + 1] === y.data[i + 1] && x.data[i + 2] === y.data[i + 2]) continue;
          const [px, py] = [(i / 4) % x.width, Math.floor(i / 4 / x.width)];
          [l, t, r, d, n] = [Math.min(l, px), Math.min(t, py), Math.max(r, px), Math.max(d, py), n + 1];
          if (each.length < 24) each.push([px, py, hex(x.data, i), hex(y.data, i), name(document.elementFromPoint(px / devicePixelRatio, py / devicePixelRatio))].join(" "));
        }
        const at = document.elementFromPoint((l + r) / 2 / devicePixelRatio, (t + d) / 2 / devicePixelRatio);
        return { pixels: n, box: [l, t, r, d], there: name(at), each, hover: [...document.querySelectorAll(":hover")].map(name).slice(-2) };
      },
      [plain.toString("base64"), (await still()).toString("base64")],
    );
    console.log("  where it differs: " + JSON.stringify(where));
    // A job's log needs a sign-in to read; an annotation shows on the check for anyone.
    if (process.env.GITHUB_ACTIONS) console.log("::warning title=Home's picture::" + JSON.stringify({ now, where }).replace(/%/g, "%25").replace(/\n/g, "%0A"));
  }
  ok(same, "with the picture removed, Home isn't drawn exactly as before one was chosen");
  await browser.close();
}

main()
  .then(() => {
    stop();
    if (failures.length) {
      console.error(failures.join("\n"));
      console.error("\n" + failures.length + " failed of " + checked + " checks.");
      process.exit(1);
    }
    console.log("picture: " + checked + " checks passed.");
  })
  .catch((e) => {
    stop();
    console.error(e);
    process.exit(1);
  });
