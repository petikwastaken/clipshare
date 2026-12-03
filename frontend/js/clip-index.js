// Clipshare SPA – clip-index.js
// Index všech klipů (počty u tagů, hledání) a propisování změn klipů.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ========================================================================
// Index všech klipů (počty u tagů, klipy podle tagu)
// ========================================================================
// Počty u tagů a lidí se počítají tady z celé knihovny: projdou se všechny
// stránky /api/clips/search (po 32, od nejnovějšího uploadu).
const INDEX_PAGE = 32;
const clipIndex = { clips: null, loading: false, error: null, loaded: 0, promise: null, listeners: new Set() };

function notifyClipIndex() { clipIndex.listeners.forEach((fn) => fn()); }

function loadAllClips(force = false) {
  if (clipIndex.loading) return clipIndex.promise;
  if (clipIndex.clips && !force) return Promise.resolve(clipIndex.clips);
  clipIndex.loading = true;
  clipIndex.error = null;
  clipIndex.loaded = 0;
  notifyClipIndex();
  clipIndex.promise = (async () => {
    const all = [];
    let cursor = null;
    do {
      const params = new URLSearchParams({ count: String(INDEX_PAGE), sort: "uploaded" });
      if (cursor) params.set("cursor", cursor);
      const page = await api(`/api/clips/search?${params}`);
      all.push(...(Array.isArray(page?.clips) ? page.clips : []));
      clipIndex.loaded = all.length;
      notifyClipIndex();
      cursor = page?.next_cursor || null;
    } while (cursor);
    clipIndex.clips = all;
  })()
    .catch((err) => { if (err.status !== 401) clipIndex.error = err.message; })
    .finally(() => { clipIndex.loading = false; notifyClipIndex(); });
  return clipIndex.promise;
}

function tagCounts() {
  const m = new Map();
  for (const c of clipIndex.clips || []) for (const t of c.tags || []) m.set(t.id, (m.get(t.id) || 0) + 1);
  return m;
}

// ========================================================================
// Změny klipů – propsání do všech seznamů
// ========================================================================
function isOwner(clip) {
  const owner = clip?.owner_discord_uid ?? clip?.owner?.discord_uid;
  return !!state.user && owner != null && String(owner) === String(state.user.id);
}

function hasCustomThumb(clip) {
  const u = clip?.thumbnail_url || "";
  return !!u && !/(^|\/)(default-thumbnail|private-placeholder)\.jpg(\?|$)/.test(u);
}

function rerenderCard(c) {
  if (c._card?.isConnected) c._card.replaceWith(clipCard(c));
}

// fn(clip) vrátí true, když klip změnila → překreslí se jeho karta.
// Všechny seznamy klipů v paměti (feed, knihovna, výsledky hledání).
function clipLists() { return [state.clips, clipIndex.clips, searchPage.clips]; }

function forEachClip(fn) {
  for (const arr of clipLists()) {
    for (const c of arr || []) if (fn(c)) rerenderCard(c);
  }
  renderIndexPages();
}

function applyClipUpdate(id, patch) {
  forEachClip((c) => {
    if (c.public_id !== id) return false;
    Object.assign(c, patch);
    return true;
  });
}

function removeClipEverywhere(id) {
  state.clips = state.clips.filter((c) => c.public_id !== id);
  if (clipIndex.clips) clipIndex.clips = clipIndex.clips.filter((c) => c.public_id !== id);
  searchPage.clips = searchPage.clips.filter((c) => c.public_id !== id);
  document.querySelectorAll(`[data-clip-id="${CSS.escape(id)}"]`).forEach((n) => n.remove());
  if (state.route?.page === "latest" && !state.clips.length && !state.loading) {
    renderState("empty");
    $("load-more-wrap").hidden = true;
    $("list-end").hidden = true;
  }
  if (playerClip?.public_id === id) closePlayer();
  renderIndexPages();
}

// Po uploadu: knihovna i počty u tagů jsou zastaralé.
function onClipsChanged() {
  clipIndex.clips = null;
  searchPage.lastKey = null; // příští vstup na Hledání načte výsledky znovu
  if (state.route?.page === "latest") loadClips(true);
  else state.latestStale = true;
  if (INDEX_PAGES.includes(state.route?.page)) loadAllClips(true);
}
