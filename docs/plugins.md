# 管理、编辑和修复插件

一个活动包就是一个数据插件。管理器、CLI 与 MCP 共用解析器。在 `standard` 模式下，安装只改变可用流程，不授予输入权限，MCP 允许只读调用 `plugin_manage(action: "community_list")` 浏览社区目录；运行前请按[接入指南](agent-quickstart.md)审阅本机目标和摘要。在 `full`（完全访问）模式下，Agent 可直接通过 `plugin_manage`（`action: "community_list"|"community_install"|"save"|"promote"|"rollback"|"uninstall"`）完成社区活动包检索、SHA-256 校验安装，以及本机声明式活动包的保存、更新、启用候选、回滚与卸载，并跳过本地摘要批准。

组织限时活动包时，建议**一个限时活动只维护 1 个主活动包**（仅主包填写中文 `activity_name`），不要为每一关平级拆出多个主活动包；多关流程可放在同一根图的不同状态分支中，或拆为省略 `activity_name` 的子模块由主包经 `call` 串联（自动收归“辅助脚本”）。对已安装的旧分关包，可在管理器“我的活动 → 更多 → 收为辅助脚本”或通过 MCP `event_organize` 传空字符串收起。

分享前检查 `graph.json` 的 `template` 字段。边缘特征可能保留可辨认的文字和图案，也会随图进入导出包和 AI 修复请求。不要采样账号、聊天或个人信息。使用小而有区分度的区域，避免超过单图大小限制。

## 安装和编辑

在“社区”的“发现”或“我的活动”中，输入游戏名或活动名即可搜索。列表按游戏分组，每组按开始日期从新到旧排列。未填写日期的活动排在该组末尾，未填写游戏名的活动归入“未分类”。

没有活动名的旧包、示例和辅助模块收在“设置 → 辅助脚本”。选择该处的“导入”，可选 `.smlpack` 或原目录内的 `graph.json`。旧图的父目录名是插件 ID，依赖必须在同级目录。导入后不依赖原目录。

可以直接告诉 AI：“请整理本机活动，用核实过的中文活动名显示，收起辅助脚本，不安装或运行任何内容。”整理后，点击社区页的刷新按钮。收起不会删除脚本或影响模块调用。

点击活动名，选择“查看流程”检查节点、落点、按键和依赖。“更多”中可以编辑副本、导出、回滚或卸载。修改副本后，在“设置 → 插件打包”选择根图和更高版本号另存，再选择“设置 → 辅助脚本 → … → 从文件更新”。不要直接改用户目录中的归档。

窗口活动会合并列出 `local/targets.json` 中已登记的目标和当前 Yomori 主控的实时通道（无需预先登记即可选择在线通道）。只有一个可选目标时自动选中，多个目标时请核对后选择。新登记窗口或刷新通道后重新点击底部的“监控”或顶部刷新按钮即可更新。自动选择不授予输入权限。

在便携包目录打开 PowerShell，以下示例使用未占用的新文件名：

```powershell
.\savemyliver.exe plugin list
.\savemyliver.exe plugin export reuse reuse.smlpack
.\savemyliver.exe plugin inspect reuse.smlpack
.\savemyliver.exe plugin install reuse.smlpack
.\savemyliver.exe plugin unpack reuse work
# 编辑 work 下的图，若修改子模块，从叶节点向根更新 call.digest。
.\savemyliver.exe plugin pack work\reuse 1.1.0 revised.smlpack
.\savemyliver.exe plugin update revised.smlpack
.\savemyliver.exe plugin rollback reuse
.\savemyliver.exe plugin uninstall reuse
```

`import` 等同于 `install`。旧目录图默认版本为 `0.0.0`。同名已安装插件优先于目录图。更新要求版本递增；回滚取上一个版本。卸载移除激活和历史索引，同名目录图重新可见。用户目录 `plugins` 保留按内容摘要存放的归档。更新不修改运行中的图。

`.smlpack` 是最大 9 MiB 的 ZIP，内含 `manifest.json`（例如 `{"format":1,"id":"reuse","version":"1.1.0"}`）、`graph.json` 及 `modules/<id>/graph.json`。只接受已引用的模块和固定摘要，每个文件小于 256 KiB。没有可执行文件、路径配置、账号或输入授权。版本采用语义化版本，不带构建元数据。包内依赖独立解析，不因另一个同名插件升级而改变。

## 社区目录与投稿上传

官方社区目录由 `.github/workflows/community-catalog.yml` 自动构建并发布至 GitHub Pages：`https://tonkic.github.io/SaveMyLiver/community/index.json`。

