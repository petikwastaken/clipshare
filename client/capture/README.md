# Recorder

`clipshare-capture.exe` nahrává celou obrazovku a zvuk do krátkého bufferu a na klávesu uloží posledních pár vteřin jako MP4. Nemá okno, síť ani přihlášení. Běžně ho spouští daemon Clipshare (`--ipc`), jde ale spustit i ručně z konzole, třeba kvůli měření. Návrh a výsledky měření jsou v [`docs/recorder.md`](../docs/recorder.md).

## Jak to funguje

1. **Obraz** (`screen.rs`, `dda.rs`): Windows.Graphics.Capture na Windows 11, Desktop Duplication tam, kde Windows neumí vypnout žlutý rámeček (Windows 10). Recorder si vybere sám, vynutit jde `--capture wgc` nebo `--capture dda`.
2. **Převod** (`video.rs`, `encoder.rs`, `codec.rs`): barvy převede grafika a obraz jde rovnou do jejího enkodéru přes Media Foundation. Snímky neopustí paměť grafiky.
3. **Zvuk** (`audio.rs`): zvuk počítače a mikrofon na stejných hodinách jako obraz. Každý klip má hotový mix, na přání i samostatné stopy.
4. **Buffer** (`buffer.rs`): hotové snímky jsou v krátkých souborech na disku, v paměti je jen jejich rejstřík.
5. **Klip** (`mp4.rs`): po stisku klávesy se z bufferu složí MP4, nic se znovu nepřevádí.

## Spuštění ručně

Z `client/`, v „Developer PowerShell for VS“:

```powershell
cargo build --release -p clipshare-capture
```

```powershell
.\target\release\clipshare-capture.exe
```

Klip uloží **F8**. Když ji drží jiný program, vezme se F9 nebo F7 a recorder to napíše. Zvuk znamená uloženo. Když se klip neuloží, je ticho a důvod je v konzoli. Klipy jsou ve `Videa\Clipshare`, konec je Ctrl+C.

| Volba | Co dělá |
|---|---|
| `--len` | délka klipu ve vteřinách (výchozí 30) |
| `--long-key`, `--long-len` | druhá klávesa pro delší klip (výchozí 120 s) |
| `--party-key` | klávesa pro klip se zvukem party clipu |
| `--height`, `--fps`, `--bitrate`, `--codec` | kvalita; pro pomalejší počítač `--height 720 --fps 60 --bitrate 7` |
| `--monitor` | která obrazovka, výchozí je hlavní |
| `--no-mic`, `--mic` | bez mikrofonu, nebo jiný než výchozí |
| `--mix 100,100,100` | hlasitost počítače, Discordu a mikrofonu v klipu, každá 0 až 200 % |
| `--tracks` | ukládat i samostatné stopy |
| `--sound`, `--party-sound`, `--volume` | zvuk po uložení (i vlastní soubor do 5 s) a jeho hlasitost 0 až 100 |

Všechny volby ukáže `--help`. Tyhle jen něco zjistí a skončí: `--probe` (kodeky, které grafika opravdu umí, obrazovky a mikrofony), `--probe-sound <soubor>` (zkontroluje vlastní zvuk), `--play-sound <zvuk>` (přehraje ho). `--sound-length` a `--cut-sound` zjistí délku zvuku a vystřihnou z něj část, `--levels` průběžně vypisuje hlasitost všech tří zdrojů.

Garmin je nahrávka (`sounds/garmin.pcm`: mono, 16 bitů, 48 kHz), ostatní zvuky recorder skládá sám. Do souborů je vypíše `cargo test -p clipshare-capture sounds_to_files -- --ignored`.

## Domluva s daemonem

S `--ipc` píše recorder události jako JSON řádky na stdout (jen kódy, texty má okno) a příkazy čte ze stdin. Zavřený stdin ho ukončí.

| Příkaz | Co udělá |
|---|---|
| `save [clip\|long\|party]` | uloží klip |
| `release` | pustí všechny klávesy |
| `key <clip\|long\|party> [zkratka]` | nastaví klávesu, bez zkratky ji vypne (u `clip` vezme výchozí) |
| `sound <clip\|party> <hlasitost> <zvuk>` | změní zvuk po uložení |
| `mix <počítač>,<Discord>,<mikrofon>` | změní hlasitost v klipu |
| `mic off\|default\|<id>` | vypne nebo přepne mikrofon |
| `tracks on\|off` | ukládat i samostatné stopy (výchozí vypnuto); buffer začne znovu |
| `game [pid]` | se stopami: který program je hra; bez čísla žádný |
| `screens` | změnily se připojené monitory; když se má nahrávat jiný, přijde `monitor_changed` |
| `quit` | skončí |

Se stopami přijde událost `playing` (`{"ev":"playing","pids":[…]}`) na začátku a pokaždé, když začne hrát nový program. Daemon mezi nimi najde hru a odpoví příkazem `game`. V klipu je pak hotový mix a za ním hra, Discord, ostatní programy a mikrofon (docs/recorder.md, část 4).

## Co vyzkoušet po větší změně

Recorder nech běžet, po každé změně počkej 35 s a ulož klip. Nahrávání se smí přerušit a začít znovu, klip potom ale musí fungovat.

- Alt+Tab ze hry a zpátky, změna rozlišení, přepnutí hry do celé obrazovky
- přepnutí na jiná sluchátka nebo mikrofon, i Bluetooth
- uspání a probuzení počítače
- 2–3 hodiny hraní: paměť zůstane pod 100 MB a i v posledním klipu sedí zvuk s obrazem

Druhý nahrávač (NVIDIA Instant Replay) při tom vypni, oba by se dělily o stejný enkodér.

## Jak změřit FPS proti NVIDIA

Asi 20 minut. Potřebuješ [CapFrameX](https://www.capframex.com/) (zdarma). Ve výchozím nastavení měří 20 s po stisku **F11** a výsledek uloží do `Dokumenty\CapFrameX\Captures`.

1. **Hra:** scéna, která jde přesně zopakovat a hýbe se. V CS2 třeba mapa „CS2 FPS Benchmark“ ze Steam Workshopu, která sama proletí stejnou trasu. Vypni limit FPS (v CS2 `fps_max 0`), V-Sync a G-Sync.
2. **NVIDIA:** Instant Replay nastav jako tady: 30 s, 60 FPS, stejný datový tok a rozlišení.
3. **Měř střídavě, třikrát dokola:** NVIDIA, Clipshare. Pokaždé spusť trasu znovu a F11 zmáčkni ve stejném okamžiku. Nikdy nenech běžet oba najednou. Střídání vyrovná, že se počítač během měření zahřívá.
4. V každém měření jednou ulož klip, ať je vidět, jestli se hra nezasekne.

V CapFrameX v záložce Analysis porovnej **průměr** a **1% low**. **Dobře je, když Clipshare ztratí nejvýš o 2 % víc než NVIDIA** (menší rozdíl je šum) a recorder na konci vypíše skoro 60 FPS.
