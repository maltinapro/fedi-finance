# S3-Provisioning für RustFS (`deploy/rustfs/`)

Buckets, Benutzer, Policies, Lifecycle-Regeln und Quota eines Mandanten als Code (E23-03). Dieselben Dateien nutzen
der Dev-Stack (E23-04) und der Provisioning-Job (Helm-Hook) im Mandanten-Namespace (E12-07). Jeder Mandant hat seinen
eigenen RustFS-Cluster; das Skript läuft je Mandant mit dem Root-Zugang aus dem Secret `s3-root` dieses Namespace
(Konzept: [`docs/storage.md`](../../docs/storage.md) §3–§5).

| Datei | Inhalt |
| --- | --- |
| `policies/data.json` | Policy-Vorlage für den Data-Benutzer (Platzhalter `@BUCKET@`): Lesen, Schreiben, Löschen im Bucket `data` |
| `policies/archive.json` | Policy-Vorlage für den Archiv-Benutzer: Lesen, Schreiben mit Retention/Legal Hold, Lese-Rechte der Startup-Prüfung (E08-01); kein Löschen, kein Bypass, keine Bucket-Änderung |
| `lifecycle/data.json` | Lifecycle-Regeln im Importformat von `rc`: `uploads/` 30 Tage, `previews/`/`exports/` 7 Tage, `tmp/` 1 Tag, abgebrochene Multipart-Uploads nach 1 Tag; `branding/` und `ai/` ohne Regel |
| `provision-tenant.sh` | legt alles idempotent an (POSIX `sh`, nur `rc`, `sed`, `tr` aus dem RustFS-Image) |
| `check-archive.sh` | prüft Object Lock und die Trennung der Benutzer |

Der statische Test `backend/crates/api/tests/s3_policies.rs` hält die Policies und Lifecycle-Regeln fest.

## `provision-tenant.sh`

Eingaben per Umgebung; jeder Wert außer `DATA_QUOTA` und `RUSTFS_CONFIG_DIR` geht auch als `…_FILE` (Pfad zu einer
Datei mit dem Wert, z. B. aus dem gemounteten Secret `s3-root` mit den Schlüsseln `RUSTFS_ACCESS_KEY`/`RUSTFS_SECRET_KEY`):

| Variable | Bedeutung |
| --- | --- |
| `S3_ADMIN_ENDPOINT`, `S3_ADMIN_ACCESS_KEY`, `S3_ADMIN_SECRET_KEY` | Endpoint und Root-Zugang des Mandanten-Clusters |
| `DATA_BUCKET`, `ARCHIVE_BUCKET` | Bucketnamen; zugleich Namen der Policies |
| `DATA_ACCESS_KEY`, `DATA_SECRET_KEY` | Zugang des Data-Benutzers (Backend) |
| `ARCHIVE_ACCESS_KEY`, `ARCHIVE_SECRET_KEY` | Zugang des Archiv-Benutzers |
| `DATA_QUOTA` | optional, Quota des Data-Buckets (z. B. `10GiB`, im Cluster aus dem Ressourcenprofil, E12-11) |
| `RUSTFS_CONFIG_DIR` | optional, Verzeichnis mit `policies/` und `lifecycle/` (Standard: Verzeichnis des Skripts) |

Ablauf: Alias setzen → Bucket `data` anlegen → Bucket `archive` mit Versioning und Object Lock anlegen und beides
prüfen → Policies (Name = Bucketname) anlegen bzw. überschreiben → Benutzer anlegen bzw. Secret neu setzen → Policy
zuweisen → Lifecycle-Regeln mit `rc bucket lifecycle rule import` **ersetzen** (nie `rule add`, das hängt bei jedem Lauf
eine Regel an) → optional Quota. Ein zweiter Lauf ändert nichts und endet mit 0. Existiert der Archiv-Bucket ohne
Object Lock, bricht das Skript ab (`rc` meldet „Object Lock is not enabled; it cannot be enabled retroactively“):
Object Lock lässt sich nicht nachträglich sicher aktivieren, der Bucket muss neu angelegt werden.

Das Skript gibt keine Secrets aus und schreibt keine Kubernetes-Secrets; Erzeugen der Zugangsdaten und Schreiben von
`fedifinance-s3-data`/`fedifinance-s3-archive` gehören zu E12-07.

Beispiel gegen einen lokalen RustFS (Container `rustfs` im Docker-Netz `rustfs`, Werte in `tenant.env`):

```sh
docker run --rm --network rustfs --env-file tenant.env \
  -v "$PWD/deploy/rustfs:/etc/fedifinance/rustfs:ro" \
  --entrypoint sh rustfs/rustfs:1.0.7 /etc/fedifinance/rustfs/provision-tenant.sh
```

Ergebnis prüfen: `rc admin user info <alias> <access-key>` zeigt je Benutzer genau seine Policy,
`rc bucket lifecycle rule export <alias>/<data-bucket>` die fünf Regeln, `rc bucket version info` und
`rc retention info --default` am Archiv-Bucket „Enabled“ bzw. `ENABLED` (das Skript meldet
„Versioning: enabled, Object Lock: enabled (verified)“).

### Variante: eingeschränkter Provisioner statt Root

Soll später ein Provisioner-Benutzer ohne `admin:AttachUserOrGroupPolicy` laufen (E23-01 Punkt 6), entfallen
`admin policy create/attach`. Der Zugriff wird dann per **Bucket-Policy** vergeben (`rc bucket policy set`): dieselben
Aktionen wie in `policies/*.json`, als `Principal` der reine Access-Key (`{"AWS": ["<access-key>"]}`); für das Schreiben
mit Lock-Headern braucht der Archiv-Benutzer auch dort `s3:PutObjectRetention`.

## `check-archive.sh`

```sh
check-archive.sh [GOVERNANCE|COMPLIANCE]   # Standard GOVERNANCE (Dev); Produktion: COMPLIANCE
```

Gleiche Umgebung wie oben (`S3_ENDPOINT` oder `S3_ADMIN_ENDPOINT`, `DATA_*`, `ARCHIVE_*`; der Root-Zugang wird nicht
gebraucht). Mit dem Archiv-Benutzer wird `checks/<zeitstempel>` mit Retention von einem Tag abgelegt (`rc pipe
--retention-mode … --retain-until …`); erwartet wird: Löschen der Version scheitert (auch mit `--bypass`), Verkürzen der
Frist scheitert, der Data-Benutzer kann nicht in den Archiv-Bucket schreiben, aber in `tmp/` schreiben, lesen und löschen.
Jeder Lauf hinterlässt ein gesperrtes Prüfobjekt. Aufrufer: `make dev-check-s3` (E23-04), je Mandanten-Cluster als
`helm test` (E12-04) und E13-01.
