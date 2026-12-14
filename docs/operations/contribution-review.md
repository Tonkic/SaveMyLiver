# 在本机审阅贡献和准备草稿 PR

审阅器只在维护者机器上使用。它与提交通道共用隔离区记录锁，但不启动 HTTP 服务、不读取 GitHub 凭据、不运行上传的 Python，也不提交、推送或发布。隔离区应只有服务账户和获授权的审阅者可以访问，不要把它放在仓库或共享目录。

## 核对并记录决定

在受信任的维护者源码工作区运行以下命令，使用提交通道配置的隔离区作为 `--root`：

```sh
uv run --locked python -m savemyliver.contributions.maintainer --root "$QUARANTINE" list --status pending
uv run --locked python -m savemyliver.contributions.maintainer --root "$QUARANTINE" get "$ID"
uv run --locked python -m savemyliver.contributions.maintainer --root "$QUARANTINE" inspect "$ID"
```

列表只包含提交 ID、归档摘要、状态、时间和经过限制的元数据。不显示查询令牌或其哈希，也不显示提交者的说明或图片。显式 `inspect` 重新核验归档，只输出私有的投稿说明及兼容性信息；不得把其输出转发或复制进公开 PR。用仅供内部使用的归档查看器读取隔离区的 `archives/<提交 ID>.zip`，确认 SHA-256 与命令返回的 `digest` 相同。把源码作为文本阅读；不要启动其中的脚本、安装依赖或解析其内容为命令。分别核对许可证和来源、输入/结束条件、事件与内容一致性、代码副作用及图片上的可见隐私。自动上传校验和作者的脱敏声明均不能替代人工审阅。

```sh
uv run --locked python -m savemyliver.contributions.maintainer --root "$QUARANTINE" \
  review "$ID" --digest "$REVIEWED_SHA256" --decision approved --reason reviewed
```

每个提交只能从 `pending` 转到下列一个状态。需要修改的贡献必须作为新的提交送审。勿在公开原因里写入私有注释；工具只接受固定原因码。

| 决定 | 可用原因码 | 后续 |
| --- | --- | --- |
| `approved` | `reviewed` | 同一归档重新校验通过后，可导出活动包供草稿 PR 审阅；反馈类没有可导出的包。 |
| `needs_changes` | `compatibility`、`evidence`、`privacy`、`structure` | 等待新的修订提交。 |
| `rejected` | `duplicate`、`out_of_scope`、`safety` | 不导出到仓库。 |

## 准备隔离的草稿改动

```sh
uv run --locked python -m savemyliver.contributions.maintainer --root "$QUARANTINE" \
  export-draft "$ID" --output "$DRAFT_DIR"
```

输出路径必须是隔离区外尚不存在的目录，父目录由维护者控制。导出会重新验证实际归档的大小、摘要和内容；只有成功后才会生成 `EXPORT.json`。其中列出唯一允许纳入 PR 的活动目录和文件哈希。根 `submission.json` 及 `evidence/` 不导出；包内 `fixtures/` 默认省略。只在人工核对每张已脱敏的夹具后，才可显式加 `--include-fixtures`，并导出到另一个新目录。

设置 `$TRUSTED_BASE` 为已核对的基线提交，`$REVIEW_WORKTREE` 为新工作树路径，`$REVIEW_BRANCH` 为新分支。以下只使用本地 Git；以实际 `EXPORT.json` 中的 `pack_path` 作为 `$PACK_PATH`。只复制目录下列在 `files` 内且哈希匹配的文件，**不要复制整个导出目录**。如果基线已有同名活动包，不要覆盖或删除；逐文件对照，将经过人工确认的改动复制到单独工作树。

```sh
git worktree add -b "$REVIEW_BRANCH" "$REVIEW_WORKTREE" "$TRUSTED_BASE"
git -C "$REVIEW_WORKTREE" status --short
# 在该新工作树下复制或人工合并唯一已审阅的 "$PACK_PATH"。
git -C "$REVIEW_WORKTREE" add -- "$PACK_PATH"
git -C "$REVIEW_WORKTREE" diff --cached --check
git -C "$REVIEW_WORKTREE" diff --cached --name-only
git -C "$REVIEW_WORKTREE" diff --cached
```

如果任何路径不在这个活动目录内，停止提交。尤其不要添加 `EXPORT.json`、隔离区记录、二进制归档、投稿查询凭据或原始图片。维护者完成审阅后，可用独立 GitHub 身份在 GitHub 创建草稿 PR，并选中审阅分支和正确的目标仓库；或在已确认推送范围后手动执行以下命令。推送前检查会触发的工作流；草稿也可能触发 CI。不要在审阅过程中运行投稿内的 Python。

```sh
git -C "$REVIEW_WORKTREE" commit -m "Review contribution: $PACK_PATH"
git -C "$REVIEW_WORKTREE" push "$REVIEW_REMOTE" "HEAD:refs/heads/$REVIEW_BRANCH"
gh pr create --draft --repo "$TARGET_REPOSITORY" --base "$TARGET_BRANCH" \
  --head "$PR_HEAD" --title "Review contribution: $PACK_PATH" --body-file "$DRAFT_DIR/DRAFT-PR.md"
```

`$PR_HEAD` 为同库审阅分支名，或 fork 的 `登录名:审阅分支`。核对生成的 PR URL、草稿状态和改动范围。草稿 PR 不是发布，离线校验不等于 Windows 实机验收。不要在隔离服务中保存或使用维护者的 GitHub 凭据。

## 验证

在包含隔离服务和校验器的源码工作区运行 `uv run --locked pytest -q tests/test_contribution_maintainer.py`。测试只使用本机临时目录和模拟归档，不访问 GitHub，也不运行投稿代码。
