# WorkBuddy Switch Mehrsprachiges Benutzerhandbuch (Deutsch)

> Stand: 30.12.2026 · Gilt für die `next_version`-Benutzeroberfläche und Backend-Verträge der Dual-Upstream-Fusion

## 1. Oberflächensprache und 8 unterstützte Sprachen

Die Oberfläche von WorkBuddy Switch unterstützt acht Sprachen: Vereinfachtes Chinesisch (`zh`), Traditionelles Chinesisch (`zh-TW`), Englisch (`en`), Deutsch (`de`), Japanisch (`ja`), Koreanisch (`ko`), Russisch (`ru`) und Türkisch (`tr`).

Die Einstellung befindet sich unter **Einstellungen** in der Zeile **Oberflächensprache**. Neben den Schnellwahltasten für Chinesisch und Englisch steht eine Auswahlliste mit allen acht Sprachen (`FusionLanguageSwitcher`) bereit. Ein Wechsel wird sofort im aktuellen Fenster angewendet und speichert die Auswahl an zwei Orten:
1. In `localStorage` unter dem Schlüssel `buddy-switch.language`, damit die Startseite beim nächsten Öffnen sofort ohne Flackern in der richtigen Sprache dargestellt wird;
2. In den Backend-Einstellungen unter `app_prefs.language`. Die Normalisierung im Backend akzeptiert nur den Leerstring `""` (nicht gesetzt) oder einen der acht Sprachcodes; ungültige Werte werden auf `""` zurückgesetzt. Beim Start und in weiteren Fenstern synchronisiert `applyBackendLocale` diese Einstellung.

**Transparente Angaben zur Übersetzungsabdeckung**: Alle **413 Kernschlüssel** sind in allen acht Sprachen zu 100 % echte Übersetzungen (geprüft durch eine Qualitätssperre gegen unveränderte englische Texte, fehlende Platzhalter oder falsche Schriftzeichen). Für die übrigen **4.325 erweiterten Nicht-Kernschlüssel** liegen vollständige Übersetzungen in Chinesisch und Englisch vor. Die sechs weiteren Sprachpakete laden zunächst nur die 413 Kernschlüssel nach (etwa **8,7 %** aller 4.738 Schlüssel). Nicht übersetzte Erweiterungstexte fallen automatisch auf den englischen Ausgangstext zurück, statt leere Flächen oder technische Schlüsselnamen anzuzeigen. Das Skript `scripts/check-i18n-parity.cjs` prüft diese Werte bei jedem Build-Lauf.

## 2. Datenverzeichnis und isolierte Ausführung

Das Standarddatenverzeichnis liegt im Benutzerprofil unter `.buddy-switch/`. Für Kommandozeilen-Prüfungen und automatisierte Tests können Sie `BUDDY_SWITCH_HOME` auf ein separates temporäres Verzeichnis setzen, damit echte Kontodatenbanken unangetastet bleiben. Wiederholungsproben und Tests dürfen niemals direkt in ein produktives `.buddy-switch`-Verzeichnis schreiben.

## 3. Zwei-Stufen-Bestätigung für Konfigurationsänderungen

Konfigurationstransaktionen (`fusion_exec_config_apply`) und der Wechsel zwischen Direkt- und Proxy-Modus (`fusion_exec_mode_switch`) folgen einer **zweistufigen Sicherheitsbestätigung**:
- Vor der Bestätigung oder bei fehlgeschlagener lokaler Vorprüfung wird der ausführende Endpunkt **kein einziges Mal** aufgerufen;
- Erst nach ausdrücklicher Bestätigung enthält die Anfrage `confirm: true`; das Backend schreibt niemals auf die Festplatte, wenn dieses Feld fehlt;
- Gemäß der Architekturentscheidung **D75** werden pauschale Fern-Importe über `configUrl` abgelehnt. Akzeptiert werden nur lokale strukturierte JSON-Daten nach Vorprüfung innerhalb zulässiger Stammverzeichnisse, mit Schutz von Symbolverknüpfungen und Transaktionsprotokollen zur Rücknahme.

## 4. Verschlüsselte Sicherung und Wiederherstellungsprobe (`.buddy-backup`)

Verschlüsselte Sicherungsdateien verwenden PBKDF2-HMAC-SHA256 (standardmäßig **600.000** Iterationen) zur Schlüsselableitung und AES-256-GCM für authentifizierte Verschlüsselung. Die öffentlichen Kopfdaten (Version, Iterationszahl, Salt) sind über Additional Authenticated Data (AAD) mit dem Geheimtext verknüpft: Jede Manipulation führt zum Fehlschlagen der Prüfung. Die maximale Klartextgröße beträgt 16 MiB, das Containerlimit 32 MiB.

Probieren Sie Wiederherstellungen immer zuerst in einem separaten temporären Ordner aus und vergleichen Sie die SHA-256-Prüfsummen jeder Datei, bevor Sie echte Daten überschreiben. Das Skript `scripts/rehearse-config-backup.py` führt diese Probe aus: Es liest das Quellverzeichnis ausschließlich lesend, löscht temporäre Klartextdateien garantiert wieder und sichert das zufällige Sicherungskennwort über Windows DPAPI verschlüsselt ab. Falsche Kennwörter oder veränderte Chiffretexte werden grundsätzlich abgelehnt.

## 5. Kommandozeile ohne Seiteneffekte und `--json`-Verträge

Die schlanke Binärdatei `buddy-switch` (Crate `crates/buddy-switch-cli`) prüft Hilfeanfragen vor jeder Fachlogik: `-h` oder `--help` an beliebiger Position geben den Hilfetext aus und beenden das Programm mit dem Exit-Code `0` – ohne Dateien anzulegen, Datenbanken zu öffnen, Ports zu überwachen oder Hintergrundprozesse zu starten. `buddy-switch cli-contract-manifest` liefert den vollständigen statischen Befehlsbaum als JSON. `gateway-key` unterstützt alle **29 echten Upstream-Unterbefehle** sowie die Aliasse `group` und `masking` (31 akzeptierte Schlüsselwörter); jeder unterstützt `--help` und `--json`. Nicht angebundene Schreibbefehle werden sicherheitshalber mit Exit-Code `2` abgelehnt.

## 6. Häufige Fragen

- **Warum sind einzelne Unterseiten weiterhin englisch?** Dies ist der definierte Fallback für nicht übersetzte Erweiterungsschlüssel; sämtliche Kernfunktionen sind auf Deutsch übersetzt.
- **Warum wird die Sprache nach einem Neustart zurückgesetzt?** Prüfen Sie, ob `app_prefs.language` überschrieben wurde. Schlägt das Speichern im Backend fehl, wird eine Meldung angezeigt; die aktuelle Sitzung bleibt auf Deutsch.
