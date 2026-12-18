# Dokumentation

| Dokument | Inhalt |
| --- | --- |
| [architecture.md](architecture.md) | Komponenten, Mandantenmodell, Datenhaltung |
| [backend.md](backend.md) | Rust-Backend: Crates und Schichten, Konfiguration, API-Konventionen, OpenAPI, Audit-Log, Jobs, Tests, Image |
| [identity.md](identity.md) | Rauthy je Mandant, Konfiguration als Code, Token-Prüfung, Rollen-/Rechte-Matrix, SSO/IdP-Anbindung, MFA |
| [frontend.md](frontend.md) | Frontend: Bausteine, Struktur, Laufzeit-Konfiguration, Anmeldung, Navigation und Rechte, Handbuch und Hilfe-Links, Image |
| [federation.md](federation.md) | ActivityPub-Design, Discovery, Nachrichtentypen |
| [vocabulary.md](vocabulary.md) | Offene Spezifikation des FediFinance-Vokabulars `ns/v1` (JSON-LD-Context, `ff:Company`, `ff:Invoice`, `ff:InvoiceStatus`, JSON-Schemas in `ns/v1/`) |
| [peppol.md](peppol.md) | Peppol als optionaler Transportweg neben ActivityPub (Kanalwahl, Betriebsmodelle, Format) |
| [compliance.md](compliance.md) | GoBD, Aufbewahrung, E-Rechnung, DSGVO |
| [pdfcraft.md](pdfcraft.md) | PDFCraft: Funktionsumfang, REST-Anbindung, Betrieb, Frontend-Strategie, Anforderungen |
| [design.md](design.md) | Design-Leitfaden (Material Design 3, übernommen aus PDFCraft) |
| [elster.md](elster.md) | ELSTER-Anbindung über ERiC (Ausnahme vom OSS-Grundsatz, Hersteller-ID, Zertifikat, Architektur, Verfahren) |
| [ai.md](ai.md) | KI-Konzept, Modellempfehlung, Training |
| [storage.md](storage.md) | S3-Buckets `data`/`archive` (Object Lock), Zugangsdaten, selbstreplizierende Dienste auf lokalen SSDs (CloudNativePG, RustFS), Offsite-Backup |
| [operations.md](operations.md) | Kubernetes, Helm, Backup, Export |
| [market.md](market.md) | Markt, Wettbewerb (DATEV, Odoo, sevDesk, Lexware, Open Source), Alleinstellungsmerkmale, Positionierung |
| [decisions.md](decisions.md) | Getroffene Entscheidungen und offene Fragen |
| [roadmap.md](roadmap.md) | Epics, Reihenfolge, Status |
| [epics/](epics/README.md) | Epics mit Issues/Tasks |

Hinweis: Rechtliche Aussagen (GoBD, Steuer, Aufbewahrung) sind Arbeitsstand und müssen vor produktivem Einsatz
von einer Steuerberatung bzw. Rechtsberatung geprüft werden.
