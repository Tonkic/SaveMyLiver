# Windows 正式发行与国内分发

[分发工作流](../../.github/workflows/domestic-release.yml)只处理 `main` 上的[发布计划](../../.github/domestic-release.json)。普通 PR、推送标签和普通主线提交不会创建 Release。负责人发布 GitHub Release 后，源码镜像成功才会自动分发已审核的 Windows 包。单独构建不会创建发行版。

## 批准一个版本

1. 新正式版 `vX.Y.Z` 或预览版 `vX.Y.Z-preview.N`：从本仓库 `main` 手动运行 [Windows 构建](../../.github/workflows/windows-product.yml)，指定 `offline_version`，等待成功。在 GitHub 创建指向该构建提交的受保护标签。用构建原件和[离线包指南](windows-x64.md)复核版本、文件名、大小、内外 SHA-256 和首次安装。不要用 PR 产物。
2. 在同一个审核 PR 中将安装器和内层 ZIP 的元数据登记到[版本清单](../../releases/windows-x64.json)，并更新计划的 `version`、40 位 `commit`、外层 ZIP 的 `sha256` 和数字 `run_id`（Windows 构建运行编号，不是 artifact ID）。同时登记 `offline_package`。预览版必须列入精确标签列表。未核验的国内来源保持 null。在 CI 产物过期前完成发布。正式版镜像从计划取精确标签，无需逐版追加白名单。
3. 已有 GitHub Release 的国内补发：省略 `run_id`，直接复用该版安装器和运行包。预览版仅支持 `vX.Y.Z-preview.N`，还必须逐行写入[精确标签列表](../../.github/gitee-release-tags.txt)。不支持通配符。
4. 首次启用时关闭自动开关。合入后先手动运行 **Domestic Windows distribution → dry-run**。Windows 校验标签、主线祖先、来源及摘要。带 `run_id` 时直接复用 `savemyliver-windows-x64-offline`，不重压。历史原件补发固定使用 uv 0.11.7 管理的 Windows Python 3.14.4（zlib-ng）；系统 Python 的压缩库可能产生不同字节。摘要不一致时停止，不能用失败日志覆盖计划。各任务消费本次相同的 `checked-windows-*` 内容，不发布 CI 的外层容器。

## 开关及权限

每个 Environment 限定受保护的 `main`，初期加维护者审批。发布凭据放入对应环境，不提供给 PR、邮件或活动投稿。以下仓库变量缺省关闭，仅 `true` 启用。

- `SML_DOMESTIC_AUTO`：合入修改计划的提交时自动执行。手动 `both` 同样允许正式版创建 GitHub Release。不要在未授权时启用。

### 负责人发版后自动分发

保持 `GITEE_MIRROR_ENABLED` 和 `SML_GITEE_RELEASE_ENABLED` 为 `true`。这条路径不需要 `SML_DOMESTIC_AUTO`、`SML_GITHUB_RELEASE_ENABLED` 或蓝奏云。不要同时触发两条写入流程。使用同一个 GitHub Actions Secret `GITEE_TOKEN`，只将它传入镜像和 Gitee 写入步骤，仓库不保存明文。

确认计划已在 `main`、标签指向构建提交且 Windows CI 仍可下载。负责人在 GitHub 公开发布对应版本，预览版须勾选预发布。附件包含 CI 原件：`Install-SaveMyLiver.ps1`、运行 ZIP、离线 ZIP 和离线 ZIP 的 `.sha256`。镜像工作流的 `distribute` 作业会核对标签、负责人、计划、CI 运行和这四个附件，再向 Gitee 上传完全相同的离线 ZIP 并匿名回读。缺件、摘要不同或 CI 过期会中止，不回退到本机包。失败时按[镜像手册](../operations/gitee-mirror.md)核对并重试原版本。已有同名文件不覆盖。发行清单和安装说明另行核验后更新，Gitee 源码始终停在该次发布的精确提交。

在 `distribute` 日志中查看传输阶段。GitHub 托管的临时执行机优先使用 BBR，不可用时保留系统默认值。`sending` 表示已交给本地连接的 ZIP 字节数，不代表 Gitee 已保存。`waiting` 表示请求已发完，正在等待响应。只有匿名下载显示 `verified`、大小和 SHA-256 均匹配，才能登记下载源。

离线 ZIP 用一个固定长度的请求分段发送，不拆分附件。发送期间每个数据块完成后检查 30 分钟预算，单次网络操作超时为 90 秒，整个镜像分发作业最多运行 55 分钟。上传超时或连接中断时，先回查同一发行版，已有唯一同名附件才继续匿名下载和摘要验证。无法确认时不自动重发。核实远端确实缺件后，只重跑失败的分发作业；如果需要使用更新后的发布脚本，可以重跑原始 **Queue Gitee mirror on owner release** 任务，让它按原标签和提交派发最新 `main` 上的 `sync`。不要同时启动两次分发、移动标签或重新构建。

### 独立分发工作流

- `SML_GITHUB_RELEASE_ENABLED`：仅带 `run_id` 的正式版需要。`sml-github-release` 任务使用 `contents: write`，先校验 CI 身份，创建时要求标签已存在。已有版本只回读安装脚本、运行包、离线包及摘要文件，不覆盖。缺件、草稿或内容不一致需人工检查。单渠道重试 `gitee`/`lanzou` 只回读 GitHub，不创建。带 `run_id` 的计划在 GitHub 步骤未通过时禁止国内写入。
- `GITEE_MIRROR_ENABLED`：按[镜像手册](../operations/gitee-mirror.md)完成只读探测后常开，仅由负责人发布新版本触发源码快进。独立于附件发布。
- `SML_GITEE_RELEASE_ENABLED`：`sml-gitee-release` 使用 `GITEE_TOKEN`。确认远端同名标签后上传；`verify` 仅匿名验证，不接收令牌。预览版不允许 CI 创建 GitHub Release。
- `SML_LANZOU_ENABLED`：`sml-lanzou` 配置 `SML_LANZOU_YLOGIN` 和 `SML_LANZOU_PHPDISK_INFO` 两个专用会话值。托管 Ubuntu 在临时环境按哈希安装浏览器驱动，只在上传步骤注入 Cookie。失效或触发平台验证时人工更新，不保存账号密码、浏览器目录、截图或提取码。根目录需有可识别的已有条目，分页无法读完时停止。同名不重复上传；上传后重新进入列表，只有唯一同名才读取分享框。带密码或格式不符时不登记。该流程不是官方 API，平台不允许时改为人工上传同一个包。

本机备用：维护者单独安装 Playwright 和 Chromium，在仓库外设置绝对路径 `SML_LANZOU_PROFILE`，末级目录必须是 `sml-lanzou-profile`。使用 `python -I tools/release/domestic_publish.py login` 本人登录；经授权后执行 `python -I tools/release/domestic_publish.py lanzou --folder <已核验目录>`。不要在主程序中安装维护工具。

## 验收与停止

任务跳过不等于通过。蓝奏云出现文件或链接不证明匿名可用，必须在无登录环境完整下载并核对字节数和 SHA-256。`delivery.json` 和任务摘要仅作审核线索。单独提交 PR 更新 `offline_package`、实际通过的 `sources.gitee.offline`、`sources.lanzou.page` 以及 README 和 INSTALL。关闭开关只停止后续发布，不删除历史附件或回滚标签。
