# Vlastní nahrávání: návrh, rozhodnutí a skutečný stav

Dokument vznikal postupně od 2026-12-14 a **platí v něm nejnovější zápis**. Části 1 až 12 jsou původní návrh, část 13 měření prvního recorderu, část 14 pravidla pro hry a **část 15 skutečný stav** po verzích. Klient s vlastním nahráváním je hotový a od 2026-12-30 jediný. Klipovat jde dál i jiným programem (Medal, NVIDIA, SteelSeries, AMD). Party clip čeká na backend (viz 6).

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

- **Nahrává se celá obrazovka**, ne jen okno hry. Uživatel čeká, že se uloží to, co vidí, včetně Discordu. U více monitorů je výchozí hlavní, jiný jde vybrat v Nastavení → Kvalita.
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
- **Mění to pravidlo 1** (nulová zátěž v klidu): recorder je teď zátěž v klidu. Podle měření 44 MB RAM a 1 % jednoho jádra na klidné ploše, asi 0,5 Mbit/s zápisu na disk (viz 13). Nové znění pravidla 1: „**Nízká zátěž:** recorder do 100 MB RAM a kolem 1 % jednoho jádra na klidné ploše, ve hře nejvýš tolik FPS jako NVIDIA Instant Replay. Daemon s ikonou v trayi zvlášť 2–4 MB. HTTP klient a TLS vznikají jen při práci. Po pozastavení nahrávání platí 2–4 MB celkem.“ Do pravidel klienta až při spojení aplikací.
- První spuštění to řekne jednou větou: „Clipshare pořád nahrává poslední vteřiny obrazovky jen do tvého počítače. Klip vznikne, až zmáčkneš klávesu.“
- **Uspaný a zamčený počítač:** WGC zamčenou obrazovku nezachytí, recorder tedy nic nového nedostane. Po probuzení se obnoví podle událostí (viz Spolehlivost v 4). Ověřit.

## 4. Technická specifikace

### Obraz
| | Volba |
|---|---|
| Zachycení Win11 | Windows Graphics Capture `CreateForMonitor`, `IsBorderRequired = false` (bez žlutého rámečku) |
| Zachycení Win10 | DXGI Desktop Duplication (od Win8, bez rámečku) |
| Pipeline | Bez kopírování ve VRAM: textura → D3D11 Video Processor (RGB/HDR → NV12/P010) → enkodér |
| HDR | 10bit P010, HEVC Main10 / AV1 Main (zatím není, převádí se na SDR) |
| Enkodér | Media Foundation hardware MFT: AV1 → HEVC → H.264 podle GPU (AV1: RTX 40+, RX 7000+, Intel Arc) |
| Výchozí datový tok | **15 Mbit/s pro 1080p60** (AV1 a HEVC), stejně pro vlastní i party klipy. Návrh pro ostatní: 1440p60 25, 4K60 45, H.264 o třetinu víc (má horší kompresi a po hře se stejně převádí). Obraz ověřit na zkušebním recorderu v rychlé hře |
| Výchozí délka klipu | **30 s** v počítači, jedno nastavení pro vlastní i party klipy. Zvlášť **délka pro autoupload** (výchozí 20 s, návrh), viz 12 |
| Řízení datového toku | Peak-constrained VBR (průměr + maximum nastavitelné) |
| Klíčové snímky (GOP) | 1 s, kvůli ořezu bez přeenkódování a přesnému začátku klipu |
| Výstup | MP4 (fragmentovaný při zápisu, finalizovaný s `moov`, pravidlo 4) |

**Po hře se klip převede i z recorderu** na strop pro nahrání (10 Mbit/s do 1080p60, 12 Mbit/s pro víc, `prevod-videa.md`). Pravidlo „AV1/HEVC do 15 Mbit/s nepřevádět“ pro klipy z recorderu neplatí. Na disku zůstává originál v 15 Mbit/s, na web jde menší soubor, který se divákovi nezasekává (web má jen jednu kvalitu). Kdyby ztráta z druhého převodu byla vidět, zvážit nahrávání rovnou v 10–12 Mbit/s bez převodu; rozhodne měření na zkušebním recorderu.

### Zvuk
**Hotovo 2026-12-20 (krok 1 níž):** klip má hotový mix a vedle něj stopy **Hra, Discord, Ostatní programy a Mikrofon**. V editoru je pod přehrávačem „Namixovat“. Jak to funguje:
- **Stopy jsou vždycky v plné hlasitosti**, hlasitosti z nastavení jsou jen v mixu (a ve jménu stopy, např. `Microphone 40 %`). Stopa, ve které celý klip nic nehraje, se neuloží; když hraje jen jeden druh zvuku, zůstane jen mix.
- **Hru určuje daemon:** recorder mu při každém novém zvuku pošle seznam hrajících programů (`playing`) a dostane zpátky `game <pid>`. Žádné pravidelné dotazování. Bez známé hry je všechno kromě Discordu v „Ostatních“ (v okně se to jmenuje Počítač).
- **Zvuk se bere před hlasitostí Windows.** Dřívější zachytávání výstupu ji mělo v sobě (změřeno: hlasitost 42 % = jen 22 % signálu), takže hra byla v klipu proti mikrofonu moc potichu. Mix je teď „všechno kromě recorderu“, takže v něm není ani zvuk po uložení klipu. Starší Windows 10 bez zachytávání programů zůstávají u výstupu a mají jen stopy Počítač a Mikrofon.
- **Zvuk programu drží Windows jen 30 ms**, ať si recorder řekne o jakkoli velký buffer. Vybírá ho proto zvláštní vlákno, které Windows budí událostí. Předtím se polovina zvuku ztrácela; týkalo se to i Discordu s jinou hlasitostí.
- **Ticho nic nestojí:** kodér (10 MB paměti) vznikne, až je co slyšet, a po 10 s ticha zmizí. Do klipu se místo něj píše hotový tichý paket.
- **Nahrání a kopírování posílají jednu stopu:** původní mix, nebo nový podle posuvníků (`next/daemon/src/tracks.rs`, používá ho i okno). Stopy samotné počítač neopouštějí. Když klip se stopami nejde přepsat, nenahraje se vůbec.
- Nejvýš 8 ostatních programů najednou. Program, který hru spustil (Steam), se samostatně nenahrává, měl by hru v sobě; v mixu je.

| Změřeno (1920×1200, 60 FPS, HEVC NVIDIA, buffer 60 s) | `nova5` | se stopami |
|---|---|---|
| Ticho | 45 MB, 1–2 % jednoho jádra | 36 MB, 1–3 % jednoho jádra |
| Hra a další program hrají | 38 MB, 1–3 % jednoho jádra | 66 MB, 4 % jednoho jádra |

Paměť je ta ze Správce úloh. Každý další druh zvuku přidá asi 10 MB. Měřeno na ploše, ne ve hře.

**Stopy jsou volba, výchozí je vypnuto** (rozhodnutí autora 2026-12-20, `Recording.tracks`, recorder `--tracks` a příkaz `tracks on|off`). Bez nich recorder nahrává jen mix: 46 MB a 2–3 % jednoho jádra s výchozím nastavením (75 FPS, mikrofon, buffer 2 min, hrají dva programy), se stopami 74 MB a 4–5 %. Okno proto slibuje „asi 50 MB“. Přepnutí začne buffer znovu, aby klip neměl stopy jen v půlce.

**Přehrávače a Discord:** klip se stopami má jako první a jedinou zapnutou stopu hotový mix, takže ji přehrávače pustí samy. Nahraný ani zkopírovaný klip víc stop nikdy nemá.

**Původní návrh:**

| Režim | Co uživatel vidí | Co se ukládá |
|---|---|---|
| **Jedna stopa** (výchozí) | nic | 1 stopa |
| **(a) Mikrofon zvlášť** | dva posuvníky, Počítač a Mikrofon, které platí pro všechny klipy | společný mix + počítač + mikrofon |
| **(b) Hra, Discord, ostatní a mikrofon** (jen Win11) | čtyři posuvníky u klipu, každou stopu jde zeslabit, zesílit nebo vynechat z nahrání | společný mix + 4 stopy |

**Rozhodnutí autora 2026-12-19:** cílem je (b). Hudba na pozadí („ostatní z počítače“) má být oddělená od hry. Při nahrání jdou na web všechny stopy, autor nastaví výchozí hlasitost a divák si ji změní. Stopu jde před nahráním smazat. Čeká to na backend a přehrávač na webu, přesný popis je v `backend-zmeny.md`, bod 5. Pořadí:
1. recorder ukládá stopy do MP4 a editor má posuvníky (funguje i bez party, backend netřeba),
2. backend a web,
3. klient stopy posílá.

