# Clipshare — Brand Identity & Frontend Design System

**Verze:** 2.0 (listopad 2026, paleta D4)  
**Předchozí verze:** `backups/clipshare-brand-identity-v1-2.md`  
**Stav:** zvolený výchozí brand směr pro implementaci; finální logo/typografii ověřit v reálném UI.  
**Primární jazyk produktu:** čeština, s možností pozdější lokalizace.  
**Primární prostředí:** desktopový web; responzivní použití na menších obrazovkách.

> **Hlavní myšlenka:** Clipshare odstraňuje zbytečné tření při sdílení video klipů. Má působit jako úleva od limitů a komplikací, ale jeho ovládání má být okamžitě povědomé lidem zvyklým na Discord a podobné komunitní aplikace. Produkt je přátelský a jednoduchý; značka má vlastní, výraznou identitu.

---

## 1. Základ značky

### Poslání

Umožnit lidem sdílet klipy jednoduše a bez zbytečných překážek.

### Základní pocity

- **Freedom:** sdílení nemá být frustrující překážková dráha.
- **Familiarity:** rozložení a ovládání se mají rychle naučit; uživatel se má cítit jako doma.
- **Unity:** klipy a odkazy mají být přehledně na jednom místě.
- **Confidence:** rozhraní dává jasně najevo, co se právě děje a co má uživatel udělat dál.

### Osobnost značky

Moderní, technická, sebevědomá, přístupná a trochu nekompromisní. Ne chladný enterprise software, ne dětská aplikace a ne přehnaně futuristický gaming launcher.

### Principy designu

1. **Známé UX, vlastní identita.** Inspirovat se srozumitelností a navigačními vzorci Discordu, ne kopírovat jeho přesné barvy, logo, ikony, názvy ani celý vzhled.
2. **Obsah je hlavní.** Náhledy klipů, názvy, délka, velikost a akce musí být čitelnější než dekorace.
3. **Barva má funkci a každá barva jen jednu.** Bílá = vybrané, žlutá = tvůj cíl a radost, fialová = Clipshare právě pracuje, oranžová = varování. Všechno ostatní je neutrální šedá.
4. **Každá akce má reakci.** Upload, kopírování odkazu, mazání a změny nastavení mají jasný stav: probíhá, úspěch, nebo chyba.
5. **Žádná dekorace bez důvodu.** Nepoužívat náhodné gradienty, skleněné karty, zářící obrysy ani obří barevné plochy jen proto, aby UI působilo „moderně“.
6. **Radost na správném místě.** Když uživatel udělá dobrou věc (nahraje klip), pochválíme ho: konfety, měkký zvuk, vlídná věta. Pochvala, ne kasino. Jinde je rozhraní klidné.

### Doporučený tón textů v UI

Přímý, krátký, lidský a konkrétní. Místo „Operace byla úspěšně dokončena“ použít „Odkaz zkopírován“. Místo „Došlo k chybě“ vysvětlit, co se nepovedlo a co lze udělat dál.

Příklady:
- Primární CTA: **Nahrát klip**
- Sdílení: **Zkopírovat odkaz**
- Úspěch: **Odkaz zkopírován**
- Chyba: **Klip se nepodařilo nahrát. Zkus to znovu.**
- Prázdná knihovna: **Tady bude tvoje síň slávy.**
- Úspěšný upload: **Klip je venku! Díky, že se dělíš.**

Humor patří do prázdných stavů a pochval, kde je prázdno nebo radost přirozená. Pod vtipným nadpisem vždy jedna věcná věta, co dělat dál. U chyb a hledání bez výsledku žádné vtipy, jen jasná informace.

---

## 2. Logo a wordmark

### Význam symbolu

Původní symbol je založený na bílém metaballs tvaru, který připomíná tři propojené body známé z ikonky sdílení. Při zrcadlovém otočení v něm lze číst písmeno **C**. Žlutý kruh je akcent, který symbol sdílení vizuálně objímá a představuje propojení či sjednocení obsahu na jednom místě.

### Zvolená finální kompozice

Použít **první/horní variantu z posledního srovnávacího obrázku uživatele**: žlutý kruh je posunutý o něco blíže k bílému metaballs symbolu, více zasazený do jeho otevřeného prostoru. Nepoužít druhou/spodní variantu s kruhem posunutým doprava.

Důvod není geometrická přesnost za každou cenu, ale optické působení a význam značky:

- Bližší kruh působí jako součást symbolu, který ho vizuálně objímá; podporuje ideu sjednocení obsahu na jednom místě.
- Druhá varianta má elegantní geometrické zarovnání, ale kruh opticky trochu vystupuje ven a vztah mezi ním a bílým znakem je volnější.
- Protože základní tvar je organický/metaballs, optická rovnováha a srozumitelný vztah prvků mají přednost před jedním pomocným geometrickým zarovnáním.
- Kruh se nesmí dotýkat bílé části. Zachovat zřetelnou negativní mezeru a finální vzdálenost řídit podle dodaného masteru, ne znovu odhadovat v CSS.

Toto je zvolená výchozí verze loga. Neznamená to, že každý prvek musí být matematicky vycentrovaný; optické korekce jsou záměrné.

### Pravidla

- Zachovat původní koncept metaballs, tři propojené části, skryté „C“ a žlutý kruh.
- Nezaměňovat symbol za generickou play ikonu, filmovou kameru, řetěz nebo obyčejné tři uzly s čárami.
- Pokud je dodán finální SVG/vektorový master, použít jej přímo jako asset. Nepřekreslovat logo generickými ikonami, CSS tvary ani automaticky vysazeným textem.
- Hlavní varianta: bílý symbol + žlutý kruh na tmavém pozadí.
- Připravit také jednobarevnou variantu pro místa, kde dvě barvy nefungují.
- Zajistit, aby favicon fungoval i v 16–32 px. Pokud se detaily ztrácejí, vytvořit zjednodušenou samostatnou favicon variantu, ne zmenšovat celý detailní symbol za každou cenu.
- Mezeru mezi symbolem a wordmarkem převzít z masteru. Logo nemá působit ani nalepeně, ani rozpojeně; neaplikovat automaticky mezeru o velikosti celého průměru žlutého kruhu.
- Žlutý kruh ani celý symbol nepoužívat jako náhodnou dekoraci v každém panelu.

