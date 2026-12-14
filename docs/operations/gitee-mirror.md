# Gitee 官方镜像：GitHub Actions 单向推送

GitHub 的 `Tonkic/SaveMyLiver` 是唯一主线。Gitee 的 `savemyliver/SaveMyLiver` 不接受日常开发提交。不要同时启用 Gitee 拉取镜像或双向同步。本流程仅复制 Git 引用，不复制 GitHub Release 页面、附件、议题或 PR。

## 首次配置：保持自动同步关闭

1. 在 GitHub 仓库设置创建或检查 Environment **`sml-mirror`**。Deployment branches and tags 选指定分支，**仅允许 branch `main`**，不要允许标签或开发分支。保护 GitHub `main`，尤其是工作流和镜像脚本修改应经可信维护者审核；必要时给 Environment 加审批并禁止管理员绕过。Environment 不能区分同一 `main` 上的不同工作流，因此不要在 IMAP、投稿、PR 工作流中引用它，也不要复用凭据。
2. 将实际 Gitee 令牌存为 **Environment secret `GITEE_TOKEN`**，不要建同名 Repository secret。将令牌对应的 Gitee Git HTTPS 登录用户名存为 Environment variable **`GITEE_MIRROR_USERNAME`**。不要把令牌写进 URL、命令参数、日志或聊天。最小账号/令牌权限只覆盖目标镜像的 Git 推送，不授权账号管理、投稿或邮件。
3. 在 **Repository variables** 中保持 `GITEE_MIRROR_ENABLED=false`（缺省等同关闭）。先把已审核的工作流合入 GitHub 默认分支；草稿 PR 的 workflow_dispatch 不会从默认分支出现，PR 不接触密钥。
4. 去 Actions → **Gitee one-way mirror** → Run workflow，选 `main` 和默认 `probe`。它先比对匿名与认证后对 Git HTTPS receive-pack 的响应，再对精确的 refs 做原子 dry run 并检查远端 SHA 不变。不写 Gitee，也不消耗自动开关。401/403 先核对令牌种类、登录用户名和 Git 推送权限；可访问公开仓库或调用 REST API 并不表示能用 Git HTTPS 推送。
5. `probe` 成功只能验证认证后的 Git 写端点和 dry run；不能验证 branch/tag 保护、服务端 hooks 或非空 ref 更新。**第一次真实写入**应在镜像落后且可 fast-forward 时明确批准受控同步，保持标签列表为空，只推进已审核的 `main`，并核对两个 SHA 一致。没有要推送的实际差异时不要制造测试分支或标签；不要把 no-op 当作成功写入。

## 正式同步

验收后才设置 `GITEE_MIRROR_ENABLED=true`。GitHub `main` 更新或手动选择 `sync` 时按最新版已审核的主线同步。手动 `probe` 不受开关影响。需要只做一次受控写入时，可进入维护窗口，确认没有排队的镜像任务，临时开启开关后手动运行 `sync`，完成即关回；打开期间主线推送也可触发。

如需同步发行标签，把准确标签名逐行加入经过审核的 [允许列表](../../.github/gitee-release-tags.txt)，不接受 glob。先在 GitHub 创建对应发行标签，确保它指向 `main` 历史中的提交，再通过下一次 `main` 更新或手动同步。默认没有允许的标签；移除列表项不会删除远端已有标签。

每次先比较 SHA。Gitee `main` 仅允许快进，镜像缺少 `main`、领先、分叉、同名标签不同、缺少上游标签或远端不支持原子推送，立即停止。不强推、不删引用、不自动回填缺失的主线。推送后重新查询准确的分支 SHA 和标签对象 SHA。失败时 Actions 显示失败标注和运行摘要；触发者可在 [Actions 通知](https://docs.github.com/en/subscriptions-and-notifications/how-tos/managing-github-actions-notifications)订阅仅失败通知。若需要固定的运维群接收自动失败，需要另行配置并授权通知渠道，不要复用投稿或 IMAP 凭据。

分叉时先关闭自动同步，维护者比较两边历史并决定是否经正常审核把合法改动集成回 GitHub；不要运行 `--mirror` 或 `--force`。完成审核后重新 `probe`。
