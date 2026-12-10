# E02 – Identity, Login, SSO, Rollen & Rechte

**Phase:** 0 · **Abhängig von:** E01 · **Status:** fertig (Test gegen einen echten Drittanbieter steht aus, siehe E02-06)

> **Hinweis (09.12.2026):** Die Keycloak-spezifischen Teile dieses Epics werden durch [E22](E22-identity-rauthy.md)
> ersetzt (Rauthy je Mandanten-Namespace statt zentralem Keycloak). Die Token-Prüfung im Backend ist seit E22-03
> IdP-neutral; Rollenmodell, Benutzerverwaltung und Matrix bleiben fachlich gültig. Dieser Text bleibt als Historie; die Keycloak-Dateien (`deploy/keycloak/`) sind mit E22-13 entfernt.

## Ziel
Sichere Anmeldung über Keycloak (OIDC) mit SSO-Anbindung verschiedener Anbieter sowie ein Rollen-/Rechtemodell für Buchhaltungsprozesse.

## Kontext / Links
[architecture.md](../architecture.md), [compliance.md](../compliance.md), Umsetzung und Matrix: [identity.md](../identity.md)

## Definition of Done
- Login per Keycloak (Authorization Code + PKCE), Backend validiert JWTs, Rollen werden durchgesetzt.
- Mindestens ein externer IdP (z. B. Google/Microsoft/GitHub oder generisches OIDC/SAML) konfigurierbar.

## Issues
- [x] **E02-01 Keycloak-Topologie entscheiden** – Realm je Mandant vs. eigener Keycloak je Mandant. AK: ADR in decisions.md.
- [x] **E02-02 Keycloak-Konfiguration als Code** – Realm-Import/`keycloak-config-cli`/Terraform, Clients (Frontend, Backend), Rollen. AK: Realm reproduzierbar erstellbar.
- [x] **E02-03 Backend-Authentifizierung** – JWT-Validierung (JWKS), Claims → Benutzerkontext, Mandantenbindung. AK: Tests mit ungültigen/abgelaufenen Tokens.
- [x] **E02-04 Rollenmodell** – Rollen: Inhaber/Admin, Buchhalter, Sachbearbeiter, Leser, Steuerberater (extern), Betriebsprüfer (read-only, zeitlich begrenzt), KI-Dienstkonto. AK: Matrix in docs.
- [x] **E02-05 Autorisierung (RBAC + Ressourcen)** – Policy-Schicht im Backend (Permission-Checks je Use-Case), Tests je Rolle. AK: Matrix automatisiert getestet.
- [x] **E02-06 SSO-/IdP-Anbindung** – Identity Brokering, Mapping von Gruppen/Rollen, Anleitung. AK: Mindestens ein externer IdP getestet. *Stand: Anleitung, Beispiel-IdP (`deploy/keycloak/idp/`) und Import; getestet per `make dev-check-idp` gegen einen zweiten Keycloak-Realm (`partner-idp`) als externen OIDC-Anbieter inkl. Gruppen→Rolle-Mapper. Ein zweiter Keycloak ist kein Drittanbieter: der erste echte Anbieter (Google, Entra ID, …) braucht noch einen eigenen Test.*
- [x] **E02-07 MFA & Passwort-Richtlinien** – TOTP/WebAuthn, Brute-Force-Schutz, Session-Timeouts. AK: Konfiguration dokumentiert.
- [x] **E02-08 Benutzerverwaltung** – Benutzer einladen, Rollen zuweisen, deaktivieren (UI + API über Keycloak Admin API). AK: Audit-Log-Einträge. *Stand: API `/api/v1/users` mit Audit-Log umgesetzt und gegen Keycloak 26.8.2 getestet; die Oberfläche folgt mit E03.*
- [x] **E02-09 Service-zu-Service-Auth** – Backend ↔ AI-Gateway (mTLS oder signierte Tokens); Backend → PDFCraft per Bearer-Token je Mandant aus Secret ([pdfcraft.md](../pdfcraft.md#4-betrieb)). AK: Konzept + Implementierung. *Stand: eingehend (Client-Credentials-Token der KI, Rolle `ai-service`) und ausgehend (`TokenProvider` für das AI-Gateway mit Audience `fedifinance-ai-gateway`, PDFCraft-Dienst-Token aus Secret, Konfiguration und Tests) umgesetzt; die eigentlichen Aufrufe entstehen mit E07 und E14.*

## Offene Fragen
Nr. 6 (Keycloak-Topologie) ist in decisions.md geklärt: ein Keycloak, ein Realm je Mandant.
