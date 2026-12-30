// Clipshare SPA: upload.js
// Upload: queue of more files, multipart to R2, form, uploading in the background.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Uploading clips: queue of more files
// ========================================================================
// After picking, the video starts uploading right away (silently) and the user fills in
// title -> tags -> the rest in the meantime. More files = vertical tabs on the left, each with its progress.
// Flow of one clip (API.md 8 + 12):
//   start -> (part-url -> PUT to R2) × N -> complete -> [after saving] edit -> tags -> thumbnail
const MIB = 1024 * 1024;
const PART_SIZE = 8 * MIB;          // S3/R2: min. 5 MiB except the last part
const MAX_PARTS = 10000;
const PART_RETRIES = 3;
const UPLOAD_CONCURRENCY = 3;       // parts of one video uploaded at the same time
const SPEED_WINDOW_MS = 2000;
const THUMB_MAX_BYTES = 1 * MIB;    // backend limit
const VIDEO_EXT = /\.(mp4|webm)$/i;
const THUMB_TYPES = ["image/jpeg", "image/png", "image/webp", "image/gif"];

const uploadDialog = $("upload");
const upTags = createTagPicker($("up-tags"), "up-tags", {
  onChange: () => { const i = activeItem(); if (i) { syncFormToItem(i); renderMoreHints(i); } renderUploadFooter(); },
  barExtra: [$("up-autotag")], belowBar: [$("up-autotag-status")],
});
const up = { items: [], activeId: null, minimized: false, returnFocus: null };
let upItemSeq = 0;

const activeItem = () => up.items.find((i) => i.id === up.activeId) || null;

// ---- Auto-tagging (js/autotag.js) -------------------------------------------
// The clip doesn't have to be uploaded yet: author = whoever is uploading, end = the file's
// modified date (when the clip was saved), start = end - video length.
const upAutotag = setupAutotagButton({
  button: $("up-autotag"),
  status: $("up-autotag-status"),
  picker: upTags,
  getRequest() {
    const item = activeItem();
    if (!item) return null;
    if (!item.duration) return { error: tx("autotag.waitDuration") };
    const { clipped_at: clippedAt } = clippedAtFromFile(item);
    if (!clippedAt) return { error: tx("autotag.noTime") };
    const end = new Date(clippedAt);
    const start = new Date(end.getTime() - item.duration * 1000);
    return { discord_uid: state.user.id, start: start.toISOString(), end: end.toISOString() };
  },
  onApplied() {
    const item = activeItem();
    if (item) { syncFormToItem(item); renderMoreHints(item); }
    renderUploadFooter();
  },
});
const uploadsRunning = () => up.items.some((i) => i.state === "queued" || i.state === "uploading" || i.state === "saving");
const needsDescription = (i) => !i.described && i.state !== "done";
const tagKey = (tags) => (tags || []).map((t) => t.id).sort((a, b) => a - b).join(",");

function formatBytes(bytes) {
  if (!isFinite(bytes)) return "";
  const units = ["B", "KB", "MB", "GB"];
  let i = 0;
  let n = bytes;
  while (n >= 1024 && i < units.length - 1) { n /= 1024; i++; }
  return `${n.toLocaleString(LOCALE, { maximumFractionDigits: i === 0 ? 0 : 1 })} ${units[i]}`;
}

function formatMbit(bytesPerSec) {
  const v = (bytesPerSec * 8) / 1e6;
  return `${v.toLocaleString(LOCALE, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} Mbit/s`;
}

function formatEta(sec) {
  if (!isFinite(sec) || sec <= 0) return "";
  const s = Math.ceil(sec);
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return s % 60 ? `${m} min ${s % 60} s` : `${m} min`;
  return `${Math.floor(m / 60)} h ${m % 60} min`;
}

const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const abortError = () => new DOMException("Aborted", "AbortError");

// ---- Video: length + frame for the thumbnail (locally in the browser) -------
function probeVideo(file) {
  return new Promise((resolve, reject) => {
    const url = URL.createObjectURL(file);
    const v = document.createElement("video");
    v.preload = "auto";
    v.muted = true;
    v.playsInline = true;
    let settled = false;
    const finish = (fn, value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      v.removeAttribute("src");
      v.load();
      URL.revokeObjectURL(url);
      fn(value);
    };
    const timer = setTimeout(() => finish(reject, new Error(tx("up.err.load"))), 20000);
    v.addEventListener("error", () => finish(reject, new Error(tx("up.err.codec"))), { once: true });
    v.addEventListener("loadedmetadata", async () => {
      let duration = v.duration;
      if (!isFinite(duration)) {
        // WebM often has no length in its header -> jumping to the end makes the browser compute it.
        duration = await new Promise((res) => {
          const t = setTimeout(() => res(NaN), 8000);
          v.addEventListener("durationchange", function onChange() {
            if (isFinite(v.duration)) { clearTimeout(t); v.removeEventListener("durationchange", onChange); res(v.duration); }
          });
          v.currentTime = 1e101;
        });
      }
      if (!(duration > 0)) return finish(reject, new Error(tx("up.err.duration")));
      let frame = null;
      try { frame = await captureFrame(v, Math.min(1, duration / 2)); } catch { frame = null; }
      finish(resolve, { duration, frame });
    }, { once: true });
    v.src = url;
  });
}

function captureFrame(v, time) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error("seek timeout")), 6000);
    v.addEventListener("seeked", async function onSeeked() {
      if (Math.abs(v.currentTime - time) > 0.5) return;
      v.removeEventListener("seeked", onSeeked);
      clearTimeout(timer);
      try {
        const w0 = v.videoWidth;
        const h0 = v.videoHeight;
        if (!w0 || !h0) throw new Error("no video track");
        for (const maxW of [1280, 960, 640]) {
          const scale = Math.min(1, maxW / w0);
          const c = document.createElement("canvas");
          c.width = Math.round(w0 * scale);
          c.height = Math.round(h0 * scale);
          c.getContext("2d").drawImage(v, 0, 0, c.width, c.height);
          const blob = await new Promise((r) => c.toBlob(r, "image/jpeg", 0.82));
          if (blob && blob.size <= THUMB_MAX_BYTES) return resolve(blob);
        }
        reject(new Error("frame too large"));
      } catch (e) { reject(e); }
    });
    v.currentTime = time;
  });
}

// PUT of one part to R2 through XHR (because of the upload progress).
function putPart(url, blob, onProgress, signal) {
  return new Promise((resolve, reject) => {
    const xhr = new XMLHttpRequest();
    xhr.open("PUT", url);
    xhr.upload.onprogress = (e) => { if (e.lengthComputable) onProgress(e.loaded); };
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) {
        const etag = xhr.getResponseHeader("ETag");
        if (etag) resolve(etag);
        else reject(Object.assign(new ApiError(tx("up.err.etag"), xhr.status), { fatal: true }));
      } else {
        reject(new ApiError(tx("up.err.part", { status: xhr.status }), xhr.status));
      }
    };
    // A network error doesn't say anything. On a phone the usual cause is an unreadable file
    // (video from the gallery / only in the cloud), so we try to read a piece to tell them apart.
    xhr.onerror = () => {
      blob.slice(0, 1024).arrayBuffer().then(
        () => reject(new ApiError(tx("up.err.storage"), 0)),
        () => reject(Object.assign(new ApiError(tx("up.err.fileRead"), 0), { fatal: true })),
      );
    };
    xhr.onabort = () => reject(abortError());
    signal.addEventListener("abort", () => xhr.abort(), { once: true });
    xhr.send(blob);
  });
}

