# 从截图保存活动模板，再用脚本定位

已知按钮或图标的模板名时，直接调用 `template_check`。服务在本地匹配当前区域，只返回结构化结果，不把模板、当前截图或历史图送给模型。首次采样或需要审阅未知画面时，再用 `game_observe` 查看整帧或 `xywh` 局部图。模板工具本身不发送任何输入。

[安装版](runtime-layout.md)不会改写包内模板。下文的共享模板写入路径适用于源码模式；安装模式下，`in_pack=true` 将脱敏候选保存在用户目录的 `local/drafts/<game>/<slug>/templates/` 中。

## 启用统一服务

在 MCP 客户端加载 [stdio 配置](../../.agents/servers/savemyliver.json)，重新连接并检查工具列表（`game_setup`、`daily_scope`、`daily_plan`、`daily_run`、`daily_report`、`event_journey`、`task_status`、`game_targets`、`game_launch`、`game_observe`、`game_act`、`game_stop`、`template_save`、`template_check`、`event_run`、`event_context`、`event_reflect`、`daily_tasks`、`script_mcp_tools`、`script_mcp_call`）。项目采用单一轻量 `uv sync` 环境，核心模板匹配内置纯 NumPy `TM_CCOEFF_NORMED` 回退（默认无需安装 `opencv-python-headless`）；若安装了可选 `--extra vision` 扩展，则自动优先走 `cv2.matchTemplate` 加速（可通过 `savemyliver doctor` 的 `vision_backend` 字段查看当前生效后端）。

归档帧不需要运行 Yomori。读取实时画面时，目标通道必须已连接。更新 SaveMyLiver 后重新连接 MCP 服务以加载新代码。

## 使用区域取帧

Yomori 的 `yomori_screenshot` 接受可选 `xywh`（全图原生像素），在会话代理端直接把这块区域编码成 PNG。响应的 `width`、`height` 是小图尺寸，`frameSize` 是原图尺寸，`xywh` 标记小图在原图中的位置。不传 `xywh` 则返回整帧。SaveMyLiver MCP 对 Yomori 自动走代理端裁剪。`max_side` 缩略图不签发 `frame_id`，不可用于取模板。通道、区域或尺寸不符时停止，不猜坐标。

Python 脚本也可从 `savemyliver.backends.yomori.region` 导入 `observe_pixels`，调用 `frame, _, meta = observe_pixels("<通道名>", search_xywh)`，再将 `frame` 和同一个 `search_xywh` 传给已加载的匹配器。命中坐标仍相对整帧。

## AI 采集一次，脚本重复定位

1. 调用 `game_observe`，传入 `target`（如 `"<通道名>"` 或 `"yomori:<channel>"`）或 `evidence_ref`（二选一），以及可选全图原生像素 `xywh=[x, y, 宽, 高]`。整帧发给模型的预览默认在原分辨率下编码为高质量 4:4:4 JPEG（`quality=88, subsampling=0`，若纯色/加载页原 PNG 更小则保留 PNG）以大幅缩减传输与模型处理开销，同时服务端内存仍保留 1:1 原始无损 RGB 帧供 `template_save` 与本地模板匹配使用；传入 `xywh` 局部预览或 `lossless=True` 时返回无损 PNG。例如要看一个按钮，可先预览 `[80, 50, 160, 100]`。
2. 调用 `template_save`，传入这个 `frame_id`、活动 ID、模板名和预览区内的 `xywh`，并可按需传入 `in_pack=True`（随包共享写入 `event_packs/<game>/<slug>/templates/<name>.png`，自动拦截 UID 区域并剥离私密设备/通道元数据）与 `verify_static_ms=350`（双帧差分拦截流光/倒计时噪点）。例如 `hsr.example-event`、`confirm`、`[100, 70, 32, 18]`。选有纹理、不会随数值或倒计时改变的小块。模板每边限 4–512 像素；低对比度、越界和同名保存都会报错。
3. 后续检查直接调用 `template_check`，传入 `event`、`name`、`search_xywh`，并从 `frame_id`、`target`、`evidence_ref` 中三选一，可选 `threshold`。使用 `target` 或 `evidence_ref` 时不需要先请求预览，结果只含 `status`、适用时的 `score` 以及唯一命中时的整帧 `xywh`，失败不自动回图，也不签发可执行输入的 `frame_id`。

