## GitFlux 0.19.2 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.2/GitFlux-0.19.2-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.2/GitFlux-0.19.2-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.19.2/docs/guide.md)

### 简体中文

- **加快大仓库操作。** 暂存、取消暂存和切换分支后，GitFlux 会跳过已失效的目录扫描，尽快显示最新文件状态。
- **更快刷新历史。** 浏览数万条提交后刷新时，GitFlux 会分批读取已浏览的记录。短时间内切回仓库时，会先核对分支、标签和配置，再决定能否复用历史首屏。
- **在当前仓库保存 Git 凭据。** 入口从仓库菜单移到工具栏右侧，位于云朵左边。悬停在钥匙上核对仓库名，点击后确认远端地址并保存凭据。

[同机预览版对比](https://github.com/xxxdonglll/GitFlux/blob/v0.19.2/docs/performance/preview-0191/README.md)中，刷新 2 万条已加载历史的中位耗时减少 55.5%，在 20 万文件仓库暂存一个文件并刷新状态的中位耗时减少 18.5%。

### English

- **See file changes sooner.** After you stage, unstage or switch branches, GitFlux skips scans that would use an outdated index.
- **Refresh long histories faster.** GitFlux reads previously loaded commits in batches. When you return to a repository, it checks branches, tags and configuration before reusing the first page of history.
- **Save Git credentials from the repository toolbar.** The command moved from the Repository menu to the key just left of the cloud. Hover to check the repository name, then click to confirm the remote URL and save your credentials.

In the [preview comparison](https://github.com/xxxdonglll/GitFlux/blob/v0.19.2/docs/performance/preview-0191/distribution.csv) on the same PC, median time fell by 55.5% for refreshing 20,000 loaded commits and by 18.5% for staging one file and refreshing status in a 200,000-file repository.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.2/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.2/GitFlux-0.19.2-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.2/GitFlux-0.19.2-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
