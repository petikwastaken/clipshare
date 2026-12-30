// Clipshare service worker.
// Only here for installing to the home screen (Chrome/Android wants it for the install offer).
// It doesn't cache or redirect anything: everything goes straight to the network, so an old
// version of the app can never show up.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", () => { /* we don't step in: the request goes to the network normally */ });
