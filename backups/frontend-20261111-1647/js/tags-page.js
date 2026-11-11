// Clipshare SPA – tags-page.js
// Stránka Tagy a detail tagu.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ========================================================================
// Stránka Tagy
// ========================================================================
const tagsPage = { query: "", category: "all" };
const tagDrag = { id: null, pending: false, over: null }; // přetahování tagů (viz níže)

function renderCountNote(box) {
  box.replaceChildren();
  if (clipIndex.loading) {
    box.append(el("span", { class: "spinner", "aria-hidden": "true" }), `Počítám klipy… (${clipIndex.loaded} načteno)`);
  } else if (clipIndex.error) {
    box.append(icon("alert", "icon-sm"), `Počty klipů se nepodařilo spočítat. ${clipIndex.error}`,
      el("button", { class: "btn btn-ghost btn-sm", type: "button", onclick: () => loadAllClips(true) }, "Zkusit znovu"));
  }
  box.hidden = !box.childNodes.length;
}

async function editTagWithToast(t) {
  const saved = await openTagDialog(t);
  if (saved) toast(`Tag „${tl(saved)}“ upraven`);
}

async function newTagWithToast(defaults = {}) {
  const saved = await openTagDialog(null, defaults);
  if (saved) toast(`Tag „${tl(saved)}“ vytvořen`);
  return saved;
}

function tagRow(t, counts, q) {
  const chip = el("span", { class: "tag", title: tagTip(t) }, highlightMatch(tl(t), q));
  tagChipColors(chip, t);
  markRel(chip, t, q);
  const n = counts?.get(t.id) || 0;
  return el("div", {
    class: `tag-row${tagDrag.id === t.id ? " is-dragging" : ""}`, draggable: "true", "data-tag-id": String(t.id),
    title: "Přetažením přesuneš tag do jiné kategorie",
  }, [
    el("span", { class: "tag-row-grip", "aria-hidden": "true" }, icon("grip", "icon-sm")),
    el("a", {
      class: "tag-row-link", href: `#tags/${t.id}`, "data-focus-key": `link-${t.id}`, draggable: "false",
      title: `Zobrazit klipy s tagem ${tl(t)}`,
    }, [chip, el("span", { class: "tag-row-count", text: counts ? klipy(n) : "…" })]),
    el("button", {
      class: "icon-btn", type: "button", "data-focus-key": `edit-${t.id}`,
      "aria-label": `Upravit tag ${tl(t)}`, title: "Upravit", onclick: () => editTagWithToast(t),
    }, icon("pencil", "icon-sm")),
    el("button", {
      class: "icon-btn icon-btn-danger", type: "button", "data-focus-key": `del-${t.id}`,
      "aria-label": `Smazat tag ${tl(t)}`, title: "Smazat", onclick: () => deleteTagFlow(t),
    }, icon("trash", "icon-sm")),
  ]);
}

