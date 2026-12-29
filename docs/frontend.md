# Frontend

Das Frontend (`frontend/`) ist eine Single-Page-App in TypeScript mit React 19 und Vite (wie PDFCraft). Gestaltung und
Bausteine: [design.md](design.md); Strategie für den übernommenen PDFCraft-Code: [pdfcraft.md](pdfcraft.md#6-frontend-strategie).
Umgesetzt in [E03](epics/E03-frontend.md).

## Bausteine und Entscheidungen

| Thema | Entscheidung |
| --- | --- |
| UI | Eigene Komponenten auf dem Design-System aus PDFCraft (`src/design/`); keine UI-Bibliothek (kein Radix/shadcn/Tailwind) |
| Router | `react-router` mit echten Pfaden; Auth-Guard um die Shell (`RequireAuth`), Rechteprüfung pro Seite (`RequirePermission`) |
| Server-State | TanStack Query (`/api/v1/me`, später alle Listen) |
| API-Client | `openapi-fetch` über den generierten Typen `src/api/schema.d.ts` (`make openapi`); Fehler sind `ApiError` (RFC 9457) bzw. `NetworkError` |
| Auth | `oidc-client-ts`: Authorization Code + PKCE gegen den Rauthy des Mandanten (öffentlicher Client `fedifinance-app`) |
| i18n | Eigener Nachrichtenkatalog (`src/i18n/messages.ts`, de/en); der englische Katalog ist als `Record<MessageKey, string>` typisiert, fehlende Schlüssel brechen den Build |
| Zahlen | Beträge sind Dezimal-Strings wie in der API (`src/lib/money.ts`, `BigInt`), nie `number`/Float |

Der Katalog statt `tr(de, en)` wie in PDFCraft: Texte der Shell und der Fachmodule liegen zentral, sind typsicher und
können später von der KI-/Hilfe-Funktion wiederverwendet werden. Der Belegeditor (E07) bringt seine eigenen Texte aus dem
gemeinsamen Paket mit.

## Struktur

| Pfad | Inhalt |
| --- | --- |
| `src/design/` | Design-System, Kopie aus PDFCraft (Herkunft: `src/design/UPSTREAM.md`); von Prettier ausgenommen |
| `src/components/` | Shell (obere Leiste mit Mandantenlogo, Navigation, Benachrichtigungsglocke, Überlaufmenü mit Mandantenname), Theme-Provider, FediFinance-Icons |
| `src/ui/` | Formular- und Tabellenbausteine: `TextField`, `TextAreaField`, `SelectField`, `ComboboxField` (Auswahl mit Suche für lange Listen, z. B. Konten; `lib/matchOptions.ts`), `CheckboxField`, `FileField`, `MoneyField`, `BlobImage`, `ErrorSummary`, `DataTable`, `Pagination`, `Tabs`, `StatusChip` |
| `src/auth/` | OIDC-Client, `AuthProvider`, Callback, Guards, Rechte (`permissions.ts` spiegelt `fedifinance_domain::auth`) |
| `src/api/` | API-Client, Fehlertypen, `GET /api/v1/me`, Stammdaten-Aufrufe und Mandant (`masterdata.ts`), Logo/Unterschrift (`images.ts`), Importe/CSV-Export (`imports.ts`), USt-IdNr.-Prüfung (`vat.ts`), Benachrichtigungen (`notifications.ts`), generierte Typen |
| `src/i18n/` | Nachrichtenkatalog, `I18nProvider` (Sprache, Datum-/Zahlen-/Währungsformat) |
| `src/pages/` | Seiten (`Partners.tsx`, `Company.tsx`, …); `Catalog.tsx` (Komponentenkatalog) existiert nur in der Entwicklung |
| `src/pages/setup/` | Einrichtungsassistent (E04-02): Schritte (`steps.tsx`), `StepForm`, Fortschrittsanzeige `SetupProgress`, Zustand und Weiterleitungslogik (`setupState.ts`) |
| `src/pages/accounting/` | Buchhaltung (E06): `Accounting` (Seite), `AccountsSection` (Kontenplan), `AccountForm`, `ImportChartCard` (Import SKR 03/04), `ResetChartCard` (Kontenplan zurücksetzen), `JournalSection`/`PostingForm` (Journal, Buchen), `RulesSection`/`RuleForm` (Buchungsregeln); Clients `src/api/accounts.ts`, `src/api/postings.ts` |
| `src/pages/masterdata/` | Bausteine der Stammdaten: `MasterdataTab` (Liste), `PartnerForm`, `FederatedPartnerForm`, `ArticleForm`, `CompanyForm` (Feldgruppen in `companyFields.tsx`, auch vom Assistenten genutzt), `PartnerDetail`, `VatCheck`, `PartnerCsvCard`, `PdfcraftImportCard`, `CompanyImagesCard` (Logo & Unterschrift), `ImportReportView` (+ Hook `importFlow.ts`), `VersionHistory`, Formular-Hilfen (`formSupport.ts`) und Entwurfs-Typen (`*Draft.ts`) |
| `src/nav.ts` | Navigationsziele und die Rechte, die sie sichtbar machen |
| `public/` | `config.json` (Laufzeit-Konfiguration), Logo, `theme-init.js` |

## Laufzeit-Konfiguration

Das Bundle ist mandantenneutral. Die mandantenspezifischen Werte liegen in `/config.json` neben dem Bundle:

```json
{ "authority": "https://acme.example.com/auth/v1", "clientId": "fedifinance-app", "apiBaseUrl": "" }
```

- `authority`: Rauthy des Mandanten (OIDC-Issuer, z. B. `https://<mandant-domain>/auth/v1`).
- `clientId`: öffentlicher Client (PKCE, kein Secret im Browser); im Bootstrap (`deploy/rauthy/bootstrap/clients.json`) ist das `fedifinance-app`.
- `apiBaseUrl`: leer = gleicher Ursprung wie die App (Reverse-Proxy bzw. Vite-Proxy); sonst die URL der API.

Die Datei im Repository (`frontend/public/config.json`) enthält die Werte der Dev-Umgebung. Im Image wird sie durch eine
gemountete Datei (z. B. aus einer ConfigMap) ersetzt. Fehlt sie im Entwicklungsmodus ganz, gelten dieselben Dev-Werte.

## Anmeldung

1. Anonyme Besucher werden zum Identity-Provider weitergeleitet (Authorization Code + PKCE, `S256`); der Zielpfad reist im
   OIDC-`state` mit und wird nur übernommen, wenn er ein Pfad derselben Herkunft ist (Schutz vor Open Redirect).
2. `/auth/callback` löst den Code ein und springt zum Zielpfad. Schlägt das fehl, erscheint eine Fehlerseite mit Button –
   keine automatische Weiterleitung, damit keine Schleife zwischen App und Identity-Provider entsteht.
3. **Tokens liegen nur im Arbeitsspeicher**, nie in `localStorage`/`sessionStorage` (in `sessionStorage` steht nur der
   kurzlebige Login-Zustand während der Weiterleitung). Ein Neuladen der Seite meldet deshalb still über die
   SSO-Sitzung des Identity-Providers neu an. Das Access-Token wird mit dem Refresh-Token erneuert (kein iframe).
4. Rollen und Rechte kommen **autoritativ von `GET /api/v1/me`**, nicht aus dem Token. `can('documents.read')` steuert,
   was die Oberfläche zeigt; durchgesetzt wird es immer vom Backend.
5. Antwortet die API mit `401` und ist die Sitzung nicht erneuerbar, startet die App die Anmeldung neu.
6. Abmelden beendet auch die Sitzung des Identity-Providers und landet auf `/signed-out`.

## Navigation und Rechte

| Ziel | Sichtbar mit Recht |
| --- | --- |
| Start | immer |
| Belege | `documents.read` |
| Partner (Stammdaten: Kunden, Lieferanten, Artikel) | `masterdata.read` |
| Buchhaltung (Kontenplan, Journal, Regeln) | `bookings.read` oder `reports.read` (Inhalte nur mit `bookings.read`) |
| Mehr | immer; Einträge Benutzer & Rollen (`users.manage`), Unternehmen & Erscheinungsbild (`masterdata.read`, Route `/more/company`), Export (`exports.create`) |
| Einrichtung (`/setup`, kein Navigationsziel) | `settings.manage`; erreichbar über die Weiterleitung nach dem Login sowie die Karten auf der Start- und der Unternehmensseite |

Eine Seite ohne Recht zeigt „Kein Zugriff". Neue Ziele: in `src/nav.ts` eintragen, Route in `src/App.tsx`, Texte in
beiden Sprachen in `src/i18n/messages.ts`.

## Buchhaltung (E06)

**`/accounting`** (`src/pages/accounting/`) hat für alle mit `bookings.read` die Reiter *Kontenplan* (E06-01, Standard),
*Journal* und *Regeln* (E06-02), ausgewählt über `?tab=accounts|journal|rules`; der Reiter *Regeln* nennt die Zahl offener
Vorschläge. Wer nur `reports.read` hat, sieht den Leerzustand „Noch keine Buchungen". Auswertungen und Umsatzsteuer folgen mit
den weiteren Issues des Epics.

- **Journal:** Auswahl von Geschäftsjahr (aktuelles + Folgejahr und neun Vorjahre) und Periode, Buchungen mit allen Zeilen,
  Regelhinweis und Betrag; ohne Firmendaten ein Leerzustand mit Link zur Einrichtung.
- **Buchen (`bookings.write`):** `PostingForm` mit Belegdaten und beliebig vielen Zeilen (`MoneyField`, Beträge als
  Dezimalstrings), laufende Summen und Differenz, Prüfung vor dem Senden. Konten werden im `ComboboxField` nach Nummer oder
  Name gesucht; Zeilen lassen sich bis auf eine entfernen, ihre Fehler verschwinden mit (`itemRemoved` in `useSaveForm`). Passt eine aktive Regel
  (`GET /api/v1/posting-rules/match`, entprellt), bietet ein Hinweis *Vorschlag übernehmen* an; gebucht wird nur durch den
  Menschen. Gebuchtes lässt sich nicht bearbeiten.
- **Regeln:** Liste mit Herkunft, Belegen („3 von 3 Buchungen"), Status und Anwendung; *Freigeben*, *Ablehnen*,
  *Abschalten* und *Neue Regel* nur mit `bookings.write`. „?"-Themen `posting-rules`, `learned-rules`, `rule-pattern`,
  `rule-accounts` im Handbuchkapitel `postings`.

- **Liste:** `GET /api/v1/accounts` (`src/api/accounts.ts`), Suche nach Nummer oder Name (entprellt), Auswahl der Kontoart,
  Filter *Inaktive anzeigen*, Seiten zu 50 Konten. Spalten: Kontonummer, Name, Kontoart, Kontenrahmen (SKR 03/04 oder
  *Eigenes Konto*), Status. Ohne Konten erklärt ein Leerzustand, wie man den Kontenplan anlegt.
- **Anlegen/Bearbeiten (`bookings.write`):** `AccountForm` prüft die Nummer clientseitig (4–8 Ziffern) und zeigt
  Serverfehler (z. B. Nummer vergeben) am Feld. Die Nummer ist nach dem Anlegen gesperrt; ohne `bookings.write` ist das
  Formular schreibgeschützt. Einzelne Konten werden nie gelöscht: *Deaktivieren*/*Aktivieren* sendet `PUT /api/v1/accounts/{number}`
  mit `active`.
- **Import (`bookings.write`):** *Kontenrahmen importieren* öffnet `ImportChartCard` (SKR 03, SKR 04 oder, ohne Auswahl,
  der Rahmen aus dem Steuerprofil) und sendet `POST /api/v1/accounts/import`. Die Meldung nennt neu angelegte und bereits
  vorhandene Konten; ein zweiter Rahmen führt zu 409, ein fehlender Rahmen im Steuerprofil zu einem Fehler am Feld.
- **Zurücksetzen (`bookings.write`):** *Kontenplan zurücksetzen* öffnet `ResetChartCard` mit der Anzahl der Konten (`GET
  /api/v1/accounts?per_page=1&include_inactive=true`) und sendet nach *Alle Konten löschen* `DELETE /api/v1/accounts`; die Meldung
  nennt die gelöschten Konten, danach lässt sich ein anderer Rahmen importieren. Sind Konten bebucht, antwortet der Server mit 409
  und die Karte erklärt das auf Deutsch/Englisch (`describeResetError`). „?"-Thema `accounts-reset`.
- Tests: `src/pages/accounting/Accounting.test.tsx`, `Journal.test.tsx` (Mock-API).
- **Formularfelder:** `.field` richtet seinen Inhalt oben aus (`align-content: start`); sonst streckt das Raster die Zeile eines Feldes auf die Höhe des Nachbarn mit Hinweistext und das Eingabefeld wird zu hoch.
- **Layout:** Kontonummer, Kontenrahmen und Status brechen ab 840 px nicht um (`.accounts-table` in `styles.css`), zwischen 840 und 1199 px sind die Zellabstände kleiner, die Aktionen stehen erst ab 1200 px nebeneinander; so läuft die Tabelle in keiner Breite horizontal über (im Browser geprüft: hell/dunkel, 320–1440 px, de/en). Unter 840 px wird jede Zeile zur Karte.
- E2E: `frontend/e2e/accounting.e2e.ts` (Owner sieht Werkzeuge und keinen Überlauf bei 320–1440 px, SKR 04 importieren → zurücksetzen → SKR 03 importieren, Reader nur lesend, Namensfeld nicht überhoch, „?"-Link öffnet den Handbuchabschnitt, statisches Handbuch ohne Überlauf); die Seite ist Teil der Screenshot-Matrix.

## Handbuch und Hilfe-Links

Das Handbuch wird **wie bei PDFCraft** gebaut: Markdown mit Front Matter in `frontend/manual/{de,en}/<kapitel>.md`,
`frontend/scripts/build-manual.mjs` (`marked`) erzeugt daraus statische Seiten unter **`/handbuch/<kapitel>/`** (Deutsch) und
**`/en/manual/<kapitel>/`** (Englisch) sowie `manual/topics.generated.json` (Thema → URL je Sprache). Der Build läuft vor
`npm run dev`, `npm run build` und `npm test` (`predev`/`prebuild`/`pretest`, auch einzeln mit `npm run manual`); die erzeugten Dateien
sind git-ignoriert. `vite.config.ts` nimmt die Seiten als Rollup-Eingänge auf, `nginx.conf` liefert sie ohne SPA-Fallback aus. Der Eintrag
*Handbuch* unter *Mehr* ist ein normaler Link auf die statische Seite (`staticHref` in `src/nav.ts`).

- **Front Matter:** `title`, `description` (höchstens 170 Zeichen), `slug` (= Dateiname), `counterpart` (gleicher Slug in der anderen
  Sprache), `order`, `updated`, optional `legal` (Rechtshinweis) und `review` (Hinweis „noch nicht von der Steuerberatung geprüft“,
  [#45](https://github.com/maltinapro/fedi-finance/issues/45)). Jede Sprache braucht ein `index.md` mit `order: 1`.
- **Abschnitte:** `##`/`###` tragen einen Anker `{#id}` (englisch, kebab-case, in beiden Sprachen gleich, eindeutig im ganzen Handbuch).
  Aufbau: Zitatblock *In einfachen Worten* (einfache Sprache), *Im Detail*, *Rechtsgrundlage* mit zitierten Paragraphen; jedes
  Formularfeld hat einen eigenen Abschnitt. Links: `topic:<id>`, `chapter:<slug>`, `#<id>` oder erlaubte externe Hosts; Bilder und
  rohes HTML sind nicht erlaubt (Ausnahme `<cite>` im Zitatblock). Jede Verletzung lässt den Build fehlschlagen.
- **„?"-Link:** `HelpLink` (`src/ui/HelpLink.tsx`) steht neben dem Feldnamen (`help`-Prop von `TextField`, `SelectField`,
  `CheckboxField`) und öffnet den Abschnitt in einem neuen Tab, damit ein halb ausgefülltes Formular nicht verloren geht.
  Die Themen stehen als flache kebab-case-Liste in `src/lib/help.ts` (`HELP_TOPICS`); `src/lib/manual.ts` löst sie über
  `topics.generated.json` zur URL auf. Der Build bricht ab, wenn ein Thema keinen Abschnitt hat.
- **Pflege:** Mit jeder neuen oder geänderten Funktion wird das Handbuch in beiden Sprachen mitgeführt (AGENTS.md).
  `src/lib/manual.test.ts` prüft zusätzlich, dass beide Sprachen dieselben Kapitel haben, jeder Abschnitt seinen Einstieg in einfacher
  Sprache hat und die Kapitel Paragraphen zitieren.
- **Anmeldung:** Der Anker bleibt beim Login-Redirect erhalten (`RequireAuth` reicht den Hash als Rückkehrziel weiter).
- Kapitel: `accounts` (Konten und Kontenplan, E06-01).

## Stammdaten (E04-12, E04-13)

**`/partners`** zeigt die Tabs *Kunden*, *Lieferanten*, *Föderiert*, *Verknüpfungen* (nur mit `federation.manage`) und *Artikel* (`src/ui/Tabs.tsx`, WAI-ARIA-Tabs; der Tab steht im
Query-Parameter `?tab=customers|suppliers|federated|links|articles`). Jeder Tab ist eine `MasterdataTab`-Liste:

- Suche, Seitenwahl und „Archivierte anzeigen" laufen serverseitig (`search`, `page`, `per_page` = 25, `kind`,
  `include_archived`); die Suche wird 300 ms entprellt.
- Aktionen je Zeile: *Bearbeiten* bzw. *Ansehen*, *Verlauf* (`GET …/{id}/history`: Versionen mit `valid_from`/`valid_to`
  und `changed_by`, neueste zuerst) und *Archivieren*/*Wiederherstellen* (`PUT` mit den vollständigen Daten und
  `archived` true/false). Formular und Verlauf ersetzen die Liste in der Seite (kein Dialog).
- Schreiben (Anlegen, Bearbeiten, Archivieren) nur mit `masterdata.write`; ohne dieses Recht sind die Formulare
  schreibgeschützt (`<fieldset disabled>` plus Hinweis).
- Feldfehler des Servers (`422`, `errors[].field`, z. B. `contacts[0].email`) erscheinen am Feld und in der
  Fehlerzusammenfassung; die Eingabefelder tragen den API-Feldpfad als `name`. Pfade werden in `formSupport.ts` in
  Beschriftungen übersetzt („Ansprechpartner 1: E-Mail").
- Beträge (Nettopreis, Steuersatz) bleiben Dezimal-Strings; Nachkommastellen aus der API gehen beim Bearbeiten nicht
  verloren (`MoneyField` mit `fractionDigits`).
- **CSV-Import/-Export (E04-08)**, nur in den Tabs Kunden/Lieferanten (Dateiformat:
  [backend.md](backend.md#csv-format-für-den-partner-import); für Artikel gibt es keinen CSV-Import): *CSV importieren*
  (mit `masterdata.write`) ersetzt
  die Liste durch eine Karte mit Dateiwahl; `POST /api/v1/partners/import` läuft zuerst mit `dry_run=true`. Die Vorschau
  zeigt Zähler, ignorierte Spalten und je Zeile Status (angelegt/Duplikat/Fehler), Feldfehler und Duplikatsgrund
  (inkl. Verweis auf die erste Zeile); *Import durchführen* wiederholt den Aufruf mit `dry_run=false` und ist
  deaktiviert, wenn nichts angelegt würde. Die Vorschau verfällt bei neuer Dateiwahl. *CSV exportieren* lädt
  `GET /api/v1/partners/export` mit dem Bearer-Token über den API-Client (`parseAs: 'blob'`) und speichert die Datei
  per Object-URL (`saveBlob`); für alle mit `masterdata.read`.
- **USt-IdNr. prüfen (E04-07)** im Partnerformular (Karte „USt-IdNr. prüfen"): Mit `masterdata.write` sendet *Prüfen*
  `POST /api/v1/vat-checks` mit der getippten Nummer und, bei gespeichertem Partner, dessen `partner_id`. Das Ergebnis
  (gültig/ungültig/nicht bestätigt) zeigt Format, Prüfziffer und VIES-Status; bei gespeichertem Partner listet die Karte
  die früheren Prüfungen (`GET /api/v1/vat-checks?partner_id=`, auch für reine Leser). Eine ungültige Prüfung erzeugt
  serverseitig eine Benachrichtigung (die Abfrage der Glocke wird neu geladen).
- **Partner per Domain hinzufügen (E04-04):** Der Tab *Föderiert* listet die Partner mit `source=federated` (Spalte *Quelle* gibt es in allen Partnerlisten); *Partner per Domain hinzufügen* öffnet `FederatedPartnerForm` (Domain, Kunde/Lieferant) und sendet `POST /api/v1/partners/federated`. Danach steht dort der Zustand der Verknüpfung (angefragt/verknüpft …). Ohne `federation.manage` erklärt die Karte, was fehlt; Serverfehler (eigene Domain, nicht erreichbar, doppelt) erscheinen am Feld bzw. als Meldung. Im Partnerformular weist ein Hinweis darauf hin, dass Name und freigegebene Daten vom Partner kommen.
- **Verknüpfungen (E05-14):** Der Tab *Verknüpfungen* (`src/pages/links/`, nur mit `federation.manage`, also Rolle `owner`; ohne die Berechtigung fehlt der Tab und `?tab=links` fällt auf *Kunden* zurück) lädt `GET /api/v1/federation/links` einmal (`useLinks`, `src/api/federation.ts`) und filtert clientseitig nach Zustand (Filter-Chips mit Zähler). Die Tabelle zeigt Domain, Zustand, den zugehörigen Partner (Partner mit `federation_domain`, Link in dessen Detailansicht) und den Zeitpunkt der letzten Änderung; ein Banner und die Tab-Beschriftung („Verknüpfungen (2 offen)“) weisen auf offene Anfragen (`received`) hin. Aktionen je Zustand: `received` annehmen/ablehnen, `requested` zurückziehen (`…/remove`), `linked` beenden (`…/remove`, mit Bestätigungsdialog, der Partner bleibt in den Stammdaten). Darunter stellt ein Formular eine Anfrage an eine Domain, ohne einen Partner anzulegen (`POST /api/v1/federation/links`). *Details* öffnet `?tab=links&link=<domain>` (`LinkDetail`): Zustand, Actor-URL, Zeiten und bei `linked` die vom Partner freigegebenen Stammdaten (`GET …/{domain}/company`) mit *Jetzt abgleichen* (`POST …/{domain}/sync`). Fehler: 502 → „Zustellung fehlgeschlagen … nichts geändert“ (`error.partnerUnreachable`), 429 → `error.rateLimited`, Blocklist/Zustand (403/409) mit der Meldung des Servers; 404 bei der Liste bedeutet, dass die Föderation nicht aktiviert ist. Die Benachrichtigungen `federation.link_*` (Entität `federation_link`, ID = Domain) öffnen im Glockenmenü `?tab=links&link=<domain>`. Tests: `src/pages/links/Links.test.tsx` (Mock-API), `e2e/masterdata.e2e.ts`; der Screenshot-Satz enthält `links`.
- **Einzelner Partner:** `/partners?partner=<id>` öffnet den Partner (`GET /api/v1/partners/{id}`) statt der Tabs, z. B.
  aus einer Benachrichtigung; Speichern/Abbrechen kehrt zu den Tabs zurück.

**`/more/company`** („Mehr → Unternehmen & Erscheinungsbild") bearbeitet `GET/PUT /api/v1/company`: Stammdaten,
Anschrift, Kontakt, Steuer und Register, Geschäftsführung, Bankverbindungen, Geschäftsjahr/Währung und das
Erscheinungsbild der Belege, dazu der Änderungsverlauf. Solange das Unternehmen nicht eingerichtet ist (API: `404`),
zeigt die Seite ein leeres Formular mit Vorgaben (Land `DE`, Währung `EUR`). Lesen mit `masterdata.read`, Speichern nur
mit `settings.manage`. Weitere Bereiche:

- **Steuerprofil (E04-02):** Besteuerung (Regelbesteuerung/Kleinunternehmer), Kontenrahmen (SKR03/SKR04), Voranmeldungszeitraum
  (nur bei Regelbesteuerung; bei Kleinunternehmern wird `vat_period` als `null` gesendet) und „Einrichtung abgeschlossen".
  Darunter stehen die vom Server abgeleiteten `features` (Buchführungsart, USt-Ausweis, Kleinunternehmerhinweis,
  Registerangaben) schreibgeschützt. Solange das Unternehmen fehlt oder `onboarding_completed` falsch ist, zeigt die
  Seite eine Karte „Einrichtung" mit einem Link zum Einrichtungsassistenten (nur mit `settings.manage`).
- **Sichtbarkeit für Partner (E04-06):** je Feld von `FieldVisibility` (Anschrift, E-Mail, Telefon, Website, USt-IdNr.,
  Steuernummer, Register, Geschäftsführung, Bankverbindungen) eine Auswahl privat/Partner/öffentlich. Der Entwurf
  (`companyDraft.ts`) übernimmt `tax` und `visibility` verlustfrei, sodass Speichern sie nicht zurücksetzt.
- **PDFCraft-Backup importieren (E04-11, nur mit `masterdata.write`):** Dateiwahl (`.json`), das JSON wird im Browser
  gelesen und als `backup` an `POST /api/v1/import/pdfcraft` gesendet – zuerst mit `dry_run=true`. Der Bericht zeigt das
  Ergebnis für das Unternehmen, je Partner/Artikel Zähler sowie Duplikate und Fehler (angelegte Zeilen werden nur
  gezählt) und die nicht importierten Teile (Belege, Archiv, Bilder). Mit dem Kontrollkästchen „Unternehmen
  überschreiben" (`overwrite_company`) und *Import durchführen* wird mit `dry_run=false` wiederholt; danach werden
  Unternehmen, Mandant, Partner und Artikel neu geladen.
- **Logo & Unterschrift (E04-13, `CompanyImagesCard`):** je Bild eine Vorschau, Dateiwahl (`image/png,image/jpeg`) und
  *Entfernen*; nur mit `settings.manage` und erst, wenn das Unternehmen gespeichert ist. Der Browser prüft Typ und Größe
  (≤ 1 MiB) vor dem Hochladen; `PUT /api/v1/company/logo|signature` sendet die Datei roh mit ihrem `Content-Type`,
  `DELETE` entfernt sie. Beide antworten mit der neuen Unternehmensversion, die direkt in den Cache geht; ungespeicherte
  Eingaben im Formular bleiben dabei erhalten. Fehler: `503` → Hinweis „Dateiablage nicht konfiguriert", `413` zu groß,
  `422` kein PNG/JPEG, `404` Unternehmen fehlt. `PUT /api/v1/company` ignoriert `appearance.logo`/`signature`
  (serverseitig verwaltet), der Entwurf sendet sie deshalb nicht.

**Bilder mit Token:** Ein `<img>` kann kein Bearer-Token senden. Logo und Unterschrift werden deshalb mit dem API-Client
als Blob geladen (`parseAs: 'blob'`) und über eine Object-URL angezeigt (`src/ui/BlobImage.tsx`, gibt die URL bei Wechsel und
Unmount wieder frei). Das Logo kommt von `GET /api/v1/tenant/logo?v=<sha256>`, die Unterschrift von
`GET /api/v1/company/signature`.

**Mandantenname und -logo:** Die Shell liest `GET /api/v1/tenant` und zeigt `display_name` im Überlaufmenü (Beschriftung
„Mandant"); ohne Namen (Unternehmen noch nicht eingerichtet) steht dort der Produktname *FediFinance*. Ist `logo_url`
gesetzt, ersetzt das Mandantenlogo (höchstens 40 px hoch, 160 px bzw. unter 600 px 112 px breit) Produktlogo und
Schriftzug in der oberen Leiste; der Link heißt dann wie der Mandant. Ohne Logo oder wenn es nicht lädt bzw. nicht
dargestellt werden kann, bleibt das FediFinance-Logo. Nach dem Speichern des Unternehmens oder eines Bildes wird die
Abfrage neu geladen.

**Benachrichtigungen (E04-14):** Die Glocke in der oberen Leiste (`NotificationBell`, vor dem Überlaufmenü) zeigt die
Zahl ungelesener Einträge aus `GET /api/v1/notifications` (Abfrage alle 60 s und beim Fokus des Fensters). Das Panel
(Escape oder Klick außerhalb schließt es) listet die neuesten 20 Einträge; der Text kommt je `kind` aus dem
i18n-Katalog (`notification.kind.<kind>`), unbekannte Arten fallen auf den englischen `title` zurück; der Text bekommt die `entity_id` als `{domain}` (Partner-Handshake, `federation.link_*`, E05-06). Ein Klick markiert
den Eintrag als gelesen (`POST /api/v1/notifications/{id}/read`) und führt bei `entity_type` `partner` zu
`/partners?partner=<id>`; *Alle als gelesen markieren* ruft `POST /api/v1/notifications/read-all` auf.

## Einrichtungsassistent (E04-02)

**`/setup`** (`src/pages/Setup.tsx`, Teile in `src/pages/setup/`) führt durch die Einrichtung des Unternehmens. Nur mit
`settings.manage`; ohne dieses Recht erklärt eine Karte, dass die Inhaberin oder der Inhaber einrichtet (kein Formular,
kein API-Aufruf). Schritte:

1. **Firma & Rechtsform:** Name, Rechtsform, Anschrift, Kontakt; Registergericht/-nummer und Geschäftsführung nur bei
   Rechtsformen mit Handelsregister (OHG, KG, UG, GmbH – wie `features.register_details` im Backend).
2. **Steuerprofil:** Besteuerung, Kontenrahmen (Pflicht), Voranmeldungszeitraum (Pflicht, nur bei Regelbesteuerung),
   USt-IdNr. und Steuernummer. Darunter die `features` aus der letzten Server-Antwort; *Speichern und Vorschau
   aktualisieren* speichert, ohne weiterzugehen.
3. **Bankverbindung** (optional): *Überspringen* geht ohne Speichern weiter.
4. **PDFCraft-Import** (optional): `PdfcraftImportCard`, nur mit `masterdata.write`.
5. **Zusammenfassung:** Angaben je Abschnitt mit *Bearbeiten* (springt zum Schritt) und *Einrichtung abschließen*: speichert
   mit `tax.onboarding_completed = true` und führt zu `/more/company` (ohne `masterdata.read` zur Startseite); dort meldet
   eine Snackbar „Einrichtung abgeschlossen." (Navigationszustand `notice: 'setupCompleted'`). Optional lässt sich hier
   das Logo hochladen (`CompanyImagesCard` nur mit dem Logo); der Schritt bleibt dabei offen.

**Speichern:** Jeder Schritt bearbeitet einen Entwurf des ganzen Unternehmens (`companyDraft.ts`) und sendet mit *Weiter*
den vollständigen Stand per `PUT /api/v1/company` (versionierte Stammdaten), sodass Felder anderer Schritte
(Sichtbarkeit, Erscheinungsbild, Bankverbindungen, Steuerprofil …) erhalten bleiben. Ein unveränderter Schritt wird nicht
erneut gespeichert (keine leeren Versionen). Pflichtfelder prüft der Schritt vorab; `422`-Feldfehler erscheinen am Feld
und in der Fehlerzusammenfassung, der Schritt bleibt offen. *Zurück* verwirft ungespeicherte Eingaben des Schritts.

**Fortschritt:** Stepper nach MD3 (Nummer, Haken für erledigte Schritte, `aria-current="step"`, „Schritt n von 5"); unter
600 px nur die Markierungen. Bereits erreichte Schritte lassen sich anklicken; spätere Pflichtschritte öffnen sich erst,
wenn die vorherigen gespeichert sind. Beim erneuten Öffnen beginnt der Assistent beim ersten unvollständigen
Pflichtschritt (kein Unternehmen → 1, Steuerprofil unvollständig → 2, sonst Zusammenfassung).

**Weiterleitung:** Hat ein Nutzer mit `settings.manage` noch kein Unternehmen oder ist `onboarding_completed` nicht
`true`, leitet die Startseite einmal pro App-Start (also nach dem Login) auf `/setup` weiter; danach zeigt sie eine Karte
„Unternehmen einrichten". *Später einrichten* im Assistenten führt zur Startseite und setzt
`sessionStorage['fedifinance.setup.deferred']`, sodass für den Rest der Browser-Sitzung keine Weiterleitung mehr erfolgt.
E2E-Tests, die die Startseite erwarten, setzen dieses Flag mit `deferSetup(page)` aus `e2e/login.ts`.

## Entwicklung

```sh
make dev                  # Rauthy, Postgres, S3, … (deploy/dev)
make run                  # API auf localhost:8080
cd frontend && npm run dev   # http://localhost:5173, /api wird an localhost:8080 weitergeleitet
```

Für Tests mit einer zweiten Firma (Verknüpfungen) startet `npm run dev:partner` einen zweiten Dev-Server auf http://localhost:5174, der `/api` an die zweite API (`make run-partner`, `localhost:8090`) leitet; Einrichtung in [federation.md](federation.md#zweite-lokale-instanz-zum-ausprobieren-im-ui).

Anmeldung mit den Benutzern aus `deploy/dev/rauthy/users.json` (E-Mail `<name>@dev.localhost`). Komponentenkatalog: `/dev/catalog` (nur im
Dev-Server). Tests: `npm test` (Vitest, `jsdom` pro Datei über `// @vitest-environment jsdom`), Lint: `npm run lint`
(oxlint + Prettier).

## E2E-Tests und Screenshots (E03-08)

Playwright (Chromium) testet gegen die echte Dev-Umgebung. Voraussetzung: `make dev` und `make run` im Repository-Root
laufen (Rauthy :8081, API :8080); der Vite-Dev-Server wird bei Bedarf von Playwright gestartet. Dann in `frontend/`:

- `npx playwright install chromium` (einmalig), `npm run e2e` – Login-Smoke-Test (`e2e/smoke.e2e.ts`) und Layout-Test
  (`e2e/layout.e2e.ts`: kein Überlauf und keine umbrechende Kopfzeile bei 320–1440 px) und die Stammdaten-Seiten (`e2e/masterdata.e2e.ts`). Das Setup meldet `owner` einmal
  an (`e2e/global-setup.ts`, Zustand in `.auth/`) und prüft vorab, ob Rauthy und API erreichbar sind.
- `npm run screenshots` – Matrix 320/390/768/1440 px × DE/EN × Hell/Dunkel × alle Seiten nach
  `screenshots/<sprache>-<theme>-<breite>/<seite>.png` (nicht eingecheckt). Bei UI-Änderungen ansehen.
- `npm run typecheck:e2e` prüft die Testdateien (`e2e/tsconfig.json`).

Dateinamen: `*.e2e.ts` (Tests), `*.shot.ts` (Screenshots); Vitest ignoriert `e2e/`. In der CI startet der Job
`frontend-e2e` dieselbe Umgebung (`make dev`, `make migrate`, `make run`) und lädt bei Fehlern den Playwright-Report hoch.
Lokal mit gesetzter Umgebungsvariable `CI` (z. B. in Sandboxes) startet Playwright den Dev-Server selbst neu und nutzt
andere Reporter; dann `CI= npm run e2e` verwenden.

## Design-Abgleich (E03-10)

`npm run design:drift` vergleicht `src/design/` mit dem in `src/design/UPSTREAM.md` gepinnten PDFCraft-Commit: lokale
Änderungen (die zuerst nach PDFCraft gehören) führen zum Fehler. Mit `--ref main` werden zusätzlich Upstream-Änderungen
seit dem gepinnten Commit gelistet. Die dokumentierten Abweichungen (Verzeichnis `ui/` statt `components/`, Importpfade,
Theme-Schlüssel) rechnet das Skript heraus. Der CI-Job `design-drift` ist nicht blockierend (`continue-on-error`); ohne
`GITHUB_TOKEN` kann die GitHub-API-Ratenbegrenzung die Dateiliste verhindern, dann wird nur gegen die lokalen Dateien
verglichen.

## Container-Image (E03-09)

`frontend/Dockerfile` baut das Bundle (Node) und liefert es mit `nginxinc/nginx-unprivileged` aus (Nutzer `nginx`, Port
8080, SPA-Fallback auf `index.html`, `/healthz`, gehashte Assets ein Jahr gecacht, `index.html` und `config.json` nie).
`security-headers.conf` setzt CSP (`default-src 'self'`; `connect-src` erlaubt HTTPS, weil der Issuer
Konfiguration ist – im Betrieb auf dessen Ursprung einschränken), `frame-ancestors 'none'`, `nosniff`,
`Referrer-Policy`. In der CI baut der Job `frontend-image` das Image und legt eine SBOM ab. Die Einbindung in das
Helm-Chart folgt mit E12.

## Offen

- Umstieg auf das Paket `@maltinapro/pdfcraft-design` statt der Kopie (E03-10), siehe unten.

### Umstieg auf `@maltinapro/pdfcraft-design`

Die Pakete sind öffentlich sichtbar, aber die npm-Registry von GitHub (`npm.pkg.github.com`) verlangt auch für
öffentliche Pakete zum Installieren einen Token (ohne Token: HTTP 401, `authentication token not provided`). Der Token
braucht für öffentliche Pakete keine Freigabe pro Repository. Voraussetzungen (einmalig, außerhalb des Codes):

1. Personal Access Token (classic) mit nur `read:packages`, möglichst für ein Dienstkonto (fine-grained Tokens
   unterstützen GitHub Packages nicht).
2. CI: Da die Pakete öffentlich sind, genügt der eingebaute `GITHUB_TOKEN` mit `permissions: packages: read`; eine
   Freigabe unter *Package settings → Manage Actions access* ist nur bei privaten Paketen nötig.
3. Renovate: Token als Secret mit `hostRules` (`matchHost: npm.pkg.github.com`, `hostType: npm`) hinterlegen, nie im
   Repository.

Danach der Umstieg als eigener PR: `frontend/.npmrc` (`@maltinapro:registry=https://npm.pkg.github.com`, Token aus
`NODE_AUTH_TOKEN`), `registry-url` in `actions/setup-node`, Token als Build-Secret (nicht als Argument) im
`frontend-image`-Job; Paket statt `src/design/` einbinden, Kopie, Drift-Skript samt Test und Job `design-drift`
entfernen, `UPSTREAM.md`, `design.md`, `pdfcraft.md` und `AGENTS.md` anpassen, `make check` und `npm run e2e`.
Nachteil: Ohne Token können Forks und externe Mitwirkende das Frontend nicht bauen; die Kopie mit Drift-Check bleibt
eine gleichwertige Alternative.
