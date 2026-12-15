# Clipshare Capture: vlastní nahrávání (návrh)

Stav: návrh z 2026-12-14, nic z toho zatím není implementované. Současný klient (sledování složek Medal, NVIDIA a SteelSeries a upload) zůstává. Vlastní recorder je **volitelný režim** „Clipshare Capture“, ne povinnost.

## 1. Proč vlastní recorder

FPS je u všech stejné: kóduje samostatný HW enkodér v grafice (NVENC/VCN/QSV), který používají všichni. Výkonem jde vyhrát jen v RAM a zátěži v klidu (proti Medalu a SteelSeries GG, viz 9), a kvůli tomu lidé program nemění. Clipshare může vyhrát na tom, co ostatní kvůli své architektuře udělat nemůžou: **na partě a Discordu**. Klíčová funkce je party clip a ta potřebuje vlastní buffer. Buffer cizí aplikace ovládat nejde.

Co má jen Clipshare:
1. **Party clip:** jedna zkratka uloží klip všem z party ve stejném voicu, takže multi-POV vznikne sám.
2. **Discord voice jako samostatná stopa** (Win11): u multi-POV jde přepínat pohledy a hlas party se nezdvojuje.
3. **Hledání podle toho, co kdo řekl** (přepis Discord stopy lokálně).
4. **Prodloužení klipu zpětně** do konce hry.
5. **Bez vodoznaku, reklam a předplatného**, open-source, jde provozovat i na vlastním serveru.
6. **Lehký:** Rust, žádný Electron ani webový runtime v procesu nahrávání.

## 2. Na čem jsme se dohodli

- **Nahrává se celá obrazovka**, ne jen okno hry. Uživatel čeká, že se uloží to, co vidí, včetně Discordu. U více monitorů je výchozí ten, na kterém běží hra, jinak primární; jde vybrat ručně.
- **Party clip nenahrává dopředu.** Všechny klipy party končí v čase T (stisk zkratky), stejně jako obyčejný klip, takže multi-POV je zarovnaný sám od sebe.
- **Zvuk potvrzující klip:** vlastní soubor wav/ogg, hlasitost, jde vypnout, 2–3 výchozí zvuky v balíčku. Pro party clip spuštěný někým jiným se hraje jiný zvuk. Zazní až po T, takže se do klipu nedostane.
- **Win10 se podporuje**, ale nové funkce se na něm nestaví (viz 5).
- **Do klienta nepatří:** komentáře s časem (zbytečné), sdílení z konzole a mobilu (případně frontend jako PWA Share Target), klip týdne a recap večera (bot).
- **Autoclipping až nakonec**, a jen přes oficiální lokální API (viz 8).

## 3. Architektura

```
clipshare.exe (daemon, 2–4 MB, beze změny pravidel)
  └─ při běžící hře spustí → clipshare-capture.exe (recorder)
                              ├─ zachycení obrazu (WGC / DDA) → D3D11 Video Processor → HW enkodér
                              ├─ WASAPI: hra(+Discord) / mikrofon / Discord
                              ├─ kruhový buffer (segmenty na disku / RAM)
                              ├─ zkratka, zvuk potvrzení
                              └─ SSE spojení na backend (party clip)
```

- Recorder je **samostatný proces**. Daemon ho spustí, když najde běžící hru (stejná logika jako teď, pravidlo 10), a ukončí ho po konci hry. V klidu tak platí pravidlo 1 (2–4 MB).
- Uložený klip jde do stejné fronty jako klipy z Medalu a dalších. Zbytek (autotag, upload po hře) se nemění.
- `clipped_at` zná recorder přesně (čas T), takže z názvu souboru ho hádat nemusí.

## 4. Technická specifikace

### Obraz
| | Volba |
|---|---|
| Zachycení Win11 | Windows Graphics Capture `CreateForMonitor`, `IsBorderRequired = false` (bez žlutého rámečku) |
| Zachycení Win10 | DXGI Desktop Duplication (od Win8, bez rámečku) |
| Pipeline | Bez kopírování ve VRAM: textura → D3D11 Video Processor (RGB/HDR → NV12/P010) → enkodér |
| HDR | 10bit P010, HEVC Main10 / AV1 Main |
| Enkodér | Media Foundation hardware MFT: AV1 → HEVC → H.264 podle GPU (AV1: RTX 40+, RX 7000+, Intel Arc) |
| Řízení datového toku | Peak-constrained VBR (průměr + maximum nastavitelné) |
| Klíčové snímky (GOP) | 1 s, kvůli ořezu bez přeenkódování a přesnému začátku klipu |
| Výstup | MP4 (fragmentovaný při zápisu, finalizovaný s `moov`, pravidlo 4) |

