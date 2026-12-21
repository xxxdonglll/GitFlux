<div align="center">

<img src="apps/desktop/assets/gitflux-128.png" width="68" height="68" alt="GitFlux 闪电图标">

# GitFlux

**面向大型仓库的 Windows Git 客户端**

追溯一行代码的来历，按行暂存修改，并排对照合并冲突。

[![下载安装版 EXE](docs/showcase/download-setup.svg)][setup] [![下载便携版 ZIP](docs/showcase/download-portable.svg)][portable]

Windows x64 · 简体中文 · [v0.18.1 发布说明][release] · [安装与更新](#安装与更新) · [操作指南](docs/guide.md) · [MIT](LICENSE)

</div>

![GitFlux v0.18.1 的历史记录。左侧列出本地分支，上方显示提交图，选中的提交在下方展开 src/config.rs 的逐行差异。](docs/showcase/history.png)

## 浏览仓库与历史

- **切换仓库**　左键点击左上角的仓库名，或按 <kbd>Ctrl</kbd> + <kbd>Tab</kbd>。右键可添加仓库、管理书签或关闭仓库。
- **切换分支**　点击工具栏的分支名，选择一个本地分支。只想查看另一条分支的历史时，单击侧栏中的分支即可。
- **跳到提交**　按 <kbd>Ctrl</kbd> + <kbd>G</kbd>，输入提交 ID 或至少 4 位的唯一前缀，按回车。查看列表外的提交后，点「返回原列表」恢复原来的位置。跳转不会切换分支。
- **追溯代码**　按 <kbd>Ctrl</kbd> + <kbd>F</kbd> 搜索提交、作者或文件。选中文件后点「按行审阅」，再点一行跳到来源提交。

## 只提交这次需要的改动

下图中，`config.rs` 同时改了构建号和搜索逻辑。要把两项改动分开提交，先在上栏取消暂存无关文件，再从右侧行号处拖选搜索逻辑对应的红绿行，点击「暂存行」。构建号的修改会留在下栏。

![文件状态页。已暂存和未暂存文件分列上下两栏，config.rs 的右键菜单高亮「打开文件位置」，右侧显示代码差异。](docs/showcase/files.png)

- **定位文件**　右键单个文件，选「打开文件位置」即可在资源管理器中选中它。多行高亮或文件已删除时隐藏此项。
- **批量暂存**　在列表下栏勾选文件，再点「暂存」。切换到文件树后，勾选文件或目录会立即暂存。
- **复核并提交**　检查上栏的全部文件，填写提交说明，按 <kbd>Ctrl</kbd> + <kbd>Enter</kbd> 提交。切换仓库时会保留本次运行中的草稿。

[练习第一次提交](docs/guide.md#第一次提交) · [批量勾选、丢弃与删除](docs/guide.md#右键处理未提交文件) · [撤销与整理本地提交](docs/guide.md#撤销与整理本地提交)

<details>
<summary><strong>合并冲突</strong>　左右对照当前分支与合入分支</summary>

选中冲突文件后，对照两边的修改。点「查看工作区」检查手动编辑的结果。若要保留双方的部分改动，可以使用外部合并工具。选择「采用…」并确认会覆盖整个文件。

![两个分支将搜索结果上限分别改为 80 和 200，GitFlux 并排标出两处修改。](docs/showcase/conflict.png)

</details>

<details>
<summary><strong>外观与差异</strong>　切换主题，为不同仓库选择差异布局</summary>

在左下角打开「设置 → 外观与差异」。主题支持浅色、深色和跟随系统。字体、字号、统一或并排差异以及默认页面均可按仓库设置。

![外观与差异设置，当前使用深色主题、统一差异和历史记录默认页。](docs/showcase/settings.png)

</details>

## AI 提交说明与冲突处理

在「设置 → AI」中选择 **ChatGPT 订阅**或 **DeepSeek API Key**。使用 ChatGPT 时，点击「使用 ChatGPT 继续」并在浏览器中授权，再选择模型和思考强度。日常 Git 操作无需配置 AI。

- **起草提交说明**　暂存后点击「AI 生成说明」。GitFlux 只发送拟提交的差异，生成的草稿由你复核和提交。
- **处理拉取冲突**　「AI 自动解决」可以处理分支整合和恢复本地改动时的文本冲突。需要运行项目验证程序时，在「仓库与同步」中单独授权。推送前请检查结果并运行测试。

> 自动解决冲突会向所选服务商发送完整冲突文件、三方版本和按需检索的关联代码，可能包含未提交的修改，也可能产生费用。使用前请确认项目允许发送这些内容。[查看数据范围与恢复方法](docs/guide.md#使用-ai-助手)

## 大型仓库性能

GitFlux 使用 Rust 和 GPUI 构建。历史记录按页加载，提交图只绘制可见部分。暂存、提交、合并和同步由本机 Git 执行，沿用现有的 SSH、凭据助手和签名配置。

以下为 **v0.15.0** 在本地合成仓库上的历史测试，每项采样 30 次，表中列出第 95 百分位耗时。

| 测试场景 | P95 |
| --- | ---: |
| 百万次提交，无提交图索引，显示前 100 条记录和连线 | 391 ms |
| 20 万个跟踪文件和 1 万个未跟踪文件，读取完整状态 | 521 ms |
| 预热后保存 100 个文件，刷新至 10,100 项 | 107 ms |
| 选中新增 1,000 行的文本文件，显示首屏差异 | 42 ms |

七项测试中六项达到当时的目标。历史图连续滚动未达到 60 FPS，仍需在窗口持续位于前台时复测。

[完整报告与原始数据](docs/performance/v0150/README.md) · [Git 引擎设计](docs/architecture/git.md) · [模块架构](docs/architecture/README.md)

## 安装与更新

需要 Windows x64 和 [Git for Windows](https://git-scm.com/download/win)。如未自动找到 Git，可在「设置 → Git 与身份」指定 `git.exe`。使用 Git LFS 的项目还需在本机配置 Git LFS。

| 发行包 | 启动方式 |
| --- | --- |
| [安装版 · EXE][setup] | 按向导为当前用户安装，从开始菜单启动。再次运行可覆盖安装或修复同一版本。 |
| [便携版 · ZIP][portable] | 完整解压到可写目录，运行顶层 `GitFlux.exe`。请保留同目录的 `current` 和 `versions`。 |

安装包暂未使用受信任的 Windows 发布者证书。可用 [SHA256SUMS.txt][sums] 核对下载文件。应用内更新还会验证 Ed25519 签名。

<details>
<summary><strong>软件更新</strong>　查看当前版本、检查更新或迁移旧版</summary>

从 v0.14.4 起，正式版启动时会检查更新。也可按 <kbd>Ctrl</kbd> + <kbd>,</kbd> 打开「设置 → 软件更新」。选择「立即更新」后，GitFlux 会下载并校验更新包，等待 Git 任务结束，再安装并重启。

![GitFlux v0.18.1 便携版的软件更新页，显示 Windows x64、已是最新稳定版和检查更新按钮。](docs/showcase/software-update.png)

使用 v0.14.3 或更早的预览版时，请先保存提交草稿并关闭旧版，再安装新版或解压到新目录。

</details>

> **卸载前请留意**　安装版和便携版默认共用个人配置。卸载向导默认清理配置和本机 AI 凭据，如需保留请取消勾选。仓库与未提交的修改会保留。[查看卸载说明](packaging/windows/START.md#卸载与数据清理)

## 从源码构建

安装 Rust stable MSVC、Visual Studio C++ 构建工具、Windows SDK 和 Git for Windows，在 PowerShell 7 中运行以下命令。

```powershell
git clone https://github.com/xxxdonglll/GitFlux.git
cd GitFlux
cargo run --release --locked -p gitflux
```

运行 `./tools/verify.ps1` 检查格式、执行 Clippy、测试和发布构建。源码直接运行时不会自动替换本地开发程序。打开仓库可能触发本机钩子、过滤器和凭据助手，可先用[独立示例仓库](docs/guide.md)练习。

[开发手册](docs/README.md) · [扩展示例](docs/extensions/README.md) · [自动更新](docs/architecture/auto-update.md) · [发布检查](docs/release/README.md) · [反馈问题](https://github.com/xxxdonglll/GitFlux/issues)

反馈时请附上复现步骤、Windows 版本、Git 版本和应用版本，并移除私有地址、文件内容与凭据。

GitFlux 自有代码使用 [MIT 许可证](LICENSE)。依赖和第三方素材保留各自的许可，发行包中的 `THIRD-PARTY.txt` 提供依赖声明及源码链接。

[setup]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.1/GitFlux-0.18.1-win-x64-Setup.exe
[portable]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.1/GitFlux-0.18.1-win-x64-Portable.zip
[release]: https://github.com/xxxdonglll/GitFlux/releases/tag/v0.18.1
[sums]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.1/SHA256SUMS.txt
