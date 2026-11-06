// Clipshare – service worker.
// Jen kvůli instalaci na plochu (Chrome/Android ho pro nabídku instalace chce).
// Nic nekešuje ani nepřesměrovává: všechno jde přímo na síť, takže se nemůže stát,
// že by se zobrazila stará verze aplikace.
self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));
self.addEventListener("fetch", () => { /* bez zásahu: požadavek jde normálně na síť */ });
