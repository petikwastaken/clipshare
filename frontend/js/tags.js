// Clipshare SPA: tags.js
// Tags: shared store and the tag picker.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Tags: shared store + picker
// ========================================================================
const TAG_CATEGORIES = [
  { id: "members", label: tx("tagcat.members"), hint: tx("tagcat.members.hint") },
  { id: "games", label: tx("tagcat.games"), hint: tx("tagcat.games.hint") },
  { id: "events", label: tx("tagcat.events"), hint: tx("tagcat.events.hint") },
  { id: "other", label: tx("tagcat.other"), hint: tx("tagcat.other.hint") },
];
// Palette for new tags. All combinations have a text contrast ≥ 4.5:1.
const TAG_COLORS = [
  { bg: "#6a3eff", name: tx("color.violet") },
  { bg: "#1d4ed8", name: tx("color.blue") },
  { bg: "#047857", name: tx("color.green") },
  { bg: "#c2410c", name: tx("color.orange") },
  { bg: "#be185d", name: tx("color.pink") },
  { bg: "#b91c1c", name: tx("color.red") },
  { bg: "#f2ea00", name: tx("color.yellow") },
  { bg: "#363642", name: tx("color.gray") },
  { bg: "#0f766e", name: tx("color.teal") },
  { bg: "#0369a1", name: tx("color.sky") },
  { bg: "#7e22ce", name: tx("color.purple") },
  { bg: "#4d7c0f", name: tx("color.olive") },
  { bg: "#a16207", name: tx("color.mustard") },
  { bg: "#9f1239", name: tx("color.crimson") },
  { bg: "#c026d3", name: tx("color.magenta") },
  { bg: "#475569", name: tx("color.slate") },
];
const CATEGORY_DEFAULT_COLOR = { members: "#6a3eff", games: "#1d4ed8", events: "#c2410c", other: "#363642" };
const TAG_LABEL_MAX = 32;
const HEX_COLOR = /^#[0-9a-f]{6}$/i;

