# 准备文档同步工作流

开发时同步更新受影响的文档，和代码一起提交。推送到 `main` 后，在 GitHub 的 **Actions → SaveMyLiver documentation sync (TonKic API) → Summary** 查看二次审阅结果。文档工作流只出报告，不创建分支或 PR，也不推送或合并。普通贡献 PR 仍由独立的 `pr-review-tonkic.yml` 审阅。

## 运行入口

| 文件 | 用途 |
| --- | --- |
| [文档规范](documentation-standard.md) | 面向人类任务的写作和证据要求 |
| [文档同步工作流](../.github/workflows/docs-sync-tonkic.yml) | 检查 `main` 的文档影响并上传审阅报告 |
| [PR 审阅工作流](../.github/workflows/pr-review-tonkic.yml) | 非草稿 PR 自动审阅与维护者白名单自动合并 |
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
| Secret | `AUTO_MERGE_ALLOWLIST` | 可选。逗号分隔的维护者 GitHub 用户名（如 `Tonkic`）；仅在 `.github/workflows/pr-review-tonkic.yml` 审阅通过且为同仓 PR 时允许自动合并，不对外部可见 |
| Variable | `SAVEMYLIVER_PR_MAX_REVIEWS` | 可选。单个 PR 的最大自动审阅次数；留空或设为 `auto` 时按 diff 改动行数动态分配（同仓白名单维护者：`<= 200` 行 5 次、`201–600` 行 7 次、`> 600` 行 10 次；非白名单或外部 Fork 固定为 5 次，防止灌水刷额度）；填写正整数时作为所有 PR 的固定上限 |
| 工作流固定值 | `TONKIC_API_MODEL` | `gpt-6.2-sol`。无需设置同名仓库变量；更换模型时审阅工作流差异。 |
| Variable | `TONKIC_API_BASE` | 可选。默认 `https://tonkicapi.xyz/v1`；只填写 API 根路径 |
| Variable | `SAVEMYLIVER_DOCS_SYNC_ENABLED` | 设为 `true` 才同时启用 `docs-sync-tonkic.yml` 与 `pr-review-tonkic.yml` 工作流 |

默认请求地址为 `https://tonkicapi.xyz/v1/chat/completions`。脚本发送 Bearer Token、`model`、`temperature: 0` 和 Chat Completions `messages`，并读取 `choices[0].message.content`。这依赖服务端提供 OpenAI 兼容接口；模型名、Token 权限和服务端响应格式必须通过一次 GitHub Actions 运行确认。

不要把普通 GitHub Token 或 TonKic Token 写入 `COPILOT_GITHUB_TOKEN`。当前流程不依赖 GitHub Copilot 订阅。

## 运行边界

1. `docs-sync-tonkic.yml` 仅在推送到 `main` 时触发，读取完整 `before` 与 `after` SHA。`tools/docs_sync.py` 处理新分支时优先相对默认分支计算 `merge-base`（`new_branch_merge_base`），仅在无共同祖先时回退到整棵当前树（`new_branch_full_tree`）；普通或强推使用明确的提交范围。缺少基准对象时停止，不猜测父提交。
2. 唯一的 `review` 任务只有 `contents: read` 权限，检出时不保留 Git 凭据。发送给 TonKic 的文件列表和差异排除本机制作目录与路线图记录快照，避免把撤回的内容作为删除行再次发送。
3. 审阅程序只在运行器的临时工作区尝试白名单内的建议。`tools/docs_sync.py guard` 复核范围、报告、文件和链接，并确认远端分支仍指向本次提交。建议不会写回仓库。
4. 在运行摘要中查看建议和理由。需要修订时，核实后随代码或单独提交文档，不需要处理机器人 PR。
5. 工作流不运行项目测试、不读取测试 CI 结果、不启动游戏。报告中的 `test_evidence` 固定为 `unavailable`，限制中必须明确项目测试和实机未验证。
6. PR 自动审阅工作流（[`.github/workflows/pr-review-tonkic.yml`](../.github/workflows/pr-review-tonkic.yml)）按已成功发布的 `github-actions[bot]` 历史审阅评论计数（非 API 调用次数；若评论发布失败，重跑仍会再次审阅）。当 `SAVEMYLIVER_PR_MAX_REVIEWS` 留空或为 `auto` 时，同仓 `AUTO_MERGE_ALLOWLIST` 维护者 PR 按非空 diff 变更行数动态决定上限（`<= 200` 行 5 次、`201–600` 行 7 次、`> 600` 行 10 次），非白名单或外部 Fork PR 固定为 `5` 次以防通过灌水 diff 消耗额度；若设置 `SAVEMYLIVER_PR_MAX_REVIEWS` 为正整数则统一按固定上限生效。第 1–2 轮执行全量务实审阅；第 3 轮起进入收敛模式，脚本仅从真实 `github-actions[bot]` 的上一轮审阅评论提取阻塞项作为核验上下文（忽略普通用户评论防注入），优先确认上轮阻塞项是否修复及是否存在确定性崩溃/安全越界/未加锁写路径，而将已有基础互斥保护下的低概率多进程、超时或重入边界竞态归入建议项以避免无限发散。达到上限后直接跳过 TonKic API 调用：非白名单或外部 Fork PR 未通过（或在最后一轮通过后继续推送新提交）时自动回复并关闭；若恰好在最后一轮通过且 `head` 提交未变，则保留开放供维护者人工确认；在 `AUTO_MERGE_ALLOWLIST` 内的同仓维护者 PR 仅提示一次并保留给人工决定。

云端可提出修改建议的文档为：

```text
README.md
docs/design.md
docs/evidence-memory.md
docs/agent-quickstart.md
```

守卫校验文件白名单、模式、大小、补丁大小及仓库已跟踪 Markdown 的本地链接和标题。报告状态为 `建议修改`、`无需修改` 或 `受阻`。成功时只上传 `tonkic-docs-review-<SHA>` 中的 JSON 报告，不附带文档副本。失败时查看失败步骤；若已生成报告，可从 `tonkic-docs-blocked-<SHA>` 下载。受阻报告不代表建议通过校验。

## 本地检查

在仓库根目录执行：

```powershell
python -m py_compile tools/tonkic_docs_sync.py tools/docs_sync.py
python -m pytest tests/test_docs_sync.py tests/test_pr_review.py -q
python tools/docs_sync.py links --root .
```

本地检查不能证明 TonKic API 可用、GitHub Secret 正确或 Actions 网络可达。启用后查看对应提交的运行摘要和报告，确认只有 `review` 任务。Rust 测试由 GitHub Actions 执行。日志不得输出 Token。
