// Clipshare SPA – clip-index.js
// Index všech klipů (počty u tagů, hledání) a propisování změn klipů.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ========================================================================
// Index všech klipů (počty u tagů, klipy podle tagu)
// ========================================================================
// Backend nemá endpoint pro počty ani filtr podle tagu, takže se projdou
// všechny stránky /api/clips/latest (po 32) a spočítá se to tady.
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
    let before = null;
    for (;;) {
      const params = new URLSearchParams({ count: String(INDEX_PAGE) });
      if (before) params.set("created_before", before);
      const page = await api(`/api/clips/latest?${params}`);
      const items = Array.isArray(page) ? page : [];
      all.push(...items);
      clipIndex.loaded = all.length;
      notifyClipIndex();
      const last = items[items.length - 1];
      if (items.length < INDEX_PAGE || !last?.uploaded_at || last.uploaded_at === before) break;
      before = last.uploaded_at;
    }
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
function forEachClip(fn) {
  for (const arr of [state.clips, clipIndex.clips]) {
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
  if (state.route?.page === "latest") loadClips(true);
  else state.latestStale = true;
  if (INDEX_PAGES.includes(state.route?.page)) loadAllClips(true);
}
