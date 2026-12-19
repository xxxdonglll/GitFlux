# GitFlux 0.10.0 第二轮性能复测

2026-12-19，Windows 11 x64，Ryzen 5 5600X、32 GB、RX 6900 XT、NVMe，3440 × 1440、165 Hz。使用[解压后的未签名便携包](../../release/README.md)与 Release 基准程序。每个进程使用独立的应用配置，保留操作系统文件缓存。以下时间单位为毫秒，P95 取升序第 ⌈0.95 × N⌉ 项。与[上轮](../v0100/README.md)采用相同的七项门槛。

**六项通过，165 Hz 交付未通过。** 本机未完成空闲前台和物理混合 DPI 跨屏复验，M11 仍在进行。

## 桌面端

| 场景 | 目标 | 结果 | 验收及证据 |
| --- | --- | --- | --- |
| 1 万提交、1 万文件启动 | ≤ 500 | P50 241.63，P95 286.43 | 通过。[30 次新进程](launch.csv)，状态和历史行另计 P95 380.64、341.72 |
| 100 KB 内文本差异 | ≤ 80 | P50 42.34，P95 42.92 | 通过。[30 次文件选择](diff.csv)与[逐次内容检查](diff-events.csv) |
| 20 万跟踪、1 万未跟踪，预热后修改 100 个文件 | ≤ 300 | P50 100.23，P95 117.72 | 通过。[30 轮](files.csv)，[列表事件](files-events.csv) |
| 首次打开大型仓库 | ≤ 2000 | 完整状态 P95 526.95，列表 P95 534.21 | 通过。[30 个新进程](launch.csv)均为 0 已暂存、10,100 未暂存 |
| 百万提交首屏图 | ≤ 1000 | 有 commit-graph 时 P95 368.21，无索引时 360.70 | 通过。[各 30 个新进程](launch.csv)，默认首批 200 行图布局后的下一帧 |
| 165 Hz 连续滚动 30 秒 | ≥ 95% | 60.95% 和 53.80% | 未通过。[首轮](frames.csv)与[独立复测](repeat-frames.csv) |
| 单个大型仓库进程树 | ≤ 512 MiB | 私有工作集峰值 131.50 MiB | 通过。[81 次采样](memory.csv)、[视图切换](memory-events.csv)和[显存](gpu.csv) |

从操作系统进程创建计到窗口帧回调和 WM_NULL 响应两者中较晚者。历史、列表与差异采用内容就绪后的下一帧回调，未计物理点击和扫描输出延迟。差异验证 1,000 行新增文本。文件列表从最后一次写入算到正确数量出现，61 个目标状态按 10,100 与 10,000 交替出现。另有两个中间状态 10,085 和 10,027，未用作刷新完成时间。内存为每次采样时主进程及子进程私有工作集的总和，可能漏掉短命进程。浏览结束时记录专用显存 28.75 MiB、共享显存 2.59 MiB，不计入私有工作集。

## 165 Hz 画面交付

提交图在 1200 × 800 客户区按每秒 1,050 逻辑像素往返滚动，上下界为 0 与 2,400。测试进程逐帧把位移写入内存，记下结束时间后再集中写盘。绘制时工具栏复用 GPUI 视图，直线段直接生成矩形，斜线继续使用路径。构建沿用 GPUI 原生 HWND 模式，没有修改全局显卡设置。

[采集脚本](../../../tools/measure-acceptance.ps1)只跟踪测试进程。测试窗口靠右显示，约每 500 毫秒记录前台状态、九点可见性、最小化、遮蔽和桌面刷新率。九个点可见无法证明每个像素在相邻采样之间都可见。测试环境中另有较高的 3D 负载，首轮结束后一次计数约 64%，不能据此推断唯一原因。尚缺独占前台、空闲桌面的等价测量。

[汇总脚本](../../../tools/summarize-scroll.ps1)核对单一 PID、交换链、30 秒覆盖和六个 5 秒区间的滚动范围，按 QPC 时钟换算。提交按 CPUStartQPCTime 计，实际显示按 CPUStartQPCTime + DisplayLatency 落入同一 30 秒区间且 DisplayedTime 有效并大于零计。分母为 4,950，至少需要 4,703 帧。延迟分布按提交时刻分组，窗口边界处的样本数可以与显示帧数略有差异。