Když recorder rovnou nahrává AV1/HEVC v rozumném datovém toku, **odpadá převod po hře** (`prevod-videa.md` takový soubor přeskočí) a klip jde nahrát hned.

### Zvuk
| Stopa | Win11 | Win10 |
|---|---|---|
| Hra | per-app loopback (`PROCESS_LOOPBACK`, include proces hry) | systémový loopback (vše dohromady) |
| Discord | per-app loopback na `Discord.exe` | v systémové stopě |
| Mikrofon | WASAPI capture, samostatná stopa | stejně |

Per-app loopback potřebuje build 20348+, takže Win11 nebo Server 2022. Běžné Win10 (19045) ho nemají.

### Buffer
- Výchozí **segmenty na disku** (po 2 s, začátek segmentu = klíčový snímek), délka nastavitelná. Pro prodloužení klipu zpětně drží 10–15 min.
- Volitelně **komprimovaný buffer v RAM** pro lidi s velkou pamětí.
- Uložení klipu = spojení segmentů bez přeenkódování, takže je okamžité.

### Spolehlivost (bez pollingu, pravidlo 5)
Obnovení na událostech, ne na kontrole každých 500 ms:
- `DXGI_ERROR_DEVICE_REMOVED` / reset ovladače → znovu vytvořit zařízení a pipeline,
- DDA `DXGI_ERROR_ACCESS_LOST` (změna rozlišení, exkluzivní fullscreen) → znovu připojit,
- událost WGC `Closed`, timeout čekání na snímek → znovu vytvořit capture,
- konec hry přes `RegisterWaitForSingleObject` → ukončit recorder.

Obsah s DRM nebo chráněným zobrazením (Teams, Netflix) zčerná, proces běží dál. Anti-cheat: WGC ani DDA nic nevkládají do procesu hry, takže s Vanguardem ani EAC nejsou problémy. Hodí se to i do marketingu.

### Zvuk potvrzení
WASAPI shared režim s nízkou latencí, zvuk načtený do paměti už při startu recorderu. Přehrává se na výchozím výstupu. Na reproduktorech ho chytí mikrofon, proto stačí upozornění v nastavení hlasitosti.

## 5. Podpora Windows 10

| | Windows 11 | Windows 10 |
|---|---|---|
| Zachycení obrazovky | WGC bez rámečku | DDA bez rámečku (WGC by na Win10 vždy kreslilo žlutý rámeček) |
| Hybridní grafika v noteboocích | bez problému | DDA musí běžet na GPU, ke které je připojený displej, a kopie mezi GPU jsou pomalejší |
| Hra a Discord zvlášť | ano | ne, jedna systémová stopa |
| Hledání podle řeči z voicu | ano | ne (chybí stopa Discordu) |
| Multi-POV | ano | ano, hlas party se zdvojuje |
| HW enkódování | ano | ano |

Win10 skončila podpora v říjnu 2025, mezi hráči je ale pořád hodně rozšířený.

## 6. Party clip

1. Hráč A zmáčkne zkratku v čase T. Recorder uloží svůj klip končící v T a pošle `POST /api/party-clip {t}`.
2. Backend podle logiky autotagu najde lidi ve stejném voicu a pošle jim přes SSE `party_clip {t, from}`.
3. Jejich recorder uloží posledních X sekund končících v T (zpráva dorazí za T + ~100–300 ms, buffer už T obsahuje) a přehraje zvuk party clipu.
4. Rozdíl hodin klienta a serveru se počítá z hlavičky `Date`, T se posílá v čase serveru.

**Mění to pravidlo 3** („během hry žádná síť“): během hry je otevřené jedno SSE spojení s minimálním provozem, jedna zpráva na klip. Upload zůstává až po hře.

### Potřebné změny v backendu (dělá autor)
- `POST /api/party-clip` (`{t}` v ms UTC): najde členy voicu podle stejné logiky jako `/api/autotag` a pošle jim událost. Omezit četnost (třeba 1 za 5 s na uživatele).
- `GET /api/events` (SSE, `Cookie: relace=…`): stream událostí `party_clip {t, from_user_id, from_name}`, keep-alive komentář každých ~30 s.
- Přes Cloudflare Tunnel musí SSE projít bez bufferování (`Cache-Control: no-cache`, `X-Accel-Buffering: no`). Gunicorn potřebuje worker pro dlouhá spojení (gevent/gthread).

