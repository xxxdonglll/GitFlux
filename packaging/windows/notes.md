## GitFlux 0.19.1 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.1/GitFlux-0.19.1-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.1/GitFlux-0.19.1-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.19.1/docs/guide.md)

### 简体中文

- **为当前仓库保存 Git 凭据。** 在「仓库 → 保存 Git 凭据」中核对地址，输入账号和密码或访问令牌。账号和凭据助手只配置到当前仓库，密码或令牌存入 Windows 凭据管理器。建议使用 HTTPS。
- **登录后继续同步。** 手动拉取、获取或推送时，如果 HTTP(S) 地址含登录信息、缺少凭据或登录被拒，GitFlux 会提示保存凭据，并保留原操作选项。获取与推送地址不同时，可分别保存。后台自动获取不会弹窗。
- **核对推送结果。** 若登录失败发生在推送可能已生效之后，保存凭据后会自动读取远端分支或标签，避免重复推送。
- **按当前任务显示菜单。** 顶部菜单随页面、仓库和文件状态调整，隐藏空分组。按 Alt 和菜单快捷键打开菜单，再用方向键切换。

### English

- **Save Git credentials for the current repository.** Open Repository → Save Git credentials, check the URL and enter your username and password or access token. GitFlux configures the username and helper locally and stores the secret in Windows Credential Manager. HTTPS is recommended.
- **Resume after signing in.** Manual pulls, fetches and pushes prompt you if an HTTP(S) URL contains sign-in details or credentials are missing or rejected. GitFlux keeps your original options and handles separate fetch and push URLs independently. Background fetches never open the dialog.
- **Check uncertain pushes.** If a push may have reached the server before sign-in failed, GitFlux checks the remote branch or tag after you save credentials to avoid a duplicate push.
- **Find relevant menu commands.** Menus adapt to the current view, repository and file state. Empty groups stay hidden. Open a menu with its Alt shortcut and navigate with the arrow keys.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.1/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.1/GitFlux-0.19.1-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.1/GitFlux-0.19.1-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
