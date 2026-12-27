# 变更片段

每个并行任务在 `.changes/<任务名>.md` 写自己的更新日志条目（一行一条，
格式 `- **标题**：说明`，规则与根目录 `ChangeLog.md` 的 Unreleased 一致），
互不修改同一文件。集成时聚合一次：

```sh
python3 scripts/change_fragments.py check       # 只校验并报告冲突
python3 scripts/change_fragments.py aggregate   # 写入 ChangeLog.md，可重复运行
python3 scripts/change_fragments.py aggregate --consume  # 成功后删除已聚合片段
```

标题已存在且内容完全一致时跳过；标题相同但说明不同是冲突，聚合拒绝写入。
发布只读取 `ChangeLog.md`，发版前先聚合，保持现有发布流程不变。
本文件（README.md）不作为片段收集。
