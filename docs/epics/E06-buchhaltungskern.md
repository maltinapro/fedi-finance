# E06 – Buchhaltungskern & Rechnungen

**Phase:** 1 · **Abhängig von:** E04 · **Status:** in Arbeit

## Ziel
Doppelte Buchführung als Kern (auch für EÜR nutzbar), Kontenrahmen, Buchungsjournal, Ausgangs- und Eingangsrechnungen, Umsatzsteuer – unveränderbar nach Festschreibung.

## Kontext / Links
[compliance.md](../compliance.md)

## Definition of Done
- Rechnung erstellen → buchen → Journal/Konto/Saldenliste sichtbar; Festschreibung verhindert Änderungen; Storno funktioniert.

## Issues
- [x] **E06-01 Kontenrahmen** – SKR03/SKR04 als Daten, Konten-Verwaltung, Kontoarten. AK: Import + Tests.
  *Handbuch:* Kapitel `accounts` (de/en, Markdown in `frontend/manual/`, statisch gebaut mit `scripts/build-manual.mjs`) mit „?"-Links an den Feldern des Kontenplans.
  *Umgesetzt:* SKR03/SKR04 als eingebettete CSV-Daten (`domain/data/`, kuratierter Auszug der Standardrahmen, von der Steuerberatung zu prüfen, [#45](https://github.com/maltinapro/fedi-finance/issues/45)), Kontoarten `asset`/`liability`/`equity`/`revenue`/`expense`/`statistical` mit Normalseite, Tabelle `accounts` (Migration `0013`; Konten werden nie gelöscht, Nummer/Herkunft unveränderlich per Trigger), `GET|POST /api/v1/accounts`, `GET|PUT /api/v1/accounts/{number}`, `POST /api/v1/accounts/import` (wiederholbar, kein Mischen von SKR03 und SKR04, Standard aus dem Steuerprofil) mit Audit-Log; Rechte `bookings.read`/`bookings.write`; Nachtrag: Zurücksetzen des Kontenplans `DELETE /api/v1/accounts` (Migration `0014`), solange nichts bebucht ist, damit ein falsch importierter Rahmen (SKR 04 statt SKR 03) ersetzt werden kann; eine Umrechnung zwischen den Rahmen gibt es bewusst nicht. siehe [backend.md](../backend.md#kontenrahmen-e06-01). Nicht enthalten: CSV-Import eigener Konten, Prüfung des Erlöskontos der Artikel (`ArticleData.revenue_account`) gegen den Kontenrahmen und Personenkonten (Debitoren/Kreditoren) – diese folgen mit E06-05/E06-06/E06-07; die Sperre der Kontoart-Änderung bei bebuchten Konten folgt mit E06-02; Oberfläche: Seite `/accounting` mit Kontenplan (Suche, Filter nach Kontoart, inaktive Konten, Anlegen/Bearbeiten, Deaktivieren/Aktivieren, Import von SKR 03/04), siehe [frontend.md](../frontend.md#buchhaltung-e06).
- [ ] **E06-02 Buchungs-Engine** – Buchungssatz (Soll/Haben, Dezimalarithmetik), Validierung, Mehrfachbuchung, Geschäftsjahr/Perioden. AK: Property-Tests (Soll = Haben). **Pflicht:** die Migration ersetzt `accounts_in_use()` (Migration `0014`, bisher immer `false`) durch eine Prüfung gegen die Buchungstabelle, sonst ließe sich der Kontenplan mit vorhandenen Buchungen zurücksetzen; mit Test.
- [ ] **E06-03 Festschreibung & Storno** – Append-only, Storno-/Korrekturbuchung, Periodensperre. AK: Update auf festgeschriebene Buchung unmöglich (DB-Constraint + Tests).
- [ ] **E06-04 Nummernkreise** – Lückenlos, je Belegart/Jahr, nebenläufigkeitssicher. AK: Lasttest ohne Lücken.
- [ ] **E06-05 Umsatzsteuer** – Steuersätze, Steuerschlüssel, Reverse Charge, innergemeinschaftliche Lieferung, Kleinunternehmer. Steuerfall **je Belegposition** passend zu den Kategorien von PDFCraft `v0.41.0` ([pdfcraft.md](../pdfcraft.md#1a-neu-seit-v0340)): Regelsteuer 19/7 % (S), steuerfrei nach § 4 UStG mit konkreter Vorschrift (E, optional VATEX-Code), Reverse Charge § 13b (AE), innergemeinschaftliche Lieferung § 4 Nr. 1b/§ 6a (K), Ausfuhr § 4 Nr. 1a/§ 6 (G); Kleinunternehmer § 19 je Beleg aus dem Steuerprofil (E04-02). Artikel (E04-10) erhalten eine Standard-Steuerkategorie als Vorschlag für die Position. Plausibilitäten vor der Freigabe: USt-IdNr. beider Seiten (AE, K; VIES-Prüfung E04-07), Partnerland EU ≠ DE (K) bzw. Drittland (G, Warnung), Hinweistexte; je Fall Erlös-/Steuerkonto und Steuerschlüssel (DATEV, E20-02), Kennzahlen der Voranmeldung (E09-05) und Zusammenfassende Meldung (E21-07). Voraussetzungen von § 6/§ 6a (Nachweise) prüft weder PDFCraft noch FediFinance automatisch – Hinweis im Editor. AK: Testfälle je Fall (auch gemischt und Gutschrift); Texte und Zuordnung von der Steuerberatung geprüft ([#45](https://github.com/maltinapro/fedi-finance/issues/45)).
- [ ] **E06-06 Ausgangsrechnung** – Entwurf → Freigabe → Versand; Positionen, Rabatte, Leistungsdatum/-zeitraum, Fälligkeit, Zahlungsbedingungen; Pflichtangaben § 14 UStG; Bearbeitung im Belegeditor (E07-06), PDF bei Freigabe (E07-07). AK: Validierung.
- [ ] **E06-07 Eingangsrechnung** – Erfassung (manuell, per Föderation, Upload), Prüfung/Freigabe-Workflow (offene Freigaben als Benachrichtigung über E04-14), Kontierung. AK: Vier-Augen-Option.
- [ ] **E06-08 Gutschrift/Storno-Rechnung** – Bezug zur Ursprungsrechnung. AK: Buchungen konsistent.
- [ ] **E06-09 Auswertungen** – Journal, Kontenblatt, Summen-/Saldenliste, BWA, offene Posten. AK: Abgleich mit Testdaten.
- [ ] **E06-10 Kostenstellen/Projekte (optional)** – Dimensionen für Buchungen. AK: Entscheidung dokumentiert.
- [ ] **E06-11 Mehrwährung (später)** – Kursverwaltung, Bewertung. AK: Entscheidung dokumentiert.
- [ ] **E06-12 Fachliche Testsuite** – Referenzfälle (Beispielbuchhaltungen) als Golden Tests. AK: In CI.
- [ ] **E06-13 Vorgangskette** – Angebot → Auftragsbestätigung → Lieferschein → Rechnung als Folgebelege (wie in PDFCraft), nicht buchungsrelevante Belege mit eigenen Nummernkreisen; Übernahme von Positionen und Partner. AK: Folgebeleg übernimmt Daten, Bezüge sichtbar.
