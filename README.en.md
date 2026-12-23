<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX logo">

# ArgusX

**A fast, focused, native Windows task manager**

[简体中文](README.md) · [繁體中文](README.zh-TW.md) · **English** · [Español](README.es.md) · [Deutsch](README.de.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#-system-requirements)
[![License](https://img.shields.io/badge/license-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](LICENSE)

[Features](#-features) · [Download](#-download) · [Build from source](#-build-from-source) · [Custom release & update configuration](#-custom-release--update-configuration) · [Keyboard shortcuts](#-keyboard-shortcuts) · [Attribution & license](#-attribution--license)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshot-en-dark.png">
  <img src="docs/images/screenshot-en-light.png" alt="The ArgusX Processes page with apps sorted by name. Charts above the list show the last minute of CPU, memory, disk, network and GPU activity.">
</picture>

<br>

**ArgusX** is a streamlined, high-performance native Windows Task Manager derived from the open-source [Argus](https://github.com/Ray-lea/Argus) project (`AGPL-3.0-or-later`). Built in Rust directly on native Windows APIs and GPUI Kit components, ArgusX removes non-Task-Manager desktop/taskbar widgets and promotional prompts to focus purely on fast, low-overhead real-time diagnostics and process control.

## ✨ Features

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/processes-en-dark.svg"><img src="docs/images/features/processes-en-light.svg" width="390" alt="The Processes page switches from the apps view to the process tree; a search for code then leaves Visual Studio Code and its child processes"></picture><br><b>Processes</b>: browse by app, process tree, or list; search, sort, and end a whole tree</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/performance-en-dark.svg"><img src="docs/images/features/performance-en-light.svg" width="390" alt="The Performance page shows CPU utilization, speed, temperature, and power, with a chart for each P-core and E-core"></picture><br><b>Performance</b>: per-core CPU load, speed, temperature, and power, plus memory, disks, network, and GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/history-en-dark.svg"><img src="docs/images/features/history-en-light.svg" width="390" alt="On the History page, 3 days is chosen from the time range list, then two periods on the chart are clicked in turn, and the busiest processes in each are listed below"></picture><br><b>History</b>: choose a time range and click any moment on the chart to see the busiest processes at that time</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/files-en-dark.svg"><img src="docs/images/features/files-en-light.svg" width="390" alt="A spreadsheet is dropped onto the window; a dialog lists Excel and Windows Explorer as using it, and one of them is ended"></picture><br><b>File locks</b>: drop a file or folder onto the window to list the processes using it</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/rules-en-dark.svg"><img src="docs/images/features/rules-en-light.svg" width="390" alt="HandBrake is right-clicked, its priority is set to Low, and then Efficiency mode is turned on"></picture><br><b>Context menu</b>: set priority, turn on Efficiency mode, or add a rule that applies at every start</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/ports-en-dark.svg"><img src="docs/images/features/ports-en-light.svg" width="390" alt="A search for 8080 on the Connections page finds the process listening on the port and the one connected to it, and the connection is closed"></picture><br><b>Connections and ports</b>: find connections and their processes by port, and close them</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>Scheduling, Job Quotas & 3-Step ProBalance</b><br>Control CPU affinity, CPU Sets, hard Job Object CPU/memory caps, conditional <code>when</code> rules, 4 profiles, lossless Game Mode rollback, Dry-Run simulation, and 3-step ProBalance restraint</td>
<td width="50%" valign="top"><b>4-in-1 Deep Inspector & Memory / IFEO Guard</b><br>Inspect threads, loaded DLLs, virtual memory regions, and WCT wait chains (deadlock & hung-window detection), plus working-set trim, auto Memory Guard, and zero-overhead IFEO blocking</td>
</tr>
<tr>
<td width="50%" valign="top"><b>XLST-ACE Synergy & Anti-Conflict</b><br>Automatically detects live <code>XLST-ACE</code> instances, algorithmic core bindings, Core Isolation, Game Mode, and auto memory cleaning, yielding precedence on overlap with one-click linkage</td>
<td width="50%" valign="top"><b>Instant DPC / ISR Latency & VRAM Diagnostics</b><br>Pre-warmed kernel interrupt/DPC tracing attributed per driver module, plus discrete/UMA-aware GPU VRAM diagnostics integrated with History charts</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Services & 3-section Startup manager</b><br>Collapsible Logon / Services / Scheduled tasks sections covering 32/64-bit Run keys, Startup folders, packaged tasks, auto-start services (preserving delayed-auto), and missing-file checks</td>
<td width="50%" valign="top"><b>Lightweight Win32 tray & OLED Black theme</b><br>Native Win32 tray icon and menu with live CPU usage; Light, Dark, and Pure Black OLED themes with Mica backdrop and 9 interface languages</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Task Manager replacement & recovery</b><br>Can <a href="docs/architecture/task-manager.md">replace Windows Task Manager</a> (in Chinese) on <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>, with missing-binary health checks and one-click repair</td>
<td width="50%" valign="top"><b>Parameterized updates & on-demand privilege</b><br>Configure your own repository and Minisign public key in <code>resources/app.json</code> (offline when blank); run system-wide actions without elevating the UI via the privileged service</td>
</tr>
</table>

## 📦 Download

Release builds and checksums are published on [GitHub Releases](https://github.com/XLST-Qemu/ArgusX/releases).

| File | Description |
| --- | --- |
| `ArgusX_<version>_x64-setup.exe` / `ArgusX_<version>_arm64-setup.exe` | **Installer (recommended).** Installs for all users into `Program Files`; installing and updating require administrator permission. |
| `ArgusX_<version>_x64.exe` / `ArgusX_<version>_arm64.exe` | **Portable version.** Runs directly as a standalone executable and shares settings and history with the installed version. |
| `SHA256SUMS.txt` | SHA-256 checksums of the release files above. |

[Privacy policy](PRIVACY.md#english)

## 💻 System requirements

- **Operating system**: Windows 10 version 22H2 (build 19045) or later, including Windows 11 (x64 and ARM64)
- **Graphics**: a graphics device and driver supporting DirectX 11

See [compatibility](docs/guide/hardware-data.md#系统兼容范围) (in Chinese) for tested Windows versions, feature differences, and permission requirements.

## 🔧 Build from source

Prerequisites:

- Rust `stable-x86_64-pc-windows-msvc` or `stable-aarch64-pc-windows-msvc` toolchain (1.100.0 or later)
- Node.js 26.x from 26.13.1 (24.x LTS from 24.22.3 is also supported) and pnpm 12.18.0
- Visual Studio Build Tools ("Desktop development with C++" workload)

Run the following commands in PowerShell from the repository root:

```powershell
.\start.bat           # development mode: Rust and resource changes rebuild and restart automatically; a failed build keeps the running instance
.\start.bat build     # release build: outputs target\release\argusx.exe
```

For code checks, packaging the installer, and cleaning caches, see the [development guide](docs/development/README.md) (in Chinese).

## ⚙️ Custom release & update configuration

`resources/app.json` is the single place to configure your own GitHub repository and update channel when publishing builds:

```json
{
  "repository": "https://github.com/<your-org>/<your-repo>",
  "upstreamRepository": "https://github.com/Ray-lea/Argus",
  "updater": {
    "pubkey": "",
    "feeds": [],
    "downloads": []
  }
}
```

- `repository`: Used by the About page GitHub card and as the primary GitHub Releases update feed and asset download origin.
- `updater.pubkey`: Minisign public key used to verify update manifests and installer signatures. When left as `""` (the default), in-app update checks remain disabled and never contact external update servers.
- `updater.feeds` / `updater.downloads` (optional): Mirror base URLs for update manifests and release asset downloads.

## 🔑 Keyboard shortcuts

| Action | Keys |
| --- | --- |
| Switch pages | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> / <kbd>Ctrl</kbd>+<kbd>0</kbd> |
| Next / previous page | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| Search processes | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| Temporarily pause updates | Hold <kbd>Ctrl</kbd>; release to resume (Processes and Performance) |
| Open details | <kbd>Enter</kbd> |
| End task | <kbd>Alt</kbd>+<kbd>E</kbd> or <kbd>Delete</kbd> (<kbd>Shift</kbd>+<kbd>Delete</kbd> skips the confirmation) |
| Show or hide the window (global) | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |
| Toggle Game Mode (global) | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>G</kbd> |

The full shortcut list is available in Settings → Keyboard shortcuts → View shortcuts, and further usage details are covered in the [user guide](docs/guide/README.md) (in Chinese).

## 📚 Documentation

| Document | Overview |
| --- | --- |
| [Getting started](docs/start/quick-start.md) | Quick start, installation and updates, comparison with Windows Task Manager |
| [User guide](docs/guide/README.md) | Interface and operations, background tray and shortcuts, settings, hardware data sources and limitations |
| [Development guide](docs/development/README.md) | Environment and commands, builds and caches, performance baselines and measurement |
| [Architecture](docs/architecture/README.md) | System layers and data flow, tech stack, module responsibilities |
| [Design](docs/design/README.md) | Design principles, chart animation, window appearance and materials |
| [Known issues](docs/known-issues.md) | Known limitations of the current version |
| [Changelog](changelog/en-US.md) | Detailed changes in each release |

## 🙏 Attribution & license

ArgusX is free software and a modified derivative of the open-source **[Argus](https://github.com/Ray-lea/Argus)** project (© 2026 Argus contributors), distributed under the [GNU Affero General Public License](LICENSE), version 3 or (at your option) any later version (`AGPL-3.0-or-later`). Sincere thanks to the original authors and contributors of Argus.

ArgusX also builds upon the following open-source projects:

| Project | Used for |
| --- | --- |
| [Argus](https://github.com/Ray-lea/Argus) | Upstream open-source Windows Task Manager foundation (`AGPL-3.0-or-later`) |
| [GPUI Kit](https://gpui-kit.com/) | Native desktop components, windows, tables, and charts |
| [windows-rs](https://github.com/microsoft/windows-rs) | Rust bindings for Windows native APIs |
| [Biome](https://biomejs.dev/), [NSIS](https://nsis.sourceforge.io/) | Development checks and Windows packaging |
| [serde](https://serde.rs/), [reqwest](https://github.com/seanmonstar/reqwest) and other Rust crates | Serialization, networking, and other foundational functionality |
| [PawnIO](https://pawnio.eu/), [PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | Signed driver and collection modules behind the optional kernel sensors |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core), [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor), [GNR-SMU](https://github.com/Kyworn/gnr-smu) | CPU register layout references such as AMD SMU tables |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library), [AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | GPU telemetry interfaces |

All third-party components and their license notices are listed in [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt).

<div align="center">
<br>
<sub>© 2026 ArgusX contributors · Based on <a href="https://github.com/Ray-lea/Argus">Argus</a> (© 2026 Argus contributors, AGPL-3.0-or-later)</sub>
</div>
