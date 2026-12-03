// Clipshare SPA – search.js
// Moje klipy a globální hledání.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ========================================================================
// Hledání v klipech (sdílené pro Moje klipy, Hledání, detail tagu)
// ========================================================================
function clipMatches(c, q) {
  const words = fold(q.trim()).split(/\s+/).filter(Boolean);
  if (!words.length) return true;
  const hay = fold([
    c.title, c.description, c.filename,
    c.owner?.global_name, c.owner?.username,
    ...(c.tags || []).map((t) => tl(t)),
  ].filter(Boolean).join(" "));
  return words.every((w) => hay.includes(w));
}

function indexLoadingNodes(label) {
  if (clipIndex.error) {
    return [el("div", { class: "state state-error", role: "alert" }, [
      icon("alert"), el("h3", { text: tx("latest.error.title") }), el("p", { text: clipIndex.error }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadAllClips(true) }, [icon("refresh", "icon-sm"), tx("common.retry")]),
    ])];
  }
  return [
    el("p", { class: "count-note", role: "status" }, [el("span", { class: "spinner", "aria-hidden": "true" }), `${label} ${tx("search.loadedN", { n: clipIndex.loaded })}`]),
    el("div", { class: "grid" }, Array.from({ length: 4 }, skeletonCard)),
  ];
}

// ========================================================================
// Moje klipy (#mine)
// ========================================================================
const minePage = { query: "", vis: "all", sort: "new" };

function renderMine() {
  if (state.route?.page !== "mine") return;
  const box = $("mine-clips");
  const mine = clipIndex.clips ? clipIndex.clips.filter(isOwner) : null;

  const visOpts = [
    { id: "all", label: tx("tagcat.all"), n: mine?.length ?? 0 },
    { id: "public", label: tx("mine.filter.public"), n: mine?.filter((c) => c.can_be_public !== false).length ?? 0 },
    { id: "private", label: tx("mine.filter.private"), n: mine?.filter((c) => c.can_be_public === false).length ?? 0 },
  ];
  const seg = $("mine-vis");
  const focused = seg.contains(document.activeElement) ? document.activeElement.dataset.vis : null;
  seg.replaceChildren(...visOpts.map((o) => el("button", {
    type: "button", "aria-pressed": String(minePage.vis === o.id), "data-vis": o.id,
    onclick: () => { minePage.vis = o.id; renderMine(); },
  }, [o.label, el("span", { class: "count", text: mine ? String(o.n) : "…" })])));
  syncSegIndicator(seg);
  if (focused) seg.querySelector(`[data-vis="${focused}"]`)?.focus();

  if (!mine) { box.replaceChildren(...indexLoadingNodes(tx("mine.loading"))); return; }
  $("mine-sub").textContent = mine.length ? `${tx("mine.sub").replace(/\.$/, "")} · ${klipy(mine.length)}` : tx("mine.sub");

  let list = mine.filter((c) => {
    if (minePage.vis === "public" && c.can_be_public === false) return false;
    if (minePage.vis === "private" && c.can_be_public !== false) return false;
    return clipMatches(c, minePage.query);
  });
  if (minePage.sort === "old") list = list.slice().reverse();
  else if (minePage.sort === "title") list = list.slice().sort((a, b) => (a.title || "").localeCompare(b.title || "", LOCALE));

  if (!mine.length) {
    box.replaceChildren(el("div", { class: "state" }, [
      icon("film"), el("h3", { text: tx("person.emptyMe.title") }),
      el("p", { text: tx("person.emptyMe.text") }),
      el("button", { class: "btn btn-primary", type: "button", onclick: (e) => openUpload(e.currentTarget) }, [icon("upload", "icon-sm"), tx("upload.title")]),
    ]));
  } else if (!list.length) {
    const q = minePage.query.trim();
    box.replaceChildren(el("div", { class: "state" }, [
      icon("search"),
      el("h3", { text: q ? tx("mine.noMatch", { q }) : tx("mine.filterEmpty") }),
      q ? null : el("p", { text: tx("mine.filterEmptyText") }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => {
        minePage.query = ""; minePage.vis = "all"; $("mine-search").value = ""; renderMine();
      } }, tx("mine.clearFilters")),
    ]));
  } else {
    box.replaceChildren(el("div", { class: "grid" }, list.map(clipCard)));
  }
}

