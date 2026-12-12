# Betrieb: Kubernetes, Helm, Backup, Export

## Deployment

- Zielplattform: Kubernetes (**k3s**, siehe [Node-Plattform](#node-plattform)). Bereitstellung mit Helm.
- Chart `fedifinance` (Backend, Frontend, AI-Gateway, DB-Cluster-CR, PVCs, Ingress, NetworkPolicy, ServiceAccount, Secret-Referenzen;
  PDFCraft optional im Namespace mit `pdfcraft.enabled`, sonst geteilter Dienst über `pdfcraft.url`, siehe [pdfcraft.md](pdfcraft.md#4-betrieb)).
- Neuer Kunde = neuer Helm-Release im Namespace `tenant-<id>`: `helm install tenant-<id> deploy/helm/fedifinance -n tenant-<id> -f values-<id>.yaml`.
  Ein Provisioning-Skript/Operator legt Namespace, Quota, Domain/Zertifikat und Release an; der Release bringt die Rauthy-Instanz des Mandanten mit (Identity je Namespace, [identity.md](identity.md), E12-17).
- Cluster-Basis (einmalig): **k3s** (mind. 3 Server-Nodes, eingebettetes etcd), **CloudNativePG** (Operator) auf lokalen SSDs der Nodes, StorageClasses für die lokalen Platten; die S3-Dienste (**RustFS**) und PostgreSQL-Cluster laufen **je Mandant** im Namespace und replizieren ihre Daten selbst (siehe [storage.md](storage.md#6-cluster-storage)), Ingress-Controller, cert-manager, Velero, Monitoring (Prometheus/Grafana/Loki),
  PDFCraft + Valkey (geteilt, ohne Ingress; Image `ghcr.io/maltinapro/pdfcraft-backend`, Version gepinnt), später GPU Operator.
- Alle Komponenten Open Source.

## Mandanten-Lebenszyklus

1. Anlegen: Namespace, Quotas, DB, Storage, PDFCraft-Token (Secret), Rauthy-Secrets und Bootstrap (`deploy/rauthy/render-bootstrap.sh`), Helm-Release (mit Rauthy), DNS/Zertifikat; danach Branding (`apply-branding.sh`), ggf. SSO (`apply-idp.sh`) und der Inhaber als erster Benutzer (Einladungs-Mail), siehe E12-07.
2. Betrieb: Upgrades per `helm upgrade` (DB-Migrationen als Job), gestaffelte Rollouts.
3. Export: Archiv mit allen Daten (siehe unten).
4. Offboarding: Export bereitstellen, Aufbewahrungsfristen beachten, Datenbank, Volumes und Backups gemäß Konzept löschen; der Archiv-Bucket mit Object Lock bleibt bis Fristende bestehen. Weil er im RustFS-Cluster des Mandanten liegt, bleibt der Namespace bis dahin im **Archivmodus** (nur RustFS, Löschschutz), siehe [storage.md](storage.md#7-mandanten-offboarding-und-dsgvo) und E12-10.

## Ressourcen je Mandant

Identity (E22): Je Mandant läuft ein Rauthy im Namespace (statt eines zentralen Identity-Dienstes, vgl. [decisions.md](decisions.md) Nr. 6). Messwerte aus E22-01/E22-04
(Rauthy 0.38.2, Postgres-Backend, Dev-Stack):

| Baustein | Rauthy je Mandant |
| --- | --- |
| Identity-Dienst | Ruhe ca. **43 MiB**; Spitze bei Anmeldungen +2 × 64 MiB (Argon2id, `max_hash_threads = 2`, [identity.md](identity.md) §6) → Request 64 MiB, **Limit 256 MiB** |
| Branding-Sidecar (nginx) | ca. 4 MiB → Request 16 MiB, Limit 32 MiB |
| Datenbank | Datenbank `rauthy` im CNPG-Cluster des Mandanten (wenige MB), im Barman-Backup enthalten |

S3 (E23, ein RustFS-Cluster je Mandant, Messwerte aus E23-01 im Docker-Cluster, auf den Dell-Servern zu bestätigen):

| Baustein | RustFS je Mandant |
| --- | --- |
| Pods | 3 (einer je Node), Ruhe ca. 21–26 MiB je Pod, unter Last bis ca. 190 MiB (16 Threads) bzw. 390 MiB (64 Threads) → Vorschlag S: Request 128 MiB/Limit 512 MiB, M/L: 256 MiB/1 GiB je Pod (E12-11) |
| Speicher | je Pod ein lokales PV auf `disk2`, Erasure Coding 2+1 (Rohbedarf = 1,5 × Nutzdaten), Bucket-Quota je Mandant |
| Archivmodus nach Offboarding | weiterhin 3 Pods und das Archiv bis Fristende (Kosten im Vertrag) |

Die übrigen Bausteine (Backend, Frontend, Postgres, PDFCraft-Anteil) legt E12-11 in Profilen fest.

## Updates je Mandant

Ziel: Jeder Mandant kann einzeln und nacheinander aktualisiert werden (Canary-Mandanten zuerst, dann in Wellen; E12-08). Deshalb laufen
alle zustandsbehafteten Dienste **im Mandanten-Namespace** und haben eine eigene, je Mandant überschreibbare Version:

| Komponente | Je Mandant? | Version je Mandant |
| --- | --- | --- |
| Backend, Frontend, AI-Gateway, `elster-service` | ja (Helm-Release `tenant-<id>`) | Chart-Version bzw. Image-Tags in den Values |
| PostgreSQL | ja (CNPG-Cluster je Mandant, E12-03) | `imageName` des Clusters; der CNPG-**Operator** ist gemeinsam |
| Rauthy | ja (E12-17) | Image-Tag in den Values |
| S3 (RustFS) | ja (E23, [Topologie](epics/E23-s3-rustfs.md#topologie-ein-rustfs-cluster-je-mandant)) | `rustfs.image.tag`, Rolling Upgrade Pod für Pod |
| PDFCraft | wahlweise ([pdfcraft.md](pdfcraft.md#4-betrieb)) | je Mandant (`pdfcraft.enabled`) oder mehrere geteilte Versionen nebeneinander, auf die `pdfcraft.url` zeigt |
| k3s, Ingress, cert-manager, CNPG-Operator, OTel Collector, Monitoring, Velero, LLM-Serving | nein (Cluster-Basis) | gemeinsam, eigener Wartungsablauf |


## Node-Plattform

Stand 12/2026: **Tendenz des Maintainers (12.12.2026): drei 1-HE-Server Dell PowerEdge R340/R350/R360 mit einem CPU-Sockel und 8×2,5″-SFF-Schächten,
natives Linux (Variante B), keine Mac minis** (ersetzt die zuvor genannten R640 mit 2 Sockeln und 4×3,5″-LFF). Modell und Ausstattung werden nach der
Hardware-Abnahme in E12-14 festgelegt ([decisions.md](decisions.md#offene-fragen) Nr. 16). Kubernetes und die Dienste sehen nur Linux-Nodes mit gemounteten SSDs
([storage.md](storage.md#6-cluster-storage)); Folgen für den S3-Dienst und Schachtbelegung in [E23 Zielhardware](epics/E23-s3-rustfs.md#zielhardware).

- **Kubernetes:** k3s mit drei Server-Nodes (eingebettetes etcd, HA), alle Nodes führen auch Last. Bei Wachstum Agent-Nodes dazu. Die von k3s mitgelieferten
  Komponenten (Traefik, ServiceLB, local-path) werden in E12-01 bewusst übernommen oder ersetzt. etcd-Snapshots gehen offsite (Bucket `cluster`).
- **Variante B – natives Linux auf drei Dell PowerEdge R3x0 (geplant):** 1HE, ein Sockel Intel Xeon E (`linux/amd64`), 8 Hot-Swap-Schächte 2,5″ SFF
  (SATA/SAS, SSDs ohne Adapter), 2 PCIe-Slots, 2× 1 GbE onboard, iDRAC9, optional redundante Netzteile. Keine VM-Schicht; Platten, SMART und Hot-Swap direkt sichtbar.
  Suchbegriff: „Dell PowerEdge R350 8x 2.5" SFF“ (bzw. R340/R360). Werte laut Dell-Datenblättern, beim Kauf prüfen:

  | Modell | Generation, CPU | RAM (4 UDIMM-Steckplätze, ECC) | Hinweise |
  | --- | --- | --- | --- |
  | R340 | 14G, Xeon E-2100/E-2200, max. 8 Kerne | DDR4, **max. 64 GB** | PCIe Gen3; günstig, aber RAM begrenzt die Mandantenzahl |
  | **R350** (Vorschlag) | 15G, Xeon E-2300, max. 8 Kerne | DDR4-3200, **max. 128 GB** | PCIe Gen4; Controller HBA355i/PERC 11 |
  | R360 | 16G, Xeon E-2400, max. 8 Kerne | DDR5, max. 128 GB | PCIe Gen5, neueste Generation, teurer |
  | R240/R250/R260 | wie oben | wie oben | nur 4 Schächte, meist ohne redundantes Netzteil → nicht verwenden |

  Konfiguration beim Kauf (Vorschlag, in E12-14 bestätigen):
  - **RAM voll ausbauen** (4× 32 GB = 128 GB bei R350/R360; R340 nur 64 GB): Weil jeder Mandant eigene PostgreSQL-, RustFS- und Rauthy-Instanzen hat, ist RAM je Node
    die knappste Ressource. Grobe Schätzung (E12-11 misst): Profil S ca. 1,5 GiB Requests je Mandant im Cluster (u. a. 3× PostgreSQL, 3× RustFS, Rauthy, Backend),
    also ca. 0,5 GiB je Node; bei einem ausgefallenen Node müssen die zwei übrigen die verschiebbaren Pods tragen → Auslastung unter ca. 2/3 planen.
    Größenordnung: ca. 100 kleine Mandanten mit 128 GB je Node, ca. die Hälfte mit 64 GB. CPU (8 Kerne je Node) ist bei Buchhaltungslast nachrangig.
  - Controller **HBA330** (R340) bzw. **HBA355i** (R350/R360) oder PERC im HBA-/Non-RAID-Modus (kein Hardware-RAID, die Dienste replizieren selbst); kein
    Chipsatz-Software-RAID (PERC S140/S150) verwenden. System auf **zwei Schächten mit Software-RAID 1** (mdadm), damit beide PCIe-Slots frei bleiben
    (alternativ BOSS-S1 bzw. BOSS-N1 beim R360, belegt aber einen Slot).
  - Enterprise-SATA/SAS-SSDs mit Power-Loss-Protection (fsync für PostgreSQL), Größe nach E12-11; ein Ersatz-SSD im Lager.
  - **10-GbE-Karte** (Low-Profile, 2× SFP+ oder 10GBase-T) in einem PCIe-Slot für den Verkehr zwischen den Nodes (Onboard nur 2× 1 GbE, die für Management/Uplink
    bleiben); iDRAC in getrenntem Management-Netz; **redundante Netzteile**; TPM 2.0 für das Entsperren der LUKS-Platten (Alternative Clevis/Tang).
  - Zu prüfen (Spike E12-14): `pg_test_fsync`/`fio` auf den Daten-SSDs, Autostart nach Stromausfall (BIOS „AC Power Recovery“), SMART durch den Controller,
    Firmware-Updates (iDRAC/Lifecycle Controller), Leistungsaufnahme und Lautstärke (1HE, Aufstellort/Rack, USV-Dimensionierung).
- **Variante A – Mac mini (Apple Silicon), nur noch Rückfall:** je Mini eine Linux-arm64-VM per **Lima** (`vmType: vz`) mit externen SSDs. Wird nicht weiter verfolgt;
  offene Punkte wären Bridged Networking (`socket_vmnet`), Raw-Disk statt Image-Datei, fsync-Latenz in der VM, Autostart/FileVault, SMART nur auf dem macOS-Host
  und Verbraucher-SSDs ohne Power-Loss-Protection.
- **Architektur:** Mit den R3x0 ist der Cluster reines `linux/amd64`; alle Images (FediFinance und Drittimages) müssen für amd64 vorliegen, arm64 ist optional
  (E12-16, z. B. für spätere arm64-Nodes). Später kommen **Ampere-GPU-Server** (NVIDIA) als zusätzliche Worker-Nodes dazu (Taints/Tolerations, E19-02); sie speichern nur
  reproduzierbare Daten (Modell-Cache). Die 1-HE-Single-Socket-Server nehmen keine GPU auf (zwei Slots, einer für 10 GbE).

## Backup und Restore

Entscheidungen (11/2026), Begründung der Storage-Seite in [storage.md](storage.md#8-offsite-backup-und-archiv-replikat):

- **PostgreSQL** (WAL, PITR) sichert **CloudNativePG/Barman**; das **Archiv** (SeaweedFS-Buckets mit Object Lock) sichert ein eigener Replikationsjob; **Velero** sichert nur Kubernetes-Objekte, keine Volume-Daten (es gibt keine CSI-Snapshots auf lokalen PVs; Velero sichert auch keine S3-Objekte). Jeder Dienst sichert also seine Daten selbst.
- **Offsite ist Pflicht:** Alle Backups liegen in einem anderen Fehlerbereich als der Cluster (anderer Standort, in der EU, eigene Zugangsdaten). Die Replikation im Cluster (CloudNativePG, SeaweedFS) ist kein Backup.
- Regel **3-2-1**: Live-Daten (Cluster, repliziert) + Offsite-Kopie auf einem zweiten System; zusätzlich schützt Versioning/Object Lock im Offsite-Ziel vor Ransomware und Fehlbedienung.

| Ebene | Werkzeug | Inhalt | Ziel (Offsite) | Rhythmus / RPO |
| --- | --- | --- | --- | --- |
| Kubernetes-Objekte | **Velero** (nur Objekte, kein Volume-Backup; optional Kopia-Dateibackup für einzelne nicht reproduzierbare PVCs, die kein hostPath-Volume sind) | Manifeste, CRs (CloudNativePG, Helm-Release-Werte), Secrets | Bucket `velero` | täglich (Nacht), RPO 24 h |
| PostgreSQL (Mandanten-DBs inkl. Rauthy-DB, SeaweedFS-Filer-Metastore) | CloudNativePG: Barman-Cloud-Plugin, fortlaufende WAL-Archivierung, Basis-Backup täglich | Datenbanken, PITR | Bucket `postgres` | RPO ≤ 5 min (`archive_timeout` 5 min) |
| Dokumentenarchiv | **Archiv-Replikator** (CronJob des Backends, siehe unten) | `archive`-Bucket (PDFs/XML/Snapshots mit Retention) und `data/uploads/` | Bucket je Mandant mit Object Lock | RPO ≤ 15 min nach Freigabe, Alarm bei > 1 h Rückstand |
| Reine Daten | Logischer Export (E13-04), unabhängig von Kubernetes | Portable Sicherung | auf Anforderung | – |
| Cluster-Steuerung | k3s-etcd-Snapshots (S3-Upload), Cluster-Konfiguration per GitOps/Velero | Cluster-Zustand | Bucket `cluster` | täglich |

**Offsite-Ziel (Entscheidung):** S3-API mit Object Lock und Versioning, EU, getrennte Verwaltung/Zugangsdaten vom Cluster.
Referenzimplementierung ist ein eigener **SeaweedFS**-Server an einem zweiten Standort (Object Lock getestet, OSS, mit eigener Redundanz der Platten); gleichwertig ist jeder
EU-S3-Dienst eines anderen Anbieters mit nachgewiesenem Object Lock, da nur die S3-API verwendet wird. Garage und MinIO scheiden aus (kein Object Lock bzw. Lizenz/Images).
Bevor das Ziel produktiv genutzt wird, ist der Object-Lock-Test aus E13-01 zu bestehen.

**Absicherung des Offsite-Ziels:**

- Getrennte Buckets und Zugangsdaten je Zweck (`velero`, `postgres`, `cluster`, `archive-<tenant>`); die Cluster-Zugangsdaten dürfen schreiben und lesen, aber keine Lifecycle-/Object-Lock-Konfiguration ändern und keine Objektversionen endgültig löschen.
- Versioning aktiv; nicht aktuelle Versionen werden 14 Tage vorgehalten (Schutz gegen Ransomware, die Backups im Cluster löscht).
- Verschlüsselung: Kopia-Repository-Verschlüsselung (Passwort als Secret, zusätzlich im Offline-Tresor der Betreiber hinterlegt – ohne dieses Passwort sind die Backups wertlos), Barman-Backups serverseitig verschlüsselt, TLS auf dem Transport.
- Der Archiv-Replikator arbeitet mit eigenen, nur schreibenden Zugangsdaten und legt mit **derselben Retention und demselben Modus** (Compliance in Produktion) wie das Original ab; Offsite-Löschung vor Fristende ist so ebenfalls unmöglich.

**Archiv-Replikator:** Das Backend merkt sich je Archivobjekt, ob es offsite liegt (Metadaten in der DB). Der Job (er spricht nur S3, unabhängig von der Storage-Software) kopiert fehlende Objekte (Hash-Key bleibt gleich), liest Retention-Modus und -Datum vom Original, setzt sie am Replikat, prüft den SHA-256 nach dem Kopieren und meldet Rückstand und Fehler als Metrik (Alarm in E17-04). Die Freigabe eines Belegs bleibt gültig, auch wenn die Replikation hinterherhinkt.

**Aufbewahrung der Backups (Standard, je Mandant konfigurierbar):**

| Backup | Aufbewahrung |
| --- | --- |
| Velero täglich | 30 Tage |
| Velero wöchentlich | 12 Wochen |
| PostgreSQL PITR | 30 Tage (Basis-Backups), danach nur wöchentliche Basis-Backups bis 12 Wochen |
| Archiv-Replikat | bis Ende der Aufbewahrungsfrist des Belegs (Object Lock) |

Kurze Fristen sind Absicht (DSGVO-Datenminimierung): Backups enthalten personenbezogene Daten, die nach einer Löschung noch bis zum Ablauf mitgesichert sind.
Nach einem Restore werden Löschungen und Sperren aus dem Löschprotokoll erneut angewendet (E13-09, E11-03). Die gesetzlichen Aufbewahrungsfristen erfüllt das Archiv, nicht die Rotation der Backups.

**Restore und Ziele (RTO):**

| Szenario | Ziel | Weg |
| --- | --- | --- |
| Einzelner Mandant (Namespace, Fehlbedienung) | RTO ≤ 4 h | Velero-Restore der Objekte in den Namespace, DB per PITR (CloudNativePG `recovery`), Archiv unverändert |
| Datenbank-Korruption | RTO ≤ 2 h | PITR auf Zeitpunkt vor dem Fehler |
| Ausfall eines Nodes oder einer SSD | kein Ausfall, RTO 0 | Kein Restore nötig: CloudNativePG-Failover, SeaweedFS-Replikate; nach Plattentausch Replikate neu aufbauen (Runbook E12-15) |
| Verlust des Clusters / des Standorts | RTO ≤ 48 h | Neuer Cluster (min. 3 Nodes, k3s aus etcd-Snapshot oder neu per GitOps), SeaweedFS neu aufsetzen, Velero-Restore der Cluster-Basis, danach Mandanten nacheinander (DB per Barman); Archiv-Buckets aus dem Offsite-Replikat zurückspielen (Retention wird mit übernommen) |
| Offsite-Ziel verloren | RPO-Lücke bis Neuaufbau | Neues Ziel anlegen, Velero/Barman starten neue Backups, Archiv-Replikator kopiert alles erneut |

- **Restore-Tests:** monatlich automatisiert (ein Mandant in Test-Namespace, DB-PITR, Hash-Prüfung aller Archivobjekte, Bericht), zusätzlich halbjährlich ein vollständiger Notfall-Test des Cluster-Verlusts nach Runbook (E13-07, E13-08).
- Backup-Fehler, Restore-Test-Fehler, Replikationsrückstand und ein voller Offsite-Speicher lösen Alarme aus (E17-04).
- Backups beachten Aufbewahrungs- und Löschkonzept (DSGVO).

## Datenexport (Archiv)

Der Kunde kann jederzeit ein Archiv herunterladen, das enthält:

- Stammdaten, Buchungen, Journal, Konten, Partner (maschinenlesbar: JSON/CSV + Prüfer-Export `index.xml`).
- Alle PDFs/Belege inkl. Prüfsummen (`manifest.json` mit SHA-256) und Verfahrensdokumentation.
- Chats und KI-Metadaten (optional), Benutzer/Rollen (ohne Passwörter).
- Optional signiert/verschlüsselt, Streaming-Download, Erstellung als Hintergrundjob.