## 7. Další funkce (pořadí)

1. Recorder: obraz, buffer, zkratka, 3 zvukové stopy, zvuk potvrzení.
2. Party clip.
3. Prodloužení klipu zpětně (z diskového bufferu, dokud hra běží).
4. Přepis Discord stopy po hře (whisper.cpp, nízká priorita jako převod). Na server jde jen text, nikdy zvuk. Návrh názvu klipu z přepisu. **Ve výchozím stavu vypnuté**, protože jde o hlasy ostatních.
5. Hlasový trigger „clipni to“ (lokální wake-word jen na mikrofonu, volitelné).
6. Ořez bez přeenkódování s waveformem v editoru.
7. Autoclipping (viz 8).

Úložiště: automatické klipy jdou do dočasné složky s limitem velikosti (FIFO, nejstarší se mažou), potvrzené klipy do trvalé. Pravidlo 7 („klipy se nikdy nemažou“) platí dál pro potvrzené a ruční klipy.

**Vyřazeno:** komprese na 10/50 MB pro Discord jde proti smyslu Clipshare. Místo ní je odkaz.

## 8. Autoclipping

Jen oficiální lokální rozhraní, žádné čtení paměti ani logů a žádný Overwolf:
| Hra | Rozhraní |
|---|---|
| CS2, Dota 2 | Game State Integration (HTTP POST na localhost) |
| League of Legends | Live Client Data API (`https://127.0.0.1:2999`) |
| Rocket League | Stats API (oficiální, JSON přes lokální socket; uživatel ho musí zapnout v `TAStatsAPI.ini`) |
| Valorant, Fortnite, Apex, Overwatch | nic oficiálního |

Obecný signál nezávislý na hře: „hype“ podle hlasitosti Discord stopy (Win11). Automatický klip spustí party clip jen se souhlasem v nastavení.

## 9. Porovnání s konkurencí

Stav k prosinci 2026. Údaje o Medalu, Rocket League a SteelSeries jsou ověřené u výrobce; kde si zdroje odporují, je to u položky. Neověřené: AV1 a HDR u Medalu a slabé HDR u AMD (hlášení uživatelů). RAM: viz poznámky v buňkách.

| | **Clipshare** (cíl) | **Medal** | **NVIDIA App** | **AMD Adrenalin** | **SteelSeries Moments** |
|---|---|---|---|---|---|
| GPU | jakákoli | jakákoli | jen NVIDIA | jen AMD | jakákoli |
| Technologie | Rust, nativní | Electron (nepřímo: `resources\app`, devtools z traye) | součást ovladače | součást ovladače | součást SteelSeries GG |
| Účet / instalace navíc | Discord login | účet Medal | volitelný | ne | SteelSeries GG |
| Instant replay | ano | ano | ano (výchozí 30 s) | ano (až 20 min podle podpory AMD) | ano |
| RAM při nahrávání | **odhad 50–100 MB** (diskový buffer) | 100–400 MB (údaj Medalu, nezávisle neměřeno) | ~150 MB aplikace + ~60 MB služby (TechPowerUp, v1.0), overlay „pár stovek MB“ (TechSpot) | údaj nenalezen | GG ~200–260 MB bez Moments (TechPowerUp); s Moments a Sonarem 849 MB (blog konkurenta) |
| RAM bez hry | **2–4 MB** (jen daemon) | běží celá aplikace | služby NVIDIA běží stále | služby AMD běží stále | běží celé GG |
| AV1 | ano (HW) | ano | ano (RTX 40+), SDR i HDR | RDNA 3/4, hlášené chyby se synchronizací zvuku | neuvedeno (kódování CRF, kodek výrobce neuvádí) |
| HDR záznam | ano | ano | ano | slabé místo | neuvedeno |
| Zvukové stopy | hra / Discord / mikrofon | hra + mikrofon zvlášť (marketing uvádí i Discord) | hra + mikrofon | hra + mikrofon | neuvedeno |
| Autoclipping | CS2, Dota 2, LoL, Rocket League | 15 her podle podpory (11/2025), marketing „100+“ | Highlights v podporovaných hrách | ne | asi 18 her podle webu SteelSeries |
| Sdílení odkazem | ano, jádro produktu | ano; free nižší kvalita (720p podle blogu, 1080p podle stránky Premium) a kratší klipy | ne | ne | ano (ve vlastní platformě) |
| Vodoznak / reklamy | ne / ne | free: vodoznak a outro u stahování, reklamy (odstraní jen Premium) | ne | ne | ne |
| **Party clip / multi-POV** | **ano** | ne | ne | ne | ne |
| **Integrace s Discord partou** | **ano (bot, autotag, Activity)** | částečně (sdílení) | ne | ne | ne |
| Open-source, vlastní server | ano | ne | ne | ne | ne |

