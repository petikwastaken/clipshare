// Clipshare SPA: clip-player.js
// Custom player (trim, full timeline, volume, fullscreen) and time format.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Trim: time format and the custom player
// ========================================================================
function formatTime(sec, decimals = 1) {
  if (!isFinite(sec)) return "";
  const f = 10 ** decimals;
  const t = Math.max(0, Math.round(sec * f) / f);
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const s = (t % 60).toFixed(decimals).padStart(decimals ? 3 + decimals : 2, "0").replace(".", ",");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

// Player clock (whole seconds, rounded down).
function clock(sec) {
  const t = Math.max(0, Math.floor(isFinite(sec) ? sec : 0));
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const s = String(t % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${s}` : `${m}:${s}`;
}

// Is the clip trimmed? (start > 0 or the end is before the end of the video)
function trimInfo(clip) {
  const d = Number(clip?.duration);
  const s = Number(clip?.start_time);
  const e = Number(clip?.end_time);
  if (!isFinite(s) || !isFinite(e) || e <= s) return null;
  // duration in the DB can already be the trimmed length (end is after it), then we don't know the full length
  const full = d > e + 0.05 || (d > 0 && Math.abs(d - e) <= 0.05) ? d : null;
  if (s < 0.05 && (full == null ? true : e > full - 0.05)) return null;
  return { start: s, end: e, length: e - s, duration: full };
}

// ------------------------------------------------------------------------
// createClipPlayer: custom player
//  • the timeline only shows the trimmed part (start_time to end_time) and playback
//    stays inside it,
//  • dragging the left/right edge of the timeline (or the button) shows the full timeline;
//    the parts outside the trim are darker and playback isn't limited anymore,
//  • editable: the full timeline has start and end handles (trim in clip editing).
// ------------------------------------------------------------------------
// fullscreenTarget: the element that goes fullscreen (the player itself by default).
function createClipPlayer(root, { editable = false, onTrimChange = null, fullscreenTarget = null } = {}) {
  const VOLUME_KEY = "clipshare.volume";
  const TRIM_MIN_LEN = 0.5;
  const video = el("video", { playsinline: true, preload: "auto" });
  const status = el("div", { class: "cp-status", role: "status", hidden: true });
  const spin = el("span", { class: "spinner cp-buffering", "aria-hidden": "true" });
  const bigPlay = el("button", { class: "cp-big-play", type: "button", "aria-label": tx("clip.play") }, icon("play"));
  const osd = el("div", { class: "cp-osd", "aria-live": "polite" });
  const stage = el("div", { class: "cp-stage" }, [video, spin, bigPlay, osd, status]);

  const bufBox = el("span", { class: "cp-buffer", "aria-hidden": "true" });
  const progress = el("span", { class: "cp-progress" });
  const outL = el("span", { class: "cp-out cp-out-left" });
  const outR = el("span", { class: "cp-out cp-out-right" });
  const markS = el("span", { class: "cp-mark" });
  const markE = el("span", { class: "cp-mark" });
  const thumb = el("span", { class: "cp-thumb" });
  const track = el("div", { class: "cp-track" }, [bufBox, progress, outL, outR, markS, markE, thumb]);
  const timeline = el("div", {
    class: "cp-timeline", role: "slider", tabindex: "0", "aria-label": tx("cp.timeline"),
    title: editable ? null : tx("cp.timelineHint"),
  }, track);

  let hS = null;
  let hE = null;
  if (editable) {
    hS = el("span", { class: "cp-handle cp-handle-start", role: "slider", tabindex: "0", "aria-label": tx("cp.trimStart") });
    hE = el("span", { class: "cp-handle cp-handle-end", role: "slider", tabindex: "0", "aria-label": tx("cp.trimEnd") });
    track.append(hS, hE);
  }

  const playBtn = el("button", { class: "cp-btn", type: "button" });
  const timeEl = el("span", { class: "cp-time" });
  const modeBtn = el("button", { class: "cp-chip", type: "button", hidden: true });
  // Speed: a chip with the value opens a panel (slider + quick options), like in normal players.
  const PRESETS = [0.5, 0.75, 1, 1.25, 1.5, 2];
  const speedBtn = el("button", {
    class: "cp-chip cp-speed", type: "button", title: tx("cp.speedKeys"),
    "aria-haspopup": "true", "aria-expanded": "false",
  });
  const speedValue = el("strong", { class: "cp-pop-value" });
  const speedSlider = el("input", { class: "cp-speed-range", type: "range", min: "0.25", max: "2", step: "0.05", "aria-label": tx("cp.speed") });
  const presetBtns = PRESETS.map((v) => el("button", { class: "cp-preset", type: "button", "data-v": String(v), text: `${v}×` }));
  const speedPop = el("div", { class: "cp-pop", role: "group", "aria-label": tx("cp.speed"), hidden: true }, [
    el("div", { class: "cp-pop-head" }, [el("span", { text: tx("cp.speedShort") }), speedValue]),
    speedSlider,
    el("div", { class: "cp-presets" }, presetBtns),
  ]);
  const speedBox = el("span", { class: "cp-speed-box" }, [speedBtn, speedPop]);
  const muteBtn = el("button", { class: "cp-btn cp-mute", type: "button" });
  const vol = el("input", { class: "cp-volume", type: "range", min: "0", max: "1", step: "0.05", "aria-label": tx("cp.volume") });
  const fsBtn = el("button", { class: "cp-btn", type: "button" });
  // Discord Activity: the iframe has no Fullscreen API, so the button toggles a "pseudo fullscreen"
  // (the player fills the Activity window, class is-pfs).
  const pseudoFs = !!window.CLIPSHARE_ACTIVITY && !document.fullscreenEnabled;
  const canFullscreen = !!(document.fullscreenEnabled || video.webkitEnterFullscreen || pseudoFs);
  fsBtn.hidden = !canFullscreen;

  const controls = el("div", { class: "cp-controls" }, [
    el("div", { class: "cp-row" }, [playBtn, timeEl, el("span", { class: "cp-spacer" }), modeBtn, speedBox, muteBtn, vol, fsBtn]),
    timeline,
  ]);
  const wrap = el("div", { class: `cp${editable ? " cp-editable" : ""}`, tabindex: "-1" }, [stage, controls]);
  const fsEl = () => fullscreenTarget || wrap;
  root.replaceChildren(wrap);

  try {
    const saved = JSON.parse(localStorage.getItem(VOLUME_KEY) || "null");
    if (saved && isFinite(saved.v)) { video.volume = Math.min(1, Math.max(0, saved.v)); video.muted = !!saved.m; }
  } catch { /* no saved volume */ }

  const s = { start: 0, end: 0, duration: 0, trimmed: false, mode: "trim", ready: false, autoplay: false, previewing: false, initStart: 0, initEnd: 0 };
  let raf = 0;
  const clamp = (v, a, b) => Math.min(b, Math.max(a, v));
  // Length of the whole video: from the file (metadata); duration from the API only until it loads.
  const dur = () => (isFinite(video.duration) && video.duration > 0 ? video.duration : s.duration);
  const limited = () => !editable && s.trimmed && s.mode === "trim";
  const domain = () => (limited() ? [s.start, s.end] : [0, dur()]);

  // Switching trim <-> full timeline is animated smoothly: the drawn range of the timeline
  // moves to the target one in JS (all timeline elements together in one frame, without CSS
  // transitions, which would restart every frame during playback).
  // The logic (seeking, keys) always uses the target range domain().
  const VIEW_MS = 300;
  let viewAnim = null; // { from: [a, b], t0 }
  function viewDomain() {
    const to = domain();
    if (!viewAnim) return to;
    const t = (performance.now() - viewAnim.t0) / VIEW_MS;
    if (t >= 1) { viewAnim = null; return to; }
    const k = 1 - Math.pow(1 - t, 3); // ease-out
    const [fa, fb] = viewAnim.from;
    return [fa + (to[0] - fa) * k, fb + (to[1] - fb) * k];
  }

  function recompute() {
    const d = dur();
    if (d && (!s.end || s.end > d)) s.end = d;
    s.trimmed = !!d && s.end > s.start && (s.start > 0.05 || s.end < d - 0.05);
  }

  // Loaded parts of the video on the timeline (from video.buffered), only redrawn on a change.
  let bufKey = "";
  function bufferedRanges() {
    const out = [];
    const b = video.buffered;
    for (let i = 0; i < b.length; i++) out.push([b.start(i), b.end(i)]);
    return out;
  }
  function isBuffered(t) {
    return bufferedRanges().some(([a, b]) => t >= a - 0.05 && t <= b + 0.05);
  }
  // Only write the attribute on a change (every extra write slows the browser down, mainly Firefox with accessibility on).
  const setAttr = (n, k, v) => { if (n.getAttribute(k) !== v) n.setAttribute(k, v); };

  function renderBuffer(va, vb, pct) {
    const ranges = bufferedRanges();
    const key = `${ranges.map(([a, b]) => `${a.toFixed(1)}-${b.toFixed(1)}`).join("|")}@${va.toFixed(2)}-${vb.toFixed(2)}`;
    if (key === bufKey) return;
    bufKey = key;
    bufBox.replaceChildren(...ranges.map(([a, b]) => {
      const l = pct(a);
      const r = pct(b);
      return el("span", { class: "cp-buffer-seg", style: `left:${l}%;width:${Math.max(0, r - l)}%` });
    }));
  }

  function setStatus(text, isError = false) {
    status.hidden = !text;
    status.replaceChildren();
    if (!text) return;
    status.append(isError
      ? el("div", {}, [icon("alert"), el("p", { text, style: "margin-top:8px" })])
      : el("div", { style: "display:flex;gap:12px;align-items:center" }, [el("span", { class: "spinner", "aria-hidden": "true" }), text]));
  }

  // The button content only changes when the state changes. Redrawing it every frame would
  // swap the icon under the cursor between mouse down and mouse up -> the browser
  // throws away the "click" and the button would only work sometimes.
  function setBtn(btn, key, build) {
    if (btn.dataset.key === key) return;
    btn.dataset.key = key;
    btn.replaceChildren(...build());
  }

  function render() {
    const d = dur();
    const [va, vb] = viewDomain();
    const [a, b] = domain();
    const span = vb - va;
    const pct = (x) => (span > 0 ? clamp(((x - va) / span) * 100, 0, 100) : 0);
    const cur = video.currentTime || 0;
    const fullView = !limited();
    // In trim mode the dark parts are outside the timeline range (width 0), they slide out during the animation.
    const showOut = editable || s.trimmed;

    outL.style.width = showOut ? `${pct(s.start)}%` : "0%";
    outR.style.width = showOut ? `${100 - pct(s.end || d)}%` : "0%";
    markS.hidden = markE.hidden = !(s.trimmed && !editable && (fullView || viewAnim));
    markS.style.left = `${pct(s.start)}%`;
    markE.style.left = `${pct(s.end)}%`;
    progress.style.width = `${pct(cur)}%`;
    renderBuffer(va, vb, pct);
    thumb.style.left = `${pct(cur)}%`;

    setAttr(timeline, "aria-valuemin", String(Math.round(a)));
    setAttr(timeline, "aria-valuemax", String(Math.round(b)));
    setAttr(timeline, "aria-valuenow", String(Math.round(cur)));
    const rel = limited() ? cur - s.start : cur;
    const total = limited() ? s.end - s.start : d;
    setAttr(timeline, "aria-valuetext", tx("cp.timeOf", { cur: clock(rel), total: clock(total) }));
    const timeText = d ? `${clock(rel)} / ${clock(total)}` : "0:00 / 0:00";
    if (timeEl.textContent !== timeText) timeEl.textContent = timeText;

    const playing = !video.paused && !video.ended;
    wrap.classList.toggle("is-playing", playing);
    setBtn(playBtn, playing ? "pause" : "play", () => [icon(playing ? "pause" : "play")]);
    playBtn.setAttribute("aria-label", playing ? tx("cp.pauseK") : tx("cp.playK"));
    const silent = video.muted || video.volume === 0;
    setBtn(muteBtn, silent ? "off" : "on", () => [icon(silent ? "volume-x" : "volume")]);
    muteBtn.setAttribute("aria-label", video.muted ? tx("cp.unmuteM") : tx("cp.muteM"));
    const volStr = String(video.muted ? 0 : video.volume);
    if (vol.value !== volStr) vol.value = volStr;
    const rate = video.playbackRate || 1;
    setBtn(speedBtn, String(rate), () => [`${rate}×`]);
    speedBtn.setAttribute("aria-label", tx("cp.speedNamed", { rate }));
    speedBtn.classList.toggle("is-changed", rate !== 1);
    if (!speedPop.hidden) {
      speedValue.textContent = `${rate}×`;
      if (Number(speedSlider.value) !== rate) speedSlider.value = String(rate);
      speedSlider.setAttribute("aria-valuetext", `${rate}×`);
      for (const b of presetBtns) b.setAttribute("aria-pressed", String(Number(b.dataset.v) === rate));
    }
    const isFs = document.fullscreenElement === fsEl() || fsEl().classList.contains("is-pfs");
    wrap.classList.toggle("is-fs", isFs);
    setBtn(fsBtn, isFs ? "min" : "max", () => [icon(isFs ? "minimize" : "maximize")]);
    fsBtn.setAttribute("aria-label", isFs ? tx("cp.exitFsF") : tx("cp.fsF"));

    modeBtn.hidden = editable || !s.trimmed;
    if (!modeBtn.hidden) {
      modeBtn.setAttribute("aria-pressed", String(fullView));
      const modeText = fullView ? tx("cp.mode.full", { len: clock(s.end - s.start) }) : tx("cp.mode.trim", { len: clock(d) });
      setBtn(modeBtn, modeText, () => [icon("scissors", "icon-xs"), modeText]);
      modeBtn.title = fullView
        ? tx("cp.mode.fullTitle", { a: formatTime(s.start), b: formatTime(s.end) })
        : tx("cp.mode.trimTitle", { a: formatTime(s.start), b: formatTime(s.end), d: formatTime(d) });
    }

    if (editable) {
      hS.style.left = `${pct(s.start)}%`;
      hE.style.left = `${pct(s.end || d)}%`;
      for (const [h, v, lo, hi] of [[hS, s.start, 0, s.end - TRIM_MIN_LEN], [hE, s.end || d, s.start + TRIM_MIN_LEN, d]]) {
        setAttr(h, "aria-valuemin", String(Math.max(0, lo).toFixed(1)));
        setAttr(h, "aria-valuemax", String(Math.max(0, hi).toFixed(1)));
        setAttr(h, "aria-valuenow", String(v.toFixed(1)));
        setAttr(h, "aria-valuetext", formatTime(v));
      }
    }
  }

  // Switching trim <-> full timeline (with a smooth timeline animation).
  function setMode(mode) {
    if (s.mode === mode) return;
    const from = viewDomain();
    s.mode = mode;
    viewAnim = { from, t0: performance.now() }; // short horizontal move of the timeline, stays on even with "reduce motion"
    if (limited() && (video.currentTime < s.start || video.currentTime > s.end)) video.currentTime = s.start;
    render();
    if (viewAnim && !raf) raf = requestAnimationFrame(tick);
  }

  function enforceLimits() {
    if (limited() && video.currentTime >= s.end) { video.pause(); video.currentTime = s.end; }
    // Editor: if playback started inside the trim, only the trim plays; from outside the whole clip plays.
    if (s.previewing && video.currentTime >= (s.end || dur())) { video.pause(); s.previewing = false; video.currentTime = s.start; }
  }

  function tick() {
    enforceLimits();
    render();
    raf = !video.paused || viewAnim ? requestAnimationFrame(tick) : 0;
  }

  function seekTo(t) {
    const d = dur();
    let v = clamp(t, 0, d || t);
    if (limited()) v = clamp(v, s.start, s.end);
    video.currentTime = v;
    render();
  }

  let osdTimer = 0;
  function showOsd(text) {
    osd.textContent = text;
    osd.classList.add("is-visible");
    clearTimeout(osdTimer);
    osdTimer = setTimeout(() => osd.classList.remove("is-visible"), 900);
  }

  function volumeStep(delta) {
    const v = clamp(Math.round(((video.muted ? 0 : video.volume) + delta) * 100) / 100, 0, 1);
    video.volume = v;
    video.muted = v === 0;
    showOsd(v === 0 ? tx("cp.muted") : tx("cp.volumePct", { n: Math.round(v * 100) }));
  }

  function toggle() {
    if (!s.ready) return;
    if (video.paused || video.ended) video.play().catch(() => {});
    else video.pause();
  }

  function toggleFullscreen() {
    const target = fsEl();
    if (pseudoFs) {
      target.classList.toggle("is-pfs");
      if (!wrap.contains(document.activeElement)) wrap.focus({ preventScroll: true });
      render();
      wake();
      return;
    }
    if (document.fullscreenElement === target) {
      screen.orientation?.unlock?.();
      document.exitFullscreen?.();
    } else if (target.requestFullscreen) {
      target.requestFullscreen().then(() => {
        // focus into the player: keys keep working and the sidebar doesn't stay open because of focus
        if (!wrap.contains(document.activeElement)) wrap.focus({ preventScroll: true });
        // on a phone rotate to landscape if the video is landscape
        if (matchMedia?.("(pointer: coarse)").matches && video.videoWidth > video.videoHeight) {
          screen.orientation?.lock?.("landscape").catch(() => {});
        }
      }).catch(() => {});
    } else {
      video.webkitEnterFullscreen?.(); // iPhone: only the video itself can go fullscreen
    }
  }

  const SPEED_MIN = 0.25;
  const SPEED_MAX = 2;
  function setSpeed(v, osd = true) {
    v = clamp(Math.round(v * 20) / 20, SPEED_MIN, SPEED_MAX);
    if (Math.abs(v - 1) < 0.04) v = 1; // it "sticks" around 1x
    video.playbackRate = video.defaultPlaybackRate = v;
    if (osd) showOsd(tx("cp.speedOsd", { v }));
    render();
  }
  const changeSpeed = (dir) => setSpeed(video.playbackRate + dir * 0.25);

  function seekBy(delta) {
    if (!s.ready) return;
    seekTo(video.currentTime + delta);
    showOsd(delta < 0 ? `−${Math.abs(delta)} s` : `+${delta} s`);
  }

  // ---- video ----
  video.addEventListener("loadedmetadata", () => {
    if (isFinite(video.duration) && video.duration > 0) s.duration = video.duration;
    recompute();
    if ((limited() || editable) && s.start > 0) video.currentTime = s.start;
    if (editable && !s.initEnd) s.initEnd = s.end;
    render();
    if (s.autoplay) video.play().catch(() => {});
  });
  video.addEventListener("play", () => {
    if (limited() && (video.currentTime >= s.end - 0.05 || video.currentTime < s.start - 0.05)) video.currentTime = s.start;
    if (editable) s.previewing = video.currentTime >= s.start - 0.05 && video.currentTime < (s.end || dur()) - 0.05;
    if (!raf) raf = requestAnimationFrame(tick);
    render();
  });
  video.addEventListener("pause", () => { s.previewing = false; render(); });
  video.addEventListener("ended", render);
  video.addEventListener("timeupdate", () => { enforceLimits(); if (!raf) render(); });
  video.addEventListener("seeked", render);
  video.addEventListener("progress", render);
  video.addEventListener("loadeddata", render);
  // Jumping to an already loaded part shouldn't look like loading; spinner only when data is missing.
  // A local file (blob:) is available right away, so there's no "loading" to show.
  const isLocalSrc = () => /^blob:/.test(video.currentSrc || video.getAttribute("src") || "");
  let seekSpin = 0;
  video.addEventListener("seeking", () => {
    clearTimeout(seekSpin);
    if (!isLocalSrc() && !isBuffered(video.currentTime)) seekSpin = setTimeout(() => { if (video.seeking) wrap.classList.add("is-buffering"); }, 150);
  });
  video.addEventListener("seeked", () => clearTimeout(seekSpin));
  video.addEventListener("volumechange", () => {
    render();
    try { localStorage.setItem(VOLUME_KEY, JSON.stringify({ v: video.volume, m: video.muted })); } catch { /* doesn't matter */ }
  });
  video.addEventListener("waiting", () => { if (!isLocalSrc()) wrap.classList.add("is-buffering"); });
  for (const ev of ["playing", "canplay", "seeked", "pause", "emptied"]) video.addEventListener(ev, () => wrap.classList.remove("is-buffering"));
  video.addEventListener("error", () => { if (video.getAttribute("src")) setStatus(tx("cp.playFailed"), true); });
  document.addEventListener("fullscreenchange", render);
  // Esc closes the pseudo fullscreen before it closes the clip dialog
  if (pseudoFs) {
    document.addEventListener("keydown", (e) => {
      const t = fsEl();
      if (e.key !== "Escape" || !t.classList.contains("is-pfs")) return;
      e.preventDefault(); e.stopPropagation();
      t.classList.remove("is-pfs");
      render();
      wake();
    }, true);
  }

  // Fullscreen: the controls are transparent over the video and slide down after 3 s without mouse movement / touch.
  // On touch the first tap on hidden controls only shows them (doesn't pause the video).
  let idleT = 0;
  let revealOnly = false;
  function wake() {
    clearTimeout(idleT);
    wrap.classList.remove("is-idle");
    if (wrap.classList.contains("is-fs") && !video.paused && speedPop.hidden) {
      idleT = setTimeout(() => {
        if (controls.matches(":hover") || controls.contains(document.activeElement)) wake(); // the mouse is over the controls
        else wrap.classList.add("is-idle");
      }, 3000);
    }
  }
  document.addEventListener("fullscreenchange", wake);
  video.addEventListener("play", wake);
  video.addEventListener("pause", wake);
  wrap.addEventListener("pointermove", wake);
  wrap.addEventListener("keydown", wake, true);
  wrap.addEventListener("pointerdown", (e) => {
    revealOnly = e.pointerType === "touch" && wrap.classList.contains("is-idle");
    wake();
  }, true);

  // ---- controls ----
  // Mouse: click = play/pause, double click = fullscreen.
  // Touch: tap = play/pause, double tap left/right = -10 s / +10 s.
  let pointerType = "mouse";
  let lastTap = 0;
  let tapTimer = 0;
  stage.addEventListener("pointerdown", (e) => { pointerType = e.pointerType || "mouse"; });
  stage.addEventListener("click", (e) => {
    if (e.target !== video) return;
    if (revealOnly) { revealOnly = false; return; }
    if (pointerType !== "touch") { toggle(); return; }
    const now = Date.now();
    if (now - lastTap < 300) {
      clearTimeout(tapTimer);
      lastTap = 0;
      const r = stage.getBoundingClientRect();
      seekBy(e.clientX < r.left + r.width / 2 ? -10 : 10);
      return;
    }
    lastTap = now;
    tapTimer = setTimeout(toggle, 260);
  });
  stage.addEventListener("dblclick", (e) => { if (e.target === video && pointerType !== "touch") toggleFullscreen(); });
  bigPlay.addEventListener("click", (e) => { e.stopPropagation(); toggle(); });
  playBtn.addEventListener("click", toggle);
  muteBtn.addEventListener("click", () => {
    if (video.muted || video.volume === 0) { video.muted = false; if (video.volume === 0) video.volume = 0.6; showOsd(tx("cp.volumePct", { n: Math.round(video.volume * 100) })); }
    else { video.muted = true; showOsd(tx("cp.muted")); }
  });
  vol.addEventListener("input", () => { video.volume = Number(vol.value); video.muted = video.volume === 0; });
  fsBtn.addEventListener("click", toggleFullscreen);
  function setSpeedPop(open) {
    speedPop.hidden = !open;
    speedBtn.setAttribute("aria-expanded", String(open));
    if (open) {
      render();
      document.addEventListener("pointerdown", outsidePop, true);
    } else document.removeEventListener("pointerdown", outsidePop, true);
  }
  function outsidePop(e) { if (!speedBox.contains(e.target)) setSpeedPop(false); }
  // After using the mouse the focus goes back to the player (space then plays/pauses), after the keyboard to the chip.
  const refocus = (e) => (e.detail > 0 ? timeline : speedBtn).focus({ preventScroll: true });
  speedBtn.addEventListener("click", (e) => {
    const open = speedPop.hidden;
    setSpeedPop(open);
    if (open) speedSlider.focus({ preventScroll: true });
    else refocus(e);
  });
  speedSlider.addEventListener("input", () => setSpeed(Number(speedSlider.value), false));
  for (const b of presetBtns) {
    b.addEventListener("click", (e) => { setSpeed(Number(b.dataset.v), false); setSpeedPop(false); refocus(e); });
  }
  speedBox.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && !speedPop.hidden) { e.preventDefault(); e.stopPropagation(); setSpeedPop(false); speedBtn.focus(); }
  });
  modeBtn.addEventListener("click", () => setMode(s.mode === "trim" ? "full" : "trim"));

  // Seeking on the timeline. Dragging past the edge of the trimmed part -> full timeline.
  timeline.addEventListener("pointerdown", (e) => {
    if (!s.ready || e.button > 0 || e.target === hS || e.target === hE) return;
    e.preventDefault();
    timeline.focus();
    const wasPlaying = !video.paused;
    video.pause();
    wrap.classList.add("is-dragging");
    timeline.setPointerCapture(e.pointerId);
    const at = (ev) => {
      const r = track.getBoundingClientRect();
      const ratio = (ev.clientX - r.left) / r.width;
      if (limited() && (ratio < -0.01 || ratio > 1.01)) setMode("full");
      const [a, b] = domain();
      seekTo(a + clamp(ratio, 0, 1) * (b - a));
    };
    at(e);
    const stop = () => {
      timeline.removeEventListener("pointermove", at);
      timeline.removeEventListener("pointerup", stop);
      timeline.removeEventListener("pointercancel", stop);
      wrap.classList.remove("is-dragging");
      if (wasPlaying) video.play().catch(() => {});
    };
    timeline.addEventListener("pointermove", at);
    timeline.addEventListener("pointerup", stop);
    timeline.addEventListener("pointercancel", stop);
  });
  timeline.addEventListener("keydown", (e) => {
    if (!s.ready) return;
    const cur = video.currentTime;
    const step = e.shiftKey ? 1 : 5;
    if (e.key === "ArrowLeft") {
      // At the start of the trim another step to the left shows the full timeline.
      if (limited() && cur <= s.start + 0.05) setMode("full");
      seekTo(cur - step);
    } else if (e.key === "ArrowRight") {
      if (limited() && cur >= s.end - 0.05) setMode("full");
      seekTo(cur + step);
    } else if (e.key === "Home") seekTo(domain()[0]);
    else if (e.key === "End") seekTo(domain()[1]);
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
  wrap.addEventListener("keydown", (e) => {
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    // Sliders don't use space, so it can play/pause even after changing the speed or volume.
    if (e.target === vol || e.target === speedSlider) {
      if (e.key === " " || e.key.toLowerCase() === "k") { e.preventDefault(); e.stopPropagation(); toggle(); }
      return;
    }
    if (speedPop.contains(e.target)) return;
    const k = e.key.toLowerCase();
    const onButton = e.target.closest("button");
    if (k === "k" || (k === " " && !onButton)) { e.preventDefault(); e.stopPropagation(); toggle(); }
    else if (k === "arrowup" || k === "arrowdown") { e.preventDefault(); e.stopPropagation(); volumeStep(k === "arrowup" ? 0.05 : -0.05); }
    else if (k === "m") { e.preventDefault(); muteBtn.click(); }
    else if (k === "f") { e.preventDefault(); toggleFullscreen(); }
    else if (e.key === "<" || e.key === ">") { e.preventDefault(); changeSpeed(e.key === ">" ? 1 : -1); }
    else if (k === "j") { e.preventDefault(); seekBy(-10); }
    else if (k === "l") { e.preventDefault(); seekBy(10); }
  });

  // ---- trim handles (editable) ----
  function setTrimValue(which, v, seek) {
    const d = dur();
    if (!d) return;
    v = Math.round(v * 10) / 10;
    if (which === "start") s.start = clamp(v, 0, Math.max(0, (s.end || d) - TRIM_MIN_LEN));
    else s.end = clamp(v, s.start + TRIM_MIN_LEN, d);
    recompute();
    if (seek) video.currentTime = s[which];
    render();
    onTrimChange?.();
  }

  // After releasing a handle the selection plays by itself: from the start, for the end the last 3 s.
  let previewTimer = 0;
  function autoPreview(which) {
    clearTimeout(previewTimer);
    if (!s.ready) return;
    const end = s.end || dur();
    s.previewing = true;
    video.currentTime = which === "end" ? Math.max(s.start, end - 3) : s.start;
    video.play().catch(() => { s.previewing = false; });
  }

  if (editable) {
    for (const [h, which] of [[hS, "start"], [hE, "end"]]) {
      h.addEventListener("pointerdown", (e) => {
        if (!s.ready) return;
        e.preventDefault();
        e.stopPropagation();
        h.focus();
        video.pause();
        h.setPointerCapture(e.pointerId);
        wrap.classList.add("is-dragging");
        const move = (ev) => {
          const r = track.getBoundingClientRect();
          setTrimValue(which, ((ev.clientX - r.left) / r.width) * dur(), true);
        };
        const stop = () => {
          h.removeEventListener("pointermove", move);
          h.removeEventListener("pointerup", stop);
          h.removeEventListener("pointercancel", stop);
          wrap.classList.remove("is-dragging");
          autoPreview(which);
        };
        h.addEventListener("pointermove", move);
        h.addEventListener("pointerup", stop);
        h.addEventListener("pointercancel", stop);
      });
      h.addEventListener("keydown", (e) => {
        if (!s.ready) return;
        const d = dur();
        const step = e.shiftKey ? 1 : 0.1;
        let v = which === "start" ? s.start : (s.end || d);
        if (e.key === "ArrowLeft") v -= step;
        else if (e.key === "ArrowRight") v += step;
        else if (e.key === "PageDown") v -= 5;
        else if (e.key === "PageUp") v += 5;
        else if (e.key === "Home") v = 0;
        else if (e.key === "End") v = d;
        else return;
        e.preventDefault();
        e.stopPropagation();
        video.pause();
        setTrimValue(which, v, true);
        clearTimeout(previewTimer);
        previewTimer = setTimeout(() => autoPreview(which), 600);
      });
    }
  }

  // A GIF as the poster would keep playing -> only its first frame is used.
  let posterSeq = 0;
  function setPoster(url) {
    const seq = ++posterSeq;
    video.removeAttribute("poster");
    if (!url) return;
    if (!isGifUrl(url)) { video.poster = url; return; }
    gifFirstFrame(url).then((still) => { if (still && seq === posterSeq) video.poster = still; });
  }

  render();

  return {
    video,
    load({ src, start = 0, end = 0, duration = 0, autoplay = false, poster = null }) {
      s.start = Number(start) || 0;
      s.end = Number(end) > s.start ? Number(end) : 0;
      s.duration = Math.max(Number(duration) || 0, s.end); // never shorter than the end of the trim
      s.mode = "trim";
      viewAnim = null;
      s.ready = true;
      s.autoplay = autoplay;
      s.previewing = false;
      recompute();
      s.initStart = s.start;
      s.initEnd = s.end;
      setStatus(null);
      setPoster(poster);
      video.defaultPlaybackRate = video.playbackRate = 1;
      video.src = src;
      render();
    },
    // Pause that also works for a video that is still loading: cancels autoplay.
    hold() {
      s.autoplay = false;
      video.pause();
    },
    clear() {
      video.pause();
      video.removeAttribute("src");
      video.defaultPlaybackRate = video.playbackRate = 1;
      setPoster(null);
      video.load();
      viewAnim = null;
      Object.assign(s, { start: 0, end: 0, duration: 0, trimmed: false, mode: "trim", ready: false, autoplay: false, previewing: false, initStart: 0, initEnd: 0 });
      wrap.classList.remove("is-buffering", "is-playing", "is-idle");
      clearTimeout(idleT);
      setStatus(null);
      render();
    },
    setStatus,
    toggle,
    volumeStep,
    toggleFullscreen,
    pause: () => video.pause(),
    isReady: () => s.ready,
    values: () => ({ start: Math.round(s.start * 1000) / 1000, end: Math.round((s.end || dur()) * 1000) / 1000 }),
    changed: () => s.ready && (Math.abs(s.start - s.initStart) > 0.05 || Math.abs((s.end || dur()) - (s.initEnd || dur())) > 0.05),
    commit() { s.initStart = s.start; s.initEnd = s.end; },
    focus: () => (editable ? hS : timeline).focus(),
  };
}
