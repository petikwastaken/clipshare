#!/usr/bin/env bash
# Clipshare setup: installs Docker if needed, asks for settings, writes .env, starts everything.
# Safe to run again: an existing .env is kept.
set -euo pipefail
cd "$(dirname "$0")"

die() { echo "Error: $*" >&2; exit 1; }

[ "$(id -u)" -eq 0 ] || die "run this script as root (su - or sudo ./setup.sh)"

if ! command -v docker >/dev/null; then
  read -rp "Docker is not installed. Install it now with the official script (get.docker.com)? [Y/n] " answer
  [[ ${answer:-y} =~ ^[Yy] ]] || die "Docker is required"
  command -v curl >/dev/null || { apt-get update && apt-get install -y curl ca-certificates; }
  curl -fsSL https://get.docker.com | sh
fi
docker compose version >/dev/null 2>&1 || die "the Docker Compose plugin is missing"

# ask VARIABLE "question" [regex] [default]
ask() {
  local value
  while true; do
    read -rp "$2${4:+ [$4]}: " value || die "no input"
    value=$(printf %s "${value:-${4:-}}" | tr -d '[:space:]')
    if [[ $value =~ ${3:-.} && $value != *[\'\$\\]* ]]; then break; fi
    echo "  That does not look right, try again."
  done
  printf -v "$1" %s "$value"
}

random_hex() { od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'; }

if [ -f .env ]; then
  echo ".env already exists, keeping it. (Delete it to answer the questions again.)"
else
  echo
  echo "Answer a few questions. docs/DEPLOYMENT.md explains where to find each value."
  echo
  host='^[A-Za-z0-9.-]+\.[A-Za-z]{2,}$'
  id='^[0-9]{17,20}$'
  ask DOMAIN "Domain for the website (e.g. example.com)" "$host"
  ask API_DOMAIN "Domain for the API" "$host" "api.$DOMAIN"
  ask DISCORD_CLIENT_ID "Discord Client ID" "$id"
  ask DISCORD_CLIENT_SECRET "Discord Client Secret"
  ask ADMIN_UID "Your Discord user ID" "$id"
  ask R2_ENDPOINT "R2 S3 endpoint (https://<account-id>.r2.cloudflarestorage.com)" '^https://[A-Za-z0-9.-]+/?$'
  ask R2_ACCESS_KEY "R2 Access Key ID"
  ask R2_SECRET_KEY "R2 Secret Access Key"
  ask R2_BUCKET "R2 bucket name" '' clipshare
  ask TUNNEL_TOKEN "Cloudflare Tunnel token" '^[A-Za-z0-9_=-]{40,}$'
  ask DEFAULT_LANGUAGE "Default language (en/cs)" '^(en|cs)$' en
  ask EMBED_TIMEZONE "Time zone" '^[A-Za-z_]+(/[A-Za-z0-9_+-]+)*$' "$(timedatectl show -p Timezone --value 2>/dev/null || echo UTC)"

  profiles=db,web
  bot_lines=""
  read -rp "Enable the Discord bot for automatic tagging? [y/N] " answer
  if [[ ${answer:-n} =~ ^[Yy] ]]; then
    ask DISCORD_BOT_TOKEN "Discord bot token"
    ask DISCORD_GUILD_ID "Discord server ID" "$id"
    token=$(random_hex 32)
    hash=$(printf %s "$token" | sha256sum | cut -d' ' -f1)
    profiles=$profiles,bot
    bot_lines="DISCORD_BOT_TOKEN='$DISCORD_BOT_TOKEN'
DISCORD_GUILD_ID=$DISCORD_GUILD_ID
BOT_API_TOKEN=$token
BOT_API_TOKEN_HASH=$hash"
  fi

  (umask 077; cat > .env <<ENV
# Created by setup.sh. Contains secrets, do not share or commit.
# After a change run: docker compose up -d
COMPOSE_PROFILES=$profiles

DOMAIN=$DOMAIN
API_DOMAIN=$API_DOMAIN
DEFAULT_LANGUAGE=$DEFAULT_LANGUAGE
EMBED_TIMEZONE=$EMBED_TIMEZONE

DISCORD_CLIENT_ID=$DISCORD_CLIENT_ID
DISCORD_CLIENT_SECRET='$DISCORD_CLIENT_SECRET'
ADMIN_UID=$ADMIN_UID

R2_ENDPOINT=${R2_ENDPOINT%/}
R2_ACCESS_KEY='$R2_ACCESS_KEY'
R2_SECRET_KEY='$R2_SECRET_KEY'
R2_BUCKET=$R2_BUCKET

TUNNEL_TOKEN=$TUNNEL_TOKEN
POSTGRES_PASSWORD=$(random_hex 24)

$bot_lines
ENV
  )
  echo ".env written."
fi

echo "Building and starting (the first run takes a few minutes)..."
docker compose up -d --build

echo "Waiting for the backend..."
healthy=no
for _ in $(seq 30); do
  if docker compose exec -T backend python -c \
    "import urllib.request; urllib.request.urlopen('http://127.0.0.1:8080/health', timeout=4)" 2>/dev/null; then
    healthy=yes
    break
  fi
  sleep 3
done

domain=$(sed -n 's/^DOMAIN=//p' .env)
api=$(sed -n 's/^API_DOMAIN=//p' .env)
echo
if [ $healthy = yes ]; then
  echo "Clipshare is running."
else
  echo "The backend is not healthy. Check the database and R2 values, then: docker compose logs backend"
fi
cat <<NEXT

Last step, in your Cloudflare Tunnel add two public hostnames:
  ${api:-api.example.com}  ->  HTTP  backend:8080
  ${domain:-example.com}  ->  HTTP  web:80

Then open https://${domain:-example.com} and sign in with Discord.
NEXT
[ $healthy = yes ]
