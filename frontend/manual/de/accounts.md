---
title: Konten und Kontenplan
description: Wozu ein Unternehmen Konten braucht, wie der Kontenplan (SKR 03, SKR 04) aufgebaut ist und was Sie in den Feldern eintragen.
slug: accounts
counterpart: accounts
order: 2
updated: 2026-12-18
legal: true
review: true
---

Dieses Kapitel erklärt, wozu ein Unternehmen Konten braucht, wie der Kontenplan in FediFinance aufgebaut ist und was Sie in den Feldern unter **Buchhaltung** eintragen. Jeder Abschnitt beginnt mit einer kurzen Erklärung in einfachen Worten; danach folgen die fachlichen Einzelheiten und die Rechtsgrundlage. Die Paragraphen stammen aus dem deutschen Recht (HGB = Handelsgesetzbuch, AO = Abgabenordnung).

## Wozu braucht man Konten? {#why-accounts}

> **In einfachen Worten:** Ein Konto ist eine Schublade für gleichartige Geldbewegungen: eine für das Bankguthaben, eine für Büromaterial, eine für Ihre Verkaufserlöse. Wer jede Zahlung in die passende Schublade legt, sieht am Jahresende, wo das Geld herkam, wo es hinging und was übrig ist.

**Im Detail.** Wer ein Handelsgewerbe betreibt, muss Bücher führen und darin seine Geschäftsvorfälle und die Lage seines Vermögens ersichtlich machen. Die Buchführung muss so beschaffen sein, dass ein sachverständiger Dritter (zum Beispiel das Finanzamt oder eine Betriebsprüfung) sich in angemessener Zeit einen Überblick verschaffen kann. Das gelingt nur, wenn jeder Vorgang einem Sachkonto zugeordnet ist. Aus den Salden der Konten entstehen am Ende die Bilanz und die Gewinn- und Verlustrechnung (GuV), außerdem die Umsatzsteuer-Voranmeldung.

Ohne Konten gäbe es nur eine Liste von Zahlungen. Mit Konten lassen sich die Fragen beantworten, die Geschäftsführung, Bank und Finanzamt stellen: Wie viel Geld ist auf der Bank? Was schulden uns Kunden? Was haben wir für Miete ausgegeben? Wie hoch ist die Umsatzsteuer, die wir abführen müssen?

**Rechtsgrundlage:**

- § 238 Abs. 1 HGB: Pflicht zur Buchführung; ein sachverständiger Dritter muss sich einen Überblick verschaffen können.
- § 145 Abs. 1 AO: dieselbe Anforderung für die Besteuerung.
- § 140 AO: Wer nach anderen Gesetzen Bücher führen muss, erfüllt diese Pflicht auch für die Steuer.
- § 141 AO: Buchführungspflicht für gewerbliche Unternehmer ab bestimmten Größenmerkmalen.

## Doppelte Buchführung: Soll und Haben {#double-entry}

> **In einfachen Worten:** Jede Buchung berührt immer zwei Konten, und beide Seiten sind gleich hoch. Zahlt ein Kunde eine Rechnung, wächst das Bankkonto, und gleichzeitig sinkt, was der Kunde noch schuldet. So fällt jeder Fehler auf, weil die Summen nicht mehr ausgeglichen sind.

**Im Detail.** Eine Buchung nennt ein Konto im **Soll** (links) und ein Konto im **Haben** (rechts) mit demselben Betrag. Ob ein Konto im Soll oder im Haben zunimmt, hängt von seiner Kontoart ab (siehe [Kontoarten](topic:account-types)):

| Kontoart                     | Zunahme im | Normalsaldo |
| ---------------------------- | ---------- | ----------- |
| Aktiv, Aufwand               | Soll       | Soll        |
| Passiv, Eigenkapital, Ertrag | Haben      | Haben       |

**Beispiel (SKR 03).** Ein Kunde zahlt eine Rechnung über 1.190 € (1.000 € Erlös und 190 € Umsatzsteuer). Bei der Rechnung bucht man _Forderungen aus Lieferungen und Leistungen_ (1400) im Soll mit 1.190 € gegen _Erlöse 19 % Umsatzsteuer_ (8400) im Haben mit 1.000 € und _Umsatzsteuer 19 %_ (1776) im Haben mit 190 €. Bei der Zahlung bucht man _Bank_ (1200) im Soll gegen _Forderungen aus Lieferungen und Leistungen_ (1400) im Haben, jeweils mit 1.190 €.