function renderTagsPage() {
  if (state.route?.page !== "tags") return;
  // Během tažení nepřekreslovat – zmizel by tažený prvek a drag by se přerušil.
  if (tagDrag.id != null) { tagDrag.pending = true; return; }
  const content = $("tags-content");
  const focusKey = content.contains(document.activeElement) ? document.activeElement.dataset.focusKey : null;
  const q = tagsPage.query.trim();
  const fq = fold(q);
  const all = tagStore.all || [];
  const matching = all.filter((t) => !fq || fold(t.label).includes(fq));
  renderCategorySeg($("tags-seg"), matching, tagsPage.category, (id) => { tagsPage.category = id; renderTagsPage(); });
  renderCountNote($("tags-count-note"));
  const counts = clipIndex.clips ? tagCounts() : null;
  const nodes = [];

  if (!tagStore.all && tagStore.loading) {
    nodes.push(el("div", { class: "tag-rows", "aria-hidden": "true" }, Array.from({ length: 6 }, () => el("div", { class: "sk", style: "height:54px;border-radius:12px" }))));
  } else if (!tagStore.all && tagStore.error) {
    nodes.push(el("div", { class: "state state-error", role: "alert" }, [
      icon("alert"), el("h3", { text: "Tagy se nepodařilo načíst." }), el("p", { text: tagStore.error }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadTags(true) }, [icon("refresh", "icon-sm"), "Zkusit znovu"]),
    ]));
  } else if (!all.length) {
    nodes.push(el("div", { class: "state" }, [
      icon("tag"), el("h3", { text: "Zatím tu nejsou žádné tagy." }),
      el("p", { text: "Tagy pomáhají třídit klipy podle lidí, her a událostí." }),
      el("button", { class: "btn btn-primary", type: "button", onclick: () => newTagWithToast() }, [icon("plus", "icon-sm"), "Nový tag"]),
    ]));
  } else {
    const vis = matching.filter((t) => tagsPage.category === "all" || t.category === tagsPage.category);
    if (!vis.length) {
      const cat = tagsPage.category !== "all" ? tagsPage.category : "other";
      nodes.push(el("div", { class: "state" }, [
        icon("search"),
        el("h3", { text: q ? `Žádný tag neodpovídá „${q}“.` : "V této kategorii zatím nejsou žádné tagy." }),
        q && !all.some((t) => sameLabel(t.label, q))
          ? el("button", { class: "btn btn-primary", type: "button", onclick: () => newTagWithToast({ label: q, category: cat }) }, [icon("plus", "icon-sm"), `Vytvořit tag „${q}“`])
          : el("button", { class: "btn btn-primary", type: "button", onclick: () => newTagWithToast({ category: cat }) }, [icon("plus", "icon-sm"), "Nový tag"]),
      ]));
    }
    // Prázdné kategorie se vykreslí taky (skryté) – při tažení tagu slouží jako cíl.
    for (const cat of TAG_CATEGORIES) {
      if (tagsPage.category !== "all" && tagsPage.category !== cat.id) continue;
      const inCat = vis.filter((t) => t.category === cat.id);
      if (!inCat.length && !vis.length) continue;
      nodes.push(el("section", { class: `tag-section${inCat.length ? "" : " is-empty"}`, "aria-label": cat.label, "data-drop-cat": cat.id }, [
        el("h3", {}, [cat.label, el("span", { class: "count", text: String(inCat.length) })]),
        inCat.length
          ? el("div", { class: "tag-rows" }, inCat.map((t) => tagRow(t, counts, q)))
          : el("div", { class: "tag-drop-empty", text: "Přetáhni sem tag" }),
      ]));
    }
  }
  content.replaceChildren(...nodes);
  if (focusKey) content.querySelector(`[data-focus-key="${CSS.escape(focusKey)}"]`)?.focus();
}

// ========================================================================
// Přetahování tagů mezi kategoriemi (myš, HTML5 drag & drop)
//  • cíl = sekce kategorie na stránce nebo tlačítko kategorie v přepínači,
//  • uloží se hned (PUT /api/tag), při chybě se vrátí zpět.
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
  upsertTag({ ...tag, category }); // hned ukázat, uložit na pozadí
  try {
    const saved = await api(`/api/tag?t=${encodeURIComponent(tag.id)}`, {
      method: "PUT",
      body: JSON.stringify({ label: tag.label, category, text_color: tag.text_color, background_color: tag.background_color }),
    });
    upsertTag(saved);
    toast(`Tag „${tl(saved)}“ přesunut do kategorie ${catLabel}`);
  } catch (err) {
    if (err.status === 401) return;
    if (err.status === 404) { toast("Tag mezitím někdo smazal.", "error"); loadTags(true); return; }
    upsertTag(tag);
    toast(`Tag se nepodařilo přesunout. ${err.message}`, "error");
  }
}

