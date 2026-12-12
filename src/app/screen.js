"use strict";
// A Rivet's screen, live, over everything: opened by Watch Screen in the Rivet's details. The
// server sends what changed on the screen as pictures in an event stream; this draws each one
// where it goes. Take Over sends this device's clicks, keys, typing and scrolling to the screen,
// while the Rivet's tools wait, until Hand Back. A paired computer takes over; a phone
// watches. Taps click on a touch screen, a long press is a right click, a drag scrolls, and the
// Keyboard button types.

const SC = { r: null, es: null, el: null, ctx: null, state: null, drawn: Promise.resolve(), ping: 0, text: "", typing: 0, moved: 0, touch: null, wheel: 0 };
const scPath = (id) => "/api/v1/riveting/rivets/" + encodeURIComponent(id) + "/screen";
const scMine = () => SC.state && SC.state.holder && S.me && SC.state.holder.device === S.me.device.id;
// The states that end the stream, each shown in place of the screen.
const SC_ENDS = ["asleep", "no-screen", "unavailable", "refused", "ended"];

function watchScreen(r) {
  scClose(true);
  SC.r = r;
  SC.state = { state: "starting" };
  SC.el = h("div", { class: "sc", role: "dialog", "aria-modal": "true", "aria-label": r.name + "'s screen" });
  document.body.append(SC.el);
  history.pushState(Object.assign({}, history.state, { screen: r.id }), "");
  scDraw();
  scOpen();
}

function scOpen() {
  const es = new EventSource(scPath(SC.r.id));
  SC.es = es;
  let heard = false;
  es.onmessage = (m) => {
    heard = true;
    const e = JSON.parse(m.data);
    if (e.type === "frame") return scFrame(e);
    if (e.type === "error") return toast(e.sentence);
    if (e.type !== "state") return;
    const had = scMine();
    SC.state = e;
    if (had && !scMine() && !SC_ENDS.includes(e.state)) toast(e.holder ? "You have the screen on " + e.holder.name + "." : SC.r.name + " has the screen again.");
    if (SC_ENDS.includes(e.state)) es.close();
    scDraw();
  };
  es.onerror = () => {
    if (es.readyState !== EventSource.CLOSED || SC.es !== es) return;
    if (!heard) SC.state = { state: "refused", sentence: "The screen couldn't be opened. Try again in a minute." };
    else if (!SC_ENDS.includes(SC.state.state)) SC.state = { state: "ended", sentence: "The connection to the screen was lost. Watch again to start it." };
    scDraw();
  };
}

// Each frame is a PNG of the part that changed, drawn in the order they came.
function scFrame(e) {
  SC.drawn = SC.drawn.then(() => {
    const img = new Image();
    img.src = "data:image/png;base64," + e.png;
    return img.decode().then(() => SC.ctx && SC.ctx.drawImage(img, e.x, e.y), () => {});
  });
}

function scClose(quiet) {
  if (!SC.el) return;
  if (scMine()) api("POST", scPath(SC.r.id) + "/hand-back").catch(() => {});
  if (SC.es) SC.es.close();
  clearInterval(SC.ping);
  SC.el.remove();
  Object.assign(SC, { r: null, es: null, el: null, ctx: null, state: null, ping: 0, text: "" });
  if (!quiet && history.state && history.state.screen) history.back();
}

// What the bar says about who has the screen, and its button.
function scWho() {
  const st = SC.state;
  const name = esc(SC.r.name);
  if (st.state !== "watching") return ["", ""];
  const can = computer();
  if (scMine()) return [I("computer", "sm") + "You have the screen. " + name + "'s tools wait until you hand it back, but what you type here goes into " + name + "'s computer.", '<button class="btn accent" data-sc="hand-back">Hand Back</button>'];
  if (st.holder) return ["You have the screen on " + esc(st.holder.name) + ".", '<button class="btn" data-sc="hand-back">Hand Back</button>' + (can ? '<button class="btn" data-sc="take-over">Take Over Here</button>' : "")];
  return [name + " has the screen. You're watching." + (can ? "" : " Take over from a paired computer."), can ? '<button class="btn accent" data-sc="take-over">Take Over</button>' : ""];
}

