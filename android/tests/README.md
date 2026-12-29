# Android 分流复核

| 场景 | 入口 | 判据 |
| --- | --- | --- |
| 离线断言 | `python -B -m unittest scripts/test_android_routes.py scripts/test_android_metrics.py` | 拒绝意外 UID、网络切换、过期日志、缺失回包、半程传输与无效耗电差值 |
| 桌面 Concord | `python -B android/tests/verify_routes.py <本地锁定版本的可执行文件>` | 临时配置与回环监听器。比较应用、网站、直连、IPv4、IPv6、原订阅、国内和回国策略 |
| 手机测试包 | `python -B android/tests/build_probes.py` | 只构建并验证独立的 Alpha、Beta，两个包使用同一 DEX。API 26–28 等待网络就绪，API 29 起另等系统解除阻塞 |
| 基础回包 | `verify_device.py --serial <设备> routes 90,90,92 91,91,92` | 使用 a.yaml。Alpha 进程命中 AppExit，Beta 命中 WebExit。direct.test 均由直连监听器响应 |
| 受控双栈 | `verify_device.py --serial <设备> resolver dual dual` | 在受控 DNS 和双栈设置下核对 resolver.home.arpa 的 A 和 AAAA。只返回文档网段，查找失败不能算成功 |
| 智能规则 | `verify_smart.py --serial <设备> --tun 92 90` | 使用 smart-a.yaml 与国内优先。原订阅应为 91、91，回国优先为 90、92。可用 `--beta 91 91` 单独指定第二个应用 |
| 界面流量 | `verify_device.py --serial <设备> traffic bulk bypass` | 只接管 Alpha，发送和接收各 2 MiB，比对每个块。Beta 必须在接管范围外 |
| 节点与帧率 | `/matrix-12.yaml`、`/matrix-120.yaml`、`/matrix-1200.yaml` | 第一个分组和规则目标不同，含长名称、6 个地区、手动和自动组。按实际回复验证选择，保留超时节点用来检查筛选 |

手机脚本从 `android/tests` 目录用 Python 执行。仅在获准的独立 Dev 和两个合成测试包上，使用 `route_fixture.py` 的回环服务和本次测试专用的同端口 ADB reverse 映射（19280–19284）。先核对测试设备、已加载的合成订阅、VPN 所有者和实际接管 UID。系统不能提供足够信息时停止，不放宽范围。脚本不会安装应用或开启 VPN。结束时关闭测试连接和服务，只移除本次创建的映射。

`--foreground` 单独核对前台首包。未传 `--tun` 的智能规则脚本只测混合端口。桌面进程规则、混合端口、手机探针和真机界面分开记录，见[验收表](../../docs/android-compose-qa.md)。
