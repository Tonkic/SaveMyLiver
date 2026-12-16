# 构建 Windows x64 便携预览包

本流程只构建和验证 CI 产物，不创建或推送 GitHub Release。对发布机器，需要 Windows x64、PowerShell 7、Git、uv 和 Rust MSVC 工具链。终端用户不需要自行安装这些工具。

```powershell
./tools/release/build_windows.ps1 -OutputDirectory dist/windows
```

产物包含嵌入式 Python、项目 wheel、从 `uv.lock` 带哈希安装的预编译 wheel、项目游戏资料和技能、活动包及预编译 HUD。嵌入式 Python 的版本和 SHA-256 钉在脚本中。更新 Python 时应同时更新官网来源、哈希、ABI 路径和冒烟测试；不打包 Yomori、任何第三方游戏安装器或用户素材。默认不随包公开含需另行核验图像素材的活动；只在材料整理及授权核验完成后，再由发布者使用 `-ReviewedImagePacks "游戏目录/活动目录"` 明确放行该活动包的图像数据。发行版游戏资料跳过开发者本机账号、绝对盘符路径及专用启动器引用。不会搬运活动测试截图、账户、用户配置或本地草稿。

ZIP 外 `.zip.sha256` 使用 SHA-256 校验完整下载；ZIP 内 `bundle-manifest.json` 记录源码提交、程序与 Python 版本，以及每个文件的大小和 SHA-256。哈希是完整性校验，不替代可信的发行来源。带数据和安全隐私边界的安装升级逻辑不由打包脚本处理。

Windows CI 会提取到不含源码、含中文和空格的目录，并隔离 Git、外部 Python 和 Rust 的路径；检查嵌入解释器、视觉依赖、模拟活动、MCP stdio、HUD 健康检查以及运行时没有改写 ZIP 内容。随后在隔离目录用发行安装脚本测试离线部署、接入两个 Pi 配置目录（保留各自已有设置）、按用户文档执行不带 `-B` 的诊断和模拟演示、重复安装、实际文件损坏后的修复以及不指定配置目录的卸载清理两套受管入口、保留已有设置和用户数据。发行版内置 Python 在启动时禁写字节码缓存，使已安装文件仍可通过完整性校验；项目源码开发不受此设置影响。此检查不会打开游戏或发送真实游戏输入，不等同于 Windows 游戏实机测试，也不能替代真实干净 Windows 对 VC 运行库及特殊 Windows 版本（例如 N 版系统组件）的核验。还可在有 Python 3.11+ 和 Git 的开发机执行 `python tools/release/check_manifest.py` 验证本地 staging 及损坏探测。

Windows 打包时，每次构建用新的暂存目录，只预置运行时和 HUD。打包脚本校验 `assets/pets/HuGanJiang` 的相对路径及内容摘要后复制原版分层模型，不扫描本机 `local/pets`，也不接受预置的 `pets` 目录。更新原画时须复核素材来源和文件清单，再更新 `windows_bundle.py` 中的 `PET_SHA256` 与清单测试。输出目录必须与暂存目录分开；
遇到同名 ZIP 或校验文件时停止，不覆盖旧产物。重试请先准备新的暂存目录并核对输出位置。

仅在本机试用双角色时，运行 `./tools/release/build_windows.ps1 -LocalPets .\local\pets -OutputDirectory dist/private`。该目录必须包含原版 `HuGanJiang` 和 `DaFeiYu`，两套模型分别校验，不包含其他角色。双角色运行 ZIP 标为 `distribution: local-only`，公开离线打包会拒绝该标记和旧试用包中的大肥鱼目录。不要将试用包上传到发行渠道。公开分发前须另行确认素材授权。

离线包装器以运行 ZIP 内部清单为准：产品须为 SaveMyLiver，清单格式须为版本 1，平台和构建提交须匹配。
预览标签的基础版本也必须匹配内部应用版本；仅重命名 ZIP 不能将旧构建发布为新版本。
