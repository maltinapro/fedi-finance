# Betrieb: Kubernetes, Helm, Backup, Export

## Deployment

- Zielplattform: Kubernetes (**k3s**, siehe [Node-Plattform](#node-plattform)). Bereitstellung mit Helm.
- Chart `fedifinance` (Backend, Frontend, AI-Gateway, DB-Cluster-CR, PVCs, Ingress, NetworkPolicy, ServiceAccount, Secret-Referenzen;
  PDFCraft optional im Namespace mit `pdfcraft.enabled`, sonst geteilter Dienst über `pdfcraft.url`, siehe [pdfcraft.md](pdfcraft.md#4-betrieb)).
- Neuer Kunde = neuer Helm-Release im Namespace `tenant-<id>`: `helm install tenant-<id> deploy/helm/fedifinance -n tenant-<id> -f values-<id>.yaml`.
  Ein Provisioning-Skript/Operator legt Namespace, Quota, Domain/Zertifikat und Release an; der Release bringt die Rauthy-Instanz des Mandanten mit (Identity je Namespace, [identity.md](identity.md), E12-17).
- Cluster-Basis (einmalig): **k3s** (mind. 3 Server-Nodes, eingebettetes etcd), **SeaweedFS** als S3-Dienst und **CloudNativePG** auf lokalen SSDs der Nodes, die ihre Daten selbst replizieren (siehe [storage.md](storage.md#6-cluster-storage)), Ingress-Controller, cert-manager, Velero, Monitoring (Prometheus/Grafana/Loki),
  PDFCraft + Valkey (geteilt, ohne Ingress; Image `ghcr.io/maltinapro/pdfcraft-backend`, Version gepinnt), später GPU Operator.
- Alle Komponenten Open Source.

## Mandanten-Lebenszyklus

1. Anlegen: Namespace, Quotas, DB, Storage, PDFCraft-Token (Secret), Rauthy-Secrets und Bootstrap (`deploy/rauthy/render-bootstrap.sh`), Helm-Release (mit Rauthy), DNS/Zertifikat; danach Branding (`apply-branding.sh`), ggf. SSO (`apply-idp.sh`) und der Inhaber als erster Benutzer (Einladungs-Mail), siehe E12-07.
2. Betrieb: Upgrades per `helm upgrade` (DB-Migrationen als Job), gestaffelte Rollouts.
3. Export: Archiv mit allen Daten (siehe unten).
4. Offboarding: Export bereitstellen, Aufbewahrungsfristen beachten, Namespace + Volumes + Backups gemäß Konzept löschen; die Archiv-Buckets mit Object Lock bleiben bis Fristende bestehen ([storage.md](storage.md#7-mandanten-offboarding-und-dsgvo)).

## Ressourcen je Mandant

Identity (E22): Statt eines anteiligen zentralen Keycloak läuft je Mandant ein Rauthy im Namespace. Messwerte aus E22-01/E22-04
(Rauthy 0.38.2, Postgres-Backend, Dev-Stack):

| Baustein | vorher (Keycloak, ein Realm je Mandant) | nachher (Rauthy je Mandant) |
| --- | --- | --- |
| Identity-Dienst | zentral ca. 0,5–1 GB (JVM) für alle Mandanten, dazu eigene Keycloak-DB; je Mandant anteilig, aber gemeinsamer Ausfall und gemeinsame Updates | Ruhe ca. **43 MiB**; Spitze bei Anmeldungen +2 × 64 MiB (Argon2id, `max_hash_threads = 2`, [identity.md](identity.md) §6) → Request 64 MiB, **Limit 256 MiB** |
| Branding-Sidecar (nginx) | – (Keycloak-Theme im Keycloak) | ca. 4 MiB → Request 16 MiB, Limit 32 MiB |
| Datenbank | eigene Keycloak-DB | Datenbank `rauthy` im CNPG-Cluster des Mandanten (wenige MB), im Barman-Backup enthalten |

Die übrigen Bausteine (Backend, Frontend, Postgres, PDFCraft-Anteil) legt E12-11 in Profilen fest.

## Node-Plattform

Stand 12/2026, Entscheidung zur Hardware ist **offen** (Spike E12-14, [decisions.md](decisions.md#offene-fragen) Nr. 16). Der Cluster ist so geschnitten, dass er auf
beiden Varianten läuft: Kubernetes und die Dienste sehen nur Linux-Nodes mit gemounteten SSDs ([storage.md](storage.md#6-cluster-storage)).

- **Kubernetes:** k3s mit drei Server-Nodes (eingebettetes etcd, HA), alle Nodes führen auch Last. Bei Wachstum Agent-Nodes dazu. Die von k3s mitgelieferten
  Komponenten (Traefik, ServiceLB, local-path) werden in E12-01 bewusst übernommen oder ersetzt. etcd-Snapshots gehen offsite (Bucket `cluster`).
- **Variante A – Mac mini (Apple Silicon) als Start-Hardware:** Je Mini läuft eine Linux-arm64-VM (ein Node), die externen SSDs hängen am Mini.
  - Virtualisierung: **Lima** mit `vmType: vz` (Apple Virtualization.framework, Apache-2.0), headless per launchd gestartet; feste Ressourcen (CPU/RAM) je VM.
    Nicht verwendet werden OrbStack (proprietär) und Tart (Lizenz nach unserem Kenntnisstand nicht OSI-konform, prüfen); UTM ist GUI-orientiert; Apples `container` startet eine VM je Container und ist kein k3s-Host.
    Natives Asahi Linux läuft nur auf M1/M2 mit eingeschränktem Support und scheidet für Produktion aus.
  - Offene Punkte (Spike E12-14): (1) **Netzwerk:** NAT-Netz der VM ist von den anderen Minis nicht erreichbar, nötig sind Bridged Networking (Lima: `socket_vmnet`) oder feste IPs; (2) **Platten:**
    die SSD wird entweder als Raw-Block-Device (Virtualization.framework, macOS 14+) oder als Image-Datei auf einem APFS-Volume in die VM gereicht;
    SMART/TRIM sieht die VM nicht, SMART-Überwachung läuft auf dem macOS-Host; (3) **Neustart nach Stromausfall:** `pmset` für Autostart, FileVault/Login so wählen, dass die VM ohne
    manuelle Anmeldung hochkommt (Sicherheitsabwägung); (4) **Latenz:** `pg_test_fsync`/`fio` auf externer SSD in der VM, danach Entscheidung (Postgres ist fsync-empfindlich);
    (5) Verbraucher-SSDs ohne Power-Loss-Protection verschleißen schneller, Platten-Vorrat und Tauschprozess einplanen.
- **Variante B – natives Linux** (Mini-PCs oder Server, arm64 oder amd64): keine VM-Schicht, Platten, SMART und Hot-Swap direkt sichtbar. Empfohlen, sobald das erste produktive Kunden-Setup
  ansteht, falls Variante A im Spike nicht überzeugt.
- **Gemischte Architektur:** Alle Images (FediFinance-Komponenten und Drittimages) müssen für `linux/arm64` und `linux/amd64` vorliegen (E12-16). Später kommen
  **Ampere-GPU-Server** (NVIDIA) als zusätzliche Worker-Nodes dazu (Taints/Tolerations, E19-02); sie speichern nur reproduzierbare Daten (Modell-Cache).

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
