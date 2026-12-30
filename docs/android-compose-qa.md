# Android Dev 真机验收

[设计与进度](android-compose.md) · [测试工具](../android/tests)

## 验收矩阵

| 编号 | 操作 | 通过条件 | 失败时保留 |
| --- | --- | --- | --- |
| V03 · Z05e 提示配色 | 浅色主题分别使用白、薄荷绿、浅红底，暗色主题使用深蓝灰、深绿、暗红底。逐一触发普通、成功、失败三种提示 | 按实际操作结果设置类型。正文对比度至少 4.5∶1，深浅色下均可读 | 配色单测、同台设备明暗截图 |
| Z05k · 选择框 | 明暗主题和自选强调色下，在设置、规则、网络测试、日志中分别点按和键盘聚焦。对照全宽与行尾选项 | 收起、弹出、聚焦、悬停和禁用均无描边。箭头随展开旋转。菜单与全宽触发器左右对齐。搜索输入框不变 | 同一选择框各状态截图 |
| Z05l · 接管范围 | 断开 VPN，规则 → 应用分流，搜索两个 QA 包并设不同目标。用右上角盾牌选择仅接管或排除，在原列表勾选、取消、保存。再切回全部应用 | 同一份应用目录和搜索词。仅接管禁止保存空集。未接管标注与实际包名一致。重进后核对目标、MTU 和开机提醒。VPN 运行中只读范围，断开后可改 | 模式、选中个数、QA 回包、重进前后设置 |
| Z05m · 节点页 | 关闭 VPN，在内核停止和仅内核运行时分别点导航。连接后从首页和节点页打开短组、带地球前缀的同名组和长列表。切换排序、隐藏超时，点当前节点与自动组，在节点页断开 | 未连接时停留原页并提示。连接后默认首组，短组铺满，长组可滑动，无重复标题。手动组只发一次切换，自动组和重复点击只提示。断开回到首页 | 导航前后、分组首末、当前出口与计数 |
| Z05n · 状态标签 | 开关 VPN 与本地内核，核对设置和网络测试的内核、VPN、端口。检查 DNS、电池、MTU、版本，重复深浅色和英文大字号 | VPN 和内核各自反映真实状态。运行绿色、切换琥珀色、普通信息中性色、参数使用强调色。文字与操作图标不重叠 | 各状态和窄屏截图 |
| V03 · 提示位置 | 在主页面、菜单、对话框和底部面板触发提示 | 核对连续提示、系统留白、多行居中，顶部只出现一条提示 | 截图与触发操作 |
| V03 · 订阅操作 | 删除后提示“订阅已删除”，撤销后提示“已撤销删除”，编辑后提示“订阅已保存” | 根据完成的操作返回结果。最后一条、连续删除、撤销及写入失败不误报 | 图 667、669 已复现原问题，需复测 |
| V03 | 切换明暗、中英文、打开输入和选择器 | 首屏、弹层、日期和标题使用所选语言，文字完整 | 界面截图、语言、主题 |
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

## 随首版复测的设置与诊断

