// The Contacts tab. Starts a scratch server from the built binary, puts four people in its
// address book over CardDAV, and checks a wide window and a phone: the list in order, search, a
// contact's details, a change saved here keeping what the page doesn't show, a contact made here
// reaching the server, and a long name staying inside a phone's screen.
//
//   cargo build
//   npm install --no-save playwright && npx playwright install chromium
//   node tests/web/contacts.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_CONTACTS_SHOTS=FOLDER also saves pictures there.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_CONTACTS_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-contacts-"));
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
  return text && text.startsWith("{") ? JSON.parse(text) : text;
}

const LONG = "Samira Okafor-Williamson de la Fuente";
const card = (uid, fn, extra) => "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:" + uid + "\r\nFN:" + fn + "\r\nN:" + fn.split(" ").reverse().join(";") + ";;;\r\n" + extra + "END:VCARD\r\n";
const PEOPLE = [
  ["zed", "Zed", ""],
  ["sam", LONG, "TEL:+44 20 7946 0000\r\nADR;TYPE=home:;;12 Long Street Name That Goes On;Springfield;IL;62701;USA\r\nBDAY:1990-04-02\r\nNOTE:Met at the conference.\r\nX-SOCIALPROFILE;TYPE=mastodon:https://example.social/@samira\r\n"],
  ["ana", "Ana Lima", "EMAIL;TYPE=work:ana@example.com\r\nTEL;TYPE=cell:+1 555 0100\r\nORG:Lumen Studio\r\n"],
  ["jo", "Jo Park", "EMAIL:jo@example.com\r\n"],
];

const failures = [];
let checked = 0;
const ok = (cond, what) => (checked++, cond || failures.push(what));

