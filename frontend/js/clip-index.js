// Clipshare SPA: clip-index.js
// Clip counts (facets), paged clip lists and passing clip changes around.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Clip counts for tags and authors (megasearch facets, without downloading clips)
// ========================================================================
const clipCounts = { tags: null, owners: null, loading: false, error: null, promise: null, listeners: new Set() };

function notifyClipCounts() { clipCounts.listeners.forEach((fn) => fn()); }

function loadClipCounts(force = false) {
  if (clipCounts.loading) return clipCounts.promise;
  if (clipCounts.tags && !force) return Promise.resolve(clipCounts);
  clipCounts.loading = true;
  clipCounts.error = null;
  notifyClipCounts();
  clipCounts.promise = api("/api/clips/search?count=0&facets=tags,owners")
    .then((res) => {
      const f = res?.facets || {};
      clipCounts.tags = new Map(Object.entries(f.tags || {}).map(([k, n]) => [Number(k), n]));
      clipCounts.owners = new Map(Object.entries(f.owners || {}));
    })
    .catch((err) => { if (err.status !== 401) clipCounts.error = err.message; })
    .finally(() => { clipCounts.loading = false; notifyClipCounts(); });
  return clipCounts.promise;
}

// Logout: throw away the counts and the loaded lists.
function resetClipData() {
  invalidateClipCounts();
  for (const f of clipFeeds) { f.clips = []; f.stale = true; }
}

function invalidateClipCounts() {
  clipCounts.tags = null;
  clipCounts.owners = null;
}

// Counts: Map(tag id -> n) / Map(discord uid -> n). Empty until they load.
function tagCounts() { return clipCounts.tags || new Map(); }
function ownerCounts() { return clipCounts.owners || new Map(); }

// ========================================================================
// Paged clip list from megasearch (My clips, member profile, tag)
// ========================================================================
// params() returns the filter's URLSearchParams; scope() the identity of the page (another
// person / tag = skeleton instead of dimmed old results); renderEmpty(f) nodes of the empty
// state; onUpdate(f) after every change (subtitles, counts).
const FEED_PAGE = 24;
const clipFeeds = [];

function createClipFeed({ box, params, scope = () => "", renderEmpty, onUpdate }) {
  const f = {
    clips: [], cursor: null, total: null, loading: false, loaded: false, error: null,
    key: null, scopeKey: null, reqId: 0, abort: null, stale: false, timer: null,
  };
  const content = el("div");
  const moreBtn = el("button", { class: "btn btn-secondary", type: "button", onclick: () => load(false) }, tx("latest.loadMore"));
  const more = el("div", { class: "load-more", hidden: true }, moreBtn);
  const end = el("p", { class: "list-end", hidden: true, text: tx("search.end") });
  box.replaceChildren(content, more, end);

  const baseParams = () => {
    const p = params();
    p.set("count", String(FEED_PAGE));
    return p;
  };

  async function load(reset) {
    if (!reset && (f.loading || !f.cursor)) return;
    const p = baseParams();
    if (reset) {
      f.abort?.abort();
      const sc = scope();
      if (sc !== f.scopeKey) { f.scopeKey = sc; content.replaceChildren(); }
      f.clips = [];
      f.cursor = null;
      f.error = null;
      f.loaded = false;
      f.stale = false;
      f.key = p.toString();
      p.set("total", "1");
    } else {
      p.set("cursor", f.cursor);
    }
    const id = ++f.reqId;
    const ctrl = new AbortController();
    f.abort = ctrl;
    f.loading = true;
    render(!reset);
    try {
      const page = await api(`/api/clips/search?${p}`, { signal: ctrl.signal });
      if (id !== f.reqId) return;
      const items = Array.isArray(page?.clips) ? page.clips : [];
      const grid = !reset && content.querySelector(".grid");
      f.clips.push(...items);
      f.cursor = page?.next_cursor || null;
      if (reset) f.total = typeof page?.total === "number" ? page.total : null;
      f.loaded = true;
      f.loading = false;
      if (grid && items.length) { grid.append(...items.map(clipCard)); render(true); }
      else render();
    } catch (err) {
      if (err?.name === "AbortError" || id !== f.reqId) return;
      f.loading = false;
      if (err.status === 401) return;
      if (reset || !f.clips.length) { f.error = err.message; render(); }
      else { f.cursor = null; render(true); toast(tx("latest.moreFailed", { msg: err.message }), "error"); }
    } finally {
      if (id === f.reqId) requestAnimationFrame(autoLoad);
    }
  }

  function render(keepGrid = false) {
    more.hidden = !(f.loaded && f.cursor);
    end.hidden = !(f.loaded && !f.cursor && f.clips.length > 0);
    moreBtn.disabled = f.loading;
    box.setAttribute("aria-busy", String(f.loading));
    onUpdate?.(f);
    if (keepGrid) return;
    if (f.error) {
      content.replaceChildren(el("div", { class: "state state-error", role: "alert" }, [
        icon("alert"), el("h3", { text: tx("latest.error.title") }), el("p", { text: f.error }),
        el("button", { class: "btn btn-secondary", type: "button", onclick: () => load(true) }, [icon("refresh", "icon-sm"), tx("common.retry")]),
      ]));
    } else if (!f.loaded) {
      // New filter on the same page: old results stay dimmed, otherwise a skeleton.
      const grid = content.querySelector(".grid:not(.is-skeleton)");
      if (grid) grid.classList.add("is-stale");
      else content.replaceChildren(el("div", { class: "grid is-skeleton" }, Array.from({ length: 8 }, skeletonCard)));
    } else if (!f.clips.length) {
      content.replaceChildren(...renderEmpty(f));
    } else {
      content.replaceChildren(el("div", { class: "grid" }, f.clips.map(clipCard)));
    }
  }

  function autoLoad() {
    if (f.loading || !f.cursor || more.hidden || box.closest("[hidden]")) return;
    if (more.getBoundingClientRect().top < innerHeight + 600) load(false);
  }
  new IntersectionObserver(autoLoad, { rootMargin: "600px 0px" }).observe(more);

  // Show: load when the filter changed (or the data is outdated), otherwise redraw.
  f.ensure = () => { if (f.stale || baseParams().toString() !== f.key) load(true); else render(); };
  // Typing in the search: short pause before the request.
  f.schedule = () => { clearTimeout(f.timer); f.timer = setTimeout(f.ensure, 250); };
  f.render = () => render();
  f.reload = () => load(true);
  f.isVisible = () => !box.closest("[hidden]");
  clipFeeds.push(f);
  return f;
}

