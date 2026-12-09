# 准备文档同步工作流

本页说明 SaveMyLiver 的 GitHub 文档同步与 PR 审阅流程。`docs-sync-tonkic.yml` 在每次推送到 `main` 时触发一次静态文档影响检查，需要更新时创建草稿 PR 由维护者审阅并合并，不执行游戏代码、不发送真实输入，也不自动合并；`pr-review-tonkic.yml` 在非草稿 PR 更新时执行自动审阅，并在维护者白名单条件满足时启用自动合并。

## 运行入口

| 文件 | 用途 |
| --- | --- |
| [文档规范](documentation-standard.md) | 面向人类任务的写作和证据要求 |
| [文档同步工作流](../.github/workflows/docs-sync-tonkic.yml) | 推送到 `main` 后执行文档影响检查并发布草稿 PR |
| [PR 审阅工作流](../.github/workflows/pr-review-tonkic.yml) | 非草稿 PR 自动审阅与维护者白名单自动合并 |
| [检查程序](../tools/docs_sync.py) | push 范围、白名单、报告和本地链接检查 |
| [文档同步调用脚本](../tools/tonkic_docs_sync.py) | OpenAI 兼容 API 请求和文档返回校验 |
| [PR 审阅调用脚本](../tools/tonkic_pr_review.py) | PR diff 自动审阅与 `AUTO_MERGE_ALLOWLIST` 门禁 |
| [项目结构政策](../src/savemyliver/catalog/policy.py) | 通过 `uv run savemyliver policy` 与 `tests/test_project_policy.py` 检查活动包归属、必需文件、状态契约和本地链接 |
| [离线回归测试](../tests/test_docs_sync.py) | 临时 Git 仓库中的范围和越界检查 |
| [PR 审阅测试](../tests/test_pr_review.py) | PR 审阅解析与白名单自动合并单元测试 |

旧的 Copilot gh-aw 源文件和 `.lock.yml` 已移除。当前流程不需要 gh-aw 编译器，也不使用 `COPILOT_GITHUB_TOKEN`。

## 配置 GitHub

在仓库 Settings 中配置以下项目：

| 类型 | 名称 | 要求 |
| --- | --- | --- |
| Secret | `TONKIC_API_KEY` | 必填。只保存 TonKic API Token，不写入代码、变量或日志 |
| Secret | `AUTO_MERGE_ALLOWLIST` | 可选。逗号分隔的维护者 GitHub 用户名（如 `Tonkic`）；仅在 `.github/workflows/pr-review-tonkic.yml` 审阅通过且为同仓 PR 时允许自动合并，不对外部可见 |
| Variable | `SAVEMYLIVER_PR_MAX_REVIEWS` | 可选。单个 PR 的最大自动审阅次数；留空或设为 `auto` 时按 diff 改动行数动态分配（同仓白名单维护者：`<= 200` 行 5 次、`201–600` 行 7 次、`> 600` 行 10 次；非白名单或外部 Fork 固定为 5 次，防止灌水刷额度）；填写正整数时作为所有 PR 的固定上限 |
| 工作流固定值 | `TONKIC_API_MODEL` | `gpt-6.2-sol`。无需设置同名仓库变量；更换模型时审阅工作流差异。 |
| Variable | `TONKIC_API_BASE` | 可选。默认 `https://tonkicapi.xyz/v1`；只填写 API 根路径 |
| Variable | `SAVEMYLIVER_DOCS_SYNC_ENABLED` | 设为 `true` 才同时启用 `docs-sync-tonkic.yml` 与 `pr-review-tonkic.yml` 工作流 |

默认请求地址为 `https://tonkicapi.xyz/v1/chat/completions`。脚本发送 Bearer Token、`model`、`temperature: 0` 和 Chat Completions `messages`，并读取 `choices[0].message.content`。这依赖服务端提供 OpenAI 兼容接口；模型名、Token 权限和服务端响应格式必须通过一次 GitHub Actions 运行确认。

不要把普通 GitHub Token 或 TonKic Token 写入 `COPILOT_GITHUB_TOKEN`。当前流程不依赖 GitHub Copilot 订阅。

## 运行边界

