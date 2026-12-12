"use strict";
// Getting in: setting the server up, pairing a browser or a phone, joining with an invite, and
// approving an AI agent's sign-in, each a screen of its own. Then the first-run guide, which walks
// through pairing a computer and a phone and shows each device as it pairs.

// A pairing or invite link carries its secret after #, so it never reaches a proxy's log.
let secret = (location.pathname === "/pair" || location.pathname === "/join") && location.hash.length > 1 ? location.hash.slice(1) : "";

function site(inner) {
  app.dataset.view = "";
  app.innerHTML = '<div class="site"><div class="site-top"><img src="icon.svg" alt=""><span class="name">Burrow Bubble</span></div><main>' + inner + "</main></div>";
}

// A name for this device that tells it apart in the device list: "Firefox on Linux", "iPhone".
function deviceGuess() {
  const ua = navigator.userAgent;
  if (/iPhone/.test(ua)) return "iPhone";
  if (/iPad/.test(ua)) return "iPad";
  if (/Android/.test(ua)) return /Mobile/.test(ua) ? "Android phone" : "Android tablet";
  const browser = /Firefox\//.test(ua) ? "Firefox" : /Edg\//.test(ua) ? "Edge" : /Chrome\//.test(ua) ? "Chrome" : /Safari\//.test(ua) ? "Safari" : "Browser";
  const os = /Windows/.test(ua) ? "Windows" : /Mac OS X/.test(ua) ? "Mac" : /CrOS/.test(ua) ? "ChromeOS" : /Linux/.test(ua) ? "Linux" : "";
  return os ? browser + " on " + os : browser;
}

// The code as it's typed: digits only, in two groups of three.
function codeField(el) {
  el.addEventListener("input", () => {
    const d = el.value.replace(/\D/g, "").slice(0, 6);
    el.value = d.length > 3 ? d.slice(0, 3) + " " + d.slice(3) : d;
  });
}

function busy_(button, on) {
  button.disabled = on;
  if (on) button.setAttribute("aria-busy", "true");
  else button.removeAttribute("aria-busy");
}

// After setup, pairing or joining: the app, from the top.
function enter() {
  if (location.pathname === "/pair" || location.pathname === "/join") history.replaceState(null, "", "/");
  boot();
}

function drawSetup() {
  site(
    '<form id="setup" class="card pad stack" novalidate autocomplete="off">' +
      '<div class="steps" aria-hidden="true"><i class="on"></i><i id="setup-dot"></i></div>' +
      '<div id="setup-1" class="stack"><span class="chip accent">Step 1 of 2</span><h2>Set up Burrow Bubble</h2><p class="muted">Enter the setup code from this server\'s log. It works for 30 minutes.</p>' +
      '<label class="field"><span>Setup code</span><input class="input code long" id="setup-code" autocomplete="one-time-code" autocapitalize="none" spellcheck="false" placeholder="abcd-efgh-ijkl-mnop-qrst-uvwx" maxlength="200"></label>' +
      '<button class="btn accent big wide">Continue</button></div>' +
      '<div id="setup-2" class="stack" hidden><span class="chip">Step 2 of 2</span><h2>Make yourself the owner</h2><p class="muted">You become this server\'s owner, and this browser becomes your first device.</p>' +
      '<label class="field"><span>Your name</span><input class="input" id="setup-name" autocomplete="name" maxlength="60"></label>' +
      '<label class="field"><span>This device\'s name</span><input class="input" id="setup-device" maxlength="60"></label><p class="hint">It shows in your device list, so you can tell your devices apart.</p>' +
      '<button class="btn accent big wide" id="setup-go">Set Up</button><button type="button" class="btn ghost big wide" id="setup-back">Back</button></div>' +
      '<div class="err" id="setup-err" role="alert"></div></form>'
  );
  const err = $("#setup-err");
  const step = (n) => {
    $("#setup-1").hidden = n !== 1;
    $("#setup-2").hidden = n !== 2;
    $("#setup-dot").className = n === 2 ? "on" : "";
    $(n === 1 ? "#setup-code" : "#setup-name").focus();
  };
  $("#setup-device").value = deviceGuess();
  $("#setup-back").onclick = () => ((err.textContent = ""), step(1));
  $("#setup").onsubmit = async (e) => {
    e.preventDefault();
    if (!$("#setup-1").hidden) {
      // The server checks the code with the rest; this only catches one that's too short to be one.
      if ($("#setup-code").value.replace(/[^a-z0-9]/gi, "").length < 6) return (err.textContent = "That's too short for the setup code. It's in the server's log.");
      err.textContent = "";
      return step(2);
    }
    if (!$("#setup-name").value.trim() || !$("#setup-device").value.trim()) return (err.textContent = "Give your name and this device's.");
    const go = $("#setup-go");
    busy_(go, true);
    try {
      await api("POST", "/api/v1/setup", { code: $("#setup-code").value, name: $("#setup-name").value, device: $("#setup-device").value, browser: true });
      S.welcome = true;
      history.replaceState(null, "", "/");
      return boot();
    } catch (x) {
      if (x.status === 403) step(1);
      err.textContent = x.message;
    }
    busy_(go, false);
  };
  $("#setup-code").focus();
}