function textColorFor(bg) {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(bg.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  const lum = 0.2126 * r + 0.7152 * g + 0.0722 * b;
  return lum > 0.4 ? "#101113" : "#ffffff";
}

// Compares without case and diacritics ("pe" finds "Petík").
// Showing a tag: first letter uppercase (the saved value doesn't change).
const cap = (s) => (s ? s.charAt(0).toLocaleUpperCase("cs") + s.slice(1) : "");
const tl = (t) => cap(t?.label || "");
const fold = (s) => (s || "").toLocaleLowerCase("cs").normalize("NFD").replace(/[̀-ͯ]/g, "");
const sameLabel = (a, b) => a.trim().toLocaleLowerCase("cs") === b.trim().toLocaleLowerCase("cs");

function highlightMatch(label, query) {
  const q = fold(query.trim());
  if (!q) return [label];
  const chars = Array.from(label);
  let norm = "";
  const map = [];
  chars.forEach((c, i) => { const f = fold(c); for (let k = 0; k < f.length; k++) map.push(i); norm += f; });
  const at = norm.indexOf(q);
  if (at < 0) return [label];
  const from = map[at];
  const to = map[at + q.length - 1] + 1;
  return [chars.slice(0, from).join(""), el("mark", { text: chars.slice(from, to).join("") }), chars.slice(to).join("")];
}

// How closely the tag matches the search: 0 = match, 1 = starts with, 2 = a word starts with, 3 = contains, null = nothing.
function tagRel(label, query) {
  const fq = fold((query || "").trim());
  if (!fq) return null;
  const fl = fold(label);
  if (fl === fq) return 0;
  if (fl.startsWith(fq)) return 1;
  if (fl.split(/[\s\-_.]+/).some((w) => w.startsWith(fq))) return 2;
  if (fl.includes(fq)) return 3;
  return null;
}
// The closer the match, the bigger the badge (see [data-rel] in CSS).
function markRel(node, tag, query) {
  const r = tagRel(tag.label, query);
  if (r !== null) node.dataset.rel = String(r);
  return node;
}

// Text of the bubble when hovering a tag: name + category.
function tagTip(tag, prefix = "") {
  // A clip's tag in the API response may not have a category -> fill it in from the loaded tags.
  const category = tag?.category || tagStore.all?.find((t) => t.id === tag?.id)?.category;
  const cat = TAG_CATEGORIES.find((c) => c.id === category)?.label;
  return `${prefix}${tl(tag)}${cat ? ` · ${tx("tag.categoryNamed", { cat })}` : ""}`;
}

// Tag on a clip and in lists: the bubble with the category is worked out on hover (tags load in the background).
function tagHoverTip(node, tag, prefix = "") {
  node.addEventListener("mouseenter", () => {
    if (!tagStore.all && !tagStore.loading) loadTags().then(() => { node.title = tagTip(tag, prefix); });
    else node.title = tagTip(tag, prefix);
  });
  return node;
}

function sortTags(tags) {
  const order = Object.fromEntries(TAG_CATEGORIES.map((c, i) => [c.id, i]));
  return tags.sort((a, b) => (order[a.category] ?? 99) - (order[b.category] ?? 99) || a.label.localeCompare(b.label, LOCALE));
}

function tagChipColors(node, tag) {
  if (HEX_COLOR.test(tag.background_color || "")) node.style.background = tag.background_color;
  if (HEX_COLOR.test(tag.text_color || "")) node.style.color = tag.text_color;
}

const tagStore = { all: null, loading: false, error: null, promise: null, listeners: new Set() };

function notifyTags() { tagStore.listeners.forEach((fn) => fn()); }

function loadTags(force = false) {
  if (tagStore.loading) return tagStore.promise;
  if (tagStore.all && !force) return Promise.resolve(tagStore.all);
  tagStore.loading = true;
  tagStore.error = null;
  notifyTags();
  tagStore.promise = api("/api/tags")
    .then((data) => { tagStore.all = sortTags(Array.isArray(data) ? data : []); })
    .catch((err) => { if (err.status !== 401) tagStore.error = err.message; })
    .finally(() => { tagStore.loading = false; notifyTags(); });
  return tagStore.promise;
}

function klipy(n) {
  return tx("clips.count", { n });
}

// Segmented category switch (All / People / Games / ...) with counts.
function renderCategorySeg(box, tags, current, onPick) {
  const opts = [{ id: "all", label: tx("tagcat.all"), n: tags.length }, ...TAG_CATEGORIES.map((c) => ({ ...c, n: tags.filter((t) => t.category === c.id).length }))];
  const focused = box.contains(document.activeElement) ? document.activeElement.dataset.cat : null;
  box.replaceChildren(...opts.map((o, i) => el("button", {
    type: "button", "aria-pressed": String(current === o.id), "data-cat": o.id,
    title: tx("tags.catKey", { key: i + 1 }), "aria-keyshortcuts": String(i + 1),
    onclick: () => onPick(o.id),
  }, [o.label, el("span", { class: "count", text: String(o.n) })])));
  syncSegIndicator(box);
  if (focused) box.querySelector(`[data-cat="${focused}"]`)?.focus();
}

// barExtra: elements (e.g. the auto-tagging button) that belong to the bar
// with the search. Only visible while editing tags (in the folding variant after opening it).
// belowBar: elements right below the bar (e.g. the auto-tagging error message).
function createTagPicker(root, idPrefix, { onChange, collapsible = false, flat = false, barExtra = [], belowBar = [] } = {}) {
  const selected = new Set();
  const known = new Map();  // tags passed through setSelected (before the tag list loads)
  let query = "";
  let category = "all";
  let manage = false;

  const selectedBox = el("div", { class: "tag-selected", "aria-live": "polite" });
  const search = el("input", {
    class: "input", type: "search", id: `${idPrefix}-search`,
    ...(flat ? { role: "combobox", "aria-autocomplete": "list", "aria-expanded": "true" } : {}),
    placeholder: tx("tags.picker.placeholder"), maxlength: String(TAG_LABEL_MAX),
    autocomplete: "off", spellcheck: "false", "aria-controls": `${idPrefix}-list`,
    "aria-describedby": `${idPrefix}-hint`,
  });
  let activeIdx = -1;   // flat mode: highlighted item (↑/↓, Enter)
  let flatItems = [];
  const manageBtn = el("button", {
    class: "btn btn-ghost btn-sm", type: "button", "aria-pressed": "false",
    onclick: () => { manage = !manage; render(); },
  });
  const list = el("div", { class: "tag-list", id: `${idPrefix}-list`, role: "group", "aria-label": tx("tags.picker.available") });
  const hint = el("p", { class: "hint", id: `${idPrefix}-hint` });
  const panel = el("div", { class: "tag-picker-panel", id: `${idPrefix}-panel` }, [
    el("div", { class: "tag-picker-bar" }, [el("div", { class: "tag-search" }, [icon("search", "icon-sm"), search]), ...barExtra, manageBtn]),
    ...belowBar,
    list,
    hint,
  ]);
  root.replaceChildren(selectedBox, panel);
  root.classList.toggle("is-collapsible", collapsible);

  // Folding variant: only badges + "Add tags" below the title, the picker unfolds.
  let expanded = !collapsible;
  const addBtn = collapsible
    ? el("button", { type: "button", class: "tag-add-btn", "aria-controls": `${idPrefix}-panel`, onclick: () => setExpanded(!expanded) })
    : null;
  function setExpanded(v) {
    expanded = v;
    panel.hidden = !expanded;
    render();
    if (expanded) search.focus();
  }
  panel.hidden = !expanded;

  const byId = (id) => tagStore.all?.find((t) => t.id === id) || known.get(id);
  const exactMatch = (label) => tagStore.all?.find((t) => sameLabel(t.label, label)) || null;
  const matches = () => {
    const q = fold(query.trim());
    return (tagStore.all || []).filter((t) => !q || fold(t.label).includes(q));
  };
  const visible = () => matches();
  const changed = () => onChange?.();

  function select(tag) {
    selected.add(tag.id);
    known.set(tag.id, tag);
    query = "";
    search.value = "";
    render();
    changed();
  }

  function toggle(id) {
    if (selected.has(id)) selected.delete(id); else selected.add(id);
    render();
    changed();
  }

  async function createFromQuery() {
    const label = query.trim();
    const tag = await openTagDialog(null, { label, category: "other" });
    if (tag) {
      select(tag);
      toast(tx("tags.createdAdded", { tag: tl(tag) }));
    }
    search.focus();
  }

  async function editTag(t) {
    const saved = await openTagDialog(t);
    if (saved) toast(tx("tags.updated", { tag: tl(saved) }));
  }

  // ---- selected ----
  function renderSelected() {
    const tags = sortTags([...selected].map(byId).filter(Boolean));
    if (addBtn) {
      addBtn.setAttribute("aria-expanded", String(expanded));
      addBtn.replaceChildren(icon(expanded ? "tick" : "plus", "icon-xs"), expanded ? tx("common.done") : tags.length ? tx("tags.picker.edit") : tx("tags.picker.add"));
    }
    if (!tags.length && addBtn) {
      selectedBox.replaceChildren(addBtn);
      return;
    }
    if (!tags.length) {
      selectedBox.replaceChildren(el("span", { class: "hint", text: tx("tags.picker.none") }));
      return;
    }
    selectedBox.replaceChildren(...tags.map((t) => {
      const chip = el("span", { class: "tag-chip" }, [
        el("span", { text: tl(t), title: tagTip(t) }),
        el("button", {
          type: "button", "aria-label": tx("tags.removeNamed", { tag: tl(t) }), title: tx("common.remove"),
          onclick: () => { selected.delete(t.id); render(); changed(); (expanded ? search : addBtn || search).focus(); },
        }, icon("x", "icon-xs")),
      ]);
      tagChipColors(chip, t);
      return chip;
    }), ...(addBtn ? [addBtn] : []));
  }

  // ---- list: categories next to each other in columns, tags below each other ----
  async function addInCategory(catId) {
    const tag = await openTagDialog(null, { label: query.trim(), category: catId });
    if (tag) {
      select(tag);
      toast(tx("tags.createdAdded", { tag: tl(tag) }));
    }
    search.focus();
  }

  function tagItem(t, q) {
    if (manage) {
      const chip = el("span", { class: "tag", title: tagTip(t) }, highlightMatch(tl(t), q));
      tagChipColors(chip, t);
      markRel(chip, t, q);
      return el("span", { class: "tag-manage-row" }, [
        chip,
        el("button", {
          class: "icon-btn", type: "button", "data-focus-key": `edit-${t.id}`,
          "aria-label": tx("tags.editNamed", { tag: tl(t) }), title: tx("common.edit"), onclick: () => editTag(t),
        }, icon("pencil", "icon-xs")),
        el("button", {
          class: "icon-btn icon-btn-danger", type: "button", "data-focus-key": `del-${t.id}`,
          "aria-label": tx("tags.deleteNamed", { tag: tl(t) }), title: tx("common.delete"), onclick: () => deleteTagFlow(t),
        }, icon("trash", "icon-xs")),
      ]);
    }
    const on = selected.has(t.id);
    const opt = el("button", {
      type: "button", class: "tag tag-option", "aria-pressed": String(on), "data-focus-key": `opt-${t.id}`,
      title: on ? `${tagTip(t)} ${tx("tags.selectedHint")}` : tagTip(t),
      onclick: () => toggle(t.id),
    }, [on ? icon("tick", "icon-xs") : null, el("span", { class: "lbl" }, highlightMatch(tl(t), q))]);
    tagChipColors(opt, t);
    markRel(opt, t, q);
    return opt;
  }

  // ---- flat mode: all tags, the best match is bigger, Enter adds it ----
  function rankTags(q) {
    const fq = fold(q.trim());
    const pool = (tagStore.all || []).filter((t) => !selected.has(t.id));
    if (!fq) return sortTags(pool.slice());
    const scored = [];
    for (const t of pool) {
      const score = tagRel(t.label, q);
      if (score !== null) scored.push([score, t]);
    }
    scored.sort((a, b) => a[0] - b[0] || a[1].label.length - b[1].label.length || a[1].label.localeCompare(b[1].label, LOCALE));
    return scored.map((x) => x[1]);
  }

  function activateFlat(item) {
    if (!item) return;
    if (item.create) createFromQuery();
    else { select(item.tag); activeIdx = -1; renderList(); }
  }

  function renderFlat() {
    const q = query.trim();
    const tags = rankTags(q);
    const exact = q ? exactMatch(q) : null;
    flatItems = tags.map((t) => ({ tag: t }));
    if (q && !exact && tagStore.all) flatItems.push({ create: true });
    if (q && activeIdx < 0 && flatItems.length) activeIdx = 0;   // best match
    if (activeIdx >= flatItems.length) activeIdx = flatItems.length - 1;

    const nodes = [];
    if (!tagStore.all && tagStore.loading) {
      nodes.push(el("div", { class: "tag-flat", "aria-hidden": "true" }, [70, 96, 58, 84, 64].map((w) => el("span", { class: "sk", style: `width:${w}px;height:28px;border-radius:9999px` }))));
    } else if (!tagStore.all && tagStore.error) {
      nodes.push(el("div", { class: "tag-list-empty", role: "alert" }, [
        `${tx("tags.loadFailed")} ${tagStore.error} `,
        el("button", { class: "btn btn-ghost btn-sm", type: "button", onclick: () => loadTags(true) }, [icon("refresh", "icon-sm"), tx("common.retry")]),
      ]));
    } else {
      if (exact && selected.has(exact.id)) nodes.push(el("p", { class: "tag-list-empty", text: tx("tags.alreadyOnClip", { tag: tl(exact) }) }));
      else if (!flatItems.length) nodes.push(el("p", { class: "tag-list-empty", text: tagStore.all?.length ? tx("tags.allAdded") : tx("tags.noneYetPicker") }));
      const box = el("div", { class: "tag-flat", role: "listbox", id: `${idPrefix}-list-flat`, "aria-label": tx("tags.found") });
      flatItems.forEach((it, i) => {
        const id = `${idPrefix}-opt-${i}`;
        const active = i === activeIdx;
        let node;
        if (it.create) {
          node = el("button", { type: "button", id, role: "option", "aria-selected": String(active), class: `tag-create-chip${active ? " is-active" : ""}`, tabindex: "-1" },
            [icon("plus", "icon-xs"), `${tx("tags.createShort")} `, el("strong", { text: tx("quoted", { q }) })]);
        } else {
          node = el("button", { type: "button", id, role: "option", "aria-selected": String(active), class: `tag tag-option tag-flat-opt${active ? " is-active" : ""}`, tabindex: "-1", title: tagTip(it.tag) },
            el("span", { class: "lbl" }, highlightMatch(tl(it.tag), q)));
          tagChipColors(node, it.tag);
          markRel(node, it.tag, q);
        }
        node.addEventListener("mousedown", (e) => e.preventDefault()); // the focus stays in the search
        node.addEventListener("click", () => { activeIdx = i; activateFlat(it); search.focus(); });
        box.append(node);
      });
      nodes.push(box);
    }
    list.replaceChildren(...nodes);
    const activeEl = activeIdx >= 0 ? list.querySelector(`#${CSS.escape(`${idPrefix}-opt-${activeIdx}`)}`) : null;
    if (activeEl) {
      search.setAttribute("aria-activedescendant", activeEl.id);
      activeEl.scrollIntoView?.({ block: "nearest" });
    } else search.removeAttribute("aria-activedescendant");
  }

  function handleFlatKey(e) {
    const atEnd = search.selectionStart === search.value.length && search.selectionEnd === search.value.length;
    const next = e.key === "ArrowDown" || (e.key === "ArrowRight" && atEnd);
    const prev = e.key === "ArrowUp" || (e.key === "ArrowLeft" && atEnd && activeIdx > 0);
    if (next || prev) {
      if (!flatItems.length) return false;
      e.preventDefault();
      activeIdx = next ? (activeIdx + 1) % flatItems.length : (activeIdx - 1 + flatItems.length) % flatItems.length;
      renderFlat();
      return true;
    }
    if (e.key === "Enter") {
      e.preventDefault();
      const q = query.trim();
      if (activeIdx >= 0 && flatItems[activeIdx]) activateFlat(flatItems[activeIdx]);
      else if (q && tagStore.all) createFromQuery();
      else if (!q && addBtn) { setExpanded(false); addBtn.focus(); }
      return true;
    }
    if (e.key === "Backspace" && !search.value && selected.size) {
      // Backspace in an empty search removes the last added tag
      const last = [...selected].pop();
      selected.delete(last);
      render();
      changed();
      e.preventDefault();
      return true;
    }
    return false;
  }

  function renderList() {
    if (flat) { renderFlat(); return; }
    const focusKey = list.contains(document.activeElement) ? document.activeElement.dataset.focusKey : null;
    const scrolls = [...list.querySelectorAll(".tag-col-body")].map((b) => b.scrollTop);
    const q = query.trim();
    const nodes = [];

    if (q && tagStore.all && !exactMatch(q)) {
      nodes.push(el("button", { class: "tag-create-btn", type: "button", "data-focus-key": "create", onclick: () => createFromQuery() },
        [icon("plus", "icon-sm"), el("span", { text: tx("tags.create") }), el("strong", { text: tx("quoted", { q }) })]));
    }

    if (!tagStore.all && tagStore.loading) {
      nodes.push(el("div", { class: "tag-columns", "aria-hidden": "true" },
        TAG_CATEGORIES.map(() => el("div", { class: "sk", style: "height:140px;border-radius:12px" }))));
      nodes.push(el("span", { class: "sr-only", role: "status", text: tx("tags.loading") }));
    } else if (!tagStore.all && tagStore.error) {
      nodes.push(el("div", { class: "tag-list-empty", role: "alert" }, [
        `${tx("tags.loadFailed")} ${tagStore.error} `,
        el("button", { class: "btn btn-ghost btn-sm", type: "button", onclick: () => loadTags(true) }, [icon("refresh", "icon-sm"), tx("common.retry")]),
      ]));
    } else {
      const vis = matches();
      if (q && !vis.length) nodes.push(el("p", { class: "tag-list-empty", text: tx("tags.noMatch", { q }) }));
      nodes.push(el("div", { class: "tag-columns" }, TAG_CATEGORIES.map((cat) => {
        const inCat = vis.filter((t) => t.category === cat.id);
        return el("section", { class: "tag-col", "aria-label": cat.label }, [
          el("div", { class: "tag-col-head" }, [
            el("span", { text: cat.label }),
            el("span", { class: "count", text: String(inCat.length) }),
            el("button", {
              class: "icon-btn", type: "button", "data-focus-key": `add-${cat.id}`,
              "aria-label": tx("tags.newInCat", { cat: cat.label }), title: tx("tags.newInCatShort", { cat: cat.label }),
              onclick: () => addInCategory(cat.id),
            }, icon("plus", "icon-xs")),
          ]),
          el("div", { class: "tag-col-body" }, inCat.length
            ? inCat.map((t) => tagItem(t, q))
            : el("span", { class: "tag-col-empty", text: q ? tx("tags.col.noMatch") : tx("tags.col.empty") })),
        ]);
      })));
    }
    list.replaceChildren(...nodes);
    list.querySelectorAll(".tag-col-body").forEach((b, i) => { if (scrolls[i]) b.scrollTop = scrolls[i]; });
    if (focusKey) list.querySelector(`[data-focus-key="${CSS.escape(focusKey)}"]`)?.focus();
  }

  function render() {
    renderSelected();
    manageBtn.hidden = flat;
    manageBtn.setAttribute("aria-pressed", String(manage));
    manageBtn.replaceChildren(...(manage ? [icon("tick", "icon-sm"), tx("common.done")] : [icon("pencil", "icon-sm"), tx("tags.manage")]));
    list.classList.toggle("is-managing", manage);
    if (flat) {
      hint.replaceChildren(kbd("↑"), kbd("↓"), ` ${tx("tags.kbd.select")} · `, kbd("Enter"), ` ${tx("tags.kbd.add")} · `, kbd("⌫"), ` ${tx("tags.kbd.removeLast")} · `, kbd("Esc"), ` ${tx("tags.kbd.done")}`);
    } else {
      hint.textContent = manage
        ? tx("tags.hint.manage")
        : tx("tags.hint.pick");
    }
    renderList();
  }

  // ---- keyboard ----
  search.addEventListener("input", () => { query = search.value; activeIdx = -1; render(); });
  search.addEventListener("keydown", (e) => {
    if (flat && handleFlatKey(e)) return;
    if (e.key === "Enter") {
      e.preventDefault(); // must not submit the form
      const q = query.trim();
      if (!q || !tagStore.all) return;
      const exact = exactMatch(q);
      const vis = visible();
      if (exact) select(exact);
      else if (vis.length === 1) select(vis[0]);
      else createFromQuery();
    } else if (e.key === "Escape" && search.value) {
      e.preventDefault();
      e.stopPropagation();
      query = "";
      search.value = "";
      render();
    } else if (e.key === "Escape" && addBtn && expanded) {
      e.preventDefault();
      e.stopPropagation();
      setExpanded(false);
      addBtn.focus();
    } else if (e.key === "ArrowDown") {
      const first = list.querySelector("button");
      if (first) { e.preventDefault(); first.focus(); }
    }
  });
  list.addEventListener("keydown", (e) => {
    const keys = ["ArrowDown", "ArrowRight", "ArrowUp", "ArrowLeft", "Home", "End"];
    if (!keys.includes(e.key)) return;
    const btns = [...list.querySelectorAll("button")];
    const i = btns.indexOf(document.activeElement);
    if (i < 0) return;
    e.preventDefault();
    let next = i;
    if (e.key === "ArrowDown" || e.key === "ArrowRight") next = Math.min(btns.length - 1, i + 1);
    if (e.key === "ArrowUp" || e.key === "ArrowLeft") next = i - 1;
    if (e.key === "Home") next = 0;
    if (e.key === "End") next = btns.length - 1;
    if (next < 0) search.focus(); else btns[next].focus();
  });

  tagStore.listeners.add(() => {
    // Remove deleted tags from the selection (only with a complete, fresh list).
    if (tagStore.all && !tagStore.loading) {
      for (const id of [...selected]) if (!tagStore.all.some((t) => t.id === id)) { selected.delete(id); known.delete(id); }
    }
    if (root.isConnected) render();
  });
  render();

  return {
    getSelectedIds: () => [...selected].sort((a, b) => a - b),
    getSelectedTags: () => sortTags([...selected].map(byId).filter(Boolean)),
    setSelected(tags) {
      selected.clear();
      known.clear();
      for (const t of tags || []) { selected.add(t.id); known.set(t.id, t); }
      render();
    },
    reset() {
      selected.clear();
      known.clear();
      query = "";
      category = "all";
      manage = false;
      activeIdx = -1;
      search.value = "";
      expanded = !collapsible;
      panel.hidden = !expanded;
      render();
    },
  };
}
