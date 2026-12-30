# Android 分流复核

| 场景 | 入口 | 判据 |
| --- | --- | --- |
| 离线断言 | `python -B -m unittest scripts/test_android_routes.py scripts/test_android_metrics.py` | 拒绝意外 UID、网络切换、过期日志、缺失回包、半程传输与无效耗电差值 |
| 桌面 Concord | `python -B android/tests/verify_routes.py <本地锁定版本的可执行文件>` | 临时配置与回环监听器。比较应用、网站、直连、IPv4、IPv6、原订阅、国内和回国策略 |
| 手机测试包 | `python -B android/tests/build_probes.py` | 只构建并验证独立的 Alpha、Beta，两个包使用同一 DEX。API 26–28 等待网络就绪，API 29 起另等系统解除阻塞 |
| 编辑器过期确认 | 见[真机编辑器回归](#真机编辑器回归) | 关闭页面、重开编辑器后，原预览均不得提交。旧页面的关闭请求不得释放新会话 |
| 共享 UID | `python -B android/tests/build_probes.py --shared-uid` | 另建 twinone、twintwo。两者只声明共同的测试 UID，不覆盖 Alpha、Beta。先核对手机实际分配的 UID，系统拒绝时保留未验证状态 |
| 共享接管 | `verify_device.py --shared-uid --serial <设备> routes 90,91,92 90,91,92` | 仅接管这对 QA 应用。使用把三个测试域名分别指向 AppExit、WebExit、直连的规则。两包共用 UID 时不能推断发包者，两边都要核对网站规则回包。其他包共用该 UID、仅一方绕过或实际网络变化均失败 |
| 旧数据样本 | `python -B android/tests/build_probes.py --migration` | 只生成 `app.clashlite.qa.migration` 的版本码 7 测试包。没有网络权限，使用系统密钥库在空的测试空间里写入合成订阅、两版历史、分流和显示偏好。检测到已有数据时拒绝覆盖 |
| 基础回包 | `verify_device.py --serial <设备> routes 90,90,92 91,91,92` | 使用 a.yaml。Alpha 进程命中 AppExit，Beta 命中 WebExit。direct.test 均由直连监听器响应 |
| 受控双栈 | `verify_device.py --serial <设备> resolver dual dual` | 在受控 DNS 和双栈设置下核对 resolver.home.arpa 的 A 和 AAAA。只返回文档网段，查找失败不能算成功 |
| 智能规则 | `verify_smart.py --serial <设备> --tun 92 90` | 使用 smart-a.yaml 与国内优先。原订阅应为 91、91，回国优先为 90、92。可用 `--beta 91 91` 单独指定第二个应用 |
| 界面流量 | `verify_device.py --serial <设备> traffic bulk bypass` | 只接管 Alpha，发送和接收各 2 MiB，比对每个块。Beta 必须在接管范围外 |
| 节点与帧率 | `/matrix-12.yaml`、`/matrix-120.yaml`、`/matrix-1200.yaml` | 第一个分组和规则目标不同，含长名称、6 个地区、手动和自动组。按实际回复验证选择，保留超时节点用来检查筛选 |

迁移样本使用单独包名和 Android 调试证书，不能直接覆盖正式版或 Dev。安装专用样本后，用同一测试身份的代码覆盖升级。每轮都先核对包名、签名、版本码与应用 UID。以下命令只写入该样本自身的空数据目录，第二次运行会拒绝覆盖。将 `normal` 改为 `history` 会让第二条历史记录引用错误的订阅，用于验证重试和跳过历史。

```powershell
adb -s $serial shell am instrument -w -r -e scenario normal app.clashlite.qa.migration/qa.fixture.LegacySeed
```

手机脚本从 `android/tests` 目录用 Python 执行。仅在获准的独立 Dev 和两个合成测试包上，使用 `route_fixture.py` 的回环服务和本次测试专用的同端口 ADB reverse 映射（19280–19284）。先核对测试设备、已加载的合成订阅、VPN 所有者和实际接管 UID。系统不能提供足够信息时停止，不放宽范围。脚本不会安装应用或开启 VPN。结束时关闭测试连接和服务，只移除本次创建的映射。

`--foreground` 单独核对前台首包。未传 `--tun` 的智能规则脚本只测混合端口。桌面进程规则、混合端口、手机探针和真机界面分开记录，见[验收表](../../docs/android-compose-qa.md)。

## 真机编辑器回归

在一台只使用合成数据的独立 Dev 上执行。先导入仅有 AppExit、WebExit 的本机订阅，按这个顺序建立名为 QA-Edited 的编辑副本。让该副本处于编辑器的选中状态，关闭 VPN。测试包的签名需要与调试版一致，运行时会重启调试版进程。

~~~powershell
.\android\gradlew.bat -p android :app:assembleDebugAndroidTest
adb -s $serial install -t -r android/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk
adb -s $serial shell am instrument -w -r -e fixture QA-Edited app.clashlite.android.test/app.clashlite.android.EditorCheck
~~~

只有同时返回 editor=PASS 与 INSTRUMENTATION_CODE 为 -1 才算通过。结束后仅移除本次安装的 app.clashlite.android.test。回归使用同一个私有 Binder 和 Rust 服务，用复制节点生成预览。仅在测试应用标识、调试权限、编辑副本名和两个合成节点均匹配时才尝试过期提交。报告只记录阶段，不含配置或地址。