function drawPair(note) {
  const phone = /iPhone|iPad|Android/.test(navigator.userAgent);
  site(
    '<form id="pair" class="card pad stack" autocomplete="off">' +
      "<div><h2>Pair this device</h2><p class=\"muted\">" + (secret ? "This link pairs this device. Give it a name." : "On a paired computer, open Burrow Bubble in Preferences and choose Pair a Device. Enter the code it shows here.") + "</p></div>" +
      (secret ? "" : '<label class="field"><span>Pairing code</span><input class="input code" id="code" inputmode="numeric" autocomplete="one-time-code" placeholder="000 000" maxlength="9" required></label>') +
      '<label class="field"><span>This device\'s name</span><input class="input" id="device" maxlength="60" required></label>' +
      '<button class="btn accent big wide" id="pair-go">' + I(phone ? "phone" : "computer") + "Pair</button>" +
      '<div class="err" id="pair-err" role="alert">' + esc(note || "") + "</div>" +
      "</form>" +
      '<p class="hint">A code works once, for 2 minutes. A phone can read and write to your Rivets, but can\'t pair devices or sign in to providers.</p>'
  );
  const device = $("#device");
  device.value = deviceGuess();
  if ($("#code")) codeField($("#code"));
  $("#pair").addEventListener("submit", async (e) => {
    e.preventDefault();
    const go = $("#pair-go");
    busy_(go, true);
    try {
      await api("POST", "/api/v1/pair", { code: secret || $("#code").value.replace(/\s/g, ""), device: device.value.trim(), browser: true });
      secret = "";
      return enter();
    } catch (err) {
      // A used or expired link can't work again, so the page goes back to asking for a code.
      if (secret) {
        secret = "";
        history.replaceState(null, "", location.pathname);
        return drawPair(err.message);
      }
      $("#pair-err").textContent = err.message;
      busy_(go, false);
    }
  });
  ($("#code") || device).focus();
}

// Joining with an invite: the link carries its secret, or the person types the code.
async function drawJoin() {
  let title = "Join this Burrow Bubble";
  let hint = secret ? "" : "Enter the invite code you were given.";
  let what = "You get your own Rivets, notes, calendars and bookmarks here, kept apart from everyone else's.";
  if (secret) {
    try {
      const v = await api("POST", "/api/v1/join/look", { code: secret });
      if (v.share) {
        const room = v.share.kind === "room";
        const noun = { room: "room", calendar: "calendar", contacts: "address book", bookmarks: "bookmark group" }[v.share.kind] || "vault";
        title = v.by + " shared the " + noun + " " + (v.share.name || v.share.thing) + " with you";
        hint = "You'll be able to " + (v.share.access === "edit" ? (room ? "read it and write in it" : "read and change it") : "read it") + ". Give your name and this device's.";
        what = "You join as a guest: you see only what's shared with you, with no Burrow Bubble of your own.";
      } else {
        title = v.by + " invited you to their Burrow Bubble";
        hint = "You'll join as a teammate. Give your name and this device's.";
      }
    } catch (e) {
      secret = "";
      hint = e.message + " Or enter a code you were given.";
    }
  }
  if (S.me) hint += " This browser is paired for " + S.me.person.name + " now; joining pairs it for you instead.";
  site(
    '<form id="join" class="card pad stack" autocomplete="off"><span class="chip warn">Invite</span><div><h2>' + esc(title) + '</h2><p class="muted">' + esc(hint.trim()) + "</p></div>" +
      (secret ? "" : '<label class="field"><span>Invite code</span><input class="input code" id="join-code" autocapitalize="characters" spellcheck="false" placeholder="ABCD-EFGH" maxlength="12"></label>') +
      '<label class="field"><span>Your name</span><input class="input" id="join-name" autocomplete="name" maxlength="60"></label>' +
      '<label class="field"><span>This device\'s name</span><input class="input" id="join-device" maxlength="60"></label>' +
      '<p class="hint">' + esc(what) + "</p>" +
      '<button class="btn accent big wide" id="join-go">Join</button><div class="err" id="join-err" role="alert"></div></form>'
  );
  $("#join-device").value = deviceGuess();
  $("#join").onsubmit = async (e) => {
    e.preventDefault();
    const go = $("#join-go");
    busy_(go, true);
    try {
      await api("POST", "/api/v1/join", { code: secret || $("#join-code").value, name: $("#join-name").value, device: $("#join-device").value, browser: true });
      secret = "";
      S.welcome = true;
      return enter();
    } catch (x) {
      $("#join-err").textContent = x.message;
      busy_(go, false);
    }
  };
  ($("#join-code") || $("#join-name")).focus();
}