„Ostatní“ Windows neumí nahrát přímo: zachytávání jde omezit na jeden program, nebo jeden program vynechat, ne dva. Recorder proto nahraje zvlášť každý další program, který zrovna hraje (seznam má už dnes kvůli Discordu), a sečte je do jedné stopy. Zátěž se musí změřit. Když neví, co je hra, spadne všechno do „ostatní“.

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
| Hra a Discord zvlášť | ano | nejspíš ne, jedna stopa počítače (recorder to zkusí) |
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

**Stav 2026-12-23:** v okně je party clip „To Be Implemented“ a jeho klávesa je vypnutá, dokud ho neumí server.

**Stav 2026-12-19:** klávesa party clipu (výchozí Alt+F8) a jeho vlastní zvuk v klientu jsou. Zmáčknutí zatím uloží jen vlastní pohled, celý moment končící v T. Žádost partě čeká na backend (níže), potom se v daemonu doplní SSE a povel `save {end}` pro recorder.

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
| RAM při nahrávání | **36–66 MB** recorder na ploše (změřeno, viz 4 Zvuk), ve hře odhad 50–100 MB | 100–400 MB (údaj Medalu, nezávisle neměřeno) | ~150 MB aplikace + ~60 MB služby (TechPowerUp, v1.0), overlay „pár stovek MB“ (TechSpot) | údaj nenalezen | GG ~200–260 MB bez Moments (TechPowerUp); s Moments a Sonarem 849 MB (blog konkurenta) |
| RAM bez hry | **44–48 MB** (recorder běží pořád, viz 3), po pozastavení 2–4 MB | běží celá aplikace | služby NVIDIA běží stále | služby AMD běží stále | běží celé GG |
| AV1 | ano (HW) | ano | ano (RTX 40+), SDR i HDR | RDNA 3/4, hlášené chyby se synchronizací zvuku | neuvedeno (kódování CRF, kodek výrobce neuvádí) |
| HDR záznam | ano | ano | ano | slabé místo | neuvedeno |
| Zvukové stopy | hra / Discord / mikrofon | hra + mikrofon zvlášť (marketing uvádí i Discord) | hra + mikrofon | hra + mikrofon | neuvedeno |
| Autoclipping | CS2, Dota 2, LoL, Rocket League | 16 her podle [seznamu podpory](https://support.medal.tv/support/solutions/articles/48001152414-auto-event-detection-auto-clipping-supported-games-and-events) (5/2026), marketing „100+“ | Highlights jen ve hrách, které ho už mají; [SDK je „legacy“](https://developer.nvidia.com/highlights) a NVIDIA ho nerozvíjí | ne | asi 18 her podle webu SteelSeries |
| Sdílení odkazem | ano, jádro produktu | ano; free nižší kvalita (720p podle blogu, 1080p podle stránky Premium) a kratší klipy | ne | ne | ano (ve vlastní platformě) |
| Vodoznak / reklamy | ne / ne | free: vodoznak a outro u stahování, reklamy (odstraní jen Premium) | ne | ne | ne |
| **Party clip / multi-POV** | **ano** | ne | ne | ne | ne |
| **Integrace s Discord partou** | **ano (bot, autotag, Activity)** | částečně (sdílení) | ne | ne | ne |
| Open-source, vlastní server | ano | ne | ne | ne | ne |

### Segra a Echo
Otevřené recordery, které Clipsharu konkurují nejvíc (ověřeno na jejich webech a GitHubu 2026-12-19, čísla jsou jejich vlastní):

| | **[Segra](https://segra.tv)** | **[Echo](https://echoclip.link)** |
|---|---|---|
| Technologie | C#, nahrává přes OBS, GPL-2.0 | Rust a Slint, GPL-3.0 |
| Od kdy | 11/2024, v2.0.3 | 11/2026, v2.0.58 |
| Systém | Windows, Linux v alfě | Windows i Linux, podepsané, i v Microsoft Store |
| Obraz | až 4K 144 FPS, HDR | HW kodeky, RAM asi 81 MB |
| Autoclipping | asi 17 her | CS2, Dota 2, Rocket League, Minecraft, hry ze Steamu |
| Sdílení | Segra.tv | vlastní cloud, 5 GB zdarma, potom 4,95 až 19 € měsíčně |
| Navíc | editor, knihovna | editor, knihovna, víc kláves s různou délkou, čeština |
| Party clip, multi-POV, autotag podle voicu, společný web party, vlastní server | ne | ne |

**Závěr:** jako další samostatný recorder Clipshare nic nepřináší, oba jsou napřed a zdarma. Smysl má jako klient pro partu. Proto nezávodit v editoru ani v počtu her a dělat party clip. Klipy z obou jde posílat už teď přes „Přidat vlastní složku“.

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

- Recorder je samostatný crate a exe v `client/capture/`. Aplikace s recorderem vznikla jako oddělený klient „Clipshare Next“ v `client/next/` a 2026-12-30 nahradila původního klienta (viz 15).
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
2. **Ano:** uživatel vloží adresu od admina. Pole je prázdné, `api.clipshare.tech` je v něm jen jako šedý příklad. V klientovi není napevno žádná adresa (rozhodnutí autora 2026-12-30), ani položka „Přihlásit přes Discord“ u hodin tedy bez party neotevírá cizí server, ale tohle okno. Klient doplní `https://`, zkusí `/health` na zadané adrese a pak na `api.<adresa>`, takže je jedno, jestli dostal adresu webu, nebo API.
3. Přihlášení přes Discord jako dnes (pravidlo 11).
4. Admin uživatele ještě nepřidal (`not_allowed`): klient ukáže jeho Discord ID ke zkopírování a „Zkusit znovu“. Klipovat jde dál.

**Klient není prohlížeč knihovny (návrh).** Ukazuje jen vlastní klipy z tohoto počítače: zkrátit, pojmenovat, poslat. Klipy celé party, hledání a multi-POV zůstávají na webu, klient na ně má tlačítko „Klipy celé party“, které otevře web v samostatném okně aplikace se stejným přihlášením (ověřit, okno nesmí mít přístup k příkazům Tauri). Staré klipy z Medalu nenabízí. Sledování složek NVIDIA, Medal a SteelSeries po spojení aplikací zůstane jako volba „Čím klipuješ“ i AMD Adrenalin, party clip ale umí jen vlastní recorder.

**Víc part najednou (hotovo 2026-12-19, místo návrhu s přepínáním účtů).** Uživatel je přihlášený ke všem partám zároveň a klip si partu najde sám, viz „Okno po pátém zkoušení“ v 15. V UI se píše „parta“, ne „instance“.

### Potřebné změny v backendu (dělá autor)
- `/callback` při `not_allowed` u desktop klienta: místo přesměrování na web poslat na `127.0.0.1:<port>` formulář s `error`, `discord_uid` a `state`. Dnes backend odmítne hned a hlášku ukáže web, ale aplikace se to nedozví a čeká do `LOGIN_TIMEOUT` (300 s, `daemon/src/pipeline.rs`).
- `GET /health` vrátí navíc `name` (jméno party) a `web` (adresa webu). Klient obojí už čte, viz `backend-zmeny.md`, bod 4.
- Zvukové stopy u klipu: `backend-zmeny.md`, bod 5.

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
Pravidlo 7 (autoupload) dostane výjimky: volbu „Moje klipy z hraní s partou“, volbu „Samo posílat jen klipy ze hry“, délku pro autoupload a volitelnou pojistku na plochu. Pravidlo 1 (nulová zátěž v klidu) se mění na nízkou zátěž, protože recorder běží pořád (nové znění v 3). Zapsat do pravidel klienta až při spojení aplikací.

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
- Texty recorderu pro člověka u konzole jsou česky přímo v kódu. Daemonu posílá jen kódy, texty k nim jsou v `lang/` (pravidlo 15).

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
**Od 2026-12-30 je to jediný klient.** Původní (`client/daemon`, `client/ui`, `client/installer`, `client/lang`) je smazaný a zůstal jen v historii gitu. Převzetí jeho dat umí instalátor dál. Zbytek je záznam, jak nový klient vznikal.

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
- Daemon (`next/daemon/src/recorder.rs`, `recording.rs`): zdroj `Clipshare` nesleduje složku. Klip z recorderu jde rovnou do fronty s příznakem `cut` (posílá se jen ořez) a `no_game` (neběžela hra ze seznamu, bez hádání podle okna v popředí). Stav recorderu zapisuje do `%LOCALAPPDATA%\Clipshare Next\recorder.json` pro okno.
- Rozhodnutí (`pipeline::decide`): s polem `voice` z backendu přesně podle pravidla výše, bez něj odhad podle aspoň 2 tagů `members`. Nové stavy `ManualAlone` a `ManualNoGame`.
- Řez (`transcode::convert` s rozsahem, `transcode::cut_copy` bez převodu): na server jde jen ořez, `start_time` je pak 0. Když řez selže, jde celý klip s ořezem na serveru.
- Okno: povely `play_sound` (recorder `--play-sound`) a `own_sound` (`--probe-sound`, kopie do `sounds\`).

### Okno po prvním zkoušení
Zpětná vazba autora 2026-12-19, hotovo tentýž den:
- **Uživatel vidí všude jen „Clipshare“** a logo Clipshare. „Clipshare Next“ zůstává jen v technických názvech (exe, složky, Credential Manager, autostart), aby oba klienti běželi vedle sebe.
- **První spuštění:** výběr programu (Clipshare velký, ostatní malé ikony bez cest), přihlášení, klávesa. Žádný dlouhý popis, co aplikace dělá, jen věta „Záznam zůstává u tebe, odejde jen klip, který uložíš.“ Party clip se píše jako hotová věc: **klient se vydá, až bude party clip hotový** (rozhodnutí autora 2026-12-19).
- **Nastavení = dlaždice s velkými ikonami** a tím, co je zrovna nastavené. Po kliknutí se otevře jeden panel, Esc nebo šipka vrací zpět. Nahoře je stav nahrávání a pozastavení. Nové nastavení patří do existujícího panelu, ne do dlouhého seznamu.
- **Posuvníky:** délka klipu (15 s až 5 min po 15 s), hlasitost (0 až 200 %), začátek úseku pro partu na pruhu klipu. Táhnou se plynule, po puštění dojedou na nejbližší krok a teprve pak se hodnota uloží.
- **Klávesa pro klip:** okno ukazuje klávesy tak, jak je uživatel mačká, a hned řekne, jestli je zkratka volná. Recorder po tu dobu svou klávesu pustí (`release`), jinak by okno stisk nevidělo a uložil by se klip. Když okno spadne, daemon mu ji po 2 minutách vrátí. Samotné písmeno, číslice, šipka a mezerník nejdou (hra a psaní), zkratky s klávesou Windows taky ne. Zkratka má nejvýš tři klávesy.
- **Změny bez restartu recorderu:** klávesa (`key <zkratka>`) a zvuk (`sound <hlasitost> <zvuk>`) se mění za běhu, délka pro partu a „jen klipy ze hry“ se recorderu netýkají. Buffer se zahodí jen při změně délky, kvality nebo mikrofonu.

### Okno po druhém zkoušení
Zpětná vazba autora 2026-12-19:
- **`paused_until` se z okna nikdy nebere.** „Dokud ho nezapnu“ je `u64::MAX`, JavaScript ho zaokrouhlí a serde by odmítl celé nastavení. Proto po takové pauze nešlo v nastavení nic změnit. Odmítnuté nastavení se píše do logu.
- **Panely:** Klipování, Zvuk, Party clip (jen kolik z klipu uvidí parta), Nahrávání na Clipshare (co jde samo, viditelnost, oznámení), Hry, Kvalita, Program na klipy, Účet a aplikace.
- **Hry = autodetekce.** „Není to hra“ přidá hru do `hidden_games` (jméno ze seznamu Discordu a exe), vyhrává nad ručně přidanými a klipy, které na ni čekaly, se pustí dál. Program ze seznamu Discordu se počítá, jen když má okno (Roblox na pozadí).
- **Program na klipy:** karta každého programu s plusy a minusy. Tvrdit jde jen to, co je doložené v části 9. „Zatíží počítač nejméně ze všech“ doložené není, proto okno píše změřených asi 50 MB paměti.
- **Úvod je žlutý** (výjimka z pravidla 14) a končí zkouškou klávesy: konfety, zvuk a ukázka prvního klipu s „Nechat“ a „Smazat klip“. Po dobu zkoušky (`practice`, nejvýš 5 minut) se klipy samy neposílají, je na nich plocha.
- **Smazání klipu:** jen klipy z vlastního recorderu, jen na přání uživatele a do Koše (`delete`). Samo se nemaže nic.
- **Fronta má tři místa a každý klip je právě v jednom:** „Čekají na tebe“ (ruční a nepovedené, u každého důvod), „Posílají se samy“ (právě teď, na řadě s přetahováním, až dohraješ) a „Na Clipsharu“ (bez názvu nahoře, zbytek po dnech). Odebrané jsou jen odkaz dole.

### Okno po třetím zkoušení
Zpětná vazba autora 2026-12-19:
- **Kvalita (`prefer`):** `clip` = rozlišení a snímková frekvence podle obrazovky, tok automaticky (Full HD v HEVC 18 Mbit/s), `game` = 720p, 60 FPS a 7 Mbit/s, `custom` = rozlišení (i 480p), snímková frekvence, kodek a tok. Automatický tok počítá recorder podle rozlišení, FPS a kodeku (`default_bitrate`), okno jeho čísla jen ukazuje (`rates` z `--probe`).
- **Kodek jde vybrat, jen když ho grafika opravdu umí:** `--probe` každý zkusí spustit. Nestačí seznam z Windows, ten nabízel i kodeky, které nejdou.
- **Tři klávesy:** klip, delší klip (výchozí Ctrl+F8, 2 min) a party clip (Alt+F8). Delší a party clip se neořezávají. Stejná zkratka nejde nastavit dvakrát. Buffer je dlouhý podle nejdelšího z nich.
- **Mixer:** hra a počítač, Discord a mikrofon zvlášť, 0 až 200 %, mění se za běhu. Ukazatele hlasitosti posílá recorder (`--levels`) jen po dobu, kdy je panel otevřený. Vybrat jde kterýkoli mikrofon.
- **Hlasitost zvuku uložení je 0 až 100 %.** Zvuky už byly skoro na maximu, takže 200 % je jen zkreslilo. 100 % je teď nejhlasitější, co jde bez zkreslení. Party clip má vlastní zvuk.
- **Fronta má tři záložky s počtem:** „klipů k tagování“, „klipů se nahrává“, „klipů v knihovně“. Karta při přesunu do jiné záložky odletí a záložky přejíždějí do strany. Tlačítka jsou vidět při najetí myší nebo z klávesnice, hlavní akce vždycky.
- **Knihovna** ukazuje všechny klipy ze složky, kterou okno přečte, jen když je otevřená. Mráček v rohu znamená, že je klip nahraný. Fronta si proto hotový klip pamatuje, dokud jeho soubor existuje (nejvýš 500).
- **Bez party (`solo`):** na začátku se volí mezi doménou party a klipováním pro sebe. Samotný uživatel nemá účet ani autoupload a vidí jen knihovnu. Připojit se může kdykoli, klipy z té doby se samy nepošlou.
- **Program na klipy:** cesta ke složce je vidět při najetí myší. Složku jde u každého programu změnit a přidat vlastní, klidně na jiném disku. Složka NVIDIA se čte z registru, kam ji NVIDIA App ukládá.
- Říkáme „autoclipping“, ne „klipuje sám“.
- **Změřená zátěž** (RTX 3050, 1920×1200, 75 Hz, jen plocha): podle obrazovky 18 Mbit/s = 3D 1,6 % a enkodér 8,4 %; 720p60 se 7 Mbit/s = 1,2 % a 3,7 %; dřívějších 30 FPS v plném rozlišení = 0,8 % a 4,2 %. Dopad na FPS ve hře změřený není.

### Okno po čtvrtém zkoušení
Zpětná vazba autora 2026-12-19, druhé kolo:
- **Zvuky** říkají „tohle je klip“: ping, Garmin (nahrávka od autora, `capture/sounds/garmin.pcm`), foťák, filmová klapka, kazeta, přetočení, headshot, trofej, mince, hardstyle kick, fanfára a klakson. Kromě Garminu je recorder skládá sám. Všechny jsou srovnané na podobnou hlasitost (`loud`), posuvník je jen ztišuje. Výchozí je 70 %. Zrušené zvuky převede `Recording::tidy`. **Před veřejným vydáním:** zvuk i jméno Garmin patří firmě Garmin, nejspíš je bude potřeba nahradit.
- **Stav klipování je jen v horní liště:** klávesa a délka klipu, po 3 sekundách se přetočí na další klávesu, v širokém okně jsou vedle sebe. V nabídce jde klipování vypnout na 20 minut, na hodinu nebo úplně.
- **Nahrát z knihovny je jeden klik.** Dřív `add_files` klip jen zařadil mezi netagované a čekal na druhý. Teď povel nese `then`: `upload` (hned poslat) nebo `keep` (nechat v počítači). Soubor, na který minutu nikdo nesáhl, se kontroluje hned.
- **Smazat z Clipsharu** jde z karty i z editoru (`DELETE /api/clip/delete`). Soubor zůstane v počítači i s názvem a tagy. Klip v multi-POV momentu backend smazat nedovolí (409), okno řekne proč.
- **Knihovna je po týdnech** a s Clipsharem se srovná při každém kliknutí na záložku (nejdřív za 3 s od posledního), jinak jednou za minutu. Nahraný klip má v rohu mráček.
- **Přehrávač je v aplikaci,** i pro soubory, které Clipshare ještě nezná. Název, popis a tagy se uloží do fronty, až když je uživatel uloží. Bez party jsou tagy místní (`Config::local_tags`, záporná id) a na server se neposílají. Autotag potřebuje Clipshare, tlačítko to řekne.
- **Bez party** jsou vidět všechna nastavení, ta pro partu šedá s razítkem „Jen s partou“ a odkazem na GitHub. Zpátky ke klipování bez účtu vede tlačítko v Účet a aplikace i na obrazovce s vypršeným přihlášením.
- **Úvod** má na pozadí stěnu klipů, řady se hýbou různě rychle podle myši a kroku.

### Okno po pátém zkoušení
Zpětná vazba autora 2026-12-19, třetí kolo:
- **Zvuky Clipsharu** mají společný motiv: tři tečky loga jsou tři tóny (G5, C6, E6). Výchozí je `clipshare`, dál `cvak`, `ticho`, `zpet`, `sklo`, `kick`, `garmin` a `party`. Předchozí sada je pryč, uložené nastavení převede `Recording::tidy`.
- **Víc part** (`Config.parties`): každá má adresu, jméno a účet, první přihlášená je hlavní. Přihlášení je v Credential Manageru pro každý server zvlášť, vypršet může jen jedno z nich. Klip si partu pamatuje (`Clip.api`), dokud ji nemá, hledá ji daemon (`pipeline::route`):
  1. zeptá se na autotag všech part,
  2. když uživatele viděla ve voicu jen jedna, jde klip do ní,
  3. když ho vidělo víc part, zeptá se znovu na poslední 2 s klipu. Klip jde tam, kde byl uživatel na konci. Nezdvojuje se (Discord stejně dovolí jen jeden hovor najednou),
  4. když ho neviděla žádná, sám se nepošle. Když ho uživatel nahraje ručně, jde do hlavní.

  Výpadek jedné party nebrzdí klipy pro druhou. V editoru jde partu vybrat ručně.
- **Vlastní tagy i vedle party:** u nového tagu se volí „Parta“, nebo „Jen já“. Vlastní mají záporná id a na server se neposílají. Klip může mít oboje.
- **Z klipování bez party do party:** klipy ani tagy se neztratí a nic se samo nepošle. Když se takový klip nahraje a parta má tag stejného jména (a kategorie), použije se její. Po připojení se okno jednou zeptá, které tagy dát i partě (`create_tag`), později je to v Účet a aplikace.
- **Klipy v počítači podle her:** `Videos\Clipshare\<Hra>\<Hra> čas.mp4`, bez hry `Desktop`. Dříve uložené klipy se nepřesouvají.
- **Přechod z jiného programu:** okno najde starší klipy (NVIDIA, Medal, SteelSeries, AMD, Outplayed, Xbox Game Bar, ručně přidaná složka) a nabídne je ukázat v knihovně (`Config.library`). Nic se nekopíruje, nepřesouvá ani samo nenahrává. Když uživatel změní program na klipy, stará složka v knihovně zůstane.
- **Náhledy v knihovně** se kreslí jednou: nejvýš dva skryté `<video>` naráz udělají obrázek 480 px a ten se uloží do IndexedDB. Dřív měla každá karta vlastní `<video>`, se stovkami klipů grafice došly dekodéry a okno zčernalo. Vyzkoušeno na 594 skutečných klipech.
- **Knihovna** má hledání podle názvu, hry a tagu, další klipy se načítají při posouvání. Klip jde smazat z karty i z přehrávače (soubor do Koše), i bez party.
- **Autoclipping přes GSI** zatím ne, viz 8.

### Okno po šestém zkoušení
Zpětná vazba autora 2026-12-19, čtvrté kolo:
- **Kopírovat do 20 MB** (`next/ui/src/copy.rs`): zmenší klip a dá soubor do schránky, v chatu stačí Ctrl+V. Jen bez party, s partou se posílá odkaz (rozhodnutí autora). Velikost: 20 MB (Discord zdarma, od srpna 2026), 50 MB (Nitro Basic), vlastní, nebo nezmenšovat. Poslední volba se pamatuje a je v názvu tlačítka. Pravidlo 6 (nic do schránky) platí dál pro věci, které se dějí samy, tohle si uživatel vyžádá kliknutím.
  - Výstup je H.264 a AAC, protože se přehraje přímo v chatu všude. Enkodér: `h264_nvenc`, `h264_amf`, `h264_qsv`, jinak `h264_mf` z Windows. Přibalený ffmpeg je musí umět, jsou v `ffmpeg/build.sh`.
  - Když na rozlišení nestačí tok (pod 0,04 bitu na pixel), zmenší se obraz až na 360p30. Výsledek se zkontroluje a při přesahu se převod zopakuje s nižším tokem. H.264 klip, který se vejde, se nepřevádí.
  - Bere ořez (v editoru i neuložený) a název klipu. Dvě zvukové stopy (hra a mikrofon z NVIDIE) smíchá, při víc stopách vezme první.
  - Kopie jsou v `%LOCALAPPDATA%\Clipshare Next\copies`, starší než den se smažou při dalším kopírování. Běží jen jedna, nová předchozí zastaví.
- **Karta bez party** má při najetí jen Kopírovat. Ukázat soubor a smazat jde v editoru. S partou tlačítka zůstala.
- **Smazat klip** je v editoru úplně dole a červeně, i s dotazem. Nahoře zůstává jen ukládání.
- **Klip bez party nemá předvybraných posledních N sekund**, ty jsou pro partu.
- **Náhledy po filtru:** karta, která právě odlétá, si už nebere obrázek nové kartě.
- **„Teď ne“ u starších klipů** nabídku pro tu složku natrvalo schová, klipy jdou přidat v Nastavení → Program na klipy.

### Okno po sedmém zkoušení
Zpětná vazba autora 2026-12-19, páté kolo:
- **Hledání odpouští** překlepy, háčky, mezery a zkratky (`cs2`, `gta5`). Když něco sedí přesně, ukáže jen to, jinak nejbližší klipy a řekne to.
- **Křížek na kartě v knihovně je pryč**, z knihovny není co odebírat. Zůstal u klipů, které čekají na tagy nebo na nahrání.
- **Zámek u vlastních tagů je pryč.** (V osmém kole je místo „jen já“ šrafování.)
- **Klipy party:** tlačítko vedle záložek otevře web v prohlížeči, u víc part se zeptá čí.
- **Spouštění s Windows** se zapne jednou při prvním startu (`Config.autostart_set`) a úvod to řekne. Co uživatel vypne, zůstane vypnuté. Když se program přesune, cesta se opraví.
- **Stěna v úvodu** je ze skutečných klipů uživatele (nejnovější, hry na střídačku, bez záznamů plochy), vybarvují se postupně. Sama se nehýbe, jen podle myši a kroku. Kdo má míň než 6 klipů, vidí kresby.

### Okno po osmém zkoušení
Zpětná vazba autora 2026-12-20:
- **Karta v knihovně** nemá ikony na smazání, mazání (soubor i web) je jen dole v detailu. Místo data ukazuje den a čas (Dnes, Včera, Předevčírem, den v týdnu), při najetí se posune na datum.
- **Hledání i podle tagů:** návrhy při psaní, Tab přidá tag, × nebo Backspace ho odebere. Víc tagů = klip musí mít všechny. Řádek štítků nad knihovnou je pryč.
- **Místní tag** má šikmé pruhy místo „jen já“ a při najetí vysvětlení. Bez party se neodlišuje, místní jsou tam všechny.
- **„Klipovat sám“ v nastavení je pryč.** Odhlášení z poslední party přepne na klipování bez party samo.
- **Adresa party se nepředvyplňuje**, nápověda říká, že ji dá admin jejich Clipsharu. Zkouší se i s `api.` na začátku.
- **Úvod:** po „Smazat klip“ se pokračuje do aplikace. Klip, který nejde vykreslit, stěna nahradí jiným.
- **Zaseknuté najetí:** tlačítka se po kliknutí myší držela vidět, protože měla focus. Zůstávají jen při ovládání klávesnicí.
- **Nový zvuk klipu a party clipu** (`capture/src/sound.rs`): tři nízké kapky (D, A, E), party clip je jejich remix s beatem a akordem. Nad 1,5 kHz v nich skoro nic není (dřív 4 a 8 % energie).

### Okno po devátém zkoušení
Zpětná vazba autora 2026-12-20, druhé kolo:
- **Nový klip neskáče mezi záložkami.** Klip bez hry byl asi vteřinu v „Nahrává se“, než server řekl, že uživatel nebyl ve voicu. Teď je od začátku v „K tagování“ a do nahrávání se přesune, jen když se opravdu nahrává. Klip z vlastního recorderu už nečeká na kontrolu souboru, recorder ho hlásí hotový (`finalize::Job.done`).
- **Klipování a autoupload jsou jedno tlačítko:** červené světlo s klávesou a obláček. Panel má dva přepínače; co je vypnuté, jde nechat zapnout samo (za 20 minut, za hodinu, za 3 hodiny, zítra v 8:00). Vlastní čas je pryč.
- **Oddělené stopy jsou volba** (Nastavení → Zvuk), viz 4.
- **Bez party jde klip před kopírováním namixovat:** v nabídce velikosti je „Nejdřív namixovat zvuk“ (jen u klipu se stopami), otevře přehrávač s posuvníky a tlačítkem ke kopírování pod nimi.
- **Přenos tagů:** u každého místního tagu jde vybrat nechat u sebe, založit i partě, nebo „je to stejné jako jejich“ (csgo → Counter-Strike 2, okno to samo navrhne). Místní tag převezme jméno jejich tagu, takže se nic neslučuje na webu. Volitelně se hned nahrají i klipy s těmi tagy.
- **Zvuky:** hardstyle kick je pryč, místo něj `medaile` (cinknutí). „Zamíchat zvuk“ složí nový z čísla (`mix-<číslo>`, stejné číslo = stejný zvuk), poslední tři zůstávají v nabídce.

### Okno po desátém zkoušení
Zpětná vazba autora 2026-12-20, třetí kolo:
- **Namíchat zvuk** otevře vlastní dialog: nástroj, seed, název, uložit. Stejný seed dá u každého stejný zvuk, jde ho tedy poslat kamarádovi. Jako seed jde napsat i slovo.
- **Uložených zvuků může být kolik chce uživatel** (`recording.sounds`, `mix-<seed>` nebo `file:<název>`). Vlastní soubory (do 5 s, i víc najednou) se kopírují do `%LOCALAPPDATA%\Clipshare Next\sounds`, originál jde smazat. Smazaná kopie jde do Koše, výchozí zvuky smazat nejdou. Když kopie chybí, hraje výchozí zvuk.
- **Přenos tagů je jen výběr:** uživatel zaškrtne místní tagy a ty se na Clipsharu založí. Když tam tag stejného jména už je, použije se ten jejich. Podobné tagy (csgo, Counter-Strike 2) slučuje člověk na webu. Nahrazuje to navrhování z devátého zkoušení.
- **Party clip** je v textech označený jako připravovaný, klávesa uloží jen vlastní pohled.

### Instalátor, aktualizace a přechod ze starého klienta
- `client\next\dist.ps1` přeloží tři programy, zkontroluje ffmpeg a verze a sestaví `client\dist\Clipshare-<verze>-setup.exe` (`next\installer\clipshare.iss`, bez práv správce, do `%LOCALAPPDATA%\Programs\Clipshare Next`).
- **Starý klient:** když je nainstalovaný, instalátor nabídne ho nahradit. `clipshare-next.exe --take-over` (`adopt.rs`) převezme přihlášení, nastavení a frontu, jeho data nechá být, pak se starý program odinstaluje. Když už nový klient vlastní nastavení má, nic se nepřevezme.
- **Aktualizace:** okno se nejvýš jednou za 6 hodin zeptá GitHub Releases. Stažený soubor musí sedět na SHA-256, které uvádí GitHub, potom se tiše nainstaluje a okno se znovu otevře. Bez kliknutí uživatele se nic nestahuje.
- **Vydání nové verze:** zvednout verzi (`next/daemon/Cargo.toml`, `next/ui/Cargo.toml`, `next/ui/tauri.conf.json`, `next/daemon/clipshare.rc`), spustit `dist.ps1` a instalátor beze změny názvu přiložit k vydání na GitHubu. Repozitář musí být veřejný.
- Programy nejsou podepsané, Windows při instalaci ukážou varování SmartScreen.
- Vyzkoušeno 2026-12-20 pod zkušebními názvy na Windows 11: čistá instalace přes napodobeninu starého klienta, aktualizace, odmítnutí poškozeného souboru, odinstalace.

### Výběr monitoru
Hotovo 2026-12-20 (0.2.3). Nastavení → Kvalita ukazuje monitory tak, jak stojí ve Windows, kliknutím se vybere ten, který se nahrává.
- V nastavení je `recording.monitor`: ID zařízení z Windows (stejné po restartu i po zapojení do stejného konektoru), `null` = hlavní. Recorder ho dostane jako `--monitor <id>`, seznam vypíše `--probe` v `monitors`.
- **Není připojený:** nahrává se hlavní. Daemon na `WM_DISPLAYCHANGE` pošle recorderu `screens`, a když se má nahrávat jiný monitor než teď, recorder odpoví `monitor_changed` a daemon ho spustí znovu (i se správným rozlišením a FPS). Hra, která jen změní rozlišení, nic nerestartuje. Buffer se při přepnutí vyprázdní.
- Recorder teď Windows říká, že umí zvětšené zobrazení (DPI). Dřív mu Windows u zvětšených monitorů mohly hlásit menší rozlišení, než jaké mají.
- Ověřeno na dvou skutečných monitorech (75 a 60 Hz), WGC i DDA: obraz v klipu odpovídá zvolenému monitoru. Odpojení a připojení je vyzkoušené jen s předstíraným monitorem. Neověřeno: monitor na jiné grafice, zvětšené zobrazení.

### Okno po jedenáctém zkoušení
Zpětná vazba autora a testerů 2026-12-21 (0.2.4):
- **Klávesy v hlavičce** se střídají a tlačítko má šířku té, která je zrovna vidět (dřív podle nejdelší, s mezerou za textem).
- **Klipy, které party nedostane sama** (rozhodnutí `Manual*`: nebyl v hovoru, byl v hovoru sám, bez hry…), jdou rovnou do knihovny. K tagování zůstávají jen klipy přidané ručně (`Picked`).
- **Editor:** nahoře není název (je vpravo), hlavní tlačítko je Uložit. Nahrání na Clipshare je samostatné tlačítko pod viditelností. U GIF náhledu je místo „Jako na webu“ „Vrátit výchozí“.
- **Prohlížení knihovny:** klip z knihovny se otevře přes celou šířku okna, uprostřed lišty je datum a čas. Šipky po stranách videa a Page Up / Page Down jdou na předchozí a další klip v pořadí knihovny; co se mezitím změnilo, se nejdřív uloží.
- **Okno není vidět** (minimalizované, schované za hrou): video se zastaví. Klip zůstane stát, smyčky náhledů se po návratu rozběhnou.
- **Velikost klipu** je na kartách a v editoru. Ve frontě se po zmenšení ukáže „45 MB → 19 MB (o 58 % menší)“ (`orig_size` u klipu).
- **Smazaný soubor:** daemon hlídá složku s klipy i u vlastního recorderu (nové soubory tam bere jen od recorderu). Klip smazaný nebo přesunutý v Průzkumníku zmizí z knihovny, když ještě není na Clipsharu. Při startu se zapomenou klipy, jejichž soubor chybí.
- **Zkrátit i soubor v počítači:** v 0.2.4 volba pod ořezem. V 0.2.5 zrušená, viz dvanácté zkoušení.
- **Vlastní zvuk z delšího souboru nebo videa:** okno se zeptá recorderu na délku (`--sound-length`). Delší než 5 s ukáže výběr začátku a délky s přehráním, recorder kousek vystřihne do WAV (`--cut-sound`, Media Foundation, takže i MP3 a zvuk z MP4). Přibalený ffmpeg na to není potřeba.
- **Jazyk** (od 0.2.15): instalátor i aplikace mluví podle Windows. Jiný se vybere v úvodu nebo v nastavení (`HKCU\Software\Clipshare Next\Language`). Odinstalace klíč smaže.
- **Falešná NVIDIA:** nabídka „NVIDIA ShadowPlay“ při prvním spuštění se ukáže, jen když je NVIDIA aplikace opravdu nainstalovaná (dřív stačila složka Videa).
- Odkaz na web party se jmenuje „Web party“ / „Party website“.

### Okno po dvanáctém zkoušení
Zpětná vazba autora 2026-12-21 (0.2.5):
- **Dva ořezy na jedné časové ose.** Fialový výběr je nejlepší část klipu (`trim`): web ji pustí jako první a kopie pro chat je jen tahle část. Šedé úchyty pod osou určují, co se vůbec nahraje na Clipshare (`part`). Co se nenahraje, je na ose šrafované, s popiskem při najetí myší. Soubor v počítači zůstává celý, část se vystřihne z kopie těsně před nahráním. Nejlepší část je vždycky uvnitř nahrávané části. Když byla nejlepší částí celá nahrávaná část, posouvá se s ní.
- Party klip z recorderu má nahrávanou část předvybranou (posledních N s, `recording.send_len`), nejlepší část je celá. Po nahrání se úchyty schovají a šrafování ukazuje, co se nahrálo. Na server jde nejlepší část posunutá o začátek nahrané části (`start_time`, `end_time`).
- **Starší klipy:** do 0.2.4 byl `trim` klipu z recorderu to, co se nahraje. `Queue::load` to jednou převede do `part` (pole `split` říká, že už je převedený).
- Zkracování souboru v počítači je pryč: ořez má platit jen pro Clipshare.
- Pod osou už není text s časy ořezu. Ikona pauzy se přes přehrávané video neukazuje ani při najetí myší (zakrývala zaměřovač).
- **Karty v knihovně:** bez velikosti, bez „Přidal sis ho ze souboru“ a bez tlačítka Nahrát při najetí myší. Nahrát jde v detailu klipu. Velikost a důvod, proč se klip nenahrál sám, jsou v Pokročilých možnostech u souboru, tlačítko „Přehrát v přehrávači“ je pryč.
- Vlastní nahrávání se v seznamu programů jmenuje **Clipshare Client**, odkaz na web **Otevřít Clipshare** / **Open Clipshare**.
- Vyhledávání v knihovně už neleze přes menu stavu v hlavičce.

### Okno po třináctém zkoušení
Zpětná vazba autora 2026-12-21 (0.2.6 a 0.2.7):
- **Ve výchozím stavu se nahraje celý klip.** Nahrávanou část (`part`) volí jen uživatel, třeba aby odřízl něco citlivého. Celý klip potřebují multi-POV momenty. Předvolba „posledních N s“ (`recording.send_len`) teď nastaví jen nejlepší část (`trim`). Klipy uložené dřívějšími verzemi převede `Queue::split_parts` stejně (pole `whole`), kromě těch, které už se nahrávají nebo jsou nahrané.
- **Zastavené nahrávání** má vlastní důvod (`Decision::Stopped`, „Nahrávání jsi zastavil“), dřív se tvářilo jako klip přidaný ze souboru. Úchyty nahrávané části jdou měnit i u klipu se zastaveným nahráváním, nahrávání pak začne znovu.
- Ikona play se nad videem ukáže jen na chvilku po kliknutí, jinak nic nezakrývá obraz.
- Klip, který party nedostane sama (není nahraný, autotag nesedí), má na kartě i v editoru kopírování pro chat jako při klipování o samotě. U tlačítka Nahrát na Clipshare je napsané, proč se klip nenahrál sám.
- **Rozhodnutí hned po uložení (0.2.8):** daemon se zeptá party na autotag, i když hra ještě běží (jeden malý dotaz, hru nezpomalí). Klip, který se nemá nahrát sám, jde hned do knihovny. Klip pro partu čeká na konec hry jako dřív, nahrává se až potom. Pozastavený autoupload rozhoduje až při nahrání.
- U tlačítka Nahrát na Clipshare se důvod ukáže jen u klipu, který se nenahrál kvůli voicu nebo hře. U zastaveného nahrávání nebo klipu přidaného ze souboru nic, uživatel to ví sám. Pod cestou k souboru je od 0.2.13 jen velikost.
- **Rychlost přehrávání (0.2.9):** tlačítko „1×“ vedle hlasitosti, nabídka 0,25× až 2×, klávesy `<` a `>`. Pamatuje si ji pro další klipy, smíchané zvukové stopy jedou stejně rychle.
- Okno, zástupce a tray se jmenují Clipshare Client. Instalátor smaže starý zástupce „Clipshare“, soubor instalátoru se dál jmenuje `Clipshare-<verze>-setup.exe` (aktualizace ho tak hledají).

Zpětná vazba testerů a autora 2026-12-23 (0.2.10):
- **Nejvýš 60 FPS:** „Kvalita klipu“ i „FPS ve hře“ nahrávají 60 FPS. Dřív „Kvalita klipu“ brala frekvenci monitoru, takže na 165 a 240 Hz měly klipy 56 až 75 Mbit/s. Víc jde nastavit jen ve „Vlastní“.
- **Chybějící enkodér:** když už nahrávání na počítači někdy běželo (`Config.recording_worked`), daemon to po `no_encoder` zkusí znovu za 10, 30, 60, 120, 300 a 600 s (`recorder::encoder_retry`) a pak při každé změně monitorů. Není to polling, po šesti pokusech přestane. Důvod z recorderu je v logu.
- **Hra v knihovně:** řada her nad klipy, klik nechá jen jednu. Hra se bere z názvu souboru, takže nepotřebuje tagy a funguje i bez party. Tag hry má přednost. Když většina klipů s jedním názvem v souboru má stejný tag hry („CS2“ a „Counter-Strike 2“), je to jedna hra i pro klipy bez tagu.
- **Prázdné okno (`ui/src/alive.rs`):** okno je od začátku tmavé. Když se stránka do 20 s nenačte nebo spadne WebView2, načte se znovu, pak se jednou spustí znovu celé okno. Co se stalo, je v `logs\window.log`. Příčina bílého okna u testera není potvrzená.
- **Zástupce otevírá okno přímo**, ne přes běžící daemon. Ten může být hned po startu Windows dlouho zaneprázdněný.
- **Start s Windows:** přepínač pozná i vypnutí ve Windows (Nastavení → Aplikace → Po spuštění) a zapnutím ho zruší. Hodnota v Run má `--autostart`, takže log říká, jestli daemon spustily Windows.
- **Party clip je všude označený „To Be Implemented“** a nejde nastavit, jeho klávesa se nezabírá (`PARTY_CLIP` v `daemon/src/recorder.rs`). Nastavení zůstává uložené. Nejlepší část klipu se teď nastavuje v „Nahrávání na Clipshare“.
- **Autoupload v záhlaví slovem (0.2.11):** samotný mráček vypadal, jako že je okno připojené k partě.

### 0.2.12: hra je tag, jeden systém

- **Nový klip dostane tag hry sám**, i mimo hovor, bez party a bez internetu (`main::tag_game`). Hra je ta z Discordího seznamu nebo přidaná ručně, z popředí se nehádá. Starým klipům se tagy nepřidávají.
- Tag je nejdřív místní (`config::LocalTag`) a má `links` jako tag party (API.md 10.7). **Stejný název nebo stejné propojení = stejný tag** (`api::Tag::is`, v okně `same`), takže „CS2“ party a „Counter-Strike 2“ z klienta jsou jedno: okno ukáže tag party a při nahrání se pošle ten.
- Když hru pozná bot, platí jeho tag a místní se z klipu odebere, pokud na tagy nikdo nesáhl.
- Když parta tag pro hru nemá, přehrávač se jednou řádkou zeptá, který z jejích tagů to je, nebo ho založí. **Klient sám v partě tag nezakládá**, je společný. Nový herní tag má hru klipu předvyplněnou.
- Lišta her v knihovně je jen zkratka na tyhle tagy v hledání. Staré klipy se v ní najdou podle hry v názvu souboru.
- **Zastavené nahrávání** se vrátí do knihovny, ne mezi klipy k tagování.
- Oprava: s vypnutým převodem videa se první nahrání klipu zaseklo na 0 % až do restartu.
- Klip, který se právě nahrává, ukazuje kolik je hotovo, rychlost a zbývající čas. „Zastavit“ je vidět pořád.

### 0.2.13: záznam obrazovky, který umlkl

- **Co se stalo (25. 12. 2026):** recorder spuštěný s Windows bral 38 s plochu a pak mu WGC přestalo posílat snímky. Bez chyby, bez `Closed`. Poslední snímek plochy se 48 minut opakoval a oba klipy z CS2 mají jen ten jeden obrázek. Proč WGC umlklo, se neví (DWM ani ovladač se nerestartovaly, monitor se nezměnil). Nový proces bral stejnou hru bez problému.
- **Oprava (`screen.rs`, `Wgc::watch`):** nehybná obrazovka a mrtvý záznam vypadají stejně, tak se po 2 s ticha otevře vedle nový záznam. Ten vždy začíná tím, co na obrazovce právě je, a starý nahradí, až když má obraz. Když se dál nic nehýbe, zkouší se po 4, 8 a pak 10 s. Buffer zůstává.
- Není to polling: využívá se probuzení, které recorder na nehybné obrazovce stejně jednou za sekundu má. Při pohybu se neděje nic, jeden pokus trvá asi 17 ms.
- Do logu jde `renewed` s délkou ticha, jen když se obraz rozběhl hned po pokusu (jinak se uživatel jen vrátil k nehybné obrazovce).
- **Vyzkoušeno:** záznam zabitý uprostřed běžící hry (`GraphicsCaptureSession.Close`) je stejně tichý a do 2 s se obnoví, klip má dál 60 FPS (test `a_dead_session_is_replaced`, spouští se ručně). Skutečné umlknutí po přihlášení se vyvolat nepodařilo. Kdyby celý proces ztratil schopnost otevřít živý záznam, bude v klipu aspoň jeden aktuální snímek za 10 s.

### 0.2.14: jazyk, menu na klipu, jedna hra = jedna položka

- **Jazyk:** Nastavení → Účet a aplikace → Jazyk (podle systému, čeština, English). Hodnota `Language` v `HKCU\Software\Clipshare Next` je `system`, `cs` nebo `en`; zapisuje ji okno (`set_language`) a daemon ji po příkazu `language` přečte znovu. Dřív ji určoval jen instalátor a každá aktualizace ji přepsala. V angličtině jsou anglicky i data.
- **Namixovat** je v přehrávači vždy. Klip s jednou stopou místo posuvníků řekne proč, a když jsou oddělené stopy vypnuté, jde je tam zapnout.
- **Pravé tlačítko na klipu** (i klávesa Menu) otevře menu podle stavu klipu. Mazání se potvrzuje přímo v něm.
- **Jedna hra = jedna položka** v liště her i v hledání (`oneGame`). Přihlášenému se jmenuje podle tagu party, bez party podle vlastního. Tagy party, od které se uživatel odhlásil, se už nepoužívají; okno si je pamatovalo a hra pak byla v liště dvakrát.
- Play a pauza jsou vlevo dole, přes obraz už nic nebliká. Klávesy v hlavičce se střídají jen v úzkém okně.

### 0.2.18: dlouhá knihovna
- V okně jsou jen karty, které jsou vidět, a kousek kolem (`layLib`, `fillLib`). Ostatním drží místo výška mřížky, takže všechny karty v knihovně jsou stejně vysoké. Změřeno na 800 klipech: z 53 pomalých snímků (nad 33 ms) za 6 s rolování na 0 až 2, stejně i s 5000 klipy.
- Náhledy se při rolování nevyrábějí, počkají, až se zastaví.
- Od 40 klipů je místo posuvníku časová osa (`axis`): roky, měsíce, a pod myší měsíc s počtem klipů. Klik skočí, tažením se projíždí, šipky jdou po měsících.

### 0.2.17: revize celého klienta
- **Zprávy v démonovi:** Windows doručuje zprávy i uvnitř některých volání (Koš, spuštění programu) a taková zpráva se dřív zahodila. `postpone` v `main.rs` ji schová a po uvolnění pošle znovu, takže se neztratí nově uložený klip ani příkaz z okna.
- **Hra má přednost:** klip, který se zrovna posílá, se dohraje (rozhodnutí autora, 0.2.18), další už počkají na konec hry (`wait_for_game`). Převod do AV1 se při novém klipu ze hry zastaví (`stop_for_game`), protože bere výkon grafiky. Co člověk poslal ručně, běží dál.
- **Přejmenování v Průzkumníku** (soubor i celá složka) klipu nechá název, tagy i ořez (`WM_CLIP_MOVED`, `Queue::moved`). Přesun do jiné složky ještě ne.
- **Klip, který se neuložil**, se ozve oznámením (plný nebo chybějící disk, nahrávání se teprve rozbíhá). Poškozené video přidané ručně řekne, co mu je (`error: "video"`).
- **Mikrofon a zvuk:** odpojené zařízení se po návratu nahrává dál samo. Když se mikrofon nahrávat nedá, je to vidět v nastavení zvuku (`no_microphone` v `recorder.json`).
- **Nahrávač** nečeká na přetížený enkodér se zamčeným zámkem, po chybě ukládání nepřijde o konec klipu a při startu smaže svoje nedopsané `.part` starší než 10 minut.
- **Okno:** `get_state` odpoví jen `same`, když se od `stamp` nic nezměnilo. Příkazy démonovi jdou mimo hlavní vlákno a po jednom. V paměti zůstává nejvýš asi 400 náhledů. Zavření rozdělané úpravy se zeptá.
- **Videa** se berou ze složky, kterou má Windows nastavenou, i když je na jiném disku.

### 0.3.0: první vydání na GitHubu

- **Klip dlouhý 55 hodin (tester, 0.2.9):** obraz se zasekl a zvuk běžel dál. Klip začal posledním snímkem, který v bufferu byl, takže trval celou tu dobu, a další stisky už neuložily nic. Vyvoláno zmrazením vlákna s obrazem: z klipu na 5 s bylo 14,7 s. Proč se obraz zasekl u testera, se neví.
- **Oprava:** klip nezačne o víc než 5 s dřív, než má (`EARLIER` v `buffer.rs`). Když enkodér 5 s nevezme snímek nebo počítač spal, obraz se spustí znovu (`feed` ve `video.rs`). Když klip nejde uložit a obraz nebo zvuk 10 s stojí (`Buffer::stalled`), recorder skončí s událostí `stuck`, daemon ho pustí znovu a uživatel dostane oznámení, že se klip neuložil.
- Vyzkoušeno: zmrazený obraz, zmrazený zvuk a 40 s uspaný recorder. Zaseknutý enkodér se vyvolat nepodařilo.
- Jinak je nová jen verze a knihovna `cookie` 0.18.3 (oprava RUSTSEC-2026-0594). Klienta se ta chyba netýkala: šifrované cookies má vypnuté a `fork` ve Windows není.
- `glib` 0.18.5 v `Cargo.lock` patří jen k linuxové části Tauri, ve verzi pro Windows není.

### 0.2.23: celá obrazovka v přehrávači, jednotky rychlosti

- **Filtr v knihovně:** vedle hledání jsou „Nahrané“ a „Nenahrané“ (podle stavu `Done`, stejně jako mráček na kartě). Ukážou se jen s partou a jen když jsou v knihovně oba druhy. Jdou spojit s hledáním i hrou.
- **Na kterou partu je klip nahraný:** říká to mráček po najetí myší („Nahráno na …“ a název party) i nabídka pravého tlačítka. Nahraný klip patří své partě (`linked`, `inParty`): kdo v ní není, vidí ho jako obyčejný klip v počítači, bez mráčku, odkazu a mazání z webu, a úpravy se uloží jen u něj. Po návratu do party je všechno zpátky. Vypršelé přihlášení na tom nic nemění, uživatel v partě pořád je.
- **Výběr tagů po připojení k partě** (`openMyTags`): hlavní tlačítko je „Teď ne“, „Nahrát“ jde zmáčknout až po 5 s (`READ_S`), ať si člověk nejdřív přečte, že tagy uvidí celá parta. Z nastavení, kde si o to řekl sám, se nečeká.
- **Neuložená změna** už netvrdí „Uloženo“: když ji daemon nepřevezme, okno ukáže chybu a editor zůstane otevřený (`cmd`).
- **Komentáře `SAFETY`:** u každého `unsafe` je napsané, proč je v pořádku. Hlídá to `cargo clippy` (`[workspace.lints]` v `client/Cargo.toml`).
- **Daemon po částech:** příkazy okna jsou v `commands.rs`, vlastní nahrávání v `recording.rs`, v `main.rs` zůstal hlavní cyklus, tray a cesta klipu.
- **Skrýt z knihovny** je jen v nabídce pravého tlačítka, na kartě už není.
- **Ignorovat tagování** je v nabídce pravého tlačítka jen u klipů k tagování. Klip dostane `no_tags` (`Clip::edit`), přesune se do knihovny a na název se neptá.
- **Smazat klip**, který je i na Clipsharu, se zeptá odkud: „Jen z počítače“, nebo „Smazat i z Clipsharu“ (`deleteBoth`). Nejdřív se maže na serveru. Když to odmítne nebo není připojení, zůstane i soubor.
- **Smazat z Clipsharu** v detailu ho nezavře (`stayEdit`). Přepne se na klip, který je jen v počítači, a nechá rozepsané změny i místo ve videu. Zavře se, jen když klip v počítači není.
- **Vrácený klip** z Odebraných jde do knihovny (`Clip::bring_back`). Dřív se klip, který už byl na cestě k nahrání, vrátil k tagování.
- **Čas klipu, ze kterého šla jen část:** `clipped_at` je konec poslané části (`sent_end`), ne konec celého klipu, jinak by server u multi-POV počítal špatný začátek. Nejlepší část upravená po nahrání se posílá v čase poslaného videa.
- **Chyby ze serveru** jsou kódy (`API.md`, část 3.6). Okno je překládá v `refused` (`next/ui/src/main.rs`) na `server.*`. Neznámý kód ukáže s číslem chyby, větu ze staršího serveru beze změny.
- **Klip pod otevřeným oknem nehraje** (`hush`): výběr tagů, zkratka, dotaz a podobně ho pozastaví. Po zavření čeká, pustí ho uživatel.
- Rychlost nahrávání jde ukázat v Mbit/s nebo MB/s (Nastavení → Nahrávání na Clipshare). Pod 1 Mbit/s nebo 1 MB/s se sama přepne na kbit/s nebo kB/s (`speedIn`).
- Dvojklik celou obrazovku jen zapne. Vypíná ji Esc, F nebo tlačítko, takže rychlé pozastavení a puštění klikáním ji nezruší.
- Tlačítko v editoru po kliknutí myší nedrží výběr (`mousedown` v `index.html`), takže mezerník vždycky pozastaví a pustí klip. Funguje i po posunutí hlasitosti nebo střihu. Přes Tab se tlačítka ovládají jako jinde.

### 0.2.22: hledání tagů u klipu

- Od 0.2.19 chyběla v okně ikona tužky (`ICON_PEN`), a jakmile měl seznam tagů u klipu ukázat existující tag, překreslení spadlo: smazaný text nechal starou nabídku a založený tag nešel najít. Hlídá to test `every_picture_of_the_window_is_there`.
- Tag se najde i bez háčků a čárek. Dlaždice Tagy má novou ikonu.

### 0.2.20: správa tagů, hry vedle hledání

- **Nastavení → Tagy:** všechny tagy na jednom místě podle kategorií, i s počtem klipů. Kliknutí otevře stejný formulář jako u klipu (název, barva, propojení, smazání). Bez party jsou to vlastní tagy, s více partami se vybírá, čí.
- **Hry jsou vedle hledání** a vypadají jako tagy: mají barvu svého tagu, bez tagu jsou šedé. Vybraná je první s křížkem, ostatní zeslábnou. (0.2.21; v 0.2.20 měla barvu jen vybraná.) Co se nevejde do řádku, je pod „+3“ (`fitGames`). Tlačítko „Všechny hry“ už není, filtr zruší klik na vybranou hru.
- **Hlavička bez party** říká „Vše připraveno“ a „Klipy zůstávají jen v tomhle počítači“. Když nahrávání neběží, je tam „Bez party“.

### 0.2.19: menu klipu

- **Pravé tlačítko** nabízí jen „Ukázat ve složce“ a „Smazat klip“ (rozhodnutí autora). Přehrát, upravit, kopírovat a poslat jde přímo z klipu nebo z jeho detailu. Klip, jehož soubor tu už není, nabízí místo toho „Smazat z Clipsharu“.
- **Pod tím je, co je to za soubor:** rozlišení, snímky za vteřinu, kodek, datový tok, velikost a délka. Čte se z hlavičky MP4 (`ui/src/info.rs`, do 1 ms), ffmpeg se kvůli tomu nespouští.
- **Snímky za vteřinu** jsou obvyklá hodnota; když se průměr liší, je vedle ní. Recorder neukládá snímek, dokud se na obrazovce nic nezmění, takže klip plochy má průměr nižší.
- **Klip přesunutý ze složky pryč** z Clipsharu zmizí. Zůstane jen ten, který už na Clipsharu je.
- **Návrh jedné knihovny** místo tří záložek je v `docs/prototype/knihovna.html` (jen u autora, v repu není). V aplikaci není, čeká na schválení.

### 0.2.15: klávesy, jazyk, datový tok

- **Dlouhý klip jde s hlavní klávesou:** má ji s Ctrl, takže z F5 bude Ctrl+F5. Když je obsazená, zkusí se Shift, Alt a Ctrl+Shift. Vlastní klávesa zůstane, jak je.
- **Vypnutý dlouhý klip si klávesu pamatuje** (`recording.long_was`) a jde zapnout jedním tlačítkem.
- **Instalátor se na jazyk neptá** a jazyk už nezapisuje: bere ho z Windows (`UsePreviousLanguage=no`, jinak vyhrál jazyk minulé instalace). Přepínač je i na první obrazovce úvodu.
- **Datový tok ukazoval „0×“:** dvě funkce okna se jmenovaly stejně. Hlídá to test `no_function_of_the_window_twice`.
- **Reset** nejdřív říká, že klipy zůstanou. Od 0.2.16 (rozhodnutí autora) jim zůstane i název, popis, tagy a nejlepší část (`Clip::after_reset`). Tagy party se u nich změní na vlastní, po novém přihlášení se zase spojí podle názvu nebo hry. Co čekalo na nahrání, zůstane v knihovně a samo se nepošle.

### Windows 10: skutečný stav
Hotovo 2026-12-20. Měřeno na Windows 11 s vynuceným `--capture dda`. Na skutečných Windows 10 (RTX 2060, 1 monitor 75 Hz) prošel první tester záznam, hru, zámek i uspání bez chyby a bez žlutého rámečku.
- **Černý přehrávač (opraveno v 0.2.1):** Windows 10 bez rozšíření HEVC z Microsoft Storu klip v HEVC nepřehrají, okno ukáže černo a hraje jen zvuk. Vyvoláno na Windows 11 s vypnutým HEVC v okně, na PC testera neověřeno. Recorder teď sám vybírá kodek, který Windows umí i přehrát (`encoder::playable`), tedy tam H.264. Klipy, které okno neumí (starší, z jiných programů), si na přehrání převede do H.264 vedle (`copy::show_clip`), 30 s v 1080p za 4 s a asi 45 MB. Originál zůstává. Obrázky na kartách dělá pro takové klipy ffmpeg.
- **Místo na disku:** všechny pomocné kopie (na přehrání, do schránky, zvukové stopy na mixování) jsou v `%LOCALAPPDATA%\Clipshare Next\copies`. Kopie starší než den se smažou a dohromady mají nejvýš 1 GB, nejstarší jdou první. Uklízí se při otevření okna a kolem každé nové kopie. Co se zrovna přehrává nebo čeká ve schránce, zůstane vždy, takže jeden dlouhý klip může limit dočasně překročit; smaže se, až se otevře jiný. V nastavení to schválně není.
- **Obraz:** recorder vezme Desktop Duplication (`capture/src/dda.rs`) tam, kde Windows neumí vypnout žlutý rámeček (`GraphicsCaptureSession.IsBorderRequired` chybí). Jinak zůstává WGC (`screen.rs`). Událost `capture` v logu říká, co běží a proč.
- **Kdy DDA nejde:** monitor připojený k jiné grafice, než která kóduje (některé notebooky), otočený monitor, nebo už obrazovku berou čtyři jiné programy. Pak recorder sám přejde na WGC i s rámečkem. Vyzkoušeno pěti recordery najednou.
- **Kurzor** DDA do obrazu nekreslí, kreslí ho recorder na grafice, i textový kurzor, který obrací barvy. Vedle WGC vypadá stejně.
- **Zámek, okno správce, přepnutí hry na celou obrazovku:** záznam se obnoví sám a buffer zůstane. Windows to hlásí událostí `EVENT_SYSTEM_DESKTOPSWITCH`, takže se nic pravidelně nezkouší. Vyzkoušeno přepnutím na jinou plochu na 1 a 3 s.
- **Zátěž** při hýbajícím se obrazu proti WGC: FPS stejné (69,6 a 68,5 ze 75), procesor 5 % místo 3–5 % jednoho jádra, grafika (3D) 3 % místo 2 %, paměť 38 a 37 MB.
- **Zvuk:** hru a Discord zvlášť umí Windows podle dokumentace až od sestavení 20348, běžná Windows 10 ne. Recorder to zkusí, a když to nejde, má klip jen stopy Počítač a Mikrofon. Hlasitost Windows z něj odečte (`without_volume`), jinak by při ztlumených Windows byla hra v klipu skoro neslyšet. Úplně vypnutý zvuk Windows je v klipu ticho a zvuk po uložení klipu v něm je.
- **HDR** není ani v jedné cestě, obraz se převádí na SDR.
- **Runtime Visual C++** je přímo v exe (`static_vcruntime`). Do té doby by se daemon ani recorder na čistých Windows nespustily; `dist.ps1` to hlídá.
- Neověřeno: notebook se dvěma grafikami, změna rozlišení během záznamu, hra v exkluzivní celé obrazovce.

### Další milníky
2. **Hry:** hra průběžně podle 14, „Roblox není hra“ v trayi, stránka Hry. Podmínka s oknem a `hidden_games` už jsou hotové.
3. **Party clip:** SSE v daemonu, `save {end}` do recorderu, potvrzení před nahráním. Potřebuje změny backendu od autora (viz 6).
4. **Nová knihovna podle dema:** „Čeká na tebe“, ořez před nahráním, stránka Hry, SQLite místo `queue.json`.
