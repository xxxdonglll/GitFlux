# GitFlux 0.10.0 七项性能复测

2026-12-19。Windows 11 x64，Ryzen 5 5600X、32 GB、RX 6900 XT、NVMe，3440 × 1440、165 Hz。Rust 1.100.1 Release、Git for Windows 2.54.0、Git LFS 3.7.1。使用[解压后的便携程序](../../release/README.md)，独立测试配置，合成仓库。文件系统缓存保留。P95 取升序第 ⌈0.95 × N⌉ 项，时间单位为毫秒。预览版通过 6 项本机测量，滚动未通过。产品验收还需要真实跨屏和其他机器的数据。

## 桌面程序

| 项目 | 目标 | 本机结果 | 验收与原始记录 |
| --- | --- | --- | --- |
| 日常仓库启动 | ≤ 500 ms | 30 次 P50 250.90，P95 298.99 | 通过。[进程创建到窗口响应](launch.csv)，另计状态 P95 392.43、历史行 410.01 |
| 100 KB 内文本 | ≤ 80 ms | 30 次 P50 42.44，P95 48.49 | 通过。[选择到下一帧](diff.csv)和[内容验证事件](diff-events.csv) |
| 20 万跟踪文件，预热后改动 100 个 | ≤ 300 ms | 30 次 P50 109.01，P95 120.16 | 通过。[末次写入到列表更新](files.csv)，[61 个帧事件](files-events.csv)严格交替 10,100、10,000、10,100 |
| 首次打开同一大型仓库 | ≤ 2000 ms | 完整状态 P95 498.17，完整列表 P95 510.11 | 通过。[30 个新进程](launch.csv)，均为 0 已暂存和 10,100 未暂存 |
| 百万提交首批图 | ≤ 1000 ms | 有 commit-graph 时 P95 404.12，无索引时 P95 420.58 | 通过。[各 30 个新进程](launch.csv)，包含分支与合并。计到默认首批 200 行图布局完成后的下一帧，首屏仅绘制可见行 |
| 165 Hz 连续滚动 30 秒 | ≥ 95% | 22.18% 和 23.23% | 未通过。[第一次](frames.csv)和[独立复测](repeat-frames.csv) |
| 进程树私有工作集 | ≤ 512 MiB | 采样峰值 128.35 MiB | 通过。[83 个采样点](memory.csv)、[视图切换](memory-events.csv)和[显存](gpu.csv) |

启动取操作系统进程创建时间，终点为首个窗口帧回调和 WM_NULL 响应两者中较晚者。窗口每轮从新配置打开，不清空系统缓存。文件测试从列表选择处理函数开始，读取真实工作区文本并交给差异控件，确认 1,000 行预期新增内容和可渲染状态后记录下一帧。时间包含查询、解析和交付，不含硬件鼠标与显示器延迟。文件列表亦用帧回调作界面代理。另有[窗口消息点击和输入检查](../../parity/v0100.md)。

一次较早的[并行编译期间刷新](refresh-during-build.csv) P95 为 365.43，超过目标。[事件](refresh-during-build-events.csv)可见中途状态与重复请求，使用的是渲染设置调整前的构建。最终版本在编译结束后单独测量。此处未证明重负载下的刷新也能达标。

