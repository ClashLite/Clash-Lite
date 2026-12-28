# Clash Lite 架构与界面开发

[返回首页](../README.md) · [提交 PR](../CONTRIBUTING.md)

## 为什么关闭窗口后仍能代理？

窗口、托盘和服务默认在同一个进程里（macOS 静默启动时优先拉起独立无 UI 常驻进程 `clashlite-agent`）。界面由 NSH 绘制。关掉窗口只隐藏界面，托盘、配置管理和代理内核仍然运行。再次从托盘打开时，窗口读到当前状态。只有托盘里的「退出」会停掉内核并结束进程。

| 组件 | 入口 | 生命周期与职责 |
| --- | --- | --- |
| 桌面界面 | [main.rs](../src/main.rs)、[ui/mod.rs](../src/ui/mod.rs)、[ui/](../src/ui/) | NSH 窗口和托盘。关窗隐藏，退出才结束进程 |
| 安卓端（实验性） | [crates/clashlite-android/](../crates/clashlite-android/src/lib.rs)、[shell_mobile.rs](../src/ui/shell_mobile.rs)、[android/java/](../android/java/)、[nsh.json](../nsh.json) | 挂载共享 NSH 界面与移动端底部导航壳，通过 JNI 与 `ClashLiteVpnService`、`VpnPermissionActivity`、`ClashLiteTileService` 及 `hev-socks5-tunnel` 协作；打包由 GitHub Actions 执行（[.github/workflows/android.yml](../.github/workflows/android.yml)） |
| 独立后台（macOS） | [agent_main.rs](../src/agent_main.rs) | 无 UI 依赖的 `clashlite-agent` 轻量托盘与常驻进程，通过本地域套接字与窗口通信 |
| 服务线程 | [service.rs](../src/service.rs)、[queries.rs](../src/service/queries.rs)、[catalog.rs](../src/service/catalog.rs)、[net.rs](../src/service/net.rs)、[lifecycle.rs](../src/service/lifecycle.rs)、[revive.rs](../src/service/revive.rs) | 串行执行启停和配置变更，协调异步工作，发布状态。内核意外退出时按退避自动重启 |
| 界面状态 | [session.rs](../src/session.rs)、[commands.rs](../src/commands.rs) | 把服务线程的状态交给窗口，并把点击变成 `Message` |
| 内核管理 | [core.rs](../src/core.rs)、[geo.rs](../src/geo.rs)、[platform/](../src/platform/) | 校验文件、准备独立运行目录、启动 Concord、读取流量并回收进程。Geo 数据优先用内核试加载过的更新，否则回退随包数据 |
| 网络接入 | [network.rs](../src/network.rs)、[Windows 实现](../src/network/windows.rs) | 管理系统代理、TUN、状态备份和恢复。macOS TUN 的授权和嵌入式会话见 [macos_tun.rs](../src/platform/macos_tun.rs)，Linux TUN 的 pkexec 授权和能力校验见 [linux_tun.rs](../src/platform/linux_tun.rs) |
| 数据与分流 | [subscriptions.rs](../src/subscriptions.rs)、[links.rs](../src/subscriptions/links.rs)、[routing.rs](../src/routing.rs) | 管理订阅快照，把节点分享链接转换成配置，并在生成配置时叠加每个订阅的规则覆盖、自定义规则、规则集和分组。被替换的内容按卡片保留有限的历史版本；移除的卡片随目录保留到下一次内容变更，期间可以撤销 |
| 迁移与首次引导 | [features/migration/](../src/features/migration/)、[features/onboarding/](../src/features/onboarding/)、[features/compat/](../src/features/compat/)、[legacy_store.rs](../src/legacy_store.rs) | 扫描其他客户端的备份并预览，经服务线程的原生恢复一次保存，留恢复点供撤销。首次引导是独立页面，驱动同一套迁移事务，不另存配置。兼容模块只做无状态的配置检查。早期实验版留下的工作台数据只读导出，不进入配置库 |
| 本机记录与诊断 | [traffic.rs](../src/traffic.rs)、[diagnose.rs](../src/diagnose.rs) | 按本机时区保存 90 天流量；一键诊断只输出状态和计数，不含链接、密钥和节点地址 |
| 界面语言 | [i18n.rs](../src/i18n.rs)、[build/i18n.rs](../build/i18n.rs)、[locales/](../locales/) | 构建时把语言文件生成带类型的文案表，运行时按设置或系统语言选择 |

