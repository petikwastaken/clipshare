// Clipshare SPA: gif.js
// Animated clip thumbnail: a part of the video -> GIF right in the browser (no libraries).
//  • 5 s part, starts 10 s before the end (short videos: from the middle),
//  • at most 640 px on the longer side (below 720p), target ≤ 500 kB,
//  • resolution and fps are found by halving: it takes the best setting that fits.
//
// Speed:
//  • frames are collected while the video plays (requestVideoFrameCallback, 3x faster),
//    seeking frame by frame is only a fallback,
//  • we hit the limit with ~4 test encodings (halving), not by trying everything,
//  • an encoding that goes over the limit stops right away.
//
// Size (quality at the same size):
//  • one shared palette (median cut), unchanged pixels are transparent
//    and the frame is cropped to the changed area,
//  • "lossy" LZW: when the exact next pixel isn't in the dictionary but an almost identical
//    color is, it takes that one -> longer matches, much smaller file.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

const GIF_MAX_BYTES = 500 * 1024;
const GIF_SEGMENT_S = 5;
const GIF_FROM_END_S = 10;
const GIF_CAPTURE_FPS = 15;
const GIF_MAX_SIDE = 640;
const GIF_PLAYBACK_RATE = 3;
const GIF_TOL = 9;      // a pixel isn't redrawn when its color differs only by this much (≈ difference in one channel)
const GIF_LOSSY = 14;   // replace a color with a similar one when it makes the match in the LZW dictionary longer
const GIF_NEAR = 6;     // how many similar colors to try
// From the best quality; the first one that fits the limit is picked.
const GIF_CONFIGS = [
  [640, 15], [576, 15], [512, 15], [480, 12], [448, 12], [416, 12], [384, 12], [352, 10], [320, 10],
  [288, 10], [256, 8], [224, 8], [192, 8], [160, 6],
];

// Default part: 5 s starting 10 s before the end.
function gifSegment(duration) {
  if (!(duration > 0)) return [0, GIF_SEGMENT_S];
  if (duration <= GIF_SEGMENT_S) return [0, duration];
  const start = duration >= GIF_FROM_END_S + 0.5 ? duration - GIF_FROM_END_S : Math.max(0, duration / 2 - GIF_SEGMENT_S / 2);
  return [start, Math.min(duration, start + GIF_SEGMENT_S)];
}

// Give control back to the browser (the UI doesn't freeze). MessageChannel isn't throttled like setTimeout.
const gifChannel = typeof MessageChannel === "function" ? new MessageChannel() : null;
const gifTick = () => new Promise((resolve) => {
  if (!gifChannel) { setTimeout(resolve, 0); return; }
  gifChannel.port1.onmessage = () => resolve();
  gifChannel.port2.postMessage(0);
});
// While the user plays a video, the GIF isn't computed (playback would stutter). gifShouldPause() comes from upload.js.
async function gifYield() {
  while (typeof gifShouldPause === "function" && gifShouldPause()) await new Promise((r) => setTimeout(r, 250));
  await gifTick();
}
const gifAbort = () => new DOMException("Aborted", "AbortError");

// ---- Capturing frames ----------------------------------------------------
function gifSeek(v, t) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error(tx("gif.err.seek"))), 6000);
    v.addEventListener("seeked", () => { clearTimeout(timer); resolve(); }, { once: true });
    v.currentTime = t;
  });
}