async function main() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/paste (\S+) to become/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  await call("GET", "/api/v1/contacts", token);
  for (const [id, fn, extra] of PEOPLE) await call("PUT", "/dav/contacts/contacts/" + id + ".vcf", token, card(id, fn, extra), "text/vcard");
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000000.0001.seed" }] });
  const kept = async (id) => call("GET", "/dav/contacts/contacts/" + id + ".vcf", token);

  const browser = await playwright.chromium.launch();
  const open = async (vw) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: 800 }, hasTouch: vw < 900, locale: "en-US" });
    await ctx.addCookies([{ name: "burrow_bubble", value: token, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + "/app/");
    await page.waitForSelector(".tabs, [data-tab]");
    await page.evaluate(() => { S.tab = "contacts"; return refresh(); });
    await page.waitForSelector(".ct-row");
    await page.waitForTimeout(300);
    return page;
  };
  const names = (page) => page.locator(".ct-row .ttl").allTextContents();
  const row = (page, name) => page.locator(".ct-row", { hasText: name });

  // --- A wide window --------------------------------------------------------------------------
  let page = await open(1280);
  if (shots) await page.screenshot({ path: path.join(shots, "contacts-1280.png") });
  ok(JSON.stringify(await names(page)) === JSON.stringify(["Ana Lima", "Jo Park", LONG, "Zed"]), "the contacts are listed as " + (await names(page)));
  ok(/Lumen Studio/.test(await row(page, "Ana Lima").locator(".sub").textContent()) && /jo@example\.com/.test(await row(page, "Jo Park").locator(".sub").textContent()), "a contact's line doesn't say where they work or how to reach them");
  ok(/Choose a contact/.test(await page.locator(".empty").textContent().catch(() => "")), "nothing says to choose a contact");
  ok((await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)) <= 0, "the list makes a wide window scroll sideways");

  await page.fill("#ct-q", "lumen");
  await page.waitForFunction(() => document.querySelectorAll(".ct-row").length === 1);
  ok((await names(page)).join() === "Ana Lima", "searching for where someone works finds " + (await names(page)));
  await page.fill("#ct-q", "");
  await page.waitForFunction(() => document.querySelectorAll(".ct-row").length === 4);

  await row(page, LONG).click();
  await page.waitForSelector("#contact .ct-name");
  ok((await page.locator("#contact .ct-name").textContent()) === LONG, "the contact opened as " + (await page.locator("#contact .ct-name").textContent()));
  const details = await page.locator("#contact").textContent();
  ok(/\+44 20 7946 0000/.test(details) && /Springfield/.test(details) && /April 2, 1990/.test(details) && /Met at the conference\./.test(details), "the contact doesn't show its phone, address, birthday and note");
  ok((await page.locator('#contact a[href^="tel:"]').count()) === 1, "a phone number isn't a link to call");
  ok((await row(page, LONG).getAttribute("aria-current")) === "true", "the open contact isn't marked in the list");
  if (shots) await page.screenshot({ path: path.join(shots, "contact-1280.png") });

  // A change saved here keeps the parts of the card the page doesn't show.
  await page.locator('[data-act="ct-edit"]').first().click();
  await page.waitForSelector("#ct-form");
  await page.locator('[data-act="ct-more"][data-what="emails"]').click();
  await page.locator('.ct-pair[data-emails="0"] input').fill("samira@example.com");
  if (shots) await page.screenshot({ path: path.join(shots, "contact-change-1280.png") });
  await page.locator("#ct-form .btn.accent").click();
  await page.waitForFunction(() => !document.querySelector("#ct-form"));
  ok(/samira@example\.com/.test(await page.locator("#contact").textContent()), "a saved email isn't on the contact");
  const sam = await kept("sam");
  ok(/EMAIL[^\r\n]*:samira@example\.com/.test(sam), "a change made on the page isn't on the server");
  ok(/X-SOCIALPROFILE;TYPE=mastodon:https:\/\/example\.social\/@samira/.test(sam) && /ADR;TYPE=home:;;12 Long Street/.test(sam) && /UID:sam\r?\n/.test(sam), "saving a change dropped parts of the card the page doesn't show:\n" + sam);

  // A name is needed, and a contact made here is on the server.
  await page.locator('[data-act="ct-new"]').first().click();
  await page.waitForSelector("#ct-form");
  await page.locator("#ct-form .btn.accent").click();
  await page.waitForTimeout(300);
  ok((await page.locator("#ct-form").count()) === 1 && (await page.locator("#ct-err").isVisible()), "a contact with nothing in it was saved, or nothing said why not: " + (await page.locator("#ct-err").textContent().catch(() => "")));
  await page.fill("#ct-name", "Bea Novak");
  await page.locator('[data-act="ct-more"][data-what="phones"]').click();
  await page.locator('.ct-pair[data-phones="0"] input').fill("+1 555 0142");
  await page.locator("#ct-form .btn.accent").click();
  await page.waitForFunction(() => !document.querySelector("#ct-form"));
  ok(JSON.stringify(await names(page)) === JSON.stringify(["Ana Lima", "Bea Novak", "Jo Park", LONG, "Zed"]), "after adding one the contacts are " + (await names(page)));
  const all = await call("GET", "/api/v1/contacts", token);
  ok(JSON.stringify(all).includes("Bea Novak") && JSON.stringify(all).includes("+1 555 0142"), "a contact made on the page isn't on the server");
  await page.context().close();

  // --- A phone --------------------------------------------------------------------------------
  page = await open(390);
  if (shots) await page.screenshot({ path: path.join(shots, "contacts-390.png") });
  ok((await page.locator(".ct-row").count()) === 5 && (await page.locator("#contact").count()) === 0, "a phone doesn't open on the list alone");
  const wide = () => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  ok((await wide()) <= 0, "the list is " + (await wide()) + "px wider than a phone");
  await row(page, LONG).click();
  await page.waitForSelector("#contact .ct-name");
  if (shots) await page.screenshot({ path: path.join(shots, "contact-390.png") });
  const fit = await page.evaluate(() => { const r = document.querySelector("#contact .ct-name").getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth; });
  ok(fit && (await wide()) <= 0, "a long name runs off a phone's screen");
  ok((await page.locator(".ct-row").count()) === 0, "a phone shows the list under an open contact");
  await page.locator('[data-act="ct-edit"]').first().click();
  await page.waitForSelector("#ct-form");
  ok((await wide()) <= 0, "the form is " + (await wide()) + "px wider than a phone");
  const reach = await page.evaluate(() => [...document.querySelectorAll(".ct-pair")].every((p) => { const r = p.getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth; }));
  ok(reach, "a phone or email row runs off a phone's screen");
  await page.locator('[data-act="ct-cancel"]').first().click();
  await page.waitForSelector("#contact .ct-name");
  await page.locator('[data-act="ct-back"]').first().click();
  await page.waitForSelector(".ct-row");
  ok((await page.locator(".ct-row").count()) === 5, "Back doesn't return to the list");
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
console.log("All " + checked + " checks of Contacts passed.");