FediFinance bucht ab dem nächsten Ausbauschritt (E06-02). Dieses Kapitel beschreibt vorerst nur den Kontenplan selbst.

**Rechtsgrundlage:**

- § 239 Abs. 2 HGB und § 146 Abs. 1 AO: Eintragungen müssen vollständig, richtig, zeitgerecht und geordnet erfolgen.
- § 246 Abs. 1 HGB: Der Jahresabschluss muss alle Vermögensgegenstände, Schulden, Aufwendungen und Erträge enthalten.

## Kontenplan und Kontenrahmen (SKR 03, SKR 04) {#chart-of-accounts}

> **In einfachen Worten:** Der Kontenplan ist das Inhaltsverzeichnis Ihrer Buchhaltung: die Liste aller Schubladen mit Nummer und Name. Damit Sie nicht bei null anfangen, gibt es fertige Vorlagen, die Standardkontenrahmen SKR 03 und SKR 04. Steuerberatungen und Buchhaltungsprogramme kennen sie alle.

**Im Detail.** Ein **Kontenrahmen** ist eine allgemeine Vorlage mit Nummernbereichen (Kontenklassen); der **Kontenplan** ist die Auswahl, die ein einzelnes Unternehmen daraus nutzt. In Deutschland sind die DATEV-Standardkontenrahmen verbreitet:

- **SKR 03** ist nach dem Ablauf im Betrieb gegliedert (Prozessgliederung). Klassen unter anderem: 0 Anlage- und Kapitalkonten, 1 Finanz- und Privatkonten, 3 Wareneingang, 4 Betriebliche Aufwendungen, 8 Erlöse, 9 Vortrags- und statistische Konten.
- **SKR 04** folgt dem Aufbau des Jahresabschlusses (Abschlussgliederung). Klassen unter anderem: 0 Anlagevermögen, 1 Umlaufvermögen, 2 Eigenkapital, 3 Fremdkapital, 4 Betriebliche Erträge, 6 Betriebliche Aufwendungen, 9 Vortrags- und statistische Konten.

Die mit FediFinance gelieferten Dateien sind ein **Auszug** der Konten, die ein kleines Unternehmen im Alltag braucht, nicht der vollständige Rahmen. Weitere Konten legen Sie selbst an (siehe [Kontonummer](topic:account-number)). Die Zuordnung der Konten ist noch nicht von einer Steuerberatung geprüft.

**Rechtsgrundlage:** Das Gesetz schreibt keinen bestimmten Kontenrahmen vor. Es verlangt eine geordnete, nachvollziehbare Buchführung (§ 238 Abs. 1 HGB, § 145 Abs. 1 AO). Die Gliederung von Bilanz und GuV regeln § 266 und § 275 HGB; der Kontenplan muss diese Aufstellung ermöglichen.

## Kontoarten {#account-types}

> **In einfachen Worten:** Die Kontoart sagt, _was_ ein Konto abbildet: etwas, das Sie besitzen, etwas, das Sie schulden, das Eigenkapital, Einnahmen oder Ausgaben. Danach richtet sich, wo das Konto im Jahresabschluss erscheint.

**Im Detail.** FediFinance kennt sechs Kontoarten:

### Aktiv (Vermögen) {#type-asset}

> **In einfachen Worten:** Was dem Unternehmen gehört oder zusteht: Bankguthaben, Kasse, Maschinen, offene Kundenrechnungen, abziehbare Vorsteuer.

Erscheint auf der Aktivseite der Bilanz (§ 266 Abs. 2 HGB). Zunahme im Soll.

### Passiv (Verbindlichkeiten) {#type-liability}

> **In einfachen Worten:** Was das Unternehmen anderen schuldet: Bankkredite, offene Lieferantenrechnungen, Umsatzsteuer, die ans Finanzamt geht, Rückstellungen.

Erscheint auf der Passivseite der Bilanz unter Verbindlichkeiten und Rückstellungen (§ 266 Abs. 3 HGB). Zunahme im Haben.

### Eigenkapital {#type-equity}

> **In einfachen Worten:** Der Teil des Vermögens, der den Inhabern gehört: eingezahltes Kapital, Rücklagen und bei Einzelunternehmen auch Privatentnahmen und -einlagen.

Erscheint auf der Passivseite der Bilanz (§ 266 Abs. 3 Buchstabe A HGB). Zunahme im Haben.

### Ertrag {#type-revenue}

> **In einfachen Worten:** Geld, das das Unternehmen verdient: Verkaufserlöse, Zinsen, sonstige Erträge.

Wird in der Gewinn- und Verlustrechnung ausgewiesen (§ 275 HGB). Zunahme im Haben.

