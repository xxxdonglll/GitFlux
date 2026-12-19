# GitFlux 0.13.1 主题与桌面性能

2026-12-19。Windows 11 x64，Ryzen 5 5600X，32 GB，RX 6900 XT，NVMe，3440 × 1440、165 Hz。六项目标通过，前台滚动待复测。使用[便携包](../../release/README.md)解压的程序、生成的 Git 仓库和隔离配置。保留系统缓存。下表按最近秩统计 30 轮，时间单位为毫秒。计时方式沿用[上一版](../v0130/README.md)。

## 默认深色主题的延迟

| 场景 | 目标 | P50 | P95 | 核对 |
| --- | --- | --- | --- | --- |
| 日常仓库启动，1 万提交、1 万文件 | ≤ 500 | 246.69 | 300.45 | [启动](launch.csv)至窗口可响应与下一帧较晚者。状态和历史行 P95 分别为 390.58 和 352.29 |
| 选择 100 KB 以内的文本 | ≤ 80 | 42.37 | 49.45 | [30 次选择](diff.csv)，每次核对新增 1,000 行，记录[差异下一帧](diff-events.csv) |
| 预热后保存 100 个文件 | ≤ 300 | 91.15 | 107.21 | [30 轮](refresh.csv)，从最后一次保存到[下一帧](refresh-events.csv)恢复 10,100 个改动 |
| 20 万跟踪、1 万未跟踪文件全量状态 | ≤ 2,000 | 437.64 | 515.75 | [30 次启动](launch.csv)，完整状态含 100 个修改和 1 万未跟踪项。列表下一帧 P95 为 528.39 |
| 百万提交前 100 行和图谱 | ≤ 1,000 | 296.63 / 299.39 | 345.84 / 376.60 | [有索引 / 无索引](launch.csv)各启动 30 次 |

## 大型仓库进程树私有工作集

| 主题 | 峰值，目标 ≤ 512 MiB | 浏览历史和文件各 30 次 | 切换后显存快照 |
| --- | --- | --- | --- |
| 深色 | [131.62 MiB](dark/memory.csv)，492 次采样 | [首次 48.92、末次 48.49 MiB](dark/switches.csv) | [专用约 30.77 MiB](dark/gpu.csv) |
| 浅色 | [131.70 MiB](light/memory.csv)，496 次采样 | [首次 48.61、末次 48.51 MiB](light/switches.csv) | [专用约 30.77 MiB](light/gpu.csv) |

每次往返均等待列表与差异的下一帧。峰值包含启动和 Git 子进程，显存另计。不同轮次的负载和系统缓存可能不同。

## 百万提交前台滚动

30 秒至少显示 1,800 帧，帧间隔 P95 ≤ 33.3 毫秒，最长间隔含首尾 < 100 毫秒。只有全程处于前台、无遮挡且采样完整时才计入验收。

四轮均收到窗口激活错误 `failed to activate captured window`。每轮的 59 次采样均无遮挡，但前台条件未满足，[全部排除](excluded.csv)。本版不能据此确认 60 FPS 目标，也不能将结果与 0.13.0 的前台数据直接对比。

| 主题 | 首轮前台采样 | 复测前台采样 | 复测记录，仅供排查 |
| --- | --- | --- | --- |
| 深色 | [13/59](dark/composition-1.csv) | [0/59](dark/composition-2.csv) | [判定](dark/frames.csv)、[显示帧](dark/display.csv)、[PresentMon](dark/present.csv) |
| 浅色 | [0/59](light/composition-1.csv) | [0/59](light/composition-2.csv) | [判定](light/frames.csv)、[显示帧](light/display.csv)、[PresentMon](light/present.csv) |

## 复测方法

准备项目的 `target/examples` 样本并生成便携包。用 PowerShell 7 逐个执行。滚动前让测试窗口获得焦点，并在全程保持前台无遮挡。脚本在独立目录生成数据，复核 `frames.csv` 中的 `eligible` 和 `pass`。

```powershell
$exe = 'dist/GitFlux/GitFlux.exe'
./tools/measure-acceptance.ps1 -Executable $exe -Test latency -Rounds 30
./tools/measure-acceptance.ps1 -Executable $exe -Test diff
./tools/measure-refresh.ps1 -Executable $exe -FilesView -Rounds 30
$pm = 'C:\Program Files\AMD\CNext\CNext\PresentMon-x64.exe'
foreach ($mode in 'dark', 'light') {
    ./tools/measure-acceptance.ps1 -Executable $exe -Test memory -RepeatViews -Rounds 30 -Theme $mode
    $dir = (./tools/measure-acceptance.ps1 -Executable $exe -Test scroll -PresentMon $pm -Theme $mode)[-1]
    ./tools/summarize-scroll.ps1 -Directory $dir
}
```
