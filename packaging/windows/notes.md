## GitFlux 0.23.1 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.1/GitFlux-0.23.1-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.1/GitFlux-0.23.1-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.23.1/docs/guide.md)

### 简体中文

- **修复 AI 合并在准备副本时中断的问题。** 仓库含有与冲突无关的子模块或符号链接时，内置方案和本机 Agent 可以继续预演普通文件。即使子模块尚未初始化或缺少配置映射，也无需先处理它。
- **先应用已解决的文件。** 子模块提交或符号链接本身发生冲突时，在「待手动处理」中核对这些路径。点击「应用已解决项」后，其余冲突保留原有版本，手动处理完再继续合并或变基。
- **恢复点保留符号链接的指向。** 恢复窗口会列出需要重建的链接及目标，包括可能指向仓库外的路径。核对后点一次「确认备份并恢复」。Windows 缺少创建链接的权限时，GitFlux 会在写入前停止并提示具体路径。

### English

- **Fix an interruption while preparing AI previews.** The built-in resolver and local Agents can now work on ordinary files alongside unrelated symlinks and submodules, even when a submodule is uninitialized or has no configuration mapping.
- **Apply resolved files first.** Conflicts in submodule commits or symlinks remain available for manual review with their original versions intact. Resolve them before continuing the merge or rebase.
- **Recovery points preserve symlink destinations.** Review the links that will be recreated, including any that may point outside the repository, then choose **Back up and restore** once. If Windows denies permission to create a link, GitFlux stops before writing and shows the affected path.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.1/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.1/GitFlux-0.23.1-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.1/GitFlux-0.23.1-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
