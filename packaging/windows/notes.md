## GitFlux 0.21.0 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.21.0/GitFlux-0.21.0-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.21.0/GitFlux-0.21.0-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.21.0/docs/guide.md)

### 简体中文

- **本机冲突 Agent**　在「设置 → AI」中安装或选择 Codex（ChatGPT）或 DSH（DeepSeek）。支持的官方版本可复用已有登录。切换至 GitFlux 内置方案前会请求确认。
- **逐点提交说明**　预览和提交说明会分别列出左侧改动、右侧改动、最终处理和依据。每轮变基保留自己的记录，原有手写草稿也会保留。
- **Excel 和二进制冲突**　可在隔离环境中检查工作簿、核对公式与样式，并验证关联导出文件。只应用已完整解决且通过检查的文件，其余冲突留给你手动处理。

请先核对仓库读取权限和账号。冲突处理可能发送完整文件、未提交修改或脚本解析出的整张表格。使用 DSH 时，环境变量 DEEPSEEK_API_KEY 优先于桌面登录。试运行和解决冲突可能消耗额度。

### English

- **Local conflict agents** · Install or select Codex (ChatGPT) or DSH (DeepSeek) in Settings → AI. Supported official versions can reuse an existing sign-in. GitFlux asks before switching to its built-in provider.
- **Commit messages** · Each resolved block, cell or record shows what each side changed, the result and why it was chosen. Each rebase step keeps its own notes and preserves your draft.
- **Excel and binary conflicts** · Inspect workbooks, formulas and styles in isolation and validate related exports. Apply fully resolved files that pass checks and finish the remaining conflicts manually.

Review repository access and the selected account first. Conflict resolution may send entire files, uncommitted changes or complete tables from script output. DSH uses DEEPSEEK_API_KEY when set. Agent tests and conflict resolution can consume quota.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.21.0/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.21.0/GitFlux-0.21.0-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.21.0/GitFlux-0.21.0-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
