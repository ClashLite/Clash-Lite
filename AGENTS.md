# Clash Lite 编程助手指南

全仓库适用。先读 [贡献指南](CONTRIBUTING.md)，开始前说明目标行为和验证方式。只读审查停在结论，本地预览保留未暂存差异。

## 开始前

1. 运行 `python3 scripts/doctor.py --json`、`git status -sb`，区分已有修改，保留他人的暂存与未暂存工作。
2. 确认正在提供网络的实例。`cargo dev` 监听源码、资源和 Cargo 文件，保存会重启开发实例并停掉开发内核。有断网风险时先在隔离副本验证，同步前取得用户许可。
3. 未获明确授权，不切换系统代理、TUN、DNS 或结束在用客户端。不读取或展示无关用户配置。只用合成订阅、临时目录和随机回环端口。仅在可恢复的隔离环境点名运行具备前提的系统测试，禁止批量执行忽略测试。
4. 功能或修复先查[路线图](docs/ROADMAP.md)。按[架构说明](docs/ARCHITECTURE.md)定位模块、三层职责与控件，阅读相关实现和测试。

## 按任务查阅

- 界面先读 [design.md](design.md) 和[界面开发手册](docs/AGENT_TASKS.md#界面开发)，从 [ui.rs](src/ui.rs) 进入。紧凑控件按内容排版，同行网格卡片按钮统一、等高。手动操作和短暂状态统一用 `Inputs::notify` 顶部悬浮通知，每次仅一次，后台自动成功静默。校验、进度、持续故障与数据就地展示。
- 后台状态与网络操作归 Rust 服务管理，复用消息和恢复逻辑。关窗只隐藏，托盘和代理继续，退出才停内核。网络接管先读 [network.rs](src/network.rs)。
- README、截图、平台表和内存图查[任务手册](docs/AGENT_TASKS.md)与对应 README。资源移动前查引用，归档后逐文件比对，不整体忽略 icons 或 docs。
- macOS 打包时 `.app` 签名不覆盖子组件。签应用前逐个按需 ad-hoc 签署 Contents/MacOS 下的辅助程序（含 concord、clashlite-agent），在 scripts/test_packaging.py 覆盖 Intel 等平台未签名输入。

## PR 自动检查

- 禁止恢复或新增 PR 自动检查：任何 `.github/workflows/*.yml` 或 `*.yaml` 不得用 `pull_request`、`pull_request_target` 等 PR 事件触发检查、构建或发布，不得借单行、数组（流式序列）或多行块映射等 YAML 写法绕过此规则。保留 `main`、`Dev` 的 push 触发、`workflow_dispatch` 手动验证、原有发布权限与本地门禁 `scripts/check.py`。
- 禁止 Agent 在 PR 事件上或代 PR 自动调用检查工作流：不得为 PR 分支自动触发 Desktop checks，不得在创建或更新 PR 后以等待自动检查结果代替本地门禁，也不得调用 `github.event.pull_request` 等 PR 专属逻辑。
- 除非用户在当前任务中显式授权改变本规则，否则不得恢复、新增或绕过上述禁止；授权不推定到其他 PR、分支或工作流。

## 验证与交付

- 遵循[代码与注释](CONTRIBUTING.md#代码与注释)和[单元测试与回归](CONTRIBUTING.md#单元测试与回归)。先复现再修复。按贡献指南运行 `python3 scripts/check.py`，含格式、测试、Clippy、差异检查和更新日志 check、audit、preview、preview --stable。逐项核对发布以来的提交与日志。
- 对照路线图，只勾选已验证部分并去掉预计版本，部分完成则拆项并保留剩余版本。无对应项无需补写。
- 每次检查 [ChangeLog.md](ChangeLog.md)。按[待发布更新](CONTRIBUTING.md#待发布更新)在 Unreleased 逐条记录具体变化，格式为「- **具体标题**：说明」，标题最多 24 字，写明平台和限制，并按重要性从高到低排序（重要新功能与关键缺陷修复优先，其次是交互调整与性能优化，最后是启动、构建与依赖等维护项）。禁止合并独立变化、改写归档。纯 CI、测试、文档、格式或无行为变化的内部重构可豁免并说明。
- 每次提交前及交付前核对 `git status -sb`、`git diff`、`git diff --cached` 和未跟踪文件。只暂存任务相关差异，排除密钥、个人路径、真实流量记录与打包产物。
- 默认每项独立改动验证后立即本地提交，再开始下一项。配套测试、文档、路线图与日志同提交。按[提交规范](CONTRIBUTING.md#4-发起-pull-request)用小写类型和英文冒号加空格，如 `fix(ui): 修复窄窗截断`。不擅自改写历史。
- 说明变更、失败输入、实测平台、未覆盖场景与风险，区分单测、模拟、构建和真机。未经明确要求不改版本、归档、打标签、推送、合并、发布或对外留言。发版只用手动 Desktop release。

## 局部指南

按任务补读下表。即使工具不自动加载子目录指南，或改的是同名入口文件（如 src/service.rs），也适用对应指南。

| 范围 | 指南 |
| --- | --- |
| Rust、共享库、工作区 | [源码](src/AGENTS.md) |
| NSH、页面、控件 | [界面](src/ui/AGENTS.md) |
| 服务、会话与消息 | [服务](src/service/AGENTS.md) |
| 接管与恢复、平台封装 | [网络](src/network/AGENTS.md)、[平台](src/platform/AGENTS.md) |
|验证、打包与发布|[脚本](scripts/AGENTS.md)|

双前端（NSH `src/ui/` 与 CPUI `src/ui_cpui/`）同步规范见 [界面](src/ui/AGENTS.md)：共享令牌/ID/光栅只放 `src/ui_shared/`，改任一前端须同步另一前端或共享层，门禁含 `cargo check --no-default-features --features ui-cpui`。
