// Clipshare SPA – core.js
// Základ: konfigurace, stav, API, pomocné funkce, toasty, dialogy, přepínání pohledů.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ---- Plynulé zavírání dialogů ----
// close() nejdřív přehraje odchodovou animaci, pak dialog opravdu zavře.
// showModal() během zavírání animaci zruší a dialog nechá otevřený.
(() => {
  const proto = HTMLDialogElement.prototype;
  const nativeClose = proto.close;
  const nativeShowModal = proto.showModal;
  const reduce = window.matchMedia?.("(prefers-reduced-motion: reduce)");
  proto.close = function (rv) {
    if (!this.open || this._closing) return;
    if (reduce?.matches) { nativeClose.call(this, rv); return; }
    this.classList.add("is-closing");
    this._closing = setTimeout(() => {
      this._closing = null;
      this.classList.remove("is-closing");
      nativeClose.call(this, rv);
    }, 160);
  };
  proto.showModal = function () {
    if (this._closing) {
      clearTimeout(this._closing);
      this._closing = null;
      this.classList.remove("is-closing");
      if (this.open) return;
    }
    nativeShowModal.call(this);
  };
})();
const isShown = (dlg) => dlg.open && !dlg._closing;

// ========================================================================
// Konfigurace
// ========================================================================
// Produkce (clipshare.tech) → api.clipshare.tech.
// Lokálně → stejný protokol a hostname jako frontend, port 5000 (cookie
// `relace` musí být same-site, takže 127.0.0.1 vs localhost se nesmí míchat).
// Backend lokálně běží na čistém HTTP; když FE běží na http://, volá http://.
// Ruční přepsání: localStorage.setItem("clipshare.apiServer", "http://…")
const API_BASE_URL = (() => {
  // Uvnitř Discord Activity jde všechno přes proxy Discordu (viz activity-env.js).
  if (window.CLIPSHARE_ACTIVITY) return "/backend";
  try {
    const stored = localStorage.getItem("clipshare.apiServer");
    if (stored && /^https?:\/\//.test(stored)) return stored.replace(/\/$/, "");
  } catch { /* localStorage nedostupné */ }
  if (location.hostname.endsWith("clipshare.tech")) return "https://api.clipshare.tech";
  const proto = location.protocol === "https:" ? "https:" : "http:";
  return `${proto}//${location.hostname || "127.0.0.1"}:5000`;
})();

const PAGE_SIZE = 24; // backend povoluje 1–32

const CALLBACK_ERRORS = {
  not_allowed: "Tento Discord účet nemá přístup do Clipshare.",
  token_exchange: "Přihlášení přes Discord selhalo. Zkus to znovu.",
  missing_code: "Discord nevrátil přihlašovací kód. Zkus to znovu.",
  profile: "Nepodařilo se načíst tvůj Discord profil. Zkus to znovu.",
};

// ========================================================================
// Stav
// ========================================================================
const state = {
  user: null,
  clips: [],
  loading: false,
  hasMore: true,
  error: null,
};

const $ = (id) => document.getElementById(id);
const $$ = (sel) => Array.from(document.querySelectorAll(sel));

// ========================================================================
// API
// ========================================================================
class ApiError extends Error {
  constructor(message, status, data) { super(message); this.status = status; this.data = data; }
}

async function api(path, options = {}) {
  let res;
  try {
    res = await fetch(`${API_BASE_URL}${path}`, {
      credentials: "include",
      ...options,
      // FormData si Content-Type (multipart boundary) nastaví prohlížeč sám.
      headers: options.body instanceof FormData
        ? { ...(options.headers || {}) }
        : { "Content-Type": "application/json", ...(options.headers || {}) },
    });
  } catch (err) {
    if (err?.name === "AbortError") throw err;
    throw new ApiError("Nepodařilo se spojit se serverem. Zkontroluj připojení a zkus to znovu.", 0, null);
  }

  const text = await res.text();
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch { data = null; }

  if (res.status === 401) {
    handleUnauthorized();
    throw new ApiError("Nejsi přihlášený.", 401, data);
  }
  if (!res.ok) {
    throw new ApiError(data?.error || `Server odpověděl chybou (${res.status}).`, res.status, data);
  }
  return data;
}

function handleUnauthorized() {
  if (!state.user) return;
  state.user = null;
  state.clips = [];
  tagStore.all = null;
  clipIndex.clips = null;
  people.all = null;
  state.clipsLoaded = false;
  closeMenu();
  for (const d of document.querySelectorAll("dialog[open]")) if (d.id !== "player" && d.id !== "upload") d.close();
  const shareToken = state.shareToken;
  if (playerClip) playerClip._fromShare = false;
  closePlayer();
  closeUpload(true);
  if (shareToken) { state.shareToken = shareToken; showView("share"); loadShare(); return; }
  showView("login");
}

// ========================================================================
// Pomocné formátování
// ========================================================================
const rtf = new Intl.RelativeTimeFormat("cs", { numeric: "auto" });
const dateFmt = new Intl.DateTimeFormat("cs-CZ", { day: "numeric", month: "numeric", year: "numeric" });
const dateTimeFmt = new Intl.DateTimeFormat("cs-CZ", { dateStyle: "long", timeStyle: "short" });

function formatDuration(sec) {
  if (typeof sec !== "number" || !isFinite(sec) || sec < 0) return null;
  const total = Math.round(sec);
  const h = Math.floor(total / 3600);
  const m = Math.floor((total % 3600) / 60);
  const s = total % 60;
  const pad = (n) => String(n).padStart(2, "0");
  return h ? `${h}:${pad(m)}:${pad(s)}` : `${m}:${pad(s)}`;
}

function formatRelative(iso) {
  const d = new Date(iso);
  if (isNaN(d)) return null;
  const diff = (d.getTime() - Date.now()) / 1000;
  const abs = Math.abs(diff);
  if (abs < 60) return "právě teď";
  if (abs < 3600) return rtf.format(Math.round(diff / 60), "minute");
  if (abs < 86400) return rtf.format(Math.round(diff / 3600), "hour");
  if (abs < 86400 * 7) return rtf.format(Math.round(diff / 86400), "day");
  return dateFmt.format(d);
}

function displayName(u) {
  return u?.global_name || u?.username || "Neznámý uživatel";
}

function initials(name) {
  return (name || "?").trim().charAt(0).toUpperCase() || "?";
}

function el(tag, attrs = {}, children = []) {
  const node = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs)) {
    if (v == null || v === false) continue;
    if (k === "class") node.className = v;
    else if (k === "text") node.textContent = v;
    else if (k.startsWith("on")) node.addEventListener(k.slice(2), v);
    else node.setAttribute(k, v === true ? "" : v);
  }
  for (const c of [].concat(children)) {
    if (c == null || c === false) continue;
    node.append(c instanceof Node ? c : document.createTextNode(String(c)));
  }
  return node;
}

