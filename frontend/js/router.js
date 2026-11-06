// Clipshare SPA – router.js
// Router (#latest, #mine, #tags, #tags/<id>, #search).
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ========================================================================
// Router (#latest, #tags, #tags/<id>)
// ========================================================================
const PAGE_TITLES = { latest: "Nejnovější klipy", mine: "Moje klipy", tags: "Tagy", tag: "Tag", search: "Hledání" };
const INDEX_PAGES = ["mine", "tags", "tag", "search"];

function renderIndexPages() {
  renderTagsPage();
  renderTagDetail();
  renderMine();
  renderSearch();
}

function currentRoute() {
  const h = location.hash.replace(/^#\/?/, "");
  if (h === "tags") return { page: "tags" };
  if (h === "mine") return { page: "mine" };
  if (h === "search") return { page: "search" };
  const m = h.match(/^tags\/(\d+)$/);
  if (m) return { page: "tag", id: Number(m[1]) };
  return { page: "latest" };
}

function enterRoute() {
  if (!state.user || $("view-app").hidden) return;
  const prev = state.route;
  const r = currentRoute();
  state.route = r;
  closeMenu();
  for (const page of Object.keys(PAGE_TITLES)) $(`page-${page}`).hidden = r.page !== page;
  if (!prev || prev.page !== r.page || prev.id !== r.id) {
    const pageEl = $(`page-${r.page}`);
    pageEl.classList.remove("page-enter");
    void pageEl.offsetWidth; // restart animace
    pageEl.classList.add("page-enter");
  }
  if (r.page !== "search") globalSearch.value = "";
  const navKey = r.page === "tag" ? "tags" : r.page;
  $$("[data-route]").forEach((a) => {
    if (a.dataset.route === navKey) a.setAttribute("aria-current", "page"); else a.removeAttribute("aria-current");
  });
  $("page-title").textContent = PAGE_TITLES[r.page];
  document.title = `${PAGE_TITLES[r.page]} · Clipshare`;
  if (!prev || prev.page !== r.page || prev.id !== r.id) window.scrollTo(0, 0);

  if (r.page === "latest") {
    if (state.latestStale || !state.clipsLoaded) loadClips(true);
  } else if (r.page === "tags") {
    renderTagsPage();
    loadTags(true);
    loadAllClips();
  } else if (r.page === "mine") {
    renderMine();
    loadAllClips();
  } else if (r.page === "search") {
    renderSearch();
    loadAllClips();
  } else {
    if (prev?.page !== "tag" || prev.id !== r.id) { tagDetail.query = ""; $("tag-clips-search").value = ""; }
    renderTagDetail();
    loadTags();
    loadAllClips();
  }
}

window.addEventListener("hashchange", enterRoute);
tagStore.listeners.add(() => { renderTagsPage(); renderTagDetail(); });
clipIndex.listeners.add(renderIndexPages);

$("tags-search").addEventListener("input", (e) => { tagsPage.query = e.target.value; renderTagsPage(); });
$("tags-new-btn").addEventListener("click", () => newTagWithToast({ category: tagsPage.category !== "all" ? tagsPage.category : "other" }));
$("tag-clips-search").addEventListener("input", (e) => { tagDetail.query = e.target.value; renderTagDetail(); });