$("mine-search").addEventListener("input", (e) => { minePage.query = e.target.value; renderMine(); });
$("mine-sort").addEventListener("change", (e) => { minePage.sort = e.target.value; renderMine(); });

// ========================================================================
// Globální hledání (#search) – megasearch na backendu (/api/clips/search)
// ========================================================================
// Text, tagy (jen řadí výš, nefiltrují), autoři, rozsahy dat a pokročilé
// filtry. Výsledky po stránkách s nekonečným scrollem (kurzor z backendu).
const globalSearch = $("global-search");
let searchReturnHash = "#latest";
const SEARCH_PAGE = 24;
const SEARCH_DEBOUNCE = 250;

const searchPage = {
  tags: new Set(), owners: new Set(),
  clippedFrom: "", clippedTo: "", uploadedFrom: "", uploadedTo: "",
  multipov: "", status: "", trimmed: "", sort: "relevance",
  clips: [], cursor: null, loading: false, error: null, loaded: false,
  reqId: 0, abort: null, timer: null, built: false, lastKey: null,
};

const searchQuery = () => globalSearch.value.trim();
const msActiveFilters = () => {
  const p = searchPage;
  return p.tags.size + p.owners.size + [p.clippedFrom, p.clippedTo, p.uploadedFrom, p.uploadedTo, p.multipov, p.status, p.trimmed].filter(Boolean).length;
};
const msAdvancedCount = () => [searchPage.uploadedFrom, searchPage.uploadedTo, searchPage.multipov, searchPage.status, searchPage.trimmed].filter(Boolean).length;

// Datum z <input type="date"> → začátek dne v místním čase (ISO s časovou zónou).
// „Do“ je včetně celého dne, takže se posílá začátek dne následujícího.
function dayStartIso(value, plusDays = 0) {
  if (!value) return null;
  const [y, m, d] = value.split("-").map(Number);
  const dt = new Date(y, m - 1, d + plusDays);
  return isNaN(dt) ? null : dt.toISOString();
}

function searchParams() {
  const p = searchPage;
  const params = new URLSearchParams({ count: String(SEARCH_PAGE) });
  const q = searchQuery();
  if (q) params.set("q", q);
  if (p.tags.size) params.set("tags", [...p.tags].join(","));
  if (p.owners.size) params.set("owners", [...p.owners].join(","));
  const range = (key, from, to) => {
    const f = dayStartIso(from), t = dayStartIso(to, 1);
    if (f) params.set(`${key}_from`, f);
    if (t) params.set(`${key}_to`, t);
  };
  range("clipped", p.clippedFrom, p.clippedTo);
  range("uploaded", p.uploadedFrom, p.uploadedTo);
  if (p.multipov) params.set("multipov", p.multipov);
  if (p.status) params.set("status", p.status);
  if (p.trimmed) params.set("trimmed", p.trimmed);
  const [sort, order] = p.sort.split("-");
  params.set("sort", sort);
  if (order) params.set("order", order);
  return params;
}

// Změna dotazu nebo filtru → po krátké pauze nové hledání od začátku.
function scheduleSearch(immediate = false) {
  clearTimeout(searchPage.timer);
  if (immediate) runSearch(true);
  // Psaní: když se dotaz mezitím nezměnil (např. hledání už spustil router), nic.
  else searchPage.timer = setTimeout(() => { if (searchParams().toString() !== searchPage.lastKey) runSearch(true); }, SEARCH_DEBOUNCE);
}

