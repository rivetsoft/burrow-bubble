// "Remind me in 10 minutes" from a phone. Starts a scratch server from the built binary with a
// stand-in provider whose Rivet answers with a routine block for "in 10 minutes", opens the
// chat in a browser set to Detroit's time zone and a 12-hour clock, and checks the server took
// both from the browser, set the reminder with no card, and shows the line saying when, which
// opens the reminder in Routines. Phone size and wide, light and dark.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/reminders.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_REMINDERS_SHOTS=FOLDER also saves pictures there.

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
const fake = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../../../crates/rivet-engine/tests/fake.py");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-reminders-"));
const shots = process.env.BURROW_BUBBLE_REMINDERS_SHOTS || "";
const port = await freePort();
const base = "http://127.0.0.1:" + port;
const ZONE = "America/Detroit";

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

// The stand-in provider, which stays up between turns as the real one does: every reply sets a
// reminder ten minutes on.
function reminds(name) {
  const reply = "Will do, in 10 minutes.\n```routine\nname: " + name + "\nwhen: in 10 minutes\ndo: Remind Sam to check their mail.\n```";
  const file = path.join(data, "tools/bin/claude");
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, "#!/bin/sh\nexport RIVET_ENGINE_FAKE_REPLY='" + reply + "'\nexec python3 '" + fake + "' claude talk \"$@\"\n", { mode: 0o755 });
}

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await must("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  // One Rivet for each picture, so each chat shows one reminder.
  const rivets = [];
  for (const name of ["Nova", "Ada", "Milo", "Kai"]) rivets.push((await must("POST", "/api/v1/riveting/rivets", token, { name, title: "Errands", model: "claude" })).id);
  await must("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000000.0001.seed" }] });
  const p = await must("POST", "/api/v1/pairings", token, { kind: "phone" });
  const phone = (await must("POST", "/api/v1/pair", null, { code: p.code, device: "Pixel" })).token;
  return { token, phone, rivets };
}

const failures = [];
let checked = 0;
const ok = (cond, what) => {
  checked++;
  if (!cond) failures.push(what);
};

// The time a reminder ten minutes from `ms` is set for, as the line says it on a 12-hour clock.
function line(at, name) {
  const fmt = (o) => new Intl.DateTimeFormat("en-US", { timeZone: ZONE, ...o }).format(new Date(at * 1000));
  const day = fmt({ dateStyle: "short" }) === new Intl.DateTimeFormat("en-US", { timeZone: ZONE, dateStyle: "short" }).format(new Date()) ? "today" : "tomorrow";
  return "Reminder set for " + day + " at " + fmt({ hour: "numeric", minute: "2-digit" }) + ": " + name;
}

