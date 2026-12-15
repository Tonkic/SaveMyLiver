# 不用 GitHub 账户投稿

让自己的本机 AI 整理活动卡点、新活动或已有活动的修复。**先审阅，再发送。** 普通用户使用随发行版分发的 Python 入口和 `savemyliver-contribute` Skill，不需要安装开发工具、克隆仓库或登录 GitHub/Gitee。开发者仍可选 Fork 或 PR。

> 默认入口是[官方邮箱投稿](contribution-email.md)。下文的 HTTP 网关是可选的本机验证或自托管方式；没有已上线的官方网关域名。不要把本地测试地址分发给普通用户。

## 预览与用户授权

1. 在独立暂存目录编写 `submission.json`。记录 `schema_version: 1`、类别 `blocker_feedback` / `activity_fix` / `new_activity`、活动 ID 和摘要；可选记录已核对的游戏版本、分辨率和兼容说明。只报告实际验收的范围。
2. 卡点反馈只附经选择的证据。修复和新活动附 `pack/`，使用现有活动包格式。图片放进允许的模板、夹具或证据位置，人工确认画面已遮住玩家身份、UID、通知和聊天内容，再声明证据已脱敏。不要附原始日志、私有配置、账户或凭据。程序可拒绝明显痕迹和图片元数据，但不能证明像素中不存在敏感信息。
3. 用 `python -m savemyliver.contributions.client preview` 打包并查看文件、摘要及 SHA-256。这里的 `python` 可以是发行 ZIP 内的 `runtime/python.exe`；命令不调用 Git。具体参数以 `--help` 为准。
4. 把实际要发的内容和官方目标地址给用户确认，HTTP 模式下用 `client submit` 传已获准预览的确认码和本地收据位置。修改后重新预览。不能把「整理」理解为「同意发送」；只有明确授权才上传。远端仅接受 HTTPS，测试例外仅限 HTTP 回环。
5. 保存私密收据，用 `client status` 查看结果。收据里的随机查状态凭据，不要发在聊天、工单或 PR 中。上传超时后用**同一份包和收据**重试，保持幂等。

活动包、投稿 ZIP 和应用侧邮件附件的默认传输上限都是 **100 MB（100,000,000 字节）**。反向代理、网关或邮件平台可使用更低上限；拆分前检查是否符合平台规则。服务端还独立限制解包文件数和解包体积。

## 在本机运行真实 HTTP

在可运行 SaveMyLiver 的环境中启动网关。不必同时运行游戏、Yomori 或桌面伴侣。

```sh
python -m savemyliver.contributions.gateway --root /absolute/path/to/private-quarantine --host 127.0.0.1 --port 8780
```

客户端暂用 `http://127.0.0.1:8780`。写入隔离目录后，网关返回投稿编号；状态查询必须提供该投稿自己的随机凭据。网关只验证/保留档案，**不导入到活动安装目录，不执行上传的 Python，也不持有 GitHub 写权限**。存储配额是接收上限，不等于自动归档或永久保留承诺。

以下是可复现的本地操作，适合验证从玩家到维护者的完整链路：

```sh
python -m savemyliver.contributions.client preview "$PWD/staging" --output "$PWD/reviewed.zip" --endpoint http://127.0.0.1:8780
# 把结果和目标地址展示给用户，等待明确同意后：
python -m savemyliver.contributions.client submit "$PWD/reviewed.zip" --endpoint http://127.0.0.1:8780 --confirm-consent '<获批预览中的 consent.consent_code>' --receipt "$HOME/sml-private/receipt.json"
python -m savemyliver.contributions.client status --endpoint http://127.0.0.1:8780 --receipt "$HOME/sml-private/receipt.json"
```

暂存目录的最小卡点示例：

```json
{"schema_version":1,"kind":"blocker_feedback","activity_id":null,"summary":"切换窗口后活动识别停止。"}
```

## 自托管部署与维护者审核

- 在一台受控主机安装同一仓库发行的 Python 核心，使用独立的非管理员服务账户与私有存储目录。可按 [systemd 模板](../../deploy/contribution-gateway/savemyliver-gateway.service)配置。不要把网关安装到客户端游戏目录。
- 仅在回环监听 HTTP，由 HTTPS 反向代理暴露需要的 API 路径；部署时设好代理和后端超时、请求体限制、连接限制、磁盘及上传配额、真实客户地址限流。可参考 [Nginx 片段](../../deploy/contribution-gateway/nginx-example.conf)及[网关参数](contribution-gateway.md)。网关不信任客户端自报的转发地址；代理之后网关限额也保护整个入口。令牌、请求正文和隔离档案不进入访问日志。
- 维护者在服务器上用独立的本地审核命令 `python -m savemyliver.contributions.maintainer --help` 查看、标记需修改、拒绝或批准。维护操作不暴露在公网 API 上。只使用确认能公开给投稿人的处置说明。
- 将通过审核的活动包导出到新目录，在维护者审查后的 Git 工作区运行仓库检查，按[维护者审核工作流](contribution-review.md)使用维护者自己的权限开 Draft PR；普通客户端和网关永远不拿仓库写令牌。原始投稿档案、收据与证据不会直接发布。合并与进入活动发行目录是独立审核，不因收到投稿或本地校验通过而自动发生。
- 默认仅供隔离验证：上线前确认域名/TLS、隐私告知、保留与删除策略、日志权限、备份和异常告警。不要自动挂载含用户秘密的路径。[邮件通道](contribution-email.md)是独立流程；GitHub 上的 [IMAP 连通性测试](imap-readonly-smoke.md)不读取邮件或附件。

维护者处理较长队列时，可运行 `python -m savemyliver.contributions.maintainer --root <私有隔离区> list --status pending --order oldest --page`。
继续用同一排序和状态筛选，添加 `--after <next_cursor>`，直到游标为 `null`。这不是冻结的队列快照，
筛选结果会随审核更新。原来的 `list` 命令仍默认返回最近的记录数组。

分页最多检查 40,000 个目录项，其中最多 20,000 个投稿记录候选。无关文件只占用目录扫描预算；任一上限超出时返回明确错误，不返回部分分页结果。不带分页参数的原有 `list` 仍从整个队列选出最近的记录。
