// Clipshare SPA: multipov.js
// Multi-POV: several clips of the same thing recorded from different views (a "moment").
//  • clip player: Multi-POV button / link to candidates (from /api/clip/info),
//  • multi-POV: all videos at once, one timeline with the audio cut,
//  • editor: time alignment (by hand or by audio), audio cut, picking
//    candidates, "Doesn't belong to this moment", adding another clip, fixing the time.
// Files load in a fixed order (see spa.html) and share one global scope.
//
// Terms:
//   view          = one clip in multi-POV / the editor
//   offset        = where the clip's video starts on the moment's timeline (its second 0, without the trim)
//   audio marks   = the audio cut [{ t, c }]: from time t the audio of clip c plays;
//                   before the first mark (and when clip c isn't recording) the clip
//                   that starts first plays
"use strict";

const MP_SPEEDS = [0.25, 0.5, 1, 1.5, 2];
const MP_MAX_GAP = 20;             // s, same as MOMENT_MAX_GAP_SEC in the backend
const MP_MAX_CLIPS = 12;           // same as MOMENT_MAX_CLIPS in the backend
const MP_FAR = 3600;               // s, a guess further than an hour = wrong date, the clip is put next to the others
const MP_SYNC_NEAR = 10;          // s, a match closer than this to the clip time is trusted more
const MP_SYNC_RANGE = 75;          // s, how far from the current offset the audio alignment searches
const MP_ENV_RATE = 100;           // volume curve samples per second

// ========================================================================
// Helper functions
// ========================================================================
const mpClamp = (v, a, b) => Math.max(a, Math.min(b, v));
const mpFrom = (v) => v.offset + (Number(v.clip.start_time) || 0);
const mpTo = (v) => v.offset + mpEnd(v.clip);
const mpCovers = (v, t) => t >= mpFrom(v) - 1e-6 && t <= mpTo(v) + 1e-6;
// Gap between two clips in seconds (negative = they overlap).
const mpGap = (a, b) => Math.max(mpFrom(a), mpFrom(b)) - Math.min(mpTo(a), mpTo(b));
const mpNear = (a, b) => mpGap(a, b) <= MP_MAX_GAP + 1e-6;
const mpName = (v) => displayName(v.clip.owner);
const mpTitle = (c) => c.title?.trim() || c.filename || tx("clip.untitled");

function mpEnd(clip) {
  const e = Number(clip.end_time);
  return isFinite(e) && clip.end_time != null ? e : Number(clip.duration) || 0;
}
// Gap by the clip times only, for clips that aren't on the timeline yet (Infinity = no time).
function mpClockGap(a, b) {
  const x = mpEstStart(a), y = mpEstStart(b);
  return x == null || y == null ? Infinity : mpGap({ clip: a, offset: x }, { clip: b, offset: y });
}
// Guess of the video start (unix s) from the clip time: clipped_at = end of the video.
function mpEstStart(clip) {
  const end = Date.parse(clip.clipped_at || "");
  const d = Number(clip.duration);
  return isFinite(end) && isFinite(d) ? end / 1000 - d : null;
}
// "+3,4 s" / "−1:05,0"
function mpSigned(sec) {
  const sign = sec < -0.05 ? "−" : "+";
  const a = Math.abs(sec);
  return `${sign}${a < 60 ? a.toFixed(1).replace(".", ",") + " s" : formatTime(a)}`;
}
function mpIcon(name, cls = "icon-sm") { return icon(name, cls); }

// ========================================================================
// Colors from the avatar
// ========================================================================
// 1. the avatar is shrunk to 24×24 and we go through the pixels (transparent ones are skipped),
// 2. every pixel to HSL; weight = saturation × "not too dark/light", gray ones are ignored,
// 3. histogram of hues by 15° (smoothed with the neighbors), strongest bins = candidates,
// 4. saturation and lightness are the same for everyone and muted (nothing glows),
// 5. gray / not loaded avatar -> hue from a hash of the Discord ID.
// In one moment you have to be able to tell people apart: hues closer than 40° -> the next
// candidate from the avatar, otherwise the hue gets rotated a bit.
const mpHueCache = new Map(); // discord_uid -> Promise<number[]>

function mpHashHue(id) {
  let x = 0;
  for (const ch of String(id || "")) x = (x * 31 + ch.charCodeAt(0)) >>> 0;
  return x % 360;
}
const mpHueDist = (a, b) => { const d = Math.abs(a - b) % 360; return Math.min(d, 360 - d); };
const mpTone = (hue) => `hsl(${Math.round(hue)} 42% 62%)`;

function mpHuesFromImage(img, uid) {
  const N = 24;
  const c = document.createElement("canvas");
  c.width = c.height = N;
  const g = c.getContext("2d", { willReadFrequently: true });
  g.drawImage(img, 0, 0, N, N);
  const px = g.getImageData(0, 0, N, N).data; // throws without CORS -> hash
  const bins = new Array(24).fill(0), sums = new Array(24).fill(0);
  let total = 0;
  for (let k = 0; k < px.length; k += 4) {
    if (px[k + 3] < 128) continue;
    const r = px[k] / 255, gg = px[k + 1] / 255, b = px[k + 2] / 255;
    const mx = Math.max(r, gg, b), mn = Math.min(r, gg, b), l = (mx + mn) / 2, d = mx - mn;
    if (d < 0.12) continue; // gray
    const sat = d / (1 - Math.abs(2 * l - 1));
    let hue = mx === r ? ((gg - b) / d) % 6 : mx === gg ? (b - r) / d + 2 : (r - gg) / d + 4;
    hue = (hue * 60 + 360) % 360;
    const w = sat * (1 - Math.abs(2 * l - 1));
    const bin = Math.floor(hue / 15) % 24;
    bins[bin] += w; sums[bin] += w * hue; total += w;
  }
  if (total < 3) return [mpHashHue(uid)];
  const smooth = bins.map((v, k) => v + 0.5 * (bins[(k + 23) % 24] + bins[(k + 1) % 24]));
  return smooth.map((v, k) => ({ v, k })).filter((x) => bins[x.k] > 0)
    .sort((a, b) => b.v - a.v).map((x) => sums[x.k] / bins[x.k]);
}

function mpHues(owner) {
  const uid = owner?.discord_uid || "";
  if (!mpHueCache.has(uid)) {
    mpHueCache.set(uid, new Promise((resolve) => {
      if (!owner?.avatar_url) { resolve([mpHashHue(uid)]); return; }
      const img = new Image();
      img.crossOrigin = "anonymous"; // otherwise pixels can't be read from the canvas
      img.referrerPolicy = "no-referrer";
      const fail = () => resolve([mpHashHue(uid)]);
      const timer = setTimeout(fail, 2500);
      img.onload = () => { clearTimeout(timer); try { resolve(mpHuesFromImage(img, uid)); } catch { fail(); } };
      img.onerror = () => { clearTimeout(timer); fail(); };
      img.src = owner.avatar_url;
    }));
  }
  return mpHueCache.get(uid);
}

// Sets v.color for all views. Every clip has a different hue, even when
// one person has more of them (the second clip gets the next hue from the avatar).
async function mpAssignColors(views) {
  const used = [];
  for (const v of views) {
    const cands = await mpHues(v.clip.owner);
    let hue = cands.find((h) => used.every((u) => mpHueDist(h, u) >= 40));
    if (hue == null) { hue = cands[0]; for (let k = 0; k < 8 && used.some((u) => mpHueDist(hue, u) < 40); k++) hue = (hue + 47) % 360; }
    used.push(hue);
    v.color = mpTone(hue);
  }
}

// ========================================================================
// Data: /api/clip/info and passing it to the lists
// ========================================================================
async function mpFetchInfo(publicId) {
  return api(`/api/clip/info?c=${encodeURIComponent(publicId)}`);
}

// The clip in the lists (cards, library), to fill in the thumbnail etc.
function mpKnownClip(id) {
  return clipLists().flatMap((a) => a || []).find((c) => c.public_id === id) || null;
}

// After a moment changes: the "N POV" badge on the cards of all affected clips.
function mpUpdateCards(ids, moment) {
  const set = new Set(ids);
  forEachClip((c) => {
    if (!set.has(c.public_id)) return false;
    const next = moment ? { id: moment.id, pov_count: moment.pov_count } : null;
    if (JSON.stringify(c.moment ?? null) === JSON.stringify(next)) return false;
    c.moment = next;
    return true;
  });
}

// The "3 POV" badge in the corner of the card thumbnail (called by clipCard in views.js).
function mpCardBadge(clip) {
  const n = clip.moment?.pov_count;
  if (!n || n < 2) return null;
  return el("span", { class: "badge badge-pov", title: tx("mp.badgeTitle", { n }), text: tx("mp.badge", { n }) });
}

// ========================================================================
// Audio cut
// ========================================================================
// Who can be heard at time t: the last mark before t (when that clip is recording
// at that point), otherwise the clip that started first and is running at time t.
function mpAudioAt(t, views, marks) {
  let want = null;
  for (const m of marks) if (m.t <= t + 1e-6) want = m.c;
  const w = want && views.find((v) => v.id === want);
  if (w && mpCovers(w, t)) return w.id;
  let best = null;
  for (const v of views) if (mpCovers(v, t) && (!best || mpFrom(v) < mpFrom(best))) best = v;
  return best ? best.id : null;
}

// Parts of the timeline where no clip is recording: [{ a, b }].
function mpGaps(views) {
  const out = [];
  let end = null;
  for (const v of [...views].sort((x, y) => mpFrom(x) - mpFrom(y))) {
    if (end != null && mpFrom(v) - end > 0.05) out.push({ a: end, b: mpFrom(v) });
    end = Math.max(end ?? -Infinity, mpTo(v));
  }
  return out;
}

// The whole cut as segments [{ a, b, id }].
function mpAudioPlan(views, marks) {
  const cuts = new Set();
  for (const v of views) { cuts.add(mpFrom(v)); cuts.add(mpTo(v)); }
  for (const m of marks) cuts.add(m.t);
  const ts = [...cuts].sort((x, y) => x - y);
  const out = [];
  for (let k = 0; k < ts.length - 1; k++) {
    const a = ts[k], b = ts[k + 1];
    if (b - a < 1e-6) continue;
    const id = mpAudioAt((a + b) / 2, views, marks);
    if (!id) continue;
    const prev = out[out.length - 1];
    if (prev && prev.id === id && Math.abs(prev.b - a) < 1e-6) prev.b = b;
    else out.push({ a, b, id });
  }
  return out;
}

// A mark that changes nothing is useless.
function mpNormalizeMarks(views, marks) {
  marks.sort((a, b) => a.t - b.t);
  const ids = new Set(views.map((v) => v.id));
  const out = [];
  for (const m of marks) {
    if (!ids.has(m.c)) continue;
    const before = mpAudioAt(m.t - 0.001, views, out);
    const prevMark = out[out.length - 1];
    if ((prevMark ? prevMark.c : before) === m.c) continue;
    out.push(m);
  }
  marks.splice(0, marks.length, ...out);
}

// ========================================================================
// Playing more videos at once
// ========================================================================
// t = time on the moment's timeline. The clock follows the video whose audio can be heard
// (the "main" video plays smoothly without us touching it, so the audio doesn't stutter). The other
// videos catch up with it: a small difference by a slight speed change, a big one
// by a jump. When any of the videos is loading or seeking, ALL of them stop
// (not just the clock) and start again together, so nothing gets out of sync.
function createMpPlayback({ views, audible, marks, onFrame, isActive }) {
  const pb = { t: 0, playing: false, speed: 1, manual: null, audio: null, raf: 0, last: 0, holdSince: 0, holdLoaded: 0, waiting: false, starving: false };
  const isInside = (v, t = pb.t) => {
    const local = t - v.offset;
    return local >= (Number(v.clip.start_time) || 0) - 1e-3 && local <= mpEnd(v.clip) + 1e-3;
  };
  // The real end of the video data. It's usually a bit earlier than the length from the DB (end_time),
  // and play() on a finished video would start it again from the beginning. So
  // a bit before the end of the data we just let the video stand on its last frame.
  const isDone = (v, local) => {
    const vid = v.video;
    return !!vid && (vid.ended || (isFinite(vid.duration) && vid.duration > 0 && local >= vid.duration - 0.05));
  };

  pb.span = () => {
    const vs = views();
    if (!vs.length) return { s: 0, e: 1, len: 1 };
    const s = Math.min(...vs.map(mpFrom)), e = Math.max(...vs.map(mpTo));
    return { s, e, len: Math.max(0.1, e - s) };
  };
  // Audio pinned by hand is valid until the end of the pinned clip.
  pb.releaseManual = () => {
    const m = pb.manual && views().find((v) => v.id === pb.manual);
    if (pb.manual && (!m || pb.t > mpTo(m))) pb.manual = null;
  };
  pb.audioNow = () => pb.manual || mpAudioAt(pb.t, audible(), marks());

  function syncVideo(v, master, hold) {
    const vid = v.video;
    if (!vid) return;
    const start = Number(v.clip.start_time) || 0, end = mpEnd(v.clip);
    const local = pb.t - v.offset;
    const inside = local >= start - 1e-3 && local <= end + 1e-3;
    v.tile?.classList.toggle("is-out", !inside);
    if (v.ph) {
      const txt = inside ? "" : local < start
        ? tx("mp.startsIn", { name: mpName(v), s: (start - local).toFixed(1).replace(".", ",") })
        : tx("mp.ended", { name: mpName(v) });
      if (v.ph.textContent !== txt) v.ph.textContent = txt;
    }
    if (vid.readyState < 1) return;
    // The target is never past the end of the data (otherwise it would seek over and over every frame).
    const dataEnd = isFinite(vid.duration) && vid.duration > 0 ? vid.duration - 0.05 : Infinity;
    const target = mpClamp(local, start, Math.max(start, Math.min(end, dataEnd)));
    // A finished video (isDone) stands on its last frame like when paused.
    if (inside && pb.playing && !hold && !isDone(v, local)) {
      if (vid.paused) vid.play().catch(() => {});
      if (v === master) {
        vid.playbackRate = pb.speed; // main video: don't touch it
      } else {
        const drift = vid.currentTime - target; // > 0 = the video is ahead
        if (Math.abs(drift) > 0.25) { if (!vid.seeking) vid.currentTime = target; vid.playbackRate = pb.speed; }
        else if (Math.abs(drift) > 0.012) vid.playbackRate = pb.speed * (1 - mpClamp(drift * 3, -0.25, 0.25));
        else vid.playbackRate = pb.speed;
      }
    } else {
      // Pause, seeking or waiting for loading: the video stands exactly at the target time.
      if (!vid.paused) vid.pause();
      if (!vid.seeking && Math.abs(vid.currentTime - target) > 0.03) vid.currentTime = target;
    }
    const on = v.id === pb.audio;
    // The volume is shared with the normal player, the clip's own volume is a part of it.
    vid.muted = !on || mainPlayer.video.muted;
    vid.volume = mpClamp((v.volume ?? 100) / 100 * mainPlayer.video.volume, 0, 1);
  }

  // Some video that should be playing now is loading or seeking.
  function buffering() {
    return views().some((v) => {
      const vid = v.video;
      if (!vid || v.failed || !vid.src || !isInside(v) || isDone(v, pb.t - v.offset)) return false;
      return vid.readyState < 3 || vid.seeking;
    });
  }

  // How many seconds the video has loaded ahead of the current spot.
  const ahead = (vid) => {
    const b = vid.buffered;
    for (let i = 0; i < b.length; i++) if (b.start(i) <= vid.currentTime + 0.1 && b.end(i) > vid.currentTime) return b.end(i) - vid.currentTime;
    return 0;
  };
  // Videos that should be playing now and play from the network (not from a downloaded file).
  const streaming = () => views().filter((v) => {
    const vid = v.video;
    return vid && !v.failed && vid.src && !vid.src.startsWith("blob:") && isInside(v) && !isDone(v, pb.t - v.offset);
  });
  // Loaded in total (to see that the loading is moving).
  const loaded = () => streaming().reduce((s, v) => { const b = v.video.buffered; return s + (b.length ? b.end(b.length - 1) : 0); }, 0);

  // Main video = the one that can be heard, when it's really running.
  function masterView() {
    const v = views().find((x) => x.id === pb.audio);
    const vid = v?.video;
    if (!vid || vid.paused || vid.seeking || vid.readyState < 3 || !isInside(v) || isDone(v, pb.t - v.offset)) return null;
    return v;
  }

  function frame(now) {
    pb.raf = 0;
    if (!isActive()) return;
    // Max 0.5 s: when the page freezes (e.g. turning on audio) the clock must not fall behind
    // the videos; but a longer pause (hidden tab) isn't skipped.
    const dt = Math.min(0.5, (now - pb.last) / 1000);
    pb.last = now;
    const sp = pb.span();
    // Waiting for loading: everything stands. Safety check: we stop waiting for a video that
    // hasn't loaded anything for 3 s (nothing was added), otherwise everything would get
    // stuck. Slow loading that still moves is waited for.
    let hold = pb.playing && buffering();
    if (hold) {
      const got = loaded();
      if (!pb.holdSince || got > pb.holdLoaded + 0.01) { pb.holdSince = now; pb.holdLoaded = got; }
      if (now - pb.holdSince > 3000) hold = false;
    } else pb.holdSince = 0;
    pb.waiting = hold;
    // Playback from the network doesn't have enough loaded ahead: downloading whole
    // clips (mpDownload) waits, so the network goes to what the user is watching.
    pb.starving = pb.playing && (hold || streaming().some((v) => v.video.readyState < 3 || ahead(v.video) < 4));
    let master = hold ? null : masterView();
    if (pb.playing && !hold) {
      pb.t += dt * pb.speed;
      // The clock only follows the main video when it agrees with it. When it
      // gets out of sync (audio switch, decoder hiccup), the clock does NOT jump
      // to it (the other videos would get out of sync), the video catches up like
      // the others and only becomes the main one again when it agrees.
      if (master) {
        const mt = master.video.currentTime + master.offset;
        if (Math.abs(mt - pb.t) < 0.04) pb.t = mt;
        else master = null;
      }
      if (pb.t > sp.e) { pb.t = sp.s; pb.manual = null; }
      // A gap where nobody is recording: straight to the start of the next clip.
      const gap = mpGaps(views()).find((g) => pb.t > g.a && pb.t < g.b);
      if (gap) pb.t = gap.b;
    }
    pb.t = mpClamp(pb.t, sp.s, sp.e);
    pb.releaseManual();
    pb.audio = pb.audioNow();
    for (const v of views()) syncVideo(v, master, hold);
    onFrame?.();
    pb.raf = requestAnimationFrame(frame);
  }

  pb.start = () => { if (!pb.raf) { pb.last = performance.now(); pb.raf = requestAnimationFrame(frame); } };
  pb.stop = () => {
    cancelAnimationFrame(pb.raf);
    pb.raf = 0;
    pb.playing = false;
    for (const v of views()) v.video?.pause();
  };
  pb.seek = (t) => { const sp = pb.span(); pb.t = mpClamp(t, sp.s, sp.e); };
  return pb;
}

