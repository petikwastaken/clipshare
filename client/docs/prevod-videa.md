# Clipshare klient – převod videa před uploadem

Dec 4, 2026 · @Andrew

Klient sám převede každý nový klip ze ShadowPlay do AV1 (nebo HEVC) na grafice uživatele a teprve pak ho nahraje do Clipsharu. Cíl je zhruba třetinová velikost při kvalitě, na které divák rozdíl na první pohled nepozná (VMAF \~90–93).

## Cíl a rozsah

Klient je desktopová aplikace pro Windows 11. Hráči mají novou grafiku a ShadowPlay (NVIDIA App), Linux a staré počítače nejsou cílová skupina.

- **Dělá:** hlídá složku ShadowPlay, převádí nové klipy na grafice uživatele, nahrává je do Clipsharu a nastaví čas natočení.
- **Nedělá:** nemaže originály, nemění hry ani nastavení ShadowPlay, nepřevádí nic na serveru.
- **Kvalita:** cíl VMAF \~85–93 proti originálu. Divák nemá na první pohled poznat, že je video komprimované.
- **Velikost:** cíl \~30–45 % originálu. ShadowPlay nahrává H.264 kolem 10 Mbit/s, výsledek má mít \~3–4,5 Mbit/s.
- **Nástroj:** přibalené ffmpeg (build s NVENC, AMF, QSV, libsvtav1 a libvmaf), volané jako samostatný proces.

## Postup

Každý klip projde těmito kroky. Stav každého klipu se ukládá (fronta v lokální SQLite nebo JSON), aby restart aplikace nic neztratil ani nenahrál dvakrát.

1. **Nový soubor:** hlídat složku ShadowPlay rekurzivně (výchozí `%USERPROFILE%\Videos`, cesta nastavitelná), jen `.mp4`.
2. **Hotový zápis:** soubor je hotový, když se jeho velikost 5 s nemění a jde otevřít pro čtení bez sdíleného zámku.
3. **Rozbor:** `ffprobe` zjistí kodek, rozlišení, fps, datový tok, délku, zvukové stopy a `creation_time`.
4. **Rozhodnutí:** podle pravidel v sekci „Kontrola výsledku“ buď převést, nebo nahrát originál.
5. **Převod:** nejlepším dostupným enkodérem (sekce „Výběr enkodéru“) do dočasného souboru.
6. **Kontrola:** ověřit výstup (délka, velikost, volitelně VMAF). Při chybě zkusit další enkodér v pořadí, nakonec nahrát originál.
7. **Upload:** multipart upload do Clipsharu (sekce „Nahrání do Clipsharu“).
8. **Metadata:** `POST /api/clip/edit` s `clipped_at` z originálu a výchozím titulkem.
9. **Úklid:** smazat dočasný převedený soubor. Originál zůstává.

## Výběr enkodéru

Klient vezme první enkodér z pořadí, který na daném počítači projde zkušebním převodem. AV1 má přednost, protože je při stejné kvalitě o \~10–15 % menší než HEVC a prohlížeče ho umí přehrát i softwarově.

| Pořadí | Enkodér ffmpeg | Hardware | Kodek |
| --- | --- | --- | --- |
| 1 | `av1_nvenc` | NVIDIA RTX 40 a novější | AV1 |
| 2 | `av1_amf` | AMD RX 7000 a novější | AV1 |
| 3 | `av1_qsv` | Intel Arc, Core Ultra | AV1 |
| 4 | `hevc_nvenc` | NVIDIA GTX 10 a novější (RTX 20, RTX 30) | HEVC |
| 5 | `hevc_amf` | AMD RX 400 a novější | HEVC |
| 6 | `hevc_qsv` | Intel iGPU 7. gen a novější | HEVC |
| 7 | `libsvtav1` | jen CPU | AV1 |

**Detekce:** seznam z `ffmpeg -encoders` nestačí, protože build obsahuje všechny enkodéry bez ohledu na hardware. Pro každý kandidát spustit krátký zkušební převod a vzít první, který skončí s kódem 0:

```
ffmpeg -hide_banner -v error -f lavfi -i color=black:s=1920x1080:r=60 -frames:v 30 -c:v <enkodér> -f null -
```

Výsledek uložit do nastavení a znovu ho zjistit jen po změně ovladače nebo grafiky, nebo na tlačítko „Znovu zjistit“. V nastavení dát uživateli možnost enkodér vybrat ručně.

