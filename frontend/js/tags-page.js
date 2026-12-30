// Clipshare SPA: tags-page.js
// Tags page and tag detail.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Tags page
// ========================================================================
const tagsPage = { query: "", category: "all" };
const tagDrag = { id: null, pending: false, over: null }; // dragging tags (see below)

function renderCountNote(box) {
  box.replaceChildren();
  if (clipCounts.loading && !clipCounts.tags) {
    box.append(el("span", { class: "spinner", "aria-hidden": "true" }), tx("tags.countingShort"));
  } else if (clipCounts.error) {
    box.append(icon("alert", "icon-sm"), tx("tags.countFailed", { msg: clipCounts.error }),
      el("button", { class: "btn btn-ghost btn-sm", type: "button", onclick: () => loadClipCounts(true) }, tx("common.retry")));
  }
  box.hidden = !box.childNodes.length;
}

async function editTagWithToast(t) {
  const saved = await openTagDialog(t);
  if (saved) toast(tx("tags.updated", { tag: tl(saved) }));
}

async function newTagWithToast(defaults = {}) {
  const saved = await openTagDialog(null, defaults);
  if (saved) toast(tx("tags.created", { tag: tl(saved) }));
  return saved;
}

function tagRow(t, counts, q) {
  const chip = el("span", { class: "tag", title: tagTip(t) }, highlightMatch(tl(t), q));
  tagChipColors(chip, t);
  markRel(chip, t, q);
  const n = counts?.get(t.id) || 0;
  return el("div", {
    class: `tag-row${tagDrag.id === t.id ? " is-dragging" : ""}`, draggable: "true", "data-tag-id": String(t.id),
    title: tx("tags.dragHint"),
  }, [
    el("span", { class: "tag-row-grip", "aria-hidden": "true" }, icon("grip", "icon-sm")),
    el("a", {
      class: "tag-row-link", href: `#tags/${t.id}`, "data-focus-key": `link-${t.id}`, draggable: "false",
      title: tx("tags.showClips", { tag: tl(t) }),
    }, [chip, el("span", { class: "tag-row-count", text: counts ? klipy(n) : "…" })]),
    // The actions only show on hover (see .tag-row-actions in app.css).
    el("span", { class: "tag-row-actions" }, [
      el("button", {
        class: "icon-btn", type: "button", "data-focus-key": `migrate-${t.id}`,
        "aria-label": tx("migrate.named", { tag: tl(t) }), title: tx("migrate.short"), onclick: () => openMigrateDialog(t),
      }, icon("merge", "icon-sm")),
      el("button", {
        class: "icon-btn", type: "button", "data-focus-key": `edit-${t.id}`,
        "aria-label": tx("tags.editNamed", { tag: tl(t) }), title: tx("common.edit"), onclick: () => editTagWithToast(t),
      }, icon("pencil", "icon-sm")),
      el("button", {
        class: "icon-btn icon-btn-danger", type: "button", "data-focus-key": `del-${t.id}`,
        "aria-label": tx("tags.deleteNamed", { tag: tl(t) }), title: tx("common.delete"), onclick: () => deleteTagFlow(t),
      }, icon("trash", "icon-sm")),
    ]),
  ]);
}