async function main() {
  const { token, phone, rivets } = await seed();
  let nova;
  const browser = await playwright.chromium.launch();
  const open = async (vw, vh, who, scheme) => {
    // Opens the chat of the Rivet in `nova`.
    const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, hasTouch: vw < 900, isMobile: vw < 900, colorScheme: scheme, timezoneId: ZONE, locale: "en-US" });
    await ctx.addCookies([{ name: "burrow_bubble", value: who, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + "/app/");
    await page.waitForSelector("[data-act=tab], [data-act=menu]");
    await page.waitForTimeout(300);
    if (!(await page.locator("[data-act=tab][data-tab=rivets]:visible").count())) {
      await page.locator(".tabs [data-act=menu]").click();
      await page.locator('.dr-go[data-id="rivets"]').click();
    } else await page.locator("[data-act=tab][data-tab=rivets]:visible").first().click();
    await page.waitForTimeout(450);
    await page.locator("[data-act=open][data-conv='chat:" + nova + "']").first().click();
    await page.waitForTimeout(450);
    return page;
  };
  const routines = async () => await must("GET", "/api/v1/riveting/routines", token);

  // Every reply sets the same reminder, in its own Rivet's chat.
  const name = "Check my mail";
  reminds(name);
  for (const [vw, vh, who, size] of [[390, 844, phone, "phone"], [1400, 900, token, "wide"]]) {
    for (const scheme of ["light", "dark"]) {
      nova = rivets.shift();
      const had = (await routines()).routines.length;
      const page = await open(vw, vh, who, scheme);
      const ov = await must("GET", "/api/v1/riveting", token);
      ok(ov.zone === ZONE && ov.hours === 12, size + " " + scheme + ": the browser didn't tell the server its zone and clock: " + ov.zone + " " + ov.hours);
      await must("POST", "/api/v1/riveting/chats/chat:" + nova + "/messages", who, { text: "Remind me in 10 minutes to check my mail" });
      let r = null;
      for (let i = 0; i < 100 && !r; i++) {
        const list = (await routines()).routines;
        r = list.length > had ? list[list.length - 1] : null;
        if (!r) await sleep(100);
      }
      ok(r && r.set_by_rivet && r.zone === ZONE && r.schedule.kind === "once", size + " " + scheme + ": no reminder was set: " + JSON.stringify(r));
      ok(!(await routines()).proposals.length, size + " " + scheme + ": a card waits for a reminder that was set");
      if (!r) {
        failures.push(JSON.stringify((await must("GET", "/api/v1/riveting/chats/chat:" + nova + "/lines?from=0", token)).lines.map((l) => [l.line.speaker, l.line.state, l.line.text])));
        continue;
      }
      const want = line(r.next, name);
      const chip = page.locator(".rt-runline button", { hasText: name }).last();
      await chip.waitFor({ timeout: 10000 }).catch(() => {});
      ok((await chip.count()) && (await chip.innerText()).trim() === want, size + " " + scheme + ": the chat doesn't say " + JSON.stringify(want) + ": " + ((await chip.count()) ? await chip.innerText() : "no line"));
      ok(!(await page.locator("[data-act=rt-review]").count()), size + " " + scheme + ": a routine card shows in the chat");
      await page.waitForTimeout(300);
      if (shots) await page.screenshot({ path: path.join(shots, size + "-chat-" + scheme + ".png") });
      // The line is a button the keyboard reaches, and it opens the reminder in Routines.
      await chip.focus();
      ok(await chip.evaluate((el) => el === document.activeElement), size + " " + scheme + ": the line can't take the keyboard's focus");
      await page.keyboard.press("Enter");
      await page.waitForTimeout(600);
      ok(await page.getByText(name, { exact: true }).first().isVisible(), size + " " + scheme + ": Routines doesn't show the reminder");
      ok(r.name === name, size + " " + scheme + ": the reminder is named " + r.name);
      if (shots) await page.screenshot({ path: path.join(shots, size + "-routines-" + scheme + ".png") });
      await page.context().close();
    }
  }
  // A single run says how far off it is where it's set, and its year where it's listed, so one
  // set for another day or year by mistake doesn't read as today's.
  {
    nova = rivets[0] || (await must("POST", "/api/v1/riveting/rivets", token, { name: "Juno", title: "Errands", model: "claude" })).id;
    const page = await open(1400, 900, token, "dark");
    const got = await page.evaluate(() => {
      const now = Date.UTC(2026, 11, 7, 1, 49); // 8:49 PM on December 6 in Detroit
      const next = new Date(new Date().getFullYear() + 1, 5, 15, 20, 50);
      return [rtAway("2026-12-06T20:50", "America/Detroit", now), rtAway("2026-12-07T20:50", "America/Detroit", now), rtAway("2027-12-06T20:50", "America/Detroit", now), rtAway("2026-12-06T20:12", "America/Detroit", now), rtAway("2026-12-07T01:50", "UTC", now), rtWhen(next / 1000), String(next.getFullYear())];
    });
    ok(got[0] === "In 1 minute" && got[1] === "In 24 hours" && got[2] === "In 365 days" && got[3] === "That time has passed." && got[4] === "In 1 minute", "the editor doesn't say how far off a single run is: " + JSON.stringify(got));
    ok(got[5].includes(got[6]), "a run in another year is listed without its year: " + got[5]);
    await page.context().close();
  }
  await browser.close();
}

main()
  .then(() => {
    stop();
    if (failures.length) {
      console.error(failures.length + " of " + checked + " checks failed:\n- " + failures.join("\n- "));
      process.exit(1);
    }
    console.log("Reminders set from a chat: " + checked + " checks passed");
  })
  .catch((e) => {
    stop();
    console.error(e.stack || e.message, "\n", log.slice(-2000));
    process.exit(1);
  });