// ---- Downloading whole videos into memory -------------------------------
// After opening, the videos are downloaded whole (Blob). Then seeking and playback run
// from memory and nothing gets out of sync because of the network. Until then the stream plays.
// The download only starts after the first frame of the stream. When nothing is playing, at full
// speed (more clips at once). During playback only one at a time, and when a playing video
// doesn't have at least 4 s loaded ahead, the download stops: what the user is watching
// right now goes first.
// The audio alignment uses the downloaded data too (it isn't downloaded twice).
// It's freed when the clip player closes (mpReleaseMedia).
const MP_MAX_DOWNLOAD = 600 * 1024 * 1024; // a bigger video isn't downloaded, only streamed
const mpMedia = new Map(); // public_id -> { pct, blob, url, error, promise }
let mpMediaAbort = new AbortController();
const MP_DL_PARALLEL = 3; // how many clips are downloaded at once when nothing is playing
let mpDlActive = 0;
const mpSleep = (ms) => new Promise((r) => setTimeout(r, ms));
// Playback in an open multiclip (viewer or editor).
function mpPlayback() {
  return [mpe, mpv].map((o) => o.dlg?.open && o.pb?.playing ? o.pb : null).filter(Boolean);
}
const mpDlLimit = () => (mpPlayback().length ? 1 : MP_DL_PARALLEL);
const mpDlStalled = () => mpPlayback().some((pb) => pb.starving);
// Can the download run (again)? During playback only after 2 s without a stall,
// so the download doesn't keep stopping and resuming over and over.
let mpDlCalmSince = 0;
function mpDlMayRun() {
  if (!mpPlayback().length) return true;
  if (mpDlStalled()) { mpDlCalmSince = 0; return false; }
  mpDlCalmSince ||= Date.now();
  return Date.now() - mpDlCalmSince > 2000;
}
async function mpDlSlot(signal) {
  while (mpDlActive >= mpDlLimit()) {
    if (signal.aborted) throw new DOMException("aborted", "AbortError");
    await mpSleep(200);
  }
  mpDlActive++;
}
function mpDlDone() { mpDlActive--; }
// Video address: playback and download share it (one request per clip).
// The signed URL from the backend is valid for 5 min, so we only reuse it for 4 min.
const MP_STREAM_REUSE_MS = 4 * 60 * 1000;
const mpStreams = new Map(); // public_id -> { at, promise }

function mpStream(id) {
  const hit = mpStreams.get(id);
  if (hit && Date.now() - hit.at < MP_STREAM_REUSE_MS) return hit.promise;
  const promise = api(`/api/clip/stream?c=${encodeURIComponent(id)}`);
  promise.catch(() => { if (mpStreams.get(id)?.promise === promise) mpStreams.delete(id); }); // error: try again next time
  mpStreams.set(id, { at: Date.now(), promise });
  return promise;
}

function mpDownload(id) {
  let m = mpMedia.get(id);
  if (m && !m.error) return m.promise;
  m = { pct: 0, blob: null, url: null, error: null };
  mpMedia.set(id, m);
  const signal = mpMediaAbort.signal;
  const run = async () => {
    await mpDlSlot(signal);
    try { return await fetchAll(); } finally { mpDlDone(); }
  };
  const aborted = () => new DOMException("aborted", "AbortError");
  // The whole file in pieces. When playback from the network stalls, the download
  // is really cancelled (just not reading isn't enough: the browser would keep downloading
  // the data into its memory) and then continues from the same byte (Range).
  const fetchAll = async () => {
    const parts = [];
    let got = 0, total = 0, type = null, rangeOk = true;
    for (;;) {
      while (!mpDlMayRun()) { if (signal.aborted) throw aborted(); await mpSleep(200); }
      if (signal.aborted) throw aborted();
      const { stream_url: src } = await mpStream(id);
      const ctrl = new AbortController();
      const stop = () => ctrl.abort();
      signal.addEventListener("abort", stop);
      let paused = false;
      try {
        const resume = got > 0 && rangeOk;
        const res = await fetch(src, { signal: ctrl.signal, headers: resume ? { Range: `bytes=${got}-` } : {} });
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        if (resume && res.status !== 206) { parts.length = 0; got = 0; } // the storage doesn't support Range: the whole thing again
        if (!resume) { parts.length = 0; got = 0; }
        const len = Number(res.headers.get("Content-Length")) || 0;
        if (!total && len) total = got + len;
        type ||= res.headers.get("Content-Type");
        if (total > MP_MAX_DOWNLOAD) { ctrl.abort(); throw new Error("too_big"); }
        const reader = res.body.getReader();
        for (;;) {
          if (mpDlStalled()) { paused = true; ctrl.abort(); break; }
          const { done, value } = await reader.read();
          if (done) break;
          parts.push(value);
          got += value.length;
          m.pct = total ? Math.min(0.99, got / total) : 0.5;
          mpMediaChanged();
        }
      } catch (err) {
        if (signal.aborted) throw aborted();
        if (err?.message === "too_big") throw err;
        // Continuing (Range) failed, e.g. CORS: try the whole thing once again.
        if (got > 0 && rangeOk) { rangeOk = false; paused = true; }
        else throw err;
      } finally {
        signal.removeEventListener("abort", stop);
      }
      if (!paused) break;
    }
    m.blob = new Blob(parts, { type: type || "video/mp4" });
    m.url = URL.createObjectURL(m.blob);
    m.pct = 1;
    mpMediaChanged();
    return m;
  };
  m.promise = run().catch((err) => {
    if (err?.name === "AbortError") { if (mpMedia.get(id) === m) mpMedia.delete(id); throw err; }
    m.error = err;
    m.pct = 1;
    mpMediaChanged();
    throw err;
  });
  return m.promise;
}

function mpReleaseMedia() {
  mpMediaAbort.abort();
  mpMediaAbort = new AbortController();
  for (const m of mpMedia.values()) if (m.url) URL.revokeObjectURL(m.url);
  mpMedia.clear();
  mpStreams.clear();
  // The audio (volume curve) is small (~1 KB per second of the clip), that one stays:
  // the next time the editor opens it doesn't have to be downloaded or decoded again.
  for (const [id, a] of mpAudioCache) if (!a.env) mpAudioCache.delete(id);
}

// Video address from the main player: the multiclip uses it too
// (one request to the backend and the browser can take the video from its cache).
function mpSeedStream(id, data) {
  if (data?.stream_url) mpStreams.set(id, { at: Date.now(), promise: Promise.resolve(data) });
}

// Is a multiclip open (viewer or editor)? Then the main player doesn't play.
function mpDialogOpen() {
  return !!(mpe.dlg?.open || mpv.dlg?.open);
}

// Download progress (0-1) for a list of views.
function mpMediaProgress(views) {
  if (!views.length) return 1;
  return views.reduce((s, v) => s + (mpMedia.get(v.id)?.pct ?? 0), 0) / views.length;
}

let mpMediaTimer = 0;
function mpMediaChanged() {
  if (mpMediaTimer) return;
  mpMediaTimer = requestAnimationFrame(() => { mpMediaTimer = 0; mpRenderAutoBtn(); mpRenderBufInfo(); });
}

function mpNewVideo(v) {
  const vid = el("video", { playsinline: true, preload: "auto", muted: true, disablepictureinpicture: true });
  vid.muted = true;
  vid.addEventListener("error", () => {
    if (vid !== v.video) return;
    v.failed = true;
    v.ph.textContent = tx("mp.videoFailed");
    v.tile?.classList.add("is-out");
  });
  return vid;
}

// Switch a view to the downloaded video without a black flash: the new video
// is first loaded and seeked to the same spot outside the page, only then swapped.
function mpSwapToBlob(v, m, stillCurrent) {
  const old = v.video;
  if (!old || !m?.url || old.src === m.url) return;
  if (old.readyState < 1 || old.error) { v.failed = false; old.src = m.url; return; } // the stream didn't show anything
  const nv = mpNewVideo(v);
  nv.addEventListener("loadeddata", () => {
    if (!stillCurrent() || v.video !== old) return;
    nv.addEventListener("seeked", () => {
      if (!stillCurrent() || v.video !== old) return;
      nv.muted = old.muted;
      nv.volume = old.volume;
      // The old video kept playing in the meantime: match its current time again.
      // Seeking in memory takes milliseconds and playback waits for it (all
      // videos at once), so nothing gets out of sync. Playback starts it by itself.
      nv.currentTime = old.currentTime;
      old.replaceWith(nv);
      v.video = nv;
      v.failed = false;
      old.pause();
      old.removeAttribute("src");
      old.load();
    }, { once: true });
    nv.currentTime = old.currentTime;
  }, { once: true });
  nv.src = m.url;
}

// Video of a view: <video> + the text "starts in.../ended" + audio pin.
async function mpAttachVideo(v, token, isCurrent) {
  v.video = mpNewVideo(v);
  v.ph = el("span", { class: "mp-ph" });
  const stillCurrent = () => isCurrent(token);
  const cached = mpMedia.get(v.id);
  if (cached?.url) { v.video.src = cached.url; return; }
  // Full download only after the first frame of the stream (or after 4 s if the stream is stuck).
  let queued = false;
  const queue = () => {
    if (queued || !stillCurrent()) return;
    queued = true;
    mpDownload(v.id).then((m) => { if (stillCurrent()) mpSwapToBlob(v, m, stillCurrent); }).catch(() => {});
  };
  v.video.addEventListener("loadeddata", queue, { once: true });
  setTimeout(queue, 4000);
  try {
    const data = await mpStream(v.id);
    if (!stillCurrent() || v.video.src) return;
    v.video.src = data.stream_url; // stream in the meantime
  } catch (err) {
    if (err.status === 401) return;
    v.failed = true;
    v.ph.textContent = tx("mp.videoFailed");
  }
}

// Multiclip: "Loading videos 45 %" next to the time until all of them are downloaded.
function mpRenderBufInfo() {
  const box = $("mp-view-buf");
  if (!box) return;
  const pct = mpMediaProgress(mpv.views);
  box.hidden = !mpv.dlg?.open || pct >= 1;
  box.textContent = tx("mp.buffering", { pct: Math.round(pct * 100) });
}

function mpTile(v, extra = []) {
  const pin = el("span", { class: "mp-pin", title: tx("mp.pinned") }, mpIcon("pin", "icon-xs"));
  v.tile = el("div", { class: "mp-tile", "data-id": v.id }, [v.video, v.ph, pin, ...extra]);
  return v.tile;
}

// Tile in the editor: the author in the clip's color and the title, which opens the clip in
// a new tab, so nothing you have aligned gets lost. The Activity can't open tabs, so there's
// only the text there.
function mpEditTile(v) {
  const inside = [avatarNode(v.clip.owner, "avatar avatar-sm"), el("span", { text: mpTitle(v.clip) })];
  const title = window.CLIPSHARE_ACTIVITY
    ? el("span", { class: "mp-title is-shown" }, inside)
    : el("a", { class: "mp-title is-shown", href: mpClipUrl(v.id), target: "_blank", rel: "noopener", title: tx("mp.openClipTab"), onclick: (e) => e.stopPropagation() },
      [...inside, mpIcon("arrow-right", "icon-xs")]);
  const tile = mpTile(v, [title]);
  tile.classList.add("is-round");
  tile.style.setProperty("--c", v.color);
  tile.addEventListener("click", () => {
    mpSelect(v.id);
    mpe.pb.manual = mpe.pb.manual === v.id ? null : v.id;
    mpRefreshAlign();
  });
  return tile;
}
function mpClipUrl(id) {
  const u = new URL(location.href);
  u.search = "";
  u.searchParams.set("c", id);
  return u.href;
}

function mpMarkAudioTiles(root, pb) {
  root.querySelectorAll(".mp-tile").forEach((t) => {
    const on = t.dataset.id === pb.audio;
    t.classList.toggle("is-audio", on);
    t.classList.toggle("is-manual", on && pb.manual != null);
  });
}

// Space in the dialog = always play/pause. Otherwise a focused button would get
// pressed by space (it activates on keyup, that's why we block that one too).
function mpSpaceIsPlay(dlg) {
  dlg.addEventListener("keyup", (e) => { if (e.key === " " && e.target.closest("button")) e.preventDefault(); });
}

// The best number of columns so the 16:9 videos fit as big as possible.
function mpFitGrid(box, n) {
  const gap = 4, W = box.clientWidth - 8, H = box.clientHeight - 8;
  if (W <= 0 || H <= 0) return;
  let best = { w: 0 };
  for (let cols = 1; cols <= n; cols++) {
    const rows = Math.ceil(n / cols);
    const w = Math.min((W - gap * (cols - 1)) / cols, (H - gap * (rows - 1)) / rows * 16 / 9);
    if (w > best.w) best = { w };
  }
  box.style.setProperty("--tile-w", `${Math.floor(best.w)}px`);
}

