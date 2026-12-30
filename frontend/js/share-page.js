// Clipshare SPA: share-page.js
// Public page of a shared clip (?s=<token>) for people who aren't logged in.
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Shared clip (?s=<token>)
// ========================================================================
// Backend: GET /s/<token> -> redirect to spa.html?s=<token>.
// A public clip plays without login through /s/<token>/stream.
// A private clip after login through /api/clip/stream?c=<public_id>.
const PENDING_SHARE_KEY = "clipshare.pendingShare";
const PENDING_SHARE_TTL = 15 * 60 * 1000;
let shareLoadSeq = 0;

function rememberPendingShare(token) {
  try { sessionStorage.setItem(PENDING_SHARE_KEY, JSON.stringify({ token, ts: Date.now() })); } catch { /* without sessionStorage we just go back to the library after login */ }
}

function takePendingShare() {
  try {
    const raw = sessionStorage.getItem(PENDING_SHARE_KEY);
    sessionStorage.removeItem(PENDING_SHARE_KEY);
    if (!raw) return null;
    const { token, ts } = JSON.parse(raw);
    if (typeof token !== "string" || !token || !(Date.now() - ts < PENDING_SHARE_TTL)) return null;
    return token;
  } catch { return null; }
}

function shareLoginButton(cls, label) {
  return el("a", {
    class: cls, href: `${API_BASE_URL}/login`,
    onclick: () => rememberPendingShare(state.shareToken),
  }, [icon("discord-login", "icon-sm"), label]);
}


// Visitor who isn't logged in: only the login prompt (no links to the library or profile).
function renderShareTop() {
  $("share-top-actions").replaceChildren(...langSwitchButtons("btn btn-ghost btn-sm"), shareLoginButton("btn btn-primary", tx("share.signIn")));
}

function renderShareSkeleton() {
  $("share-content").replaceChildren(
    el("div", { class: "share-info skeleton", "aria-hidden": "true" }, [
      el("div", { class: "share-video" }, el("div", { class: "sk" })),
      el("div", { class: "sk share-skel-line", style: "width:60%;margin-top:8px" }),
      el("div", { class: "sk sk-line", style: "width:35%" }),
    ]),
    el("p", { class: "sr-only", role: "status", text: tx("share.loading") }),
  );
}

function renderShareMessage(kind, message) {
  const box = el("div", { class: kind === "error" ? "state state-error" : "state", role: "alert" });
  if (kind === "notfound") {
    box.append(
      icon("link"),
      el("h3", { text: tx("share.notFound.title") }),
      el("p", { text: tx("share.notFound.text") }),
      el("a", { class: "btn btn-secondary", href: "index.html" }, tx("share.whatIs")),
    );
  } else {
    box.append(
      icon("alert"),
      el("h3", { text: tx("share.loadFailed") }),
      el("p", { text: message }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadShare() }, [icon("refresh", "icon-sm"), tx("common.retry")]),
    );
  }
  document.title = `${tx("title.share")} · Clipshare`;
  $("share-content").replaceChildren(box);
}

async function loadShare() {
  const seq = ++shareLoadSeq;
  renderShareTop();
  renderShareSkeleton();
  try {
    const info = await api(`/s/${encodeURIComponent(state.shareToken)}/info`);
    if (seq === shareLoadSeq) renderShareClip(info);
  } catch (err) {
    if (seq !== shareLoadSeq) return;
    if (err.status === 404) renderShareMessage("notfound");
    else renderShareMessage("error", err.message);
  }
}

