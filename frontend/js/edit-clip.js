// Clipshare SPA: edit-clip.js
// Editing and deleting a clip: details, tags, thumbnail, trim, cancelling share links.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Editing and deleting a clip
// ========================================================================
const editDialog = $("edit");
const editTags = createTagPicker($("edit-tags"), "edit-tags", {
  collapsible: true, flat: true,
  barExtra: [$("edit-autotag")], belowBar: [$("edit-autotag-status")],
});

// Auto-tagging (js/autotag.js): the clip is already in the DB, so author = clip owner
// (anyone can run it), end = clip date, start = end - length.
const editAutotag = setupAutotagButton({
  button: $("edit-autotag"),
  status: $("edit-autotag-status"),
  picker: editTags,
  getRequest() {
    const clip = ed.clip;
    if (!clip) return null;
    const owner = clip.owner_discord_uid ?? clip.owner?.discord_uid;
    const end = new Date(clip.clipped_at);
    const duration = Number(clip.duration);
    if (!owner || isNaN(end) || !(duration > 0)) return { error: tx("autotag.noClipData") };
    const start = new Date(end.getTime() - duration * 1000);
    return { discord_uid: String(owner), start: start.toISOString(), end: end.toISOString() };
  },
});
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
    note = tx("edit.thumb.new", { name: ed.thumb.file.name });
  } else if (ed.thumb?.type === "remove") {
    note = tx("edit.thumb.remove");
  } else {
    src = clip.thumbnail_url || null;
    note = custom === false ? tx("edit.thumb.none") : tx("edit.thumb.current");
  }
  const box = $("edit-thumb-preview");
  if (src) {
    const gif = isGifUrl(src);
    const img = el("img", gif ? { alt: "" } : { src, alt: "" });
    img.addEventListener("error", () => img.replaceWith(icon("video")), { once: true });
    box.replaceChildren(img);
    if (gif) setupGifThumb(img, src, box); // animate only on hover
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
  save.replaceChildren(...(busy ? [el("span", { class: "spinner", "aria-hidden": "true" }), tx("common.saving")] : [tx("edit.save")]));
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
  editAutotag.reset();
  renderPlayerMeta(clip, $("edit-meta"));
  $("edit-title-error").hidden = true;
  $("edit-title-input").removeAttribute("aria-invalid");
  $("edit-thumb-error").hidden = true;
  $("edit-error").hidden = true;
  closeFramePicker();
  $("edit-advanced").open = false;
  const owner = isOwner(clip);
  $("edit-delete").hidden = !canDeleteClip(clip);
  $("edit-delete-note").hidden = canDeleteClip(clip);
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
      title: tx("edit.unsaved.title"),
      body: tx("edit.unsaved.body"),
      yesLabel: tx("common.yesSave"), noLabel: tx("edit.unsaved.discard"), cancelLabel: tx("edit.unsaved.back"),
    });
    if (choice === "cancel") return;
    if (choice === "yes") { $("edit-form").requestSubmit(); return; }
  }
  ed.initial = null;
  editDialog.close();
}

// Ctrl/⌘ + Enter = save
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

$("edit-thumb-file").addEventListener("change", async (e) => {
  const f = e.target.files?.[0];
  e.target.value = "";
  const errBox = $("edit-thumb-error");
  errBox.hidden = true;
  if (!f) return;
  const clip = ed.clip;
  const { file, error } = await prepareThumbFile(f); // upload.js: type check, shrinking above 1 MB
  if (ed.clip !== clip) return; // the dialog was closed in the meantime or another clip was opened
  if (error) {
    errBox.replaceChildren(icon("alert", "icon-sm"), error);
    errBox.hidden = false;
    return;
  }
  ed.thumb = { type: "replace", file };
  renderEditThumb();
});
// ---- Thumbnail from a video frame (slider) ----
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
    ctx.getImageData(0, 0, 1, 1); // checks that the canvas isn't "tainted" (CORS)
    if (frame.busy) return;
    $("edit-frame-use").disabled = false;
    $("edit-frame-gif").disabled = false;
    setFrameStatus(null);
  } catch {
    $("edit-frame-use").disabled = true;
    $("edit-frame-gif").disabled = true;
    setFrameStatus(tx("frame.err.cors"), true);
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
  setFrameStatus(tx("player.loading"));
  const start = editTrim.video.currentTime || 0;
  try {
    const data = await api(`/api/clip/stream?c=${encodeURIComponent(clip.public_id)}`);
    if (seq !== frame.seq) return;
    const v = document.createElement("video");
    v.crossOrigin = "anonymous"; // needed so the frame can be saved from the canvas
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
      if (seq === frame.seq) setFrameStatus(tx("frame.err.load"), true);
    });
    frame.src = data.stream_url;
    v.src = data.stream_url;
    frameRange.focus();
  } catch (err) {
    if (seq !== frame.seq || err.status === 401) return;
    setFrameStatus(tx("player.loadFailed", { msg: err.message }), true);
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
  if (!blob || blob.size > THUMB_MAX_BYTES) { setFrameStatus(tx("frame.err.big"), true); return; }
  ed.thumb = { type: "replace", file: new File([blob], `${tx("edit.file.frame")}-${formatTime(Number(frameRange.value)).replace(/[:,]/g, "-")}.jpg`, { type: "image/jpeg" }) };
  closeFramePicker();
  renderEditThumb();
  $("edit-thumb-undo").focus();
}

