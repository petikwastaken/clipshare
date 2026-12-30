// Clipshare SPA: dialogs.js
// Context menu, confirm dialogs, tag dialog, deleting a tag.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Context menu (...)
// ========================================================================
let menuState = null;

function closeMenu(returnFocus = false) {
  if (!menuState) return;
  const { menu, anchor, onDoc, onMove, onClose } = menuState;
  menuState = null;
  menu.classList.add("is-leaving");
  setTimeout(() => menu.remove(), 120);
  document.removeEventListener("pointerdown", onDoc, true);
  window.removeEventListener("scroll", onMove, true);
  window.removeEventListener("resize", onMove);
  anchor.setAttribute("aria-expanded", "false");
  onClose?.();
  if (returnFocus && anchor.isConnected) anchor.focus();
}

function openMenu(anchor, items, { onClose } = {}) {
  closeMenu();
  const menu = el("div", { class: "menu", role: "menu" });
  for (const it of items) {
    if (it === "sep") { menu.append(el("hr", { role: "separator" })); continue; }
    menu.append(el("button", {
      type: "button", role: "menuitem", class: it.danger ? "danger" : null,
      onclick: () => { closeMenu(true); it.onSelect(); },
    }, [icon(it.icon, "icon-sm"), it.label]));
  }
  document.body.append(menu);

  const r = anchor.getBoundingClientRect();
  const mw = menu.offsetWidth;
  const mh = menu.offsetHeight;
  const left = Math.max(8, Math.min(r.right - mw, innerWidth - mw - 8));
  let top = r.bottom + 4;
  if (top + mh > innerHeight - 8) top = Math.max(8, r.top - mh - 4);
  menu.style.left = `${left}px`;
  menu.style.top = `${top}px`;

  const onDoc = (e) => { if (!menu.contains(e.target) && !anchor.contains(e.target)) closeMenu(false); };
  const onMove = () => closeMenu(false);
  menu.addEventListener("keydown", (e) => {
    const btns = [...menu.querySelectorAll("button")];
    const i = btns.indexOf(document.activeElement);
    if (e.key === "ArrowDown") { e.preventDefault(); btns[(i + 1) % btns.length].focus(); }
    else if (e.key === "ArrowUp") { e.preventDefault(); btns[(i - 1 + btns.length) % btns.length].focus(); }
    else if (e.key === "Home") { e.preventDefault(); btns[0].focus(); }
    else if (e.key === "End") { e.preventDefault(); btns[btns.length - 1].focus(); }
    else if (e.key === "Escape") { e.preventDefault(); closeMenu(true); }
    else if (e.key === "Tab") closeMenu(false);
  });
  document.addEventListener("pointerdown", onDoc, true);
  window.addEventListener("scroll", onMove, true);
  window.addEventListener("resize", onMove);
  anchor.setAttribute("aria-expanded", "true");
  menuState = { menu, anchor, onDoc, onMove, onClose };
  menu.querySelector("button")?.focus();
}

function openClipMenu(clip, anchor) {
  if (menuState?.anchor === anchor) { closeMenu(true); return; }
  const card = anchor.closest(".clip-card");
  card?.classList.add("is-menu-open");
  const items = [
    { label: tx("clip.play"), icon: "play", onSelect: () => openPlayer(clip, { list: siblingClips(anchor) }) },
    { label: tx("clip.copyLink"), icon: "link", onSelect: () => copyShareLink(clip, anchor.closest(".clip-card")?.querySelector("[data-share-btn]") || anchor) },
  ];
  items.push(
    { label: tx("clip.editTrim"), icon: "pencil", onSelect: () => openEditClip(clip) },
  );
  if (canDeleteClip(clip)) items.push("sep", { label: tx("clip.delete"), icon: "trash", danger: true, onSelect: () => deleteClipFlow(clip) });
  openMenu(anchor, items, { onClose: () => card?.classList.remove("is-menu-open") });
}

// ========================================================================
// Confirm dialog (deleting, discarding changes)
// ========================================================================
const confirmDlg = $("confirm");
closeOnBackdrop(confirmDlg, () => { const c = $("confirm-cancel"); if (!c.disabled) c.click(); });

