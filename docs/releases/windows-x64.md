# 准备和镜像 Windows x64 离线包

给发行维护者：打包和校验命令不发布 Release。**CI 产物不是公开下载入口。** 普通用户请看[安装说明](../../INSTALL.md)。活动包有[单独的分发流程](activity-packs.md)。

## 分清已发布版本与候选包

- **[`v0.1.0-preview.3`](https://github.com/Tonkic/SaveMyLiver/releases/tag/v0.1.0-preview.3)**：Windows [构建 49819829003](https://github.com/Tonkic/SaveMyLiver/actions/runs/49819829003)，提交 `d90ac7729af750eccd4ff797c8f077f82bd9812c`。GitHub 上的离线 ZIP（95,331,291 字节）、校验文件、安装脚本和运行 ZIP 已匿名下载并校验。
  [Gitee 同版发行页](https://gitee.com/savemyliver/SaveMyLiver/releases/tag/v0.1.0-preview.3)提供[同一离线 ZIP](https://gitee.com/savemyliver/SaveMyLiver/releases/download/v0.1.0-preview.3/SaveMyLiver-v0.1.0-preview.3-offline-x64.zip)与独立的 SHA-256。[镜像作业](https://github.com/Tonkic/SaveMyLiver/actions/runs/49838306597)已匿名回读；另在 Windows 仅允许 Gitee/官方 CDN 的下载进程中重新发现版本和完整校验，使用下载原件在隔离用户目录完成安装、Pi 接入和无输入演示。安装引导脚本另已在空缓存通过 `-Source domestic -StageOnly`。Gitee 源码清单仍在上一版，国内安装以具体标签的发行页为准。
- **历史 `v0.1.0-preview.2`（OnePrompt）**：Windows 构建 `49770448520`，提交 `90e2d7c016477ca7ccddbd0f3bd02841f76e3506`。GitHub Release 提供安装脚本、运行 ZIP、离线 ZIP（91,827,196 字节）和外层校验文件。以[官方清单](../../releases/windows-x64.json)登记的来源为准。使用主线引导脚本从 GitHub 暂存时，CDN 重定向限于本仓库 ID `1484202573`，不接受清单直接指定临时 CDN 链接。
  [Gitee 发行版](https://gitee.com/savemyliver/SaveMyLiver/releases)提供同一离线 ZIP。原始发布事件重跑后，[正式镜像作业](https://github.com/Tonkic/SaveMyLiver/actions/runs/49783546154)完成上传和匿名回读。独立下载与 CI 原件逐字节一致，空缓存 `-Source gitee -StageOnly` 验证通过。Gitee 发布提交中的清单只有 Preview 1，国内安装请按对应发行说明使用单包。
- **历史 `v0.1.0-preview.1`** 的 Gitee 单包（91,807,524 字节）和 GitHub 双附件保持不变。历史版本补发使用[固定压缩环境](domestic-publish.md)，不改变已发布文件和哈希。
- **新版本**：从通过验收的同一次 Windows 构建中取得单个离线 ZIP（工作流产物 `savemyliver-windows-x64-offline` 中的实际文件）。每个渠道都分发这个文件的原始字节。打包工具另生成 `.zip.sha256` 和 `windows-x64.candidate.json`，供复核，不代表任何渠道已上线。Actions 下载时套的外层归档、源码压缩包都不能作为离线 ZIP 分发。
- 不要根据两份内层文件的哈希推算外层 ZIP 的哈希。即使安装器、运行包和版本相同，重新压缩或修改说明也可能改变外层字节。只有取得**要分发的那个 ZIP** 并独立验证后，才能登记它。

## 从 CI 取得新版本候选

1. 在已审阅的主线提交上手动运行 [Windows product preview](../../.github/workflows/windows-product.yml)。用 `offline_version` 填入新的准确发行标签，格式为 `vX.Y.Z` 或 `vX.Y.Z-preview.N`。数字版本必须与运行包版本相同，不能重用正式清单已登记的版本。PR 或留空时按运行编号生成预览候选，不创建 Git 标签。
2. 核对构建提交，检查全新 Windows 用户环境中禁用 GitHub、API 和 CDN 后的安装、诊断和模拟演示测试。工作流失败时不要分发。
3. 取得 `savemyliver-windows-x64-offline`，取出其中的离线 ZIP、外部摘要和候选清单。若版本或提交与发行计划不一致，请重新走获准的构建流程，不要改名冒充。版本正确则直接按下文审阅单包，跳过本机演练。

## 核对旧版原件

从 [GitHub 正式发布的预览页](https://github.com/Tonkic/SaveMyLiver/releases/tag/v0.1.0-preview.1)下载四个 **Assets** 原件。`v0.1.0-preview.1` 是预览版，不是稳定版。核对标签指向 `84ac85af3101eef41b1ed5597012d0a0df31d355`，与 ZIP 内 `bundle-manifest.json` 的 `source_revision` 一致。不要从主线重建、解压后重打包、改名、转换换行或替换已发布的预览附件。仓库中的同名 PS1 可能因换行而有不同的哈希；网页自动生成的 Source code 也不是发行包。

| 上游文件 | 字节数 | SHA-256 |
| --- | ---: | --- |
| `Install-SaveMyLiver.ps1` | 13165 | `9b0c97922f356d89fcc46f01767e093247ccc96f2a3aba6c3a1d44a9741bcd7c` |
| `SaveMyLiver-0.1.0-84ac85af3101-windows-x64.zip` | 92444822 | `3550cb3d421c4f8bf7d904bbfe62bdf94363343c6a051345fa5b3f633286ea4b` |
| `SaveMyLiver-0.1.0-84ac85af3101-windows-x64.zip.sha256` | 114 | `e65d4b433cde2f6546b6c39b5b242ab68b30846daffe2edd23a5757e35e7a58c` |
| `SHA256SUMS.txt` | 203 | `1c7ad04eb1777f989f3f50de7957be625a1a09f2b415fe05d705a28bcd73e6ee` |

保留四件原件，安装时只需要前两件。引导脚本和清单另取自同一份审阅过的仓库提交，不追加到旧版 Release。SHA-256 用于与独立可信的摘要比对，不是数字签名。

## 本机演练打包

在审阅过的仓库根目录使用 PowerShell 和 Python 3.11 或更高版本。以下例子将旧版上游原件放在 `stage\upstream`，只生成本地测试候选。对照上表逐项核实大小和 SHA-256；不符时停止。

```powershell
$files = '.\stage\upstream'
Get-ChildItem -LiteralPath $files -File | ForEach-Object {
    [pscustomobject]@{Name=$_.Name; Bytes=$_.Length; SHA256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()}
} | Format-List
$setup = @{
    ManifestPath = '.\releases\windows-x64.json'
    Version = 'v0.1.0-preview.1'
    StageOnly = $true
}
.\tools\Install-SaveMyLiver-FromManifest.ps1 @setup -Source offline -Directory $files
```

`--expected-manifest` 要求提交、安装器和运行包都匹配指定版本。输出目录不能已有同名产物。不要拿演练结果替换旧版或已分发的文件。

```powershell
uv run --no-project --managed-python --python 3.14.4 python -I tools/release/build_windows_offline.py --runtime .\stage\upstream\SaveMyLiver-0.1.0-84ac85af3101-windows-x64.zip --installer .\stage\upstream\Install-SaveMyLiver.ps1 --version v0.1.0-preview.1 --commit 84ac85af3101eef41b1ed5597012d0a0df31d355 --output-dir .\stage\offline --expected-manifest releases/windows-x64.json
if ($LASTEXITCODE -ne 0) { throw 'Offline package build failed' }
$setup.ManifestPath = '.\stage\offline\windows-x64.candidate.json'
$package = '.\stage\offline\SaveMyLiver-v0.1.0-preview.1-offline-x64.zip'
(Get-Item -LiteralPath $package).Length
Get-FileHash -LiteralPath $package -Algorithm SHA256
.\tools\Install-SaveMyLiver-FromManifest.ps1 @setup -Source offline -OfflinePackage $package
```

为新版本打包时使用实际的 `vX.Y.Z` 或 `vX.Y.Z-preview.N` 标签、完整 40 位提交、[对应构建](../../tools/release/README.md)的安装器和运行包。尚无可信条目时省略 `--expected-manifest`，改由独立审阅核对构建来源、版本、提交和各文件摘要。已有 CI 候选的版本不再重新打包。

## 审阅单包与清单

1. 核对 `SaveMyLiver-<版本>-offline-x64.zip` 的名称、字节数和 SHA-256 与候选条目的 `offline_package.filename`、`size`、`sha256` 及外部校验文件一致。读取原始字节，不对文本进行换行转换。
2. 外层根目录应只有 `Install-SaveMyLiver.ps1`、原封不动的 Windows 运行 ZIP、`SHA256SUMS.txt` 和 `INSTALL.zh-CN.txt`。复核安装器和内层 ZIP 的名称、长度、摘要及 `bundle-manifest.json` 中的平台和提交。不得把凭据、临时链接或用户配置打进去。
3. 用上面的 `-StageOnly` 离线核验，替换成新版本和实际的候选清单、单包路径。检查 `version`、`source`、`installer_path` 与 `bundle_path`。在隔离的 Windows x64 环境做完整离线安装、诊断和无输入演示，确认 `mode: simulation`、`input_sent: false`、`status: succeeded`。仅暂存或单元测试不算安装验收。

## 通过 GitHub Actions 分发到 Gitee

1. **先取得发布授权。** 使用[负责人发布后的自动分发](domestic-publish.md)。[Git 单向镜像](../operations/gitee-mirror.md)只同步发布提交和标签，后续 `distribute` 作业负责发行版与附件。标签缺失、提交不同或无授权时停止，不临时改用主线头部。
2. 检查[官方发行版限制](https://help.gitee.com/repository/release/create)。普通仓库单附件上限 100M，仓库与发行附件总计 1G；本项目打包工具的内外两份 ZIP 各自上限为 100,000,000 字节。以实际可用配额和允许的扩展名为准。如不接受原文件，保留 `null`，不拆包、不改后缀、不重压。
3. 核对发布事件派发的 **Gitee one-way mirror** 运行。确认 `mirror` 和 `distribute` 都成功，且任务摘要的 `anonymous_verified` 为 `true`。超时先核对[发行版](https://gitee.com/savemyliver/SaveMyLiver/releases)和在途任务，再按[镜像手册](../operations/gitee-mirror.md)恢复原工作流。不从本机补传或覆盖已有文件。
4. 在未登录、无 Cookie 的环境中完整下载附件，不只检查响应头。要求精确的文件名、长度和摘要；若返回登录页、匿名 401、错误内容、证书错误或异常跳转，停止登记。不要保存临时 CDN 地址、令牌、提取码或私有链接。

## 验证下载路径后再合入

在本地候选清单中只填写已获准且已匿名复核的来源。单包的两个下载源共享同一个 `offline_package`，不允许各自声明不同的哈希。

| 字段 | 允许的用途 |
| --- | --- |
| `sources.gitee.offline` | 同仓 HTTPS `/releases/download/<版本>/<文件名>` 或 `/attach_files/<数字>/download/<文件名>`。 |
| `sources.github.offline` | 仅显式选择 GitHub 时使用同一正式发行附件。不得使用 Actions 链接。 |
| `sources.lanzou.page` | 授权的浏览器分享页，人工确认下载的是同一份 ZIP。仅允许 HTTPS `lanzou.com`、`lanzoui.com`、`lanzoux.com` 或其受支持子域，以及官方的 `savemyliver.lanzoul.com`（不接受其他 `lanzoul.com` 域名或子域）。不写入端口、查询、片段、提取码或凭据。 |

旧版双文件条目继续使用 `installer`、`bundle`，不要伪造 `offline` 地址。缺少任何渠道时，该渠道保留 `null`。

在仓库根目录用实际的 `$setup.ManifestPath`、`$setup.Version` 和 `$setup.StageOnly = $true` 测试。禁用 GitHub 访问，使用新的空下载目录和缓存，防止误把已有文件当成镜像验证成功：

```powershell
.\tools\Install-SaveMyLiver-FromManifest.ps1 @setup -Source domestic -DownloadDirectory .\stage\empty -CacheDirectory .\stage\cache -Directory .\stage\mirror
```

- Gitee 验收必须得到 `source: gitee` 和正确版本。再分别用隔离目录测试显式 `-Source github` 与 `-Source offline`。对中断下载，确认续传或从头下载后仍检查完整摘要。遇到 TLS、来源或校验错误必须停止。
- 若已批准蓝奏云，在 Gitee 不可用且本地缺文件时确认返回 `manual_download_required`。浏览器按原名保存后，执行 `-Source offline -DownloadDirectory` 配合实际路径再次验证。无需第三方解析服务。
- 所有声明的路径通过后，才将已审阅的版本条目合入[正式清单](../../releases/windows-x64.json)，保留旧条目。同步更新 [INSTALL.md](../../INSTALL.md) 和 [README](../../README.md) 的实际来源状态。仅本机构建、模拟请求或登录态下的下载均不能证明公开镜像可用。

Windows 构建支持 PATH 中有多个 uv 或 cargo：使用按 PATH 顺序找到的第一个可执行文件，避免将多个路径拼成一条命令。发布环境仍应固定审核过的工具版本。
