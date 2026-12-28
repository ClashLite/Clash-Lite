# Rust 源码

- 先查[架构职责](../docs/ARCHITECTURE.md#三层职责)。[lib.rs](lib.rs) 导出共享业务，[main.rs](main.rs) 挂载桌面 UI，[agent_main.rs](agent_main.rs) 是无 UI 的 macOS 后台。不要在共享库里反向依赖 UI。
- 文案以 [zh-CN.json](../locales/zh-CN.json) 为基准，所有语言同步键和占位符。复用类型化文案与已有错误。每个新增 unsafe 写明指针、线程与生命周期的安全前提。
- 用 `cargo test --locked --lib` 验证共享库，用 `cargo test --locked --bin clashlite` 验证桌面入口。工作区成员按包名用 -p。确认实际执行数，交付前跑完整检查。
