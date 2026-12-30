// Clipshare: landing.js (only index.html, after config.js, lang/*.js and i18n.js)
// Clip story: the window on the right changes based on which step the text is at while scrolling.
// The drawn scenes stand in for real recordings (see MEDIA), then there's the instance
// name from config.js, language, menu and copying.
"use strict";

(() => {
  const cfg = window.CLIPSHARE_CONFIG || {};
  const $ = (id) => document.getElementById(id);
  const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;

  // ── Real recordings ───────────────────────────────────────────────────────────
  // The window plays these instead of the drawing: short, no sound, looped. Empty or not loaded = drawing.
  // All three videos: same length and starting at the same moment of the game.
  const MEDIA = {
    clip: "landing/clip.mp4", // the main clip that goes through the whole story (from the game to multi-POV)
    pov2: "landing/pov2.mp4", // two more views of the same moment (step 5)
    pov3: "landing/pov3.mp4",
  };

  // Made up names in the demos by language (1 Karel, 2 Míša, 3 Ondra, 4 Tom)
  const NAMES = [null, tx("land.demo.n1"), tx("land.demo.n2"), tx("land.demo.n3"), tx("land.demo.n4")];
  document.querySelectorAll("[data-n]").forEach((n) => { n.textContent = NAMES[n.dataset.n]; });
  document.querySelectorAll("[data-ini]").forEach((n) => { n.textContent = NAMES[n.dataset.ini][0]; });

  // ── Drawn scenes: the same moment from three views ────────────────────────────
  const SCENES = [
    { sky: ["#1f2d58", "#e0866a"], sun: "#ffd2a1", far: "#6d5d82", wall: "#2b2739", side: "#211e2c", lit: "#e0a48a", ground: "#15131b", line: "#2b2736",
      horizon: 104, sunX: 236, blocks: [[18, 70, 46], [96, 34, 70], [196, 86, 38], [286, 40, 58]], mark: [128, 30, 2] },
    { sky: ["#13394a", "#86c2b6"], sun: "#e9fff4", far: "#4c8088", wall: "#1c3440", side: "#152832", lit: "#9fd6c8", ground: "#0e1b20", line: "#1d3139",
      horizon: 94, sunX: 70, blocks: [[0, 54, 60], [150, 64, 52], [222, 30, 76], [262, 58, 40]], mark: [174, 38, 3] },
    { sky: ["#36275a", "#d397b8"], sun: "#ffe0ec", far: "#7a6094", wall: "#2a2141", side: "#1f1832", lit: "#e3a9c8", ground: "#140f1f", line: "#291f38",
      horizon: 110, sunX: 150, blocks: [[30, 44, 64], [84, 92, 34], [236, 70, 56]], mark: [112, 70, 1] },
  ];

  let gid = 0;
  const HUD = `<svg viewBox="0 0 320 180" preserveAspectRatio="xMidYMid slice" aria-hidden="true">`
    + `<g stroke="#F2F2F3" stroke-width="1.5" stroke-linecap="round"><path d="M160 84v-5M160 96v5M154 90h-5M166 90h5"/></g>`
    + `<g font-family="IBM Plex Mono, monospace" font-size="9" fill="#F2F2F3"><text x="34" y="164">100</text><text x="286" y="164" text-anchor="end">24 / 90</text></g></svg>`;
  document.querySelectorAll("[data-hud]").forEach((el) => { if (!el.hasAttribute("data-scene")) el.innerHTML = HUD; });

  function scene(i, { hud = false, mark = true, flip = false } = {}) {
    const s = SCENES[i % SCENES.length];
    const id = `sky${gid++}`;
    const h = s.horizon;
    const ridge = `M0 ${h} Q40 ${h - 26} 90 ${h - 14} T190 ${h - 20} T320 ${h - 12} V${h}Z`;
    const blocks = s.blocks.map(([x, w, bh]) => {
      const y = h - bh;
      return `<path d="M${x + w} ${y} l10 6 V${h} h-10Z" fill="${s.side}"/>`
        + `<rect x="${x}" y="${y}" width="${w}" height="${bh}" fill="${s.wall}"/>`
        + `<path d="M${x} ${y} h${w} l10 6" stroke="${s.lit}" stroke-width="1.5" fill="none"/>`
        + `<rect x="${x + w * .2}" y="${y + bh * .3}" width="${w * .18}" height="${bh * .22}" fill="${s.side}"/>`;
    }).join("");
    const lines = [-120, -20, 80, 220, 340, 440].map((bx) => `<path d="M160 ${h} L${bx} 180" stroke="${s.line}" stroke-width="1"/>`).join("");
    let marker = "";
    if (mark) {
      const [mx, my, who] = s.mark;
      marker = `<g transform="translate(${mx} ${my})"><rect x="-4" y="-4" width="8" height="8" transform="rotate(45)" fill="#F2F2F3"/>`
        + `<text y="-9" text-anchor="middle" font-family="Onest, sans-serif" font-size="8" font-weight="600" fill="#F2F2F3">${NAMES[who]}</text></g>`;
    }
    const hudSvg = hud
      ? `<g stroke="#F2F2F3" stroke-width="1.5" stroke-linecap="round"><path d="M160 84v-5M160 96v5M154 90h-5M166 90h5"/></g>`
        + `<g font-family="IBM Plex Mono, monospace" font-size="9" fill="#F2F2F3"><text x="34" y="164">100</text><text x="286" y="164" text-anchor="end">24 / 90</text></g>`
      : "";
    return `<svg viewBox="0 0 320 180" preserveAspectRatio="xMidYMid slice" aria-hidden="true">`
      + `<defs><linearGradient id="${id}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="${s.sky[0]}"/><stop offset="1" stop-color="${s.sky[1]}"/></linearGradient></defs>`
      + `<rect width="320" height="${h}" fill="url(#${id})"/>`
      + `<g${flip ? ' transform="translate(320 0) scale(-1 1)"' : ""}>`
      + `<circle cx="${s.sunX}" cy="${h - 22}" r="38" fill="${s.sun}" opacity=".18"/><circle cx="${s.sunX}" cy="${h - 22}" r="15" fill="${s.sun}"/>`
      + `<path d="${ridge}" fill="${s.far}"/><rect y="${h}" width="320" height="${180 - h}" fill="${s.ground}"/>${lines}${blocks}</g>`
      + `${marker}${hudSvg}</svg>`;
  }

  document.querySelectorAll("[data-scene]").forEach((el) => {
    el.innerHTML = scene(Number(el.dataset.scene), {
      hud: el.hasAttribute("data-hud"),
      mark: !el.hasAttribute("data-nomark"),
      flip: el.hasAttribute("data-flip"),
    });
  });

  // Recordings instead of the drawing where we have them
  document.querySelectorAll("[data-media]").forEach((el) => {
    const src = MEDIA[el.dataset.media];
    if (!src) return;
    const ill = el.querySelector(".ill");
    const v = document.createElement("video");
    v.muted = v.loop = v.playsInline = true;
    v.preload = "auto";
    // The drawing (and the drawn HUD) only disappears when the recording has really loaded
    v.addEventListener("loadeddata", () => { ill.remove(); el.querySelector(".hud")?.remove(); }, { once: true });
    v.addEventListener("error", () => v.remove(), { once: true });
    v.src = `/${src}`; // from the root, the page runs on /en/ too
    ill.after(v);
  });
  document.querySelectorAll("[data-thumb]").forEach((el) => {
    const img = new Image();
    img.alt = "";
    img.onload = () => el.replaceChildren(img); // until then (or without the file) the drawing stays
    img.src = `/landing/${el.dataset.thumb}.webp`;
  });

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
    placeClip();
    dots.forEach((d, i) => d.classList.toggle("on", i < n));
    // The other views only play in step 5, the main clip always
    if (n === 5) syncPov();
    else povs.forEach((v) => v.pause());
  }
  const mainVideo = hclip.querySelector("video");
  const povs = [...stage.querySelectorAll(".l-pov video")];
  // The side views keep the time of the main clip (even after the loop restarts)
  function syncPov() {
    if (reduced || stage.dataset.step !== "5") return;
    for (const v of povs) {
      if (mainVideo && Math.abs(v.currentTime - mainVideo.currentTime) > 0.15) v.currentTime = mainVideo.currentTime;
      if (v.paused) v.play().catch(() => {});
    }
  }
  if (mainVideo && !reduced) {
    mainVideo.addEventListener("timeupdate", syncPov);
    mainVideo.play().catch(() => {});
  }
  // The bars under the video (steps 4 and 5) show its real position
  if (mainVideo) {
    const bars = stage.querySelectorAll(".hbar i, .tl i");
    const clock = (t) => `0:${String(Math.floor(t)).padStart(2, "0")}`;
    const showTime = () => {
      if (Number(stage.dataset.step) >= 4 && mainVideo.duration) {
        for (const b of bars) b.style.width = `${(mainVideo.currentTime / mainVideo.duration) * 100}%`;
        $("tl-now").textContent = clock(mainVideo.currentTime);
      }
      requestAnimationFrame(showTime);
    };
    mainVideo.addEventListener("loadeddata", () => {
      for (const b of bars) b.style.animation = "none";
      $("tl-len").textContent = clock(mainVideo.duration);
      showTime();
    }, { once: true });
  }

  if ("IntersectionObserver" in window) {
    const story = new IntersectionObserver((entries) => {
      for (const e of entries) {
        if (e.isIntersecting) setStep(Number(e.target.dataset.step));
        else if (e.target === steps[0] && e.boundingClientRect.top > 0) setStep(0);
      }
    }, { rootMargin: "-50% 0px -50% 0px" });
    steps.forEach((el) => story.observe(el));
  }

  // Notification of the recording program: rotates NVIDIA, Medal, SteelSeries
  const APPS = [["nvidia", "NVIDIA"], ["medal", "Medal"], ["steelseries", "SteelSeries"]];
  let app = 0;
  if (!reduced) {
    const flashEl = stage.querySelector(".flash");
    setInterval(() => {
      if (stage.dataset.step !== "1" || document.hidden) return;
      app = (app + 1) % APPS.length;
      $("rec-logo").src = `/landing/${APPS[app][0]}.png`;
      $("rec-app").textContent = APPS[app][1];
      flashEl.animate([{ opacity: 0.45 }, { opacity: 0 }], { duration: 600, easing: "ease-out" });
    }, 2200);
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
    const inst = $("instance");
    inst.textContent = name;
    inst.hidden = false;
    setI18nText($("hero-login"), tx("land.loginTo", { name }));
    $("foot-tag").textContent = tx("land.footer.instance", { name });
    document.title = `${name} · Clipshare`;
  }

  // ── Language ──────────────────────────────────────────────────────────────────
  const langs = availableLangs();
  const next = langs[(langs.findIndex((l) => l.code === LANG) + 1) % langs.length];
  const langBtn = $("lang");
  // On the web every language has its own address (build-landing.js). Locally without a build
  // there's only one page and it switches by reloading.
  const pageLang = document.documentElement.dataset.pageLang;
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
