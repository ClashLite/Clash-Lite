# Android 体积、内存、滚动和耗电复测

设备只安装独立 Dev 身份的测试包。记录 git 提交、构建参数、系统版本、屏幕刷新率、网络和设备温度。对比组保持 APK 摘要相同。发行参数测量和日常 Dev 基线分开记录。采集脚本只读 Dev 状态，不开关 VPN，也不重置系统统计。

## 发布前验收

以下八项在准备发布时单独验收。当前 Dev 的最低系统为 Android 10。构建低版本实验包仅证明可打包。

| 状态 | 编号 | 检查项 | 验收条件 | 原项 |
| --- | --- | --- | --- | --- |
| [ ] | R01 | 构建矩阵与 CI | 按 ABI 核对资源、原生库、打包、压缩、摘要及产物。ARM64 首发，其他架构分别验证。获准触发 CI 后单独记录 | A1–A5 |
| [ ] | R02 | 正式签名和版本 | 正式包 `app.clashlite` 对比 0.1.2 证书，版本码高于已发布最高值。Dev 与正式版隔离，仓库无私钥 | G1 |
| [ ] | R03 | 无损迁移 | 隔离环境旧版加密订阅、节点、分流、主题和语言免卸载升级。验证幂等、失败回滚和外部规则重试 | G2 |
| [ ] | R04 | Android 8 兼容 | API 26–28 分开核对 Compose、JNI、内核、TUN 与包名能力。无能力时有明确降级，未经实测不宣称支持 | G5 |
| [ ] | R05 | 包体 | ARM64 Release 目标 ≤ 30 MB。列出库、资源、Geo 和签名占比，记录 R8、资源压缩、分 ABI 与 Baseline Profile 状态 | H1 |
| [ ] | R06 | 内存 | 同包按进程记录后台代理 PSS 目标 ≤ 40 MB，开窗目标 ≤ 100 MB，含内核。重绑不重复加载 | H2、H3 |
| [ ] | R07 | 帧率 | 120 与 1,200 节点单双列，记录 Perfetto 帧时间、卡顿与刷新率，目标流畅 60 FPS 和高刷适配 | H4 |
| [ ] | R08 | 耗电 | 同一设备和测试时长，对比断开、后台空闲、持续传输，记录温度、流量与电量 | H5 |

## 0.6.2 更新发布

| 顺序 | 核对项 | 通过条件 |
| --- | --- | --- |
| 1 | 版本 | 从主仓库 `android` 分支准备 Compose 代码。正式发布在 `main` 核对发布计划为 `v0.6.2`。分支版本已是 0.6.2，直接再升一次补丁号会得到 0.6.3 |
| 2 | 构建 | 使用正式身份 `app.clashlite`、版本码 8、0.1.2 同一签名。复核 R01–R08。现有 NSH 检查包、独立 Dev 和体积测量包均不用于迁移 |
| 3 | 覆盖升级 | 旧 ARM64 包最低 API 26，当前正式候选配置最低 API 29。旧更新器不检查系统下限。先解决 26–28 兼容并逐版实测，再向旧客户端开放。隔离环境用合成订阅验证安装拒绝重试、免卸载迁移、重启及实际回包 |
| 4 | 同一份 APK | 从主仓库构建并签名一次。把 `ClashLite-0.6.2-android-arm64-v8a.apk` 同时放到 `ClashLite/Clash-Lite` 和 `ClashLite/ClashLite-Android` 的 `v0.6.2` 稳定发布中。旧仓库说明链接指向主仓库对应源码。分别回读两处 APK 和摘要 |
| 5 | 官网和客户端 | 官网下载优先主仓库。合并清单，检查新旧两个入口、版本和最低系统要求。0.1.x 从旧仓库升级一次，0.6.2 后从主仓库更新。旧仓库保留最后一次发布，后续只更新主仓库 |

以下命令只做本地核对。将公开 0.1.4 放在 `baseline`，两处回读的同名 APK 分放在 `primary` 和 `legacy`，主仓库摘要文件放入 `primary`。从官网取得当前完整的 `current.json`。成品签名与系统兼容性须单独检查，生成清单只比对文件名、长度与 SHA-256。

```powershell
$name = "ClashLite-0.6.2-android-arm64-v8a.apk"
./scripts/check-android-upgrade.ps1 -ApkOnly -BaselineApk "baseline/ClashLite-0.1.4-android-arm64-v8a.apk" -CandidateApk "primary/$name"
python scripts/update_manifest.py --android --tag v0.6.2 --dir primary --legacy-apk "legacy/$name" --notes changes.md --merge current.json --output candidate.json
```

