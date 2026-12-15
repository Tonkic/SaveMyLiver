# 核对安装版的资源和用户数据

安装版和源码版共用活动执行引擎。安装版把随程序更新的文件与个人数据分开。使用安装版启动环境运行 `savemyliver doctor`，检查 `root`（个人数据）、`resources`（内置资源）和 `packages`。该检查不启动游戏，不会把内置包复制到个人目录。

## 选择数据目录

- 安装版启动器向 CLI 和 stdio MCP 传入绝对路径 `SAVEMYLIVER_RESOURCE_ROOT`，指向程序目录下的 `resources`。可用绝对路径 `SAVEMYLIVER_HOME` 指定个人数据目录。两个目录不能相同或互相包含。支持中文和带空格的路径。
- 数据目录按以下顺序选择：显式 `mcp --root`、顶层 `--root`、`SAVEMYLIVER_HOME`、安装环境的每用户数据目录。Linux 优先使用绝对的 `$XDG_DATA_HOME/SaveMyLiver`；未设置或使用相对路径时回退（如提供 `LOCALAPPDATA` 则保留兼容，否则使用 `~/.local/share/SaveMyLiver`）。Windows 保持 `%LOCALAPPDATA%\SaveMyLiver` 优先。更改目录不会自动迁移旧数据，可用 `SAVEMYLIVER_HOME` 指回原目录。显式指定数据目录不会关闭已配置的内置资源。
- 从源码开发时，不设置这两个环境变量。在项目根目录运行 `uv run savemyliver doctor`，或使用 `--root` 指定工作区。切换环境后重启 MCP。环境变量只应传给目标进程，不要写成全局配置。
- 仅安装 Python wheel 不会下载活动包。不要把数据目录指向程序目录，也不要把本机私有配置打进安装包。

## 查找文件

| 位置 | 内容与更改方式 |
| --- | --- |
| 程序目录 | 运行时、启动器和随安装版分发的组件。更换程序版本时保留独立的数据目录。 |
| `resources/event_packs`、`resources/game_packs` | 内置活动包和游戏知识，只读。包内的脚本、状态图、模板以及规则随包更新。 |
| `root/event_packs/<game>/<slug>` | 用户安装的活动包和 `new` 创建的完整包草稿。不自动覆盖现有包。 |
| `root/local/profile.yaml` | 游戏、脚本与通道绑定。游戏知识中的历史通道名不代表本机配置。 |
| `root/local/pets/<角色名>` | 用户桌宠模型；伴侣配置和面板偏好分别在 `local/companion.json`、`local/hud_prefs.json`。 |
| `root/local/drafts/<game>/<slug>` | 安装模式下由 MCP 新增的反思、脱敏现场切片和共享模板候选。不会直接修改已安装的包。 |
| `root/data` | 活动索引、按版本保存的活动记忆和本机模板。 |
| `root/runs` | 运行轨迹、状态、观察记录与证据。截图和本机路径可能涉及隐私。 |

## 理解读取和升级顺序

同一活动优先读取用户目录中包含 `event.yaml` 的包，否则读取内置包。两者按整包切换，不拼接脚本或图。用户包损坏时先排查该包，不会静默改跑同名内置版本。游戏级 `index.md` 也优先使用用户目录中的有效文件。

安装模式下，`event_reflect` 读取包内经验和个人草稿，只能合并或替换个人草稿中的条目。`template_save(in_pack=true)` 保存到草稿目录。查找模板时依次检查活动包、个人草稿、本机模板。源码模式仍把共享模板和反思写入开发工作区的活动包。个人草稿不是已审阅的包内容，发布前应在开发工作区单独复核、整合并重新审计。

升级后重启 MCP，运行 `savemyliver index` 重建索引，再执行 `savemyliver audit --all` 检查有效活动包。包摘要变化时需重新核验。安装版的 `policy` 仅检查有效包结构；完整的开发文档、链接和归属检查需在源码工作区执行。离线审计和 `demo` 模拟都不代表游戏实机通过。

卸载时默认保留整个数据目录。需要清除个人数据时，先关闭伴侣和 MCP，核对 `doctor` 中的 `root`，确认已备份需要保留的配置、模型、活动草稿、记忆和历史，再单独移除数据目录。不要把这个步骤用于源码工作区。

参阅[证据和记忆](../evidence-memory.md)与[模板操作](ui-templates.md)。

Linux 的独立无头 HUD 尚未切换到 XDG 查找。如果在 Linux 单独运行 HUD，请为 HUD 和 Python/MCP 两边显式设置相同的绝对 `SAVEMYLIVER_HOME`；这不代表已完成 Linux 桌宠验收。

更换发行资源目录、添加或移除同名用户包后，运行 `savemyliver index` 刷新本地索引。
若已索引的包不是当前优先级所选的包，`show` 与 `search` 会显示 `package_location_changed`，普通
`savemyliver demo` 会提示重新索引，不会从旧目录执行。索引刷新不会提升活动验证等级。
