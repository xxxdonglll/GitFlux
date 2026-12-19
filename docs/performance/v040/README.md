# GitFlux 0.4.0 性能复测

2026-12-19 在 Windows x64 上运行 release 构建，使用 Rust 1.100.1、Git for Windows 2.54.0 和原有合成仓库。每个样本连续运行 30 轮，未清空操作系统缓存。表中单位为毫秒，P50 取第 15 和第 16 个值的均值，P95 取第 29 个值。基线来自 [0.3.0 的复测](../v030/README.md)。

## 最终构建

| 测量范围 | 0.3.0 P95 | 0.4.0 P50 | 0.4.0 P95 | 0.4.0 最大值 |
| --- | ---: | ---: | ---: | ---: |
| [日常仓库约 97 KB 文本差异读取](final/daily.csv) | 41.87 | 45.25 | 53.98 | 71.17 |
| [20 万个跟踪文件和 1 万个未跟踪文件，完整状态](final/large.csv) | 141.15 | 155.07 | 180.69 | 194.07 |
| [大型仓库 100 个文件批量保存到文件列表下一帧回调](files-final.csv) | 184.12 | 211.63 | 248.70 | 250.85 |
| [10,100 个变更生成平面列表](final/browse.csv) | 0.3167 | 0.2557 | 0.3118 | 0.3730 |
| [10,100 个变更按名称筛选并生成树状列表](final/browse.csv) | 2.3463 | 1.2719 | 1.9757 | 2.1687 |
| [百万提交，含 commit-graph，读取前 100 条并计算连线](final/million.csv) | 41.81 | 47.38 | 55.69 | 56.12 |
| [百万提交，无 commit-graph，读取前 100 条并计算连线](final/million-unindexed.csv) | 37.51 | 46.75 | 55.18 | 60.38 |

树状列表筛选减少了小写 ASCII 路径的重复分配，该场景 P95 比旧记录低约 16%。文件页和贮藏页启动时跳过历史查询，过期的引用查询会取消。差异区块栏一次只创建六个区块按钮。Git 进程相关测量及文件刷新均慢于上版。两版没有在相同负载下交替测试，无法单独确定各改动对耗时的影响。后续需在相同负载、相同缓存条件下复验进程启动与 Git 查询开销。

## 计时边界与观察

- [文件页事件](files-final-events.csv)显示打开大型仓库时，进入 main 后 519.87 毫秒收到状态，528.78 毫秒达到列表下一帧回调。批量刷新在 10,000 与 10,100 条记录间交替，从最后一次保存到下一帧回调，30 轮均低于 300 毫秒。该脚本检查计数，尚未逐帧核实显示像素。树状列表测试另行校验筛选后的全部 10,000 条路径。
- [解压版文件页](startup-files-final.csv)和[解压版贮藏页](startup-stash-final.csv)在 Orion 样本上各启动一次。文件页列表回调为 327.72 毫秒，差异模型就绪为 365.76 毫秒。贮藏列表详情为 561.52 毫秒，差异模型为 616.10 毫秒。两次均无历史图计算完成事件，且各有一次差异模型就绪事件。[调整前的贮藏页](startup-stash.csv)曾生成两次差异。这些单次观察不用于比较启动延迟。
- [首轮文件刷新](files.csv)和[事件](files-events.csv)的 P95 为 290.98 毫秒，最大值 308.10 毫秒，1 轮超过目标。另保留开发期间的[日常仓库](daily.csv)、[大仓库](large.csv)、[列表](browse.csv)、[有索引历史](million.csv)与[无索引历史](million-unindexed.csv)全部读数。
- Git 差异、状态与历史项只计引擎调用，历史包含图布局。七项[性能验收目标](../README.md)仍需结合输入和真实绘制复测，尤其是同版 Sourcetree 对照、165 Hz 连续滚动、进程树私有工作集及显存。

## 复现

使用[基线生成器](../preview/README.md)提供的样本，在项目根目录运行。批量刷新脚本仅操作校验过的合成仓库，并在结束后恢复样本的初始改动。

```powershell
.\tools\verify.ps1 -Offline
foreach ($sample in 'daily','large','million','million-unindexed') {
    .\target\release\gitflux-bench.exe measure "target/examples/$sample" 30
}
.\target\release\gitflux-bench.exe browse target/examples/large 30
.\tools\measure-refresh.ps1 -FilesView -Rounds 30
```
