# E17 – Observability, Sicherheit & Betrieb

**Phase:** 2 · **Abhängig von:** E12 · **Status:** offen

## Ziel
Betriebsfähigkeit: Monitoring, Logging, Alerting, Sicherheitsmaßnahmen und Lieferketten-Sicherheit – mandantenfähig.

## Kontext / Links
[operations.md](../operations.md)

## Definition of Done
- Dashboards/Alerts je Mandant und global, zentrale Logs ohne personenbezogene Daten, Security-Scans in CI, dokumentierte Runbooks.

## Issues
- [ ] **E17-01 Metriken** – Prometheus/OpenTelemetry im Backend, Grafana-Dashboards (Latenz, Fehler, Jobs, Föderations-Queue); Rauthy je Mandant über seinen Metrik-Port 9090 (`metrics_enable`, nur intern). AK: Dashboards als Code.
- [ ] **E17-02 Logging** – Strukturierte Logs, Loki, Mandantenlabel, Retention; Rauthy-Events (`EVENT …`: Anmeldungen, Fehlversuche, IP-Sperren, neue Passkeys, [identity.md](../identity.md) §6) aus dem Pod-Log einsammeln; entscheiden, ob sie ins FediFinance-Audit-Log übernommen werden (identity.md §10). AK: Keine PII.
- [ ] **E17-03 Tracing** – OpenTelemetry-Traces (Tempo/Jaeger) über Frontend → Backend → Dienste. AK: Beispiel-Trace.
- [ ] **E17-04 Alerting** – Alertmanager-Regeln (Verfügbarkeit, Backup-Fehler (Velero, Barman), Archiv-Replikationsrückstand, Offsite-Speicher fast voll, Restore-Test-Fehler, Storage-Health (Plattenfüllstand und SMART je Node, CloudNativePG-Instanz down/Replikationsverzug, RustFS je Mandanten-Cluster (Label `rustfs.cluster.id=tenant-<id>`): Laufwerk oder Node offline, Heal-Rückstand, Bucket-Füllstand je Mandant > 80 %, Version weicht vom Standard-Pin ab; Füllstand je Platte `disk2`; Metriken per OTLP, Namen aus E23-01 Punkt 12), Integritätsfehler, Zertifikate). AK: Test-Alarme.
- [ ] **E17-05 Supply-Chain-Sicherheit** – SBOM, Image-Signierung (cosign), Trivy/Grype, `cargo audit`, `npm audit`. AK: In CI.
- [ ] **E17-06 Härtung** – Security-Header, Rate-Limiting, CSRF, Input-Validierung, Penetrationstest-Checkliste. AK: Bericht.
- [ ] **E17-07 Statusseite & SLOs** – Verfügbarkeitsziele, Healthchecks, Statusseite (OSS). AK: SLO-Dokument.
- [ ] **E17-08 Runbooks & Incident-Prozess** – Datenpannen-Meldung (72h), Eskalation. AK: Dokumente.
- [ ] **E17-09 Lasttests** – k6-Szenarien (Rechnungslauf, Föderation, PDF-Erzeugung). AK: Baseline-Bericht.
- [ ] **E17-10 Kostenüberwachung** – Ressourcennutzung je Mandant. AK: Dashboard.
- [ ] **E17-11 Identity-Betrieb (Rauthy)** (aus E22-11) – Alerts je Mandant: `/auth/v1/health` nicht gesund, erhöhte Rate fehlgeschlagener Anmeldungen bzw. IP-Sperren (Events `Invalid logins`, `IP blacklisted`), Credential-Stuffing-Warnung. Update-Strategie: Rauthy ist pre-1.0, Renovate-PRs (Gruppe `rauthy`, kein Automerge, E22-12) nur nach Lesen der Release Notes und grünem Integrationstest; gestaffeltes Ausrollen über die Mandanten (erst Test-Mandant, dann wenige, dann alle), Rückfall per `helm rollback` nur, wenn die Version keine DB-Migration hatte (sonst PITR, E13-03). AK: Alert-Regeln als Code; Update-Runbook.
