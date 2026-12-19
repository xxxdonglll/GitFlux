# GitFlux 0.9.0 性能复测

2026-12-19，Windows 11 x64、Ryzen 5 5600X、32 GB、NVMe，Rust 1.100.1 Release、Git for Windows 2.54.0 和 Git LFS 3.7.1。使用本机合成样本，不清空操作系统缓存。时间均为毫秒。P50 为中位数，P95 为升序第 ⌈0.95 × 样本数⌉ 项。

## 20 万个跟踪文件的完整状态

[三版轮换 270 次](rotate-30.csv)。每版启动三个新进程，每个进程连续执行 30 轮历史、状态和差异查询，每批轮换三个版本的顺序。下表只计完整状态部分，含 100 个修改和 10,000 个未跟踪文件，每次都核对 10,100 项。预热列剔除三个进程各自首次读取。

| 版本 | 90 次 P50 | 90 次 P95 | 最大值 | 87 次预热 P95 | 3 次首读 |
| --- | ---: | ---: | ---: | ---: | --- |
| 0.3.0 | 179.205 | 207.07 | 305.90 | 207.07 | 170.90、177.01、185.24 |
| 0.7.0 | 110.510 | 145.64 | 184.59 | 139.80 | 184.59、158.65、176.63 |
| 0.9.0 | 104.925 | 124.70 | 207.75 | 119.65 | 166.73、207.75、154.85 |

本组 P95 比同机 0.7.0 低 14.4%，比 0.3.0 低 39.8%。0.9.0 最慢一次是首读，耗时高于 0.7.0 的最大值。本轮沿用 0.7.0 的 Windows 完整扫描，主要改动集中在大文件预览、工具和任务调度。运行环境的波动也会影响结果，不能把本组差值全部归因于代码优化。

[增加重启次数的 297 次轮换](rotate-11.csv)每批连续读取 11 次，每个版本启动 9 个进程。首读占比从 3.3% 增至 9.1%。

| 版本 | 99 次 P50 | 99 次 P95 | 90 次预热 P50 | 90 次预热 P95 | 预热最大值 |
| --- | ---: | ---: | ---: | ---: | ---: |
| 0.3.0 | 177.35 | 216.39 | 178.17 | 216.39 | 249.23 |
| 0.7.0 | 114.79 | 178.07 | 113.845 | 140.68 | 160.74 |
| 0.9.0 | 116.72 | 176.70 | 114.14 | 150.79 | 241.13 |

短批次中，0.9.0 完整状态 P95 比 0.7.0 低 0.8%，预热 P95 却高 7.2%。两组完整状态都快于同机 0.3.0。相对 0.7.0 的提升在不同负载下并不稳定，预热长尾仍需优化。

[逐字段对照](check-status.csv)每轮先调用 GitFlux，再调用不限制路径的 Git 状态查询。30 轮结果完全一致。两者 P95 分别为 184.57 和 205.61。固定顺序的对照主要验证正确性，不能与三版轮换直接合并。

## 模拟 Unity 导入和 LFS

[导入脚本](../../../tools/measure-assets.ps1)新建临时空仓库，使用独立设置以 960 × 650 窗口打开文件状态页。每批写入 1,000 对 .asset 与 .meta 文件，再计入同批的一个 64 MiB 定长文件。首次写入前后记录界面线程回调。每批结束后等待下一帧文件数正确，核对 Git 结果。见[批次数据](assets.csv)及[事件流](assets-events.csv)。

| 累计文件 | 本批写入 | 末次写入到列表下一帧 | 前台回调间隔 P95 | 最长间隔 |
| ---: | ---: | ---: | ---: | ---: |
| 2,001 | 1,428.87 | 78.34 | 32.063 | 32.414 |
| 4,002 | 1,330.87 | 71.35 | 32.306 | 34.197 |
| 6,003 | 1,251.31 | 68.95 | 33.745 | 36.510 |

[写入后 30 次完整状态对照](asset-check.csv)逐字段一致，GitFlux P95 为 56.57。仅同时设置 `GITFLUX_HOME`、`GITFLUX_TIMINGS` 和 `GITFLUX_UI_PROBE` 时采集前台回调，定时器请求间隔为 16 毫秒，实际值包括系统调度和计时器误差。数据可检查是否发生长时间停顿。尚未启动 Unity 编辑器、运行中文输入法或测量输入到呈现的延迟。

[工作流测试](../../../crates/repo-session/tests/workflows.rs)在临时裸仓库发布 2,400,000 字节资源，只克隆指针，通过 GitFlux 拉取并逐字节比对。追加 2,500,001 字节版本后再次推送并快进拉取。缺失对象和取消均保留原指针。测试要求本机安装 Git LFS，运行前先检查版本。另用 [64 MiB 文件](../../../crates/repo-session/tests/options.rs)验证只返回元数据摘要。未测公网传输带宽。

## 桌面端回归

