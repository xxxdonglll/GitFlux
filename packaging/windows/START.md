# GitFlux 0.23.2 · Windows x64

## Language and installation

To switch to English, open 设置 → 外观与差异, select English and save. The AI output language is a separate global preference under Settings → AI. For repository operations, install Git for Windows.

On the welcome screen, open, clone or create a repository. To add another one, choose **File → Add local repository…** or press Ctrl+O and select a trusted Git repository folder. This works from the welcome screen and while another repository is open.

The installer is per user. For a portable installation, extract the entire ZIP to a writable folder and run the top-level GitFlux.exe. Updates are available in Settings → Updates. The uninstaller offers to remove settings and AI credentials by default. Clear that option to keep them. Your repositories and Git credentials are preserved.

For HTTP or HTTPS remotes, click the key icon to the left of the cloud on the repository toolbar. Hover over the key to check the repository name. If the repository has no remotes, click the cloud to add one first. Manual pulls, fetches and pushes also open this dialog for embedded, missing or rejected credentials. Check the address, especially if you push and fetch through different URLs. Saving returns you to confirmation or retries a confirmed operation once. If a push may have reached the server, GitFlux checks the remote ref without repeating the push. Use HTTPS to protect your password or token in transit.

AI is optional. Choose repository access in Settings → AI. Review Settings → Exclusion rules before generating a message. The list starts empty. Commit diffs and related context can include credentials. Full analysis uses more time and tokens. Check progress and review the draft before committing.

For conflicts, choose a locally installed Codex (ChatGPT) or DSH (DeepSeek) under Settings → AI. DSH uses your local sign-in by default and only uses DEEPSEEK_API_KEY if you select it. Switching to the built-in provider requires confirmation and may use a different account.

Conflict resolution can send complete files, both sides, the base and related code to the model, including uncommitted work. Local agents may use their own permissions to run tools or scripts and send results, including complete tables. The built-in fallback handles text only. Use these features only where your project allows it.

Enable **One-click resolution in all trusted repositories** in Settings → AI to allow routine work and configured checks in the rehearsal. This defaults to off. In a trusted repository, verified merge fixes are staged automatically. Resolve outstanding paths manually and choose **Continue Merge** to edit the brief message and commit. Rebase asks once for the batch. When restoring local changes, GitFlux adds a short note to your draft. Requests beyond the authorized scope pause for your decision.

Pulls temporarily protect tracked changes and skip full backups. Press Esc while the cancel button is visible. Settings → Repo & sync lets you enable recovery points before applying AI results to GitFlux pull conflicts. This setting is off by default and applies to all repositories for the current user. If a backup fails, the preview stays open for retry. In History backups → Pull conflict recovery, you can compare saved states, including older pre-pull records. GitFlux checks push status and saves current work separately before restoring. Published or unverifiable changes are view-only.

Unrelated submodules and symlinks do not interrupt AI previews. If a submodule commit or a symlink itself conflicts, apply resolved files first and handle those paths manually. Check the destinations shown before restoring symlinks, especially paths outside the repository.

Open Submodules in the sidebar to inspect, initialize or update them.

## 界面与输出语言

在「设置 → 外观与差异」选择中文或 English 即可预览，保存后生效。取消、关闭或按 Esc 退出设置会恢复原来的语言。所有仓库共用「设置 → AI」中的输出语言，适用于新生成的提交说明和冲突解决记录。

## 安装与修复

安装版仅供当前用户使用。打开 Setup.exe 后，先选择可写的空目录或新文件夹，点击「下一步」。在确认页核对安装位置，选择是否创建桌面和开始菜单快捷方式。两项默认都勾选，可以分别取消。点击「安装」后会显示进度，完成后可直接启动 GitFlux。

再次运行安装向导会沿用原目录。同版本的「覆盖安装」会替换程序文件，「修复安装」只恢复缺失或损坏的文件。两者均保留个人设置和 AI 凭据。要更换位置，请先卸载再重新安装。如需沿用设置，请在卸载时取消勾选清理选项。