// Fast way: the video plays and frames are taken every time one is shown.
function gifCapturePlayback(v, a, b, count, grab, signal, onProgress) {
  return new Promise((resolve, reject) => {
    const frames = new Array(count);
    let i = 0;
    let lastCb = performance.now();
    let done = false;
    const finish = (err) => {
      if (done) return;
      done = true;
      clearInterval(watchdog);
      v.pause();
      if (err) reject(err);
      else resolve(frames);
    };
    const watchdog = setInterval(() => {
      if (signal?.aborted) finish(gifAbort());
      else if (performance.now() - lastCb > 4000) finish(new Error(tx("gif.err.stuck")));
    }, 250);
    const onFrame = (_now, meta) => {
      if (done) return;
      lastCb = performance.now();
      const mt = meta.mediaTime;
      try {
        let img = null;
        while (i < count && mt >= a + i / GIF_CAPTURE_FPS - 0.001) {
          if (!img) img = grab();   // throws SecurityError when the URL doesn't allow CORS
          frames[i++] = img;
        }
        onProgress?.(i / count);
        if (i >= count) return finish();
        if (mt >= b + 0.5 || v.ended) { // the video ended earlier -> the remaining targets get the last frame
          if (!img) img = grab();
          while (i < count) frames[i++] = img;
          return finish();
        }
      } catch (e) { return finish(e); }
      v.requestVideoFrameCallback(onFrame);
    };
    try {
      v.playbackRate = GIF_PLAYBACK_RATE;
      v.requestVideoFrameCallback(onFrame);
      v.play().catch((e) => finish(e));
    } catch (e) { finish(e); }
  });
}

// source: File/Blob (upload) or URL (clip editing; has to allow CORS GET).
async function captureGifFrames(source, { start = null, length = GIF_SEGMENT_S, duration = null, signal, onProgress } = {}) {
  const isBlob = source instanceof Blob;
  const url = isBlob ? URL.createObjectURL(source) : source;
  const v = document.createElement("video");
  if (!isBlob) v.crossOrigin = "anonymous";
  v.muted = true;
  v.playsInline = true;
  v.preload = "auto";
  const cleanup = () => { v.pause(); v.removeAttribute("src"); v.load(); if (isBlob) URL.revokeObjectURL(url); };
  try {
    await new Promise((resolve, reject) => {
      const t = setTimeout(() => reject(new Error(tx("video.err.load"))), 20000);
      v.addEventListener("loadeddata", () => { clearTimeout(t); resolve(); }, { once: true });
      v.addEventListener("error", () => { clearTimeout(t); reject(new Error(tx("video.err.load"))); }, { once: true });
      v.src = url;
    });
    const dur = isFinite(v.duration) && v.duration > 0 ? v.duration : duration;
    let [a, b] = start == null ? gifSegment(dur) : [start, start + length];
    if (dur > 0) { b = Math.min(b, dur - 0.05); a = Math.max(0, Math.min(a, b - 0.5)); }
    if (!(b > a)) throw new Error(tx("gif.err.short"));

    const w0 = v.videoWidth;
    const h0 = v.videoHeight;
    if (!w0 || !h0) throw new Error(tx("gif.err.noVideo"));
    const scale = Math.min(1, GIF_MAX_SIDE / Math.max(w0, h0));
    const cw = Math.max(2, Math.round(w0 * scale));
    const ch = Math.max(2, Math.round(h0 * scale));
    const canvas = document.createElement("canvas");
    canvas.width = cw;
    canvas.height = ch;
    const ctx = canvas.getContext("2d", { willReadFrequently: true });
    ctx.imageSmoothingQuality = "high";
    const grab = () => { ctx.drawImage(v, 0, 0, cw, ch); return ctx.getImageData(0, 0, cw, ch); };
    const count = Math.max(1, Math.round((b - a) * GIF_CAPTURE_FPS));

    let frames = null;
    if (typeof v.requestVideoFrameCallback === "function") {
      try {
        await gifSeek(v, a);
        frames = await gifCapturePlayback(v, a, b, count, grab, signal, onProgress);
      } catch (err) {
        if (err?.name === "AbortError" || err?.name === "SecurityError") throw err;
        frames = null; // fallback: frame by frame
      }
    }
    if (!frames) {
      frames = [];
      for (let i = 0; i < count; i++) {
        if (signal?.aborted) throw gifAbort();
        await gifSeek(v, a + i / GIF_CAPTURE_FPS);
        frames.push(grab());
        onProgress?.((i + 1) / count);
      }
    }
    return { frames, width: cw, height: ch, start: a, end: b };
  } finally {
    cleanup();
  }
}