// An agent's sign-in: what it asks for, unchecked, then back to the agent with a code or a no.
async function drawApprove() {
  const asking = location.search.slice(1);
  const page = (title, text, body) => site('<form id="approve" class="card pad stack"><span class="chip accent">Sign-in</span><div><h2>' + esc(title) + '</h2><p class="muted">' + esc(text) + "</p></div>" + (body || "") + "</form>");
  if (S.me.device.scope !== "full") return page("Approve this on a computer", "A phone can't let an agent use your data. Open this link in a browser paired as a computer.");
  let ask;
  try {
    ask = await api("POST", "/api/v1/agents/request", { query: asking });
  } catch (e) {
    return page("This sign-in can't be used", e.message);
  }
  page(ask.name + " wants to use Burrow Bubble", "Tick what it may do. It goes back to " + ask.returns_to + " after you choose, and you can forget it in Preferences, on the AI agents page, any time.", '<div id="ap-rights"></div>' + (ask.readable ? "" : '<p class="hint">AI can\'t read any of your vaults yet. Choose which it can in Preferences, on the AI access page.</p>') + '<div class="err" id="ap-err" role="alert"></div><div class="ends"><button type="button" class="btn ghost" id="ap-no">Decline</button><button class="btn accent" id="ap-yes">Approve</button></div>');
  const rights = rightsBoxes(["notes:read", "notes:change"]);
  $("#ap-rights").replaceWith(rights);
  const answer = async (yes) => {
    try {
      if (yes && !ask.on) await api("PUT", "/api/v1/agents/access", { on: true });
      const { go } = await api("POST", "/api/v1/agents/approve", { query: asking, rights: yes ? ticked(rights) : [], approve: yes });
      location.replace(go);
    } catch (e) {
      $("#ap-err").textContent = e.message;
    }
  };
  $("#approve").onsubmit = (e) => {
    e.preventDefault();
    if (!ticked(rights).length) return ($("#ap-err").textContent = "Tick at least one thing it may do, or decline.");
    answer(true);
  };
  $("#ap-no").onclick = () => answer(false);
}

// --- The first-run guide ---------------------------------------------------------------------
// Shown over the app after setup, and again from Preferences, on the About page. It pairs with the
// same codes as the Devices page, and its list of devices fills in as each one pairs.

const W = { step: 0, box: null, kind: "", added: [], devices: [], poll: 0 };
const STEPS = ["Welcome", "Pair a computer", "Pair your phone", "Done"];

function openWelcome() {
  S.welcome = false;
  closeWelcome();
  Object.assign(W, { step: 0, box: null, kind: "", added: [], devices: [] });
  const wrap = document.createElement("div");
  wrap.id = "welcome";
  wrap.className = "welcome";
  wrap.setAttribute("role", "dialog");
  wrap.setAttribute("aria-modal", "true");
  wrap.setAttribute("aria-labelledby", "w-title");
  document.body.append(wrap);
  wrap.addEventListener("click", welcomeClick);
  wrap.addEventListener("keydown", (e) => e.key === "Escape" && finishWelcome());
  drawWelcome();
  loadDevices();
  W.poll = setInterval(loadDevices, 4000);
}

function closeWelcome() {
  clearInterval(W.poll);
  stopPairing();
  const old = document.getElementById("welcome");
  if (old) old.remove();
}

// Closes the guide for good on this person's devices; it's still in Preferences, on the About page.
function finishWelcome() {
  closeWelcome();
  if (S.web.welcome !== "done") setWeb("welcome", "done").catch(() => {});
  draw();
}

