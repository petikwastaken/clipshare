// Clipshare: config.js (loads as the very first file)
// ========================================================================
// THE ONLY PLACE WHERE THE FRONTEND DEPLOYMENT IS CONFIGURED.
// If you host Clipshare yourself, this is the only file you change.
// (The backend has its own .env: FRONTEND_URL, SPA_REDIRECT_URL, PUBLIC_BASE_URL, REDIRECT_URI.)
// ========================================================================
"use strict";

window.CLIPSHARE_CONFIG = {
  // The domain the frontend runs on (without https://). Subdomains are checked too,
  // so "clipshare.tech" also covers "www.clipshare.tech".
  domain: "clipshare.tech",

  // Name of the instance on the landing page (e.g. the name of the group's Discord server).
  // Empty = the page talks about Clipshare in general.
  instanceName: "",

  // Backend address in production (without a slash at the end).
  apiUrl: "https://api.clipshare.tech",

  // Video storage host (S3 / Cloudflare R2) that presigned URLs from the backend point to.
  // Only needed for the Discord Activity (rewriting addresses to Discord's proxy).
  storageHost: "4d8579a6ea7d278ac78f47154b0cedfb.r2.cloudflarestorage.com",

  // Local development: the backend runs on the same hostname as the frontend, on this port.
  localApiPort: 5000,

  // Discord application (Developer Portal -> General Information -> Application ID).
  // Only needed for the Discord Activity.
  discordClientId: "1554062256290009128",

  // Discord's game list (ID + name) for linking game tags with a game.
  // The original is https://discord.com/api/v9/applications/detectable (unofficial,
  // undocumented Discord API). Here it goes through our own proxy because of CORS.
  discordGamesUrl: "https://restless-art-1ccc.clipshare.workers.dev/",

  // Default language when the browser doesn't report any supported one ("cs" | "en").
  defaultLanguage: "cs",

  // Multi-POV: how many seconds the clip time has to differ from the aligned time
  // for the editor to offer fixing it.
  multiPovDateFixSec: 2,
};
