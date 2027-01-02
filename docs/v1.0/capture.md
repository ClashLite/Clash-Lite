# 按应用接管网络

[1.0 目标](README.md) · [双仓分工](architecture.md) · [出口保护](protection.md) · [验收矩阵](validation.md)

## 1. 演示范围

**首个可以演示的行为**　关闭系统代理和全机 TUN。两个测试应用同时通过原生网络库访问同一个测试服务。用户只选 A，A 的请求经指定出口 B 到达并收到响应，未选的 C 沿原网络到达。关闭接管后，A 的下一条新连接恢复原路径。全程不写系统代理、PAC、默认路由或系统 DNS。

这个演示回答三个问题。应用不读取系统代理时能否接到请求，能否准确区分两个访问相同目标的进程，失效或退出后其他应用能否继续联网。真实应用只在这三个问题得到答案后验证。

**1.0 目标范围**　计划处理选定应用新发起的 TCP、UDP 及其回包，含 IPv4、IPv6 和具备 UDP 能力的节点上的 QUIC。首个原型只做 TCP/IPv4。现有长连接不迁移。外部主动连入本机监听端口、端口映射、原始套接字、共享系统服务的代发请求、整机 DNS 防泄漏均独立评估。全机 TUN 的既有行为保留。

## 2. 以 Gemini 桌面端为例定位问题

观察起点是仅开启系统代理时出现的连接问题。尚未验证 Gemini 的实际请求路径。仅在获准的测试机上，先固定版本、测试节点和同一个操作。每轮从新会话开始，标出开始与结束时间。对照系统看到的连接归属、Concord 入口、规则判定、出口和实际结果。只记录匿名流编号、协议族、状态与计数，不收集请求内容、令牌、完整地址或个人应用清单。

| 观察结果 | 如何判断 | 优先动作 |
| --- | --- | --- |
| 系统没有发现目标新连接 | 可能复用旧连接，或通过另一个进程发起 | 关闭测试应用的旧连接再测，确认独立程序、PWA、WebView 或共享服务 |
| 应用直连目的地址，Concord 无对应入站 | 先用网关记录确认它是否绕过当前代理入口 | 验证按应用接管，另以隔离机 TUN 做对照 |
| 有对应入站，进程未知或判成宿主 | 入口正常，归属信息丢失或共享 | 先修进程归属，不把全部浏览器或 WebView 归给 Gemini |
| 入站正确，最终出口为 DIRECT | 检查用户规则顺序、模式、代理组最终节点和 UDP 能力 | 先修分流或出口选择，单加接管不能解决 |
| 出口正确，应用仍失败 | 区分 DNS 失败、传输超时、出口限制与服务端响应 | 用相同代理组跑独立协议探针。不能用连接列表推断业务可用 |

应用使用原生 DLL、SO 或独立网络库，不能据此断定它一定忽略系统代理。若 PWA 与其他网站共用同一个联网进程，按进程无法稳定区分一个标签页。优先选独立运行实例或用已有域名分流，产品应明确显示此限制。仅凭 `/connections` 没有记录也不能判断漏接，短连接可能在采样间隔内结束。

## 3. 现有代码能复用到哪里

