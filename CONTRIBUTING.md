# 参与 Clash Lite

欢迎提交 Bug 报告、文档修订、界面改进和性能优化。项目以 `master` 为主分支。较大的交互改动、协议变化或新增依赖，建议先在 [Issues](https://github.com/ClashLite/Clash-Lite/issues) 说明使用场景和代价。

## 1. 准备工作区

在 GitHub 上 Fork 仓库，按 [构建说明](docs/GUIDE.md#构建与启动) 安装依赖，再运行以下命令。将 YOUR-ACCOUNT 换成自己的用户名。

```sh
git clone https://github.com/YOUR-ACCOUNT/Clash-Lite.git
cd Clash-Lite
git remote add upstream https://github.com/ClashLite/Clash-Lite.git
git switch -c fix/short-description
cargo dev
```

首次运行会准备固定版本的 Concord 和地理数据。界面和后台在同一个进程里，保存源码会重启开发实例。请先阅读[架构说明](docs/ARCHITECTURE.md)，并使用独立测试配置。避免依赖本次开发实例维持日常网络。

## 2. 设计与代码规范

### 界面

- 使用 NSH 和 `nsh/base` 的控件。界面在 [ui.rs](src/ui.rs)。亮暗主题、边框和交互反馈保持一致，长文本可截断，操作按钮和关键数值应完整可见。
- 依据可用宽度排版。设置页窄窗单列、宽窗分栏，节点和测试卡片随宽度调整列数。长文本可截断并提供查看方式，操作按钮和关键数值应完整可见。
- 输入框点击后显示光标，支持键盘焦点和取消操作。状态同时使用文字或图标，避免只靠颜色传达含义。为加载、空数据、失败和重试提供明确反馈。

### 界面文案与多语言

- 界面文字写在 [locales/](locales/) 的语言文件里，代码通过 `crate::i18n::t()` 读取，例如 `t().settings.network.title`。不要在 Rust 代码中直接写中文。单元测试会扫描 `src`，测试代码、注释和行尾标有 `// l10n: data` 的匹配数据除外。
- 键名用 snake_case，按页面或模块分组。占位符写作 `{name}`，生成的方法按出现顺序接收参数，例如 `t().files.usage(used, total)`。字面花括号写作 `{{` 和 `}}`。
- `zh-CN.json` 是基准语言。构建时会检查每份语言文件的键和占位符是否与基准一致，缺键、多键或占位符不同都会导致编译失败。系统语言没有对应翻译时回退到英文。
- 中文文案：启动、停止、重启写「服务」，「内核」只指 Concord 程序本身；写「代理组」，不写「策略组」；行内错误以句号结尾，提示气泡和按钮标签不加句号；括号用全角，例如「出站模式（规则）」。

新增语言时：

1. 复制 `locales/en.json` 为 `locales/<BCP 47 标签>.json`，例如 `ja.json` 或 `zh-TW.json`，翻译全部值，保留键名和占位符。
2. 把 `language.name` 改为该语言的自称，例如「日本語」。设置页的语言列表会自动出现新选项。
3. 运行提交前检查。构建失败时按提示补齐键或占位符，再在窄窗口和设置页确认长文本没有遮挡按钮。

### Rust 与资源占用

- 面板负责显示和发送操作，Rust 后台管理托盘、订阅、内核和网络状态。关窗释放面板进程，保留代理服务。禁止依赖打开的窗口执行定时任务。
- 避免在 UI 线程执行阻塞 I/O。长列表按可见范围渲染，缓存和重试应有边界。暂停或隐藏页面后停止无用刷新。新增常驻任务或依赖时说明必要性及内存、包体影响。
- 复用现有模块，平台差异用平台模块和 `cfg` 隔离。可恢复错误应返回并呈现给用户，避免对外部输入直接 `unwrap`。为 `unsafe` 写明安全前提及资源生命周期。依赖升级同步提交锁文件，并检查各目标平台。

### 网络安全与恢复

- 将订阅视为不可信输入。控制接口、密钥及 TUN 生命周期由应用管理。关闭局域网共享时，检查全部监听地址，包括额外入站和 DNS。
- 更新先校验候选内容，保留可用旧版本；切换失败时回滚并报告真实状态。自动更新的下载、保存和应用失败都要限制重试频率。
- 系统代理使用实际监听端口，仅在设置仍归本实例管理时恢复备份。网络变更需覆盖端口冲突、重启失败、正常退出以及异常退出后的恢复。

使用 AI 协作时请一并阅读 [AGENTS.md](AGENTS.md)。维护者按相同标准评审人工与辅助生成的改动。

## 3. 提交前检查

```sh
cargo fmt --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
git diff --check
```

- **界面**　检查亮暗主题、窄窗口、双栏、键盘焦点及长文本。附脱敏前后截图，注明系统缩放比例。
- **后台与网络**　补充可重复的测试，优先使用临时目录、合成配置和随机回环端口。系统代理与 TUN 测试应在可恢复的隔离环境执行。说明失败路径以及如何验证退出恢复。
- **性能**　记录硬件、系统、内核版本、配置规模、采样方法和原始数值。标明是否包含面板、托盘及内核，区分回环吞吐与公网速度。可参考[实测报告](docs/benchmarks/2026-12-16/retest/README.md)。
- **隐私**　不要提交真实订阅地址、节点凭据、控制密钥、个人路径、用户目录或未经脱敏的日志。公开提交前检查 Git 作者邮箱，必要时使用 GitHub 提供的 noreply 地址。

## 4. 发起 Pull Request

只暂存本次改动的文件，检查 `git diff --cached` 后提交。

```sh
git commit -m "Fix truncated labels on narrow windows"
git push -u origin HEAD
```

在 GitHub 点击 **Compare & pull request**，目标选择 `ClashLite/Clash-Lite` 的 `master`。按模板填写问题、改动、验证结果和已知限制。根据评审意见向同一分支追加提交即可。涉及桌面构建的检查配置见 [Desktop checks](.github/workflows/desktop.yml)。

## 许可

提交贡献表示你有权提供这些内容，并同意按项目的 [PolyForm Noncommercial 1.0.0](LICENSE) 许可发布原创贡献。引入第三方代码、图标或数据时，请说明来源、授权范围及必要声明。无法确认授权时请先讨论。
