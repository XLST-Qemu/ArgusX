<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX 标志">

# ArgusX

**快速、纯粹、面向进阶用户的原生 Windows 任务管理器**

**简体中文** · [繁體中文](README.zh-TW.md) · [English](README.en.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![平台](https://img.shields.io/badge/%E5%B9%B3%E5%8F%B0-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#-系统要求)
[![许可证](https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF%E8%AF%81-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](LICENSE)

[特性](#-特性) · [下载](#-下载) · [从源码构建](#-从源码构建) · [自定义发布与更新配置](#-自定义发布与更新配置) · [快捷键](#-快捷键) · [开源致谢与许可证](#-开源致谢与许可证)

</div>

<br>

<img src="docs/images/screenshot-black.png" width="1000" alt="ArgusX 进程页（OLED 纯黑主题），显示按应用分组的进程、顶部资源概览与进程详情。">

<br>

**ArgusX** 是一款专注于纯粹、极速系统诊断与进程管理体验的原生 Windows 任务管理器，基于开源项目 [Argus](https://github.com/Ray-lea/Argus)（`AGPL-3.0-or-later`）精简与演进而来。ArgusX 采用 Rust 直接调用 Windows 原生接口，基于 GPUI Kit 原生组件构建界面，在保持低开销与高帧率的同时，内置调度治理、DPC／ISR 延迟分析、显存专项、内存清理与内存卫士、内存时序、XLST-ACE 协同、四合一深度检视与三段式启动项管理等进阶工具。

## ✨ 特性

### 🚀 ArgusX 独有增强

> 以下功能为 ArgusX 在 Argus 之上的增强，截图均为软件内置的 OLED 纯黑主题。

<table>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/governor-zh-CN.png" width="390" alt="调度器页面：XLST-ACE 协同、配置槽位、按进程规则与治理日志"><br><b>调度器与游戏模式</b>：4 套配置槽位与按进程规则，支持优先级、亲和性、CPU Sets、效率模式、IO／内存优先级、Job Object 硬性 CPU／内存配额、条件延迟触发、核心隔离与绑核掩码；内置三级阶梯 ProBalance、游戏模式无损回滚、预演模式与治理日志，并自动检测 XLST-ACE 运行状态，遇冲突自动让权或一键联动。</td>
<td width="50%" valign="top"><img src="docs/images/features/dpc-zh-CN.gif" width="390" alt="DPC 延迟页面：实时 ISR、DPC、Timer DPC、Threaded DPC 与调度器唤醒延迟"><br><b>DPC / ISR 延迟</b>：可见期间自动预热 ETW 跟踪，实时呈现 ISR、DPC、Timer DPC、Threaded DPC 与调度器唤醒延迟；按驱动与例程归因，提供警告／严重阈值、事件统计、历史回溯与 DPC/Timer Fix 优化入口，离开页面即停止采集。</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/vram-zh-CN.gif" width="390" alt="显存页面：构成拆解、趋势曲线与每进程趋势及峰值"><br><b>显存专项</b>：自适应识别独显与核显共享预算，提供显存构成拆解、页内趋势与峰值标记、每进程趋势与峰值（默认折叠）、安全释放显存、显存压力提醒，并与关注进程联动。</td>
<td width="50%" valign="top"><img src="docs/images/features/memory-zh-CN.gif" width="390" alt="内存清理页面：内存构成、清理预设、清理项目与内存卫士"><br><b>内存清理与内存卫士</b>：物理内存构成与可回收缓存概览，温和／深度／仅工作集／自定义预设，清理项目逐项可控并标注风险；内存卫士在持续高占用时自动修剪后台工作集，支持水位／定时自动清理、快捷键一键释放与 XLST-ACE 让权。</td>
</tr>
<tr>
<td width="50%" valign="top"><img src="docs/images/features/memory-timing-zh-CN.png" width="390" alt="内存时序页面：频率、时序小参、PMIC 与模组信息"><br><b>内存时序</b>：读取 DDR5 SPD／PMIC 与 AMD UMC 信息，展示内存频率、FCLK／UCLK、主时序与小参、刷新与第三时序、PMIC 电压／电流／功率、颗粒与模组信息及温度状态，支持一键刷新与原始数据视图。</td>
<td width="50%" valign="top"><img src="docs/images/features/processes-zh-CN.gif" width="390" alt="进程页面：按应用、进程树与列表切换并搜索进程"><br><b>进程管理与四合一检视</b>：按应用／进程树／列表查看，支持 Windows／拼音名称排序、浏览器子进程描述、多选与批量操作、结束前确认、Esc 最小化、关注进程最多 100 项与进程分布矩形树图；四合一深度检视可查看线程、DLL 模块、虚拟内存映射与同步锁等待链（死锁／挂起窗口检测），并支持工作集修剪与 IFEO 零开销程序拦截。</td>
</tr>
</table>

### 🧩 更多独有与增强能力

<table>
<tr>
<td width="50%" valign="top"><b>三段式启动项与计划任务</b><br>按登录项／服务／计划任务分类，覆盖 32/64 位注册表、启动文件夹、应用包、自启服务（跨重启记忆原启动类型）与计划任务（含触发器列），支持缺失文件检测与一键修复。</td>
<td width="50%" valign="top"><b>服务、连接与 USB 设备</b><br>服务页支持拼音首字母定位；连接页按端口查找并断开连接；磁盘页显示 USB 连接速率与 USB 桥接 NVMe 健康信息。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>替换系统任务管理器</b><br>可替换系统任务管理器并响应 Ctrl+Shift+Esc，支持受保护目录单文件缺失检测与一键修复。</td>
<td width="50%" valign="top"><b>轻量原生托盘与外观</b><br>原生 Win32 托盘图标实时显示 CPU 占用并支持右键菜单，可隐藏托盘图标；提供浅色、深色、OLED 纯黑、Mica 材质与 9 种界面语言。</td>
</tr>
<tr>
<td width="50%" valign="top"><b>可配置更新与按需权限</b><br>通过 resources/app.json 配置自有仓库与 Minisign 公钥，未配置时完全离线；启用可选特权服务后，主界面无需提权即可执行系统级操作。</td>
<td width="50%" valign="top"><b>细节体验</b><br>进程右键规则与优先级调整、多选与批量操作、浏览器子进程描述、结束前确认、Esc 最小化、服务拼音首字母定位、关注进程最多 100 项、进程分布矩形树图、名称排序（Windows／拼音）、隐藏托盘图标与任务计划触发器列等。</td>
</tr>
</table>

### 🪟 基础能力

进程、性能、历史回溯、文件占用、连接与端口、服务、启动项、设置与关于等基础页面一应俱全，支持搜索、排序、多选、批量操作、结束进程树、浅色／深色／OLED 纯黑主题与 9 种界面语言。

## 📦 下载

全部发布包与校验文件见 [GitHub Releases](https://github.com/XLST-Qemu/ArgusX/releases)。

| 文件 | 说明 |
| --- | --- |
| `ArgusX_<版本>_x64-setup.exe` / `ArgusX_<版本>_arm64-setup.exe` | **安装版（推荐）**。为所有用户安装至 `Program Files`，安装与更新需管理员授权。 |
| `ArgusX_<版本>_x64.exe` / `ArgusX_<版本>_arm64.exe` | **免安装版**。单文件直接运行，与安装版共用设置与历史数据。 |
| `SHA256SUMS.txt` | 上述发布文件的 SHA-256 校验值。 |

[隐私策略](PRIVACY.md#简体中文)

## 💻 系统要求

- **操作系统**：Windows 10 22H2（内部版本 19045）及以上版本（含 Windows 11），支持 x64 与 ARM64 架构
- **图形**：支持 DirectX 11 的图形设备与驱动

已验证的系统版本、功能差异与权限要求详见[兼容范围](docs/guide/hardware-data.md#系统兼容范围)。

## 🔧 从源码构建

构建前需准备以下环境：

- Rust `stable-x86_64-pc-windows-msvc` 或 `stable-aarch64-pc-windows-msvc` 工具链（1.100.0 及以上）
- Node.js 26.13.1 及以上的 26.x 版本（亦支持 24.22.3 及以上的 24.x LTS）与 pnpm 12.18.0
- Visual Studio Build Tools（勾选“使用 C++ 的桌面开发”工作负载）

在仓库根目录下使用 PowerShell 运行：

```powershell
.\start.bat           # 开发模式：Rust 与资源文件修改后自动编译并重启，编译失败时保留当前实例
.\start.bat build     # 发布构建：生成 target\release\argusx.exe
```

代码检查、打包安装程序与清理缓存等更多命令，请参阅[开发指南](docs/development/README.md)。

## ⚙️ 自定义发布与更新配置

仓库中的 `resources/app.json` 是自建发布与更新通道的唯一配置入口：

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

- `repository`：关于页的 GitHub 仓库入口，以及默认的 GitHub Releases 更新清单与安装包下载地址。
- `updater.pubkey`：用于校验发布清单与安装包的 Minisign 公钥。默认为空字符串（`""`），此时应用内更新检查处于禁用状态，不会连接任何上游服务器。
- `updater.feeds` / `updater.downloads`（可选）：自定义更新清单镜像前缀（如 `https://updates.example.com`）与安装包下载镜像前缀。

## 🔑 快捷键

| 操作 | 按键 |
| --- | --- |
| 切换页面 | <kbd>Ctrl</kbd>+<kbd>1</kbd> … <kbd>Ctrl</kbd>+<kbd>9</kbd> / <kbd>Ctrl</kbd>+<kbd>0</kbd> |
| 下一个 / 上一个页面 | <kbd>Ctrl</kbd>+<kbd>Tab</kbd> / <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Tab</kbd> |
| 搜索进程 | <kbd>Ctrl</kbd>+<kbd>F</kbd> |
| 临时暂停刷新 | 按住 <kbd>Ctrl</kbd>，松开后恢复（进程页、性能页） |
| 打开详细信息 | <kbd>Enter</kbd> |
| 结束进程 | <kbd>Alt</kbd>+<kbd>E</kbd> 或 <kbd>Delete</kbd>（<kbd>Shift</kbd>+<kbd>Delete</kbd> 跳过确认） |
| 显示或隐藏窗口（全局） | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Esc</kbd> |
| 切换游戏模式（全局） | <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>G</kbd> |

完整按键列表可在“设置 → 快捷键 → 查看快捷键”中查看，更多操作说明请参阅[使用指南](docs/guide/README.md)。

## 📚 文档

| 文档 | 内容概览 |
| --- | --- |
| [入门](docs/start/quick-start.md) | 快速入门、安装与更新、与系统任务管理器的对比 |
| [使用指南](docs/guide/README.md) | 界面与操作、后台常驻与快捷键、设置说明、硬件数据的来源与限制 |
| [开发指南](docs/development/README.md) | 开发环境与命令、构建与缓存机制、性能基线与测量方法 |
| [架构](docs/architecture/README.md) | 系统分层与数据流、技术栈选型、各模块职责 |
| [设计](docs/design/README.md) | 设计原则、曲线动画实现、窗口外观与材质 |
| [已知问题](docs/known-issues.md) | 当前版本的已知限制 |
| [更新日志](changelog/zh-CN.md) | 历次版本的详细变更 |

## 🙏 开源致谢与许可证

ArgusX 是基于开源项目 **[Argus](https://github.com/Ray-lea/Argus)**（© 2026 Argus contributors）修改衍生的自由软件，遵循 [GNU Affero General Public License](LICENSE) 第 3 版或任何更高版本（`AGPL-3.0-or-later`）发布。谨向原项目作者与全体贡献者致以诚挚感谢。

同时感谢以下上游开源项目：

| 项目 | 用途 |
| --- | --- |
| [Argus](https://github.com/Ray-lea/Argus) | 上游开源 Windows 任务管理器基础架构与设计（`AGPL-3.0-or-later`） |
| [GPUI Kit](https://gpui-kit.com/) | 原生桌面组件、窗口、表格与曲线 |
| [windows-rs](https://github.com/microsoft/windows-rs) | Windows 原生接口的 Rust 绑定 |
| [Biome](https://biomejs.dev/)、[NSIS](https://nsis.sourceforge.io/) | 开发检查与 Windows 打包 |
| [serde](https://serde.rs/)、[reqwest](https://github.com/seanmonstar/reqwest) 等 Rust crate | 序列化、网络请求等基础功能 |
| [PawnIO](https://pawnio.eu/)、[PawnIO.Modules](https://github.com/namazso/PawnIO.Modules) | 可选内核传感器所用的签名驱动与采集模块 |
| [ZenStates-Core](https://github.com/irusanov/ZenStates-Core)、[LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor)、[GNR-SMU](https://github.com/Kyworn/gnr-smu) | AMD SMU 表等 CPU 寄存器布局参考 |
| [Intel IGCL](https://github.com/intel/drivers.gpu.control-library)、[AMD ADL](https://github.com/GPUOpen-LibrariesAndSDKs/display-library) | 显卡遥测接口 |

全部第三方组件及其许可证声明见 [THIRD-PARTY-NOTICES.txt](THIRD-PARTY-NOTICES.txt)。

<div align="center">
<br>
<sub>© 2026 ArgusX contributors · 基于 <a href="https://github.com/Ray-lea/Argus">Argus</a>（© 2026 Argus contributors，AGPL-3.0-or-later）</sub>
</div>