显式 `xywh` 区域预览图片的 Base64 字段超过 256 KiB 时，只提示缩小区域，不附图。默认（`in_pack=False`）候选 PNG 保存在 `data/ui_templates/<game>/<slug>/<name>.png`，记录来源、裁剪位置、原分辨率和像素摘要，不覆盖同名文件也不修改活动包；传 `in_pack=True` 时写入 `event_packs/<game>/<slug>/templates/<name>.png`，模板查找顺序优先命中包内 `templates/`，再回退到 `data/ui_templates/`。

脚本拿到后端提供的当前完整 `PIL.Image.Image` 后，可直接调用同一匹配函数，无需启动 MCP 或再请 AI 看图：

```python
from savemyliver.knowledge.ui_templates import find_template


def locate_confirm(project, current_frame):
    hit = find_template(project, "hsr.example-event", "confirm", current_frame,
                        search_xywh=[80, 50, 160, 100], threshold=0.95)
    if hit["status"] != "unique":
        return None  # 停止这一步，不沿用上一次坐标
    return hit["xywh"]  # 相对于整张原图，不是相对于搜索区
```

匹配在原比例下运行，不自动缩放。`not_found`（未达阈值）、`ambiguous`（多个位置达标）和 `incompatible_resolution`（分辨率不符）均不返回坐标。唯一命中只表示定位成功；归档帧和相似度都不能授权输入。

## 让发给模型的历史截图逐步变小

在 PI Desktop 的插件页选择从目录加载，选择本仓库的 `adapters/pi-visual-memory`，确认 `agent.extension` 权限，只在受信任的 SaveMyLiver 工作区启用。先完成首页的 Quick Start，让项目 `.venv` 中有 Python 和 Pillow。默认按插件目录向上两级识别工作区；如果插件已被复制到其他位置，请在启动桌面端前设置 `SAVEMYLIVER_VISUAL_MEMORY_ROOT` 为项目绝对路径。插件不会修改桌面端程序、会话记录或证据文件。

插件在组装 Responses 请求后处理已识别的 `game_observe`、`game_act`、`event_run` 与 Yomori 截图工具结果。当前操作保留原图；距当前 1–3 步、4–10 步、11 步及以上的截图，分别从原图生成最长边不超过 960、480、192 像素的预览。一次用户消息或一批工具调用算一步；暂停不会让图片老化。完全相同的编码图只保留较新的一份，当前步骤的图片不去重。

在项目根目录运行 `node --test tests/pi_visual_memory.test.mjs` 可用合成图片验证分档、去重和字节预算，不会发送模型请求。禁用插件即可恢复客户端原有行为。

## 试跑本地脚本

从项目根目录运行[模板脚本示例](../../tools/template_mvp.py)。`demo` 只使用临时模板和模拟窗口，不需要 MCP 服务或游戏账号：

```powershell
uv run python tools/template_mvp.py demo --samples 100
```

脚本定位开始按钮，模拟点击一次，然后在新帧中查找另一个完成标记。输出 `confirmed` 表示模拟流程通过。分别加 `--case missing`、`--case duplicate` 或 `--case no-confirmation` 可试验目标缺失、重复或操作未确认；这些情况退出码为 1，不自动重试。

已有用 MCP 保存的模板时，可只读扫描同一活动的带标签归档帧：

```powershell
uv run python tools/template_mvp.py scan --event hsr.example-event --template confirm --roi 80 50 160 100 RUN/FRAME
```

可按顺序传入多个帧引用。遇到第一个非唯一结果就停止，不对任何窗口发送输入。
