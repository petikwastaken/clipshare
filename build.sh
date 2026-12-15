#!/bin/bash
#TOHLE JE PRO CLOUFLARE PAGES PRO BUILD FRONTENDU
set -e

echo "Stavím produkční frontend pro Cloudflare..."

# Vytvoříme čistou výstupní složku 'dist'
rm -rf dist
mkdir -p dist

# Zkopírujeme obsah frontend složky
cp -r frontend/* dist/

# Odstraníme nežádoucí soubory (markdowny, zálohy, skryté soubory), které na Cloudflare nepatří
find dist -name "*.md" -type f -delete
find dist -name "dev-server.py" -type f -delete
find dist -name "*.bak" -type f -delete
find dist -name ".DS_Store" -type f -delete

# Vlastní instance: nastav v Cloudflare proměnné prostředí a config.js ve forku
# neupravuj (jinak by se při "Sync fork" hádal s aktualizacemi).
# Bez proměnných zůstane config.js tak, jak je v repu.
set_value() {  # klíč v config.js, hodnota
  [ -n "$2" ] || return 0
  # Hodnota jako řetězec v JS (\ a ") a pak pro náhradu v sed (\ & |)
  local v=${2//\\/\\\\}
  v=${v//\"/\\\"}
  v=$(printf '%s' "$v" | sed 's/[\\&|]/\\&/g')
  sed -i "s|^\(  $1: \)\"[^\"]*\"|\1\"$v\"|" dist/js/config.js
}
storage="${S3_ENDPOINT:-}"
storage="${storage#*://}"
set_value domain "${DOMAIN:-}"
set_value apiUrl "${API_DOMAIN:+https://$API_DOMAIN}"
set_value storageHost "${storage%%/*}"
set_value discordClientId "${DISCORD_CLIENT_ID:-}"
set_value defaultLanguage "${DEFAULT_LANGUAGE:-}"
set_value instanceName "${INSTANCE_NAME:-}"

# Úvodní stránka v obou jazycích, náhled odkazu, robots.txt a sitemap.xml
node build-landing.js

echo "Build hotový! Výstupní složka 'dist' je připravena."