function renderTagsPage() {
  if (state.route?.page !== "tags") return;
  // Don't redraw while dragging, the dragged element would disappear and the drag would break.
  if (tagDrag.id != null) { tagDrag.pending = true; return; }
  const content = $("tags-content");
  const focusKey = content.contains(document.activeElement) ? document.activeElement.dataset.focusKey : null;
  const q = tagsPage.query.trim();
  const fq = fold(q);
  const all = tagStore.all || [];
  const matching = all.filter((t) => !fq || fold(t.label).includes(fq));
  renderCategorySeg($("tags-seg"), matching, tagsPage.category, (id) => { tagsPage.category = id; renderTagsPage(); });
  renderCountNote($("tags-count-note"));
  const counts = clipCounts.tags ? tagCounts() : null;
  const nodes = [];

  if (!tagStore.all && tagStore.loading) {
    nodes.push(el("div", { class: "tag-rows", "aria-hidden": "true" }, Array.from({ length: 6 }, () => el("div", { class: "sk", style: "height:54px;border-radius:12px" }))));
  } else if (!tagStore.all && tagStore.error) {
    nodes.push(el("div", { class: "state state-error", role: "alert" }, [
      icon("alert"), el("h3", { text: tx("tags.loadFailed") }), el("p", { text: tagStore.error }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadTags(true) }, [icon("refresh", "icon-sm"), tx("common.retry")]),
    ]));
  } else if (!all.length) {
    nodes.push(el("div", { class: "state" }, [
      icon("tag"), el("h3", { text: tx("tags.empty.title") }),
      el("p", { text: tx("tags.empty.text") }),
      el("button", { class: "btn btn-primary", type: "button", onclick: () => newTagWithToast() }, [icon("plus", "icon-sm"), tx("tags.new")]),
    ]));
  } else {
    const vis = matching.filter((t) => tagsPage.category === "all" || t.category === tagsPage.category);
    if (!vis.length) {
      const cat = tagsPage.category !== "all" ? tagsPage.category : "other";
      nodes.push(el("div", { class: "state" }, [
        icon("search"),
        el("h3", { text: q ? tx("tags.noMatch", { q }) : tx("tags.catEmpty") }),
        q && !all.some((t) => sameLabel(t.label, q))
          ? el("button", { class: "btn btn-primary", type: "button", onclick: () => newTagWithToast({ label: q, category: cat }) }, [icon("plus", "icon-sm"), tx("tags.createNamed", { q })])
          : el("button", { class: "btn btn-primary", type: "button", onclick: () => newTagWithToast({ category: cat }) }, [icon("plus", "icon-sm"), tx("tags.new")]),
      ]));
    }
    // Empty categories are rendered too (hidden), they work as a target while dragging a tag.
    for (const cat of TAG_CATEGORIES) {
      if (tagsPage.category !== "all" && tagsPage.category !== cat.id) continue;
      const inCat = vis.filter((t) => t.category === cat.id);
      if (!inCat.length && !vis.length) continue;
      nodes.push(el("section", { class: `tag-section${inCat.length ? "" : " is-empty"}`, "aria-label": cat.label, "data-drop-cat": cat.id }, [
        el("h3", {}, [cat.label, el("span", { class: "count", text: String(inCat.length) })]),
        inCat.length
          ? el("div", { class: "tag-rows" }, inCat.map((t) => tagRow(t, counts, q)))
          : el("div", { class: "tag-drop-empty", text: tx("tags.dropHere") }),
      ]));
    }
  }
  content.replaceChildren(...nodes);
  if (focusKey) content.querySelector(`[data-focus-key="${CSS.escape(focusKey)}"]`)?.focus();
}

// ========================================================================
// Dragging tags between categories (mouse, HTML5 drag & drop)
//  • target = category section on the page or a category button in the switch,
//  • it's saved right away (PUT /api/tag), on an error it goes back.
// ========================================================================
function tagDropTarget(e) {
  const t = e.target.closest?.("[data-drop-cat], #tags-seg button[data-cat]:not([data-cat='all'])");
  return t && (t.closest("#tags-content") || t.closest("#tags-seg")) ? t : null;
}
const dropCat = (t) => t.dataset.dropCat || t.dataset.cat;

function setDropOver(t) {
  if (tagDrag.over === t) return;
  tagDrag.over?.classList.remove("is-drop-target");
  tagDrag.over = t;
  t?.classList.add("is-drop-target");
}

function endTagDrag() {
  if (tagDrag.id == null) return;
  setDropOver(null);
  document.querySelectorAll("#tags-content .tag-row.is-dragging").forEach((r) => r.classList.remove("is-dragging"));
  $("tags-content").classList.remove("is-dragging");
  $("tags-seg").classList.remove("is-dragging");
  tagDrag.id = null;
  if (tagDrag.pending) { tagDrag.pending = false; renderTagsPage(); }
}

async function moveTagToCategory(tag, category) {
  if (tag.category === category) return;
  const catLabel = TAG_CATEGORIES.find((c) => c.id === category)?.label || category;
  upsertTag({ ...tag, category }); // show it right away, save in the background
  try {
    const saved = await api(`/api/tag?t=${encodeURIComponent(tag.id)}`, {
      method: "PUT",
      body: JSON.stringify({ label: tag.label, category, text_color: tag.text_color, background_color: tag.background_color }),
    });
    upsertTag(saved);
    toast(tx("tags.moved", { tag: tl(saved), cat: catLabel }));
  } catch (err) {
    if (err.status === 401) return;
    if (err.status === 404) { toast(tx("tags.goneMeanwhile"), "error"); loadTags(true); return; }
    upsertTag(tag);
    toast(tx("tags.moveFailed", { msg: err.message }), "error");
  }
}