### Wordmark

- Zobrazený název značky: **Clipshare** (velké C, ostatní písmena malá; title case).
- Doporučený řez: **Onest Medium, weight 500**. Ne SemiBold 600 a ne ExtraBold 800 pro hlavní horizontální logo.
- Důvod: symbol už má vizuální váhu. Medium udrží wordmark klidný a přístupný a nechá symbol i název fungovat jako jeden celek. SemiBold lze použít pro UI nadpisy, ne jako výchozí řez wordmarku.
- Pokud je k dispozici finální SVG wordmark, používat jej beze změny. Pokud musí být wordmark vykreslen jako živý text, použít Onest 500 a začít s běžným trackingem; případnou drobnou úpravu mezery řešit opticky, ne agresivním záporným `letter-spacing`.
- V produktu lze v navigaci použít text `Clipshare` v Onest Medium. Je to textový název aplikace; pokud je k dispozici kompletní logo asset, nemá jej nahrazovat.
- Logo a text značky nesmí být deformované, nakloněné ani opatřené automatickým gradientem.

---

## 3. Barevný systém

### Rozhodnutí o hlavních barvách (v2.0, paleta „D4“)

Rozhraní je **monochromatické** a barvu dostává jen to, co něco znamená. Každá barva má **jednu roli**:

| Barva | Role | Kde |
|---|---|---|
| **Bílá / světle šedá** | **Vybrané** | Aktivní položka navigace, vybraný filtr, vybraný klip, zvolená možnost |
| **Signal Yellow `#EFE521`** | **Tvůj cíl a radost** | Hlavní akce (Nahrát klip), logo, oslava po nahrání. Na obrazovce je vždy jen jedna žlutá akce. |
| **Violet `#7C5CFF`** | **Clipshare právě pracuje** | Průběh nahrávání, načítání, posuvníky a průběh v přehrávači, focus ring |
| **Oranžová `#FF9548`** | **Varování** | Vždy s ikonou trojúhelníku, aby si ji nikdo nespletl se žlutou |

Proč: ve v1 byla fialová na všem a navíc měly fialový nádech i šedé, takže celá aplikace působila fialově a lacině. Logo je černobílé se žlutou, fialovou nemá. Šedé jsou teď čistě neutrální a barvu dodávají hlavně náhledy klipů.

Žlutá se nikdy nepoužívá jako plná plocha tlačítka. Hlavní tlačítko má **žlutý obrys a žlutý text**, při najetí jen jemný žlutý podklad. Plnou žlutou mají jen drobnosti: kolečko v logu, ikona úspěchu, konfety.

### Brand colors

| Token | Hodnota | Použití |
|---|---|---|
| `--color-cta` | `#EFE521` | Obrys a text hlavní akce |
| `--color-cta-hover-bg` | `rgba(239, 229, 33, .10)` | Podklad hlavní akce při najetí |
| `--color-cta-pressed-bg` | `rgba(239, 229, 33, .18)` | Podklad hlavní akce při stisku |
| `--color-accent` | `#EFE521` | Logo, ikony úspěchu, drobné signální prvky (stejná žlutá jako v logu) |
| `--color-on-accent` | `#141413` | Text a ikony na plné žluté |
| `--color-primary` | `#7C5CFF` | „Pracuje“: průběhy, posuvníky (`accent-color`), přehrávač |
| `--color-primary-hover` | `#8D70FF` | Hover fialových prvků |
| `--color-primary-pressed` | `#6A3EFF` | Stisk fialových prvků |
| `--color-primary-soft` | `rgba(255, 255, 255, .08)` | Podklad **vybraného** prvku (název tokenu zůstal kvůli kompatibilitě, hodnota je neutrální) |
| `--color-primary-tint` | `#F2F2F3` | Ikona vybraného prvku (neutrální) |
| `--color-select-border` | `rgba(255, 255, 255, .45)` | Okraj vybraného prvku |
| `--color-focus` | `#A894FF` | Focus ring: tenký čárkovaný, `1.5px dashed`, odstup `3px` |

**Pravidla:**
- Fialová se nepoužívá na výběr ani na tlačítka. Jakmile je něco vybrané, je to bílé.
- Fialová se nepoužívá jako malý text (proti pozadí má jen 4.41:1).
- Žlutá se nepoužívá na varování ani na velké plochy.

### Neutrální barvy

| Token | HEX | Použití |
|---|---|---|
| `--color-bg` | `#0F0F10` | Základní pozadí aplikace |
| `--color-sidebar` | `#121213` | Navigační panel |
| `--color-surface` | `#1A1A1C` | Karty, sekce a vstupní pole |
| `--color-elevated` | `#232326` | Modaly, dropdowny a kontextové nabídky |
| `--color-border` | `#2E2E33` | Jemné hranice a oddělení sekcí |
| `--color-border-hover` | `#46464C` | Výraznější hranice při hoveru |
| `--color-text` | `#F2F2F3` | Hlavní text, nadpisy |
| `--color-text-secondary` | `#B0B0B6` | Popisky, metadata, vedlejší text |
| `--color-text-muted` | `#8E8E95` | Pomocné informace; na elevated surface 4.82:1 |
| `--color-icon-muted` | `#B0B0B6` | Neutrální ikony, které mají být jasně viditelné |

Šedé jsou neutrální, bez fialového ani modrého nádechu. Rozdíly mezi pozadím a kartami jsou záměrně jemné. Hierarchii tvoří rozestupy, velikost textu a umístění, ne barevné panely.

### Sémantické barvy

| Token | HEX | Jemný podklad | Použití |
|---|---|---|---|
| `--color-success` | `#42D9A0` | `#15352C` | Úspěšný upload, zkopírovaný odkaz, dokončená akce |
| `--color-error` | `#FF647C` | `#3A2029` | Chyba uploadu, neplatný odkaz, potvrzení destruktivní akce |
| `--color-warning` | `#FF9548` | `#36231A` | Upozornění, limit, potenciální problém; vždy s ikonou trojúhelníku |
| `--color-info` | `#80A7FF` | `#1D2B45` | Informační zprávy a nápověda |