使用便携版时，请完整解压到可写目录，双击顶层的 GitFlux.exe。便携版不需要运行安装向导。

## 保存 Git 凭据

打开已有的 HTTPS 仓库，点击工具栏右侧、云朵左边的钥匙图标。悬停可核对仓库名。仓库还没有远端时，先点击云朵添加远端。核对远端地址，输入账号和密码或访问令牌。点击「保存」后先用「获取」验证权限。账号写入本仓库配置，密码或令牌由 Git for Windows 的 `wincred` 存入 Windows 凭据管理器。地址里原有的登录信息会在保存时移除。SSH 仓库继续使用 SSH 密钥。

手动拉取、获取或推送时，若 HTTP 或 HTTPS 地址含登录信息、Git 取不到凭据或登录认证失败，会自动打开「保存 Git 凭据」。推送和获取地址不同的仓库，凭据按实际地址分别保存。建议使用 HTTPS，HTTP 会明文传输凭据。

保存后会回到原确认窗口。若已确认，拉取、获取和推送前的登录检查失败时会自动重试一次。推送结果不确定时，点击「保存并核对推送结果」只读取远端目标，不会再次推送。取消、保存失败或目标变化时停止。后台自动获取失败时会暂停，不会弹窗。

## 卸载与数据清理

关闭 GitFlux 和便携版，在 Windows「已安装的应用」中选择 GitFlux，点击「卸载」。向导依次显示确认、进度和结果。出现占用提示时，请关闭相关程序后点击「重试」。

- **默认勾选「同时删除个人配置和 AI 凭据」。** 将清除设置、仓库列表、更新恢复草稿、Windows 凭据管理器中的 GitFlux DeepSeek API Key，以及本机保存的所有 GitFlux ChatGPT 账号和登录凭据。共用配置的便携版需重新绑定 AI。清理本机数据不会取消订阅。如需撤销远端授权，请先在「设置 → AI」逐个退出账号。
- **取消勾选**即可保留配置和凭据。两种选择都保留仓库、未提交的修改、Git 身份和 Git 登录凭据。
- 脚本可调用 Windows 登记的 `QuietUninstallString`，静默卸载默认保留数据。需要清理时，另加 `--purge-user-data`。请检查进程退出码，非零表示失败。旧版自动更新后，请使用 Windows 卸载入口或登记的命令，直接调用旧启动器无法清理新增的 ChatGPT 凭据。

## 可选的 AI 辅助

