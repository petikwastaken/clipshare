// Clipshare SPA – people.js
// Lidé (#people), profil člena (#people/<uid>), přidání člena (admin)
// a menu účtu (profil, odhlášení, odhlášení ze všech zařízení).
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// ========================================================================
// Data
// ========================================================================
// Účet přidaný adminem má do prvního přihlášení místo jména tento text (backend).
const PENDING_USER_NAME = "Uživatel se ještě nepřihlásil";
const people = { all: null, loading: false, error: null, promise: null, query: "", personQuery: "", highlight: null };

const isPendingUser = (u) => u?.username === PENDING_USER_NAME;
// Backend zatím admina ve /api/me neposílá → bez `is_admin: true` se admin UI neukáže.
const isAdmin = () => state.user?.is_admin === true;
const isMe = (uid) => !!state.user && String(uid) === String(state.user.id);
const clipOwnerId = (c) => String(c?.owner_discord_uid ?? c?.owner?.discord_uid ?? "");

function clenove(n) {
  if (n === 1) return "1 člen";
  if (n >= 2 && n <= 4) return `${n} členové`;
  return `${n} členů`;
}

function loadPeople(force = false) {
  if (people.loading) return people.promise;
  if (people.all && !force) return Promise.resolve(people.all);
  people.loading = true;
  people.error = null;
  renderPeoplePages();
  people.promise = api("/api/users")
    .then((data) => { people.all = Array.isArray(data) ? data : []; })
    .catch((err) => { if (err.status !== 401) people.error = err.message; })
    .finally(() => { people.loading = false; renderPeoplePages(); });
  return people.promise;
}

function ownerCounts() {
  const m = new Map();
  for (const c of clipIndex.clips || []) {
    const id = clipOwnerId(c);
    if (id) m.set(id, (m.get(id) || 0) + 1);
  }
  return m;
}

function renderPeoplePages() {
  renderPeople();
  renderPerson();
}

// ========================================================================
// Stránka Lidé
// ========================================================================
function personRow(u, counts) {
  const pending = isPendingUser(u);
  const id = String(u.id);
  const n = counts ? counts.get(id) || 0 : null;
  const name = pending ? "Čeká na první přihlášení" : displayName(u);
  const text = el("span", { class: "person-text" }, [
    el("span", { class: "person-name" }, [
      el("span", { class: "person-name-text", text: name, title: name }),
      isMe(id) ? el("span", { class: "pill", text: "Ty" }) : null,
    ]),
    el("span", { class: `person-handle${pending ? " mono" : ""}`, text: pending ? `ID ${id}` : `@${u.username}` }),
  ]);
  const count = pending ? null : el("span", { class: "person-count", text: n == null ? "…" : klipy(n) });
  const cls = `person-row${pending ? " is-pending" : ""}${people.highlight === id ? " is-new" : ""}`;
  // Nepřihlášený účet nemá co ukázat → není odkaz.
  return pending
    ? el("div", { class: cls, "data-person": id }, [el("span", { class: "avatar" }, icon("user", "icon-sm")), text])
    : el("a", { class: cls, href: `#people/${id}`, "data-person": id }, [avatarNode(u, "avatar"), text, count]);
}

