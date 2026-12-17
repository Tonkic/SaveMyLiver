# 护肝酱桌面小人与透明 HUD 伴侣（`savemyliver-hud`）

`savemyliver-hud` 是一个独立的轻量级 Rust Windows 桌面宠物 + 透明控制面板 + 托盘伴侣，内置本地回环 Streamable HTTP MCP 服务。它面向任意支持 HTTP MCP 的 AI 宿主（如 Antigravity、Codex、Claude Code、Pi），在不污染 Python 主环境依赖、不抢占游戏焦点、尽力防截屏的前提下，默认以**屏幕左下角独立透明动画小人 + 冒泡对话框**形态常驻桌面，点击小人即可弹出暖炭黑 / 琥珀金质感的 AegisHUD 控制与设置面板。

## 核心交互与能力

- **独立透明二游桌面小人（支持 Coopanion 分层 2D 纸娃娃 / WindowPet / GIF，默认左下角）**：
  - 启动后自动发现 `local/pets/`（即使直接双击 `target/release/savemyliver-hud.exe` 也会自动向上查找仓库根目录的 `local/pets/`）并加载真实二次元角色模型，周围背景 100% 透明（透明像素自动穿透点击，默认**不**弹出面板）；若 `local/pets/` 为空，则自动进入「仅浮窗」模式。
  - **原生 Rust 分层 2D 纸娃娃渲染器**（洁净室实现，零新增依赖、不引入 Electron，不复制 Coopanion 的 AGPL 代码与记忆/语音/接管功能）：直接解析 `model.json` + `tex/` + `feat/`，支持自制 **护肝酱**（含独立双马尾骨骼 `twintailL`/`twintailR`、可下拉眼罩 `mask_slide_max` 与抬手推拉袖臂 `armMaskUp`/`armMaskDown`、按任务/情绪实时切换的 7 种眼罩点阵表情 `^ω^`/`AUTO`/`︶ ︶`/`Zzz`/`>ω<`/`O O`/`✦ ✦` 并自动防文字镜像反转，以及 3/4 侧面自然散步帧 `walk_frames`）与大肥鱼（`whale`）、Claude 娘等社区二次元模型，具备约 16 FPS 平滑呼吸、自然眨眼、**实时鼠标跟随平滑转身（鼠标停留在身后约 0.3 秒防抖后沿身体中轴连续水平翻转朝向鼠标，切角落时自动朝向屏幕内侧）与 2.5D 分层头部视差（后发反向微移、脸颊/五官/刘海按景深分层偏移，叠加眼神与歪头微倾）**、**阻尼骨骼插值平滑衔接**、头发/双马尾/呆毛/猫耳/鱼鳍/尾巴次级摆动、坐姿裙摆切换（坐下/打盹时自动隐藏站立双腿并按 `skirt_sit` 落底对齐），以及**动静结合的舒缓动作编排**（每次动作结束后回到 6–11 秒安静待机，涵盖踩节拍跳舞飘音符 `♪`、兴奋扑腾、礼貌鞠躬、招手、打冷颤、歪头思考、屏幕底边自主散步与悬停摸头飘爱心 `♥`）。
  - 同时兼容高分辨率多行精灵图表（支持 `frameWidth`/`frameHeight` 非正方形高清单帧，如 `mihoyoCodexPets` 的 `192×208` 11 行流萤/三月七/芙宁娜、`DyberPet` 的 `239×268` 原画纳西妲）、`SeakMengs/WindowPet` 精灵图与多帧 GIF / 编号 PNG 序列：每个动作均从第 `0` 帧起播，按实际帧数精确单次播放完结并辅以 ~240ms 平滑淡入淡出过渡，避免重复鬼畜循环与硬切跳帧；对 `<= 160×160` 低分辨率精灵帧限制最大缩放为 `1:1` 像素对齐渲染。
  - **左键单击小人**：在小人身旁展开 / 收起 AegisHUD 对话与监控面板（面板顶部 `×` 仅收起面板，保留小人）。
  - **左键拖住小人**：不抢焦点跨屏移动小人，拖动时切为拎起动作，带动气泡或已展开面板跟随移动。
  - **左键双击小人**：戳一下互动，触发挥手/开心动作并弹出俏皮台词。
  - **右键点击小人**：打开设置、展开面板或退出。安装版在“设置 → 游戏通道”中绑定游戏，在“更多 → 预检并确认每日队列”中审阅本次范围。首次可复制 AI 配置提示词；[桌面指南](../../docs/windows-desktop.md)说明了通道、确认和回执的区别。
