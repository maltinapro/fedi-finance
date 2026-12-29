---
title: Buchen, Journal und Buchungsregeln
description: Wie Sie in FediFinance buchen, was das Journal zeigt und wie Buchungsregeln Konten vorschlagen – geprüft, nachvollziehbar und unveränderbar.
slug: postings
counterpart: postings
order: 3
updated: 2026-12-29
legal: true
review: true
---

Dieses Kapitel erklärt, wie Sie unter **Buchhaltung** im Reiter **Journal** buchen und wie die **Regeln** funktionieren, die Konten vorschlagen. Jeder Abschnitt beginnt mit einer kurzen Erklärung in einfachen Worten; danach folgen die fachlichen Einzelheiten und die Rechtsgrundlage (HGB = Handelsgesetzbuch, AO = Abgabenordnung, EStG = Einkommensteuergesetz, UStG = Umsatzsteuergesetz).

## Das Journal {#journal}

> **In einfachen Worten:** Das Journal ist das Buch, in dem alle Buchungen der Reihe nach stehen. Jede bekommt eine fortlaufende Nummer und bleibt für immer so, wie sie ist.

**Im Detail.** Das Journal zeigt die Buchungen eines Geschäftsjahres, die neueste zuerst: Nummer, Buchungsdatum, Belegnummer, Text und Geschäftspartner, alle Zeilen mit Soll und Haben und den Gesamtbetrag. Passte beim Buchen eine Regel, steht dabei, ob wie von der Regel vorgeschlagen oder abweichend gebucht wurde.

Die Nummer zählt je Geschäftsjahr ab 1 ohne Lücken. Vor der ersten Buchung müssen die Unternehmensdaten (Mehr, Unternehmen) eingerichtet sein, weil Geschäftsjahr und Währung daraus kommen. Lesen darf, wer die Berechtigung zum Lesen der Buchhaltung hat; buchen nur, wer die Berechtigung zum Buchen hat (Rollen Inhaber und Buchhaltung).

**Rechtsgrundlage:** § 238 Abs. 1 HGB (ein sachverständiger Dritter muss die Geschäftsvorfälle verfolgen können), § 239 Abs. 2 HGB und § 146 Abs. 1 AO (vollständig, richtig, zeitgerecht, geordnet).

## Feld: Geschäftsjahr und Periode {#fiscal-year}

> **In einfachen Worten:** Ein Geschäftsjahr sind zwölf Monate, die nicht am 1. Januar beginnen müssen. Jeder Monat davon ist eine Periode. Hier wählen Sie, welchen Zeitraum das Journal zeigt.

**Im Detail.**

- Der Beginn des Geschäftsjahres steht in den Unternehmensdaten. Ein Geschäftsjahr heißt nach dem Kalenderjahr, in dem es beginnt: Beginnt es im April, gehört der 31. März 2026 zum Geschäftsjahr 2025, Periode 12.
- Periode 1 ist der erste Monat des Geschäftsjahres, Periode 12 der letzte.
- FediFinance bestimmt Jahr und Periode selbst aus dem Buchungsdatum.
- Nach der ersten Buchung lassen sich Beginn des Geschäftsjahres und Währung nicht mehr ändern, sonst lägen alte Buchungen in anderen Perioden oder hätten eine andere Währung.

**Rechtsgrundlage:** § 240 Abs. 2 HGB (Geschäftsjahr höchstens zwölf Monate), § 4a EStG (Gewinnermittlung nach dem Wirtschaftsjahr).

## Feld: Buchungsdatum {#booking-date}

> **In einfachen Worten:** Der Tag, an dem der Geschäftsvorfall gebucht werden soll, meist das Datum auf dem Beleg oder auf dem Kontoauszug. Er entscheidet, in welchem Jahr und Monat die Buchung landet.

**Im Detail.** Vorausgefüllt ist heute. Buchen Sie zeitnah; Kasseneinnahmen und -ausgaben gehören täglich festgehalten. Zusätzlich speichert FediFinance, wer wann gebucht hat.

