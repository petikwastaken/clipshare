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
find dist -name "*.bak" -type f -delete
find dist -name ".DS_Store" -type f -delete

echo "Build hotový! Výstupní složka 'dist' je připravena."
