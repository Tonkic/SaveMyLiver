# 发布活动包：同一份 ZIP，多条下载路径

这是维护者操作清单，不是已有附件的上线通知。[Gitee 单向镜像](../operations/gitee-mirror.md)同步 Git 引用，不会创建 Release，也不复制附件。平台自动生成的源码 ZIP 与活动 ZIP 不是同一个文件。下列构建命令只写本地目录，不上传、不创建标签。

## 构建和审查

1. 在 GitHub 主线审查活动图、微技能和素材授权，执行离线校验。确认发行标签、活动 ID、版本和运行时兼容范围。已有版本的 ZIP 不得覆盖。
2. 只构建一次。下面用仓库示例说明参数。按实际渠道选择 `--gitee` 和 `--lanzou`；两者都省略时生成原格式的 GitHub 目录。需要回退时用 `--previous <已审查目录>` 保留上一版条目及对应附件。
3. 在暂存目录确认 `event.yaml`、`SKILL.md`、活动图和资源位于 ZIP 根目录下，核对 ZIP 字节数、SHA-256、活动清单和 `catalog.json` 的原始字节摘要。不要把 `catalog.sha256` 和目录放在同一未认证下载位置当作唯一信任依据。

```powershell
uv run python tools/build_activity_catalog.py --tag pack-preview-1 --min-runtime 0.1.0 --gitee --lanzou --output dist/packs event_packs/hsr/example-event
Get-ChildItem dist/packs -File | ForEach-Object {
  [pscustomobject]@{Name=$_.Name; Bytes=$_.Length; SHA256=(Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()}
}
```

## 分发与验收

- 先取得相应的发布权限。上传同一份原始 ZIP 到 GitHub Release 和经批准的其他渠道。不要在镜像端重新压缩、改名、加密或重打包。产品上限为 100,000,000 字节，仍须满足[平台附件配额](https://help.gitee.com/repository/release/create)。
- Gitee 用同一发行标签、同名 ZIP，验证[官方附件路由](https://blog.gitee.com/2022/08/18/update/) `https://gitee.com/savemyliver/SaveMyLiver/releases/download/<tag>/<file>.zip`。部分附件需使用同仓 `/attach_files/<id>/download/<file>.zip`。若 ID 已知，单包构建可加 `--gitee-attachment-id <正整数>`；若上传后才知道，在分发前只向该条目写入数字 `gitee_attachment_id`，重新校验目录并计算目录摘要。不要重建 ZIP。
- 客户端只接受从相应官方源发起的 HTTPS 下载。Gitee 可跳转到同仓同名附件和 `foruda.gitee.com/attach_file/<数字>/<同名文件>`，后者的临时参数只在当前请求内使用。不要把临时链接写进目录、日志或文档。新路径需核实后再收窄加入允许列表；不要放行通配域名。
- 若使用蓝奏云，在正式发行说明提供经人工核对的浏览器分享入口；目录只记录 `"lanzou"` 提示，不放链接、提取码、Cookie 或账号。下载后按[离线导入](../activity-pack-distribution.md#蓝奏云或其他离线副本)验证。
- 用互相独立的空数据目录分别执行 `--source github-only`、`--source gitee-only` 和手动 `--offline --archive`，以免缓存掩盖缺失附件。检查返回的 `source`、ZIP 原始字节数及 SHA-256。若失败，不发布相应镜像声明；先改暂存目录，再重新计算和复核目录摘要。
- 所有渠道分发**完全相同**的最终 `catalog.json` 字节（编码、换行也相同）。从已认证的独立渠道发布最终 SHA-256。任何目录变动都需要新的可信摘要；旧版客户端不识别扩展字段时保留其旧目录和原摘要。摘要比对不是数字签名，也不表示微技能已通过实机验收。

本地回归：`uv run pytest tests/test_activity_distribution.py`。测试使用模拟 HTTP 回复验证源选择、重定向、失败回退、摘要和缓存，不证明官方附件已上线。