| 当前代码与证据 | 对方案的影响 |
| --- | --- |
| [Clash Lite 的启动配置](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/core.rs#L440-L447) 与 [应用分流](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/routing.rs#L438-L459) | Windows、macOS 缺省设置进程查询，现有应用映射生成 PROCESS-NAME。保留旧规则语义，新增的接管授权单独存放 |
| [Concord 桌面 TUN 兼容说明](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/docs/compatibility.md#L793-L802) | 内核忽略部分按包名、UID 等缩小 TUN 范围的选项。仅改 YAML 无法兑现桌面按进程接管 |
| [Device 与 serve_device](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/stack/mod.rs#L176-L185) 和 [现有 Port 与 Sink](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/engine/src/tunnels.rs#L26-L72) | 已能在用户态把一组 IP 包转换成流，不必为按应用接管创建全机 TUN。包型适配器复用这段代码 |
| [FlowHandler](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/common/src/flow.rs#L14-L53)、[FlowMeta 与 UdpFlow](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/common/src/meta.rs#L171-L217) 和 [归属查询](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tunnel/src/route.rs#L265-L278) | 已有 TCP、UDP 入口。新入口要传递可信应用身份，现有 FlowMeta 没有可直接填入的 PID 字段。不能让转发助手冒充原应用 |
| [现有 Windows WFP 代码](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/route/wfp.rs#L7-L41) | 服务于 strict-route 的允许和阻止规则。可参考动态会话生命周期，仍需新的按应用转发入口 |
| [UDP 规则候选处理](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tunnel/src/route.rs#L553-L566) 和 [回归用例](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/engine/tests/e2e.rs#L1513-L1557) | UDP 出口不支持时会跳过该候选，后续规则可能直连。保留普通规则的兼容行为，对明确指定出口的应用单独约束最终出口 |

桌面和 Android 的锁文件都指向 Concord `v0.1.1+5`。检查时 Windows x64 测试内核摘要与桌面锁文件一致。客户端的[兼容性清单](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/src/features/compat/capabilities.json#L6-L8) 仍记为 `v0.1.1+3`，不能据此判断运行时能力。新功能需在运行时确认内核和平台助手同时支持。

## 4. 两种输入共用转发内核

平台适配器先分辨应用、原始目标和协议。可以获得 IP 包的平台使用 `Device → serve_device → FlowSink`，已经提供 TCP 流或 UDP 报文的平台直接接入 `FlowHandler`。两条路径都要在规则匹配前绑定可信应用身份，并在发起真实连接前验证出口。回包沿原会话返回。见 [流量图与代码归属](architecture.md)。

### 4.1 应用与权限

- **客户端**　在现有「规则 → 应用与网站分流」里加「接管此应用的新连接」，初始关闭。授权属于本机，订阅、规则集和导入文件都不能主动申请系统权限。旧用户升级后无行为变化。启用时告知范围、失败行为和系统权限。
- **平台助手**　只负责授权、识别、接收和回送。Windows 高权限组件按需运行，界面和转发逻辑保持普通权限。进程间通信限制本机用户与会话，校验对端身份、版本、消息长度和会话代次。避免接受可任意指定目标、进程身份或加载路径的开放接口。无须注入应用、安装根证书或解密 TLS。
- **Concord**　会话交给现有引擎管理。原型先在 `crates/engine` 增加独立入口，平台差异留在系统适配层。在没有第二个调用方前无需拆分一整套新服务。正式接入再按现有 crate 层次检查依赖。

### 4.2 识别与分流

1. **授权身份**　Windows 持久化应用包标识或规范化程序路径，适用时校验发布者。运行期绑定 PID 与进程创建时间。macOS 使用签名身份，Linux 优先独立 cgroup，Android 按包名与 UID。进程名相同、PID 被复用都不能继承授权。
2. **子进程**　先只允许指定进程和能验证归属的专用子进程。共享浏览器、系统解析器、外部登录浏览器和共享 WebView 默认不跟随。证据不足返回「归属不明」。在连接页区分授权应用和实际发起进程。
3. **流身份**　以会话代次、协议、源与原始目的端点、可用的系统套接字标识关联新流。首次确认后缓存到连接关闭或有界超时。UDP 区分同源多目的、端口复用、同名不同应用和重启代次。发现冲突不猜测。每个新流传一次可信归属，避免逐包查进程或复制路径。仅本机受信入口可提供此信息。
4. **出口**　「跟随规则」保持原规则行为，允许有意直连。「指定代理组」在规则匹配前绑定本机授权范围，出站前验证整条路径及最终出口的实际类型。拒绝内置 Direct、Compatible、无法承载该协议的节点和失效的组，给出原因。防止应用规则被跳过后丢失约束。组切换、重试、UDP 会话复用也要满足该限制。切到全局或直连时仍保持已锁定范围，只有用户明确解除后才能直连。
5. **DNS**　跟随规则时保持系统与公司分域解析。能确认由选定应用自行发出的 DNS 可单独测，系统共享 DNS、本地缓存和加密解析需要分别标记。目的地址为 IP 或看不到域名时按身份选组。严格模式要另行核验 DNS 路径。不能把共用 CDN 地址等价为某个应用，也不能承诺所有 DNS 都通过代理。请求在本地解析阶段就失败时，单做应用接管可能无效。

### 4.3 从原型到严格保护

- **原型**　先验证独立接管。Windows 上只在可回滚的测试环境中关闭系统代理与全机 TUN。按顺序核验授权、节点、版本和冲突，建立内核入口与回包通道，最后启用平台接管。启动失败不扩大接管范围。仅关窗保留会话。
- **原型的限制**　助手退出或身份未确认时，操作系统可能继续沿原路径联网。实验结束要清理本轮资源。此阶段只能声明已识别连接的处理结果，不开放严格保护。
- **严格保护**　先建立独立于内核的阻断条件，再开放流量。已受保护的应用出现身份冲突或助手失联，保持阻断并说明原因。无法隔离受保护范围时拒绝启用。故障、退出和更新按[生命周期约定](protection.md)区分。
- **其他软件共存**　回环、内核持有的必要通道、明确授权的公司网例外由原所有者处理。公司 VPN 也可能下发公网前缀或全隧道路由。不能把所有私网地址或其他代理的本地端口当作通行证。识别不清时提示冲突，不替用户关闭外部服务。
- **后续组合**　独立接管验证通过后，再验证与系统代理、全机 TUN 的组合。识别已经经过本地 mixed-port 或其他受信入口的会话，避免同一请求接管两次。旧流量不能平移到新入口，严格模式启用前应关闭或隔离不符合策略的旧连接。

## 5. 平台选型与切换条件

| 平台 | 首选验证路线 | 需要先证明的限制 |
| --- | --- | --- |
| Windows x64 | 隔离机用官方签名 WinDivert 做小范围实验，连接适配到现有包入口。应用选择、归属和出口策略自主实现 | 网络包层无 PID。必须独立验证 SOCKET 或 FLOW 事件关联、首包先到、UDP 无连接发送、PID 重用、未选流量开销。可参考 [WinDivert 文档](https://reqrypt.org/windivert-doc.html#divert_layers) 与 [mitmproxy_rs 的平台拆分](https://github.com/mitmproxy/mitmproxy_rs#contributing) |
| Windows 正式候选 | 如果第一包漏接、误接管或干扰旁路，评估 WFP ALE 应用级重定向与独立服务。另验 UDP 和并存 | [微软重定向机制](https://learn.microsoft.com/en-us/windows-hardware/drivers/network/using-bind-or-connect-redirection)需要 callout。驱动开发、[签名](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/kernel-mode-code-signing-policy--windows-vista-and-later-)、安装升级、ARM64 和安全软件兼容性单独排期 |
| macOS | [NETransparentProxyProvider](https://developer.apple.com/documentation/networkextension/netransparentproxyprovider) 按[来源签名](https://developer.apple.com/documentation/networkextension/neflowmetadata/sourceappsigningidentifier)选择 TCP/UDP 流，直接送入流入口 | 及早验证 Network Extension 权限、签名、安装授权和 DNS 语义。不能承诺识别所有共享宿主内的页面 |
| Linux | 先支持由独立 [cgroup v2](https://docs.kernel.org/admin-guide/cgroup-v2.html) 启动的应用，结合策略路由与 [TPROXY](https://docs.kernel.org/networking/tproxy.html)，复用现有透明入站 | 在网络命名空间里测本地产生的流量、原目的地、UDP 回包和规则回收。已有进程、容器和桌面启动器需单独验 |
| Android | 复用现有 [ClashLiteVpnService](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/android/java/src/app/clashlite/android/ClashLiteVpnService.java#L183-L203) 的包名范围及 socket 保护 | [系统 VPN 接口](https://developer.android.com/develop/connectivity/vpn#per-app)同一用户或工作资料只能有一个活跃服务。更新名单需重建。空名单可能扩大范围，目标全部未安装时停止启用 |

首版 Windows 限测试目标和隔离环境。WinDivert 可能需要处理随后放行的非目标包，所以要量化旁路性能。若产品硬要求非目标流量绝不经过用户态助手，应直接评估应用级系统机制。不能靠扩大抓取范围或延长等待时间掩盖归属缺陷。

## 6. 如何判断首个原型值得继续

优先完成 [V01 至 V04](validation.md) 的最小对照。先用合成原生 TCP 请求验证应用身份和回包，再测真实应用。若两个不同程序访问相同目标时不能在首包前准确区分，停止扩大接管范围。若连接已经进入内核但经未授权出口发出，先修 [出口约束](protection.md)。若出口和回包都正确，再检查域名解析、远端响应和业务限制。

[回到 1.0 工作清单](README.md)
