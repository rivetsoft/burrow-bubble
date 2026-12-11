// Preferences, Look in a browser: palettes, an accent with its secondary, tertiary and surface,
// following a computer's desktop as its colors change, the look kept for the person across their
// devices, and text that reads in every one of them.
//
// Starts a scratch server from the built binary with a little of everything, a second computer
// and a phone, then:
//   1. picks a palette, an accent, a surface and a tint in Look and checks the page's colors;
//   2. sends desktop colors as a paired computer would (burrow-bubble-client's request) and checks
//      "Follow NAME's Desktop" appears, recolors the page, and recolors it again, with no
//      reload, when the colors change, on a wide screen and a phone at once;
//   3. checks a change on one device shows on the other, and not on one keeping its own look;
//   4. walks Home, the chat, Todos, Notes and Look in several palettes, both looks, wide and at
//      390x844, and fails if any text is under WCAG AA against what's behind it;
//   5. chooses each of Look's other options (rows, text, widths, corners, a schedule, Retro's
//      Loud, flat chat, your messages in the Rivet's color, initials, Home's pattern, motion),
//      checks what each does and that it reaches the phone, then walks the views with each
//      alone and all together.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/look.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_LOOK_SHOTS=FOLDER also saves a picture of each view in each palette there.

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
const shots = process.env.BURROW_BUBBLE_LOOK_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-look-"));
const port = await freePort();
const base = "http://127.0.0.1:" + port;

// The engine crate's stand-in for claude, so a chat has an answer in it.
fs.mkdirSync(path.join(data, "tools/bin"), { recursive: true });
fs.writeFileSync(path.join(data, "tools/bin/claude"), "#!/bin/sh\nexport RIVET_ENGINE_FAKE_REPLY='Booked: the 9:40 train on Friday, two seats by the window. It leaves from `platform 4`.'\nexec python3 '" + path.join(here, "../../../../crates/rivet-engine/tests/fake.py") + "' claude ok \"$@\"\n", { mode: 0o755 });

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

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  const pair = async (kind, device) => (await call("POST", "/api/v1/pair", null, { code: (await call("POST", "/api/v1/pairings", token, { kind })).code, device })).token;
  const tower = await pair("computer", "Tower");
  const phone = await pair("phone", "Pixel");
  const day = (n) => new Date(Date.now() + n * 864e5).toISOString().slice(0, 10);
  await call("POST", "/api/v1/notes", token, { name: "Work" });
  const put = (p, text) => call("PUT", "/api/v1/notes/Work/file?path=" + encodeURIComponent(p) + "&base=0", token, text, "text/plain");
  await put("Plans/Launch.md", "# Launch\n\nThe site goes live with `burrow-bubble serve`, and [the checklist](https://example.com) is nearly done.\n\n## Before Friday\n\n- [ ] Book the venue #task due:" + day(0) + " priority:high\n- [ ] Send invites #task #people due:" + day(4) + " priority:medium\n- [ ] Order the cake #task due:" + day(-1) + "\n- [x] Pick a date #task\n\n> Keep it small this year.\n");
  await put("Ideas.md", "# Ideas\n\nA calendar view for todos.\n");
  const nova = await call("POST", "/api/v1/riveting/rivets", token, { name: "Nova", title: "Travel", model: "claude" });
  await call("POST", "/api/v1/riveting/rivets", token, { name: "Ada", title: "Invites", model: "claude" });
  await call("POST", "/api/v1/riveting/rooms", token, { name: "Trip", members: ["Nova", "Ada"], lead: "Nova" });
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });
  await call("POST", "/api/v1/riveting/chats/chat:" + nova.id + "/messages", token, { text: "Can you book the train for Friday morning? Two seats, by the window if there are any." });
  for (let i = 0; i < 60; i++) {
    const got = await call("GET", "/api/v1/riveting/chats/chat:" + nova.id + "/lines", token);
    if (JSON.stringify(got).includes("Booked")) break;
    await sleep(250);
  }
  return { token, tower, phone, nova: nova.id };
}

