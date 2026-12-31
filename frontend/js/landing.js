// Clipshare: landing.js (only index.html, after config.js, lang/*.js and i18n.js)
// Clip story: the window on the right changes based on which step the text is at while scrolling.
// The rest is the instance name from config.js, language, menu and copying.
"use strict";

(() => {
  const cfg = window.CLIPSHARE_CONFIG || {};
  const $ = (id) => document.getElementById(id);
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  // ── Real recording ────────────────────────────────────────────────────────────
  // One silent looped video with all three views next to each other, so they can't get out of sync.
  // Each window draws its own part of it. Until it loads, the first frame is shown as a picture.
  const VIDEO = "landing/multipov.mp4";
  const STILL = "landing/multipov.webp";
  const VIEWS = { // [x, y, width, height] in the video
    clip: [0, 0, 880, 550], // the main clip that goes through the whole story (from the game to multi-POV)
    pov2: [880, 0, 440, 275], // two more views of the same moment (step 5)
    pov3: [880, 275, 440, 275],
  };

  // Made up names in the demos by language (1 Karel, 2 Míša, 3 Ondra, 4 Tom)
  const NAMES = [null, tx("land.demo.n1"), tx("land.demo.n2"), tx("land.demo.n3"), tx("land.demo.n4")];
  document.querySelectorAll("[data-n]").forEach((n) => { n.textContent = NAMES[n.dataset.n]; });
  document.querySelectorAll("[data-ini]").forEach((n) => { n.textContent = NAMES[n.dataset.ini][0]; });

  // ── Story: step based on the text in the middle of the screen ─────────────────
  const stage = $("stage");
  const screen = stage.querySelector(".screen");
  const hclip = $("hclip");

  // The clip travels to its place (data-slot) in the layer of the current step; steps 0 and 1 = the whole window
  function placeClip() {
    const n = Number(stage.dataset.step);
    const slot = stage.querySelector(`[data-slot="${n}"]`);
    let x = 0, y = 0, w = screen.clientWidth, h = screen.clientHeight, r = "0px";
    if (slot) {
      w = slot.offsetWidth;
      h = slot.offsetHeight;
      for (let el = slot; el && el !== screen; el = el.offsetParent) { x += el.offsetLeft; y += el.offsetTop; }
      r = getComputedStyle(slot).borderRadius;
    }
    Object.assign(hclip.style, { left: `${x}px`, top: `${y}px`, width: `${w}px`, height: `${h}px`, borderRadius: r });
  }
  new ResizeObserver(() => {
    hclip.classList.remove("ready");
    placeClip();
    requestAnimationFrame(() => { if (!reduced) hclip.classList.add("ready"); });
  }).observe(screen);
  const dots = [...$("dots").children];
  const steps = [...document.querySelectorAll(".txt[data-step]")];


  function setStep(n) {
    if (stage.dataset.step === String(n)) return;
    stage.dataset.step = String(n);
    if (n !== 1) stopReplay();
    placeClip();
    dots.forEach((d, i) => d.classList.toggle("on", i < n));
  }

  // The still picture is there right away, the video takes over once it plays
  const version = new URL(document.currentScript.src).search; // same ?v= as this script, so a new recording gets past the cache
  const views = [...document.querySelectorAll("[data-media]")].map((el) => {
    const c = el.querySelector("canvas");
    const view = VIEWS[el.dataset.media];
    c.width = view[2];
    c.height = view[3];
    return { g: c.getContext("2d"), view, main: el === hclip };
  });
  const paint = (src, all) => {
    for (const { g, view, main } of views) {
      if (all || main) g.drawImage(src, ...view, 0, 0, view[2], view[3]);
    }
  };

  const video = document.createElement("video");
  let playing = false;
  const still = new Image();
  still.onload = () => { if (!playing) paint(still, true); };
  still.src = `/${STILL}${version}`;

  video.muted = video.loop = video.playsInline = true;
  video.preload = "auto";
  const bars = stage.querySelectorAll(".hbar i, .tl i");
  const clock = (t) => `0:${String(Math.floor(t)).padStart(2, "0")}`;
  let last = -1;
  const draw = () => {
    if (replay) drawReplay();
    if (video.currentTime !== last && video.readyState >= 2) {
      last = video.currentTime;
      paint(video, Number(stage.dataset.step) === 5);
      if (!replay && Number(stage.dataset.step) < 2) remember();
      for (const b of bars) b.style.width = `${(last / video.duration) * 100}%`;
      $("tl-now").textContent = clock(last);
    }
    requestAnimationFrame(draw);
  };
  video.addEventListener("loadeddata", () => {
    playing = true;
    paint(video, true);
    for (const b of bars) b.style.animation = "none";
    $("tl-len").textContent = clock(video.duration);
    draw();
    if (!reduced) video.play().catch(() => {});
  }, { once: true });
  video.addEventListener("error", () => video.remove(), { once: true });
  // From the root, the page runs on /en/ too. Downloaded whole: going back in the video
  // would otherwise need a server that can send a part of a file
  const src = `/${VIDEO}${version}`;
  fetch(src)
    .then((r) => (r.ok ? r.blob() : Promise.reject(r.status)))
    .then((file) => { video.src = URL.createObjectURL(file); })
    .catch(() => { video.src = src; });
  hclip.prepend(video); // invisible, but in the page: otherwise some phones don't play it

  // ── The key: saves a clip like the app does ────────────────────────────────────────
  // The last seconds of the picture are kept while the game runs. The key plays them back fast,
  // then the video goes on from there, so the clip ends exactly where the game was.
  const KEEP = 5; // seconds, the app keeps 30 or more
  const STEP = 0.1;
  const seconds = []; // [{ time, picture }], the oldest first
  const main = views.find((v) => v.main);
  const beep = new Audio(`/landing/saved.mp3${version}`);
  beep.volume = 0.35;
  const tryBtn = $("try");
  let replay = null, sayAgain;
  const since = (from) => (video.currentTime - from + video.duration) % video.duration;

  function remember() {
    const newest = seconds[seconds.length - 1];
    if (newest && since(newest.time) < STEP) return;
    const picture = seconds.length > KEEP / STEP ? seconds.shift().picture : document.createElement("canvas");
    if (!picture.width || picture.width !== 352) { picture.width = 352; picture.height = 220; }
    picture.getContext("2d").drawImage(video, ...main.view, 0, 0, 352, 220);
    seconds.push({ time: video.currentTime, picture });
  }

  function drawReplay() {
    const bar = $("replay-bar");
    if (replay.back) {
      const done = (performance.now() - replay.start) / 700;
      if (done < 1) {
        const { picture } = seconds[Math.round((1 - done) * (seconds.length - 1))];
        main.g.drawImage(picture, 0, 0, main.view[2], main.view[3]);
        bar.style.transform = `scaleX(${1 - done})`;
        return;
      }
      replay.back = false;
      hclip.classList.remove("back");
      video.currentTime = replay.from;
      video.play().catch(() => {});
      return;
    }
    if (video.seeking) return;
    let at = since(replay.from);
    if (at > video.duration - 0.5) at = 0; // the video landed a bit before the place
    bar.style.transform = `scaleX(${Math.min(1, at / replay.length)})`;
    if (at >= replay.length) stopReplay();
  }

  function stopReplay() {
    if (!replay) return;
    if (replay.back) video.play().catch(() => {});
    replay = null;
    seconds.length = 0;
    hclip.classList.remove("again", "back");
  }

  function saveClip() {
    beep.currentTime = 0;
    beep.play().catch(() => {}); // the page works without the sound too
    clearTimeout(sayAgain);
    $("try-say").textContent = tx("land.try.done");
    sayAgain = setTimeout(() => { $("try-say").textContent = tx("land.try.go"); }, 5000);
    if (reduced) return;
    stage.querySelector(".flash").animate([{ opacity: 0.45 }, { opacity: 0 }], { duration: 450, easing: "ease-out" });
    if (replay || video.paused || seconds.length < 2 || since(seconds[0].time) < 1) return;
    replay = { back: true, start: performance.now(), from: seconds[0].time, length: since(seconds[0].time) };
    video.pause();
    hclip.classList.add("again", "back");
  }
  tryBtn.addEventListener("click", saveClip);

  // C and not F8: Medal and Clipshare listen to F8 everywhere and would save a real clip.
  // Only while the key is on the screen
  document.addEventListener("keydown", (e) => {
    if (e.key.toLowerCase() !== "c" || e.ctrlKey || e.altKey || e.shiftKey || e.metaKey) return;
    const r = tryBtn.getBoundingClientRect();
    if (stage.dataset.step !== "1" || r.bottom < 0 || r.top > window.innerHeight) return;
    e.preventDefault();
    if (e.repeat) return;
    tryBtn.classList.add("down");
    setTimeout(() => tryBtn.classList.remove("down"), 140);
    saveClip();
  });

  if ("IntersectionObserver" in window) {
    const story = new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (e.isIntersecting) setStep(Number(e.target.dataset.step));
        else if (e.target === steps[0] && e.boundingClientRect.top > 0) setStep(0);
      }
    }, { rootMargin: "-50% 0px -50% 0px" });
    steps.forEach((el) => story.observe(el));
  }

  // ── Price per month: Medal Premium for everyone vs one B2 bill ───────────────
  // Clipshare = the bill after 2 years of clips (the first months are cheaper). Everyone uploads
  // ~2.5 GB a month (AV1), B2 costs $6.95 per TB a month, the first 10 GB are free.
  const MONTHS = 24;
  const GB_PER_PERSON = 2.5;
  const B2_PER_GB = 6.95 / 1000;
  const B2_FREE_GB = 10;
  const MEDAL = 9.99;
  const money = new Intl.NumberFormat(LOCALE, { style: "currency", currency: "USD", currencyDisplay: "narrowSymbol", minimumFractionDigits: 2, maximumFractionDigits: 2 });
  const ppl = $("ppl");

  function showCost() {
    const n = Number(ppl.value);
    const gb = n * GB_PER_PERSON * MONTHS;
    const medal = n * MEDAL;
    const ours = Math.max(0, gb - B2_FREE_GB) * B2_PER_GB;
    // Fixed scale (full width = the biggest group), so the bar grows with the slider
    const full = Number(ppl.max) * MEDAL;
    $("ppl-out").textContent = n;
    $("sum-medal").textContent = money.format(medal);
    $("sum-ours").textContent = money.format(ours);
    $("bar-medal").style.width = `${(medal / full) * 100}%`;
    $("bar-ours").style.width = `${(ours / full) * 100}%`;
    $("ours-sub").textContent = n > 1 ? tx("land.cost.oursSub", { v: money.format(ours / n) }) : tx("land.cost.oursSolo");
    $("cost-note").textContent = tx("land.cost.note", { gb });
  }
  ppl.addEventListener("input", showCost);
  showCost();

  // ── Instance name (build variable INSTANCE_NAME -> config.js) ────────────────
  const name = String(cfg.instanceName || "").trim();
  if (name) {
    const login = $("login-name");
    login.textContent = tx("land.loginTo", { name });
    login.hidden = false;
    login.parentElement.title = login.textContent; // a long name gets cut off
    $("foot-tag").textContent = tx("land.footer.instance", { name });
  }

  // The tab says only Clipshare, the longer title in index.html is for search engines and link previews
  document.title = "Clipshare";

  // ── Language ──────────────────────────────────────────────────────────────────
  const langs = availableLangs();
  const next = langs[(langs.findIndex((l) => l.code === LANG) + 1) % langs.length];
  const langBtn = $("lang");
  // On the web every language has its own address (build-landing.js). Locally without a build
  // there's only one page and it switches by reloading.
  const pageLang = document.documentElement.dataset.pageLang;
  // The build picks the pictures of the app by language, without it they are switched here.
  if (!pageLang && LANG !== "cs") {
    document.querySelectorAll('img[src*="/landing/app-"]').forEach((i) => { i.src = i.getAttribute("src").replace("-cs.webp", `-${LANG}.webp`); });
  }
  langBtn.textContent = next.code.toUpperCase();
  langBtn.setAttribute("aria-label", next.name);
  langBtn.addEventListener("click", (e) => {
    if (pageLang) saveLang(next.code); // the link still works normally
    else { e.preventDefault(); setLang(next.code); }
  });

  // Browser in another language than the page: offer the other version, don't redirect
  const preferred = preferredLang();
  if (pageLang && preferred !== pageLang) {
    const hint = $("lang-hint");
    hint.textContent = I18N.packs[preferred].strings["land.langHint"];
    hint.href = document.querySelector(`link[hreflang="${preferred}"]`).getAttribute("href").replace(/^https:\/\/[^/]+/, "");
    hint.lang = preferred;
    hint.hidden = false;
    hint.addEventListener("click", () => saveLang(preferred));
  }

  // ── Header and menu ───────────────────────────────────────────────────────────
  const top = document.querySelector(".top");
  const menu = $("menu");
  const setMenu = (open) => {
    top.classList.toggle("open", open);
    menu.setAttribute("aria-expanded", String(open));
    menu.setAttribute("aria-label", tx(open ? "land.menuClose" : "land.menuOpen"));
  };
  menu.addEventListener("click", () => setMenu(!top.classList.contains("open")));
  $("nav").addEventListener("click", (e) => { if (e.target.closest("a")) setMenu(false); });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && top.classList.contains("open")) { setMenu(false); menu.focus(); }
  });
  const onScroll = () => top.classList.toggle("scrolled", window.scrollY > 8);
  // Download in the header steps in when no big download button is in sight.
  if ("IntersectionObserver" in window) {
    const seen = new Set();
    const big = new IntersectionObserver((entries) => {
      entries.forEach((e) => (e.isIntersecting ? seen.add(e.target) : seen.delete(e.target)));
      $("grab").classList.toggle("on", !seen.size);
    });
    document.querySelectorAll('main a[href$="/releases/latest"]').forEach((a) => big.observe(a));
  }
  window.addEventListener("scroll", onScroll, { passive: true });
  onScroll();

  // ── Copying ───────────────────────────────────────────────────────────────────
  // navigator.clipboard only works on https (and localhost), otherwise a fallback through a textarea.
  async function copy(text) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      const ta = document.createElement("textarea");
      ta.value = text;
      ta.setAttribute("readonly", "");
      ta.style.cssText = "position:fixed;opacity:0;top:0;left:0";
      document.body.append(ta);
      ta.select();
      let ok = false;
      try { ok = document.execCommand("copy"); } catch { /* doesn't work */ }
      ta.remove();
      return ok;
    }
  }

  function flash(btn, key) {
    const label = btn.querySelector("span") || btn;
    clearTimeout(btn._t);
    if (!btn._old) btn._old = label.textContent;
    label.textContent = tx(key);
    btn._t = setTimeout(() => { label.textContent = btn._old; btn._old = null; }, 2000);
  }

  $("copy-cmd").addEventListener("click", async (e) => {
    const btn = e.currentTarget;
    const ok = await copy("git clone https://github.com/petikwastaken/clipshare.git\ncd clipshare\nsudo ./setup.sh\n");
    flash(btn, ok ? "land.srv.copied" : "land.copyFailed");
  });

  $("share").addEventListener("click", async (e) => {
    const btn = e.currentTarget;
    const url = location.origin + location.pathname.replace(/index\.html$/, "");
    if (navigator.share && window.matchMedia("(pointer: coarse)").matches) {
      try { await navigator.share({ title: "Clipshare", url }); return; } catch (err) { if (err?.name === "AbortError") return; }
    }
    flash(btn, (await copy(url)) ? "land.pass.copied" : "land.copyFailed");
  });
})();
