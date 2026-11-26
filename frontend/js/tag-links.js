// Clipshare SPA – tag-links.js
// Propojení tagu s Discordem v dialogu tagu (sekce „Propojení s Discordem“).
//   members tag → jeden člen Discord serveru (seznam posílá bot backendu)
//   games tag   → jedna nebo víc her ze seznamu her Discordu
// Podle propojení auto-tagging pozná, komu nebo jaké hře tag patří.
// Změny se uloží až s tagem (applyTagLinks po uložení tagu).
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

const LINK_RESULTS_MAX = 30;
const LINKABLE_CATEGORIES = ["members", "games"];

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
        .map((g) => ({
          id: g.id,
          name: g.name,
          iconHash: typeof g.icon_hash === "string" ? g.icon_hash : null,
          // Hledá se v názvu i v alternativních názvech („CS2“, „LoL“…).
          folded: [g.name, ...(Array.isArray(g.aliases) ? g.aliases : [])].map(fold),
        })))
      .catch((err) => {
        discordGamesPromise = null; // příště to zkusíme znovu
        throw err;
      });
  }
  return discordGamesPromise;
}

// Ikona hry z CDN Discordu (nebo null, když ji hra nemá).
function gameIconUrl(game) {
  return game?.iconHash ? `https://cdn.discordapp.com/app-icons/${game.id}/${game.iconHash}.png?size=64` : null;
}

function gameIconNode(game, size = "") {
  return avatarNode({ avatar_url: gameIconUrl(game), global_name: game.name }, `avatar avatar-game${size ? ` avatar-${size}` : ""}`);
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

// ========================================================================
// Vyhledávací pole se seznamem výsledků (combobox)
// ========================================================================
// search(query) vrací položky:
//   { key, lead, label, sub, badge, plain, onPick }
//   lead  = obrázek vlevo (profilovka / ikona hry)
//   sub   = šedý text pod názvem (@username)
//   badge = upozornění vpravo (např. „u tagu Petík“)
//   plain = vedlejší volba (např. „Přidat jen podle názvu“)
// Šipky nahoru/dolů vybírají, Enter potvrdí, Esc smaže hledaný text.
function createLinkSearch({ placeholder, search, emptyText }) {
  const listId = `link-list-${Math.random().toString(36).slice(2, 8)}`;
  const input = el("input", {
    class: "link-search-input", type: "text", autocomplete: "off", spellcheck: "false",
    placeholder, "aria-label": placeholder,
    role: "combobox", "aria-expanded": "true", "aria-controls": listId, "aria-autocomplete": "list",
  });
  const clear = el("button", {
    type: "button", class: "link-search-clear", "aria-label": tx("taglink.clear"), hidden: true,
    onclick: () => { input.value = ""; refresh(); input.focus(); },
  }, icon("x", "icon-sm"));
  const list = el("div", { class: "link-search-list", id: listId, role: "listbox" });
  const node = el("div", { class: "link-search" }, [
    el("div", { class: "link-search-bar" }, [icon("search", "icon-sm"), input, clear]),
    list,
  ]);

  let items = [];
  let active = 0;

  function setActive(i) {
    const options = list.querySelectorAll(".link-option");
    if (!options.length) return;
    active = (i + options.length) % options.length;
    options.forEach((o, k) => o.setAttribute("aria-selected", String(k === active)));
    const current = options[active];
    input.setAttribute("aria-activedescendant", current.id);
    current.scrollIntoView({ block: "nearest" });
  }

  function refresh() {
    const q = input.value.trim();
    clear.hidden = !input.value;
    items = search(q);
    active = 0;
    if (!items.length) {
      input.removeAttribute("aria-activedescendant");
      list.replaceChildren(el("div", { class: "link-search-empty" }, typeof emptyText === "function" ? emptyText(q) : emptyText));
      return;
    }
    list.replaceChildren(...items.map((item, i) => el("div", {
      class: `link-option${item.plain ? " is-plain" : ""}`, id: `${listId}-${i}`,
      role: "option", "aria-selected": String(i === 0),
      onmousedown: (e) => e.preventDefault(), // fokus zůstane v poli
      onclick: () => item.onPick(),
      onmousemove: () => { if (active !== i) setActive(i); },
    }, [
      item.lead || null,
      el("span", { class: "link-option-text" }, [
        el("span", { class: "link-option-name" }, item.plain ? item.label : highlightMatch(item.label, q)),
        item.sub ? el("span", { class: "link-option-sub", text: item.sub }) : null,
      ]),
      item.badge ? el("span", { class: "link-option-badge", text: item.badge }) : null,
    ])));
    setActive(0);
    // Tělo dialogu roluje: výsledky posunout do zorného pole, ať nejsou schované pod okrajem.
    if (document.activeElement === input) node.scrollIntoView({ block: "nearest" });
  }

  input.addEventListener("input", refresh);
  input.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") { e.preventDefault(); setActive(active + 1); }
    else if (e.key === "ArrowUp") { e.preventDefault(); setActive(active - 1); }
    else if (e.key === "Enter") {
      e.preventDefault(); // neodeslat formulář tagu
      items[active]?.onPick();
    } else if (e.key === "Escape" && input.value) {
      e.preventDefault(); // nezavírat dialog, jen smazat hledání
      e.stopPropagation();
      input.value = "";
      refresh();
    }
  });

  refresh();
  return { node, input, refresh };
}

