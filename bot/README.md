# Clipshare bot – návrh

Discord bot, který backendu hlásí, kdo sedí v kterém hlasovém kanálu, jestli má vypnutý mikrofon nebo je ohlušený a jaké hry hraje. Posílá i seznam členů serveru. Data slouží k auto-taggingu klipů. Navíc má příkaz `/clipshare`.

Stav: bot je hotový. Dokud backend nemá endpointy `/bot/reportactivity` a `/bot/members`, bot zaloguje varování `Backend odmítl … (404)`. Příkaz `/clipshare` funguje i bez nich.

Bot je na backendu nezávislý. Má vlastní `bot/.env`, může běžet na jiném serveru a backend volá přes internet (`https://api.clipshare.tech`). Sám nemá žádné endpointy ani doménu, jen se připojuje ven: k Discordu a k backendu.

## Soubory

| Soubor | Co dělá |
|---|---|
| `bot.py` | Připojení k Discordu, reakce na události, příkaz `/clipshare` |
| `clipshare.png` | Emoji, které si bot při startu sám nahraje do své aplikace (když ho tam nemá) |
| `reporter.py` | Sestavení JSONu (voice, členové) a odesílání na backend s limitem 15 s |
| `config.py` | Načtení `bot/.env` |
| `make_token.py` | Vygeneruje tajný klíč bota a jeho otisk pro backend |
| `.env.example` | Vzor pro `bot/.env` |

## Kdy se reportuje

Každý report obsahuje **kompletní stav celého serveru**: všechny lidi ve všech hlasových kanálech. Bot ho čte až těsně před odesláním. Spouští ho tyto změny:

| Změna | Reportuje se |
|---|---|
| Někdo se připojí, odpojí nebo přejde do jiného kanálu | ano |
| Vypne/zapne mikrofon nebo ohlušení (sám nebo moderátor) | ano |
| Zapne nebo vypne hru, nebo přepne na jinou, a je ve VC | ano |
| Kamera, stream, Spotify, status online/idle | ne |
| Hraje, ale není ve VC | ne |
| Ostatní boti | ne (v reportu nejsou) |
| Jiný server než `DISCORD_GUILD_ID` | ne (z cizího serveru bot rovnou odejde) |
| Start nebo znovupřipojení bota | ano |
| Každých 5 minut (pravidelná synchronizace) | ano |

**Limit 15 s pro celý server** (zvlášť pro reporty a zvlášť pro seznam členů). Uběhlo od posledního reportu 15 s? Pak se pošle hned. Jinak se report naplánuje na chvíli, kdy 15 s uplyne. Další změny mezitím nic nového neplánují, naplánovaný report si stav přečte až při odeslání. Žádná změna se neztratí, rychlé změny se spojí do jednoho reportu. Ani spam (100× deafen za sekundu) nic nezahltí: čeká vždy nejvýš jeden report.

### Může dojít k rozjetí stavu?

| Situace | Co se stane | Kdy se to spraví |
|---|---|---|
| Backend neběží nebo neodpovídá (např. Cloudflare 530: neběží tunel nebo backend) | bot zaloguje krátké varování a zkusí to znovu za 15 s, 30 s, 60 s… | jakmile backend zase odpoví, nejpozději za 5 minut |
| Bot neběží | žádné reporty | hned po startu bota. Backend report starší než ~10 minut nepovažuje za platný |
| Kanál smazán | v dalším reportu už není | dalším reportem |

## JSON: `POST /bot/reportactivity`

```json
{
  "users": [
    { "discord_uid": "345678901234567890", "channel_id": "234567890123456789",
      "muted": true, "deafened": false,
      "games": [ { "id": "1158877933042143272", "name": "Counter-Strike 2" },
                 { "id": null, "name": "Wallpaper Engine" } ] },
    { "discord_uid": "567890123456789012", "channel_id": "987654321098765432",
      "muted": false, "deafened": false, "games": [] }
  ]
}
```

