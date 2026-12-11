// Home and the bar. The web app opens on Home, which gathers the day from every app that's on;
// a phone's bar holds Home, the pinned views and Menu, a drawer that lists every view and pins
// them. Starts a scratch server from the built binary, gives it a day's worth of todos, events,
// notes, bookmarks, Rivets and a routine, and checks a phone at 360 and 390 wide and a wide
// window: what Home shows, ticking and adding a todo there, opening a note from it, the drawer,
// pinning with the bar full, pins kept for the person's other devices, an app turned off, and
// what a guest sees.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/home.mjs [target/debug/burrow-bubble]
//
// BURROW_BUBBLE_HOME_SHOTS=FOLDER also saves pictures there, in both looks, light and dark.

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const shots = process.env.BURROW_BUBBLE_HOME_SHOTS || "";
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-home-"));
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

// The page's clock stands at 9:41 this morning, so today's events are still to come whenever
// this runs.
const NOW = new Date();
NOW.setHours(9, 41, 0, 0);
const pad = (n) => String(n).padStart(2, "0");
const day = (n) => {
  const d = new Date(NOW.getFullYear(), NOW.getMonth(), NOW.getDate() + n);
  return d.getFullYear() + "-" + pad(d.getMonth() + 1) + "-" + pad(d.getDate());
};
const utc = (n, h, m) => new Date(NOW.getFullYear(), NOW.getMonth(), NOW.getDate() + n, h, m).toISOString().replace(/[-:]/g, "").slice(0, 15) + "Z";
const event = (uid, summary, n, h, m, mins, where) => "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Test//EN\r\nBEGIN:VEVENT\r\nUID:" + uid + "\r\nDTSTAMP:20261201T090000Z\r\nDTSTART:" + utc(n, h, m) + "\r\nDTEND:" + utc(n, h, m + mins) + "\r\nSUMMARY:" + summary + (where ? "\r\nLOCATION:" + where : "") + "\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  for (const v of ["Home", "Work"]) await call("POST", "/api/v1/notes", token, { name: v });
  const put = (v, p, text) => call("PUT", "/api/v1/notes/" + v + "/file?path=" + encodeURIComponent(p) + "&base=0", token, text, "text/plain");
  await put("Work", "Invoices.md", "# Invoices\n\n- [ ] Send the December invoice #task #work due:" + day(0) + " priority:medium\n");
  await put("Home", "Reading list.md", "# Reading list\n\nThe long one about bridges.\n");
  await put("Home", "Repairs.md", "# Repairs\n\nThe gate sticks in the cold.\n\n- [ ] Fix the gate latch #task #house due:" + day(-1) + " priority:high\n- [ ] Paint the fence #task #house due:" + day(5) + "\n");
  await put("Home", "Groceries.md", "# Groceries\n\n- [ ] Coffee beans #task #shopping due:" + day(0) + "\n- [ ] Oat milk #task #shopping\n- [x] Water the plants #task #house due:" + day(0) + "\n");
  await sleep(1100);
  await put("Home", "Winter trip plan.md", "# Winter trip plan\n\nTrains leave at 7:40 and 9:15. The earlier one gets in before lunch.\n");
  for (const [uid, s, n, h, m, mins, where] of [["standup", "Standup", 0, 10, 0, 30], ["lunch", "Lunch with Jo", 0, 13, 0, 60, "Café Lumen"], ["pickup", "School pickup", 0, 16, 30, 30], ["dentist", "Dentist", 1, 14, 0, 45], ["market", "Farmers market", 2, 9, 0, 90]]) await call("PUT", "/dav/calendars/personal/" + uid + ".ics", token, event(uid, s, n, h, m, mins, where), "text/calendar");
  const clock = (n) => "17640000000" + pad(n) + ".0000.seed";
  const marks = [{ record: "g:daily", field: "name", value: "Daily" }, { record: "g:daily", field: "order", value: "000000" }];
  ["Mail|https://mail.example.com", "Weather|https://weather.example.com", "News|https://news.example.com", "Bank|https://bank.example.com", "Maps|https://maps.example.com", "Trains|https://trains.example.com"].forEach((l, i) => {
    const [name, url] = l.split("|");
    for (const [field, value] of [["name", name], ["url", url], ["group", "daily"], ["order", String(i).padStart(6, "0")]]) marks.push({ record: "l:m" + i, field, value });
  });
  await call("POST", "/api/v1/bookmarks/changes", token, { since: 0, changes: marks.map((c, i) => Object.assign(c, { clock: clock(i) })) });
  const rivets = {};
  for (const [name, title] of [["James", "Chief of Staff"], ["Davis", "Planner"], ["Mara", "Inbox"]]) rivets[name] = (await call("POST", "/api/v1/riveting/rivets", token, { name, title, model: "claude" })).id;
  await call("POST", "/api/v1/riveting/rooms", token, { name: "House projects", members: ["Davis", "Mara"], lead: "Davis" });
  await call("POST", "/api/v1/riveting/routines", token, { rivet: rivets.Mara, name: "Inbox sweep", instruction: "Sort the inbox.", zone: "UTC", schedule: { kind: "days", days: [true, true, true, true, true, true, true], time: "12:00" } }).catch((e) => console.error("no routine seeded: " + e.message));
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });
  // A guest, with one vault to read.
  const inv = await call("POST", "/api/v1/shares", token, { kind: "vault", thing: "Home", access: "read", name: "Jo" });
  const jo = await call("POST", "/api/v1/join", null, { code: inv.code, name: "Jo", device: "Phone" });
  return { token, guest: jo.token, rivets };
}

