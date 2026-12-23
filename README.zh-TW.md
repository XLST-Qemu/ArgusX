<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX 標誌">

# ArgusX

**快速、純粹、面向進階使用者的原生 Windows 工作管理員**

[简体中文](README.md) · **繁體中文** · [English](README.en.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![平台](https://img.shields.io/badge/Platform-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#system-requirements)
[![授權條款](https://img.shields.io/badge/License-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](LICENSE)

[功能](#features) · [下載](#download) · [從原始碼建置](#build-from-source) · [快速鍵](#keyboard-shortcuts) · [文件](#documentation)

</div>

<br>

<img src="docs/images/screenshot-black.png" width="1000" alt="ArgusX 處理程序頁（OLED 純黑主題），顯示依應用程式分組的處理程序、頂部資源概覽與處理程序詳細資料。">

<br>

**ArgusX** 是一款專注於純粹、極速系統診斷與處理程序管理體驗的原生 Windows 工作管理員，基於開源專案 [Argus](https://github.com/Ray-lea/Argus)（`AGPL-3.0-or-later`）精簡與演進而來。ArgusX 以 Rust 直接呼叫 Windows 原生介面，並以 GPUI Kit 原生元件建構介面，在維持低開銷與高幀率的同時，內建排程治理、DPC／ISR 延遲分析、VRAM 專項、記憶體清理與記憶體衛士、記憶體時序、XLST-ACE 協同、四合一深度檢視與三段式啟動項目管理等進階工具。

## ✨ 功能

### 🚀 ArgusX 獨有增強

> 以下功能為 ArgusX 在 Argus 之上的增強，截圖均為軟體內建的 OLED 純黑主題（介面為簡體中文）。

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/governor-zh-CN.png" width="390" alt="排程器頁面：XLST-ACE 協同、設定槽位、依處理程序規則與治理記錄"><br><b>排程器與遊戲模式</b>：4 套設定槽位與依處理程序規則，支援優先順序、親和性、CPU Sets、效率模式、IO／記憶體優先順序、Job Object 硬性 CPU／記憶體配額、條件延遲觸發、核心隔離與綁核遮罩；內建三級階梯 ProBalance、遊戲模式無損回滾、預演模式與治理記錄，並自動偵測 XLST-ACE 執行狀態，遇衝突自動讓權或一鍵聯動。</td>
<td width="50%" valign="top"><img src="docs/images/features/dpc-zh-CN.gif" width="390" alt="DPC 延遲頁面：即時 ISR、DPC、Timer DPC、Threaded DPC 與排程器喚醒延遲"><br><b>DPC / ISR 延遲</b>：可見期間自動預熱 ETW 追蹤，即時呈現 ISR、DPC、Timer DPC、Threaded DPC 與排程器喚醒延遲；依驅動程式與常式歸因，提供警告／嚴重閾值、事件統計、歷史回溯與 DPC/Timer Fix 最佳化入口，離開頁面即停止擷取。</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/vram-zh-CN.gif" width="390" alt="VRAM 頁面：構成拆解、趨勢曲線與每處理程序趨勢及峰值"><br><b>VRAM 專項</b>：自適應識別獨立顯卡與內顯共享預算，提供 VRAM 構成拆解、頁內趨勢與峰值標記、每處理程序趨勢與峰值（預設摺疊）、安全釋放 VRAM、VRAM 壓力提醒，並與關注處理程序聯動。</td>
<td width="50%" valign="top"><img src="docs/images/features/memory-zh-CN.gif" width="390" alt="記憶體清理頁面：記憶體構成、清理預設、清理項目與記憶體衛士"><br><b>記憶體清理與記憶體衛士</b>：實體記憶體構成與可回收快取概覽，溫和／深度／僅工作集／自訂預設，清理項目逐項可控並標註風險；記憶體衛士在持續高佔用時自動修剪背景工作集，支援水位／定時自動清理、快速鍵一鍵釋放與 XLST-ACE 讓權。</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/memory-timing-zh-CN.png" width="390" alt="記憶體時序頁面：頻率、時序小參、PMIC 與模組資訊"><br><b>記憶體時序</b>：讀取 DDR5 SPD／PMIC 與 AMD UMC 資訊，展示記憶體頻率、FCLK／UCLK、主時序與小參、刷新與第三時序、PMIC 電壓／電流／功率、顆粒與模組資訊及溫度狀態，支援一鍵重新整理與原始資料檢視。</td>
<td width="50%" valign="top"><img src="docs/images/features/processes-zh-CN.gif" width="390" alt="處理程序頁面：依應用程式、處理程序樹與清單切換並搜尋處理程序"><br><b>處理程序管理與四合一深度檢視</b>：依應用程式／處理程序樹／清單檢視，支援 Windows／拼音名稱排序、瀏覽器子處理程序描述、多選與批次操作、結束前確認、Esc 最小化、關注處理程序最多 100 項與處理程序分布矩形樹圖；四合一深度檢視可查看執行緒、DLL 模組、虛擬記憶體對應與同步鎖等待鏈（死鎖／懸置視窗偵測），並支援工作集修剪與 IFEO 零開銷程式攔截。</td>
</tr>
</table>

### 🧩 更多獨有與增強能力

<table>
<tr>
<td width="50%" valign="top"><b>三段式啟動項目與排程工作</b><br>依登入項目／服務／排程工作分類，涵蓋 32/64 位元登錄檔、啟動資料夾、應用程式套件、自啟服務（跨重啟記憶原啟動類型）與排程工作（含觸發程序欄），支援遺失檔案偵測與一鍵修復。</td>
<td width="50%" valign="top"><b>服務、連線與 USB 裝置</b><br>服務頁支援拼音首字母定位；連線頁依連接埠尋找並中斷連線；磁碟頁顯示 USB 連線速率與 USB 橋接 NVMe 健康資訊。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>取代系統工作管理員</b><br>可取代系統工作管理員並回應 Ctrl+Shift+Esc，支援受保護目錄單一檔案遺失偵測與一鍵修復。</td>
<td width="50%" valign="top"><b>輕量原生系統匣與外觀</b><br>原生 Win32 系統匣圖示即時顯示 CPU 佔用並支援右鍵選單，可隱藏系統匣圖示；提供淺色、深色、OLED 純黑、Mica 材質與 9 種介面語言。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>可設定更新與按需權限</b><br>透過 resources/app.json 設定自有儲存庫與 Minisign 公鑰，未設定時完全離線；啟用可選特權服務後，主介面無需提權即可執行系統級操作。</td>
<td width="50%" valign="top"><b>細節體驗</b><br>處理程序右鍵規則與優先順序調整、多選與批次操作、瀏覽器子處理程序描述、結束前確認、Esc 最小化、服務拼音首字母定位、關注處理程序最多 100 項、處理程序分布矩形樹圖、名稱排序（Windows／拼音）、隱藏系統匣圖示與排程工作觸發程序欄等。</td>
</tr>
</table>

### 🪟 基礎能力

處理程序、效能、歷史回溯、檔案佔用、連線與連接埠、服務、啟動項目、設定與關於等基礎頁面一應俱全，支援搜尋、排序、多選、批次操作、結束處理程序樹、淺色／深色／OLED 純黑主題與 9 種介面語言。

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