function renderShareClip(info) {
  const isPublic = info.is_public === true;
  const title = (info.title || "").trim() || tx("clip.untitled");
  const description = isPublic ? info.description?.trim() : null;
  const tags = info.tags || [];
  const duration = formatDuration(info.duration);
  const whenDate = info.clipped_at ? new Date(info.clipped_at) : null;
  document.title = `${title} · Clipshare`;

  // ---- Video ----
  const videoBox = el("div", { class: "share-video" });
  if (isPublic && info.stream_url) {
    videoBox.className = "share-player";
    createClipPlayer(videoBox).load({
      src: info.stream_url,
      start: info.start_time, end: info.end_time, duration: info.duration,
      poster: info.thumbnail_url || null,
    });
  } else {
    // Private clip: can only be played after login.
    const locked = el("div", { class: "share-locked" });
    if (info.thumbnail_url) {
      const img = el("img", { src: info.thumbnail_url, alt: "" });
      img.addEventListener("error", () => img.remove(), { once: true });
      locked.append(img);
    }
    locked.append(el("div", { class: "share-locked-inner" }, [
      el("span", { class: "lock", "aria-hidden": "true" }, icon("lock")),
      el("h2", { text: tx("share.private.title") }),
      el("p", { text: tx("share.private.text") }),
      shareLoginButton("btn btn-primary btn-lg", tx("login.button")),
    ]));
    videoBox.append(locked);
  }

  // ---- Info ----
  const sep = () => el("span", { class: "dot-sep", "aria-hidden": "true", text: "·" });
  const metaItems = [];
  if (whenDate && !isNaN(whenDate)) metaItems.push(el("time", { datetime: whenDate.toISOString(), text: dateTimeFmt.format(whenDate) }));
  if (duration) metaItems.push(el("span", { class: "mono", text: duration }));
  if (!isPublic) metaItems.push(el("span", { style: "display:inline-flex;gap:4px;align-items:center" }, [icon("lock", "icon-sm"), tx("vis.private")]));
  const meta = el("div", { class: "clip-meta" });
  metaItems.forEach((n, i) => { if (i) meta.append(sep()); meta.append(n); });

  const shareInput = el("input", { id: "share-page-input", type: "text", readonly: true });
  const shareField = el("div", { class: "share-field", hidden: true }, [
    el("label", { class: "sr-only", for: "share-page-input", text: tx("share.linkLabel") }),
    shareInput,
  ]);
  const copyBtn = el("button", {
    class: "btn btn-secondary", type: "button",
    onclick: async (e) => {
      const url = info.share_url || location.href;
      const btn = e.currentTarget;
      flashCopied(btn); // feedback right away, writing to the clipboard finishes later
      try {
        await writeClipboard(url);
      } catch {
        unflash(btn, true);
        shareInput.value = url;
        shareField.hidden = false;
        shareInput.focus();
        shareInput.select();
        toast(tx("share.copyManualField"), "error");
      }
    },
  }, [icon("link", "icon-sm"), tx("clip.copyLink")]);

  // Login CTA for a public clip (for a private one it's right in the player).
  const cta = isPublic
    ? el("section", { class: "share-cta", "aria-labelledby": "share-cta-title" }, [
        el("div", {}, [
          el("h2", { id: "share-cta-title", text: tx("share.cta.title") }),
          el("p", { text: tx("share.cta.text") }),
        ]),
        shareLoginButton("btn btn-primary", tx("login.button")),
      ])
    : null;

  $("share-content").replaceChildren(
    el("article", { class: "share-info" }, [
      videoBox,
      el("h1", { text: title }),
      metaItems.length ? meta : null,
      description ? el("p", { class: "player-desc", text: description }) : null,
      tags.length ? el("div", { class: "tags" }, tags.map(tagNode)) : null,
      el("div", { class: "share-actions" }, copyBtn),
      shareField,
      cta,
    ]),
  );
}

// A logged in user opened a share link -> library + the clip in the player.
async function openSharedClipInApp(token) {
  try {
    const info = await api(`/s/${encodeURIComponent(token)}/info`);
    const detail = await api(`/api/clip/info?c=${encodeURIComponent(info.public_id)}`);
    let owner = null;
    if (detail?.owner_discord_uid) {
      owner = await api(`/api/user/${encodeURIComponent(detail.owner_discord_uid)}`).catch(() => null);
    }
    if (state.shareToken !== token) return;
    openPlayer({
      ...detail,
      public_id: info.public_id,
      owner,
      _shareUrl: info.share_url,
      _fromShare: true,
    });
  } catch (err) {
    if (err.status === 401) return;
    clearShareToken();
    toast(err.status === 404 ? tx("share.notFoundToast") : tx("share.openFailed", { msg: err.message }), "error");
  }
}

function clearShareToken() {
  state.shareToken = null;
  const params = new URLSearchParams(location.search);
  if (!params.has("s")) return;
  params.delete("s");
  const qs = params.toString();
  history.replaceState(null, "", location.pathname + (qs ? `?${qs}` : "") + location.hash);
}
