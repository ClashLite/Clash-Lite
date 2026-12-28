# 接管与恢复

- [network.rs](../network.rs) 管理接管与备份，配置业务校验归 [features/network](../features/network/)，系统调用按平台隔离。只恢复仍归本实例管理的设置。使用实际监听端口，关闭共享时核对额外入站和 DNS。
- 用 [recovery_tests.rs](recovery_tests.rs) 的模拟路径覆盖端口冲突、失败回滚、外部改写、重复恢复和崩溃。默认测试不得碰真实桌面设置。
- 真实接管遵守[根指南](../../AGENTS.md)。要求显式授权、可恢复隔离系统、变更前快照与退出后验证。worktree 和独立数据目录不能隔离系统网络。
