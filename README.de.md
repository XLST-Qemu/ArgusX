<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX-Logo">

# ArgusX

**Schneller, fokussierter, nativer Windows-Task-Manager für Power-User**

[简体中文](README.md) · [繁體中文](README.zh-TW.md) · [English](README.en.md) · [Español](README.es.md) · **Deutsch** · [日本語](README.ja.md) · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![Plattform](https://img.shields.io/static/v1?label=Plattform&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![Lizenz](https://img.shields.io/static/v1?label=Lizenz&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](LICENSE)

[Funktionen](#features) · [Download](#download) · [Aus dem Quellcode bauen](#build-from-source) · [Tastenkombinationen](#keyboard-shortcuts) · [Dokumentation](#documentation)

</div>

<br>

<img src="docs/images/screenshot-en-black.png" width="1000" alt="ArgusX-Prozessseite im OLED-Pure-Black-Design mit App-Gruppen, Ressourcenübersicht oben und Prozessdetails.">

<br>

**ArgusX** ist ein nativer Windows-Task-Manager für schnelle, fokussierte Systemdiagnose und Prozesssteuerung, abgeleitet und weiterentwickelt vom Open-Source-Projekt [Argus](https://github.com/Ray-lea/Argus) (`AGPL-3.0-or-later`). In Rust direkt auf native Windows-APIs und GPUI-Kit-Komponenten aufgebaut, bleibt der Ressourcenverbrauch niedrig und die Bildrate hoch – ergänzt um Planungssteuerung, DPC/ISR-Latenzanalyse, VRAM-Diagnose, Speicherbereinigung und Speicherwächter, Speicher-Timings, XLST-ACE-Zusammenarbeit, einen 4-in-1-Prozessinspektor und einen dreiteiligen Autostart-Manager.

## ✨ Funktionen

### 🚀 ArgusX-eigene Erweiterungen

> Die folgenden Funktionen erweitern das ursprüngliche Argus. Alle Screenshots zeigen das integrierte OLED-Pure-Black-Design (englische Oberfläche).

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/governor-en.png" width="390" alt="Scheduler-Seite: XLST-ACE-Zusammenarbeit, Profilplätze, Prozessregeln und Governance-Protokoll"><br><b>Scheduler & Spielmodus</b>: Vier Profilplätze und prozessbezogene Regeln mit Priorität, Affinität, CPU Sets, Effizienzmodus, I/O- und Speicherpriorität, harten CPU-/Speicherobergrenzen per Job Object, bedingten verzögerten Auslösern, Kernisolierung und Affinitätsmasken; dreistufiges ProBalance, verlustfreier Spielmodus-Rollback, Dry-Run und Governance-Protokoll; erkennt XLST-ACE und tritt bei Konflikten zurück oder verknüpft sich per Klick.</td>
<td width="50%" valign="top"><img src="docs/images/features/dpc-en.gif" width="390" alt="DPC-Latenzseite: Live-ISR, DPC, Timer DPC, Threaded DPC und Scheduler-Wake-Latenz"><br><b>DPC-/ISR-Latenz</b>: Wärmt ETW-Tracing automatisch vor, solange die Seite sichtbar ist, und zeigt ISR-, DPC-, Timer-DPC-, Threaded-DPC- und Scheduler-Wake-Latenzen in Echtzeit; Zuordnung zu Treibern und Routinen mit Warn-/Kritisch-Schwellen, Ereignisstatistik, Verlauf und DPC/Timer-Fix-Einstiegen; stoppt beim Verlassen der Seite.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/vram-en.gif" width="390" alt="VRAM-Seite: Aufschlüsselung, Trenddiagramm sowie Prozess-Trends und -Peaks"><br><b>VRAM-Diagnose</b>: Erkennt diskrete GPUs und gemeinsam genutzte Budgets integrierter GPUs, mit VRAM-Aufschlüsselung, Trend und Peak-Markierung auf der Seite, Prozess-Trend und -Peak (standardmäßig eingeklappt), sicherem VRAM-Freigeben, Druckwarnungen und Verknüpfung mit beobachteten Prozessen.</td>
<td width="50%" valign="top"><img src="docs/images/features/memory-en.gif" width="390" alt="Speicherbereinigungsseite: Speicheraufbau, Presets, Ziele und Speicherwächter"><br><b>Speicherbereinigung & Speicherwächter</b>: Übersicht über physischen Speicher und rückgewinnbaren Cache; Presets „Sanft“, „Gründlich“, „Nur Working Set“ und „Benutzerdefiniert“; einzeln wählbare Bereinigungsziele mit Risikohinweisen; der Speicherwächter trimmt Hintergrund-Working-Sets bei anhaltender Belastung, mit Pegel-/Zeit-Automatik, Ein-Knopf-Hotkey und XLST-ACE-Rücksicht.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/memory-timing-en.png" width="390" alt="Speicher-Timing-Seite: Takte, Timings, PMIC und Moduldetails"><br><b>Speicher-Timings</b>: Liest DDR5-SPD/PMIC- und AMD-UMC-Daten und zeigt Speichertakt, FCLK/UCLK, Primär- und Sekundär-Timings, Refresh- und Tertiär-Timings, PMIC-Spannung/Strom/Leistung, DRAM- und Moduldetails sowie Temperaturstatus, mit Aktualisieren per Klick und Rohdatenansicht.</td>
<td width="50%" valign="top"><img src="docs/images/features/processes-en.gif" width="390" alt="Prozessseite: Wechsel zwischen Apps, Prozessbaum und Liste sowie Suche"><br><b>Prozessverwaltung & 4-in-1-Inspektor</b>: App-, Prozessbaum- und Listenansicht; Namenssortierung nach Windows/pinyin, Beschreibungen von Browser-Unterprozessen, Mehrfachauswahl und Stapelaktionen, Bestätigung vor dem Beenden, Esc zum Minimieren, bis zu 100 beobachtete Prozesse und Prozess-Treemap; der 4-in-1-Inspektor zeigt Threads, DLL-Module, virtuelle Speicherzuordnung und Wait-Ketten (Deadlock-/hängende Fenster-Erkennung) sowie Working-Set-Trim und IFEO-Programmblockierung ohne Overhead.</td>
</tr>
</table>

### 🧩 Weitere exklusive und erweiterte Funktionen

<table>
<tr>
<td width="50%" valign="top"><b>Dreiteiliger Autostart-Manager</b><br>Anmeldeobjekte, Dienste und geplante Aufgaben an einem Ort – 32/64-Bit-Registry, Autostart-Ordner, App-Pakete, Autostart-Dienste (ursprünglicher Starttyp bleibt über Neustarts erhalten) und geplante Aufgaben mit Trigger-Spalte, plus Erkennung fehlender Dateien und Ein-Klick-Reparatur.</td>
<td width="50%" valign="top"><b>Dienste, Verbindungen & USB-Geräte</b><br>Pinyin-Anfangsbuchstaben-Sprung bei Diensten; Verbindungen nach Port finden und trennen; USB-Verbindungsgeschwindigkeit und USB-gebundene NVMe-Gesundheit bei Datenträgern.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Task-Manager ersetzen</b><br>Ersetzt den System-Task-Manager und reagiert auf Ctrl+Shift+Esc, mit Erkennung fehlender Dateien im geschützten Verzeichnis und Ein-Klick-Reparatur.</td>
<td width="50%" valign="top"><b>Leichtes natives Tray & Oberfläche</b><br>Natives Win32-Tray-Icon mit Live-CPU-Auslastung und Kontextmenü, optional ausblendbar; Hell, Dunkel, OLED-Pure-Black, Mica-Materialien und 9 Oberflächensprachen.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Konfigurierbare Updates & Bedarfsrechte</b><br>Eigenes Repository und Minisign-Public-Key in `resources/app.json` (vollständig offline, wenn leer); optionaler privilegierter Dienst erlaubt Systemaktionen ohne Rechteerhöhung der Hauptoberfläche.</td>
<td width="50%" valign="top"><b>Feinheiten</b><br>Regeln und Prioritätsänderungen per Rechtsklick, Mehrfachauswahl und Stapelaktionen, Beschreibungen von Browser-Unterprozessen, Bestätigung vor dem Beenden, Esc zum Minimieren, Pinyin-Anfangsbuchstaben-Suche bei Diensten, bis zu 100 beobachtete Prozesse, Prozess-Treemap, Windows-/Pinyin-Sortierung, ausgeblendetes Tray-Icon, Trigger-Spalte geplanter Aufgaben u. a.</td>
</tr>
</table>

### 🪟 Grundfunktionen

Prozesse, Leistung, Verlauf, Dateisperren, Verbindungen, Dienste, Autostart, Einstellungen und Info decken die Grundlagen ab – mit Suche, Sortierung, Mehrfachauswahl, Stapelaktionen, Beenden von Prozessbäumen, Hell/Dunkel/OLED-Pure-Black und 9 Oberflächensprachen.

## 📦 Download

[GitHub Releases](https://github.com/XLST-Qemu/ArgusX/releases) verfügbar.

| Datei | Beschreibung |
| --- | --- |
| `ArgusX_<version>_x64-setup.exe` / `ArgusX_<version>_arm64-setup.exe` | **Installationsprogramm, empfohlen.** Installiert für alle Benutzer unter `Program Files`. Installation und Updates erfordern Administratorrechte. Unterstützt Updates innerhalb der Anwendung. |
| `ArgusX_<version>_x64.exe` / `ArgusX_<version>_arm64.exe` | **Portable Version.** Direkt ausführbare Einzeldatei, die Einstellungen und Verlauf mit der installierten Version teilt. Automatische Updates werden nicht unterstützt. |
| `SHA256SUMS.txt` | SHA-256-Prüfsummen der veröffentlichten Dateien. |

[Richtlinie zur Codesignierung](#code-signing-policy) · [Datenschutzrichtlinie auf Englisch](PRIVACY.md#english)

<a id="system-requirements"></a>

## 💻 Systemanforderungen

- **Betriebssystem**: Windows 10 22H2, Build 19045, oder neuer, einschließlich Windows 11; x64 und ARM64.
- **Grafik**: Grafikgerät und Treiber mit Unterstützung für DirectX 11.

Geprüfte Windows-Versionen, Funktionsunterschiede und erforderliche Berechtigungen beschreibt die [Kompatibilitätsübersicht](docs/guide/hardware-data.md#系统兼容范围) auf Chinesisch.

<a id="build-from-source"></a>

## 🔧 Aus dem Quellcode bauen

Voraussetzungen:

- Rust-Toolchain `stable-x86_64-pc-windows-msvc` oder `stable-aarch64-pc-windows-msvc`, Version 1.100.0 oder neuer.
- Node.js 26.x ab 26.13.1 oder 24.x LTS ab 24.22.3 sowie pnpm 12.18.0.
- Visual Studio Build Tools mit der Workload „Desktopentwicklung mit C++“.

Im Stammverzeichnis des Repositorys mit PowerShell ausführen:

```powershell
.\start.bat           # Entwicklung: Rust- und Ressourcenänderungen lösen Neubau und Neustart aus; bei Fehlern läuft die bisherige Instanz weiter
.\start.bat build     # Release-Build: erzeugt target\release\argusx.exe
```

Codeprüfungen, das Erstellen des Installationsprogramms und die Cache-Bereinigung erläutert die [Entwicklungsanleitung](docs/development/README.md) auf Chinesisch.

<a id="keyboard-shortcuts"></a>

## 🔑 Tastenkombinationen

| Aktion | Tasten |
| --- | --- |
| Seite wechseln | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>8</kbd> |
| Nächste / vorherige Seite | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Prozesse suchen | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Aktualisierung vorübergehend anhalten | <kbd>Ctrl</kbd> gedrückt halten; zum Fortsetzen loslassen, auf den Seiten Prozesse und Leistung |
| Details öffnen | <kbd>Enter</kbd> |
| Task beenden | <kbd>Alt</kbd>+<kbd>E</kbd> oder <kbd>Delete</kbd>; <kbd>Shift</kbd>+<kbd>Delete</kbd> überspringt die Bestätigung |
| Fenster global ein- oder ausblenden | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

Die vollständige Liste steht unter **Einstellungen → Tastenkombinationen → Tastenkombinationen anzeigen**. Weitere Bedienhinweise enthält die [Benutzeranleitung](docs/guide/README.md) auf Chinesisch.

<a id="documentation"></a>

## 📚 Dokumentation

| Dokument | Inhalt |
| --- | --- |
| [Erste Schritte](docs/start/quick-start.md) | Schnellstart, Einführung in ArgusX, Installation und Updates, Vergleich mit dem Windows-Task-Manager |
| [Benutzeranleitung](docs/guide/README.md) | Oberfläche und Bedienung, Infobereich und Tastenkombinationen, Einstellungen, Hardwaredaten und deren Grenzen |
| [Entwicklungsanleitung](docs/development/README.md) | Umgebung und Befehle, Builds und Caches, Leistungsreferenzen und Messverfahren |
| [Architektur](docs/architecture/README.md) | Systemschichten, Datenfluss, Technologien und Modulaufgaben |
| [Design](docs/design/README.md) | Gestaltungsprinzipien, Diagrammanimationen, Fenster und Materialien |
| [Bekannte Probleme](docs/known-issues.md) | Bekannte Einschränkungen der aktuellen Version |
| [Änderungsprotokoll](changelog/de-DE.md) | Detaillierte Änderungen jeder Version |

## 🤝 Mitwirken

Fehlermeldungen und Pull Requests sind willkommen. Vor einer Mitarbeit bitte die [Beitragsrichtlinien](.github/CONTRIBUTING.md) auf Chinesisch lesen. Sicherheitslücken werden vertraulich nach der ebenfalls chinesischsprachigen [Sicherheitsrichtlinie](.github/SECURITY.md) gemeldet.

<a id="roadmap"></a>

## 🧭 Roadmap

Abgeschlossene Meilensteine und die vollständige Planung stehen in der [Roadmap](docs/roadmap.md) auf Chinesisch. Zu den laufenden und geplanten Arbeiten gehören:

- [ ] **Weitere Hardwaresensoren**: Unterstützung zusätzlicher Consumer-Hardware über den offiziellen PawnIO-Treiber; siehe [Hardwareabdeckung](docs/guide/hardware-data.md) auf Chinesisch.
- [ ] **Erweiterte Tastenkombinationen**: linke und rechte Modifikatortasten unterscheiden sowie Kombinationen nur aus Modifikatoren oder aus zwei gewöhnlichen Tasten unterstützen.

## 🙏 Danksagungen

ArgusX baut auf den folgenden Open-Source-Projekten auf:

| Projekt | Verwendung |
| --- | --- |
| [Argus](https://github.com/Ray-lea/Argus) | Upstream Windows Task Manager (`AGPL-3.0-or-later`, © 2026 Argus contributors) |
| [GPUI Kit](https://gpui-kit.com/) | Native Desktopkomponenten, Fenster, Tabellen und Diagramme |
| [windows-rs](https://github.com/microsoft/windows-rs) | Rust-Anbindungen an native Windows-APIs |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Entwicklungsprüfungen und Windows-Paketierung |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) und weitere Rust-Crates | Serialisierung, Netzwerkanfragen und weitere Grundlagen |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Signierter Treiber und Erfassungsmodule für die optionalen Kernelsensoren |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | Referenzen für CPU-Registerlayouts, etwa AMD-SMU-Tabellen |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | Schnittstellen für GPU-Telemetrie |

Alle Drittkomponenten und ihre Lizenzhinweise sind in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt) aufgeführt.

<a id="license"></a>

## 📄 Lizenz

ArgusX ist freie Software unter der [GNU Affero General Public License](LICENSE), Version 3 oder (nach eigener Wahl) einer späteren Version (`AGPL-3.0-or-later`).

<div align="center">
<br>
<sub>ArgusX · Task-Manager für Windows · © 2026 Argus contributors</sub>
</div>
