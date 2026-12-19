# GitFlux 0.14.1 双栏文件列表性能

2026-12-19，Windows 11 x64，Release 构建。测试使用 GitFlux 生成的大型仓库，包含 20 万个跟踪文件，其中 100 个有修改，另有 1 万个未跟踪文件。每项 30 轮，按升序第 15 和第 29 项报告 P50、P95。单位为毫秒。

## 已读取状态上的操作

[列表基准原始数据](browse.csv)由 [gitflux-bench](../../../tools/bench/src/main.rs) 记录。每轮比较全选后的批量路径与真实未暂存变更，并核对文件树的 10,000 个匹配路径及顺序。

| 场景 | P50 | P95 |
| --- | ---: | ---: |
| 建立双栏列表，10,100 项均在下栏 | 0.330 | 0.442 |
| 筛选并按名称构建文件树，10,000 项 | 1.244 | 1.865 |
| 全选 10,100 项 | 0.778 | 1.059 |
| 全选后搜索 `resource_`，保留 100 项额外勾选 | 0.439 | 0.620 |
| 收集 10,100 个文件的批量暂存参数 | 0.906 | 1.425 |

以上计时只覆盖内存中的操作，不含 Git 查询、写入索引、输入合并等待或窗口绘制。全选按当前行数预留空间。文件树按名称排序时，同目录内直接比较完整路径，省去重复查找分隔符。

## Windows 桌面操作

使用[已验证的便携程序](../../release/README.md)解压副本，按 100% 缩放运行。两项都采用 GPUI 的下一帧回调作为终点。

| 场景 | P50 | P95 | 目标 |
| --- | ---: | ---: | ---: |
| [预热后写入 100 个文件](refresh.csv)至显示 10,100 项的[下一帧](refresh-events.csv) | 105.12 | 118.68 | ≤ 300 |
| [选中约 100 KB 文本差异](diff.csv)至[下一帧](diff-events.csv)，核对 1,000 行新增 | 47.76 | 48.81 | ≤ 80 |

[0.14.0 记录](../v0140/README.md)中列表和文件树构建的 P95 分别为 0.735 和 2.296 毫秒。本次这两项耗时较低。刷新和差异预览分别比上次高 2.00 和 0.01 毫秒。两次独立测量会受缓存和后台负载影响。本轮只复测本次改动涉及的场景。

## 复测命令

在项目根目录使用 PowerShell 7。先构建工作区和便携包，确认 `target/examples/large` 是基准工具生成的测试仓库。

```powershell
$exe = 'dist/GitFlux/GitFlux.exe'
./target/release/gitflux-bench.exe browse target/examples/large 30
./tools/measure-refresh.ps1 -Executable $exe -Rounds 30 -FilesView
./tools/measure-acceptance.ps1 -Executable $exe -Test diff
```