$("tags-content").addEventListener("dragstart", (e) => {
  const row = e.target.closest?.(".tag-row[data-tag-id]");
  if (!row) return;
  tagDrag.id = Number(row.dataset.tagId);
  tagDrag.pending = false;
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", row.querySelector(".tag")?.textContent || ""); // Firefox doesn't start a drag without data
  try { e.dataTransfer.setDragImage(row, 24, row.offsetHeight / 2); } catch { /* default image */ }
  // classes only in the next frame, otherwise the drag image would turn "transparent" too
  requestAnimationFrame(() => {
    if (tagDrag.id == null) return;
    row.classList.add("is-dragging");
    $("tags-content").classList.add("is-dragging");
    $("tags-seg").classList.add("is-dragging");
  });
});

for (const box of [$("tags-content"), $("tags-seg")]) {
  box.addEventListener("dragover", (e) => {
    if (tagDrag.id == null) return;
    const t = tagDropTarget(e);
    setDropOver(t);
    if (!t) return;
    e.preventDefault();
    const tag = (tagStore.all || []).find((x) => x.id === tagDrag.id);
    e.dataTransfer.dropEffect = tag && tag.category !== dropCat(t) ? "move" : "none";
  });
  box.addEventListener("dragleave", (e) => {
    if (tagDrag.over && !tagDrag.over.contains(e.relatedTarget)) setDropOver(null);
  });
  box.addEventListener("drop", (e) => {
    if (tagDrag.id == null) return;
    const t = tagDropTarget(e);
    if (!t) return;
    e.preventDefault();
    const tag = (tagStore.all || []).find((x) => x.id === tagDrag.id);
    const cat = dropCat(t);
    endTagDrag();
    if (tag) moveTagToCategory(tag, cat);
  });
}
document.addEventListener("dragend", endTagDrag);

// ========================================================================
// Keyboard shortcuts (outside text inputs and open dialogs)
//   Tags page:   N = new tag, 1-5 = category (All, People, Games, What happened, Other)
//   tag detail:  E = edit, M = move clips to another tag, Delete = delete
// ========================================================================
document.addEventListener("keydown", (e) => {
  if (e.ctrlKey || e.metaKey || e.altKey || e.repeat) return;
  if ($("view-app").hidden || document.querySelector("dialog[open]")) return;
  if (e.target.closest?.("input, textarea, select, [contenteditable]")) return;
  const page = state.route?.page;
  const key = e.key.toLowerCase();

  if (page === "tags") {
    if (key === "n") {
      e.preventDefault();
      $("tags-new-btn").click();
      return;
    }
    const categories = ["all", ...TAG_CATEGORIES.map((c) => c.id)];
    const index = Number(e.key) - 1;
    if (Number.isInteger(index) && index >= 0 && index < categories.length) {
      e.preventDefault();
      tagsPage.category = categories[index];
      renderTagsPage();
    }
    return;
  }

  if (page === "tag") {
    const tag = (tagStore.all || []).find((t) => t.id === state.route.id);
    if (!tag) return;
    if (key === "e") { e.preventDefault(); editTagWithToast(tag); }
    else if (key === "m") { e.preventDefault(); openMigrateDialog(tag); }
    else if (e.key === "Delete") { e.preventDefault(); deleteTagFlow(tag); }
  }
});

// ========================================================================
// Tag detail: clips with the tag + search in them
// ========================================================================
const tagDetail = { query: "" };

