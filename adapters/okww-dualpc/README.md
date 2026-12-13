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
