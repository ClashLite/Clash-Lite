# 参与 Clash Lite

欢迎提交 Bug 报告、文档修订、界面改进和性能优化。项目以 `main` 为主分支。较大的交互改动、协议变化或新增依赖，建议先在 [Issues](https://github.com/ClashLite/Clash-Lite/issues) 说明使用场景和代价。

## 1. 准备工作区

在 GitHub 上 Fork 仓库，按 [构建说明](docs/GUIDE.md#构建与启动) 安装依赖，再运行以下命令。将 YOUR-ACCOUNT 换成自己的用户名。

```sh
git clone https://github.com/YOUR-ACCOUNT/Clash-Lite.git
cd Clash-Lite
git remote add upstream https://github.com/ClashLite/Clash-Lite.git
git switch -c fix/short-description
cargo dev
```

首次运行会准备固定版本的 Concord 和地理数据。界面和后台在同一个进程里，保存源码会重启开发实例。请先阅读[架构说明](docs/ARCHITECTURE.md)，并使用独立测试配置。避免依赖本次开发实例维持日常网络。

开发前运行 `python3 scripts/doctor.py`，加 `--json` 可供工具读取。它检查 Git、固定工具链、仓库资源、本地 NSH 技能和当前目标目录下的默认 debug 监听锁。缺少关键依赖时报告 `BLOCKED` 并退出 2，提示项为 `WARN`，与 `OK` 一样退出 0。锁检查只反映采样时刻，其他目标目录或自定义构建配置中的实例需另行确认。它不启动客户端、不验证图形会话，也不授权系统测试。

新工作树运行 `cargo fetch --locked` 后，用 `python3 scripts/install_nsh_skills.py` 将 Cargo.lock 固定的 NSH 两份技能安装到 .agents/skills。安装只读本地 Git 对象，可离线重复执行。已有内容不一致会停止，可用 `--dest` 指定其他技能目录。

## 2. 设计与代码规范

### 界面

新增或修改界面前先阅读 [界面设计与组件复用指南](design.md)。共享组件的用法、交互约定和验证清单以该文档为准。

- 使用 NSH 和 `nsh/base` 的控件。界面在 [src/ui/mod.rs](src/ui/mod.rs)。优先复用现有组件和主题色，保持亮暗主题、边框和交互反馈一致。
- 依据可用宽度排版。设置页窄窗单列、宽窗分栏，节点和测试卡片随宽度调整列数。长文本可截断并提供查看方式，操作按钮和关键数值应完整可见。
- 输入框点击后显示光标，支持键盘焦点和取消操作。状态同时使用文字或图标，避免只靠颜色传达含义。为加载、空数据、失败和重试提供明确反馈。

### 界面文案与多语言

- 界面文字写在 [locales/](locales/) 的语言文件里，代码通过 `crate::i18n::t()` 读取，例如 `t().settings.network.title`。不要在 Rust 代码中直接写中文。单元测试会扫描 `src`，测试代码、注释和行尾标有 `// l10n: data` 的匹配数据除外。
- 键名用 snake_case，按页面或模块分组。占位符写作 `{name}`，生成的方法按出现顺序接收参数，例如 `t().files.usage(used, total)`。字面花括号写作 `{{` 和 `}}`。
- `zh-CN.json` 是基准语言。构建时会检查每份语言文件的键和占位符是否与基准一致，缺键、多键或占位符不同都会导致编译失败。系统语言没有对应翻译时回退到英文。
- 中文文案：启动、停止、重启写「服务」，「内核」只指 Concord 程序本身；写「代理组」，不写「策略组」；行内错误以句号结尾，提示气泡和按钮标签不加句号；括号用全角，例如「出站模式（规则）」。

新增语言时：

1. 复制 `locales/en.json` 为 `locales/<BCP 47 标签>.json`，例如 `ja.json` 或 `zh-TW.json`，翻译全部值，保留键名和占位符。
2. 把 `language.name` 改为该语言的自称，例如「日本語」。设置页的语言列表会自动出现新选项。
3. 运行提交前检查。构建失败时按提示补齐键或占位符，再在窄窗口和设置页确认长文本没有遮挡按钮。

### Rust 与资源占用

- 面板负责显示和发送操作，Rust 后台管理托盘、订阅、内核和网络状态。窗口和后台共用一个进程，关窗只隐藏界面，托盘和代理继续运行。禁止依赖打开的窗口执行定时任务。
- 避免在 UI 线程执行阻塞 I/O。长列表按可见范围渲染，缓存和重试应有边界。暂停或隐藏页面后停止无用刷新。新增常驻任务或依赖时说明必要性及内存、包体影响。
- 复用现有模块，平台差异用平台模块和 `cfg` 隔离。可恢复错误应返回并呈现给用户，避免对外部输入直接 `unwrap`。为 `unsafe` 写明安全前提及资源生命周期。依赖升级同步提交锁文件，并检查各目标平台。

### 代码与注释

- 每次修改围绕一个可验证的行为。先查已有组件、错误类型和平台封装，使用现有命名与格式。避免同时修改无关文件、引入通用框架或批量格式化。
- 注释说明设计原因、兼容条件、资源所有权或失败后必须保持的状态。直接从代码能读出的步骤无需复述。行为变化时同步更新相关注释和示例。
- 对外接口用文档注释说明调用约束、副作用和错误。每处新增的 `unsafe` 在调用附近用 `// SAFETY:` 说明实际满足的前提，包括指针有效期、线程约束或释放方式。
- 不把聊天过程、临时调试输出或个人路径写入源码。需要后续跟进的 TODO 写清触发条件，已有 Issue 时附编号。

### 单元测试与回归

- 修复缺陷时优先用能复现问题的最小输入写回归测试。在修复前确认失败原因，修复后验证输出或可观察状态。无法自动化时写出可重复的手工步骤。
- 按行为命名测试。相同逻辑的不同输入用表驱动，失败时标出案例。独立行为分开测，避免把发布文案、源码行号或私有实现细节当作断言依据。
- 解析与格式化覆盖正常、边界和兼容输入。涉及持久化、代理接管或升级时，还要验证失败回滚、重复执行及其他软件已修改状态的情况。
- 默认测试应离线、可并行且可重复。使用合成数据、临时目录和随机回环端口。需要安装内核、外网或修改系统设置的测试单独标明前提、清理流程和运行命令，用 `#[ignore = "..."]` 隔离。不得通过删断言或跳过失败案例让检查通过。

### 资源与仓库范围

- [icons/](icons/) 保存桌面应用、托盘和安装程序使用的图标。界面控件与网站标识仍放在 `assets/`。新增资源时核对引用、授权和重复内容，移动路径时检查构建脚本、开发监听、工作流及文档。macOS 应用图标使用自带白色底板的 `icon-macos.png`（macOS 27 会给四角透明的图标垫灰底），`icon.png` 供 README 使用，更新图形时两张同步。
- 性能实测结果放在 `docs/benchmarks/<日期>/`，保留原始样本、校验方法和复算步骤，避免随应用分发。临时计划和个人实验放到被忽略的 `.local/`。保留公开指南、依赖锁文件和第三方许可。
- 修改打包资源时运行 `python -m unittest scripts/test_packaging.py`，确认新文件未被忽略，并核对各平台实际使用的文件。

### 网络安全与恢复

- 将订阅视为不可信输入。控制接口、密钥及 TUN 生命周期由应用管理。关闭局域网共享时，检查全部监听地址，包括额外入站和 DNS。
- 更新先校验候选内容，保留可用旧版本；切换失败时回滚并报告真实状态。自动更新的下载、保存和应用失败都要限制重试频率。
- 系统代理使用实际监听端口，仅在设置仍归本实例管理时恢复备份。网络变更需覆盖端口冲突、重启失败、正常退出以及异常退出后的恢复。

使用 AI 协作时请一并阅读 [AGENTS.md](AGENTS.md)。维护者按相同标准评审人工与辅助生成的改动。

### 待发布更新

直接提交、分支和 PR 共用根目录 [ChangeLog.md](ChangeLog.md)。每一项具体的新增功能、交互调整、缺陷修复、性能优化和打包修复都要在 `## Unreleased` 单独写一行，注明适用平台和实验性限制。仅纯 CI、测试、文档、格式化或无运行行为变化的纯内部重构可豁免，说明原因即可。

```markdown
[Android]:
1. **下载提示**：下载时将转圈与百分比排在同一行。
2. **节点选择**：未连接时可预选节点。

[Windows]:
1. **系统代理**：修复切换网络后状态未刷新的问题。

[桌面端]:
1. **托盘菜单**：统一窗口恢复快捷操作。

[macOS、Linux]:
1. **托盘图标**：修复深色模式中图标对比度不足的问题。

[全平台]:
1. **订阅解析**：保留重名分组下的全部节点。
```

- **按平台归类**。单端可用 `[Android]:`、`[macOS]:`、`[Linux]:`、`[Windows]:`。影响三个桌面系统时用 `[桌面端]:`，四端共用时用 `[全平台]:`，其他组合用顿号逐一列出。只写一次。按实际可用范围判断，共享源码不一定影响所有平台。
- **简写**。解析器也识别 `[macos]:1.恢复菜单 2.修复图标` 和中文冒号。版本号里的小数点不拆分。建议在 Markdown 文件里用上面的分行格式，避免把方括号后的内容渲染成链接定义。
- **展示与兼容**。发布页按组展示。官网清单和客户端的 GitHub 备用通道只显示当前系统命中的组，例如 Windows 包含 Windows、桌面端、匹配的组合和全平台。应用仍可读取未分组的旧版本。历史不用补写。归档与撤销按「平台·标题」去重，现有 `- **Android·下载提示**：说明` 保持兼容，标题长度含平台。
- **逐条记录，不做大段汇总**：一次提交或一个大改版包含多个具体变更点时，应拆成多条独立条目，不要用「XX优化」「XX改版」把多件事揉成一整段。单条标题不超过 24 字（适配客户端更新弹窗标题解析），整行不超过 512 字（避免客户端截断），说明保持简明单点。
- **新增独立条目优先，仅修订同一条时沿用原题**：同一模块下新增另一项修复或子功能时，直接新增一行独立条目。只有修正或覆盖同一条具体变更本身时，才在待发布区内直接修改或删除原行；若该条已经预发布，则沿用原题写出最新结果。撤销仅在本周期预发布过的条目时写 `- **撤销·原标题**：说明`，预发布会展示撤销，正式版会排除该项。移除上个正式版已有的功能应单独写明移除行为。不要手动改写已归档版本。
- `python3 scripts/changelog.py check` 验证格式、重复标题、标题长度与单行上限，并提醒疑似合并多条变化的长条目。[CI](.github/workflows/ci.yml) 在 `main` 和 `Dev` 推送后结合提交差异检查是否遗漏更新日志。
- `python3 scripts/changelog.py audit` 列出自上次归档版本以来的代码/资源提交并对照 `## Unreleased` 条目数，方便逐条核对是否遗漏。
- `python3 scripts/changelog.py preview` 查看当前分支预发布增量。加 `--stable` 查看正式版汇总。合并时保留随功能合入的归档和待发布条目，解决版本文件冲突。只移植部分代码时将对应变化逐条写进待发布区。
- 并行任务可把各自条目写到 `.changes/<任务名>.md`（格式同 Unreleased 一行一条），集成时运行 `python3 scripts/change_fragments.py aggregate` 聚合进 `ChangeLog.md`；该命令可重复运行，标题完全一致跳过、说明不同则冲突拒绝写入，`--consume` 成功后删除片段。发布只读 `ChangeLog.md`，发版前先聚合。审计会把未聚合片段计入 Unreleased 数量。
- 预览版只归档当前分支的待发布条目。正式版合并上一个稳定版（含 `-fix`）之后、目标版本之前的预览条目和本次增量。按版本顺序保留每个「平台·标题」最后一次描述。允许没有新条目时转正，禁止空发布。历史 Alpha、Beta 快照保留原文。
- 发布计划和归档都要校验合并后的正文。缺失平台、同端重复、原样重放上一稳定版的条目或超出客户端显示限制时停止发布。按各端实际可见范围精简文案，确认编号连续、单行不超过 512 字、总长小于 16 KiB（UTF-8），Android 最多 8,000 字。使用 `python3 scripts/changelog.py notes --tag vX.Y.Z` 核对已归档公告。

### 组合检查

[CI](.github/workflows/ci.yml) 在 `main`、`Dev` 推送后按差异决定检查范围。只改 Android 或某一桌面平台时仅检查该端。桌面界面改动覆盖三种桌面平台，共享核心、通用依赖、未知路径或缺少基线时覆盖四端。纯文档改动只检查工作流规则和更新日志。推送不会打包或发布。

手动运行时先选 `scope`。用 `custom` 勾选多个平台，`auto` 对比上一次提交，`desktop` 覆盖桌面三端，`all` 覆盖四端。`coverage=default` 使用下表的默认目标，`coverage=all` 覆盖所选平台的全部架构和格式。

- `check` 只检查。`build` 打包验证并上传工作流产物。
- `full` 需要 `scope=all`，执行四端检查与全部构建，并汇集同一提交的三份桌面集成报告。Android 产物仍是 Dev。

### 单包验证

在 GitHub Actions 选择平台和分支。独立工作流默认只打下表中的一个包。`mode=check` 只运行检查，`mode=build` 验证并上传所选产物。架构或格式选 `all` 才会扩展相应维度。四个入口均无发布权限。

| 入口 | 默认 | 可选目标 |
| --- | --- | --- |
| [Windows](.github/workflows/windows.yml) | x64 EXE | x64、ARM64，EXE 或 ZIP |
| [macOS](.github/workflows/macos.yml) | ARM64 DMG | ARM64、Intel x64，DMG |
| [Linux](.github/workflows/linux.yml) | x64 DEB | x64、ARM64，DEB、RPM、AppImage、TAR.GZ 或 ZIP |
| [Android](.github/workflows/android.yml) | ARM64 Dev APK | arm64-v8a、armeabi-v7a、x86_64，R8 Dev 或 Debug |

用 `python3 scripts/android_ci.py plan --mode build --abi arm64-v8a --variant dev` 查看 Android 配置，本地构建步骤见[编译和复测](docs/ANDROID.md#编译和复测)。

用 `python3 scripts/desktop_ci.py plan --platform linux --arch arm64 --format deb` 查看将要构建的目标。把 `plan` 换成 `build`，在对应架构的本机生成安装包。默认输出到新目录 `verified/`，也可以通过 `--out` 指定空闲路径。选 `zip` 只保留便携包，选单种安装包只保留该格式。一次构建一组平台和架构，格式可选 `all`。

### 手动发布

在 Actions → [Release](.github/workflows/release.yml) → Run workflow 选择分支。推送分支或标签不会发版。默认 `preview` 使用 `continue` 延续当前预发布周期，默认渠道为 RC；只支持 RC 预发布和正式版。没有预发布周期时，明确选择 `patch`、`minor` 或 `major`。仅试打桌面包可选 `build` 和目标平台，此时勾选 `include_android` 可额外构建当前源码版本的 ARM64 Dev 包。预演和试打均不回写仓库。单独验证请使用[各平台入口](#单包验证)。

1. 从全仓库有效的 `v` 标签和当前 Cargo 版本中取最高版本。选择 `patch`、`minor`、`major` 提升对应数字并清零低位，配合 `rc` 从 1 开始，或直接发 `stable`。正式版之后请选择明确的递增类型。
2. 已有预发布时用 `continue` 延续版本。例如 `0.5.0-rc.3 → 0.5.0-rc.4 → 0.5.0`。同一版本不能退回更早的发布渠道。RC 表示代码冻结的候选发布，仅接收阻断性回归修复并用于验证四端安装包、升级与系统接管流程。构建和预演可用其他分支。包含正式签名的发布仅限 main。仅正式版设为 Latest。
3. `draft` 和 `publish` 均需 `all`。六个桌面目标与 Android ARM64使用同一提交和版本，不受 `include_android` 影响。按[发布矩阵](scripts/release_matrix.py)收齐 16 个桌面文件和 1 个正式 APK，复验签名、版本码、产物与校验和。任一目标失败均停止。工作流将 Cargo 版本和日志归档一并提交到来源分支，原子推送分支和标签，再上传草稿。回读草稿中的 17 个包和一份 `SHA256SUMS.txt`，逐项核对名称、大小和 SHA-256。仅 `publish` 公开发布。发布写入串行，构建期间分支前移会终止新发布。
4. 草稿会占用版本号。打标签后上传失败或要公开草稿时，从原分支手动选择 `publish`、`all`，在 `resume` 填完整标签。仅允许续发最新且尚未公开的版本。重新构建原标签提交，忽略递增类型和渠道，不会再次递增。完成后再开始下一版。
5. 管理员应为 `android-release` 和 `desktop-release` 设置受信任的审核人及分支限制，先审核待发提交与脚本。前者按[正式候选与签名隔离](docs/ANDROID.md#正式候选与签名隔离)签署 APK，后者仅在所有产物验证通过后写入标签和发布页。分支与标签保护规则需允许发布身份写入。工作流不会强推或绕过保护。
6. `publish` 先核对 `WEB_SYNC_TOKEN` 并检出 `ClashLite/ClashLite-web` 的 `main` 分支。该令牌需要官网仓库的内容读写权限。发布前合并四端的 `update.json`，保留旧仓库 0.6.2 ARM64 迁移记录。稳定版同步官网 `data/notes.json`，预览版保留稳定通道和官网稳定版日志。发布后推送官网数据，轮询回读清单并核对公开资产。

**只补 Android 包**。在 main 手动选择 `android`，`platforms` 保持 `all`，`resume` 填写当前发布标签。只接受从 main 发布、对应当前版本且尚无 APK 的公开发布。该模式检出标签原提交构建，使用 main 上的签名和校验脚本。它跳过桌面构建，输出 `ClashLite-android` 工件，不创建标签或改动 Release。复核签名和版本码后，经授权追加 APK 和 `SHA256SUMS-android.txt`，保留原桌面校验文件，更新下载表与官网并回读。

若 GitHub 已发布但官网同步失败，使用该版本原始的 17 个包和校验和文件。先核对官网最新分支，然后重新生成、审核并按授权提交官网数据。以下命令只生成文件和核对结果，不创建发布。

```sh
python3 scripts/update_manifest.py --unified --tag vX.Y.Z --dir artifacts --notes changes.md --merge ../ClashLite-web/update.json --output ../ClashLite-web/update.json --prune-dead
python3 scripts/site_notes.py --tag vX.Y.Z --notes changes.md --log ChangeLog.md --merge ../ClashLite-web/data/notes.json --output ../ClashLite-web/data/notes.json
```

创建标签前，脚本将 GitHub「本版更新」与归档逐条核对，并检查每个包的 `update.json` 仅包含该端适用的条目。正式发布时也核对官网合并结果和稳定版 `data/notes.json`。预览版不写入稳定版公告。

官网部署后，在包含该版归档的仓库根目录运行 `python3 scripts/release_status.py --unified --tag vX.Y.Z --check-notes`。脚本只读公开数据，不下载包体。退出码 0 表示匹配，1 表示失败，2 表示限流。仅核对附件和清单时省略 `--check-notes`，历史桌面版和单包迁移版再省略 `--unified`。按需用 `python3 scripts/update_manifest.py --unified --verify-live https://clashlite.github.io/ClashLite-web/update.json --expected ../ClashLite-web/update.json --tag vX.Y.Z` 比对完整清单。

经授权更正已发公告时，只同步指定版本的归档、GitHub「本版更新」、各平台清单的 `notes` 和官网稳定版公告。保留原标签、安装说明、版本码、附件和校验信息。更正后执行上述回读检查。

### 并行任务

运行 `python3 scripts/task_tree.py --branch task/example --root ../task-example -- --list` 从 HEAD 创建新分支和独立目录。进入输出的 worktree 修改文件，用输出的 target 和 data 路径分别设置 `CARGO_TARGET_DIR` 和 `CLASH_LITE_DATA_DIR`。临时目录使用同级 tmp。入口只调用离线检查，不启动客户端。任务标识用于区分检查进程，不保证桌面实例隔离。未指定 root 时用 `--keep` 保留临时工作树。分支不会自动删除。公共接口、锁文件、路线图和日志由集成人串行合并。只建/复核工作树不跑检查用 `--ensure-only`：已有 worktree 仅当登记分支、`<root>/worktree` 路径、target/data/tmp 布局与实例标识全匹配才复用，验证只读且保留未提交修改；分支已存在但无工作树时直接使用该分支，root 放在仓库内会被拒绝。

共享文件开工前先声明所有权（状态存于 git 公共目录、不进仓库）：`python3 scripts/file_ownership.py claim --owner <任务> <路径或目录或glob>...`，集成或换人时 `release` 释放自己的声明，`check` 在改动前只查冲突，`list` 查看全部登记。目录前缀覆盖其下文件、glob 按路径匹配；与他人重叠默认拒绝写入，`claim --force` 才接管并从原所有者摘除冲突声明。声明只防并行重复改同一文件，不替代集成人合并与复核。每个任务收尾生成脱敏验收报告：`python3 scripts/task_report.py --base <基线> --check <名>:pass --out <报告>.json`（有 `check.py --json` 输出时用 `--from-check-json <文件>` 转换步骤结果）。报告含分支、完整提交、范围与逐项结果，状态分 `complete`（全部通过）/ `partial`（含跳过或无检查）/ `failed`（任一失败）；`--verify <报告>` 复核结构与状态自洽。报告不含原始日志与凭据。集成阶段统一汇集三端报告：`python3 scripts/verify_integration.py --reports-dir <目录> --commit <完整SHA>`（也可在任意环境直接传三份报告文件路径）。它要求 Linux/Windows/macOS 各一份且无重复、同一提交/分支/基线/范围、均为 `complete` 且覆盖完整门禁核心步骤（fmt、ui-layer、unsafe-safety、clippy、cargo-test、doc-commands、changelog/diff），任一缺失、重复、失败或不一致退出码 1。[集成验收](.github/workflows/integration-acceptance.yml) 可手动填写完整提交 SHA 与所属分支，也可由 CI 的 `full` 模式调用：三端以同一提交完整历史检出（detached HEAD，分支经环境变量传给报告生成），跑 `check.py --json` 并用 `task_report.py --from-check-json` 生成报告上传，collect 任务下载汇集后运行上述命令；门禁失败时报告仍上传，由严格校验判失败。手工收集报告时须用相同 `--base` 生成以保证范围一致。

### 官网与生态同步

每次新增功能、修复缺陷、调整交互或发布版本，都按[官网与生态同步表](docs/WEBSITE_SYNC.md)检查影响。运行 `python3 scripts/check_website_sync.py`，交付时说明需同步的页面、数据或截图、验证结果和未完成项。无需同步也应简述理由。纯内部调整可豁免，不为通过检查制造无意义改动。正式介绍以已发布包为准，未发布功能只进入路线图或实验中心。官网写入、部署与客户端发布分别需要授权。

## 3. 提交前检查

运行 `python3 scripts/check_docs.py` 检查开发文档引用的 Python 脚本、桌面启动目标和忽略测试名称。完整检查已包含此项。它仅列出测试，Windows 专属测试在 Windows 上核对。

迭代时可用 `python3 scripts/check.py --changed --json`，加 `--base HEAD~1` 同时比较指定提交与 HEAD。先加 `--list` 可查看计划。无法定位测试、出现未知文件或定向匹配为零时回退完整检查。`TARGETED-OK` 仅表示定向测试通过。临时日志会遮盖常见凭据及主目录，分享前仍须核查。

在装有 Pillow 的 Python 环境中运行 `python3 scripts/check.py`。完整检查包括下列 Rust 和差异检查、离线脚本单测、更新日志校验与预览、暂存区差异检查。仅 `RESULT: PASS` 表示全部通过。使用 `--skip-*` 跳过步骤时返回 `PARTIAL`，环境阻塞时返回 `BLOCKED`，步骤失败或测试数为零时返回 `FAIL`，三者退出码均非零。`--list` 只列计划，不执行检查。

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
git diff --check
```

- **界面**　每次改动核对受影响页面在 640、860、1100 逻辑宽度、1× 和 2× 下的亮暗截图。按[截图指南](docs/GUIDE.md#界面截图核对)生成合成样例，另查双栏、键盘焦点和长文本。附脱敏前后截图，注明离屏渲染倍率或真机系统缩放。
- **后台与网络**　补充可重复的测试，优先使用临时目录、合成配置和随机回环端口。系统代理与 TUN 测试应在可恢复的隔离环境执行。说明失败路径以及如何验证退出恢复。
- **性能**　记录硬件、系统、内核版本、配置规模、采样方法和原始数值。标明是否包含面板、托盘及内核，区分回环吞吐与公网速度。采样脚本见 `scripts/bench/`。
- **隐私**　不要提交真实订阅地址、节点凭据、控制密钥、个人路径、用户目录或未经脱敏的日志。公开提交前检查 Git 作者邮箱，必要时使用 GitHub 提供的 noreply 地址。

### 升级 Concord 内核

1. 从 [Concord 上游发布页](https://github.com/ClashLite/concord/releases) 核对版本、发行说明、校验值和许可证。更新 [scripts/concord.lock](scripts/concord.lock) 首行版本，再逐项核对 Windows、Linux、macOS 的 x86_64 和 aarch64 文件名及 SHA-256。资产名中的版本将 `+` 替换为 `.`。同步更新 [Android 版本与提交](scripts/concord-android.lock)，首行版本与桌面一致，第二行按 `commit <40 位提交 SHA>` 记录对应源码。运行 [Android checks](.github/workflows/android.yml) 的全架构检查与打包，核对 CLI、JNI、Geo 及目标 API。若上游入口变化，调整 [Android 临时副本](scripts/android_compact.py) 和回归用例。同步检查 [打包逻辑](scripts/package.py) 和 [构建校验](build.rs)。不要提交二进制或跳过校验。
2. 将 `CLASHLITE_TEST_EXE` 设为本平台可信内核副本的绝对路径。先验证锁文件，再用临时订阅跑端口冲突、连接和 UDP/IPv6 回环测试。确认每条命令实际执行了对应测试。

   ```sh
   cargo test --locked --lib -- --ignored --exact service::tests::packaged_core_matches_pin
   cargo test --locked --lib -- --ignored --exact --test-threads=1 core::tests::live
   cargo test --locked --lib -- --ignored --exact --test-threads=1 core::tests::live_connections
   cargo test --locked --lib -- --ignored --exact --test-threads=1 core::tests::live_udp_and_ipv6_loopback
   ```

3. 在可恢复的独立系统中记录代理、网卡、路由和 DNS。用合成配置分别开启系统代理、TUN、两者同时开启，逐项测试单杀内核、托盘退出和强制结束测试进程树。单杀内核时核对自动重启及接管模式。退出后核对原代理、路由和 DNS，确认测试网卡消失、端口释放。每轮恢复快照，不用承担开发连接的客户端测试。
4. Linux 按 [桌面检查](.github/workflows/desktop.yml) 在私有命名空间运行 `scripts/test_linux_egress.py`，另用 `scripts/test_linux_recovery.py` 验证系统代理恢复。记录各平台实际结果、未测场景和回退版本。校验或恢复失败时保留复现步骤，恢复上一个已验证版本的完整锁文件并重新构建。

## 4. 发起 Pull Request

新增功能或修复问题时，先在[路线图](docs/ROADMAP.md)中查找对应项。实现并验证后勾选，部分完成则拆分记录。另按[待发布更新](#待发布更新)维护更新日志。

提交标题使用 `类型: 简短说明` 或 `类型(范围): 简短说明`，使用英文冒号和一个空格。类型使用小写的 `feat`、`fix`、`perf`、`refactor`、`style`、`docs`、`test`、`ci`、`build`、`chore`、`release` 或 `revert`。

将独立功能、清理和发布拆开评审。只暂存本次改动的文件，检查 `git diff --cached` 后提交。

```sh
git commit -m "fix(ui): 修复窄窗口下的文字截断"
git push -u origin HEAD
```

在 GitHub 点击 **Compare & pull request**，目标选择 `ClashLite/Clash-Lite` 的 `main`。按模板填写问题、改动、验证结果和已知限制。根据评审意见向同一分支追加提交即可。涉及桌面构建的检查配置见 [Desktop checks](.github/workflows/desktop.yml)。

PR 不自动触发检查工作流：`.github/workflows/` 下任何工作流均不得用 `pull_request`、`pull_request_target` 等 PR 事件触发（规则见根 [AGENTS.md](AGENTS.md#pr-自动检查)）。发起 PR 前请先在本地运行 `python3 scripts/check.py`。维护者可按需手动选择[单包验证](#单包验证)或[组合检查](#组合检查)。Agent 不得为 PR 自动调用检查工作流。

## 许可

提交贡献表示你有权提供这些内容，并同意按项目的 [PolyForm Noncommercial 1.0.0](LICENSE) 许可发布原创贡献。引入第三方代码、图标或数据时，请说明来源、授权范围及必要声明。无法确认授权时请先讨论。
