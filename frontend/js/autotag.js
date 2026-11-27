// Clipshare SPA – autotag.js
// Tlačítko „Otagovat automaticky“ v liště výběru tagů (nahrávání i úprava klipu),
// vpravo od hledání. Normálně jen ikona, popisek se ukáže při najetí myší.
// Výsledek („Přidány 3 tagy“) ukáže na pár sekund přímo v textu tlačítka.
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

// Jak dlouho tlačítko ukazuje výsledek („Přidány 3 tagy“), než se vrátí k popisku.
const AUTOTAG_RESULT_MS = 4000;

function setupAutotagButton({ button, status, picker, getRequest, onApplied }) {
  let request = 0;    // ochrana proti pozdní odpovědi pro předchozí klip
  let resultTimer = 0;

  // Stav tlačítka: "idle" (jen ikona, popisek při najetí myší),
  // "busy" (hledá), "done" (výsledek v textu). V "busy" a "done" je
  // tlačítko roztažené i bez myši (viz .btn-magic v app.css).
  function setButton(mode, text = tx("autotag.button")) {
    clearTimeout(resultTimer);
    button.dataset.state = mode;
    button.disabled = mode === "busy";
    button.setAttribute("aria-busy", String(mode === "busy"));
    button.replaceChildren(
      el("span", { class: "btn-magic-icon", "aria-hidden": "true" },
        mode === "busy" ? el("span", { class: "spinner" }) : icon("sparkles", "icon-sm")),
      el("span", { class: "btn-magic-label", text }),
    );
    if (mode === "done") resultTimer = setTimeout(() => setButton("idle"), AUTOTAG_RESULT_MS);
  }

  // Pod lištou se ukazují jen chyby (výsledek je v tlačítku).
  function setError(text) {
    status.hidden = !text;
    status.className = "autotag-status is-error";
    status.replaceChildren(...(text ? [icon("alert", "icon-sm"), text] : []));
  }

  button.title = tx("autotag.title");
  // Výsledek se mění v tlačítku: čtečka obrazovky ho přečte díky aria-live.
  button.setAttribute("aria-live", "polite");
  setButton("idle");

  button.addEventListener("click", async () => {
    const body = getRequest();
    if (!body) return;
    if (body.error) { setError(body.error); return; }

    const mine = ++request;
    setButton("busy", tx("autotag.working"));
    setError("");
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
      setButton("done", tx("autotag.added", { n: added.length }));
    } catch (err) {
      if (mine !== request) return;
      setButton("idle");
      if (err.status !== 401) setError(autotagErrorText(err));
    }
  });

  return {
    // Při přepnutí na jiný klip: smazat hlášku a zapomenout běžící dotaz.
    reset() {
      request++;
      setButton("idle");
      setError("");
    },
  };
}