// ========================================================================
// Clip player: Multi-POV button / candidates
// ========================================================================
let mpPlayerInfo = null;   // /api/clip/info of the clip in the player
let mpPlayerSeq = 0;

async function mpPlayerOpened(clip) {
  const seq = ++mpPlayerSeq;
  mpPlayerInfo = null;
  const box = $("player-mp");
  box.hidden = true;
  box.replaceChildren();
  let info;
  try { info = await mpFetchInfo(clip.public_id); } catch { return; }
  if (seq !== mpPlayerSeq || !player.open || playerClip?.public_id !== clip.public_id) return;
  mpPlayerInfo = info;
  // Load the avatar colors ahead of time, so multi-POV / the editor opens right away.
  for (const c of [...(info.moment?.clips || []), ...(info.candidates || [])]) mpHues(c.owner);
  // The badge on the cards can be outdated (someone linked it in the meantime).
  if (info.moment) mpUpdateCards(info.moment.clips.map((c) => c.public_id), { id: info.moment.id, pov_count: info.moment.clips.length });
  else if (clip.moment) mpUpdateCards([clip.public_id], null);
  mpRenderPlayerEntry();
}

function mpPlayerClosed() {
  mpPlayerSeq++;
  mpPlayerInfo = null;
  mpReleaseMedia(); // free the downloaded videos from memory
}

function mpNamesText(names) {
  if (names.length === 1) return tx("mp.whoOne", { name: names[0] });
  const last = names[names.length - 1];
  return tx("mp.whoMany", { names: names.slice(0, -1).join(", "), last });
}

function mpRenderPlayerEntry() {
  const box = $("player-mp");
  const info = mpPlayerInfo;
  const clip = playerClip;
  if (!info || !clip) { box.hidden = true; return; }
  const active = (info.candidates || []).filter((c) => !c.dismissed);
  let node = null;

  if (info.moment) {
    const others = info.moment.clips.filter((c) => c.public_id !== clip.public_id);
    const n = info.moment.clips.length;
    const names = [...new Set(others.map((c) => displayName(c.owner)))];
    const fresh = active.filter((c) => !c.moment_id).length;
    node = el("button", { class: "mp-btn", type: "button", "aria-label": `${tx("mp.btn", { n })}. ${mpNamesText(names)}`, onclick: () => mpOpenView(info, clip) }, [
      mpIcon("multipov", "mp-btn-icon"),
      el("span", { class: "mp-btn-txt" }, [el("strong", { text: tx("mp.btn", { n }) }), el("span", { text: mpNamesText(names) })]),
      fresh ? el("span", { class: "mp-new", title: tx("mp.newCandidates", { n: fresh }), text: `+${fresh}` }) : null,
      // Avatars of people who recorded it too (each person once, at most 4).
      el("span", { class: "mp-avatars", "aria-hidden": "true" },
        [...new Map(others.map((c) => [c.owner?.discord_uid, c.owner])).values()].slice(0, 4).map((o) => avatarNode(o, "avatar"))),
    ]);
  } else if (active.length) {
    const link = (title, text, onclick) => el("button", { class: "divider-link", type: "button", title, onclick },
      el("span", { class: "dl-in" }, [el("span", { class: "dot", "aria-hidden": "true" }), text]));
    const links = [];
    // The clip might belong to an existing multi-POV. When there are more of them, the closest one in time.
    const inMoment = active.filter((c) => c.moment_id).sort((a, b) => mpClockGap(a, info) - mpClockGap(b, info));
    if (inMoment.length) {
      const group = inMoment.filter((c) => c.moment_id === inMoment[0].moment_id);
      const names = [...new Set(group.map((c) => displayName(c.owner)))];
      links.push(link(tx("mp.joinTitle"), tx("mp.join", { names: names.join(", ") }), () => mpOpenEditorJoin(info, clip, group)));
    }
    // A new multi-POV from clips that aren't in any yet. Doesn't touch the existing ones.
    const free = active.length - inMoment.length;
    if (free) links.push(link(tx("mp.candidatesTitle"), tx(inMoment.length ? "mp.candidatesNew" : "mp.candidates", { n: free }), () => mpOpenEditor(info, clip)));
    node = el("div", { class: "mp-links" }, links);
  }
  box.replaceChildren(...(node ? [node] : []));
  box.hidden = !node;
}

// ========================================================================
// Multi-POV (all videos at once)
// ========================================================================
const mpv = { dlg: null, views: [], marks: [], info: null, base: null, token: 0, pb: null };

function mpViewsFromMoment(moment) {
  return moment.clips.map((c) => ({
    id: c.public_id, clip: c, offset: Number(c.offset) || 0, volume: c.volume ?? 100, include: true, member: true,
  }));
}

function mpEnsureViewDialog() {
  if (mpv.dlg) return mpv.dlg;
  const dlg = el("dialog", { id: "mp-view", class: "mp-dialog", "aria-labelledby": "mp-view-title" }, [
    el("div", { class: "mp-head" }, [
      mpIcon("multipov", "mp-head-icon"),
      el("h2", { id: "mp-view-title" }),
      el("span", { class: "mp-count", id: "mp-view-count" }),
      el("span", { class: "spacer" }),
      el("button", { class: "btn btn-ghost btn-sm", type: "button", id: "mp-view-edit" }, [mpIcon("clock"), tx("mp.editAlign")]),
      el("button", { class: "icon-btn", type: "button", id: "mp-view-close", "aria-label": tx("common.close") }, mpIcon("x", "icon")),
    ]),
    // The videos and the controls go fullscreen together.
    el("div", { class: "mp-screen", id: "mp-view-screen" }, [
    el("div", { class: "mp-body", id: "mp-view-body", tabindex: "-1" }),
    el("div", { class: "mp-transport" }, [
      el("button", { class: "icon-btn", type: "button", id: "mp-view-play" }),
      el("span", { class: "mp-time", id: "mp-view-time" }),
      el("span", { class: "mp-buf", id: "mp-view-buf", hidden: true }),
      el("div", { class: "mp-axis", id: "mp-view-axis", role: "slider", tabindex: "0", "aria-label": tx("mp.axis") }),
      el("span", { class: "mp-speed-box" }, [
        el("button", { class: "cp-chip mp-speed-btn", type: "button", id: "mp-view-speed-btn", title: tx("mp.speed"), "aria-haspopup": "true", "aria-expanded": "false" }),
        el("div", { class: "mp-speed", id: "mp-view-speed", role: "group", "aria-label": tx("mp.speed"), hidden: true }),
      ]),
      el("button", { class: "icon-btn", type: "button", id: "mp-view-mute" }),
      el("input", { class: "mp-volume", id: "mp-view-vol", type: "range", min: "0", max: "1", step: "0.05", "aria-label": tx("cp.volume") }),
      el("button", { class: "icon-btn", type: "button", id: "mp-view-fs", "aria-label": tx("mp.fullscreen"), title: tx("mp.fullscreenKey") }, mpIcon("maximize", "icon")),
    ]),
    ]),
    el("div", { class: "mp-keys" }, [
      el("span", {}, [kbd(tx("mp.key.space")), tx("mp.key.play")]),
      el("span", {}, [kbd("←"), kbd("→"), tx("mp.key.seek")]),
      el("span", {}, [kbd("1"), "–", kbd("9"), tx("mp.key.pin")]),
      el("span", {}, [kbd("Shift"), "+", kbd("1"), "–", kbd("9"), tx("mp.key.zoom")]),
      el("span", {}, [kbd("↑"), kbd("↓"), tx("mp.key.volume")]),
      el("span", {}, [kbd("M"), tx("mp.key.mute")]),
      el("span", {}, [kbd("F"), tx("mp.key.fullscreen")]),
      el("span", {}, [kbd("Esc"), tx("mp.key.back")]),
    ]),
  ]);
  document.body.append(dlg);
  mpv.dlg = dlg;
  mpv.pb = createMpPlayback({
    views: () => mpv.views,
    audible: () => mpv.views,
    marks: () => mpv.marks,
    isActive: () => dlg.open,
    onFrame: mpViewFrame,
  });
  $("mp-view-close").addEventListener("click", () => dlg.close());
  $("mp-view-play").addEventListener("click", () => mpViewSetPlaying(!mpv.pb.playing));
  $("mp-view-fs").addEventListener("click", mpViewFullscreen);
  $("mp-view-edit").addEventListener("click", () => {
    const { info, base } = mpv;
    dlg.close();
    mpOpenEditor(info, base);
  });
  $("mp-view-speed").replaceChildren(...MP_SPEEDS.map((s) => el("button", {
    type: "button", "data-v": String(s), text: mpSpeedText(s),
    onclick: () => { mpViewSetSpeed(s); mpSpeedPop(false); $("mp-view-speed-btn").focus(); },
  })));
  $("mp-view-speed-btn").addEventListener("click", () => mpSpeedPop($("mp-view-speed").hidden));
  dlg.addEventListener("pointerdown", (e) => { if (!e.target.closest(".mp-speed-box")) mpSpeedPop(false); });
  $("mp-view-mute").addEventListener("click", mpToggleMute);
  $("mp-view-vol").addEventListener("input", (e) => mpSetVolume(Number(e.target.value)));
  mainPlayer.video.addEventListener("volumechange", mpRenderVolume);
  const axis = $("mp-view-axis");
  const seek = (ev) => {
    const r = axis.getBoundingClientRect(), sp = mpv.pb.span();
    mpv.pb.seek(sp.s + mpClamp((ev.clientX - r.left) / r.width, 0, 1) * sp.len);
  };
  axis.addEventListener("pointerdown", (ev) => { axis.setPointerCapture(ev.pointerId); seek(ev); axis.onpointermove = seek; });
  axis.addEventListener("pointerup", () => { axis.onpointermove = null; });
  dlg.addEventListener("keydown", mpViewKeys);
  // In fullscreen the focus can fall outside the dialog (to <body>), so we
  // catch the shortcuts on the document to keep them working.
  document.addEventListener("keydown", (e) => {
    if (dlg.open && document.fullscreenElement && dlg.contains(document.fullscreenElement) && !dlg.contains(e.target)) mpViewKeys(e);
  });
  const box = $("mp-view-screen");
  box.addEventListener("pointermove", mpViewWake);
  box.addEventListener("keydown", mpViewWake, true);
  // On touch the first tap on hidden controls only shows them (doesn't pin the audio).
  let revealOnly = false;
  box.addEventListener("pointerdown", (e) => {
    revealOnly = e.pointerType === "touch" && box.classList.contains("is-idle");
    mpViewWake();
  }, true);
  box.addEventListener("click", (e) => { if (revealOnly) { revealOnly = false; e.stopPropagation(); e.preventDefault(); } }, true);
  document.addEventListener("fullscreenchange", () => {
    const fs = document.fullscreenElement;
    mpViewFsChanged();
    if (dlg.open && fs && dlg.contains(fs)) $("mp-view-body").focus({ preventScroll: true });
    else if (dlg.open && dlg.contains(document.activeElement) === false) $("mp-view-play").focus({ preventScroll: true });
  });
  mpSpaceIsPlay(dlg);
  // Esc: first shrink an enlarged clip, only then close.
  dlg.addEventListener("cancel", (e) => {
    if (!$("mp-view-speed").hidden) { e.preventDefault(); mpSpeedPop(false); $("mp-view-speed-btn").focus(); return; }
    if (mpv.zoom) { e.preventDefault(); mpViewZoom(null); return; }
    if (box.classList.contains("is-pfs")) { e.preventDefault(); mpViewFullscreen(); }
  });
  dlg.addEventListener("close", () => {
    mpv.token++;
    mpv.zoom = null;
    mpv.pb.stop();
    if (document.fullscreenElement && dlg.contains(document.fullscreenElement)) document.exitFullscreen?.();
    box.classList.remove("is-pfs");
    mpViewFsChanged();
    for (const v of mpv.views) { v.video?.removeAttribute("src"); v.video?.load(); }
    mpv.views = [];
    $("mp-view-body").replaceChildren();
  });
  closeOnBackdrop(dlg, () => dlg.close());
  new ResizeObserver(() => { if (dlg.open) { if (!mpv.zoom) mpFitGrid($("mp-view-body"), mpv.views.length); mpRenderAxis(); } }).observe($("mp-view-body"));
  return dlg;
}

async function mpOpenView(info, base, { t = null } = {}) {
  if (!info?.moment) return;
  const dlg = mpEnsureViewDialog();
  const token = ++mpv.token;
  mpv.info = info;
  mpv.base = base;
  mpv.views = mpViewsFromMoment(info.moment);
  mpv.marks = (info.moment.audio_marks || []).map((m) => ({ t: Number(m.t), c: m.c }));
  await mpAssignColors(mpv.views);
  if (token !== mpv.token) return;

  const baseView = mpv.views.find((v) => v.id === base?.public_id);
  $("mp-view-title").textContent = mpTitle(baseView?.clip || base || mpv.views[0].clip);
  $("mp-view-count").textContent = tx("mp.btn", { n: mpv.views.length });

  const body = $("mp-view-body");
  body.replaceChildren(...mpv.views.map((v) => {
    mpAttachVideo(v, token, (tk) => tk === mpv.token);
    const title = el("button", { class: "mp-title", type: "button", title: tx("mp.openClip"), onclick: (e) => { e.stopPropagation(); mpOpenClipFromView(v); } },
      [avatarNode(v.clip.owner, "avatar avatar-sm"), el("span", { text: mpTitle(v.clip) }), mpIcon("arrow-right", "icon-xs")]);
    // Enlarge: its own button in the corner, clicking the video still switches the audio.
    const zoom = el("button", { class: "mp-zoom", type: "button", onclick: (e) => { e.stopPropagation(); mpViewZoom(mpv.zoom === v.id ? null : v.id); } });
    const tile = mpTile(v, [title, zoom]);
    tile.style.setProperty("--c", v.color);
    tile.addEventListener("click", () => mpViewPin(v.id));
    return tile;
  }));
  mpv.zoom = null;
  mpViewZoom(null);

  // Start where the clip in the player was (the same moment), otherwise at the beginning.
  const pb = mpv.pb;
  pb.manual = null;
  mpViewSetSpeed(1);
  mpSpeedPop(false);
  mpRenderVolume();
  const playerTime = baseView && playerClip?.public_id === baseView.id && isFinite(mainPlayer.video.currentTime) ? mainPlayer.video.currentTime : null;
  pb.t = t ?? (playerTime != null ? baseView.offset + playerTime : pb.span().s);
  mainPlayer.hold(); // even if it's still loading (otherwise it would start by itself later)
  if (!dlg.open) dlg.showModal();
  $("mp-view-play").focus(); // not "Edit time and audio" (space used to open it)
  mpViewSetPlaying(true);
  pb.start();
  requestAnimationFrame(() => { mpFitGrid(body, mpv.views.length); mpRenderAxis(); });
}

// Enlarged clip: big on the left, the others small in a column on the right (clicking
// still switches the audio). null = all the same size.
function mpViewZoom(id) {
  mpv.zoom = id;
  const body = $("mp-view-body");
  body.classList.toggle("is-zoom", !!id);
  body.style.setProperty("--side-n", String(Math.max(1, mpv.views.length - 1)));
  for (const v of mpv.views) {
    const big = v.id === id;
    v.tile?.classList.toggle("is-big", big);
    const z = v.tile?.querySelector(".mp-zoom");
    if (z) {
      z.replaceChildren(mpIcon(big ? "minimize" : "maximize", "icon-sm"));
      z.title = big ? tx("mp.unzoom") : tx("mp.zoom");
      z.setAttribute("aria-label", `${z.title}: ${mpName(v)}`);
    }
  }
  if (!id) requestAnimationFrame(() => mpFitGrid(body, mpv.views.length));
}

function mpOpenClipFromView(v) {
  mpv.dlg.close();
  const known = mpKnownClip(v.id);
  openPlayer(known || { ...v.clip });
}

