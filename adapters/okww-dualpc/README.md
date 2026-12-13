# 鸣潮：本机 OKWW-DualPC 与 Yomori

游戏在独立副会话，工坊引擎和原生 Qt 界面只在本机主会话。不要同时运行 Qt 自检、活动输入和任务脚本。不要回退到本机桌面、前台输入或另一台控制机。

1. 按[通道指南](../yomori/README.md)核对实际通道、窗口、1920×1080 与 `direct_gpu`，确认队列空闲。`local/profile.yaml` 的 `games.ww.target` 和 `channel_id` 必须对应同一通道；旧设备 ID 不能沿用。
2. 使用已安装的工坊引擎及其自带 Python，默认目录为 `third_party/OKWW-DualPC-beta175/workshop-engine`。仓库轻量环境不包含引擎。以下命令从仓库根目录执行，替换占位符，默认只读：

```powershell
$engine = 'third_party/OKWW-DualPC-beta175/workshop-engine'
& "$engine/runtime/python.exe" tools/okww_yomori_task.py guide --engine $engine --channel-id '<channel-id>'
```

3. 用户明确授权并监督时才使用 `--execute`。`daily` 为每日，`daily-claim` 仅补领奖，`garden` 为周度游历，`garden-resume` 为续跑。脚本检查窗口、租约、新帧和停止标记；身份变化或失败立即停止，不用 MCP 接管。可用 `--stop-file` 指定协作停止文件。
4. 核对 `runs/services/yomori/okww/` 本次目录的 `result.json` 与脱敏截图。`observation_only` 不是执行成功，`reward_review_required` 仍须[复核领奖](../../game_packs/ww/knowledge.md)。旧路线记录与离线回归均不代表本版本已实机通过。

## 使用原版 Qt 界面检查 Yomori

只在本机 Windows 10/11 x64 主会话运行 `OKWW-DualPC-Yomori.exe`。这是 beta.175 原生 C++ 引擎的并列测试版，不是官方 EXE、独立面板或 Python 任务入口。只在副会话运行游戏和代理。先退出其他 OKWW 客户端，确认主控队列空闲、通道名和 ID 正确，鸣潮窗口为 1920 × 1080。

1. 在测试版目录运行 `.\OKWW-DualPC-Yomori.exe --yomori-check`。保持主窗和独立预览可见。自检显示 30 帧后申请、续约、关闭一次空租约，再恢复只读。自检不运行任务，不发送键鼠。
2. 检查 **双机设置** 和 `native-full-data/yomori-check-300.json`。核对当前进程、时间、通道、`rendered`、`actual`、`lease_closes: 1`、`stream_closes: 2`、`input_events: 0`、`cleanup_error: false` 和 `armed: false`。第三条流是恢复后的只读预览。识别监控开启不表示已识别角色或任务状态。
3. 要手动试用，退出自检，直接打开同一 EXE。点 **仅连接预览** 不申请输入。核实画面后，由用户在原版界面启动任务。暂停或停止会释放控制；断开设备关闭帧流。出现错误时停止并查看本次日志，不启动第二个客户端。回退时先退出测试版，再打开原安装。

测试版只接受本机回环主控、指定通道和 `Client-Win64-Shipping.exe` 的 Direct GPU 窗口 BGRA 共享帧。目标记录在测试版 `native-full-data/yomori.json`，不修改项目默认配置。没有 PNG、桌面、KMBox 或本机输入回退。试用版禁用应用自更新、计划启动、全局 F9 和任务自动重试。

## 本地构建与并列安装

准备 [锁定版本](manifest.json) 的干净 `third_party/OKWW-DualPC-upstream`、官方 `third_party/OKWW-DualPC-beta175` 和带 CMake、Ninja 的 MSVC x64。将 Qt 6.8.3 MSVC 2022 x64 的 qtbase 解到 `runs/builds/okww-yomori/sdk`，OpenCV 4.12 解到其 `opencv/build`，OpenVINO 2026.4.1 Windows x64 开发包放到 `ov/openvino`（须含 `libs/openvino.lib`）。从项目根执行：

```powershell
.\adapters\okww-dualpc\scripts\build.ps1 -Baseline
.\adapters\okww-dualpc\scripts\build.ps1
uv run python adapters/okww-dualpc/scripts/install.py --channel '<通道 ID>' --name '<通道名称>' --port 23100
```

[构建脚本](scripts/build.ps1)默认使用 Visual Studio 18 Community，可用 `-VS` 指定安装目录。[导出脚本](scripts/stage.py)仅修改隔离副本。先跑基线，再对照输入、乐园和日常的测试结果；基线已有的失败仍会告警，不视为通过。适配器或预览测试失败时不要安装。

[安装脚本](scripts/install.py)按 EXE 哈希在 `runs/builds/okww-yomori/dist` 下创建新目录，复制本机工坊，不覆盖旧版。自定义队伍默认保留在原安装中，只有在目录可读且明确需要时加 `--copy-teams`。升级时重新核对版本锁、补丁和依赖，重新验收。未验证 Windows 7。

仅 `daily --execute` 支持在已登录标题页自动进入。连续两帧确认唯一且位置稳定的「点击连接」后只点击一次，最长等待 180 秒确认队伍界面。未确认则停止，不处理账号登录、协议或验证码。
