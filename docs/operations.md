# Betrieb: Kubernetes, Helm, Backup, Export

## Deployment

- Zielplattform: Kubernetes (**k3s**, siehe [Node-Plattform](#node-plattform)). Bereitstellung mit Helm.
- Chart `fedifinance` (Backend, Frontend, AI-Gateway, DB-Cluster-CR, RustFS-Cluster des Mandanten (`rustfs.enabled`) samt Provisioning-Job, PVCs, Ingress, NetworkPolicy, ServiceAccount, Secret-Referenzen;
  PDFCraft optional im Namespace mit `pdfcraft.enabled`, sonst geteilter Dienst über `pdfcraft.url`, siehe [pdfcraft.md](pdfcraft.md#4-betrieb)).
- Neuer Kunde = neuer Helm-Release im Namespace `tenant-<id>`: `helm install tenant-<id> deploy/helm/fedifinance -n tenant-<id> -f values-<id>.yaml`.
  Ein Provisioning-Skript/Operator legt Namespace, Quota, Domain/Zertifikat und Release an; der Release bringt die Rauthy-Instanz des Mandanten mit (Identity je Namespace, [identity.md](identity.md), E12-17).
- Cluster-Basis (einmalig): **k3s** (mind. 3 Server-Nodes, eingebettetes etcd), **CloudNativePG** (nur der Operator) und StorageClasses für die lokalen Platten auf den SSDs der Nodes, Ingress-Controller, cert-manager, Velero, Monitoring (Prometheus/Grafana/Loki),
  PDFCraft + Valkey (geteilt, ohne Ingress; Image `ghcr.io/maltinapro/pdfcraft-backend`, Version gepinnt), später GPU Operator.
- Zustandsbehaftete Dienste gehören **nicht** zur Cluster-Basis, sondern zum Mandanten-Release: PostgreSQL (CloudNativePG-Cluster) und der **RustFS-Cluster** (3 Pods, Erasure Coding) laufen je Mandant im eigenen Namespace und verteilen ihre Daten selbst
  (siehe [storage.md](storage.md#6-cluster-storage)); es gibt keinen gemeinsamen S3-Cluster im Namespace `storage`.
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

Stand 12/2026: **Tendenz des Maintainers (12.12.2026): stromsparende 1-HE-Server Dell PowerEdge R350 (bzw. R360/R340) mit einem CPU-Sockel und 8×2,5″-SFF-Schächten,
natives Linux (Variante B), keine Mac minis; Start mit drei Servern, danach nach Bedarf weitere gleichartige Server (Scale-out statt großer Server)** (ersetzt die zuvor genannten R640 mit 2 Sockeln und 4×3,5″-LFF). Modell und Ausstattung werden nach der
Hardware-Abnahme in E12-14 festgelegt ([decisions.md](decisions.md#offene-fragen) Nr. 16). Kubernetes und die Dienste sehen nur Linux-Nodes mit gemounteten SSDs
([storage.md](storage.md#6-cluster-storage)); Folgen für den S3-Dienst und Schachtbelegung in [E23 Zielhardware](epics/E23-s3-rustfs.md#zielhardware).

- **Kubernetes:** k3s mit drei Server-Nodes (eingebettetes etcd, HA), alle Nodes führen auch Last. Bei Wachstum kommen weitere Server als **Agent-Nodes** dazu
  (etcd bleibt auf den ersten drei; ab ca. 7–10 Nodes optional auf 5 Server-Nodes erhöhen), siehe [Wachstum](#wachstum-weitere-nodes). Die von k3s mitgelieferten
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

  **Bestellkonfiguration R350 8×SFF (Vorschlag, je Server gleich, beim Händler prüfen):**

  | Baugruppe | Auswahl | Begründung |
  | --- | --- | --- |
  | CPU | **Xeon E-2336** (6 Kerne/12 Threads, 65 W TDP); günstiger E-2334 (4/8, 65 W), mehr Reserve E-2378 (8/16, 65 W) | 65-W-Modelle, viele kleine Pods je Mandant profitieren von Threads; „G“-Modelle (80–95 W) nicht nötig |
  | RAM | **4× 32 GB DDR4-3200 ECC UDIMM = 128 GB** (Minimum 2× 32 GB, später gleiche Module nachrüsten) | RAM begrenzt die Mandantenzahl; RDIMMs passen nicht |
  | Controller | **HBA355i** (alternativ PERC H755 mit Non-RAID-Laufwerken); kein S150 | Platten einzeln sichtbar, SMART |
  | System | 2× 480 GB Enterprise-SATA-SSD (Schacht 0+1, mdadm RAID 1) | BOSS nicht nötig, PCIe-Slot bleibt frei |
  | `disk1` PostgreSQL | 1× 1,92 TB Enterprise-SATA-SSD „Mixed Use“ (ca. 3 DWPD) mit Power-Loss-Protection | fsync- und schreiblastig |
  | `disk2` RustFS | 1× 3,84 TB Enterprise-SATA-SSD „Read Intensive“ (ca. 1 DWPD) mit Power-Loss-Protection | 3 Nodes × 3,84 TB mit EC 2+1 ≈ 7,7 TB nutzbar |
  | Netzwerk | Onboard 2× 1 GbE (Uplink), **PCIe 2× 10 GbE SFP+ Low-Profile** (Broadcom 57412 oder Intel X710-DA2), DAC-Kabel; Switch mit 8× SFP+, lüfterlos | 10 GbE für EC/Heal zwischen den Nodes, Switch reicht für Wachstum |
  | Netzteil | **2× 600 W Platinum Hot-Plug** (redundant; 700 W Titanium, falls gleich teuer) | Ausfallsicherheit, gute Effizienz bei Teillast |
  | Verwaltung | **iDRAC9 Enterprise**, eigener Management-Port; **TPM 2.0** | Fernkonsole; LUKS-Entsperrung |
  | Sonstiges | Schienen (ReadyRails), alle 8 Laufwerksrahmen | spätere Platten ohne Nachkauf von Rahmen |

  Erwartete Leistungsaufnahme im Leerlauf ca. 40–55 W je Server (Schätzung, in E12-14 messen). Die SSD-Größen hängen von E12-11 ab; freie Schächte erlauben Nachrüsten.

  Weitere Punkte (Vorschlag, in E12-14 bestätigen):
  - **Warum R350 statt größerer Server (z. B. R6515, R640):** geringe Leistungsaufnahme (Leerlauf grob 35–60 W je Server statt ca. 80–130 W; bei drei Servern
    rund 1 000–2 000 kWh im Jahr weniger, Schätzung, in E12-14 messen) und gut gebraucht erhältlich. Das RAM-Limit je Server wird durch weitere Nodes
    ausgeglichen, nicht durch größere Server. R360 (DDR5) ist gebraucht seltener; R340 nur mit 64 GB, daher nur, wenn günstig.
  - **RAM voll ausbauen** (4× 32 GB = 128 GB bei R350/R360; R340 nur 64 GB): Weil jeder Mandant eigene PostgreSQL-, RustFS- und Rauthy-Instanzen hat, ist RAM je Node
    die knappste Ressource. Grobe Schätzung (E12-11 misst): Profil S ca. 1,5 GiB Requests je Mandant im Cluster (u. a. 3× PostgreSQL, 3× RustFS, Rauthy, Backend),
    also ca. 0,5 GiB je Node; bei einem ausgefallenen Node müssen die zwei übrigen die verschiebbaren Pods tragen → Auslastung unter ca. 2/3 planen.
    Größenordnung: ca. 100 kleine Mandanten auf drei Nodes mit je 128 GB, ca. die Hälfte mit 64 GB; jeder weitere Node erhöht die Kapazität. CPU (8 Kerne je Node)
    ist bei Buchhaltungslast nachrangig; eine 65-W-CPU (Xeon E-2334/E-2336/E-2378 statt E-2388G mit 95 W) genügt.
  - Strom sparen: BIOS-Profil „Performance per Watt (OS)“, Platinum-Netzteile mit kleiner Leistung (z. B. 2× 450–600 W), nur benötigte SSDs bestücken,
    10 GbE über SFP+ mit DAC-Kabeln statt 10GBase-T (weniger Watt je Port).
  - Controller **HBA330** (R340) bzw. **HBA355i** (R350/R360) oder PERC im HBA-/Non-RAID-Modus (kein Hardware-RAID, die Dienste replizieren selbst); kein
    Chipsatz-Software-RAID (PERC S140/S150) verwenden. System auf **zwei Schächten mit Software-RAID 1** (mdadm), damit beide PCIe-Slots frei bleiben
    (alternativ BOSS-S1 bzw. BOSS-N1 beim R360, belegt aber einen Slot).
  - Enterprise-SATA/SAS-SSDs mit Power-Loss-Protection (fsync für PostgreSQL), Größe nach E12-11; ein Ersatz-SSD im Lager.
  - **10-GbE-Karte** (Low-Profile, 2× SFP+) in einem PCIe-Slot und ein sparsamer, lüfterloser SFP+-Switch für den Verkehr zwischen den Nodes (ab dem vierten
    Node nötig, bei drei Nodes auch schon empfohlen) (Onboard nur 2× 1 GbE, die für Management/Uplink
    bleiben); iDRAC in getrenntem Management-Netz; **redundante Netzteile**; TPM 2.0 für das Entsperren der LUKS-Platten (Alternative Clevis/Tang).
  - Zu prüfen (Spike E12-14): `pg_test_fsync`/`fio` auf den Daten-SSDs, Autostart nach Stromausfall (BIOS „AC Power Recovery“), SMART durch den Controller,
    Firmware-Updates (iDRAC/Lifecycle Controller), Leistungsaufnahme und Lautstärke (1HE, Aufstellort/Rack, USV-Dimensionierung).
- **Gebraucht kaufen:** alle Server gleiches Modell und gleiche Ausstattung (auch spätere), Controller HBA330/HBA355i, Laufwerksrahmen, Schienen, zwei Netzteile,
  „iDRAC9 Enterprise“ (sonst keine Fernkonsole), Händler mit Gewährleistung; SSDs neu oder als Enterprise-SSD mit geprüftem SMART-Verschleiß; Ersatzteile auf Lager.
- **Variante A – Mac mini (Apple Silicon), nur noch Rückfall:** je Mini eine Linux-arm64-VM per **Lima** (`vmType: vz`) mit externen SSDs. Wird nicht weiter verfolgt;
  offene Punkte wären Bridged Networking (`socket_vmnet`), Raw-Disk statt Image-Datei, fsync-Latenz in der VM, Autostart/FileVault, SMART nur auf dem macOS-Host
  und Verbraucher-SSDs ohne Power-Loss-Protection.
- **Architektur:** Mit den R3x0 ist der Cluster reines `linux/amd64`; alle Images (FediFinance und Drittimages) müssen für amd64 vorliegen, arm64 ist optional
  (E12-16, z. B. für spätere arm64-Nodes). Später kommen **Ampere-GPU-Server** (NVIDIA) als zusätzliche Worker-Nodes dazu (Taints/Tolerations, E19-02); sie speichern nur
  reproduzierbare Daten (Modell-Cache). Die 1-HE-Single-Socket-Server nehmen keine GPU auf (zwei Slots, einer für 10 GbE).

### Wachstum: weitere Nodes

Start mit drei Servern, dann einzeln weitere Server dazu (Scale-out). Das passt zur Topologie „alles je Mandant“: Ein Mandant belegt drei Nodes
(je eine PostgreSQL-Instanz und ein RustFS-Pod pro Node, Anti-Affinity); welche drei, entscheidet der Scheduler beim Anlegen.

- **Neuer Node:** gleiches Modell, Host-Setup per Skript (E12-14), `k3s agent` tritt bei, Platten unter denselben Pfaden (`disk1`, `disk2`); keine Änderung an
  bestehenden Mandanten. Ein Neustart oder Umzug bestehender Mandanten ist nicht nötig.
- **Platzierung:** Lokale PVs binden einen Pod an seinen Node (`WaitForFirstConsumer`). Bestehende Mandanten bleiben, wo sie sind; **neue Mandanten** landen
  bevorzugt auf den leereren Nodes (Pod-Topology-Spread bzw. Scoring nach freiem RAM). Für RustFS und PostgreSQL gilt: drei Pods auf drei verschiedenen Nodes.
- **Verschieben** eines Mandanten auf einen anderen Node (z. B. um einen vollen Node zu entlasten): PostgreSQL per CloudNativePG (neues Replikat auf dem neuen Node,
  altes entfernen), RustFS per Decommission/neuem Pool ([E23](epics/E23-s3-rustfs.md#topologie-ein-rustfs-cluster-je-mandant)); Runbook in E12-15, kein Muss beim Wachstum.
- **Ausfallreserve:** Mit N Nodes muss die Last eines ausgefallenen Nodes auf die übrigen passen (Auslastung je Node unter (N−1)/N, bei 3 Nodes ca. 2/3, bei 6 Nodes ca. 5/6).
  Ab vier Nodes kann ein ausgefallener Node durch einen anderen ersetzt werden: Die betroffenen Mandanten bauen ihr drittes Replikat (PostgreSQL) bzw. ihr drittes
  Laufwerk (RustFS: neues PV auf dem freien Node, danach Heal; die Pods sind über lokale PVs an Nodes gebunden) neu auf, statt zu warten.
- **Steuerung:** etcd bleibt auf den ersten drei Server-Nodes; ab ca. 7–10 Nodes optional auf 5 Server-Nodes erhöhen. Netzwerk: SFP+-Switch mit genug Ports einplanen.
- **Wann ein neuer Node:** Alarm bei RAM-Requests > ca. 60 % des Clusters oder Plattenfüllstand > 70 % (E17-04, Profile in E12-11).

## Backup und Restore

Entscheidungen (11/2026), Begründung der Storage-Seite in [storage.md](storage.md#8-offsite-backup-und-archiv-replikat):

- **PostgreSQL** (WAL, PITR) sichert **CloudNativePG/Barman**; das **Archiv** (RustFS-Buckets mit Object Lock) sichert ein eigener Replikationsjob; **Velero** sichert nur Kubernetes-Objekte, keine Volume-Daten (es gibt keine CSI-Snapshots auf lokalen PVs; Velero sichert auch keine S3-Objekte). Jeder Dienst sichert also seine Daten selbst.
- **Offsite ist Pflicht:** Alle Backups liegen in einem anderen Fehlerbereich als der Cluster (anderer Standort, in der EU, eigene Zugangsdaten). Die Replikation im Cluster (CloudNativePG, RustFS-Erasure-Coding) ist kein Backup.
- Regel **3-2-1**: Live-Daten (Cluster, repliziert) + Offsite-Kopie auf einem zweiten System; zusätzlich schützt Versioning/Object Lock im Offsite-Ziel vor Ransomware und Fehlbedienung.

| Ebene | Werkzeug | Inhalt | Ziel (Offsite) | Rhythmus / RPO |
| --- | --- | --- | --- | --- |
| Kubernetes-Objekte | **Velero** (nur Objekte, kein Volume-Backup; optional Kopia-Dateibackup für einzelne nicht reproduzierbare PVCs, die kein hostPath-Volume sind) | Manifeste, CRs (CloudNativePG, Helm-Release-Werte), Secrets | Bucket `velero` | täglich (Nacht), RPO 24 h |
| PostgreSQL (Mandanten-DBs inkl. Rauthy-DB) | CloudNativePG: Barman-Cloud-Plugin, fortlaufende WAL-Archivierung, Basis-Backup täglich | Datenbanken, PITR | Bucket `postgres` | RPO ≤ 5 min (`archive_timeout` 5 min) |
| Dokumentenarchiv | **Archiv-Replikator** (CronJob des Backends, siehe unten) | `archive`-Bucket (PDFs/XML/Snapshots mit Retention) und `data/uploads/` | Bucket je Mandant mit Object Lock | RPO ≤ 15 min nach Freigabe, Alarm bei > 1 h Rückstand |
| Reine Daten | Logischer Export (E13-04), unabhängig von Kubernetes | Portable Sicherung | auf Anforderung | – |
| Cluster-Steuerung | k3s-etcd-Snapshots (S3-Upload), Cluster-Konfiguration per GitOps/Velero | Cluster-Zustand | Bucket `cluster` | täglich |

**Offsite-Ziel (Entscheidung):** S3-API mit Object Lock und Versioning, EU, getrennte Verwaltung/Zugangsdaten vom Cluster.
Referenzimplementierung ist ein eigener **RustFS**-Server an einem zweiten Standort (Object Lock getestet, OSS, mit eigener Redundanz: mindestens zwei Platten mit Erasure Coding oder zwei Server; ein Betreiber-Ziel mit einem Offsite-Bucket je Mandant); gleichwertig ist jeder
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
| Ausfall eines Nodes oder einer SSD | kein Ausfall, RTO 0 | Kein Restore nötig: CloudNativePG-Failover, RustFS-Erasure-Coding je Mandant; nach Plattentausch Heal aller Mandanten (Runbook E12-15) |
| Verlust des Clusters / des Standorts | RTO ≤ 48 h | Neuer Cluster (min. 3 Nodes, k3s aus etcd-Snapshot oder neu per GitOps), Velero-Restore der Cluster-Basis, danach Mandanten nacheinander: RustFS-Cluster der Mandanten mit dem Mandanten-Release neu aufsetzen, DB per Barman, Archiv aus dem Offsite-Replikat (Retention wird mit übernommen) |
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
