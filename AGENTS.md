# Clash Lite 编程助手指南

全仓库适用。先读 [贡献指南](CONTRIBUTING.md)，开始前说明目标行为和验证方式。只读审查停在结论，本地预览保留未暂存差异。

## 开始前

1. 运行 `python3 scripts/doctor.py --json`、`git status -sb`，区分已有修改，保留他人的暂存与未暂存工作。
2. 确认正在提供网络的实例。`cargo dev` 监听源码、资源和 Cargo 文件，保存会重启开发实例并停掉开发内核。有断网风险时先在隔离副本验证，同步前取得用户许可。
3. 未获明确授权，不切换系统代理、TUN、DNS 或结束在用客户端。不读取或展示无关用户配置。只用合成订阅、临时目录和随机回环端口。仅在可恢复的隔离环境点名运行具备前提的系统测试，禁止批量执行忽略测试。
4. 功能或修复先查[路线图](docs/ROADMAP.md)。按[架构说明](docs/ARCHITECTURE.md)定位模块、三层职责与控件，阅读相关实现和测试。

## 按任务查阅

- 桌面 NSH 界面先读 [design.md](design.md) 和[界面开发手册](docs/AGENT_TASKS.md#界面开发)，从 [ui/mod.rs](src/ui/mod.rs) 进入。紧凑控件按内容排版，同行网格卡片按钮统一、等高。手动操作和短暂状态统一用 `Inputs::notify` 顶部悬浮通知，每次仅一次，后台自动成功静默。校验、进度、持续故障与数据就地展示。
- 后台状态与网络操作归 Rust 服务管理，复用消息和恢复逻辑。桌面关窗只隐藏，托盘和代理继续，退出才停内核。网络接管先读 [network.rs](src/network.rs)。
- README、截图、平台表和内存图查[任务手册](docs/AGENT_TASKS.md)与对应 README。资源移动前查引用，归档后逐文件比对，不整体忽略 icons 或 docs。
- macOS 打包时 `.app` 签名不覆盖子组件。签应用前逐个按需 ad-hoc 签署 Contents/MacOS 下的辅助程序（含 concord、clashlite-agent），在 scripts/test_packaging.py 覆盖 Intel 等平台未签名输入。

## Android 开发

先查 [Android 开发与验收](docs/ANDROID.md)、[设计规范](design.md#android-架构与设计要求)和[复用边界](docs/ARCHITECTURE.md#android-与桌面端的复用边界)。与桌面端对照业务行为和失败回滚。手机端保留原生布局，仅暴露 Android 可执行的操作。

| 改动 | 入口与约束 |
| --- | --- |
| 订阅、规则、节点、测速、流量 | 先查共享 Rust 服务及业务 crate。通用缺陷在共享层复现并修复，同时验证桌面入口和关闭默认 UI 特性的库。禁止在 Kotlin 维护第二套解析或分流规则 |
| 页面和组件 | 从 [MainActivity](android/app/src/main/java/app/clashlite/MainActivity.kt) 进入。复用 [ui](android/app/src/main/java/app/clashlite/ui) 组件和主题，首页在 home，其余页面在 pages。文案与占位符同步更新 values 和 values-zh |
| 命令和状态 | 沿 [ServiceClient](android/app/src/main/java/app/clashlite/android/ServiceClient.kt) → Binder → [CoreService](android/app/src/main/java/app/clashlite/android/CoreService.kt) → [Android FFI](crates/clashlite-android-ffi/src) 核对。操作完成以服务快照为准。重绑、取消和切换订阅后丢弃过期响应 |
| 系统能力 | [系统适配](android/java/src/app/clashlite/android) 负责授权、TUN、包名与 UID、通知和磁贴。内核由 `:vpn` 管理，UI 离开后停止采样，保留用户连接。文件只读用户选定的文档。日志、测试和截图不得包含订阅凭据、完整 IP 或个人应用清单 |

### Android 验证与打包

1. 修改前查 [测试记录](docs/ANDROID.md#验收记录)，用合成输入复现。修改后执行对应的 Rust、JVM 或脚本用例，落到同一编号。区分离线用例、构建和真机结果，只有验收通过才能打勾。
2. 工作流或打包改动先跑 `python3 -m unittest scripts.test_check.WorkflowGuardTests scripts.test_android scripts.test_android_compact scripts.test_android_release`。按[构建说明](docs/ANDROID.md#compose-构建与迁移包)准备 Android 依赖，运行 Gradle 的 `:app:testDebugUnitTest` 和 `:app:lintDebug`。跳过 prepareEngine 的结果仅用于静态检查和 JVM 测试。实际 APK 须另验内核、Geo、签名、对齐和摘要。
3. ADB 先核对设备、包名和正在使用的 VPN。独立 Dev 使用 `app.clashlite.android`。未经授权不安装、清数据或接管流量。正式包 `app.clashlite` 覆盖升级需核对 0.1.2 证书、递增版本码、最低 API 与原数据，禁止用卸载绕过签名冲突。
4. [Android checks](.github/workflows/android.yml) 支持独立手动运行和 `android` 分支推送检查。`Dev` 与 `main` 使用同一套[按改动检查](.github/workflows/ci.yml)。最低系统统一为 Android 9（API 28），以 [Gradle 配置](android/gradle.properties)为准。推送只检查。正式发布只打 ARM64。独立 Dev / Debug 默认 ARM64，显式选择 all 才构建三种 ABI。普通 CI 只读，不用正式密钥。用户要求跳过 CI 时在提交消息中使用 `[skip ci]`。0.1.x 旧更新器无法筛选最低系统版本。仅授权的 0.6.2 双仓迁移可按[发布核对表](docs/ANDROID.md#062-更新发布)显式允许 API 26 升至 28，并告知 Android 8 用户保留旧版。日常预检仍拦截抬高最低系统要求的包。正式包、标签、跨分支合并和发布均需单独授权。

## PR 自动检查

- 禁止恢复或新增 PR 自动检查：任何 `.github/workflows/*.yml` 或 `*.yaml` 不得用 `pull_request`、`pull_request_target` 等 PR 事件触发检查、构建或发布，不得借单行、数组（流式序列）或多行块映射等 YAML 写法绕过此规则。[CI](.github/workflows/ci.yml) 统一接收 `main`、`Dev` 的 push，按改动只做检查。手动单包、组合与完整验收见[贡献指南](CONTRIBUTING.md#组合检查)。保留发布权限边界与本地门禁 `scripts/check.py`。
- 禁止 Agent 在 PR 事件上或代 PR 自动调用检查工作流：不得为 PR 分支自动触发 CI 或各平台检查，不得在创建或更新 PR 后以等待自动检查结果代替本地门禁，也不得调用 `github.event.pull_request` 等 PR 专属逻辑。
- 除非用户在当前任务中显式授权改变本规则，否则不得恢复、新增或绕过上述禁止；授权不推定到其他 PR、分支或工作流。

## 按平台记录更新

- 新写的 [待发布更新](CONTRIBUTING.md#待发布更新) 和 .changes 片段使用方括号平台分组，组内一项一行。例如 `[Android]:` 下写 `1. **下载提示**：显示百分比。`。新增变更加入对应组，发布脚本自动分类，平台由实际受影响的用户决定。
- 单端用 `[Android]:`、`[macOS]:`、`[Linux]:`、`[Windows]:`。三桌面系统共用写 `[桌面端]:`，四端共用写 `[全平台]:`。其他组合用 `[macOS、Linux]:` 等精确列出，一项只写一次。忽略英文大小写，兼容全角冒号、同一行多条编号以及现有「平台·标题」写法。
- 发版前同步上一次稳定发布的版本与归档，核对 `Unreleased`，避免重放已经发布的条目。正式版只汇总上一稳定版（含 `-fix`）之后、目标版本之前的预览条目与当前增量。运行 `python3 scripts/changelog.py preview --stable`，逐条复核从预览版继承的内容。禁止把缺少平台的条目默认当作全平台，禁止把桌面专属内容放入 Android。
- 按四端分别检查可见条目、顺序、编号和长度。单行最多 512 字，每端正文须小于 16 KiB（UTF-8），Android 另限 8,000 字。超限时精简文案，保留独立变化。对照 [发布核对步骤](CONTRIBUTING.md#手动发布) 校验 GitHub 公告、官网 `data/notes.json` 和 `update.json` 的每个包。改动分类逻辑时连同脚本和共享更新器的测试一起运行。
- 保留旧版无分组公告的读取能力，不批量回填历史。仅在用户授权更正某版公告时同步该版文案及归档，保留标签、版本码、下载链接、安装包与摘要，回读 GitHub 和官网确认生效。

## 官网与生态同步

每次新增功能、修复缺陷、调整交互或发布版本，都按[官网与生态同步表](docs/WEBSITE_SYNC.md)检查影响。运行 `python3 scripts/check_website_sync.py`，交付时说明需同步的页面、数据或截图、验证结果和未完成项。无需同步也应简述理由。纯内部调整可豁免，不为通过检查制造无意义改动。正式介绍以已发布包为准，未发布功能只进入路线图或实验中心。官网写入、部署与客户端发布分别需要授权。

## 验证与交付

- 遵循[代码与注释](CONTRIBUTING.md#代码与注释)和[单元测试与回归](CONTRIBUTING.md#单元测试与回归)。先复现再修复。按贡献指南运行 `python3 scripts/check.py`，含格式、测试、Clippy、差异检查和更新日志 check、audit、preview、preview --stable。逐项核对发布以来的提交与日志。
- 对照路线图，只勾选已验证部分并去掉预计版本，部分完成则拆项并保留剩余版本。无对应项无需补写。
- 每次检查 [ChangeLog.md](ChangeLog.md)。按[待发布更新](CONTRIBUTING.md#待发布更新)在 Unreleased 逐条记录具体变化，在适用平台分组内使用「1. **具体标题**：说明」，标题最多 24 字，写明平台和限制，并按重要性从高到低排序（重要新功能与关键缺陷修复优先，其次是交互调整与性能优化，最后是启动、构建与依赖等维护项）。禁止合并独立变化、改写归档。纯 CI、测试、文档、格式或无行为变化的内部重构可豁免并说明。
- 每次提交前及交付前核对 `git status -sb`、`git diff`、`git diff --cached` 和未跟踪文件。只暂存任务相关差异，排除密钥、个人路径、真实流量记录与打包产物。
- 默认每项独立改动验证后立即本地提交，再开始下一项。配套测试、文档、路线图与日志同提交。按[提交规范](CONTRIBUTING.md#4-发起-pull-request)用小写类型和英文冒号加空格，如 `fix(ui): 修复窄窗截断`。不擅自改写历史。
- 说明变更、失败输入、实测平台、未覆盖场景与风险，区分单测、模拟、构建和真机。未经明确要求不改版本、归档、打标签、推送、合并、发布或对外留言。四端发版只用手动 [Release](.github/workflows/release.yml)。先在独立签名环境核对 APK，再由发布环境回读全部产物。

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
