// Clipshare SPA – autotag.js
// Tlačítko „Otagovat automaticky“ v liště výběru tagů (nahrávání i úprava klipu),
// vpravo od hledání. Obyčejné tlačítko s pevným textem (nic se nevysouvá,
// takže se lišta při najetí myší nepřeskládá). Výsledek („Přidány 3 tagy“)
// a chyby se ukážou na pár sekund pod lištou.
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

// Jak dlouho je pod lištou vidět výsledek („Přidány 3 tagy“).
const AUTOTAG_RESULT_MS = 4000;

function setupAutotagButton({ button, status, picker, getRequest, onApplied }) {
  let request = 0;    // ochrana proti pozdní odpovědi pro předchozí klip
  let resultTimer = 0;

  // Stav tlačítka: "idle" nebo "busy" (místo ikony točítko, text stejný,
  // aby tlačítko neměnilo šířku).
  function setButton(mode) {
    button.disabled = mode === "busy";
    button.setAttribute("aria-busy", String(mode === "busy"));
    button.replaceChildren(
      mode === "busy" ? el("span", { class: "spinner" }) : icon("tag", "icon-sm"),
      el("span", { text: tx("autotag.button") }),
    );
  }

  // Hláška pod lištou: chyba zůstane, výsledek po chvíli zmizí.
  function setStatus(text, kind = "error") {
    clearTimeout(resultTimer);
    status.hidden = !text;
    status.className = `autotag-status is-${kind}`;
    status.replaceChildren(...(text ? [icon(kind === "ok" ? "check" : "alert", "icon-sm"), text] : []));
    if (text && kind === "ok") resultTimer = setTimeout(() => setStatus(""), AUTOTAG_RESULT_MS);
  }
  const setError = (text) => setStatus(text, "error");

  button.title = tx("autotag.title");
  setButton("idle");

  button.addEventListener("click", async () => {
    const body = getRequest();
    if (!body) return;
    if (body.error) { setError(body.error); return; }

    const mine = ++request;
    setButton("busy");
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
      setButton("idle");
      setStatus(tx("autotag.added", { n: added.length }), "ok");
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
