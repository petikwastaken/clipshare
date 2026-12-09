// Clipshare SPA – activity-env.js (načítá se jako první)
// Clipshare uvnitř Discord Activity běží v iframe na <client_id>.discordsays.com.
// CSP Discordu tam blokuje požadavky na cizí domény – všechno musí jít přes
// proxy Discordu podle „URL Mappings“ v Developer Portalu. Tady proto absolutní
// adresy na naše domény přepíšeme na mapované prefixy (fetch, XHR, src/poster).
//
// Mapování v Developer Portalu (Activities → URL Mappings) musí odpovídat
// hodnotám v js/config.js:
//   /backend → host z config.apiUrl          (např. api.clipshare.tech)
//   /s3      → config.storageHost            (host úložiště, např. R2)
//   /games   → host z config.discordGamesUrl (proxy seznamu her pro tagy)
//   /        → config.domain                 (kořen vždy poslední)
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
