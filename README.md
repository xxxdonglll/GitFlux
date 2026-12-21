<div align="center">

<img src="apps/desktop/assets/gitflux-128.png" width="64" height="64" alt="GitFlux 闪电 F 图标">

# GitFlux

**用 Rust 和 GPUI 构建的高性能 Git 桌面客户端，专为大型仓库优化**

Windows x64　·　简体中文　·　[v0.18.1](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.18.1)　·　[MIT](LICENSE)

[**下载安装版**](https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.1/GitFlux-0.18.1-win-x64-Setup.exe)　·　[**下载便携版**](https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.1/GitFlux-0.18.1-win-x64-Portable.zip)　·　[性能报告](docs/performance/v0150/README.md)　·　[操作指南](docs/guide.md)

</div>

## 性能实测 · P95

| 百万提交历史首屏 | 大型仓库完整状态 | 批量保存后刷新 | 文件差异首屏 |
| :---: | :---: | :---: | :---: |
| **391 ms** | **521 ms** | **107 ms** | **42 ms** |
| 无提交图索引，显示前 100 条提交及连线 | 20 万个跟踪文件和 1 万个未跟踪文件 | 预热后改动 100 个文件，列表更新至 10,100 项 | 选中新增 1,000 行的文本文件，显示首屏差异 |

在 1 万次提交、1 万个跟踪文件的日常仓库里，从启动桌面进程到窗口可操作用时 **309 ms**。单独测试大型仓库时，进程树私有工作集峰值为 **132 MiB**。

以上耗时取自 v0.15.0 本地 Release 构建在合成仓库上的 30 次采样，按第 95 百分位（P95）取值。测试时未绑定 AI，启动计时不含外层启动器和在线更新检查。七项指标中六项达标，历史图滚动未达 60 FPS，仍需在窗口持续处于前台时复测。

[复现步骤与全部七项结果](docs/performance/v0150/README.md) · [启动与历史原始数据](docs/performance/v0150/launch.csv) · [刷新](docs/performance/v0150/refresh.csv) · [差异](docs/performance/v0150/diff.csv) · [内存](docs/performance/v0150/memory.csv) · [v0.14.4 候选版实测](docs/performance/v0144/README.md)

## Rust 如何缩短等待时间

GitFlux 用 Rust 重写了工作区扫描、历史首屏读取和分支图绘制。打开一个有百万次提交的仓库时，你可以先看最近的改动，往下滚动时再加载更早的提交。

- **并行扫描工作区。** [Windows 扫描器](crates/git-read/src/windows_scan.rs)按目录分配任务，批量读取文件信息。刷新时复用经过核对的 Git 索引，每次重新检查磁盘上的文件，保留未跟踪文件。
- **按页读取提交。** 对符合条件的时间排序查询，[Rust 读取器](crates/git-read/src/packed_page.rs)直接读取 Git 对象，取够首页所需的提交就停止。遇到排序或引用有歧义时，交给本机 Git 处理。
- **按可见范围绘制。** [GPUI 历史列表](apps/desktop/src/views/log.rs)只为当前显示范围构建行，滚动接近页尾时请求下一页。[行文本缓存](apps/desktop/src/history_labels.rs)复用已格式化的日期、作者和提交标题。

暂存、提交、合并、变基和同步仍由本机 Git 执行，沿用你的 SSH、凭据助手和签名配置。详见 [Git 引擎设计](docs/architecture/git.md)。

![GitFlux 深色主题下的历史图、分支引用、提交详情与逐行差异](docs/showcase/history.png)

## 青墨界面

点击左上角的仓库名切换已打开的仓库，右键可管理书签、添加或关闭仓库。点击旁边的分支名切换本地分支。在「文件状态」中右键单个文件，选择「打开文件位置」即可在资源管理器中选中它。

选中有文本冲突的文件，左右对照双方修改。点击「查看工作区」检查手动编辑的结果。若要保留双方改动，可使用外部合并工具。「采用…」会在确认后覆盖整个文件。

[查看冲突对照界面](docs/showcase/conflict.png) · [查看外观设置](docs/showcase/settings.png)

## 日常开发

- **提交前，精确选择改动。** 在列表里勾选多个文件后一次暂存，或在文件树中勾选整个目录。一个文件里有两项修改时，可以只暂存其中一块或几行。
- **撤销本地提交，保留手上的工作。** 每次确认后撤销最近一次符合条件的本地提交，保留工作区改动，将提交内容放回暂存区并恢复提交说明。可以从历史备份找回原来的提交。
- **从一行代码追到一次合并。** 在历史页按分支浏览，输入提交 ID 直接跳转。按 Ctrl+F 可搜索作者或提交说明，也可以查看文件历史、逐行追溯或比较两个版本。
- **在多个仓库间切换。** 从仓库下拉列表选择项目，或按 Ctrl+Tab 循环切换。打开历史时先加载首批记录，启动时只恢复活动仓库的数据。深色、浅色和跟随系统三种主题可选。
- **直接打开本地仓库。** 无需绑定托管平台账号。软件更新使用公开发行资源，不上传仓库代码。

<details>
<summary><b>查看青墨主题下的双栏暂存与代码差异</b></summary>

![上方是已暂存文件，下方可勾选待暂存文件，右侧可逐块暂存](docs/showcase/files.png)

</details>

## AI 提交说明与冲突处理

