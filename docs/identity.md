# Identity, Login, SSO, Rollen & Rechte

Umsetzung von Epic [E02](epics/E02-identity-rollen.md). Anmeldung über **Keycloak** (OIDC, Authorization Code Flow mit PKCE),
das Backend prüft die Access-Tokens selbst (JWKS) und erzwingt ein Rollen-/Rechtemodell. Das Backend speichert keine
Passwörter und kennt keine Sitzungen: Identität und Rollen kommen ausschließlich aus dem Token.

## 1. Topologie (Entscheidung)

**Ein Keycloak im Cluster, ein Realm je Mandant** ([decisions.md](decisions.md), Nr. 6 geklärt).

- Der Mandant (Namespace, siehe [architecture.md](architecture.md)) ist über den **Issuer** an seinen Realm gebunden:
  `FEDIFINANCE_AUTH_ISSUER=https://<keycloak>/realms/<mandant>`. Ein Token eines anderen Realms hat einen anderen
  `iss` und wird abgelehnt; Benutzer, Rollen, Passwörter, IdP-Anbindungen und MFA sind je Realm getrennt.
- Warum nicht ein Keycloak je Mandant: Keycloak ist ressourcenhungrig (JVM, eigene DB), ein gemeinsamer Betrieb mit
  Backup (CloudNativePG/Velero, [operations.md](operations.md)) und Updates ist deutlich günstiger; die Isolation, die
  für Buchhaltungsdaten zählt, liegt in den Realms und in den Mandanten-Datenbanken, nicht im Identity-Dienst. Der
  Realm-Admin (Master-Realm) ist reiner Betreiberzugang und gehört nicht zum Mandanten.
- Rückfall: Wer vollständige Isolation verlangt, betreibt einen eigenen Keycloak; das Backend ändert sich dadurch nicht
  (nur der Issuer).

## 2. Realm als Code

`deploy/keycloak/realm.template.json` ist die Vorlage eines Realms (Platzhalter `@REALM@`, `@APP_URL@`, **keine**
Benutzer, **keine** Secrets). `deploy/keycloak/render-realm.sh <realm> <app-url>` setzt sie ein und schreibt einen
Keycloak-Import auf stdout:

```
deploy/keycloak/render-realm.sh f1 https://f1.example.com > f1.json   # Import: kc.sh start --import-realm bzw. Admin-API
```

Optional per Umgebungsvariablen: `USERS_FILE` (Benutzer, nur Entwicklung), `IDP_FILE` (externer IdP, siehe 5.),
`AI_CLIENT_SECRET` (fester Secret des KI-Clients, nur Entwicklung; sonst erzeugt Keycloak eines). Der Import ist
idempotent nur für neue Realms (Keycloak überspringt vorhandene); spätere Änderungen für bestehende Realms spielt das
Provisioning (E12-01) per Admin-API bzw. `keycloak-config-cli` mit derselben Vorlage ein. Ein Test
(`backend/crates/api/tests/realm.rs`) hält Realm-Rollen und Backend-Rollen deckungsgleich.

### Clients

| Client | Typ | Zweck |
| --- | --- | --- |
| `fedifinance-app` | öffentlich, Authorization Code + **PKCE (S256)** | Web-App im Browser; Implicit und Direct-Access-Grants sind aus; Redirect-URIs nur unter der App-URL; Audience-Mapper `fedifinance-api`; Claim `access_expires_at` |
| `fedifinance-api` | bearer-only | Resource Server (Audience der Tokens), meldet niemanden an |
| `fedifinance-ai` | vertraulich, Client Credentials | Dienstkonto des KI-Assistenten (Rolle `ai-service`), Audience-Mapper `fedifinance-api` |

Der Browser hält kein Client-Secret. Access-Tokens leben 5 Minuten, Refresh-Tokens werden rotiert
(`revokeRefreshToken`).

## 3. Token-Prüfung im Backend

`Authorization: Bearer <access-token>` an `/api/v1/*`. Das Backend (`backend/crates/api/src/auth/`) prüft in dieser
Reihenfolge: Größe, Aufbau (JWS compact), Algorithmus-Allowlist (**RS256, ES256**; `none`, HS*, `crit` abgelehnt),
`kid`, Signatur gegen die JWKS des Issuers, `iss` (exakt der konfigurierte Issuer), `aud` (enthält
`FEDIFINANCE_AUTH_AUDIENCE`, Standard `fedifinance-api`), `exp`/`nbf` (mit kleiner Toleranz), `typ` (nur `Bearer`, also
keine ID-/Refresh-Tokens), `access_expires_at` und `sub`. Die Signatur prüft `ring` (kein zusätzlicher Krypto-Stack).

- **JWKS-Cache:** Schlüssel werden beim ersten Zugriff geladen und für `FEDIFINANCE_AUTH_JWKS_CACHE_SECS` gehalten.
  Unbekannte `kid` (Schlüsselrotation) lösen höchstens einen Abruf je `FEDIFINANCE_AUTH_JWKS_MIN_REFRESH_SECS` aus, damit
  gefälschte `kid`s keinen Abrufsturm erzeugen. Schlägt ein Abruf fehl, gelten die bekannten Schlüssel weiter; Keycloak
  nie erreicht → 503 (nicht 401).
