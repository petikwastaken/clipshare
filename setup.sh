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

random_hex() { od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'; }

if [ -f .env ]; then
  echo ".env already exists, keeping it. (Delete it to answer the questions again.)"
else
  host='^[A-Za-z0-9.-]+\.[A-Za-z]{2,}$'
  id='^[0-9]{17,20}$'
  yesno='^[YyNn]$'
  steps=(INSTANCE_NAME DOMAIN API_DOMAIN DISCORD_CLIENT_ID DISCORD_CLIENT_SECRET ADMIN_UID
    S3_ENDPOINT S3_ACCESS_KEY S3_SECRET_KEY S3_BUCKET S3_REGION TUNNEL_TOKEN
    DEFAULT_LANGUAGE EMBED_TIMEZONE BOT DISCORD_BOT_TOKEN DISCORD_GUILD_ID)
  for name in "${steps[@]}"; do printf -v "$name" %s ""; done

  # question VARIABLE: sets prompt, pattern and fallback
  question() {
    pattern=. fallback=""
    case $1 in
      INSTANCE_NAME) prompt="Name of your group, shown on the website and in the Windows app (e.g. your Discord server name)" pattern='^.{1,40}$' ;;
      DOMAIN) prompt="Domain for the website (e.g. example.com)" pattern=$host ;;
      API_DOMAIN) prompt="Domain for the API" pattern=$host fallback="api.$DOMAIN" ;;
      DISCORD_CLIENT_ID) prompt="Discord Application Client ID (Developer Portal -> OAuth2)" pattern=$id ;;
      DISCORD_CLIENT_SECRET) prompt="Discord Client Secret (Developer Portal -> OAuth2 -> Reset Secret)" ;;
      ADMIN_UID) prompt="Your Discord user ID" pattern=$id ;;
      S3_ENDPOINT) prompt="Storage S3 endpoint, without the bucket name (e.g. https://s3.eu-central-003.backblazeb2.com)" pattern='^https://[A-Za-z0-9.-]+/?$' ;;
      S3_ACCESS_KEY) prompt="Storage access key ID (Backblaze: keyID)" ;;
      S3_SECRET_KEY) prompt="Storage secret key (Backblaze: applicationKey)" ;;
      S3_BUCKET) prompt="Storage bucket name" fallback=clipshare ;;
      S3_REGION) prompt="Storage region (R2: auto)" pattern='^[a-z0-9-]+$' fallback=auto
        # Backblaze has the region in the endpoint: s3.<region>.backblazeb2.com
        if [[ $S3_ENDPOINT =~ ^https://s3\.([a-z0-9-]+)\.backblazeb2\.com ]]; then fallback=${BASH_REMATCH[1]}; fi ;;
      TUNNEL_TOKEN) prompt="Cloudflare Tunnel token" pattern='^[A-Za-z0-9_=-]{40,}$' ;;
      DEFAULT_LANGUAGE) prompt="Default language (en/cs)" pattern='^(en|cs)$' fallback=en ;;
      EMBED_TIMEZONE) prompt="Time zone" pattern='^[A-Za-z_]+(/[A-Za-z0-9_+-]+)*$'
        fallback=$(timedatectl show -p Timezone --value 2>/dev/null || echo UTC) ;;
      BOT) prompt="Enable the Discord bot for automatic tagging? (y/n)" pattern=$yesno fallback=n ;;
      DISCORD_BOT_TOKEN) prompt="Discord bot token (Developer Portal -> Bot -> Reset Token)" pattern='^[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$' ;;
      DISCORD_GUILD_ID) prompt="Discord server ID" pattern=$id ;;
    esac
  }

  # the bot questions apply only when the bot is enabled
  applies() { [[ $1 != DISCORD_BOT_TOKEN && $1 != DISCORD_GUILD_ID || $BOT == [Yy] ]]; }

  # shown VARIABLE: its value, with secrets shortened
  shown() {
    local value=${!1}
    case $1 in
      *SECRET*|*TOKEN*|*_KEY) [ -z "$value" ] || value="${value:0:4}... (${#value} characters)" ;;
    esac
    printf %s "$value"
  }

  # ask VARIABLE: returns 1 if the user wants to go back
  ask() {
    local value hint
    question "$1"
    if [ -n "${!1}" ]; then
      fallback=${!1} hint=$(shown "$1")
    else
      hint=$fallback
    fi
    while true; do
      read -rp "$prompt${hint:+ [$hint]}: " value || die "no input"
      # only the name can have spaces inside; read already cut them at both ends
      [ "$1" = INSTANCE_NAME ] || value=$(printf %s "$value" | tr -d '[:space:]')
      [ "$value" != "<" ] || return 1
      value=${value:-$fallback}
      if [[ $value =~ $pattern && $value != *[\'\"\$\\]* ]]; then break; fi
      echo "  That does not look right, try again."
    done
    printf -v "$1" %s "$value"
  }

  echo
  echo "Answer a few questions. docs/DEPLOYMENT.md explains where to find each value."
  echo "A value in [brackets] is a suggestion: press Enter to accept it. Type < to go back one question."
  echo

  i=0
  while [ $i -lt ${#steps[@]} ]; do
    if ! applies "${steps[i]}"; then i=$((i + 1)); continue; fi
    if ask "${steps[i]}"; then
      i=$((i + 1))
    else
      while [ $i -gt 0 ]; do
        i=$((i - 1))
        if applies "${steps[i]}"; then break; fi
      done
    fi
  done

  while true; do
    echo
    echo "These settings will be written to .env:"
    for i in "${!steps[@]}"; do
      applies "${steps[i]}" || continue
      printf '  %2d) %-22s %s\n' $((i + 1)) "${steps[i]}" "$(shown "${steps[i]}")"
    done
    echo "Passwords and keys between the services are generated for you."
    echo
    read -rp "Write .env? y = yes, number = change that value, q = quit: " answer || die "no input"
    case $answer in
      [Yy]) break ;;
      [Qq]) echo "Nothing written."; exit 0 ;;
      *)
        [[ $answer =~ ^[1-9][0-9]?$ ]] && [ "$answer" -le ${#steps[@]} ] || continue
        applies "${steps[answer - 1]}" || continue
        ask "${steps[answer - 1]}" || continue
        # enabling the bot makes two more values necessary
        for name in "${steps[@]}"; do
          if applies "$name" && [ -z "${!name}" ]; then
            until ask "$name"; do echo "  This value is needed."; done
          fi
        done ;;
    esac
  done

  profiles=db
  bot_lines=""
  if [[ $BOT == [Yy] ]]; then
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

INSTANCE_NAME='$INSTANCE_NAME'
DOMAIN=$DOMAIN
API_DOMAIN=$API_DOMAIN
DEFAULT_LANGUAGE=$DEFAULT_LANGUAGE
EMBED_TIMEZONE=$EMBED_TIMEZONE

DISCORD_CLIENT_ID=$DISCORD_CLIENT_ID
DISCORD_CLIENT_SECRET='$DISCORD_CLIENT_SECRET'
ADMIN_UID=$ADMIN_UID

S3_ENDPOINT=${S3_ENDPOINT%/}
S3_ACCESS_KEY='$S3_ACCESS_KEY'
S3_SECRET_KEY='$S3_SECRET_KEY'
S3_BUCKET=$S3_BUCKET
S3_REGION=$S3_REGION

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

value() { sed -n "s/^$1=//p" .env; }
domain=$(value DOMAIN)
api=$(value API_DOMAIN)
name=$(value INSTANCE_NAME | tr -d "'")
echo
if [ $healthy = yes ]; then
  echo "The backend is running."
else
  echo "The backend is not healthy. Check the database and storage values, then: docker compose logs backend"
fi
cat <<NEXT

1. In your Cloudflare Tunnel add this public hostname:
     ${api:-api.example.com}  ->  HTTP  backend:8080

2. Put the website on Cloudflare (docs/DEPLOYMENT.md, step 6).
   Paste these as its environment variables, none of them is secret:

INSTANCE_NAME=${name:-My group}
DOMAIN=${domain:-example.com}
API_DOMAIN=${api:-api.example.com}
S3_ENDPOINT=$(value S3_ENDPOINT)
DISCORD_CLIENT_ID=$(value DISCORD_CLIENT_ID)
DEFAULT_LANGUAGE=$(value DEFAULT_LANGUAGE)

NEXT
[ $healthy = yes ]
