# 工具与打包

- [check.py](check.py) 维护离线套件，[check_changes.py](check_changes.py) 决定变更路由。新增检查补成功、失败和空匹配用例。用 `python3 scripts/check.py --scripts-only` 验证离线脚本，系统测试独立隔离。
- 打包逻辑与 [test_packaging.py](test_packaging.py) 同步。macOS 的 codesign --force --sign - 不递归签署子程序，签应用前逐个检查并按需签名，覆盖未签名的 Intel 辅助程序。
- 平台菜单和默认值与 [release_matrix.py](release_matrix.py)、[android_ci.py](android_ci.py) 同步。更改检查范围时同时更新 [ci_targets.py](ci_targets.py) 和 [test_check.py](test_check.py)。验证时分别测试单包、全部、错误输入与历史基线缺失。
- 手动发布只接受一个 ARM64 候选。构建前只检查签名配置是否齐全，仅在 main 的受保护签名步骤使用密钥。校验证书、版本码、全量校验和、上传后的草稿及官网回读。变更[发布矩阵](release_matrix.py)时同步核对 [verify_release.py](verify_release.py)、[update_manifest.py](update_manifest.py)、[release_status.py](release_status.py) 及迁移记录。
- 版本与发布权限见[贡献指南](../CONTRIBUTING.md#手动发布)。检查不得触发打包发布、推送或修改真实用户状态。
- 禁止 PR 自动检查（见根 [AGENTS.md](../AGENTS.md#pr-自动检查)）：`.github/workflows/` 中[CI](../.github/workflows/ci.yml) 接收 `main`、`Dev` 推送，按 [ci_targets.py](ci_targets.py) 只运行检查。Android 检查保留 `android` 分支推送。各平台共用手动 `workflow_dispatch` 和可复用 `workflow_call` 入口。发布仅限手动。不得新增 `pull_request`/`pull_request_target` 的单行、数组或多行触发。`scripts/test_check.py` 的 `WorkflowGuardTests` 离线覆盖全部工作流防回归。
