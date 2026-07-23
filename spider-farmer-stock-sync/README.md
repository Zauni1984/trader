# Spider Farmer Stock Sync

Ein kleines WordPress-/WooCommerce-Plugin für **hanfjack.de**, das den Warenbestand
der Spider-Farmer-Produkte automatisch aktuell hält. Es ruft **täglich** die
EU-Bestandsliste aus dem Google-Sheet ab und gleicht sie **per SKU** mit den
WooCommerce-Produkten ab.

---

## Was das Plugin macht

1. Lädt die konfigurierte Bestands-CSV (EU-Spalte des „Spider Farmer Stock“-Sheets).
2. Liest sauber `SKU → Menge` aus – Kopfzeilen, Leerspalten und Texte wie
   „no stock“ werden automatisch übersprungen (ein separates Aufräum-Skript ist
   **nicht** nötig).
3. Sucht zu jeder SKU das passende WooCommerce-Produkt (`wc_get_product_id_by_sku`).
4. Setzt die Lagermenge und den Status nach der **Spider-Farmer-Regel**:
   > *Products with fewer than 10 units in stock are suspended from sales.*
   - Menge **< 10** → Menge `0` + Status **nicht vorrätig** (Standard, konfigurierbar).
   - Menge **≥ 10** → Menge übernehmen + Status **vorrätig** (optional per Deckel begrenzt).
5. Protokolliert das Ergebnis und läuft einmal pro Tag per WP-Cron.

### Standard-Spaltenzuordnung (bereits voreingestellt)

Das Stock-Sheet hat pro Region zwei Spalten (`Total Inventory`, `Sales Remarks`):

| Spalte | A   | C  | **E**  | G  | I  | K  |
|--------|-----|----|--------|----|----|----|
| Region | SKU | US | **EU** | AU | UK | CA |

Die EU-Menge beginnt also bei **E5** – genau darauf ist das Plugin voreingestellt
(SKU-Spalte `A`, Bestands-Spalte `E`).

---

## Installation

1. Den Ordner `spider-farmer-stock-sync/` nach `wp-content/plugins/` kopieren
   (oder als ZIP über *Plugins → Installieren → Plugin hochladen*).
2. Plugin aktivieren.
3. Unter **WooCommerce → Spider Farmer Stock** konfigurieren.

---

## CSV-Quelle einrichten (wichtig)

Das Plugin braucht eine **CSV-URL**, die es ohne Login abrufen kann. Es gibt drei
Wege – je nachdem, welche Rechte du am Quell-Sheet hast:

### A) Du bist Eigentümer des Sheets → „Im Web veröffentlichen“
*Datei → Freigeben → Im Web veröffentlichen* → gewünschten Tab (**EU**) wählen →
Format **CSV** → veröffentlichen. Die erzeugte URL sieht so aus:

```
https://docs.google.com/spreadsheets/d/e/2PACX-.../pub?gid=0&single=true&output=csv
```

Diese URL ins Feld **CSV-Quelle** eintragen. Fertig.

### B) Das Sheet ist „Jeder mit dem Link (Betrachter)“ freigegeben
Einfach die **normale Sheet-URL** (mit `gid` des EU-Tabs) eintragen – das Plugin
wandelt sie automatisch in einen CSV-Export um:

```
https://docs.google.com/spreadsheets/d/1tRHmdvxmJvSz2RjhBBhvaMR_clL3tUgr_PFYi02e7jg/edit#gid=0
```

### C) Das Sheet ist **nur mit dir** geteilt (aktueller Fall) → Spiegel-Sheet
Die Original-Stockliste gehört Spider Farmer und ist nur mit deinem Google-Konto
geteilt – du kannst sie selbst **nicht** veröffentlichen. Lösung: ein eigenes
**Spiegel-Sheet** in deinem Drive, das per `IMPORTRANGE` live aus dem Original zieht
und das **du** veröffentlichen darfst.

1. Neues Google-Sheet in deinem Drive anlegen (z. B. „Hanfjack EU Stock Mirror“).
2. In Zelle `A1` einfügen:
   ```
   =IMPORTRANGE("1tRHmdvxmJvSz2RjhBBhvaMR_clL3tUgr_PFYi02e7jg"; "Stock!A1:L400")
   ```
   (Beim ersten Mal auf „Zugriff erlauben“ klicken. Blattname `Stock` ggf. anpassen.)
3. Dieses Spiegel-Sheet wie unter **A)** „Im Web veröffentlichen“ (CSV).
4. Die Veröffentlichungs-URL ins Plugin eintragen.

So bleibt der Bestand automatisch synchron, ohne dass du Zugriff auf die
Veröffentlichungs-Einstellungen des Originals brauchst.

> Für den **Dealer Price Lookup** (Preise) gilt dasselbe Prinzip. Dieses Plugin
> synchronisiert bewusst nur den **Bestand**; die Preisliste wird nicht benötigt,
> da die Stockliste bereits `SKU + EU-Menge` enthält.

---

## Einstellungen

| Einstellung | Bedeutung | Standard |
|---|---|---|
| Automatik aktivieren | Täglicher Cron-Abgleich an/aus | aus |
| CSV-Quelle | CSV-/Sheet-URL (s. o.) | – |
| SKU-Spalte | Spalte mit der SKU | `A` |
| Bestands-Spalte (EU) | Spalte mit der EU-Menge | `E` |
| Mindestbestand | Schwelle für „ausgesetzt“ | `10` |
| Verhalten unter Mindestbestand | `0` + nicht vorrätig **oder** echte Menge | `0` + nicht vorrätig |
| Maximale Menge (Deckel) | Obergrenze für angezeigte Menge (`0` = kein Deckel) | `0` |
| Lagerverwaltung | „Manage stock“ + Menge setzen | an |
| Produkte ohne Sheet-Eintrag | unverändert lassen **oder** SF-Produkte auf nicht vorrätig | unverändert |
| Uhrzeit | Stunde des täglichen Laufs (Shop-Zeitzone) | 4 |

---

## Bedienung

- **Testlauf (Vorschau):** zeigt alle geplanten Änderungen an, **ohne** zu speichern.
- **Jetzt synchronisieren:** führt den Abgleich sofort live aus.
- **WP-CLI:**
  ```bash
  wp sfss sync            # live
  wp sfss sync --dry-run  # Vorschau
  ```
- **Logs:** unten auf der Einstellungsseite sowie unter
  *WooCommerce → Status → Protokolle* (Quelle `spider-farmer-stock-sync`).

---

## Hinweise & Sicherheit

- Es werden **nur** Produkte angefasst, deren SKU in der Liste vorkommt (bzw. bei
  der optionalen „ohne Eintrag“-Regel nur SKUs mit SF-/SE-/SUPP-Präfix).
- Erst mit **Testlauf** prüfen, dann Automatik aktivieren.
- Alle Formulare sind mit Nonces und `manage_woocommerce`-Rechteprüfung abgesichert;
  Eingaben werden serverseitig bereinigt.
- Deinstallation entfernt Optionen und den Cron-Job wieder.
