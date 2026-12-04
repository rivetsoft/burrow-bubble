"use strict";
// Keeps the app's own files, so it opens without a connection. The person's data is never
// kept here and nothing is sent later: everything under /api/ goes to the server or fails.
// It also shows the server's notifications, and opens the conversation one is about.
const VERSION = "__VERSION__";
const SHELL = ["./", "look.js", "qr.js", "schemes.js", "prefs.js", "computer-tools.js", "start.js", "riveting.js", "screen.js", "routines.js", "models.js", "todos.js", "home.js", "tree.js", "conflicts.js", "contacts.js", "md.js", "editor.js", "app.js", "app.css", "manifest.webmanifest", "icon.svg", "icon-192.png", "apple-touch-icon.png"];

self.addEventListener("install", (e) => {
  e.waitUntil(caches.open("shell-" + VERSION).then((c) => c.addAll(SHELL)).then(() => self.skipWaiting()));
});

self.addEventListener("activate", (e) => {
  e.waitUntil(caches.keys().then((keys) => Promise.all(keys.filter((k) => k !== "shell-" + VERSION).map((k) => caches.delete(k)))).then(() => self.clients.claim()));
});

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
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
  e.waitUntil(self.registration.showNotification(n.title || "Rivet Cloud", { body: n.body || "", tag: n.tag || undefined, icon: "icon-192.png", data: { conv: n.conv || "" } }));
});

self.addEventListener("notificationclick", (e) => {
  e.notification.close();
  const conv = (e.notification.data && e.notification.data.conv) || "";
  e.waitUntil(
    self.clients.matchAll({ type: "window", includeUncontrolled: true }).then((list) => {
      const open = list.find((c) => new URL(c.url).pathname.startsWith("/app/")) || list.find((c) => new URL(c.url).pathname === "/");
      if (open) {
        if (conv) open.postMessage({ open: conv });
        return open.focus();
      }
      return self.clients.openWindow(conv ? "./#conv=" + encodeURIComponent(conv) : "./");
    })
  );
});
