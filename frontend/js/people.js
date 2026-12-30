// Clipshare SPA: people.js
// People (#people), member profile (#people/<uid>), adding and banning a member (admin)
// and the account menu (profile, logout, logout from all devices).
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

// ========================================================================
// Data
// ========================================================================
// An account added by the admin (invited) has no name until the first login: username is null.
const people = { all: null, loading: false, error: null, promise: null, requestId: 0, query: "", personQuery: "", highlight: null, banMode: false };

const isPendingUser = (u) => !!u && !u.username;
const isAdmin = () => state.user?.is_admin === true;
const isMe = (uid) => !!state.user && String(uid) === String(state.user.id);
const clipOwnerId = (c) => String(c?.owner_discord_uid ?? c?.owner?.discord_uid ?? "");

function clenove(n) {
  return tx("people.count", { n });
}

function loadPeople(force = false) {
  if (people.loading) return people.promise;
  if (people.all && !force) return Promise.resolve(people.all);
  people.loading = true;
  people.error = null;
  const requestId = ++people.requestId;
  renderPeoplePages();
  people.promise = api("/api/users")
    .then((data) => {
      // A ban/unban while loading makes the old response invalid, so the list doesn't go back.
      if (requestId === people.requestId) people.all = Array.isArray(data) ? data : [];
    })
    .catch((err) => { if (requestId === people.requestId && err.status !== 401) people.error = err.message; })
    .finally(() => {
      people.loading = false;
      if (requestId === people.requestId) renderPeoplePages();
    });
  return people.promise;
}

function renderPeoplePages() {
  renderPeople();
  renderPerson();
}

// ========================================================================
// People page
// ========================================================================
function personRow(u, counts, preservedAvatar = null) {
  const pending = isPendingUser(u);
  const id = String(u.id);
  const n = counts ? counts.get(id) || 0 : null;
  const name = pending ? tx("people.pendingName") : displayName(u);
  const text = el("span", { class: "person-text" }, [
    el("span", { class: "person-name" }, [
      el("span", { class: "person-name-text", text: name, title: name }),
      isMe(id) ? el("span", { class: "pill", text: tx("people.you") }) : null,
    ]),
    el("span", { class: `person-handle${pending ? " mono" : ""}`, text: pending ? `ID ${id}` : `@${u.username}` }),
  ]);
  const count = pending ? null : el("span", { class: "person-count", text: n == null ? "…" : klipy(n) });
  const cls = `person-row${pending ? " is-pending" : ""}${people.highlight === id ? " is-new" : ""}${people.banMode ? " is-ban-mode" : ""}`;
  const avatar = preservedAvatar || (pending ? el("span", { class: "avatar" }, icon("user", "icon-sm")) : avatarNode(u, "avatar"));

  // In ban mode the whole row isn't a link, so the BAN button isn't nested in <a>.
  if (people.banMode) {
    const ban = isMe(id) ? null : el("button", {
      class: "btn btn-danger-ghost btn-sm person-ban-btn", type: "button", "data-ban-user": id,
      "aria-label": pending ? tx("people.revoke.aria", { id }) : tx("people.ban.aria", { name }), title: tx("people.ban.title"),
      onclick: () => banUserFlow(u),
    }, "BAN");
    return el("div", { class: cls, "data-person": id }, [avatar, text, el("span", { class: "person-ban-actions" }, [count, ban])]);
  }

  // An account that never logged in has nothing to show -> not a link. The admin can cancel
  // the invite with a cross (visible on hover/focus, always on touch devices).
  if (pending) {
    const revoke = isAdmin() && !isMe(id) ? el("button", {
      class: "icon-btn person-revoke", type: "button", "data-ban-user": id,
      "aria-label": tx("people.revoke.aria", { id }), title: tx("people.revoke.title"),
      onclick: () => banUserFlow(u),
    }, icon("x", "icon-sm")) : null;
    return el("div", { class: cls, "data-person": id }, [avatar, text, revoke]);
  }
  return el("a", { class: cls, href: `#people/${id}`, "data-person": id }, [avatar, text, count]);
}