function mpViewPin(id) {
  const pb = mpv.pb;
  pb.manual = pb.manual === id ? null : id;
  pb.audio = pb.audioNow();
  mpRenderAxis();
}

function mpViewSetPlaying(on) {
  mpv.pb.playing = on;
  const b = $("mp-view-play");
  b.replaceChildren(mpIcon(on ? "pause" : "play", "icon"));
  b.setAttribute("aria-label", on ? tx("mp.pause") : tx("mp.play"));
  mpViewWake();
}

const mpSpeedText = (s) => `${String(s).replace(".", ",")}×`;
function mpViewSetSpeed(s) {
  mpv.pb.speed = s;
  const b = $("mp-view-speed-btn");
  b.textContent = mpSpeedText(s);
  b.classList.toggle("is-changed", s !== 1);
  $("mp-view-speed").querySelectorAll("button").forEach((x) => x.setAttribute("aria-pressed", String(Number(x.dataset.v) === s)));
}
function mpSpeedPop(open) {
  $("mp-view-speed").hidden = !open;
  $("mp-view-speed-btn").setAttribute("aria-expanded", String(open));
}

// The volume is the one of the normal player (it also remembers it), so it's the same everywhere.
function mpSetVolume(v) {
  const vid = mainPlayer.video;
  vid.volume = mpClamp(Math.round(v * 100) / 100, 0, 1);
  vid.muted = vid.volume === 0;
}
function mpToggleMute() {
  const vid = mainPlayer.video;
  if (vid.muted || vid.volume === 0) { vid.muted = false; if (vid.volume === 0) vid.volume = 0.6; }
  else vid.muted = true;
}
function mpRenderVolume() {
  const vid = mainPlayer.video, silent = vid.muted || vid.volume === 0;
  const b = $("mp-view-mute");
  b.replaceChildren(mpIcon(silent ? "volume-x" : "volume", "icon"));
  b.title = silent ? tx("cp.unmuteM") : tx("cp.muteM");
  b.setAttribute("aria-label", b.title);
  $("mp-view-vol").value = String(vid.muted ? 0 : vid.volume);
}

function mpViewFullscreen() {
  const box = $("mp-view-screen");
  if (document.fullscreenElement) { document.exitFullscreen?.(); return; }
  if (document.fullscreenEnabled) { box.requestFullscreen().catch(() => {}); return; }
  // Discord Activity and iPhone can't do fullscreen: at least fill the whole window.
  box.classList.toggle("is-pfs");
  mpViewFsChanged();
}
function mpViewFsChanged() {
  const box = $("mp-view-screen"), on = document.fullscreenElement === box || box.classList.contains("is-pfs");
  box.classList.toggle("is-fs", on);
  const b = $("mp-view-fs");
  b.replaceChildren(mpIcon(on ? "minimize" : "maximize", "icon"));
  b.title = on ? tx("cp.exitFsF") : tx("mp.fullscreenKey");
  b.setAttribute("aria-label", b.title);
  mpViewWake();
}
// Fullscreen: the controls lie over the video and hide after 3 s without moving the mouse,
// the same as in the normal player. They stay while paused.
let mpIdleTimer = 0;
function mpViewWake() {
  const box = $("mp-view-screen"), bar = box.querySelector(".mp-transport");
  clearTimeout(mpIdleTimer);
  box.classList.remove("is-idle");
  if (!box.classList.contains("is-fs") || !mpv.pb.playing) return;
  mpIdleTimer = setTimeout(() => {
    if (bar.matches(":hover") || bar.querySelector(":focus-visible") || !$("mp-view-speed").hidden) mpViewWake();
    else box.classList.add("is-idle");
  }, 3000);
}

let mpLastAxisKey = "";
function mpViewFrame() {
  const pb = mpv.pb, sp = pb.span();
  $("mp-view-time").textContent = `${formatTime(pb.t - sp.s)} / ${formatTime(sp.len)}`;
  const head = $("mp-view-head");
  if (head) head.style.left = `${(pb.t - sp.s) / sp.len * 100}%`;
  $("mp-view-axis").setAttribute("aria-valuetext", formatTime(pb.t - sp.s));
  mpMarkAudioTiles($("mp-view-body"), pb);
  const key = `${pb.manual}|${pb.manual ? Math.round(pb.t * 4) : ""}`;
  if (key !== mpLastAxisKey) { mpLastAxisKey = key; mpRenderAxis(); }
}

// Parts of the timeline by who can be heard. Pinned audio overrides the cut until the end of the clip.
function mpViewPlan() {
  const pb = mpv.pb;
  let plan = mpAudioPlan(mpv.views, mpv.marks);
  const m = pb.manual && mpv.views.find((v) => v.id === pb.manual);
  if (m) {
    const a = Math.min(pb.t, mpTo(m)), b = mpTo(m);
    plan = plan.flatMap((sg) => (sg.b <= a || sg.a >= b ? [sg] : [
      sg.a < a ? { ...sg, b: a } : null, sg.b > b ? { ...sg, a: b } : null,
    ].filter(Boolean)));
    plan.push({ a, b, id: m.id });
    plan.sort((x, y) => x.a - y.a);
  }
  return plan;
}

function mpRenderAxis() {
  const box = $("mp-view-axis");
  if (!box || !mpv.views.length) return;
  const sp = mpv.pb.span();
  const W = box.clientWidth || 600;
  box.replaceChildren(...mpViewPlan().map((sg) => {
    const v = mpv.views.find((x) => x.id === sg.id);
    const w = (sg.b - sg.a) / sp.len;
    const name = mpName(v);
    const seg = el("span", { class: "mp-seg", style: `left:${(sg.a - sp.s) / sp.len * 100}%;width:${w * 100}%;--c:${v.color}`, title: `${name}: ${mpTitle(v.clip)}` });
    if (w * W > name.length * 7 + 14) seg.append(el("span", { text: name }));
    return seg;
  }), ...mpGaps(mpv.views).map((g) => el("span", {
    class: "mp-gap", style: `left:${(g.a - sp.s) / sp.len * 100}%;width:${(g.b - g.a) / sp.len * 100}%`, title: tx("mp.gap", { s: Math.max(1, Math.round(g.b - g.a)) }),
  })), el("span", { class: "mp-playhead", id: "mp-view-head" }));
  mpViewFrameHead();
}
function mpViewFrameHead() {
  const head = $("mp-view-head"), sp = mpv.pb.span();
  if (head) head.style.left = `${(mpv.pb.t - sp.s) / sp.len * 100}%`;
}

function mpViewKeys(e) {
  if (e.target.closest("input:not([type=range]), textarea, select")) return;
  const pb = mpv.pb;
  if (e.key === " " || e.key.toLowerCase() === "k") { e.preventDefault(); mpViewSetPlaying(!pb.playing); return; }
  if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
    e.preventDefault();
    pb.seek(pb.t + (e.key === "ArrowLeft" ? -1 : 1) * (e.shiftKey ? 1 : 5));
    return;
  }
  if (e.key === "ArrowUp" || e.key === "ArrowDown") {
    e.preventDefault();
    const vid = mainPlayer.video;
    mpSetVolume((vid.muted ? 0 : vid.volume) + (e.key === "ArrowUp" ? 0.05 : -0.05));
    return;
  }
  if (e.key.toLowerCase() === "m" && !e.ctrlKey && !e.metaKey) { e.preventDefault(); mpToggleMute(); return; }
  if (e.key.toLowerCase() === "f" && !e.ctrlKey && !e.metaKey) { e.preventDefault(); mpViewFullscreen(); return; }
  // Number = pin the audio, Shift+number = enlarge (e.code, Shift changes the key's character)
  const n = /^Digit([1-9])$/.test(e.code) ? Number(e.code.slice(5)) : Number(e.key);
  if (n >= 1 && n <= mpv.views.length) {
    e.preventDefault();
    const id = mpv.views[n - 1].id;
    if (e.shiftKey) mpViewZoom(mpv.zoom === id ? null : id);
    else mpViewPin(id);
  }
}

// ========================================================================
// Editor: time alignment and audio
// ========================================================================
// Modes:
//   create: the clip isn't in a moment yet, candidates are separate clips
//   join:   the clip isn't in a moment but the candidates are: add it to their moment
//   edit:   the clip is in a moment, candidates are new clips that could belong there
//
// views has all clips. include = the clip is in the multi-POV (has a video and a row on the
// timeline). The rest is only offered in the list below the timeline.
const mpIn = () => mpe.views.filter((v) => v.include);
const mpe = {
  dlg: null, pb: null, token: 0,
  mode: "create", momentId: null, self: null, views: [], marks: [], hidden: [],
  sel: null, undo: [], redo: [], initial: "", scale: null, rows: new Map(),
  busy: false, aligning: false, big: null, flashTimer: 0, autoFlash: null, autoPending: false, autoBase: null,
};

function mpEnsureEditor() {
  if (mpe.dlg) return mpe.dlg;
  const dlg = el("dialog", { id: "mp-edit", class: "mp-dialog mp-edit", "aria-labelledby": "mp-edit-title" }, [
    el("div", { class: "mp-head" }, [
      el("h2", { id: "mp-edit-title" }),
      el("span", { class: "mp-count", id: "mp-edit-count" }),
      el("span", { class: "mp-head-note", id: "mp-edit-note" }),
      el("span", { class: "spacer" }),
      el("button", { class: "icon-btn", type: "button", id: "mp-edit-close", "aria-label": tx("common.close") }, mpIcon("x", "icon")),
    ]),
    el("div", { class: "mp-edit-scroll" }, [
      el("div", { class: "mp-al-tiles", id: "mp-al-tiles" }),
      el("div", { class: "mp-al-ruler", id: "mp-al-ruler", title: tx("mp.seekHere") }),
      el("div", { class: "mp-al-rows", id: "mp-al-rows" }),
      el("div", { class: "mp-al-extra" }, [
        el("details", { class: "mp-hidden mp-more", id: "mp-more", open: true }, [el("summary", { id: "mp-more-sum" }), el("div", { class: "mp-hidden-list", id: "mp-more-list" })]),
        el("details", { class: "mp-hidden", id: "mp-hidden" }, [el("summary", { id: "mp-hidden-sum" }), el("div", { class: "mp-hidden-list", id: "mp-hidden-list" })]),
      ]),
    ]),
    el("div", { class: "mp-al-foot" }, [
      el("button", { class: "btn btn-secondary btn-sm", type: "button", id: "mp-al-play" }),
      el("span", { class: "mp-time", id: "mp-al-time" }),
      el("button", { class: "btn btn-secondary btn-sm", type: "button", id: "mp-al-auto", disabled: true }),
      el("button", { class: "btn btn-ghost btn-sm", type: "button", id: "mp-al-reset", title: tx("mp.resetTitle"), disabled: true }, [mpIcon("refresh"), tx("mp.reset")]),
      el("span", { class: "mp-al-warn", id: "mp-al-warn", hidden: true }),
      el("span", { class: "spacer" }),
      el("button", { class: "btn btn-secondary mp-add-btn", type: "button", id: "mp-al-add", title: tx("mp.addTitle"), "aria-label": tx("mp.addTitle") }, mpIcon("plus", "icon")),
      el("button", { class: "btn btn-primary", type: "button", id: "mp-al-save" }),
    ]),
    el("div", { class: "mp-keys" }, [
      el("span", {}, [kbd(tx("mp.key.space")), tx("mp.key.play")]),
      el("span", {}, [kbd("←"), kbd("→"), tx("mp.key.seek")]),
      el("span", {}, [kbd(","), kbd("."), tx("mp.key.nudge")]),
      el("span", {}, [kbd("Ctrl"), "+", kbd("Z"), tx("mp.key.undo")]),
      el("span", {}, [kbd("Ctrl"), "+", kbd("Y"), tx("mp.key.redo")]),
    ]),
  ]);
  document.body.append(dlg);
  mpe.dlg = dlg;
  mpe.pb = createMpPlayback({
    views: mpIn,
    audible: mpIn,
    marks: () => mpe.marks,
    isActive: () => dlg.open,
    onFrame: mpEditFrame,
  });
  $("mp-edit-close").addEventListener("click", mpRequestCloseEditor);
  dlg.addEventListener("cancel", (e) => { e.preventDefault(); mpRequestCloseEditor(); });
  closeOnBackdrop(dlg, mpRequestCloseEditor);
  dlg.addEventListener("close", () => {
    mpe.token++;
    mpe.pb.stop();
    mpCancelAudioLoads();
    for (const v of mpe.views) { v.video?.removeAttribute("src"); v.video?.load(); }
    mpe.views = [];
    $("mp-al-tiles").replaceChildren();
    $("mp-al-rows").replaceChildren();
  });
  dlg.addEventListener("keydown", mpEditKeys);
  mpSpaceIsPlay(dlg);
  $("mp-al-play").addEventListener("click", () => mpEditSetPlaying(!mpe.pb.playing));
  $("mp-al-auto").addEventListener("click", () => mpAutoAlign());
  $("mp-al-reset").addEventListener("click", mpResetAlign);
  $("mp-al-save").addEventListener("click", mpSave);
  $("mp-al-add").addEventListener("click", mpOpenAddDialog);
  // The audio switch marks are in pixels: recalculate them on every layout
  // change (videos loaded, scrollbar, window), not only when the window changes.
  new ResizeObserver(() => { if (dlg.open) mpRefreshAlign(); }).observe($("mp-al-rows"));
  return dlg;
}

// ---- Opening -----------------------------------------------------------
function mpViewFromClip(clip, extra = {}) {
  return { id: clip.public_id, clip, offset: null, volume: 100, include: false, member: false, ...extra };
}

// Guess of the offsets from the clip times (for clips that don't have an offset yet).
// Known offsets (members of the moment) decide where on the timeline the "real time" is.
function mpEstimateOffsets(views, self) {
  const known = views.filter((v) => v.offset != null && mpEstStart(v.clip) != null);
  let shift;
  if (known.length) {
    const diffs = known.map((v) => v.offset - mpEstStart(v.clip)).sort((a, b) => a - b);
    shift = diffs[Math.floor(diffs.length / 2)];
  } else {
    const s = mpEstStart(self.clip);
    shift = s != null ? -s : 0;
  }
  const ref = self.offset ?? (mpEstStart(self.clip) != null ? mpEstStart(self.clip) + shift : 0);
  if (self.offset == null) self.offset = Math.round(ref * 10) / 10;
  for (const v of views) {
    if (v.offset != null) continue;
    const est = mpEstStart(v.clip);
    // Wrong or missing date -> the clip is put next to the clip the editor was opened from.
    v.noTime = est == null || Math.abs(est + shift - ref) > MP_FAR;
    v.offset = v.noTime ? ref : est + shift;
    v.offset = Math.round(v.offset * 10) / 10;
  }
}

// The user adds a clip whose clip time is too far from the others (wrong clip time): it's put at
// the start of the clips that are already there. The audio alignment then fine-tunes it
// and saving offers to fix the time.
function mpPullCloser(v) {
  const others = mpIn().filter((x) => x !== v);
  if (!others.length || others.some((a) => mpNear(v, a))) return;
  const to = others.includes(mpe.self) ? mpe.self : others[0];
  v.offset = Math.round((mpFrom(to) - (Number(v.clip.start_time) || 0)) * 10) / 10;
  v.pulled = true;
}