function scDraw() {
  if (!SC.el) return;
  const st = SC.state;
  const [who, acts] = scWho();
  const mine = scMine();
  const coarse = matchMedia("(pointer: coarse)").matches;
  let stage;
  if (st.state === "watching" || st.state === "starting") {
    stage = '<canvas class="sc-screen' + (mine ? " mine" : "") + '" width="' + ((st.size || [1280])[0]) + '" height="' + ((st.size || [1280, 800])[1]) + '" tabindex="0" aria-label="' + esc(SC.r.name) + "'s screen" + '"></canvas>';
    if (st.state === "starting") stage += '<div class="sc-over"><div class="spin"></div><p>Starting the screen…</p></div>';
  } else {
    const act = st.state === "asleep" ? '<button class="btn accent" data-sc="wake">Wake Computer</button>' : st.state === "ended" || st.state === "refused" ? '<button class="btn" data-sc="again">Watch Again</button>' : "";
    stage = '<div class="sc-over sc-note"><div class="big-ic">' + I("computer") + "</div><p>" + esc(st.sentence || "") + "</p>" + act + "</div>";
  }
  const keyboard = mine && coarse ? '<button class="btn" data-sc="keyboard">Keyboard</button><input class="sc-type" id="sc-type" autocomplete="off" autocapitalize="off" spellcheck="false" aria-label="Type on the screen">' : "";
  const canvas = SC.el.querySelector("canvas");
  SC.el.innerHTML =
    '<header class="top sc-top"><button class="btn ghost icon" data-sc="close" title="Close" aria-label="Close">' + I("back") + '</button><h1 class="titles"><span class="ell">' + esc(SC.r.name) + "'s screen</span></h1>" + '<div class="sc-acts">' + keyboard + acts + "</div></header>" +
    (who ? '<div class="sc-who' + (mine ? " mine" : "") + '" role="status">' + who + "</div>" : "") +
    '<div class="sc-stage">' + stage + "</div>";
  const fresh = SC.el.querySelector("canvas");
  // The picture so far is kept when the bar changes around it.
  if (fresh && canvas && canvas.width === fresh.width) fresh.replaceWith(canvas), canvas.className = fresh.className;
  const now = SC.el.querySelector("canvas");
  SC.ctx = now ? now.getContext("2d") : null;
  if (now) scInput(now);
  clearInterval(SC.ping);
  if (mine) SC.ping = setInterval(() => api("POST", scPath(SC.r.id) + "/still").catch(() => {}), 5000);
}

// Where on the screen a pointer is, in the screen's pixels.
function scAt(c, e) {
  const b = c.getBoundingClientRect();
  const x = Math.floor(((e.clientX - b.left) / b.width) * c.width);
  const y = Math.floor(((e.clientY - b.top) / b.height) * c.height);
  return { x: Math.max(0, Math.min(c.width - 1, x)), y: Math.max(0, Math.min(c.height - 1, y)) };
}

function scSend(e) {
  if (!scMine()) return;
  api("POST", scPath(SC.r.id) + "/input", e).catch((err) => toast(err.message));
}

const SC_BUTTONS = ["left", "middle", "right"];

function scInput(c) {
  if (c.dataset.wired) return;
  c.dataset.wired = "1";
  c.addEventListener("contextmenu", (e) => scMine() && e.preventDefault());
  c.addEventListener("pointerdown", (e) => {
    if (!scMine()) return;
    c.focus();
    e.preventDefault();
    const at = scAt(c, e);
    if (e.pointerType === "touch") return (SC.touch = { x: e.clientX, y: e.clientY, at, t: Date.now(), dy: 0, moved: false });
    c.setPointerCapture(e.pointerId);
    scSend(Object.assign({ do: "down", button: SC_BUTTONS[e.button] || "left" }, at));
  });
  c.addEventListener("pointermove", (e) => {
    if (!scMine()) return;
    if (e.pointerType === "touch" && SC.touch) {
      const t = SC.touch;
      if (Math.abs(e.clientY - t.y) + Math.abs(e.clientX - t.x) > 10) t.moved = true;
      // A drag scrolls: a wheel step for each 40 pixels the finger moves.
      const steps = Math.trunc((t.y - e.clientY - t.dy) / 40);
      if (steps) (t.dy += steps * 40), scSend(Object.assign({ do: "scroll", down: steps }, t.at));
      return;
    }
    // At most ten moves a second, enough to hover and drag without costing the computer much.
    if (Date.now() - SC.moved < (e.buttons ? 50 : 100)) return;
    SC.moved = Date.now();
    scSend(Object.assign({ do: "move" }, scAt(c, e)));
  });
  c.addEventListener("pointerup", (e) => {
    if (!scMine()) return;
    if (e.pointerType === "touch") {
      const t = SC.touch;
      SC.touch = null;
      if (t && !t.moved) scSend(Object.assign({ do: "click", button: Date.now() - t.t > 500 ? "right" : "left" }, t.at));
      return;
    }
    scSend(Object.assign({ do: "up", button: SC_BUTTONS[e.button] || "left" }, scAt(c, e)));
  });
  c.addEventListener(
    "wheel",
    (e) => {
      if (!scMine()) return;
      e.preventDefault();
      SC.wheel += e.deltaMode === 1 ? e.deltaY / 3 : e.deltaY / 100;
      const steps = Math.trunc(SC.wheel);
      if (!steps) return;
      SC.wheel -= steps;
      scSend(Object.assign({ do: "scroll", down: steps }, scAt(c, e)));
    },
    { passive: false },
  );
}

