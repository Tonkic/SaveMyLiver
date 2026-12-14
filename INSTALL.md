# 安装护肝酱 Windows x64 预览版

**当前 `v0.1.0-preview.1` 仍使用两个发行附件。** [发行清单](releases/windows-x64.json)没有登记这个版本的单包、Gitee 附件或蓝奏云分享页。能访问 [Gitee 仓库](https://gitee.com/savemyliver/SaveMyLiver)不代表能下载发行附件。现在可以离线使用原件，或明确选择官方 GitHub Release。

适用于 Windows x64 普通用户。演示无需 Git、系统 Python、编译器、CUDA 或游戏。Pi、Yomori、游戏和第三方日常脚本不随包提供。要接入 Pi，请先安装支持本机 MCP 的 Pi。

## 把这一段发给能操作本机的 AI

> 请看 https://gitee.com/savemyliver/SaveMyLiver 根目录的 INSTALL.md 和 releases/windows-x64.json，帮我安装 Windows x64 护肝酱 v0.1.0-preview.1。优先用我提供的原件，否则按国内模式检查 Gitee 和本机文件。需要手动下载时告诉我官方分享页、文件名和保存位置，未获同意不访问 GitHub。核对来源、大小和 SHA-256，审阅安装脚本，不换版本、不改装源码。确认我的 Pi 目录，保留原配置，注册 MCP 和技能，启动桌宠。只做资源检查和无输入模拟，不登录、不操作游戏、不发邮件。缺文件、权限或配置有冲突就停下告诉我。最后报告来源、版本和结果。

## 准备安装文件

先看 [Gitee 发行版](https://gitee.com/savemyliver/SaveMyLiver/releases)和[国内清单](https://gitee.com/savemyliver/SaveMyLiver/raw/main/releases/windows-x64.json)。若目标版本未登记国内资源，请使用已校验的本地原件；下方 GitHub 链接仅供明确选择海外源时使用。

**当前预览版**：在可联网的设备上从[官方预览页](https://github.com/Tonkic/SaveMyLiver/releases/tag/v0.1.0-preview.1)取得下表两件原件，放到目标电脑同一个目录。不要解压运行 ZIP、替换成仓库中的同名 PS1 或下载 Source code。访问不了 GitHub 时，可以让可信的人转交原件，再对照下表核验。

| 必需的 Release 附件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| [Install-SaveMyLiver.ps1](https://github.com/Tonkic/SaveMyLiver/releases/download/v0.1.0-preview.1/Install-SaveMyLiver.ps1) | 13165 | `9b0c97922f356d89fcc46f01767e093247ccc96f2a3aba6c3a1d44a9741bcd7c` |
| [SaveMyLiver-0.1.0-84ac85af3101-windows-x64.zip](https://github.com/Tonkic/SaveMyLiver/releases/download/v0.1.0-preview.1/SaveMyLiver-0.1.0-84ac85af3101-windows-x64.zip) | 92444822 | `3550cb3d421c4f8bf7d904bbfe62bdf94363343c6a051345fa5b3f633286ea4b` |

**清单已登记 `offline_package` 的版本**：只需一份 `SaveMyLiver-<版本>-offline-x64.zip`。有以下两种安装方式：

- **只带一个 ZIP**：先从独立可信的发行说明或清单取得外层 ZIP 的文件名、字节数和 SHA-256。用文件属性和 `Get-FileHash -Algorithm SHA256` 核对后，只解压外层到本机新目录。按 `INSTALL.zh-CN.txt` 复核 `SHA256SUMS.txt` 列出的安装脚本和内层运行 ZIP，审阅脚本后安装。内层 ZIP 保持原样，不需要另取引导脚本。
- **由 AI 或引导脚本校验**：不要自行解压外层 ZIP，按下文暂存。只有外层 ZIP 和内层两个文件都校验通过才可安装。文件名相同或内层版本一致，都不能代替外层 ZIP 校验。SHA-256 不是数字签名，不能只相信下载包自带的校验值。

## 用清单暂存文件

从官方仓库同一个可信提交取得[引导脚本](tools/Install-SaveMyLiver-FromManifest.ps1)和[清单](releases/windows-x64.json)的原始文件，放到同一个本机工作目录。离线时事先带上它们。审阅脚本后在该目录打开 PowerShell，指定准确版本。不要使用网络盘、符号链接或目录联接。

```powershell
$setup = @{
    ManifestPath = '.\windows-x64.json'
    Version = 'v0.1.0-preview.1'
}
```

**当前预览版**：将两件附件放入工作目录下的 `assets` 文件夹，执行第一条命令。若明确允许从 GitHub 下载，用第二条替代第一条（去掉开头的 `#`）。

```powershell
$staged = .\Install-SaveMyLiver-FromManifest.ps1 @setup -Source offline -Directory .\assets -StageOnly | ConvertFrom-Json
# $staged = .\Install-SaveMyLiver-FromManifest.ps1 @setup -Source github -Directory .\assets -StageOnly | ConvertFrom-Json
$staged
```

**使用单包的版本**：先将 `$setup` 中的版本替换成清单已登记单包的准确标签。默认国内模式 `-Source domestic` 只尝试登记的 Gitee 附件，不会自动改用 GitHub。若未登记 Gitee、服务器拒绝匿名下载或网络暂不可用，则检查本机下载目录里同名的完整外层 ZIP。要从已登记的 GitHub Release 下载，请显式使用上面的 `-Source github` 命令。

```powershell
$downloads = Join-Path $HOME 'Downloads'
$staged = .\Install-SaveMyLiver-FromManifest.ps1 @setup -Source domestic -DownloadDirectory $downloads -StageOnly | ConvertFrom-Json
$staged
```

- 如果返回 `manual_download_required`，说明**尚未安装**。用浏览器打开返回的 `page`，按 `filename` 原名保存到 `download_directory`。这是已登记的蓝奏云人工下载入口，脚本不会自动打开网页或解析网盘链接。下载完成后用下面的离线命令继续，不需要重新联网。
- 已有外层 ZIP 可直接执行以下命令。若文件在别处，修改 `$downloads`，或改用 `-OfflinePackage` 指定该原文件的完整路径，替换 `-DownloadDirectory $downloads`。按目录查找只接受清单中的准确文件名；浏览器重命名了文件时可显式指定路径，仍会核对大小和 SHA-256。

```powershell
$downloads = Join-Path $HOME 'Downloads'
$staged = .\Install-SaveMyLiver-FromManifest.ps1 @setup -Source offline -DownloadDirectory $downloads -StageOnly | ConvertFrom-Json
$staged
```

## 审阅并安装

`-StageOnly` 不安装。成功后检查 `version`、`source`、`installer_path` 和 `bundle_path`，审阅返回的安装脚本。**只有同意修改 Pi 的 `mcp.json` 和 `settings.json` 时才保留 `-ConfigurePi`**；只试桌宠请去掉它。非默认 Pi 目录另加 `-PiAgentDir` 和本机绝对路径。

```powershell
if (-not $staged.installer_path -or -not $staged.bundle_path -or $staged.version -cne $setup.Version) {
    throw 'No verified release staged for this version'
}
$files = Split-Path -Parent $staged.installer_path
.\Install-SaveMyLiver-FromManifest.ps1 @setup -Source offline -Directory $files -ConfigurePi -LaunchHud
```

引导脚本会重新核对原件，再用原版安装器的 `-ZipPath` 和 `-Sha256` 离线安装。安装器会探测本机 Yomori 状态。遇到同名 Pi 配置冲突时停止，不覆盖已有条目。

## 下载失败怎么办

- **Actions 返回 401**：工作流产物不是公开下载入口。请使用登记的 Release 附件或可信离线原件，不需要提供 GitHub 令牌或 Cookie。
- **下载中断**：使用相同来源、版本和目录重试。服务器支持时会尝试续传，若忽略续传请求则从头下载。可用 `-CacheDirectory` 指定本机下载缓存。不要把 `.part` 当成完整包。
- **TLS、重定向、大小或 SHA-256 错误**：停止。核对系统时间、网络环境和官方记录，或重新取得可信离线原件。不要关闭证书检查、修改清单、绕过执行策略或直接执行网页返回的代码。

## 验证安装，不向游戏发送输入

如果接入了 Pi，重启 Pi 会话并确认能看到 `savemyliver` 和技能。在普通用户 PowerShell 中运行：

```powershell
$base = Join-Path $env:LOCALAPPDATA 'Programs\SaveMyLiver'
$current = Get-Content -LiteralPath (Join-Path $base 'current.json') -Raw | ConvertFrom-Json
if ($current.sha256 -notmatch '^[0-9a-f]{64}$' -or
    $current.package -ne ('package-' + $current.sha256.Substring(0,16))) { throw 'Unexpected installed package' }
if ($setup -and $setup.Version -ceq 'v0.1.0-preview.1' -and
    $current.sha256 -ne '3550cb3d421c4f8bf7d904bbfe62bdf94363343c6a051345fa5b3f633286ea4b') {
    throw 'Unexpected preview runtime'
}
$current.sha256
```

核对输出与可信清单中所选版本的 `bundle.sha256` 一致（是内层 ZIP 摘要，不是外层 ZIP 摘要），再执行：

```powershell
$python = Join-Path $base "packages\$($current.package)\runtime\python.exe"
& $python -m savemyliver.commands.product doctor --json
& $python -m savemyliver.commands.product demo
```

- 诊断应显示 `resources_ready: true` 和 `desktop_companion_present: true`。如果配置了 Pi，检查 `pi_status: registered`。自定义目录请在 `doctor` **之前**加 `--pi-dir` 和同一个绝对路径。
- 演示应返回 `status: succeeded`、`mode: simulation`、`input_sent: false`。这不代表游戏实机验收通过。

修复、卸载和真实游戏接入见 [Windows 桌面指南](docs/windows-desktop.md)。维护者请看 [Windows 发行镜像检查清单](docs/releases/windows-x64.md)。
