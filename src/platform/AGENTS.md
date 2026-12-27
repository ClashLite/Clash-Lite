# 平台适配

- 共享入口见 [mod.rs](mod.rs)，Unix 与 Windows 各自管理实例和进程。TUN 授权与生命周期查 [macos_tun.rs](macos_tun.rs)、[linux_tun.rs](linux_tun.rs)。系统代理恢复遵循[网络指南](../network/AGENTS.md)。
- 用 cfg 限定平台依赖，核查句柄、失败清理和子进程退出。不要在通用回归中触发提权。新增辅助程序同步核对[打包指南](../../scripts/AGENTS.md)。
- 分别记录宿主测试、目标编译和目标系统实测。macOS 无 UI 入口另跑 `cargo clippy --locked --no-default-features --bin clashlite-agent -- -D warnings`。