const failures = [];
let checked = 0;
const expect = (what, got, want) => {
  checked++;
  if (got !== want) failures.push(what + ": got " + JSON.stringify(got) + ", wanted " + JSON.stringify(want));
};

// Every visible piece of text, and how it stands against what's behind it. Text counts as large
// (3 to 1) from 24px, or 18.66px bold, as WCAG has it. Left out: what's disabled or faded as a
// whole, and a palette's own tile, which shows that palette's colors as they are.
function unreadable() {
  const parse = (c) => {
    const m = /rgba?\(([\d.]+), ([\d.]+), ([\d.]+)(?:, ([\d.]+))?\)/.exec(c);
    return m ? [Number(m[1]), Number(m[2]), Number(m[3]), m[4] === undefined ? 1 : Number(m[4])] : null;
  };
  const lum = (c) => {
    const [r, g, b] = c.map((v) => {
      const x = v / 255;
      return x <= 0.04045 ? x / 12.92 : Math.pow((x + 0.055) / 1.055, 2.4);
    });
    return 0.2126 * r + 0.7152 * g + 0.0722 * b;
  };
  const over = (top, under) => [0, 1, 2].map((i) => top[i] * top[3] + under[i] * (1 - top[3]));
  // What's behind an element: its own and its ancestors' backgrounds, the nearest on top.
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
  for (const el of document.querySelectorAll("body *")) {
    if (el.closest("svg, .ptile, [disabled], [aria-disabled=true], [hidden]") || ["SCRIPT", "STYLE", "OPTION", "OPTGROUP", "BR"].includes(el.tagName)) continue;
    const text = [...el.childNodes].filter((n) => n.nodeType === 3 && n.textContent.trim()).map((n) => n.textContent.trim()).join(" ") || (["INPUT", "TEXTAREA"].includes(el.tagName) && el.type !== "color" ? el.value : "");
    if (!text) continue;
    const r = el.getBoundingClientRect();
    const st = getComputedStyle(el);
    if (r.width === 0 || r.height === 0 || st.visibility === "hidden" || r.bottom < 0 || r.top > innerHeight) continue;
    let faded = false;
    for (let e = el; e; e = e.parentElement) if (Number(getComputedStyle(e).opacity) < 1) faded = true;
    if (faded) continue;
    const color = parse(st.color);
    const bg = behind(el);
    if (!color || !bg || color[3] === 0) continue;
    const fg = over(color, bg);
    const [a, b] = [lum(fg), lum(bg)];
    const ratio = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    const px = parseFloat(st.fontSize);
    const large = px >= 24 || (px >= 18.66 && Number(st.fontWeight) >= 700);
    if (ratio < (large ? 3 : 4.5) - 0.005) {
      const name = el.tagName.toLowerCase() + (typeof el.className === "string" && el.className.trim() ? "." + el.className.trim().split(/\s+/).join(".") : "");
      const hex = (c) => "#" + c.map((x) => Math.round(x).toString(16).padStart(2, "0")).join("");
      out.push(name + ' "' + text.slice(0, 24) + '" ' + ratio.toFixed(2) + " (" + hex(fg) + " on " + hex(bg) + ")");
    }
  }
  return [...new Set(out)];
}

const VAR = (page, name) => page.evaluate((n) => document.documentElement.style.getPropertyValue(n), name);
const theme = (page) => page.evaluate(() => document.documentElement.dataset.theme);

