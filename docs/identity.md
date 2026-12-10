# Identity, Login, SSO, Rollen & Rechte

> **Umstieg (E22):** Entschieden ist **ein Rauthy je Mandanten-Namespace** statt eines zentralen Keycloak
> ([decisions.md](decisions.md) Nr. 6, [E22](epics/E22-identity-rauthy.md)). Die Token-Prüfung (Abschnitt 3) ist bereits
> IdP-neutral; Dev-Stack (E22-04), Benutzerverwaltung (E22-05), Service-Auth (E22-06), Anmeldeseite (E22-08), SSO
> (E22-09) und Sicherheitsrichtlinien (E22-10) laufen bereits gegen Rauthy. Realm als Code (§2a) beschreibt bis E22-13 noch Keycloak.

Umsetzung von Epic [E02](epics/E02-identity-rollen.md). Anmeldung über **Keycloak** (OIDC, Authorization Code Flow mit PKCE),
das Backend prüft die Access-Tokens selbst (JWKS) und erzwingt ein Rollen-/Rechtemodell. Das Backend speichert keine
Passwörter und kennt keine Sitzungen: Identität und Rollen kommen ausschließlich aus dem Token.

## 1. Topologie (Entscheidung)

**Zielbild (E22): ein Rauthy je Mandanten-Namespace**, erreichbar unter `https://<mandant-domain>/auth/v1`, Daten in der
Postgres-Datenbank `rauthy` des Mandanten (CNPG). Benutzer, Passwort-Hashes, MFA und IdP-Anbindungen liegen damit im
Namespace des Mandanten und werden mit ihm gesichert, wiederhergestellt, exportiert und gelöscht. Der Mandant ist über den
Issuer (`FEDIFINANCE_AUTH_ISSUER=https://<mandant-domain>/auth/v1`) an seinen IdP gebunden. Begründung, Vergleich und
Spike-Ergebnisse: [E22](epics/E22-identity-rauthy.md).

**Übergang (gilt bis E22-13): ein Keycloak im Cluster, ein Realm je Mandant.**

- Der Mandant (Namespace, siehe [architecture.md](architecture.md)) ist über den **Issuer** an seinen Realm gebunden:
  `FEDIFINANCE_AUTH_ISSUER=https://<keycloak>/realms/<mandant>`. Ein Token eines anderen Realms hat einen anderen
  `iss` und wird abgelehnt; Benutzer, Rollen, Passwörter, IdP-Anbindungen und MFA sind je Realm getrennt.
- Warum nicht ein Keycloak je Mandant: Keycloak ist ressourcenhungrig (JVM, eigene DB), ein gemeinsamer Betrieb mit
  Backup (CloudNativePG/Velero, [operations.md](operations.md)) und Updates ist deutlich günstiger; die Isolation, die
  für Buchhaltungsdaten zählt, liegt in den Realms und in den Mandanten-Datenbanken, nicht im Identity-Dienst. Der
  Realm-Admin (Master-Realm) ist reiner Betreiberzugang und gehört nicht zum Mandanten.
- Rückfall: Wer vollständige Isolation verlangt, betreibt einen eigenen Keycloak; das Backend ändert sich dadurch nicht
  (nur der Issuer).

## 2. Konfiguration als Code (Rauthy, E22-04)

> Seit E22-04 ist Rauthy der Identity-Provider der Dev-Umgebung. Die Keycloak-Abschnitte weiter unten (Realm, Admin-API,
> Dienst-Clients, IdP-Brokering) sind der Stand vor E22 und werden mit E22-08, E22-09 und E22-13 ersetzt bzw. entfernt.

`deploy/rauthy/` enthält die Vorlage eines Mandanten:

| Datei | Inhalt |
| --- | --- |
| `config.toml` | Basiskonfiguration (Postgres-Backend, `bootstrap_dir`, `reconcile`, keine Selbstregistrierung); Secrets und Mandantenwerte (`PUB_URL`, `PG_*`, `ENC_KEYS`, `HQL_SECRET_*`, SMTP) kommen aus der Umgebung |
| `bootstrap/roles.json` | die Rollen aus `fedifinance_domain::auth::Role` |
| `bootstrap/clients.json` | `fedifinance-app` (öffentlich, Code + PKCE `S256`, EdDSA, Access-Token 5 min), `fedifinance-ai` und `fedifinance-backend-ai` (vertraulich, nur `client_credentials`, generierte Secrets) |
| `bootstrap/api_keys.json` | `fedifinance-backend` (Users lesen/anlegen/ändern, Roles lesen) und `fedifinance-provision` (Clients lesen/ändern, AuthProviders lesen/anlegen/ändern, Secrets ändern (Passwort-Richtlinie; liest keine Secrets); nur zum Einrichten von Audience, Branding, Richtlinien und SSO, im Betrieb entfernen oder mit kurzem `exp`) |
| `render-bootstrap.sh <mandant> <app-url> <out-dir>` | setzt `@APP_URL@` ein und schreibt das Bootstrap-Verzeichnis; optional `USERS_FILE` (nur Entwicklung) und feste Secrets (`AI_CLIENT_SECRET`, `BACKEND_AI_CLIENT_SECRET`, `BACKEND_API_KEY_SECRET`, `PROVISION_KEY_SECRET`; alphanumerisch, Client-Secrets genau 64 Zeichen, API-Key-Secrets mindestens 64), sonst `generate` |
| `provision.sh <base-url>` | trägt idempotent über die Admin-API `allowed_resources` und `default_aud` an den Clients ein, damit Access-Tokens die richtige Audience tragen (`fedifinance-app` und `fedifinance-ai` → `fedifinance-api`, `fedifinance-backend-ai` → `fedifinance-ai-gateway`), und setzt die Passwort-Richtlinie (§6) |
| `apply-branding.sh <base-url>` | setzt idempotent über die Admin-API Theme (M3-Farben hell/dunkel aus `branding/theme.json`), Logo und Favicon der Clients `fedifinance-app` und `rauthy` (Kontoseite, E-Mails), siehe 2b |
| `apply-idp.sh <base-url> <provider.json>` | legt einen externen OIDC-Anbieter (SSO) idempotent an, siehe 5. |
| `idp/generic-oidc.example.json` | Vorlage eines externen OIDC-Anbieters mit Regel Gruppe → Rolle |
| `branding/` | `theme.json`, `login.css` (Zusatz-CSS mit Logo-Sticker als Wasserzeichen) und `nginx.conf.template` (Branding-Proxy vor Rauthy), siehe 2b |

