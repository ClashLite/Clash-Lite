# 工具与打包

- [check.py](check.py) 维护离线套件，[check_changes.py](check_changes.py) 决定变更路由。新增检查补成功、失败和空匹配用例。用 `python3 scripts/check.py --scripts-only` 验证离线脚本，系统测试独立隔离。
- 打包逻辑与 [test_packaging.py](test_packaging.py) 同步。macOS 的 codesign --force --sign - 不递归签署子程序，签应用前逐个检查并按需签名，覆盖未签名的 Intel 辅助程序。
- 版本与发布权限见[贡献指南](../CONTRIBUTING.md#手动发布)。检查不得触发打包发布、推送或修改真实用户状态。