function kbd(text) { return el("kbd", { class: "kbd", text }); }

function icon(name, cls = "icon") {
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("class", cls);
  svg.setAttribute("aria-hidden", "true");
  const use = document.createElementNS("http://www.w3.org/2000/svg", "use");
  use.setAttribute("href", `#i-${name}`);
  svg.append(use);
  return svg;
}

function avatarNode(user, cls = "avatar") {
  const name = displayName(user);
  const wrap = el("span", { class: cls });
  if (user?.avatar_url) {
    const img = el("img", { src: user.avatar_url, alt: "", loading: "lazy", referrerpolicy: "no-referrer" });
    img.style.cssText = "width:100%;height:100%;object-fit:cover";
    img.addEventListener("error", () => { img.remove(); wrap.textContent = initials(name); }, { once: true });
    wrap.append(img);
  } else {
    wrap.textContent = initials(name);
  }
  return wrap;
}

function tagNode(tag) {
  const t = el("span", { class: "tag", text: tl(tag), title: tagTip(tag) });
  tagHoverTip(t, tag);
  // Barvy tagů jsou data z DB – použijeme je jen pokud jsou validní hex.
  const hex = /^#[0-9a-f]{3,8}$/i;
  if (hex.test(tag.background_color || "")) t.style.background = tag.background_color;
  if (hex.test(tag.text_color || "")) t.style.color = tag.text_color;
  return t;
}

// ========================================================================
// Toasty
// ========================================================================
function toast(message, type = "success") {
  const node = el("div", { class: `toast toast-${type}` }, [
    icon(type === "success" ? "check" : "alert", "icon-sm"),
    el("span", { text: message }),
  ]);
  const box = $("toasts");
  while (box.children.length >= 3) box.firstElementChild.remove();
  box.append(node);
  setTimeout(() => {
    node.classList.add("is-leaving");
    node.addEventListener("animationend", () => node.remove(), { once: true });
    setTimeout(() => node.remove(), 400);
  }, type === "error" ? 6000 : 3000);
}

// ========================================================================
// Dialogy – klik mimo (na backdrop) = zavřít/zrušit
// ========================================================================
// Počítá se jen klik, který na backdropu začal i skončil – tažení výběru textu
// z formuláře ven dialog nezavře.
function closeOnBackdrop(dialog, onBackdrop) {
  const outside = (e) => {
    const r = dialog.getBoundingClientRect();
    return e.clientX < r.left || e.clientX > r.right || e.clientY < r.top || e.clientY > r.bottom;
  };
  let downOutside = false;
  dialog.addEventListener("pointerdown", (e) => { downOutside = e.target === dialog && outside(e); });
  dialog.addEventListener("click", (e) => {
    const hit = downOutside && e.target === dialog && outside(e);
    downOutside = false;
    if (hit) onBackdrop();
  });
}

// Nápověda pod přepínačem viditelnosti.
const VIS_HINTS = {
  public: "Kdo má odkaz, přehraje klip i bez přihlášení.",
  private: "Přehrát ho jde jen po přihlášení do Clipshare.",
};
function syncVisHint(scope) {
  scope.querySelectorAll(".vis-field").forEach((fs) => {
    const v = fs.querySelector("input[data-vis]:checked")?.value || "public";
    fs.querySelector("[data-vis-hint]").textContent = VIS_HINTS[v];
  });
}
document.addEventListener("change", (e) => {
  if (e.target.matches?.("input[data-vis]")) syncVisHint(e.target.closest("form") || document);
});

// ========================================================================
// Views
// ========================================================================
function showView(name) {
  $("view-boot").hidden = name !== "boot";
  $("view-login").hidden = name !== "login";
  $("view-app").hidden = name !== "app";
  $("view-share").hidden = name !== "share";
  if (name === "login") document.title = "Přihlášení · Clipshare";
  else if (name === "app") document.title = "Nejnovější klipy · Clipshare";
  else if (name === "share") document.title = "Sdílený klip · Clipshare";
}