// ---- Thumbnail: upload to the backend ---------------------------------------
// One request: the backend checks the image (format by content, max 1 MB),
// saves it to R2 itself and makes up its name. Errors come as a code ({"error": "unsupported_format"}).
const THUMB_EXT = { "image/png": "png", "image/webp": "webp", "image/gif": "gif" };
async function uploadThumbnail(publicId, blob, filename) {
  const form = new FormData();
  form.append("public_id", publicId);
  form.append("file", blob, filename || `thumbnail.${THUMB_EXT[blob.type] || "jpg"}`);
  await api("/api/clip/thumbnail", { method: "POST", body: form });
}

// Error code from the backend ({"error": "<code>"}) -> translated text (key `<prefix>.<code>`).
// Unknown code or an error without a code -> the original message.
function apiCodeMessage(err, prefix, codes) {
  const code = err?.data?.error;
  return codes.includes(code) ? tx(`${prefix}.${code}`) : err?.message || String(err);
}
// POST/DELETE /api/clip/thumbnail
const THUMB_ERROR_CODES = ["thumbnail_too_large", "invalid_public_id", "missing_file", "empty_file", "unsupported_format", "clip_not_found", "storage_upload_failed"];
const thumbErrorMessage = (err) => apiCodeMessage(err, "thumb.err.code", THUMB_ERROR_CODES);
// POST /api/upload/start, /part-url, /complete
const UPLOAD_ERROR_CODES = ["missing_filename", "invalid_duration", "unsupported_video_format", "missing_params", "invalid_key", "invalid_part_number", "invalid_parts", "storage_error", "upload_failed", "internal_error"];
const uploadErrorMessage = (err) => apiCodeMessage(err, "up.err.code", UPLOAD_ERROR_CODES);

// Shrinks your own image above 1 MB and converts it to JPEG (which also drops EXIF, e.g. GPS from a phone).
// A GIF isn't shrunk (it would lose the animation). Returns the file to upload, or null when it doesn't fit.
async function fitThumbnail(file) {
  if (file.size <= THUMB_MAX_BYTES) return file;
  if (file.type === "image/gif") return null;
  let bitmap;
  try { bitmap = await createImageBitmap(file); } catch { return null; }
  try {
    for (const maxW of [1920, 1280, 960]) {
      const scale = Math.min(1, maxW / bitmap.width);
      const c = document.createElement("canvas");
      c.width = Math.round(bitmap.width * scale);
      c.height = Math.round(bitmap.height * scale);
      const ctx = c.getContext("2d");
      ctx.fillStyle = "#000"; // JPEG can't do transparency, transparent areas will be black
      ctx.fillRect(0, 0, c.width, c.height);
      ctx.drawImage(bitmap, 0, 0, c.width, c.height);
      const blob = await new Promise((r) => c.toBlob(r, "image/jpeg", 0.85));
      if (blob && blob.size <= THUMB_MAX_BYTES) {
        const name = (file.name || "thumbnail").replace(/\.[^.]*$/, "") + ".jpg";
        return new File([blob], name, { type: "image/jpeg" });
      }
    }
    return null;
  } finally {
    bitmap.close();
  }
}

// Picked file -> thumbnail to upload, or an error text for the user.
async function prepareThumbFile(f) {
  if (!THUMB_TYPES.includes(f.type)) return { error: tx("thumb.err.type") };
  const file = await fitThumbnail(f);
  if (file) return { file };
  return { error: f.type === "image/gif" ? tx("thumb.err.size", { size: formatBytes(f.size) }) : tx("thumb.err.compress") };
}

// ---- Animated thumbnail (GIF, see gif.js) -------------------------------------
// If the backend rejected the GIF (code "unsupported_format"), a still frame is used
// and no more GIFs are made until the end of the session.
let gifThumbsRejected = false;
let gifQueue = Promise.resolve(); // make GIFs one by one (CPU)
const isGifRejected = (err) => err.status === 400 && err.data?.error === "unsupported_format";

function rejectGifThumbs() {
  if (gifThumbsRejected) return;
  gifThumbsRejected = true;
  toast(tx("gif.rejected.upload"), "error");
  up.items.forEach((i) => { if (!i.thumbDone) i.gifBlob = null; });
  const item = activeItem();
  if (item) renderUploadThumb(item);
}

function startItemGif(item) {
  if (item.gifPromise || gifThumbsRejected || typeof makeVideoGif !== "function") return;
  item.gifBusy = true;
  const run = async () => {
    if (!up.items.includes(item) || item.thumbDone || gifThumbsRejected) return;
    try { item.gifBlob = await makeVideoGif(item.file, { duration: item.duration }); } catch { item.gifBlob = null; }
  };
  item.gifPromise = gifQueue = gifQueue.then(run).finally(() => {
    item.gifBusy = false;
    if (item.id === up.activeId) renderUploadThumb(item);
  });
}

// ---- Queue items -------------------------------------------------------
function makeItem(file) {
  return {
    id: ++upItemSeq, file, name: file.name, size: file.size,
    title: "", description: "", isPublic: true, tags: [],
    duration: null, frameBlob: null, customThumb: null, previewUrl: null, probed: false,
    gifBlob: null, gifPromise: null, gifBusy: false,
    state: "queued", phase: tx("up.phase.queued"), progress: 0, speed: 0, described: false,
    multipart: null, clipId: null, thumbDone: false, savedTags: "", savedSnap: null,
    error: null, warning: null, abort: null, tab: null,
    trim: null, // { start, end } in seconds, once the user touched the trim
    recordedAt: null, // recordedAt = start of the recording from the MP4 metadata (ms)
  };
}

function addFiles(fileList) {
  const files = [...(fileList || [])];
  const good = files.filter((f) => VIDEO_EXT.test(f.name) && f.size > 0);
  const bad = files.length - good.length;
  if (bad) {
    const msg = bad === 1 && files.length === 1 ? tx("up.err.onlyFormats") : tx("up.err.skipped", { n: bad });
    if (!up.items.length && !good.length) {
      $("up-pick-error").replaceChildren(icon("alert", "icon-sm"), msg);
      $("up-pick-error").hidden = false;
    } else toast(msg, "error");
  }
  if (!good.length) return;
  $("up-pick-error").hidden = true;
  const added = good.map(makeItem);
  up.items.push(...added);
  if (!activeItem()) setActive(added[0].id, { focusTitle: true });
  else { renderUploadTabs(); renderUploadFooter(); }
  if (added.length > 1 || up.items.length > 1) toast(tx("up.added", { n: added.length }));
  pump();
}