function renderPeople(preservedAvatars = null) {
  if (state.route?.page !== "people") return;
  const box = $("people-content");
  const admin = isAdmin();
  if (!admin) people.banMode = false;
  $("people-add-btn").hidden = !admin;
  const banToggle = $("people-ban-toggle");
  banToggle.hidden = !admin;
  banToggle.setAttribute("aria-pressed", String(people.banMode));
  const banToggleLabel = people.banMode ? tx("people.ban.modeOff") : tx("people.ban.modeOn");
  banToggle.setAttribute("aria-label", banToggleLabel);
  banToggle.title = banToggleLabel;
  $("people-sub").textContent = people.banMode
    ? tx("people.ban.modeSub")
    : tx("people.sub");

  if (!people.all) {
    if (people.error) {
      box.replaceChildren(el("div", { class: "state state-error", role: "alert" }, [
        icon("alert"), el("h3", { text: tx("people.loadFailed") }), el("p", { text: people.error }),
        el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadPeople(true) }, [icon("refresh", "icon-sm"), tx("common.retry")]),
      ]));
    } else {
      box.replaceChildren(el("div", { class: "people-grid", "aria-hidden": "true" },
        Array.from({ length: 6 }, () => el("div", { class: "person-row skeleton" }, [el("span", { class: "sk sk-avatar" }), el("span", { class: "sk sk-line", style: "width:60%" })]))));
    }
    return;
  }

  const joined = people.all.filter((u) => !isPendingUser(u));
  const pending = people.all.filter(isPendingUser);
  if (!people.banMode) $("people-sub").textContent = `${tx("people.sub").replace(/\.$/, "")} · ${clenove(joined.length)}`;

  const q = fold(people.query.trim());
  const match = (u) => !q || fold(`${u.global_name || ""} ${u.username || ""} ${u.id}`).includes(q);
  const counts = clipCounts.owners ? ownerCounts() : null;
  // Me first, then by number of clips, then by name.
  const list = joined.filter(match).sort((a, b) =>
    (isMe(b.id) - isMe(a.id)) ||
    ((counts?.get(String(b.id)) || 0) - (counts?.get(String(a.id)) || 0)) ||
    displayName(a).localeCompare(displayName(b), LOCALE));
  const waiting = pending.filter(match);

  const sections = [];
  if (list.length) sections.push(el("div", { class: "people-grid" }, list.map((u) => personRow(u, counts, preservedAvatars?.get(String(u.id))))));
  if (waiting.length) {
    sections.push(el("section", { class: "people-pending", "aria-labelledby": "people-pending-title" }, [
      el("h3", { id: "people-pending-title" }, [tx("people.invited"), el("span", { class: "count", text: String(waiting.length) })]),
      el("p", { class: "hint", text: tx("people.invitedHint") }),
      el("div", { class: "people-grid" }, waiting.map((u) => personRow(u, counts, preservedAvatars?.get(String(u.id))))),
    ]));
  }
  if (!sections.length) {
    sections.push(el("div", { class: "state" }, [
      icon("search"), el("h3", { text: tx("people.noMatch", { q: people.query.trim() }) }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => { people.query = ""; $("people-search").value = ""; renderPeople(); } }, tx("search.clear")),
    ]));
  }
  box.replaceChildren(...sections);
}

$("people-search").addEventListener("input", (e) => { people.query = e.target.value; renderPeople(); });
$("people-ban-toggle").addEventListener("click", () => {
  if (!isAdmin()) return;
  // Keep the same <img> elements, new avatars would load again and flicker.
  const avatars = new Map($$("#people-content [data-person]").map((row) => [row.dataset.person, row.querySelector(".avatar")]));
  people.banMode = !people.banMode;
  renderPeople(avatars);
});

// Banning a member (ban mode), or cancelling the invite of an account that never logged in
// (cross next to the invited one and BAN in ban mode). Both call /api/user/ban:
// an invited member has no data, the ban just removes them from the list of allowed accounts.
async function banUserFlow(u) {
  const id = String(u.id);
  const pending = isPendingUser(u);
  if (!isAdmin() || isMe(id) || (!pending && !people.banMode)) return;
  const name = displayName(u);
  const buttonsBefore = $$("#people-content [data-ban-user]");
  const buttonIndex = buttonsBefore.findIndex((b) => b.dataset.banUser === id);
  const restoreFocus = () => {
    const focus = () => {
      if (!isAdmin() || state.route?.page !== "people") return;
      const buttons = $$("#people-content [data-ban-user]");
      const index = Math.min(Math.max(buttonIndex, 0), Math.max(buttons.length - 1, 0));
      // After cancelling find the same member even if loading redrew them in the meantime;
      // after a successful ban they don't exist anymore, so the focus goes to the next BAN / cross.
      (buttons.find((b) => b.dataset.banUser === id) || buttons[index] || $(people.banMode ? "people-ban-toggle" : "people-search")).focus();
    };
    // During the leaving animation the rest of the page is still inert.
    if (confirmDlg.open) confirmDlg.addEventListener("close", focus, { once: true });
    else focus();
  };

  const texts = pending ? {
    title: tx("people.revoke.confirmTitle"),
    body: tx("people.revoke.confirmBody", { id }),
    confirmLabel: tx("people.revoke.confirm"),
  } : {
    title: tx("people.ban.confirmTitle"),
    body: tx("people.ban.confirmBody", { subject: tx("people.ban.subject", { name, username: u.username }) }),
    confirmLabel: tx("people.ban.confirm"),
  };
  const ok = await confirmAction({
    ...texts,
    action: async () => {
      await api("/api/user/ban", { method: "POST", body: JSON.stringify({ discord_uid: id }) });
    },
  });
  if (!ok) { restoreFocus(); return; }

  people.requestId++; // A running GET can't overwrite the list with older data anymore.
  people.all = (people.all || []).filter((p) => String(p.id) !== id);
  if (people.highlight === id) people.highlight = null;
  renderPeople();
  toast(pending
    ? tx("people.revoke.done")
    : tx("people.ban.done", { name }));
  restoreFocus();
}

