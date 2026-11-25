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

function openMigrateDialog(source) {
  if (isShown(migrateDialog)) return;
  const st = {
    source, target: null, preview: null, busy: false,
    returnFocus: document.activeElement,
    previewRequest: 0, // ochrana proti pozdní odpovědi pro dříve vybraný tag
  };
  migrateDlg = st;

  const sourceChip = el("span", { class: "tag", text: tl(source) });
  tagChipColors(sourceChip, source);

  const targetBox = el("div", { class: "migrate-target" });
  const previewBox = el("p", { class: "migrate-preview", role: "status" });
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

  // ---- Náhled počtů ----
  async function loadPreview() {
    const request = ++st.previewRequest;
    st.preview = null;
    previewBox.replaceChildren(el("span", { class: "spinner", "aria-hidden": "true" }), tx("migrate.counting"));
    update();
    try {
      const data = await api(`/api/tag/migrate?from=${encodeURIComponent(source.id)}&to=${encodeURIComponent(st.target.id)}`);
      if (request !== st.previewRequest) return;
      st.preview = data;
      const hasLinks = (source.links || []).length > 0;
      previewBox.replaceChildren(
        tx("migrate.preview", {
          from: tl(source), to: tl(st.target),
          clips: klipy(data.source_clips), after: klipy(data.target_clips_after),
        }),
        hasLinks ? el("span", { class: "hint", text: ` ${tx("migrate.links")}` }) : null,
      );
    } catch (err) {
      if (request !== st.previewRequest || err.status === 401) return;
      previewBox.replaceChildren();
      st.setError(err.status === 404 ? tx("tags.goneMeanwhile") : err.message);
      if (err.status === 404) loadTags(true);
    }
    update();
  }

  // ---- Výběr cílového tagu ----
  function renderTarget() {
    if (st.target) {
      const chip = el("span", { class: "tag", text: tl(st.target) });
      tagChipColors(chip, st.target);
      targetBox.replaceChildren(el("div", { class: "migrate-picked" }, [
        chip,
        el("button", {
          type: "button", class: "btn btn-ghost btn-sm", text: tx("migrate.change"),
          onclick: () => { st.target = null; st.preview = null; st.previewRequest++; previewBox.replaceChildren(); renderTarget(); update(); },
        }),
      ]));
      return;
    }

    const input = el("input", {
      class: "input", type: "search", autocomplete: "off", id: "migrate-search",
      placeholder: tx("migrate.searchPh"),
    });
    const results = el("div", { class: "migrate-options" });
    const others = sortTags((tagStore.all || []).filter((t) => t.id !== source.id));
    const fill = () => {
      const q = fold(input.value.trim());
      const found = others.filter((t) => !q || fold(t.label).includes(q));
      if (!found.length) { results.replaceChildren(el("p", { class: "hint", text: tx("migrate.noMatch") })); return; }
      results.replaceChildren(...found.map((t) => {
        const chip = el("button", { type: "button", class: "tag tag-option", text: tl(t), title: tagTip(t) });
        tagChipColors(chip, t);
        chip.addEventListener("click", () => {
          st.target = t;
          st.setError("");
          renderTarget();
          loadPreview();
          submit.focus();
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
    targetBox.replaceChildren(input, results);
    requestAnimationFrame(() => input.focus());
  }

  $("migrate-form-body").replaceChildren(
    el("div", { class: "migrate-from" }, [el("span", { class: "label", text: tx("migrate.from") }), sourceChip]),
    el("div", { class: "field" }, [el("label", { for: "migrate-search", class: "label", text: tx("migrate.to") }), targetBox]),
    previewBox,
    el("label", { class: "check-row" }, [deleteInput, el("span", { text: tx("migrate.delete", { tag: tl(source) }) })]),
    error,
  );
  renderTarget();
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
