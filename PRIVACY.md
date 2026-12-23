# 隐私策略 / Privacy policy

[简体中文](#简体中文) · [English](#english)

## 简体中文

ArgusX 在本机处理进程、硬件、网络连接与资源占用数据，设置、历史记录（默认保留 30 天）和诊断日志保存在本机。ArgusX 不内置使用行为遥测、广告追踪或自动崩溃上报，也不会自动上传进程列表、命令行、账户名、文件内容或历史记录。

### 联网功能与控制

| 功能 | 何时联网、访问对象与发送内容 | 控制方式 |
| --- | --- | --- |
| 检查与下载更新 | 当 `resources/app.json` 中的 `updater.pubkey` 为空（默认状态）时，应用内更新检查处于禁用状态，不会发起任何更新请求。配置公钥构建后，默认在启动约 1 分钟后及此后每天通过 `repository` 指向的 GitHub Releases（及可选配置的镜像或代理 `gh-proxy.com`、`gh-proxy.org`、`ghfast.top`）获取更新清单和安装包。接收请求的服务可获知 IP 地址、请求时间、资源地址和 `ArgusX/<版本>` User-Agent。 | 在“设置 → 更新”关闭“自动检查更新”后，仅手动检查触发新的检查；选择“下载线路 → 仅连接 GitHub”可停用代理回退，也可指定代理。 |
| 安装或升级 PawnIO | 手动开启内核传感器并授权安装或升级驱动时，根据需要从 PawnIO 官方 GitHub Releases 及其文件分发域名下载安装包；接收请求的服务可获知 IP 地址、请求时间、文件地址和 ArgusX 版本。 | 内核传感器为可选功能；保持关闭即可避免此下载。恢复已保存的设置不会自动下载安装驱动。 |
| 外部链接与反馈 | 单击项目仓库、上游仓库、发布页或 PawnIO 官网链接时，由浏览器打开对应网页。提交 Issue、日志或截图时，接收方获得主动提交的内容及相应账号信息。 | 由用户主动打开链接、选择附件并提交。日志可能包含系统与硬件信息，以及与故障有关的实际路径（含用户目录名称）；提交前可检查并删去敏感内容。公开 Issue 及其附件可被其他人查看。 |

第三方服务按各自的隐私规则处理请求数据：

- GitHub 的更新下载、PawnIO 安装包下载及 Issue 反馈：[GitHub 隐私声明](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement)。
- `gh-proxy.com` 与目前跳转至该站的 `gh-proxy.org`：[GH-Proxy 隐私政策](https://gh-proxy.com/privacy)。`ghfast.top` 的服务说明见[运营方网站](https://ghfast.top/)；其他自定义镜像或代理由其运营方公布隐私规则。可通过“仅连接 GitHub”避免向更新代理发送请求。

操作说明见[更新设置](docs/guide/settings/updates.md)和[内核传感器](docs/guide/settings/kernel-sensors.md)。隐私问题可通过 [GitHub Issues](https://github.com/XLST-Qemu/ArgusX/issues) 联系维护者。

## English

ArgusX processes information about processes, hardware, network connections, and resource usage locally. Settings, history (kept for 30 days by default), and diagnostic logs stay on the device. ArgusX includes no usage telemetry, advertising trackers, or automatic crash reporting, and does not automatically upload process lists, command lines, account names, file contents, or history.

### Network features and controls

| Feature | When it connects, recipients, and data sent | Controls |
| --- | --- | --- |
| Update checks and downloads | When `updater.pubkey` in `resources/app.json` is empty (the default), in-app update checks are disabled and make no network requests. In builds configured with a public key, ArgusX checks about 1 minute after launch and then daily against the configured `repository` GitHub Releases (plus any configured mirrors or proxies `gh-proxy.com`, `gh-proxy.org`, and `ghfast.top`). Services receiving requests can see the IP address, request time, resource URL, and `ArgusX/<version>` User-Agent. | Turn off Settings → Updates → Check for updates automatically to make subsequent checks manual. Select Download source → GitHub only to disable proxy fallback, or choose a proxy. |
| PawnIO installation or upgrade | When kernel sensors are manually enabled and driver installation or upgrade is authorized, ArgusX downloads required installers from PawnIO's official GitHub Releases and asset delivery domains. Services receiving requests can see the IP address, request time, file URL, and ArgusX version. | Kernel sensors are optional; leaving them off avoids this download. Restoring saved settings does not automatically download or install drivers. |
| External links and feedback | Clicking repository, upstream repository, release, or PawnIO links opens the browser. Submitting issues, logs, or screenshots shares the submitted content and associated account information with the recipient. | The user opens links, selects attachments, and submits content. Logs may contain system and hardware information and paths involved in failures, including user directory names; sensitive content can be reviewed and removed before submission. Public issues and their attachments are visible to others. |

Third-party services handle request data under their own privacy rules:

- GitHub update downloads, PawnIO installer downloads, and issue reports: [GitHub Privacy Statement](https://docs.github.com/en/site-policy/privacy-policies/github-general-privacy-statement).
- `gh-proxy.com` and `gh-proxy.org`, which currently redirects there: [GH-Proxy Privacy Policy](https://gh-proxy.com/privacy). See the [operator's website](https://ghfast.top/) for `ghfast.top` service information; custom mirror or proxy operators publish their own privacy rules. Selecting GitHub only avoids sending update requests to proxies.

See [update settings](docs/guide/settings/updates.md) and [kernel sensors](docs/guide/settings/kernel-sensors.md) for instructions (in Chinese). Contact the maintainers through [GitHub Issues](https://github.com/XLST-Qemu/ArgusX/issues) about privacy.