Ein Test (`backend/crates/api/tests/idp_bootstrap.rs`) hält die Bootstrap-Rollen und die Rollen des Backends deckungsgleich
und prüft die Sicherheitseigenschaften der Clients (öffentlicher Web-Client nur mit Code + PKCE, Dienst-Clients nur
`client_credentials`, keine Klartext-Secrets, Minimalrechte der API-Keys).

Eigenheiten von Rauthy 0.38.2: Das Image ist distroless (keine Shell, kein Healthcheck-Werkzeug; `deploy/dev/wait-for-rauthy.sh`
fragt `/auth/v1/health` von außen ab). `PG_TLS` muss gesetzt sein (`disable`, `prefer`, `require`). `BOOTSTRAP_RECONCILE`
gleicht Rollen und Clients ab (ohne zu löschen und ohne `allowed_resources`/`default_aud` zu überschreiben); Benutzer, API-Keys und
Auth-Provider werden nur auf leerer Datenbank angelegt. Generierte Secrets liest `rauthy bootstrap get` aus.

## 2b. Anmeldeseite, Sprache und E-Mails (Rauthy, E22-08)

Rauthys Anmelde-, Konto- und Passwortseiten sehen aus wie FediFinance ([design.md](design.md) §3) und sind standardmäßig
deutsch. Drei Bausteine, alle als Code:

1. **Theme über die Admin-API** (`deploy/rauthy/apply-branding.sh`, API-Key `fedifinance-provision`): Rauthy kennt je Client
   nur Farben (HSL), Radius und Logo/Favicon. `branding/theme.json` enthält die M3-Tokens aus
   `frontend/src/design/tokens.css` für hell und dunkel (Primary, Surface, On-Surface, Error). Gesetzt wird es für
   `fedifinance-app` (Anmeldung) und `rauthy` (Kontoseite; daraus nimmt Rauthy auch die Farben der E-Mails). Als Logo dient
   der Maskottchen-Ausschnitt von `assets/logo.svg` (wie in der Kopfzeile der App). `make dev` ruft das Skript nach
   `provision.sh` auf, das Provisioning eines Mandanten (E12) ebenso.
2. **Branding-Proxy** (`deploy/rauthy/branding/nginx.conf.template`): Rauthy erlaubt kein eigenes CSS. Ein nginx
   (`nginx-unprivileged`) läuft im selben Netzwerk-Namespace wie Rauthy (Dev: `network_mode: service:rauthy`, Cluster:
   Sidecar im Rauthy-Pod), nimmt alle Anfragen an, fügt in Rauthys HTML-Seiten `<link rel="stylesheet"
   href="/auth/branding/login.css">` ein (`sub_filter`, nicht in der Admin-Oberfläche) und liefert `login.css` und
   `logo.svg` unter `/auth/branding/` aus. Rauthys CSP (`style-src 'self'`, `img-src 'self'`) erlaubt das, weil beides vom
   selben Origin kommt. `login.css` ergänzt, was das Theme nicht kann: das FediFinance-Logo als **schräg gestellten,
   leicht unscharfen Sticker im Hintergrund (Wasserzeichen)**, tonalen Hintergrund, Karte mit 28 px Radius,
   Pill-Buttons, 48-px-Bedienelemente und die Wortmarke. Weil alle Anfragen über den Proxy kommen, läuft Rauthy im
   `proxy_mode` mit `trusted_proxies = ['127.0.0.1/32']`; der Proxy gibt die Client-IP als `X-Real-IP` weiter (vom
   Ingress, sonst seine Gegenstelle). `proxy_mode` lässt Rauthy zugleich einen `https`-Issuer veröffentlichen; der Dev-Stack
   (reines `http` auf `localhost`) schaltet ihn deshalb mit `PROXY_MODE=false` ab.
3. **Sprache:** `config.toml` beschränkt die Auswahl auf Deutsch und Englisch (`[i18n]`). Rauthy wählt die Sprache über
   das Cookie `locale`, sonst über `Accept-Language`, und fällt auf Englisch zurück. Die App setzt `locale` auf ihre
   eigene Sprache (Standard Deutsch, `frontend/src/i18n/I18nProvider.tsx`), dadurch erscheint die Anmeldung in der
   Sprache der App; das Cookie gilt für die ganze Site (im Betrieb derselbe Origin, im Dev-Stack `localhost`).
   Neue Benutzer legt das Backend mit `language: de` an.

