# 护肝酱透明 HUD 与托盘伴侣（`savemyliver-hud`）

`savemyliver-hud` 是一个独立的轻量级 Rust Windows 托盘与透明浮窗伴侣，内置本地回环 Streamable HTTP MCP 服务。它面向任意支持 HTTP MCP 的 AI 宿主（如 Antigravity、Codex、Claude Code、Pi），可在不占用 Python 主环境依赖、不干扰鼠标操作、不污染游戏截图的前提下，实时展示多 Agent 的思考摘要与下一步动作，并支持通过本地白名单从桌面会话（Session 1）安全拉起 Yomori、RustDeskMCP 等桌面程序。

## 核心能力

- **现代毛玻璃悬浮视觉**：纯 Rust 抗锯齿圆角、极光渐变深色半透玻璃、柔和悬浮阴影、发光状态圆点与状态胶囊、渐变进度条，以及基于 GDI+ 逐像素 Alpha 合成的高对比抗锯齿中文排版（玻璃背景透明但文字始终清晰锐利）。
- **默认无焦点直接拖动与快捷交互**：
  - 默认以**无焦点可拖动模式**启动（`WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_NOACTIVATE`），直接左键拖住浮窗即可跨屏自由移动，**不会抢占游戏或编辑器键盘焦点**。
  - **顶栏 3 个快捷按钮**（带悬停高亮）：一键切换**鼠标穿透**（开启 `WS_EX_TRANSPARENT` 后点击直穿底层游戏）、**折叠/展开精简状态胶囊**（也可双击顶栏切换）、**隐藏到托盘**。
  - **滚轮调透明度 & 浮窗右键菜单**：鼠标悬停在 HUD 上滚动滚轮可实时调节玻璃透明度；右键点击浮窗任意位置即可直接呼出菜单（显隐、穿透、折叠、重置角落、清卡、启动预设、退出）。
- **防截屏保护（尽力）**：创建浮窗时尝试启用 `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` 将浮窗从常见屏幕捕获中排除（实际生效情况取决于 Windows 版本与截屏方式，可通过 `hud_status` 的 `capture_excluded` 字段核对）。
- **系统托盘常驻与原生图标**：通过 `build.rs` 在 MSVC 构建时将多尺寸官方图标 `assets/savemyliver.ico` 嵌入可执行文件资源并作为原生 Win32 托盘与窗口图标；左键点击托盘可一键显示、**解锁鼠标穿透**或隐藏，右键菜单与浮窗右键菜单一致。
- **事件驱动低开销**：仅在收到 MCP 更新、按钮悬停切换或手动操作时重绘，拖动期间直接移动分层窗口，静态待机零轮询。
- **通用独立 MCP 服务**：默认监听 `http://127.0.0.1:23150/mcp/`，任何 AI 工具或任务（不限于 SaveMyLiver 游戏脚本）都可直接接入。
- **本地白名单启动器**：`companion_launch` 只允许启动用户在本机 `companion.json` 中显式登记的预设程序，用于解决沙盒化 Agent 无法直接在桌面会话拉起可见窗口的问题。

## 构建与运行

需要已安装 Rust 工具链（`cargo` / MSVC）。

```powershell
# 运行单元测试与本地回环 MCP 协议测试
cargo test --manifest-path adapters/hud-companion/Cargo.toml

# 构建单文件 Release 可执行程序（Windows GUI 子系统，无黑框）
cargo build --release --manifest-path adapters/hud-companion/Cargo.toml
```

构建产物位于 `adapters/hud-companion/target/release/savemyliver-hud.exe`（该构建目录已加入 `.gitignore`）。

启动方式：

```powershell
# 默认启动托盘与毛玻璃 HUD（监听 http://127.0.0.1:23150/mcp/，默认无焦点可直接拖动）
.\adapters\hud-companion\target\release\savemyliver-hud.exe

# 自定义端口、预设配置、启动时隐藏或默认开启鼠标穿透
.\adapters\hud-companion\target\release\savemyliver-hud.exe --port 23150 --config local\companion.json --hidden --click-through

# 仅运行无界面 MCP 服务（适合脚本化冒烟测试）
.\adapters\hud-companion\target\release\savemyliver-hud.exe --headless --port 23150
```

也可通过环境变量设置默认值：

