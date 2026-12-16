# FediFinance-Vokabular (`ns/v1`)

Offene Spezifikation der Objekte, die FediFinance-Instanzen über ActivityPub austauschen: Unternehmensstammdaten
(`ff:Company`), Rechnungen (`ff:Invoice`) und Statusrückmeldungen (`ff:InvoiceStatus`). Sie ist bewusst unabhängig von
der Implementierung geschrieben, damit auch ERP-Hersteller und andere Open-Source-Buchhaltungen andocken können
([market.md](market.md#6-positionierungsvorschlag)). Einbettung in das Protokoll: [federation.md](federation.md).

**Version:** 1.0.0 (Entwurf bis zum ersten Release; Änderungsprotokoll am Ende) · **Lizenz:** wie das Repository
(MIT, vorläufig, [decisions.md](decisions.md) Nr. 8).

## 1. Context-URL und Dateien

| Was | URL (kanonisch) | Datei im Repository |
| --- | --- | --- |
| JSON-LD-Context | `https://fedifinance.org/ns/v1` | [`ns/v1/context.jsonld`](ns/v1/context.jsonld) |
| Namespace der Begriffe | `https://fedifinance.org/ns/v1#` (`ff:Company` = `https://fedifinance.org/ns/v1#Company`) | – |
| JSON-Schema | `https://fedifinance.org/ns/v1/schema/<name>.schema.json` | [`ns/v1/schema/`](ns/v1/schema/) |
| Beispiele | – | [`ns/v1/examples/`](ns/v1/examples/) |

Die Domain `fedifinance.org` ist ein Platzhalter, bis [decisions.md](decisions.md) Nr. 9 entschieden ist. Wechselt sie,
wird `ns/v1` unter der neuen Domain ausgeliefert, die Begriffs-IRIs ändern sich dann **einmalig vor dem ersten Release**
(danach nie mehr: eine veröffentlichte Context-URL ist unveränderlich, siehe [Versionierung](#6-versionierung)).

**Veröffentlichung:** der Ordner `docs/ns/` wird unverändert als statische Dateien unter `<Domain>/ns/` ausgeliefert
(`/ns/v1` = `context.jsonld`). Anforderungen an das Hosting: `Content-Type: application/ld+json` für den Context und
`application/schema+json` für die Schemas, `Access-Control-Allow-Origin: *`, HTTPS, langes Caching (der Inhalt eines
Versionspfads ändert sich nur additiv, Abschnitt 6). Bis die Domain feststeht, sind die Dateien direkt im öffentlichen
Repository abrufbar, z. B.
`https://raw.githubusercontent.com/maltinapro/fedi-finance/main/docs/ns/v1/context.jsonld`.

**Kein Remote-Abruf zur Laufzeit:** Instanzen liefern den Context mit und laden ihn nie nach; Dokumente mit einem anderen
`@context` werden abgelehnt (SSRF-Schutz und kleine Angriffsfläche, ADR in [federation.md](federation.md#entscheidung-im-einzelnen)).
Die URL ist für Entwickler und Werkzeuge gedacht.

## 2. Grundregeln für alle Dokumente

- **Format:** JSON (UTF-8) mit festem Context. `@context` ist **genau** `["https://www.w3.org/ns/activitystreams",
  "https://fedifinance.org/ns/v1"]` (in dieser Reihenfolge). Ein eigenständiges Dokument (per URL abgerufen) trägt ihn, ein in
  eine Activity eingebettetes Objekt nicht.
- **Kompakte Schreibweise:** Typen und Eigenschaften stehen ohne Präfix (`"type": "Invoice"`); `ff:Invoice` ist dieselbe
  IRI. Die Namen sind camelCase.
- **Beträge** sind Dezimalzahlen als **String** (`"1297.00"`, höchstens 12 Vorkomma- und 6 Nachkommastellen), nie JSON-Zahlen
  (keine Gleitkommafehler). **Daten** sind `YYYY-MM-DD`, **Zeitpunkte** RFC 3339 mit `Z` oder Offset.
- **Länder** ISO 3166-1 alpha-2, **Währungen** ISO 4217, **IBAN** ohne Leerzeichen in Großbuchstaben, **USt-IdNr.** mit
  Länderpräfix (`DE136695976`).
- **Datensparsamkeit:** eine Eigenschaft, die der Empfänger nicht sehen darf, fehlt (sie ist nie leer oder `null`). Ein
  fehlender Wert bedeutet „nicht geteilt“, nicht „leer“. Die Sichtbarkeit richtet sich nach `CompanyData::shared_with`
  (E04-06).
- **Offen für Erweiterungen:** Leser ignorieren unbekannte Eigenschaften (die Schemas verbieten sie nicht). Schreiber senden
  nur Eigenschaften dieser Spezifikation.
- **Adressierung:** Belege gehen an genau **eine** Instanz (`to` hat genau einen Eintrag), nie an die öffentliche Adressmenge.
- **Eingabegrenzen** (Länge, Anzahl der Positionen usw.) stehen in den Schemas; Grenzen auf Transportebene (Body-Größe,
  Header, Anhänge, Rate-Limits) stehen in [federation.md](federation.md#sicherheit-e05-10).

## 3. Objekte

Die Schemas sind maßgeblich; die Tabellen geben die Bedeutung. „Pflicht“ gilt für Objekte, die eine Instanz sendet.

### 3.1 `ff:Company` – Unternehmen (Actor und Stammdaten)

`type` ist `["Organization", "Company"]`: Für reine ActivityPub-Software ist es eine Organisation, FediFinance liest die
Unternehmensdaten. Schema: [`company.schema.json`](ns/v1/schema/company.schema.json), Beispiel:
[`company.json`](ns/v1/examples/company.json).

| Eigenschaft | Typ | Pflicht | Bedeutung |
| --- | --- | --- | --- |
| `id` | IRI | ✔ | Actor-URL |
| `name` | Text | ✔ | Firmenname (immer sichtbar) |
| `legalForm` | Code | ✔ | `sole_proprietor`, `freelancer`, `gbr`, `ohg`, `kg`, `ug`, `gmbh`, `ev` (immer sichtbar) |
| `version` | Ganzzahl ≥ 1 | ✔ | Versionsnummer der Stammdaten, steigt mit jeder Änderung (E04-05) |
| `updated` | Zeitpunkt | | seit wann diese Version gilt |
| `address` | `PostalAddress` | | `street`, `postalCode`, `city`, `country` |
| `email`, `phone` | Text | | Kontakt |
| `url` | IRI | | Website |
| `vatId`, `taxNumber` | Text | | USt-IdNr., Steuernummer |
| `registerCourt`, `registerNumber` | Text | | Handelsregister |
| `managingDirectors` | Text[] | | Geschäftsführer/Vorstand/haftende Gesellschafter |
| `bankAccounts` | `BankAccount`[] | | `accountHolder`, `bankName`, `iban`, `bic` |
| `preferredUsername`, `inbox`, `outbox` | | | Actor-Teil (ActivityPub); die Actor-URL liefert Discovery (E05-03, [federation.md](federation.md#discovery-e05-03)) |
| `publicKey` | `Multikey` | | Schlüssel, mit dem die Instanz signiert (Ed25519, RFC 9421): `id` (Actor-URL mit `#key-<n>`), `type` = `Multikey`, `controller`, `publicKeyMultibase`. Verwaltung: [federation.md](federation.md#schlüsselverwaltung-e05-04) |
| `retiredKeys` | `Multikey`[] | | Rotierte Schlüssel, die noch für eine Übergangsfrist veröffentlicht werden; jeder trägt `revoked` (Zeitpunkt der Ablösung). Signaturen davor bleiben gültig |

Nie Teil des Vokabulars: Steuerprofil, Erscheinungsbild, Geschäftsjahr, Währung, interne Einstellungen. Nicht
freigegebene Felder werden nicht gesendet.

### 3.2 `ff:Invoice` – Rechnung

Eine ausgestellte Rechnung. Sie ist **unveränderlich**: Korrekturen kommen als neues Dokument (Gutschrift/Stornorechnung),
nie als geänderte Rechnung (GoBD). Schema: [`invoice.schema.json`](ns/v1/schema/invoice.schema.json), Beispiel:
[`invoice.json`](ns/v1/examples/invoice.json).

| Eigenschaft | Typ | Pflicht | Bedeutung |
| --- | --- | --- | --- |
| `id` | IRI | ✔ | URL der Rechnung auf dem Server des Ausstellers; nur der Empfänger darf sie abrufen |
| `attributedTo` | IRI | ✔ | Actor des Ausstellers (muss zur Signatur der Zustellung passen) |
| `to` | IRI[1] | ✔ | Actor des Empfängers |
| `published` | Zeitpunkt | ✔ | Zeitpunkt der Freigabe |
| `seller`, `buyer` | Partei | ✔ | **Stand zum Rechnungsdatum**, nicht die aktuellen Stammdaten (wie `ff:Company`, ohne `version`; `name` Pflicht, `id` = Actor-URL, falls vorhanden) |
| `invoiceNumber` | Text | ✔ | Rechnungsnummer |
| `issueDate` | Datum | ✔ | Rechnungsdatum |
| `dueDate` | Datum | | Fälligkeit |
| `deliveryDate` **oder** `deliveryStart` + `deliveryEnd` | Datum | ✔ (eines von beiden) | Leistungsdatum bzw. Leistungszeitraum |
| `currency` | Code | ✔ | ISO 4217 |
| `vatScheme` | Code | ✔ | `regular` oder `small_business` (§ 19 UStG) |
| `lines` | `InvoiceLine`[] | ✔ (≥ 1) | Positionen, **geordnete** Liste (JSON-LD `@list`) |
| `taxBreakdown` | `TaxBreakdown`[] | | Steueraufschlüsselung je Fall und Satz |
| `netTotal`, `taxTotal`, `grossTotal` | Betrag | ✔ | Summen |
| `amountDue` | Betrag | | Zahlbetrag, sonst `grossTotal` |
| `attachment` | `Document`[] | ✔ (≥ 1, darunter `role: pdf`) | PDF und E-Rechnungs-XML |
| `eInvoiceProfile` | Code | | `en16931` oder `xrechnung` |
| `buyerReference`, `orderReference` | Text | | z. B. Leitweg-ID, Bestellnummer |
| `paymentTerms`, `paymentReference`, `paymentAccount` | | | Zahlungsbedingungen, Verwendungszweck, Konto (`BankAccount`) |
| `note` | Text | | Hinweistext |

`InvoiceLine`: `position`, `description`, `quantity`, `unit`, `unitPrice` (netto), `discountPercent`, `netAmount` (nach
Rabatt), `taxCategory`, `taxRate` (Prozent als String, `"19"`), optional `vatexCode` (`VATEX-EU-…`) und `taxNote`.
`TaxBreakdown`: `taxCategory`, `taxRate`, `taxableAmount`, `taxAmount` (+ `vatexCode`, `taxNote`).

**Steuerfälle** (`taxCategory`) entsprechen den PDFCraft-Kategorien ([pdfcraft.md](pdfcraft.md#1a-neu-seit-v0340)) und damit
den Kategorien der EN 16931: `standard` (S), `exempt` (E, § 4 UStG), `reverse-charge` (AE, § 13b UStG), `intra-community`
(K, § 4 Nr. 1b/§ 6a UStG), `export` (G, § 4 Nr. 1a/§ 6 UStG).

**Anhänge** (`Document`): `mediaType`, `url`, `role` (`pdf`, `xml`, `other`), `sha256` (Prüfsumme des Inhalts, Kleinbuchstaben-Hex),
`size` (Bytes), optional `name`. Die URL ist **nicht öffentlich**: der Empfänger ruft sie mit signierter Anfrage ab und
prüft Größe und SHA-256 gegen die Angabe; weicht der Inhalt ab, wird die Rechnung abgelehnt (`ff:InvoiceStatus`
`rejected`). Anhänge werden **nicht eingebettet**, sondern nur über diese URL abgerufen (E05-08): der Aussteller liefert sie nur dem Adressaten, die URL muss auf seiner Origin liegen.

**Konsistenz:** JSON-Schema prüft Form, nicht Rechnen. Der Empfänger SHOULD `netAmount`, Summen und Steuerbeträge nachrechnen und
bei Abweichung mit `under_query` oder `rejected` antworten. Die Pflichtangaben nach § 14 UStG sind in den Schemas nur so weit
abgebildet wie hier beschrieben (u. a. Leistungsdatum); die fachliche Prüfung liegt bei der Instanz (E06-06) und braucht
eine Prüfung durch die Steuerberatung ([#45](https://github.com/maltinapro/fedi-finance/issues/45)).

### 3.3 `ff:InvoiceStatus` – Statusrückmeldung

Vom Rechnungsempfänger an den Aussteller. Schema: [`invoice-status.schema.json`](ns/v1/schema/invoice-status.schema.json),
Beispiel: [`invoice-status.json`](ns/v1/examples/invoice-status.json).

| Eigenschaft | Typ | Pflicht | Bedeutung |
| --- | --- | --- | --- |
| `id`, `attributedTo`, `to`, `published` | | ✔ | wie bei der Rechnung; `attributedTo` = Empfänger der Rechnung, `to` = Aussteller |
| `invoice` | IRI | ✔ | `id` der Rechnung |
| `invoiceNumber` | Text | ✔ | zur Zuordnung durch Menschen |
| `status` | Code | ✔ | siehe Tabelle |
| `reason` | Text | bei `rejected`, `under_query`, `conditionally_accepted` | Begründung |
| `paymentDate`, `paidAmount`, `paymentReference` | | `paymentDate` bei `paid` | Zahlungsdetails |

| `status` | Bedeutung | Peppol Invoice Response |
| --- | --- | --- |
| `received` | Empfangsbestätigung (Eingang, Anhänge geprüft) | `AB` Acknowledged |
| `in_process` | in Bearbeitung | `IP` In Process |
| `under_query` | Rückfrage | `UQ` Under Query |
| `conditionally_accepted` | unter Bedingungen akzeptiert | `CA` |
| `accepted` | akzeptiert (zur Zahlung freigegeben) | `AP` Accepted |
| `rejected` | abgelehnt | `RE` Rejected |
| `paid` | Zahlungsbestätigung | `PD` Paid |

Reihenfolge: `received` kommt zuerst; `rejected` und `paid` sind Endzustände einer Zustellung. Der Aussteller verarbeitet jede
Status-`id` nur einmal und lässt veraltete (nach `published` frühere) Meldungen den aktuellen Stand nicht überschreiben.
Peppol-Rückmeldungen ([peppol.md](peppol.md)) werden nach dieser Tabelle abgebildet. Zustandsautomat (E05-08): der erste Stand ist `received` (oder `rejected`, wenn der Beleg schon beim Eingang abgelehnt wird); danach folgt
jeder Stand außer `received`, solange der aktuelle nicht `rejected` oder `paid` ist und sich der Stand wirklich ändert. `under_query`, `conditionally_accepted`
und `rejected` brauchen einen `reason`, `paid` ein `paymentDate`. Der Aussteller prüft die Reihenfolge nicht, sondern speichert jede Meldung und übernimmt die späteste
(verspätet zugestellte Meldungen gehen nicht verloren).

### 3.4 Weitere Belegarten (reserviert)

`ff:CreditNote`, `ff:Reminder`, `ff:Quote`, `ff:Order` sind im Context als Klassen reserviert, haben aber noch keine
Eigenschaften und kein Schema. Sie kommen mit ihren Epics (E06-08, E06-13, E07-09) als **additive** Erweiterung von `ns/v1`.

## 4. Activities

Objekte reisen in einer Activity, die an die Inbox genau einer Instanz gesendet und nach RFC 9421 signiert wird
([federation.md](federation.md)). Schema: [`activity.schema.json`](ns/v1/schema/activity.schema.json), Beispiele:
[`create-invoice.json`](ns/v1/examples/create-invoice.json), [`update-company.json`](ns/v1/examples/update-company.json),
[`follow.json`](ns/v1/examples/follow.json), [`accept-follow.json`](ns/v1/examples/accept-follow.json), [`undo-follow.json`](ns/v1/examples/undo-follow.json).

| Activity | `object` | Zweck | Ticket |
| --- | --- | --- | --- |
| `Create` | `Invoice` | Rechnung zustellen (nur an verknüpfte Partner; Empfänger = genau ein `to`, Absender = `attributedTo`) | E05-08 |
| `Create` | `InvoiceStatus` | Status zurückmelden | E05-08 |
| `Update` | `Company` | geänderte Stammdaten an verknüpfte Partner (nur deren Sicht, vollständiger Schnappschuss; die höhere `version` gewinnt, [federation.md](federation.md#stammdaten-synchronisation-e05-07)) | E05-07 |
| `Follow` | Actor-URL des Partners | Verknüpfung anfragen | E05-06 |
| `Accept`, `Reject` | `Follow` des Partners (`id` oder eingebettet) | Anfrage annehmen oder ablehnen (auch nachträglich: beenden) | E05-06 |
| `Undo` | eigener `Follow` (`id` oder eingebettet) | Anfrage zurückziehen, Verknüpfung beenden | E05-06 |

Die `id` einer Activity ist ihr Idempotenzschlüssel; `actor` muss zum Schlüssel der HTTP-Signatur passen. Das eingebettete
Objekt wird nur akzeptiert, wenn sein Aussteller (`attributedTo` bzw. `id` der Company) der `actor` ist. Die Zustände des Handshakes und was eine
empfangene Activity bewirkt, stehen in [federation.md](federation.md#partner-handshake-e05-06); `Follow`, `Accept`, `Reject` und `Undo` tragen kein
Fachobjekt, nur den Verweis auf den `Follow`.

## 5. Beziehung zu anderen Standards

- **ActivityStreams 2.0** liefert `id`, `type`, `name`, `url`, `to`, `actor`, `object`, `published`, `updated`, `attributedTo`,
  `attachment`, `mediaType`, `inbox`, `outbox`. Diese Begriffe werden nicht neu definiert.
- **EN 16931 / XRechnung / ZUGFeRD:** das Vokabular ist **kein** Ersatz der E-Rechnung. Es transportiert die Rechnungsdaten
  zur Anzeige, Prüfung und Buchung und hängt das rechtsverbindliche PDF/A-3 mit eingebettetem XML an (`attachment`).
  Maßgeblich für die E-Rechnung bleibt der Anhang ([compliance.md](compliance.md)).
- **Peppol:** Rückmeldungen werden auf `ff:InvoiceStatus` abgebildet (3.3), Belege über `DocumentTransport` ([peppol.md](peppol.md), E18).
- **PDFCraft:** Steuerfälle, `vatScheme` und Positionsfelder folgen den PDFCraft-Namen, damit das Mapping Beleg → PDF → Vokabular
  (E07-04) ohne Umbenennung auskommt.

## 6. Versionierung

- Die Version steht im **Pfad der Context-URL** (`/ns/v1`). Ein Dokument gehört zur Version seines Contexts.
- **Kompatibel (bleibt `v1`):** neue optionale Eigenschaften, neue optionale Objekte, neue Werte in Aufzählungen **nur**,
  wenn Leser unbekannte Werte tolerant behandeln (Statuswerte: unbekannter Wert = ignorieren und protokollieren).
  Bestehende Begriffe ändern ihre Bedeutung nie.
- **Inkompatibel (neues `v2`):** Entfernen oder Umbenennen, neue Pflichtfelder, geänderte Typen. `v2` bekommt eigene Pfade
  (`/ns/v2`, `/ns/v2/schema/…`); `v1` bleibt abrufbar. Instanzen geben ihre unterstützten Versionen in NodeInfo an
  (`metadata.fedifinance.vocabulary`, E05-03) und senden die höchste gemeinsame.
- **Spezifikationsversion** (Kopf dieser Seite) folgt Semantic Versioning: Patch = Klarstellung, Minor = kompatible Erweiterung, Major = neuer Pfad.
  Änderungen stehen im Änderungsprotokoll; die Dateien in `docs/ns/v1/` und diese Seite werden gemeinsam geändert.
- **Prüfung:** `frontend/src/vocabulary.test.mjs` (läuft mit `npm test`) validiert die Schemas gegen den Metaschema-Standard
  (Draft 2020-12), die Beispiele gegen die Schemas, prüft Negativfälle und dass der Context jede verwendete Eigenschaft
  definiert.
- **Daten sind ebenfalls versioniert:** `ff:Company` trägt `version` (Stammdaten, E04-05), Rechnungen sind unveränderlich.

## 7. Konformität

Ein **Schreiber** ist konform, wenn jedes gesendete Dokument gegen das Schema validiert (`@context` wie in Abschnitt 2) und
nur freigegebene Daten enthält. Ein **Leser** ist konform, wenn er Dokumente validiert, bevor er sie verarbeitet,
unbekannte Eigenschaften ignoriert, fremde Contexts ablehnt und Anhänge nur über signierte Abrufe mit Prüfsumme annimmt.
Schemas: Draft 2020-12, `format` (`uri`, `date`, `date-time`) wird geprüft.

## Änderungsprotokoll

- **1.0.0 (16.12.2026, E05-08):** Belegzustellung festgelegt: Anhänge werden nicht eingebettet, sondern signiert von der Origin des Ausstellers abgerufen; Zustandsautomat von `ff:InvoiceStatus` (noch Entwurf, daher keine neue Version).
- **1.0.0 (16.12.2026, E05-06):** Partner-Handshake festgelegt: `Follow`, `Accept`, `Reject`, `Undo` im Activity-Schema, Beispiele `follow.json`, `accept-follow.json`, `undo-follow.json` (noch Entwurf, daher keine neue Version).
- **1.0.0 (15.12.2026, E05-04):** Schlüsselform festgelegt: `publicKey` als `Multikey`, neu `retiredKeys` und `revoked` (noch Entwurf, daher keine neue Version).
- **1.0.0 (15.12.2026, E05-02):** Erstfassung: Context, `Company`, `Invoice`, `InvoiceStatus`, Activity-Umschlag, Schemas, Beispiele.
