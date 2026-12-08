# Frontend

Das Frontend (`frontend/`) ist eine Single-Page-App in TypeScript mit React 19 und Vite (wie PDFCraft). Gestaltung und
Bausteine: [design.md](design.md); Strategie für den übernommenen PDFCraft-Code: [pdfcraft.md](pdfcraft.md#6-frontend-strategie).
Umgesetzt in [E03](epics/E03-frontend.md).

## Bausteine und Entscheidungen

| Thema | Entscheidung |
| --- | --- |
| UI | Eigene Komponenten auf dem Design-System aus PDFCraft (`src/design/`); keine UI-Bibliothek (kein Radix/shadcn/Tailwind) |
| Router | `react-router` mit echten Pfaden; Auth-Guard um die Shell (`RequireAuth`), Rechteprüfung pro Seite (`RequirePermission`) |
| Server-State | TanStack Query (`/api/v1/me`, später alle Listen) |
| API-Client | `openapi-fetch` über den generierten Typen `src/api/schema.d.ts` (`make openapi`); Fehler sind `ApiError` (RFC 9457) bzw. `NetworkError` |
| Auth | `oidc-client-ts`: Authorization Code + PKCE gegen den Keycloak-Realm des Mandanten (öffentlicher Client `fedifinance-app`) |
| i18n | Eigener Nachrichtenkatalog (`src/i18n/messages.ts`, de/en); der englische Katalog ist als `Record<MessageKey, string>` typisiert, fehlende Schlüssel brechen den Build |
| Zahlen | Beträge sind Dezimal-Strings wie in der API (`src/lib/money.ts`, `BigInt`), nie `number`/Float |

Der Katalog statt `tr(de, en)` wie in PDFCraft: Texte der Shell und der Fachmodule liegen zentral, sind typsicher und
können später von der KI-/Hilfe-Funktion wiederverwendet werden. Der Belegeditor (E07) bringt seine eigenen Texte aus dem
gemeinsamen Paket mit.

## Struktur

| Pfad | Inhalt |
| --- | --- |
| `src/design/` | Design-System, Kopie aus PDFCraft (Herkunft: `src/design/UPSTREAM.md`); von Prettier ausgenommen |
| `src/components/` | Shell (obere Leiste, Navigation, Überlaufmenü), Theme-Provider, FediFinance-Icons |
| `src/ui/` | Formular- und Tabellenbausteine: `TextField`, `MoneyField`, `ErrorSummary`, `DataTable`, `StatusChip` |
| `src/auth/` | OIDC-Client, `AuthProvider`, Callback, Guards, Rechte (`permissions.ts` spiegelt `fedifinance_domain::auth`) |
| `src/api/` | API-Client, Fehlertypen, `GET /api/v1/me`, generierte Typen |
| `src/i18n/` | Nachrichtenkatalog, `I18nProvider` (Sprache, Datum-/Zahlen-/Währungsformat) |
| `src/pages/` | Seiten; `Catalog.tsx` (Komponentenkatalog) existiert nur in der Entwicklung |
| `src/nav.ts` | Navigationsziele und die Rechte, die sie sichtbar machen |
| `public/` | `config.json` (Laufzeit-Konfiguration), Logo, `theme-init.js` |

## Laufzeit-Konfiguration

Das Bundle ist mandantenneutral. Die mandantenspezifischen Werte liegen in `/config.json` neben dem Bundle:

```json
{ "authority": "https://id.example.com/realms/acme", "clientId": "fedifinance-app", "apiBaseUrl": "" }
```

- `authority`: Keycloak-Realm des Mandanten (OIDC-Issuer).
- `clientId`: öffentlicher Client (PKCE, kein Secret im Browser); im Realm-Template ist das `fedifinance-app`.
- `apiBaseUrl`: leer = gleicher Ursprung wie die App (Reverse-Proxy bzw. Vite-Proxy); sonst die URL der API.

Die Datei im Repository (`frontend/public/config.json`) enthält die Werte der Dev-Umgebung. Im Image wird sie durch eine
gemountete Datei (z. B. aus einer ConfigMap) ersetzt. Fehlt sie im Entwicklungsmodus ganz, gelten dieselben Dev-Werte.

## Anmeldung

1. Anonyme Besucher werden zu Keycloak weitergeleitet (Authorization Code + PKCE, `S256`); der Zielpfad reist im
   OIDC-`state` mit und wird nur übernommen, wenn er ein Pfad derselben Herkunft ist (Schutz vor Open Redirect).
2. `/auth/callback` löst den Code ein und springt zum Zielpfad. Schlägt das fehl, erscheint eine Fehlerseite mit Button –
   keine automatische Weiterleitung, damit keine Schleife zwischen App und Keycloak entsteht.
3. **Tokens liegen nur im Arbeitsspeicher**, nie in `localStorage`/`sessionStorage` (in `sessionStorage` steht nur der
   kurzlebige Login-Zustand während der Weiterleitung). Ein Neuladen der Seite meldet deshalb still über die
   SSO-Sitzung von Keycloak neu an. Das Access-Token wird mit dem Refresh-Token erneuert (kein iframe).
4. Rollen und Rechte kommen **autoritativ von `GET /api/v1/me`**, nicht aus dem Token. `can('documents.read')` steuert,
   was die Oberfläche zeigt; durchgesetzt wird es immer vom Backend.
5. Antwortet die API mit `401` und ist die Sitzung nicht erneuerbar, startet die App die Anmeldung neu.
6. Abmelden beendet auch die Keycloak-Sitzung und landet auf `/signed-out`.

## Navigation und Rechte

| Ziel | Sichtbar mit Recht |
| --- | --- |
| Start | immer |
| Belege | `documents.read` |
| Partner | `masterdata.read` |
| Buchhaltung | `bookings.read` oder `reports.read` |
| Mehr | immer; Einträge Benutzer & Rollen (`users.manage`), Unternehmen (`settings.manage`), Export (`exports.create`) |

Eine Seite ohne Recht zeigt „Kein Zugriff". Neue Ziele: in `src/nav.ts` eintragen, Route in `src/App.tsx`, Texte in
beiden Sprachen in `src/i18n/messages.ts`.

## Entwicklung

```sh
make dev                  # Keycloak, Postgres, S3, … (deploy/dev)
make run                  # API auf localhost:8080
cd frontend && npm run dev   # http://localhost:5173, /api wird an localhost:8080 weitergeleitet
```

Anmeldung mit den Benutzern aus `deploy/dev/keycloak/dev-users.json`. Komponentenkatalog: `/dev/catalog` (nur im
Dev-Server). Tests: `npm test` (Vitest, `jsdom` pro Datei über `// @vitest-environment jsdom`), Lint: `npm run lint`
(oxlint + Prettier).

## Container-Image (E03-09)

`frontend/Dockerfile` baut das Bundle (Node) und liefert es mit `nginxinc/nginx-unprivileged` aus (Nutzer `nginx`, Port
8080, SPA-Fallback auf `index.html`, `/healthz`, gehashte Assets ein Jahr gecacht, `index.html` und `config.json` nie).
`security-headers.conf` setzt CSP (`default-src 'self'`; `connect-src` erlaubt HTTPS, weil der Keycloak-Issuer
Konfiguration ist – im Betrieb auf dessen Ursprung einschränken), `frame-ancestors 'none'`, `nosniff`,
`Referrer-Policy`. In der CI baut der Job `frontend-image` das Image und legt eine SBOM ab. Die Einbindung in das
Helm-Chart folgt mit E12.

## Offen

- Mandantenname/-logo und Benachrichtigungs-Badge in der oberen Leiste: es gibt noch keine Datenquelle (kommen mit E04
  bzw. den Benachrichtigungen).
- E2E-Tests und Screenshot-Matrix (E03-08) sowie der Abgleich mit PDFCraft bzw. der Umstieg auf das Paket
  `@maltinapro/pdfcraft-design` (E03-10).
