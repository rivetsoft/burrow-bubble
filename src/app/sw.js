"use strict";
// Keeps the app's own files, so it opens without a connection. The person's data is never
// kept here and nothing is sent later: everything under /api/ goes to the server or fails.
const VERSION = "__VERSION__";
const SHELL = ["./", "look.js", "app.js", "app.css", "manifest.webmanifest", "icon.svg", "icon-192.png", "apple-touch-icon.png"];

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