// We upload one video at a time (its parts in parallel), the others wait in the queue.
function pump() {
  if (up.items.some((i) => i.state === "uploading")) return;
  const next = up.items.find((i) => i.state === "queued");
  if (next) runItem(next);
  else updatePill();
}

async function runItem(item) {
  const ctrl = new AbortController();
  item.abort = ctrl;
  const signal = ctrl.signal;
  item.state = "uploading";
  item.error = null;
  touch(item);
  try {
    if (!item.probed) {
      item.phase = tx("up.phase.reading");
      touch(item);
      const [info, recordedAt] = await Promise.all([probeVideo(item.file), mp4RecordedAt(item.file)]);
      if (signal.aborted) throw abortError();
      Object.assign(item, { duration: info.duration, frameBlob: info.frame, recordedAt, probed: true });
      startItemGif(item);
      if (item.id === up.activeId) { renderUploadFile(item); renderUploadThumb(item); }
    }
    if (!item.multipart) {
      item.phase = tx("up.phase.preparing");
      touch(item);
      const start = await api("/api/upload/start", {
        method: "POST", signal,
        body: JSON.stringify({ filename: item.file.name, duration: item.duration }),
      });
      item.multipart = { uploadId: start.uploadId, key: start.key, parts: buildParts(item.file) };
      if (item.id === up.activeId) renderPartsList(item);
    }
    item.phase = tx("up.phase.uploading");
    await uploadParts(item, signal);

    item.phase = tx("up.phase.joining");
    item.progress = 1;
    item.speed = 0;
    touch(item);
    const mp = item.multipart;
    const done = await api("/api/upload/complete", {
      method: "POST", signal,
      body: JSON.stringify({ uploadId: mp.uploadId, key: mp.key, parts: mp.parts.map((p) => ({ PartNumber: p.n, ETag: p.etag })) }),
    });
    if (!done?.clip_id) throw new ApiError(tx("up.err.noId"), 500);
    item.clipId = done.clip_id;
    item.abort = null;
    if (item.described) await saveItem(item);
    else {
      item.state = "uploaded";
      item.phase = tx("up.phase.uploaded");
      touch(item);
    }
  } catch (err) {
    item.abort = null;
    if (signal.aborted || err.name === "AbortError" || err.status === 401) return;
    item.state = "error";
    item.error = item.clipId ? tx("up.err.save", { msg: err.message }) : uploadErrorMessage(err);
    touch(item);
  } finally {
    pump();
  }
}

// When the clip was made (clipped_at = end of the recording; autotag computes start = end - length).
// When the upload completes the backend sets clipped_at to "now", so we send it ourselves.
// First choice is the time from the MP4 metadata (mvhd = start of the recording in UTC) + video length:
// for files from the gallery Android reports the time it made a copy for the browser as the
// "modified date", not the real date. We only take the MP4 time when the end of the recording
// isn't after the modified date (a video can't be modified before it's finished). That also filters
// out cameras that write local time into the MP4 instead of UTC. Otherwise the file's modified date
// (PC: when the clip was saved).
const CLOCK_SLACK_MS = 2 * 60000;
function clippedAtFromFile(item) {
  const ok = (t) => isFinite(t) && t >= Date.UTC(2000, 0, 1) && t <= Date.now() + 60000;
  const modified = Number(item?.file?.lastModified);
  if (item?.recordedAt) {
    const end = item.recordedAt + (item.duration || 0) * 1000;
    if (ok(end) && (!ok(modified) || end <= modified + CLOCK_SLACK_MS)) return { clipped_at: new Date(end).toISOString() };
  }
  return ok(modified) ? { clipped_at: new Date(modified).toISOString() } : {};
}

// Creation time from MP4/MOV (box moov -> mvhd, seconds since 1. 1. 1904 UTC). Only reads
// the box headers piece by piece, not the whole file. Anything unknown -> null.
async function mp4RecordedAt(file) {
  try {
    const read = async (pos, len) => new DataView(await file.slice(pos, pos + len).arrayBuffer());
    const box = async (pos, end) => {
      if (pos + 8 > end) return null;
      const h = await read(pos, 16);
      let size = h.getUint32(0);
      const type = String.fromCharCode(h.getUint8(4), h.getUint8(5), h.getUint8(6), h.getUint8(7));
      let hdr = 8;
      if (size === 1 && h.byteLength >= 16) { size = Number(h.getBigUint64(8)); hdr = 16; }
      else if (size === 0) size = end - pos;
      return size >= hdr ? { type, size, hdr } : null;
    };
    let pos = 0;
    for (let i = 0; i < 64; i++) {
      const b = await box(pos, file.size);
      if (!b || (i === 0 && b.type !== "ftyp")) return null;
      if (b.type === "moov") {
        const end = Math.min(pos + b.size, file.size);
        for (let p = pos + b.hdr, j = 0; j < 64; j++) {
          const c = await box(p, end);
          if (!c) return null;
          if (c.type === "mvhd") {
            const v = await read(p + c.hdr, 12);
            const secs = v.getUint8(0) === 1 ? Number(v.getBigUint64(4)) : v.getUint32(4);
            return secs ? Date.UTC(1904, 0, 1) + secs * 1000 : null;
          }
          p += c.size;
        }
        return null;
      }
      pos += b.size;
    }
  } catch { /* unreadable file or another format */ }
  return null;
}

async function saveItem(item) {
  if (!item.clipId) return;
  item.state = "saving";
  item.phase = tx("up.phase.saving");
  item.error = null;
  item.warning = null;
  touch(item);
  const warnings = [];
  try {
    await api("/api/clip/edit", {
      method: "POST",
      body: JSON.stringify({
        public_id: item.clipId, title: item.title.trim(), description: item.description.trim() || null, can_be_public: item.isPublic,
        ...clippedAtFromFile(item),
        ...(item.trim ? { start_time: item.trim.start, end_time: item.trim.end } : {}),
      }),
    });
    const key = tagKey(item.tags);
    if (key !== item.savedTags) {
      try {
        await api("/api/clip/tags", { method: "POST", body: JSON.stringify({ public_id: item.clipId, tag_ids: item.tags.map((t) => t.id) }) });
        item.savedTags = key;
      } catch (err) {
        if (err.status === 401) throw err;
        warnings.push(tx("up.warn.tags", { msg: err.message }));
      }
    }
    // The animated thumbnail is still being made -> wait (otherwise only the still frame would be uploaded).
    if (!item.customThumb && !item.thumbDone && item.gifBusy) {
      item.phase = tx("up.phase.gif");
      touch(item);
      await item.gifPromise;
    }
    const gif = !item.customThumb && !gifThumbsRejected ? item.gifBlob : null;
    const thumb = item.customThumb || gif || item.frameBlob;
    if (thumb && !item.thumbDone) {
      try {
        await uploadThumbnail(item.clipId, thumb, item.customThumb ? item.customThumb.name : null);
        item.thumbDone = true;
      } catch (err) {
        if (err.status === 401) throw err;
        if (thumb === gif && isGifRejected(err) && item.frameBlob) {
          // The backend doesn't take GIFs (yet) -> still frame, and don't even make a GIF next time.
          rejectGifThumbs();
          try {
            await uploadThumbnail(item.clipId, item.frameBlob, null);
            item.thumbDone = true;
          } catch (err2) {
            if (err2.status === 401) throw err2;
            warnings.push(tx("up.warn.thumb", { msg: thumbErrorMessage(err2) }));
          }
        } else warnings.push(tx("up.warn.thumb", { msg: thumbErrorMessage(err) }));
      }
    }
    item.state = "done";
    item.savedSnap = itemSnap(item);
    item.warning = warnings.length ? tx("up.warn.partial", { list: warnings.join(", ") }) : null;
    item.phase = tx("up.phase.saved");
    touch(item);
    scheduleClipsChanged();
    celebrateIfBatchDone();
  } catch (err) {
    if (err.status === 401) return;
    item.state = "error";
    item.error = tx("up.err.save", { msg: err.message });
    touch(item);
  }
}