**Rechtsgrundlage:** § 146 Abs. 1 AO (zeitgerecht; Kasse täglich), § 252 Abs. 1 Nr. 5 HGB (Aufwendungen und Erträge im Jahr ihrer Entstehung).

## Feld: Belegnummer {#voucher-number}

> **In einfachen Worten:** Die Nummer des Papiers oder der Datei, die beweist, was passiert ist, zum Beispiel die Rechnungsnummer des Lieferanten. Keine Buchung ohne Beleg.

**Im Detail.** Pflichtfeld mit höchstens 64 Zeichen. Über die Belegnummer findet eine Prüfung von der Buchung zum Beleg. Den Beleg selbst bewahren Sie auf; die Ablage in FediFinance kommt mit dem Dokumentenarchiv.

**Rechtsgrundlage:** § 238 Abs. 1 HGB, § 257 HGB und § 147 AO (Aufbewahrung der Buchungsbelege), GoBD (Belegprinzip).

## Feld: Geschäftspartner {#counterparty}

> **In einfachen Worten:** Wer bezahlt hat oder bezahlt wurde, zum Beispiel „Telekom Deutschland GmbH“. Freiwillig, hilft aber den Regeln, die richtigen Konten vorzuschlagen.

**Im Detail.** Freitext mit höchstens 200 Zeichen. Tragen Sie nur ein, was für die Buchung nötig ist (Datensparsamkeit, Art. 5 Abs. 1 Buchstabe c DSGVO).

**Rechtsgrundlage:** § 239 Abs. 2 HGB (vollständige und richtige Aufzeichnung).

## Feld: Buchungstext {#booking-text}

> **In einfachen Worten:** Ein kurzer Satz, was das war, zum Beispiel „Mobilfunk März“. Auch in zehn Jahren soll man ihn verstehen.

**Im Detail.** Pflichtfeld mit höchstens 200 Zeichen. Die Regeln vergleichen die Wörter aus Text und Geschäftspartner; Zahlen, Monatsnamen, Rechtsformen und Füllwörter zählen dabei nicht.

**Rechtsgrundlage:** § 238 Abs. 1 HGB (nachvollziehbar für sachverständige Dritte).

## Buchungszeilen: Soll gleich Haben {#balanced-entries}

> **In einfachen Worten:** Jede Buchung hat mindestens zwei Zeilen, eine im Soll und eine im Haben. Beide Seiten müssen zusammen gleich viel ergeben, sonst lässt sich nicht buchen.

**Im Detail.** Mit **Zeile hinzufügen** buchen Sie mehrere Konten in einer Buchung (höchstens 100 Zeilen); eine überzählige Zeile nehmen Sie mit **Entfernen** wieder heraus, auch wenn noch Fehler angezeigt werden. Beispiel (SKR 03): Büromaterial für 119 € vom Bankkonto bezahlt:

| Konto                          | Seite | Betrag |
| ------------------------------ | ----- | ------ |
| 4930 Bürobedarf                | Soll  | 100,00 |
| 1576 Abziehbare Vorsteuer 19 % | Soll  | 19,00  |
| 1200 Bank                      | Haben | 119,00 |

Unter den Zeilen sehen Sie laufend Soll, Haben und die Differenz. Ein Konto darf nicht auf beiden Seiten stehen. Die Umsatzsteuer berechnet FediFinance noch nicht selbst; Sie tragen die Steuerzeile ein. Dass Soll und Haben gleich sind, prüft auch die Datenbank selbst.

**Rechtsgrundlage:** § 242 Abs. 3 HGB (Jahresabschluss aus Bilanz und GuV), § 239 Abs. 2 HGB (richtige Aufzeichnung), § 15 UStG (Vorsteuerabzug).

## Feld: Konto einer Zeile {#posting-account}

> **In einfachen Worten:** Die Schublade, in die dieser Betrag gehört.