**E-Mails** (Einladung = `password_new`, Passwort zurücksetzen = `password_reset`): Texte im FediFinance-Ton (du) für
`de` und `en` stehen als `[[templates]]` in `config.toml`. Rauthy setzt Überschrift und Betreff aus diesen Texten und
`EMAIL_SUB_PREFIX` zusammen; das Provisioning setzt `EMAIL_SUB_PREFIX` auf `FediFinance · <Firmenname>` (Dev:
`COMPANY_NAME`, Standard „Dev-Mandant GmbH“), weitere personenbezogene Daten enthalten die Vorlagen nicht. Absender ist
`SMTP_FROM`. Grenzen: Das HTML-Gerüst der Mails und die Button-Texte sind in Rauthy fest eingebaut; die Mail nimmt
die Farben des `rauthy`-Themes.

Die Kontoseite (`<issuer>/account`: Passwort, MFA, Passkeys, Sitzungen) erreicht man in der App über **Mein Konto** im
Menü. Screenshots der Anmeldeseite: `npm run screenshots` schreibt `frontend/screenshots/login/<lang>-<theme>-<breite>.png`;
`frontend/e2e/branding.e2e.ts` prüft Stylesheet, Wasserzeichen und Sprache.

## 2a. Realm als Code (Keycloak, Stand vor E22)

`deploy/keycloak/realm.template.json` ist die Vorlage eines Realms (Platzhalter `@REALM@`, `@APP_URL@`, **keine**
Benutzer, **keine** Secrets). `deploy/keycloak/render-realm.sh <realm> <app-url>` setzt sie ein und schreibt einen
Keycloak-Import auf stdout:

```
deploy/keycloak/render-realm.sh f1 https://f1.example.com > f1.json   # Import: kc.sh start --import-realm bzw. Admin-API
```

Optional per Umgebungsvariablen: `USERS_FILE` (Benutzer, nur Entwicklung), `IDP_FILE` (externer IdP, siehe 5.),
`AI_CLIENT_SECRET`, `BACKEND_CLIENT_SECRET`, `BACKEND_AI_CLIENT_SECRET` (feste Secrets der Dienst-Clients, nur Entwicklung; sonst
erzeugt Keycloak welche, die das Provisioning in das Secret des Mandanten übernimmt) und `DEFAULT_TOTP=false` (siehe 6.). Der Import ist
idempotent nur für neue Realms (Keycloak überspringt vorhandene); spätere Änderungen für bestehende Realms spielt das
Provisioning (E12-01) per Admin-API bzw. `keycloak-config-cli` mit derselben Vorlage ein. Ein Test
(`backend/crates/api/tests/realm.rs`) hält Realm-Rollen und Backend-Rollen deckungsgleich.

### Clients

| Client | Typ | Zweck |
| --- | --- | --- |
| `fedifinance-app` | öffentlich, Authorization Code + **PKCE (S256)** | Web-App im Browser; Implicit und Direct-Access-Grants sind aus; Redirect-URIs nur unter der App-URL; Audience-Mapper `fedifinance-api`; Claim `access_expires_at` |
| `fedifinance-api` | bearer-only | Resource Server (Audience der Tokens), meldet niemanden an |
| `fedifinance-ai` | vertraulich, Client Credentials | Dienstkonto des KI-Assistenten (Rolle `ai-service`), Audience-Mapper `fedifinance-api` |
| `fedifinance-backend` | vertraulich, Client Credentials | Dienstkonto des Backends für die Keycloak-Admin-API (Benutzerverwaltung): nur `query-users`, `view-users`, `manage-users`, `view-realm` aus `realm-management`, keine FediFinance-Rolle; Scope `kc-admin-api` |
| `fedifinance-backend-ai` | vertraulich, Client Credentials | Dienstkonto des Backends für Aufrufe des AI-Gateways: keine Rollen, Token mit Audience `fedifinance-ai-gateway` |
| `fedifinance-ai-gateway` | bearer-only | Resource Server (Audience) des AI-Gateways |

Der Browser hält kein Client-Secret. Access-Tokens leben 5 Minuten, Refresh-Tokens werden rotiert
(`revokeRefreshToken`).

### Login-Theme

> Abgelöst durch das Rauthy-Branding (2b, E22-08); das Keycloak-Theme wird mit E22-13 entfernt.

Die Anmeldeseite nutzte das Keycloak-Theme `fedifinance` (`deploy/keycloak/themes/fedifinance/login/`, Kind des
klassischen Themes `keycloak`, nur CSS und Logo, keine Templates). Es übernimmt die Farben und Formen aus
`docs/design.md` (M3-Tokens, hell/dunkel per `prefers-color-scheme`, Pill-Buttons, Karte mit 28 px Radius), zeigt
Maskottchen und Wortmarke im Kopf und das Logo als schräg gestellten, leicht unscharfen „Sticker“ im Hintergrund.
Die Realm-Vorlage setzt `"loginTheme": "fedifinance"`; der Dev-Stack bindet das Verzeichnis nach
`/opt/keycloak/themes/fedifinance` ein. Fehlt das Theme, fällt Keycloak mit einer Warnung auf das Standard-Theme
zurück. Ein bestehender Dev-Realm wird nicht neu importiert: `make dev-reset && make dev` oder das Theme in der
Admin-Konsole unter *Realm settings → Themes* setzen. Für Produktion bringt das Keycloak-Image bzw. der Helm-Chart
das Theme mit (E12).

## 3. Token-Prüfung im Backend

Access-Token im Header `Authorization` (Schema `Bearer`) an `/api/v1/*`. Das Backend (`backend/crates/api/src/auth/`) prüft in dieser
Reihenfolge: Größe, Aufbau (JWS compact), Algorithmus-Allowlist (**RS256, ES256, EdDSA**; `none`, HS*, `crit` abgelehnt),
`kid`, Signatur gegen die JWKS des Issuers, `iss` (der konfigurierte Issuer, ein abschließendes `/` wird ignoriert, weil Rauthy es veröffentlicht), `aud` (enthält
`FEDIFINANCE_AUTH_AUDIENCE`, Standard `fedifinance-api`), `exp`/`nbf` (mit kleiner Toleranz), `typ` (nur `Bearer`, also
keine ID-/Refresh-Tokens), `access_expires_at` und `sub`. Die Signatur prüft `ring` (kein zusätzlicher Krypto-Stack). Das Backend kennt keinen Anbieter im Code: es nutzt
nur OIDC-Standards.

