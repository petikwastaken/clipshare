// Clipshare Discord Activity: handshake -> login through Discord -> open Clipshare
// Docs: https://docs.discord.com/developers/activities/overview
//
// Login:
//   1) sdk.commands.authorize() -> Discord shows the "Authorize" window and returns code
//   2) POST /backend/callback { code } -> the backend exchanges the code and sets the "relace" cookie
//      (in the Activity it has to be SameSite=None; Secure; Partitioned)
//   3) go to spa.html, the SPA then calls the API through /backend (see activity-env.js)
"use strict";

(async function () {
  // Public Client ID of the application (same as DISCORD_CLIENT_ID in .env), set in js/config.js.
  const CLIENT_ID = window.CLIPSHARE_CONFIG.discordClientId;
  const READY_TIMEOUT_MS = 10000;
  const PARAMS_KEY = "clipshare.activityParams";

  const LOGIN_ERRORS = {
    not_allowed: tx("login.err.notAllowed"),
    token_exchange: tx("login.err.tokenExchange"),
    missing_code: tx("login.err.missingCode"),
    profile: tx("login.err.profile"),
  };

  const $ = (id) => document.getElementById(id);
  const setStatus = (state, text) => {
    $("status").dataset.state = state;
    $("status-text").textContent = text;
  };

  const params = new URLSearchParams(location.search);

  // Opened outside Discord (normal browser), the SDK would wait forever.
  if (!params.has("frame_id")) {
    setStatus("idle", tx("act.outsideDiscord"));
    $("web-link").hidden = false;
    return;
  }
  // We remember the parameters so the SPA can come back to the login (logout, expired session).
  try { sessionStorage.setItem(PARAMS_KEY, location.search); } catch { /* doesn't matter */ }

  if (!window.DiscordSDK) {
    setStatus("error", tx("act.sdkMissing"));
    return;
  }

  let sdk;
  try {
    sdk = new window.DiscordSDK(CLIENT_ID);
  } catch (err) {
    setStatus("error", tx("act.sdkFailed", { msg: err.message }));
    return;
  }

  const timer = setTimeout(() => setStatus("error", tx("act.timeout")), READY_TIMEOUT_MS);
  try {
    await sdk.ready();
  } catch (err) {
    clearTimeout(timer);
    setStatus("error", tx("act.readyFailed", { msg: err.message }));
    return;
  }
  clearTimeout(timer);

  // Info for debugging (only shown when we can't continue).
  const platformName = { desktop: tx("act.platform.desktop"), mobile: tx("act.platform.mobile") }[sdk.platform] || sdk.platform || tx("act.platform.unknown");
  $("fact-platform").textContent = platformName;
  $("fact-guild").textContent = sdk.guildId || tx("act.dm");
  $("fact-channel").textContent = sdk.channelId || "–";
  $("fact-instance").textContent = sdk.instanceId || "–";

  const openBtn = $("open-web");
  openBtn.addEventListener("click", async () => {
    try { await sdk.commands.openExternalLink({ url: `https://${window.CLIPSHARE_CONFIG.domain}/spa.html` }); }
    catch (err) { setStatus("error", tx("act.linkFailed", { msg: err.message })); }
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
    setStatus("ok", tx("act.opening"));
    location.replace("spa.html");
  }

  async function login() {
    loginBtn.hidden = true;
    setStatus("loading", tx("act.waitingAuth"));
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
      stop("idle", tx("act.authCancelled"));
      return;
    }

    setStatus("loading", tx("act.signingIn"));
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
      stop("error", tx("act.serverUnreachable"));
      return;
    }
    if (!res.ok) {
      stop("error", LOGIN_ERRORS[data?.error] || tx("act.loginHttp", { status: res.status }));
      return;
    }

    // Check that the browser really saved the cookie and sends it.
    if (!(await isLoggedIn())) {
      stop("error", tx("act.cookieLost"));
      return;
    }
    openClipshare();
  }

  setStatus("loading", tx("act.checking"));
  if (await isLoggedIn()) openClipshare();
  else login();
})();
