# Zkušební recorder

Nahrává celý monitor do krátkého bufferu a na klávesu uloží posledních 30 s jako MP4. Bez okna, sítě a přihlášení. Návrh i výsledky měření jsou v [`docs/recorder.md`](../docs/recorder.md).

## Spuštění

Z `client/`, v „Developer PowerShell for VS“:

```powershell
cargo build --release -p clipshare-capture
```

```powershell
.\target\release\clipshare-capture.exe
```

Klip uloží **F8**. Když F8 drží jiný program (třeba NVIDIA), vezme se F9 nebo F7 a recorder to napíše. Pípnutí znamená uloženo. Když se klip neuloží, nepípne nic a důvod je v okně recorderu. Když klipneš znovu dřív než za 30 s, nový klip začne tam, kde skončil předchozí, takže nic není dvakrát. Název souboru je čas, kdy jsi klávesu zmáčkl. Klipy jsou ve `Videa\Clipshare`, konec je Ctrl+C. Ostatní volby ukáže `--help`.

Další dvě klávesy jdou zapnout: `--long-key` uloží delší klip (`--long-len`, výchozí 120 s) a `--party-key` klip se zvukem party clipu.

Zvuk po uložení vybere `--sound` (seznam ukáže `--help`, jde i cesta k vlastnímu zvuku do 5 s), pro party clip `--party-sound`, hlasitost `--volume` (0 až 100). Garmin je nahrávka (`sounds/garmin.pcm`: mono, 16 bitů, 48 kHz), ostatní zvuky recorder skládá sám. Do souborů je vypíše `cargo test -p clipshare-capture sounds_to_files -- --ignored`. `--probe-sound <soubor>` jen zkontroluje vlastní zvuk, `--play-sound <zvuk>` ho jen přehraje.

Hlasitost v klipu nastaví `--mix 100,100,100` (počítač, Discord, mikrofon, každý 0 až 200 %). `--probe` vypíše kodeky, které grafika opravdu umí, obrazovku a mikrofony, `--levels` průběžně hlasitost všech tří.

Clipshare Next spouští recorder s `--ipc` (docs/recorder.md, část 15). Události píše jako JSON řádky na stdout, příkazy čte ze stdin:

| Příkaz | Co udělá |
|---|---|
| `save [clip\|long\|party]` | uloží klip |
| `release` | pustí všechny klávesy |
| `key <clip\|long\|party> [zkratka]` | nastaví klávesu, bez zkratky ji vypne (u `clip` vezme výchozí) |
| `sound <clip\|party> <hlasitost> <zvuk>` | změní zvuk po uložení |
| `mix <počítač>,<Discord>,<mikrofon>` | změní hlasitost v klipu |
| `mic off\|default\|<id>` | vypne nebo přepne mikrofon |
| `tracks on\|off` | ukládat i hru, Discord, ostatní programy a mikrofon jako samostatné stopy (výchozí vypnuto); buffer začne znovu |
| `game [pid]` | se stopami: který program je hra; bez čísla žádný |
| `quit` | skončí |

Se stopami přijde událost `playing` (`{"ev":"playing","pids":[…]}`) na začátku a pokaždé, když začne hrát nový program. Daemon mezi nimi najde hru a odpoví příkazem `game`. Klip má hotový mix a za ním stopy hry, Discordu, ostatních programů a mikrofonu (docs/recorder.md, část 4).

Nahrává se i mikrofon, vypne ho `--no-mic`. Klip má rozlišení a snímkovou frekvenci podle monitoru. Když ti hra jede pomalu, zkus `--height 720 --fps 60 --bitrate 7`. Kodek vynutí `--codec`.

Obraz se bere přes Windows.Graphics.Capture (Windows 11), nebo přes Desktop Duplication tam, kde Windows neumí vypnout žlutý rámeček (Windows 10). Recorder si vybere sám a řekne to událostí `capture` (`way`: `wgc` nebo `dda`); vynutit jde `--capture dda` nebo `--capture wgc`.

## Postup testování

Jdi po řadě. Když něco neprojde, další krok nemá smysl, napiš, co se stalo, a přilož text z okna recorderu. Nejdůležitější jsou kroky 1 až 3, asi 40 minut dohromady.

**Před začátkem** vypni NVIDIA Instant Replay (výchozí zkratka `Alt+Shift+F10`), ať nenahrávají oba. Klávesu F8 si NVIDIA může nechat i potom, recorder proto vezme F9. Klipy z recorderu se nikam nenahrají.

