# Windows 发布检查

## 0.23.2 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.23.2) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.2/SHA256SUMS.txt) · [AI 使用指南](../guide.md#使用-ai-助手)

1. 在独立配置下检查一键模式默认关闭，仅对已信任仓库生效。验证常规请求单次授权，权限扩大、范围不明或授权变化时暂停，详情默认折叠。
2. 用临时仓库验证完整和部分合并只写回已核对的结果，用户提交前 HEAD 不变。核对多轮变基一次确认、恢复本地修改时保留暂存状态和原草稿、恢复点失败后仍可重试。
3. 核对主分支通过检查的提交与 v0.23.2 标签一致。演练安装、便携版升级和回滚，验证五项发布附件、摘要和公开更新通道签名。

## 0.23.1 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.23.1) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.1/SHA256SUMS.txt) · [恢复点使用指南](../guide.md#恢复拉取前或应用-ai-结果前的状态)

1. 在恢复本地修改时，验证未初始化、缺少配置映射及已检出的子模块和无关符号链接不会阻断普通冲突预演。检查混合冲突部分应用后保留其余索引阶段，手动解决后可以继续。
2. 核对恢复点保留链接指向、Windows 文本检出和恢复前自动备份。检查外部目标在同一窗口确认，权限不足时写入前停止，目录联接仍受保护。真实链接重建需在有相应权限的系统上单独验证。
3. 核对主分支检查和 v0.23.1 标签对应同一提交，演练安装、便携、升级和回滚，核验五项发布附件、摘要和公开更新通道签名。

## 0.23.0 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.23.0) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.0/SHA256SUMS.txt) · [恢复点使用指南](../guide.md#恢复拉取前或应用-ai-结果前的状态)

1. 分别开启和关闭全局开关，检查普通拉取跳过整仓备份，保留网络进度、取消和本地修改保护。核对新安装和旧版升级时的默认值、跨仓库保存、取消与每分支保留组数。
2. 检查确认应用前按需保存、分次确认归组、部分应用和多轮变基。模拟配置读取或备份失败，确认写回暂停、预演保留。核对预演内开关、跳过备份的提示和重试。
3. 验证旧记录兼容、恢复前另存当前工作及远端状态不明时的只读保护。核对主分支检查与 v0.23.0 标签对应同一提交，验证安装、便携、升级和回滚流程，复核五项附件、摘要和公开更新通道签名。

## 0.22.1 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.22.1) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.1/SHA256SUMS.txt) · [ChatGPT 和 DeepSeek 实测](../plans/ai-conflict-agent/live-022.md)

1. 检查同一文件出现多个冲突时，预览和提交说明逐点记录双方改动、最终处理和理由。核对多轮变基中的同名文件与各轮提交相符。
2. 检查缺少说明、重复路径和空泛结论时，相关文件保留冲突。确认其他已解决项可单独应用，手动接手后可恢复到应用前及拉取前。
3. 核对主分支通过检查的提交与 v0.22.1 标签一致。演练安装版和便携版升级、回滚与卸载。核验五项附件、下载地址、摘要和公开更新通道签名。

## 0.22.0 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.22.0) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.0/SHA256SUMS.txt) · [拉取恢复验证](../architecture/pull-recovery-validation.md) · [本机 Agent 验证范围](../plans/ai-conflict-agent/native-workspace.md)

1. 检查拉取备份的进度和取消，按分支查看拉取前及应用 AI 结果前的恢复点。核对已推送或无法核实推送状态时的只读保护，以及恢复前的工作备份。
2. 检查本机 Agent 发现、登录来源、交互和部分应用。用 Windows 短路径和常规临时目录复测用户目录联接。核对子模块操作与普通历史备份清理范围。
3. 确认主分支检查通过后将同一提交标为 v0.22.0。演练安装版和便携版升级、回滚与卸载。复核五项附件、下载地址、摘要和公开更新通道签名。

## 0.21.0 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.21.0) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.21.0/SHA256SUMS.txt) · [冲突 Agent 实测](../plans/ai-conflict-agent/implementation.md#逐点提交说明复测)

1. 核对 Codex 与 DSH 的安装、登录、读取权限及切换到内置服务前的确认。检查停止和放弃预演后原仓库保持不变。
2. 检查多轮变基、Excel 和二进制文件。确认逐点记录双方改动、最终处理和理由，手写草稿仍在，未解决文件保留在接手清单中。
3. 核对主分支检查和 v0.21.0 标签指向同一提交。演练安装版及便携版升级、回滚和卸载，核对五项发布附件及摘要，并通过公开更新地址验证签名和版本。

## 0.20.0 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.20.0) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.20.0/SHA256SUMS.txt) · [AI 操作指南](../guide.md#使用-ai-助手)

1. 检查首次使用和已有仓库的欢迎页。核对中英文、深浅主题、最小窗口、仓库入口和未推送提交的撤销行为。
2. 用暂存区测试提交说明与排除规则，核对覆盖信息、重试与恢复。验证停止或放弃多轮冲突预演保留原冲突，确认前发生外部修改时拒绝应用。
3. 确认主分支检查通过后将同一提交标记为 v0.20.0。核对 MIT 许可证、第三方声明、安装版与便携版的升级和回滚演练。
4. 检查 GitHub 最新正式版、中英文下载地址、五项附件的 SHA-256、签名清单和公开更新通道。

