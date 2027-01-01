# 准备文档同步工作流

开发时同步更新受影响的文档，和代码一起提交。推送到 `main` 后，在 GitHub 的 **Actions → SaveMyLiver documentation sync (TonKic API) → Summary** 查看二次审阅结果。文档工作流只出报告，不创建分支或 PR，也不推送或合并。普通贡献 PR 仍由独立的 `pr-review-tonkic.yml` 审阅。

## 更新主线

项目代码开发以交付到 GitHub 为准，提交和推送是开发任务的一部分。项目负责人 `Tonkic` 在 `main` 上提交并推送，其他贡献者[通过 PR 交付](#通过-pr-交付)。个人安装、配置和使用无需提交或 PR。参见[分支与交付规则](../AGENTS.md#分支与交付)和[编码 Agent 开发指南](development.md)。

只有 `Tonkic` 直接快进更新远端 `main`。直推不经过 PR 审阅和 `SML PR checks`。推送前核实身份、远端、差异和本地检查，推送后回读主线提交，核对对应的 Actions 并修复本次引入的失败。主线已分叉时停止并核对双方提交。所有人都不得强推或删除 `main`。

主线测试版由 **Windows product package** 自动编号，不需要为每次推送改正式版本号。核对当前主线的 `package` 和 `publish-beta` 作业，确认 `sml-beta-version-<版本>` 与 `sml-beta-windows-x64` 来自同一次运行。按后者的产物编号检查 Pages 上的 `updates/<产物编号>.zip`，核对大小与 GitHub 提供的 SHA-256。手动打包不会发布测试版。

如果当前主线的产品工作流已经成功且产物仍有效，但测试包持续返回 HTTP 404，维护者可在获得授权后从 **Actions → Publish community catalog → Run workflow** 选择 `main`，重新部署目录和镜像。部署后再次核对下载文件，不用新建正式版。

### 核对手动发布草稿

仅在负责人决定发版后，从 `main` 手动运行 **Windows product package**，填写 `release_tag` 并勾选 `create_draft_release`。创建草稿前，[发布检查](../tools/release/release_plan.py)会查询 GitHub 远端的同名标签：

- 标签不存在时，以本次构建的提交为草稿目标。已有轻量标签或附注标签时，标签最终指向的提交必须与构建提交一致。
- 查询失败、结果无法核验或提交不一致时，停止创建草稿，不移动或删除已有标签。请核对标签和构建提交，不要用同一标签分发另一份构建。

这项检查只验证创建草稿前的状态。正式发布前，负责人仍需复核标签、提交和附件。

## 通过 PR 交付

其他贡献者必须将代码和配套文档提交并推送到独立任务分支，创建或更新面向 `main` 的非草稿 PR。优先复用同一任务的分支和 PR，不混入其他工作。核对远端 PR 头和检查结果，等待维护者确认的改动不得自行合并。

按 PR 流程交付时，分支须跟上主线并通过 GitHub Actions 的 `SML PR checks`。规则集不强制额外批准人数。自动合并白名单与负责人直推权限无关。

1. **先检查。** 目标为 `main` 的 PR 由 [PR 工作流](../.github/workflows/pr-review-tonkic.yml)调用[离线测试](../.github/workflows/offline-tests.yml)，在 Windows 和 Ubuntu 检查架构、Rust、活动包和文档。另一个 Windows 作业隔离打包并测试安装器，不上传产物，不发布 Beta。汇总项 `SML PR checks` 要求两项均成功，跳过或失败不能通过。
2. **再审阅。** 启用审阅时，同仓非草稿 PR 的审阅作业使用基线提交的脚本，读取差异和历史评论，不执行 PR 源码。外部 Fork 和 Dependabot 发起的运行只做验证，交维护者审阅。AI 评论不等于人工批准，也不能替代测试。
3. **核对是否可自动合并。** 检查通过、AI 审阅同意且没有阻塞项后，[合并检查](../tools/pr_gate.py)还要核对受保护的 `main`、同仓作者、基线、被审提交和完整文件清单。按下表判断范围。`merge` 作业成功也可能只是完成了检查，实际结果以 PR 的 **Merged** 状态和合并提交为准。
4. **确认分发。** 自动合并只尝试一次绑定头提交的 squash 合并，不排队或降级重试。只有返回已合并、合并提交仍是主线头时，才发送 `sml-main-updated` 触发[产品构建](../.github/workflows/windows-product.yml)。人工合并按主线推送构建。检查实际主线 SHA 和产物，不根据 PR 评论推断成功。正式版仍由负责人决定。
5. **清理临时分支。** GitHub 已开启合并后自动删除源分支。清理本地分支或仍保留的远端分支前，确认合并提交已进入远端 `main`，分支头仍是被合并的提交，且没有其他 PR 或工作区使用它。压缩合并会产生新提交，需核对合并时的文件内容。不要删除仍有独立改动的分支。

| 提交人 | 可自动合并的改动 |
| --- | --- |
| 白名单维护者 | 同一个 PR 可新增或修改普通 Rust 源码和测试（`src`、`tests`）、架构检查及其测试、`tools/roadmap` 目录下的 Python、JS、CSS、HTML 和 `public.json`，以及 `README.md` 和 `docs` 下的单层 Markdown。也可以单独提交纯活动包。 |
| 其他同仓贡献者 | 仅纯活动包，且须启用 `SAVEMYLIVER_EVENT_PACK_AUTO_MERGE`。 |

**需要人工确认**：工作流、审阅和合并脚本、安装与发布脚本、未列出的路径、删除、改名、差异截断或活动包与开发文件混合提交。Rust 中的 `admin`、`channel`、`repair`、`service`、`update_gate` 和 `desktop/update` 模块及其子目录也留给维护者。只要有一个文件超出范围，整个 PR 就不会自动合并。范围按路径判断，不替代对代码行为的审阅。

纯活动包仅包含 `event_packs/<id>/graph.json`，可附带 `tools/community_versions.json`，不能只改版本表。

[邮件投稿](../.github/workflows/mail-pack-intake.yml)只创建脱敏 PR。`pr` 模式等待人工合并；`auto_publish` 仅为该机器人分支的原始提交申请自动处理，仍须经过上述检查。若机器人 PR 的工作流等待批准，请维护者先核对差异并批准运行；缺少结果时不要绕过检查合并。

**公开邮箱**：项目[投稿地址](plugins.md) `savemyliver@163.com` 可明文写在项目文档、PR 审阅规则及其测试中。例外只适用于这个地址，不放行同一行的其他邮箱、私人发件人信息、密码或授权码，也不改变公开路线图的过滤规则。

**核对审阅意见**：先看机器人评论中的 **规则基线** 和 **被审提交**。前者是审阅脚本所在的主线提交，后者是本轮检查的 PR 提交。如果 PR 修改了审阅规则，新规则合并后才会用于以该版本为基线的审阅。历史意见只供复核，不覆盖当前规则。`review` 作业成功表示完成审阅，不表示阻塞项为零；评论中的 `REQUEST_CHANGES` 也不是 GitHub 的正式驳回。

**待核验**：普通开发改动的自动合并、机器人投稿的实际触发、失败阻断和自动合并后只分发一次，仍需按具体运行记录核实。修改仓库保护需要单独授权。

PR 说明至少回答三个问题：这次改变了什么业务行为或依赖方向？哪些安全条件保持不变？有哪些对应当前提交的检查结果，哪些还没验收？

## 运行入口

| 文件 | 用途 |
| --- | --- |
| [文档规范](documentation-standard.md) | 面向人类任务的写作和证据要求 |
| [文档同步工作流](../.github/workflows/docs-sync-tonkic.yml) | 检查 `main` 的文档影响并上传审阅报告 |
| [PR 工作流](../.github/workflows/pr-review-tonkic.yml) | 复用离线检查、安装冒烟、按条件审阅与合并 |
| [检查程序](../tools/docs_sync.py) | push 范围、白名单、报告和本地链接检查 |
| [文档同步调用脚本](../tools/tonkic_docs_sync.py) | OpenAI 兼容 API 请求和文档返回校验 |
| [PR 审阅调用脚本](../tools/tonkic_pr_review.py) | PR diff 自动审阅与 `AUTO_MERGE_ALLOWLIST` 门禁 |
| [活动包检查](../src/packs.rs) | 通过 `cargo run --locked -- call event_catalog` 与 `cargo test --locked` 校验目录、数据契约和本机配置隔离 |
| [离线回归测试](../tests/test_docs_sync.py) | 临时 Git 仓库中的范围和越界检查 |
| [PR 审阅测试](../tests/test_pr_review.py) | PR 审阅解析与白名单自动合并单元测试 |

旧的 Copilot gh-aw 源文件和 `.lock.yml` 已移除。当前流程不需要 gh-aw 编译器，也不使用 `COPILOT_GITHUB_TOKEN`。

## 配置 GitHub

在仓库 Settings 中配置以下项目：

| 类型 | 名称 | 要求 |
| --- | --- | --- |
| Secret | `TONKIC_API_KEY` | 必填。只保存 TonKic API Token，不写入代码、变量或日志 |
| Secret | `AUTO_MERGE_ALLOWLIST` | 可选。逗号分隔的维护者 GitHub 用户名（如 `Tonkic`），不对外公开。同仓 PR 仍须通过审阅、验证和[改动范围检查](#通过-pr-交付)。 |
| Variable | `SAVEMYLIVER_PR_MAX_REVIEWS` | 可选。单个 PR 的最大自动审阅次数；留空或设为 `auto` 时按 diff 改动行数动态分配（同仓白名单维护者：`<= 200` 行 5 次、`201–600` 行 7 次、`> 600` 行 10 次；非白名单或外部 Fork 固定为 5 次，防止灌水刷额度）；填写正整数时作为所有 PR 的固定上限 |
| 工作流固定值 | `TONKIC_API_MODEL` | `gpt-6.2-sol`。无需设置同名仓库变量；更换模型时审阅工作流差异。 |
| Variable | `TONKIC_API_BASE` | 可选。默认 `https://tonkicapi.xyz/v1`；只填写 API 根路径 |
| Variable | `SAVEMYLIVER_DOCS_SYNC_ENABLED` | 设为 `true` 时启用主线文档审阅和同仓 PR 的 AI 审阅。PR 离线检查和安装冒烟不依赖此开关。 |
| Variable | `SAVEMYLIVER_EVENT_PACK_AUTO_MERGE` | 设为 `true` 时允许普通同仓纯活动包 PR 申请自动合并，不替代验证。邮件投稿另由投稿模式决定。 |

默认请求地址为 `https://tonkicapi.xyz/v1/chat/completions`。脚本发送 Bearer Token、`model`、`temperature: 0` 和 Chat Completions `messages`，并读取 `choices[0].message.content`。这依赖服务端提供 OpenAI 兼容接口；模型名、Token 权限和服务端响应格式必须通过一次 GitHub Actions 运行确认。

不要把普通 GitHub Token 或 TonKic Token 写入 `COPILOT_GITHUB_TOKEN`。当前流程不依赖 GitHub Copilot 订阅。

## 运行边界

1. `docs-sync-tonkic.yml` 仅在推送到 `main` 时触发，读取完整 `before` 与 `after` SHA。`tools/docs_sync.py` 处理新分支时优先相对默认分支计算 `merge-base`（`new_branch_merge_base`），仅在无共同祖先时回退到整棵当前树（`new_branch_full_tree`）；普通或强推使用明确的提交范围。缺少基准对象时停止，不猜测父提交。
2. 唯一的 `review` 任务只有 `contents: read` 权限，检出时不保留 Git 凭据。发送给 TonKic 的文件列表和差异排除本机制作目录与路线图记录快照，避免把撤回的内容作为删除行再次发送。
3. 审阅程序只在运行器的临时工作区尝试白名单内的建议。`tools/docs_sync.py guard` 复核范围、报告、文件和链接，并确认远端分支仍指向本次提交。建议不会写回仓库。
4. 在运行摘要中查看建议和理由。需要修订时，核实后随代码或单独提交文档，不需要处理机器人 PR。
5. 工作流不运行项目测试、不读取测试 CI 结果、不启动游戏。报告中的 `test_evidence` 固定为 `unavailable`，限制中必须明确项目测试和实机未验证。
6. 同仓 PR 的审阅次数按 `github-actions[bot]` 已发布的评论计算，评论发布失败重跑会再次调用 API。前两轮审阅完整差异（超过 120,000 字符会截断并转人工合并）；第 3 轮起优先核对上一轮阻塞项。达到上限时，同仓白名单维护者的 PR 保留给人工决定；其他参加自动审阅的 PR 若仍未通过则关闭。最后一轮已通过且头提交未变时，重跑保留 PR，不再次自动合并。

### 区分临时编辑和人工跟进

**临时编辑**：只有以下四份 Markdown 可在运行器中试改。`changed_files` 只列实际有差异的临时编辑，不是这次推送的文件清单。

```text
README.md
docs/design.md
docs/evidence-memory.md
docs/agent-quickstart.md
```

**只读对照**：按本次推送的目标提交读取 `INSTALL.md`、`docs/development.md`、`docs/roadmap.md`、用户和开发者两份 HTML 指南及 `llmdoc/architecture.mdx`。另选本次修改的 MDX、`code.paths` 命中变更的主题和 `relations.requires` 前置项。选择器只识别仓库现用的缩进列表，不执行网页、脚本或 MDX，也不代替 llmdoc 的 `validate` 和 `eval`。只读资料清单最多 100 份、合计 200,000 字节，超限停止，不截断。

在 Actions 摘要查看「只读对照范围」和「需人工跟进」。`reference_files` 是提供给模型的只读路径，不代表每项都已验证。`manual_suggestions` 按路径列出具体问题，不含这些文件的编辑。即使只有人工建议，状态也是 `建议修改`，此时 `changed_files` 为空。核对建议后由开发者修改并验证。

守卫重新核对提交、只读范围、临时编辑白名单、模式、大小、补丁和 Markdown 本地链接。报告状态为 `建议修改`、`无需修改` 或 `受阻`。成功只上传 `tonkic-docs-review-<SHA>` 的 JSON，不附带网页、知识库或临时文档副本。失败查看失败步骤和可用的 `tonkic-docs-blocked-<SHA>`。本流程不验证浏览器效果或 Pages 部署状态。

## 本地检查

在仓库根目录执行：

```powershell
python -m py_compile tools/tonkic_docs_sync.py tools/docs_sync.py
python -m pytest tests/test_docs_sync.py tests/test_pr_review.py -q
python tools/docs_sync.py links --root .
```

本地检查不能证明 TonKic API 可用、GitHub Secret 正确或 Actions 网络可达。启用后查看对应提交的运行摘要和报告，确认只有 `review` 任务。Rust 测试由 GitHub Actions 执行。日志不得输出 Token。