- [30 轮文件刷新](files.csv)每轮还原再改写 100 个文件，末次保存到正确列表下一帧的 P50 为 118.015，P95 为 131.18，最大 147.88，达到 300 毫秒的本机目标。[事件明细](files-events.csv)有 61 个正确列表帧，暂存数均为 0，未暂存数按预期在 10,100 和 10,000 间切换。启动到第一份完整状态为 488.37。
- 百万提交历史从 main 到列表下一帧，[有 commit-graph](startup-million.csv)为 538.10，[无 commit-graph](startup-million-unindexed.csv)为 468.86。[跳转](startup-jump.csv)和[双提交比较](startup-compare.csv)至差异模型就绪分别为 467.99 和 538.83。各为单次启动观察，未作 P95 验收。
- [外部获取](fetch.csv)后保持原提交和纵坐标，容差小于 1 个逻辑像素。分别验证了[合并](startup-merge.csv)和[变基](startup-rebase.csv)冲突恢复。
- 复测[旧配置](options-legacy.csv)、[未信任](options-denied.csv)与[受信任](options-allowed.csv)启动。使用独立配置和本地临时远端。[验证脚本](../../../tools/check-options.ps1)检查跟踪引用和本地 HEAD，计时文件只含窗口事件。
- [内存短采样](memory.csv)持续约 1.4 秒，四次主进程工作集峰值最大 79.08 MiB，采样私有字节最大 55.82 MiB。进程树私有工作集、显存、165 Hz 持续滚动和多 DPI 呈现留待 M11。

## 引擎其他样本

各 30 轮。首批历史包含 100 次提交和连线，差异不含界面呈现。无命中查询启动信号发出 40 毫秒后请求取消，计到读取线程退出。

| 场景 | P50 | P95 | 最大值 |
| --- | ---: | ---: | ---: |
| [日常仓库约 97 KB 文本差异](daily.csv) | 38.22 | 57.64 | 61.16 |
| [百万提交，有 commit-graph](million.csv) | 37.35 | 45.55 | 45.6 |
| [百万提交，无 commit-graph](million-unindexed.csv) | 35.765 | 45.73 | 57.79 |
| [取消百万提交搜索](cancel-million.csv) | 7.54 | 21.945 | 22.87 |
| [10,100 项平面列表](browse.csv) | 0.1614 | 0.8268 | 0.9937 |
| [筛选并生成树状列表](browse.csv) | 1.9839 | 3.4071 | 5.5105 |

相较[上次报告](../v070/README.md)，日常差异、百万提交首批图与列表构建 P95 均有上升。为排查机器负载影响，又执行 6 组相邻版本交替测试，奇数组先运行 0.7.0，偶数组先运行 0.9.0。每组每版启动一个进程执行 5 次，共 30 次。两版使用同样的 `measure` 和 `browse` 命令，结果如下。

| 场景 | 0.7.0 P95 | 0.9.0 P95 |
| --- | ---: | ---: |
| [日常文本差异](pair-daily.csv) | 36.84 | 37.18 |
| [百万提交，有 commit-graph](pair-million.csv) | 38.77 | 38.70 |
| [百万提交，无 commit-graph](pair-million-unindexed.csv) | 36.84 | 43.29 |
| [平面列表](pair-browse.csv) | 0.2449 | 0.1672 |
| [筛选和树状列表](pair-browse.csv) | 2.0537 | 2.0684 |

本组日常差异、有索引历史和树状列表的 P95 差异均小于 1%。无索引历史慢 6.45 毫秒，约 17.5%，列为下一轮回归项目。

## 复验入口

PowerShell 7，项目根目录。先生成[标准仓库](../README.md)，并准备旧版测量程序 `$old030` 和 `$old070`。

```powershell
./tools/verify.ps1 -Offline
./packaging/windows/portable.ps1 -Offline
./tools/check-recovery.ps1
$exe = '.\dist\GitFlux\GitFlux.exe'
./tools/check-options.ps1 -Executable $exe
./tools/measure-assets.ps1 -Executable $exe
./tools/check-history-fetch.ps1 -Executable $exe
./tools/measure-history.ps1 -Executable $exe
./tools/measure-refresh.ps1 -FilesView -Rounds 30 -Executable $exe
./tools/compare-status.ps1 -Baseline030 $old030 -Previous $old070 -SecondLabel 070 -CandidateLabel 090 -Rounds 3 -WarmReads 29
./tools/compare-status.ps1 -Baseline030 $old030 -Previous $old070 -SecondLabel 070 -CandidateLabel 090 -Rounds 9 -WarmReads 10
./target/release/gitflux-bench.exe check-status target/examples/large 30
./target/release/gitflux-bench.exe measure target/examples/daily 30
./target/release/gitflux-bench.exe measure target/examples/million 30
./target/release/gitflux-bench.exe measure target/examples/million-unindexed 30
./target/release/gitflux-bench.exe cancel target/examples/million 30
./target/release/gitflux-bench.exe browse target/examples/large 30
```

| 测量程序 | SHA-256 |
| --- | --- |
| 0.3.0 本机旧构建 | `A10FD63C341D8E342B6FF84790E45FCBA6A31AD6CD361FD668E7DC6F67AC424A` |
| 0.7.0 上一版工作区构建 | `877CDAE25BF62DD478F1DB78115ED28E0431F4E38BBD0497B4FBC797447F6405` |
| 0.9.0 当前工作区构建 | `498A57CE8F90F70EE56E3ED73539539E6E27FB80B45DC34A13C83EB936E1CC39` |

0.3.0 取自本机 Cargo 缓存，沿用前次报告的构建，缺少可核对的源码提交 ID。桌面程序和 ZIP 校验值见[发布记录](../../release/README.md)。
