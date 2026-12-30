// Clipshare SPA: core.js
// The base: configuration, state, API, helper functions, toasts, dialogs, switching views.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ---- Smooth closing of dialogs ----
// close() first plays the leaving animation and then really closes the dialog.
// showModal() while closing cancels the animation and keeps the dialog open.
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
// Configuration
// ========================================================================
// Addresses are set in js/config.js (CLIPSHARE_CONFIG).
// Production (config.domain) -> config.apiUrl.
// Local -> same protocol and hostname as the frontend, port config.localApiPort (the
// `relace` cookie has to be same-site, so 127.0.0.1 and localhost can't be mixed).
// The local backend runs on plain HTTP; when the FE runs on http://, it calls http://.
// Manual override: localStorage.setItem("clipshare.apiServer", "http://...")
const API_BASE_URL = (() => {
  // Inside the Discord Activity everything goes through Discord's proxy (see activity-env.js).
  if (window.CLIPSHARE_ACTIVITY) return "/backend";
  try {
    const stored = localStorage.getItem("clipshare.apiServer");
    if (stored && /^https?:\/\//.test(stored)) return stored.replace(/\/$/, "");
  } catch { /* localStorage not available */ }
  const cfg = window.CLIPSHARE_CONFIG;
  const host = location.hostname;
  if (host === cfg.domain || host.endsWith(`.${cfg.domain}`)) return cfg.apiUrl.replace(/\/$/, "");
  const proto = location.protocol === "https:" ? "https:" : "http:";
  return `${proto}//${host || "127.0.0.1"}:${cfg.localApiPort}`;
})();

const PAGE_SIZE = 24; // the backend allows 1-32

const CALLBACK_ERRORS = {
  not_allowed: tx("login.err.notAllowed"),
  token_exchange: tx("login.err.tokenExchange"),
  missing_code: tx("login.err.missingCode"),
  profile: tx("login.err.profile"),
  invalid_state: tx("login.err.generic"),
};

// ========================================================================
// State
// ========================================================================
const state = {
  user: null,
  clips: [],
  loading: false,
  hasMore: true,
  nextCursor: null, // cursor of the next page of /api/clips/search (the Latest feed)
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

// Error from the backend ({"error": "<code>"}) -> translated text (key `api.err.<code>`).
// Code without a translation -> generic message with the status. An older backend sends
// a Czech sentence instead of a code, that one is shown as it is.
function apiErrorText(error, status) {
  if (typeof error === "string" && error) {
    const key = `api.err.${error}`;
    if (I18N.strings[key] ?? I18N.fbStrings[key]) return tx(key);
    if (!/^[a-z0-9_]+$/.test(error)) return error;
  }
  return tx("api.httpError", { status });
}

async function api(path, options = {}) {
  let res;
  try {
    res = await fetch(`${API_BASE_URL}${path}`, {
      credentials: "include",
      ...options,
      // For FormData the browser sets the Content-Type (multipart boundary) by itself.
      headers: options.body instanceof FormData
        ? { ...(options.headers || {}) }
        : { "Content-Type": "application/json", ...(options.headers || {}) },
    });
  } catch (err) {
    if (err?.name === "AbortError") throw err;
    throw new ApiError(tx("api.offline"), 0, null);
  }

  const text = await res.text();
  let data = null;
  try { data = text ? JSON.parse(text) : null; } catch { data = null; }

  if (res.status === 401) {
    handleUnauthorized();
    throw new ApiError(tx("api.unauthorized"), 401, data);
  }
  if (!res.ok) {
    throw new ApiError(apiErrorText(data?.error, res.status), res.status, data);
  }
  return data;
}

function handleUnauthorized() {
  if (!state.user) return;
  state.user = null;
  state.clips = [];
  tagStore.all = null;
  resetClipData();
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
// Formatting helpers
// ========================================================================
const rtf = new Intl.RelativeTimeFormat(LOCALE, { numeric: "auto" });
const dateFmt = new Intl.DateTimeFormat(LOCALE, { day: "numeric", month: "numeric", year: "numeric" });
const dateTimeFmt = new Intl.DateTimeFormat(LOCALE, { dateStyle: "long", timeStyle: "short" });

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
  if (abs < 60) return tx("time.justNow");
  if (abs < 3600) return rtf.format(Math.round(diff / 60), "minute");
  if (abs < 86400) return rtf.format(Math.round(diff / 3600), "hour");
  if (abs < 86400 * 7) return rtf.format(Math.round(diff / 86400), "day");
  return dateFmt.format(d);
}

function displayName(u) {
  return u?.global_name || u?.username || tx("user.unknown");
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

// Switch (.seg, e.g. All / People / Games): after a redraw the highlight of the selected
// option slides from the previous option to the new one. Called after every
// render of the buttons. On a size change (font loaded, page shown)
// it just moves, without an animation.
function segButtonBox(btn) {
  return { x: btn.offsetLeft, y: btn.offsetTop, w: btn.offsetWidth, h: btn.offsetHeight };
}

function placeSegIndicator(ind, p) {
  ind.style.transform = `translate(${p.x}px, ${p.y}px)`;
  ind.style.width = `${p.w}px`;
  ind.style.height = `${p.h}px`;
}

function syncSegIndicator(box) {
  let ind = box.querySelector(":scope > .seg-indicator");
  if (!ind) {
    ind = el("span", { class: "seg-indicator", "aria-hidden": "true" });
    box.prepend(ind);
  }
  const active = box.querySelector('button[aria-pressed="true"]');
  ind.hidden = !active;
  if (!active) return;

  // The new element starts at the old position (no animation) and then slides to the new one.
  ind.classList.add("no-anim");
  if (box._segPos?.w) placeSegIndicator(ind, box._segPos);
  void ind.offsetWidth; // force the starting position to be drawn
  ind.classList.remove("no-anim");
  const to = segButtonBox(active);
  placeSegIndicator(ind, to);
  box._segPos = to;

  if (!box._segObserver) {
    box._segObserver = new ResizeObserver(() => {
      const current = box.querySelector(":scope > .seg-indicator");
      const btn = box.querySelector('button[aria-pressed="true"]');
      if (!current || !btn) return;
      current.classList.add("no-anim");
      box._segPos = segButtonBox(btn);
      placeSegIndicator(current, box._segPos);
      requestAnimationFrame(() => current.classList.remove("no-anim"));
    });
    box._segObserver.observe(box);
  }
}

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
  // Tag colors are data from the DB, we only use them if they're valid hex.
  const hex = /^#[0-9a-f]{3,8}$/i;
  if (hex.test(tag.background_color || "")) t.style.background = tag.background_color;
  if (hex.test(tag.text_color || "")) t.style.color = tag.text_color;
  return t;
}

// ========================================================================
// Toasts
// ========================================================================
// Toasts have to be visible (and clickable) even above an open modal dialog.
// A modal dialog is in the "top layer" above everything else and the rest of the page
// below it is inert (can't be clicked). That's why the toast container is a popover,
// with every toast it moves to the top layer again (to the top) and temporarily
// moves into the top modal dialog. After that closes it goes back to body.
function raiseToasts() {
  const box = $("toasts");
  if (!box.showPopover) return; // old browser: toasts below the dialog
  const focused = document.activeElement?.closest?.("dialog[open]");
  const modals = [...document.querySelectorAll("dialog[open]")].filter((d) => d.matches(":modal") && !d._closing);
  const host = focused && modals.includes(focused) ? focused : modals[modals.length - 1] || document.body;
  if (box.parentElement !== host) {
    host.append(box);
    if (host !== document.body) host.addEventListener("close", () => { document.body.append(box); raiseToasts(); }, { once: true });
  }
  try {
    if (box.matches(":popover-open")) box.hidePopover();
    box.showPopover();
  } catch { /* doesn't matter */ }
}

function toast(message, type = "success") {
  const node = el("div", { class: `toast toast-${type}` }, [
    icon(type === "success" ? "check" : "alert", "icon-sm"),
    el("span", { text: message }),
  ]);
  const box = $("toasts");
  while (box.children.length >= 3) box.firstElementChild.remove();
  box.append(node);
  raiseToasts();
  setTimeout(() => {
    node.classList.add("is-leaving");
    node.addEventListener("animationend", () => node.remove(), { once: true });
    setTimeout(() => node.remove(), 400);
  }, type === "error" ? 6000 : 3000);
}

// ========================================================================
// Dialogs: click outside (on the backdrop) = close/cancel
// ========================================================================
// Only a click that both started and ended on the backdrop counts. Dragging a text
// selection out of the form doesn't close the dialog.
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

// Hint below the visibility switch.
const VIS_HINTS = {
  public: tx("vis.hint.public"),
  private: tx("vis.hint.private"),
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
  if (name === "login") document.title = `${tx("title.login")} · Clipshare`;
  else if (name === "app") document.title = `${tx("nav.latest")} · Clipshare`;
  else if (name === "share") document.title = `${tx("title.share")} · Clipshare`;
}