## 0.19.3 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.19.3) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.3/SHA256SUMS.txt) · [添加本地仓库](../guide.md#青墨工作区)

1. 在欢迎页和仓库页面检查「文件 → 添加本地仓库…」。确认能打开已有仓库，取消选择后仓库列表不变，右键入口和 Ctrl+O 仍可用。
2. 核对主分支检查结果及 v0.19.3 标签指向的提交。检查安装版和便携版的升级演练、签名校验与打包结果。
3. 核实最新正式版、中英文下载链接、五项附件及 SHA-256 摘要，确认公开更新通道返回 0.19.3。

## 0.19.2 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.19.2) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.2/SHA256SUMS.txt) · [性能优化预览版对照](../performance/preview-0191/README.md)

1. 运行工作区检查，验证大仓库状态刷新、深层历史、切回仓库时的缓存失效和仓库工具栏的凭据入口。核对中英文首页与同机预览版对照数据，保留旧版实测环境。
2. 核对 main 上的提交与 v0.19.2 标签。由正式发布工作流演练安装版和便携版升级、回滚与卸载，验证更新签名和两个发行包。
3. 核对 Latest、五项附件、中英文下载链接、SHA-256 摘要及公开更新通道。

## 0.19.1 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.19.1) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.1/SHA256SUMS.txt) · [保存 Git 凭据](../guide.md#为当前仓库保存-git-凭据)

1. 运行工作区检查，验证手动拉取、获取和推送在保存凭据后继续。检查独立推送地址、后台获取不弹窗，以及推送结果不确定时只读取远端进行核对。
2. 确认主分支检查通过、标签指向同一提交。使用 `packaging/windows/rehearse.ps1 -Installed` 演练安装版和便携版升级、回滚与卸载隔离。
3. 核对中英文首页和正式发布页的下载链接，下载五项附件并校验摘要。运行 `verify-release` 检查两个发行包、公开更新通道与同版本跳过逻辑。

## 0.19.0 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.19.0) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/SHA256SUMS.txt) · [语言与配置验证](../architecture/configuration.md#验证)

1. 运行工作区检查和界面验证。确认设置预览、取消、保存重启和 AI 输出语言均相互独立。检查大仓库内部分暂存的内容与刷新记录。
2. 使用 `packaging/windows/rehearse.ps1 -Installed` 验证便携版与安装版升级、回滚及卸载隔离。演练需要复制完整的 `crates/i18n`，语言文件由构建脚本嵌入程序。
3. 确认标签指向主分支的发布提交，下载五项附件并校验摘要。运行 `verify-release` 检查公开更新通道、两个发行包和同版本跳过逻辑。
4. 核对中文与英文首页的互链、下载按钮和实机界面。确认更新页显示 0.19.0。

### 0.19.0 公开通道复核

