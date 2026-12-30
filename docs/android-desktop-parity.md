# Android 与桌面端功能对照

[开发清单](android-compose.md) · [测试记录](android-compose-qa.md) · [包体和性能](android-performance.md)

下表对照同一提交的 [桌面页面](../src/ui/pages)、[桌面扩展](../src/ui/features)、[Android 入口](../crates/clashlite-android-ffi/src/api.rs)和 [Compose 页面](../android/app/src/main/java/app/clashlite/pages)。勾选表示该行写明的**调用链核对**已完成。真机测试按包摘要、设备、操作和实际回包单独记录。

## 业务操作

| 复核 | 清单 | 桌面操作 | Android 调用与边界 |
| --- | --- | --- | --- |
| [x] | M07、M09 | `Import`、`Paste` | 文件、分享、二维码、链接经确认进入同一订阅服务。大文件从系统选择器流式写入私有目录 |
| [x] | M07 | `Update`、`UpdateAll`、`UpdateMany` | 手动、批量及只重试失败项。取消走 `Message::CancelUpdates`，定时刷新由服务调度 |
| [x] | M07 | `Merge`、`Select`、`Remove`、`UndoRemove` | 合并重名节点、订阅切换、删除与撤销。按删除编号核对同名订阅、重复删除和写入失败，服务清理文件前必须先保存 |
| [x] | M07、M10 | `RestoreVersion`、`SaveVersionAs`、`SaveLocalCopy` | 版本使用实际摘要，远程订阅可复制为本地文件。原始链接默认遮蔽 |
| [x] | M07 | `SaveLocal`、`SaveDraftAs` | 文档按页读写，使用原文摘要防止覆盖并发修改。复用桌面换行、差异、校验、历史和回退逻辑 |
| [x] | M07、M10 | `Reorder`、`Patch`、`Edit` | 订阅顺序、补丁、名称与更新参数走 `profile_options`。核对[代理更新、实际出口和冷启动](android-compose-qa.md#订阅编辑撤销与冷启动) |
| [x] | M01、M02 | `Route`、`Site`、`Retarget`、`ConvertSiteToApp` | 应用、网站、连接和原规则选择同一套目标，按订阅与版本提交。[同名隔离、失效保护和精确包名查询](android-compose-qa.md#应用目录与规则变更)在共享服务和目录层验证。接管名单在系统 VPN 层独立生效 |
| [x] | M01、M10、M13 | `Custom`、`Smart`、`RefreshSmart` | 自建分组、链式代理与智能分流走路由服务。按国内、回国、原规则分别核对 |
| [x] | M11、M13 | `Refresh`、`Mode`、`Select`、`Unpin` | 读取组、模式切换、手选和取消固定。自动选择与负载均衡属于代理组，和全局、规则、直连分开 |
| [x] | M04、M13 | `Delay`、`NodeDelay`、`CancelDelay`、`ToggleFavorite` | 组测速、单节点测速、取消与收藏。界面分页，结果来自共享服务 |
| [x] | M07、M13 | `Providers`、`UpdateProvider` | 由 `session::provider_view`、`session::begin_provider_update` 发给内核。手机节点源与规则集提示仍待复核 |
| [x] | M07、M10 | `ReadVersion`、`RenderConfig` | 历史版本与当前配置只读预览。当前订阅在内核停止时也可生成预览 |
| [x] | M10 | `StageBackup`、`RestoreBundle`、`Feature` | 共享归档、WebDAV 与迁移。文件出入采用系统文档授权，不暴露桌面目录操作 |
| [x] | M04、M15 | `Bandwidth`、`Connections`、`CloseConnections` | 共享流量测试和连接管理。日志保留来源、级别、暂停帧、查询和导出。诊断另做脱敏 |

## 设置及平台差异

| 复核 | 清单 | 桌面端 | Android 处理 |
| --- | --- | --- | --- |
| [x] | M03、M16 | `MixedPort`、`Fallback`、`Ipv6`、`Sniffer`、`GeoDays`、`Probe` | 使用共享偏好。运行和交接期间端口锁定。Geo 更新与重置通过 `GeoRequest` |
| [x] | M10、M18 | `Vault`、`AutoUpdateCheck`、`UpdateChannel`、`UpdateMirror` | 共享持久化，平台处理密钥、下载及安装。Dev 不提供正式安装入口 |
| [x] | M11、M12 | `Dashboard`、`Open`、`Theme`、`Accent`、`Language`、`SettingsCards`、`SettingsOpen` | 移动首页按设计固定，启动页、主题、颜色和语言走 Android 偏好。桌面卡片排列及折叠状态不搬到手机 |
| [x] | M15 | `CoreLog` | 区分日志列表级别过滤与内核日志采集。列表筛选仅影响展示，不能作为已更改内核日志级别的证据 |
| [x] | M16、M17 | `StartupProxy`、`AllowLan`、`FailClosed`、`Bypass` | 桌面系统代理、局域网监听与系统代理故障保护不显示。手机使用 Android VPN、系统设置及开机提醒 |
| [x] | M17 | `GlobalShortcuts`、`Shortcut`、`ResetShortcuts`、`SilentStart`、`KeepInDock` | 桌面窗口、托盘和全局热键转为系统磁贴、通知和后台服务，UI 进程可释放 |
| [x] | M16、M19 | `SecureDns`、`AutoRestart`、`Reset`、`QuickRepair` | 加密默认上游优先于智能 DNS，自定义优先于两者。快速修复只操作本地内核。Android 重置只还原网络和测速，不重置订阅、计划或密钥。异常重试不重获 VPN。系统回收仍需真机另验 |

## 需单独核对的编辑器

| 复核 | 清单 | 桌面模块 | 复核点 |
| --- | --- | --- | --- |
| [x] | M07、M10 | `features::compat::check` | Android 调用桌面检查流程。`mobile_check` 验证选中和未选中的订阅、未保存草稿、逐项确认、过期报告、脱敏与运行中回包。真机交互另验 |
| [x] | M13 | `features::nodes` | 从订阅菜单创建副本，节点页可新建或继续编辑。`mobile_nodes` 验证空白与导入副本、15 种协议字段、批量、4 种分组、12 类规则、引用替换、删除撤销和 7 次实际回包。手机交互与协议握手另验 |
| [x] | M10 | `features::enhance` | `mobile_enhance` 从 Android 接口验证合成脚本试运行、整库预检、历史、只读变更明细、应用、撤销及回退。普通配置与脚本均需显式信任。Android 子进程执行另验 |
| [x] | M16 | `features::network` | 高级 DNS 复用校验、配置与回滚路径。只读隧道预览显示应用范围、数量和本机配置，路由、监听、网卡选择及提权不从表单下发。`mobile_dns` 核验五个解析器和七条连接。系统 VPN 单列 |

## 分流和连接复核

| 进度 | 入口 | 共用逻辑 | 可复验结果 |
| --- | --- | --- | --- |
| [x] | 原规则、网站与智能分流 | 共享服务生成运行配置，移动端只传订阅、版本、目标或预设 | [本地出口矩阵](android-compose-qa.md#分流与连接矩阵)覆盖原规则、国内优先开关、海外回国和网站覆盖。暂停接管或命中其他应用需真机另测 |
| [x] | 分组及代理链删除 | [Removal](../src/routing/editor/removal.rs) 在确认与执行时计算相同的依赖，外部规则引用受保护 | 逐级删除失效链，保留仍有成员的组。双跳的两个回环节点都收到数据 |
| [x] | 连接与匹配测试 | 冷读由服务载入原订阅规则，按版本通知。手机只重试读取操作 | 分页、静态命中和目标列表共用同一份快照。单断、全断、过期连接及确认条件用实际长连接复核 |

## 节点源和测速复核

| 进度 | 入口 | 共用逻辑 | 可复验结果 |
| --- | --- | --- | --- |
| [x] | 同名节点源和规则集 | `Controller`、`service`、`session` 将来源的真实计数、错误和进度与分组读取分开 | [合成 HTTP 响应与流量](android-compose-qa.md#来源更新与节点测速)验证失效、回退、重试、换订阅及真实转发 |
| [x] | 选择、单节点和整组测速 | `DelayTask` 只回传完成节点的延迟，按当前组状态合并。完成或取消时从控制器回读 | 快慢节点、超时、取消、迟到的结果、重新测试和自动组手动固定。外部站点连通性另验 |

## 复核方式

1. 从 [订阅操作](../src/subscriptions.rs)、[代理请求](../src/proxy.rs)、[设置变更](../src/preferences.rs)和[服务消息](../src/service/status.rs)逐项定位桌面调用及 Android 消费方。上述核对覆盖 24 个订阅操作、10 个代理请求及 29 个设置变更的归属。
2. 继续检查 `Message::Feature` 下各编辑器的命令及回执。出现同名按钮、字符串或命令枚举只说明找到入口，仍需检查参数、状态、存储、失败分支与退出清理。
3. 本机使用锁定的 Concord、临时数据目录、合成配置和回环服务。设备复核记录 APK 摘要，核对目标包、系统 VPN 范围、实际出口、断开和清理。锁屏、重启、版本升级及低版本兼容分别验收。
