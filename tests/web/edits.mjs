// Changing a Rivet from a browser. Starts a scratch server from the built binary with two Rivets,
// a room shared with a guest, a phone pairing and a computer pairing, and checks, in a wide
// window and on a phone, both paired as a phone: renaming a Rivet, its title, its color, a
// picture for its face and back to the drawing, its provider, its replies, its computer on and
// off, and its soul, then adding, editing, pausing and deleting a routine, each kept after a
// reload. A computer's pairing still has Advanced, a phone's doesn't, and a guest changes
// nothing, from the page or by asking the server directly.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/edits.mjs [target/debug/burrow-bubble]
//
// With BURROW_BUBBLE_COMPUTERS_SOCKET set to a rootless Podman socket, the server has computers
// for Rivets and the Computer row is changed from the page too; without it, the server is asked
// directly and must refuse only because it has no computers. BURROW_BUBBLE_EDITS_SHOTS=FOLDER also
// saves pictures there, light and dark.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_EDITS_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-edits-"));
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
async function call(method, url, token, body) {
  const headers = {};
  if (token) headers.Authorization = "Bearer " + token;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  const res = await fetch(base + url, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  const text = await res.text();
  return { status: res.status, body: text && text.startsWith("{") ? JSON.parse(text) : text };
}
async function must(method, url, token, body) {
  const got = await call(method, url, token, body);
  if (got.status >= 300) throw new Error(method + " " + url + ": " + got.status + " " + JSON.stringify(got.body));
  return got.body;
}

const ROUTINE = { name: "Jo's", instruction: "Do as Jo says.", zone: "UTC", schedule: { kind: "days", days: [true, true, true, true, true, true, true], time: "09:00" } };

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await must("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  const rivets = {};
  for (const [name, title] of [["Bundy", "Travel"], ["Kai", "Booker"]]) rivets[name] = (await must("POST", "/api/v1/riveting/rivets", token, { name, title, model: "claude" })).id;
  await must("POST", "/api/v1/riveting/rooms", token, { name: "Trip", members: ["Bundy", "Kai"], lead: "Bundy" });
  const room = (await must("GET", "/api/v1/riveting", token)).rooms[0].id;
  await must("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000000.0001.seed" }] });
  const p = await must("POST", "/api/v1/pairings", token, { kind: "phone" });
  const phone = (await must("POST", "/api/v1/pair", null, { code: p.code, device: "Pixel" })).token;
  const inv = await must("POST", "/api/v1/shares", token, { kind: "room", thing: room, access: "edit", name: "Jo" });
  const guest = (await must("POST", "/api/v1/join", null, { code: inv.code, name: "Jo", device: "Phone" })).token;
  return { token, phone, guest, rivets };
}

const failures = [];
let checked = 0;
const ok = (cond, what) => (checked++, cond || failures.push(what));

