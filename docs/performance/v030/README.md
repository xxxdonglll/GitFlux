# GitFlux 0.3.0 性能复测

2026-12-19，在 Windows 11 x64、Ryzen 5 5600X、32 GB 内存和 NVMe 上运行 Rust 1.100.1 的 release 构建，使用 Git for Windows 2.54.0。每项 30 轮，未清空操作系统缓存。下表以毫秒计，P50 取排序后中间两项的均值，P95 取第 29 项。基准程序与桌面程序共用仓库引擎，渲染时间单独说明。

## 最终构建

| 测量终点 | [0.2.0 P95](../v020/README.md) | 0.3.0 P50 | 0.3.0 P95 | 0.3.0 最大值 |
| --- | ---: | ---: | ---: | ---: |
| [百万提交，无 commit-graph，前 100 条历史与图布局](final/million-unindexed.csv) | 41.90 | 35.38 | 37.51 | 38.40 |
| [百万提交，有 commit-graph，前 100 条历史与图布局](final/million.csv) | 51.96 | 36.48 | 41.81 | 43.25 |
| [20 万个跟踪文件，1 万个未跟踪文件，完整状态](final/large.csv) | 166.93 | 136.92 | 141.15 | 148.16 |
| [日常仓库，97,233 字节文本差异读取](final/daily.csv) | 58.55 | 36.61 | 41.87 | 41.91 |
| [批量保存 100 个文件至历史页状态回调](refresh.csv) | 191.79 | 160.08 | 170.90 | 173.27 |
| [批量保存 100 个文件至文件列表下一帧回调](files.csv) | 未测 | 169.46 | 184.12 | 199.66 |

在相同的生成样本上，日常文本差异 P95 降低约 28.5%，大型仓库状态读取降低约 15.4%。历史页的批量保存回调降低约 10.9%。本轮将 Git 只读进程轮询改为 Windows 句柄等待，事件合并窗口从 42 毫秒缩短到 24 毫秒，并合并已被主动刷新覆盖的事件。分时测试存在系统负载差异，无法单独归因给某一项修改。

**波动记录**　本轮开发期间也跑过 [日常仓库](daily.csv)、[大仓库](large.csv)、[有索引百万提交](million.csv)、[无索引百万提交](million-unindexed.csv)。无索引历史首批的初测 P95 为 83.67 毫秒，第 1、3、21 次超过 75 毫秒。[第二组](million-unindexed-repeat.csv) 为 39.79 毫秒。以上记录完整保留，最终表使用后续统一构建的整组数据。仍需跨启动、不同负载及冷缓存复测。

## 新增计时

- [文件列表构建](final/browse.csv)使用已读取的 10,100 个变更。单列按路径排序的 P95 为 0.3167 毫秒，按 `resource_` 筛选、按文件名排序并生成树状行的 P95 为 2.3463 毫秒。每轮逐项校验全部 10,000 个结果路径，校验耗时排除在外。该组计时只衡量 Rust 数据处理。[前期记录](browse.csv)可供复核。
- [回看提交](final/revisit.csv)每轮先清空会话缓存，连续取 4 个提交的详情和各自首个文件的差异，再按相同顺序读取一次。共 1,885 字节补丁。每轮核对消息、文件和补丁内容一致。4 次合计 P95 首遍为 266.0209 毫秒，命中后为 0.0116 毫秒。该组只测引擎调用，未包含线程调度、GPUI 差异解析或绘制。[前期记录](revisit.csv)采用相同方法。
- [文件页事件](files-events.csv)与[历史页事件](refresh-events.csv)来自两个独立的桌面进程。每轮等待 10,000 条未跟踪记录，随后改写 100 个文件，从最后一次写完到对应事件的 0 个已暂存、10,100 个未暂存计数。监听可以在最后一次保存前启动。文件页以渲染包含新列表的界面后触发的 GPUI 下一帧回调为终点。首次打开文件页，完整状态在进入 main 后 581.97 毫秒到达，列表下一帧回调为 589.81 毫秒。该测试核对总数，未逐帧验证屏幕像素与每个文件的内容。
- [解压版 Aurora 首次打开](startup-aurora.csv)记录了一个 96 提交样本。文件列表下一帧回调为 337.08 毫秒，差异模型就绪为 365.44 毫秒。[恢复两标签会话](startup-session.csv)时仅有一个仓库打开事件，历史布局与差异模型分别为 345.12 和 418.10 毫秒。两个启动样本均为单次观察。

## 复现

用[基线生成器](../preview/README.md)准备样本。对未写入 commit-graph 的副本使用 `million-unindexed` 名称。在项目根目录使用 PowerShell 7，批量保存脚本仅操作校验过的 `target/examples/large` 合成样本，退出时恢复其初始改动。

```powershell
.\tools\verify.ps1 -Offline
foreach ($sample in 'daily','large','million','million-unindexed') {
    .\target\release\gitflux-bench.exe measure "target/examples/$sample" 30
}
.\target\release\gitflux-bench.exe browse target/examples/large 30
.\target\release\gitflux-bench.exe revisit target/examples/daily 30
.\tools\measure-refresh.ps1 -FilesView
.\tools\measure-refresh.ps1
```

[七项验收目标](../README.md)仍有未测部分。尚未逐项获得同版本 Sourcetree 同机记录、输入到实际显示的延迟、165 Hz 连续滚动交付率、进程树私有工作集峰值和显存数据。
