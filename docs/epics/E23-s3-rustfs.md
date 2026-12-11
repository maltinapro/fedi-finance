# E23 – S3-Speicher: Umstieg von SeaweedFS auf RustFS

**Phase:** 1 (vor E08-01 und E12) · **Abhängig von:** E00, E04-01 · **Status:** offen · GitHub: #177

## Ziel
SeaweedFS wird vollständig durch [RustFS](https://github.com/rustfs/rustfs) ersetzt: im Dev-Stack, in den Tests, im
Storage-Konzept und in der Betriebsplanung. Gründe:
- **Einfacher:** ein Prozess je Node statt Master, Volume-Server, Filer (mit eigenem Postgres-Metastore) und S3-Gateway.
- **Ressourcen:** ca. 25 MiB RAM je Prozess im Leerlauf statt ca. 60–85 MiB je SeaweedFS-Komponente; Zielbild mit 3 Nodes
  ca. 75–100 MiB statt ca. 1 GiB inklusive Filer-Datenbank. Auf der geplanten Server-Hardware ([Zielhardware](#zielhardware))
  ist RAM kein Engpass mehr; das Argument ist dort zweitrangig, Einfachheit und Object Lock bleiben entscheidend.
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
  (`disk2`), Erasure Coding 2+1; Installation per Upstream-Helm-Chart, Operator wird im Spike geprüft. Nodes: voraussichtlich
  drei Dell EMC PowerEdge R640 mit nativem Linux ([Zielhardware](#zielhardware)).

Grenzen:
- jung (1.0 seit 10/2026), Operator alpha (0.0.9)
- Erweiterung nur in ganzen Pools (auf den R640: zweiter Pool aus einem freien Schacht aller drei Server), 3 Nodes verkraften
  genau einen Ausfall
- Admin-API auf demselben Port wie S3 (Schutz über Zugangsdaten und NetworkPolicy)
- SSE nur mit KMS

Warum nicht die anderen:
- **SeaweedFS:** funktioniert, aber vier Komponenten plus Filer-Datenbank; Rückfalloption.
- **Garage:** kein Object Lock, kein Versioning.
- **MinIO:** AGPL, keine Community-Images mehr.
- **Ceph RGW:** zu schwer für drei kleine Nodes; Rückfalloption für große Cluster. Auf den R640 wäre Ceph vom RAM her machbar,
  bleibt aber wegen des Betriebsaufwands Rückfall.

## Zielhardware
Stand 11.12.2026 (Tendenz des Maintainers, endgültig nach E12-14, [decisions.md](../decisions.md#offene-fragen) Nr. 16):
**keine Mac minis**, sondern **drei Dell EMC PowerEdge R640 (4×LFF, 3×LP)** mit nativem Linux (Variante B in
[operations.md](../operations.md#node-plattform)). Damit entfallen VM-Schicht, externe SSDs und arm64 im Cluster.

| Merkmal (R640, Konfiguration beim Kauf festlegen) | Folge für RustFS/Storage |
| --- | --- |
| 1U, 2 Sockel Intel Xeon Scalable (amd64), bis 24 DIMMs | Image `linux/amd64` genügt (Multi-Arch vorhanden). RAM reicht für Request 256 Mi/Limit 1 Gi (eher großzügiger, E12-11). |
| 4 Hot-Swap-Schächte 3,5″ (SATA/SAS, kein NVMe im LFF-Gehäuse) | SSDs brauchen 2,5″→3,5″-Adapter im Rahmen. Enterprise-SSDs mit Power-Loss-Protection (wichtig für PostgreSQL-fsync). Plattentausch per Hot-Swap ohne Abschalten; echte Plattenausfälle lassen sich durch Ziehen testen. |
| Controller HBA330 oder PERC (H330/H730P/H740P) | **Kein Hardware-RAID**: HBA330 oder PERC im HBA-/Non-RAID-Modus, jede SSD einzeln sichtbar (Erasure Coding und Heal von RustFS ersetzen RAID; ein RAID darunter würde Ausfälle verdecken). SMART per `smartctl` (bei PERC ggf. `-d megaraid,N`). |
| 3 PCIe-Slots Low-Profile | System auf **BOSS-S1** (2× M.2, RAID 1) in einem Slot, damit alle vier Schächte für Daten frei bleiben; ein Slot für NVMe-Adapter (falls fsync-Messung es verlangt) oder eine Low-Profile-GPU (E19), einer frei. |
| Netzwerk über rNDC (1 GbE oder 10 GbE, je nach Karte) | **10 GbE zwischen den Nodes empfohlen:** jeder Schreibvorgang geht an alle drei Nodes (EC 2+1), Heal einer vollen Platte mit 1 GbE (ca. 110 MB/s) dauert mehrere Stunden je TB (für jedes fehlende Stück werden zwei übertragen). iDRAC9 in ein getrenntes Management-Netz, nie öffentlich. |
| Redundante Netzteile, iDRAC9, TPM 2.0 (optional) | Autostart nach Stromausfall per BIOS (AC Power Recovery); Plattenverschlüsselung per LUKS mit Entsperrung über TPM 2.0 oder Clevis/Tang (Entscheidung in E12-14). |

Schachtbelegung je Server (Vorschlag, Bestätigung in E12-14):

| Schacht | Mount | Verwendung |
| --- | --- | --- |
| BOSS (M.2, RAID 1) | `/` | Betriebssystem, k3s, etcd |
| 0 | `/var/lib/fedifinance/disk1` | PostgreSQL (CloudNativePG) und übrige lokale PVs |
| 1 | `/var/lib/fedifinance/disk2` | RustFS Pool 0 (EC 2+1 über die drei Server) |
| 2 | (frei) `disk3` | Erweiterung: RustFS Pool 1, in allen drei Servern gleichzeitig bestückt (3 Laufwerke, erlaubt laut E23-01 Nr. 11) |
| 3 | (frei) | Reserve (zweite PostgreSQL-Platte oder weiterer Pool) |

Folgen für dieses Epic:
- Laufwerkslayout bleibt **ein Laufwerk je Node zum Start**; die Erweiterung braucht keinen vierten Server, sondern einen zweiten
  Pool aus Schacht 2 aller drei Server. Zu prüfen (E23-01, offen): zwei Pools mit Pods auf denselben Nodes (Chart `pools.enabled`,
  Anti-Affinity je Pool), Rebalance/Decommission auf echten Platten.
- Die offenen Punkte aus E23-01 (echtes Kubernetes mit NetworkPolicy, echte SSD-Ausfälle, Langzeitbetrieb des Scanners) laufen
  auf k3s direkt auf den drei R640 statt in k3d.
- Messwerte aus dem Docker-Cluster (eine geteilte Platte) werden auf den R640 wiederholt: Heal-Dauer, Durchsatz, RAM unter Last.

## Definition of Done
- `make dev` startet RustFS mit beiden Buckets (Archiv mit Object Lock), Benutzern je Bucket und Lifecycle-Regeln;
  Logo-Upload funktioniert; CI grün.
- Backend-Integrationstests laufen gegen RustFS (Testcontainers); die Image-Version ist an einer Stelle gepinnt und wird von
  Renovate gepflegt.
- storage.md, operations.md, decisions.md, compliance.md und die Epics E08/E12/E13/E17 beschreiben RustFS.
- `git grep -i seaweed` findet nur noch historische Einträge.

## Issues
- [~] **E23-01 Spike: RustFS im Kubernetes-Betrieb prüfen** (#178) – k3d mit 3 Nodes: Helm-Chart vs. Operator (`Tenant`,
  COSI), gemeinsamer Cluster vs. je Mandant (RAM, Scanner-Last, Offboarding), Object Lock und Umgehungsversuche mit Root
  über S3/Admin-API, Lifecycle tatsächlich ablaufen lassen, Ausfall/Heal/Laufwerk leeren, Rolling Upgrade, Laufwerkslayout,
  Erweiterung per Pool, Provisioner-Rechte, Metriken, PodSecurity/NetworkPolicy. AK: Go/No-Go mit Belegen, Entscheidungen
  festgehalten, kein Umgehungsweg.
  *Umsetzung (11.12.2026, Ergebnisse siehe [Ergebnisse E23-01](#ergebnisse-e23-01)):* Funktionstests liefen gegen einen
  3-Node-RustFS-Cluster in Docker (Chart-Einstellungen nachgebildet), weil k3d-Pod-Netzwerk in der Sandbox nicht
  funktionierte. **Offen** (Issue bleibt offen): Lauf im echten k3d-Cluster inkl. NetworkPolicy, stündliche Lifecycle-Regeln
  (erst auf `main`/1.1.0, nicht in 1.0.7), 1-Tages-Lifecycle-Ablauf, Operator/COSI praktisch, Ausfalltest 2-Laufwerke-Layout.
  Seit 11.12.2026 sollen die Hardware-Punkte (echtes Kubernetes, NetworkPolicy, SSD ziehen, zweiter Pool aus Schacht 2) auf den
  drei R640 laufen ([Zielhardware](#zielhardware)); ein k3d-Lauf ist dann nur noch Vorprüfung.
- [x] **E23-02 Entscheidung dokumentieren** (#179) – decisions.md (Tabelle, Nr. 12, Nr. 17, Änderungsprotokoll),
  architecture.md, compliance.md, market.md, docs/README.md, AGENTS.md, Hinweis in storage.md und E00-04. AK: keine
  widersprüchlichen Aussagen.
  *Umsetzung (11.12.2026):* Entscheidung „RustFS statt SeaweedFS“ in allen genannten Dokumenten eingetragen; Nr. 17 trennt
  die in E23-01 belegten Punkte von den Hardware-Nachweisen (E12-04/E12-15). storage.md trägt oben einen Hinweis, die
  Abschnitte 2–8 folgen in E23-06.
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

## Ergebnisse E23-01
Kennzeichnung: **gemessen** = Docker-3-Node-Cluster (Image `rustfs/rustfs:1.0.7`, `--read-only`, UID 10001, `--cap-drop ALL`,
Limit 512 MiB, Chart-Umgebung), **Doku** = nach Doku/Quelltext, **offen** = nicht ausgeführt. Alle Messwerte stammen von
einem einzelnen Host mit einer Platte und sind nur Größenordnungen.

| # | Punkt | Ergebnis |
| --- | --- | --- |
| 1 | Testumgebung | k3d (v5.9.0, `rancher/k3s:v1.35.5-k3s1`) ließ sich in der Sandbox nicht betreiben (Pods erreichen weder Node-IP noch Service-VIP) → **offen**. Ersatz: Docker-Cluster. Image 1.0.7 ist aktuell (1.0.8 existiert nicht); `rc` 0.1.38 im Image. `helm template`/`helm lint` des Charts (Tag 1.0.7) mit den Werten unten laufen fehlerfrei. |
| 2 | Installationsweg | **Entscheidung: Upstream-Helm-Chart, gepinnt auf die Image-Version** (`helm/rustfs` aus dem Tag; der OCI-Chart war aus der Sandbox nicht erreichbar). Werte: `mode.distributed.enabled`, `replicaCount: 3`, `secret.existingSecret` (Schlüssel `RUSTFS_ACCESS_KEY`/`RUSTFS_SECRET_KEY`), `config.rustfs.console_enable: "false"`, `obs_log_directory: ""` (Logs auf stdout), `ingress.enabled: false` (Standard ist an!), `pdb.create: true`, Requests/Limits siehe 3. Das Chart rendert Pflicht-Anti-Affinity je Hostname, Probes `/health` (live) und `/health/ready`, `readOnlyRootFilesystem`, `runAsNonRoot`, Capabilities `drop: ALL` (PodSecurity `restricted` passt; `seccompProfile: RuntimeDefault` per `podSecurityContext` ergänzen). Operator 0.0.9 (CRD `Tenant`, deklarative Buckets/Benutzer/Policies mit Object Lock; COSI-Treiber nur `v1alpha1`, Secret-Format `BucketInfo` passt nicht zum S3-Vertrag, braucht Admin-Zugang) laut README „under active development“ → **Doku**; neu bewerten ab Beta. |
| 3 | Gemeinsam vs. je Mandant | **Entscheidung: gemeinsamer Cluster (Namespace `storage`)**. Gemessen: RAM im Leerlauf 26–108 MiB je Pod; 16 Threads × 200 KiB (83 Obj/s) Spitze 186 MiB; 16 × 5 MiB (~129 MiB/s) ~109–124 MiB; 64 Threads × 5 MiB bis 393 MiB, danach 134–252 MiB; kein OOM bei Limit 512 MiB. **Empfehlung: Request ≥256 Mi, Limit ≥1 Gi** (64 Mi zu knapp, Speicher bleibt nach Last hoch). 10 Single-Node-Instanzen im Leerlauf: ~21 MiB je Instanz, 0,35 % CPU gesamt, keine Schreib-I/O in 30 s (kurze Messung) → RAM/CPU sprechen nicht gegen je-Mandant, aber: ein Laufwerk hat keine Parität/Selbstheilung/Node-Redundanz, N× Upgrades und Root-Zugänge, Archiv-Bucket muss den Mandanten-Namespace überleben (S6). |
| 4 | Object Lock | **gemessen:** COMPLIANCE-Objekt: Version löschen (auch mit Bypass), Retention verkürzen (auch mit Bypass), Moduswechsel auf GOVERNANCE, Versioning aussetzen (`InvalidBucketState`) → alle abgelehnt. Nach Laufwerk leeren + Heal + Rolling Restart weiterhin gesperrt (verify ALL OK). |
| 5 | Umgehung mit Root | **gemessen:** `rc bucket remove --force` löscht nur den Delete-Marker, gesperrte Version „Access Denied“, Bucket bleibt; Bucket löschen → `BucketNotEmpty`; DELETE `?force-delete=true`/`?forceDelete=true` → 409 `BucketNotEmpty`; Löschen ohne Version-ID erzeugt nur einen Delete-Marker. Lifecycle-Regel (`--expiry-days 1 --noncurrent-expiry-days 1`) lässt sich anlegen; dass gesperrte Objekte nicht ablaufen, belegen Unit-Tests im Quelltext (`existing_object_lifecycle_skips_current_expiration_for_explicit_retention`, `…_for_bucket_default_retention`) und die Scanner-Metrik `scanner_expiry_blocked` (**Doku**; Ablauf nach 1 Tag **offen**). Stündliche Regeln: erst auf `main` (1.1.0), 1.0.7 antwortet HTTP 426 → **offen**. Decommission eines Pools: 300 Stichproben-Objekte danach inhaltlich korrekt, COMPLIANCE erhalten, Root-Löschen mit Bypass abgelehnt (**gemessen**; Abschluss der Decommission nicht abgewartet). **Kein Umgehungsweg gefunden.** |
| 6 | Provisioner statt Root | **gemessen:** Funktionieren ohne Löschrechte: `s3:CreateBucket`, `s3:PutBucketVersioning`, `s3:PutBucketObjectLockConfiguration`, `s3:PutBucketLifecycle`, `s3:PutBucketPolicy`, `admin:CreateUser`, `admin:CreatePolicy`, `admin:SetBucketQuota`, `admin:CreateServiceAccount`. Hinweise: AWS-Namen `s3:Put/GetLifecycleConfiguration` sind in RustFS ungültig (`s3:PutBucketLifecycle`/`s3:GetBucketLifecycle`); `s3:`- und `admin:`-Aktionen nicht in einem Statement mischen (Admin-Statement ohne `Resource`). **Rechteausweitung:** `admin:AttachUserOrGroupPolicy` erlaubt, sich selbst `consoleAdmin` zuzuweisen (bestätigt) und ersetzt vorhandene Policies → **nicht vergeben**. Stattdessen Mandanten-Benutzer per Bucket-Policy (`s3:PutBucketPolicy`): `Principal` ist der reine Access-Key-Name (`{"AWS":["tenant-b-app"]}`, ARN-Formen greifen nicht); Schreiben mit Lock-Headern braucht zusätzlich `s3:PutObjectRetention`; ohne `s3:ListBucketVersions`/`s3:DeleteObjectVersion` keine Versionsliste/Löschung. Mit dieser Policy (v2) ist die Eskalation abgelehnt. Root kann COMPLIANCE ebenfalls nicht umgehen, Vertraulichkeit/`data` wären bei Eskalation aber betroffen. Quota per `rc quota` nicht abschließend geprüft. |
| 7 | Lifecycle ablaufen lassen | **offen** (stündliche Regel nicht in 1.0.7, Standardregel mind. 1 Tag). Folge: `tmp/` im Bucket `data` erst mit ≥1 Tag Frist oder per App-Job aufräumen, bis stündliche Regeln veröffentlicht sind. |
| 8 | Ausfall und Reparatur | **gemessen:** a) Node während 200 PUTs mit COMPLIANCE gestoppt → 200/200 erfolgreich; 1–2 laufende Requests bekamen Verbindungsfehler/503 → **Client-/LB-Retries nötig**. b) Laufwerk leeren + Neustart: Auto-Heal in ~20 s (~0,55 GiB in ~22 s auf geteilter Platte); `rc admin heal start`: 430 gescannt, 430 geheilt, 0 Fehler; Lesen nur mit geheiltem Node + einem weiteren: 678/678 korrekt und gesperrt. c) 2 von 3 Nodes weg: PUT/GET/LIST `ServiceUnavailable` nach ~10 s, `/health/ready` 503 (`/health/live` 200); nach Rückkehr alles lesbar. |
| 9 | Rolling Upgrade | **gemessen** 1.0.6 → 1.0.7 unter Last (9000 PUTs mit COMPLIANCE, 4 Threads, 168 s): 0 Endfehler (1 Verbindungsfehler + 5× 503 per Retry aufgefangen), 9000/9000 korrekt und gesperrt. Vorgehen laut `rolling-restart.md`: Pod neu starten, auf `/health/ready` 200 warten, dann bis `details.storage.unavailableDrives` der Nachbarn leer ist; Version-Floor-Gates währenddessen aus; Clients mit Backoff+Jitter. Ein Pod war nach ~7–8 s bereit. |
| 10 | Laufwerkslayout | 1 Laufwerk/Node: 3 Laufwerke, EC 2+1 (Parität 1, **gemessen**), 66,7 % nutzbar, übersteht 1 Node/Laufwerk; 2 Nodes weg → 503 (gemessen). 2 Laufwerke/Node: 6 Laufwerke, Standardparität **3 (EC 3+3, gemessen via `rc admin info cluster`)**, 50 % nutzbar; mit `RUSTFS_STORAGE_CLASS_STANDARD=EC:2` EC 4+2, 66,7 % (**Doku**). Ausfallverhalten des 6-Laufwerke-Layouts **offen**. **Empfehlung: 1 Laufwerk je Node (`disk2`), 3 Nodes**; zweites Laufwerk nur bei Bedarf an Kapazität/Plattenausfall-Toleranz je Node. |
| 11 | Erweiterung | **gemessen:** Ein Ein-Laufwerk-Pool kann nicht ergänzt werden (Start `FATAL`: „each pool must expand to at least 2 drive endpoints … a single-drive pool cannot be added to a multi-pool deployment“). **„4. Node als zweiter Pool“ funktioniert daher nicht;** ein neuer Pool braucht ≥2 Laufwerke (empfohlen ≥3 Nodes). Zweiter 3-Node-Pool per `RUSTFS_VOLUMES="poolA poolB"` (Chart: `pools.enabled`, append-only, rendert zweiten StatefulSet `rustfs-pool1`) behielt alle 9000 Objekte. `rc admin rebalance start` läuft, auf einer Platte aber nicht aussagekräftig. `rc admin decommission start ff "<Pool-Kommandozeile>"` (numerische ID mit `--by-id`) bewegte ~10 Obj/s (200 KiB), 0 Fehler. |
| 12 | Betrieb | 1.0.7 hat **keinen Prometheus-Scrape-Endpunkt** (`/metrics` u. a. → 404/403); Metriken per **OTLP-Push** an einen OpenTelemetry Collector → Prometheus (`rustfs_cluster_*`, `rustfs_system_drive_*`, `rustfs_node_disk_*`, Cluster-Label über `OTEL_RESOURCE_ATTRIBUTES=rustfs.cluster.id=…`; **Doku**). Für Probes nutzbar: `/health/ready` (JSON mit `unavailableDrives`, `readQuorum`, `writeQuorum`), signierte Admin-API `/rustfs/admin/v3/info`, `/rustfs/admin/v3/datausageinfo`. Logs: JSON auf stdout mit `obs_log_directory: ""`. PodSecurity `restricted`: gemessen mit `--read-only` + tmpfs `/tmp` (ohne `/logs`-Volume). NetworkPolicy (Vorschlag: 9000 nur von Mandanten-Backends, Provisioner und RustFS-Pods untereinander; 9001 zu) und internes TLS **offen** (kein Kubernetes). Das Chart enthält weder NetworkPolicy noch ServiceMonitor. |
| 13 | Lizenzen | Image und Quelltext Apache-2.0; Helm-Chart (gleiches Repo) Apache-2.0; Operator 0.0.9 Apache-2.0; `rc` `MIT OR Apache-2.0`. Multi-Arch bereits belegt. |
| 14 | Go/No-Go | siehe unten. |

### Go/No-Go
**Go (bedingt).** Kein Weg gefunden, COMPLIANCE-gesperrte Objekte vor Fristende über S3 oder Admin-API (auch als Root) zu entfernen; Ausfall, Heal und Rolling Upgrade verliefen ohne Datenverlust und ohne Fehler bei Retries. Bedingungen/Einschränkungen: Bestätigung im echten Kubernetes (k3d/Hardware, NetworkPolicy), stündliche Lifecycle-Regeln erst ab 1.1.0, Metriken nur per OTLP, Operator noch Alpha.

### Entscheidungen
- Installation per Upstream-Helm-Chart (Version = Image-Version gepinnt); Operator bei Beta neu bewerten.
- Gemeinsamer Cluster im Namespace `storage`.
- Laufwerkslayout: 1 Laufwerk je Node, 3 Nodes (EC 2+1); Erweiterung nur mit Pools aus ≥2 Laufwerken.
- Provisioner-Policy ohne `admin:AttachUserOrGroupPolicy`, ohne `s3:DeleteObjectVersion`/`s3:BypassGovernanceRetention`; Mandantenzugriff per Bucket-Policy (reiner Access-Key als `Principal`, `s3:PutObjectRetention`).
- Ressourcen: Request ≥256 Mi, Limit ≥1 Gi; PDB `maxUnavailable: 1`; Clients mit Retries.

### Folgen für die Folge-Issues
- E23-03: Policy-Vorlagen nach obigen Hinweisen (Aktionsnamen, getrennte Statements); Object-Lock-Test (Create/Delete/Shorten/Mode/Versioning) als Skript nach `deploy/rustfs/`.
- E23-06/E12: Monitoring über OTel Collector statt Scrape; Hinweis zu `tmp/`-Aufräumen (kein stündlicher Lifecycle in 1.0.7); Pool-Erweiterung braucht ≥2 Laufwerke.
- E12-01: Hardware-Nachweis (k3s auf den drei R640, Ausfalltest mit gezogener SSD, zweiter Pool) bleibt offen.

## Offene Fragen
- Installationsweg im Cluster: Upstream-Helm-Chart oder Operator (`Tenant`-CRD mit deklarativen Buckets/Benutzern)? (E23-01, **entschieden: Helm-Chart**, Operator ab Beta neu bewerten)
- Gemeinsamer Cluster oder ein RustFS je Mandanten-Namespace? Standard bleibt gemeinsam (storage.md S9). (E23-01, **entschieden: gemeinsam**)
- Laufwerkslayout: ein Laufwerk je Node (EC 2+1) oder zwei (EC 4+2)? (E23-01, E12-01; **Empfehlung: eines**, Erweiterung als zweiter Pool aus Schacht 2 der R640; Hardware-Nachweis offen)
- Hardware-Konfiguration der R640 (Controller im HBA-Modus, BOSS-Boot, 10 GbE, SSD-Typ/-Größe, RAM): Entscheidung in E12-14 ([Zielhardware](#zielhardware)).
