// Clipshare SPA: install.js
// "Add to home screen" offer on a phone:
//  • Android / Chrome: waits for the beforeinstallprompt event and the "Add" button shows the system dialog,
//  • iPhone / iPad: nothing like that exists, we show instructions (Share -> Add to Home Screen).
// Only shown on a phone/tablet, after login, outside the Discord Activity, outside an already
// installed app, and after closing it doesn't show up for 30 days.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

(function () {
  const DISMISS_KEY = "clipshare.installDismissed";
  const DISMISS_DAYS = 30;
  if (window.CLIPSHARE_ACTIVITY) return;

  // Service worker (only on https or localhost).
  if ("serviceWorker" in navigator && (location.protocol === "https:" || location.hostname === "localhost")) {
    navigator.serviceWorker.register("sw.js").catch(() => { /* no install, doesn't matter */ });
  }

  const standalone = () => matchMedia("(display-mode: standalone)").matches || navigator.standalone === true;
  const isTouchDevice = () => matchMedia("(pointer: coarse)").matches && matchMedia("(max-width: 1024px)").matches;
  const isIos = () => /iPad|iPhone|iPod/.test(navigator.userAgent) || (navigator.platform === "MacIntel" && navigator.maxTouchPoints > 1);
  const dismissed = () => {
    try { return Date.now() - Number(localStorage.getItem(DISMISS_KEY) || 0) < DISMISS_DAYS * 864e5; } catch { return false; }
  };
  const remember = () => { try { localStorage.setItem(DISMISS_KEY, String(Date.now())); } catch { /* doesn't matter */ } };

  let deferred = null;   // the beforeinstallprompt event
  let banner = null;
  let tries = 0;

  window.addEventListener("beforeinstallprompt", (e) => {
    e.preventDefault(); // our own banner instead of the default mini-infobar
    deferred = e;
    schedule();
  });
  window.addEventListener("appinstalled", () => { deferred = null; hide(); remember(); toast(tx("install.done")); });

  function hide() {
    if (!banner) return;
    const b = banner;
    banner = null;
    b.classList.add("is-leaving");
    setTimeout(() => b.remove(), 260);
  }

  function show(kind) {
    const text = kind === "ios"
      ? el("p", { class: "install-sub" }, [tx("install.ios.a"), el("strong", { text: tx("install.ios.share") }), tx("install.ios.b"), el("strong", { text: tx("install.ios.add") }), tx("install.ios.c")])
      : el("p", { class: "install-sub", text: tx("install.sub") });
    const main = el("button", { class: "btn btn-primary btn-sm", type: "button", "data-install-main": true, text: kind === "ios" ? tx("install.gotIt") : tx("install.add") });
    const close = el("button", { class: "icon-btn", type: "button", "aria-label": tx("install.dismiss"), title: tx("common.close") }, icon("x", "icon-sm"));
    banner = el("section", { class: "install-banner", "aria-label": tx("install.aria") }, [
      el("img", { class: "install-icon", src: "icons/icon-192.png", alt: "", width: "44", height: "44" }),
      el("div", { class: "install-text" }, [el("p", { class: "install-title", text: tx("install.title") }), text]),
      el("div", { class: "install-actions" }, [main, close]),
    ]);
    document.body.append(banner);
    close.addEventListener("click", () => { remember(); hide(); });
    main.addEventListener("click", async () => {
      if (kind === "ios" || !deferred) { remember(); hide(); return; }
      const ev = deferred;
      deferred = null;
      hide();
      try {
        await ev.prompt();
        const { outcome } = await ev.userChoice;
        if (outcome === "dismissed") remember();
      } catch { /* the dialog couldn't be shown */ }
    });
  }

  function tryShow() {
    if (banner || standalone() || dismissed() || !isTouchDevice()) return true;
    if (!state.user || $("view-app").hidden) return false;           // wait for login
    if (document.querySelector("dialog[open]")) return false;        // don't get in the way of dialogs
    if (deferred) { show("prompt"); return true; }
    if (isIos()) { show("ios"); return true; }
    return false;
  }

  // Login and dialogs have no "event", so we check regularly for a while.
  function schedule() {
    const timer = setInterval(() => {
      if (tryShow() || ++tries > 40) clearInterval(timer);
    }, 3000);
  }
  schedule();
})();
