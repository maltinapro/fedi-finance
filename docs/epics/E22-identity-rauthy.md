# E22 – Identity-Provider je Mandant: Umstieg von Keycloak auf Rauthy

**Phase:** 1 (vor E12/E13/E17) · **Abhängig von:** E02, E03 · **Status:** offen · GitHub: #159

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

**Auswahl (vorbehaltlich E22-01): [Rauthy](https://github.com/sebadob/rauthy)** (Rust, Apache-2.0, 0.38.x).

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
- [ ] **E22-01 Spike: Rauthy prüfen** (#160) – Prüfliste: Discovery, Claims (`aud`, `roles`, `typ`, Algorithmus), Client
  Credentials, Admin-API mit API-Key, `user_expires`, Upstream-OIDC als Code, MFA/Richtlinien, Branding, RAM/Multi-Arch,
  Logout/Events; Vergleich mit Keycloak. AK: Go/No-Go mit Belegen, Folge-Issues angepasst.
- [ ] **E22-02 Entscheidung dokumentieren** (#161) – decisions.md Nr. 6 neu, architecture.md, identity.md §1, Hinweis in E02.
  AK: keine widersprüchlichen Aussagen.
- [ ] **E22-03 Token-Prüfung IdP-neutral** (#162) – JWKS über Discovery, EdDSA (Ed25519), Rollen aus `roles` (Übergang
  `realm_access.roles`), Dienst-Tokens ohne `sub`. AK: Tests mit Rauthy-Tokens, Keycloak-Tokens weiter gültig.
- [ ] **E22-04 Dev-Stack und CI auf Rauthy** (#163) – `deploy/rauthy/` (config, Bootstrap-JSON, Render-Skript), Compose mit
  Rauthy und Mailpit, Dev-Benutzer, Makefile, `config.json`, E2E-Login, Test Rollen ↔ Bootstrap. AK: `make dev`, Login,
  `frontend-e2e` grün.
- [ ] **E22-05 Benutzerverwaltung über die Rauthy-Admin-API** (#164) – API-Key-Auth, Abbildung aller Operationen,
  `access_expires_at` → `user_expires`. AK: alle Abläufe gegen Dev-Rauthy, Einladung in Mailpit, Minimalrechte.
- [ ] **E22-06 Service-zu-Service-Auth** (#165) – Token-Endpunkt aus Discovery, Audience per `resource`, Rolle `ai-service`.
  AK: KI-Token mit `ai-service`, Gateway-Token von der API abgelehnt.
- [ ] **E22-07 Frontend** (#166) – Logout, Benutzeranzeige, Link zur Kontoseite, CSP, E2E. AK: Login/Renew/Reload/Logout grün.
- [ ] **E22-08 Login-Branding, Sprache, E-Mails** (#167) – M3-Farben, Logo, Deutsch, Mail-Vorlagen als Code. AK: Screenshots.
- [ ] **E22-09 SSO mit externen OIDC-Anbietern** (#168) – IdP als Code, zweite Rauthy-Instanz als Test-IdP, `make
  dev-check-idp` als Playwright-Test, MFA externer Benutzer, SAML-Grenze. AK: Gruppe → Rolle getestet.
- [ ] **E22-10 Sicherheitsrichtlinien** (#169) – MFA, Passwörter, Brute-Force, Sitzungen, `ENC_KEYS`, Argon2, Login-Events.
  AK: Abbildungstabelle, Stichproben.
- [ ] **E22-11 Betriebsplanung** (#170) – E12/E13/E17, operations.md, storage.md auf Rauthy je Namespace, RAM-Budget.
  AK: Keycloak nur noch als Historie.
- [ ] **E22-12 Integrationstest und Update-Strategie** (#171) – Testcontainers-Test gegen echten Rauthy, Renovate-Gruppe
  ohne Automerge, Digest-Pinning. AK: Test in CI grün.
- [ ] **E22-13 Keycloak entfernen, Doku abschließen** (#172) – `deploy/keycloak`, Fallbacks, Makefile, alle Docs.
  AK: `git grep -i keycloak` nur Historie, `make check` grün.

## Offene Fragen
- SAML-Bedarf bei Kunden → Rückfall Zitadel oder SAML→OIDC-Brücke (neu entscheiden, wenn konkret).
- Login-Ereignisse von Rauthy ins FediFinance-Audit-Log übernehmen? (E22-10, später E17)
- Mandantenlogo auf der Anmeldeseite (E22-08, nach E04-13).
