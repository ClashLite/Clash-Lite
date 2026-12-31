# Agent 任务手册

[返回根指南](../AGENTS.md) · [架构说明](ARCHITECTURE.md) · [贡献指南](../CONTRIBUTING.md)

按任务查阅对应章节。网络、提交、日志、测试等红线仍以根指南为准。

## README 与图片维护

- 同步更新 [中文](../README.md) 和 [英文](../README.en.md)，核对页面名称、下载地址、平台限制和图片替代文本。Logo 单独居中，复用 `../icons/icon.png`。顶部使用 [Shields.io](https://shields.io/) 的 GitHub 稳定版、总下载量和 Telegram 徽章，不手绘按钮或写死版本、下载量。徽章下保留稳定版、预览版、手册、官网和语言切换的文字链接。星标历史默认展开，保留 Star History 的亮暗来源和回退图。
- 将安装包、平台支持、升级说明分开折叠。平台表和内存图使用 SVG。用 `<picture>` 的 `(max-width: 600px)` 选择窄屏图，普通图放在 `<img>` 中作为回退。内存采样条件和局限放在图内小字，图片链接指向原始记录或官网对应区段，正文不重复说明。

### 更新界面截图

1. 确认要展示的提交、构建版本与平台。用隔离副本构建，使用独立实例标识和临时数据目录。只截演示窗口，禁止使用真实订阅、出口 IP、个人路径或流量。图片下标明平台和演示数据。界面变化时只更新受影响的页面。
2. Windows 与 macOS 可按[截图指南](GUIDE.md#界面截图核对)分别运行 `python scripts/bench/screenshots.py --page Home Proxy --language zh-CN` 和 `--language en`，从 `.local/screenshots/<语言>/<页面>/` 检查 2× 输出。演示数据统一来自 [preview.rs](../src/ui/preview.rs) 的 `--preview` 路径（节点快照由预览内部以 `proxy::read_profile(..., false)` 填充），脚本只负责捕获像素，勿再向副本注入业务状态。先确认节点列表有内容。
3. macOS 自动截图由脚本按预览进程 PID 过滤窗口编号，用 `screencapture -x -o -l<窗口编号>` 只截预览窗口，禁止全屏截图，只记录显示器实际倍率。Linux 仅原生预览手动截图。预览本身不挂载真实应用、不启服务/内核，勿把演示代码带入未启用 `ui-preview` 的客户端。
4. 用 `cwebp -lossless -exact -metadata icc 输入.png -o 输出.webp` 或等价的无损编码保留透明边角和色彩配置。逐图核对尺寸、像素、文案和隐私，放入 `preview/{home,nodes}-{zh,en}-{light,dark}.webp`。中文首页、节点页现有参考尺寸分别为 2120×1600、2120×1120，英文为 1920×1600、1920×1120。深色图用 `prefers-color-scheme: dark`，浅色图作回退。
5. Android 首页按语言和主题分别存为 `preview/android-{zh,en}-{light,dark}.webp`。仅保留应用窗口，排除系统状态栏、通知、节点和地址信息。中英文 README 的桌面端与手机端共用主题匹配条件，变更尺寸后检查窄屏并排布局。

### 更新平台表和内存图

1. 修改 [scripts/readme_assets.py](../scripts/readme_assets.py) 中的双语数据和布局。安装包逐架构核对 GitHub Releases 实际附件和官网更新清单，不从打包脚本支持的扩展名推断。macOS 的 Apple 芯片和 Intel 版本目前仅提供 DMG，便携版栏写「—」。同步核对中英文 alt 和使用手册。平台能力对照使用手册和实现。修改内存数据前，在 `benchmarks/<日期>/` 保留样本、版本、机器、负载、计量口径和复算步骤。参考 [macOS 采样记录](benchmarks/2026-12-23/README.md)。
2. macOS 更新 `MAC_DATE`、`MAC_VERSION` 和采样说明。脚本读取对应日期的 `samples.csv`，按状态校验每次进程合计后取中位数。采样次数或机器变化时同步调整校验和图注。Windows 数据来自官网历史记录，更新 `WINDOWS` 时同时核实日期、单位、来源与单次读数。不同系统按各自指标分图，禁止直接排名。同步核对中英文 README 的图片链接及 alt 数值。
3. 在仓库根目录运行 `python3 scripts/readme_assets.py`，再运行 `python3 scripts/readme_assets.py --check`。提交范围包含生成器及 `readme/` 中对应的普通和 `-mobile` SVG。不要手改生成文件。该命令不会生成界面截图或更新官网。
4. 本地渲染两个 README，在 375 和 880 像素宽度分别检查亮暗主题。展开折叠项，检查列对齐、图注、徽章换行、图片链接和星标图。核对相对路径、未跟踪文件及旧图引用。单独说明未验证的线上效果。

## 界面开发

- 新增或修改界面前先读 [design.md](../design.md)，查找 `../src/ui/components.rs` 和现有页面的同类用法。优先组合现有控件，复用主题、尺寸、图标和交互反馈。
- 新增文件先查[目录约定](../design.md#新文件放在哪里)。通用 SVG 放 `../assets/ui/`，在 `../src/ui/components.rs` 统一注册和测试。厂商标识放 `../assets/marks/`，应用、安装和托盘图标放 `../icons/`。遵循[图标规范](../design.md#新增-svg)，核对重复文件、来源和许可。
- 按[组件与页面规范](../design.md#新增组件与页面)区分共享控件和页面私有视图。新增共享能力时同步更新设计指南和交互测试。新页面核对导航、默认启动页、双语文案和隐藏时的刷新行为。