| 测试 | 回调 | 提交 | 显示 | 可见采样 | 前台采样 | 交付率 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 默认路径 | 4951 | 4951 | 3017 | 59/59 | 0/59 | 60.95% |
| 默认路径复测 | 4951 | 4951 | 2663 | 59/59 | 0/59 | 53.80% |
| DirectComposition 对照 | 4951 | 4950 | 2642 | 59/59 | 0/59 | 53.37% |

- 首轮[滚动轨迹](scroll.csv)、[时钟](clock.csv)、[窗口状态](composition.csv)、[PresentMon](present.csv)、[显示帧](display.csv)、[延迟](latency.csv)。单次刷新间隔约 6.06 ms。GPUTime P95 为 0.17 ms，GPULatency 为 21.19 ms，DisplayLatency 为 20.74 ms。应用按目标频率提交仍会丢失交付，GPU 执行耗时无法解释全部延迟。
- 复测[滚动轨迹](repeat-scroll.csv)、[时钟](repeat-clock.csv)、[窗口状态](repeat-composition.csv)、[PresentMon](repeat-present.csv)、[显示帧](repeat-display.csv)、[延迟](repeat-latency.csv)。
- 只在测试进程的启动环境设 `GPUI_DISABLE_DIRECT_COMPOSITION=0` 复核另一条渲染路径。见[汇总](dcomp-frames.csv)、[轨迹](dcomp-scroll.csv)、[时钟](dcomp-clock.csv)、[窗口状态](dcomp-composition.csv)、[PresentMon](dcomp-present.csv)、[显示帧](dcomp-display.csv)和[延迟](dcomp-latency.csv)。两种路径都没有达到 95%，保留原设置。
- 上轮两次为 22.18% 和 23.23%。上轮缺少窗口可见性记录。本轮的窗口位置和覆盖监测有所变化，两轮差值不能全部归因于代码改动。

## 完整状态长批次

同一目录轮换四个 Release 基准程序，逐次检查 10,100 项变更。每次在进程内执行历史、完整状态、差异读取，表内只统计状态段。[短批次](rotate-11.csv)各 8 × 11 次，[长批次](rotate-30.csv)各 4 × 30 次。预热统计按进程排除第一次读取。

| 构建 | 短批预热 P50 / P95，80 次 | 长批预热 P50 / P95，116 次 | 长批含首读 P95 |
| --- | ---: | ---: | ---: |
| 0.7.0 | 91.95 / 116.59 | 95.52 / 115.20 | 115.92 |
| 0.9.0 | 94.13 / 107.77 | 95.90 / 110.17 | 111.82 |
| 0.10.0 首轮 | 89.88 / 107.96 | 91.00 / 99.32 | 102.32 |
| 0.10.0 第二轮 | 83.79 / 102.75 | 89.02 / 105.85 | 110.75 |

本轮短批预热 P95 最低。长批预热 P95 比 0.7.0、0.9.0 分别缩短 9.35 和 4.32 ms，但比首轮 0.10.0 增加 6.53 ms。四线程[试验版本](experiment-4workers.csv)在另一轮中为 106.40 ms，同场首轮为 102.50 ms。最终版本使用六个扫描线程上限，减少了每个目录记录所需的数据，并以 256 KiB 分块核对整个索引。详见[Git 读取架构](../../architecture/git.md)。

另做[两版独立交替复测](paired-30.csv)。按进程交换顺序，各 10 × 30 次。排除首读后每版 290 次，P50 从 87.19 降至 81.87 ms，P95 从 103.09 降至 100.47 ms。包含首读的 P95 从 110.93 升至 111.34 ms。相比 0.7.0 和 0.9.0 的长批次预热退化在本次四版对照中未再出现。与首轮 0.10.0 相比，两版和四版测试的 P95 方向不同，不能认定尾延迟稳定领先。