应用流量由 Concord 直接转发。Windows 通过 Job Object 约束内核生命周期。运行中的转发子进程会尝试使用 HighQoS，保留显式调度策略。申请失败仍可正常启动。校验进程、托盘和面板不申请此策略。

## 三层职责

修改系统代理、TUN 或接管恢复时看 [network.rs](../src/network.rs) 和 [network/](../src/network/)。网络配置的业务校验、编辑和合成测试放在 [features/network/](../src/features/network/)，共享地区匹配放在 [regions.rs](../src/regions.rs)。页面输入、布局和交互反馈放在 [ui/features/network/](../src/ui/features/network/)。业务层不得引用 UI。

| 层 | 入口 | 职责与边界 |
| --- | --- | --- |
| 界面层 (NSH) | [ui/mod.rs](../src/ui/mod.rs)、[ui/](../src/ui/)、[shell.rs](../src/ui/shell.rs)、[shell_mobile.rs](../src/ui/shell_mobile.rs)、[pages/](../src/ui/pages/) | 桌面窗口、托盘或安卓底部导航壳、页面与控件；只维护输入草稿并发出 `Message`，不在界面线程等待内核、写配置或读大文件 |
| 服务层 (Rust 服务线程) | [service.rs](../src/service.rs)、[session.rs](../src/session.rs)、[commands.rs](../src/commands.rs)、[subscriptions.rs](../src/subscriptions.rs)、[routing.rs](../src/routing.rs)、[preferences.rs](../src/preferences.rs) | 串行执行启停与配置变更，生成运行配置，发布 `Status`；失败保留错误与恢复路径 |
| 内核与平台层 | [core.rs](../src/core.rs)、[network.rs](../src/network.rs)、[platform/](../src/platform/)、[geo.rs](../src/geo.rs) | 校验并启动 Concord、准备运行目录、回收进程；管理系统代理/TUN 与状态备份恢复，实际流量由 Concord 转发 |

## 控件索引

