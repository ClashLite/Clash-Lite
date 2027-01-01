# Windows x64 回环基线 · 2027-01-01

[1.0 目标](../README.md) · [审查结论](../audit.md) · [候选版本验收](../validation.md)

**要回答的问题**　当流量已进入 Concord，指定的组无法承载 UDP 或被筛空时，旧内核最终会访问目标、尝试代理，还是不给出响应？

[31 条原始观测](concord-egress-baseline.csv) · [复查脚本](verify_concord_egress.py) · [当时的桌面锁文件](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/scripts/concord.lock)

## 固定测试条件

| 项目 | 内容 |
| --- | --- |
| 版本 | Windows x64，Concord `v0.1.1+5`，源码 `97cb089a9871cfc993ff7aa70e43fe43ef8fdae6` |
| 内核 SHA-256 | `55320193243ca14d679abca1e45eee15a535f138e9f09c0d11188351cc70144d` |
| 客户端与样本 | 原生 Windows `python.exe` 作为测试程序。24 个 UDP、7 个 TCP 样本，各用独立配置和临时内核 |
| 入口与观测 | 本机混合端口上的 SOCKS5，随机令牌控制接口。目标为 IPv4 或 IPv6 回环，端口随机。对照目标收到的随机标记、客户端回复、模拟节点和连接表 |
| 范围 | 脚本不启用 TUN、DNS、局域网监听或自动 Geo 更新，不访问真实订阅。未检测公网 IP、真实 QUIC、企业 VPN 或物理接口是否漏接 |

## 重放旧版

需要安装路径为 `%LOCALAPPDATA%\Programs\Clash Lite\concord.exe` 的上述 Windows x64 文件、可用的本机 IPv4 和 IPv6 回环，以及 Python 3 标准库。在仓库根目录手动运行。

```powershell
python -B .\docs\v1.0\evidence\verify_concord_egress.py
```

开始前脚本检查可执行文件摘要。若已经升级，保留当前安装，使用带有对应版本的隔离环境复查。每轮只结束自己启动的测试进程，并在正常结束或异常处理时清理临时目录。不会停止用户正在使用的客户端。此脚本不加入默认 CI，也不自动取得系统权限。

**返回成功表示与旧版观测一致。** 其中包含需要在指定保护模式下改变的行为。新功能应在内核仓库用独立的预期完成回归，不能把摘要换成最新内核继续要求输出相同。

## 怎么读记录

`ipv` 指目标地址族。入口和模拟代理监听采用 IPv4 回环。`mode` 包含测试场景名称，`empty`、`empty_reject`、`echo` 在内核中都运行于规则模式。`observed` 为本次观测，`expected` 是重放基线。`chain` 由实际出口到外层组排列。`rule`、`process` 取自当时的活动连接。没有活动记录时留空。

| 结果 | 条数 | 判据 |
| --- | ---: | --- |
| DIRECT | 11 | 目标收到并回传标记，模拟节点未被访问，实际链首为 DIRECT |
| COMPATIBLE | 4 | 目标直接收发，控制接口同时显示内置 COMPATIBLE 和 Chosen 组。仅针对本样本的内置类型 |
| silent | 12 | 约 0.9 秒的目标观察窗口内未收到标记，也未观察到代理节点连接。不能仅凭该结果区分拒绝、丢包与更长超时 |
| node_pending | 2 | 模拟节点接到了连接但未提供有效响应。窗口内没有观察到目标直达 |
| node_echo | 2 | 本地模拟 SOCKS 节点核对地址与标记后返回数据，客户端收到回包，目标未收到直达数据。模拟节点没有再转发到公网 |

这些样本是刻意选择的路径和正反对照。11 个 DIRECT 中包含主动直连，不应将各类结果数量换算成真实用户的泄漏概率。

## 样本索引

| 编号 | 输入条件 | 观察 |
| --- | --- | --- |
| U01、U02 | UDP 全拒绝与全直连 | silent、DIRECT |
| U03、U05、U06 | UDP 指向仅支持 TCP 的节点，依次添加直连、拒绝或不添加兜底 | DIRECT、silent、DIRECT |
| U04、U15、U16 | 按进程指定仅支持 TCP 的组，分别为 IPv4 直连兜底、IPv4 无兜底、IPv6 直连兜底 | 三者均 DIRECT |
| U07、U11 | 以网络类型匹配同一组，IPv6 与 IPv4 直连兜底 | 两者均 DIRECT |
| U08、U09、U17 | 应用拒绝对照，或在应用组之后继续拒绝同一进程 | 均 silent |
| U10、T03 | 声明支持 UDP 的模拟 SOCKS 节点不应答，或 TCP 选中无响应的 HTTP 节点 | 两者均 node_pending |
| U12 | 跳过不支持 UDP 的节点后命中本地目标拒绝 | silent |
| U13、U14 | 直连模式带拒绝规则，全局模式选仅 TCP 节点 | DIRECT、silent |
| U18 | IPv6 请求未命中另一个进程的拒绝规则 | DIRECT |
| U19、U21、T04、T06 | 组开启全节点选择，名称过滤无结果，应用命中组，最后拒绝 | 两种协议、两种地址族均 COMPATIBLE |
| U20、U22、T05、T07 | 相同空组显式配置 `empty-fallback: REJECT` | 均 silent |
| T01、T02 | TCP 全直连与全拒绝 | DIRECT、silent |
| U23、U24 | 模拟 SOCKS 节点支持 UDP，IPv4、IPv6 各一组 | 两者均 node_echo |

回环案例使用 U、T 编号。新功能验收统一使用 [V01 至 V16](../validation.md)，需要在边界网关和受控服务端补充独立证据。