**Im Detail.** Klicken Sie in das Feld und tippen Sie den Anfang der Nummer oder einen Teil des Namens, zum Beispiel „4210“ oder „miete“; mehrere Wörter grenzen weiter ein („vorsteuer 19“). Wählen Sie das Konto mit der Maus oder mit den Pfeiltasten und der Eingabetaste. Eine Suche ohne Auswahl leert das Feld, damit kein falsches Konto gebucht wird. Zur Auswahl stehen alle aktiven Konten des Kontenplans (siehe [Kontenplan](topic:chart-of-accounts)). Fehlt ein Konto, legen Sie es zuerst an.

**Rechtsgrundlage:** § 238 Abs. 1 HGB, § 145 Abs. 1 AO (Übersicht für sachverständige Dritte).

## Feld: Soll oder Haben {#posting-side}

> **In einfachen Worten:** Soll ist die linke, Haben die rechte Seite eines Kontos. Bei Ausgaben steht das Aufwandskonto im Soll und das Bankkonto im Haben.

**Im Detail.** Ob ein Konto im Soll oder Haben zunimmt, hängt von der Kontoart ab (siehe [Doppelte Buchführung](topic:double-entry)).

**Rechtsgrundlage:** § 238 Abs. 1 HGB (Grundsätze ordnungsmäßiger Buchführung).

## Feld: Betrag {#posting-amount}

> **In einfachen Worten:** Wie viel Geld diese Zeile betrifft, immer als positive Zahl. Ob es dazukommt oder abgeht, sagen Soll und Haben.

**Im Detail.** Größer als null, höchstens zwei Nachkommastellen, in der Währung des Unternehmens. FediFinance rechnet exakt mit Cent, nicht mit gerundeten Kommazahlen. Fremdwährungen werden noch nicht unterstützt.

**Rechtsgrundlage:** § 244 HGB (Jahresabschluss in Euro), § 239 Abs. 2 HGB.

## Fehler berichtigen {#corrections}

> **In einfachen Worten:** Gebuchtes wird nie überschrieben oder gelöscht. Wenn etwas falsch war, buchen Sie es zurück und dann richtig.

**Im Detail.** Eine gebuchte Buchung lässt sich weder ändern noch löschen; das verhindert auch die Datenbank. Zur Berichtigung buchen Sie dieselben Konten mit vertauschten Seiten (Gegenbuchung) mit Verweis auf den ursprünglichen Beleg und anschließend die richtige Buchung. Eine eigene Storno-Funktion folgt. Das Änderungsprotokoll hält jede Buchung fest.

**Rechtsgrundlage:** § 146 Abs. 4 AO und § 239 Abs. 3 HGB (ursprünglicher Inhalt muss feststellbar bleiben), GoBD.

## Buchungsregeln {#posting-rules}

> **In einfachen Worten:** Eine Regel sagt: „Steht Telekom dabei, dann Konto Telefon an Bank.“ Beim Buchen schlägt FediFinance die Konten vor, Sie entscheiden selbst und buchen.

**Im Detail.** Die Regel-Engine arbeitet fest nach Vorschrift: Gleiche Eingaben und gleiche Regeln ergeben immer dasselbe. Sie verwendet nur **aktive** Regeln, also selbst angelegte oder freigegebene. Sie bucht nie selbst. Passen mehrere Regeln, gewinnt das längste Muster, dann ein Treffer beim Geschäftspartner, dann eine selbst angelegte vor einer gelernten Regel.

An jeder Buchung bleibt gespeichert, welche Regel gepasst hat und ob wie vorgeschlagen gebucht wurde; die Liste zeigt das als „befolgt“ und „abgewichen“. Regeln werden nie gelöscht, sondern **abgeschaltet**, damit alte Buchungen nachvollziehbar bleiben. Alle Schritte stehen im Änderungsprotokoll. FediFinance liefert keine festen Steuerregeln mit, solange sie nicht steuerlich geprüft sind.

**Rechtsgrundlage:** § 145 Abs. 1 AO (Nachvollziehbarkeit), GoBD (Verfahrensdokumentation: Regeln und ihre Freigabe sind dokumentiert).

