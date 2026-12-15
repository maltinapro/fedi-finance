# deploy/rustfs – Buckets, Benutzer und Policies als Code

Buckets, Benutzer, Policies, Lifecycle-Regeln und Quota **eines Mandanten** entstehen aus diesen Dateien (E23-03,
[storage.md §5](../../docs/storage.md#5-zugangsdaten-und-provisioning)). Dieselben Dateien nutzen der Dev-Stack (E23-04) und der
Provisioning-Job (Helm-Hook) im Mandanten-Namespace (E12-07). Jeder Mandant hat seinen eigenen RustFS-Cluster; das Skript läuft je
Mandant mit dessen Root-Zugang (Secret `s3-root`). Einen zentralen Provisioner mit Admin-Zugang auf alle Mandanten gibt es nicht.

| Datei | Inhalt |
| --- | --- |
| `provision-tenant.sh` | idempotentes Provisioning (POSIX `sh`, nur `rc` und `sed`); ein zweiter Lauf ändert nichts |
| `check-archive.sh` | prüft den Schutz des Archiv-Buckets mit den echten Zugangsdaten (Löschen, Frist verkürzen, Zugriff des Data-Benutzers) |
| `policies/data.json` | Policy-Vorlage Bucket `data` (Platzhalter `@BUCKET@`) |
| `policies/archive.json` | Policy-Vorlage Bucket `archive`: lesen, schreiben, Retention und Legal Hold, **kein** Löschen, kein Bypass, keine Bucket-Änderung |
| `lifecycle/data.json` | Lifecycle-Regeln für `uploads/` (30 Tage), `previews/` (7), `exports/` (7), `tmp/` (1) sowie Abbruch unvollständiger Multipart-Uploads nach 1 Tag; `branding/` und `ai/` ohne Regel |

Der statische Test `backend/crates/api/tests/s3_policies.rs` prüft die Policies (keine verbotenen Aktionen, nur der Bucket-Platzhalter als
Ressource) und die Lifecycle-Präfixe.

## provision-tenant.sh

Eingaben per Umgebung; jeder Wert `NAME` kann auch als `NAME_FILE` (Pfad einer Datei, z. B. aus dem gemounteten Secret) angegeben werden.
Fehlende Pflichtwerte brechen mit einer Meldung ab. Secrets werden nie ausgegeben.

| Variable | Bedeutung |
| --- | --- |
| `S3_ADMIN_ENDPOINT` | Endpoint des Clusters, z. B. `http://s3.tenant-acme.svc:9000` |
| `S3_ADMIN_ACCESS_KEY`, `S3_ADMIN_SECRET_KEY` | Root-Zugang des Clusters (im Cluster: Schlüssel `RUSTFS_ACCESS_KEY`/`RUSTFS_SECRET_KEY` aus `s3-root`) |
| `DATA_BUCKET`, `ARCHIVE_BUCKET` | Bucketnamen (zugleich Policy-Namen) |
| `DATA_ACCESS_KEY`, `DATA_SECRET_KEY` | Benutzer nur für den Data-Bucket |
| `ARCHIVE_ACCESS_KEY`, `ARCHIVE_SECRET_KEY` | Benutzer mit den eingeschränkten Rechten für den Archiv-Bucket |
| `DATA_QUOTA` | optional, z. B. `10GiB` (Ressourcenprofil des Mandanten, E12-11) |
| `RUSTFS_CONFIG_DIR` | Verzeichnis mit `policies/` und `lifecycle/` (Standard: Verzeichnis des Skripts) |

Beispiel (Dev, Skripte und Vorlagen in das RustFS-Image gemountet; das Image kennt `rc`):

```sh
docker run --rm --network host \
  -v "$PWD/deploy/rustfs:/etc/fedifinance/rustfs:ro" \
  -e S3_ADMIN_ENDPOINT=http://localhost:9000 \
  -e S3_ADMIN_ACCESS_KEY=... -e S3_ADMIN_SECRET_KEY=... \
  -e DATA_BUCKET=acme-data -e ARCHIVE_BUCKET=acme-archive \
  -e DATA_ACCESS_KEY=... -e DATA_SECRET_KEY=... \
  -e ARCHIVE_ACCESS_KEY=... -e ARCHIVE_SECRET_KEY=... \
  --entrypoint sh rustfs/rustfs:<tag> /etc/fedifinance/rustfs/provision-tenant.sh
```

Verhalten und Grenzen (geprüft gegen `rustfs/rustfs:1.0.7`, `rc` 0.1.38):

- Der Archiv-Bucket entsteht mit Versioning und Object Lock. Existiert er schon **ohne** Object Lock, bricht `rc` mit einem Konflikt ab
  und das Skript endet mit einer klaren Meldung: Object Lock lässt sich nicht nachträglich sicher aktivieren, ein neuer Bucket ist nötig.
- `policy create` überschreibt eine vorhandene Policy, `user add` legt den Benutzer an bzw. setzt das Secret neu (Basis der Rotation, E12-09).
- Lifecycle nur per `rule import` (ersetzt alle Regeln); `rule add` wäre nicht idempotent. Das Importformat kennt
  `abortIncompleteMultipartUploadDays`; es steht in jeder der vier Regeln, damit der Export genau vier Regeln zeigt.
- Das Skript legt die `rc`-Konfiguration (mit dem Root-Secret) in einem temporären `HOME` ab und löscht sie am Ende.
- Das Skript schreibt keine Kubernetes-Secrets; Zugangsdaten erzeugen und `fedifinance-s3-data`/`fedifinance-s3-archive` schreiben ist Teil von E12-07.
- Ein Lauf mit Root-Zugang des eigenen Clusters darf `admin policy attach`. Das Recht `admin:AttachUserOrGroupPolicy` erlaubt die
  Selbstzuweisung von `consoleAdmin` (E23-01 Punkt 6) und gehört deshalb **nicht** in einen eingeschränkten Provisioner-Benutzer. Soll später ein solcher
  statt Root laufen, wird der Zugriff stattdessen per **Bucket-Policy** vergeben (`s3:PutBucketPolicy`; `Principal` ist der reine Access-Key-Name,
  z. B. `{"AWS":["acme-archive-user"]}`; Schreiben mit Lock-Headern braucht `s3:PutObjectRetention`).

Prüfung nach einem Lauf:

```sh
rc admin user info ff <DATA_ACCESS_KEY>      # Policies: <DATA_BUCKET>
rc bucket lifecycle rule export ff/<DATA_BUCKET>   # genau 4 Regeln
rc bucket create ff/<ARCHIVE_BUCKET> --with-versioning --with-lock --ignore-existing
                                            # Versioning: enabled, Object Lock: enabled (verified)
```

## check-archive.sh

```sh
check-archive.sh GOVERNANCE|COMPLIANCE
```

`GOVERNANCE` in Dev, `COMPLIANCE` in Produktion. Eingaben: `S3_ENDPOINT`, `DATA_BUCKET`, `ARCHIVE_BUCKET`, `DATA_ACCESS_KEY`, `DATA_SECRET_KEY`,
`ARCHIVE_ACCESS_KEY`, `ARCHIVE_SECRET_KEY` (jeweils auch `…_FILE`). Das Skript legt `checks/<zeitstempel>` mit einem Tag Retention im Archiv-Bucket ab und
erwartet, dass Löschen der Version und Verkürzen der Frist (mit und ohne Bypass) scheitern, dass der Data-Benutzer nicht ins Archiv schreiben kann und dass er in
`tmp/` schreiben, lesen und löschen darf. Exit-Code ungleich 0 bei jedem Fehlschlag. Das Prüfobjekt bleibt bis zum Ablauf der Frist bestehen
(mit diesen Zugangsdaten nicht löschbar, in `COMPLIANCE` auch sonst nicht).

Einsatz: `make dev-check-s3` (E23-04), `helm test` je Mandanten-Cluster (E12-04), Offsite-Prüfung (E13-01).