$("tags-content").addEventListener("dragstart", (e) => {
  const row = e.target.closest?.(".tag-row[data-tag-id]");
  if (!row) return;
  tagDrag.id = Number(row.dataset.tagId);
  tagDrag.pending = false;
  e.dataTransfer.effectAllowed = "move";
  e.dataTransfer.setData("text/plain", row.querySelector(".tag")?.textContent || ""); // Firefox bez dat drag nespustí
  try { e.dataTransfer.setDragImage(row, 24, row.offsetHeight / 2); } catch { /* výchozí obrázek */ }
  // třídy až v dalším snímku, jinak by se „zprůhlednil“ i obrázek tažení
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
// Detail tagu – klipy s tagem + hledání v nich
// ========================================================================
const tagDetail = { query: "" };

function renderTagDetail() {
  if (state.route?.page !== "tag") return;
  const id = state.route.id;
  const tag = (tagStore.all || []).find((t) => t.id === id);
  const head = $("tag-detail-head");
  const box = $("tag-clips");

  if (!tag) {
    $("tag-clips-toolbar").hidden = true;
    head.replaceChildren();
    if (!tagStore.all && tagStore.loading) {
      head.append(el("div", { class: "sk", style: "height:40px;width:240px;margin-bottom:24px" }));
      box.replaceChildren();
    } else if (!tagStore.all && tagStore.error) {
      box.replaceChildren(el("div", { class: "state state-error", role: "alert" }, [
        icon("alert"), el("h3", { text: "Tagy se nepodařilo načíst." }), el("p", { text: tagStore.error }),
        el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadTags(true) }, [icon("refresh", "icon-sm"), "Zkusit znovu"]),
      ]));
    } else {
      $("page-title").textContent = "Tag";
      box.replaceChildren(el("div", { class: "state" }, [
        icon("tag"), el("h3", { text: "Tento tag neexistuje." }), el("p", { text: "Mohl být mezitím smazán." }),
        el("a", { class: "btn btn-secondary", href: "#tags" }, "Zpět na tagy"),
      ]));
    }
    return;
  }

  $("tag-clips-toolbar").hidden = false;
  $("page-title").textContent = tl(tag);
  document.title = `${tl(tag)} · Tagy · Clipshare`;
  const chip = el("span", { class: "tag tag-big", text: tl(tag) });
  tagChipColors(chip, tag);
  const catLabel = TAG_CATEGORIES.find((c) => c.id === tag.category)?.label || tag.category;
  const tagged = clipIndex.clips ? clipIndex.clips.filter((c) => c.tags?.some((t) => t.id === id)) : null;

  const focusKey = head.contains(document.activeElement) ? document.activeElement.dataset.focusKey : null;
  head.replaceChildren(el("div", { class: "tag-head" }, [
    el("h2", { class: "sr-only", text: `Tag ${tl(tag)}` }),
    chip,
    el("span", { class: "hint", text: tagged ? `${catLabel} · ${klipy(tagged.length)}` : catLabel }),
    el("span", { style: "flex:1" }),
    el("button", { class: "btn btn-secondary", type: "button", "data-focus-key": "edit", onclick: () => editTagWithToast(tag) }, [icon("pencil", "icon-sm"), "Upravit"]),
    el("button", { class: "btn btn-danger-ghost", type: "button", "data-focus-key": "del", onclick: () => deleteTagFlow(tag) }, [icon("trash", "icon-sm"), "Smazat"]),
  ]));
  if (focusKey) head.querySelector(`[data-focus-key="${focusKey}"]`)?.focus();

  if (!tagged) {
    if (clipIndex.error) {
      box.replaceChildren(el("div", { class: "state state-error", role: "alert" }, [
        icon("alert"), el("h3", { text: "Klipy se nepodařilo načíst." }), el("p", { text: clipIndex.error }),
        el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadAllClips(true) }, [icon("refresh", "icon-sm"), "Zkusit znovu"]),
      ]));
    } else {
      box.replaceChildren(
        el("p", { class: "count-note", role: "status" }, [el("span", { class: "spinner", "aria-hidden": "true" }), `Hledám klipy s tímto tagem… (${clipIndex.loaded} prošlo)`]),
        el("div", { class: "grid" }, Array.from({ length: 4 }, skeletonCard)),
      );
    }
    return;
  }

  const q = tagDetail.query.trim();
  const fq = fold(q);
  const list = tagged.filter((c) => clipMatches(c, q));
  if (!tagged.length) {
    box.replaceChildren(el("div", { class: "state" }, [
      icon("film"), el("h3", { text: "S tímto tagem zatím nejsou žádné klipy." }),
      el("p", { text: "Tag přidáš klipu při nahrávání nebo v jeho úpravě." }),
    ]));
  } else if (!list.length) {
    box.replaceChildren(el("div", { class: "state" }, [
      icon("search"), el("h3", { text: `Žádný klip neodpovídá „${q}“.` }),
      el("p", { text: "Hledá se v názvu, popisu, názvu souboru, jménu autora a tagech." }),
    ]));
  } else {
    box.replaceChildren(el("div", { class: "grid" }, list.map(clipCard)));
  }
}
