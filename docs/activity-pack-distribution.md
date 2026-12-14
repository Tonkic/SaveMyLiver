# Windows 发行版：独立活动包

源码、活动包和发布工具都在主仓维护，无需为活动包另建仓库。活动包 ZIP 的默认传输上限是 100 MB（100,000,000 字节）；服务平台可要求更低的上限。

发布者提供活动目录 JSON 和通过已认证发行渠道取得的该目录 SHA-256。
只给用户一个任意目录 URL 和旁边未验证的校验和，不构成信任。在把本工具接入
产品 UI 或 MCP 时，**目录路径和预期摘要由安装的可信配置给出**，不能把这些
信任参数暴露成活动请求。**SHA-256 比对只验证字节是否一致，不是数字签名。**
维护者请参阅[多渠道发布清单](releases/activity-packs.md)。

## 选择下载源

先从可信发行说明取得 `catalog.json` 及独立渠道提供的目录摘要。安装时只需指定活动 ID、版本和可选的下载策略；不要向 AI 提供令牌、提取码或任意下载地址。

| `install --source` | 需要联网时的行为 |
|---|---|
| `auto`（默认） | 先 GitHub；目录授权了 Gitee 才可回退到 Gitee |
| `gitee-first` | 优先官方 Gitee；未声明或暂不可用时允许 GitHub |
| `gitee-only` | 只用官方 Gitee，**不访问 GitHub**。未声明此镜像则停止 |
| `github-only` | 只用官方 GitHub |

旧目录没有 `mirrors`，仍只用 GitHub。新目录的 `mirrors` 可包含 `gitee`、`lanzou`；只有前者参与自动下载。镜像共享同一 ZIP 大小和摘要，不能分别指定不同内容。网络超时、连接失败、HTTP 404、408、429 或 5xx 可切换到下一获准源。TLS 失败、越界跳转、字节数或 SHA-256 不符立即停止，不降低校验要求。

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
    "mirrors": ["gitee", "lanzou"],
    "size": 12345,
    "sha256": "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
  }]
}
```

## 独立管理入口

安装版按[Windows 预览版说明](windows-desktop.md#验证演示与运行状态)取得 `$python`；源码环境可用已安装项目的 Python。下例以 PowerShell 和示例 ID 说明，不代表已经发布。

```powershell
$pin = "<通过独立可信渠道获取的 64 位目录 SHA-256>"
$pack = @("-m", "savemyliver.catalog.distribution", "--home", "$env:LOCALAPPDATA\SaveMyLiver", "--catalog", ".\catalog.json", "--catalog-sha256", $pin)
& $python @pack list --game hsr
& $python @pack install hsr.example-event --version 0.1.0 --source gitee-only
```

`list` 的 `download_sources` 为允许的网络源；`filename`、`size` 和 `sha256` 用于核对文件。`install` 返回实际采用的 `source`（`github`、`gitee`、`archive`、`cache` 或 `installed`）及不可用的源 `unavailable`。源偏好只约束联网请求。已安装且未改动的同一包不必重装；指定 `--archive` 时仍校验提供的文件。没有显式文件时，先检查本地缓存；缓存损坏请重新提供可信 ZIP。

### 蓝奏云或其他离线副本

若 `list` 显示 `manual_download: "lanzou"`，从官方发行说明找到该版本的蓝奏云分享入口。请本人在浏览器完成页面提示并将原始 ZIP 保存到本机，不解压、不运行。工具不访问分享页、不解析直链、不接收或保存提取码。用上述同一份可信目录、摘要和明确的版本执行：

```powershell
& $python @pack install hsr.example-event --version 0.1.0 --offline --archive ".\hsr.example-event-0.1.0.zip"
```

这条命令不会联网。文件不符时停止，已有安装不会被替换。没有 `--archive` 的 `--offline` 只用本机缓存。离线副本和网络包使用相同校验。

## 卸载与回退

```powershell
& $python @pack rollback hsr.example-event
```

- `remove` 仅卸载未被修改的受管包；保留校验缓存以支持离线恢复。
- `rollback` 恢复上一版，仍需要可信目录认可该版本且本机已有完整缓存。
- 不覆盖本地草稿或用户已经改动的活动目录；失败时尽量恢复原活动，冲突时停止并报告。提交后的旧版清理
  若被中断，下次操作按事务记录续清，不会把半删的旧目录当作完整备份。旧客户端留下、无法继续校验的
  残留保留在该活动的本地受管记录下，供人工检查。
- 活动管理不打开游戏、不执行 ZIP 内代码，不会将 `draft`、`candidate` 或目录声明
  变成实机运行验收或无人值守授权。这两类验证仍由活动框架独立处理。
