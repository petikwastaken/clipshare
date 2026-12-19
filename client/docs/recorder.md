# Clipshare Capture: vlastní nahrávání (návrh)

Stav: návrh z 2026-12-14, upravený 2026-12-17 (rozhodnutí autora: nahrává se vždycky, autoupload jen ze hry a jen posledních N s, výběr zvuku). Hotový je jen zkušební recorder (`client/capture/`, výsledky v 13), zbytek implementovaný není. Vyvíjí se odděleně ve větvi `capture` (viz 10), klikací UX demo je `prototype/capture.html`. Současný klient (sledování složek Medal, NVIDIA a SteelSeries a upload) zůstává. Vlastní recorder je **volitelný režim** „Clipshare Capture“, ne povinnost.

## 1. Proč vlastní recorder

FPS je u všech stejné: kóduje samostatný HW enkodér v grafice (NVENC/VCN/QSV), který používají všichni. Výkonem jde vyhrát jen v RAM a zátěži v klidu (proti Medalu a SteelSeries GG, viz 9), a kvůli tomu lidé program nemění. Clipshare může vyhrát na tom, co ostatní kvůli své architektuře udělat nemůžou: **na partě a Discordu**. Klíčová funkce je party clip a ta potřebuje vlastní buffer. Buffer cizí aplikace ovládat nejde.

Co má jen Clipshare:
1. **Party clip:** jedna zkratka uloží klip všem ve stejném voicu a stejné hře (každý si to může změnit), takže multi-POV vznikne sám.
2. **Discord voice jako samostatná stopa** (Win11, volitelné, viz Zvuk v 4): u multi-POV jde přepínat pohledy a hlas party se nezdvojuje.
3. **Hledání podle toho, co kdo řekl** (přepis Discord stopy lokálně).
4. **Prodloužení klipu zpětně** do konce hry.
5. **Bez vodoznaku, reklam a předplatného**, open-source, jde provozovat i na vlastním serveru.
6. **Lehký:** Rust, žádný Electron ani webový runtime v procesu nahrávání.

## 2. Na čem jsme se dohodli

- **Nahrává se celá obrazovka**, ne jen okno hry. Uživatel čeká, že se uloží to, co vidí, včetně Discordu. U více monitorů je výchozí ten, na kterém běží hra, jinak primární; jde vybrat ručně.
- **Party clip nenahrává dopředu.** Všechny klipy party končí v čase T (stisk zkratky), stejně jako obyčejný klip, takže multi-POV je zarovnaný sám od sebe.
- **Zvuk po uložení klipu:** výběr z několika zvuků v balíčku, nebo vlastní soubor (nejvýš 5 s), hlasitost, jde vypnout. Pro party clip spuštěný někým jiným se hraje jiný zvuk. Zazní až po uložení, takže se do klipu nedostane. **Při neúspěchu se nepípá vůbec** (rozhodnutí autora 2026-12-17): chybějící zvuk je signál a vysvětlení přijde po hře. Podrobnosti v Zvuku potvrzení v 4.
- **Win10 se podporuje**, ale nové funkce se na něm nestaví (viz 5).
- **Nahrává se vždycky, i mimo hru** (rozhodnutí autora 2026-12-17). Hra už nerozhoduje o tom, jestli se nahrává, ale jen o dvou věcech: jestli se klip nahraje sám (autoupload, viz 12) a jestli jde u party clipu o stejnou hru (viz 6). Klávesa tak funguje pořád, i při povídání na Discordu. Důsledky v 3.
- **Autoupload má volbu „nahrávat jen klipy, při kterých běžela hra“** (v aplikaci „Samo posílat jen klipy ze hry“, protože „nahrávat“ znamená i záznam). **Výchozí vypnuto** (autor 2026-12-19): po hraní s partou se samy pošlou i klipy z plochy. Viz 12.
- **Klip se pošle sám, jen když je ho hoden** (autor 2026-12-19): uživatel byl ve voicu s někým dalším a měl s ostatními něco společného, tedy aspoň chvíli během klipu nebyl ohlušený (deafen), nebo hrál stejnou hru jako někdo z voicu. Sám ve voicu, nebo celý klip ohlušený a bez společné hry: klip zůstane v ruční frontě. Autoupload jde vypnout. Podrobnosti a změna backendu v 15.
- **Party clip má volbu, jestli se nahraje sám, nebo ho uživatel musí potvrdit** („Než se takový klip nahraje“: Zeptat se mě / Nahrát hned, viz 12).
- **Délka klipu a délka pro autoupload jsou dvě nastavení.** Klávesa uloží vždycky plnou délku klipu (třeba 60 s) a ta zůstane v počítači. Autoupload pošle partě jen posledních N sekund (třeba 20 s), stejně dlouhých jako party clip. Viz 12.
- **Potvrzení před nahráním platí jen pro společné klipy.** Pro ostatní rozhoduje nastavení soukromí (viz 12).
- **Za hru se berou jen hry ze seznamu Discordu a ručně přidané.** Uživatel může hru přidat i odebrat, i tu ze seznamu Discordu (viz 14).
- **Klip, ve kterém byla vidět plocha, se nahrává jako každý jiný.** Ptát se před nahráním jde zapnout v nastavení (viz 12).
- **Uživatel si vybere, co je důležitější: plynulý klip (60 FPS), nebo FPS ve hře** (klip má 30 FPS). Výchozí je plynulý klip (návrh). Volba je v nastavení hned pod kvalitou, čísla jsou v 13.
- **Klip neopakuje, co už je v předchozím.** Když uživatel klipne znovu dřív než za 30 s, nový klip začne přesně tam, kde skončil předchozí, takže bude kratší. Při uložení se vynutí klíčový snímek, jinak by navázání bylo jen na celé sekundy. Do 1 s od minulého klipu se neuloží nic (dvojité zmáčknutí). Jinak než NVIDIA, kde se klipy překrývají.
- **Název souboru nese čas zmáčknutí klávesy**, tedy konec klipu (`Clipshare 2026.12.16 - 21.25.34.349.mp4`). Je to i `clipped_at` (pravidlo 8).
- **Vlastní klipy se samy nikdy nemažou.** Aplikace ukazuje, kolik zabírají, a upozorní, když dochází místo (viz 7).
- **Zvuk v klipu: výchozí je jedna stopa** (počítač a mikrofon dohromady). Rozdělení na víc stop je volitelné a přijde později (viz Zvuk v 4).
- **Do klienta nepatří:** komentáře s časem (zbytečné), sdílení z konzole a mobilu (případně frontend jako PWA Share Target), klip týdne a recap večera (bot).
- **Autoclipping až nakonec**, a jen přes oficiální lokální API (viz 8).

## 3. Architektura

```
clipshare.exe (daemon, 2–4 MB)
  └─ hned po startu spustí → clipshare-capture.exe (recorder, běží pořád)
                              ├─ zachycení obrazu (WGC / DDA) → D3D11 Video Processor → HW enkodér
                              ├─ WASAPI: hra(+Discord) / mikrofon / Discord
                              ├─ kruhový buffer (segmenty na disku / RAM)
                              ├─ zkratka, zvuk potvrzení
                              └─ SSE spojení na backend (party clip)
```

- Recorder **běží pořád**, ne jen při hře (rozhodnutí autora 2026-12-17). Daemon ho spustí po startu a znovu po pádu, zastaví ho jen „Pozastavit nahrávání“ a konec aplikace. Jestli bude recorder samostatný proces, nebo vlákno v daemonu, rozhodne návrh aplikace (zatím platí samostatný proces: pád enkodéru nebo ovladače neshodí tray a frontu).
- Běžící hru recorder sleduje bez pollingu (`SetWinEventHook`, `RegisterWaitForSingleObject`, viz 14) a ke každému klipu si poznamená, jestli při něm hra běžela a která.
- Uložený klip jde do stejné fronty jako klipy z Medalu a dalších. Autotag a upload po hře zůstávají, přibývá rozhodnutí podle hry a délky pro autoupload (viz 12).
- `clipped_at` zná recorder přesně (čas T), takže z názvu souboru ho hádat nemusí.

### Nahrávání vždycky
Rozhodnutí autora 2026-12-17: nahrává se pořád, i mimo hru (dřívější možnost C). Dřívější otázka „jak se nahrávání mimo hru zapíná“ tím odpadá. Návrh, jak to udělat bezpečně:

- **Je vidět, že se nahrává:** ikona v trayi má červenou tečku vždycky, když recorder běží, a nabídka má nahoře „Nahrávám obrazovku“ s „Pozastavit“ (30 min, 1 h, do zapnutí). Po pozastavení tečka zmizí.
- **Pozastavení a konec hned smažou buffer.** Buffer je jen v dočasné složce a soubory mají `FILE_FLAG_DELETE_ON_CLOSE`, takže po pádu je smažou Windows.
- **Mimo hru drží buffer jen délku klipu**, ne 10–15 minut pro prodloužení zpětně (viz 12).
- **Co se nahraje samo, rozhoduje hra:** klip z plochy se s výchozím nastavením nikdy nenahraje sám (viz 12).
- **Když začne hra,** recorder běží dál beze změny; klipy od té chvíle nesou hru.
- **Mění to pravidlo 1** (nulová zátěž v klidu): recorder je teď zátěž v klidu. Podle měření 44 MB RAM a 1 % jednoho jádra na klidné ploše, asi 0,5 Mbit/s zápisu na disk (viz 13). Nové znění pravidla 1: „**Nízká zátěž:** recorder do 100 MB RAM a kolem 1 % jednoho jádra na klidné ploše, ve hře nejvýš tolik FPS jako NVIDIA Instant Replay. Daemon s ikonou v trayi zvlášť 2–4 MB. HTTP klient a TLS vznikají jen při práci. Po pozastavení nahrávání platí 2–4 MB celkem.“ Do `CLAUDE.md` až při spojení aplikací.
- První spuštění to řekne jednou větou: „Clipshare pořád nahrává poslední vteřiny obrazovky jen do tvého počítače. Klip vznikne, až zmáčkneš klávesu.“
- **Uspaný a zamčený počítač:** WGC zamčenou obrazovku nezachytí, recorder tedy nic nového nedostane. Po probuzení se obnoví podle událostí (viz Spolehlivost v 4). Ověřit.

## 4. Technická specifikace

### Obraz
| | Volba |
|---|---|
| Zachycení Win11 | Windows Graphics Capture `CreateForMonitor`, `IsBorderRequired = false` (bez žlutého rámečku) |
| Zachycení Win10 | DXGI Desktop Duplication (od Win8, bez rámečku) |
| Pipeline | Bez kopírování ve VRAM: textura → D3D11 Video Processor (RGB/HDR → NV12/P010) → enkodér |
| HDR | 10bit P010, HEVC Main10 / AV1 Main |
| Enkodér | Media Foundation hardware MFT: AV1 → HEVC → H.264 podle GPU (AV1: RTX 40+, RX 7000+, Intel Arc) |
| Výchozí datový tok | **15 Mbit/s pro 1080p60** (AV1 a HEVC), stejně pro vlastní i party klipy. Návrh pro ostatní: 1440p60 25, 4K60 45, H.264 o třetinu víc (má horší kompresi a po hře se stejně převádí). Obraz ověřit na zkušebním recorderu v rychlé hře |
| Výchozí délka klipu | **30 s** v počítači, jedno nastavení pro vlastní i party klipy. Zvlášť **délka pro autoupload** (výchozí 20 s, návrh), viz 12 |
| Řízení datového toku | Peak-constrained VBR (průměr + maximum nastavitelné) |
| Klíčové snímky (GOP) | 1 s, kvůli ořezu bez přeenkódování a přesnému začátku klipu |
| Výstup | MP4 (fragmentovaný při zápisu, finalizovaný s `moov`, pravidlo 4) |

**Po hře se klip převede i z recorderu** na strop pro nahrání (10 Mbit/s do 1080p60, 12 Mbit/s pro víc, `prevod-videa.md`). Pravidlo „AV1/HEVC do 15 Mbit/s nepřevádět“ pro klipy z recorderu neplatí. Na disku zůstává originál v 15 Mbit/s, na web jde menší soubor, který se divákovi nezasekává (web má jen jednu kvalitu). Kdyby ztráta z druhého převodu byla vidět, zvážit nahrávání rovnou v 10–12 Mbit/s bez převodu; rozhodne měření na zkušebním recorderu.

### Zvuk
**Výchozí: jedna stopa**, počítač a mikrofon smíchané. Funguje všude, i na Win10, a takhle to dělá zkušební recorder.

**Volitelně později, v nastavení** (pořadí a názvy jsou návrh):

| Režim | Co uživatel vidí | Co se ukládá |
|---|---|---|
| **Jedna stopa** (výchozí) | nic | 1 stopa |
| **(a) Mikrofon zvlášť** | dva posuvníky, Počítač a Mikrofon, které platí pro všechny klipy | společný mix + počítač + mikrofon |
| **(b) Každý program zvlášť** (jen Win11) | seznam programů v klipu, každý jde zeslabit, zesílit nebo vynechat z nahrání | společný mix + stopa pro každý program + mikrofon |

- **První stopa je vždycky hotový mix.** Prohlížeč přehraje jen první stopu a web bude umět víc stop až v budoucnu, takže mix zaručí, že klip zní správně všude. Ostatní stopy jsou navíc.
- **Posuvníky platí zpětně.** Nahrávají se plné hlasitosti a mix se počítá až při nahrání nebo přehrání. Kdo měl mikrofon potichu, opraví to i u starých klipů.
- **Vynechaný program na server nesmí odejít vůbec:** ani v mixu, ani jako samostatná stopa. Při nahrání se mix spočítá znovu a ostatní stopy zůstanou jen na počítači, dokud je web neumí.
- Jedna stopa navíc je asi 24 kB/s, tedy 0,7 MB na 30s klip. Datově je to zanedbatelné, zátěž (b) se musí změřit: každý program znamená jedno zachytávání navíc.
- Hledání podle řeči a multi-POV bez zdvojeného hlasu (viz 1) potřebují stopu Discordu, tedy režim (b) nebo aspoň oddělený Discord.
- **Bluetooth sluchátka:** otevření jejich mikrofonu je ve Windows přepne do režimu hovoru a zhorší zvuk hry. Když je výchozí mikrofon v Bluetooth sluchátkách, aplikace to řekne a nabídne nahrávat bez něj. Ve voicu na Discordu už jsou přepnutá, tam to nevadí.

Odkud se stopy berou:

| Stopa | Win11 | Win10 |
|---|---|---|
| Hra | per-app loopback (`PROCESS_LOOPBACK`, include proces hry) | systémový loopback (vše dohromady) |
| Discord | per-app loopback na `Discord.exe` | v systémové stopě |
| Mikrofon | WASAPI capture, samostatná stopa | stejně |

Per-app loopback potřebuje build 20348+, takže Win11 nebo Server 2022. Běžné Win10 (19045) ho nemají.

### Buffer
- Výchozí **segmenty na disku** (po 2 s, začátek segmentu = klíčový snímek), délka nastavitelná. Pro prodloužení klipu zpětně drží 10–15 min.
- Při 15 Mbit/s zabere 10–15 min asi 1,1–1,7 GB. Místo je pořád stejné, staré segmenty se přepisují.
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

