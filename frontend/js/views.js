// Clipshare SPA – views.js
// Přihlášení, uživatel, karty klipů, seznam nejnovějších klipů, kopírování odkazu.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ---- Přepínač jazyka ------------------------------------------------------
// Tlačítka pro ostatní jazyky z js/lang/ (přepnutí stránku znovu načte).
function langSwitchButtons(cls) {
  return availableLangs().filter((l) => l.code !== LANG).map((l) => el("button", {
    class: cls, type: "button", lang: l.code, onclick: () => setLang(l.code),
  }, [icon("globe", "icon-sm"), l.name]));
}

// ---- Login --------------------------------------------------------------
function setupLogin() {
  $("login-lang").replaceChildren(...langSwitchButtons("btn btn-ghost btn-sm"));
  $("login-btn").href = `${API_BASE_URL}/login`;
  if (window.CLIPSHARE_ACTIVITY) {
    // Discord přihlašovací stránku do iframe nepustí → přihlášení přes SDK na activity.html.
    let back = "";
    try { back = sessionStorage.getItem("clipshare.activityParams") || ""; } catch { /* nevadí */ }
    $("login-btn").href = `activity.html${back}`;
  }

  // Chyba z GET /callback přijde jako ?error=<kód>; zobrazíme ji a uklidíme URL.
  const params = new URLSearchParams(location.search);
  const code = params.get("error");
  if (code) {
    $("login-error-text").textContent = CALLBACK_ERRORS[code] || tx("login.err.generic");
    $("login-error").hidden = false;
    params.delete("error");
    const qs = params.toString();
    history.replaceState(null, "", location.pathname + (qs ? `?${qs}` : "") + location.hash);
  }
}

// ---- Uživatel -----------------------------------------------------------
function renderUser() {
  const u = state.user;
  $$("[data-user-name]").forEach((n) => (n.textContent = displayName(u)));
  $$("[data-user-handle]").forEach((n) => (n.textContent = u?.username ? `@${u.username}` : ""));
  $$("[data-user-avatar]").forEach((n) => {
    const fresh = avatarNode(u, n.className);
    fresh.setAttribute("data-user-avatar", "");
    fresh.setAttribute("title", displayName(u));
    n.replaceWith(fresh);
  });
  $("greeting").textContent = tx("latest.greeting", { name: displayName(u) });
}

async function logout(btn) {
  if (btn) setBusy(btn, true);
  try {
    await api("/logout", { method: "POST" });
  } catch (err) {
    if (err.status !== 401) {
      toast(tx("logout.failed"), "error");
      if (btn) setBusy(btn, false);
      return;
    }
  }
  if (btn) setBusy(btn, false);
  endSession();
}

// Po odhlášení: zahodit data přihlášeného uživatele a ukázat login.
function endSession() {
  closeMenu();
  state.user = null;
  state.clips = [];
  state.clipsLoaded = false;
  tagStore.all = null;
  clipIndex.clips = null;
  people.all = null;
  $("login-error").hidden = true;
  showView("login");
}

// Tlačítko „pracuje“: obsah nahradí spinner (u ikonových jen spinner, jinak
// spinner + text), tlačítko je neaktivní. setBusy(btn, false) vrátí původní obsah.
function setBusy(btn, busy, text = null) {
  if (busy) {
    if (btn._busyNodes) return;
    btn._busyNodes = [...btn.childNodes];
    const spin = el("span", { class: "spinner", "aria-hidden": "true" });
    btn.replaceChildren(spin, ...(text ? [text] : []));
    btn.disabled = true;
    btn.setAttribute("aria-busy", "true");
  } else {
    if (!btn._busyNodes) return;
    btn.replaceChildren(...btn._busyNodes);
    btn._busyNodes = null;
    btn.disabled = false;
    btn.removeAttribute("aria-busy");
  }
}

