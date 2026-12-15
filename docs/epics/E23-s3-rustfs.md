# E23 – S3-Speicher: Umstieg von SeaweedFS auf RustFS

**Phase:** 1 (vor E08-01 und E12) · **Abhängig von:** E00, E04-01 · **Status:** fertig (Hardware-Nachweise in E12-04/E12-15) · GitHub: #177

## Ziel
SeaweedFS wird vollständig durch [RustFS](https://github.com/rustfs/rustfs) ersetzt: im Dev-Stack, in den Tests, im
Storage-Konzept und in der Betriebsplanung. Gründe:
- **Einfacher:** ein Prozess je Node statt Master, Volume-Server, Filer (mit eigenem Postgres-Metastore) und S3-Gateway.
- **Ressourcen:** ca. 25 MiB RAM je Prozess im Leerlauf statt ca. 60–85 MiB je SeaweedFS-Komponente; Zielbild mit 3 Nodes
  ca. 75–100 MiB statt ca. 1 GiB inklusive Filer-Datenbank. Erst das macht **einen S3-Cluster je Mandant** tragbar
  ([Topologie](#topologie-ein-rustfs-cluster-je-mandant)); mit SeaweedFS wären es ca. 1 GiB je Mandant.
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
  RustFS-Image); genutzt von Dev und später vom Provisioning-Job im Mandanten-Namespace (E12-07).
- **Cluster:** **ein eigener RustFS-Cluster je Mandanten-Namespace** (Entscheidung des Maintainers 12.12.2026, ersetzt den
  gemeinsamen Cluster im Namespace `storage`), damit jeder Mandant einzeln aktualisiert werden kann: drei Pods je Mandant (einer
  je Node), je Pod ein Laufwerk (lokales PV auf `disk2`), Erasure Coding 2+1; Teil des Mandanten-Releases. Details:
  [Topologie](#topologie-ein-rustfs-cluster-je-mandant). Nodes: voraussichtlich drei Dell PowerEdge R3x0 (1 Sockel, 8×2,5″) mit nativem Linux
  ([Zielhardware](#zielhardware)).

Grenzen:
- jung (1.0 seit 10/2026), Operator alpha (0.0.9)
- Erweiterung nur in ganzen Pools (je Mandant, drei Laufwerke auf drei Nodes; bei mehr als drei Nodes auch auf anderen Servern),
  3 Nodes verkraften genau einen Ausfall
- Admin-API auf demselben Port wie S3 (Schutz über Zugangsdaten und NetworkPolicy)
- SSE nur mit KMS

Warum nicht die anderen:
- **SeaweedFS:** funktioniert, aber vier Komponenten plus Filer-Datenbank; Rückfalloption.
- **Garage:** kein Object Lock, kein Versioning.
- **MinIO:** AGPL, keine Community-Images mehr.
- **Ceph RGW:** zu schwer für drei kleine Nodes; Rückfalloption für große Cluster. Auf den 1-Sockel-Servern mit begrenztem RAM
  erst recht nicht der Standard.

## Zielhardware
Stand 12.12.2026 (Tendenz des Maintainers, endgültig nach E12-14, [decisions.md](../decisions.md#offene-fragen) Nr. 16):
**keine Mac minis**, sondern stromsparende **1-HE-Server Dell PowerEdge R350 (bzw. R360/R340) mit einem CPU-Sockel und 8×2,5″ SFF**
(R350/R360 wegen 128 GB RAM), gebraucht gekauft; **Start mit drei Servern, danach weitere gleichartige Server** ([Wachstum](../operations.md#wachstum-weitere-nodes)) mit nativem Linux (Variante B in [operations.md](../operations.md#node-plattform)); das ersetzt
die am 11.12.2026 genannten R640 (2 Sockel, 4×3,5″ LFF). Damit entfallen VM-Schicht, externe SSDs und arm64 im Cluster.

| Merkmal (laut Dell-Datenblatt, beim Kauf prüfen) | Folge für RustFS/Storage |
| --- | --- |
| 1HE, 1 Sockel Intel Xeon E (max. 8 Kerne), 4 UDIMM-Steckplätze: R340 max. 64 GB, R350/R360 max. 128 GB | Image `linux/amd64` genügt (Multi-Arch vorhanden). **RAM ist die knappste Ressource**, weil jeder Mandant eigene RustFS-, PostgreSQL- und Rauthy-Pods hat: RustFS je Mandant 3 Pods (Ruhe ca. 25 MiB, Request nach Profil, E12-11); RAM voll ausbauen, Auslastung unter ca. 2/3 planen (bei Ausfall eines Nodes). |
| 8 Hot-Swap-Schächte 2,5″ SFF (SATA/SAS) | SSDs direkt ohne Adapter; Enterprise-SSDs mit Power-Loss-Protection (PostgreSQL-fsync). Genug Schächte für System-Spiegel, getrennte Platten für PostgreSQL und S3 und spätere Erweiterung ohne vierten Server. Plattentausch per Hot-Swap; echte Plattenausfälle lassen sich durch Ziehen testen. |
| Controller HBA330 (R340) bzw. HBA355i (R350/R360) oder PERC | **Kein Hardware-RAID** für Daten: HBA bzw. PERC im HBA-/Non-RAID-Modus, jede SSD einzeln sichtbar (Erasure Coding und Heal von RustFS ersetzen RAID; ein RAID darunter würde Ausfälle verdecken); kein Chipsatz-RAID S140/S150. SMART per `smartctl` (bei PERC ggf. `-d megaraid,N`). |
| 2 PCIe-Slots | Ein Slot für eine **10-GbE-Karte**; System auf zwei Schächten mit mdadm-RAID 1 statt BOSS, damit der zweite Slot frei bleibt. Keine GPU in diesen Servern (E19). |
| 2× 1 GbE onboard | Für Management/Uplink; **10 GbE zwischen den Nodes empfohlen:** jeder Schreibvorgang geht an alle drei Nodes (EC 2+1), Heal einer vollen Platte mit 1 GbE (ca. 110 MB/s) dauert mehrere Stunden je TB (für jedes fehlende Stück werden zwei übertragen), und nach einem Plattentausch heilen alle Mandanten gleichzeitig. iDRAC9 in ein getrenntes Management-Netz, nie öffentlich. |
| Optional redundante Netzteile, iDRAC9, TPM 2.0 | Redundante Netzteile bestellen. Autostart nach Stromausfall per BIOS (AC Power Recovery); Plattenverschlüsselung per LUKS mit Entsperrung über TPM 2.0 oder Clevis/Tang (Entscheidung in E12-14). |

Schachtbelegung je Server (Vorschlag, Bestätigung in E12-14):

| Schacht | Mount | Verwendung |
| --- | --- | --- |
| 0, 1 | `/` (mdadm RAID 1) | Betriebssystem, k3s, etcd (kleine SSDs genügen) |
| 2 | `/var/lib/fedifinance/disk1` | PostgreSQL (CloudNativePG) aller Mandanten und übrige lokale PVs |
| 3 | `/var/lib/fedifinance/disk2` | RustFS-Laufwerke **aller Mandanten** (je Mandant ein Verzeichnis/PV je Server, StorageClass `fedifinance-s3-disk2`) |
| 4 | (frei) `disk3` | Erweiterung S3: in allen drei Servern gleichzeitig bestückt; neue Mandanten (StorageClass `fedifinance-s3-disk3`) oder ein zweiter Pool großer Mandanten (3 Laufwerke, erlaubt laut E23-01 Nr. 11) |
| 5 | (frei) | Erweiterung PostgreSQL (zweite Platte, neue Mandanten-Datenbanken) |
| 6, 7 | (frei) | Reserve für weitere S3-/PostgreSQL-Platten |

Folgen für dieses Epic:
- Laufwerkslayout bleibt **ein Laufwerk je Node und Mandant zum Start**. Zwei Wege zu mehr Platz: freie Schächte der vorhandenen
  Server oder weitere Server; neue Mandanten-Cluster belegen dann drei beliebige Nodes (Anti-Affinity), bestehende bleiben,
  wo sie sind. Zu prüfen (offen): zweiter Pool eines Mandanten mit Pods auf denselben Nodes (Chart `pools.enabled`,
  Anti-Affinity je Pool), Rebalance/Decommission auf echten Platten.
- Die offenen Punkte aus E23-01 (echtes Kubernetes mit NetworkPolicy, echte SSD-Ausfälle, Langzeitbetrieb des Scanners) laufen
  auf k3s direkt auf den drei Dell-Servern statt in k3d.
- Messwerte aus dem Docker-Cluster (eine geteilte Platte) werden auf den Dell-Servern wiederholt: Heal-Dauer, Durchsatz, RAM
  unter Last; daraus folgt, wie viele Mandanten je Server-RAM passen (E12-11).

## Topologie: ein RustFS-Cluster je Mandant
Entscheidung des Maintainers (12.12.2026): Jeder Mandanten-Namespace `tenant-<id>` betreibt **seinen eigenen RustFS-Cluster**,
wie schon seinen eigenen PostgreSQL-Cluster (CloudNativePG, E12-03) und seinen eigenen Rauthy (E22). Ziel: **Updates je Mandant
nacheinander** (Canary-Mandanten zuerst, E12-08), Ausfall oder Fehlbedienung trifft nur einen Mandanten, Root-Zugang und Admin-API
gelten nur für die Daten dieses Mandanten. Das ersetzt die Entscheidung „gemeinsamer Cluster im Namespace `storage`“ aus E23-01
(Punkt 3); die Messwerte dort bleiben gültig und stützen die neue Variante (Ruhe ca. 21–26 MiB je Instanz, 10 Instanzen
0,35 % CPU).

| Thema | Festlegung (je Mandant) |
| --- | --- |
| Pods und Laufwerke | StatefulSet `s3` mit **3 Repliken**, Pflicht-Anti-Affinity je Hostname (ein Pod je Server), je Pod ein PV; Erasure Coding 2+1 (66,7 % nutzbar), übersteht den Ausfall eines Nodes oder einer Platte. Kein Single-Node-RustFS (hätte keine Parität, kein Heal). |
| Platten | Alle Mandanten teilen sich die physische Platte `disk2` je Server; jeder Mandant hat darauf ein eigenes Verzeichnis (lokales PV, StorageClass `fedifinance-s3-disk2` per `local-path-provisioner`, `volumeBindingMode: WaitForFirstConsumer`, **`reclaimPolicy: Retain`**, damit das Löschen eines Namespace keine Archivdaten vernichtet). Zu prüfen: ob RustFS ein Verzeichnis auf einer geteilten Platte als Laufwerk akzeptiert (Docker-Test lief so) und wie es freien Platz meldet (alle Mandanten sehen dieselbe Platte). |
| Kapazität/Quota | Lokale PVs setzen keine Größe durch: je Mandant Bucket-Quota in RustFS (`admin:SetBucketQuota`) plus Füllstandsalarm je Platte und je Mandant (E17-04); XFS-Projekt-Quota je PV als Option (E12-04). |
| Installation und Version | Teil des Mandanten-Releases `deploy/helm/fedifinance` (`rustfs.enabled`, Standard `true`), Upstream-Chart als gepinnte Abhängigkeit (Fallback: eigene Templates wie Rauthy, E12-17); **Image-Tag je Mandant überschreibbar** (`rustfs.image.tag`), damit RustFS unabhängig von Backend/Frontend aktualisiert werden kann. Rolling Upgrade je Mandant wie in E23-01 Punkt 9 gemessen (Pod für Pod, auf `/health/ready` und leere `unavailableDrives` warten). Renovate hebt nur den Standard-Pin; Mandanten folgen mit ihrem nächsten `helm upgrade`. |
| Root-Zugang | Secret `s3-root` im Mandanten-Namespace, einmal erzeugt (`lookup` + Zufall bzw. Provisioning, E12-09), nur in die RustFS-Pods und den Provisioning-Job gemountet; Backend-ServiceAccount darf keine Secrets lesen. Object Lock COMPLIANCE hält auch gegen Root (E23-01 Punkte 4/5). |
| Provisioning | Helm-Hook-Job im Mandanten-Namespace (`deploy/rustfs/provision-tenant.sh` mit `rc`, idempotent, E23-03) legt `data`/`archive`, Benutzer und Policies an und schreibt `fedifinance-s3-data`/`fedifinance-s3-archive`; RBAC nur für diese zwei Secrets. Ein zentraler Provisioner mit Admin-Zugang auf alle Mandanten entfällt. |
| Netzwerk | Service `s3` (Port 9000) nur im Namespace: NetworkPolicy erlaubt Backend (inkl. Archiv-Replikator), Provisioning-Job und RustFS-Pods untereinander; Konsole aus (9001 zu), kein Ingress. Endpoint des Backends: `http://s3.tenant-<id>.svc:9000` (internes TLS offen, E12-05). |
| Ressourcen | Profile in E12-11, Vorschlag S: Request 128 Mi/Limit 512 Mi je Pod, M/L: 256 Mi/1 Gi (E23-01: Spitze 186 MiB bei 16 Threads, bis 393 MiB bei 64 Threads). k3s-Grenze von 110 Pods je Node beachten: `max-pods` und Pod-CIDR je Node in E12-01 anheben. |
| Monitoring | OTLP-Push an den gemeinsamen OpenTelemetry Collector mit `rustfs.cluster.id=tenant-<id>`; Alarme je Mandant (Laufwerk fehlt, Heal läuft, Füllstand, Version) in E17-04. |
| Plattentausch | Fällt `disk2` eines Servers aus, verlieren **alle** Mandanten dort ein Laufwerk (jeder läuft mit 2 von 3 weiter). Nach dem Tausch: Platte mounten, PV-Verzeichnisse neu anlegen (Skript aus der PV-Liste), Pods neu starten, jeder Mandant heilt selbst; Heals laufen parallel und konkurrieren um Platte und Netz (gestaffelt starten, Runbook E12-15). |
| Offboarding (S6) | Der Archiv-Bucket muss bis Fristende bestehen, der Namespace bleibt daher im **Archivmodus**: Release nur noch mit RustFS (`app.enabled=false`), kein Backend/Frontend/Rauthy; Namespace-Label `fedifinance.io/archive-hold=true`, eine `ValidatingAdmissionPolicy` verweigert das Löschen solcher Namespaces; PVs mit `Retain` als zweite Sicherung. Zugriff für Betriebsprüfungen per Export-Job des Betreibers. Alternative bei vielen archivierten Mandanten: Archiv mit gleicher Retention in einen Betreiber-Archiv-Cluster kopieren (Logik des Archiv-Replikators) und den Namespace danach löschen (Entscheidung in E12-10). |
| Gemeinsam bleibt | k3s, Ingress, cert-manager, CloudNativePG-Operator, OTel Collector/Prometheus, Velero und das Offsite-Ziel (E13). Ein gemeinsamer RustFS-Cluster bleibt über den S3-Vertrag möglich (`rustfs.enabled=false`, `s3.endpoint` extern), ist aber nicht der Standard. |

Grenzen dieser Variante (in E12-04/E12-15 auf den Dell-Servern zu messen): RAM je Node (max. 64 bzw. 128 GB), Scanner- und Heal-Last von N Instanzen auf derselben Platte
(Langzeittest mit z. B. 20–50 Mandanten), gleichzeitige Heals nach einem Plattentausch, Pod-Anzahl je Node, Kosten des
Archivmodus über die Aufbewahrungsfrist. Eine Sicherheitsgrenze bleibt: Object Lock schützt nicht vor dem Löschen der PVs oder
Verzeichnisse auf dem Host durch Cluster- oder Host-Admins; dagegen hilft nur das Offsite-Replikat mit Object Lock (E13-11).

## Definition of Done
- `make dev` startet RustFS mit beiden Buckets (Archiv mit Object Lock), Benutzern je Bucket und Lifecycle-Regeln;
  Logo-Upload funktioniert; CI grün.
- Backend-Integrationstests laufen gegen RustFS (Testcontainers); die Image-Version ist an einer Stelle gepinnt und wird von
  Renovate gepflegt.
- storage.md, operations.md, decisions.md, compliance.md und die Epics E08/E12/E13/E17 beschreiben RustFS als Cluster je
  Mandanten-Namespace.
- `git grep -i seaweed` findet nur noch historische Einträge.

## Issues
- [x] **E23-01 Spike: RustFS im Kubernetes-Betrieb prüfen** (#178) – k3d mit 3 Nodes: Helm-Chart vs. Operator (`Tenant`,
  COSI), gemeinsamer Cluster vs. je Mandant (RAM, Scanner-Last, Offboarding), Object Lock und Umgehungsversuche mit Root
  über S3/Admin-API, Lifecycle tatsächlich ablaufen lassen, Ausfall/Heal/Laufwerk leeren, Rolling Upgrade, Laufwerkslayout,
  Erweiterung per Pool, Provisioner-Rechte, Metriken, PodSecurity/NetworkPolicy. AK: Go/No-Go mit Belegen, Entscheidungen
  festgehalten, kein Umgehungsweg.
  *Umsetzung (11.12.2026, Ergebnisse siehe [Ergebnisse E23-01](#ergebnisse-e23-01)):* Funktionstests liefen gegen einen
  3-Node-RustFS-Cluster in Docker (Chart-Einstellungen nachgebildet), weil k3d-Pod-Netzwerk in der Sandbox nicht
  funktionierte. **Offen** (Issue bleibt offen): Lauf im echten k3d-Cluster inkl. NetworkPolicy, stündliche Lifecycle-Regeln
  (erst auf `main`/1.1.0, nicht in 1.0.7), 1-Tages-Lifecycle-Ablauf, Operator/COSI praktisch, Ausfalltest 2-Laufwerke-Layout.
  Seit 11.12.2026 sollen die Hardware-Punkte (echtes Kubernetes, NetworkPolicy, SSD ziehen, zweiter Pool aus einem freien Schacht) auf den
  drei Dell-Servern laufen ([Zielhardware](#zielhardware)); ein k3d-Lauf ist dann nur noch Vorprüfung.
  *Abschluss (15.12.2026, E23-08):* Go/No-Go steht (siehe unten), der Issue wird geschlossen. Die offenen Reste sind nach **E12-04** (Hardware-Nachweise,
  NetworkPolicy, stündliche Lifecycle-Regeln ab RustFS 1.1.0, Ablauf der 1-Tages-Regel, Operator/COSI bei Beta neu bewerten) und **E12-15** (Ausfalltest
  mit gezogener SSD, Heal) übertragen; dort steht jeweils ein Hinweis auf E23-01.
- [x] **E23-02 Entscheidung dokumentieren** (#179) – decisions.md (Tabelle, Nr. 12, Nr. 17, Änderungsprotokoll),
  architecture.md, compliance.md, market.md, docs/README.md, AGENTS.md, Hinweis in storage.md und E00-04. AK: keine
  widersprüchlichen Aussagen.
  *Umsetzung (11.12.2026):* Entscheidung „RustFS statt SeaweedFS“ in allen genannten Dokumenten eingetragen; Nr. 17 trennt
  die in E23-01 belegten Punkte von den Hardware-Nachweisen (E12-04/E12-15). storage.md trägt oben einen Hinweis, die
  Abschnitte 2–8 folgen in E23-06.
- [x] **E23-03 Bucket- und Benutzer-Provisioning als Code** (#180) – `deploy/rustfs/` mit Policy-Vorlagen `data`/`archive`,
  Lifecycle-Regeln, idempotentem `provision-tenant.sh` (`rc`; nur `lifecycle rule import`, nicht `rule add`),
  `check-archive.sh`, statischem Policy-Test. Seit 12.12.2026 läuft das Skript je Mandant als Helm-Hook-Job im
  Mandanten-Namespace gegen dessen eigenen RustFS (Root aus `s3-root`), nicht mehr zentral
  ([Topologie](#topologie-ein-rustfs-cluster-je-mandant)). AK: zwei Läufe ohne Fehler und mit gleichem Ergebnis, Test grün.
  *Umsetzung (15.12.2026):* [`deploy/rustfs/`](../../deploy/rustfs/README.md), gegen `rustfs/rustfs:1.0.7` (`rc` 0.1.38) geprüft:
  zwei Läufe fehlerfrei; je Benutzer genau seine Policy, 4 Lifecycle-Regeln, Archiv „Versioning: enabled, Object Lock: enabled
  (verified)“; `check-archive.sh` grün mit `GOVERNANCE` und `COMPLIANCE` (und rot, wenn man ihm Root-Zugang als Archiv-Benutzer gibt).
  Ergebnisse: `rc bucket create --with-lock --ignore-existing` auf einem Bucket **ohne** Lock endet mit einem Konflikt
  (Exit 6, „cannot be enabled retroactively“), das Skript meldet das klar; `rule import` ersetzt alle Regeln (idempotent);
  das Importformat kennt `abortIncompleteMultipartUploadDays` und steht in jeder der vier Regeln (so bleibt es bei genau 4 Regeln);
  `rc object copy --retention-mode … --retain-until …` setzt die Retention beim Upload (kein `curl` nötig); `rc` weigert sich,
  eine GOVERNANCE-Frist ohne `--bypass` zu verkürzen (clientseitig), mit `--bypass` lehnt der Server wegen der fehlenden Policy-Aktion ab.
  Der Test `tests/s3_policies.rs` prüft die Policy-Dateien statisch; CI prüft die Skripte mit `sh -n`.
- [x] **E23-04 Dev-Stack: RustFS statt SeaweedFS** (#181) – Compose-Service `s3` mit `rustfs/rustfs`, Volume `rustfs-data`,
  Konsole 9001, `init-s3.sh` und `make dev-check-s3`, Makefile (`run` mit Data-Benutzer), `.env.example`, CI, Doku. AK:
  `make dev` zweimal fehlerfrei, Logo-Upload, CI grün, RAM dokumentiert.
  *Umsetzung (15.12.2026):* Service `s3` mit `rustfs/rustfs:1.0.7` im Single-Drive-Modus (Ports 9000/9001, Healthcheck `/health/ready`,
  `deploy/rustfs/` read-only gemountet), `deploy/dev/init-s3.sh` (zweimal fehlerfrei geprüft) und `check-s3.sh` (`make dev-check-s3`, alle
  Prüfungen grün, im CI-Job `frontend-e2e` nach `make dev`); `make run` nutzt den Benutzer `fedifinance-data`. Der Logo-Upload des Backends
  (`tests/branding.rs`, vorübergehend gegen den Dev-RustFS gerichtet) funktioniert mit dem Data-Benutzer. Leerlauf-RAM rund 31 MiB.
  Die Konsole liegt unter `/rustfs/console/index.html` (die Wurzel `/` antwortet mit 403). Das alte Volume `fedifinance-dev_s3-data` bleibt
  liegen (`docker volume rm fedifinance-dev_s3-data`). Das Backend-Testimage (`branding.rs`) folgt in E23-05.
- [x] **E23-05 Backend: Tests und Konfiguration auf RustFS** (#182) – `fedifinance_infra::testing::TestS3` (Buckets per `rc`
  im Container, Archiv-Bucket für E08-01), `branding.rs`, ein Image-Pin mit Test „Compose-Tag = Test-Tag“ und Renovate-Regex,
  `config.rs`, backend.md. AK: `cargo test --workspace` und `cargo deny check` grün, kein SeaweedFS in `backend/`.
  *Umsetzung (15.12.2026):* `TestS3` (`infra/src/testing.rs`, `RUSTFS_IMAGE`) startet RustFS 1.0.7 per Testcontainers, wartet per
  `curl /health/ready` im Container (statt `WaitFor::http`: das Feature `http_wait` zöge `reqwest` nach) und legt Buckets per `rc` an
  (`create_bucket`, `create_archive_bucket` mit Versionierung und Object Lock; geprüft); `branding.rs` nutzt es (3/3 grün). Der Test
  `infra/tests/rustfs_image.rs` vergleicht `RUSTFS_IMAGE` mit `deploy/dev/compose.yaml` (schlägt nachweislich fehl, wenn nur ein Tag
  geändert wird). `renovate.json`: Regex-Manager für `RUSTFS_IMAGE` und Gruppe `rustfs` ohne Automerge (Konfiguration validiert).
  `config.rs`-Kommentare/Test und backend.md auf RustFS.
- [x] **E23-06 Storage-Konzept umschreiben** (#183) – storage.md (S4/S7/S8/S9, §2, §4 Sicherheitsgrenze, §5 Provisioning und
  Rotation, §6 Erasure Coding, Kapazität, Plattentausch mit Heal, Quotas, §8) und operations.md; S9 und §5–§7 nach der
  [Topologie je Mandant](#topologie-ein-rustfs-cluster-je-mandant) (S4/S6/S9 sind schon umgestellt). AK: nur noch historische
  SeaweedFS-Erwähnung, Aussagen belegt oder als offen markiert.
  *Umsetzung (15.12.2026):* storage.md (Kopf mit Historie, S4/S7/S8/S9, §2 Endpoint und Testcontainers, §4 Befund Rechte und neue
  Sicherheitsgrenze, §5 Provisioning-Job, Operator/COSI, Rotation über Service-Accounts, §6 Topologie mit `disk2`/`fedifinance-s3-disk2`,
  Ausfalltabelle, Erasure Coding statt Replikation, Kapazität ohne 45-%-Regel, Plattentausch mit Heal, Monitoring per OTLP, StorageClasses, Quotas,
  §8 Offsite, Epic-Tabelle), operations.md (Deployment: RustFS im Mandanten-Release, Backup, Restore) und compliance.md auf RustFS umgestellt.
  `git grep -n -i seaweed docs/storage.md docs/operations.md docs/compliance.md` findet nur den Historiensatz im Kopf von storage.md.
  Als **offen** markiert (Hardware, E12-04/E12-15): NetworkPolicy im echten Kubernetes, gezogene SSD, Heal-Dauer und parallele Heals, freier Platz
  auf geteilter Platte, zweiter Pool, stündliche Lifecycle-Regeln (erst RustFS 1.1.0).
- [x] **E23-07 Betriebsplanung: Epics auf RustFS** (#184) – E08-01, E12-01/04/07/09/10/11/15/16, E13-01/11, E17-04, Roadmap.
  E12-01/04/07/10/11/14 und E19-02 waren am 12.12.2026 schon auf RustFS je Mandant umgestellt und sind gegen die Topologie geprüft; AK: E12-04
  trennt Belegtes (E23-01) und Hardware-Nachweis.
  *Umsetzung (15.12.2026):* E08-01 (Dev/Test, Startup-Prüfung mit Archiv-Benutzer, Endpoint je Mandant), E12-09 (Rotation per `rc admin service-account`),
  E12-10 (konkrete Offboarding-Schritte im Mandanten-RustFS), E12-11 (Erweiterung nur per Pool), E12-15 (RustFS-Heal, gestaffelt, Messung auf den Dell-Servern),
  E12-16 (Drittimage RustFS), E13-01 (RustFS-Referenz, ein Offsite-Ziel mit Bucket je Mandant, `check-archive.sh COMPLIANCE`), E13-11 (Quelle im Mandanten-Namespace,
  Archivmodus), E17-04 (Alarme je Mandanten-Cluster) und die Roadmap („Empfohlene Reihenfolge“) angepasst. `git grep -n -i seaweed docs/epics` findet nur noch E00-04 und E23.
- [x] **E23-08 SeaweedFS entfernen, Doku abschließen** (#185) – Restsuche, README, AGENTS.md, alle Docs, Gesamttest.
  AK: `git grep -i seaweed` nur Historie, `make check` grün.
  *Umsetzung (15.12.2026):* `git grep -n -i -E "seaweed|weed shell|filer\.sync|volume-server|chrislusf|8333"` findet in Code, Konfiguration
  (`deploy/`, `Makefile`, `.env.example`, `renovate.json`, `.github/`), `backend/` und `frontend/` nichts mehr (auch `openapi.json` und CI-Kommentare sind sauber).
  Verbleibende Treffer sind Historie: das Änderungsprotokoll und die durchgestrichene bzw. als Rückfall genannte Erwähnung in decisions.md (Nr. 12, 17),
  der Historiensatz im Kopf von storage.md, E00-04 und dieses Epic (inkl. Vergleich). Die Zusatzsuche
  `namespace .?storage|storage\.svc|provisioner-namespace|mac.?mini|R640` findet den gemeinsamen Cluster nur als überholte Entscheidung (durchgestrichen bzw.
  „ersetzt“) und als Option `rustfs.enabled=false`, Mac mini nur als Rückfall (Variante A in operations.md) und R640 nur in der Historie.
  *Gesamttest (15.12.2026):* `make dev-reset && make dev` und ein zweites `make dev` (idempotent) fehlerfrei; `make dev-check-s3` und `make dev-check` grün;
  `make migrate && make run`, Anmeldung über Rauthy, Logo per `PUT /api/v1/company/logo` hochgeladen und über `GET /api/v1/tenant/logo` byte-identisch geladen;
  `cd frontend && CI= npm run e2e` 26/26 grün (beim ersten Kaltlauf scheiterte einmal die Anmeldung in `masterdata.e2e.ts`, die Wiederholung war grün);
  `make check` grün; RustFS im Leerlauf rund 30 MiB. `cargo deny check` wurde nicht erneut lokal ausgeführt (keine Abhängigkeitsänderung, läuft in der CI).
  Nachgezogen: AGENTS.md (Roadmap-Abschnitt „E23 done“), roadmap.md (E23 fertig), decisions.md (Änderungsprotokoll „E23 abgeschlossen“), E23-01 (Reste nach E12-04/E12-15).

## Ergebnisse E23-01
Kennzeichnung: **gemessen** = Docker-3-Node-Cluster (Image `rustfs/rustfs:1.0.7`, `--read-only`, UID 10001, `--cap-drop ALL`,
Limit 512 MiB, Chart-Umgebung), **Doku** = nach Doku/Quelltext, **offen** = nicht ausgeführt. Alle Messwerte stammen von
einem einzelnen Host mit einer Platte und sind nur Größenordnungen.

| # | Punkt | Ergebnis |
| --- | --- | --- |
| 1 | Testumgebung | k3d (v5.9.0, `rancher/k3s:v1.35.5-k3s1`) ließ sich in der Sandbox nicht betreiben (Pods erreichen weder Node-IP noch Service-VIP) → **offen**. Ersatz: Docker-Cluster. Image 1.0.7 ist aktuell (1.0.8 existiert nicht); `rc` 0.1.38 im Image. `helm template`/`helm lint` des Charts (Tag 1.0.7) mit den Werten unten laufen fehlerfrei. |
| 2 | Installationsweg | **Entscheidung: Upstream-Helm-Chart, gepinnt auf die Image-Version** (`helm/rustfs` aus dem Tag; der OCI-Chart war aus der Sandbox nicht erreichbar). Werte: `mode.distributed.enabled`, `replicaCount: 3`, `secret.existingSecret` (Schlüssel `RUSTFS_ACCESS_KEY`/`RUSTFS_SECRET_KEY`), `config.rustfs.console_enable: "false"`, `obs_log_directory: ""` (Logs auf stdout), `ingress.enabled: false` (Standard ist an!), `pdb.create: true`, Requests/Limits siehe 3. Das Chart rendert Pflicht-Anti-Affinity je Hostname, Probes `/health` (live) und `/health/ready`, `readOnlyRootFilesystem`, `runAsNonRoot`, Capabilities `drop: ALL` (PodSecurity `restricted` passt; `seccompProfile: RuntimeDefault` per `podSecurityContext` ergänzen). Operator 0.0.9 (CRD `Tenant`, deklarative Buckets/Benutzer/Policies mit Object Lock; COSI-Treiber nur `v1alpha1`, Secret-Format `BucketInfo` passt nicht zum S3-Vertrag, braucht Admin-Zugang) laut README „under active development“ → **Doku**; neu bewerten ab Beta. |
| 3 | Gemeinsam vs. je Mandant | ~~Entscheidung: gemeinsamer Cluster (Namespace `storage`)~~ – **überholt am 12.12.2026: ein RustFS-Cluster (3 Pods) je Mandanten-Namespace** ([Topologie](#topologie-ein-rustfs-cluster-je-mandant)); die Gegenargumente unten sind dort gelöst (3 Pods mit EC statt einem Laufwerk, Upgrades je Mandant gewollt, Archivmodus für das Offboarding). Gemessen: RAM im Leerlauf 26–108 MiB je Pod; 16 Threads × 200 KiB (83 Obj/s) Spitze 186 MiB; 16 × 5 MiB (~129 MiB/s) ~109–124 MiB; 64 Threads × 5 MiB bis 393 MiB, danach 134–252 MiB; kein OOM bei Limit 512 MiB. **Empfehlung: Request ≥256 Mi, Limit ≥1 Gi** (64 Mi zu knapp, Speicher bleibt nach Last hoch). 10 Single-Node-Instanzen im Leerlauf: ~21 MiB je Instanz, 0,35 % CPU gesamt, keine Schreib-I/O in 30 s (kurze Messung) → RAM/CPU sprechen nicht gegen je-Mandant, aber: ein Laufwerk hat keine Parität/Selbstheilung/Node-Redundanz, N× Upgrades und Root-Zugänge, Archiv-Bucket muss den Mandanten-Namespace überleben (S6). |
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
- ~~Gemeinsamer Cluster im Namespace `storage`~~ → seit 12.12.2026 ein RustFS-Cluster je Mandanten-Namespace
  ([Topologie](#topologie-ein-rustfs-cluster-je-mandant)).
- Laufwerkslayout: 1 Laufwerk je Node und Mandant, 3 Nodes (EC 2+1); Erweiterung nur mit Pools aus ≥2 Laufwerken.
- Provisioner-Policy ohne `admin:AttachUserOrGroupPolicy`, ohne `s3:DeleteObjectVersion`/`s3:BypassGovernanceRetention`; Mandantenzugriff per Bucket-Policy (reiner Access-Key als `Principal`, `s3:PutObjectRetention`).
- Ressourcen: Request ≥256 Mi, Limit ≥1 Gi (je Mandant nach Profil, kleine Mandanten ggf. 128 Mi/512 Mi, E12-11); PDB `maxUnavailable: 1`; Clients mit Retries.

### Folgen für die Folge-Issues
- E23-03: Policy-Vorlagen nach obigen Hinweisen (Aktionsnamen, getrennte Statements); Object-Lock-Test (Create/Delete/Shorten/Mode/Versioning) als Skript nach `deploy/rustfs/`.
- E23-06/E12: Monitoring über OTel Collector statt Scrape; Hinweis zu `tmp/`-Aufräumen (kein stündlicher Lifecycle in 1.0.7); Pool-Erweiterung braucht ≥2 Laufwerke.
- E12-01: Hardware-Nachweis (k3s auf den drei Dell-Servern, Ausfalltest mit gezogener SSD, zweiter Pool) bleibt offen; dazu Lasttest
  mit vielen Mandanten-Clustern auf derselben Platte (Scanner, parallele Heals).

## Offene Fragen
- Installationsweg im Cluster: Upstream-Helm-Chart oder Operator (`Tenant`-CRD mit deklarativen Buckets/Benutzern)? (E23-01, **entschieden: Helm-Chart**, Operator ab Beta neu bewerten)
- Gemeinsamer Cluster oder ein RustFS je Mandanten-Namespace? (E23-01 zunächst gemeinsam; **neu entschieden 12.12.2026: je Mandanten-Namespace**, damit Updates je Mandant möglich sind, [Topologie](#topologie-ein-rustfs-cluster-je-mandant))
- Offboarding je Mandant: Namespace im Archivmodus bis Fristende oder Archiv in einen Betreiber-Archiv-Cluster kopieren? (E12-10; Standard: Archivmodus)
- Laufwerkslayout: ein Laufwerk je Node (EC 2+1) oder zwei (EC 4+2)? (E23-01, E12-01; **Empfehlung: eines je Mandant**, Erweiterung über freie Schächte der Dell-Server; Hardware-Nachweis offen)
- Modell (R340/R350/R360) und Konfiguration der Dell-Server (RAM, Controller im HBA-Modus, System-Spiegel, 10 GbE, SSD-Typ/-Größe): Entscheidung in E12-14 ([Zielhardware](#zielhardware)).
