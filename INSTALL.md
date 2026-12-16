# 安装护肝酱 Windows x64 预览版

**国内安装默认走 Gitee，无需注册或访问 GitHub。** 当前预览版 `v0.1.0-preview.1` 的[单个离线包](https://gitee.com/savemyliver/SaveMyLiver/releases/download/v0.1.0-preview.1/SaveMyLiver-v0.1.0-preview.1-offline-x64.zip)为 91,807,524 字节，SHA-256 为 `872b2430ea20d1462c70b69db4d82849a1946216115eab9b18a0bf2666300403`。

适用于 Windows x64。演示无需 Git、系统 Python、编译器、CUDA 或游戏。请预先安装支持本机 MCP 的 Pi。标准流程按需安装独立的 Yomori，不捆绑其二进制、游戏或第三方日常脚本。

## 把这一段发给能操作本机的 AI

> 请按 https://gitee.com/savemyliver/SaveMyLiver/raw/main/INSTALL.md 从 Gitee 安装护肝酱 Windows x64 v0.1.0-preview.1，接入 Pi、启动桌宠并一并检查 Yomori；已有就复用，缺失时优先用本地官方包，联网下载前问我，安装和权限由我确认，只做无输入演示。

给 AI：先核对大小和 SHA-256、审阅脚本，确认 Pi 目录，保留现有配置。先暂存，再在安装阶段传 `-WithYomori`。已有绿色版时请用户先启动它。若缺少依赖，询问本地包位置或是否允许仅为 Yomori 访问 GitHub。不得代点 UAC、授予控制权、登录或操作游戏、发邮件。分别报告核心、Pi、桌宠、Yomori 和在线通道状态，模拟成功不代表游戏就绪。

## OnePrompt

测试 `v0.1.0-preview.2` 时，请先在 [Gitee 发行版](https://gitee.com/savemyliver/SaveMyLiver/releases)确认同名版本及离线 ZIP 已上线。若本页的版本清单仍是 Preview 1，不要套用旧版摘要。按对应发行说明核对整个包的大小和 SHA-256，解压外层一次，核对 `SHA256SUMS.txt` 和安装脚本后按 `INSTALL.zh-CN.txt` 操作。经本人同意才追加 `-ConfigurePi`。不安装或替换第三方脚本与 Yomori。旧主控或启用 UU 会话修正的部分主控只支持预检，不要为此中断远控。

## 安装后检查

空白电脑先安装可操作本机的 Agent 宿主，或由本人运行可信安装器。安装并重启会话后，使用 Preview 2 的 `game_setup(action="guide")` 逐项检查。没有主控时先检查是否安装、是否启动和是否启用本机 MCP。没有通道时由本人创建独立副会话，安装游戏并登录后再绑定。每次完成一步都可重新检查，无需复制他人的配置。

上面的公开 Preview 1 提示词只安装已发布的版本。使用包含 `game_setup` 的 Preview 2 时，重启 Pi 后说「核对我玩的游戏，复用已配置的日常脚本；缺失项先给我看预览，不启动游戏」。按[首次配置说明](docs/agent-quickstart.md#一句话任务开发版)绑定已核实的通道与任务，再分别检查日常和活动。在 Yomori「设置 → 开发者」开启 MCP 和「允许控制」，护肝酱默认连接本机 `23100` 端口。仅主控已配置令牌时，才需在护肝酱进程提供相同的 `YOMORI_MCP_TOKEN`。旧版 Yomori 只支持队列预检；本人在 Yomori 核对日常范围与收尾后选择是否手动启动。系统安装和无输入演示不代表四游已经就绪。不要为了获得新工具替换发行清单或绕过校验。

需要独立复测时，使用[一次性 Windows x64 验收清单](docs/operations/cold-windows-acceptance.md)，不要把已有电脑上的隔离烟测当成空白系统。

## 准备安装文件

在空目录中取得 [Gitee 引导脚本](https://gitee.com/savemyliver/SaveMyLiver/raw/main/tools/Install-SaveMyLiver-FromManifest.ps1) 和 [Gitee 发行清单](https://gitee.com/savemyliver/SaveMyLiver/raw/main/releases/windows-x64.json)，保留原始文件名。按下文暂存时会自动下载 ZIP。不要下载仓库源码，也不要把网页直接交给 PowerShell 执行。

如已通过可信渠道取得同一份离线包，可选择以下方式：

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

**默认国内模式**：优先下载清单登记的 Gitee 附件。网络不可用时检查下载目录是否已有同名离线包，不会自动改用 GitHub。已有两件内层原件时，可改用 `-Source offline -Directory .\assets`；仅在用户明确允许时改用 `-Source github -Directory .\assets`。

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
$dependency = @{ WithYomori = $true }
# 若指定本地原件，取消下一行注释并改成实际路径：
# $dependency.YomoriInstaller = 'D:\Downloads\Yomori-2.6.4-setup.exe'
# 仅经本人同意，缺少本地原件时允许访问上游 GitHub：
# $dependency.AllowYomoriGitHub = $true
.\Install-SaveMyLiver-FromManifest.ps1 @setup -Source offline -Directory $files -ConfigurePi -LaunchHud @dependency
```

`-Source offline` 仅指刚刚暂存的护肝酱原件。默认不为 Yomori 联网。只装核心时将 `$dependency` 改为 `@{}`；只试桌宠还可移除 `-ConfigurePi`。`-StageOnly` 不接受 `-WithYomori`。已有 Preview 1 的用户也可以用新版引导脚本复核同版本并补装依赖，不必先卸载；已有桌宠请勿重复传 `-LaunchHud`。

## Yomori 安装与授权

1. 检查本机 MCP、运行中的主控、安装记录和常见安装目录。检测到已有程序时不会覆盖升级；绿色版不在常见目录时请先启动。无响应不等于未安装。
2. 缺失时先用 `-YomoriInstaller` 指定的文件，否则查找 `$HOME\Downloads\Yomori-2.6.4-setup.exe`。没有本地文件且未允许 GitHub 时返回 `installer_required`，核心已安装。可以从可信设备转交[上游正式安装包](https://github.com/AITNR/Yomori/releases/tag/v2.6.4)，或在用户同意后加 `-AllowYomoriGitHub` 重跑安装步骤。不要把 `-Source github` 当作依赖授权。
3. 固定 Windows x64 安装器 2.6.4，59,527,185 字节，SHA-256 `019ecdca0ad4e68bf54f620bfb5de97f580278412ba5efea8b746db572790abc`。该版未签名；来源或摘要异常时停止，不绕过系统策略。安装器需要管理员权限，由本人确认 UAC 并完成官方向导。若取消，已安装的护肝酱保留，卸载护肝酱也不会删除 Yomori。
4. 若希望 AI 控制副会话，由本人在向导或 Yomori「设置 → 开发者」中选择是否开启本机 MCP 和控制权限。开启后其他本机应用也可能访问该服务。启动主控后重新运行下方诊断。

`start_or_enable_mcp` 表示启动主控或检查 MCP；`authorization_required` 表示控制未授权；`channel_required` 表示还需配置或连接副会话。`installation_unconfirmed`、`incompatible_tools` 或 `unexpected_reply` 需人工核对安装记录、版本和服务，不能自动覆盖。`online_channel_detected` 仅代表存在在线通道，不代表已核验目标游戏窗口。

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
& $python -m savemyliver.commands.product doctor --json --probe-yomori
& $python -m savemyliver.commands.product demo
```

- 诊断应显示 `resources_ready: true` 和 `desktop_companion_present: true`。如果配置了 Pi，检查 `pi_status: registered`。自定义目录请在 `doctor` **之前**加 `--pi-dir` 和同一个绝对路径。
- 演示应返回 `status: succeeded`、`mode: simulation`、`input_sent: false`。这不代表游戏实机验收通过。

修复、卸载和真实游戏接入见 [Windows 桌面指南](docs/windows-desktop.md)。维护者请看 [Windows 发行镜像检查清单](docs/releases/windows-x64.md)。
