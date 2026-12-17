# Clash Lite 架构与界面开发

[返回首页](../README.md) · [提交 PR](../CONTRIBUTING.md)

## 为什么关闭窗口后仍能代理？

Rust 宿主与 GPUI 面板使用同一个可执行文件，分别运行在独立进程中。宿主按需启动带 `--panel` 参数的子进程。面板关闭后，操作系统回收其窗口、渲染资源和页面状态。托盘、配置管理和代理内核仍然运行。再次打开时，宿主发送最新状态，面板重新生成界面。

| 组件 | 入口 | 生命周期与职责 |
| --- | --- | --- |
| 桌面宿主 | [main.rs](../src/main.rs)、[tray.rs](../src/tray.rs) | 用 Tao 处理窗口和托盘事件，复用已有面板，管理面板管道 |
| 服务线程 | [service.rs](../src/service.rs) | 串行执行启停和配置变更，协调异步工作，发布状态 |
| 原生面板 | [panel.rs](../src/panel.rs)、[panel/](../src/panel/) | 按需创建 GPUI 窗口，持有选中页、编辑草稿、图表和筛选状态 |
| 内核管理 | [core.rs](../src/core.rs)、[platform/](../src/platform/) | 校验文件、准备独立运行目录、启动 Concord、读取流量并回收进程 |
| 网络接入 | [network.rs](../src/network.rs)、[Windows 实现](../src/network/windows.rs) | 管理系统代理、TUN、状态备份和恢复 |
| 数据与分流 | [subscriptions.rs](../src/subscriptions.rs)、[routing.rs](../src/routing.rs) | 管理订阅快照和每个订阅的规则覆盖 |

应用流量由 Concord 直接转发。Windows 通过 Job Object 约束内核生命周期。运行中的转发子进程会尝试使用 HighQoS，保留显式调度策略。申请失败仍可正常启动。校验进程、托盘和面板不申请此策略。

## 从一次点击到一次状态更新

以修改混合端口为例。正在使用代理时更换端口会重启内核，请在隔离环境验证。

1. [设置页](../src/panel/settings.rs) 在面板内维护输入草稿。用户确认后，通过 `Message::Set` 提交 [Change](../src/preferences.rs)。
2. 面板向标准输出写入一行 JSON。宿主从匿名管道读取命令，通过通道交给服务线程。不要将调试输出写入这条协议流。
3. 服务线程检查变更，准备运行配置。内核管理模块检查端口可用性，根据用户偏好决定是否顺延，生成本地控制端口和随机密钥。
4. 运行中的配置需要重新启动时，服务线程协调内核与网络接入。状态快照通过宿主的 `Update::Status` 返回面板，页面根据实际监听地址刷新。失败时要保留错误信息和恢复路径。

代理组和活动连接使用单独的请求与响应。连接页可见时才请求明细。控制密钥留在后台。页面临时状态不应成为托盘运行所需的数据。

## GPUI 界面如何构建

[Dashboard](../src/panel.rs) 实现 GPUI 的 `Render`。每次渲染读取窗口宽度、系统外观和用户主题，构造 `Theme`，用 `div()`、Flex 布局和子元素组合侧栏与内容。交互更新面板状态后调用 `cx.notify()` 请求重绘。

- **主题与材质**　[style.rs](../src/panel/style.rs) 集中定义亮暗配色、卡片、控件、光标和信号指示。卡片用 24 px 圆角和半透明渐变，常规控件用 16 px 圆角。窗口背景在 Windows 使用 Mica，在 macOS 使用模糊，Linux 默认不透明。可用 `CLASHLITE_OPAQUE=1` 检查回退样式。
- **布局**　窗口宽度低于 820 个逻辑像素时收起侧栏文字。首页和设置页在 1210 及以上采用双栏。长节点名和路径应优先让文本区域收缩，保留操作按钮和延迟值。
- **页面边界**　节点在 [groups.rs](../src/panel/groups.rs)，连接在 [links.rs](../src/panel/links.rs)，分流在 [routes.rs](../src/panel/routes.rs)，文本编辑在 [document.rs](../src/panel/document.rs)。绘图组件见 [art.rs](../src/panel/art.rs)。

例如，在已有页面中显示只读状态时，可复用页面已有的 `Theme` 和布局函数。下面的表达式返回一个可加入父容器的卡片。

```rust
t.card().child(
    row()
        .justify_between()
        .child("混合端口")
        .child(t.small().min_w_0().truncate().child(port_text)),
)
```

新增页面时先在 [Page](../src/preferences.rs) 定义页面，再接入侧栏与 `Dashboard::content`。如需跨进程操作，定义类型化消息与返回状态，在服务线程处理副作用。避免在渲染函数中扫描进程、读取大文件或等待网络。

## 验证边界

关窗后检查面板是否退出、托盘能否再次打开、现有连接是否继续传输。网络恢复要核对实际占用的端口及当前代理归属。若其他软件已接管设置，不能写回过期备份。测试分层和提交要求见[贡献指南](../CONTRIBUTING.md)。