Sémantické barvy doplnit ikonou a textem. Barva nesmí být jediným nositelem informace. Warning je posunutý do oranžové, aby se nepletl se žlutou značky.

### Doporučený podíl barev

- 90 % plochy tvoří neutrální šedé a obsah klipů. Náhledy klipů jsou to nejbarevnější na obrazovce.
- Žlutá: jedna hlavní akce na obrazovku, logo, chvíle radosti.
- Fialová: jen tam, kde se něco děje (průběh, načítání, focus).
- Výběr je vždy bílý.

### CSS custom properties

```css
:root {
  color-scheme: dark;

  /* Role: cíl a radost */
  --color-cta: #EFE521;
  --color-cta-hover-bg: rgba(239, 229, 33, .10);
  --color-cta-pressed-bg: rgba(239, 229, 33, .18);
  --color-accent: #EFE521;
  --color-on-accent: #141413;

  /* Role: Clipshare pracuje */
  --color-primary: #7C5CFF;
  --color-primary-hover: #8D70FF;
  --color-primary-pressed: #6A3EFF;
  --color-focus: #A894FF;

  /* Role: vybrané (monochrom) */
  --color-primary-soft: rgba(255, 255, 255, .08);
  --color-primary-tint: #F2F2F3;
  --color-select-border: rgba(255, 255, 255, .45);

  /* Surfaces */
  --color-bg: #0F0F10;
  --color-sidebar: #121213;
  --color-surface: #1A1A1C;
  --color-elevated: #232326;
  --color-border: #2E2E33;
  --color-border-hover: #46464C;

  /* Text */
  --color-text: #F2F2F3;
  --color-text-secondary: #B0B0B6;
  --color-text-muted: #8E8E95;
  --color-icon-muted: #B0B0B6;

  /* Status */
  --color-success: #42D9A0;
  --color-success-bg: #15352C;
  --color-error: #FF647C;
  --color-error-bg: #3A2029;
  --color-warning: #FF9548;
  --color-warning-bg: #36231A;
  --color-info: #80A7FF;
  --color-info-bg: #1D2B45;
}
```

---

## 4. Typografie

### Doporučená typografická identita

**Primární font: Onest.** Použít ho pro běžné UI, nadpisy i wordmark. Pro hlavní logo použít **Onest Medium 500**; v UI použít váhy podle hierarchie (typicky 400, 500, 600 a 700). Má čistý moderní groteskní charakter a dost osobitosti, aby nepůsobil úplně anonymně, ale zůstává čitelný v menších velikostech. Podporu české diakritiky ověřit i v implementovaném webfontu.

**Sekundární font: IBM Plex Mono.** Je to preferovaná monospace volba místo JetBrains Mono. Důvodem není tvrzení, že by IBM Plex Mono byl objektivně čitelnější, ale lepší soulad s tónem Clipshare: přidá technický detail, aniž by rozhraní příliš přibližoval vzhledu IDE nebo vývojářského nástroje. JetBrains Mono je silně spojený s prostředím programování; Clipshare má být přístupný běžným uživatelům i technickým komunitám.

IBM Plex Mono používat střídmě na časové značky, délky klipů, rozlišení, velikost souboru a skutečně technické identifikátory. Pokud se u konkrétního prvku monospace nepřidává čitelnost ani význam, ponechat Onest. Nepoužívat mono font na běžné odstavce ani celou navigaci.

Tato kombinace je záměrně zdrženlivá: hlavní identitu tvoří jeden sans-serif, ne dvě konkurenční display písma. Odlišení vznikne kombinací Onest, výrazného fialového akcentu, metaballs loga a přesně definované hierarchie.

**Nedoporučuji** používat současně Onest, Space Grotesk, Inter, další display font a mono. Příliš mnoho písem vytváří vizuální hluk a působí jako generická sada trendů.

### Načtení fontů

Pokud projekt nemá vlastní způsob správy fontů, lze použít Google Fonts. Pro produkční nasazení zvážit self-hosting a načítat jen potřebné řezy/znaky.

```html
<link rel="preconnect" href="https://fonts.googleapis.com">
<link rel="preconnect" href="https://fonts.gstatic.com" crossorigin>
<link href="https://fonts.googleapis.com/css2?family=IBM+Plex+Mono:wght@400;500;600&family=Onest:wght@400;500;600;700;800&display=swap" rel="stylesheet">
```

```css
:root {
  --font-sans: "Onest", system-ui, -apple-system, BlinkMacSystemFont,
    "Segoe UI", sans-serif;
  --font-mono: "IBM Plex Mono", ui-monospace, SFMono-Regular, Consolas,
    monospace;
}

html, body, button, input, textarea, select {
  font-family: var(--font-sans);
}

.code, .technical-metadata, .timecode {
  font-family: var(--font-mono);
  font-variant-numeric: tabular-nums;
}
```

### Typografická škála

Velikosti jsou v CSS pixelech. Line-height je uveden v pixelech jako cílová hodnota; pro pohodlnější implementaci ji lze převést na bezrozměrné `line-height`.

| Token | Velikost / řádkování | Váha | Použití |
|---|---:|---:|---|
| `--text-display` | `40px / 48px` | 800 | Pouze marketingová landing page nebo výjimečný prázdný stav; ne běžný dashboard |
| `--text-h1` | `28px / 36px` | 700 | Hlavní nadpis stránky |
| `--text-h2` | `22px / 30px` | 700 | Nadpis hlavní sekce |
| `--text-h3` | `18px / 26px` | 700 | Nadpis karty, modal nebo podsekce |
| `--text-h4` | `16px / 24px` | 600 | Menší nadpisy a názvy panelů |
| `--text-body-lg` | `16px / 24px` | 400 | Úvodní text nebo delší popis |
| `--text-body` | `14px / 21px` | 400 | Výchozí velikost pro hustší aplikační UI |
| `--text-label` | `14px / 20px` | 600 | Tlačítka, formulářové labely, položky menu |
| `--text-small` | `13px / 18px` | 400–500 | Vedlejší popisky, data a sekundární metadata |
| `--text-caption` | `12px / 16px` | 500 | Čas, velikost souboru a krátké technické údaje; používat střídmě |

### Typografická pravidla

