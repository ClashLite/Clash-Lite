# 订阅与协议回归

使用锁定版本的 Concord 可执行文件和源码。所有地址均由测试生成，仅在回环接口启动监听。WireGuard 和 MASQUE 使用独立的内存网络栈。不要传入实际订阅、密钥或在线节点。Python 3.10+ 环境需安装 cryptography，扩展用例另需 paramiko、h2、aioquic。这些依赖不进入 APK。

## Compose 共享导入实测

Windows 回环，主仓库共享导入与本地 Concord。每个输入分别走文本与暂存文件，两条路径的解析结果相同后，才使用固定回环目标测试内核。延迟值不代表公网速度。手机系统分享、文件授权和 VPN 在 [真机矩阵](android-compose-qa.md) 单独验收。

本轮 M16 共用 DNS 配置调整后重新执行了下表全部输入，`m06-protocols-44.log` 的 38 组记录与表格逐项相符。22 组 YAML、7 组 Base64 和 7 组分享链接完成指定链路的测速和收发。另两组 YAML 仅核对无对端时不会转为直连。

| 样本 | YAML | Base64 | 分享链接 | 内核加载 | 测速和指定出口回包 |
| --- | --- | --- | --- | --- | --- |
| anytls | 通过 | — | — | 通过 | 通过 |
| easytier | 通过 | — | — | 通过 | 无对端，测速失败且未直连 |
| gost-relay | 通过 | — | — | 通过 | 通过 |
| http | 通过 | — | — | 通过 | 通过 |
| hy2 | 通过 | 通过 | 通过 | 通过 | 通过 |
| hysteria | 通过 | — | — | 通过 | 通过 |
| hysteria2 | 通过 | 通过 | 通过 | 通过 | 通过 |
| masque-h2 | 通过 | — | — | 通过 | 通过 |
| masque-h3 | 通过 | — | — | 通过 | 通过 |
| mieru-tcp | 通过 | — | — | 通过 | 通过 |
| mieru-udp | 通过 | — | — | 通过 | 通过 |
| naive | 通过 | — | — | 通过 | 通过 |
| openvpn | 通过 | — | — | 通过 | 无对端，测速失败且未直连 |
| shadowquic | 通过 | — | — | 通过 | 通过 |
| snell | 通过 | — | — | 通过 | 通过 |
| socks5 | 通过 | — | — | 通过 | 通过 |
| ss | 通过 | 通过 | 通过 | 通过 | 通过 |
| ssh | 通过 | — | — | 通过 | 通过 |
| ssr | 通过 | — | — | 通过 | 通过 |
| trojan | 通过 | 通过 | 通过 | 通过 | 通过 |
| tuic | 通过 | 通过 | 通过 | 通过 | 通过 |
| vless | 通过 | 通过 | 通过 | 通过 | 通过 |
| vmess | 通过 | 通过 | 通过 | 通过 | 通过 |
| wireguard | 通过 | — | — | 通过 | 通过 |

共 38 项输入，其中 36 项有测试对端。横线表示未提供该输入形式。hy2 是 hysteria2 的别名，TCP、UDP 和不同 HTTP 版本按实际测试样本分行。OpenVPN、EasyTier 的实际组网仍未证明。

## 基础与扩展

```powershell
python scripts/android_protocols.py .local/p0-core/concord.exe --extended --offline
```

脚本先编译共享解析器的测试程序，再生成临时证书、节点和回环服务。正向用例逐项要求导入成功、启动成功、测速成功、连接链包含目标节点、实际 HTTP 响应含测试标记。测速值只用于检查能否建立连接。SSH 使用临时 ECDSA 主机密钥。SSR 覆盖 origin 与 plain 组合。无服务端的 OpenVPN、EasyTier 必须能导入并启动，随后测速失败且未收到直连标记。

## 隧道对端

在仓库根目录执行。目标目录必须是全新路径。先按 Concord 的构建要求准备 Rust、CMake、Clang 和平台编译工具。Windows 下固定测试构建的调试信息设置能降低链接开销。

```powershell
python scripts/android_protocol_peers.py .local/concord-src .local/peer-src
Push-Location .local/peer-src
try {
    $env:CARGO_PROFILE_TEST_DEBUG = "0"
    cargo test --locked -j 2 -p concord-proxy --lib --no-run
} finally {
    Pop-Location
}
# 将 --peers 后的路径替换成 cargo 最后打印的测试程序路径
python scripts/android_protocols.py .local/p0-core/concord.exe --extended --offline --peers PATH_TO_CONCORD_PROXY_TEST
```

仅在临时副本内追加测试入口，不修改上游源码或运行包。完整矩阵包含 WireGuard、MASQUE HTTP/2 与 HTTP/3。核对每条 matrix 与 offline matrix 输出以及进程退出码，任何缺项、超时或清理异常都需要复查。不要提交临时目录、私钥或节点配置。

