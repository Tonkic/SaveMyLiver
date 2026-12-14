# Windows 发行版：独立活动包

源码、活动包和发布工具都在主仓维护，无需为活动包另建仓库。活动包 ZIP 的默认传输上限是 100 MB（100,000,000 字节）；服务平台可要求更低的上限。

发布者提供活动目录 JSON 和通过已认证发行渠道取得的该目录 SHA-256。
只给用户一个任意目录 URL 和旁边未验证的校验和，不构成信任。在把本工具接入
产品 UI 或 MCP 时，**目录路径和预期摘要由安装的可信配置给出**，不能把这些
信任参数暴露成活动请求。初版仅识别 Tonkic/SaveMyLiver 官方 GitHub Release
资产和 GitHub 的 HTTPS 资产下载 CDN，不跟随其他来源。

## 发布流程

1. 人工审核活动图、Python 微技能和素材许可，对实际活动包运行现有的离线校验。
2. 将通过审核的活动包内容按 ZIP **根目录**打包，包含 `event.yaml`、`SKILL.md`、
   图、模板及依赖资源，不用再套游戏名或活动名。保持每个版本的资产不可变。
3. 将 ZIP 作为官方版本化 Release 资产发布。在目录中登记精确版本、正式 URL、
   ZIP 大小及 SHA-256、核心版本兼容范围和与 `event.yaml` 一致的兼容性与状态。
4. 分发经过独立验证的目录摘要。目录可以独立换版，但任何后续目录必须有新的可信摘要。
   保留至少一版历史目录条目及 Release ZIP 给已安装用户回退。

维护者可用 `tools/build_activity_catalog.py` 生成有固定排序与时间戳的 ZIP、
目录和摘要（该工具不会上传）。例如：

```powershell
uv run python tools/build_activity_catalog.py --tag pack-preview-1 --min-runtime 0.1.0 --output dist/packs event_packs/hsr/example-event
```

目录字段示例（值仅作格式演示，不是已发布资产）：

```json
{
  "schema_version": 1,
  "releases": [{
    "event_id": "hsr.example-event",
    "name": "示例",
    "version": "0.1.0",
    "status": "candidate",
    "compatibility": {"resolution": [1920, 1080], "game_version": "unknown"},
    "min_runtime": "0.1.0",
    "max_runtime": null,
    "url": "https://github.com/Tonkic/SaveMyLiver/releases/download/pack-0.1.0/example.zip",
    "size": 12345,
    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
  }]
}
```

## 独立管理入口

管理模块用 Python 运行，产品可以用内置的 Python；它不依赖当前目录。

```powershell
$pin = "<通过可信渠道获取的 64 位目录 SHA-256>"
python -m savemyliver.catalog.distribution --home "$env:LOCALAPPDATA\SaveMyLiver" --catalog ".\packs.json" --catalog-sha256 $pin list --game hsr
python -m savemyliver.catalog.distribution --home "$env:LOCALAPPDATA\SaveMyLiver" --catalog ".\packs.json" --catalog-sha256 $pin install hsr.example-event --version 0.1.0
python -m savemyliver.catalog.distribution --home "$env:LOCALAPPDATA\SaveMyLiver" --catalog ".\packs.json" --catalog-sha256 $pin rollback hsr.example-event
```

- `install --offline` 仅使用已验证的缓存；也可同时用 `--archive <zip>` 导入相同的版本化包。
- `remove` 仅卸载未被修改的受管包；保留校验缓存以支持离线恢复。
- `rollback` 恢复上一版，仍需要可信目录认可该版本且本机已有完整缓存。
- 不覆盖本地草稿或用户已经改动的活动目录；失败时尽量恢复原活动，冲突时停止并报告。提交后的旧版清理
  若被中断，下次操作按事务记录续清，不会把半删的旧目录当作完整备份。旧客户端留下、无法继续校验的
  残留保留在该活动的本地受管记录下，供人工检查。
- 活动管理不打开游戏、不执行 ZIP 内代码，不会将 `draft`、`candidate` 或目录声明
  变成实机运行验收或无人值守授权。这两类验证仍由活动框架独立处理。
