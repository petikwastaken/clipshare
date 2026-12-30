"""
Generates a new secret key for the bot.

Run it once (and again whenever you want to change the key):
    python3 make_token.py

Prints two values:
  - BOT_API_TOKEN      -> to bot/.env (only on the server with the bot)
  - BOT_API_TOKEN_HASH -> to the backend's .env

This way the backend never knows the key itself, only its hash. If someone stole
the backend's .env, they couldn't pretend to be the bot (you can't get the key back from the hash).
"""

import hashlib
import secrets

token = secrets.token_urlsafe(32)
token_hash = hashlib.sha256(token.encode("utf-8")).hexdigest()

print("Do bot/.env:")
print(f"BOT_API_TOKEN={token}")
print()
print("Do .env backendu:")
print(f"BOT_API_TOKEN_HASH={token_hash}")
