# Clash Lite 桌面界面设计指南

适用于 Windows、macOS 和 Linux 的 NSH 界面。先看[共享组件](src/ui/components.rs)，再找一个相近的[页面](src/ui/pages)。颜色、尺寸和交互以共享实现为准。

## 如何选择组件

| 需求 | 优先使用 | 参考位置 |
| --- | --- | --- |
| 卡片、标题、工具栏 | `card`、`card_tinted`、`section_header`、`toolbar`、`divider` | [首页](src/ui/dashboard.rs) |
| 主操作、次操作、无框工具、危险操作 | `primary_action`、`action`、`ghost_action`、`danger_action`、`compact` | [订阅](src/ui/pages/library.rs) |
| 启动、测速等耗时操作 | `task_action` | [代理服务](src/ui/pages/home.rs) |
| 设置项、开关、跳转 | `setting_row`、`setting_switch`、`setting_toggle`、`setting_nav` | [设置](src/ui/pages/settings.rs) |
| 设置页分组：左侧图标与标题、右侧单列设置项，仅在大分组之间用一条淡横线分隔，组内不分割 | `split_section`、`b4_toggle`、`b4_row`、`b4_nav`、`b4_info_row`、`group_rule` | [设置](src/ui/pages/settings.rs) |
| 状态开关 | `switch`、`switch_with_detail`、`switch_tile` | [代理服务](src/ui/pages/home.rs) |
| 首页代理开关（三种样式） | `proxy_switch`（标准开关 / 小圆角按键 / 图标与状态），样式存于 `Dashboard.proxy_switch_style`，在「编辑卡片」中切换 | [代理服务](src/ui/pages/home.rs) |
| 选项切换 | `sliding_segmented`（默认 32px 胶囊）、`sliding_segmented_sized`（含首页大号 `SegmentSize::Large`）、`segmented_bar`、`segment_button`、`dropdown` | [设置选项](src/ui/pages/settings.rs) |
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
| 页面专属插画 | [assets/](assets/) | 由所属页面引入，如设置页的 `assets/settings/` |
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
5. 导航图标通过 `glyph_markup(Page)` 映射，调用 `glyph`。站点图标只用于固定测试目标，不根据用户访问记录查询图标。托盘按停止、默认、系统代理、TUN 四种状态核对。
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

桌面界面以 **macOS / GNOME HIG 的原生克制结构 + Radix Colors 中性灰阶 + GitHub Primer 信息密度**为基线，围绕 Logo 品牌色（Azure 蓝 `#1689fa`）构建高辨识度但低噪音的桌面工具视觉。

### 色彩与表面层级

- **中性灰底色**：窗口、侧栏、卡片、输入控件和边框全部使用低饱和中性灰（`rail()`、`backdrop()`、`surface()`、`surface_alt()`、`control()`、`edge()`），避免偏紫/偏蓝的深蓝灰网页仪表盘底色。
- **品牌蓝出场预算**：`accent()` 与 `primary_fill()` 锚定 Logo 的 Azure 蓝（暗色略提亮、亮色略压深），仅用于 **4 类高价值位置**：
  1. 当前选中态（侧栏当前页、当前激活节点/模式）；
  2. 主操作按钮与开启态开关轨道；
  3. 品牌标识与关键焦点；
  4. 流量图主曲线（下载）。
  普通列表文本、协议标签、中性属性标签与常驻辅助数值一律退回 `ink()` / `muted()`，不泛用强调色。
- **语义色克制**：成功/低延迟（`mint()`）、警告（`warn_color()`）和危险（`danger_color()`）优先以文字或小圆点呈现，非高危警示不铺大面积高饱和色块。
- **表面层级 ≤ 2 层**：窗口背景 → 内容卡片/分组。卡片内部优先使用留白与 `divider()` 分区，避免卡片内再套带边框的子卡片或多重 `inset` 盒子。

### 排版与尺寸

- 使用 `TEXT_PAGE`（20）、`TEXT_TITLE`（15）、`TEXT_BODY`（13.5）、`TEXT_SMALL`（12.5）、`TEXT_CAPTION`（11.5）。按钮高度用 `BTN_H`，圆角按层级使用 `CARD_RADIUS`、`SUBCARD_RADIUS`、`CONTROL_RADIUS`、`CHIP_RADIUS` 和 `PILL_RADIUS`。
- 关键数值（延迟、网速、运行时间、IP）使用清晰字重和对齐，辅助文字保持克制；默认标签 `tag()` 使用中性底色与低对比文字，仅在强语义区分时传入语义色。
- 页面滚动条靠内容区右侧。窄窗减少列数或换行，优先保证按钮和数值完整。表头分割线横贯卡片，设置项间距一致。长弹窗只滚动正文，底部操作保持可见。

## 视觉红线（禁止项）

1. **禁止盒套盒**：不在 `card` 内嵌套带 `border_1` 的子卡片或无意义的灰色容器，优先用留白、字重和 `divider()` 划分信息。
2. **禁止多重视觉编码**：延迟、速率、连接状态等同一指标只用一种主编码（如数字 + 语义色），不同时叠加进度条、信号格和彩色底块。
3. **禁止纯装饰插画**：业务卡片内不放置无信息量的背景插画或与整体几何语言割裂的拟物大按钮（空状态与首次引导页除外）。
4. **禁止同屏重复强调**：已在主内容区展示的状态与速率，不在侧栏用高饱和色彩重复抢夺焦点。
5. **禁止满屏彩色胶囊**：表格、节点卡和属性行中的常规元信息（协议、类型、端口、地区）采用中性文本或淡灰标签，保留单屏最多 1–2 处高饱和焦点。
6. **禁止控件异常拉伸与大片留白**：胶囊分段条（`sliding_segmented` / `segmented_bar`）、次级按钮和紧凑操作项必须按内容宽度排版，禁止被父级纵向容器横向拉满形成大片空白底框；同一网格行中的兄弟卡片保持统一结构与等高对齐（`items_stretch()` + 统一底栏）；配置校验/应用等瞬时反馈走 `Inputs::notify` 顶部胶囊 Toast，不在列表上方插入挤动卡片布局的常驻文字行。

## 交互与验收

- 手动操作完成后用顶部居中胶囊提示一次。后台成功保持静默。输入错误就近提示，持续故障保留恢复入口。
- 耗时操作显示忙碌态并阻止重复点击，成功和失败都恢复操作。开关保存失败时回显真实状态。动效沿用 `MOTION_FAST` 和 `MOTION_ENTER`。
- 文案使用 [locales](locales/) 和 `t()`，同步检查中英文。敏感信息默认隐藏，截图使用合成数据。
- 变更涉及的页面检查亮暗主题、窄宽窗口、高缩放、键盘焦点和取消操作。覆盖适用的空数据、加载、成功、失败与重试路径。区分离屏验证和真机结果，未测项在 PR 中注明。
- **视觉自检（去模板化）**：每次改动界面后在亮/暗主题下核对：整页是否有唯一清晰的视觉焦点；去掉一半边框和彩色标签后信息是否反而更清楚；同一状态是否在同屏重复抢戏；是否有无信息量的装饰图形。

[贡献指南](CONTRIBUTING.md) · [架构说明](docs/ARCHITECTURE.md) · [路线图](docs/ROADMAP.md)
