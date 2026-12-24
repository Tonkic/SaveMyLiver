# 开发路线图（在线预览与本机工作台）

用 **按功能分类** 查看需求、源码与复核记录（支持按状态筛选及一键展开/收起全部），用 **DAG 图** 查看开发项的前置依赖。工作台独立于游戏和管理器，不需要启动 Yomori、PI-Desktop 或 MCP。

## 在线浏览（GitHub Pages 只读版）

公开只读版本随 `main` 分支自动构建发布到 [在线开发路线图](https://tonkic.github.io/SaveMyLiver/roadmap/)，可直接在浏览器查看功能分类、DAG 依赖图、**已通过安全校验的开发提示词**、各模块源码列表及最近 200 条主线提交，并点击直达 GitHub 查看源码和提交差异。

在线版由[静态导出脚本](../tools/roadmap/export_static.py)合并[公开能力地图](../tools/roadmap/seed.py)、公开记录 `tools/roadmap/public.json` 和 Git 历史生成。同步和导出会检查已知密钥格式、个人邮箱、手机号和用户目录等模式。[离线测试工作流](../.github/workflows/offline-tests.yml)通过社区目录检查运行静态导出。自动检查不能识别所有敏感内容，也不能阻止直接提交文件。提交前请人工复核公开记录及 Git 差异。常用命令：

```powershell
# 从本机 SQLite 同步脱敏记录到 tools/roadmap/public.json
python -B tools/roadmap/export_static.py --sync-public

# 检查公开快照的结构和已知敏感模式
python -B tools/roadmap/export_static.py --check-public

# 本机导出完整静态只读站点
python -B tools/roadmap/export_static.py --out site/roadmap
```

## 打开本机工作台（可编辑与自动归档）

准备 Python 3.10 或更高版本、Git、包含提交历史的源码仓库和现代浏览器。在仓库根目录运行：

```powershell
python -B tools/roadmap/server.py
```

浏览器会打开本机地址。端口占用时，加上 `--port 18765`；只打印地址时，加上 `--no-open`。使用结束后，在终端按 Ctrl+C 停止服务。归档不要求服务或网页保持打开。

## 从功能查看开发记录

在 **按功能分类** 中展开导航、OCR、活动包等功能。每个开发项都可以跨多个源码模块。

- **演进记录**：每个长期目标显示最近 3 条提示词。选择提示词数量查看全部，或通过 **关联优化** 反查其他目标的改进。每条记录只有一个主目标。在 DAG 中选中目标后，紫色虚线表示相关改进，不代表前置依赖。
- **源码**：查看关联模块、同轮改动和已关联提交中的文件。选择路径可反查提示词和文件提交历史。新建模块时，每行填写一个仓库相对路径，例如 `src/ocr_onnx.rs`。然后编辑开发项，勾选对应模块。
- **相关提交**：只列出改过这些文件的提交，不代表整次提交都由这个需求产生。选择提交和文件可查看差异，再选择 **关联** 指定提示词。也可以编辑提示词，跨多个提交勾选具体文件。**同轮源码改动** 不等于已提交的代码。
- **复核清单**：在开发项下添加检查，例如 **导航 → 视觉导航 → 实机复核**。复核通过或未通过都要填写依据。复核不会创建 DAG 节点或更改开发状态。

选择 **新增开发项** 在当前功能下扩展；要增加功能，在 **新建开发项** 中填写新的 **所属功能**。切换到 **DAG 图** 可查看上下游高亮、拖动画布和缩放。箭头从前置开发项指向后续项，不能形成环。标为 **已验收** 时必须填写验收证据。按 Ctrl+K 搜索开发项、模块、路径、提示词或提交。

[初始地图](../tools/roadmap/seed.py)是可编辑的规划快照，不表示开发先后或实机验收。历史来自当前 `HEAD`（服务端按 `HEAD` 缓存提交列表，提交或切换分支后刷新网页自动更新），不含未提交修改。浅克隆、历史改写、二进制文件和部分合并提交可能没有可浏览的差异。单文件差异最多显示 250,000 个字符。

## 让编码 Agent 自动归档

遵循仓库 [AGENTS.md](../AGENTS.md) 的编码 Agent 使用[记录命令](../tools/roadmap/record.py) 保存基线、登记计划并在交付时归档。无需打开网页。工具不读取聊天数据库。旧客户端未登记计划也可以完成归档。

下面以更新 OCR 为例。命令由 Agent 执行；`$prompt` 表示当前用户的开发请求，不是整个对话。不要把正文作为命令行参数，也不要把凭据或私人信息传给记录工具。

```powershell
# 修改前：保存本轮 ID，查询已有开发项。
$id = python -B tools/roadmap/record.py begin
python -B tools/roadmap/record.py goals
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
"改进动态按钮的文字定位" | python -B tools/roadmap/record.py plan $id --goal ocr --related frames

# 实现并检查后：只列出本轮实际修改的开发文件。
$prompt | python -B tools/roadmap/record.py finish $id --agent MyEditor --goal ocr --related frames --files src/ocr_onnx.rs src/recognition.rs
```

- 优先使用 `goals` 列出的 ID。没有对应开发项时，将 `--goal ocr` 换为 `--feature "功能名" --title "开发项名"`。命令会复用同名自定义项，或新建状态为 **开发中** 的开发项，不代替验收。
- `plan` 接受最多 180 字的本机计划。再次登记可替换计划，不改变正式状态。完成、取消或没有净变化时自动移除，基线过期后不再显示。用 `--related` 指定其他受影响目标，交付时按实际范围再次传入。
- 用户授权自主设计或请求需要上下文时，Agent 在归档前结合实际工作提炼开发请求，同时检查隐私和准确性。将整理后的文本赋给 `$prompt`，在 `finish` 加 `--ai-summary`，标为 **AI 整理摘要**（最多 300 字），不能冒充原文或编造需求和验证结果。命令本身不调用模型。
- 整理时，把提示词写成能直接发给别人的请求。先说遇到了什么麻烦，再说希望怎样，需要时补一句不能影响什么。用短句和日常用语，不必知道程序怎么写也能读懂。归档命令和编辑页会提醒你改掉“本次已完成”等明显的汇报式开头；是否准确仍需自己核对。
  - 不要写：“已实现版本通道和安装前检查。”
  - 可以写：“我想试试刚修好的版本，可每次都得自己找安装包。能不能让我选测试版，有新版本就自动下载？游戏还在跑的时候先别装。”
  - 实现细节、验证结果放在“决策与复核”里。原文照录，不把改写后的话标成原文。
- `--private` 对后续全量同步仍有效。没有公开标记、也不在现有公开快照中的旧记录默认留在本机。在本机编辑记录可选择同步范围；修改后执行 `python -B tools/roadmap/export_static.py --sync-public` 更新快照，不会撤回 Git 历史或已发布副本。
- 标准输入使用 UTF-8。默认保存原文，并在通过密钥/本机路径/个人邮箱安全校验后自动同步到 `tools/roadmap/public.json` 供在线路线图展示；仅留本机不公开时加 `--private`，仅有脱敏概述时加 `--summary`。空白、超过 16,000 字符和部分疑似密钥的输入会被拒绝。过滤不能保证识别所有敏感信息，提交仓库前仍应复核 `git diff tools/roadmap/public.json`。
- 仅拉取、合并、提交或推送已有成果到 `main` 时，不创建基线，也不记录同步提示词。若同时提出独立开发需求，只归档开发部分。
- 问答、讨论、只读检查、实机复核、仅修改文档、失败或完全还原时不归档。已创建基线时，用 `python -B tools/roadmap/record.py cancel $id` 取消。基线有效期为 7 天。重试同一次归档时使用原 ID，不会重复插入。
- 记录命令对比工作区文件的前后摘要，只保存 `--files` 指定且有净变更的路径。支持未提交修改、未被 Git 忽略的新增文件及删除。已有改动不会单独触发记录；同一文件被多人同时修改时，摘要不能区分作者，请先确认归属。

记录范围包括 `build.rs`、`Cargo.toml`、`Cargo.lock`，`src`、`tests`、`tools`、`ideas`、`examples` 下支持的源码、网页和脚本文件，`.github/workflows` 下的 YAML 工作流及 `event_packs/<id>/graph.json`。不要把 Markdown 混入 `--files`。

## 保存与隐私

[本地服务](../tools/roadmap/server.py)只监听 `127.0.0.1`，只读访问 Git。记录在仓库外的 SQLite 中以明文保存，按仓库绝对路径区分，分支共用。Windows 默认位置为 `%LOCALAPPDATA%\SaveMyLiver\roadmap`，其他平台为 `~/.local/share/SaveMyLiver/roadmap`。移动仓库前先停服并备份数据库。不要转发端口。记录不会自动提交或上传。

网页可见且没有打开弹窗时，约每 5 秒检查一次档案版本。遇到保存冲突时，先复制草稿，关闭弹窗，待更新后重新编辑。档案保存请求上限为 4 MiB。

旧版 PI-Desktop 采集器已停用，已归档的提示词和关联仍保留。仅在存在旧版待处理记录时，首页才显示 **待归档**。选择 **归档** 可核对正文和开发项；**删除** 仅移除本机待归档副本。
