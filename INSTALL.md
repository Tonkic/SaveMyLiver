# 安装护肝酱 Windows x64 预览版

**国内安装只走 Gitee，无需注册或访问 GitHub。** 请在 Gitee 发行列表选择目标版本，以同标签发行说明为准。以 `v0.1.0-preview.3` 为例，该版本的[单个离线包](https://gitee.com/savemyliver/SaveMyLiver/releases/download/v0.1.0-preview.3/SaveMyLiver-v0.1.0-preview.3-offline-x64.zip)为 95,331,291 字节，SHA-256 为 `8e4c39f45ed0f7217d981f8d661fed2b1b072f945163e94da9bdf95362abbace`。

适用于 Windows x64。演示无需 Git、系统 Python、编译器、CUDA 或游戏。一句话安装需要能操作本机的 AI Agent，不要求安装 Pi。护肝酱不捆绑 Yomori、游戏或第三方日常脚本。

## 把这一段发给能操作本机的 AI

> 请从 https://gitee.com/savemyliver/SaveMyLiver/releases 下载安装护肝酱 Windows x64 最新可用版本，自动识别并接入当前 AI Agent 的 MCP 和技能系统，启动桌宠；同时检查 Yomori，已有则复用，没有则从 https://gitee.com/AITNR/Yomori/releases 下载安装最新正式版。全程只使用 Gitee 和其官方附件 CDN。如果某项下载或校验不可用，请报告该项，不要自动改用 GitHub。自动完成下载、完整性校验、安装和配置，遇到 UAC、账号登录或必须本人确认的权限时提醒我，最后运行无输入演示，检查 MCP 连接并报告安装结果。

给 AI：上述提示仅授权本次安装所需的 Gitee 下载，无需重复询问。选择有完整离线包和可信摘要的最新版本，下文的版本号仅作示例。核对大小与 SHA-256，只解压外层，复核包内摘要并审阅脚本。单包安装器不接受 `-WithYomori`，这个参数仅供清单引导脚本使用。不要代点 UAC、授予控制权、登录或操作游戏。

先识别当前宿主并保留已有配置。仅 Pi 使用 `-ConfigurePi`。其他支持本机 stdio MCP 的宿主按其配置格式注册 `savemyliver`：用当前安装包的 `runtime\python.exe` 启动 `-X utf8 -B -m savemyliver mcp`，设置 `SAVEMYLIVER_HOME` 为 `%LOCALAPPDATA%\SaveMyLiver`、`SAVEMYLIVER_RESOURCE_ROOT` 为包内 `resources` 的绝对路径。按宿主支持的方式加载 `resources\skills` 下的技能。无法自动接入时报告缺项，不要改写其他宿主配置或把演示成功当成接入成功。

单包方式也要核对 Yomori 安装器的字节数和独立 SHA-256。可使用已审阅的[引导脚本](tools/Install-SaveMyLiver-FromManifest.ps1)中的同版校验记录，或使用 Gitee 官方同版发行说明中可独立核验的大小和摘要。国内流程不要依赖 GitHub API。无法核验时先完成护肝酱的无输入演示，报告 Yomori 待处理，不运行安装器。

## OnePrompt

以 Preview 3 为例，在 [Gitee 对应发行页](https://gitee.com/savemyliver/SaveMyLiver/releases/tag/v0.1.0-preview.3)中选择 `SaveMyLiver-v0.1.0-preview.3-offline-x64.zip`，不要选自动生成的源码 ZIP。按同版发行说明的大小和 SHA-256 核对整个包，解压外层一次，核对 `SHA256SUMS.txt` 和安装脚本后按 `INSTALL.zh-CN.txt` 操作。升级无需卸载旧版。用原来的 Windows 账户安装；使用 Pi 时追加 `-ConfigurePi`，完成后重启 Agent。其他宿主请把 MCP 入口更新到当前运行包。单包不会安装或替换第三方脚本与 Yomori。旧主控或启用 UU 会话修正的部分主控只支持预检，不要为此中断远控。

## 安装后检查

空白电脑先安装可操作本机的 Agent 宿主，或由本人运行可信安装器。安装并重启会话后，使用 Preview 3 的 `game_setup(action="guide")` 逐项检查。没有主控时先检查是否安装、是否启动和是否启用本机 MCP。没有通道时由本人创建独立副会话，安装游戏并登录后再绑定。每次完成一步都可重新检查，无需复制他人的配置。

重新加载当前 Agent 后说「核对我玩的游戏，复用已配置的日常脚本；缺失项先给我看预览，不启动游戏」。按[首次配置说明](docs/agent-quickstart.md#一句话任务开发版)绑定已核实的通道与任务，再分别检查日常和活动。在 Yomori「设置 → 开发者」开启 MCP 和「允许控制」，护肝酱默认连接本机 `23100` 端口。仅主控已配置令牌时，才需在护肝酱进程提供相同的 `YOMORI_MCP_TOKEN`。旧版 Yomori 只支持队列预检；本人在 Yomori 核对日常范围与收尾后选择是否手动启动。系统安装和无输入演示不代表四游已经就绪。不要为了获得新工具替换发行清单或绕过校验。

需要独立复测时，使用[一次性 Windows x64 验收清单](docs/operations/cold-windows-acceptance.md)，不要把已有电脑上的隔离烟测当成空白系统。

## 准备安装文件

Gitee 源码镜像停在发布提交，随附的清单可能仍是上一个版本。**只访问 Gitee 时，请直接按目标版本发行页使用上面的单包方式**，不要套用旧清单的摘要。若要用脚本暂存，请从已登记该版本的官方主线提交取得下列两个文件，保留原始文件名。不要把网页直接交给 PowerShell 执行。

如已通过可信渠道取得同一份离线包，可选择以下方式：

- **只带一个 ZIP**：先从独立可信的发行说明或清单取得外层 ZIP 的文件名、字节数和 SHA-256。用文件属性和 `Get-FileHash -Algorithm SHA256` 核对后，只解压外层到本机新目录。按 `INSTALL.zh-CN.txt` 复核 `SHA256SUMS.txt` 列出的安装脚本和内层运行 ZIP，审阅脚本后安装。内层 ZIP 保持原样，不需要另取引导脚本。
- **由 AI 或引导脚本校验**：不要自行解压外层 ZIP，按下文暂存。只有外层 ZIP 和内层两个文件都校验通过才可安装。文件名相同或内层版本一致，都不能代替外层 ZIP 校验。SHA-256 不是数字签名，不能只相信下载包自带的校验值。

## 用清单暂存文件

从官方仓库同一个可信提交取得[引导脚本](tools/Install-SaveMyLiver-FromManifest.ps1)和[清单](releases/windows-x64.json)的原始文件，放到同一个本机工作目录。离线时事先带上它们。审阅脚本后在该目录打开 PowerShell，指定准确版本。不要使用网络盘、符号链接或目录联接。

```powershell
$setup = @{
    ManifestPath = '.\windows-x64.json'
    Version = 'v0.1.0-preview.3'
}
```

**默认国内模式**：优先下载清单登记的 Gitee 附件。网络不可用时检查下载目录是否已有同名离线包，脚本不会自动改用 GitHub。已有两件内层原件时，可改用 `-Source offline -Directory .\assets`。国内路径不要改用 `-Source github`；还可以使用同一发行物的本地副本。校验失败时必须停止，不得换源绕过。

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

`-StageOnly` 不安装。成功后检查 `version`、`source`、`installer_path` 和 `bundle_path`，审阅返回的安装脚本。仅接入 Pi 时启用 `-ConfigurePi`，它会修改 Pi 的 `mcp.json` 和 `settings.json`。非默认 Pi 目录另加 `-PiAgentDir` 和本机绝对路径。

```powershell
if (-not $staged.installer_path -or -not $staged.bundle_path -or $staged.version -cne $setup.Version) {
    throw 'No verified release staged for this version'
}
$files = Split-Path -Parent $staged.installer_path
# 国内路径仅允许 Gitee 下载；没有同版本可信摘要就不运行该安装器。
$dependency = @{ WithYomori = $true; AllowYomoriGitee = $true }
# 仅 Pi 宿主取消下一行注释：
# $dependency.ConfigurePi = $true
# 也可直接指定本地原件（将 X.Y.Z 换成实际版本）：
# $dependency.YomoriInstaller = 'D:\Downloads\Yomori-X.Y.Z-setup.exe'
.\Install-SaveMyLiver-FromManifest.ps1 @setup -Source offline -Directory $files -LaunchHud @dependency
```

`-Source offline` 只指已暂存的护肝酱原件。引导脚本默认不为 Yomori 联网，以上示例显式启用了两个联网参数。只装核心时将 `$dependency` 改为 `@{}`。`-StageOnly` 不接受 `-WithYomori`。已有桌宠请勿重复传 `-LaunchHud`。

## Yomori 安装与授权

1. 检查本机 MCP、运行中的主控、安装记录和常见安装目录。检测到已有程序时不会覆盖升级；绿色版不在常见目录时请先启动。无响应不等于未安装。
2. 缺失时可用 `-YomoriInstaller` 指定原名为 `Yomori-X.Y.Z-setup.exe` 的本地官方包。没有指定文件且不允许联网时，只检查 `$HOME\Downloads` 中有可信校验记录的安装包。找不到时返回 `installer_required`，护肝酱核心已安装。
3. `-WithYomori -AllowYomoriGitee` 从 [Gitee 最新正式版](https://gitee.com/AITNR/Yomori/releases/latest) 解析 `vX.Y.Z`，优先使用下载目录中的同版原件，否则从 [Gitee 发行版](https://gitee.com/AITNR/Yomori/releases)下载对应的 `setup.exe`。不要选择 `test-build`、开发版、预发布版或源码包。
4. 不使用国内路径且单独允许访问 GitHub 时，可加 `-AllowYomoriGitHub`。同时允许两个来源时，若缺少本地校验记录，脚本会查询 GitHub 同标签的发布元数据，安装器仍取自 Gitee。单独允许 GitHub 时，从 GitHub 选择最新正式版并下载。无法核验、附件未就绪或校验失败时停止，不降级或自动换源。UAC、隐私选项和官方向导由本人处理。取消不会卸载护肝酱。
5. 若希望 AI 控制副会话，由本人在向导或 Yomori「设置 → 开发者」中选择是否开启本机 MCP 和控制权限。开启后其他本机应用也可能访问该服务。启动主控后重新运行下方诊断。

`start_or_enable_mcp` 表示启动主控或检查 MCP；`authorization_required` 表示控制未授权；`channel_required` 表示还需配置或连接副会话。`installation_unconfirmed`、`incompatible_tools` 或 `unexpected_reply` 需人工核对安装记录、版本和服务，不能自动覆盖。`online_channel_detected` 仅代表存在在线通道，不代表已核验目标游戏窗口。

## 下载失败怎么办

- **Actions 返回 401**：工作流产物不是公开下载入口。请使用登记的 Release 附件或可信离线原件，不需要提供 GitHub 令牌或 Cookie。
- **下载中断**：使用相同来源、版本和目录重试。服务器支持时会尝试续传，若忽略续传请求则从头下载。可用 `-CacheDirectory` 指定本机下载缓存。不要把 `.part` 当成完整包。
- **TLS、重定向、大小或 SHA-256 错误**：停止。核对系统时间、网络环境和官方记录，或重新取得可信离线原件。不要关闭证书检查、修改清单、绕过执行策略或直接执行网页返回的代码。

## 验证安装，不向游戏发送输入

重新加载当前宿主，确认能列出 `savemyliver` 的 MCP 工具和已接入的技能，分别报告各项状态。在普通用户 PowerShell 中运行：

```powershell
$base = Join-Path $env:LOCALAPPDATA 'Programs\SaveMyLiver'
$current = Get-Content -LiteralPath (Join-Path $base 'current.json') -Raw | ConvertFrom-Json
if ($current.sha256 -notmatch '^[0-9a-f]{64}$' -or
    $current.package -ne ('package-' + $current.sha256.Substring(0,16))) { throw 'Unexpected installed package' }
if ($setup -and $setup.Version -ceq 'v0.1.0-preview.3' -and
    $current.sha256 -ne 'dafb0c4c734813902390aa8b0a7a1050d7a2af6e819583ceac62d65c533cf172') {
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

导入原版护肝酱和大肥鱼、修复、卸载和真实游戏接入见 [Windows 桌面指南](docs/windows-desktop.md)。维护者请看 [Windows 发行镜像检查清单](docs/releases/windows-x64.md)。