function renderTagDetail() {
  if (state.route?.page !== "tag") return;
  const id = state.route.id;
  const tag = (tagStore.all || []).find((t) => t.id === id);
  const head = $("tag-detail-head");

  if (!tag) {
    $("tag-clips-toolbar").hidden = true;
    head.replaceChildren();
    if (!tagStore.all && tagStore.loading) {
      head.append(el("div", { class: "sk", style: "height:40px;width:240px;margin-bottom:24px" }));
      tagFeedHide(true);
    } else if (!tagStore.all && tagStore.error) {
      tagFeedHide(true, el("div", { class: "state state-error", role: "alert" }, [
        icon("alert"), el("h3", { text: tx("tags.loadFailed") }), el("p", { text: tagStore.error }),
        el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadTags(true) }, [icon("refresh", "icon-sm"), tx("common.retry")]),
      ]));
    } else {
      $("page-title").textContent = tx("title.tag");
      tagFeedHide(true, el("div", { class: "state" }, [
        icon("tag"), el("h3", { text: tx("tag.notFound") }), el("p", { text: tx("tag.notFoundText") }),
        el("a", { class: "btn btn-secondary", href: "#tags" }, tx("tag.back")),
      ]));
    }
    return;
  }

  $("tag-clips-toolbar").hidden = false;
  $("page-title").textContent = tl(tag);
  document.title = `${tl(tag)} · ${tx("nav.tags")} · Clipshare`;
  const chip = el("span", { class: "tag tag-big", text: tl(tag) });
  tagChipColors(chip, tag);
  const catLabel = TAG_CATEGORIES.find((c) => c.id === tag.category)?.label || tag.category;
  // Count: without a search the total from the result, otherwise from the tag counts.
  const n = !tagDetail.query.trim() && tagFeed.loaded && tagFeed.scopeKey === String(id) ? tagFeed.total : clipCounts.tags ? tagCounts().get(id) || 0 : null;

  const focusKey = head.contains(document.activeElement) ? document.activeElement.dataset.focusKey : null;
  head.replaceChildren(el("div", { class: "tag-head" }, [
    el("h2", { class: "sr-only", text: tx("tag.named", { tag: tl(tag) }) }),
    chip,
    el("span", { class: "hint", id: "tag-detail-count", text: n != null ? `${catLabel} · ${klipy(n)}` : catLabel }),
    el("span", { style: "flex:1" }),
    el("button", { class: "btn btn-secondary", type: "button", "data-focus-key": "edit", "aria-keyshortcuts": "e", onclick: () => editTagWithToast(tag) }, [icon("pencil", "icon-sm"), tx("common.edit"), kbd("E")]),
    el("button", { class: "btn btn-secondary", type: "button", "data-focus-key": "migrate", "aria-keyshortcuts": "m", onclick: () => openMigrateDialog(tag) }, [icon("merge", "icon-sm"), tx("migrate.short"), kbd("M")]),
    el("button", { class: "btn btn-danger-ghost", type: "button", "data-focus-key": "del", "aria-keyshortcuts": "Delete", onclick: () => deleteTagFlow(tag) }, [icon("trash", "icon-sm"), tx("common.delete"), kbd("Del")]),
  ]));
  if (focusKey) head.querySelector(`[data-focus-key="${focusKey}"]`)?.focus();

  tagFeedHide(false);
  tagFeed.ensure();
}

// Clips with the tag: hard filter has_tags (unlike `tags`, which only sorts).
const tagFeed = createClipFeed({
  box: $("tag-clips-list"),
  scope: () => String(state.route?.id ?? ""),
  params: () => {
    const p = new URLSearchParams({ has_tags: String(state.route?.id ?? ""), sort: "uploaded" });
    const q = tagDetail.query.trim();
    if (q) { p.set("q", q); p.set("sort", "relevance"); }
    return p;
  },
  renderEmpty: () => {
    const q = tagDetail.query.trim();
    return q
      ? [el("div", { class: "state" }, [icon("search"), el("h3", { text: tx("search.noClipMatch", { q }) }), el("p", { text: tx("search.scopeHint") })])]
      : [el("div", { class: "state" }, [icon("film"), el("h3", { text: tx("tag.empty.title") }), el("p", { text: tx("tag.empty.text") })])];
  },
  onUpdate: (f) => {
    if (state.route?.page !== "tag" || f.loading || tagDetail.query.trim()) return;
    const tag = (tagStore.all || []).find((t) => t.id === state.route.id);
    const hint = $("tag-detail-count");
    if (tag && hint && f.total != null) hint.textContent = `${TAG_CATEGORIES.find((c) => c.id === tag.category)?.label || tag.category} · ${klipy(f.total)}`;
  },
});

// Page state instead of the list (tag doesn't exist / tags failed to load).
function tagFeedHide(hide, stateNode = null) {
  $("tag-clips-list").hidden = hide;
  $("tag-clips-state").replaceChildren(...(stateNode ? [stateNode] : []));
}
