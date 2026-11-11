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
      icon("alert"), el("h3", { text: "Klipy se nepodařilo načíst." }), el("p", { text: clipIndex.error }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadAllClips(true) }, [icon("refresh", "icon-sm"), "Zkusit znovu"]),
    ])];
  }
  return [
    el("p", { class: "count-note", role: "status" }, [el("span", { class: "spinner", "aria-hidden": "true" }), `${label} (${clipIndex.loaded} načteno)`]),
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
    { id: "all", label: "Vše", n: mine?.length ?? 0 },
    { id: "public", label: "Veřejné", n: mine?.filter((c) => c.can_be_public !== false).length ?? 0 },
    { id: "private", label: "Soukromé", n: mine?.filter((c) => c.can_be_public === false).length ?? 0 },
  ];
  const seg = $("mine-vis");
  const focused = seg.contains(document.activeElement) ? document.activeElement.dataset.vis : null;
  seg.replaceChildren(...visOpts.map((o) => el("button", {
    type: "button", "aria-pressed": String(minePage.vis === o.id), "data-vis": o.id,
    onclick: () => { minePage.vis = o.id; renderMine(); },
  }, [o.label, el("span", { class: "count", text: mine ? String(o.n) : "…" })])));
  if (focused) seg.querySelector(`[data-vis="${focused}"]`)?.focus();

  if (!mine) { box.replaceChildren(...indexLoadingNodes("Načítám tvoje klipy…")); return; }
  $("mine-sub").textContent = mine.length ? `Tvoje nahrané klipy · ${klipy(mine.length)}` : "Tvoje nahrané klipy.";

  let list = mine.filter((c) => {
    if (minePage.vis === "public" && c.can_be_public === false) return false;
    if (minePage.vis === "private" && c.can_be_public !== false) return false;
    return clipMatches(c, minePage.query);
  });
  if (minePage.sort === "old") list = list.slice().reverse();
  else if (minePage.sort === "title") list = list.slice().sort((a, b) => (a.title || "").localeCompare(b.title || "", "cs"));

  if (!mine.length) {
    box.replaceChildren(el("div", { class: "state" }, [
      icon("film"), el("h3", { text: "Tady bude tvoje síň slávy." }),
      el("p", { text: "Zatím je to jen prázdná stěna." }),
      el("button", { class: "btn btn-primary", type: "button", onclick: (e) => openUpload(e.currentTarget) }, [icon("upload", "icon-sm"), "Nahrát klip"]),
    ]));
  } else if (!list.length) {
    const q = minePage.query.trim();
    box.replaceChildren(el("div", { class: "state" }, [
      icon("search"),
      el("h3", { text: q ? `Žádný z tvých klipů neodpovídá „${q}“.` : "Tohle kombo zatím nikdo nezahrál." }),
      q ? null : el("p", { text: "Zkus jiný filtr." }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => {
        minePage.query = ""; minePage.vis = "all"; $("mine-search").value = ""; renderMine();
      } }, "Zrušit filtry"),
    ]));
  } else {
    box.replaceChildren(el("div", { class: "grid" }, list.map(clipCard)));
  }
}

$("mine-search").addEventListener("input", (e) => { minePage.query = e.target.value; renderMine(); });
$("mine-sort").addEventListener("change", (e) => { minePage.sort = e.target.value; renderMine(); });

// ========================================================================
// Globální hledání (#search)
// ========================================================================
const globalSearch = $("global-search");
let searchReturnHash = "#latest";

function renderSearch() {
  if (state.route?.page !== "search") return;
  const q = globalSearch.value.trim();
  const box = $("search-results");
  if (!q) {
    $("search-sub").textContent = "Prohledává název, popis, soubor, autora i tagy.";
    box.replaceChildren(el("div", { class: "state" }, [
      icon("search"), el("h3", { text: "Co hledáš?" }),
      el("p", { text: "Začni psát do pole nahoře. Víc slov najde klipy, které obsahují všechna." }),
    ]));
    return;
  }
  if (!clipIndex.clips) {
    $("search-sub").textContent = `Hledám „${q}“…`;
    box.replaceChildren(...indexLoadingNodes("Procházím klipy…"));
    return;
  }
  const res = clipIndex.clips.filter((c) => clipMatches(c, q));
  $("search-sub").textContent = `${klipy(res.length)} pro „${q}“`;
  box.replaceChildren(res.length
    ? el("div", { class: "grid" }, res.map(clipCard))
    : el("div", { class: "state" }, [
        icon("search"), el("h3", { text: "Nic jsme nenašli." }),
        el("p", { text: "Zkus jiné slovo nebo kratší dotaz." }),
      ]));
}

globalSearch.addEventListener("input", () => {
  if (globalSearch.value.trim() && state.route?.page !== "search") {
    searchReturnHash = location.hash && location.hash !== "#search" ? location.hash : "#latest";
    location.hash = "#search";
  } else {
    renderSearch();
  }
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
