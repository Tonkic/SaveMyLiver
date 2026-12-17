# 一次性 Windows x64 首装验收

使用用户允许的一次性 VM 或独立 Windows x64 新机。记录 Windows 版本、快照标识、宿主是否已安装、使用的候选包与散列，以及每项人工操作次数。不要通过修改日用工作站的 LOCALAPPDATA 或删配置模拟空机。脚本的库存检查只能识别常见安装记录；测试员须核对没有绿色版游戏、Yomori 或外部脚本目录。无可启动客体时本项标记未验证。

## 安装与续接

把可信引导脚本、清单、离线包和 [check_cold_windows.ps1](../../tools/release/check_cold_windows.ps1) 放入客体。散列应来自独立交付说明，而不是只相信包内文件。用受控网络测试 GitHub、GitHub API、Release CDN 无法访问；不要在日用主机修改防火墙或 hosts。保留一份从编辑前可还原的 VM 快照。

从目录内启动 PowerShell 7，先留基线。如需 Pi，先准备宿主安装介质或可执行文件；在 baseline 与 install 之间不要启动 Pi 或创建配置。由安装步骤注册配置、再启动 Pi。若缺可操作本机的宿主，用下方人工入口并记录干预次数；这与自然语言宿主验收分别记录。用真实的一句话请求触发安装（附本地候选路径与信任值）。以下命令可单独复测实际安装入口；两条路径都不要求 Git 或系统 Python：

```powershell
$e = @{ EvidenceDirectory = '.\接受验收'; DisposableGuest = $true }
.\check_cold_windows.ps1 -Phase baseline @e
.\check_cold_windows.ps1 -Phase install @e -Manifest .\windows-x64.candidate.json `
  -Bootstrap .\Install-SaveMyLiver-FromManifest.ps1 -OfflinePackage .\SaveMyLiver-v0.1.0-offline-x64.zip `
  -ManifestSha256 '<可信散列>' -BootstrapSha256 '<可信散列>' -Version v0.1.0 -ConfigurePi
# 由测试员正常重启同一客体。用原证据目录续接。
.\check_cold_windows.ps1 -Phase resume @e
```

基线、安装和重启续接分别写新证据，不覆盖旧记录。只接受退出码 0 且唯一 JSON 对象同时具备 status=succeeded、mode=simulation、input_sent=false（布尔）；取消不等于通过。失败只存固定原因。续接必须核对原客体的本地随机标记，以及原基线、安装文件和包散列；不能把证据目录复制到另一台电脑冒充续接。确认 Pi 加载 MCP 后，在本人授权下启动桌宠并目视检查。再安装同一验证包，确认复用同一个运行时、Pi 不重复注册。使用安装脚本的 `-Uninstall`，核对程序已移除、用户数据保留。通过这些检查只说明核心首装、无输入演示和重启续接通过，不说明游戏可用。

## 游戏配置与人工交接

1. 首次 `game_setup(action="guide")` 应报告无主控。提供经核对的官方 Yomori 本地安装器；本人处理 UAC、系统/隐私授权及 MCP 控制权限。不应暗中访问 GitHub 或写账号参数。
2. 在允许游戏下载的测试网段继续；由本人创建通道、在游戏及脚本完成授权/登录。四游分别记未安装、未登录、通道未绑定、脚本缺失、待预检与实际完成；一次只处理所选目标。脚本手工补齐后重新查询，核对不重复下载，不使用原电脑的私有配置。
3. 在首次连接和首次创建任务之间分别中断，在重启后从真实状态继续。记录需要本人点击或确认的次数。故意模拟异常主控响应时，队列/通道不明不能提示缺装或隐式启动。
4. 旧主控前三游只做预检/查询/停止。鸣潮单独核对主会话工坊及副会话，没有由空机安装自动授权游戏输入。四游实际领奖必须另附游戏证据，不把无输入演示或脚本退出计入。

验收检查器支持 PowerShell 7.2 或更新版。开机时刻以无损 UTC ticks 写盘，与 JSON 回读后的本地时区表示无关；旧 ISO 带时区记录只在可无损识别时兼容。