// Clip outside a moment: a new moment from the clip and its candidates.
// Clip in a moment: editing the moment, new candidates are only offered.
async function mpOpenEditor(info, base) {
  const self = info.moment?.clips.find((c) => c.public_id === base.public_id);
  if (info.moment) {
    const views = mpViewsFromMoment(info.moment);
    const active = (info.candidates || []).filter((c) => !c.dismissed && !c.moment_id);
    for (const c of active) views.push(mpViewFromClip(c));
    await mpStartEditor({
      mode: "edit", momentId: info.moment.id, views,
      self: views.find((v) => v.id === (self ? self.public_id : base.public_id)) || views[0],
      marks: info.moment.audio_marks || [],
      hidden: (info.candidates || []).filter((c) => c.dismissed),
    });
    return;
  }
  const selfView = mpViewFromClip(mpSelfClip(info, base), { include: true });
  const active = (info.candidates || []).filter((c) => !c.dismissed && !c.moment_id);
  // Only clips of other people that really overlap by time go in right away. The others
  // (the backend looks a minute around) are only offered, they're often from another round.
  const mine = selfView.clip.owner?.discord_uid;
  const views = [selfView, ...active
    .map((c) => mpViewFromClip(c, { include: c.owner?.discord_uid !== mine && mpClockGap(c, selfView.clip) < 0 }))
    .sort((a, b) => mpClockGap(a.clip, selfView.clip) - mpClockGap(b.clip, selfView.clip))];
  views.forEach((v, i) => { if (i >= MP_MAX_CLIPS) v.include = false; });
  await mpStartEditor({
    mode: "create", momentId: null, views, self: selfView, marks: [],
    hidden: (info.candidates || []).filter((c) => c.dismissed),
  });
}

// The clip the editor was opened from, in the same shape as the clips of the moment.
function mpSelfClip(info, base) {
  const { moment: _m, candidates: _c, tags: _t, ...fields } = info;
  return {
    ...base,
    ...fields,
    owner: base.owner || mpKnownClip(base.public_id)?.owner || { discord_uid: info.owner_discord_uid },
    thumbnail_url: base.thumbnail_url || mpKnownClip(base.public_id)?.thumbnail_url,
    public_id: base.public_id,
  };
}

// Add a clip to an existing moment (the candidates are from it).
async function mpOpenEditorJoin(info, base, group) {
  let memberInfo;
  try { memberInfo = await mpFetchInfo(group[0].public_id); } catch (err) {
    if (err.status !== 401) toast(tx("mp.loadFailed", { msg: err.message }), "error");
    return;
  }
  if (!memberInfo.moment) { mpOpenEditor(info, base); return; }
  const views = mpViewsFromMoment(memberInfo.moment);
  const selfView = mpViewFromClip(mpSelfClip(info, base), { include: true, joining: true });
  views.push(selfView);
  await mpStartEditor({
    mode: "join", momentId: memberInfo.moment.id, views, self: selfView,
    marks: memberInfo.moment.audio_marks || [], hidden: [],
  });
}

async function mpStartEditor({ mode, momentId, views, self, marks, hidden }) {
  const dlg = mpEnsureEditor();
  const token = ++mpe.token;
  mpe.mode = mode;
  mpe.momentId = momentId;
  mpe.self = self;
  mpe.views = views;
  mpe.marks = marks.map((m) => ({ t: Number(m.t), c: m.c }));
  mpe.hidden = hidden.slice();
  mpe.sel = mpe.big = (views.find((v) => v !== self && v.include) || self).id;
  mpEstimateOffsets(mpe.views, self);
  await mpAssignColors(mpIn());
  if (token !== mpe.token) return;

  $("mp-edit-title").textContent = tx({ edit: "mp.editTitle", join: "mp.joinHead", create: "mp.linkTitle" }[mode]);
  $("mp-edit-note").textContent = mode === "join" ? tx("mp.joinNote") : "";
  for (const v of mpIn()) mpAttachVideo(v, token, (tk) => tk === mpe.token);
  mpRenderTiles();
  mpe.undo = [];
  mpe.redo = [];
  mpe.initial = mpSnap();
  // New clips align by audio by themselves after downloading (only when the
  // user didn't move them by hand in the meantime).
  mpe.autoPending = mode !== "edit";
  mpe.autoBase = new Map(mpe.views.map((v) => [v.id, v.offset]));
  mpFlashAuto(null);
  mpRenderAlignRows();
  mpRenderMore();
  mpRenderHidden();

  const pb = mpe.pb;
  pb.manual = null;
  pb.t = mpFrom(self);
  mainPlayer.hold(); // even if it's still loading (otherwise it would start by itself later)
  if (!dlg.open) dlg.showModal();
  $("mp-al-play").focus(); // not "Link" (space would save the moment)
  mpEditSetPlaying(false);
  pb.start();
  requestAnimationFrame(mpRefreshAlign);
  mpStartAudioLoads(token);
}

function mpRenderTiles() {
  $("mp-al-tiles").replaceChildren(...mpIn().map(mpEditTile));
  mpSelect(mpe.sel);
}

async function mpRequestCloseEditor() {
  if (mpe.busy) return;
  if (mpDirty()) {
    const ok = await confirmAction({ title: tx("mp.discardTitle"), body: tx("mp.discardBody"), confirmLabel: tx("mp.discard") });
    if (!ok) return;
  }
  mpe.dlg.close();
}

// ---- Selection, offsets, undo/redo -------------------------------------
// Moving a clip on the timeline. Audio marks "this clip plays from here" move
// with it, otherwise they would end up outside the clip and stop working.
function mpMoveView(v, offset) {
  const d = offset - v.offset;
  if (!d) return;
  v.offset = offset;
  v.sync = null;
  for (const m of mpe.marks) if (m.c === v.id) m.t = Math.round((m.t + d) * 1000) / 1000;
}

// With more clips the videos would be tiny, so two of them are big: the clip the editor
// was opened from and the selected one, which is the pair you compare when aligning.
function mpSelect(id) {
  mpe.sel = id;
  const inc = mpIn();
  const main = inc.includes(mpe.self) ? mpe.self : inc[0];
  if (id !== main?.id) mpe.big = id;
  if (!inc.some((v) => v.id === mpe.big && v !== main)) mpe.big = inc.find((v) => v !== main)?.id;
  const box = $("mp-al-tiles");
  box.classList.toggle("is-many", inc.length > 4);
  box.querySelectorAll(".mp-tile").forEach((t) => {
    t.classList.toggle("is-sel", t.dataset.id === id);
    const big = t.dataset.id === main?.id || t.dataset.id === mpe.big;
    t.classList.toggle("is-large", big);
    t.style.order = t.dataset.id === main?.id ? "0" : big ? "1" : "2";
  });
}

function mpSnap() {
  return JSON.stringify({
    v: mpe.views.map((v) => [v.id, v.offset, v.volume, v.include]),
    m: mpe.marks,
  });
}
// For "unsaved changes": unchecked candidates don't count (nothing gets saved with them).
function mpDirtyKey(s = mpSnap()) {
  const d = JSON.parse(s);
  const members = new Set(mpe.views.filter((v) => v.member).map((v) => v.id));
  d.v = d.v.filter((x) => x[3] || members.has(x[0]));
  return JSON.stringify(d);
}
const mpDirty = () => mpDirtyKey() !== mpDirtyKey(mpe.initial);
function mpPushUndo() {
  const s = mpSnap();
  if (mpe.undo[mpe.undo.length - 1] !== s) mpe.undo.push(s);
  if (mpe.undo.length > 100) mpe.undo.shift();
  mpe.redo = [];
}
function mpRestore(s) {
  const d = JSON.parse(s);
  const byId = new Map(d.v.map((x) => [x[0], x]));
  for (const v of mpe.views) {
    const x = byId.get(v.id);
    if (x) { v.offset = x[1]; v.volume = x[2]; v.include = x[3]; }
    else v.include = false; // added later than this state
    v.sync = null;
    if (v.include) mpPrepareView(v);
  }
  mpe.marks = d.m.filter((m) => mpe.views.some((v) => v.id === m.c));
  mpFlashAuto(null);
  mpRenderEditor();
}
function mpUndo() { const s = mpe.undo.pop(); if (!s) return; mpe.redo.push(mpSnap()); mpRestore(s); }
function mpRedo() { const s = mpe.redo.pop(); if (!s) return; mpe.undo.push(mpSnap()); mpRestore(s); }
function mpResetAlign() {
  if (!mpDirty()) return;
  mpPushUndo();
  mpRestore(mpe.initial);
}

// ---- Timeline scale -----------------------------------------------------
function mpAlignScale() {
  const vs = mpIn();
  const s = Math.min(...vs.map(mpFrom)), e = Math.max(...vs.map(mpTo));
  return { s: s - 3, len: Math.max(1, e - s + 6) };
}
function mpXToTime(clientX, node, sp) {
  const r = node.getBoundingClientRect();
  return sp.s + (clientX - r.left) / r.width * sp.len;
}

// ---- Check before saving ------------------------------------------------
function mpAlignErrors() {
  const inc = mpIn();
  const errs = new Map();
  // From the clip the editor is opened from you have to be able to get to every
  // other one through gaps of at most MP_MAX_GAP.
  const reached = inc.includes(mpe.self) ? [mpe.self] : inc.slice(0, 1);
  for (const v of reached) for (const w of inc) if (!reached.includes(w) && mpNear(v, w)) reached.push(w);
  for (const v of inc) if (!reached.includes(v)) errs.set(v.id, tx("mp.err.gap", { name: mpName(v), n: MP_MAX_GAP }));
  if (inc.length > MP_MAX_CLIPS) errs.set("max", tx("mp.err.tooMany", { n: MP_MAX_CLIPS }));
  return errs;
}

// ---- Rows with bars -----------------------------------------------------
// Short click on a bar = that clip's audio plays from that spot, drag = move.
function mpRenderAlignRows() {
  mpe.rows = new Map();
  mpCutHandles.clear();
  const rows = mpIn().map((v) => {
    const audible = el("span", { class: "mp-aud" });
    const preview = el("span", { class: "mp-cut-preview", hidden: true }, [mpIcon("volume", "icon-xs"), tx("mp.audioFromHere")]);
    const wave = el("canvas", { class: "mp-wave", "aria-hidden": "true" });
    const bar = el("div", { class: "mp-bar", style: `--c:${v.color}`, title: tx("mp.barTitle", { name: mpName(v) }) }, [
      audible, wave, mpIcon("grip", "mp-grip"), el("span", { class: "mp-bar-text", text: mpTitle(v.clip) }), preview,
    ]);
    const off = el("span", { class: "mp-off" });

    bar.addEventListener("pointermove", (e) => {
      if (e.buttons) return;
      const r = bar.getBoundingClientRect();
      preview.hidden = false;
      preview.style.left = `${e.clientX - r.left}px`;
    });
    bar.addEventListener("pointerleave", () => { preview.hidden = true; });
    bar.addEventListener("pointerdown", (e) => {
      if (e.button !== 0) return;
      mpSelect(v.id);
      if (mpe.pb.playing) mpEditSetPlaying(false);
      mpe.scale = mpAlignScale();
      const track = bar.parentElement;
      const tr = track.getBoundingClientRect();
      const startX = e.clientX, startOff = v.offset;
      let moved = false;
      bar.setPointerCapture(e.pointerId);
      bar.onpointermove = (ev) => {
        if (!moved && Math.abs(ev.clientX - startX) > 4) { moved = true; mpPushUndo(); }
        if (!moved) return;
        preview.hidden = true;
        v.byHand = true;
        mpMoveView(v, Math.round((startOff + (ev.clientX - startX) / tr.width * mpe.scale.len) * 10) / 10);
        mpFlashAuto(null);
        mpRefreshAlign();
      };
      bar.onpointerup = bar.onpointercancel = (ev) => {
        bar.onpointermove = null;
        const t = Math.round(mpXToTime(ev.clientX, track, mpe.scale) * 10) / 10;
        mpe.scale = null;
        if (!moved && ev.type === "pointerup") mpAddMark(t, v);
        else mpRefreshAlign();
      };
    });

    const vol = el("span", { class: "mp-vol-val", text: `${v.volume} %` });
    const range = el("input", { type: "range", min: "0", max: "100", step: "5", value: String(v.volume), "aria-label": tx("mp.volume", { name: mpName(v) }) });
    range.addEventListener("pointerdown", mpPushUndo);
    range.addEventListener("keydown", mpPushUndo);
    range.addEventListener("input", () => { v.volume = Number(range.value); vol.textContent = `${range.value} %`; });

    // ✕ takes the clip out of this multi-POV and moves it to the list below, the clip itself stays.
    // When joining, the clips that are already in the multi-POV can't be removed (that would
    // change someone else's multi-POV), only the one being added.
    const joining = mpe.mode === "join";
    const canRemove = joining ? !v.member : mpe.mode === "edit" || v !== mpe.self;
    const label = tx(joining && v === mpe.self ? "mp.dismiss" : "mp.remove");
    const remove = canRemove ? el("button", {
      class: "icon-btn icon-btn-sm mp-dismiss", type: "button", title: label, "aria-label": `${label}: ${mpName(v)}`,
      onclick: (e) => { e.stopPropagation(); if (joining && v === mpe.self) mpDismiss(v); else mpExclude(v); },
    }, mpIcon("x", "icon-xs")) : null;
    const sub = el("span", { class: "mp-sub" });

    const row = el("div", { class: "mp-row", "data-id": v.id }, [
      el("div", { class: "mp-label" }, [
        avatarNode(v.clip.owner, "avatar avatar-sm"),
        el("span", { class: "mp-who" }, [el("span", { class: "mp-who-name", text: mpName(v) }), sub]),
        off,
        remove,
        el("div", { class: "mp-vol" }, [mpIcon("volume", "icon-xs"), range, vol]),
      ]),
      el("div", { class: "mp-track", title: tx("mp.seekHere") }, bar),
    ]);
    const track = row.lastChild;
    track.addEventListener("pointerdown", (e) => {
      if (e.target !== track) return;
      const sp = mpAlignScale();
      const seek = (ev) => mpe.pb.seek(mpXToTime(ev.clientX, track, sp));
      track.setPointerCapture(e.pointerId);
      seek(e);
      track.onpointermove = seek;
      track.onpointerup = track.onpointercancel = () => { track.onpointermove = null; };
    });
    row.addEventListener("pointerdown", (e) => { if (!e.target.closest("input, .mp-bar, label, button")) { mpSelect(v.id); mpRefreshAlign(); } });
    mpe.rows.set(v.id, { row, bar, off, audible, wave, sub });
    return row;
  });
  $("mp-al-rows").replaceChildren(...rows, el("div", { class: "mp-cuts", id: "mp-cuts" }), el("span", { class: "mp-al-head", id: "mp-al-head" }));
  $("mp-edit-count").textContent = tx("clips.count", { n: rows.length });
  mpSelect(mpe.sel);
  mpRefreshAlign();
}

function mpAddMark(t, v) {
  const inc = mpe.views.filter((x) => x.include);
  if (!v.include) { mpRefreshAlign(); return; }
  if (mpAudioAt(t, inc, mpe.marks) === v.id) { mpRefreshAlign(); return; }
  mpPushUndo();
  const near = mpe.marks.find((m) => Math.abs(m.t - t) < 0.3);
  if (near) near.c = v.id; else mpe.marks.push({ t, c: v.id });
  mpNormalizeMarks(inc, mpe.marks);
  mpRefreshAlign();
}

// Connecting lines of audio switches between the bars. The handles are reused between
// redraws (by the mark object), otherwise pointer capture would be lost while dragging.
const mpCutHandles = new Map();
// Position of an element inside root in CSS pixels. getBoundingClientRect includes
// the transform (the dialog opening animation shrinks it to 98 %), so
// it's converted back to layout sizes.
function mpLocalRect(node, root) {
  const r = node.getBoundingClientRect(), b = root.getBoundingClientRect();
  const k = (root.offsetWidth && b.width / root.offsetWidth) || 1;
  return { left: (r.left - b.left) / k, top: (r.top - b.top) / k, width: r.width / k, height: r.height / k };
}

