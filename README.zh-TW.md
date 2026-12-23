<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX 標誌">

# ArgusX

**快速、現代、資訊豐富的 Windows 工作管理員**

[简体中文](README.md) · **繁體中文** · [English](README.en.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![平台](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#system-requirements)
[![授權條款](https://img.shields.io/badge/License-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](LICENSE)

[功能](#features) · [下載](#download) · [從原始碼建置](#build-from-source) · [快速鍵](#keyboard-shortcuts) · [文件](#documentation)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshot-dark.png">
  <img src="docs/images/screenshot-light.png" alt="ArgusX 處理程序頁，依名稱遞增排序的應用程式及其資源使用量。上方折線顯示最近一分鐘的 CPU、記憶體、磁碟、網路與 GPU 負載。">
</picture>

預覽圖為簡體中文介面。

ArgusX 以 Rust 直接呼叫 Windows 原生介面，使用 GPUI Kit 原生元件建構介面，圖表折線隨螢幕更新率連續移動。專案名稱取自希臘神話中的百眼巨人阿爾戈斯（Argus Panoptes）。

<a id="features"></a>

## ✨ 功能

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/processes-zh-TW-dark.svg"><img src="docs/images/features/processes-zh-TW-light.svg" width="390" alt="處理程序頁從依應用程式檢視切換到處理程序樹，再搜尋 code，篩選出 Visual Studio Code 及其子處理程序"></picture><br><b>處理程序</b>：依應用程式、處理程序樹或清單檢視，支援搜尋、排序與結束處理程序樹</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/performance-zh-TW-dark.svg"><img src="docs/images/features/performance-zh-TW-light.svg" width="390" alt="效能頁顯示 CPU 使用率、速度、溫度與功耗，以及每個效能核心與效率核心的折線"></picture><br><b>效能</b>：CPU 各核心、時脈、溫度與功耗，以及記憶體、磁碟、網路與 GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/history-zh-TW-dark.svg"><img src="docs/images/features/history-zh-TW-light.svg" width="390" alt="在歷程記錄頁的時間範圍清單中選擇 3 天，再先後按一下折線上的兩個時段，下方列出各時段最忙碌的處理程序"></picture><br><b>歷程記錄</b>：選擇時間範圍後按一下折線上的任意時刻，檢視當時最忙碌的處理程序</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/files-zh-TW-dark.svg"><img src="docs/images/features/files-zh-TW-light.svg" width="390" alt="將試算表檔案拖放至視窗後，對話方塊列出使用它的 Excel 與檔案總管，並結束其中一個處理程序"></picture><br><b>檔案使用狀況</b>：將檔案或資料夾拖放至視窗，列出使用它的處理程序</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/rules-zh-TW-dark.svg"><img src="docs/images/features/rules-zh-TW-light.svg" width="390" alt="以滑鼠右鍵按一下 HandBrake，將優先順序設為低，再開啟效率模式"></picture><br><b>快顯功能表</b>：設定優先順序、開啟效率模式，或新增規則於每次啟動時套用</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/ports-zh-TW-dark.svg"><img src="docs/images/features/ports-zh-TW-light.svg" width="390" alt="在連線頁搜尋 8080，找到接聽與連線該連接埠的處理程序，並中斷連線"></picture><br><b>連線與連接埠</b>：依連接埠尋找連線及所屬處理程序，可直接中斷</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>服務與啟動項目</b><br>啟動、停止或刪除服務並修改啟動類型，啟用、停用或刪除啟動項目</td>
<td width="50%" valign="top"><b>系統匣與監控</b><br>系統匣圖示即時顯示 CPU 使用率，桌面監控與工作列監控常駐顯示讀數；<kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> 隨時顯示或隱藏視窗</td>
</tr>
<tr>
<td width="50%" valign="top"><b>取代工作管理員</b><br>可<a href="docs/architecture/task-manager.md">取代 Windows 工作管理員</a>並回應 <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>（連結文件為簡體中文）；可執行新工作、重新啟動檔案總管</td>
<td width="50%" valign="top"><b>外觀與語言</b><br>Mica 材質，跟隨系統強調色與淺色、深色佈景主題；支援 9 種介面語言</td>
</tr>
<tr>
<td width="50%" valign="top"><b>應用程式內更新</b><br>穩定版與測試版通道，背景下載，可檢視更新內容</td>
<td width="50%" valign="top"><b>權限</b><br>以標準權限即可檢視全部處理程序；特殊權限服務與系統管理員執行可依需要開啟</td>
</tr>
</table>

<sub>© 2026 ArgusX contributors · 基於 <a href="https://github.com/Ray-lea/Argus">Argus</a>（© 2026 Argus contributors，AGPL-3.0-or-later）</sub>

<a id="download"></a>

## 📦 下載

[GitHub Releases](https://github.com/XLST-Qemu/ArgusX/releases)。

| 檔案 | 說明 |
| --- | --- |
| `ArgusX_<版本>_x64-setup.exe` / `ArgusX_<版本>_arm64-setup.exe` | **安裝版（建議）**。為所有使用者安裝至 `Program Files`，安裝與更新需要系統管理員授權，支援應用程式內更新。 |
| `ArgusX_<版本>_x64.exe` / `ArgusX_<版本>_arm64.exe` | **免安裝版**。單一檔案直接執行，與安裝版共用設定及歷程資料，不支援自動更新。 |
| `SHA256SUMS.txt` | 上述發行檔案的 SHA-256 總和檢查碼。 |

[程式碼簽署政策（Code signing policy）](#code-signing-policy) · [隱私權政策（簡體中文）](PRIVACY.md#简体中文)

<a id="system-requirements"></a>

## 💻 系統需求

- **作業系統**：Windows 10 22H2（組建 19045）及更新版本（含 Windows 11），支援 x64 與 ARM64 架構
- **圖形**：支援 DirectX 11 的圖形裝置與驅動程式

已驗證的系統版本、功能差異與權限需求詳見[相容範圍](docs/guide/hardware-data.md#系统兼容范围)（簡體中文）。

<a id="build-from-source"></a>

## 🔧 從原始碼建置

建置前需準備以下環境：

- Rust `stable-x86_64-pc-windows-msvc` 或 `stable-aarch64-pc-windows-msvc` 工具鏈（1.100.0 及以上）
- Node.js 26.13.1 及以上的 26.x 版本（亦支援 24.22.3 及以上的 24.x LTS）與 pnpm 12.18.0
- Visual Studio Build Tools（選取「使用 C++ 的桌面開發」工作負載）

在存放庫根目錄使用 PowerShell 執行：

```powershell
.\start.bat           # 開發模式：修改 Rust 與資源檔案後自動編譯並重新啟動；編譯失敗時保留目前執行個體
.\start.bat build     # 發行建置：產生 target\release\argusx.exe
```

程式碼檢查、安裝程式封裝與快取清理等命令，詳見[開發指南](docs/development/README.md)（簡體中文）。

<a id="keyboard-shortcuts"></a>

## 🔑 快速鍵

| 操作 | 按鍵 |
| --- | --- |
| 切換頁面 | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>8</kbd> |
| 下一個 / 上一個頁面 | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| 搜尋處理程序 | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| 暫時停止重新整理 | 按住 <kbd>Ctrl</kbd>，放開後恢復（處理程序頁、效能頁） |
| 開啟詳細資料 | <kbd>Enter</kbd> |
| 結束處理程序 | <kbd>Alt</kbd>+<kbd>E</kbd> 或 <kbd>Delete</kbd>（<kbd>Shift</kbd>+<kbd>Delete</kbd> 略過確認） |
| 顯示或隱藏視窗（全域） | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |

完整按鍵清單可在「設定 → 快速鍵 → 檢視快速鍵」中查看；更多操作說明見[使用指南](docs/guide/README.md)（簡體中文）。

<a id="documentation"></a>

## 📚 文件

| 文件 | 內容概覽 |
| --- | --- |
| [入門](docs/start/quick-start.md) | 快速入門、ArgusX 簡介、安裝與更新、與 Windows 工作管理員的比較 |
| [使用指南](docs/guide/README.md) | 介面與操作、背景常駐與快速鍵、設定說明、硬體資料的來源與限制 |
| [開發指南](docs/development/README.md) | 開發環境與命令、建置與快取機制、效能基準與測量方法 |
| [架構](docs/architecture/README.md) | 系統分層與資料流、技術選型、各模組職責 |
| [設計](docs/design/README.md) | 設計原則、折線動畫、視窗外觀與材質 |
| [已知問題](docs/known-issues.md) | 目前版本的已知限制 |
| [更新記錄](changelog/zh-TW.md) | 歷次版本的詳細變更 |

## 🤝 參與貢獻

歡迎提交問題與提取要求，參與前請先閱讀[貢獻指南](.github/CONTRIBUTING.md)（簡體中文）。安全漏洞請依[安全政策](.github/SECURITY.md)（簡體中文）私下回報。

## 🧭 路線圖

已完成的里程碑與完整規劃見[路線圖](docs/roadmap.md)（簡體中文），目前推進及規劃中的工作包括：

- [ ] **硬體感測器擴充**：透過官方 PawnIO 驅動程式持續擴大消費級硬體的感測器涵蓋範圍；詳見[硬體支援範圍](docs/guide/hardware-data.md)（簡體中文）。
- [ ] **快速鍵擴充**：區分左右輔助按鍵，支援僅由輔助按鍵或兩個一般按鍵組成的組合。

## 🙏 致謝

ArgusX 建構於以下開放原始碼專案之上，謹致謝忱：

| 專案 | 用途 |
| --- | --- |
| [Argus](https://github.com/Ray-lea/Argus) | Upstream Windows Task Manager (`AGPL-3.0-or-later`, © 2026 Argus contributors) |
| [GPUI Kit](https://gpui-kit.com/) | 原生桌面元件、視窗、表格與折線 |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows 原生介面的 Rust 繫結 |
| [Biome](https://biomejs.dev/)、[NSIS](https://nsis.sourceforge.io/) | 開發檢查與 Windows 封裝 |
| [serde](https://serde.rs/)、[reqwest](https://github.com/seanmonstar/reqwest) 等 Rust crate | 序列化、網路請求等基礎功能 |
| [PawnIO](https://pawnio.eu/)、[PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | 選用核心感測器所使用的簽署驅動程式與擷取模組 |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core)、[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)、[GNR-SMU](https://github.com/Kyworn/gnr-smu) | AMD SMU 表等 CPU 暫存器配置參考 |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library)、[AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | 顯示卡遙測介面 |

全部第三方元件及其授權條款聲明見 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)。

## 📄 授權條款

ArgusX 為自由軟體，依據 [GNU Affero General Public License](LICENSE) 第 3 版或任何更新版本（`AGPL-3.0-or-later`）發布。

<div align="center">
<br>
<sub>ArgusX · Windows 工作管理員 · © 2026 Argus contributors</sub>
</div>