function renderPeople() {
  if (state.route?.page !== "people") return;
  const box = $("people-content");
  $("people-add-btn").hidden = !isAdmin();

  if (!people.all) {
    if (people.error) {
      box.replaceChildren(el("div", { class: "state state-error", role: "alert" }, [
        icon("alert"), el("h3", { text: "Seznam lidí se nepodařilo načíst." }), el("p", { text: people.error }),
        el("button", { class: "btn btn-secondary", type: "button", onclick: () => loadPeople(true) }, [icon("refresh", "icon-sm"), "Zkusit znovu"]),
      ]));
    } else {
      box.replaceChildren(el("div", { class: "people-grid", "aria-hidden": "true" },
        Array.from({ length: 6 }, () => el("div", { class: "person-row skeleton" }, [el("span", { class: "sk sk-avatar" }), el("span", { class: "sk sk-line", style: "width:60%" })]))));
    }
    return;
  }

  const joined = people.all.filter((u) => !isPendingUser(u));
  const pending = people.all.filter(isPendingUser);
  $("people-sub").textContent = `Kdo má přístup do Clipshare · ${clenove(joined.length)}`;

  const q = fold(people.query.trim());
  const match = (u) => !q || fold(`${u.global_name || ""} ${u.username || ""} ${u.id}`).includes(q);
  const counts = clipIndex.clips ? ownerCounts() : null;
  // Já první, pak podle počtu klipů, pak podle jména.
  const list = joined.filter(match).sort((a, b) =>
    (isMe(b.id) - isMe(a.id)) ||
    ((counts?.get(String(b.id)) || 0) - (counts?.get(String(a.id)) || 0)) ||
    displayName(a).localeCompare(displayName(b), "cs"));
  const waiting = pending.filter(match);

  const sections = [];
  if (list.length) sections.push(el("div", { class: "people-grid" }, list.map((u) => personRow(u, counts))));
  if (waiting.length) {
    sections.push(el("section", { class: "people-pending", "aria-labelledby": "people-pending-title" }, [
      el("h3", { id: "people-pending-title" }, ["Pozvaní", el("span", { class: "count", text: String(waiting.length) })]),
      el("p", { class: "hint", text: "Přístup už mají, jen se ještě nepřihlásili. Jméno a avatar se doplní po prvním přihlášení." }),
      el("div", { class: "people-grid" }, waiting.map((u) => personRow(u, counts))),
    ]));
  }
  if (!sections.length) {
    sections.push(el("div", { class: "state" }, [
      icon("search"), el("h3", { text: `Nikdo neodpovídá „${people.query.trim()}“.` }),
      el("button", { class: "btn btn-secondary", type: "button", onclick: () => { people.query = ""; $("people-search").value = ""; renderPeople(); } }, "Zrušit hledání"),
    ]));
  }
  box.replaceChildren(...sections);
}

$("people-search").addEventListener("input", (e) => { people.query = e.target.value; renderPeople(); });

// ========================================================================
// Profil člena (#people/<uid>)
// ========================================================================
function findPerson(uid) {
  const u = people.all?.find((p) => String(p.id) === uid);
  if (u) return u;
  if (isMe(uid)) return state.user;
  const c = clipIndex.clips?.find((x) => clipOwnerId(x) === uid && x.owner);
  return c ? { id: uid, ...c.owner } : null;
}

function renderPerson() {
  if (state.route?.page !== "person") return;
  const uid = state.route.id;
  const head = $("person-head");
  const box = $("person-clips");
  const u = findPerson(uid);

  if (!u) {
    $("person-clips-toolbar").hidden = true;
    head.replaceChildren();
    if (people.loading || (!people.all && !people.error)) {
      box.replaceChildren(el("p", { class: "count-note", role: "status" }, [el("span", { class: "spinner", "aria-hidden": "true" }), "Načítám profil…"]));
    } else {
      box.replaceChildren(el("div", { class: "state" }, [
        icon("user"), el("h3", { text: "Tenhle člen tu není." }),
        el("p", { text: people.error || "Účet neexistuje nebo nemá přístup do Clipshare." }),
        el("a", { class: "btn btn-secondary", href: "#people" }, "Všichni lidé"),
      ]));
    }
    return;
  }

  const name = displayName(u);
  $("page-title").textContent = name;
  document.title = `${name} · Lidé · Clipshare`;
  const theirs = clipIndex.clips ? clipIndex.clips.filter((c) => clipOwnerId(c) === uid) : null;

  head.replaceChildren(el("div", { class: "person-head" }, [
    avatarNode(u, "avatar avatar-lg"),
    el("div", { class: "person-head-text" }, [
      el("h2", {}, [name, isMe(uid) ? el("span", { class: "pill", text: "Ty" }) : null]),
      el("p", { class: "hint" }, [u.username ? `@${u.username}` : null, theirs ? ` · ${klipy(theirs.length)}` : null]),
    ]),
  ]));

  $("person-clips-toolbar").hidden = !theirs?.length;
  if (!theirs) { box.replaceChildren(...indexLoadingNodes("Načítám klipy…")); return; }
  const q = people.personQuery.trim();
  const list = theirs.filter((c) => clipMatches(c, q));
  if (!theirs.length) {
    box.replaceChildren(el("div", { class: "state" }, [
      icon("film"),
      el("h3", { text: isMe(uid) ? "Tady bude tvoje síň slávy." : "Ticho a prázdnota…" }),
      isMe(uid) ? el("p", { text: "Zatím je to jen prázdná stěna." }) : null,
      isMe(uid)
        ? el("button", { class: "btn btn-primary", type: "button", onclick: (e) => openUpload(e.currentTarget) }, [icon("upload", "icon-sm"), "Nahrát klip"])
        : el("p", { text: "Až něco nahraje, objeví se to tady." }),
    ]));
  } else if (!list.length) {
    box.replaceChildren(el("div", { class: "state" }, [icon("search"), el("h3", { text: `Žádný klip neodpovídá „${q}“.` })]));
  } else {
    box.replaceChildren(el("div", { class: "grid" }, list.map(clipCard)));
  }
}