- **自主 + AI 实时驱动的冒泡对话框**：
  - 浮在小人头顶（贴近屏幕顶部时自动翻到脚下），始终 `WS_EX_TRANSPARENT` 鼠标穿透，绝不挡点击。
  - 待机时定时自言自语（可在设置或右键关闭）；当外部 AI Agent 通过 MCP 调用 `hud_update` 推送思考或下一步动作时，小人立即切换对应动作并在头顶实时播报。
  - 展开完整对话面板时气泡自动退让隐藏，避免双重重叠。
- **点击弹出的原生 Windows 11 亚克力真毛玻璃监控面板（只展示实时变化、人看得懂的信息）**：
  - **真毛玻璃与流畅拖动（参考 DeskBox 原生 DWM 合成方案）**：主面板与设置页不再用平面暗色块冒充透明，而是直接启用 Windows DWM 玻璃帧（`DwmExtendFrameIntoClientArea`）+ 失焦常驻亚克力模糊（`SetWindowCompositionAttribute` `ACCENT_ENABLE_ACRYLICBLURBEHIND`）+ Windows 11 原生硬件圆角阴影（`DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`）与细玻璃边（`DWMWA_BORDER_COLOR`）；内层卡片采用浅霜白透光玻璃 + 细白描边，拖动窗口采用 `SWP_NOREDRAW` 零重绘平移，保持磨砂背景流畅跟随不闪烁，且缓存毛玻璃签名避免重复刷新 DWM。
  - **主监控视图（去噪三区布局）**：
    - 极简单行顶栏：左上角展示**当前角色实时圆形小头像**（右下角叠实时状态点）、经 GDI+ 实测宽度的完整角色名（不截断）、动态状态胶囊（`空闲`/`运行中`/`思考中`/`已完成`/`有失败`/`穿透中`；任一任务失败立即红标提醒），以及右侧 3 枚无边框悬停高亮图标按钮（`⚙` 设置、`📌` 鼠标穿透、`×` 收起面板）。
    - **首屏操作区**：顶置渐变玻璃主按钮 **「▶ 一键启动」**（根据主色亮度自动匹配纯白/深墨高对比字色；有活跃或已结束任务卡时右侧配 **「■ 清空」**）。
    - **实时硬件三联卡（`CPU` / `内存` / `显存`）**：原生 Win32 采样系统总 CPU%（含本次峰值）、物理内存占用（`已用/总计 G` + `%`）与主显卡独显显存（DXGI 64 位显存总量 + PDH `\GPU Adapter Memory(*)\Dedicated Usage`，兼容 AMD / NVIDIA / Intel，零外部工具开销）；仅在面板展开时每 ~1.4 秒刷新，收起或隐藏到托盘后完全停止采样（高负载自动琥珀/红色高亮）。
    - **实时任务与失败状态区**：不展示静态口号或底层载体技术名；无任务时收拢为单行实时状态条（`无运行任务` + `无失败` / `已完成 M · 失败 N`）；有任务接入时自动展开任务名称、多任务切换标签（带红/绿状态点）、进度条与耗时、当前步骤或红色高亮失败原因、下一步动作，以及后台其他任务的 `另有 N 项失败` 警报。
  - **个性化与透明度设置页**（顶栏 `⚙` 或右键菜单进入）：
    - **随角色自动换色（默认开启）+ 4 套手动预设**：自动读取当前角色 `figure.json` 或 `pet.json` 中的专属主色 `accent`（如大肥鱼 `#4D6BFE`），实时合成对应的半透明深色玻璃配色、按钮渐变与气泡边框；也可随时手动切换 4 套预设（琥珀炭黑、翡翠幽林、极光冰蓝、绯樱暮影）或点击「随角色自动换色」胶囊恢复联动。
    - **窗口不透明度滑块**（`30%`–`100%`，默认 `72%` 半透明玻璃）：内层卡片采用低叠层透光配色，文字保持高对比不发虚，拖动或滚轮即可实时透视底层游戏。
    - **桌宠角色切换（宽松两列 + 角色主题色圆点）**：自动扫描本地 `local/pets/<角色名>/` 下的全部二次元模型，点击即时热切换角色与对应主题色，并保留「仅浮窗（无小人）」。
    - **自动冒泡说话**与**面板鼠标穿透**开关，点击「保存并应用」自动持久化到 `hud_prefs.json`。
