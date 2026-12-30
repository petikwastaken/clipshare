// Clipshare SPA: tag-links.js
// Linking a tag with Discord in the tag dialog (the "Link with Discord" section).
//   members tag -> one member of the Discord server (the bot sends the list to the backend)
//   games tag   -> one or more games from Discord's game list
// Auto-tagging uses the link to know which person or game the tag belongs to.
// Changes are only saved with the tag (applyTagLinks after the tag is saved).
// Files load in a fixed order (see spa.html) and share one global scope.
"use strict";

const LINK_RESULTS_MAX = 30;
const LINKABLE_CATEGORIES = ["members", "games"];

// We only download Discord's game list (~25 000 games) once per page load
// and only when it's really needed (a games tag is open). The address is in config.js.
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
          // Searches the name and the alternative names ("CS2", "LoL"...).
          folded: [g.name, ...(Array.isArray(g.aliases) ? g.aliases : [])].map(fold),
        })))
      .catch((err) => {
        discordGamesPromise = null; // we'll try again next time
        throw err;
      });
  }
  return discordGamesPromise;
}

// Game icon from Discord's CDN (or null when the game has none).
function gameIconUrl(game) {
  return game?.iconHash ? `https://cdn.discordapp.com/app-icons/${game.id}/${game.iconHash}.png?size=64` : null;
}

function gameIconNode(game, size = "") {
  return avatarNode({ avatar_url: gameIconUrl(game), global_name: game.name }, `avatar avatar-game${size ? ` avatar-${size}` : ""}`);
}

// Which tag (except `exceptTagId`) does the link kind + externalId belong to?
function linkOwner(kind, externalId, exceptTagId) {
  return (tagStore.all || []).find((t) => t.id !== exceptTagId
    && (t.links || []).some((l) => l.kind === kind && l.external_id === externalId)) || null;
}

// Search: first what starts with the searched text, then what contains it.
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
// Search input with a result list (combobox)
// ========================================================================
// search(query) returns items:
//   { key, lead, label, sub, badge, plain, onPick }
//   lead  = picture on the left (avatar / game icon)
//   sub   = gray text below the name (@username)
//   badge = notice on the right (e.g. "on tag Petík")
//   plain = secondary option (e.g. "Add by name only")
// Up/down arrows select, Enter confirms, Esc clears the searched text.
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
      onmousedown: (e) => e.preventDefault(), // the focus stays in the input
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
    // The dialog body scrolls: move the results into view so they aren't hidden below the edge.
    if (document.activeElement === input) node.scrollIntoView({ block: "nearest" });
  }

  input.addEventListener("input", refresh);
  input.addEventListener("keydown", (e) => {
    if (e.key === "ArrowDown") { e.preventDefault(); setActive(active + 1); }
    else if (e.key === "ArrowUp") { e.preventDefault(); setActive(active - 1); }
    else if (e.key === "Enter") {
      e.preventDefault(); // don't submit the tag form
      items[active]?.onPick();
    } else if (e.key === "Escape" && input.value) {
      e.preventDefault(); // don't close the dialog, just clear the search
      e.stopPropagation();
      input.value = "";
      refresh();
    }
  });

  refresh();
  return { node, input, refresh };
}