上游还有一组可以单独执行的协议测试。运行 `PATH_TO_CONCORD_PROXY_TEST openvpn:: easytier:: --test-threads=1`。其中两项真实组网测试需要额外构建 EasyTier 动态库，默认 APK 未打包该库。不能据配置通过或无对端失败推断支持实际组网。

主机回环不覆盖 Android 系统文件选择器、系统分享、VPN 授权或实际应用身份。真机使用相同的合成配置，在独立 Dev 版逐步确认导入、切换、测速与系统隧道回包。

## 两个包访问同一域名

这是独立 Dev 的封闭回环测试。工具不更改电脑代理或系统路由，不读正式版，不扫描已装应用，不自动安装或启动 VPN。需要 Python 3、Android SDK 35、Build Tools 35.0.0、JDK 及 Android 默认调试密钥。先在本地运行以下命令。

```powershell
python android/tests/build_probes.py
python -B android/tests/verify_routes.py .local/p0-core/concord.exe
```

构建输出为 `.local/route-probes/alpha.apk` 与 `beta.apk`。两个应用均叫「ClashLite QA 测试」，包名分别为 `app.clashlite.qa.alpha` 和 `app.clashlite.qa.beta`。可据此验证中文搜索、同名区分及卸载后刷新。主机验证启动临时 Concord，用本地进程名代替 alpha 测试应用规则，再用不匹配当前进程的配置验证域名规则。基础配置使用合成 DNS 地址。另有 `sub-a.yaml`、`sub-b.yaml` 和 `set-a.yaml`、`set-b.yaml` 两组，分别把应用条件放进子规则和内嵌规则集。两组关闭 DNS，避免因为 DNS 开启而掩盖隧道选择错误；主机直接以域名发送 CONNECT。只接受 one.test 和 two.test 的 CONNECT 请求，回包为一个字节，出口不会向外转发。默认规则拒绝其他流量。主机通过不能证明 Android UID 识别正常。

### 真机操作

1. 只在获授权的测试手机安装上述两个 QA 包及 Dev。先确认系统没有其他 VPN。若安装较早的 QA 包时包含界面自动化工具，覆盖前应结束其操作并保留测试所需的构建副本。
2. 在电脑启动 `python android/tests/route_fixture.py`，15 分钟后自动退出。用 `adb -s SERIAL reverse --list` 确认 19280–19283 未被占用，用 `adb -s SERIAL reverse --no-rebind tcp:19280 tcp:19280` 设置回环映射，对另外三个端口分别重复。不要移除已有映射。
3. 在 Dev 界面导入 `http://127.0.0.1:19280/a.yaml` 和同目录的 `b.yaml`。选择原订阅规则，关闭会覆盖 DNS 的自定义设置，先确认 VPN 仅包含上述两个 QA 包。切勿将默认拒绝的 QA 配置用于整机。
4. 从界面选 A，启用临时 VPN。分别执行下列两条指令。再从界面切换 B 并重复，记录命中规则、两条出口日志及返回标记。每步截图，避免截入个人数据。

```powershell
adb -s SERIAL shell am start -n app.clashlite.qa.alpha/qa.fixture.RouteProbe --ez probe true
adb -s SERIAL shell am start -n app.clashlite.qa.beta/qa.fixture.RouteProbe --ez probe true
adb -s SERIAL logcat -d -s ClashRouteQA:I
```

| 配置 | alpha 访问两个域名 | beta 访问两个域名 |
|---|---|---|
| A | PROCESS-NAME，均为 90 | DOMAIN，均为 91 |
| B | PROCESS-NAME，均为 91 | DOMAIN，均为 90 |

另有独立对照 `direct.test:19283`，两份配置均应返回 92。合成地址进入 VPN 后由首条域名规则命中 DIRECT，内核按静态 hosts 解析至回环监听器。必须保留 `use-hosts: false`，否则 DNS 会提前返回回环地址，探针将拒绝测试。验收时同时检查客户端回包、内核 DIRECT 记录与本地监听日志。

只包含 alpha 时，beta 应报告 bypass 且不发起请求。无活跃网络或无法读取网络能力时应报告 unavailable，不能视作绕过 VPN。没有合成地址、DNS 失败、超时、收到错误标记或 VPN 中途变更都不能算通过。若系统拒绝包名枚举，使用完整包名搜索，不修改手机安全设置。

结束后先从 Dev 停止临时 VPN 并检查系统状态，清理 QA 订阅及测试选择，仅移除本轮建立的四个映射和本轮安装的测试包。退出电脑回环服务。不要操作正式应用。