- **防卡死鼠标穿透 + 防截屏保护（尽力）**：
  - 开启对话框鼠标穿透后，面板主体启用 `WS_EX_TRANSPARENT` 直穿底层游戏，同时桌面小人与面板右上独立控制胶囊均保持可点击，随时可解锁穿透、收起或退出。
  - 桌宠、气泡、对话面板与控制胶囊四个窗口均调用 `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)`（实际结果取决于 Windows 版本与截屏方式，可在 `hud_status` 的 `capture_excluded` 查看）。
- **系统托盘常驻、原生图标与隐藏 0% CPU**：通过 `build.rs` 在 MSVC 构建时将多尺寸官方图标 `assets/savemyliver.ico` 嵌入可执行文件资源并作为原生 Win32 托盘与窗口图标；托盘隐藏时停止全部动画与遥测定时器，仅保留后台本地回环 MCP 监听。构建产物（MSVC）自动通过 `build.rs` 嵌入 `assets/savemyliver.ico` 作为可执行文件与系统托盘图标。

## 构建与运行

需要已安装 Rust 工具链（`cargo` / MSVC）。

```powershell
# 运行单元测试与本地回环 MCP 协议测试
cargo test --manifest-path adapters/hud-companion/Cargo.toml --locked

# 构建单文件 Release 可执行程序（Windows GUI 子系统，无黑框）
cargo build --release --manifest-path adapters/hud-companion/Cargo.toml --locked
```

构建产物位于 `adapters/hud-companion/target/release/savemyliver-hud.exe`（构建目录已加入 `.gitignore`）。

启动方式：

```powershell
# 默认启动：左下角独立动画小人 + 欢迎气泡 + 本地回环 MCP（http://127.0.0.1:23150/mcp/）
.\adapters\hud-companion\target\release\savemyliver-hud.exe

# 启动时直接展开对话面板，或指定端口 / 预设配置 / 托盘隐藏 / 面板穿透
.\adapters\hud-companion\target\release\savemyliver-hud.exe --port 23150 --config local\companion.json --open-dialog

# 仅运行无界面 MCP 服务（适合脚本化冒烟测试）
.\adapters\hud-companion\target\release\savemyliver-hud.exe --headless --port 23150
```

也可通过环境变量设置默认值：

- `SAVEMYLIVER_HUD_PORT`：覆盖默认端口 `23150`。
- `SAVEMYLIVER_COMPANION_CONFIG`：指定本地 `companion.json` 路径。
- `SAVEMYLIVER_HOME`：SaveMyLiver 数据根目录。HUD 从其 `local/pets/` 加载角色，默认使用 `local/companion.json` 和 `local/hud_prefs.json`。`--config` 和 `SAVEMYLIVER_COMPANION_CONFIG` 指定的预设优先。若明确设置数据根目录，不再从当前工作目录自动继承其他启动白名单。

## 查看和停止本机活动

