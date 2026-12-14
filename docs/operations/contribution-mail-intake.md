# 邮件投稿隔离审核（维护者）

此流程不发送邮件、不自动回复、不执行投稿代码，也不会发布活动。应用离线导出的标准邮件草稿由用户自行审阅、通过自己的邮件客户端发送。草稿生成、收到邮件、ZIP 校验通过和活动发布是四个不同的状态。邮箱/客户端是否能传送大附件，须由维护者另行实测。

## 初始化专用审核目录并离线导入

在私人机器上使用专用服务账户。目录不得放在源码签出、安装目录、活动包目录、公开目录或 HTTP 网关隔离区中，也不要横跨两种渠道共用该目录。Unix 下目录仅所有者可访问；Windows 上请在运行前用 ACL 将访问限制为该账户和获准的维护者。生产环境还需明确保留与删除、备份、磁盘配额和权限策略。

```sh
MAIL_QUEUE=/absolute/path/to/private-email-quarantine
python -m savemyliver.contributions.mail_ingest --root "$MAIL_QUEUE" init
python -m savemyliver.contributions.mail_ingest --root "$MAIL_QUEUE" import-eml /private/source.eml
python -m savemyliver.contributions.maintainer --root "$MAIL_QUEUE" list --status pending
python -m savemyliver.contributions.maintainer --root "$MAIL_QUEUE" inspect "$SUBMISSION_ID"
```

导入仅接受发送至官方投稿地址、标准主题、一个纯文本 MIME 部分和一个 ZIP 附件的邮件。不会递归导入转发邮件或多附件邮件。发件人、投递头、邮件正文、私有文件名、Message-ID 和自定义头不作为身份、可信来源或授权依据，也不写入隔离队列。原始邮件请留在已获准的私有邮箱或本地源目录，按保留策略处理。机器只保留经同一离线校验器验证的 ZIP、摘要和必要的审核元数据。同一队列内重复 ZIP 按完整 SHA-256 复用记录；邮件和 HTTP 队列不互相去重。

应用默认 ZIP 上限 **100 MB（100,000,000 字节）**，不等于邮箱供应商会收下 100 MB 附件。MIME/Base64 会增加约 37% 传输体积；供应商按完整邮件或附件的限制可以更低。用 `--max-attachment-bytes` 和 `--max-wire-bytes` 显式调低，例如将两项分别设为 `16000000` 和 `21000000`，超出任一限制都会拒收。队列仅接收至默认 512 MB/1,000 条；为正在验证的一个暂存附件额外预留最多一份 ZIP 大小并设置真实文件系统配额。中断重试时只回收本工具格式的、未配对审核记录的档案和暂存文件；其他文件不得放入专用队列。

审核和 Draft PR 预备操作见[维护者审核流程](contribution-review.md)。用 `maintainer --root "$MAIL_QUEUE" lookup --digest "$SHA256"` 在私有队列按原邮件附件的完整 ZIP SHA-256 核对投稿编号和状态；只有获准的维护者可在原线程人工回复。摘要不是身份凭据，不为此命令暴露公网接口。邮件不生成 HTTP 查询凭据或自动状态回执。原始邮件、证据和隔离 ZIP 不进入 PR 或公共仓库。

## 可选的私有 IMAP 拉取

未启用时不连接邮箱。**不要在 GitHub Actions、共享 runner 或公开流水线运行。** 仓库的 [IMAP 自检](imap-readonly-smoke.md)仍只做连接、登录和只读 EXAMINE，不被替换成收件作业。公共 Actions 不得在日志、摘要、构建产物、缓存、工作区导出或 PR 上传入原始邮件、ZIP、邮件地址、UID、凭据或服务器答复。

只有获得生产邮箱和私有主机运营授权后，才在该主机安全注入 `SML_MAIL_AUTH_CODE`，并显式设置 `SML_MAIL_ENABLED=true`。授权码既不是普通登录密码，也不作为命令行参数。不要复制 GitHub 其他任务的凭据。

```sh
python -m savemyliver.contributions.mail_ingest --root "$MAIL_QUEUE" poll-imap \
  --max-attachment-bytes 16000000 --max-messages 2
```

每次仅通过 TLS 连接官方 163 邮箱，对 INBOX 使用只读 EXAMINE。按固定大小的 UID 范围查询，仅用 BODY.PEEK 读取标准主题和候选邮件，不标记已读、不重复投递、不移动或删除邮件。命令限制每批读取数量、消息传输字节、网络时长和协议响应大小；完成后仅打印不含私有信息的计数或错误类别。成功落库或确定不符合接收条件后更新本地游标；异常中断和暂满保留待处理 UID 下次重试。UIDVALIDITY 变更则停止，维护者必须先检查邮箱是否迁移或重建，再决定是否备份并重置 `imap-cursor.json`。仅重置游标不会删除既有的审核记录。没有执行真实邮箱拉取或邮件客户端送达验收前，请勿把该功能视为已上线。
