"""
Vygeneruje nový tajný klíč pro bota.

Spusť jednou (a znovu, kdykoliv chceš klíč vyměnit):
    python3 make_token.py

Vypíše dvě hodnoty:
  - BOT_API_TOKEN      → do bot/.env (jen na serveru s botem)
  - BOT_API_TOKEN_HASH → do .env backendu

Backend tak nikdy nezná samotný klíč, jen jeho otisk. Kdyby někdo ukradl
.env backendu, bota tím nenapodobí (z otisku se klíč zpětně spočítat nedá).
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
