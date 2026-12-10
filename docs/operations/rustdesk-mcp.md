# 并行试运行 RustDeskMCP

本页说明独立 Windows 客户端的本机试部署，以及 SaveMyLiver 的 RustDesk DualPC 单步与受监督每日入口。入口支持远程帧、受监督的单次点击和单键输入，以及经 `desktop_input` 校验的受监督战斗与每日任务；无人值守重放与远程进程句柄验证仍未开放。

> **新用户能力边界说明**：
> - 上游 `YaoxinCS/RustdeskMCP` 发行版（`v1.4.6-mcp.1`）当前仅提供**只读远程取帧与受监督单步点击/热键**，不包含 `desktop_input`。
> - 下文涉及完整每日、每周乐园与自动战斗的 `tools/okww_rustdesk_combat.py` 依赖尚未合入上游的本地自编译 `desktop_input` 客户端与 `OKWW-DualPC v0.2.0-beta.127`，目前面向具备源码构建条件的高级用户。
> - 下方带日期的本地构建哈希与 `runs/services/...` 路径均为维护者历史实测档案；其他设备部署时请使用自己的实际路径与设备 ID。

## 当前本机验证（维护者历史部署记录）

2026-11-25 的工作区试部署使用第三方 `YaoxinCS/RustdeskMCP` 发布包 `v1.4.6-mcp.1`。原版 RustDesk 为 `1.5.1+68`，便携版为 `1.4.6+64`；没有覆盖、卸载或降级原版。

- 当前本机程序位于 `runs/services/rustdesk-mcp/desktop-input-fastpng-14dc9f4674bc/RustDeskMCP.exe`（上一版 `desktop-input-recovered-e58e0e78b1f8` 原样保留用于回滚）。
- 独立配置：`%APPDATA%/RustDeskMCP/config/`。原版仍使用 `%APPDATA%/RustDesk/config/`。
- 程序以 `RustDeskMCP` 应用身份启动，已核对独立进程、窗口和监听端口；首次部署时原版四个进程均保持运行，没有替换原版服务。
- 已迁移两条设备 ID 收藏、上次连接记录和键盘布局，启动后再次核对一致。仅生成无密码的设备配置占位；原有设备别名没有自动复制。
- 没有复制密码、本机身份私钥、账号令牌或地址簿。后续按用户明确请求，仅从旧 `RustDesk2.toml` 的 `[options]` 迁移 `custom-rendezvous-server`、`relay-server`、`key` 三个服务器字段；`key` 经格式检查为 32 字节服务器公钥，不是客户端身份私钥。重启后逐项读回一致，原版和 UU 进程保持运行。
- 首次部署时两个 MCP 开关均为 `N`。后续按用户开启意图，移除了与旧版界面冲突的新字段覆盖，当前保留 `enable-mcp-agent=Y`；见下文诊断记录。
- 初次初始化的 HTTP 503 已通过配置兼容修复消除；后续初始化和工具发现返回 HTTP 200。接口可访问不等于远端控制或长期稳定性已通过。
- 用户已人工建立过远端连接；本次诊断未发送远端键鼠，也没有进行 DualPC 后台任务验收。

首次部署的迁移摘要和复核结果归档在 `runs/services/rustdesk-mcp/diagnostics/initial-deployment-records/`。摘要记录字段名、匹配结果和回退信息。

## 包校验与安全边界

下载 ZIP 的 SHA-256 已与发布页提供的摘要核对：

```text
940410dd10c877691d53c257c73a8861171b31f0756e913c0e1fb9b4c11f07f1
```

包内可执行文件未带 Authenticode 数字签名。摘要匹配只能证明与下载来源提供的包一致，不等于确认代码安全或完成可复现构建。

对上游快照 `abbd7d1a287980c91f979b5239c05ae0e08059e2` 的源码检查发现：应用身份可独立设置；MCP 监听地址固定为回环地址；HTTP 响应允许任意跨站来源，当前请求处理未见令牌鉴权。首次部署因此保持 MCP 禁用；用户后续请求启用后只做短时本机诊断。这个安全限制尚未修复，不得将接口暴露到局域网或公网，也不应在日常浏览网页时长期启用。