## Příkazy ffmpeg

Všechny příkazy mají společný základ a liší se jen částí `<video>`. Hodnoty kvality jsou **výchozí odhady** a musí se zkalibrovat (viz konec sekce).

```
ffmpeg -hide_banner -y -i "<vstup>.mp4" -map 0:v:0 -map 0:a? <video> -g <2×fps> -c:a copy -map_metadata 0 -movflags +faststart "<dočasný výstup>.mp4"
```

- `-g <2×fps>`: klíčový snímek každé 2 s (při 60 fps `-g 120`), aby přetáčení v přehrávači bylo rychlé.
- `-c:a copy`: zvuk se nepřevádí. ShadowPlay ukládá AAC, často ve dvou stopách (hra a mikrofon), obě zůstanou.
- `-movflags +faststart`: index MP4 na začátek souboru, aby přehrávání začalo dřív, než se stáhne celý soubor. **Povinné.**
- `-map_metadata 0`: zachovat `creation_time` z originálu.
- Rozlišení a fps se nemění.
- Limit datového toku `-maxrate 6M -bufsize 12M` hlídá, aby ani akční scéna nepřesáhla \~6 Mbit/s a stream nesekal.

| Enkodér | Část `<video>` |
| --- | --- |
| `av1_nvenc` | `-c:v av1_nvenc -preset p6 -tune hq -rc vbr -cq 34 -b:v 0 -maxrate 6M -bufsize 12M -spatial-aq 1 -temporal-aq 1 -rc-lookahead 32` |
| `av1_amf` | `-c:v av1_amf -usage transcoding -quality quality -rc qvbr -qvbr_quality_level 28 -maxrate 6M -bufsize 12M` |
| `av1_qsv` | `-c:v av1_qsv -preset slower -global_quality 30 -maxrate 6M -bufsize 12M` |
| `hevc_nvenc` | `-c:v hevc_nvenc -preset p6 -tune hq -rc vbr -cq 28 -b:v 0 -maxrate 6M -bufsize 12M -spatial-aq 1 -temporal-aq 1 -rc-lookahead 32 -tag:v hvc1` |
| `hevc_amf` | `-c:v hevc_amf -usage transcoding -quality quality -rc qvbr -qvbr_quality_level 26 -maxrate 6M -bufsize 12M -tag:v hvc1` |
| `hevc_qsv` | `-c:v hevc_qsv -preset slower -global_quality 26 -maxrate 6M -bufsize 12M -tag:v hvc1` |
| `libsvtav1` | `-c:v libsvtav1 -preset 8 -crf 38 -pix_fmt yuv420p10le -svtav1-params mbr=6000` |

- `-tag:v hvc1` u HEVC je povinné, jinak Safari a některé přehrávače soubor nepřehrají.
- Názvy voleb AMF a QSV se mezi verzemi ffmpeg liší. Ověřit přes `ffmpeg -h encoder=<enkodér>` s přibalenou verzí.

**Kalibrace:** na 3–5 skutečných klipech (CS2, něco tmavého, něco s trávou nebo částicemi) změřit VMAF pro několik hodnot `-cq` / `qvbr_quality_level` / `global_quality` / `-crf` a nastavit je tak, aby vycházel VMAF 90–93. Měření VMAF proti originálu:

```
ffmpeg -i "<převedený>.mp4" -i "<originál>.mp4" -lavfi "[0:v]setpts=N/60/TB[d];[1:v]setpts=N/60/TB[r];[d][r]libvmaf=n_threads=8:n_subsample=2" -f null -
```

Obě videa se zarovnávají podle pořadí snímku (`setpts=N/60/TB`). ShadowPlay má proměnlivé časové značky a bez toho vychází VMAF nesmyslně nízko (naměřeno 72 místo 97).

## Kontrola výsledku a přeskočení převodu

**Nepřevádět, nahrát originál**, když platí cokoli z tohoto:

- Originál už je AV1 nebo HEVC.
- Datový tok originálu je pod 5 Mbit/s (převod by ušetřil málo a stál kvalitu).
- Uživatel má převod v nastavení vypnutý.

**Po převodu ověřit** a při selhání zkusit další enkodér v pořadí, nakonec nahrát originál:

