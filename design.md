# Clash Lite 桌面界面设计指南

适用于 Windows、macOS 和 Linux 的 NSH 界面。先看[共享组件](src/ui/components.rs)，再找一个相近的[页面](src/ui/pages)。颜色、尺寸和交互以共享实现为准。

## 如何选择组件

| 需求 | 优先使用 | 参考位置 |
| --- | --- | --- |
| 卡片、标题、工具栏 | `card`、`card_tinted`、`section_header`、`toolbar`、`divider` | [首页](src/ui/dashboard.rs) |
| 主操作、次操作、危险操作 | `primary_action`、`action`、`danger_action`、`compact` | [订阅](src/ui/pages/library.rs) |
| 启动、测速等耗时操作 | `task_action`，首页电源控制用 `power_button` | [代理服务](src/ui/pages/home.rs) |
| 设置项、开关、跳转 | `setting_row`、`setting_switch`、`setting_toggle`、`setting_nav` | [设置](src/ui/pages/settings.rs) |
| 状态开关 | `switch`、`switch_with_detail` | [代理服务](src/ui/pages/home.rs) |
| 选项切换 | `segmented_bar`、`segment_button`、`segment_button_with_icon`、`dropdown` | [设置选项](src/ui/pages/settings.rs) |
| 文本、敏感信息、搜索 | `field`、`masked_field`、`search_field` | [订阅](src/ui/pages/library.rs) |
| 弹窗与底部操作 | `modal_shell`、`dialog_footer` | [更新弹窗](src/ui/pages/update.rs) |
| 状态与标签 | `status_dot`、`status_badge`、`tag`、`info_row` | [设置状态](src/ui/pages/settings.rs) |
| 一次性操作结果 | `Inputs::notify` | [日志导出](src/ui/pages/logs.rs) |

## 新文件放在哪里

| 新增内容 | 存放位置 | 接入方式 |
| --- | --- | --- |
| 通用控件、按钮和导航 SVG | [assets/ui/](assets/ui/) | 在 [components.rs](src/ui/components.rs) 定义常量或加入 `glyph_markup` |
| 固定测试站点和厂商标识 | [assets/marks/](assets/marks/) | 在 [site_icons.rs](src/ui/site_icons.rs) 的 `MARKS` 注册，补充[来源和许可](assets/marks/README.md) |
| 应用 Logo、安装图标、托盘图标 | [icons/](icons/) | 核对 [icons.rs](src/ui/icons.rs)、[构建入口](build.rs) 和[打包脚本](scripts/installer.py) |
| 页面专属插画 | [assets/](assets/) | 由所属页面引入，参考首页的 `horizon.svg` |
| 通用控件、主题和尺寸 | [src/ui/components.rs](src/ui/components.rs) | 简单控件直接写成函数，复杂控件可拆到 `src/ui/components/<名称>.rs`，由父模块统一导出 |
| 页面专属组件或弹窗 | `src/ui/pages/<页面>.rs` | 复杂内容拆到 `src/ui/pages/<页面>/<名称>.rs`，在所属页面声明，参考[订阅编辑器](src/ui/pages/library/editor.rs) |
| 新页面 | [src/ui/pages/](src/ui/pages/) | 在 [pages.rs](src/ui/pages.rs) 声明模块和导出入口，按下方清单接入导航 |
| 窗口布局、导航、全局浮层 | [src/ui/shell.rs](src/ui/shell.rs) | 复用现有窗口、导航和浮层容器 |
| 界面文案 | [locales/zh-CN.json](locales/zh-CN.json)、[locales/en.json](locales/en.json) | 两种语言同步新增同名键，保持占位符一致，通过 `t()` 读取 |
| 测试 | 所属模块的测试区或 [src/ui/tests.rs](src/ui/tests.rs) | 纯逻辑就近测试，跨页面和交互用 NSH 离屏测试 |

## 新增 SVG