// ========================================================================
// Link editor (gets inserted into the tag dialog)
// ========================================================================
function createTagLinksEditor(tag, category) {
  const tagId = tag?.id ?? null;
  const original = tag?.links || [];

  // Wanted state (what will be saved):
  //   person: Discord ID of a member, or null
  //   games:  [{ id, name, iconHash, noName }] (id is null for a game added only by name)
  const originalUser = original.find((l) => l.kind === "user") || null;
  const st = {
    category,
    person: originalUser?.external_id || null,
    games: null,          // filled in when games are shown for the first time (needs the names)
    members: null,        // member list from the backend
    membersError: null,
    gamesList: null,      // Discord's game list
    gamesError: false,
    wantOpen: original.length > 0, // we remember if it's open even when the category changes
    reveal: false,        // after opening the section scroll the dialog to the search
  };

  const summaryHint = el("span", { class: "hint" });
  const body = el("div", { class: "edit-advanced-body tag-links-body" });
  const node = el("details", { class: "edit-advanced tag-links", open: st.wantOpen }, [
    el("summary", {}, [icon("chevron-right", "icon-sm chev"), el("span", { text: tx("taglink.title") }), summaryHint]),
    body,
  ]);
  const linkable = () => LINKABLE_CATEGORIES.includes(st.category);

  // ---- People ----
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
      // Pasted Discord ID: has to belong to someone on the server.
      const m = memberById(q);
      found = m ? [m] : [];
    } else if (!q) {
      found = st.members; // without a search we show everyone (the list is small)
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

  // ---- Games ----
  async function ensureGames() {
    if (st.gamesList || st.gamesError) return;
    try {
      st.gamesList = await loadDiscordGames();
    } catch {
      st.gamesError = true;
    }
    render();
  }

  // Builds a list of games from the tag's links: ID + name from Discord's list,
  // names without an ID separately. 'game' and 'game_name' links of the same game are merged.
  function gamesFromLinks() {
    const games = [];
    const names = new Set(original.filter((l) => l.kind === "game_name").map((l) => l.external_id));
    for (const l of original) {
      if (l.kind !== "game") continue;
      const known = st.gamesList?.find((g) => g.id === l.external_id);
      if (known) names.delete(known.name.toLowerCase());
      games.push({ id: l.external_id, name: known?.name || tx("taglink.gameId", { id: l.external_id }), noName: !known, iconHash: known?.iconHash || null });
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
    // A game Discord doesn't know (or the list can't be loaded): by name only.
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

  // ---- Rendering ----
  // The section is visible for all categories so the dialog doesn't change its size. For events
  // and others it's just an inactive heading with an explanation.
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

  // After opening the section it scrolls the dialog body so the search is visible
  // with its results, and puts the cursor in it. The member/game list can still be loading,
  // so it tries again once loaded (render gets called again).
  function revealSearch() {
    if (body.querySelector(".link-loading")) return; // wait for the data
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
    st.reveal = node.open; // the dialog body has a fixed height and scrolls
    render();
  });
  // An inactive section can't be opened.
  node.querySelector("summary").addEventListener("click", (e) => { if (!linkable()) e.preventDefault(); });
  render();

  return {
    node,
    setCategory(category) { st.category = category; render(); },
    // Saves the link changes of a saved tag. Returns true when something changed.
    async apply(savedTagId) {
      return applyTagLinks(savedTagId, original, st);
    },
  };
}

// ========================================================================
// Saving the links (after the tag is saved)
// ========================================================================
// Only sends the difference from the original state. "force": for a thing that belongs
// to another tag the user saw the notice "saving will move it here".
// Links of another category (after the tag category changes) are deleted by the backend itself.
async function applyTagLinks(tagId, original, st) {
  const calls = [];
  const link = (kind, externalId) => api("/api/tag/link", {
    method: "POST",
    body: JSON.stringify({ tag_id: tagId, kind, external_id: externalId, force: true }),
  });
  const unlink = (l) => api(`/api/tag/link?id=${encodeURIComponent(l.id)}`, { method: "DELETE" })
    .catch((err) => { if (err.status !== 404) throw err; }); // doesn't exist anymore -> fine

  if (st.category === "members") {
    const before = original.find((l) => l.kind === "user") || null;
    // A new person replaces the previous one (the backend unlinks them itself).
    if (st.person && st.person !== before?.external_id) calls.push(() => link("user", st.person));
    if (!st.person && before) calls.push(() => unlink(before));
  }

  if (st.category === "games" && st.games) {
    const wantIds = new Set(st.games.filter((g) => g.id).map((g) => g.id));
    // "Game 123" is only a label for a game that isn't in the list, it never gets saved as a name.
    const wantNames = new Set(st.games.filter((g) => !g.noName).map((g) => g.name.toLowerCase()));
    const haveIds = new Set();
    const haveNames = new Set();
    for (const l of original) {
      if (l.kind === "game") haveIds.add(l.external_id);
      if (l.kind === "game_name") haveNames.add(l.external_id);
      if ((l.kind === "game" && !wantIds.has(l.external_id)) || (l.kind === "game_name" && !wantNames.has(l.external_id))) {
        calls.push(() => unlink(l));
      }
    }
    // For a game from Discord's list we save both the ID and the name: Discord sometimes sends
    // the same game without an ID, only with its name.
    for (const id of wantIds) if (!haveIds.has(id)) calls.push(() => link("game", id));
    for (const name of wantNames) if (!haveNames.has(name)) calls.push(() => link("game_name", name));
  }

  // One by one, not all at once: the unlink has to happen before the new link.
  for (const call of calls) await call();
  return calls.length > 0;
}
