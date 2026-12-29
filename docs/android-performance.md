# Android 体积、内存、滚动和耗电复测

设备只安装独立 Dev 身份的测试包。记录 git 提交、构建参数、系统版本、屏幕刷新率、网络和设备温度。对比组保持 APK 摘要相同。发行参数测量和日常 Dev 基线分开记录。采集脚本只读 Dev 状态，不开关 VPN，也不重置系统统计。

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

### Compose 体积对照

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
    python -B scripts/android_audit.py --compose $saved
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

当前 Activity 与 VpnService 共用进程。隧道描述符、受保护套接字、UID 查询、服务状态及通知回调均在这个进程中传递。普通配置使用 CLI 和 hev，应用规则或启用 DNS 的配置把系统 TUN 交给移动内核。进后台时停止界面采样，启动阶段的唤醒锁最多持有 30 秒，建立成功或清理时立即释放。保留前台服务的通知更新。

只在清单增加 `:vpn` 会让 JNI 回调进入另一份进程状态，界面看不到真实隧道，旧描述符编号也无法跨进程使用。若实测划掉界面后图形资源未回收，先在独立 Dev 变体分离服务，按以下边界逐项验收。

- 服务独占系统 TUN、Concord、规则、解析器、应用归属回调、连接计数和通知。服务入口不得初始化 NSH 窗口或 UI 线程。界面进程只保留页面和编辑草稿。
- 使用应用内非导出的 Binder 接口传递版本化命令和小型状态快照。以连接代号丢弃过期回调。只传配置标识，不通过 Binder 复制整份 YAML、Geo 或节点列表。确需跨进程传文件时通过 ParcelFileDescriptor 传递所有权。
- 界面解绑后停止 UI 事件和流量采样。重新绑定先拉快照，再按序号补更新。界面进程被回收时，两个探针应保持各自出口。服务进程死亡时停止显示已连接，按系统授权与用户选择恢复。
- 同一设备对比拆分前后的 UI、VPN、CLI 合计 PSS 和冷启动时间。单列私有脏页和共享库占比，检查文件映射是否重复。仅有前台进程 PSS 降低不能证明总内存下降。拆分是否启用取决于重连、分流、耗电及总内存实测。

## 滚动

```powershell
python scripts/android_metrics.py fixture 120 | Set-Content -Encoding ascii .local/nodes120.yaml
python scripts/android_metrics.py fixture 1200 | Set-Content -Encoding ascii .local/nodes1200.yaml
python scripts/android_metrics.py capture --serial SERIAL --seconds 12 --trace .local/single.trace
python scripts/android_metrics.py frames .local/single.trace --processor PATH_TO_TRACE_PROCESSOR_SHELL
```

使用支持 [FrameTimeline](https://perfetto.dev/docs/data-sources/frametimeline) 的设备和本地 Perfetto 工具。导入对应合成文件，展开 QA 组，先预热一次，再分别测单列与双列。每组以相同的距离和速度连续往返滑动，记录操作时间和刷新率，每轮使用不同的 trace 路径。文件可能含其他应用的图层名，只在本地保留。

通过 Dev 进程或图层关联 SurfaceFlinger 显示帧，按显示令牌合并重复图层。首尾呈现时间之差用于计算平均帧率，P95 使用相邻呈现间隔的最近秩。滑动停顿会拉低平均值。缓冲堆积、呈现迟到和应用错过截止时间分列，帧标记可能重叠。无有效帧时测量失败。

## 后台服务边界

当前 Activity 和 VpnService 同进程。普通代理另启 CLI，按应用识别时用进程内 Concord。界面退后台后由服务维护通知速率，界面可见性由 UiLifecycle 回传。停止显示后，已发出的连接、规则和节点源查询仍可能返回。回调在写入界面缓存前检查挂起状态，保留通知需要的分组。恢复时重新同步页面，不在后台排队重绘。运行 `cargo test --locked -p clashlite --lib mobile_background_discards` 可验证 1,200 条连接和规则在停止、迟到回调、恢复三个阶段的行为。这个测试不测量图形资源和进程 PSS。

若后台合计 PSS 超标，先比较 Java、Native Heap、Graphics、共享库及子进程分项。拆出 :vpn 时，服务应成为唯一配置写入方及内核持有者。界面只保留 Binder 代理，重连后先读带代次的状态快照，再订阅增量。大配置通过私有文件描述符传输，界面退出时解除监听，通知和磁贴继续发往服务。只改 Manifest 进程名会让 JNI 单例分离，可能重复启动内核。拆分前后均需复测首次授权、断线重连、系统撤销、杀界面、通知操作和规则重载。