后续 Android 版本省略 `--legacy-apk`，仍合并官网完整清单，保留旧仓库 0.6.2 的固定地址。官网同步后用 `python scripts/update_manifest.py --android --tag v0.6.2 --expected candidate.json --verify-live https://clashlite.github.io/ClashLite-web/update.json` 复核本次迁移清单。

## 包体与系统兼容性

```powershell
python scripts/android_audit.py ".local/validated/arm64-v8a/Clash Lite.apk"
```

按 ZIP 条目压缩后字节数计，安装包总量包含签名和 ZIP 元数据。字体为独立资源条目，编入原生库的字体随库统计。对照本机 NDK API 26–29 的直接依赖导出表，静态检查不验证间接依赖、动态加载、Java API、内核回调或实机启动。保留 Android 10 下限，应用归属依赖 API 29。低版本另需核对隧道库的 ELF TLS、更新包签名接口及网络行为。

## 可选的共享内核与离线资源压缩

默认打包仍使用独立 CLI 和移动内核。对比构建使用同一锁定版本 Concord 的新副本，将 CLI 和移动接口编入同一个动态库。CLI 仍由独立进程启动，两个进程的可写状态不会共享。需要仓库指定的 Android NDK、NSH 工具链和 Python brotli。输出及同级的 -build 临时目录应是新路径。

```powershell
python scripts/android_compact.py --source .local/concord-src --abi arm64-v8a --out .local/shared
if ($LASTEXITCODE) { throw "Shared engine build failed" }
$env:CLASHLITE_CONCORD_SHA256 = (Get-FileHash .local/shared/concord).Hash.ToLowerInvariant()
python scripts/android.py prepare --abi arm64-v8a --concord .local/shared/concord --compact-geo
if ($LASTEXITCODE) { throw "Bundle preparation failed" }
python scripts/android.py build --abi arm64-v8a --out .local/shared-apk
```

若已编译共享库，可用 `--library PATH_TO_LIBCONCORD_MOBILE_SO` 替代 `--source` 单独构建启动器。CLI 摘要只覆盖启动器，需另存共享库与 APK 摘要。压缩 Geo 采用 CLB1 标记、四字节大端原始长度和 Brotli 数据。应用限制展开大小为 64 MiB，再按原始资源摘要验证，验证完成后才替换文件。普通包也支持未压缩资源。

分别复测首次启动、旧数据目录重启、离线 Geo、订阅校验、脚本扩展、普通 VPN、按应用分流和双栈 DNS。通过前保留默认构建路径。实验和常规构建共用 AAR 目录，切换前重新运行 prepare，避免串包。

### Compose 单架构与低版本复核

准备好锁定版本的 Concord 源码副本、[构建环境](android-compose-qa.md)及对应 Rust 标准库。日常 `android/libs` 已含核对过的原版 Geo 和备用转发 AAR。下列构建单独生成 CLI 和移动库，不会替换日常 Concord AAR。仅 Dev 支持 26 和 29 两种最低版本。

```powershell
$targets = [ordered]@{
    'arm64-v8a' = 'aarch64-linux-android'
    'armeabi-v7a' = 'armv7-linux-androideabi'
    'x86_64' = 'x86_64-linux-android'
}
foreach ($abi in $targets.Keys) {
    python -B scripts/android.py build-concord --source .local/concord-src --runtime-dir .local/matrix --abi $abi
    if ($LASTEXITCODE) { throw "Concord $abi" }
    $cli = ".local/matrix/$($targets[$abi])/release/concord"
    $build = if ($abi -eq 'arm64-v8a') { 'android/app/build' } else { "android/app/build/abi/$abi" }
    foreach ($api in 29,26) {
        & .\android\gradlew.bat -p android "-PclashLiteAbi=$abi" "-PclashLiteMinApi=$api" "-PclashLiteConcord=$cli" :app:assembleDebug
        if ($LASTEXITCODE) { throw "Gradle $abi $api" }
        $saved = ".local/matrix/dev-$abi-$api.apk"
        Copy-Item -LiteralPath "$build/outputs/apk/debug/app-debug.apk" -Destination $saved
        python -B scripts/android_audit.py --compose --declared-range $saved
        if ($LASTEXITCODE) { throw "Audit $abi $api" }
    }
}
```