function mpRenderCuts(sp, plan) {
  const box = $("mp-cuts");
  const rowsEl = $("mp-al-rows");
  const first = mpe.rows.values().next().value;
  if (!first) return;
  const tr = mpLocalRect(first.bar.parentElement, rowsEl);
  const x = (t) => tr.left + (t - sp.s) / sp.len * tr.width;
  const cy = (id) => { const r = mpLocalRect(mpe.rows.get(id).bar.parentElement, rowsEl); return r.top + r.height / 2; };
  let lines = box.querySelector(".mp-cut-lines");
  if (!lines) { lines = el("div", { class: "mp-cut-lines" }); box.append(lines); }
  const lineNodes = [];
  const used = new Set();
  for (let k = 1; k < plan.length; k++) {
    const a = plan[k - 1], b = plan[k];
    if (a.id === b.id) continue;
    const mark = mpe.marks.find((m) => Math.abs(m.t - b.a) < 1e-6);
    const y1 = cy(a.id), y2 = cy(b.id);
    lineNodes.push(el("span", { class: `mp-cut-line${mark ? "" : " is-auto"}`, style: `left:${x(b.a)}px;top:${Math.min(y1, y2)}px;height:${Math.abs(y2 - y1)}px` }));
    if (!mark) continue;
    used.add(mark);
    let handle = mpCutHandles.get(mark);
    if (!handle) { handle = mpMakeCutHandle(mark); mpCutHandles.set(mark, handle); }
    const v = mpe.views.find((w) => w.id === b.id);
    handle.replaceChildren(avatarNode(v.clip.owner, "avatar"), handle._del);
    handle.style.left = `${x(b.a)}px`;
    handle.style.top = `${y2}px`;
    handle.title = tx("mp.cutTitle", { time: formatTime(b.a - sp.s), name: mpName(v) });
    handle.setAttribute("aria-label", `${handle.title}`);
    if (handle.parentElement !== box) box.append(handle);
  }
  lines.replaceChildren(...lineNodes);
  for (const [mark, handle] of mpCutHandles) if (!used.has(mark)) { handle.remove(); mpCutHandles.delete(mark); }
}
// Audio switch handle: click = delete (on hover a white ✕ shows instead of the
// avatar), drag = move. From the keyboard Delete / Enter = delete.
function mpMakeCutHandle(mark) {
  const handle = el("span", { class: "mp-cut-handle", role: "button", tabindex: "0" });
  handle._del = el("span", { class: "mp-cut-del", "aria-hidden": "true" }, mpIcon("x", "icon-xs"));
  const remove = () => {
    mpPushUndo();
    mpe.marks.splice(mpe.marks.indexOf(mark), 1);
    mpRefreshAlign();
  };
  handle.addEventListener("keydown", (e) => {
    if (["Delete", "Backspace", "Enter"].includes(e.key)) { e.preventDefault(); e.stopPropagation(); remove(); }
  });
  handle.addEventListener("pointerdown", (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    mpe.scale = mpe.scale || mpAlignScale();
    handle.setPointerCapture(e.pointerId);
    const startX = e.clientX;
    let moved = false;
    const track = mpe.rows.values().next().value.bar.parentElement;
    handle.onpointermove = (ev) => {
      if (!moved && Math.abs(ev.clientX - startX) > 3) { moved = true; mpPushUndo(); handle.classList.add("is-dragging"); }
      if (!moved) return;
      mark.t = Math.round(mpXToTime(ev.clientX, track, mpe.scale) * 10) / 10;
      mpRefreshAlign();
    };
    handle.onpointerup = handle.onpointercancel = (ev) => {
      handle.onpointermove = null;
      handle.classList.remove("is-dragging");
      mpe.scale = null;
      if (!moved && ev.type === "pointerup") { remove(); return; }
      mpNormalizeMarks(mpe.views.filter((v) => v.include), mpe.marks);
      mpRefreshAlign();
    };
  });
  return handle;
}

function mpRefreshAlign() {
  if (!mpe.dlg?.open || !mpIn().length) return;
  const sp = mpe.scale || mpAlignScale();
  const errs = mpAlignErrors();
  const ruler = $("mp-al-ruler");
  const step = sp.len > 120 ? 30 : sp.len > 50 ? 10 : 5;
  const origin = Math.min(...mpIn().map(mpFrom)); // 0:00 = start of the first clip
  ruler.replaceChildren();
  for (let t = origin; t <= sp.s + sp.len; t += step) {
    ruler.append(el("span", { style: `left:${(t - sp.s) / sp.len * 100}%`, text: formatTime(t - origin, 0) }));
  }
  ruler.onpointerdown = (e) => {
    const seek = (ev) => mpe.pb.seek(mpXToTime(ev.clientX, ruler, sp));
    ruler.setPointerCapture(e.pointerId);
    seek(e);
    ruler.onpointermove = seek;
    ruler.onpointerup = ruler.onpointercancel = () => { ruler.onpointermove = null; };
  };
  const inc = mpIn();
  const plan = mpAudioPlan(inc, mpe.marks);
  for (const v of inc) {
    const r = mpe.rows.get(v.id);
    if (!r) continue;
    const start = Number(v.clip.start_time) || 0, len = mpEnd(v.clip) - start;
    r.bar.style.left = `${(mpFrom(v) - sp.s) / sp.len * 100}%`;
    r.bar.style.width = `${len / sp.len * 100}%`;
    r.bar.classList.toggle("is-bad", errs.has(v.id));
    r.row.classList.toggle("is-sel", v.id === mpe.sel);
    mpRenderSync(v, r.sub);
    // The part you can hear: full color + speaker at the start ("from here you can hear this clip").
    r.audible.replaceChildren(...plan.filter((s) => s.id === v.id).map((s) => el("span", {
      style: `left:${(s.a - mpFrom(v)) / len * 100}%;width:${(s.b - s.a) / len * 100}%`,
      title: tx("mp.audibleTitle", { name: mpName(v) }),
    }, mpIcon("volume", "icon-xs mp-aud-ico"))));
    r.off.textContent = v === mpe.self ? "" : mpSigned(v.offset - mpe.self.offset);
    r.off.title = v === mpe.self ? "" : tx("mp.offTitle");
    mpDrawWave(v, r.wave);
  }
  mpRenderCuts(sp, plan);
  const warn = $("mp-al-warn");
  warn.hidden = !errs.size;
  warn.replaceChildren(...(errs.size ? [mpIcon("alert"), [...errs.values()][0]] : []));
  mpRenderSaveBtn(errs);
  $("mp-al-reset").disabled = !mpDirty();
}

// Second line in the row: how the audio alignment ended for this clip.
function mpRenderSync(v, box) {
  const [cls, ico, key] = {
    ok: ["is-ok", "tick", "mp.sync.ok"],
    miss: ["is-miss", "alert", "mp.sync.miss"],
    apart: ["", null, "mp.sync.apart"],
    noAudio: ["is-miss", "alert", "mp.sync.noAudio"],
  }[v.sync] || ["", null, null];
  box.className = `mp-sub ${cls}`;
  box.title = key ? tx(`${key}Title`) : "";
  box.replaceChildren(...(ico ? [mpIcon(ico, "icon-xs")] : []), el("span", { text: key ? tx(key) : mpTitle(v.clip) }));
  mpe.rows.get(v.id)?.row.classList.toggle("is-miss", cls === "is-miss");
}

function mpRenderSaveBtn(errs = mpAlignErrors()) {
  const b = $("mp-al-save");
  const n = mpe.views.filter((v) => v.include).length;
  const dissolve = mpe.momentId && n < 2;
  b.className = `btn ${dissolve ? "btn-danger" : "btn-primary"}`;
  b.textContent = dissolve ? tx("mp.dissolve") : mpe.mode === "edit" ? tx("mp.save") : tx("mp.link");
  b.disabled = mpe.busy || (!dissolve && (n < 2 || errs.size > 0));
  b.title = !dissolve && n < 2 ? tx("mp.err.pickOne") : "";
}

function mpEditFrame() {
  const pb = mpe.pb;
  const sp = pb.span();
  $("mp-al-time").textContent = `${formatTime(pb.t - sp.s)} / ${formatTime(sp.len)}`;
  const head = $("mp-al-head"), first = mpe.rows.values().next().value;
  if (head && first) {
    const scale = mpe.scale || mpAlignScale();
    const tr = mpLocalRect(first.bar.parentElement, $("mp-al-rows"));
    head.style.left = `${tr.left + (pb.t - scale.s) / scale.len * tr.width}px`;
  }
  mpMarkAudioTiles($("mp-al-tiles"), pb);
}

function mpEditSetPlaying(on) {
  mpe.pb.playing = on;
  $("mp-al-play").replaceChildren(mpIcon(on ? "pause" : "play"), on ? tx("mp.pause") : tx("mp.play"));
}

function mpEditKeys(e) {
  if (e.target.closest("input:not([type=range]):not([type=checkbox]), textarea, select")) return;
  const pb = mpe.pb;
  if ((e.ctrlKey || e.metaKey) && !e.altKey) {
    const k = e.key.toLowerCase();
    if (k === "z" && !e.shiftKey) { e.preventDefault(); mpUndo(); return; }
    if (k === "y" || (k === "z" && e.shiftKey)) { e.preventDefault(); mpRedo(); return; }
    return;
  }
  if (e.target.closest("input")) return;
  if (e.key === " ") { e.preventDefault(); mpEditSetPlaying(!pb.playing); return; }
  if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
    e.preventDefault();
    pb.seek(pb.t + (e.key === "ArrowLeft" ? -1 : 1) * (e.shiftKey ? 1 : 5));
    return;
  }
  if ([",", ".", "<", ">"].includes(e.key)) {
    const v = mpe.views.find((x) => x.id === mpe.sel);
    if (!v) return;
    e.preventDefault();
    mpPushUndo();
    v.byHand = true;
    mpMoveView(v, Math.round((v.offset + (e.key === "," || e.key === "<" ? -1 : 1) * (e.shiftKey ? 1 : 0.1)) * 10) / 10);
    mpFlashAuto(null);
    mpRefreshAlign();
  }
}

// ---- Audio alignment -----------------------------------------------------
// All in the browser: download the clip, decode the audio (Web Audio), compute
// the volume curve and "onsets" (sudden loud sounds: shots, voices) and find
// the offset where the onsets of the clips match the most (cross-correlation).
// Needs CORS on the storage (R2), same as picking a frame in clip editing.
const mpAudioCache = new Map(); // public_id -> { pct, env, rms, error, promise }

function mpCancelAudioLoads() {
  for (const [id, a] of mpAudioCache) if (a.error) mpAudioCache.delete(id);
}

function mpStartAudioLoads(token) {
  for (const v of mpIn()) mpLoadAudio(v.id).then(() => { if (token === mpe.token) mpRefreshAlign(); }).catch(() => {});
  mpRenderAutoBtn();
}

// Clip audio from the downloaded video (mpDownload) -> volume curve.
function mpLoadAudio(id) {
  let a = mpAudioCache.get(id);
  if (a?.env) return Promise.resolve(a);
  if (a?.promise && !a.error) return a.promise;
  a = { pct: 0, env: null, rms: null, error: null };
  mpAudioCache.set(id, a);
  a.promise = (async () => {
    const m = await mpDownload(id);
    const buf = await m.blob.arrayBuffer();
    const Ctx = window.OfflineAudioContext || window.webkitOfflineAudioContext;
    const audio = await new Ctx(1, 2, 44100).decodeAudioData(buf);
    Object.assign(a, mpEnvelope(audio));
    a.pct = 1;
    mpRenderAutoBtn();
    return a;
  })().catch((err) => {
    if (err?.name === "AbortError") { mpAudioCache.delete(id); throw err; }
    a.error = err;
    a.pct = 1;
    mpRenderAutoBtn();
    throw err;
  });
  return a.promise;
}

// Volume curve (rms, for drawing) and onsets (env, for the alignment), 100× per second.
function mpEnvelope(audio) {
  const hop = Math.round(audio.sampleRate / MP_ENV_RATE);
  const n = Math.floor(audio.length / hop);
  const chans = [];
  for (let k = 0; k < Math.min(2, audio.numberOfChannels); k++) chans.push(audio.getChannelData(k));
  const rms = new Float32Array(n), env = new Float32Array(n);
  let prev = 0;
  for (let i = 0; i < n; i++) {
    let sum = 0;
    for (const ch of chans) for (let j = i * hop, e = j + hop; j < e; j++) sum += ch[j] * ch[j];
    const r = Math.sqrt(sum / (hop * chans.length));
    rms[i] = r;
    const lg = Math.log10(r + 1e-4);
    env[i] = Math.max(0, lg - prev);
    prev = lg;
  }
  return { rms, env };
}

function mpDrawWave(v, canvas) {
  const a = mpAudioCache.get(v.id);
  if (!a?.rms) { canvas.classList.remove("is-on"); return; }
  const w = Math.max(1, Math.round(canvas.clientWidth)), h = Math.max(1, Math.round(canvas.clientHeight));
  if (canvas._drawn === `${w}x${h}`) return;
  canvas.width = w;
  canvas.height = h;
  const g = canvas.getContext("2d");
  g.clearRect(0, 0, w, h);
  const start = (Number(v.clip.start_time) || 0) * MP_ENV_RATE, end = mpEnd(v.clip) * MP_ENV_RATE;
  let peak = 1e-4;
  for (let i = Math.floor(start); i < Math.min(end, a.rms.length); i++) peak = Math.max(peak, a.rms[i]);
  g.fillStyle = "rgba(255,255,255,.45)";
  for (let x = 0; x < w; x++) {
    const i0 = Math.floor(start + (x / w) * (end - start)), i1 = Math.floor(start + ((x + 1) / w) * (end - start));
    let m = 0;
    for (let i = i0; i <= i1 && i < a.rms.length; i++) m = Math.max(m, a.rms[i]);
    const bh = Math.max(1, (m / peak) * h * 0.9);
    g.fillRect(x, (h - bh) / 2, 1, bh);
  }
  canvas._drawn = `${w}x${h}`;
  canvas.classList.add("is-on");
}

// On how many sounds the match stands. One loud shot in a short overlap fits on any other shot,
// so it says nothing. The match is summed by 0.1 s, equal parts count as one each and small ones less.
function mpMatchEvents(A, B, lag) {
  const j0 = Math.max(0, -lag), j1 = Math.min(B.length, A.length - lag), step = MP_ENV_RATE / 10;
  let sum = 0, squares = 0;
  for (let j = j0; j < j1; j += step) {
    let part = 0;
    for (let i = j; i < Math.min(j1, j + step); i++) part += A[i + lag] * B[i];
    if (part > 0) { sum += part; squares += part * part; }
  }
  return squares > 0 ? sum * sum / squares : 0;
}

// Finds the offset of clip b against clip a (b.offset − a.offset): { lag: seconds, score }, or null.
function mpFindLag(a, b, current) {
  const ea = a.env, eb = b.env;
  const center = Math.round(current * MP_ENV_RATE);
  const range = MP_SYNC_RANGE * MP_ENV_RATE, minOverlap = 2 * MP_ENV_RATE;
  // Mean and variance for the normalization
  const norm = (e) => { let s = 0; for (const x of e) s += x; const m = s / e.length; const out = new Float32Array(e.length); for (let i = 0; i < e.length; i++) out[i] = e[i] - m; return out; };
  const A = norm(ea), B = norm(eb);
  const shorter = Math.min(A.length, B.length);
  const scores = [];
  let best = { score: -Infinity, lag: null };
  for (let lag = center - range; lag <= center + range; lag++) {
    // b[j] is at the same time on the timeline as a[j + lag]
    const j0 = Math.max(0, -lag), j1 = Math.min(B.length, A.length - lag);
    if (j1 - j0 < minOverlap) continue;
    let sab = 0, saa = 0, sbb = 0;
    for (let j = j0; j < j1; j++) { const x = A[j + lag], y = B[j]; sab += x * y; saa += x * x; sbb += y * y; }
    // A short overlap (a few seconds) gives a high match by accident -> weight by the overlap length.
    const match = saa > 0 && sbb > 0 ? sab / Math.sqrt(saa * sbb) * Math.sqrt(j1 - j0) : 0;
    const score = match / Math.sqrt(shorter);
    scores.push({ lag, score });
    if (score > best.score) best = { score, lag, match };
  }
  if (best.lag == null) return null;
  // Confidence: the best match has to be clearly better than the best one elsewhere (outside ±0.5 s).
  let second = 0;
  for (const s of scores) if (Math.abs(s.lag - best.lag) > 50 && s.score > second) second = s.score;
  if (best.score < 0.15 || best.score < second * 1.25) return null;
  // Two unrelated clips always match somewhere a bit by accident. Clip times are usually only a few
  // seconds off, so a match further away has to be a lot stronger, or stand on many sounds, to be believed.
  const far = Math.abs(best.lag - center) > MP_SYNC_NEAR * MP_ENV_RATE;
  const sounds = mpMatchEvents(A, B, best.lag);
  if (sounds < 3 || best.match < (far && sounds < 15 ? 10.5 : 7)) return null;
  return { lag: best.lag / MP_ENV_RATE, score: best.score };
}

