# 鸣潮

鸣潮使用本机运行的 OKWW-DualPC。先在本机 OKWW 中核对 RustDeskMCP 的目标设备，再从这条连接读取远端鸣潮画面；输入也走同一连接。远端不运行 OKWW，不使用 Yomori。见[多游戏活动 MCP 标准](../../docs/operations/game-mcp.md)。

部署见 [OKWW-DualPC 指南](../../adapters/okww-dualpc/README.md)。确认游戏页面时，检查与该会话和显示器匹配的最新解码帧，不要把本机「双机」设置页的「预览等待画面」标签当作远端截图或断线证据。操作后用新的远端帧核对结果。见 [RustDeskMCP 操作指南](../../docs/operations/rustdesk-mcp.md)。

跨主机运行前，验证目标进程、窗口、重连、输入释放和游戏响应。后端启动成功或返回输入回执，不代表每日任务已经完成。