// ========================================================================
// Member profile (#people/<uid>)
// ========================================================================
function findPerson(uid) {
  const u = people.all?.find((p) => String(p.id) === uid);
  if (u) return u;
  if (isMe(uid)) return state.user;
  const c = personFeed.clips.find((x) => clipOwnerId(x) === uid && x.owner);
  return c ? { id: uid, ...c.owner } : null;
}

function renderPerson() {
  if (state.route?.page !== "person") return;
  const uid = state.route.id;
  const head = $("person-head");
  const u = findPerson(uid);

  if (!u) {
    $("person-clips-toolbar").hidden = true;
    head.replaceChildren();
    $("person-clips-list").hidden = true;
    if (people.loading || (!people.all && !people.error)) {
      $("person-clips-state").replaceChildren(el("p", { class: "count-note", role: "status" }, [el("span", { class: "spinner", "aria-hidden": "true" }), tx("person.loading")]));
    } else {
      $("person-clips-state").replaceChildren(el("div", { class: "state" }, [
        icon("user"), el("h3", { text: tx("person.notFound") }),
        el("p", { text: people.error || tx("person.notFoundText") }),
        el("a", { class: "btn btn-secondary", href: "#people" }, tx("person.allPeople")),
      ]));
    }
    return;
  }

  const name = displayName(u);
  $("page-title").textContent = name;
  document.title = `${name} · ${tx("nav.people")} · Clipshare`;
  head.replaceChildren(el("div", { class: "person-head" }, [
    avatarNode(u, "avatar avatar-lg"),
    el("div", { class: "person-head-text" }, [
      el("h2", {}, [name, isMe(uid) ? el("span", { class: "pill", text: tx("people.you") }) : null]),
      el("p", { class: "hint", id: "person-count" }, personCountText(u)),
    ]),
  ]));
  $("person-clips-state").replaceChildren();
  $("person-clips-list").hidden = false;
  personFeed.ensure();
}

// "@name · 12 clips", the count is from the result (without a search) or from the people counts.
function personCountText(u) {
  const uid = String(u.id);
  const f = personFeed;
  const n = !people.personQuery.trim() && f.loaded && f.scopeKey === uid ? f.total : clipCounts.owners ? ownerCounts().get(uid) || 0 : null;
  return [u.username ? `@${u.username}` : "", n != null ? klipy(n) : ""].filter(Boolean).join(" · ");
}

const personFeed = createClipFeed({
  box: $("person-clips-list"),
  scope: () => String(state.route?.id ?? ""),
  params: () => {
    const p = new URLSearchParams({ owners: String(state.route?.id ?? ""), sort: "uploaded" });
    const q = people.personQuery.trim();
    if (q) { p.set("q", q); p.set("sort", "relevance"); }
    return p;
  },
  renderEmpty: () => {
    const uid = String(state.route?.id ?? "");
    const q = people.personQuery.trim();
    if (q) return [el("div", { class: "state" }, [icon("search"), el("h3", { text: tx("search.noClipMatch", { q }) })])];
    return [el("div", { class: "state" }, [
      icon("film"),
      el("h3", { text: isMe(uid) ? tx("person.emptyMe.title") : tx("person.empty.title") }),
      isMe(uid) ? el("p", { text: tx("person.emptyMe.text") }) : null,
      isMe(uid)
        ? el("button", { class: "btn btn-primary", type: "button", onclick: (e) => openUpload(e.currentTarget) }, [icon("upload", "icon-sm"), tx("upload.title")])
        : el("p", { text: tx("person.empty.text") }),
    ])];
  },
  onUpdate: (f) => {
    if (state.route?.page !== "person") return;
    // Only show the search when there are some clips (or when a search is already on).
    $("person-clips-toolbar").hidden = !(f.clips.length || people.personQuery.trim() || f.loading);
    const u = findPerson(String(state.route.id));
    const hint = $("person-count");
    if (u && hint && !f.loading) hint.textContent = personCountText(u);
  },
});

