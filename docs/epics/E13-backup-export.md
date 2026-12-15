# E13 – Backup, Restore & Datenexport

**Phase:** 2 · **Abhängig von:** E08, E12 · **Status:** offen

## Ziel
Zuverlässige Backups (Velero für Kubernetes-Objekte, DB-Backups per Barman, Archiv-Replikator, reine Datensicherung) und ein einfacher vollständiger Datenexport als Archiv für Kunden.

## Kontext / Links
[operations.md](../operations.md)

## Definition of Done
- Automatische Backups je Mandant, getestete Restores (Namespace + DB PITR), Kunden-Export per Klick.

## Issues
- [ ] **E13-01 Offsite-Backup-Ziel** – S3 mit Object Lock und Versioning an anderem Standort/Anbieter in der EU (Referenz: RustFS auf einem eigenen Server mit mindestens zwei Platten und Erasure Coding über die Platten, oder auf zwei Servern; gleichwertig EU-S3-Dienst mit Object Lock; Garage/MinIO scheiden aus; **ein gemeinsames Offsite-Ziel des Betreibers** mit einem Bucket je Mandant, nicht je Mandant ein eigener Offsite-Cluster), Buckets `velero`, `postgres`, `cluster`, `archive-<tenant>` mit getrennten Zugangsdaten (kein Löschen von Versionen, keine Lifecycle-Änderung), Verschlüsselung, Offline-Hinterlegung des Kopia-Passworts ([operations.md](../operations.md#backup-und-restore)). AK: ADR + bestandener Object-Lock-Test (Retention, Löschen auch mit Bypass abgelehnt) = `deploy/rustfs/check-archive.sh` im Modus `COMPLIANCE`.
- [ ] **E13-02 Velero-Setup** – Velero für Kubernetes-Objekte (Manifeste, CRs, Secrets; **keine Volume-Daten**: auf lokalen PVs gibt es keine CSI-Snapshots, die Dienste sichern sich selbst, siehe E13-03/E13-11), Schedules je Mandanten-Namespace (täglich 30 Tage, wöchentlich 12 Wochen) und für die Cluster-Basis, Backup-Storage-Location Offsite; PVCs ohne Backup-Bedarf (Valkey, Modell-Cache) ausdrücklich ausgenommen; k3s-etcd-Snapshots per S3-Upload in den Bucket `cluster`. AK: Backup + Restore der Objekte getestet (Namespace wiederherstellen, CloudNativePG-Cluster per Barman aufs Neue starten), Daten liegen nachweislich offsite.
- [ ] **E13-03 Datenbank-Backup** – CloudNativePG mit Barman-Cloud-Plugin zum Offsite-Ziel, WAL-Archivierung (`archive_timeout` 5 min), tägliches Basis-Backup, PITR 30 Tage. Die Datenbank `rauthy` (Benutzer, Passwort-Hashes, Passkeys, SSO-Anbindungen; E22/E12-17) liegt im CNPG-Cluster des Mandanten und ist damit im selben Backup. AK: Restore auf Zeitpunkt getestet; nach dem Restore passen Benutzer und Fachdaten zusammen (gleicher Zeitpunkt, Anmeldung und Rollen wie vorher).
- [ ] **E13-04 Logischer Datenexport** – Job erzeugt Archiv (JSON/CSV, PDFs, `manifest.json` mit SHA-256, `index.xml`); enthält die Benutzerliste aus Rauthy (Name, E-Mail, Rollen, Status, Ablaufdatum; **ohne** Passwort-Hashes, Passkeys und Sitzungen, über `/api/v1/users`). AK: Archiv vollständig und prüfbar.
- [ ] **E13-05 Export im UI/API** – Anfordern, Fortschritt, Download (zeitlich begrenzter Link), Benachrichtigung über E04-14. AK: Rollenrecht „Export".
- [ ] **E13-06 Import/Wiederherstellung aus Archiv** – Migration zwischen Instanzen/Umzug. AK: Roundtrip-Test (Export → Import = identisch).
- [ ] **E13-07 Restore-Tests automatisiert** – Monatlich Restore eines Mandanten in Test-Namespace (Velero + DB-PITR + Hash-Prüfung aller Archivobjekte), halbjährlich vollständiger Notfall-Test (Verlust Cluster/Standort). AK: Bericht/Alarm.
- [ ] **E13-08 RPO/RTO & Runbooks** – Ziele festgelegt (DB RPO ≤ 5 min, Kubernetes-Objekte 24 h, Archiv ≤ 15 min; RTO Mandant ≤ 4 h, Cluster-Verlust ≤ 48 h, siehe [operations.md](../operations.md#backup-und-restore)); Notfall-Handbuch inkl. Verlust des Offsite-Ziels und Kopia-Passworts. AK: Runbooks getestet.
- [ ] **E13-09 Löschkonzept für Backups** – Backup-Retention vs. DSGVO/Aufbewahrung; beim Offboarding löscht das Entfernen des Namespace und der Datenbank auch alle Identitätsdaten (Rauthy-DB, E11/E12-10), Backups laufen nach ihrer Aufbewahrung aus. AK: Dokument.
- [ ] **E13-10 KI-Daten** – Chats und Index (liegen in der Mandanten-DB, Barman) sowie Adapter (Objekte in `data/ai/`, in Replikator-Umfang bzw. Export aufnehmen) in Backup/Export einbeziehen (E14). AK: Vollständigkeitstest.
- [ ] **E13-11 Archiv-Replikator** – CronJob im Backend kopiert Archivobjekte (`archive`-Bucket des RustFS-Clusters im Mandanten-Namespace, Endpoint `http://s3.tenant-<id>.svc:9000`, NetworkPolicy erlaubt den Replikator) in den Offsite-Bucket des Mandanten mit gleicher Retention/gleichem Modus und sichert das Präfix `uploads/` des `data`-Buckets (nicht gesperrt), prüft SHA-256, Replikationsstatus in der DB, Metriken (Rückstand, Fehler); nur schreibende Zugangsdaten. Im Archivmodus nach dem Offboarding (E12-10) muss die Replikation bis Fristende weiterlaufen oder vorher abgeschlossen sein. AK: Test mit RustFS (Object Lock); Alarm bei Rückstand > 1 h; Rückspielen in neuen Bucket getestet.