async function runSearch(reset) {
  const p = searchPage;
  if (!reset && (p.loading || !p.cursor)) return;
  if (reset) {
    p.abort?.abort();
    p.clips = [];
    p.cursor = null;
    p.error = null;
    p.loaded = false;
    p.lastKey = searchParams().toString();
  }
  const id = ++p.reqId;
  const ctrl = new AbortController();
  p.abort = ctrl;
  p.loading = true;
  renderSearch({ keepGrid: !reset });
  const params = searchParams();
  if (!reset && p.cursor) params.set("cursor", p.cursor);
  try {
    const page = await api(`/api/clips/search?${params}`, { signal: ctrl.signal });
    if (id !== p.reqId) return;
    const items = Array.isArray(page?.clips) ? page.clips : [];
    const grid = !reset && $("search-grid");
    p.clips.push(...items);
    p.cursor = page?.next_cursor || null;
    p.loaded = true;
    p.loading = false;
    // Další stránka se jen připojí (karty, které už jsou vidět, se nepřekreslují).
    if (grid?.isConnected && items.length) { grid.append(...items.map(clipCard)); renderSearch({ keepGrid: true }); }
    else renderSearch();
  } catch (err) {
    if (err?.name === "AbortError" || id !== p.reqId) return;
    p.loading = false;
    if (err.status === 401) return;
    if (reset || !p.clips.length) { p.error = err.message; renderSearch(); }
    else { p.cursor = null; renderSearch({ keepGrid: true }); toast(tx("latest.moreFailed", { msg: err.message }), "error"); }
  } finally {
    if (id === p.reqId) requestAnimationFrame(searchAutoLoad);
  }
}

function searchAutoLoad() {
  if (state.route?.page !== "search" || searchPage.loading || !searchPage.cursor) return;
  const more = $("search-more");
  if (!more.hidden && more.getBoundingClientRect().top < innerHeight + 600) runSearch(false);
}
new IntersectionObserver(searchAutoLoad, { rootMargin: "600px 0px" }).observe($("search-more"));

// ---- Filtry -------------------------------------------------------------
// Rozbalovací panel (Tagy, Autoři): <details> s tlačítkem; klik mimo nebo Esc ho zavře.
function msPopover(id, label, body) {
  const count = el("span", { class: "ms-pop-count" });
  const summary = el("summary", { class: "btn btn-secondary btn-sm" }, [el("span", { text: label }), count, icon("chevron-down", "icon-xs chev")]);
  const panel = el("div", { class: "ms-pop-panel", id: `${id}-panel` }, body);
  const pop = el("details", { class: "ms-pop", id }, [summary, panel]);
  pop._count = count;
  pop.addEventListener("toggle", () => {
    if (!pop.open) return;
    for (const other of document.querySelectorAll(".ms-pop[open]")) if (other !== pop) other.open = false;
    pop._onOpen?.();
  });
  return pop;
}
document.addEventListener("click", (e) => {
  // composedPath: kliknuté tlačítko mohlo mezitím zmizet z DOM (seznam se překreslil).
  const path = e.composedPath();
  for (const pop of document.querySelectorAll(".ms-pop[open]")) if (!path.includes(pop)) pop.open = false;
});
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  const pop = e.target.closest?.(".ms-pop[open]");
  if (!pop) return;
  e.preventDefault();
  e.stopPropagation();
  pop.open = false;
  pop.querySelector("summary").focus();
}, true);

function msSeg(key, options, label) {
  const seg = el("div", { class: "seg", role: "group", "aria-label": label, "data-ms-seg": key });
  const render = () => {
    seg.replaceChildren(...options.map(([value, text]) => el("button", {
      type: "button", "aria-pressed": String(searchPage[key] === value), "data-value": value,
      onclick: () => { searchPage[key] = value; render(); syncSearchFilters(); scheduleSearch(true); },
    }, text)));
    syncSegIndicator(seg);
  };
  seg._render = render;
  render();
  return el("div", { class: "field ms-field" }, [el("span", { class: "ms-label", text: label }), seg]);
}

function msDateRange(fromKey, toKey, label) {
  const mk = (key, aria) => {
    const input = el("input", { class: "input input-date", type: "date", "aria-label": aria, "data-ms-date": key });
    input.addEventListener("change", () => { searchPage[key] = input.value; syncSearchFilters(); scheduleSearch(true); });
    return input;
  };
  return el("div", { class: "field ms-field" }, [
    el("span", { class: "ms-label", text: label }),
    el("div", { class: "ms-range" }, [
      mk(fromKey, `${label} – ${tx("search.f.from")}`),
      el("span", { class: "ms-range-sep", "aria-hidden": "true", text: "–" }),
      mk(toKey, `${label} – ${tx("search.f.to")}`),
    ]),
  ]);
}