// Celebrate only after the whole batch is saved (all clips that were uploading together).
// Every clip used to be celebrated separately (only merged when saved within 0.9 s of each other),
// so with 3 clips you got "Klip je venku!" and then "2 klipy venku!".
function celebrateIfBatchDone() {
  const busy = up.items.some((i) => ["queued", "uploading", "saving", "uploaded"].includes(i.state));
  if (busy) return;
  const fresh = up.items.filter((i) => i.state === "done" && !i.celebrated);
  if (!fresh.length) return;
  for (const i of fresh) i.celebrated = true;
  queueCelebration(fresh.length);
}

let clipsChangedTimer = 0;
function scheduleClipsChanged() {
  clearTimeout(clipsChangedTimer);
  clipsChangedTimer = setTimeout(() => { if (state.user) onClipsChanged(); }, 800);
}

function itemSnap(i) {
  return JSON.stringify([i.title.trim(), i.description.trim(), i.isPublic, tagKey(i.tags), !!i.customThumb && !i.thumbDone, i.trim && [i.trim.start, i.trim.end]]);
}

// ---- Video parts --------------------------------------------------------
function buildParts(file) {
  const partSize = Math.max(PART_SIZE, Math.ceil(file.size / MAX_PARTS));
  const parts = [];
  for (let n = 1, off = 0; off < file.size; n++, off += partSize) {
    parts.push({ n, start: off, end: Math.min(off + partSize, file.size), etag: null, state: "waiting", loaded: 0, speed: 0, samples: [], attempt: 0, startedAt: 0, finishedAt: 0, row: null });
  }
  return parts;
}

function recordSpeed(item, p, loaded) {
  const now = performance.now();
  p.loaded = loaded;
  p.samples.push([now, loaded]);
  while (p.samples.length > 2 && now - p.samples[1][0] > SPEED_WINDOW_MS) p.samples.shift();
  const [t0, l0] = p.samples[0];
  const dt = (now - t0) / 1000;
  if (dt >= 0.25) p.speed = (loaded - l0) / dt;
  markPart(item, p);
}

async function uploadOnePart(item, p, signal) {
  const mp = item.multipart;
  for (let attempt = 1; ; attempt++) {
    Object.assign(p, { attempt, state: "active", loaded: 0, speed: 0, samples: [] });
    markPart(item, p);
    try {
      const { url } = await api("/api/upload/part-url", {
        method: "POST", signal,
        body: JSON.stringify({ uploadId: mp.uploadId, key: mp.key, partNumber: p.n }),
      });
      p.startedAt = performance.now();
      p.samples = [[p.startedAt, 0]];
      p.etag = await putPart(url, item.file.slice(p.start, p.end), (loaded) => recordSpeed(item, p, loaded), signal);
      Object.assign(p, { finishedAt: performance.now(), loaded: p.end - p.start, speed: 0, state: "done" });
      markPart(item, p);
      return;
    } catch (err) {
      p.speed = 0;
      if (signal.aborted || err.name === "AbortError") { p.state = "waiting"; p.loaded = 0; markPart(item, p); throw err; }
      if (err.fatal || err.status === 401 || attempt >= PART_RETRIES) { p.state = "error"; markPart(item, p); throw err; }
      p.state = "retry";
      markPart(item, p);
      await wait(1000 * attempt);
      if (signal.aborted) { p.state = "waiting"; p.loaded = 0; markPart(item, p); throw abortError(); }
    }
  }
}

async function uploadParts(item, signal) {
  const mp = item.multipart;
  const queue = mp.parts.filter((p) => !p.etag);
  for (const p of queue) { p.state = "waiting"; p.loaded = 0; p.speed = 0; markPart(item, p); }
  const inner = new AbortController();
  const stop = () => inner.abort();
  signal.addEventListener("abort", stop, { once: true });
  let failure = null;
  const worker = async () => {
    for (let p = queue.shift(); p && !failure; p = queue.shift()) {
      try { await uploadOnePart(item, p, inner.signal); }
      catch (err) { if (err.name !== "AbortError" && !failure) failure = err; inner.abort(); }
    }
  };
  try {
    await Promise.all(Array.from({ length: Math.min(UPLOAD_CONCURRENCY, queue.length) }, worker));
  } finally {
    signal.removeEventListener("abort", stop);
    for (const p of mp.parts) if (!p.etag && p.state === "active") { p.state = "waiting"; p.loaded = 0; markPart(item, p); }
  }
  if (signal.aborted) throw abortError();
  if (failure) throw failure;
}

// Every part of the video = one segment in a shared bar (instead of a long list).
function renderPartsList(item) {
  const parts = item?.multipart?.parts || [];
  $("up-bar").style.setProperty("--seg-gap", parts.length > 40 ? "2px" : "6px");
  $("up-bar-parts").replaceChildren(...parts.map((p) => {
    p.row = el("span", { class: "up-seg" }, el("span"));
    updatePartRow(p);
    return p.row;
  }));
}

function updatePartRow(p) {
  if (!p.row?.isConnected) return;
  const size = p.end - p.start;
  const pct = p.state === "done" ? 100 : Math.min(100, Math.floor((p.loaded / size) * 100));
  p.row.dataset.state = p.state;
  p.row.firstChild.style.width = `${pct}%`;
  let status;
  switch (p.state) {
    case "active":
      status = p.speed > 0 ? `${pct} % · ${formatMbit(p.speed)}` : `${pct} % · ${tx("up.part.starting")}`;
      if (p.attempt > 1) status += ` · ${tx("up.part.attempt", { n: p.attempt, max: PART_RETRIES })}`;
      break;
    case "done": {
      const secs = (p.finishedAt - p.startedAt) / 1000;
      status = secs > 0 ? `${tx("up.part.done")} · ${formatMbit(size / secs)}` : tx("up.part.done");
      break;
    }
    case "retry": status = tx("up.part.retry"); break;
    case "error": status = tx("up.part.failed"); break;
    default: status = `${tx("up.part.waiting")} · ${formatBytes(size)}`;
  }
  p.row.title = tx("up.part.title", { n: p.n, status });
}