- Jeden záznam = jeden člověk ve voicu (i v AFK kanálu). Prázdné `users` = nikdo není ve voicu. Boti se neposílají.
- Čas reportu doplní backend (databáze) při uložení, bot ho neposílá.
- `muted` = vypnutý mikrofon (sám nebo moderátorem). Ohlušený člověk (`deafened`) má vždy i `muted: true`.
- `games` je seznam, protože Discord umí ukázat víc aktivit naráz. `id` (ID aplikace na Discordu) mají **jen hry, které Discord zná**. Hry rozpoznané jen podle procesu mají `null`, proto se posílá i `name`.
- ID jsou řetězce, stejně jako ve zbytku API.

## JSON: `POST /bot/members`

Bot ho pošle při startu a při každé změně členů (příchod, odchod, změna jména nebo profilovky), nejvýš jednou za 15 s. Vždy celý seznam, backend podle něj přepíše tabulku `discord_members`.

```json
{
  "members": [
    { "discord_uid": "345678901234567890", "username": "petik", "nickname": "Petík",
      "avatar_url": "https://cdn.discordapp.com/avatars/345678901234567890/abc123.png?size=128" }
  ]
}
```

- `nickname` = jméno na serveru (přezdívka → globální jméno → username).
- `avatar_url` je vždy adresa na `cdn.discordapp.com` (backend jinou nepřijme).

## `GET /bot/stats`

Bot se ptá při příkazu `/clipshare` (odpověď do 2 s, jinak se zpráva pošle bez statistik):

```json
{ "clips": 248 }
```

## Autentizace bota

### Princip

Je to stejné jako přihlášení uživatele, jen bez Discord loginu:

- **Uživatel:** po přihlášení přes Discord dostane prohlížeč náhodný řetězec (cookie `relace`). Backend si v tabulce `sessions` uloží jen jeho SHA-256 otisk. U každého požadavku spočítá otisk z cookie a podívá se, jestli ho zná.
- **Bot:** náhodný řetězec (`BOT_API_TOKEN`) mu vygeneruješ ručně a dáš do `bot/.env`. Backend má v `.env` jen jeho otisk (`BOT_API_TOKEN_HASH`). Bot posílá klíč v hlavičce `Authorization: Bearer <klíč>`. Backend spočítá otisk a porovná ho.

Kdo klíč nezná, nemá šanci: má 256 bitů a hádat ho je beznadějné. Přes internet putuje jen v HTTPS, takže ho cestou nikdo nepřečte. HTTPS hlídá bot sám: s adresou `http://` nenastartuje (kromě `BOT_DEV_MODE=1`), ověřuje certifikát a nenechá se přesměrovat jinam. A kdyby někdo ukradl `.env` backendu, má jen otisk, ze kterého se klíč spočítat nedá.

### Proč ne „bot jako normální uživatel“ (cookie `relace`)

Šlo by ručně vložit do `sessions` řádek pro bota a ten by posílal cookie `relace`. Funguje to, ale relace vyprší po 72 h bez použití (`SESSION_DELKA_HODIN`). Když nikdo tři dny nesedí ve voicu, bot nic nepošle, relace vyprší, backend ji smaže a bot se tiše odřízne. Navíc by bot mohl volat všechna uživatelská API (nahrávat, mazat…) a v DB by byl falešný uživatel. Samostatný klíč je jednodušší a nevyprší.

### Postup

1. `python3 make_token.py`. Vypíše `BOT_API_TOKEN=…` do `bot/.env` a `BOT_API_TOKEN_HASH=…` do `.env` backendu.
2. Výměna klíče (třeba když unikne): znovu `make_token.py`, přepsat obě hodnoty, restartovat bota i backend.

### Co je potřeba v backendu (upravuje autor)

