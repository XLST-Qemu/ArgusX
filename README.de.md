<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX-Logo">

# ArgusX

**Ein schneller, moderner und informativer Task-Manager für Windows**

[简体中文](README.md) · [繁體中文](README.zh-TW.md) · [English](README.en.md) · [Español](README.es.md) · **Deutsch** · [日本語](README.ja.md) · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![Plattform](https://img.shields.io/static/v1?label=Plattform&message=Windows+10+%2F+11+(x64+%C2%B7+ARM64)&color=0078D4)](#system-requirements)
[![Lizenz](https://img.shields.io/static/v1?label=Lizenz&message=AGPL-3.0-or-later&color=A42E2B&logo=gnu&logoColor=white)](LICENSE)

[Funktionen](#features) · [Download](#download) · [Aus dem Quellcode bauen](#build-from-source) · [Tastenkombinationen](#keyboard-shortcuts) · [Dokumentation](#documentation)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshot-en-dark.png">
  <img src="docs/images/screenshot-en-light.png" alt="Die Prozessseite von ArgusX mit alphabetisch sortierten Apps und deren Ressourcenverbrauch. Die Diagramme zeigen die letzte Minute der CPU-, Speicher-, Datenträger-, Netzwerk- und GPU-Auslastung.">
</picture>

<sub>© 2026 ArgusX contributors · Basierend auf <a href="https://github.com/Ray-lea/Argus">Argus</a> (© 2026 Argus contributors, AGPL-3.0-or-later)</sub>

<br>

ArgusX fragt die nativen Windows-APIs direkt über Rust ab. Die Oberfläche verwendet native Komponenten von GPUI Kit; die Diagramme bewegen sich flüssig mit der Bildwiederholrate des Displays. Namensgeber ist Argus Panoptes, der hundertäugige Riese aus der griechischen Mythologie.

<a id="star-history"></a>

<a id="features"></a>

## ✨ Funktionen

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/processes-de-dark.svg"><img src="docs/images/features/processes-de-light.svg" width="390" alt="Die Seite Prozesse wechselt von der App-Ansicht zur Prozessstruktur; eine Suche nach code lässt Visual Studio Code und seine untergeordneten Prozesse übrig"></picture><br><b>Prozesse</b>: Ansicht nach App, als Prozessstruktur oder Liste; suchen, sortieren und ganze Strukturen beenden</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/performance-de-dark.svg"><img src="docs/images/features/performance-de-light.svg" width="390" alt="Die Seite Leistung zeigt Auslastung, Geschwindigkeit, Temperatur und Leistung der CPU mit einem Diagramm je P- und E-Kern"></picture><br><b>Leistung</b>: CPU-Last je Kern, Takt, Temperatur und Leistungsaufnahme sowie Arbeitsspeicher, Datenträger, Netzwerk und GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/history-de-dark.svg"><img src="docs/images/features/history-de-light.svg" width="390" alt="Auf der Seite Verlauf wird in der Liste der Zeiträume „3 Tage“ gewählt, dann werden nacheinander zwei Abschnitte im Diagramm angeklickt; darunter erscheinen jeweils die aktivsten Prozesse"></picture><br><b>Verlauf</b>: nach Wahl des Zeitraums zeigt ein Klick auf einen Zeitpunkt im Diagramm die damals aktivsten Prozesse</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/files-de-dark.svg"><img src="docs/images/features/files-de-light.svg" width="390" alt="Nach dem Ziehen einer Tabelle auf das Fenster listet ein Dialog Excel und den Windows-Explorer als verwendende Prozesse auf; einer davon wird beendet"></picture><br><b>Dateisperren</b>: Datei oder Ordner auf das Fenster ziehen, um die verwendenden Prozesse aufzulisten</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/rules-de-dark.svg"><img src="docs/images/features/rules-de-light.svg" width="390" alt="Per Rechtsklick auf HandBrake wird die Priorität auf Niedrig gesetzt und danach der Effizienzmodus aktiviert"></picture><br><b>Kontextmenü</b>: Priorität festlegen, Effizienzmodus aktivieren oder eine Regel für jeden Start hinzufügen</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/ports-de-dark.svg"><img src="docs/images/features/ports-de-light.svg" width="390" alt="Eine Suche nach 8080 auf der Seite Verbindungen findet den Prozess, der den Port abhört, und den damit verbundenen Prozess; die Verbindung wird geschlossen"></picture><br><b>Verbindungen und Ports</b>: Verbindungen und ihre Prozesse nach Port finden und schließen</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Dienste und Autostart-Apps</b><br>Dienste starten, beenden und löschen, den Starttyp ändern, Autostart-Apps aktivieren, deaktivieren oder löschen</td>
<td width="50%" valign="top"><b>Infobereich und Anzeigen</b><br>Das Symbol im Infobereich zeigt die CPU-Auslastung live, Desktop- und Taskleistenanzeige halten Messwerte sichtbar; <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> blendet das Fenster jederzeit ein oder aus</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Task-Manager ersetzen</b><br>Kann den <a href="docs/architecture/task-manager.md">Windows-Task-Manager ersetzen</a> —Dokumentation auf Chinesisch— und auf <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd> öffnen; führt neue Aufgaben aus und startet den Windows-Explorer neu</td>
<td width="50%" valign="top"><b>Oberfläche und Sprachen</b><br>Mica-Hintergrund, Akzentfarbe sowie helles oder dunkles Design folgen Windows; 9 Oberflächensprachen</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Updates in der Anwendung</b><br>Stabile und Beta-Versionen, Download im Hintergrund, Änderungen in der Anwendung einsehbar</td>
<td width="50%" valign="top"><b>Berechtigungen</b><br>Alle Prozesse sind mit Standardrechten sichtbar; privilegierter Dienst und Administratorstart sind optional</td>
</tr>
</table>

<sub>Aufgrund der Platz- und Bildformatgrenzen einer README sind die obigen Demos vereinfachte Nachzeichnungen der ArgusX-Oberfläche mit Beispielprozessen und -daten. Sie dienen nur zur Orientierung; maßgeblich ist die Anwendung selbst.</sub>

<a id="download"></a>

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
