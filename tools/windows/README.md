# Windows 桌宠与本地向导

先按[构建说明](../release/README.md)生成并检查 Windows x64 运行 ZIP。`configure.py` 随包置于 HUD 同目录，由嵌入式 Python 调用。桌宠的“游戏通道”只做发现和单项绑定；更换通道后需要重新核对脚本任务。日常走“更多 → 预检并确认每日队列”，不是启动任意预设。确认界面按主控顺序显示游戏、脚本及任务 ID。若通道、回执或执行范围无法核实，停止并核对，不自动重试。使用方法见[桌面指南](../../docs/windows-desktop.md)。

如需本地 Inno Setup 向导，准备 ISCC 和已独立核对的运行 ZIP 摘要，在仓库根目录执行：

```powershell
uv run --locked python tools/windows/build.py --bundle $zip --sha256 $sha256 --iscc $iscc --output dist/private-setup
```

`$zip` 为内层运行 ZIP，不是离线外包。`$sha256` 为小写 64 位十六进制摘要，`$iscc` 为 ISCC.exe 的完整路径。向导复用相同的用户级安装脚本，交互安装后启动 HUD，不内嵌 Yomori，不注册 Pi，不另建卸载器。修复和卸载仍按[安装指南](../../INSTALL.md)操作。此向导不是公开发布渠道，含本地角色的产物不得公开上传。

向导在安装准备阶段执行用户级脚本。单次调用只加载系统自带的 Windows PowerShell 模块，不改用户或系统环境变量。静默模式不启动 HUD，脚本失败时向导返回非零退出码。可在 Windows 上将进程环境变量 SML_TEST_ISCC 设为本机已核验的 ISCC.exe 路径，运行以下回归：

    uv run --locked pytest -q tests/test_windows_setup.py

测试只把模拟安装脚本和惰性 ZIP 编入临时向导，检查正确校验、错误退出和禁止静默拉起 HUD；不安装日用产品。