// Three options: Yes (A / Enter), No (N), Back (Esc).
function askChoice({ title, body, yesLabel, noLabel, cancelLabel }) {
  return new Promise((resolve) => {
    const ok = $("confirm-ok");
    const deny = $("confirm-deny");
    const cancel = $("confirm-cancel");
    const returnFocus = document.activeElement;
    let done = false;
    $("confirm-title").textContent = title;
    $("confirm-body").textContent = body;
    $("confirm-error").hidden = true;
    ok.className = "btn btn-primary";
    ok.disabled = false;
    cancel.disabled = false;
    ok.replaceChildren(yesLabel, kbd("A"));
    deny.replaceChildren(noLabel, kbd("N"));
    cancel.replaceChildren(cancelLabel, kbd("Esc"));
    deny.hidden = false;

    const finish = (result) => {
      if (done) return;
      done = true;
      ok.removeEventListener("click", onYes);
      deny.removeEventListener("click", onNo);
      cancel.removeEventListener("click", onCancel);
      confirmDlg.removeEventListener("cancel", onDlgCancel);
      confirmDlg.removeEventListener("keydown", onKey);
      confirmDlg.removeEventListener("close", onClose);
      const back = () => {
        deny.hidden = true;
        cancel.replaceChildren(tx("common.cancel"));
        if (result === "cancel" && returnFocus?.isConnected) returnFocus.focus();
      };
      if (confirmDlg.open) { confirmDlg.addEventListener("close", back, { once: true }); confirmDlg.close(); }
      else back();
      resolve(result);
    };
    const onYes = () => finish("yes");
    const onNo = () => finish("no");
    const onCancel = () => finish("cancel");
    const onDlgCancel = (e) => { e.preventDefault(); finish("cancel"); };
    const onClose = () => finish("cancel");
    const onKey = (e) => {
      if (e.ctrlKey || e.metaKey || e.altKey) return;
      const k = e.key.toLowerCase();
      if (k === "a" || (k === "enter" && !e.target.closest("button"))) { e.preventDefault(); finish("yes"); }
      else if (k === "n") { e.preventDefault(); finish("no"); }
    };
    ok.addEventListener("click", onYes);
    deny.addEventListener("click", onNo);
    cancel.addEventListener("click", onCancel);
    confirmDlg.addEventListener("cancel", onDlgCancel);
    confirmDlg.addEventListener("keydown", onKey);
    confirmDlg.addEventListener("close", onClose);
    confirmDlg.showModal();
    ok.focus();
  });
}

function confirmAction({ title, body, confirmLabel, danger = true, action = null }) {
  $("confirm-deny").hidden = true;
  $("confirm-cancel").replaceChildren(tx("common.cancel"));
  return new Promise((resolve) => {
    const ok = $("confirm-ok");
    const cancel = $("confirm-cancel");
    const returnFocus = document.activeElement;
    let busy = false;
    let done = false;

    $("confirm-title").textContent = title;
    $("confirm-body").textContent = body;
    $("confirm-error").hidden = true;
    ok.className = `btn ${danger ? "btn-danger" : "btn-primary"}`;
    ok.replaceChildren(confirmLabel);
    ok.disabled = false;
    cancel.disabled = false;

    const finish = (result) => {
      if (done) return;
      done = true;
      ok.removeEventListener("click", onOk);
      cancel.removeEventListener("click", onCancel);
      confirmDlg.removeEventListener("cancel", onDlgCancel);
      confirmDlg.removeEventListener("close", onClose);
      // Return the focus only after closing (during the leaving animation the rest of the page is inert).
      const back = () => { if (returnFocus?.isConnected) returnFocus.focus(); };
      if (confirmDlg.open) { confirmDlg.addEventListener("close", back, { once: true }); confirmDlg.close(); }
      else back();
      resolve(result);
    };
    const onOk = async () => {
      if (busy) return;
      if (!action) { finish(true); return; }
      busy = true;
      ok.disabled = true;
      cancel.disabled = true;
      ok.replaceChildren(el("span", { class: "spinner", "aria-hidden": "true" }), tx("common.working"));
      $("confirm-error").hidden = true;
      try {
        await action();
        finish(true);
      } catch (err) {
        busy = false;
        ok.disabled = false;
        cancel.disabled = false;
        ok.replaceChildren(confirmLabel);
        if (err.status === 401) { finish(false); return; }
        $("confirm-error-text").textContent = err.message;
        $("confirm-error").hidden = false;
      }
    };
    const onCancel = () => { if (!busy) finish(false); };
    const onDlgCancel = (e) => { e.preventDefault(); onCancel(); };
    const onClose = () => finish(false);

    ok.addEventListener("click", onOk);
    cancel.addEventListener("click", onCancel);
    confirmDlg.addEventListener("cancel", onDlgCancel);
    confirmDlg.addEventListener("close", onClose);
    confirmDlg.showModal();
    (danger ? cancel : ok).focus();
  });
}

