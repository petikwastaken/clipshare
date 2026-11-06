// Musí se načíst PŘED Embedded App SDK.
// SDK posílá handshake rodičovskému oknu (Discordu) s cílovým originem
// podle document.referrer. Po našem přesměrování index.html → activity.html
// je referrer naše vlastní stránka (…discordsays.com), takže by prohlížeč
// zprávu zahodil. Vrátíme původní origin Discordu z parametru cs_ref
// (jen ze seznamu povolených), jinak prázdný referrer → SDK pošle na "*".
(function () {
  var DISCORD_ORIGINS = [
    "https://discord.com",
    "https://ptb.discord.com",
    "https://canary.discord.com",
    "https://discordapp.com",
    "https://ptb.discordapp.com",
    "https://canary.discordapp.com",
  ];
  var ref = new URLSearchParams(location.search).get("cs_ref");
  var current = document.referrer || "";
  var fixed = null;
  if (ref && DISCORD_ORIGINS.indexOf(ref) !== -1) fixed = ref + "/";
  else if (current.indexOf(location.origin) === 0) fixed = "";
  if (fixed === null) return; // referrer je v pořádku (stránka otevřená přímo Discordem)
  try {
    Object.defineProperty(document, "referrer", { configurable: true, get: function () { return fixed; } });
  } catch (e) { /* nevadí – SDK použije původní referrer */ }
})();