Rozhodnutí autora 2026-12-17:
- **Zvuk zazní jen po uložení.** Zkušební recorder pípal hluboce i při neúspěchu, to je pryč. Když se klip neuloží (dvojité zmáčknutí do 1 s, prázdný buffer, plný disk), je ticho a důvod se ukáže po hře (oznámení nebo okno).
- **Výběr zvuku:** několik zvuků v balíčku (návrh: 4, krátké a dobře slyšitelné přes hru, výchozí je dnešní vysoké pípnutí) a „Vlastní zvuk…“. Každý jde v nastavení přehrát.
- **Vlastní zvuk:** wav, mp3 nebo ogg, **nejvýš 5 s**. Delší soubor aplikace odmítne a řekne proč („Zvuk může mít nejvýš 5 s, tenhle má 12 s.“), nic sama neořezává. Soubor se zkopíruje do `%LOCALAPPDATA%\Clipshare\sounds\`, takže přežije smazání originálu. Dekóduje ho Media Foundation (Source Reader) do PCM v paměti, nic se nestahuje.
- Pro party clip od někoho jiného se hraje jiný zvuk ze stejného výběru (návrh: vlastní nastavení vedle hlavního).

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

Server jen rozešle žádost. Jestli a jak se klip uloží, rozhoduje nastavení každého klienta.

1. Hráč A zmáčkne zkratku v čase T. Recorder uloží svůj klip končící v T a pošle `POST /api/party-clip {t, game}`.
2. Backend najde lidi ve stejném hlasovém kanálu (poslední report bota, stejná data jako autotag) a všem pošle přes SSE `party_clip {t, from, game}`. Podle hry nefiltruje.
3. Klient se rozhodne podle vlastního nastavení „Když klipne někdo ve voicu“: **ve stejné hře** (výchozí), **v jakékoli hře**, **nikdy**. Recorder běží i mimo hru, ale komu neběží hra, tomu se klip na cizí žádost neuloží, pokud to nepovolí zvlášť (viz 12).
4. Když má uložit, uloží svou plnou délku klipu končící v T a přehraje zvuk party clipu. Partě se pak nahraje jen posledních N sekund (délka pro autoupload, viz 12), samo nebo po potvrzení podle nastavení. Délku, kvalitu a zvuk má každý svoje. Zpráva dorazí za T + ~100–300 ms, buffer už T obsahuje.
5. Rozdíl hodin klienta a serveru se počítá z hlavičky `Date`, T se posílá v čase serveru.

Stejná hra: klient porovná `game` (ID z Discord seznamu, jinak název) s hrou, kterou sám nahrává. Nezávisí tak na tom, jestli má hráč na Discordu zapnuté sdílení aktivity.

**Mění to pravidlo 3** („během hry žádná síť“): během hry je otevřené jedno SSE spojení s minimálním provozem, jedna zpráva na klip. Upload zůstává až po hře.

### Potvrzení před nahráním
Nahrává se celá obrazovka, takže klip, který spustil někdo jiný, může ukázat soukromé věci. Proto:
- **Výchozí: klip čeká v sekci „Čeká na tebe“**, dokud ho uživatel nepotvrdí. Může ho nahrát celý, oříznout a nahrát jen část, nechat jen u sebe, nebo smazat. V nastavení jde přepnout na „Nahrát hned“. Vlastních klipů se to netýká, pro ty platí nastavení soukromí. Celý postup i podoba potvrzení jsou v 12.
- **Ořez je destruktivní:** na server jde jen vybraná část. Dnešní ořez to nedělá, nahraje celý soubor a uloží jen `start_time`/`end_time`; `/api/clip/stream` i veřejné `/s/<token>/stream` vracejí celý soubor, takže odříznutá část jde stáhnout.
- **Řez nesmí nechat data navíc.** Střih bez přeenkódování začíná na klíčovém snímku, takže by v souboru zůstala až 1 s před zvoleným začátkem (přehrávač ji jen skryje). Začátek se proto v editoru přichytává na klíčové snímky (po 1 s). Náhled (GIF) se dělá až z ořezaného souboru.
- Po ořezu konce se posune i `clipped_at` (= konec klipu), jinak se rozejde multi-POV.
- **Originál po ořezu:** před nahráním oříznutého klipu se klient zeptá „Smazat odříznutou část?“: **Nahrát a smazat zbytek** (hlavní volba), **Nahrát a nechat celý klip u mě**, **Zrušit**. Maže se až po ověřeném nahrání, předtím nikdy. Ponechaný originál se počítá do limitu. V pokročilém nastavení jde otázku nahradit pevnou volbou (Zeptat se / Smazat / Nechat). Týká se jen klipů spuštěných někým jiným, u vlastních originál zůstává vždy a nic se neptá.
- **Limit místa** jen pro klipy spuštěné někým jiným, výchozí 1 GB, jde změnit. Při 15 Mbit/s má 30 s klip asi 56 MB, do 1 GB se jich vejde asi 17 (při délce klipu 60 s jen 8).
- **Mazání: až když je limit plný, a jen klipy starší než 3 dny** (od uložení), od nejstaršího. Jeden dlouhý večer tak nesmaže klipy, které uživatel ještě neviděl; složka může limit na pár dní přesáhnout. Klip, který se právě nahrává, se nemaže.

### Potřebné změny v backendu (dělá autor)
- `POST /api/party-clip` (`{t, game: {id, name}}`, `t` v ms UTC): najde členy kanálu a pošle jim událost. Omezit četnost (třeba 1 za 5 s na uživatele).
- `GET /api/events` (SSE, `Cookie: relace=…`): stream událostí `party_clip {t, game, from_user_id, from_name}`, keep-alive komentář každých ~30 s.
- Přes Cloudflare Tunnel musí SSE projít bez bufferování (`Cache-Control: no-cache`, `X-Accel-Buffering: no`).
- **Gunicorn dnes běží s `--workers 2 --threads 4`, tedy nejvýš 8 požadavků najednou.** Každé SSE spojení drží jedno vlákno, takže 8 hráčů by zablokovalo celé API. Události proto potřebují vlastní proces nebo gevent worker. Mezi procesy je rozešle Postgres `LISTEN/NOTIFY`.

## 7. Další funkce (pořadí)

1. Recorder: obraz, buffer, zkratka, jedna zvuková stopa, zvuk potvrzení. Víc stop (viz Zvuk v 4) až potom.
2. Party clip.
3. Prodloužení klipu zpětně (z diskového bufferu, dokud hra běží).
4. Přepis Discord stopy po hře (potřebuje režim (b) ze Zvuku v 4; whisper.cpp, nízká priorita jako převod). Na server jde jen text, nikdy zvuk. Návrh názvu klipu z přepisu. **Ve výchozím stavu vypnuté**, protože jde o hlasy ostatních.
5. Hlasový trigger „clipni to“ (lokální wake-word jen na mikrofonu, volitelné).
6. Ořez bez přeenkódování s waveformem v editoru.
7. Autoclipping (viz 8).

### Úložiště
- **Vlastní klipy (uložené klávesou) se samy nikdy nemažou**, ani po nahrání, ani když dochází místo. Samo maže jen limit pro klipy spuštěné někým jiným (viz 6) a pro klipy z autoclippingu (dočasná složka, nejstarší první).
- **Kolik zabírají, je vidět** v nastavení a dole pod klipy: „Klipy zabírají 14,2 GB, na disku zbývá 38 GB“. Číslo se počítá z databáze, ne procházením disku.
- **Upozornění, když dochází místo** (hranice jsou návrh):
  - pod 10 GB: jednou po hře „Na disku zbývá 8 GB, to je asi 140 klipů.“ s tlačítkem „Uvolnit místo“. Další přijde až pod 5 GB.
  - pod 2 GB: upozornění zůstane v okně, dokud místo nepřibude. Nahrává se dál, protože buffer místo skoro nepotřebuje.
  - když se klip nevejde: ve hře žádný zvuk (zvuk je jen po uložení), po hře vysvětlení. Nedopsaný soubor se smaže.
- **„Uvolnit místo“ jen ukáže klipy podle velikosti**, nahoře ty, které už parta má na webu. Maže vždy uživatel a vidí, kolik tím získá: „Smazat z počítače 12 klipů, které už parta má (640 MB)“. Na webu zůstanou.
- Místo se kontroluje při startu nahrávání a po uložení klipu, ne časovačem (pravidlo 5).
- Klipy a buffer můžou být na různých discích. Buffer patří na SSD.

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
| RAM při nahrávání | **44–48 MB** recorder na ploše (změřeno, viz 13), ve hře odhad 50–100 MB | 100–400 MB (údaj Medalu, nezávisle neměřeno) | ~150 MB aplikace + ~60 MB služby (TechPowerUp, v1.0), overlay „pár stovek MB“ (TechSpot) | údaj nenalezen | GG ~200–260 MB bez Moments (TechPowerUp); s Moments a Sonarem 849 MB (blog konkurenta) |
| RAM bez hry | **44–48 MB** (recorder běží pořád, viz 3), po pozastavení 2–4 MB | běží celá aplikace | služby NVIDIA běží stále | služby AMD běží stále | běží celé GG |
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
Původní odhad. Zkušební recorder na ploše vyšel na 44–48 MB (viz 13), ve hře ověřit (private working set ve Správci úloh / Process Exploreru, stejná hra a nastavení jako u konkurence).
| Část | Odhad |
|---|---|
| Daemon (běží stále) | 2–4 MB (cíl pravidla 1, už platí) |
| Recorder: zařízení D3D11, uživatelská část ovladače GPU, WGC, MF enkodér | 40–80 MB; většinu tvoří ovladač GPU, který se nahraje do každého procesu s D3D11 |
| Zvuk (3× WASAPI), zápis segmentů, SSE | do 10 MB |
| Diskový buffer | ~0 MB RAM (segmenty jsou na disku; cache souborů Windows se do procesu nepočítá) |
| RAM buffer (volitelný) | datový tok × délka: 15 Mbit/s × 60 s ≈ 110 MB, 50 Mbit/s × 120 s ≈ 750 MB |
| Okno (Tauri, WebView2) | ~100 MB, ale jen když je otevřené (pravidlo 2) |

Snímky zůstávají ve VRAM, do RAM se nekopírují. Celkem tedy **50–100 MB při hře s diskovým bufferem a kolem 50 MB bez hry** (recorder běží pořád, viz 3; pozastavený 2–4 MB). Pozor: čísla konkurence často zahrnují i UI a overlay, takže srovnání je jen orientační.

Shrnutí:
- **Medal** je hlavní konkurent (sociální vrstva, autoclipping), ale je těžký, má free limity a monetizaci. Clipshare ho přebije partou, Discordem a absencí limitů.
- **NVIDIA a AMD** jsou zabudované v ovladači a technicky silné, sociální funkce ale nemají. Clipshare je dál podporuje jako zdroj klipů.
- **SteelSeries Moments** je svázaný s ekosystémem SteelSeries GG.

Zdroje: [Medal Premium](https://medal.tv/premium), [Medal upload limit](https://support.medal.tv/support/solutions/articles/48001266676), [Medal vs Premium](https://blog.medal.tv/posts/medal-vs-medal-premium-benefits-and-features), [NVIDIA App AV1](https://www.nvidia.com/en-gb/geforce/news/nvidia-app-beta-update-av1-performance-tuning), [NVIDIA App](https://www.nvidia.com/en-us/software/nvidia-app/), [AMD Record & Stream](https://www.amd.com/en/products/software/adrenalin/video-streaming.html), [AMD release notes 26.8.1](https://amd.com/en/resources/support-articles/release-notes/RN-RAD-WIN-26-8-1.html), [Medal vodoznaky](https://support.medal.tv/support/solutions/articles/48001170040), [Medal stopy zvuku](https://support.medal.tv/support/solutions/articles/48001220541-multi-track-recording), [Medal autoclipping](https://support.medal.tv/support/solutions/articles/48000971430-supported-games), [Medal mod Trophy (struktura aplikace)](https://github.com/davidcralph/trophy), [SteelSeries Moments](https://steelseries.com/moments), [SteelSeries CRF](https://support.steelseries.com/hc/en-us/articles/360052042551-What-is-CRF-encoding), [Rocket League Stats API](https://www.rocketleague.com/en/developer/stats-api), [Medal: RAM](https://medal.tv/learn/low-cpu-game-recording), [TechPowerUp: NVIDIA App v1.0](https://www.techpowerup.com/review/nvidia-app-v1-0/4.html), [TechSpot: výkon NVIDIA App](https://www.techspot.com/review/3140-nvidia-app-performance/), [TechPowerUp: SteelSeries GG](https://techpowerup.com/review/steelseries-prime/6.html), [Mambasnake: srovnání softwaru](https://mambasnake.com/blogs/comparisons/mouse-software-bloatware-performance-impact-analysis).

## 10. Oddělený experiment

- Větev `capture`. Recorder je samostatný crate a exe v `client/capture/`, stávající `daemon/` a `ui/` se zatím nemění. Aplikace s recorderem vzniká jako oddělený klient „Clipshare Next“ v `client/next/` a dnešní klient jednou nahradí (viz 15).
- První krok je zkušební recorder bez okna: obraz, zvuk, buffer, zkratka, uložení MP4. Změří se RAM a FPS proti Medalu a NVIDIA ve stejné hře, podle toho se rozhodne, jestli pokračovat.
- Když grafika neumí AV1, použije se HEVC, pak H.264. Když neumí HW kódování vůbec, recorder se nezapne a řekne proč.
- **Lokální databáze: SQLite** (`%LOCALAPPDATA%\Clipshare\clips.db`, `rusqlite` s přibaleným SQLite, režim WAL). Fronta je dnes `queue.json`, který se při každé změně zapisuje celý a zapisovat do něj smí jen daemon. S recorderem přibude další proces, který klipy ukládá, a k tomu party klipy, originály po ořezu a víc part.
  - U klipu navíc: server (parta), kdo ho spustil, čas uložení, stav potvrzení, cesta k originálu. Verze schématu v `PRAGMA user_version`.
  - Zapisuje se jen při změně, takže v klidu nic neběží (pravidlo 1). Dopad na velikost exe a RAM daemonu změřit.
  - Nastavení zůstává v `config.json`, přihlášení v Credential Manageru. Do databáze nepatří klíč relace ani video.
  - Experiment má vlastní databázi a `queue.json` současného klienta nečte. Při spojení aplikací se fronta jednou převede a původní soubor zůstane jako záloha.
- Daemon dnes hledá hru, až když se objeví nový klip (`game::detect`). Recorder nahrává pořád, ale o hře potřebuje vědět průběžně, aby ji mohl připsat ke klipu (autoupload, stejná hra u party clipu), bez pollingu (`SetWinEventHook` na změnu okna v popředí + seznam her).
- **Co je hra:** jen hry ze seznamu Discordu a ručně přidané, nehádá se podle okna v popředí. Postup a ovládání jsou v 14.

## 11. První spuštění a víc part

Pořadí: zkušební klip → „Má tvoje parta Clipshare?“ → hotovo. Aplikace funguje celá i bez účtu.

1. **Ne, klipuju sám:** konec nastavení. Partu jde připojit kdykoli později.
2. **Ano:** uživatel vloží adresu od admina. Pole je prázdné, `api.clipshare.tech` je v něm jen jako šedý příklad. Klient doplní `https://`, zkusí `/health` na zadané adrese a pak na `api.<adresa>`, takže je jedno, jestli dostal adresu webu, nebo API.
3. Přihlášení přes Discord jako dnes (pravidlo 11).
4. Admin uživatele ještě nepřidal (`not_allowed`): klient ukáže jeho Discord ID ke zkopírování a „Zkusit znovu“. Klipovat jde dál.