- ffmpeg skončil s kódem 0 a výstup jde přečíst přes `ffprobe`.
- Délka výstupu se od originálu liší nejvýš o 0,5 s.
- Výstup má nejvýš 80 % velikosti originálu. Jinak převod nemá smysl a nahraje se originál.
- Volitelně (nastavení „Kontrolovat kvalitu“, ve výchozím stavu vypnuto): VMAF aspoň 88, jinak nahrát originál. Měření trvá zhruba jako klip sám, proto není výchozí.

## Nahrání do Clipsharu

Klient použije stejné API jako web (`API.md`, sekce 8 a 9.1). Upload jde po částech přímo do R2 přes předpodepsané URL, server přenáší jen malé JSON požadavky.

1. `POST /api/upload/start` s `{"filename": "<název>.mp4", "duration": <sekundy z ffprobe výstupu>}` → `uploadId`, `key`. Povolené přípony jsou `.mp4` a `.webm`.
2. Pro každou část (8 MiB, poslední může být menší, nejvýš 10 000 částí): `POST /api/upload/part-url` s `{uploadId, key, partNumber}` → `url`, pak `PUT` surových bajtů na `url` a uložit hlavičku `ETag`. URL platí 15 minut, takže si ji klient žádá těsně před odesláním každé části.
3. `POST /api/upload/complete` s `{uploadId, key, parts: [{PartNumber, ETag}]}` → `clip_id` (je to `public_id` klipu).
4. `POST /api/clip/edit` s `{public_id, title, clipped_at}`. `clipped_at` je `creation_time` originálu (nebo čas změny souboru) ve formátu ISO 8601 s časovou zónou. Bez tohoto kroku zůstane klip ve stavu `uploaded` a jako čas natočení se uloží čas uploadu.

- Části nahrávat 3–4 najednou. Neúspěšnou část opakovat až 5× s rostoucí pauzou.
- Výchozí titulek: název hry ze složky ShadowPlay a datum, např. „Counter-strike 2 – 4. 12. 2026 18:12“. Uživatel ho pak upraví na webu.
- Náhled (`/api/clip/thumbnail`) zatím neřešit, web ho umí vytvořit později.

## Běh na pozadí během hraní

Hardwarový enkodér (NVENC, AMF, QSV) je samostatný čip v grafice, takže převod snižuje FPS ve hře jen minimálně. Převod na CPU (`libsvtav1`) ale hru zpomalí.

- Převádět vždy jen jeden klip najednou, proces ffmpeg spouštět s nízkou prioritou (`BELOW_NORMAL_PRIORITY_CLASS`).
- Převod na CPU odložit, dokud běží hra na celé obrazovce nebo je zatížení CPU nad 50 %. Hardwarový převod může běžet hned.
- Upload omezit volitelným limitem rychlosti (např. 50 % uplinku), aby nezvyšoval ping ve hře.
- Ikona v oznamovací oblasti ukazuje frontu: čeká, převádí (s procenty z `-progress pipe:1`), nahrává, hotovo, chyba.
- Po dokončení oznámení s odkazem na klip v Clipsharu.

## Otevřené otázky

- [ ] **Přihlášení klienta.** Web používá cookie `relace` z Discord OAuth s platností 24 h. Desktopový klient potřebuje dlouhodobý osobní token (např. `Authorization: Bearer` jako bot, ale pro uživatele). To je změna backendu, kterou dělá autor projektu, ne AI. Do té doby klient nemůže nahrávat.
- [ ] **Kodek na backendu.** Backend podle kódu kodek nekontroluje, jen příponu `.mp4` / `.webm`. Ověřit upload AV1 i HEVC souboru na vývojovém serveru.
- [ ] **Zvukové stopy.** Prohlížeč přehraje jen první stopu. Rozhodnout, jestli hru a mikrofon sloučit do jedné (`amix`), nebo nechat obě jako dnes.
- [ ] **Kalibrace kvality** na skutečné RTX 40 / RTX 30 / AMD grafice podle sekce „Příkazy ffmpeg“.
- [ ] **Licence ffmpeg.** Přibalený build s libx264/x265 je GPL. Buď použít LGPL build (stačí, x264/x265 klient nepotřebuje), nebo dodržet GPL.

## Naměřená data

Změřeno 4. 12. 2026 na klipu z CS2 ze ShadowPlay: 100 s, 1728×1080, 60 fps, H.264, \~10 Mbit/s, 116 MiB. Převod běžel na CPU notebooku T14 Gen 3 (Ryzen 5, profil performance, na nabíječce). Hardwarové enkodéry naměřené nejsou: NVENC by měl být \~5–10× rychlejší (100s klip za \~10–20 s) a dát o \~10–25 % větší soubory než CPU při stejném VMAF.