在“社区 → 发现”中，离线便携包默认先读取随包的 `community/index.json`（仅含三个无活动名示例），点击**“获取官方社区目录”**或在“社区来源”点击**“官方社区”**即可拉取线上已发布的活动包；也可切换为本地 `index.json` 或输入其他可信 HTTPS 地址。程序只在用户操作时联网，不跟随重定向。索引和包位于同一目录，每个 ID 对应一个 `<id>.smlpack`。摘要可验证内容一致，不能证明作者身份。

在活动行右侧，将鼠标移到圆形下载按钮上，查看“下载并安装”或“下载并更新”。点击后会校验并安装活动包，不会启动活动。没有更新时，该位置显示“已安装”。

发布活动时，在根 `graph.json` 中添加 `"activity_name": "活动中文名"`，使用 1–48 个字符，至少包含一个汉字，不含首尾空白、换行或控制字符。辅助脚本省略此字段。重新生成索引后，安装时会核对索引名称和包内名称。

在根图中可选填 `game_name`（游戏显示名，1–48 个字符）和 `start_date`（游戏公告中的开始日期，格式为 `YYYY-MM-DD`）。无法核实时省略，不使用打包日期代替。安装时会核对这两个字段。修改根图会改变运行摘要，须重新审阅。

```powershell
.\savemyliver.exe plugin index community
# 不传地址时默认拉取官方社区目录
.\savemyliver.exe plugin community
.\savemyliver.exe plugin community community\index.json
# 核对上一步的 sha256 后，将其作为最后一个参数。
.\savemyliver.exe plugin fetch https://tonkic.github.io/SaveMyLiver/community/index.json zzz-heartfelt-notes <sha256>
```

`index` 重新生成目录索引，供维护者使用。`fetch` 检查索引、文件摘要、ID、版本和依赖后安装或升级。不要把归档 SHA-256 当成 `event_execute` 的图摘要。

### 提交活动包到社区

仓库支持两条纯数据声明式活动包投稿链路（仅接受合法 `graph.json` / `.smlpack`，不执行任何投稿代码）：

1. **GitHub PR 投稿**：新增 `event_packs/<id>/graph.json`（可选在 `tools/community_versions.json` 指定语义化版本）并提交 PR。`offline-tests.yml` 会执行 Rust `event_catalog` 与 `tools/build_community_catalog.py --check` 确定性校验，`pr-review-tonkic.yml` 调用 TonKic AI 审阅活动包内容与隐私边界；合并至 `main` 后（含自动合并时由 `community-catalog.yml` 监听 `workflow_run` 在 `main` 分支触发）自动构建 `.smlpack` 并发布到官方 GitHub Pages 目录。
2. **邮箱投稿（AI 自动审核入库）**：将包含中文 `activity_name` 的 `.smlpack`（不超过 9 MiB）或 `graph.json`（不超过 256 KiB）作为单一附件发送至 `savemyliver@163.com`。`.github/workflows/mail-pack-intake.yml`（由仓库变量 `SML_MAIL_ENABLED=true` 启用定时轮询，也支持维护者手动触发 `check` / `dry_run` / `pr` / `auto_publish`）通过只读 IMAP `EXAMINE` 与 `BODY.PEEK[]` 提取附件，**剥离发件人、主题、正文与邮件头（不写入日志、不传给模型、不进入 PR）**，经编译后的 Rust `savemyliver plugin inspect` 校验并通过 TonKic AI 语义审核后自动创建脱敏 PR（配置 `SML_MAIL_AUTO_PUBLISH=true` 或以 `auto_publish` 模式触发时自动合并并刷新社区目录）。

