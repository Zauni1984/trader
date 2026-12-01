# Solana Cockpit Trader

Eine ultraschnelle, KI-gestützte Krypto-Trading-App für **Windows 11**, gebaut mit
**Rust + Tauri**. Fokus: **Solana-Trading über DEX** (Jupiter-Aggregator, pump.fun).
Die App liefert Handels­empfehlungen aus technischen Indikatoren und kann Trades auf
Wunsch automatisiert ausführen. Alle Trades werden inklusive **Gebühren und
Gewinn/Verlust in Euro** aufgezeichnet.

> ⚠️ **Sicherheit zuerst:** Standardmäßig läuft alles im **Demo-/Paper-Modus** (simuliert).
> Der **Live-Modus** führt echte On-Chain-Swaps mit echtem Geld aus — jederzeit per Umschalter
> zwischen Demo und Live wechselbar, mit mehreren Schutzschichten (siehe
> [Live-Trading](#live-trading-echte-on-chain-swaps)). Trading mit Memecoins ist hochriskant –
> nur ~10 % der Sniping-Strategien sind laut Marktdaten nachhaltig profitabel.

![Cockpit](docs/cockpit.png)

## Features

- **Cockpit-GUI** im Armaturenbrett-Stil: Candlestick-Chart mit EMA-Overlays, Neon-Gauges
  (RSI, Konfidenz, Trefferquote), Signal-Panel, P/L-Cluster in Euro.
- **Regel-Signal-Engine** mit gewichteter Aggregation aus RSI, EMA-Cross, MACD,
  Bollinger-Bändern und VWAP.
- **Echte KI-Empfehlung via Claude** (Anthropic Messages API): Marktmomentaufnahme +
  Regel-Signal + **aktuelle Krypto-News** gehen an Claude, das eine strukturierte Empfehlung
  (Aktion, Konfidenz, Begründung, Risiko-Hinweis) als garantiertes JSON zurückliefert.
  Modellwahl (Opus 4.8 / Sonnet 5 / Haiku 4.5); **API-Key lokal & maskiert gespeichert**,
  nie ans Frontend zurückgegeben. Der Auto-Pilot kann den Handel **vollständig von der KI
  steuern** lassen (Option „KI steuert den Handel").
- **Erweiterte Indikatoren**: zusätzlich zu RSI/EMA/SMA/MACD/Bollinger/ATR/VWAP jetzt auch
  **Stochastik (%K/%D), Williams %R, CCI, ADX (+DI/−DI), OBV und ROC** — alle im Cockpit sichtbar
  und Teil der KI-Analyse.
- **Krypto-News (RSS)**: Live-Schlagzeilen von **CoinDesk, Cointelegraph und Decrypt** im Cockpit;
  sie fließen zusätzlich in die KI-Bewertung ein.
- **CSV-Export für das Finanzamt**: alle Trades sauber als RFC-4180-CSV (UTF-8) mit Zeitstempeln,
  Gebühren und P/L in EUR — direkt importierbar in Steuer-/Analyse-Tools. Export-Knopf im
  Positions-Panel; die Datei wird zusätzlich im App-Datenordner (`exports/`) gespeichert.
- **Einstellungsmenü**: DEX-Verbindung, Token-Suche, Auto-Pilot-Regeln und Claude-API liegen in
  einem eigenen ⚙-Menü (Schublade), nicht mehr im Hauptfenster.
- **Drei Handelsstile**: `Sniping` (momentum-lastig, kurze Fenster), `Scalping`
  (mean-reversion), `Swing` (trendfolgend) – jeder mit eigenen Indikator-Parametern.
- **Zwei Ausführungsmodi**: `Empfehlung` (Mensch bestätigt) und `Auto` (automatische
  Ausführung ab Mindest-Konfidenz).
- **Auto-Pilot (Hochfrequenz-Handel)**: ein autonomer Handels­roboter mit professionellen
  Risikoregeln — **Stop-Loss**, **Take-Profit**, **Trailing-Stop**, **Zeit-Exit**,
  **Gegensignal-Exit**, **Cooldown**, **Max-Positionen** und **Tages-Verlustlimit
  (Kill-Switch)**. Läuft in einer Backend-Schleife im konfigurierbaren Tick-Intervall und
  zeigt jede Aktion in einem Live-Aktivitätsprotokoll. Die Entscheidungslogik ist rein und
  unit-getestet.
- **Token-Suche**: jedes beliebige Solana-Token per Symbol, Name oder Mint-Adresse finden
  (Jupiter Token API v2) und mit einem Klick handeln — die Decimals werden automatisch
  übernommen.
- **Live-P/L & Trade-Details**: offene Positionen zeigen den **unrealisierten P/L in Echtzeit**;
  ein Klick auf eine Position öffnet alle Details (Ein-/Ausstiegspreis, Gebühren, P/L in € und %,
  On-Chain-Signaturen).
- **Trade-Journal (SQLite)**: jede Position mit Ein-/Ausstieg, Gebühren und realisiertem
  P/L in Euro; Aggregatstatistiken (Trefferquote, Gebühren gesamt, offene Positionen).
- **DEX-Anbindung**: Live-SOL-Preis und Token-Preise via Jupiter, pump.fun-Watchlist der
  neuesten Tokens, USD→EUR-Umrechnung via EZB-Kurs (Frankfurter API).
- **Demo- (Paper-) und Live-Handel** per Umschalter: Demo simuliert Fills; Live führt echte
  On-Chain-Swaps über Jupiter aus (signiert lokal, gesendet via RPC).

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
**Tauri-Bridge-Layer** (`src-tauri`). Der Core ist mit 72 Unit-Tests abgesichert.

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

## Auto-Pilot (autonomer Hochfrequenz-Handel)

Im Panel **„🤖 Auto-Pilot"** lässt sich der Bot mit einem Klick starten/stoppen. Er handelt
das **aktuell getrackte Token in der aktuellen Umgebung** (Demo *oder* Live) automatisch nach
konfigurierbaren Regeln. Eine Backend-Schleife pollt im **Tick-Intervall** den Preis, wertet
das Signal aus und wendet die Risikoregeln an:

| Regel | Bedeutung |
|-------|-----------|
| **Stop-Loss %** | schließt bei ≥ X % Verlust gegenüber dem Einstieg |
| **Take-Profit %** | schließt bei ≥ X % Gewinn |
| **Trailing-Stop %** | sichert Gewinne: schließt bei X % Rückgang vom Hoch (nur im Plus) |
| **Zeit-Exit** | schließt eine Position nach X Sekunden (kein Bag-Holding) |
| **Gegensignal-Exit** | schließt, wenn das Signal auf VERKAUF dreht |
| **Min. Konfidenz** | Mindest-Signalstärke für einen Einstieg |
| **Cooldown** | Mindestabstand zwischen zwei Einstiegen (Anti-Overtrading) |
| **Max. Positionen** | Obergrenze gleichzeitig offener Positionen |
| **Tages-Verlustlimit €** | **Kill-Switch**: stoppt neue Käufe ab X € Tagesverlust (Exits laufen weiter) |

Jede Aktion (Kauf, Exit mit Grund + P/L, Fehler) erscheint im **Live-Aktivitätsprotokoll**. Die
Entscheidungslogik liegt rein und UI-unabhängig in [`core/src/autotrader.rs`] und ist mit
Unit-Tests für jede Regel abgesichert.

> ⚠️ Im **Live-Modus** bewegt der Auto-Pilot **echtes Geld** ohne weitere Einzelbestätigung —
> Regeln vorher im Demo-Modus prüfen und mit Kleinstbeträgen starten. Es gelten weiterhin alle
> Live-Gates (Ordergrößen-Limit, Preis-Impact-Schutz, Fee-Payer-Prüfung).

## Kraken Futures — gehebeltes Long/Short (BTC/ETH)

Ergänzend zum Solana-DEX-Spot-Handel gibt es einen **Kraken-Futures-Pfad** für **Long- und
Short-Positionen mit Hebel** auf BTC/ETH (und SOL). Kraken Futures ist **EU-reguliert** und für
deutsche Privatkunden zugänglich und bietet eine **Demo-/Testnet-Umgebung**.

- **Panel „⚡ Kraken Futures"**: Coin-Auswahl (BTC/ETH/SOL), Mark-Preis, Hebel, Ordergröße,
  **LONG-/SHORT-Buttons**, Liste der offenen Positionen (mit unrealisiertem P/L) und Schließen.
- **Signatur** exakt nach Krakens Derivatives-REST-Spezifikation:
  `Authent = Base64(HMAC-SHA512(Base64Decode(secret), SHA256(postData + Nonce + endpointPath)))`
  — die Krypto-Bausteine sind gegen Standard-Testvektoren (SHA-256, RFC-4231 HMAC-SHA512) abgesichert.
- **API-Key + Secret** werden **lokal** in `kraken_key.txt` / `kraken_secret.txt` (chmod 600) gespeichert,
  sind in `.gitignore` ausgeschlossen und werden **nie** ans Frontend zurückgegeben.
- **Standard = Demo/Testnet** (kein echtes Geld). Live bewegt echtes Geld; jede Order wird einzeln
  bestätigt. Der Hebel hat **kein eingebautes Limit** — hohes Liquidationsrisiko, zuerst in der Demo testen.

> ⚠️ Rechtlicher Hinweis: Für Krypto-CFDs gilt in der EU ein Hebel-Limit von 2:1; für Krypto-Futures/
> Perpetuals an zugelassenen Börsen gelten eigene Regeln, die sich ändern können. Prüfe die aktuelle
> Lage bei BaFin/ESMA und die Verfügbarkeit bei Kraken für deinen Wohnsitz, bevor du mit echtem Geld handelst.

## Live-Trading (echte On-Chain-Swaps)

Der **Demo/Live-Umschalter** oben rechts wechselt jederzeit zwischen simuliertem und echtem
Handel. Der Live-Pfad ist vollständig implementiert:

1. **Quote** von Jupiter (`/swap/v1/quote`),
2. **Swap-Transaktion** bauen (`/swap/v1/swap`),
3. **Signieren** mit deinem Wallet (ed25519 über die Transaktions-Nachricht),
4. **Senden** via RPC `sendTransaction` und **Bestätigung** via `getSignatureStatuses`.

Voraussetzungen im Setup: **Wallet-Keypair-Datei** (`solana-keygen`-Format) und ein **aktives
Token** (Mint + Decimals; per Klick aus der pump.fun-Watchlist übernehmbar).

**Sicherheits-Gates (mehrschichtig):**
- **Ordergrößen-Limit** (`max_live_trade_sol`, Standard 0,5 SOL) — Blast-Radius-Begrenzung.
- **Preis-Impact-Schutz** (`max_price_impact_pct`, Standard 15 %) — bricht schlechte Routen ab.
- **Fee-Payer-Prüfung** — signiert nur, wenn deine Wallet Konto 0 der Transaktion ist (kann nie
  zum Signieren einer fremden Transaktion verleitet werden).
- **Keypair-Konsistenzprüfung** beim Laden (Pubkey muss zum Seed passen).
- **Einzelbestätigung** pro Live-Order in der UI.
- Positionen werden **in ihrer eigenen Umgebung** geschlossen (eine Demo-Position bleibt immer
  simuliert, auch wenn gerade Live aktiv ist).

> Der latenzkritische Pfad läuft weiterhin auf dem Desktop. Für kompetitives Sniping empfiehlt
> sich später ein server­naher RPC/Jito-Aufbau — die Architektur ist dafür vorbereitet.

## Sicherheit

- Der **Secret-Key verlässt niemals den Prozess** und wird nie in Config oder Journal
  geschrieben. Es wird nur ein **Pfad** zu einer vom Nutzer kontrollierten Keypair-Datei
  gespeichert.
- `.gitignore` schließt `*.keypair`, `*.wallet`, `wallet.json`, `secrets.json`,
  `claude_key.txt`, `.env` aus.
- **Live-Ausführung** ist implementiert und hinter den oben genannten Gates abgesichert;
  Standard bleibt der **Demo-Modus**.

## Realismus-Check & nächste Schritte

Der latenzkritische Pfad läuft aktuell auf dem Desktop. Für **kompetitives Sniping** ist ein
Desktop-PC oft nicht schnell genug – die Konkurrenz läuft auf Servern neben den Validatoren.
Mögliche Ausbaustufen: **Jito-Bundles**, dedizierter/servernaher RPC, Auto-Modus mit
Claude-Bestätigungsschwelle. Vor produktivem Live-Einsatz mit größeren Beträgen empfiehlt sich
ein unabhängiges Sicherheits-Audit des Signatur- und Sendepfads.

## Lizenz

MIT – siehe [LICENSE](LICENSE).
