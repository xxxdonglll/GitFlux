# Windows 预览版首轮测量

2026-12-19，本机 Windows 11 x64，Ryzen 5 5600X，32 GB，NVMe。Rust 1.100.1 release，Git for Windows 2.54.0。样本由 [gitflux-bench](../../../tools/bench/src/main.rs) 在本机离线生成。每组 30 轮连续查询，包含首轮，未清空系统文件缓存。按耗时升序取第 15 与第 29 项作为 P50 与 P95。每格以毫秒表示 P50 / P95。

| 样本与原始 CSV | Git 历史查询及前 100 条图布局 | 完整状态解析 | 首个工作区文件差异读取 |
| --- | ---: | ---: | ---: |
| [日常仓库](daily.csv)，1 万提交、1 万文件、97,233 字节文本 | 67.65 / 70.56 | 185.10 / 200.28 | 68.69 / 74.60 |
| [大型工作区](large.csv)，20 万跟踪文件、1 万未跟踪文件、100 个已修改 | 65.17 / 69.35¹ | 186.04 / 206.71 | 86.74 / 105.30 |
| [百万提交](million.csv)，无 commit-graph | 69.76 / 83.15 | 67.64 / 74.28 | 无改动 |
| [百万提交](million-index.csv)，有 commit-graph | 71.61 / 79.55 | 69.38 / 78.31 | 无改动 |

¹ 大型工作区样本只有两次提交。30 轮均返回 10,100 条工作区记录。历史耗时含 Git 进程启动、解析和图布局，排除仓库打开和 GPUI 渲染。状态耗时从发起查询到 Rust 收到完整结果，不含文件事件合并和重绘。差异耗时到收到补丁文本为止，不含 GPUI Kit 的解析和显示。

[更改前的原始记录](million-date-order.csv) 使用 `git log --date-order`，百万提交历史无索引时 P50 为 4,427.02 毫秒，P95 为 5,876.11 毫秒。当时有部分编译与测试并发，适合作诊断参考。预览版使用 Git 默认历史遍历，避免强制排序在首屏之前遍历全部历史。不同分支提交时间异常时与强制拓扑排序的次序可能不同，仍需专门校验。下一步应测量深分页的 `--skip` 成本和时钟偏移场景。

## 启动抽查

[便携包的单次启动记录](startup-daily.csv) 从进入 Rust `main` 开始。日常仓库中，GPUI 首次下一帧回调发生在 279.38 毫秒，仓库打开为 337.10 毫秒，历史布局就绪为 423.47 毫秒，首个提交的差异模型就绪为 587.96 毫秒，完整状态返回为 608.04 毫秒。该回调不等同于用户成功输入，单次记录也不能作为 P95。程序启用计时时会在各节点写入 CSV。

修复贮藏路径参数后，再次从最终 ZIP 解压运行。[最终构建的启动记录](startup-final.csv) 显示首次下一帧回调为 274.18 毫秒，仓库打开为 337.59 毫秒，历史布局就绪为 450.75 毫秒，状态返回为 623.63 毫秒，差异模型就绪为 626.45 毫秒。进程在检查时可响应。这两个样本用于启动回归抽查。

## 重现方法

每次生成都使用不存在的目录。大型工作区需要创建 21 万个文件，请预留磁盘空间。以下命令只为新建的测试仓库写入 commit-graph。

```powershell
cargo build -p gitflux-bench --release --locked
$bench = '.\target\release\gitflux-bench.exe'
$root = Join-Path '.\target' ('run-' + [guid]::NewGuid())
foreach ($name in 'daily','large','million') {
    & $bench $name "$root\$name"
    if ($LASTEXITCODE) { throw '生成失败' }
    & $bench measure "$root\$name" 30 > "$root\$name.csv"
}
git -C "$root\million" commit-graph write --reachable
& $bench measure "$root\million" 30 > "$root\million-index.csv"
$env:GITFLUX_HOME = (Resolve-Path $root).Path
$env:GITFLUX_TIMINGS = '1'
.\target\release\gitflux.exe "$root\daily"
```

应用本身不主动为用户仓库生成索引。完整验收还需重复启动、改动 100 个文件后观察列表、165 Hz 实际呈现、进程树峰值工作集和对照软件测试。详见[七项性能目标](../README.md)。
