=== Spider Farmer Stock Sync ===
Contributors: hanfjack
Tags: woocommerce, stock, inventory, google-sheets, spider-farmer
Requires at least: 5.8
Tested up to: 6.6
Requires PHP: 7.4
Stable tag: 1.0.0
License: GPLv2 or later
License URI: https://www.gnu.org/licenses/gpl-2.0.html

Hält den WooCommerce-Warenbestand von Spider-Farmer-Produkten automatisch aktuell – täglicher Abgleich der EU-Bestandsliste (Google Sheet) per SKU.

== Description ==

Dieses kleine Plugin ersetzt einen manuellen Import/Export-Workflow. Es lädt
einmal täglich die Spider-Farmer-Bestandsliste (Google Sheet, EU-Spalte) als CSV
und gleicht die Mengen per SKU mit den WooCommerce-Produkten ab.

* Abgleich per SKU (`wc_get_product_id_by_sku`) – funktioniert für einfache und variable Produkte.
* Umsetzung der Lieferanten-Regel: Produkte mit weniger als 10 Einheiten werden vom Verkauf ausgesetzt (konfigurierbar).
* Robuster CSV-Parser, der Kopfzeilen, Leerspalten und Nicht-Zahlen im Sheet ignoriert – ein separates "Aufräum"-Skript ist nicht nötig.
* Testlauf-/Vorschaumodus (Dry Run), Protokoll und Statusanzeige.
* Täglicher WP-Cron-Lauf zur konfigurierbaren Uhrzeit + WP-CLI-Befehl `wp sfss sync`.

== Konfiguration ==

Siehe README.md im Plugin-Ordner für die Einrichtung der CSV-Quelle.

== Changelog ==

= 1.0.0 =
* Erste Version.
