# Changelog

Alle Versionen von PlexCloud Desktop (Linux und Windows).

## [0.3.1] - 2026-12-04

- Neu: **Handy verbinden** im Tresor. Der Rechner zeigt 60 Sekunden lang einen QR-Code, die Android-App scannt ihn

## [0.3.0] - 2026-12-04

- Neu: **Tresor**. Ein eigener Bereich mit Ende-zu-Ende-Verschlüsselung: Inhalte und Namen werden auf diesem Rechner verschlüsselt, mit Wiederherstellungsschlüssel. Dateien hinzufügen, speichern, Ordner anlegen, in den Papierkorb legen
- Der Tresor gehört nicht zum automatischen Abgleich. Sind Kennwort und Wiederherstellungsschlüssel verloren, kann niemand die Daten zurückholen

## [0.2.3] - 2026-12-02

- Anmeldeprotokoll: Jedes Erneuern der Anmeldung, jeder Fehler und jedes Abmelden wird mit Zeit in `anmeldung.log` (im Einstellungsordner) festgehalten, damit ein ungewolltes Abmelden nachvollziehbar ist

## [0.2.2] - 2026-11-30

- Neu: Knopf „Nach Updates suchen“ in den Einstellungen
- Neue Versionen werden jetzt stündlich gesucht (vorher alle 6 Stunden); nach einem Fehlversuch schon nach 15 Minuten wieder

## [0.2.1] - 2026-11-29

- Bei sehr vielen Dateien: Bremst der Server kurz („Too Many Requests“), wartet PlexCloud und versucht es selbst erneut, statt ein Problem beim Abgleich zu melden

## [0.2.0] - 2026-11-17

- Neu: PlexCloud für Windows 10/11 (Beta). Bilder, Videos und Dokumente landen in den echten Windows-Ordnern, auch wenn diese verschoben wurden (z. B. auf D:\). Installer ohne Adminrechte, Autostart mit Windows, Selbst-Update wie unter Linux
- Windows: Dateien mit Namen, die Windows nicht erlaubt (z. B. „a:b.txt“), bleiben nur in der Cloud; gelöscht wird dabei nichts. desktop.ini und Thumbs.db werden nicht hochgeladen
- Updates erscheinen erst, wenn das Paket für das eigene System im Release liegt
- Linux: keine Änderung am Abgleich

## [0.1.1] - 2026-11-16

- Schneller: bis zu 4 Dateien gleichzeitig hoch- oder herunterladen (bei vielen Fotos etwa drei- bis viermal so schnell). Die Upload-Grenze gilt für alle zusammen
- Weniger Speicher im Hintergrund: Ohne Fenster etwa 75 MB statt rund 400. Nach dem Schließen startet die App leise neu, sobald nichts übertragen wird, und lädt die Oberfläche erst beim Öffnen wieder
- Behoben: Nach einem Neustart in der Pause zeigte die Übersicht „0 Ordner“
- Behoben: Neustart nach einem Update außerhalb von systemd konnte sich selbst blockieren
- Behoben: Während eines Laufs zeigten alle Ordner den Fortschritt der gerade übertragenen Datei, und der Startknopf für noch nicht freigegebene Ordner verschwand. Jetzt zeigt nur der aktive Ordner Fortschritt, die anderen behalten ihren Stand
- „Letzter Abgleich“ zählt ab dem ersten fertigen Ordner, nicht erst nach dem ganzen Lauf
- Installationsskript: Prüfung der Bibliotheken korrigiert

## [0.1.0] - 2026-11-16

- Erste Version. Cloud-Ordner landen in den echten Systemordnern: /Bilder ⇄ ~/Bilder, /Videos ⇄ ~/Videos, /Dokumente ⇄ ~/Dokumente (aus xdg-user-dirs). Weitere Ordner frei zuordenbar
- Abgleich in beide Richtungen, Unterordner 1 : 1. Gelöscht heißt Papierkorb auf beiden Seiten; geänderte Dateien werden als neue Version hochgeladen
- Sicherungen: erster Abgleich je Ordner erst nach Bestätigung (mit Vorschau), Löschstopp bei vielen Löschungen auf einmal, Konflikte behalten beide Fassungen
- Monatsordner der Handy-App (Bilder/2026-11) werden zu Jahresordnern (Bilder/2026) zusammengelegt
- Tray-Symbol für Plasma, Akzentfarbe frei wählbar, Autostart als systemd-Benutzerdienst, Upload-Grenze, Ausnahmen
- Anmeldung mit Google oder E-Mail über den Browser
- Aktualisiert sich selbst aus GitHub (Installation in ~/.local/bin, Prüfsumme wird kontrolliert)