// ---- Klipy --------------------------------------------------------------
function clipCard(clip) {
  const title = clip.title?.trim() || clip.filename || tx("clip.untitled");
  const duration = formatDuration(clip.duration);
  const when = clip.clipped_at || clip.uploaded_at;
  const rel = when ? formatRelative(when) : null;
  const open = (e) => openPlayer(clip, { list: siblingClips(e?.currentTarget) });

  const thumbBtn = el("button", { class: "clip-thumb", type: "button", "aria-label": tx("clip.playNamed", { title }), onclick: open });
  if (clip.thumbnail_url) {
    const gif = isGifUrl(clip.thumbnail_url);
    // Už načtený náhled použijeme znovu (stejný <img>). Při přepnutí filtru
    // se karty skládají znovu a nový <img> by na chvíli problikl prázdný.
    const reused = clip._thumbImg?._url === clip.thumbnail_url && !clip._thumbImg._failed ? clip._thumbImg : null;
    // GIF: napřed jen první snímek, animace až po najetí (gif-thumb.js)
    const img = reused || el("img", gif ? { alt: "", decoding: "async" } : { src: clip.thumbnail_url, alt: "", loading: "lazy", decoding: "async" });
    img._url = clip.thumbnail_url;
    clip._thumbImg = img;
    if (gif) setupGifThumb(img, clip.thumbnail_url, thumbBtn);
    // Chyba se hlídá na aktuální kartě (img._thumbBtn), i když je <img> převzatý ze starší.
    img._thumbBtn = thumbBtn;
    if (!reused) {
      img.addEventListener("error", () => {
        img._failed = true;
        const btn = img._thumbBtn;
        img.remove();
        btn.prepend(el("span", { class: "thumb-fallback" }, icon("video")));
      }, { once: true });
    }
    thumbBtn.append(img);
  } else {
    thumbBtn.append(el("span", { class: "thumb-fallback" }, icon("video")));
  }
  const dBadge = durationBadge(clip);
  if (dBadge) thumbBtn.append(dBadge);
  if (clip.can_be_public === false) {
    thumbBtn.append(el("span", { class: "badge badge-private" }, [icon("lock", "icon-sm"), tx("vis.private")]));
  }
  const povBadge = mpCardBadge(clip); // multi-POV: „3 POV“ (multipov.js)
  if (povBadge) thumbBtn.append(povBadge);

  const meta = el("div", { class: "clip-meta" }, [
    el("span", { class: "owner" }, [avatarNode(clip.owner, "avatar avatar-sm"), el("span", { text: displayName(clip.owner), title: displayName(clip.owner) })]),
    rel && el("span", { class: "dot-sep", "aria-hidden": "true", text: "·" }),
    rel && el("time", { datetime: when, title: dateTimeFmt.format(new Date(when)), text: rel }),
  ]);

  const allTags = clip.tags || [];
  const tags = allTags.length
    ? el("div", { class: "tags" }, [
        ...allTags.slice(0, 4).map((t) => tagLink(t)),
        allTags.length > 4 ? el("span", { class: "tag", text: `+${allTags.length - 4}`, title: allTags.slice(4).map((t) => tl(t)).join(", ") }) : null,
      ])
    : null;

  const shareBtn = el("button", {
    class: "icon-btn", type: "button", "data-share-btn": true,
    "aria-label": tx("clip.copyLinkNamed", { title }), title: tx("clip.copyLink"),
    onclick: (e) => copyShareLink(clip, e.currentTarget),
  }, icon("link"));

  const moreBtn = el("button", {
    class: "icon-btn", type: "button", title: tx("clip.moreActions"),
    "aria-label": tx("clip.moreActionsNamed", { title }), "aria-haspopup": "menu", "aria-expanded": "false",
    onclick: (e) => openClipMenu(clip, e.currentTarget),
  }, icon("more"));

  const card = el("article", { class: "clip-card", "data-clip-id": clip.public_id }, [
    thumbBtn,
    el("div", { class: "clip-body" }, [
      el("div", { class: "clip-text" }, [
        el("h3", { class: "clip-title", title }, el("button", { type: "button", text: title, onclick: open })),
        meta,
        tags,
      ]),
      el("div", { class: "clip-actions" }, [shareBtn, moreBtn]),
    ]),
  ]);
  clip._card = card;
  card._clip = clip;
  return card;
}

function skeletonCard() {
  return el("div", { class: "clip-card skeleton", "aria-hidden": "true" }, [
    el("div", { class: "sk sk-thumb" }),
    el("div", { class: "sk sk-line", style: "width:80%" }),
    el("div", { class: "sk sk-line", style: "width:45%" }),
  ]);
}