详规见 [design.md](../design.md#如何选择组件)，实现以 [components.rs](../src/ui/components.rs) 为准；先复用下表控件，页面私有视图才放 `src/ui/pages/<页面>.rs`。

| 需求 | 优先控件 | 参考页面 |
| --- | --- | --- |
| 卡片、标题、工具栏、分隔 | `card`、`card_tinted`、`section_header`、`toolbar`、`divider` | [dashboard.rs](../src/ui/dashboard.rs) |
| 主/次/无框/危险/耗时操作 | `primary_action`、`action`、`ghost_action`、`danger_action`、`task_action`、`compact` | [library.rs](../src/ui/pages/library.rs)、[home.rs](../src/ui/pages/home.rs) |
| 设置项、开关、跳转 | `setting_row`、`setting_switch`、`setting_toggle`、`setting_nav`、`switch`、`switch_tile`、`proxy_switch` | [settings.rs](../src/ui/pages/settings.rs)、[home.rs](../src/ui/pages/home.rs) |
| 选项切换、文本与搜索 | `segmented_bar`、`segment_button`、`dropdown`、`field`、`masked_field`、`search_field` | [settings.rs](../src/ui/pages/settings.rs)、[library.rs](../src/ui/pages/library.rs) |
| 弹窗与底部操作 | `modal_shell`、`dialog_footer` | [update.rs](../src/ui/pages/update.rs) |
| 状态、标签与一次性提示 | `status_dot`、`status_badge`、`tag`、`info_row`、`Inputs::notify` | [settings.rs](../src/ui/pages/settings.rs)、[logs.rs](../src/ui/pages/logs.rs) |

## 从一次点击到一次状态更新

以修改混合端口为例。正在使用代理时更换端口会重启内核，请在隔离环境验证。

1. [设置页](../src/ui/pages/settings.rs) 在窗口里维护输入草稿。用户确认后，通过 `Message::Set` 提交 [Change](../src/preferences.rs)。
2. 窗口把 `Message` 送进服务线程的通道。不要在界面线程里等待内核或写配置。
3. 服务线程检查变更，准备运行配置。内核管理模块检查端口可用性，根据用户偏好决定是否顺延，生成本地控制端口和随机密钥。
4. 运行中的配置需要重新启动时，服务线程协调内核与网络接入。新的 `Status` 回到窗口，页面按实际监听地址刷新。失败时要保留错误信息和恢复路径。

代理组和活动连接使用单独的请求与响应。连接页可见时才请求明细。控制密钥留在服务线程。

## NSH 界面如何构建

[App](../src/ui/mod.rs) 声明 NSH 窗口和托盘。关窗把窗口的 `open` 设为假，进程和托盘留着。托盘「退出」发送 `Message::Quit`。页面在 [shell.rs](../src/ui/shell.rs)（安卓端为 [shell_mobile.rs](../src/ui/shell_mobile.rs)）的 `page_body` 里按 [Page](../src/preferences.rs) 切换。首页卡片及可见性编辑见 [dashboard.rs](../src/ui/dashboard.rs)。新增页面时先扩展 `Page`，再接入侧栏。副作用只通过 `session::send` 进入服务线程。避免在渲染函数中扫描进程、读取大文件或等待网络。

## 界面语言

`build.rs` 读取 `locales/*.json`，生成 `Strings` 结构：普通文案是 `&'static str` 字段，带占位符的文案是方法。各语言的键和占位符必须与 `zh-CN.json` 一致，否则编译失败。服务启动时按 `files.json` 里的语言设置和环境变量选择语言；窗口打开后改用 NSH 读到的系统语言列表。匹配顺序是完整标签、仅语言部分，最后回退到英文。切换语言立即生效并重建托盘菜单。已经生成的状态文字和错误信息保持原语言，直到下一次刷新。新增语言的步骤见[贡献指南](../CONTRIBUTING.md#界面文案与多语言)。

## 验证边界

关窗后检查窗口是否隐藏、后台服务是否保留、托盘能否再次打开、现有连接是否继续传输。网络恢复要核对实际占用的端口及当前代理归属。若其他软件已接管设置，不能写回过期备份。测试分层和提交要求见[贡献指南](../CONTRIBUTING.md)。

## 多入口依赖图与共享库边界

当前 Cargo 工作区包含根包 `clashlite`（一个共享库目标加两个二进制目标）与九个独立 workspace crate（含安卓壳 `clashlite-android`）：

```mermaid
flowchart TD
    UI_BIN["clashlite (默认 ui 特性)"] --> UI["src/ui/* (main.rs 本地 mod ui) + NSH/image/resvg/qrcode"]
    UI_BIN --> LIB["clashlite 库 src/lib.rs (全部非 UI 模块: service/session/commands/subscriptions/routing/core/network/features 等)"]
    ANDROID_LIB["crates/clashlite-android (rlib, Android)"] --> UI
    ANDROID_LIB --> LIB
    ANDROID_LIB --> ANDROID_GLUE["android/java/* (VpnService/Permission/Tile) + hev-socks5-tunnel"]
    AGENT_BIN["clashlite-agent (--no-default-features, macOS)"] --> LIB
    UI --> LIB
    LIB --> COMPAT["crates/clashlite-compat (兼容筛查/差异/脱敏)"]
    LIB --> ENHANCE["crates/clashlite-enhance (配置增强运行期)"]
    LIB --> NODES["crates/clashlite-nodes (节点/分组编辑引擎)"]
    LIB --> MIGRATION["crates/clashlite-migration (迁移来源/ZIP/SQLite 解析)"]
    LIB --> COMMON["crates/clashlite-common (共享契约与编解码原语)"]
    LIB --> REGIONS["crates/clashlite-regions (零外部依赖地区匹配)"]
    LIB --> YAML["crates/clashlite-yaml (受限 YAML 前端)"]
    LIB --> JS["crates/clashlite-js (JS 子集解释器)"]
    ENHANCE --> COMMON
    ENHANCE --> JS
    NODES --> COMMON
    NODES --> REGIONS
    MIGRATION --> COMMON
```

- 根包的库目标由 `src/lib.rs` 提供，声明全部非 UI 模块（`ui` 不在库内）；`clashlite` 二进制入口 `src/main.rs` 只在本地声明 `mod ui` 并引用库，故改 UI 代码不强制重编库。二进制目标显式声明为 `clashlite`（`src/main.rs`，需 `ui` 特性）与 `clashlite-agent`（`src/agent_main.rs`）。
- `clashlite` 默认启用 `ui` 特性，链接 NSH、图片/二维码/SVG 渲染与各平台图形库；库内的 `qr` 模块同样只在该特性下编译。测试构建时库还装计数分配器（`session::alloc_probe`，见 `src/lib.rs` 的 `#[cfg(test)] #[global_allocator]`），发布二进制不装。
- `clashlite-agent` 通过 `--no-default-features --bin clashlite-agent` 裁剪全部 UI 与图形依赖（macOS 专属入口），仅链接共享库并复用服务、网络、订阅与平台层。
- 八个独立 crate 均为根包的路径依赖，不反向依赖根包，均可单独执行 `cargo test --locked -p <crate>`：
  - 基础叶 crate：`clashlite-regions`（零外部依赖）、`clashlite-yaml`（受限 YAML 前端）、`clashlite-js`（JS 子集解释器）、`clashlite-common`（共享特征契约、摘要与 raw DEFLATE 解码）。
  - 独立业务引擎 crate：`clashlite-compat`（兼容筛查、差异与脱敏）、`clashlite-enhance`（配置增强运行期与脚本执行）、`clashlite-nodes`（自定义节点与分组编辑引擎）、`clashlite-migration`（迁移来源分类、ZIP 读取与纯 Rust SQLite 解析）。
- `crates/clashlite-android`（`rlib`）通过 `#[path = "../../../src/ui/mod.rs"]` 直接挂载共享界面，并导出 `AndroidApp` 与 VPN/权限/磁贴 JNI 回调；在非 Android 目标上仅编译轻量的 `#[native_module("clashlite/android")]` 桩组件以供 `nsh-cli` 的宿主 `describe` 步骤与工作区检查使用。Android APK 打包统一在 GitHub Actions（[.github/workflows/android.yml](../.github/workflows/android.yml)）中执行，调用 [scripts/android.py](../scripts/android.py) 交叉编译 Bionic Concord、封装 Geo 数据 AAR，并通过 `nsh package --target android` 产出 `arm64-v8a` APK。

### Android 与桌面端的复用边界

移动端入口沿用 NSH 页面、会话消息和 Rust 后台。订阅解析、配置合并、规则生成、Concord 控制和失败回滚应在共享层修复。移动端布局集中在 `src/ui/shell_mobile.rs` 及共享页面的窄屏分支。平台差异优先用小型适配器，只有确实需要运行时选择多个实现时才引入工厂。

| 边界 | 当前实现与待验证项 |
| - | - |
| 内核 | Android 通过 `libconcord.so` 执行配置预检。启用 DNS 或含包名、UID 条件的配置由同版本 `libconcord_mobile.so` 运行，其他配置继续由命令行内核运行。两者复用 Rust 生成的配置、随机回环端口、控制密钥与控制器。 |
| 应用分类 | Android 读取 `assets/smart/android.yaml` 中的包名，复用桌面端分类顺序和国内、海外预设。规则仓库仅有桌面应用表，Android 独立更新域名库。 |
| 系统接管 | 包名白名单和黑名单控制哪些应用进入 VPN。隧道选择检查顶层规则、子规则和引用的内嵌规则集。引用可更新的远程 classical 规则集时也需保留应用识别能力。使用内嵌内核时，`ClashLiteVpnService` 将 TUN 描述符交给 Concord，由 Android 按连接查询 UID，唯一包名用于匹配应用规则。其余配置沿用 hev。切换配置时保留原接口直至新接口接管，启动失败则释放。 |
| 网络请求 | 远程订阅、智能分流和 Geo 下载使用 `platform::android::request`。带宽与连通性测试使用支持取消的 `probe_http`。响应解析、限制和错误分类留在共享层。 |
| 安装与升级 | 默认构建只生成 `app.clashlite.android`。旧版 `app.clashlite` 支持 API 26，NSH 候选包当前要求 API 29。使用 `build --upgrade-code` 和独立输出目录生成候选包时保留 Java 类名并隔离自动化权限。协作者可执行 `./scripts/check-android-upgrade.ps1 -ApkOnly -BaselineApk OLD.apk -CandidateApk NEW.apk`，仅从成品核对 0.1.2 证书、包名、递增版本码及最低 API 变化。签名环境的完整预检省略 `-ApkOnly`。证书通过也不能替代真机数据迁移验证。 |
| 系统兼容性 | `python scripts/android_audit.py APP.apk --framework-sdk 35` 使用本地 SDK 的 `api-versions.xml`，列出各 DEX 对 API 26 之后字段及方法的引用，包括继承调用。结合调用点检查版本分支。结果不包含反射和动态加载，也不判断代码路径是否执行。 |
| 旧版迁移 | 仅同包升级且没有 `files.json` 时读取旧偏好和 Android Keystore。校验所有订阅后统一保存，原偏好保持不变。远程链接使用新客户端的本地密钥加密，运行时 YAML 保存在应用私有目录。未支持的外部规则集或无法解析的目标会中止本次导入。正式签名的免卸载升级仍需在独立测试设备验证。 |

**回归验证顺序（待执行）**

1. 用合成节点和本地测试服务器提供同一份 YAML 的文件版与远程版。覆盖锚点、分组过滤、节点源、规则集、重名、超时与超限响应。对比两端生成的配置和实际载入结果，检查失败后原配置仍可用。
2. 用两个测试应用和可区分的测试出口分别验证 VPN 包含、排除、国内与海外规则、网站例外。记录实际出口及命中规则，区分通过 VPN 直连与绕过 VPN。仅在授权设备上开启测试 VPN。
3. 在不提供额外 curl 的 ARM64 真机上验证远程导入、自动更新、网络切换和后台恢复。分别记录包体、前后台 PSS 和帧耗时。构建通过只证明能打包。

## Windows NSH 本地补丁与升级步骤

根目录 [Cargo.toml](../Cargo.toml) 通过 `[patch."https://github.com/longbridge/nsh.git"]` 将 `nsh-platform-windows` 指向 `vendor/nsh-platform-windows/`。

- **相对上游 `longbridge/nsh@a0fceced` 的核心差异**：
  1. 隐藏窗口 30 秒后释放空闲图形设备，降低 Windows 托盘常驻时的 GPU 与专用工作集占用（见 `c8f0ac3`、`25592f4`）。
  2. `vendor/nsh-platform-windows/Cargo.toml` 补齐 `Win32_Networking_Connectivity` 特性以通过 Windows CI 编译（见 `8b03d12`）。
- **升级上游 NSH 时的验证步骤**：
  1. 同步更新根 `Cargo.toml` 中所有 `nsh-*` 依赖的 `rev` 及 `vendor/nsh-platform-windows/` 基线，将上述空闲设备释放补丁与特性项重新变基并核对最小差异。
  2. 在 Windows x64（及条件允许时 ARM64）运行 `cargo clippy --locked --all-targets -- -D warnings`、`cargo test --locked` 与离屏截图核对（亮暗主题、100%/200% 缩放）。
  3. 实测隐藏窗口超过 30 秒后再次打开窗口、拖动缩放及首页流量动画，确认无黑屏、崩溃或设备泄漏。

## 自研基础组件与开源库取舍

仓库中保留了若干纯 Rust 自研底层模块（合计约 1.1 万行）。其中多数是为控制安装包体积、零 C 工具链依赖、交叉编译稳定性和沙箱安全而做的刻意取舍，而非无意重造；后续维护或重构时应按以下结论决策，避免盲目引入重型依赖：

| 模块 | 规模 | 自研内容 | 对应开源库 | 决策与理由 |
| --- | ---: | --- | --- | --- |
| `crates/clashlite-nodes/src/regexlite.rs` | ~785 行 | 轻量正则引擎 | `regex-lite` / `regex` | **优先评估替换**：依赖树已包含 `regex`，官方 `regex-lite` 体积小且天然防 ReDoS，核对完语法边界后可替换。 |
| `crates/clashlite-yaml/src/` | ~2,728 行 | 带行列号与重复键诊断的 YAML 前端 | `saphyr-parser` / `yaml-rust2` | **可观望**：`serde_yaml` 不保留行列号与容错诊断；当前已独立成 crate 且运行稳定，如后续维护成本上升再评估换 `saphyr-parser`。 |
| `crates/clashlite-js/src/` | ~5,337 行 | JS 子集词法/语法/AST/解释器 | `boa_engine` / `rquickjs` | **保留**：`boa_engine` 显著增大二进制体积（+5–10 MB）与编译时间；`rquickjs` 引入 C 工具链且增加 ARM64 跨端复杂度；自研版自带步数与内存预算沙箱且体积仅数百 KB。 |
| `crates/clashlite-migration/src/sqlite.rs` | ~848 行 | 只读 SQLite B-Tree 解析器 | `rusqlite` (`bundled`) | **保留**：仅用于迁移导入只读外部客户端库；引入 `rusqlite` 会打包整套 C 版 SQLite3（+1.5 MB、编译变慢）。 |
| `crates/clashlite-migration/src/zip.rs` | ~303 行 | 只读 ZIP 解析器 | `zip` | **保留**：直接复用已有 `flate2` + `crc32fast`，比引入 `zip` 及其传递依赖更轻量。 |
| `src/features/migration/webdav.rs` | ~466 行 | WebDAV XML 与轻量 HTTP 客户端 | `reqwest` + `quick-xml` | **保留**：避免拉入 `reqwest`/`hyper` 重型 HTTP 生态。 |
| `src/cli.rs` / `src/i18n.rs` | ~152 / 339 行 | 参数解析与编译期强类型 i18n | `clap` / `rust-i18n` | **保留**：零运行时开销且体积最小。 |

## 模块与测试映射

先运行 `python3 scripts/check.py --changed --list --json` 查看实际计划。映射由 [check_changes.py](../scripts/check_changes.py) 维护。多处改动取并集，相同目标只跑一次。

| 变更范围 | 定向验证 | 回归入口 |
| --- | --- | --- |
| src/ui 下的页面、组件和测试 | ui:: | [页面交互](../src/ui/tests.rs)及控件内联测试 |
| src/service、src/network | service::、network:: | [服务](../src/service/tests.rs)、[接管恢复](../src/network/recovery_tests.rs) |
| src/features/network、src/subscriptions | features::network::、subscriptions:: | [业务校验](../src/features/network/tests.rs)及订阅子模块 |
| locales 下的 JSON | i18n:: | 编译期键和占位符校验及 [语言测试](../src/i18n.rs) |
| 已登记工作区成员的 src 下 Rust 源码 | cargo test --locked -p 包名 | 对应 crate 的单测与集成测试 |
| ChangeLog.md | 格式检查与脚本单测 | [日志测试](../scripts/test_changelog.py) |
| scripts 下的工具 | SCRIPT_TEST_MAP 对应的离线套件 | [检查入口](../scripts/check.py) |

顶层 Rust 入口、src 下的 mod.rs、未知路径、删除、重命名或零匹配回退完整检查。定向结果只用于迭代，不覆盖跨模块调用方和系统测试。