// ========================================================================
// Tag dialog (new / edit)
// ========================================================================
const tagDialog = $("tag-dialog");
let tagDlg = null;

function upsertTag(tag) {
  tagStore.all = sortTags([...(tagStore.all || []).filter((t) => t.id !== tag.id), tag]);
  forEachClip((c) => {
    if (!c.tags?.some((t) => t.id === tag.id)) return false;
    c.tags = sortTags(c.tags.map((t) => (t.id === tag.id ? tag : t)));
    return true;
  });
  notifyTags();
}

function openTagDialog(tag = null, defaults = {}) {
  return new Promise((resolve) => {
    if (isShown(tagDialog)) { resolve(null); return; }
    const cat = tag?.category || defaults.category || "other";
    const palette = TAG_COLORS.map((c) => c.bg);
    const current = tag && HEX_COLOR.test(tag.background_color || "") ? tag.background_color.toLowerCase() : null;
    const st = {
      tag, resolve, result: null, busy: false,
      returnFocus: document.activeElement,
      category: cat,
      color: current || CATEGORY_DEFAULT_COLOR[cat],
    };
    tagDlg = st;
    st.links = createTagLinksEditor(tag, cat);

    $("tag-dialog-title").textContent = tag ? tx("tagdlg.editTitle") : tx("tags.new");
    $("tag-form-delete").hidden = !tag; // only an existing tag can be deleted
    const submit = $("tag-form-submit");
    const labelInput = el("input", {
      class: "input", type: "text", id: "tag-dlg-label", maxlength: String(TAG_LABEL_MAX), autocomplete: "off",
      value: tag ? tag.label : (defaults.label || "").slice(0, TAG_LABEL_MAX),
    });
    const counter = el("span", { class: "counter", "aria-hidden": "true" });
    const error = el("p", { class: "field-error", role: "alert", hidden: true });
    const preview = el("span", { class: "tag-chip", style: "padding-right:10px" }, el("span"));

    const findDup = (label) => tagStore.all?.find((t) => t.id !== tag?.id && sameLabel(t.label, label)) || null;
    const update = () => {
      const label = labelInput.value.trim();
      counter.textContent = `${Array.from(labelInput.value).length}/${TAG_LABEL_MAX}`;
      preview.firstChild.textContent = cap(label) || tx("tagdlg.namePh");
      preview.style.background = st.color;
      preview.style.color = textColorFor(st.color);
      const dup = label && findDup(label);
      if (!st.serverError) {
        error.hidden = !dup;
        if (dup) error.replaceChildren(icon("alert", "icon-sm"), tx("tagdlg.dup", { tag: tl(dup) }));
      }
      submit.disabled = st.busy || !label || !!dup;
    };
    st.labelInput = labelInput;
    st.setError = (msg) => {
      st.serverError = true;
      error.replaceChildren(icon("alert", "icon-sm"), msg);
      error.hidden = false;
    };
    st.setBusy = (busy) => {
      st.busy = busy;
      submit.replaceChildren(...(busy
        ? [el("span", { class: "spinner", "aria-hidden": "true" }), tx("common.saving")]
        : [tag ? tx("tagdlg.save") : tx("tags.create")]));
      tagDialog.querySelectorAll("[data-close]").forEach((b) => { b.disabled = busy; });
      $("tag-form-delete").disabled = busy;
      update();
    };
    labelInput.addEventListener("input", () => { st.serverError = false; update(); });

    const catGroup = el("div", { class: "cat-cards", role: "radiogroup", "aria-label": tx("tagdlg.category") }, TAG_CATEGORIES.map((c) => {
      const input = el("input", { type: "radio", class: "sr-only", name: "tag-dlg-cat", value: c.id, checked: st.category === c.id });
      input.addEventListener("change", () => {
        // The color follows the category until the user changes it.
        if (st.color === CATEGORY_DEFAULT_COLOR[st.category]) {
          st.color = CATEGORY_DEFAULT_COLOR[c.id];
          const sw = tagDialog.querySelector(`input[name="tag-dlg-color"][value="${st.color}"]`);
          if (sw) sw.checked = true;
        }
        st.category = c.id;
        st.links.setCategory(c.id);
        update();
      });
      return el("label", { class: "cat-card" }, [input, el("strong", { text: c.label }), el("span", { text: c.hint })]);
    }));

    const colors = TAG_COLORS.slice();
    if (current && !palette.includes(current)) colors.unshift({ bg: current, name: tx("tagdlg.currentColor") });
    const swatches = el("div", { class: "swatches", role: "radiogroup", "aria-label": tx("tagdlg.color") }, colors.map((c) => {
      const input = el("input", { type: "radio", class: "sr-only", name: "tag-dlg-color", value: c.bg, checked: st.color === c.bg, "aria-label": c.name });
      input.addEventListener("change", () => { st.color = c.bg; update(); });
      return el("label", { title: c.name, style: `background:${c.bg};color:${textColorFor(c.bg)}` }, [input, icon("tick", "icon-xs")]);
    }));

    $("tag-form-body").replaceChildren(
      el("div", { class: "field" }, [
        el("label", { for: "tag-dlg-label", text: tx("field.title") }),
        el("div", { class: "row", style: "display:flex;gap:8px;align-items:center" }, [labelInput, counter]),
        error,
      ]),
      el("div", { class: "field" }, [el("span", { class: "label", text: tx("tagdlg.category") }), catGroup]),
      el("div", { class: "field tag-color-field" }, [el("span", { class: "label", text: tx("tagdlg.colorLabel") }), swatches]),
      el("div", { class: "tag-create-preview" }, [tx("tagdlg.preview"), preview]),
      st.links.node,
      ...(tag ? [el("p", { class: "hint", text: tx("tagdlg.editHint") })] : []),
    );
    st.setBusy(false);
    tagDialog.showModal();
    labelInput.focus();
    labelInput.select();
  });
}

