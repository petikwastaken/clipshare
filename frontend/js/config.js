// Clipshare – config.js (načítá se jako úplně první)
// ========================================================================
// JEDINÉ MÍSTO, KDE SE NASTAVUJE NASAZENÍ FRONTENDU.
// Kdo si Clipshare nasazuje sám, mění jen tenhle soubor.
// (Backend má vlastní .env: FRONTEND_URL, SPA_REDIRECT_URL, PUBLIC_BASE_URL, REDIRECT_URI.)
// ========================================================================
"use strict";

window.CLIPSHARE_CONFIG = {
  // Doména, na které běží frontend (bez https://). Kontroluje se i subdoména,
  // takže "clipshare.tech" pokryje i "www.clipshare.tech".
  domain: "clipshare.tech",

  // Název instance na úvodní stránce (např. název Discord serveru party).
  // Prázdný = stránka mluví obecně o Clipsharu.
  instanceName: "",

  // Adresa backendu v produkci (bez lomítka na konci).
  apiUrl: "https://api.clipshare.tech",

  // Host úložiště videí (S3 / Cloudflare R2), kam míří presigned URL z backendu.
  // Potřeba jen pro Discord Activity (přepis adres na proxy Discordu).
  storageHost: "4d8579a6ea7d278ac78f47154b0cedfb.r2.cloudflarestorage.com",

  // Lokální vývoj: backend běží na stejném hostname jako frontend, na tomhle portu.
  localApiPort: 5000,

  // Discord aplikace (Developer Portal → General Information → Application ID).
  // Potřeba jen pro Discord Activity.
  discordClientId: "1554062256290009128",

  // Seznam her Discordu (ID + název) pro propojení game tagů s hrou.
  // Originál je https://discord.com/api/v9/applications/detectable (neoficiální,
  // nedokumentované API Discordu). Tady přes vlastní proxy kvůli CORS.
  discordGamesUrl: "https://restless-art-1ccc.clipshare.workers.dev/",

  // Výchozí jazyk, když prohlížeč nehlásí žádný podporovaný ("cs" | "en").
  defaultLanguage: "cs",

  // Multi-POV: o kolik sekund se musí čas klipnutí lišit od času ze srovnání,
  // aby editor nabídl jeho opravu.
  multiPovDateFixSec: 2,
};