**Klient není prohlížeč knihovny (návrh).** Ukazuje jen vlastní klipy z tohoto počítače: zkrátit, pojmenovat, poslat. Klipy celé party, hledání a multi-POV zůstávají na webu, klient na ně má tlačítko „Klipy celé party“, které otevře web v samostatném okně aplikace se stejným přihlášením (ověřit, okno nesmí mít přístup k příkazům Tauri). Staré klipy z Medalu nenabízí. Sledování složek NVIDIA, Medal a SteelSeries po spojení aplikací zůstane jako volba „Čím klipuješ“ i AMD Adrenalin, party clip ale umí jen vlastní recorder.

**Víc part = přepínání účtů jako na Instagramu.** Aktivní je vždy jedna parta: její klipy jsou vidět, do ní se posílá a od ní chodí žádosti o party clip. Nenahrané klipy jsou lokální a vidět pod každou partou. Kdo zapomene přepnout, nic cizí partě neprozradí: automatický upload dál platí jen pro klipy z voicu té party (pravidlo 7), ostatní počkají. V UI se píše „parta“, ne „instance“.

Dnes je v `config.json` jedna `api_base` a fronta o serveru neví. Víc part potřebuje seznam účtů v nastavení a server uložený u každého klipu; přihlášení (`creds.rs`) už je pro každý server zvlášť.

### Potřebné změny v backendu (dělá autor)
- `/callback` při `not_allowed` u desktop klienta: místo přesměrování na web poslat na `127.0.0.1:<port>` formulář s `error`, `discord_uid` a `state`. Dnes backend odmítne hned a hlášku ukáže web, ale aplikace se to nedozví a čeká do `LOGIN_TIMEOUT` (300 s, `daemon/src/pipeline.rs`).
- `GET /health` vrátí navíc `name` (jméno party). Bez něj klient ukáže jen adresu.

