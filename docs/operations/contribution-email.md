# 不用 GitHub 账号，通过邮件投稿

护肝酱提供官方投稿地址 `savemyliver@163.com` 的离线预览和标准邮件草稿。它不会登录你的邮箱、上传附件或发送邮件。用户可用现有邮件客户端发送；如果 AI 宿主有已授权的邮件工具，也可在用户明确批准这封邮件后，使用该工具发送。没有邮件工具时保留草稿，不代选邮箱、网盘或新建账号。独立 HTTP 网关可选，不是本流程的前提。

## 预览、确认与导出

按[投稿客户端](submission-client.md)准备独立暂存目录。确认截图脱敏，把 `$python` 指向发行版 Python，再执行：

```powershell
& $python -m savemyliver.contributions.client preview $draft --output $zip --email
# 核对实际 To、主题、正文、附件内容/大小和 ZIP SHA-256，请用户批准这一封邮件。
$confirmed = "<获批预览中的 consent.consent_code>"
& $python -m savemyliver.contributions.client export-email $zip --output $eml --confirm-consent $confirmed
```

预览的确认码绑定 ZIP 摘要、类型、邮件渠道及实际收件地址。旧的 HTTP 确认码不可用于邮件；换内容、换渠道或换收件人都需重新预览。邮件固定只给官方邮箱，不添加抄送、密送或其他附件。通过现有邮件客户端打开生成的草稿，核对发件账号、收件人及附件后再发送。AI 如获准代发，只发送预览中那封邮件与原 ZIP，发送前再次核对 To/CC/BCC 和附件摘要；若宿主无法验证附件，不代发。导出结果 `draft_only` 不等于已发送、已收件或已审核。

**大小限制分开看。** 活动包和邮件附件的应用上限均为 100 MB（10 进制）；邮件的 Base64 和 MIME 会增加整封邮件大小。以预览的 `message_size` 为准，在实际邮箱有较低限制时用 `--max-message-bytes` 拒绝超限生成。不要为绕过平台限制自动拆包、上传第三方网盘或发送分享链接。过大的投稿可减少证据后重新预览，或保留本地 ZIP 走维护者认可的其他渠道。

## 收到后如何处置

维护者可按[邮件隔离审核步骤](contribution-mail-intake.md)在私有环境验证导入和审核，不需要部署 HTTP 服务。真实邮箱自动收件仍默认关闭。邮件渠道的审核状态由维护者按投稿编号核对，回复需要单独授权；没有门户自动查询或自动回信。HTTP 渠道仍支持私有回执查状态。不要将原始邮件、回执、附件或邮箱凭据放进公开工作流产物、日志或 PR。
