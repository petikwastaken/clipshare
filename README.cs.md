<div align="center">

<h3><a href="README.md">🇬🇧 English</a> &nbsp;|&nbsp; 🇨🇿 Česky</h3>

<a href="https://clipshare.tech/"><img src="docs/images/banner.cs.webp" alt="Clipshare: klipneš jako vždycky, klip se po hře nahraje sám a má ho celá parta" width="100%"></a>

<h3>Herní klipy celé party na vlastním serveru</h3>

<a href="https://clipshare.tech/">Web</a> · <a href="docs/DEPLOYMENT.md">Návod k instalaci (anglicky)</a> · <a href="docs/DEVELOPMENT.md">Vývoj</a> · <a href="API.md">Dokumentace API</a>

</div>

Klipuj přímo v Clipsharu, nebo dál v NVIDII, Medalu či SteelSeries. Clipshare si klipy najde, převede je do AV1, po hře je nahraje a označí, kdo byl ve voicu a co jste hráli. Všichni je mají v jedné knihovně, na webu nebo přímo v Discordu.

Běží to na tvém vlastním serveru a videa zůstávají ve tvém úložišti.

## Co umí

| | |
|---|---|
| **Vlastní nahrávání** | Klient pro Windows uloží jednou klávesou poslední chvíle z obrazovky. Pokud už používáš NVIDIA, Medal nebo SteelSeries, vezme si klipy z nich. |
| **Automatické nahrávání na web** | Klient sleduje složku s klipy. Během hry nic neposílá a nahrává až po ní, pokud jsi byl ve voicu s partou. |
| **Menší soubory** | Klipy se převádějí do AV1 na grafice, když to umí, jinak na procesoru. Rozlišení i počet snímků zůstávají stejné. |
| **Označí se samo** | Volitelný Discord bot hlásí, kdo je ve voicu a co hraje, takže jde hledat podle kamaráda nebo hry. |
| **Discord Activity** | Celá knihovna se otevře přímo v hlasovém kanálu. Odkazy ukazují v chatu náhled. |
| **Multiclip** | Klipy stejného momentu se spojí podle času a zvuku a přehrají se vedle sebe na jedné časové ose. |
| **Soukromí** | Přihlašuje se přes Discord a dovnitř se dostanou jen účty, které přidá správce. Které klipy budou veřejné, si vybereš sám. |

## Ukázky

<img src="docs/images/app-multipov.webp" alt="Tři pohledy na jeden moment vedle sebe">

| Knihovna | Discord Activity |
|---|---|
| <img src="docs/images/app-library.webp" alt="Knihovna klipů"> | <img src="docs/images/app-activity.webp" alt="Clipshare v hlasovém kanálu"> |

## Jak to funguje

```mermaid
flowchart LR
    client["Klient pro Windows<br/>Rust"]
    web["Web a Activity<br/>Cloudflare"]
    bot["Discord bot<br/>volitelný"]
    s3[("Úložiště S3<br/>B2, R2 nebo vlastní")]

    subgraph server["Tvůj server, Docker Compose"]
        tunnel["cloudflared"] --> api["API<br/>Flask, gunicorn"] --> db[("PostgreSQL")]
    end

    client -->|HTTPS| tunnel
    web -->|HTTPS| tunnel
    bot -->|voice a hry| tunnel
    client ==>|video| s3
    web <==>|video| s3
```

- **Videa nejdou přes tvůj server.** Klient je po částech nahrává přes podepsané adresy rovnou do S3 a odtud se i přehrávají. Stačí tak starý notebook nebo Raspberry Pi.
- **Žádné otevřené porty.** API je dostupné jen přes Cloudflare Tunnel. Nepotřebuješ veřejnou IP adresu ani vlastní TLS certifikáty.
- **Klient tě nezdržuje.** Čeká na události systému místo neustálého zjišťování změn a když nenahrává, bere si 2 až 4 MB paměti.

### Z čeho se skládá

| Složka | Část | Technologie |
|---|---|---|
| [`frontend/`](frontend) | Web a Discord Activity | čistý JavaScript bez frameworku a bundleru |
| [`backend/`](backend) | REST API, přihlašování, stránky pro sdílení | Python, Flask, psycopg, boto3 |
| [`client/`](client) | Aplikace na liště a její okno | Rust, Tauri, zmenšené ffmpeg |
| [`bot/`](bot) | Hlášení voicu a her | Python, discord.py |
| [`deploy/`](deploy) | Docker image, schéma databáze, aktualizace | Docker, PostgreSQL 18 |

## Vlastní instalace

**Potřebuješ:** server s Debianem 12 nebo 13, doménu na Cloudflare, úložiště kompatibilní s S3 a aplikaci na Discordu.

```sh
git clone https://github.com/petikwastaken/clipshare.git
cd clipshare
sudo ./setup.sh
```

Skript se zeptá na klíče a spustí serverovou část. Web se pak nasadí na Cloudflare z tvého forku. Celé to zabere asi 20 minut. Postupuj podle **[návodu k instalaci](docs/DEPLOYMENT.md)**, jsou v něm i obrázky.

**Už ti to běží?** Podívej se na [aktualizaci](docs/DEPLOYMENT.md#updating).

**Kolik to stojí:** s vlastním serverem a doménou zdarma platíš jen úložiště. Backblaze B2 stojí 6,95 dolaru za TB měsíčně a prvních 10 GB je zdarma, takže 300 GB klipů vyjde asi na 2 dolary měsíčně pro celou partu.

## Vývoj

```sh
cd backend && python backend.py      # API na https://127.0.0.1:5000
cd frontend && python3 dev-server.py # web na https://127.0.0.1:8080
```

Backend potřebuje `.env` s lokálními adresami, databázi PostgreSQL a lokální certifikáty. Pro lokální vývoj změň na konci `backend.py` port z 8080 na 5000. Porty, tunel a databáze jsou popsané v [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md). Klienta pro Windows sestavíš v `client/` příkazem `cargo build --release`, potřebuješ Rust a Visual Studio C++ Build Tools.

Rozhraní je česky a anglicky. Texty jsou v [`frontend/js/lang/`](frontend/js/lang), pro každý jazyk jeden soubor.

## Poděkování

Speciální poděkování patří **louze.cz** za UX testování.

## Licence

Clipshare je svobodný software pod licencí [GNU Affero General Public License v3.0](LICENSE). Můžeš ho používat, měnit a sdílet. Když provozuješ upravenou verzi pro další lidi, musíš jim nabídnout její zdrojový kód.
