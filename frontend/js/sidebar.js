// Clipshare SPA – sidebar.js
// Postranní panel: šířka se mění tažením za pravý okraj.
//  • plný (nastavitelná šířka) → jen ikony → skrytý,
//  • skrytý panel vyjede po najetí myší k levému okraji okna a jen překryje
//    obsah (rozložení stránky se neposouvá), po odjetí zase zajede,
//  • poslední nastavení si pamatuje prohlížeč (localStorage).
// Platí jen na desktopu; na úzkém displeji je místo panelu mobilní navigace.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

(() => {
  const KEY = "clipshare.sidebar";
  const ICONS_W = 72;
  const MIN_W = 200;
  const MAX_W = 400;
  const DEFAULT_W = 240;
  // Kde se při tažení přepíná režim (x ukazatele od levého okraje okna).
  const HIDE_BELOW = 40;
  const ICONS_BELOW = 150;

  const app = $("view-app");
  const bar = $("sidebar");
  const handle = $("sidebar-resizer");
  const edge = $("sidebar-edge");
  const sb = { mode: "full", width: DEFAULT_W };

  try {
    const saved = JSON.parse(localStorage.getItem(KEY) || "null");
    if (saved && ["full", "icons", "hidden"].includes(saved.mode)) sb.mode = saved.mode;
    if (saved && isFinite(saved.width)) sb.width = Math.min(MAX_W, Math.max(MIN_W, saved.width));
  } catch { /* bez uloženého nastavení */ }

  const save = () => { try { localStorage.setItem(KEY, JSON.stringify(sb)); } catch { /* nevadí */ } };

  function apply() {
    app.dataset.sidebar = sb.mode;
    app.style.setProperty("--sidebar-full", `${sb.width}px`);
    app.style.setProperty("--sidebar-width", sb.mode === "full" ? `${sb.width}px` : sb.mode === "icons" ? `${ICONS_W}px` : "0px");
    // Jen ikony: názvy položek jako bublina při najetí.
    bar.querySelectorAll(".nav-item").forEach((a) => {
      if (sb.mode === "icons") a.title = a.querySelector(".nav-text")?.textContent || ""; else a.removeAttribute("title");
    });
    handle.setAttribute("aria-valuenow", String(sb.mode === "full" ? sb.width : sb.mode === "icons" ? ICONS_W : 0));
    handle.setAttribute("aria-valuetext", sb.mode === "full" ? tx("sidebar.full", { w: sb.width }) : sb.mode === "icons" ? tx("sidebar.icons") : tx("sidebar.hidden"));
  }
  handle.setAttribute("aria-valuemin", "0");
  handle.setAttribute("aria-valuemax", String(MAX_W));

  function setMode(mode, width = sb.width) {
    const changed = mode !== sb.mode;
    sb.mode = mode;
    sb.width = Math.round(Math.min(MAX_W, Math.max(MIN_W, width)));
    if (mode !== "hidden") setPeek(false);
    apply();
    return changed;
  }

  // ---- Skrytý panel: vysunutí od levého okraje ----
  let peekTimer = 0;
  let edgeArmed = true; // po skrytí tažením k okraji panel hned nevyjede, dokud myš neodjede
  function setPeek(on) {
    clearTimeout(peekTimer);
    app.classList.toggle("is-sidebar-peek", on && sb.mode === "hidden");
  }
  const peeking = () => app.classList.contains("is-sidebar-peek");
  // Menu účtu leží mimo panel → dokud je otevřené, panel nezajíždí.
  const menuFromBar = () => !!menuState && bar.contains(menuState.anchor);
  function scheduleHide() {
    clearTimeout(peekTimer);
    peekTimer = setTimeout(() => {
      if (bar.matches(":hover") || bar.contains(document.activeElement) || menuFromBar() || dragging) { scheduleHide(); return; }
      setPeek(false);
    }, 280);
  }
  edge.addEventListener("pointerenter", (e) => {
    if (e.pointerType === "touch" || sb.mode !== "hidden" || !edgeArmed) return;
    setPeek(true);
  });
  window.addEventListener("pointermove", (e) => { if (!edgeArmed && e.clientX > 80) edgeArmed = true; }, { passive: true });
  bar.addEventListener("pointerleave", () => { if (peeking()) scheduleHide(); });
  bar.addEventListener("pointerenter", () => clearTimeout(peekTimer));
  bar.addEventListener("focusin", () => { if (sb.mode === "hidden") setPeek(true); });
  bar.addEventListener("focusout", () => { if (peeking()) scheduleHide(); });
  // Klik na položku: přejít a panel schovat.
  bar.addEventListener("click", (e) => { if (peeking() && e.target.closest("a[href^='#']")) setPeek(false); });

  // ---- Tažení za okraj ----
  let dragging = false;
  handle.addEventListener("pointerdown", (e) => {
    if (e.button > 0) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    dragging = true;
    app.classList.add("is-sidebar-dragging");
    const move = (ev) => {
      const x = ev.clientX;
      const mode = x < HIDE_BELOW ? "hidden" : x < ICONS_BELOW ? "icons" : "full";
      const wasFull = sb.mode === "full";
      // Plynule jen při přechodu mezi režimy; šířka plného panelu sleduje myš přímo.
      app.classList.toggle("is-sidebar-resizing", wasFull && mode === "full");
      if (mode === "hidden" && sb.mode !== "hidden") edgeArmed = false;
      setMode(mode, mode === "full" ? x : sb.width);
    };
    const startX = e.clientX;
    const stop = (ev) => {
      handle.removeEventListener("pointermove", move);
      handle.removeEventListener("pointerup", stop);
      handle.removeEventListener("pointercancel", stop);
      // Firefox po puštění pošle „click“ prvku pod kurzorem (třeba kartě klipu) → spolknout.
      if (Math.abs(ev.clientX - startX) > 3) {
        const swallow = (c) => { c.preventDefault(); c.stopPropagation(); };
        window.addEventListener("click", swallow, { capture: true, once: true });
        setTimeout(() => window.removeEventListener("click", swallow, true), 100);
      }
      dragging = false;
      app.classList.remove("is-sidebar-dragging", "is-sidebar-resizing");
      save();
    };
    handle.addEventListener("pointermove", move);
    handle.addEventListener("pointerup", stop);
    handle.addEventListener("pointercancel", stop);
  });
  // Dvojklik: plný ↔ jen ikony.
  handle.addEventListener("dblclick", () => { setMode(sb.mode === "full" ? "icons" : "full"); save(); });
  // Klávesnice: šipky mění šířku a na hranách přepínají režim.
  handle.addEventListener("keydown", (e) => {
    const step = e.shiftKey ? 48 : 16;
    if (e.key === "ArrowLeft") {
      if (sb.mode === "full" && sb.width - step >= MIN_W) setMode("full", sb.width - step);
      else if (sb.mode === "full") setMode("icons");
      else if (sb.mode === "icons") setMode("hidden");
    } else if (e.key === "ArrowRight") {
      if (sb.mode === "hidden") setMode("icons");
      else if (sb.mode === "icons") setMode("full", MIN_W);
      else setMode("full", sb.width + step);
    } else if (e.key === "Enter") {
      setMode(sb.mode === "full" ? "icons" : "full");
    } else return;
    e.preventDefault();
    if (sb.mode === "hidden") setPeek(true); // fokus zůstává v panelu
    save();
  });

  apply();
})();