- `SAVEMYLIVER_HUD_PORT`：覆盖默认端口 `23150`。
- `SAVEMYLIVER_COMPANION_CONFIG`：指定本地 `companion.json` 路径。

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
| `hud_update` | 新增或更新某个 Agent 槽位的状态卡片（省略字段保留原值，最多同时保留 16 个槽位） | `agent`、`title`、`thought`、`next_action`、`status`（`idle`/`thinking`/`running`/`waiting`/`done`/`error`）、`progress`（`0..100`） |
| `hud_clear` | 清除单个 Agent 卡片或全部卡片 | `agent`（省略或留空时清空全部） |
| `hud_visibility` | 调整浮窗可见性、鼠标穿透、折叠胶囊模式、停靠角落或玻璃透明度 | `visible`、`click_through`、`collapsed`、`corner`（`top_right`/`bottom_right`/`top_left`/`bottom_left`）、`opacity`（`80..255`） |
| `hud_status` | 查看当前 HUD 状态、窗口亲和性结果（`capture_excluded` 表示 Windows 是否接受 `WDA_EXCLUDEFROMCAPTURE`）、活跃卡片与本地已加载的启动预设摘要 | 无 |
| `companion_launch` | 按本地白名单预设名在当前桌面会话拉起程序；若配置了回环 `tcp_probe` 且端口已就绪则跳过重复拉起 | `name`（必填）、`force`（可选，默认 `false`） |

## 配置本地启动预设（`companion.json`）

复制模板 [`companion.example.json`](companion.example.json) 到以下任一位置并修改为你本机的实际路径（`local/` 已加入 `.gitignore`，不会提交到仓库）：

1. `--config` 参数或 `SAVEMYLIVER_COMPANION_CONFIG` 指定路径
2. 与 `savemyliver-hud.exe` 同目录的 `companion.json`
3. 当前工作目录下的 `local/companion.json`
4. 当前工作目录下的 `companion.json`

配置示例：

```json
{
  "presets": {
    "yomori": {
      "description": "启动本机 Yomori 主控",
      "exe": "C:\\path\\to\\Yomori\\Yomori.exe",
      "args": [],
      "cwd": "C:\\path\\to\\Yomori",
      "tcp_probe": "127.0.0.1:23100",
      "hide_console": false
    }
  }
}
```

- `tcp_probe` 为可选项，且仅允许回环地址（`127.0.0.1` / `localhost` / `[::1]`），用于在拉起前检测服务是否已就绪。
- `hide_console` 为可选项（默认 `false`），启动纯命令行后台服务时可设为 `true`。

## 安全边界

- **仅限本地回环**：固定绑定 `127.0.0.1:<port>`；拒绝携带非空 `Origin` 头（防网页 CSRF）或非回环 `Host` 头（防 DNS Rebinding）的请求，请求头/行、请求体（256 KiB）、JSON-RPC 批处理条数（最多 32 条）、单次响应体积（512 KiB）与并发连接数（32）均设上限。
- **本机调用方边界**：回环绑定与 `Origin`/`Host` 校验用于阻断远程与浏览器调用，**不会区分同一台电脑上的不同本地进程**。若你不希望本机其他 Agent 触发桌面程序拉起，请保持 `companion.json` 为空，或仅登记可信且幂等的桌面启动器。
- **不接受远程任意命令**：`companion_launch` 仅接受本地 `companion.json` 中已登记的预设名，在 Windows 上仅允许规范化后的 `.exe` 原生可执行文件（拒绝 `.bat`/`.cmd` 等脚本），直接以 `Command::new(exe).args(args)` 拉起，不经过 `cmd` / PowerShell 壳解释。
- **不修改游戏或绕过反作弊**：仅提供桌面只读浮窗展示和用户授权的本地程序启动。

## 当前验证状态与限制

- **已验证**：`cargo test --locked --offline` 单元与本地回环 MCP 集成测试（5 项测试，覆盖嵌入 `assets/savemyliver.ico` 多尺寸帧解析与 Win32 `HICON` 创建、状态管理、毛玻璃画布渲染、JSON-RPC 2.0 校验、`MCP-Protocol-Version: 2025-11-25` 协商、批处理/响应体积上限、`chunked` 传输、`Origin`/`Host` 403 拦截与 16 KiB/100 ms 限额内优雅半关闭排空防 Windows TCP RST、未知预设与 `.bat` 拦截、回环 `tcp_probe` 幂等跳过）；MSVC 构建产物已通过 `ExtractIconExW` 验证 `.exe` 内嵌大小图标资源。历史 Windows 实机验证（引入图标资源前）：官方 Python `mcp` SDK（`streamable_http_client` + `ClientSession`）握手与工具调用通过，单实例互斥、`capture_excluded=true`、`hud_update`/`hud_visibility`/`hud_status`/`hud_clear`、未知预设拦截、已测请求体大小（≤16 KiB 排空上限内）下的 `Origin` 403 完整 JSON 错误响应（未读请求体超过 16 KiB 时关闭仍可能触发 TCP RST）、多卡片与折叠胶囊模式正常响应及约 2.52 MiB 私有内存占用（Release 419.5 KiB）。
- **尚未验证**：多显示器热插拔 DPI 切换、长时挂机稳定性、跨不同第三方 MCP 宿主的实机接入差异，以及通过托盘/浮窗右键菜单实际触发多款外部程序启动。
