# Gitee 官方源码镜像

GitHub 的 `Tonkic/SaveMyLiver` 是唯一主线。Gitee 的 `savemyliver/SaveMyLiver` 跟随正式对外发布，不跟随日常开发。Git 镜像步骤只负责源码。成功后另一个作业按已审核的 Windows 计划分发附件，不联系蓝奏云。

## 一次性配置

1. GitHub Environment **`sml-mirror`** 只允许分支 `main`，不允许标签、开发分支或 PR；将已授权的 Git HTTPS 与发行版 API 共用凭据存成 GitHub Actions Secret **`GITEE_TOKEN`**，Gitee 用户名存成 Environment variable **`GITEE_MIRROR_USERNAME`**。镜像和附件发布均引用该密钥，限制为目标仓库所需权限；不写入代码、日志或 URL。`sml-gitee-release` 同样限制为主线。
2. 迁移期间保持 **`GITEE_MIRROR_ENABLED=false`**。新的“发布事件→主线镜像”两个工作流均合并后，先从 Actions 手动运行 **Gitee one-way mirror → main → probe**。三方 SHA 检查和 Git HTTPS 推送均为 dry run，不修改 Gitee；不能由此证明远端写权限。
3. 确认旧的 `main` 推送触发器已移除、旧运行已经结束，才设 **`GITEE_MIRROR_ENABLED=true`**。之后保持开启即可。关闭仍可作为应急停机；不影响只读 probe。

## 发布与故障恢复

- 只有仓库负责人 **Tonkic** 用自己的 GitHub 账号创建并发布非草稿 Release 才会自动同步。支持 `vX.Y.Z` 和明确发布的 `vX.Y.Z-preview.N`。单独打标签、改版本字段、推提交或合 PR，不触发镜像；不接受 `dev` 版。开发版如需本地标识可用 `1.0.0.dev1`，不因此修改仓库版本、提交或推送。
- 在含有新镜像工作流的已审核 `main` 提交上打版本标签，标签的基础版本须匹配该提交的 `pyproject.toml`。发布事件只派发标签与 SHA，不使用 Gitee 凭据。受保护的主线工作流再独立查询已公开的 GitHub Release、核对发布者、标签、SHA、版本及主线祖先关系。
- 镜像只把 Gitee `main` 快进到本次发布的**确切提交**，一并同步本次标签，不把 GitHub 上较新的未发布提交带过去。不强推，不删除，不覆盖分叉历史。镜像领先、分叉、缺失、标签变更或推送拒绝时停止并报告。写入后再次读回分支和标签 SHA。
- 官方 Gitee Git HTTPS 推送用 8 MiB 缓冲，避免小型发行增量跨过 1 MiB 默认值时改发分块请求；这不改变附件上传限制。推送最多等待 420 秒，读取远端引用最多等 45 秒。超时时只回读经审核的分支与标签；二者完整匹配才继续分发，否则停止。日志区分 Git 超时、启动失败和非零退出，只记录安全的阶段、退出码或耗时，不输出 Git 的原始回包。
- 如果这次发布的同步失败，Tonkic 可手动运行 **Gitee one-way mirror → main → sync**，填写已发布的标签和原发布提交完整 SHA。此入口不能发布新版本或同步未发布的主线。历史[标签清单](../../.github/gitee-release-tags.txt)用于只读探测与附件发布旧流程，不自动同步其中的历史标签。不要用 `--mirror` 或 `--force` 修复分叉。
- 启用 `SML_GITEE_RELEASE_ENABLED` 后，仅 `sync` 成功且负责人发布的版本匹配审核计划时，才会[自动分发附件](../releases/domestic-publish.md)。`probe` 不分发。
- 使用新版主线工作流恢复分发时，先确认上次任务已结束，检查发行版是否已有同名附件。重跑该版本原始的 **Queue Gitee mirror on owner release** 运行，再查看它新派发的 **Gitee one-way mirror**。前者成功只表示已排队；后者的 `distribute` 必须完成匿名回读，才能认定附件已发布。已有同名附件只校验，不覆盖。
