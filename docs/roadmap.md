# Roadmap

Status: `offen` · `in Arbeit` · `fertig`. Nach jedem abgeschlossenen Epic/Issue hier und in der Epic-Datei aktualisieren.

GitHub-Issues werden **phasenweise** angelegt (Epic-Issue + Sub-Issues je Task, Labels `epic`/`task`/`phase-N`).
Angelegt: Phase 0 (E00 #2, E01 #11, E02 #22, E03 #32 inkl. E03-10 #44); Phase 1 (E04 #80, E05 #95, E06 #109, E07 #123, E08 #138, Tasks jeweils als Sub-Issues; E07-14 #137 bereits geschlossen); vorab Rechtsprüfung der Pflichtangaben #45 (`phase-1`); E22 #159 (Umstieg Keycloak → Rauthy, Sub-Issues #160–#172, `phase-1`); E23 #177 (Umstieg SeaweedFS → RustFS, Sub-Issues #178–#185, `phase-1`).
Upstream-Anforderungen an PDFCraft (E07-14, erledigt): maltinapro/pdfcraft#214–#224, upstream umgesetzt und mit PDFCraft `v0.34.0` released, siehe [pdfcraft.md](pdfcraft.md#7-anforderungen-an-pdfcraft-upstream). Phasen 2–4 folgen, sobald die vorherige Phase abgeschlossen ist.

## Grundlagen aus PDFCraft

[PDFCraft](https://github.com/maltinapro/pdfcraft) (geprüft 11/2026) kann bereits Rechnungen, Gutschriften, Angebote,
Auftragsbestätigungen, Lieferscheine und Briefe in drei PDF-Designs als PDF/A-3b mit ZUGFeRD/XRechnung erzeugen und
hat ein Material-Design-3-Frontend mit Papier-Editor – speichert aber nichts. FediFinance ruft PDFCraft per REST auf,
speichert Belege und PDFs und übernimmt Gestaltung und Editor. Details: [pdfcraft.md](pdfcraft.md), [design.md](design.md).

## Phasen

- **Phase 0 – Fundament**: E00, E01, E02, E03
- **Phase 1 – MVP (Rechnungen föderiert versenden)**: E04, E05, E06, E07, E08, E22, E23
- **Phase 2 – Produktreife**: E09, E10, E11, E12, E13, E17, E18, E20, E21
- **Phase 3 – KI**: E14, E15, E16
- **Phase 4 – Skalierung (GPU)**: E19

## Epics

| Epic | Titel | Phase | Abhängig von | Status |
| --- | --- | --- | --- | --- |
| [E00](epics/E00-projekt-fundament.md) | Projekt-Fundament | 0 | – | fertig |
| [E01](epics/E01-backend-grundgeruest.md) | Rust-Backend-Grundgerüst | 0 | E00 | fertig |
| [E02](epics/E02-identity-rollen.md) | Identity, Login, SSO, Rollen & Rechte | 0 | E01 | fertig (Test mit echtem Drittanbieter offen) |
| [E03](epics/E03-frontend.md) | Frontend-Grundgerüst (Material Design 3 aus PDFCraft) | 0 | E00, E02 | fertig (offen: Umstieg auf das Design-Paket, Mandantenlogo/Badge) |
| [E04](epics/E04-stammdaten-partner.md) | Stammdaten & Geschäftspartner | 1 | E01, E02, E03 | umgesetzt (Partner per Domain mit E04-04): Unternehmen mit Logo/Unterschrift, Einrichtungsassistent, Partner, Artikel, Versionierung, Sichtbarkeitsfilter, Import/Export, USt-IdNr.-Prüfung, Benachrichtigungen |
| [E05](epics/E05-foederation-activitypub.md) | Föderation mit ActivityPub | 1 | E04 | umgesetzt: E05-01 entschieden (Eigenbau, RFC 9421/Ed25519), E05-02 Vokabular `ns/v1` spezifiziert ([vocabulary.md](vocabulary.md)), E05-03 Discovery (WebFinger, NodeInfo, Actor, Client mit Cache; [federation.md](federation.md#discovery-e05-03)), E05-04 Schlüsselverwaltung (Ed25519, verschlüsselte Ablage, Rotation; [federation.md](federation.md#schlüsselverwaltung-e05-04)), E05-05 Signaturen (RFC 9421), Inbox und Outbox ([federation.md](federation.md#signaturen-inbox--outbox-e05-05)), E05-06 Partner-Handshake (Zustandsautomat, `/api/v1/federation/links`, Benachrichtigungen; [federation.md](federation.md#partner-handshake-e05-06)), E05-07 Stammdaten-Synchronisation (signierter Actor-Abruf, `Update`, Konfliktregeln; [federation.md](federation.md#stammdaten-synchronisation-e05-07)), E05-08 Belegzustellung (`ff:Invoice` mit PDF/XML als Entwurf beim Empfänger, Statusmeldungen, `DocumentTransport`; [federation.md](federation.md#belegzustellung-e05-08)), E05-09 Zustellqueue (Retry/Backoff, Idempotenz, Dead-Letter, Monitoring; [federation.md](federation.md#zustellqueue-e05-09)), E05-10 Sicherheit (SSRF-Schutz, Blocklist, Rate-Limits, Größenlimits; [federation.md](federation.md#sicherheit-e05-10)), E05-11 E-Mail/Download-Fallback ([federation.md](federation.md#e-mail-download-fallback-e05-11)), E05-12 Föderations-Testumgebung (drei Instanzen, E2E in CI; [federation.md](federation.md#föderations-testumgebung-e05-12)), E05-13 Demo-Szenario Unternehmensgruppe (`make dev-demo`: Holding + zwei Töchter, gegenseitige Rechnungen, Empfangsbestätigung, Zahlungsbestätigung; [federation.md](federation.md#demo-szenario-unternehmensgruppe-e05-13)), E05-14 UI für Partner-Verknüpfungen (Tab *Verknüpfungen*: annehmen/ablehnen/beenden, Partneransicht mit Abgleich; [frontend.md](frontend.md#stammdaten-e04-12-e04-13)) |
| [E06](epics/E06-buchhaltungskern.md) | Buchhaltungskern & Rechnungen | 1 | E04 | in Arbeit (E06-01, E06-02 fertig) |
| [E07](epics/E07-pdf-e-rechnung.md) | Belege & PDF-Erzeugung mit PDFCraft, E-Rechnung | 1 | E01, E03 (Anbindung); E04, E06 (übrige) | offen |
| [E08](epics/E08-gobd-archiv.md) | GoBD, Dokumentenarchiv & Aufbewahrung | 1 | E06, E07 | offen |
| [E09](epics/E09-rechtsformen-prozesse.md) | Rechtsformen & Buchhaltungsprozesse | 2 | E06, E08 | offen |
| [E10](epics/E10-bankanbindung.md) | Bankanbindung | 2 | E06 | offen |
| [E11](epics/E11-datenschutz.md) | Datenschutz (DSGVO) | 2 | E01, E08 | offen |
| [E12](epics/E12-mandanten-infrastruktur.md) | Mandanten-Infrastruktur (Kubernetes/Helm) | 2 | E01, E03 | offen |
| [E13](epics/E13-backup-export.md) | Backup, Restore & Datenexport | 2 | E08, E12 | offen |
| [E14](epics/E14-ki-plattform.md) | KI-Plattform & Datensilo (RAG) | 3 | E08, E12 | offen |
| [E15](epics/E15-ki-assistent.md) | KI-Assistent in der Anwendung | 3 | E14, E03 | offen |
| [E16](epics/E16-ki-lernen.md) | KI-Personalisierung & kontinuierliches Lernen | 3 | E15 | offen |
| [E17](epics/E17-betrieb-sicherheit.md) | Observability, Sicherheit & Betrieb | 2 | E12 | offen |
| [E18](epics/E18-peppol-anbindung.md) | Peppol-Anbindung (optionaler Transportweg neben ActivityPub) | 2 | E05, E07, E08, E12 | offen |
| [E19](epics/E19-gpu-betrieb.md) | GPU-Betrieb (Ampere) | 4 | E14, E16 | offen |
| [E20](epics/E20-steuerberatung-umstieg.md) | Steuerberatung & Umstieg (DATEV-Export, Migration) | 2 | E04, E06, E08 | offen |
| [E21](epics/E21-elster-anbindung.md) | ELSTER-Anbindung (ERiC) | 2 | E06, E08, E09, E12 | offen |
| [E22](epics/E22-identity-rauthy.md) | Identity-Provider je Mandant: Umstieg von Keycloak auf Rauthy | 1 | E02, E03 | fertig (Test gegen echten Drittanbieter offen, siehe [identity.md](identity.md#10-offen)) |
| [E23](epics/E23-s3-rustfs.md) | S3-Speicher: Umstieg von SeaweedFS auf RustFS | 1 | E00, E04-01 | fertig (Hardware-Nachweise und weitere Reste des Spikes E23-01 in E12-04/E12-15) |

(E18 ist seit 11/2026 die Peppol-Anbindung, E20 seit 24.11.2026 Steuerberatung & Umstieg, E21 ELSTER-Anbindung ([elster.md](elster.md)), E22 seit 09.12.2026 der Umstieg auf Rauthy, E23 seit 10.12.2026 der Umstieg auf RustFS; E24 ff. sind frei für spätere Epics, z. B. Mobile, Reporting; Konzept: [peppol.md](peppol.md).)

## Ausrichtung aus der Marktanalyse

Laut [market.md](market.md) ist der Kern-USP der direkte Belegkreislauf zwischen Buchhaltungen (Föderation, E04/E05);
E-Rechnung, GoBD und DATEV-Export sind Pflicht, aber kein Unterscheidungsmerkmal. Daraus folgen (24.11.2026):

- DATEV-Export ist Pflicht und mit dem Umstieg aus anderen Programmen ein eigenes Epic (E20, vor dem ersten echten Kunden).
- Vokabular früh als offene Spezifikation (E05-02), Einladungshinweis im E-Mail-Fallback (E05-11),
  Demo-Szenario Unternehmensgruppe (E05-13), gehostetes Angebot (E12-13).
- ELSTER wird direkt über ERiC angebunden (E21, decisions.md Nr. 4).
- Offen: Primärzielgruppe (decisions.md Nr. 15) und Lizenz (Nr. 8).

## Empfohlene Reihenfolge für Sessions

1. E00 → E01 → E02 → E03 (lauffähiges Skelett mit Login; E03 übernimmt das Design-System aus PDFCraft)
2. E07-01…03 und E07-05 (PDFCraft-Anbindung, Client, Erscheinungsbild, Vorschau) parallel zu E04, da PDFCraft bereits fertig ist;
   E07-14 (Anforderungen an PDFCraft) früh anlegen, damit R1/R2/R8 rechtzeitig umgesetzt werden können
3. E04 → E06 → übrige E07 → E08 (Rechnung im Belegeditor erstellen, freigeben, PDF archivieren); E23 (RustFS statt SeaweedFS, fertig) vor E08-01,
   damit Archiv-Bucket und Object-Lock-Tests gleich gegen RustFS entstehen
4. E05 (Föderation) parallel/danach, sobald E04 steht; mit E05-13 (Demo Unternehmensgruppe) als erstem Vorzeigeszenario
5. E22 (Rauthy je Mandant) vor E12, damit Deployment und Backup gleich auf den neuen IdP aufsetzen
6. E12 + E13 (Deployment inkl. PDFCraft-Betrieb E12-12, Backup) und E20 (DATEV-Export, Umstieg) vor dem ersten echten Kunden; E23 kommt vorher: E12/E13/E17 beschreiben RustFS als Cluster je Mandanten-Namespace, nicht mehr SeaweedFS
7. E09, E10, E11, E17, E18 (Peppol, nach E05/E07/E08/E12), E21 (ELSTER, mit bzw. nach E09-05; Hersteller-ID früh beantragen, E21-01)
8. E14 → E15 → E16, später E19