// Animated thumbnail: 5 s from the selected spot (gif.js). Same video, its own <video> for seeking.
async function useGif() {
  if (!frame.src || frame.busy) return;
  const seq = frame.seq;
  const start = Number(frameRange.value) || 0;
  frame.busy = true;
  for (const id of ["edit-frame-gif", "edit-frame-use"]) $(id).disabled = true;
  frameRange.disabled = true;
  setFrameStatus(tx("frame.gif.making"));
  try {
    const blob = await makeVideoGif(frame.src, {
      start,
      onProgress: (p) => { if (seq === frame.seq) setFrameStatus(tx("frame.gif.makingPct", { n: Math.round(p * 100) })); },
    });
    if (seq !== frame.seq) return;
    if (!blob) { setFrameStatus(tx("frame.gif.tooBig"), true); return; }
    const name = `${tx("edit.file.anim")}-${formatTime(start).replace(/[:,]/g, "-")}.gif`;
    ed.thumb = { type: "replace", file: new File([blob], name, { type: "image/gif" }) };
    closeFramePicker();
    renderEditThumb();
    $("edit-thumb-undo").focus();
  } catch (err) {
    if (seq !== frame.seq) return;
    setFrameStatus(err?.name === "SecurityError"
      ? tx("frame.gif.cors")
      : `${tx("frame.gif.failed")} ${err?.message || ""}`.trim(), true);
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
      // Clip without its own thumbnail: the placeholder depends on the visibility.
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
        if (f.type === "image/gif" && isGifRejected(err)) throw new ApiError(tx("gif.rejected.edit"), 400);
        if (err.status === 401) throw err;
        throw new ApiError(thumbErrorMessage(err), err.status, err.data);
      }
      patch.thumbnail_url = blobUrl(f); // we don't know the presigned URL, show the local copy
      ed.thumb = null;
    } else if (ed.thumb?.type === "remove") {
      try {
        await api(`/api/clip/thumbnail?c=${encodeURIComponent(id)}`, { method: "DELETE" });
      } catch (err) {
        if (err.status === 401) throw err;
        throw new ApiError(thumbErrorMessage(err), err.status, err.data);
      }
      patch.thumbnail_url = (patch.can_be_public ?? clip.can_be_public) === false ? "private-placeholder.jpg" : "default-thumbnail.jpg";
      ed.thumb = null;
    }
    const changed = Object.keys(patch).length > 0;
    Object.assign(clip, patch);
    if (changed) applyClipUpdate(id, patch);
    if (patch.tags) clipTagsChanged();
    setEditBusy(false);
    ed.initial = null;
    editDialog.close();
    toast(changed || didSave ? tx("edit.saved") : tx("edit.noChange"));
  } catch (err) {
    if (Object.keys(patch).length) { Object.assign(clip, patch); applyClipUpdate(id, patch); }
    if (patch.tags) clipTagsChanged();
    setEditBusy(false);
    if (err.status === 401) return;
    const partial = Object.keys(patch).length ? ` ${tx("edit.partial")}` : "";
    $("edit-error-text").textContent = err.status === 404
      ? tx("clip.notFound")
      : `${tx("edit.saveFailed", { msg: err.message })}${partial}`;
    $("edit-error").hidden = false;
    renderEditThumb();
  }
});

$("edit-delete").addEventListener("click", async () => {
  if (ed.busy || !ed.clip) return;
  const ok = await deleteClipFlow(ed.clip);
  if (ok && editDialog.open) { ed.initial = null; editDialog.close(); }
});