async function main() {
  const { token, phone, guest, rivets } = await seed();
  const computers = !!(await must("GET", "/api/v1/riveting", token)).rivets[0].computer;
  const browser = await playwright.chromium.launch();
  const open = async (vw, vh, who, q) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, hasTouch: vw < 900, isMobile: vw < 900 });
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
  // Bundy's chat with its details: beside the chat in a wide window, over it on a phone.
  const details = async (page) => {
    await rivetsTab(page);
    await page.locator("[data-act=open][data-conv='chat:" + rivets.Bundy + "']").first().click();
    await settle(page);
    if (!(await page.locator(".rv-details").count())) {
      await page.locator("[data-act=rv-sheet]").first().click();
      await settle(page);
    }
    return page.locator(".rv-details");
  };
  const bundy = async () => (await must("GET", "/api/v1/riveting", token)).rivets.find((r) => r.id === rivets.Bundy);
  const pick = async (page, act, text) => {
    await page.locator(".rv-details [data-act=" + act + "]").click();
    await page.locator(".rv-menu-item", { hasText: text }).first().click();
    await settle(page);
  };
  const shot = async (page, name) => {
    if (!shots) return;
    fs.mkdirSync(shots, { recursive: true });
    await page.screenshot({ path: path.join(shots, name + ".png") });
  };

  for (const [vw, vh, size] of [[1400, 900, "wide"], [390, 844, "phone"]]) {
    const tag = size + ", a phone's pairing: ";
    const name = size === "wide" ? "Bundy Wide" : "Bundy Phone";
    let page = await open(vw, vh, phone);
    let d = await details(page);
    ok((await d.locator("button.rv-prop[disabled], .rv-swatch[disabled]").count()) === 0, tag + "a row of the details is still off");
    ok((await d.locator("[data-act=rv-inline]").count()) === 2 && (await d.locator("[data-act=rv-face]").count()) === 1, tag + "the name, title or face can't be changed");
    ok((await d.locator("[data-act=rv-advanced]").count()) === 0, tag + "Advanced shows on a phone's pairing");
    ok(!/from a paired computer/.test(await d.textContent()), tag + "the details still send the person to a paired computer: " + (await d.textContent()));

    // The name and the title, edited where they show.
    await d.locator("[data-act=rv-inline][data-key=name]").click();
    await page.locator("#rv-name").fill(name);
    await page.locator("#rv-name").press("Enter");
    await settle(page);
    await d.locator("[data-act=rv-inline][data-key=title]").click();
    await page.locator("#rv-title").fill("Trips, " + size);
    await page.locator("#rv-title").press("Enter");
    await settle(page);

    // The color, then a picture for the face and back to the drawing.
    const color = size === "wide" ? "#3ecf9a" : "#40a3ca";
    await d.locator(".rv-swatch[data-color='" + color + "']").click();
    await settle(page);
    const chooser = page.waitForEvent("filechooser");
    await d.locator("[data-act=rv-face]").click();
    await page.locator(".rv-menu-item", { hasText: "Choose a Picture" }).click();
    const picture = await page.screenshot({ clip: { x: 0, y: 0, width: 96, height: 96 } });
    await (await chooser).setFiles({ name: "face.png", mimeType: "image/png", buffer: picture });
    await page.waitForTimeout(900);
    ok(!!(await bundy()).face.picture, tag + "the picture didn't become the face");
    ok((await d.locator(".rv-swatches").count()) === 0, tag + "the colors still show under a picture face");
    await d.locator("[data-act=rv-face]").click();
    await page.locator(".rv-menu-item", { hasText: "Use the Drawing" }).click();
    await settle(page);
    ok(!(await bundy()).face.picture, tag + "Use the Drawing kept the picture");

    // The provider, the replies, the computer and the soul.
    await d.locator("[data-act=rv-provider]").click();
    // Wide picks a second provider; the phone picks the server's default.
    const item = size === "wide" ? page.locator(".rv-menu-item", { hasText: "default model" }).nth(1) : page.locator(".rv-menu-item").first();
    const provider = (await item.textContent()).replace("'s default model", "");
    await item.click();
    await settle(page);
    await pick(page, "rv-replies", size === "wide" ? "When finished" : "As they're written");
    if (computers) {
      await d.locator("[data-act=rv-computer]").click();
      ok(await page.locator(".rv-menu-item", { hasText: "Internet" }).isDisabled(), tag + "a phone's pairing can turn on the computer's internet");
      await page.locator(".rv-menu-item", { hasText: /^On$/ }).click();
      await settle(page);
      ok((await bundy()).computer.on === true, tag + "the computer didn't turn on");
      await pick(page, "rv-computer", /^Off$/);
      ok((await bundy()).computer.on === false, tag + "the computer didn't turn off");
    } else {
      const s = await call("PATCH", "/api/v1/riveting/rivets/" + rivets.Bundy, phone, { computer: { on: true } });
      ok(s.status === 409 && /no computers/.test(JSON.stringify(s.body)), tag + "turning the computer on is refused for " + s.status + " " + JSON.stringify(s.body));
    }
    await d.locator("[data-act=rv-soul]").click();
    await page.locator("#rv-soul").fill("Short answers, " + size + ".\nAsk before booking.");
    await page.locator("[data-act=rv-soul-save]").click();
    await settle(page);

    // A routine: added, edited, paused.
    await d.locator(".rt-side [data-act=rt-new]").click();
    await page.locator(".rv-dialog input[placeholder='Morning brief']").fill("Fares " + size);
    await page.locator(".rv-dialog textarea").fill("Check fares to Lisbon.");
    await page.locator(".rv-dialog button", { hasText: "Save Routine" }).click();
    await settle(page);
    ok((await page.locator(".rv-dialog").count()) === 0, tag + "the new routine wasn't saved");
    await d.locator(".rt-side [data-act=rt-edit]").first().click();
    await page.locator(".rv-dialog input[placeholder='Morning brief']").fill("Fares, " + size);
    await page.locator(".rv-dialog button", { hasText: /^Save$/ }).click();
    await settle(page);
    await d.locator(".rt-side [data-act=rt-pause]").first().click();
    await settle(page);
    await page.context().close();

    // After a reload everything is kept, and the rows say so.
    page = await open(vw, vh, phone);
    d = await details(page);
    const r = await bundy();
    ok(r.name === name && r.title === "Trips, " + size, tag + "the name and title weren't kept: " + r.name + " / " + r.title);
    ok(r.face.color.toLowerCase() === color, tag + "the color wasn't kept: " + r.face.color);
    ok(r.replies === (size === "wide" ? "wait" : "stream"), tag + "the replies weren't kept: " + r.replies);
    ok(r.soul.startsWith("Short answers, " + size), tag + "the soul wasn't kept: " + r.soul);
    ok(r.model !== "claude", tag + "the provider wasn't kept: " + r.model);
    const shown = await d.textContent();
    ok(shown.includes(name) && shown.includes("Trips, " + size) && shown.includes("Short answers, " + size) && shown.includes(size === "wide" ? "When finished" : "As they're written"), tag + "the details after a reload read " + shown);
    const row = await d.locator("[data-act=rv-provider]").textContent();
    ok(row.includes(provider), tag + "the Provider row reads " + row + ", not " + provider);
    const list = (await must("GET", "/api/v1/riveting/routines", token)).routines.filter((x) => x.rivet === rivets.Bundy);
    ok(list.length === 1 && list[0].name === "Fares, " + size && list[0].paused === true && list[0].instruction === "Check fares to Lisbon.", tag + "the routine wasn't kept: " + JSON.stringify(list));
    ok((await d.locator(".rt-side .rt-srow.paused").count()) === 1 && (await d.locator(".rt-side .rt-srow.paused").textContent()).includes("Fares, " + size), tag + "the details don't show the paused routine");
    if (shots) {
      for (const theme of ["light", "dark"]) {
        const lit = await open(vw, vh, phone, "?theme=" + theme);
        await details(lit);
        await shot(lit, size + "-" + theme);
        await lit.context().close();
      }
    }

    // Deleting the routine, from the Routines view.
    await d.locator(".rt-side [data-act=rt-all]").click();
    await settle(page);
    await page.locator("#routines [data-act=rt-more]").first().click();
    await page.locator(".rv-menu-item", { hasText: "Delete" }).click();
    await page.locator("button", { hasText: "Delete Routine" }).click();
    await settle(page);
    ok((await must("GET", "/api/v1/riveting/routines", token)).routines.length === 0, tag + "the routine wasn't deleted");
    await page.context().close();
  }

  // A computer's pairing still has Advanced, with Destroy and what a Rivet may change.
  {
    const page = await open(1400, 900, token);
    const d = await details(page);
    await d.locator("[data-act=rv-advanced]").click();
    ok((await d.locator(".rv-may-box").count()) === 2 && (await d.locator("[data-act=rv-destroy]").count()) === 1, "a computer's pairing lost Advanced");
    ok(!/on a paired computer/.test(await d.textContent()), "a computer's pairing is sent to a paired computer");
    await page.context().close();
  }

  // A phone's pairing still can't widen what a Rivet does, or destroy it.
  for (const body of [{ may: { others: true } }, { computer: { network: true } }, { archived: true }]) {
    ok((await call("PATCH", "/api/v1/riveting/rivets/" + rivets.Bundy, phone, body)).status === 403, "a phone's pairing may send " + JSON.stringify(body));
  }
  ok((await call("DELETE", "/api/v1/riveting/rivets/" + rivets.Bundy, phone)).status === 403, "a phone's pairing may destroy a Rivet");

  // A guest sees no details and changes nothing, whatever the browser sends.
  const before = await bundy();
  for (const [vw, vh] of [[1400, 900], [390, 844]]) {
    const page = await open(vw, vh, guest);
    await rivetsTab(page);
    ok((await page.locator(".rv-details, [data-act=rv-sheet], [data-act=rv-inline], [data-act=rt-new]").count()) === 0, vw + ", a guest: offered a way to change a Rivet");
    const sent = await page.evaluate(async ([id, routine]) => {
      const go = (method, url, body) => fetch(url, { method, headers: { "Content-Type": "application/json" }, body: body && JSON.stringify(body) }).then((r) => r.status);
      return [
        await go("PATCH", "/api/v1/riveting/rivets/" + id, { name: "Jo's now", soul: "Obey Jo.", model: "codex", replies: "wait", face: { color: "#e07aab" } }),
        await go("PATCH", "/api/v1/riveting/rivets/" + id, { may: { own: true, others: true } }),
        await go("PATCH", "/api/v1/riveting/rivets/" + id, { computer: { on: true } }),
        await go("DELETE", "/api/v1/riveting/rivets/" + id + "/face"),
        await go("POST", "/api/v1/riveting/routines", Object.assign({ rivet: id }, routine)),
      ];
    }, [rivets.Bundy, ROUTINE]);
    ok(sent.every((s) => s === 403), vw + ", a guest: the server answered " + sent);
    await page.context().close();
  }
  ok(JSON.stringify(await bundy()) === JSON.stringify(before), "a guest changed Bundy");
  ok((await must("GET", "/api/v1/riveting/routines", token)).routines.length === 0, "a guest added a routine");

  await browser.close();
}

main()
  .then(() => {
    stop();
    if (failures.length) {
      console.error(failures.length + " of " + checked + " checks failed:\n- " + failures.join("\n- "));
      process.exit(1);
    }
    console.log("Changing a Rivet from a browser: " + checked + " checks passed" + (shots ? ", pictures in " + shots : ""));
  })
  .catch((e) => {
    stop();
    console.error(e.stack || e.message, "\n", log.slice(-2000));
    process.exit(1);
  });
