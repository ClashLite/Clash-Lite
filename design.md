# Clash Lite 桌面界面设计指南

适用于 Windows、macOS 和 Linux 的 NSH 原生桌面界面。**复用优先**：改动或新建任何界面前，必须先查[共享组件](src/ui/components.rs)和相近[页面](src/ui/pages)；能用已有组件、参数或组合实现的，**严禁在页面内重造同类控件或硬编码颜色、圆角和尺寸魔数**。颜色、尺寸、状态和交互均以共享实现为准。

## 如何选择组件

| 需求 | 优先使用 | 参考位置 |
| --- | --- | --- |
| 卡片、标题、工具栏 | `card`、`card_tinted`、`section_header`、`toolbar`、`divider` | [首页](src/ui/dashboard.rs) |
| 主操作、次操作、无框工具、危险操作 | `primary_action`、`action`、`ghost_action`、`danger_action`、`compact` | [订阅](src/ui/pages/library.rs) |
| 纯图标按钮（可选选中/忙碌旋转态） | `icon_button`（`components.rs`，链式 `.test_id()` / `.tooltip()`） | [节点卡片](src/ui/pages/groups/node_card.rs)、[订阅](src/ui/pages/library.rs) |
| 可点击筛选胶囊（按内容宽度，绝不拉伸） | `filter_chip`（`components.rs`） | [测速筛选](src/ui/pages/probes.rs)、[代理组筛选](src/ui/pages/groups.rs) |
| 工具栏加号、行尾无框按钮、图标提示、设置说明气泡 | `add_button`、`row_button`、`icon_tooltip`、`setting_tip` | [组件定义](src/ui/components.rs) |
| 菜单行与分隔线、回车提交输入框 | `menu_item`、`menu_separator`、`field_submit` | [组件定义](src/ui/components.rs) |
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

1. **严格复用已有组件。** 先检索上表与 [src/ui/components.rs](src/ui/components.rs)，再看相近页面如何组合。只要已有组件（`card`、`action`、`setting_row`、`sliding_segmented`、`field`、`tag`、`modal_shell` 等）能通过现有参数或组合完成，就直接调用，禁止在页面里手写一套样式相近的按钮、输入框、开关、标签、弹窗或卡片壳。多个页面需要同一新能力时，优先扩展共享组件并保持默认行为兼容；仅与单一页面强绑定的业务片段才放进该页私有模块。
2. **划分职责。** Rust 文件和函数使用 `snake_case`，类型使用 `UpperCamelCase`。控件只接收展示数据、可用状态、忙碌状态和回调，返回可组合的 NSH 元素。页面负责业务绑定，服务层处理网络、内核与持久化。默认私有，按调用范围开放。
3. **沿用共享 Token 与交互态。** 新控件必须复用 `components.rs` 的色彩函数、字号、圆角、间距和状态辅助（`pressable`、`interactive`、`hover_fill`、`selected_fill`、`DISABLED_OPACITY`、`PRESSED_OPACITY`）。确需新增通用颜色或尺寸时，统一收敛到 `components.rs` 按语义命名并提供亮暗主题值，避免各页复制样式。
4. **接入导航。** 新增一级页面时，检查 [Page 枚举](src/preferences.rs)、[pages() 和 navigate()](src/ui.rs)、`glyph_markup`、[page_body 和滚动容器](src/ui/shell.rs) 及默认启动页选项。保留旧设置的兼容性，页面不可见时停止无用刷新。
5. **补齐验证。** 共享控件补充上方用法表和交互测试。至少检查可用与禁用行为，异步控件还需验证防重复触发和失败恢复。新页面检查入口、返回、折叠导航、滚动及中英文长文本。

## 布局与样式

桌面界面以 **Apple / GNOME HIG 的原生克制结构 + Microsoft Fluent 2 的 4px 间距与桌面控件密度 + Radix Colors 中性灰阶 + GitHub Primer 信息密度**为基线（连接、规则、日志等数据密集页局部借鉴 Carbon 的等宽数值与紧凑行高），围绕 Logo 品牌色（Azure 蓝 `#1689fa`）构建高辨识度但低噪音的桌面工具视觉。

### 间距与留白刻度（Fluent 2 4px 体系 + HIG 亲密性）

所有内边距与元素间距以 **4px 为基准步进**（对应 NSH 的 `gap_*` / `p_*` / `px_*` / `py_*` 刻度），并遵守「组内间距 < 组间间距 < 区块留白」的视觉亲密性原则：

| 刻度 | NSH 常用写法 | 使用场景 |
| --- | --- | --- |
| `4px` | `gap_1` / `p_1` | 图标与紧邻标签、标题与副说明等强关联微间距 |
| `8px` | `gap_2` / `p_2` | 同组按钮、工具栏 `toolbar()`、表单控件内部间距 |
| `12px` | `gap_3` / `p_3` | 页面主区块与卡片之间的常规间距、列表行内横向间距 |
| `16px` | `gap_4` / `p_4` | 标准卡片 `card()` 内边距、弹窗正文区与分组间留白 |
| `20px` | `px_5` / `pb_5` | 页面内容区左右外边距与底部留白（由 [shell.rs](src/ui/shell.rs) 统一提供） |
| `24px` | `gap_6` | 设置页大分组或首页主模块之间的明确分区留白 |

仅在对齐图标基线或极紧凑徽章（如 6px）时允许半步调整，禁止随意写出 `7px`、`13px`、`18px` 等无规律魔数。

### 窗口壳层与响应式断点