## 12. Soukromí a potvrzení před nahráním

Rozhodnutí autora: potvrzení platí jen pro společné klipy, jinak rozhoduje nastavení soukromí. Vlastní klip, ve kterém byla vidět plocha, výchozí nastavení nezdržuje, ptát se jde zapnout. Podoba níže je návrh.

Recorder bere celou obrazovku. V klipu tak může být soukromá zpráva, e-mail nebo druhé okno, a to i u klipu, který si uživatel uložil sám. Proto platí čtyři zásady:

1. **Nic neodejde z počítače, dokud uživatel nezvolí co a komu.** Bez připojené party neodejde nic.
2. **U každého klipu je vidět, kdo ho uvidí**, dřív než se pošle.
3. **Čas nikdy nerozhodne za uživatele.** Klip, který čeká, se sám nenahraje ani za týden.
4. **Uživatel má poslední slovo.** Co se nahrává samo, jde vypnout, a co už odešlo, jde stáhnout zpět.

### Co se s klipem stane

| Klip | Výchozí | Jde změnit na |
|---|---|---|
| Vlastní ze hry, ve voicu s partou | nahraje se po hře (pravidlo 7) | Zeptat se / Nechat u mě |
| Vlastní ze hry, bez party ve voicu | zůstane jen u mě (pravidlo 7) | nic, pošle se ručně |
| Vlastní ze hry, ve voicu, a byla vidět plocha | nahraje se po hře jako ostatní | Zeptat se, když byla vidět plocha |
| Vlastní mimo hru (plocha, Discord), ve voicu s partou | nahraje se po hře, když je ho hoden (viz 15) | zapnout „Samo posílat jen klipy ze hry“ |
| **Společný** (spustil ho někdo jiný) | **počká na potvrzení** | Nahrát hned / Neukládat vůbec |
| Společný při volbě „Nahrát hned“, a byla vidět plocha | nahraje se hned | Zeptat se, když byla vidět plocha |

**Pojistka na plochu (ve výchozím stavu vypnutá).** Recorder dostává od Windows událost při každé změně okna v popředí (`SetWinEventHook`, žádný polling). Když během záběru nebyla v popředí hra, klip se označí „byla vidět i plocha“. Značka se ukazuje vždycky, na nahrání má vliv, jen když uživatel zapne „Zeptat se, když byla vidět plocha“. Chytí to Alt+Tab, nejčastější nehodu. Nechytí overlay Discordu, vyskakující oznámení ani okno vedle hry v okně, a vysvětlivka u přepínače to řekne.

**Společné klipy mimo hru.** Komu zrovna neběží hra, tomu se klip na cizí žádost neuloží, ani při volbě „V jakékoli hře“. Povolit to jde zvlášť („I když nehraju“) a takový klip vždycky čeká na potvrzení.

### Nastavení
Skupina „Soukromí“, platí pro vybranou partu. Každé partě člověk věří jinak.

- **Moje klipy z hraní s partou:** Nahrát po hře / Zeptat se mě / Nechat u mě
- **Když klipne někdo jiný:** Uložit a zeptat se mě / Uložit a nahrát hned / Neukládat
- **Samo posílat jen klipy ze hry:** přepínač, výchozí vypnuto (autor 2026-12-19). Vysvětlivka: „Klipy z plochy nebo z Discordu pak pošleš jen ručně.“
- **Partě poslat posledních:** 10 / 20 / 30 s / celý klip, výchozí 20 s (návrh). Platí pro autoupload vlastních i společných klipů, viz níže.
- **Zeptat se, když byla vidět plocha:** přepínač, výchozí vypnuto. Platí pro všechny klipy, které se jinak nahrají samy. Vysvětlivka: „Třeba když během klipu přepneš na jiné okno. Oznámení a Discord přes hru nepoznáme.“

Pod každou volbou je jedna věta, co se stane, například „Nahraje se sám i s tím, co zrovna bylo na obrazovce.“ U společných klipů zůstává zvlášť volba, v jakých hrách se ukládají (viz 6).

Po připojení party se aplikace zeptá jen jednou: „Klipy z hraní s touhle partou se po hře nahrají samy. Chceš je radši nejdřív vidět?“ **Nahrávat samy** / **Nejdřív se zeptat**. Nic dalšího při prvním spuštění neřeší.

### Délka klipu a délka pro autoupload
Rozhodnutí autora 2026-12-17: klávesa uloží vždycky plnou délku klipu (třeba 60 s) a ta zůstane v počítači. Autoupload nahraje jen posledních N sekund (třeba 20 s, stejně jako party clip). Podoba je návrh:
- **Dvě nastavení pod sebou:** „Délka klipu“ (15 s / 30 s / 1 min / 2 min, kolik se uloží do počítače) a „Partě poslat posledních“ (10 / 20 / 30 s / celý klip). Druhé nemůže být delší než první; když uživatel zkrátí délku klipu, zkrátí se i ono.
- **Pozor na slovo „nahrát“:** česky znamená nahrávat obraz i nahrát na server. Aplikace proto o uploadu píše „poslat partě“ nebo „nahrát partě“, nikdy holé „nahrávat“, a o záznamu „ukládat“.
- **Řez je přesný a bez dat navíc:** klip z recorderu se před nahráním stejně převádí (viz Obraz v 4), takže převod rovnou začne na `konec − N` (`-ss` před vstupem, s přeenkódováním). Na server nejde nic z odříznuté části (viz Ořez v 6). `clipped_at` zůstává konec klipu.
- **Ruční poslání** pošle to, co je v editoru vybrané. Editor u klipu, který ještě neodešel, předvybere posledních N sekund, takže ruční a automatické poslání dopadne stejně. Uživatel výběr může roztáhnout na celý klip.
- **Originál zůstává celý v počítači.** U společných klipů se počítá do limitu místa (viz 6).
- Platí i pro party clip: uloží se plná vlastní délka, partě se nahraje posledních N sekund (samo, nebo po potvrzení podle nastavení „Když klipne někdo jiný“).

### Potvrzení
Ve hře se neptá na nic. Po hře přijde jedno oznámení: „3 klipy nahrané, 2 čekají na tebe“.

**Sekce „Čeká na tebe“** je nad ostatními klipy. Každý klip říká důvod: „Klipnul Kuba“, „Byla vidět i plocha“, nebo „Chceš se ptát“.

**Detail klipu:**
- přehraje se sám a **na časové ose jsou označená místa, kde nebyla vidět hra**. Uživatel nemusí hledat, skočí rovnou na ně.
- Když je takové místo na kraji, nabídne se rovnou ořez: „Odříznout prvních 8 s, kde je plocha“.
- Nad tlačítky stojí, kdo klip uvidí: „Uvidí ho parta Noční směna.“
- Tlačítka: **Nahrát partě** (po ořezu „Nahrát jen 22 s“) / **Nechat jen u mě** / **Smazat**.
- Volba „Nahrát bez zvuku“, protože v jedné stopě nejde mikrofon dodatečně oddělit. S oddělenými stopami ji nahradí jejich výběr.

**Víc klipů najednou:** „Nahrát všechny (4)“ se ukáže až od tří čekajících. Když je v některých vidět plocha, tlačítko to řekne: „Ve 2 z nich je vidět plocha“.

**Klip, který čeká, se může smazat jen podle limitu** pro společné klipy (viz 6). Den předtím to souhrnné oznámení řekne: „2 čekající klipy se zítra smažou“. Vlastní klipy se nesmažou nikdy.

### Co odejde a co zůstane
- Na server jde jen potvrzená část videa, název, čas, délka a náhled z ořezaného souboru. Pravidla ořezu jsou v 6.
- **Značky „byla vidět plocha“ a názvy oken zůstávají v počítači.** Názvy oken se neukládají vůbec, jen jestli v popředí byla hra.
- Partě se neukazuje, že někdo společný klip nepotvrdil. Ostatní vidí jen pohledy, které existují, takže nikdo nemusí nic vysvětlovat.
- Buffer je obsah obrazovky. Leží jen v dočasné složce uživatele, smaže se při pozastavení, při konci aplikace i po pádu recorderu (Windows soubory smaže samy). Mimo hru drží jen délku klipu, ne 10–15 minut pro prodloužení zpětně.