// ---- Redrawing (max once per frame) --------------------------------------
const dirtyItems = new Set();
const dirtyParts = new Set();
let uploadFrame = 0;

function touch(item) {
  dirtyItems.add(item);
  if (!uploadFrame) uploadFrame = requestAnimationFrame(flushUpload);
}
function markPart(item, p) {
  dirtyParts.add(p);
  touch(item);
}

function itemProgress(item) {
  const mp = item.multipart;
  if (item.state === "done" || item.state === "uploaded" || item.state === "saving" || item.clipId) return { loaded: item.size, speed: 0 };
  if (!mp) return { loaded: 0, speed: 0 };
  let loaded = 0;
  let speed = 0;
  for (const p of mp.parts) {
    if (p.etag) loaded += p.end - p.start;
    else { loaded += p.loaded; if (p.state === "active") speed += p.speed; }
  }
  return { loaded, speed };
}

function flushUpload() {
  uploadFrame = 0;
  dirtyParts.forEach(updatePartRow);
  dirtyParts.clear();
  for (const item of dirtyItems) {
    const { loaded, speed } = itemProgress(item);
    item.progress = item.size ? loaded / item.size : 0;
    item.speed = speed;
    updateUploadTab(item);
    if (item.id === up.activeId) renderUploadStatus(item);
  }
  dirtyItems.clear();
  renderUploadFooter();
  updatePill();
}

// ---- Tabs ---------------------------------------------------------------
function tabState(i) {
  if (i.state === "uploaded") return "waiting";
  return i.state; // queued | uploading | saving | done | error
}

function tabStatusNodes(i) {
  const pct = Math.floor(i.progress * 100);
  switch (i.state) {
    case "queued": return [i.described ? icon("tick", "icon-xs") : null, tx("up.phase.queued")];
    case "uploading": return [`${pct} %`, i.described ? ` · ${tx("up.tab.described")}` : ""];
    case "uploaded": return [icon("pencil", "icon-xs"), tx("up.tab.waiting")];
    case "saving": return [tx("common.saving")];
    case "done": return [icon("tick", "icon-xs"), tx("common.done")];
    case "error": return [icon("alert", "icon-xs"), tx("up.tab.error")];
    default: return [""];
  }
}

function updateUploadTab(i) {
  if (!i.tab) return;
  const st = tabState(i);
  i.tab.dataset.state = st;
  i.tab.setAttribute("aria-selected", String(i.id === up.activeId));
  i.tab.tabIndex = i.id === up.activeId ? 0 : -1;
  const p = st === "done" || st === "waiting" || st === "error" ? 1 : st === "saving" ? 1 : i.progress;
  i.tab.style.setProperty("--p", String(p));
  const label = i.title.trim() || i.name;
  const nameEl = i.tab.querySelector(".up-tab-name");
  if (nameEl.textContent !== label) { nameEl.textContent = label; i.tab.title = label; }
  i.tab.querySelector(".up-tab-status").replaceChildren(...tabStatusNodes(i).filter(Boolean));
}

function renderUploadTabs() {
  const multi = up.items.length > 1;
  uploadDialog.classList.toggle("is-multi", multi);
  $("up-tabs").setAttribute("aria-hidden", String(!multi));
  $("up-tabs").inert = !multi;
  const list = $("up-tab-list");
  const nodes = up.items.map((i) => {
    if (!i.tab) {
      i.tab = el("button", {
        type: "button", class: "up-tab", role: "tab", id: `up-tab-${i.id}`, "aria-controls": "upload-form", title: i.name,
        onclick: () => setActive(i.id, { focusTitle: false }),
      }, [el("span", { class: "up-tab-name", text: i.name }), el("span", { class: "up-tab-status" })]);
    }
    updateUploadTab(i);
    return i.tab;
  });
  list.replaceChildren(...nodes);
  const done = up.items.filter((i) => i.state === "done").length;
  $("up-tabs-count").textContent = `${done}/${up.items.length}`;
  $("upload-title").textContent = multi ? tx("upload.titleMulti", { n: up.items.length }) : tx("upload.title");
}

$("up-tab-list").addEventListener("keydown", (e) => {
  if (e.key !== "ArrowDown" && e.key !== "ArrowUp") return;
  const i = up.items.findIndex((x) => x.id === up.activeId);
  const next = up.items[(i + (e.key === "ArrowDown" ? 1 : -1) + up.items.length) % up.items.length];
  if (!next) return;
  e.preventDefault();
  setActive(next.id, { focusTitle: false });
  next.tab?.focus();
});

// ---- Form of the active clip --------------------------------------------
function syncFormToItem(item) {
  if (!item || $("up-step-form").hidden) return;
  item.title = $("up-title").value;
  item.description = $("up-desc").value;
  item.isPublic = uploadDialog.querySelector('input[name="up-visibility"]:checked')?.value !== "private";
  item.tags = upTags.getSelectedTags();
}

function setActive(id, { focusTitle = false } = {}) {
  const prev = activeItem();
  if (prev && prev.id !== id) syncFormToItem(prev);
  up.activeId = id;
  const item = activeItem();
  if (!item) return;
  $("up-step-pick").hidden = true;
  $("up-step-form").hidden = false;
  $("up-title").value = item.title;
  $("up-desc").value = item.description;
  uploadDialog.querySelector(`input[name="up-visibility"][value="${item.isPublic ? "public" : "private"}"]`).checked = true;
  syncVisHint(uploadDialog);
  upTags.reset();
  upTags.setSelected(item.tags);
  upAutotag.reset(); // the auto-tagging message belongs to the previous clip
  $("up-title-error").hidden = true;
  $("up-title").removeAttribute("aria-invalid");
  $("up-thumb-error").hidden = true;
  $("up-more").open = !!item.customThumb;
  renderUploadFile(item);
  renderUploadThumb(item);
  loadTrim(item);
  renderPartsList(item);
  renderUploadStatus(item);
  renderUploadTabs();
  renderUploadFooter();
  const body = uploadDialog.querySelector(".up-main .modal-body");
  if (body && prev && prev.id !== id) { body.scrollTop = 0; body.classList.remove("is-swapping"); void body.offsetWidth; body.classList.add("is-swapping"); }
  if (focusTitle) { $("up-title").focus(); $("up-title").select(); }
}

// ---- Trim before uploading ------------------------------------------------
// The video isn't cut, we just save start_time/end_time (same as in clip editing).
// The player reads the local file, so it works even before the video is uploaded.
const upTrim = createClipPlayer($("up-trim"), {
  editable: true,
  onTrimChange() {
    const item = activeItem();
    if (!item) return;
    item.trim = upTrim.values();
    renderMoreHints(item);
    renderUploadFooter();
  },
});
let trimUrl = null;

