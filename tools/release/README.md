# 构建 Windows x64 便携预览包

本流程只构建和验证 CI 产物，不创建或推送 GitHub Release。对发布机器，需要 Windows x64、PowerShell 7、Git、uv 和 Rust MSVC 工具链。终端用户不需要自行安装这些工具。

```powershell
./tools/release/build_windows.ps1 -OutputDirectory dist/windows
```

产物包含嵌入式 Python、项目 wheel、从 `uv.lock` 带哈希安装的预编译 wheel、项目游戏资料和技能、活动包及预编译 HUD。嵌入式 Python 的版本和 SHA-256 钉在脚本中。更新 Python 时应同时更新官网来源、哈希、ABI 路径和冒烟测试；不打包 Yomori、任何第三方游戏安装器或用户素材。默认不随包公开含需另行核验图像素材的活动；只在材料整理及授权核验完成后，再由发布者使用 `-ReviewedImagePacks "游戏目录/活动目录"` 明确放行该活动包的图像数据。发行版游戏资料跳过开发者本机账号、绝对盘符路径及专用启动器引用。不会搬运活动测试截图、账户、用户配置或本地草稿。

ZIP 外 `.zip.sha256` 使用 SHA-256 校验完整下载；ZIP 内 `bundle-manifest.json` 记录源码提交、程序与 Python 版本，以及每个文件的大小和 SHA-256。哈希是完整性校验，不替代可信的发行来源。带数据和安全隐私边界的安装升级逻辑不由打包脚本处理。

Windows CI 会提取到不含源码、含中文和空格的目录，并隔离 Git、外部 Python 和 Rust 的路径；检查嵌入解释器、视觉依赖、模拟活动、MCP stdio、HUD 健康检查以及运行时没有改写 ZIP 内容。随后在隔离目录用发行安装脚本测试离线部署、接入两个 Pi 配置目录（保留各自已有设置）、按用户文档执行不带 `-B` 的诊断和模拟演示、重复安装、实际文件损坏后的修复以及不指定配置目录的卸载清理两套受管入口、保留已有设置和用户数据。发行版内置 Python 在启动时禁写字节码缓存，使已安装文件仍可通过完整性校验；项目源码开发不受此设置影响。此检查不会打开游戏或发送真实游戏输入，不等同于 Windows 游戏实机测试，也不能替代真实干净 Windows 对 VC 运行库及特殊 Windows 版本（例如 N 版系统组件）的核验。还可在有 Python 3.11+ 和 Git 的开发机执行 `python tools/release/check_manifest.py` 验证本地 staging 及损坏探测。

Windows 打包时，每次构建用新的暂存目录，只预置运行时、HUD 和打包脚本生成的内置桌宠（可选）。输出目录必须与暂存目录分开；
遇到同名 ZIP 或校验文件时停止，不覆盖旧产物。重试请先准备新的暂存目录并核对输出位置。
