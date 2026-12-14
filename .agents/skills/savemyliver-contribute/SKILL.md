---
name: savemyliver-contribute
description: Prepare, preview, and explicitly authorize an account-free SaveMyLiver contribution; query its review status without exposing the receipt.
---

当用户要求「把刚刚跑通的活动分享给护肝酱社区」时：

1. 核对要分享的是卡点反馈（`blocker_feedback`）、已有活动修复（`activity_fix`）或新活动（`new_activity`）。记录游戏版本、分辨率和实际验证范围；不能把模拟或一次成功写成可无人值守。
2. 在独立暂存目录放 `submission.json`、明确选中的活动文件和已处理的证据。只选必要文件。**不复制**个人配置、原始日志、完整屏幕、登录态文件、账号 UID、绝对路径或凭据。图片必须单独看一遍，确认玩家身份、聊天和通知都已遮挡；程序检查不能证明像素无隐私。
3. 使用安装版 Python 执行 `-m savemyliver.contributions.client preview`；以该版本的 CLI 帮助为准。把摘要、文件列表、图片和目标官方网关给用户看。没有官方网关地址时可以留在本地，禁止自行选择第三方服务器。
4. 等用户确认**这一份内容及目的地**后，再把原预览的 `consent.consent_code` 交给 `submit --confirm-consent`；地址、渠道、投稿类型或内容变化必须重新预览并取得确认。同一份已授权投稿可按原私密收据重试；不要更换收据来回避幂等。不要把收据中的状态凭据贴到聊天、日志或 PR。投稿不产生发布或实机验证资格。
5. 用户查询时，用本机收据调用 `status`，只向用户转述投稿编号和审核状态。普通用户不用 GitHub/Gitee 账号，也不需要 Fork 或 PR。