- Základní obsah UI nastavovat na `14px`; delší odstavce a nápovědu na `14–16px`.
- Běžný text nedávat pod `12px`. Pokud se něco nevejde, upravit layout nebo obsah, ne zmenšit text na nečitelnou velikost.
- V navigaci a ovládacích prvcích používat většinou weight `500–600`; neřešit hierarchii tím, že bude všechno bold.
- Velké nadpisy mohou mít mírně negativní tracking (`-0.02em` až `-0.035em`); běžný text nechat na normálním rozestupu.
- Metadata jako čas a velikost souboru mohou používat `IBM Plex Mono` a `font-variant-numeric: tabular-nums`, aby se čísla při změně délky nehýbala.
- Nepoužívat uppercase na všech nadpisech. Uppercase je vyhrazený pro krátké značky, malé kategorie a výjimečné stavové štítky.
- Ověřit českou diakritiku ve všech řezech: například „Přidat do kolekce“, „Řazení“, „Nahrávání dokončeno“.

### CSS typografické tokeny

```css
:root {
  --text-display: 2.5rem;
  --text-h1: 1.75rem;
  --text-h2: 1.375rem;
  --text-h3: 1.125rem;
  --text-h4: 1rem;
  --text-body-lg: 1rem;
  --text-body: 0.875rem;
  --text-label: 0.875rem;
  --text-small: 0.8125rem;
  --text-caption: 0.75rem;

  --line-display: 1.2;
  --line-h1: 1.286;
  --line-h2: 1.364;
  --line-h3: 1.444;
  --line-h4: 1.5;
  --line-body-lg: 1.5;
  --line-body: 1.5;
  --line-small: 1.385;
  --line-caption: 1.333;
}
```

---

## 5. Rozestupy, rozměry a tvary

Používat základní jednotku **4 px**. Neimprovizovat u každé komponenty nové hodnoty.

### Spacing scale

| Token | Hodnota | Typické použití |
|---|---:|---|
| `space-1` | 4px | Mezera mezi ikonou a krátkým textem |
| `space-2` | 8px | Kompaktní vnitřní mezery, gap v řádku |
| `space-3` | 12px | Menší padding a mezery mezi souvisejícími prvky |
| `space-4` | 16px | Výchozí gap a padding v komponentách |
| `space-5` | 20px | Mezery uvnitř karet |
| `space-6` | 24px | Padding hlavního obsahu a sekcí |
| `space-8` | 32px | Oddělení velkých sekcí |
| `space-10` | 40px | Větší vertikální mezera |
| `space-12` | 48px | Výrazné oddělení sekcí |
| `space-16` | 64px | Velké marketingové rozestupy |

### Radius scale

| Token | Hodnota | Použití |
|---|---:|---|
| `radius-sm` | 6px | Malé štítky, drobné prvky |
| `radius-md` | 8px | Tlačítka, inputy, menu položky |
| `radius-lg` | 12px | Karty a panely |
| `radius-xl` | 16px | Modaly a větší povrchy |
| `radius-2xl` | 20px | Výjimečné větší kontejnery, pokud to layout potřebuje |
| `radius-full` | 9999px | Avatar, status dot, pill tagy |

Vyhnout se tomu, aby byl každý obdélník extrémně zakulacený. Běžné tlačítko má vypadat jako ovládací prvek, ne jako kapsle, pokud nemá konkrétní důvod.

### Rozměry app shellu

- Desktop sidebar: přibližně `232–248px`; výchozí `240px`.
- Horní lišta: `60–64px`.
- Hlavní obsah: padding `24px` na běžném desktopu, `32px` na široké obrazovce.
- Maximální šířka hlavní obsahové oblasti: přibližně `1440px`; samotná knihovna může využít volnou šířku.
- Karty klipů: používat pravidelný grid a stabilní poměr stran thumbnailů. Preferovat `16:9`, pokud samotný klip nemá jiný nativní poměr.

---

## 6. Základní architektura frontendového rozhraní

### Desktop layout

Vytvořit známé rozhraní orientované na komunitní aplikace, ale zachovat vlastní identitu Clipshare.

1. **Sidebar** s logem, hlavní navigací, kolekcemi a uživatelskou částí.
2. **Top bar** s názvem aktuální sekce, globálním vyhledáváním a případně notifikacemi/profilovým menu.
3. **Content area** s nadpisem stránky, hlavní akcí a obsahem.
4. **Knihovna klipů** jako grid nebo seznam; nabídnout vhodný přepínač zobrazení, pokud je to pro implementaci užitečné.
5. **Kontextové menu** u každého klipu: přehrát/zobrazit, kopírovat odkaz, upravit údaje, přesunout do kolekce, smazat.

Nekopírovat přesně Discord layout do posledního detailu. Použít podobně známou informační hierarchii, ale přizpůsobit ji úkolu spravovat a sdílet video klipy.

### Navigační položky

Doporučené názvy pro výchozí prototyp:

- Moje klipy
- Sdílené se mnou (jen pokud tuto funkci produkt skutečně podporuje)
- Kolekce
- Nedávné
- Oblíbené (jen pokud funkce existuje)
- Nastavení

Nevytvářet navigační položky, které nemají reálný význam nebo obrazovku. V MVP raději méně položek, které fungují.

### Responzivní chování

- **Široký desktop:** plná sidebar navigace + grid klipů.
- **Tablet / úzké okno:** sidebar může přejít do kompaktního režimu; zachovat viditelné názvy nebo tooltipy a přístupnost.
- **Mobil:** sidebar nahradit výsuvnou navigací nebo spodní navigací podle hustoty obsahu; hlavní CTA musí zůstat snadno dosažitelná.
- Na mobilu používat minimální pohodlný dotykový cíl přibližně `44 × 44px`.
- Nevytvářet horizontální scroll celé stránky. Pokud má nějaká oblast vodorovný posun, musí to být záměrné a viditelné.

---

## 7. Komponenty a jejich stavy

### Tlačítka