// ---- Palette: median cut over a 15-bit histogram ---------------------------
function gifPalette(frameList, maxColors = 255) {
  const hist = new Uint32Array(32768);
  for (const f of new Set(frameList)) {
    const d = f.data;
    for (let p = 0; p < d.length; p += 16) { // every fourth pixel is enough
      hist[((d[p] >> 3) << 10) | ((d[p + 1] >> 3) << 5) | (d[p + 2] >> 3)]++;
    }
  }
  let n = 0;
  for (let k = 0; k < 32768; k++) if (hist[k]) n++;
  const keys = new Int32Array(n);
  n = 0;
  for (let k = 0; k < 32768; k++) if (hist[k]) keys[n++] = k;

  const ch = (k, c) => (c === 0 ? (k >> 10) & 31 : c === 1 ? (k >> 5) & 31 : k & 31);
  const makeBox = (lo, hi) => {
    const min = [31, 31, 31];
    const max = [0, 0, 0];
    let count = 0;
    for (let i = lo; i < hi; i++) {
      const k = keys[i];
      for (let c = 0; c < 3; c++) { const v = ch(k, c); if (v < min[c]) min[c] = v; if (v > max[c]) max[c] = v; }
      count += hist[k];
    }
    const ranges = [max[0] - min[0], max[1] - min[1], max[2] - min[2]];
    const axis = ranges.indexOf(Math.max(...ranges));
    return { lo, hi, count, axis, range: ranges[axis] };
  };

  const boxes = [makeBox(0, n)];
  while (boxes.length < maxColors) {
    let best = -1;
    let bestScore = 0;
    boxes.forEach((bx, i) => {
      const score = bx.range * Math.sqrt(bx.count);
      if (bx.hi - bx.lo > 1 && bx.range > 0 && score > bestScore) { bestScore = score; best = i; }
    });
    if (best < 0) break;
    const bx = boxes[best];
    const axis = bx.axis;
    keys.subarray(bx.lo, bx.hi).sort((p, q) => ch(p, axis) - ch(q, axis));
    let acc = 0;
    let mid = bx.lo + 1;
    for (let i = bx.lo; i < bx.hi - 1; i++) {
      acc += hist[keys[i]];
      if (acc >= bx.count / 2) { mid = i + 1; break; }
      mid = i + 2;
    }
    mid = Math.min(Math.max(mid, bx.lo + 1), bx.hi - 1);
    boxes.splice(best, 1, makeBox(bx.lo, mid), makeBox(mid, bx.hi));
  }

  const pal = new Uint8Array(256 * 3);
  boxes.forEach((bx, i) => {
    let r = 0, g = 0, b = 0;
    for (let j = bx.lo; j < bx.hi; j++) {
      const k = keys[j];
      const w = hist[k];
      r += (((k >> 10) & 31) << 3 | 4) * w;
      g += (((k >> 5) & 31) << 3 | 4) * w;
      b += ((k & 31) << 3 | 4) * w;
    }
    const w = bx.count || 1;
    pal[i * 3] = Math.round(r / w);
    pal[i * 3 + 1] = Math.round(g / w);
    pal[i * 3 + 2] = Math.round(b / w);
  });
  return { pal, size: Math.max(1, boxes.length) };
}

// Color distance (weights ≈ perception; the weights add up to 9, so threshold = 9 · difference²).
const gifDist = (pal, i, r, g, b) => {
  const dr = pal[i * 3] - r, dg = pal[i * 3 + 1] - g, db = pal[i * 3 + 2] - b;
  return 2 * dr * dr + 4 * dg * dg + 3 * db * db;
};

