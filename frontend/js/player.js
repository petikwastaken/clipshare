// Clipshare SPA – player.js
// Detail klipu (dialog přehrávače): metadata, listování, odkaz ?c=, historie.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ---- Přehrávač ----------------------------------------------------------
const player = $("player");
// Na celou obrazovku jde celý detail, aby šlo u pravého okraje vysunout info o klipu.
const mainPlayer = createClipPlayer($("player-stage"), { fullscreenTarget: player.querySelector(".clip-layout") });
const video = mainPlayer.video;
const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
let playerReturnFocus = null;
let playerClip = null;
let playerList = [];   // klipy, mezi kterými jde v přehrávači listovat
let playerToken = 0;
const setPlayerStatus = (text, isError = false) => mainPlayer.setStatus(text, isError);

function urlWithClip(id) {
  const u = new URL(location.href);
  if (id) u.searchParams.set("c", id); else u.searchParams.delete("c");
  return u.pathname + u.search + u.hash;
}

// Klipy ze stejné mřížky jako karta, ze které se přehrávač otevřel.
function siblingClips(node) {
  const grid = node?.closest?.(".grid");
  return grid ? [...grid.children].map((n) => n._clip).filter(Boolean) : [];
}

function durationBadge(clip) {
  const tr = trimInfo(clip);
  const text = tr ? formatDuration(tr.length) : formatDuration(clip.duration);
  if (!text) return null;
  return el("span", {
    class: "badge badge-duration mono",
    title: tr?.duration ? tx("player.trimmedOf", { len: formatDuration(tr.duration) }) : tr ? tx("player.trimmed") : null,
  }, [tr ? icon("scissors", "icon-xs") : null, text]);
}

function refreshDurationBadges(clip) {
  document.querySelectorAll(`[data-clip-id="${CSS.escape(clip.public_id)}"] .clip-thumb`).forEach((thumb) => {
    thumb.querySelector(".badge-duration")?.remove();
    const b = durationBadge(clip);
    if (b) thumb.append(b);
  });
}

// Tag jako odkaz na stránku tagu.
function tagLink(tag, { inPlayer = false } = {}) {
  const a = el("a", { class: "tag tag-link", href: `#tags/${tag.id}`, text: tl(tag), title: tagTip(tag, tx("player.tagPrefix")) });
  tagChipColors(a, tag);
  tagHoverTip(a, tag, tx("player.tagPrefix"));
  if (inPlayer) {
    a.addEventListener("click", (e) => {
      e.preventDefault();
      player.close();
      location.hash = `#tags/${tag.id}`;
    });
  }
  return a;
}

// Autor · datum · soukromý (délku v detailu klipu záměrně neukazujeme).
function renderPlayerMeta(clip, box = $("player-meta")) {
  const when = clip.clipped_at || clip.uploaded_at;
  const whenDate = when ? new Date(when) : null;
  const isPrivate = clip.can_be_public === false;
  const sep = () => el("span", { class: "dot-sep", "aria-hidden": "true", text: "·" });
  const items = [el("span", { class: "owner" }, [avatarNode(clip.owner, "avatar avatar-sm"), el("span", { text: displayName(clip.owner) })])];
  if (whenDate && !isNaN(whenDate)) items.push(el("time", { datetime: whenDate.toISOString(), text: dateTimeFmt.format(whenDate) }));
  if (isPrivate) items.push(el("span", { style: "display:inline-flex;gap:4px;align-items:center" }, [icon("lock", "icon-sm"), tx("vis.private")]));
  const nodes = [];
  items.forEach((n, i) => { if (i) nodes.push(sep()); nodes.push(n); });
  box.replaceChildren(...nodes);
}

// Ze /api/clip/stream se dozvíme start/end → uložit ke klipu (bez překreslení karet).
function rememberTrim(clip, data) {
  const patch = {};
  for (const k of ["start_time", "end_time", "duration"]) {
    const v = Number(data?.[k]);
    if (isFinite(v) && data[k] != null && clip[k] !== v) patch[k] = v;
  }
  if (!Object.keys(patch).length) return;
  for (const arr of clipLists()) {
    for (const c of arr || []) if (c.public_id === clip.public_id) Object.assign(c, patch);
  }
  Object.assign(clip, patch);
  refreshDurationBadges(clip);
  if (playerClip === clip) renderPlayerMeta(clip);
}

function renderPlayerNav() {
  const i = playerList.findIndex((c) => c.public_id === playerClip?.public_id);
  const prev = i > 0 ? playerList[i - 1] : null;
  const next = i >= 0 && i < playerList.length - 1 ? playerList[i + 1] : null;
  $("player-nav").hidden = playerList.length < 2 || i < 0;
  $("player-prev").disabled = !prev;
  $("player-next").disabled = !next;
  return { prev, next };
}

function stepPlayer(dir) {
  const { prev, next } = renderPlayerNav();
  const target = dir < 0 ? prev : next;
  if (target) openPlayer(target, { list: playerList });
}

