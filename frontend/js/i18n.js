// Clipshare – i18n.js (po config.js a js/lang/*.js)
// Překlady: texty jsou v js/lang/cs.js a js/lang/en.js, tady je jen mechanika.
//
//   tx("upload.title")                      → text podle klíče
//   tx("clips.count", { n: 3 })             → množné číslo (klíč má tvary one/few/many/other)
//   tx("player.trimmedOf", { len: "1:20" }) → {len} v textu se nahradí
//
// V HTML:
//   <span data-i18n="nav.latest">…</span>                 → nahradí text prvku
//   <input data-i18n-attr="placeholder:search.ph;title:x"> → nahradí atributy
// Má-li prvek uvnitř ikonu (<svg>) nebo jiné prvky, nahradí se jen jeho poslední
// textový uzel, takže ikony zůstanou.
//
// Jazyk: <html data-page-lang> (úvodní stránka z buildu má jazyk daný adresou) →
// localStorage "clipshare.lang" → jazyk prohlížeče → config.defaultLanguage.
// Přepnutí jazyka (setLang) stránku znovu načte.
"use strict";

const I18N = (() => {
  const packs = window.CLIPSHARE_LANGS || {};
  const fallback = packs[window.CLIPSHARE_CONFIG?.defaultLanguage] ? window.CLIPSHARE_CONFIG.defaultLanguage : "cs";
  const KEY = "clipshare.lang";

  function pick() {
    try {
      const saved = localStorage.getItem(KEY);
      if (saved && packs[saved]) return saved;
    } catch { /* localStorage nedostupné */ }
    for (const l of navigator.languages || [navigator.language || ""]) {
      const base = String(l).toLowerCase().split("-")[0];
      if (packs[base]) return base;
    }
    return fallback;
  }

  const pageLang = document.documentElement.dataset.pageLang;
  const lang = packs[pageLang] ? pageLang : pick();
  const strings = packs[lang]?.strings || {};
  const fbStrings = packs[fallback]?.strings || {};
  const plural = new Intl.PluralRules(lang);
  return { lang, locale: packs[lang]?.locale || lang, strings, fbStrings, plural, packs, KEY, pick };
})();

const LANG = I18N.lang;
const LOCALE = I18N.locale;
document.documentElement.lang = LANG;

function tx(key, vars) {
  let s = I18N.strings[key] ?? I18N.fbStrings[key];
  if (s == null) {
    console.warn(`[i18n] chybí překlad: ${key}`);
    return key;
  }
  if (typeof s === "object") {
    const n = vars?.n ?? 0;
    const form = I18N.plural.select(n);
    s = s[form] ?? s.other ?? s.many ?? s.one ?? "";
  }
  if (vars) s = s.replace(/\{(\w+)\}/g, (m, k) => (vars[k] != null ? String(vars[k]) : m));
  return s;
}

function saveLang(lang) {
  try { localStorage.setItem(I18N.KEY, lang); } catch { /* nevadí, platí jen do znovunačtení */ }
}

// Jazyk, který by si návštěvník vybral sám, i když má stránka jazyk daný adresou
function preferredLang() { return I18N.pick(); }

function setLang(lang) {
  if (!I18N.packs[lang] || lang === LANG) return;
  saveLang(lang);
  location.reload();
}

// Seznam jazyků pro přepínač: [{ code, name }]
function availableLangs() {
  return Object.entries(I18N.packs).map(([code, p]) => ({ code, name: p.name || code }));
}

// Text prvku bez rozbití ikon: přepíše poslední neprázdný textový uzel.
function setI18nText(node, text) {
  if (!node.children.length) { node.textContent = text; return; }
  const texts = [...node.childNodes].filter((n) => n.nodeType === 3 && n.nodeValue.trim());
  const last = texts[texts.length - 1];
  if (!last) { node.append(text); return; }
  const lead = last.nodeValue.match(/^\s*/)[0] ? " " : "";
  const trail = last.nodeValue.match(/\s*$/)[0] ? " " : "";
  last.nodeValue = lead + text + trail;
}

function applyI18n(root = document) {
  root.querySelectorAll("[data-i18n]").forEach((n) => setI18nText(n, tx(n.dataset.i18n)));
  root.querySelectorAll("[data-i18n-attr]").forEach((n) => {
    for (const pair of n.dataset.i18nAttr.split(";")) {
      const [attr, key] = pair.split(":").map((s) => s.trim());
      if (attr && key) n.setAttribute(attr, tx(key));
    }
  });
}

applyI18n();
