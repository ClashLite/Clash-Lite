# Clash Lite Android

Android 9 起支持安装（最低 API 28，目标 API 36）。Android 9 可以选择由 VPN 接管或排除的应用。为单个应用指定节点需要 Android 10 及以上。

| 要做的事 | 直达 |
| --- | --- |
| 查看进度 | [功能验收](#功能验收) · [发布前验收](#发布前验收) · [更新迁移](#062-更新迁移) |
| 构建与核对 APK | [日常 Dev](#编译和复测) · [单架构](#compose-单架构与低版本复核) · [构建矩阵](#062-构建矩阵) · [正式候选与分发](#062-更新发布) |
| 定位实现 | [桌面功能对照](#桌面功能对照) · [代码定位](#代码定位) · [架构边界](ARCHITECTURE.md#android-与桌面端的复用边界) · [组件规范](../design.md#android-架构与设计要求) |
| 复现问题 | [共享服务测试](#共享服务测试) · [订阅与协议](#订阅与协议回归) · [分流与连接](#分流与连接矩阵) · [真机回环](#真机回环) · [升级复核](#同包升级前的本地复核) |
| 核对结果 | [验收记录](#验收记录) · [性能复测](#性能复测) · [首版 Dev](#首版-dev) · [历史构建](#历史构建) |

## 当前进度

**功能通过 19/19，发布前验收通过 3/8。** M 表记录业务场景，R 表记录发布条件。首版 V 和早期界面 Z 的记录只供追溯。每项只在对应主表统计一次。

> **0.6.2 迁移仅适用于 Android 9 及以上 ARM64 设备。** 旧版 0.1.x 无法按最低 API 筛选安装包。Android 8 用户可能看到更新提示，系统会拒绝安装，请保留原版和数据。[查看迁移和核对步骤](#062-更新发布)

### 发布前验收

| 状态 | 编号 | 检查项 | 验收条件 | 原项 |
| --- | --- | --- | --- | --- |
| [x] | R01 | 构建矩阵与 CI | 按 ABI 核对资源、原生库、打包、压缩、摘要及产物。ARM64 首发，其他架构分别验证。按同一提交记录 CI 验收 | A1–A5 |
| [x] | R02 | 正式签名和版本 | [API 28 正式包](#062-更新发布)的包名、版本码和签名已核对。Dev 与正式版的包名和证书不同，仓库未跟踪签名材料 | G1 |
| [ ] | R03 | 无损迁移 | 隔离环境旧版加密订阅、节点、分流、主题和语言免卸载升级。验证幂等、失败回滚和外部规则重试 | G2 |
| [ ] | R04 | Android 9 兼容 | API 28 真机核对 Compose、JNI、内核、TUN、应用范围及包名规则降级。与 API 29 及以上系统的逐连接识别分开验证 | G5 |
| [x] | R05 | 0.6.2 包体 | API 28 ARM64 Release 实测 [28.02 MB](#062-更新发布)。已检查 R8、资源压缩、单 ABI 与 Baseline Profile | H1 |
| [x] | R05 | 新内核 Dev 包体 | Concord v0.1.1+5 的 [ARM64 压缩 Dev](#arm64-dev-包体复测) 经包体优化从 33,627,884 字节降至 28,517,364 字节。[本轮内存优化](#关闭界面与大列表复测) 后为 28,522,880 字节，仍达到 30 MB 目标 | H1 |
| [ ] | R05 | 新内核正式包体 | 正式签名后单独复测包体、证书和升级路径 | H1 |
| [ ] | R06 | 内存 | [1,200 节点复测](#关闭界面与大列表复测) 已连接双列末页合计 PSS 中位数 132,347 KiB，移除任务后仅剩 VPN 进程，47,028 KiB。开窗 ≤ 100 MB 和后台 ≤ 40 MB 均未达标 | H2、H3 |
| [x] | R07 | 60 Hz 采样 | [120 与 1,200 节点单双列](#24129pn74c-滚动对照)已记录两轮帧间隔、迟到、缓冲堆积与分页结果 | H4 |
| [ ] | R07 | 60 Hz 流畅度 | 合计 60.54 FPS。120 单列首轮为 59.66 FPS，最长间隔 131.82 ms，需复核迟到与堆积 | H4 |
| [ ] | R07 | 高刷滚动 | 测试窗口请求 120 Hz，系统实际仍分配 60 Hz。需在实际高刷模式下复测 | H4 |
| [ ] | R08 | 耗电 | [USB 供电短测](#vpn-回环传输)已记录断开、后台空闲与传输。无外接供电的 30 分钟三轮对照待测 | H5 |

### 功能验收

验收范围见[功能验证方法](#功能验证方法)和[设备记录](#062-真机与构建复核)。免测、模拟响应和未覆盖的协议见各行说明。

| 状态 | 编号 | 功能 | 已验证 |
| --- | --- | --- | --- |
| [x] | M01 | 应用目录、智能分流与规则修正 | 手机已验同名应用指派、网站改回应用、智能出口重选与取消、系统应用识别。卸载后删除指派、重装后重新识别和[行内选择](#062-真机与构建复核)均通过 |
| [x] | M02 | 分应用 VPN | [双机实测](#062-真机与构建复核)仅接管、排除、空名单拦截、共享 UID、卸载与重装。分别核对系统 UID 范围和回包 |
| [x] | M03 | 联网与 Geo | 真机离线解包、连接后按期更新、两库校验及重载，错误格式回退后国内和海外回包通过 |
| [x] | M04 | 出口信息与网络测试 | 真机核对切网、切节点、手动刷新、进出首页和冷启的查询次数，15 分钟加密缓存边界、诊断报告复制及浏览器保存打开通过。出口数据为回环合成响应 |
| [x] | M05 | 订阅兼容 | 本地与远程相同模板，锚点、合并、筛选、分组、节点源和规则集一致。重复名称、损坏配置和大小边界均已测 |
| [x] | M06 | 协议导入与连接 | [42 组输入](#订阅与协议回归)完成解析，40 组有正向回包。另验 15 组分享与订阅输入、更新失败保留原配置。OpenVPN、EasyTier 只验证加载和失败不直连 |
| [x] | M07 | 订阅管理与自动更新 | 已验批量更新、间隔、取消、失败重试、合并、额度与历史回退。[真机长文档另存、同名切换与重开、后台遮蔽及锁屏更新](#062-真机与构建复核) |
| [x] | M08 | 系统分享与文件导入 | 分享文本、附件及选取 YAML，取消、超限、超时、失效授权、重选和冷启均通过 |
| [x] | M09 | 扫码、图片与剪贴板 | 真机已验相机开启与退出释放、拒绝后选图、剪贴板主动粘贴、分享与取消、后台隐藏。扫码用合成帧核对内容 |
| [x] | M10 | 扩展、备份与恢复 | 真机验证 JS 子进程、系统选取与另存，回环 WebDAV 上传、冲突、取消、错误重试及空库恢复，重开后两份订阅仍在 |
| [x] | M11 | 首页与流量统计 | 真机验证双向回包、1 和 5 分钟曲线、7 和 30 天账本。合成昨日账本跨日加载，短时断开后冷启读数与磁盘一致，本地跨月复核通过 |
| [x] | M12 | 偏好与启动 | 搜索启动页、取消回常规，设置英文、深色、粉色和订阅启动页后冷启复核。恢复系统语言、主题、品牌蓝和首页后再次冷启通过 |
| [x] | M13 | 节点、分组与链式代理 | [1,200 节点、地区和排序](#节点排序与地区筛选)，列数重开、收藏、测速、自动选择。[真机](#062-真机与构建复核)连续编辑、撤销、过期确认、双跳、引用保护及删除后出口均已复核 |
| [x] | M14 | 连接管理 | 真机按线路筛选 54 条连接，48+6 分页，上传下载总量和速率各验升降序。暂停后加入第 55 条，恢复后可见。详情页 8 个非空字段逐项复制一致 |
| [x] | M15 | 日志与诊断 | 真机取消另存后重选，回读应用、内核、筛选和综合报告，逐条核对及脱敏检查通过 |
| [x] | M16 | 网络设置与系统入口 | 真机三种 DNS 模式、单条与批量策略、恢复例外、MTU、嗅探、端口回退及复制、系统入口通过 |
| [x] | M17 | 通知、磁贴与开机提醒 | 真机已验通知速率、切节点、停止、磁贴冷启和连点、拒绝后重试、锁屏触发及解锁后断开。开机提醒已验，断开后未自动连接 |
| [x] | M18 | 应用更新 | 真机核对公告、加速、进度和速率、取消、续传、摘要、同签名和异签名安装包。系统安装器取消后可再次安装。[来源迁移](#062-更新迁移) |
| [x] | M19 | 后台运行与故障恢复 | 实测界面与 VPN 分进程、掉线恢复、Wi-Fi 与蜂窝双向切换、界面进程回收重绑和 VPN 故障恢复。10 分钟锁屏和自然低内存回收按要求免测 |

### 0.6.2 更新迁移

已用 0.1.1–0.1.4 共用的更新解析代码回放 GitHub 和官网的线上响应。正式签名包的真机覆盖升级仍待验证。

<details>
<summary>M18 更新器验证、签名与真机升级待办</summary>

| 状态 | 归属 | 验收点 |
| --- | --- | --- |
| [x] | M18 | 用 0.1.1–0.1.4 的更新器和模拟响应，验证两个通道都能发现旧仓库的 0.6.2 |
| [x] | M18 | 新更新器只接受主仓库 APK。验证同版本桌面包、不同架构、翻页、摘要缺失和旧地址混入 |
| [x] | M18 | 离线回放官网清单和 GitHub 发布列表，验证预览版切回版本码更高的稳定版，拒绝旧版本码、缺少跨通道版本码和重复提示 |
| [x] | M18 | 官网清单副本演练仅列旧仓库的迁移包，后续版本切换主仓库。桌面记录和顺序不变，回读内容不一致时拒绝生成 |
| [x] | R02 | 对照公开 0.1.2、0.1.4 包，核对本机签名身份与两个包的证书、包名及版本码 |
| [x] | R02、R05 | 已核对 [API 28 正式包](#062-更新发布)的包名、版本码、证书、摘要与包体。[API 26 历史候选包](#062-正式候选包)仅留作对照 |
| [x] | R01 | [构建矩阵](#062-构建矩阵)已核对 `45266cf8` 三个 ABI 的 API 28 APK、审计报告及摘要 |
| [x] | R04 | 三份 API 28 APK 的清单、DEX、原生依赖与对齐检查通过，旧版入口均拒绝接收 |
| [ ] | R04 | Android 9 真机验证启动、VPN 授权、连通性、分应用范围及包名规则降级。Android 8.0、8.1 已停止支持 |
| [ ] | M18、R03 | 隔离 QA 包已验版本码 7 到 8 的原位迁移、订阅、选择、分流、偏好和回环请求。已验下一版发现与安装取消重试，待验最终签名版覆盖升级 |
| [x] | M18、R02 | [双仓回读](#062-更新发布)的 APK 逐字节相同。旧版稳定和预览通道均可从旧仓库或官网发现 0.6.2。正式包内更新地址为主仓库，官网清单保留两个入口 |
| [ ] | M18 | 正式版真机核对前台重新进入、系统回收后定时提醒、拒绝通知、切换通道和关闭自动检查 |

</details>

## 开发与构建

### 编译和复测

| 输入 | 版本或路径 |
| --- | --- |
| Android | 编译 SDK 37.2，Build Tools 36.0.0，NDK 27.2.12479018，JDK 17，`aarch64-linux-android` 工具链。测试与审计另保留 Android 35、36 的 SDK 和 Build Tools 35.0.0 |
| 构建 | Gradle Wrapper 9.4.1，AGP 9.2.0 内置 Kotlin，Compose 编译插件 2.4.21。设置 `ANDROID_HOME`、`ANDROID_NDK_HOME` 和 `JAVA_HOME`。准备脚本使用 Python 3.11 以上 |
| 组件 | 使用 [Android 工具链](../.github/actions/android-toolchain/action.yml) 锁定的 [Liquid Glass Compose](https://github.com/ershisiqiaomingyue/liquid-glass-compose) 提交。Gradle 组合构建使用源码模块，坐标中的 0.2.0 由该模块声明。APK 随附组件库的 LICENSE、NOTICE 和上游 MIT 许可 |
| 组件开发 | 可选用同一提交的 [liquid-glass-compose Skill](https://github.com/ershisiqiaomingyue/liquid-glass-compose/tree/main/skills/liquid-glass-compose)。将源码下的 `skills/liquid-glass-compose` 目录复制到项目的 `.agents/skills/` 即可。编译只依赖组件源码。页面继续调用 [ClashLite 共享控件](../design.md#android-共享组件索引) |
| 内核 | 使用 [Android checks](../.github/workflows/android.yml) 锁定的 Concord 源码、Android NDK 和两份离线 Geo。编译共享库需要 CMake、Ninja 与 libclang，压缩 Geo 需要 Python Brotli |
| 范围 | `app.clashlite.android` Dev，ARM64，最低 API 28，目标 API 36。与正式版隔离 |

在仓库根目录运行。将上游对应提交放到 `.local/concord-src`。首次构建使用新的输出目录，后续直接运行 `:app:assembleDebug`。升级最低系统或更换内核后重新准备 AAR。若遇到 `built for API 29 exceeds minSdk 28`，需替换旧内核，Gradle clean 不会重建 `android/libs` 下的 AAR。

```powershell
# 联调尚未推送的组件版本时，改用包含该提交的本地仓库路径作为克隆来源。
git clone --no-checkout https://github.com/ershisiqiaomingyue/liquid-glass-compose.git .local/liquid-glass-compose
git -C .local/liquid-glass-compose checkout --detach a8b88ab046905afc5b9a8e0d99f4a2016e5549ee
python -B scripts/android_compact.py --source .local/concord-src --abi arm64-v8a --out .local/dev-api28
if ($LASTEXITCODE) { throw "Dev Concord" }
python -B scripts/android.py prepare --compose --compact-geo --abi arm64-v8a --concord .local/dev-api28/concord
if ($LASTEXITCODE) { throw "Dev dependencies" }
.\android\gradlew.bat -p android :app:testDebugUnitTest :app:assembleDebug
if ($LASTEXITCODE) { throw "Dev APK" }
cargo test --locked -p clashlite-android-ffi --lib
cargo test --locked -p clashlite --no-default-features --features qr --lib
python -B -m unittest scripts.test_android
python -B android/tests/test_verify_device.py
```

产物位于 `android/app/build/outputs/apk/debug/app-debug.apk`。更换架构时使用[单架构构建及复核](#compose-单架构与低版本复核)，避免覆盖日常 AAR。比较体积前使用干净构建。构建会逐项核对打入 APK 的原生库与准备目录，阻止剥离符号或二次加工破坏内核摘要校验。

如需在关于页连续点击五次打开组件预览，可用 `-PclashLiteDebugAccessFile=<绝对路径>` 指定本机校验文件，Windows 默认读取 `%LOCALAPPDATA%/ClashLite-Signing/debug-access.txt`。文件仅有一行，由 Base64 编码的 16 字节随机盐和 32 字节派生值组成，中间用 `.` 分隔。派生算法为 PBKDF2-HMAC-SHA256，迭代 600,000 次。缺少校验值时不启用入口。校验值会随 APK 分发，仅用于限制本地组件演示，勿复用其他密码。校验文件、口令和签名密钥均不进仓库。

### Compose 构建与迁移包

- [Android checks](../.github/workflows/android.yml) 手动运行默认只打 ARM64 的压缩 Dev 包。`mode=check` 只检查，`mode=build` 在检查通过后打包。推送到 `android` 只检查 ARM64。`Dev` 和 `main` 由[组合检查](../CONTRIBUTING.md#组合检查)按改动决定是否调用 Android 检查。
- `abi` 可选 `arm64-v8a`、`armeabi-v7a`、`x86_64` 或 `all`。仅为选中的架构检查共享 Rust 与 FFI。共享服务及 FFI 的主机单测、Java 编译、JVM 单测和 Lint 每次运行一次。选择 `all` 时三种 APK 并行构建。
- `variant=dev` 使用 R8 测量变体，`variant=debug` 保留调试信息。两者都使用独立 Dev 身份和调试证书，每包附 API 28 审计、SHA-256 与文件大小。压缩 ARM64 Dev 超出 30,000,000 字节时在运行摘要显示警告，不影响上传。内核提交锁定在 [concord-android.lock](../scripts/concord-android.lock)。
- 环境使用 JDK 17、平台 35 和 36、构建工具 35.0.0、NDK 27.2.12479018、仓库 Rust 工具链和 Python Brotli。[ClashLite/concord](https://github.com/ClashLite/concord) 的 `v0.1.1+5` 对应 `97cb089a9871cfc993ff7aa70e43fe43ef8fdae6`。使用原始源码和空输出目录。
- 日常调试使用 Cargo 的 `preview` 配置。R8 测量包与正式升级包使用 `release` 编译 Rust 接口库。优化配置和应用身份分开，测量包使用 Dev 包名和调试证书，正式升级仍需核对同一份 Concord 共享库的摘要。
- 两个构建命令都在临时副本中适配 Concord 的桌面入口。Android 以应用 UID 运行，由系统 VPN 授权提供 TUN。适配器识别旧版 Unix 别名与新版统一的 `is_privileged` 导入，保持 `privileged: false`。导入缺失、重复或形式未知时停止构建。升级前对照[上游入口复查步骤](v1.0/sync.md#本次同步预演)用候选源码验证。
- Windows 编译 Concord 时，若 `sccache` 报 `os error 206`，脚本会在同一构建目录重试一次。只在重试子进程中清空 `RUSTC_WRAPPER`，保留原始诊断。其他错误或重试失败时停止打包。
- CLI 与 JNI 共用同一份 Concord 库，CLI 子进程和 VPN 进程的可写内存仍独立。Geo 根据 `scripts/geodata.lock` 校验后以 CLB1 压缩，展开上限 64 MiB。Compose 不下载或打包最低要求 API 29 的旧版备用转发库。
- 用 `-PclashLiteSharedCore=.local/shared/libconcord.so :app:assembleDebug` 复核同一套库和压缩 Geo，保留可调试的独立 Dev 身份。
- 先测独立 Dev 的首次启动、离线 Geo、订阅校验、脚本、VPN、应用分流与双栈 DNS。用同一 ABI、同一最低版本的测量 APK 读取库摘要，正式候选打包前后再次校验。正式包不混用日常 Dev 的生成目录。

<details>
<summary>复核 ARM64 测量包，生成未签名候选包</summary>

```powershell
python -B scripts/android.py prepare --compose --allow-missing-concord
if ($LASTEXITCODE) { throw "Android inputs" }
python -B scripts/android_compact.py --source .local/concord-src --abi arm64-v8a --out .local/shared
if ($LASTEXITCODE) { throw "Shared engine build failed" }
$core = '-PclashLiteSharedCore=.local/shared/libconcord.so'
& .\android\gradlew.bat -p android $core '-PclashLiteMeasureDev=true' :app:assembleMeasure
if ($LASTEXITCODE) { throw "Measure" }
Copy-Item -LiteralPath android/app/build/outputs/apk/measure/app-measure.apk -Destination .local/measure-arm64.apk
$digest = python -c "import hashlib,zipfile;print(hashlib.sha256(zipfile.ZipFile('.local/measure-arm64.apk').read('lib/arm64-v8a/libconcord_mobile.so')).hexdigest())"
if ($LASTEXITCODE) { throw "Library digest" }
& .\android\gradlew.bat -p android $core "-PclashLiteSharedDigest=$digest" '-PclashLiteUpgradeCode=8' :app:assembleRelease :app:lintRelease
if ($LASTEXITCODE) { throw "Candidate" }
```

未签名包在 `android/app/build/migration/arm64-v8a/outputs/apk/release/`。签名后对照 0.1.2 及上一正式版，复核包名、版本码、最低系统版本、证书、资源、ABI、对齐和最终摘要。不得向外分发未签名包、测量包或独立迁移测试包。

</details>

### 正式候选与签名隔离

日常 APK 使用独立开发身份。正式包使用 `app.clashlite`、Android 9（API 28）及以上，只发布 ARM64（arm64-v8a），版本码在稳定版和预览版之间持续递增。正式构建脚本为 [android_release.py](../scripts/android_release.py)。

正式构建将 Gradle 的 `versionCode` 传给 Rust 更新器。发布时从已核验的 APK 读取 `version_code` 写入官网清单，GitHub 发布说明中的 `clashlite-android-version-code` 注释提供同一数值。手工补包时也要从实际 APK 生成该字段，并用签名步骤确认的版本码补齐注释。旧迁移入口保持不变。

切回稳定通道时，预览版可以接收版本名更低、安装版本码更高的稳定包。例如 `0.7.0-alpha.2`（10）可以覆盖为 `0.6.3-fix`（11）。保留预览通道时不会因较低的版本名被切回稳定版。旧元数据没有版本码时，仅保留同通道的常规升版判断。安装前仍须验证实际 APK 的摘要、包名、签名、架构、最低系统和递增版本码。已发旧客户端的判定逻辑不会随官网变更。

| 命令 | 核对内容 |
| --- | --- |
| `baseline` | 从主仓库读取已发布的稳定版及预览版，跳过草稿与桌面独占版本。下载每个渠道最近的 ARM64 APK 并核对正式证书、包名、版本和 API，取较大版本码加一 |
| `build` | 复用 ARM64 Dev 包已测量的 Concord，生成未签名 APK 和 `candidate.json`。记录源码提交、ABI、版本、内核及 APK 内容摘要 |
| `sign` | 只读取一个 ARM64 候选目录，拒绝缺失或额外的架构并逐项复算记录。使用 v2/v3 签名，关闭会增加 JAR 条目的 v1 和生成独立文件的 v4。签名后复核 0.1.2 单签名证书、包名、版本、内核、Geo、基准配置、对齐与包内内容。检查全部通过才生成最终目录，失败即清理临时签名文件 |
| `verify` | 在无密钥的步骤中重新核对 ARM64 APK 和 API 28 兼容范围 |

在主仓库仅允许 main 分支的受保护环境 `android-release` 中放置 `CLASHLITE_KEYSTORE_BASE64`、`CLASHLITE_KEYSTORE_PASSWORD`、`CLASHLITE_KEY_ALIAS`。密钥库和签名项使用同一口令。只在签名步骤注入，禁止在构建、缓存、工件或日志中保留私钥。既有正式证书的 SHA-256 固定在校验代码中。请使用原证书，禁止因签名不符要求用户卸载。

本地验证时，在隔离副本中为指定提交生成 ARM64 候选包。补包操作见[手动发布](../CONTRIBUTING.md#手动发布)。使用一次性测试证书前先确认正式校验会拒绝它，仅在测试进程替换预期指纹。测试后删除临时密钥及签名副本。生产校验始终使用 0.1.2 证书。

| 已复核范围 | 结果 |
| --- | --- |
| 升级基线 | 主仓库已发布的 0.6.2 ARM64 包与公开摘要一致，版本码 8。缺少 Android 包的桌面预览版不参与计算 |
| 三架构签名 | ARM64、ARMv7、x86_64 的 Dev 与候选包内核分别一致。Build Tools 35、36、37 交叉验证 9 组 API 28 签名与包内文件。未使用正式私钥 |
| 异常输入 | 拒绝架构不全、同版本混入另一提交、非预期签名、错误版本码和签名后改包。中途失败不留下半套成品 |
| 仍待验证 | 受保护环境正式签名、旧正式版原位升级，以及 Android 9 真机。静态检查和测试证书不计作以上三项通过 |

### Compose 单架构与低版本复核

准备锁定版本的 Concord 源码、[构建环境](#编译和复测)及对应 Rust 标准库。按 [Compose 构建与迁移包](#compose-构建与迁移包)的共享库步骤构建，切换架构时同时修改 `--abi` 和 `-PclashLiteAbi`，每个架构使用独立输出目录。ARM64 的 APK 在 `android/app/build/outputs/apk/measure/`，其他架构在 `android/app/build/abi/<ABI>/outputs/apk/measure/`。

- 构建任务核对单一架构、原生库摘要、JNI 导出、DEX 版本和离线资源摘要。锁定的两份 Geo 以原文或 CLB1 压缩方式打包，均比较还原后的摘要。
- 审核脚本从 APK 清单获取最低 API，保留 26 至 29 四行依赖结果。加 `--declared-range` 时只要求声明范围内的必需符号齐全。省略它会同时检查更低版本的必需符号。运行时使用的第三方库也检查 16 KiB LOAD 对齐和 NDK 目标。
- Android 9 使用 Concord 接管 TUN，不打包声明最低 API 29 的备用转发库。内核、FFI、CMake 和清单均按 API 28 构建。AArch64 的 TLS 描述符可能没有未解析符号，应检查 PT_TLS 和 Android 编译版本标记。参见 [Android ELF TLS 支持](https://android.googlesource.com/platform/bionic/+/HEAD/android-changes-for-ndk-developers.md#elf-tls-available-for-api-level-29) 与 [DEX 版本](https://source.android.com/docs/core/runtime/dex-format)。
- x86_64 的 AndroidX 路径库标记节按 2 字节对齐，LLVM 直接解析会告警。回退读取 `.note.android.ident` 的完整十六进制数据，验证节名、偏移、长度、Android 标识及类型，样本为 API 21。无法识别的库列入 `unknown_build_api_libraries`，不得以空值推断支持。
- 原生依赖通过后仍要复核各系统的进程冷启动、TUN 交接、包名能力降级、授权与更新。静态结果不能代替设备结果。

### 包体与系统兼容性

```powershell
python -B scripts/android_audit.py --compose --declared-range --framework-sdk 36 .local/measure-arm64.apk
```

按 ZIP 条目压缩后的字节计，APK 总量含签名和 ZIP 元数据。逐库对照 NDK API 26–29 的直接导入，检查 ELF TLS、编译版本和 16 KiB 对齐。框架调用清单列出需要核对的系统版本判断。静态检查不能证明反射、间接依赖、内核回调或实际启动。

### ARM64 Dev 包体复测

以 `357289c` 为基线，使用同一批 API 28、ARM64、Concord v0.1.1+5（`97cb089`）、离线 Geo 资源和 Dev 签名。两次均使用 `scripts/android_ci.py build --variant dev` 的压缩构建，版本 0.6.3，版本码 5。普通调试包仍使用 `preview`。此组结果不代表正式签名包。

| ZIP 项目 | 基线字节 | 优化后字节 |
| --- | ---: | ---: |
| APK 总大小 | 33,627,884 | 28,517,364 |
| `libconcord_mobile.so` | 21,847,341 | 17,453,177 |
| `libclashlite_android_ffi.so` | 4,491,430 | 3,772,699 |
| `classes.dex` | 3,243,540 | 3,246,712 |
| 离线 Geo 合计 | 3,354,491 | 3,354,491 |

APK 缩小 5,110,520 字节（15.2%）。ARM64 内核仅调整八个包的大小优化和链接参数，保留原 TUN、网络栈、QUIC、TLS、加密与配置解析编译选项。压缩 Dev 和升级包的 Rust FFI 使用 `release`，包名与签名仍按构建类型隔离。两包各 418 项，文件名集合、两个 Geo 文件摘要和原生库函数导出均已对照。从 APK 提取两个 Geo 文件交给 Rust 解压，与原始数据逐字节一致。已检查 Baseline Profile、签名、16 KiB 对齐与 API 28 必需导入。未在 Android 9 真机运行。

| SHA-256 | 压缩 Dev APK |
| --- | --- |
| 基线 | `9b54e73461c533cf06ec9ab2cbc4b131535c40b92f6b1eda94c163437ce68e76` |
| 清理规则缓存前 | `2f1a06b84c7a8bb9fd8e891c3d992b1927c6a43dad9854c068100149b0a7ae20` |
| 优化后 | `032fa0966ecaba9f26990faf8ae393576b102db33346d4f9e74680386e1bf34b` |

### 0.6.2 构建矩阵

| 状态 | 核对项 | API 28 |
| --- | --- | --- |
| [x] | ARM64 本地 | 复用本机 Concord 的 R8 测量包，最低 API 28、目标 API 36。27,932,700 字节，SHA-256 前 12 位 `0e04599ef1f8`，审计未发现缺失的必需符号 |
| [x] | 旧版更新拦截 | 用这份 APK 分别生成旧版专用清单和混合清单，均被拒绝且原文件未变。API 26 样本仅验证最低版本识别，不发布 |
| [x] | 日常 Debug | 用 API 28 工具链重建 ARM64 Concord 和 AAR，普通 `:app:assembleDebug` 通过。包名 `app.clashlite.android`，旧版 Gradle 参数 26、29 均被拦截 |
| [x] | R01 远程 | [Android checks](https://github.com/ClashLite/Clash-Lite/actions/runs/52786944311) · `45266cf8`。三份产物逐一下载，核对归档和 APK 摘要、调试签名、DEX、Geo、Baseline Profile、JNI 和 16 KiB 对齐。复跑静态审计，最低版本范围内缺失必需符号为 0 |
| [ ] | R04 设备 | Android 9 的首次启动、系统授权、TUN、应用范围及包名规则降级待真机 |

| ABI | 最低 API | 原生库数 | R8 Dev APK 字节 | SHA-256 |
| --- | ---: | ---: | ---: | --- |
| arm64-v8a | 28 | 6 | 27,870,468 | `d45dd5b4f8025d92dcedfc7709d246c070e39d99318ca4f90cf861d7df711c3a` |
| armeabi-v7a | 28 | 6 | 25,205,284 | `096e2fd50af0cc24fbec9d92fd6a855c937dbbf50333ff66461db49870a084db` |
| x86_64 | 28 | 6 | 29,120,786 | `9fc47c5cb03e1392c6f775def0ff52a1ec71767bd5b495d05f22271a4b9792cf` |

### 0.6.2 更新发布

同一份正式签名的 ARM64 APK 随主仓库现有 `v0.6.2` 和旧仓库的过渡版本一起发布。0.1.x 只接受旧仓库下载地址，0.6.2 起只接受主仓库下载地址。后续更新清单继续保留旧入口。Android 8 不再支持，旧版仍可使用原有下载。

**[主仓库发布页](https://github.com/ClashLite/Clash-Lite/releases/tag/v0.6.2) · [旧版迁移入口](https://github.com/ClashLite/ClashLite-Android/releases/tag/v0.6.2) · [Android 构建源码](https://github.com/ClashLite/Clash-Lite/tree/3dbd564d72165938abdb721f47a3c3cf6f395f33) · [APK 校验文件](https://github.com/ClashLite/Clash-Lite/releases/download/v0.6.2/SHA256SUMS-android.txt)**

主仓库的桌面标签与 17 个原发布文件保持不变。Android 从 `main` 的 `3dbd564` 本地构建，旧仓库的迁移标签与该提交的源码树一致。两处公开下载均为 28,018,284 字节，SHA-256 为 `8aaa2aecc910fcb1eb7511ca467fe5b580044a738c25bf738582b2a15e681d09`。

<details>
<summary>正式包签名、构成和更新验证</summary>

- 包名 `app.clashlite`，版本码 8，最低 API 28，目标 API 36。签名 v2、v3 均通过，单一证书与 0.1.2（5）、0.1.4（7）一致。Dev 测量包使用 `app.clashlite.android`，Concord 库摘要与正式包相同。
- 仅含 `arm64-v8a`。已启用 R8 和资源压缩。包内 `baseline.prof` 和 `baseline.profm` 头部有效且未压缩，真机编译效果未测。
- [官网清单](https://clashlite.github.io/ClashLite-web/update.json)保留 28 条桌面记录及原顺序，新增主仓库和旧仓库两条 Android 记录。分别阻断 GitHub API 或官网清单，浏览器仍能选择主仓库 APK。旧版解析器在两个通道均能识别旧地址与对应摘要。

| APK 构成 | 字节 | 占比 |
| --- | ---: | ---: |
| 原生库 | 20,735,322 | 74.01% |
| 离线 Geo | 3,354,491 | 11.97% |
| DEX | 3,248,788 | 11.60% |
| 资源与其他 assets | 595,256 | 2.12% |
| 签名块 | 8,192 | 0.03% |
| 元数据、其他文件与 ZIP 开销 | 76,235 | 0.27% |

</details>

| 顺序 | 核对项 | 通过条件 |
| --- | --- | --- |
| 1 | 构建 | 合入 `main` 后构建 `app.clashlite`，版本码 8，最低 API 28。使用同一提交的 Dev 测量包核对内核摘要。已发布的桌面标签保持不变，在发布说明标明 Android 源码提交和未验项 |
| 2 | 签名 | [升级预检](../scripts/check-android-upgrade.ps1)默认拒绝升高最低 API。仅本次双仓迁移使用 `-Android9Handoff`，核对 0.1.2 与 0.1.4 的签名、包名、版本码、ARM64 和 API 26 → 28。禁止卸载绕过签名检查 |
| 3 | 下载 | 回读两仓 `ClashLite-0.6.2-android-arm64-v8a.apk`。核对签名、文件长度和 SHA-256。保留现有桌面文件及摘要 |
| 4 | 官网 | [清单工具](../scripts/update_manifest.py) 用 `--android --tag v0.6.2 --dir <主仓下载目录> --sums <主仓下载目录>/SHA256SUMS-android.txt --legacy-apk <旧仓下载文件> --android9-handoff --merge <原清单> --output <新清单>`。要求两份 APK 相同，桌面记录和顺序不变。用 `--verify-live` 回读官网，并复核两个通道 |
| 5 | 设备 | 正式签名包需另验原位升级、安装拒绝和重试、冷启、历史数据、分流与真实回包。签名和清单通过不能替代设备验证 |

开启自动检查后，正式版每次回到前台且服务就绪时检查一次。持续运行时沿用共享更新器的三小时间隔，服务进程被回收后由 [JobScheduler](https://developer.android.com/reference/android/app/job/JobInfo.Builder) 在联网时定期调度，执行时间由系统决定。后台任务仅查版本，不启动 VPN，不自动下载或安装。通知需系统允许，关闭自动检查后取消任务和已有提醒。Dev 不启用正式更新。

## 桌面功能对照

对照桌面 [Dev 4412225](https://github.com/ClashLite/Clash-Lite/tree/44122257ca31a24223403d939a4aafd90704c279) 和 [main f2d2bcf](https://github.com/ClashLite/Clash-Lite/tree/f2d2bcfa5337dd4f6e7fb2e98eba83e61d541120)。复用 Rust 业务，以输入、持久化、实际请求和失败恢复判断一致性。界面沿用 Android 设计。完成状态只记在[功能验收表](#功能验收)。

### 重点功能与验证

<details>
<summary>按功能查找移动端验证方法和已知边界</summary>

| 编号 | 桌面功能 | Android 验收 | 进展 |
| --- | --- | --- | --- |
| M01 | 新建智能分流、切换方案与选择出口 | 新建默认启用每日更新、预设优先和可用的应用规则，预设 DNS 默认关。切换国内与回国方向须重选出口。区分跟随分组、固定出口、失效目标，显示规则来源和检查时间 | [共享默认值、完整目标和实际出口已测](#分流与连接矩阵)，待手机复核 |
| M16 | DNS 可选跟随配置、加密、自定义，一次保存 | 三种模式切换只提交一次。离开自定义保留已保存内容，旧版两个开关都开时自定义优先。无效输入、过期保存或写入失败保留旧配置 | [服务回归通过](#网络配置与-dns)，待手机验证 |
| M16 | DNS 策略和 Fake-IP 过滤 | 主备各 8 项，策略和过滤各 64 项。支持策略逐条和批量编辑、错误定位、查看与恢复内置过滤。跟随模式由订阅和智能规则决定，加密模式展示内核实际预设 | 解析和定位已测，待手机编辑 |
| M16 | 区分实际监听与配置端口，复制监听地址 | 运行中仅复制实际回环地址，回退时也显示配置值。停机无伪造监听，运行中不能改端口 | 实测混合与 SOCKS 并存，待手机复制 |
| M13 | 延迟排序、地区统计与搜索 | 使用同一组查询、排序与地区函数。相同延迟按配置原顺序，超时排在未测前。手机继续支持地区别名搜索和首页当前节点置顶 | [120 节点混合排序与地区统计已测](#节点排序与地区筛选)，待手机复核 |
| M13 | 单列与卡片布局偏好 | 退出重进及冷启保留列数。切换布局不改变当前组、选中节点和出口 | 已写入本地偏好，待手机重开 |
| M14 | 连接上下行速率、累计量排序、详情及复制 | 先筛选和排序，再分页。详情按连接编号显示来源、目的、规则、链路、时间和传输量。重连不对新连接执行旧操作 | [真机 54 条连接、两页排序和 8 项复制通过](#062-真机与构建复核) |
| M04 | 一键网络诊断与复制报告 | 主动检查内核、监听、VPN、解析、代理访问和近期错误。区分未测、异常和可用。报告脱敏，跳过桌面进程环境变量 | [实测解析成功而访问失败](#网络诊断与浏览器检测)，待手机核对 VPN 状态和复制 |
| M04 | 浏览器隐私检测 | 由用户在外部浏览器主动运行。明确检测对象是浏览器所在的分流路径。未经操作不访问外部检测服务 | [桌面共用检查页的离线测试通过](#网络诊断与浏览器检测)，待手机选取和打开文件 |
| M15 | 导出当前来源全部日志 | 分来源导出与导出筛选结果、综合诊断分开。保留 Android 脱敏规则，不写入地址、凭据或原始错误正文 | [两种来源均已实测](#日志导出)，待系统选取与取消 |

</details>

### 复用与平台适配

<details>
<summary>共享能力、移动端入口和平台限制</summary>

| 编号 | 桌面能力 | Android 实现和核对方式 |
| --- | --- | --- |
| M01、M02 | 程序、网站、原规则修改，规则优先级 | 规则目标和匹配引擎共用。程序用安装包名，系统 VPN 按 UID 接管。分别验证同名、共享 UID、未安装与未接管 |
| M03 | HTTP、Geo 维护、智能规则更新 | 移动传输适配系统网络。通过内置数据离线首启，更新失败保留上次有效状态 |
| M04、M11 | 出口、测速、站点、流媒体、流量统计 | 地区、评分和流量口径共用。出口按手机网络和实际节点隔离。手机站点测试可单独指定线路，流媒体仍用内核 |
| M05、M06、M08、M09 | 文件、链接、二维码和分享 | 共用解析、协议和去重逻辑。系统选择器、分享 Intent、前台相机和主动粘贴负责输入。见[协议范围](#订阅与协议回归) |
| M07 | 更新、取消、重试、合并、版本、编辑、排序和历史 | 走订阅服务，失败和并发冲突不覆盖有效内容。锁屏和服务存活情况分开记录 |
| M10 | YAML、脚本、配置检查、迁移、备份与 WebDAV | 复用共享扩展和归档。用系统文档授权代替文件路径，预览、确认、取消和回滚按实际落盘结果验收 |
| M12 | 语言、主题、组件风格、启动页与搜索 | 保存至 Android 偏好。验收查找和重启恢复，不比对样式 |
| M13 | 自动选择、负载均衡、手选、测速、收藏、分组与链式代理 | 共用节点类型和选择语义。用真实回包验证固定、解除、编辑、删除和多跳。测速不自动切换，除非用户勾选 |
| M14、M15 | 连接筛选、暂停、断开、转规则、日志过滤与复制 | 历史行只属于对应订阅和内核。连接转规则基于可验证的包名或域名。日志采集与显示过滤分开 |
| M16 | IPv6、嗅探、DNS 例外、端口回退、TUN | 复用配置和校验，系统授权和路由交给 VpnService。运行中的监听和接管名单受保护 |
| M17、M19 | 后台运行、快速切换、崩溃恢复与开机行为 | 通知和快捷磁贴承担控制，开机提醒按系统权限提供。断开后不自行重获 VPN 授权 |
| M18 | 通道、版本、公告、加速、下载、校验和安装 | 共用更新策略，按 Android 包名、版本码、ABI 和签名校验。正式安装链单独验证 |

</details>

### 桌面专属

窗口、停靠栏、托盘、全局热键、终端代理变量、系统代理绕过列表、Windows 便携目录和提权助手不计入 Android 功能。局域网共享按手机产品要求关闭。桌面 UI 分支清理属于维护工作。

### 代码定位

<details>
<summary>业务操作</summary>

| 清单 | 桌面操作 | Android 调用与边界 |
| --- | --- | --- |
| M07、M09 | `Import`、`Paste` | 文件、分享、二维码、链接经确认进入同一订阅服务。大文件从系统选择器流式写入私有目录 |
| M07 | `Update`、`UpdateAll`、`UpdateMany` | 手动、批量及只重试失败项。取消走 `Message::CancelUpdates`，定时刷新由服务调度 |
| M07 | `Merge`、`Select`、`Remove`、`UndoRemove` | 合并重名节点、订阅切换、删除与撤销。按删除编号核对同名订阅、重复删除和写入失败，服务清理文件前必须先保存 |
| M07、M10 | `RestoreVersion`、`SaveVersionAs`、`SaveLocalCopy` | 版本使用实际摘要，远程订阅可复制为本地文件。原始链接默认遮蔽 |
| M07 | `SaveLocal`、`SaveDraftAs` | 文档按页读写，使用原文摘要防止覆盖并发修改。复用桌面换行、差异、校验、历史和回退逻辑 |
| M07、M10 | `Reorder`、`Patch`、`Edit` | 订阅顺序、补丁、名称与更新参数走 `profile_options`。核对[代理更新、实际出口和冷启动](#订阅编辑撤销与冷启动) |
| M01、M02 | `Route`、`Site`、`Retarget`、`ConvertSiteToApp` | 应用、网站、连接和原规则选择同一套目标，按订阅与版本提交。[同名隔离、失效保护和精确包名查询](#应用目录与规则变更)在共享服务和目录层验证。接管名单在系统 VPN 层独立生效 |
| M01、M10、M13 | `Custom`、`Smart`、`RefreshSmart` | 自建分组、链式代理与智能分流走路由服务。按国内、回国、原规则分别核对 |
| M11、M13 | `Refresh`、`Mode`、`Select`、`Unpin` | 读取组、模式切换、手选和取消固定。自动选择与负载均衡属于代理组，和全局、规则、直连分开 |
| M04、M13 | `Delay`、`NodeDelay`、`CancelDelay`、`ToggleFavorite` | 组测速、单节点测速、取消与收藏。界面分页，结果来自共享服务 |
| M07、M13 | `Providers`、`UpdateProvider` | 由 `session::provider_view`、`session::begin_provider_update` 发给内核。手机节点源与规则集提示仍待复核 |
| M07、M10 | `ReadVersion`、`RenderConfig` | 历史版本与当前配置只读预览。当前订阅在内核停止时也可生成预览 |
| M10 | `StageBackup`、`RestoreBundle`、`Feature` | 共享归档、WebDAV 与迁移。文件出入采用系统文档授权，不暴露桌面目录操作 |
| M04 | `diagnose::run`、`webrtc-check.html` | [诊断](../src/diagnose.rs)与报告共用，手机读取自己的 VPN 接口和转发器，通过 Concord 解析和访问测试目标。浏览器检测使用同一份 HTML |
| M04、M14、M15 | `Bandwidth`、`Connections`、`CloseConnections` | 共享流量测试和连接管理。日志保留来源、级别、暂停帧、查询和导出。诊断另做脱敏 |

</details>

<details>
<summary>设置及平台差异</summary>

| 清单 | 桌面端 | Android 处理 |
| --- | --- | --- |
| M03、M16 | `MixedPort`、`Fallback`、`Ipv6`、`Sniffer`、`GeoDays`、`Probe` | 使用共享偏好。运行和交接期间端口锁定。Geo 更新与重置通过 `GeoRequest` |
| M10、M18 | `Vault`、`AutoUpdateCheck`、`UpdateChannel`、`UpdateMirror` | 共享持久化，平台处理密钥、下载及安装。Dev 不提供正式安装入口 |
| M11、M12 | `Dashboard`、`Open`、`Theme`、`Accent`、`Language`、`SettingsCards`、`SettingsOpen` | 移动首页按设计固定，启动页、主题、颜色和语言走 Android 偏好。桌面卡片排列及折叠状态不搬到手机 |
| M15 | `CoreLog` | 桌面端保留该偏好字段，未发现将它下发给内核的操作。两端的日志级别筛选只影响列表。核对筛选与导出范围 |
| M13 | `NodeListView` | 使用 Android 自有的单列和双列偏好。切换时保持代理组、搜索条件和当前节点 |
| M16、M17 | `StartupProxy`、`AllowLan`、`FailClosed`、`Bypass`、`EnvType` | 桌面系统代理、局域网监听、终端环境变量与系统代理故障保护不显示。手机使用 Android VPN、系统设置及开机提醒 |
| M17 | `GlobalShortcuts`、`Shortcut`、`ResetShortcuts`、`SilentStart`、`KeepInDock` | 桌面窗口、托盘和全局热键转为系统磁贴、通知和后台服务，UI 进程可释放 |
| M16、M19 | `DnsMode`、`SecureDns`、`AutoRestart`、`Reset`、`QuickRepair` | 加密默认上游优先于智能 DNS，自定义优先于两者。快速修复只操作本地内核。Android 重置只还原网络和测速，不重置订阅、计划或密钥。异常重试不重获 VPN。系统回收仍需真机另验 |

</details>

<details>
<summary>编辑器</summary>

| 清单 | 桌面模块 | 复核点 |
| --- | --- | --- |
| M07、M10 | `features::compat::check` | Android 调用桌面检查流程。`mobile_check` 验证选中和未选中的订阅、未保存草稿、逐项确认、过期报告、脱敏与运行中回包。真机交互另验 |
| M13 | `features::nodes` | 从订阅菜单创建副本，节点页可新建或继续编辑。`mobile_nodes` 验证空白与导入副本、15 种协议字段、批量、4 种分组、12 类规则、引用替换、删除撤销和 7 次实际回包。手机交互与协议握手另验 |
| M10 | `features::enhance` | `mobile_enhance` 从 Android 接口验证合成脚本试运行、整库预检、历史、只读变更明细、应用、撤销及回退。普通配置与脚本均需显式信任。Android 子进程执行另验 |
| M16 | `features::network` | 高级 DNS 复用校验、配置与回滚路径。只读隧道预览显示应用范围、数量和本机配置，路由、监听、网卡选择及提权不从表单下发。`mobile_dns` 核验五个解析器和七条连接。系统 VPN 单列 |

</details>

<details>
<summary>分流和连接</summary>

| 入口 | 共用逻辑 | 可复验结果 |
| --- | --- | --- |
| 原规则、网站与智能分流 | 共享服务生成运行配置，移动端只传订阅、版本、目标或预设 | [本地出口矩阵](#分流与连接矩阵)覆盖原规则、国内优先开关、海外回国和网站覆盖。暂停接管或命中其他应用需真机另测 |
| 分组及代理链删除 | [Removal](../src/routing/editor/removal.rs) 在确认与执行时计算相同的依赖，外部规则引用受保护 | 逐级删除失效链，保留仍有成员的组。双跳的两个回环节点都收到数据 |
| 连接与匹配测试 | 冷读由服务载入原订阅规则，按版本通知。手机只重试读取操作 | 分页、静态命中和目标列表共用同一份快照。单断、全断、过期连接及确认条件用实际长连接复核 |

</details>

<details>
<summary>节点源和测速</summary>

| 入口 | 共用逻辑 | 可复验结果 |
| --- | --- | --- |
| 同名节点源和规则集 | `Controller`、`service`、`session` 将来源的真实计数、错误和进度与分组读取分开 | [合成 HTTP 响应与流量](#来源更新与节点测速)验证失效、回退、重试、换订阅及真实转发 |
| 选择、单节点和整组测速 | `DelayTask` 只回传完成节点的延迟，按当前组状态合并。完成或取消时从控制器回读 | 快慢节点、超时、取消、迟到的结果、重新测试和自动组手动固定。站点连通性见[站点线路与带宽](#站点线路与带宽) |

</details>

## 回归测试

[测试工具](../android/tests) · [执行说明](../android/tests/README.md) · [功能验证方法](#功能验证方法) · [真机矩阵](#验收矩阵) · [测试结果](#验收记录)

### 测试边界

- 仅在独立的 `app.clashlite.android` 和 `app.clashlite.qa.alpha`、`app.clashlite.qa.beta` 操作。使用 Android 系统的真实权限流程。
- 使用合成订阅、固定回环端口和合成包名。端口 19280 提供订阅，19281 和 19282 响应 90 和 91，19283 显式直连响应 92，19284 是受控 TCP DNS。监听器只接受预定请求，不向公网转发。
- 以界面状态、系统 VPN 的 UID 范围、应用实际收到的回复三方交叉验证。超时、无法解析、改走其他网络均不算通过。代理失败测试应让另一个出口成功作对照。
- 只收集测试界面与合成请求。隐藏状态栏和设备标识，不保留用户应用列表、系统通知内容、原始日志、真实节点、订阅或凭据。系统禁止截屏的弹窗按控件位置与操作结果记录。
- 测试中若出现其他 VPN 或用户开始使用设备，停止操作。只移除本次建立的转发与合成文件，不覆盖正式版，不改系统代理、DNS 和用户网络。

### 共享服务测试

使用 Python 3.11 以上和已经缓存的 Cargo 依赖。将匹配当前主机的脚本锁定版本 Concord 与 `Country.mmdb`、`GeoSite.dat` 放在同一目录。命令在仓库根目录执行。

```powershell
python -B scripts/android_recheck.py --concord .local/p0-core/concord.exe
```

| 分组参数 | 对照项 | 复核范围 |
| --- | --- | --- |
| `--suite profiles` | M05–M11 | 组合 YAML、协议、批量与定时更新、提供方错误、文件授权结束后的导入结果、历史与回滚 |
| `--suite network` | M01–M03、M14–M16 | DNS、直连策略、进程与网站优先级、回环 TCP 和 UDP、连接、日志、Geo 安装回滚 |
| `--suite smart` | M01、M03 | 两种智能方案、手动覆盖、启停与规则集 1 MiB 上下边界，排除外网更新 |
| `--suite nodes` | M04、M13 | 分组、链、固定与自动、全局、批量测速、跳过组外节点、下载取消与实际出口 |
| `--suite recovery` | M16、M19 | 仅结束用例创建的临时 Concord，检查重启、关闭重启、达到重试上限和手动重启 |
| `--suite migration` | M07、M10、M18、R03 | 旧版历史、重复订阅、失败重试、备份导入及下载续传 |
| `--suite service` | M01、M04、M07、M09–M16、M19 | 分进程运行 Android JSON 入口，读取真实回包、保存文件和服务快照。使用隔离目录、合成数据与本机回环 |

只改某个入口时可直接选择[清单](../scripts/android_recheck.py)中的服务测试名。例子同时验证智能分流与 Android 规则接口，多个分组重叠时每项只执行一次。

```powershell
python -B scripts/android_recheck.py --concord .local/p0-core/concord.exe --suite smart --suite mobile_routing
```

未指定分组时逐个执行以上清单。脚本核对内核、两份 Geo 摘要及每个指定测试的名称和完成数。缺少用例、只匹配到零项、忽略、失败均返回非零。不会启动 ADB、系统 VPN 或系统代理。Android 的授权、实际包名和机型行为另验，不以 Windows 回环代替。

### 连续复核共享服务

使用 `scripts/concord.lock` 中与测试主机对应的本地 Concord。先核对摘要，将 `CLASHLITE_TEST_EXE` 指向该文件。每轮使用独立临时目录和动态回环端口，关闭系统代理接管、隧道、自动启动及在线检查。仅启动本地内核。

```powershell
cargo test --locked -p clashlite-android-ffi --test mobile_session -- --ignored --test-threads=1 --nocapture
```

逐个核对 90–98 返回的标记。依次为默认规则、手选节点、直连、回到规则、全局选择、回到规则、切到另一订阅、切回、内核重启。任何一处显示值和实际监听端口不符都算失败。手机端仍须复核界面、权限、Binder 和 VPN 接管。

### 验收矩阵

<details>
<summary>首版 V 系列的操作、预期和取证方式</summary>

| 编号 | 操作 | 通过条件 | 失败时保留 |
| --- | --- | --- | --- |
| M02 · 接管范围 | 断开 VPN，选两款 QA 应用分别指定目标，取消一次后保存。仅在隔离机另测排除模式 | 仅接管模式禁止保存空名单。接管范围与应用规则分别持久化，运行时不能修改范围 | VPN 归属、包名、重启后的范围、两个应用的回包 |
| M13 · 节点 | 未连接时从首页与节点页预选节点，验证单节点测速、整组测速、取消、重开，再连接复核实际出口和切换 | 预选按订阅保存。预选和浏览不发送测速请求，手动测试只访问目标及其必要前置代理，不开启 VPN。负载均衡不能手选，自动组可取消固定。排序、搜索及隐藏超时仍可用 | 分组、预选、请求次数、监听端口、实际出口 |
| V03 · 订阅操作 | 删除后提示“订阅已删除”，撤销后提示“已撤销删除”，编辑后提示“订阅已保存” | 根据完成的操作返回结果。最后一条、连续删除、撤销及写入失败不误报 | 图 667、669 记录原问题，修复结果见下方 V03 订阅操作复测 |
| V07 | 无订阅冷启、导入、点电源、产生流量、停止 | 等待第一份服务快照期间不显示假空库。状态、节点、上下行、曲线和失败提示与后台一致 | 首屏、活动状态、速率 |
| V08 | 从文件选择器和分享链接导入，重命名、刷新、切换，冷启 | 链接保存后默认遮蔽，原文件与选择均能恢复 | 文件类型、阶段、错误类别 |
| V09 | 连接测试 VPN 后搜索、组测速、切换两个出口 | 实测延迟和选中态更新，两个 QA 包的第一条请求随选择切换，固定规则保持 | 组别、回包、内核状态 |
| V10、M19 · 普通退后台 | 关闭 VPN，运行本地内核，按 Home，超过原 6 秒采样期限后返回。对比运行目录代次和进程 | 服务恢复后复用原内核，正常等待首个样本。断流、子进程死亡及异常格式不可当作成功 | 图 769 已复现。记录退后台时间、目录集合摘要和提示，独立复测系统撤销 |
| V10 · 撤销与重启 | 在有流量时撤销，再从系统设置回到 Dev，取消一次再允许 | 已撤销的 VPN 不重连，预期断开不误报崩溃。保留真实崩溃恢复和旧回调隔离 | 对照 v26 图 763 和 v27 图 832–837，系统连接、通知、控制通道与首页 |
| V10 | 首次取消、重试允许、系统撤销、再连、主动断开 | 拒绝和断开后无隧道或常驻通知。再连后旧回调不会停新连接 | 授权结果、隧道编号、服务状态 |
| V11 | 空包含名单，分别只选 Alpha、选择两包；配置应用和网站重叠规则 | 空包含名单不可保存。未纳入显示 bypass，已纳入的显式直连返回 92。应用、网站分别返回指定出口 | 包名代号、隧道归属、首个回包 |
| V12 | 订阅、全局、直连、国内、回国；切换智能优先级，输入非法规则 | 相同受控目标随模式变更，手工覆盖继续优先，非法设置失败后原规则仍有预期回包 | 模式、保存结果、切换前后回包 |
| V12 · 全局出口 | Android 切全局前核对内核 GLOBAL 的实际选择。缺省直连时跟随当前可用代理组，用户明确的全局选择重启后保留。默认候选排除拦截、直连和循环引用。用户手工选中的拦截组应保留，禁止切换为可放行出口。不能确认目标就提示并保留原模式 | 规则、全局、直连、回到规则分别核对回包。验证内核隐藏 GLOBAL、已有手动选择、拒绝切换与重新加载。同一状态下首页、通知、节点和实际出口必须一致 | 图 435–439 已复现，修复后见下方回包记录 |
| V12 · 订阅更新与空出口 | 同一份回环订阅从可用规则模式更新到仅有 DIRECT 的全局模式，再更新为含真实代理的全局模式 | 缺少可用出口须提示具体原因，旧配置、旧模式及运行状态均保留。有效配置仍可成功切换，禁止自动改用直连 | `live_library`，保留失败与成功两次回归 |
| V12 · 嵌套组 | 选中代理组时，选中标记仍对应组名。底栏“当前节点”显示该组解析出的最终节点，首页和通知显示相同出口。循环或占位时不显示假节点 | GLOBAL → Proxy → AppExit，切换为 WebExit 后重新读状态 | 嵌套与循环单测、界面和真实回包 |
| V12 · 可重复测试 | `verify_smart.py` 分别验证混合端口和两个应用经系统 VPN 的首包。测试名称仅由受控 DNS 解析 | 只允许 Dev 测试包范围、回环出口和回环 DNS。拒绝歧义配置、额外解析器、失效转发和中途换网，结束时清理临时端口 | 离线负例与两条路径各自的回包 |
| V12 · 本机解析 | 不在 hosts 中预先把智能测试域名映射到 127.0.0.1，避免先命中私网直连。用仅服务固定测试域名的本机 DNS 在匹配后应答 | 必须确认实际运行配置指向回环解析器、无备用和域名策略。对照原订阅、智能优先关、国内优先、回国优先和手动覆盖。全程保留预设的私网规则 | 各目标首个回包和 DNS 应答 |
| V13 | 在主机运行实际内核与受控 DNS，比较 IPv6 缺省、关闭、开启 | 生效配置与受控 A、AAAA 记录相符 | 输入开关、响应条数 |
| V14 | 受控 DNS 和 IPv6 开关，双栈订阅 A/B 热切换，单出口断开后恢复 | 记录切换后首个请求。A、AAAA 与开关一致，故障出口无成功回包且其他出口正常，恢复后的标记正确 | 网络编号、DNS 类型、回包、故障阶段 |
| V14 · 启动方式 | 同一隧道分别从前台冷启 QA 应用和后台测试框架启动，分开记录各自的首次解析 | 开始前后核验 VPN 归属、网络编号、包名和所选范围。前台只接收新进程产生的本轮记录，后台只读取本次测试事件。首包失败不重试掩盖 | 启动方式、每包首个回包与失败阶段 |
| V15 | 关闭并回收 UI、持续请求、重进、通知停止 | 仅 UI 的 PID 改变，VPN 编号不变，仍有流量，通知可停止。清理已建立的测试映射和服务 | PID 变化、通知文案、清理结果 |
| V16 | 同一 APK 从空库完整执行以上场景 | 摘要、截图、操作与回包可交叉核对。环境限制单列 | APK 摘要、环境、通过及未通过项 |

</details>

### 功能验证方法

<details>
<summary>功能场景、操作和通过条件</summary>

| 编号 | 操作 | 通过条件 |
| --- | --- | --- |
| M01 · 应用目录 | 使用系统安装目录和精确包名查询。按包名区分同名应用、重启后刷新，已设置项保留名称和包名。应用规则编辑器显示共享 UID、未安装、VPN 未接管提示 | 先按中文查两款同名 QA，再按完整包名定位其一。仅接管一包时核实另一包的提示。移除一款后不可把历史记录冒充已安装应用，旧指派可以删除。重新安装后再次刷新 |
| M04 · 出口信息 | 使用受控端点返回地区、城市、风险评分和网络类型。检查默认值、手动刷新、切换节点和断开 | 新配置连接后自动查询，断开时不主动查询本地地址，过期结果不覆盖当前出口。受保护网络不降级直连。0 分显示为 0，缺失值保持未知 |
| M13 · 首个分组 | 合成订阅原顺序为负载均衡、手动选择和自动选择，另测多手动组、无手动组、纯节点和全局模式 | 首页浮窗和节点页优先显示非空手动组，同类优先「选择代理节点」。没有手动组时沿用订阅顺序，纯节点只读，全局模式优先 GLOBAL。展示顺序不改变实际出口 |
| M13 · 首页测速 | 连接测试 VPN，打开首页，切到未测节点，重新进入首页，再断开重连 | 每次连接测一次实际出口。新出口无有效延迟时补测，切页不重复测。直连与内部策略不发请求。核对节点名、毫秒数及服务端计数 |
| M04 · 重返首页 | 用受控查询端点计数。一次请求未结束时往返节点页，完成后再往返十次。退出后在同一网络重开 Dev | 在 15 分钟内同一出口只发一次查询。正在进行的请求被复用。重返时地址用星号，点眼睛不会增加请求。只保留计数与脱敏结果 |
| M04 · 缓存失效 | 分别换网、换组内实际出口、只切换可见标签、手动刷新和等待过期 | 已开启自动查询时，网络或实际出口变化后更新，仅切换标签不更新。手动刷新跳过已完成的结果，超过 15 分钟后进入首页可重新查询 |
| M04 · 查询偏好 | 检查新配置默认开启，关闭后重开首页或手动刷新，再用失败响应测试冷却 | 不弹出询问，手动刷新不改变偏好，关闭自动查询清除结果。查询失败后 30 秒内往返首页不重发，手动重试可用。受保护网络不回退到直连 |
| M11 · 首页流量 | 从空库导入，连接后测试两个方向的流量，切换统计区间，关闭界面再重开 | 比对上下行计数、时间区间、跨日及重启后的累计值。退后台不持续采样，回到首页时 IP 重新遮蔽 |
| M13 · 分组与链路 | 连续新建、改名、排序、复制、增删成员、取消和确认删除。保持两款 QA 应用有流量 | 保存前等成员列表可用。入口允许分组，后续只能选未用过的实际节点。受引用时阻止删除，解除引用后核对影响数量、保存结果和实际出口 |
| M12 · 偏好与启动 | 搜索并修改设置，切换语言、启动页和系统跟随，保存选色后重启 | 重启后启动页与保存一致，主题、语言和选色正确恢复。关闭搜索后返回原分区 |
| M16 | 显示独立 Dev 版本、系统 VPN 入口、真实内核运行状态。仅内核停止时可修改端口，支持恢复跟随订阅，禁止局域网共享 | 停止后改端口、重启核对监听、运行中修改被拒、恢复跟随。系统设置返回后仍能操作，分应用设置返回保留原页 |
| M14 · 连接 | 保持合成长连接，分别测试筛选、暂停、单断、全断和转规则。打开确认后保持同一订阅并重建内核 | 对端与内核的连接数一致。旧连接操作不能关闭新连接，也不能从新连接生成规则 |
| M15 | 应用与内核日志支持筛选、暂停、复制及诊断导出 | 用合成敏感标记验证导出只含允许的环境及事件类别。取消导出不写文件 |
| M07 · 订阅自动更新 | 将更新间隔设为 1 分钟，观察两个周期，再关闭自动更新 | 受控端点在两个周期各收到一次请求。关闭后不再调度。后台自动成功不弹提示 |
| M05 | 带锚点、筛选、节点源和规则集的相同输入分别走本地与回环 URL | CRLF 换行、Unicode 名称、同名节点、规则库边界及下载失败各有断言，失败不破坏当前订阅 |
| M05 · 节点源和规则集 | 查看来源统计，分别刷新。内核只返回 COMPATIBLE 时，标明组为空，不把占位符作为可测速的节点 | 对照相同订阅和筛选条件，分别允许和拒绝合成来源下载。核对来源计数、刷新、失败提示及恢复后的分组。不得自动覆盖用户的拒绝或直连策略 |
| M06 · 共享导入 | YAML、分享链接和 Base64 分别从 Android 的共享入口构造操作，对比共享转换结果，再交给同一内核。逐协议列出实际测试的输入类型 | 指定出口连接链和本机 HTTP 标记均出现才能记成功。无对端的 OpenVPN、EasyTier 仅记录配置加载与未直连 |
| M01 · 网站输入 | 保存前复用桌面端域名校验。合法 URL 只保存规范化域名，不能把路径参数当域名。非法输入保留编辑内容 | 输入空段域名和带凭据的 URL，提示错误并留在编辑框。更正后保存并核查两个 QA 包首个回包。删除沿用原始规则键 |
| M07 · 管理 | 更新全部或勾选的多份订阅，批量更新时显示进度、取消和失败后重试。远程订阅可设置自动更新间隔。合并至少两份订阅，保留原始订阅和当前选择语义 | 含成功与错误的回环订阅各一份。核对单项结果、取消后未更新的条目、重名节点、流量和到期时间、重启后间隔以及后台触发时机 |
| M07 · 历史与撤销 | 每张订阅只列自己的日期、节点数与变更原因。确认后回退或另存本地副本。删除时保留一次撤销入口 | 空历史按内容定高，超过屏高才滚动。校验过期记录、跨订阅引用、回退失败后的当前订阅、另存成功及撤销后恢复顺序 |
| M10 · 文档备份 | 通过系统文档选择器导出、预检再确认恢复，明确包含范围。取消或导入失败时保留原配置，清理暂存 | 合成备份往返，空文件、损坏、超限、失效 URI、取消、进程中断、无法写入及回滚分别检查 |
| M10 · 扩展与远程同步 | 复用共享服务中的全局及订阅扩展、WebDAV 与冲突逻辑，界面不展示桌面路径操作 | 验证叠加顺序、禁用及失败回退。仅在受控服务验证远端覆盖确认、凭据不出现在诊断中 |
| M08 · 系统导入 | 系统分享文本和文件先确认。通过系统文档选择器读取，受限暂存，取消与失败可重选 | 验证文件名、格式、超时、大小上限和权限失效。只使用用户选取的内容，不接受文本里的文件路径 |
| M09 · 二维码 | 主动扫描、选图、粘贴或确认分享后交给共享 Rust 解码器 | 核对横竖屏、拒绝相机权限、相机不可用、空图片、超限和取消。退出时相机释放，未确认不导入，不后台监听剪贴板 |

</details>

### 本地编辑与后台订阅

<details>
<summary>订阅编辑、更新、增强、来源与回环出口的复测步骤</summary>

沿用[连续复核共享服务](#连续复核共享服务)的独立内核。每个命令必须执行一项测试。文档用例在临时目录生成 YAML 和 20,001 条规则的 JSON。后台用例包含两次实际调度等待，通常需要两分多钟。

```powershell
cargo test --locked -p clashlite-android-ffi --test mobile_document -- --ignored --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_document" }
cargo test --locked -p clashlite-android-ffi --test mobile_check -- --ignored --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_check" }
cargo test --locked -p clashlite-android-ffi --test mobile_enhance -- --ignored --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_enhance" }
cargo test --locked -p clashlite-android-ffi --test mobile_nodes -- --ignored --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_nodes" }
cargo test --locked -p clashlite-android-ffi --test mobile_network -- mobile_network --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_network" }
cargo test --locked -p clashlite-android-ffi --test mobile_dns -- mobile_dns --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_dns" }
cargo test --locked -p clashlite-android-ffi --test mobile_routing -- mobile_routing --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_routing" }
cargo test --locked -p clashlite-android-ffi --test mobile_providers -- mobile_providers --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_providers" }
cargo test --locked -p clashlite-android-ffi --test mobile_probes -- mobile_probes --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_probes" }
cargo test --locked -p clashlite-android-ffi --test mobile_options -- mobile_options --ignored --exact --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_options" }
cargo test --locked -p clashlite --lib -- subscriptions::tests::live_library --ignored --exact --test-threads=1
if ($LASTEXITCODE) { throw "live_library" }
cargo test --locked -p clashlite --lib -- subscriptions::tests::live_android_import_survives_picked_cache_removal --exact --ignored
if ($LASTEXITCODE) { throw "picked document" }
cargo test --locked -p clashlite-android-ffi --test mobile_library -- --ignored --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_library" }
```

节点副本复核看 `mobile_nodes` 的 95、96、97、99、100、101、98 七个回包。原始订阅和未启用副本使用 A，首次启用使用 B。取消删除后仍为 B，确认用 C 替代 B 并重新启用后使用 C，撤销后切回 B，最后恢复原订阅 A。协议与规则矩阵在未启用的空白副本中执行，仅验证编辑和合成。1,200 节点通过本机 HTTP 源导入，逐页验证稳定标识和总数。

</details>

### 按功能复测

核对实际回包、持久化结果和失败恢复，按 M 编号回填[功能验收](#功能验收)。

#### 日志导出

<details>
<summary>应用日志、内核日志、筛选和脱敏</summary>

| 范围 | 输入 | 检查 |
| --- | --- | --- |
| M15 · 本地接口 | `mobile_session` 分别打开应用和内核，筛选至零条，再从同一批记录按来源导出 | 当前来源条数等于原始总数。另一来源不混入。过滤结果、单个来源的完整记录和综合诊断均不含节点、地址和订阅内容。清空后旧导出请求失效 |
| M15 · 大小与隐私 | `api::timeline` 合成重复行、隐藏的 DEBUG 级别、凭据、URL 和 IP，另测 1,000 条长记录 | 按来源导出包括隐藏级别和全部重复行。脱敏报告小于 64 KiB。超长列表按响应大小分页 |
| M15 · 真机操作 | 应用、内核、筛选、综合诊断分别选择系统文件。取消一次，旋转或切后台后重选 | 核对文件名、内容、顺序、条数和脱敏，取消时不应写入 |

</details>

#### 分流与连接矩阵

<details>
<summary>连接分页、分流优先级和真实出口</summary>

M14 的 `api::links` 用 241 行筛选出 120 条代理连接。下行量、上行量、下行速率、上行速率均核对升序和降序，默认顺序不变。每页 48 条，读取中途把当前采样替换成一条，三页合并仍无遗漏或重复。会话、排序或筛选不一致时拒绝拼页。超长字段标明截短且不能复制。

分流与连接复核用 [mobile_routing](../crates/clashlite-android-ffi/tests/mobile_routing.rs)。从连接页冷读，检查尚在读取时没有命中结论，收到新版本后再匹配。入口、回包端、两个节点和 DNS 都在回环。国内与海外域名仅用作分流样本，由本地 DNS 应答。下表按执行顺序核对实际接收数据的端点，每条完整连接双向各 512 字节。

| 标记 | 操作 | 国内样本 / 海外样本或实际结果 |
| --- | --- | --- |
| 109、124 | 默认出口及指定直连域名 | A，直连由指定 DNS 解析 |
| 110–113 | 原订阅，随后改第一条规则 | B / B，直连 / B。旧版本拒绝写入 |
| 114–117 | 还原原规则。国内分流先不优先，再设优先 | B / B，直连 / A |
| 125、126 | 持有两条长连接，按代理、直连和域名筛选。暂停时交换数据，注入迟到的采样并改排序 | 详情含来源、目标、开始时间及规则。暂停保持原数据，恢复后流量增长。导出网站目标，拒绝未确认的全断。单断后代理仍收发，全断后都已结束。离开页面解除暂停 |
| 118–123 | 海外回国，添加网站，再删除网站 | A / 直连，B / 直连，A / 直连 |
| 129、130 | 关闭智能分流 | B / B |
| 131–133 | [分组改名、批量导入、排序、撤销排序](../crates/clashlite-android-ffi/tests/mobile_routing/edits.rs) | A → B，仅 B，A → B。校验首跳只能转发给合成的 B，非法第二跳和错误第三行不保存 |
| 135、134 | 网站引用阻止删除。解除后删除入口分组，最后移除备用规则 | 删除确认影响 1 条规则和 1 条链。先仅 B，再回到原订阅 A。静态预览与真实出口一致 |

桌面与 Android 共用新方案默认值和出口清单。新建方案无默认出口，切换方向时保留开关并清空出口，取消后回到已保存值。按包名识别不可用时关闭应用规则。旧配置反序列化保留原值。已核对 5,000 个目标的最后一项、离线冷读、过期版本、缺失和保留策略拒写。真实回包使用合成节点和回环 DNS，未触发公开规则更新。手机上的取消、重选与应用规则仍需单独复核。

同一订阅重建内核时，旧版的全断确认曾把两条新连接全部关闭。修复后，缺少内核编号、旧内核编号、不同订阅的请求均被拒绝。再将过期单断和全断直接送进服务队列，等只读命令通过队列后，直连和代理流仍可双向传输。有效单断只关闭目标，新的全断确认才使余下连接归零。

快速连续编辑时，保存成功可能早于新成员列表返回。现在读取候选和保存分组、链之前先等成员列表就绪。只等待状态，不重发修改。测试继续核对双跳、外部引用保护及删除后回包。两项均在 Windows 主机上通过 Android 命令接口连接锁定版 Concord 和回环端点。两次独立回归均通过，未在手机上重跑这两项。

</details>

#### 应用目录与规则变更

2026-12-31 在 M261DB（Android 17、ARM64）验证独立 Dev `5f1a9473e433`。按名称过滤应用，进入「仅接管所选应用」，空名单点保存，勾选一项后取消。报错只在顶部提示，取消和保存仍可见。五次读取的搜索框和首项包名位置完全相同，搜索词保留，接管范围回到「全部应用」。没有写入测试名单。

<details>
<summary>应用列表、包名与指派</summary>

- [包名目录](../src/platform/android/apps.rs)在宿主使用合成目录。中文重名保留完整包名，系统应用受筛选控制。缺席的已选包可移除，精确查到重装包时显示新名称和共享 UID 标记。网站转应用只在查看时核对对应包，确认时再查一次。名称相似、归属未知、大小写冲突、已设应用目标和接管状态变化均不能误转。
- [移动命令](../crates/clashlite-android-ffi/tests/mobile_routing/apps.rs)在共享服务上给同一串文字分别设置应用、网站目标。依次切到拒绝和直连、删除，互不覆盖。纯域名测试没有 UID，保留动态标记。换订阅后，旧页面发出的规则修改、智能规则保存和更新请求应被拒绝。连接和原规则入口也传入各自的列表版本。
- [目录分页](../android/app/src/test/java/app/clashlite/pages/AppPagerTest.kt)检查逐页读取、筛选跨批次、首屏不足一页、失败重试、刷新中目录变化。已设置应用按检查过的键推进，不能按有结果的行数推进。
- 真机另验。仅使用两个同名 QA 包和用户已授权的范围。用中文标签和完整包名分别筛选，刷新后核对选中状态，分别指定两个出口，回读保存的规则并复查实际回包。卸载重装只涉及独立测试应用，排除模式只在隔离设备验证。宿主进程匹配不能替代系统 UID 归属。

</details>

#### 订阅编辑、撤销与冷启动

<details>
<summary>文档覆写、历史恢复与重开</summary>

[订阅编辑](../crates/clashlite-android-ffi/tests/mobile_options.rs)在 Windows 用 Android 命令读写两份本机 HTTP 订阅和一份本地副本。原始链接只在明确请求显示和二维码时读取。列表检查不含地址路径、自定义请求头和补丁。把二维码矩阵加静区后按 5 像素一格还原灰度图，调用共享识别器解回实际合成地址。相册、剪贴板、相机和后台遮蔽需用手机复测。

| 回包标记 | 操作 | 判据 |
| --- | --- | --- |
| 155、156 | 保存更新方式、5 秒超时、请求头、包含和排除词、重命名。更新时记录请求头 | 新名称及成员数与实际出口一致。过滤掉全部节点的修改失败，旧名称、请求头和 1,440 分钟间隔仍在 |
| 157、158、159 | 确认 YAML 覆写、引用不存在的出口、清空覆写 | 切到第二个节点，错误输入不破坏已生效的覆写，清空后回到第一个节点 |
| 160 | 置顶、上移、下移、重复来源、本地副本 | 活动订阅与出口不变，失效确认、重复链接和本地副本的远程操作被拒绝 |
| 161、162 | 改为经当前代理更新，使用 120 秒超时，再以返回 HTML 的链接替换 | 代理实际收到 CONNECT 和订阅请求，目标监听器没有直连。HTML 替换失败时保留旧地址、策略和实际出口。停机后指定代理的刷新不退回直连 |
| 163 | 原服务退出，[新进程](../crates/clashlite-android-ffi/tests/mobile_options/reopen.rs)只加载同一临时目录 | 未重新导入。核对更新设置、收藏、测速配置和选中成员。新进程开启本地监听，原进程向它发包，指定节点双向各校对 512 字节 |

- M261DB 独立 Dev `5f1a9473e433` 实测删除仅含 3 个本地节点的测试订阅，底部点「撤销」恢复 3 个节点和使用中状态。点「×」保留删除结果。切到节点页后提示即时消失，约第 24 秒再回订阅页没有重显。另一次停留原页，第 59 秒仍可见，第 62 秒已自动收起。空列表位置始终不变。
- 一条删除只对应一个撤销编号。两份同名订阅连续删除、恢复同一份后再删，旧编号均不可恢复或关闭新记录。共享服务测试用临时目录阻止落盘，保存失败时保留文件和撤销入口。排除故障后重试成功才清理。
- 列表版本变化后，旧编辑、删除、间隔、刷新、批量、取消、重试、合并、恢复和复制均被拒绝。直接投递已失效的服务队列操作，确认不修改订阅。
- [后台与历史](../crates/clashlite-android-ffi/tests/mobile_library.rs)单独跑实际的一分钟定时器、只重试失败项、用量保留、取消、合并、历史另存与还原。手机锁屏、服务被系统终止和系统文档选择器单独记录。

</details>

#### 来源更新与节点测速

<details>
<summary>提供方、订阅切换与测速</summary>

[来源更新](../crates/clashlite-android-ffi/tests/mobile_providers.rs)使用两个同名 HTTP 来源。节点和规则请求分别计数，响应端只接收自己的回环请求。配置明确指定回环地址直连，避免更新请求先被合成出口截获。每次按类型、名称和编号核对受理、忙碌、完成及出错状态。以下结果只对应锁定的 Concord 和合成样本。

| 标记 | 操作 | 实际出口及反馈 |
| --- | --- | --- |
| 142、136、137 | 回环 DNS、命中规则集、未命中规则集 | 直连、固定节点、来源旧节点 |
| 138、146 | 节点源 503、误返 HTML、空节点列表 | 报错，分组刷新无法清除失败。回读仍有 1 个节点，旧出口可用 |
| 139 | 换为两个新节点 | 老成员不可选，选新成员后实际数据到达新出口 |
| 144、145 | 规则集 503 | 旧匹配仍在，固定节点与新节点分别回包 |
| 147、148 | 损坏的 YAML 和空规则列表均返回 200 | 内核实际变成 0 条，流量走后续 MATCH。立即显示 0、更新失败及出口可能变化的警告。手动重读与本次回执一致 |
| 140、141、143 | 恢复成匹配另一域名的规则集，再切换到普通订阅 | 新节点与固定节点分别回包。恢复后警告消失，切换后没有残余来源、旧错误或旧请求编号 |

[节点测速](../crates/clashlite-android-ffi/tests/mobile_probes.rs)通过相同的移动端接口读取节点、地区、固定目标和延迟。只保存并回读四种预设与四种超时的组合。实际探测使用 HTTP 预设，域名交给回环代理，代理不转发。自动组健康检查用独立响应端。先分别验证自动选择和故障转移可固定、解除及负载均衡拒绝手选，再检验三节点排序、置顶与隐藏超时。

- 149、150 验证受控 DNS 和初始出口。单测一个节点后取消，换到另一个节点，旧响应到达后 151 仍走新节点。
- 整组测速中改选。只释放一个响应，核对选中项。取消后释放余下响应，152 和选中项保持一致。
- 另导入同名分组和节点、端口相反的订阅。拒绝旧订阅的选择、收藏、测速和取消。在共享队列中再放入旧的选择、收藏和取消，使用同队列读取链接作为同步点。新订阅的测速可完成，153 仍是新订阅的初始出口，使用新编号切换后 154 才改变。
- 保持连接不回包直到内核确实超时。检查 0、隐藏筛选、失败级别、精简提示及应用日志中保留的 504。允许的订阅和节点必须匹配，重复请求应返回忙碌。

</details>

#### 未连接时预选、测速和宽屏布局

2026-12-31，在小米 24129PN74C（Android 17、ARM64）上验证独立 Dev，APK 摘要前缀从 `384d78a0adaa` 到 `0ef405cfbec6`。四个 HTTP 节点均为手机回环服务，收到请求后本地应答或模拟超时。测试不启用系统 VPN。平板布局在手机的应用进程内调节密度，系统显示设置不变，实体平板仍需复核。

| 检查 | 结果 |
| --- | --- |
| M13 · 预选 | 首页展开列表、节点页点卡片都能预选，浏览和预选没有触发测试请求。重开后保留预选。启动本地内核后，当前节点与预选一致。停止内核后仍能再次预选。 |
| M13 · 手动测速 | 点第一个节点的延迟数字，四个测试端的累计请求数为 1、0、0、0。点右上角闪电后为 2、1、1、1。界面显示 42 ms、193 ms、超时、523 ms。回环端有意延迟响应，这些数值用于验证状态和配色。 |
| M13 · 取消 | 连续三轮在启动约 330 ms 后再次点击，均停止测试。等慢节点回包后，已取消的结果没有覆盖列表。 |
| M13 · 分组 | 手动组优先于配置中排在前面的负载均衡组。自动组能固定、恢复自动。点负载均衡组成员只提示自动调度，原有选择不变。 |
| 宽屏定位 | 2670×1200 窗口，应用内 240 dpi。左侧避让区 140 px，页头图标从 x=170 开始，45×45 px，关于卡片图标 84×84 px。窗口中点 x=1335，首页电源、节点条、进度、预选提示的水平中心偏差均不超过 0.5 px。 |
| 窄窗复核 | 同机应用内 330 dpi 横屏，节点条中心仍为 x=1335。原生 520 dpi 竖屏可选中一个节点，再单独测试另一节点，选择不变。 |

#### 节点排序与地区筛选

2026-12-31 在 M261DB（Android 17、ARM64）验证独立 Dev，APK 摘要前缀 `aeba631932c9`。测试订阅把负载均衡排在手动组前。Dev VPN 仅接管 QA Alpha，手机通过 ADB 回环访问两个合成 HTTP 节点。毫秒数仅用于确认出口和测速时机。

| 检查 | 真机结果 |
| --- | --- |
| M13 · 离线浏览（旧版只读行为） | 首页展开列表和节点页均先显示「选择代理节点」。两条卡片禁用，点击不切换，不显示测速入口或旧超时。停止本地内核后仍可浏览。 |
| M13 · 模板分组（旧版只读行为） | 同机 Dev `915edc4a63d1` 导入合成 YAML 后停止内核。负载均衡列在配置最前，界面默认显示「选择代理节点」。合并键引用 `include-all` 显示 3/3，切到 `include-all-proxies` 搭配 `^JP` 显示 2/2，三张卡片均不可切换。 |
| M13 · 自动测速 | 首次连接 A 显示 156 ms，从首页切换 B 显示 382 ms。回到节点页再返回首页，A、B 的指定测速请求各 1 次。断开重连仍选 B，显示 380 ms，仅 B 新增 1 次。 |

<details>
<summary>长列表、排序和筛选</summary>

| 检查 | 输入 | 验证 |
| --- | --- | --- |
| M13 · 离线分组 | 订阅使用 YAML 合并键、`include-all`、`include-all-proxies`，按名称或协议筛选，另有 1,200 个节点倒序排列 | 主库与 Android 接口测试通过。25 页逐条核对原顺序，重复引用不重复展示。未拉取的远程源和无法离线计算的正则留给 Concord 处理 |
| M13 · 排序 | 120 个节点，按未测、超时、85、12、85 毫秒交错排列，先搜带空格和混合大小写的协议名 | 原实现把超时和未测混在一起。[共用排序](../src/proxy/members.rs)后按 12、85、超时、未测排列。同值维持订阅顺序。三页合并与完整预期逐项一致 |
| M13 · 隐藏和置顶 | 先隐藏超时，再置顶已选的未测节点，改变搜索使它不再命中 | 只去掉 24 个超时节点。首页当前节点只在过滤结果中置顶，节点页无排序时保留原顺序 |
| M13 · 地区 | 六类地区、重名、内部占位、直连和嵌套组，切换搜索和排序 | 常用地区按共享顺序优先，其余按数量和地区代码，未知最后。重名只计一次。筛选不改变整组地区计数，后续页和首页不重复带统计 |
| 手机待验 | 在节点页切换单列和双列，筛选某地区，搜索协议，再切回全部 | 对照计数和实际列表。重进与冷启后核对列数、分组和当前出口 |

</details>

#### 站点线路与带宽

<details>
<summary>线路选择、带宽及取消</summary>

1. 普通 Dev 先验证默认线路、选项、不可用态和重进页面。验证网络时使用隔离 Dev 和本机 HTTPS 服务。测试工程只在 `AndroidBridge.newProbe` 把内置目标换成本机地址。保持原生库、请求的代理端口、`NetworkProbe`、证书校验与业务状态机不变。
2. 测试包仅对 `127.0.0.1` 与 `one.test` 信任一次性测试证书，不改系统信任配置。直连经回环 19345，代理请求经 19281 或 19282，三个入口各自计数。切换选项不得发出请求。跟随连接时分别在 VPN 启停下点击同一站点，改成直连后再测。流媒体始终经代理。
3. 八个站点按编号返回 204，给其中两项改为 503。核对单项、全部、仅重试失败及切换线路清空结果。挂起首批四项后取消，待响应返回再查，不能补发其余四项或写回旧结果。
4. 每节点返回 `application/octet-stream`。依次尝试 4 MiB、少一个字节、多一个字节及相同长度错误类型。只接受正确样本。控制两端耗时，核对仅测速和自动选择两种确认。用测试应用回包和隧道编号验证，禁止用回环速率代替公网测速。
5. 关闭测试 VPN 和全部本轮转发，使用普通 Dev 复核。核对 APK 无临时地址、证书和额外入口，恢复测试前的 Dev 数据。

</details>

#### 网络诊断与浏览器检测

<details>
<summary>诊断和浏览器检测</summary>

| 范围 | 输入 | 结果 |
| --- | --- | --- |
| [共享诊断](../src/diagnose.rs) | Android 用 VPN 接口与转发器状态代替桌面系统代理和环境变量。正常回包、Fake-IP、无监听、停机、断网、状态不一致、过期命令 | 8 项单测通过。停机和断网不探测公网，缺少监听不改用直连。结果区分通过、注意、失败与未检测 |
| [移动诊断](../crates/clashlite-android-ffi/tests/mobile_probes.rs) | 在测试页发起操作。回环 DNS 回答内核的查询，合成代理收到固定目标的 CONNECT 后返回 502 并关闭 | 监听和解析通过，代理访问失败。报告不含域名、测试地址、节点名或原始报错。重复请求、取消、切页、换网、过期结果和任意地址输入均有覆盖 |
| [浏览器检测](../assets/webrtc-check.html) | 离线 Chrome 以中英文分别打开，拦截外部请求，使用合成 IPv4、IPv6 和 WebRTC 地址，重试时禁用网络和浏览器接口 | 载入页面没有请求。点击后只向模拟的 ipify 和 Google STUN 发起检测，重复地址去重。重试失败不保留旧地址 |
| 24129PN74C | 已核对启动和停机报告。连接状态下显示端口监听、VPN 接口、转发器和内核正常，合成回环未提供公网 DNS 与 HTTPS，诊断分别显示失败。停机报告复制 8 行，系统剪贴板带敏感标记 | HTML 另存取消后无文件，重新保存 4,558 字节，与内置页面逐字节一致。选择仅一次后系统浏览器显示检测标题、初始未验证及开始按钮。未发起公网检测，未模拟设备缺少浏览器 |

</details>

#### 网络配置与 DNS

##### Android 隧道与 IPv6 回归

| 范围 | 操作 | 验收条件 |
| --- | --- | --- |
| 内核加载 | 升级 Concord 后加载有效、损坏及回退配置 | 检查 `config.general` 返回的序号和 IPv6 类型。允许省略 `fellBack`，拒绝空回退、显式失败或响应字段错型。不得依赖已移除的 `digest` |
| 实际配置 | 组合用户开关、订阅顶层 `ipv6` 和 `dns.ipv6` | 隧道按最终顶层配置建立。仅过滤 AAAA 时保留数字地址连接能力。用户关闭 IPv6 后不再分配 IPv6 地址、DNS 或可用的默认路由，不允许绕过 VPN |
| 重连与应用范围 | 授权后仅接管测试应用。使用独立 Dev 和合成配置，按关、开、关三次重连。分别核对系统隧道地址、路由、包名范围和双向数据 | IPv4 每次可用。双栈环境中，开启后可建立 IPv6 连接。应用列表变化引发重建后保持当前地址族。系统拒绝 IPv6 地址时回落 IPv4，拒绝已添加地址的配套路由时终止建立 |
| 业务回归 | 选择持续更新的公开内容页，同时核对新建连接和数据刷新 | 不能只根据首页联网判定业务正常。只记录连接协议、端口、计数和结果，测试后恢复原配置 |

`af9ca76` 的 ARM64 压缩 Dev 在 Android 17 真机完成三轮重连。仅接管一个行情应用，TCP 9528 依次建立 IPv4、IPv6、IPv4 连接，分时和五档均有数据。备用转发路径仅核对配置，未做同场景真机测试。

<details>
<summary>DNS 例外、策略与网络设置</summary>

| 范围 | 输入 | 结果 |
| --- | --- | --- |
| M16 · 模式和持久化 | 复用桌面 `DnsMode`。旧配置同时开启加密和自定义，切换模式，模拟两次提交及文件无法写入 | 自定义优先。第二次过期编辑被拒绝。写入失败未修改模式和内容，恢复可写后重试成功并核对落盘 |
| M16 · 策略 | Rust 解析 8 / 9 个上游、64 / 65 条策略和例外、空行、含等号的 DoH 参数、非法域名、超过 64 KiB 的规范化响应 | 合法输入通过，错误返回项号，不回显 URL。拒绝保存无法重开的草稿。内置例外和加密上游直接来自内核常量 |
| M16 · 解析与监听 | `mobile_dns` 切自定义 → 加密 → 跟随 → 自定义，`mobile_network` 开混合与 SOCKS 双监听 | 五个回环解析器和七次请求成功。草稿还原内容一致，停机不返回监听。加密模式只核对写入和预设，未向公网发 DNS 请求 |
| M13、M16 · 手机待验 | 单双列来回切换、退出重开，核对原分组和出口。模拟端口占用后复制回退地址。编辑两条策略，批量改一条、删除一条，恢复内置例外并重新连接 | 按实际偏好、剪贴板、查询命中和回包验收 |


网络配置复核看 `mobile_network` 的 81、82 和 `mobile_dns` 的 102–108。后者分别验证节点域名、直连、分域优先、默认解析、只到备用服务器的域名、运行中改为真实地址并遵循分流后的默认与分域解析。普通域名可并发请求主备。每条连接双向各收发 512 字节，同时检查 DNS 实收名称、旧请求拒绝与停机后的配置。此项使用主机内核，不代表手机系统隧道已验证。

手机复核时从系统文件选择器导入同类合成文件，先关内核预览，再开启限定 QA 包的 Dev VPN。编辑后检查旧版本与新出口，退到后台再回来验证输入保留。切页、换订阅和退出后旧预览不可再读。仅使用无敏感数据的测试文件，安全窗口不做原文截图。锁屏、服务回收和自动更新需另记设备行为。

</details>

### 同包升级前的本地复核

<details>
<summary>读取旧订阅和历史，检查迁移、重试与回退</summary>

从仓库根目录运行，使用 JDK 17、Android SDK 36 与 Gradle 缓存中已有的 `org.json` 主机实现。它只加入下列命令的类路径。两端分别读取 `android/tests/fixtures/legacy-profiles.json` 和 `legacy-history.json`。Java 使用本次运行创建的临时密钥构造旧版存储，Rust 在临时目录验证迁移和回滚。

```powershell
$sdk = Join-Path $env:ANDROID_HOME "platforms/android-36/android.jar"
$gradleHome = if ($env:GRADLE_USER_HOME) { $env:GRADLE_USER_HOME } else { Join-Path $HOME ".gradle" }
$jsonCache = Join-Path $gradleHome "caches/modules-2/files-2.1/org.json/json/20240303"
$jsonJar = Get-ChildItem -LiteralPath $jsonCache -Filter json-20240303.jar -File -Recurse | Select-Object -First 1
if (!$jsonJar) { throw "org.json 20240303 required on the host" }
$out = New-Item -ItemType Directory -Path .local/legacy-test -Force
$cp = "$($jsonJar.FullName);$($out.FullName);$sdk"
javac --release 11 -encoding UTF-8 -cp $cp -d $out.FullName android/java/src/app/clashlite/android/LegacyProfiles.java android/tests/LegacySmoke.java android/tests/LegacySnapshotSmoke.java
if ($LASTEXITCODE) { throw "javac" }
java -ea -cp $cp app.clashlite.android.LegacySmoke
if ($LASTEXITCODE) { throw "LegacySmoke" }
java -ea -cp $cp app.clashlite.android.LegacySnapshotSmoke android/tests/fixtures/legacy-profiles.json
if ($LASTEXITCODE) { throw "LegacySnapshotSmoke" }
cargo test --locked -p clashlite --lib -- subscriptions::legacy:: service::legacy:: subscriptions::storage::
```

设置并校验本机 `CLASHLITE_TEST_EXE` 后分别执行下列三项。每条命令应实际执行一项测试。仅使用回环和合成节点，系统 VPN 与正式签名不在本项范围内。

```powershell
cargo test --locked -p clashlite --lib -- subscriptions::legacy::tests::live_same_feed_refresh_keeps_upgraded_selectors_and_distinct_choices --exact --ignored
cargo test --locked -p clashlite --lib -- subscriptions::legacy::history::tests::live_archived_profiles_restore_or_copy_without_the_legacy_link --exact --ignored
cargo test --locked -p clashlite --lib -- subscriptions::legacy::tests::live_migrated_set_retries_after_outage_and_routes_to_the_saved_node --exact --ignored
```

历史迁移只转入订阅正文、时间和节点数。同一配置的不同保存时间按正文去重，旧版历史中的链接、临时授权和应用清单不进入新目录。确认只迁移当前配置会保留旧存储，之后新版历史中不会再自动补录旧版本。

</details>

### 真机回环

测试前在手机上关闭与测试无关的 VPN。仅在已获授权的测试设备上安装 Dev 和两个 QA 包。首次系统授权由设备持有人确认。以下命令中的 `$serial` 为本次授权设备的序列号。

<details>
<summary>安装独立测试包，复核权限、出口、智能分流和故障恢复</summary>

```powershell
python -B android/tests/build_probes.py
adb -s $serial install -r .local/route-probes/alpha.apk
adb -s $serial install -r .local/route-probes/beta.apk
adb -s $serial install -r android/app/build/outputs/apk/debug/app-debug.apk
adb -s $serial reverse --list
```

单独终端运行 `python -B android/tests/route_fixture.py`，默认 15 分钟退出。确认 19280–19284 空闲后建立反向转发。若任意端口已被占用，保留原映射并退出。

```powershell
19280..19284 | ForEach-Object { adb -s $serial reverse --no-rebind "tcp:$_" "tcp:$_" }
adb -s $serial shell am start -n app.clashlite.qa.alpha/qa.fixture.ShareProbe --es sample text
```

| 分享样本 | 预期 |
| --- | --- |
| `text`、`txt`、`qr` | 明文预览回环链接。提交前不下载，取消不留订阅。文件和图片先确认读取 |
| `yaml` | 与 `/combined.yaml` 同源，含 CRLF、锚点、筛选、节点源和规则集。核对 FromSet 组与 Sites |
| `path`、`empty`、`expired` | 路径文本不可作为文件读取，空图片与失效授权错误分开，均不覆盖现有订阅 |
| `large`、`unknown` | 分别声明超限和隐瞒大小。均在超过 8 MiB 时拒绝订阅，不保留部分文件 |
| `timeout` | 受控管道保持 33 秒。30 秒后界面可重试，迟到结果不能覆盖新选择 |

在应用里设置「仅代理所选应用」，仅选择 QA Alpha、Beta。导入 `/select-a.yaml`，规则模式选 AppExit 后检查三条路由。只有其中一个测试包被接管时，另一个位置填 `bypass`，禁止把直连标记 92 当作未接管。

```powershell
python -B android/tests/verify_device.py --serial $serial routes 90,91,92 90,91,92
python -B android/tests/verify_device.py --serial $serial --foreground routes 90,91,92 90,91,92
```

默认使用后台测试框架。`--foreground` 仅冷启动两个指定的 QA 包，支持 `routes`、`dual` 和 `resolver`。它核验本次启动时间和进程，仅读取测试标签，等待读取结果时不会重发请求。

用 `/select-a.yaml` 选择 AppExit 后执行 `traffic bulk bulk`。每个应用分 128 块各发出和核对 2 MiB 数据，测试期间观察首页实时速率及两个曲线时间窗。每块内容都必须一致，不能只凭首页数字判断成功。

双栈测试使用 `/dual-a.yaml` 和 `/dual-b.yaml`。自定义 DNS 仅指向 `tcp://127.0.0.1:19284`。QA 12 使用默认不做 Fake IP 的 `resolver.home.arpa` 检查真实 A 和 AAAA，期望值为 `198.51.100.53` 和 `2001:db8:53::1`。纯地址规则单独使用 `192.0.2.123` 和 `2001:db8::123`。普通测试域名仍要求返回映射地址。先解析再访问纯地址，以检查两组结果互不干扰。

用 `/match-a.yaml` 验证无 DNS 段、无域名规则、出口只支持 TCP 的订阅。关闭应用内自定义 DNS，选 WebExit，重新建立隧道后运行 `first 91 91` 和 `routes 91,91,91 91,91,91`。这份订阅把所有请求交给同一代理，因此名为 `direct.test` 的探针也应走 WebExit。将首次解析错误和代理连接错误分开记录。

另测智能优先级时，导入 `/smart-a.yaml`，选择 AppExit。在应用内关闭预设 DNS，设置唯一 DNS 为 `tcp://127.0.0.1:19284`，确认无其他上游或分域策略，端口 7890。两测试包都选中时去掉 `--alpha-only`。下例分别对应原订阅、开启国内优先和开启海外回国优先，逐次在界面应用相应方案后再运行。

```powershell
python -B android/tests/verify_smart.py --serial $serial --alpha-only 91 91
python -B android/tests/verify_smart.py --serial $serial --alpha-only 92 90
python -B android/tests/verify_smart.py --serial $serial --alpha-only 90 92
```

接管两个 QA 包时，在同一模式下追加 `--tun` 测试。两个数字按国内、海外的顺序填写。应用规则使 Beta 的出口不同时，用 `--beta` 单独声明它的预期值。

```powershell
python -B android/tests/verify_smart.py --serial $serial --tun 91 91
python -B android/tests/verify_smart.py --serial $serial --tun 92 90
python -B android/tests/verify_smart.py --serial $serial --tun 90 92
```

默认路径只向手机回环代理端口发送固定目标。使用 `--tun` 时，探针检查 VPN 的单一 DNS 地址和私有 DNS 状态，通过指定 VPN 网络解析测试名称，核验映射地址，再用该网络的套接字请求回包。脚本核对 Dev 进程所属 UID、VPN 范围、测试配置和解析器，结束后释放临时转发。混合端口和应用 TUN 结果分开记录。测完在 Dev 设置中关闭本次自定义 DNS。

切换出口或分流策略后，按期望分别填写各目标的回复。以 `--help` 查看其他检查。确认应用断开、Dev VPN 已退出，并删除本次成功建立的每一条转发，如 `adb -s $serial reverse --remove tcp:19280`。禁止清除设备上的所有映射。

</details>

## 订阅与协议回归

使用锁定版本的 Concord 可执行文件和源码。所有地址均由测试生成，仅在回环接口启动监听。WireGuard 和 MASQUE 使用独立的内存网络栈。不要传入实际订阅、密钥或在线节点。Python 3.10+ 环境需安装 cryptography，扩展用例另需 paramiko、h2、aioquic。这些依赖不进入 APK。

### Compose 共享导入实测

Windows 回环，主仓库共享导入与本地 Concord。每个输入分别走文本与暂存文件，两条路径的解析结果相同后，才使用固定回环目标测试内核。延迟值不代表公网速度。手机系统分享、文件授权和 VPN 在 [真机矩阵](#验收矩阵) 单独验收。

HTTP 和 AnyTLS 新增分享链接、Base64 两种入口。重新执行下表全部 42 组输入，22 组 YAML、9 组 Base64 和 9 组分享链接完成指定链路的测速和收发。另两组 YAML 仅核对无对端时不会转为直连。

<details>
<summary>逐项核对 YAML、Base64、分享链接与内核回包</summary>

| 样本 | YAML | Base64 | 分享链接 | 内核加载 | 测速和指定出口回包 |
| --- | --- | --- | --- | --- | --- |
| anytls | 通过 | 通过 | 通过 | 通过 | 通过 |
| easytier | 通过 | — | — | 通过 | 无对端，测速失败且未直连 |
| gost-relay | 通过 | — | — | 通过 | 通过 |
| http | 通过 | 通过 | 通过 | 通过 | 通过 |
| hy2 | 通过 | 通过 | 通过 | 通过 | 通过 |
| hysteria | 通过 | — | — | 通过 | 通过 |
| hysteria2 | 通过 | 通过 | 通过 | 通过 | 通过 |
| masque-h2 | 通过 | — | — | 通过 | 通过 |
| masque-h3 | 通过 | — | — | 通过 | 通过 |
| mieru-tcp | 通过 | — | — | 通过 | 通过 |
| mieru-udp | 通过 | — | — | 通过 | 通过 |
| naive | 通过 | — | — | 通过 | 通过 |
| openvpn | 通过 | — | — | 通过 | 无对端，测速失败且未直连 |
| shadowquic | 通过 | — | — | 通过 | 通过 |
| snell | 通过 | — | — | 通过 | 通过 |
| socks5 | 通过 | — | — | 通过 | 通过 |
| ss | 通过 | 通过 | 通过 | 通过 | 通过 |
| ssh | 通过 | — | — | 通过 | 通过 |
| ssr | 通过 | — | — | 通过 | 通过 |
| trojan | 通过 | 通过 | 通过 | 通过 | 通过 |
| tuic | 通过 | 通过 | 通过 | 通过 | 通过 |
| vless | 通过 | 通过 | 通过 | 通过 | 通过 |
| vmess | 通过 | 通过 | 通过 | 通过 | 通过 |
| wireguard | 通过 | — | — | 通过 | 通过 |

</details>

共 42 项输入，其中 40 项有测试对端。横线表示未提供该输入形式。hy2 是 hysteria2 的别名，TCP、UDP 和不同 HTTP 版本按实际测试样本分行。OpenVPN、EasyTier 的实际组网仍未证明。

### 分享链接与订阅更新

桌面输入框、Android 分享和二维码使用同一套 Rust 地址分类与链接转换。下表 15 组均使用合成数据。两组 HTTPS 只在本地判断地址，并未请求外部服务。

| 组数 | 输入 | 验收 |
| --- | --- | --- |
| 2 | HTTPS 备注含空格、百分号编码 | 保存完整备注，保留查询参数 |
| 3 | 订阅地址带用户信息、名称含编码换行、端口 65536 | 拒绝导入 |
| 2 | Trojan 原始名称和编码名称 | 空格、方括号、竖线和加号保留，只解码一次 |
| 2 | 裸 HTTP 主机加端口、有备注的 HTTP 节点 | 本地处理，无订阅请求 |
| 2 | HTTP 排在 Trojan 之前或之后 | 两个节点都保留，顺序不变 |
| 2 | Base64 单节点和混合列表 | 名称和原始列表一致 |
| 2 | AnyTLS 链接和 YAML | 两种格式各保留一个节点 |

10 组有效本地输入各走文本和文件两次，逐项比对内核校验后的节点数、名称和顺序。另测显式 80 端口、IPv6、同名节点、保留名称、整行注释、换行的 Base64、截断编码、错误端口及不支持的协议。1,500 个同名节点逐个比对端口和生成分组成员。

本地 HTTP 服务先返回两个有效节点，再分别对单次和批量更新返回含坏节点的明文及 Base64 列表。两次都应报错，并保留原配置的全部字节。最后重试应更新为三个节点。回环请求核对查询参数和备注隔离，模拟按客户端过滤的面板另验导入和更新均保留 99 个节点。以上均为主机测试。

```powershell
cargo test --offline --locked -p clashlite --lib -- subscriptions::links::tests::imports
python scripts/android_recheck.py --concord .local/p0-core/concord.exe --suite profiles --suite mobile_session
```

### 基础与扩展

```powershell
python scripts/android_protocols.py .local/p0-core/concord.exe --extended --offline
```

脚本先编译共享解析器的测试程序，再生成临时证书、节点和回环服务。正向用例逐项要求导入成功、启动成功、测速成功、连接链包含目标节点、实际 HTTP 响应含测试标记。测速值只用于检查能否建立连接。SSH 使用临时 ECDSA 主机密钥。SSR 覆盖 origin 与 plain 组合。无服务端的 OpenVPN、EasyTier 必须能导入并启动，随后测速失败且未收到直连标记。

### 隧道对端

<details>
<summary>生成隧道测试对端并复核回包</summary>

在仓库根目录执行。目标目录必须是全新路径。先按 Concord 的构建要求准备 Rust、CMake、Clang 和平台编译工具。Windows 下固定测试构建的调试信息设置能降低链接开销。

```powershell
python scripts/android_protocol_peers.py .local/concord-src .local/peer-src
Push-Location .local/peer-src
try {
    $env:CARGO_PROFILE_TEST_DEBUG = "0"
    cargo test --locked -j 2 -p concord-proxy --lib --no-run
} finally {
    Pop-Location
}
# 将 --peers 后的路径替换成 cargo 最后打印的测试程序路径
python scripts/android_protocols.py .local/p0-core/concord.exe --extended --offline --peers PATH_TO_CONCORD_PROXY_TEST
```

仅在临时副本内追加测试入口，不修改上游源码或运行包。完整矩阵包含 WireGuard、MASQUE HTTP/2 与 HTTP/3。核对每条 matrix 与 offline matrix 输出以及进程退出码，任何缺项、超时或清理异常都需要复查。不要提交临时目录、私钥或节点配置。

上游还有一组可以单独执行的协议测试。运行 `PATH_TO_CONCORD_PROXY_TEST openvpn:: easytier:: --test-threads=1`。其中两项真实组网测试需要额外构建 EasyTier 动态库，默认 APK 未打包该库。不能据配置通过或无对端失败推断支持实际组网。

主机回环不覆盖 Android 系统文件选择器、系统分享、VPN 授权或实际应用身份。真机使用相同的合成配置，在独立 Dev 版逐步确认导入、切换、测速与系统隧道回包。

</details>

### 两个包访问同一域名

这是独立 Dev 的封闭回环测试。工具不更改电脑代理或系统路由，不读正式版，不扫描已装应用，不自动安装或启动 VPN。需要 Python 3、Android SDK 35、Build Tools 35.0.0、JDK 及 Android 默认调试密钥。先在本地运行以下命令。

```powershell
python android/tests/build_probes.py
python -B android/tests/verify_routes.py .local/p0-core/concord.exe
```

构建输出为 `.local/route-probes/alpha.apk` 与 `beta.apk`。两个应用均叫「ClashLite QA 测试」，包名分别为 `app.clashlite.qa.alpha` 和 `app.clashlite.qa.beta`。可据此验证中文搜索、同名区分及卸载后刷新。主机验证启动临时 Concord，用本地进程名代替 alpha 测试应用规则，再用不匹配当前进程的配置验证域名规则。基础配置使用合成 DNS 地址。另有 `sub-a.yaml`、`sub-b.yaml` 和 `set-a.yaml`、`set-b.yaml` 两组，分别把应用条件放进子规则和内嵌规则集。两组关闭 DNS，避免因为 DNS 开启而掩盖隧道选择错误；主机直接以域名发送 CONNECT。只接受 one.test 和 two.test 的 CONNECT 请求，回包为一个字节，出口不会向外转发。默认规则拒绝其他流量。主机通过不能证明 Android UID 识别正常。

#### 真机操作

1. 只在获授权的测试手机安装上述两个 QA 包及 Dev。先确认系统没有其他 VPN。若安装较早的 QA 包时包含界面自动化工具，覆盖前应结束其操作并保留测试所需的构建副本。
2. 在电脑启动 `python android/tests/route_fixture.py`，15 分钟后自动退出。用 `adb -s SERIAL reverse --list` 确认 19280–19283 未被占用，用 `adb -s SERIAL reverse --no-rebind tcp:19280 tcp:19280` 设置回环映射，对另外三个端口分别重复。不要移除已有映射。
3. 在 Dev 界面导入 `http://127.0.0.1:19280/a.yaml` 和同目录的 `b.yaml`。选择原订阅规则，关闭会覆盖 DNS 的自定义设置，先确认 VPN 仅包含上述两个 QA 包。切勿将默认拒绝的 QA 配置用于整机。
4. 从界面选 A，启用临时 VPN。分别执行下列两条指令。再从界面切换 B 并重复，记录命中规则、两条出口日志及返回标记。每步截图，避免截入个人数据。

```powershell
adb -s SERIAL shell am start -n app.clashlite.qa.alpha/qa.fixture.RouteProbe --ez probe true
adb -s SERIAL shell am start -n app.clashlite.qa.beta/qa.fixture.RouteProbe --ez probe true
adb -s SERIAL logcat -d -s ClashRouteQA:I
```

| 配置 | alpha 访问两个域名 | beta 访问两个域名 |
|---|---|---|
| A | PROCESS-NAME，均为 90 | DOMAIN，均为 91 |
| B | PROCESS-NAME，均为 91 | DOMAIN，均为 90 |

另有独立对照 `direct.test:19283`，两份配置均应返回 92。合成地址进入 VPN 后由首条域名规则命中 DIRECT，内核按静态 hosts 解析至回环监听器。必须保留 `use-hosts: false`，否则 DNS 会提前返回回环地址，探针将拒绝测试。验收时同时检查客户端回包、内核 DIRECT 记录与本地监听日志。

只包含 alpha 时，beta 应报告 bypass 且不发起请求。无活跃网络或无法读取网络能力时应报告 unavailable，不能视作绕过 VPN。没有合成地址、DNS 失败、超时、收到错误标记或 VPN 中途变更都不能算通过。若系统拒绝包名枚举，使用完整包名搜索，不修改手机安全设置。

结束后先从 Dev 停止临时 VPN 并检查系统状态，清理 QA 订阅及测试选择，仅移除本轮建立的四个映射和本轮安装的测试包。退出电脑回环服务。不要操作正式应用。

## 性能复测

性能采样只使用独立 Dev，迁移验收使用单独的合成测试包。记录 git 提交、构建参数、系统版本、屏幕刷新率、网络和设备温度。同一构建的各场景保持 APK 摘要相同，不同构建的对照分别列出摘要。发行参数测量和日常 Dev 基线分开记录。采集脚本只读 Dev 状态，不开关 VPN，也不重置系统统计。

目标见[发布前验收](#发布前验收)的 R05–R08。包体按[包体与系统兼容性](#包体与系统兼容性)核对。

### 内存和耗电

将 adb 加到当前终端 PATH，确认设备已授权。每个场景先稳定一分钟，记下包名、隧道状态、合成订阅和测试节点。脚本按应用 UID 纳入主进程、服务和 CLI，分别输出各进程和合计 PSS。

```powershell
python scripts/android_metrics.py capture --serial SERIAL --seconds 30 --samples 5
```

每个采样点先按 UID 汇总 PSS，再取整段的中位数和峰值。分进程中位数供定位开销使用，不能直接相加。未传 `--samples` 时只测首尾。录制帧时间期间不穿插内存查询，避免干扰滚动。采样期间若进程发生变化，单核 CPU 百分比留空。任意采样点有外接供电或无法确认供电状态，都不报告电量差值。

- 分别记录首页前台、锁屏、返回桌面、划掉任务四种状态。每次测量前后用隔离测试应用验证同一个出口标记，进程消失、替换或连接中断单列。
- 对比断开、代理空闲、固定速率传输三个场景。保持网络、亮度、屏幕状态一致。使用已配置的无线调试或独立功耗仪，避免 USB 供电影响。每组至少 30 分钟，重复三轮，记录设备总电量变化、应用单核 CPU 百分比和 APK 唤醒次数增量。
- 供电中、电量计不可用、进程替换、统计重置或系统不开放计数器时，相关字段可能为 null。设备电量差包含系统负载，不能直接归为应用耗电。APK wakeups 不覆盖所有内核唤醒。参考 [Android dumpsys](https://developer.android.com/tools/dumpsys)。

### 服务进程边界

Compose Dev 由主进程绘制页面，服务进程 `:vpn` 运行 `CoreService`、系统 VPN、通知和磁贴。旧 NSH 对照版的单进程结论单列。测试前用 [应用清单](../android/app/src/main/AndroidManifest.xml) 和设备上的进程名核对构建路径。

- 主进程通过 [ServiceClient](../android/app/src/main/java/app/clashlite/android/ServiceClient.kt) 绑定非导出的 [CoreService](../android/app/src/main/java/app/clashlite/android/CoreService.kt)。核对调用 UID、绑定代次和分页版本。整组节点按 48 项分页。二维码扫描单独传递有限尺寸的亮度数据。
- 服务加载 Rust，持有控制器、系统 TUN、套接字保护和应用归属回调。内核按当前路径在服务进程内运行或另启 CLI。记录同一 UID 下主进程、服务、CLI 和临时工作进程的 PSS，分项比较 Java、Native Heap、Graphics 及共享库。
- 解绑后停止界面采样。共享会话在挂起时忽略迟到的连接、规则和节点源结果，保留通知所需的分组。运行 `cargo test --locked -p clashlite --lib mobile_background_discards` 复核内存中的 1,200 条连接和规则。图形资源与总内存另用设备实测。
- 回收主进程前后分别从两个 QA 应用验证出口，重绑后核对新快照、通知、内核实例和 TUN。服务进程退出、系统撤销授权和主动断开分别记录，排查界面显示断开但系统仍有隧道的情况。

#### 24129PN74C 首页与后台

2026-12-31，Android 17（API 37），ARM64。同一台手机、同一套 120 节点回环配置和两个 QA 应用。构建与摘要见 [ARM64 Dev 包体复测](#arm64-dev-包体复测)。USB 供电，屏幕 1200 × 2670。测冷启动时关闭 VPN，使用 `am start -W -S`，先跑一次，再取五次 `LaunchState: COLD` 的 `TotalTime`。基线为 94、104、97、94、98 ms，优化后为 109、101、98、95、93 ms。中位数 97 → 98 ms，未观察到明显加速。此项不计订阅和内核就绪耗时。

首页静置 10 秒，单独录制 FrameTimeline。录制开始时基线电池温度为 20.0 °C（未连接）、24.8 °C（已连接），优化包为 25.1 °C、25.3 °C。CPU 按同 UID 进程的时钟增量计算，100% 表示占满一个核心。以下是窗口实际呈现的帧率。空闲星图与呼吸灯共享约 30 次/秒的重绘，查询时星图按 60 次/秒更新，定位过渡与列表手势仍跟随系统帧。其他状态刷新也会触发绘制。

| 首页状态 | 平均 FPS（前 → 后） | 单核 CPU（前 → 后） | 迟到帧（前 → 后） | 丢帧（前 → 后） |
| --- | ---: | ---: | ---: | ---: |
| 未连接 | 121.37 → 30.00 | 126.59% → 26.09% | 0 → 0 | 0 → 0 |
| 已连接 | 120.89 → 30.82 | 132.05% → 28.65% | 5 → 0 | 0 → 0 |

内存单独测量，每组 5 个样本，间隔约 6 秒。已连接的首页、退到桌面和结束任务三个场景，在采样前分别等待 35、62、45 秒。未连接时未挂载界面测试包，两次的预热时长和录制顺序有所不同。已连接时用同签名测试包驱动 UI，结束任务用 `finishAndRemoveTask()`，此时自动化仍附着在 UI 进程，系统尚未回收该进程。表内数据为 PSS，单位 KiB。峰值取 5 个采样点的最大值。

| 场景 | 合计中位数 | UI 中位数 | `:vpn` 中位数 | UI 图形中位数 | 合计采样峰值 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 首页未连接 | 119,607 → 109,950 | 80,755 → 70,043 | 38,852 → 39,907 | 31,708 → 28,896 | 120,999 → 114,336 |
| 首页已连接 | 123,031 → 112,318 | 81,026 → 71,073 | 42,005 → 41,233 | 31,416 → 29,888 | 141,263 → 121,318 |
| 返回桌面，VPN 保持 | 87,437 → 81,558 | 45,885 → 40,844 | 41,556 → 40,714 | 2,524 → 2,276 | 87,445 → 81,570 |
| 结束任务，VPN 保持 | 80,234 → 76,112 | 38,704 → 35,399 | 41,538 → 40,713 | 0 → 0 | 82,542 → 79,388 |

首页已连接时，UI 进程 Native Heap 中位数从 25,616 降至 18,324 KiB。结束界面任务后的最后一次采样，两包的图形分项都归零，基线仍有 1 个 Activity 和 7 个 View，优化包均为 0。对象回收时间有差异。优化包的 UI 进程 PSS 中位数仍为 35,399 KiB，服务进程的代码映射约占 25,180 KiB。未连接时服务进程中位数上升 1,055 KiB。以同 UID 合计核对，开窗和后台内存两项都未达标。

两份 Dev 都在已连接首页、退到桌面和结束任务前后验证 QA Alpha、Beta 的独立出口标记。每份包各 6 次检查均通过，各自的隧道编号保持不变。

补测时移除自动化测试包与回环映射，恢复原来的 5 份配置和默认列数。直接启动优化包，保持 VPN 关闭，当前订阅为 120 节点。5 次采样的合计 PSS 中位数为 109,221 KiB，随后 10 秒首页平均 30.00 FPS，单核 CPU 25.75%。上表中优化包的未连接测量还保留一份未选中的 1,200 节点测试配置，已连接测量前已删除。

#### 关闭界面与大列表复测

[测试说明与复算方法](benchmarks/2026-12-31/README.md) · [55 条 PSS 样本](benchmarks/2026-12-31/samples.csv) · [性能摘要 JSON](benchmarks/2026-12-31/summary.json)

2026-12-31，24129PN74C，Android 17。对照上一轮压缩 ARM64 Dev `032fa096` 和本轮 Dev `652d0d26`（28,522,880 字节）。两个 APK 内的 6 个原生库解压后分别逐字节一致。全程使用合成配置，不主动触发 GC。PSS 按同 UID 合计，每组 5 次取中位数。采样最大值只代表实际测到的样本，原生堆只统计 UI 进程的已分配内存，不能与 PSS 相加。

VPN 接管 QA Alpha、Beta，通过 ADB 回环验证 `node_matrix(1200)`。访问 `one.test` 时按域名走 Proxy 组的 WebExit，两个应用均收到 91。

| 已连接，1,200 条双列 | 对照包 | 本轮 Dev |
| --- | ---: | ---: |
| 25 页 UI 原生堆采样最大值（KiB） | 73,870 | 43,832 |
| 末页合计 PSS 中位数（KiB） | 156,239 | 132,347 |
| 末页合计 PSS 采样最大值（KiB） | 185,443 | 152,671 |
| 移除任务后合计 PSS 中位数（KiB） | 116,183 | 47,028 |
| 其中 UI 进程（KiB） | 71,028 | 进程已退出 |
| 其中 `:vpn` 进程（KiB） | 45,155 | 47,028 |

末页 PSS 仍按 5 次、间隔 6 秒采集。两包 UI 的代码映射 PSS 分别约 22,708 和 9,692 KiB，合计差值也受系统共享页影响。末页画面相同。本轮另点击 QA-1195 的闪电图标，显示 40 ms，与服务返回一致，选中出口不变。这是本机回环延迟。

关窗前先退出测试驱动，单独移除前台的 Dev 任务。确认 VPN 仍能转发后等 3 秒，每 5 秒采样，合计 5 次。对照包关窗后仍有 UI 进程，新包系统记录为 `EXIT_SELF`，退出码 0。重新打开时只有 UI 进程号变化，VPN 进程和网络编号不变。关窗后合计 PSS 减少 59.5%，服务进程单独统计增加 1,873 KiB。

断开 VPN 后，按单列、双列顺序各跑一次完整分页。每次从 48 条开始，滑动并点 24 次「查看更多」，核验全部 25 个计数和末行 QA-1200。到末页起每 6 秒采样，包含界面测试驱动。对比两包末页内容区截图（1200 × 2200），连接测试 VPN 时逐像素一致，离线时仅 QA-1195 新保留的 40 ms 延迟文字有差异。

| 离线加载 1,200 条 | 合计 PSS 中位数（KiB） | 合计 PSS 采样最大值（KiB） | 第 25 页 UI 原生堆（KiB） |
| --- | ---: | ---: | ---: |
| 单列 | 127,576 → 125,974 | 157,512 → 144,631 | 46,286 → 30,293 |
| 双列 | 131,585 → 128,936 | 171,500 → 152,100 | 52,165 → 33,426 |

双列加载全部节点后，按下文手势录两轮 Perfetto。对照包 60.62 / 60.63 FPS，本轮 60.72 / 60.72 FPS，帧间隔 P95 最高分别为 16.477 / 16.473 ms。两轮合计迟到帧从 4 变为 5，丢帧均为 0，缓冲堆积标记从 1,392 变为 691。高刷新率仍需另测。

切回原来的 120 节点合成配置，确认只接管 QA Alpha、Beta，按应用分流的回包分别为 90、91。

| 已连接，120 条 | 合计 PSS 中位数（KiB） | UI 进程 | VPN 进程 |
| --- | ---: | --- | --- |
| 首页返回并结束任务 | 46,284 | 已退出 | 保持 |
| 重开首页，等待 30 秒 | 117,000 | 新进程 | 保持 |
| 先回桌面，再移除任务 | 46,448 | 已退出 | 保持 |

首页每 6 秒采样，结束任务后每 5 秒采样。节点页返回、Activity 重建、关窗后约 230 毫秒内重开、单独回桌面都保留原 UI 进程。两次真正结束任务均记录正常退出，关窗、重开前后的 VPN 进程、网络编号和两个应用的回包保持不变。该组未测长时间待机或系统内存压力。

#### VPN 回环传输

基线和优化包分别建立一次 Dev 隧道，每次只接管 Alpha 和 Beta。测试在电脑回环服务和手机之间走 ADB reverse，每个应用逐块发送 128 × 16 KiB，并验证回包内容与顺序。

| 结束界面任务后的场景 | 基线 | 优化后 |
| --- | ---: | ---: |
| 断开，约 35 秒，应用单核 CPU | 0.280% | 0.392% |
| 连接空闲，约 35 秒，应用单核 CPU | 0.308% | 0.308% |
| 限速回环，上行和下行各 4 MiB，应用单核 CPU | 1.159% | 1.135% |
| 限速回环，一对测试应用用时 | 34.610 s | 34.578 s |
| 无额外等待，每 2 MiB 上行与等量回包的中位时间 | 367.33 ms | 364.86 ms |
| 无额外等待，服务进程累计 CPU 时间 | 0.82 s | 0.85 s |

限速时每块回包前等待 125 ms。取消等待后先预热一对，再测 6 对，共上行 24 MiB、下行 24 MiB。12 次回环的服务端计时范围为 341.88–387.91 ms 和 332.47–402.50 ms。两组范围重叠，结果只适用于这条串行回环链路，无法推算公网吞吐或加密协议性能。空闲和限速测量的 APK 唤醒增量均为 0，断开后计数不可用。USB 供电下未测电量差，R08 仍待无外接供电的三轮长测。

#### 规则页解绑

在 24129PN74C 上分别安装清理规则缓存前后两份压缩 Dev。两包解压后只有 `libclashlite_android_ffi.so` 不同。使用同一份 1,200 节点、20,000 行规则的合成配置，全程关闭 VPN。前台打开规则页后检查总数、第一条与最后一条，移入后台 12 秒后每 4 秒采样一次，共 5 次，返回规则页重复校验。两包均能重新读到原规则。

| PSS 中位数（KiB） | 清理前 | 清理后 |
| --- | ---: | ---: |
| 规则页打开时的服务进程 | 60,855 | 60,979 |
| 退到后台的服务进程 | 48,080 | 45,198 |
| 其中 Native Heap | 15,208 | 12,264 |
| 后台同 UID 合计 | 89,291 | 86,178 |

桌面和 Android 复用同一套规则查询缓存失效逻辑。解绑时清空已解析的快照，暂停期间跳过队列里的界面请求。已在解析中的请求也不能回填过期快照。用 `cargo test --locked -p clashlite --lib --no-default-features mobile_detach_releases_rules` 验证旧快照释放、排队读取和重新打开后的更新。

### 滚动

#### 连续滚动复测

```powershell
python scripts/android_metrics.py fixture 120 | Set-Content -Encoding ascii .local/nodes120.yaml
python scripts/android_metrics.py fixture 1200 | Set-Content -Encoding ascii .local/nodes1200.yaml
python scripts/android_metrics.py capture --serial SERIAL --seconds 12 --trace .local/single.trace
python scripts/android_metrics.py frames .local/single.trace --processor PATH_TO_TRACE_PROCESSOR_SHELL
```

使用支持 [FrameTimeline](https://perfetto.dev/docs/data-sources/frametimeline) 的设备和本地 Perfetto 工具。导入对应合成文件，展开 QA 组，先预热一次，再分别测单列与双列。每组以相同的距离和速度连续往返滑动，记录操作时间和刷新率，每轮使用不同的 trace 路径。文件可能含其他应用的图层名，只在本地保留。

通过 Dev 进程或图层关联 SurfaceFlinger 显示帧，按显示令牌合并重复图层。首尾呈现时间之差用于计算平均帧率，P95 使用相邻呈现间隔的最近秩。滑动停顿会拉低平均值。缓冲堆积、呈现迟到和应用错过截止时间分列，帧标记可能重叠。`max_interval_end_ms` 表示最长间隔第一次结束时距本应用首帧的毫秒数，`intervals_over_50_ms` 统计超过 50 毫秒的间隔。手势间停顿也会产生间隔，丢帧按系统标记另计。无有效帧时测量失败。

#### 24129PN74C 滚动对照

同机 Android 17（API 37），1200 × 2670，压缩包见 [ARM64 Dev 包体复测](#arm64-dev-包体复测)。使用 `android/tests/route_fixture.py` 的 `node_matrix` 合成分组与长短混合名称。断开 VPN，分别选中 120 和 1,200 节点配置。每组先预热，再用同签名临时测试包给 Dev 窗口分发滑动，单次 400 ms，间隔 218 ms。每轮 16 次上下往返手势，Perfetto 录制 12 秒，每种组合两轮。单列和双列均验证实际卡片坐标。下表只测首批 48 条，斜线分隔两轮 FPS，迟到与丢帧为两轮合计。

| 节点与布局 | 基线 FPS | 优化后 FPS | 优化后较高 P95 | 迟到帧（前 → 后） | 丢帧（前 → 后） |
| --- | --- | --- | ---: | --- | --- |
| 120 单列 | 60.68 / 60.51 | 59.66 / 60.71 | 16.480 ms | 5 → 8 | 0 → 0 |
| 120 双列 | 60.68 / 60.60 | 60.70 / 60.69 | 16.481 ms | 2 → 3 | 0 → 0 |
| 1,200 单列 | 60.69 / 60.60 | 60.70 / 60.71 | 16.480 ms | 4 → 4 | 0 → 0 |
| 1,200 双列 | 60.69 / 60.73 | 60.53 / 60.62 | 16.478 ms | 0 → 6 | 0 → 0 |

八段分别求帧间隔数与呈现时长再汇总，平均帧率从 60.65 变为 60.54 FPS。基线共 5,561 帧，优化后 5,529 帧。应用错过截止时间从 1 次到 3 次，缓冲堆积从 2,079 次到 4,105 次，迟到从 11 次到 21 次。两组均未标记丢帧。

120 单列第一轮有两个超过 50 ms 的间隔，最长 131.82 ms，落在首帧后约 3.11 秒。间隔结束帧标记为 `Non Animating`，两帧之后出现刷新模式切换，无法据此确定停顿原因。第二轮最大间隔 16.53 ms。基线各轮最长 32.97 ms。保留首轮异常，待定向复测。额外请求 120 Hz 时，系统给测试窗口的实际刷新率仍是 60 Hz，未更改设备刷新率设置。

恢复原来的 5 份配置并断开 VPN 后，针对 120 节点单列再各跑 3 轮。基线为 60.71 / 60.72 / 60.72 FPS，共 2,080 帧，迟到 7 帧，丢帧 0。优化后为 60.61 / 60.71 / 60.63 FPS，共 2,093 帧，迟到 3 帧，第 1 轮有 1 个丢帧标记。基线和优化包最长间隔分别为 16.54 和 32.95 ms。两组复测均未再出现超过 50 ms 的间隔。

优化包单独验证完整分页。单列和双列各从头滑动并点 24 次「查看更多」，确认计数每次增加 48，最终为 1,200/1,200，末行可见 QA-1200。下表在最后一页附近测两轮。PSS 为到达末页后 24 秒内 5 个采样点的同 UID 合计，含界面自动化开销。峰值仅指采样点最大值。

| 已加载 1,200 条 | 两轮 FPS | 较高 P95 | 迟到 / 丢帧 | 缓冲堆积 | 合计 PSS 中位 / 峰值（KiB） |
| --- | --- | ---: | --- | ---: | ---: |
| 单列 | 60.71 / 60.72 | 16.478 ms | 2 / 0 | 697 | 148,734 / 192,430 |
| 双列 | 60.71 / 60.70 | 16.479 ms | 3 / 0 | 435 | 152,464 / 201,120 |

#### Compose 双列分页样本

<details>
<summary>M261DB 的 Debug 内存和帧时间样本</summary>

2026-12-30，M261DB，Android 17，ARM64，独立 Debug `b3914f21`。仅两个 QA 应用接入 Dev VPN。使用本机 `/matrix-1200.yaml`，先切换到第二个组，部分测速后取消。逐次执行列表滚动和“查看更多”，每页 48 条。25 个计数快照均保留当前节点。1,152 条时有一次未取得有效界面快照，确认仍停在原页后重试，最后看到第 1,200 个节点。切到倒数第二个节点后，两个 QA 应用的首域名回包都从 91 变成 90。

| 列表已加载 | UI PSS（KiB） | VPN PSS（KiB） | 两进程合计（KiB） |
| --- | ---: | ---: | ---: |
| 48 | 132,692 | 84,880 | 217,572 |
| 240 | 137,352 | 81,451 | 218,803 |
| 624 | 147,373 | 81,602 | 228,975 |
| 960 | 142,239 | 81,193 | 223,432 |
| 1,200 | 146,273 | 81,357 | 227,630 |

开始滚动时只清零独立 Dev 的 `gfxinfo` 计数。系统报告 6,498 帧、336 帧卡顿（5.17%），帧耗时 P50 为 14 ms、P95 为 48 ms、P99 为 61 ms。采样包含逐页加载、停顿和自动化操作。内存高于目标。该样本用于复现与优化，R06 和 R07 仍需优化构建、相同设备及连续手势的独立复测。证据保存在本地 `.local/v34/m80-*.log` 和 m81。

</details>

## 验收记录

按每条记录的设备、包和用例判断覆盖范围。涉及多个编号的结果按首个编号归类。同一套测试的历次运行不累计，历史记录中的“待真机”表示当时的状态。当前进度见[功能验收](#功能验收)与[发布前验收](#发布前验收)。

[Concord 打包](#r01-concord-打包复核) · [0.6.2 复核](#062-真机与构建复核) · [历次样本](#验证样本与环境) · [设备与包体基线](#dev-真机取证与包体基线) · [首版 Dev](#首版-dev)

### R01 Concord 打包复核

2027-01-01（UTC），Windows 本地，0.6.3 独立 Dev，ARM64，最低 API 28。输入版本和失败样本见[上游同步预演](v1.0/sync.md#本次同步预演)。候选基于临时合并树，未改动内核仓库或版本锁。未安装、未发布。

| Concord 输入 | 压缩 Dev APK 字节数 | 打包结果 |
| --- | ---: | --- |
| 锁定版 `97cb089` | 29,121,033 | 修复前后生成的入口、清单和依赖锁逐字节一致 |
| `97cb089` 与 `c6d556a` 的合并树 `c400e8e` | 29,123,605 | 新版统一导入通过。sccache 报错 206 后自动重试一次，完成构建 |

- 两包均通过 CLI、JNI、Geo、调试签名、16 KiB 对齐和摘要复核。API 28、29 缺失的必需符号均为 0。逐项比较 398 个归档条目，仅 `lib/arm64-v8a/libconcord_mobile.so` 内容不同，分别与对应输入库逐字节相同。
- 脚本回归覆盖无关错误直接返回、再次失败保留错误码，以及拒绝缺失、重复或含未知条件的权限导入。
- ARM64 共享库与 FFI 交叉检查通过。JVM 单测 268 项通过，Lint 无错误，5 条警告。两项 Gradle 检查跳过了内核准备，成品另行验证。

### 0.6.2 真机与构建复核

M261DB 和 24129PN74C，Android 17，ARM64。只在独立 Dev 与 QA 包内使用合成数据。图号和日志名为本地验收记录，前缀 second 表示第二台手机。

<details>
<summary>M01–M04 · 应用分流、网络和出口（6 条）</summary>

| 状态 | 编号 | 本轮结果 |
| --- | --- | --- |
| [x] | M04 · 出口与网络测试 | 小米 24129PN74C。QA `657de4e5` 核对加密缓存，按合成时间戳分别测试 0、885 秒命中与 900、901 秒失效。换网络标识不复用，明文只在请求显示时返回。QA `8cff43e2` 仅为出口查询加入本机合成响应计数。首页进出 10 次和冷启无新增请求，失败冷却内不重复，手动刷新可重试。断网不发请求，网络恢复、连接、JP 与 US 互换、断开均各 1 次。查询中往返节点页共 1 次。隧道 104 上 Alpha 固定 90，Beta 随美国、日本、美国返回 91、90、91。 |
| [x] | M01 | 同名 QA Alpha 与 Beta 按包名分别指派。系统应用筛选、智能出口重选和取消通过。Beta 卸载后显示缺失，删除后重开仍为未设置。重装换 UID 后恢复识别。新下拉中清除再选 WebExit，不出现保存对话框，Alpha 保持 AppExit。两包各访问三个测试域名，回包分别为 90、91。见 `m01-missing`、`m01-return`、`m01-reinstalled`、`m01-row36`、`m01-clear36`、`m01-back36` 和 `m02-live-original`。 |
| [x] | M02 | M261DB 卸载 Beta 后仅余 Alpha 且三路回包均为 90，启动时缺失的 Beta 重装后，新 UID 自动加入隧道，Alpha 与 Beta 各三路回包为 90、91。共享 UID 测试仅选 twinone，两个包均收到 90、91、92。24129PN74C 排除 Beta 后，系统仅在两个 QA 包中接管 Alpha，Beta 报告 bypass，Alpha 收到 90。测试前后网络编号一致，随后断开并恢复 QA 白名单。见 `m02-live-uid2-tun`、`m02-missing-after-tun`、`m02-missing-routes`、`m02-shared-vpn`、`second/m02-exclude-*`。 |
| 历史行为 | M04 | 旧版未作过决定的新配置首次连接询问出口查询方式。“仅本次”遇到测试出口拒绝外网显示重试，再连不重复询问。见 second/m04-first、m04-once、m13-start。只在合成环境验证，未向外部服务发送个人地址。 |
| [x] | M03 | 24129PN74C，移开测试目录内的两库缓存并断开 Geo 下载通道，冷启动从 APK 解出两库，摘要与 geodata.lock 相符。恢复通道后，首次连上代理自动下载，延迟上游响应期间和重载后两 QA 包均返回国内 90、海外 91，系统 VPN 网络号同为 497。每 7 天周期在隔离副本中模拟过期 8 天后自动更新，未改系统时间。手动更新以锁定的公开 GeoSite 文件替代 MMDB，原版本、两份摘要与源地址不变，冷启动仍返回 90、91。记录 m03-bundled、m03-after-update、m03-postbad、m03-fresh-summary。测试只隔离数据源，没有切断整机网络。 |
| [x] | M03 进程回收 | 24129PN74C 强制停止后遗留 9 个已知格式的运行目录，共 106222 KiB。仅在 Android 服务进程首次启动前清理，重开后旧目录剩余 0 个。带符号链接的测试目录和目标、已下载两库与元数据均保持原样。检查记录 m03-reclaim。 |

</details>

<details>
<summary>M05–M10 · 订阅、协议、备份与恢复（4 条）</summary>

| 状态 | 编号 | 本轮结果 |
| --- | --- | --- |
| [x] | M10、M11、M15 · 真机 Binder | 扩展子进程实际执行受控 JS 并返回 1 项变更。2 份合成订阅导出，停止内核后预览、取消和拒绝过期确认。读取今日及前 29 日的连续账本。应用与内核日志分别导出，核对来源、筛选、综合报告和合成敏感标记。 |
| [x] | M10 · 文件与 WebDAV | 小米 24129PN74C，QA `8d2ec768`。系统另存 2 份合成订阅、0 个链接，用小米文件管理器选回核对后取消。通过 Binder 连接仅在回环上的 WebDAV，MOVE 返回 412 后清临时文件并保留原版本，拒收损坏下载，取消后丢弃迟到结果，重试成功。以同一 APK 的 Rust 服务在独立测试目录从 0 恢复至 2 份，重新启动仍是 2 份，原 QA 库未执行合并。 |
| [x] | M09 · 相机与导入 | 小米 24129PN74C，QA `657de4e5`。真实相机打开后退出，系统占用由有到无，撤销临时权限后拒绝授权，从小米文件管理器选图，核对测试地址，取消后仍为 2 份订阅。只点击粘贴后才填入测试剪贴板内容，取消不导入。远程订阅生成的码按 0°、90° 灰度帧送入 Binder 扫码，返回内容与原链接一致，黑帧、截断及超限被拒绝。明文链接及二维码切后台重返后都隐藏。未采集真实相机画面。 |
| [x] | M07 | 通过订阅页导入两个同名回环地址。137,672 字节 YAML 另存本地后摘要和末尾标记一致，三份配置分别切换，冷启仍选中第二个远程来源。点眼睛后退到后台，重开操作页链接恢复遮蔽。1 分钟更新在熄屏期间实际请求，写入时间推进 60 秒，服务进程和测试 VPN 未变。关闭间隔后不再请求。见 m07-lock-due-1798620683、m07-remask、m07-select-local、m07-select-long、m07-restarted。 |

</details>

<details>
<summary>M11–M13 · 首页、偏好和节点（5 条）</summary>

| 状态 | 编号 | 本轮结果 |
| --- | --- | --- |
| [x] | M11 · 短时断开 | 小米 24129PN74C，仅接管 QA Alpha、Beta。12 秒回环会话新增下载 2,499 B、上传 489 B。旧包 `8d2ec768` 断开后未落盘，额外停本地内核才保存。修复包 `657de4e5` 重复同量回包，断开、磁盘和结束进程后的冷启动均为下载 185,049,253 B、上传 535,770 B。隔离库加载昨日账本，今日归零、昨日读数保留。Rust 覆盖闰日跨月和重复保存，未更改系统时间。 |
| [x] | M12 | Dev `9e7119dd`。从设置搜索“默认启动页”，取消后回到常规。改为订阅、英文、深色及 `#EC4899` 后结束 Dev 冷启，打开英文订阅页，回设置核对四项保持。恢复主题与语言跟随系统、品牌蓝和首页，再次冷启进入中文亮色首页。见 `m12-hit`、`m12-restart`、`m12-persist`、`m12-system`、`m12-default-cold`。 |
| 部分 | M13 | 1,200 个节点分成 4 × 200、2 × 199 和其他地区 2 个。首屏计数 48/1200，选日本为 48/200，再搜美国 QA-1200 为 0/0，清除后为 48/1200。当前选中节点保持，重启后保留单列。见 second/m13-country、m13-japan、m13-japan-negative、m13-all-again、m13-initial-final。 |
| [x] | M13 | 24129PN74C，Dev 04e12c1c。原分组和规则均引用 WebExit，替换前原版无法启用副本。新版选择 AppExit 后预览 1 个分组、2 条规则，两个包三路回包从 90/91/90 变为 90/90/90，撤销重启用恢复 90/91/90。三次通过 Android Binder 拒绝离页和重开后的过期确认，旧关闭不影响新编辑器。链 AppExit → WebExit 在首跳日志确认双跳，Alpha 与 Beta 分别为 91、90。存在指派时禁止删除，清除后删除并回到 90、90。见 second/m13-replace-preview、m13-changed-replies-fixed、m13-undo-replies-fixed、m13-stale-a 至 c、m13-hop-replies、m13-guard-hop、m13-chain-after。 |
| [x] | M12 旧版配色单测（取色器已移除） | `ThemeTest` 复现浅色下预设粉色 `#EC4899` 被压成 `#A7306B`。修复后，导航的当前图标保留色卡值，普通图标为浅色下 `#555555`、深色下 `#C4C4C4`。两种主题、8 个预设和 8 个边界色均通过。另在 JVM 按 RGB 每通道 16 档抽样，8,192 组图标、文字与底色对比通过。未验新版真机外观。 |

</details>

<details>
<summary>M14–M19 · 连接、日志、系统和后台（12 条）</summary>

| 状态 | 编号 | 本轮结果 |
| --- | --- | --- |
| [x] | M18 · QA 安装器 | 24129PN74C 上向 0.6.2 提供回环 0.6.3。加速下载显示 25.10 MB、进度和速率，取消停止传输，断流后按偏移 2,097,152 续传。路径别名导致旧校验误拒同签名包。修复后错误签名被拦截，同签名包两次打开小米安装器，取消后保留已校验文件，无第二次下载。版本码保持 8。错误摘要另验拒绝。已恢复临时安装来源权限。 |
| [x] | M17 · 两次重启 | 第一次系统明确拒绝 QA 自启动。启用提醒后从新增入口打开小米系统自启动管理，第二次重启并解锁后收到开机广播，产生编号 1002 的通知，未启动界面或 VPN。复核后已关闭 QA 自启动和开机提醒。 |
| [x] | M19 · 断流与手动恢复 | 留在后台后回收界面进程，Wi-Fi 切至无网再恢复，锁屏后唤醒。隧道 503、VPN 进程和一条通知未变，两个独立 QA 包回环应答保持 90 和 91。另一次移除最近任务后先验回包，再主动终止独立 VPN 进程，隧道 507 及通知消失，未自行接管。连按磁贴三次后新隧道 509，范围和回包一致。手机无蜂窝上行，未验证公网漫游。 |
| [x] | M14 · QA 连接管理 | 在前台使用真实内核建立 54 条受控长连接，代理筛出 54，直连为 0。两页 48+6 条无重无漏，四种指标各验正反排序，确认有非零速率。暂停期间新增一条，恢复后为 55。另一次走界面打开连接详情，逐项点按 8 个非空字段，剪贴板与内核值相同且带敏感标记，检查后清空测试内容。 |
| [x] | M15 · 文件导出 | 小米 24129PN74C，QA `8d2ec768`。系统另存取消后无文件，重选成功。回读应用 4 条、内核 7 条（含 DEBUG）、警告筛选 1 条、综合诊断 11 条。筛选结果与原警告相同，综合报告逐条等于两源合集，无测试 URL、地址、文件名或域名。 |
| 免测 | M19 · 长时间锁屏 | 10 分钟锁屏按本轮要求提前结束，未计作完整时长实测。短时熄屏及唤醒期间的双向回包记录保留。 |
| [x] | M17 · 磁贴拒绝与锁屏 | M261DB，独立 QA `ca5179c5`。磁贴触发后取消通知和 VPN 授权，首页回到未连接，系统无隧道和常驻通知。再点磁贴并允许 VPN 后建立隧道 237，仅两个测试包通过。锁屏点击断开时隧道保持，解锁后隧道与 VPN 服务同时消失。再次点击恢复连接。 |
| [x] | M19 · 跨网络 | M261DB，系统默认网络及 VPN 底层网络均从 Wi-Fi 239 切至蜂窝 103，再恢复到 Wi-Fi 240。三个阶段系统网络已验证，隧道 238 与两个测试 UID 范围不变。每次实际请求均收到 Alpha 90、Beta 91。回包来自可控回环，验证隧道与分流，没有测公网节点吞吐。 |
| [x] | M19 · 系统回收与重绑 | M261DB，QA `ca5179c5`。退回系统桌面，向 QA 界面进程发送内存回收通知，再由 ActivityManager 定向回收后台进程。VPN 进程 18255 和隧道 238 均保留，界面进程由 18197 退出后重建为 29103。回收前、回收后、重开后的 Alpha 和 Beta 回包保持 90 和 91。首页恢复为已连接，节点为 US。10 分钟锁屏和自然低内存回收按要求免测。 |
| [x] | M17 · 磁贴停用 | M261DB，取消后组件状态不变。确认后系统不再解析或绑定磁贴服务，VPN 进程、隧道与两个回包不变。再次添加能重新启用组件并弹出系统确认。此机系统快捷设置仍保留旧位置记录，应用只报告停用。 |
| [x] | M16 | 24129PN74C，逐条和批量保存策略，修复连续点域名漏检后在策略和 Fake-IP 例外处均拦截，恢复 19 个内置例外。加密、跟随、自定义切换后原自定义配置一致。MTU 1279 禁止保存，1380 与系统 TUN 一致，打开嗅探后核对有效配置、连接中锁定，两 QA 包解析与国内海外回包均通过。占用 19390 后实际监听 19391，点击出现已复制。打开系统 VPN、通知和电池优化入口并返回，全程未变更系统选项。隧道预览亮暗两套截图都测得 6 行、5 处分割线。记录 m16-new-mtu-system、m16-copy-fallback、m16-tunnel-line-light 和 m16-tunnel-line-dark。 |
| 部分 | M18、R03 | 24129PN74C 上隔离 QA 迁移包从版本码 7 原位升级到 8，UID 保持。两份合成订阅、节点选择、用量、智能分流、端口和更新偏好保留，回环请求经所选节点收到 91。模拟主仓库发布可检查到下一版，下载中途取消。安装器取消与重试见本表 M18，未覆盖正式应用。 |

</details>

<details>
<summary>R · 构建、升级与兼容性（2 条）</summary>

| 状态 | 编号 | 本轮结果 |
| --- | --- | --- |
| [x] | R02 | 本地 0.6.2 ARM64 候选，包名 `app.clashlite`、版本码 8、最低 API 26。回读 0.1.2 与 0.1.4 发布资产摘要，分别验证版本码 5 → 8、7 → 8，证书与 0.1.2 一致。v2、v3 签名校验通过，未跟踪私钥。数据迁移另验。 |
| [x] | R05 | 同一正式签名候选包 26,318,475 字节，满足 ≤ 30 MB。已核对 R8、资源压缩、单 ABI、两份基准配置、16 KiB 对齐、Geo 及 5 个运行库。详见[正式候选包](#062-正式候选包)。 |

</details>

<details>
<summary>V、Z 及其他场景（4 条）</summary>

| 状态 | 编号 | 本轮结果 |
| --- | --- | --- |
| [x] | 订阅抽屉 | 从订阅操作进入四个表单，实测取消与确认的可点击区域均为 240 × 144 像素。取消回到操作列表且点选行位置不变。滚动正文不关闭抽屉，下拉顶部把手可关闭。编辑表单两栏复核通过。另用独立合成表单检验 320 dp 宽、1.42 倍字号、英文深色下的选择器和按钮。见 `cs35-positions`、`cs35-main-bounds`、`cs35-filter-bounds`、`cs35-scroll-back`、`cs35-downclose`、`form35-en-scroll`。 |
| [x] | 首页地球 | 未连接、无出口查询时，间隔约 2.5 秒同位置截图，球面区域有 59,133 个像素颜色通道变化超过 18，下方对照区域没有变化。查询、定位和暂停另有时钟单测。见 `globe-dev-a`、`globe-dev-b`。 |
| [x] | 应用分流选项 | 24129PN74C 的“系统应用”未选中为白底深字，选中为浅蓝底蓝字。在应用行打开节点列表，首次出现在下方，软键盘弹起后移到上方，滚动保留搜索框。搜索 QA-1200 并保存，Alpha 和 Beta 的三条回包分别为 91、90。见 second/m01-select-off、m01-select-on、m01-scroll-first、m01-lookup-ime、m01-lookup-end、m01-last-replies。 |
| [x] | 节点单行 | Dev 02699c1e 覆盖安装后保留 QA-1200。长短名字在应用行文字均高 59 px，点击区均高 156 px，下拉项文字均高 78 px。节点页单列、双列各比较 QA-0003 与 QA-0004，文字均高 62 px。长名省略，完整值仍可搜索和指派。见 second/m01-line-final、m01-final-bounds、m01-menu-row-compare、m13-single-final、m13-double-final、m13-filter-final。 |

</details>

### 验证样本与环境

历次构建和离线回归按模块收录。只构建、未安装的包不计入真机验收。

<details>
<summary>M01–M04 · 应用分流、网络和出口（26 条）</summary>

| 状态 | 复核点 | 离线实测 | 本地记录 |
| --- | --- | --- | --- |
| [x] | M01 · 原订阅规则 | 桌面规则 6 项、Android 接口 34 项、JVM 56 项通过。检索 1,200 条长规则，过期编辑和有歧义的应用不可保存 | `m01-shared-rules1.log`、`m01-policies1.log`、`dev9.log` |
| [x] | M04 · 站点和带宽 | 桌面探测 6 项，FFI 46 项，JVM 63 项。JDK 回环覆盖 HTTP 直连、代理、长度、超时、取消。本机 Concord 仅通过两个合成出口传输，核对到达顺序、跳过非目标和启动前取消。没有测公网速度或媒体播放 | `m04-desktop1.log`、`m04-jdk1.log`、`m04-ffi1.log`、`m04-live-1.log`、`dev13.log` |
| [x] | M03 · 联网和存储 | 对实际编译的 Java 桥执行回环直连、代理、重定向、响应头、429、20 MiB ±1 字节、停顿和持续慢速总超时。暂存读取失败、文件名及 32 MiB ±1 字节另测。主机 JDK 使用带方法体的 API 36.1 桩，仅触发网络和文件代码 | `m03-http3.log`。API 36 桩无方法体，早期启动失败不计为业务失败或通过 |
| [x] | M03 · Geo 维护 | 共享逻辑 8 项，锁定的主机 Concord 实际安装成对数据、拒绝损坏 MMDB、篡改回退 1 项。FFI 50 项，含忙碌、重置确认、过期版本、保留另一来源及不回传地址。Dev15 的 72 项 JVM 通过，含图片与说明冲突处理 | `m03-geo2.log`、`m03-live1.log`、`m03-ffi1.log`、`dev15.log` |
| 待真机 | M03、M18 · 手机执行 | 在隔离的受控服务器上验证成对更新、重载与失败后的旧规则。升级候选需核实正式身份、证书、确认界面、授权拒绝重试及旧数据保留 | 未改正式安装，未触发发布工作流 |
| [x] | M01、M02 · 应用名单 | 复现已损坏的 VPN 文件会返回全部应用，修复后 13 项通过，仅首次不存在可回到默认。最长 255 字节 × 1,024 个包名分 22 页往返，缺页、乱序、重复、过期和中断拒绝。FFI 58 项、ARM64 Dev18 和 JVM 79 项，含 768 组接管决策比对、仅剩已卸载应用、自身和 Builder 错误 | `m02-scope-{red,green,ffi}.log`、`dev18*.log`，此处的排除验证不触及系统 VPN |
| [x] | M04、Z05i · 缓存与明文 | Dev 7571dc90，104 项 JVM，Lint 0 错误 | 原先旧令牌能展开过期地址。修复后 Rust 8 项通过。受控查询函数在途、成功和失败冷却各 10 次重入均不重发。仅手动刷新与重试另发请求。JVM 2 项验证立即遮蔽与迟到回复。未使用生产 IP 接口，尚未在 Android Keystore 上复核。 |
| [x] | M03、M16 · 直连解析策略 | 锁定 Concord、临时 DNS 和 HTTP 服务 | 旧逻辑查 DNS 成功，实际直连报 502 且独立解析器未收到该请求。修复后 HTTP 200，NXDOMAIN 不到达目标。双跳 TCP 和 UDP、自定义 DNS、缓存及端口回退共 4 项通过。见 `cross-network-green.log` |
| [x] | M03、M07、M13、M16 · 交叉复测 | 共享 Rust 服务与锁定 Concord | 首轮 15/17。Windows 接收套接字继承非阻塞与直连 DNS 忽略策略修复后 17/17。含 64 MiB 上下各 1 字节、空内容、超时和恢复。5,000 节点、20 次选择，Rust 反馈 P95 为 15.601 ms，未测手机帧率。见 `cross-suite-a2.log` |
| [x] | M03–M19 · 本机复核入口 | `scripts/android_recheck.py`，Windows x64 与锁定 Concord | 9 组共 48 项按名称逐个验证通过。两节点组下载曾 14 轮失败 4 轮，测试服务读完整个请求头后 24 轮全过。增加切换订阅的旧确认测试后更正回环路径。见 `suite-mobile3.log`、`bw35-{probe,drain}-repeat.log`。未包含系统级操作与真实运营商链路。 |
| [x] | M04、M19 · 桌面首页样本 | 无窗口共享会话、更新弹窗、实时速率 | 模拟遗留的显示请求后复现首页没有速率，按窗口处理顺序消费后连续 3 次通过。全仓 `gate-16.log` 通过，含桌面 231 项和 Android 脚本 37 项。 |
| [x] | M03–M19 · M16 后复跑 | Windows x64，`suite-mobile5.log`、`gate-20.log` | 13 组共 52 项通过。包括 Windows 规则集请求、升级迁移、运行中换解析器、配置检查、失败回滚、扩展与节点编辑。仓库门禁通过，含 515 项共享库、231 项桌面和 88 项 Android 入口测试。协议矩阵另计，见[逐项清单](#订阅与协议回归) |
| [x] | M01、M14 · 规则未读完 | `m14-flow8.log`、`m14-empty-red.log`、`m14-empty-green.log`、`m14-flow9.log` | 先复现删除后预览丢失及空规则首读不通知，再核对从连接页冷读、有效空列表、同一快照不重复唤醒、重排、删除及回退原规则。确认只重读查询 |
| [x] | M01、M10、M13、M14 · 出口矩阵 | Windows x64，`m14-flow9.log` 至 `m14-flow12.log`，Dev 126d16f4 | [25 条实收连接](#分流与连接矩阵)连续 4 轮通过。两次双跳逐一校验 A 到 B 的目的地址与双向字节。ARM64 Dev 编译、127 项 JVM 通过，Lint 0 错误、19 条警告。实际 VPN 与手机对话框单列 |
| [x] | M01–M19 · 分流调整后复跑 | Windows x64，`suite-mobile6.log`、`gate-21.log` | 14 组共 53 项通过，含分流矩阵、编辑、启动恢复、升级迁移和后台刷新。仓库门禁通过，含共享库 518 项、桌面 231 项、Android 接口 90 项。手机和系统相关步骤单列 |
| [x] | M04、M13 · 测速与取消 | `m13-probes-red3.log` 至 `m13-probes-red5.log`、`m13-probes-green3.log` | 先复现测速结果覆盖新选择、超时仍显示为未测、重复点击被受理。修复后用 3 个回环测速端及独立健康检查复核自动组、筛选、重复请求、取消、切换及超时通知。单项失败日志有状态码，界面只显示摘要 |
| [x] | M04、M07、M13 · 节点回归 | Windows x64，`suite-mobile7.log`、`suite-mobile7q.log`、`gate-22.log`、`dev52.log` | 16 组 55 项本机测试通过，加入队列订阅检查后再跑 11 组移动服务均通过。共享库 521、桌面 231、移动接口 90、JVM 129 通过。ARM64 Dev `0e56e521`，Lint 0 错误、19 警告。未装机 |
| [x] | M01、M02 · 目录与过期保护 | `m01-guard-red2.log`、`m01-catalog-red.log`、`m01-catalog2.log`、`m01-guard4.log`、`dev55.log` | 旧规则请求重放和保存包名遮挡重装结果先失败。修复后 17 项 Android 平台宿主测试通过，移动规则与回包矩阵通过。1,200 项目录按 48 项一页只取 25 次。ARM64 Dev `b03dd632` 安装后核对摘要，JVM 136 项通过，Lint 0 错误。系统包名归属另验 |
| [x] | M01、M02 · 双包改写 | 24129PN74C，网络 484，`395-base`、`399-double`、`403-route-app`、`407-site-flow`、`409-verify`、`410-convert-flow`、`411-only` | 两个同名 QA 包原为 91、91、92。单设 Alpha 后为 90、90、90。将 Beta 的包名作为网站保存，Beta 不变。二次确认转换后网站项消失，Beta 变为 91、91、91。Alpha 保持不变。最后读取“已设置”确认两行，设备拔线后未确认该 VPN 停止 |
| [x] | M04、M13 · 延迟回读 | 同一 120 节点样本，旧版完成后缓存仍有 112 个超时。新版核对 59 个快速、60 个慢速、1 个拒绝。双列按延迟排序并隐藏超时，加载 48 → 96 → 119，切换为单列，收藏过滤显示 1/1。两进程退出后冷启动，120 条延迟逐项一致，收藏仍在 | 图 m39–m70，网络 199。对比 m48-pre、m66-compared、m67-reload。主机单节点回读先失败再通过，见 m13-cache-red1、green1 |
| [x] | M04、M13 · 单测与地区切换 | M261DB，Dev e50101cb。断开时阻止选择，连上后单测被拒绝的节点显示具体失败提示，成功项为 329 ms，两个 QA 包各收到 90、91、92。历史卡片的 0 ms 仍合并不可用与超时。深色英文点击地区筛选显示 48/200，隐藏失败后 48/199，折叠再展开后数量保持 | 图 m85、m88、m92–m106，m93-routes，主机 m13-refused-red1、green1 |
| [x] | M01、M13 · 当前与非当前订阅 | M261DB。原版在编辑网站规则时，另一订阅刷新导致保存禁用。修复后回环请求计数 34 → 35，保留输入的 idle.test 与 Auto，成功保存。改为定时更新当前订阅后，计数 36 → 37，过期编辑器关闭，红色顶部胶囊自行消失。列表没有写入 stale.test | 图 m130、m137–m145，Dev 0f9d3574。Rust 覆盖刷新目标、切订阅、当前内容变化和未知来源。见 m13-edit-green、m13-edit-session、m13-edit-routes。其他编辑器按各自入口验收 |
| [x] | M04 · 两个出口与失效确认 | 先复现同名订阅误接收旧请求、Geo 目录分离导致启动失败、锚点继承只测 1/2。修复后锁定版 Concord 依次收到 1 和 2，排除继承了链式设置的成员及组外节点。真实服务队列拒绝过期请求，回环探测仍可重试。主内核和测速进程的 Android 后端分配只通过本地测试 | `m04-same-label-{red,green}`、`m04-splitgeo-{red1,green}`、`m04-merge-{red,green}`、`m04-queue1`、`m04-ownership1` |
| [x] | M04 · 手机下载成功 | M261DB 本机 HTTPS 样本。每个节点各下载 4,194,304 字节，按实测速率排序。只测速时仍选 AppExit。分别发送 4,194,303 和 4,194,305 字节、错误类型，两节点均不计成功。明确勾选后切到更快的 WebExit。测试前后系统隧道 217 未换，两个 QA 应用中跟随代理组的回包由 90 变 91，另两项仍为 91、92 | `m417-normal`、`m418-split`、`m419-wrong`、`m420-home`、`m422-before`、`m422-auto-verify`、`m422-off`。应用的延迟和带宽反映合成响应，不能用于评估公网速度 |
| [x] | M04 · 手机站点测试 | 断开时自动走本地直连入口，改为代理后八个请求全部走回环节点。两项返回 503，仅重试这两项，六项成功记录不变。取消时四个在途请求未回填，后四个未发出。手动直连时流媒体仍走代理。连接中同一站点先走 AppExit，改直连后到达直连入口，恢复跟随后自动选优切到 WebExit | `m407`–`m416`、`m422-follow`、`m422-direct`、`m422-switched`。临时 Dev b9382fdd 只在桥接入口替换目标地址，配置应用内本地 HTTPS 证书。对照普通 Dev，七个原生库逐字节相同，复用原 NetworkProbe 和控制页面。未访问公网或改动系统信任设置 |
| [x] | M04 · 手机受控失败与重试 | M261DB，Dev e7974692。按界面切换到两个节点，VPN 仅接管两个 QA 包。测速进程与主服务并存，取消及再次运行后均退出。回环代理拒绝下载，界面显示未切换。三轮共 18 次回包均符合预期，隧道与通知未替换。最终已断开 | `m345-2nodes`、`m347-tiny`、`m351-pre`、`m354-run`、`m355-retry`、`m357-off`。未用公网带宽，成功速率不在本轮结论内 |

</details>

<details>
<summary>M05–M10 · 订阅、协议、备份与恢复（28 条）</summary>

| 状态 | 复核点 | 离线实测 | 本地记录 |
| --- | --- | --- | --- |
| [x] | M10 · 本地归档 | 备份 8 项、Android 接口 37 项、JVM 58 项通过。另以锁定的 Windows Concord 加载旧版 0.4.1 归档。检查空包、超限、重复链接、预检后切换文件与重复确认 | `m10-archive1.log`、`m10-live-mobile-import.log`、`m10-archive-ffi1.log`、`dev10.log` |
| [x] | M10 · WebDAV | 合成账号与回环服务。归档和 WebDAV 13 项、FFI 40 项、JVM 60 项通过。含上传、重命名、读取、限长、重定向、摘要错误、旧版本选择、取消后迟到和密码复用 | `m10-dav1.log`、`m10-cloud-ffi1.log`、`dev11.log` |
| [x] | M10 · 扩展 | 引擎 21 项通过，1 个子进程入口按原测试约定跳过。全局先于单订阅、双订阅隔离、5,000 节点连续预览、脚本超时和取消、旧预览误确认、禁用恢复。FFI 43 项、JVM 62 项通过，ARM64 编译和 Lint 通过，28 条警告 | `m10-enhance1.log`、`m10-enhance-ffi1.log`、`dev12.log` |
| [x] | M09 · 图片和帧 | 旋转和错误尺寸亮度帧、透明 PNG、JPEG、BMP、ICO、空值、坏图、非订阅文本和源文件保护共 6 项。另以锁定的本地内核真实导入并重载 1 项 | `m09-qr1.log`、`m09-live1.log` |
| [x] | M07 · 刷新和历史 | 真实主机内核与回环服务 6 项逐个通过。计划任务、断网后保留用量并冷却重试、重定向后解析用量和过期时间、HTML 拒绝、失效目标复原、取消与重试、合并和历史回退、另存副本。未测手机锁屏 | `m07-{scheduled,outage,headers,missing,batch,history}.log` |
| [x] | M07、M09 · 订阅编辑 | Rust 接口 54 项、QR 6 项、ARM64 Dev16 和 JVM 74 项。编辑变换后卡片 2 个节点，覆写后应为 1，修复前仍为 2。修复后用 Windows Concord 复测过滤、覆写、损坏拒绝、清除、复制、置顶和源文件一致性通过 | `m07-options1.log`、`m07-live-editor-{red,green}.log`、`m09-qr2.log`、`dev16.log` |
| [x] | M10 · 客户端迁移 | 迁移模块 19 项，含 Verge、Rev、FlClash、SQLite、ZIP、旧恢复记录、错误格式和过期选择。回环 Concord 复核已有订阅保留、重启和撤销。接口 56 项，ARM64 Dev17、JVM 76 项通过，Lint 0 错误 29 警告。仅在内核空闲时可迁移，导入前核对摘要和冲突 | `m10-native3.log`、`m10-live-native3.log`、`m10-transfer2.log`、`dev17*.log` |
| [x] | M10、M13 · 规则测试器 | 批量导出回读、叠加原规则、本地规则集下载和真实 SOCKS 回包。初测 15 例发现 4 处偏差，增加 `+.` 后 18 例有 7 处，修复后同组通过。`RULE-SET` 仅提示动态，用回包确认实际命中。GitHub 同名覆盖在生成配置和预览间离线比对。进程优先级另做 2×2 和三种本地配置 | `m13-matcher-{red2,red3,green}.log`、`m13-preset-red.log`、`m13-route3.log`、`m13-live-app2.log`、`m13-live_process_routing.log` |
| [x] | M07、M11、M13、M15 · 跨模块 | [mobile_session](../crates/clashlite-android-ffi/tests/mobile_session.rs)，Windows Concord | 全流程连续 3 轮，每轮独立空库、真实 HTTP 源、2 个合成节点、9 次回包。预期 A、B、直连、B、A、B、A、B、B，合计 27/27。订阅头 80 → 无效更新保留 80 → 重试 120，保留 120 分钟间隔。运行中改端口被拒，停机解锁。两类日志可取单行，筛选报告与诊断未检出 5 个合成标记。此项不经过 Android Binder 或手机网络。 |
| [x] | M07 · 订阅用量与到期 | `quota_view`、`remaining_ratio`、`ProfileQuotaTest`、`mobile_session` | 桌面 4 例、ARM64 Dev `4b8edf05` 的 108 项 JVM 测试通过。流量按剩余占比显示，未知总量仍显示用量。实际回环先查到已用 90 B、剩余 934 B，错误更新后数据不变，重试变为已用 130 B、剩余 894 B。未验证手机锁屏定时刷新 |
| [x] | M07 · 本地编辑 | 本地 YAML、JSON、中文与表情、CRLF、长规则列表 | `mobile_document` 和 `live_android_import_survives_picked_cache_removal` 通过。回环标记 61、62、63 对应原配置、错误后原出口、正确后新出口。808,930 字节单行 JSON 含 20,001 条规则，编辑 132 页，历史预览 133 页，均可定位末尾。末页错误不落盘，修正后逐字节核对。另测源冲突、另存、并发修改、撤页失效、文件选择器缓存被删除。手机操作另验 |
| [x] | M07 · 批量操作与后台服务 | `mobile_library`、Windows Concord、两个回环 HTTP 源 | 两份订阅使用相同节点名。第一个请求在途取消，得到一项更新、一项取消。再测无变化与失败，只重试失败源。合并为 4 个节点、两份原始各 2 个，删除并撤销恢复顺序。回退前后出口回包 71、72。停止内核并关闭界面轮询，1 分钟间隔在约 59 秒后由 2 节点更新到 3 个。关闭后 65 秒未收到请求。见 `m07-live-batch1.log`，不证明 Android 锁屏调度。 |
| [x] | M07、M10 · 历史与生效配置 | 两个独立版本，敏感样本和长规则文件 | `mobile_document` 在停止内核后分别搜索到旧、新出口端口。无效版本、跨订阅、编辑、保存和比较被拒绝。共享查询 4 项通过，脱敏覆盖凭据、控制器、请求头、代理地址、路径、标签及 URL。预览不进入常驻快照 |
| [x] | M07、M10、M13、M16 · 扩展编辑器 | [对照表](#桌面功能对照)，隔离数据目录与锁定内核 | 通过 `mobile_check`、`mobile_enhance`、`mobile_nodes` 和 `mobile_dns` 验证预检、副本、扩展及 DNS 准备与切换。设备编辑、授权和实际隧道另记。 |
| [x] | M07、M10 · 编译 | Dev e4ec54a0，ARM64、最低 API 29 | JVM 114 项，无失败和跳过，Lint 0 错误、19 条警告。仅 Dev 身份，无正式更新安装权限。见 `dev33.log` |
| [x] | M07、M10 · 只读配置检查 | `mobile_check`、`ConfigReviewTest`、锁定版本的 Windows Concord | 本地和 HTTP 合成订阅经 Android 接口校验。错误语法不调用内核，无效策略由内核拒绝。核对逐项确认、过期、跨订阅拒绝、离开清理和报告隐私。检查未保存草稿前后回包 83、84，旧连接仍可用。`m07-check-live2.log`、`m07-check-libs2.log`、`dev37.log`，共享库 511、接口 82、JVM 116 项。未计真机 |
| [x] | M10 · 扩展与刷新 | `mobile_enhance`、Windows Concord、本地文档和回环 HTTP 源 | 旧实现在只确认一份时把两份原订阅都生成副本，并切换到最后一份。`m10-enhance-live4.log` 复现，`m10-enhance-live7.log` 核对回包 85–94。两份原订阅只新增一份副本，刷新不改选择，执行失败保留旧副本。另验损坏备份、示例脚本子进程、拒绝未授权、版本恢复后取消信任、撤销、过期和跨订阅请求。`m10-cold-red.log` 复现冷启乱序丢确认，修正后扩展库 22 项通过。 |
| [x] | M10 · 脚本入口与构建 | `compose_launcher`、`check_worker_pair`、ARM64 Dev `058c3a11` | 原包包含 Compose 库但脚本入口寻找旧库。`m10-launcher-red.log` 失败、`m10-launcher-green.log` 通过。打包检查拒绝 `377dae2f`，新包 5 个原生库核对通过，脚本双端均指向 Compose。构建脚本 38 项，JVM 118 项，Lint 0 错误、19 条警告。Android 子进程执行、触摸与后台取消待真机复测。 |
| [x] | M07、M13 · 更新结果 | `m07-providers-red3.log`、`m07-providers-invalid2.log`、`m07-providers-retry2.log` | 先复现刷新分组清掉下载错误，以及页面报 1 条但内核已改走备用出口。修复后确认同名来源按类型和请求编号结算。错误与更新后的实际条数同时返回，切换订阅清除旧结果。详见[请求及回包](#来源更新与节点测速) |
| 待真机 | M07、M13 · 真机同名来源 | 两个同名来源分别挂在节点和规则入口，使用合成代理和可切换的本地 HTTP 响应 | 操作中只允许对应一行显示加载。503 后分组刷新不报成功，清空规则集应展示 0 和分流风险，恢复有效内容后核对两路真实回包。切订阅后旧结果不能弹出 |
| [x] | M07、M09 · 编辑与同名撤销 | `m07-options-red1.log`、`m07-options-red2.log`、`m07-options-rev-red1.log`、`m07-options-reopen1.log` | 复现同名误撤销、旧按钮关闭新撤销和改名后仍能旧确认删除。修复后按编号与列表版本拒绝，核对 11 种旧操作，回包 155–163 及全新服务进程 |
| [x] | M07 · 撤销存储 | `m07-removal-store1.log`、`m07-desktop-catalog2.log` | 20 项共享服务、存储和回执测试通过，临时目录模拟提交失败，修复后重试通过。桌面真实内核订阅库另测 1 项，含最后一份订阅删除后的停机 |
| 待真机 | M07、M09 · 真机复测 | 两个同名合成订阅、一个本地副本 | 前后台遮蔽、相机和相册、编辑与排序、不同批次取消、锁屏更新和重开。用两个 QA 应用验证选择和回包 |
| [x] | M07、M09 · 订阅回归 | Windows x64，`suite-mobile8.log`、`suite-mobile8p.log`、`gate-23.log`、`dev54.log` | 17 组 56 项通过，补一项桌面订阅库用例后，订阅组 15 项通过，共 57 项去重用例。库 521、桌面 231、FFI 90、JVM 131 项通过。ARM64 Dev `4d756e66` 编译及协议检查通过，未在手机上验收 |
| [x] | M07、M11 · 非当前订阅刷新 | M261DB，两个 QA 包。未修复时首页从 WebExit 退回“选择代理出口”。修复后选香港，另一订阅定时请求累计从 16 到 18，首页两处地区与节点名不变。前后两次各 6 条回包均为 90、91、92。搜索日本并切换后回包为 91、91、92 | 图 m12–m14、m30a–m37，网络 198。主机改名先失败再通过，见 m19-home-red1、green1 |
| 待真机 | M09 · 手机执行 | 手机单节点测试已在 m85–m106 核对。图片选择器和系统剪贴板须走人工触发入口。相机权限和镜头由机主在场时另验 | 不访问用户剪贴板或相册，不在无人时开启相机 |
| 待真机 | M10 · 手机执行 | 从订阅标题及订阅菜单打开两个作用域，用合成配置在 Android 子进程预览并生成副本。检查真实文档选择器与回环 WebDAV 恢复 | 不使用个人凭据，不接入生产服务器 |
| 待真机 | M10、M15 · 真机 | 网站改回应用已在 24129PN74C 核对。分别用系统选择器导出诊断和 JSON，取消后重新选择、恢复及重开核对 | 需使用合成订阅，不能仅以构建或 JVM 单测代替 |

</details>

<details>
<summary>M11–M13 · 首页、偏好和节点（14 条）</summary>

| 状态 | 复核点 | 离线实测 | 本地记录 |
| --- | --- | --- | --- |
| [x] | M13 · 长列表与分组 | Dev f9fe0539，JVM 89 项通过 | 长中文名称样本原响应 172452 字节，超过 65536。Rust 缩减分组元数据并按字节分页，120 个不同目标和 1 个重复名称不再产生重复卡片。JVM 拼接 220 个分组、1200 个目标，验证追加失败、换组、延迟重排、首末页和长标题边界。见 m13-red-size、m13-page-green、dev21b。 |
| [x] | M13 · 固定和回退 | Windows 主机，锁定版本 Concord，两个本地 SOCKS 出口 | `live_automatic_groups_pin_restore_release` 连续 3 次，每次 9 条回包。两种自动组均验证固定、重开、恢复、再开和收藏，故障样本保留固定 B、实际 A。故障前两出口健康检查均返回 204，故障时只中断 B 的检查。见 m13-live-pin4–6、m13-fixed-pre。 |
| [x] | M11 · 流量详情 | Dev 46a7f08f，102 项 JVM，Lint 0 错误、19 警告 | Rust 3 项、JVM 3 项定向回归。平时状态不携带日期序列，打开时读取当天与前 29 天，同日续取复用历史，闰日到 3 月 1 日自然月归零，滚动区间保留 2 月数据。未在设备上换日期或修改系统时间。 |
| [x] | M13 · 编辑副本 | `mobile_nodes` 使用 Windows 锁定 Concord 和两份合成源。七次双向 512 字节回包依次为 A、A、B、B、C、B、A。15 种协议、4 种分组、12 种规则仅验编辑合成。1,200 节点 60 页无重复，过期预览、空批量、无效引用和旧窗口均被拒绝 | `m13-nodes-live4.log`、`m13-node-libs1.log`、`m13-clippy2.log`、`dev42.log`。单独 5 项表单测试通过 |
| 待真机 | M13 · 副本真机 | 独立 Dev 从空白副本及订阅菜单进入，检查键盘、后台清除、翻页、区域筛选、分组成员、批量修改、预览取消、替代撤销及启用 | 仅对 QA 包验证实际出口，结束后断开 |
| [x] | M13 · 分组和链路删除 | `m13-delete-red1.log`、`m13-delete-green4.log`、`m13-delete-ui2.log` | 旧实现遗留间接引用，且未识别网站引用了将被删除的链。修复后 2 项依赖图、6 项移动接口、9 项桌面编辑器通过。含 4,097 层、循环、共享子组、部分成员及外部引用阻断 |
| 待真机 | M13 · 删除与匹配真机 | Dev，合成分组与引用 | 先查看影响数量再取消，网站引用时不可删除。解除后删除入口分组，立即预览匹配，核对剩余规则的真实出口 |
| [x] | M13 · 重名订阅切换 | `m13-same-red.log`、`m13-probes-green4.log` 至 `green6`、`m13-same-queue1.log` | 先复现旧页面的选择直接改变新订阅的同名节点和回包。修复后命令入口和后台队列均核对订阅。三次复测和单独的过期队列验证通过 |
| [x] | M13 · 离线旗帜 | 独立 Dev b3914f21，M261DB。256 个代码对应 240 张 PNG，合计 370,602 字节，包内含 MIT 声明。明亮主题核对当前节点、列表和地区菜单。1,200 个节点中带前缀旗帜的日本节点只画一次，选中前后两个包的首域名由 90 切到 91 | 图 m48、m50、m53–m55、m63、m75、m79。ARM64 运行依赖无 resvg、usvg、NSH。JVM 138 项，Lint 0 错误、19 警告 |
| [x] | M11、M13 · 双语窄屏 | M261DB，1120×2436。深色英文原先只见 No…，改后完整显示 Nodes 和五个操作按钮。切回跟随系统后，在浅色中文核对相同 6 个地区、未识别时的地球图标及当前节点。日本节点自带前缀未重复显示 | 图 m103、m107–m117，Dev ec091080。JVM 139 项通过，Lint 0 错误、19 条警告 |
| [x] | M13 · 固定与恢复自动 | M261DB。one.test 指向 Auto，two.test 指向 Fallback，两组均固定 WebExit。换订阅、覆盖 Dev 后重连，两测试包各得到 91、91、92。只恢复 Auto 后均得 90、91、92。第一次点 Fallback 恢复时界面操作失败，标记仍为 91。确认仍固定后按文字重试成功。重连仍为 90、90、92 | m118–m122、m131、m146–m159。网络 202–204。每轮检查两个包各 3 条连接 |
| [x] | M13 · 双跳与外部引用 | 手机自建 QA-hop，上下移后保存 AppExit → WebExit。one.test 从单跳改走链，两个 QA 包均回 91、90、92，主机双跳计数 1 → 3。网站引用下删除禁用，取消后双跳计数 3 → 5。只允许第二跳连接固定回环端口，且只响应目标测试域名 | m160–m178。对照 m159-recheck，核对 m174-dual 与 m178-protected 的回包和两端计数。自建分组的关联删除与无效回退另验 |
| [x] | M13 · 编辑和保存 | M261DB，常规 Dev，两个合成包。内核占位策略、已选成员和后续跳的分组不出现在候选中。名称重复不能保存，添加嵌套组与链后预览涉及 0 条规则、1 个分组、1 条链。重开双跳后，两个包均回 91、90、92，双跳计数 7 → 9。分组上下移、搜索新成员、保存后重开、移除并再次保存，成员数 2 → 3 → 2，停止后服务和通知归零 | m238–m263、m267–m293。仅测试包使用隧道，真实编辑页以控件、保存内容与回包复核。操作结果按保存内容和实际回包核实 |
| [x] | M13 · 重开节点副本 | `suite-mobile10.log` 中 16 组通过，节点副本重开一次未取到 profile。回归端原先把“稍后重读”当成空结果。与 Compose 一样，只在读取面板明确要求重试时最多请求 20 次，每次间隔 100 毫秒。写入、取消、过期命令不重放 | `m13-reopen1` 至 `m13-reopen4` 连续 4 轮通过。逐项核对旧页面确认失效、迟到的关闭不影响新页面、7 次回包、15 种协议草稿、4 种分组、12 种规则及 1,200 个节点的 60 页。菜单修改后 JVM 149 项通过，Lint 0 错误和 19 警告 |

</details>

<details>
<summary>M14–M19 · 连接、日志、系统和后台（19 条）</summary>

| 状态 | 复核点 | 离线实测 | 本地记录 |
| --- | --- | --- | --- |
| [x] | M15 · 日志 | 桌面日志 5 项、Android 接口 32 项、JVM 55 项通过。两种来源、冻结帧、一千条长日志分页、筛选和单条复制分开检查，报告不含原文 | `m15-desktop.log`、`m15-ffi.log`、`dev8.log` |
| [x] | M18 · 检查更新 | 共享更新器 30 项通过。回环 6 次请求对应两通道启动、自动及手动。5 MiB 合成包在 64 KiB 后中断，续传偏移和最终摘要通过。FFI 48 项、JVM 69 项、打包脚本 17 项通过。Debug Lint 零错误、28 条警告 | `m18-updater2.log`、`m18-resume1.log`、`m18-ffi1.log`、`m18-scripts1.log`、`dev14.log` |
| [x] | M18 · 安装前检查 | JDK 读取真实 Dev13 APK，五库 ARM64 校验通过，故意选错架构或版本拒绝。仅列出升级构建任务，未生成升级包。普通 Dev 无正式更新入口、安装权限和更新文件提供器 | `m18-archive.log`、`m18-variant-dry.log`。升级构建与系统安装分开验收 |
| [x] | M18 · 旧版发现更新 | 旧仓库 v0.1.1 至 v0.1.4 的 `Release.kt`、`ApkDownload.kt` 对应文件完全相同。在 JVM 用模拟 HTTPS 响应验证两个通道。GitHub 正常时以旧仓库为准，仅改官网无效。官网回退能读取迁移版及下一版清单，均选旧地址的 0.6.2。错误仓库、摘要和长度被拒绝 | `update-integration.log`。合成字节，无安装、无用户数据 |
| [x] | M18 · 主仓库更新 | Rust 更新器常规测试 34 项通过。另跑慢速回环续传通过，未跑外部代理下载。三种 ABI、稳定和预览通道、桌面包占满第一页、当前版本、旧地址和指定标签的摘要均复核。Android ARM64 正式身份分支通过 `cargo check`，未签名打包 | `final-updater.log`、`slow-transfer.log`、`ffi-arm64-check.log` |
| [x] | M18 · 清单兼容 | 清单与打包脚本 50 项通过。官网副本保留 28 条桌面记录，加入两个 0.6.2 地址，再以模拟 0.6.3 更新主地址。旧地址仍有效，旧包内容改变时中止写入。桌面与 Android 同版本及 `-fix` 通道验证通过 | `manifest-green.log`、`manifest-website.log`。未更改线上清单 |
| [x] | M18 · 公开数据复核 | 官网的 0.1.4 下载地址、大小和 SHA-256 均与旧仓库发布资产一致。主仓库当时 23 个公开发布，按每页 8 个读取共 3 页，最大一页 406,337 字节，低于单次 1 MiB 上限。回退查询最多 4 页 | `public-readonly.log`。当时主仓库尚无 Android APK |
| [x] | M17、M19 · 控制与资源回收 | Dev 6900b9fb | JVM 84 项全过，含磁贴状态过期、冷启请求去重、语言和提醒条件、连续 12 轮前后台与释放。24 个共享 Java 文件用 API 35、Java 11 严格编译通过。仅系统磁贴受绑定权限保护，私有入口无外部动作。见 dev19b、m17-javac、m17-http 和 scripts/test_android.py。 |
| 待真机 | M17、M19 · 系统行为 | 需要授权测试设备 | 磁贴和通知控制、撤销授权、相机与锁屏、服务重建和系统网络回调分开复核。无真机证据不记通过。 |
| [x] | M19 · 隧道回收 | Dev 0e888fb9，25 份共享 Java 严格编译 | 原逻辑 7 项中有 4 项失败，修改后 7 项通过。覆盖停止、重启、替换失败、重复或延迟的停止和会话关闭。JVM 注入故障，不代表平台权限回调已复测。 |
| [x] | M16 · 端口与网络 | Dev 629a9f07，99 项 JVM，Lint 0 错误 | 原先内核停止但 TUN 尚在时放开端口，修复后 128 组状态通过。DNS 编辑 4 项 IPC、6 项共享测试通过。Windows Concord 两种模式下分别用 2 个本机解析器查询 3 轮，12 次应答均匹配。每个解析器只收到 2 次 A 查询，清除前命中缓存，清除后回源。占用端口时禁用回退拒绝启动，开启回退换端口。 |
| [x] | M16、M19 · 配置边界 | 共享设置、查询和 Android 网络层 | `mobile_network` 验证 DNS 优先级、旧确认拒绝、启动与重启的实际回包 81 和 82、运行时禁止重置及停机后保存。`m19-restart1.log` 覆盖关闭重试、异常重启、三次上限后手动启动。`m16-service-a3.log` 共享库 509 项与 FFI 78 项通过。独立 Dev fa021b4e 编译，JVM 114 项通过，Lint 0 错误、19 条警告。真机系统重建和撤权验证单列。 |
| [x] | M14 · 规则集测试源 | `live_batch_preview_and_merged_targets` + 分片请求回归 | `suite-mobile4.log` 首次网络组 11/12。Windows 接收端继承非阻塞模式，首批字节未到即报 `WouldBlock`。改为有界读取完整请求头后，延迟分片用例和 20 轮各 18 个域名均通过，含动态规则集和两个回环出口。`m04-route-fixed1.log`、`m04-route-net2.log` 复跑网络组 12/12，未改生产规则语义。 |
| [x] | M16 · 高级 DNS | Dev 1b0493e4，125 项 JVM 测试，Lint 0 错误 | 9 项网络入口、3 项应用范围、3 组 IPv6 组合通过。五个回环 DNS 服务分辨节点、直连、分域、普通、指定备用查询。切换真实地址并遵循分流后再验证两次回包。旧表单被拒，恢复默认重新启用自动引导解析。隧道预览不返回包名或范围指纹 |
| 待真机 | M16 · 高级网络真机 | 独立 Dev，限两个 QA 包 | 核对预览、取消、保存、重开、启停前后实际 DNS 去向及 MTU、IPv6 与系统回包。隐藏的备用条件不阻断编辑，预览不能触发 VPN 授权 |
| [x] | M16 · 指定直连解析 | `m16-tun-red2.log`、`m16-tun-green.log`、`m16-net6.log`、`m14-flow9.log` | 修复 Windows 直连覆盖自选上游。自定义与加密 DNS 的生成配置对照 Android，显式直连上游保留。12 项网络复测和标记 124 的本地实收通过 |
| [x] | M19 · 界面进程退出 | 同包同机，`396-ui`、`396-back-flow`、`397-rebind-flow` | 退后台后只结束 Dev 界面进程，VPN 进程与网络 484 保留。后台和冷启回到首页各 6 次回包正确。手动结束界面进程只验证进程分离，未覆盖系统杀服务 |
| 未通过 | M19 · 早期 Dev 长时间后台 | `392-matrix-pings`、`393-old-net`、`393-service-record`、`393-clean-dev` | 较早 Dev 的系统隧道 482 和前台服务尚存，重新打开时首页未连接且内核待命。仅结束 Dev 后隧道、服务和通知归零。新包已单测内核退出并实测故障断开。长时间锁屏与系统回收仍待复测 |
| [x] | M19 · 故障断开和手动恢复 | M261DB，两个回环 QA 应用。旧版关闭嵌入内核后系统 VPN 仍连接且 DNS 失败。修复后主动关闭本轮内核，680 毫秒时系统隧道和转发器均已释放，约 3.3 秒仅恢复本地内核，通知归零。重新连接后两应用 6 次回包正确 | `m314`–`m319`、`m324-retest-before`、`m325-retest`、`m327-recovery`、`m327-stop`。故障由隔离包内的临时验证入口触发。普通 Dev 核对清单与 DEX 不含该入口。未模拟系统杀进程或整夜休眠 |

</details>

<details>
<summary>R · 构建、升级与兼容性（10 条）</summary>

| 状态 | 复核点 | 离线实测 | 本地记录 |
| --- | --- | --- | --- |
| [x] | R03 · 迁移复测 | 两项 Java 旧版读取测试和 22 项 Rust 迁移、存储测试通过。单独用锁定的 Concord 运行[三项回环](#同包升级前的本地复核)，核对同源各自选点、历史恢复与另存、规则源重试后实际回包 | `legacy-jvm.log`、`legacy-rust.log`、`legacy-live-1.log` 至 `legacy-live-3.log`。仅使用临时密钥和合成数据 |
| [x] | R04 · Android 8 静态检查 | 独立 Dev e21629ce、NDK 27.2 | minSdk 26、目标 36、ARM64。8 项 Rust 路由与 DNS 测试及 84 项 JVM 通过，Lint 0 错误、22 警告。6 库在 API 26、27、28、29 直接必需符号缺失均为 0。应用代码高版本调用共 13 处，逐项核对系统版本分支。详见 r04-dev20-{lint,elf,dex}。 |
| 历史范围 | R04 · API 26–28 执行 | 独立实验包，不下调正式包最低版本 | 普通预编译的移动内核标记为 API 29。符号表不能验证 JNI、反射、系统授权或实际联网。按三个系统分别记录，不能用新手机运行 API 26 构建代替。 |
| [x] | R05 · 双库与共享库 | ARM64 测量 Dev，minSdk 29，调试签名 | 双库 44,898,547 字节，共享库加压缩 Geo 26,972,535 字节，减少 39.93%。7 个库的 LOAD 对齐检查通过，Geo 解压结果逐字节一致，DEX、界面资源、Baseline Profile 未变。见[脚本与摘要](#早期-arm64-体积对照)。 |
| [x] | R04 · 共享库 API 26 | 测量 Dev f59907bc | 25,421,116 字节，6 个原生库最低 API 标记均不高于 26，26–29 静态必需符号缺失为 0。低版本压缩 DEX 并去掉备用转发库，不与 API 29 直接比较。未验证设备启动。 |
| [x] | R02 · 公开 APK | [0.1.2](https://github.com/ClashLite/ClashLite-Android/releases/tag/v0.1.2)、[0.1.4](https://github.com/ClashLite/ClashLite-Android/releases/tag/v0.1.4) | SHA-256 与发布资产一致。两个非调试 APK 的包名、单一证书均匹配脚本基线，版本码 5、7，最低 API 26。用旧包冒充新候选、用 Dev 冒充正式包均被拒绝。未使用私钥和真实用户数据，未打正式包。 |
| [x] | R03 · 旧版迁移与重试 | `LegacySnapshotSmoke`、`legacy::history`、`service::legacy` | 使用临时密钥和相同合成样本验证密钥缺失、密文损坏、同源多卡、用量、解析器、网络及更新偏好。迁移、目录和重试共 21 项。ARM64 Dev `e185d941` 的 109 项 JVM 测试通过，含仅在历史失败时允许用户单独导入当前订阅。异常中断不写空库，只有历史失败且用户选择跳过时可保留当前版本单独迁移 |
| [x] | R03 · 本机内核复核 | `live_same_feed_refresh`、`live_archived_profiles`、`live_migrated_set` | 同源两卡经序列化重读、批量刷新新增 KR 后分别仍选 US 和 JP。旧版两份不同的历史可回退或另存，本地副本无远端地址。规则源离线后重新提供，复测目标返回 91。未调用手机 Keystore 或正式应用数据 |
| 待隔离升级 | R03 · 同签名覆盖 | 隔离手机 | 使用专用测试签名从旧版升级到候选版，检查系统密钥、覆盖安装、冷启、失败重试、迁移后回包。旧版自动嗅探按迁移时当前订阅的网站条件折算为开关，后续规则变化不会自动改此开关 |
| [x] | R01、R04、R05 · 分包 | 独立 Dev，锁定 Concord 与 Geo | 18 份 Dev 样本，15 份在声明范围通过，3 份低版本反例正确拒绝。三架构各自核对 API 26 和 29，ARM64 API 29 共享库测量包 27,039,599 字节。详见[分包复核](#单架构对照结果)。未安装低版本或共享库包 |

</details>

<details>
<summary>V、Z 及其他场景（8 条）</summary>

| 状态 | 复核点 | 离线实测 | 本地记录 |
| --- | --- | --- | --- |
| [x] | V12、R04 · 测试包复核 | QA 13 ARM64 设备可用的纯 DEX 探针，最低 API 26 | 两包分别通过签名验证，DEX 相同，唯一较新调用受 API 28 保护。离线脚本 258 项通过，Windows 回环 62 次预期回复。见[复核方法](../android/tests/README.md)。手机原验收仍为 QA 12。 |
| [x] | Z05 · 星图和定位点 | M261DB，Dev 7fd76f83，屏宽 1120 px。旧版识别到球心横坐标约 445 px。修复后未连接 560 px，连接后新加坡、日本、美国和英文两行地区名均在 560 ± 2 px。明暗主题各录约 7 秒，定位点两次明暗变化，国旗与文字位置固定 | 图 m190、m192–m195、m200、m204、m209、m213。圆周检测近似值，录屏不用于评估应用帧率。JVM 验证投影、跨日期线、定位和动画状态 |
| [x] | Z05k · 菜单与卡片分色 | M261DB，Dev 2bf3504a。同一位置取样，修复前两套主题菜单与卡片像素相同，修复后菜单、卡片、页面、选中项各不相同。实测中英文语言、启动页上下弹出、粉色强调、测速地址、接管范围。应用分流仅查询两个 QA 包，全部 → 已设置 → 全部，结果 2 → 0 → 2 | 图 m207、m216、m219–m221、m223、m228、m232–m234。宽筛选框与菜单左右边沿均为 x=60、628。JVM 回归先复现再修复，覆盖 2 套主题和 7 种强调色输入，含与菜单同色。键盘和鼠标悬停另验 |
| [x] | Z05r · 输入与排版 | M261DB 上用同一套 Compose 组件和合成分组分别检查空列表、长名称、3 至 8 跳、两套语言和主题。另用 320 dp、130% 字号的应用内样例检查紧凑布局。15 个成员从头滚到尾，按钮中心均为 y=2244。键盘从 y=1539 开始，分组和链名称输入时两个按钮中心都在 y=1407 | `gp-first`、`gp-cn`、`gp-en`、`gp-large-type`、`gp-scroll-15`、`gp-first-ime`、`gp-second-ime`。截图用本地样例入口，实际 Dev cb673d89 对照安装前清单及 DEX 排除样例入口 |
| [x] | Z05r · 排序菜单 | M261DB 上同一套 Compose 组件使用测试分组。首、中、末跳分别核对下移、上下移、上移及移除。分组列表核对编辑和排序，编辑器右上角核对创建副本、删除。320 dp、130% 字号下未截断。点外侧返回列表，键盘展开时菜单底边在键盘上方 | `gp-menu47-second`、`gp-menu47en-second`、`m332-v`–`m336-v` 和 `m337-outside`、`m337-ime`。日常包不含样例 |
| [x] | Z05 · IP 查询与转向 | M261DB。与正常构建相同的组件用合成数据从日本切换至美国节点，返回日本出口。明暗两次从地址更新到出现国旗分别约 3.6 秒和 4.0 秒。暗色查询持续 11.7 秒，跨越一整圈。未查询、失败、地区缺失均无误标 | `m330-city`、`m331-seam`，按采集时间核对 302 帧及 560 帧。真机截取应用内样例，不作为渲染帧率。Rust 测旧缓存、路由更换、迟到回复和经纬度取整。JVM 测日期线、极区、同国不同出口、无回退与减速 |
| [x] | Z05c · 站点图标与线路 | M261DB，普通 Dev f140ebe8。明暗主题逐行核对八个图标与闪电按钮。回环配置拒绝请求后重试，再切直连清空旧结果。关内核后代理测试置灰，重启后恢复。退出重进跟随连接。流媒体卡片只保留两行和中间分隔线 | `m371`–`m392`。系统隧道 215 只包含两个 QA 包。自动显示本地代理，改直连前后各 6 次回包均正确且未更换连接，最终断开。`m402-before`、`m402-after`、`m402-off-state`。JDK 回环验证两条传输路径及超时、取消 |
| [x] | Z03 · 工具页菜单 | M261DB。在网络测试和设置中通过无障碍点击再次打开更多，当前项仍标出，能够切换目标 | `m379-tools-more`、`m380-look`、`m385-more`、`m386-revisit`。未在宽屏上复测 |

</details>

<details>
<summary>补充用例与本地证据</summary>

| 状态 | 编号 | 环境与结果 | 证据 |
| --- | --- | --- | --- |
| [x] | M01 · 目录逻辑 | 5 项通过，含同名与前缀、中文、系统包、共享 UID、卸载后仍可清除及重新出现 | `.local/compose-appnames.log`，中文同名、搜索与纠正已在 24129PN74C 复测。卸载重装和共享 UID 另验 |
| [x] | M05 · 配置 | Windows 主仓库与实际 Concord，正常与拒绝下载、边界及回滚 6 项通过 | `.local/combined-v2.log` |
| [x] | M05 · 接口 | FFI 分页、同名真实节点、空组与路由模式等 9 项通过 | `.local/compose-ffi-tests.log` |
| [x] | M07、M10 · 共享逻辑 | Windows 真实 Concord 通过批量取消和重试、合并、自动更新、失败恢复、用量头、历史与本地副本、备份往返。真机锁屏调度未验 | `.local/compose-library.log`，6 项 |
| [x] | M07 · 接口 | 校验选中顺序、更新间隔、失败分类、无效版本和不回传凭据 | `.local/ffi-history.log`，14 项通过，1 项需另备资源 |
| [x] | M08、M09 · 读取 | 关闭桌面 UI 的共享文本解析、二维码、暂存清理 6 项通过 | `.local/qr14.log` |
| [x] | M08、M09 · 保存 | 实际 Concord 确认二维码导入后订阅持久化、本地配置删除暂存后可读取 2 项通过 | `.local/qr14-real.log` |
| [x] | M08、M09 · 系统分享样本 | 附件和回环订阅使用同一份 YAML。两个独立 QA 包均构建成功，7 项回归包含逐格检查二维码固定地址 | `.local/build-probes8.log`、`.local/qr15.log` |
| [x] | M04、M11 · 共享逻辑 | 桌面 2 项、Android 接口 11 项通过。含代理组嵌套与环、星号遮蔽、0 分、旧结果丢弃和 1200 节点的跨页置顶 | `.local/compose15-desktop.log`、`.local/compose-ffi-home.log` |
| [x] | M08 · 本地 JVM | 标签清洗、大小边界、读取中断后重选、文本长度与主题、启动状态合计 8 项通过 | `.local/v15clean.log` |
| [x] | V14 · 前台冷启 | Dev v09，网络 178。切订阅 A → B 后 Alpha 首次回复 90 → 91，Beta 91 → 90。两组的第二域名、IPv4 与 IPv6 地址命中相同出口，显式直连恒为 92 | 图 364–370、`v09-confirm-dual-a.log`、`v09-confirm-dual-b.log` |
| [x] | V14 · 故障与恢复 | 单独撤下 19281 后 Beta 两目标关闭，Alpha 保持 91，直连保持 92，恢复转发后 Beta 回到 90 | `v09-confirm-outage.log`、`v09-confirm-recovered.log` |
| [x] | V14 · 自定义 DNS | 受控解析器，IPv6 关 → 开 → 关，两款 QA 应用同时得到仅 A → A 和 AAAA → 仅 A | 图 379–384、`v09-dns-v4.log`、`v09-dns-dual.log`、`v09-dns-v4return.log` |
| [x] | V14 · 后台测试进程 | v09 后台首域名曾失败 3/6。网络 457 再现 8/12，前台正常。测试进程等自身 VPN 网络收到解除阻塞回调后才发首包，同网交替对照新版 8/8、旧版 4/8，两个包一起改后 20/20 轮、60/60 个回包正确。没有重试 DNS | `v09-resume-sample.log`、`.local/v34/043–047`。这个修正只针对 QA 启动时机，应用 DNS 另见下面的 MATCH 用例 |
| [x] | Z05q · 本地 JVM | 45 项单测全部通过，含 2 项 Compose 主题测试。12 个部位分别核对明暗配色、未处理时的默认绘制。另验证选择框局部装饰、禁用回退、强调色、图标回退与子主题退出。平台 Trace 仅在 JVM 测试中空实现。Lint 0 错误，保留 28 条原有警告。未打包，未测真机视觉 | [组件主题测试](../android/app/src/test/java/app/clashlite/ui/ComponentStyleTest.kt)、`.local/theme33-final.log` |
| [x] | Z05q · 玻璃控件 | 组件库 `54c5507` 的桌面测试 41/41，Android JVM 253/253，Lint 0 错误、6 警告。ARM64 Dev 在小米 24129PN74C（Android 17）覆盖安装并核对 APK 摘要。深浅色首页、设置列表按压和悬停、启动页选项、再次打开更多均通过。双向切换组件风格后停留在设置页 | [组件入口](../android/app/src/main/java/app/clashlite/ui/GlassControls.kt)、`.local/glass-integration/dev10-final.log` |
| [x] | Z05q · 节点抽屉 | 未连接时，点上传、下载均可打开统计并关闭。横柄短拖后回到原处（905 px），长拖从 98 到 158 dp 跟随 60 dp，松手收起。仅验证界面，没有启动 VPN | [手势测试](../android/app/src/test/java/app/clashlite/ui/FloatingPickerTest.kt)、`.local/glass-integration/drawer-dev10.log` |
| [x] | Z05q · 磁贴 | 同机测试添加、取消、应用内停用与系统移除。添加后显示删除图标和文字，移除后恢复添加。小米在应用停用后仍可能保留磁贴位置，需在控制中心编辑。已还原 Dev 原有的未添加、已停用状态 | [系统回调](../android/java/src/app/clashlite/android/ClashLiteTileService.java)、[设置入口](../android/app/src/main/java/app/clashlite/pages/StartupControls.kt) |
| [x] | Z05q · 首页短采样 | 小米 24129PN74C，Android 17，同一 ARM64 Dev 包（SHA-256 前 12 位 `be24a7062994`），深色首页，未连接，地球转动。按玻璃、默认、默认、玻璃各取连续 100 帧，`gfxinfo framestats` 的 `FrameCompleted − IntendedVsync` 按风格合并后用最近秩计算。默认 P50/P95 为 10.05/11.40 ms，玻璃为 11.12/12.42 ms。未测连接、滚动、功耗或低版本，不据此外推持续帧率 | `.local/glass-integration/dev10-{glass,normal}-{1,2}-home.csv` |
| [x] | M04、M19 · 返回首页 | 同一网络、订阅、路由模式、出口、端口、连接起点和内核代次下，重绑时保留掩码并由服务复核缓存。离开前台清除明文，切换任一出口条件后丢弃旧结果。JVM 覆盖电源外观、路由身份、过期与迟到的明文响应 | [首页测试](../android/app/src/test/java/app/clashlite/home/HomeTest.kt) |
| [x] | M17、M19 · 冷启动与重绑 | Rust 合成用例覆盖上次保存了运行中和 TUN 的配置，Android 首次发布及重复绑定均未入队启动指令，桌面仍按偏好启动一次。M261DB 上覆盖安装 ARM64 Dev（摘要前 12 位 `b6f5162dbbc7`），冷启动及再次切回 Dev 均显示未连接。另一实例 0.6.3 的 VPN 编号、创建时间和服务进程未变。未在此轮开启 Dev VPN 或重启手机 | [共享会话](../src/session.rs)、[移动入口](../crates/clashlite-android-ffi/src/lib.rs) |
| [x] | Z05q · 首页导航材质 | 同一台 M261DB，未连接的 Dev 首页。核对流量、电源、节点入口和底部导航的深浅色实机截图，已恢复跟随系统。Android JVM 255 项通过，Lint 0 错误、6 警告。此前短采样的包使用旧材质，性能数字不适用于本次构建 | [首页控件](../android/app/src/main/java/app/clashlite/ui/GlassControls.kt)、`.local/glass-integration/dev11-final.log` |
| [x] | Z05q · 卡片选中色与主题预览 | 玻璃卡片只在选中时叠渐变。JVM 覆盖默认蓝、自定义粉色和两种明暗模式下的选中与未选中颜色。M261DB 已覆盖安装 ARM64 Dev（`ee1a8710cae9`），在跟随系统下核对三项单选状态，地球缩略图已在同一设备预览。原有 VPN 保持连接。Android JVM 256 项通过，Lint 0 错误、6 警告。未做四页完整明暗截图回归 | [主题预览](../android/app/src/main/java/app/clashlite/pages/ThemeChoices.kt)、[卡片测试](../android/app/src/test/java/app/clashlite/ui/ComponentStyleTest.kt)、`.local/glass-integration/dev14-final.log` |
| [x] | Z05r · 消息与交互反馈 | M261DB，Android 17，ARM64 Dev（`e86f5a6126aa`）。在本轮 Dev 迭代中核对底部消息向左、顶部消息向右滑出，任务完成时原位收窄，键盘弹出前后导航位置不变。逐一长按五个项目链接，停留在关于页并显示复制提示。该包复测组件库链接，浅色按压使用中性浅灰。含首页节点选择器对比度与强调色隔离在内的 Android JVM 266 项、组件库 46 项、打包及工作流脚本 109 项通过。Lint 0 错误、6 警告 | [应用提示](../android/app/src/main/java/app/clashlite/ui/Notice.kt)、[样式测试](../android/app/src/test/java/app/clashlite/ui/ComponentStyleTest.kt) |
| [x] | Z05s · 组件预览与兼容提醒 | 同机在关于页验证连点五次、错误密码拒绝、正确密码进入，预览更新下载、校验与安装界面。玻璃兼容提醒在调试页模拟，判断条件有 JVM 覆盖。未在低内存或旧系统真机测帧率 | [调试入口](../android/app/src/main/java/app/clashlite/pages/DebugEntry.kt)、[兼容判断测试](../android/app/src/test/java/app/clashlite/pages/GlassWarningTest.kt) |
| [x] | Z05t · 外观与悬浮导航 | M261DB，Android 17，独立 ARM64 Dev（`c5a9cff840eb`）。覆盖安装后在「常规」核对外观仅有组件风格和明暗模式，语言及自动查询出口 IP 单列。对照「关于」同一位置，白卡片与近白导航通过投影分层，导航下方没有残留文字。正式版 VPN 的网络编号与创建时间不变。明暗导航的卡片分层、文字对比度和固定配色由 JVM 覆盖。Android JVM 267 项通过，Lint 0 错误、6 警告 | [外观](../android/app/src/main/java/app/clashlite/pages/ThemeChoices.kt)、[导航](../android/app/src/main/java/app/clashlite/ui/Dock.kt)、[主题测试](../android/app/src/test/java/app/clashlite/ui/ThemeTest.kt) |
| [x] | Z05u · 普通组件与下载提示 | 24129PN74C，ARM64 独立 Dev（`6647818ba47e`）。默认深色风格实测顶部转圈与百分比同行、完成后原位收窄、总量未知显示已接收大小。调试预览切换下载、校验和就绪，按钮等宽，下载大小、速率、剩余时间可见，未运行安装器。使用独立测试工具调用本应用的无障碍控件，测试后已移除工具，未连接 VPN。Android JVM 268 项通过，Lint 0 错误、6 警告 | [任务提示](../android/app/src/main/java/app/clashlite/ui/Notice.kt)、[更新面板](../android/app/src/main/java/app/clashlite/pages/UpdatePanel.kt) |

</details>

### Dev 真机取证与包体基线

<details>
<summary>首版设备验证、分流回包、界面和进程的历史样本</summary>

| 状态 | 场景 | 实测结果 | 本地证据 |
| --- | --- | --- | --- |
| [x] | Z05h · 第一组与出口 | 首页、网络测试和节点默认选中 Balance，手动组 Proxy 负责实际出口。将 Fallback 固定后恢复自动，网络 482 仍回 91、91、92 | 24129PN74C，Dev 5498b288，图 383–389、383-pair.log、389-unchanged.log |
| [x] | M13 · 筛选与多节点 | 12 节点已测收藏、详情、自动组固定与恢复、折叠。原手机的 120 节点测试因 USB 断开未计通过。在 M261DB 重新导入 120、1,200 节点，重启保留收藏。1,200 节点共 25 页，每次加载保持日本 QA-0004，1,152 时一次操作未取到有效快照，复核原位置后重试成功。末页没有更多按钮，选择新加坡 QA-1199 后两包首域名回包均从 91 切到 90 | 图 359–375、m48–m83。网络 198–200，详见[分页与内存](#compose-双列分页样本) |
| [x] | M13 · 本地双跳 | Windows Concord v0.1.1+3，匹配仓库摘要，回环两级 SOCKS 均命中，响应 chain-ok!。共享路由 19 项通过、2 项默认跳过，其中双跳按名称另测通过。桌面编辑器 9 项、Android 接口 29 项、JVM 53 项通过。ARM64 新编辑器已构建，未在手机操作 | `.local/v34/shared-edit-1*.log`、`live-chain1.log`、`m13-overlays-1.log`、`dev7.log` |
| [x] | Z05e · 首页与分组 | 深色普通、成功、失败提示见 311、317、287，浅色见 324、321、325。连接与断开时节点栏不移动，分组在首页与节点页按可用宽度排列。点负载均衡条目、重复选择分别说明原因。换色、重开 UI、单节点测速均未改动实际出口 | 24129PN74C，网络 479、480。图 310–352，单节点实测 40 ms，回包 329、339、348。自动组手动固定后的恢复入口另按 M13 跟踪 |
| [x] | V16 · 从空库串行验收 | 24129PN74C，Android 17 ARM64，QA 12。分享 URL 和系统选取 YAML，切换与重启、测速与换节点、撤销与拒绝后重试、单包与双包、端口冲突、后台传输和通知断开均通过。网络 478 上 13 轮应用与网站分流，按应用、地址、智能、订阅逐层恢复。双栈 A/B 前台和后台首包互换，断开 91 时 Alpha 两请求关闭，Beta 和直连正常，恢复后回到 91。停止后隧道、服务、通知及测试映射为零 | 本地 `.local/v34/交付/说明.md`，200–304。开始、结束及留档 SHA-256 均为 `4b74c56d4f348bfd432ba7969865eae930283e690f8b0a29159fd3c6333cae10`。本轮未测正式升级及其他机型 |
| [x] | 首页 · 连接时位置 | 另装 Dev 060bfd9c，7 个原生库与 V16 相同。旧版电源中心从 1776 移到 1678。新版未连接、已连接、两次切换节点和断开后，网速、电源、节点栏中心纵坐标始终是 1313、1678、2241。暗色栏与背景取色 #0A0E16 和 #0D121D。点阵顶部比原已连接状态高 18 像素。节点栏断开点击只提示，连接时向上浮出并可搜索切换，实际回包跟随出口 | 1200 × 2670，网络 479，`.local/v34/310–318` 与 `交付/位置复核.tsv`。未在此包重复 V16 全流程 |
| [x] | Google Play · 详情加载 | 仅接管商店时曾停在加载中。同一出口加入 Play 服务所在共享 UID 后，能显示详情。修复 MATCH 后用无 UDP 的测试出口验证 Chrome 与 Google 云端硬盘，均有标题、发布方与操作控件，也观察到该出口的商店流量 | 24129PN74C，`.local/v34/082–086、159–161`。仅记录状态与计数，未截图、操作账号或安装软件。无法由此判定另一台手机的故障只有一种原因 |
| [x] | V12 · 域名与分流优先级 | 24129PN74C，网络 468。原订阅 91、91，全局 90、90，直连 92、92。国内优先关闭 91、91，开启 92、90，回国 90、92。非法地址不改变结果。网站覆盖后两包均为 91、92，再为 Alpha 指定 AppExit 后只有它变为 90、90。删除应用、网站、智能方案后逐步恢复 | Dev c67f726f，`.local/v34/108–132`。共 13 轮双应用 TUN 验证，其中 10 轮另测混合端口。修复前同一智能配置端口通过、TUN 首包失败，见 066–067 |
| [x] | 无域名条件的订阅 | 仅 MATCH、无 UDP 的 HTTP 出口。旧版第一个域名连续两次解析失败，修复后两个应用各自首包和三个域名都得到 91 | `.local/v34/095–102`，网络 466、467。回归 `android_proxy_profiles_resolve_without_udp_or_domain_rules` |
| [x] | V14 · 自定义 DNS 与 hosts | 订阅 `use-hosts: false` 在自定义 DNS 下被丢弃，直连名称提前返回回环地址。保留该选项后，自动和自定义 DNS 下，两个应用均能分别命中两个域名、显式直连、IPv4 和 IPv6。切换 IPv6 前后分别得到 A 和 AAAA、仅 A、A 和 AAAA | Dev 4b74c56d，QA 12，网络 472，`.local/v34/141–156`。纯 IP 地址与受控 DNS 的应答必须分开，避免内核用已缓存域名发起请求 |
| [x] | Dev v26 · 同包手测 | M261DB，系统 API 37，ARM64。界面显示 0.6.2（5）。未清空应用设置，按界面删除 4 份合成订阅后冷启为空库。Dev APK、证书与设备上实际包一致。Alpha、Beta 原位更新至 QA 8，UID 保持不变 | 本地 `.local/compose/v26route/`、`v26-probes.log`、图 688、704–708。APK SHA-256 为 `ceacae06359ad5d3a78cbca27531950e98bb7c98daaf474c1912298f77962c1a` |
| [x] | V03 · 订阅操作复测 | 原先删除和撤销均提示订阅已保存。修正后连续删除、删除最后一份显示订阅已删除，撤销成功显示已撤销删除并回到原位。共享服务的更改、保存、删除和撤销各有回归 | 图 667、669 对照 692、695、698、701、704；本地 `v26-delete-msg-red.log`、`v26-live-library.log` |
| [x] | V12 · 无可用全局出口 | Windows 真实 Concord 收到无节点的全局配置时保留旧文件、运行状态和模式，给出明确错误，后续有效配置可以切到全局。与代理组切换、持久化恢复共四项通过 | `v26-global-error-red.log`、`v26-live-library.log`，手机回包另计 |
| [x] | M08 · 文件异常 | 空图片、授权失效、声明超限、未声明大小的超限文件均报错且订阅数仍为 0。33 秒不返回内容的分享端，在点击确认 30.6 秒后见到超时提示，操作入口恢复。路径文本未作为文件打开 | 图 709–722。系统保护的确认框只核对控件与后续结果，不记录原文 |
| [x] | V08、M08、M09 · 分享确认 | QA 8 将同一合成链接作为 TXT 附件、二维码 PNG、文本依次分享。三次预览地址均和测试值相同。前两次取消无新请求，最后一次确认后请求总数由 1 增至 2。显示 2 节点且使用中，超时后可重新选择 | 图 724–732，`v26-share-{txt,qr,text}.log` 与 `v26share.log`。不涉及相机和系统剪贴板 |
| [x] | V08 · v26 保存与冷启 | 已保存的回环地址默认遮蔽，点眼睛后逐字比对并再次隐藏。重命名、手动刷新后，用系统文件选择器导入另一份 YAML，切换并冷启核对，再切回回环订阅。 | 图 733–746，`v26-after-save-reveal.log`。截图不记录受保护字段 |
| [x] | V09 · v26 搜索与切换 | 首组测速可见进度与 39 ms、325 ms 两档颜色。搜索 web 后切换到 WebExit，Alpha 由 90、91、92 变成 91、91、92。Beta 两轮都在隧道外。 | 图 747–762，`v26-alpha-rule.log`、`v26-alpha-web.log` |
| [x] | M19 · 本地内核退后台 | M261DB 不开 VPN，仅启动本地内核后按 Home 等待 18 秒。v26 恢复时运行目录变更，v27 同一目录摘要 d599e69b4258 和后台 PID 13503 保持，WebExit 保留且未见误报。独立用 Windows 真实内核验证杀死子进程时仍检测失败。 | 图 769–772、777–784，`v26-stat-resume.log`、`v27-stat-resume.log`、`traffic-watch-{red,green}.log`、`v27-live-poll.log`。不涵盖设备重启或网络变化 |
| [x] | V08、V09 · v27 同包回归 | 空库冷启，从文本分享确认 select-a，保存后遮蔽、查看、改名和更新。系统选择器导入受控 YAML，停本地内核后冷启保留，再切回 qa。打开手选、自动、均衡，组测速先转圈再显示 42、327 ms；搜索 web 切到 WebExit。 | 图 794–831，`v27-shared.log`、`v27-after-save-reveal.log`。网络 185 下 Alpha 由 90、91、92 切为 91、91、92，Beta 均绕过。`v27-alpha-{rule,web}.log` |
| [x] | V10、V11、V14 · v27 系统与双包 | 网络 185 从系统撤销，首页保留 WebExit 和原运行目录，取消授权后无通知或隧道。允许后网络 186 回 91、91、92，主动断开归零。清空包含列表时保存禁用，按包名重新选择两个同名 QA 应用。启用 IPv6、导入 dual-a 后，前台和测试框架各跑一次，Alpha 返回 90、90、92、90、90，Beta 返回 91、91、92、91、91。 | 图 832–858，`v27-both-dual{,-background}.log`。最后结束网络 187，关闭 IPv6 和本地内核，测试转发、通知与服务归零。V16 待新版全量复测 |
| [x] | V03 · 淡绿色复测 | Dev v25 使用薄荷绿底、深绿字、细描边和 4 dp 阴影。成功提示对比度 6.78∶1。取消与错误仍为黑底和红底白字。深浅色同一订阅更新成功，恢复跟随系统 | 图 672–673、680、683，`.local/v25mint.log` 和 `.local/compose/v25mint/installation.txt` |
| [x] | V03 · 旧配色对照 | Dev v24 仅修改 Compose 的成功色为 `#00866A`，与白字对比度约 4.55∶1。用相同的回环订阅验证明暗主题，普通和失败提示色值保持不变。11 项 JVM 测试通过 | 图 643、653、660，`.local/green24red.log` 与 `.local/v24jade.log`，设备 APK 摘要 `3ae16d5b09970ec5ff39927bece97a93f5fc49015048ae1ea9baa22d22870fe5` |
| [x] | M07 · 手动批量更新 | 选择 3 个回环远程订阅，服务端分别收到请求。界面分别显示无变化，只提示一次汇总结果，未更新本地文件 | 图 645–650 |
| [x] | V03 · 双语与配色 | Dev v23，实际包名和证书、设备 APK 摘要一致。英文深色→跟随系统浅色→跟随系统中文，订阅详情、选择器、弹窗和日期正常，红色长提示平衡换行，取消为黑，更新为绿。中英文 301 个资源逐项对应，JVM 11 项通过 | 图 626–643、`.local/compose/v23clean/installation.txt`、`.local/v23clean.log` |
| [x] | M07 · 前台间隔 | 合成订阅保存一分钟间隔后，连续两个周期各收到一次请求。关闭后从 05:50:50 到 05:55:19 UTC 未再请求；新包的开关行复测为 Off 和关闭。锁屏调度另验 | 图 612–624、628、636 和 `v22-interval.log` |
| [x] | V03 · 提示配色 | Dev v22。取消选文件为黑，回环订阅更新为绿，下载故意不存在的文件为红。英文深色状态下更新、重命名、底部面板均显示绿色。单元测试覆盖重复事件、错误优先、部分失败、未知类型和白字对比度 | 图 591、593、597、607、611、614。包 SHA-256 为 `d41fcd01c5723147f7b97557367df352a15f47cbd825e1776474fcde74b2ef0a` |
| [x] | Dev v21 覆盖安装 | 包名、开发证书一致，原有四份合成订阅和所选出口保留。设备 APK SHA-256 复核为 `36d8a1d95c0076d5dbaadcbb75d8165c8ed967c47f1254510bd58782dfe8b9c6`。本次安装后两个测试包仍为 6 | 图 502–503、`v21clean-dev-sha.txt` |
| [x] | V12 · 全局出口 | 网络 180，规则为 91、91。首次切全局后 GLOBAL 关联 Proxy，实际出口 AppExit，回包 90、90。手动选择 WebExit 后变为 91、91，直连为 92、92，回到规则为 91、91。再次切全局恢复 WebExit，核对首页及通知 | 图 503–510，`v21-original.log`、`v21-global.log`、`v21-global-pin.log`、`v21-direct.log`、`v21-rule-return.log` |
| [x] | V10 · v26 系统撤销复现 | 撤销后系统连接 183 和通知均消失，回到应用却提示内核意外退出和自动重启。取消后无连接，重试后获得 184，回包 91、91、92，主动停止正常。v27 与普通退后台一起复核后修复 | 图 763–768，`v26-system-revoke.log`、`v26-alpha-retry.log` |
| [x] | V10 · v21 系统授权 | 在系统详情对 Dev 执行「取消保存 VPN」，网络 180 退出。重新点电源后取消，提示可重试，两次均无隧道和通知。再点允许得到网络 181，主动断开归零，重新连接网络 182，WebExit 两次均回 91、91 | 图 511–516，`v21-post-revoke.log`、`v21-canceled.log`、`v21-allowed.log`、`v21-user-stop.log`、`v21-user-reconnected.log`、`v21-restart-pin.log`。未改系统授权数据库 |
| [x] | V12 · v21 回归 | 网络 182。国内关闭优先为 91、91，开启后 92、90，回国 90、92。无效地址保留编辑内容和旧出口。手动指定 WebExit 后 91、92，删除后恢复 90、92，切回原订阅为 91、91 | 图 517–544，`v21-mainland-*.log`、`v21-overseas-priority.log`、`v21-bad-kept.log`、`v21-smart-site*.log`、`v21-pre-connections.log` |
| [x] | M14 · v21 受控长连接 | 暂停后保留 1 条，恢复为 2 条，直连筛出 0、代理筛出 2。结束单条后另一条仍收包。再开一条，取消关闭保持 2 条，确认关闭后归零。将活动连接转为直连规则后新请求为 92、91，原有长连接保持到手动结束 | 图 545–571，`v21-hold-*.log`、`v21-from-connection.log`。4 条流均在源端 90 秒超时前关闭，网络 182 未换 |
| [x] | 手机现有安装 | ARM64、API 37。只读核对 Dev v09 安装包，SHA-256 为 `39d81dc6b4a2375b4be57cfa0bf1f378e44d6a145dd942f71d5e8c270c390dcb`，两个 QA 包均为版本 6 | `v09-dev-sha.txt` |
| [x] | V11、V12 · 手动规则 | 非法域名提示错误后原 6 条回复不变。将 one.test 改为 WebExit 后两包返回 91。Alpha 再设 AppExit 后三个目标都返回 90，Beta 仍为 91、91、92 | 图 392–407、`v09-invalid-unchanged.log`、`v09-site-one-override.log`、`v09-app-web-priority.log` |
| [x] | V15、M17 · 后台 | UI 进程被回收后，VPN 进程和网络编号 178 不变，6 个回包正确。重新打开为新 UI 进程 | 图 414–415、`v09-ui-reclaim2.log`、`v09-ui-absent-confirm.log`、`v09-ui-rebind2.log` |
| [x] | V15、M17 · 通知 | 速率随流量变化。长按通知后点切换节点，进入节点列表，切换后通知标题同步。通知断开后系统无活动 VPN，首页显示未连接 | 图 410–416、`v09-noti-nodes.png`、`v09-noti-stop.png`、`v09-stopaction.log`、`v09-bg-speed.log` |
| Dev 样本 | R05 · 包体 | 干净构建的 v18 Dev 共 69,051,701 字节，双内核库压缩后合计 34,193,461 字节。该历史样本保留作参考。后续同参数比较见 R05 双库与共享库，正式版见 [0.6.2 更新发布](#062-更新发布) | `.local/compose/v18clean/audit.txt` |
| [x] | V12 · 智能优先级 | 手机 Dev 的 mixed-port 转发到受控回环。按国内和海外两个目标依次记录。原订阅和关闭优先为 91、91，国内优先为 92、90，回国优先为 90、92。手工覆盖国内目标变为 91、92，删除后恢复 90、92。本组不计为应用 TUN 验证 | 图 474–498、`v09-smart-*-resolver.log`、`v09-smart-mainland-noprefer.log`、`v09-smart-overseas-manual.log`、`v09-smart-overseas-restore.log` |
| [x] | V15 · 清理 | 首页断开后核对 Dev 的隧道、VPN 服务、运行通知、测试端口正反向映射均为零。主机回环服务正常退出 | 图 499–501、`v09-stop-check.log`、`compose-v09smart.log` |
| Dev 样本 | R06 · 内存 | v09 关闭界面后 3 次 PSS 为 102952、84323、84319 KiB。重新打开后 UI 与 VPN 合计为 165807、161314、161246 KiB。Dev 数据超过目标，待同包优化复测 | `v09-memory-bg2.log`、`v09-memory-fg2.log`、`v09-memory-detail.log` |

</details>

### 首版 Dev

<details>
<summary>V01–V16 首版功能清单，16 项通过</summary>

| 状态 | 编号 | 设计与功能 | 验收条件 | 原项 |
| --- | --- | --- | --- | --- |
| [x] | V01 | 共享 Rust 核心与桌面 UI 解耦 | ARM64 下 `--no-default-features --lib` 编译检查通过，运行依赖树不含 NSH | A1、H3 |
| [x] | V02 | 建立独立 Compose Dev 构建，旧项目只读 | 复用旧版构建工具和必要依赖，独立包名、调试证书、ARM64 APK 归档与摘要可核查。构建验证使用独立 Dev | A1、A4、G1 |
| [x] | V03 | 迁入主题、猫形图标和共用组件 | 复用按钮、输入、选择器、对话框、底部面板、顶部胶囊通知。提示区分成功、失败与普通状态。浅色、深色与中英文无缺字，无模拟数据入口 | E5、E6 |
| [x] | V04 | 迁入五个导航入口 | 首页、节点、订阅、规则、更多。更多含连接、测试、日志、设置。悬浮底栏不遮末项，搜索和返回顺序正确 | E5、E16 |
| [x] | V05 | 无 UI 的 Android Rust 动态库 | 复用启动目录、Geo 和服务初始化。ARM64 动态库链接通过，APK 不带 NSH 运行库，错误可返回 | A1、C4、H3 |
| [x] | V06 | 独立后台和 Binder 连接 | 绑定、断开、重绑均能收取真实快照。UI 不加载内核，后台不启动 Compose。验证两进程 PID、服务和内核实例数 | F3、H3 |
| [x] | V07 | 首页与真实开关 | 电源、状态、当前节点、上下行实时速率、流量曲线来自后台。无订阅可直接导入，空状态居中。启动、失败和停止各有反馈 | E1、F1 |
| [x] | V08 | 订阅导入与切换 | 界面导入回环 URL、本地 YAML，查看、改名、更新和切换。输入链接可见，保存后遮蔽。重启后选择和数据一致 | D1–D6、D12–D13、E4 |
| [x] | V09 | 分组、测速与选节点 | 显示真实分组类型和成员，搜索、测速、延迟配色、切换、选中状态与实际出口一致。仅展示内核支持的操作 | E3、E11 |
| [x] | V10 | VPN 授权与生命周期 | 首次拒绝、重试、允许、显式断开和系统撤销后界面、通知及 TUN 一致。旧回调不误停新隧道 | F1 |
| [x] | V11 | 分应用 VPN 和按包名分流 | 仅两个 QA 应用进入隧道。应用与域名各命中独立回包，显式直连和未接管可区分。空包含名单禁止建立 VPN | B1、B3–B8 |
| [x] | V12 | 规则、全局、直连与智能分流 | 模式切换生效，验证订阅规则、国内智能、海外回国、应用和网站覆盖顺序。失败保留上一份有效配置 | B6、C2–C3 |
| [x] | V13 | 自定义 DNS 与 IPv6 的配置修复 | 重现 AAAA 为空，验证配置继承、显式关闭及系统开关优先级，定向回归含真实内核 | F2 |
| [x] | V14 | 双栈、故障与热切换 | 开关 IPv6、受控 DNS 的 A 与 AAAA 响应、切换订阅首个查询、出口断开和恢复分别留证。核对无意外直连 | F1–F2 |
| [x] | V15 | 后台持续连接 | 关闭界面后仍可收发，重进恢复状态。通知速度与停止操作生效，测试后确认 VPN 和本机转发均已清理 | F3、F5、H3 |
| [x] | V16 | 首版端到端验收 | 同一 APK 串行完成 V07–V15，交付 APK、摘要、截图、测试结果和未覆盖项。只在授权的独立 Dev 测试 | A1、F1–F3 |

</details>

#### 首次通过记录

<details>
<summary>逐项查看环境、结果和证据</summary>

| 编号 | 已验证范围 | 复核方法或限制 |
| --- | --- | --- |
| V01 | Windows 主机交叉编译检查通过，普通依赖树无 NSH | `cargo check --locked --target aarch64-linux-android -p clashlite --no-default-features --lib`，用同一参数运行 `cargo tree` 并以 `-e normal` 替代 `--lib`。尚未证明动态库和 Binder 可用 |
| V13 | 受控上游对照中省略 DNS IPv6 设置时 AAAA 为 0 条，开启后为 1 条。修复前回归失败，修复后 5 项通过 | `android_dns_respects_profile_and_user_ipv6_choices`、`android_owner_tunnel`、`android_tun_selection`、`ipv6_off_overrides`、`live_custom_dns_and_flush`。手机回包另见 V14 |
| V02 | ARM64 首次 Gradle 离线构建成功，Dev 0.6.2（5）与 NSH Dev 调试证书一致，未覆盖正式版 | `.local/compose/v02/verified.txt` 和 `SHA256SUMS.txt`，首轮仅验证构建，摘要 `902d5a5078a5…`。未接入 FFI，不能用于连接验收 |
| V05 | 独立 ARM64 动态库构建、JNI 符号和 Dev APK 校验通过。手机加载服务，Rust 接口 4 项及打包脚本 14 项通过 | `.local/compose/v06b/verified.txt`，加载段对齐 16 KiB，APK 对齐通过。手机内存页为 4 KiB，16 KiB 设备待实测 |
| V06 | M261DB 空库冷启动后 UI 与后台 PID 分离。退出前台解除绑定，再次打开收到空库状态，两个 PID 保持一致，仅 :vpn 加载 Rust 库 | `.local/compose/v06b/` 内 processes、unbind、rebind 三份日志。空库未启动运行内核，代理中重绑按 V15 单独验收 |
| V04 | M261DB 上五个入口、更多四个页面均打开。节点搜索 web 命中 WebExit，首次返回收键盘，再返回恢复列表。设置滚至末项，导出按钮完整可点。 | 本地 .local/venice/251–265、267–278、283.png，Dev v07–v08 |
| V08 | M261DB 从小米文件选择器导入本地 YAML 并改名，经系统分享确认回环 URL，核对提交前明文、保存后遮蔽、按需显示、更新及切换。强停 Dev 冷启后订阅和 WebExit 均保持。 | Dev v08，本地 .local/venice/269–270、296–297、312–318、326–329.png，.local/compose/v08/{prefill,reveal}.txt 和回环请求日志 |
| V09 | M261DB 三种分组均来自订阅，搜索、测速配色和卡片切换通过。修复纯域名订阅解析失败后，两包的 one.test 随 WebExit → AppExit 从 91 变为 90，固定域名与直连仍为 91、92。 | 本地 .local/venice/274–277、309、321–325、356–359.png，v09-{web,app}-confirm.log，.local/domain-{red,green}.log |
| M05 | Windows 共享核心与真实 Concord 6 项通过。本地和回环 URL 使用同一份 CRLF 模板，分组、节点筛选、规则条目及保存的配置一致。512 KiB、1 MiB、8 MiB 各测前后 1 字节和边界值，重复节点名及错误 YAML 回滚通过。 | 本地 .local/combined-v2.log，live_combined_profile_imports 等 6 项。来源被拒时保留策略，空组显示和重试另见真机矩阵，尚未计入。 |
| M06 | Windows 共享核心与 Concord 的 42 项输入在 Android 文本、文件入口得到相同解析结果。40 项测速、指定连接链与实际回包通过。另验 15 组分享与订阅输入、坏节点整份拒绝、重试恢复。OpenVPN 和 EasyTier 无对端，验证了加载和失败不直连，未验证真实组网。 | [协议逐项结果](#订阅与协议回归)，本地 `pr1-protocols1.log`、`pr1-concord3.log`、`pr1-refresh1.log`、`pr1-mobile1.log`。 |
| M06、V08 | M261DB 独立 Dev。系统分享 10 组有效本地文本，逐份比对保存的数量、名称和顺序。3 组非法输入与 4 组损坏或混合输入均未新增卡片。两条回环订阅分别保存编码或原始备注，明文与 Base64 更新遇到坏节点时原配置不变，重试后各由 2 个节点恢复为 3 个。新导入的坏订阅未创建卡片。 | `pr1-phone.log`、`import61-restored-cards.png`。使用 ADB 反向映射的本地 HTTP 服务，未接入公网 HTTPS、真实订阅或 VPN。 |
| V04、V08 | M261DB 上导入和取消点击区域均为 240 × 144 px，顶边均为 1574 px。相同错误输入时提示顶边由 725 px 修正到 164 px，即状态栏下方 8 dp。 | Dev `9e7119dd`，1120 × 2436，480 dpi。按控件边界与窗口坐标核验，未截取受保护的输入框。 |
| V14 | Dev v09 同一隧道下前台双栈、订阅热切换、断开单个出口和恢复均通过。后台探针首次解析的独立问题保留在验收矩阵。 | 图 364–370、379–384。两包 20 条双栈、12 条故障与恢复请求、6 次 DNS 结果。见[验收矩阵](#验收矩阵)与本地 `v09-confirm-*`、`v09-dns-*` 记录。 |
| V11 | Dev v09 真机。中文查到两个同名测试应用，按包名分别设置。空名单保存不可用，只选 Alpha 后 Beta 不接管，两包同时接管时应用优先于网站，直连可独立辨认。 | 图 392–407、417–426。v09-site-one-override.log、v09-app-web-priority.log、v09-alpha-bypass.log。核对网络 178、179 和实际 UID 范围。 |
| V15 | M261DB Dev v09 回收界面后原 VPN 进程和网络不变，6 个回包正确。重进恢复，通知可显示速率、切换节点和停止。 | 图 410–416、499–501。服务、隧道、通知和本次正反向映射清理后均为零，详见真机矩阵。 |
| V10 · v21 | M261DB Dev v21 从设置撤销，再取消请求、重试允许、主动断开并重连。系统连接 180、181、182 与通知和首页一致，重连后原出口正常。 | 图 511–516。取消和撤销后均无隧道及常驻通知，重新授权与再次连接后均有两条 WebExit 回包。 |
| M14 | Dev v21 使用回环长连接核对暂停、继续、筛选、断开一条、取消和确认全部关闭，转为直连规则后新请求按目标变化。 | 图 545–571。4 条长连接在 90 秒超时前结束，源端和内核计数一致。 |
| V03 | M261DB 复核中英文、浅色和深色下按钮、输入、菜单、底部面板与提示。取消黑、成功绿、失败红，长提示居中，自动更新关闭与 VPN 断开分别显示。 | Dev v22–25，图 591、593、597、607、611、614、626–643、653、660、673、680。301 对文案和占位符一致，含提示优先级及对比度的 11 项 JVM 测试通过。 |
| V10 | M261DB v27 从系统撤销 Dev VPN 后回到首页未误报，WebExit 和原运行目录均保留。取消后未建立 VPN，重试允许后网络 186 回包 91、91、92，主动断开后没有隧道和通知。 | 图 831–837，v27-{system-revoke,revoke-return,canceled,allowed,alpha-retry,user-stop}.log。原 185 已退出，186 只含 Alpha。旧回调隔离见 network::android 回归。 |
| M08 | M261DB 系统分享文本、TXT、YAML 及授权失效、空文件、超限与超时均有单独结果。选择器取消后列表保持，可再选。冷启保留导入文件，不以暂存路径作为长期来源。 | 图 709–732、794–814、855–856。v27 导入前后暂存计数均为历史样本 1。真实内核另测移除暂存后仍可读取，见 .local/qr14-real.log。 |
| V12 | 小米 24129PN74C，网络 468。两个应用由原订阅 91、91 切到全局 90、90、直连 92、92 并恢复。国内优先 92、90，回国优先 90、92。非法地址被拒，两层手动覆盖和删除均符合预期。 | Dev c67f726f，本地 .local/v34/108–132。Alpha 按应用走 90、90，Beta 仍按网站与回国规则走 91、92。混合端口和真实 TUN 单独记录。 |
| V07 | 小米 24129PN74C，空库从睡猫下方添加订阅。两包各上传和下载 2 MiB，首页和 1、5 分钟曲线同步变化。端口冲突给出设置路径，失败后无隧道、无常驻通知。释放端口重试后 6 次回包正确，主动断开成功。 | Dev 4b74c56d，本地 .local/v34/200–201、233–237、248–253、273–275，网络 474、476、477。 |
| V16 | 小米 24129PN74C 从空库完成 V07–V15，开始、结束与留档 APK 摘要一致。双包接管、系统撤销重试、智能与手写规则、IPv6、热切故障、UI 回收、通知断开和清理均通过。 | Dev 4b74c56d，网络 474–478。本地 .local/v34/交付 有 APK、校验值、截图、回包和未测项。后续首页用 060bfd9c 单独验证。 |

</details>

## 历史构建

以下数据来自旧工具链、旧最低版本或历史实验。当前开发与分发按[API 28 构建矩阵](#062-构建矩阵)及[更新发布条件](#062-更新发布)执行。

### 0.6.2 正式候选包

<details>
<summary>API 26 历史签名候选包与体积明细</summary>

以下为切换最低 API 前的历史结果。不得复用为 API 28 的正式包验收。

| 状态 | 核对项 | 本地结果 |
| --- | --- | --- |
| [x] | R02 | 正式包 `app.clashlite`，0.6.2，版本码 8，最低 API 26，目标 API 36，ARM64。与 0.1.2、0.1.4 的单一签名者证书相同。APK 签名 v2 和 v3 通过 |
| [x] | R05 | 共 26,318,475 字节。R8 和资源压缩已启用。核对 `baseline.prof` 和 `baseline.profm` 存在、头部有效且未压缩。未测编译配置在设备上的生效情况 |
| [x] | 升级清单演练 | 使用下述历史候选包和它的独立副本，合并官网 `ecfc540` 的清单。28 条桌面下载记录和顺序保持原样，Android 只有一个旧仓库入口。模拟下一版切换主仓库后仍保留旧地址。未发布 |

SHA-256 `d089ea4f5e49bbbfcd88be9d386ded9f38383aa6b668825db5514ceee8a094f4`。仅适用于这次生成的候选文件。重新构建后须重新验证并记录摘要。

| 类型 | 字节 | 占比 |
| --- | ---: | ---: |
| 原生库 | 20,695,947 | 78.64% |
| 离线 Geo | 3,354,491 | 12.75% |
| DEX | 1,559,976 | 5.93% |
| 资源与其他 assets | 590,389 | 2.24% |
| 签名 | 42,401 | 0.16% |
| 元数据与 ZIP 开销 | 75,271 | 0.29% |

</details>

### 历史双版本矩阵

<details>
<summary>API 26 和 29 的三架构对照</summary>

旧矩阵记录 API 26 和 29 的对照结果，仅用于追溯。[切换前最后一轮构建](https://github.com/ClashLite/Clash-Lite/actions/runs/52780849232)的三个架构共六份 APK 已单独下载校验。

| 状态 | 复核点 | 结果 |
| --- | --- | --- |
| [x] | R01 本地 | Gradle 测量变体。每包仅含指定 ABI，逐包核对名称、版本、启动 Activity、DEX、JNI、Geo、R8、基准配置、签名、16 KiB 对齐及 SHA-256。工作流 YAML、13 个 Shell 代码块和 6 种架构输入在本地检查通过 |
| [x] | R04 静态 | 三种架构的 API 26 包逐级对照 Android 8.0、8.1、9、10，缺失必需导入均为 0，无 ELF TLS 或过高的编译版本。ARM64 测量包 Lint 为 0 错误、10 警告 |
| 历史 | R04 设备 | 当时的 API 26 包仅做了低版本静态检查。扫描结果不代表在 Android 8 或 9 的运行情况 |

| ABI | 最低 API | 原生库数 | Dev APK 字节 | SHA-256 前 12 位 |
| --- | --- | --- | --- | --- |
| arm64-v8a | 26 | 6 | 26,268,968 | `3686b501f3fe` |
| arm64-v8a | 29 | 7 | 27,990,095 | `47e4ad0e64ff` |
| armeabi-v7a | 26 | 6 | 23,417,896 | `84a83c5b8520` |
| armeabi-v7a | 29 | 7 | 25,119,229 | `fd35ce58c918` |
| x86_64 | 26 | 6 | 27,406,930 | `822625a115f8` |
| x86_64 | 29 | 7 | 29,133,134 | `374ceb9f4fb9` |

当时 API 26–28 由 Concord 直接接管 TUN，保留系统 VPN 的按应用包含与排除。逐连接包名匹配从 API 29 起支持，旧系统不能新增这类规则。已有需要包名或 UID 的规则会提示能力不足，避免静默改变出口。当前构建只读取 API 28 及以上的签名信息。

</details>

### 单架构对照结果

<details>
<summary>九份测量包的库、DEX 和资源对照</summary>

固定 `f8cfdb2` 的业务代码与界面，仅加入分架构构建变更。使用 SDK 36、NDK 27.2.12479018、Concord v0.1.1+3 和同一批 Geo 原文。各包经过 apksigner 和清单核对，使用独立 Dev 包名与 Android Debug 证书。下列大小以字节计，摘要列为 APK 的 SHA-256 前 12 位。

| ABI | 最低 API | 变体 | 原生库 | Geo | APK 合计 | 摘要 |
| --- | ---: | --- | ---: | ---: | ---: | --- |
| arm64-v8a | 29 | 双库 Debug | 38,857,263 | 5,388,357 | 75,473,462 | `e185d9412417` |
| arm64-v8a | 26 | 双库 Debug | 38,965,249 | 5,388,357 | 54,842,976 | `52ddf2022bb0` |
| arm64-v8a | 29 | 双库 R8 | 36,749,520 | 5,139,276 | 44,965,603 | `332d5f7b643b` |
| arm64-v8a | 29 | 共享库 R8 | 20,608,298 | 3,354,491 | 27,039,599 | `2a476bbe9326` |
| arm64-v8a | 26 | 共享库 R8 | 20,451,257 | 3,354,491 | 25,475,992 | `87533a1f700a` |
| armeabi-v7a | 29 | 双库 Debug | 44,988,634 | 5,388,357 | 77,277,405 | `9ae75e64c34c` |
| armeabi-v7a | 26 | 双库 Debug | 32,396,463 | 5,388,357 | 48,274,212 | `6a9d9bc2691e` |
| armeabi-v7a | 29 | 双库 R8 | 42,962,653 | 5,139,276 | 51,178,765 | `608764462939` |
| armeabi-v7a | 29 | 共享库 R8 | 17,771,006 | 3,354,491 | 24,202,333 | `b2f7699994f9` |
| armeabi-v7a | 26 | 共享库 R8 | 17,633,810 | 3,354,491 | 22,658,568 | `68af1f1e21f9` |
| x86_64 | 29 | 双库 Debug | 59,129,705 | 5,388,357 | 91,418,406 | `172bd089d348` |
| x86_64 | 26 | 双库 Debug | 41,900,299 | 5,388,357 | 57,777,990 | `3d1e405340d3` |
| x86_64 | 29 | 双库 R8 | 54,175,498 | 5,139,276 | 62,391,542 | `6f9fdb7fed29` |
| x86_64 | 29 | 共享库 R8 | 21,719,344 | 3,354,491 | 28,150,602 | `027dd422d7f8` |
| x86_64 | 26 | 共享库 R8 | 21,557,229 | 3,354,491 | 26,581,926 | `0fd3a35f2fbe` |

- 15 份样本均为单 ABI。API 29 各 7 个原生库，API 26 各 6 个。声明范围内缺少的必需导入共 0 个，编译版本未知的库共 0 个。逐包检查了 DEX、JNI、原始 Geo 摘要及原生段对齐。
- 九份 R8 测量包均包含 `assets/dexopt/baseline.prof` 和 `baseline.profm`。同一最低 API 的 DEX 和两份 Profile 分别一致，签名块均为 8,192 字节。尚未验证安装后的编译状态或冷启动收益。
- ARM64 同为 API 29 的两份 R8 样本相差 17,926,004 字节，涵盖共享库、内核编译参数及 Geo 压缩的共同变化。API 26 的 DEX 使用 ZIP 压缩，API 29 的 DEX 未压缩，还相差一份转发库，不能归因为同一优化。[API 28 正式签名包](#062-更新发布)已单独测量。
- 另外构造三份清单为 API 26、使用原有高版本内核的反例，均被拒绝。三者均有高于 26 的 Android 编译标记，ARMv7 另有 PT_TLS。只看动态符号表时三份的必需导入均无缺失。
- API 29 包若按更低平台检查，ARMv7 与 x86_64 备用库缺少 `__tls_get_addr@LIBC_Q`。ARM64 同样包含 ELF TLS，只看未定义符号时看不到这一点。

</details>

### 早期 ARM64 体积对照

<details>
<summary>ARM64 双库与共享库实验</summary>

按 [Compose 构建与迁移包](#compose-构建与迁移包)中的 `android_compact.py` 命令生成共享库，保留日常 Dev 原有的双库 AAR。Gradle 测量构建使用独立包名 `app.clashlite.android` 和调试证书，启用 R8 与资源压缩。它不能与正式版升级参数共用，不参与发布。两个变体输出文件同名，须立即另存。

```powershell
$apk = 'android/app/build/outputs/apk/measure/app-measure.apk'
foreach ($mode in 'twin', 'shared') {
    $params = @('-PclashLiteMeasureDev=true')
    if ($mode -eq 'shared') { $params += '-PclashLiteSharedCore=.local/shared/libconcord.so' }
    & .\android\gradlew.bat -p android @params :app:assembleMeasure
    if ($LASTEXITCODE) { throw "Gradle failed ($mode)" }
    $saved = ".local/shared/$mode.apk"
    Copy-Item -LiteralPath $apk -Destination $saved
    python -B scripts/android_audit.py --compose --declared-range $saved
    if ($LASTEXITCODE) { throw "Audit failed ($mode)" }
}
```

对照样本使用 ARM64、minSdk 29、targetSdk 36、Concord v0.1.1+3。以下单位为 APK 内实际占用字节，含 ZIP 与签名开销。

| 构成 | 双库 Dev | 共享库与压缩 Geo Dev |
| --- | ---: | ---: |
| 原生库 | 36,709,751 | 20,568,525 |
| Geo | 5,139,276 | 3,354,491 |
| DEX | 2,777,348 | 2,777,348 |
| res 与资源表 | 187,132 | 187,132 |
| 签名块 | 8,192 | 8,192 |
| 其余资源、元信息及 ZIP | 76,848 | 76,847 |
| 合计 | 44,898,547 | 26,972,535 |

两包相差 17,926,012 字节。逐项解压后仅 CLI、移动内核、含摘要的 Rust 桥及两份 Geo 不同。DEX、界面资源、Baseline Profile 和元数据匹配。两份 CLB1 均通过 Rust 原始数据比对。APK SHA-256 依次为 `3a6866bc2561a1e005c062c7ba4af573aa6dd6f5d086ac832aec41903d1a056a`、`e89286a8c54e5d0db75244b9b94b4f9f40b3f39d2312b45594921a68910680c9`。

表中共享库样本只作 Dev 对照。切回日常构建时移除测量参数并重新执行 `:app:assembleDebug`。首次加载、CLI 配置校验、JNI 启停、迁移、应用分流与重连均需在真机复核。正式版体积另计。

</details>

### Dev 二次压缩

<details>
<summary>独立 Dev 包的二次压缩命令与结果</summary>

使用 Android SDK Build Tools 自带的 Zopfli 重压缩。命令只用于标准 Android 调试密钥签名的独立 Dev 包。保留原包，不可将二次压缩的未签名文件作为安装包。正式版若采用这一工序，应在最终签名前完成。

```powershell
$bt = Join-Path $env:ANDROID_HOME "build-tools/35.0.0"
$src = ".local/shared-apk/Clash Lite.apk"
$dst = ".local/shared-packed/Clash Lite.apk"
New-Item -ItemType Directory -Force ".local/shared-packed" | Out-Null
& "$bt/zipalign.exe" -f -z 4 $src .local/shared-packed/aligned.zip
if ($LASTEXITCODE) { throw "Compression failed" }
& "$bt/apksigner.bat" sign --ks "$env:USERPROFILE/.android/debug.keystore" --ks-key-alias androiddebugkey --out $dst .local/shared-packed/aligned.zip
if ($LASTEXITCODE) { throw "Debug signing failed" }
& "$bt/apksigner.bat" verify --print-certs $dst
if ($LASTEXITCODE) { throw "Verification failed" }
& "$bt/zipalign.exe" -c 4 $dst
if ($LASTEXITCODE) { throw "Alignment failed" }
python scripts/android_audit.py --compose --declared-range $dst
```

对比两份 APK 的调试证书、条目清单与所有解压后字节。重压缩改变了压缩流、签名块和整包 SHA-256，应重新生成校验文件。

</details>

[返回目录](#clash-lite-android)
