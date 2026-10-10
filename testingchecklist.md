## Auth
[ ] GET /api/me bez cookie → 401
[ ] GET /api/me s vygenerovaným nesmyslem → 401
[ ] GET /api/me s prošlou session → 401
[ ] /login → přihlásí, /api/me → 200
[ ] POST /logout → 200 a /api/me zase 401
[ ] odhlášení smaže řádek z sessions (ověřit v Beekeeper)
[ ] nepovolený Discord účet → 403, NEdostane session