function renderState(kind, message) {
  const box = $("clips-state");
  box.replaceChildren();
  if (!kind) { box.hidden = true; return; }
  box.hidden = false;
  if (kind === "empty") {
    box.className = "state";
    box.append(
      icon("film"),
      el("h3", { text: tx("latest.empty.title") }),
      el("p", { text: tx("latest.empty.text") }),
      el("button", { class: "btn btn-primary", type: "button", onclick: (e) => openUpload(e.currentTarget) }, [icon("upload", "icon-sm"), tx("upload.title")]),
    );
  } else {
    box.className = "state state-error";
    box.setAttribute("role", "alert");
    box.append(
      icon("alert"),
      el("h3", { text: tx("latest.error.title") }),
      el("p", { text: message }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadClips(state.clips.length === 0) }, [icon("refresh", "icon-sm"), tx("common.retry")]),
    );
  }
}

async function loadClips(reset = false) {
  if (state.loading) return;
  state.loading = true;
  const grid = $("clips-grid");
  const moreBtn = $("load-more-btn");
  $("clips-region").setAttribute("aria-busy", "true");
  renderState(null);
  $("list-end").hidden = true;

  if (reset) {
    state.autoLoadPaused = false;
    state.latestStale = false;
    state.clipsLoaded = true;
    state.clips = [];
    state.hasMore = true;
    state.nextCursor = null;
    grid.replaceChildren(...Array.from({ length: 8 }, skeletonCard));
    $("load-more-wrap").hidden = true;
  } else {
    moreBtn.disabled = true;
    moreBtn.setAttribute("aria-busy", "true");
    moreBtn.replaceChildren(el("span", { class: "spinner", "aria-hidden": "true" }), tx("common.loading"));
  }

  const params = new URLSearchParams({ count: String(PAGE_SIZE), sort: "uploaded" });
  if (!reset && state.nextCursor) params.set("cursor", state.nextCursor);

  try {
    const page = await api(`/api/clips/search?${params}`);
    const items = Array.isArray(page?.clips) ? page.clips : [];
    if (reset) grid.replaceChildren();
    state.clips.push(...items);
    state.nextCursor = page?.next_cursor || null;
    state.hasMore = !!state.nextCursor;
    grid.append(...items.map(clipCard));

    if (state.clips.length === 0) renderState("empty");
    $("load-more-wrap").hidden = !state.hasMore;
    $("list-end").hidden = state.hasMore || state.clips.length === 0;
  } catch (err) {
    if (err.status === 401) return;
    if (reset) grid.replaceChildren();
    if (reset || state.clips.length === 0) {
      renderState("error", err.message);
      $("load-more-wrap").hidden = true;
    } else {
      state.autoLoadPaused = true; // bez nekonečného opakování – dál jen tlačítkem
      toast(tx("latest.moreFailed", { msg: err.message }), "error");
    }
  } finally {
    state.loading = false;
    $("clips-region").setAttribute("aria-busy", "false");
    moreBtn.disabled = false;
    moreBtn.removeAttribute("aria-busy");
    moreBtn.replaceChildren(tx("latest.loadMore"));
    requestAnimationFrame(autoLoadMore);
  }
}

// ---- Sdílení ------------------------------------------------------------
async function getShareUrl(clip) {
  if (clip._shareUrl) return clip._shareUrl;
  const data = await api("/api/clip/share", { method: "POST", body: JSON.stringify({ public_id: clip.public_id }) });
  if (!data?.share_url) throw new ApiError(tx("share.noUrl"), 500, data);
  clip._shareUrl = data.share_url;
  return clip._shareUrl;
}

function announce(text) {
  const live = $("sr-status");
  live.textContent = "";
  requestAnimationFrame(() => { live.textContent = text; });
}

// Potvrzení „Zkopírováno“ přímo na tlačítku (místo toastu). Přehraje se hned
// po kliknutí; kdyby kopírování selhalo, unflash() tlačítko vrátí a zatřese jím.
function flashCopied(btn) {
  announce(tx("share.copied"));
  if (!btn || !btn.isConnected) { toast(tx("share.copied")); return; }
  clearTimeout(btn._flashT);
  if (!btn._orig) btn._orig = { nodes: [...btn.childNodes], label: btn.getAttribute("aria-label"), title: btn.title };
  const iconOnly = btn.classList.contains("icon-btn");
  const check = icon("tick", iconOnly ? "icon" : "icon-sm");
  check.classList.add("draw-check");
  btn.replaceChildren(check, ...(iconOnly ? [] : [tx("share.copiedShort")]));
  if (iconOnly) { btn.setAttribute("aria-label", tx("share.copied")); btn.title = tx("share.copied"); }
  btn.classList.remove("is-copied");
  void btn.offsetWidth; // restart animace při opakovaném kliknutí
  btn.classList.add("is-copied");
  celebrate(btn);
  btn._flashT = setTimeout(() => unflash(btn), 1800);
}