### Jak vzniká odhad RAM pro Clipshare
Odhad, ne měření. Ověřit až na hotovém recorderu (private working set ve Správci úloh / Process Exploreru, stejná hra a nastavení jako u konkurence).
| Část | Odhad |
|---|---|
| Daemon (běží stále) | 2–4 MB (cíl pravidla 1, už platí) |
| Recorder: zařízení D3D11, uživatelská část ovladače GPU, WGC, MF enkodér | 40–80 MB; většinu tvoří ovladač GPU, který se nahraje do každého procesu s D3D11 |
| Zvuk (3× WASAPI), zápis segmentů, SSE | do 10 MB |
| Diskový buffer | ~0 MB RAM (segmenty jsou na disku; cache souborů Windows se do procesu nepočítá) |
| RAM buffer (volitelný) | datový tok × délka: 20 Mbit/s × 60 s ≈ 150 MB, 50 Mbit/s × 120 s ≈ 750 MB |
| Okno (Tauri, WebView2) | ~100 MB, ale jen když je otevřené (pravidlo 2) |

Snímky zůstávají ve VRAM, do RAM se nekopírují. Celkem tedy **50–100 MB při hře s diskovým bufferem a 2–4 MB bez hry**. Pozor: čísla konkurence často zahrnují i UI a overlay, takže srovnání je jen orientační.

Shrnutí:
- **Medal** je hlavní konkurent (sociální vrstva, autoclipping), ale je těžký, má free limity a monetizaci. Clipshare ho přebije partou, Discordem a absencí limitů.
- **NVIDIA a AMD** jsou zabudované v ovladači a technicky silné, sociální funkce ale nemají. Clipshare je dál podporuje jako zdroj klipů.
- **SteelSeries Moments** je svázaný s ekosystémem SteelSeries GG.

Zdroje: [Medal Premium](https://medal.tv/premium), [Medal upload limit](https://support.medal.tv/support/solutions/articles/48001266676), [Medal vs Premium](https://blog.medal.tv/posts/medal-vs-medal-premium-benefits-and-features), [NVIDIA App AV1](https://www.nvidia.com/en-gb/geforce/news/nvidia-app-beta-update-av1-performance-tuning), [NVIDIA App](https://www.nvidia.com/en-us/software/nvidia-app/), [AMD Record & Stream](https://www.amd.com/en/products/software/adrenalin/video-streaming.html), [AMD release notes 26.8.1](https://amd.com/en/resources/support-articles/release-notes/RN-RAD-WIN-26-8-1.html), [Medal vodoznaky](https://support.medal.tv/support/solutions/articles/48001170040), [Medal stopy zvuku](https://support.medal.tv/support/solutions/articles/48001220541-multi-track-recording), [Medal autoclipping](https://support.medal.tv/support/solutions/articles/48000971430-supported-games), [Medal mod Trophy (struktura aplikace)](https://github.com/davidcralph/trophy), [SteelSeries Moments](https://steelseries.com/moments), [SteelSeries CRF](https://support.steelseries.com/hc/en-us/articles/360052042551-What-is-CRF-encoding), [Rocket League Stats API](https://www.rocketleague.com/en/developer/stats-api), [Medal: RAM](https://medal.tv/learn/low-cpu-game-recording), [TechPowerUp: NVIDIA App v1.0](https://www.techpowerup.com/review/nvidia-app-v1-0/4.html), [TechSpot: výkon NVIDIA App](https://www.techspot.com/review/3140-nvidia-app-performance/), [TechPowerUp: SteelSeries GG](https://techpowerup.com/review/steelseries-prime/6.html), [Mambasnake: srovnání softwaru](https://mambasnake.com/blogs/comparisons/mouse-software-bloatware-performance-impact-analysis).
