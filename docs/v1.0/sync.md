# Concord 上游同步与客户端升级

[1.0 目标](README.md) · [代码归属](architecture.md) · [跨版本验收](validation.md) · [客户端已有升级流程](../../CONTRIBUTING.md#升级-concord-内核)

Clash Lite 通过 [ClashLite/concord](https://github.com/ClashLite/concord) 维护自研能力，定期评估 [concord-net/concord](https://github.com/concord-net/concord) 的更新。**同步上游、发布定制内核、切换客户端锁文件和发布客户端是四个独立动作。** 完成前一步不会自动批准下一步。

## 本次同步预演

以下是 2027-01-01 的固定快照。重新同步时重新计算差异。表内提交链接用于复查当时的代码，不随分支移动。

| 对象 | 记录 |
| --- | --- |
| 客户端 | [Dev · b2b705a](https://github.com/ClashLite/Clash-Lite/tree/b2b705add0977832c52c4914bd5184c6c3cae1c3)，桌面和 Android 锁定 `v0.1.1+5` |
| 共同祖先 | [5cd37d9](https://github.com/concord-net/concord/commit/5cd37d9cd8c8e5073773b2dfe5a053f7d433170d) |
| 组织 fork | [main · 97cb089](https://github.com/ClashLite/concord/commit/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6)，独有 4 个提交，含一次上游合并，共改动 7 个文件 |
| 上游候选 | [main · c6d556a](https://github.com/concord-net/concord/commit/c6d556a108df6e2127832515b945c9c2cc086fa1)，尚有 7 个提交、35 个改动文件 |
| 同时改动 | 仅 `bins/desktop/src/main.rs`。fork 改 macOS 内存分配器，上游改权限检查。该文件可三方合并 |
| 修复前的预演 | 原版准备成功，合并候选的 Android 准备失败。当时仅验证了准备步骤 |
| 修复后的复核 | 两套完整源码均构建出 ARM64 Dev APK。详见 [R01 构建记录](../ANDROID.md#r01-concord-打包复核) |

须保留并复核 [macOS jemalloc](https://github.com/ClashLite/concord/commit/03e3ba0c9a6e6d5c446ddd1dbdc4c8ff137d316f)、[桌面构建参数](https://github.com/ClashLite/concord/commit/86fa5406ad6072cada206196400c42c3b0b03a40) 和 [fork 发布条件](https://github.com/ClashLite/concord/commit/72da0c678dc0294b7e6897424cb5810dad4efdff)。上游包含 SOCKS5 关闭时序、Windows 路径处理、测试和 Android 构建预算等变更。查看两侧差异时区分 [fork 独有提交](https://github.com/ClashLite/concord/compare/5cd37d9cd8c8e5073773b2dfe5a053f7d433170d...97cb089a9871cfc993ff7aa70e43fe43ef8fdae6) 与 [上游新增提交](https://github.com/concord-net/concord/compare/5cd37d9cd8c8e5073773b2dfe5a053f7d433170d...c6d556a108df6e2127832515b945c9c2cc086fa1)。

### Android 旧版适配器为何失败

[旧入口](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/bins/desktop/src/main.rs#L15-L21) 使用 `#[cfg(unix)]` 和导入别名 `use concord_platform::runs_as_root as is_privileged;`。[上游入口](https://github.com/concord-net/concord/blob/c6d556a108df6e2127832515b945c9c2cc086fa1/bins/desktop/src/main.rs#L15-L21) 改为直接导入 `use concord_platform::is_privileged;`。[客户端打包脚本](https://github.com/ClashLite/Clash-Lite/blob/b2b705add0977832c52c4914bd5184c6c3cae1c3/scripts/android_compact.py#L39-L51) 逐字替换旧写法，要求唯一命中。导入变更导致 `stage()` 在第 48 行抛出 `Concord layout changed; review the shared Android adapter`。

| 输入 | 准备结果 |
| --- | --- |
| 已锁定内核的入口、清单和依赖锁 | 成功 |
| 只把入口换为三方合并结果 | 失败，旧导入不再存在 |
| 临时对照只将导入还原成旧写法 | 准备成功，生成的入口包含 `privileged: false`。这一步仅用于定位 |
| 客户端原有 `scripts.test_android_compact` | 7 个用例通过。原有样例不能发现真实入口的这次变化 |

**复查步骤**　将三个提交的同一入口按 fork、共同祖先、上游顺序送入 `git merge-file -p`，保留原始文件。为原版和候选各准备新的临时输入目录，放入 `bins/desktop/Cargo.toml`、`Cargo.lock` 和对应的 `bins/desktop/src/main.rs`。在上述客户端提交的仓库根目录执行下列命令。每次指定独立输入，输出目录须不存在且位于输入之外。

```sh
python -B -m unittest scripts.test_android_compact
python -B -c "import sys; from pathlib import Path; sys.path.insert(0,'scripts'); import android_compact as a; a.stage(Path(sys.argv[1]),Path(sys.argv[2]))" ./candidate-input ./candidate-output
```

运行前将 `./candidate-input` 和 `./candidate-output` 换成各自的临时目录路径。只对照入口时上述三个文件均取自已锁定内核，候选仅替换入口。验证真实构建时使用完整的候选源码和干净输出目录，不能用最小样本代替 APK。

**修复后复查**　[当前适配器](../../scripts/android_compact.py) 识别旧版 Unix 别名和新版统一导入，拒绝缺失、重复及未知的导入。两者都保留 Android 的应用权限语义。后续同步仍需使用真实候选构建，再按 [M0 验收要求](validation.md) 核对桌面兼容与回退。长期将共享构建入口放入 fork，减少对桌面源码做文本替换。升级验收完成前保留原始锁定组合。

## 分支建议

| 位置 | 用途 |
| --- | --- |
| `upstream/main` | 上游远程跟踪分支，只作为评估来源 |
| `origin/main` | 组织 fork 已验证的稳定线，保留原有历史和已发布标签 |
| `origin/Dev` | 拟建立的内核日常集成线。审查时 fork 只有 main，与客户端现有 Dev 分开管理 |
| `feat/*`、`fix/*` | 按出口保护、应用接管、DNS、故障恢复等任务拆分，每项带独立回归 |
| `sync/upstream-<日期>` | 临时同步线，从组织内核 Dev 建立。尚无 Dev 时先基于 main 做预演 |

客户端照常在自己的 Dev 分支开发。将通用修复与产品策略分开提交，便于独立回滚。上游已有等效实现时，先对齐行为和测试，再移除重复实现。拟在 fork 的 `docs/downstream.md` 记录长期差异、触碰的上游模块、回归编号及移除条件。

## 每次同步怎么做

在独立的 **Concord** 工作区确认 `origin` 指向组织 fork，`upstream` 指向原仓库。首次配置时若尚无 upstream，使用 `git remote add upstream https://github.com/concord-net/concord.git`。先检查工作区及分支，避免在客户端仓库或有他人改动的工作树操作。[GitHub 的 fork 同步说明](https://docs.github.com/en/pull-requests/how-tos/work-with-forks/syncing-a-fork)

以下示例适用于已有内核 Dev 的情况。临时分支名每次换成未使用的名称。使用完整历史或确保能找到共同祖先。只在已获准集成的隔离工作区执行合并步骤。

```sh
git status -sb
git fetch origin
git fetch upstream --no-tags
git rev-list --left-right --count origin/Dev...upstream/main
git diff --name-only upstream/main...origin/Dev
git diff --name-only origin/Dev...upstream/main
git switch -c sync/upstream-20270101 origin/Dev
git merge --no-ff --no-commit upstream/main
```

1. 记录两侧 SHA 与共同祖先，核对协议、控制接口、编译特性、平台权限、发布工作流和测试变化。同步时不将上游版本标签自动纳入本地发布流程。[Git fetch](https://git-scm.com/docs/git-fetch) · [Git merge](https://git-scm.com/docs/git-merge)
2. 逐项解决语义冲突。不得用重置、整文件覆盖或共享分支强推丢失 fork 工作。需要放弃这次尚未提交的合并时，仅在本次干净的临时工作树确认合并进行中后使用 `git merge --abort`。
3. 对合并候选执行内核分层、兼容、转发和保护测试，再将真实候选源码送给 Android 适配器。测试报告注明输入 SHA、目标平台和未验证项。记录合并提交后，保留上游祖先关系，将通过的候选纳入内核 Dev。避免把整次同步压成失去上游历史的单个补丁。
4. 确认拟发布提交与验收提交一致，再按授权进入内核稳定线。当前 [fork 发布工作流](https://github.com/ClashLite/concord/blob/97cb089a9871cfc993ff7aa70e43fe43ef8fdae6/.github/workflows/release.yaml#L1-L24) 接收 `v*` 标签，不能拿发布标签做普通同步测试。

## 自动检查与升级条件

以下为**拟新增**检查。使用定期只读差异报告和手动候选验证，普通检查不写库、不发版、不使用签名密钥。客户端沿用[现有检查约定](../../AGENTS.md)，不新增 PR 事件触发。

| 拟议任务 | 检查内容 | 失败后处理 |
| --- | --- | --- |
| `upstream-check.yaml` | 两侧提交、改动文件、重叠路径、三方合并预演 | 输出冲突与需人工核对的模块 |
| `downstream-tests.yaml` | 分层、普通规则兼容、受保护出口、进程归属、故障测试和性能对比 | 对应能力不准进入稳定线，保留失败输入 |
| `compatibility-check.yaml` | 对固定提交验证桌面 CLI、受控接口、Android 真实适配、目标 ABI、构建体积和摘要 | 禁止移动客户端锁文件，报告未通过平台 |

**交给客户端的条件**

- 桌面在 [concord.lock](../../scripts/concord.lock) 第一行记录已发布的内核版本，再记录 Windows、macOS、Linux 各自 x86_64 与 aarch64 资产名和 SHA-256。沿用 [package.py](../../scripts/package.py) 中的命名约定。
- [concord-android.lock](../../scripts/concord-android.lock) 第一行必须相同，下一行固定 `commit <40 位源码 SHA>`。[android_ci.py](../../scripts/android_ci.py) 校验两端版本和 SHA 格式，发布前还要确认该 SHA 对应经验证的实际源码。对照 [Android 构建说明](../ANDROID.md) 检查 ABI、CLI、JNI、Geo、最低 API、包体和签名条件。
- 两份锁文件和需要的适配变更一起评审，保留校验与第三方声明。向用户开放新能力前验证升级、旧内核拒绝未知能力、配置保留和回滚。发现退化时先在客户端退回整套已验证组合，保留用户授权，无法继续满足严格保护时保持阻断并提示。不能把已发布标签改指向新提交。
- 同步报告列出候选与基线、通过和未测项、平台风险、是否建议升级。未经独立授权，不自动合入稳定分支、推送标签、发布内核、更新客户端版本或部署官网。

[对应验收 V14、V15](validation.md) · [回到 1.0 目标](README.md)