function unflash(btn, failed = false) {
  if (!btn) return;
  clearTimeout(btn._flashT);
  const o = btn._orig;
  btn._orig = null;
  btn.classList.remove("is-copied");
  if (o) {
    btn.replaceChildren(...o.nodes);
    if (o.label != null) btn.setAttribute("aria-label", o.label); else btn.removeAttribute("aria-label");
    btn.title = o.title;
  }
  if (failed) {
    btn.classList.remove("is-failed");
    void btn.offsetWidth;
    btn.classList.add("is-failed");
    btn.addEventListener("animationend", () => btn.classList.remove("is-failed"), { once: true });
  }
}

// Malá „oslava“: z tlačítka vyletí tečky v barvách značky.
function celebrate(btn) {
  if (window.matchMedia?.("(prefers-reduced-motion: reduce)").matches) return;
  const r = btn.getBoundingClientRect();
  const burst = el("div", { class: "burst", "aria-hidden": "true" });
  burst.style.left = `${r.left + r.width / 2}px`;
  burst.style.top = `${r.top + r.height / 2}px`;
  const colors = ["var(--color-accent)", "var(--color-primary-tint)", "var(--color-text)", "var(--color-accent)", "var(--color-primary)"];
  const n = btn.classList.contains("icon-btn") ? 10 : 16;
  const spread = btn.classList.contains("icon-btn") ? 26 : Math.min(90, r.width * 0.45);
  for (let i = 0; i < n; i++) {
    const a = (i / n) * Math.PI * 2 + Math.random() * 0.5;
    const d = spread * (0.7 + Math.random() * 0.6);
    const dot = el("span", { class: "burst-dot" });
    dot.style.setProperty("--dx", `${Math.cos(a) * d}px`);
    dot.style.setProperty("--dy", `${Math.sin(a) * d * 0.75 - 6}px`);
    dot.style.setProperty("--c", colors[i % colors.length]);
    dot.style.setProperty("--s", `${4 + Math.round(Math.random() * 3)}px`);
    dot.style.setProperty("--d", `${Math.round(Math.random() * 60)}ms`);
    burst.append(dot);
  }
  (btn.closest("dialog[open]") || document.body).append(burst);
  setTimeout(() => burst.remove(), 1000);
}

// Zápis do schránky; text může ještě čekat na server. ClipboardItem s Promise
// zápis „zamluví“ hned při kliknutí – Safari by jinak po čekání na síť
// kopírování odmítl. Kde to nejde, zapíše se text až po jeho získání.
async function writeClipboard(textOrPromise) {
  const textP = Promise.resolve(textOrPromise);
  if (window.ClipboardItem && navigator.clipboard?.write) {
    try {
      const blob = textP.then((t) => new Blob([t], { type: "text/plain" }));
      blob.catch(() => {});
      await navigator.clipboard.write([new ClipboardItem({ "text/plain": blob })]);
      return;
    } catch { /* zkusíme obyčejný zápis textu */ }
  }
  await navigator.clipboard.writeText(await textP);
}

// Kopírování odkazu: odezva na tlačítku hned, odkaz se dotáhne na pozadí.
async function copyShareLink(clip, btn, fallbackField) {
  if (btn._copying) return;
  btn._copying = true;
  const urlP = getShareUrl(clip);
  urlP.catch(() => {});
  flashCopied(btn);
  try {
    await writeClipboard(urlP);
    return;
  } catch { /* níže rozlišíme, co selhalo */ } finally {
    btn._copying = false;
  }
  let url;
  try {
    url = await urlP;
  } catch (err) {
    unflash(btn, true);
    if (err.status !== 401) toast(err.status === 404 ? tx("clip.notFound") : tx("share.createFailed", { msg: err.message }), "error");
    return;
  }
  unflash(btn, true);
  // Clipboard API selhalo → nabídneme ruční zkopírování.
  if (fallbackField) {
    fallbackField.input.value = url;
    fallbackField.wrap.hidden = false;
    fallbackField.input.focus();
    fallbackField.input.select();
    toast(tx("share.copyManual"), "error");
  } else {
    openPlayer(clip, { showShare: url });
  }
}