| 原项 | 设计 | 验收方式 |
| --- | --- | --- |
| M01 · 应用目录 | 使用系统安装目录和精确包名查询。按包名区分同名应用、重启后刷新，已设置项保留名称和包名。应用规则编辑器复用桌面端的共享 UID、未安装、VPN 未接管提示 | 先按中文查两款同名 QA，再按完整包名定位其一。仅接管一包时核实另一包的提示。移除一款后不可把历史记录冒充已安装应用，旧指派可以删除。重新安装后再次刷新 |
| M04 · 出口信息 | 复用主仓库的网络路径、IP 查询、中文地名和风险分值，迁入 Android 原版点阵地图。地址用星号，刷新在眼睛左侧。未查询时区分节点地区与实测出口 | 未授权查询前不访问外部服务。支持单次查询和开启自动查询，切节点或切换 VPN 后拒收上一条路径的结果。未连接可以查本机，受保护网络不降级直连。0 分显示 0，缺失不伪造分数 |
| Z05h · 首个分组 | 连接测试 VPN。合成订阅依次显示负载均衡、手动选择和自动选择。手动组指定出口 B | 节点页、首页浮窗和网络测试默认显示首组，首页出口仍为 B。再次进入不发切换命令 |
| Z05i · 重返首页 | 用受控查询端点计数。一次请求未结束时往返节点页，完成后再往返十次。退出后在同一网络重开 Dev | 在 15 分钟内同一出口只发一次查询。正在进行的请求被复用。重返时地址用星号，点眼睛不会增加请求。只保留计数与脱敏结果 |
| Z05i · 缓存失效 | 分别换网、换组内实际出口、只切换可见标签、手动刷新和等待过期 | 已开启自动查询时，网络或实际出口变化后更新，仅切换标签不更新。手动刷新跳过已完成的结果，超过 15 分钟后进入首页可重新查询 |
| Z05i · 查询授权 | 分别选仅此一次、开启自动查询和关闭自动查询，另用失败响应测试冷却 | 单次授权不追加查询，关闭自动查询清除结果。查询失败后 30 秒内往返首页不重发，手动重试可用。受保护网络不回退到直连 |
| M11 · 首页 | 无订阅时居中显示猫和添加入口。选中订阅后，节点栏固定在底部导航上方，暗色略深于页面背景，高屏点阵上移 | 对照连接前、连接中及断开后的节点栏、网速和电源位置。未连接时点击只提示，已连接时列表向上浮出，断开收起浮层和键盘。后台停止刷新，退出页面不保留明文 IP |
| Z05q · 组件主题 | 在测试中提供仅覆盖少数控件和图标的样式，再恢复默认 | 未覆盖项和未映射图标自动回退。页面不感知主题类型，不新增设置入口。首页内容和位置保持不变 |
| M12 | 设置顶部搜索与分区卡片，沿用旧版主题预览、取色面板和项目链接图标。默认常规，搜索关闭后回到原分区 | 中文、英文、明暗主题下查找设置，核对最后一项没有分隔线，手动选色与显示色值一致 |
| M16 | 显示独立 Dev 版本、系统 VPN 入口、真实内核运行状态。仅内核停止时可修改端口，支持恢复跟随订阅，禁止局域网共享 | 停止后改端口、重启核对监听、运行中修改被拒、恢复跟随。系统设置返回后仍能操作，分应用设置返回保留原页 |
| M14 | 连接页筛选、观察、暂停、单条关闭、断开全部需确认 | 保持合成长连接，操作后核对对端与内核连接数，不关闭其他应用的连接 |
| M15 | 应用与内核日志支持筛选、暂停、复制及诊断导出 | 用合成敏感标记验证导出只含允许的环境及事件类别。取消导出不写文件 |
| M07 · 订阅自动更新 | 关闭时用“关闭 / Off”，与 VPN 状态分开。开启时显示间隔。后台自动成功不弹提示 | 保存 1 分钟间隔，核对合成服务器收到重复下载，清空间隔后不再定时请求 |
| M05 | 带锚点、筛选、节点源和规则集的相同输入分别走本地与回环 URL | CRLF 换行、Unicode 名称、同名节点、规则库边界及下载失败各有断言，失败不破坏当前订阅 |
| M05 · 节点源和规则集 | 沿用桌面端的来源统计和单项刷新。内核只返回 COMPATIBLE 时，标明组为空，不把占位符作为可测速的节点 | 对照相同订阅和筛选条件，分别允许和拒绝合成来源下载。核对来源计数、刷新、失败提示及恢复后的分组。不得自动覆盖用户的拒绝或直连策略 |
| M06 · 共享导入 | YAML、分享链接和 Base64 分别从 Android 的共享入口构造操作，对比共享转换结果，再交给同一内核。逐协议列出实际测试的输入类型 | 指定出口连接链和本机 HTTP 标记均出现才能记成功。无对端的 OpenVPN、EasyTier 仅记录配置加载与未直连 |
| M01 · 网站输入 | 保存前复用桌面端域名校验。合法 URL 只保存规范化域名，不能把路径参数当域名。非法输入保留编辑内容 | 输入空段域名和带凭据的 URL，提示错误并留在编辑框。更正后保存并核查两个 QA 包首个回包。删除沿用原始规则键 |
| M07 · 管理 | 更新全部或勾选的多份订阅，批量更新时显示进度、取消和失败后重试。远程订阅可设置自动更新间隔。合并至少两份订阅，保留原始订阅和当前选择语义 | 含成功与错误的回环订阅各一份。核对单项结果、取消后未更新的条目、重名节点、流量和到期时间、重启后间隔以及后台触发时机 |
| M07 · 历史与撤销 | 每张订阅只列自己的日期、节点数与变更原因。确认后回退或另存本地副本。删除时保留一次撤销入口 | 空历史按内容定高，超过屏高才滚动。校验过期记录、跨订阅引用、回退失败后的当前订阅、另存成功及撤销后恢复顺序 |
| M10 · 文档备份 | 通过系统文档选择器导出、预检再确认恢复，明确包含范围。取消或导入失败时保留原配置，清理暂存 | 合成备份往返，空文件、损坏、超限、失效 URI、取消、进程中断、无法写入及回滚分别检查 |
| M10 · 扩展与远程同步 | 复用共享服务中的全局及订阅扩展、WebDAV 与冲突逻辑，界面不展示桌面路径操作 | 验证叠加顺序、禁用及失败回退。仅在受控服务验证远端覆盖确认、凭据不出现在诊断中 |
| M08 · 系统导入 | 系统分享文本和文件先确认。通过系统文档选择器读取，受限暂存，取消与失败可重选 | 验证文件名、格式、超时、大小上限和权限失效。只使用用户选取的内容，不接受文本里的文件路径 |
| M09 · 二维码 | 主动扫描、选图、粘贴或确认分享后交给共享 Rust 解码器 | 核对横竖屏、拒绝相机权限、相机不可用、空图片、超限和取消。退出时相机释放，未确认不导入，不后台监听剪贴板 |

## 已执行的离线回归

下列 ARM64 Dev 包通过构建与 JVM 测试。每轮为当时的整套测试数量，不能相加。未安装的包不计入真机验收。