const failures = [];
let checked = 0;
const ok = (cond, what) => (checked++, cond || failures.push(what));

// What a Rivet would have put in front of the person: a card that waits and a new reply. No
// provider runs here, so these go into the page as the server would send them.
const stage = (rivets) => {
  S.ov.offers = [{ id: "o1", from: rivets.Davis, conv: "chat:" + rivets.Davis, name: "Scout", title: "Researcher", model: "claude", why: "" }];
  const james = S.ov.rivets.find((r) => r.id === rivets.James);
  james.last = { speaker: "James", text: "The invoice draft is ready when you are.", at: Date.now() / 1000 + S.skew + 5, state: "said" };
  draw();
};

async function main() {
  const { token, guest, rivets } = await seed();
  const browser = await playwright.chromium.launch();
  const open = async (vw, vh, who, q) => {
    const ctx = await browser.newContext({ viewport: { width: vw, height: vh }, hasTouch: vw < 900 });
    await ctx.addCookies([{ name: "burrow_bubble", value: who, url: base }]);
    const page = await ctx.newPage();
    await page.clock.setFixedTime(NOW);
    page.on("pageerror", (e) => failures.push(vw + ": page error " + e.message));
    await page.goto(base + "/app/" + (q || ""));
    await page.waitForSelector("#home .hm-tile, #home .empty .ttl");
    await page.waitForTimeout(300);
    return page;
  };
  const bar = (page) => page.$$eval(".tabs button", (els) => els.map((e) => e.textContent.replace(/\d+$/, "").trim()));
  const fits = (page) => page.evaluate(() => {
    const s = document.querySelector("#home"), tabs = [...document.querySelectorAll(".tabs button")];
    return { side: s ? s.scrollWidth - s.clientWidth : 0, page: document.documentElement.scrollWidth - innerWidth, cut: tabs.filter((b) => b.scrollWidth > b.clientWidth + 1).map((b) => b.textContent) };
  });
  const tiles = (page) => page.$$eval(".hm-tile .name", (els) => els.map((e) => e.textContent));
  const file = (v, p) => call("GET", "/api/v1/notes/" + v + "/file?path=" + encodeURIComponent(p), token);

  // --- A phone, at 360 and 390 wide -------------------------------------------------------
  for (const vw of [360, 390]) {
    const tag = vw + ": ";
    const page = await open(vw, 800, token);
    ok((await page.locator('.tabs [data-tab=home][aria-selected="true"]').count()) === 1, tag + "the app doesn't open on Home");
    if (vw === 360) {
      ok(/Contacts, Bookmarks and Preferences are in Menu now/.test(await page.locator("#toast").textContent()), tag + "nothing says where the views that left the bar went: " + (await page.locator("#toast").textContent()));
      ok(JSON.stringify(await bar(page)) === JSON.stringify(["Home", "Rivets", "Notes", "Todos", "Calendar", "Menu"]), tag + "the bar starts as " + (await bar(page)));
    }
    let f = await fits(page);
    ok(f.side <= 0 && f.page <= 0, tag + "Home is wider than the screen: " + JSON.stringify(f));
    ok(!f.cut.length, tag + "names cut short on the bar: " + f.cut);
    ok(/Good morning, Sam/.test(await page.locator(".hm-hello").textContent()) && (await page.locator(".hm-mascot img").count()) === 1, tag + "no greeting with Rivet");
    if (vw === 360) {
      const want = ["Todos", "Calendar", "Rivets", "Notes", "Bookmarks"];
      ok(JSON.stringify(await tiles(page)) === JSON.stringify(want), tag + "the tiles are " + (await tiles(page)));
      const counts = await page.$$eval(".hm-count", (els) => els.map((e) => e.querySelector(".num").textContent + " " + e.querySelector(".lbl").textContent));
      ok(JSON.stringify(counts) === JSON.stringify(["3 Todos due", "3 Events today"]), tag + "the numbers are " + counts);
      const todos = await page.$$eval("#hm-todos .trow .ttl", (els) => els.map((e) => e.textContent));
      ok(JSON.stringify(todos) === JSON.stringify(["Fix the gate latch", "Send the December invoice", "Coffee beans", "Water the plants"]), tag + "the todos are " + todos);
      ok(/1 due today, 1 overdue|2 due today, 1 overdue/.test(await page.locator("#hm-todos .hm-th").textContent()), tag + "the Todos tile says " + (await page.locator("#hm-todos .hm-th").textContent()));
      const events = await page.$$eval("#hm-cal .calev .ttl", (els) => els.map((e) => e.textContent));
      ok(JSON.stringify(events) === JSON.stringify(["Standup", "Lunch with Jo", "School pickup", "Dentist", "Farmers market"]), tag + "the events are " + events);
      ok((await page.locator("#hm-marks .hm-mark").count()) === 6, tag + "the bookmarks aren't on Home");
      ok(/In sync · .* stored · .*Version \d/.test(await page.locator(".hm-server").textContent()), tag + "the server line says " + (await page.locator(".hm-server").textContent().catch(() => "nothing")));

      // Ticking a todo on Home ticks it in its note, and Undo puts it back.
      await page.locator('#hm-todos [data-act=hm-tick][aria-label="Coffee beans"]').click();
      await page.waitForTimeout(1500);
      ok(/- \[x\] Coffee beans/.test(await file("Home", "Groceries.md")), tag + "ticking on Home didn't tick the note");
      ok((await page.locator('#hm-todos .trow.done [aria-label="Coffee beans"]').count()) === 1, tag + "a todo ticked today left Home");
      await page.locator("#toast .toast-act").click();
      await page.waitForTimeout(900);
      ok(/- \[ \] Coffee beans/.test(await file("Home", "Groceries.md")), tag + "Undo didn't untick the note");

      // The line to add reads a tag and a priority, and with no day the todo is due today.
      await page.locator("#td-add").fill("Call Sam #family !high");
      ok((await page.locator("#td-add-chips .tc").count()) === 2, tag + "the line to add shows no chips on Home");
      await page.locator("#td-add").press("Enter");
      await page.waitForTimeout(900);
      const made = await file("Home", "todos/Call Sam.md").catch((e) => String(e));
      ok(made.includes("- [ ] Call Sam #task #family due:" + day(0) + " priority:high"), tag + "a todo added on Home was written as: " + made);
      ok((await page.locator('#hm-todos [aria-label="Call Sam"]').count()) === 1, tag + "a todo added on Home doesn't show there");

      // A note opened from Home opens in Notes, and Home then offers to continue it.
      await page.locator('#hm-notes [data-act=hm-note][data-path="Winter trip plan.md"]').click();
      await page.waitForTimeout(800);
      ok(/Winter trip plan/.test(await page.locator(".main").textContent()) && (await page.locator("#home").count()) === 0, tag + "a note from Home didn't open in Notes");
      await page.goto(base + "/app/");
      await page.waitForSelector("#hm-notes");
      ok(/Winter trip plan/.test(await page.locator("#hm-notes .item").first().textContent()) && /Continue/.test(await page.locator("#hm-notes .item").first().textContent()), tag + "Home doesn't offer the note last open");

      // What waits and a new reply.
      await page.evaluate(stage, rivets);
      ok(/Davis suggests a new Rivet/.test(await page.locator("#hm-wait").textContent()) && (await page.locator('#hm-wait [data-act=offer][data-make="true"]').count()) === 1, tag + "a card that waits isn't on Home");
      ok(/James/.test(await page.locator("#hm-rivets").textContent()) && /New/.test(await page.locator("#hm-rivets .item").first().textContent()), tag + "a new reply isn't on Home");
      ok(JSON.stringify(await tiles(page)).startsWith('["Waiting on you","Todos"'), tag + "Waiting on you isn't first: " + (await tiles(page)));
      await page.locator("#hm-rivets [data-act=open]").first().click();
      await page.waitForTimeout(500);
      await page.goBack();
      await page.waitForSelector("#home");
      ok((await page.locator("#hm-rivets .chip.accent").count()) === 0, tag + "a reply that was read is still new");
    }

    // Menu lists every view. With the bar full nothing more pins, and it says why.
    await page.locator(".tabs [data-act=menu]").click();
    const rows = await page.$$eval(".dr-go", (els) => els.map((e) => e.textContent.replace(/\d+$/, "").trim()));
    ok(JSON.stringify(rows) === JSON.stringify(["Home", "Rivets", "Notes", "Todos", "Calendar", "Contacts", "Bookmarks", "Preferences"]), tag + "Menu lists " + rows);
    ok((await page.locator('.dr-pin[data-id="home"]').count()) === 0 && (await page.locator(".dr-fixed").count()) === 1, tag + "Home can be taken off the bar");
    if (vw === 360) {
      ok(/The bar is full/.test(await page.locator("#dr-note").textContent()), tag + "a full bar isn't said: " + (await page.locator("#dr-note").textContent()));
      await page.locator('.dr-pin[data-id="contacts"]').click();
      ok(/The bar is full\. Take one off to pin another\./.test(await page.locator("#dr-note.said").textContent()) && !(await bar(page)).includes("Contacts"), tag + "a fifth view pinned to a full bar");
      if (shots) await page.screenshot({ path: path.join(shots, "360x800-modern-dark-bar-full.png") });
      await page.locator('.dr-pin[data-id="calendar"]').click();
      ok(/3 of 4 pinned/.test(await page.locator("#dr-note").textContent()), tag + "after taking one off: " + (await page.locator("#dr-note").textContent()));
      await page.locator('.dr-pin[data-id="prefs"]').click();
      ok(JSON.stringify(await bar(page)) === JSON.stringify(["Home", "Rivets", "Notes", "Todos", "Preferences", "Menu"]), tag + "after pinning Preferences the bar is " + (await bar(page)));
      f = await fits(page);
      ok(!f.cut.length && f.page <= 0, tag + "the bar with Preferences on it doesn't fit: " + JSON.stringify(f));
      // A row opens its view, and Menu is marked while that view isn't on the bar.
      await page.locator('.dr-go[data-id="contacts"]').click();
      await page.waitForTimeout(400);
      ok((await page.locator(".dr").count()) === 0 && (await page.locator('.tabs [data-act=menu][aria-selected="true"]').count()) === 1 && /Contacts/.test(await page.locator(".main").textContent()), tag + "a Menu row didn't open its view");
    } else {
      // The pins made at 360 are the person's: this other device has them.
      ok(JSON.stringify(await bar(page)) === JSON.stringify(["Home", "Rivets", "Notes", "Todos", "Preferences", "Menu"]), tag + "pins didn't reach the person's other device: " + (await bar(page)));
      await page.keyboard.press("Escape");
      ok((await page.locator(".dr").count()) === 0, tag + "Escape doesn't close Menu");
      // An app turned off leaves Home, the bar and Menu.
      await page.evaluate(() => setWeb("calendar", "off").then(draw));
      await page.waitForTimeout(400);
      ok(!(await tiles(page)).includes("Calendar"), tag + "an app that's off still has a tile");
      await page.locator(".tabs [data-act=menu]").click();
      ok((await page.locator('.dr-go[data-id="calendar"]').count()) === 0, tag + "an app that's off is still in Menu");
      // Turned on again from another device, later than this page's clock, which stands still.
      await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "calendar", value: "on", clock: String(Date.now() + 864e5) + ".0000.seed" }] });
    }
    await page.context().close();
  }

  // --- A guest sees only what's shared with them ------------------------------------------
  {
    const page = await open(390, 844, guest);
    const got = await tiles(page);
    ok(JSON.stringify(got) === JSON.stringify(["Todos", "Notes", "Shared with you"]), "a guest's tiles are " + got);
    ok((await page.locator(".hm-server").count()) === 0, "a guest sees the server line");
    ok(/Sam shared the vault Home/.test(await page.locator("#hm-shared").textContent()), "a guest isn't told what's shared: " + (await page.locator("#hm-shared").textContent()));
    ok((await page.locator("#hm-todos [data-act=hm-tick]:not([disabled])").count()) === 0 && (await page.locator("#td-add").count()) === 0, "a guest can change a vault shared to read");
    ok(JSON.stringify(await bar(page)) === JSON.stringify(["Home", "Notes", "Todos", "Preferences", "Menu"]), "a guest's bar is " + (await bar(page)));
    if (shots) await page.screenshot({ path: path.join(shots, "390x844-modern-dark-guest.png") });
    await page.context().close();
  }

  // --- A wide window ---------------------------------------------------------------------
  {
    const page = await open(1400, 900, token);
    const ribbon = await page.$$eval(".ribbon button", (els) => els.map((e) => e.getAttribute("aria-label")));
    ok(ribbon[0] === "Home" && ribbon[ribbon.length - 1] === "Preferences" && ribbon.length === 8, "the ribbon is " + ribbon);
    ok((await page.locator('.ribbon [data-tab=home][aria-current="page"]').count()) === 1 && (await page.locator("[data-act=menu]").count()) === 0, "a wide window doesn't open on Home, or has a Menu");
    const tops = await page.$$eval(".hm-cols > .hm-tile", (els) => els.map((e) => Math.round(e.getBoundingClientRect().top)));
    ok(tops.length >= 3 && tops[0] === tops[1] && tops[1] === tops[2] && (tops.length < 4 || tops[3] > tops[0]), "a wide window's tiles aren't in rows of three: " + tops);
    const f = await fits(page);
    ok(f.side <= 0 && f.page <= 0, "Home is wider than a wide window: " + JSON.stringify(f));
    await page.locator("#hm-todos .hm-th").click();
    await page.waitForTimeout(500);
    ok((await page.locator('.ribbon [data-tab=todos][aria-current="page"]').count()) === 1, "a tile's header doesn't open its app");
    // The Rivets sidebar has no bar at its foot under a Rivet's chat: Archive is in the row's menu.
    await page.locator(".ribbon [data-tab=rivets]").click();
    await page.locator("[data-act=open][data-rivet='" + rivets.Mara + "']").first().click();
    await page.waitForTimeout(300);
    ok((await page.locator(".rv-foot").count()) === 0, "the Rivets sidebar still has a bar at its foot");
    await page.locator("[data-act=open][data-rivet='" + rivets.Mara + "']").first().click({ button: "right" });
    await page.getByRole("menuitem", { name: "Archive…" }).click();
    await page.getByRole("button", { name: "Archive", exact: true }).click();
    await page.waitForTimeout(500);
    ok((await page.locator("[data-act=open][data-rivet='" + rivets.Mara + "']").count()) === 0 && (await page.locator("[data-act=rv-archived]").count()) === 1, "Archive in a Rivet's menu didn't archive it");
    // Its chat, opened from Archived, has Restore and Delete at the foot.
    await page.locator("[data-act=rv-archived]").click();
    await page.getByRole("button", { name: /Mara/ }).first().click();
    ok((await page.locator(".rv-foot [data-act=rv-restore]").count()) === 1 && (await page.locator(".rv-foot [data-act=rv-delete]").count()) === 1, "an archived Rivet's chat has no Restore and Delete");
    await page.locator(".rv-foot [data-act=rv-restore]").click();
    await page.waitForTimeout(500);
    ok((await page.locator("[data-act=open][data-rivet='" + rivets.Mara + "']").count()) > 0, "Restore didn't bring the Rivet back");
    await page.context().close();
  }

  // --- Sections: even rows where they sit side by side, a count each on a phone ---------------
  // Each section holding nothing, one item, exactly the count chosen and many more, at each
  // count Home's options offer, in a wide window, a narrower one and on a phone.
  {
    const fill = ([k, rivets]) => {
      const T = (window.__hm = window.__hm || { todo: HM.data.todos.find((t) => !t.done), note: HM.data.notes[0], link: S.marks.groups[0].links[0] });
      HM.data.todos = Array.from({ length: k }, (_, i) => Object.assign({}, T.todo, { id: "x" + i, title: "Todo " + (i + 1) }));
      HM.data.notes = Array.from({ length: k }, (_, i) => Object.assign({}, T.note, { path: "N" + i + ".md", title: "Note " + (i + 1) }));
      S.marks.groups[0].links = Array.from({ length: k * 9 }, (_, i) => Object.assign({}, T.link, { id: "k" + i, title: "Site " + (i + 1), url: "https://s" + i + ".example.com" }));
      S.ov.offers = Array.from({ length: k }, (_, i) => ({ id: "o" + i, from: rivets.Davis, conv: "chat:" + rivets.Davis, name: "Scout " + (i + 1), title: "Researcher", model: "claude", why: "" }));
      localStorage.removeItem("burrow-bubble-last-note");
      draw();
    };
    const measure = () => {
      const s = document.querySelector("#home");
      const tiles = {};
      for (const t of s.querySelectorAll(".hm-tile")) {
        const body = t.querySelector(".hm-body"), end = body.getBoundingClientRect().bottom, box = t.getBoundingClientRect();
        const rows = [...body.querySelectorAll(":scope > :not(.hm-marks), :scope > .hm-marks > *")].filter((r) => !r.hidden);
        tiles[t.id.slice(3)] = { top: Math.round(box.top), h: Math.round(box.height), cut: rows.filter((r) => r.getBoundingClientRect().bottom > end + 1).length, over: body.scrollHeight - body.clientHeight, bar: getComputedStyle(body).overflowY, items: rows.filter((r) => !r.matches(".tqa, .hm-sub, .hm-mark")).length, markRows: new Set(rows.filter((r) => r.matches(".hm-mark")).map((m) => m.offsetTop)).size, foot: rows.length && rows[rows.length - 1].matches(".tqa") ? Math.round(end - rows[rows.length - 1].getBoundingClientRect().bottom) : 0 };
      }
      return { tiles, side: s.scrollWidth - s.clientWidth };
    };
    const choose = async (page, n) => {
      await page.locator("[data-act=hm-options]").click();
      await page.getByRole("menuitemradio", { name: "Up to " + n + " items" }).click();
      await page.waitForTimeout(150);
    };
    const markRows = { 3: 1, 5: 2, 8: 4 };
    for (const [vw, vh] of [[1400, 900], [1000, 800], [390, 844]]) {
      const page = await open(vw, vh, token);
      const side = vw >= 900;
      const heights = {};
      for (const n of [3, 8, 5]) {
        await choose(page, n);
        for (const [name, k] of [["nothing", 0], ["one", 1], ["the count", n], ["many", 30]]) {
          await page.evaluate(fill, [k, rivets]);
          await page.waitForTimeout(100);
          const m = await page.evaluate(measure);
          const tag = vw + ", up to " + n + ", " + name + ": ";
          const all = Object.entries(m.tiles);
          ok(m.side <= 0, tag + "Home is wider than the window by " + m.side);
          ok(all.every(([, t]) => t.cut === 0 && t.over <= 1 && !["auto", "scroll"].includes(t.bar)), tag + "a section cuts a row or scrolls: " + JSON.stringify(m.tiles));
          ok(m.tiles.todos && m.tiles.cal, tag + "Todos or Calendar is missing: " + Object.keys(m.tiles));
          if (side) {
            // Every row is as tall as the count chosen, whatever the sections hold.
            heights[n] = heights[n] || all[0][1].h;
            ok(all.every(([, t]) => t.h === heights[n]), tag + "sections side by side differ in height: " + JSON.stringify(all.map(([id, t]) => [id, t.top, t.h])));
            ok(all.length < 3 || (all[0][1].top === all[1][1].top && all[1][1].top === all[2][1].top), tag + "the first three sections don't share a row");
            ok(m.tiles.todos.foot <= 12 && (k === 0 || m.tiles.todos.items >= 1) && m.tiles.todos.items <= Math.min(k, n), tag + "Todos shows " + m.tiles.todos.items + " with its add line " + m.tiles.todos.foot + " from the foot");
          } else {
            ok(m.tiles.todos.items === Math.min(k, n), tag + "Todos shows " + m.tiles.todos.items);
            ok(k === 0 || m.tiles.wait.items === Math.min(k, n), tag + "Waiting on you shows " + (m.tiles.wait && m.tiles.wait.items));
          }
          ok(k === 0 ? !m.tiles.notes : m.tiles.notes.items === Math.min(k, n), tag + "Notes shows " + (m.tiles.notes && m.tiles.notes.items));
          ok(k === 0 ? !m.tiles.marks : (k === 1 ? m.tiles.marks.markRows >= 1 && m.tiles.marks.markRows <= markRows[n] : m.tiles.marks.markRows === markRows[n]), tag + "Bookmarks shows " + (m.tiles.marks && m.tiles.marks.markRows) + " rows of tiles");
          ok(m.tiles.cal.items <= n && (!m.tiles.wait || m.tiles.wait.items <= n) && (!m.tiles.rivets || m.tiles.rivets.items <= n), tag + "a section shows more than the count: " + JSON.stringify(m.tiles));
        }
      }
      if (side) ok(heights[3] < heights[5] && heights[5] < heights[8], vw + ": a larger count doesn't make taller rows: " + JSON.stringify(heights));
      if (vw === 1400) {
        if (shots) for (const [n, k] of [[3, 30], [8, 30], [5, 2]]) {
          await choose(page, n);
          await page.evaluate(fill, [k, rivets]);
          await page.screenshot({ path: path.join(shots, "wide-sections-up-to-" + n + "-holding-" + k + ".png") });
        }
        // The count is the person's: their other device has it, and one keeping its own look doesn't.
        await choose(page, 8);
        await page.waitForTimeout(600);
        const other = await open(390, 844, token);
        ok((await other.evaluate(() => document.documentElement.dataset.homeRows)) === "8", "the count chosen on Home didn't reach the person's other device");
        await other.evaluate(() => localStorage.setItem("burrow-bubble-look-own", "true"));
        await choose(page, 3);
        await page.waitForTimeout(600);
        await other.reload();
        await other.waitForSelector("#home .hm-tile");
        ok((await other.evaluate(() => document.documentElement.dataset.homeRows)) === "8", "a device keeping its own look took the count from another");
        await other.context().close();
        await choose(page, 5);
        await page.waitForTimeout(600);
        ok((await page.evaluate(() => document.documentElement.dataset.homeRows)) === undefined, "the usual count leaves something set");
      }
      await page.context().close();
    }
  }

  // --- Pictures ----------------------------------------------------------------------------
  if (shots) {
    fs.mkdirSync(shots, { recursive: true });
    await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "pins", value: "rivets,notes,todos,calendar", clock: "1964000000000.0000.seed" }] });
    for (const [vw, vh, size] of [[360, 800, "360x800"], [390, 844, "390x844"], [1400, 900, "wide"]]) for (const look of ["modern", "retro"]) for (const theme of ["dark", "light"]) {
      if (vw === 360 && (look !== "modern" || theme !== "dark")) continue;
      const tag = size + "-" + look + "-" + theme;
      const page = await open(vw, vh, token, "?look=" + look + "&theme=" + theme);
      await page.evaluate(stage, rivets);
      await page.waitForTimeout(300);
      await page.screenshot({ path: path.join(shots, tag + "-home.png") });
      if (vw < 900) {
        await page.evaluate(() => (document.querySelector("#home").scrollTop = 620));
        await page.screenshot({ path: path.join(shots, tag + "-home-further.png") });
        await page.evaluate(() => (document.querySelector("#home").scrollTop = 99999));
        await page.screenshot({ path: path.join(shots, tag + "-home-end.png") });
        await page.locator(".tabs [data-act=menu]").click();
        await page.waitForTimeout(250);
        await page.screenshot({ path: path.join(shots, tag + "-menu.png") });
      } else {
        await page.evaluate(() => (document.querySelector("#home").scrollTop = 99999));
        await page.screenshot({ path: path.join(shots, tag + "-home-end.png") });
        // The Rivets sidebar with a chat open, down to its foot.
        await page.locator(".ribbon [data-tab=rivets]").click();
        await page.locator("[data-act=open][data-rivet='" + rivets.James + "']").first().click();
        await page.waitForTimeout(300);
        await page.screenshot({ path: path.join(shots, tag + "-rivets.png") });
      }
      await page.context().close();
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
console.log("All " + checked + " checks of Home and the bar passed.");