内存使用同一个大型仓库，从历史提交差异进入工作副本，再选择已修改的文本文件。按父子 PID 枚举进程树并读取 [PROCESS_MEMORY_COUNTERS_EX2](https://learn.microsoft.com/en-us/windows/win32/api/psapi/ns-psapi-process_memory_counters_ex2) 的 PrivateWorkingSetSize。在每个采样点求和后取最大，可能漏掉采样间的短命子进程。显存为浏览结束时进程计数器读数，专用 28.75 MiB、共享 2.59 MiB，不计入私有工作集，未测显存峰值。

## 画面交付

程序在百万提交历史的首批数据内以每秒 1,050 逻辑像素往返滚动，连续 30 秒。用 [PresentMon](https://github.com/GameTechDev/PresentMon) 只跟踪本次程序 PID。CPUStartQPCTime 以毫秒记录，加 DisplayLatency 后映射到应用的 30 秒窗口。仅统计 DisplayedTime 有效且大于零的画面，分母为 4,950 个刷新周期，最低须交付 4,703 帧。应用侧回调不能代表实际显示。

- 首轮有 4,878 次回调，显示 1,098 帧，22.18%。[回调](scroll.csv)、[时钟](clock.csv)、[PresentMon](present.csv)、[有效画面](display.csv)。
- 复测有 4,883 次回调，显示 1,150 帧，23.23%。 [回调](repeat-scroll.csv)、[时钟](repeat-clock.csv)、[PresentMon](repeat-present.csv)、[有效画面](repeat-display.csv)。
- [切换渲染路径记录](presentation-trials.csv)汇总程序哈希和各次计数。相同最终包显式设为 0 和 1 时分别得到 24.67% 和 23.31%。两者都未达标，无法认为 HWND 稳定领先。过程中分别试验了 GPUI 原始合成路径、[DXGI 垂直同步间隔](https://learn.microsoft.com/en-us/windows/win32/api/dxgi/nf-dxgi-idxgiswapchain-present)、限制队列深度和 GPUI 原生 HWND 交换链。后者在开发构建单次达到 81.74%，仍未达到 95%。最终只使用 GPUI 内置选项，未分叉渲染库。启动前可设 `GPUI_DISABLE_DIRECT_COMPOSITION=0` 对比。大幅波动仍需在固定前台可见性和显示驱动负载下排查，不以试验最高值验收。

## 大型仓库的完整状态读取

四个版本轮换，同一工作树和 Git 配置，每个进程执行相同的历史、完整状态和差异读取循环。仅统计完整状态段。每次核对 10,100 个变更，其中 100 个已跟踪文件修改，10,000 个未跟踪文件。各版[短批次](rotate-11.csv) 8 × 11 次，[长批次](rotate-30.csv) 4 × 30 次，按进程剔除首读后分别为 80 次和 116 次。

| 构建 | 短批全部 P95 | 短批预热 P50 / P95 | 长批全部 P95 | 长批预热 P50 / P95 |
| --- | ---: | ---: | ---: | ---: |
| 0.3.0 | 208.73 | 166.68 / 203.52 | 204.59 | 163.43 / 206.33 |
| 0.7.0 | 162.43 | 102.245 / 132.75 | 130.01 | 98.005 / 119.18 |
| 0.9.0 | 154.65 | 103.20 / 132.30 | 139.85 | 101.04 / 132.08 |
| 0.10.0 | 162.05 | 100.37 / 116.18 | 134.34 | 102.03 / 132.43 |

短批预热 P95 较 0.9.0 缩短 12.2%，计入首读则增加 4.8%。长批全部缩短 3.9%，预热却增加 0.35 ms，仍较 0.7.0 多 13.25 ms。两种批次均明显快于 0.3.0。不能认定所有负载下的退化已解决。新代码采用分批目录枚举、动态分配和指定路径的 Git 索引线程设置，具体边界见[读取架构](../../architecture/git.md)。同一进程相邻的历史读取也受缓存影响，差值不能全部归因于目录枚举。

[逐字段正确性验证](check-status.csv)另测 30 轮，全部等于 Git 直接全量查询。两者的 P95 为 130.39 / 187.27。基准固定先测 GitFlux，再测 Git，只用于结果对照。

## 无索引百万提交

[对照](rotate-history.csv)交替启动 0.9.0 和 0.10.0，各 30 个进程，每进程读取三次。以下计入前 100 条历史解析和图连线生成，不含打开窗口。

| 版本 | 首读 P50 / P95 | 随后两次 P50 / P95 | 全部 90 次 P95 |
| --- | ---: | ---: | ---: |
| 0.9.0 | 35.145 / 42.07 | 33.225 / 44.45 | 44.45 |
| 0.10.0 | 40.59 / 44.46 | 1.96 / 2.41 | 43.43 |

重复读取 P95 缩短 94.6%。首次读取需在 Git 查询前后核对引用内容，P95 增加 2.39 ms。未写入 commit-graph，也未把缓存命中当首读。12 秒有效期只覆盖精确相同、未改变的查询。筛选、翻页、强制刷新及缓存失效仍回到 Git。分别用[有索引](check-million.csv)与[无索引](check-million-unindexed.csv)样本切换第一父提交规则，每组 30 次，整页字段均与 Git 相同。

## 其他回归证据

- 单进程 30 轮的[日常仓库](daily.csv)差异读取 P95 为 43.36。百万提交[有索引](million.csv)和[无索引](million-unindexed.csv)首批图 P95 为 2.95、3.07，均含大量缓存命中。[取消延迟](cancel-million.csv) P95 为 20.673。[平面和树形列表](browse.csv) P95 为 0.2067 和 2.3828。
- [模拟资源导入](assets.csv)连续增加三批文件，6,003 项变更时刷新 85.50 ms。三轮中最大 UI 探针间隔 34.07 ms。[事件](asset-events.csv)与[30 轮 Git 字段比对](asset-check.csv)一并保留。
- 解压后分别启动[合并](startup-merge.csv)和[变基](startup-rebase.csv)恢复、[历史跳转](history-startup-jump.csv)与[提交比较](history-startup-compare.csv)。[外部抓取后](fetch.csv)选中 SHA 与行位置保持。另有[带索引](history-startup-million.csv)和[无索引](history-startup-million-unindexed.csv)的单次事件及[主进程观测](history-memory.csv)。
- [同机对照](reference-window.csv)使用相同 DialogTest 路径，交替启动两款程序各三次，记录从创建进程前到可见主窗口首次响应 WM_NULL 的时间。GitFlux 客户区为 1200 × 800，参照应用重开后为 1206 至 1208 × 800。中位数分别为 231.47 和 2989.34 ms。各自使用隔离配置和不同启动参数，仅作窗口观察。未用这三次替代日常仓库 30 次测试，未对参照应用的状态就绪、差异和滚动做等价插桩。

## 复测

在仓库根目录使用 PowerShell 7 和已生成的测试仓库。确认目录只含测试数据，刷新脚本会改写再还原生成的 100 个文件。PresentMon 路径按本机安装情况指定。各程序的输出目录在 target 下。

```powershell
./tools/verify.ps1 -Offline
./packaging/windows/portable.ps1 -Offline
./tools/check-recovery.ps1
$exe = 'dist/GitFlux/GitFlux.exe'
./tools/measure-acceptance.ps1 -Executable $exe -PresentMon $presentMon -Rounds 30
./tools/summarize-scroll.ps1 -Directory $outputDirectory
./tools/measure-refresh.ps1 -Executable $exe -FilesView -Rounds 30
./tools/check-layout.ps1 -Executable $exe
./tools/check-filters.ps1 -Executable $exe
./tools/compare-status.ps1 -Baseline030 $v030 -Baseline070 $v070 -Previous $v090 -SecondLabel 090 -CandidateLabel 0100 -Rounds 8 -WarmReads 10
./tools/compare-status.ps1 -Baseline030 $v030 -Baseline070 $v070 -Previous $v090 -SecondLabel 090 -CandidateLabel 0100 -Rounds 4 -WarmReads 29
./tools/compare-history.ps1 -Previous $v090
./target/release/gitflux-bench.exe check-history target/examples/million-unindexed 30
./target/release/gitflux-bench.exe check-status target/examples/large 30
```

四版基准程序 SHA-256。旧版为本机留存的可执行文件，项目目前没有用来重建旧版的提交记录。

| 版本 | SHA-256 |
| --- | --- |
| 0.3.0 | `A10FD63C341D8E342B6FF84790E45FCBA6A31AD6CD361FD668E7DC6F67AC424A` |
| 0.7.0 | `877CDAE25BF62DD478F1DB78115ED28E0431F4E38BBD0497B4FBC797447F6405` |
| 0.9.0 | `498A57CE8F90F70EE56E3ED73539539E6E27FB80B45DC34A13C83EB936E1CC39` |
| 0.10.0 | `15310A6032FFEE8781A725995EDB9337540C112DF30A6EE94FECACDF854C9709` |