// ---- Cancelling share links (DELETE /api/clip/share?c=, owner only) ----
$("edit-revoke").addEventListener("click", async () => {
  const clip = ed.clip;
  if (!clip || ed.busy) return;
  let result = null;
  const ok = await confirmAction({
    title: tx("revoke.title"),
    body: tx("revoke.body"),
    confirmLabel: tx("revoke.confirm"),
    action: async () => {
      try {
        result = await api(`/api/clip/share?c=${encodeURIComponent(clip.public_id)}`, { method: "DELETE" });
      } catch (err) {
        if (err.status === 403) throw Object.assign(new Error(tx("revoke.ownerOnly")), { status: 403 });
        if (err.status === 404) throw Object.assign(new Error(tx("clip.notFound")), { status: 404 });
        throw err;
      }
    },
  });
  if (!ok) return;
  // forget the saved link in all copies of the clip
  clip._shareUrl = null;
  for (const arr of clipLists()) for (const c of arr || []) if (c.public_id === clip.public_id) c._shareUrl = null;
  $("edit-revoke-done-text").textContent = result?.revoked
    ? tx("revoke.done")
    : tx("revoke.none");
  $("edit-revoke-done").hidden = false;
  $("edit-revoke-copy").focus();
});
$("edit-revoke-copy").addEventListener("click", (e) => { if (ed.clip) copyShareLink(ed.clip, e.currentTarget); });

async function deleteClipFlow(clip) {
  const title = clip.title?.trim() || clip.filename || tx("clip.untitled");
  // Clip in a multi-POV: warn and remove it from the moment before deleting (multipov.js).
  const moment = await mpMomentOfClip(clip);
  const others = moment ? moment.clips.length - 1 : 0;
  const warn = !moment ? "" : others >= 2 ? tx("mp.delWarn", { n: others }) : tx("mp.delWarnDissolve");
  const ok = await confirmAction({
    title: tx("clipdel.title"),
    body: warn ? `${tx("clipdel.body", { title })} ${warn}` : tx("clipdel.body", { title }),
    confirmLabel: tx("clip.delete"),
    action: async () => {
      if (moment) await mpUnlinkClip(moment, clip.public_id);
      try {
        await api(`/api/clip/delete?c=${encodeURIComponent(clip.public_id)}`, { method: "DELETE" });
      } catch (err) {
        if (err.status === 404) return; // already gone
        if (err.data?.error === "clip_in_moment") throw Object.assign(new Error(tx("mp.delInMoment")), { status: 409 });
        const msg = {
          403: tx("clipdel.err.403"),
          409: tx("clipdel.err.409"),
          502: tx("clipdel.err.502"),
        }[err.status];
        throw msg ? Object.assign(new Error(msg), { status: err.status }) : err;
      }
    },
  });
  if (!ok) return false;
  removeClipEverywhere(clip.public_id);
  toast(tx("clipdel.done", { title }));
  return true;
}

// ---- Trim in clip editing (loads right with the dialog) ----
const editTrim = createClipPlayer($("edit-trim"), { editable: true });
const trimChanged = () => editTrim.changed();
const trimError = () => null; // the handles don't allow an invalid value

function resetTrim() {
  editTrim.clear();
}

async function openTrim() {
  const clip = ed.clip;
  if (!clip) return;
  editTrim.clear();
  editTrim.setStatus(tx("player.loading"));
  $("edit-size-row").hidden = true;
  const seq = (openTrim.seq = (openTrim.seq || 0) + 1);
  try {
    const id = encodeURIComponent(clip.public_id);
    const [info, stream] = await Promise.all([api(`/api/clip/info?c=${id}`), api(`/api/clip/stream?c=${id}`)]);
    if (seq !== openTrim.seq || !editDialog.open || ed.clip !== clip) return;
    // Video size in Advanced (an older backend doesn't send it -> the row isn't shown).
    $("edit-size-row").hidden = info.size_bytes === undefined;
    $("edit-size").textContent = info.size_bytes ? formatBytes(info.size_bytes) : tx("edit.sizeUnknown");
    editTrim.load({
      src: stream.stream_url,
      start: stream.start_time ?? info.start_time,
      end: stream.end_time ?? info.end_time,
      duration: Number(info.duration) || Number(stream.duration),
      poster: hasCustomThumb(clip) ? clip.thumbnail_url : null,
    });
  } catch (err) {
    if (seq !== openTrim.seq || err.status === 401) return;
    editTrim.setStatus(err.status === 404 ? tx("clip.notFound") : tx("player.loadFailed", { msg: err.message }), true);
  }
}
