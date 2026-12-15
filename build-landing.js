// Úvodní stránka pro vyhledávače (spouští build.sh po vyplnění dist/js/config.js).
// Z dist/index.html udělá stránku v každém jazyce s texty rovnou v HTML:
//   /       výchozí jazyk (defaultLanguage)
//   /en/    (nebo /cs/) druhý jazyk
// a k nim canonical, hreflang, náhled odkazu, robots.txt a sitemap.xml.
// Texty jsou jen v js/lang/*.js, tady se nic nepřekládá.
"use strict";
const fs = require("fs");
const path = require("path");
const vm = require("vm");

const dist = path.join(__dirname, "dist");
const read = (f) => fs.readFileSync(path.join(dist, f), "utf8");
const ctx = { window: {} };
for (const f of ["config.js", "lang/cs.js", "lang/en.js"]) vm.runInNewContext(read(`js/${f}`), ctx);

const cfg = ctx.window.CLIPSHARE_CONFIG;
const packs = ctx.window.CLIPSHARE_LANGS;
const langs = Object.keys(packs);
const main = packs[cfg.defaultLanguage] ? cfg.defaultLanguage : "cs";
const site = `https://${cfg.domain}`;
const pathOf = (l) => (l === main ? "/" : `/${l}/`);
const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

function text(lang, key) {
  const s = packs[lang].strings[key];
  if (typeof s !== "string") throw new Error(`Chybí text ${key} (${lang})`);
  return esc(s);
}

// Stejně jako setI18nText v i18n.js: ikony zůstanou, nahradí se poslední text
function replaceText(inner, value) {
  if (!inner.includes("<")) return value;
  const parts = inner.split(/(<[^>]*>)/);
  for (let i = parts.length - 1; i >= 0; i--) {
    if (!parts[i].startsWith("<") && parts[i].trim()) {
      parts[i] = (/^\s/.test(parts[i]) ? " " : "") + value + (/\s$/.test(parts[i]) ? " " : "");
      return parts.join("");
    }
  }
  return inner + value;
}

function render(html, lang) {
  html = html.replace(/(<(\w+)\b[^>]*\bdata-i18n="([^"]+)"[^>]*>)([\s\S]*?)(<\/\2>)/g,
    (m, open, tag, key, inner, close) => open + replaceText(inner, text(lang, key)) + close);
  html = html.replace(/<[^>]*\bdata-i18n-attr="([^"]+)"[^>]*>/g, (tag, pairs) => {
    for (const pair of pairs.split(";")) {
      const [attr, key] = pair.split(":").map((s) => s.trim());
      tag = tag.replace(new RegExp(`(\\s${attr}=")[^"]*`), (m, a) => a + text(lang, key));
    }
    return tag;
  });

  const other = langs[(langs.indexOf(lang) + 1) % langs.length];
  const title = text(lang, "land.meta.title");
  const desc = text(lang, "land.meta.desc");
  const url = site + pathOf(lang);
  const head = [
    `<link rel="canonical" href="${url}">`,
    ...langs.map((l) => `<link rel="alternate" hreflang="${l}" href="${site}${pathOf(l)}">`),
    `<link rel="alternate" hreflang="x-default" href="${site}${pathOf(packs.en ? "en" : main)}">`,
    `<meta property="og:title" content="${title}">`,
    `<meta property="og:description" content="${desc}">`,
    `<meta property="og:url" content="${url}">`,
    `<meta property="og:locale" content="${{ cs: "cs_CZ", en: "en_US" }[lang] || lang}">`,
    `<meta property="og:image" content="${site}/landing/og-${lang}.png">`,
    `<meta property="og:image:width" content="1200">`,
    `<meta property="og:image:height" content="630">`,
  ];
  // Kdo si dřív ručně zvolil jiný jazyk, dostane z kořene svoji verzi
  // (robot žádnou volbu nemá; Discord Activity se nepřesměrovává).
  if (lang === main) {
    const paths = Object.fromEntries(langs.filter((l) => l !== main).map((l) => [l, pathOf(l)]));
    head.push(`<script>try{var p=${JSON.stringify(paths)}[localStorage.getItem("clipshare.lang")];if(p&&!/[?&]frame_id=/.test(location.search))location.replace(p+location.search+location.hash)}catch(e){}</script>`);
  }

  const swap = (from, to) => {
    if (!from.test(html)) throw new Error(`V index.html chybí ${from}`);
    html = html.replace(from, () => to);
  };
  swap(/<html lang="[^"]*">/, `<html lang="${lang}" data-page-lang="${lang}">`);
  html = html.replace(/ *<meta property="og:(title|description|locale)"[^>]*>\n/g, "");
  swap(/ *<!-- SEO:.*-->/, head.map((l) => `  ${l}`).join("\n"));
  swap(/<a class="btn lang" id="lang"[^>]*><\/a>/,
    `<a class="btn lang" id="lang" href="${pathOf(other)}" hreflang="${other}" lang="${other}" aria-label="${esc(packs[other].name)}">${other.toUpperCase()}</a>`);
  return html;
}

const source = read("index.html");
for (const lang of langs) {
  const out = path.join(dist, pathOf(lang), "index.html");
  fs.mkdirSync(path.dirname(out), { recursive: true });
  fs.writeFileSync(out, render(source, lang));
}

fs.writeFileSync(path.join(dist, "robots.txt"), `User-agent: *\nAllow: /\n\nSitemap: ${site}/sitemap.xml\n`);

const alternates = langs.map((l) => `    <xhtml:link rel="alternate" hreflang="${l}" href="${site}${pathOf(l)}"/>`).join("\n");
fs.writeFileSync(path.join(dist, "sitemap.xml"), `<?xml version="1.0" encoding="UTF-8"?>
<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9" xmlns:xhtml="http://www.w3.org/1999/xhtml">
${langs.map((l) => `  <url>\n    <loc>${site}${pathOf(l)}</loc>\n${alternates}\n  </url>`).join("\n")}
  <url><loc>${site}/terms</loc></url>
  <url><loc>${site}/privacy</loc></url>
</urlset>
`);
console.log(`Úvodní stránka: ${langs.map((l) => site + pathOf(l)).join(", ")}`);