### Když se to stejně povede špatně
U nahraného klipu je „Stáhnout zpět“: smaže ho z webu (`DELETE /api/clip/delete`) a nechá u uživatele. Aplikace přizná, že kdo si klip mezitím stáhl, ten ho má.

### Potřebné změny v backendu (dělá autor)
- **Klip musí jít založit rovnou jako soukromý.** `/api/upload/complete` ho dnes vytvoří s `can_be_public: true` a klient to mění až dalším voláním `/api/clip/edit`. Když mezi nimi spadne spojení, zůstane veřejný. Stačí nepovinný parametr `can_be_public` u `complete`.
- Soukromý neznamená „jen pro mě“: podle `API.md` může každý přihlášený přehrát i upravit jakýkoliv klip. Aplikace proto musí psát „uvidí ho parta“, nikdy „soukromý klip“.

### Co se mění v pravidlech klienta
Pravidlo 7 (autoupload) dostane výjimky: volbu „Moje klipy z hraní s partou“, volbu „Samo posílat jen klipy ze hry“, délku pro autoupload a volitelnou pojistku na plochu. Pravidlo 1 (nulová zátěž v klidu) se mění na nízkou zátěž, protože recorder běží pořád (nové znění v 3). Zapsat do `CLAUDE.md` až při spojení aplikací.

## 13. Zkušební recorder: co je změřené

Měřeno 2026-12-16 na jednom počítači: RTX 3050, Ryzen 5 5500, Windows 11 (26300), monitor 1920×1200 na 74 Hz. Záznam HEVC 15 Mbit/s, 60 FPS, buffer 30 s. **Na ploše, s testovacím videem a s programem, který vytěžuje grafiku jako hra.** Ve skutečné hře (CS2) je ověřená plynulost klipu a FPS proti NVIDIA Instant Replay.

| Změřeno | Výsledek |
|---|---|
| RAM recorderu (private working set) | 44 MB na klidné ploše, 47,5 MB po 8 minutách pohybu (po 4 minutách už nerostla) |
| Celý working set / commit | 89–93 MB / 109–113 MB |
| Paměť grafiky | 51–60 MB |
| CPU | 1,1 % jednoho jádra na klidné ploše, 4,8 % při pohybu v malém okně, asi 9 % při videu přes celou obrazovku (0,7 % celého procesoru) |
| Grafika | enkodér asi 8,5 %, ostatní jednotky 1,5 % |
| Zápis na disk | asi 2 MB/s při 15 Mbit/s, tedy kolem 7 GB za hodinu |
| Datový tok | 15,0 Mbit/s při pohybu přes celou obrazovku, 0,5 Mbit/s na klidné ploše |
| Snímky | 60 z 60 v naprosté většině sekund, u zdroje se 75, 300 i ~116 FPS při plné grafice. Výpadky jsou hlavně při zapnutí a vypnutí „hry“. CS2: 59,7 FPS za 12 minut, ve dvou 30s klipech chybí po jednom snímku (před opravou 50 FPS) |
| **CS2 proti NVIDIA** (benchmark mapa, bez limitu FPS, obojí 1920×1200, 60 FPS, 15 Mbit/s) | Na stejném úseku trasy měla hra s NVIDIA o 4–7 % nižší průměr (3 dvojice měření se shodným průběhem FPS) a stejné 1% low (−1 až +5 %). Clipshare tedy není horší. Že je lepší, z toho tvrdit nejde: NVIDIA se měřila až po Clipshare (teplejší počítač) a ve dvou jejích měřeních se ukládal klip. CapFrameX, data v `Dokumenty\CapFrameX\Captures` u autora, 2026-12-17 |
| Klip z CS2 benchmarku | Clipshare 60 z 60 snímků v každé sekundě, NVIDIA 59–60. NVIDIA kóduje H.264, Clipshare HEVC, při stejném toku tedy Clipshare uloží lepší obraz (odhad podle kodeku, obraz se neporovnával) |
| FPS hry při plné grafice, klip 60 FPS | 294 → 277 (−6 %), 122 → 116 (−5 %) |
| FPS hry při plné grafice, klip 30 FPS | 294 → 285 (−3 %), 122 → 118 (−3 %) |
| Uložení klipu | 0,2–0,3 s, soubor 56–59 MB |
| Délka klipu | 30,0–30,9 s: začíná na klíčovém snímku, takže je až o 1 s delší, nikdy kratší |
| Zvuk proti obrazu | zvuk průměrně o 26 ms napřed (14–43 ms), po celý klip se to nerozchází. Testovací bliknutí se na obrazovku dostane až s dalším obnovením, takže část z toho nedělá recorder. |
| Přehrání | Chromium: 60 FPS, 0 zahozených, přetáčení a konec v pořádku. ffmpeg dekóduje všechny klipy bez chyby. |

**Cíl do 100 MB RAM je splněný** pro samotný recorder bez okna a daemonu.

**Neověřené, nejde na tomhle počítači nebo to musí udělat autor:**
- Chování při plně vytížené grafice (může dostávat méně času a ztrácet snímky).
- AV1: RTX 3050 ho neumí, kód prošel jen testem na uměle složených datech. AMD a Intel také nezkoušené.
- Obnovení po změně rozlišení, resetu ovladače, uspání a po přepnutí sluchátek. Kód na to je, vyzkoušené to není.
- Že je v záznamu slyšet hlas: mikrofon se otevřel a dodával signál, v místnosti ale bylo ticho.

**Co z toho plyne pro návrh:**
- **F8 koliduje s NVIDIA.** Na autorově počítači ji má Instant Replay. Recorder proto sám vezme F9 nebo F7 a řekne to, stejně jako demo u Medalu.
  - **Jak se to pozná:** klávesu si program ve Windows registruje (`RegisterHotKey`) a druhému programu systém registraci odmítne. **Kdo ji drží, Windows neřeknou.** NVIDIA šla poznat až z jejího nastavení v registru (`NVSPCAPS`, `DVRHKey0`).
  - **Co se nepozná:** program, který klávesy jen odposlouchává a neregistruje. Pak jeden stisk uloží klip v obou.
  - **Návrh:** když registrace selže, podívat se do nastavení známých programů (NVIDIA, Medal, AMD, SteelSeries; kromě NVIDIA ověřit, kde ho mají). Když se klávesa najde, napsat jméno: „F8 používá NVIDIA“. Jinak jen „F8 používá jiný program“, nikdy nehádat.
  - Stejná kontrola při změně klávesy v nastavení, hned při zmáčknutí: „F8 používá NVIDIA. Vyber jinou, nebo ji tam vypni.“
- **Windows Graphics Capture dává ve výchozím stavu nejvýš jeden snímek za 16,7 ms.** Na 74Hz monitoru tím vynechá každý druhý (37 FPS). Mění to `MinUpdateInterval`, který mají jen novější Windows 11; starší sestavení ověřit.
- **`MinUpdateInterval` nad 1 ms je past.** S 8 ms klesal záznam hry se 75 FPS náhodně na ~50 FPS, i když byla grafika volná (takhle dopadl klip z CS2). Recorder proto bere všechny snímky a kopírování brzdí sám: Windows kopírují, jen když mají volný buffer, a ten se vrací nejvýš jednou za 8 ms. Hra s 300 FPS tak neznamená 300 kopií za sekundu.
- **Vyšší priorita recorderu na grafice (`SetGPUThreadPriority`) nic nezměnila**, ani plynulost, ani FPS hry. Proto tam není.
- **Časy snímků musí ležet na přesné mřížce 1/60 s**, jinak `ffmpeg` při převodu po hře některé zahodí (v testu 4 z 1 852). Klidná obrazovka se zapisuje jen jednou za sekundu, proto je soubor malý.
- **Výběr enkodéru musí zakódovat skutečný snímek.** Seznam enkodérů ve Windows nestačí, ovladač může hlásit i to, co karta neumí.
- **Disk, nebo RAM pro buffer:** 7 GB za hodinu je při 4 hodinách denně asi 10 TB za rok. Na běžném SSD v pořádku, na malém starším je to znát. 30 s v RAM by stálo asi 56 MB navíc a cíl 100 MB by byl těsný. Doporučení: nechat disk.
- **HDR zatím ne:** recorder nahrává v 8bitovém SDR. Na monitoru se zapnutým HDR budou barvy špatně.
- **Hluboké pípnutí při neúspěchu je zrušené** (2026-12-17): zkušební recorder pípá jen po uložení.
- Texty recorderu jsou zatím česky přímo v kódu. Při spojení s klientem patří do `lang/` (pravidlo 15).

