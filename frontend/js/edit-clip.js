// Clipshare SPA – edit-clip.js
// Úprava a mazání klipu: údaje, tagy, náhled, ořez, zrušení sdílených odkazů.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ========================================================================
// Úprava a mazání klipu
// ========================================================================
const editDialog = $("edit");
const editTags = createTagPicker($("edit-tags"), "edit-tags", { collapsible: true, flat: true });
const ed = { clip: null, initial: null, thumb: null, previewUrl: null, busy: false, returnFocus: null };

function editSnapshot() {
  return {
    title: $("edit-title-input").value.trim(),
    description: $("edit-desc").value.trim(),
    isPublic: editDialog.querySelector('input[name="edit-visibility"]:checked')?.value !== "private",
    tagIds: editTags.getSelectedIds().join(","),
    clipped: $("edit-clipped").value,
  };
}

function editDirty() {
  if (!ed.initial) return false;
  const s = editSnapshot();
  return s.title !== ed.initial.title || s.description !== ed.initial.description
    || s.isPublic !== ed.initial.isPublic || s.tagIds !== ed.initial.tagIds || !!ed.thumb || trimChanged() || s.clipped !== ed.initial.clipped;
}

function renderEditThumb() {
  if (ed.previewUrl) { URL.revokeObjectURL(ed.previewUrl); ed.previewUrl = null; }
  const clip = ed.clip;
  const known = clip.thumbnail_url !== undefined;
  const custom = known ? hasCustomThumb(clip) : null;
  let src = null;
  let note;
  if (ed.thumb?.type === "replace") {
    ed.previewUrl = blobUrl(ed.thumb.file);
    src = ed.previewUrl;
    note = `Nový obrázek: ${ed.thumb.file.name}`;
  } else if (ed.thumb?.type === "remove") {
    note = "Náhled se odebere a zobrazí se výchozí obrázek.";
  } else {
    src = clip.thumbnail_url || null;
    note = custom === false ? "Klip nemá vlastní náhled." : "Současný náhled.";
  }
  const box = $("edit-thumb-preview");
  if (src) {
    const gif = isGifUrl(src);
    const img = el("img", gif ? { alt: "" } : { src, alt: "" });
    img.addEventListener("error", () => img.replaceWith(icon("video")), { once: true });
    box.replaceChildren(img);
    if (gif) setupGifThumb(img, src, box); // animace jen při najetí myší
  } else {
    box.replaceChildren(icon("video"));
  }
  $("edit-thumb-note").textContent = note;
  $("edit-thumb-remove").hidden = !!ed.thumb || custom === false;
  $("edit-thumb-undo").hidden = !ed.thumb;
}

function setEditBusy(busy) {
  ed.busy = busy;
  const save = $("edit-save");
  save.disabled = busy;
  save.replaceChildren(...(busy ? [el("span", { class: "spinner", "aria-hidden": "true" }), "Ukládám…"] : ["Uložit změny"]));
  for (const id of ["edit-cancel", "edit-close", "edit-delete"]) $(id).disabled = busy;
}

