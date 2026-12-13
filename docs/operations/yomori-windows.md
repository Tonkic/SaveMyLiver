# Yomori 窗口 v2 手动验收

仅用于配套本地试装版。先结束运行中的任务，退出主控，核对安装包 SHA-256 后覆盖安装并自行确认 UAC。启动主控，对照同目录 `build-info.txt` 核对安装目录的 `Yomori.exe`、`Yomori.dll`、`agent-rust/Yomori.Agent.exe` 和 `C:\ProgramData\Yomori\agent\Yomori.Agent.exe`（最后两个哈希应一致）。覆盖安装不重新显示授权页。确认开发者设置中本机 MCP 已开启；如有令牌，仅通过环境变量 `YOMORI_MCP_TOKEN` 提供。不要粘贴凭证或原图。

## 第一步：只读

用户手动连接 `direct_gpu` 活动副会话，在副会话内启动包旁的 `WindowPair.exe`（[源码](../../benchmarks/yomori/WindowPair.cs)）。它创建两个同名动态窗口，按钮显示累计点击数。以下命令仅在主会话项目根目录执行。`$id` 用本次主控显示的准确通道 ID；`$gpu` 用本次 DXGI 硬件适配器的有符号十进制 LUID，不是显卡编号。可从本机 GPU 检测报告读取当前启动周期的 LUID，十六进制可用 `[Convert]::ToInt64($hex,16)` 转换。

```powershell
$id = Read-Host '通道 ID'
$pair = @('--channel', $id, '--exe', 'WindowPair.exe')
uv run --no-sync python -m benchmarks.yomori.windows @pair
```

默认仅列出尺寸、前台及最小化状态，不输出引用。每次调用重新列举，只选本次唯一匹配尺寸的引用；同尺寸有歧义时拒绝。按实际尺寸修改示例。分别在查看器可见和已切到设置页时执行：

```powershell
$gpu = [long](Read-Host '本次硬件 LUID（十进制）')
uv run --no-sync python -m benchmarks.yomori.windows @pair --size 480 300 --action observe --luid $gpu
uv run --no-sync python -m benchmarks.yomori.windows @pair --size 480 300 --action measure --luid $gpu --seconds 5 --warmup 1
```

遮挡或移到后台时应可读取新帧，或明确报告没有帧；`forInput` 为 false。用另一个终端对另一尺寸同时测，关掉一个窗口不应使另一窗口绑定到错误目标。平移期间如采集失效，明确重开；改变尺寸、最小化、断开连接或停止后，旧流不得继续操作。不要用静止画面推断渲染停止。

## 第二步：仅在测试窗口显式控制

需要控制权限且无任务、无其他输入方。每次只选一条执行。最小化后先重新列举，按当时的尺寸指定恢复目标。原生激活可能被 Windows 拒绝；恢复成功与获得前台分别核对，不自动改用点击。`control` 只取前台控制帧，不派发键鼠。

```powershell
uv run --no-sync python -m benchmarks.yomori.windows @pair --size 480 300 --action restore
uv run --no-sync python -m benchmarks.yomori.windows @pair --size 480 300 --action foreground
uv run --no-sync python -m benchmarks.yomori.windows @pair --size 480 300 --action control --luid $gpu
```

以下命令会请求一次真实单击。只用于夹具，先确认按钮位置，再核对本地弹出的预览红圈。遮挡时应拒绝；关闭确认框或超时应取消。凭证从代理收到请求起最多 5 秒，不能重放。若回执不确定先查看按钮计数与释放状态，不要重发。成功时计数只加一；`released` 不等于 `foreground`。

```powershell
uv run --no-sync python -m benchmarks.yomori.windows @pair --size 480 300 --action pointer --point 110 70
```

## 第三步：动态源与鸣潮

仅在 已授权副会话 使用官方启动器，不直接启动游戏二进制。分别列举 `launcher_main.exe` 和 `Client-Win64-Shipping.exe`，人工排除错误对话框，确认真实游戏尺寸。不要运行每日、周常或自动点击。以下示例要求已确认 `$id` 为 已授权副会话，实际尺寸为 1920×1080：

```powershell
uv run --no-sync python -m benchmarks.yomori.windows --channel $id --exe Client-Win64-Shipping.exe --size 1920 1080 --action measure --luid $gpu --compare
```

[验收入口](../../benchmarks/yomori/windows.py) 默认预热 30 秒、正式 60 秒。`--compare` 显式开启 OpenCL 和 CPU 双读者，比较共同源序号中心行最多 320 个蓝通道字节的加权和，不等于整帧校验。无共同帧、数值不一致、借还或关闭未确认均失败，不输出有效 FPS。不加该开关只做 CPU 采样。`distinct` 是采样值种类数，不代表应用绘制次数。

动态源足够快时，分别看每个读者的确认数、未读替换、最大间隔和帧龄。30/60 档要求 ≥29.5/59 FPS 且 P95 ≤66.7/33.3 ms。各做三轮，再用 `--seconds 1800` 长测，至少 99% 完整 10 秒窗达到目标帧数的 95%。两读者 FPS 不相加。验收完成后关闭两个夹具窗口。
