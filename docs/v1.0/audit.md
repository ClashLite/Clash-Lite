# 出口隐私审查 · 2027-01-01

[1.0 目标](README.md) · [回环证据](evidence/README.md) · [出口保护设计](protection.md) · [验收计划](validation.md)

**结论**　已在 Windows x64 安装版内核复现两种可能与用户意图不符的直连。一次是 UDP 跳过不能处理它的候选，另一次是空组解析成了内置直连出口。没有向外部服务发送真实用户请求，也没有证据证明特定用户的公网 IP 已在某个站点暴露。

| 证据级别 | 本次能回答的问题 | 不能据此推断 |
| --- | --- | --- |
| 回环实测 | 给定合成配置时，进入转发引擎的请求最终去了哪里 | 物理网卡是否存在漏接，真实应用的连接是否进入内核 |
| 源码核对 | 哪些策略会生效，哪些路径有例外，发生故障时程序试图做什么 | 所有系统版本、驱动、路由或企业 VPN 的实际结果 |
| 待验证 | 真实双栈、故障窗口、WebRTC 和多网卡共存 | 没有观测到响应不代表已阻止直连 |

**检查范围**　Clash Lite [Dev b2b705a](https://github.com/ClashLite/Clash-Lite/tree/b2b705add0977832c52c4914bd5184c6c3cae1c3)，[桌面锁文件](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/scripts/concord.lock) 和 [Android 锁文件](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/scripts/concord-android.lock)，Concord [v0.1.1+5 / 97cb089](https://github.com/ClashLite/concord/tree/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6)。检查了主要请求入口、出站决策、客户端联网任务、平台路由和异常退出路径。没有读取私人订阅内容，没有修改客户端、系统代理、网卡或 DNS。未对公网做真实出口检测，未在各平台启动 TUN，未测试 Gemini 账号或公司 VPN。

**判断标准**　先声明保护范围。若用户选择跟随规则，明确写出的直连、公司网旁路和排除应用属于预期行为。若用户点名要求某应用只能使用指定代理，且没有授权例外，从本地出口到目标发送第一个 TCP SYN、UDP 报文或真实 ICMP 请求就已经违反要求，哪怕没有建立连接。解析器看到域名、网站看到源地址、网页获取 WebRTC 候选地址应分别记录。代理节点本身通常能看到来连它的来源地址，这不等于目标站点看到了那个地址。

## 一、已复现的两条路径

**用安装版文件启动临时内核。** Windows x64 的 `concord.exe` 与锁文件 SHA-256 一致。通过本机 SOCKS5 送入合成请求，使用随机端口、临时配置、带随机令牌的控制接口和独立的回环目标。目标收到随机标记并回传，配合控制接口的最终出站链判定直连。TUN 的 [TCP 和 UDP 流](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/stack/mod.rs#L85-L108) 也[交给同一 Tunnel](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/engine/src/tun.rs#L92-L104)。这能验证共享的出站决策，不能验证操作系统是否把所有流量交给了 TUN。进程名、入站条件、目的地址和 DNS 可能使真实连接匹配不同规则。

| 观察 | 可以证明什么 | 对照与修复 |
| --- | --- | --- |
| U04、U15、U16。在规则模式下给测试进程指定仅含 HTTP 代理的组。随后是 `MATCH,DIRECT`，或者没有后续规则 | UDP 候选被跳过。后续匹配直连或规则耗尽时会直连。IPv4、IPv6 均观察到直接收到报文。[候选处理与缺省出口](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tunnel/src/route.rs#L498-L565) · [原有兼容性测试](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/engine/tests/e2e.rs#L1513-L1557) | U09、U17 对同一进程再拒绝，未收包。U23、U24 恢复有能力的模拟 SOCKS 节点后收到代理回包。内核要在遍历规则之前记住用户约束，UDP 不可用时选同一授权组中可用节点或明确拒绝 |
| U19、U21、T04、T06。包含全部节点的选择组经名称过滤后为空，应用规则指向该组，最后一条为 `MATCH,REJECT` | IPv4 与 IPv6 的 TCP 和 UDP 均实际直达。命中规则为 ProcessName，实际链为 `COMPATIBLE > Chosen`。该组已有默认成员，后面的拒绝规则不会执行。[组展开逻辑](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/config/src/profile.rs#L332-L360) · [内置类型判定](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/common/src/outbound_kind.rs#L88-L90) | U20、U22、T05、T07 在同一组显式设置 `empty-fallback: REJECT` 后未收包。严格模式还须在拨号前根据类型拦截直连，防住嵌套组和动态更新。不能按显示名称误杀用户同名节点 |

**不能扩大结论。** U10 的模拟 SOCKS 节点宣称支持 UDP，接受 TCP 连接但没有应答，观察窗口内没有收到直连数据。U14 在全局模式指定仅 TCP 的组，也没有观察到 UDP 直连。以上结果不支持“所有节点故障都会直连”。同样，过滤后无成员与“有成员但全部超时”是两个不同状态。客户端已有[提供器未就绪时出现内置 Compatible 的测试](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/subscriptions.rs#L1981-L2024)，其真实下载、热更新和恢复过程仍应追加端到端验证。

## 二、TUN 与平台限制（源码核对）

| 优先级 | 已确认的代码行为 | 还需验证的风险 |
| --- | --- | --- |
| P0 · 异常退出 | 当前[断网保护条件](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/service/lifecycle.rs#L58-L61)要求接管了系统代理。[内核异常处理](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/network.rs#L1272-L1306)清掉 TUN 状态，保护开启时才会保留已接管的系统代理。[自动重启有等待窗口](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/service.rs#L1330-L1356) | 纯 TUN 出错后，如果物理默认路由恢复，新连接可能直连。两种模式一起开时，不读系统代理的应用也不能靠保留代理得到保障。残留路由也可能只导致断网。必须在虚拟机里测切换窗口 |
| P0 · ICMP | [TUN 的 Echo 分派](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/stack/driver/dispatch.rs#L219-L242)在[未设置开关](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/config/src/tun.rs#L372-L377)时[默认允许转发](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/config/src/lenient.rs#L389-L391)。[真实目标的处理](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/engine/src/tun.rs#L106-L140)使用[本机直连套接字](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/net/src/sockets.rs#L121-L151)，没有走普通 TCP/UDP 出口规则。Fake-IP 和设备自身地址另行处理 | 能发出时，对端可能看到本地网络出口。尚未做外部 ICMP 测试。现有 `disable-icmp-forwarding` 会本地回 Echo，不能用来证明远端可达。严格模式对未经允许的公网 Echo 明确拒绝或使用真正支持它的隧道。保留必要的邻居发现和报文过大等控制消息 |
| P0 · Windows | 客户端[默认写入自动路由、严格路由与 53 劫持](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/core.rs#L703-L715)。[WFP 规则](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/route/strict.rs#L63-L142)放行内核自身、处理非 TUN 的 53 端口，并在没有 IPv6 隧道地址时限制 IPv6，留有必要控制报文例外。会话[随内核关闭而撤销](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/route/wfp.rs#L27-L38)。[微软动态会话说明](https://learn.microsoft.com/en-us/windows/win32/api/fwpmtypes/ns-fwpmtypes-fwpm_session0) | 不能据此认为所有物理网卡直出都被拦截。尤其要测内核替应用直连、切网、物理网卡已有长连接和第二张网卡。需从系统读回实际规则，不能只看配置值 |
| P0 · macOS | 此版[严格路由设置在 macOS 不生效](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/route/desktop.rs#L59-L73)。[未配置地址的协议族不会新增接管路由](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/route/ranges.rs#L77-L98)。[巡检](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/platform/macos_tun.rs#L43-L73)只测固定的 `198.18.0.9`，任何 utun 前缀都可能被判健康 | 双栈网络上要重点测 IPv6 字面地址、应用自带解析、多个 VPN 和自定义 Fake-IP 地址池。核对具体接口和真实测试出口，路由错误也可能只导致丢包 |
| P1 · Linux | [严格路由](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/route/linux.rs#L68-L76)对缺少隧道地址的协议族设置不可达规则 | 在隔离的网络命名空间里验证策略路由优先级、排除网段、IPv6 和接口重建。不能推断异常退出后仍有保护 |
| P1 · Android | [VpnService 范围和 DNS](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/android/java/src/app/clashlite/android/ClashLiteVpnService.java#L190-L222)区分包含与排除应用。[地址配置](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/android/java/src/app/clashlite/android/VpnAddresses.java#L16-L31)开启 IPv6 时添加默认路由，未启用时不主动放通该族。[Android 对未配置协议族的默认行为](https://developer.android.com/reference/android/net/VpnService.Builder#allowFamily(int)) | 已建立的 VPN 内，完全未配置的地址族默认阻断。未被纳入的应用、权限撤销、VPN 切换和进程死亡另测。断开期间是否禁止联网取决于系统 VPN 策略。[Android 常开与禁止无 VPN 联网](https://developer.android.com/develop/connectivity/vpn#always-on) |

## 三、DNS、浏览器与客户端自己的请求（源码核对）

| 路径 | 当前证据 | 保护要求 |
| --- | --- | --- |
| DNS 查询 | [配置生成](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/core.rs#L611-L715)在未明确设 DNS 时使用 DoH 与 Fake-IP，并为引导解析、代理服务器域名和某些直连解析填充物理 DNS 快照或公共 DNS 地址。客户端会[保留部分路由例外](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/core.rs#L718-L735)，其中有[组网软件使用的地址范围](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/dns.rs#L29-L35) | 分开记录代理服务器域名、用户目标域名、公司内部域名的解析路径。加密不代表经过代理，劫持 53 也不覆盖应用主动发出的 DoH、DoT。受保护目标禁止静默回到物理解析器。域名规则需要先解析时也必须执行同一限制。公司内部域名仅交给获准的企业解析器 |
| WebRTC、QUIC | [STUN 例外](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/dns.rs#L24-L33)只是 Fake-IP 过滤条件。应用内[手动检测页](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/assets/webrtc-check.html#L17-L80)与真实目标应用的流量不同。多网卡或允许直连时，WebRTC 可发现额外的公网地址。[RFC 8828 第 3 节](https://www.rfc-editor.org/rfc/rfc8828.html#section-3) | 在受控 STUN 服务器核对来源。区分私网地址、本地 mDNS 名称、公网映射和中继地址。没有候选应记作未验证。不要只封 UDP/443，会影响协议功能且遗漏其他目的端口 |
| 首页 IP、地图、连通性测试 | 系统代理或 TUN 开启时，[查询路径](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/ipinfo.rs#L93-L107)要求运行中的本地 HTTP 端口。两者都关且状态允许时，[桌面查询](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/ipinfo.rs#L172-L200)显式绕过 HTTP 代理，向 IP 查询服务请求本地出口信息。[卡片刷新](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/ui/dashboard.rs#L842-L895)随状态键变化触发。地图还可能采纳节点地区。[连通性测试](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/probes.rs#L47-L106)也有显式路径 | IP 遮罩只改显示。当前查询不能证明 TUN 覆盖原生应用。建议区分“代理端口出口”“本机实际路径”和“节点标注地区”。无接管或刚失去接管时，受保护会话暂停一切本地 IP 自动查询，主动检测前告知用户。不能为了检测泄漏先主动向外部服务暴露地址 |
| 订阅与规则 | 桌面订阅[默认为 Auto](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/subscriptions/fetch.rs#L257-L264)。[下载逻辑](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/subscriptions/fetch.rs#L365-L390)只有 Proxy 强制本地端口，Direct 关闭 curl 代理，Auto 未强制出口。Android [网络桥](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/android/java/src/app/clashlite/android/AndroidBridge.java#L453-L468)也区分是否明确指定代理 | 使用 HTTP 代理与被 TUN 接管是两件事。订阅本身、内核提供器、规则集分别测冷启动、重定向、失败重试、下载前组为空。严格模式没有授权出口时等待，不能为启动方便让全部请求直连 |
| 更新、地理库、智能规则与测速 | 更新器[取得端口](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/service.rs#L946-L952)后[应用本地代理](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/updater.rs#L936-L975)，[重试使用相同路径](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/updater.rs#L1333-L1344)。[地理库](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/geo.rs#L303-L333)和[智能规则](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/smart.rs#L414-L436)也按可选端口下载。[带宽测试](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/bandwidth.rs#L91-L114)有自己的探测端口 | 没有端口时不能保证走指定出口。有端口时还需校验最终规则及组成员。明确限定哪些测试可临时用不同节点，记录实际选择与取消状态，默认不把下载失败改成绕过代理 |
| WebDAV | [原生客户端](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/features/migration/webdav.rs#L164-L191)和 [curl 路径](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/features/migration/webdav.rs#L225-L255)主动避开环境代理，以避免认证请求进入非预期代理 | 单开系统代理时存在不经该代理访问的机会。TUN 仍可接管，不能据代码断言已经公网直出。严格模式下只允许显式受信路径，保留私有地址和凭据保护 |

## 四、如何使用本次结论

- **P0** 先修可复现的两条出口决策，再验证独立断网保护、真实 ICMP 和未覆盖的协议族。原有“跟随规则”兼容测试继续保留，新增“指定代理组”用例检查最终结果。
- **P1** 核对 DNS、WebRTC、客户端自身请求及网络切换，检查排除范围是否符合用户授权。优先级用于安排核查顺序。对任何声称受保护的路径，只要出现未授权直连，就不能通过该范围的验收。
- **证据保留**　原始 CSV 保留旧版结论。候选版本另存测试结果，记录入口、协议、来源与失败阶段。[复查说明](evidence/README.md) 列出样本编号和观察窗口，[验收矩阵](validation.md) 列出真实系统还要补测的部分。

[查看完整架构](architecture.md) · [返回 1.0 目标](README.md)