- 在「设置 → AI」选择「ChatGPT 订阅 → 使用 ChatGPT 继续」，在系统浏览器中完成授权。登录凭据由当前 Windows 用户加密保存，按需自动续期。也可选择 DeepSeek，使用 Windows 凭据管理器保存 API Key。
- 选择模型和思考强度后点击「保存」。切换模型时自动采用新模型的默认强度。提交说明和冲突解决分别记住上次使用的服务商。
- 在「冲突 Agent」中检测已安装的 Codex（ChatGPT）或 DSH（DeepSeek）。如未安装，请自行安装后重新检测。本版不再内置 Python。DSH 默认复用本机登录，只有选择「环境变量 API Key」时才使用 DEEPSEEK_API_KEY。切换至内置方案前需要确认，可能使用其他账号和额度。
- 暂存文件后点击「AI 生成说明」，展开「分析详情」查看进度和文件覆盖。智能平衡优先生成简短说明。完整分析会增加耗时和 Token 消耗。请求失败自动重试一次，仍失败可在当前会话中继续分析。核对说明后自行提交。
- 在「设置 → AI」选择全局仓库读取权限。在「设置 → 排除规则」配置提交说明的分析模式、路径和敏感内容规则。默认没有排除项，生成说明时不会自动过滤凭据。发送前可在本地预览范围。冲突处理有独立检查。
- 在「设置 → 仓库与同步」信任当前仓库，再到「设置 → AI」开启「在所有已信任的仓库中一键解决冲突」并保存。开关默认关闭。开启后点击「AI 自动解决」，常规操作无需逐项同意。额外权限或范围不明的操作会暂停询问，点「查看详情」可核对原始请求。
- 普通合并自动写回并暂存通过校验的部分，剩余冲突由你处理。点「继续合并」核对简短说明并提交。变基在副本内逐轮预演，最后一次确认，按轮次记录解决摘要。未信任的仓库和关闭一键模式时仍需手动确认应用。
- 拉取合并提交后才恢复原有本地修改。若恢复时再次发生冲突，可再点「AI 自动解决」。解决摘要会追加到当前草稿。无法还原部分暂存时，该文件会回到未暂存列表。推送前请复核结果并测试。
- 本机 Codex 或 DSH 可按自身权限运行脚本或项目工具处理非文本冲突。内置备用方案仅处理文本。脚本输出可能包含完整表格，会按需发送给模型。停止预演无法撤销工具已在副本外执行的操作。
- 生成说明时发送筛选后的拟提交差异和按权限查阅的背景。解决冲突时会向所选服务商发送冲突文件全文、共同基线、双方版本和按需检索的关联代码，可能包含未提交修改。大文件会分段读取，可能增加费用或套餐用量。只在允许发送代码的项目中使用。ChatGPT 额度不足时仅提示并停止请求。
- AI 可修复直接相关的调用方。整合提交时，关联修复随本次整合提交。恢复本地修改时，新增的关联修复留在未暂存列表。
- 在「设置 → 仓库与同步」信任仓库后，可指定仓库外的验证程序和 UnityYAMLMerge.exe，留空关闭。一键模式会运行已配置的检查。未开启时，本机 Agent 会询问是否运行验证程序。缺少必要验证时保留冲突。

## 查看冲突

选中存在文本冲突的文件，左右对照双方版本，点击「查看工作区」可以检查手动编辑的内容。「采用…」会在确认后覆盖整个文件。窗口较矮且仍有冲突时，点击底部「展开提交区」可编辑草稿。

## 文件状态

按 Ctrl+1 进入「文件状态」。点击「列表」或「文件树」直接切换视图，当前模式高亮。左侧「待定的文件」按类型筛选，右侧搜索框按文件名或路径筛选。点文件名可预览差异。

- 「列表」上栏为已暂存文件，下栏为未暂存文件。勾选下栏文件后，点击「暂存」一次暂存所有勾选文件的当前修改。搜索和筛选时，已勾选的文件仍然显示。「全选」或 Ctrl+Shift+A 追加本次匹配的文件，「取消全选」清空勾选。点击上栏文件可查看已暂存改动或取消暂存。文件树中的 Ctrl+Shift+A 暂存所有匹配项。在历史记录、搜索或贮藏页，Ctrl+Shift+A 暂存整个仓库的更改。
- 「文件树」中勾选文件或目录立即暂存，取消勾选立即取消暂存。半选表示部分暂存，右侧可切换「未暂存」和「已暂存」。勾选半选文件或其父目录会补齐剩余修改。
- 在列表或文件树中右键单个文件，选择「打开文件位置」可在资源管理器中选中它。多行高亮、文件已删除或不存在时隐藏此项。
- 在两种视图间切换会保留仍有未暂存修改的勾选项。文件树复选框只反映实际暂存状态。切换仓库时列表勾选会清空。

首次使用或从没有主题设置的旧版本升级时默认开启深色。打开「设置 → 外观与差异 → 全局主题」，选浅色、深色或跟随系统，即可预览。点击「保存」记住选择，点击「取消」或按 Esc 恢复。所有仓库共用主题，下面的字体、字号和差异显示可继续按仓库设置。

顶部菜单与窗口按钮共用一行。拖动中间空白处移动窗口，双击空白处最大化或还原。

从开始菜单或便携包顶层运行 `GitFlux.exe`。在「设置 → 软件更新」检查新版本，点击「立即更新」后将自动校验、安装并重启。本包无 Windows 发布者签名。

