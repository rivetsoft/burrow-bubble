"use strict";
// Keeps the app's own files, so it opens without a connection. The person's data is never
// kept here and nothing is sent later: everything under /api/ goes to the server or fails. The
// one exception is the picture behind Home, which is part of how the app looks: the last one
// the server sent is kept, and the page drops it when the person signs out or another signs in.
// It also shows the server's notifications, and opens the conversation one is about, or the
// board at the late card one names.
const VERSION = "__VERSION__";
const SHELL = ["./", "look.js", "qr.js", "schemes.js", "prefs.js", "computer-tools.js", "composio.js", "start.js", "riveting.js", "screen.js", "routines.js", "models.js", "todos.js", "board.js", "home.js", "tree.js", "conflicts.js", "contacts.js", "calendar.js", "md.js", "editor.js", "links.js", "app.js", "app.css", "manifest.webmanifest", "icon.svg", "favicon.ico", "icon-192.png", "apple-touch-icon.png"];

// Home's picture: from the server whenever it answers, so one the server no longer gives this
// person (removed, or someone else is signed in) leaves the cache; the kept one only when the
// server can't be reached.
const PICTURE = "home-picture";
async function picture(request) {
  const cache = await caches.open(PICTURE);
  try {
    const res = await fetch(request);
    if (res.ok) {
      for (const old of await cache.keys()) if (old.url !== request.url) await cache.delete(old);
      await cache.put(request, res.clone());
    } else if (res.status === 401 || res.status === 403 || res.status === 404) await cache.delete(request);
    return res;
  } catch (err) {
    return (await cache.match(request)) || Response.error();
  }
}

self.addEventListener("install", (e) => {
  e.waitUntil(caches.open("shell-" + VERSION).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (e) => {
  e.waitUntil(caches.keys().then((keys) => Promise.all(keys.filter((k) => k !== "shell-" + VERSION && k !== PICTURE).map((k) => caches.delete(k)))).then(() => self.clients.claim()));
});

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method === "GET" && url.origin === location.origin && url.pathname.startsWith("/api/v1/look/picture/")) return e.respondWith(picture(e.request));
  if (e.request.method !== "GET" || url.origin !== location.origin || url.pathname.startsWith("/api/")) return;
  if (!url.pathname.startsWith("/app/")) return;
  // The network first, so a new server's files show at once; the kept copy when it can't answer.
  e.respondWith(
    fetch(e.request)
      .then((res) => {
        if (res.ok) {
          const copy = res.clone();
          caches.open("shell-" + VERSION).then((c) => c.put(e.request.mode === "navigate" ? "./" : e.request, copy));
        }
        return res;
      })
      .catch(() => caches.match(e.request.mode === "navigate" ? "./" : e.request, { ignoreSearch: true }).then((hit) => hit || caches.match(e.request)).then((hit) => hit || Response.error()))
  );
});

self.addEventListener("push", (e) => {
  let n = {};
  try {
    n = e.data ? e.data.json() : {};
  } catch (err) {}
  e.waitUntil(self.registration.showNotification(n.title || "Burrow Bubble", { body: n.body || "", tag: n.tag || undefined, icon: "icon-192.png", data: { conv: n.conv || "", card: typeof n.card === "string" ? n.card : null } }));
});

self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const conv = (e.notification.data && e.notification.data.conv) || "";
  // A late card's notification opens the board, at that card when it names one.
  const card = e.notification.data ? e.notification.data.card : null;
  e.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((list) => {
      const open = list.find((c) => new URL(c.url).pathname.startsWith("/app/")) || list.find((c) => new URL(c.url).pathname === "/");
      if (open) {
        if (card != null) open.postMessage({ card });
        else if (conv) open.postMessage({ open: conv });
        return open.focus();
      }
      if (card != null) return self.clients.openWindow("./#card=" + encodeURIComponent(card));
      return self.clients.openWindow(conv ? "./#conv=" + encodeURIComponent(conv) : "./");
    })
  );
});
