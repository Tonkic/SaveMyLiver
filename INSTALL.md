# 安装护肝酱

## 使用 Windows x64 安装包（推荐）

1. 从可信 Release 下载 `SaveMyLiver-windows-x64-installer.zip`，同时下载 `.zip.sha256`，先核对 SHA-256，再解压整个安装包。安装包不要求 Rust、Cargo、Python、Git 或管理员权限。
2. 双击安装包根目录的 `SaveMyLiver-Setup.exe`，即可直接开始安装；也可以使用 `Install-SaveMyLiver.cmd`。默认安装到 `%LOCALAPPDATA%\SaveMyLiver`，可在 PowerShell 中通过 `-InstallDir` 指定用户可写目录。安装器只替换受管程序文件，先写临时目录；失败时恢复受管文件和 PI 配置备份。
3. 安装器会默认询问“同时安装 Yomori”。当前发行包只有在清单同时提供固定版本、HTTPS 来源和 SHA-256 时才会安装 Yomori；没有经过核验的附件时，选项会明确提示并安全跳过，不会自动下载未知文件。安装 Yomori 不会连接副会话、登记游戏窗口或授予输入权限。
4. 安装完成后重启 PI。开始菜单和安装目录提供 SaveMyLiver 与卸载入口。卸载只删除安装器管理的程序文件，保留活动包、插件、游戏资料、运行日志、用户配置、授权和 PI 中的其他 MCP 服务。

## 使用 Windows x64 便携包

1. 从可信来源获取 Rust 便携包，核对随包提供的 SHA-256，解压整个目录。不要直接运行 ZIP 内的程序。历史 Preview 安装器不包含此版本。
2. 便携包自带 `.pi/mcp.json`，用 PI 打开解压后的 `SaveMyLiver` 文件夹即可。要安装到当前用户的 PI，双击 `Install-PI.cmd`，然后重启 PI。安装入口就地注册当前 EXE，不需要选择项目或填写路径。移动目录后重新运行。旧配置备份在 `%USERPROFILE%\.pi\agent`，可能含私有设置，请勿上传。
3. 双击 `savemyliver.exe`，单击桌宠打开运行监控。选择“设置 → 辅助脚本 → 离线示例”，确认返回 `confirmed`。界面使用 Windows 中文字体和 OpenGL 图形驱动。快慢交接默认开启，已有的关闭设置保留。
4. 参考[接入步骤](docs/agent-quickstart.md)登记本机窗口，或按[插件指南](docs/plugins.md)安装和编辑活动包。

右键桌宠可选择管理页面、“最小化”或“退出”。从 Windows 任务栏选择护肝酱可还原窗口。管理器可用标题栏单独最小化。空闲时关闭管理器，桌宠继续显示。拖动角色可以移动窗口。

在 PowerShell 运行 `.\savemyliver.exe pet` 与双击效果相同。运行 `.\savemyliver.exe gui` 只打开管理器，关闭即退出。`mcp` 和其他命令行工具不会打开桌宠。

可选的文字观察使用 Windows 本机 OCR。请确认系统已安装目标语言的 OCR 组件。未安装时，仍可使用 RGB、白字轮廓和边缘模板，无需另装 Python、OpenCV 或 OCR 服务。

## 从源码构建

开发者需要 Rust 1.94 或更高版本和平台链接器。Windows MSVC 构建还需要 Windows SDK 的资源编译器，用于嵌入原版应用图标。在可信的仓库根目录运行：

```sh
cargo build --release --locked
cargo run --locked -- demo
cargo run --locked -- call event_catalog
```

在 Windows x64 MSVC 构建机上，运行 `powershell -NoProfile -File .\tools\package-windows.ps1`。脚本会在 `dist` 下生成 `SaveMyLiver-windows-x64-portable.zip`、`SaveMyLiver-windows-x64-installer.zip` 及各自 `.sha256`。安装包包含用户级安装、升级、回滚和卸载脚本；当前清单不包含未经核验的 Yomori 二进制。脚本不发布到远端。

要将命令安装到当前用户的 Cargo 工具目录，运行 `cargo install --locked --path .`。工具名为 `savemyliver`。若已安装同名程序，先核对其来源，不要混用不同运行时。

离线回放不需要游戏、Python、模型账号或 Yomori。运行目录默认包含 `event_packs`；安装到其他位置时，在宿主进程中将 `SML_PACKS` 指向可信活动包目录。不要把仓库外的配置拷回项目。

实机操作仍需在 Windows 上启动兼容的 Yomori 主控并开启本机 MCP；护肝酱会通过 MCP 按需连接已配置副会话，不要求用户切换到 Yomori。首次连接前仍需登记窗口和核对能力。安装命令不修改系统权限、不读取凭据、不自动登记目标。参见[接入和授权](docs/agent-quickstart.md)。
