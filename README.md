# zenDraw

Zeichnen, markieren und zeigen – direkt auf dem Bildschirm, über jeder App.
Eine schlanke Bildschirm-Annotations-App für den Unterricht: so leicht, dass der Rechner es nicht merkt.

<p>
  <img src="docs/werkzeugleiste.png" alt="zenDraw-Werkzeugleiste mit Reiter, Werkzeugen, Stärken und Farben" height="420">
  &nbsp;&nbsp;
  <img src="docs/about.png" alt="Fenster „Über zenDraw“" height="420">
</p>

| Plattform | Technik | Stand |
| --- | --- | --- |
| macOS 13+ | Swift + AppKit, nativ | nutzbar |
| Windows 10/11 | Rust + Win32, nativ | in Arbeit |

## Funktionen

- Durchsichtige Zeichenebene über dem ganzen Bildschirm, auch über Vollbild-Apps
- Zeichnen und Zeiger umschalten, ohne die App zu wechseln (⌥⌘D)
- Stift, Textmarker, Linie, Pfeil, Rechteck, Ellipse, Text, Radierer
- Elemente auswählen, verschieben und löschen
- Vier Stärken, fünf Farben, Rückgängig und Wiederholen für alles
- Mehrere Bildschirme: alle gleichzeitig oder einen gewählten
- Werkzeugleiste mit Reiter zum Ein- und Ausklappen

## Bauen und starten (macOS)

```bash
cd macos
./scripts/build.sh
open build/zenDraw.app
```

Voraussetzung: Xcode oder die Command Line Tools, macOS 13 oder neuer.
Die App ist ad-hoc signiert; beim ersten Öffnen auf einem anderen Mac über Rechtsklick → Öffnen starten.

## Bedienung

| Aktion | Wie |
| --- | --- |
| Zeichnen / Zeiger umschalten | ⌥⌘D (überall) oder Knopf oben links in der Werkzeugleiste |
| Zurück zum Zeiger | Esc |
| Auswählen und verschieben | V, Element anklicken und ziehen; ⌫ löscht es, Pfeiltasten schieben (mit ⇧ in 10er-Schritten) |
| Stift / Textmarker | P / M |
| Linie / Pfeil | L / A, mit ⇧ in 45°-Schritten |
| Rechteck / Ellipse | R / O, mit ⇧ Quadrat bzw. Kreis |
| Text | T, klicken, tippen, Enter übernimmt, Esc verwirft |
| Radierer | E, löscht ganze Striche, Formen oder Texte unter dem Zeiger |
| Stärke | + / − oder die vier Größenpunkte; bei Text die Schriftgröße, beim Radierer die Größe |
| Farbe | 1–5 oder Farbpunkte |
| Rückgängig / Wiederholen | ⌘Z / ⇧⌘Z (gilt auch für Radieren und Löschen) |
| Alles löschen | C, ⌥⌘K (überall) oder Papierkorb |
| Bildschirm wählen | Bildschirm-Knopf oben rechts in der Werkzeugleiste oder Menüleiste → Bildschirm |
| Über zenDraw | ⓘ-Knopf rechts neben dem Papierkorb oder Menüleiste → Über zenDraw; schließen mit Esc |
| Beenden | Menüleisten-Symbol → zenDraw beenden |

Im Zeichenmodus zeigt ein dünner Rahmen in Tabak, dass Klicks auf der Zeichenebene landen.
Die Werkzeugleiste lässt sich am Hintergrund oder am Reiter „zenDraw“ verschieben; ein Klick auf den Reiter klappt sie ein und aus.

**Mehrere Bildschirme:** Jeder Bildschirm hat eine eigene Zeichenebene; Werkzeug, Farbe und Stärke gelten überall.
Rückgängig wirkt auf den Bildschirm, auf dem zuletzt gezeichnet wurde; „Alles löschen“ leert alle gewählten Bildschirme.
Abgewählte Bildschirme behalten ihre Zeichnungen. Ist der gewählte Bildschirm abgesteckt, weicht zenDraw auf den Hauptbildschirm aus.

## Warum schlank

- Gezeichnet wird nur bei Eingaben und nur im veränderten Ausschnitt; im Leerlauf rechnet die App nichts.
- Striche, Formen und Texte sind Vektoren, keine Bitmaps; Rückgängig speichert geteilte Pfade statt Kopien.
- Keine Hintergrunddienste, kein Tracking, keine Fremdbibliotheken.

Messung am 18.12.2026 auf einem Intel-Mac mit macOS 15.8 (`footprint`, phys_footprint):

| | Speicher |
| --- | --- |
| zenDraw, leer, Leerlauf | 17–20 MB, 0 % CPU |
| zenDraw, zwei Bildschirme | 25 MB |
| zenDraw, 300 Test-Striche | 38 MB |
| Vergleich: IPEVO Annotator, Leerlauf | 55 MB, Spitze 175 MB |

Selbst messen: `ZENDRAW_DEMO=300 ./build/zenDraw.app/Contents/MacOS/zenDraw` und `footprint -p <PID>`.
Werkzeugleiste und About-Fenster als Bild ausgeben: `ZENDRAW_SNAPSHOT=<ordner> ./build/zenDraw.app/Contents/MacOS/zenDraw`.

## Gestaltung

Im Stil von ZenPost Studio: Papier `#E8E3D5`, Tinte `#1E1D1B`, Tabak `#B0895A`, Monospace-Schrift
(`macos/Sources/zenDraw/Palette.swift`).

## Bekannte Grenzen

- Ein Strich kann nicht über die Grenze zwischen zwei Bildschirmen gezogen werden.
- Text ist einzeilig.
- Noch kein Whiteboard, Export und Screenshot.

## Credits

Coding und Orchestriert by [Denis Bitter](https://www.denisbitter.de).
