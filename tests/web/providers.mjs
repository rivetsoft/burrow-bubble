// OpenCode on the Providers page. Starts a scratch server from the built binary with a stand-in
// for the opencode command and a saved copy of OpenRouter's list of models, so nothing here asks
// the network or needs a key that works. Checks, in a wide window and on a phone: the row says a
// key is needed and who is paid, a key is saved and never comes back to the page, the models are
// all off until one is turned on, the search narrows them, a model that can't call tools says so,
// and nothing is wider than the screen.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/providers.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_PROVIDERS_SHOTS=FOLDER also saves pictures there.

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
const shots = process.env.BURROW_BUBBLE_PROVIDERS_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-providers-"));
const port = await freePort();
const base = "http://127.0.0.1:" + port;
const KEY = "sk-or-v1-a-key-for-checks-0123456789";

// The opencode command as the server installs it: here, the engine crate's stand-in.
fs.mkdirSync(path.join(data, "tools/bin"), { recursive: true });
fs.writeFileSync(path.join(data, "tools/bin/opencode"), "#!/bin/sh\nexec python3 '" + path.resolve(here, "../../../../crates/rivet-engine/tests/fake.py") + "' opencode talk \"$@\"\n", { mode: 0o755 });

let log = "";
const env = Object.assign({}, process.env, { BURROW_BUBBLE_SECRET_KEY: "a server secret for checks only", BURROW_BUBBLE_SERVICE_MODELS: path.resolve(here, "../../../../crates/rivet-team/src/services_sample.json") });
const server = spawn(bin, ["serve", "--data", data, "--listen", "127.0.0.1:" + port], { stdio: ["ignore", "pipe", "pipe"], env });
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
  if (!res.ok) throw new Error(method + " " + url + ": " + res.status + " " + text);
  return text && text.startsWith("{") ? JSON.parse(text) : text;
}

const failures = [];
let checked = 0;
const ok = (cond, what) => (checked++, cond || failures.push(what));

async function main() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }, { key: "menu", value: "seen", clock: "1764000000001.0000.seed" }] });

  const browser = await playwright.chromium.launch();
  const open = async (vw, vh) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, hasTouch: vw < 900, colorScheme: "dark" });
    await ctx.addCookies([{ name: "burrow_bubble", value: token, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + "/app/");
    await page.waitForSelector("[data-act=tab]");
    await page.evaluate(() => openPage("providers"));
    await page.waitForSelector(".prow");
    return page;
  };
  const row = (page) => page.locator(".prow", { hasText: "OpenCode" });
  const fits = (page) => page.evaluate(() => document.documentElement.scrollWidth - innerWidth);
  const shot = async (page, name) => shots && (await page.screenshot({ path: path.join(shots, name + ".png") }));

  const wide = await open(1400, 900);
  const oc = row(wide);
  ok((await oc.locator(".sub").first().textContent()).includes("needs your OpenRouter key"), "with no key the row says one is needed");
  ok((await oc.textContent()).includes("You pay OpenRouter for what your Rivets use, at its prices. Nothing goes through Rivetsoft."), "the row says who is paid");
  ok((await oc.getByRole("button", { name: "Sign In" }).count()) === 0, "OpenCode has no Sign In");
  await shot(wide, "wide-no-key");
  await oc.locator("input[type=password]").fill(KEY);
  await oc.getByRole("button", { name: "Save Key" }).click();
  await oc.locator(".chip.ok", { hasText: "Key saved" }).waitFor();
  ok(!(await wide.content()).includes(KEY), "a saved key isn't in the page");
  ok(!JSON.stringify(await call("GET", "/api/v1/riveting/engines", token)).includes(KEY), "a saved key isn't sent back");
  ok((await oc.getByRole("button", { name: "Test" }).count()) === 1 && (await oc.getByRole("button", { name: "Remove Key" }).count()) === 1, "a saved key can be tested and removed");

  await oc.locator(".rv-fold").click();
  await oc.locator(".pmodel").first().waitFor();
  const total = await oc.locator(".pmodel").count();
  ok(total === 12, "every model in the list is drawn: " + total);
  ok((await oc.locator(".pmodel .switch[aria-checked=true]").count()) === 0, "every model is off at first");
  ok((await oc.locator(".pmodel .chip", { hasText: "No tools" }).count()) === 3, "a model that can't call tools says so");
  ok((await oc.locator(".pmodel .sub").allTextContents()).some((t) => t === "Free") && (await oc.locator(".pmodel .sub").allTextContents()).some((t) => /^\$[0-9.]+ in, \$[0-9.]+ out per million tokens$/.test(t)), "each model says what the service charges");
  await oc.locator("input[type=search]").fill("glm");
  ok((await oc.locator(".pmodel").count()) === 1, "the search narrows the list");
  await oc.locator(".pmodel .switch").click();
  await oc.locator(".rv-fold", { hasText: "Models · 1 on" }).waitFor();
  ok((await oc.locator("input[type=search]").inputValue()) === "glm", "the search stays as the list is drawn again");
  await oc.locator("input[type=search]").fill("");
  ok((await oc.locator(".pmodel").first().locator(".switch").getAttribute("aria-checked")) === "true", "the models that are on come first");
  const engines = (await call("GET", "/api/v1/riveting/engines", token)).engines;
  ok(engines[3].models.length === 1 && engines[3].models[0].id === "openrouter/z-ai/glm-5.4", "the model turned on is the one a Rivet can pick");
  ok((await fits(wide)) <= 0, "nothing is wider than a wide window");
  await shot(wide, "wide-models");

  for (const [vw, vh] of [[390, 844], [360, 800]]) {
    const phone = await open(vw, vh);
    await row(phone).locator(".rv-fold").click();
    await row(phone).locator(".pmodel").first().waitFor();
    ok((await fits(phone)) <= 0, "nothing is wider than a phone " + vw + " wide");
    if (vw === 390) {
      await row(phone).scrollIntoViewIfNeeded();
      await shot(phone, "phone-models");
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
console.log(checked + " checks passed.");
