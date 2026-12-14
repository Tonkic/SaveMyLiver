# 蓝奏云发布适配器：无凭据 PoC

这轮仅核对公开材料并验证本地契约，**尚未通过蓝奏云在线 PoC**。不接真实账号、不上传、不生成或登记真实分享链接。Ubuntu Runner 上的真实 SDK、授权、目录查询、上传、分享及匿名下载均待验。国内安装 Preview 不以这个 PoC 为前置条件。

## SDK 评估

- 首选 [funlanzou 0.1.8](https://pypi.org/project/funlanzou/0.1.8/) 的发布 wheel 与[当前 Git 源码](https://github.com/farfarfun-drive/funlanzou/tree/1c65c1a91c1977c4533c5af94dd46f610158ae41)不是同一版本。旧 wheel 没声明运行依赖，导入名为 `lanzou.api`；审计发现它关闭了 TLS 证书验证，不引入。当前 Git 源码把 GUI 设为可选，但 [传输实现](https://github.com/farfarfun-drive/funlanzou/blob/1c65c1a91c1977c4533c5af94dd46f610158ae41/src/funlanzou/api/core.py#L153-L225)同样关闭 TLS 证书验证，也未找到经平台确认的无人值守授权。其 [README](https://github.com/farfarfun-drive/funlanzou/blob/1c65c1a91c1977c4533c5af94dd46f610158ae41/README.md#L26-L29)说明密码登录已弃用，改用现有会话不能视为平台允许的服务授权。即使 headless 可导入，也不能据此批准真实账号。项目首页宣传的绕限制功能不进入本项目。
- [LanZouCloud-API](https://github.com/zaxtyson/LanZouCloud-API)仅作历史接口参考；已检查的 `lanzou-api==2.6.10` 也关闭 TLS 验证。作为参考的 [OpenList Lanzou 驱动](https://github.com/OpenListTeam/OpenList/tree/main/drivers/lanzou)与 [lanzou-upload](https://github.com/lsjapk-ui/lanzou-upload)能说明兼容思路，但不构成平台授权证明，不复制代码、不作为第三方 Action 绑定。采用任何候选前另行核对确切版本、依赖树、许可证和平台条件。
- 结论：本 PR 不固定或引入任何 SDK，也不增加应用依赖或修改核心 `uv sync`。没有符合条件的后端时，保留已经授权的维护者人工上传流程，不补用浏览器会话、代理验证码或放宽 TLS。

## 本地验证

从可信 CI 取同一份单文件离线 ZIP 及候选清单，核对 CI 带出的摘要并审查来源。不要重打包或改名，不以包内校验文本代替清单。命令不联网、不接受生产凭据：

```sh
python3 tools/release/lanzou_release_poc.py dry-run \
  --manifest /path/to/windows-x64.candidate.json \
  --artifact /path/to/SaveMyLiver-v0.1.0-preview.10-offline-x64.zip \
  --version v0.1.0-preview.10
```

`tools/release/lanzou_release_poc.py` 用自有 `Provider` 接口隔离授权、精确文件查询、上传、取分享页和匿名读回。发布前复核原 ZIP，单文件封顶 100,000,000 字节；同名成品必须独立读回并核对大小和 SHA-256 才能复用，冲突时不覆盖、不删除。上传响应不确定时不盲重试；重新查询后才决定是否重试或人工介入。仅接受 `https://savemyliver.lanzoul.com` 上的格式合法分享页；后续 live provider 还必须限制 URL 跳转、执行 TLS 验证并实现逐字节匿名读回。

`tests/test_lanzou_release_poc.py` 使用内存假后端覆盖 `probe`、上传、查找、公开读回、幂等、错误摘要、跳转来源边界、授权失败和超时后重新查询。CLI 只开放 `dry-run`；没有任何生产 SDK、登录、上传或写入清单入口。假后端不是平台联调。

## 许可通过后，在专用环境做一次真实 PoC

1. 负责人确认平台提供并允许**普通账号**使用的非交互授权机制，并批准专用测试目录、一次小 ZIP 上传及匿名分享。找不到可核验的平台许可，停在此处。不要把密码、浏览器会话或验证码发给聊天、PR 或日志。
2. 评审并固定 SDK commit/版本、完整依赖、许可证、TLS 和删除/覆盖行为；只安装到维护者工具隔离环境。记录 Ubuntu Runner 平台与版本，禁用 GUI，不加载本地浏览器。
3. 用独立受保护 Environment（例如 `sml-domestic-release`）；仅可信默认分支手动触发，限制审批。外部 PR、常规 CI、邮箱与投稿隔离流程均不得引用该 Environment 或拥有发布凭据。
4. 先 `dry-run`，再 `probe` 授权和目录镜像；仅在明确授权后上传一份无敏感内容的小 ZIP。需获得官方个性域名公开分享地址并匿名完整下载，核对大小／SHA-256。遇验证码、授权失效、域名不符或不支持，不绕过、不登记。
5. 真实 PoC 通过后，再单独实现维护者手动 `dry-run / probe / publish / verify` 工作流。发布复用 Windows CI 生成的同一份正式离线 ZIP；蓝奏云失败不影响 Gitee／GitHub 独立渠道，也不产生未经验证的清单条目。
