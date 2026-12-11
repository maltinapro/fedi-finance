# E22 – Identity-Provider je Mandant: Umstieg von Keycloak auf Rauthy

**Phase:** 1 (vor E12/E13/E17) · **Abhängig von:** E02, E03 · **Status:** fertig · GitHub: #159

## Ziel
Jeder Mandant bekommt seinen eigenen, schlanken Identity-Provider im eigenen Kubernetes-Namespace, statt eines zentralen
Keycloak mit Realm je Mandant (decisions.md Nr. 6). Gründe:
- **Isolation:** Ausfall, Update oder Kompromittierung trifft nur einen Mandanten.
- **Vollständigkeit je Namespace:** Backup, Restore, Export und Offboarding umfassen auch die Benutzer.
- **Ressourcen:** Rauthy ca. 35–65 MB RAM statt ca. 0,5–1 GB für eine JVM.

Fachlich bleibt alles gleich: Rollen-/Rechtematrix, Benutzerverwaltung, SSO über externe Anbieter, MFA, befristete
Prüferzugänge, Dienstkonten, Audit-Log. Eine Datenmigration entfällt, weil es noch keinen produktiven Mandanten gibt.

## Kontext / Links
[identity.md](../identity.md), [architecture.md](../architecture.md), [decisions.md](../decisions.md) Nr. 6, E02, E12, E13, E17.
Ausführliche Beschreibung, Vergleich (Rauthy, FerrisKey, Kanidm + Kaniop, Zitadel u. a.) und Schritt-für-Schritt-Anleitungen
je Task stehen im Epic-Issue #159 und seinen Sub-Issues.

