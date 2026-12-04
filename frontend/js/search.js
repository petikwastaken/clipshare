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
// Hledání (#search) – megasearch na backendu (/api/clips/search)
// ========================================================================
// Pole nahoře: text + našeptávač (tagy, pak autoři klipů). Tab přidá
// zvýrazněný návrh, Enter hledá text. Vybrané filtry jsou pilulky pod polem,
// panel Filtry má tagy, autory a pokročilé filtry (na mobilu spodní panel).
// Tagy jen řadí výš (nefiltrují). Výsledky po stránkách (kurzor z backendu).
// Autor klipu (kdo nahrál) a tag člověka (kategorie „members“, kdo je v klipu)
// se musí lišit na první pohled: autor = obrys + Discord avatar + „Autor“,
// tag = plná barva tagu + ikona tagu (stejně jako na kartě klipu).
const globalSearch = $("global-search");
const SEARCH_PAGE = 24;
const SEARCH_DEBOUNCE = 250;
const SUGG_TAGS = 6;
const SUGG_OWNERS = 4;
const PANEL_TAGS = 12;
const PANEL_OWNERS = 8;

const searchPage = {
  tags: new Set(), owners: new Set(),
  clippedFrom: "", clippedTo: "", uploadedFrom: "", uploadedTo: "",
  multipov: "", status: "", trimmed: "", sort: "relevance",
  clips: [], cursor: null, loading: false, error: null, loaded: false,
  reqId: 0, abort: null, timer: null, built: false, lastKey: null,
  sugg: [], suggIdx: -1, panelOpen: false, allTags: false, allOwners: false, ownerQ: "", focusOnEnter: false,
};

const searchQuery = () => globalSearch.value.trim();
const msRangeKeys = ["clippedFrom", "clippedTo", "uploadedFrom", "uploadedTo"];
const msActiveFilters = () => {
  const p = searchPage;
  return p.tags.size + p.owners.size + [...msRangeKeys.map((k) => p[k]), p.multipov, p.status, p.trimmed].filter(Boolean).length;
};

// Datum z <input type="date"> → začátek dne v místním čase (ISO s časovou zónou).
// „Do“ je včetně celého dne, takže se posílá začátek dne následujícího.
function dayStartIso(value, plusDays = 0) {
  if (!value) return null;
  const [y, m, d] = value.split("-").map(Number);
  const dt = new Date(y, m - 1, d + plusDays);
  return isNaN(dt) ? null : dt.toISOString();
}