function renderTagFilterList() {
  const list = $("ms-tags-list");
  if (!list) return;
  const q = fold($("ms-tags-q").value.trim());
  if (!tagStore.all) {
    list.replaceChildren(el("p", { class: "tag-list-empty", text: tagStore.error || tx("common.loading") }));
    return;
  }
  const tags = sortTags(tagStore.all.filter((t) => !q || fold(t.label).includes(q)));
  list.replaceChildren(...(tags.length ? tags.map((t) => {
    const on = searchPage.tags.has(t.id);
    const opt = el("button", {
      type: "button", class: "tag tag-option", "aria-pressed": String(on), title: tagTip(t),
      onclick: () => {
        if (on) searchPage.tags.delete(t.id); else searchPage.tags.add(t.id);
        renderTagFilterList();
        syncSearchFilters();
        scheduleSearch();
      },
    }, [on ? icon("tick", "icon-xs") : null, el("span", { class: "lbl", text: tl(t) })]);
    tagChipColors(opt, t);
    return opt;
  }) : [el("p", { class: "tag-list-empty", text: tx("search.f.noTags") })]));
}

function renderOwnerFilterList() {
  const list = $("ms-owners-list");
  if (!list) return;
  if (!people.all) {
    list.replaceChildren(el("p", { class: "tag-list-empty", text: people.error || tx("common.loading") }));
    return;
  }
  const users = people.all.filter((u) => !isPendingUser(u))
    .sort((a, b) => displayName(a).localeCompare(displayName(b), LOCALE));
  list.replaceChildren(...users.map((u) => {
    const id = String(u.id);
    const box = el("input", { type: "checkbox" });
    box.checked = searchPage.owners.has(id);
    box.addEventListener("change", () => {
      if (box.checked) searchPage.owners.add(id); else searchPage.owners.delete(id);
      syncSearchFilters();
      scheduleSearch();
    });
    return el("label", { class: "check-row ms-owner" }, [box, avatarNode(u, "avatar avatar-sm"), el("span", { class: "ms-owner-name", text: displayName(u) })]);
  }));
}