1. 先搜索已有图形和常量。形状相同就复用，语义不同可使用别名，例如 `WIN_RESTORE = COPY`。优先选用 rain-ui 中与现有图标风格一致且授权明确的素材，复制所需文件到本仓库，禁止依赖本机相邻仓库路径。
2. 文件名用小写英文和连字符，如 `arrow-right.svg`。通用线框图标采用 `viewBox="0 0 24 24"`、`stroke="currentColor"`、圆角端点与连接，描边粗细与同组图标一致。尺寸和状态色由调用方传入。品牌图保留原比例、配色和授权要求。
3. SVG 只保留渲染所需内容，去掉编辑器元数据、脚本、外部引用和嵌入位图。第三方素材记录来源、版本和许可，按授权要求补齐许可文件和声明。
4. 通用图标在 `components.rs` 用 `include_str!` 引入一次。常量用大写下划线命名，按需使用 `pub(super)`。页面调用 `symbol`，避免重复写文件路径或用文本字符模拟图标。
5. 导航图标通过 `glyph_markup(Page)` 映射，调用 `glyph` 或 `icon_badge`。站点图标只用于固定测试目标，不根据用户访问记录查询图标。托盘按停止、默认、系统代理、TUN 四种状态核对。
6. 新增通用 SVG 后在 `components.rs` 的测试区调用 `check_svg`，确认 NSH 可解析且渲染结果可见。检查亮暗主题下的正常、选中与禁用状态。纯图标按钮应有可识别的操作名称。

以下是规则页右箭头的实际用法。

```rust
// src/ui/components.rs
pub(super) const ARROW_RIGHT: &str = include_str!("../../assets/ui/arrow-right.svg");

// src/ui/pages/rules.rs
let arrow = || symbol(ARROW_RIGHT, 14., muted());
```

## 新增组件与页面

1. **先复用。** 搜索上表中的组件及调用点。能通过已有参数或组合实现时直接复用。多个页面需要同一行为时，优先扩展已有控件，保留默认行为。
2. **划分职责。** Rust 文件和函数使用 `snake_case`，类型使用 `UpperCamelCase`。控件只接收展示数据、可用状态、忙碌状态和回调，返回可组合的 NSH 元素。页面负责业务绑定，服务层处理网络、内核与持久化。默认私有，按调用范围开放。
3. **沿用样式。** 新控件使用下方主题和尺寸常量。确需新增通用颜色或尺寸时，在 `components.rs` 按用途命名并提供亮暗主题值。避免各页复制按钮样式、选择器、提示条或弹窗壳。
4. **接入导航。** 新增一级页面时，检查 [Page 枚举](src/preferences.rs)、[pages() 和 navigate()](src/ui.rs)、`glyph_markup`、[page_body 和滚动容器](src/ui/shell.rs) 及默认启动页选项。保留旧设置的兼容性，页面不可见时停止无用刷新。
5. **补齐验证。** 共享控件补充上方用法表和交互测试。至少检查可用与禁用行为，异步控件还需验证防重复触发和失败恢复。新页面检查入口、返回、折叠导航、滚动及中英文长文本。

## 布局与样式

- 使用 `surface()`、`surface_alt()`、`edge()`、`ink()`、`muted()` 和 `accent()` 适配亮暗主题。主操作与选中态用蓝色，成功、低延迟和危险状态沿用各自语义色，并辅以文字或图标。
- 使用 `TEXT_PAGE`、`TEXT_TITLE`、`TEXT_BODY`、`TEXT_SMALL`、`TEXT_CAPTION`。按钮高度用 `BTN_H`，圆角按层级使用 `CARD_RADIUS`、`SUBCARD_RADIUS`、`CONTROL_RADIUS`、`CHIP_RADIUS` 和 `PILL_RADIUS`。
- 页面滚动条靠内容区右侧。窄窗减少列数或换行，优先保证按钮和数值完整。表头分割线横贯卡片，设置项间距一致。长弹窗只滚动正文，底部操作保持可见。

## 交互与验收

- 手动操作完成后用顶部居中胶囊提示一次。后台成功保持静默。输入错误就近提示，持续故障保留恢复入口。
- 耗时操作显示忙碌态并阻止重复点击，成功和失败都恢复操作。开关保存失败时回显真实状态。动效沿用 `MOTION_FAST` 和 `MOTION_ENTER`。
- 文案使用 [locales](locales/) 和 `t()`，同步检查中英文。敏感信息默认隐藏，截图使用合成数据。
- 变更涉及的页面检查亮暗主题、窄宽窗口、高缩放、键盘焦点和取消操作。覆盖适用的空数据、加载、成功、失败与重试路径。区分离屏验证和真机结果，未测项在 PR 中注明。

[贡献指南](CONTRIBUTING.md) · [架构说明](docs/ARCHITECTURE.md) · [路线图](docs/ROADMAP.md)