// Bez textu a tagů nemá „nejlepší shoda“ podle čeho řadit → nejnovější nahrané.
function msEffectiveSort() {
  const p = searchPage;
  return p.sort === "relevance" && !searchQuery() && !p.tags.size ? "uploaded-desc" : p.sort;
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
  const [sort, order] = msEffectiveSort().split("-");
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

// ---- Data pro návrhy a panel ---------------------------------------------
const msTagCounts = () => (clipIndex.clips ? tagCounts() : null);
const msOwnerCounts = () => (clipIndex.clips ? ownerCounts() : null);
const msOwners = () => (people.all || []).filter((u) => !isPendingUser(u));
const msFindTag = (id) => tagStore.all?.find((t) => t.id === id);
const msFindOwner = (uid) => people.all?.find((u) => String(u.id) === uid);
const msCatLabel = (t) => TAG_CATEGORIES.find((c) => c.id === t.category)?.label || "";

// Shoda pro našeptávač: 0 = začíná, 1 = začíná slovo, 2 = obsahuje, -1 = nic.
function msMatchRank(text, q) {
  const t = fold(text);
  if (!q || !t) return -1;
  if (t.startsWith(q)) return 0;
  if (t.split(/[\s\-_.]+/).some((w) => w.startsWith(q))) return 1;
  return t.includes(q) ? 2 : -1;
}

function msBuildSuggestions() {
  const q = fold(searchQuery());
  if (!q) return [];
  const items = [];
  const tc = msTagCounts();
  const tags = (tagStore.all || [])
    .filter((t) => !searchPage.tags.has(t.id))
    .map((t) => ({ t, r: msMatchRank(tl(t), q) }))
    .filter((x) => x.r >= 0)
    .sort((a, b) => a.r - b.r || (tc?.get(b.t.id) || 0) - (tc?.get(a.t.id) || 0) || tl(a.t).localeCompare(tl(b.t), LOCALE))
    .slice(0, SUGG_TAGS);
  for (const { t } of tags) items.push({ kind: "tag", tag: t, n: tc ? tc.get(t.id) || 0 : null });

  const oc = msOwnerCounts();
  const owners = msOwners()
    .filter((u) => !searchPage.owners.has(String(u.id)))
    .map((u) => {
      const ranks = [displayName(u), u.username || ""].map((s) => msMatchRank(s, q)).filter((r) => r >= 0);
      return { u, r: ranks.length ? Math.min(...ranks) : -1 };
    })
    .filter((x) => x.r >= 0)
    .sort((a, b) => a.r - b.r || (oc?.get(String(b.u.id)) || 0) - (oc?.get(String(a.u.id)) || 0) || displayName(a.u).localeCompare(displayName(b.u), LOCALE))
    .slice(0, SUGG_OWNERS);
  for (const { u } of owners) items.push({ kind: "owner", user: u, n: oc ? oc.get(String(u.id)) || 0 : null });

  items.push({ kind: "text" });
  return items;
}

// ---- Našeptávač ------------------------------------------------------------
const msSuggBox = $("ms-sugg");
const msSuggOpen = () => !msSuggBox.hidden;

function msKbd(key) { return el("kbd", { class: "ms-kbd", text: key }); }

function renderSugg() {
  const p = searchPage;
  const q = searchQuery();
  if (!q || state.route?.page !== "search" || document.activeElement !== globalSearch) { closeSugg(); return; }
  p.sugg = msBuildSuggestions();
  if (p.suggIdx < 0 || p.suggIdx >= p.sugg.length) p.suggIdx = 0;
  const nodes = [];
  let lastKind = null;
  p.sugg.forEach((it, i) => {
    if (it.kind !== lastKind) {
      lastKind = it.kind;
      if (it.kind === "tag") nodes.push(el("p", { class: "ms-sugg-head", role: "presentation" }, [tx("search.sugg.tags"), el("span", { class: "ms-why", text: ` · ${tx("search.sugg.tagsWhy")}` })]));
      else if (it.kind === "owner") nodes.push(el("p", { class: "ms-sugg-head", role: "presentation" }, [tx("search.sugg.owners"), el("span", { class: "ms-why", text: ` · ${tx("search.sugg.ownersWhy")}` })]));
      else nodes.push(el("p", { class: "ms-sugg-head", role: "presentation", text: tx("search.sugg.textHead") }));
    }
    let body;
    if (it.kind === "tag") {
      const chip = el("span", { class: "tag ms-sugg-tag", text: tl(it.tag) });
      tagChipColors(chip, it.tag);
      body = [el("span", { class: "ms-opt-ico" }, icon("tag", "icon-sm")), chip, el("span", { class: "ms-opt-sub", text: msCatLabel(it.tag) }),
        el("span", { class: "ms-opt-n", text: it.n == null ? "" : klipy(it.n) })];
    } else if (it.kind === "owner") {
      const u = it.user;
      const handle = u.username && u.username !== displayName(u) ? `@${u.username}` : "";
      body = [el("span", { class: "ms-opt-ico" }, avatarNode(u, "avatar avatar-sm")), el("span", { class: "ms-opt-name", text: displayName(u) }),
        el("span", { class: "ms-opt-sub", text: handle }), el("span", { class: "ms-opt-n", text: it.n == null ? "" : klipy(it.n) })];
    } else {
      body = [el("span", { class: "ms-opt-ico" }, icon("search", "icon-sm")), el("span", { class: "ms-opt-name", text: tx("search.sugg.text", { q }) })];
    }
    const hint = el("span", { class: "ms-opt-key", "aria-hidden": "true" }, msKbd(it.kind === "text" ? "Enter" : "Tab"));
    const opt = el("div", { class: `ms-opt ms-opt-${it.kind}`, role: "option", id: `ms-opt-${i}`, "aria-selected": "false" }, [...body, hint]);
    opt.addEventListener("mousedown", (e) => e.preventDefault()); // fokus zůstane v poli
    opt.addEventListener("click", () => pickSugg(i));
    opt.addEventListener("pointermove", () => { if (p.suggIdx !== i) { p.suggIdx = i; msUpdateActive(false); } });
    nodes.push(opt);
  });
  nodes.push(el("div", { class: "ms-sugg-foot", "aria-hidden": "true" }, [
    el("span", {}, [msKbd("↑"), " ", msKbd("↓"), ` ${tx("search.sugg.move")}`]),
    el("span", {}, [msKbd("Tab"), ` ${tx("search.sugg.add")}`]),
    el("span", {}, [msKbd("Enter"), ` ${tx("search.sugg.search")}`]),
    el("span", {}, [msKbd("Esc"), ` ${tx("search.sugg.close")}`]),
  ]));
  msSuggBox.replaceChildren(...nodes);
  msSuggBox.hidden = false;
  globalSearch.setAttribute("aria-expanded", "true");
  msUpdateActive(true);
}

// Zvýrazněný návrh ukáže klávesu, kterou se potvrdí (Tab přidá, Enter hledá text).
function msUpdateActive(scroll) {
  const idx = searchPage.suggIdx;
  for (const opt of msSuggBox.querySelectorAll(".ms-opt")) opt.setAttribute("aria-selected", String(opt.id === `ms-opt-${idx}`));
  globalSearch.setAttribute("aria-activedescendant", `ms-opt-${idx}`);
  if (scroll) msSuggBox.querySelector(`#ms-opt-${idx}`)?.scrollIntoView({ block: "nearest" });
}

function closeSugg() {
  msSuggBox.hidden = true;
  globalSearch.setAttribute("aria-expanded", "false");
  globalSearch.removeAttribute("aria-activedescendant");
}

function pickSugg(i) {
  const it = searchPage.sugg[i];
  if (!it) return;
  if (it.kind === "text") { closeSugg(); scheduleSearch(true); return; }
  if (it.kind === "tag") searchPage.tags.add(it.tag.id);
  else searchPage.owners.add(String(it.user.id));
  // Text sloužil k nalezení tagu / autora → zmizí, v poli se dá psát dál.
  globalSearch.value = "";
  searchPage.suggIdx = 0;
  syncSearchQueryUi();
  closeSugg();
  syncSearchFilters();
  scheduleSearch(true);
}

function syncSearchQueryUi() {
  $("ms-q-clear").hidden = !globalSearch.value;
  msSyncSort();
}

globalSearch.addEventListener("input", () => {
  searchPage.suggIdx = 0;
  syncSearchQueryUi();
  msSyncSort();
  renderSugg();
  scheduleSearch();
});
globalSearch.addEventListener("focus", () => { if (searchQuery()) renderSugg(); });
globalSearch.addEventListener("blur", closeSugg);
globalSearch.addEventListener("keydown", (e) => {
  const p = searchPage;
  const open = msSuggOpen() && p.sugg.length;
  if (e.key === "ArrowDown" || e.key === "ArrowUp") {
    if (!open) { if (searchQuery()) { p.suggIdx = 0; renderSugg(); e.preventDefault(); } return; }
    e.preventDefault();
    const d = e.key === "ArrowDown" ? 1 : -1;
    p.suggIdx = (p.suggIdx + d + p.sugg.length) % p.sugg.length;
    msUpdateActive(true);
  } else if (e.key === "Tab" && !e.shiftKey && open && !e.isComposing) {
    e.preventDefault();
    pickSugg(p.suggIdx);
  } else if (e.key === "Enter" && !e.isComposing) {
    e.preventDefault();
    closeSugg();
    scheduleSearch(true);
    // Na dotyku schová klávesnici, ať jsou vidět výsledky.
    if (matchMedia("(hover: none)").matches) globalSearch.blur();
  } else if (e.key === "Escape") {
    e.preventDefault();
    if (msSuggOpen()) closeSugg();
    else if (globalSearch.value) { globalSearch.value = ""; syncSearchQueryUi(); scheduleSearch(true); }
    else globalSearch.blur();
  }
});
$("ms-q-clear").addEventListener("click", () => {
  globalSearch.value = "";
  syncSearchQueryUi();
  scheduleSearch(true);
  globalSearch.focus();
});

// ---- Pilulky vybraných filtrů ---------------------------------------------
function msFmtDay(value) {
  const [y, m, d] = value.split("-").map(Number);
  const dt = new Date(y, m - 1, d);
  return isNaN(dt) ? value : dt.toLocaleDateString(LOCALE, { day: "numeric", month: "numeric", year: y === new Date().getFullYear() ? undefined : "numeric" });
}
function msRangeText(from, to) {
  if (from && to) return `${msFmtDay(from)} – ${msFmtDay(to)}`;
  return from ? tx("search.f.rangeFrom", { d: msFmtDay(from) }) : tx("search.f.rangeTo", { d: msFmtDay(to) });
}

function msRemoveBtn(label, onRemove) {
  return el("button", { type: "button", class: "ms-chip-x", "aria-label": label, title: tx("common.remove"), onclick: () => {
    onRemove();
    syncSearchFilters();
    scheduleSearch(true);
    $("ms-filters-btn").focus();
  } }, icon("x", "icon-xs"));
}

function renderSearchChips() {
  const p = searchPage;
  const chips = [];
  for (const id of p.tags) {
    const t = msFindTag(id);
    const name = t ? tl(t) : `#${id}`;
    const chip = el("span", { class: "ms-chip ms-chip-tag", title: t ? tagTip(t) : null }, [
      icon("tag", "icon-xs"), el("span", { class: "ms-chip-text", text: name }),
      msRemoveBtn(tx("tags.removeNamed", { tag: name }), () => p.tags.delete(id)),
    ]);
    if (t) tagChipColors(chip, t);
    chips.push(chip);
  }
  for (const uid of p.owners) {
    const u = msFindOwner(uid);
    const name = u ? displayName(u) : uid;
    chips.push(el("span", { class: "ms-chip ms-chip-owner" }, [
      u ? avatarNode(u, "avatar avatar-sm") : null,
      el("span", { class: "ms-chip-k", text: tx("search.f.author") }),
      el("span", { class: "ms-chip-text", text: name }),
      msRemoveBtn(tx("search.f.removeOwner", { name }), () => p.owners.delete(uid)),
    ]));
  }
  const filterChip = (text, onRemove) => chips.push(el("span", { class: "ms-chip ms-chip-filter" }, [
    el("span", { class: "ms-chip-text", text }),
    msRemoveBtn(tx("search.f.removeFilter", { name: text }), onRemove),
  ]));
  if (p.clippedFrom || p.clippedTo) filterChip(`${tx("search.f.clippedShort")} ${msRangeText(p.clippedFrom, p.clippedTo)}`, () => { p.clippedFrom = p.clippedTo = ""; });
  if (p.uploadedFrom || p.uploadedTo) filterChip(`${tx("search.f.uploadedShort")} ${msRangeText(p.uploadedFrom, p.uploadedTo)}`, () => { p.uploadedFrom = p.uploadedTo = ""; });
  if (p.multipov) filterChip(tx(p.multipov === "1" ? "search.f.multipovOnly" : "search.f.multipovNone"), () => { p.multipov = ""; });
  if (p.status) filterChip(tx(p.status === "uploaded" ? "search.f.statusUploaded" : "search.f.statusReady"), () => { p.status = ""; });
  if (p.trimmed) filterChip(tx(p.trimmed === "1" ? "search.f.trimmedYes" : "search.f.trimmedNo"), () => { p.trimmed = ""; });
  const box = $("ms-chips");
  box.replaceChildren(...chips);
  box.hidden = !chips.length;
}

// ---- Panel Filtry ------------------------------------------------------------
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

// Překreslení seznamu bez ztráty fokusu: tlačítko se stejným klíčem dostane fokus zpět.
function msKeepFocus(box, render) {
  const key = document.activeElement?.closest?.("[data-ms-key]")?.dataset.msKey;
  const inside = box.contains(document.activeElement);
  render();
  if (inside && key) box.querySelector(`[data-ms-key="${CSS.escape(key)}"]`)?.focus();
}

function msMoreBtn(flag, total) {
  return el("button", { type: "button", class: "btn btn-ghost btn-sm ms-more", "data-ms-key": `more-${flag}`, onclick: () => {
    searchPage[flag] = !searchPage[flag];
    renderPanelLists();
  } }, searchPage[flag] ? tx("search.f.showLess") : tx("search.f.showAll", { n: total }));
}

// Tagy v panelu: vybrané první, pak podle počtu klipů, pak abecedně.
function renderPanelTags() {
  const box = $("ms-p-tags");
  if (!box) return;
  msKeepFocus(box, () => {
    if (!tagStore.all) { box.replaceChildren(el("p", { class: "tag-list-empty", text: tagStore.error || tx("common.loading") })); return; }
    const p = searchPage;
    const tc = msTagCounts();
    const all = [...tagStore.all].sort((a, b) =>
      (p.tags.has(b.id) - p.tags.has(a.id)) || (tc?.get(b.id) || 0) - (tc?.get(a.id) || 0) || tl(a).localeCompare(tl(b), LOCALE));
    const shown = p.allTags ? all : all.slice(0, Math.max(PANEL_TAGS, p.tags.size));
    const nodes = shown.map((t) => {
      const on = p.tags.has(t.id);
      const n = tc?.get(t.id);
      const opt = el("button", {
        type: "button", class: "tag tag-option", "aria-pressed": String(on), "data-ms-key": `t${t.id}`,
        title: `${tagTip(t)}${n != null ? ` · ${klipy(n)}` : ""}`,
        onclick: () => {
          if (on) p.tags.delete(t.id); else p.tags.add(t.id);
          syncSearchFilters();
          scheduleSearch();
        },
      }, [on ? icon("tick", "icon-xs") : null, el("span", { class: "lbl", text: tl(t) })]);
      tagChipColors(opt, t);
      return opt;
    });
    if (!all.length) nodes.push(el("p", { class: "tag-list-empty", text: tx("search.f.noTags") }));
    if (all.length > PANEL_TAGS) nodes.push(msMoreBtn("allTags", all.length));
    box.replaceChildren(...nodes);
  });
}

// Autoři v panelu: vybraní první, pak podle počtu nahraných klipů, pak abecedně.
// Víc než PANEL_OWNERS → „Zobrazit všechny“ a pole pro hledání jména.
function renderPanelOwners() {
  const box = $("ms-p-owners");
  if (!box) return;
  msKeepFocus(box, () => {
    if (!people.all) { box.replaceChildren(el("p", { class: "tag-list-empty", text: people.error || tx("common.loading") })); return; }
    const p = searchPage;
    const oc = msOwnerCounts();
    const q = fold(p.ownerQ.trim());
    const everyone = msOwners();
    $("ms-p-owner-q").hidden = everyone.length <= PANEL_OWNERS;
    const all = everyone
      .filter((u) => !q || fold(displayName(u)).includes(q) || fold(u.username || "").includes(q))
      .sort((a, b) => (p.owners.has(String(b.id)) - p.owners.has(String(a.id))) ||
        (oc?.get(String(b.id)) || 0) - (oc?.get(String(a.id)) || 0) || displayName(a).localeCompare(displayName(b), LOCALE));
    const shown = p.allOwners || q ? all : all.slice(0, Math.max(PANEL_OWNERS, p.owners.size));
    const nodes = shown.map((u) => {
      const id = String(u.id);
      const on = p.owners.has(id);
      const n = oc?.get(id);
      return el("button", {
        type: "button", class: "ms-person", "aria-pressed": String(on), "data-ms-key": `u${id}`,
        onclick: () => {
          if (on) p.owners.delete(id); else p.owners.add(id);
          syncSearchFilters();
          scheduleSearch();
        },
      }, [avatarNode(u, "avatar avatar-sm"), el("span", { class: "ms-person-name", text: displayName(u) }),
        n != null ? el("span", { class: "ms-person-n", text: String(n), title: klipy(n) }) : null,
        on ? icon("tick", "icon-xs") : null]);
    });
    if (!all.length) nodes.push(el("p", { class: "tag-list-empty", text: tx("search.f.noOwners") }));
    if (!q && all.length > PANEL_OWNERS) nodes.push(msMoreBtn("allOwners", all.length));
    box.replaceChildren(...nodes);
  });
}

function renderPanelLists() {
  if (!searchPage.panelOpen) return;
  renderPanelTags();
  renderPanelOwners();
}

function setPanelOpen(open) {
  const p = searchPage;
  p.panelOpen = open;
  $("ms-panel").hidden = !open;
  $("ms-scrim").hidden = !open;
  $("ms-filters-btn").setAttribute("aria-expanded", String(open));
  $("ms-filters-btn").classList.toggle("is-open", open);
  document.body.classList.toggle("ms-sheet-open", open);
  if (open) {
    closeSugg();
    loadTags();
    loadPeople().then(renderPanelOwners);
    loadAllClips();
    renderPanelLists();
    $("ms-panel").querySelectorAll(".seg").forEach(syncSegIndicator);
    // Na mobilu (spodní panel) přesunout fokus dovnitř.
    if (matchMedia("(max-width: 640px)").matches) $("ms-panel-close").focus({ preventScroll: true });
  }
}

function buildSearchUi() {
  if (searchPage.built) return;
  searchPage.built = true;

  // Lišta: řazení · vybrané filtry · Vymazat vše · Filtry
  const sort = el("select", { class: "input select", id: "ms-sort" }, [
    ["relevance", "search.sort.relevance"], ["uploaded-desc", "search.sort.uploadedDesc"], ["uploaded-asc", "search.sort.uploadedAsc"],
    ["clipped-desc", "search.sort.clippedDesc"], ["clipped-asc", "search.sort.clippedAsc"],
  ].map(([v, k]) => el("option", { value: v, text: tx(k) })));
  sort.addEventListener("change", () => { searchPage.sort = sort.value; scheduleSearch(true); });
  const filtersBtn = el("button", { type: "button", class: "btn btn-secondary ms-filters-btn", id: "ms-filters-btn", "aria-expanded": "false", "aria-controls": "ms-panel",
    onclick: () => setPanelOpen(!searchPage.panelOpen) }, [icon("sliders", "icon-sm"), tx("search.filters"), el("span", { class: "ms-badge", id: "ms-badge" })]);
  $("ms-bar").replaceChildren(
    el("label", { class: "select-wrap ms-sort" }, [el("span", { class: "sr-only", text: tx("search.sortLabel") }), sort]),
    el("div", { class: "ms-chips", id: "ms-chips", "aria-label": tx("search.f.selected"), role: "group" }),
    el("button", { type: "button", class: "btn btn-ghost btn-sm", id: "ms-clear", onclick: clearSearchFilters }, tx("search.f.clearAll")),
    filtersBtn,
  );

  // Panel: Tagy · Autor klipu · Pokročilé
  const ownerQ = el("input", { class: "input", type: "search", id: "ms-p-owner-q", placeholder: tx("search.f.findOwner"), "aria-label": tx("search.f.findOwner"), autocomplete: "off", spellcheck: "false", hidden: true });
  ownerQ.addEventListener("input", () => { searchPage.ownerQ = ownerQ.value; renderPanelOwners(); });
  const head = (title, why) => el("p", { class: "ms-label ms-sec-head" }, [title, why ? el("span", { class: "ms-why", text: ` · ${why}` }) : null]);
  $("ms-panel").replaceChildren(
    el("div", { class: "ms-panel-top" }, [
      el("h3", { text: tx("search.filters") }),
      el("button", { type: "button", class: "icon-btn", id: "ms-panel-close", "aria-label": tx("search.f.close"), title: tx("search.f.close"), onclick: () => { setPanelOpen(false); filtersBtn.focus(); } }, icon("x", "icon-sm")),
    ]),
    el("div", { class: "ms-sec" }, [head(tx("search.sugg.tags"), tx("search.sugg.tagsWhy")), el("div", { class: "tag-options ms-p-tags", id: "ms-p-tags" }),
      el("p", { class: "hint ms-hint", text: tx("search.f.tagsHint") })]),
    el("div", { class: "ms-sec" }, [head(tx("search.sugg.owners"), tx("search.sugg.ownersWhy")),
      el("div", { class: "ms-p-owners", id: "ms-p-owners" }), ownerQ]),
    el("div", { class: "ms-divider" }),
    el("div", { class: "ms-sec" }, [head(tx("search.f.advanced")),
      el("div", { class: "ms-adv-grid" }, [
        msDateRange("clippedFrom", "clippedTo", tx("search.f.clipped")),
        msDateRange("uploadedFrom", "uploadedTo", tx("search.f.uploaded")),
        msSeg("multipov", [["", tx("tagcat.all")], ["1", tx("search.f.multipovOnly")], ["0", tx("search.f.multipovNone")]], tx("search.f.multipov")),
        msSeg("status", [["", tx("tagcat.all")], ["uploaded", tx("search.f.statusUploaded")], ["ready", tx("search.f.statusReady")]], tx("search.f.status")),
        msSeg("trimmed", [["", tx("tagcat.all")], ["1", tx("search.f.trimmedYes")], ["0", tx("search.f.trimmedNo")]], tx("search.f.trimmed")),
      ])]),
    el("div", { class: "ms-panel-foot" }, [
      el("button", { type: "button", class: "btn btn-ghost", onclick: clearSearchFilters }, tx("search.f.clearAll")),
      el("button", { type: "button", class: "btn btn-secondary ms-close-desk", onclick: () => { setPanelOpen(false); filtersBtn.focus(); } }, tx("search.f.close")),
      el("button", { type: "button", class: "btn btn-primary ms-close-mob", onclick: () => { setPanelOpen(false); filtersBtn.focus(); } }, tx("search.f.showResults")),
    ]),
  );
  $("ms-scrim").addEventListener("click", () => setPanelOpen(false));
  syncSearchFilters();
}

// Stav filtrů → pilulky, počet na Filtry, „Vymazat vše“, hodnoty v panelu.
function syncSearchFilters() {
  if (!searchPage.built) return;
  const p = searchPage;
  const n = msActiveFilters();
  $("ms-badge").textContent = n ? String(n) : "";
  $("ms-clear").hidden = !n;
  msSyncSort();
  for (const input of document.querySelectorAll("[data-ms-date]")) input.value = p[input.dataset.msDate];
  for (const seg of document.querySelectorAll("[data-ms-seg]")) seg._render?.();
  renderSearchChips();
  renderPanelLists();
}

// Select ukazuje řazení, které se opravdu použije (bez dotazu „Naposledy nahrané“).
function msSyncSort() {
  const sel = $("ms-sort");
  if (sel) sel.value = msEffectiveSort();
}

function clearSearchFilters() {
  const p = searchPage;
  p.tags.clear(); p.owners.clear();
  for (const k of msRangeKeys) p[k] = "";
  p.multipov = p.status = p.trimmed = "";
  syncSearchFilters();
  scheduleSearch(true);
}

// Esc zavře panel Filtry (pokud fokus není v poli hledání, to má vlastní Esc).
document.addEventListener("keydown", (e) => {
  if (e.key !== "Escape" || !searchPage.panelOpen || e.target === globalSearch) return;
  if (document.querySelector("dialog[open]")) return;
  e.preventDefault();
  setPanelOpen(false);
  $("ms-filters-btn").focus();
});

// ---- Výsledky -----------------------------------------------------------
function renderSearch({ keepGrid = false } = {}) {
  if (state.route?.page !== "search") return;
  buildSearchUi();
  const p = searchPage;
  const q = searchQuery();
  const box = $("search-results");
  const n = p.clips.length;
  const more = !!p.cursor;
  const countText = `${klipy(n)}${more ? "+" : ""}`;
  $("search-sub").textContent = !p.loaded
    ? (q ? tx("search.searching", { q }) : "")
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
      msActiveFilters() ? el("button", { class: "btn btn-secondary", type: "button", onclick: clearSearchFilters }, tx("search.f.clearAll")) : null,
    ]));
  } else {
    box.replaceChildren(el("div", { class: "grid", id: "search-grid" }, p.clips.map(clipCard)));
  }
}

