# Aktualizace databáze (po vydání)

Každá změna schématu = nový soubor `001_popis.sql`, `002_popis.sql`, …
Při `docker compose up` se nové soubory samy spustí v pořadí podle názvu, každý jen jednou.

Pravidla:
- Jednou vydaný soubor už neupravuj ani nepřejmenovávej. Oprava = nový soubor.
- Nepiš do něj `BEGIN` / `COMMIT`, transakci přidá `deploy/migrate.sh`.
- `deploy/initdb/schema.sql` po vydání neměň. Nová instalace dostane `schema.sql` a pak všechny soubory odsud, takže změna na obou místech by spadla.
- Příkazy, které nejdou v transakci (`CREATE INDEX CONCURRENTLY`), tudy nespouštěj.

Příklad `001_clip_note.sql`:

    ALTER TABLE clips ADD COLUMN note text;

Do vydání se nic z tohohle nepoužívá: databáze se smaže a změny jdou rovnou do `schema.sql`.