安装、启动和软件更新无需 Git。打开仓库、克隆、拉取或提交等操作需要 Git for Windows。已安装 Git 时，可在「设置 → Git 与身份 → Git 程序」中指定可信的 `git.exe` 完整路径，然后重试。

- 选择「文件 → 添加本地仓库…」或按 Ctrl+O，打开本机可信的 Git 仓库目录。首次使用和已打开其他仓库时都可操作。要从远端复制仓库，请选择「克隆」。
- 点击右上角的文件夹图标或按 Ctrl+E 打开当前仓库根目录。
- 左键点击左上角的仓库名切换已打开的仓库。右键可进入「本地仓库与书签」、添加仓库、管理书签、复制路径，也可选择「关闭仓库」「关闭其他仓库」或「关闭所有仓库」。Ctrl+Tab 和 Ctrl+Shift+Tab 循环切换仓库，Ctrl+W 关闭当前仓库。关闭仓库或移除书签会保留本地文件。
- 窗口底部的状态栏显示最近操作、错误和传输进度。点击可查看详细信息、路径和当前分支。
- 点击侧栏「搜索」或按 Ctrl+F 可按作者姓名或邮箱查找提交。点击侧栏底部的「设置」可调整偏好。Alt+F、Alt+R、Alt+A、Alt+T 分别打开「文件」「仓库」「操作」「工具」。方向键切换菜单或选择可用项，自动跳过空组。Enter 执行，Esc 关闭。F1 打开「工具 → 关于 GitFlux」。未打开仓库时可从「工具 → 选项」进入设置。
- F6 和 Shift+F6 在列表和本页输入框间切换。Shift+F10 打开所选文件或提交的菜单。对话框内按 Tab 或 Shift+Tab 切换输入框。无输入框的确认窗口须先将焦点移至确认按钮，再按 Enter。设置窗口用 Ctrl+Tab 切换分类，Ctrl+Enter 保存。
- 提交说明中 Enter 换行，Ctrl+Enter 提交。中文输入法组合期间应用暂停处理提交快捷键。文件列表还支持 Home、End、Page Up、Page Down 和 Shift 连选，在列表下栏按空格可切换勾选。
- 点击工具栏的分支名，在下拉列表中选择本地分支即可切换。在侧栏单击分支查看历史，双击本地分支可确认切换。单击提交查看文件和差异。在提交详情下方可以按文件路径筛选，点击排序按钮切换顺序。这里的筛选不影响工作区。
- 右键本地分支查看提交、上游和已检出的工作树。右键远端分支可设为当前分支的上游，右键当前分支可取消跟踪。右键标签可从该处新建分支或删除本地标签。
- 合并、变基、遴选和回滚中断后，重新打开仓库可回到文件状态。点击「查看冲突」，选中文件后检查两侧来源。变基时第一侧是目标及已重放提交，第二侧是正在重放的原提交。采用一侧会覆盖这个文件，若该侧已删除则移除文件。
- 手动解决时点「外部编辑」，保存、检查冲突标记后点「标记解决」。默认使用 Windows 记事本，可将 GITFLUX_EDITOR 设为可信编辑器的程序完整路径，不带额外参数。检查暂存区后点「继续」。跳过会丢弃当前步骤，中止会放弃当前操作的解决进度。贮藏冲突处理完成后请自行核对原贮藏。
- 左侧分支与远程列表按名称中的斜线分组。单击目录展开或折叠。分组只改变显示。
- 普通变基前请提交或贮藏已跟踪的修改。右键目标本地分支选择「将当前分支变基到此处」，或从菜单输入目标，核对双方提交编号与当前分支独有的提交。预览最多显示最近 200 条，实际处理完整范围。Git 可能跳过等价改动或展开合并历史。请避免改写其他人正在使用的提交。确认后先创建本地历史备份，再针对已预览的提交执行变基。遇到冲突可继续或中止，备份可在「历史备份」中恢复为新分支。
- 修改与删除冲突会标明删除方。符号链接可直接采用一侧，即使工作区以普通文本表示链接也保留索引里的链接类型。子模块冲突只更新父仓库中的引用，不切换或删除子模块目录。「标记解决」记录已检出子模块的 HEAD，请先在子模块内提交合并结果。选择删除后请另行核对 .gitmodules。
- 在「文件状态」底部点击「提交」左侧的「撤销上次提交」，核对当前分支、提交编号和回退目标后确认。也可从当前分支右键菜单进入。每次确认只撤销最新一条，可连续撤销到首次提交。首次提交撤销后仍使用原分支名，可以重新提交。
- 所有本地分支都能撤销未推送的提交，包括纯本地仓库和未设置上游的分支。没有提交、当前提交已出现在远端跟踪分支或冲突未解决时无法撤销。若有远端，请先抓取最新记录。
- 撤销后回到未筛选的列表。上栏显示累计暂存差异，包含原先已暂存的内容。工作区文件保持原样。说明框自动恢复本次撤销的说明，连续撤销只替换未经编辑的自动回填内容，手动输入的草稿继续保留。
- 撤销合并时会退回当前分支合并前的位置，合入内容和冲突解决结果保留在暂存区。重新普通提交不会恢复合并关系。
- 「整理本地提交」按从旧到新的顺序显示。用「上移」「下移」调整顺序，用「压入上一条」合并。核对变更清单中相同序号的各组，再确认。每组使用首条作者，合并说明。旧签名不随新提交转移，按本机 commit.gpgsign 决定是否签名，整理不会运行普通提交钩子。重排依赖支持 merge-tree --merge-base 的 Git，本版使用 Git for Windows 2.54.0 验证。
- 只有压缩和重排要求有远端上游、只领先且可核实的线性提交。未推送判断以本地远端跟踪引用为准，不能识别未抓取的远端变化。请勿同时在其他工具中切换分支或改写历史。完成后可在侧栏「历史备份」选择旧提交，创建一个新分支检查原历史。备份仅保留在本地，不会自动清理。
- 历史页的「所有分支」包含已获取的远程分支，「当前分支」只显示当前分支历史。两种视图均按时间排序并保留合并进来的提交。空心点表示合并，窄窗口将分支和标签放在描述前方。展开提交详情后，点击父提交可跳转，按住 Ctrl 点击父提交可比较该父提交与当前提交。方向键、Page Up、Page Down、Home 和 End 在已加载列表内移动。
- Ctrl+F 搜索。Ctrl+Alt+F 可组合提交说明、作者、相对路径和本地提交日期，日期含首尾两天，格式为 YYYY-MM-DD。Esc 可停止进行中的历史查询，F5 刷新。
- 「文件历史」从所选提交沿文件重命名向前追溯。点「按当前路径搜索」可按原始路径查询。按行审阅会显示当前行号和原行号，点击代码行可定位原提交和文件。
- 按 Ctrl+G 聚焦历史页的「提交 ID」输入框。输入完整 ID 或至少 4 位的唯一前缀，点「跳转」或按回车。临时查看列表外的提交时，点「返回原列表」恢复原筛选和浏览位置。跳转不会切换工作区分支。也可用 GitFlux.exe 仓库路径 --commit 目标SHA 打开指定提交。
- 按住 Ctrl 选择第二条提交，或右键「设为比较基准」后在其他分支或搜索结果选择另一条，点击「与基准比较」。可反向查看差异或退出比较。命令行可在 --commit 目标SHA 后追加 --base 基准SHA。
- 在提交、分支、远端分支和文件上点击右键查看可用操作。「所有分支」或「当前分支」的选择按仓库保存。分栏宽度和高度在松开鼠标后保存。
- 在「未暂存」中可以暂存行或区块，在「已暂存」中可以取消暂存行或区块。按行操作时先在差异左侧拖选行号，替换内容需要同时选中删除行与新增行。
- 「列表」显示完整相对路径，冲突优先，同一状态按路径排列，新增和未跟踪文件排在后面。「文件树」先按目录分组。重复点击当前模式保留滚动位置与勾选。历史记录中的提交详情仍可单独切换文件排序。右键未跟踪的普通文件可按文件、所在目录、同扩展名或文件名通配符忽略。树状视图可右键选择上级目录。确认后向根目录 `.gitignore` 追加规则，不自动暂存。扩展名和 `*`、`?` 规则作用于各层同名文件和目录，包含未显示的条目。已跟踪内容不受影响。
- 在文件树中勾选目录会递归暂存子目录内的所有匹配文件，包括折叠起来的文件。表头复选框作用于全部匹配文件。搜索或筛选时，勾选和取消勾选不改变未匹配文件的暂存状态。提交仍包含所有已暂存文件，包含隐藏项时会再次确认。单击行后可用上下键移动，按 Shift 连选。
- 按住 Ctrl 多选或 Shift 连选。列表下栏可按空格批量勾选，上栏可点击「取消暂存」。可切换并排和统一差异。工具栏的「丢弃」操作只针对当前预览的已跟踪文本文件，普通文本区块下方可单独暂存、取消暂存或请求丢弃。确认后会改写工作区文件，已暂存内容保留。
- 树状视图可右键暂存目录内匹配文件或取消其暂存。冲突文件仍需单独解决。超过 64 个区块、末行缺少换行或涉及重命名、权限变化的文本差异保留顶部区块栏，超过六项时可翻页。末行没有换行符时，替换请同时选中两侧。已暂存重命名或可执行权限变化同时带有文本修改时，按行或区块只改变内容，保留索引中的文件名与权限。纯重命名、纯权限变化、链接和二进制文件按整个文件处理。
- 勾选「修改最后一次提交」会在空白草稿中载入原说明，取消勾选时保留手工编辑的内容。提交前将核对分支、HEAD 和暂存内容，发现外部变更请刷新并重试。
- 单击左侧「贮藏」下的记录可预览文件和差异。「应用」保留贮藏，「弹出」成功后移除贮藏，「删除」仅移除记录。出现冲突先检查工作区，避免重复应用。可运行 `GitFlux.exe 仓库路径 --stash --compact` 以小窗口只读预览最新贮藏。
- 点击底部状态栏展开操作信息。F5 刷新。Ctrl+2 返回历史，Ctrl+F 可按提交信息、作者、文件变化或提交 SHA 搜索。文件变化接受仓库相对路径，支持文件和目录。