function mpAudioProgress() {
  const inc = mpe.views.filter((v) => v.include);
  const list = inc.map((v) => mpAudioCache.get(v.id));
  // Progress = downloading the videos (decoding the audio is fast then).
  const pct = inc.length ? inc.reduce((s, v) => { const a = mpAudioCache.get(v.id); return s + (a?.env || a?.error ? 1 : (mpMedia.get(v.id)?.pct || 0) * 0.98); }, 0) / inc.length : 0;
  const ready = list.length > 1 && list.every((a) => a?.env || a?.error) && list.filter((a) => a?.env).length > 1;
  const failed = list.length > 1 && list.every((a) => a?.env || a?.error) && !ready;
  return { pct, ready, failed };
}

function mpRenderAutoBtn() {
  const b = $("mp-al-auto");
  if (!b || mpe.autoFlash) return;
  const { pct, ready, failed } = mpAudioProgress();
  if ((ready || failed) && mpe.autoPending) {
    mpe.autoPending = false;
    if (ready && mpe.dlg?.open && !mpMovedByHand()) setTimeout(() => mpAutoAlign(true));
  }
  const waiting = !mpe.aligning && !ready && !failed && mpIn().length > 1;
  const pending = waiting && mpe.autoPending;
  b.disabled = !ready || mpe.aligning;
  b.classList.remove("is-done");
  b.classList.toggle("is-loading", waiting);
  b.style.setProperty("--p", `${Math.round(pct * 100)}%`);
  b.title = failed ? tx("mp.autoFailed") : ready || mpIn().length < 2 ? tx("mp.autoTitle") : pending ? tx("mp.autoPendingTitle") : tx("mp.autoWaiting");
  if (mpe.aligning) { b.replaceChildren(el("span", { class: "spinner", "aria-hidden": "true" }), tx("mp.autoRunning")); return; }
  if (failed) { b.replaceChildren(mpIcon("alert"), tx("mp.autoFailedShort")); return; }
  b.replaceChildren(mpIcon("sparkles"), pending ? tx("mp.autoPending") : tx("mp.auto"), ...(waiting ? [el("span", { class: "mp-prog", text: `${Math.round(pct * 100)} %` })] : []));
}

// Did the user move some clip by hand since the editor opened?
function mpMovedByHand() {
  return mpIn().some((v) => mpe.autoBase?.has(v.id) && mpe.autoBase.get(v.id) !== v.offset);
}

function mpFlashAuto(text, ok = true) {
  const b = $("mp-al-auto");
  clearTimeout(mpe.flashTimer);
  mpe.autoFlash = text;
  if (!text) { mpRenderAutoBtn(); return; }
  b.classList.remove("is-loading");
  b.classList.toggle("is-done", ok);
  b.replaceChildren(mpIcon(ok ? "tick" : "alert"), text);
  mpe.flashTimer = setTimeout(() => mpFlashAuto(null), 2200);
}

// auto = started by itself after downloading: doesn't seek and doesn't start playback.
// only = align just these clips (added ones).
//
// Clips are aligned one by one against all clips that are already in place, not only against the first
// one. So when A overlaps with B and B with C, C gets aligned too, even if it has nothing in common with A.
async function mpAutoAlign(auto = false, only = null) {
  if (mpe.autoFlash || mpe.aligning || !mpe.dlg?.open) return;
  const token = mpe.token;
  const audio = (v) => mpAudioCache.get(v.id);
  const inc = mpIn();
  // Fixed point: for an existing multiclip its clips (those are already aligned
  // and stay in place with their audio marks), otherwise the clip the
  // editor is opened from.
  const members = inc.filter((v) => v.member);
  let placed, rest;
  if (only) {
    rest = only.filter((v) => inc.includes(v));
    placed = inc.filter((v) => !rest.includes(v));
  } else {
    // Only new clips are aligned. When there are none, all of them are aligned again.
    const ref = inc.includes(mpe.self) && (!members.length || mpe.self.member) ? mpe.self : members[0] || inc[0];
    placed = members.length && members.length < inc.length ? members : [ref];
    rest = inc.filter((v) => !placed.includes(v));
  }
  placed = placed.filter((v) => audio(v)?.env);
  if (!placed.length || !rest.length) return;
  const before = mpSnap();
  const state = new Map();
  for (const v of rest) if (!audio(v)?.env) state.set(v, "noAudio");
  rest = rest.filter((v) => !state.has(v));
  mpe.aligning = true;
  mpRenderAutoBtn();
  let moved = 0;
  const tried = new Set();
  try {
    for (let again = true; again && rest.length;) {
      again = false;
      for (const v of [...rest]) {
        let best = null;
        for (const p of placed) {
          const key = `${p.id}|${v.id}`;
          if (tried.has(key)) continue;
          // A clip that doesn't overlap by time isn't moved automatically: they have no shared
          // audio and a random match would put them over each other. The button can do it.
          if (auto && !v.pulled && mpGap(v, p) > 0) continue;
          tried.add(key);
          await new Promise((res) => setTimeout(res)); // so the window doesn't freeze with more clips
          // The editor closed or the user changed something in the meantime: their change wins.
          if (token !== mpe.token || mpSnap() !== before) return;
          const hit = mpFindLag(audio(p), audio(v), v.offset - p.offset);
          if (hit && (!best || hit.score > best.score)) best = { score: hit.score, offset: (state.get(p) ?? p.offset) + hit.lag };
        }
        if (!best) continue;
        state.set(v, Math.round(best.offset * 10) / 10);
        placed.push(v);
        rest = rest.filter((x) => x !== v);
        again = true;
      }
    }
  } finally {
    mpe.aligning = false;
    if (token === mpe.token) mpRenderAutoBtn();
  }
  const near = (v) => [...inc].some((p) => p !== v && mpGap(v, p) <= 0);
  for (const v of rest) state.set(v, auto && !v.pulled && !near(v) ? "apart" : "miss");
  for (const [v, x] of state) if (typeof x === "number" && Math.abs(x - v.offset) >= 0.05) moved++;
  if (moved) mpPushUndo();
  let missed = 0;
  for (const [v, x] of state) {
    if (typeof x === "number") { mpMoveView(v, x); v.sync = "ok"; v.pulled = false; }
    else { v.sync = x; if (x !== "apart") missed++; }
  }
  mpe.rows.forEach(({ bar }) => bar.classList.add("is-anim"));
  mpRefreshAlign();
  setTimeout(() => mpe.rows.forEach(({ bar }) => bar.classList.remove("is-anim")), 500);
  if (missed) mpFlashAuto(missed === state.size ? tx("mp.autoNone") : tx("mp.autoPartial", { n: missed }), false);
  else if (moved || [...state.values()].some((x) => typeof x === "number")) mpFlashAuto(moved ? tx("mp.autoDone") : tx("mp.autoSame"));
  if (auto) return;
  mpe.pb.seek(Math.max(...inc.map(mpFrom)));
  mpEditSetPlaying(true);
}

// ---- Dismissing a candidate ("Doesn't belong to this moment") ------------
async function mpDismiss(v) {
  const join = mpe.mode === "join" && v === mpe.self;
  // join: the clip we're adding from is dismissed against all clips of the moment
  const body = join
    ? { clip: v.id, candidates: mpe.views.filter((x) => x.member).map((x) => x.id) }
    : { clip: mpe.self.id, candidates: [v.id] };
  try {
    await api("/api/moment/dismiss", { method: "POST", body: JSON.stringify(body) });
  } catch (err) {
    if (err.status !== 401) toast(tx("mp.dismissFailed", { msg: err.message }), "error");
    return;
  }
  const undo = async () => {
    const q = new URLSearchParams({ clip: body.clip });
    for (const c of body.candidates) q.append("candidate", c);
    await api(`/api/moment/dismiss?${q}`, { method: "DELETE" });
  };
  if (join) {
    mpe.dlg.close();
    mpUndoToast(tx("mp.dismissed"), async () => { await undo(); mpRefreshPlayer(); });
    mpRefreshPlayer();
    return;
  }
  mpRemoveView(v);
  mpe.hidden.unshift(v.clip);
  mpRenderHidden();
  mpUndoToast(tx("mp.dismissed"), async () => {
    await undo();
    mpe.hidden = mpe.hidden.filter((c) => c.public_id !== v.id);
    if (mpe.dlg.open) mpAddView(v.clip, { include: false });
    mpRenderHidden();
  });
  mpRefreshPlayer();
}

function mpRemoveView(v) {
  mpe.views = mpe.views.filter((x) => x !== v);
  mpe.marks = mpe.marks.filter((m) => m.c !== v.id);
  v.video?.removeAttribute("src");
  v.tile?.remove();
  if (mpe.sel === v.id) mpe.sel = mpe.self.id;
  if (mpe.pb.manual === v.id) mpe.pb.manual = null;
  mpe.initial = mpSnapWithout(mpe.initial, v.id);
  mpRenderEditor();
}

// Everything that depends on which clips are in.
function mpRenderEditor() {
  mpRenderTiles();
  mpRenderAlignRows();
  mpRenderMore();
  mpRenderAutoBtn();
  // The clicked button is gone after the redraw. Without focus in the window the shortcuts (Ctrl+Z) wouldn't work.
  if (!mpe.dlg.contains(document.activeElement)) $("mp-al-play").focus({ preventScroll: true });
}

// Video and audio are only loaded for clips that are in the multi-POV.
function mpPrepareView(v) {
  if (!v.video) mpAttachVideo(v, mpe.token, (tk) => tk === mpe.token);
  return mpLoadAudio(v.id).then(() => mpRefreshAlign()).catch(() => {});
}

function mpExclude(v) {
  mpPushUndo();
  v.include = false;
  v.sync = null;
  v.byHand = false;
  v.video?.pause();
  if (mpe.pb.manual === v.id) mpe.pb.manual = null;
  if (mpe.sel === v.id) mpe.sel = (mpIn().find((x) => x !== mpe.self) || mpe.self).id;
  mpNormalizeMarks(mpIn(), mpe.marks);
  mpRenderEditor();
}

// Adds an offered clip and then aligns it by audio, unless the user moves it by hand first.
async function mpInclude(v) {
  if (v.include) return;
  if (mpIn().length >= MP_MAX_CLIPS) { toast(tx("mp.err.tooMany", { n: MP_MAX_CLIPS }), "error"); return; }
  mpPushUndo();
  v.include = true;
  mpPullCloser(v);
  mpe.sel = v.id;
  const token = mpe.token;
  const loaded = mpPrepareView(v);
  await mpAssignColors(mpIn());
  if (token !== mpe.token) return;
  mpRenderEditor();
  await Promise.all([loaded, ...mpIn().map((x) => mpLoadAudio(x.id).catch(() => {}))]);
  // Another alignment can be running (more clips added quickly), wait for it.
  while (token === mpe.token && (mpe.aligning || mpe.autoFlash)) await new Promise((res) => setTimeout(res, 200));
  if (token !== mpe.token) return;
  // Adding a clip stops an alignment that is just running, so everything that waits for it goes again.
  mpAutoAlign(true, mpIn().filter((x) => x !== mpe.self && !x.member && !x.sync && !x.byHand));
}

// List below the timeline: clips from around that time that aren't in the multi-POV.
function mpRenderMore() {
  const list = mpe.mode === "join" ? [] : mpe.views.filter((v) => !v.include);
  $("mp-more").hidden = !list.length;
  $("mp-more-sum").textContent = tx("mp.more", { n: list.length });
  const when = (v) => {
    if (v.noTime) return tx("mp.moreNoTime");
    const g = mpGap(v, mpe.self);
    if (g <= 0) return tx("mp.moreSame");
    return tx(mpFrom(v) > mpFrom(mpe.self) ? "mp.moreAfter" : "mp.moreBefore", { s: Math.max(1, Math.round(g)) });
  };
  $("mp-more-list").replaceChildren(...list.map((v) => el("div", { class: "mp-more-row" }, [
    v.clip.thumbnail_url || mpKnownClip(v.id)?.thumbnail_url
      ? el("img", { src: v.clip.thumbnail_url || mpKnownClip(v.id).thumbnail_url, alt: "", loading: "lazy" }) : avatarNode(v.clip.owner, "avatar avatar-sm"),
    el("span", { class: "mp-add-txt" }, [el("strong", { text: mpTitle(v.clip) }), el("span", { text: `${mpName(v)} · ${when(v)}` })]),
    window.CLIPSHARE_ACTIVITY ? null : el("a", { class: "btn btn-ghost btn-sm", href: mpClipUrl(v.id), target: "_blank", rel: "noopener", title: tx("mp.openClipTab"), text: tx("mp.open") }),
    el("button", { class: "btn btn-secondary btn-sm", type: "button", "aria-label": `${tx("mp.add")}: ${mpTitle(v.clip)}`, onclick: () => mpInclude(v) }, [mpIcon("plus", "icon-xs"), tx("mp.add")]),
    v.member ? null : el("button", { class: "icon-btn icon-btn-sm mp-dismiss", type: "button", title: tx("mp.dontOffer"), "aria-label": `${tx("mp.dontOffer")}: ${mpTitle(v.clip)}`, onclick: () => mpDismiss(v) }, mpIcon("x", "icon-xs")),
  ])));
}
// A removed clip shouldn't count as an unsaved change.
function mpSnapWithout(s, id) {
  const d = JSON.parse(s);
  d.v = d.v.filter((x) => x[0] !== id);
  d.m = d.m.filter((m) => m.c !== id);
  return JSON.stringify(d);
}

async function mpAddView(clip, { include = true } = {}) {
  let v = mpe.views.find((x) => x.id === clip.public_id);
  if (!v) {
    v = mpViewFromClip(clip);
    mpe.views.push(v);
    mpEstimateOffsets(mpe.views, mpe.self);
  }
  if (include) await mpInclude(v);
  else mpRenderMore();
}

function mpRenderHidden() {
  const box = $("mp-hidden");
  box.hidden = !mpe.hidden.length;
  $("mp-hidden-sum").textContent = tx("mp.hidden", { n: mpe.hidden.length });
  $("mp-hidden-list").replaceChildren(...mpe.hidden.map((c) => el("div", { class: "mp-hidden-row" }, [
    avatarNode(c.owner, "avatar avatar-sm"),
    el("span", { class: "mp-hidden-txt" }, [el("strong", { text: displayName(c.owner) }), el("span", { text: mpTitle(c) })]),
    el("button", { class: "btn btn-ghost btn-sm", type: "button", text: tx("mp.restore"), onclick: async (e) => {
      const btn = e.currentTarget;
      btn.disabled = true;
      try {
        const q = new URLSearchParams({ clip: mpe.self.id, candidate: c.public_id });
        await api(`/api/moment/dismiss?${q}`, { method: "DELETE" });
      } catch (err) {
        btn.disabled = false;
        if (err.status !== 401) toast(err.message, "error");
        return;
      }
      mpe.hidden = mpe.hidden.filter((x) => x.public_id !== c.public_id);
      mpRenderHidden();
      mpAddView(c, { include: false });
      mpRefreshPlayer();
    } }),
  ])));
}

