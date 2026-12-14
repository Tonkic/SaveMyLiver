# GitHub Actions 只读 IMAP 连接自检

在仓库 **Settings → Secrets and variables → Actions** 登记仓库级 Secret 和 Variables。授权码只保存为 Secret，不写入提交、工作流输入、评论或运行日志。

| 类型 | 名称 | 用途 |
| --- | --- | --- |
| Secret | `SML_MAIL_AUTH_CODE` | 已授权邮箱的 IMAP 客户端授权码，不是登录密码 |
| Variable | `SML_MAIL_ADDRESS` | 该项目当前已授权的 163 邮箱 |
| Variable | `SML_MAIL_IMAP_HOST` | `imap.163.com` |
| Variable | `SML_MAIL_IMAP_PORT` | `993` |
| Variable | `SML_MAIL_FOLDER` | `INBOX` |
| Variable | `SML_MAIL_ENABLED` | 保持 `false`；自检不依赖或修改它 |
| Variable | `SML_MAIL_MAX_ATTACHMENT_MB` | `100` 供未来流程使用；自检不处理附件或使用该上限 |

将通过审阅的工作流合并后，在官方仓库 **Actions → IMAP read-only connection check → Run workflow** 选择默认的 `main`，仅手动运行。PR 和推送不会触发。自检只验证 TLS 证书、登录、以 `EXAMINE` 打开只读 INBOX，最后退出；不执行邮件搜索、下载、已读标记或其他邮箱修改。日志只报告成功或固定的失败类别，不输出邮箱地址、授权码或服务器答复。未完成实际人工触发前，不应宣称生产邮箱已连通。

仓库级 Secret 对有权提交或修改工作流的主体并不构成隔离边界，工作流的分支条件不能代替 GitHub 权限控制。请保护默认分支，对工作流变更要求审核，限制仓库写权限。若日后需要审批或强制限分支，先建受保护的 Environment，限制其部署分支为 `main` 并考虑启用人工审核，然后将同名 Secret 从仓库级移到该 Environment，并让任务引用该 Environment。不要开启此次连接检查的详细调试日志。