**1. Plocha, 5 minut**
- Spusť recorder, pusť hudbu, 30 s mluv do mikrofonu a hýbej okny. Zmáčkni klávesu, kterou recorder vypsal.
- Projde, když: pípne to, klip má 30–31 s, slyšíš hudbu i sebe a obraz je plynulý.

**2. Hra, 15 minut**
- Zahraj si hru, kterou běžně hraješ, ideálně ve voicu s někým. Ulož aspoň 3 klipy, jeden z nejrychlejší scény.
- Projde, když: klávesa ve hře funguje, obraz není rozkostičkovaný, zvuk sedí (výstřel a záblesk zároveň) a je slyšet hra, kamarád i ty ve správné hlasitosti.
- Ukonči recorder přes Ctrl+C a opiš poslední řádek: kolik FPS měl klip, když se obraz hýbal, a kolik snímků chybělo.

**3. FPS proti NVIDIA, 20 minut**
- Postup je níže. **Tohle rozhoduje, jestli pokračovat.**

**4. Co se může pokazit, 15 minut**

Recorder nech běžet a po každé změně počkej 35 s a ulož klip. Recorder může napsat, že se nahrávání přerušilo a spouští se znovu, to je v pořádku. Klip potom musí fungovat.
- Alt+Tab ze hry a zpátky
- změna rozlišení nebo přepnutí hry do celé obrazovky
- přepnutí na jiná sluchátka nebo mikrofon, i Bluetooth
- uspání a probuzení počítače

**5. Dlouhý večer**
- Nech recorder běžet 2–3 hodiny při hraní. Ve Správci úloh sleduj paměť `clipshare-capture.exe`, má zůstat pod 100 MB. Na konci zkontroluj, že i v posledním klipu zvuk sedí s obrazem.

**6. Kamarádi**
- Pošli `target\release\clipshare-capture.exe` někomu s AMD a někomu s RTX 40 nebo novější. Stačí jim krok 1 a 2. Zajímá nás, jaký kodek recorder vypíše na začátku a jestli jde klip přehrát.
- Windows ukáže „Neznámý vydavatel“, exe není podepsané.
- Řekni jim, že se nahrává celá obrazovka i mikrofon a že klipy zůstávají jen u nich.

## Jak změřit FPS proti NVIDIA

Asi 20 minut. Potřebuješ [CapFrameX](https://www.capframex.com/) (zdarma). Ve výchozím nastavení měří 20 s po stisku **F11** a výsledek uloží do `Dokumenty\CapFrameX\Captures`.

1. **Hra:** scéna, která jde přesně zopakovat a hýbe se. V CS2 třeba mapa „CS2 FPS Benchmark“ ze Steam Workshopu, která sama proletí stejnou trasu. Vypni limit FPS (v CS2 `fps_max 0`), V-Sync a G-Sync.
2. **NVIDIA:** Instant Replay nastav jako tady: 30 s, 60 FPS, 15 Mbit/s, rozlišení podle hry.
3. **Měř střídavě, třikrát dokola:** NVIDIA, Clipshare, NVIDIA, Clipshare, NVIDIA, Clipshare. Pokaždé spusť trasu znovu a F11 zmáčkni ve stejném okamžiku.
   - **NVIDIA:** Instant Replay zapnutý (Alt+Shift+F10), recorder vypnutý.
   - **Clipshare:** Instant Replay vypnutý, recorder spuštěný.
4. V každém měření jednou ulož klip, ať je vidět, jestli se hra nezasekne.

**Nikdy nenech běžet oba najednou**, dělí se o stejný enkodér. Střídání vyrovná, že se počítač během měření zahřívá. Měření bez nahrávání není nutné: ukáže, kolik ubírají oba, ale na rozhodnutí stačí porovnat je mezi sebou.

**Výsledek:** v CapFrameX v záložce Analysis porovnej **průměr** a **1% low**, nebo pošli soubory z `Captures` a pořadí, ve kterém jsi měřil. **Dobře je, když Clipshare ztratí nejvýš o 2 % víc než NVIDIA** (menší rozdíl je šum) a recorder na konci vypíše skoro 60 FPS. Když hra běží nad 60 FPS a recorder vypíše pod 55, něco je špatně.

Nakonec si klip z rychlé scény pusť vedle klipu z NVIDIA a porovnej obraz.
