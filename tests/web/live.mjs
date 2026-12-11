// The web app follows a note as it changes on the server: two clients are held on one note, and
// what one changes shows in the other with nobody opening anything again. Starts a scratch server
// from the built binary, with a second computer, a phone and a guest the vault is shared with to
// read, and checks that
//
// - a note with nothing typed in it takes its new text in place: the editor isn't drawn again, the
//   cursor stays in its line and the page keeps its place;
// - what's typed and not yet sent is never replaced: it merges with a change made elsewhere on
//   other lines, and on the same lines it's kept as a conflict copy, with the banner and no dialog;
// - a note renamed or moved elsewhere stays open under its new name, typing included, and one
//   deleted says so, until it's put back;
// - a client that was offline, or behind another app on a phone, catches up when it's back;
// - the tree and Todos follow the same way, and a guest reading a share sees changes and can't make any.
// - the board follows too: a card added, moved or deleted on another device shows on an open board
//   in a wide window and on a phone, and a guest's board of a shared room follows with no notes.
//
//   cargo build -p burrow-bubble
//   npm install --no-save playwright && npx playwright install chromium
//   node apps/burrow-bubble/tests/web/live.mjs [target/debug/burrow-bubble]

import { spawn } from "node:child_process";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { freePort } from "./port.mjs";

const require = createRequire(path.join(process.cwd(), "package.json"));
const playwright = require("playwright");

const bin = path.resolve(process.argv[2] || "target/debug/burrow-bubble");
const data = fs.mkdtempSync(path.join(os.tmpdir(), "burrow-bubble-live-"));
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
async function send(method, url, token, body, type = "application/json") {
  const headers = {};
  if (token) headers.Authorization = "Bearer " + token;
  if (body !== undefined) headers["Content-Type"] = type;
  const res = await fetch(base + url, { method, headers, body: body === undefined ? undefined : type === "application/json" ? JSON.stringify(body) : body });
  const text = await res.text();
  let json = null;
  try {
    json = text ? JSON.parse(text) : null;
  } catch (e) {}
  return { status: res.status, text, json, version: +res.headers.get("x-rivet-version") || 0 };
}
async function call(method, url, token, body, type) {
  const res = await send(method, url, token, body, type);
  if (res.status >= 400) throw new Error(method + " " + url + ": " + res.status + " " + res.text);
  return res.json;
}

// A long note, so the page scrolls and a change above the cursor has somewhere to push it.
const LONG = "# Ideas\n\n" + Array.from({ length: 80 }, (_, i) => "Idea " + (i + 1) + " is worth a line of its own.").join("\n") + "\n";
const NOTES = {
  "Ideas.md": LONG,
  "Plans/Launch.md": "# Launch\n\nThe site goes live soon.\n\n- [ ] Book the venue #task\n- [x] Pick a date #task\n",
  "Plans/Q1 goals.md": "# Q1 goals\n\n- Ship sync for Notes\n- Write the guide for vaults\n- Plan the spring release\n\n## Next\nReview on Friday with the team.\n",
  "Plans/Budget.md": "# Budget\n\nRent and the venue.\n",
  "Trip.md": "# Trip\n\nPack on Thursday.\n",
  "Recipes/Pancakes.md": "# Pancakes\n\n- 2 eggs\n- 1 cup of flour\n",
};
const fileUrl = (p, b) => "/api/v1/notes/Work/file?path=" + encodeURIComponent(p) + (b == null ? "" : "&base=" + b);

async function seed() {
  let code = null;
  for (let i = 0; i < 100 && !code; i++) {
    code = (log.match(/enter ([0-9]{3}-[0-9]{3})/i) || [])[1];
    if (!code) await sleep(200);
  }
  if (!code) throw new Error("the server gave no setup code:\n" + log);
  const { token } = await call("POST", "/api/v1/setup", null, { code, name: "Sam", device: "Laptop" });
  await call("POST", "/api/v1/notes", token, { name: "Work" });
  for (const [p, t] of Object.entries(NOTES)) await call("PUT", fileUrl(p, 0), token, t, "text/plain");
  await call("POST", "/api/v1/settings/rivet-cloud-web/changes", token, { since: 0, changes: [{ key: "welcome", value: "done", clock: "1764000000000.0000.seed" }] });
  const pair = async (kind, device) => (await call("POST", "/api/v1/pair", null, { code: (await call("POST", "/api/v1/pairings", token, { kind })).code, device })).token;
  const desk = await pair("computer", "Desk");
  const phone = await pair("phone", "Pixel");
  const invite = await call("POST", "/api/v1/shares", token, { kind: "vault", thing: "Work", access: "read", name: "Lee" });
  const guest = (await call("POST", "/api/v1/join", null, { code: invite.code, name: "Lee", device: "Tablet" })).token;
  return { token, desk, phone, guest };
}