## 大文件与子模块

- 在已配置的仓库使用「工具 → 拉取LFS对象」。安装 Git LFS 后可在「选项」检查版本。提交和推送继续使用本机的 LFS 过滤器和钩子。工作区大于 2 MiB 的普通文件显示大小与类型，按整个文件操作。
- 「工具 → 更新子模块」会列出待处理数量和部分目标。核对来源后确认，递归检出父仓库索引指定的提交。请先保留子模块中的个人提交、未跟踪文件和本地改动。取消或出错后先重新检查，已经下载或检出的内容可能保留。

## 选项与外部工具

- 顶部工具栏已移除「命令行模式」按钮。仍可通过「工具 → 命令行模式」或 Ctrl + 反引号启动。

- Ctrl+, 打开选项。更换 Git 路径后重新检测版本并打开当前仓库。用文件状态页提交区的「提交身份」或「工具 → 全局 Git 提交身份」分别修改当前仓库或全局的 Git 姓名和邮箱。清空原有值会移除对应范围的覆盖，修改全局值会影响其他仓库。
- 「外观与差异」可指定界面字体、字号、默认差异模式和起始页。选择全局默认并保存可取消当前仓库的覆盖。
- 「外部工具」填写可信程序完整路径。Ctrl+Alt+E 打开当前路径的工作文件。Ctrl+Alt+D 比较两个临时副本，每侧最多 32 MiB。参数示例为 `--wait --diff {left} {right}`。合并参数应包含 `{base} {local} {remote} {merged}`，按程序要求调整顺序。前三个是临时文件，最后一个是工作文件。请使用等待编辑结束的参数，程序退出后临时文件会被清理。完成后检查实际内容和冲突状态，再标记解决。
- 「仓库与同步」默认不信任仓库，自动获取间隔为 0。信任后可指定远端并设置 1 到 1440 分钟，仅当前仓库生效。忙碌或冲突时跳过本轮。远端地址变化或获取失败后会暂停，核对地址后先关闭保存，再启用。此选项仅控制自动获取和外部工具确认。打开仓库前仍须自行确认 Git 配置、钩子和过滤器可信。

