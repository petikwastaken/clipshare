#!/bin/sh
# Writes the values from .env into the frontend's js/config.js at container start.
set -eu
file=/usr/share/nginx/html/js/config.js

set_value() {  # key, value
  [ -n "$2" ] || return 0
  sed -i "s|^\(  $1: \)\"[^\"]*\"|\1\"$2\"|" "$file"
}

storage=${R2_ENDPOINT#*://}

set_value domain "$DOMAIN"
set_value apiUrl "${API_DOMAIN:+https://$API_DOMAIN}"
set_value storageHost "${storage%%/*}"
set_value discordClientId "$DISCORD_CLIENT_ID"
set_value defaultLanguage "$DEFAULT_LANGUAGE"