function releaseTrim() {
  upTrim.clear();
  if (trimUrl) { URL.revokeObjectURL(trimUrl); trimUrl = null; }
}

// The player reads the local file, so the clip can be played and trimmed right away (even while uploading).
function loadTrim(item) {
  releaseTrim();
  trimUrl = URL.createObjectURL(item.file);
  upTrim.load({ src: trimUrl, start: item.trim?.start || 0, end: item.trim?.end || 0, duration: item.duration || 0 });
  if (!item.trim) upTrim.commit();
  renderMoreHints(item);
}

function trimIsPartial(item) {
  const t = item.trim;
  if (!t) return false;
  return t.start > 0.05 || (item.duration ? t.end < item.duration - 0.05 : false);
}

function renderMoreHints(item) {
  $("up-more-hint").textContent = item.customThumb ? tx("up.more.custom") : tx("field.optionalShort");
  $("up-trim-hint").textContent = trimIsPartial(item)
    ? tx("up.trim.set", { a: formatDuration(item.trim.start), b: formatDuration(item.trim.end), len: formatDuration(item.trim.end - item.trim.start) })
    : tx("up.trim.hintShort");
}

$("up-desc").addEventListener("input", () => { const i = activeItem(); if (i) { syncFormToItem(i); renderMoreHints(i); } });

function renderUploadFile(item) {
  $("up-file-name").textContent = item.name;
  $("up-file-name").title = item.name;
  $("up-file-meta").textContent = [formatBytes(item.size), item.duration ? formatDuration(item.duration) : null].filter(Boolean).join(" · ");
}

function renderUploadThumb(item) {
  if (item.previewUrl) URL.revokeObjectURL(item.previewUrl);
  const gif = gifThumbsRejected ? null : item.gifBlob;
  const blob = item.customThumb || gif || item.frameBlob;
  item.previewUrl = blob ? blobUrl(blob) : null;
  const isGif = isGifUrl(item.previewUrl);
  const img = item.previewUrl ? el("img", isGif ? { alt: "" } : { src: item.previewUrl, alt: "" }) : null;
  $("up-preview").replaceChildren(img || icon("video"));
  if (isGif) setupGifThumb(img, item.previewUrl, $("up-preview")); // animate only on hover
  $("up-thumb-note").textContent = item.customThumb ? tx("up.thumb.custom", { name: item.customThumb.name })
    : gif ? tx("up.thumb.gif", { info: `${gif.gifInfo ? `${gif.gifInfo.width}×${gif.gifInfo.height}, ` : ""}${formatBytes(gif.size)}` })
    : item.gifBusy && item.frameBlob ? tx("up.thumb.frameGifBusy")
    : item.frameBlob ? tx("up.thumb.frame")
    : item.probed ? tx("up.thumb.none") : tx("up.thumb.preparing");
  $("up-thumb-reset").hidden = !(item.customThumb && (gif || item.frameBlob));
  $("up-thumb-reset").textContent = gif ? tx("up.thumb.useGif") : tx("up.thumb.useFrame");
  renderMoreHints(item);
}

function renderUploadStatus(item) {
  const bar = $("up-bar");
  const st = tabState(item);
  bar.dataset.state = st;
  const pct = Math.floor(item.progress * 100);
  const indeterminate = (item.state === "uploading" && !item.multipart) || item.state === "saving" || item.phase === tx("up.phase.joining");
  bar.classList.toggle("is-indeterminate", indeterminate);
  bar.querySelector(".bar-fill").style.width = indeterminate ? "" : `${st === "queued" ? 0 : (st === "uploading" ? pct : 100)}%`;
  bar.classList.toggle("has-parts", item.state === "uploading" && !indeterminate && (item.multipart?.parts.length || 0) > 1);
  if (!indeterminate) bar.setAttribute("aria-valuenow", String(st === "uploading" ? pct : st === "queued" ? 0 : 100)); else bar.removeAttribute("aria-valuenow");

  let phase = item.phase;
  if (item.state === "uploading" && item.described) phase = `${phase} ${tx("up.phase.savesAfter")}`;
  if (item.state === "queued") phase = item.described ? tx("up.phase.queuedDescribed") : tx("up.phase.queuedWaiting");
  $("up-phase").textContent = phase;

  const bytes = [];
  if (item.state === "uploading" && item.multipart && !indeterminate) {
    bytes.push(`${pct} %`, tx("up.bytesOf", { a: formatBytes(item.progress * item.size), b: formatBytes(item.size) }));
    if (item.speed > 0) {
      bytes.push(formatMbit(item.speed));
      const eta = formatEta(((1 - item.progress) * item.size) / item.speed);
      if (eta) bytes.push(tx("up.eta", { eta }));
    }
  }
  $("up-bytes").textContent = bytes.join(" · ");

  $("up-item-error").hidden = item.state !== "error";
  if (item.state === "error") $("up-item-error-text").textContent = item.error || tx("common.somethingWrong");
  $("up-warning").hidden = !item.warning;
  if (item.warning) $("up-warning-text").textContent = item.warning;
  $("up-done-note").hidden = item.state !== "done";
  $("up-remove").hidden = item.state === "done" || item.state === "saving";
}

let lastFootKey = "";
function renderUploadFooter() {
  const foot = $("up-foot-dyn");
  const item = activeItem();
  $("up-add-more").hidden = !item;
  const btn = (label, cls, onclick, type = "button", extra = []) =>
    el("button", { class: `btn ${cls}`, type, onclick }, [label, ...extra]);
  if (!item) {
    if (lastFootKey !== "pick") foot.replaceChildren(btn(tx("common.cancel"), "btn-ghost", () => closeUpload()));
    lastFootKey = "pick";
    return;
  }
  syncFormToItem(item);
  const total = up.items.length;
  const done = up.items.filter((i) => i.state === "done").length;
  const allDone = done === total;
  const dirtyDone = item.state === "done" && itemSnap(item) !== item.savedSnap;
  let primaryLabel;
  if (item.state === "done" && !dirtyDone) primaryLabel = allDone ? tx("common.done") : tx("up.btn.next");
  else if (item.state === "done") primaryLabel = tx("edit.save");
  else if (item.described && !item.clipId) primaryLabel = tx("up.btn.savedWaiting");
  else primaryLabel = total > 1 ? tx("up.btn.saveNext") : tx("up.btn.save");
  // Only redraw on a change (otherwise the buttons would keep losing focus during the upload).
  const key = [primaryLabel, total, done, uploadsRunning()].join("|");
  if (key === lastFootKey) return;
  lastFootKey = key;
  const summary = total > 1 ? el("span", { class: "hint up-foot-summary", text: tx("up.summary", { done, total }) }) : null;
  const secondary = uploadsRunning()
    ? btn(tx("up.btn.minimize"), "btn-secondary", () => minimizeUpload())
    : btn(tx("common.close"), "btn-ghost", () => closeUpload());
  const primary = btn(primaryLabel, "btn-primary", null, "submit", [kbd("Ctrl"), kbd("Enter")]);
  primary.querySelectorAll(".kbd").forEach((k) => k.classList.add("kbd-on-primary"));
  foot.replaceChildren(...[summary, secondary, primary].filter(Boolean));
}

