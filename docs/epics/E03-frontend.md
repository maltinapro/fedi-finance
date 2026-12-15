# E03 – Frontend-Grundgerüst

**Phase:** 0 · **Abhängig von:** E00, E02 · **Status:** fertig (offen: Mandantenlogo/-name und Benachrichtigungs-Badge, Umstieg auf das Design-Paket)

## Ziel
TypeScript-Frontend mit Login, Layout, Navigation, Design-System und API-Anbindung; Basis für alle Fachmodule und den KI-Chat.
Gestaltung in **Material Design 3** wie PDFCraft: Design-Fundament (Tokens, Komponenten, Icons) wird aus PDFCraft
übernommen, Shell und Seiten werden für FediFinance neu gebaut.

## Kontext / Links
[design.md](../design.md) (verbindlich), [pdfcraft.md](../pdfcraft.md#6-frontend-strategie) (Frontend-Strategie),
PDFCraft-[Design-Guide](https://github.com/maltinapro/pdfcraft/blob/main/docs/16-design-guide.md), Logo: `assets/logo.svg`,
[decisions.md](../decisions.md)

## Definition of Done
- Angemeldeter Benutzer sieht ein rollenabhängiges Layout im M3-Design (hell/dunkel/System), Spracheinstellung (de/en), Tests laufen in CI.
- Übernommener PDFCraft-Code ist mit Quell-Commit dokumentiert; Abweichungen stehen in design.md.

## Issues
- [x] **E03-01 Framework-Entscheidung & Setup** – React 19 + Vite + TypeScript wie PDFCraft (damit Komponenten und Editor übernommen werden können); Router mit echten Pfaden und Auth-Guards (statt PDFCraft-Hash-Router), Server-State (Vorschlag TanStack Query). AK: ADR + Skelett.
  *Umgesetzt:* [frontend.md](../frontend.md), ADR in [decisions.md](../decisions.md): `react-router`, TanStack Query, `openapi-fetch`, `oidc-client-ts`.
- [x] **E03-02 Design-System (Material Design 3 aus PDFCraft)** – `tokens.css` (Farbrollen, Zonenfarben, hoher Kontrast, `forced-colors`, Typografie Inter self-hosted, Abstände, Radien, Motion), `components/ui/` + `ui.css`, `icons.tsx` und `theme.ts` aus einem gepinnten PDFCraft-Commit nach `frontend/src/design/` übernehmen; keine UI-Bibliothek (kein Radix/shadcn/Tailwind); WCAG 2.2 AA. AK: Kontrasttest (`tokens.test.mjs`) grün; Komponentenkatalog als Dev-Route statt Storybook; Herkunft in `frontend/src/design/UPSTREAM.md`.
  *Umgesetzt:* Kopie aus PDFCraft `7ebe7f8` (am 15.12.2026 auf `76a47ac` nachgezogen: Snackbar pausiert bei Hover/Fokus) in `frontend/src/design/` (inkl. Kontrasttest in `npm test`), Komponentenkatalog unter `/dev/catalog` (nur Dev-Server), Abweichungen in [design.md](../design.md#3-abweichungen-von-pdfcraft). Das Paket `@maltinapro/pdfcraft-design` braucht ein `read:packages`-Token, daher zunächst die Kopie (E03-10).
- [x] **E03-03 Auth-Integration** – OIDC-Client, Token-Handling (kein Token in localStorage, wenn vermeidbar), Rollen-Guards. AK: Login/Logout-Flow getestet.
  *Umgesetzt:* Code + PKCE, Tokens nur im Arbeitsspeicher, Rollen/Rechte aus `GET /api/v1/me`, Guards `RequireAuth`/`RequirePermission`; Tests für Callback, Guards und 401-Behandlung.
- [x] **E03-04 API-Client** – Generiert aus OpenAPI (E01-06), Fehlerbehandlung, Retry. AK: Typsicher.
  *Umgesetzt:* `openapi-fetch` über `src/api/schema.d.ts`, `ApiError` (RFC 9457) und `NetworkError`, Retry nur für GET/HEAD.
- [x] **E03-05 App-Shell** – M3-Shell nach design.md 2.1: obere Leiste (64/56 px, ohne Umbruch), Ziele Start/Belege/Partner/Buchhaltung/Mehr als Navigationsleiste (< 840 px) bzw. Tabs (≥ 840 px), Mandantenlogo/-name, Überlaufmenü (Benutzer, Sprache, Theme System/Hell/Dunkel, Abmelden), Benachrichtigungs-Badge. AK: kein Überlauf bei 320–1440 px; Screenshot-Matrix.
  *Umgesetzt:* Obere Leiste, Tabs/Navigationsleiste, Überlaufmenü, Theme. **Offen:** Mandantenlogo/-name und Benachrichtigungs-Badge (noch keine Datenquelle, Platzhalter mit Produktlogo; Datenquellen als E04-13 und E04-14 geplant); Screenshot-Matrix kommt mit E03-08 (bisher manuell bei 375 und 1100–1280 px geprüft).
- [x] **E03-06 Internationalisierung** – de/en; Muster `tr(de, en)` aus PDFCraft oder Message-Katalog (Entscheidung in E03-01); Zahlen-/Datums-/Währungsformate (geschütztes Leerzeichen). AK: Alle Texte über i18n.
  *Umgesetzt:* Eigener Nachrichtenkatalog (de/en, typsicher), Sprache in `fedifinance.lang`, Formate über `Intl` mit geschütztem Leerzeichen.
- [x] **E03-07 Formular- und Tabellenbausteine** – Formulare mit den gefüllten PDFCraft-Feldern inkl. Fehlerlogik (touched/revealed, `data-field`, Banner mit Sprung zum Feld); Geldbeträge (Dezimal, keine Floats); neue Datentabelle nach design.md 2.2 (sortier-/filterbar, `tabular-nums`, Export, Listenansicht < 840 px), Status-Chips. AK: Wiederverwendbar, im Komponentenkatalog.
  *Umgesetzt:* `TextField`, `MoneyField` (Dezimal-String, `BigInt`), `ErrorSummary` (Sprung per `data-field`), `DataTable` (Sortierung, Filter, CSV-Export, Kartenansicht < 840 px), `StatusChip`. Das Anzeigen von Fehlern nach „touched/revealed“ entscheidet der aufrufende Formularcode.
- [x] **E03-08 E2E-Tests & Screenshot-Matrix** – Playwright gegen Dev-Umgebung; Screenshot-Skript wie PDFCraft (`npm run screenshots`: 320/390/768/1440 px, DE/EN, Hell/Dunkel). AK: Login-Smoke-Test in CI; Matrix lokal reproduzierbar.
  *Umgesetzt:* Playwright (`frontend/e2e/`, `playwright.config.ts`) gegen `make dev` + `make run`: Login-Smoke-Test (Anmelden, Abmelden, Reload, Deep-Link, rollenabhängige Navigation, Sprache/Theme), Layout-Test (kein Überlauf/Umbruch 320–1440 px) und Screenshot-Matrix (`npm run screenshots`, 320/390/768/1440 px × DE/EN × Hell/Dunkel × 7 Seiten nach `frontend/screenshots/`, git-ignoriert). CI-Job `frontend-e2e`. Gefunden und behoben: Kopfzeile lief bei 840–1023 px (deutsch) über; Abmelden startete sofort eine neue Anmeldung, weil der Guard auf den entfernten Benutzer reagierte.
- [x] **E03-09 Container-Image & Auslieferung** – Statisches Bundle (nginx/caddy unprivileged). AK: Image in CI.
  *Umgesetzt:* `frontend/Dockerfile` (nginx-unprivileged), CI-Job `frontend-image` mit SBOM; Konfiguration per gemounteter `config.json` ([frontend.md](../frontend.md#container-image-e03-09)).
- [x] **E03-10 Design-Abgleich mit PDFCraft** – Skript vergleicht `frontend/src/design/` mit dem in `UPSTREAM.md` gepinnten PDFCraft-Commit bzw. dem aktuellen PDFCraft-`main` und listet Drift; Übernahme von Upstream-Änderungen per PR; wird durch das gemeinsame Paket `@maltinapro/pdfcraft-design` (R9, seit PDFCraft `v0.34.0` in GitHub Packages) ersetzt – bevorzugt direkt statt Kopie; dann nur Renovate-Updates und ein `read:packages`-Token für CI/Renovate. AK: CI-Job (nicht blockierend) meldet Drift bzw. Paket eingebunden.
  *Umgesetzt:* `npm run design:drift` (`frontend/scripts/design-drift.mjs`) vergleicht die Kopie mit dem gepinnten Commit (lokale Änderungen) und optional mit `--ref main` (Upstream-Änderungen); nicht blockierender CI-Job `design-drift`. **Offen:** Umstieg auf `@maltinapro/pdfcraft-design`, sobald ein `read:packages`-Token für CI und Renovate bereitsteht (dann entfällt die Kopie samt Skript).
