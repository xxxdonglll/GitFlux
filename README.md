<div align="center">

<img src="apps/desktop/assets/gitflux.png" width="84" alt="GitFlux 应用图标">

# GitFlux

**为 Windows 开发者打造的中文 Git 桌面客户端**

查看分支历史、挑选要提交的代码、撤销本地提交，都可以在一个窗口里完成。

[**下载安装版**](https://github.com/xxxdonglll/GitFlux/releases/download/v0.14.4/GitFlux-0.14.4-win-x64-Setup.exe)　·　[**下载便携版**](https://github.com/xxxdonglll/GitFlux/releases/download/v0.14.4/GitFlux-0.14.4-win-x64-Portable.zip)　·　[更新记录与校验值](https://github.com/xxxdonglll/GitFlux/releases/latest)　·　[操作指南](docs/guide.md)

Windows x64　·　v0.14.4　·　Rust + GPUI　·　[MIT](LICENSE)

</div>

![GitFlux 深色主题下的历史图、分支引用、提交详情与逐行差异](docs/showcase/history.png)

## 为什么使用 GitFlux

- **提交前，精确选择改动。** 在列表里勾选多个文件后一次暂存，或在文件树中勾选整个目录。一个文件里有两项修改时，可以只暂存其中一块或几行。
- **撤销本地提交，保留手上的工作。** 每次确认后撤销最近一次符合条件的本地提交，保留工作区改动，将提交内容放回暂存区并恢复提交说明。可以从历史备份找回原来的提交。
- **从一行代码追到一次合并。** 在历史图中按分支、作者或提交说明筛选，查看文件历史、逐行追溯、跳转到提交，或比较两个版本。
- **在多个仓库间切换。** 用标签和书签切换项目。打开历史时先加载首批记录，启动时只恢复活动仓库的数据。深色、浅色和跟随系统三种主题可选。
- **沿用本机 Git。** 可以直接打开本地仓库，无需绑定托管平台账号。HTTPS、SSH、凭据助手和签名沿用本机 Git 配置。软件更新使用公开发行资源，不上传仓库代码。

<details>
<summary><b>查看浅色主题下的双栏暂存与代码差异</b></summary>

![上方是已暂存文件，下方可勾选待暂存文件，右侧可逐块暂存](docs/showcase/files.png)

</details>

## 安装与更新

先安装 [Git for Windows](https://git-scm.com/download/win)。使用 Git LFS 的项目还需在本机配置 Git LFS。

| 版本 | 使用方式 |
| --- | --- |
| [安装版 · Setup.exe](https://github.com/xxxdonglll/GitFlux/releases/download/v0.14.4/GitFlux-0.14.4-win-x64-Setup.exe) | 双击确认，安装到当前用户目录。从开始菜单启动，在 Windows「已安装的应用」中卸载。 |
| [便携版 · Portable.zip](https://github.com/xxxdonglll/GitFlux/releases/download/v0.14.4/GitFlux-0.14.4-win-x64-Portable.zip) | 完整解压到可写目录，运行顶层 `GitFlux.exe`。请保留同目录的 `current` 和 `versions`。 |

**从 0.14.3 及更早的预览版迁移**，请先保存提交草稿并关闭旧版，再安装新版或解压到新目录。两种发行包默认共用 `%LOCALAPPDATA%\GitFlux` 下的配置。

启动后会在后台检查一次稳定版。也可按 <kbd>Ctrl</kbd> + <kbd>,</kbd>，打开「软件更新」。点击「立即更新」后，GitFlux 会下载并校验更新包，等 Git 任务结束后自动安装和重启。

> 首版尚无受信任的 Windows 发布者证书，系统可能提示未知发布者。请核对[官方发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.14.4)和 `SHA256SUMS.txt`。应用内更新另行验证 Ed25519 签名与 SHA-256 摘要。

<details>
<summary>查看软件更新设置</summary>

![GitFlux 软件更新页，显示当前版本和检查更新按钮](docs/showcase/updates.png)

</details>

## 试一次有选择的提交

1. 点击「添加」打开可信仓库，按 <kbd>Ctrl</kbd> + <kbd>1</kbd> 查看文件状态。
2. 在下栏勾选文件，点击「暂存」。如果只想提交一部分，选中文件后在右侧使用「暂存区块」。
3. 在上栏复核即将提交的内容，输入提交说明，按 <kbd>Ctrl</kbd> + <kbd>Enter</kbd> 提交。

打开仓库或执行 Git 操作可能触发本机钩子、过滤器和凭据助手。可以先用[示例仓库](docs/guide.md)练习。

## 大型仓库实测

以下是 0.14.4 候选程序在 Windows 11、Ryzen 5 5600X、32 GB 内存、NVMe 存储上的合成仓库测试。每个启动场景运行 30 次，表格列出第 95 百分位耗时。真实项目会受磁盘、文件数量和 Git 配置影响。

| 用户操作 | 测试范围 | P95 |
| --- | --- | ---: |
| 启动到主窗口可操作 | 1 万次提交、1 万个跟踪文件 | 333 ms |
| 读取完整状态 | 20 万个跟踪文件、1 万个未跟踪文件 | 573 ms |
| 批量保存后刷新 | 预热后改动 100 个文件，显示 10,100 项 | 97 ms |
| 打开百万提交历史 | 无提交图索引，前 100 条及连线可见 | 406 ms |

[七项测试、原始记录和测量限制](docs/performance/v0144/README.md)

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