function buildSearchFilters() {
  if (searchPage.built) return;
  searchPage.built = true;

  const tagsQ = el("input", { class: "input", type: "search", id: "ms-tags-q", placeholder: tx("tags.searchPh"), "aria-label": tx("tags.searchLabel"), autocomplete: "off", spellcheck: "false" });
  tagsQ.addEventListener("input", renderTagFilterList);
  const tagsPop = msPopover("ms-tags", tx("search.f.tags"), [
    el("p", { class: "hint", text: tx("search.f.tagsHint") }),
    el("div", { class: "tag-search" }, [icon("search", "icon-sm"), tagsQ]),
    el("div", { class: "tag-options ms-tag-options", id: "ms-tags-list" }),
  ]);
  tagsPop._onOpen = () => { loadTags(); renderTagFilterList(); tagsQ.focus(); };

  const ownersPop = msPopover("ms-owners", tx("search.f.owners"), [el("div", { class: "ms-owner-list", id: "ms-owners-list" })]);
  ownersPop._onOpen = () => { renderOwnerFilterList(); loadPeople().then(renderOwnerFilterList); };

  const sort = el("select", { class: "input select", id: "ms-sort" }, [
    ["relevance", "search.sort.relevance"], ["uploaded-desc", "search.sort.uploadedDesc"], ["uploaded-asc", "search.sort.uploadedAsc"],
    ["clipped-desc", "search.sort.clippedDesc"], ["clipped-asc", "search.sort.clippedAsc"],
  ].map(([v, k]) => el("option", { value: v, text: tx(k) })));
  sort.addEventListener("change", () => { searchPage.sort = sort.value; scheduleSearch(true); });

  const clear = el("button", { class: "btn btn-ghost btn-sm", type: "button", id: "ms-clear", onclick: clearSearchFilters }, [icon("x", "icon-xs"), tx("search.f.clear")]);

  const advCount = el("span", { class: "ms-pop-count", id: "ms-adv-count" });
  const adv = el("details", { class: "edit-advanced ms-adv", id: "ms-adv" }, [
    el("summary", {}, [icon("chevron-right", "icon-sm chev"), tx("search.f.advanced"), advCount]),
    el("div", { class: "ms-adv-body" }, [
      msDateRange("uploadedFrom", "uploadedTo", tx("search.f.uploaded")),
      msSeg("multipov", [["", tx("tagcat.all")], ["1", tx("search.f.multipovOnly")], ["0", tx("search.f.multipovNone")]], tx("search.f.multipov")),
      msSeg("status", [["", tx("tagcat.all")], ["uploaded", tx("search.f.statusUploaded")], ["ready", tx("search.f.statusReady")]], tx("search.f.status")),
      msSeg("trimmed", [["", tx("tagcat.all")], ["1", tx("search.f.trimmedYes")], ["0", tx("search.f.trimmedNo")]], tx("search.f.trimmed")),
    ]),
  ]);
  adv.addEventListener("toggle", () => { if (adv.open) adv.querySelectorAll(".seg").forEach(syncSegIndicator); });

  $("search-filters").replaceChildren(
    el("div", { class: "toolbar ms-toolbar" }, [
      tagsPop, ownersPop,
      msDateRange("clippedFrom", "clippedTo", tx("search.f.clipped")),
      el("label", { class: "select-wrap ms-sort" }, [el("span", { class: "sr-only", text: tx("mine.sort") }), sort]),
      clear,
    ]),
    el("div", { class: "tag-selected ms-chips", id: "ms-chips", "aria-live": "polite" }),
    adv,
  );
  syncSearchFilters();
}

// Stav filtrů → počty na tlačítkách, štítky vybraných tagů a autorů, „Zrušit“.
function syncSearchFilters() {
  if (!searchPage.built) return;
  const p = searchPage;
  const setCount = (pop, n) => { pop._count.textContent = n ? String(n) : ""; pop.classList.toggle("is-active", !!n); };
  setCount($("ms-tags"), p.tags.size);
  setCount($("ms-owners"), p.owners.size);
  const advN = msAdvancedCount();
  $("ms-adv-count").textContent = advN ? String(advN) : "";
  $("ms-clear").hidden = !msActiveFilters();
  $("ms-sort").value = p.sort;
  for (const input of document.querySelectorAll("[data-ms-date]")) input.value = p[input.dataset.msDate];
  for (const seg of document.querySelectorAll("[data-ms-seg]")) seg._render?.();

  const chips = [];
  for (const id of p.tags) {
    const t = tagStore.all?.find((x) => x.id === id);
    const chip = el("span", { class: "tag-chip" }, [
      el("span", { text: t ? tl(t) : `#${id}` }),
      el("button", { type: "button", "aria-label": tx("tags.removeNamed", { tag: t ? tl(t) : `#${id}` }), title: tx("common.remove"),
        onclick: () => { p.tags.delete(id); syncSearchFilters(); renderTagFilterList(); scheduleSearch(true); } }, icon("x", "icon-xs")),
    ]);
    if (t) tagChipColors(chip, t);
    chips.push(chip);
  }
  for (const uid of p.owners) {
    const u = people.all?.find((x) => String(x.id) === uid);
    const name = u ? displayName(u) : uid;
    chips.push(el("span", { class: "tag-chip ms-owner-chip" }, [
      u ? avatarNode(u, "avatar avatar-sm") : null,
      el("span", { text: name }),
      el("button", { type: "button", "aria-label": tx("search.f.removeOwner", { name }), title: tx("common.remove"),
        onclick: () => { p.owners.delete(uid); syncSearchFilters(); renderOwnerFilterList(); scheduleSearch(true); } }, icon("x", "icon-xs")),
    ]));
  }
  const box = $("ms-chips");
  box.replaceChildren(...chips);
  box.hidden = !chips.length;
}