// A file in the vault as the server keeps it, or null when it isn't there (the trash aside).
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
const copies = () => {
  const out = [];
  const walk = (dir) => {
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
      const p = path.join(dir, e.name);
      if (e.isDirectory()) walk(p);
      else if (e.name.includes("(conflict, ") && p.includes(path.sep + "notes" + path.sep + "Work" + path.sep)) out.push(p);
    }
  };
  walk(path.join(data, "instances"));
  return out;
};

const failures = [];
let checked = 0;
const ok = (label, cond, extra) => {
  checked++;
  if (!cond) failures.push(label + (extra ? ": " + extra : ""));
};
// Waits for something to hold, for as long as a person would call "at once" and a little more.
async function until(what, ms = 5000) {
  const t0 = Date.now();
  for (;;) {
    const got = await what();
    if (got) return Date.now() - t0 || 1;
    if (Date.now() - t0 > ms) return 0;
    await sleep(40);
  }
}

async function main() {
  const { token, desk, phone, guest } = await seed();
  const browser = await playwright.chromium.launch();
  const sizes = { wide: { viewport: { width: 1400, height: 900 } }, phone: { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true } };
  // Another device's change, as Rivet Notes on a computer sends one: the note's text on the version it read.
  const elsewhere = async (p, change, tok = token) => {
    const now = await send("GET", fileUrl(p), tok);
    return call("PUT", fileUrl(p, now.version), tok, change(now.text), "text/plain");
  };
  const open = async (size, tok, note) => {
    const ctx = await browser.newContext(sizes[size]);
    await ctx.addCookies([{ name: "burrow_bubble", value: tok, url: base }]);
    const page = await ctx.newPage();
    page.on("pageerror", (e) => failures.push(size + ": page error " + e.message));
    // Every page the client loads: a note that follows the server never loads one again.
    page.loads = 0;
    page.on("framenavigated", (f) => f === page.mainFrame() && page.loads++);
    await page.goto(base + "/app/?look=modern&theme=light");
    await page.waitForSelector("[data-act=tab]");
    await page.locator("[data-act=tab][data-tab=notes]:visible").first().click();
    await page.waitForSelector("[data-act=ft-folder]");
    if (note) await show(page, size, note);
    return { ctx, page };
  };
  const show = async (page, size, note) => {
    const folder = note.includes("/") ? note.slice(0, note.lastIndexOf("/")) : "";
    if (folder && !(await page.locator('[data-act=note][data-path="' + note + '"]').count())) await page.click('[data-act=ft-folder][data-path="' + folder + '"]');
    await page.click('[data-act=note][data-path="' + note + '"]');
    await page.waitForSelector("#ed .el");
    await page.waitForFunction(() => ED.root && S.note && S.note.text != null && ED.base > 0);
    // Marks the editor and its first line, to tell later whether either was drawn again.
    await page.evaluate(() => ((document.getElementById("ed").kept = true), (document.getElementById("ed").firstChild.kept = true)));
  };
  const text = (page) => page.evaluate(() => (S.note && S.note.text != null && ED.root ? ED.lines.join("\n") : ""));
  const shows = (page, word) => page.evaluate((w) => Boolean(document.getElementById("ed")) && document.getElementById("ed").textContent.includes(w), word);
  const kept = (page) => page.evaluate(() => Boolean(document.getElementById("ed") && document.getElementById("ed").kept));
  const dialogs = (page) => page.evaluate(() => document.querySelectorAll("dialog[open], .sheet, .modal, [role=dialog], [role=alertdialog]").length);

  // --- Nothing typed: the new text shows in place -------------------------------------------
  {
    const a = await open("wide", token, "Ideas.md");
    const b = await open("wide", desk, "Ideas.md");
    // The second client reads further down, with its cursor in a line there.
    await b.page.locator("#ed .el", { hasText: "Idea 50 is worth" }).click();
    await b.page.keyboard.press("Home");
    for (let i = 0; i < 7; i++) await b.page.keyboard.press("ArrowRight");
    const where = () =>
      b.page.evaluate(() => {
        const s = edGetSel();
        const el = s && ED.root.children[s.l1];
        return s ? { line: ED.lines[s.l1], l: s.l1, o: s.o1, top: Math.round(el.getBoundingClientRect().top), scroll: document.getElementById("note").scrollTop, focused: document.activeElement === ED.root } : null;
      });
    const before = await where();
    ok("the second client's cursor is in a line down the page", before && before.line.startsWith("Idea 50 ") && before.o === 7 && before.scroll > 0, JSON.stringify(before));

    // The first client types, as a person does, and the second sees it without doing anything.
    await a.page.locator("#ed .el", { hasText: "Idea 3 is worth" }).click();
    await a.page.keyboard.press("End");
    await a.page.keyboard.type(" Seen at once.");
    const took = await until(() => shows(b.page, "Seen at once."));
    ok("what one client types shows in the other with the note still open", took > 0, "never showed");
    ok("it shows within three seconds of the typing", took > 0 && took < 3000, took + " ms");
    let after = await where();
    ok("the cursor is still in its line, at the same place in it", after && after.line === before.line && after.o === before.o && after.focused, JSON.stringify(after));
    ok("the editor wasn't drawn again", (await kept(b.page)) && (await b.page.evaluate(() => Boolean(ED.root.firstChild.kept))) && b.page.loads === 1, "loads " + b.page.loads);

    // Lines added above the cursor, from a device that isn't a browser: the cursor's line moves
    // down the note, and stays where it was on the page.
    await elsewhere("Ideas.md", (t) => t.replace("# Ideas\n\n", "# Ideas\n\nAdded at the top, one.\nAdded at the top, two.\nAdded at the top, three.\n\n").replace("Idea 78 is", "Idea 78, changed below, is"));
    ok("lines added above show", (await until(() => shows(b.page, "Added at the top, three."))) > 0);
    after = await where();
    ok("the cursor moved down with its line", after && after.line === before.line && after.l === before.l + 4 && after.o === before.o, JSON.stringify([before, after]));
    ok("its line is where it was on the page, so nothing jumped", after && Math.abs(after.top - before.top) <= 1, JSON.stringify([before, after]));
    ok("the change below shows too", await shows(b.page, "Idea 78, changed below, is"));
    ok("the lines that didn't change weren't drawn again", (await kept(b.page)) && (await b.page.evaluate(() => Boolean(ED.root.firstChild.kept))));
    ok("the note is clean and says it's synced", await b.page.evaluate(() => !ED.dirty && document.getElementById("ed-state").textContent === "Synced"));
    ok("the first client has the same text", (await until(async () => (await text(a.page)) === (await text(b.page)))) > 0);
    ok("typing goes on from the cursor", await (async () => {
      await b.page.keyboard.type("XY");
      return (await until(() => (onDisk("Ideas.md") || "").includes("Idea 50XY is worth"))) > 0;
    })(), onDisk("Ideas.md").split("\n").find((l) => l.includes("Idea 50")));

    // --- Typing: never replaced, merged on other lines ------------------------------------
    await until(() => shows(a.page, "Idea 50XY"));
    await b.page.locator("#ed .el", { hasText: "Idea 60 is worth" }).click();
    await b.page.keyboard.press("End");
    // Watches what's typed from the first key on: it must be in the page at every look.
    await b.page.evaluate(() => {
      window.lost = 0;
      window.watch = setInterval(() => window.typed && !document.getElementById("ed").textContent.includes(window.typed) && window.lost++, 20);
    });
    await b.page.keyboard.type(" Mine");
    await b.page.evaluate(() => (window.typed = "Idea 60 is worth a line of its own. Mine"));
    // Another device changes a different line while this is typed and not yet sent.
    await elsewhere("Ideas.md", (t) => t.replace("Idea 10 is", "Idea 10, from the other device, is"));
    await b.page.keyboard.type(" too");
    ok("typing isn't sent yet when the other change lands", await b.page.evaluate(() => ED.dirty || ED.saving));
    const merged = await until(() => { const d = onDisk("Ideas.md") || ""; return d.includes("own. Mine too") && d.includes("Idea 10, from the other device, is"); });
    ok("both changes are in the note on the server", merged > 0, (onDisk("Ideas.md") || "").split("\n").filter((l) => /Idea (10|60)/.test(l)).join(" | "));
    ok("the other device's line shows in the client that was typing", (await until(() => shows(b.page, "Idea 10, from the other device, is"))) > 0);
    ok("what was typed never left the page", await b.page.evaluate(() => (clearInterval(window.watch), window.lost === 0 && document.getElementById("ed").textContent.includes("own. Mine too"))));
    ok("no dialog came up over the typing", (await dialogs(b.page)) === 0 && (await b.page.evaluate(() => document.activeElement === ED.root)));
    ok("the first client has both too", (await until(async () => (await shows(a.page, "own. Mine too")) && (await shows(a.page, "from the other device")))) > 0);
    ok("merging left no conflict copy", copies().length === 0, copies().join(", "));

    // --- Typing on the same line as another device: a conflict copy, a banner, no dialog ---
    await b.page.locator("#ed .el", { hasText: "Idea 70 is worth" }).click();
    await b.page.keyboard.press("End");
    await b.page.keyboard.type(" Desk says this.");
    await elsewhere("Ideas.md", (t) => t.replace("Idea 70 is worth a line of its own.", "Idea 70 is worth two lines, says the laptop."));
    ok("the note says both versions were kept", (await until(() => b.page.evaluate(() => Boolean(document.querySelector(".cf-banner"))))) > 0);
    ok("the banner says what happened", ((await b.page.locator(".cf-banner").textContent()) || "").includes("This note was changed on two devices, and both versions were kept."));
    ok("the note shows the server's text", await shows(b.page, "says the laptop."));
    const copy = copies();
    ok("what was typed is kept beside the note as a conflict copy", copy.length === 1 && fs.readFileSync(copy[0], "utf8").includes("Desk says this.") && path.basename(copy[0]).startsWith("Ideas (conflict, Desk, "), copy.join(", "));
    ok("no dialog came up", (await dialogs(b.page)) === 0);
    ok("the tree marks the note and its copy", (await until(async () => (await b.page.locator(".cf-chip").count()) >= 2)) > 0);
    // The first client hears of the copy too, and its open note gets the banner in place.
    ok("the other client's open note gets the banner without being drawn again", (await until(() => a.page.evaluate(() => Boolean(document.querySelector(".cf-banner"))))) > 0 && (await kept(a.page)));
    await a.ctx.close();
    await b.ctx.close();
  }

  // --- Renamed, moved and deleted elsewhere ---------------------------------------------------
  {
    const a = await open("wide", token, "Plans/Q1 goals.md");
    const b = await open("wide", desk, "Plans/Q1 goals.md");
    const head = () => b.page.evaluate(() => [...document.querySelectorAll("#ed-title span")].map((s) => s.textContent));
    // Renamed from the first client's device, with the call its tree's Rename makes.
    await call("POST", "/api/v1/notes/Work/move", token, { from: "Plans/Q1 goals.md", to: "Plans/First quarter.md" });
    ok("a renamed note keeps open under its new name", (await until(async () => (await head())[0] === "First quarter")) > 0, JSON.stringify(await head()));
    ok("the tree has the new name and not the old", (await until(async () => (await b.page.locator('[data-act=note][data-path="Plans/First quarter.md"]').count()) === 1 && (await b.page.locator('[data-act=note][data-path="Plans/Q1 goals.md"]').count()) === 0)) > 0);
    ok("the tree marks it as the note open", (await b.page.locator('[data-act=note][data-path="Plans/First quarter.md"]').getAttribute("aria-current")) === "true");
    ok("the note wasn't drawn again for it", await kept(b.page));
    ok("the client that renamed it follows it too", (await until(() => a.page.evaluate(() => S.note && S.note.path === "Plans/First quarter.md" && !S.note.gone))) > 0);
    await b.page.locator("#ed .el", { hasText: "Ship sync for Notes" }).click();
    await b.page.keyboard.press("End");
    await b.page.keyboard.type(" and Calendar");
    ok("typing after the rename saves to the note's new place", (await until(() => (onDisk("Plans/First quarter.md") || "").includes("Ship sync for Notes and Calendar"))) > 0 && onDisk("Plans/Q1 goals.md") === null);

    // Moved to another folder while this client has typing not yet sent.
    await until(() => b.page.evaluate(() => !ED.dirty && !ED.saving));
    await b.page.keyboard.type(", typed while it moved");
    await call("POST", "/api/v1/notes/Work/move", token, { from: "Plans/First quarter.md", to: "Archive/First quarter.md" });
    ok("a note moved while it's typed in keeps the typing, at its new place", (await until(() => (onDisk("Archive/First quarter.md") || "").includes("typed while it moved"))) > 0, String(onDisk("Archive/First quarter.md")));
    ok("nothing is left at the old place", onDisk("Plans/First quarter.md") === null && copies().filter((c) => c.includes("First quarter")).length === 0);
    ok("its header names the new folder", (await head())[1].includes("Archive"), JSON.stringify(await head()));
    ok("the typing is still on the page, with the cursor in it", await b.page.evaluate(() => document.getElementById("ed").textContent.includes("typed while it moved") && document.activeElement === ED.root));

    // Deleted elsewhere: the note says so, in place of the text it had.
    await until(() => b.page.evaluate(() => !ED.dirty && !ED.saving));
    const gone = await call("POST", "/api/v1/notes/Work/remove", token, { path: "Archive/First quarter.md" });
    ok("a note deleted elsewhere says so", (await until(() => b.page.evaluate(() => Boolean(document.getElementById("ed-gone"))))) > 0);
    const said = await b.page.evaluate(() => (document.getElementById("ed-gone") || { textContent: "" }).textContent);
    ok("in plain words, with who deleted it", said.includes("This note was deleted") && said.includes("Laptop deleted it, and it's in the server's trash for 30 days."), said);
    ok("its old text is gone from the page", (await b.page.evaluate(() => !document.getElementById("ed") && !document.body.textContent.includes("Ship sync for Notes"))));
    ok("the tree doesn't list it", (await until(async () => (await b.page.locator('[data-act=note][data-path="Archive/First quarter.md"]').count()) === 0)) > 0);
    // Put back (the other device's Undo): the note shows again.
    await call("POST", "/api/v1/notes/Work/restore", token, { items: gone.undo });
    ok("put back elsewhere, it shows again", (await until(() => shows(b.page, "Ship sync for Notes and Calendar"))) > 0);

    // Deleted while this client has typing not yet sent: an edit wins over a delete, so it's saved again.
    await b.page.locator("#ed .el", { hasText: "Plan the spring release" }).click();
    await b.page.keyboard.press("End");
    await b.page.keyboard.type(" in March");
    await call("POST", "/api/v1/notes/Work/remove", token, { path: "Archive/First quarter.md" });
    ok("typing on a note deleted elsewhere saves it again", (await until(() => (onDisk("Archive/First quarter.md") || "").includes("Plan the spring release in March"))) > 0);
    ok("and the note stays on the page", (await shows(b.page, "in March")) && !(await b.page.evaluate(() => Boolean(document.getElementById("ed-gone")))));
    await a.ctx.close();
    await b.ctx.close();
  }

  // --- Away and back: offline, and behind another app on a phone ---------------------------------
  {
    const b = await open("phone", phone, "Trip.md");
    await b.ctx.setOffline(true);
    await b.page.evaluate(() => window.dispatchEvent(new Event("offline")));
    await elsewhere("Trip.md", (t) => t + "Changed while the phone was offline.\n");
    await sleep(600);
    ok("offline, the phone still shows what it had", !(await shows(b.page, "Changed while the phone was offline.")) && (await shows(b.page, "Pack on Thursday.")));
    await b.ctx.setOffline(false);
    ok("back online, the open note catches up", (await until(() => shows(b.page, "Changed while the phone was offline."), 15000)) > 0);
    ok("without loading the page again", b.page.loads === 1, "loads " + b.page.loads);

    // Behind another app, a phone's stream goes quiet without ending. Coming back to the front
    // reads what was missed. (First the app settles from coming back online, which follows the
    // streams anew and draws everything again.)
    await sleep(4000);
    await b.page.evaluate(() => (NL.es.close(), (document.getElementById("ed").kept = true)));
    await elsewhere("Trip.md", (t) => t + "Changed while the phone was behind another app.\n");
    await sleep(600);
    ok("with its stream quiet the phone hasn't heard", !(await shows(b.page, "behind another app")));
    await b.page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
    ok("back in front, the open note catches up", (await until(() => shows(b.page, "Changed while the phone was behind another app."))) > 0 && (await kept(b.page)));

    // A change made offline on the phone, to lines another device changed too, goes through the same merge when it's back.
    await b.page.tap("[data-ed=write]");
    await b.ctx.setOffline(true);
    await b.page.evaluate(() => window.dispatchEvent(new Event("offline")));
    await b.page.keyboard.type("Typed on the phone, offline.");
    await elsewhere("Trip.md", (t) => t.replace("Pack on Thursday.", "Pack on Wednesday."));
    await sleep(1500);
    await b.ctx.setOffline(false);
    await b.page.evaluate(() => window.dispatchEvent(new Event("online")));
    ok("typing done offline merges with the other device's change", (await until(() => { const d = onDisk("Trip.md") || ""; return d.includes("Typed on the phone, offline.") && d.includes("Pack on Wednesday."); }, 15000)) > 0, String(onDisk("Trip.md")));
    ok("and the phone shows both", (await until(async () => (await shows(b.page, "Pack on Wednesday.")) && (await shows(b.page, "Typed on the phone, offline.")), 15000)) > 0);
    await b.ctx.close();
  }

  // --- The tree and Todos ---------------------------------------------------------------------------
  {
    // The tree alone, with no note open, on a phone.
    const p = await open("phone", phone);
    await call("PUT", fileUrl("Fresh from the laptop.md", 0), token, "# Fresh\n\nMade elsewhere.\n", "text/plain");
    ok("a note made elsewhere shows in the phone's list", (await until(async () => (await p.page.locator('[data-act=note][data-path="Fresh from the laptop.md"]').count()) === 1)) > 0);
    await call("POST", "/api/v1/notes/Work/remove", token, { path: "Fresh from the laptop.md" });
    ok("and leaves it when it's deleted", (await until(async () => (await p.page.locator('[data-act=note][data-path="Fresh from the laptop.md"]').count()) === 0)) > 0);
    // Todos, on the same phone.
    await p.page.evaluate(() => openTab("todos"));
    await p.page.click("[data-act=td-group][data-group=anytime]");
    ok("Todos lists the vault's todos", (await until(async () => ((await p.page.locator("#app").textContent()) || "").includes("Book the venue"))) > 0, ((await p.page.locator("#app").textContent()) || "").slice(0, 300));
    await elsewhere("Plans/Launch.md", (t) => t + "- [ ] Order the cake #task\n");
    ok("a todo added in a note elsewhere shows in Todos", (await until(async () => ((await p.page.locator("#app").textContent()) || "").includes("Order the cake"))) > 0);
    await elsewhere("Plans/Launch.md", (t) => t.replace("- [ ] Book the venue #task\n", ""));
    ok("and one taken out leaves it", (await until(async () => !((await p.page.locator("#app").textContent()) || "").includes("Book the venue"))) > 0);
    await p.ctx.close();

    // The tree beside an open note, in a wide window.
    const w = await open("wide", desk, "Trip.md");
    await call("PUT", fileUrl("Plans/Venue.md", 0), token, "---\ntitle: The venue\n---\n\nBy the river.\n", "text/plain");
    ok("a note made elsewhere shows in the tree beside the open note", (await until(async () => (await w.page.locator('[data-act=note][data-path="Plans/Venue.md"]').count()) === 1 || ((await w.page.locator('[data-act=ft-folder][data-path="Plans"]').textContent()) || "").includes("3"))) > 0);
    ok("with the open note left as it was", await kept(w.page));
    // The open note's title, when its front matter changes elsewhere.
    await elsewhere("Trip.md", (t) => '---\ntitle: "Trip to the coast"\n---\n' + t);
    ok("a title changed elsewhere shows in the header and the tree", (await until(async () => (await w.page.locator("#ed-title span").first().textContent()) === "Trip to the coast" && ((await w.page.locator('[data-act=note][data-path="Trip.md"]').textContent()) || "").includes("Trip to the coast"))) > 0);
    await w.ctx.close();
  }

  // --- A guest, with the vault shared to read ---------------------------------------------------------
  {
    const g = await open("wide", guest, "Recipes/Pancakes.md");
    ok("the guest's note is to read", await g.page.evaluate(() => !document.getElementById("ed").isContentEditable && document.getElementById("ed-state").textContent === "To read"));
    await elsewhere("Recipes/Pancakes.md", (t) => t + "- 1 cup of milk\n");
    const took = await until(() => shows(g.page, "1 cup of milk"));
    ok("a guest reading a share sees a change with the note open", took > 0 && took < 3000, took + " ms");
    ok("in place, and still to read", (await kept(g.page)) && (await g.page.evaluate(() => !document.getElementById("ed").isContentEditable)));
    await call("POST", "/api/v1/notes/Work/move", token, { from: "Recipes/Pancakes.md", to: "Recipes/Sunday pancakes.md" });
    ok("the guest follows a rename", (await until(async () => (await g.page.locator("#ed-title span").first().textContent()) === "Sunday pancakes")) > 0);
    const share = await g.page.evaluate(() => S.vault);
    const tried = await send("PUT", "/api/v1/shared-notes/" + encodeURIComponent(share.slice(1)) + "/file?path=" + encodeURIComponent("Recipes/Sunday pancakes.md") + "&base=" + (await g.page.evaluate(() => ED.base)), guest, "# Mine now\n", "text/plain");
    ok("and still can't change anything", tried.status === 403 && (onDisk("Recipes/Sunday pancakes.md") || "").includes("1 cup of milk"), String(tried.status));
    await call("POST", "/api/v1/notes/Work/remove", token, { path: "Recipes/Sunday pancakes.md" });
    ok("a note deleted by its owner says so to the guest", (await until(() => g.page.evaluate(() => Boolean(document.getElementById("ed-gone"))))) > 0);
    await g.ctx.close();
  }

  // The board follows the server's board events: a card another device adds, moves or deletes
  // shows on a board that's open, in a wide window and on a phone, with nothing read again; and a
  // guest's board of a shared room follows through the share, with only what a card's face shows.
  {
    const rivets = {};
    for (const name of ["Nova", "Kai"]) rivets[name] = (await call("POST", "/api/v1/riveting/rivets", token, { name, title: "Travel", model: "claude" })).id;
    const room = await call("POST", "/api/v1/riveting/rooms", token, { name: "Trip", members: [rivets.Nova, rivets.Kai], lead: rivets.Nova });
    const invite = await call("POST", "/api/v1/shares", token, { kind: "room", thing: room.id, access: "edit", board: true, name: "Ana" });
    const ana = (await call("POST", "/api/v1/join", null, { code: invite.code, name: "Ana", device: "Phone" })).token;
    const board = async (size, tok, go) => {
      const ctx = await browser.newContext(sizes[size]);
      await ctx.addCookies([{ name: "burrow_bubble", value: tok, url: base }]);
      const page = await ctx.newPage();
      page.on("pageerror", (e) => failures.push(size + " board: page error " + e.message));
      await page.goto(base + "/");
      await page.waitForFunction(() => typeof S !== "undefined" && S.ov);
      await page.evaluate(go);
      await page.waitForSelector("#board");
      // The board is read before anything changes, so what shows afterwards came by its events.
      await page.waitForFunction(() => S.board || (S.conv && S.extra[S.conv] && S.extra[S.conv].board));
      // Set once the board is up: a page that loads again loses it.
      await page.evaluate(() => (window.keptSince = 1));
      return { ctx, page };
    };
    const own = () => openTab("board");
    // A wide window keeps the board among the Rivets' views, opened from the sidebar.
    const w = await board("wide", desk, async () => {
      await openTab("rivets");
      document.querySelector('[data-act="rv-view"][data-view="board"]').click();
    });
    const p = await board("phone", phone, own);
    const column = (page, title) => page.evaluate((t) => [...document.querySelectorAll("#board .col")].filter((c) => [...c.querySelectorAll(".bcard .ttl")].some((x) => x.textContent === t)).map((c) => c.querySelector(".hd .t").textContent).join(), title);
    const same = (page) => page.evaluate(() => window.keptSince === 1);
    ok("the server says what each device may do to cards", JSON.stringify(await w.page.evaluate(() => S.ov.board)) === JSON.stringify({ add: true, change: true, delete: true }) && (await p.page.evaluate(() => S.ov.board.delete)) === false);
    ok("and is told the zone the device is in", (await until(async () => (await call("GET", "/api/v1/riveting", token)).zone === (await w.page.evaluate(() => Intl.DateTimeFormat().resolvedOptions().timeZone)))) > 0);

    const made = await call("POST", "/api/v1/riveting/board/cards", token, { title: "Order the cake", rivet: rivets.Nova, priority: "high", notes: "No nuts." });
    for (const [name, c] of [["a wide window", w], ["a phone", p]]) {
      const took = await until(async () => (await column(c.page, "Order the cake")) === "To do");
      ok("a card added elsewhere shows on " + name + "'s open board", took > 0 && took < 3000, took + " ms");
    }
    await call("PATCH", "/api/v1/riveting/board/cards/" + made.id, phone, { state: "working", title: "Order the chocolate cake" });
    for (const [name, c] of [["a wide window", w], ["a phone", p]]) ok("a card moved and renamed elsewhere moves on " + name, (await until(async () => (await column(c.page, "Order the chocolate cake")) === "Working")) > 0 && (await column(c.page, "Order the cake")) === "");

    // Ana, a guest of Trip, with its board open on her phone.
    const g = await board("phone", ana, async () => {
      const key = S.shared[0].conv;
      S.pane[key] = "board";
      await openConv(key);
      await loadExtra(key, "board");
      draw();
    });
    const share = await g.page.evaluate(() => S.shared[0].share);
    await call("POST", "/api/v1/shared-rooms/" + share + "/board", ana, { title: "Find a dinner place", rivet: "Kai" });
    ok("a guest's board of a shared room shows a card added to it", (await until(async () => (await column(g.page, "Find a dinner place")) === "To do")) > 0);
    ok("and the owner's open boards show it too", (await until(async () => (await column(w.page, "Find a dinner place")) === "To do" && (await column(p.page, "Find a dinner place")) === "To do")) > 0);
    const dinner = (await call("GET", "/api/v1/riveting/board", token)).tasks.find((t) => t.title === "Find a dinner place");
    ok("the owner sees which guest made it", dinner && dinner.by && dinner.by.who === "guest" && dinner.by.name === "Ana", JSON.stringify(dinner && dinner.by));
    // The owner's notes on the room's card, and a move: the guest sees the move and never the notes.
    await call("PATCH", "/api/v1/riveting/board/cards/" + dinner.id, token, { notes: "Budget secret: 600.", state: "done", priority: "urgent" });
    ok("a change the owner makes to the room's card reaches the guest's board", (await until(async () => (await column(g.page, "Find a dinner place")) === "Done")) > 0);
    const seen = await g.page.evaluate(() => JSON.stringify([S.extra, S.board, S.ov]));
    ok("a guest's page holds no notes, no history and none of the owner's own cards", !/secret|\b600\b|notes|history|chocolate|No nuts/.test(seen), seen.slice(0, 300));
    ok("and a guest can't change or delete a card", (await send("PATCH", "/api/v1/riveting/board/cards/" + dinner.id, ana, { state: "todo" })).status >= 403 && (await send("DELETE", "/api/v1/riveting/board/cards/" + made.id, ana)).status >= 403);

    ok("a phone's pairing can't delete a card", (await send("DELETE", "/api/v1/riveting/board/cards/" + made.id, phone)).status === 403);
    await call("DELETE", "/api/v1/riveting/board/cards/" + made.id, desk);
    for (const [name, c] of [["a wide window", w], ["a phone", p]]) ok("a card deleted elsewhere leaves " + name + "'s board", (await until(async () => (await column(c.page, "Order the chocolate cake")) === "")) > 0);
    ok("none of the three pages was loaded again", (await same(w.page)) && (await same(p.page)) && (await same(g.page)));
    for (const c of [w, p, g]) await c.ctx.close();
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
console.log("All " + checked + " checks passed: an open note, the tree, Todos and the board follow changes made elsewhere, typing is never replaced, and a guest sees them and can't make any.");
