// Clipshare SPA – tag-links.js
// Propojení tagu s Discordem v dialogu tagu (sekce „Propojení s Discordem“).
//   members tag → jeden člen Discord serveru (seznam posílá bot backendu)
//   games tag   → jedna nebo víc her ze seznamu her Discordu
// Podle propojení auto-tagging pozná, komu nebo jaké hře tag patří.
// Změny se uloží až s tagem (applyTagLinks po uložení tagu).
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

const LINK_RESULTS_MAX = 8;

// Seznam her Discordu (~25 000 her) stahujeme jen jednou za načtení stránky
// a jen když je opravdu potřeba (otevřený games tag). Adresa je v config.js.
let discordGamesPromise = null;

function loadDiscordGames() {
  if (!discordGamesPromise) {
    discordGamesPromise = fetch(window.CLIPSHARE_CONFIG.discordGamesUrl)
      .then((res) => {
        if (!res.ok) throw new Error(`HTTP ${res.status}`);
        return res.json();
      })
      .then((data) => (Array.isArray(data) ? data : [])
        .filter((g) => typeof g?.id === "string" && typeof g?.name === "string")
        .map((g) => ({ id: g.id, name: g.name, folded: fold(g.name) })))
      .catch((err) => {
        discordGamesPromise = null; // příště to zkusíme znovu
        throw err;
      });
  }
  return discordGamesPromise;
}

// Kterému tagu (kromě `exceptTagId`) patří propojení kind + externalId?
function linkOwner(kind, externalId, exceptTagId) {
  return (tagStore.all || []).find((t) => t.id !== exceptTagId
    && (t.links || []).some((l) => l.kind === kind && l.external_id === externalId)) || null;
}

// Hledání: nejdřív to, co hledaným textem začíná, pak to, co ho obsahuje.
function searchByName(items, query, getNames) {
  const q = fold(query.trim());
  if (!q) return [];
  const starts = [];
  const contains = [];
  for (const item of items) {
    const names = getNames(item);
    if (names.some((n) => n.startsWith(q))) starts.push(item);
    else if (names.some((n) => n.includes(q))) contains.push(item);
    if (starts.length >= LINK_RESULTS_MAX) break;
  }
  return starts.concat(contains).slice(0, LINK_RESULTS_MAX);
}

// Enter ve vyhledávání vybere první výsledek (a neodešle formulář tagu).
function pickFirstOnEnter(input, box) {
  input.addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    e.preventDefault();
    box.querySelector(".link-option")?.click();
  });
}

