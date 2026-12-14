---
name: savemyliver-contribute
description: Prepare, preview, and explicitly authorize an account-free SaveMyLiver contribution; query its review status without exposing the receipt.
---

当用户要求「把刚刚跑通的活动分享给护肝酱社区」时：

1. 核对要分享的是卡点反馈（`blocker_feedback`）、已有活动修复（`activity_fix`）或新活动（`new_activity`）。记录游戏版本、分辨率和实际验证范围；不能把模拟或一次成功写成可无人值守。
2. 在独立暂存目录放 `submission.json`、明确选中的活动文件和已处理的证据。只选必要文件。**不复制**个人配置、原始日志、完整屏幕、登录态文件、账号 UID、绝对路径或凭据。图片必须单独看一遍，确认玩家身份、聊天和通知都已遮挡；程序检查不能证明像素无隐私。
3. 默认用安装版 Python 执行 `-m savemyliver.contributions.client preview --email`；参数以 CLI 帮助为准。把真实官方收件人、主题、正文、ZIP 摘要和附件内容/大小给用户核对。预览不会联网。
4. 只有用户批准**这一封邮件、实际收件方和原附件**后，才把原预览的 `consent.consent_code` 交给 `export-email --confirm-consent`。工具生成草稿而不发送。用户已明确授权代发且宿主有已授权邮箱工具时，核对该工具的最终收件人、无抄送/密送及附件摘要后，仅发送原稿。不能核对或没有工具时，把草稿交给用户，不报告为已发送。任何更改都需重新审批。
5. 用户如明确选择已有可信 HTTP 网关，才改用 `preview --endpoint`；把真实目的地告诉用户，取得独立批准后使用该预览的确认码提交。可用原 ZIP、确认码、目的地和私人回执重试。只通过私人回执查询 HTTP 投稿编号和审核状态，不泄漏凭据。邮件导出没有 HTTP 回执。
6. 普通用户不用 GitHub/Gitee 账号、Fork 或 PR。收到邮件不等同于审核、发布或实机验证。