- **Primary (hlavní akce):** průhledné pozadí, `1.5px` žlutý obrys `--color-cta`, žlutý text, weight 600, tvar pilulky (`--radius-full`). Hover: jemný žlutý podklad, posun o `1px` nahoru a slabá žlutá záře (`box-shadow: 0 4px 14px rgba(239, 229, 33, .16)`). Bez natáčení. Stisk: `scale(.97)`. Na obrazovce jen jedno hlavní tlačítko.
- **Secondary:** neutrální surface, světlý text, jemná hranice.
- **Ghost:** bez trvalého pozadí; zvýraznit na hoveru.
- **Danger:** použít sémantickou error barvu pro destruktivní akce; destruktivní akce musí mít jasný popisek.
- **Plná žlutá:** tlačítko s plným žlutým pozadím se nepoužívá, působí agresivně až nebezpečně.
- **Vybraný stav (filtry, záložky, volby):** neutrální podklad `--color-primary-soft` a bílý text, případně okraj `--color-select-border`. Nikdy fialový.
- Výška: běžně `40px`, pohodlná varianta `44px`; malé husté ovládání minimálně `32–36px`, pokud není primární dotykovou akcí.
- Ikona samotná musí mít accessible name / aria-label.
- Definovat default, hover, pressed, focus-visible, disabled a loading stav.

### Inputy a vyhledávání

- Výška `40–44px`.
- Pozadí `--color-surface`, hranice `--color-border`.
- Placeholder používá secondary text, nikoli příliš tmavou barvu.
- Focus: tenký čárkovaný outline `1.5px dashed var(--color-focus)` s odstupem `3px`; objevuje se jen při ovládání klávesnicí (`:focus-visible`).
- Chybová zpráva patří bezprostředně pod pole a musí vysvětlit, co je špatně.
- Zachovat label i po vyplnění pole; placeholder není náhradou za label.

### Karty klipů

Každá karta podle dostupných dat obsahuje:

- Video thumbnail / skutečný náhled, ne náhodnou dekorativní ilustraci.
- Název klipu.
- Délku, velikost souboru a datum přidání jako sekundární metadata.
- Jasnou primární nebo kontextovou akci pro sdílení.
- Jedno konzistentní místo pro další nabídku (`...`).
- Volitelný štítek stavu, například „Nahrává se“ nebo „Chyba“.

Karta nemá rámeček ani pozadí, zaoblený je jen samotný náhled, aby vynikl obsah. Mřížka má větší náhledy (min. šířka sloupce `280px`). Při najetí se náhled zvedne o `3px`, dostane stín a uprostřed s lehkým pružením naskočí tlačítko přehrát. Vybraný klip (jen v režimu výběru) má tenký poloprůhledný bílý obrys.

Nedávat současně všechny akce do viditelného řádku, pokud to vede k přeplnění karty. Sekundární akce mohou být v kontextovém menu. Hover může odkrýt jemné ovládání, ale základní funkce musí jít používat i bez hoveru.

### Dialogy / modaly

- Používat pro rozhodnutí, dokončení úkolu nebo soustředěný krátký workflow — ne pro každé drobné kliknutí.
- Standardní šířka `440–520px`; široký upload dialog přibližně `640–760px` podle obsahu.
- Nadpis, stručné vysvětlení, obsah, jasná primární akce a sekundární možnost zavřít/zrušit.
- Zavření přes `Escape` a kliknutí mimo dialog povolit jen tehdy, pokud tím uživatel neztratí důležitá neuložená data; v takovém případě zobrazit potvrzení.
- Správný focus management: po otevření focus dovnitř dialogu, po zavření vrátit focus na prvek, který dialog otevřel.
- Na mobilu se modal může změnit na téměř celou obrazovku nebo bottom sheet podle úlohy.

### Kontextová menu a dropdowny

- Otevřít v blízkosti spouštěcího prvku, nepřekrýt bez důvodu klíčový obsah.
- Používat `--color-elevated`, jasné hover/selected stavy a pohodlné rozestupy.
- Destruktivní akce oddělit od běžných akcí a označit sémanticky.
- Podporovat klávesnici a Escape.

### Toasty a notifikace

- Úspěch: krátká zpráva typu „Odkaz zkopírován“.
- Chyba: říct, co se nepovedlo a zda to lze zopakovat.
- Toasty nesmí být jediným místem, kde je uvedena důležitá chyba uploadu; chyba musí být viditelná i u příslušného klipu / workflow.
- Nenechat více toastů překrývat důležité ovládání.
- Po uložení klipu: toast s pochvalou („Klip je venku! Díky, že se dělíš.“) a oslava, viz Upload workflow.

### Upload workflow

- Drag-and-drop plocha s jasným textem a tlačítkem „Vybrat soubory“.
- Ukázat podporované formáty a limity pouze tehdy, pokud jsou skutečně definované backendem.
- Po výběru ukázat název, velikost a progress.
- Rozlišovat `queued`, `uploading`, `processing`, `completed` a `failed`, pokud to backend umožňuje.
- Při chybě umožnit retry bez opětovného hledání souboru, pokud je technicky možné.
- Nevymýšlet neexistující limity nebo rychlosti uploadu v marketingových textech.
- Průběh nahrávání je fialový (Clipshare pracuje).
- **Oslava po uložení** (`js/celebrate.js`): konfety ze spodních rohů a z místa uploadu, měkký dvojtón (G4 → C5, sinus, tlumený) a toast s pochvalou. Klipy uložené krátce po sobě se slaví najednou: 1 klip = žluté konfety s bílou a kouskem fialové, 2 klipy = druhá salva, 3+ = pastelová duha a výbuch navíc. Žádné pípání, třesení ani body. S `prefers-reduced-motion` jen toast a zvuk.

### Dialog sdílení

- Odkaz musí být dobře čitelný a snadno zkopírovatelný.
- Primární akce: „Zkopírovat odkaz“.
- Pokud produkt podporuje oprávnění či expiraci, seskupit je do jasné sekce a vysvětlit jejich následky.
- Po kopírování zobrazit viditelný stav úspěchu; nespoléhat jen na změnu ikony.
- Nedávat zásadní nastavení odkazu pod nejasné popisky.

### Empty, loading, error a success stavy

Pro každou hlavní obrazovku definovat:

- **Empty:** vtipný nadpis, věcná věta pod ním a jedna relevantní akce. Aktuální texty:
  - Moje klipy: **Tady bude tvoje síň slávy.** + „Zatím je to jen prázdná stěna.“ + Nahrát klip
  - Klipy serveru: **První klip na serveru může být tvůj.** + „Legendy někde začínat musej.“ + Nahrát klip
  - Cizí profil: **Ticho a prázdnota…** + „Až něco nahraje, objeví se to tady.“
  - Filtr bez výsledku: **Tohle kombo zatím nikdo nezahrál.** + „Zkus jiný filtr.“
  - Hledání bez výsledku: věcně, bez vtipu.
- **Loading:** skeleton nebo progress tam, kde zlepšuje orientaci; nepoužívat nekonečné dekorativní animace.
- **Error:** lidská zpráva + další krok, pokud existuje.
- **Success:** potvrdit dokončení a zachovat uživatele v kontextu.
- **Disabled:** vizuálně odlišit neaktivní prvek a pokud to není zřejmé, vysvětlit proč.

---

## 8. Ikony, obrázky a pohyb

### Ikony

- Použít jednu konzistentní sadu obrysových ikon, například Lucide, pokud ji projekt už nepoužívá.
- Výchozí velikost `18–20px`; v úzké navigaci `20px`; malé dekorativní ikony `14–16px`.
- Tloušťka čáry konzistentní napříč aplikací.
- Nepoužívat emoji jako náhradu běžných UI ikon.
- Nepoužívat ikony, jejichž význam není bez tooltipu nebo labelu srozumitelný.

### Video thumbnails

- Upřednostnit skutečné thumbnail obrázky z obsahu.
- Zachovat poměr stran a používat konzistentní `object-fit`.
- Pokud thumbnail není dostupný, použít neutrální fallback s ikonou videa a metadaty; nevytvářet falešný náhled, který vypadá jako skutečný obsah.
- Žádné generické ilustrace v každé kartě jen pro vyplnění prostoru.

### Motion

- Krátké, funkční přechody: obvykle `120–180ms`.
- Používat pohyb pro otevření menu/modalu, změnu stavu tlačítka a upload progress, ne pro dekoraci.
- Spring/bounce jen na hlavní akci, naskočení tlačítka přehrát a v oslavě. Ne na každém prvku.
- Respektovat `prefers-reduced-motion` a nabídnout méně pohybu.

---

## 9. Přístupnost a čitelnost

Cílit minimálně na WCAG 2.2 AA pro důležité interakce a text.

- Běžný text: kontrast alespoň `4.5:1`; velký text alespoň `3:1`.
- Ovládací stavy a důležité grafické hranice mají mít dostatečný kontrast proti okolí.
- Nepoužívat fialovou `#7C5CFF` jako malý text — proti `#0F0F10` má `4.41:1`.
- Žlutý text `#EFE521` na `#0F0F10` má `14.51:1`, na `--color-surface` `13.16:1`.
- Tmavý text `#141413` na žluté `#EFE521` má `13.96:1`.
- Focus ring `#A894FF` má proti pozadí `7.61:1`, proti elevated `6.23:1`. Warning `#FF9548` na pozadí `8.80:1`.
- Viditelný `:focus-visible` stav na všech interaktivních prvcích.
- Smysluplné labely pro ikony samotné, form fieldy a dialogy.
- Klávesnicí ovladatelné menu, dialogy a upload ovládání.
- Text musí jít zvětšit bez ztráty obsahu nebo funkčnosti.
- Neindikovat stav jen barvou; kombinovat barvu, text a případně ikonu.
- Testovat dlouhé české názvy souborů a diakritiku, aby nedocházelo k nečekanému přetékání.

---

## 10. Doporučené komponentové tokeny

```css
:root {
  /* Layout */
  --sidebar-width: 240px;
  --topbar-height: 64px;
  --content-padding: 24px;
  --content-max-width: 1440px;

  /* Radius */
  --radius-sm: 6px;
  --radius-md: 8px;
  --radius-lg: 12px;
  --radius-xl: 16px;
  --radius-2xl: 20px;
  --radius-full: 9999px;

  /* Spacing */
  --space-1: 4px;
  --space-2: 8px;
  --space-3: 12px;
  --space-4: 16px;
  --space-5: 20px;
  --space-6: 24px;
  --space-8: 32px;
  --space-10: 40px;
  --space-12: 48px;
  --space-16: 64px;

  /* Timing */
  --motion-fast: 120ms;
  --motion-normal: 160ms;
  --motion-slow: 220ms;
  --ease-standard: cubic-bezier(0.2, 0, 0, 1);
}
```

Použít tento systém jako výchozí, ne jako důvod vytvořit stovky tokenů bez přidané hodnoty. Pokud projekt používá Tailwind nebo jiný token systém, převést hodnoty do existujícího formátu místo zavedení druhé paralelní sady.

---

## 11. Co nedělat

- Nevybírat novou barvu pro každou sekci.
- Nedělat celé UI fialové (chyba v1) ani nepoužívat žlutou na velkých plochách. Nedávat šedým fialový nádech.
- Nebarvit vybrané stavy fialově; výběr je bílý.
- Nedělat z oslav kasino: žádné pípání, automaty, body ani vzácnosti.
- Nepoužívat gradienty jako default pro tlačítka, karty nebo pozadí.
- Nepoužívat glassmorphism, neon glow, velké rozostřené barevné koule nebo nekonečně zaoblené kapsle jako lacinou zkratku k „modernímu“ vzhledu.
- Nekopírovat logo, přesný brand nebo vizuální assety Discordu. Inspirovat se známými UX vzorci, ne identitou jiné značky.
- Nepoužívat několik display fontů současně.
- Nedávat metadata na úroveň nadpisu; hierarchie má být jasná.
- Nevymýšlet funkce, limity uploadu, statistiky ani stavové informace, které produkt/bBackend ve skutečnosti neposkytuje.
- Nedělat akce, které vypadají klikací, nefunkční. Každý interaktivní prvek musí něco dělat nebo být jasně označen jako disabled.
- Nenechávat všechny stránky bezhlavě zaplnit kartami. Používat karty tam, kde skutečně oddělují obsah.

---

## 12. Implementační pokyny pro AI, která vytvoří frontend

Tuto část považovat za přímé požadavky implementace:

1. Prostuduj celý tento dokument před vytvořením UI. Ber jej jako zdroj pravdy pro barvy, typografii, spacing, radius a komponentové stavy.
2. Zachovej stávající framework, architekturu a konvence projektu. Pokud už projekt obsahuje design tokeny nebo komponentovou knihovnu, rozšiř je místo vytváření paralelního systému.
3. Použij Onest jako primární font a wordmark; pro wordmark použij Onest Medium 500. IBM Plex Mono používej střídmě pouze pro technická metadata.
4. Pro logo použij dodaný master asset. Zvolena je varianta s kruhem blíže k bílému symbolu (první/horní varianta v posledním referenčním obrázku); nepřekresluj ji ani neposouvej kruh podle vlastní interpretace.
5. Vytvoř sdílené komponenty pro Button, IconButton, Input, Select, Dialog/Modal, Dropdown/ContextMenu, Toast, Tooltip, Badge, EmptyState a ClipCard. Nepiš odlišné verze stejné komponenty pro každou stránku bez důvodu.
6. Implementuj default, hover, pressed, focus-visible, disabled, loading, success a error stavy, pokud se na komponentu vztahují.
7. Vytvoř skutečně funkční interakce pro frontendový rozsah: navigaci, filtrování/řazení, otevírání modalů, kontextová menu, formulářové validace a demo upload/share flow, pokud backend není dostupný. Demo funkce jasně odděl od skutečných API operací.
8. Pokud je backend/API k dispozici, nenahrazuj skutečné operace falešnými úspěšnými hláškami. Použij reálné API a ošetři chyby. Pokud backend k dispozici není, použij mock data a zřetelně drž demo logiku oddělenou, aby ji šlo později vyměnit.
9. Pro všechny hlavní stránky navrhni empty, loading, error a success stavy.
10. Zkontroluj desktop, tablet a mobil. Žádný horizontální overflow celé stránky, žádné překrývání modalů a žádné useknuté české labely.
11. Ověř kontrast textu, focus-visible a ovládání klávesnicí. Nepoužívej barvu jako jediný indikátor stavu.
12. Upřednostni přesné rozestupy, čitelnost a konzistentní hierarchii před dekoracemi. Rozhraní má být profesionální, přirozené a dokončené, ne generická AI landing page.
13. Na konci zkontroluj konzistenci tokenů, odstranění nepoužívaných stylů, console errors a funkčnost všech viditelných interakcí.

### Výchozí představa hlavních obrazovek

- **Knihovna klipů:** grid/list přepínač, hledání, řazení, volitelný filtr, hlavní CTA Nahrát klip.
- **Upload modal/page:** výběr nebo drag-and-drop souboru, metadata, progress a chybové stavy.
- **Share dialog:** odkaz, kopírování, případná nastavení přístupu jen pokud jsou podporována.
- **Kolekce:** přehled a detail kolekce, pokud jsou kolekce implementovanou funkcí.
- **Nastavení:** seskupené volby s jasnými labely; ne jeden dlouhý nesourodý formulář.
- **Profil/account menu:** pouze skutečné uživatelské akce, bez dekorativních nefunkčních položek.

### Definition of done

Frontend je připraven k dalšímu vývoji, když:

- všechny stránky používají jednotné barevné a typografické tokeny;
- všechny akce vypadající interaktivně fungují;
- klíčové modaly, dropdowny a kontextová menu jsou ovladatelné klávesnicí;
- hlavní workflow fungují bez horizontálního overflow na desktopu i mobilu;
- upload a sdílení jasně komunikují stav;
- česká diakritika a dlouhé názvy jsou otestované;
- chybové, prázdné a načítací stavy jsou navrženy;
- nejsou použité náhodné gradienty, falešné metriky ani nefunkční dekorativní prvky.

---

## 13. Odkazy a zdroje