| Převod | Velikost | VMAF | Čas převodu |
| --- | --- | --- | --- |
| AV1 SVT preset 8, CRF 30 | 89 % | 97,2 | 94 s |
| AV1 SVT preset 6, CRF 32 | 68 % | 96,9 | 183 s |
| AV1 SVT preset 8, CRF 35 | 59 % | 95,8 | 92 s |
| VP9 CRF 34 | 69 % | 95,8 | 322 s |
| HEVC x265 medium, CRF 24 | 49 % | 93,1 | 183 s |
| HEVC x265 medium, CRF 27 | 32 % | 89,3 | 164 s |
| H.264 x264 slow, CRF 20 | 101 % | 96,5 | 124 s |
| H.264 x264 slow, CRF 23 | 69 % | 94,2 | 114 s |
| H.264 x264 medium, CRF 23 | 71 % | 94,3 | 84 s |

Závěry pro klienta: VP9 a převod do H.264 nemají smysl. AV1 na VMAF \~90 nebylo změřené, odhad je 30–40 % velikosti.

## Odchylky v klientovi

Dokument vznikl mimo tuhle práci. Kde se liší od toho, na čem jsme se domluvili, platí dohoda (a pravidla klienta):

- **Jen AV1.** HEVC enkodéry (`hevc_nvenc`, `hevc_amf`, `hevc_qsv`) se nepoužívají. Bez AV1 na grafice převádí `libsvtav1` na procesoru.
- **Převod až po hře.** Během hry se nic nepřevádí ani nenahrává (ani hardwarově), ffmpeg běží s `IDLE_PRIORITY_CLASS`.
- **Přihlášení** je přes Discord s klíčem desktop relace na 14 dní (`docs/backend-zmeny.md`), ne otevřená otázka.
- **Zdroje klipů:** ShadowPlay, Medal, SteelSeries i AMD Adrenalin, ne jen ShadowPlay. Hotový soubor pozná podle pravidla 4 v pravidlech klienta (2 s beze změny + atom `moov`).
- **Náhled:** animovaný GIF jako na webu (`next/daemon/src/gif.rs`).
- **Rozbor videa** dělá `ffmpeg -i` (výpis streamů), `ffprobe` se nepřibaluje.
- **AV1 a HEVC nad 15 Mbit/s se převádějí taky** (od 0.1.1). AMD Adrenalin umí nahrávat rovnou v AV1 s 30+ Mbit/s a klient takový klip dřív nahrál celý.
- **Strop datového toku** je 10 Mbit/s do 1080p60 a 12 Mbit/s pro víc (120 fps, 1440p), ne 6 Mbit/s. `libsvtav1` má CRF 32. Hodnoty kvality u grafických enkodérů zůstávají z dokumentu, změřené nejsou.
- **Pojistka stropu:** když má výsledek přes 1,3× strop, zkusí se další enkodér (grafika → procesor).
- **Enkodér:** všechny fungující se zjistí jednou a uloží do `%LOCALAPPDATA%\Clipshare Next\encoders.json`. Znovu se zjistí na „Znovu zjistit“ v nastavení, nebo když selžou všechny (třeba po výměně ovladače).
- **Zatím neuděláno:** VMAF kontrola (volitelná, ve výchozím stavu vypnutá), paralelní upload částí s opakováním, limit rychlosti uploadu, výchozí titulek a procenta převodu v trayi.

## Naměřeno na klientovi (4. 12. 2026)

30 s z klipu CS2 ze ShadowPlay (1728×1080, ~60 fps, H.264 9,8 Mbit/s, 34 MB), PC s RTX 3050 (AV1 hardwarově neumí). VMAF proti originálu podle postupu výše; strop měření u tohoto klipu je 97,7 (originál proti sobě).

| Převod | Velikost | VMAF | Čas převodu 30 s |
| --- | --- | --- | --- |
| **AV1 SVT preset 8, CRF 38, mbr 6000 (klient)** | **34 %** | **87,3** | 22 s |
| AV1 SVT preset 8, CRF 38, mbr 9000 | 37 % | 87,8 | 21 s |
| AV1 SVT preset 8, CRF 34, bez stropu | 49 % | 88,7 | 21 s |
| AV1 SVT preset 8, CRF 32, mbr 6000 | 43 % | 87,8 | 21 s |
| HEVC NVENC p6, CQ 28, 6M (dokument) | 49 % | 86,0 | 11 s |
| HEVC NVENC p6, CQ 24, 6M | 57 % | 86,2 | 11 s |
| HEVC NVENC p6, CQ 24, bez stropu | 111 % | 89,5 | 11 s |

