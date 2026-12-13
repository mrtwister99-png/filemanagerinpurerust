# Changelog

Formát vychází z [Keep a Changelog](https://keepachangelog.com/cs/1.1.0/).

## [Nevydáno]

### Přidáno
- **Převod souborů** (pravé tlačítko na souboru → „Převést na:“; na telefonu výběr → „Převést…“):
  obrázky JPG/PNG/WebP/BMP mezi sebou, obrázek → PDF, obrázek → SVG (jen vložený, žádná
  vektorizace), Word `.docx` → PDF a textové soubory (`.txt`, `.md`, `.csv`, `.json`…) → PDF.
  Čistě v Rustu (modul `filecore::convert`); je‑li na PC LibreOffice, použije se pro Word
  a další Office formáty (věrný vzhled). Výsledek vznikne vedle původního souboru.
- **Hledání vždy prohledá aktuální složku i všechny podsložky** (bez volby hloubky, limit
  výsledků 3000).
- **Řazení**: Abecedně / Nejnovější / Největší / Podle typu (PC i telefon).
- **Výběr více položek**: tažení po zaškrtávátkách, dlouhý stisk na položce, „Vybrat vše“,
  „Přejmenovat“; lišta s akcemi je přilepená dole a vždy viditelná. Na telefonu klepnutí
  při aktivním výběru položky vybírá/odznačuje.
- Android: release APK bez R8 (zmenšování kódu mohlo způsobit pád po startu) a odolnější
  `MainActivity`.
- **Upravitelná cesta**: klik na ✎ za cestou, na prázdné místo vedle ní nebo Ctrl+L změní
  drobečkovou navigaci na textové pole s celou cestou (Enter přejde, Esc zruší).
- Release APK (~9 MB, podepsané vlastním klíčem, bez ladění) místo 220MB debug APK;
  podepisování se nastavuje skriptem `scripts/android_manifest_perms.py`, klíč leží mimo repozitář.
- **Koš** jako položka dole v postranním panelu: výpis, obnovení na původní místo, smazání
  nevratně a vysypání. Windows: systémový Koš; Android: vlastní koš aplikace
  (`.FileManagerTrash`), takže i na telefonu se maže do koše místo nevratně.
- Obnovení seznamu **tažením dolů** (dotykové displeje).
- Android: obsah aplikace se drží mezi stavovou a navigační lištou (hodiny, baterie,
  tlačítka Zpět/Domů); upravuje se skriptem `scripts/android_manifest_perms.py`.
- Windows instalátory (`.msi` a NSIS `.exe`) přes `cargo tauri build`; v `tauri.conf.json`
  doplněn seznam ikon `bundle.icon`.

### Opraveno
- Hledání bere `_`, `-` a mezeru jako totéž (`tomovnice_ikonky` najde `tomovnice-ikonky.zip`).
- Během hledání je vidět, že probíhá (animované tečky), a nezůstává zobrazený původní výpis složky.
- Hledání s více slovy („font gunplay3“) najde i `gunplay3.ttf`: slova nemusí být v názvu
  vedle sebe, mohou být i v názvu složky a „font“ platí pro soubory písem.
- Android: „Otevřít v systému“ funguje (otevírání přes FileProvider), včetně instalace APK.
- Android: nativní knihovna je zarovnaná na 16KB stránky (`.cargo/config.toml`), zmizelo
  varování „aplikace není kompatibilní s 16KB režimem“ na Androidu 15+.

## [0.1.0] – 2026-11-19

První verze pod názvem **File manager in RUST**.

### Přidáno
- Čisté Rust jádro `filecore` (výpis, hledání, kopírování a přesun, ZIP, miniatury,
  velikosti složek, místa a volné místo na discích) a Tauri 2 aplikace nad ním.
- Postranní panel s Místy a Připnutými složkami, tlačítka disků (C:, D:…).
- Karty v panelu a režim dvou panelů (desktop, od šířky okna 900 px).
- Zobrazení seznam / mřížka s miniaturami obrázků.
- Hledání s filtry (typ, velikost, datum, hloubka, obsah textových souborů), zrušitelné.
- Kopírování a přesun s ukazatelem průběhu a tlačítkem Zrušit; zrušení uklidí rozdělanou
  položku a nesmaže zdroj.
- Mazání do systémového koše na desktopu (s volbou nevratně).
- ZIP: zabalení výběru a bezpečné rozbalení (ochrana proti zip-slip).
- Analýza místa ve složce.
- Paměť stavu: karty, řazení, zobrazení, připnuté složky, dva panely.
- Android: build z terminálu (`scripts/build-android.*`), doplnění oprávnění do manifestu,
  banner při chybějícím přístupu ke všem souborům.
- Dokumentace: README, uživatelská příručka, instalace, architektura, vývoj.

### Změněno
- Aplikace se jmenuje **File manager in RUST** (okno, titulek, název v Androidu).
- Dlouhé operace běží na pozadí (`spawn_blocking`), okno nezamrzá.
- Tauri aplikace je rozdělená na `lib.rs` + `main.rs` (nutné pro Android).

### Opraveno
- Skript se po startu nespustil kvůli kolizi jména `isTauri` s globální proměnnou Tauri.
- Skrytá okna se zobrazovala naráz (CSS přebíjelo atribut `hidden`).
- Cesty k diskům se vracely se zdvojeným lomítkem.
- Neplatný klíč `ios` v `tauri.conf.json` (správně `iOS`).
- `[profile.release]` přesunut do kořenového `Cargo.toml`, kde se skutečně použije.

### Známá omezení
- Android: zatím vyzkoušeno jen spuštění a výpis souborů, ne všechny funkce.
- Časy souborů v ZIPu jsou v UTC (Průzkumník Windows je ukáže o hodinu posunuté).
