# 第三方后端与源码参考

> **普通用户提示**：使用 SaveMyLiver 运行星铁、绝区零、终末地日常或限时活动**不需要**克隆本目录。日常脚本请直接在 Yomori「任务编排 → 添加脚本」安装官方成品包；本目录仅供需要审阅上游源码、维护本地补丁或运行 `tools/*-gamer.cmd` 源码包装入口的开发者与维护者使用。

本目录记录维护者独立克隆的后端和源码参考，以及尚未接入的上游候选。独立克隆保留各自的 Git 历史和许可证，不并入 SaveMyLiver 的 Python 包。版本记录说明当时的来源与验收范围，不要求上游永久停在该版本。更新后重新核对接口和行为，再恢复使用。

| 目录 | 游戏或用途 | 当前版本 / 提交 | 上游 |
| --- | --- | --- | --- |
| OneDragon | 绝区零 | `v2.6.1`（`3cbeda9e20a0`） | https://github.com/OneDragon-Anything/ZenlessZoneZero-OneDragon |
| OK-EF | 明日方舟：终末地 | `v2.0.33`（`d8eb64c51f8a`） | https://github.com/AliceJump/ok-end-field |
| SRA | 崩坏：星穹铁道 | `v2.27.1`（`1d172e023273`，含本地受限 MCP 补丁） | https://github.com/Shasnow/StarRailAssistant |
| hsr-currency-wars-agent | 崩坏：星穹铁道（货币战争 MCP 专用后端） | `v0.3.1` 后 `67b28baa93ac`（含本地实机修复 PR #1 / PR #2） | https://github.com/64673a/hsr-currency-wars-agent |
| March7thAssistant | 星铁（仅源码参考） | `v2026.12.2`（`8aaa9c1324ee`） | https://github.com/moesnow/March7thAssistant |
| StarRailCopilot | 星铁 UI 导航源码快照 | `562d94138ab9`（固定快照） | https://github.com/LmeSzinc/StarRailCopilot |
| OKWW-DualPC | 鸣潮双机版（含本地补丁，运行包用 `beta.127`） | `31736005aa5c`（运行包 `v0.2.0-beta.127`） | https://github.com/xueyuannnn/okww-dualpc |
| OK-WW | 鸣潮（仅保留上游来源） | `v3.8.19`（`e061da6976ea`） | https://github.com/ok-oldking/ok-wuthering-waves |
| Yomori | Windows RDP 会话与远程画面适配 | `exp/codex-zero-copy-fixes` (`c2870e48017f`，含上游 PR #6/#7/#11/#15 与零拷贝修复) | https://github.com/AITNR/Yomori |
| BetterGI | 历史分身来源与许可证快照 | `43eecc21bf70`（固定快照） | https://github.com/babalae/better-genshin-impact |

当前各第三方仓库的同步提交与状态以上表为准；`repositories.json` 保留最初克隆记录，不当作当前运行版本锁。需要完整历史时，在对应目录运行 `git fetch --unshallow`。更新前检查工作区和本地配置，不能强制覆盖。

OneDragon 独立克隆可使用独立 `.venv`（Python 3.11，包含 dev 组提供的 MCP）；SRA 独立克隆可使用独立 `.venv`（共享目录 Python 3.12，standard/server extras）。March7thAssistant 克隆未在本项目安装运行环境。若本机曾另行安装旧版 OneDragon 目录，切勿与 `third_party/OneDragon` 混用。

## 在 Yomori 通道运行 OK-EF

后续只使用 `third_party/OK-EF/`。当前固定到上游正式标签 `v2.0.33`（`d8eb64c51f8a0f31f9607ce3c109512ef2fef75d`）。原 `%LOCALAPPDATA%\ok-ef` 仅用于参考配置，不需要卸载，也不要从旧快捷方式启动。第三方克隆使用自己的 `configs/`、`.venv/` 和共享目录下的 Python 3.12，不读取旧安装的账号、通知、外部命令或定时任务。

1. 确认导航子模块已按上游提交检出并拉取 LFS 内容。使用 `uv >= 0.11.25` 和副会话账户可访问的 Python 3.12 同步锁定依赖；从 SaveMyLiver 根目录执行 `uv sync --directory third_party/OK-EF --locked --no-dev --python <共享目录中的 Python 3.12 路径>`，再运行 `tools\ok-ef-gamer.cmd --check` 做不启动助手的环境与任务序号预检。模板源子模块 `ok_templates` 用于开发；运行识别使用主克隆内已生成的模板。

   在本机可用克隆内的 uv 和 Python 续装，不修改全局 uv：

   ```powershell
   $okEf = (Resolve-Path .\third_party\OK-EF).Path
   & "$okEf\.runtime\uv.exe" sync --directory $okEf --locked --no-dev `
     --python "$okEf\.runtime\cpython-3.12-windows-x86_64-none\python.exe"
   .\tools\ok-ef-gamer.cmd --check
   ```

2. 在 Yomori 打开你在 `local/profile.yaml` 中为终末地配置的通道（不要与正在运行其他任务的通道混用）。确认目标会话在线且没有另一套工具在发送输入。在目标会话中通过官方鹰角启动器进入终末地主界面；如果启动器提前退出或画面不可见，先恢复会话，不直接运行游戏 exe，也不执行每日。
3. 在目标通道会话中运行 [`tools/ok-ef-gamer.cmd`](../tools/ok-ef-gamer.cmd)（内部调用 [`tools/yomori_okef_runner.py`](../tools/yomori_okef_runner.py)，通过 [`tools/_resolve_venv_python.cmd`](../tools/_resolve_venv_python.cmd) 直接解析 `pyvenv.cfg` 跳过 Windows `venvlauncher.exe` 跳转壳，并在进程内直接调用 [`tools/yomori_elevated_exec.py`](../tools/yomori_elevated_exec.py)，高权限 Yomori 会话下仅保留 runner 与 `OK-EF/main.py` 2 层 Python 进程；`sra-gamer.cmd`、`onedragon-gamer.cmd`、`cwagent-gamer.cmd` 在已提权会话下直接跳过提权包装，保持单层 Python 进程）。无参数时打开助手界面；传入 `--close-game --daily-reward` 时自动按类名解析当前版本 `DailyRewardTask` 的序号（`v2.0.27` 为 `17`，`v2.0.33` 因上游移除 `DailyYingTuoTask` 调整为 `16`），在需要时同会话提权运行并在结束后清理当前会话的 `Endfield.exe` 与 `PlatformProcess.exe`，便于同通道串行衔接下一款游戏。
4. 在游戏内核对行动手册或通行证的已领取状态。已无可领取奖励时，记为无可领取，不算新增完成。没有新画面时，不把启动回执或任务退出码当作完成证据。

2026-12-04 在 Yomori 软件解码（`decode_backend=software`、`render_backend=software`）条件下，Gamer 通道完成首次协议与登录态保存后，基于 `v2.0.27` 实机完成自动进入游戏、按 `F8` 领取「日常·寻机启事」及额外奖励、核对通行证与退游闭环（`01:04`，退出码 `0`），并通过干净桌面冷启动免登录复验（`01:44`，退出码 `0`）。同日升级到 `v2.0.33` 后，锁定依赖同步与 `ok-ef-gamer.cmd --check`（确认 `dailyRewardTaskIndex=16`）已验证通过；SaveMyLiver 不提供 OK-EF 原生适配器，版本或界面变化后仍须重新核验。

上游运行配置从 `ok-script` 排除 MCP；因此常规 `uv pip check` 会报告缺少 `mcp==2.3.0`。目标会话启动入口不使用 MCP，不要为消除该提示而更改锁定依赖。

## 在 Yomori 通道运行 hsr-currency-wars-agent（货币战争）

[`third_party/hsr-currency-wars-agent/`](https://github.com/64673a/hsr-currency-wars-agent)（GPL-3.0-only）提供《崩坏：星穹铁道》「货币战争」（S2「入画奇航」）的独立 MCP 与网页后端（`cwagent`）。独立克隆建议使用副会话账户也可访问的共享目录 Python 3.12 构建 `.venv`，以避免跨 Windows 账户虚拟环境权限冲突。

1. 同步锁定依赖与官方赛季知识库（不含账号凭据）：

   ```powershell
   $cw = (Resolve-Path .\third_party\hsr-currency-wars-agent).Path
   $py = '<所有参与账户可读的共享 Python 3.12 路径>'
   uv sync --directory $cw --locked --python $py
   & "$cw\.venv\Scripts\python.exe" -X utf8 -m cwagent knowledge sync
   .\tools\cwagent-gamer.cmd --check
   ```

2. 遵守单窗口单输入后端规则：可先用 `sra-gamer.cmd` 在你为星铁配置的 Yomori 通道中启动 `StarRail.exe`（`1920×1080` 窗口化）进入大世界并确认 SRA 完全退出，再在同一会话中运行 [`tools/cwagent-gamer.cmd`](../tools/cwagent-gamer.cmd)（无参数时启动 `cwagent serve` 监听 `127.0.0.1:8770`；已提权会话下直接单层运行，非管理员会话下通过 [`tools/yomori_elevated_exec.py`](../tools/yomori_elevated_exec.py) 同会话提权）。禁止在同一游戏窗口上同时运行 SRA 任务与 `cwagent serve`。
3. 外部 Agent 通过 `http://127.0.0.1:8770/mcp` 接入决策：Antigravity 可运行 `integrations/antigravity/install.py --url http://127.0.0.1:8770 --python <共享 Python 路径>` 安装全局插件（服务名 `cwagent_cwagent`）。

2026-12-04 已在 Yomori `Gamer2` 通道（Session 2，`1920×1080`）实机验证完整对局闭环：从大世界导航进入货币战争标准博弈，通过 Antigravity `cwagent_cwagent` MCP 完成 1-1 至 3-7 全节点连胜通关（最终 100 小队生命值、`SSS` 评价、晋升至紫金 7）。实测中定位并修复了 `loop.py` 中 `BOARD_TEXT` 漏排欢愉「有装备可合成」和幻月游戏·愿力「等级N X/Y」常驻面板导致 `ready_prepare` 超时的问题（[PR #1](https://github.com/64673a/hsr-currency-wars-agent/pull/1)），以及 Antigravity `cwagent-play` skill 的插件服务名、`output.txt` / `media_0.jpg` 转存与纯截断恢复说明及 `TECH_DESIGN.md` 实测状态同步（[PR #2](https://github.com/64673a/hsr-currency-wars-agent/pull/2)，`432 passed`）。

## StarRailCopilot：查阅 UI 导航

2026-11-21 加入，只用于研究页面图和到达确认，不作为新增输入后端。

- **固定提交：** `562d94138ab9943138bf1b3ed9de470773e418ca`，独立克隆、detached HEAD；这是源码快照，不是已验收的稳定发行版。
- **签出范围：** 浅克隆、`blob:none`，仅 `tasks/base`、`module/ui` 和根文件。未下载完整图片资源、安装依赖或启动程序。
- **阅读入口：** [页面图](https://github.com/LmeSzinc/StarRailCopilot/blob/562d94138ab9943138bf1b3ed9de470773e418ca/tasks/base/page.py)、[导航实现](https://github.com/LmeSzinc/StarRailCopilot/blob/562d94138ab9943138bf1b3ed9de470773e418ca/tasks/base/ui.py)、[README](https://github.com/LmeSzinc/StarRailCopilot/blob/562d94138ab9943138bf1b3ed9de470773e418ca/README_en.md)、[GPL v3 许可证](https://github.com/LmeSzinc/StarRailCopilot/blob/562d94138ab9943138bf1b3ed9de470773e418ca/LICENSE)。上游推荐模拟器；不能照搬为 PC 按键或坐标。
- **本项目用途：** 支持[星铁 UI 速查](../game_packs/hsr/ui-guide.md)的来源核对。目录由现有 `.gitignore` 排除；只登记来源，不将上游代码打包进主项目。

需要更多源码时按需扩展 sparse checkout，不自动跟踪分支、更新固定提交或执行上游代码。

## Yomori：SaveMyLiver 会话适配

Yomori 用于连接目标账户的 RDP 会话、复制画面和转发受限输入。SaveMyLiver 集成见 [Yomori 适配说明](../adapters/yomori/README.md)；上游源码、许可证和原生 FreeRDP 构建链在 `third_party/Yomori/`（当前检出 `exp/codex-zero-copy-fixes` `c2870e48017f`，基于上游 `d1751f8` 并包含已合入的 Streamable HTTP MCP `yomori 2.6.0`、Agent 桌面协议与 `direct_gpu` 零拷贝优化；旧 `Yomori-direct-gpu-pr` 已清理）。升级后重新验收，不以 Agent 心跳代替游戏、后端、Windows 会话和端口归属检查。

## 鸣潮：OKWW-DualPC

[OKWW-DualPC](https://github.com/xueyuannnn/okww-dualpc) 运行在用户本机，通过 RustDeskMCP 获取远端鸣潮画面并向同一设备发送输入。安装和验收步骤见[双机版部署指南](../adapters/okww-dualpc/README.md)。

本地源码位于 `third_party/OKWW-DualPC/`，保留上游许可与本地补丁。上游当前最新发布包为预发布版 `v0.2.0-beta.127`，默认运行引擎目录位于 `third_party/OKWW-DualPC-beta127/workshop-engine`（可通过 `--engine-dir` 覆盖）。更新源码前先检查本地修改。

### OneDragon 历史接入边界

`23001/mcp` 是早期主桌面端点，现有 OneDragon 实机开发工具拒绝使用它。真实输入需要已核验的游戏会话、后端归属和权限。停止信号仅表示已发出，必须再检查运行状态。不要同时启动旧 OneDragon 自动任务或其他游戏输入后端。

2026-11-01 曾克隆 [BetterGI](https://github.com/babalae/better-genshin-impact)（固定提交 `43eecc21bf700d3db58a174c2e66f5c90e7c69f9`）用于早期桌面分身参考。旧分身宿主与代码已彻底移除，上游许可参见 [BetterGI GPL v3 许可证](https://github.com/babalae/better-genshin-impact/blob/43eecc21bf700d3db58a174c2e66f5c90e7c69f9/LICENSE)。历史分身中的 `23002/mcp` 已由 Yomori 替代。

## 2026-12-04：正式稳定版更新

对照各上游 GitHub `releases/latest` 正式发行版核验后，将存在新正式版的四个独立克隆更新到对应标签提交（detached HEAD），并在各仓库保存回滚引用 `refs/savemyliver-backups/stable-20261204`；备份清单与本地补丁副本保存在 `runs/maintenance/stable-updates/20261204/`。

| 目录 | 更新结果 | 更新后提交 | 环境与兼容性状态 |
| --- | --- | --- | --- |
| OK-EF | `v2.0.27` → `v2.0.33` | `d8eb64c51f8a0f31f9607ce3c109512ef2fef75d` | 已按 `uv.lock` 同步；`DailyRewardTask` 序号由 `17` 变为 `16`，`ok-ef-gamer.cmd --daily-reward` 改为按类名动态解析并通过 `--check` 预检 |
| SRA | `v2.25.1` → `v2.27.1` | `1d172e0232732787172247b2ef0242d800a3da94` | 保留本地 `SRAServer/mcp/` 受限控制补丁与共享 `.runtime/cpython-3.12.0`；editable 元数据已更新为 `2.27.1`，`sra-gamer.cmd --check` 与 `uv pip check` 通过 |
| March7thAssistant | `v2026.11.8` → `v2026.12.2` | `8aaa9c1324eebd117eef93c87066590870d0aa2b` | 仅源码参考，无独立运行环境 |
| OK-WW | `43ef519f303b` → `v3.8.19` | `e061da6976ea1fe999922ca3d3b40015d394ade8` | 仅保留上游来源，鸣潮实际运行使用本机 `OKWW-DualPC` |
| OneDragon | 保持 `v2.6.1` | `3cbeda9e20a0bf1ab84ab56861bb01b7ee668aa8` | 已是上游最新正式版，`onedragon-gamer.cmd --check` 与 `uv pip check` 通过 |
| OKWW-DualPC / Yomori / StarRailCopilot / BetterGI | 保持现有提交 | 见顶部总表 | 分别因含本地补丁、`beta.127` 已就绪或属于固定参考快照而不做盲目覆盖 |

## 2026-11-13：历史正式稳定版更新记录

官方 `releases/latest` 页面与远程发布标签交叉核验后，固定到当时的发布提交（detached HEAD），没有追踪开发分支。`repositories.json` 保留最初克隆记录，不当作当前运行版本锁。

| 目录 | 2026-11-13 结果 | 2026-11-13 当时提交 | 当时环境状态 |
| --- | --- | --- | --- |
| OneDragon | 更新到 v2.6.1 | 3cbeda9e20a0bf1ab84ab56861bb01b7ee668aa8 | 已按正式版 uv.lock 同步，保留额外安装包 |
| SRA | 更新到 v2.25.1 | b92a06e593af64654d2815b61e7c00a6ac74fcf9 | editable 安装元数据已从 2.25.0b3 更新到 2.25.1 |
| OK-EF | 更新到 v2.0.18 | a5a5583acee4d89a07123918a210f249b2b87e40 | 仅源码，不额外创建环境 |
| March7thAssistant | 更新到 v2026.11.8 | 17ec9ddc82208aa2f2e01f4deaa20527ff176490 | 仅源码，不追随后续开发提交 |
| BetterGI | 保持已验证来源 | 43eecc21bf700d3db58a174c2e66f5c90e7c69f9 | 本项目引用的四个文件与新版一致，无需为当前用途更新 |

### 2026-11-13 同步与兼容处理（历史记录）

- 主项目当时更新 pydantic 2.14.3、其依赖 pydantic-core 2.50.4、ruff 0.17.5；MCP、Pillow 的主版本约束不变。`pyproject.toml` 增加 `prerelease = "disallow"`。
- OneDragon 旧 `.venv` 的 home 指向已不存在的 Python，改为项目内 `.runtime/cpython-3.11.15`，未重建虚拟环境或切换 Python 版本。
- OneDragon 正式依赖更新 certifi、charset-normalizer、urllib3，并加入 vgamepad 0.2.0；使用 `VGAMEPAD_SKIP_VIGEMBUS_INSTALL=true` 完成 Python 包安装。后续维护应从后端目录执行或使用 `uv sync --directory third_party/OneDragon --locked --group dev --inexact`，避免其相对 cache-dir 在主项目根目录生成缓存。
- SRA 正式只读客户端支持 PNG/JPEG：先验证实际编码，再按格式保存原始字节；仍拒绝路径文本、损坏数据和其他图片格式。客户端保留已有 5000 端口默认值；SRA 默认服务端为 5073，使用实际端口对应的 `--url`。

### 2026-11-13 当时验证与回滚（历史记录）

- 当时测试基线为 83 passed，主项目锁文件与 `src`/`tests` 静态检查通过（当时 `tools/` 遗留的 Ruff 问题已在后续迭代清零，当前基线以 `uv run pytest` 与 `uv run ruff check .` 为准）。
- 备份位于 `runs/maintenance/stable-updates/20261113-023625/` 与 `20261113-023431/`；在对应克隆中可用 `git for-each-ref --format='%(refname)'` 查找以 `/stable-20261113-023625` 结尾的历史回滚引用。回滚前停止对应服务、确认本地改动，再同时恢复相应源码与依赖，不强制重置工作区。