- **起草提交说明。** 暂存文件后，点击「AI 生成说明」。复核草稿、修改措辞，再自行提交。
- **处理拉取冲突。** 拉取前自动保护已跟踪的本地修改。发生文本冲突时，点击「AI 自动解决」可连续处理分支整合和恢复本地修改两个阶段的冲突。推送前请检查结果并运行测试。
- **按需分析。** 简单冲突可以合并到一次请求。大文件分段读取，涉及多个文件时可检索关联代码、修复调用方。同轮达到 20 个可处理文件时分组核对。
- **验证合并结果。** 在「设置 → 仓库与同步」信任当前仓库后，可单独授权验证程序和 Unity 合并工具。缺少必要验证时保留冲突。

在「设置 → AI」选择 **ChatGPT 订阅**，点击「使用 ChatGPT 继续」，在浏览器授权后选择模型和思考强度并保存。无需填写 OpenAI API Key。登录凭据由当前 Windows 用户加密保存，使用时按需续期。额度不足时会停止请求，保留现有草稿和已完成的合并。

也可以继续使用 **DeepSeek API Key**。升级会保留已有配置。生成说明和处理冲突共用所选服务商及模型。

生成说明时只发送拟提交差异。AI 自动解决会向所选服务商发送完整冲突文件、三方版本及按需检索的关联代码，可能包含未提交修改，也可能增加套餐用量或费用。请先确认项目允许发送代码。[配置 AI、了解发送范围和恢复方法](docs/guide.md#使用-ai-助手)

## 安装与更新

打开仓库、克隆、拉取和提交等操作需要 [Git for Windows](https://git-scm.com/download/win)。如果已安装 Git 但程序找不到它，请在「设置 → Git 与身份 → Git 程序」中指定 `git.exe`。使用 Git LFS 的项目还需在本机配置 Git LFS。

| 版本 | 使用方式 |
| --- | --- |
| [安装版 · Setup.exe](https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.1/GitFlux-0.18.1-win-x64-Setup.exe) | 四步向导仅为当前用户安装，可选择目录和快捷方式。再次运行可原地覆盖或修复同版本。从 Windows「已安装的应用」进入三步卸载向导。 |
| [便携版 · Portable.zip](https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.1/GitFlux-0.18.1-win-x64-Portable.zip) | 完整解压到可写目录，运行顶层 `GitFlux.exe`。请保留同目录的 `current` 和 `versions`。 |

**卸载前请注意**　卸载向导默认清理 GitFlux 个人配置和本机 AI 凭据，使用同一配置的便携版也会受到影响。想保留这些数据，请在确认页取消勾选。仓库和未提交的修改始终保留。[查看卸载说明](packaging/windows/START.md#卸载与数据清理)

**从 0.14.3 及更早的预览版迁移**，请先保存提交草稿并关闭旧版，再安装新版或解压到新目录。两种发行包默认共用 `%LOCALAPPDATA%\GitFlux` 下的配置。

**从 0.14.4、0.15.0、0.16.0、0.17.0 或 0.18.0 升级**，从开始菜单或便携包顶层启动 GitFlux，等待右上角的新版提示。也可按 <kbd>Ctrl</kbd> + <kbd>,</kbd>，打开「软件更新」手动检查。点击「立即更新」后，GitFlux 会下载并校验更新包，等 Git 任务结束后自动安装和重启。

> 本版尚无受信任的 Windows 发布者证书，系统可能提示未知发布者。请核对[官方发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.18.1)和 [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.1/SHA256SUMS.txt)。应用内更新另行验证 Ed25519 签名与 SHA-256 摘要。

<details>
<summary>查看旧版检测更新的界面示例</summary>

![GitFlux 0.14.4 检测到 0.15.0，显示立即更新和检查更新按钮](docs/showcase/updates.png)

</details>

## 试一次有选择的提交

1. 点击「添加仓库」打开可信仓库，按 <kbd>Ctrl</kbd> + <kbd>1</kbd> 查看文件状态。
2. 在下栏勾选文件，点击「暂存」。如果只想提交一部分，选中文件后在右侧使用「暂存区块」。
3. 在上栏复核即将提交的内容，输入提交说明，按 <kbd>Ctrl</kbd> + <kbd>Enter</kbd> 提交。

打开仓库或执行 Git 操作可能触发本机钩子、过滤器和凭据助手。可以先用[示例仓库](docs/guide.md)练习。

## 从源码构建

安装 Rust stable MSVC、Visual Studio C++ 构建工具、Windows SDK 和 Git for Windows。在 PowerShell 7 中运行以下命令。

```powershell
git clone https://github.com/xxxdonglll/GitFlux.git
cd GitFlux
cargo run --release --locked -p gitflux
```

使用 `./tools/verify.ps1` 运行格式检查、Clippy、测试和发布构建。源码直接运行时不会自动替换本地开发程序。

[模块架构](docs/architecture/README.md) · [扩展示例](docs/extensions/README.md) · [自动更新](docs/architecture/auto-update.md) · [发布检查](docs/release/README.md) · [开发手册](docs/README.md)

欢迎通过 [Issues](https://github.com/xxxdonglll/GitFlux/issues) 提交复现步骤、Windows 版本、Git 版本与应用版本。请先移除私有仓库地址、文件内容和凭据。

GitFlux 自有代码使用 [MIT 许可证](LICENSE)。依赖和第三方素材保留各自的许可，发行包中的 `THIRD-PARTY.txt` 提供依赖声明及源码链接。
