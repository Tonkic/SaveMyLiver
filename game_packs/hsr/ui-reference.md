# 星铁 UI：来源与验证

操作步骤见[UI 速查](ui-guide.md)。本页供维护者核对来源、平台差异和验证状态。核查日期：2026-11-21。

## 核对来源

| 编号 | 上游来源 | 支持的内容 |
| --- | --- | --- |
| S1 | [SRA 按键配置](https://github.com/Shasnow/StarRailAssistant/blob/b92a06e593af64654d2815b61e7c00a6ac74fcf9/SRACore/models/app_settings.py#L38) | F1–F4、工具停止键 |
| S2 | [SRA 体力任务](https://github.com/Shasnow/StarRailAssistant/blob/b92a06e593af64654d2815b61e7c00a6ac74fcf9/tasks/TrailblazePowerTask.py#L792) | 活动、指南入口及到达检查 |
| S3 | [SRA 跃迁预测扩展](https://github.com/Shasnow/StarRailAssistant/blob/b92a06e593af64654d2815b61e7c00a6ac74fcf9/extensions/warp_forecast/__init__.py)：`_read_bag_resources`、`_open_reward_guide` | B 打开背包、奖励指南 |
| M1 | [三月七界面图](https://github.com/moesnow/March7thAssistant/blob/17ec9ddc82208aa2f2e01f4deaa20527ff176490/assets/config/screens.json) | 57 个界面定义；Esc、P、手机菜单及子页路径 |
| M2 | [三月七示例配置](https://github.com/moesnow/March7thAssistant/blob/17ec9ddc82208aa2f2e01f4deaa20527ff176490/assets/config/config.example.yaml#L411) | 地图、跃迁及工具热键 |
| M3 | [返回栈测试](https://github.com/moesnow/March7thAssistant/blob/17ec9ddc82208aa2f2e01f4deaa20527ff176490/tests/test_module/test_screen_navigation.py) | 不同入口的返回落点、浮层吞键 |
| M4 | [三月七按键设置提示](https://github.com/moesnow/March7thAssistant/blob/17ec9ddc82208aa2f2e01f4deaa20527ff176490/app/sub_interfaces/hotkey_interface.py#L86) | 角色详情 C；提示保持默认键 |
| C1 | [Copilot 页面图](https://github.com/LmeSzinc/StarRailCopilot/blob/562d94138ab9943138bf1b3ed9de470773e418ca/tasks/base/page.py)、[导航实现](https://github.com/LmeSzinc/StarRailCopilot/blob/562d94138ab9943138bf1b3ed9de470773e418ca/tasks/base/ui.py) | 页面连线、截图识别、点击后确认；不是 PC 快捷键依据 |

本地基线（不代表上游最新版本）：

| 项目 | 提交 |
| --- | --- |
| SRA | `b92a06e593af64654d2815b61e7c00a6ac74fcf9` |
| March7thAssistant | `17ec9ddc82208aa2f2e01f4deaa20527ff176490` |
| StarRailCopilot | `562d94138ab9943138bf1b3ed9de470773e418ca` |

SRA 的本地 MCP 控制补丁不属于上述上游基线。速查中的按键依据来自配置和任务文件，不来自该补丁。

## 区分平台与能力

- **SRA／三月七：** PC 按键参考。[SRA README](https://github.com/Shasnow/StarRailAssistant/blob/b92a06e593af64654d2815b61e7c00a6ac74fcf9/README.md) 建议 1920×1080；[三月七教程](https://github.com/moesnow/March7thAssistant/blob/17ec9ddc82208aa2f2e01f4deaa20527ff176490/assets/docs/Tutorial.md) 要求本地模式使用 1920×1080、简体中文并排除遮挡。
- **StarRailCopilot：** [README](https://github.com/LmeSzinc/StarRailCopilot/blob/562d94138ab9943138bf1b3ed9de470773e418ca/README_en.md) 推荐模拟器，导航使用图像按钮和点击。可参考页面关系，不能照搬为 PC 键位、坐标或已验证路径。
- **SaveMyLiver：** 目前显式阅读这两页知识；未自动注入模型，也未新增导航执行器。页面定义数量不等于实机通过数量。

Copilot 仅稀疏签出 `tasks/base`、`module/ui` 和根文件，未下载完整图片资源、安装依赖或运行。来源登记见[第三方说明](../../third_party/README.md)。代码和素材复用前检查各自许可证；本手册只整理事实，不复制执行代码或识别图片。

## 查看验证状态

| 检查 | 结果 |
| --- | --- |
| 源码导航 | 已核对；三月七返回栈测试描述的是模拟场景 |
| 本机只读观察 | 2026-11-21 成功保存 1280×720 图像；窗口回执为 1920×1080、会话 2、前台且空闲 |
| 导航试按 | **未执行：后端返回 `stopped=true`**；未重启解锁，未绕过受保护接口 |
| 画面及游戏版本 | 图像已保存但未视觉审阅，游戏版本未确认；不能据此判断当前页面 |

本机记录：`runs/observations/ui-guide/20261121T150413Z/observation-check.json`。原始截图 SHA-256：`42fcd75c05424577585f73558ea31ce07d794caa5498d32892364730a6255ce4`。记录和图片在包外，不随知识文档分发。

## 补充实机证据

1. 另行确认恢复控制权限，核对窗口、版本、改键和当前画面；不自动解除停止锁。
2. 先测大世界 → 手机 → 大世界，再测活动、指南和地图。每次只执行一个可逆动作并重新观察。
3. 保存前后观察、动作回执、实际落点和失败原因。版本、布局或改键变化后重测。

记录字段：日期、条目、游戏版本、语言、窗口尺寸、后端版本、实际键位、前后图像哈希、返回路径、结果。未知字段写“未确认”；不把单次成功标为可无人值守重放。

编写方式遵循[项目 Microsoft 风格规范](../../docs/documentation-standard.md)：速查页保留任务、短步骤和故障处理，来源与验证留在本页。
