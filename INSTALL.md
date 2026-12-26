# 安装护肝酱

安装程序本身不要求管理员权限。启动桌宠或管理器时，护肝酱会请求管理员权限，以便启动需要提升权限的 Yomori（Windows 错误 740）。请核对程序来源后在用户账户控制提示中选择“是”。如果取消，桌面版不会启动。已具备管理员权限时不会重复提示。`mcp` 和其他命令行操作仍使用调用方的权限。

## 使用 Windows x64 安装包（推荐）

1. 核对可信来源给出的 SHA-256。双击独立的 `SaveMyLiver-Setup.exe` 运行 Windows 标准安装向导（Inno Setup），按步骤点击“下一步”完成安装。若使用 `SaveMyLiver-windows-x64-installer.zip`，请完整解压再运行里面的同名 EXE。无需管理员权限、Rust、Python 或 Git。自动化场景支持标准静默参数（如 `/VERYSILENT /SUPPRESSMSGBOXES /NORESTART /DIR="目录"`）。
2. 默认安装到 `%LOCALAPPDATA%\SaveMyLiver`，可在向导中浏览更改或通过 `/DIR=` 指定目录。默认创建桌面快捷方式「护肝酱」、开始菜单快捷方式（「护肝酱 SaveMyLiver」「护肝酱 桌宠」「卸载 护肝酱 SaveMyLiver」）、注册 `AppUserModelID` 与 Windows“已安装的应用”，可直接从桌面或 Windows 搜索栏搜索“护肝酱”或“SaveMyLiver”打开。覆盖升级时，若目标目录中的旧版 `savemyliver.exe` 仍在运行，安装程序会自动仅停止该目录下的旧进程；当旧版以管理员权限运行时，交互向导会按需提示请求一次管理员授权（UAC）关闭旧版后再替换文件（无旧进程运行时不弹 UAC）。升级同时保留 `event_packs`、`.pi/mcp.json` 与用户数据，并在安装结束时自动探测合并本机已安装的 AI 宿主 MCP 配置。
3. 向导在“选择附加任务”中默认勾选可选安装 Yomori 2.6.5 绿色版：点击“安装”后自动并发测速 [Gitee 镜像](https://gitee.com/AITNR/Yomori/releases/tag/v2.6.5) 与 GitHub 官方发布，通过 Windows 原生下载进度页优先从更快线路下载，失败时自动切换另一线路，强制核验固定 SHA-256 后解压到 `%LOCALAPPDATA%\Yomori`；已有目录自动跳过并保留原配置，不会启动、连接或修改 Yomori。静默安装默认跳过 Yomori；附加 `/INSTALLYOMORI` 才安装，可用 `/YOMORISOURCE=auto|gitee|github` 指定线路或 `/YOMORIPACKAGE="路径.zip"` 指定同一版本的官方 ZIP。上游程序与 GPLv3 许可保留在独立目录中，不随护肝酱再分发。
4. 安装完成页可直接勾选启动护肝酱主管理器。任意支持 stdio MCP 的 AI 客户端直接运行 `savemyliver.exe mcp` 即可调用，运行 `.\savemyliver.exe mcp-config all` 可查看通用 `mcpServers` JSON、Claude Code CLI 与 Codex TOML 片段，运行 `.\savemyliver.exe install [auto|pi|cursor|claude|antigravity|路径.json]` 可按需写入宿主配置。通过 Windows“已安装的应用”、开始菜单「卸载 护肝酱 SaveMyLiver」或安装目录的 `unins000.exe` 卸载，清理程序文件、快捷方式与应用注册项，保留活动包、用户资料、宿主配置及 Yomori。移动程序目录后需更新宿主配置路径。

## 从首页准备游戏分身

1. 打开管理器，选择 **首页 → 一键配置每日任务**。选择游戏或输入游戏名，选择 **下一步 · 准备分身**。也可以从首页单独检查 **运行环境**。
2. 如果安装时跳过了 Yomori，选择 **下载并安装 Yomori**。管理器先尝试 Gitee，再尝试 GitHub，沿用安装向导的版本和 SHA-256。已有目录不会被替换。如果安装在其他位置，请手动启动原主控。
3. 启动 Yomori。在主控的 **设置 → 开发者** 中开启本机 MCP 服务，按需允许本机控制。安装时注册 AI 客户端不会打开此服务。若主控已运行但检测不到，请检查端口和认证，不要反复启动。
4. 在 Yomori 中创建副会话通道（游戏分身），按提示配置 Windows 账户和连接凭据。已有分身可直接复用。回到首页，选择要使用的分身，按需选择 **连接分身**。管理器会定期复查连接。

游戏名保存在本机用户目录的 `local/desktop_games.json`。下次选择 **继续配置** 时需重新核对分身和方案。游戏选择不包含账户、凭据或操作授权。

## 试跑每日任务

1. 在已连接的分身上选择 **查找日常方案**。选择完整的日常预设，核对游戏、分身、脚本来源和原任务。此处只处理旧版脚本任务。先在 Yomori 查看日历，避免重复安排同一任务。
2. 分别确认下载和创建或修改。写入任务与启动巡检需要 **完全访问模式**，此设置也向本机 Agent 开放免审批操作。如果不想授权，请改在 Yomori 手动配置。下载中选择 **刷新状态**，不要重复提交。结果不明确时先[核对原操作](docs/agent-quickstart.md#搭建或更新每日任务)。
3. 新任务默认停用。请在分身中登录，在 Yomori 核对脚本选项、资源预算和完整队列，确认后启用任务。回到首页选择 **重新检查任务**。核对当前分身画面后，选择 **确认并立即运行一次**。此操作会向分身发送真实输入。
4. 在 **监控** 查看进度。选择 **核对首跑结果** 读取巡检记录。观察到运行后结束不代表日常成功。请检查游戏结果、脚本退出和输入释放，确认后再结束巡检。遇到停止、异常或记录不明，先[核对原巡检](docs/agent-quickstart.md#脚本巡检与恢复)，不要再次启动。
5. 首跑成功后可按提示在 Yomori 日历设置每日时间，或选择 **暂时不用**。管理器不代写日历。多选游戏时，继续配置下一款。

如果关闭了管理器，重新选择原分身并查找方案。若检测到原巡检，请核对任务和运行编号。原巡检可能与当前游戏无关；确认已处理且输入已释放后，可以按提示关闭记录。此操作不停止任务，也不标记成功。

## 选择更新通道

在管理器中打开 **设置 → 软件更新**，查看当前版本和提交号，再选择通道。选择保存在本机的 `local/update-channel.json`。如果没有这一栏，请先手动安装包含更新功能的版本。

如果从独立桌宠打开管理器，选择其他通道或单击 **检查更新** 只查询版本，不下载更新包，也不会自动重启。检查失败或中断后可以重新检查。要安装更新，请使用普通管理器。

- **正式版**（默认）：跟随 GitHub 最新的非草稿、非预发布版本。切回正式版时，即使版本号相同也会检查。从 `v0.1.2` 或更早的正式版升级到 `v0.1.3` 时，请先结束任务，退出护肝酱和正在使用它的 AI 客户端，再手动运行新版 `SaveMyLiver-Setup.exe`。不要用旧安装器执行自动更新，它会关闭运行中的程序。
- **测试版**：跟随 GitHub `main` 的最新提交。设置页显示当前版本和短提交号，更新就绪时显示目标版本。例如，`0.1.2.dev2` 比 `0.1.2.dev1` 新；正式版 `0.1.3` 发布后，新一轮从 `0.1.3.dev1` 开始。编号按主线提交计算，可能跳号。旧包没有编号时看提交号。无需 GitHub 令牌。

如果提示“更新包尚未同步（HTTP 404）”，说明管理器已查到测试版，但下载站还没有对应文件。请继续使用当前版本，稍后选择 **检查更新**。如果一直提示未同步，请向维护者提供目标版本和短提交号。若提示 GitHub API 错误，请一并提供 HTTP 状态码。

管理器在启动、切换通道和运行期间每 6 小时检查更新。默认目录的安装版在后台下载并校验更新。旧版如果只提示“退出时安装”，请先按旧提示升级，或手动安装包含自动重启功能的版本。便携版和自定义目录仍需手动更新。

### 安装就绪的更新

- **自动更新**：保持管理器运行。默认安装版只允许同时打开一个管理器。更新就绪后，管理器连续约 1 分钟没有交互且任务空闲时，会关闭自身及随它启动的桌宠，静默安装，再重新打开管理器。桌宠按原设置恢复。不会重启 Windows 或重装 Yomori。主动退出管理器不会触发自动重启。
- **立即更新**：选择 **立即更新并重启**，跳过界面空闲等待。移开鼠标、悬停或切换窗口焦点不会单独打断更新。准备期间点击、拖动、滚动、按键或操作托盘和桌宠仍会推迟更新；切换通道会取消旧包的安装。
- **更新被推迟**：按提示区分界面交互和任务占用。正在执行的调用、任务、独立运行的桌宠、巡检、待确认操作、`STOP` 或未决输入仍会阻止切换。不要为了更新清除安全标记。如果提示校验过期，请重新选择 **检查更新**。手动运行安装程序时，仍需先退出占用程序文件的旧版进程。
- **恢复连接**：空闲的 MCP 服务会退出以释放程序文件，不修改客户端配置。支持按需拉起的客户端可在下次调用时连接新版；否则请重新连接 MCP 或重启客户端。更新期间被拒绝的请求不会自动重放。恢复游戏操作前重新核对窗口和原生画面。
- **更新失败**：如果安装失败、新管理器没有在 30 秒内报告启动状态，或版本与目标不符，更新进程会尝试恢复旧程序和 DirectML 运行库并重新启动。不会回退用户配置、活动包、文档或系统安装记录。同一失败包暂停自动重试；排除故障后可手动重试。若程序无法恢复，请从可信来源重新下载安装包。
- **上次更新未确认完成**：默认安装版的普通管理器启动时会检查本地记录。没有就绪的更新包时，未确认提示和本次检查结果会分别显示在 **设置 → 软件更新** 中，即使断网也能看到提示。记录无效时会提示“无法读取上次更新状态”。请核对当前版本和提交号；这些提示不证明旧版已恢复。网络恢复后，选择 **检查更新**。更新包就绪后，以该包的状态为准。

## 使用 Windows x64 便携包

1. 从可信来源获取 Rust 便携包，核对随包提供的 SHA-256，解压整个目录。不要直接运行 ZIP 内的程序。历史 Preview 安装器不包含此版本。
2. 任意支持 stdio MCP 的客户端都可直接运行解压目录的 `savemyliver.exe mcp`；运行 `.\savemyliver.exe mcp-config` 输出通用 `mcpServers` 配置，运行 `.\savemyliver.exe setup <项目目录>` 生成通用 `.mcp.json`（如项目已有 `.pi` 则同步更新）。使用 PI 时可运行 `.\savemyliver.exe install pi` 或双击 `Install-PI.cmd` 注册到 `%USERPROFILE%\.pi\agent\mcp.json`。移动目录后重新运行即可。
3. 双击 `savemyliver.exe` 或运行 `.\savemyliver.exe gui` 打开桌面管理器。首次试用可在主窗口选择“设置 → 辅助脚本 → 离线示例”，确认返回 `confirmed`。界面使用 Windows 中文字体和 OpenGL 图形驱动，默认浅色外观并支持顶部按钮或设置页一键切换深/浅色，社区页内置搜索栏并支持 `Ctrl+K` 快速聚焦搜索。快慢交接默认开启，已有的关闭设置保留。
4. 参考[接入步骤](docs/agent-quickstart.md)登记本机窗口，或按[插件指南](docs/plugins.md)安装和编辑活动包。

**桌宠默认关闭**。要在屏幕右下角显示桌宠，请打开 **设置 → 桌面小人（2D 桌宠）**。管理器会记住你的选择，升级不会覆盖已保存的开关状态。要单独启动桌宠，请运行 `.\savemyliver.exe pet` 或选择开始菜单中的 **护肝酱 桌宠**。单击桌宠可打开管理器，右键单击可选择管理页面、隐藏、最小化或退出。

运行管理器或桌宠时，Windows 任务栏右下角通知区域（系统托盘 / `^` 隐藏图标区）也会常驻护肝酱图标：悬停可查看当前运行状态，左键点击可还原/打开主管理器，右键菜单可快速切换“运行监控 / 社区 / 设置”、“显示/隐藏 2D 桌宠”或“退出护肝酱”。从 Windows 任务栏选择护肝酱同样可还原窗口。管理器可用标题栏单独最小化。

`mcp` 和其他命令行工具为纯无头运行，不依赖桌面管理器或桌宠，也不请求管理员提权。

可选的文字观察支持 Windows 本机 OCR 与纯 Rust `ort` + DirectML GPU 的 PP-OCRv6 小模型（随安装包和便携包自带 `DirectML.dll`，使用 `ocr_engine: "onnx"` 时模型经 SHA-256 校验后按需缓存到 `%LOCALAPPDATA%\SaveMyLiver\models\ocr\ppocrv6`）。未安装系统 OCR 语言包或离线未下载模型时，仍可使用 RGB、白字轮廓和边缘模板，无需另装 Python、OpenCV 或 OCR 服务。

## 在 PI-Desktop 中加载项目工具

在 Windows 上，用 PI-Desktop 打开可信的项目根目录。源码目录的项目服务启动 `%LOCALAPPDATA%\SaveMyLiver\savemyliver.exe mcp`，请先安装校验过的 Windows 安装包。便携版或自定义安装目录请打开包含 `savemyliver.exe` 和 `.agents` 的完整程序目录。无需编译源码或修改系统 PATH。

更新配置后，重新连接 `savemyliver` 项目服务，必要时新建会话。确认当前会话列出 `game_view`，在已核实的副会话窗口上确认返回 `d3d11` 和原生图片。PI CLI 的连接状态、加载 Skill 或看到 JSON 元数据都不代表桌面端收到了图片。未通过时停止实机操作，检查项目授权、安装位置和客户端图片支持，不使用转接脚本。

## 修复 PI 中缺失的工具

在新版护肝酱所在目录运行 `.\savemyliver.exe install pi`，再运行 `pi mcp list --json`（需要 PI CLI）。确认 `savemyliver` 的状态为 `connected`，列表中包含 `game_view`。重新加载宿主的 MCP 服务或重启宿主，打开新会话。

如果 PI 拒绝旧的 `exposure: "eager"`，新版注册命令会在备份后将它迁移为 `direct`，保留其他显式选项。若项目目录也有旧配置，运行 `.\savemyliver.exe setup <项目目录> pi` 单独更新。只在核实项目可信后启用项目配置。其他宿主请使用 `mcp-config standard` 或对应的配置片段，不要复制 PI 专用字段。

## 从源码构建

开发者需要 Rust 1.94 或更高版本和平台链接器。Windows MSVC 构建还需要 Windows SDK 的资源编译器，用于嵌入原版应用图标。在可信的仓库根目录运行：

```sh
cargo build --release --locked
cargo run --locked -- demo
cargo run --locked -- call event_catalog
```

在 Windows x64 MSVC 构建机（需安装 Inno Setup 6，可用 `winget install --id JRSoftware.InnoSetup -e` 安装）运行 `powershell -NoProfile -File .\tools\package-windows.ps1`。脚本在 `dist` 下生成标准 Windows 安装程序 `SaveMyLiver-Setup.exe`、`SaveMyLiver-windows-x64-portable.zip`、`SaveMyLiver-windows-x64-installer.zip` 及各自的 `.sha256`，不发布到远端。附加 `-ReleaseTag vX.Y.Z`（需匹配 `Cargo.toml` 版本）时，还会额外生成供 GitHub / Gitee Release 分发核验的 `SaveMyLiver-vX.Y.Z-offline-x64.zip`、`.sha256` 与 `windows-x64.candidate.json`（含 `SaveMyLiver-Setup.exe`、便携 ZIP、`INSTALL.zh-CN.txt` 与 `SHA256SUMS.txt`）。请始终通过可信发布渠道的外部 SHA-256 核验下载产物。

要将命令安装到当前用户的 Cargo 工具目录，运行 `cargo install --locked --path .`。工具名为 `savemyliver`。若已安装同名程序，先核对其来源，不要混用不同运行时。

离线回放不需要游戏、Python、模型账号或 Yomori。运行目录默认包含 `event_packs`；安装到其他位置时，在宿主进程中将 `SML_PACKS` 指向可信活动包目录。不要把仓库外的配置拷回项目。

实机操作前，先在 Windows 上安装 Yomori，开启本机 MCP 并由本人创建副会话通道。主控未运行时可用 `yomori_launch` 拉起。用 `daily_update` 检查和[搭建或更新每日任务](docs/agent-quickstart.md#搭建或更新每日任务)，先预览再确认。实际配置保存在 Yomori。执行时用 `script_tasks` 核对已审阅的完整队列，通过 `script_patrol` 或 `script_run` 交接，不用 `yomori_call` 代替。Windows 分发目录提供项目 Skill；宿主只注册 MCP 不代表已加载 Skill。
