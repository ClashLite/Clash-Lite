# Clash Lite 使用与开发手册

[返回首页](../README.md)

Clash Lite 是一款以低后台占用为目标的桌面代理客户端。Rust 管理托盘、窗口和网络，界面用 [NSH](https://nsh.dev/) 绘制，随包提供的 [Concord v0.1.0+3](https://github.com/concord-net/concord/releases/tag/v0.1.0%2B3) 负责转发。关闭窗口后，代理仍可继续工作。

[构建与启动](#构建与启动) · [架构与 UI 实现](ARCHITECTURE.md) · [贡献指南](../CONTRIBUTING.md) · [非商业许可](../LICENSE)

**源码公开，限非商业用途。** 欢迎个人使用、学习、修改和提交 PR。未经另行授权，请勿将 Clash Lite 原创代码用于盈利，例如售卖客户端、付费分发或作为收费代理服务的一部分提供。具体授权和例外见 [PolyForm Noncommercial 1.0.0](../LICENSE)。再分发请保留许可和 [必要声明](../NOTICE)。Concord、第三方依赖和数据分别遵循各自许可。

## 快速参与

使用 Rust 和 Python 3.9+，按[构建说明](#构建与启动)准备平台依赖，然后运行 `cargo dev`。首次启动需下载并校验内核和地理数据。Windows 有可用配置后默认尝试开启系统代理，已有代理正在使用时请先阅读 [Windows 网络接入](#windows-网络接入)。

想改界面可以从 [ui.rs](../src/ui.rs) 开始。欢迎从自己的 Fork 向 `master` 提交 PR，详见[本地验证、截图和评审流程](../CONTRIBUTING.md)。

旧版性能数据及复算步骤见[历史归档](../archive/README.md)。

## 功能

在首页打开「自定义首页」，可选择实时流量、当前订阅、策略组、网站连通性和网络保护等卡片。代理控制始终保留。设置页可修改主题、默认页面、端口及冲突时自动顺延选项。

订阅页按来源管理配置，每个本地文件或 HTTP(S) 链接对应一张卡片。首次导入自动选中，之后可切换、更新、重命名、更换来源或移除。旧版已选的文件会保留为本地订阅。更新会重读文件或重新下载，校验通过后才替换缓存。更换本地文件会同时保存名称。移除当前订阅会选中列表中第一份剩余配置，移除最后一份前需停止服务。

本地订阅点「编辑文件」进入内置 YAML / JSON 编辑器，支持行号、键盘选区、复制粘贴、撤销和规则模板。选择「保存并应用」会先校验，再写入原文件并更新订阅。校验失败或原文件已被其他程序修改时不写入。若后续应用失败，已保存的源文件与运行快照可能不同。「管理 → 更换本地文件」可单独替换来源。

在「规则」中按进程名或应用名称搜索，点「设置」或「修改」选择直连或代理组。没有代理组时可以选节点。Windows 读取运行进程和开始菜单快捷方式，支持常用中英文别名、输入完整 exe 名或选择程序文件。其他平台读取运行进程。仅匹配进程文件名，同名程序共用规则。规则按订阅保存在 files.json，优先于订阅内的规则，更新订阅时保留。若目标已被移除，请先更改或删除对应分流。

仅规则模式下进入 Clash Lite 且能识别来源进程的新连接会匹配。代理组按当前选择转发。保存分流会重启正在运行的服务并断开其现有连接。

规则页合并应用与订阅的 rules、sub-rules，勾号表示已有设置。下拉框可筛选全部、订阅已有、未设置和自定义。未设置按进程名判断，不推断复合规则的命中结果。进程名分流置于订阅规则之前，域名、端口、IP、MATCH 等常规规则可在浮窗更改目标，保留原位置和条件。后者只在订阅更新后作用域、序号和原文仍相同时保留。正则和复合规则可在本地文件编辑器修改。

连接页显示经过 Clash Lite 的活动连接，包括进程、目标地址、链路、命中规则、累计上传下载量和速率。搜索框按进程、域名和目标 IP 过滤。点击上传或下载的流量、速率表头，依次切换降序、升序和原始顺序。列表溢出时可拖动右侧滑块。右键已识别的进程，可为当前订阅设置直连、指定代理组或移除已有自定义规则。应用分流仅在规则模式生效，运行中保存会重启服务。首次采样的速率显示「—」。仅在连接页可见时请求明细，不保存历史记录。Windows 默认启用进程识别，订阅指定的 find-process-mode 优先，添加应用分流规则后强制启用。面板从本地 EXE 异步读取图标，无法获取时显示通用图标。

日志可按等级筛选。测试页支持 Apple、Microsoft、Google、GitHub、YouTube 和 X 的连通性检查。节点下载测速会产生实际流量。

启动后可在代理页切换规则、全局或直连模式，展开分组并选择节点。「测试延迟」显示连接耗时，下载速度请在测试页查看。

## 下载与更新

从 [GitHub Releases](https://github.com/ClashLite/Clash-Lite/releases/latest) 下载 Windows x64 安装程序（EXE）、macOS Apple Silicon 磁盘映像（DMG）/ 安装器（PKG）或 Linux x64 安装包（DEB / RPM）。升级前先从托盘退出旧版（Windows 安装程序也会在检测到旧版运行时提醒退出）。Windows 安装程序未签名。

使用便携版时，将 ZIP 或 Linux TAR.GZ 完整解压到新目录。Windows x64 启动 `clashlite.exe`，macOS Apple Silicon 打开 `Clash Lite.app`，Linux x64 运行 `./clashlite`（TAR.GZ 附带 `install-desktop.sh` / `uninstall-desktop.sh` 可选注册用户级桌面菜单图标）。macOS 仅做临时签名，未经 Apple 公证。Linux 使用 Ubuntu 24.04 构建。Windows 以外的平台暂未实测桌面交互。GitHub 自动提供的 Source code 仅含源码。

设置 → 版本与更新默认在启动约 15 秒后检查稳定版，此后每 24 小时检查一次。关闭自动检查后可手动检查。发现可用的新版本时，弹窗展示 GitHub 发布说明中的更新内容。选择「稍后提醒」后仍可在设置里查看。检查和下载优先使用 Clash Lite 当前的混合或 HTTP 端口，具体出口由内核模式和分流规则决定。没有可用端口时沿用 curl 默认网络环境。下载进度同时显示连接端口、已下载大小、总大小、百分比和实时速度。通过本地代理下载时，如果本次请求至少还有 4 MiB 要下载，连续 8 秒低于 256 KiB/s 会触发重连。断流和低速合计最多重连两次，最后一次允许慢速下载。重连仍遵循分流规则，不会改变代理组选择。关闭面板不影响下载，退出程序保留临时文件，下次检查时若版本、大小和 SHA-256 一致则自动续传。服务器不支持续传时从头下载。主动取消会删除进度。

Windows 优先下载同架构的 EXE 安装包。下载完成后可选「稍后安装」或「安装新版」。选择安装时会再次校验 SHA-256，通过后打开安装向导并退出当前程序，代理会暂时中断。安装版用户沿用原安装目录即可覆盖升级，无需先卸载。便携版用户运行安装包会另行安装，原便携目录仍会保留。安装完成页默认勾选「创建桌面快捷方式」和「安装完成后启动 Clash Lite」，可分别取消。静默安装不会自动启动。安装程序不会自动备份设置。

macOS 优先下载 DMG，退出旧版后将新版应用拖入「应用程序」替换。Linux 和缺少对应安装程序的版本使用 ZIP，校验后退出旧版并解压到新目录。

本地打包先运行 `python scripts/package.py` 生成并校验 ZIP（可用 `--verify` 单独校验已有 ZIP，`--skip-build` 复用已编译二进制，`--output-dir` 指定输出目录），再运行 `python scripts/installer.py` 生成当前平台的全部安装包（可用 `--formats` 选择子集，如 `deb,tar.gz` 或 `dmg`）。产物默认都在 `target/`。Windows 需要 Inno Setup 6，macOS 使用系统提供的 `sips`、`iconutil`、`hdiutil`、`pkgbuild` 和 `productbuild`，Linux 需要 `dpkg-deb`（DEB）和 `rpmbuild`（RPM），`TAR.GZ` 仅需 Python 标准库。运行 `python3 -m unittest scripts/test_packaging.py -v` 可离线验证打包与发布校验脚本。

维护者发布时将 `Cargo.toml` 与 `Cargo.lock` 的应用版本同步，准备 `docs/releases/vX.Y.Z.md` 更新说明，提交后推送对应的 `vX.Y.Z` 标签。[发布流程](../.github/workflows/release.yml) 在三种系统原生打包并运行打包测试与更新测试，发布前通过 `scripts/verify_release.py` 校验版本一致性、文件头魔数和完整性，成功后发布全平台安装包、便携包和 `SHA256SUMS.txt`。

## 实时开发

在仓库根目录运行以下命令，保持终端打开。开发启动器和打包脚本使用 Python 3.9+ 标准库，首次准备内核时从 GitHub 下载对应平台的官方构建，按 scripts/concord.lock 校验程序的 SHA-256。用户运行便携包无需 Python 或在线下载。

```sh
cargo dev
```

保存 `src/`、`assets/`、`icons/`、`build.rs`、`Cargo.toml` 或 `Cargo.lock` 后，编译成功会重启开发实例，并停止开发内核。编译失败时正在运行的实例继续工作，修复并保存后会重试。开发版使用独立的 `app.clashlite.nsh.dev/core` 数据目录和单实例标识。用 Ctrl+C 或托盘「退出」结束开发模式。修改开发启动器本身后需重新运行命令。

## 构建与启动

使用 rustup 安装 Rust，项目通过 rust-toolchain.toml 指定 1.100.1。无需 Node.js 或 WebView2。界面依赖 [NSH](https://nsh.dev/docs/installation) 的平台库。

- Windows 需要 MSVC C++ Build Tools、Windows SDK 和可用的图形驱动。
- macOS 需要完整 Xcode 和命令行工具。
- Linux 需要 GTK 4.14、状态通知图标和文件选择门户。Ubuntu 构建依赖见 [CI 配置](../.github/workflows/desktop.yml)。

```sh
python scripts/package.py
cargo run --locked --release -- --tray
cargo run --locked --release
```

打包命令输出到 target 目录，macOS 和 Linux 使用 python3。普通 cargo build 只构建客户端。Windows 请完整解压便携包，确保 clashlite.exe、concord.exe、GeoSite.dat 和 Country.mmdb 在同一目录。源码打包后也可直接运行 `target\release\clashlite.exe`。macOS 和 Linux 的构建输出为 `target/release/clashlite`。配色默认随系统切换。Linux 运行需要 GTK 4.14。

1. 在「订阅」中选择本地文件或粘贴链接。需要 UTF-8 编码的 Clash YAML，最大 8 MiB。远程导入使用系统 curl，建议使用 HTTPS。启动时只运行客户端同目录、摘要匹配的内核，忽略旧版保存的内核路径。Unix 上内核需要执行权限。
2. 有可用订阅时，程序启动或首次导入订阅后自动运行内核。手动停止后可在首页或托盘「更多」中重新启动。Windows 版可在首页选择接入方式。没有采样时速率显示为横线。
3. 关闭窗口只隐藏界面，托盘和内核继续运行。再次启动或单击托盘图标会打开窗口。托盘菜单可以切换出站模式、订阅、代理、系统代理、TUN，以及退出。切换或更新当前配置会重启本应用的内核，连接会短暂中断。若启动失败会尝试恢复旧配置。`--tray` 启动时不打开窗口，仍执行启动策略。

## macOS 网络接入

在首页、设置或菜单栏开启「系统代理」。管理员账户首次开启时会请求授权安装受限的本地代理助手 `/Library/PrivilegedHelperTools/app.clashlite.desktop.proxy`（root:admin，4750，仅校验来源进程与回环 HTTP/HTTPS 变更，不保存口令、不提供通用提权），安装后日常开关、退出和重开均无需重复验证。若撤销该助手或在非管理员账户下使用，恢复时仍会回退到单次系统授权并保留原设置，不会循环弹窗。Clash Lite 等本地端口可用后，才给当前网络位置中启用的 Wi-Fi 和以太网服务设置 HTTP 和 HTTPS 代理。若已有代理、PAC 或自动发现配置，会保留原设置并提示。

关闭窗口会继续代理。关掉开关、停止服务或退出应用时，逐项恢复仍指向 Clash Lite 的设置。若其他软件已修改其中一项，保留该项。异常退出后，下次启动会检查备份和端口归属。若要撤销系统代理助手授权，请先关闭系统代理或退出应用，再由管理员移除上述副本。

### macOS TUN（实验性）

首次从首页、设置或菜单栏打开 TUN 时，macOS 会请求管理员授权。授权期间原内核继续运行，取消后保留原服务。首次授权成功后需切换到有权限的内核，已有连接会短暂中断。之后开启和关闭 TUN 通过同一会话更新路由和 DNS，无需重启内核。切换路由仍可能影响正在传输的数据，使用前请检查其他 VPN 是否正在接管网络。

应用只在开关操作成功后保存 TUN 状态。关闭窗口不影响转发。正常退出再启动或手动停止后重新启动服务，会恢复上次的 TUN 选择。使用 `--local-once` 时本次跳过自动接管，不改写偏好。订阅不能自行开启 TUN。授权失效时保留本地服务，请手动开启 TUN 重新授权。

授权时会在 `/Library/PrivilegedHelperTools/app.clashlite.desktop.concord` 安装一份持久的 Concord 副本（root:admin，4750）。原始内核保留普通权限，用于校验配置。关闭 TUN 后，已授权的内核仍在运行，以便再次开启。重新启动时检查文件归属、权限及 SHA-256。内核版本变化或副本被移除后需要重新授权。若要撤销授权，请先从托盘退出，再由管理员移除上述副本。仅删除应用不会自动删除副本。

尚需在隔离的 Mac 上实测授权、虚拟网卡创建、路由和 DNS 恢复。请勿在依赖当前代理的工作环境中首次试用。

## Windows 网络接入

- Windows 默认尝试开启系统代理。关闭「设置 → 本地代理 → 启动时开启系统代理」后，内核照常运行，系统代理和 TUN 可在托盘独立开关。服务手动停止后，有可用订阅时点击托盘接入开关会先启动内核。已有手动代理或 PAC 时保留原设置，恢复未完成时暂停自动接管。开发启动器 `cargo dev` 的后台重启也遵循此设置。TUN 需手动开启。内核启动后，应用仍可手动连接 127.0.0.1 上的代理端口。订阅中的 TUN 设置不会触发网络接管。
- **系统代理** 通过 WinINet 修改当前用户的 LAN 代理，使用实际混合端口或 HTTP 端口。只支持 SOCKS 的配置需先指定混合端口。操作前在数据目录保存 proxy-restore.json，包含原代理标志、服务器和绕过列表。关闭系统代理、停止或正常退出时检查当前值，仅在仍与 Clash Lite 写入值一致时恢复。系统代理生效前会启动一个无窗口恢复进程。主程序被强制结束时，该进程通过匿名管道断开检测退出，并检查备份和当前设置后尝试恢复。若恢复进程单独退出，主程序会停止系统代理接管。若整棵进程树被结束或断电，下次启动后台时（含托盘启动）自动检查备份。备份分别记录实际接管端口和原系统代理状态，包括原开关。只有代理标志、服务器和绕过列表仍与本程序写入值一致，且能占用原回环端口时才恢复。绕过列表仅兼容一种等价变化，即在 `[::1]` 与 `<local>` 之间额外出现已被 `127.*` 覆盖的 `127.0.0.1`。设置已经变化或原端口已有服务应答时，清除旧备份，保留当前代理。备份损坏或无法确认端口状态时保留备份并暂停网络接管，下次启动再检查。恢复检查先于启动策略执行。
- **TUN** 需以管理员身份运行客户端。开启前请退出其他 VPN 或代理接管，Concord 会创建虚拟网卡并管理路由及 DNS。停用时先请求内核关闭 TUN，再释放进程。强制终止或驱动异常可能残留网络设置。已在 Windows 11 单机实测 TUN 接管和强制结束后的恢复，未覆盖双栈公网或其他驱动环境。
- 系统代理和 TUN 可独立开启或同时使用。关窗保留后台状态。主动重启或切换订阅时尝试恢复本次接入方式，期间网络可能中断或绕过代理。系统代理仅覆盖遵循该设置的应用。TUN 不保证所有系统进程、服务或受保护进程都能匹配进程名。

## 运行架构

```mermaid
flowchart LR
    UI["NSH 窗口和托盘"] <-->|"进程内通道"| Worker["后台服务线程"]
    Worker -->|"配置与控制"| Core["Concord 子进程"]
    Worker -->|"代理设置与恢复"| OS["系统网络设置"]
    Apps["应用流量"] -->|"本地端口或 TUN"| Core
    Core --> Dest["直连或代理节点"]
```

应用流量直接经过 Concord。窗口只接收显示所需的数据，关闭窗口不会销毁后台服务。详见[进程生命周期和端口修改流程](ARCHITECTURE.md)。

- `src/main.rs` 启动服务线程，并用 NSH 打开窗口和托盘。关闭窗口只隐藏界面。托盘和窗口把 `Message` 送进服务线程，服务线程把 `Status`、代理组和连接明细送回界面。控制密钥留在服务线程。
- [ui.rs](../src/ui.rs) 管理窗口和托盘，页面实现在 [ui/](../src/ui/) 下，首页卡片见 [dashboard.rs](../src/ui/dashboard.rs)。
- `src/service.rs` 在后台线程串行执行操作。只有该线程拥有 Concord 子进程。`src/core.rs` 负责校验、回环流量读取、退出检测和超时处理。
- `src/platform/` 使用 Windows 会话事件或 Unix 文件锁及本地域套接字实现单实例。Windows 额外使用 Job Object 处理异常退出。Unix 目前只保证正常退出时回收内核。图标来自 CrewPier-legacy。

## 配置边界

- 按发布标签和 SHA-256 固定 Concord，设置中只读显示版本。校验执行 concord -t -c，遇到会改变行为的 warning 时拒绝应用，保留旧配置。info 级提示允许通过。普通运行使用 concord run 和回环 REST API。macOS TUN 使用嵌入式会话及回环 REST API。未捆绑可选 Tailscale 动态库。

- 远程订阅在「订阅 → 管理」中可单独开启自动更新，默认关闭，开启后默认每 60 分钟更新，可填 1 至 10080 分钟。关闭面板后托盘仍会更新。到期后若应用未运行，下次启动会补查。内容相同时保留现有连接。更新失败后，本次运行内等待一个周期再试。
- 支持内嵌节点和规则，以及 HTTP(S) 和 inline 类型的 proxy-providers、rule-providers。外部源由 Concord 按配置获取，缓存路径由应用指定，不读取订阅引用的本地 file 源。请只导入可信来源。保留 mode、port、socks-port、mixed-port、ipv6、proxies、proxy-groups、rules、sub-rules、hosts、authentication、unified-delay、tcp-concurrent、find-process-mode 和 global-client-fingerprint。当订阅启用 DNS 且包含非空的 nameserver-policy 时，内核按域名使用指定的解析服务器，其他域名使用系统 DNS。不会打开订阅中的 DNS 监听端口。其余 DNS 配置、TUN、额外监听器、原控制接口和密钥不透传。依赖这些设置的配置可能行为不同。打包时下载固定版本的 GeoSite.dat 和 Country.mmdb，启动前校验并修复工作目录内缺失或不完整的数据文件。用户配置中的节点测速仍可能触发 Concord 自身的联网行为。
- 仅在回环地址监听。默认跟随配置中的端口，没有启用任何端口时使用混合端口 7890。设置中的自定义混合端口优先于 YAML。端口被占用时默认向后尝试最多 255 个端口，不超过 65535，并避开其他已配置端口。设置页显示实际地址。运行中保存不同的混合端口或切回跟随配置时，自动重启本应用管理的内核，连接会短暂中断。新配置失败时尝试恢复旧设置并显示结果。每次启动使用独立控制端口和 256 位随机密钥。原 YAML 不修改。
- 应用在平台本地数据目录的 `app.clashlite.desktop/core/files.json` 保存订阅地址、配置路径和偏好。Windows 写入远程链接时使用当前用户的 DPAPI 加密，其他平台按明文处理。此保护不覆盖配置快照。已导入的 YAML 快照存放在同级 profiles 目录。链接可能包含令牌，配置可能包含节点密码。Windows 根目录为 `%LOCALAPPDATA%`，macOS 为 `~/Library/Application Support`，Linux 为 `$XDG_DATA_HOME` 或 `~/.local/share`。内核工作目录在同一位置。Concord 使用隔离的 run-* 目录存放配置和临时控制密钥，正常停止时清理，强制终止可能留下文件。不要分享该目录。内核日志不转发。

## 测试

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

在隔离环境中将 CLASHLITE_TEST_EXE 指向可信的独立 Concord 副本，再单独运行回环测试。其他被忽略的测试可能涉及真实系统设置，运行前请逐项检查。

```sh
cargo test --locked core::tests::live -- --exact --ignored --test-threads=1
```

Windows 下运行 [scripts/bench/measure.ps1](../scripts/bench/measure.ps1) 可按父子进程汇总私有工作集。请在独立测试环境下依次采样纯托盘、启动内核、打开面板、关窗 30 秒及再次开关 10 次后的状态。请勿复用现有代理客户端的端口、配置和密钥。

仓库只跟踪版本校验清单和许可，不提交二进制文件、真实订阅或凭据。便携包包含未经修改的 Concord、GPL-3.0-or-later 许可及第三方声明、地理规则数据及来源说明。对外发布前应核对再分发许可及对应源码的提供方式。