仓库内置的社区活动包包括：
- [hsr-yuhui-canjuan](../event_packs/hsr-yuhui-canjuan/graph.json)（《崩坏：星穹铁道》·「余晖残卷」，公告开始日期 `2026-01-07`）：覆盖 1920 × 1080 分辨率下在「余晖残卷」活动「额外挑战」页签首行处于金色可领状态时点击“领取”按钮后交接的阶段（不覆盖关卡战斗、其余行奖励或后续弹窗关闭，未验证奖励到账）。
- [zzz-heartfelt-notes](../event_packs/zzz-heartfelt-notes/graph.json)（《绝区零》·「心意不可思议！」，公告开始日期 `2026-12-16`）：覆盖 1920 × 1080 分辨率下在「心笺留言」活动面板翻开未开启卡片并点击奖励弹窗“确认”后交接的阶段（不代表全活动完成，未验证奖励到账）。
- [zzz-tea-party](../event_packs/zzz-tea-party/graph.json)（《绝区零》·「畅所欲言茶话会！」，公告开始日期 `2026-12-09`）：覆盖 1920 × 1080 分辨率下在「艾尔妲的茶会」空餐盘初始页按三位客人偏好顺序选择 4 样茶点、点击“完成”并在“确认提交吗？”弹窗点击“确认”后交接的 9 步阶段（不覆盖后续对话、其他关卡或奖励领取，未验证奖励到账）。
- [zzz-knight-curtain](../event_packs/zzz-knight-curtain/graph.json)（《绝区零》·「启幕编演：骑士初临」，公告开始日期 `2026-12-02`）：覆盖 1920 × 1080 分辨率下在第一关「强攻 · 异变倏现于乡间」空编队页顺序选齐 4 名 60 级试用代理人并点击“开始战斗”交接的 5 步阶段（不覆盖战斗过程、后续关卡或奖励领取，未验证奖励到账）。
- [zzz-knight-curtain-s2](../event_packs/zzz-knight-curtain-s2/graph.json)（《绝区零》·「启幕编演：骑士初临（第二关）」，公告开始日期 `2026-12-02`）：覆盖 1920 × 1080 分辨率下在第二关「命破 · 侵扰纷纷乱郊野」空编队页按账号无关的编队计数与 UP 羁绊横幅顺序选取前 4 名推荐代理人并点击“开始战斗”交接的 5 步阶段（不覆盖战斗过程、后续章节或奖励领取，未验证奖励到账）。

仓库同时提供省略 `activity_name` 的 1920 × 1080 复用辅助模块（收在“设置 → 辅助脚本”，不进入社区公开活动列表）：
- [hsr-skip-dialogue](../event_packs/hsr-skip-dialogue/graph.json)（《崩坏：星穹铁道》）：左上角 `L`、`M` 两个精确锚点和右上角跳过图标 `>|` 的边缘模板必须同时匹配。只在识别到跳过确认框时点击确认，随后交接。已在「嗯呢」乐园交响·序奏实测带梗概分支；短弹窗沿用旧规则，本次未复测。图标半透明，背景变化可能使匹配失败，此时不要按坐标补点。
- [hsr-yuhui-exit](../event_packs/hsr-yuhui-exit/graph.json)（《崩坏：星穹铁道》）：覆盖「余晖残卷」活动关卡结算页，以“退出关卡”白字与“重新挑战”边缘模板双锚点确认并点击“退出关卡”交接。
- [hsr-reward-dismiss](../event_packs/hsr-reward-dismiss/graph.json)（《崩坏：星穹铁道》）：覆盖通用「获得物品」奖励弹窗，以“点击空白处关闭”白字与“获得物品”边缘模板双锚点确认并点击关闭交接。
- [zzz-challenge-finish](../event_packs/zzz-challenge-finish/graph.json)（《绝区零》）：覆盖战斗结束后的「挑战结果」页，以“完成”与“再来一次”双白字锚点确认并点击“完成”交接（亦可直接作为 `script_run` 的 `stop_watch: {"pack": "zzz-challenge-finish"}` 视觉结束判据）。
- [zzz-skip-direct](../event_packs/zzz-skip-direct/graph.json)（《绝区零》）：覆盖 3D 实时演出/站桩对话右上角直接“跳过”并在“是否跳过当前对话？”弹窗点击“确认”交接。
- [zzz-skip-menu](../event_packs/zzz-skip-menu/graph.json)（《绝区零》，依赖子模块 [zzz-skip-menu-confirm](../event_packs/zzz-skip-menu-confirm/graph.json)）：覆盖 2D 分镜/黑屏剧情右上角“菜单”→ 展开点击“跳过”→ 在剧情概要确认弹窗点击“确认”交接。

### 按游戏跳过剧情

要求 Agent 跳过剧情时，先指定游戏和副会话。遵循[项目技能](../.agents/skills/savemyliver/SKILL.md)的 Agent 会根据已核实的窗口和 `event_catalog` 返回的 `game_name` 选择上面的专用模块。崩铁使用 `hsr-skip-dialogue`；绝区零根据画面选择直接跳过或菜单入口，不单独调用确认模块。这是 Agent 的选择规则，不是运行时自动识别任意游戏。

先用 `event_context` 检查实际安装的图和依赖，再按同一窗口、包名和摘要运行 `event_watch`。只有一个入口双帧命中并返回 `before_click` 时才执行 `event_execute`。新旧安装包可能同名，检查崩铁入口是否包含图标模板。每段结束重新看图；无匹配、多个入口、需作出剧情选择或进入玩法时停止。不要跨游戏套用坐标或关闭循环保护。