## 14. Hry: co se počítá jako hra

Rozhodnutí autora: jen hry ze seznamu Discordu a ručně přidané, uživatel může obojí upravit a musí rozumět, proč se co děje. Od 2026-12-17 se nahrává vždycky, takže hra už nerozhoduje o nahrávání obrazovky, jen o autouploadu („Samo posílat jen klipy ze hry“) a o stejné hře u party clipu. Podoba je návrh, klikací verze je v demu (Nastavení → Hry).

### Proč nestačí, že program běží
Seznam Discordu zná hru jen podle jména programu, třeba `robloxplayerbeta.exe`. Roblox se ale umí spouštět s Windows a čekat na pozadí. Kdo by koukal jen na běžící procesy, počítal by mu celý den jako hru a klipy z plochy by se nahrávaly samy. Dnešní klient tohle dělá u nahrávání po hře: vezme první běžící program ze seznamu a čeká, až skončí (`game::detect`, `known_games`).

**Hra začíná, když jsou splněné obě podmínky:**
1. program je v seznamu her a uživatel ho neodebral,
2. **aspoň jednou se jeho okno dostalo do popředí** (`SetWinEventHook`, `EVENT_SYSTEM_FOREGROUND`, žádný polling).

Není to hádání podle okna v popředí: program mimo seznam se jako hra nepočítá nikdy.

**Hra končí, když** skončí proces, nebo když zmizí jeho poslední viditelné okno a do 10 s se neobjeví nové. Druhá podmínka je nutná právě kvůli Robloxu, jehož proces po zavření okna může běžet dál. Minimalizované okno se počítá jako otevřené, takže Alt+Tab hru neukončí. 10 s je kvůli launcherům a přepnutí do celé obrazovky.

Ověřit u někoho, komu Roblox na pozadí opravdu běží: že tam nemá viditelné okno a jak se jmenuje jeho proces.

### Stránka Hry
Neukazuje všech 10 tisíc her ze seznamu, jen ty, které na tomhle počítači běžely nebo je uživatel přidal.

- **Nahoře stav právě teď**, s důvodem: „Valorant, hraješ“, „Roblox, běží jen na pozadí, nepočítá se“. Když nic neběží: „Teď neběží žádná hra“.
- **Moje hry:** ikona, jméno a odkud je („Ze seznamu Discordu“, „Přidáno ručně“ s cestou). Vedle tlačítko **Odebrat**.
- **Přidat hru:** nabídne otevřená okna s ikonou, takže stačí hru spustit a vybrat. Záloha je „Vybrat soubor“. Když program v seznamu už je, aplikace to řekne a nic nepřidá dvakrát.
- **Hledání** prochází celý seznam Discordu, aby šlo hru odebrat ještě dřív, než se poprvé spustí.
- **Odebrané:** nic se neztratí, u každé je **Vrátit**. Stejný princip jako odebrané klipy (pravidlo 13).
- **„Jak Clipshare pozná hru?“** jsou tři věty rozbalené na místě, ne odkaz na web.

**Rychlá oprava bez okna:** když běží hra, má nabídka v trayi „Hraješ Roblox“ a pod tím „Roblox není hra“. Od té chvíle se nepočítá jako hra, klipy z ní se samy nenahrají. Klipy uložené předtím zůstanou, jak byly.

### Jak se odebrání ukládá
- Odebírá se **celá hra podle jména**, ne jeden soubor. Jedna hra má v seznamu často víc programů, Roblox dva.
- Odebrané hry jsou zvlášť (`hidden_games`), takže je denní obnova seznamu z Discordu nevrátí.
- Pořadí: odebrané > přidané ručně > seznam Discordu. Když uživatel odebranou hru přidá ručně, vrátí se.
- Odebraná hra se **nepočítá jako hra:** klipy z ní jsou jako z plochy, nečeká se na její konec a nepočítá se ani jako „stejná hra“ u společných klipů.
- **Tag hry:** tagy navrhuje backend podle Discordu a ten může Roblox na pozadí hlásit dál. Klient proto tag odebrané hry nepřidá.

### Co se mění u dnešního klienta
Na Roblox na pozadí narazí i dnešní klient: čekal by na konec programu, který nekončí, a klipy by se samy nenahrály. Opravu (podmínka s oknem a `hidden_games`) je rozumné udělat v něm hned, ne až při spojení aplikací. Mění to pravidlo 10.

## 15. Aplikace s vestavěným recorderem

Odsouhlaseno autorem 2026-12-19 (vlastní proces, oddělený klient, rozsah milníku 1). Zkušební recorder prošel testy (viz 13), teď z něj má být skutečná aplikace.

### Recorder: vlastní proces vedle daemonu
- **`clipshare-capture.exe` zůstane samostatný proces**, bez okna a bez konzole. Daemon ho spustí hned po startu, drží ho v Job objektu (skončí s daemonem) a po pádu ho spustí znovu s rostoucí pauzou. Na pád čeká přes `RegisterWaitForSingleObject` na handle procesu, ne pollingem.
- **Proč ne vlákno v daemonu:**
  - Pád ovladače grafiky nebo enkodéru shodí jen recorder. Tray, fronta a rozjetý upload běží dál.
  - Po „Pozastavit nahrávání“ daemon proces ukončí a Windows vrátí všech ~45 MB, i paměť ovladače grafiky. V jednom procesu by DLL ovladače zůstaly nahrané.
  - Daemon zůstane na `windows-sys` a `opt-level = "z"` (2–4 MB), recorder má svůj crate s WinRT (`windows`).
  - Navíc to stojí asi 1–2 MB za druhý proces.
- **Spojení: řádky JSON přes stdin a stdout recorderu** (anonymní roury, čtení v blokujícím vlákně, takže žádný polling).
  - daemon → recorder: `settings` (klávesa, délka, kvalita, FPS, mikrofon, zvuk, složka), `save {end}` (později party clip), `quit`. Když se stdin zavře, recorder skončí.
  - recorder → daemon: `ready {codec, encoder, key}`, `saved {path, start_ms, end_ms}`, `skipped {reason}` (klip se neuložil, pípnutí nebude), `error {reason}` (klávesu drží jiný program, grafika neumí HW kódování…). Texty skládá daemon z `lang/` (pravidlo 15), recorder posílá jen kódy.
- **Recorder nedělá síť, hry ani frontu.** Zachytí obraz a zvuk, drží buffer, hlídá klávesu, uloží MP4, pípne. Všechno ostatní je v daemonu, který to dnes už umí.

### Oddělený experimentální klient
Rozhodnutí autora 2026-12-19: **nový klient vzniká odděleně od dnešního**, dokud ho nenahradí. Musí umět všechno co dnešní klient (sledování složek NVIDIA a dalších, fronta, přihlášení, převod, upload, okno) a navíc vlastní nahrávání.
- **Kopie dnešního klienta v `client/next/`** (`next/daemon`, `next/ui`, `next/lang`), stav z 2026-12-19 včetně rozpracované 0.1.1. Opravy, které potom dostane dnešní klient, se do nového přenášejí ručně.
- **Běží vedle dnešního a nic mu nerozbije:** vlastní exe (`clipshare-next.exe`, `clipshare-next-ui.exe`), vlastní nastavení a fronta (`%APPDATA%\Clipshare Next`, `%LOCALAPPDATA%\Clipshare Next`), vlastní záznam v Credential Manageru, mutexy, třídy oken a hodnota autostartu.
- **Recorder je nový zdroj klipů:** „Čím klipuješ: Clipshare“ vedle NVIDIA, Medal, SteelSeries a AMD. Vybírá ho uživatel při prvním spuštění, do té doby se nic nenahrává. Klip z recorderu jde rovnou do fronty (zpráva `saved`), složku daemon nesleduje, `clipped_at` je přesný konec klipu.
- **Od fronty dál se nic nemění:** autotag, převod do AV1, upload po hře, souhrnné oznámení.
- **Okno zůstává na požádání** (pravidlo 2). Nová knihovna podle dema (`capture.html`) přijde až později a musí se sladit s přepracovanou frontou (`prototype/fronta.html`, jiná session).