### Aufwand {#type-expense}

> **In einfachen Worten:** Geld, das das Unternehmen für den Betrieb ausgibt: Miete, Gehälter, Büromaterial, Wareneinkauf, Abschreibungen.

Wird in der Gewinn- und Verlustrechnung ausgewiesen (§ 275 HGB). Zunahme im Soll.

### Statistisch {#type-statistical}

> **In einfachen Worten:** Ein Hilfskonto für Zahlen, die in keiner Bilanz erscheinen, zum Beispiel Saldenvorträge aus dem Vorjahr. Es gehört nicht zu den Einnahmen oder Ausgaben.

Statistische Konten (Klasse 9) sind weder Teil der Bilanz noch der GuV.

Die Kontoart eines Kontos können Sie nachträglich ändern, solange noch nichts darauf gebucht wurde. Sobald Buchungen existieren (ab E06-02), sperrt FediFinance die Änderung.

## Feld: Kontonummer {#account-number}

> **In einfachen Worten:** Die Nummer ist der Name des Kontos für Computer und Steuerberatung, zum Beispiel 1200 für die Bank. Sie ist eindeutig und lässt sich nach dem Anlegen nicht mehr ändern, damit alte Buchungen immer auf dasselbe Konto zeigen.

**Im Detail.**

- 4 bis 8 Ziffern. Führende Nullen zählen: `0400` ist nicht `400`.
- Die Nummer wird nur einmal vergeben. Gibt es sie schon, meldet FediFinance einen Konflikt.
- Wählen Sie eigene Konten im Nummernbereich der passenden Kontenklasse (siehe [Kontenplan](topic:chart-of-accounts)) und lassen Sie Lücken, damit später Konten dazwischen passen.
- Nach dem Speichern ist die Nummer fest. Wollen Sie eine andere, legen Sie ein neues Konto an und deaktivieren das alte (siehe [Status](topic:account-status)).

**Rechtsgrundlage:** § 239 Abs. 2 HGB, § 146 Abs. 1 AO (geordnete, nachvollziehbare Aufzeichnung); § 146 Abs. 4 AO (ein Eintrag darf nicht so verändert werden, dass der ursprüngliche Inhalt nicht mehr feststellbar ist). Eine nachträglich geänderte Nummer würde genau das bewirken.

## Feld: Name {#account-name}

> **In einfachen Worten:** Der Name sagt in ein paar Worten, was auf das Konto gehört, zum Beispiel „Bürobedarf“ oder „Erlöse 19 % Umsatzsteuer“. Er ist für Menschen da, die in der Buchhaltung lesen.

**Im Detail.**

- Pflichtfeld, 1 bis 200 Zeichen.
- Der Name darf sich ändern; die Nummer bleibt gleich.
- Wählen Sie einen Namen, den auch Ihre Steuerberatung versteht. Bei Konten mit Steuersatz gehört der Satz in den Namen (zum Beispiel „Vorsteuer 19 %“).

**Rechtsgrundlage:** § 145 Abs. 1 AO und § 238 Abs. 1 HGB: Die Buchführung muss für einen sachverständigen Dritten verständlich sein; klare Kontonamen tragen dazu bei.

## Feld: Kontoart {#account-type}

> **In einfachen Worten:** Hier wählen Sie, ob das Konto etwas Besessenes, etwas Geschuldetes, Eigenkapital, eine Einnahme oder eine Ausgabe abbildet. Die Wahl bestimmt, in welchem Teil von Bilanz oder GuV das Konto landet.

**Im Detail.** Pflichtfeld. Die sechs möglichen Werte stehen im Abschnitt [Kontoarten](topic:account-types). Bei Konten aus einem Standardkontenrahmen ist die Kontoart bereits richtig gesetzt. Bei eigenen Konten richtet sie sich danach, in welcher Kontenklasse die Nummer liegt: Eine Nummer der Klasse 4 im SKR 03 ist ein Aufwandskonto, eine der Klasse 8 ein Ertragskonto.

**Rechtsgrundlage:** § 266 und § 275 HGB (Gliederung von Bilanz und GuV).

## Feld: Kontenrahmen {#account-chart}

> **In einfachen Worten:** Hier wählen Sie die Vorlage (SKR 03 oder SKR 04), aus der FediFinance die Standardkonten übernimmt. Lassen Sie das Feld leer, nimmt FediFinance die Vorlage, die in den Unternehmensdaten steht.

**Im Detail.**