async function main() {
  const { token, tower, phone, nova } = await seed();
  const browser = await playwright.chromium.launch();
  if (shots) fs.mkdirSync(shots, { recursive: true });
  const open = async (who, vw, vh, init) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, colorScheme: "dark" });
    await ctx.addCookies([{ name: "burrow_bubble", value: who, url: base }]);
    if (init) await ctx.addInitScript(init.fn, init.arg);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push("page error: " + e.message));
    return page;
  };
  // A view opens from the bar, or on a phone from Menu when it isn't pinned there.
  const toTab = async (page, id) => {
    const there = page.locator("[data-act=tab][data-tab=" + id + "]:visible");
    if (await there.count()) return there.first().click();
    await page.locator(".tabs [data-act=menu]:visible").click();
    await page.locator('.dr-go[data-id="' + id + '"]').click();
  };
  const toLook = async (page, q = "") => {
    await page.goto(base + "/app/" + q);
    await page.waitForSelector("[data-act=tab]");
    await toTab(page, "prefs");
    await page.locator("[data-act=page][data-page=look]").first().click();
    await page.waitForSelector(".lookprev");
  };
  const press = async (page, name) => {
    await page.getByRole("button", { name, exact: true }).first().click();
    await page.waitForTimeout(150);
  };
  const radio = async (page, group, name) => {
    await page.getByRole("radiogroup", { name: group, exact: true }).getByRole("radio", { name, exact: true }).click();
    await page.waitForTimeout(150);
  };

  // ---- 1. Palettes, an accent, its two colors, a surface and a tint ----
  const wide = await open(token, 1400, 900);
  await toLook(wide);
  expect("nothing chosen sets no colors", await VAR(wide, "--view"), "");
  expect("the preview shows the three colors", await wide.locator(".lookprev .lp-btn").count(), 4);
  await press(wide, "A Palette");
  await wide.getByRole("radio", { name: "Nord", exact: true }).click();
  expect("Nord's background", await VAR(wide, "--view"), "#2e3440");
  expect("Nord's accent", await VAR(wide, "--accent"), "#88c0d0");
  expect("Nord's secondary", await VAR(wide, "--blue"), "#81a1c1");
  expect("Nord is dark", await theme(wide), "dark");
  await wide.getByRole("radio", { name: "Gruvbox Light", exact: true }).click();
  expect("Gruvbox Light is light", await theme(wide), "light");
  expect("Gruvbox Light's background", await VAR(wide, "--view"), "#fbf1c7");

  await press(wide, "An Accent");
  await press(wide, "Dark");
  await radio(wide, "Accent", "Teal");
  expect("an accent alone keeps the look's own surfaces", await VAR(wide, "--view"), "");
  expect("the accent", await VAR(wide, "--accent"), "#1f9e9a");
  const made = await wide.evaluate(() => RivetLook.madeRoles("#1f9e9a"));
  expect("the secondary is made from the accent", await VAR(wide, "--blue"), made[0]);
  expect("the tertiary is made from the accent", await VAR(wide, "--yellow"), made[1]);
  await radio(wide, "Secondary", "Orange");
  expect("a chosen secondary", await VAR(wide, "--blue"), "#e66100");
  await radio(wide, "Secondary", "From the accent");
  expect("the secondary made again", await VAR(wide, "--blue"), made[0]);
  await radio(wide, "Surface", "Black");
  expect("a black surface", await VAR(wide, "--chrome"), "#000000");
  await wide.getByRole("switch", { name: "Tint the surface with the accent" }).click();
  await wide.waitForTimeout(150);
  expect("the surface tinted", await VAR(wide, "--chrome"), await wide.evaluate(() => RivetLook.mix("#000000", "#1f9e9a", 0.12)));
  await radio(wide, "Surface", "Default");
  expect("the usual surface tinted", await VAR(wide, "--chrome"), await wide.evaluate(() => RivetLook.mix("#303030", "#1f9e9a", 0.12)));
  await wide.getByRole("switch", { name: "Tint the surface with the accent" }).click();
  await wide.waitForTimeout(150);
  expect("the usual surface untinted is the look's own", await VAR(wide, "--chrome"), "");
  // Any color: a yellow that white text can't sit on, and that can't be read as text on white.
  await press(wide, "Light");
  await wide.getByLabel("Accent: any color").fill("#ffee00");
  await wide.waitForTimeout(200);
  expect("an accent of any color", await VAR(wide, "--accent"), "#ffee00");
  expect("text on a pale accent is dark", await wide.evaluate(() => RivetLook.ratio(document.documentElement.style.getPropertyValue("--on-accent"), "#ffee00") >= 4.5), true);
  expect("a pale accent is deepened where it's text", await wide.evaluate(() => RivetLook.ratio(document.documentElement.style.getPropertyValue("--link"), "#ffffff") >= 4.5), true);
  await radio(wide, "Surface", "Bright");
  expect("nothing unreadable with a pale accent on a bright surface", (await wide.evaluate(unreadable)).join("; "), "");
  await radio(wide, "Surface", "Default");
  await press(wide, "Auto");
  await radio(wide, "Accent", "Pink");

  // ---- 2. Follow your desktop, live, on a wide screen and a phone ----
  const small = await open(phone, 390, 844);
  await toLook(small);
  expect("no computer has sent colors: nothing to follow", await wide.getByRole("button", { name: /Follow .* Desktop/ }).count(), 0);
  const send = (who, colors) => call("PUT", "/api/v1/look/desktop", who, { colors });
  await send(tower, { accent: "#a3be8c", accent_fg: "#000000", window_bg: "#2e3440", window_fg: "#d8dee9", view_bg: "#272c36", view_fg: "#d8dee9", headerbar_bg: "#2e3440", popover_bg: "#3b4252", secondary: "#81a1c1", tertiary: "#ebcb8b" });
  for (const [page, name] of [[wide, "wide"], [small, "phone"]]) {
    await page.getByRole("button", { name: "Follow Tower’s Desktop", exact: true }).waitFor({ timeout: 5000 });
    expect(name + ": the computer is offered once it has sent colors, with no reload", await page.getByRole("button", { name: "Follow Tower’s Desktop", exact: true }).count(), 1);
  }
  expect("following is off until chosen", await VAR(wide, "--view"), "");
  await press(wide, "Follow Tower’s Desktop");
  expect("the desktop's background", await VAR(wide, "--view"), "#272c36");
  expect("the desktop's accent", await VAR(wide, "--accent"), "#a3be8c");
  expect("the desktop's tertiary", await VAR(wide, "--yellow"), "#ebcb8b");
  // The phone wears the person's look, so it follows the same desktop.
  await small.waitForFunction(() => document.documentElement.style.getPropertyValue("--view") === "#272c36", null, { timeout: 30000 }).catch(() => {});
  expect("the phone follows it too", await VAR(small, "--view"), "#272c36");
  // The wallpaper changes: a light scheme now.
  await send(tower, { accent: "#8839ef", window_bg: "#e6e9ef", window_fg: "#4c4f69", view_bg: "#eff1f5", view_fg: "#4c4f69", headerbar_bg: "#dce0e8", secondary: "#1e66f5", tertiary: "#df8e1d" });
  for (const [page, name] of [[wide, "wide"], [small, "phone"]]) {
    await page.waitForFunction(() => document.documentElement.style.getPropertyValue("--view") === "#eff1f5", null, { timeout: 30000 }).catch(() => {});
    expect(name + ": a new wallpaper's colors arrive with no reload", await VAR(page, "--view"), "#eff1f5");
    expect(name + ": and its light or dark", await theme(page), "light");
    expect(name + ": nothing unreadable in the desktop's colors", (await page.evaluate(unreadable)).join("; "), "");
  }
  if (shots) {
    await wide.screenshot({ path: path.join(shots, "follow-desktop-wide.png") });
    await small.screenshot({ path: path.join(shots, "follow-desktop-phone.png") });
  }
  // The colors are there before the page draws after a reload, and the laptop's own aren't offered until it sends some.
  await toLook(wide);
  expect("followed again after a reload", await VAR(wide, "--view"), "#eff1f5");
  await send(token, { accent: "#ff79c6", view_bg: "#282a36", view_fg: "#f8f8f2" });
  await wide.getByRole("button", { name: "Follow Laptop’s Desktop", exact: true }).waitFor({ timeout: 5000 });
  expect("with two computers, each is offered", await wide.getByRole("button", { name: /Follow .* Desktop/ }).count(), 2);
  expect("and the one followed stays followed", await VAR(wide, "--view"), "#eff1f5");

  // ---- 3. The person's look, and a device with its own ----
  // Another device's change carries a clock a few seconds ahead of the laptop's, as a clock
  // known only to the second can. The laptop's change after it is the later one, and is kept.
  const held = (await call("POST", "/api/v1/settings/rivet-cloud-web/changes", tower, { since: 0, changes: [] })).changes.find((c) => c.key === "look");
  const ahead = String(Date.now() + 4000).padStart(13, "0") + ".0000.ahead";
  expect("a change with a later clock is taken", (await call("POST", "/api/v1/settings/rivet-cloud-web/changes", tower, { since: 0, changes: [{ key: "look", value: held.value, clock: ahead }] })).taken, 1);
  await press(wide, "A Palette");
  await wide.getByRole("radio", { name: "Dracula", exact: true }).click();
  await small.waitForFunction(() => document.documentElement.style.getPropertyValue("--view") === "#282a36", null, { timeout: 30000 }).catch(() => {});
  expect("a palette chosen on the laptop shows on the phone", await VAR(small, "--view"), "#282a36");
  await small.getByRole("switch", { name: "Keep this device’s look to itself" }).click();
  await small.waitForTimeout(200);
  await small.getByRole("button", { name: "A Palette", exact: true }).click();
  await small.getByRole("radio", { name: "Tokyo Night", exact: true }).click();
  await wide.waitForTimeout(800);
  expect("the phone's own look", await VAR(small, "--view"), "#1a1b26");
  expect("stays off the laptop", await VAR(wide, "--view"), "#282a36");
  await wide.getByRole("radio", { name: "Kanagawa", exact: true }).click();
  await small.waitForTimeout(800);
  expect("and the laptop's change stays off the phone", await VAR(small, "--view"), "#1a1b26");
  await small.getByRole("switch", { name: "Keep this device’s look to itself" }).click();
  await small.waitForFunction(() => document.documentElement.style.getPropertyValue("--view") === "#1f1f28", null, { timeout: 30000 }).catch(() => {});
  expect("turned off, the phone takes the person's look", await VAR(small, "--view"), "#1f1f28");

  // ---- 3b. Look's other options: each one's effect, and that it reaches the phone ----
  const data = (page, k) => page.evaluate((k) => document.documentElement.dataset[k] || "", k);
  const css = (page, sel, prop) => page.evaluate(([sel, prop]) => getComputedStyle(document.querySelector(sel))[prop], [sel, prop]);
  // What's kept of the options, in one order.
  const kept = (page) => page.evaluate(() => { const o = JSON.parse(localStorage.getItem("burrow-bubble-options") || "null"); return o ? JSON.stringify(Object.keys(o).sort().map((k) => [k, o[k]])) : ""; });
  expect("no option chosen: nothing kept", await kept(wide), "");
  expect("no option chosen: no attribute", (await wide.evaluate(() => Object.keys(document.documentElement.dataset).sort().join(","))), "look,theme");
  expect("no option chosen: the usual text size", await css(wide, "body", "fontSize"), "15px");
  await press(wide, "Compact");
  expect("Compact rows", await data(wide, "density"), "compact");
  expect("Compact rows are shorter", await css(wide, ".setrow", "minHeight"), "42px");
  await press(wide, "Larger");
  expect("Larger text", await css(wide, "body", "fontSize"), "18px");
  await press(wide, "This Device’s");
  expect("this device's font", /^system-ui/.test(await css(wide, "body", "fontFamily")), true);
  await press(wide, "Serif");
  expect("notes in a serif", await data(wide, "noteFont"), "serif");
  await press(wide, "Narrow");
  expect("a narrow reading width", await data(wide, "width"), "narrow");
  await wide.getByRole("slider", { name: "Corners" }).fill("0");
  await wide.waitForTimeout(150);
  expect("square corners", await css(wide, ".boxed", "borderTopLeftRadius"), "0px");
  expect("your messages in the accent until it's chosen", (await css(wide, ".lp-talk .ln.me .bub", "backgroundColor")) !== "rgb(224, 122, 171)", true);
  await press(wide, "Rivet’s Color");
  expect("your messages in Nova's pink", await css(wide, ".lp-talk .ln.me .bub", "backgroundColor"), "rgb(224, 122, 171)");
  expect("in ink, which reads on it", await css(wide, ".lp-talk .ln.me .bub", "color"), "rgb(36, 18, 27)");
  await press(wide, "Flat");
  expect("flat chat has no bubble", await css(wide, ".lp-talk .ln.me .bub", "backgroundColor"), "rgba(0, 0, 0, 0)");
  await press(wide, "Initials");
  expect("a face as an initial", await wide.locator(".lp-talk .face.ini text").textContent(), "N");
  await press(wide, "Dots");
  expect("dots behind Home", await data(wide, "pattern"), "dots");
  await wide.getByRole("switch", { name: "Reduce motion" }).click();
  await wide.waitForTimeout(150);
  expect("motion off", await wide.evaluate(() => RivetLook.still()), true);
  await press(wide, "Retro");
  await press(wide, "Loud");
  expect("Retro, Loud", await data(wide, "retro"), "loud");
  expect("Loud's outline is the ink line", await VAR(wide, "--outline"), await VAR(wide, "--ink-line"));
  await small.waitForFunction(() => document.documentElement.dataset.retro === "loud", null, { timeout: 30000 }).catch(() => {});
  expect("every option reaches the phone", await kept(small), await kept(wide));
  expect("and shows there", await small.evaluate(() => { const d = document.documentElement.dataset; return [d.density, d.size, d.font, d.noteFont, d.width, d.chat, d.faces, d.pattern, d.motion, d.retro].join(" "); }), "compact xl system serif narrow flat initials dots reduce loud");
  expect("the phone fits its width with larger text", await small.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await press(wide, "Modern");
  expect("Loud is Retro's alone", await data(wide, "retro"), "");
  // Light and dark at set times: dark from an hour ago, then light from an hour ago.
  await press(wide, "An Accent");
  await press(wide, "Schedule");
  const hm = (h) => String((new Date().getHours() + h + 24) % 24).padStart(2, "0") + ":00";
  const setTime = async (label, value) => {
    await wide.getByLabel(label, { exact: true }).fill(value);
    await wide.getByLabel(label, { exact: true }).dispatchEvent("change");
    await wide.waitForTimeout(200);
  };
  await setTime("Light from", hm(2));
  await setTime("Dark from", hm(-1));
  expect("on a schedule, dark in its hours", await theme(wide), "dark");
  await setTime("Light from", hm(-1));
  await setTime("Dark from", hm(2));
  expect("and light in its hours", await theme(wide), "light");
  await press(wide, "Auto");
  // Choosing the usual again forgets the option.
  for (const name of ["Comfortable", "Default", "Rivet’s", "As the App", "Medium", "Bubbles", "Accent", "Pictures", "Plain"]) await press(wide, name);
  await wide.getByRole("slider", { name: "Corners" }).fill("1");
  await wide.getByRole("switch", { name: "Reduce motion" }).click();
  await wide.waitForTimeout(200);
  expect("the usual choices keep nothing", (await kept(wide)).replace(/\["(light|dark)_at","[0-9:]+"\],?/g, ""), '[["retro","loud"]]');
  await wide.context().close();
  await small.context().close();

  // ---- 4. Text reads: the chat, Todos, Notes and Look, in several palettes and both looks ----
  const schemes = JSON.parse(fs.readFileSync(path.join(here, "look-vectors.json"), "utf8")).schemes;
  const looks = [];
  for (const name of ["Nord", "Dracula", "Gruvbox Light", "Solarized Light", "Catppuccin Latte", "Tokyo Night", "Rivet", "High Contrast Light"]) looks.push([name, { source: "palette", palette: schemes.find((s) => s.name === name) }]);
  looks.push(["accent teal on black", { source: "accent", accent: "#1f9e9a", surface_dark: "#000000" }, "dark"]);
  looks.push(["accent yellow tinted", { source: "accent", accent: "#e5a50a", tint: true, secondary: "#9141ac" }, "light"]);
  // A computer's desktop, as sparse as a theme generator may leave it.
  await call("PUT", "/api/v1/look/desktop", tower, { colors: { accent: "#f5a97f", window_bg: "#1e2030", window_fg: "#cad3f5", view_bg: "#24273a" } });
  const towerId = (await call("GET", "/api/v1/look/desktops", token)).desktops.find((d) => d.name === "Tower").device;
  looks.push(["a desktop", { source: "desktop", desktop: towerId }]);
  for (const [vw, vh, size] of [[1400, 900, "wide"], [390, 844, "phone"]]) {
    for (const style of ["modern", "retro"]) {
      for (const [name, colors, mode] of looks) {
        const page = await open(token, vw, vh, {
          fn: ([colors, style, mode]) => {
            localStorage.setItem("burrow-bubble-look-own", "true");
            localStorage.setItem("burrow-bubble-colors", JSON.stringify(colors));
            localStorage.setItem("burrow-bubble-look", style);
            if (mode) localStorage.setItem("burrow-bubble-theme", mode);
          },
          arg: [colors, style, mode || ""],
        });
        const tag = size + " " + style + " " + name;
        const see = async (view) => {
          await page.waitForTimeout(350);
          checked++;
          const bad = await page.evaluate(unreadable);
          if (bad.length) failures.push(tag + " " + view + ": text under AA\n    " + bad.join("\n    "));
          if (shots) await page.screenshot({ path: path.join(shots, (view + "-" + name + "-" + style + "-" + size).toLowerCase().replace(/[^a-z0-9]+/g, "-") + ".png") });
        };
        const tab = async (id) => {
          await page.goto(base + "/app/");
          await page.waitForSelector("[data-act=tab]");
          await toTab(page, id);
          await page.waitForTimeout(300);
        };
        await tab("home");
        await see("home");
        await tab("rivets");
        await page.locator("[data-act=open][data-conv='chat:" + nova + "']").first().click();
        await see("chat");
        await tab("todos");
        await see("todos");
        await tab("notes");
        await page.locator("[data-act=note]").first().click();
        await see("notes");
        await tab("prefs");
        await page.locator("[data-act=page][data-page=look]").first().click();
        await page.waitForSelector(".lookprev");
        await see("look");
        expect(tag + ": the page fits its width", await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
        await page.context().close();
      }
    }
  }

  // ---- 5. Look's options: text still reads and pages still fit, each alone and all together ----
  // In a palette's colors, as the walk above: Nord unless a set names another.
  const gruvbox = { source: "palette", palette: schemes.find((s) => s.name === "Gruvbox Light") };
  const nord = { source: "palette", palette: schemes.find((s) => s.name === "Nord") };
  const sets = [
    // [name, options, style, the view that shows it, colors]
    ["nothing chosen", {}, "modern", "all"],
    ["rows compact", { density: "compact" }, "modern", "todos"],
    ["text small", { size: "s" }, "modern", "notes"],
    ["text larger", { size: "xl" }, "modern", "notes"],
    ["font this device", { font: "system" }, "modern", "chat"],
    ["notes mono", { note_font: "mono" }, "modern", "notes"],
    ["notes serif", { note_font: "serif" }, "modern", "notes"],
    ["width narrow", { width: "narrow" }, "modern", "notes"],
    ["width full", { width: "full" }, "modern", "chat"],
    ["corners square", { round: 0 }, "modern", "look"],
    ["corners round", { round: 2 }, "modern", "look"],
    ["retro calm", {}, "retro", "todos"],
    ["retro loud", { retro: "loud" }, "retro", "todos"],
    ["retro loud home", { retro: "loud" }, "retro", "home", gruvbox],
    ["chat flat", { chat: "flat" }, "modern", "chat"],
    ["faces initials", { faces: "initials" }, "modern", "chat"],
    ["bubbles rivet", { bubbles: "rivet" }, "modern", "chat"],
    ["bubbles rivet retro", { bubbles: "rivet" }, "retro", "chat", gruvbox],
    ["home rays", { pattern: "rays" }, "modern", "home"],
    ["home dots", { pattern: "dots" }, "retro", "home", gruvbox],
    ["all together", { density: "compact", size: "xl", font: "system", note_font: "serif", width: "narrow", round: 2, retro: "loud", chat: "flat", faces: "initials", pattern: "dots", motion: "reduce" }, "retro", "all"],
    ["all together light", { density: "compact", size: "s", note_font: "mono", width: "full", round: 0, retro: "loud", chat: "flat", faces: "initials", pattern: "rays", motion: "reduce" }, "retro", "all", gruvbox],
    ["all together modern", { density: "compact", size: "xl", font: "system", note_font: "serif", width: "narrow", round: 2, chat: "flat", faces: "initials", pattern: "rays" }, "modern", "all", gruvbox],
  ];
  const usual = {};
  const optShots = shots && path.join(shots, "options");
  if (optShots) fs.mkdirSync(optShots, { recursive: true });
  for (const [vw, vh, size] of [[1400, 900, "wide"], [390, 844, "phone"]]) {
    for (const [name, options, style, view, colors] of sets) {
      const page = await open(token, vw, vh, {
        fn: ([options, style, colors]) => {
          localStorage.setItem("burrow-bubble-look-own", "true");
          localStorage.setItem("burrow-bubble-look", style);
          localStorage.setItem("burrow-bubble-options", JSON.stringify(options));
          if (colors) localStorage.setItem("burrow-bubble-colors", JSON.stringify(colors));
        },
        arg: [options, style, colors || nord],
      });
      const tag = size + " " + name;
      const go = {
        home: () => toTab(page, "home"),
        chat: async () => (await toTab(page, "rivets"), await page.locator("[data-act=open][data-conv='chat:" + nova + "']").first().click()),
        todos: () => toTab(page, "todos"),
        notes: async () => (await toTab(page, "notes"), await page.locator("[data-act=note]").first().click()),
        look: async () => (await toTab(page, "prefs"), await page.locator("[data-act=page][data-page=look]").first().click(), await page.waitForSelector(".lookprev")),
      };
      for (const v of view === "all" ? Object.keys(go) : [view]) {
        await page.goto(base + "/app/");
        await page.waitForSelector("[data-act=tab]");
        await go[v]();
        await page.waitForTimeout(450);
        // Your messages in a Rivet's chat take its color, with text that reads on it.
        if (options.bubbles === "rivet" && v === "chat") {
          const mine = await page.evaluate(() => { const c = document.querySelector(".conv[data-mine]"), b = document.querySelector(".conv[data-mine] .ln.me .bub"); return c && b ? [getComputedStyle(b).backgroundColor, c.dataset.mine] : null; });
          checked++;
          if (!mine) failures.push(tag + " chat: no message of yours in the Rivet's color");
          else expect(tag + " chat: your message in the Rivet's color", mine[0], "rgb(" + [1, 3, 5].map((i) => parseInt(mine[1].slice(i, i + 2), 16)).join(", ") + ")");
        }
        checked++;
        const bad = await page.evaluate(unreadable);
        if (bad.length) failures.push(tag + " " + v + ": text under AA\n    " + bad.join("\n    "));
        // No wider than with nothing chosen (the first set), which is the width to keep to.
        const across = await page.evaluate(() => Math.max(document.documentElement.scrollWidth, innerWidth));
        if (name === "nothing chosen") usual[size + v] = across;
        else expect(tag + " " + v + ": no wider than with nothing chosen", across <= usual[size + v], true);
        if (optShots) await page.screenshot({ path: path.join(optShots, (name + "-" + v + "-" + size).toLowerCase().replace(/[^a-z0-9]+/g, "-") + ".png") });
      }
      await page.context().close();
    }
  }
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
    console.log("look: " + checked + " checks passed.");
  })
  .catch((e) => {
    stop();
    console.error(e);
    process.exit(1);
  });