- **Schlüssel über Discovery:** ohne `FEDIFINANCE_AUTH_JWKS_URL` liest das Backend `jwks_uri` aus
  `<FEDIFINANCE_AUTH_SERVICE_URL>/.well-known/openid-configuration`. Zeigt `jwks_uri` auf den öffentlichen Issuer und ist
  die Service-URL clusterintern, wird der Präfix auf die Service-URL umgeschrieben. Schlüsseltypen: RSA (RS256), EC P-256
  (ES256), Ed25519 (EdDSA; Standard bei Rauthy); andere Schlüssel im JWKS werden übersprungen.
- **Dienst-Tokens (Client Credentials)** haben bei Rauthy kein `sub`; dann dient der Client (`azp`) als Subjekt.

- **JWKS-Cache:** Schlüssel werden beim ersten Zugriff geladen und für `FEDIFINANCE_AUTH_JWKS_CACHE_SECS` gehalten.
  Unbekannte `kid` (Schlüsselrotation) lösen höchstens einen Abruf je `FEDIFINANCE_AUTH_JWKS_MIN_REFRESH_SECS` aus, damit
  gefälschte `kid`s keinen Abrufsturm erzeugen. Schlägt ein Abruf fehl, gelten die bekannten Schlüssel weiter; Keycloak
  nie erreicht → 503 (nicht 401).
- **Fehler:** 401 (Problem Details, `WWW-Authenticate`) ohne Angabe, *warum* das Token ungültig ist; abgelaufen und
  befristeter Zugang melden „expired“. 403 nennt die fehlende Berechtigung. 503, wenn die Authentifizierung nicht
  verfügbar ist.
- **Claims → Benutzerkontext (`Identity`):** `sub`, `preferred_username`, `name`, `email`, Rollen aus
  `roles` (Rauthy) und `realm_access.roles` (Keycloak, Übergang; die Vereinigung zählt). Unbekannte Rollen (z. B. `offline_access`) werden ignoriert, Benutzer ohne bekannte Rolle sind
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

## 5. SSO / externe Identity Provider (Rauthy, E22-09)

Externe OIDC-Anbieter eines Unternehmens (Microsoft Entra ID, Google Workspace, Okta, ein anderes Keycloak/Rauthy, …)
hängen als **Upstream-Provider** am Rauthy des Mandanten. Benutzer wählen auf der Anmeldeseite den Anbieter (oder die
App leitet mit `idp_hint=<provider-id>` direkt weiter), melden sich dort an und erhalten von Rauthy ein Token mit denselben
Claims wie lokale Benutzer. Das Backend kennt externe IdPs nicht.

**Als Code:** `deploy/rauthy/idp/generic-oidc.example.json` beschreibt einen Anbieter, `deploy/rauthy/apply-idp.sh` legt
ihn idempotent an bzw. aktualisiert ihn (gleicher `name`) über die Admin-API (API-Key `fedifinance-provision`, Rechte
`AuthProviders` lesen/anlegen/ändern, nie löschen):

```
cp deploy/rauthy/idp/generic-oidc.example.json company-sso.json   # metadata_url, client_id, Regeln anpassen
PROVISION_KEY_SECRET=… IDP_CLIENT_SECRET=… deploy/rauthy/apply-idp.sh https://f1.example.com company-sso.json
```

- `metadata_url` ist das Discovery-Dokument des Anbieters; die Endpunkte ermittelt Rauthy daraus (`/providers/lookup`),
  Werte in der Datei haben Vorrang. Das Client-Secret steht nie in der Datei, sondern kommt aus `IDP_CLIENT_SECRET`
  (Secret des Mandanten-Namespace); ohne Secret ist der Client öffentlich (nur PKCE). Beim Anbieter wird als Redirect-URI
  `<issuer>/providers/callback` eingetragen, z. B. `https://f1.example.com/auth/v1/providers/callback`.
- Scopes `openid profile email`, dazu `groups`, falls der Anbieter Gruppen nur damit liefert.
- **Rollen nur über Regeln:** `claim_mappings` bilden Werte aus dem ID-Token auf FediFinance-Rollen ab, z. B.
  `{"claim_path": "$.groups[*]", "claim_value": "finance", "typ": "role", "target": "accountant"}` (Wert exakt,
  `^präfix` oder `~regex`, höchstens 32 Regeln, die Rolle muss existieren). Ohne passende Regel bekommt ein externer
  Benutzer **keine** Rolle und damit keine Rechte. Rauthy wertet die Regeln bei jeder Anmeldung neu aus und entzieht
  dabei eine zugeordnete Rolle, wenn keine Regel mehr passt – auch wenn der Inhaber dieselbe Rolle von Hand vergeben hat.
  Rollen, die keine Regel des Anbieters nennt, bleiben unberührt; für sie gilt die Benutzerverwaltung (§8).
- `auto_onboarding: true`: Die erste Anmeldung legt den Benutzer an. `auto_link: false`: Ein vorhandener lokaler Benutzer
  mit derselben E-Mail wird nicht automatisch verknüpft (Schutz vor Kontoübernahme über einen fremden Anbieter).
