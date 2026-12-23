## GitFlux 0.22.0 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.0/GitFlux-0.22.0-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.0/GitFlux-0.22.0-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.22.0/docs/guide.md)

### 简体中文

- **拉取冲突恢复**　在「历史备份 → 拉取冲突恢复」查看差异，回到拉取前或某次应用 AI 结果前。恢复前先备份当前工作。相关提交已推送或无法核实推送状态时，只能查看差异。
- **拉取进度与取消**　备份时显示文件数、已读取的数据量和耗时。取消按钮可用时，点击它或按 Esc 即可停止，保留本地修改。
- **本机冲突 Agent**　在「设置 → AI」检测已安装的 Codex 或 DSH，核对登录来源并试运行。预演时可以回答问题和授权请求。确认后可只应用已解决项，剩余冲突手动接手。
- **子模块与历史备份**　在侧栏查看、打开、初始化或更新子模块。可单独删除或清空普通历史备份，拉取冲突恢复记录会保留。

**升级提示**　本版移除了 Agent 一键安装和内置 Python。已有安装仍可检测。处理 Excel 等文件时，Agent 可按自身权限运行本机工具、访问副本外的文件并向模型发送完整内容。仅在信任项目和工具时使用。DSH 默认复用账号，需主动选择才会使用 `DEEPSEEK_API_KEY`。试运行和处理冲突可能消耗额度。

### English

- **Pull conflict recovery** · Compare changes and return to the state before a pull or before applying a specific AI result. GitFlux backs up current work first. If the affected commits have been pushed or GitFlux cannot verify their status, you can only view the diff.
- **Pull progress and cancellation** · Track files, bytes read and elapsed time during backup. While the cancel button is available, click it or press Esc to stop and keep local edits.
- **Local conflict agents** · Detect installed copies of Codex or DSH, check the account and run a test in Settings → AI. Answer questions and permission requests during the preview. Apply resolved items and finish the rest manually.
- **Submodules and history backups** · View, open, initialize and update submodules from the sidebar. Delete individual history backups or clear them all while keeping pull recovery points.

**Upgrading** · GitFlux no longer installs agents or bundles Python. Existing installations remain discoverable. Agents can run local tools, access files outside the preview copy and send entire files or worksheets to the model. Only use trusted projects and tools. DSH uses your signed-in account by default. Using `DEEPSEEK_API_KEY` requires an explicit choice. Tests and conflict resolution may consume quota.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.0/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.0/GitFlux-0.22.0-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.0/GitFlux-0.22.0-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
