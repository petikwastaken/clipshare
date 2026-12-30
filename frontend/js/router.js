// Clipshare SPA: router.js
// Router (#latest, #mine, #tags, #tags/<id>, #search, #people, #people/<uid>).
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Router (#latest, #tags, #tags/<id>)
// ========================================================================
const PAGE_TITLES = { latest: tx("nav.latest"), mine: tx("nav.mine"), tags: tx("nav.tags"), tag: tx("title.tag"), search: tx("title.search"), people: tx("nav.people"), person: tx("title.person") };
const INDEX_PAGES = ["mine", "tags", "tag", "search", "people", "person"];

function renderIndexPages() {
  renderTagsPage();
  renderTagDetail();
  renderMine();
  renderSearch();
  renderPeoplePages();
}

function currentRoute() {
  const h = location.hash.replace(/^#\/?/, "");
  if (h === "tags") return { page: "tags" };
  if (h === "mine") return { page: "mine" };
  if (h === "search") return { page: "search" };
  if (h === "people") return { page: "people" };
  const p = h.match(/^people\/(\d+)$/);
  if (p) return { page: "person", id: p[1] }; // Discord ID as text (doesn't fit into a number)
  const m = h.match(/^tags\/(\d+)$/);
  if (m) return { page: "tag", id: Number(m[1]) };
  return { page: "latest" };
}

function enterRoute() {
  if (!state.user || $("view-app").hidden) return;
  const prev = state.route;
  const r = currentRoute();
  state.route = r;
  if (r.page !== "people") people.banMode = false;
  closeMenu();
  if (r.page !== "search" && searchPage.panelOpen) setPanelOpen(false);
  for (const page of Object.keys(PAGE_TITLES)) $(`page-${page}`).hidden = r.page !== page;
  if (!prev || prev.page !== r.page || prev.id !== r.id) {
    const pageEl = $(`page-${r.page}`);
    pageEl.classList.remove("page-enter");
    void pageEl.offsetWidth; // restart the animation
    pageEl.classList.add("page-enter");
  }
  const navKey = r.page === "tag" ? "tags" : r.page === "person" ? "people" : r.page;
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
    loadClipCounts();
  } else if (r.page === "mine") {
    renderMine();
  } else if (r.page === "search") {
    enterSearch(prev?.page);
  } else if (r.page === "people" || r.page === "person") {
    if (r.page === "person" && (prev?.page !== "person" || prev.id !== r.id)) { people.personQuery = ""; $("person-clips-search").value = ""; }
    renderPeoplePages();
    loadPeople(r.page === "people");
    loadClipCounts();
  } else {
    if (prev?.page !== "tag" || prev.id !== r.id) { tagDetail.query = ""; $("tag-clips-search").value = ""; }
    renderTagDetail();
    loadTags();
    loadClipCounts();
  }
}

window.addEventListener("hashchange", enterRoute);
tagStore.listeners.add(() => { renderTagsPage(); renderTagDetail(); });
// The counts arrived -> tags and people (clip lists are just redrawn from memory).
clipCounts.listeners.add(() => { if (!clipCounts.loading) renderIndexPages(); });

$("tags-search").addEventListener("input", (e) => { tagsPage.query = e.target.value; renderTagsPage(); });
$("tags-new-btn").title = tx("tags.newKey");
$("tags-new-btn").setAttribute("aria-keyshortcuts", "n");
$("tags-new-btn").addEventListener("click", () => newTagWithToast({ category: tagsPage.category !== "all" ? tagsPage.category : "other" }));
$("tag-clips-search").addEventListener("input", (e) => { tagDetail.query = e.target.value; tagFeed.schedule(); });
