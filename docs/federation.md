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
- **Freigabe**: Verknüpfung als Beziehung mit Handshake (`Follow`/`Accept` oder eigener Partner-Request); erst nach Annahme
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
| `GET /actor` | `ff:Company` (`application/activity+json`) mit `preferredUsername` = Domain, `inbox` (`/inbox`) und `outbox` (`/outbox`; die Endpunkte kommen mit E05-05) den Stammdaten, `publicKey` (aktiver Schlüssel) und `retiredKeys` (abgelöste Schlüssel in der Übergangsfrist, [Schlüsselverwaltung](#schlüsselverwaltung-e05-04)) |
| `GET /api/v1/federation/keys`, `POST /api/v1/federation/keys/rotate` | Schlüssel auflisten und rotieren (Berechtigung `federation.manage`, Rolle `owner`; nicht öffentlich) |

- **Datenschutz:** Der Actor wird ausschließlich aus `CompanyData::shared_with(Audience::Public)` gebaut (E04-06), also Name und
  Rechtsform immer, alles andere nur, wenn das Unternehmen es für „öffentlich“ freigegeben hat (Standard: privat). Partner-Felder
  erscheinen erst nach dem Handshake (E05-06/E05-07). Steuerprofil und Darstellung werden nie veröffentlicht. `version` ist die
  Stammdatenversion (E04-05), `updated` der Beginn ihrer Gültigkeit. Ohne Unternehmen antwortet `/actor` mit `404`.
- **Caching der eigenen Dokumente:** `Cache-Control: public, max-age=<FEDIFINANCE_FEDERATION_CACHE_SECS>` (Standard 3600 s), dazu
  `ETag` (SHA-256 des Dokuments) und `304` bei `If-None-Match`.
- **Discovery-Client** (`federation::Discovery`, `resolve`/`refresh`): zu einer Domain wie `f1.com` fragt er NodeInfo (muss
  FediFinance mit ActivityPub sein), WebFinger (`subject` muss der angefragte `acct:`-URI sein) und den Actor ab und prüft diesen
  (`Actor::validate`: fester Context, `id` = abgerufene URL, Typ, Pflichtfelder, `inbox`/`outbox` auf derselben Origin). Alle
  Links (NodeInfo, Actor) müssen auf der **Origin der angefragten Domain** liegen; Weiterleitungen werden nicht verfolgt, Antworten sind
  auf 256 KiB begrenzt, der Timeout beträgt 5 s. So kann ein Server weder den Actor eines anderen ausgeben noch den Client auf
  beliebige Adressen schicken. IP-Adressen sind als Domain nur im unsicheren Entwicklungsmodus zugelassen. Weiterer SSRF-Schutz
  (Adressbereiche beim Auflösen, Rate-Limits, Blocklist) folgt mit E05-10; deshalb gibt es bewusst **keinen** API-Endpunkt, der
  beliebige Domains abruft – der Client wird von E04-04/E05-06 intern genutzt.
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
- **Offen:** automatische Rotation nach Zeitplan und ein Einstieg im UI folgen bei Bedarf; die Prüfung fremder Schlüssel gegen
  `publicKey`/`retiredKeys` (mit Cache-Ablauf und `revoked`) kommt mit E05-05.
- **Tests:** `backend/crates/infra/tests/federation_keys.rs` (genau ein aktiver Schlüssel, Parallelität, Rotation löscht den privaten
  Teil, Übergangsfrist), `backend/crates/api/tests/federation_keys.rs` (Actor veröffentlicht den Schlüssel, Rotation mit alter und neuer
  Signatur, sofortige Ablösung, Blob nur verschlüsselt und falscher Schlüssel, Berechtigung und Audit) sowie Unit-Tests in
  `fedifinance-federation` (Multikey gegen den did:key-Testvektor, Actor-Prüfung).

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
   SSRF-Schutz (Adressprüfung beim Auflösen) und Rate-Limits kommen in E05-10.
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
- Rate Limits, Domain-Blocklist, SSRF-Schutz beim Abruf fremder Server, Größenlimits.
- Die Zustellung ersetzt nicht die rechtlichen Anforderungen an die E-Rechnung: siehe [compliance.md](compliance.md).

## Weitere Transportwege

ActivityPub ist der native Weg zwischen FediFinance-Servern. Für Partner ohne FediFinance sind Brücken vorgesehen:
**Peppol** (optional, [peppol.md](peppol.md), E18) und E-Mail/Download (E05-11). Das Backend wählt den Kanal je Partner
(ActivityPub → Peppol → E-Mail/Download) über eine gemeinsame Transport-Schnittstelle (`DocumentTransport`); die
Belegzustellung (E05-08) wird bereits dahinter implementiert. Peppol-Rechnungsantworten (Invoice Response)
werden auf `ff:InvoiceStatus` abgebildet.

## Offene Punkte

Siehe [decisions.md](decisions.md): Domain des Vokabulars (Nr. 9). Bibliothek und Signaturstandard sind entschieden (siehe oben).
