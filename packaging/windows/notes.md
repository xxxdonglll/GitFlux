## GitFlux 0.23.0 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.0/GitFlux-0.23.0-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.0/GitFlux-0.23.0-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.23.0/docs/guide.md)

### 简体中文

- **普通拉取跳过整仓备份。** 拉取时仍会临时保护已跟踪文件的修改，省去为「拉取前」恢复点遍历工作区的步骤。新拉取不再提供「拉取前」还原选项。
- **按需保留 AI 应用前的现场。** 在「设置 → 仓库与同步」开启「应用 AI 结果前创建恢复点」。新安装和升级后默认关闭，本机当前用户的所有仓库共用。每次确认应用 GitFlux 拉取冲突的 AI 结果前保存一次，同一次拉取的多次确认归入一组。手动解决、只预演或放弃预演都不会新建恢复点。
- **备份失败可重试。** 无法读取设置或创建恢复点时，GitFlux 暂停写回并保留预演。创建失败后也可以在预演窗口调整全局开关。关闭保护后，需明确确认跳过备份才能继续。

切换开关不会清理历史记录。旧版「拉取前」恢复点仍可在「历史备份 → 拉取冲突恢复」中查看。恢复前仍会单独备份当前工作。

### English

- **Pulls skip full backups.** GitFlux still temporarily protects changes to tracked files. New pulls skip the worktree scan for a pre-pull recovery point, so there is no pre-pull restore option for those pulls.
- **Choose whether to save the state before applying AI results.** Turn on recovery points in Settings → Repo & sync. The setting is off by default on new installations and upgrades and applies to all repositories for the current user. Each confirmation for a GitFlux pull conflict creates one point. Points from the same pull stay together. Manual resolution, previewing and discarding a preview create none.
- **Retry a failed backup.** If GitFlux cannot read the setting or save a recovery point, it pauses before writing and keeps your preview. After a backup failure, you can change the global setting in the preview. Turning protection off requires explicit confirmation before applying without a backup.

Changing the setting leaves existing records intact. Older pre-pull points remain available in History backups → Pull conflict recovery. Restoring a point still saves your current work separately.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.0/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.0/GitFlux-0.23.0-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.0/GitFlux-0.23.0-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