- **全局尺寸锚点**（定义于 [src/ui.rs](src/ui.rs) 与 [src/ui/shell.rs](src/ui/shell.rs)）：最小窗口 `MIN_WINDOW_WIDTH`（740）× `MIN_WINDOW_HEIGHT`（520），顶部标题栏 `TITLE_BAR_HEIGHT`（40），侧栏展开 `SIDEBAR_WIDTH`（176） / 折叠 `SIDEBAR_COLLAPSED_WIDTH`（66），主内容区最大宽度 `CONTENT_MAX_WIDTH`（1160）居中排版。
- **窗口级断点**：窗口宽度 `< NARROW_WINDOW`（860px）时自动折叠侧栏，避免挤压主内容区。
- **内容区离散断点**：页面布局切换统一由 [src/ui/shell.rs](src/ui/shell.rs) 的 `on_layout` 计算内容区可用宽度并写入离散 `Signal`（例如首页顶栏拆分 `>= 940`、规则宽列 `>= 980`、连接列档位 `600 / 1010`，以及 `is_two_columns` / `node_columns` / `profile_columns` / `site_columns`）。禁止在页面内部自行监听像素宽度导致拖拽窗口时高频重建。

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

### 排版、圆角与控件态

- **五级字号**：统一使用 `TEXT_PAGE`（20）、`TEXT_TITLE`（15）、`TEXT_BODY`（13.5）、`TEXT_SMALL`（12.5）、`TEXT_CAPTION`（11.5）。
- **尺寸与圆角梯度**：标准操作控件高度使用 `BTN_H`（32）；圆角按容器层级递增，严格使用 `CHIP_RADIUS`（6）< `CONTROL_RADIUS`（8）< `SUBCARD_RADIUS`（10）< `CARD_RADIUS`（12）< `PILL_RADIUS`（999），保持内外圆角嵌套协调。
- **交互态统一**：悬停、按压、选中和禁用态复用 `hover_fill()`、`selected_fill()`、`selected_edge()`、`DISABLED_OPACITY`（0.5）、`PRESSED_OPACITY`（0.82）及 `pressable()` / `interactive()` 包装，不在页面内手写各自不同的反馈样式。
- **数据与滚动排版**：关键数值（延迟、网速、运行时间、IP）使用清晰字重和对齐，辅助文字保持克制；默认标签 `tag()` 使用中性底色与低对比文字，仅在强语义区分时传入语义色。页面滚动条靠内容区右侧；窄窗减少列数或换行，优先保证按钮和数值完整；表头分割线横贯卡片，设置项间距一致；长弹窗只滚动正文，底部操作保持可见。

## 视觉红线（禁止项）

1. **禁止盒套盒**：不在 `card` 内嵌套带 `border_1` 的子卡片或无意义的灰色容器，优先用留白、字重和 `divider()` 划分信息。
2. **禁止多重视觉编码**：延迟、速率、连接状态等同一指标只用一种主编码（如数字 + 语义色），不同时叠加进度条、信号格和彩色底块。
3. **禁止纯装饰插画**：业务卡片内不放置无信息量的背景插画或与整体几何语言割裂的拟物大按钮（空状态与首次引导页除外）。
4. **禁止同屏重复强调**：已在主内容区展示的状态与速率，不在侧栏用高饱和色彩重复抢夺焦点。
5. **禁止满屏彩色胶囊**：表格、节点卡和属性行中的常规元信息（协议、类型、端口、地区）采用中性文本或淡灰标签，保留单屏最多 1–2 处高饱和焦点。
6. **禁止控件异常拉伸与大片留白**：胶囊分段条（`sliding_segmented` / `segmented_bar`）、次级按钮和紧凑操作项必须按内容宽度排版，禁止被父级纵向容器横向拉满形成大片空白底框；同一网格行中的兄弟卡片保持统一结构与等高对齐（`items_stretch()` + 统一底栏）；配置校验/应用等瞬时反馈走 `Inputs::notify` 顶部胶囊 Toast，不在列表上方插入挤动卡片布局的常驻文字行。
7. **禁止绕过共享组件私造轮子**：不在页面内重新拼装与 `src/ui/components.rs` 功能重叠的按钮、卡片、输入框、开关、标签、分段器或弹窗壳，也不在页面中散落硬编码 RGB 色值、非标圆角或脱离 4px 刻度的随意间距；缺失的通用能力先沉淀到共享组件再复用。

## 交互与验收

- 手动操作完成后用顶部居中胶囊提示一次。后台成功保持静默。输入错误就近提示，持续故障保留恢复入口。
- 耗时操作显示忙碌态并阻止重复点击，成功和失败都恢复操作。开关保存失败时回显真实状态。动效沿用 `MOTION_FAST` 和 `MOTION_ENTER`。
- 文案使用 [locales](locales/) 和 `t()`，同步检查中英文。敏感信息默认隐藏，截图使用合成数据。
- 变更涉及的页面检查亮暗主题、窄宽窗口、高缩放、键盘焦点和取消操作。覆盖适用的空数据、加载、成功、失败与重试路径。区分离屏验证和真机结果，未测项在 PR 中注明。
- **视觉自检（去模板化）**：每次改动界面后在亮/暗主题下核对：整页是否有唯一清晰的视觉焦点；去掉一半边框和彩色标签后信息是否反而更清楚；同一状态是否在同屏重复抢戏；是否有无信息量的装饰图形。

[贡献指南](CONTRIBUTING.md) · [架构说明](docs/ARCHITECTURE.md) · [路线图](docs/ROADMAP.md)