Backend **nepotřebuje žádné Discord hodnoty bota** (token bota, ID serveru). Stačí mu jedna nová proměnná `BOT_API_TOKEN_HASH`. Jeho `DISCORD_CLIENT_ID`/`SECRET` zůstávají jen pro přihlášení na webu.

- `config.py`: `BOT_API_TOKEN_HASH = os.environ.get("BOT_API_TOKEN_HASH", "")`
- `auth_helpers.py`: dekorátor `bot_required` (otisk z hlavičky `Authorization: Bearer …` porovná přes `hmac.compare_digest`)
- `bot.py`: `POST /bot/reportactivity`, `POST /bot/members` a `GET /bot/stats`, zaregistrovaný v `backend.py`
- `autotag.py`: `POST /api/autotag` (pro frontend, ne pro bota)

Všechny endpointy (i propojení tagů a auto-tagging) jsou popsané v `API.md`, kapitoly 10.7–10.9 a 20.

**Jeden backend = jeden Discord server.** Každé nasazení má vlastní Discord aplikaci, vlastního bota a vlastní klíč. Platný klíč tedy sám dokazuje, že report je od bota tohohle nasazení. Ten hlásí jen server z `DISCORD_GUILD_ID` (z cizích odchází), takže backend žádné ID serveru znát ani kontrolovat nemusí.

**Cloudflare:** pokud máš zapnutý Bot Fight Mode nebo WAF, může požadavky od bota blokovat (nejsou z prohlížeče). Bot posílá `User-Agent: ClipshareBot/1.0`. Když uvidíš v logu bota `403` s HTML stránkou od Cloudflare, přidej v Cloudflare → Security → WAF výjimku pro cestu `/bot/`.

## Databáze

SQL je v `deploy/migrations/2026-11-24_bot_autotag.sql` (pro existující DB) a v `deploy/initdb/schema.sql` (nová DB). Tři tabulky:

| Tabulka | Co v ní je |
|---|---|
| `activity_reports` | jeden řádek = jeden report (`reported_at` + `data` jako jsonb). Reporty starší než 5 dní maže databáze sama (trigger po každém vložení). |
| `discord_members` | kopie seznamu členů serveru (ID, username, nickname, profilovka). Pro výběr člověka v GUI a jméno nového tagu. |
| `tag_links` | propojení tagu s věcí z Discordu: `kind` (`user`, `game`, `game_name`) + `external_id`. Jedna věc patří nejvýš jednomu tagu (`UNIQUE (kind, external_id)`). |

Proč jedna tabulka s jsonb a ne řádek na člověka: report, kdy nikdo není ve voicu, je taky stav. S řádkem na člověka by po něm nic nezůstalo a předchozí stav by „platil dál“. Proč `channel_id` není sloupec: jeden report obsahuje lidi z více kanálů.

**Velikost:** report přijde při změně (nejvýš jednou za 15 s) a jinak každých 5 minut. I v nejhorším případě (report každých 15 s celý den) je to necelých 6 000 řádků za den, za 5 dní jednotky MB.

### Auto-tagging klipu

Tlačítko **„Otagovat automaticky“** v liště výběru tagů (okno nahrávání i úprava klipu po kliknutí na „Upravit tagy“, `frontend/js/autotag.js`) volá `POST /api/autotag` (`backend/autotag.py`):

```json
{ "discord_uid": "<autor klipu>", "start": "2026-11-27T18:24:00Z", "end": "2026-11-27T18:25:00Z" }
→ { "tags": [ { "id": 7, "label": "VALORANT", "category": "games", ... }, ... ] }
```

- Okno nahrávání: autor = kdo nahrává, `end` = datum změny souboru, `start` = `end − délka videa`.
- Úprava klipu (kdokoliv): autor = majitel klipu, `end` = `clipped_at`, `start` = `end − délka`. Ořez se ignoruje.
- Vrácené tagy se jen předvyplní, uloží se s klipem. Chybějící tagy endpoint vytvoří a propojí hned.

