# GitFlux 0.14.4 性能复测

在 Windows 11、Ryzen 5 5600X、32 GB 内存、RX 6900 XT、NVMe、165 Hz 下运行候选程序。按[统一测量口径](../README.md)直接运行桌面进程，起点不含顶层启动器的进程创建，也不含在线检查。使用合成仓库，测试目录与个人设置隔离。

| 场景 | 实测 | 目标 | 结论 |
| --- | --- | --- | --- |
| [日常仓库启动](launch.csv) | P95 332.59 ms | ≤ 500 ms | 通过 |
| [选择文本差异](diff.csv) | P95 36.72 ms | ≤ 80 ms | 通过 |
| [预热后保存 100 个文件](refresh.csv) | 刷新至 10,100 项，P95 96.94 ms | ≤ 300 ms | 通过 |
| [大型工作区完整状态](launch.csv) | P95 573.14 ms，列表下一帧 586.15 ms | ≤ 2,000 ms | 通过 |
| [百万提交历史首屏](launch.csv) | 有索引 P95 430.42 ms，无索引 405.55 ms | ≤ 1,000 ms | 通过 |
| [30 秒历史滚动](frames.csv) | 首轮 98.73 FPS，但前台采样 0/59 | ≥ 60 FPS 且无明显卡顿 | 前台条件不满足，未通过验收 |
| [进程树私有工作集](memory.csv) | 峰值 132.18 MiB，另记 [GPU 数据](gpu.csv) | ≤ 512 MiB | 通过 |

启动与刷新各 30 轮。使用相同的四个预生成仓库，统计按从小到大排列后的最近秩 P95。滚动用 PresentMon 跟踪实际交付帧，首次测试中 59 次采样均无遮挡，但焦点不在测试窗口。后续尝试也未取得完整连续前台样本，不能据此声称滚动达标。未对不同网络下的生产更新下载与首屏做完整交叉测试。

## 复测

按[样本准备说明](../README.md)准备日常、大型、有索引和无索引百万提交仓库。将 `$pm` 指向支持项目参数的 PresentMon。保持测试窗口在前台且无遮挡。

```powershell
$exe = (Resolve-Path target/release/gitflux.exe).Path
./tools/measure-acceptance.ps1 -Executable $exe -Rounds 30 -Theme dark -PresentMon $pm
./tools/measure-refresh.ps1 -Executable $exe -Rounds 30 -FilesView
./tools/summarize-scroll.ps1 -Directory $resultDirectory -Hz 165
```

`$resultDirectory` 使用第一条测量脚本输出的 `target/accept-*` 目录。