// Saving the active clip's details (and moving on to the next one without a description).
$("upload-form").addEventListener("submit", (e) => {
  e.preventDefault();
  const item = activeItem();
  if (!item) return;
  syncFormToItem(item);
  const dirtyDone = item.state === "done" && itemSnap(item) !== item.savedSnap;
  if (item.state === "done" && !dirtyDone) {
    const next = up.items.find((i) => needsDescription(i));
    if (next) setActive(next.id, { focusTitle: true });
    else if (!up.items.some((i) => i.state !== "done")) closeUpload();
    return;
  }
  if (!item.title.trim()) {
    $("up-title-error").hidden = false;
    $("up-title").setAttribute("aria-invalid", "true");
    $("up-title").focus();
    return;
  }
  item.described = true;
  if (item.clipId && item.state !== "saving") saveItem(item);
  else if (item.state === "error" && !item.clipId) { item.state = "queued"; pump(); }
  touch(item);
  const next = up.items.find((i) => i.id !== item.id && needsDescription(i));
  if (next) setActive(next.id, { focusTitle: true });
  else {
    renderUploadFooter();
    // Everything is described and something is still uploading -> the dialog goes into the pill at the bottom left.
    if (uploadsRunning()) minimizeUpload();
  }
});

uploadDialog.addEventListener("keydown", (e) => {
  if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); $("upload-form").requestSubmit(); }
});

for (const id of ["up-title", "up-desc"]) $(id).addEventListener("input", () => { renderUploadFooter(); const i = activeItem(); if (i) updateUploadTab(i); });
$("up-title").addEventListener("input", () => {
  if ($("up-title").value.trim()) { $("up-title-error").hidden = true; $("up-title").removeAttribute("aria-invalid"); }
});
uploadDialog.querySelectorAll('input[name="up-visibility"]').forEach((r) => r.addEventListener("change", () => renderUploadFooter()));

$("up-retry").addEventListener("click", () => {
  const item = activeItem();
  if (!item || item.state !== "error") return;
  if (item.clipId) { syncFormToItem(item); item.described = true; saveItem(item); }
  else { item.state = "queued"; item.phase = tx("up.phase.queued"); touch(item); pump(); }
});

$("up-remove").addEventListener("click", async () => {
  const item = activeItem();
  if (!item) return;
  if (item.clipId && item.state !== "done") {
    const ok = await confirmAction({
      title: tx("up.remove.title"),
      body: tx("up.remove.body", { name: item.name }),
      confirmLabel: tx("clip.delete"),
      action: async () => {
        try { await api(`/api/clip/delete?c=${encodeURIComponent(item.clipId)}`, { method: "DELETE" }); }
        catch (err) { if (err.status !== 404) throw err; }
      },
    });
    if (!ok) return;
  }
  removeItem(item);
});

function removeItem(item) {
  item.abort?.abort();
  if (item.id === up.activeId) releaseTrim();
  if (item.previewUrl) URL.revokeObjectURL(item.previewUrl);
  const idx = up.items.indexOf(item);
  up.items.splice(idx, 1);
  item.tab?.remove();
  celebrateIfBatchDone(); // removing the last clip without a description can finish the batch
  if (!up.items.length) { showUploadPick(); return; }
  const next = up.items[Math.min(idx, up.items.length - 1)];
  up.activeId = null;
  setActive(next.id, { focusTitle: false });
  pump();
}

// Thumbnail (your own image)
$("up-thumb-file").addEventListener("change", async (e) => {
  const f = e.target.files?.[0];
  e.target.value = "";
  const item = activeItem();
  const errBox = $("up-thumb-error");
  errBox.hidden = true;
  if (!f || !item) return;
  const { file, error } = await prepareThumbFile(f);
  if (!up.items.includes(item)) return; // the item was removed in the meantime
  if (error) {
    if (item.id === up.activeId) { errBox.replaceChildren(icon("alert", "icon-sm"), error); errBox.hidden = false; }
    return;
  }
  item.customThumb = file;
  item.thumbDone = false;
  renderUploadThumb(item);
  renderUploadFooter();
});
$("up-thumb-reset").addEventListener("click", () => {
  const item = activeItem();
  if (!item) return;
  item.customThumb = null;
  item.thumbDone = false;
  renderUploadThumb(item);
  renderUploadFooter();
});

// ---- Picking files ------------------------------------------------------
$("up-file").addEventListener("change", (e) => { addFiles(e.target.files); e.target.value = ""; });
$("up-file-more").addEventListener("change", (e) => { addFiles(e.target.files); e.target.value = ""; });
const dropZone = $("up-drop");
dropZone.addEventListener("dragover", (e) => { e.preventDefault(); dropZone.classList.add("is-over"); });
dropZone.addEventListener("dragleave", () => dropZone.classList.remove("is-over"));
uploadDialog.addEventListener("dragover", (e) => e.preventDefault());
uploadDialog.addEventListener("drop", (e) => {
  e.preventDefault();
  dropZone.classList.remove("is-over");
  if (e.dataTransfer?.files?.length) addFiles(e.dataTransfer.files);
});

// ---- Opening / closing / background ------------------------------------
function showUploadPick() {
  up.activeId = null;
  $("up-step-pick").hidden = false;
  $("up-step-form").hidden = true;
  $("up-pick-error").hidden = true;
  renderUploadTabs();
  renderUploadFooter();
}

$("up-copy").addEventListener("click", (e) => {
  const item = activeItem();
  if (item?.clipId) copyShareLink({ public_id: item.clipId }, e.currentTarget);
});

function resetUpload() {
  // Celebrate saved clips that weren't celebrated yet (the rest of the batch was discarded) now.
  const fresh = up.items.filter((i) => i.state === "done" && !i.celebrated).length;
  if (fresh) queueCelebration(fresh);
  for (const i of up.items) { i.abort?.abort(); if (i.previewUrl) URL.revokeObjectURL(i.previewUrl); }
  releaseTrim();
  up.items = [];
  up.minimized = false;
  $("upload-form").reset();
  upTags.reset();
  $("up-bar-parts").replaceChildren();
  updatePill();
  showUploadPick();
}

function openUpload(opener) {
  if (isShown(uploadDialog)) return;
  if (up.items.length) { restoreUpload(); return; }   // in progress or in the background
  resetUpload();
  loadTags(true);
  up.returnFocus = opener || document.activeElement;
  uploadDialog.showModal();
  $("up-file").focus();
}

