# 从源码安装 SaveMyLiver

本页适用于 Rust 源码，不适用于历史桌面安装包。需要 Rust 1.94 或更高版本和平台链接器。在可信的仓库根目录运行：

```sh
cargo build --release --locked
cargo run --locked -- demo
cargo run --locked -- call event_catalog
```

要将命令安装到当前用户的 Cargo 工具目录，运行 `cargo install --locked --path .`。工具名为 `savemyliver`。若已安装同名程序，先核对其来源，不要混用不同运行时。

离线回放不需要游戏、Python、模型账号或 Yomori。运行目录默认包含 `event_packs`；安装到其他位置时，在宿主进程中将 `SML_PACKS` 指向可信活动包目录。不要把仓库外的配置拷回项目。

实机操作另需在 Windows 上配置兼容的 Yomori 独立副会话及本机 MCP。先用 `savemyliver doctor` 核对能力。安装命令不连接或升级副会话，不修改系统权限。参见[接入和授权](docs/agent-quickstart.md)。