// For every color a list of similar ones (most similar first), for the lossy LZW.
function gifNearLists(pal, colors, lossy) {
  const limit = 9 * lossy * lossy;
  const list = new Uint8Array(256 * GIF_NEAR);
  const cnt = new Uint8Array(256);
  for (let i = 0; i < colors; i++) {
    const found = [];
    for (let j = 0; j < colors; j++) {
      if (j === i) continue;
      const d = gifDist(pal, j, pal[i * 3], pal[i * 3 + 1], pal[i * 3 + 2]);
      if (d <= limit) found.push([d, j]);
    }
    found.sort((x, y) => x[0] - y[0]);
    cnt[i] = Math.min(GIF_NEAR, found.length);
    for (let k = 0; k < cnt[i]; k++) list[i * GIF_NEAR + k] = found[k][1];
  }
  return { list, cnt };
}

// ---- Writing the GIF ---------------------------------------------------------
class GifBytes {
  constructor(cap = 1 << 20) { this.buf = new Uint8Array(cap); this.pos = 0; }
  byte(b) {
    if (this.pos >= this.buf.length) { const nb = new Uint8Array(this.buf.length * 2); nb.set(this.buf); this.buf = nb; }
    this.buf[this.pos++] = b;
  }
  u16(v) { this.byte(v & 0xff); this.byte((v >> 8) & 0xff); }
  str(s) { for (let i = 0; i < s.length; i++) this.byte(s.charCodeAt(i)); }
  bytes(arr) { for (let i = 0; i < arr.length; i++) this.byte(arr[i]); }
}

// LZW (min. code size 8) with sub-blocks of 255 B.
// Lossy: when there's no match in the dictionary, it tries similar colors (near) and overwrites idx.
const lzwCodes = new Int32Array(1 << 20);
const lzwGen = new Int32Array(1 << 20);
let lzwGeneration = 0;
function gifLzw(out, idx, near) {
  const minCodeSize = 8;
  const clearCode = 1 << minCodeSize;
  const eoi = clearCode + 1;
  out.byte(minCodeSize);
  let block = out.pos;
  out.byte(0);
  let cur = 0;
  let shift = 0;
  let codeSize = minCodeSize + 1;
  let next = eoi + 1;
  let gen = ++lzwGeneration;
  const emit = (code) => {
    cur |= code << shift;
    shift += codeSize;
    while (shift >= 8) {
      out.byte(cur & 0xff);
      cur >>>= 8;
      shift -= 8;
      if (out.pos === block + 256) { out.buf[block] = 255; block = out.pos; out.byte(0); }
    }
  };
  emit(clearCode);
  let prefix = idx[0];
  for (let i = 1; i < idx.length; i++) {
    let k = idx[i];
    let key = (prefix << 8) | k;
    if (lzwGen[key] !== gen && near) {
      const n = near.cnt[k];
      for (let c = 0; c < n; c++) {
        const alt = near.list[k * GIF_NEAR + c];
        const key2 = (prefix << 8) | alt;
        if (lzwGen[key2] === gen) { k = alt; key = key2; idx[i] = alt; break; }
      }
    }
    if (lzwGen[key] === gen) { prefix = lzwCodes[key]; continue; }
    emit(prefix);
    if (next === 4096) {
      emit(clearCode);
      next = eoi + 1;
      codeSize = minCodeSize + 1;
      gen = ++lzwGeneration;
    } else {
      if (next >= (1 << codeSize)) codeSize++;
      lzwGen[key] = gen;
      lzwCodes[key] = next++;
    }
    prefix = k;
  }
  emit(prefix);
  emit(eoi);
  if (shift > 0) {
    out.byte(cur & 0xff);
    if (out.pos === block + 256) { out.buf[block] = 255; block = out.pos; out.byte(0); }
  }
  if (out.pos === block + 1) out.buf[block] = 0; // empty block = end
  else { out.buf[block] = out.pos - block - 1; out.byte(0); }
}