$("tag-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const st = tagDlg;
  if (!st || st.busy) return;
  const label = st.labelInput.value.trim();
  if (!label) { st.setError(tx("tagdlg.err.empty")); st.labelInput.focus(); return; }
  const fields = {
    label, category: st.category,
    text_color: textColorFor(st.color),
    background_color: st.color,
  };
  const body = JSON.stringify(fields);

  // Editing an existing tag is instant: we show the change right away, close
  // the dialog and save in the background. The caller shows the "Tag edited" toast.
  // When saving fails, we put the original tag back and show an error toast.
  if (st.tag) {
    saveTagInBackground(st.tag, fields, body, st.links);
    st.result = { ...st.tag, ...fields };
    tagDialog.close();
    return;
  }

  // A new tag has no ID yet (the backend assigns it), so we wait for the save.
  st.setBusy(true);
  try {
    const saved = await api("/api/tags", { method: "POST", body });
    saved.links = [];
    upsertTag(saved);
    st.result = saved;

    // Links with Discord are only saved to an already saved tag (a new tag
    // has no ID until then). When they fail, the tag stays saved.
    try {
      await st.links.apply(saved.id);
    } catch (err) {
      if (err.status === 401) return;
      toast(tx("taglink.err", { msg: err.message }), "error");
    }
    loadTags(true); // loads the links of the new tag

    st.busy = false;
    tagDialog.close();
  } catch (err) {
    if (err.status === 401) return;
    st.setBusy(false);
    if (err.status === 409) st.setError(tx("tagdlg.err.exists"));
    else st.setError(tx("tagdlg.err.save", { msg: err.message }));
    st.labelInput.focus();
  }
});
// Saving an edited tag in the background (the dialog is already closed).
//   original = the tag before the edit (to put it back on an error),
//   fields   = new values, links = editor of the links with Discord.
async function saveTagInBackground(original, fields, body, links) {
  upsertTag({ ...original, ...fields }); // show it everywhere right away (lists, clips)
  try {
    const saved = await api(`/api/tag?t=${encodeURIComponent(original.id)}`, { method: "PUT", body });
    // Saving the tag doesn't return links: keep the original ones for now, they're loaded again below.
    saved.links = original.links || [];
    upsertTag(saved);
  } catch (err) {
    if (err.status === 401) return;
    if (err.status === 404) { toast(tx("tags.goneMeanwhile"), "error"); loadTags(true); return; }
    upsertTag(original);
    const msg = err.status === 409 ? tx("tagdlg.err.exists") : tx("tagdlg.err.save", { msg: err.message });
    toast(msg, "error");
    return;
  }

  // Links with Discord only after the tag is saved. When they fail, the tag stays saved.
  let reload = fields.category !== original.category; // the backend could have deleted links
  try {
    if (await links.apply(original.id)) reload = true;
  } catch (err) {
    if (err.status === 401) return;
    toast(tx("taglink.err", { msg: err.message }), "error");
    reload = true;
  }
  if (reload) loadTags(true);
}

