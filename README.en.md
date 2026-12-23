<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX logo">

# ArgusX

**Fast, focused and built for power users — a native Windows task manager**

[简体中文](README.md) · [繁體中文](README.zh-TW.md) · **English** · [Español](README.es.md) · [Deutsch](README.de.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![Platform](https://img.shields.io/badge/platform-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#-system-requirements)
[![License](https://img.shields.io/badge/license-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](LICENSE)

[Features](#-features) · [Download](#-download) · [Build from source](#-build-from-source) · [Custom release & update configuration](#-custom-release--update-configuration) · [Keyboard shortcuts](#-keyboard-shortcuts) · [Attribution & license](#-attribution--license)

</div>

<br>

<img src="docs/images/screenshot-en-black.png" width="1000" alt="ArgusX Processes page in the OLED pure black theme, with app groups, the top resource overview and process details.">

<br>

**ArgusX** is a native Windows task manager focused on fast, focused system diagnostics and process control, derived and evolved from the open-source [Argus](https://github.com/Ray-lea/Argus) (`AGPL-3.0-or-later`). Built in Rust on native Windows APIs with GPUI Kit native components, it keeps resource usage low and frame rates high while adding scheduling governance, DPC/ISR latency analysis, VRAM diagnostics, memory cleanup and guard, memory timings, XLST-ACE coordination, a four-in-one process inspector and a three-part startup manager.

## ✨ Features

### 🚀 Exclusive ArgusX enhancements

> The features below are additions over upstream Argus. All screenshots use the built-in OLED pure black theme.

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/governor-en.png" width="390" alt="Scheduler page: XLST-ACE coordination, profile slots, per-process rules and governance log"><br><b>Scheduler & Game Mode</b>: Four profile slots and per-process rules with priority, affinity, CPU Sets, efficiency mode, I/O and memory priority, hard Job Object CPU/memory caps, conditional delayed triggers, core isolation and affinity masks; three-stage ProBalance, lossless Game Mode rollback, dry-run mode and a governance log; detects XLST-ACE and yields or links to it to avoid conflicts.</td>
<td width="50%" valign="top"><img src="docs/images/features/dpc-en.gif" width="390" alt="DPC latency page: live ISR, DPC, Timer DPC, Threaded DPC and scheduler wake latency"><br><b>DPC / ISR latency</b>: Pre-warms ETW tracing while the page is visible and shows live ISR, DPC, Timer DPC, Threaded DPC and scheduler wake latency; attributes events to drivers and routines with warning/critical thresholds, event statistics, history and DPC/Timer Fix shortcuts, and stops collecting when you leave.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/vram-en.gif" width="390" alt="VRAM page: composition breakdown, trend chart and per-process trends and peaks"><br><b>VRAM diagnostics</b>: Adapts to discrete GPUs and shared integrated budgets, with VRAM composition breakdown, in-page trend with peak marker, per-process trend and peak (collapsed by default), safe VRAM release, pressure alerts and featured-process linkage.</td>
<td width="50%" valign="top"><img src="docs/images/features/memory-en.gif" width="390" alt="Memory cleanup page: memory composition, cleanup presets, targets and Memory Guard"><br><b>Memory cleanup & Memory Guard</b>: Physical memory composition and reclaimable cache overview; gentle, deep, working-set-only and custom presets; per-item cleanup targets with risk labels; Memory Guard trims background working sets under sustained pressure, with level/timer auto-cleanup, a one-key release hotkey and XLST-ACE yielding.</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/memory-timing-en.png" width="390" alt="Memory timings page: clocks, timings, PMIC and module details"><br><b>Memory timings</b>: Reads DDR5 SPD/PMIC and AMD UMC data to show memory clock, FCLK/UCLK, primary and secondary timings, refresh and tertiary timings, PMIC voltage/current/power, DRAM and module details, and temperature status, with one-click refresh and raw data view.</td>
<td width="50%" valign="top"><img src="docs/images/features/processes-en.gif" width="390" alt="Processes page: switching between apps, process tree and list views and searching"><br><b>Process management & four-in-one inspector</b>: Apps, process tree and list views; Windows/pinyin name sorting, browser child-process descriptions, multi-select and batch actions, end confirmation, Esc to minimize, up to 100 featured processes and a process treemap; the four-in-one inspector covers threads, DLL modules, virtual memory map and wait chains (deadlock/hung-window detection), plus working-set trimming and zero-overhead IFEO program blocking.</td>
</tr>
</table>

### 🧩 More exclusive and enhanced capabilities

<table>
<tr>
<td width="50%" valign="top"><b>Three-part startup manager</b><br>Startup apps, services and scheduled tasks in one place, covering 32/64-bit registry, startup folders, app packages, auto-start services (remembering the original start type across reboots) and scheduled tasks with trigger columns, plus missing-file detection and one-click repair.</td>
<td width="50%" valign="top"><b>Services, connections & USB devices</b><br>Pinyin-initial jump in Services; find and disconnect connections by port; USB link speed and USB-bridged NVMe health in Disks.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Replace Task Manager</b><br>Replace the system Task Manager and respond to Ctrl+Shift+Esc, with protected-directory missing-file detection and one-click repair.</td>
<td width="50%" valign="top"><b>Lightweight native tray & themes</b><br>Native Win32 tray icon with live CPU usage and context menu, optional hidden tray icon; light, dark, OLED pure black, Mica materials and 9 UI languages.</td>
</tr>
<tr>
<td width="50%" valign="top"><b>Configurable updates & on-demand privilege</b><br>Configure your own repository and Minisign public key in resources/app.json (fully offline when unset); enable the optional privileged service so the main UI can perform system-level actions without elevation.</td>
<td width="50%" valign="top"><b>Refined details</b><br>Right-click rules and priority changes, multi-select and batch actions, browser child-process descriptions, end confirmation, Esc to minimize, service pinyin-initial search, up to 100 featured processes, process treemap, Windows/pinyin name sorting, hidden tray icon, scheduled-task trigger column and more.</td>
</tr>
</table>

### 🪟 Core capabilities

Processes, Performance, History, File locks, Connections, Services, Startup, Settings and About cover the essentials, with search, sorting, multi-select, batch actions, process-tree termination, light/dark/OLED pure black themes and 9 UI languages.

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