- Zur Auswahl stehen SKR 03 und SKR 04. Ist keiner gewählt, gilt der Kontenrahmen aus dem **Steuerprofil** des Unternehmens (Mehr, Unternehmen). Steht auch dort keiner, fordert FediFinance zur Auswahl auf.
- Sie können nur **einen** Kontenrahmen verwenden. Sind schon Konten des anderen Rahmens da, lehnt FediFinance den Import ab, weil gleiche Nummern in SKR 03 und SKR 04 unterschiedliche Dinge bedeuten (die 1200 ist im SKR 03 die Bank, im SKR 04 die Forderungen).
- Bereits angelegte Konten bleiben beim Import unverändert.

Welchen Rahmen Sie nehmen, entscheidet meist die Steuerberatung. Wer neu beginnt und die Buchführung später übergeben will, fragt dort am besten vorab.

**Rechtsgrundlage:** Kein Gesetz schreibt SKR 03 oder SKR 04 vor (siehe [Kontenplan](topic:chart-of-accounts)); nötig ist eine geordnete Buchführung (§ 238 Abs. 1 HGB, § 145 AO).

## Feld: Konto ist aktiv (Status) {#account-status}

> **In einfachen Worten:** Ein Konto wird nie gelöscht, nur ausgeblendet. Wenn Sie ein Konto nicht mehr brauchen, schalten Sie es auf „inaktiv“. Alte Buchungen bleiben dann lesbar.

**Im Detail.**

- Aktive Konten erscheinen in Auswahllisten und im Kontenplan. Inaktive Konten blenden Sie über **Inaktive anzeigen** ein.
- Deaktivieren und Aktivieren lässt sich jederzeit umkehren.
- Einzelne Konten lassen sich nicht löschen, das ist Absicht (siehe [Unveränderbarkeit](topic:accounts-immutability)).

**Rechtsgrundlage:** § 146 Abs. 4 AO und § 239 Abs. 3 HGB: Eintragungen und Aufzeichnungen dürfen nicht so verändert werden, dass der ursprüngliche Inhalt nicht mehr feststellbar ist. Ein gelöschtes Konto würde Buchungen ihre Zuordnung nehmen. § 257 HGB und § 147 AO: Aufbewahrungspflicht für Bücher und Aufzeichnungen.

## Konten importieren {#accounts-import}

> **In einfachen Worten:** Statt jedes Konto von Hand anzulegen, übernehmen Sie mit einem Klick die Standardkonten von SKR 03 oder SKR 04. Sie können den Import gefahrlos wiederholen: Was schon da ist, bleibt, nur Fehlendes kommt dazu. Falsch importiert? Siehe [Kontenplan zurücksetzen](topic:accounts-reset).

**Im Detail.** Auf der Seite **Buchhaltung** startet die Schaltfläche **Kontenrahmen importieren** den Import.

1. Wählen Sie den Kontenrahmen oder lassen Sie das Feld leer (dann gilt das Steuerprofil, siehe [Kontenrahmen](topic:account-chart)).
2. Bestätigen Sie mit **Importieren**.
3. FediFinance meldet, wie viele Konten neu sind und wie viele schon vorhanden waren („104 neu, 0 bereits vorhanden“).

Bereits vorhandene Konten, auch selbst umbenannte, werden **nicht** überschrieben. Der Import ist eine einzige Transaktion: Entweder kommen alle fehlenden Konten dazu oder keines. Der Import wird im Änderungsprotokoll festgehalten.

Wer die Berechtigung zum Buchen nicht hat, sieht den Kontenplan nur zum Lesen und kann nicht importieren.

**Rechtsgrundlage:** § 239 Abs. 2 HGB und § 146 Abs. 1 AO (vollständige, richtige, zeitgerechte und geordnete Aufzeichnung); die Nachvollziehbarkeit der Änderung stützt § 146 Abs. 4 AO.

## Kontenplan zurücksetzen {#accounts-reset}

> **In einfachen Worten:** Haben Sie versehentlich den falschen Kontenrahmen importiert, zum Beispiel SKR 04 statt SKR 03? Solange Sie noch nichts gebucht haben, löschen Sie den ganzen Kontenplan mit einem Klick und importieren den richtigen. Sobald gebucht wurde, geht das nicht mehr.

**Im Detail.** Auf der Seite **Buchhaltung** öffnet die Schaltfläche **Kontenplan zurücksetzen** eine Bestätigung, die nennt, wie viele Konten gelöscht werden.

