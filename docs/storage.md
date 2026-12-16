# Storage: S3 für die Anwendung, selbstreplizierende Dienste auf lokalen SSDs

> Arbeitsstand, kein Rechtsrat. Die Aussagen zu GoBD und DSGVO vor Produktivstart von der Steuer-/Rechtsberatung prüfen lassen
> (siehe [compliance.md](compliance.md#technische-umsetzung-der-unveränderbarkeit-dokumentenarchiv)).

Dieses Dokument bündelt die Entscheidungen zum Storage (Stand 12/2026). Historie: bis 12/2026 war SeaweedFS vorgesehen, davor
Rook-Ceph, siehe [decisions.md](decisions.md#änderungsprotokoll) und [E23](epics/E23-s3-rustfs.md). Die **Anwendung kennt nur S3**: Sie spricht die S3-API
und weiß nichts von RustFS oder PVCs für Dokumente. Welche Software den S3-Dienst bereitstellt, ist Betreiber-Sache
(im Zielcluster und in der Dev-Umgebung RustFS, in Tests RustFS per Testcontainers). Der Start erfolgt
mit **mindestens drei Nodes** (k3s, [operations.md](operations.md#node-plattform)); jeder Node hat lokale SSDs, und **jeder
zustandsbehaftete Dienst verteilt seine Daten selbst** (PostgreSQL über CloudNativePG, S3 über RustFS mit Erasure Coding).

## 1. Entscheidungen im Überblick

| # | Entscheidung |
| --- | --- |
| S1 | **Dokumente liegen ausschließlich in S3**, nie in der Datenbank und nicht auf PVCs. Die DB hält nur Metadaten (Hash, Key, Zeitstempel, Frist). Es gibt kein PVC-Backend für Dokumente. |
| S2 | **Zwei Buckets je Mandant:** `data` für aktuelle/Arbeitsdaten (veränderlich, löschbar) und `archive` für freigegebene Belege (Object Lock, unveränderbar). |
| S3 | Die Anwendung ist **S3-Provider-neutral** (Endpoint, Region, Bucketnamen, Zugangsdaten per Konfiguration; Path-Style einstellbar). Voraussetzung an den Provider: Versioning und Object Lock (Compliance und Governance) für den Archiv-Bucket. |
| S4 | **Zugangsdaten** je Bucket als Kubernetes-Secret im Mandanten-Namespace, bereitgestellt von einem Operator/Provisioner, nicht vom Helm-Chart und nicht von Hand. Im Zielcluster legt ein Provisioning-Job (Helm-Hook) im Mandanten-Namespace beide Buckets und die Benutzer im RustFS-Cluster des Mandanten an; als Code in [`deploy/rustfs/`](../deploy/rustfs/README.md) (`provision-tenant.sh`, E23-03, [Abschnitt 5](#5-zugangsdaten-und-provisioning)). |
| S5 | Object-Lock-Modus im Archiv: **Compliance** in Produktion, **Governance** in Dev/Test (Helm-Wert); Retention wird erst bei der Freigabe gesetzt und läuft bis Fristende. |
| S6 | Buckets gehören nicht zum Lebenszyklus der Anwendung; der Archiv-Bucket überlebt das Offboarding bis Fristende. Weil der S3-Cluster im Mandanten-Namespace läuft, bleibt der Namespace dafür im **Archivmodus** (nur RustFS, Löschschutz per Admission-Policy, PVs mit `Retain`), siehe [E23](epics/E23-s3-rustfs.md#topologie-ein-rustfs-cluster-je-mandant) und E12-10. |
| S7 | **Kein gemeinsamer Block-Storage-Layer** (kein Ceph, kein Longhorn als Standard): Daten liegen auf lokalen SSDs der Nodes (mind. zwei je Node, Plattentausch im Betrieb); **PostgreSQL** repliziert über CloudNativePG, **S3** über **RustFS** (Open Source, Apache-2.0, Erasure Coding, in Dev und Produktion dieselbe Software). Ceph und Longhorn bleiben dokumentierte Alternativen ([Abschnitt 6](#6-cluster-storage)). |
| S8 | **Offsite-Backup ist Pflicht:** Barman (PostgreSQL), Archiv-Replikator und Velero (nur Kubernetes-Objekte) schreiben in ein S3-Ziel mit Object Lock an einem anderen Standort (Referenz: RustFS), EU, verschlüsselt. Replikation im Cluster ist kein Backup. |
| S9 | **Ein RustFS-Cluster je Mandanten-Namespace** (Entscheidung 12.12.2026, ersetzt den gemeinsamen Cluster im Namespace `storage`): drei Pods je Mandant (einer je Node, Erasure Coding 2+1), Laufwerke als lokale PVs auf der gemeinsamen Platte `disk2`, Teil des Mandanten-Releases mit eigener, je Mandant überschreibbarer Version. Grund: Updates, Ausfälle und Root-Zugänge betreffen nur einen Mandanten, wie bei PostgreSQL (CloudNativePG je Mandant) und Rauthy. Möglich, weil RustFS im Leerlauf nur ca. 25 MiB je Pod braucht. Ein gemeinsamer Cluster bleibt über den S3-Vertrag (Abschnitt 2) als Option (`s3.endpoint`). Belege (Speicherbedarf, Scanner-Last, Upgrade): [E23-01 Punkt 3](epics/E23-s3-rustfs.md#ergebnisse-e23-01); Details und Grenzen: [E23 Topologie](epics/E23-s3-rustfs.md#topologie-ein-rustfs-cluster-je-mandant). |

## 2. S3-Vertrag der Anwendung

Konfiguration des Backends (Umgebungsvariablen, vom Helm-Chart gesetzt; Werte unter `s3.*`):

| Einstellung | Bedeutung |
| --- | --- |
| `S3_ENDPOINT`, `S3_REGION`, `S3_FORCE_PATH_STYLE` | Endpoint des S3-Dienstes (im Cluster der Service `s3` des RustFS-Clusters im eigenen Namespace, z. B. `http://s3.tenant-<id>.svc:9000`), Region (bei RustFS beliebig, z. B. `us-east-1`), Path-Style (bei RustFS `true`) |
| `S3_CA_BUNDLE` (optional) | CA für interne TLS-Zertifikate |
| `S3_DATA_BUCKET`, `S3_ARCHIVE_BUCKET` | Bucketnamen (aus der Bucket-ConfigMap/dem Provisioning) |
| Zugangsdaten `data` / `archive` | je Bucket ein eigenes Secret mit `AWS_ACCESS_KEY_ID` und `AWS_SECRET_ACCESS_KEY`; als Env oder Datei gemountet, nie im Image oder im Repo |
| `S3_ARCHIVE_OBJECT_LOCK_MODE` | `COMPLIANCE` (Produktion) oder `GOVERNANCE` (Dev/Test) |

Umgesetzt (E04-01) ist bisher nur der Bucket `data` für Logo und Unterschrift: `FEDIFINANCE_S3_ENDPOINT`,
`FEDIFINANCE_S3_REGION` (Standard `us-east-1`), `FEDIFINANCE_S3_FORCE_PATH_STYLE` (Standard `true`),
`FEDIFINANCE_S3_DATA_BUCKET`, `FEDIFINANCE_S3_DATA_ACCESS_KEY_ID`, `FEDIFINANCE_S3_DATA_SECRET_ACCESS_KEY` (oder `…_FILE`);
das Chart bildet die Secret-Schlüssel `AWS_ACCESS_KEY_ID`/`AWS_SECRET_ACCESS_KEY` darauf ab. Ohne Endpoint startet das
Backend ohne Dateiablage (Uploads antworten 503). Die Signatur (AWS SigV4) ist im Backend selbst mit `ring` umgesetzt
(`api/src/storage.rs`), ohne weiteren S3-Client ([decisions.md](decisions.md)); Archiv-Bucket, Startup-Prüfung und
`ArchiveStore` folgen mit E08-01.

Chart-Werte (E12-04): `s3.endpoint`, `s3.region`, `s3.forcePathStyle`, `s3.data.{bucket,existingSecret}`,
`s3.archive.{bucket,existingSecret,objectLockMode}`. Das Chart verwendet immer `existingSecret`/ConfigMap-Verweise; wie diese
entstehen (Operator, External Secrets, Handarbeit in Dev), ist dem Chart egal.

- **Startup-Prüfung:** Das Backend prüft beim Start, ob beide Buckets erreichbar sind und der Archiv-Bucket Versioning und Object Lock aktiv hat. Sonst startet es nicht (im Dev-Modus nur Warnung).
- **Storage-Abstraktion** im Backend (E08-01) mit zwei Rollen, `DataStore` und `ArchiveStore`; der `ArchiveStore` bietet nur „anlegen“ und „lesen“, keinen Code-Pfad zum Überschreiben oder Löschen.
- **Mandantentrennung:** Jeder Mandant hat eine eigene Instanz im eigenen Namespace mit eigenen Buckets und eigenen Zugangsdaten. Es gibt keine geteilten Buckets; die Trennung kommt aus Namespace, Buckets und Zugangsdaten, nicht aus Key-Präfixen.
- **Tests/Dev:** RustFS in `deploy/dev/compose.yaml` (dieselbe Software wie im Zielcluster; die Dev-Umgebung bildet **einen Mandanten** ab: ein Container im Single-Drive-Modus, der Single-Drive-Modus unterstützt Versioning und Object Lock; im Zielcluster hat jeder Mandant einen eigenen Cluster mit drei Pods, S9). `make dev` legt über `deploy/dev/init-s3.sh` mit `deploy/rustfs/provision-tenant.sh` (E23-03, §5) dieselbe Bucket-Aufteilung wie die Produktion an: den Bucket `fedifinance` als `data`-Bucket (Benutzer `fedifinance-data`) und `fedifinance-archive` als `archive`-Bucket mit Versioning und Object Lock (Benutzer `fedifinance-archive`, Modus `GOVERNANCE`, damit Dev-Daten wieder verschwinden können). `make dev-check-s3` prüft den Schutz des Archiv-Buckets mit den Dev-Zugangsdaten (`deploy/rustfs/check-archive.sh`: Löschen und Verkürzen der Frist werden abgelehnt, der Data-Benutzer hat keinen Zugriff auf das Archiv). `make run` nutzt den Data-Benutzer. Die Konsole ist unter <http://127.0.0.1:9001/rustfs/console/index.html> erreichbar (Login `fedifinance-admin`, Secret `S3_ADMIN_SECRET_KEY`). Gemessener Leerlauf nach dem Provisioning (`docker stats`, `rustfs/rustfs:1.0.7`): rund 31 MiB RAM, 0,03 % CPU. Das Volume heißt `rustfs-data`; das Volume der früheren Dev-Umgebung (`fedifinance-dev_s3-data`) räumt `docker volume rm fedifinance-dev_s3-data` weg.
  **Backend-Tests** starten RustFS per Testcontainers (`fedifinance_infra::testing::TestS3`, E23-05): Die Image-Version steht in `RUSTFS_IMAGE` und muss `deploy/dev/compose.yaml` entsprechen
  (Test `infra/tests/rustfs_image.rs`), Buckets (auch der Archiv-Bucket mit Versioning und Object Lock) legt `TestS3` per `rc` an ([backend.md](backend.md)).

## 3. Bucket `data` (aktuelle Daten)

Für alles, was noch nicht oder nicht endgültig archiviert ist. Versioning aus, Löschen erlaubt, Lifecycle-Regeln räumen auf.

| Präfix | Inhalt | Aufbewahrung im Bucket |
| --- | --- | --- |
| `uploads/` | Hochgeladene Belege in Quarantäne bis Virenscan und Typprüfung bestanden sind (E08-02) | bis zur Übernahme ins Archiv, sonst 30 Tage |
| `previews/` | PDF-Vorschauen und Entwürfe aus PDFCraft (nicht GoBD-relevant, [pdfcraft.md](pdfcraft.md)) | 7 Tage |
| `exports/` | Kundenexporte (E13-04), Download per zeitlich begrenztem Link | 7 Tage |
| `tmp/` | Zwischenergebnisse (z. B. OCR, Import) | 1 Tag |
| `branding/` | Logo und Unterschriftsbild des Unternehmens (`branding/logo/<sha256>`, `branding/signature/<sha256>`, E04-01); jede Stammdatenversion verweist per SHA-256 auf ihr Bild | unbegrenzt; alte Bilder bleiben für ältere Versionen erhalten |
| `documents/` | Anhänge (PDF, XML) von Belegen, die Partner per Föderation zustellen oder empfangen (`documents/outgoing/<id>/<n>`, `documents/incoming/<id>/<n>`, E05-08); die Metadaten samt SHA-256 liegen in der Datenbank | unbegrenzt; bis zur Übernahme ins Archiv (E10) |
| `ai/` | Quelldokumente/Anhänge für die KI-Indexierung, wenn nicht aus dem Archiv gelesen, sowie Mandanten-Adapter (E14, E16) | solange nötig, mandantenbezogen löschbar |

- Alles hier außer `branding/` ist **ersetzbar oder reproduzierbar** und unterliegt nicht der Aufbewahrungspflicht; Löschwünsche (DSGVO) lassen sich sofort umsetzen.
- **Übergang zum Archiv:** Ein hochgeladener Beleg wird nach bestandener Prüfung unverändert (gleicher SHA-256) in den Archiv-Bucket geschrieben, anschließend wird die Quarantäne-Kopie gelöscht. Eingangsbelege müssen zeitnah archiviert werden (GoBD): Bis dahin gilt der `uploads/`-Stand als nicht archiviert; Fristen und Alarm bei zu langer Verweildauer in E08-02.
- Lifecycle-Regeln und Lösch-Rechte (kein Object Lock) sind der Grund für die Trennung: Im Archiv-Bucket lassen sich keine temporären Daten ablegen, ohne sie unlöschbar zu machen.
- Backup: nur `uploads/` (noch nicht archivierte Originale) und `branding/` (Stammdaten) werden offsite gesichert, der Rest ist flüchtig ([Abschnitt 8](#8-offsite-backup-und-archiv-replikat)).

## 4. Bucket `archive` (Object Lock)

- **Name** `<prefix>-<tenant>-archive`; Versioning und Object Lock werden **beim Anlegen des Buckets** aktiviert (nachträglich geht das nur eingeschränkt und provider-abhängig).
- **Keys** hash-adressiert: `sha256/<erste zwei Hex-Zeichen>/<sha256>`; PDF, eingebettetes XML und Render-Snapshot sind
  getrennte Objekte. Gleicher Inhalt = gleicher Key (idempotent).
- **Retention** wird bei der Freigabe gesetzt (`PutObject` mit Mode und `RetainUntilDate`), nie bei Entwürfen oder Vorschauen
  (diese liegen im `data`-Bucket). `RetainUntilDate` = Ende der Aufbewahrungsfrist (Jahresende der Entstehung +
  Frist, [compliance.md](compliance.md#aufbewahrungsfristen-richtwerte-deutschland)) plus Sicherheitsreserve. Eine Retention
  kann nur verlängert, nie verkürzt werden (z. B. bei Fristverlängerung); für Prüfungen/Streitfälle ist ein **Legal Hold** möglich.
- **Modus:** Compliance (Produktion): auch Admins können vor Ablauf nicht löschen oder ändern. Governance (Dev/Test): nur mit
  besonderem Recht umgehbar, damit Testdaten wieder entfernt werden können. Helm-Wert `s3.archive.objectLockMode`.
- **Berechtigungen:** Die Archiv-Credentials (Vorlage `deploy/rustfs/policies/archive.json`, Test `tests/s3_policies.rs`) erlauben
  nur auf dem Bucket `ListBucket`, `ListBucketVersions`, `GetBucketVersioning` und `GetBucketObjectLockConfiguration` (die beiden
  letzten braucht die Startup-Prüfung aus E08-01) und auf den Objekten `GetObject`, `GetObjectVersion`, `PutObject`,
  `PutObjectRetention`, `GetObjectRetention`, `PutObjectLegalHold` und `GetObjectLegalHold` (Legal Hold für Prüfungen/Streitfälle).
  Bewusst **nicht**: `DeleteObject*`, `BypassGovernanceRetention`, `PutBucket*` (u. a. `PutBucketLifecycle`,
  `PutBucketObjectLockConfiguration`) und `s3:*`. `deploy/rustfs/check-archive.sh` prüft das mit den echten Zugangsdaten
  (Löschen der Version und Verkürzen der Frist scheitern; Stand E23-03, gegen `rustfs/rustfs:1.0.7`, im Cluster in E12-04 zu wiederholen).
- **Befund Rechte:** In RustFS belegt (E23-01 Punkt 4, gegen `rustfs/rustfs:1.0.7`): Löschen einer gesperrten Version (auch mit Bypass), Verkürzen der Retention, Moduswechsel auf Governance und das Aussetzen von Versioning werden abgelehnt (`AccessDenied` bzw. `InvalidBucketState`); mit den Archiv-Zugangsdaten werden außerdem Änderungen an Lock, Versioning und Lifecycle des Buckets mit `AccessDenied` abgelehnt (Vorab-Test vom 09.12.2026; `check-archive.sh` prüft Löschen und Verkürzen der Frist laufend).
- **Sicherheitsgrenze:** RustFS setzt Object Lock im Server durch (die Retention steht in den Objekt-Metadaten auf jedem Laufwerk). Root kann über S3 und Admin-API gesperrte Versionen nicht löschen (getestet, E23-01 Punkt 5: `rc bucket remove --force`, `?force-delete=true` und Löschen ohne Versions-ID legen höchstens einen Delete-Marker an oder werden mit `BucketNotEmpty`/`Access Denied` abgelehnt). Die Admin-API liegt aber auf demselben Port 9000 wie S3. Deshalb gilt je Mandant:
  - Der Root-Zugang liegt als Secret `s3-root` nur im Mandanten-Namespace und gilt nur für dessen Cluster; gemountet wird er nur in die RustFS-Pods und den Provisioning-Job, nicht ins Backend (der Backend-ServiceAccount darf keine Secrets lesen).
  - Eine NetworkPolicy lässt Port 9000 nur vom Backend (inkl. Archiv-Replikator), vom Provisioning-Job und von den RustFS-Pods untereinander zu; die Konsole (9001) ist aus, es gibt keinen Ingress (NetworkPolicy auf echtem Kubernetes noch zu prüfen, E12-04).
  - **Nicht geschützt** ist, wer Dateisystemzugriff auf `disk2` hat, per `exec` in einen RustFS-Pod gelangt oder auf dem Host PVs bzw. Verzeichnisse löscht: Das umgeht die Sperre. Dieser Zugriff ist nur Betreibern erlaubt (`reclaimPolicy: Retain`, Löschschutz im Archivmodus, [Abschnitt 7](#7-mandanten-offboarding-und-dsgvo)); zusätzlich schützt das Offsite-Replikat mit Object Lock bei einer unabhängigen Instanz ([Abschnitt 8](#8-offsite-backup-und-archiv-replikat)).
- **Produktionsreife:** Das Verhalten von Retention bei Neustart, Laufwerk leeren mit Heal, Rolling Upgrade und Decommission ist in [E23-01](epics/E23-s3-rustfs.md#ergebnisse-e23-01) (Punkte 4, 5, 8, 9, 11) belegt (Docker-Cluster mit drei Nodes). **Offen** bleibt der Nachweis auf echter Hardware und im echten Kubernetes (gezogene SSD, NetworkPolicy, Langzeitbetrieb des Scanners) mit dem Object-Lock-Test aus E13-01 gegen den Cluster (E12-04, E12-15). Stündliche Lifecycle-Regeln gibt es erst ab RustFS 1.1.0 (1.0.7 antwortet mit HTTP 426); bis dahin ist die kürzeste Frist ein Tag.
- **Ablauf bei Freigabe:** Beleg rendern → Objekte mit Retention im Archiv ablegen → DB-Transaktion (Belegnummer, Metadaten) committen.
  Scheitert das Ablegen, wird zurückgerollt (keine Lücke). Scheitert der DB-Commit nach dem Ablegen, bleibt ein gesperrtes,
  aber unschädliches Waisenobjekt (hash-adressiert, wird bei erneuter Freigabe wiederverwendet); ein Job meldet Waisen.
- **Löschen:** Nach Fristende wird nicht automatisch gelöscht, sondern ein Löschvorschlag mit Freigabe erzeugt (E08-06, E11-03);
  erst danach darf der Lifecycle die Objektversionen entfernen.
- **Integrität:** periodischer Hash-Abgleich Objekt ↔ DB (E08-04), Hash-Kette (E08-05).
- **Ohne Object Lock** (Provider kann es nicht) ist das Archiv nur anwendungsseitig write-once und damit deutlich schwächer;
  das ist nur für Dev/Test erlaubt (Startup-Prüfung, siehe oben) und nicht für Produktion.

## 5. Zugangsdaten und Provisioning

Ziel: Niemand tippt Zugangsdaten ab. Der Provisioning-Job des Mandanten legt Buckets und Benutzer in dessen eigenem RustFS-Cluster an und schreibt die Zugangsdaten als Secret in den Mandanten-Namespace.

| Schritt | Werkzeug | Ergebnis im Namespace `tenant-<id>` |
| --- | --- | --- |
| `data`-Bucket | **Provisioning-Job** (Helm-Hook im Mandanten-Namespace, E12-07; Image `rustfs/rustfs`, das `rc` enthält): führt `provision-tenant.sh` mit dem Root-Zugang aus `s3-root` gegen den RustFS des Mandanten aus und legt den Bucket (ohne Versioning/Object Lock, Lifecycle-Regeln, Quota) und einen Benutzer mit Rechten nur auf diesen Bucket an; die Secrets und die ConfigMap schreibt der Job per ServiceAccount mit RBAC nur für diese Objekte | Secret `fedifinance-s3-data` (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`), ConfigMap mit Bucketname und Endpoint |
| `archive`-Bucket | derselbe Job: Bucket **mit Object Lock und Versioning**, eigener Benutzer mit eingeschränkten Rechten (siehe Abschnitt 4) | Secret `fedifinance-s3-archive` (gleiches Format), ConfigMap mit Bucketname |

- **Ein Weg für beide Buckets:** Es gibt keinen Bucket-Claim-Mechanismus wie Rooks `ObjectBucketClaim` mehr; der Provisioning-Job (idempotent, Wiederholung ändert nichts) ersetzt ihn. Der RustFS-Operator (0.0.9, CRD `Tenant`) und sein COSI-Treiber (nur `v1alpha1`, Secret-Format `BucketInfo` passt nicht zum S3-Vertrag, braucht Admin-Zugang) sind noch Alpha und werden ab Beta neu bewertet (E23-01 Punkt 2); erst dann könnten sie den Job ersetzen. Das Chart bleibt davon unberührt (S3-Vertrag).
- **Als Code:** Policy-Vorlagen, Lifecycle-Regeln, das idempotente `provision-tenant.sh` und `check-archive.sh` liegen in [`deploy/rustfs/`](../deploy/rustfs/README.md) (E23-03). Das Skript schreibt keine Kubernetes-Secrets; das übernimmt der Job drumherum (E12-07).
- **Reclaim-Policy:** Der `data`-Bucket wird beim Offboarding vom Provisioning-Job geleert und gelöscht, der `archive`-Bucket **nie** automatisch (Object Lock verhindert es ohnehin, und das Provisioning legt ihn außerhalb des Release-Lebenszyklus an).
- **Provisioner-Zugang:** Mit einem RustFS je Mandant (S9) liegt der Root-Zugang als Secret `s3-root` im Mandanten-Namespace und gilt nur für dessen Cluster; nur die RustFS-Pods und der Provisioning-Job (Helm-Hook) mounten ihn, der Job schreibt per ServiceAccount mit minimaler RBAC-Berechtigung nur die beiden Zielsecrets. Das Backend darf keine Secrets lesen. Ein eingeschränkter Provisioner-Benutzer statt Root ist nur eine Option (E23-01 Punkt 6): Er bekäme weder `admin:AttachUserOrGroupPolicy` (erlaubt die Selbstzuweisung von `consoleAdmin`) noch `s3:DeleteObjectVersion`; der Zugriff der Mandanten-Benutzer würde dann per Bucket-Policy vergeben (Details in [`deploy/rustfs/README.md`](../deploy/rustfs/README.md)).
- **Rotation (E12-09):** `rc admin service-account create <alias> … --user <bucket-user>` legt einen zweiten Schlüssel für denselben Benutzer an → Secret `fedifinance-s3-data` bzw. `fedifinance-s3-archive` aktualisieren → Pods neu starten → alten Schlüssel nach einer Übergangszeit mit `rc admin service-account rm` löschen. Der entfernte Schlüssel wird danach mit `InvalidAccessKeyId` abgelehnt (Vorab-Test vom 09.12.2026, Schlüsselrotation über Service-Accounts).
- **Zugriff aus dem Mandanten:** NetworkPolicy erlaubt dem Backend nur den Weg zum S3-Endpoint; der Browser greift nie direkt auf S3 zu (Downloads über das Backend oder zeitlich begrenzte Links, E13-05).
- **Andere Umgebungen:** Dev: feste lokale Zugangsdaten aus `deploy/dev/.env`. Externer S3-Anbieter: Secret per External Secrets/Sealed Secrets (E12-09); der S3-Vertrag bleibt gleich.

## 6. Cluster-Storage

Reine Infrastruktur; die Anwendung hängt nicht davon ab (siehe Abschnitt 2). Prinzip: **Kubernetes stellt nur lokale Platten bereit, die
Dienste verteilen ihre Daten selbst.** Ein verteilter Block-Storage darunter würde doppelt replizieren (PostgreSQL × Block-Replikate)
und Ausfälle doppelt behandeln. Geplant sind Bare-Metal-Nodes (drei 1-HE-Server Dell PowerEdge R340/R350/R360 (1 Sockel, 8×2,5″ SFF), Mac-mini-VMs nur Rückfall); für diese Schicht ist das egal,
sie sieht nur gemountete Dateisysteme ([operations.md](operations.md#node-plattform)).

### Topologie (3 Nodes)

- Je Node **mindestens zwei Daten-SSDs** (extern oder intern, getrennt von der System-Platte), jede mit eigenem Dateisystem
  (ext4/xfs), mit festem Namensschema auf allen Nodes gemountet: `/var/lib/fedifinance/disk1`, `/var/lib/fedifinance/disk2`. Kein RAID und kein LVM für die Daten-SSDs.
  Bei den Dell-Servern: acht Hot-Swap-Schächte 2,5″, System als mdadm-RAID 1 auf zwei Schächten, Controller im HBA-Modus, freie Schächte als Reserve
  (z. B. `disk3` für neue Mandanten oder einen zweiten Pool); Schachtbelegung in [E23](epics/E23-s3-rustfs.md#zielhardware).
- Rollenaufteilung (Vorschlag, im Spike E12-01/E12-14 zu bestätigen): `disk1` für PostgreSQL und übrige PVCs, `disk2` für die RustFS-Laufwerke **aller Mandanten**:
  Jeder Mandant hat auf `disk2` jedes Servers ein eigenes Verzeichnis als lokales PV (StorageClass `fedifinance-s3-disk2`, `reclaimPolicy: Retain`), RustFS bekommt dieses
  Verzeichnis als Laufwerk. Fällt eine Platte aus, verlieren alle Mandanten dort genau ein Laufwerk; die Daten liegen auf den beiden anderen Servern weiter
  (Erasure Coding, siehe unten). Der Docker-Test lief so (alle Laufwerke lagen als Verzeichnisse auf einer Platte); mit lokalen PVs im echten Kubernetes und wie RustFS den freien Platz meldet, wenn viele Mandanten dieselbe Platte teilen,
  ist offen (E12-04).
- Zwei Nodes gleichzeitig ausgefallen: Quorum von etcd, RustFS-Schreibquorum und PostgreSQL-Failover geht verloren, der Storage steht (RustFS antwortet mit 503, nach Rückkehr ist alles wieder lesbar; gemessen, E23-01 Punkt 8).
  Bei Wachstum kommen weitere gleichartige Nodes dazu (Scale-out, [operations.md](operations.md#wachstum-weitere-nodes)). Die RustFS-Pods eines Mandanten sind über ihre lokalen PVs an ihre Nodes gebunden:
  Bestehende Mandanten bleiben, wo sie sind, und ein weiterer Server erweitert keinen bestehenden Cluster (siehe „Erasure Coding“); fällt ein Node dauerhaft aus, kann ab vier Nodes das fehlende Laufwerk
  auf einem freien Node mit neuem PV neu aufgebaut und geheilt werden (Vorgehen wie in [operations.md „Wachstum“](operations.md#wachstum-weitere-nodes), Runbook E12-15).
- Platz- und RAM-Bedarf: Die Dienste laufen hyperkonvergent auf denselben Nodes; Requests/Limits setzen, damit RustFS und PostgreSQL
  nicht verdrängt werden.
- Verschlüsselung im Ruhezustand auf Platten-/Node-Ebene (LUKS auf den Nodes, Entsperren per TPM 2.0 oder Clevis/Tang;
  Entscheidung im Spike E12-14) bleibt der Standard; serverseitige Verschlüsselung (SSE) bietet RustFS nur mit einem KMS (OpenBao/Vault) und ist optional. TLS für den S3-Endpoint nach außen über den Ingress (cert-manager); intern im Namespace ist TLS offen (E12-05).
- Monitoring: Füllstand und SMART je Platte, CloudNativePG-Instanzen und Replikationsverzug in der Cluster-Basis (E17-04). RustFS 1.0.7 hat **keinen Prometheus-Scrape-Endpunkt**
  (E23-01 Punkt 12): Die Metriken gehen per OTLP-Push an den gemeinsamen OpenTelemetry Collector (`OTEL_RESOURCE_ATTRIBUTES=rustfs.cluster.id=tenant-<id>`), Alarme gelten je Mandant
  (Laufwerk fehlt, Heal läuft, Füllstand, Version; E17-04). Für Probes dienen `/health/ready` (mit `unavailableDrives`, `readQuorum`, `writeQuorum`) und die signierte Admin-API.

### Dienste und Ausfallverhalten

| Dienst | Verteilung durch | Layout | Ausfall eines Nodes | Ausfall einer SSD |
| --- | --- | --- | --- | --- |
| PostgreSQL (Mandanten-DBs inkl. Rauthy-DB) | **CloudNativePG**: je Cluster 3 Instanzen (Primary + 2 Replikate, Streaming-Replikation), Anti-Affinity auf verschiedene Nodes | je Instanz ein lokales PV auf `disk1` | Automatischer Failover; mit synchroner Replikation (Quorum) ohne Datenverlust | Instanz auf dem Node fällt aus, die übrigen laufen weiter; nach dem Tausch PVC und Pod der Instanz löschen, CloudNativePG baut ein neues Replikat aus dem Primary |
| S3 (Buckets `data`, `archive`) | **RustFS je Mandant**: StatefulSet mit 3 Pods (einer je Node), Erasure Coding 2+1 über die drei Laufwerke | je Pod ein PV auf `disk2` | Lesen/Schreiben läuft weiter (getestet, E23-01 Punkt 8); nach Rückkehr ergänzt der Heal die fehlenden Teile | Alle Mandanten verlieren ein Laufwerk und laufen mit 2 von 3 weiter; nach dem Tausch PV-Verzeichnisse neu anlegen, Pods neu starten, jeder Mandant heilt selbst (`rc admin heal start`) |
| Valkey (PDFCraft), Modell-Cache | – (reproduzierbar, flüchtig) | `emptyDir` bzw. lokales PV | Pod startet auf anderem Node neu | wie Node |

- **Erasure Coding:** RustFS verteilt jedes Objekt in Daten- und Paritätsteilen auf die Laufwerke des Clusters (kein Replikat je Bucket). Bei drei Laufwerken ist die Standardparität 1 (EC 2+1, **gemessen**,
  E23-01 Punkt 10; einstellbar über `RUSTFS_STORAGE_CLASS_STANDARD`). Gelesen und geschrieben wird mit einem Quorum der Laufwerke: Mit 2 von 3 läuft alles weiter, mit nur einem verbleibenden antwortet RustFS mit 503 (gemessen). Der Archiv-Bucket hat
  zusätzlich das Offsite-Replikat ([Abschnitt 8](#8-offsite-backup-und-archiv-replikat)). **Erweiterung** geht nur in Pools (append-only, je Mandanten-Cluster): Ein neuer Pool braucht mindestens 2 Laufwerke (ein Ein-Laufwerk-Pool wird abgelehnt, gemessen),
  empfohlen sind 3 auf 3 Nodes; danach `rc admin rebalance` (Chart `pools.enabled`). Ein weiterer Server erweitert also keinen bestehenden Mandanten-Cluster, sondern nimmt neue Mandanten auf (Ausnahme: ein zweiter Pool, der die Schächte, z. B. `disk3`, aller drei Server nutzt; Hardware-Nachweis offen, E12-04).
  Zwei Laufwerke je Node (6 Laufwerke) ergäben Parität 3 (EC 3+3, 50 % nutzbar) oder mit `EC:2` EC 4+2; das Ausfallverhalten dieses Layouts ist offen, daher Start mit einem Laufwerk je Node und Mandant.
- **PostgreSQL:** synchrone Replikation (Quorum, `ANY 1`) ist der Standard für Mandanten-DBs (kein Datenverlust beim Failover); bei Last- oder
  Latenzproblemen asynchron mit dem RPO-Hinweis in [operations.md](operations.md#backup-und-restore).
- **Kapazität:** Nutzbar ist bei RustFS ca. 2/3 der Rohkapazität (EC 2+1), bei PostgreSQL 1/3. Die 45-%-Regel aus der Zeit der Replikation entfällt, weil Erasure Coding nach einem Ausfall nicht auf die übrigen Nodes
  umverteilt (das Laufwerk wird an seinem Platz geheilt). Lokale PVs setzen keine Größe durch; deshalb **Bucket-Quota je Mandant** (siehe StorageClasses) plus **Alarm bei 80 % Füllstand je Platte und je Mandant** (E17-04).
  Die Zahl der Mandanten je Server begrenzt zuerst der RAM (R340 max. 64 GB, R350/R360 max. 128 GB; Profile und Messung in E12-11).
- **Plattentausch (Runbook in E12-15):** Ausfall erkennen (Alarm SMART/Füllstand/Pod-Fehler) → neue SSD per Hot-Swap einbauen und mounten (formatieren, unter demselben Pfad) →
  PostgreSQL-Instanz neu aufbauen lassen → bei `disk2` die PV-Verzeichnisse aller Mandanten neu anlegen (Skript aus der PV-Liste) → RustFS-Pods neu starten →
  `rc admin heal start <alias>` je Mandant → `rc admin heal status`, bis „Complete“ gemeldet wird. Die Heals **gestaffelt starten**, weil sie um Platte und Netz konkurrieren
  (10 GbE zwischen den Nodes empfohlen, [E23 Zielhardware](epics/E23-s3-rustfs.md#zielhardware)). Belegt ist das Heilen einer geleerten Platte (E23-01 Punkt 8: ca. 0,55 GiB in ca. 22 s, alle Objekte danach lesbar und gesperrt);
  Heal-Dauer und parallele Heals vieler Mandanten sind auf den Dell-Servern zu messen (E12-15). Die Server erlauben den Wechsel im Betrieb.

### StorageClasses

| StorageClass | Backend | Zugriff | Verwendung |
| --- | --- | --- | --- |
| `fedifinance-local` (Standard) | lokale Verzeichnisse auf `disk1` (k3s `local-path-provisioner`, `nodePathMap`), `volumeBindingMode: WaitForFirstConsumer`, `reclaimPolicy: Delete` | RWO, an den Node gebunden | PostgreSQL (CloudNativePG), Rauthy-Cache (falls nicht `emptyDir`), übrige PVCs |
| `fedifinance-s3-disk2` | lokale PVs auf `disk2`, `volumeBindingMode: WaitForFirstConsumer`, `reclaimPolicy: Retain` | RWO, an den Node gebunden | RustFS-Laufwerke der Mandanten |
| S3 (RustFS je Mandant) | Service `s3` im Mandanten-Namespace (Port 9000) | S3 | Buckets `data` und `archive` des Mandanten |

- Lokale PVs haben **keine Kapazitätsdurchsetzung, keine CSI-Snapshots und kein Umziehen** zwischen Nodes: Das ist gewollt, weil die Dienste selbst replizieren bzw. Erasure Coding nutzen.
  Quotas je Mandant: `ResourceQuota` für PVC-Größen (E12-05), Füllstandsalarme und für S3 die **Bucket-Quota in RustFS**: Sie ist hart (getestet im Vorab-Test vom 09.12.2026) und Teil des Provisionings
  (`DATA_QUOTA` in `provision-tenant.sh`, aus dem Ressourcenprofil des Mandanten, E12-11). Eine strikte Dateisystem-Quota je PV (XFS-Projekt-Quota, z. B. über OpenEBS LocalPV Hostpath) ist eine Option, die in E12-04 geprüft wird.
- **Alternativen, falls lokale PVs nicht genügen** (viele Nodes, bewegliche Volumes, CSI-Snapshots): **Longhorn** (Replikat-Anzahl 1 bzw. `strict-local` für Dienste, die selbst replizieren;
  verwaltet Platten je Node und Plattentausch) oder **Rook-Ceph** (RBD + RGW, Replikation 3, erst ab drei Linux-Nodes mit Rohplatten und ca. 4 GiB RAM je OSD sinnvoll; auf den 1-Sockel-Servern mit max. 64–128 GB RAM und Diensten je Mandant ungeeignet). Beides ändert den S3-Vertrag nicht.

## 7. Mandanten-Offboarding und DSGVO

- Object Lock im Compliance-Modus ist nicht umkehrbar: Fehlerhaft abgelegte Belege und Löschwünsche nach DSGVO lassen sich vor
  Fristablauf nicht entfernen. Korrekturen erfolgen per Storno/Gutschrift (GoBD). Rechtsgrundlage für die Aufbewahrung statt
  Löschung: Art. 17 Abs. 3 lit. b DSGVO (rechtliche Verpflichtung) – prüfen lassen. Das Löschkonzept (E11-03) sperrt Daten
  und löscht nach Fristende; Datenkatalog und AVV weisen darauf hin. Der `data`-Bucket enthält keine aufbewahrungspflichtigen Daten und kann sofort geleert werden.
- Beim Offboarding (E12-10) erhält der Kunde den vollständigen Export (E13-04). Der `archive`-Bucket bleibt bis Fristende
  bestehen (S6); `data`-Bucket, Datenbank, Rauthy und alle übrigen Daten werden nach Konzept gelöscht, die
  Zugriffs-Verwaltung für das Archiv geht an den Betreiber. Mit einem RustFS je Mandant (S9) wird der Namespace nicht gelöscht, sondern in den
  **Archivmodus** versetzt (nur noch der RustFS-Cluster läuft, Namespace gegen Löschen gesperrt, Lesezugriff für Betriebsprüfungen über einen
  Export-Job); alternativ wird das Archiv mit gleicher Retention in einen Betreiber-Archiv-Cluster kopiert (E12-10). Der Vertrag muss regeln, wer die Aufbewahrung danach trägt (Kosten, Zugriff);
  Alternative: Kunde übernimmt das Archiv per Export und beendet die Aufbewahrung in eigener Verantwortung. Nach Fristende Bucket löschen.

## 8. Offsite-Backup und Archiv-Replikat

Details (Velero, Barman, Rhythmen, Aufbewahrung, RPO/RTO) stehen in [operations.md](operations.md#backup-und-restore); hier die Storage-Seite.

- **Offsite ist Pflicht.** Die Replikation im Cluster (CloudNativePG, RustFS-Erasure-Coding) schützt vor Ausfall von Node oder Platte, nicht vor Fehlbedienung, Softwarefehlern, Brand oder Ransomware. Das Ziel liegt an einem anderen Standort bzw. bei einem anderen Anbieter, in der EU, mit eigenen Zugangsdaten und Verschlüsselung.
- **Wer sichert was:** Jeder Dienst sichert seine Daten selbst offsite: PostgreSQL per Barman (WAL + Basis-Backup), das Archiv per Archiv-Replikator. **Velero** sichert nur Kubernetes-Objekte (Manifeste, CRs, Secrets). Es gibt keine CSI-Snapshots, und das Velero-Dateibackup unterstützt nach unserem Kenntnisstand hostPath-artige lokale Volumes nicht; die verbleibenden PVCs (Valkey, Modell-Cache) sind reproduzierbar und werden nicht gesichert. Der Cluster-Zustand (etcd) wird per k3s-Snapshot in den Bucket `cluster` geschrieben.
- **Ziel (Entscheidung):** S3 mit Object Lock und Versioning. Referenz: eigener RustFS-Server (OSS, Object Lock getestet, siehe oben) an einem zweiten Standort, mit eigener Redundanz (mindestens zwei Platten mit Erasure Coding über die Platten, oder zwei Server), damit nicht eine einzelne SSD das Backup verliert; das Ziel ist ein Betreiber-Ziel mit einem Offsite-Bucket je Mandant, nicht je Mandant ein eigener Offsite-Cluster; gleichwertig ein EU-S3-Dienst eines anderen Anbieters mit nachgewiesenem Object Lock. Garage unterstützt nach unserem Kenntnisstand kein Object Lock und scheidet aus; MinIO scheidet aus (AGPL, keine Community-Images mehr).
- **Archiv-Replikat:** Der Archiv-Replikator (CronJob des Backends) kopiert jedes Archivobjekt in den Offsite-Bucket des Mandanten, übernimmt Retention-Modus und -Datum, prüft den SHA-256 und meldet Rückstand als Metrik. Die RustFS-Bucket- und Site-Replikation wird bewusst nicht verwendet: Sie repliziert auch Fehler und Löschmarker, und die Retention-Semantik wäre nicht geprüft. Der Replikator-User darf nur schreiben.
- **Bucket `data`:** Der Replikator sichert nur die Präfixe `uploads/` (noch nicht archivierte Originale) und `branding/` (Logo, Unterschrift) in einen nicht gesperrten, versionierten Offsite-Bucket; `previews/`, `exports/`, `tmp/` sind reproduzierbar und werden nicht gesichert.
- **Wiederherstellung des Archivs** erfolgt aus dem Offsite-Bucket in einen neuen Archiv-Bucket mit Object Lock; Retention-Daten werden beim Zurückspielen erneut gesetzt (E13-06).
- Restore-Tests laufen regelmäßig automatisiert (E13-07), einschließlich Hash-Prüfung der Archivobjekte.

## Umsetzung in den Epics

| Epic | Inhalt |
| --- | --- |
| E08-01 | Storage-Abstraktion `DataStore`/`ArchiveStore` auf S3, Startup-Prüfung, Object-Lock-Tests |
| E08-02 | Upload in `data/uploads/`, Prüfung, Übernahme ins Archiv |
| E08-04 / E08-05 / E08-06 | Hash-Abgleich, Hash-Kette, Fristen und Löschsperre |
| E11-03 | Lösch-/Sperrkonzept mit nicht umkehrbarer Retention |
| E12-01 / E12-04 | k3s-Cluster-Basis, lokale SSDs, RustFS-Cluster je Mandant (Erasure Coding, StorageClass `fedifinance-s3-disk2`), Chart-Werte `s3.*`/`rustfs.*`, Quotas, Verschlüsselung, Nachweis zu Object Lock auf der Hardware |
| E12-07 / E12-09 / E12-10 | Provisioning von Buckets, Benutzern und Secrets (Provisioning-Job je Mandant), Rotation, Offboarding im Archivmodus mit bestehen bleibendem Archiv-Bucket |
| E12-14 / E12-15 | Node-Plattform (Hardware-Abnahme Dell PowerEdge R340/R350/R360, Mac mini nur Rückfall), Plattentausch- und Ausfalltests |
| E13-01 / E13-02 / E13-03 | Offsite-Ziel mit Object Lock, Velero (nur Objekte), Barman |
| E13-11 | Archiv-Replikator |
| E17 | Monitoring und Alarme für Platten, CloudNativePG und RustFS (OTLP-Metriken je Mandant) |
| E23 | S3-Dienst RustFS (Spike, Provisioning als Code in `deploy/rustfs/`, Dev-Stack, Tests, Konzept) |
