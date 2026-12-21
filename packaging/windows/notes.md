## GitFlux 0.19.0 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/GitFlux-0.19.0-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/GitFlux-0.19.0-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.19.0/docs/guide.md)

### 简体中文

- **按任务选择 AI。** 提交说明和文本冲突处理可以分别使用 ChatGPT 订阅或 DeepSeek API。列表只显示已绑定的服务，并分别记住上次选择。
- **保留冲突解决记录。** 在手动合并、变基、遴选和回滚中，AI 暂存通过检查的结果，按文件记录解决方式，由你复核后继续。应用贮藏或恢复本地修改时，记录追加到提交草稿，保留原有文字。
- **界面和 AI 输出分别设置。** 在「设置 → 外观与差异」中预览中文或 English。保存后重启仍然生效，取消会还原。所有仓库共用「设置 → AI」中的输出语言，已有草稿和历史记录保持原文。
- **减少暂存时的闪烁。** 在新数据就绪前保留文件列表和同一文件的差异预览。右上角的文件夹图标打开当前仓库根目录。「关于」与「软件更新」新增 GitHub 入口。

AI 功能可选。生成说明会发送拟提交的差异，冲突处理可能向所选服务商发送完整冲突文件、三方版本及相关代码，包括未提交的修改。

### English

- **Choose an AI provider for each task.** Use a ChatGPT subscription or the DeepSeek API for commit messages and text conflicts. GitFlux lists only connected providers and remembers each choice separately.
- **Keep a record of conflict resolutions.** For manual merges, rebases, cherry-picks and reverts, GitFlux stages changes that pass its checks and records how each file was resolved. Review the changes before continuing. When applying a stash or restoring local edits, GitFlux appends the notes to your draft without replacing your text.
- **Set the interface and AI output languages independently.** Preview English or Chinese under Settings → Appearance & diff. Save to keep the change or cancel to revert. Settings → AI controls the output language for new requests across all repositories.
- **Less flicker during staging.** The file list and same-file diff stay visible while the new data loads. The top-right folder opens the current repository. About and Updates now link to GitHub.

AI is optional. Message generation sends the proposed diff to your provider. Conflict resolution may send complete files, all three versions and related code, including uncommitted changes.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/GitFlux-0.19.0-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/GitFlux-0.19.0-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