// Toast with a "Bring back" button.
function mpUndoToast(message, onUndo) {
  const btn = el("button", { class: "btn btn-ghost btn-sm toast-action", type: "button", text: tx("mp.undo") });
  const node = el("div", { class: "toast toast-success" }, [mpIcon("check"), el("span", { text: message }), btn]);
  const box = $("toasts");
  while (box.children.length >= 3) box.firstElementChild.remove();
  box.append(node);
  raiseToasts();
  const leave = () => {
    node.classList.add("is-leaving");
    node.addEventListener("animationend", () => node.remove(), { once: true });
    setTimeout(() => node.remove(), 400);
  };
  const timer = setTimeout(leave, 7000);
  btn.addEventListener("click", async () => {
    clearTimeout(timer);
    btn.disabled = true;
    try { await onUndo(); } catch (err) { if (err.status !== 401) toast(err.message, "error"); }
    leave();
  });
}

// ---- Add another clip (e.g. with a wrong date) ----------------------------
// The "Add another clip" modal (the + button next to Link). Searches by title
// or author. Without a search it shows clips uploaded closest in time (usually the ones
// with a wrong clip date that didn't show up in the candidates).
let mpAddDlg = null;
function mpOpenAddDialog() {
  if (!mpAddDlg) {
    mpAddDlg = el("dialog", { class: "modal modal-sm mp-add-dlg", "aria-labelledby": "mp-add-title" }, [
      el("div", { class: "modal-head" }, [
        el("h2", { id: "mp-add-title", text: tx("mp.addTitle") }),
        el("button", { class: "icon-btn", type: "button", "aria-label": tx("common.close"), onclick: () => mpAddDlg.close() }, mpIcon("x", "icon")),
      ]),
      el("div", { class: "modal-body" }, [
        el("label", { class: "mp-add" }, [
          mpIcon("search", "icon-sm"),
          el("input", { type: "search", id: "mp-add-input", placeholder: tx("mp.addPlaceholder"), "aria-label": tx("mp.addPlaceholder"), autocomplete: "off" }),
        ]),
        el("div", { class: "mp-add-results", id: "mp-add-results" }),
      ]),
    ]);
    document.body.append(mpAddDlg);
    $("mp-add-input").addEventListener("input", () => { clearTimeout(mpAdd.timer); mpAdd.timer = setTimeout(mpAddFetch, 250); });
    closeOnBackdrop(mpAddDlg, () => mpAddDlg.close());
  }
  $("mp-add-input").value = "";
  mpAdd.clips = null;
  mpAddFetch();
  mpAddDlg.showModal();
  $("mp-add-input").focus();
}

// Candidates from megasearch: fuzzy search with text, without text clips uploaded
// at most a few days after this one (sorted by how close the upload time is).
const mpAdd = { clips: null, loading: false, reqId: 0, timer: null };

function mpAddFetch() {
  const q = $("mp-add-input").value.trim();
  const id = ++mpAdd.reqId;
  mpAdd.loading = true;
  mpRenderAddResults();
  const p = new URLSearchParams({ count: "32" });
  if (q) p.set("q", q);
  else {
    p.set("sort", "uploaded");
    const up = Date.parse(mpe.self.clip.uploaded_at || "");
    if (up) p.set("uploaded_to", new Date(up + 3 * 86400000).toISOString());
  }
  api(`/api/clips/search?${p}`)
    .then((res) => { if (id === mpAdd.reqId) mpAdd.clips = Array.isArray(res?.clips) ? res.clips : []; })
    .catch(() => { if (id === mpAdd.reqId) mpAdd.clips = []; })
    .finally(() => {
      if (id !== mpAdd.reqId) return;
      mpAdd.loading = false;
      if (mpAddDlg?.open) mpRenderAddResults();
    });
}

function mpRenderAddResults() {
  const box = $("mp-add-results");
  const q = $("mp-add-input").value.trim();
  const selfUp = Date.parse(mpe.self.clip.uploaded_at || "") || Date.now();
  const taken = new Set(mpIn().map((v) => v.id));
  let list = (mpAdd.clips || []).filter((c) => !taken.has(c.public_id) && (!c.moment || c.moment.id === mpe.momentId));
  // With text the order is by match from the backend, without text by how close the upload time is.
  if (!q) list = list.sort((a, b) => Math.abs((Date.parse(a.uploaded_at) || 0) - selfUp) - Math.abs((Date.parse(b.uploaded_at) || 0) - selfUp));
  list = list.slice(0, 12);
  box.replaceChildren(...(list.length ? list.map((c) => el("button", { class: "mp-add-item", type: "button", onclick: () => {
    mpAddDlg.close();
    mpAddView(c);
  } }, [
    el("img", { src: c.thumbnail_url, alt: "", loading: "lazy" }),
    el("span", { class: "mp-add-txt" }, [
      el("strong", { text: mpTitle(c) }),
      el("span", { text: `${displayName(c.owner)} · ${c.clipped_at ? dateTimeFmt.format(new Date(c.clipped_at)) : ""}` }),
    ]),
  ])) : [el("div", { class: "mp-add-empty", text: mpAdd.loading || !mpAdd.clips ? tx("common.loading") : tx("mp.addNone") })]));
}

// ---- Saving -------------------------------------------------------------
// Suggested fix of the clip time: the time from the alignment against the saved one.
// We take the clip the editor was opened from as the one with the right clock.
function mpDateFixes(inc) {
  const refStart = mpEstStart(mpe.self.clip);
  if (refStart == null) return [];
  const axis0 = refStart - mpe.self.offset; // unix time of the timeline's zero
  const limit = Number(window.CLIPSHARE_CONFIG?.multiPovDateFixSec) || 2;
  const out = [];
  for (const v of inc) {
    if (v === mpe.self) continue;
    const want = (axis0 + v.offset + Number(v.clip.duration)) * 1000;
    const have = Date.parse(v.clip.clipped_at || "");
    if (!isFinite(want)) continue;
    if (!isFinite(have) || Math.abs(want - have) / 1000 > limit) out.push({ v, have: isFinite(have) ? new Date(have) : null, want: new Date(Math.round(want / 1000) * 1000) });
  }
  return out;
}

const mpFixFmt = new Intl.DateTimeFormat(LOCALE, { day: "numeric", month: "numeric", year: "numeric", hour: "2-digit", minute: "2-digit", second: "2-digit" });
const mpFixTime = new Intl.DateTimeFormat(LOCALE, { hour: "2-digit", minute: "2-digit", second: "2-digit" });

// Dialog: "Fix the clip time too?" with rows "old -> new". Returns the selected fixes, [] or null (back).
function mpAskDateFix(fixes) {
  return new Promise((resolve) => {
    // When the audio didn't match, the position is only a guess, so the time isn't fixed unless the user wants it.
    const checks = fixes.map((f) => el("input", { type: "checkbox", checked: f.v.sync !== "miss" }));
    const dlg = el("dialog", { class: "modal modal-sm mp-fix", "aria-labelledby": "mp-fix-title" }, [
      el("div", { class: "modal-head" }, [el("h2", { id: "mp-fix-title", text: tx("mp.fixTitle") })]),
      el("div", { class: "modal-body" }, [
        el("p", { class: "mp-fix-lead", text: tx("mp.fixBody") }),
        el("div", { class: "mp-fix-list" }, fixes.map((f, i) => {
          const sameDay = f.have && f.have.toDateString() === f.want.toDateString();
          return el("label", { class: "mp-fix-row" }, [
            checks[i],
            avatarNode(f.v.clip.owner, "avatar avatar-sm"),
            el("span", { class: "mp-fix-name", text: mpName(f.v) }),
            el("span", { class: "mp-fix-times mono" }, [
              el("span", { class: "old", text: f.have ? mpFixFmt.format(f.have) : "—" }),
              mpIcon("arrow-right", "icon-xs"),
              el("span", { class: "new", text: sameDay ? mpFixTime.format(f.want) : mpFixFmt.format(f.want) }),
            ]),
          ]);
        })),
      ]),
      el("div", { class: "modal-foot" }, [
        el("button", { class: "btn btn-ghost", type: "button", "data-r": "back", text: tx("common.back") }),
        el("button", { class: "btn btn-secondary", type: "button", "data-r": "skip", text: tx(mpe.mode === "edit" ? "mp.fixSkipSave" : "mp.fixSkip") }),
        el("button", { class: "btn btn-primary", type: "button", "data-r": "fix", text: tx(mpe.mode === "edit" ? "mp.fixDoSave" : "mp.fixDo") }),
      ]),
    ]);
    let done = false;
    const finish = (r) => {
      if (done) return;
      done = true;
      dlg.close();
      setTimeout(() => dlg.remove(), 300);
      resolve(r === "back" ? null : r === "fix" ? fixes.filter((f, i) => checks[i].checked) : []);
    };
    dlg.addEventListener("click", (e) => { const r = e.target.closest("[data-r]")?.dataset.r; if (r) finish(r); });
    dlg.addEventListener("cancel", (e) => { e.preventDefault(); finish("back"); });
    document.body.append(dlg);
    dlg.showModal();
    dlg.querySelector("[data-r=fix]").focus();
  });
}

async function mpSave() {
  if (mpe.busy) return;
  const inc = mpe.views.filter((v) => v.include);
  const btn = $("mp-al-save");

  // Less than 2 clips in an existing moment = unlink it.
  if (inc.length < 2) {
    if (!mpe.momentId) return;
    const ok = await confirmAction({
      title: tx("mp.dissolveTitle"), body: tx("mp.dissolveBody"), confirmLabel: tx("mp.dissolve"),
      action: () => api(`/api/moment?id=${mpe.momentId}`, { method: "DELETE" }),
    });
    if (!ok) return;
    mpUpdateCards(mpe.views.filter((v) => v.member).map((v) => v.id), null);
    toast(tx("mp.dissolved"));
    mpe.initial = mpSnap();
    mpe.dlg.close();
    mpRefreshPlayer();
    return;
  }

  const fixes = mpDateFixes(inc);
  let chosen = [];
  if (fixes.length) {
    chosen = await mpAskDateFix(fixes);
    if (chosen == null) return;
  }

  // The timeline starts at zero with the clip that starts first.
  const zero = Math.min(...inc.map((v) => v.offset));
  const ids = new Set(inc.map((v) => v.id));
  const body = {
    clips: inc.map((v) => ({ public_id: v.id, offset: Math.round((v.offset - zero) * 1000) / 1000, volume: v.volume })),
    audio_marks: mpe.marks.filter((m) => ids.has(m.c)).map((m) => ({ t: Math.round((m.t - zero) * 1000) / 1000, c: m.c })),
  };

  mpe.busy = true;
  btn.disabled = true;
  btn.replaceChildren(el("span", { class: "spinner", "aria-hidden": "true" }), tx("common.saving"));
  let saved;
  try {
    saved = mpe.momentId
      ? await api(`/api/moment?id=${mpe.momentId}`, { method: "PUT", body: JSON.stringify(body) })
      : await api("/api/moment", { method: "POST", body: JSON.stringify(body) });
  } catch (err) {
    mpe.busy = false;
    mpRenderSaveBtn();
    if (err.status === 401) return;
    if (err.status === 409 && err.data?.error === "clip_in_moment") {
      // Someone linked it in the meantime: open the current state again.
      toast(tx("mp.err.conflict"), "error");
      mpe.initial = mpSnap();
      const self = mpe.self.clip;
      mpe.dlg.close();
      try {
        const info = await mpFetchInfo(self.public_id);
        if (info.moment) mpOpenEditor(info, self);
        else {
          const other = (info.candidates || []).filter((c) => c.moment_id && !c.dismissed);
          if (other.length) mpOpenEditorJoin(info, self, other.filter((c) => c.moment_id === other[0].moment_id));
          else mpOpenEditor(info, self);
        }
      } catch { /* there's already a toast */ }
      return;
    }
    const msg = { gap_too_long: tx("mp.err.gapSave", { n: MP_MAX_GAP }), no_overlap: tx("mp.err.noOverlapSave"), too_many_clips: tx("mp.err.tooMany", { n: MP_MAX_CLIPS }), clip_not_found: tx("mp.err.clipGone"), moment_not_found: tx("mp.err.momentGone") }[err.data?.error];
    toast(msg || tx("mp.err.save", { msg: err.message }), "error");
    return;
  }

  // Fixing the clip time (the existing /api/clip/edit).
  let fixFailed = 0;
  for (const f of chosen) {
    const iso = f.want.toISOString();
    try {
      await api("/api/clip/edit", { method: "POST", body: JSON.stringify({ public_id: f.v.id, clipped_at: iso }) });
      applyClipUpdate(f.v.id, { clipped_at: iso });
    } catch (err) {
      if (err.status === 401) { mpe.busy = false; mpRenderSaveBtn(); return; }
      fixFailed++;
    }
  }

  mpe.busy = false;
  const momentId = saved?.id || mpe.momentId;
  const removed = mpe.views.filter((v) => v.member && !v.include).map((v) => v.id);
  mpUpdateCards(removed, null);
  mpUpdateCards([...ids], { id: momentId, pov_count: ids.size });
  toast(fixFailed ? tx("mp.fixFailed", { n: fixFailed }) : mpe.momentId ? tx("mp.saved") : tx("mp.linked"), fixFailed ? "error" : "success");
  mpe.initial = mpSnap();
  const self = mpe.self;
  mpe.dlg.close();
  mpRefreshPlayer();
  // Show the result right away: multi-POV from the view of the clip the editor was opened from.
  const viewFrom = self.include ? self.clip : mpe.views.find((v) => v.include)?.clip;
  try {
    const info = await mpFetchInfo(viewFrom.public_id);
    if (info.moment) mpOpenView(info, mpKnownClip(viewFrom.public_id) || viewFrom);
  } catch { /* it's saved, just the viewer didn't open */ }
}

// Player below the dialogs: load the button / candidates again.
function mpRefreshPlayer() {
  if (player.open && playerClip) mpPlayerOpened(playerClip);
}

// ========================================================================
// Deleting a clip that is in a multi-POV
// ========================================================================
// The clip is first removed from the moment (PUT without it, or DELETE when only
// one would be left), only then deleted. The backend won't let you delete a clip in a moment.
async function mpMomentOfClip(clip) {
  try {
    const info = await mpFetchInfo(clip.public_id);
    return info.moment || null;
  } catch {
    return clip.moment ? undefined : null; // undefined = we don't know
  }
}

async function mpUnlinkClip(moment, clipId) {
  const rest = moment.clips.filter((c) => c.public_id !== clipId);
  if (rest.length < 2) {
    await api(`/api/moment?id=${moment.id}`, { method: "DELETE" }).catch((err) => { if (err.status !== 404) throw err; });
    mpUpdateCards(moment.clips.map((c) => c.public_id), null);
    return;
  }
  const ids = new Set(rest.map((c) => c.public_id));
  const zero = Math.min(...rest.map((c) => Number(c.offset) || 0));
  try {
    await api(`/api/moment?id=${moment.id}`, { method: "PUT", body: JSON.stringify({
      clips: rest.map((c) => ({ public_id: c.public_id, offset: (Number(c.offset) || 0) - zero, volume: c.volume ?? 100 })),
      audio_marks: (moment.audio_marks || []).filter((m) => ids.has(m.c)).map((m) => ({ t: m.t - zero, c: m.c })),
    }) });
  } catch (err) {
    // The deleted clip connected the others (without it the gap between them is too big) -> delete the whole moment.
    if (!["gap_too_long", "no_overlap"].includes(err.data?.error)) throw err; // no_overlap = older backend
    await api(`/api/moment?id=${moment.id}`, { method: "DELETE" });
    mpUpdateCards(moment.clips.map((c) => c.public_id), null);
    return;
  }
  mpUpdateCards([clipId], null);
  mpUpdateCards([...ids], { id: moment.id, pov_count: ids.size });
}
