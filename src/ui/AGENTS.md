# NSH 界面

- 先读[设计规范](../../design.md)和[开发手册](../../docs/AGENT_TASKS.md#界面开发)。查 [components.rs](components.rs) 与同类页面，复用语义主题、动效与 SVG。组件体只构建一次，变化值在绑定中读取，避免刷新时重建输入框和滚动容器。
- 分段胶囊、操作按钮按内容布局，禁止纵向拉伸。同行卡片等高。短暂提示统一由 Inputs::notify 展示，保留白色卡片、语义色图标和双向外框倒计时。不要插入挤动布局的结果行。
- 业务通过消息交给服务。测试从 [tests.rs](tests.rs) 及模块内用例入手。按[截图要求](../../docs/GUIDE.md#界面截图核对)检查亮暗、多宽度与倍率，另查键盘焦点、长文案和减少动态效果。区分模拟布局与实际出图。
- 双前端同步：仓库有 NSH（`src/ui/`）与 CPUI（`src/ui_cpui/`）两套前端，共用 [ui_shared](../ui_shared/mod.rs) 的 tokens/ids/raster。改 `src/ui/` 的令牌、语义 ID 或控件契约时，必须同步 `src/ui_cpui/` 或先更新 `src/ui_shared/`，并跑 `cargo check --no-default-features --features ui-cpui`；禁止在任一前端重新硬编码已共享的色值与尺寸。