- Die E-Mail gilt nur als bestätigt, wenn der Anbieter `email_verified: true` liefert.
- Abmelden beendet nur die Sitzung bei FediFinance/Rauthy, nicht die beim Anbieter.

**MFA externer Benutzer:** Erzwingt der Anbieter selbst MFA, setzt man je Mandant `mfa_claim_path`/`mfa_claim_value`
(z. B. `$.amr[*]` und `mfa`, wenn der Anbieter `amr` liefert); Rauthy wertet die Anmeldung dann als MFA-geprüft und der
Benutzer muss lokal nichts einrichten. Ohne diese Angabe gilt die lokale MFA-Pflicht des Clients `fedifinance-app`
(`force_mfa`, §6): externe Benutzer richten dann zusätzlich einen Passkey bzw. TOTP bei Rauthy ein (konservativer Standard).

**Grenzen:** nur OIDC (auch OAuth-Anbieter wie GitHub), **kein SAML**. Bei SAML-Bedarf siehe
[decisions.md](decisions.md) Nr. 6 (Rückfall Zitadel oder SAML→OIDC-Brücke). Rauthy bezeichnet Upstream-Provider selbst
noch als Beta.

**Test (Dev-Stack):** `make dev` startet zusätzlich `rauthy-partner` (zweite Rauthy-Instanz unter
<http://partner.localhost:8082>, Bootstrap in `deploy/dev/rauthy-partner/`, Benutzer `partner.finance@partner.localhost`
in Gruppe `finance` und `partner.other@partner.localhost` in Gruppe `marketing`, Passwort `dev-password-1234`) und bindet
ihn mit `apply-idp.sh` als `company-sso` an (`deploy/dev/rauthy/company-sso.json`, `finance` → `accountant`). Browser und
Rauthy erreichen den Partner unter demselben Namen (Browser lösen `*.localhost` auf 127.0.0.1 auf, die Container über einen
Netzwerk-Alias); der eigene Hostname trennt seine Cookies von denen des Mandanten-Rauthy. Der Dev-Rauthy darf dafür
unverschlüsseltes HTTP zu Upstream-Anbietern (`HTTP_DANGER_UNENCRYPTED`, nur lokal). `make dev-check-idp` (Playwright,
`frontend/e2e/sso.e2e.ts`, braucht `make run`; läuft auch in CI mit `npm run e2e`) meldet sich über App → Rauthy →
„company-sso“ → Partner an und prüft: `partner.finance` hat die Rolle `accountant`, `partner.other` keine, `GET /api/v1/me`
akzeptiert beide Tokens. **Grenze:** Ein zweiter Rauthy ist kein Drittanbieter. Eigenheiten echter Anbieter sind
ungeprüft, insbesondere Microsoft Entra ID: `groups` enthält Objekt-IDs statt Namen (Regel auf die ID schreiben oder
„Gruppen als Rollen“ bzw. App-Rollen im `roles`-Claim nutzen) und bei vielen Gruppen fehlt der Claim ganz
(Gruppen-Overage, `_claim_names`); Google liefert ohne Workspace-Erweiterung keine Gruppen.

## 6. MFA, Passwörter, Sitzungen (Rauthy, E22-10)

Alle Werte stehen als Code in `deploy/rauthy/` (`config.toml`, `bootstrap/clients.json`, `provision.sh`). Abbildung der
bisherigen Keycloak-Vorgaben (E02-07):

| Vorgabe (bisher Keycloak) | Rauthy | Wo | Bewertung |
| --- | --- | --- | --- |
| MFA: TOTP-Pflicht für neue Benutzer, WebAuthn möglich | `force_mfa: true` am Client `fedifinance-app`: jeder Benutzer braucht einen **Passkey** (WebAuthn/FIDO2). Dev-Stack: `FORCE_MFA=false` (E2E-Tests ohne Passkey). Admin-Oberfläche: `admin_force_mfa = true` | `clients.json`, `render-bootstrap.sh`, `config.toml [mfa]` | Abweichung: Rauthy kennt kein TOTP per Authenticator-App, nur Passkeys (stärker, phishing-resistent) und E-Mail-OTP; E-Mail-OTP bleibt aus (`[otp] enable = false`). Wer keinen Passkey nutzen kann, braucht einen Sicherheitsschlüssel oder ein Gerät mit Plattform-Passkey |
| Passwort ≥ 12 Zeichen, nicht der Benutzername, Historie 5 | Passwort-Richtlinie: min. 12, max. 128 Zeichen, nicht eines der letzten 5, keine Zeichenklassen-Pflicht, kein Ablauf (NIST SP 800-63B) | `provision.sh` (Admin-API `PUT /password_policy`, Richtlinie liegt in der DB) | gleichwertig; „nicht der Benutzername“ entfällt, weil Rauthy keine Benutzernamen kennt |
| Brute-Force: temporäre Sperre nach 5 Fehlversuchen bis 15 min, keine dauerhafte Sperre | Je Quell-IP: jede fehlgeschlagene Anmeldung antwortet verzögert (wachsend), Sperre der IP nach 7 Fehlversuchen 1 min, 10 → 10 min, 15 → 15 min, 20 → 1 h, ab 25 → 1 Tag; Erkennung von Credential Stuffing (15 verschiedene Kombinationen in 3 h → 24 h); kein Konto wird gesperrt | Rauthy-Standard | gleichwertig, keine dauerhafte Aussperrung eines Kontos. Abweichung: Sperre wirkt je IP, hinter einem gemeinsamen NAT trifft sie alle Benutzer dieser IP (bis 1 Tag). Voraussetzung ist die echte Client-IP: `proxy_mode` + Branding-Proxy (`X-Real-IP`), der Ingress muss `X-Real-IP` setzen (§2b) |
| Sitzung: Leerlauf 30 min, max. 10 h | `session_timeout = '30m'`, `session_lifetime = '10h'` | `config.toml [lifetimes]` | gleichwertig |
| Access-Token 5 min, Refresh-Rotation | `access_token_lifetime: 300` je Client; Refresh-Tokens rotieren bei jeder Verwendung (altes nur 5 s Gnadenfrist), leben 30 min über ihr Access-Token hinaus (`refresh_token_lifetime = '30m'`) | `clients.json`, `config.toml` | gleichwertig. Rauthy begrenzt eine Refresh-Kette nicht auf die Sitzungsdauer; die App beendet die Sitzung deshalb selbst, wenn `auth_time` des ID-Tokens älter als 10 h ist (`MAX_SESSION_SECONDS`, `frontend/src/auth/AuthProvider.tsx`) |
| Selbstregistrierung aus, Benutzername nicht änderbar | `[user_registration] enable = false`; E-Mail-Änderung über die Kontoseite nur mit Bestätigung an die neue Adresse | `config.toml` | gleichwertig |
| `sslRequired=external` | TLS am Ingress; `proxy_mode = true` (Rauthy veröffentlicht `https`-URLs), `trusted_proxies = ['127.0.0.1/32']` (Branding-Proxy), Cookies `__Host-…; Secure; HttpOnly; SameSite=Lax`, HSTS-Header von Rauthy | `config.toml [server]` | gleichwertig; Dev-Stack ohne TLS (`PROXY_MODE=false`) |
| (neu) Datenminimierung | Kontoseite fragt nur Name und E-Mail; Geburtsdatum, Adresse und Telefon sind ausgeblendet | `config.toml [user_values]` | DSGVO |

