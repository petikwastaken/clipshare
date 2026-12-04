// Clipshare SPA – tag-migrate.js
// Přesun klipů z jednoho tagu do druhého (např. „csgo“ → „cs2“).
//   1. uživatel vybere cílový tag,
//   2. náhled z backendu: kolik klipů má zdrojový tag a kolik jich bude mít cílový,
//   3. POST /api/tag/migrate (klipy + pasující propojení s Discordem),
//   4. zaškrtnuté „Po přesunu tag smazat“ → DELETE /api/tag.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

const migrateDialog = $("migrate-dialog");
let migrateDlg = null;

// Velký štítek tagu na obou stranách šipky.
function migrateChip(tag) {
  const chip = el("span", { class: "tag migrate-chip", text: tl(tag), title: tl(tag) });
  tagChipColors(chip, tag);
  return chip;
}

function openMigrateDialog(source) {
  if (isShown(migrateDialog)) return;
  const st = {
    source, target: null, preview: null, busy: false,
    returnFocus: document.activeElement,
    previewRequest: 0, // ochrana proti pozdní odpovědi pro dříve vybraný tag
  };
  migrateDlg = st;

  // Rozložení:   [ Z tagu ]   →   [ Do tagu ]
  //               2 klipy          6 → 8 klipů
  const sourceCount = el("span", { class: "migrate-count" });
  const targetSlot = el("div", { class: "migrate-slot" });
  const targetCount = el("span", { class: "migrate-count" });
  const targetSide = el("div", { class: "migrate-side migrate-drop" }, [
    el("span", { class: "label", id: "migrate-to-label", text: tx("migrate.to") }),
    targetSlot,
    targetCount,
  ]);
  const flow = el("div", { class: "migrate-flow" }, [
    el("div", { class: "migrate-side" }, [
      el("span", { class: "label", text: tx("migrate.from") }),
      el("div", { class: "migrate-slot" }, migrateChip(source)),
      sourceCount,
    ]),
    el("span", { class: "migrate-arrow", "aria-hidden": "true" }, icon("arrow-right")),
    targetSide,
  ]);

  // Drag & drop: tag ze seznamu jde přetáhnout na místo „Do tagu“.
  // Klik (a Enter ve vyhledávání) funguje dál.
  targetSide.addEventListener("dragover", (e) => {
    if (st.busy || !e.dataTransfer.types.includes("application/x-clipshare-tag")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
    targetSide.classList.add("is-over");
  });
  targetSide.addEventListener("dragleave", (e) => {
    if (!targetSide.contains(e.relatedTarget)) targetSide.classList.remove("is-over");
  });
  targetSide.addEventListener("drop", (e) => {
    targetSide.classList.remove("is-over");
    const id = Number(e.dataTransfer.getData("application/x-clipshare-tag"));
    const tag = (tagStore.all || []).find((t) => t.id === id && t.id !== source.id);
    if (!tag || st.busy) return;
    e.preventDefault();
    pickTarget(tag);
  });
  const picker = el("div", { class: "migrate-picker" });
  const linksNote = (source.links || []).length
    ? el("p", { class: "hint migrate-note", text: tx("migrate.links") })
    : null;
  const error = el("p", { class: "field-error", role: "alert", hidden: true });
  const deleteInput = el("input", { type: "checkbox", id: "migrate-delete" });
  const submit = $("migrate-submit");

  const update = () => {
    submit.disabled = st.busy || !st.target || !st.preview;
    submit.replaceChildren(...(st.busy
      ? [el("span", { class: "spinner", "aria-hidden": "true" }), tx("common.working")]
      : [tx("migrate.submit")]));
    migrateDialog.querySelectorAll("[data-close]").forEach((b) => { b.disabled = st.busy; });
  };
  st.update = update;
  st.deleteInput = deleteInput;
  st.setError = (msg) => {
    error.replaceChildren(icon("alert", "icon-sm"), msg);
    error.hidden = !msg;
  };

  // ---- Počty klipů ----
  // Před výběrem cíle bereme počet ze seznamu klipů (když je načtený),
  // po výběru přesná čísla z backendu.
  function renderCounts() {
    if (st.preview) {
      sourceCount.textContent = klipy(st.preview.source_clips);
      targetCount.textContent = `${st.preview.target_clips} → ${klipy(st.preview.target_clips_after)}`;
      return;
    }
    const known = clipCounts.tags ? tagCounts().get(source.id) || 0 : null;
    sourceCount.textContent = known == null ? "" : klipy(known);
    targetCount.replaceChildren(...(st.target ? [el("span", { class: "spinner", "aria-hidden": "true" })] : []));
  }

  async function loadPreview() {
    const request = ++st.previewRequest;
    st.preview = null;
    renderCounts();
    update();
    try {
      const data = await api(`/api/tag/migrate?from=${encodeURIComponent(source.id)}&to=${encodeURIComponent(st.target.id)}`);
      if (request !== st.previewRequest) return;
      st.preview = data;
    } catch (err) {
      if (request !== st.previewRequest || err.status === 401) return;
      st.setError(err.status === 404 ? tx("tags.goneMeanwhile") : err.message);
      if (err.status === 404) loadTags(true);
    }
    renderCounts();
    update();
  }

  // ---- Výběr cílového tagu ----
  function pickTarget(tag) {
    st.target = tag;
    st.setError("");
    renderTarget();
    loadPreview();
    submit.focus();
  }

  function renderTarget() {
    if (st.target) {
      targetSlot.replaceChildren(
        migrateChip(st.target),
        el("button", {
          type: "button", class: "btn btn-ghost btn-sm migrate-change", text: tx("migrate.change"),
          onclick: () => {
            st.target = null;
            st.preview = null;
            st.previewRequest++;
            renderTarget();
            renderCounts();
            update();
          },
        }),
      );
      picker.replaceChildren();
      picker.hidden = true;
      return;
    }

    targetSlot.replaceChildren(el("span", { class: "migrate-placeholder", text: tx("migrate.pick") }));
    const input = el("input", {
      class: "input", type: "search", autocomplete: "off", id: "migrate-search",
      placeholder: tx("migrate.searchPh"), "aria-labelledby": "migrate-to-label",
    });
    const results = el("div", { class: "migrate-options" });
    const others = sortTags((tagStore.all || []).filter((t) => t.id !== source.id));
    const fill = () => {
      const q = fold(input.value.trim());
      const found = others.filter((t) => !q || fold(t.label).includes(q));
      if (!found.length) { results.replaceChildren(el("p", { class: "hint", text: tx("migrate.noMatch") })); return; }
      results.replaceChildren(...found.map((t) => {
        const chip = el("button", { type: "button", class: "tag tag-option migrate-option", text: tl(t), title: tagTip(t), draggable: "true" });
        tagChipColors(chip, t);
        chip.addEventListener("click", () => pickTarget(t));
        chip.addEventListener("dragstart", (e) => {
          e.dataTransfer.setData("application/x-clipshare-tag", String(t.id));
          e.dataTransfer.setData("text/plain", tl(t)); // Firefox bez dat drag nespustí
          e.dataTransfer.effectAllowed = "copy";
          migrateDialog.classList.add("is-dragging");
        });
        chip.addEventListener("dragend", () => {
          migrateDialog.classList.remove("is-dragging");
          targetSide.classList.remove("is-over");
        });
        return chip;
      }));
    };
    input.addEventListener("input", fill);
    input.addEventListener("keydown", (e) => {
      if (e.key !== "Enter") return;
      e.preventDefault(); // Enter vybere první tag, neodešle formulář
      results.querySelector("button")?.click();
    });
    fill();
    picker.replaceChildren(el("div", { class: "tag-search" }, [icon("search", "icon-sm"), input]), results);
    picker.hidden = false;
    requestAnimationFrame(() => input.focus());
  }

  $("migrate-form-body").replaceChildren(...[
    flow,
    picker,
    linksNote,
    el("label", { class: "check-row" }, [deleteInput, el("span", { text: tx("migrate.delete", { tag: tl(source) }) })]),
    error,
  ].filter(Boolean));
  renderTarget();
  renderCounts();
  update();
  migrateDialog.showModal();
}

$("migrate-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  const st = migrateDlg;
  if (!st || st.busy || !st.target || !st.preview) return;
  const { source, target } = st;
  const deleteSource = st.deleteInput.checked;
  st.busy = true;
  st.setError("");
  st.update();

  // 1. Přesun klipů
  try {
    await api("/api/tag/migrate", { method: "POST", body: JSON.stringify({ from: source.id, to: target.id }) });
  } catch (err) {
    if (err.status === 401) return;
    st.busy = false;
    st.update();
    st.setError(err.status === 404 ? tx("tags.goneMeanwhile") : tx("migrate.err", { msg: err.message }));
    if (err.status === 404) loadTags(true);
    return;
  }

  // Klipy v načtených seznamech: zdrojový tag nahradit cílovým (bez zdvojení).
  forEachClip((c) => {
    if (!c.tags?.some((t) => t.id === source.id)) return false;
    c.tags = sortTags([...c.tags.filter((t) => t.id !== source.id && t.id !== target.id), target]);
    return true;
  });

  // 2. Smazání zdrojového tagu (jen když to uživatel zaškrtl)
  let deleted = false;
  if (deleteSource) {
    try {
      await api(`/api/tag?t=${encodeURIComponent(source.id)}`, { method: "DELETE" });
      deleted = true;
    } catch (err) {
      if (err.status === 401) return;
      if (err.status === 404) deleted = true; // už neexistuje
      else toast(tx("migrate.deleteErr", { tag: tl(source), msg: err.message }), "error");
    }
  }

  if (deleted) tagStore.all = (tagStore.all || []).filter((t) => t.id !== source.id);
  notifyTags();
  loadTags(true); // propojení s Discordem se přesunula na cílový tag

  toast(deleted
    ? tx("migrate.doneDeleted", { from: tl(source), to: tl(target) })
    : tx("migrate.done", { from: tl(source), to: tl(target) }));
  if (deleted && state.route?.page === "tag" && state.route.id === source.id) location.hash = `#tags/${target.id}`;

  st.busy = false;
  migrateDialog.close();
});

migrateDialog.querySelectorAll("[data-close]").forEach((b) => b.addEventListener("click", () => { if (!migrateDlg?.busy) migrateDialog.close(); }));
migrateDialog.addEventListener("cancel", (e) => { e.preventDefault(); if (!migrateDlg?.busy) migrateDialog.close(); });
closeOnBackdrop(migrateDialog, () => { if (!migrateDlg?.busy) migrateDialog.close(); });
migrateDialog.addEventListener("close", () => {
  const st = migrateDlg;
  migrateDlg = null;
  if (st?.returnFocus?.isConnected) st.returnFocus.focus();
});