tagDialog.querySelectorAll("[data-close]").forEach((b) => b.addEventListener("click", () => { if (!tagDlg?.busy) tagDialog.close(); }));

// Deleting a tag right from the edit dialog (the confirm says how many clips it affects).
$("tag-form-delete").addEventListener("click", async () => {
  const st = tagDlg;
  if (!st?.tag || st.busy) return;
  const deleted = await deleteTagFlow(st.tag);
  if (deleted && tagDlg === st) {
    st.result = null;
    tagDialog.close();
  }
});

// Ctrl/⌘ + Enter = save the tag (also from the search in Discord links)
tagDialog.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
    e.preventDefault();
    if (!tagDlg?.busy) $("tag-form").requestSubmit();
  }
});
tagDialog.addEventListener("cancel", (e) => { e.preventDefault(); if (!tagDlg?.busy) tagDialog.close(); });
closeOnBackdrop(tagDialog, () => { if (!tagDlg?.busy) tagDialog.close(); });
tagDialog.addEventListener("close", () => {
  const st = tagDlg;
  tagDlg = null;
  if (!st) return;
  if (st.returnFocus?.isConnected) st.returnFocus.focus();
  st.resolve(st.result);
});

async function deleteTagFlow(tag) {
  const n = clipCounts.tags ? (tagCounts().get(tag.id) || 0) : null;
  let body;
  if (n == null) body = tx("tagdel.bodyUnknown", { tag: tl(tag) });
  else if (n === 0) body = tx("tagdel.bodyNone", { tag: tl(tag) });
  else body = tx("tagdel.body", { tag: tl(tag), n });

  const ok = await confirmAction({
    title: tx("tagdel.title"),
    body,
    confirmLabel: tx("tagdel.confirm"),
    action: async () => {
      try {
        await api(`/api/tag?t=${encodeURIComponent(tag.id)}`, { method: "DELETE" });
      } catch (err) {
        if (err.status !== 404) throw err; // doesn't exist anymore -> treat it as deleted
      }
    },
  });
  if (!ok) return false;
  tagStore.all = (tagStore.all || []).filter((t) => t.id !== tag.id);
  forEachClip((c) => {
    if (!c.tags?.some((t) => t.id === tag.id)) return false;
    c.tags = c.tags.filter((t) => t.id !== tag.id);
    return true;
  });
  notifyTags();
  toast(tx("tagdel.done", { tag: tl(tag) }));
  if (state.route?.page === "tag" && state.route.id === tag.id) location.hash = "#tags";
  return true;
}