1. Prüfen Sie die Anzahl und bestätigen Sie mit **Alle Konten löschen**.
2. FediFinance löscht alle Konten, auch selbst angelegte und inaktive, in einer einzigen Transaktion.
3. Importieren Sie danach den gewünschten Kontenrahmen (siehe [Konten importieren](topic:accounts-import)).

Eine Umstellung von SKR 03 auf SKR 04 durch automatisches Umrechnen der Konten gibt es bewusst nicht: Die beiden Rahmen sind nicht Konto für Konto vergleichbar (zum Beispiel liegen Bank und Erlöse in unterschiedlichen Nummernkreisen), eine Zuordnung wäre fehleranfällig. Wer noch nichts gebucht hat, braucht sie auch nicht.

Sobald Buchungen auf Konten vorhanden sind, lehnt FediFinance das Zurücksetzen ab (Hinweis „Konten bereits bebucht“); Konten lassen sich dann nur deaktivieren (siehe [Unveränderbarkeit](topic:accounts-immutability)). Das Zurücksetzen wird im Änderungsprotokoll festgehalten (Anzahl und betroffene Kontenrahmen). Es erfordert die Berechtigung zum Buchen.

**Rechtsgrundlage:** § 146 Abs. 4 AO und § 239 Abs. 3 HGB (keine unkenntlichen Änderungen): Vor der ersten Buchung liegt noch keine Aufzeichnung vor, die verändert würde; danach bleiben Konten erhalten. § 257 HGB und § 147 AO (Aufbewahrung). Diese Einordnung ist noch nicht von einem Steuerberater geprüft (#45).

## Unveränderbarkeit und Löschen (GoBD) {#accounts-immutability}

> **In einfachen Worten:** Buchhaltung ist wie ein Tagebuch in Tinte: Man darf etwas ergänzen und berichtigen, aber nichts spurlos ausradieren. Deshalb löscht FediFinance keine Konten und ändert die Nummer nicht.

**Im Detail.** Die Grundsätze zur ordnungsmäßigen Führung und Aufbewahrung von Büchern in elektronischer Form (GoBD) verlangen, dass Buchungen und ihre Stammdaten nachvollziehbar und unveränderbar sind. In FediFinance gilt für Konten:

- Konten werden nicht gelöscht, nur deaktiviert. Einzige Ausnahme: Solange noch nichts gebucht wurde, lässt sich der gesamte Kontenplan zurücksetzen (siehe [Kontenplan zurücksetzen](topic:accounts-reset)).
- Nummer und Herkunft (Standardkontenrahmen oder selbst angelegt) sind nach dem Anlegen fest.
- Name, Kontoart und Status lassen sich ändern. Änderungen stehen im Änderungsprotokoll.
- Fehler in Buchungen berichtigen Sie später mit Stornobuchungen, nicht durch Überschreiben.

**Rechtsgrundlage:** § 146 Abs. 4 AO, § 239 Abs. 3 HGB, GoBD (BMF-Schreiben zu den Grundsätzen zur ordnungsmäßigen Führung und Aufbewahrung von Büchern, Aufzeichnungen und Unterlagen in elektronischer Form).

## Rechtsgrundlagen im Überblick {#accounts-legal}

> **In einfachen Worten:** Eine Übersicht der Vorschriften, auf die sich dieses Kapitel stützt, damit Sie sie nachlesen können.

| Vorschrift | Inhalt (sinngemäß)                                                                                     |
| ---------- | ------------------------------------------------------------------------------------------------------ |
| § 238 HGB  | Pflicht zur Buchführung; Nachvollziehbarkeit für einen sachverständigen Dritten                        |
| § 239 HGB  | Führung der Handelsbücher: vollständig, richtig, zeitgerecht, geordnet; keine unkenntlichen Änderungen |
| § 246 HGB  | Vollständigkeit des Jahresabschlusses                                                                  |
| § 257 HGB  | Aufbewahrung von Unterlagen                                                                            |
| § 266 HGB  | Gliederung der Bilanz                                                                                  |
| § 275 HGB  | Gliederung der Gewinn- und Verlustrechnung                                                             |
| § 140 AO   | Buchführungspflichten nach anderen Gesetzen gelten auch für die Besteuerung                            |
| § 141 AO   | Buchführungspflicht bestimmter Steuerpflichtiger                                                       |
| § 145 AO   | Allgemeine Anforderungen an Buchführung und Aufzeichnungen                                             |
| § 146 AO   | Ordnungsvorschriften: zeitgerecht, geordnet, unveränderbar                                             |
| § 147 AO   | Ordnungsvorschriften für die Aufbewahrung von Unterlagen                                               |
