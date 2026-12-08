# E04 – Stammdaten & Geschäftspartner

**Phase:** 1 · **Abhängig von:** E01, E02, E03 · **Status:** teilweise (Backend: E04-01, E04-03, E04-05, E04-10, E04-13 ohne Logo; Rest offen)

## Ziel
Verwaltung der eigenen Unternehmensstammdaten und der Geschäftspartner (lokal angelegt oder über Föderation verknüpft), datensparsam und versioniert.

## Kontext / Links
[federation.md](../federation.md), [compliance.md](../compliance.md), [pdfcraft.md](../pdfcraft.md#5-datenmodell-abgleich)
(Felder decken die PDFCraft-Zonen *Absender & Aussehen* und *Empfänger* sowie den Artikelstamm ab), [design.md](../design.md)

## Definition of Done
- Eigene Firma konfigurierbar (Rechtsform, Steuerdaten, Bankverbindung, Logo, Erscheinungsbild), Partner und Artikel anlegbar/suchbar, Änderungen historisiert.

## Issues
Legende: `[x]` fertig, `[~]` teilweise, `[ ]` offen. Offen sind außerdem die Oberfläche (E04-12) und alle Punkte ohne Haken.

- [x] **E04-01 Datenmodell Unternehmen** – Name, Rechtsform, Anschrift, Kontakt, USt-IdNr., Steuernummer, Registerdaten, Geschäftsführung (Pflichtangaben auf Geschäftsbriefen), Bankverbindung, Geschäftsjahr, Währung; Erscheinungsbild für PDFs (Logo, Unterschrift, Design, Akzentfarbe, Schrift, Texte – E07-03). AK: Migration + API. *Umgesetzt:* `GET`/`PUT /api/v1/company`, `GET /api/v1/company/history` ([backend.md](../backend.md#stammdaten-e04)). Logo und Unterschriftsbild folgen mit dem Dateispeicher (S3, E07-03), bis dahin ohne Bild.
- [ ] **E04-02 Onboarding-Assistent** – Erstkonfiguration (Rechtsform, Kontenrahmen, Besteuerungsart, Kleinunternehmer). AK: Profil steuert Folge-Features.
- [x] **E04-03 Geschäftspartner (Kunde/Lieferant)** – CRUD, Typ, Anschrift, E-Mail, USt-IdNr., Käuferreferenz/Leitweg-ID (Peppol-ID: E18-03), bevorzugtes E-Rechnungsprofil, Zahlungsbedingungen, Ansprechpartner, Notizen. AK: Suche + Tests. *Umgesetzt:* `/api/v1/partners` (Liste mit Suche, Filter `kind`, Archivierung statt Löschen); Quelle „lokal angelegt“, die Markierung „föderiert“ kommt mit E04-04.
- [ ] **E04-04 Partner per Domain hinzufügen** – Eingabe `f1.com` → Discovery + Stammdaten-Import (nutzt E05). AK: Partner mit Quelle „föderiert" markiert.
- [x] **E04-05 Stammdaten-Versionierung** – Historie, Gültigkeitszeiträume (Beleg verwendet Stand zum Belegdatum). AK: Änderung verändert alte Belege nicht. *Umgesetzt:* Tabelle `masterdata_versions` (nur anhängend, Gültigkeitszeitraum je Version, `?as_of=` an allen Lese-Endpunkten, `…/history`); die Belege (E06/E07) lesen den Stand zum Belegdatum darüber. Keine zukünftig gültigen Versionen: eine Änderung gilt ab dem Speichern.
- [ ] **E04-06 Sichtbarkeitsstufen** – Je Feld: öffentlich/Partner/privat für die Föderation. AK: Default datensparsam.
- [ ] **E04-07 USt-IdNr.-Prüfung** – Validierung (Format, optional VIES-Abfrage). AK: Ergebnis protokolliert.
- [ ] **E04-08 Import/Export** – CSV-Import von Partnern, Duplikaterkennung (Basis für den Umstieg aus anderen Programmen, [E20](E20-steuerberatung-umstieg.md)). AK: Fehlerreport.
- [ ] **E04-09 Mehrere Unternehmen/Mandanten-Einheiten** – (optional) mehrere Buchungskreise je Instanz. AK: Entscheidung dokumentiert.
- [x] **E04-10 Artikel/Leistungen** – Artikelstamm wie in PDFCraft (Bezeichnung, Einheit, Preis, Steuersatz) plus Erlöskonto; Auswahl im Belegeditor (E07-06). AK: CRUD, Suche, Tests. *Umgesetzt:* `/api/v1/articles`; das Erlöskonto wird erst gegen den Kontenrahmen geprüft, wenn es ihn gibt (E06).
- [ ] **E04-11 Import aus PDFCraft-Sicherung** – `pdfcraft-backup-<datum>.json` (`backupVersion` 2; auch Version 1) einlesen: Absender/Erscheinungsbild → Unternehmen, Kunden → Partner, Artikel → Artikelstamm; ausgestellte Belege optional als Altbelege (nicht nachträglich gebucht). AK: Vorschau mit Duplikaterkennung vor dem Import; Testdatei aus PDFCraft.
- [ ] **E04-12 Stammdaten-Seiten (UI)** – *Partner* (Kunden, Lieferanten, föderiert, Artikel als Tabs) und *Mehr → Unternehmen & Erscheinungsbild* nach design.md. AK: Screenshot-Matrix (E03-08). Mandantenname/-logo und Badge der Shell: E04-13, E04-14.
- [~] **E04-13 Mandantenkontext für die Shell** – Lesender Endpunkt (z. B. `GET /api/v1/tenant` oder Feld in `GET /api/v1/me`) mit Anzeigename und Logo-URL des Unternehmens aus E04-01 (nur diese Felder, datensparsam; jede angemeldete Rolle darf lesen); Logo über einen eigenen, gecachten Download-Endpunkt. Frontend: Name im Überlaufmenü, Logo links neben dem Seitentitel (kompakt nur Logo) nach design.md 2.1, bis zum Eintrag Produktlogo. AK: `make openapi`, Test ohne Logo (Fallback FediFinance), Screenshot-Matrix (E03-08); schließt den offenen Teil von E03-05. *Umgesetzt (Backend):* `GET /api/v1/tenant` mit `display_name` für jede angemeldete Rolle; Logo-URL, Download-Endpunkt und Frontend-Anbindung fehlen noch.
- [ ] **E04-14 Benachrichtigungen (Backend + Badge)** – Tabelle `notifications` (Mandant, Empfängerrolle bzw. -benutzer, Typ, Verweis, Zeitpunkt, gelesen), `GET /api/v1/notifications` (Liste, Anzahl ungelesen), Markieren als gelesen (einzeln/alle), Erzeugen aus anderen Modulen über eine Domain-Schnittstelle (kein HTTP); Aufbewahrung begrenzt (Datensparsamkeit). Frontend: Badge in der oberen Leiste (design.md 2.1) und Liste mit Sprung zum Verweis. Erste Auslöser: Partner-Handshake (E05-06), Export (E13-05), Freigaben (E08). AK: Rechte geprüft, Tests, OpenAPI und Screenshot-Matrix; schließt den offenen Teil von E03-05.
