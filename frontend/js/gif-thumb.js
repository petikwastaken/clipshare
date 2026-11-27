// Clipshare SPA – gif-thumb.js
// Animované náhledy (GIF) v kartách:
//  • načte se jen PRVNÍ SNÍMEK: stáhne se začátek souboru, po konci prvního
//    snímku se stahování přeruší a z těch bajtů vznikne jednosnímkový GIF,
//  • celý GIF se stáhne a přehrává až po najetí myší (nebo zaostření klávesnicí),
//  • po odjetí se vrátí statický snímek; s „omezit pohyb“ se nikdy nepřehrává.
// Náš kodér (gif.js) píše první snímek vždy celý, takže stačí začátek souboru.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

const gifFirstFrames = new Map(); // cesta URL → Promise<objectURL | null> (presigned URL se mění, cesta ne)
const gifStills = new Map();      // cesta URL → objectURL už načteného prvního snímku (pro okamžité zobrazení)
const gifHoverOk = () => !matchMedia("(prefers-reduced-motion: reduce)").matches;
// Lokální GIFy (blob: URL z nahrávání / úprav) koncovku nemají → evidujeme je zvlášť.
const gifBlobUrls = new Set();

// Vytvoří objectURL a u GIFu si ho zapamatuje (aby se i lokální náhled animoval jen při najetí).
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

// Konec prvního snímku v bajtech `b` (délka `len`): číslo, -1 = ještě nedorazil, -2 = není GIF.
function gifFirstFrameEnd(b, len) {
  if (len < 13) return -1;
  if (b[0] !== 0x47 || b[1] !== 0x49 || b[2] !== 0x46) return -2;
  let p = 13;
  if (b[10] & 0x80) p += 3 * (1 << ((b[10] & 7) + 1)); // globální paleta
  const skipBlocks = () => { // pod-bloky až po nulový terminátor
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
    if (t === 0x21) { // rozšíření
      if (p + 1 > len) return -1;
      p++;            // label
      if (!skipBlocks()) return -1;
    } else if (t === 0x2c) { // obrázek
      if (p + 9 > len) return -1;
      const flags = b[p + 8];
      p += 9;
      if (flags & 0x80) p += 3 * (1 << ((flags & 7) + 1)); // lokální paleta
      p++;            // minimální velikost kódu
      if (p > len) return -1;
      return skipBlocks() ? p : -1;
    } else return -2;
  }
}

// Stáhne začátek GIFu a vrátí objectURL jednosnímkového GIFu (nebo null).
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
        ctrl.abort(); // zbytek souboru nepotřebujeme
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
      else gifFirstFrames.delete(key); // zkusit znovu příště
    });
  }
  return p;
}

// Načítat až když je náhled blízko okna (šetří stahování u dlouhých seznamů).
const gifVisible = typeof IntersectionObserver === "function"
  ? new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (!e.isIntersecting) continue;
        gifVisible.unobserve(e.target);
        e.target._gifStart?.();
      }
    }, { rootMargin: "400px" })
  : null;

// img: prvek náhledu (bez src), url: GIF, hoverEl: prvek, nad kterým se přehrává.
function setupGifThumb(img, url, hoverEl) {
  // objectURL prvního snímku. Když už ho máme (karta se jen překreslila),
  // ukáže se hned, bez čekání na observer, takže náhled neproblikne.
  let still = gifStills.get(gifKey(url)) || null;
  let hovering = false;

  const showStill = () => { if (still) img.src = still; };
  const play = () => {
    if (!gifHoverOk()) return;
    hovering = true;
    if (img.src !== url) img.src = url; // statický snímek zůstane vidět, dokud se GIF nenačte
  };
  const stop = () => { hovering = false; showStill(); };

  hoverEl.addEventListener("mouseenter", play);
  hoverEl.addEventListener("mouseleave", stop);
  hoverEl.addEventListener("focus", () => { if (hoverEl.matches(":focus-visible")) play(); }); // ne po kliknutí myší
  hoverEl.addEventListener("blur", stop);

  if (still) { showStill(); return; }

  // Sleduje se obal (hoverEl): <img> bez src má nulovou velikost a observer by ho nezachytil.
  hoverEl._gifStart = async () => {
    still = await gifFirstFrame(url);
    if (!img.isConnected) return;
    if (still) showStill();
    else img.src = url; // bez CORS na úložišti → alespoň ukázat (animovaně)
    if (hovering) play();
  };

  if (gifVisible) { gifVisible.unobserve(hoverEl); gifVisible.observe(hoverEl); }
  else hoverEl._gifStart();
}