// ========================================================================
// Editor propojení (vloží se do dialogu tagu)
// ========================================================================
function createTagLinksEditor(tag, category) {
  const tagId = tag?.id ?? null;
  const original = tag?.links || [];

  // Požadovaný stav (co se uloží):
  //   person: Discord ID člena, nebo null
  //   games:  [{ id, name, iconHash }] (id je null u hry přidané jen podle názvu)
  const originalUser = original.find((l) => l.kind === "user") || null;
  const st = {
    category,
    person: originalUser?.external_id || null,
    games: null,          // vyplní se při prvním zobrazení her (potřebuje názvy)
    members: null,        // seznam členů od backendu
    membersError: null,
    gamesList: null,      // seznam her Discordu
    gamesError: false,
    wantOpen: original.length > 0, // otevřenost si pamatujeme i přes přepnutí kategorie
    reveal: false,        // po rozkliknutí sekce posunout dialog k vyhledávání
  };

  const summaryHint = el("span", { class: "hint" });
  const body = el("div", { class: "edit-advanced-body tag-links-body" });
  const node = el("details", { class: "edit-advanced tag-links", open: st.wantOpen }, [
    el("summary", {}, [icon("chevron-right", "icon-sm chev"), el("span", { text: tx("taglink.title") }), summaryHint]),
    body,
  ]);
  const linkable = () => LINKABLE_CATEGORIES.includes(st.category);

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
  const memberAvatar = (m, cls) => avatarNode({ avatar_url: m.avatar_url, global_name: m.nickname }, cls);
  const tagById = (id) => (tagStore.all || []).find((t) => t.id === id) || null;

  function personRow(member, uid) {
    const ownerTag = member?.tag_id != null && member.tag_id !== tagId ? tagById(member.tag_id) : null;
    return el("div", { class: "link-card" }, [
      member ? memberAvatar(member, "avatar") : el("span", { class: "avatar" }, icon("user", "icon-sm")),
      el("span", { class: "link-card-text" }, [
        el("span", { class: "link-card-name", text: member ? member.nickname : tx("taglink.unknownMember", { id: uid }) }),
        member ? el("span", { class: "link-option-sub", text: `@${member.username}` }) : null,
        ownerTag ? el("span", { class: "link-warning", text: tx("taglink.ownedBy", { tag: tl(ownerTag) }) }) : null,
      ]),
      el("button", {
        type: "button", class: "icon-btn", "aria-label": tx("taglink.unlink"), title: tx("taglink.unlink"),
        onclick: () => { st.person = null; render(); body.querySelector(".link-search-input")?.focus(); },
      }, icon("x", "icon-sm")),
    ]);
  }

  function memberItems(q) {
    let found;
    if (/^\d{15,20}$/.test(q)) {
      // Vložené Discord ID: musí patřit někomu na serveru.
      const m = memberById(q);
      found = m ? [m] : [];
    } else if (!q) {
      found = st.members; // bez hledání ukážeme všechny (seznam je malý)
    } else {
      found = searchByName(st.members, q, (m) => [fold(m.nickname), fold(m.username)]);
    }
    return found.map((m) => {
      const owner = m.tag_id != null && m.tag_id !== tagId ? tagById(m.tag_id) : null;
      return {
        key: m.discord_uid,
        lead: memberAvatar(m, "avatar avatar-md"),
        label: m.nickname,
        sub: `@${m.username}`,
        badge: owner ? tx("taglink.badge", { tag: tl(owner) }) : null,
        onPick: () => { st.person = m.discord_uid; render(); },
      };
    });
  }

  function renderMembers() {
    const hint = el("p", { class: "hint", text: tx("taglink.hint.members") });
    if (st.membersError) return [hint, el("p", { class: "field-error", text: tx("taglink.membersErr", { msg: st.membersError }) })];
    if (!st.members) return [hint, loadingLine(tx("taglink.membersLoading"))];
    if (st.person) return [hint, personRow(memberById(st.person), st.person)];
    if (st.members.length === 0) return [hint, el("p", { class: "hint", text: tx("taglink.membersEmpty") })];

    const search = createLinkSearch({
      placeholder: tx("taglink.memberPh"),
      search: memberItems,
      emptyText: (q) => (/^\d{15,20}$/.test(q) ? tx("taglink.uidUnknown", { id: q }) : tx("taglink.noMatch")),
    });
    return [hint, search.node];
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
      if (known) names.delete(known.name.toLowerCase());
      games.push({ id: l.external_id, name: known?.name || tx("taglink.gameId", { id: l.external_id }), iconHash: known?.iconHash || null });
    }
    for (const n of names) games.push({ id: null, name: n, iconHash: null });
    return games;
  }

  function gameOwner(game) {
    return (game.id && linkOwner("game", game.id, tagId)) || linkOwner("game_name", game.name.toLowerCase(), tagId);
  }

  const isChosen = (game) => st.games.some((g) => (game.id && g.id === game.id) || g.name.toLowerCase() === game.name.toLowerCase());

  function addGame(game) {
    if (!isChosen(game)) st.games.push(game);
    render();
    body.querySelector(".link-search-input")?.focus();
  }

  function gameItems(q) {
    if (!q) return [];
    const found = st.gamesList ? searchByName(st.gamesList, q, (g) => g.folded) : [];
    const items = found.filter((g) => !isChosen(g)).map((g) => {
      const owner = gameOwner(g);
      return {
        key: g.id,
        lead: gameIconNode(g, "md"),
        label: g.name,
        badge: owner ? tx("taglink.badge", { tag: tl(owner) }) : null,
        onPick: () => addGame({ id: g.id, name: g.name, iconHash: g.iconHash }),
      };
    });
    // Hra, kterou Discord nezná (nebo seznam nejde načíst): jen podle názvu.
    const exact = found.some((g) => g.name.toLowerCase() === q.toLowerCase());
    if (!exact && !isChosen({ id: null, name: q })) {
      items.push({
        key: "name-only", plain: true,
        lead: el("span", { class: "avatar avatar-md avatar-game" }, icon("plus", "icon-sm")),
        label: tx("taglink.nameOnly", { name: q }),
        onPick: () => addGame({ id: null, name: q, iconHash: null }),
      });
    }
    return items;
  }

  function renderGames() {
    const hint = el("p", { class: "hint", text: tx("taglink.hint.games") });
    if (!st.gamesList && !st.gamesError) return [hint, loadingLine(tx("taglink.gamesLoading"))];
    if (!st.games) st.games = gamesFromLinks();

    const chosen = st.games.map((g, i) => {
      const owner = gameOwner(g);
      return el("div", { class: "link-card" }, [
        gameIconNode(g),
        el("span", { class: "link-card-text" }, [
          el("span", { class: "link-card-name", text: g.name }),
          g.id ? null : el("span", { class: "link-option-sub", text: tx("taglink.nameOnlyNote") }),
          owner ? el("span", { class: "link-warning", text: tx("taglink.ownedBy", { tag: tl(owner) }) }) : null,
        ]),
        el("button", {
          type: "button", class: "icon-btn", "aria-label": tx("taglink.gameRemove", { name: g.name }), title: tx("taglink.gameRemove", { name: g.name }),
          onclick: () => { st.games.splice(i, 1); render(); },
        }, icon("x", "icon-sm")),
      ]);
    });

    const search = createLinkSearch({
      placeholder: st.games.length ? tx("taglink.gamePhMore") : tx("taglink.gamePh"),
      search: gameItems,
      emptyText: (q) => (q ? tx("taglink.noMatch") : tx("taglink.gameTypeHint")),
    });
    return [
      hint,
      ...chosen,
      search.node,
      st.gamesError ? el("p", { class: "hint", text: tx("taglink.gamesErr") }) : null,
    ];
  }

  function loadingLine(text) {
    return el("p", { class: "hint link-loading" }, [el("span", { class: "spinner", "aria-hidden": "true" }), text]);
  }

  // ---- Vykreslení ----
  // Sekce je vidět u všech kategorií, aby dialog neměnil velikost. U událostí
  // a ostatních je jen neaktivní nadpis s vysvětlením.
  function render() {
    node.classList.toggle("is-disabled", !linkable());
    if (!linkable()) {
      node.open = false;
      summaryHint.textContent = tx("taglink.onlyMembersGames");
      body.replaceChildren();
      return;
    }
    node.open = st.wantOpen;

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
    if (st.reveal) revealSearch();
  }

  // Po rozkliknutí sekce posune tělo dialogu tak, aby bylo vidět vyhledávání
  // i s výsledky, a dá do něj kurzor. Seznam členů/her se může ještě načítat,
  // proto se to zkusí znovu po načtení (render se zavolá znovu).
  function revealSearch() {
    if (body.querySelector(".link-loading")) return; // počkat na data
    st.reveal = false;
    const input = body.querySelector(".link-search-input");
    requestAnimationFrame(() => {
      input?.focus({ preventScroll: true });
      body.scrollIntoView({ block: "end", behavior: "smooth" });
    });
  }

  node.addEventListener("toggle", () => {
    if (!linkable()) { if (node.open) node.open = false; return; }
    if (st.wantOpen === node.open) return;
    st.wantOpen = node.open;
    st.reveal = node.open; // tělo dialogu má pevnou výšku a roluje
    render();
  });
  // Neaktivní sekce nejde rozkliknout.
  node.querySelector("summary").addEventListener("click", (e) => { if (!linkable()) e.preventDefault(); });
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
