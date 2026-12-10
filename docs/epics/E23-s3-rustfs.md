# E23 – S3-Speicher: Umstieg von SeaweedFS auf RustFS

**Phase:** 1 (vor E08-01 und E12) · **Abhängig von:** E00, E04-01 · **Status:** offen · GitHub: #177

## Ziel
SeaweedFS wird vollständig durch [RustFS](https://github.com/rustfs/rustfs) ersetzt: im Dev-Stack, in den Tests, im
Storage-Konzept und in der Betriebsplanung. Gründe:
- **Einfacher:** ein Prozess je Node statt Master, Volume-Server, Filer (mit eigenem Postgres-Metastore) und S3-Gateway.
- **Ressourcen:** ca. 25 MiB RAM je Prozess im Leerlauf statt ca. 60–85 MiB je SeaweedFS-Komponente; Zielbild mit 3 Nodes
  ca. 75–100 MiB statt ca. 1 GiB inklusive Filer-Datenbank.
- **Object Lock belegt:** Compliance-Sperre im Cluster mit drei Nodes getestet, auch gegen Root mit Bypass und bei Node-Ausfall.

Für die Anwendung ändert sich nichts: Der S3-Vertrag ist provider-neutral ([storage.md](../storage.md#2-s3-vertrag-der-anwendung)),
der SigV4-Client des Backends läuft unverändert. Eine Datenmigration entfällt, weil es noch keinen produktiven Mandanten gibt.

## Kontext / Links
[storage.md](../storage.md), [operations.md](../operations.md), [compliance.md](../compliance.md),
[decisions.md](../decisions.md) Nr. 12 und 17, E00-04, E08-01, E12, E13, E17. Vergleich (RustFS, SeaweedFS, Garage, MinIO),
Ergebnisse der Vorab-Tests vom 09.12.2026 und Schritt-für-Schritt-Anleitungen je Task stehen im Epic-Issue #177 und seinen
Sub-Issues.

**Auswahl (vorbehaltlich E23-01): RustFS** (Rust, Apache-2.0, 1.0.x).

Vorab-Tests (Docker, 3 Nodes mit je einem Laufwerk, `rustfs/rustfs:1.0.7`): 40 von 41 Prüfungen bestanden.
- Versioning, Object Lock (Compliance/Governance), Legal Hold, Standard-Retention
- Benutzer und Policy je Bucket, Mandantentrennung, eingeschränkter Archiv-Benutzer
- Lifecycle je Präfix, Presigned URLs, harte Bucket-Quota, Multipart mit Lock, Schlüsselrotation über Service-Accounts
- Ausfall eines Nodes unter Schreiblast ohne Fehler, Heal nach Rückkehr
- Branding-Tests des Backends grün, Image für amd64 und arm64
- nicht erfüllt: serverseitige Verschlüsselung nur mit KMS (wir bleiben bei Plattenverschlüsselung)

Zielbild:
- **Dev:** ein RustFS-Container, Buckets `fedifinance` (`data`) und `fedifinance-archive` (Object Lock), je Bucket ein Benutzer.
- **Provisioning als Code** in `deploy/rustfs/` (Policies, Lifecycle, idempotentes `provision-tenant.sh` mit `rc` aus dem
  RustFS-Image); genutzt von Dev und später vom Provisioner-Job (E12-07).
- **Cluster:** weiterhin ein gemeinsamer S3-Cluster im Namespace `storage` (storage.md S9), ein Pod und ein Laufwerk je Node
  (`disk2`), Erasure Coding 2+1; Installation per Upstream-Helm-Chart, Operator wird im Spike geprüft.

Grenzen:
- jung (1.0 seit 10/2026), Operator alpha (0.0.9)
- Erweiterung nur in ganzen Pools, 3 Nodes verkraften genau einen Ausfall
- Admin-API auf demselben Port wie S3 (Schutz über Zugangsdaten und NetworkPolicy)
- SSE nur mit KMS

Warum nicht die anderen:
- **SeaweedFS:** funktioniert, aber vier Komponenten plus Filer-Datenbank; Rückfalloption.
- **Garage:** kein Object Lock, kein Versioning.
- **MinIO:** AGPL, keine Community-Images mehr.
- **Ceph RGW:** zu schwer für drei kleine Nodes; Rückfalloption für große Cluster.

## Definition of Done
- `make dev` startet RustFS mit beiden Buckets (Archiv mit Object Lock), Benutzern je Bucket und Lifecycle-Regeln;
  Logo-Upload funktioniert; CI grün.
- Backend-Integrationstests laufen gegen RustFS (Testcontainers); die Image-Version ist an einer Stelle gepinnt und wird von
  Renovate gepflegt.
- storage.md, operations.md, decisions.md, compliance.md und die Epics E08/E12/E13/E17 beschreiben RustFS.
- `git grep -i seaweed` findet nur noch historische Einträge.

## Issues
- [ ] **E23-01 Spike: RustFS im Kubernetes-Betrieb prüfen** (#178) – k3d mit 3 Nodes: Helm-Chart vs. Operator (`Tenant`,
  COSI), gemeinsamer Cluster vs. je Mandant (RAM, Scanner-Last, Offboarding), Object Lock und Umgehungsversuche mit Root
  über S3/Admin-API, Lifecycle tatsächlich ablaufen lassen, Ausfall/Heal/Laufwerk leeren, Rolling Upgrade, Laufwerkslayout,
  Erweiterung per Pool, Provisioner-Rechte, Metriken, PodSecurity/NetworkPolicy. AK: Go/No-Go mit Belegen, Entscheidungen
  festgehalten, kein Umgehungsweg.
- [ ] **E23-02 Entscheidung dokumentieren** (#179) – decisions.md (Tabelle, Nr. 12, Nr. 17, Änderungsprotokoll),
  architecture.md, compliance.md, market.md, docs/README.md, AGENTS.md, Hinweis in storage.md und E00-04. AK: keine
  widersprüchlichen Aussagen.
- [ ] **E23-03 Bucket- und Benutzer-Provisioning als Code** (#180) – `deploy/rustfs/` mit Policy-Vorlagen `data`/`archive`,
  Lifecycle-Regeln, idempotentem `provision-tenant.sh` (`rc`; nur `lifecycle rule import`, nicht `rule add`),
  `check-archive.sh`, statischem Policy-Test. AK: zwei Läufe ohne Fehler und mit gleichem Ergebnis, Test grün.
- [ ] **E23-04 Dev-Stack: RustFS statt SeaweedFS** (#181) – Compose-Service `s3` mit `rustfs/rustfs`, Volume `rustfs-data`,
  Konsole 9001, `init-s3.sh` und `make dev-check-s3`, Makefile (`run` mit Data-Benutzer), `.env.example`, CI, Doku. AK:
  `make dev` zweimal fehlerfrei, Logo-Upload, CI grün, RAM dokumentiert.
- [ ] **E23-05 Backend: Tests und Konfiguration auf RustFS** (#182) – `fedifinance_infra::testing::TestS3` (Buckets per `rc`
  im Container, Archiv-Bucket für E08-01), `branding.rs`, ein Image-Pin mit Test „Compose-Tag = Test-Tag“ und Renovate-Regex,
  `config.rs`, backend.md. AK: `cargo test --workspace` und `cargo deny check` grün, kein SeaweedFS in `backend/`.
- [ ] **E23-06 Storage-Konzept umschreiben** (#183) – storage.md (S4/S7/S8/S9, §2, §4 Sicherheitsgrenze, §5 Provisioning und
  Rotation, §6 Erasure Coding, Kapazität, Plattentausch mit Heal, Quotas, §8) und operations.md. AK: nur noch historische
  SeaweedFS-Erwähnung, Aussagen belegt oder als offen markiert.
- [ ] **E23-07 Betriebsplanung: Epics auf RustFS** (#184) – E08-01, E12-01/04/07/09/10/11/15/16, E13-01/11, E17-04, Roadmap.
  AK: E12-04 trennt Belegtes (E23-01) und Hardware-Nachweis.
- [ ] **E23-08 SeaweedFS entfernen, Doku abschließen** (#185) – Restsuche, README, AGENTS.md, alle Docs, Gesamttest.
  AK: `git grep -i seaweed` nur Historie, `make check` grün.

## Offene Fragen
- Installationsweg im Cluster: Upstream-Helm-Chart oder Operator (`Tenant`-CRD mit deklarativen Buckets/Benutzern)? (E23-01)
- Gemeinsamer Cluster oder ein RustFS je Mandanten-Namespace? Standard bleibt gemeinsam (storage.md S9). (E23-01)
- Laufwerkslayout: ein Laufwerk je Node (EC 2+1) oder zwei (EC 4+2)? (E23-01, E12-01)