启动 HUD 后，用同一数据目录运行 SaveMyLiver 活动。执行器写入状态快照时，HUD 自动打开现有小面板。无需 AI 逐秒调用工具，不抓取游戏画面，也不额外启动 Python 服务。此卡片只跟踪 SaveMyLiver 执行器，不代表 Yomori 的全部日常队列。

Windows 默认读取 `%LOCALAPPDATA%\SaveMyLiver\runs\status`。如果执行器使用源码工作区或指定了数据根目录，请在启动 HUD 前把 `SAVEMYLIVER_HOME` 设置为**同一个本地绝对路径**。例如在仓库根目录运行：

```powershell
$env:SAVEMYLIVER_HOME = (Get-Location).Path
.\adapters\hud-companion\target\release\savemyliver-hud.exe --open-dialog
```

- **本机活动**卡置于首位。优先显示正在停止的活动，其次是最近启动的活跃活动。只展示一条执行器快照，保留其他 Agent 标签。卡片显示游戏、活动、当前步骤、耗时和本轮编号前 8 位。没有可信百分比时不画进度条。执行器超过 15 秒未更新则显示「已失联」，不推断成功。「待接管」表示自动执行已结束，需要人工检查。
- **停止**仅针对点击时显示的那一轮。HUD 重新核验快照后独占创建对应的空 `<run_id>.stop`，等待执行器回报；「停止中」不等于「已停止」。不会结束进程、停止其他队列或注销副会话。关闭、折叠或隐藏面板不停止任务。
- 数据来自 `runs/status/<run_id>.json`（版本 1，文件名为 32 位小写十六进制运行 ID）。后台读取间隔在活动时约 1 秒、空闲时约 2 秒；每次最多解析 32 个近期候选，每份不超过 4 KiB。超过 5 分钟未更新的记录不再显示。隐藏 HUD 时暂停读取；启动参数 `--no-run-feed` 可完全关闭。
- `hud_status` 中的 `cards` 会包含此摘要。请勿在步骤和原因中填写凭据等敏感数据。保留名称「本机活动」不可用 `hud_update` 写入；`hud_clear` 只清除 Agent 卡片。未新增停止类 MCP 工具。

## 接入任意 AI Agent（MCP 配置）

服务采用无状态 Streamable HTTP JSON-RPC 2.0 协议，直接将以下配置加入任意支持 HTTP MCP 的客户端即可：

```json
{
  "mcpServers": {
    "savemyliver-hud": {
      "url": "http://127.0.0.1:23150/mcp/"
    }
  }
}
```

健康检查端点：`GET http://127.0.0.1:23150/health`。

## MCP 工具列表

| 工具名 | 用途 | 关键参数 |
| --- | --- | --- |
| `hud_update` | 新增或更新某个 Agent 槽位的状态卡片（省略字段保留原值，最多 16 个槽位），同步记入实时动作流并触发小人动作与头顶气泡播报 | `agent`、`title`、`thought`、`next_action`、`status`（`idle`/`thinking`/`running`/`waiting`/`done`/`error`）、`progress`（`0..100` 或 `null` 清空） |
| `hud_clear` | 清除单个 Agent 卡片或全部卡片 | `agent`（省略或传 `""` 清空全部；拒绝非字符串或仅含控制字符/空白的值） |
| `hud_visibility` | 调整桌宠与面板可见性、对话面板展开、自动冒泡开关、鼠标穿透、折叠、角落、透明度、主题或桌宠角色 | `visible`、`dialog_open`、`speech_enabled`、`click_through`、`collapsed`、`corner`（`bottom_left`/`bottom_right`/`top_left`/`top_right`）、`opacity`（`76..255`，对应 `30%..100%`，默认 `185`）、`theme`（`auto`/`amber`/`jade`/`frost`/`crimson`，`auto` 随当前角色专属主色动态配色）、`pet`（`custom:<目录>` 或 `none`） |
| `hud_status` | 查看当前可见性、对话面板状态、防截屏结果（`capture_excluded`）、活跃卡片、任务累计完成/失败计数（`session_done_count` / `session_failed_count`）、**系统硬件遥测（`system_metrics`：CPU/内存/显存）**、兼容载体指标（`service_metrics`）、可用桌宠列表与本地预设摘要 | 无 |
| `companion_launch` | 按本地白名单预设名在当前桌面会话拉起程序；若配置了回环 `tcp_probe` 且端口已就绪则跳过重复拉起 | `name`（必填）、`force`（可选，默认 `false`） |

