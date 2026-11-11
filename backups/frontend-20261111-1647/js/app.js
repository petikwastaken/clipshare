// Clipshare SPA – app.js
// Přetažení videa, nekonečné načítání, klávesové zkratky a start aplikace.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ========================================================================
// Přetažení videa kamkoliv do aplikace → nahrávání
// ========================================================================
let dragDepth = 0;
const dragHasFiles = (e) => [...(e.dataTransfer?.types || [])].includes("Files");
const canDropUpload = () => !$("view-app").hidden && !!state.user && !document.querySelector("dialog[open]");

window.addEventListener("dragenter", (e) => {
  if (!dragHasFiles(e) || !canDropUpload()) return;
  dragDepth++;
  $("drop-overlay").hidden = false;
});
window.addEventListener("dragover", (e) => {
  if (!dragHasFiles(e)) return;
  e.preventDefault(); // jinak by prohlížeč soubor otevřel místo aplikace
  if (e.dataTransfer) e.dataTransfer.dropEffect = canDropUpload() ? "copy" : "none";
});
window.addEventListener("dragleave", (e) => {
  if (!dragHasFiles(e)) return;
  dragDepth = Math.max(0, dragDepth - 1);
  if (!dragDepth) $("drop-overlay").hidden = true;
});
window.addEventListener("drop", (e) => {
  if (!dragHasFiles(e)) return;
  e.preventDefault();
  dragDepth = 0;
  $("drop-overlay").hidden = true;
  if (!canDropUpload()) return;
  const files = e.dataTransfer.files;
  if (!files?.length) return;
  openUpload();
  addFiles(files);
});

// ========================================================================
// Nekonečné načítání nejnovějších klipů
// ========================================================================
function autoLoadMore() {
  if (state.route?.page !== "latest" || !state.hasMore || state.loading || state.autoLoadPaused || !state.clips.length) return;
  const wrap = $("load-more-wrap");
  if (wrap.hidden) return;
  if (wrap.getBoundingClientRect().top < innerHeight + 600) loadClips(false);
}
new IntersectionObserver(autoLoadMore, { rootMargin: "600px 0px" }).observe($("load-more-wrap"));

// ========================================================================
// Klávesové zkratky, připojení, odkaz na klip před přihlášením
// ========================================================================
document.addEventListener("keydown", (e) => {
  if (e.key.toLowerCase() !== "u" || e.ctrlKey || e.metaKey || e.altKey) return;
  if ($("view-app").hidden || document.querySelector("dialog[open]")) return;
  if (e.target.closest?.("input, textarea, select, [contenteditable]")) return;
  e.preventDefault();
  openUpload();
});
$$("[data-open-upload]").forEach((b) => { b.title = "Nahrát klip (klávesa U)"; b.setAttribute("aria-keyshortcuts", "u"); });

window.addEventListener("offline", () => toast("Jsi offline. Zkontroluj připojení k internetu.", "error"));
window.addEventListener("online", () => toast("Připojení je zpátky."));

const PENDING_CLIP_KEY = "clipshare.pendingClip";
$("login-btn").addEventListener("click", () => {
  const c = new URL(location.href).searchParams.get("c");
  if (!c) return;
  try { sessionStorage.setItem(PENDING_CLIP_KEY, JSON.stringify({ c, ts: Date.now() })); } catch { /* nevadí */ }
});
function takePendingClip() {
  try {
    const raw = sessionStorage.getItem(PENDING_CLIP_KEY);
    sessionStorage.removeItem(PENDING_CLIP_KEY);
    if (!raw) return null;
    const { c, ts } = JSON.parse(raw);
    return typeof c === "string" && Date.now() - ts < 15 * 60 * 1000 ? c : null;
  } catch { return null; }
}

// ========================================================================
// Start
// ========================================================================
$$("[data-open-upload]").forEach((b) => b.addEventListener("click", (e) => openUpload(e.currentTarget)));
$$("[data-logout]").forEach((b) => b.addEventListener("click", (e) => logout(e.currentTarget)));
$("load-more-btn").addEventListener("click", () => { state.autoLoadPaused = false; loadClips(false); });
// Obnovit: ikona se točí, dokud se data nenačtou (a dotočí otáčku do konce).
$("refresh-btn").addEventListener("click", async (e) => {
  const btn = e.currentTarget;
  if (btn.classList.contains("is-spinning")) return;
  btn.classList.add("is-spinning");
  btn.setAttribute("aria-busy", "true");
  const page = state.route?.page;
  const jobs = page === "latest"
    ? [loadClips(true)]
    : [loadTags(true), loadAllClips(true), ...(page === "people" || page === "person" ? [loadPeople(true)] : [])];
  await Promise.allSettled(jobs);
  btn.removeAttribute("aria-busy");
  const svg = btn.querySelector("svg");
  const stop = () => btn.classList.remove("is-spinning");
  if (!svg || matchMedia("(prefers-reduced-motion: reduce)").matches) stop();
  else { svg.addEventListener("animationiteration", stop, { once: true }); setTimeout(stop, 1000); }
});
$("player-edit").addEventListener("click", () => {
  const clip = playerClip;
  if (!clip) return;
  const back = playerReturnFocus;
  playerReturnFocus = null;
  closePlayer();
  openEditClip(clip, back);
});

async function boot() {
  // Sdílený odkaz: ?s=<token>, nebo token uložený před Discord loginem
  // (backend po loginu přesměruje na spa.html bez ?s=).
  const params = new URLSearchParams(location.search);
  let shareToken = params.get("s");
  if (!shareToken) {
    shareToken = takePendingShare();
    if (shareToken) {
      params.set("s", shareToken);
      history.replaceState(null, "", `${location.pathname}?${params}${location.hash}`);
    }
  } else {
    takePendingShare(); // starý záznam už nepotřebujeme
  }
  state.shareToken = shareToken || null;

  setupLogin();
  showView("boot");
  let serverDown = null;
  try {
    const me = await api("/api/me");
    state.user = me?.user || null;
  } catch (err) {
    state.user = null;
    if (err.status !== 401) {
      serverDown = `Server je teď nedostupný. ${err.status === 0 ? "" : err.message}`.trim();
      $("login-error-text").textContent = serverDown;
      $("login-error").hidden = false;
    }
  }

  if (state.shareToken && state.user) {
    renderUser();
    showView("app");
    enterRoute();
    openSharedClipInApp(state.shareToken);
    return;
  }

  if (state.shareToken) {
    // Chybu z loginu (?error=) ukážeme přímo na share stránce.
    if (!$("login-error").hidden && !serverDown) {
      $("share-alert-text").textContent = $("login-error-text").textContent;
      $("share-alert").hidden = false;
    }
    showView("share");
    loadShare();
    return;
  }

  if (!state.user) { showView("login"); return; }
  renderUser();
  showView("app");
  enterRoute();
  let deepClip = new URL(location.href).searchParams.get("c");
  if (!deepClip) {
    deepClip = takePendingClip();
    if (deepClip) history.replaceState(history.state, "", urlWithClip(deepClip));
  } else {
    takePendingClip();
  }
  if (deepClip) openClipById(deepClip, { fromHistory: true });
}

boot();
