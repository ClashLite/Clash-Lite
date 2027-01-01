# 双仓架构与代码归属

[1.0 目标](README.md) · [应用接管](capture.md) · [出口与断网保护](protection.md) · [同步上游](sync.md)

**决策**　Concord 在转发时执行出口约束。Clash Lite 管理本机授权、系统接管、独立保护和用户反馈。两仓分别编译、测试和版本化。每个数据包都要做的检查留在转发路径，内核退出后仍要生效的限制交给独立于它的系统机制。

[Concord](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/.agents/project.md) 是独立实现的 Rust 代理内核，兼容 Clash 配置和多项 Mihomo 行为。Clash Lite 维护 [concord-net/concord](https://github.com/concord-net/concord) 的 [组织 fork](https://github.com/ClashLite/concord)。保持现有分发方式，客户端原创代码和内核各自保留许可与来源说明，见 [NOTICE](../../NOTICE) 和 [内核清单](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/Cargo.toml#L45-L49)。新增跨仓链接或打包形式需要重新核对许可、对应源码和第三方声明。

## 数据怎么走

以下为目标设计。用户选择应用与出口后，系统需要先识别原始发起者。内核只对进入它的流量作出转发决定。也可下载[四个场景的交互图](routing.html)在本地打开。

```mermaid
flowchart TD
    U["Clash Lite · 本机授权和例外"] --> P["平台适配与系统保护"]
    A["应用发起新连接"] --> P
    P -->|"明确未选中或获准例外"| O["沿原系统路径"]
    P -->|"原始 IP 包"| D["Device / serve_device"]
    P -->|"TCP 流或 UDP 报文"| H["FlowHandler"]
    D --> H
    H --> S["绑定可信身份、授权组和策略代次"]
    S --> R["规则匹配与组解析"]
    R --> E{"最终路径符合授权？"}
    E -->|"允许"| N["通过已授权节点拨号"]
    E -->|"拒绝"| X["阻断本次请求并记录原因"]
    P -->|"保护范围内归属冲突或内核离线"| X
    N --> B["按原会话回包给应用"]
```

| 场景 | 发起连接的程序 | 应有的可见结果 |
| --- | --- | --- |
| 只开系统代理 | 不读取代理设置的原生客户端 | 可能沿系统原路径访问。界面不能标注该应用已接管 |
| 只接管指定应用 | A 与 C 同时访问相同地址，只选 A | A 经授权节点返回，C 沿原路径返回。交换选择后结果随之交换 |
| 同时存在企业 VPN | 用户批准的公司网例外 | 由原 VPN 路由和分域解析处理，其他受保护目标仍受授权约束 |
| 选定节点无法承载 UDP | 受保护的 QUIC 会话 | 在允许的组内按用户策略另选可用出口，或明确拒绝。禁止改走本地直连 |

## 代码分工

下表列出目前的落点和建议增量。标为“拟新增”的路径均属于设计，不代表仓库中已有对应功能。

| 责任 | 首选落点 | 实现要求 |
| --- | --- | --- |
| 连接身份与出口约束 | Concord [crates/tunnel](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tunnel/src/lib.rs)，拟新增 `src/egress/` | 集中维护策略、判定、身份、拒绝原因与回归测试。规则开始前绑定保护范围，拨号前核验解析后的实际路径，TCP 和 UDP 复用 |
| 系统流量进入内核 | Concord [crates/engine](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/engine/src/tun.rs)，拟新增 `src/capture/` | 组合平台输入、流与回包通道。管理会话启动、撤销、配置代次及资源上限，复用已有转发路径 |
| 包、协议与主机套接字 | Concord [tun](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tun/src/stack/mod.rs)、[net](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/net/src/sockets.rs)、[platform](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/platform/src/lib.rs) | 保持一个用户态协议栈，平台差异留在适配层。直接拨号和 ICMP 经过既有套接字入口，不能遗漏内核代应用发起的连接 |
| DNS 和配置 | Concord [config](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/config/src/profile.rs)、[dns](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/dns/src/lib.rs) 与 [tunnel](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/crates/tunnel/src/dns_upstream.rs) | 分开处理节点引导、业务域名、企业解析。配置只解析意图，带网络副作用的工作由运行时执行 |
| 跨进程控制 | Concord [控制协议和宿主职责](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/.agents/project.md)与 Clash Lite [内核管理](../../src/core.rs) | 复用现有受保护的控制通道，确认能力、提交策略、返回生效范围。桌面进程和 Android 嵌入入口保持同一语义 |
| 用户偏好与授权 | Clash Lite [网络设置](../../src/features/network/mod.rs)、[应用分流](../../src/routing.rs)、[服务](../../src/service.rs) | 本机保存授权、应用选择、例外、冲突提示和版本迁移。订阅不能启用系统能力，Kotlin 与桌面 UI 不重复实现内核规则 |
| 断网保护与系统恢复 | Clash Lite [network.rs](../../src/network.rs)、[平台目录](../../src/platform/)、[Android VPN](../../android/java/src/app/clashlite/android/ClashLiteVpnService.java) | 管理本实例的系统资源、恢复凭据和权限。需在转发进程退出后仍有效的保护由独立运行的辅助程序或系统 VPN 策略维持 |
| 请求与结果展示 | Clash Lite [首页](../../src/ui/dashboard.rs)、[IP 查询](../../src/ipinfo.rs)、[测试](../../src/probes.rs)、[诊断](../../src/diagnose.rs) | 各请求声明用途和允许的路径。界面读取服务快照，标明观测对象、时间和未验证项目 |

### 何时拆 crate

- 先使用现有模块。将核心判定放到 `crates/tunnel/src/egress/`，建议按 `policy.rs`、`decision.rs`、`identity.rs` 和 `tests.rs` 组织。上游现有文件只放必要调用，避免为每种入口复制一套决策逻辑。
- 出口判定或接管逻辑出现独立使用者、可单独测试的稳定接口后，再考虑 Concord 下的 `concord-egress`、`concord-capture`。新增依赖需满足 [分层规则](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/.agents/rules.md) 与 `cargo xtask check-layers`。
- 客户端出现多个真正共用的调用方时，再考虑 `crates/clashlite-network-policy` 和 `crates/clashlite-network-guard`。前者负责授权与校验，后者负责系统保护。Rust 库本身不提供独立的进程生命周期。
- 不在客户端引入整份 Concord 工作区。保留桌面独立程序和 Android CLI/JNI 构建，内核侧的差异与对应测试应能独立审查。见 [升级流程](sync.md)。

## 客户端和内核需要约定什么

这是拟议的最小接口，字段含义先于具体传输格式。实现前核对当前桌面控制端口、移动端绑定和协议版本，不把示例当成已存在的端点。

| 交互 | 必须携带或返回 | 异常时的行为 |
| --- | --- | --- |
| 查询能力 | 协议版本、可识别身份、可接收的协议与地址族、保护范围、是否具备独立阻断能力 | 客户端、内核和平台三者取交集。若能力缺失，新功能不可启用。已生效的严格范围保持阻断并给出可恢复原因 |
| 应用策略 | 会话标识、单调递增的代次、授权身份、允许的组、例外、DNS 路径和失败处理 | 校验通过后整体生效，回报生效代次和实际覆盖范围。重复提交同一内容可安全重试。乱序、未知或缺失授权拒绝 |
| 记录决策 | 合成流编号、代次、协议族、入口、命中规则类别、最终出口类型、阶段与原因 | 不记录凭据、内容、完整目标或本机应用清单。不使用节点名称代替真实出口类型 |
| 停止或恢复 | 区分主动解除、仅关窗、升级重启、崩溃、第三方接管。回报剩余资源与所有者 | 只撤销本实例仍持有的资源。旧会话的回调无权解除新代次的保护 |

控制配置只从受信任的本机宿主进入。使用已有身份校验，验证会话、长度和调用者权限。高权限部分不接受任意目标或可执行文件路径。正常业务流量不经 UI 转发，关闭新功能时不额外扫描进程、启动助手或分配逐包队列。

[现有三层职责](../ARCHITECTURE.md) · [应用归属与首包](capture.md) · [故障行为](protection.md) · [回到清单](README.md)
