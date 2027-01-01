# 变更片段

在各自的 `.changes/<任务名>.md` 写[待发布更新](../CONTRIBUTING.md#待发布更新)，按适用平台分组。三桌面系统共用写 [桌面端]，四端共用写 [全平台]。不同平台可有同名标题。

```markdown
[Android]:
1. **下载提示**：显示百分比。

[macOS、Linux]:
1. **托盘图标**：改进深色模式下的对比度。
```

集成时聚合一次。

```sh
python3 scripts/change_fragments.py check       # 只校验并报告冲突
python3 scripts/change_fragments.py aggregate   # 写入 ChangeLog.md，可重复运行
python3 scripts/change_fragments.py aggregate --consume  # 成功后删除已聚合片段
```

标题已存在且内容完全一致时跳过；标题相同但说明不同是冲突，聚合拒绝写入。
发布只读取 `ChangeLog.md`，发版前先聚合，保持现有发布流程不变。
本文件（README.md）不作为片段收集。
