// Has to load BEFORE the Embedded App SDK.
// The SDK sends the handshake to the parent window (Discord) with the target origin
// taken from document.referrer. After our redirect index.html -> activity.html
// the referrer is our own page (...discordsays.com), so the browser would throw
// the message away. We put back Discord's original origin from the cs_ref parameter
// (only from the allowed list), otherwise an empty referrer -> the SDK sends to "*".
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
  if (fixed === null) return; // the referrer is fine (page opened directly by Discord)
  try {
    Object.defineProperty(document, "referrer", { configurable: true, get: function () { return fixed; } });
  } catch (e) { /* doesn't matter, the SDK uses the original referrer */ }
})();