## 启动和人工连接

在项目根目录检查现有进程后，通过 Explorer Shell 启动已准备的便携副本。这样 RustDeskMCP 不会绑定到当前 PowerShell 或后台任务的生命周期。

```powershell
Get-Process RustDeskMCP -ErrorAction SilentlyContinue
$exe = '<你的 RustDeskMCP.exe 绝对路径>'
Start-Process -FilePath 'explorer.exe' -ArgumentList ('"' + $exe + '"')
```

新窗口需要由用户手动选择正确的游戏电脑并完成授权。不要在聊天或命令行中提供密码。按用户后续请求，已从普通客户端迁移自建 ID 服务器、中继服务器与服务器公钥，并在重启后核对三个字段一致。配置一致不等于远端连接或登录授权已通过；密码和本机身份私钥没有复制，迁移书签也不等于迁移登录权限。
当前 MCP 按用户请求启用，仅用于短时本机诊断。现有实现仍未补齐令牌鉴权与来源校验，正常办公前应在界面关闭 MCP；不要映射到局域网或公网。后续还需完成闪退定位、输入停止保护、画面时效、本机修饰键隔离和断线释放验证，才可接入 DualPC 后端。

## 源码构建范围

初始试部署使用独立发布包验证配置迁移与启动隔离，后续按需针对 `desktop_input` 编译本地 `librustdesk.dll` 候选（见下文[滚轮和独立按键候选](#滚轮和独立按键候选)）。修改 MCP 鉴权或输入行为时，必须固定源码提交、准备 Flutter/MSVC/CMake/vcpkg 依赖并单独验收，不能用旧二进制的结论替代新构建。

## 宿主生命周期与历史故障排查

从终端子进程或自动化任务直接启动 `RustDeskMCP.exe` 时，实例可能随父任务 Job 结束而退出；日常应通过 `explorer.exe` Shell 或桌面双击启动，避免继承自动化宿主的生命周期。

2026-11-25 试运行原版便携包 `v1.4.6-mcp.1`（`1.4.6.64`）期间记录了以下历史限制（证据归档于 `runs/services/rustdesk-mcp/diagnostics/`）：

- **开关字段冲突（已修复）**：发布包 Flutter AOT 使用 `enable-mcp-agent`，而早期配置同时写入 `enable-mcp-server=N` 会导致初始化返回 HTTP 503。删除多余的 `enable-mcp-server` 覆盖并保留 `enable-mcp-agent=Y` 后，初始化与 `tools/list` 恢复 HTTP 200。
- **原版 `v1.4.6-mcp.1` 稳定性与能力边界（历史实测）**：原版便携包缺少 `desktop_input`（仅提供单击与热键，无独立键鼠按下/释放与滚轮），且在自建服务器 `21114` 心跳不可达或长时间运行后曾出现间歇性无请求退出及 `0xC0000374` 堆损坏（`RunAs` 提权不能消除该退出，缺少同版本 `printer_driver_adapter.dll` 仅影响打印服务日志）。因此原版 `v1.4.6-mcp.1` 仅用于单步诊断，连续战斗与日常须使用下文支持 `desktop_input` 的本地重建客户端（如 `desktop-input-recovered-e58e0e78b1f8`），并在每次操作前后核验会话与画面。

## 回退

1. 从新客户端正常退出 RustDeskMCP，不关闭普通 RustDesk 或 UU。
2. 确认 RustDeskMCP 进程结束，且其 `59940` 监听消失。
3. 若决定放弃试部署，再删除上述便携运行目录和独立的 RustDeskMCP 配置目录。不要删除普通 RustDesk 的安装、配置或服务。

关闭窗口可能仅进入托盘，回退时应确认进程确实结束。若只撤销服务器迁移，在 RustDeskMCP 完全退出后恢复独立配置目录中的 `RustDeskMCP2.toml.before-server-migration-*.bak`；不要改动普通 RustDesk 的配置。
## SaveMyLiver RustDesk 传输适配器

`src/savemyliver/backends/rustdesk/client.py` 和 `tools/rustdesk_dualpc.py` 通过本机回环 MCP 打开桌面会话、读取 PNG 帧并执行单步输入。入口要求核对设备 ID、1920×1080 分辨率和新帧。默认点击和按键仍需在本机终端输入 `RUN`。

SaveMyLiver 对每次 MCP 返回的 PNG 解码一次，并将独立的 RGB 图像副本交给调用方，无需修改配置。此优化只减少 SaveMyLiver 收到帧后的本地处理时间，不改变 RustDesk 的直连或中继路径、编码设置和面板 `delay`。本地收到帧的时间也不等于远端生成帧的时间。

输入前，SaveMyLiver 读取 `get_desktop_frame` 的 `structuredContent.capturedAtMs`。按原生客户端约定，此字段是本机 MCP 解码对应远端视频帧时的 Unix 毫秒时间，同一缓存帧应保持同一个值。时间须逐帧递增，且距当前时间不超过 5 秒。字段缺失、时间超前、过期、重复或尺寸变化时，客户端停止新的输入。旧服务仍可用 `inspect` 查看单张快照。当前部署的字段来源和更新行为待实机验证。

### 执行已授权的单次点击

1. 确认同一窗口没有其他输入方，用 `rustdesk_dualpc.py inspect --peer-id <设备ID>` 保存画面。核对目标窗口和按钮；不要用于输入密码、验证码或处理安全告警。
2. 指定 `click --peer-id <设备ID> --x <X> --y <Y> --execute-reviewed-click --reference-run <观察目录> --reference-sha256 <before.png的SHA-256> --target-roi <X1 Y1 X2 Y2> --anchor-roi <X1 Y1 X2 Y2>`。使用原生像素坐标；两个区域不能重叠，第二个区域用来复核窗口。针对需要按压时长的滚动列表项，可追加 `--hold-ms <40-500>` 通过 `desktop_input` 发送带按压保持的左键点击。此方式只支持一次左键单击，必须先取得明确授权，不能放入无人值守重放。
3. 使用快捷键时，把 `click --x <X> --y <Y> --execute-reviewed-click` 换成 `key --key f2 --execute-reviewed-key`（也可使用 `esc`；在已部署 `desktop_input` 的本机客户端上可追加 `--desktop-key` 走独立按键边沿队列）。两个区域都应是当前游戏界面的可辨识标记。一次只发送一个键。
4. 新帧匹配才会发出输入。检查 `summary.json` 和 `after.png`；回执不等于游戏结果，远程进程及窗口句柄不由 MCP 验证。匹配失败、回执或后置画面不确定时停止，不自动重试。

发布版 `59940` 的单击接口无法完成琳奈蓄力等长按。SaveMyLiver 默认会在发送按钮事件前停止。独立按下和松开的进度见下方[本机长按诊断候选](#本机长按诊断候选)。

2026-11-25 实机验收使用目标 `<设备ID>` 完成 1920×1080 帧获取和坐标 `(560, 420)` 的鼠标移动，回执成功，随后确认输入锁已释放。离线测试覆盖同步控制、原子输入、停止清理和远程设备回归。远程游戏进程身份、窗口句柄、连续活动、断线重连和游戏响应仍须按次独立核验。

### 鸣潮每日单步实测

2026-11-30，在本机以受监督方式运行 beta.56 的 OKWW 识别，通过 SaveMyLiver RustDeskMCP 复用设备 `<设备ID>` 的既有会话。两次分别核对目标、发送一次左键并读取后续远端帧。登录奖励使「活跃行迹」从 0 升到 20，登录行移出待领列表；20 分宝箱随后显示「获得」。两次检查均未发现本机前台切换。证据保存在 `runs/services/rustdesk/dualpc/okww-daily-live-20261130-1726/`。

此测试由 beta.56 自带的 Python 无界面运行，调用了 `DailyTask` 的识别和交互方法，但未调用 `DailyTask.run()`，也未启动官方 GUI。单步目标校验与转发由诊断脚本完成。官方 GUI 没有 SaveMyLiver RustDeskMCP 设备选项，不能接管这次独立诊断。

续测用原生 `NativeReader` 只读检查同一远端连接，再通过 OKWW 识别和单步输入关闭奖励弹窗。后续远端帧确认活跃度 20/100、体力消耗 0/180，本机前台检查通过。进程、读取器和结果记录在同一证据目录的 `resume-1754/`。

这些测试没有启动无音区或聚落战斗。原生任务需要滚轮、持续走位和战斗输入；发布版单击、按键和候选组合键不能代替这些能力。独立按下和松开、停止与断线清理及连续后台运行通过实机验证前，不启动完整任务。

## 组合键点击

`RustDeskMcpControl.send_key_click_chord` 使用同一回环 MCP 和输入锁。仅当服务在 `tools/list` 中公开 `key_click_chord` 时发送。此工具面向 Windows 远端，接收 1–8 个受支持的物理键。`["alt"]` 表示按住 Alt 完成一次点击，再松开；`["ctrl", "shift"]` 表示按顺序按下两个键并按逆序松开。它不是跨请求的长按接口。

从已核对的远端新帧选择坐标。客户端携带公开句柄和实际会话 ID，校验排队回执；须用后续远端帧确认游戏响应。旧服务不支持时停止，不降级为普通点击。本机候选已验证工具枚举、错误会话与无效键拒绝，以及 1920×1080 远端取帧。候选 `146cf0c` 在按键和点击之间等待 80 毫秒，实测从鸣潮开放世界打开「先约电台」；该次观察到本机焦点变化，原因未确认。后续 `Esc` 返回开放世界且本机焦点不变，不等于组合键的后台焦点验收。候选随后以 `0xc0000374`（堆损坏）退出，不用于无人值守运行。

Windows 源码构建按 RustDeskMCP 的 `flutter-build.yml` 固定 LLVM 15.0.6、vcpkg `120deac3062162151622ca4860575a33844ba10b`、`x64-windows-static` 和 MSVC。将 `LIBCLANG_PATH` 指向含 `libclang.dll` 的目录，在静态依赖安装成功后再编译 `librustdesk.dll`。不要用较新的 vcpkg 自带 NASM 3.01 构建该版本的 `aom`：该组合会在多遍优化检测失败，固定 vcpkg 使用 NASM 2.16.03。

## 滚轮和独立按键候选

本地源码候选在同一回环 MCP 上增加 `desktop_input`，仅用于已加锁的 Windows 远端主屏。SaveMyLiver 调用方通过 `RustDeskMcpControl(..., enable_desktop_input=True)` 显式启用；如果 `tools/list` 未列出该工具，连接前停止，不回退到短按或本机输入。现有单步入口默认不启用。

- `wheel`：先在已校验的位置提交远端指针移动，间隔 70 毫秒后，按格提交 `+1` 或 `-1` 垂直滚轮事件，不把多格合成一次大滚动。正值向上、负值向下，一次最多 100 格。回执仅确认本地入队，不确认指针已经到位或列表已经移动。
- `key_down` / `key_up`：同一实际会话以 `pressId` 配对，按下最长 6 秒。超时尝试在原发送队列松键，不能转发到重连后的队列；超时后不自动重按。
- `release_all`：关闭控制器时先清理持键，再解锁。`released` 是松键事件的排队数，不是远端确认数；服务断开、重启或远端已离线时不能凭此证明完成清理。

该候选不包含战斗鼠标长按的实机验收。切换候选后，先在无消耗场景核对滚动、按住/松开与停止，观察本机前台是否切换；普通 Map 键的远端断线释放和连续后台运行均需实测。未通过前不启用完整日常或无人值守。

首个本地候选的源码快照位于 `runs/services/rustdesk-mcp/diagnostics/desktop-input-candidate/`，基于 `146cf0cfdfbb8573875e3cdb043a6c060bff1ca1`。其中 `tracked-source.diff` 记录两个既有 Rust 文件的改动，`desktop_input.rs` 对应新增的 `src/agent_bridge/desktop_input.rs`。该快照不包含后续逐格滚轮修订，未发布到上游仓库。

首个候选的 `librustdesk.dll` 使用 `cargo build --release --lib --features flutter,hwcodec,vram` 构建，保留原版全部 350 个导出。SHA-256 为 `49FFBBC7C4F3A20E8DFCF5355DDC1C3C1B768D179D44E8EDF15B2C6E80E9070A`。在载入 VS 开发环境后再设置固定的 `VCPKG_ROOT`，否则 VS 可能改回自带目录。

### 候选切换后的实机结果

2026-11-30，用独立目录中的候选替换了本机 `127.0.0.1:59940` 的旧 MCP 进程。旧包保留用于回滚，普通 RustDesk 未停止。首次最小化启动可枚举工具，但进程随后退出；该时段未找到对应的 Windows 应用崩溃事件。以受跟踪的后台任务重新启动后，`tools/list` 返回 `desktop_input`，设备 `<设备ID>` 的 1920×1080 主屏可由 OKWW 原生读取器读取。

无音区列表的滚轮请求返回已排队，包括 OKWW 原生滚动点位，但后续远端帧未证实列表移动。`Esc` 独立按下和松开均收到队列回执，随后 OKWW 确认游戏由菜单回到开放世界；本机前台监测未发现切换。该结果不单独证明松键在远端实际生效。走位测试在输入前被画面校验拦截，没有发送移动键；未测试断线松键或战斗。最后核实的每日进度仍为 20/100、消耗体力 0/180，未启动完整每日。证据见候选目录下的 `live-20261130/`。

逐格滚轮修订的 DLL 和源码快照位于 `runs/services/rustdesk-mcp/diagnostics/desktop-input-wheel-revision/`，SHA-256 为 `FBB39EE4073EFDFB56FB39A245996D0D2234F7E7666B6047FF34F7787BBD2B9B`。首个候选以 `0xC0000374` 异常退出后，从独立目录启动修订版；已核对 `127.0.0.1:59940` 和 `desktop_input` 工具枚举，未验证新版的远端输入。普通 RustDesk 与旧包保留。滚轮需在已确认可滚的列表验证，不沿用旧回执作为成功依据。

走位诊断改用任务 HUD 和小地图做输入前锚点，仍拒绝不匹配的画面；动态地面只用于输入后观察。历史帧离线回归确认同场景可通过、菜单帧被拒绝。实机复测在发键前再次检测到两个锚点不匹配，未发送移动键，本机前台未变化。角色位移、实际松键和断线清理仍需分别验证。



## 验证 OKWW 单场战斗

如需执行每日，请使用下方的[原生每日入口](#运行一次-okww-每日)。

在本机核对监听 59940 的进程号、远端设备 ID 和对应 RustDeskMCP 窗口的完整标题。将项目的 `src` 和 `tools` 加入 `PYTHONPATH`，再用 beta.127 自带的 `workshop-engine/runtime/python.exe` 运行 `tools/okww_rustdesk_combat.py --mcp-pid <进程号> --peer-id <设备ID> --window-title "<完整窗口标题>"`。默认只读，结果保存在 `runs/services/rustdesk/dualpc/combat-*/result.json`。

单场模式 `--execute-one` 只调用一次原生 `TacetTask.combat_once()`。它要求队伍和敌人已在画面中，且没有已有奖励提示；不会从菜单导航进本、消耗波片领奖或重新挑战。采集与输入使用同一个 RustDeskMCP 会话。服务须公布 `desktop_input` 的 `button_down`、`button_up`、键盘按下和释放、滚轮及 `release_all`。不要改用 59941 或本机输入。函数返回不代表胜利，须另看战后画面。

2026-11-30，原生任务的只读预检识别到的远端画面实际为「活跃行迹」，未检测到队伍或敌人，游戏输入次数为 0。更新 59940 后已验证新服务公布鼠标按下和释放能力，且能从设备 `<设备ID>` 的显示器 0 读取 1920×1080 帧。但重连前后本机前台窗口不同，未执行实机长按或战斗。先排除焦点变化，再验证按下、主动释放及一场战斗的结束画面。不要据此开启无人值守日常。

## 运行一次 OKWW 每日

每日入口复用本机 beta.127 的原生每日、子任务和识别。RustDeskMCP 为同一个设备会话提供画面与输入，远端只运行鸣潮和 RustDesk。仅支持人工监督下的单次执行，无人值守重放尚未开放。

启动前检查本机 MCP 的 `tools/list`。旧便携发布包可以连接和取帧，但不提供 `desktop_input`。2026-11-30 保存的逐格滚轮修订发布了滚轮和键盘按下、松开，缺少每日所需的鼠标按钮按下、松开。使用同时提供这些动作的本机客户端，再核对同一设备和显示器。

2026-12-04，从本机留存源码重建的独立客户端 `desktop-input-recovered-e58e0e78b1f8` 已通过 `tools/list` 检查。客户端公布了滚轮、独立键鼠按下和松开及 `release_all`，并从设备 `<设备ID>` 的显示器 0 读取了 1920×1080 画面。同日先在 DX12 下验证了无界面 `dualpc` 钩子、索拉指南静态页面取帧与无音清剿（沉心域无音区）进本战斗输入（`runs/services/rustdesk/dualpc/daily-e76a23f9f7214d7689dfc69359347061/`）；遇到远端 DX12 场景切换异常退出后，在远端启动器勾选「使用DX11启动」，通过 `tools/okww_rustdesk_combat.py` 完成 180 点以上结晶波片消耗（模拟领域）、达成 100/100「活跃行迹」积分，并由 `daily-verification.png` 目视确认全部 5 个活跃度宝箱及邮件奖励已领取（证据见 `runs/services/rustdesk/dualpc/daily-36cacb84d17a4c13aa6c35a54e1e4f3a/` 与 `runs/services/rustdesk/dualpc/daily-bc507889e20d459c949e2ccc82c2afeb/`）。注意：远端便携版 RustDesk 未安装系统服务时受 Windows UIPI（错误码 `5`）限制，无法向高完整性窗口发送输入。

`CombatControl` 在每次取帧时按 `20` 毫秒轮询递增的 `capturedAtMs`；遇到 DXGI 桌面复制在静态菜单下停止出帧时，先等待 `0.05` 秒确认无新帧，再接受同一活动会话 60 秒内的静态画面，时间戳回退或会话变化时立即停止。`CombatDevice` 直接从已校验的缓存帧转换为独立 BGR 数组以省去多余整帧拷贝，在连续菜单等待超过 `3.5` 秒时自动刷新并核验最新远程帧，对长按移动和蓄力按 `3.5` 秒续期使单次持有不超过服务端 `6` 秒保护上限，对远程中键锁定维持至少 `150` 毫秒按压，并实现连续拖拽 `swipe`（兼容 `Task.swipe` 的毫秒参数与 `NativeActivity` 任务的浮点秒参数，从按下到释放保持完整）以及 `clickable()` 与 `client.release_all()` 接口。无界面入口在进入战斗前一次性预加载全量 `FeatureSet` 模板以避免战斗中途反复读取磁盘 JSON，打开索拉指南前自动切离可能拦截快捷键的 2 号位角色，在侧边栏页签仍处于未选中灰度态时补点一次，并为「周度游历」金色游历值（含单数字 `0`）提供二值化放大 OCR 兜底。

2026-12-04 同日针对自动战斗顿挫问题完成快速取帧修订（`runs/services/rustdesk-mcp/desktop-input-fastpng-14dc9f4674bc/`，`librustdesk.dll` SHA-256 为 `14DC9F4674BCB1BD03EC0C908AD730BC8BE1A6EF3E7355A80CD259A4B8CA431D`，源码差异与 `desktop_input.rs` 归档于 `runs/services/rustdesk-mcp/diagnostics/fast-png-revision/`）：将 `agent_bridge.rs` 中 `encode_png` 由原先耗时约 `435` 毫秒（`2.2` FPS）的 `repng::Options::smallest` 改为无滤波快速编码 `repng::Encoder::<_, repng::filter::None>::new(&repng::Options::fastest(...))` 并增加同 `(session, display, capturedAtMs)` 已编码帧复用。通过 `explorer.exe` 重启切换后实测：设备 `<设备ID>` 的 1920×1080 单次 `get_desktop_frame` HTTP 耗时降至 `17.2–37.4` 毫秒，端到端 `CombatDevice.get_frame()` 稳态耗时降至 `36.1–47.2` 毫秒（约 `19–28` FPS），单步按键往返与 `OKWW` 只读世界预检（`runs/services/rustdesk/dualpc/daily-b99521c6b27c4c738dbc547daf002df6/`）均核验通过。随后使用 `--execute-garden` 完成「幻梦游园 · 狂想」周常乐园实测：从 `0/6000` 起自动开局、切换 `MAX` 速度、选牌购置商品及中途闪断重连续跑，最终达成 `6000/6000` 游历值并由 `garden-verification.png` 目视确认 6 个周度里程碑宝箱全部领取完毕（证据见 `runs/services/rustdesk/dualpc/garden-9ed9352d04f041dc93cb492825a2ea8e/` 与 `runs/services/rustdesk/dualpc/garden-433fa173d9da46b78f123e6e44dddc82/`）。

1. 在本机连接目标设备，把远端鸣潮停在有队伍的开放世界（远端出现 DX12 场景崩溃时，先在启动器勾选「使用DX11启动」；切换图像至流畅档位后，需在游戏「设置 → 图像」确认显示分辨率仍为 `1920×1080`，避免内部分辨率缩放造成边缘点击坐标偏移）。在本机核对端口 59940 的监听进程号，以及同一进程拥有的 RustDeskMCP 远程窗口完整标题。用户可将远程桌面窗口（`<设备ID>@<主机名> - Remote Desktop - RustDeskMCP`）置于屏幕一侧实时查看画面，但任务执行期间不要点击窗口内部、抢占焦点或手动关闭该远程子窗口，并暂停同设备的其他输入任务。
2. 在项目根目录配置本机运行时路径。将变量替换为当前设备、进程、窗口标题和 beta.127 的实际安装目录。先用 `--daily`、周常乐园 `--garden` 或内置活动 `--event {rahai-blocks,galgame,cultivation}` 只读核对返回的状态字段和 `before.png`。

   ```powershell
   $engine = (Resolve-Path 'third_party/OKWW-DualPC-beta127/workshop-engine').Path
   $mcpProcessId = 12345
   $peer = '123456789'
   $title = '123456789@HOST - Remote Desktop - RustDeskMCP'
   $env:PYTHONPATH = "$PWD\src;$PWD\tools"
   $env:PYTHONUTF8 = '1'
   $target = @('--engine-dir', $engine, '--mcp-pid', $mcpProcessId, '--peer-id', $peer, '--window-title', $title)
   & "$engine\runtime\python.exe" tools/okww_rustdesk_combat.py @target --daily
   ```

3. 在场监督期间，将末尾的 `--daily` 换成 `--execute-daily` 执行一次每日，或用 `--execute-garden` 独立执行一次每周乐园（支持从开放世界、索拉指南或进行中的乐园关卡续跑）。原生默认每日会消耗结晶波片，并领取活跃、邮件和战令奖励。可按需追加仅对当次运行生效的内存覆盖参数（不改写原配置文件）：
   - `--daily-farm {tacet,forgery,simulation}`：指定本次清体副本类型（如 `simulation` 模拟领域），可配合 `--tacet-index <序号>` 或 `--forgery-index <序号>` 指定 1 起始列表序号；
   - `--no-daily-nightmare`：已有任务加清体即可满 100 分时，跳过梦魇聚落声骸补分；
   - `--skip-additional-tasks`：跳过每日完成后的周常肉鸽等附加任务。
   若需单独执行 beta.127 内置活动或培养刷取任务，先将远端游戏切到对应活动起始页并完成 `--event <名称>` 只读核验，再使用 `--execute-event <名称>`（支持 `rahai-blocks`「3.8 拉海洛方块·逆转」、`galgame`「第二索拉：未名之梦」、`cultivation`「养成目标刷取」）。2026-12-05 已在设备 `<设备ID>` 完成 `galgame`「第二索拉：未名之梦」受监督实机执行与收尾核验：从 `0/14` 限时奖励、`0/15` 常驻奖励起步（`runs/services/rustdesk/dualpc/event-galgame-86587b42e00e452ca12afb83e94e2815/`），经 `install_galgame_hooks()` 适配校园地图遮挡平移、新手聚光框引导、百年校庆礼堂检索、日间/傍晚排课时段重选、3 个特别委托上限取消、庆典地点坐标去重及 `-6` 格滚轮全表扫描后，跑完两周目毕业并达成 `限时奖励 14/14`（含里程碑名片「第二索拉毕业季」）、`常驻奖励 12/15`；由 `runs/services/rustdesk/dualpc/event-galgame-cd8c415ba0ec466fbf803ce38fe38e98/` 的 `event-verification.png` 及常驻奖励首尾截图目视确认剩余 3 条「进行中」成就均不含星声，全部星声奖励已领完。活动结束返回大厅后，开放世界纪闻后续（前往黑海岸与守岸人交谈）及无星声相伴结局仍由玩家按需手动体验；`rahai-blocks` 与 `cultivation` 目前仅完成只读预检与离线测试，尚未做实机通关验收。需要中止时，可在输出的证据目录创建 `STOP`。
4. 在证据目录检查 `result.json` 和对应的 `daily-verification.png`、`garden-verification.png` 或 `event-verification.png`。确认「活跃行迹」达到 100 分（或「周度游历」达到 6000 分、活动页面奖励状态更新），并从画面核对奖励已领取。`reward_ready` 与 `garden_completed` 只表示原生识别达到了积分阈值。运行中断时，根据 `phase`、`input_attempts` 和可用的 `last-observed.png` 核对最后状态。

默认要求在交互式 `Default` 桌面运行，并持续核对本机前台窗口与后台 RustDeskMCP 窗口归属。若从隔离的自动化桌面运行，须显式传入 `--allow-isolated-desktop`；此时工具仍校验指定端口（默认 `127.0.0.1:59940`，可用 `--url` 覆盖）的监听进程号，并在 `result.json` 中记录 `foreground_monitored: false` 与 `foreground_unchanged: null`，不代表已完成本机前台不抢焦验收。默认把证据和运行配置写入 `runs/services/rustdesk/dualpc/`；可用 `--evidence-dir` 选择其他证据位置，默认 `--engine-dir` 指向 `third_party/OKWW-DualPC-beta127/workshop-engine`（可指定其他 beta.127 安装目录）。

## 本机长按诊断候选

旧发布版 `v1.4.6-mcp.1` 不提供长按接口。候选改动基于同一发布源码提交 `abbd7d1a287980c91f979b5239c05ae0e08059e2`，只改本机 MCP 服务，复用现有 RustDesk 鼠标协议。

候选曾以 `RustDeskMCPHold` 应用名监听 `127.0.0.1:59941`，使用独立配置和 IPC。当时可与监听 `59940` 的客户端并行运行。

- `mouse_hold` 在一个请求内提交鼠标按下、保持 1–1500 毫秒和松开，默认使用左键。不要将其他设备或游戏的按压时长当成当前窗口的默认值。
- `mouse_down` 和 `mouse_up` 用于在按下期间观察画面。SaveMyLiver 默认关闭此能力。显式启用时检查两项工具，按下前校验设备、会话、分辨率和最近接收的帧，松开时核对该次按下的 ID。服务端在 6 秒后尝试自动松开。输入回执异常时，停止后续输入并清理输入锁。

该候选已退役。候选源码差异位于 `runs/services/rustdesk-mcp/diagnostics/mouse-hold-candidate/abbd7d1-timed-middle.diff`。