| 状态 | 复核点 | 离线实测 | 本地记录 |
| --- | --- | --- | --- |
| [x] | M15 · 日志 | 桌面日志 5 项、Android 接口 32 项、JVM 55 项通过。两种来源、冻结帧、一千条长日志分页、筛选和单条复制分开检查，报告不含原文 | `m15-desktop.log`、`m15-ffi.log`、`dev8.log` |
| [x] | M01 · 原订阅规则 | 桌面规则 6 项、Android 接口 34 项、JVM 56 项通过。检索 1,200 条长规则，过期编辑和有歧义的应用不可保存 | `m01-shared-rules1.log`、`m01-policies1.log`、`dev9.log` |
| [x] | M10 · 本地归档 | 备份 8 项、Android 接口 37 项、JVM 58 项通过。另以锁定的 Windows Concord 加载旧版 0.4.1 归档。检查空包、超限、重复链接、预检后切换文件与重复确认 | `m10-archive1.log`、`m10-live-mobile-import.log`、`m10-archive-ffi1.log`、`dev10.log` |
| [x] | M10 · WebDAV | 合成账号与回环服务。归档和 WebDAV 13 项、FFI 40 项、JVM 60 项通过。含上传、重命名、读取、限长、重定向、摘要错误、旧版本选择、取消后迟到和密码复用 | `m10-dav1.log`、`m10-cloud-ffi1.log`、`dev11.log` |
| [x] | M10 · 扩展 | 引擎 21 项通过，1 个子进程入口按原测试约定跳过。全局先于单订阅、双订阅隔离、5,000 节点连续预览、脚本超时和取消、旧预览误确认、禁用恢复。FFI 43 项、JVM 62 项通过，ARM64 编译和 Lint 通过，28 条警告 | `m10-enhance1.log`、`m10-enhance-ffi1.log`、`dev12.log` |
| [x] | M04 · 站点和带宽 | 桌面探测 6 项，FFI 46 项，JVM 63 项。JDK 回环覆盖 HTTP 直连、代理、长度、超时、取消。本机 Concord 仅通过两个合成出口传输，核对到达顺序、跳过非目标和启动前取消。没有测公网速度或媒体播放 | `m04-desktop1.log`、`m04-jdk1.log`、`m04-ffi1.log`、`m04-live-1.log`、`dev13.log` |
| [x] | M09 · 图片和帧 | 旋转和错误尺寸亮度帧、透明 PNG、JPEG、BMP、ICO、空值、坏图、非订阅文本和源文件保护共 6 项。另以锁定的本地内核真实导入并重载 1 项 | `m09-qr1.log`、`m09-live1.log` |
| [x] | M18 · 检查更新 | 共享更新器 30 项通过。回环 6 次请求对应两通道启动、自动及手动。5 MiB 合成包在 64 KiB 后中断，续传偏移和最终摘要通过。FFI 48 项、JVM 69 项、打包脚本 17 项通过。Debug Lint 零错误、28 条警告 | `m18-updater2.log`、`m18-resume1.log`、`m18-ffi1.log`、`m18-scripts1.log`、`dev14.log` |
| [x] | M18 · 安装前检查 | JDK 读取真实 Dev13 APK，五库 ARM64 校验通过，故意选错架构或版本拒绝。仅列出升级构建任务，未生成升级包。普通 Dev 无正式更新入口、安装权限和更新文件提供器 | `m18-archive.log`、`m18-variant-dry.log`。升级构建与系统安装分开验收 |
| [x] | M03 · 联网和存储 | 对实际编译的 Java 桥执行回环直连、代理、重定向、响应头、429、20 MiB ±1 字节、停顿和持续慢速总超时。暂存读取失败、文件名及 32 MiB ±1 字节另测。主机 JDK 使用带方法体的 API 36.1 桩，仅触发网络和文件代码 | `m03-http3.log`。API 36 桩无方法体，早期启动失败不计为业务失败或通过 |
| [x] | M03 · Geo 维护 | 共享逻辑 8 项，锁定的主机 Concord 实际安装成对数据、拒绝损坏 MMDB、篡改回退 1 项。FFI 50 项，含忙碌、重置确认、过期版本、保留另一来源及不回传地址。Dev15 的 72 项 JVM 通过，含图片与说明冲突处理 | `m03-geo2.log`、`m03-live1.log`、`m03-ffi1.log`、`dev15.log` |
| [ ] | M03、M18 · 手机执行 | 在隔离的受控服务器上验证成对更新、重载与失败后的旧规则。升级候选需核实正式身份、证书、确认界面、授权拒绝重试及旧数据保留 | 未改正式安装，未触发发布工作流 |
| [x] | M07 · 刷新和历史 | 真实主机内核与回环服务 6 项逐个通过。计划任务、断网后保留用量并冷却重试、重定向后解析用量和过期时间、HTML 拒绝、失效目标复原、取消与重试、合并和历史回退、另存副本。未测手机锁屏 | `m07-{scheduled,outage,headers,missing,batch,history}.log` |
| [x] | M07、M09 · 订阅编辑 | Rust 接口 54 项、QR 6 项、ARM64 Dev16 和 JVM 74 项。编辑变换后卡片 2 个节点，覆写后应为 1，修复前仍为 2。修复后用 Windows Concord 复测过滤、覆写、损坏拒绝、清除、复制、置顶和源文件一致性通过 | `m07-options1.log`、`m07-live-editor-{red,green}.log`、`m09-qr2.log`、`dev16.log` |
| [x] | M10 · 客户端迁移 | 迁移模块 19 项，含 Verge、Rev、FlClash、SQLite、ZIP、旧恢复记录、错误格式和过期选择。回环 Concord 复核已有订阅保留、重启和撤销。接口 56 项，ARM64 Dev17、JVM 76 项通过，Lint 0 错误 29 警告。仅在内核空闲时可迁移，导入前核对摘要和冲突 | `m10-native3.log`、`m10-live-native3.log`、`m10-transfer2.log`、`dev17*.log` |
| [x] | M10、M13 · 规则测试器 | 批量导出回读、叠加原规则、本地规则集下载和真实 SOCKS 回包。初测 15 例发现 4 处偏差，增加 `+.` 后 18 例有 7 处，修复后同组通过。`RULE-SET` 仅提示动态，用回包确认实际命中。GitHub 同名覆盖在生成配置和预览间离线比对。进程优先级另做 2×2 和三种本地配置 | `m13-matcher-{red2,red3,green}.log`、`m13-preset-red.log`、`m13-route3.log`、`m13-live-app2.log`、`m13-live_process_routing.log` |
| [x] | M01、M02 · 应用名单 | 复现已损坏的 VPN 文件会返回全部应用，修复后 13 项通过，仅首次不存在可回到默认。最长 255 字节 × 1,024 个包名分 22 页往返，缺页、乱序、重复、过期和中断拒绝。FFI 58 项、ARM64 Dev18 和 JVM 79 项，含 768 组接管决策比对、仅剩已卸载应用、自身和 Builder 错误 | `m02-scope-{red,green,ffi}.log`、`dev18*.log`，此处的排除验证不触及系统 VPN |
| [x] | M17、M19 · 控制与资源回收 | Dev 6900b9fb | JVM 84 项全过，含磁贴状态过期、冷启请求去重、语言和提醒条件、连续 12 轮前后台与释放。24 个共享 Java 文件用 API 35、Java 11 严格编译通过。仅系统磁贴受绑定权限保护，私有入口无外部动作。见 dev19b、m17-javac、m17-http 和 scripts/test_android.py。 |
| [ ] | M17、M19 · 系统行为 | 需要授权测试设备 | 磁贴和通知控制、撤销授权、相机与锁屏、服务重建和系统网络回调分开复核。无真机证据不记通过。 |
| [x] | R04 · Android 8 静态检查 | 独立 Dev e21629ce、NDK 27.2 | minSdk 26、目标 36、ARM64。8 项 Rust 路由与 DNS 测试及 84 项 JVM 通过，Lint 0 错误、22 警告。6 库在 API 26、27、28、29 直接必需符号缺失均为 0。应用代码高版本调用共 13 处，逐项核对系统版本分支。详见 r04-dev20-{lint,elf,dex}。 |
| [ ] | R04 · API 26–28 执行 | 独立实验包，不下调正式包最低版本 | 普通预编译的移动内核标记为 API 29。符号表不能验证 JNI、反射、系统授权或实际联网。按三个系统分别记录，不能用新手机运行 API 26 构建代替。 |
| [x] | M13 · 长列表与分组 | Dev f9fe0539，JVM 89 项通过 | 长中文名称样本原响应 172452 字节，超过 65536。Rust 缩减分组元数据并按字节分页，120 个不同目标和 1 个重复名称不再产生重复卡片。JVM 拼接 220 个分组、1200 个目标，验证追加失败、换组、延迟重排、首末页和长标题边界。见 m13-red-size、m13-page-green、dev21b。 |
| [x] | M13 · 固定和回退 | Windows 主机，锁定版本 Concord，两个本地 SOCKS 出口 | `live_automatic_groups_pin_restore_release` 连续 3 次，每次 9 条回包。两种自动组均验证固定、重开、恢复、再开和收藏，故障样本保留固定 B、实际 A。故障前两出口健康检查均返回 204，故障时只中断 B 的检查。见 m13-live-pin4–6、m13-fixed-pre。 |
| [x] | R05 · 双库与共享库 | ARM64 测量 Dev，minSdk 29，调试签名 | 双库 44,898,547 字节，共享库加压缩 Geo 26,972,535 字节，减少 39.93%。7 个库的 LOAD 对齐检查通过，Geo 解压结果逐字节一致，DEX、界面资源、Baseline Profile 未变。见[脚本与摘要](android-performance.md#compose-体积对照)。 |
| [x] | R04 · 共享库 API 26 | 测量 Dev f59907bc | 25,421,116 字节，6 个原生库最低 API 标记均不高于 26，26–29 静态必需符号缺失为 0。低版本压缩 DEX 并去掉备用转发库，不与 API 29 直接比较。未验证设备启动。 |
| [x] | M19 · 隧道回收 | Dev 0e888fb9，25 份共享 Java 严格编译 | 原逻辑 7 项中有 4 项失败，修改后 7 项通过。覆盖停止、重启、替换失败、重复或延迟的停止和会话关闭。JVM 注入故障，不代表平台权限回调已复测。 |
| [x] | M16 · 端口与网络 | Dev 629a9f07，99 项 JVM，Lint 0 错误 | 原先内核停止但 TUN 尚在时放开端口，修复后 128 组状态通过。DNS 编辑 4 项 IPC、6 项共享测试通过。Windows Concord 两种模式下分别用 2 个本机解析器查询 3 轮，12 次应答均匹配。每个解析器只收到 2 次 A 查询，清除前命中缓存，清除后回源。占用端口时禁用回退拒绝启动，开启回退换端口。 |
| [x] | V12、R04 · 测试包复核 | QA 13 ARM64 设备可用的纯 DEX 探针，最低 API 26 | 两包分别通过签名验证，DEX 相同，唯一较新调用受 API 28 保护。离线脚本 258 项通过，Windows 回环 62 次预期回复。见[复核方法](../android/tests/README.md)。手机原验收仍为 QA 12。 |
| [x] | R02 · 公开 APK | [0.1.2](https://github.com/ClashLite/ClashLite-Android/releases/tag/v0.1.2)、[0.1.4](https://github.com/ClashLite/ClashLite-Android/releases/tag/v0.1.4) | SHA-256 与发布资产一致。两个非调试 APK 的包名、单一证书均匹配脚本基线，版本码 5、7，最低 API 26。用旧包冒充新候选、用 Dev 冒充正式包均被拒绝。未使用私钥和真实用户数据，未打正式包。 |
| [x] | M11 · 流量详情 | Dev 46a7f08f，102 项 JVM，Lint 0 错误、19 警告 | Rust 3 项、JVM 3 项定向回归。平时状态不携带日期序列，打开时读取当天与前 29 天，同日续取复用历史，闰日到 3 月 1 日自然月归零，滚动区间保留 2 月数据。未在设备上换日期或修改系统时间。 |
| [x] | M07、M11、M13、M15 · 跨模块 | [mobile_session](../crates/clashlite-android-ffi/tests/mobile_session.rs)，Windows Concord | 全流程连续 3 轮，每轮独立空库、真实 HTTP 源、2 个合成节点、9 次回包。预期 A、B、直连、B、A、B、A、B、B，合计 27/27。订阅头 80 → 无效更新保留 80 → 重试 120，保留 120 分钟间隔。运行中改端口被拒，停机解锁。两类日志可取单行，筛选报告与诊断未检出 5 个合成标记。此项不经过 Android Binder 或手机网络。 |
| [x] | M04、Z05i · 缓存与明文 | Dev 7571dc90，104 项 JVM，Lint 0 错误 | 原先旧令牌能展开过期地址。修复后 Rust 8 项通过。受控查询函数在途、成功和失败冷却各 10 次重入均不重发。仅手动刷新与重试另发请求。JVM 2 项验证立即遮蔽与迟到回复。未使用生产 IP 接口，尚未在 Android Keystore 上复核。 |
| [x] | M07 · 订阅用量与到期 | `quota_view`、`remaining_ratio`、`ProfileQuotaTest`、`mobile_session` | 桌面 4 例、ARM64 Dev `4b8edf05` 的 108 项 JVM 测试通过。流量按剩余占比显示，未知总量仍显示用量。实际回环先查到已用 90 B、剩余 934 B，错误更新后数据不变，重试变为已用 130 B、剩余 894 B。未验证手机锁屏定时刷新 |
| [x] | R03 · 旧版迁移与重试 | `LegacySnapshotSmoke`、`legacy::history`、`service::legacy` | 使用临时密钥和相同合成样本验证密钥缺失、密文损坏、同源多卡、用量、解析器、网络及更新偏好。迁移、目录和重试共 21 项。ARM64 Dev `e185d941` 的 109 项 JVM 测试通过，含仅在历史失败时允许用户单独导入当前订阅。异常中断不写空库，只有历史失败且用户选择跳过时可保留当前版本单独迁移 |
| [x] | R03 · 本机内核复核 | `live_same_feed_refresh`、`live_archived_profiles`、`live_migrated_set` | 同源两卡经序列化重读、批量刷新新增 KR 后分别仍选 US 和 JP。旧版两份不同的历史可回退或另存，本地副本无远端地址。规则源离线后重新提供，复测目标返回 91。未调用手机 Keystore 或正式应用数据 |
| [ ] | R03 · 同签名覆盖 | 隔离手机 | 使用专用测试签名从旧版升级到候选版，检查系统密钥、覆盖安装、冷启、失败重试、迁移后回包。旧版自动嗅探按迁移时当前订阅的网站条件折算为开关，后续规则变化不会自动改此开关 |
| [x] | R01、R04、R05 · 分包 | 独立 Dev，锁定 Concord 与 Geo | 18 份 Dev 样本，15 份在声明范围通过，3 份低版本反例正确拒绝。三架构各自核对 API 26 和 29，ARM64 API 29 共享库测量包 27,039,599 字节。详见[分包复核](android-performance.md#单架构对照结果)。未安装低版本或共享库包 |
| [x] | M07 · 本地编辑 | 本地 YAML、JSON、中文与表情、CRLF、长规则列表 | `mobile_document` 和 `live_android_import_survives_picked_cache_removal` 通过。回环标记 61、62、63 对应原配置、错误后原出口、正确后新出口。808,930 字节单行 JSON 含 20,001 条规则，编辑 132 页，历史预览 133 页，均可定位末尾。末页错误不落盘，修正后逐字节核对。另测源冲突、另存、并发修改、撤页失效、文件选择器缓存被删除。手机操作另验 |
| [x] | M07 · 批量操作与后台服务 | `mobile_library`、Windows Concord、两个回环 HTTP 源 | 两份订阅使用相同节点名。第一个请求在途取消，得到一项更新、一项取消。再测无变化与失败，只重试失败源。合并为 4 个节点、两份原始各 2 个，删除并撤销恢复顺序。回退前后出口回包 71、72。停止内核并关闭界面轮询，1 分钟间隔在约 59 秒后由 2 节点更新到 3 个。关闭后 65 秒未收到请求。见 `m07-live-batch1.log`，不证明 Android 锁屏调度。 |
| [x] | M07、M10 · 历史与生效配置 | 两个独立版本，敏感样本和长规则文件 | `mobile_document` 在停止内核后分别搜索到旧、新出口端口。无效版本、跨订阅、编辑、保存和比较被拒绝。共享查询 4 项通过，脱敏覆盖凭据、控制器、请求头、代理地址、路径、标签及 URL。预览不进入常驻快照 |
| [x] | M16、M19 · 配置边界 | 共享设置、查询和 Android 网络层 | `mobile_network` 验证 DNS 优先级、旧确认拒绝、启动与重启的实际回包 81 和 82、运行时禁止重置及停机后保存。`m19-restart1.log` 覆盖关闭重试、异常重启、三次上限后手动启动。`m16-service-a3.log` 共享库 509 项与 FFI 78 项通过。独立 Dev fa021b4e 编译，JVM 114 项通过，Lint 0 错误、19 条警告。真机系统重建和撤权验证单列。 |
| [x] | M07、M10、M13、M16 · 扩展编辑器 | [对照表](android-desktop-parity.md)，隔离数据目录与锁定内核 | 通过 `mobile_check`、`mobile_enhance`、`mobile_nodes` 和 `mobile_dns` 验证预检、副本、扩展及 DNS 准备与切换。设备编辑、授权和实际隧道另记。 |
| [x] | M03、M16 · 直连解析策略 | 锁定 Concord、临时 DNS 和 HTTP 服务 | 旧逻辑查 DNS 成功，实际直连报 502 且独立解析器未收到该请求。修复后 HTTP 200，NXDOMAIN 不到达目标。双跳 TCP 和 UDP、自定义 DNS、缓存及端口回退共 4 项通过。见 `cross-network-green.log` |
| [x] | M03、M07、M13、M16 · 交叉复测 | 共享 Rust 服务与锁定 Concord | 首轮 15/17。Windows 接收套接字继承非阻塞与直连 DNS 忽略策略修复后 17/17。含 64 MiB 上下各 1 字节、空内容、超时和恢复。5,000 节点、20 次选择，Rust 反馈 P95 为 15.601 ms，未测手机帧率。见 `cross-suite-a2.log` |
| [x] | M07、M10 · 编译 | Dev e4ec54a0，ARM64、最低 API 29 | JVM 114 项，无失败和跳过，Lint 0 错误、19 条警告。仅 Dev 身份，无正式更新安装权限。见 `dev33.log` |
| [x] | M03–M19 · 本机复核入口 | `scripts/android_recheck.py`，Windows x64 与锁定 Concord | 9 组共 48 项按名称逐个验证通过。两节点组下载曾 14 轮失败 4 轮，测试服务读完整个请求头后 24 轮全过。增加切换订阅的旧确认测试后更正回环路径。见 `suite-mobile3.log`、`bw35-{probe,drain}-repeat.log`。未包含系统级操作与真实运营商链路。 |
| [x] | M04、M19 · 桌面首页样本 | 无窗口共享会话、更新弹窗、实时速率 | 模拟遗留的显示请求后复现首页没有速率，按窗口处理顺序消费后连续 3 次通过。全仓 `gate-16.log` 通过，含桌面 231 项和 Android 脚本 37 项。 |
| [x] | M07、M10 · 只读配置检查 | `mobile_check`、`ConfigReviewTest`、锁定版本的 Windows Concord | 本地和 HTTP 合成订阅经 Android 接口校验。错误语法不调用内核，无效策略由内核拒绝。核对逐项确认、过期、跨订阅拒绝、离开清理和报告隐私。检查未保存草稿前后回包 83、84，旧连接仍可用。`m07-check-live2.log`、`m07-check-libs2.log`、`dev37.log`，共享库 511、接口 82、JVM 116 项。未计真机 |
| [x] | M10 · 扩展与刷新 | `mobile_enhance`、Windows Concord、本地文档和回环 HTTP 源 | 旧实现在只确认一份时把两份原订阅都生成副本，并切换到最后一份。`m10-enhance-live4.log` 复现，`m10-enhance-live7.log` 核对回包 85–94。两份原订阅只新增一份副本，刷新不改选择，执行失败保留旧副本。另验损坏备份、示例脚本子进程、拒绝未授权、版本恢复后取消信任、撤销、过期和跨订阅请求。`m10-cold-red.log` 复现冷启乱序丢确认，修正后扩展库 22 项通过。 |
| [x] | M10 · 脚本入口与构建 | `compose_launcher`、`check_worker_pair`、ARM64 Dev `058c3a11` | 原包包含 Compose 库但脚本入口寻找旧库。`m10-launcher-red.log` 失败、`m10-launcher-green.log` 通过。打包检查拒绝 `377dae2f`，新包 5 个原生库核对通过，脚本双端均指向 Compose。构建脚本 38 项，JVM 118 项，Lint 0 错误、19 条警告。Android 子进程执行、触摸与后台取消待真机复测。 |
| [x] | M14 · 规则集测试源 | `live_batch_preview_and_merged_targets` + 分片请求回归 | `suite-mobile4.log` 首次网络组 11/12。Windows 接收端继承非阻塞模式，首批字节未到即报 `WouldBlock`。改为有界读取完整请求头后，延迟分片用例和 20 轮各 18 个域名均通过，含动态规则集和两个回环出口。`m04-route-fixed1.log`、`m04-route-net2.log` 复跑网络组 12/12，未改生产规则语义。 |
| [x] | M13 · 编辑副本 | `mobile_nodes` 使用 Windows 锁定 Concord 和两份合成源。七次双向 512 字节回包依次为 A、A、B、B、C、B、A。15 种协议、4 种分组、12 种规则仅验编辑合成。1,200 节点 60 页无重复，过期预览、空批量、无效引用和旧窗口均被拒绝 | `m13-nodes-live4.log`、`m13-node-libs1.log`、`m13-clippy2.log`、`dev42.log`。单独 5 项表单测试通过 |
| [ ] | M13 · 副本真机 | 独立 Dev 从空白副本及订阅菜单进入，检查键盘、后台清除、翻页、区域筛选、分组成员、批量修改、预览取消、替代撤销及启用 | 仅对 QA 包验证实际出口，结束后断开 |
| [x] | M03–M19 · M16 后复跑 | Windows x64，`suite-mobile5.log`、`gate-20.log` | 13 组共 52 项通过。包括 Windows 规则集请求、升级迁移、运行中换解析器、配置检查、失败回滚、扩展与节点编辑。仓库门禁通过，含 515 项共享库、231 项桌面和 88 项 Android 入口测试。协议矩阵另计，见[逐项清单](android-protocols.md) |
| [x] | M16 · 高级 DNS | Dev 1b0493e4，125 项 JVM 测试，Lint 0 错误 | 9 项网络入口、3 项应用范围、3 组 IPv6 组合通过。五个回环 DNS 服务分辨节点、直连、分域、普通、指定备用查询。切换真实地址并遵循分流后再验证两次回包。旧表单被拒，恢复默认重新启用自动引导解析。隧道预览不返回包名或范围指纹 |
| [ ] | M16 · 高级网络真机 | 独立 Dev，限两个 QA 包 | 核对预览、取消、保存、重开、启停前后实际 DNS 去向及 MTU、IPv6 与系统回包。隐藏的备用条件不阻断编辑，预览不能触发 VPN 授权 |
| [x] | M13 · 分组和链路删除 | `m13-delete-red1.log`、`m13-delete-green4.log`、`m13-delete-ui2.log` | 旧实现遗留间接引用，且未识别网站引用了将被删除的链。修复后 2 项依赖图、6 项移动接口、9 项桌面编辑器通过。含 4,097 层、循环、共享子组、部分成员及外部引用阻断 |
| [x] | M01、M14 · 规则未读完 | `m14-flow8.log`、`m14-empty-red.log`、`m14-empty-green.log`、`m14-flow9.log` | 先复现删除后预览丢失及空规则首读不通知，再核对从连接页冷读、有效空列表、同一快照不重复唤醒、重排、删除及回退原规则。确认只重读查询 |
| [x] | M16 · 指定直连解析 | `m16-tun-red2.log`、`m16-tun-green.log`、`m16-net6.log`、`m14-flow9.log` | 修复 Windows 直连覆盖自选上游。自定义与加密 DNS 的生成配置对照 Android，显式直连上游保留。12 项网络复测和标记 124 的本地实收通过 |
| [ ] | M13 · 删除与匹配真机 | Dev，合成分组与引用 | 先查看影响数量再取消，网站引用时不可删除。解除后删除入口分组，立即预览匹配，核对剩余规则的真实出口 |
| [x] | M01、M10、M13、M14 · 出口矩阵 | Windows x64，`m14-flow9.log` 至 `m14-flow12.log`，Dev 126d16f4 | [25 条实收连接](#分流与连接矩阵)连续 4 轮通过。两次双跳逐一校验 A 到 B 的目的地址与双向字节。ARM64 Dev 编译、127 项 JVM 通过，Lint 0 错误、19 条警告。实际 VPN 与手机对话框单列 |
| [x] | M01–M19 · 分流调整后复跑 | Windows x64，`suite-mobile6.log`、`gate-21.log` | 14 组共 53 项通过，含分流矩阵、编辑、启动恢复、升级迁移和后台刷新。仓库门禁通过，含共享库 518 项、桌面 231 项、Android 接口 90 项。手机和系统相关步骤单列 |
| [x] | M07、M13 · 更新结果 | `m07-providers-red3.log`、`m07-providers-invalid2.log`、`m07-providers-retry2.log` | 先复现刷新分组清掉下载错误，以及页面报 1 条但内核已改走备用出口。修复后确认同名来源按类型和请求编号结算。错误与更新后的实际条数同时返回，切换订阅清除旧结果。详见[请求及回包](#来源更新与节点测速) |
| [x] | M04、M13 · 测速与取消 | `m13-probes-red3.log` 至 `m13-probes-red5.log`、`m13-probes-green3.log` | 先复现测速结果覆盖新选择、超时仍显示为未测、重复点击被受理。修复后用 3 个回环测速端及独立健康检查复核自动组、筛选、重复请求、取消、切换及超时通知。单项失败日志有状态码，界面只显示摘要 |
| [x] | M13 · 重名订阅切换 | `m13-same-red.log`、`m13-probes-green4.log` 至 `green6`、`m13-same-queue1.log` | 先复现旧页面的选择直接改变新订阅的同名节点和回包。修复后命令入口和后台队列均核对订阅。三次复测和单独的过期队列验证通过 |
| [ ] | M07、M13 · 真机同名来源 | 两个同名来源分别挂在节点和规则入口，使用合成代理和可切换的本地 HTTP 响应 | 操作中只允许对应一行显示加载。503 后分组刷新不报成功，清空规则集应展示 0 和分流风险，恢复有效内容后核对两路真实回包。切订阅后旧结果不能弹出 |
| [x] | M04、M07、M13 · 节点回归 | Windows x64，`suite-mobile7.log`、`suite-mobile7q.log`、`gate-22.log`、`dev52.log` | 16 组 55 项本机测试通过，加入队列订阅检查后再跑 11 组移动服务均通过。共享库 521、桌面 231、移动接口 90、JVM 129 通过。ARM64 Dev `0e56e521`，Lint 0 错误、19 警告。未装机 |
| [ ] | M04、M09 · 手机执行 | 核对手机单测不改当前出口、带宽消耗提示、取消与失败重试，图片选择器和系统剪贴板须走人工触发入口。相机权限和镜头由机主在场时另验 | 不访问用户剪贴板或相册，不在无人时开启相机 |
| [ ] | M10 · 手机执行 | 从订阅标题及订阅菜单打开两个作用域，用合成配置在 Android 子进程预览并生成副本。检查真实文档选择器与回环 WebDAV 恢复 | 不使用个人凭据，不接入生产服务器 |
| [ ] | M01、M10、M15 · 真机 | 在 Dev 页面修正目标，分别用系统选择器导出诊断和 JSON，取消后重新选择、恢复及重开核对 | 需使用合成订阅，不能仅以构建或 JVM 单测代替 |

| 状态 | 编号 | 环境与结果 | 证据 |
| --- | --- | --- | --- |
| [x] | M01 · 目录逻辑 | 5 项通过，含同名与前缀、中文、系统包、共享 UID、卸载后仍可清除及重新出现 | `.local/compose-appnames.log`，尚待真机核对 |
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
| [ ] | M05、M08、M09 · 真机 | 系统选图、粘贴和来源面板仍须单独验证 | 文件授权与超时见下方 v26 |

## Dev 真机取证与包体基线

| 状态 | 场景 | 实测结果 | 本地证据 |
| --- | --- | --- | --- |
| [x] | Z05h · 第一组与出口 | 首页、网络测试和节点默认选中 Balance，手动组 Proxy 负责实际出口。将 Fallback 固定后恢复自动，网络 482 仍回 91、91、92 | 24129PN74C，Dev 5498b288，图 383–389、383-pair.log、389-unchanged.log |
| [ ] | M13 · 筛选与多节点 | 12 节点已测收藏、详情、自动组固定与恢复、折叠等。120 节点测速开始后 USB 断开，分页、1,200 节点、重启收藏及最终断开尚未取证。网络 482 最后只接管两个 QA 包 | 图 359–375、390–391。对应的本地服务均已退出 |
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
| [ ] | R05 · 包体 | 干净构建的 v18 Dev 共 69,051,701 字节，双内核库压缩后合计 34,193,461 字节。该历史样本保留作参考。后续同参数比较见 R05 双库与共享库，正式版仍待验证 | `.local/compose/v18clean/audit.txt` |
| [x] | V12 · 智能优先级 | 手机 Dev 的 mixed-port 转发到受控回环。按国内和海外两个目标依次记录。原订阅和关闭优先为 91、91，国内优先为 92、90，回国优先为 90、92。手工覆盖国内目标变为 91、92，删除后恢复 90、92。本组不计为应用 TUN 验证 | 图 474–498、`v09-smart-*-resolver.log`、`v09-smart-mainland-noprefer.log`、`v09-smart-overseas-manual.log`、`v09-smart-overseas-restore.log` |
| [x] | V15 · 清理 | 首页断开后核对 Dev 的隧道、VPN 服务、运行通知、测试端口正反向映射均为零。主机回环服务正常退出 | 图 499–501、`v09-stop-check.log`、`compose-v09smart.log` |
| [ ] | R06 · 内存 | v09 关闭界面后 3 次 PSS 为 102952、84323、84319 KiB。重新打开后 UI 与 VPN 合计为 165807、161314、161246 KiB。Dev 数据超过目标，待同包优化复测 | `v09-memory-bg2.log`、`v09-memory-fg2.log`、`v09-memory-detail.log` |

## 桌面共享服务复测

使用 Python 3.11 以上和已经缓存的 Cargo 依赖。将匹配当前主机的脚本锁定版本 Concord 与 `Country.mmdb`、`GeoSite.dat` 放在同一目录。命令在仓库根目录执行。

```powershell
python -B scripts/android_recheck.py --concord .local/p0-core/concord.exe
```

| 分组参数 | 对照项 | 复核范围 |
| --- | --- | --- |
| `--suite profiles` | M05–M11 | 组合 YAML、协议、批量与定时更新、提供方错误、文件授权结束后的导入结果、历史与回滚 |
| `--suite network` | M01–M03、M14–M16 | DNS、直连策略、进程与网站优先级、回环 TCP 和 UDP、连接、日志、Geo 安装回滚 |
| `--suite nodes` | M04、M13 | 分组、链、固定与自动、全局、批量测速、跳过组外节点、下载取消与实际出口 |
| `--suite recovery` | M16、M19 | 仅结束用例创建的临时 Concord，检查重启、关闭重启、达到重试上限和手动重启 |
| `--suite migration` | M07、M10、M18、R03 | 旧版历史、重复订阅、失败重试、备份导入及下载续传 |
| `--suite service` | M07、M10–M16、M19 | 分进程运行 Android JSON 入口，读取真实回包、保存文件和服务快照。使用隔离目录、合成数据与本机回环 |

未指定分组时逐个执行以上清单。脚本核对内核、两份 Geo 摘要及每个指定测试的名称和完成数。缺少用例、只匹配到零项、忽略、失败均返回非零。不会启动 ADB、系统 VPN 或系统代理。Android 的授权、实际包名和机型行为另验，不以 Windows 回环代替。

## 编译和复测

| 输入 | 版本或路径 |
| --- | --- |
| Android | SDK 36，NDK 27.2.12479018，JDK 17，`aarch64-linux-android` 工具链。测试包脚本另使用 Android 35 的 SDK 和 Build Tools 35.0.0 |
| 构建 | Gradle Wrapper 8.14.3，AGP 8.11.0，Kotlin 2.1.21，Compose BOM 2025.06.01。设置 `ANDROID_HOME`、`ANDROID_NDK_HOME` 和 `JAVA_HOME`。准备脚本使用 Python 3.11 以上 |
| 内核 | 使用与 [NSH 对照构建](android-performance.md) 相同的 ARM64 Concord、配套动态库、Geo 和 hev。核对内核的来源和摘要。桌面测试用的可执行文件及其摘要与手机的分开 |
| 范围 | 当前 `app.clashlite.android` Dev，ARM64，最低 API 29。API 26–28 仍在 R04。独立 APK 不升级原正式应用 |

从仓库根目录运行。已有校验过的 AAR 时可以跳过准备步骤。首次需要本地具备或下载相应的构建工具、依赖和公开资源。

```powershell
python scripts/android.py prepare --abi arm64-v8a --concord .local/concord-src/target/aarch64-linux-android/release/concord
if ($LASTEXITCODE) { throw "Dev dependencies" }
.\android\gradlew.bat -p android :app:clean :app:testDebugUnitTest :app:assembleDebug
cargo test --locked -p clashlite-android-ffi --lib
cargo test --locked -p clashlite --no-default-features --features qr --lib
python -B -m unittest scripts.test_android
python -B android/tests/test_verify_device.py
```

产物位于 `android/app/build/outputs/apk/debug/app-debug.apk`。更换架构或降低 Dev 最低版本时使用[单架构构建及复核](android-performance.md#compose-单架构与低版本复核)，避免覆盖日常 AAR。比较体积前使用干净构建。构建会逐项核对打入 APK 的原生库与准备目录，阻止剥离符号或二次加工破坏内核摘要校验。

### 连续复核共享服务

使用 `scripts/concord.lock` 中与测试主机对应的本地 Concord。先核对摘要，将 `CLASHLITE_TEST_EXE` 指向该文件。每轮使用独立临时目录和动态回环端口，关闭系统代理接管、隧道、自动启动及在线检查。仅启动本地内核。

```powershell
cargo test --locked -p clashlite-android-ffi --test mobile_session -- --ignored --test-threads=1 --nocapture
```

逐个核对 90–98 返回的标记。依次为默认规则、手选节点、直连、回到规则、全局选择、回到规则、切到另一订阅、切回、内核重启。任何一处显示值和实际监听端口不符都算失败。手机端仍须复核界面、权限、Binder 和 VPN 接管。

### 本地编辑与后台订阅

沿用上述独立内核。每个命令必须执行一项测试。文档用例在临时目录生成 YAML 和 20,001 条规则的 JSON。后台用例包含两次实际调度等待，通常需要两分多钟。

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
cargo test --locked -p clashlite --lib -- subscriptions::tests::live_android_import_survives_picked_cache_removal --exact --ignored
if ($LASTEXITCODE) { throw "picked document" }
cargo test --locked -p clashlite-android-ffi --test mobile_library -- --ignored --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw "mobile_library" }
```

节点副本复核看 `mobile_nodes` 的 95、96、97、99、100、101、98 七个回包。原始订阅和未启用副本使用 A，首次启用使用 B。取消删除后仍为 B，确认用 C 替代 B 并重新启用后使用 C，撤销后切回 B，最后恢复原订阅 A。协议与规则矩阵在未启用的空白副本中执行，仅验证编辑和合成。1,200 节点通过本机 HTTP 源导入，逐页验证稳定标识和总数。

#### 分流与连接矩阵

分流与连接复核用 [mobile_routing](../crates/clashlite-android-ffi/tests/mobile_routing.rs)。从连接页冷读，检查尚在读取时没有命中结论，收到新版本后再匹配。入口、回包端、两个节点和 DNS 都在回环。国内与海外域名仅用作分流样本，由本地 DNS 应答。下表按执行顺序核对实际接收数据的端点，每条完整连接双向各 512 字节。

| 标记 | 操作 | 国内样本 / 海外样本或实际结果 |
| --- | --- | --- |
| 109、124 | 默认出口及指定直连域名 | A，直连由指定 DNS 解析 |
| 110–113 | 原订阅，随后改第一条规则 | B / B，直连 / B。旧版本拒绝写入 |
| 114–117 | 还原原规则。国内分流先不优先，再设优先 | B / B，直连 / A |
| 125、126 | 持有两条长连接，分别按代理、直连和域名筛选 | 导出网站目标。拒绝未确认的全断。单断后直连端断开，另一条仍有数据。确认全断后两端都已结束 |
| 118–123 | 海外回国，添加网站，再删除网站 | A / 直连，B / 直连，A / 直连 |
| 129、130 | 关闭智能分流 | B / B |
| 131–133 | [分组改名、批量导入、排序、撤销排序](../crates/clashlite-android-ffi/tests/mobile_routing/edits.rs) | A → B，仅 B，A → B。校验首跳只能转发给合成的 B，非法第二跳和错误第三行不保存 |
| 135、134 | 网站引用阻止删除。解除后删除入口分组，最后移除备用规则 | 删除确认影响 1 条规则和 1 条链。先仅 B，再回到原订阅 A。静态预览与真实出口一致 |

#### 来源更新与节点测速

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

#### 网络配置与 DNS

网络配置复核看 `mobile_network` 的 81、82 和 `mobile_dns` 的 102–108。后者分别验证节点域名、直连、分域优先、默认解析、只到备用服务器的域名、运行中改为真实地址并遵循分流后的默认与分域解析。普通域名可并发请求主备。每条连接双向各收发 512 字节，同时检查 DNS 实收名称、旧请求拒绝与停机后的配置。此项使用主机内核，不代表手机系统隧道已验证。

手机复核时从系统文件选择器导入同类合成文件，先关内核预览，再开启限定 QA 包的 Dev VPN。编辑后检查旧版本与新出口，退到后台再回来验证输入保留。切页、换订阅和退出后旧预览不可再读。仅使用无敏感数据的测试文件，安全窗口不做原文截图。锁屏、服务回收和自动更新需另记设备行为。

### 同包升级前的本地复核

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

### 真机回环

测试前在手机上关闭与测试无关的 VPN。仅在已获授权的测试设备上安装 Dev 和两个 QA 包。首次系统授权由设备持有人确认。以下命令中的 `$serial` 为本次授权设备的序列号。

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

## 测试边界

- 仅在独立的 `app.clashlite.android` 和 `app.clashlite.qa.alpha`、`app.clashlite.qa.beta` 操作。使用 Android 系统的真实权限流程。
- 使用合成订阅、固定回环端口和合成包名。端口 19280 提供订阅，19281 和 19282 响应 90 和 91，19283 显式直连响应 92，19284 是受控 TCP DNS。监听器只接受预定请求，不向公网转发。
- 以界面状态、系统 VPN 的 UID 范围、应用实际收到的回复三方交叉验证。超时、无法解析、改走其他网络均不算通过。代理失败测试应让另一个出口成功作对照。
- 只收集测试界面与合成请求。隐藏状态栏和设备标识，不保留用户应用列表、系统通知内容、原始日志、真实节点、订阅或凭据。系统禁止截屏的弹窗按控件位置与操作结果记录。
- 测试中若出现其他 VPN 或用户开始使用设备，停止操作。只移除本次建立的转发与合成文件，不覆盖正式版，不改系统代理、DNS 和用户网络。
