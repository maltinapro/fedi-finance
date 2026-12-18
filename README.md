<p align="center">
  <img src="assets/logo.svg" alt="FediFinance logo" width="360" />
</p>

# FediFinance

Föderierte, GoBD-konforme Buchhaltungssoftware. Jedes Unternehmen betreibt einen eigenen FediFinance-Server;
Server tauschen Stammdaten und Belege (z. B. Rechnungen) über **ActivityPub** aus – dezentral wie Mastodon.

## Kernideen

- **Föderation**: Geschäftspartner werden über ihre Domain (z. B. `f1.com`) gefunden und verknüpft; Partner ohne FediFinance erreicht später optional Peppol ([docs/peppol.md](docs/peppol.md)).
- **GoBD & DSGVO**: revisionssichere Buchführung, Datensparsamkeit; PDFs und E-Rechnungen (ZUGFeRD/XRechnung) erzeugt
  [PDFCraft](https://github.com/maltinapro/pdfcraft) per REST, FediFinance speichert und archiviert sie.
- **Gestaltung**: Material Design 3 mit dem Design-System und Belegeditor von PDFCraft.
- **Mandantenfähig**: pro Kunde ein Kubernetes-Namespace (Helm-Release) mit eigener DB, Storage und KI.
- **KI-Assistent**: eigenes Datensilo pro Kunde, beantwortet Fragen zu Buchhaltung und Bedienung.
- **Offen**: nur Open-Source-Infrastruktur (Rust, TypeScript, PostgreSQL, Rauthy, Helm, Velero, vLLM); einzige Ausnahme ist ERiC für die ELSTER-Übermittlung ([docs/elster.md](docs/elster.md)).

## Status

Das Projekt-Fundament (Epic E00), das Rust-Backend-Grundgerüst (Epic E01: HTTP-Server, Postgres, Migrationen, OpenAPI, Audit-Log, Jobs, Image), Identity (Epics E02, E22) und das Frontend-Grundgerüst (Epic E03: Rauthy-Login, rollenabhängige Shell in Material Design 3, de/en, Image; Details in [docs/frontend.md](docs/frontend.md)) stehen. Fachlicher Anwendungscode folgt mit E04 ff.
Konzept und Arbeitspakete:

- [Dokumentation](docs/README.md)
- [Roadmap & Epics](docs/roadmap.md)
- [AGENTS.md](AGENTS.md) – Hinweise für KI-Agenten / Mitwirkende

## Entwicklung

Voraussetzungen: Rust (stable), Node.js ≥ 24, Docker mit Compose (auch für `cargo test`, Testcontainers), Helm, `make`.

| Befehl | Zweck |
| --- | --- |
| `make dev` | Dev-Umgebung starten (Postgres, Rauthy, Mailpit, S3 (RustFS), Valkey, PDFCraft), Buckets/Benutzer und PDFCraft-Token anlegen |
| `make dev-check-s3` | Schutz des Archiv-Buckets prüfen (Object Lock, Dev-Zugangsdaten) |
| `make dev-check` | Smoke-Test: PDFCraft `/health` und `POST /v1/invoices` |
| `make dev-federation` / `make dev-check-federation` / `make dev-federation-down` | Föderations-Testumgebung mit drei Instanzen starten / E2E-Test ausführen / stoppen (siehe [docs/federation.md](docs/federation.md#föderations-testumgebung-e05-12)) |
| `make dev-demo` | Demo-Szenario Unternehmensgruppe: frischer Stack, Holding + zwei Töchter verbinden sich, tauschen Rechnungen und melden Zahlungen (siehe [docs/federation.md](docs/federation.md#demo-szenario-unternehmensgruppe-e05-13)) |
| `make dev-down` / `make dev-reset` | Dev-Umgebung stoppen / inkl. Daten löschen |
| `make migrate` · `make run` | Migrationen anwenden / Backend gegen die Dev-Umgebung starten (<http://localhost:8080>, [docs/backend.md](docs/backend.md)) |
| `make openapi` | OpenAPI-Spezifikation und TypeScript-Typen neu erzeugen |
| `make lint` · `make test` · `make build` | Prüfen, testen, bauen (Rust, TypeScript, Helm) |
| `make check` | Alles wie in der CI |
| `make fmt` | Code formatieren |

Das Frontend ist **nicht** Teil von `make dev`: es läuft separat mit `cd frontend && npm install && npm run dev` unter <http://localhost:5173> (leitet `/api` an das Backend auf Port 8080 weiter; Anmeldung über Rauthy, Konfiguration in `frontend/public/config.json`, siehe [docs/frontend.md](docs/frontend.md)). Das Handbuch (Deutsch/Englisch, `frontend/manual/`) ist als statische Seiten unter `/handbuch/` (Englisch `/en/manual/`) erreichbar, gebaut wie bei PDFCraft; die Felder verweisen per „?“ auf den passenden Abschnitt. Dienste der Dev-Umgebung: Rauthy <http://localhost:8081/auth/v1>, Mailpit <http://localhost:8025>, PDFCraft <http://localhost:3000>, S3 <http://localhost:9000>, S3-Konsole <http://localhost:9001/rustfs/console/index.html> (Login `fedifinance-admin`), Postgres `localhost:5432`.

Struktur: `backend/` (Rust), `frontend/` (TypeScript/React), `deploy/` (Helm, Dev-Umgebung), `ai/`, `docs/`.

## Lizenz

Siehe [LICENSE](LICENSE).
