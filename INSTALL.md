# 安装护肝酱

## 使用 Windows x64 安装包（推荐）

1. 核对可信来源给出的 SHA-256。双击独立的 `SaveMyLiver-Setup.exe` 即可安装。若使用 `SaveMyLiver-windows-x64-installer.zip`，请完整解压再运行里面的同名 EXE。无需管理员权限、Rust、Python 或 Git。
2. 默认安装到 `%LOCALAPPDATA%\SaveMyLiver`。可传 `-InstallDir` 指定专用目录。升级前退出程序并停止该目录的 MCP 服务。安装器逐个替换受管文件，最后合并 PI 配置。遇到安装错误会尝试逆序恢复，恢复失败时显示备份位置。断电或强制终止不保证回滚。
3. 默认询问是否下载 Yomori 2.6.5 绿色版。选择是后，从官方 GitHub Release 下载 ZIP，核验固定 SHA-256 后解压到 `%LOCALAPPDATA%\Yomori`，已有目录则跳过。不会启动、连接或配置 Yomori。下载失败可重试并选否。`-NonInteractive` 默认跳过；加 `-InstallYomori` 才安装，可用 `-YomoriPackage` 指定同一版本的官方 ZIP。上游程序与 GPLv3 许可保留在独立目录中，不随护肝酱再分发。
4. 重启 PI 加载 MCP。用开始菜单卸载快捷方式或安装目录的 `Uninstall-SaveMyLiver.cmd` 卸载。保留活动包、用户资料、PI 配置及 Yomori；不再使用时可自行移除 PI 中的 `savemyliver` 服务。移动程序目录后需重新注册。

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

在 Windows x64 MSVC 构建机运行 `powershell -NoProfile -File .\tools\package-windows.ps1`。脚本在 `dist` 下生成 `SaveMyLiver-Setup.exe`、`SaveMyLiver-windows-x64-portable.zip`、`SaveMyLiver-windows-x64-installer.zip` 及各自的 `.sha256`，不发布到远端。单文件 EXE 内含安装 ZIP，启动时校验并临时提取所需文件。内置校验不能代替可信发布渠道的外部哈希。

要将命令安装到当前用户的 Cargo 工具目录，运行 `cargo install --locked --path .`。工具名为 `savemyliver`。若已安装同名程序，先核对其来源，不要混用不同运行时。

离线回放不需要游戏、Python、模型账号或 Yomori。运行目录默认包含 `event_packs`；安装到其他位置时，在宿主进程中将 `SML_PACKS` 指向可信活动包目录。不要把仓库外的配置拷回项目。

实机操作仍需在 Windows 上启动兼容的 Yomori 主控并开启本机 MCP；护肝酱会通过 MCP 按需连接已配置副会话，不要求用户切换到 Yomori。首次连接前仍需登记窗口和核对能力。安装命令不修改系统权限、不读取凭据、不自动登记目标。参见[接入和授权](docs/agent-quickstart.md)。