// Encodes frames (ImageData of the same size) into a GIF. Returns a Blob,
// or null when the result goes over maxBytes (the encoding stops right away).
async function encodeGif(frameList, width, height, fps, maxBytes = Infinity, signal, { tol = GIF_TOL, lossy = GIF_LOSSY } = {}) {
  const { pal, size: colors } = gifPalette(frameList);
  const near = lossy > 0 ? gifNearLists(pal, colors, lossy) : null;
  const TRANSPARENT = 255;
  const lookup = new Int16Array(32768).fill(-1);
  const nearest = (key) => {
    let v = lookup[key];
    if (v >= 0) return v;
    const r = ((key >> 10) & 31) << 3 | 4;
    const g = ((key >> 5) & 31) << 3 | 4;
    const b = (key & 31) << 3 | 4;
    let best = 0;
    let bestD = Infinity;
    for (let i = 0; i < colors; i++) {
      const d = gifDist(pal, i, r, g, b);
      if (d < bestD) { bestD = d; best = i; }
    }
    lookup[key] = best;
    return best;
  };
  const SAME = 9 * tol * tol;

  const out = new GifBytes();
  out.str("GIF89a");
  out.u16(width);
  out.u16(height);
  out.byte(0xf7); // global palette, 8 bits
  out.byte(0);
  out.byte(0);
  out.bytes(pal);
  // infinite loop
  out.byte(0x21); out.byte(0xff); out.byte(11); out.str("NETSCAPE2.0"); out.byte(3); out.byte(1); out.u16(0); out.byte(0);

  const n = width * height;
  const shown = new Uint8Array(n);   // index of the color that is really visible now
  const curr = new Uint8Array(n);
  const delayFor = (k) => Math.round(((k + 1) * 100) / fps) - Math.round((k * 100) / fps);
  let lastDelayPos = 0;
  let lastDelay = 0;

  for (let f = 0; f < frameList.length; f++) {
    if (signal?.aborted) throw gifAbort();
    const d = frameList[f].data;
    const delay = delayFor(f);
    let x0 = 0, y0 = 0, w = width, h = height, idx;

    if (f === 0) {
      for (let p = 0, q = 0; p < n; p++, q += 4) curr[p] = nearest(((d[q] >> 3) << 10) | ((d[q + 1] >> 3) << 5) | (d[q + 2] >> 3));
      idx = curr.slice();
    } else {
      // changed area: a pixel that is further than `tol` from the shown color
      let minX = width, minY = height, maxX = -1, maxY = -1;
      for (let y = 0, p = 0; y < height; y++) {
        for (let x = 0; x < width; x++, p++) {
          const q = p * 4;
          const s = shown[p];
          const dr = d[q] - pal[s * 3], dg = d[q + 1] - pal[s * 3 + 1], db = d[q + 2] - pal[s * 3 + 2];
          if (2 * dr * dr + 4 * dg * dg + 3 * db * db <= SAME) { curr[p] = TRANSPARENT; continue; }
          const c = nearest(((d[q] >> 3) << 10) | ((d[q + 1] >> 3) << 5) | (d[q + 2] >> 3));
          if (c === s) { curr[p] = TRANSPARENT; continue; }
          curr[p] = c;
          if (x < minX) minX = x;
          if (x > maxX) maxX = x;
          if (y < minY) minY = y;
          if (y > maxY) maxY = y;
        }
      }
      if (maxX < 0) { // no change -> make the previous frame longer
        lastDelay += delay;
        out.buf[lastDelayPos] = lastDelay & 0xff;
        out.buf[lastDelayPos + 1] = (lastDelay >> 8) & 0xff;
        continue;
      }
      x0 = minX; y0 = minY; w = maxX - minX + 1; h = maxY - minY + 1;
      idx = new Uint8Array(w * h);
      for (let y = 0; y < h; y++) idx.set(curr.subarray((y0 + y) * width + x0, (y0 + y) * width + x0 + w), y * w);
    }

    out.byte(0x21); out.byte(0xf9); out.byte(4);
    out.byte((1 << 2) | (f > 0 ? 1 : 0)); // disposal: keep, (transparency)
    lastDelayPos = out.pos;
    lastDelay = Math.max(2, delay);
    out.u16(lastDelay);
    out.byte(TRANSPARENT);
    out.byte(0);
    out.byte(0x2c);
    out.u16(x0); out.u16(y0); out.u16(w); out.u16(h);
    out.byte(0);
    gifLzw(out, idx, near);
    // lossy LZW could have changed colors -> `shown` has to match what is really visible
    for (let y = 0; y < h; y++) {
      const row = (y0 + y) * width + x0;
      for (let x = 0; x < w; x++) {
        const c = idx[y * w + x];
        if (c !== TRANSPARENT) shown[row + x] = c;
      }
    }
    if (out.pos > maxBytes) return null;
    await gifYield();
  }
  out.byte(0x3b);
  if (out.pos > maxBytes) return null;
  return new Blob([out.buf.subarray(0, out.pos)], { type: "image/gif" });
}

