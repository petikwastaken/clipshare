// Clipshare – Discord Activity: handshake → přihlášení přes Discord → otevřít Clipshare
// Docs: https://docs.discord.com/developers/activities/overview
//
// Přihlášení:
//   1) sdk.commands.authorize() → Discord ukáže okno „Autorizovat“ a vrátí code
//   2) POST /backend/callback { code } → backend vymění code, nastaví cookie „relace“
//      (v Activity musí být SameSite=None; Secure; Partitioned)
//   3) přechod na spa.html – SPA pak volá API přes /backend (viz activity-env.js)
"use strict";

(async function () {
  // Veřejné Client ID aplikace (stejné jako DISCORD_CLIENT_ID v .env).
  const CLIENT_ID = "1554062256290009128";
  const READY_TIMEOUT_MS = 10000;
  const PARAMS_KEY = "clipshare.activityParams";

  const LOGIN_ERRORS = {
    not_allowed: "Tento Discord účet nemá přístup do Clipshare.",
    token_exchange: "Přihlášení přes Discord selhalo. Zkus to znovu.",
    missing_code: "Discord nevrátil přihlašovací kód. Zkus to znovu.",
    profile: "Nepodařilo se načíst tvůj Discord profil. Zkus to znovu.",
  };

  const $ = (id) => document.getElementById(id);
  const setStatus = (state, text) => {
    $("status").dataset.state = state;
    $("status-text").textContent = text;
  };

  const params = new URLSearchParams(location.search);

  // Otevřeno mimo Discord (běžný prohlížeč) – SDK by čekalo donekonečna.
  if (!params.has("frame_id")) {
    setStatus("idle", "Tahle stránka je určená pro spuštění uvnitř Discordu jako Activity.");
    $("web-link").hidden = false;
    return;
  }
  // Parametry si pamatujeme, aby se SPA mohla vrátit k přihlášení (odhlášení, vypršení).
  try { sessionStorage.setItem(PARAMS_KEY, location.search); } catch { /* nevadí */ }

  if (!window.DiscordSDK) {
    setStatus("error", "Discord SDK se nepodařilo načíst.");
    return;
  }

  let sdk;
  try {
    sdk = new window.DiscordSDK(CLIENT_ID);
  } catch (err) {
    setStatus("error", `SDK se nepodařilo spustit: ${err.message}`);
    return;
  }

  const timer = setTimeout(() => setStatus("error", "Discord neodpověděl. Zkus Activity zavřít a spustit znovu."), READY_TIMEOUT_MS);
  try {
    await sdk.ready();
  } catch (err) {
    clearTimeout(timer);
    setStatus("error", `Spojení s Discordem selhalo: ${err.message}`);
    return;
  }
  clearTimeout(timer);

  // Údaje pro diagnostiku (zobrazí se jen když se nepodaří pokračovat).
  const platformName = { desktop: "Počítač", mobile: "Mobil" }[sdk.platform] || sdk.platform || "neznámá";
  $("fact-platform").textContent = platformName;
  $("fact-guild").textContent = sdk.guildId || "soukromá zpráva";
  $("fact-channel").textContent = sdk.channelId || "–";
  $("fact-instance").textContent = sdk.instanceId || "–";

  const openBtn = $("open-web");
  openBtn.addEventListener("click", async () => {
    try { await sdk.commands.openExternalLink({ url: "https://clipshare.tech/spa.html" }); }
    catch (err) { setStatus("error", `Odkaz se nepodařilo otevřít: ${err.message}`); }
  });

  const loginBtn = $("login-again");
  loginBtn.addEventListener("click", () => login());

  function stop(state, text) {
    setStatus(state, text);
    $("facts").hidden = false;
    openBtn.hidden = false;
    loginBtn.hidden = false;
  }

  async function isLoggedIn() {
    try {
      const res = await fetch("/backend/api/me", { credentials: "include" });
      return res.ok;
    } catch {
      return false;
    }
  }

  function openClipshare() {
    setStatus("ok", "Přihlášeno – otevírám Clipshare…");
    location.replace("spa.html");
  }

  async function login() {
    loginBtn.hidden = true;
    setStatus("loading", "Čekám na autorizaci v Discordu…");
    let code;
    try {
      ({ code } = await sdk.commands.authorize({
        client_id: CLIENT_ID,
        response_type: "code",
        state: "",
        prompt: "none",
        scope: ["identify"],
      }));
    } catch (err) {
      stop("idle", "Autorizace byla zrušena. Bez ní se do Clipshare nepřihlásíš.");
      return;
    }

    setStatus("loading", "Přihlašuji…");
    let res;
    let data = null;
    try {
      res = await fetch("/backend/callback", {
        method: "POST",
        credentials: "include",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ code }),
      });
      data = await res.json().catch(() => null);
    } catch {
      stop("error", "Nepodařilo se spojit se serverem Clipshare. Zkontroluj URL mapování /backend.");
      return;
    }
    if (!res.ok) {
      stop("error", LOGIN_ERRORS[data?.error] || `Přihlášení selhalo (HTTP ${res.status}).`);
      return;
    }

    // Ověřit, že prohlížeč cookie opravdu uložil a posílá.
    if (!(await isLoggedIn())) {
      stop("error", "Přihlášení proběhlo, ale Discord nepodržel přihlašovací cookie. Backend ji musí nastavit jako SameSite=None; Secure; Partitioned.");
      return;
    }
    openClipshare();
  }

  setStatus("loading", "Ověřuji přihlášení…");
  if (await isLoggedIn()) openClipshare();
  else login();
})();