Výpočet (podle času, ne podle počtu reportů):

1. Reporty v rozsahu + poslední report před ním (nejvýš 6 minut starý; bot posílá stav aspoň každých 5 minut).
2. Každý report platí do dalšího → úseky. Úseky, kdy autor nebyl ve voicu, se přeskočí.
3. Hra = ta, kterou autor hrál nejdéle (bez `AUTOTAG_IGNORED_GAMES`); při shodě ta hraná později.
4. Lidé = kdo byl ve stejném kanálu jako autor ve stejném úseku (při přechodu do jiného kanálu z obou).
5. Hrál hru G → lidé, kteří G hráli. Nehrál nic → lidé, kteří aspoň chvíli měli zapnutý mikrofon. Autor vždy.
6. Tag: propojený → stejný název ve stejné kategorii a nepatří nikomu jinému (propojí se) → nový. Jinak se tiše přeskočí.

Nic nenalezeno (bot neběžel, starší než 5 dní, autor nebyl ve voicu) → prázdný seznam, tlačítko na pár sekund ukáže „Přidáno 0 tagů“ (výsledek je vždy přímo v textu tlačítka, chyby pod lištou).

## Nastavení v Discordu

Bot může být součástí stejné aplikace jako Activity a web (stejné Client ID).

1. Developer Portal → aplikace → **Bot** → Reset Token → `bot/.env` jako `DISCORD_BOT_TOKEN`.
2. Tamtéž → **Privileged Gateway Intents** → zapni **Server Members Intent** a **Presence Intent**. Bez nich se bot nepřipojí. Do 100 serverů to nevyžaduje ověření od Discordu.
3. **OAuth2 → URL Generator**: scopes `bot` + `applications.commands`, oprávnění `View Channels`. Otevři vygenerovanou URL a přidej bota na server.
4. ID serveru (Discord → Nastavení → Pokročilé → Vývojářský režim → pravým na server → Kopírovat ID) → `bot/.env` jako `DISCORD_GUILD_ID`.

## Spuštění

```
cd bot
# bot/.env vyplň (DISCORD_BOT_TOKEN, DISCORD_GUILD_ID)
python3 -m venv .venv && source .venv/bin/activate
pip install -r requirements.txt
python bot.py
```

Varování „PyNaCl / davey is not installed, voice will NOT be supported“ nevadí. Týká se přehrávání zvuku, které bot nedělá.

## Logování

Bot píše řádky do konzole (stderr) přes standardní modul `logging`, například:

```
2026-11-21 18:30:00,123 INFO clipshare.reporter: Odesláno /bot/reportactivity
2026-11-21 18:30:15,456 WARNING clipshare.reporter: Backend odmítl /bot/reportactivity: 401: unauthenticated
2026-11-21 18:31:02,789 WARNING clipshare.reporter: Backend odmítl /bot/reportactivity: Cloudflare: tunel není připojený, neběží `cloudflared` nebo backend (530)
2026-11-21 18:31:02,790 INFO clipshare.reporter: /bot/reportactivity zkusím znovu za 15 s.
```

- `INFO` jsou běžné zprávy, `WARNING` když něco nevyšlo, `ERROR` vážné chyby. Řádky `discord.…` jsou od knihovny discord.py (připojení, výpadky).
- Nikam se neukládá. Pod systemd ho najdeš v `journalctl -u <služba>`, v Dockeru v `docker logs <kontejner>`.
- Chyby od Cloudflare (502, 530…) se vypíšou jednou větou místo celé HTML stránky. 530 znamená, že neběží tunel (`cloudflared`) nebo backend.
- Podrobnější výpis (třeba „report za 7.3 s“): v `bot.py` změň `level=logging.INFO` na `logging.DEBUG`.

## Otevřené otázky

- Auto-upload (Clipshare Client): zatím není. Až bude, může volat stejný `POST /api/autotag` ještě před nahráním (stačí autor a časový rozsah).
