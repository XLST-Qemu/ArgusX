<div align="center">

<img src="resources/logo.svg" width="112" height="112" alt="ArgusX 标志">

# ArgusX

**快速、纯粹、信息丰富的原生 Windows 任务管理器**

**简体中文** · [繁體中文](README.zh-TW.md) · [English](README.en.md) · [Español](README.es.md) · [Deutsch](README.de.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Français](README.fr.md) · [Русский](README.ru.md)

[![平台](https://img.shields.io/badge/%E5%B9%B3%E5%8F%B0-Windows%2010%20%2F%2011%20(x64%20%C2%B7%20ARM64)-0078D4)](#-系统要求)
[![许可证](https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF%E8%AF%81-AGPL--3.0--or--later-A42E2B?logo=gnu&logoColor=white)](LICENSE)

[特性](#-特性) · [下载](#-下载) · [从源码构建](#-从源码构建) · [自定义发布与更新配置](#-自定义发布与更新配置) · [快捷键](#-快捷键) · [开源致谢与许可证](#-开源致谢与许可证)

</div>

<br>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/screenshot-dark.png">
  <img src="docs/images/screenshot-light.png" alt="ArgusX 进程页，按名称升序排列的应用及其资源占用。上方曲线展示最近一分钟的 CPU、内存、磁盘、网络与 GPU 负载。">
</picture>

<br>

**ArgusX** 是一款专注于纯粹、极速系统诊断与进程管理体验的原生 Windows 任务管理器，基于开源项目 [Argus](https://github.com/Ray-lea/Argus)（`AGPL-3.0-or-later`）精简与演进而来。ArgusX 采用 Rust 直接调用 Windows 原生接口，基于 GPUI Kit 原生组件构建界面，移除了非任务管理器核心的浮窗挂件、任务栏挂件与推广提醒，专注于低开销、高帧率的实时监控与系统控制。

## ✨ 特性

<table>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/processes-zh-CN-dark.svg"><img src="docs/images/features/processes-zh-CN-light.svg" width="390" alt="进程页从按应用视图切换到进程树，再搜索 code，筛选出 Visual Studio Code 及其子进程"></picture><br><b>进程</b>：按应用、进程树或列表查看，支持搜索、排序与结束进程树</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/performance-zh-CN-dark.svg"><img src="docs/images/features/performance-zh-CN-light.svg" width="390" alt="性能页显示 CPU 利用率、速度、温度与功耗，以及每个性能核与能效核的曲线"></picture><br><b>性能</b>：CPU 每核心、频率、温度与功耗，以及内存、磁盘、网络与 GPU</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/history-zh-CN-dark.svg"><img src="docs/images/features/history-zh-CN-light.svg" width="390" alt="在历史页的时间范围列表中选择 3 天，再先后单击曲线上的两个时段，下方列出各时段最忙的进程"></picture><br><b>历史回溯</b>：选择时间范围后单击曲线上的任意时刻，查看当时最忙的进程</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/files-zh-CN-dark.svg"><img src="docs/images/features/files-zh-CN-light.svg" width="390" alt="将表格文件拖入窗口后，对话框列出占用它的 Excel 与资源管理器，并结束其中一个进程"></picture><br><b>文件占用</b>：将文件或文件夹拖入窗口，列出占用它的进程</td>
</tr>
<tr>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/rules-zh-CN-dark.svg"><img src="docs/images/features/rules-zh-CN-light.svg" width="390" alt="右键单击 HandBrake，将优先级设为低，再开启效率模式"></picture><br><b>右键调整</b>：设置优先级、开启效率模式，或添加规则在每次启动时应用</td>
<td width="50%" valign="top"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/images/features/ports-zh-CN-dark.svg"><img src="docs/images/features/ports-zh-CN-light.svg" width="390" alt="在连接页搜索 8080，找到监听该端口与连接该端口的进程，并断开连接"></picture><br><b>连接与端口</b>：按端口查找连接及所属进程，可直接断开</td>
</tr>
</table>

<table>
<tr>
<td width="50%" valign="top"><b>调度、Job 硬限额与三级 ProBalance</b><br>支持 CPU 亲和性、CPU Sets、Job Object 硬性 CPU／内存配额、条件延迟触发规则、4 套配置槽位、游戏模式无损回滚、预演模式与治理日志，以及三级阶梯动态抑制</td>
<td width="50%" valign="top"><b>四合一深度检视与内存／程序治理</b><br>统一检视线程、已加载 DLL 模块、虚拟内存映射与同步锁等待链（死锁／挂起窗口检测）；支持工作集修剪、自动内存卫士与 IFEO 零开销程序拦截</td>
</tr>
<tr>
<td width="50%" valign="top"><b>XLST-ACE 协同与防冲突</b><br>自动检测 <code>XLST-ACE</code> 运行状态、算法绑核规则、核心隔离、游戏模式与自动清内存配置，遇冲突自动让权并提供一键联动入口</td>
<td width="50%" valign="top"><b>秒开级 DPC / ISR 延迟与显存专项</b><br>可见期间自动预热内核中断与 DPC 跟踪并归因至具体驱动模块；独立显存页自适应识别独显与核显共享预算并接入历史曲线</td>
</tr>
<tr>
<td width="50%" valign="top"><b>服务与三段式全范围启动项</b><br>按“登录项 / 服务 / 计划任务”分类管理 32/64 位注册表、启动文件夹、应用包、自启服务（跨重启记忆原启动类型）与计划任务，支持缺失文件检测</td>
<td width="50%" valign="top"><b>轻量原生系统托盘与纯黑外观</b><br>原生 Win32 托盘图标实时显示 CPU 占用并支持右键菜单；支持浅色、深色、OLED 纯黑外观、Mica 材质与 9 种界面语言</td>
</tr>
<tr>
<td width="50%" valign="top"><b>替换任务管理器与容错恢复</b><br>可<a href="docs/architecture/task-manager.md">替换系统任务管理器</a>并响应 <kbd>Ctrl</kbd>+<kbd>Shift</kbd>+<kbd>Esc</kbd>，支持受保护目录单文件缺失检测与一键修复</td>
<td width="50%" valign="top"><b>可配置更新通道与按需权限</b><br>通过 <code>resources/app.json</code> 配置自有仓库与 Minisign 公钥（未配置时完全离线）；启用特权服务后无需提权主界面即可执行系统级操作</td>
</tr>
</table>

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
