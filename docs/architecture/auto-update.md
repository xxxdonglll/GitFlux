# Windows 自动更新 · 0.14.4 起

GitFlux 从[项目的稳定发行页](https://github.com/xxxdonglll/GitFlux/releases/latest)检查新版本。正常启动后在首帧回调中发起一次后台检查，设置里的「软件更新」可随时重新检查。正在检查时复用同一任务，检查失败不会打断用户操作。0.14.4 起的正式安装版和完整便携版支持应用内更新。更早的预览版可直接手动安装或解压最新稳定版。

[初始设计与验收清单](auto-update-design.md)保留了备选方案。实际交付使用 Rust 启动器和独立版本目录，避免更新框架替换正在使用的目录或主动终止进程。发行资产里没有 Velopack、NuGet 包或增量包。

## 模块职责

| 模块 | 入口与职责 |
| --- | --- |
| [桌面界面](../../apps/desktop/src/updater.rs) | 状态提示、进度、取消、任务等待和草稿交接。关闭选项不取消下载。 |
| [更新服务](../../features/updates/src/lib.rs) | 匿名 HTTPS 请求、超时、流式下载、长度限制和进度。通过 Source 接口测试本地发行目录。 |
| [更新核心](../../crates/update-core/src/lib.rs) | 稳定版本比较、Ed25519 验签、SHA-256、解压白名单和安装文件收据。 |
| [Windows 交接](../../crates/update-windows/src/lib.rs) | 目录锁、切换版本、恢复、安装和卸载。 |
| [启动器](../../apps/bootstrap/src/main.rs) | 启动当前版本，处理安装包尾部的签名负载和更新交接。 |
| [发行工具](../../crates/update-core/src/bin/flux-release.rs) | 构建收据、ZIP、更新清单、独立签名和自解压安装程序。 |

## 升级过程

1. 客户端通过 GitHub 的 [latest/download 固定地址](https://docs.github.com/en/repositories/releasing-projects-on-github/linking-to-releases)读取 `update-win-x64.json` 及其 `.sig`。校验清单原始字节后才解析。要求产品、稳定通道、平台、架构和协议一致，仅接受更高的三段数字版本。匿名请求不携带仓库路径或 Git 凭据。
2. 新版可用时工具栏标记设置入口。点「立即更新」后再次核对版本、长度和摘要，按固定仓库、标签和文件名下载便携包。安装版也用这份完整负载，保留原有安装入口。关闭设置后继续下载，取消则不交接。
3. 文件最大 256 MiB，解压前验证签名清单所列长度和 SHA-256。仅向临时目录写入固定的白名单文件，验证已签名的文件收据，随后将版本目录移入 `versions/<版本号>`。当前程序始终可用。
4. 等待 Git 写操作、网络任务、对话框、中文组字和其他实例结束。保存偏好及所有仓库非空提交草稿。无法安全保存时停止。安装时不提交文件，也不继续或中止已暂停的变基和合并。
5. 顶层启动器等旧进程释放锁，验证原版与新版，写交接记录并原子替换 `current`。在原位置启动新版，恢复草稿。首帧确认后清除交接记录和草稿文件，更新卸载项版本。
6. 启动失败时校验旧版并恢复一次，隔离失败包的摘要。等待超时但新进程仍在运行时不覆盖它。断电留下的交接记录由下次启动检查。无法校验时保留文件并停止自动覆盖，重新下载官方发行包修复。

安装版默认目录为 `%LOCALAPPDATA%\Programs\GitFlux`，首次安装也可选择其他可写的本地目录。便携版可放在任意可写目录。每一份副本独立维护 `current`、`versions` 和交接记录。设置与临时草稿使用当前用户的 GitFlux 配置目录，测试可覆盖 `GITFLUX_HOME`。用户自行关闭应用前应保存重要草稿。

## Windows 安装向导

[启动器](../../apps/bootstrap/setup.rc)内嵌中文对话框，只有运行附带安装包的 Setup.exe 时才进入[安装向导](../../crates/update-windows/src/setup/wizard.rs)。[安装逻辑](../../crates/update-windows/src/setup.rs)在独立线程执行。自动更新保留顶层启动器，因此旧版用户需要运行新版 Setup.exe 才能使用向导。

- 向导共四步，依次为选择安装位置、确认安装选项、安装进度和完成。首次安装与管理现有安装共用第一页。确认页展示目录和可用空间，点击安装时读取两个快捷方式复选框的最新状态。返回或失败重试时保留选择。
- 首次安装只写当前用户的卸载项。重新安装读取 `InstallLocation` 并沿用原位置，升级后只刷新与本副本路径匹配的卸载记录。
- 同版本覆盖安装使用新包的文件。修复会跳过摘要一致的文件。写入前校验签名和包内清单，替换失败时尝试恢复备份。覆盖、修复与自动升级均保留配置和 AI 凭据。
- `--silent` 保持无界面。首次静默安装默认只创建开始菜单快捷方式，可用 `--install-dir "D:\Apps\GitFlux"` 指定目录。后续静默安装保留上次选择。已安装后无法通过该参数迁移目录。
- 回归时使用无既有 GitFlux 安装的测试账户。`smoke.ps1` 检查默认位置、重复安装及数据保留，`rehearse.ps1 -Installed` 在含中文和空格的目录验证升级与回退。

## Windows 卸载向导

[三步卸载向导](../../crates/update-windows/src/setup/wizard/removal.rs)与安装向导共用原生窗口和后台任务。已有用户需运行新版 Setup.exe 覆盖安装，才能替换负责卸载的顶层启动器。

| 入口 | 配置、更新草稿及本机 AI 密钥 |
|---|---|
| Windows「已安装的应用」→ 确认卸载 → 正在卸载 → 卸载完成 | 默认清理，取消勾选则保留。确认前取消不改动任何数据。 |
| `GitFlux.exe --uninstall --silent` | 保留 |
| `GitFlux.exe --uninstall --silent --purge-user-data` | 清理 |

[卸载流程](../../crates/update-windows/src/setup/uninstall.rs)核对当前用户的安装登记、版本、目录锁与更新状态。卸载只处理程序管理的文件、对应快捷方式和登记项。先暂存待移除文件，失败时恢复程序入口以便重试。退出码反映实际卸载结果，只有正在执行的启动器临时文件延后删除。

[个人数据清理](../../crates/update-windows/src/setup/profile.rs)仅检查当前配置目录的直接子文件，包括 `settings.json`、`settings.<进程号>.tmp` 和 `update-<16 位十六进制摘要>.json`。不会递归清空自定义目录。清理前应关闭所有副本，尤其是尚未使用共享锁的旧便携版。凭据按 GitFlux 专属目标名移除，无需读取密钥。清理不会撤销服务端密钥或取消订阅，也不会删除用户仓库、SSH 密钥或其他工具的凭据。

## 制作与验收

在 Windows x64、Rust MSVC、Windows SDK、Git for Windows 和 PowerShell 7 环境中执行。先检出对应的发布提交，更新 `packaging/windows/notes.md` 与应用内简短说明 `packaging/windows/update-notes.md`。

```powershell
./tools/verify.ps1
./packaging/windows/prepare.ps1 -SkipBuild
./packaging/windows/rehearse.ps1 -Installed
./packaging/windows/release.ps1
cargo run --locked --release -p updates --example verify-release -- dist/stable
./packaging/windows/smoke.ps1 -Assets dist/stable -Launch
```

- `rehearse.ps1` 在隔离目录中生成一次性密钥和模拟旧版本。分别验证一次启动失败和一次正常切换，用真实桌面程序确认新版本首帧。该脚本单独测试启动器，不会在生产频道投放测试包。
- `verify-release` 用生产校验器检查本地资产、相同版本跳过和完整下载。省略最后的目录参数可测试真实公开更新源。测试目录按 0.0.0 模拟低版本，校验流程不会替换本机应用。
- `smoke.ps1` 需要没有现存 GitFlux 安装的测试账户。升级演练使用临时签名密钥，`rehearse.ps1 -Installed` 在临时源码副本中设置独立的卸载登记项和凭据名称，验证静默保留和明确清理。单独修改 `GITFLUX_HOME` 无法隔离 Windows 凭据管理器。
- 手动验证更新与设置变更并存、网络中断、磁盘不足、中文多行草稿、暂停冲突和多实例交接时，按[16 项验收清单](auto-update-design.md#9-验收清单)记录各项结果。上面的自动化脚本没有覆盖每一项手动测试。

## 发布操作

工作区版本、Windows 文件版本、发行标签和更新清单必须一致。首次发布在本机签名、生成 GitHub 草稿并复核。后续推送正式标签时由 [Windows stable release](../../.github/workflows/release.yml) 运行。仅使用受信任的主分支提交，拒绝覆盖旧版本。安装和便携包连同清单、分离签名和 `SHA256SUMS.txt` 一起发布。

发布公钥在 [public.hex](../../crates/update-core/public.hex)。签名工具从标准输入读取私钥。发布工作流从 `stable-release` 环境读取 `GITFLUX_SIGNING_KEY`。本地发布从当前用户 Windows DPAPI 保护的 `%LOCALAPPDATA%\GitFluxPublishing\stable-key.dpapi` 读取。不要提交密钥、在日志打印或将私钥打包。普通贡献者可直接构建桌面客户端，不需要发布密钥。

更新验签与 Windows Authenticode 是两套独立检查。0.14.4 安装包未附 Windows 发布者证书。签名不保护首次从不可信站点取得的程序。启动器保持固定，升级协议和公钥变更需要先规划旧客户端的兼容与迁移。过去的版本目录会保留以备恢复，卸载时清理受管文件。