- **Onest typeface:** [oficiální web Onest](https://onest.md/en) — popis fontu, rozšířená latinka, jazyková podpora a zaměření na čitelnost v UI.
- **IBM Plex:** [IBM Design Language — Typeface](https://www.ibm.com/design/language/typography/typeface/) — rodina IBM Plex, řezy, jazyková podpora včetně rozšířené latinky a účel monospaced řezu.
- **WCAG 2.2:** [W3C — Contrast Minimum](https://www.w3.org/WAI/WCAG22/Understanding/contrast-minimum.html) — minimální kontrast textu 4.5:1 a 3:1 pro velký text.

> **Poznámka:** hodnoty barev a fontů výše jsou návrhem design systému, nikoliv tvrzením, že už prošly uživatelským testováním. Před definitivním uzamčením identity ověřit hlavní obrazovky, upload modal, share dialog, focus stavy a skutečné náhledy klipů v prohlížeči.


---

## 12. UX a vizuální kontrolní seznam před vydáním

Tato část doplňuje vizuální identitu o praktické zásady, které mají zabránit tomu, aby se frontend změnil v hezký, ale nepoužitelný mockup.

### Hierarchie a vizuální klid

- Každá obrazovka má mít jednu jasnou primární akci. Nezvýrazňovat všechna tlačítka stejně.
- Každá barva má jednu roli: bílá = vybrané, žlutá = hlavní akce a radost, fialová = probíhá, oranžová = varování.
- Nedávat žlutou na každou ikonu, badge ani tlačítko. Kdyby byla všude, přestane být rozpoznatelná.
- Upřednostnit skutečné náhledy klipů před dekorativními gradienty a abstraktními ilustracemi.
- Karty nesmějí mít zbytečně silné obrysy, stíny a gradienty současně. Vybrat nejvýše jeden jemný způsob oddělení.
- Nepoužívat emoji jako náhradu ikon v hlavní navigaci nebo důležitých akcích. Použít jednotnou sadu SVG ikon, například Lucide, a zachovat konzistentní velikost i stroke.
- Nepřidávat do dashboardu falešné statistiky, nefunkční ovládací prvky ani obsah, který v produktu nemá reálný význam.

### Rozložení a responzivita

- Navrhnout nejprve desktopový dashboard, ale rozložení musí fungovat i na tabletu a mobilu.
- Na širokém desktopu použít stabilní boční navigaci a flexibilní obsahovou oblast. Nezvětšovat karty do nepřiměřené šířky; nastavit rozumnou maximální šířku obsahu.
- Na menších obrazovkách změnit navigaci na kompaktní/drawer variantu, zmenšit počet sloupců karet a zachovat snadno dosažitelné hlavní akce.
- Nepřekrývat obsah fixními panely. Pokud je panel sticky, ověřit, že neukrývá nadpisy, fokusovaný prvek ani obsah při scrollování.
- V modalech omezit šířku, zachovat viditelný nadpis a akce a při malém viewportu povolit scroll uvnitř dialogu.
- U karet klipů nastavit stabilní poměr stran náhledu, aby se layout při načítání obsahu neposouval.

### Rozměry a interakce

- Základní roztečový systém držet na násobcích 4 px. Běžné mezery mezi prvky typicky 8, 12, 16, 24 a 32 px.
- Interaktivní prvky mají mít pohodlnou klikací plochu; cílit přibližně na 40–44 px výšky pro běžné ovládací prvky a přibližně 44 × 44 px pro důležité ikonové akce, pokud to rozložení dovoluje.
- Ikonové tlačítko musí mít tooltip nebo přístupný název. Nezobrazovat nejasné ikony bez vysvětlení.
- Hover není jediný způsob, jak odhalit akci. Důležité funkce musí být použitelné dotykem i klávesnicí.
- U akcí jako smazání klipu, změna oprávnění nebo zrušení sdílení použít jasnou zpětnou vazbu a v případě nevratného kroku potvrzení.
- Po zkopírování odkazu zobrazit krátký stav „Odkaz zkopírován“. Pokud clipboard API selže, nabídnout možnost odkaz ručně vybrat a zkopírovat.
- U uploadu zobrazit průběh, stav dokončení a konkrétní chybu. Pokud lze upload opakovat, nabídnout „Zkusit znovu“ a pokud lze, zachovat vybrané soubory.

### Přístupnost

- Cílit na WCAG 2.2 AA pro textový kontrast, ovládání klávesnicí, viditelný focus a sémantickou strukturu.
- Ověřit kontrast každé skutečně použité kombinace textu a pozadí. Samotná kontrola brandových barev nestačí.
- Focus ring (tenký čárkovaný fialový) musí být viditelný na tmavém povrchu i u žlutého tlačítka. Neschovávat ho pomocí `outline: none`, pokud není nahrazen kvalitním alternativním indikátorem.
- Stav nesdělovat pouze barvou. Úspěch, chyba, varování a vybraný stav musí mít také text, ikonu, tvar nebo jiný rozlišovací signál.
- Používat správné HTML prvky: `<button>` pro akce, `<a>` pro navigaci, popisky formulářů spojené s inputy a dialogy se správnou správou fokusu.
- Modaly musí podporovat Escape, rozumný návrat fokusu po zavření a ovládání klávesnicí. Pozadí dialogu nesmí být omylem ovladatelné.
- Respektovat `prefers-reduced-motion`; animace mají být krátké a funkční, nikoli nezbytné pro pochopení stavu.

### Pohyb a animace

- Používat jemné přechody pro hover, otevření menu a změnu stavu, obvykle přibližně 120–200 ms.
- Neanimovat každou kartu při načtení stránky. Pohyb má potvrzovat akci nebo pomáhat s orientací.
- Vyhnout se permanentnímu pulzování, neonovým glow efektům a přehnanému parallaxu.
- Upload progress musí odpovídat skutečnému stavu, nikoli předstírat průběh.

### Obsah a prázdné stavy

- Používat přirozenou češtinu a krátké, konkrétní texty.
- Prázdná knihovna má vysvětlit, co zde uživatel najde, a nabídnout jasnou první akci.
- Chyby mají říct, co se stalo, zda je potřeba něco změnit a jak pokračovat.
- Nepoužívat generické texty typu „Something went wrong“, pokud je aplikace jinak česky.
- Formáty velikosti souborů, času a data mají být konzistentní; ověřit české locale a správnou diakritiku.
- U dlouhých názvů klipů, kolekcí a souborů řešit zalomení nebo ellipsis tak, aby zůstala dostupná celá hodnota například v detailu nebo tooltipu.

### Výkon a implementace

- Preferovat SVG asset finálního loga. Nepřekreslovat ho textem, CSS tvary ani náhodnou ikonou.
- Načítat jen skutečně používané řezy fontů a omezit zbytečné externí požadavky. Pokud se fonty self-hostují, zahrnout potřebné znaky pro českou diakritiku.
- Nastavit rozměry náhledů nebo jejich poměr stran před načtením obrázku, aby se obsah neposouval.
- Lazy-loadovat náhledy mimo viewport, ale neodkládat načtení důležitého obsahu nad přehybem.
- Rozdělit komponenty podle skutečných opakujících se vzorů: Button, IconButton, Input, Modal/Dialog, Toast, ClipCard, EmptyState, Dropdown a ConfirmDialog.
- Design tokeny držet na jednom místě. Nevkládat náhodné HEX hodnoty přímo do jednotlivých komponent, pokud existuje odpovídající token.
- Nevytvářet vlastní komponentu pro každý jednotlivý výskyt; zároveň nedělat jednu univerzální komponentu s desítkami nesouvisejících boolean props.

### Finální kontrola

Před předáním ověřit alespoň tyto scénáře:

1. Prázdná knihovna klipů.
2. Knihovna s mnoha klipy a dlouhými názvy.
3. Upload probíhá, dokončí se i selže.
4. Sdílení odkazu, kopírování a změna oprávnění.
5. Otevření/zavření modalu klávesnicí a návrat fokusu.
6. Hover, focus, pressed a disabled stavy všech hlavních ovládacích prvků.
7. Mobilní viewport, úzké okno a dlouhé texty.
8. Kontrast, česká diakritika a ovládání bez myši.
9. Stav, kdy chybí náhled nebo se nepodaří načíst data.
10. Ověření, že žádná viditelná akce není jen dekorativní a že prototypová data nejsou prezentována jako skutečná.

**Pravidlo pro implementační AI:** pokud se estetické rozhodnutí dostane do konfliktu s čitelností, přístupností nebo srozumitelností akce, upřednostnit čitelnost a srozumitelnost. Originalita má vznikat z konzistentní značky a kvalitních detailů, nikoli z horší použitelnosti.
