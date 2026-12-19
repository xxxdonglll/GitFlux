# GitFlux 0.13.0 七项性能验收

2026-12-19，本机七项通过。Windows 11 x64，Ryzen 5 5600X，32 GB，RX 6900 XT，NVMe，3440 × 1440、165 Hz。使用[解压的 Release 预览包](../../release/README.md)和生成的 Git 仓库，保留系统文件缓存。各时间单位为毫秒，分位数取升序第 ⌈N × 分位数⌉ 项。旧版报告按当时的标准保留。

## 桌面端

| 场景 | 目标 | 实测 | 证据 |
| --- | --- | --- | --- |
| 日常仓库启动，1 万提交、1 万文件 | ≤ 500 | P50 262.72，P95 313.62 | [进程启动到窗口响应和下一帧](launch.csv)，仓库状态和历史行 P95 分别为 433.85、389.95 |
| 选择 100 KB 以内的文本 | ≤ 80 | P50 48.43，P95 54.00 | [30 次选择](diff.csv)，每次核对新增的 1,000 行后记录[差异下一帧](diff-events.csv) |
| 大型仓库预热后保存 100 个文件 | ≤ 300 | P50 96.52，P95 125.29 | [30 轮](refresh.csv)，从最后一次保存到[文件列表下一帧](refresh-events.csv)恢复 10,100 项 |
| 首次打开 20 万跟踪、1 万未跟踪文件 | ≤ 2,000 | P50 449.63，P95 520.24 | [30 个进程](launch.csv)，完整状态含 100 个修改和 1 万未跟踪项。列表下一帧 P95 528.40 |
| 百万提交历史前 100 条和图谱 | ≤ 1,000 | 有索引 P50 323.88、P95 361.67，无索引 P50 319.89、P95 383.17 | [各 30 个进程](launch.csv)，从启动到历史行下一帧 |
| 前台持续滚动 30 秒 | 平均 ≥ 60 FPS，无明显卡顿 | 132.97 FPS，帧间隔 P95 12.124，最长 36.283 | [显示记录](frames.csv)，全部 59 次窗口采样均在前台且无遮挡 |
| 大型仓库历史与文本差异 | 进程树私有工作集 ≤ 512 MiB | 峰值 131.87 MiB | [499 次采样](memory.csv)，含启动和 [30 轮页面往返](switches.csv)。进程树同时最多 4 个进程 |

日常启动用进程创建时间到窗口能响应消息与 GPUI 下一帧两者中较晚的时刻。列表、差异和历史取应用的下一帧回调，只有滚动采用系统实际显示时间。系统缓存、后台负载、显示器与驱动会影响复测结果。

## 滚动与停顿

[滚动轨迹](scroll.csv)在百万提交历史内以每秒 1,050 像素往返移动。每 5 秒的移动范围都达到 2,200 像素。使用 [QPC 时钟](clock.csv)对齐单一进程、单一交换链的 [PresentMon 记录](present.csv)。取开始后 30 秒内真正[显示的新画面](display.csv)，以 3,989 除以 30 得平均 FPS。应用的 4,951 次回调仅作诊断。

- [窗口采样](composition.csv)间隔最大 526 毫秒。记录前台窗口、九点遮挡、最小化、隐藏及刷新率。此前[两轮后台采集](excluded.csv)均无有效前台样本，未计入通过结果。
- 本轮将“无明显卡顿”具体化为帧间隔 P95 ≤ 33.3 毫秒、最长间隔 < 100 毫秒，最长间隔包含开始到首帧和尾帧到结束。检查还覆盖帧数不足、首尾停顿、中段卡顿和反复慢帧。独立重算结果一致，模拟单次失焦后该轮被排除。
- 165 Hz 用于记录测试条件。旧口径交付率为 80.59%，仅作对照。程序没有锁定帧率。[提交帧延迟](latency.csv)按提交起点分组，边界计数与按显示时间计算的帧数有差别。

## 稳定性与同机对照

[切换事件](memory-events.csv)覆盖历史、文件列表与普通文本差异。每次切换均等待列表和差异下一帧。第 1、30 轮回到文件页的私有工作集分别为 48.68、48.19 MiB。结束时[显存计数器](gpu.csv)约为专用 31.01 MiB、共享 2.59 MiB，未计入私有工作集。离散采样可能漏掉瞬时峰值，30 轮不能证明长期无泄漏。

| 引擎阶段 | 每版次数 | 0.12.0 P50 | 0.13.0 P50 | 0.12.0 P95 | 0.13.0 P95 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 大型仓库预热完整状态 | 290 | 80.50 | 80.22 | 103.27 | 101.27 |
| 大型仓库含进程首读 | 300 | 80.57 | 80.29 | 109.69 | 105.50 |
| 无索引百万提交首次读取 100 条并布局 | 30 | 9.02 | 8.53 | 11.97 | 10.57 |
| 同进程第 2、3 次读取历史并布局 | 60 | 1.80 | 1.78 | 2.55 | 2.52 |

- [状态轮换](paired-30.csv)每版 10 批，每批 30 次，所有 600 次均为 10,100 项。去除首读后最高值分别为 225.71 和 119.10。另做 [30 次内容检查](check-large.csv)，均与系统 Git 一致。
- [历史轮换](history-first.csv)每版 30 个新进程，各读取 3 次，计时从打开仓库后开始。[逐次内容检查](check-history.csv)交替普通模式和第一父提交模式，30 次均与 Git 一致。
- [Unity 风格导入](assets.csv)每批写入 1,000 对资源与元数据，第三批达 6,003 项，最后一批刷新 106.18 毫秒。[另核对 30 次状态](asset-check.csv)。
- 本版优化了历史行显示文字的重复构造，限制了缓存容量，仓库搜索也会等待组合输入确认。状态和历史读取内核沿用原算法。轮换结果没有显示这两项退化，单轮差异不足以归因到界面改动。本轮未对 Sourcetree 进行同机计时。

## 复测方法

使用已准备好的 `target/examples` 样本和 PowerShell 7。前台滚动时激活 GitFlux 窗口一次，保持无遮挡。脚本从采样自动识别刷新率，可用 `-Hz` 校验预期设备。输出目录由脚本打印。

```powershell
$exe = 'dist/GitFlux/GitFlux.exe'
./tools/measure-acceptance.ps1 -Executable $exe -Test latency -Rounds 30
./tools/measure-acceptance.ps1 -Executable $exe -Test diff
./tools/measure-refresh.ps1 -Executable $exe -FilesView -Rounds 30
./tools/measure-acceptance.ps1 -Executable $exe -Test memory -RepeatViews -Rounds 30
$pm = 'C:\Program Files\AMD\CNext\CNext\PresentMon-x64.exe'
$dir = (./tools/measure-acceptance.ps1 -Executable $exe -Test scroll -PresentMon $pm)[-1]
./tools/summarize-scroll.ps1 -Directory $dir
./tools/measure-assets.ps1 -Executable $exe -Rounds 3 -Pairs 1000
```

双版本对照使用 [compare-status.ps1](../../../tools/compare-status.ps1) 的 `-Rounds 10 -WarmReads 29` 和 [compare-history.ps1](../../../tools/compare-history.ps1) 的 `-Rounds 30`。两者均用 `-Previous` 指向保留的 0.12.0 Release 基准程序。