**Schlüssel:**

- `ENC_KEYS`/`ENC_KEY_ACTIVE` verschlüsseln Client-Secrets, JWKs und Cookies in Rauthy. Je Mandant beim Provisioning
  erzeugen (`echo "$(openssl rand -hex 4)/$(openssl rand -base64 32)"`, Teil vor dem `/` ist die ID) und nur im Secret
  des Namespace ablegen. Rotation: neuen Schlüssel **zusätzlich** in `ENC_KEYS` (zeilengetrennt), `ENC_KEY_ACTIVE` auf
  seine ID, Neustart; Rauthy verschlüsselt Altdaten nach und nach neu, sofort per `POST /auth/v1/encryption/migrate`
  (Admin-Oberfläche „Config → Encryption Keys“ oder API-Key mit `Secrets:update`). Alte Schlüssel erst nach Ablauf der
  Cookies (10 h) entfernen, sonst nie ohne Anlass.
- Signaturschlüssel (JWKs) rotiert Rauthy selbst am 1. jedes Monats (`jwk_autorotate_cron`) bzw. per
  `POST /auth/v1/oidc/rotate_jwk`; der alte Schlüssel bleibt im JWKS, bis seine Tokens abgelaufen sind. Das Backend
  lädt die JWKS bei einer unbekannten `kid` sofort nach (höchstens alle `FEDIFINANCE_AUTH_JWKS_MIN_REFRESH_SECS`, sonst
  alle `FEDIFINANCE_AUTH_JWKS_CACHE_SECS` = 1 h, §3); eine Rotation braucht daher keinen Eingriff.

**Argon2id** (`[hashing]`): 64 MiB, 4 Durchläufe, 2 Lanes, höchstens 2 parallele Hashes – über der OWASP-Empfehlung
(19 MiB/2 Durchläufe bzw. 46 MiB/1 Durchlauf) und über Rauthys Untergrenze (32 MiB, p ≥ 2). Gemessen auf 2 vCPU
(Dev-Container, argon2-cffi): ca. 0,07 s für 64 MiB/t=3, ca. 0,1 s für t=4; Rauthy-Standard (128 MiB, t=4, p=8) ca. 0,2 s.
Spitzenbedarf 2 × 64 MiB zusätzlich zu ca. 45 MiB Ruhe-RAM → Speicherlimit des Pods 256 MiB (E22-11). Im Cluster mit
`POST /auth/v1/password_hash_times` auf der Zielhardware nachmessen.

**Login-Ereignisse:** Rauthy schreibt Anmeldungen, Fehlversuche (`Invalid logins Counter`), IP-Sperren, neue Orte,
Passwort-Resets und neue Passkeys als `EVENT …` ins Log des Pods (Sammlung über E17) und in seine Datenbank (60 Tage,
`[events] cleanup_threshold`). Keine Aufrufe nach außen (`disable_app_version_check`, keine Sponsoring-Mail).
Übernahme ins FediFinance-Audit-Log: offen (§10).

**Stichproben im Dev-Stack (10.12.2026, Rauthy 0.38.2):**

- Passwort-Richtlinie: Die Einladungsseite zeigt „min. 12 … nicht eines der letzten 5“; ein 9-stelliges Passwort wird
  nicht gespeichert, ein 24-stelliges schon.
- Fehlversuche: Antwortzeiten 2,4 s, 2,3 s, 9,5 s, 10,4 s, 17,4 s, 20,1 s; der 7. Versuch → `429`, IP 1 min gesperrt
  (auch das richtige Passwort wird abgewiesen); nach Ablauf meldet sich derselbe Benutzer normal an.
- Leerlauf (mit `SESSION_TIMEOUT=1m`): nach 20 s stille Anmeldung über die Sitzung, nach 75 s Leerlauf wieder Anmeldeformular.
- JWK-Rotation per API: JWKS enthält alten und neuen Schlüssel, das laufende Backend akzeptiert die neuen Tokens.