## Vorschläge aus Ihren Buchungen {#learned-rules}

> **In einfachen Worten:** FediFinance merkt sich, wie Sie buchen, vor allem wenn Sie von einer Regel abweichen. Buchen Sie etwas mehrfach gleich, schlägt es eine neue Regel vor. Sie gilt erst, wenn Sie sie freigeben.

**Im Detail.** Ein einfaches statistisches Modell zählt Wörter und Wortgruppen (bis drei Wörter) aus Geschäftspartner und Buchungstext. Ein Vorschlag entsteht, wenn mindestens **drei** Buchungen mit diesem Muster dieselben Konten haben und das mindestens **80 %** aller Buchungen mit diesem Muster sind. Bei mehreren Zeilen zählen das Soll- und das Habenkonto mit dem größten Betrag. Der Vorschlag zeigt diese Belege („3 von 3 Buchungen“).

- **Freigeben:** Die Regel wird aktiv. Sie ersetzt eine aktive Regel mit demselben Muster, die dann abgeschaltet wird.
- **Ablehnen:** Dieselbe Kombination wird nicht wieder vorgeschlagen.

Gibt es schon eine Regel zum Muster, zählen nur Buchungen seit ihrer Freigabe. Das Modell läuft auf Ihrem Server; keine Daten gehen an fremde Dienste.

**Rechtsgrundlage:** § 146 Abs. 1 AO und § 239 Abs. 2 HGB: Verantwortlich für die richtige Buchung bleibt der Buchende; Vorschläge wirken nie ohne Freigabe.

## Feld: Muster einer Regel {#rule-pattern}

> **In einfachen Worten:** Die Wörter, an denen die Regel eine Buchung erkennt, zum Beispiel „Telekom“.

**Im Detail.** Ein bis fünf Wörter, die in dieser Reihenfolge beim Geschäftspartner oder im Text stehen. Groß- und Kleinschreibung, Satzzeichen, Zahlen, Monatsnamen, Rechtsformen und Füllwörter zählen nicht. Zu jedem Muster gibt es höchstens eine aktive Regel.

**Rechtsgrundlage:** § 145 Abs. 1 AO (nachvollziehbare Regeln).

## Feld: Konten einer Regel {#rule-accounts}

> **In einfachen Worten:** Die beiden Konten, die die Regel vorschlägt: eines für Soll, eines für Haben.

**Im Detail.** Zwei verschiedene aktive Konten; Sie suchen sie wie beim [Konto einer Zeile](topic:posting-account). Zeilen für die Umsatzsteuer fügt eine Regel nicht hinzu.

**Rechtsgrundlage:** § 238 Abs. 1 HGB (ordnungsmäßige Buchführung).

## Rechtsgrundlagen im Überblick {#postings-legal}

> **In einfachen Worten:** Die Vorschriften, auf die sich dieses Kapitel stützt. Diese Einordnung ist noch nicht von einer Steuerberatung geprüft (#45).

| Vorschrift | Inhalt (sinngemäß)                                                   |
| ---------- | -------------------------------------------------------------------- |
| § 238 HGB  | Buchführungspflicht; nachvollziehbar für sachverständige Dritte      |
| § 239 HGB  | Vollständige, richtige, zeitgerechte, geordnete, unveränderte Bücher |
| § 240 HGB  | Inventar; Geschäftsjahr höchstens zwölf Monate                       |
| § 257 HGB  | Aufbewahrung der Unterlagen                                          |
| § 145 AO   | Allgemeine Anforderungen an Buchführung und Aufzeichnungen           |
| § 146 AO   | Ordnungsvorschriften: zeitgerecht, geordnet, unveränderbar           |
| § 147 AO   | Aufbewahrung von Unterlagen                                          |
| § 4a EStG  | Gewinnermittlungszeitraum (Wirtschaftsjahr)                          |
| § 15 UStG  | Vorsteuerabzug                                                       |