// Scales frames to the longer side `side` and picks them for the given fps.
async function gifScaleFrames(cap, side, fps) {
  const scale = Math.min(1, side / Math.max(cap.width, cap.height));
  const w = Math.max(2, Math.round(cap.width * scale));
  const h = Math.max(2, Math.round(cap.height * scale));
  const count = Math.max(1, Math.round((cap.frames.length / GIF_CAPTURE_FPS) * fps));
  const pick = Array.from({ length: count }, (_, k) => cap.frames[Math.min(cap.frames.length - 1, Math.round((k * GIF_CAPTURE_FPS) / fps))]);
  if (w === cap.width && h === cap.height) return { frames: pick, w, h };
  const src = document.createElement("canvas");
  src.width = cap.width;
  src.height = cap.height;
  const sctx = src.getContext("2d");
  const dst = document.createElement("canvas");
  dst.width = w;
  dst.height = h;
  const dctx = dst.getContext("2d", { willReadFrequently: true });
  dctx.imageSmoothingQuality = "high";
  const cache = new Map(); // frames repeat (the same one captured more times) -> scale once
  const frames = [];
  for (const f of pick) {
    let r = cache.get(f);
    if (!r) {
      sctx.putImageData(f, 0, 0);
      dctx.drawImage(src, 0, 0, w, h);
      r = dctx.getImageData(0, 0, w, h);
      cache.set(f, r);
      if (cache.size % 5 === 0) await gifYield();
    }
    frames.push(r);
  }
  return { frames, w, h };
}

// Main function: video -> GIF Blob (≤ maxBytes), or null when it doesn't fit.
// The best setting from GIF_CONFIGS that fits is found by halving.
// Only throws on a video reading error / when cancelled.
async function makeVideoGif(source, { start = null, duration = null, maxBytes = GIF_MAX_BYTES, signal, onProgress } = {}) {
  const cap = await captureGifFrames(source, {
    start, duration, signal,
    onProgress: (p) => onProgress?.(p * 0.5),
  });
  const capSide = Math.max(cap.width, cap.height);
  const ladder = [];
  for (const [side, fps] of GIF_CONFIGS) {
    const s = Math.min(side, capSide); // we don't enlarge a small video
    if (!ladder.some((l) => l[0] === s && l[1] === fps)) ladder.push([s, fps]);
  }
  let lo = 0;
  let hi = ladder.length - 1;
  let best = null;
  let trials = 0;
  while (lo <= hi) {
    if (signal?.aborted) throw gifAbort();
    const mid = (lo + hi) >> 1;
    const [side, fps] = ladder[mid];
    const { frames, w, h } = await gifScaleFrames(cap, side, fps);
    const blob = await encodeGif(frames, w, h, fps, maxBytes, signal);
    trials++;
    onProgress?.(0.5 + 0.5 * Math.min(1, trials / Math.ceil(Math.log2(ladder.length + 1))));
    if (blob) { best = Object.assign(blob, { gifInfo: { width: w, height: h, fps, start: cap.start, end: cap.end } }); hi = mid - 1; }
    else lo = mid + 1;
  }
  onProgress?.(1);
  return best;
}
