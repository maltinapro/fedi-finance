# Backend

Rust-Backend (Cargo workspace in `backend/`), Grundgerüst aus Epic [E01](epics/E01-backend-grundgeruest.md).
Stack: Axum + Tokio (HTTP), SQLx (PostgreSQL, Migrationen), utoipa (OpenAPI), tracing (Logging).
Die Wahl ist in [decisions.md](decisions.md) bestätigt.

## Crates und Schichten

| Crate | Aufgabe | Abhängigkeiten |
| --- | --- | --- |
| `fedifinance-domain` | Fachlogik ohne Framework-, DB- und HTTP-Abhängigkeit (aktuell: Hash-Kette des Audit-Logs, Rollen und Berechtigungen, Prüfregeln der Stammdaten wie IBAN, BIC, USt-IdNr. und Dezimalbeträge, Kontoarten und die mitgelieferten Standardkontenrahmen SKR03/SKR04) | nur Hilfsbibliotheken (serde, sha2, time, uuid) |
| `fedifinance-common` | Typisierte Konfiguration (12-Factor) | federation (`Domain`) |
| `fedifinance-federation` | Dokumente der Föderation ohne Webframework: Domain, WebFinger, NodeInfo, Actor `ff:Company` samt Prüfung ([federation.md](federation.md#discovery-e05-03)), Signaturen nach RFC 9421 ([federation.md](federation.md#signaturen-inbox--outbox-e05-05), Sicherheitsregeln: öffentliche Adressen, Blocklist-Kandidaten, Rate-Limiter, [federation.md](federation.md#sicherheit-e05-10)) | serde, thiserror, ring |
| `fedifinance-infra` | PostgreSQL-Zugriff, Migrationen, Audit-Log-Speicherung, Job-Queue, versionierte Stammdaten, Kontenrahmen, Test-Support (Testcontainers) | domain, common, SQLx |
| `fedifinance-api` | HTTP-Schicht (Axum), Fehlerformat, Pagination, OpenAPI, Authentifizierung (JWT/JWKS), Discovery-, Inbox- und Outbox-Endpunkte sowie Zustell-Client der Föderation, Telemetrie, Binary `fedifinance-api` | common, domain, federation, infra |

Abhängigkeitsrichtung: `api → infra → domain`, `api`/`infra` → `common`, `api`/`common` → `federation`. Die Domain kennt weder Axum noch SQLx; neue
Fachlogik kommt in `domain`, Persistenz in `infra`, Endpunkte in `api`. Weitere Crates (Archiv, …) folgen mit
ihren Epics.

## Binary und Befehle

```
fedifinance-api [serve|migrate|openapi|version]
```

| Befehl | Wirkung |
| --- | --- |
| `serve` (Standard) | HTTP-Server starten; Graceful Shutdown bei `SIGINT`/`SIGTERM`; optional Job-Worker |
| `migrate` | Ausstehende Migrationen anwenden und beenden (idempotent; als Kubernetes-Job oder Init-Schritt) |
| `openapi` | OpenAPI-Spezifikation als JSON ausgeben |
| `version` | Name und Version ausgeben |

`serve` führt Migrationen nur mit `FEDIFINANCE_DATABASE_MIGRATE_ON_START=true` aus (für lokale Entwicklung); im Betrieb
läuft `migrate` als eigener Schritt. Solange Migrationen ausstehen, meldet `/ready` den Status 503. Ungültige Konfiguration
beendet den Prozess mit Exit-Code 2 und listet alle Fehler auf einmal.

Lokal: `make dev` (Postgres), dann `make migrate` und `make run` (<http://localhost:8080>); `make openapi` erzeugt die
Spezifikation und die Frontend-Typen neu.

## Konfiguration

Nur Umgebungsvariablen mit Präfix `FEDIFINANCE_`. Für Secrets gibt es zusätzlich `<NAME>_FILE` (Pfad zu einer Datei, z. B.
ein Kubernetes-Secret-Volume); die Variable selbst und `_FILE` zugleich zu setzen ist ein Fehler. Secrets erscheinen nie
in Logs (`Debug` ist maskiert).

| Variable | Standard | Bedeutung |
| --- | --- | --- |
| `FEDIFINANCE_DATABASE_URL` (`_FILE`) | – (Pflicht) | PostgreSQL-URL (`postgres://…`), enthält Zugangsdaten |
| `FEDIFINANCE_DATABASE_MAX_CONNECTIONS` | `10` | Größe des Verbindungspools |
| `FEDIFINANCE_DATABASE_MIGRATE_ON_START` | `false` | Migrationen beim Start von `serve` ausführen |
| `FEDIFINANCE_BIND_ADDR` | `0.0.0.0:8080` | Lauschadresse |
| `FEDIFINANCE_MAX_BODY_BYTES` | `1048576` | Maximale Request-Größe (1 MiB) |
| `FEDIFINANCE_REQUEST_TIMEOUT_SECS` | `30` | Zeitlimit je Request |
| `FEDIFINANCE_CORS_ALLOWED_ORIGINS` | leer | Kommagetrennte erlaubte Origins; leer = keine Cross-Origin-Zugriffe |
| `FEDIFINANCE_JOBS_WORKER_ENABLED` | `true` | Job-Worker im Prozess starten |
| `FEDIFINANCE_JOBS_POLL_INTERVAL_SECS` | `5` | Abfrageintervall des Workers |
| `FEDIFINANCE_AUTH_ISSUER` | – (Pflicht für `serve`) | Issuer des Identity-Providers des Mandanten (Rauthy: `https://<mandant-domain>/auth/v1`); nur `https` (`http` nur für localhost); ein abschließendes `/` wird beim Vergleich ignoriert |
| `FEDIFINANCE_AUTH_AUDIENCE` | `fedifinance-api` | Erwartete Audience der Access-Tokens |
| `FEDIFINANCE_AUTH_JWKS_URL` | OIDC-Discovery (`jwks_uri`) | Abrufadresse der Signaturschlüssel; nur setzen, wenn die Discovery nicht genutzt werden soll |
| `FEDIFINANCE_AUTH_JWKS_CACHE_SECS` | `3600` | Gültigkeit des Schlüssel-Caches |
| `FEDIFINANCE_AUTH_JWKS_MIN_REFRESH_SECS` | `30` | Mindestabstand zwischen zwei Schlüsselabrufen (Schutz vor gefälschten `kid`) |
| `FEDIFINANCE_AUTH_LEEWAY_SECS` | `30` | Toleranz für Zeitabweichungen bei `exp`/`nbf` (höchstens 300) |
| `FEDIFINANCE_AUTH_SERVICE_URL` | `<issuer>` | Adresse des IdP für Server-zu-Server-Aufrufe (Discovery, Token-Endpunkt, Admin-API), z. B. clusterinterne URL; Adressen unterhalb des Issuers aus der Discovery werden darauf umgesetzt |
| `FEDIFINANCE_AUTH_ADMIN_URL` | `<service url>` | Basis der Rauthy-Admin-API (`…/auth/v1`) |
| `FEDIFINANCE_AUTH_ADMIN_API_KEY` (`…_FILE`) | – | API-Key `<name>$<geheimnis>` (Rauthy, Minimalrechte: Users lesen/anlegen/ändern, Roles lesen) für die Benutzerverwaltung; ohne Angabe antworten `/api/v1/users` mit 503 |
| `FEDIFINANCE_AUTH_CLIENT_ROLES` | `fedifinance-ai=ai-service` | Rollen von Dienst-Clients: Tokens ohne `sub` (Client Credentials) erhalten die Rollen ihres Clients (`azp`); Format `client=rolle[+rolle],…`, leer = keine |
| `FEDIFINANCE_AI_GATEWAY_URL` | – | Basis-URL des AI-Gateways (E14); braucht `FEDIFINANCE_AUTH_ISSUER` |
| `FEDIFINANCE_AI_GATEWAY_CLIENT_ID` / `…_SECRET` (`…_SECRET_FILE`) | – | Client `fedifinance-backend-ai`; seine Tokens tragen die Audience `fedifinance-ai-gateway` |
| `FEDIFINANCE_VIES_URL` | – (Abfrage aus) | VIES-REST-Endpunkt `…/rest-api/check-vat-number` für die USt-IdNr.-Prüfung (E04-07), z. B. `https://ec.europa.eu/taxation_customs/vies/rest-api/check-vat-number` |
| `FEDIFINANCE_S3_ENDPOINT` | – (keine Dateiablage) | S3-Endpunkt des Buckets `data` (Logo, Unterschrift; [storage.md](storage.md#2-s3-vertrag-der-anwendung)); ohne Angabe antworten die Uploads mit 503 |
| `FEDIFINANCE_S3_REGION` / `FEDIFINANCE_S3_FORCE_PATH_STYLE` | `us-east-1` / `true` | Region der Signatur, Path-Style-Adressierung (Standard; RustFS) |
| `FEDIFINANCE_S3_DATA_BUCKET`, `FEDIFINANCE_S3_DATA_ACCESS_KEY_ID`, `FEDIFINANCE_S3_DATA_SECRET_ACCESS_KEY` (`…_FILE`) | – | Pflicht, wenn der Endpoint gesetzt ist |
| `FEDIFINANCE_FEDERATION_DOMAIN` | – (Föderation aus) | Öffentliche Domain der Instanz, z. B. `f1.com` (optional mit Port); schaltet WebFinger, NodeInfo und `/actor` frei ([federation.md](federation.md#discovery-e05-03)). Ohne Angabe antworten diese Endpunkte mit 404 |
| `FEDIFINANCE_FEDERATION_CACHE_SECS` | `3600` | Wie lange andere Server unsere Discovery-Dokumente zwischenspeichern dürfen (`max-age`) und höchstens, wie lange wir fremde Instanzen cachen; `0` = kein Caching, höchstens `86400`. Nur mit Domain wirksam |
| `FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY` (oder `…_FILE`) | – (Pflicht, sobald die Domain gesetzt ist) | 64 Hexzeichen (32 Byte, `openssl rand -hex 32`): Schlüssel, mit dem der private Signaturschlüssel der Instanz verschlüsselt in der Datenbank liegt ([federation.md](federation.md#schlüsselverwaltung-e05-04)); Geheimnis des Deployments, nicht in der Datenbank ablegen |
| `FEDIFINANCE_FEDERATION_ALLOW_INSECURE_HTTP` | `false` | `http` statt `https` und IP-Adressen als Domain – nur für lokale Tests und die Dev-Umgebung, nie produktiv |
| `FEDIFINANCE_SMTP_HOST` | – (E-Mail-Fallback aus) | SMTP-Server für den E-Mail/Download-Fallback ([federation.md](federation.md#e-mail-download-fallback-e05-11)); ohne Angabe antwortet `POST /api/v1/federation/fallback` mit 503. Die übrigen `FEDIFINANCE_SMTP_*` gelten nur mit Host |
| `FEDIFINANCE_SMTP_PORT` | `587` (`starttls`), `465` (`tls`), `25` (`none`) | SMTP-Port |
| `FEDIFINANCE_SMTP_TLS` | `starttls` | `starttls`, `tls` oder `none` (nur lokal, z. B. Mailpit) |
| `FEDIFINANCE_SMTP_USERNAME` / `FEDIFINANCE_SMTP_PASSWORD` (`…_FILE`) | – | Zugangsdaten; nur beide oder keine |
| `FEDIFINANCE_SMTP_FROM` | – (Pflicht mit Host) | Absenderadresse, z. B. `rechnungen@f1.com` |
| `FEDIFINANCE_PDFCRAFT_URL` / `FEDIFINANCE_PDFCRAFT_TOKEN` (`…_FILE`) | – | Basis-URL und statisches Dienst-Token je Mandant ([pdfcraft.md](pdfcraft.md#4-betrieb)) |
| `FEDIFINANCE_LOG` | `info` | Filter im `tracing`-`EnvFilter`-Format |
| `FEDIFINANCE_LOG_FORMAT` | `json` | `json` (Betrieb) oder `text` (lokal) |

## HTTP-API

- **Betriebsendpunkte** (unversioniert): `GET /health` (Liveness, berührt keine Abhängigkeit) und `GET /ready`
  (Readiness: Datenbank erreichbar und alle Migrationen angewendet, Zeitlimit 2 s, sonst 503).
- **Versionierung:** Fachliche Endpunkte liegen unter `/api/v1`; heute `GET /api/v1/version`,
  `GET /api/v1/openapi.json`, `GET /api/v1/me` (Identität, Rollen und Berechtigungen des Tokens) `/api/v1/users` (Benutzerverwaltung, nur Rolle `owner`, siehe [identity.md](identity.md#8-benutzerverwaltung-e02-08)) sowie die Stammdaten `/api/v1/company`, `/partners`, `/articles` und `GET /api/v1/tenant` (siehe [Stammdaten](#stammdaten-e04)). Inkompatible Änderungen brauchen `/api/v2`.
- **Fehlerformat:** RFC 9457 Problem Details (`application/problem+json`) für alle Fehler, auch 404, 405, 408, 413, 422,
  500 und 503. Felder: `type` (`urn:fedifinance:problem:<slug>`), `title`, `status`, `detail`, optional `errors`
  (je Feld `field` und `message`). Interne Fehler (500) enthalten nie die Ursache; sie steht nur im Log.
- **Authentifizierung/Autorisierung:** Fachliche Endpunkte verlangen ein Access-Token des IdPs (Rauthy) (Header `Authorization`
  mit dem Schema `Bearer` und dem Token); der Extraktor `Authenticated` liefert die `Identity` (Subject, Rollen), Use-Cases prüfen mit
  `identity.require(Permission::…)`; 401 mit `WWW-Authenticate`, 403 nennt die fehlende Berechtigung, 503 wenn der IdP
  nie erreichbar war. Details und Rollenmatrix: [identity.md](identity.md). Betriebsendpunkte und
  `/api/v1/version` bleiben offen.
- **Eingaben:** Die Extraktoren `ApiJson` und `ApiQuery` liefern fehlerhafte Eingaben als Problem Details.
- **Pagination:** Query-Parameter `page` (ab 1) und `per_page` (Standard 25, höchstens 100); ungültige Werte ergeben 422 mit
  allen Feldfehlern. Antworten nutzen den Umschlag `Page<T>` (`items`, `page`, `per_page`, `total`).
- **Middleware:** Request-ID (`x-request-id`, wird übernommen oder erzeugt und im Log/Trace-Span geführt), Tracing,
  Panic-Abfang (500 als Problem), Zeitlimit, Body-Limit, CORS (nur konfigurierte Origins).
- **Logging:** strukturiert über `tracing` (JSON im Betrieb), ein Span je Request mit Methode, Pfad und Request-ID.

## OpenAPI und TypeScript-Client

- Die Spezifikation wird im Code per utoipa beschrieben und von `/api/v1/openapi.json` ausgeliefert.
- `backend/openapi.json` ist die eingecheckte Fassung. Der Test `committed_spec_is_up_to_date` und ein CI-Schritt
  (`fedifinance-api openapi | diff - openapi.json`) schlagen an, wenn sie vom Code abweicht.
- `make openapi` (oder `cd frontend && npm run api:generate`) erzeugt `frontend/src/api/schema.d.ts` mit
  `openapi-typescript`; die CI prüft, dass die Datei zur Spezifikation passt. Das Werkzeug läuft über `npx` mit
  gepinnten Versionen und einem eigenen TypeScript 5, weil `openapi-typescript` die JS-Compiler-API benötigt, die
  TypeScript 7 nicht mehr mitbringt.

## Datenbank und Migrationen

- Migrationen liegen in `backend/crates/infra/migrations/` (`NNNN_name.sql`, SQLx), sind in das Binary eingebettet und
  werden mit `migrate` angewendet. Bereits veröffentlichte Migrationen werden nie geändert, sondern durch neue ergänzt.
- SQL steht als Literal im Code (SQLx 0.9 verlangt statische SQL-Strings); Werte immer als Bind-Parameter.
- Zeiten sind `timestamptz` und im Code `time::OffsetDateTime` (UTC).

## Audit-Log

Grundlage für die Revisionssicherheit ([compliance.md](compliance.md)); Tabelle `audit_log`, Logik in
`fedifinance_domain::audit`, Speicherung in `fedifinance_infra::audit::AuditLog`.

- **Append-only:** Datenbank-Trigger weisen `UPDATE`, `DELETE` und `TRUNCATE` ab.
- **Hash-Kette:** Jeder Eintrag enthält `seq` (lückenlos ab 1), `prev_hash` und `hash` = SHA-256 über alle Inhaltsfelder
  (längenpräfixiert, mit Domain-Tag `fedifinance.audit.v1`, Payload als kanonisches JSON mit sortierten Schlüsseln,
  Zeitstempel auf Mikrosekunden gekürzt). Der erste Eintrag verweist auf den Genesis-Hash (32 Nullbytes).
- **Schreiben:** `AuditLog::append` bzw. `append_in` (innerhalb einer Transaktion der Fachlogik, damit Buchung und
  Audit-Eintrag gemeinsam gelten); ein Advisory-Lock serialisiert die Schreiber und hält die Kette lückenlos.
- **Prüfen:** `AuditLog::verify` liest die Kette und meldet die erste Abweichung (geänderter Inhalt, falsche Verkettung,
  Lücke, vertauschte Reihenfolge, gelöschter Eintrag). Als Beispiel-Job ist `audit.verify_chain` registriert.
- Der Anwendungs-DB-Benutzer sollte später nur `INSERT` und `SELECT` auf `audit_log` erhalten (E12); ein externer
  Zeitstempel (RFC 3161) bleibt offene Frage Nr. 7 in [decisions.md](decisions.md).

## Stammdaten (E04)

Unternehmen, Geschäftspartner und Artikel ([E04](epics/E04-stammdaten-partner.md)) liegen in **einer** Tabelle
`masterdata_versions` (Migration `0003`); `fedifinance_infra::masterdata::MasterData` speichert undurchsichtiges JSON
(`data`) plus Titel, Suchtext und Archiv-Flag, die typisierten DTOs samt Validierung leben in `api`
(`company.rs`, `partners.rs`, `articles.rs`, gemeinsame Helfer in `masterdata.rs`).

- **Versionierung (E04-05):** Jede Änderung legt eine neue Version an (`version` lückenlos je Entität, `valid_from`,
  `valid_to`, `changed_by`); höchstens eine Version je Entität ist aktuell (`valid_to IS NULL`). Datenbank-Trigger
  verbieten `DELETE`, `TRUNCATE` und jede Änderung außer dem Schließen einer Version (`valid_to` setzen). Unveränderte
  Daten erzeugen keine neue Version. Schreibvorgänge je Entität serialisiert ein Advisory-Lock; der Zeitstempel kommt aus
  `clock_timestamp()` nach dem Lock, damit Gültigkeitszeiträume nahtlos aneinander anschließen. Wer nur einen Teil
  ändert (Logo, Unterschrift, `PUT /company` mit übernommenen Bildern, PDFCraft-Import), nutzt `MasterData::update`:
  Die neue Fassung wird unter dem Lock aus der aktuellen Version abgeleitet, parallele Änderungen gehen nicht verloren.
- **Zeitbezug:** Lese-Endpunkte nehmen `?as_of=<RFC 3339>` (URL-kodiert, `+` als `%2B`) und liefern den damals gültigen
  Stand (`valid_from <= as_of < valid_to`); `…/history` liefert alle Versionen, neueste zuerst. Belege nutzen so den
  Stand zum Belegdatum. Gültigkeit beginnt immer mit dem Speichern (keine zukünftig gültigen Versionen);
  gleichzeitige Änderungen überschreiben sich nach dem Prinzip „letzter Schreiber gewinnt“ (kein `expected_version`).
- **Audit-Log:** `company|partner|article` `.created`, `.updated`, `.archived`, `.restored` mit der Versionsnummer als
  einzigem Payload – keine Stammdaten im Log (Datensparsamkeit), die Inhalte stehen in den Versionen.
- **Löschen:** Es gibt kein `DELETE`; Partner und Artikel werden über `archived` ausgeblendet (Liste ohne
  `include_archived=true`), bleiben aber lesbar und referenzierbar. Löschung/Anonymisierung nach DSGVO ist noch nicht umgesetzt (Aufbewahrungsfristen, [compliance.md](compliance.md)).

| Endpunkt | Berechtigung | Inhalt |
| --- | --- | --- |
| `GET`/`PUT /api/v1/company`, `GET …/history` | lesen `masterdata.read`, ändern `settings.manage` (Rolle `owner`) | Name, Rechtsform, Anschrift, Kontakt, USt-IdNr., Steuernummer, Register, Geschäftsführung, Bankkonten (IBAN mit Prüfziffer, BIC), Geschäftsjahr, Währung, Erscheinungsbild (Akzentfarbe, Schrift, Texte, Verweis auf Logo/Unterschrift) |
| `PUT`/`DELETE /api/v1/company/logo`, `…/signature`; `GET …/signature` | ändern `settings.manage`, Unterschrift lesen `masterdata.read` | Logo und Unterschriftsbild hochladen (roher Body, PNG/JPEG, höchstens 1 MiB) oder entfernen; jede Änderung ist eine neue Unternehmensversion |
| `GET /api/v1/tenant`, `GET /api/v1/tenant/logo` | jede angemeldete Rolle | nur `display_name` und `logo_url` für die Shell (E04-13) bzw. das aktuelle Logo |
| `GET`/`POST /api/v1/partners` (Filter `kind`, `source=federated`), `GET`/`PUT …/{id}`, `GET …/{id}/history` | lesen `masterdata.read`, schreiben `masterdata.write` | Kunde/Lieferant, Anschrift, E-Mail, USt-IdNr., Käuferreferenz, E-Rechnungsprofil, Zahlungsziel, Ansprechpartner, Notizen; `source` (`local`/`federated`) und `federation_domain` setzt nur der Server; Liste mit `search`, `kind=customer\|supplier`, `include_archived` |
| `GET`/`POST /api/v1/articles`, `GET`/`PUT …/{id}`, `GET …/{id}/history` | wie Partner | Bezeichnung, Artikelnummer, Einheit, Nettopreis, Steuersatz, Erlöskonto; Beträge als Dezimal-Strings |

Ungültige Eingaben ergeben 422 mit allen Feldfehlern (z. B. `bank_accounts[0].iban`); Texte werden getrimmt, leere
optionale Texte entfallen, IBAN/BIC/Land/Währung werden normalisiert.

**Steuerprofil und Sichtbarkeit (E04-02, E04-06):** Das Unternehmen trägt `tax` (`tax_mode` `regular`/`small_business`,
`chart_of_accounts` `skr03`/`skr04`, `vat_period` nur für Regelbesteuerer, `onboarding_completed`) und `visibility`
(je Feld `private`/`partner`/`public`, Standard überall `private`). `CompanyData::shared_with(Audience)` liefert genau
die freigegebenen Felder (Name und Rechtsform immer) für das öffentliche Profil bzw. verknüpfte Partner; die
Föderation (E05) gibt nur diese Sicht heraus. Die
Antwort enthält zusätzlich `features` (abgeleitet aus Rechtsform und Steuerprofil, nur lesend): `bookkeeping`
(`double_entry` für OHG/KG/UG/GmbH, sonst `cash_basis` mit optionaler doppelter Buchführung), `charges_vat`,
`small_business_note`, `register_details`. Die Regeln sind nach bestem Wissen umgesetzt und von einer Steuerberatung zu
prüfen.

**Import/Export (E04-08, E04-11):**

| Endpunkt | Berechtigung | Inhalt |
| --- | --- | --- |
| `POST /api/v1/partners/federated` `{domain, customer, supplier}` | `masterdata.write` und `federation.manage` | Partner per Domain hinzufügen (E04-04): Discovery, Verknüpfung anfragen, Stammdaten übernehmen, Quelle `federated` (`201`, `409` doppelt, `422` eigene/ungültige Domain, `502` nicht erreichbar, `404` ohne Föderation); siehe [federation.md](federation.md#partner-per-domain-hinzufügen-e04-04) |
| `POST /api/v1/partners/import` `{csv, dry_run}` | `masterdata.write` | CSV-Import von Partnern; Trennzeichen (`;`, `,`, Tab) wird erkannt, deutsche und englische Spaltennamen; Antwort = Bericht je Zeile (`created`/`duplicate`/`error`, Zeile, Feldfehler, Grund des Duplikats). `dry_run` schreibt nichts. Duplikate: gleiche USt-IdNr., gleiche Nummer oder gleicher Name + PLZ + Ort – gegen Bestand und frühere Zeilen derselben Datei. Zeilen mit Fehlern werden übersprungen, die übrigen importiert. Limit 4 MiB, 5000 Zeilen; Format siehe [CSV-Format für den Partner-Import](#csv-format-für-den-partner-import) |
| `GET /api/v1/partners/export` | `masterdata.read` | aktuelle (nicht archivierte) Partner als CSV (UTF-8 mit BOM, `;`), wieder importierbar; Zellen, die mit `=`, `+`, `-`, `@` beginnen, werden gegen Formel-Injektion mit `'` entschärft (beim Import rückgängig gemacht) |
| `POST /api/v1/import/pdfcraft` `{backup, dry_run, overwrite_company}` | `masterdata.write` (Unternehmen zusätzlich `settings.manage`) | PDFCraft-Sicherung (`backupVersion` 1 und 2, [pdfcraft.md](pdfcraft.md#5-datenmodell-abgleich)): Absender → Unternehmen (`vatScheme: "small-business"` → Kleinunternehmer), Kunden → Partner (`country`, fehlt es: `DE`), Artikel → Artikelstamm. Vorschau mit Duplikaterkennung (`dry_run`); ein vorhandenes Unternehmen wird nur mit `overwrite_company` ersetzt (Logo und Unterschrift bleiben, wenn die Sicherung keine mitbringt); Logo und Unterschrift (PNG/JPEG) werden mit dem Unternehmen übernommen, wenn die Dateiablage konfiguriert ist; Belege, Archiv und nicht übernommene Bilder (SVG, PDF, ohne Dateiablage) werden gemeldet (`not_imported`). Limit 32 MiB. Getestet gegen eine echte Sicherung von PDFCraft 0.34.0 (`api/tests/fixtures/pdfcraft-backup-v2.json`) |

Die größeren Body-Limits gelten nur für diese Routen (`DefaultBodyLimit` je Route), die globale Grenze bleibt klein.
Das Audit-Log erhält `import.partners_csv`/`import.pdfcraft` nur mit Zählern.

### CSV-Format für den Partner-Import

Gilt für `POST /api/v1/partners/import` und die Schaltfläche *CSV importieren* in den Tabs Kunden/Lieferanten
([frontend.md](frontend.md#stammdaten-e04-12-e04-13)). Einen CSV-Import für **Artikel** gibt es nicht; Artikel kommen bisher nur über
das Formular oder die PDFCraft-Sicherung (`POST /api/v1/import/pdfcraft`) ins System, weitere Quellen folgen mit
[E20](epics/E20-steuerberatung-umstieg.md).

- **Kodierung:** UTF-8, ein Byte Order Mark am Anfang wird ignoriert. In Excel „CSV UTF-8 (durch Trennzeichen
  getrennt)“ wählen; das ältere „CSV (Trennzeichen-getrennt)“ speichert Windows-1252, dann kommen Umlaute falsch an.
- **Trennzeichen:** `;`, `,` oder Tab, erkannt an der Kopfzeile (das häufigste außerhalb von Anführungszeichen; bei
  Gleichstand `;`).
- **Anführungszeichen** nach RFC 4180: Felder mit Trennzeichen, `"` oder Zeilenumbruch stehen in `"…"`, ein `"` im
  Feld wird verdoppelt (`""`). Zeilenenden `\n` oder `\r\n`; ganz leere Zeilen werden übersprungen.
- **Kopfzeile** ist Pflicht und benennt die Spalten. Reihenfolge beliebig; Groß-/Kleinschreibung, Leerzeichen,
  Bindestriche und Punkte zählen nicht (`USt-IdNr.` = `ustidnr`). Unbekannte Spalten werden ignoriert und im Bericht
  unter `ignored_columns` genannt; kommt eine Spalte doppelt vor, zählt die erste.
- **Grenzen:** höchstens 5000 Datenzeilen und 4 MiB.
- Werte werden getrimmt, leere Zellen gelten als „nicht angegeben“. Ein führendes `'` vor `=`, `+`, `-`, `@` (aus dem
  eigenen Export) wird entfernt.

| Feld | Erkannte Spaltennamen | Regeln |
| --- | --- | --- |
| `name` | `name`, `Firma`, `Firmenname`, `Company`, `Bezeichnung` | **Pflicht**, höchstens 200 Zeichen |
| `number` | `number`, `Nummer`, `Nr`, `Kundennummer`, `Lieferantennummer`, `Customer Number` | höchstens 40 Zeichen |
| `type` | `type`, `Typ`, `Art`, `Kind` | `Kunde`/`customer` (Standard, wenn leer), `Lieferant`/`supplier`, `beide`/`both`/`Kunde/Lieferant` |
| `street` | `street`, `Straße`, `Strasse`, `Anschrift`, `Address` | höchstens 200 Zeichen |
| `postal_code` | `postal_code`, `PLZ`, `Postleitzahl`, `Zip`, `Zip Code` | höchstens 20 Zeichen |
| `city` | `city`, `Ort`, `Stadt` | höchstens 100 Zeichen |
| `country` | `country`, `Land` | ISO-3166-Code mit zwei Buchstaben (`DE`, `AT`, `FR`), Standard `DE` |
| `email` | `email`, `E-Mail`, `Mail`, `E-Mail-Adresse` | gültige E-Mail-Adresse |
| `phone` | `phone`, `Telefon`, `Tel` | höchstens 50 Zeichen |
| `vat_id` | `vat_id`, `USt-IdNr`, `USt-ID`, `Umsatzsteuer-ID`, `USt-Identifikationsnummer` | Format wie `DE123456789`; Leerzeichen werden entfernt, Buchstaben groß geschrieben |
| `buyer_reference` | `buyer_reference`, `Leitweg-ID`, `Käuferreferenz` | höchstens 100 Zeichen |
| `payment_terms_days` | `payment_terms_days`, `Zahlungsziel`, `Zahlungsziel Tage` | ganze Zahl von 0 bis 365 |
| `notes` | `notes`, `Notizen`, `Notiz`, `Bemerkung` | höchstens 2000 Zeichen |

Ansprechpartner und E-Rechnungsprofil lassen sich per CSV nicht setzen (im Formular nachpflegen). Danach gelten
dieselben Prüfungen wie beim Anlegen über `POST /api/v1/partners`.

Beispiel:

```csv
Name;Nummer;Typ;Straße;PLZ;Ort;Land;E-Mail;USt-IdNr.;Zahlungsziel
Muster GmbH;K-1001;Kunde;Hauptstr. 1;50667;Köln;DE;rechnung@muster.de;DE136695976;14
"Meier & Söhne; Bau";L-2001;Lieferant;Ringweg 5;80331;München;DE;;;30
ACME Ltd;;beide;1 High St;EC1A 1BB;London;GB;;;
```

**Ablauf und Bericht:** Mit `dry_run: true` wird nichts gespeichert (die UI ruft immer zuerst die Vorschau auf). Die
Antwort enthält Zähler (`created`, `duplicates`, `errors`), `ignored_columns` und je Datenzeile die Zeilennummer der
Datei, den Status `created`/`duplicate`/`error`, Feldfehler und beim Duplikat den Grund (`vat_id`, `number`,
`name_and_place`) samt Verweis auf den vorhandenen Partner oder die frühere Zeile. Duplikate (gleiche USt-IdNr.,
gleiche Nummer oder gleicher Name + PLZ + Ort; Vergleich nur über Buchstaben und Ziffern, ohne Groß-/Kleinschreibung) und fehlerhafte
Zeilen werden übersprungen, alle übrigen als erste Version angelegt; das Audit-Log erhält einen Eintrag mit den Zählern. Eine Datei ohne
Kopfzeile, ohne Spalte `name`, mit offenem Anführungszeichen oder mit zu vielen Zeilen wird als Ganzes mit 422 abgelehnt.

**Export als Vorlage:** `GET /api/v1/partners/export` schreibt genau dieses Format (Spaltennamen wie in der ersten
Spalte der Tabelle, `;`, UTF-8 mit BOM); die Datei lässt sich unverändert in eine andere Instanz importieren.

**USt-IdNr.-Prüfung (E04-07):** `POST /api/v1/vat-checks` (`masterdata.write`) prüft Format, bei deutschen Nummern die
Prüfziffer (ISO 7064, MOD 11,10) und – wenn `FEDIFINANCE_VIES_URL` gesetzt ist und `use_vies` nicht `false` – VIES.
Ergebnis `valid` (VIES bestätigt), `invalid` (Format, Prüfziffer oder VIES widerlegen) oder `unconfirmed` (plausibel,
aber nicht bestätigt, z. B. VIES nicht erreichbar). Jede Prüfung steht in `vat_checks` (Nummer, Partner, Zeitpunkt,
Prüfer, Ergebnis); `GET /api/v1/vat-checks?vat_id=…|partner_id=…` (`masterdata.read`) liefert das Protokoll. Ein
ungültiges Ergebnis zu einem Partner erzeugt eine Benachrichtigung.

**Benachrichtigungen (E04-14):** Tabellen `notifications` und `notification_reads` (Lesestatus je Benutzer).
`GET /api/v1/notifications` (Seite + `unread`), `POST …/{id}/read`, `POST …/read-all` – jede angemeldete Rolle, sie
sieht, was für alle oder für eine ihrer Rollen bestimmt ist. Andere Module erzeugen Einträge über
`fedifinance_infra::notifications::Notifications::create` (kein HTTP); beim Anlegen werden Einträge älter als 180 Tage
gelöscht (Datensparsamkeit). Erster Auslöser: ungültige USt-IdNr.; Partner-Handshake (E05-06, Arten `federation.link_*`), Export (E13-05) und
Freigaben (E08) folgen.

## Kontenrahmen (E06-01)

Der Kontenrahmen ([E06-01](epics/E06-buchhaltungskern.md)) besteht aus Daten und Verwaltung; gebucht wird in der [Buchungs-Engine](#buchungs-engine-e06-02).

- **Standardkontenrahmen als Daten:** `domain/data/skr03.csv` und `skr04.csv` (`Nummer;Kontoart;Name`, sortiert nach Nummer) werden
  per `include_str!` in die Binary eingebettet und von `fedifinance_domain::accounts::StandardChart::accounts()` einmalig gelesen.
  Die Dateien sind ein **Auszug** der DATEV-Standardkontenrahmen (die Konten, die ein Kleinunternehmen im Alltag braucht:
  Anlagen, Forderungen, Bank, Kasse, Vorsteuer, Verbindlichkeiten, Umsatzsteuer, Eigenkapital, Erlöse nach Steuerfall,
  Aufwendungen, Statistik), nicht der vollständige Rahmen; weitere Konten legt der Nutzer an. Die Zuordnung und die Namen
  müssen vor dem ersten echten Kunden von der Steuerberatung geprüft werden ([#45](https://github.com/maltinapro/fedi-finance/issues/45)).
  Unit-Tests sichern Format, eindeutige und sortierte Nummern, die Kontenklasse je Kontoart und die Konten der Steuerfälle.
- **Kontoarten (`AccountType`):** `asset` (Aktiva), `liability` (Passiva), `equity` (Eigenkapital), `revenue` (Erträge),
  `expense` (Aufwendungen), `statistical` (Konten der Klasse 9, nicht Teil von Bilanz und GuV). `normal_side()` liefert die
  Seite des Normalsaldos (Soll für `asset`/`expense`, Haben für `liability`/`equity`/`revenue`).
- **Kontonummern** sind Text aus 4 bis 8 Ziffern (führende Nullen zählen, `0400` ≠ `400`), Name 1 bis 200 Zeichen.
- **Tabelle `accounts`** (Migration `0013`): Primärschlüssel ist die Nummer; `chart` (`skr03`/`skr04`) nennt den Standardrahmen, aus dem
  das Konto stammt (`NULL` = selbst angelegt), `active` blendet ein Konto aus. Einzelne Konten werden nie gelöscht (GoBD): Trigger verbieten
  `TRUNCATE` und jede Änderung von Nummer, Herkunft und Anlage; änderbar sind Name, Kontoart und `active`. `DELETE` erlaubt der Trigger
  nur im Zurücksetzen (Migration `0014`, siehe unten).
- **Zurücksetzen (`DELETE /api/v1/accounts`):** löscht den gesamten Kontenplan, damit ein anderer Standardrahmen importiert werden kann
  (z. B. nach einem versehentlichen SKR-04-Import), aber **nur solange kein Konto bebucht ist**: sonst `409`. Eine Umrechnung
  zwischen SKR 03 und SKR 04 gibt es bewusst nicht, weil die Rahmen nicht Konto für Konto vergleichbar sind. Technisch setzt
  `Accounts::reset` in einer Transaktion (Advisory-Lock wie der Import) das transaktionslokale `fedifinance.account_reset = 'on'`;
  der Trigger `accounts_guard()` lässt `DELETE` nur damit zu **und** wenn `accounts_in_use()` falsch liefert. Seit Migration
  `0015` prüft sie, ob Buchungszeilen existieren. Das Audit-Log erhält `account.chart_reset` (Anzahl, betroffene Rahmen).
- **Import (`POST /api/v1/accounts/import`):** fügt die fehlenden Konten eines Standardrahmens in einer Transaktion hinzu und
  lässt vorhandene Konten unverändert, sodass der Import wiederholbar ist (`added`, `skipped`). Fehlt `chart`, gilt der Kontenrahmen
  des Steuerprofils der Firma (E04-02), sonst `422`. SKR03 und SKR04 werden nie gemischt: Sind Konten des anderen Rahmens vorhanden,
  antwortet die API `409`.

| Endpunkt | Berechtigung | Inhalt |
| --- | --- | --- |
| `GET /api/v1/accounts` | `bookings.read` | Konten nach Nummer sortiert, Filter `search` (Nummernanfang oder Namensteil), `type`, `include_inactive`, Pagination |
| `POST /api/v1/accounts` `{number, name, type}` | `bookings.write` | eigenes Konto anlegen (`201`, `409` Nummer vergeben, `422`) |
| `GET /api/v1/accounts/{number}` | `bookings.read` | ein Konto (`404`) |
| `PUT /api/v1/accounts/{number}` `{name, type, active}` | `bookings.write` | Name, Kontoart und Aktiv-Flag ändern; unveränderte Daten ändern nichts; Löschen gibt es nicht |
| `POST /api/v1/accounts/import` `{chart?}` | `bookings.write` | Standardkontenrahmen importieren (`200`, `409` anderer Rahmen vorhanden, `422` ohne Rahmen) |
| `DELETE /api/v1/accounts` | `bookings.write` | gesamten Kontenplan löschen (`200` `{deleted}`, `409` wenn Konten bebucht sind) |

Das Audit-Log erhält `account.created`, `account.updated` (Zustand vorher/nachher; Konten sind keine Personendaten) und
`account.chart_imported` (Rahmen, Zähler) und `account.chart_reset` (Anzahl, Rahmen). Die Kontoart darf geändert werden, solange nichts auf das Konto gebucht ist; für bebuchte Konten
antwortet die API `409` (Trigger `accounts_type_locked`).

## Buchungs-Engine (E06-02)

Doppelte Buchführung mit exakten Beträgen und eine **hybride Klassifikation** ([decisions.md](decisions.md)): Eine
deterministische Regel-Engine führt nur geprüfte Regeln aus, ein statistisches Modell schlägt aus den Buchungen neue
Regeln vor, die erst nach Freigabe wirken. Die Engine bucht nie selbst; der Mensch entscheidet.

### Buchungen

- **Beträge** sind Dezimalstrings (API) bzw. Cent als `i64` (`fedifinance_domain::posting::Amount`, > 0, höchstens
  999.999.999.999,99); nie Fließkommazahlen.
- **Prüfung** (`check_entry`): 2 bis 100 Zeilen, mindestens eine Soll- und eine Habenzeile, kein Konto auf beiden Seiten,
  Soll = Haben (Property-Tests). Konten müssen aktiv sein; Belegnummer (≤ 64) und Buchungstext (≤ 200) sind Pflicht,
  Geschäftspartner ist optional.
- **Geschäftsjahr/Perioden:** aus dem Buchungsdatum und `fiscal_year_start_month` der Firma; das Jahr heißt nach dem
  Kalenderjahr seines Beginns, Perioden 1–12. Ab der ersten Buchung sind Beginn des Geschäftsjahres und Währung gesperrt (`422`).
  Die Periode wird in der Buchungstransaktion bestimmt, die dabei den Advisory-Lock der Firma geteilt hält; Änderungen an
  der Firma halten ihn exklusiv und prüfen erst dann, ob schon gebucht wurde (`MasterData::update_company`).
- **Journal** (Migration `0015`, Tabellen `journal_entries`, `journal_lines`): fortlaufende Nummer je Geschäftsjahr ohne
  Lücken (Advisory-Lock), **append-only** (Trigger verbieten `UPDATE`, `DELETE`, `TRUNCATE`); ein verzögerter
  Constraint-Trigger prüft beim Commit Zeilenzahl und Soll = Haben, sodass auch nachträgliche Zeilen scheitern. Korrekturen
  sind Gegenbuchungen; die Storno-Funktion folgt mit E06-03. Jede Buchung steht im Audit-Log (`posting.created`).

### Regeln und Vorschläge

- **Regel:** Muster (1–5 Wörter), Soll- und Habenkonto. Status `proposed` → `active` → `retired` bzw. `proposed` →
  `rejected`; der Inhalt ist unveränderlich (Trigger), je Muster höchstens eine aktive Regel. Manuell angelegte Regeln
  sind sofort aktiv.
- **Regel-Engine** (`classification::classify`): vergleicht die normalisierten Wörter (klein, ohne Zahlen, Monate,
  Rechtsformen, Füllwörter) von Geschäftspartner und Buchungstext. Deterministisch: längstes Muster vor Treffer beim
  Geschäftspartner, vor manuell statt gelernt, vor Alphabet. Zur Buchung werden `rule_id` und `rule_followed`
  (Hauptkonten = Regelkonten) gespeichert, abweichende Buchungen sind die Korrekturen, aus denen gelernt wird.
- **Vorschlagsmodell** (`classification::propose`): zählt Wort-N-Gramme (1–3) über ähnliche Buchungen (höchstens 2000).
  Ein Vorschlag braucht ≥ 3 Buchungen mit denselben Hauptkonten (je Seite der größte Betrag) und ≥ 80 % aller Buchungen mit
  dem Muster; er zeigt diese Belege (`support`/`total`). Gibt es schon eine Regel zum Muster, zählen nur Buchungen seit ihrer
  Freigabe. Abgelehnte oder abgeschaltete Kombinationen werden nicht erneut vorgeschlagen. Das Modell ist bewusst ein
  erklärbares Zählmodell ohne externe Dienste; ein Fehler beim Lernen bricht die Buchung nicht ab (Warnung im Log).
- Es werden **keine Steuerregeln mitgeliefert**, solange sie nicht steuerlich geprüft sind
  ([#45](https://github.com/maltinapro/fedi-finance/issues/45)); Steuerschlüssel folgen mit E06-05.

| Endpunkt | Berechtigung | Inhalt |
| --- | --- | --- |
| `GET /api/v1/fiscal-year?year=` | `bookings.read` | Geschäftsjahr mit Perioden (Standard: aktuelles; `409` ohne Firma) |
| `GET /api/v1/postings` | `bookings.read` | Journal, neueste Nummer zuerst; Filter `fiscal_year`, `period`, `account`; Pagination |
| `POST /api/v1/postings` | `bookings.write` | buchen (`201`, `409` ohne Firma, `422` je Feld, z. B. `lines[0].account`) |
| `GET /api/v1/posting-rules` | `bookings.read` | Regeln und Vorschläge, Filter `status` |
| `POST /api/v1/posting-rules` | `bookings.write` | manuelle Regel (`201`, `409` Muster vergeben) |
| `GET /api/v1/posting-rules/match?text=&counterparty=` | `bookings.read` | Regel, die die Engine anwenden würde |
| `POST /api/v1/posting-rules/{id}/approve` \| `reject` \| `retire` | `bookings.write` | entscheiden (`404`, `409` falscher Status oder inaktives Konto); Freigabe schaltet die bisherige Regel des Musters ab |

Das Audit-Log erhält außerdem `posting_rule.created`, `.proposed`, `.approved`, `.rejected` und `.retired`.

## Hintergrundjobs

Postgres-basierte Queue (Tabelle `jobs`, Eigenbau in `fedifinance_infra::jobs`), keine zusätzliche Infrastruktur.

- `JobQueue::enqueue` mit optionalem **Idempotenzschlüssel** (eindeutig und dauerhaft: dasselbe Ereignis erzeugt keinen
  zweiten Job), `run_at` für verzögerte Ausführung und `max_attempts`.
- `claim_next` nutzt `FOR UPDATE SKIP LOCKED`, mehrere Worker/Replikate stören sich nicht. Zustellung ist
  **mindestens einmal**: Handler müssen idempotent sein.
- **Retry:** Fehlschläge werden mit exponentiellem Backoff (`Basis · 2^(Versuche-1)`, begrenzt) neu eingeplant, nach
  `max_attempts` ist der Job `failed`. Hängende `running`-Jobs werden nach dem Sichtbarkeits-Timeout wieder freigegeben.
- **Backoff je Job:** `NewJob::backoff(RetryPolicy)` überschreibt die Richtlinie der Queue für einen Job (Spalten `backoff_base_secs`/`backoff_max_secs`, E05-09).
- **Überwachung:** `JobQueue::list` (je Art, optional nach Zustand, seitenweise), `counts` (je Zustand) und `requeue` (ein `failed`-Job, der Dead-Letter, bekommt
  alle Versuche neu). Genutzt von `GET /api/v1/federation/deliveries` ([federation.md](federation.md#zustellqueue-e05-09)).
- `Worker` registriert Handler je Job-Art, isoliert Panics eines Handlers (Job gilt als fehlgeschlagen) und endet beim
  Shutdown nach dem laufenden Job.

## Tests

- `cargo test` startet für Integrationstests ein Postgres per **Testcontainers** (`fedifinance_infra::testing::TestDb`,
  Feature `test-support`); **Docker muss laufen**, weitere manuelle Setups gibt es nicht. Jeder Test erhält eine frische,
  migrierte Datenbank.
- S3-Tests (`api/tests/branding.rs`) starten **RustFS** per Testcontainers (`fedifinance_infra::testing::TestS3`, gleiche Software
  wie im Dev-Stack und im Cluster): Buckets legt `create_bucket` bzw. `create_archive_bucket` (Versionierung + Object Lock,
  für E08-01) per `rc` im Container an. Die Image-Version steht in `RUSTFS_IMAGE` (`infra/src/testing.rs`) und muss
  `deploy/dev/compose.yaml` entsprechen (`infra/tests/rustfs_image.rs`); Renovate aktualisiert beide in einem PR.
- Authentifizierung (`tests/auth.rs`, ohne Docker): Verifier mit selbst erzeugten ES256-Schlüsseln und einem festen
  RS256-Vektor (abgelaufen, falscher Issuer/Audience, manipuliert, Algorithmus-Verwechslung, Schlüsselrotation,
  Schlüsselabruf fehlgeschlagen, …), Rollenmatrix über HTTP und JWKS-Abruf gegen einen lokalen Server;
  `tests/idp_bootstrap.rs` prüft das Rauthy-Bootstrap (`deploy/rauthy/bootstrap`) gegen die Domain-Rollen.
- `tests/rauthy.rs` läuft gegen das echte Rauthy-Image (Testcontainers, Docker, `bash`, `jq`, `curl`): Service- und
  Benutzer-Tokens gegen den `Verifier`, Benutzerverwaltung über `RauthyAdmin`; Details in
  [identity.md](identity.md#91-integrationstest-und-updates-e22-12).
- Unit-Tests (Domain, Konfiguration, Fehlerformat, Pagination) laufen ohne Docker-Zugriff; die HTTP-Tests nutzen den Router
  direkt (`tower::ServiceExt::oneshot`).
- Partner per Domain: `api/tests/federation_partner_add.rs` (zwei Instanzen über Loopback).
- Stammdaten: `infra/tests/masterdata.rs` (Versionierung, `as_of`, unveränderte Daten, Unveränderlichkeits-Trigger, Suche/Filter/Paging, gleichzeitige Schreiber) und `api/tests/masterdata.rs` (Rollenmatrix, Normalisierung und Validierung, Suche, Archivierung, Historie, Audit ohne Personendaten, Mandantenname); `infra/tests/{vat_checks,notifications}.rs` und `api/tests/imports.rs` (CSV-/PDFCraft-Import mit Vorschau, Duplikaten und Rechten, Export-Rundlauf, Steuerprofil, USt-IdNr.-Prüfung mit VIES-Stub, Benachrichtigungen).
- Kontenrahmen: Unit-Tests in `domain/src/accounts.rs` (Daten der Standardrahmen), `infra/tests/accounts.rs` (Import, Wiederholung, kein Mischen der Rahmen, Audit, Filter, Unveränderlichkeits-Trigger, CHECK-Constraints) und `api/tests/accounts.rs` (Rollenmatrix, Anlegen/Ändern, Validierung, Import mit Standard aus dem Steuerprofil, `409`/`422`).
- Der Manipulationstest des Audit-Logs verändert Zeilen mit `session_replication_role = replica` (nur Superuser, also nur
  im Testcontainer) und erwartet, dass `verify` anschlägt.

## Container-Image

`backend/Dockerfile`: mehrstufig (Build im `rust`-Image, Laufzeit in `gcr.io/distroless/cc-debian12:nonroot`), läuft als
Nicht-Root-Benutzer, enthält nur das Binary, CA-Zertifikate und Systembibliotheken. TLS zur Datenbank nutzt rustls mit den
System-Zertifikaten (`tls-rustls-ring-native-roots`; eigene CAs lassen sich so per Zertifikatspfad ergänzen). Standardbefehl
`serve`, Port 8080; Migrationen mit `fedifinance-api migrate` als Job.

```
docker build -t fedifinance-api backend
```

Die CI baut das Image und erzeugt eine SBOM (SPDX-JSON, Workflow-Artefakt `fedifinance-api.spdx.json`). Gebaut wird bisher nur für die Architektur des
Runners (`linux/amd64`); das passt zu den geplanten Nodes (Dell PowerEdge R340/R350/R360, `linux/amd64`, [operations.md](operations.md#node-plattform)); Multi-Arch (arm64) ist optional (E12-16).

## Lizenzprüfung der Abhängigkeiten

`cargo deny check` (siehe `backend/deny.toml`) muss grün sein. SQLx nutzt `tls-rustls-ring-native-roots` statt der
Webpki-Root-Daten (Lizenz CDLA-Permissive-2.0, nicht in der Allowlist), und Zeiten laufen über `time` statt `chrono`
(RUSTSEC-2026-0543: nicht mehr gepflegt).
Einzige Ausnahme in `deny.toml`: `webpki-root-certs` (CDLA-Permissive-2.0) kommt nur testseitig über `testcontainers` → `bollard` →
`rustls-platform-verifier` in den Baum (Feature `test-support`, nicht im Produktions-Image) und ist deshalb crate-genau erlaubt.

Auch die Föderation (E05) baut deshalb auf dem vorhandenen Stack statt auf `activitypub_federation` (AGPL-3.0, `rsa`, `chrono`, Webpki-Root-Daten; [federation.md](federation.md#bibliothek-und-signaturstandard-adr-e05-01)).

Für die Token-Prüfung gilt dasselbe: Signaturen prüft `ring` (ohnehin über rustls im Abhängigkeitsbaum), kein
`jsonwebtoken` (zöge `rsa`, RUSTSEC-2023-0071, bzw. aws-lc mit nicht erlaubter OpenSSL-Lizenz). Der JWKS-Abruf nutzt
`ureq` mit rustls/ring und den Systemzertifikaten (`rustls-native-certs`), nicht die Webpki-Root-Daten.

Der SMTP-Versand des E-Mail-Fallbacks (E05-11) nutzt `lettre` mit rustls/ring und Systemzertifikaten (ohne Standard-Features, damit keine Webpki-Root-Daten
hineinkommen); dessen Abhängigkeit `quoted_printable` steht unter `0BSD` (OSI-zugelassen), die Lizenz ist deshalb in der Allowlist.