// ========================================================================
// Editor propojení (vloží se do dialogu tagu)
// ========================================================================
function createTagLinksEditor(tag, category) {
  const tagId = tag?.id ?? null;
  const original = tag?.links || [];

  // Požadovaný stav (co se uloží):
  //   person: Discord ID člena, nebo null
  //   games:  [{ id, name }] (id je null u hry přidané jen podle názvu)
  const originalUser = original.find((l) => l.kind === "user") || null;
  const st = {
    category,
    person: originalUser?.external_id || null,
    games: null,          // vyplní se při prvním zobrazení her (potřebuje názvy)
    members: null,        // seznam členů od backendu
    membersError: null,
    gamesList: null,      // seznam her Discordu
    gamesError: false,
  };

  const summaryHint = el("span", { class: "hint" });
  const body = el("div", { class: "edit-advanced-body tag-links-body" });
  const node = el("details", { class: "edit-advanced tag-links", open: original.length > 0 }, [
    el("summary", {}, [icon("chevron-right", "icon-sm chev"), el("span", { text: tx("taglink.title") }), summaryHint]),
    body,
  ]);

  // ---- Lidé ----
  async function ensureMembers() {
    if (st.members || st.membersError) return;
    try {
      const data = await api("/api/discord/members");
      st.members = Array.isArray(data) ? data : [];
    } catch (err) {
      st.membersError = err.message;
    }
    render();
  }

  const memberById = (uid) => st.members?.find((m) => m.discord_uid === uid) || null;

  function personRow(member, uid) {
    const name = member ? member.nickname : tx("taglink.unknownMember", { id: uid });
    const ownerTag = member?.tag_id != null && member.tag_id !== tagId
      ? (tagStore.all || []).find((t) => t.id === member.tag_id) : null;
    return el("div", { class: "link-person" }, [
      avatarNode(member ? { avatar_url: member.avatar_url, global_name: member.nickname } : null, "avatar"),
      el("span", { class: "person-text" }, [
        el("span", { class: "person-name-text", text: name }),
        member ? el("span", { class: "person-handle", text: `@${member.username}` }) : null,
        ownerTag ? el("span", { class: "link-warning", text: tx("taglink.ownedBy", { tag: tl(ownerTag) }) }) : null,
      ]),
      el("button", {
        type: "button", class: "btn btn-ghost btn-sm", text: tx("taglink.unlink"),
        onclick: () => { st.person = null; render(); body.querySelector(".input")?.focus(); },
      }),
    ]);
  }

  function renderMembers() {
    const hint = el("p", { class: "hint", text: tx("taglink.hint.members") });
    if (st.membersError) return [hint, el("p", { class: "field-error", text: tx("taglink.membersErr", { msg: st.membersError }) })];
    if (!st.members) return [hint, el("p", { class: "hint" }, [el("span", { class: "spinner", "aria-hidden": "true" }), " ", tx("taglink.membersLoading")])];
    if (st.person) return [hint, personRow(memberById(st.person), st.person)];
    if (st.members.length === 0) return [hint, el("p", { class: "hint", text: tx("taglink.membersEmpty") })];

    const input = el("input", {
      class: "input", type: "search", autocomplete: "off",
      placeholder: tx("taglink.memberPh"), "aria-label": tx("taglink.memberPh"),
    });
    const results = el("div", { class: "link-results" });
    const update = () => {
      const q = input.value.trim();
      let found;
      if (/^\d{15,20}$/.test(q)) {
        // Vložené Discord ID: musí patřit někomu na serveru.
        const m = memberById(q);
        found = m ? [m] : [];
        if (!m) { results.replaceChildren(el("p", { class: "hint", text: tx("taglink.uidUnknown", { id: q }) })); return; }
      } else {
        found = searchByName(st.members, q, (m) => [fold(m.nickname), fold(m.username)]);
      }
      if (q && found.length === 0) { results.replaceChildren(el("p", { class: "hint", text: tx("taglink.noMatch") })); return; }
      results.replaceChildren(...found.map((m) => el("button", {
        type: "button", class: "link-option",
        onclick: () => { st.person = m.discord_uid; render(); },
      }, [
        avatarNode({ avatar_url: m.avatar_url, global_name: m.nickname }, "avatar avatar-sm"),
        el("span", { class: "link-option-name", text: m.nickname }),
        el("span", { class: "person-handle", text: `@${m.username}` }),
      ])));
    };
    input.addEventListener("input", update);
    pickFirstOnEnter(input, results);
    return [hint, el("div", { class: "tag-search" }, [icon("search", "icon-sm"), input]), results];
  }

  // ---- Hry ----
  async function ensureGames() {
    if (st.gamesList || st.gamesError) return;
    try {
      st.gamesList = await loadDiscordGames();
    } catch {
      st.gamesError = true;
    }
    render();
  }

  // Z propojení tagu sestaví seznam her: ID + název ze seznamu Discordu,
  // názvy bez ID zvlášť. Propojení 'game' a 'game_name' téže hry se spojí.
  function gamesFromLinks() {
    const games = [];
    const names = new Set(original.filter((l) => l.kind === "game_name").map((l) => l.external_id));
    for (const l of original) {
      if (l.kind !== "game") continue;
      const known = st.gamesList?.find((g) => g.id === l.external_id);
      const name = known?.name || tx("taglink.gameId", { id: l.external_id });
      if (known) names.delete(known.name.toLowerCase());
      games.push({ id: l.external_id, name });
    }
    for (const n of names) games.push({ id: null, name: n });
    return games;
  }

  function gameOwner(game) {
    return (game.id && linkOwner("game", game.id, tagId)) || linkOwner("game_name", game.name.toLowerCase(), tagId);
  }

  function addGame(game) {
    const dup = st.games.some((g) => (game.id && g.id === game.id) || g.name.toLowerCase() === game.name.toLowerCase());
    if (!dup) st.games.push(game);
    render();
    body.querySelector(".input")?.focus();
  }

  function renderGames() {
    const hint = el("p", { class: "hint", text: tx("taglink.hint.games") });
    if (!st.gamesList && !st.gamesError) {
      return [hint, el("p", { class: "hint" }, [el("span", { class: "spinner", "aria-hidden": "true" }), " ", tx("taglink.gamesLoading")])];
    }
    if (!st.games) st.games = gamesFromLinks();

    const chosen = st.games.map((g, i) => {
      const owner = gameOwner(g);
      return el("div", { class: "link-person link-game" }, [
        el("span", { class: "person-text" }, [
          el("span", { class: "person-name-text", text: g.name }),
          g.id ? null : el("span", { class: "person-handle", text: tx("taglink.nameOnlyNote") }),
          owner ? el("span", { class: "link-warning", text: tx("taglink.ownedBy", { tag: tl(owner) }) }) : null,
        ]),
        el("button", {
          type: "button", class: "icon-btn", "aria-label": tx("taglink.gameRemove", { name: g.name }),
          onclick: () => { st.games.splice(i, 1); render(); },
        }, icon("x", "icon-sm")),
      ]);
    });

    const input = el("input", {
      class: "input", type: "search", autocomplete: "off",
      placeholder: tx("taglink.gamePh"), "aria-label": tx("taglink.gamePh"),
    });
    const results = el("div", { class: "link-results" });
    const update = () => {
      const q = input.value.trim();
      if (!q) { results.replaceChildren(); return; }
      const found = st.gamesList ? searchByName(st.gamesList, q, (g) => [g.folded]) : [];
      const exact = found.some((g) => g.name.toLowerCase() === q.toLowerCase());
      results.replaceChildren(
        ...found.map((g) => el("button", {
          type: "button", class: "link-option",
          onclick: () => addGame({ id: g.id, name: g.name }),
        }, el("span", { class: "link-option-name", text: g.name }))),
        // Hra, kterou Discord nezná (nebo seznam nejde načíst): jen podle názvu.
        exact ? null : el("button", {
          type: "button", class: "link-option link-option-plain",
          onclick: () => addGame({ id: null, name: q }),
        }, [icon("plus", "icon-sm"), el("span", { class: "link-option-name", text: tx("taglink.nameOnly", { name: q }) })]),
      );
    };
    input.addEventListener("input", update);
    pickFirstOnEnter(input, results);

    return [
      hint,
      ...chosen,
      el("div", { class: "tag-search" }, [icon("search", "icon-sm"), input]),
      st.gamesError ? el("p", { class: "hint", text: tx("taglink.gamesErr") }) : null,
      results,
    ];
  }

  // ---- Vykreslení ----
  function render() {
    node.hidden = st.category !== "members" && st.category !== "games";
    if (node.hidden) return;

    if (st.category === "members") {
      const m = st.person && memberById(st.person);
      summaryHint.textContent = st.person ? (m ? m.nickname : st.person) : tx("taglink.none");
      if (node.open) ensureMembers();
      body.replaceChildren(...renderMembers().filter(Boolean));
    } else {
      const games = st.games || gamesFromLinks();
      summaryHint.textContent = games.length ? games.map((g) => g.name).join(", ") : tx("taglink.none");
      if (node.open) ensureGames();
      body.replaceChildren(...renderGames().filter(Boolean));
    }
  }

  node.addEventListener("toggle", render);
  render();

  return {
    node,
    setCategory(category) { st.category = category; render(); },
    // Uloží změny propojení u uloženého tagu. Vrátí true, když se něco změnilo.
    async apply(savedTagId) {
      return applyTagLinks(savedTagId, original, st);
    },
  };
}