## 配置一键启动预设（`companion.json`）

复制模板 [`companion.example.json`](companion.example.json) 到以下任一位置并填入你本机的 `.exe` 路径（`local/` 已加入 `.gitignore`，不会提交到仓库）：

1. `--config` 参数或 `SAVEMYLIVER_COMPANION_CONFIG` 指定路径
2. 数据根目录的 `local/companion.json`（显式设置 `SAVEMYLIVER_HOME` 时到此为止）
3. 与 `savemyliver-hud.exe` 同目录的 `companion.json`，或上级目录的 `local/companion.json`
4. 当前工作目录下的 `local/companion.json`、`companion.json`（兼容旧版）

配置示例：

```json
{
  "daily_launch": ["yomori"],
  "presets": {
    "yomori": {
      "description": "启动本机 Yomori 主控（桌面会话）",
      "exe": "C:\\path\\to\\Yomori\\Yomori.App.exe",
      "args": [],
      "cwd": "C:\\path\\to\\Yomori",
      "tcp_probe": "127.0.0.1:23100",
      "hide_console": false
    }
  }
}
```

- `daily_launch` 为可选项：指定点击 **「▶ 一键启动」** 时按顺序拉起的预设列表；若留空则自动拉起 `presets` 中的全部预设，并自动跳过 `tcp_probe` 已在线的服务。若希望不开 AI 宿主也能 0 Token 一键跑多游戏日常，首次可让你的 AI Agent 按本机 `local/profile.yaml` 在 `local/scripts/` 下生成专属离线日常脚本，再登记到 `local/companion.json` 的 `daily_launch` 末尾即可。
- 当白名单 `.exe` 声明需要管理员权限（如 `Yomori.exe`，`CreateProcessW` 返回 Win32 `740`）时，启动器自动回退到标准 Windows `ShellExecuteW("runas")` 弹出系统 UAC 确认框，不绕过权限也不要求预先注册计划任务。
- `monitor_processes` 为可选项：用于 `hud_status` MCP 返回中的 `service_metrics` 进程采样（界面主面板仅展示直观的 `CPU / 内存 / 显存` 与任务状态，不堆砌底层技术进程名）。
- `tcp_probe` 为可选项，且仅允许回环地址（`127.0.0.1` / `localhost` / `[::1]`）。
- `hide_console` 为可选项（默认 `false`），启动纯命令行后台脚本（如 `local/scripts/` 下的自定义日常脚本）时可设为 `true`。

## 导入二次元桌宠角色包（兼容 Coopanion 分层模型 / WindowPet / GIF / PNG）

`savemyliver-hud` 不在代码仓库内打包第三方版权或 AGPL 角色素材，也不使用程序简笔画占位；你可以直接把社区开源的二次元角色模型放入以下任一目录（`local/` 已被 `.gitignore` 忽略，即使直接双击 `target/release/savemyliver-hud.exe` 也会自动向上找到 `local/pets/`）：

