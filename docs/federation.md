# Föderation (ActivityPub)

## Ziel

Jede FediFinance-Instanz ist ein eigener ActivityPub-Server. Geschäftspartner werden über ihre Domain gefunden;
Stammdaten werden vom Partner-Server geladen, Belege werden direkt zwischen den Servern zugestellt.

Beispiel: Firma A fügt `f1.com` als Geschäftspartner hinzu → Discovery → Stammdaten (Firmenname, Adresse, USt-IdNr.,
Bankverbindung, Rechnungsadresse) werden abgerufen → A kann Rechnungen an F1 senden.

## Protokollbausteine

- **Discovery** ([Details](#discovery-e05-03)): WebFinger (`/.well-known/webfinger`) und NodeInfo (`/.well-known/nodeinfo`) auf der Domain; Actor-Typ `Organization`.
- **Actor** je Unternehmen mit `inbox`, `outbox`, Public Key.
- **Authentifizierung**: HTTP Message Signatures nach RFC 9421 mit Ed25519, Schlüsselrotation, Domain-Validierung ([Entscheidung](#bibliothek-und-signaturstandard-adr-e05-01)).
- **Zustellung**: Inbox/Outbox mit Queue, Retry/Backoff, Idempotenz (Activity-IDs), Dead-Letter.
- **Freigabe**: Verknüpfung als Beziehung mit Handshake (`Follow`/`Accept`/`Reject`/`Undo`, [Details](#partner-handshake-e05-06)); erst nach Annahme
  werden nicht-öffentliche Stammdaten geteilt.

## Discovery (E05-03)

Eine Instanz gehört zu **einer Domain** (`FEDIFINANCE_FEDERATION_DOMAIN`, z. B. `f1.com`, optional mit Port) und hat **einen Actor**
(wie ein Instanz-Actor bei Mastodon): das Unternehmen. Die Endpunkte sind öffentlich, liegen außerhalb von `/api/v1`, weil die
Pfade von den Standards vorgegeben sind, und antworten `404`, solange keine Domain gesetzt ist. Implementiert in
`backend/crates/api/src/federation/`; die Dokumenttypen (ohne Webframework) stehen im Crate `fedifinance-federation`.

| Endpunkt | Inhalt |
| --- | --- |
| `GET /.well-known/webfinger?resource=acct:f1.com@f1.com` | JRD (RFC 7033) mit dem `self`-Link auf den Actor. Als `resource` gelten `acct:<domain>@<domain>` (Groß-/Kleinschreibung egal) und die Actor-URL; andere Ressourcen → `404`, fehlender Parameter → `400` |
| `GET /.well-known/nodeinfo` | Link auf das NodeInfo-Dokument (Relation 2.1) |
| `GET /nodeinfo/2.1` | NodeInfo 2.1: Software `fedifinance`, Protokoll `activitypub`, `metadata.fedifinance.vocabularyVersion` (Version des Vokabulars, [vocabulary.md](vocabulary.md)); daran erkennt eine Instanz vor dem Actor, ob am Ziel FediFinance läuft |
| `GET /actor` | `ff:Company` (`application/activity+json`) mit `preferredUsername` = Domain, `inbox` (`/inbox`) und `outbox` (`/outbox`, [Signaturen, Inbox & Outbox](#signaturen-inbox--outbox-e05-05)) den Stammdaten, `publicKey` (aktiver Schlüssel) und `retiredKeys` (abgelöste Schlüssel in der Übergangsfrist, [Schlüsselverwaltung](#schlüsselverwaltung-e05-04)) |
| `GET /api/v1/federation/keys`, `POST /api/v1/federation/keys/rotate` | Schlüssel auflisten und rotieren (Berechtigung `federation.manage`, Rolle `owner`; nicht öffentlich) |
| `GET /api/v1/federation/links/{domain}/company`, `POST /api/v1/federation/links/{domain}/sync` | Von einem Partner empfangene Stammdaten lesen bzw. Abruf und Zustellung von Hand anstoßen ([Stammdaten-Synchronisation](#stammdaten-synchronisation-e05-07)) |
| `GET`/`POST /api/v1/federation/links`, `POST /api/v1/federation/links/{domain}/accept\|reject\|remove` | Partner-Verknüpfungen ([Partner-Handshake](#partner-handshake-e05-06); Berechtigung `federation.manage`; nicht öffentlich) |

- **Datenschutz:** Der Actor wird ohne Signatur ausschließlich aus `CompanyData::shared_with(Audience::Public)` gebaut (E04-06), also Name und
  Rechtsform immer, alles andere nur, wenn das Unternehmen es für „öffentlich“ freigegeben hat (Standard: privat). Eine **signierte**
  Anfrage eines verknüpften Partners (Zustand `linked`, [Stammdaten-Synchronisation](#stammdaten-synchronisation-e05-07)) erhält die
  Partner-Sicht `shared_with(Audience::Partner)`, nie mehr; signierte Anfragen anderer Instanzen werden mit `403`, ungültige Signaturen mit `401`
  beantwortet. Die Partner-Sicht trägt `Cache-Control: private, no-store`, alle Antworten `Vary: Signature-Input`. Steuerprofil und Darstellung werden nie veröffentlicht. `version` ist die
  Stammdatenversion (E04-05), `updated` der Beginn ihrer Gültigkeit. Ohne Unternehmen antwortet `/actor` mit `404`.
- **Caching der eigenen Dokumente:** `Cache-Control: public, max-age=<FEDIFINANCE_FEDERATION_CACHE_SECS>` (Standard 3600 s), dazu
  `ETag` (SHA-256 des Dokuments) und `304` bei `If-None-Match`.
- **Discovery-Client** (`federation::Discovery`, `resolve`/`refresh`): zu einer Domain wie `f1.com` fragt er NodeInfo (muss
  FediFinance mit ActivityPub sein), WebFinger (`subject` muss der angefragte `acct:`-URI sein) und den Actor ab und prüft diesen
  (`Actor::validate`: fester Context, `id` = abgerufene URL, Typ, Pflichtfelder, `inbox`/`outbox` auf derselben Origin). Alle
  Links (NodeInfo, Actor) müssen auf der **Origin der angefragten Domain** liegen; Weiterleitungen werden nicht verfolgt, Antworten sind
  auf 256 KiB begrenzt, der Timeout beträgt 5 s. So kann ein Server weder den Actor eines anderen ausgeben noch den Client auf
  beliebige Adressen schicken. IP-Adressen und interne Namen sind als Domain nur im unsicheren Entwicklungsmodus zugelassen. Adressbereiche beim Auflösen,
  Rate-Limits und Blocklist (E05-10, siehe [Sicherheit](#sicherheit-e05-10)) gelten für jeden Abruf; es gibt bewusst **keinen** API-Endpunkt, der
  beliebige Domains abruft; der einzige Weg ist `POST /api/v1/federation/links` (Berechtigung `federation.manage`, E05-06).
- **Caching fremder Instanzen:** im Speicher (höchstens 1024 Einträge), je Domain; die Gültigkeit folgt `Cache-Control: max-age` des
  Actors, höchstens aber `FEDIFINANCE_FEDERATION_CACHE_SECS`; `no-store`, `no-cache`, `private` und `max-age=0` schalten das
  Caching ab. `refresh` fragt immer neu und ersetzt den Eintrag (z. B. nach einer Änderungsmeldung des Partners). Fehler werden
  nicht gecacht.
- **Konfiguration:** `FEDIFINANCE_FEDERATION_DOMAIN`, `FEDIFINANCE_FEDERATION_CACHE_SECS`, `FEDIFINANCE_FEDERATION_ALLOW_INSECURE_HTTP`
  ([backend.md](backend.md#konfiguration)). Produktiv wird `https` verwendet; mit `ALLOW_INSECURE_HTTP=true` (nur lokal und in Tests)
  `http`.
- **Test:** `backend/crates/api/tests/federation.rs` startet zwei Instanzen (je eine Postgres-Datenbank) auf dem Loopback-Interface,
  lässt sie sich gegenseitig über echtes HTTP finden und prüft Sichtbarkeit, ETag/304, Cache-Gültigkeit und Negativfälle
  (andere Software, Actor auf fremder Origin, falsches `subject`, nicht erreichbar, ungültige Domain).

## Schlüsselverwaltung (E05-04)

Jede Instanz hat **ein aktives Ed25519-Schlüsselpaar**, mit dem sie ausgehende Anfragen signiert (RFC 9421, E05-05). Code:
`backend/crates/federation/src/keys.rs` (Schlüssel, Multikey, ohne Webframework), `backend/crates/infra/src/federation_keys.rs`
(Tabelle `federation_keys`) und `backend/crates/api/src/federation/{keys,admin}.rs` (Verschlüsselung, Endpunkte).

- **Erzeugung:** Beim ersten Start mit gesetzter `FEDIFINANCE_FEDERATION_DOMAIN` legt die Instanz den Schlüssel an (unter Advisory-Lock,
  also auch bei parallel startenden Replikas nur einer). Der Start schlägt fehl, wenn der vorhandene Schlüssel nicht entschlüsselt werden
  kann.
- **Sichere Ablage:** Der private Schlüssel (PKCS#8) liegt **nur verschlüsselt** in der Datenbank: AES-256-GCM, zufällige Nonce, die
  Authentifizierungsdaten binden den Blob an den öffentlichen Schlüssel. Der Schlüssel zur Verschlüsselung (`FEDIFINANCE_FEDERATION_KEY_ENCRYPTION_KEY`
  bzw. `…_FILE`, 64 Hexzeichen, z. B. `openssl rand -hex 32`) ist ein Geheimnis des Deployments (Kubernetes-Secret) und steht nie in der
  Datenbank; ein Datenbank-Dump oder Backup allein reicht also nicht zum Signieren. Er ist Pflicht, sobald die Föderation aktiv ist.
  Geht er verloren, kann die Instanz nicht mehr mit dem alten Schlüssel signieren: dann rotieren ist nicht möglich, die Instanz muss
  ihren Schlüssel neu anlegen (Zeile in `federation_keys` entfernen) und Partner müssen den Actor neu abrufen; deshalb gehört er in dieselbe
  Sicherung wie die übrigen Secrets des Mandanten. Ein abgelöster Schlüssel verliert seinen privaten Teil sofort (die Spalte wird geleert).
- **Veröffentlichung:** `publicKey` im Actor ist der aktive Schlüssel als `Multikey` (`z` + Base58btc von Multicodec `0xed01` + 32 Byte), die
  `id` ist `<actor>#key-<n>`. `retiredKeys` enthält abgelöste Schlüssel, die noch in der Übergangsfrist liegen, jeweils mit `revoked`
  (Zeitpunkt der Ablösung): Signaturen davor bleiben gültig, danach gibt es keine neuen mehr. So bleiben Zustellungen in der Warteschlange und
  Dokumente prüfbar, obwohl Partner den Actor bis zu 24 Stunden cachen. Spezifikation: [vocabulary.md](vocabulary.md).
- **Rotation:** `POST /api/v1/federation/keys/rotate` mit optionalem Body `{"grace_seconds": n}` (Standard 7 Tage, höchstens 30 Tage;
  `400` darüber). In einer Transaktion wird der alte Schlüssel abgelöst und ein neuer erzeugt; es gibt immer genau einen aktiven (Datenbank
  erzwingt das). `grace_seconds: 0` entfernt den alten Schlüssel sofort aus dem Actor – für einen kompromittierten Schlüssel. Danach
  signiert die Instanz mit dem neuen Schlüssel. `GET /api/v1/federation/keys` listet alle Schlüssel (nur öffentliche Teile, mit Status und
  Zeitpunkten). Beides erfordert `federation.manage`; die Rotation steht im Audit-Log (`federation.key_rotated`, Entität `federation_key`).
- **Offen:** automatische Rotation nach Zeitplan und ein Einstieg im UI folgen bei Bedarf. Die Prüfung fremder Schlüssel gegen
  `publicKey`/`retiredKeys` (mit `revoked`) ist mit E05-05 umgesetzt ([Signaturen, Inbox & Outbox](#signaturen-inbox--outbox-e05-05)).
- **Tests:** `backend/crates/infra/tests/federation_keys.rs` (genau ein aktiver Schlüssel, Parallelität, Rotation löscht den privaten
  Teil, Übergangsfrist), `backend/crates/api/tests/federation_keys.rs` (Actor veröffentlicht den Schlüssel, Rotation mit alter und neuer
  Signatur, sofortige Ablösung, Blob nur verschlüsselt und falscher Schlüssel, Berechtigung und Audit) sowie Unit-Tests in
  `fedifinance-federation` (Multikey gegen den did:key-Testvektor, Actor-Prüfung).

## Signaturen, Inbox & Outbox (E05-05)

Jede Anfrage zwischen Instanzen ist nach **RFC 9421** mit Ed25519 signiert. Code: `backend/crates/federation/src/signature.rs`
(Signieren und Prüfen, ohne Webframework, nur `ring`), `backend/crates/infra/src/federation_inbox.rs` (Tabellen `federation_nonces` und
`federation_inbox`, Migration `0006`) und `backend/crates/api/src/federation/inbox.rs` (Endpunkte, Zustell-Client).

### Profil

- **Abgedeckt:** `@method`, `@target-uri` und – bei Anfragen mit Body (und allen Methoden außer `GET`/`HEAD`) – `content-digest`
  (RFC 9530, SHA-256). `Content-Digest` wird gegen den tatsächlich gelesenen Body verglichen; weitere Algorithmen im Header werden ignoriert,
  ein passender `sha-256`-Eintrag ist Pflicht.
- **Genau eine Signatur** mit dem Label `sig` (`Signature-Input` und `Signature` je genau einmal, doppelte Header werden abgelehnt).
  Pflichtparameter in dieser Reihenfolge: `created`, `expires`, `nonce`, `alg="ed25519"`, `keyid`, `tag="fedifinance/1"` (die Reihenfolge entspricht
  der von `httpsig-hyper`; beim Prüfen gilt, wie von RFC 9421 verlangt, die empfangene Reihenfolge). `keyid` hat höchstens 512 Zeichen,
  `nonce` 16–64 Zeichen aus `[A-Za-z0-9_-]` (128 Bit Zufall).
- **Frist:** `expires - created` höchstens 300 s; gültig, wenn `created - 60 s <= jetzt <= expires + 60 s` (60 s Uhrenabweichung).
  Die Fristen werden vor jedem Netzwerkzugriff geprüft, abgelaufene oder zukünftige Signaturen kosten also keinen Schlüsselabruf.
- **Ziel:** `@target-uri` ist beim Empfänger immer `<eigene Origin><Pfad und Query>` (nie der `Host`-Header). Ein an eine andere Instanz,
  einen anderen Pfad, eine andere Query oder Methode gerichtetes Duplikat der Anfrage ist deshalb ungültig.

### Ablauf beim Empfang (`POST /inbox`)

1. Body höchstens 1 MiB (`413`), `Content-Type` `application/activity+json` oder `application/ld+json` (auch mit `profile=…`), sonst `415`.
2. Genau ein `Signature-Input`, `Signature` und `Content-Digest` (sonst `401`; bei `GET`-Anfragen ohne Body ist `Content-Digest` optional); Parameter, Fristen und Aufbau prüfen.
3. `keyid` → Domain und Actor-URL (`fedifinance_federation::keys::owner_of`, nur die kanonische Form `<actor>#key-<n>`); die eigene Domain
   wird abgelehnt.
4. Schlüssel beim Absender finden: Discovery (mit Cache) und `publicKey`/`retiredKeys` des Actors; die `id` des Actors muss der Actor-URL
   entsprechen. Ist der Schlüssel nicht im gecachten Actor, wird **einmal** neu abgerufen (Rotation). Ein abgelöster Schlüssel gilt nur für
   Signaturen mit `created` vor seinem `revoked`.
5. Signatur und `Content-Digest` prüfen.
6. **Replay-Schutz:** erst nach erfolgreicher Prüfung wird `(keyid, nonce)` atomar in `federation_nonces` abgelegt (Aufbewahrung bis
   `expires + 60 s`, danach gelöscht); ein zweites Mal ergibt `401`. Unauthentifizierte Anfragen können die Tabelle also nicht füllen.
7. Die Aktivität muss JSON mit `id`, `type` und `actor` sein; `actor` muss der Actor des Signierenden sein (sonst `403`), die `id` muss auf der
   Origin des Absenders liegen (sonst `400`). Gespeichert wird der unveränderte Body in `federation_inbox` (idempotent über die `id`),
   Antwort `202`. Verarbeitet werden danach nur die Handshake-Aktivitäten ([Partner-Handshake](#partner-handshake-e05-06)) und `Update`
   eines verknüpften Partners ([Stammdaten-Synchronisation](#stammdaten-synchronisation-e05-07)).

Fehler sind RFC-9457-Probleme; Signaturfehler liefern `401` mit `WWW-Authenticate: Signature realm="federation"` und einer allgemeinen Meldung.
Ist der Absender nicht erreichbar, antwortet die Instanz `502`, ohne Einzelheiten zu nennen (Details nur im Log), damit der Endpunkt kein
Orakel für Port-Scans ist.

### Zustellung und Outbox

- `Federation::deliver(inbox_url, activity)` signiert (aktiver Schlüssel, frisches Nonce, 5 Minuten Gültigkeit) und sendet an die Inbox
  einer **anderen** Instanz (`DeliveryError`: `InvalidTarget`, `Key`, `Signature`, `Unreachable`, `Rejected(status)`). `deliver` sendet genau einmal; Wiederholung,
  Warteschlange und Zustellstatus liefert die [Zustellqueue](#zustellqueue-e05-09). Rechnungen und Statusmeldungen laufen seit E05-08 über [`DocumentTransport`](#belegzustellung-e05-08).
- `GET /outbox` ist eine leere `OrderedCollection`: Dokumente gehen nur an ihre Adressaten (deren Inbox), nichts ist öffentlich. Der Endpunkt
  existiert, weil der Actor ihn bekannt gibt.

### Grenzen (bewusst, mit Folge-Issues)

- Eine gültige Signatur **authentifiziert** den Absender, **autorisiert** ihn aber nicht: die Zuordnung zu einem Geschäftspartner ist der
  Handshake ([E05-06](#partner-handshake-e05-06)). Aktivitäten anderer Typen als `Follow`/`Accept`/`Reject`/`Undo` legt jede Instanz mit gültigem
  Schlüssel weiterhin in der Inbox ab (begrenzt durch 1 MiB je Anfrage); `Update` und `Create` werden nur von verknüpften Partnern verarbeitet (E05-07, E05-08).
- Der Abruf des Schlüssels über die `keyid` einer unbekannten Domain ist ein SSRF-/Verstärkungsweg (ein unauthentifizierter Request löst
  bis zu vier ausgehende Abrufe aus, bei unbekanntem Schlüssel doppelt); Adressprüfung, Blocklist und Rate-Limits (E05-10) begrenzen das, siehe [Sicherheit](#sicherheit-e05-10).
- Ein kompromittierter Schlüssel bleibt bei Partnern gültig, solange sie den Actor cachen (bis 24 Stunden); `grace_seconds: 0` der Rotation
  ([Schlüsselverwaltung](#schlüsselverwaltung-e05-04)) verkürzt das auf den Cache.
- Rechnungen und Statusmeldungen (`Create`) verarbeitet seit E05-08 die Belegzustellung ([Abschnitt](#belegzustellung-e05-08)); Wiederholung bei Ausfall: [Zustellqueue](#zustellqueue-e05-09).

### Tests

- `signature.rs`: Unit-Tests für Round-Trip und jede Negativvariante (falsche Signatur, anderes Ziel/Methode, fehlende/falsche/zusätzliche
  Digest-Einträge, abgelaufen, zu lange Gültigkeit, zukünftig, falscher Algorithmus/Tag, doppelte oder fehlende Parameter, ungültiges Nonce,
  Zeichensalat).
- `crates/federation/tests/httpsig_interop.rs`: **Gegenprobe mit `httpsig-hyper`** (Dev-Abhängigkeit): was wir signieren, prüft `httpsig-hyper`,
  und umgekehrt.
- `crates/infra/tests/federation_inbox.rs`: Nonce einmalig, Ablauf, Parallelität, Idempotenz der Inbox.
- `crates/api/tests/federation_inbox.rs`: zwei echte Instanzen über Loopback-HTTP in beide Richtungen; fehlende/doppelte/kaputte Header,
  manipulierter Body, falscher Digest, falsches Ziel, Pfad, Query und Methode, Fristen, Replay, falscher/unbekannter/fremder `keyid`,
  nicht erreichbarer Absender, falscher `actor`/`id`, Content-Type, Größenlimit, Schlüsselrotation (vor/nach der Ablösung, sofortige Ablösung,
  neuer Schlüssel trotz gecachtem Actor), Outbox und deaktivierte Föderation.

## Partner-Handshake (E05-06)

Zwei Instanzen tauschen erst dann nicht-öffentliche Daten, wenn sich beide verknüpft haben. Die Verknüpfung ist **je Domain** ein Datensatz
(`federation_links`, Migration `0007`) mit Zustand, Actor-URL und den `id`s der beteiligten `Follow`-Aktivitäten; geändert wird er mit
optimistischer Sperre (`revision`), damit gleichzeitige Änderungen (Benutzer und Aktivität des Partners) nicht überschreiben.

### Zustandsautomat

Die Regeln stehen rein (ohne Datenbank und HTTP) in `fedifinance_federation::handshake` und sind dort vollständig getestet
(`command` für Entscheidungen der Benutzer, `receive` für Aktivitäten des Partners). Zustände:

| Zustand | Bedeutung |
| --- | --- |
| `requested` | diese Instanz hat angefragt und wartet |
| `received` | der Partner hat angefragt; ein Benutzer muss entscheiden (keine Anfrage verknüpft von selbst) |
| `linked` | verknüpft |
| `rejected` | eine Anfrage wurde abgelehnt (von dieser Instanz oder vom Partner) |
| `removed` | eine Verknüpfung oder Anfrage wurde beendet oder zurückgezogen |

`rejected` und `removed` sind Endzustände einer Runde: danach kann jede Seite erneut anfragen.

| Auslöser | von | nach | gesendet |
| --- | --- | --- | --- |
| Anfrage | – / `rejected` / `removed` | `requested` | `Follow` |
| Anfrage, während der Partner schon angefragt hat (gekreuzte Anfragen) | `received` | `linked` | `Accept` des Follow des Partners |
| Annahme | `received` | `linked` | `Accept` |
| Ablehnung | `received` | `rejected` | `Reject` |
| Entfernen / Zurückziehen | `linked`, `requested` | `removed` | `Undo` des eigenen `Follow` (hat die eigene Instanz angefragt), sonst `Reject` des angenommenen `Follow` |
| `Follow` empfangen | – / `rejected` / `removed` | `received` | – (Meldung an Benutzer) |
| `Follow` empfangen, während selbst angefragt (gekreuzt) | `requested` | `linked` | `Accept` |
| `Follow` erneut empfangen | `linked` | `linked` | `Accept` (ohne Meldung) |
| `Accept` empfangen | `requested` | `linked` | – |
| `Reject` empfangen | `requested` / `linked` | `rejected` / `removed` | – |
| `Undo` empfangen | `received` / `linked` | `removed` | – |

Alles andere (z. B. ein `Accept` ohne Anfrage) wird ignoriert und protokolliert. Eine Antwort gilt nur, wenn sie auf die `id` des
gespeicherten `Follow` verweist; veraltete oder wiederholte Nachrichten können so keine neuere Anfrage verändern. Beenden: wer angefragt
hat, nimmt seinen `Follow` mit `Undo` zurück; wer angenommen hat, lehnt ihn nachträglich mit `Reject` ab (wie bei Mastodon).

### Aktivitäten

Format: [vocabulary.md](vocabulary.md) Abschnitt 4 (`activity.schema.json`, Beispiele `follow.json`, `accept-follow.json`, `undo-follow.json`).
`Follow` hat als `object` die Actor-URL des Partners; `Accept`/`Reject` betten den `Follow` des Partners ein, `Undo` den eigenen. Beim
Empfang prüft die Inbox (nach der Signatur, vor dem Speichern): `Follow` muss an den Actor dieser Instanz gehen, die anderen müssen auf einen
`Follow` (`id` oder eingebettet, `type: Follow`) verweisen – sonst `400`. Verarbeitet wird nur eine **neu gespeicherte** Aktivität; ein
wiederholt zugestelltes `Follow` ändert nichts. Schlägt die Verarbeitung mit einem Datenbankfehler fehl, wird die Aktivität wieder vergessen
(`FederationInbox::forget`) und die Anfrage mit `500` beantwortet, damit der Absender erneut zustellt. Die Zuordnung erfolgt über die Domain des
Absenders aus der geprüften Signatur, nie über Angaben im Body.

### Endpunkte (`federation.manage`, Rolle `owner`)

| Endpunkt | Wirkung |
| --- | --- |
| `GET /api/v1/federation/links?state=…` | Verknüpfungen (`domain`, `actor_url`, `state`, `created_at`, `updated_at`), zuletzt geändert zuerst; `state=received` zeigt offene Anfragen |
| `POST /api/v1/federation/links` `{"domain": "f2.com"}` | beim Partner anfragen: Discovery der Domain, speichern, `Follow` zustellen; `201` |
| `POST /api/v1/federation/links/{domain}/accept` | Anfrage annehmen |
| `POST /api/v1/federation/links/{domain}/reject` | Anfrage ablehnen |
| `POST /api/v1/federation/links/{domain}/remove` | Verknüpfung beenden oder eigene Anfrage zurückziehen |

Fehler: `404` ohne Föderation oder (bei Annahme/Ablehnung/Entfernen) ohne Verknüpfung, `409` wenn der Zustand die Aktion nicht erlaubt
(z. B. doppelte Anfrage, Annahme ohne Anfrage des Partners) oder die Verknüpfung gleichzeitig geändert wurde, `422` bei ungültiger oder eigener
Domain, `502` wenn der Partner keine erreichbare FediFinance-Instanz ist oder die Aktivität nicht annimmt. **Eine Änderung wird erst
wirksam, wenn die Aktivität zugestellt ist**: schlägt die Zustellung fehl, wird die Änderung zurückgenommen. Die Antwort auf eine Anfrage des
Partners (`Accept` nach gekreuzter Anfrage) kommt dagegen in die [Zustellqueue](#zustellqueue-e05-09), wenn der Partner nicht erreichbar ist: die Verknüpfung
besteht dann bei uns, die Antwort wird wiederholt.

### Benachrichtigung und Protokoll

Jede Änderung durch den Partner erzeugt eine Benachrichtigung (E04-14) für die Rolle `owner` mit Verweis `federation_link` und der Domain
als `entity_id`: `federation.link_requested`, `federation.link_linked`, `federation.link_rejected`, `federation.link_ended`,
`federation.link_withdrawn` (Texte in der UI mit der Domain, [frontend.md](frontend.md)). Jede Änderung (auch die der eigenen Benutzer) steht im
Audit-Log als `federation.link_<zustand>` mit `federation_link` und Domain; bei Aktivitäten des Partners ist dessen Actor-URL der Akteur.
Partner per Domain hinzufügen hat seit E04-04 eine Oberfläche ([unten](#partner-per-domain-hinzufügen-e04-04)); Anfragen annehmen oder ablehnen, Verknüpfungen beenden und Anfragen stellen geht seit E05-14 im Tab *Verknüpfungen* unter `/partners` ([Frontend](frontend.md#stammdaten-e04-12-e04-13)); die Berechtigung `federation.manage` wird im UI und im Backend geprüft.

### Tests

- `crates/federation/src/handshake.rs`: alle Übergänge, gekreuzte Anfragen, veraltete und fremde `id`s, ignorierte Nachrichten.
- `crates/infra/tests/federation_links.rs`: Anlegen, Revision, gleichzeitige Änderung (genau ein Gewinner), Liste, Löschen, Zustandsprüfung der Datenbank.
- `crates/api/tests/federation_partners.rs`: zwei echte Instanzen über Loopback-HTTP: Anfrage → Annahme → Entfernen von beiden Seiten, Ablehnung und
  Rückzug, gekreuzte Anfragen, Fremder ohne Wirkung, fehlerhafte Aktivitäten (`400`), nicht zustellbare Änderung wird zurückgenommen, Rechte, Eingaben,
  Benachrichtigungen und Audit-Log.

## Stammdaten-Synchronisation (E05-07)

Verknüpfte Partner ([Partner-Handshake](#partner-handshake-e05-06)) halten die Stammdaten des anderen aktuell: Beim Verknüpfen werden sie
abgerufen, jede Änderung geht per `Update` hinaus. Umgesetzt in `crates/api/src/federation/sync.rs`, gespeichert in `federation_partner_profiles`
(Migration `0008`, `fedifinance_infra::federation_profiles`).

### Was gesendet wird

An Partner geht ausschließlich `CompanyData::shared_with(Audience::Partner)` (E04-06): Name und Rechtsform immer, alles andere nur, wenn es für
„Partner“ oder „öffentlich“ freigegeben ist (Standard: privat). Steuerprofil, Darstellung und private Felder verlassen die Instanz nie. Der Inhalt
ist immer ein **vollständiger Schnappschuss** des `ff:Company`-Objekts (wie der Actor, ohne Schlüssel), kein Diff.

### Ablauf

- **Initialer Abruf:** Wird eine Verknüpfung `linked` (Annahme, gekreuzte Anfrage, Handshake-Antwort), ruft jede Seite den Actor des Partners mit einem
  **signierten** `GET /actor` ab (gleiche RFC-9421-Signatur wie bei Zustellungen). Der Actor liefert signierten Anfragen eines verknüpften Partners
  die Partner-Sicht, allen anderen die öffentliche ([Discovery](#discovery-e05-03)). Schlägt der Abruf fehl, bleibt die Verknüpfung bestehen und
  der Fehler wird protokolliert; `POST /api/v1/federation/links/{domain}/sync` wiederholt ihn.
- **Updates:** Speichert ein Benutzer das Unternehmen (`PUT /api/v1/company`) oder importiert es, stellt die Instanz allen verknüpften Partnern eine
  signierte `Update`-Aktivität mit dem Schnappschuss zu (im Hintergrund, die Antwort des API-Aufrufs wartet nicht darauf; Beispiel:
  [`update-company.json`](ns/v1/examples/update-company.json)). Beim Empfang prüft `POST /inbox` nach der Signaturprüfung: Absender verknüpft
  (sonst `403`), `object` ist der `ff:Company` des Absenders (sonst `400`), die Daten bestehen die Prüfung des Actors samt Grenzen
  (Texte höchstens 1000 Zeichen, Listen höchstens 100 Einträge, sonst `400`).
- **Lesen:** `GET /api/v1/federation/links/{domain}/company` (`masterdata.read`) liefert die gespeicherten Daten des Partners mit Version, Quelle
  (`update` oder `fetch`) und Zeitpunkt; ohne Daten `404`.
- **Von Hand:** `POST /api/v1/federation/links/{domain}/sync` (`federation.manage`) ruft die Daten des Partners ab und stellt die eigenen zu.

### Konfliktregeln

Der Eigentümer der Daten ist ihr einziger Schreiber, empfangene Stammdaten werden nie bearbeitet oder gemischt. Daher genügen einfache Regeln:

1. Ein `Update` ersetzt die gespeicherten Daten nur, wenn seine `version` (Stammdatenversion des Absenders, E04-05) **größer** ist. Doppelt oder in
   falscher Reihenfolge zugestellte Updates ändern nichts (idempotent).
2. Ein Schnappschuss ersetzt vollständig; Felder, die der Partner nicht mehr freigibt, verschwinden auch hier.
3. Ein **Abruf** gilt in jedem Fall (Zustand des Partners jetzt) und repariert verlorene Updates oder einen zurückgesetzten Versionszähler.
   Ein Update mit niedrigerer Version wird bewusst ignoriert; hat der Partner seine Datenbank zurückgesetzt, hilft `…/sync` auf der empfangenden Seite.
4. Daten eines Partners bleiben nur, solange die Verknüpfung `linked` ist; beim Beenden, Ablehnen oder Zurückziehen werden sie gelöscht
   (Datensparsamkeit; die Datenbank erzwingt es zusätzlich beim Speichern).

Jedes Speichern steht im Audit-Log als `federation.partner_company_stored` (`federation_partner_profile`, Domain, Version, Quelle).

### Grenzen (bewusst, mit Folge-Issues)

- Ein nicht zustellbares `Update` kommt in die [Zustellqueue](#zustellqueue-e05-09) und wird wiederholt; ein verspätetes `Update` schadet nicht (höhere `version` gewinnt).
  `POST …/sync` bleibt synchron.
- Die Partner-Stammdaten werden seit E04-04 in den Geschäftspartner übernommen ([Partner per Domain hinzufügen](#partner-per-domain-hinzufügen-e04-04)); die gespeicherte Partner-Sicht zeigt seit E05-14 die Detailansicht einer Verknüpfung (`…/company`, Abgleich über `…/sync`).
- Abruf und Zustellung gehen nur an verknüpfte Partner und sind durch den SSRF-Schutz von E05-10 gehärtet ([Sicherheit](#sicherheit-e05-10)).

### Tests

- `crates/federation/src/actor.rs`: Prüfung eingebetteter Stammdaten, Grenzen, Beispiel `update-company.json`.
- `crates/infra/tests/federation_profiles.rs`: Versionsregel, erzwungenes Speichern, Speichern nur bei `linked`, Löschen.
- `crates/api/tests/federation_sync.rs`: zwei echte Instanzen über Loopback-HTTP: Abruf in beide Richtungen beim Verknüpfen, Partner-Sicht nur für
  verknüpfte Partner, Änderung kommt an, Konfliktregeln (alte/doppelte/fremde Updates), Löschen beim Beenden, Reparatur per `…/sync`.

## Belegzustellung (E05-08)

Rechnungen (`ff:Invoice`) gehen an einen **verknüpften** Partner und entstehen dort als **Entwurf**; der Partner meldet den Stand mit
`ff:InvoiceStatus` zurück. Die Regeln für die Objekte stehen rein (ohne Framework) in `fedifinance_federation::document`, der Ablauf in
`api/src/federation/documents.rs`, der Weg zum Partner hinter der Schnittstelle `DocumentTransport` in `api/src/federation/transport.rs`.

### Transport-Schnittstelle

`DocumentTransport` (objektsicher) kennt vier Aufgaben: `name`, `send_invoice`, `send_status` und `fetch_attachment` (Anhang einer
empfangenen Rechnung holen, mit Größenlimit). Der Dienst arbeitet nur gegen diese Schnittstelle; `ActivityPubTransport` ist die Umsetzung für
die Föderation (Discovery des Partners, signiertes `Create` an dessen Inbox, signierter `GET` für Anhänge). Weitere Kanäle (Peppol, E18-02;
E-Mail/Download, E05-11, bewusst außerhalb des Traits, siehe [Fallback](#e-mail-download-fallback-e05-11)) werden ergänzt bzw. später dahinter eingeordnet; Tests ersetzen das Netz durch eine eigene Implementierung.
`TransportError` (`Unreachable`, `Rejected`, `Invalid`) wird zu `502 Bad Gateway`.

### Ablauf

1. **Senden** (`POST /api/v1/federation/documents`, `documents.release`): Body `partner_domain`, `invoice` (die Felder der Rechnung ohne `id`, `type`,
   `attributedTo`, `to`, `published`, `attachment`, die die Instanz selbst setzt) und `attachments` (`role` `pdf`/`xml`/`other`, `media_type`, Inhalt als
   Base64, 1 bis 10 Stück je höchstens 10 MiB, mindestens ein PDF). Der Partner muss `linked` sein (sonst `409`). Die Instanz berechnet
   SHA-256 und Größe jedes Anhangs, prüft die Rechnung wie der Empfänger sie prüfen wird (`422` bei Fehlern), legt die Anhänge im Bucket `data` ab
   (`documents/outgoing/<id>/<n>`), speichert die Rechnung (`federation_documents`, Zustand `pending`) und stellt sie zu. Danach steht sie auf
   `delivered` (`201`); ist der Partner nicht erreichbar, bleibt sie `pending` mit dem Fehler (`delivery_error`, Antwort `202`), und die [Zustellqueue](#zustellqueue-e05-09)
   wiederholt die Zustellung; gibt sie auf, steht die Rechnung auf `failed`.
2. **Empfangen** (`POST /inbox`, `Create` mit `Invoice`): nur von verknüpften Partnern (sonst `403`), Objekt und Absender werden vor dem Speichern
   geprüft (`400`). Der Empfänger ruft jeden Anhang mit **signierter** Anfrage von der Origin des Absenders ab und vergleicht Größe und SHA-256.
   Stimmt alles, entsteht ein **Entwurf** (`incoming`, Zustand `draft`, Anhänge unter `documents/incoming/<id>/<n>`); nichts wird gebucht oder bezahlt, bevor ein
   Benutzer es tut. Der Eigentümer wird benachrichtigt (`federation.invoice_received`). Ist ein Anhang nicht erreichbar, antwortet die Inbox mit
   `502` und vergisst die Aktivität, damit der Absender erneut zustellen kann. Stimmt eine Prüfsumme nicht, wird die Rechnung **abgelehnt**
   (Zustand `rejected`, keine Dateien, Benachrichtigung `federation.invoice_refused`) und dem Absender mit Grund als `rejected` gemeldet.
   Fehlt der Dateispeicher, antwortet die Inbox mit `503`, ohne die Aktivität zu speichern.
3. **Anhänge ausliefern** (`GET /invoices/{id}`, `GET /invoices/{id}/attachments/{n}`): nur an den **Adressaten**, mit signierter Anfrage
   (`Cache-Control: private, no-store`). Ohne Signatur `401`; für jede andere Instanz (auch verknüpfte) und für empfangene Belege `404`,
   damit niemand erfährt, ob ein Beleg existiert. Die URLs der Anhänge müssen auf der Origin des Absenders liegen (SSRF-Schutz).
4. **Status melden**: Beim Eingang meldet die Instanz automatisch `received`. Danach meldet der Benutzer
   (`POST /api/v1/federation/documents/{id}/status`, `documents.write`) `in_process`, `under_query`, `conditionally_accepted`, `accepted`, `rejected`
   oder `paid`. `received` von Hand ist `422`; `under_query`, `conditionally_accepted` und `rejected` brauchen einen `reason`, `paid` ein `paymentDate`.
   Auf `rejected` und `paid` (Endzustände) folgt nichts mehr (`409`), ebenso nicht auf einen Beleg, den die Instanz selbst gesendet hat. Eine von
   Hand gemeldete Änderung wird erst gespeichert, wenn der Partner sie angenommen hat (sonst `502`, nichts ändert sich).
5. **Status empfangen** (`Create` mit `InvoiceStatus`): nur vom Empfänger der Rechnung (sonst `403`, unbekannte Rechnung `404`). Jede Status-`id` wird einmal
   gespeichert; sie wird zum aktuellen Stand, wenn ihr `published` später liegt als der aktuelle Stand und dieser nicht `rejected`/`paid` ist
   (verspätete Meldungen überschreiben nichts). Benachrichtigung `federation.invoice_status`.

Lesen: `GET /api/v1/federation/documents` (Filter `direction`), `…/{id}` (Rechnung als JSON, Dateien mit Prüfsumme, alle Statusmeldungen),
`…/{id}/files/{n}` (Download mit `Content-Disposition: attachment`, `nosniff`); Berechtigung `documents.read`.

### Speicherung

Tabellen `federation_documents`, `federation_document_files` und `federation_document_statuses` (Migration `0009`); die Dateien liegen im Bucket `data`
unter `documents/` ([storage.md](storage.md)). Belege bleiben, wenn die Verknüpfung endet (Geschäftsunterlagen, keine Kaskade). Audit-Aktionen
`federation.invoice_sent`, `federation.invoice_received`, `federation.invoice_refused`, `federation.invoice_status_sent`,
`federation.invoice_status_received` (`federation_document`).

### Grenzen (bewusst, mit Folge-Issues)

- Eine nicht zustellbare Rechnung oder automatische `received`-Meldung wiederholt die [Zustellqueue](#zustellqueue-e05-09); bis dahin bleibt die Meldung mit
  `delivered = false` gespeichert. Eine von Hand gesendete Statusmeldung (`POST …/{id}/status`) wird nicht gequeued: sie scheitert mit `502` und hinterlässt nichts.
- Der Entwurf ist ein Beleg in der Föderation; die Übernahme in die Buchhaltung (Eingangsrechnung, Prüfung, Buchung) kommt mit E07/E08, die Übernahme der
  Rechnung aus dem Rechnungseditor mit E07. Bis dahin liefert die API Rechnungsfelder frei und prüft sie nach `docs/vocabulary.md`.
- Das Ablegen im GoBD-Archiv (Bucket `archive`, Aufbewahrung) übernimmt E10; `documents/` ist noch nicht Teil des Offsite-Backups (E12).
- SSRF-Schutz, Rate-Limits und Blocklist: umgesetzt mit E05-10 ([Sicherheit](#sicherheit-e05-10)); Anhänge werden nur von der Origin eines verknüpften Partners geholt.

### Tests

- `crates/federation/src/document.rs`: Prüfregeln (Beispiele aus `docs/ns/v1/examples`, Absender, Adressat, Origin, Anhänge, Zustandsautomat).
- `crates/infra/tests/federation_documents.rs`: Speichern, Idempotenz, Statusregeln.
- `crates/api/tests/federation_documents.rs`: zwei bzw. drei echte Instanzen über Loopback-HTTP mit RustFS: Rechnung kommt als Entwurf an, Statusfluss
  bis `paid`, Auslieferung nur an den Adressaten, falsche Prüfsumme, nicht verknüpfter Partner, ungültige Anfragen, ausgefallene Inbox.

## Zustellqueue (E05-09)

Was diese Instanz an einen Partner sendet, geht bei dessen Ausfall nicht verloren. Rechnungen, Statusmeldungen, `Update`s der Stammdaten und die Antworten
(`Accept`/`Reject`) auf Verknüpfungsanfragen laufen über `Federation::deliver_reliably` (`api/src/federation/deliveries.rs`): ein Versuch sofort (kein
Zusatzaufwand bei erreichbarem Partner), bei Fehlschlag **Job der Art `federation.deliver`** in der Postgres-Job-Queue (`jobs`, E01) mit dem Auftrag als Payload
(`purpose`: `invoice`, `invoice_status`, `company_update`, `handshake`). Der Worker (`server.rs`, `Federation::register_delivery`) wiederholt.

- **Retry und Backoff:** Standard 14 Wiederholungen, erste nach 30 s, dann verdoppelt bis höchstens 6 h (zusammen rund 27 Stunden; `DeliveryPolicy`). Der
  Backoff steht je Job (Spalten `backoff_base_secs`/`backoff_max_secs`, Migration `0010`), weil die Queue sonst eine globale Richtlinie hat. Jeder Versuch
  signiert neu (frisches Nonce und `created`).
- **Idempotenz:** Ein Auftrag wird einmal eingereiht (Idempotenzschlüssel `federation.deliver:invoice:<Beleg>`, `…:status:<Meldung>`, `…:activity:<id>`). Die
  Aktivität behält ihre `id` über alle Versuche; der Empfänger speichert eine Aktivität einmal (`federation_inbox`), eine Rechnung einmal je Objekt-`id` und
  eine Statusmeldung einmal je `id`. Kommt die Zustellung doppelt an (Antwort verloren, Worker nach Annahme gestorben), ändert sich dort nichts. Ein einmal
  `delivered` gesetzter Beleg wird nie zurückgesetzt.
- **Dead-Letter:** Nach der letzten Wiederholung bleibt der Job `failed` (in der API `dead`). Eine Rechnung steht dann auf `failed` (mit Fehler), die Rolle
  `owner` erhält eine Benachrichtigung (`federation.delivery_failed`, `federation_delivery`), das Audit-Log `federation.delivery_failed`. `POST
  /api/v1/federation/deliveries/{id}/retry` gibt einem toten Auftrag eine neue Runde (`409`, wenn er nicht tot ist; die Rechnung steht wieder auf
  `pending`; Audit `federation.delivery_retried`). Stirbt ein Worker mitten im letzten Versuch, markiert die Queue den Job nach dem Sichtbarkeits-Timeout
  als `failed`, ohne den Handler zu rufen: Beleg und Benachrichtigung ziehen dann nicht nach, der Auftrag ist aber im Monitoring sichtbar und der Retry setzt
  den Beleg zurück.
- **Monitoring:** `GET /api/v1/federation/deliveries` (`federation.manage`; `state` = `queued`, `running`, `delivered`, `dead`; `page`, `per_page`) listet die
  Aufträge, die nicht gleich geklappt haben (neueste zuerst: Zweck, Partner, Beleg, Versuche, nächster Versuch, letzter Fehler), und zählt sie je Zustand
  (`counts.dead` ist die Zahl, die man beobachtet). Jeder fehlgeschlagene Versuch steht im Log (`federation: delivery failed`).
- **Nicht gequeued:** der Handshake, den ein Benutzer auslöst (Anfrage, Entscheidung, Beenden), und von Hand gemeldete Statusmeldungen: sie antworten sofort
  (`502`) und bleiben wirkungslos, damit der Benutzer den Stand kennt. `POST …/sync` ruft den Partner ebenfalls direkt.
- **Antwort beim Senden:** `POST /api/v1/federation/documents` antwortet `201` bei Zustellung, `202` (Zustand `pending`), wenn die Zustellung später folgt.

### Tests

`api/tests/federation_documents.rs` (Ausfalltest `an_invoice_survives_the_outage_of_the_partner`: Partner aus, Rechnung gesendet, Wiederholungen scheitern,
Partner wieder an, Retry, genau ein Entwurf beim Partner; `a_delivery_that_is_given_up_is_a_dead_letter`: Dead-Letter, Benachrichtigung, Monitoring, Retry-Fehlerfälle;
`a_repeated_delivery_changes_nothing_at_the_partner`) und `infra/tests/jobs.rs` (Backoff je Job, `list`/`counts`/`requeue`). Die Tests nutzen eine Richtlinie
ohne Wartezeit und lassen den Worker mit `run_once` laufen.

### Grenzen (bewusst, mit Folge-Issues)

- Rate-Limit je Partner und Schutz vor internen Zielen kommen mit E05-10; ein blockierter oder gedrosselter Partner lässt Aufträge wie jeden Zustellfehler im Backoff laufen. Bei vielen Aufträgen für einen toten Partner läuft jeder Auftrag einzeln
  in sein Timeout; ein Circuit-Breaker je Partner ist nicht umgesetzt.
- Eine Warnung bei vielen toten Aufträgen (Alerting) kommt mit dem Monitoring in E12/E17; bis dahin zeigt `counts.dead` den Stand.

## Sicherheit (E05-10)

Jede Föderationsinstanz nimmt Anfragen von beliebigen Servern an und ruft Adressen ab, die Fremde nennen (`keyid`, Actor-Links, Anhang-URLs).
E05-10 schützt beides. Die Regeln ohne Webframework stehen in `fedifinance_federation::security` und `Domain::check_public`, die
Durchsetzung in `backend/crates/api/src/federation/guard.rs` (`Guard`), `…/discovery.rs`, `…/inbox.rs` und `…/links.rs`.

**Strenger Modus** ist jeder Betrieb ohne `FEDIFINANCE_FEDERATION_ALLOW_INSECURE_HTTP` (Produktion). Der unsichere Entwicklungsmodus
lockert nur die Adress- und Namensprüfung (Loopback für die Testumgebung), nie Blocklist, Rate-Limits oder Größenlimits.

### SSRF-Schutz

- **Domainnamen** (`Domain::check_public`): im strengen Modus sind IP-Literale, Namen ohne Punkt und reservierte Namen/Endungen
  (`localhost`, `local`, `internal`, `home`, `lan`, `test`, `example`, `invalid`, `onion`, `arpa` u. a., sowie `example.com/net/org`) als Domain
  und als Ziel einer Zustellung abgelehnt (Discovery: abgelehnt, Zustellung: `InvalidTarget`).
- **Ziel-URLs der Zustellung** werden wie Domains geparst (`target_domain`): Userinfo (`user@host`), IPv6-Literale und Backslash-Tricks scheitern, bevor ein Schlüssel geladen oder signiert wird.
- **Auflösung (DNS-Rebinding):** der ausgehende `HttpClient` (`HttpClient::public_only`, `api/src/auth/http.rs`) filtert die aufgelösten Adressen
  im Resolver auf öffentliche (`security::is_public_ip`: kein Loopback, Link-Local/Metadata `169.254.0.0/16`, private Netze, CGNAT, ULA,
  Dokumentations-, Multicast-, unspezifizierte Adressen; IPv4-mapped, NAT64 und 6to4 werden auf die enthaltene IPv4-Adresse geprüft). Verbunden wird nur
  zu gefilterten Adressen; bleibt keine übrig, scheitert der Abruf. Eine Namensprüfung allein reicht also nicht, ein Name, der auf `127.0.0.1`
  zeigt, wird trotzdem nicht erreicht. Weiterleitungen werden weiter nicht verfolgt.
- Der Client für OIDC/Rauthy/PDFCraft (interne Dienste) bleibt unverändert; nur der Föderationsclient ist `public_only`.

### Blocklist

- Tabelle `federation_blocks` (Migration `0011`, `fedifinance_infra::federation_blocks`): Domain (klein geschrieben), Grund, Ersteller, Zeitpunkt.
- Ein Eintrag sperrt die Domain, **alle Ports** dieses Hosts und alle **Unterdomänen** (`block_candidates`: Domain, Host ohne Port, Elternsuffixe;
  IP-Literale haben keine Elternsuffixe).
- Verwaltung mit `federation.manage` und Audit-Log (`federation.domain_blocked`/`federation.domain_unblocked`): `GET /api/v1/federation/blocks`,
  `POST /api/v1/federation/blocks` (`{domain, reason?}`, `201`; doppelt `409`; ungültige Domain, die eigene Domain oder ein Grund über 500 Zeichen `422`),
  `DELETE /api/v1/federation/blocks/{domain}` (`204`, unbekannt `404`).
- Geprüft wird **vor jedem Abruf**: eingehend nach dem Auslesen der `keyid` (vor jedem Discovery-Abruf, Antwort `403`), bei Discovery auch bei
  Cache-Treffern, ausgehend vor Schlüssel und Signatur (Zustellfehler `Blocked`, Handshake `409`).

### Rate-Limits

- Token-Bucket je Schlüssel im Speicher (`RateLimiter`, höchstens 1024 Schlüssel, älteste fallen heraus); bei Überschreitung `429 Too Many Requests`
  mit `Retry-After` (mindestens 1 s; Problem-Details, `ApiError::too_many_requests`).
- Standardwerte (`Limits`, je Minute): eingehend 120 je absendender Domain, ausgehend 120 je Zieldomain, Discovery 10 je Domain und 300 insgesamt.
- Das **eingehende** Limit wird erst nach **geprüfter Signatur** verbraucht: wer eine fremde Domain nur nennt, verbraucht deren Budget nicht und
  unsignierte Anfragen kosten höchstens die Signaturprüfung (die `Signature`-Header sind auf 2048 Bytes begrenzt).
- Ausgehende Ablehnungen sind für die Zustellqueue gewöhnliche Fehler (Retry mit Backoff bis zum Dead-Letter, E05-09).
- Die Zähler gelten je Replica (kein gemeinsamer Zustand); bei mehreren Replicas liegt das effektive Limit entsprechend höher.
  Konfigurierbar sind die Werte noch nicht (Code-Konstanten, `Federation::with_limits` für Tests).

### Größenlimits

| Grenze | Wert |
| --- | --- |
| Inbox-Body | 1 MiB (`413`) |
| `Signature`/`Signature-Input`-Header | 2048 Bytes je Header |
| Discovery-Dokument (NodeInfo, WebFinger, Actor) | 256 KiB |
| Antwort beim Zustellen | 64 KiB |
| Anhang | 10 MiB, höchstens 10 Anhänge, **insgesamt 25 MiB** je Beleg |

### Domain-Verifikation

Es gibt keinen eigenen Besitznachweis (z. B. Challenge-Datei); die Domain eines Absenders gilt nur, wenn alle folgenden Prüfungen halten:
die `keyid` gehört zu einem Actor auf **derselben Origin** wie die behauptete Domain und der Actor nennt den Schlüssel (`keys::owner_of`, Discovery);
NodeInfo, WebFinger und Actor liegen auf der Origin der angefragten Domain und nennen sich gegenseitig (E05-03); Anhang-URLs liegen auf der Origin des
Absenders (E05-08); die Domain ist im strengen Modus öffentlich (`check_public`); der Schlüssel verifiziert die Signatur (E05-05). Ein Server kann damit
weder eine fremde Domain ausgeben noch auf interne Adressen zeigen.

### Tests

`backend/crates/api/tests/federation_security.rs` (Blocklist in beide Richtungen, Host-Block für alle Ports, Rate-Limit nur für den Absender,
Zustell- und Discovery-Limits, zu große Anfragen, kein Zugriff auf interne Adressen, Berechtigung und Audit der Blocklist-Endpunkte), dazu Unit-Tests in
`fedifinance_federation::{security,domain,document,signature}`, `api/src/auth/http.rs` (Resolver gegen 127.0.0.1, `localhost`, `::1`,
`::ffff:127.0.0.1`, `169.254.169.254`, `10.0.0.1`) und `infra/tests/federation_blocks.rs`.

### Grenzen

- Rate-Limits sind je Replica und nicht konfigurierbar; ein gemeinsamer Zähler (Valkey/Postgres) und Konfiguration kommen bei Bedarf mit E12.
- Kein automatisches Sperren bei Missbrauch (nur manuelle Blocklist); Alerting folgt mit E12/E17.
- Eine Sicherheitsprüfung durch Dritte (Pentest) steht noch aus.

## E-Mail/Download-Fallback (E05-11)

Partner ohne FediFinance erhalten die Rechnung per E-Mail mit **Download-Links**. Der Weg ist bewusst kein `DocumentTransport`
(der Transport ist je Partner-`Domain` aufgebaut); E18-02 kann ihn später dahinter einordnen. Code: `api/src/federation/fallback.rs`,
`api/src/mail.rs` (`Mailer`, `SmtpMailer`), `infra/src/fallback.rs`, Migration `0012`.

### Ablauf

1. `POST /api/v1/federation/fallback` (`documents.release`): Empfänger (E-Mail, Name), Rechnungsdaten (Nummer, Datum, Währung, Betrag, Sprache `de|en`,
   Gültigkeit `valid_days` 1–90, Standard 30) und 1–10 Anhänge (Rolle `pdf|xml|other`, mindestens ein PDF, je 10 MiB, zusammen 25 MiB; Base64).
   Die Dateien liegen im Bucket `data` unter `documents/fallback/<id>/<n>`.
2. Die Instanz erzeugt einen zufälligen Token (32 Byte, Base64url) und speichert nur dessen SHA-256. Die Mail (reiner Text, nur Links, keine
   Anhänge, keine Remote-Inhalte, **kein Tracking-Pixel**) enthält `https://<Domain>/downloads/<Token>/<n>`.
3. `GET /downloads/{token}/{position}` ist öffentlich (außerhalb von `/api/v1`, ohne Anmeldung). Unbekannte, abgelaufene, ersetzte oder noch nicht
   versendete Token antworten einheitlich `404`. Die Antwort hat `Content-Disposition: attachment`, `nosniff`, CSP `sandbox`, `no-store` und
   `Referrer-Policy: no-referrer`. Gespeichert wird nur der Zeitpunkt des ersten Abrufs, keine IP-Adresse.
4. `POST /api/v1/federation/fallback/{id}/resend` erneuert Token und Frist (der alte Link wird ungültig). Scheitert der Versand (`502`), bleibt der Stand
   `failed` und kann erneut versendet werden; eine automatische Wiederholung gibt es nicht.
5. `GET /api/v1/federation/fallback`, `…/{id}`, `…/{id}/files/{n}` (`documents.read`) zeigen Zustellungen und Dateien.

### Einladungshinweis je Mandant

Die Mail enthält am Ende optional den Hinweis „Rechnungen direkt empfangen mit FediFinance“ mit einem Link auf das Projekt (ohne Parameter). Er ist
je Mandant abschaltbar: `GET`/`PUT /api/v1/federation/fallback/settings` (`invite_hint`, Standard `true`; Ändern: `settings.manage`, Audit
`federation.fallback_settings_changed`). Beim erneuten Versand gilt die aktuelle Einstellung.

### Kennzahl: Anteil föderierter Zustellungen

`GET /api/v1/federation/delivery-share?since=<RFC 3339>` liefert `federated` (ausgehende ActivityPub-Rechnungen im Stand `delivered`), `fallback`
(per E-Mail versendet), `total` und `federated_share` (`null` ohne Zustellungen).

### Konfiguration und Datenschutz

SMTP ist optional: `FEDIFINANCE_SMTP_HOST` schaltet den Weg frei (ohne Angabe antwortet `POST /fallback` mit `503`); Einzelheiten in
[backend.md](backend.md#konfiguration). Absendername ist die Firma, `Reply-To` die Firmen-E-Mail. Das Audit-Log
(`federation.fallback_created`, `…_resent`) enthält nie die E-Mail-Adresse des Empfängers. Die Daten bleiben auf den Aufbewahrungsfristen der Rechnung.

### Grenzen (bewusst, mit Folge-Issues)

- Keine Oberfläche im Frontend (folgt mit E07); die API ist vollständig.
- Das Helm-Chart leitet `/downloads/*` noch nicht öffentlich weiter (es routet bisher keine Föderationspfade, E12).
- Keine automatische Wiederholung fehlgeschlagener Mails und keine Bounce-Auswertung.
- Peppol als weiterer Kanal: E18.

### Tests

`api/tests/federation_fallback.rs` (Versand, Download, Header, abgelaufene/ersetzte Links, Hinweis an/aus, Kennzahl, Validierung, Berechtigungen,
fehlgeschlagener Versand) mit einem aufzeichnenden Mailer; Unit-Tests in `fallback.rs`, `mail.rs` und `common/src/config.rs`.

## Partner per Domain hinzufügen (E04-04)

`POST /api/v1/partners/federated` mit `{"domain": "f1.com", "customer": true, "supplier": false}` (mindestens eine Rolle; Rechte `masterdata.write` **und** `federation.manage`, weil der Partner um eine Verknüpfung gebeten wird; `404` ohne `FEDIFINANCE_FEDERATION_DOMAIN`). Der Ablauf (`api/src/federation/partners.rs`):

1. Die Domain wird geprüft (nicht die eigene, kein bereits hinzugefügter Partner → `409`) und per [Discovery](#discovery-e05-03) aufgelöst; ein nicht erreichbarer oder fremder Host gibt `502`, es wird nichts gespeichert. Die Daten des öffentlichen Actors müssen als Partner gültig sein (sonst `502`).
2. Die Verknüpfung wird angefragt ([Handshake](#partner-handshake-e05-06)); eine bereits eingegangene Anfrage des Partners wird dabei angenommen, eine bestehende oder offene Verknüpfung bleibt unverändert. Ist sie schon `linked`, nutzt der Partner die gespeicherte Partner-Sicht, sonst die öffentliche.
3. Der Partner wird mit `source = federated` und `federation_domain` als Stammdatum gespeichert (Versionierung wie bei allen Partnern); die Antwort (`201`) enthält `partner` und `link` (Zustand der Verknüpfung).

Bei jedem Speichern der Partner-Sicht (Abruf beim Verknüpfen, `Update`, `POST …/sync`, [Stammdaten-Synchronisation](#stammdaten-synchronisation-e05-07)) wird der Partner aktualisiert: der Name immer, Anschrift, E-Mail, Telefon und USt-IdNr. nur, wenn der Partner sie freigibt; alles, was nur diese Instanz kennt (Nummer, Notizen, Zahlungsbedingungen, Ansprechpartner …), bleibt. Die Änderung steht mit der Actor-URL des Partners als Autor in der Historie; schlägt sie fehl, wird nur geloggt. `source` und `federation_domain` setzt ausschließlich der Server: `POST`/`PUT /api/v1/partners` ignorieren sie bzw. übernehmen den gespeicherten Wert. `GET /api/v1/partners?source=federated` listet nur diese Partner (ältere Versionen ohne `source` gelten als lokal).

UI: Tab *Föderiert* auf `/partners` mit der Karte *Partner per Domain hinzufügen* (Domain, Kunde/Lieferant; zeigt danach den Zustand der Verknüpfung), Spalte *Quelle* in allen Partnerlisten und ein Hinweis im Partnerformular. Tests: `api/tests/federation_partner_add.rs` (zwei echte Instanzen), `infra/tests/masterdata.rs` (Eigenschaftsfilter), `FederatedPartnerForm.test.tsx`.

## Föderations-Testumgebung (E05-12)

Ein Compose-Stack in `deploy/federation/` startet drei echte FediFinance-Instanzen, die sich über HTTP gegenseitig erreichen. Er ist getrennt vom
Entwicklungsstack (`deploy/dev/`, eigenes Compose-Projekt `fedifinance-federation`, eigene Ports) und dient den End-to-End-Tests der Föderation; E05-13
(Demo-Szenario Unternehmensgruppe, [unten](#demo-szenario-unternehmensgruppe-e05-13)) baut darauf auf.

| Baustein | Aufgabe |
| --- | --- |
| `f1`, `f2`, `f3` | API-Image aus `backend/Dockerfile`; Domains `f1:8080`, `f2:8080`, `f3:8080` (Namen im Docker-Netz), Host-Ports `18081`–`18083`; je eigene Datenbank, eigener Bucket (`fedi-f1` …) und eigener Schlüssel-Verschlüsselungsschlüssel |
| `postgres` | eine Instanz mit drei Datenbanken (`postgres-init.sql`) |
| `s3`, `s3-init` | ein RustFS mit drei Buckets, bereitgestellt mit `deploy/rustfs/provision-tenant.sh` |
| `idp` | Stand-in für Rauthy (`idp.mjs`): erzeugt beim Start einen ES256-Schlüssel, liefert `GET /jwks` und stellt mit `POST /token?roles=owner` Test-Token aus; alle Instanzen prüfen Token gegen dieses JWKS (`FEDIFINANCE_AUTH_JWKS_URL`) |

Die Instanzen laufen mit `FEDIFINANCE_FEDERATION_ALLOW_INSECURE_HTTP=true` (Klartext-HTTP und interne Namen sind nur dafür erlaubt, siehe
[Sicherheit](#sicherheit-e05-10)); sonst ist die Konfiguration die der Produktion.

Befehle (Repository-Wurzel):

- `make dev-federation` baut das Image (mit `FEDERATION_NO_BUILD=1` wird ein vorhandenes `fedifinance-api:federation-test` verwendet) und startet den Stack;
- `make dev-check-federation` führt `deploy/federation/e2e.test.mjs` aus (`node --test`, keine Abhängigkeiten außer Node ≥ 20);
  mit `FEDERATION_SKIP_OUTAGE=1` entfällt der Ausfalltest, die Ports lassen sich mit `FEDERATION_F1_PORT`, `FEDERATION_F2_PORT`, `FEDERATION_F3_PORT` und `FEDERATION_IDP_PORT` ändern;
- `make dev-federation-down` stoppt den Stack und löscht die Volumes.

Szenarien des Tests: Schutz von API und Inbox (ohne Token `401`, unsignierte Aktivität abgewiesen); Discovery (öffentlicher Actor ohne private Felder, WebFinger,
NodeInfo); Handshake `f1`↔`f2` und `f2`↔`f3` (Anfrage, Annahme) mit Stammdatenabgleich der Partneransicht; `f3` lehnt `f1` ab und eine Rechnung an einen nicht
verbundenen Partner wird abgewiesen; Rechnung `f1`→`f2` mit PDF und XML (Entwurf beim Empfänger, Byte-Vergleich, Statusmeldungen `received`, `under_query`, `paid`);
Rechnung `f2`→`f3`, die `f1` nicht sieht; Stammdatenänderung erreicht nur verbundene Partner; Ausfalltest (`f2` gestoppt: Versand antwortet `202` mit
`pending`, nach dem Neustart wird über den Backoff zugestellt, rund 30 Sekunden).

CI: Der Job `federation-e2e` in `.github/workflows/ci.yml` baut das Image mit Buildx und Cache, startet den Stack, führt den Test aus, gibt bei Fehlern die
Container-Logs aus und räumt immer auf. Der Job `dev-environment` validiert zusätzlich die Compose-Datei und die Syntax der `.mjs`-Dateien.

### Grenzen

- Der Stand-in-IdP ersetzt Rauthy nur für die Tokenprüfung; Login, Rollenpflege und Rauthy-Konfiguration prüfen `make dev-check-idp` und `api/tests/rauthy.rs`.
- Kein TLS und keine echten Domains: die Prüfungen des strengen Modus (öffentliche Adressen, DNS-Rebinding) decken die Tests in `api/tests/federation_security.rs` ab.
- Der Stack ist ein Test- und Demo-Werkzeug, keine Produktionsvorlage (Zugangsdaten und Schlüssel sind Testwerte).

## Zweite lokale Instanz zum Ausprobieren im UI

Mit `make dev` + `make run` läuft nur **eine** Instanz (Domain `localhost:8080`); eine zweite Firma zum Verknüpfen gibt es dort nicht. Für Tests von Hand
(Verknüpfungen, Partner per Domain, Stammdatenabgleich) startet eine zweite Instanz „partner“ neben der ersten, mit demselben Rauthy und denselben Dev-Benutzern:

| | Instanz 1 | Instanz 2 („partner“) |
| --- | --- | --- |
| API | `make run`, `localhost:8080` | `make run-partner`, `localhost:8090` |
| Föderations-Domain (das trägst du im UI ein) | `localhost:8080` | **`localhost:8090`** |
| UI | `cd frontend && npm run dev`, <http://localhost:5173> | `cd frontend && npm run dev:partner`, <http://localhost:5174> |
| Datenbank / Buckets | `fedifinance` / `fedifinance`, `fedifinance-archive` | `fedifinance_partner` / `fedifinance-partner`, `fedifinance-partner-archive` |

Ablauf (jeweils in einem eigenen Terminal):

1. `make dev` (einmalig, wie immer) und danach einmalig `make dev-partner` (`deploy/dev/init-partner.sh`, idempotent): legt Datenbank und Buckets der zweiten Instanz an und erlaubt `http://localhost:5174` als Redirect-URI des Rauthy-Clients `fedifinance-app`.
2. `make migrate` (nach jedem Update nötig; sonst scheitert `make run` mit „relation … does not exist“), dann `make run` und `make run-partner` (das zweite migriert die eigene Datenbank selbst), dazu `npm run dev` und `npm run dev:partner`.
3. **Beide Firmen einrichten**, sonst antwortet ihr `/actor` mit 404 („the company is not configured“) und die Anfrage scheitert mit „Zustellung fehlgeschlagen“: in jedem UI als `owner@dev.localhost` (Passwort `dev-password-1234`) unter *Mehr → Unternehmen* mindestens Name, Straße, PLZ, Ort und Land (`DE`) eintragen und speichern (oder den Einrichtungsassistenten `/setup` durchlaufen). Am besten zwei Browserprofile oder ein Inkognitofenster verwenden, damit die Anmeldungen sich nicht überschreiben.
4. In Instanz 1 (`:5173`) unter *Partner → Verknüpfungen* im Formular „Anfrage an eine Domain“ **`localhost:8090`** eingeben (nur Domain, ohne `http://`) und senden. Alternativ in *Föderiert* „Partner per Domain hinzufügen“.
5. In Instanz 2 (`:5174`) erscheint unter *Verknüpfungen* die offene Anfrage (Tab-Beschriftung „(1 offen)“, Glockenmenü): annehmen. Beide Seiten stehen dann auf *Verknüpft* und gleichen die Stammdaten ab. Umgekehrt geht es genauso mit der Domain `localhost:8080`.

Die Domain enthält den Port, weil die Instanzen auf `localhost` mit `FEDIFINANCE_FEDERATION_ALLOW_INSECURE_HTTP=true` laufen (nur dafür sind Klartext-HTTP und `localhost` erlaubt, siehe [Sicherheit](#sicherheit-e05-10)). Mit `make dev-reset` werden auch Datenbank und Buckets der zweiten Instanz gelöscht (es sind Volumes des Dev-Stacks). Die Instanzen teilen sich Rauthy, Mailpit und RustFS, aber nicht die Daten. Vollständig automatisch ohne UI laufen die Föderations-Tests im [Testumgebungs-Stack](#föderations-testumgebung-e05-12) (`make dev-check-federation`).

## Demo-Szenario Unternehmensgruppe (E05-13)

Der Kern-USP ohne fremde Partner: eine Holding und zwei Tochtergesellschaften betreiben je eine eigene Instanz und führen den Beleg- und Datenaustausch
einer Unternehmensgruppe vor. Das Szenario läuft auf der [Föderations-Testumgebung](#föderations-testumgebung-e05-12) (`f1` = *Muster Holding GmbH*,
`f2` = *Muster Vertrieb GmbH*, `f3` = *Muster Produktion GmbH*) und eignet sich für Demos und Pilotkunden
([market.md](market.md#6-positionierungsvorschlag)).

**Ein Befehl:** `make dev-demo` (Docker und Node ≥ 20; `FEDERATION_NO_BUILD=1` verwendet ein vorhandenes `fedifinance-api:federation-test`). Der Befehl setzt den
Stack zurück (`down -v`), startet ihn frisch und führt `deploy/federation/demo.mjs` aus (keine Abhängigkeiten, nur die API der Instanzen). Das Skript
erzählt den Ablauf auf der Konsole und bricht mit Exit-Code 1 ab, sobald ein Schritt nicht wie beschrieben funktioniert; es läuft deshalb auch im CI-Job
`federation-e2e` (nach dem E2E-Test). Danach laufen die Instanzen weiter (Ports `18081`–`18083`, Token über `POST http://127.0.0.1:18090/token?roles=owner`),
sodass sich jede Instanz mit `curl` oder dem Frontend ansehen lässt; `make dev-federation-down` räumt auf.

Ablauf:

| Schritt | Was passiert | Was gezeigt wird |
| --- | --- | --- |
| 0 | Warten auf die Instanzen, Token holen; Abbruch, wenn die Instanzen Daten eines früheren Laufs enthalten | – |
| 1 | Je Instanz Unternehmensstammdaten (`PUT /api/v1/company`) und Artikel (`POST /api/v1/articles`: Konzernumlage, Vertriebsleistung, Fertigungsteil, Lohnfertigung) | Sichtbarkeit je Feld: öffentlich nur Name und Anschrift, E-Mail/USt-IdNr./Geschäftsführung nur für verbundene Partner, Telefon privat |
| 2 | Holding → Vertrieb, Holding → Produktion, Vertrieb → Produktion: `POST /api/v1/partners/federated` (nur die Domain), Annahme durch die Gegenseite; danach tragen die Töchter die Holding bzw. den Schwesterbetrieb ebenfalls als Partner ein | Partner per Domain, Handshake, Stammdatenabgleich (Partneransicht mit E-Mail, ohne Telefon) |
| 3 | Vier Rechnungen mit PDF und XML (`POST /api/v1/federation/documents`): Holding → Vertrieb und Holding → Produktion (Konzernumlage), Produktion → Vertrieb (Teile und Lohnfertigung), Vertrieb → Holding (Vertriebsleistung) | gegenseitige Rechnungen, signierte Zustellung, Beträge als Dezimal-Strings |
| 4 | Jede Rechnung liegt beim Empfänger als **Entwurf** (Eingangsrechnung), der Aussteller sieht die automatische Empfangsbestätigung `received` | Eingangsrechnung als Entwurf, Empfangsbestätigung |
| 5 | Der Empfänger meldet `ff:InvoiceStatus` zurück: `in_process` → `accepted` → `paid` (mit Datum, Betrag, Verwendungszweck); bei der Teile-Rechnung zuerst eine Rückfrage `under_query` (ohne Begründung `422`); die Vertriebsrechnung bleibt `accepted` (offen) | Statusmeldungen, Zahlungsbestätigung, ein offener Posten |
| 6 | Übersicht je Instanz (Ausgang/Eingang mit Zustand und Status) und der Statusverlauf der Rückfrage-Rechnung; das Skript prüft die Endzustände | Ergebnis |

Die Rechnungsdaten sind Beispieldaten (Beträge in Cent gerechnet, 19 % USt). **PDF und XML sind Platzhalter:** das Skript erzeugt ein kleines gültiges
PDF und ein minimales XML selbst, im Betrieb kommen beide von PDFCraft ([pdfcraft.md](pdfcraft.md)); das Szenario zeigt den Transport, nicht die Belegerzeugung.
Die Domains (`f1:8080` …) sind die Namen im Docker-Netz, die Firmennamen stehen nur in den Stammdaten.

Grenzen: Die Rechnungen sind noch nicht gebucht (Buchhaltung folgt ab E06/E07); aus dem Entwurf wird später die Eingangsrechnung. Ein Lauf braucht einen frischen Stack
(deshalb setzt `make dev-demo` zurück); wer `node deploy/federation/demo.mjs` selbst startet, muss vorher `make dev-federation-down` und `make dev-federation` ausführen.

## Eigenes Vokabular (JSON-LD)

Eigener Context `https://fedifinance.org/ns/v1` (Domain vorläufig, [decisions.md](decisions.md) Nr. 9). Die vollständige, offene
Spezifikation mit JSON-Schemas steht in [vocabulary.md](vocabulary.md) (E05-02); hier nur die Übersicht:

| Objekt | Zweck |
| --- | --- |
| `ff:Company` | Stammdaten (erweitert `Organization`) |
| `ff:Invoice` | Rechnung mit Positionen, Steuer, Zahlungsinformationen, Anhang/Link zum PDF (+ ZUGFeRD/XRechnung) |
| `ff:InvoiceStatus` | Empfangsbestätigung, Ablehnung, Zahlungsbestätigung |
| `ff:CreditNote`, `ff:Reminder`, `ff:Quote`, `ff:Order` | weitere Belegtypen (später) |

Das Vokabular ist versioniert (Pfad der Context-URL, `ns/v1`) und dokumentiert, damit auch Dritte kompatibel implementieren können.
Dateien: `docs/ns/v1/` (Context, Schemas, Beispiele).

## Bibliothek und Signaturstandard (ADR, E05-01)

**Status:** entschieden am 15.12.2026 (Spike E05-01). **Entscheidung: Eigenbau auf dem vorhandenen Backend-Stack, HTTP Message Signatures nach RFC 9421 mit Ed25519; die Bibliothek `activitypub_federation` wird nicht verwendet.**

### Kontext

FediFinance-Instanzen tauschen Stammdaten und Belege nur untereinander aus (Organisationen, kein soziales Netzwerk). Gebraucht werden
WebFinger, NodeInfo, Actor-Dokument, Inbox/Outbox, signierte Zustellung und ein eigenes Vokabular (`ff:*`); Zustellung, Retry und
Dead-Letter laufen über die Postgres-Job-Queue (E01, E05-09), nicht über eine Bibliothek. Die Wahl bindet über Lizenz, Abhängigkeitsbaum und
Signaturformat alle Folgetickets E05-03 bis E05-10.

### Optionen und Spike-Ergebnis

Geprüft am 15.12.2026 mit einem Wegwerf-Crate, das nur die Bibliothek einbindet, und `cargo deny check` mit der `backend/deny.toml` des Repositorys
(Reproduktion unten).

| Option | Ergebnis |
| --- | --- |
| **A. `activitypub_federation`** 0.6.6 (Lemmy; 0.7.0-beta.14 mit den gleichen Punkten laut Abhängigkeitsliste) | **verworfen**, siehe unten |
| **B. Eigenbau** auf `axum`, `ring`, `ureq`, `serde_json`, Postgres-Job-Queue | **gewählt** |
| **C. Eigenbau + `httpsig-hyper`** 0.0.27 (MIT, RFC 9421) als Laufzeitabhängigkeit | verworfen als Laufzeitabhängigkeit: Version 0.0.x, bringt eine zweite Krypto-Familie (RustCrypto `p256`, `ed25519-compact`, `sha2` 0.11) neben `ring`. `cargo deny` ist grün; deshalb als **Dev-Abhängigkeit** für Interop-Tests brauchbar (unabhängige Referenzimplementierung, E05-05) |

Gründe gegen A (alle durch `cargo deny` bzw. die Abhängigkeitsliste belegt):

- **Lizenz:** `activitypub_federation` ist AGPL-3.0, ebenso `http-signature-normalization` und `http-signature-normalization-reqwest`; `activitystreams-kinds` ist GPL-3.0.
  `cargo deny check licenses` lehnt alle vier ab (Allowlist: nur permissive Lizenzen und MPL-2.0). Die vorläufige Projektlizenz ist MIT ([decisions.md](decisions.md) Nr. 8);
  die Bibliothek würde diese Entscheidung vorwegnehmen und die Einbindung in Fremdsysteme (E05-02) erschweren.
- **Sicherheit:** die Bibliothek verlangt `rsa` `^0.9`; `cargo deny check advisories` meldet RUSTSEC-2023-0071 (Marvin Attack, Timing-Seitenkanal bei RSA-Schlüsseln).
  Der Fix liegt in `rsa` 0.10, das die Bibliothek nicht zulässt. Aus demselben Grund verwendet das Backend kein `jsonwebtoken` ([backend.md](backend.md#lizenzprüfung-der-abhängigkeiten)).
- **Signaturstandard:** nur Draft-cavage mit RSA-SHA256 (über `http-signature-normalization`), kein RFC 9421.
- **Abhängigkeitsbaum:** zieht `chrono` (das Backend nutzt `time`, [backend.md](backend.md#lizenzprüfung-der-abhängigkeiten)), `reqwest` mit den Webpki-Root-Daten (`webpki-roots`, Lizenz nicht erlaubt;
  das Backend nutzt die Systemzertifikate) und in 0.6.6 `axum` 0.7 neben dem eigenen `axum` 0.8.
- **Passung:** die Bibliothek modelliert soziale Objekte (Lemmy: `Object`/`Actor`-Traits, Kollektionen, Follower). Wir brauchen Organisationen mit Sichtbarkeitsfilter
  (`CompanyData::shared_with`), Belege hinter `DocumentTransport` und eine eigene Queue; der Nutzen gegenüber dem Eigenbau ist klein.

### Entscheidung im Einzelnen

1. **Eigenbau** in einer neuen Crate `fedifinance-federation` (Protokollbausteine ohne Axum: Signatur, WebFinger-/NodeInfo-/Actor-Dokumente, Vokabular-Typen); die HTTP-Routen
   liegen in `fedifinance-api`. Der Zuschnitt im Einzelnen wird in E05-03 festgelegt.
2. **Signaturstandard: RFC 9421** (HTTP Message Signatures) mit **Ed25519** (`alg="ed25519"`), implementiert mit `ring` (wie die JWT-Prüfung, `ring` ist über rustls ohnehin im Baum).
   Festes Profil: abgedeckt werden `@method`, `@target-uri` und bei Anfragen mit Body `content-digest` (RFC 9530, SHA-256); Parameter `keyid`, `created`, `expires`, `nonce`, `tag`.
   Prüfung: Frist aus `created`/`expires`, Nonce-Ablage gegen Replay und Digest-Vergleich (E05-05). Ein Schlüsselpaar je Instanz, `keyid` = Actor-URL mit Fragment `#key-<n>` (`<n>` = laufende Nummer des Schlüssels, bei der Rotation steigt sie; Verwaltung: [Schlüsselverwaltung](#schlüsselverwaltung-e05-04));
   der öffentliche Schlüssel steht im Actor-Dokument (E05-03, E05-04).
3. **Kein Draft-cavage:** Gegenstellen sind FediFinance-Instanzen; Mastodon-Kompatibilität ist kein Ziel (Partner ohne FediFinance: E-Mail/Download E05-11, Peppol E18).
   Mastodon prüft RFC 9421 seit 4.4 (anfangs hinter einem Feature-Flag; Quelle: [docs.joinmastodon.org/spec/security](https://docs.joinmastodon.org/spec/security/)).
   Falls später Draft-cavage nötig wird, lässt es sich hinter derselben Signatur-Schnittstelle nachrüsten: `ring` kann RSA-PKCS#1 signieren und prüfen, ohne das Crate `rsa`.
4. **Kein JSON-LD-Prozessor:** Dokumente sind JSON mit festem, versioniertem Context (E05-02), geprüft über typisierte `serde`-Strukturen bzw. JSON-Schema; fremde Contexts werden abgelehnt
   und nie nachgeladen (kein Remote-Context-Abruf = kein SSRF-Pfad, kleine Angriffsfläche).
5. **Abruf fremder Server:** der vorhandene `ureq`-Client mit rustls/ring und Systemzertifikaten (Timeouts, Größenlimit, keine Redirects, `backend/crates/api/src/auth/http.rs`).
   SSRF-Schutz (Adressprüfung beim Auflösen) und Rate-Limits: E05-10, siehe [Sicherheit](#sicherheit-e05-10).
6. **Neue Abhängigkeiten:** möglichst keine. Für die Structured Fields (RFC 8941) der festen Signature-Teilmenge ist `sfv` (MIT OR Apache-2.0) möglich; jede neue Abhängigkeit muss `cargo deny check` bestehen.

### Folgen und Risiken

- Mehr eigener Code in einem sicherheitskritischen Bereich: E05-05 verlangt Negativtests (falsche Signatur, fehlender/falscher Digest, abgelaufen, Replay, fremder `keyid`);
  `httpsig-hyper` dient als unabhängige Gegenprobe in den Tests (Dev-Abhängigkeit, `cargo deny` bleibt grün).
- Der Eigenbau ist klein und stabil begrenzt (WebFinger, NodeInfo, Actor, eine Signaturart); die Bibliothek hätte dagegen Lizenz, `rsa` und Draft-cavage mitgebracht.
- Überprüfen, wenn sich die Grundlagen ändern: permissive Lizenz **und** RFC 9421 **und** kein `rsa`/`chrono` in `activitypub_federation`, oder Wunsch nach Mastodon-Interop.

### Reproduktion des Spikes

```
cargo init --name spike --vcs none /tmp/spike && cd /tmp/spike
cargo add activitypub_federation@0.6.6 --no-default-features --features axum
cp <repo>/backend/deny.toml . && cargo deny check        # licenses und advisories schlagen fehl
cargo tree -e normal --prefix none | sort -u              # chrono, rsa, webpki-roots, axum 0.7
```

## Sicherheit & Datenschutz

- Stammdaten haben Sichtbarkeitsstufen (öffentlich / nur Partner / nie).
- Belege werden nur an die ausdrücklich adressierte Instanz geliefert (keine öffentliche Timeline).
- Rate Limits, Domain-Blocklist, SSRF-Schutz beim Abruf fremder Server, Größenlimits: umgesetzt mit E05-10, siehe [Sicherheit (E05-10)](#sicherheit-e05-10).
- Die Zustellung ersetzt nicht die rechtlichen Anforderungen an die E-Rechnung: siehe [compliance.md](compliance.md).

## Weitere Transportwege

ActivityPub ist der native Weg zwischen FediFinance-Servern. Für Partner ohne FediFinance sind Brücken vorgesehen:
**Peppol** (optional, [peppol.md](peppol.md), E18) und E-Mail/Download ([E05-11](#e-mail-download-fallback-e05-11), umgesetzt). Das Backend wählt den Kanal je Partner
(ActivityPub → Peppol → E-Mail/Download) über eine gemeinsame Transport-Schnittstelle (`DocumentTransport`); die
Die Belegzustellung (E05-08) ist bereits dahinter umgesetzt ([Abschnitt](#belegzustellung-e05-08)). Peppol-Rechnungsantworten (Invoice Response)
werden auf `ff:InvoiceStatus` abgebildet.

## Offene Punkte

Siehe [decisions.md](decisions.md): Domain des Vokabulars (Nr. 9). Bibliothek und Signaturstandard sind entschieden (siehe oben).
