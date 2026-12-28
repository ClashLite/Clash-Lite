# 订阅与协议回归

使用锁定版本的 Concord 可执行文件和源码。所有地址均由测试生成，仅在回环接口启动监听。WireGuard 和 MASQUE 使用独立的内存网络栈。不要传入实际订阅、密钥或在线节点。Python 3.10+ 环境需安装 cryptography，扩展用例另需 paramiko、h2、aioquic。这些依赖不进入 APK。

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