async function loadDevices() {
  try {
    W.devices = (await api("GET", "/api/v1/devices")).devices;
  } catch (e) {
    return;
  }
  const list = document.getElementById("w-devices");
  if (list) list.innerHTML = devicesHtml();
  const rail = document.getElementById("w-rail");
  if (rail) rail.innerHTML = railHtml();
}

const computers = () => W.devices.filter((d) => d.kind !== "phone");
const phones = () => W.devices.filter((d) => d.kind === "phone");

function devicesHtml() {
  if (!W.devices.length) return '<p class="muted small">Loading…</p>';
  return W.devices
    .slice()
    .sort((a, b) => a.created - b.created)
    .map((d) => '<div class="w-dev' + (W.added.includes(d.id) ? " new" : "") + '"><span class="tile">' + I(d.kind === "phone" ? "phone" : "computer") + '</span><span class="grow"><span class="ttl ell block">' + esc(d.name) + '</span><span class="sub block">' + (d.this_device ? "This browser" : d.kind === "phone" ? "Phone" : "Computer") + "</span></span>" + I("check", "sm ok") + "</div>")
    .join("");
}

// The steps down the side: each one ticked once it's done.
function railHtml() {
  const done = [W.step > 0, computers().length > 1, phones().length > 0, false];
  return STEPS.map((s, i) => '<li class="' + (i === W.step ? "on" : "") + (done[i] ? " done" : "") + '"><span class="num">' + (done[i] ? I("check", "sm") : i + 1) + "</span>" + s + "</li>").join("");
}