$("person-clips-search").addEventListener("input", (e) => { people.personQuery = e.target.value; personFeed.schedule(); });

// ========================================================================
// Adding a member (admin only)
// ========================================================================
const memberDlg = $("member-dialog");
const memberInput = $("member-uid");
let memberBusy = false;
let memberReturnFocus = null;

function memberError(text) {
  const box = $("member-uid-error");
  box.hidden = !text;
  $("member-uid-error-text").textContent = text || "";
  if (text) memberInput.setAttribute("aria-invalid", "true"); else memberInput.removeAttribute("aria-invalid");
}

function openMemberDialog() {
  if (!isAdmin() || isShown(memberDlg)) return;
  memberReturnFocus = document.activeElement;
  memberInput.value = "";
  memberError(null);
  memberDlg.showModal();
  memberInput.focus();
}

function closeMemberDialog() {
  if (memberBusy) return;
  memberDlg.close();
  if (memberReturnFocus?.isConnected) memberReturnFocus.focus();
}

// Pasted mention <@123...> or an ID with spaces -> only digits.
function parseDiscordId(raw) {
  const s = raw.trim();
  const m = s.match(/^<@!?(\d+)>$/);
  return (m ? m[1] : s).replace(/\s+/g, "");
}

$("member-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (memberBusy) return;
  const uid = parseDiscordId(memberInput.value);
  if (!uid) { memberError(tx("member.err.empty")); memberInput.focus(); return; }
  if (!/^\d{17,20}$/.test(uid)) { memberError(tx("member.err.format")); memberInput.focus(); return; }
  memberError(null);
  memberBusy = true;
  const submit = $("member-submit");
  setBusy(submit, true, tx("member.adding"));
  try {
    const res = await api("/api/user", { method: "POST", body: JSON.stringify({ discord_uid: uid }) });
    const u = res?.user || { id: uid, username: null, global_name: null };
    people.requestId++;
    if (people.all) people.all = [...people.all.filter((p) => String(p.id) !== String(u.id)), u];
    people.highlight = String(u.id);
    memberBusy = false;
    setBusy(submit, false);
    closeMemberDialog();
    renderPeople();
    toast(tx("member.added"));
    setTimeout(() => { people.highlight = null; }, 2000);
  } catch (err) {
    memberBusy = false;
    setBusy(submit, false);
    if (err.status === 401) { memberDlg.close(); return; }
    memberError(
      err.status === 409 ? tx("member.err.exists") :
      err.status === 403 ? tx("member.err.forbidden") :
      err.message,
    );
    memberInput.focus();
    memberInput.select();
  }
});
memberInput.addEventListener("input", () => { if (!$("member-uid-error").hidden) memberError(null); });
memberDlg.querySelectorAll("[data-close]").forEach((b) => b.addEventListener("click", closeMemberDialog));
memberDlg.addEventListener("cancel", (e) => { e.preventDefault(); closeMemberDialog(); });
closeOnBackdrop(memberDlg, closeMemberDialog);
$("people-add-btn").addEventListener("click", openMemberDialog);

// ========================================================================
// Account menu
// ========================================================================
function openAccountMenu(anchor) {
  if (menuState?.anchor === anchor) { closeMenu(true); return; }
  openMenu(anchor, [
    { label: tx("account.profile"), icon: "user", onSelect: () => { location.hash = `#people/${state.user.id}`; } },
    // Language switch (offers the other languages from js/lang/)
    ...availableLangs().filter((l) => l.code !== LANG).map((l) => ({ label: l.name, icon: "globe", onSelect: () => setLang(l.code) })),
    { label: tx("account.logout"), icon: "logout", onSelect: () => logout(null) },
    "sep",
    { label: tx("account.logoutAll"), icon: "logout", danger: true, onSelect: logoutEverywhere },
  ]);
}

async function logoutEverywhere() {
  let revoked = 0;
  const ok = await confirmAction({
    title: tx("account.logoutAll.title"),
    body: tx("account.logoutAll.body"),
    confirmLabel: tx("account.logoutAll.confirm"),
    action: async () => {
      const res = await api("/api/user/logouteverywhere", { method: "POST" });
      revoked = Number(res?.revoked_sessions) || 0;
    },
  });
  if (!ok) return;
  endSession();
  toast(revoked > 1 ? tx("account.logoutAll.doneN", { n: revoked }) : tx("account.logoutAll.done"));
}

$$("[data-account-menu]").forEach((b) => b.addEventListener("click", (e) => openAccountMenu(e.currentTarget)));