Závěry:
- Rychlá akce z CS2 je těžká: VMAF se nad ~88 nedostane ani při polovině velikosti, cíl 90–93 u takového klipu nedává smysl. Strop 6 Mbit/s kvalitu skoro neomezuje.
- AV1 na CPU je proti HEVC NVENC menší (34 % proti 49 %) a lepší (87,3 proti 86,0), jen dvakrát pomalejší. Klient zůstává u AV1 s hodnotami z dokumentu.

### Rychlost SVT-AV1 (stejný klip, 30 s, CPU s 12 vlákny)

Brzdí převod do 10 bitů a preset 8. Dekódování originálu na grafici (`-hwaccel`) nepomáhá, CPU dekóduje 30 s za 1,6 s. Preset 12 už není rychlejší než 10.

| Nastavení (CRF 38) | Průměrný tok | VMAF | Čas 30 s |
| --- | --- | --- | --- |
| preset 8, 10 bit, mbr 6000 (dokument) | 3,2 Mbit/s | 87,3 | 20–22 s |
| preset 8, 8 bit, mbr 6000 | 3,2 Mbit/s | 87,2 | 16 s |
| **preset 10, 8 bit, mbr 6000 (klient)** | **3,2 Mbit/s** | **85,8** | **9,2 s** |
| preset 10, 10 bit, mbr 4000 | 2,5 Mbit/s | 84,3 | 13 s |
| preset 10, 10 bit, mbr 3000 | 2,0 Mbit/s | 82,1 | 13 s |
| preset 10, 10 bit, mbr 2000 | 1,4 Mbit/s | 74,6 | 13 s |
| preset 10, 8 bit, 720p | – | – | 5,7 s |

### Strop a CRF (16. 12. 2026, SVT-AV1 4.3, preset 10, 8 bit)

Nahrazuje závěr výše, že strop 6 Mbit/s kvalitu neomezuje: u 120 fps a Rocket League ji omezoval hodně.

| Klip | CRF 38, 6000 (dřív) | CRF 32, 8000 | CRF 32, 10000 | CRF 32, 12000 |
| --- | --- | --- | --- | --- |
| World of Tanks, 1080p120, AV1 32 Mbit/s (Adrenalin), 60 s | 5,7 Mbit/s, VMAF 83,0 | – | – | **11,6 Mbit/s, VMAF 93,8** |
| Rocket League, 1728×1080, 60 fps, H.264 20 Mbit/s, 20 s | 4,5 Mbit/s, VMAF 85,3 | 6,0 Mbit/s, VMAF 89,1 | **8,1 Mbit/s, VMAF 91,5** | 10,2 Mbit/s, VMAF 93,0 |
| REPO, 1728×1080, 60 fps, H.264 10 Mbit/s, 20 s | 1,4 Mbit/s, VMAF 93,1 | 2,2 Mbit/s, VMAF 94,3 | – | 2,3 Mbit/s, VMAF 94,3 |
| RUST, 1728×1080, 60 fps, H.264 9 Mbit/s, 20 s | 0,6 Mbit/s, VMAF 96,2 | 0,9 Mbit/s, VMAF 96,7 | – | 0,9 Mbit/s, VMAF 96,7 |

Tučně je nastavení klienta. Převod trvá stejně dlouho jako dřív (60 s klip 1080p120 za 57 s).

### SVT-AV1 4.3 (vlastní ffmpeg z `ffmpeg/build.sh`)

Stejné nastavení (preset 10, CRF 38, mbr=6000), 10 s klip 1080p60 H.264 20 Mbit/s: SVT-AV1 3.x (gyan 7.1.1) 4,2 s, 7 949 kB, VMAF 91,75; SVT-AV1 4.3 3,5 s, 7 035 kB, VMAF 91,80. Preset 9: 5,7 s, VMAF 92,6; preset 8: 6,0 s, VMAF 93,0. Varování SVT 4.x, že preset 10 a vyšší je pro automatizaci, kvalitu nezhoršuje, preset 10 zůstává.
