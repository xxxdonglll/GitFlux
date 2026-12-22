## GitFlux 0.20.0 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.20.0/GitFlux-0.20.0-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.20.0/GitFlux-0.20.0-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.20.0/docs/guide.md)

### 简体中文

- **AI 生成提交说明**默认使用智能平衡。完整分析会补齐尚未查看的可分析差异，耗时和 Token 用量也会增加。展开详情可查看进度、覆盖范围和可用的用量信息。临时请求失败会自动重试一次，仍失败可继续分析。
- **AI 自动解决冲突**支持隔离预演和多轮审阅。检查每个文件的差异、修改原因和关联改动，确认后再应用。确认前可随时放弃，回到原冲突。
- **欢迎页**集中展示添加、克隆、创建仓库的入口。已有书签或最近仓库时优先显示搜索和列表。
- **AI 设置**新增全局读取权限。思考强度显示服务商原始档位名称。提交说明的排除规则已独立放在设置侧栏。

**使用 AI 前请检查读取权限与排除规则。** 生成说明可能发送暂存差异和相关背景。默认排除列表为空，不自动过滤凭据。冲突处理会使用单独的检查，可能发送完整文件和未提交代码。

### English

- **AI commit messages** default to Balanced. Full analysis checks for missed eligible changes and uses more time and tokens. Expand the progress view to see coverage and available usage details. Resume after a failed automatic retry.
- **AI conflict resolution** previews multiple rounds in isolation. Review each diff, its rationale and related edits before applying the result. Discard the preview to keep the original conflicts.
- **Welcome screen** offers quick access to open, clone and create. Returning users see search, bookmarks and recent repositories first.
- **AI settings** include global repository access and provider-native reasoning levels. Exclusion rules have their own settings page.

**Review access and exclusions before using AI.** Commit drafts may send diffs and repository context. The exclusion list starts empty and credentials are not filtered automatically. Conflict resolution uses separate checks and may send full files and uncommitted changes.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.20.0/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.20.0/GitFlux-0.20.0-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.20.0/GitFlux-0.20.0-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