[另外 30 轮字段对照](check-status.csv)全部匹配 Git 全量查询。候选路径与直接 Git 的 P95 分别为 132.15、172.13 ms，固定先后顺序只用于核对。未缓存工作树状态结果。

## 无索引百万提交

[基准程序交替启动](rotate-history.csv)各 30 次，每次读取三轮。首批查询 100 条并构图。首轮构建首读 P50/P95 为 34.47/44.03 ms，本轮为 8.78/11.69 ms，P95 缩短 73.45%。同一进程后两次读取的 P95 为 2.22 和 2.20 ms。

本轮在打开工作树时并行检查配置，打开加首读的 P50 为 42.75 ms、P95 为 49.04 ms。旧程序未单独输出 open_ms。两版均从外部测量每次进程启动到三轮历史和状态读取完成，整批 P95 从 195.35 降到 170.40 ms。每个进程的整批耗时和打开耗时在三行中重复，统计时仅取 read=1。首次启动保留操作系统缓存。

[有索引](check-million.csv)和[无索引](check-million-unindexed.csv)各 30 轮交替核对普通和第一父提交模式。提交、父节点、标记、作者、日期、标题与分页标志均与 Git 一致。另有[有索引会话](million.csv)、[无索引会话](million-unindexed.csv)、[桌面首屏事件](history-startup-million-unindexed.csv)与[主进程观测](history-memory.csv)。

## 其他检查

[日常仓库](daily.csv)文本差异 P95 为 36.10 ms。[列表构建](browse.csv)平面和树形 P95 分别为 0.2197、2.0899 ms。[取消查询](cancel-million.csv)P95 为 22.306 ms。[分批导入](assets.csv)达到 6,003 项时刷新 86.76 ms，最大 [UI 探针间隔](asset-events.csv) 34.68 ms，另有 [30 次逐字段检查](asset-check.csv)。操作回归、测试名和截图见[界面回归](../../parity/v0100-r2.md)。

## 复测

使用 PowerShell 7，仓库样本及工具要求见[基准手册](../README.md)。`$v070`、`$v090` 和 `$first` 分别指向本机留存的三份旧基准程序，`$exe` 指向解压后的 GitFlux.exe，`$pm` 指向支持 QPC 毫秒时间戳的 PresentMon。每次采集会输出独立目录。

```powershell
./tools/verify.ps1 -Offline
./tools/measure-acceptance.ps1 -Executable $exe -Test all -Rounds 30 -PresentMon $pm
./tools/summarize-scroll.ps1 -Directory $capture
./tools/measure-refresh.ps1 -Executable $exe -FilesView -Rounds 30
./tools/compare-status.ps1 -Baseline030 $first -FirstLabel 0100 -Baseline070 $v070 -Previous $v090 -SecondLabel 090 -CandidateLabel r2 -Rounds 4 -WarmReads 29
./tools/compare-status.ps1 -Previous $first -SecondLabel 0100 -CandidateLabel r2 -Rounds 10 -WarmReads 29
./tools/compare-history.ps1 -Previous $first -PreviousLabel 0100 -CandidateLabel r2
./target/release/gitflux-bench.exe check-history target/examples/million-unindexed 30
./target/release/gitflux-bench.exe check-status target/examples/large 30
```

| 基准程序 | SHA-256 |
| --- | --- |
| 0.7.0 | `877CDAE25BF62DD478F1DB78115ED28E0431F4E38BBD0497B4FBC797447F6405` |
| 0.9.0 | `498A57CE8F90F70EE56E3ED73539539E6E27FB80B45DC34A13C83EB936E1CC39` |
| 0.10.0 首轮 | `15310A6032FFEE8781A725995EDB9337540C112DF30A6EE94FECACDF854C9709` |
| 四线程试验 | `19B7137537929ABD1180B531C7D8C26BDE9B00C3BB7C92EA842C1CE82C65B638` |
| 0.10.0 第二轮 | `4184A06AD656C957AB61D80CE372D835C1D176A9339FFAD44BD4971615277527` |
