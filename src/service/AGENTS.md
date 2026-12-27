# 后台与会话

- [status.rs](status.rs) 定义 Message 和 Status。沿 [commands.rs](../commands.rs)、[service.rs](../service.rs)、[session.rs](../session.rs) 核对发送、执行、快照发布和 UI 订阅。macOS 另查 [mac_lite.rs](../mac_lite.rs) 的 IPC 通道。
- 查询、持久化、网络、启停、异常恢复分别查 queries、store、net、lifecycle、revive。定时工作不能依赖窗口存在。异步结果核对代际，落盘失败保留旧状态。
- 回归覆盖关窗、重复请求、失败恢复和过期结果。查 [tests.rs](tests.rs) 与 [concurrency_tests.rs](concurrency_tests.rs)。默认只跑非忽略测试。
