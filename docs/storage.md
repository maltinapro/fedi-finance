# Storage: S3 für die Anwendung, selbstreplizierende Dienste auf lokalen SSDs

> Arbeitsstand, kein Rechtsrat. Die Aussagen zu GoBD und DSGVO vor Produktivstart von der Steuer-/Rechtsberatung prüfen lassen
> (siehe [compliance.md](compliance.md#technische-umsetzung-der-unveränderbarkeit-dokumentenarchiv)).

> **Hinweis:** Die Umstellung von SeaweedFS auf RustFS läuft in [E23](epics/E23-s3-rustfs.md); bis E23-06 beschreiben die Abschnitte 2–8 noch SeaweedFS. Maßgeblich ist die Entscheidung in [decisions.md](decisions.md) (Cluster-Storage, Nr. 17). Seit 12.12.2026 gilt **ein RustFS-Cluster je Mandanten-Namespace** (S4, S6, S9 unten; Details in [E23 Topologie](epics/E23-s3-rustfs.md#topologie-ein-rustfs-cluster-je-mandant)); Aussagen zu einem gemeinsamen Cluster im Namespace `storage` in den Abschnitten 4–6 sind überholt.

Dieses Dokument bündelt die Entscheidungen zum Storage (Stand 12/2026; im 11/2026 war Rook-Ceph vorgesehen, siehe
[decisions.md](decisions.md#änderungsprotokoll)). Die **Anwendung kennt nur S3**: Sie spricht die S3-API
und weiß nichts von SeaweedFS oder PVCs für Dokumente. Welche Software den S3-Dienst bereitstellt, ist Betreiber-Sache
(im Zielcluster und in der Dev-Umgebung SeaweedFS, in Tests jeder S3-Server mit Object Lock). Der Start erfolgt
mit **mindestens drei Nodes** (k3s, [operations.md](operations.md#node-plattform)); jeder Node hat lokale SSDs, und **jeder
zustandsbehaftete Dienst verteilt seine Daten selbst** (PostgreSQL über CloudNativePG, S3 über SeaweedFS).

## 1. Entscheidungen im Überblick

| # | Entscheidung |
| --- | --- |
| S1 | **Dokumente liegen ausschließlich in S3**, nie in der Datenbank und nicht auf PVCs. Die DB hält nur Metadaten (Hash, Key, Zeitstempel, Frist). Es gibt kein PVC-Backend für Dokumente. |
| S2 | **Zwei Buckets je Mandant:** `data` für aktuelle/Arbeitsdaten (veränderlich, löschbar) und `archive` für freigegebene Belege (Object Lock, unveränderbar). |
| S3 | Die Anwendung ist **S3-Provider-neutral** (Endpoint, Region, Bucketnamen, Zugangsdaten per Konfiguration; Path-Style einstellbar). Voraussetzung an den Provider: Versioning und Object Lock (Compliance und Governance) für den Archiv-Bucket. |
| S4 | **Zugangsdaten** je Bucket als Kubernetes-Secret im Mandanten-Namespace, bereitgestellt von einem Operator/Provisioner, nicht vom Helm-Chart und nicht von Hand. Im Zielcluster legt ein Provisioning-Job (Helm-Hook) im Mandanten-Namespace beide Buckets und die Benutzer im RustFS-Cluster des Mandanten an. |
| S5 | Object-Lock-Modus im Archiv: **Compliance** in Produktion, **Governance** in Dev/Test (Helm-Wert); Retention wird erst bei der Freigabe gesetzt und läuft bis Fristende. |
| S6 | Buckets gehören nicht zum Lebenszyklus der Anwendung; der Archiv-Bucket überlebt das Offboarding bis Fristende. Weil der S3-Cluster im Mandanten-Namespace läuft, bleibt der Namespace dafür im **Archivmodus** (nur RustFS, Löschschutz per Admission-Policy, PVs mit `Retain`), siehe [E23](epics/E23-s3-rustfs.md#topologie-ein-rustfs-cluster-je-mandant) und E12-10. |
| S7 | **Kein gemeinsamer Block-Storage-Layer** (kein Ceph, kein Longhorn als Standard): Daten liegen auf lokalen SSDs der Nodes (mind. zwei je Node, Plattentausch im Betrieb); **PostgreSQL** repliziert über CloudNativePG, **S3** über **SeaweedFS** (Open Source, Apache-2.0, in Dev und Produktion dieselbe Software). Ceph und Longhorn bleiben dokumentierte Alternativen ([Abschnitt 6](#6-cluster-storage)). |
| S8 | **Offsite-Backup ist Pflicht:** Barman (PostgreSQL), Archiv-Replikator und Velero (nur Kubernetes-Objekte) schreiben in ein S3-Ziel mit Object Lock an einem anderen Standort (Referenz: SeaweedFS), EU, verschlüsselt. Replikation im Cluster ist kein Backup. |
| S9 | **Ein RustFS-Cluster je Mandanten-Namespace** (Entscheidung 12.12.2026, ersetzt den gemeinsamen Cluster im Namespace `storage`): drei Pods je Mandant (einer je Node, Erasure Coding 2+1), Laufwerke als lokale PVs auf der gemeinsamen Platte `disk2`, Teil des Mandanten-Releases mit eigener, je Mandant überschreibbarer Version. Grund: Updates, Ausfälle und Root-Zugänge betreffen nur einen Mandanten, wie bei PostgreSQL (CloudNativePG je Mandant) und Rauthy. Möglich, weil RustFS im Leerlauf nur ca. 25 MiB je Pod braucht (SeaweedFS je Mandant wäre ca. 1 GiB). Ein gemeinsamer Cluster bleibt über den S3-Vertrag (Abschnitt 2) als Option (`s3.endpoint`). Details und Grenzen: [E23 Topologie](epics/E23-s3-rustfs.md#topologie-ein-rustfs-cluster-je-mandant). |

## 2. S3-Vertrag der Anwendung

Konfiguration des Backends (Umgebungsvariablen, vom Helm-Chart gesetzt; Werte unter `s3.*`):

| Einstellung | Bedeutung |
| --- | --- |
| `S3_ENDPOINT`, `S3_REGION`, `S3_FORCE_PATH_STYLE` | Endpoint des S3-Dienstes (im Cluster intern, z. B. SeaweedFS-S3-Service), Region (bei SeaweedFS beliebig, z. B. `us-east-1`), Path-Style (bei SeaweedFS `true`) |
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
- **Tests/Dev:** RustFS in `deploy/dev/compose.yaml` (dieselbe Software wie im Zielcluster; die Dev-Umgebung bildet **einen Mandanten** ab: ein Container im Single-Drive-Modus, der Single-Drive-Modus unterstützt Versioning und Object Lock; im Zielcluster hat jeder Mandant einen eigenen Cluster mit drei Pods, S9). `make dev` legt über `deploy/dev/init-s3.sh` mit `deploy/rustfs/provision-tenant.sh` (E23-03, §5) dieselbe Bucket-Aufteilung wie die Produktion an: den Bucket `fedifinance` als `data`-Bucket (Benutzer `fedifinance-data`) und `fedifinance-archive` als `archive`-Bucket mit Versioning und Object Lock (Benutzer `fedifinance-archive`, Modus `GOVERNANCE`, damit Dev-Daten wieder verschwinden können). `make dev-check-s3` prüft den Schutz des Archiv-Buckets mit den Dev-Zugangsdaten (`deploy/rustfs/check-archive.sh`: Löschen und Verkürzen der Frist werden abgelehnt, der Data-Benutzer hat keinen Zugriff auf das Archiv). `make run` nutzt den Data-Benutzer. Die Konsole ist unter <http://127.0.0.1:9001/rustfs/console/index.html> erreichbar (Login `fedifinance-admin`, Secret `S3_ADMIN_SECRET_KEY`). Gemessener Leerlauf nach dem Provisioning (`docker stats`, `rustfs/rustfs:1.0.7`): rund 31 MiB RAM, 0,03 % CPU. Das Volume heißt `rustfs-data`; das alte SeaweedFS-Volume `fedifinance-dev_s3-data` räumt `docker volume rm fedifinance-dev_s3-data` weg.

## 3. Bucket `data` (aktuelle Daten)

Für alles, was noch nicht oder nicht endgültig archiviert ist. Versioning aus, Löschen erlaubt, Lifecycle-Regeln räumen auf.

| Präfix | Inhalt | Aufbewahrung im Bucket |
| --- | --- | --- |
| `uploads/` | Hochgeladene Belege in Quarantäne bis Virenscan und Typprüfung bestanden sind (E08-02) | bis zur Übernahme ins Archiv, sonst 30 Tage |
| `previews/` | PDF-Vorschauen und Entwürfe aus PDFCraft (nicht GoBD-relevant, [pdfcraft.md](pdfcraft.md)) | 7 Tage |
| `exports/` | Kundenexporte (E13-04), Download per zeitlich begrenztem Link | 7 Tage |
| `tmp/` | Zwischenergebnisse (z. B. OCR, Import) | 1 Tag |
| `branding/` | Logo und Unterschriftsbild des Unternehmens (`branding/logo/<sha256>`, `branding/signature/<sha256>`, E04-01); jede Stammdatenversion verweist per SHA-256 auf ihr Bild | unbegrenzt; alte Bilder bleiben für ältere Versionen erhalten |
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
- **Sicherheitsgrenze:** Object Lock ist in SeaweedFS eine Funktion der S3-Schicht (Retention in den Filer-Metadaten). Wer Zugriff auf
  Filer-, Master- oder Volume-Ports bzw. `weed shell` hat, umgeht sie. Diese Ports sind nur im Namespace `storage` erreichbar
  (NetworkPolicy, kein Ingress), Admin-Zugang haben nur Provisioner und Betreiber; zusätzlich schützt das Offsite-Replikat mit
  Object Lock bei einer unabhängigen Instanz ([Abschnitt 8](#8-offsite-backup-und-archiv-replikat)).
- **Produktionsreife (Spike E12-04):** Vor der Produktion belegen: Retention überlebt Neustart und Failover von Filer/Master, Vacuum/Compaction
  und Replikationsreparatur entfernen keine gesperrten Objekte, Versioning und Object Lock funktionieren mit der Replikation, Löschen
  auch mit Bypass wird abgelehnt (Test aus E13-01 gegen den Cluster).
- **Ablauf bei Freigabe:** Beleg rendern → Objekte mit Retention im Archiv ablegen → DB-Transaktion (Belegnummer, Metadaten) committen.
  Scheitert das Ablegen, wird zurückgerollt (keine Lücke). Scheitert der DB-Commit nach dem Ablegen, bleibt ein gesperrtes,
  aber unschädliches Waisenobjekt (hash-adressiert, wird bei erneuter Freigabe wiederverwendet); ein Job meldet Waisen.
- **Löschen:** Nach Fristende wird nicht automatisch gelöscht, sondern ein Löschvorschlag mit Freigabe erzeugt (E08-06, E11-03);
  erst danach darf der Lifecycle die Objektversionen entfernen.
- **Integrität:** periodischer Hash-Abgleich Objekt ↔ DB (E08-04), Hash-Kette (E08-05).
- **Ohne Object Lock** (Provider kann es nicht) ist das Archiv nur anwendungsseitig write-once und damit deutlich schwächer;
  das ist nur für Dev/Test erlaubt (Startup-Prüfung, siehe oben) und nicht für Produktion.

## 5. Zugangsdaten und Provisioning

Ziel: Niemand tippt Zugangsdaten ab. Der Provisioner legt Buckets und Benutzer an und schreibt die Zugangsdaten als Secret in den Mandanten-Namespace.

| Schritt | Werkzeug | Ergebnis im Namespace `tenant-<id>` |
| --- | --- | --- |
| `data`-Bucket | **Provisioner-Job** des Mandanten-Provisionings (E12-07): legt mit SeaweedFS-Admin-Zugang den Bucket (ohne Versioning/Object Lock, Lifecycle-Regeln) und einen Benutzer mit Rechten nur auf diesen Bucket an, schreibt das Secret | Secret `fedifinance-s3-data` (`AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`), ConfigMap mit Bucketname und Endpoint |
| `archive`-Bucket | derselbe Job: Bucket **mit Object Lock und Versioning**, eigener Benutzer mit eingeschränkten Rechten (siehe Abschnitt 4) | Secret `fedifinance-s3-archive` (gleiches Format), ConfigMap mit Bucketname |

- **Ein Weg für beide Buckets:** Es gibt keinen Bucket-Claim-Mechanismus wie Rooks `ObjectBucketClaim` mehr; der Provisioner-Job (idempotent, Wiederholung ändert nichts) ersetzt ihn. Bietet SeaweedFS später ein COSI-Backend mit Object Lock, kann das den Job ersetzen. Das Chart bleibt davon unberührt (S3-Vertrag).
- **Als Code:** Policy-Vorlagen, Lifecycle-Regeln, das idempotente `provision-tenant.sh` und `check-archive.sh` liegen in [`deploy/rustfs/`](../deploy/rustfs/README.md) (E23-03); der Rest dieses Abschnitts folgt in E23-06.
- **Reclaim-Policy:** Der `data`-Bucket wird beim Offboarding vom Provisioner geleert und gelöscht, der `archive`-Bucket **nie** automatisch (Object Lock verhindert es ohnehin, und das Provisioning legt ihn außerhalb des Release-Lebenszyklus an).
- **Provisioner-Zugang:** Mit einem RustFS je Mandant (S9) liegt der Root-Zugang als Secret `s3-root` im Mandanten-Namespace und gilt nur für dessen Cluster; nur die RustFS-Pods und der Provisioning-Job (Helm-Hook) mounten ihn, der Job schreibt per ServiceAccount mit minimaler RBAC-Berechtigung nur die beiden Zielsecrets. Das Backend darf keine Secrets lesen.
- **Rotation:** Zugangsdaten werden regelmäßig rotiert (Provisioner legt neuen Key an, schreibt das Secret, Pods werden neu gestartet, alter Key wird nach einer Übergangszeit gelöscht, E12-09).
- **Zugriff aus dem Mandanten:** NetworkPolicy erlaubt dem Backend nur den Weg zum S3-Endpoint; der Browser greift nie direkt auf S3 zu (Downloads über das Backend oder zeitlich begrenzte Links, E13-05).
- **Andere Umgebungen:** Dev: feste lokale Zugangsdaten aus `deploy/dev/.env`. Externer S3-Anbieter: Secret per External Secrets/Sealed Secrets (E12-09); der S3-Vertrag bleibt gleich.

## 6. Cluster-Storage

Reine Infrastruktur; die Anwendung hängt nicht davon ab (siehe Abschnitt 2). Prinzip: **Kubernetes stellt nur lokale Platten bereit, die
Dienste verteilen ihre Daten selbst.** Ein verteilter Block-Storage darunter würde doppelt replizieren (PostgreSQL × Block-Replikate)
und Ausfälle doppelt behandeln. Geplant sind Bare-Metal-Nodes (drei 1-HE-Server Dell PowerEdge R340/R350/R360 (1 Sockel, 8×2,5″ SFF), Mac-mini-VMs nur Rückfall); für diese Schicht ist das egal,
sie sieht nur gemountete Dateisysteme ([operations.md](operations.md#node-plattform)).

### Topologie (3 Nodes)

- Je Node **mindestens zwei Daten-SSDs** (extern oder intern, getrennt von der System-Platte), jede mit eigenem Dateisystem
  (ext4/xfs), mit festem Namensschema auf allen Nodes gemountet: `/var/lib/fedifinance/disk1`, `/var/lib/fedifinance/disk2`. Kein RAID und kein LVM.
  Bei den Dell-Servern: acht Hot-Swap-Schächte 2,5″, System als mdadm-Spiegel auf zwei Schächten, Controller im HBA-Modus; Schachtbelegung in [E23](epics/E23-s3-rustfs.md#zielhardware).
- Rollenaufteilung (Vorschlag, im Spike E12-01/E12-14 zu bestätigen): `disk1` für PostgreSQL und übrige PVCs, `disk2` für den SeaweedFS-Volume-Server.
  SeaweedFS kann mehrere Platten je Volume-Server nutzen (`-dir`); fällt eine aus, gehen nur deren Volumes verloren, und die Reparatur
  holt sie von den Replikaten.
- Zwei Nodes gleichzeitig ausgefallen: Quorum von etcd, SeaweedFS-Master und PostgreSQL-Failover geht verloren, der Storage steht.
  Bei Wachstum kommen weitere gleichartige Nodes dazu (Scale-out, [operations.md](operations.md#wachstum-weitere-nodes)); ab vier Nodes können Mandanten nach einem
  Node-Ausfall ihre dritte Kopie auf einem anderen Node neu aufbauen.
- Platz- und RAM-Bedarf: Die Dienste laufen hyperkonvergent auf denselben Nodes; Requests/Limits setzen, damit SeaweedFS und PostgreSQL
  nicht verdrängt werden.
- Verschlüsselung im Ruhezustand auf Platten-/Node-Ebene (LUKS auf den Nodes, Entsperren per TPM 2.0 oder Clevis/Tang;
  Entscheidung im Spike E12-14); TLS für den S3-Endpoint über den Ingress (cert-manager).
- Monitoring: Füllstand und SMART je Platte, CloudNativePG-Instanzen und Replikationsverzug, SeaweedFS (Volume-Server down, Replikation unvollständig) in der Cluster-Basis (E17-04).

### Dienste und Ausfallverhalten

| Dienst | Verteilung durch | Layout | Ausfall eines Nodes | Ausfall einer SSD |
| --- | --- | --- | --- | --- |
| PostgreSQL (Mandanten-DBs inkl. Rauthy-DB, Filer-Metastore) | **CloudNativePG**: je Cluster 3 Instanzen (Primary + 2 Replikate, Streaming-Replikation), Anti-Affinity auf verschiedene Nodes | je Instanz ein lokales PV auf `disk1` | Automatischer Failover; mit synchroner Replikation (Quorum) ohne Datenverlust | Instanz auf dem Node fällt aus, die übrigen laufen weiter; nach dem Tausch PVC und Pod der Instanz löschen, CloudNativePG baut ein neues Replikat aus dem Primary |
| S3 (Buckets `data`, `archive`) | **SeaweedFS**: 3 Master (Raft), je Node ein Volume-Server, 2 Filer mit Metastore in PostgreSQL (eigener Cluster im Namespace `storage`), 2 S3-Gateways; Replikation je Bucket | Volume-Server auf `disk2` | Lesen/Schreiben läuft weiter; fehlende Kopien werden nach Rückkehr bzw. auf den übrigen Nodes neu angelegt | Volumes dieser Platte fehlen, Daten liegen noch auf den Replikaten; nach dem Tausch stellt die Reparatur die Kopien wieder her |
| Valkey (PDFCraft), Modell-Cache | – (reproduzierbar, flüchtig) | `emptyDir` bzw. lokales PV | Pod startet auf anderem Node neu | wie Node |

- **SeaweedFS-Replikation:** Je Bucket/Collection konfigurierbar. Start mit **`001`** (2 Kopien auf verschiedenen Nodes) für `data` und `archive`: Bei 3 Nodes bleiben
  nach einem Node-Ausfall zwei Server für neue Volumes übrig, Schreibzugriffe laufen weiter. `002` (3 Kopien) braucht mindestens vier Nodes, weil
  sonst bei einem Ausfall keine neuen Volumes mehr angelegt werden können (nach unserem Kenntnisstand, im Spike mit Ausfalltest zu bestätigen).
  Der Archiv-Bucket hat zusätzlich das Offsite-Replikat ([Abschnitt 8](#8-offsite-backup-und-archiv-replikat)). Erasure Coding (10+4) braucht deutlich mehr Nodes und entfällt.
- **PostgreSQL:** synchrone Replikation (Quorum, `ANY 1`) ist der Standard für Mandanten-DBs (kein Datenverlust beim Failover); bei Last- oder
  Latenzproblemen asynchron mit dem RPO-Hinweis in [operations.md](operations.md#backup-und-restore).
- **Kapazität:** Nutzbar ist Rohkapazität / 2 (SeaweedFS `001`) bzw. / 3 (PostgreSQL). Damit die Selbstheilung nach einem Node-Ausfall auf die
  zwei verbleibenden Nodes passt, SeaweedFS-Platten unter etwa 45 % der Rohkapazität belegen; Alarm bei Füllstand.
- **Plattentausch (Runbook in E12-15):** Ausfall erkennen (Alarm SMART/Füllstand/Pod-Fehler) → neue SSD einbauen, formatieren, unter demselben Pfad mounten →
  PostgreSQL-Instanz neu aufbauen lassen → SeaweedFS-Volume-Server neu starten, Reparatur (`volume.fix.replication`, per CronJob in `weed shell`) und Balancierung
  laufen. Auf den Dell-Servern per Hot-Swap ohne Abschalten des Servers.

### StorageClasses

| StorageClass | Backend | Zugriff | Verwendung |
| --- | --- | --- | --- |
| `fedifinance-local` (Standard) | lokale Verzeichnisse auf `disk1` (k3s `local-path-provisioner`, `nodePathMap`), `volumeBindingMode: WaitForFirstConsumer`, `reclaimPolicy: Delete` | RWO, an den Node gebunden | PostgreSQL (CloudNativePG), Rauthy-Cache (falls nicht `emptyDir`), übrige PVCs |
| SeaweedFS-Volume-Daten | direkt `disk2` (hostPath/lokales PV des Volume-Servers) | – | nur der Volume-Server |
| S3 (SeaweedFS) | SeaweedFS-S3-Gateway | S3 | Buckets `data` und `archive` je Mandant |

- Lokale PVs haben **keine Kapazitätsdurchsetzung, keine CSI-Snapshots und kein Umziehen** zwischen Nodes: Das ist gewollt, weil die Dienste selbst replizieren.
  Quotas je Mandant: `ResourceQuota` für PVC-Größen (E12-05) und Füllstandsalarme; strikte Dateisystem-Quotas (z. B. XFS-Projekt-Quota über OpenEBS LocalPV Hostpath) und
  Bucket-Quotas (Größe, Objektanzahl) im SeaweedFS werden im Spike E12-04 geprüft.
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

- **Offsite ist Pflicht.** Die Replikation im Cluster (CloudNativePG, SeaweedFS) schützt vor Ausfall von Node oder Platte, nicht vor Fehlbedienung, Softwarefehlern, Brand oder Ransomware. Das Ziel liegt an einem anderen Standort bzw. bei einem anderen Anbieter, in der EU, mit eigenen Zugangsdaten und Verschlüsselung.
- **Wer sichert was:** Jeder Dienst sichert seine Daten selbst offsite: PostgreSQL per Barman (WAL + Basis-Backup), das Archiv per Archiv-Replikator. **Velero** sichert nur Kubernetes-Objekte (Manifeste, CRs, Secrets). Es gibt keine CSI-Snapshots, und das Velero-Dateibackup unterstützt nach unserem Kenntnisstand hostPath-artige lokale Volumes nicht; die verbleibenden PVCs (Valkey, Modell-Cache) sind reproduzierbar und werden nicht gesichert. Der Cluster-Zustand (etcd) wird per k3s-Snapshot in den Bucket `cluster` geschrieben.
- **Ziel (Entscheidung):** S3 mit Object Lock und Versioning. Referenz: eigener SeaweedFS-Server (OSS, Object Lock getestet, siehe oben) an einem zweiten Standort, mit eigener Redundanz (mindestens gespiegelte Platten bzw. zwei Server), damit nicht eine einzelne SSD das Backup verliert; gleichwertig ein EU-S3-Dienst eines anderen Anbieters mit nachgewiesenem Object Lock. Garage unterstützt nach unserem Kenntnisstand kein Object Lock und scheidet aus; MinIO scheidet aus (AGPL, keine Community-Images mehr).
- **Archiv-Replikat:** Der Archiv-Replikator (CronJob des Backends) kopiert jedes Archivobjekt in den Offsite-Bucket des Mandanten, übernimmt Retention-Modus und -Datum, prüft den SHA-256 und meldet Rückstand als Metrik. Die SeaweedFS-eigene Cluster-Replikation (`filer.sync`/`filer.backup`) wird bewusst nicht verwendet: Sie repliziert auch Fehler und Löschmarker, und die Retention-Semantik wäre nicht geprüft. Der Replikator-User darf nur schreiben.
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
| E12-01 / E12-04 | k3s-Cluster-Basis, lokale SSDs, SeaweedFS-Cluster (Replikation, Filer-Metastore), StorageClass, Chart-Werte `s3.*`, Quotas, Verschlüsselung, Spike zu Object Lock |
| E12-07 / E12-09 / E12-10 | Provisioning von Buckets, Benutzern und Secrets (Provisioner-Job), Rotation, Offboarding mit bestehen bleibendem Archiv-Bucket |
| E12-14 / E12-15 | Node-Plattform (Hardware-Abnahme Dell PowerEdge R340/R350/R360, Mac mini nur Rückfall), Plattentausch- und Ausfalltests |
| E13-01 / E13-02 / E13-03 | Offsite-Ziel mit Object Lock, Velero (nur Objekte), Barman |
| E13-11 | Archiv-Replikator |
| E17 | Monitoring und Alarme für Platten, CloudNativePG und SeaweedFS |
