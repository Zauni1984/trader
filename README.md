# Solana Cockpit Trader

Eine ultraschnelle, KI-gestützte Krypto-Trading-App für **Windows 11**, gebaut mit
**Rust + Tauri**. Fokus: **Solana-Trading über DEX** (Jupiter-Aggregator, pump.fun).
Die App liefert Handels­empfehlungen aus technischen Indikatoren und kann Trades auf
Wunsch automatisiert ausführen. Alle Trades werden inklusive **Gebühren und
Gewinn/Verlust in Euro** aufgezeichnet.

> ⚠️ **Sicherheit zuerst:** Standardmäßig läuft alles im **Paper-Modus** (simuliert).
> Live-Ausführung mit echtem Geld ist bewusst hinter einem klar markierten Sicherheits-Seam
> gesperrt (siehe [Roadmap](#roadmap--live-trading-aktivieren)). Trading mit Memecoins ist
> hochriskant – nur ~10 % der Sniping-Strategien sind laut Marktdaten nachhaltig profitabel.

![Cockpit](docs/cockpit.png)

## Features

- **Cockpit-GUI** im Armaturenbrett-Stil: Candlestick-Chart mit EMA-Overlays, Neon-Gauges
  (RSI, Konfidenz, Trefferquote), Signal-Panel, P/L-Cluster in Euro.
- **Regel-Signal-Engine** mit gewichteter Aggregation aus RSI, EMA-Cross, MACD,
  Bollinger-Bändern und VWAP.
- **Echte KI-Empfehlung via Claude** (Anthropic Messages API): Marktmomentaufnahme +
  Regel-Signal gehen an Claude, das eine strukturierte Empfehlung (Aktion, Konfidenz,
  Begründung, Risiko-Hinweis) als garantiertes JSON zurückliefert. Modellwahl (Opus 4.8 /
  Sonnet 5 / Haiku 4.5) im Setup; **API-Key wird lokal & maskiert gespeichert**, nie ans
  Frontend zurückgegeben.
- **Drei Handelsstile**: `Sniping` (momentum-lastig, kurze Fenster), `Scalping`
  (mean-reversion), `Swing` (trendfolgend) – jeder mit eigenen Indikator-Parametern.
- **Zwei Ausführungsmodi**: `Empfehlung` (Mensch bestätigt) und `Auto` (automatische
  Ausführung ab Mindest-Konfidenz).
- **Trade-Journal (SQLite)**: jede Position mit Ein-/Ausstieg, Gebühren und realisiertem
  P/L in Euro; Aggregatstatistiken (Trefferquote, Gebühren gesamt, offene Positionen).
- **DEX-Anbindung**: Live-SOL-Preis und Token-Preise via Jupiter, pump.fun-Watchlist der
  neuesten Tokens, USD→EUR-Umrechnung via EZB-Kurs (Frankfurter API).
- **Paper-Trading** vollständig funktionsfähig – ohne Wallet, ohne Netzwerk.

## Projektstruktur

```
trader/
├── core/            # trader-core: reine Rust-Logik (kompiliert & getestet plattformunabhängig)
│   └── src/
│       ├── indicators.rs   # RSI, EMA, SMA, MACD, Bollinger, ATR, VWAP (+ Unit-Tests)
│       ├── strategy.rs     # Signal-Engine + Handelsstile
│       ├── journal.rs      # SQLite-Trade-Journal, Gebühren + P/L in EUR
│       ├── dex/            # Jupiter, pump.fun, Wallet, Executor (Paper/Live)
│       ├── config.rs       # persistierte Einstellungen + DEX-Verbindung
│       ├── fx.rs           # USD → EUR
│       └── models.rs       # gemeinsame Typen
├── src-tauri/       # Tauri-Desktop-App (Windows-Ziel, WebView2)
│   ├── src/main.rs         # Tauri-Commands (Brücke zur Core-Logik)
│   ├── src/state.rs        # App-State, Executor-Verdrahtung, Demo-Generator
│   └── tauri.conf.json
└── ui/              # Cockpit-Frontend (abhängigkeitsfreies HTML/CSS/JS)
```

Die Architektur trennt bewusst **UI-agnostische Kernlogik** (`core`) vom dünnen
**Tauri-Bridge-Layer** (`src-tauri`). Der Core ist mit 22 Unit-Tests abgesichert.

## Voraussetzungen (Windows 11)

1. [Rust](https://rustup.rs/) (stable)
2. [Node.js](https://nodejs.org/) (für die Tauri-CLI; das UI selbst ist buildfrei)
3. **WebView2 Runtime** – auf Windows 11 bereits vorinstalliert.
4. Microsoft C++ Build Tools (Visual Studio Build Tools mit „Desktop development with C++").
5. Tauri-CLI: `cargo install tauri-cli --version "^2"`

## Bauen & Starten

```bash
# Entwicklungsmodus (Hot-Reload der GUI)
cargo tauri dev

# Produktions-Build (erzeugt .msi und NSIS-Installer unter src-tauri/target/release/bundle/)
cargo tauri build
```

Nur die Kernlogik testen (plattformunabhängig, auch unter Linux/macOS):

```bash
cargo test -p trader-core
```

### Fertigen Windows-Build herunterladen (ohne lokale Toolchain)

Ein Windows-Installer lässt sich **nur auf Windows** erzeugen (MSVC + WebView2). Wer keine
lokale Windows-Toolchain hat, nutzt die **GitHub-Actions-Pipeline** (`.github/workflows/build.yml`):
Sie testet den Core auf Linux und baut auf einem **Windows-Runner** automatisch `.msi` und
`.exe` (Paper-Trading ist der Standardmodus). Die Installer liegen anschließend als
**Artefakt** (`solana-cockpit-trader-windows`) im jeweiligen Actions-Run zum Download bereit.
Manuell auslösbar über den Reiter *Actions → build → Run workflow*.

### GUI-Vorschau ohne Build

`ui/index.html` lässt sich direkt im Browser öffnen. Erkennt die Seite kein
Tauri-Backend, aktiviert sie automatisch ein **Mock-Backend** (simulierte Daten),
sodass das komplette Cockpit interaktiv erkundet werden kann.

## Bedienung

1. **Setup** (rechts): RPC-URL, Jupiter-URL, pump.fun-URL und optional den Pfad zu einer
   Solana-Keypair-Datei eintragen → **Speichern** → **Verbinden & prüfen**.
2. **Handelsstil** und **Modus** oben rechts wählen.
3. **Preis abfragen** / **Demo-Daten laden**, um den Chart und die Indikatoren zu füttern.
4. Das **KI-Signal** zeigt Aktion (BUY/SELL/HOLD), Konfidenz und Begründungen.
5. **Kaufen** öffnet eine Position; **Schließen** realisiert den P/L – alles landet im
   Journal mit Gebühren und Euro-Ergebnis.

## KI-Setup (Claude)

1. Im Setup-Panel unter **„KI · Claude-API"** den Anthropic-API-Key (`sk-ant-…`) eintragen,
   Modell wählen, **KI speichern**.
2. Im Panel **„🧠 Claude-Empfehlung"** auf **Claude fragen** klicken — Claude analysiert die
   aktuelle Marktmomentaufnahme und gibt Aktion, Konfidenz, Begründung und Risiko-Hinweis.

Der Key wird lokal in `claude_key.txt` (App-Config-Ordner) mit `chmod 600` gespeichert, ist in
`.gitignore` ausgeschlossen und wird **nie** ans Frontend zurückgegeben. Rust hat keine offizielle
Anthropic-SDK, daher spricht die App die **Messages-API direkt über HTTPS** an und nutzt
**Structured Outputs** für garantiert parsbares JSON.

## Sicherheit

- Der **Secret-Key verlässt niemals den Prozess** und wird nie in Config oder Journal
  geschrieben. Es wird nur ein **Pfad** zu einer vom Nutzer kontrollierten Keypair-Datei
  gespeichert.
- `.gitignore` schließt `*.keypair`, `*.wallet`, `wallet.json`, `secrets.json`,
  `claude_key.txt`, `.env` aus.
- **Live-Ausführung ist gesperrt**, bis der Signatur-Pfad geprüft und freigeschaltet wurde.

## Roadmap / Live-Trading aktivieren

Der Paper-Pfad ist vollständig. Für echtes On-Chain-Trading sind noch klar abgegrenzte
Schritte offen (jeweils an einer einzigen Stelle isoliert):

1. **`core/src/dex/wallet.rs::sign_message`** – ed25519-Signatur über die serialisierte
   Transaktions-Message implementieren (z. B. via `ed25519-dalek`).
2. **`core/src/dex/executor.rs`** – im `Live`-Zweig eine Jupiter-`/v6/swap`-Transaktion
   holen, mit der Wallet signieren und via RPC `sendTransaction` senden.
3. Optional: Jito-Bundles / Priority-Fees / dedizierter RPC für niedrige Latenz.

> **Realismus-Check:** Für kompetitives Solana-Sniping ist ein Desktop-PC latenzmäßig
> selten schnell genug – die Konkurrenz läuft auf Servern neben den Validatoren. Diese App
> eignet sich hervorragend als Steuer-/Monitoring-Cockpit; die latenzkritische Ausführung
> kann später auf einen gut angebundenen Server ausgelagert werden.

## Lizenz

MIT – siehe [LICENSE](LICENSE).
