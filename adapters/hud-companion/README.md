# 护肝酱透明 HUD 与托盘伴侣（`savemyliver-hud`）

`savemyliver-hud` 是一个独立的轻量级 Rust Windows 托盘与透明浮窗伴侣，内置本地回环 Streamable HTTP MCP 服务。它面向任意支持 HTTP MCP 的 AI 宿主（如 Antigravity、Codex、Claude Code、Pi），可在不占用 Python 主环境依赖、不干扰鼠标操作、不污染游戏截图的前提下，实时展示多 Agent 的思考摘要与下一步动作，并支持通过本地白名单从桌面会话（Session 1）安全拉起 Yomori、RustDeskMCP 等桌面程序。

## 核心能力

- **系统托盘常驻**：原生 Win32 托盘图标，左键快速显隐 HUD，右键可切换鼠标穿透、停靠角落、清空卡片、重载本地启动预设或退出。
- **透明防截屏 HUD**：顶置无焦点透明浮窗（`WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE`），默认启用鼠标穿透且不抢占焦点，并在创建窗口时尝试启用 `SetWindowDisplayAffinity(WDA_EXCLUDEFROMCAPTURE)` 尽力将浮窗从常见屏幕捕获中排除（实际生效情况取决于 Windows 版本与具体截屏方式，可通过 `hud_status` 的 `capture_excluded` 字段核对）。取消勾选「鼠标穿透」后会临时切入交互拖动模式（拖动期间窗口可能获得焦点），调好位置后重新勾选即可恢复穿透与无焦点状态。
- **事件驱动低开销**：仅在收到 MCP 更新或托盘操作时重绘，静态待机零轮询。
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
# 默认启动托盘与透明 HUD（监听 http://127.0.0.1:23150/mcp/）
.\adapters\hud-companion\target\release\savemyliver-hud.exe

# 自定义端口、预设配置或启动时先隐藏 HUD
.\adapters\hud-companion\target\release\savemyliver-hud.exe --port 23150 --config local\companion.json --hidden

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
| `hud_visibility` | 调整浮窗可见性、鼠标穿透、停靠角落或透明度 | `visible`、`click_through`、`corner`（`top_right`/`bottom_right`/`top_left`/`bottom_left`）、`opacity`（`80..255`） |
| `hud_status` | 查看当前 HUD 状态、窗口亲和性结果（`capture_excluded` 表示 Windows 是否接受 `WDA_EXCLUDEFROMCAPTURE`）、活跃卡片与本地已加载的启动预设摘要 | 无 |
| `companion_launch` | 按本地白名单预设名在当前桌面会话拉起程序；若配置了回环 `tcp_probe` 且端口已就绪则跳过重复拉起 | `name`（必填）、`force`（可选，默认 `false`） |

## 配置本地启动预设（`companion.json`）

复制模板 [`companion.example.json`](companion.example.json) 到以下任一位置并修改为你本机的实际路径（`local/` 已加入 `.gitignore`，不会提交到仓库）：

1. `--config` 参数或 `SAVEMYLIVER_COMPANION_CONFIG` 指定路径
2. 与 `savemyliver-hud.exe` 同目录的 `companion.json`
3. 仓库根目录下的 `local/companion.json`

配置示例：

```json
{
  "presets": {
    "yomori": {
      "description": "启动本机 Yomori 主控",
      "exe": "C:\\path\\to\\Yomori\\Yomori.App.exe",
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

- **已验证**：`cargo test --locked` 单元与本地回环 MCP 集成测试（`initialize`、`tools/list`、全部 5 个工具、JSON-RPC 2.0 校验、`chunked` 传输、`Origin`/`Host` 403 拦截、未知预设拦截与回环 `tcp_probe` 幂等跳过）；官方 Python `mcp` SDK（`streamable_http_client` + `ClientSession`）实测握手与工具调用通过；本机 Windows 实机启动 Release 二进制验证 `capture_excluded=true`、`hud_update`/`hud_status` 正常响应与低内存占用。
- **尚未验证**：多显示器热插拔 DPI 切换、长时挂机稳定性、跨不同第三方 MCP 宿主的实机接入差异，以及通过托盘右键菜单实际触发多款外部程序启动。