function drawWelcome() {
  const wrap = document.getElementById("welcome");
  if (!wrap) return;
  const name = S.me.person.name;
  let main = "";
  const foot = (back, next, nextLabel) => '<div class="w-foot">' + (back ? '<button class="btn ghost" data-w="back">' + I("back") + "Back</button>" : "") + '<span class="grow"></span>' + (next ? '<button class="btn accent" data-w="next">' + nextLabel + I("next") + "</button>" : "") + "</div>";
  const pairCard = (kind) => {
    if (W.kind === kind && W.box) return '<div class="card pad w-pair" id="w-pair"></div>';
    const paired = (kind === "phone" ? phones() : computers().filter((d) => !d.this_device)).filter((d) => W.added.includes(d.id));
    const done = paired.length ? '<p class="w-ok">' + I("check") + esc(paired.map((d) => d.name).join(", ")) + (paired.length === 1 ? " is" : " are") + " paired.</p>" : "";
    return '<div class="card pad w-pair">' + done + '<p class="muted small">' + (kind === "phone" ? "A code for a phone works once, for 2 minutes." : "A code works once, for 2 minutes, and pairs every app on that computer.") + '</p><button class="btn accent big" data-w="code" data-kind="' + kind + '">' + I(kind) + (paired.length ? (kind === "phone" ? "Pair Another Phone" : "Pair Another Computer") : "Make a Code") + "</button></div>";
  };
  if (W.step === 0) {
    const tiles = APPS.map((a) => '<div class="w-app"><span class="tile">' + I(a.icon) + '</span><span class="ttl">' + a.label + '</span><span class="sub">' + esc(a.about) + "</span></div>").join("");
    main =
      '<span class="chip accent">' + (S.me.person.role === "owner" ? "Your server is ready" : "You're in") + '</span><h2 id="w-title">Welcome to Burrow Bubble, ' + esc(name) + '</h2><p class="lead">Pair your computers and your phone with it, and your Rivets, notes, calendars and bookmarks are the same on each. It takes a few minutes.</p><div class="w-apps">' + tiles + "</div>" +
      '<div class="w-foot"><button class="btn ghost" data-w="skip">Not Now</button><span class="grow"></span><button class="btn accent big" data-w="next">Get Started' + I("next") + '</button></div><p class="hint">This guide stays in Preferences, on the About page.</p>';
  } else if (W.step === 1) {
    main =
      '<span class="chip">Step 2 of 4</span><h2 id="w-title">Pair a computer</h2><p class="lead">Rivet\'s apps on a computer reach this server once the computer is paired.</p>' +
      '<div class="w-cols"><ol class="w-steps"><li>On the computer, open Riveting, Rivet Notes, Rivet Calendar or Rivet Bookmarks, and find Burrow Bubble in its Preferences.</li>' +
      "<li>Enter this server's address, <b>" + esc(location.host) + "</b>, and the code from here, then choose Pair.</li>" +
      "<li>Turn on what you want in each app:</li></ol>" + pairCard("computer") + "</div>" +
      '<div class="boxed w-switches">' +
      [["chat", "Riveting", "Move My Rivets, so they answer from the server"], ["note", "Rivet Notes", "Sync with Burrow Bubble, for each vault"], ["cal", "Rivet Calendar", "Add Account, then Burrow Bubble"], ["mark", "Rivet Bookmarks", "Sync bookmarks"]].map(([icon, app_, what]) => '<div class="setrow"><span class="tile">' + I(icon) + '</span><div class="grow"><div class="ttl">' + app_ + '</div><div class="sub">' + what + "</div></div></div>").join("") +
      "</div>" + foot(true, true, computers().length > 1 ? "Next" : "Skip This Step");
  } else if (W.step === 2) {
    main =
      '<span class="chip">Step 3 of 4</span><h2 id="w-title">Pair your phone</h2><p class="lead">Burrow Bubble is an app on your phone too: your Rivets, the board, notes, calendar and bookmarks.</p>' +
      '<div class="w-cols"><ol class="w-steps"><li>Make a code, then scan it with your phone\'s camera. Or open <b>' + esc(location.host) + "/app/</b> on the phone and enter the code.</li>" +
      "<li>Give the phone a name and choose Pair.</li>" +
      "<li>Add it to your home screen: in Safari, choose Share, then Add to Home Screen; in Chrome, open the menu, then Add to Home screen.</li>" +
      "<li>Open it from your home screen, then turn on notifications in Preferences, on the Devices page.</li></ol>" + pairCard("phone") + "</div>" + foot(true, true, phones().length ? "Next" : "Skip This Step");
  } else {
    main =
      '<span class="chip ok">All set</span><h2 id="w-title">You\'re set</h2><p class="lead">' + (W.devices.length > 1 ? "These devices reach your Burrow now." : "Pair more devices any time in Preferences, on the Devices page.") + '</p><div class="w-done" id="w-devices">' + devicesHtml() + "</div>" +
      '<p class="muted">Choose which apps show in Preferences, on the Apps page.</p>' + '<div class="w-foot"><button class="btn ghost" data-w="back">' + I("back") + 'Back</button><span class="grow"></span><button class="btn accent big" data-w="done">Open Burrow Bubble</button></div>';
  }
  wrap.innerHTML =
    '<div class="w-frame"><aside class="w-side"><div class="w-brand"><img src="icon.svg" alt=""><span>Burrow Bubble</span></div><ol class="w-rail" id="w-rail">' + railHtml() + '</ol>' +
    (W.step === 3 ? "" : '<div class="w-paired"><div class="hd"><span class="t">Paired so far</span></div><div id="w-devices">' + devicesHtml() + "</div></div>") +
    '</aside><section class="w-main">' + main + '</section><button class="btn ghost icon w-close" data-w="skip" aria-label="Close" title="Close">' + I("close") + "</button></div>";
  if (W.box && document.getElementById("w-pair")) document.getElementById("w-pair").append(W.box);
  const first = wrap.querySelector("[data-w=next], [data-w=done]");
  if (first) first.focus({ preventScroll: true });
}

async function welcomeClick(e) {
  const el = e.target.closest("[data-w]");
  if (!el || el.disabled) return;
  const w = el.dataset.w;
  if (w === "skip" || w === "done") return finishWelcome();
  if (w === "next" || w === "back") {
    stopPairing();
    W.box = null;
    W.kind = "";
    W.step = Math.max(0, Math.min(3, W.step + (w === "next" ? 1 : -1)));
    await loadDevices();
    return drawWelcome();
  }
  if (w === "code") {
    busy_(el, true);
    const kind = el.dataset.kind;
    try {
      const box = await pairingBox(kind, async (d) => {
        W.added.push(d.id);
        W.box = null;
        W.kind = "";
        await loadDevices();
        drawWelcome();
      });
      W.box = h("div", {}, [h("h3", { text: kind === "phone" ? "Scan this with your phone" : "Enter this on the computer" }), box, h("p", { class: "muted small w-wait" }, [h("span", { class: "spin" }), " Waiting for the " + kind + " to pair…"])]);
      W.kind = kind;
      drawWelcome();
    } catch (x) {
      busy_(el, false);
      toast(x.message);
    }
  }
}