## 远端同步

- 点击工具栏的云朵图标可添加远端。「仓库」菜单可修改地址或移除本地远端配置。移除会删除对应的跟踪引用，服务器仓库保持不变。地址不接受密码、令牌、查询串或片段。HTTPS 使用系统 Git 凭据服务，SSH 使用本机密钥和代理。
- Ctrl+Shift+F 获取选定远端的分支。需要标签时使用「仓库 → 获取分支与标签」。可单独推送指定标签，已有同名标签不会强制覆盖。
- Ctrl+Shift+L 拉取。GitFlux 会自动保护已跟踪文件的修改，并在整合后恢复。可以快进时直接更新，分叉时选择合并或变基。选择「预览变基…」可查看上游目标、本地独有提交和恢复方式。确认前不会改写分支。确认时重新核对分支、上游、地址和工作区，保存本地历史备份后才执行。变基会重新生成本地提交，取消选择会保留已抓取的引用。可从「历史备份」新建恢复分支。冲突可在文件状态中逐项解决、继续或中止。
- 普通拉取会临时保护已跟踪的修改，跳过整仓备份。取消按钮可用时可按 Esc 停止。在「设置 → 仓库与同步」开启「应用 AI 结果前创建恢复点」后，确认应用 GitFlux 拉取冲突的 AI 结果时才会保存完整现场。开关默认关闭，本机当前用户的所有仓库共用。备份失败会保留预演，可在窗口内重试或调整开关。
- 在原分支打开「历史备份 → 拉取冲突恢复」，可查看应用 AI 结果前及旧版「拉取前」的记录。相关提交已推送或无法核实时只能查看差异。恢复前会独立备份当前工作。
- 无关的子模块和符号链接不会中断 AI 预演。若子模块提交或链接本身发生冲突，可先应用已解决项，再手动处理这些路径。恢复前请核对即将重建的链接及其指向，尤其要留意仓库外的目标。
- 在侧栏展开「子模块」查看状态。双击可打开子模块或预览初始化，右键可更新单个子模块或从分组标题递归更新全部。
- Ctrl+Shift+P 推送。首次推送需要选择远端和分支，成功后设置上游。请核对实际地址、分支和对象 ID。仅在确认需要重写历史时使用「仓库 → 受保护推送」。先获取并检查预期远端提交，其他人已推进分支时推送会被拒绝。
- 克隆、获取、拉取的网络阶段及推送期间，底部显示阶段和可用的百分比。点「取消传输」或按 Esc 可请求停止。开始整合工作区后需按 Git 冲突恢复流程处理。中止克隆后先检查目标目录，程序不会自动删除文件。
- 推送中断时先点「核实远端」，也可以在当前仓库的「仓库」菜单核实上次推送。程序只读目标引用。若结果不一致，请获取并比较双方历史。重开仓库后可用 git ls-remote --refs 加实际推送地址和完整目标引用核对。

操作会修改真实仓库。建议先在测试副本中试用。提交草稿保存在进程内，退出前请保存重要内容。托管平台账户、建仓和 PR 操作请在对应网站处理。设置在 `%LOCALAPPDATA%\GitFlux\settings.json`，便携包不含仓库和凭据。