$("person-clips-search").addEventListener("input", (e) => { people.personQuery = e.target.value; renderPerson(); });

// ========================================================================
// Přidání člena (jen admin)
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

// Vložená zmínka <@123…> nebo ID s mezerami → jen číslice.
function parseDiscordId(raw) {
  const t = raw.trim();
  const m = t.match(/^<@!?(\d+)>$/);
  return (m ? m[1] : t).replace(/\s+/g, "");
}

$("member-form").addEventListener("submit", async (e) => {
  e.preventDefault();
  if (memberBusy) return;
  const uid = parseDiscordId(memberInput.value);
  if (!uid) { memberError("Vlož Discord ID člena."); memberInput.focus(); return; }
  if (!/^\d{17,20}$/.test(uid)) { memberError("Discord ID je číslo se 17 až 20 číslicemi."); memberInput.focus(); return; }
  memberError(null);
  memberBusy = true;
  const submit = $("member-submit");
  setBusy(submit, true, "Přidávám…");
  try {
    const res = await api("/api/user", { method: "POST", body: JSON.stringify({ discord_uid: uid }) });
    const u = res?.user || { id: uid, username: PENDING_USER_NAME, global_name: PENDING_USER_NAME };
    if (people.all) people.all = [...people.all.filter((p) => String(p.id) !== String(u.id)), u];
    people.highlight = String(u.id);
    memberBusy = false;
    setBusy(submit, false);
    closeMemberDialog();
    renderPeople();
    toast("Člen přidán. Přihlásit se může hned.");
    setTimeout(() => { people.highlight = null; }, 2000);
  } catch (err) {
    memberBusy = false;
    setBusy(submit, false);
    if (err.status === 401) { memberDlg.close(); return; }
    memberError(
      err.status === 409 ? "Tenhle účet už přístup má." :
      err.status === 403 ? "Členy může přidávat jen admin." :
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
// Menu účtu
// ========================================================================
function openAccountMenu(anchor) {
  if (menuState?.anchor === anchor) { closeMenu(true); return; }
  openMenu(anchor, [
    { label: "Můj profil", icon: "user", onSelect: () => { location.hash = `#people/${state.user.id}`; } },
    { label: "Odhlásit se", icon: "logout", onSelect: () => logout(null) },
    "sep",
    { label: "Odhlásit ze všech zařízení", icon: "logout", danger: true, onSelect: logoutEverywhere },
  ]);
}

async function logoutEverywhere() {
  let revoked = 0;
  const ok = await confirmAction({
    title: "Odhlásit ze všech zařízení?",
    body: "Odhlásíš se v každém prohlížeči, v aplikaci na ploše i v Discord Activity, včetně tohoto zařízení. Pak se znovu přihlásíš přes Discord.",
    confirmLabel: "Odhlásit všude",
    action: async () => {
      const res = await api("/api/user/logouteverywhere", { method: "POST" });
      revoked = Number(res?.revoked_sessions) || 0;
    },
  });
  if (!ok) return;
  endSession();
  toast(revoked > 1 ? `Odhlášeno ze všech zařízení (${revoked}).` : "Odhlášeno ze všech zařízení.");
}

$$("[data-account-menu]").forEach((b) => b.addEventListener("click", (e) => openAccountMenu(e.currentTarget)));