// ========================================================================
// Clip changes, passed to all lists
// ========================================================================
function isOwner(clip) {
  const owner = clip?.owner_discord_uid ?? clip?.owner?.discord_uid;
  return !!state.user && owner != null && String(owner) === String(state.user.id);
}

// The admin can delete clips of other people too (the backend checks it as well).
function canDeleteClip(clip) { return isOwner(clip) || isAdmin(); }

function hasCustomThumb(clip) {
  const u = clip?.thumbnail_url || "";
  return !!u && !/(^|\/)(default-thumbnail|private-placeholder)\.jpg(\?|$)/.test(u);
}

function rerenderCard(c) {
  if (c._card?.isConnected) c._card.replaceWith(clipCard(c));
}

// fn(clip) returns true when it changed the clip -> its card gets redrawn.
// All clip lists in memory (main feed, search, paged lists).
function clipLists() { return [state.clips, searchPage.clips, ...clipFeeds.map((f) => f.clips)]; }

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
  searchPage.clips = searchPage.clips.filter((c) => c.public_id !== id);
  for (const f of clipFeeds) {
    const before = f.clips.length;
    f.clips = f.clips.filter((c) => c.public_id !== id);
    if (f.total != null && f.clips.length < before) f.total--;
  }
  invalidateClipCounts();
  document.querySelectorAll(`[data-clip-id="${CSS.escape(id)}"]`).forEach((n) => n.remove());
  if (state.route?.page === "latest" && !state.clips.length && !state.loading) {
    renderState("empty");
    $("load-more-wrap").hidden = true;
    $("list-end").hidden = true;
  }
  if (playerClip?.public_id === id) closePlayer();
  renderIndexPages();
}

// After clips got different tags: new counts, and lists filtered by tag load again. The list
// the user is looking at stays (it would jump back to the first page), unless all = true.
function clipTagsChanged({ all = false } = {}) {
  for (const f of clipFeeds) if (all || !f.isVisible()) f.stale = true;
  searchPage.lastKey = null;
  if (clipCounts.tags) loadClipCounts(true);
}

// After an upload: the lists and the counts for tags and people are outdated.
function onClipsChanged() {
  invalidateClipCounts();
  searchPage.lastKey = null; // the next visit to Search loads the results again
  for (const f of clipFeeds) f.stale = true;
  if (state.route?.page === "latest") loadClips(true);
  else state.latestStale = true;
  if (INDEX_PAGES.includes(state.route?.page)) enterRoute();
}