**Auswahl (Spike E22-01 bestanden, Go): [Rauthy](https://github.com/sebadob/rauthy)** (Rust, Apache-2.0, 0.38.x).

Warum Rauthy:
- Postgres-Backend in der Mandanten-DB
- Code + PKCE, Client Credentials
- Admin-API mit API-Keys
- Einladungs-Mails
- Upstream-OIDC mit Claim→Rolle-Regeln
- TOTP/Passkeys
- natives Benutzer-Ablaufdatum (`user_expires`)
- deutsche Oberfläche
- unabhängiges Sicherheitsaudit

Grenzen:
- pre-1.0
- kein SAML-Upstream
- kein offizieller Helm-Chart

Warum nicht die anderen:
- **FerrisKey:** zu jung (keine Schlüsselrotation, kein Einladungs-Endpunkt).
- **Kanidm:** nur SQLite, keine externen IdPs.
- **Zitadel:** Rückfalloption bei SAML-Bedarf.

## Definition of Done
- Login, Token-Prüfung, Rollen/Rechte, `/api/v1/users`, Dienstkonten, SSO (OIDC, Gruppen→Rolle) und MFA funktionieren mit
  Rauthy, lokal (`make dev`) und in CI.
- Ein Rauthy je Mandant ist in Architektur, Entscheidungen und Betriebsplanung (E12/E13/E17) festgeschrieben, inklusive
  gemessenem RAM-Bedarf.
- Anmeldeseite und E-Mails sind im FediFinance-Design und standardmäßig deutsch.
- `git grep -i keycloak` findet nur noch historische Einträge.

## Issues
- [x] **E22-01 Spike: Rauthy prüfen** (#160) – Prüfliste: Discovery, Claims (`aud`, `roles`, `typ`, Algorithmus), Client
  Credentials, Admin-API mit API-Key, `user_expires`, Upstream-OIDC als Code, MFA/Richtlinien, Branding, RAM/Multi-Arch,
  Logout/Events; Vergleich mit Keycloak. AK: Go/No-Go mit Belegen, Folge-Issues angepasst.
  *Umsetzung:* **Go**, Ergebnisse im Abschnitt [Spike-Ergebnisse](#spike-ergebnisse-e22-01).
- [x] **E22-02 Entscheidung dokumentieren** (#161) – decisions.md Nr. 6 neu, architecture.md, identity.md §1, Hinweis in E02.
  AK: keine widersprüchlichen Aussagen.
  *Umsetzung:* decisions.md Nr. 6 und Tabellenzeilen, architecture.md (Identity je Namespace), identity.md §1 mit
  Übergangshinweis, Hinweis in E02, AGENTS.md, roadmap.md. Keycloak bleibt bis E22-13 das, was `make dev` startet.
- [x] **E22-03 Token-Prüfung IdP-neutral** (#162) – JWKS über Discovery, EdDSA (Ed25519), Rollen aus `roles` (Übergang
  `realm_access.roles`), Dienst-Tokens ohne `sub`. AK: Tests mit Rauthy-Tokens, Keycloak-Tokens weiter gültig.
  *Umsetzung:* `auth/jwks.rs`: EdDSA/Ed25519 (JWK `kty` OKP) und `DiscoveryKeySource` (JWKS über
  `<service_url>/.well-known/openid-configuration`; `jwks_uri` wird vom öffentlichen Issuer auf die Service-URL
  umgeschrieben). `auth/jwt.rs`: Issuer ohne Beachtung eines abschließenden `/` verglichen (Rauthy veröffentlicht den
  Issuer mit `/`), Rollen = Vereinigung aus `roles` und `realm_access.roles`, Subjekt-Fallback `azp` für Dienst-Tokens.
  Konfiguration: `FEDIFINANCE_AUTH_JWKS_URL` ist optional (Standard: Discovery), `FEDIFINANCE_AUTH_SERVICE_URL`
  muss nur noch bei einem Keycloak-Issuer auf `/realms/<name>` enden; `FEDIFINANCE_AUTH_ADMIN_CLIENT_*` bleibt bis E22-05
  an Keycloak gebunden. Tests in `tests/auth.rs` (EdDSA, `roles`, Merge, `azp`, Discovery); zusätzlich wurde ein echtes
  Rauthy-0.38.2-Token (Passwort-Grant, `owner`) gegen `Verifier::new` mit Discovery geprüft.
- [x] **E22-04 Dev-Stack und CI auf Rauthy** (#163) – `deploy/rauthy/` (config, Bootstrap-JSON, Render-Skript), Compose mit
  Rauthy und Mailpit, Dev-Benutzer, Makefile, `config.json`, E2E-Login, Test Rollen ↔ Bootstrap. AK: `make dev`, Login,
  `frontend-e2e` grün.
  *Umsetzung:* siehe `docs/identity.md` §2 und §9. Compose startet Postgres, `rauthy-db-init` (legt Rolle und Datenbank
  an), Rauthy 0.38.2 und Mailpit; Keycloak ist aus dem Dev-Stack entfernt (`deploy/keycloak/` und `check-idp.sh` bleiben
  bis E22-09/E22-13). `make dev` = `dev-idp` (Bootstrap rendern), `compose up --wait`, `wait-for-rauthy.sh`, `provision.sh`
  (Audience `fedifinance-api` per Admin-API), PDFCraft-Token. Die E2E-Tests melden sich über die Rauthy-Anmeldeseite an
  (E-Mail → Passwort, zwei Schritte); alle 21 Tests laufen grün, auch die rollenabhängige Navigation (`roles`-Claim, Audience
  über `default_aud`). `tests/idp_bootstrap.rs` ersetzt für Rauthy den Keycloak-Test `tests/realm.rs` (der bleibt bis E22-13).
  `make dev-check-idp` ist bis E22-09 deaktiviert, `/api/v1/users` lieferte bis E22-05 503.
- [x] **E22-05 Benutzerverwaltung über die Rauthy-Admin-API** (#164) – API-Key-Auth, Abbildung aller Operationen,
  `access_expires_at` → `user_expires`. AK: alle Abläufe gegen Dev-Rauthy, Einladung in Mailpit, Minimalrechte.
  *Umsetzung:* `auth/admin.rs` (`RauthyAdmin`) ersetzt den Keycloak-Admin-Client; API-Key `fedifinance-backend` aus
  `FEDIFINANCE_AUTH_ADMIN_API_KEY[_FILE]`, `PATCH` mit `put`/`del` für `enabled` und `roles` (nur die FediFinance-Rollen werden
  ersetzt, Rauthys eigene und `ai-service` bleiben). Rauthys Liste hat weder Rollen noch Status und keine Suche: Backend liest
  alle Benutzer (inkl. `206` + `x-continuation-token`), filtert/sortiert selbst und lädt die Seite im Detail. **API-Änderung:** kein
  `username` mehr (Rauthy kennt keine Benutzernamen), `POST` liefert den Benutzer direkt (`send_invitation`, `invitation_sent`,
  `CreatedUser` entfallen; Rauthy sendet die Einladung immer), `access_expires_at` nicht vor 2024-07-01 (422). Tests gegen ein
  Fake-Rauthy (`tests/users.rs`); `make run` setzt den Key für den Dev-Stack.
- [x] **E22-06 Service-zu-Service-Auth** (#165) – Token-Endpunkt aus Discovery, Audience per `resource`, Rolle `ai-service`.
  AK: KI-Token mit `ai-service`, Gateway-Token von der API abgelehnt.
  *Umsetzung:* `TokenEndpoint` (Discovery beim ersten Gebrauch), `TokenProvider` sendet `resource` (Gateway:
  `fedifinance-ai-gateway`); `provision.sh` trägt `allowed_resources`/`default_aud` für `fedifinance-app`/`fedifinance-ai` →
  `fedifinance-api` und `fedifinance-backend-ai` → `fedifinance-ai-gateway` ein. Da Rauthys Client-Credentials-Tokens weder `sub`
  noch `roles` haben, vergibt der Verifier Tokens ohne `sub` die Rollen ihres Clients (`azp`) aus `FEDIFINANCE_AUTH_CLIENT_ROLES`
  (Standard `fedifinance-ai=ai-service`). Gegen Dev-Rauthy geprüft: KI-Token → `/api/v1/me` mit `ai-service`, Gateway-Token → 401.
- [x] **E22-07 Frontend** (#166) – Logout, Benutzeranzeige, Link zur Kontoseite, CSP, E2E. AK: Login/Renew/Reload/Logout grün.
  *Umsetzung:* `config.json` zeigt auf `…/auth/v1`; Login, Reload (stille Anmeldung über das SSO-Cookie), Deep Link,
  rollenabhängige Navigation und Abmelden (`/signed-out`) laufen in den E2E-Tests gegen echtes Rauthy. Die Audience kommt
  aus `default_aud` des Clients (kein `resource`-Parameter im Frontend nötig). Die Oberfläche zeigt `name`, sonst
  `username`, sonst `email` (Rauthy-Tokens ohne `preferred_username`); Keycloak-Wortlaut in Kommentaren ersetzt. Die
  CSP erlaubt wie bisher HTTPS für den Issuer (`connect-src`); ein Kontolink ist noch nicht eingebaut (Rauthy-Kontoseite
  `…/auth/v1/account`) und wandert mit dem Login-Branding nach E22-08.
- [x] **E22-08 Login-Branding, Sprache, E-Mails** (#167) – M3-Farben, Logo, Deutsch, Mail-Vorlagen als Code. AK: Screenshots.
  *Umsetzung:* siehe `docs/identity.md` §2a und `docs/design.md` §3.1. Rauthys Theme-API kennt nur Farben, Radius, Logo
  und Favicon: `deploy/rauthy/apply-branding.sh` setzt sie (API-Key `fedifinance-provision`) für `fedifinance-app` und
  `rauthy` (Kontoseite, Mail-Farben) aus `branding/theme.json` und dem Maskottchen-Ausschnitt von `assets/logo.svg`; `make
  dev` ruft es auf. Eigenes CSS erlaubt Rauthy nicht, deshalb hängt ein nginx-**Branding-Proxy** (Sidecar im selben
  Netzwerk-Namespace, `branding/nginx.conf.template`) `login.css` in Rauthys Seiten ein: **FediFinance-Logo als schräger,
  unscharfer Sticker im Hintergrund (Wasserzeichen)**, tonaler Hintergrund, Karte mit 28 px Radius, Pill-Buttons,
  48-px-Bedienelemente. Rauthy läuft dafür im `proxy_mode` (Trusted Proxy `127.0.0.1/32`, im Dev-Stack aus, weil Rauthy
  damit einen `https`-Issuer veröffentlicht). Sprache: Auswahl `de`/`en`, die App setzt das Cookie `locale` auf ihre
  Sprache. E-Mail-Texte (Einladung, Passwort zurücksetzen; de/en, Du-Ton) als `[[templates]]` in `config.toml`, Firmenname
  über `EMAIL_SUB_PREFIX` (Provisioning). In der App führt **Mein Konto** zur Rauthy-Kontoseite (aus E22-07).
  Tests: `frontend/e2e/branding.e2e.ts`, Screenshots `frontend/e2e/login.shot.ts` (de/en × hell/dunkel × 390/1440).
  Offen (identity.md §10): Mandantenlogo auf der Anmeldeseite.
- [x] **E22-09 SSO mit externen OIDC-Anbietern** (#168) – IdP als Code, zweite Rauthy-Instanz als Test-IdP, `make
  dev-check-idp` als Playwright-Test, MFA externer Benutzer, SAML-Grenze. AK: Gruppe → Rolle getestet.
  *Umsetzung:* siehe `docs/identity.md` §5. Entgegen der Spike-Annahme dürfen API-Keys in 0.38.2 Upstream-Provider
  verwalten (`AccessGroup::AuthProviders`): `fedifinance-provision` bekommt AuthProviders lesen/anlegen/ändern, und
  `deploy/rauthy/apply-idp.sh <base-url> <provider.json>` legt einen Anbieter idempotent an (Endpunkte per Discovery,
  Secret nur aus `IDP_CLIENT_SECRET`, Vorlage `deploy/rauthy/idp/generic-oidc.example.json`, `auto_link` aus). Dev-Stack:
  `rauthy-partner` (http://partner.localhost:8082, Gruppen `finance`/`marketing`) als `company-sso`, Regel `finance` →
  `accountant`. `make dev-check-idp` = Playwright `frontend/e2e/sso.e2e.ts` (auch in CI): `partner.finance` → `accountant`,
  `partner.other` → keine Rolle, `/api/v1/me` 200; `deploy/dev/check-idp.sh` gelöscht. MFA externer Benutzer über
  `mfa_claim_path`/`mfa_claim_value` je Mandant, sonst lokale Pflicht. Grenzen dokumentiert (kein SAML, Abmelden nur
  lokal, Regeln entziehen gemappte Rollen bei jeder Anmeldung). Offen: Test gegen einen echten Drittanbieter (kein
  Testkonto), Eigenheiten von Entra ID sind in §5 beschrieben.
- [x] **E22-10 Sicherheitsrichtlinien** (#169) – MFA, Passwörter, Brute-Force, Sitzungen, `ENC_KEYS`, Argon2, Login-Events.
  AK: Abbildungstabelle, Stichproben.
  *Umsetzung:* Abbildungstabelle, Schlüssel, Argon2, Events und Stichproben in `docs/identity.md` §6. Als Code:
  `config.toml` (Sitzung 30 min Leerlauf/10 h, Refresh 30 min rotierend, `admin_force_mfa`, kein E-Mail-OTP, Argon2id
  64 MiB/t=4/p=2 mit 2 Threads, ausgeblendete Profilfelder, Events 60 Tage, keine Versionsabfrage nach außen),
  `clients.json` (`force_mfa: true`, Dev `FORCE_MFA=false`), `provision.sh` (Passwort-Richtlinie min. 12, Historie 5;
  Provisioning-Key bekommt dafür `Secrets:update`). Abweichungen: Passkeys statt TOTP (Rauthy kennt kein TOTP), Sperre je IP
  statt je Konto, „nicht der Benutzername“ entfällt; die 10-h-Grenze für Refresh-Ketten setzt die App über `auth_time` durch.
  Stichproben (Richtlinie, Fehlversuche → 429 nach 7, Leerlauf, JWK-Rotation) bestanden. Offen (§10): Login-Ereignisse ins
  Audit-Log (E17), MFA-Pflicht für Prüfer mit der Steuerberatung klären.
- [x] **E22-11 Betriebsplanung** (#170) – E12/E13/E17, operations.md, storage.md auf Rauthy je Namespace, RAM-Budget.
  AK: Keycloak nur noch als Historie.
  *Umsetzung:* E12: DoD „Rauthy-Instanz des Mandanten“, Keycloak aus E12-01 gestrichen, Provisioning-Schritte in E12-07,
  Secret-Rotation in E12-09, Multi-Arch-Prüfliste in E12-16 und **neues Issue E12-17 „Rauthy im Mandanten-Chart“**
  (StatefulSet 1 Replik, Branding-Sidecar, Ingress `/auth`, CNPG-Datenbank, Secrets per `lookup`, Probes, Limit 256 MiB,
  securityContext, PDB, NetworkPolicy, Post-Install-Hook). E13: Rauthy-DB im Barman-Backup (E13-03, Restore-Konsistenz),
  Benutzerliste ohne Hashes im Export (E13-04), Löschung beim Offboarding (E13-09). E17: Rauthy-Metriken (Port 9090,
  `metrics_enable` jetzt in `config.toml`), Events im Logging, neues Issue E17-11 (Alerts, Update-Strategie pre-1.0).
  `operations.md` mit Tabelle „Ressourcen je Mandant“ (Rauthy ca. 43 MiB Ruhe, Limit 256 MiB; Sidecar ca. 4 MiB),
  `storage.md` und `architecture.md` ohne Keycloak außer als Historie.
- [x] **E22-12 Integrationstest und Update-Strategie** (#171) – Testcontainers-Test gegen echten Rauthy, Renovate-Gruppe
  ohne Automerge, Digest-Pinning. AK: Test in CI grün.
  *Umsetzung:* `backend/crates/api/tests/rauthy.rs` startet je Test Mailpit, Postgres (Modul aus `testcontainers-modules`) und
  das Rauthy-Image (`GenericImage`) mit dem echten Bootstrap (`render-bootstrap.sh`, Dev-Benutzer) und `provision.sh`.
  Fälle: Service-Token (Client Credentials) → `Verifier` (Discovery, EdDSA, `aud`, `azp` als Subjekt, Rolle `ai-service`,
  falscher Issuer/falsche Audience); Benutzer-Token per Password-Grant an einem nur im Test angelegten Client
  `fedifinance-test` (Rollen im Root-Claim, Rollenwechsel mit `set_roles`); `RauthyAdmin` (Anlegen mit `user_expires`,
  Duplikat = Konflikt, Suche, Rollen ersetzen, Einladungsmail in Mailpit, Deaktivieren/Aktivieren). Die Image-Referenzen
  stehen als Konstanten im Test; `images_match_the_dev_stack` gleicht sie mit `deploy/dev/compose.yaml` ab und verlangt
  den Digest. Laufzeit ca. 10 s für alle Fälle (parallel), Argon2 per Umgebungsvariable klein. Der Test läuft im
  bestehenden Rust-Job (`cargo test --workspace`; Docker, `jq`, `bash` und `curl` sind auf `ubuntu-latest` vorhanden).
  Gefunden und behoben: Rauthy lehnt leere Namen ab (1–32 Zeichen), `RauthyAdmin::create_user` sendet für fehlende Namen
  jetzt den Platzhalter `-` (wird beim Lesen wieder ausgeblendet). Rauthy startet nicht ohne erreichbares SMTP-Relay,
  daher Mailpit im Test. Die Container sprechen über die Standard-Bridge per IP (mehrere benutzerdefinierte Netze je Test
  sind nicht auf jedem Docker-Host erreichbar). Renovate: eine Gruppe `rauthy` (Compose, Testkonstante, später Helm-Values;
  Custom-Manager für die `*_IMAGE`-Konstanten), kein Automerge, `pinDigests`, Label `identity`, Hinweis auf die Release Notes
  im PR-Text; Mailpit als eigene Gruppe. Kontrolle: eine absichtlich falsche Audience lässt den Test scheitern.
- [x] **E22-13 Keycloak entfernen, Doku abschließen** (#172) – `deploy/keycloak`, Fallbacks, Makefile, alle Docs.
  AK: `git grep -i keycloak` nur Historie, `make check` grün.
  *Umsetzung:* gelöscht sind `deploy/keycloak/` (Realm-Vorlage, `render-realm.sh`, IdP-Beispiel, Login-Theme),
  `deploy/dev/keycloak/` und `backend/crates/api/tests/realm.rs`; `deploy/dev/check-idp.sh`, Keycloak-Volumes und
  -Variablen in Compose, `.env.example` und Makefile waren schon mit E22-04/E22-09 entfallen. Code: der Rollen-Fallback
  `realm_access.roles` im Verifier ist weg (Rollen nur aus `roles`), Keycloak-Pfade (`/realms/…`) und -Begriffe in
  `config.rs`, Kommentaren, Fehlermeldungen, Frontend und Tests sind ersetzt (Tests nutzen `roles` und `…/auth/v1`; der
  RS256-Testvektor wurde mit einem neuen, verworfenen Schlüssel neu signiert). OpenAPI enthielt keine Keycloak-Texte
  (`make openapi` ohne Änderung). Doku: `identity.md` beschreibt nur noch Rauthy (Abschnitt „Realm als Code“ und
  Keycloak-Login-Theme entfernt, Anmeldeseite jetzt §2a), dazu README, AGENTS.md, backend, frontend, architecture,
  operations, peppol, market, ai, decisions (Log „E22 abgeschlossen“) und roadmap. Verbleibende Treffer von
  `git grep -n -i keycloak`: nur Entscheidung Nr. 6 und Änderungsprotokoll (`decisions.md`), E00-04, E02, E22 und das
  Epic-Statuskürzel in AGENTS.md/`roadmap.md`; die Liste steht im PR. Gesamttest (Dev-Stack, Login, Benutzer, SSO, E2E): siehe PR.

## Spike-Ergebnisse (E22-01)
Geprüft am 09.12.2026 mit `ghcr.io/sebadob/rauthy:0.38.2` und Postgres 17 (Docker), Bootstrap-JSON mit Rollen, Clients,
Benutzern und API-Key. **Go für Rauthy.**

| Prüfpunkt | Ergebnis |
| --- | --- |
| Betrieb | Image ca. 90 MB, multi-arch (amd64, arm64), Ruhe-RAM **ca. 42–43 MiB** mit Postgres-Backend (startet trotzdem einen eingebetteten In-Memory-Cache von Hiqlite). Pflicht-Variablen auch mit Postgres: `HIQLITE=false`, `PG_*`, `HQL_NODE_ID`, `HQL_SECRET_RAFT`/`HQL_SECRET_API` (je ≥ 16 Zeichen), `PUB_URL`, `ENC_KEYS`/`ENC_KEY_ACTIVE`, `RP_ID`/`RP_ORIGIN`, `BOOTSTRAP_*` |
| Discovery | `https://<host>/auth/v1/.well-known/openid-configuration`, Token `…/oidc/token`, JWKS `…/oidc/certs`, Health `…/auth/v1/health`; der Issuer endet mit `/` |
| Schlüssel | JWKS mit RS256/RS384/RS512 und **Ed25519** (`kty` OKP, `alg` EdDSA); Access-Token-Algorithmus je Client (`access_token_alg`, hier `EdDSA`) |
| Access-Token (Benutzer) | `iss`, `aud` (Client-ID, bei mehreren Audiences Array), `sub` (24 Zeichen), `typ` `Bearer`, `azp`, `scope`, `email`, `roles` (Array im Root-Claim); Header-`typ` `at+jwt`. `preferred_username` und `name` fehlen im Passwort-Grant-Token → die Oberfläche fällt auf `email` zurück (E22-07) |
| Client Credentials | Token **ohne `sub` und ohne `roles`**, `aud` und `azp` = Client-ID → Subjekt über `azp` (E22-03); wie ein Dienstkonto die Rolle `ai-service` bekommt, klärt E22-06 |
| Audience | Rauthy setzt `aud` auf die Client-ID. Eine feste Audience `fedifinance-api` geht über RFC 8707 (`resource`): der Client braucht `allowed_resources` (und optional `default_aud`), sonst `invalid_target`. Das Bootstrap-JSON ignoriert diese Felder, die Admin-API (`PUT /auth/v1/clients/{id}`) nimmt sie an → Provisionierung per API-Key in E22-04, die SPA sendet `resource=fedifinance-api` |
| Bootstrap-JSON | Clients brauchen `auth_code_lifetime` und `redirect_uris` (auch leer); `challenges` nicht leer (sonst weglassen); Secret `{"Plain": …}` (Clients genau 64 Zeichen, sonst Panic beim Start; API-Keys ≥ 64) oder `null` (öffentlicher Client); Benutzer-IDs `^[a-zA-Z0-9]{24}$`; API-Key `{"name","secret":{"Plain":…},"access":[{"group","access_rights"}]}`. Benutzer nur bei leerer DB, Clients, Gruppen, Rollen und Scopes mit `BOOTSTRAP_RECONCILE=true` abgeglichen |
| Admin-API | Header `Authorization: API-Key <name>$<secret>`, `GET /auth/v1/users`, `/users/{id}`, `/clients/{id}` funktionieren; API-Keys dürfen laut Doku keine Upstream-Provider verwalten – in 0.38.2 doch (`AuthProviders`, geprüft in E22-09) |
| Befristete Benutzer | `user_expires` (Bootstrap und API); Rauthy erzwingt es nativ (Sitzungen und Refresh-Tokens ungültig, Scheduler `SCHED_USER_EXP`, Standard 1 h); das Token trägt keinen Ablauf-Claim, das Backend behält die Prüfung `access_expires_at` optional bei |
| Weitere | Deutsche Oberfläche, MFA/Passkeys, Upstream-OIDC mit Claim→Rolle, Branding: laut Dokumentation vorhanden, praktisch geprüft in E22-08/09/10 |

Folgen für die Sub-Issues: E22-04 provisioniert `allowed_resources` per Admin-API und setzt die Pflicht-Variablen;
E22-06 klärt Rolle und Audience der Dienstkonten; E22-07 behandelt fehlendes `preferred_username`; E22-09 klärt den Weg
für „IdP als Code“ (API-Key reicht nicht).

## Offene Fragen
- SAML-Bedarf bei Kunden → Rückfall Zitadel oder SAML→OIDC-Brücke (neu entscheiden, wenn konkret).
- Login-Ereignisse von Rauthy ins FediFinance-Audit-Log übernehmen? (Wege in identity.md §10, Entscheidung mit E17)
- Mandantenlogo auf der Anmeldeseite (nach E04-13): Produktlogo ersetzen oder ergänzen? Siehe identity.md §10.
