// Clipshare SPA: gif-thumb.js
// Animated thumbnails (GIF) in cards:
//  • only the FIRST FRAME is loaded: the beginning of the file is downloaded, after the end
//    of the first frame the download stops and those bytes become a one-frame GIF,
//  • the whole GIF is downloaded and played only on hover (or keyboard focus),
//  • when the mouse leaves, the still frame comes back; with "reduce motion" it never plays.
// Our encoder (gif.js) always writes the whole first frame, so the beginning of the file is enough.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

const gifFirstFrames = new Map(); // URL path -> Promise<objectURL | null> (the presigned URL changes, the path doesn't)
const gifStills = new Map();      // URL path -> objectURL of an already loaded first frame (to show it right away)
const gifHoverOk = () => !matchMedia("(prefers-reduced-motion: reduce)").matches;
// Local GIFs (blob: URLs from upload / editing) have no extension -> we keep track of them separately.
const gifBlobUrls = new Set();

// Creates an objectURL and remembers it for a GIF (so a local thumbnail also animates only on hover).
function blobUrl(blob) {
  const u = URL.createObjectURL(blob);
  if (blob?.type === "image/gif") gifBlobUrls.add(u);
  return u;
}

function isGifUrl(u) {
  if (!u) return false;
  if (gifBlobUrls.has(u)) return true;
  try { return /\.gif$/i.test(new URL(u, location.href).pathname); } catch { return false; }
}

// End of the first frame in bytes `b` (length `len`): a number, -1 = not here yet, -2 = not a GIF.
function gifFirstFrameEnd(b, len) {
  if (len < 13) return -1;
  if (b[0] !== 0x47 || b[1] !== 0x49 || b[2] !== 0x46) return -2;
  let p = 13;
  if (b[10] & 0x80) p += 3 * (1 << ((b[10] & 7) + 1)); // global palette
  const skipBlocks = () => { // sub-blocks up to the zero terminator
    for (;;) {
      if (p >= len) return false;
      const n = b[p++];
      if (n === 0) return true;
      p += n;
      if (p > len) return false;
    }
  };
  for (;;) {
    if (p >= len) return -1;
    const t = b[p++];
    if (t === 0x21) { // extension
      if (p + 1 > len) return -1;
      p++;            // label
      if (!skipBlocks()) return -1;
    } else if (t === 0x2c) { // image
      if (p + 9 > len) return -1;
      const flags = b[p + 8];
      p += 9;
      if (flags & 0x80) p += 3 * (1 << ((flags & 7) + 1)); // local palette
      p++;            // minimum code size
      if (p > len) return -1;
      return skipBlocks() ? p : -1;
    } else return -2;
  }
}

// Downloads the beginning of a GIF and returns an objectURL of a one-frame GIF (or null).
async function fetchGifFirstFrame(url) {
  const ctrl = new AbortController();
  const timer = setTimeout(() => ctrl.abort(), 20000);
  try {
    const res = await fetch(url, { mode: "cors", credentials: "omit", signal: ctrl.signal });
    if (!res.ok || !res.body) return null;
    const reader = res.body.getReader();
    let buf = new Uint8Array(64 * 1024);
    let len = 0;
    for (;;) {
      const { done, value } = await reader.read();
      if (value) {
        if (len + value.length > buf.length) { const nb = new Uint8Array(Math.max(buf.length * 2, len + value.length)); nb.set(buf.subarray(0, len)); buf = nb; }
        buf.set(value, len);
        len += value.length;
      }
      const end = gifFirstFrameEnd(buf, len);
      if (end === -2) return null;
      if (end > 0) {
        ctrl.abort(); // we don't need the rest of the file
        const one = new Uint8Array(end + 1);
        one.set(buf.subarray(0, end));
        one[end] = 0x3b;
        return URL.createObjectURL(new Blob([one], { type: "image/gif" }));
      }
      if (done) return null;
    }
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

const gifKey = (url) => (url.startsWith("blob:") ? url : new URL(url, location.href).pathname);

function gifFirstFrame(url) {
  const key = gifKey(url);
  let p = gifFirstFrames.get(key);
  if (!p) {
    p = fetchGifFirstFrame(url);
    gifFirstFrames.set(key, p);
    p.then((r) => {
      if (r) gifStills.set(key, r);
      else gifFirstFrames.delete(key); // try again next time
    });
  }
  return p;
}

// Only load when the thumbnail is close to the window (saves downloads in long lists).
const gifVisible = typeof IntersectionObserver === "function"
  ? new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        gifVisible.unobserve(e.target);
        e.target._gifStart?.();
      }
    }, { rootMargin: "400px" })
  : null;

// img: thumbnail element (without src), url: GIF, hoverEl: the element that plays it on hover.
function setupGifThumb(img, url, hoverEl) {
  // objectURL of the first frame. When we already have it (the card was just redrawn),
  // it's shown right away without waiting for the observer, so the thumbnail doesn't flicker.
  let still = gifStills.get(gifKey(url)) || null;
  let hovering = false;

  const showStill = () => { if (still) img.src = still; };
  const play = () => {
    if (!gifHoverOk()) return;
    hovering = true;
    if (img.src !== url) img.src = url; // the still frame stays visible until the GIF loads
  };
  const stop = () => { hovering = false; showStill(); };

  hoverEl.addEventListener("mouseenter", play);
  hoverEl.addEventListener("mouseleave", stop);
  hoverEl.addEventListener("focus", () => { if (hoverEl.matches(":focus-visible")) play(); }); // not after a mouse click
  hoverEl.addEventListener("blur", stop);

  if (still) { showStill(); return; }

  // We observe the wrapper (hoverEl): an <img> without src has zero size and the observer wouldn't catch it.
  hoverEl._gifStart = async () => {
    still = await gifFirstFrame(url);
    if (!img.isConnected) return;
    if (still) showStill();
    else img.src = url; // no CORS on the storage -> at least show it (animated)
    if (hovering) play();
  };

  if (gifVisible) { gifVisible.unobserve(hoverEl); gifVisible.observe(hoverEl); }
  else hoverEl._gifStart();
}
