# 绝区零 / OneDragon

通用活动使用[多游戏活动 MCP 标准](../../docs/operations/game-mcp.md)。下文的一条龙接口只用于绝区零专用任务；不要在同一窗口同时启用两个输入后端。

计划来源：[ZenlessZoneZero-OneDragon](https://github.com/OneDragon-Anything/ZenlessZoneZero-OneDragon)。
当前状态：源码已克隆到 third_party/OneDragon，独立环境已安装，原生 MCP 已实机连接。日常队列通过 `tools/onedragon-gamer.cmd` 触发，限时活动探索与执行统一通过 SaveMyLiver MCP 接入 Yomori 通道；通用 CLI 适配器/自动重放仍未接入。

旧桌面分身启动器（早期 `23002/mcp` 端点）已退役并移除。2026-12-04 已修复 `third_party/OneDragon/.venv` 运行时路径，新增 [`tools/onedragon-gamer.cmd`](../../tools/onedragon-gamer.cmd)，并在 Yomori `Gamer` 通道（Session 3，`1920×1080`）完成 `onedragon-gamer.cmd -c` 完整日常与「实战模拟室 · 赏金专项」体力战斗实机闭环（自动关游戏并释放按键，退出码 `0`）。

Yomori 便携主控端支持连接独立 Windows 会话并通过内置进程内 MCP 提供 `1920×1080` 桌面原图与无状态键鼠控制，详见 [Yomori 适配说明](../../adapters/yomori/README.md#主控进程内-mcp-服务)。

已用原生 check_game_window、analyze_screen(save_image=True)、click_game、key_tap、get_run_status 验证真实菜单/活动操作。analyze_screen 返回截图文件路径；工具实际打开PNG后才能作为视觉证据。截图1920×1080；最初主桌面窗口2560×1440，当前独立会话窗口1920×1080。

早期开发工具 `tools/onedragon_step.py` 与 `tools/repair_grid.py` 已随桌面分身退役移除；当前单步观察与输入统一由 SaveMyLiver MCP（`game_observe` / `game_act`）提供，并使用 `runs/locks/` 本地窗口互斥锁（该锁不能拦截独立外部 MCP 或人工输入）。

`key_tap` 的同步上游实现按 `press_time` 后释放；本项目只发 `0.12` 秒短按。客户端取消不证明服务端取消，取消时额外等待输入完成，无法确认则停止。原生 `stop_run` 只停止原生任务，不能当作任意键盘释放接口。

## 历史接入与故障排障摘要

- **2026-11-24 启动器缓存与 Native 输入核验（历史实测）**：本机旧版 `D:\zzz-one-dragon` 不含 MCP 接口，不能与 `third_party/OneDragon` 混用。初次在 `Gamer` 启动米哈游启动器时曾遇到 WebView 白屏，重建 `Gamer` 账户 HoYoPlay 的 `GPUCache`、`Cache`、`Code Cache`、`DawnCache` 并保持 Yomori 内嵌桌面模式后恢复正常。同日完成 `YomoriNativeInputGuard` 与 `tools/yomori_native_input.py` 接入，实测在 Session 2（`Active`）完成 `1920×1080` 连接与 `Enter` 键派发身份复核。

## 2026-11-25：MCP 鼠标进入游戏验收

使用 Yomori 主控内置 MCP 复用 Gamer 会话，不建立第二条 RDP 连接。通过已有身份守卫与会话内只读前台检查，确认游戏账户、完整路径、窗口及 1920×1080 客户区；未使用进程路径缺失豁免。

修复鼠标事件顺序与发送回执后，在本机 Yomori 不处于前台、Gamer 内绝区零处于前台的条件下，单次鼠标点击使标题页进入登录流程，后续画面显示“决战于黎明之前”签到活动页。本次验收只使用鼠标，没有使用 Enter，也没有领取奖励或执行活动关卡。

点击回执仅证明 FreeRDP 接受发送，游戏结果必须独立验图。MCP 服务尚未内嵌完整游戏身份守卫，仍需调用方核验；远端游戏失焦、最小化、锁屏和断线状态不在本次验收范围。接口行为与停止条件见 [MCP 鼠标操作说明](../../adapters/yomori/README.md#使用鼠标点击并检查结果)。

## 2026-11-25：第六天签到奖励领取

在“决战于黎明之前”签到页通过 Yomori MCP 单次点击第六天“领取×60”。后续实际查看“获得：菲林 60”弹窗，单次鼠标关闭确认框后，再次验图确认第六天显示“已领取×60”。第七天卡片显示 ×120，未进行领取或改动；没有进入活动关卡、消耗付费资源或执行旧活动包。

期间主控最小化触发全局解码暂停，点击前后观察一度返回同一旧帧。没有重复领奖；重启同一主控并重连原通道后才确认奖励已到账。游戏 PID 保持不变，主控配置哈希前后一致。当前要求主控不最小化、不收进托盘，可保持失焦；详见 [主控最小化时停止输入](../../adapters/yomori/README.md#主控最小化时停止输入)。

本次结果只证明这次签到领取和确认操作成功，不代表持续自主活动执行或最小化支持已验收。每步完成后释放了控制租约。

## 漂流画集：进入未完成拼图

从签到页点击左上角返回场景，按 F1 打开 EVENTS，选择「修复吧！漂流画集」→「前往」并确认传送。靠近「漂流画集发起布」，名称两侧出现选中标记后按 F，选择「开始修复」。活动说明列出 5 册画集。此次进入时第一册已有三个绿勾；已打开第二册「布文逸事」第 1 幅拼图，尚未验证拼块操作、通关或本活动领奖。

2026 年 11 月 27 日实机确认五册共 15 幅拼图均已完成。限时奖励尚未领取。入口、棋盘规格、原图比对、交换规则和完成证据见[漂流画集活动包](../../event_packs/zzz/drift-canvas/SKILL.md)。活动包当前为只供检索的草稿。

## 2026-12-06：Yomori `direct_gpu` 与「台前试镜」活动包实机闭环

在 Yomori `direct_gpu` 纯显存直传模式（`Gamer` 通道，Session 2，`1920×1080`，Rust Agent `3.4.0 → 3.4.1`）下，经 SaveMyLiver MCP 链路完成绝区零 3.4.0 冷启动与「台前试镜」两关全通关：

- **01 挽昼**：完成三阶段教学引导（含局部裁剪检测自动关闭闲置重弹的「战斗引导」弹窗）与 `0/8 → 8/8` 实战清怪，触发 `WIPEOUT` 并确认结算奖励（菲林 ×20、资深调查员记录 ×5、进阶芯片 ×10）及活动页绿勾。
- **02 知更鸟（联动）**：沉淀为可复用草稿活动包[台前试镜](../../event_packs/zzz/stage-screening/SKILL.md)（`graph.yaml` + `skills/trial_combat.py` + 5 个静态模板 + UID 脱敏反思切片）。首跑触发 `handoff` 暴露两处跨角色共性缺口后，增量补齐「释放 `E`/`Q` 后检测 `Space ASSIST` 触发快速支援」并将战斗 HUD 锚点切换为不透明右下角普攻图标；复跑 `run_event_graph("zzz.stage-screening")` 7 步全自动完成全部教学与清怪，取得 **S 评价（03:44）** 并核验「台前试镜」两关全绿勾。

关于一条龙独立自动战斗：核对 `third_party/OneDragon` 的 `AutoBattleApp`（`app_id="auto_battle"`）属于副会话内无结算退出条件的常驻辅助，当前 Yomori 任务目录未注册独立自动战斗任务，仍以 SaveMyLiver 原生状态图与微技能保持单一输入后端闭环。活动包当前状态为 `draft`，仅验证 3.4.0 PC 简中 `1920×1080` 下的挽昼与知更鸟两关。