// ========================================================================
// Uložení propojení (po uložení tagu)
// ========================================================================
// Pošle jen rozdíl proti původnímu stavu. "force": uživatel u věci, která
// patří jinému tagu, viděl upozornění „uložením se přesune sem“.
// Propojení jiné kategorie (po změně kategorie tagu) maže backend sám.
async function applyTagLinks(tagId, original, st) {
  const calls = [];
  const link = (kind, externalId) => api("/api/tag/link", {
    method: "POST",
    body: JSON.stringify({ tag_id: tagId, kind, external_id: externalId, force: true }),
  });
  const unlink = (l) => api(`/api/tag/link?id=${encodeURIComponent(l.id)}`, { method: "DELETE" })
    .catch((err) => { if (err.status !== 404) throw err; }); // už neexistuje → v pořádku

  if (st.category === "members") {
    const before = original.find((l) => l.kind === "user") || null;
    // Nový člověk nahradí předchozího (backend ho odpojí sám).
    if (st.person && st.person !== before?.external_id) calls.push(() => link("user", st.person));
    if (!st.person && before) calls.push(() => unlink(before));
  }

  if (st.category === "games" && st.games) {
    const wantIds = new Set(st.games.filter((g) => g.id).map((g) => g.id));
    const wantNames = new Set(st.games.map((g) => g.name.toLowerCase()));
    const haveIds = new Set();
    const haveNames = new Set();
    for (const l of original) {
      if (l.kind === "game") haveIds.add(l.external_id);
      if (l.kind === "game_name") haveNames.add(l.external_id);
      if ((l.kind === "game" && !wantIds.has(l.external_id)) || (l.kind === "game_name" && !wantNames.has(l.external_id))) {
        calls.push(() => unlink(l));
      }
    }
    // U hry ze seznamu Discordu ukládáme ID i název: Discord někdy pošle
    // stejnou hru bez ID, jen s názvem.
    for (const id of wantIds) if (!haveIds.has(id)) calls.push(() => link("game", id));
    for (const name of wantNames) if (!haveNames.has(name)) calls.push(() => link("game_name", name));
  }

  // Postupně, ne naráz: odpojení musí proběhnout dřív než nové propojení.
  for (const call of calls) await call();
  return calls.length > 0;
}
