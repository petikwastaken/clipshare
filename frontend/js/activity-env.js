// Clipshare SPA – activity-env.js (načítá se jako první)
// Clipshare uvnitř Discord Activity běží v iframe na <client_id>.discordsays.com.
// CSP Discordu tam blokuje požadavky na cizí domény – všechno musí jít přes
// proxy Discordu podle „URL Mappings“ v Developer Portalu. Tady proto absolutní
// adresy na naše domény přepíšeme na mapované prefixy (fetch, XHR, src/poster).
//
// Mapování v Developer Portalu (Activities → URL Mappings) musí odpovídat:
//   /backend → api.clipshare.tech
//   /r2      → 4d8579a6ea7d278ac78f47154b0cedfb.r2.cloudflarestorage.com
//   /        → clipshare.tech            (kořen vždy poslední)
"use strict";

window.CLIPSHARE_ACTIVITY = location.hostname.endsWith(".discordsays.com");

(function () {
  if (!window.CLIPSHARE_ACTIVITY) return;

  const MAPPINGS = [
    { prefix: "/backend", host: "api.clipshare.tech" },
    { prefix: "/r2", host: "4d8579a6ea7d278ac78f47154b0cedfb.r2.cloudflarestorage.com" },
    { prefix: "", host: "clipshare.tech" },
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

  // XMLHttpRequest (nahrávání částí do R2)
  const nativeOpen = XMLHttpRequest.prototype.open;
  XMLHttpRequest.prototype.open = function (method, url, ...rest) {
    return nativeOpen.call(this, method, rewrite(String(url)), ...rest);
  };

  // video/img: vlastnosti src a poster…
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
  // …i atributy (el() používá setAttribute)
  const nativeSetAttribute = Element.prototype.setAttribute;
  Element.prototype.setAttribute = function (name, value) {
    if ((name === "src" || name === "poster") && typeof value === "string") value = rewrite(value);
    return nativeSetAttribute.call(this, name, value);
  };
})();