$("search-more-btn").addEventListener("click", () => runSearch(false));
// Načtení tagů / klipů (počty) → doplnit návrhy, panel a názvy v pilulkách.
tagStore.listeners.add(() => { syncSearchFilters(); if (msSuggOpen()) renderSugg(); });
clipIndex.listeners.add(() => { if (!clipIndex.loading) { renderPanelLists(); if (msSuggOpen()) renderSugg(); } });

// Vstup na stránku hledání (router).
function enterSearch(prevPage) {
  buildSearchUi();
  syncSearchQueryUi();
  loadTags();
  loadPeople().then(() => { syncSearchFilters(); if (msSuggOpen()) renderSugg(); });
  loadAllClips(); // počty u tagů a autorů
  syncSearchFilters();
  if (searchParams().toString() !== searchPage.lastKey) scheduleSearch(true);
  else renderSearch();
  // Fokus do pole: po „/“ vždy, po přechodu z jiné stránky jen s myší (na mobilu by vyjela klávesnice).
  if (searchPage.focusOnEnter || (prevPage !== "search" && matchMedia("(hover: hover) and (pointer: fine)").matches)) {
    searchPage.focusOnEnter = false;
    globalSearch.focus({ preventScroll: true });
  }
}

// „/“ = hledat (mimo textová pole a dialogy)
document.addEventListener("keydown", (e) => {
  if (e.key !== "/" || e.ctrlKey || e.metaKey || e.altKey) return;
  if ($("view-app").hidden || document.querySelector("dialog[open]")) return;
  if (e.target.closest?.("input, textarea, select, [contenteditable]")) return;
  e.preventDefault();
  if (state.route?.page === "search") { globalSearch.focus(); globalSearch.select(); }
  else { searchPage.focusOnEnter = true; location.hash = "#search"; }
});