同一游戏有多个入口时，在 `event_watch` 传主包 `pack`、`digest` 和 `alternatives`（1–7 个含 `pack`、`digest` 的对象）。运行时核对游戏名、尺寸和摘要，在同一对新帧上比较各根图。只有两帧均命中同一个唯一点击入口才返回选中的包和摘要。执行时使用返回值，不传候选列表。

明确允许连续跳过时，`full` 模式可给独立的 `click → click_handoff` 图传 `max_segments: 2`、`digest` 和 `confirm_input: true`。默认 1 段，上限 4 段，受原图预算和循环保护进一步限制。旧确认框必须连续两帧消失，下一入口仍需双帧确认。分支、未知画面转场超时或歧义均停止，不跨包续跑。绝区零菜单子模块不适用。

崩铁跳过图标在亮背景下对比度不足时，可在 `event_watch` 和 `event_execute` 请求中同时指定 `adaptive_contrast: true` 和摘要。执行还要求 `full` 模式和 `confirm_input: true`。这不是图字段。仅根图中受两个精确区域保护的必需模板可使用，`any_anchors` 不变。形状相关度门槛仍为 0.99。历史实测不覆盖新开关或连续模式。

## 查看游戏资料

打开“设置 → 辅助脚本”，展开游戏名查看页面布局、快捷键和来源。脚本按 `game_name` 分组。可请 AI 按当前版本补充资料，例如“记录这个游戏的地图入口、角色页特征和已核实键位，注明适用场景”。重新进入设置或选择刷新后查看。未核实的参考不能作为执行依据。

## 中断后交给慢系统

默认开启。在“设置”中切换“中断时交给 AI”即可保存。也可以用 `savemyliver.exe compatibility on` 打开，`off` 关闭，不传参数查看状态。已有的明确选择优先于默认值。仅运行桌宠不会启动模型。

桌面端在监控页选择“让 AI 修复”。此操作将流程图、断点、最近动作和对应游戏资料发送到本机 PI CLI 配置的模型，不自动发送截图。模型可能产生费用。只在你点击时调用；它生成新的活动副本，不直接修改原版。选择“查看修改 → 只读复验”，当前画面通过后可选择“启用修复版”并确认。复验不代表全流程完成。

该入口可识别 Windows 用户级 npm 安装的 PI CLI（使用标准位置的 Node.js），也可用 `SML_PI_EXE` 指定可信且支持同样选项的 PI CLI 可执行文件绝对路径。PI Desktop 的模型配置不一定对 CLI 可用。缺少 CLI、模型不可用或需要查看现场时，选择“复制修复请求”，粘贴到已接入护肝酱的 AI 会话。使用已有 AI 会话不需要另装 CLI。

1. 快系统遇到未知、歧义、非预期、状态不稳、过渡超时或主动交接时，先释放输入并关闭帧流，再向调用者返回 `route: slow`、`run_id`、根图摘要、当前模块、预期节点和最近五步。用户叫停、预算耗尽、绑定变化、权限或释放异常不进入自动修复。
2. 已连接的 Agent 调用 `event_handoff`，需要时显式请求当前画面，再用 `event_context` 查看原图和指定 `module`。正常交接不强行修改，不重放已完成动作。
3. 用 `event_repair` 提交 `target`、`run_id`、原 `digest`、更高的 `version` 及 `graphs`。后者是包名到完整替换图的映射，可以只改根图。若子图变更，同步替换所有受影响的上层图和摘要；候选图的 `budget` 上限与当前访问模式一致（`standard` ≤ 32，`full` ≤ 512）。按当前画面设置安全入口，不猜测未确认的状态。
4. 候选只写入用户目录的 `local/repairs`。将返回的 `watch` 对象传给 `event_watch` 只读复验，或向 `event_context` 传 `pack` 和 `candidate` 审阅。在 `standard` 模式下，`event_execute` 不接受未启用候选；在 `full` 模式下可直接传入 `candidate` 运行。重新演练会更新该目标的最近一次运行记录。
5. 在 `standard` 模式下，审阅后在本地运行 `savemyliver.exe plugin promote <候选摘要>` 或在桌面端确认启用；在 `full` 模式下，Agent 可直接调用 `plugin_manage(action: "promote")` 启用，或直接将 `candidate` 传给 `event_execute` 运行。桌面端开启完全访问模式后，点击“启用修复版”或“运行”也不再弹出二次确认框。详见[恢复说明](evidence-memory.md)。
## 通道连接边界

`game_targets` 只读检查；`game_connect` 连接 Yomori 已配置的副会话并核实状态。`standard` 模式下只连接 `Disconnected` 通道且不提供断开；`full` 模式下支持对非就绪通道发起连接，并可通过 `disconnect: true` 断开重连。
