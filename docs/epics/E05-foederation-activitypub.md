# E05 – Föderation mit ActivityPub

**Phase:** 1 · **Abhängig von:** E04 · **Status:** in Arbeit (E05-01 entschieden, E05-02 spezifiziert) · GitHub: #95

## Ziel
Instanzen finden sich über die Domain, tauschen Stammdaten aus und übermitteln Belege (z. B. Rechnungen) sicher über ActivityPub.

## Kontext / Links
[federation.md](../federation.md)

## Definition of Done
- Zwei lokale Instanzen (Dev-Umgebung) verknüpfen sich per Domain, tauschen Stammdaten, Rechnung wird zugestellt und bestätigt.
- Vokabular dokumentiert und versioniert ([vocabulary.md](../vocabulary.md)).

## Issues
- [x] **E05-01 Spike & Entscheidung Bibliothek** – `activitypub_federation` (Rust) vs. Eigenbau, HTTP-Signatures-Standard. AK: ADR.
  *Umgesetzt:* ADR in [federation.md](../federation.md#bibliothek-und-signaturstandard-adr-e05-01) und [decisions.md](../decisions.md) Nr. 2: **Eigenbau** (`axum`, `ring`, `ureq`, Postgres-Job-Queue) in der neuen Crate `fedifinance-federation`, Signaturen nach **RFC 9421 mit Ed25519** (kein Draft-cavage), kein JSON-LD-Prozessor. `activitypub_federation` ist per `cargo deny` nicht einsetzbar (AGPL-3.0, `rsa` mit RUSTSEC-2023-0071, `chrono`, nur Draft-cavage); `httpsig-hyper` dient als Referenz in den Interop-Tests (E05-05).
- [x] **E05-02 Vokabular-Spezifikation** – JSON-LD-Context, `ff:Company`, `ff:Invoice`, Status-Objekte, Versionierung; früh als offene Spezifikation veröffentlichen (Domain: decisions.md Nr. 9), damit Dritte (ERP-Hersteller, andere Open-Source-Buchhaltungen) andocken können ([market.md](../market.md#6-positionierungsvorschlag)). AK: Spezifikation in `docs/` + JSON-Schema, öffentlich abrufbar unter der Context-URL.
  *Umgesetzt:* Spezifikation [vocabulary.md](../vocabulary.md) (Version 1.0.0): feste Context-Liste (ActivityStreams + `ff`), `ff:Company` (Actor + Stammdaten, nur freigegebene Felder), `ff:Invoice` (unveränderlich, Partei-Snapshots zum Rechnungsdatum, Positionen als `@list`, Beträge als Dezimal-Strings, Steuerfälle wie PDFCraft, PDF/XML-Anhänge mit SHA-256), `ff:InvoiceStatus` (sieben Zustände, Abbildung auf Peppol Invoice Response), Activity-Umschlag (`Create`/`Update`), Versionierung über den Pfad `/ns/v1`. Dateien in [`docs/ns/v1/`](../ns/v1/): `context.jsonld`, `schema/*.schema.json` (Draft 2020-12), `examples/`. Geprüft mit `frontend/src/vocabulary.test.mjs` (Schemas gültig, Beispiele valide, Negativfälle, Context definiert jede verwendete Eigenschaft; `npm test`). Abrufbar im öffentlichen Repository (raw-URL); die kanonische URL `https://fedifinance.org/ns/v1` hängt an der Domain-Entscheidung [decisions.md](../decisions.md) Nr. 9, danach wird `docs/ns/` dort statisch ausgeliefert (Hosting-Vorgaben in vocabulary.md Abschnitt 1). Die Schlüsselform im Actor (`Multikey`) und der Zustandsautomat der Statusfolge wurden in E05-04 (erledigt) bzw. werden in E05-08 festgelegt.
- [x] **E05-03 Discovery** – WebFinger, NodeInfo, Actor-Dokument (Unternehmensdaten nur in der öffentlichen Sicht `CompanyData::shared_with`, E04-06), Caching. AK: Interop-Test zwischen zwei Instanzen.
  *Umgesetzt:* Beschreibung in [federation.md](../federation.md#discovery-e05-03). Neues Crate `fedifinance-federation` (Domain, WebFinger-JRD, NodeInfo 2.1, Actor `ff:Company` mit Prüfung gegen `ns/v1`); Endpunkte `/.well-known/webfinger`, `/.well-known/nodeinfo`, `/nodeinfo/2.1`, `/actor` in `fedifinance-api` (Konfiguration `FEDIFINANCE_FEDERATION_*`, ohne Domain 404). Der Actor enthält nur `CompanyData::shared_with(Audience::Public)`; `Cache-Control`/`ETag`/`304`. Discovery-Client mit Cache (TTL aus `max-age`, begrenzt) und Origin-Prüfung aller Links. Interop-Test `tests/federation.rs` mit zwei echten Instanzen über Loopback-HTTP. `publicKey` kam mit E05-04, `inbox`/`outbox` folgen mit E05-05; SSRF-Schutz beim Auflösen mit E05-10 (der Client ist deshalb nicht über die API aufrufbar).
- [x] **E05-04 Schlüsselverwaltung** – Schlüsselpaar je Instanz, Rotation, sichere Ablage. AK: Rotation getestet.
  *Umgesetzt:* Beschreibung in [federation.md](../federation.md#schlüsselverwaltung-e05-04). Ein aktives Ed25519-Paar je Instanz (`fedifinance_federation::keys`, `ring`), `keyid` = `<actor>#key-<n>` (ersetzt `#main-key` aus E05-01); der private Schlüssel liegt nur mit AES-256-GCM verschlüsselt in `federation_keys` (Migration `0005`), der Schlüssel dazu kommt aus `FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY`. Rotation über `POST /api/v1/federation/keys/rotate` (`federation.manage`, Audit-Eintrag): der alte Schlüssel verliert den privaten Teil und steht für eine Übergangsfrist (Standard 7 Tage, `0` = sofort weg) als `retiredKeys` mit `revoked` im Actor; `GET /api/v1/federation/keys` listet die Schlüssel. Vokabular `ns/v1` um `retiredKeys`/`revoked` ergänzt. Rotation getestet in `tests/federation_keys.rs` (api, infra). Die Prüfung fremder Schlüssel folgt mit E05-05.
- [ ] **E05-05 Inbox/Outbox & Signaturen** – Signieren, Verifizieren nach RFC 9421 (Ed25519, `ring`; Entscheidung E05-01), Replay-Schutz (`created`/`expires`, Nonce), `Content-Digest`. AK: Negativtests; Gegenprobe mit `httpsig-hyper` als Dev-Abhängigkeit.
- [ ] **E05-06 Partner-Handshake** – Anfrage/Annahme/Ablehnung/Entfernen, Benachrichtigung im UI über E04-14. AK: Zustandsautomat getestet.
- [ ] **E05-07 Stammdaten-Synchronisation** – Initialer Abruf, Updates per Activity (`Update`), Konfliktregeln; an verknüpfte Partner geht nur die Partner-Sicht (`CompanyData::shared_with`, E04-06). AK: Änderungen kommen an.
- [ ] **E05-08 Belegzustellung** – `ff:Invoice` senden/empfangen inkl. PDF/XML-Anhang, Prüfsummen, Statusrückmeldungen. AK: Eingangsrechnung entsteht als Entwurf beim Empfänger. Implementierung hinter einer Transport-Schnittstelle (`DocumentTransport`, siehe E18-02), damit weitere Kanäle (Peppol) ergänzt werden können.
- [ ] **E05-09 Zustellqueue & Zuverlässigkeit** – Retry/Backoff, Idempotenz, Dead-Letter, Monitoring. AK: Ausfalltest.
- [ ] **E05-10 Sicherheit** – SSRF-Schutz, Rate-Limits, Blocklist, Größenlimits, Domain-Verifikation. AK: Security-Tests.
- [ ] **E05-11 Interoperabilität & Fallback** – Partner ohne FediFinance: E-Mail/Download-Link, mit abschaltbarem Hinweis „Rechnungen direkt empfangen mit FediFinance“ (ohne Tracking-Pixel, datensparsam); Kennzahl je Instanz: Anteil föderierter Zustellungen. AK: Fallback-Flow, Hinweis je Mandant abschaltbar. Peppol als weiterer Kanal: [E18](E18-peppol-anbindung.md).
- [ ] **E05-12 Föderations-Testumgebung** – Docker-Compose mit 2–3 Instanzen für E2E. AK: E2E in CI.
- [ ] **E05-13 Demo-Szenario Unternehmensgruppe** – Auf Basis von E05-12: Holding + zwei Tochtergesellschaften mit Beispieldaten; gegenseitige Rechnungen, Empfangsbestätigung, Eingangsrechnung als Entwurf, Zahlungsbestätigung (`ff:InvoiceStatus`). Zeigt den Kern-USP ohne fremde Partner, für Demos und Pilotkunden ([market.md](../market.md#6-positionierungsvorschlag)). AK: Ein Befehl startet das Szenario; Ablauf dokumentiert.

## Offene Fragen
decisions.md Nr. 9 (Nr. 2 mit E05-01 entschieden).
