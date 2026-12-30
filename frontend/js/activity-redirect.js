// Opened as a Discord Activity? Discord loads the root ("/") and adds
// ?frame_id=...&instance_id=...&platform=... to the address. In that case we open the
// Activity page instead of the landing page (and pass the parameters on, the SDK needs them).
//
// Careful: the redirect changes document.referrer from Discord (https://discord.com)
// to our page. The Embedded App SDK uses the referrer to decide who it sends
// the handshake to. With the wrong origin the message would be thrown away and Discord
// would never answer. So we pass the original origin in the cs_ref parameter
// and activity-referrer.js puts it back on activity.html.
(function () {
  var p = new URLSearchParams(location.search);
  if (!p.has("frame_id") || !p.has("instance_id")) return;
  try {
    if (document.referrer) p.set("cs_ref", new URL(document.referrer).origin);
  } catch (e) { /* no referrer -> the SDK uses "*" */ }
  location.replace("/activity.html?" + p.toString());
})();