- 构建任务核对单一架构、原生库摘要、JNI 导出、DEX 版本和离线资源摘要。锁定的两份 Geo 以原文或 CLB1 压缩方式打包，均比较还原后的摘要。
- 审核脚本从 APK 清单获取最低 API，保留 26 至 29 四行依赖结果。加 `--declared-range` 时只要求声明范围内的必需符号齐全。省略它会同时检查更低版本的必需符号。运行时使用的第三方库也检查 16 KiB LOAD 对齐和 NDK 目标。
- Android 8、8.1 和 9 使用 Concord 接管 TUN，不打包声明最低 API 29 的备用转发库。26 版不能仅调低清单下限。AArch64 的 TLS 描述符可能没有未解析符号，应检查 PT_TLS 和 Android 编译版本标记。参见 [Android ELF TLS 支持](https://android.googlesource.com/platform/bionic/+/HEAD/android-changes-for-ndk-developers.md#elf-tls-available-for-api-level-29) 与 [DEX 版本](https://source.android.com/docs/core/runtime/dex-format)。
- x86_64 的 AndroidX 路径库标记节按 2 字节对齐，LLVM 直接解析会告警。回退读取 `.note.android.ident` 的完整十六进制数据，验证节名、偏移、长度、Android 标识及类型，样本为 API 21。无法识别的库列入 `unknown_build_api_libraries`，不得以空值推断支持。
- 原生依赖通过后仍要复核各系统的进程冷启动、TUN 交接、包名能力降级、授权与更新。静态结果不能代替设备结果。

### 单架构对照结果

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
- ARM64 同为 API 29 的两份 R8 样本相差 17,926,004 字节，涵盖共享库、内核编译参数及 Geo 压缩的共同变化。API 26 的 DEX 使用 ZIP 压缩，API 29 的 DEX 未压缩，还相差一份转发库，不能归因为同一优化。正式签名包及其体积目标仍待验证。
- 另外构造三份清单为 API 26、使用原有高版本内核的反例，均被拒绝。三者均有高于 26 的 Android 编译标记，ARMv7 另有 PT_TLS。只看动态符号表时三份的必需导入均无缺失。
- API 29 包若按更低平台检查，ARMv7 与 x86_64 备用库缺少 `__tls_get_addr@LIBC_Q`。ARM64 同样包含 ELF TLS，只看未定义符号时看不到这一点。

### 早期 ARM64 体积对照

先按上文第一条 `android_compact.py` 命令生成共享库，保留日常 Dev 原有的双库 AAR。Gradle 测量构建使用独立包名 `app.clashlite.android` 和调试证书，启用 R8 与资源压缩。它不能与正式版升级参数共用，不参与发布。两个变体输出文件同名，须立即另存。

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

共享库在此路径仅供 Dev 对照。切回日常构建时移除测量参数并重新执行 `:app:assembleDebug`。首次加载、CLI 配置校验、JNI 启停、迁移、应用分流与重连均需在真机复核。正式版体积另计。

### Dev 二次压缩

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
python scripts/android.py inspect --abi arm64-v8a --out .local/shared-packed
python scripts/android_audit.py $dst
```

对比两份 APK 的调试证书、条目清单与所有解压后字节。重压缩改变了压缩流、签名块和整包 SHA-256，应重新生成校验文件。

## 内存和耗电

将 adb 加到当前终端 PATH，确认设备已授权。每个场景先稳定一分钟，记下包名、隧道状态、合成订阅和测试节点。脚本按应用 UID 纳入主进程、服务和 CLI，分别输出各进程和合计 PSS。

```powershell
python scripts/android_metrics.py capture --serial SERIAL --seconds 30
```

- 分别记录首页前台、锁屏、返回桌面、划掉任务四种状态。每次测量前后用隔离测试应用验证同一个出口标记，进程消失、替换或连接中断单列。
- 对比断开、代理空闲、固定速率传输三个场景。保持网络、亮度、屏幕状态一致。使用已配置的无线调试或独立功耗仪，避免 USB 供电影响。每组至少 30 分钟，重复三轮，记录设备总电量变化、应用单核 CPU 百分比和 APK 唤醒次数增量。
- 供电中、电量计不可用、进程替换、统计重置或系统不开放计数器时，相关字段可能为 null。设备电量差包含系统负载，不能直接归为应用耗电。APK wakeups 不覆盖所有内核唤醒。参考 [Android dumpsys](https://developer.android.com/tools/dumpsys)。

## 服务进程边界

Compose Dev 由主进程绘制页面，服务进程 `:vpn` 运行 `CoreService`、系统 VPN、通知和磁贴。旧 NSH 对照版的单进程结论单列。测试前用 [应用清单](../android/app/src/main/AndroidManifest.xml) 和设备上的进程名核对构建路径。

- 主进程通过 [ServiceClient](../android/app/src/main/java/app/clashlite/android/ServiceClient.kt) 绑定非导出的 [CoreService](../android/app/src/main/java/app/clashlite/android/CoreService.kt)。核对调用 UID、绑定代次和分页版本。整组节点按 48 项分页。二维码扫描单独传递有限尺寸的亮度数据。
- 服务加载 Rust，持有控制器、系统 TUN、套接字保护和应用归属回调。内核按当前路径在服务进程内运行或另启 CLI。记录同一 UID 下主进程、服务、CLI 和临时工作进程的 PSS，分项比较 Java、Native Heap、Graphics 及共享库。
- 解绑后停止界面采样。共享会话在挂起时忽略迟到的连接、规则和节点源结果，保留通知所需的分组。运行 `cargo test --locked -p clashlite --lib mobile_background_discards` 复核内存中的 1,200 条连接和规则。图形资源与总内存另用设备实测。
- 回收主进程前后分别从两个 QA 应用验证出口，重绑后核对新快照、通知、内核实例和 TUN。服务进程退出、系统撤销授权和主动断开分别记录，排查界面显示断开但系统仍有隧道的情况。

## 滚动

### Compose 双列分页样本

2026-12-30，M261DB，Android 17，ARM64，独立 Debug `b3914f21`。仅两个 QA 应用接入 Dev VPN。使用本机 `/matrix-1200.yaml`，先切换到第二个组，部分测速后取消。逐次执行列表滚动和“查看更多”，每页 48 条。25 个计数快照均保留当前节点。1,152 条时有一次未取得有效界面快照，确认仍停在原页后重试，最后看到第 1,200 个节点。切到倒数第二个节点后，两个 QA 应用的首域名回包都从 91 变成 90。

| 列表已加载 | UI PSS（KiB） | VPN PSS（KiB） | 两进程合计（KiB） |
| --- | ---: | ---: | ---: |
| 48 | 132,692 | 84,880 | 217,572 |
| 240 | 137,352 | 81,451 | 218,803 |
| 624 | 147,373 | 81,602 | 228,975 |
| 960 | 142,239 | 81,193 | 223,432 |
| 1,200 | 146,273 | 81,357 | 227,630 |

开始滚动时只清零独立 Dev 的 `gfxinfo` 计数。系统报告 6,498 帧、336 帧卡顿（5.17%），帧耗时 P50 为 14 ms、P95 为 48 ms、P99 为 61 ms。采样包含逐页加载、停顿和自动化操作。内存高于目标。该样本用于复现与优化，R06 和 R07 仍需优化构建、相同设备及连续手势的独立复测。证据保存在本地 `.local/v34/m80-*.log` 和 m81。

### 连续滚动复测

```powershell
python scripts/android_metrics.py fixture 120 | Set-Content -Encoding ascii .local/nodes120.yaml
python scripts/android_metrics.py fixture 1200 | Set-Content -Encoding ascii .local/nodes1200.yaml
python scripts/android_metrics.py capture --serial SERIAL --seconds 12 --trace .local/single.trace
python scripts/android_metrics.py frames .local/single.trace --processor PATH_TO_TRACE_PROCESSOR_SHELL
```

使用支持 [FrameTimeline](https://perfetto.dev/docs/data-sources/frametimeline) 的设备和本地 Perfetto 工具。导入对应合成文件，展开 QA 组，先预热一次，再分别测单列与双列。每组以相同的距离和速度连续往返滑动，记录操作时间和刷新率，每轮使用不同的 trace 路径。文件可能含其他应用的图层名，只在本地保留。

通过 Dev 进程或图层关联 SurfaceFlinger 显示帧，按显示令牌合并重复图层。首尾呈现时间之差用于计算平均帧率，P95 使用相邻呈现间隔的最近秩。滑动停顿会拉低平均值。缓冲堆积、呈现迟到和应用错过截止时间分列，帧标记可能重叠。无有效帧时测量失败。
