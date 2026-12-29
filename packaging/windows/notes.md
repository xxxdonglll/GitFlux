## GitFlux 0.23.2 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.2/GitFlux-0.23.2-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.2/GitFlux-0.23.2-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.23.2/docs/guide.md)

### 简体中文

- **一键解决合并冲突。** 在「设置 → 仓库与同步」信任项目，再到「设置 → AI」开启「在所有已信任的仓库中一键解决冲突」并保存。开关默认关闭。开启后点击「AI 自动解决」，GitFlux 会自动写回并暂存通过校验的合并结果。剩余冲突可手动处理，最后由你点「继续合并」提交。
- **减少授权打断。** 常规操作和已配置的检查可自动进行。处理时显示简短反馈，原始请求和日志可展开查看。需要额外权限或无法确认操作范围时，GitFlux 会暂停询问。
- **简化提交说明。** 每轮只补一行关键结果。多轮变基在副本中预演后统一确认一次，遇到剩余冲突时暂停。恢复本地修改时，摘要会追加到已有草稿。

### English

- **Resolve merge conflicts in one click.** Trust the repository in Settings → Repo & sync, then enable **One-click resolution in all trusted repositories** in Settings → AI. This option defaults to off. When enabled, **Resolve with AI** applies and stages verified merge fixes. Finish any remaining conflicts manually and choose **Continue Merge** to make the commit yourself.
- **Fewer interruptions.** Routine actions and configured checks can proceed automatically. Follow short progress updates and expand requests or logs as needed. GitFlux asks before granting extra permissions or when it cannot verify the scope.
- **Shorter commit messages.** Each round adds one line summarizing the result. Rebase asks once before replaying the verified rounds and pauses at unresolved conflicts. Restoring local changes appends the summary to your existing draft.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.2/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.2/GitFlux-0.23.2-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.2/GitFlux-0.23.2-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
