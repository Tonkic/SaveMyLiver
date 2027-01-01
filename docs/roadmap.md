# 开发路线图与分层架构图

在线路线图只保留开发者理解项目所需的 **业务层、抽象层和具体接口实现层**，以及跨层依赖图。箭头表示架构依赖，不表示运行时顺序；DDD 禁止同层之间的调度或调用。源码入口、接口字段、测试和安全细节统一由 `llmdoc/` 维护。

## 在线图

打开[在线开发路线图](https://tonkic.github.io/SaveMyLiver/roadmap/)。公共页面只展示分层架构图，不展示提示词、提交历史、源码文件清单或本机工作台数据。

图中约定：

- **业务层**表达活动、每日任务、运行监控和访问决策。
- **抽象层**提供活动图、任务策略、帧识别以及窗口输入边界。
- **具体接口实现层**连接 Yomori、Windows、本机存储和 CLI/MCP。
- **箭头**表示跨层依赖。导出时会拒绝不存在的节点和同层边，避免把同层调度或调用画进路线图。

## 离线开发者图

开发者可打开 [开发者架构图](developer/developer.html)，或在仓库根目录运行：

```powershell
python -B tools/roadmap/export_guide.py --out site/docs
```

然后打开 `site/docs/developer/developer.html`。离线图只嵌入分层节点和依赖，不读取 Git 历史、本机归档或提示词。

## 用户文档

用户入口在 [docs/user/index.html](user/index.html)。用户不需要阅读路线图或了解具体接口实现。

## 实现细节

实现细节、源码入口、接口参数、测试证据和安全边界以 `llmdoc/` 为准。开发者先用分层图定位职责，再按需使用 llmdoc CLI：

```powershell
npx.cmd @tokenroll/llmdoc@3.9.0 tree --docs
npx.cmd @tokenroll/llmdoc@3.9.0 search "活动图"
npx.cmd @tokenroll/llmdoc@3.9.0 context --files src/service.rs
```

路线图导出只需要 Python 和 Git，不启动游戏、Yomori、PI-Desktop 或 MCP。Rust 编译、Clippy、单元测试和安装包构建仍交给 GitHub Actions。
