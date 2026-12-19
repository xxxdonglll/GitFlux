# GitFlux 0.14.0 文件状态性能复测

2026-12-19，Windows 11 x64，Ryzen 5 5600X，32 GB，RX 6900 XT，NVMe。使用[解压的便携程序](../../release/README.md)和项目生成的测试仓库。延迟各测 30 轮，按升序第 15 项和第 29 项取 P50、P95，单位为毫秒。本轮复测文件状态改动涉及的路径。

| 场景 | P50 | P95 | 测量范围 |
| --- | ---: | ---: | --- |
| [10,100 个文件的平面列表](browse.csv) | 0.531 | 0.735 | 从已读取的状态生成默认列表 |
| [筛选及构建 10,000 项文件树](browse.csv) | 1.602 | 2.296 | 按 `resource_` 筛选、按名称排序和构建目录。逐项核对路径 |
| [大仓库预热后修改 100 个文件](refresh.csv) | 103.38 | 116.68 | 最后一次写入到显示 10,100 项的[列表下一帧](refresh-events.csv)，目标 ≤ 300 |
| [选择约 100 KB 的文本差异](diff.csv) | 47.81 | 48.80 | 从文件选择到[差异下一帧](diff-events.csv)，每次核对 1,000 行新增内容，目标 ≤ 80 |

前两项只计内存中的列表构建，不含 Git 查询与绘制。后两项使用 GPUI 记录的下一帧回调。20 万个跟踪文件和 1 万个未跟踪文件的样本保留系统缓存。上版刷新与差异 P95 分别为 [107.21 和 49.45 毫秒](../v0131/README.md)。本轮刷新耗时较高，仍在目标内，两次独立测量不能排除后台负载差异。

[进程树私有工作集](memory.csv)共 493 次采样，峰值 131.20 MiB，目标 ≤ 512 MiB。[历史与文件状态往返 30 轮](switches.csv)，首次和末次切换后分别为 49.89 和 49.58 MiB。[显存快照](gpu.csv)单独记录。未重新测量启动、首次完整状态、百万提交历史和前台滚动。

## 复测

先生成 `target/examples` 中的项目标准样本，并确认解压程序与工作区的 Release 文件哈希一致。使用 PowerShell 7、100% 桌面缩放，依次运行以下命令。

```powershell
$exe = 'dist/GitFlux/GitFlux.exe'
./target/release/gitflux-bench.exe browse target/examples/large 30
./tools/measure-acceptance.ps1 -Executable $exe -Test diff
./tools/measure-refresh.ps1 -Executable $exe -Rounds 30 -FilesView
./tools/measure-acceptance.ps1 -Executable $exe -Test memory -Rounds 30 -RepeatViews
```