async function openPlayer(clip, opts = {}) {
  const wasOpen = isShown(player);
  if (wasOpen) {
    // plynulé prolnutí při přepnutí na jiný klip
    player.classList.remove("is-swapping");
    void player.offsetWidth;
    player.classList.add("is-swapping");
  }
  playerClip = clip;
  if (opts.list?.length) playerList = opts.list;
  else if (!wasOpen) playerList = [];
  const token = ++playerToken;
  $("player-title").textContent = clip.title?.trim() || clip.filename || tx("clip.untitled");
  renderPlayerMeta(clip);
  const desc = clip.description?.trim();
  $("player-desc").textContent = desc || "";
  $("player-desc").hidden = !desc;
  $("player-tags").replaceChildren(...(clip.tags || []).map((t) => tagLink(t, { inPlayer: true })));
  $("player-tags").hidden = !(clip.tags || []).length;

  $("share-field").hidden = !opts.showShare;
  $("share-input").value = opts.showShare || "";

  mainPlayer.clear();
  setPlayerStatus(tx("player.loading"));

  // Historie: Zpět přehrávač zavře, adresa s ?c= jde poslat dál.
  if (!opts.fromHistory) {
    const st = { ...(history.state || {}), player: clip.public_id };
    if (wasOpen) history.replaceState(st, "", urlWithClip(clip.public_id));
    else history.pushState(st, "", urlWithClip(clip.public_id));
  }
  if (!wasOpen) {
    playerReturnFocus = opts.returnFocus || document.activeElement;
    player.showModal();
    $("player-close").focus();
  }
  renderPlayerNav();
  mpPlayerOpened(clip); // multi-POV: tlačítko / kandidáti (multipov.js)

  try {
    const data = await api(`/api/clip/stream?c=${encodeURIComponent(clip.public_id)}`);
    if (token !== playerToken || !player.open) return;
    rememberTrim(clip, data);
    mpSeedStream(clip.public_id, data); // multiclip použije stejnou adresu
    mainPlayer.load({
      src: data.stream_url,
      start: data.start_time, end: data.end_time, duration: data.duration,
      poster: hasCustomThumb(clip) ? clip.thumbnail_url : null,
      autoplay: !mpDialogOpen(), // multiclip otevřený dřív, než se video načetlo
    });
  } catch (err) {
    if (token !== playerToken || err.status === 401) return;
    setPlayerStatus(err.status === 404 ? tx("clip.notFound") : tx("player.loadFailed", { msg: err.message }), true);
  }
}

// Otevření podle public_id (odkaz ?c=, krok vpřed v historii).
async function openClipById(id, opts = {}) {
  if (!UUID_RE.test(id || "")) {
    history.replaceState(history.state, "", urlWithClip(null));
    toast(tx("player.badLink"), "error");
    return;
  }
  const known = clipLists().flatMap((a) => a || []).find((c) => c.public_id === id);
  if (known) { openPlayer(known, opts); return; }
  try {
    const detail = await api(`/api/clip/info?c=${encodeURIComponent(id)}`);
    let owner = null;
    if (detail?.owner_discord_uid) owner = await api(`/api/user/${encodeURIComponent(detail.owner_discord_uid)}`).catch(() => null);
    openPlayer({ ...detail, public_id: id, owner }, opts);
  } catch (err) {
    if (err.status === 401) return;
    history.replaceState(history.state, "", urlWithClip(null));
    toast(err.status === 404 ? tx("clip.notFound") : tx("player.openFailed", { msg: err.message }), "error");
  }
}

function closePlayer() {
  if (!player.open) return;
  if (history.state?.player) history.back(); // popstate přehrávač zavře
  else player.close();
}

window.addEventListener("popstate", () => {
  const id = new URL(location.href).searchParams.get("c");
  if (!id) { if (player.open) player.close(); return; }
  if (player.open && playerClip?.public_id === id) return;
  if (state.user && !$("view-app").hidden) openClipById(id, { fromHistory: true });
});

player.addEventListener("cancel", (e) => { e.preventDefault(); closePlayer(); });
player.addEventListener("close", () => {
  playerToken++;
  if (document.fullscreenElement) document.exitFullscreen?.();
  player.querySelector(".clip-layout")?.classList.remove("is-pfs"); // Activity: pseudo fullscreen
  mainPlayer.clear();
  mpPlayerClosed();
  $("player-mp").hidden = true;
  if (playerClip?._fromShare) clearShareToken();
  playerClip = null;
  playerList = [];
  if (new URL(location.href).searchParams.has("c")) {
    const { player: _drop, ...rest } = history.state || {};
    history.replaceState(rest, "", urlWithClip(null));
  }
  if (playerReturnFocus && document.contains(playerReturnFocus)) playerReturnFocus.focus();
  playerReturnFocus = null;
});
// Šipky ←/→ listují klipy (mimo časovou osu, kde posouvají čas), ↑/↓ hlasitost, K = play/pauza, F = celá obrazovka.
player.addEventListener("keydown", (e) => {
  const outside = !e.target.closest(".cp, input, textarea, select");
  if (e.key.toLowerCase() === "k" && outside) { e.preventDefault(); mainPlayer.toggle(); return; }
  if (e.key.toLowerCase() === "f" && outside && !e.ctrlKey && !e.metaKey && !e.altKey) { e.preventDefault(); mainPlayer.toggleFullscreen(); return; }
  if ((e.key === "ArrowUp" || e.key === "ArrowDown") && outside) { e.preventDefault(); mainPlayer.volumeStep(e.key === "ArrowUp" ? 0.05 : -0.05); return; }
  if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
  // Časová osa a posuvníky šipky potřebují; jinde (i na tlačítkách přehrávače a na celé obrazovce) listují klipy.
  if (e.altKey || e.ctrlKey || e.metaKey || e.target.closest(".cp-timeline, [role=\"slider\"], input, textarea, select")) return;
  e.preventDefault();
  stepPlayer(e.key === "ArrowLeft" ? -1 : 1);
});
closeOnBackdrop(player, closePlayer);
$("player-close").addEventListener("click", closePlayer);
$("player-prev").addEventListener("click", () => stepPlayer(-1));
$("player-next").addEventListener("click", () => stepPlayer(1));
$("player-share").addEventListener("click", (e) => {
  if (playerClip) copyShareLink(playerClip, e.currentTarget, { wrap: $("share-field"), input: $("share-input") });
});