function clearSearchFilters() {
  const p = searchPage;
  p.tags.clear(); p.owners.clear();
  p.clippedFrom = p.clippedTo = p.uploadedFrom = p.uploadedTo = p.multipov = p.status = p.trimmed = "";
  syncSearchFilters();
  renderTagFilterList();
  renderOwnerFilterList();
  scheduleSearch(true);
}

// ---- Výsledky -----------------------------------------------------------
function renderSearch({ keepGrid = false } = {}) {
  if (state.route?.page !== "search") return;
  buildSearchFilters();
  const p = searchPage;
  const q = searchQuery();
  const box = $("search-results");
  const n = p.clips.length;
  const more = !!p.cursor;
  const countText = `${klipy(n)}${more ? "+" : ""}`;
  $("search-sub").textContent = !p.loaded
    ? (q ? tx("search.searching", { q }) : tx("search.sub"))
    : q ? tx("search.results", { count: countText, q })
    : msActiveFilters() ? tx("search.resultsFiltered", { count: countText }) : tx("search.resultsAll", { count: countText });

  $("search-more").hidden = !(p.loaded && more);
  $("search-end").hidden = !(p.loaded && !more && n > 0);
  $("search-more-btn").disabled = p.loading;
  $("search-region").setAttribute("aria-busy", String(p.loading));
  if (keepGrid) return;

  if (p.error) {
    box.replaceChildren(el("div", { class: "state state-error", role: "alert" }, [
      icon("alert"), el("h3", { text: tx("latest.error.title") }), el("p", { text: p.error }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => runSearch(true) }, [icon("refresh", "icon-sm"), tx("common.retry")]),
    ]));
  } else if (!p.loaded) {
    // Při novém hledání zůstanou staré výsledky vidět (ztlumené), jen poprvé kostra.
    const grid = $("search-grid");
    if (grid?.isConnected) grid.classList.add("is-stale");
    else box.replaceChildren(el("div", { class: "grid", id: "search-grid" }, Array.from({ length: 8 }, skeletonCard)));
  } else if (!n) {
    box.replaceChildren(el("div", { class: "state" }, [
      icon("search"), el("h3", { text: tx("search.none.title") }),
      el("p", { text: msActiveFilters() ? tx("search.none.filters") : tx("search.none.text") }),
      msActiveFilters() ? el("button", { class: "btn btn-secondary", type: "button", onclick: clearSearchFilters }, tx("search.f.clear")) : null,
    ]));
  } else {
    box.replaceChildren(el("div", { class: "grid", id: "search-grid" }, p.clips.map(clipCard)));
  }
}

$("search-more-btn").addEventListener("click", () => runSearch(false));
// Načtení tagů / lidí → doplnit seznamy ve filtrech a názvy ve štítcích.
tagStore.listeners.add(() => { renderTagFilterList(); syncSearchFilters(); });

// Vstup na stránku hledání (router) a psaní do pole nahoře.
function enterSearch() {
  buildSearchFilters();
  syncSearchFilters();
  if (searchParams().toString() !== searchPage.lastKey) scheduleSearch(true);
  else renderSearch();
}

globalSearch.addEventListener("input", () => {
  if (globalSearch.value.trim() && state.route?.page !== "search") {
    searchReturnHash = location.hash && location.hash !== "#search" ? location.hash : "#latest";
    location.hash = "#search";
  }
  scheduleSearch();
});
globalSearch.addEventListener("keydown", (e) => {
  if (e.key !== "Escape") return;
  e.preventDefault();
  globalSearch.value = "";
  if (state.route?.page === "search") location.hash = searchReturnHash;
  globalSearch.blur();
});

// „/“ = hledat (mimo textová pole a dialogy)
document.addEventListener("keydown", (e) => {
  if (e.key !== "/" || e.ctrlKey || e.metaKey || e.altKey) return;
  if ($("view-app").hidden || document.querySelector("dialog[open]")) return;
  if (e.target.closest?.("input, textarea, select, [contenteditable]")) return;
  e.preventDefault();
  globalSearch.focus();
  globalSearch.select();
});
