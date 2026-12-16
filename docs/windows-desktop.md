# 安装护肝酱 Windows 桌面预览

预览面向 **Windows x64**，不要求安装 Pi。安装器内置 Pi 注册，其他 AI 宿主可按[安装指南](../INSTALL.md)接入本机 stdio MCP 和技能。请勿把本机回环地址直接交给云端 AI。安装包包含护肝酱、Python 运行时、游戏知识、脚本入口和可选桌宠，不包含 Yomori、游戏或第三方日常脚本。

**标准安装**：使用[一句话安装指南](../INSTALL.md)时，Agent 可直接下载缺失的 Yomori 并在必要时访问 GitHub。清单引导脚本使用 `-WithYomori -AllowYomoriGitee -AllowYomoriGitHub`，优先复用主控，缺少时从 Gitee 获取最新正式版，必要时查询 GitHub 同版摘要。官方向导、UAC 和 MCP 控制授权由本人确认。下方原版 `Install-SaveMyLiver.ps1` 仅安装护肝酱。

## 安装并接入

新构建会额外注册 `savemyliver-daily`。用 [首次配置向导](agent-quickstart.md#一句话任务开发版)区分已安装、已绑定和可运行；预览 1 不包含这些新增工具。游戏登录、通道和工坊引擎仍由本机用户配置。发行构建只带本项目的 OKWW 适配代码，不带上游或私人模板。

首次安装请从[一句话安装指南](../INSTALL.md)开始。先核对来源、版本、两个文件的字节数和 SHA-256。使用仓库的引导脚本选择来源，或在审阅过的原版安装脚本所在目录使用下方离线命令。不要将源码 ZIP 当成 Windows 发行包。

- 下方命令中的 `<官方包>` 和 `<该包的 SHA-256>` 请替换为同一版本的实际文件名和可信摘要。复用或修复时也校验已安装文件。
- 仅当前宿主是 Pi 时追加 `-ConfigurePi`。遇到同名但不是安装器管理的 MCP 条目时停止，不覆盖。
- 可选 `-LaunchHud`。脚本不会代你登录游戏或 Yomori、修改 Windows 权限、运行游戏或选定通道。

```powershell
.\Install-SaveMyLiver.ps1 -ZipPath ".\<官方包>.zip" -Sha256 "<该包的 SHA-256>" -LaunchHud
```

安装后重新加载当前 Agent，确认本机 MCP 可见。手动接入时，安装脚本的 JSON 预览会给出实际 `command`、`args` 和环境变量。使用[支持原生 MCP 的 Pi](https://github.com/earendil-works/pi/blob/main/packages/coding-agent/docs/mcp.md) 时，默认使用 Pi 的用户配置目录；自定义目录可传 `-PiAgentDir`。安装器不会安装或替换 Pi，也不读取它的 `auth.json`。

程序在 `%LOCALAPPDATA%\Programs\SaveMyLiver\packages\` 按摘要保存，用户数据在 `%LOCALAPPDATA%\SaveMyLiver\`。使用 `-Repair` 可重新展开同一已验证版本。

## 卸载与保留个人配置

退出使用该发行版的程序，再运行 `.\Install-SaveMyLiver.ps1 -Uninstall`。卸载会在移除程序前清理本安装登记的**全部 Pi 目录**，无需重复指定 `-ConfigurePi` 或逐个传入配置目录。它只注销仍由本安装管理的 MCP 和安装器加入的技能路径，保留其他服务、原有技能、用户改成其他启动命令的服务，以及个人配置、模型、活动包、草稿与运行证据。

安装器通过用户数据目录下的 `local/pi-skills.json` 查找登记记录，不搜索其他 Pi 目录。旧版漏记的目录可用 `-PiAgentDir` 明确指定；无法确认归属的技能路径需自行核对。若 Pi 配置损坏、被占用或发生路径重定向，安装器会停止删除程序。修复提示中的配置或权限后，重新运行卸载命令即可；不必删除个人数据。

## 验证演示与运行状态

在 PowerShell 读取已验证版本的安装位置：

```powershell
$base = Join-Path $env:LOCALAPPDATA 'Programs\SaveMyLiver'
$current = Get-Content (Join-Path $base 'current.json') -Raw | ConvertFrom-Json
$package = Join-Path (Join-Path $base 'packages') $current.package
$python = Join-Path $package 'runtime\python.exe'
& $python -m savemyliver.commands.product doctor --json --probe-yomori
& $python -m savemyliver.commands.product demo
```

演示使用原有模拟策略，可在没有游戏或 Yomori 的机器上运行。它不会发出游戏输入，也不授予已实机验证状态。启动伴侣后，可以看到进度未知时的阶段文案与最终结果。关闭 HUD 不停止活动；指定运行的停止按钮只发送停止请求，收到执行器终态后才确认。

要运行真实活动，请安装或复用兼容的 [Yomori](https://github.com/AITNR/Yomori/releases)，在界面授权本机 MCP，选择并确认游戏副会话。通过 `game_targets` 和观察核对游戏，再用 `event_context(detail="summary")` 检查适配包。未通过版本、分辨率、窗口身份和输入互斥等检查时停止。活动包独立安装、更新、离线使用和回退见[活动包分发](activity-pack-distribution.md)；不要把来源未知的包交给执行器。

## 在桌宠中绑定游戏和预检日常

以下入口适用于当前源码构建，不在 Preview 2 中。安装版启动后只读查询本机 Yomori，约每 45 秒刷新一次。右键桌宠，选择“设置 → 游戏通道”。点击游戏，再选已连接的准确通道。保存时会重新检查授权和队列状态，收到成功回执且回读通道一致才提示已保存；更换通道后要重新核对专用脚本并绑定任务。页面还可复制 MCP 配置、复制 AI 配置提示词或打开安装目录。

右键选择“更多 → 预检并确认每日队列”。星铁、绝区零和终末地按通道分组，每次只处理一组。先核对游戏账号、启用任务、执行顺序、消耗设置和 Keep 收尾，再确认执行。确认框按实际执行顺序列出每款游戏、脚本名和任务 ID。选择“否”不派发该计划；同一确认尚未结束时，连续点击不会排入第二次执行。UU 会话修正忙时停止预检，待修正结束后手动重新预检。状态未知时用原计划号查询 `daily_report`，不要重发。鸣潮须另行监督。“一键启动”仅用于已有本机预设，不等同于日常队列回执。

## 预览边界

当前源码构建内置原版分层护肝酱。已发布的 Preview 2 仍内置旧 GIF。要在旧版恢复原角色，或在新版添加大肥鱼，请将已有的 `HuGanJiang`、`DaFeiYu` 角色目录放入 `%LOCALAPPDATA%\SaveMyLiver\local\pets\`，确保每个目录下直接包含 `model.json`、`tex` 和 `feat`。如果设置了 `SAVEMYLIVER_HOME`，请使用该目录下的 `local\pets`。重启桌宠，在角色菜单中选择护肝酱或大肥鱼。已有选择会保留；没有有效选择时，优先显示护肝酱，其次为大肥鱼。大肥鱼不随包分发。

桌宠支持分层角色、精灵图和 GIF，不支持 Cubism 原生模型。受控的活动停止不等同于自动暂停恢复；未知场景交回用户或 AI，继续前重新确认窗口与游戏状态。Windows CI 验证安装产品时也不等同于真实游戏验收。构建和自包含包检查见 [Windows 构建说明](../tools/release/README.md)。

用户数据与资源的优先级见[运行目录与活动包覆盖](operations/runtime-layout.md)。

### 运行本机自编活动包

默认只运行内置、校验无误的受管活动包。编辑后的本机草稿可以审计和观察，但不会自动运行其中的 Python 微技能。检查整个包并确认内容后，可用安装版执行器的 `approve-draft` 记录该活动的 SHA-256：

```powershell
& $python -m savemyliver.commands.product approve-draft "<活动ID>" --digest "<审阅后得到的包SHA-256>"
```

摘要变化后必须重新审阅。审批只表示本机允许使用该版本，不等于活动已通过实机验证。Python 微技能在普通本机进程中运行，摘要校验不是沙盒。

受管活动在执行期间不会被活动包管理命令覆盖。同一个活动的换包、卸载或回退应在对应运行结束后进行。
