// Clipshare SPA – autotag.js
// Tlačítko „Otagovat automaticky“ (okno nahrávání i úprava klipu).
// Backend (POST /api/autotag) podle reportů z Discord bota zjistí, co autor
// klipu v daném čase hrál a kdo s ním byl ve voicu, a vrátí vhodné tagy.
// Tady se jen přidají do výběru tagů, jako by je tam dal uživatel sám.
// Na klip se uloží až s klipem (tlačítkem Uložit), do té doby jdou odebrat.
// Soubory se načítají v pevném pořadí (viz spa.html) a sdílejí jeden globální obor.
"use strict";

// button, status = prvky z spa.html, picker = výběr tagů (createTagPicker).
// getRequest() vrátí { discord_uid, start, end } (časy jako ISO text),
// nebo { error: "text" }, když klip ještě nemá potřebné údaje.
// onApplied() se zavolá po přidání tagů do výběru.
// Backend vrací chybu jako kód (např. {"error": "autotagging_failed"}).
// Kód přeložíme přes js/lang; neznámý kód nebo výpadek spojení → obecná hláška.
const AUTOTAG_ERROR_CODES = ["invalid_discord_uid", "invalid_time", "invalid_range", "autotagging_failed"];

function autotagErrorText(err) {
  const code = err.data?.error;
  if (AUTOTAG_ERROR_CODES.includes(code)) return tx(`autotag.error.${code}`);
  return tx("autotag.err", { msg: err.message });
}

function setupAutotagButton({ button, status, picker, getRequest, onApplied }) {
  let request = 0; // ochrana proti pozdní odpovědi pro předchozí klip

  function setStatus(text, type = "info") {
    status.hidden = !text;
    status.className = `autotag-status is-${type}`;
    status.replaceChildren(...(text ? [icon(type === "error" ? "alert" : "sparkles", "icon-sm"), text] : []));
  }

  function setBusy(busy) {
    button.disabled = busy;
    button.replaceChildren(...(busy
      ? [el("span", { class: "spinner", "aria-hidden": "true" }), tx("autotag.working")]
      : [icon("sparkles", "icon-sm"), tx("autotag.button")]));
  }

  button.title = tx("autotag.title");
  button.addEventListener("click", async () => {
    const body = getRequest();
    if (!body) return;
    if (body.error) { setStatus(body.error, "error"); return; }

    const mine = ++request;
    setBusy(true);
    setStatus("");
    try {
      const data = await api("/api/autotag", { method: "POST", body: JSON.stringify(body) });
      if (mine !== request) return;

      // Auto-tagging mohl vytvořit nové tagy: obnovit seznam tagů,
      // aby je výběr i zbytek aplikace znaly.
      const tags = data?.tags || [];
      if (tags.some((t) => !(tagStore.all || []).some((known) => known.id === t.id))) await loadTags(true);

      const current = picker.getSelectedTags();
      const added = tags.filter((t) => !current.some((c) => c.id === t.id));
      picker.setSelected([...current, ...added]);
      onApplied?.();
      setStatus(tx("autotag.added", { n: added.length }), added.length ? "success" : "info");
    } catch (err) {
      if (err.status === 401 || mine !== request) return;
      setStatus(autotagErrorText(err), "error");
    } finally {
      if (mine === request) setBusy(false);
    }
  });

  return {
    // Při přepnutí na jiný klip: smazat hlášku a zapomenout běžící dotaz.
    reset() {
      request++;
      setBusy(false);
      setStatus("");
    },
  };
}