**Rechtlich/organisatorisch:** Befristete Prüferzugänge siehe §4; Zugriff von Betriebsprüfern (§ 147 Abs. 6 AO) und die
MFA-Pflicht für Steuerberatung und Prüfer sind mit der Steuerberatung abzustimmen (§10).

## 7. Service-zu-Service

- **KI → Backend:** der Client `fedifinance-ai` holt per Client Credentials ein Token mit `resource=fedifinance-api`
  (Audience `fedifinance-api`, über `allowed_resources`, siehe `provision.sh`). Rauthys Client-Credentials-Tokens tragen weder
  `sub` noch `roles`; das Backend identifiziert sie über `azp` (der Client) und vergibt die Rollen aus
  `FEDIFINANCE_AUTH_CLIENT_ROLES` (`<client>=<rolle>[+<rolle>],…`, Standard `fedifinance-ai=ai-service`, leer = keine). Die Rolle
  `ai-service` erlaubt nur Lesezugriff; unbekannte Rollennamen werden beim Start gewarnt und ignoriert. Die Anbindung des
  AI-Gateways selbst folgt mit E14.
- **Backend → AI-Gateway:** Client `fedifinance-backend-ai` holt per Client Credentials ein Token mit
  `resource=fedifinance-ai-gateway` (ohne Rollen, vom Backend nicht akzeptiert, getestet). `auth/service.rs` (`TokenProvider`)
  cached es im Speicher, erneuert es 30 s vor Ablauf und holt bei Ablehnung ein neues. Der Token-Endpunkt kommt aus der
  OIDC-Discovery (`TokenEndpoint`, beim ersten Gebrauch, nicht beim Start). Das AI-Gateway prüft Signatur (JWKS), Issuer und
  Audience selbst; der Aufrufer ist `AppState.outbound.ai_gateway` (`AiGatewayAccess::authorization()`). Konfiguration:
  `FEDIFINANCE_AI_GATEWAY_URL` + `…_CLIENT_ID/_SECRET`. Gewählt gegenüber mTLS, weil der IdP Identität, Rotation und Sperrung
  bereits liefert; mTLS bleibt als Transportschutz im Cluster (Service-Mesh/NetworkPolicy, E12) möglich.
- **Backend → PDFCraft:** statisches Dienst-Token je Mandant aus einem Secret (`FEDIFINANCE_PDFCRAFT_TOKEN[_FILE]`,
  [pdfcraft.md](pdfcraft.md#4-betrieb)); `PdfCraftAccess::authorization()` liefert den Header, der Browser sieht es nie. Der
  PDFCraft-Client selbst kommt mit E07.
- **Backend → Rauthy-Admin-API:** API-Key `fedifinance-backend` mit Minimalrechten (siehe 8. Benutzerverwaltung); kein Token
  und kein Client nötig.
- Ein Token des Browsers wird nie an Dritte weitergereicht.

## 8. Benutzerverwaltung (E02-08, E22-05)

`/api/v1/users` (nur Rolle `owner`, Berechtigung `users.manage`) verwaltet die Benutzer des Mandanten über die Admin-API von
Rauthy, mit dem API-Key `fedifinance-backend` (nicht mit dem Token des Aufrufers). Der Key (`<name>$<geheimnis>`) kommt aus
`FEDIFINANCE_AUTH_ADMIN_API_KEY[_FILE]`, die Admin-URL aus `FEDIFINANCE_AUTH_ADMIN_URL` (Standard: `…_SERVICE_URL`):

| Endpunkt | Wirkung |
| --- | --- |
| `GET /api/v1/users?page&per_page&search` | Benutzer mit Rollen (nur FediFinance-Rollen), nach E-Mail sortiert; `search` sucht in E-Mail und Namen |
| `POST /api/v1/users` | Benutzer mit mindestens einer Rolle anlegen (optional `access_expires_at` für befristete Zugänge, z. B. Betriebsprüfer; nicht vor 2024-07-01, sonst 422); Rauthy schickt die Einladungs-Mail immer |
| `GET /api/v1/users/{id}` | ein Benutzer |
| `PATCH /api/v1/users/{id}` | `enabled` (deaktivieren/reaktivieren) und/oder `roles` (ersetzt die FediFinance-Rollen; andere Rollen, z. B. Rauthys eigene, und `ai-service` bleiben) |

Rauthy kennt keine Benutzernamen: ein Benutzer wird über seine E-Mail-Adresse identifiziert (das Feld `username` und die Antwortfelder
`invitation_sent`/`CreatedUser` des Keycloak-Stands entfallen; `POST` liefert direkt den Benutzer). Rauthys Liste enthält weder
Rollen noch Status und kann nicht suchen; das Backend liest deshalb alle Benutzer (bei mehr als der Seitengröße von Rauthy seitenweise
über `x-continuation-token`), filtert und sortiert selbst und lädt nur die Benutzer der angefragten Seite im Detail.

Regeln: Rolle `ai-service` ist nicht vergebbar; der Aufrufer kann sich weder deaktivieren noch seine eigene Rolle `owner` entziehen
(409); doppelte E-Mail-Adressen sind 409; ohne konfigurierten API-Key 503; Fehler von Rauthy, ein abgelehnter Key und Rollen, die in
Rauthy nicht definiert sind (Rauthy verwirft sie stillschweigend), sind 502. Jede Änderung steht im Audit-Log (`user.created`,
`user.roles_changed` mit Rollen vorher/nachher, `user.enabled`, `user.disabled`; nur ID, keine personenbezogenen Daten). Das
Deaktivieren sperrt neue Anmeldungen sofort; bereits ausgestellte Access-Tokens laufen nach höchstens 5 Minuten ab.
`access_expires_at` lässt sich nur beim Anlegen setzen. Einladungen brauchen ein SMTP des Mandanten (Betreiber; in der Dev-Umgebung
Mailpit). Die Oberfläche folgt mit E03.

## 9. Lokale Entwicklung

`make dev` rendert das Bootstrap-Verzeichnis (`deploy/rauthy/render-bootstrap.sh dev http://localhost:5173`, Benutzer aus
`deploy/dev/rauthy/users.json`) nach `deploy/dev/.generated/rauthy/`, startet Postgres, Rauthy mit Branding-Proxy
(`rauthy-branding`, 2b) und Mailpit, wartet auf `/auth/v1/health` und führt `deploy/rauthy/provision.sh` und
`deploy/rauthy/apply-branding.sh` aus. Rauthy läuft unter <http://localhost:8081/auth/v1> (Ruhe-RAM
ca. 43 MiB mit dem Postgres-Backend), Mailpit (Einladungs- und Passwort-Mails) unter <http://localhost:8025>. `make run` setzt
`FEDIFINANCE_AUTH_ISSUER=http://localhost:8081/auth/v1` (Discovery liefert die JWKS und den Token-Endpunkt) und `FEDIFINANCE_AUTH_ADMIN_API_KEY` (API-Key `fedifinance-backend`). Änderungen an den Bootstrap-Dateien wirken
für Rollen und Clients nach einem Neustart (`reconcile`), für Benutzer und API-Keys nach `make dev-reset`.

Entwicklungsbenutzer (nur lokal, Passwort für alle: `dev-password-1234`): `owner`, `accountant`, `clerk`, `reader`,
`tax-advisor`, `auditor` und `norole` (ohne Rolle), jeweils als `<name>@dev.localhost`. Die Anmeldeseite fragt zuerst die
E-Mail-Adresse und danach das Passwort. Admin-Oberfläche: <http://localhost:8081/auth/v1/admin> (`admin@localhost` /
`RAUTHY_ADMIN_PASSWORD`, siehe `deploy/dev/.env.example`). Die Secrets der Dienst-Clients und API-Keys stehen als
Makefile-Variablen `DEV_*_SECRET` (nur lokal).

