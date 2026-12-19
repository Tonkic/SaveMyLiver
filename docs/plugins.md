# 管理、编辑和修复插件

一个活动包就是一个数据插件。管理器、CLI 与 MCP 共用解析器。安装只改变可用流程，不授予输入权限。运行前请按[接入指南](agent-quickstart.md)审阅本机目标和摘要。

## 安装和编辑

在“插件”页选择“导入”，可选 `.smlpack` 或原目录内的 `graph.json`。旧图的父目录名是插件 ID，依赖必须在同级目录。导入后不依赖原目录。

点击插件名，选择“查看流程”检查节点、落点、按键和依赖。“更多”中可以编辑副本、导出、回滚或卸载。修改副本后，在“设置 → 插件打包”选择根图和更高版本号另存，回到“插件 → … → 从文件更新”。不要直接改用户目录中的归档。

窗口活动会列出已登记的目标。只有一个目标时自动选中，多个目标时请核对后选择。新登记窗口后用“插件 → … → 刷新”重新加载。自动选择不授予输入权限。

在便携包目录打开 PowerShell，以下示例使用未占用的新文件名：

```powershell
.\savemyliver.exe plugin list
.\savemyliver.exe plugin export reuse reuse.smlpack
.\savemyliver.exe plugin inspect reuse.smlpack
.\savemyliver.exe plugin install reuse.smlpack
.\savemyliver.exe plugin unpack reuse work
# 编辑 work 下的图，若修改子模块，从叶节点向根更新 call.digest。
.\savemyliver.exe plugin pack work\reuse 1.1.0 revised.smlpack
.\savemyliver.exe plugin update revised.smlpack
.\savemyliver.exe plugin rollback reuse
.\savemyliver.exe plugin uninstall reuse
```

`import` 等同于 `install`。旧目录图默认版本为 `0.0.0`。同名已安装插件优先于目录图。更新要求版本递增；回滚取上一个版本。卸载移除激活和历史索引，同名目录图重新可见。用户目录 `plugins` 保留按内容摘要存放的归档。更新不修改运行中的图。

`.smlpack` 是最大 9 MiB 的 ZIP，内含 `manifest.json`（例如 `{"format":1,"id":"reuse","version":"1.1.0"}`）、`graph.json` 及 `modules/<id>/graph.json`。只接受已引用的模块和固定摘要，每个文件小于 256 KiB。没有可执行文件、路径配置、账号或输入授权。版本采用语义化版本，不带构建元数据。包内依赖独立解析，不因另一个同名插件升级而改变。

## 社区目录

在“社区目录”选择本地 `index.json` 或输入可信 HTTPS 地址，然后获取目录。随包的 `community` 是离线示例，不是已上线的商店。只在用户操作时联网，不跟随重定向。索引和包位于同一目录，每个 ID 对应一个 `<id>.smlpack`。摘要可验证内容一致，不能证明作者身份。

```powershell
.\savemyliver.exe plugin index community
.\savemyliver.exe plugin community community\index.json
# 核对上一步的 sha256 后，将其作为最后一个参数。
.\savemyliver.exe plugin fetch community\index.json reuse <sha256>
```

`index` 重新生成目录索引，供维护者使用。`fetch` 检查索引、文件摘要、ID、版本和依赖后安装或升级。不要把归档 SHA-256 当成 `event_execute` 的图摘要。

## 中断后交给慢系统

默认开启。用“设置 → 中断时交给 Agent”或 `savemyliver.exe compatibility on` 打开，`off` 关闭，不传参数查看状态。已有的明确选择优先于默认值。仅运行桌宠不会启动模型。

1. 快系统遇到未知、歧义、非预期、状态不稳、过渡超时或主动交接时，先释放输入并关闭帧流，再向调用者返回 `route: slow`、`run_id`、根图摘要、当前模块、预期节点和最近五步。用户叫停、预算耗尽、绑定变化、权限或释放异常不进入自动修复。
2. 由已连接的 Agent 调用 `event_handoff`，需要时显式请求当前画面，再用 `event_context` 查看原图和指定 `module`。GUI 单独运行时只保留交接记录，不会启动模型。不要重放已完成动作。
3. 用 `event_repair` 提交 `target`、`run_id`、原 `digest`、更高的 `version` 及 `graphs`。后者是包名到完整替换图的映射，可以只改根图。若子图变更，同步替换所有受影响的上层图和摘要。按当前画面设置安全入口，不猜测未确认的状态。
4. 候选只写入用户目录的 `local/repairs`。将返回的 `watch` 对象传给 `event_watch` 只读复验，或向 `event_context` 传 `pack` 和 `candidate` 审阅。`event_execute` 不接受候选。重新演练会更新该目标的最近一次运行记录。
5. 审阅后在本地运行 `savemyliver.exe plugin promote <候选摘要>` 切换版本。候选摘要绑定原图和修复包；如果原图已改变，请重新演练并基于当前版本修复。重新确认窗口和新图摘要，再由用户授权新的运行。兼容模式不自动安装、授权或重发输入。详见[恢复说明](evidence-memory.md)。