- Windows 安装版：`%LOCALAPPDATA%\SaveMyLiver\local\pets\<角色名>\`（自定义数据根时使用 `%SAVEMYLIVER_HOME%\local\pets\<角色名>\`）。原版目录名为 `HuGanJiang` 和 `DaFeiYu`。当前构建内置护肝酱，大肥鱼由用户本机导入。
- 源码运行：`local/pets/<角色名>/`
- `<savemyliver-hud.exe 同目录>/pets/<角色名>/`

**这不是 Live2D Cubism 运行时。** 当前不解析 `.model3.json` 或 `.moc3`，没有角色包时只显示面板。接入其他渲染器时，可从 `src/pet.rs` 的 `PetActivity::from_status` 读取动作语义，以 `src/win32_hud.rs` 的 `render_pet_window` 为绘制边界，保留现有状态与窗口生命周期。引入 Cubism 前须单独核对 SDK 和角色模型的使用、分发授权。

支持三种零门槛格式，放好后点击设置页或右键「重新加载 companion.json / 桌宠目录」即可热切换：

1. **Coopanion 分层 2D 动漫模型（推荐，如自制护肝酱、大肥鱼 `whale`、Claude 娘、社区二游皮肤）**：
   - 将模型目录（含 `model.json`、`tex/*.png`、`feat/*.png` 及可选 `figure.json`，`figure.json` 支持 `name`、`accent`、`theme` 与角色专属 `idle_lines`）放入 `local/pets/<角色名>/` 即可。
   - `model.json` 除标准 Coopanion 骨骼外，额外支持 `twintailL`/`twintailR` 独立双马尾、`eyemask` + `mask_slide_max` 下拉眼罩与 `feat/eyemask_*.png` 情绪点阵、`armMaskUp`/`armMaskDown` 推拉眼罩手臂，以及可选 `walk_frames` + `walk_rect` 3/4 侧面自然散步帧；全程由 Rust 原生 GDI+ 按 `z` 层级与骨骼枢轴渲染，无 Electron 内存开销。
2. **高清多行精灵图表包（兼容 `mihoyoCodexPets` / `DyberPet` 导出的多行图及 `SeakMengs/WindowPet` 的 JSON 格式）**：
   - 将精灵图保存为 `sheet.png`（或保持原文件名）并放入对应的 `pet.json`（支持 `frameWidth`/`frameHeight` 指定非正方形高清帧，支持 `accent` 十六进制主色与 `theme` 推荐主题）：
   ```json
   {
     "name": "示例角色",
     "imageSrc": "sheet.png",
     "frameWidth": 192,
     "frameHeight": 208,
     "pixel_art": false,
     "theme": "jade",
     "accent": "#34D399",
     "idle_lines": ["今天日常清完了吗？点我开工！"],
     "states": {
       "stand": { "spriteLine": 1, "frameMax": 7 },
       "walkRight": { "spriteLine": 2, "frameMax": 8 },
       "walkLeft": { "spriteLine": 3, "frameMax": 8 },
       "wave": { "spriteLine": 4, "frameMax": 4 },
       "flap": { "spriteLine": 5, "frameMax": 5 },
       "sleep": { "spriteLine": 6, "frameMax": 8 },
       "headpat": { "spriteLine": 7, "frameMax": 6 },
       "think": { "spriteLine": 8, "frameMax": 6 },
       "dance": { "spriteLine": 11, "frameMax": 8 }
     }
   }
   ```
   - `spriteLine` 为 1 起始行号，也支持 0 起始 `row` 或 `start`/`end` 帧范围；状态自动映射到待机、思考、运行、完成、异常与拖起悬空。
3. **多帧 GIF 动图**：在目录内放置 `idle.gif`、`running.gif`、`thinking.gif`、`done.gif`、`error.gif`、`drag.gif` 或任意 `.gif`，由 Windows 原生 GDI+ 自动逐帧播放。
4. **分状态 / 帧序列 PNG**：放置 `idle.png`、`running.png` 等单图，或 `idle_0.png`、`idle_1.png` 编号帧序列自动循环播放。

## 安全边界

- **仅限本地回环**：固定绑定 `127.0.0.1:<port>`；拒绝携带非空 `Origin` 头（防网页 CSRF）或非回环 `Host` 头（防 DNS Rebinding）的请求，拒绝重复关键头与冲突长度头；请求头/行、请求体（256 KiB）、JSON-RPC 批处理条数（最多 32 条）、统一响应体积（512 KiB）与并发连接数（32）均设上限。
- **本机调用方边界**：回环绑定与 `Origin`/`Host` 校验用于阻断远程与浏览器调用，**不会区分同一台电脑上的不同本地进程**。若你不希望本机其他 Agent 触发桌面程序拉起，请保持 `companion.json` 为空，或仅登记可信且幂等的桌面启动器。
- **不接受远程任意命令**：`companion_launch` 仅接受本地 `companion.json` 中已登记的预设名，在 Windows 上仅允许规范化后的 `.exe` 原生可执行文件（拒绝 `.bat`/`.cmd` 等脚本），直接以 `Command::new(exe).args(args)` 拉起，不经过 `cmd` / PowerShell 壳解释。
- **不修改游戏或绕过反作弊**：仅提供桌面只读展示和用户授权的本地程序启动。

## 当前验证状态与限制

- **本机活动卡**：Linux 运行 `cargo test --locked --offline` 及无界面 HUD 与本地执行器的快照联调；`cargo check --locked --target x86_64-pc-windows-msvc --all-targets` 检查 Windows 分支。尚未验证 Windows 实际绘制、鼠标停止点击或游戏实机执行。
- **既往 Windows 版本验证**：`cargo test --locked --offline` 共 17 项测试全部通过（0 警告，覆盖嵌入 `assets/savemyliver.ico` 多尺寸帧解析与 Win32 `HICON` 创建、系统 CPU%/GB 换算、多进程 CPU%/内存聚合、任务完成/失败状态转换去重计数与 `started_at_ms` 计时、毛玻璃画布渲染/`blend_from` 平滑淡入淡出/`blit_circle_avatar` 圆形头像裁切、角色专属 RGB 动态主题色合成与亮度自适应对比度字色、Coopanion `model.json` 分层模型解析与 `feat` 坐标投影、护肝酱眼罩/散步帧/`figure.json` 语料解析、多行高清精灵图帧数查询与单次末帧钳制切片、编号帧序列与 GIF 回退、气泡自主对话与超时清理、主题/桌宠发现、JSON-RPC 2.0 校验、批处理/响应体积上限、`chunked` 传输、`Origin`/`Host` 403 拦截、未知预设与 `.bat` 拦截、回环 `tcp_probe` 幂等跳过）；MSVC Debug 构建已验证 `.exe` 内嵌图标资源（`ExtractIconExW` 返回 `count=1`、大/小 `HICON` 均可提取）。历史 Windows 11（Build 26300）实测 Release 二进制：
  - 交互态下确认 `SaveMyLiver HUD` 启用原生 DWM 圆角（`DWMWA_WINDOW_CORNER_PREFERENCE = 2`）、无 `WS_EX_LAYERED` 阻断亚克力模糊（`ex=0x8000088`）、零外框阴影填充（`388×244`）；开启鼠标穿透后自动切换为 `WS_EX_LAYERED | WS_EX_TRANSPARENT`（`ex=0x80800A8`）并显示右上解锁胶囊，关闭穿透后无缝恢复原生亚克力毛玻璃窗口。
  - 从 `%TEMP%` 启动，自动发现本地分层角色包并抓取系统 CPU、内存及 DXGI+PDH 独显显存指标，并发推送运行中任务与失败任务后准确计入 `cards=2 / failed=1`，展开面板私有内存约 `12.86 MB`，退出后无残留进程。
  - 历史多角色包实测：曾于同机验证 6 套高清二次元角色热切换与主题色联动，私有内存区间 `7.6 MB–17.83 MB`（切回 `大肥鱼` 后回落至 `7.6 MB` 无泄漏）。
- **尚未验证**：Windows 10 / 远程桌面（软件渲染）环境下的亚克力模糊降级观感、纯核显机型与 NVIDIA/Intel 独显机型的 PDH 显存回退表现、Coopanion 皮肤配色切换（`schemes`）/ 换装（`outfits`）选择器、窗口边缘爬墙物理引擎、多显示器热插拔 DPI 切换、长时挂机稳定性，以及用真实本机多款外部 `.exe` 走完一键启动全流程。