### Kdy se klip pošle sám
Rozhodnutí autora 2026-12-19. Klip se pošle partě sám, když:
1. autoupload je zapnutý (a není pozastavený),
2. uživatel byl během klipu ve voicu **s někým dalším** (sám ve voicu nestačí),
3. a měl s ostatními něco společného: **aspoň chvíli nebyl ohlušený** (deafen; jen ztlumený mikrofon nevadí, poslouchal), **nebo hrál stejnou hru** jako někdo ve stejném kanálu,
4. a když je zapnuté „Samo posílat jen klipy ze hry“ (výchozí vypnuto), běžela při klipu hra.

Jinak klip zůstane v ruční frontě. Pravidlo 7 se tím zpřísňuje: dnes stačí, že autor byl ve voicu.

**Do změny backendu klient odhaduje podle tagů:** `/api/autotag` vrátí aspoň dva tagy kategorie `members` (autor a někdo další), tak se klip pošle. Odhad se plete ve dvou případech, protože `pick_people` v `backend/autotag.py` vybírá lidi podle hry autora a mikrofonu ostatních:
- autor hraje hru, nikdo jiný ji nehraje, ale povídají si: tagy obsahují jen autora, klip se nepošle (podle pravidla by měl),
- autor je celý klip ohlušený a nehraje, ostatní mluví: tagy obsahují ostatní, klip se pošle (podle pravidla by neměl).

**Potřebná změna backendu (dělá autor):** `/api/autotag` vrátí vedle `tags` ještě objekt `voice`, spočítaný ze stejných úseků (`segments`) jako tagy:

```json
{ "tags": [ ... ], "voice": { "with_others": true, "listening": true, "same_game": false } }
```

- `with_others`: v některém úseku, kdy byl autor ve voicu, byl ve stejném kanálu ještě někdo.
- `listening`: v některém takovém úseku byl ve stejném kanálu ještě někdo a autor nebyl ohlušený (`deafened` z reportu bota je `false`).
- `same_game`: v některém takovém úseku hrál někdo jiný ve stejném kanálu hru, kterou autor v tom úseku hrál (`same_game`, ignorované hry se nepočítají).
- Autor nebyl ve voicu vůbec: všechno `false`.

V kódu stačí rozšířit smyčku ve `find_people` (má autora i lidi ve stejném kanálu po úsecích) a výsledek přidat do odpovědi. Klient pak pošle klip, když `with_others && (listening || same_game)`. Když `voice` v odpovědi chybí (starší backend), použije odhad podle tagů.

### Milník 1: Clipshare Next nahrává sám
Rozsah odsouhlasil autor 2026-12-19 (varianta se zvuky a posledními N sekundami). Co uživatel uvidí a co jde vyzkoušet:
1. Po startu běží daemon a recorder. Ikona v trayi má červenou tečku a v nabídce je „Nahrávám obrazovku“ a „Pozastavit nahrávání“ (30 min / 1 h / do zapnutí). Pozastavení ukončí recorder a buffer zmizí.
2. Klávesa (F8, když je obsazená, pak F9 nebo F7) uloží klip do `Videa\Clipshare`, pípne a klip se objeví ve frontě okna. Neúspěch nepípá, důvod je v okně.
3. **Autoupload, jen když je klip hoden** (viz níže). S volbou „Samo posílat jen klipy ze hry“ navíc jen klipy, při kterých běžela hra.
4. V okně je nastavení „Nahrávání“: klávesa (s kontrolou, jestli ji nedrží jiný program), délka klipu, plynulý klip / FPS ve hře, mikrofon, zvuk po uložení: výběr z několika zvuků, vlastní zvuk do 5 s, vypnuto.
5. **Partě se pošle jen posledních N sekund** (výchozí 20 s), celý klip zůstane v počítači. Řez je v převodu, editor u neposlaného klipu předvybere posledních N s.
6. Pád recorderu: daemon ho spustí znovu a v okně je vidět, že se to stalo.
7. Všechny texty v `lang/cs.json` a `lang/en.json`.

Do milníku 1 nepatří: stránka Hry, party clip, nová knihovna, SQLite, Win10 (DDA). Měřit: RAM daemonu a recorderu po 2 hodinách hraní, FPS proti NVIDIA jako v 13.

**Stav 2026-12-19:** body 1–5 a 7 jsou hotové a vyzkoušené naživo (start a restart recorderu po pádu za 2 s, nastavení, pauza a obnovení přes okno, F9 → klip ve frontě bez hry s předvybranými posledními N s, řez kopií i převodem do AV1 na přesnou délku). Z bodu 6 chybí jen zpráva v okně, že se recorder restartoval (chybu, kvůli které nejde spustit, okno ukáže). Neověřené: odeslání na server (Next má vlastní přihlášení, zkouška proběhla bez něj) a okno po přihlášení (karta „Nahrávání“ ověřená v prohlížeči se skutečným stavem daemonu). Jak to je v kódu:
- Daemon (`next/daemon/src/recorder.rs`, `main.rs`): zdroj `Clipshare` nesleduje složku. Klip z recorderu jde rovnou do fronty s příznakem `cut` (posílá se jen ořez) a `no_game` (neběžela hra ze seznamu, bez hádání podle okna v popředí). Stav recorderu zapisuje do `%LOCALAPPDATA%\Clipshare Next\recorder.json` pro okno.
- Rozhodnutí (`pipeline::decide`): s polem `voice` z backendu přesně podle pravidla výše, bez něj odhad podle aspoň 2 tagů `members`. Nové stavy `ManualAlone` a `ManualNoGame`.
- Řez (`transcode::convert` s rozsahem, `transcode::cut_copy` bez převodu): na server jde jen ořez, `start_time` je pak 0. Když řez selže, jde celý klip s ořezem na serveru.
- Okno: povely `play_sound` (recorder `--play-sound`) a `own_sound` (`--probe-sound`, kopie do `sounds\`).

### Okno po prvním zkoušení
Zpětná vazba autora 2026-12-19, hotovo tentýž den:
- **Uživatel vidí všude jen „Clipshare“** a logo Clipshare. „Clipshare Next“ zůstává jen v technických názvech (exe, složky, Credential Manager, autostart), aby oba klienti běželi vedle sebe.
- **První spuštění:** výběr programu (Clipshare velký, ostatní malé ikony bez cest), přihlášení, klávesa. Žádný dlouhý popis, co aplikace dělá, jen věta „Záznam zůstává u tebe, odejde jen klip, který uložíš.“ U party clipu je „Brzy“, dokud není hotový.
- **Nastavení = dlaždice s velkými ikonami** a tím, co je zrovna nastavené. Po kliknutí se otevře jeden panel, Esc nebo šipka vrací zpět. Nahoře je stav nahrávání a pozastavení. Nové nastavení patří do existujícího panelu, ne do dlouhého seznamu.
- **Posuvníky:** délka klipu (kroky 15 s až 5 min), hlasitost, začátek úseku pro partu na pruhu klipu. Hodnota se uloží až po puštění.
- **Klávesa pro klip:** okno ukazuje klávesy tak, jak je uživatel mačká, a hned řekne, jestli je zkratka volná. Recorder po tu dobu svou klávesu pustí (`release`), jinak by okno stisk nevidělo a uložil by se klip. Když okno spadne, daemon mu ji po 2 minutách vrátí. Samotné písmeno, číslice, šipka a mezerník nejdou (hra a psaní), zkratky s klávesou Windows taky ne.
- **Změny bez restartu recorderu:** klávesa (`key <zkratka>`) a zvuk (`sound <hlasitost> <zvuk>`) se mění za běhu, délka pro partu a „jen klipy ze hry“ se recorderu netýkají. Buffer se zahodí jen při změně délky, plynulosti nebo mikrofonu.

### Další milníky
2. **Hry:** hra průběžně podle 14 (podmínka s oknem, `hidden_games`, „Roblox není hra“ v trayi), stránka Hry.
3. **Party clip:** SSE v daemonu, `save {end}` do recorderu, potvrzení před nahráním. Potřebuje změny backendu od autora (viz 6).
4. **Nová knihovna podle dema:** „Čeká na tebe“, ořez před nahráním, stránka Hry, SQLite místo `queue.json`, víc part.