- **Fehler:** 401 (Problem Details, `WWW-Authenticate`) ohne Angabe, *warum* das Token ungültig ist; abgelaufen und
  befristeter Zugang melden „expired“. 403 nennt die fehlende Berechtigung. 503, wenn die Authentifizierung nicht
  verfügbar ist.
- **Claims → Benutzerkontext (`Identity`):** `sub`, `preferred_username`, `name`, `email`, Rollen aus
  `realm_access.roles`. Unbekannte Rollen (z. B. `offline_access`) werden ignoriert, Benutzer ohne bekannte Rolle sind
  gültig, haben aber keine Rechte.
- `GET /api/v1/me` liefert Identität, Rollen und Berechtigungen des Tokens (Grundlage für das Frontend).
- `serve` startet nur mit `FEDIFINANCE_AUTH_ISSUER` (Konfiguration siehe [backend.md](backend.md#konfiguration)).
- Als Actor im Audit-Log dient `Identity::actor()` (`user:<sub>`).

## 4. Rollen und Rechte

Berechtigungen heißen `<ressource>.<aktion>` und werden je Use-Case im Backend geprüft (`Identity::require`); Endpunkte
holen sich die Identität über den Extraktor `Authenticated`. Die Matrix steht in `fedifinance_domain::auth` und wird
dort tabellengetrieben getestet (`backend/crates/domain`), zusätzlich pro Rolle über HTTP (`tests/auth.rs`). Ändern
sich Rollen oder Rechte, ändert sich diese Tabelle im selben PR.

| Berechtigung | owner | accountant | clerk | reader | tax-advisor | auditor | ai-service |
| --- | :-: | :-: | :-: | :-: | :-: | :-: | :-: |
| `users.manage` (Benutzer/Rollen) | ✔ | | | | | | |
| `settings.manage` (Mandanteneinstellungen) | ✔ | | | | | | |
| `federation.manage` (Partner, Föderation) | ✔ | | | | | | |
| `masterdata.read` | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| `masterdata.write` | ✔ | ✔ | ✔ | | | | |
| `documents.read` | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| `documents.write` (Entwürfe) | ✔ | ✔ | ✔ | | | | |
| `documents.release` (Beleg ausstellen/senden) | ✔ | ✔ | | | | | |
| `bookings.read` | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| `bookings.write` (Buchen, Stornieren) | ✔ | ✔ | | | | | |
| `reports.read` | ✔ | ✔ | | ✔ | ✔ | ✔ | |
| `tax.submit` (z. B. UStVA, E21) | ✔ | ✔ | | | | | |
| `exports.create` (DATEV, Archiv) | ✔ | ✔ | | | ✔ | ✔ | |
| `audit.read` | ✔ | ✔ | | | | ✔ | |
| `ai.use` (Assistent nutzen) | ✔ | ✔ | ✔ | | | | |
| `ai.service` (technischer Zugriff der KI) | | | | | | | ✔ |

Rollen: **owner** Inhaber/Geschäftsführung; **accountant** Buchhaltung; **clerk** Sachbearbeitung (kann Belege
vorbereiten, aber weder ausstellen noch buchen); **reader** Lesezugriff; **tax-advisor** externer Steuerberater (lesen
und exportieren); **auditor** Betriebsprüfer (lesen, exportieren, Audit-Log; zeitlich befristet, siehe unten);
**ai-service** technisches Konto der KI (nur Lesezugriff auf Fachdaten, nie Schreibrechte).

Grundsätze: Rechte kommen nur aus Rollen (die Keycloak-Standardrolle `default-roles-*` gibt keine Fachrechte); keine Rolle
darf gebuchte Daten ändern (GoBD, Korrekturen nur per Stornobuchung); Steuerberater und Betriebsprüfer sehen die
Daten, ändern sie aber nicht. Mehrere Rollen addieren ihre Rechte. Ressourcenbezogene Einschränkungen (z. B. nur
bestimmte Konten oder Zeiträume für Prüfer) sind noch nicht modelliert und kommen bei Bedarf mit den Fach-Epics.

### Befristeter Zugang (Betriebsprüfer)

Ein Benutzerattribut `access_expires_at` (Unix-Sekunden, nur von Admins setzbar, im Realm als Benutzerprofil-Attribut
deklariert) wird als gleichnamiger Claim ins Access-Token übernommen. Das Backend weist Tokens ab diesem Zeitpunkt ab
(401, „expired“) – unabhängig von der Token-Lebensdauer. Zusätzlich sollte der Benutzer in Keycloak deaktiviert
werden; das Attribut ist die Absicherung, falls das vergessen wird.

## 5. SSO / externe Identity Provider

Externe IdPs hängen als **Identity Brokering** am Realm; Benutzer melden sich beim externen Anbieter an und erhalten
von Keycloak ein Token mit denselben Claims wie lokale Benutzer. Das Backend kennt externe IdPs nicht.

`deploy/keycloak/idp/generic-oidc.example.json` zeigt die Konfiguration eines generischen OIDC-Anbieters (Google,
Microsoft Entra ID, GitHub über OIDC-Brücke, anderer Keycloak, …) samt Mapper, der eine Gruppe des IdPs auf eine
FediFinance-Rolle abbildet:

```
cp deploy/keycloak/idp/generic-oidc.example.json /tmp/idp.json   # URLs, clientId, clientSecret anpassen
IDP_FILE=/tmp/idp.json deploy/keycloak/render-realm.sh f1 https://f1.example.com > f1.json
```

Hinweise: Das Client-Secret gehört nicht ins Repository (Secret des Mandanten-Namespace). Für SAML-Anbieter nimmt man
`providerId: saml`. Ohne Mapper bekommen externe Benutzer **keine** Rolle und damit keine Rechte; Rollen vergibt der
Inhaber (E02-08) oder ein Mapper (`oidc-role-idp-mapper` für Claims/Gruppen, `hardcoded-role` für eine feste
Standardrolle). `trustEmail` bleibt aus, solange der IdP die E-Mail-Adresse nicht verlässlich verifiziert. Praxis-Test
gegen einen echten Anbieter steht noch aus (E02-06): getestet ist die Konfiguration per Realm-Import, nicht der
Anmeldefluss eines konkreten Drittanbieters.

## 6. MFA, Passwörter, Sitzungen

Im Realm-Template gesetzt (jeweils im Betrieb anzupassen):

- **MFA:** TOTP ist Standard-Pflichtaktion für neue Benutzer (`CONFIGURE_TOTP`), WebAuthn-Registrierung ist aktiviert
  (Passkeys/Sicherheitsschlüssel als zweiter Faktor). Bei externen IdPs gilt deren MFA.
- **Passwörter:** mindestens 12 Zeichen, nicht der Benutzername, Historie von 5.
- **Brute-Force-Schutz:** temporäre Sperre nach 5 Fehlversuchen (wachsende Wartezeit bis 15 Minuten), keine
  dauerhafte Sperre (verhindert gezielte Aussperrung).
- **Sitzungen:** Leerlauf 30 Minuten, maximal 10 Stunden; Selbstregistrierung und Ändern des Benutzernamens sind aus;
  `sslRequired=external` (TLS außerhalb von localhost).
- E-Mail-Verifizierung und „Passwort vergessen“ brauchen ein konfiguriertes SMTP des Realms (Betreiber).

## 7. Service-zu-Service

- **KI → Backend:** der Client `fedifinance-ai` holt per Client Credentials ein Token mit der Rolle `ai-service`
  (Audience `fedifinance-api`); das Backend behandelt es wie jedes andere Token, die Rolle erlaubt nur Lesezugriff.
  Die Anbindung des AI-Gateways selbst folgt mit E14.
- **Backend → PDFCraft:** Bearer-Token je Mandant aus einem Secret ([pdfcraft.md](pdfcraft.md#4-betrieb)); kommt mit E07.
- Ein Token des Browsers wird nie an Dritte weitergereicht.

## 8. Lokale Entwicklung

`make dev` rendert den Realm `dev` (`deploy/dev/keycloak/dev-users.json`, App-URL `http://localhost:5173`) nach
`deploy/dev/.generated/` und startet Keycloak mit `--import-realm`; `make run` setzt
`FEDIFINANCE_AUTH_ISSUER=http://localhost:8081/realms/dev`. Änderungen am Realm-Template wirken nach `make dev-reset`
(vorhandene Realms werden nicht überschrieben).

Entwicklungsbenutzer (nur lokal, Passwort für alle: `dev-password-1234`): `owner`, `accountant`, `clerk`, `reader`,
`tax-advisor`, `auditor` und `norole` (ohne Rolle). Admin-Konsole: <http://localhost:8081> (`admin` /
`KEYCLOAK_ADMIN_PASSWORD`, Standard `admin-dev`). Token des KI-Clients: Client `fedifinance-ai`, Secret
`dev-ai-client-secret-0000` (Makefile-Variable `DEV_AI_CLIENT_SECRET`).

## 9. Offen

- **E02-08 Benutzerverwaltung** (Einladen, Rollen zuweisen, Deaktivieren über die Keycloak-Admin-API, mit
  Audit-Log-Einträgen) – braucht Frontend (E03) und das Provisioning (E12); bis dahin pflegt der Betreiber Benutzer in der
  Keycloak-Konsole.
- **E02-09, ausgehende Seite:** AI-Gateway (E14) und PDFCraft (E07) werden mit ihren Epics angebunden.
- Ressourcenbezogene Rechte und Audit-Log-Einträge für Anmeldungen (Keycloak-Events → Backend) folgen mit den Fach-Epics.
- Rechtliche/organisatorische Prüfung: Zugriff von Betriebsprüfern (§ 147 Abs. 6 AO, Datenzugriff) durch Steuerberatung
  bestätigen lassen.