// Keys the screen knows by these names; other keys with a modifier go by their letter.
const SC_KEYS = { Enter: "Return", Backspace: "BackSpace", Tab: "Tab", Escape: "Escape", Delete: "Delete", Insert: "Insert", Home: "Home", End: "End", PageUp: "Prior", PageDown: "Next", ArrowLeft: "Left", ArrowRight: "Right", ArrowUp: "Up", ArrowDown: "Down", " ": "space" };

// Typing is gathered for a moment and sent together; a key sends what was typed first.
function scFlush() {
  clearTimeout(SC.typing);
  if (SC.text) scSend({ do: "type", text: SC.text });
  SC.text = "";
}

function scKey(e) {
  if (!SC.el || !scMine() || e.target.id === "sc-type") return;
  if (e.target.closest && e.target.closest(".sc-top")) return;
  const mods = (e.ctrlKey ? "ctrl+" : "") + (e.altKey ? "alt+" : "") + (e.metaKey ? "super+" : "");
  const named = SC_KEYS[e.key] || (/^F\d{1,2}$/.test(e.key) ? e.key : "");
  if (["Control", "Alt", "Shift", "Meta"].includes(e.key)) return;
  e.preventDefault();
  e.stopPropagation();
  if (!mods && e.key.length === 1) {
    SC.text += e.key;
    clearTimeout(SC.typing);
    SC.typing = setTimeout(scFlush, 120);
    return;
  }
  scFlush();
  const key = named || (e.key.length === 1 ? e.key.toLowerCase() : "");
  if (key) scSend({ do: "key", keys: mods + (e.shiftKey ? "shift+" : "") + key });
}

document.addEventListener("keydown", scKey, true);

// The phone keyboard's field: what's typed in it goes to the screen, and it's emptied each time.
document.addEventListener("input", (e) => {
  if (e.target.id !== "sc-type" || !scMine()) return;
  const text = e.target.value;
  e.target.value = "";
  if (text) scSend({ do: "type", text });
});
document.addEventListener("keydown", (e) => {
  if (e.target.id !== "sc-type" || !scMine()) return;
  const key = { Enter: "Return", Backspace: "BackSpace", Tab: "Tab" }[e.key];
  if (key && !e.target.value) e.preventDefault(), scSend({ do: "key", keys: key });
});

document.addEventListener("click", async (e) => {
  const b = e.target.closest && e.target.closest("[data-sc]");
  if (!b || !SC.el) return;
  const what = b.dataset.sc;
  const path = scPath(SC.r.id);
  if (what === "close") return scClose();
  if (what === "keyboard") {
    const f = document.getElementById("sc-type");
    return f && f.focus();
  }
  if (what === "again") {
    SC.state = { state: "starting" };
    scDraw();
    return scOpen();
  }
  b.disabled = true;
  try {
    if (what === "wake") {
      SC.state = { state: "starting" };
      scDraw();
      await api("POST", path + "/wake");
      return scOpen();
    }
    await api("POST", path + "/" + what);
    if (what === "take-over") {
      const c = SC.el.querySelector("canvas");
      if (c) c.focus();
    }
  } catch (err) {
    toast(err.message);
    if (what === "wake") (SC.state = { state: "asleep", sentence: err.message }), scDraw();
  } finally {
    b.disabled = false;
  }
});

window.addEventListener("popstate", () => {
  if (SC.el && !(history.state && history.state.screen)) scClose(true);
});