function toLocalInput(value) {
  const d = value ? new Date(value) : null;
  if (!d || isNaN(d)) return "";
  const p2 = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())}T${p2(d.getHours())}:${p2(d.getMinutes())}:${p2(d.getSeconds())}`;
}

function openEditClip(clip, returnFocus = null, opts = {}) {
  if (isShown(editDialog) || !clip) return;
  ed.clip = clip;
  ed.thumb = null;
  ed.returnFocus = returnFocus || document.activeElement;
  $("edit-title-input").value = clip.title || "";
  $("edit-desc").value = clip.description || "";
  $("edit-clipped").value = toLocalInput(clip.clipped_at);
  const vis = clip.can_be_public === false ? "private" : "public";
  editDialog.querySelector(`input[name="edit-visibility"][value="${vis}"]`).checked = true;
  syncVisHint(editDialog);
  editTags.reset();
  editTags.setSelected(clip.tags || []);
  renderPlayerMeta(clip, $("edit-meta"));
  $("edit-title-error").hidden = true;
  $("edit-title-input").removeAttribute("aria-invalid");
  $("edit-thumb-error").hidden = true;
  $("edit-error").hidden = true;
  closeFramePicker();
  $("edit-advanced").open = false;
  const owner = isOwner(clip);
  $("edit-delete").hidden = !owner;
  $("edit-delete-note").hidden = owner;
  $("edit-revoke").hidden = !owner;
  $("edit-revoke-note").hidden = owner;
  $("edit-revoke-done").hidden = true;
  setEditBusy(false);
  renderEditThumb();
  ed.initial = editSnapshot();
  loadTags(true);
  editDialog.showModal();
  $("edit-title-input").focus();
  openTrim();
}

async function requestCloseEdit() {
  if (ed.busy || !isShown(editDialog)) return;
  if (editDirty()) {
    const choice = await askChoice({
      title: "Uložit změny?",
      body: "Klip má neuložené úpravy.",
      yesLabel: "Ano, uložit", noLabel: "Ne, zahodit", cancelLabel: "Zpět k úpravám",
    });
    if (choice === "cancel") return;
    if (choice === "yes") { $("edit-form").requestSubmit(); return; }
  }
  ed.initial = null;
  editDialog.close();
}

// Ctrl/⌘ + Enter = uložit
editDialog.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); $("edit-form").requestSubmit(); }
});

editDialog.addEventListener("cancel", (e) => { e.preventDefault(); requestCloseEdit(); });
closeOnBackdrop(editDialog, requestCloseEdit);
editDialog.addEventListener("close", () => {
  resetTrim();
  closeFramePicker();
  if (ed.previewUrl) { URL.revokeObjectURL(ed.previewUrl); ed.previewUrl = null; }
  ed.initial = null;
  ed.thumb = null;
  const back = ed.returnFocus;
  ed.returnFocus = null;
  if (back?.isConnected) back.focus();
});
$("edit-close").addEventListener("click", requestCloseEdit);
$("edit-cancel").addEventListener("click", requestCloseEdit);
$("edit-title-input").addEventListener("input", () => {
  if ($("edit-title-input").value.trim()) {
    $("edit-title-error").hidden = true;
    $("edit-title-input").removeAttribute("aria-invalid");
  }
});

$("edit-thumb-file").addEventListener("change", (e) => {
  const f = e.target.files?.[0];
  e.target.value = "";
  const errBox = $("edit-thumb-error");
  errBox.hidden = true;
  if (!f) return;
  if (!THUMB_TYPES.includes(f.type)) {
    errBox.replaceChildren(icon("alert", "icon-sm"), "Náhled musí být JPG, PNG, WebP nebo GIF.");
    errBox.hidden = false;
    return;
  }
  if (f.size > THUMB_MAX_BYTES) {
    errBox.replaceChildren(icon("alert", "icon-sm"), `Obrázek má ${formatBytes(f.size)}, limit je 1 MB.`);
    errBox.hidden = false;
    return;
  }
  ed.thumb = { type: "replace", file: f };
  renderEditThumb();
});
// ---- Náhled ze snímku videa (posuvník) ----
const frame = { video: null, src: null, seq: 0, busy: false };
const frameCanvas = $("edit-frame-canvas");
const frameRange = $("edit-frame-range");

function setFrameStatus(text, isError = false) {
  const st = $("edit-frame-status");
  st.hidden = !text;
  st.replaceChildren(...(text ? [isError ? icon("alert", "icon-sm") : el("span", { class: "spinner", "aria-hidden": "true" }), text] : []));
  st.classList.toggle("is-error", isError);
}

function closeFramePicker() {
  frame.seq++;
  frame.src = null;
  if (frame.video) { frame.video.removeAttribute("src"); frame.video.load(); frame.video = null; }
  $("edit-frame").hidden = true;
  $("edit-thumb-frame").hidden = false;
}

function drawFrame() {
  const v = frame.video;
  if (!v || !v.videoWidth) return;
  frameCanvas.width = Math.min(1280, v.videoWidth);
  frameCanvas.height = Math.round(frameCanvas.width * v.videoHeight / v.videoWidth);
  const ctx = frameCanvas.getContext("2d");
  ctx.drawImage(v, 0, 0, frameCanvas.width, frameCanvas.height);
  try {
    ctx.getImageData(0, 0, 1, 1); // ověří, že plátno není „tainted“ (CORS)
    if (frame.busy) return;
    $("edit-frame-use").disabled = false;
    $("edit-frame-gif").disabled = false;
    setFrameStatus(null);
  } catch {
    $("edit-frame-use").disabled = true;
    $("edit-frame-gif").disabled = true;
    setFrameStatus("Snímek nejde uložit: úložiště nepovoluje čtení videa z prohlížeče (CORS GET na R2). Nahraj obrázek ručně.", true);
  }
}

function seekFrame() {
  if (!frame.video) return;
  frame.video.currentTime = Number(frameRange.value);
  $("edit-frame-time").textContent = formatTime(Number(frameRange.value));
}

async function openFramePicker() {
  const clip = ed.clip;
  if (!clip) return;
  const seq = ++frame.seq;
  $("edit-frame").hidden = false;
  $("edit-thumb-frame").hidden = true;
  $("edit-frame-use").disabled = true;
  $("edit-frame-gif").disabled = true;
  setFrameStatus("Načítám video…");
  const start = editTrim.video.currentTime || 0;
  try {
    const data = await api(`/api/clip/stream?c=${encodeURIComponent(clip.public_id)}`);
    if (seq !== frame.seq) return;
    const v = document.createElement("video");
    v.crossOrigin = "anonymous"; // nutné, aby šel snímek uložit z plátna
    v.muted = true;
    v.playsInline = true;
    v.preload = "auto";
    frame.video = v;
    v.addEventListener("loadedmetadata", () => {
      if (seq !== frame.seq) return;
      frameRange.max = String(v.duration || 0);
      frameRange.value = String(Math.min(start, v.duration || 0));
      seekFrame();
    });
    v.addEventListener("seeked", () => { if (seq === frame.seq) drawFrame(); });
    v.addEventListener("error", () => {
      if (seq === frame.seq) setFrameStatus("Video pro výběr snímku se nepodařilo načíst. Úložiště možná nepovoluje čtení z prohlížeče (CORS GET na R2).", true);
    });
    frame.src = data.stream_url;
    v.src = data.stream_url;
    frameRange.focus();
  } catch (err) {
    if (seq !== frame.seq || err.status === 401) return;
    setFrameStatus(`Video se nepodařilo načíst. ${err.message}`, true);
  }
}

async function useFrame() {
  let blob = null;
  for (const maxW of [1280, 960, 640]) {
    const c = document.createElement("canvas");
    const scale = Math.min(1, maxW / frameCanvas.width);
    c.width = Math.round(frameCanvas.width * scale);
    c.height = Math.round(frameCanvas.height * scale);
    c.getContext("2d").drawImage(frameCanvas, 0, 0, c.width, c.height);
    blob = await new Promise((r) => c.toBlob(r, "image/jpeg", 0.85));
    if (blob && blob.size <= THUMB_MAX_BYTES) break;
  }
  if (!blob || blob.size > THUMB_MAX_BYTES) { setFrameStatus("Snímek je příliš velký.", true); return; }
  ed.thumb = { type: "replace", file: new File([blob], `snimek-${formatTime(Number(frameRange.value)).replace(/[:,]/g, "-")}.jpg`, { type: "image/jpeg" }) };
  closeFramePicker();
  renderEditThumb();
  $("edit-thumb-undo").focus();
}

// Animovaný náhled: 5 s od zvoleného místa (gif.js) – stejné video, vlastní <video> pro seekování.
async function useGif() {
  if (!frame.src || frame.busy) return;
  const seq = frame.seq;
  const start = Number(frameRange.value) || 0;
  frame.busy = true;
  for (const id of ["edit-frame-gif", "edit-frame-use"]) $(id).disabled = true;
  frameRange.disabled = true;
  setFrameStatus("Vytvářím animovaný náhled…");
  try {
    const blob = await makeVideoGif(frame.src, {
      start,
      onProgress: (p) => { if (seq === frame.seq) setFrameStatus(`Vytvářím animovaný náhled… ${Math.round(p * 100)} %`); },
    });
    if (seq !== frame.seq) return;
    if (!blob) { setFrameStatus("Animovaný náhled se nevešel do 500 kB ani v nejmenší velikosti. Zkus jiné, klidnější místo.", true); return; }
    const name = `animace-${formatTime(start).replace(/[:,]/g, "-")}.gif`;
    ed.thumb = { type: "replace", file: new File([blob], name, { type: "image/gif" }) };
    closeFramePicker();
    renderEditThumb();
    $("edit-thumb-undo").focus();
  } catch (err) {
    if (seq !== frame.seq) return;
    setFrameStatus(err?.name === "SecurityError"
      ? "Animovaný náhled nejde vytvořit: úložiště nepovoluje čtení videa z prohlížeče (CORS GET na R2)."
      : `Animovaný náhled se nepodařilo vytvořit. ${err?.message || ""}`.trim(), true);
  } finally {
    frame.busy = false;
    frameRange.disabled = false;
    if (seq === frame.seq && frame.video) for (const id of ["edit-frame-gif", "edit-frame-use"]) $(id).disabled = false;
  }
}

$("edit-thumb-frame").addEventListener("click", openFramePicker);
$("edit-frame-gif").addEventListener("click", useGif);
frameRange.addEventListener("input", seekFrame);
$("edit-frame-cancel").addEventListener("click", () => { closeFramePicker(); $("edit-thumb-frame").focus(); });
$("edit-frame-use").addEventListener("click", useFrame);

$("edit-thumb-remove").addEventListener("click", () => { ed.thumb = { type: "remove" }; renderEditThumb(); $("edit-thumb-undo").focus(); });
$("edit-thumb-undo").addEventListener("click", () => { ed.thumb = null; renderEditThumb(); });

$("edit-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (ed.busy || !ed.clip || !ed.initial) return;
  const s = editSnapshot();
  if (!s.title) {
    $("edit-title-error").hidden = false;
    $("edit-title-input").setAttribute("aria-invalid", "true");
    $("edit-title-input").focus();
    return;
  }
  const tErr = trimError();
  if (tErr) {
    editTrim.focus();
    return;
  }
  $("edit-error").hidden = true;
  const clip = ed.clip;
  const id = clip.public_id;
  const patch = {};
  const withTrim = trimChanged();
  let didSave = false;
  setEditBusy(true);
  try {
    const clippedChanged = !!s.clipped && s.clipped !== ed.initial.clipped && !isNaN(new Date(s.clipped));
    if (withTrim || clippedChanged || s.title !== ed.initial.title || s.description !== ed.initial.description || s.isPublic !== ed.initial.isPublic) {
      const body = { public_id: id, title: s.title, description: s.description || null, can_be_public: s.isPublic };
      const tv = withTrim ? editTrim.values() : null;
      if (tv) { body.start_time = tv.start; body.end_time = tv.end; }
      if (clippedChanged) body.clipped_at = new Date(s.clipped).toISOString();
      await api("/api/clip/edit", { method: "POST", body: JSON.stringify(body) });
      didSave = true;
      if (tv) { editTrim.commit(); patch.start_time = tv.start; patch.end_time = tv.end; }
      if (clippedChanged) { patch.clipped_at = body.clipped_at; ed.initial.clipped = s.clipped; }
      Object.assign(patch, { title: s.title, description: s.description || null, can_be_public: s.isPublic });
      Object.assign(ed.initial, { title: s.title, description: s.description, isPublic: s.isPublic });
      // Klip bez vlastního náhledu: placeholder závisí na viditelnosti.
      if (clip.thumbnail_url && !hasCustomThumb(clip)) patch.thumbnail_url = s.isPublic ? "default-thumbnail.jpg" : "private-placeholder.jpg";
    }
    if (s.tagIds !== ed.initial.tagIds) {
      await api("/api/clip/tags", { method: "POST", body: JSON.stringify({ public_id: id, tag_ids: editTags.getSelectedIds() }) });
      patch.tags = editTags.getSelectedTags();
      ed.initial.tagIds = s.tagIds;
    }
    if (ed.thumb?.type === "replace") {
      const f = ed.thumb.file;
      try {
        await uploadThumbnail(id, f, f.name);
      } catch (err) {
        if (f.type === "image/gif" && isGifRejected(err)) throw new ApiError("Server zatím nepřijímá animované náhledy (GIF). Použij statický snímek.", 400);
        throw err;
      }
      patch.thumbnail_url = blobUrl(f); // presigned URL neznáme, ukážeme lokální kopii
      ed.thumb = null;
    } else if (ed.thumb?.type === "remove") {
      await api(`/api/clip/thumbnail?c=${encodeURIComponent(id)}`, { method: "DELETE" });
      patch.thumbnail_url = (patch.can_be_public ?? clip.can_be_public) === false ? "private-placeholder.jpg" : "default-thumbnail.jpg";
      ed.thumb = null;
    }
    const changed = Object.keys(patch).length > 0;
    Object.assign(clip, patch);
    if (changed) applyClipUpdate(id, patch);
    setEditBusy(false);
    ed.initial = null;
    editDialog.close();
    toast(changed || didSave ? "Změny uloženy" : "Nic se nezměnilo");
  } catch (err) {
    if (Object.keys(patch).length) { Object.assign(clip, patch); applyClipUpdate(id, patch); }
    setEditBusy(false);
    if (err.status === 401) return;
    const partial = Object.keys(patch).length ? " Část změn se už uložila, zkus uložit znovu." : "";
    $("edit-error-text").textContent = err.status === 404
      ? "Klip neexistuje nebo byl smazán."
      : `Změny se nepodařilo uložit. ${err.message}${partial}`;
    $("edit-error").hidden = false;
    renderEditThumb();
  }
});

$("edit-delete").addEventListener("click", async () => {
  if (ed.busy || !ed.clip) return;
  const ok = await deleteClipFlow(ed.clip);
  if (ok && editDialog.open) { ed.initial = null; editDialog.close(); }
});

// ---- Zrušení sdílených odkazů (DELETE /api/clip/share?c=, jen majitel) ----
$("edit-revoke").addEventListener("click", async () => {
  const clip = ed.clip;
  if (!clip || ed.busy) return;
  let result = null;
  const ok = await confirmAction({
    title: "Zrušit sdílené odkazy?",
    body: "Všechny dřív rozeslané odkazy na tento klip přestanou fungovat. Tohle nejde vrátit, ale kdykoliv můžeš vytvořit nový odkaz.",
    confirmLabel: "Zrušit odkazy",
    action: async () => {
      try {
        result = await api(`/api/clip/share?c=${encodeURIComponent(clip.public_id)}`, { method: "DELETE" });
      } catch (err) {
        if (err.status === 403) throw Object.assign(new Error("Zrušit odkazy může jen majitel klipu."), { status: 403 });
        if (err.status === 404) throw Object.assign(new Error("Klip neexistuje nebo byl smazán."), { status: 404 });
        throw err;
      }
    },
  });
  if (!ok) return;
  // zapomenout uložený odkaz u všech kopií klipu
  clip._shareUrl = null;
  for (const arr of [state.clips, clipIndex.clips]) for (const c of arr || []) if (c.public_id === clip.public_id) c._shareUrl = null;
  $("edit-revoke-done-text").textContent = result?.revoked
    ? "Sdílené odkazy jsou zrušené."
    : "Klip žádný sdílený odkaz neměl.";
  $("edit-revoke-done").hidden = false;
  $("edit-revoke-copy").focus();
});
$("edit-revoke-copy").addEventListener("click", (e) => { if (ed.clip) copyShareLink(ed.clip, e.currentTarget); });

async function deleteClipFlow(clip) {
  const title = clip.title?.trim() || clip.filename || "Bez názvu";
  const ok = await confirmAction({
    title: "Smazat klip?",
    body: `Klip „${title}“ se smaže i s videem a náhledem. Sdílené odkazy přestanou fungovat. Tohle nejde vrátit.`,
    confirmLabel: "Smazat klip",
    action: async () => {
      try {
        await api(`/api/clip/delete?c=${encodeURIComponent(clip.public_id)}`, { method: "DELETE" });
      } catch (err) {
        if (err.status === 404) return; // už je pryč
        const msg = {
          403: "Tento klip může smazat jen jeho majitel.",
          409: "Klip se mezitím změnil. Obnov stránku a zkus to znovu.",
          502: "Video se nepodařilo smazat z úložiště. Klip zůstal beze změny, zkus to znovu.",
        }[err.status];
        throw msg ? Object.assign(new Error(msg), { status: err.status }) : err;
      }
    },
  });
  if (!ok) return false;
  removeClipEverywhere(clip.public_id);
  toast(`Klip „${title}“ smazán`);
  return true;
}

// ---- Ořez v úpravě klipu (načte se hned s dialogem) ----
const editTrim = createClipPlayer($("edit-trim"), { editable: true });
const trimChanged = () => editTrim.changed();
const trimError = () => null; // táhla neplatnou hodnotu nedovolí

function resetTrim() {
  editTrim.clear();
}

async function openTrim() {
  const clip = ed.clip;
  if (!clip) return;
  editTrim.clear();
  editTrim.setStatus("Načítám video…");
  const seq = (openTrim.seq = (openTrim.seq || 0) + 1);
  try {
    const id = encodeURIComponent(clip.public_id);
    const [info, stream] = await Promise.all([api(`/api/clip/info?c=${id}`), api(`/api/clip/stream?c=${id}`)]);
    if (seq !== openTrim.seq || !editDialog.open || ed.clip !== clip) return;
    editTrim.load({
      src: stream.stream_url,
      start: stream.start_time ?? info.start_time,
      end: stream.end_time ?? info.end_time,
      duration: Number(info.duration) || Number(stream.duration),
      poster: hasCustomThumb(clip) ? clip.thumbnail_url : null,
    });
  } catch (err) {
    if (seq !== openTrim.seq || err.status === 401) return;
    editTrim.setStatus(err.status === 404 ? "Klip neexistuje nebo byl smazán." : `Video se nepodařilo načíst. ${err.message}`, true);
  }
}