`rauthy-branding` teilt sich den Netzwerk-Namespace mit `rauthy`: Wird nur `rauthy` neu gestartet (`docker compose restart
rauthy`), hängt der Proxy am alten Namespace; dann `docker compose up -d --force-recreate rauthy-branding` (bzw. `make dev`).

`make dev-check-idp` testet die Anmeldung über den Partner-IdP (5.).

### 9.1 Integrationstest und Updates (E22-12)

Rauthy ist pre-1.0, ein Update darf FediFinance nicht unbemerkt brechen. `backend/crates/api/tests/rauthy.rs` (Teil von
`make test`; Docker, `bash`, `jq` und `curl` nötig) startet Mailpit, Postgres und das echte Rauthy-Image mit dem Bootstrap aus
`deploy/rauthy/` und prüft: Service-Token → `Verifier`, Benutzer-Token mit Rollen (Password-Grant an einem nur im Test
angelegten Client `fedifinance-test`), `RauthyAdmin` (Anlegen mit `user_expires`, Suche, Rollen ersetzen, Deaktivieren,
Einladungsmail). Rauthy startet nur mit erreichbarem SMTP-Relay, daher Mailpit. Das Image steht als Konstante im Test und
muss `deploy/dev/compose.yaml` entsprechen (`images_match_the_dev_stack`); beide sind per Digest gepinnt. Renovate
(`renovate.json`) aktualisiert Rauthy an allen Stellen in **einer** Gruppe, ohne Automerge, mit Label `identity` und dem
Hinweis, vor dem Merge die Release Notes zu lesen (Konfiguration, Bootstrap-Format, Admin-API, Claims). Später kommen die
Helm-Values (E12-17) in dieselbe Gruppe. Lizenz und Herkunft: `decisions.md` (Änderungsprotokoll 10.12.2026).

## 10. Offen

- Benutzer-Oberfläche für `/api/v1/users` (E03) und Einladungs-SMTP je Realm (Provisioning E12); bis dahin Aufruf per API
  oder Rauthy-Admin-Oberfläche.
- Der AI-Gateway (E14) und der PDFCraft-Client (E07) nutzen `AppState.outbound`; ihre Aufrufe entstehen mit den Epics.
- Test gegen einen echten Drittanbieter (Google, Microsoft Entra ID, …) – bisher nur gegen einen zweiten Rauthy (5.); es gibt
  noch kein Testkonto.
- Ressourcenbezogene Rechte folgen mit den Fach-Epics. Login-Ereignisse von Rauthy (§6) ins FediFinance-Audit-Log
  übernehmen? Möglich über Rauthys Event-Stream (`/auth/v1/events/stream`, API-Key `Events:read`) oder die Log-Sammlung
  (E17); zu entscheiden mit E17.
- Mandantenlogo (`/api/v1/tenant/logo`, E04-13) auf der Anmeldeseite: technisch als Client-Logo über die Admin-API
  (`PUT /auth/v1/clients/fedifinance-app/logo`) möglich; offen ist, ob es das Produktlogo ersetzt oder ergänzt und wer es bei einer Änderung neu überträgt.
- Rechtliche/organisatorische Prüfung: Zugriff von Betriebsprüfern (§ 147 Abs. 6 AO, Datenzugriff) durch Steuerberatung
  bestätigen lassen; ebenso, ob Prüfer und Steuerberatung einen Passkey brauchen (MFA-Pflicht, §6) oder befristete
  Zugänge davon ausgenommen werden dürfen.