1. `docs-sync-tonkic.yml` 仅在推送到 `main` 时触发，读取完整 `before` 与 `after` SHA。`tools/docs_sync.py` 处理新分支时优先相对默认分支计算 `merge-base`（`new_branch_merge_base`），仅在无共同祖先时回退到整棵当前树（`new_branch_full_tree`）；普通或强推使用明确的提交范围。缺少基准对象时停止，不猜测父提交。
2. `review` job 使用 TonKic API，权限只有 `contents: read`。它只能编辑以下白名单文档，并把报告和文档放入绑定当前 SHA 的 Artifact。
3. `publish` job 重新 checkout 触发 SHA，恢复 Artifact 后运行 `tools/docs_sync.py guard`。只有守卫通过，它才使用写权限创建 `gh-aw/docs-sync/tonkic-*` 分支和草稿 PR。
4. Agent 分支被排除，避免自身循环触发；人工文档修改仍会进入检查。
5. 工作流不运行项目测试、不读取测试 CI 结果、不启动游戏。报告中的 `test_evidence` 固定为 `unavailable`，限制中必须明确项目测试和实机未验证。
6. PR 自动审阅工作流（[`.github/workflows/pr-review-tonkic.yml`](../.github/workflows/pr-review-tonkic.yml)）按已成功发布的 `github-actions[bot]` 历史审阅评论计数（非 API 调用次数；若评论发布失败，重跑仍会再次审阅）。当 `SAVEMYLIVER_PR_MAX_REVIEWS` 留空或为 `auto` 时，同仓 `AUTO_MERGE_ALLOWLIST` 维护者 PR 按非空 diff 变更行数动态决定上限（`<= 200` 行 5 次、`201–600` 行 7 次、`> 600` 行 10 次），非白名单或外部 Fork PR 固定为 `5` 次以防通过灌水 diff 消耗额度；若设置 `SAVEMYLIVER_PR_MAX_REVIEWS` 为正整数则统一按固定上限生效。第 1–2 轮执行全量务实审阅；第 3 轮起进入收敛模式，脚本仅从真实 `github-actions[bot]` 的上一轮审阅评论提取阻塞项作为核验上下文（忽略普通用户评论防注入），优先确认上轮阻塞项是否修复及是否存在确定性崩溃/安全越界/未加锁写路径，而将已有基础互斥保护下的低概率多进程、超时或重入边界竞态归入建议项以避免无限发散。达到上限后直接跳过 TonKic API 调用：非白名单或外部 Fork PR 未通过（或在最后一轮通过后继续推送新提交）时自动回复并关闭；若恰好在最后一轮通过且 `head` 提交未变，则保留开放供维护者人工确认；在 `AUTO_MERGE_ALLOWLIST` 内的同仓维护者 PR 仅提示一次并保留给人工决定。

允许修改的文档固定为：

```text
README.md
docs/design.md
docs/evidence-memory.md
docs/agent-quickstart.md
```

守卫校验文件白名单、模式、大小、补丁大小及仓库已跟踪 Markdown 的本地链接和标题。模型可返回 `已更新`、`无需修改` 或 `受阻`。证据不足时，在空编辑的报告中写明原因、验证范围、限制和对应 push 的 before/head。审阅受阻时，工作流将已生成的报告单独保存为 `tonkic-docs-blocked-<SHA>`，并跳过发布。

## 本地检查

在仓库根目录执行：

```powershell
python -m py_compile tools/tonkic_docs_sync.py tools/docs_sync.py
uv run --no-sync pytest tests/test_docs_sync.py -q
uv run --no-sync pytest -q
uv run --no-sync ruff check tools/tonkic_docs_sync.py tools/docs_sync.py tests/test_docs_sync.py
uv run --no-sync python tools/docs_sync.py links --root .
uv run --no-sync savemyliver policy
```

本地检查不能证明 TonKic API 可用、GitHub Secret 正确、Actions 网络可达或草稿 PR 创建成功。完成代码和文档检查后，推送至 `main`（或开启 PR 验证 `pr-review-tonkic.yml`）并查看 Actions 日志；日志不得输出 Token。成功运行后，再记录实际模型、响应格式、范围守卫和草稿 PR 结果。

## 当前状态

新仓库默认未开启自动审阅，配置 `TONKIC_API_KEY` 并将仓库变量 `SAVEMYLIVER_DOCS_SYNC_ENABLED` 设为 `true` 后即可在 GitHub Actions 启用。实际产生文档差异并创建草稿 PR 的路径仍待线上验收。