[发布任务](https://github.com/xxxdonglll/GitFlux/actions/runs/50757983433)已完成签名、双包校验和正式发布。发布后的最后一项检查在五次请求中均读到 0.18.1，导致该次运行显示失败。

随后从公开下载地址重新获取五项附件，逐项比对 GitHub 提供的 SHA-256 值，并用 `SHA256SUMS.txt` 核对另外四个文件。使用同一版本的 `verify-release` 对下载目录和匿名更新通道各验证一次，均返回 0.19.0，通过签名、包内容和同版本跳过检查。中英文软件更新页截图取自公开便携版。

复核已发布版本时，在对应标签的源码目录中运行 `cargo run --locked --release -p updates --example verify-release`。该命令会检查当时的最新稳定版，下一次正式发布后应切换到新标签复核。

## 0.18.1 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.18.1) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.1/SHA256SUMS.txt) · [文件右键操作](../guide.md#右键处理未提交文件)

1. 确认 `v0.18.1` 指向主分支上的发布提交。校验 Windows x64 安装包、便携包、更新清单、分离签名及 SHA-256 校验文件。
2. 使用公开更新地址运行 `verify-release`，确认稳定版返回 0.18.1，校验两种发行包及同版本跳过逻辑。
3. 核对旧版升级后仍可从仓库下拉列表切换项目，历史页按时间显示提交。检查跨分支跳转后能返回原列表，以及右键定位仅对单个现存文件可用。

## 0.18.0 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.18.0) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.18.0/SHA256SUMS.txt) · [青墨工作区](../guide.md#青墨工作区)

1. 校验两种 Windows x64 发行包和签名清单，确认稳定版地址返回 0.18.0，同版本跳过更新。
2. 从 0.14.4、0.15.0、0.16.0 和 0.17.0 的正式发行包启动，使用隔离配置核对启动提示和更新按钮。抽查升级后的版本指针、程序摘要及原有设置。
3. 0.14.3 及更早预览版需要手动安装或完整解压。应用内更新使用原有 Ed25519 签名公钥，安装包暂未使用 Windows 发布者证书。

## 0.17.0 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.17.0) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.17.0/SHA256SUMS.txt) · [AI 冲突处理和验证范围](../architecture/ai.md#10-0170-完整上下文与按需合并)

沿用 0.14.4、0.15.0 和 0.16.0 的稳定版地址、清单格式和签名公钥。安装版与便携版共用签名清单和更新包。

1. 核对正式标签、安装版、便携版、清单、分离签名和校验文件。通过公开地址运行 `verify-release`，验证包内文件和同版本跳过逻辑。
2. 使用独立配置从各旧版的正式发行包启动，检查新版提示和设置页。点击「立即更新」后核对重启后的版本、文件摘要与保留的配置。
3. 0.14.3 及更早预览版需要手动安装或完整解压。Windows 发布者证书与应用内更新签名相互独立。

## 0.16.0 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.16.0) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.16.0/SHA256SUMS.txt) · [ChatGPT 订阅验证](../architecture/ai.md#9-chatgpt-订阅接入)

0.16.0 沿用 0.14.4 和 0.15.0 的更新地址及签名公钥。安装版和便携版共用签名清单及便携更新包。请从发布附件验证旧版，0.15.0 的发行附件曾在同一版本号下更新。

1. 核对两个发行包、清单、签名和 SHA256SUMS.txt。先用本地文件验证，再通过公开更新地址运行 `verify-release`，确认同版本不会重复提示。
2. 在隔离配置中启动 0.14.4 和 0.15.0，确认自动检查和设置页手动检查都能发现 0.16.0。检查更新说明和「立即更新」按钮完整可见。更新后核对当前版本、程序摘要和保留的设置。
3. 从旧版自动更新后，通过 Windows「已安装的应用」卸载。检查保留配置与清理 AI 凭据两个选项。使用独立测试配置和模拟凭据，避免影响个人安装。

## 0.15.0 正式版

[正式发布页](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.15.0) · [发布提交](https://github.com/xxxdonglll/GitFlux/commit/698d691db2ffa2ab13efc99312a567f700dc6c5b) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.15.0/SHA256SUMS.txt) · [旧版更新界面](../showcase/updates.png)

2026-12-20，在 Windows x64 上验证了两个正式发行包从 0.14.4 到 0.15.0 的在线升级。0.14.3 及更早预览版需手动安装或完整解压一次。

| 验证项目 | 安装版 | 便携版 |
| --- | --- | --- |
| 启动自动检查与设置内手动检查 | 均发现 0.15.0 | 均发现 0.15.0 |
| 点击「立即更新」 | 自动下载、校验、重启，Windows 卸载项显示 0.15.0 | 自动下载、校验、重启，顶层启动器指向 0.15.0 |
| 重启后复核 | 主程序摘要与正式包一致，再次检查显示已是最新稳定版 | 主程序摘要与正式包一致，再次检查显示已是最新稳定版 |

**构建与发布。** [GitHub 发布任务](https://github.com/xxxdonglll/GitFlux/actions/runs/50594284488)完成测试、升级回退演练和签名后，安装测试返回退出码 1。日志未定位原因，工作流在上传前停止。最终发行包从同一标签在本机重新构建，使用原密钥签名。安装测试分别在不启动和启动应用两种模式下通过。公开后重新下载五个文件，校验摘要、清单签名和包内文件，复测安装、启动、卸载及用户数据保留。

**旧版兼容。** 切换稳定版时，更新地址曾短暂返回不同版本的清单与签名。旧客户端拒绝安装，地址同步后重新检查通过。应用内清单采用简短说明，避免 0.14.4 的更新按钮被长文本遮挡。完整说明保留在发布页。调整清单后重新签名，安装包和便携包摘要均未改变。

## 0.14.4 首个公开稳定版

GitFlux 使用两个 Windows x64 发行包。安装版在当前用户下创建开始菜单入口和卸载项。便携包直接解压，两者通过版本目录切换进行升级。首版程序未使用受信任的 Windows 发布者证书。应用内更新使用独立的 Ed25519 清单签名。

[打包与升级协议](../architecture/auto-update.md) · [本次性能报告](../performance/v0144/README.md) · [发布流水线](../../.github/workflows/release.yml)

- 工作区格式、Clippy、136 项测试和发布构建通过。首轮验证覆盖安装、启动、卸载、用户文件保留、中文及空格路径、版本目录切换、错误包拒绝和新版启动失败回退。完整测试边界见升级协议。
- 首版升级用临时密钥、受控低版本目录和故障程序演练。旧预览包本身无法在线升级。安装后首次真实在线升级需等待更高的稳定版。
- 开源前复查历史提交、对照截图、旧工作流日志和发行资产。仓库截图使用生成的示例数据。第三方界面仅用于旧版的对照文档，不包含在程序资源中。

## 早期预览包

以下记录描述对应历史版本。旧式四文件预览 ZIP 仅用于开发比较。

## 0.14.3 逐次撤销本地提交

2026-12-20，基于 `74ab658` 加本次变更构建。Windows x64 MSVC，Rust 1.100.1、Git for Windows 2.54.0，未签名。已移除顶部「命令行模式」按钮。从「文件状态」底部可逐次撤销本地提交，支持首次提交、合并提交和无上游分支。

工作区 129 项测试、格式检查和 Clippy 通过。已重新解压并核对摘要，使用包内程序完成深浅主题下的[撤销与重新提交验证](../parity/v0143.md)、模拟缩放及合并与变基冲突重开测试。仍需在真实混合 DPI 显示器上验证跨屏体验。远端判断依赖本地跟踪记录。

| 文件 | SHA-256 |
| --- | --- |
| GitFlux-0.14.3-preview-win-x64.zip | `1AB019C5BB16F725154F0FBC539097CCED79D11BBC35CF7AC47642C12FB911BB` |
| GitFlux.exe | `611C509A5C80146BBAE3C4B752D1FDEFE13DCB803876E0411C2ED91F98A7C4C0` |
| Cargo.lock | `1ED9C651A8B59EADD8EF60AB96717C9551F62DDC739E3734C3E0F6946B6FD91B` |

## 0.14.2 应用图标预览

2026-12-20，基于 `808b59e2` 的本地重建。Windows x64 MSVC，Rust 1.100.1、Git for Windows 2.54.0，未签名。已核对程序和窗口图标一致，验证深浅主题及 100% 到 200% 模拟缩放。修改 [PNG 原图](../../apps/desktop/assets/gitflux.png) 后，运行 [export-icon.ps1](../../tools/export-icon.ps1) 重新导出包含 13 种尺寸的 ICO 和标题栏 PNG。常规构建直接嵌入这两份资源。

| 文件 | SHA-256 |
| --- | --- |
| GitFlux-0.14.2-preview-win-x64.zip | `747591819E5D8F07B64760A594DEDD9DB413453EDD8072746F2E6B187FDD246D` |
| GitFlux.exe | `A5F38952EDEDFD7C2555F1C84ED224B68F36F4DE4E390F7144BB8EAEDD0E621A` |
| Cargo.lock（本机构建时） | `33D59FD32904B955F79D4DF286168F9CC3B848A9CDADF1E30C2B4F222B7485C0` |

## 0.14.2 文件状态工具栏精简

2026-12-19，基于 0.14.1 的 `45fe302e`。Windows x64 MSVC 本地便携预览，未签名。使用 Rust 1.100.1、Git for Windows 2.54.0。已核对解压文件及摘要，用解压后的程序验证[视图切换和暂存](../parity/v0142.md)，并确认重开合并和变基冲突仓库后状态保持不变。

| 文件 | SHA-256 |
| --- | --- |
| GitFlux-0.14.2-preview-win-x64.zip | `EB5A92151F061E8B07A0576D68FBF1BD2E5A737E5E4B433516169648427A5C93` |
| GitFlux.exe | `13EAB6584C0F4BD6BA1E202010230B897B3B3390AD0E2087B19998FE9E32776F` |
| Cargo.lock（本机构建时） | `AF0B1ADCDB3E5FDD4DB46AF064E8BF82EEDCEF455D07A3ABC9278FC0FAD107BB` |

## 0.14.1 双栏列表与批量暂存

2026-12-19，基于 0.14.0 的 `151dd206`。Windows x64 本地便携预览，未签名。使用 Rust 1.100.1、Git for Windows 2.54.0。检查解压后的程序、说明、构建信息和第三方清单，重开合并与变基冲突仓库并验证状态未改变。参见[交互回归](../parity/v0141.md)和[文件状态性能](../performance/v0141/README.md)。

| 文件 | SHA-256 |
| --- | --- |
| GitFlux-0.14.1-preview-win-x64.zip | `0F896946E15357CB5EB06405D34C95911D5B797707FF0CAF8315203D559CFD98` |
| GitFlux.exe | `E2BD41CEDC0E0EB8CED048160FE5646EE2A2953A581860A99CF7D82C899AECF7` |
| Cargo.lock（本机构建时） | `FC447190CD04240F4A0DC8470694EE66F3D5D9583954782DF66C746D10A77AC7` |

## 0.14.0 文件状态预览构建

2026-12-19，基于 0.13.1 的 `515703d2`。Windows x64，Rust 1.100.1，Git for Windows 2.54.0。未签名，便携包保存在本机。解压后验证包内四个文件和中断合并、变基的重开流程。另见[窗口与暂存回归](../parity/v0140.md)和[文件状态性能](../performance/v0140/README.md)。

| 文件 | SHA-256 |
| --- | --- |
| GitFlux-0.14.0-preview-win-x64.zip | `A5C4EC421EF8CB1040CF367A9CDB6C31603FE3271A914A25754AEE82C5ED8E28` |
| GitFlux.exe | `98453B391964529020B9E921A8614A09CFF500403B8CF95ABE1433D647D47D1B` |
| Cargo.lock（本机构建时） | `942E490DCDCEE19FF6FF834A9A990CFA7BDDC12DD98BF7662D61EE71422BDDE4` |

## 0.13.1 全局主题与标题栏预览构建

2026-12-19，基于 0.13.0 的 `62c4a4a3`。Windows x64，Rust 1.100.1，Git for Windows 2.54.0。仅在本机生成未签名的便携包。校验解压后的四个文件，重开中断的合并及变基仓库。详见[界面检查](../parity/v0131.md)与[性能记录](../performance/v0131/README.md)。

| 文件 | SHA-256 |
| --- | --- |
| GitFlux-0.13.1-preview-win-x64.zip | `F26701ED9ACC7B92F6CE1DB768550552423589020C021763A8A2E7FEFFCD408B` |
| GitFlux.exe | `C119C79EFFAFCFC29300EC1DFFEA119106C5831D0EB7107D8AD38E83808550A6` |
| Cargo.lock（本机构建时） | `8BF77EBCBAE06FC7C8F9820871675BB97360A6F70C7B94AF41EA841AA0860B8F` |

## 0.13.0 拉取与性能预览构建

2026-12-19，基于 0.12.0 的 `424cf9b4` 开发。Windows x64，Rust 1.100.1，Git for Windows 2.54.0。压缩包仅保存在本机，使用系统 Git，未签名。

- [回归记录](../parity/v0130.md)覆盖拉取分叉、变基冲突后继续或中止、恢复分支与窗口操作。解压后检查包内四个文件，模拟中断合并和变基后重新打开仓库。
- [七项性能](../performance/v0130/README.md)在本机通过。真实输入法候选窗、物理混合 DPI 跨屏和剩余界面比对仍待验收，安装、升级和卸载留在 M12。

| 文件 | SHA-256 |
| --- | --- |
| GitFlux-0.13.0-preview-win-x64.zip | `1AB943D2F7A2CA04643B039FBA93E3D489C5A280FFDF7B1225CC9AFE6870899C` |
| GitFlux.exe | `7E5841EF9DF955CB8A24C08DC77980BBC99DA3EB663E6BDB1A536BD32E9C0102` |
| Cargo.lock（本机构建时） | `80AA00D375885212ABB4CD49C41197D18FC31E5670558D108DBDA3631CF03E69` |

## 0.12.0 界面与输入预览构建

2026-12-19，Windows x64，未签名。Rust 1.100.1，Git for Windows 2.54.0。基于 0.11.0 的 `39745da3` 开发。压缩包和解压目录只保存在本机 `dist/`，仓库包含源代码、构建脚本及验收记录。

- 工作区格式、全功能全目标 Clippy、[105 项测试](../parity/v0120/tests.txt)与 Release 构建通过。便携包解压后逐个比较程序、说明、依赖清单与构建信息的 SHA-256。
- 使用解压出的程序复验合并和变基冲突恢复、[界面与输入](../parity/v0120.md)及[桌面历史](../performance/v0120/README.md)。安装、签名与升级尚未进入验收。

| 文件 | SHA-256 |
| --- | --- |
| GitFlux-0.12.0-preview-win-x64.zip | `7BFEFAE4664E2C7DFE3703DBE826EC5FBB0E697C30914322A88A7C7664C67778` |
| GitFlux.exe | `EE59B75544F7ECB35E9A4AA4B94B7CC00AC476BAEA55ECC77E63EA79E9453E44` |
| Cargo.lock（本机构建时） | `D23D8509CA6A50064BA61519A90D222AE12BA822A0A98DE7D22F8DA3AD3C2DC4` |

## 0.11.0 日常功能预览构建

2026-12-19，Windows x64，未签名。Rust 1.100.1，Git for Windows 2.54.0。工作区没有可引用的 Git 提交。保留上一版压缩包供对照。

- 工作区格式检查、全目标及全功能 Clippy、[99 项测试](../parity/v0110/tests.txt)与 Release 构建通过。便携包解压后核对可执行程序、说明、第三方清单和构建信息，并与本地构建逐一比较。
- [日常功能与桌面检查](../parity/v0110.md)覆盖合并及变基冲突恢复、分支折叠、筛选、忽略与变基确认框和五档缩放消息。[读取回归](../performance/v0110/README.md)记录两版结果。安装、升级、卸载和签名仍留在 M12。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.11.0-preview-win-x64.zip | `73DAF15FA9E6C447FEE8AF8DEB7D027C82B3DBD5D5228C6B5242E89240A97A05` |
| GitFlux.exe | `9DDB24328E5173C94881419CE0F85AF65A986906B3F3A22B41C2A4971039B295` |
| Cargo.lock | `5BC4194B066F6EE12BA9A322E2CA76F82837030BEC08A84318D0850ECD92C6FA` |

## 0.10.0 第二轮预览构建

2026-12-19，Windows x64，未签名。使用 Rust 1.100.1、Git for Windows 2.54.0 和本地 Git LFS。工作区没有可引用的 Git 提交。相同版本号的本地便携包已更新，可用下表区分构建。

- [验证脚本](../../tools/verify.ps1)通过格式检查、全目标及全功能 Clippy、[90 项测试](../parity/v0100-r2/tests.txt)和 Release 构建。解压后逐文件复核可执行程序、使用说明、构建信息和第三方清单。
- [便携包回归](../parity/v0100-r2.md)涵盖合并与变基恢复、外部获取、跳转与比较、旧配置迁移和按信任范围自动获取。外部合并仍由本地测试工具检查参数与临时文件清理。
- [七项性能复测](../performance/v0100-r2/README.md)保留交付帧和预热对照。真实混合 DPI 跨屏、完整中文输入和剩余界面差异仍在 M11 验收范围。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.10.0-preview-win-x64.zip | `A477DD4662F7909BE22F27D1C982B3BBDAACFB1276F6C7537F63240C83363FC0` |
| GitFlux.exe | `2C4BFF9B0706BCD64E35CFE2FE30E7AC37910A29A41B7F6391EC6BD7B2BBCD14` |
| Cargo.lock | `18BCCA9D4E4DCD97C321A81D8BBEA92BD778740447A7066478D99BFAFBBD88D8` |

## 0.10.0 首轮预览构建记录

2026-12-19，Windows x64，Rust 1.100.1、Git for Windows 2.54.0、Git LFS 3.7.1。未签名，依赖系统 Git。当前工作区没有可用于重建本版的 Git 提交 ID。保留在 M11，未制作安装、升级或卸载程序。

- 运行 [verify.ps1](../../tools/verify.ps1) 通过格式、全工作区全目标全功能 Clippy、[87 项测试](../parity/v0100/tests.txt)及 Release 构建。四个便携包文件已重新解压并核对摘要，启动时的合并和变基冲突均进入恢复界面。
- 在隔离配置下用发布程序检查[布局、缩放、输入](../parity/v0100.md)和[七项目标](../performance/v0100/README.md)。[外部获取](../performance/v0100/fetch.csv)保持所选 SHA 和位置。自动获取使用两个不同配置目录和本地远端，只有受信任仓库更新远端跟踪引用，两个本地 HEAD 均保持原值。旧配置恢复书签并迁移显示设置。
- 外部合并检查用测试程序验证基线、本地、远端、合并目标参数，以及临时输入清理和实时冲突状态。未使用真实第三方编辑器执行完整人工合并。自动脚本见[配置与自动获取](../../tools/check-options.ps1)和[外部工具示例](../../apps/desktop/examples/check-external.rs)。
- 未闭合项包括 165 Hz 实际画面交付、完整状态长批次尾延迟、无索引历史首次读取、实际多屏测试与剩余界面对照。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.10.0-preview-win-x64.zip | `5C0B9F658045DA3B9F40DCB37830F3BB20056E9BAC52EEE5850AF2BD2902D2A4` |
| GitFlux.exe | `7AEEEB9A944EF4EC7447F5628A1C90903CCD5648C33DE9071FCF6559B019A942` |
| Cargo.lock | `0BC8BE7C072627EBF523CAA8C1AD01FE1BDBD01D95D7EB94B34677DC3EAB11AC` |

## 0.9.0 预览构建记录

2026-12-19，Windows x64，Rust 1.100.1、Git for Windows 2.54.0、Git LFS 3.7.1。工作区格式检查、全目标及全功能 Clippy、83 项测试及 Release 构建通过。项目当前没有可记录的源码提交 ID。此版本为未签名的本地便携预览，沿用系统 Git。

- [工作流验证](../parity/v090.md)覆盖已配置 LFS 的本地推送、指针恢复、后续快进、对象缺失、子模块引用偏差和本地修改。全局身份写入仅在隔离配置的测试子进程中执行。
- 解压后通过 `tools/check-recovery.ps1` 的四文件摘要、启动、合并和变基恢复检查。另测历史跳转、提交比较、外部获取、批量修改和模拟资源导入，见[性能报告](../performance/v090/README.md)。
- `tools/check-options.ps1` 使用三个独立配置目录。旧配置恢复书签并补入 13 号字体。另两个仓库从覆盖值启动到文件状态页。同一分钟内，仅受信任仓库更新远端跟踪引用，两个仓库的本地 HEAD 均保持原值。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.9.0-preview-win-x64.zip | `0A0EDDD47D3BBD7622AC9E65CEF0F52E47AC84FC533F0DFCB9C43EF4480C50A5` |
| GitFlux.exe | `7780A28E2EAA67AAFB63A4AF008EC00CD724771C51897FDD2880FF75AD80DF56` |
| Cargo.lock | `72F1E983A3EDB701E8BF4603CB5F44A6417B931B597F61B145301408B697D5F9` |

### 选项升级和还原

1. 关闭所有 GitFlux 窗口，备份 `%LOCALAPPDATA%\GitFlux\settings.json`。若设置了 `GITFLUX_HOME`，请备份该目录下同名文件。分开记录原 Git 程序路径和需要还原的 Git 身份。
2. 旧配置加载时给 `display`、`tools` 和 `projects` 补默认值。全局 `theme` 缺失时默认深色，支持 `dark`、`light`、`system`。原有书签、标签、最近仓库和布局保留。打开仓库或保存设置时会写回。新项目默认没有仓库覆盖或自动任务。此前未配置或已失效的 Git 路径会在加载时回退。
3. 用「工具 → 选项」选择可信的 Git 可执行文件，也可留空重新查找系统 Git。更改时重新检测版本和工具能力，先验证当前仓库可打开，再保存并重新创建仓库会话、监听和预览缓存。验证失败时保留原路径。
4. 回退时关闭程序，还原备份并启动所需版本。仅需恢复界面默认值时，先把设置文件改名保留，再重开。要撤销仓库覆盖，选「全局默认」后保存。要禁止自动获取，取消信任并保存。
5. Git 提交姓名和邮箱由 Git 配置文件管理。还原 GitFlux 设置不改变已写入的 Git 身份，请在同一范围填写原值或清空新增项。身份变更不会改写已有提交。

## 0.7.0 预览构建记录

2026-12-19，Windows x64，Rust 1.100.1 和 Git for Windows 2.54.0。18 个包版本一致。格式、全目标及全功能 Clippy、72 项测试与 Release 工作区构建通过。使用系统 Git，ZIP 仅存于本机，未签名。项目尚无可记录的源码提交 ID。

- [远端验收](../parity/v070.md)覆盖分叉、按上游确认推送、显式租约拒绝、标签隔离、SSH 模拟失败、本机 HTTPS 401 和中断后的只读核实。未向任何外部服务推送。
- 运行 `tools/check-recovery.ps1`，核对 ZIP 及独立解压的四个文件，验证合并与变基冲突恢复，保留原分支、HEAD、索引和工作文件。
- 使用解压后的程序检查百万提交历史、跳转、比较、外部抓取后的 SHA 与纵坐标、批量保存后的文件列表。原始事件和版本轮换数据见[性能报告](../performance/v070/README.md)。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.7.0-preview-win-x64.zip | `FB608C749E1294EEB48EF15406321AE1E1027297971F73A364800F28EFEE3016` |
| GitFlux.exe | `C302CE73C9BBE8B4FB2F37C792CE2F3459B077744CAD19CA63DB97A1B3CF40FF` |
| Cargo.lock | `6E02D1D75F320F2F55784E85A84EFB2643D9C3C99A266AC26AE7EE7674A23D33` |

## 0.6.0 预览构建记录

2026-12-19，Windows x64，Rust 1.100.1 和 Git for Windows 2.54.0。格式检查、全部目标和功能的 Clippy 检查、61 项测试及 Release 工作区构建通过。使用系统 Git，便携包未签名。项目尚无源码提交 ID，旧版压缩包保留。

- 首次打包检查发现组合筛选与获取的快捷键冲突。组合筛选改为 Ctrl+Alt+F，获取仍使用 Ctrl+Shift+F。新增内置模块注册测试。
- 运行 `tools/check-recovery.ps1` 核验独立解压的四个文件及其摘要。在临时合并和变基冲突仓库中启动程序，核对恢复记录、文件行和差异预览。打开前后分支、HEAD、索引各阶段和工作文件摘要一致。
- 使用解压后的程序运行 `tools/measure-history.ps1`，检查有无 commit-graph 的百万提交样本、深层提交跳转、紧凑窗口下的指定提交比较以及差异模型。用 `tools/measure-refresh.ps1 -FilesView -Rounds 30` 验证批量保存后列表刷新。详见[功能验收](../parity/v060.md)和[性能记录](../performance/v060/README.md)。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.6.0-preview-win-x64.zip | `7A731FBBF4B1545D97EFFA22EB77684E172407C2AEF832A8BEB7931BDF2EA433` |
| GitFlux.exe | `1306FC63475970F5D7A63788E51FB3FBEAE9C252A14DE240047A59FB93C5366E` |
| Cargo.lock | `3B261EC2F1C8B21A1A17637A23CA99F222CBAEC37BE7E24605DCD21A3E2DA380` |

## 0.5.0 预览构建记录

2026-12-19，Windows x64，Rust 1.100.1 和 Git for Windows 2.54.0。格式、全部目标和功能的 Clippy 检查、53 项测试和 Release 工作区构建通过。使用系统 Git，预览包未签名。项目尚无源码提交 ID，旧版压缩包继续保留。

运行 `pwsh -NoProfile -File tools/check-recovery.ps1` 校验 ZIP、独立解压的四个文件及编译产物。脚本在隔离配置和临时仓库中分别制造合并、变基冲突，使用解压后的程序打开。两次均记录到恢复、文件列表下一帧和差异模型。HEAD、分支状态、索引各阶段和文件摘要与打开前一致。详见[验收范围](../parity/v050.md)与[三版复测](../performance/v050/README.md)。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.5.0-preview-win-x64.zip | `F02519360BAFCEC4FB9810C82FA02CC42DDC0E1ED6D583B35A725F837188AEE9` |
| GitFlux.exe | `7226061364972EAF32BBA65B235A1F2C0CA7CF02EC8A3043CEB2802A56658F9E` |
| Cargo.lock | `14980C167C20F0B2B5BCAD6D1075040093128EC2D36AF38DB38E95952737F780` |

## 0.4.0 预览构建记录

2026-12-19，Windows x64，Rust 1.100.1 与 Git for Windows 2.54.0。格式、Clippy 全目标全功能检查、40 项测试和 release 工作区构建通过。使用 `portable.ps1 -Offline` 打包，校验 ZIP 及独立解压的四个文件，确认可执行文件与 release 构建一致。隔离配置下从解压目录以 `--files --compact` 和 `--stash --compact` 启动 Orion 样本，两个入口均完成预览且工作区状态和贮藏列表保持一致。详见[范围与未测项](../parity/v040.md)及[性能复测](../performance/v040/README.md)。本版使用系统 Git，未签名，保留所有旧版 ZIP。构建时项目没有 Git 提交，无法标注源码提交 ID。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.4.0-preview-win-x64.zip | `323D1957422EA9A25704E9830CE1E5FA8B61FDD0B900B674F6EA14E60A828503` |
| GitFlux.exe | `7B912644D64A0B6B32F01FBB0389F8E6F30CF35244C2B1B2D1146ECBC9AE1395` |
| Cargo.lock | `435A47AFD49ADA314160DF749E7E45945C15CA283AC54DBD292FEFF8E73CB2D9` |

## 0.3.0 预览构建记录

2026-12-19，Windows x64 本地便携版，Rust 1.100.1 与 Git for Windows 2.54.0。格式、Clippy 全目标全功能检查、31 项测试及 release 构建通过。独立解压验证包内四个文件与打包目录一致，可执行文件与 release 构建相同。隔离配置下核对多列视图、书签、两个标签的无参数重启和[性能复测](../performance/v030/README.md)。未签名，使用本机 Git。保留 0.1.0 和 0.2.0 预览包。当前工作区仍无版本提交。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.3.0-preview-win-x64.zip | `4F9EDF6283D81E4AE40840ED03C36A261AD72D7E06E2A804595364A2910A5613` |
| GitFlux.exe | `F1071CDB6D7A1280FADD1FB1F1388321573CD0768284BC814A5DF1105A6173D8` |
| Cargo.lock | `0212BEFACB6AA6B4C1A18936AA74F8979859C357853093D90E6F83E2083A17A5` |

## 0.2.0 预览构建记录

2026-12-19 在本机运行格式检查、全功能 Clippy 和 20 项测试，均已通过。Windows x64 包已独立解压，核实可执行程序与 release 构建相同。使用隔离配置打开样本并验证[启动、部分暂存和状态刷新](../performance/v020/README.md)。构建未签名，尚未生成安装程序。0.1.0 的 ZIP 继续保留。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.2.0-preview-win-x64.zip | `540BC4A3DF11F28F772792227E8BAC39994E34996F036AD642B4EFFDFFB7005D` |
| GitFlux.exe | `01CC262F83E3432CE925483EBA1C400977304DABF182C11561C3400236B2C955` |
| Cargo.lock | `BAE086A08B80DF4453297F6A3025A975B60E81DF24A7EA40B873D7788573038F` |

## 0.1.0 预览构建记录

2026-12-19 在本机运行格式检查、全功能 Clippy 和 14 项测试，均已通过。脚本构建默认功能的 x86_64-pc-windows-msvc 程序。解压后比对可执行文件，打开 1 万提交、1 万文件的测试工作树，确认窗口可响应并[记录启动节点](../performance/preview/startup-final.csv)。首个工作区尚未创建版本提交，使用 Cargo.lock 和构建产物摘要标识本次交付。

| 产物 | SHA-256 |
| --- | --- |
| GitFlux-0.1.0-preview-win-x64.zip | `E3AD31900518C7E186FC31A6D3D06356F88B8A6142E5C8A3F59BF7C4BEA8B0EC` |
| GitFlux.exe | `2A2F19C22FFC4D2DA0674DAD9BCAEE71C22B5DA65213191782DD192BDFC4A9F5` |
| Cargo.lock | `50D4516309090B75715FCD1029F588AF744426D826D2109944F24D96DE5CBA4C` |

## M12　生成并验证 Windows 候选安装包

**开发范围**　在 `packaging/windows/` 组织安装配置、界面资源、Git 及辅助工具清单、第三方许可文件和版本信息。生成带版本号和校验值的候选安装包。按实际可用条件记录签名和更新验证状态。

**代码与文档**　在干净 Windows 环境中分别验证无系统 Git 和已安装系统 Git 的场景。检查首次启动、安装升级、失败恢复、卸载和重新安装。在基准机用安装后的构建重跑启动、滚动与内存测试。

**验收方法**　安装后完成打开或克隆测试仓库、部分暂存、提交、推送至隔离远端及恢复冲突。升级保留设置，卸载不删除仓库。归档候选包、校验值、构建步骤、已知限制与验收报告。公开分发另需明确指示。

升级与卸载只处理应用自身安装目录。Git 工作树、用户凭据及用户主动创建的仓库必须保留。