async function closeUpload(force = false) {
  if (force) {
    resetUpload();
    if (uploadDialog.open) uploadDialog.close();
    return;
  }
  if (!isShown(uploadDialog)) return;
  syncFormToItem(activeItem());
  if (uploadsRunning()) { minimizeUpload(); return; }
  const pending = up.items.filter((i) => i.clipId && i.state !== "done");
  if (pending.length) {
    const choice = await askChoice({
      title: tx("up.close.title", { count: klipy(pending.length) }),
      body: tx("up.close.body", { n: pending.length }),
      yesLabel: tx("common.yesSave"), noLabel: tx("up.close.delete"), cancelLabel: tx("common.back"),
    });
    if (choice === "cancel") return;
    if (choice === "yes") {
      for (const i of pending) { i.described = true; if (!i.title.trim()) i.title = i.name.replace(/\.[^.]+$/, ""); }
      await Promise.all(pending.map(saveItem));
      if (up.items.some((i) => i.state === "error")) { toast(tx("up.close.someFailed"), "error"); return; }
    } else {
      await Promise.all(pending.map((i) => api(`/api/clip/delete?c=${encodeURIComponent(i.clipId)}`, { method: "DELETE" }).catch(() => {})));
    }
  }
  uploadDialog.close();
}

// The dialog "slides" into the pill at the bottom left (animation to its center).
function minimizeUpload() {
  if (!uploadDialog.open || up.minimizing) return;
  syncFormToItem(activeItem());
  up.minimized = true;
  updatePill();
  const pill = $("upload-pill");
  const finish = () => {
    up.minimizing = false;
    uploadDialog.style.removeProperty("transform");
    if (uploadDialog.open) uploadDialog.close();
    updatePill();
    pill.classList.remove("is-landing");
    void pill.offsetWidth;
    pill.classList.add("is-landing");
    toast(tx("up.minimized"));
  };
  const reduce = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  if (reduce || pill.hidden || typeof uploadDialog.animate !== "function") { finish(); return; }
  const d = uploadDialog.getBoundingClientRect();
  const p = pill.getBoundingClientRect();
  const dx = p.left + p.width / 2 - (d.left + d.width / 2);
  const dy = p.top + p.height / 2 - (d.top + d.height / 2);
  up.minimizing = true;
  const anim = uploadDialog.animate(
    [
      { transform: "translate(0,0) scale(1)", opacity: 1, offset: 0 },
      { transform: `translate(${dx}px,${dy}px) scale(${Math.max(0.06, Math.min(0.2, p.width / d.width))})`, opacity: 0.15, offset: 1 },
    ],
    { duration: 460, easing: "cubic-bezier(.5,0,.75,0)", fill: "forwards" },
  );
  anim.onfinish = () => { finish(); anim.cancel(); };
  anim.oncancel = () => { up.minimizing = false; };
}

function restoreUpload() {
  up.minimized = false;
  updatePill();
  if (!isShown(uploadDialog)) {
    up.returnFocus = document.activeElement;
    uploadDialog.showModal();
  }
  const item = activeItem();
  if (item) setActive(item.id, { focusTitle: false });
}

uploadDialog.addEventListener("cancel", (e) => { e.preventDefault(); closeUpload(); });
closeOnBackdrop(uploadDialog, () => closeUpload());
$("upload-close").addEventListener("click", () => closeUpload());
uploadDialog.addEventListener("close", () => {
  const back = up.returnFocus;
  up.returnFocus = null;
  releaseTrim();
  if (!up.minimized) resetUpload();
  if (back && document.contains(back)) back.focus();
});

// ---- The "pill" at the bottom left (uploading in the background) ---------
function updatePill() {
  const pill = $("upload-pill");
  const n = up.items.length;
  if (!up.minimized || !n) {
    pill.hidden = true;
    document.body.classList.remove("has-upload-pill");
    return;
  }
  const running = up.items.filter((i) => i.state === "queued" || i.state === "uploading" || i.state === "saving");
  const waiting = up.items.filter((i) => i.state === "uploaded");
  const errors = up.items.filter((i) => i.state === "error");
  const totalSize = up.items.reduce((a, i) => a + i.size, 0) || 1;
  const loaded = up.items.reduce((a, i) => a + i.progress * i.size, 0);
  const speed = up.items.reduce((a, i) => a + (i.state === "uploading" ? i.speed : 0), 0);
  let st;
  let title;
  let sub;
  if (running.length) {
    st = "progress";
    title = n === 1 ? tx("pill.uploadingOne", { name: up.items[0].name }) : tx("pill.uploadingN", { i: n - running.length + 1, n });
    sub = `${Math.floor((loaded / totalSize) * 100)} %${speed > 0 ? ` · ${formatMbit(speed)}` : ""}`;
  } else if (errors.length) {
    st = "error"; title = tx("pill.error"); sub = tx("pill.errorSub");
  } else if (waiting.length) {
    st = "waiting"; title = tx("pill.waiting", { n: waiting.length }); sub = tx("pill.waitingSub");
  } else {
    st = "done"; title = tx("pill.done", { n }); sub = tx("pill.show");
  }
  pill.hidden = false;
  document.body.classList.add("has-upload-pill");
  pill.dataset.state = st;
  // Only change the icon when the state changes, otherwise the spinner's animation keeps restarting.
  const iconBox = $("upload-pill-icon");
  if (iconBox.dataset.kind !== st) {
    iconBox.dataset.kind = st;
    iconBox.replaceChildren(st === "progress" ? el("span", { class: "spinner", "aria-hidden": "true" }) : icon(st === "done" ? "check" : st === "waiting" ? "pencil" : "alert"));
  }
  $("upload-pill-title").textContent = title;
  $("upload-pill-sub").textContent = sub;
  $("upload-pill-fill").style.width = `${st === "progress" ? Math.floor((loaded / totalSize) * 100) : 100}%`;
  pill.setAttribute("aria-label", `${title}. ${sub}. ${tx("pill.open")}`);
  clearTimeout(pillDoneTimer);
  // Done and hidden in the background -> hide the pill after a while (nothing is waiting for the user).
  if (st === "done") pillDoneTimer = setTimeout(() => { if (up.minimized && up.items.every((i) => i.state === "done")) resetUpload(); }, 4000);
}

$("upload-pill").addEventListener("click", restoreUpload);
// In the sidebar above the profile; on mobile (panel hidden) it stays at the bottom edge.
{
  const pill = $("upload-pill");
  const home = pill.parentElement;
  const anchor = pill.nextElementSibling;
  const mq = window.matchMedia("(max-width: 900px)");
  const place = () => { if (mq.matches) document.body.append(pill); else home.insertBefore(pill, anchor); };
  mq.addEventListener("change", place);
  place();
}
let pillDoneTimer = 0;
// No animated GIF is made while the preview is playing (see gif.js), unless saving is waiting for it right now.
const gifShouldPause = () => !upTrim.video.paused && !up.items.some((i) => i.state === "saving");
window.addEventListener("beforeunload", (e) => {
  if (uploadsRunning() || up.items.some((i) => i.clipId && i.state !== "done")) { e.preventDefault(); e.returnValue = ""; }
});
