#!/bin/bash
#THIS IS FOR CLOUDFLARE PAGES TO BUILD THE FRONTEND
set -e

echo "Stavím produkční frontend pro Cloudflare..."

# Create a clean output folder 'dist'
rm -rf dist
mkdir -p dist

# Copy the contents of the frontend folder
cp -r frontend/* dist/

# Remove files we don't want (markdowns, backups, hidden files) that don't belong on Cloudflare
find dist -name "*.md" -type f -delete
find dist -name "dev-server.py" -type f -delete
find dist -name "*.bak" -type f -delete
find dist -name ".DS_Store" -type f -delete

# Your own instance: set the environment variables in Cloudflare and don't edit config.js
# in your fork (otherwise it would conflict with updates on "Sync fork").
# Without the variables config.js stays the way it is in the repo.
set_value() {  # key in config.js, value
  [ -n "$2" ] || return 0
  # Value as a JS string (\ and ") and then for the replacement in sed (\ & |)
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

# Landing page in both languages, link preview, robots.txt and sitemap.xml
node build-landing.js

echo "Build hotový! Výstupní složka 'dist' je připravena."
