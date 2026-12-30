// Clipshare SPA: activity-env.js (loads first)
// Inside a Discord Activity Clipshare runs in an iframe on <client_id>.discordsays.com.
// Discord's CSP blocks requests to other domains there, everything has to go through
// Discord's proxy based on "URL Mappings" in the Developer Portal. So here we rewrite
// absolute addresses of our domains to the mapped prefixes (fetch, XHR, src/poster).
//
// The mapping in the Developer Portal (Activities -> URL Mappings) has to match
// the values in js/config.js:
//   /backend -> host from config.apiUrl          (e.g. api.clipshare.tech)
//   /s3      -> config.storageHost               (storage host, e.g. R2)
//   /games   -> host from config.discordGamesUrl (proxy of the game list for tags)
//   /        -> config.domain                    (root always last)
"use strict";

window.CLIPSHARE_ACTIVITY = location.hostname.endsWith(".discordsays.com");

(function () {
  if (!window.CLIPSHARE_ACTIVITY) return;

  const cfg = window.CLIPSHARE_CONFIG;
  const MAPPINGS = [
    { prefix: "/backend", host: new URL(cfg.apiUrl).host },
    { prefix: "/s3", host: cfg.storageHost },
    { prefix: "/games", host: new URL(cfg.discordGamesUrl).host },
    { prefix: "", host: cfg.domain },
  ];

  function rewrite(url) {
    if (typeof url !== "string" || !/^https?:\/\//i.test(url)) return url;
    try {
      const u = new URL(url);
      const m = MAPPINGS.find((x) => x.host === u.host);
      return m ? `${m.prefix}${u.pathname}${u.search}${u.hash}` : url;
    } catch {
      return url;
    }
  }
  window.activityUrl = rewrite;

  // fetch
  const nativeFetch = window.fetch.bind(window);
  window.fetch = (input, init) => {
    if (typeof input === "string" || input instanceof URL) input = rewrite(String(input));
    else if (input instanceof Request && rewrite(input.url) !== input.url) input = new Request(rewrite(input.url), input);
    return nativeFetch(input, init);
  };

  // XMLHttpRequest (uploading parts to R2)
  const nativeOpen = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    return nativeOpen.call(this, method, rewrite(String(url)), ...rest);
  };

  // video/img: the src and poster properties...
  for (const [proto, prop] of [
    [HTMLMediaElement.prototype, "src"],
    [HTMLImageElement.prototype, "src"],
    [HTMLVideoElement.prototype, "poster"],
    [HTMLSourceElement.prototype, "src"],
  ]) {
    const d = Object.getOwnPropertyDescriptor(proto, prop);
    if (!d?.set) continue;
    Object.defineProperty(proto, prop, { ...d, set(v) { d.set.call(this, rewrite(String(v))); } });
  }
  // ...and the attributes (el() uses setAttribute)
  const nativeSetAttribute = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (name, value) {
    if ((name === "src" || name === "poster") && typeof value === "string") value = rewrite(value);
    return nativeSetAttribute.call(this, name, value);
  };
})();
