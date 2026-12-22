# 工程与模块边界

## 当前实现

目前工作区有 28 个包。[Windows 自动更新](auto-update.md)由启动器、签名验证、安装切换与更新服务四个包组成。应用程序位于 `apps/desktop`，窗口装配在 `main.rs`，异步查询和结果版本检查在 `engine.rs`，命令与对话框在 `controls.rs`，键盘路由在 `keyboard.rs`，带目标对象的右键操作在 `context_menu.rs`，主视图在 `views.rs` 和 `views/`。公共样式在 `crates/ui-kit`，图标由 GPUI Kit 内嵌。仓库集成测试位于 `crates/repo-session/tests`。

`crates/platform` 只在全局偏好中保存主题。`apps/desktop/src/appearance.rs` 管理当前选择和系统外观通知，预览独立于持久化配置。切换仓库只应用该仓库的显示设置。实际深浅发生变化时，桌面端更新 `crates/ui-kit/src/palette.rs` 中 UI 线程使用的静态色板、GPUI Kit 控件主题与工具栏缓存，历史图绘制和虚拟行直接读取当前色板。Git 会话和查询不依赖主题。

窗口通过 GPUI Kit 的 `TitleBar` 处理 Windows 窗口边缘和系统按钮。菜单的命中区和下拉菜单共用定位规则，标题栏高度由 `layout.rs` 提供。弹层从标题栏下方开始，在设置对话框打开时仍能拖动窗口。

七个常规模块声明面板和菜单，`features/history` 维护历史列表和图布局进度，`features/workspace` 维护文件展示规则和按路径记录的多选范围。`git-read` 解析提交比较与逐行归属信息，`repo-session` 负责跨分页恢复选中提交。`features/stats` 是按需编译的可插拔只读面板。更复杂的面板目前仍需在桌面端实现绘制和命令分发。下文描述目标职责，独立资源目录、共享 UI 基准和完整插件生命周期尚待实现。

## 0.15.0 的 AI 助手

- [ai-core](../../crates/ai-core/src/lib.rs) 定义连接、凭据、权益和生成接口。[ai-deepseek](../../crates/ai-deepseek/src/lib.rs) 实现固定地址的 DeepSeek 调用。[平台层](../../crates/platform/src/credentials.rs)负责 Windows 凭据读写。
- [features/ai](../../features/ai/src/lib.rs) 只接收受限的差异或冲突快照，负责敏感内容筛选、分段、请求与响应校验。该层无 Git 句柄，模型回复不能指定写入路径。
- [repo-session](../../crates/repo-session/src/assistant.rs) 在写锁内获取快照，释放锁后等待推理，写入前重新核对仓库与磁盘。[拉取记录](../../crates/repo-session/src/pull.rs)跟随工作树，只保存恢复所需状态，重启后不恢复授权。
- [conflict-python](../../crates/conflict-python/src/lib.rs) 负责 Windows 隔离脚本、内置 Python 和快照字节的输入输出。模型工具请求和最终写回由 repo-session 分开管理。
- [桌面端](../../apps/desktop/src/assistant.rs)控制候选草稿、任务取消、进度和恢复入口。[实现与验证](ai.md)列出了支持的冲突类型、异常处理与扩展边界。

## 0.13.0 的拉取与历史界面

- [同步执行层](../../crates/git-cli/src/sync.rs)用 `Divergence` 持有拉取计划、已抓取的目标、双方独有提交数和可选的只读变基预览。合并可直接选，变基必须先生成预览。会话层检查工作区状态并串行执行写入。预览和提交操作都检查本地分支、提交、远端和上游。
- [变基执行层](../../crates/git-cli/src/rebase.rs)复用普通变基路径。拉取额外在同一次引用事务内核对上游跟踪引用和原分支，再创建或校验历史备份。执行使用已核对的目标提交。其他进程仍可能在事务结束后写入仓库，遇到冲突保留操作现场与备份。
- [历史行文本缓存](../../apps/desktop/src/history_labels.rs)按行位置复用 128 个槽位，通过不可变行对象的弱引用、日期和邮箱显示模式校验命中。超长文本绕过缓存，缓存不会阻止历史行内容释放。提交详情从 Git 单独读取提交者，缓存核算包含新增字段。
- 滚动基准用 PresentMon 的实际显示时间，验收脚本分开检查滚动轨迹、窗口状态和帧间隔。大仓库内存复测可用 `-RepeatViews`，往返切换页面时要求每次都收到列表和差异下一帧事件。

## 0.12.0 的交互与显示

- [键盘事件](../../apps/desktop/src/keyboard.rs)先检查当前窗口、焦点与组合输入，再处理菜单、对话框和列表。快捷键和鼠标复用命令及右键目标。输入框保留剪贴板和文本移动行为。[输入回归](../../apps/desktop/src/diagnostics/input.rs)只在显式开启计时并选择 ime 场景时运行，模拟按键只发往当前 GPUI 窗口。
- [详情文件](../../apps/desktop/src/detail_files.rs)复用[文件列表](../../features/workspace/src/browser.rs)的匹配和排序规则，维护独立输入和排序。1500 项起在后台计算，等待 25 毫秒合并快速输入。新提交或更新筛选时丢弃过期计算结果。工作区、提交和比较均在原始数据上按下标选择。
- [区块解析](../../features/workspace/src/patch.rs)记录原文件和目标文件的行号，删除整段时以原文件为准。桌面端只渲染当前差异对应的操作，保留预览版本检查，最终写入仍由仓库层核实原始补丁。
- [布局](../../apps/desktop/src/layout.rs)只计算逻辑尺寸和像素对齐。[显示器变化](../../apps/desktop/src/monitor.rs)终止旧拖动、关闭失效菜单，按新的工作区调整普通窗口。Win32 句柄、任务栏和负坐标屏幕约束留在平台条件编译内，Git 模型没有窗口依赖。

## 0.11.0 的新增边界

- [分支目录](../../features/refs/src/tree.rs)把本地和远程引用投影到同一虚拟列表。目录折叠按分组和完整前缀记录，叶节点持有原引用下标，检出和右键操作仍使用完整名称。绘制单行时无需重新拆分整棵树。
- [忽略规则](../../crates/git-model/src/ignore.rs)供预览与执行共用。真正写入前由 [Git 命令层](../../crates/git-cli/src/ignore.rs)核实文件仍未跟踪，以原换行格式追加规则。工作区模块不持有文件句柄。
- [仓库会话](../../crates/repo-session/src/operations.rs)负责变基前的状态检查和确认时重新核对。普通变基使用 `Action::Rebase(Arc<RebasePlan>)`。[执行层](../../crates/git-cli/src/rebase.rs)钉住目标提交，在引用事务内核对源分支并保存恢复引用。与其他 Git 客户端之间没有覆盖整个变基过程的全局锁。
- [补丁选择](../../crates/git-cli/src/selection.rs)只从重新核对过的差异创建索引补丁，保留末行标记。已暂存重命名或权限变化使用当前路径构造仅含内容的补丁，工作区丢弃仍走独立检查。
- [特殊冲突](../../crates/git-cli/src/resolve.rs)按索引阶段的模式和对象编号处理。子模块只更新父仓库索引。符号链接即使在工作区显示为普通文件，选择一侧仍保存 Git 链接对象。外部编辑与合并能力由 `Unmerged` 判定。

## 0.10.0 的新增边界

- [工具栏](../../apps/desktop/src/views/toolbar.rs)独立为 GPUI 视图。操作可用状态、仓库模式、计数或缩放变化时更换视图，工具栏依据窗口宽度分配两侧操作。历史图的直线段对齐物理像素，斜线继续使用路径绘制。
- `apps/desktop/src/layout.rs` 负责逻辑尺寸到物理像素的对齐。保存用户拖动后的期望值，窗口缩小时只改变当前显示值。侧栏过滤复用索引，作者筛选沿用历史查询和旧请求取消逻辑。
- `apps/desktop/src/diagnostics.rs` 驱动隔离的文件选择、连续滚动、设置页和缩放回归。仅在显式开启计时且能在指定目录创建新跟踪文件时生效。窗口截图和进程树采样由 `tools/` 下的 Windows 脚本执行。
- `git-read/src/windows_scan/directory.rs` 封装 Win32 目录枚举和异常记录回退。`repo-session/src/recent_history.rs` 负责单个会话的历史首批结果与失效。`git-read/src/packed_page.rs` 只处理能确定排序和标记的历史首读，异常情况回到 Git。以上读取模块均不依赖 GPUI。具体条件见[读取边界](git.md)。

## 0.9.0 的模块分工

- [工作流清单](../../crates/git-cli/src/workflows.rs)读取 Git LFS 对象与子模块状态。[工作流模块](../../features/workflows/src/lib.rs)生成中文预览与指针摘要。[桌面入口](../../apps/desktop/src/assets_workflow.rs)负责确认和传输进度。清单复核及写锁规则见[Git 核心引擎](git.md)。
- [设置模块](../../features/settings/src/lib.rs)注册命令、设置页与间隔约束。[平台层](../../crates/platform/src/preferences.rs)负责全局和仓库配置解析、路径校验及外部程序参数。[桌面选项](../../apps/desktop/src/options.rs)维护未保存的草稿、Git 版本验证和定时任务，界面与身份编辑分别在 `options/panel.rs` 和 `options/identity.rs`。
- [工具输入](../../crates/repo-session/src/tools.rs)按 Git 对象生成临时副本，只在准备输入时占用仓库锁。[外部工具入口](../../apps/desktop/src/external.rs)先确定用户所选文件，再检查仓库信任与工具配置。工具在后台运行，临时目录由调用方持有至退出。外部合并后的状态以再次读取的索引为准。

## 0.7.0 的模块分工

- [git-model](../../crates/git-model/src/sync.rs) 定义同步请求与合并、变基选项。[features/remotes](../../features/remotes/src/lib.rs) 注册菜单和快捷键，按跟踪关系预选远端并说明操作影响。多个远端中无法确定唯一跟踪目标时由用户选择。
- [git-cli 的目标解析](../../crates/git-cli/src/sync.rs) 生成只读确认对象。它保留选定远端、解析后的实际地址、目标引用、本地对象及可选的远端预期值。执行前重新生成并核对。普通推送不会因为配置开启跟随标签而额外发送标签。
- [传输层](../../crates/git-cli/src/transport.rs) 处理标准流、阶段与取消。[repo-session](../../crates/repo-session/src/sync.rs) 在仓库写锁内复核分叉、脏文件和操作状态。查询上次推送只读远端。工作区冲突继续由原有恢复模块处理。
- [桌面同步界面](../../apps/desktop/src/sync.rs) 保管确认对象和当前任务。传输期间每隔 75 毫秒检查进度，只在变化时通知界面。上一次推送的核实信息属于当前打开的仓库，切换或关闭后清空。完整处理步骤见 [Git 同步和中断恢复](git.md)。

## 0.6.0 的模块分工

- `features/history/src/query.rs` 负责查询条件、日期检查和分页大小。`git-read/src/history.rs` 解析提交、父节点和当时的文件名，校验缩写 SHA。`git-read/src/blame.rs` 解析来源路径和行号。搜索与比较沿用只读命令及取消令牌。
- `git-history` 维护未闭合的父提交轨道。桌面端只把当前轨道复制给下一页的后台任务。新页布局随结果一起移交，失效结果按代号丢弃。绘制可见行时用 Arc 共享线段。
- `apps/desktop/src/navigation.rs` 维护定位起点、原列表和比较基准。仓库切换时全部重置。原列表最多保留一份。当前列表首批 200 条，接近末尾时每次追加 400 条，已加载行保留到切换条件。极深连续滚动仍需观察内存。
- `git-read/src/windows_scan.rs` 实现 Windows 大索引的完整工作区读取。每个 `Repository` 共享一份只读索引解析结果。普通 Git 查询、目录增量和提交前复核都保持独立。详见[读取条件](git.md)与[复测](../performance/v060/README.md)。

## 0.5.0 的模块分工

- `git-model/src/operations.rs` 定义分支、冲突各阶段、可编辑提交范围和分组。模型不依赖桌面窗口。分组只保存原提交下标。
- `features/refs/src/history_edit.rs` 控制提交排序、压缩、重置和冲突两侧的名称。桌面端 `history_edit.rs` 用虚拟列表预览和确认，`conflicts.rs` 管理文件与操作入口。外部编辑器由 `platform` 打开。
- `repo-session/src/operations.rs` 在同仓库写锁内复查当前状态。Git 命令和提交树构造分别在 `git-cli/src/resolve.rs`、`rewrite.rs`、`write.rs`。详细规则见[写入与恢复](git.md)。
- `repo-session/src/scope.rs` 合并文件事件，`git-read/src/status.rs` 合并局部结果，`apps/desktop/src/engine.rs` 管理取消、完整复核和界面刷新。不同目录、索引事件、冲突或范围不明时使用完整读取。

## 0.4.0 的模块分工

- `git-read/src/status.rs` 解析 Git porcelain v2 输出，提取分支、提交和暂存对象。提交前由 `repo-session` 在仓库写入队列内重新核对。
- `features/workspace` 负责目录可见范围与差异统计。`apps/desktop/src/commit.rs` 负责修改上次提交时的草稿保护、输入法检查和确认流程。
- `git-model::StashEntry` 保存当时的编号和对象 ID。`repo-session` 复用历史详情与差异缓存读取跟踪文件和额外的未跟踪文件。`views/stash.rs` 负责展示与操作确认，`git-cli` 核验目标并应用或删除。

## 文件状态、历史与仓库切换的模块分工

- [单次撤销](../../apps/desktop/src/undo.rs)在后台判断远端跟踪分支是否包含当前提交。按钮、仓库菜单和分支右键菜单共用预览与确认。确认后由 `repo-session` 串行执行，[Git CLI](../../crates/git-cli/src/undo.rs) 复核目标、冲突和远端跟踪记录，将本地备份与分支回退放在一次引用事务中。首次提交只删除当前分支引用，保留符号 HEAD 和索引。多提交整理沿用原来的上游及线性历史限制。
- [文件状态工具栏](../../apps/desktop/src/views/files.rs)通过「列表」与「文件树」按钮直接切换布局。只有切换到另一种视图时才重建行，保留筛选、搜索、勾选和折叠记录。工作区沿用默认状态顺序，历史详情单独管理排序。
- [列表模式](../../apps/desktop/src/views/files/pending/panes.rs)将同一份状态快照投影为两个独立滚动的虚拟列表。两侧各自筛选、排序、定位和显示差异。下栏同时显示筛选命中项和仍被勾选的路径。两侧都有修改的同一文件可各占一行。
- [勾选集合](../../features/workspace/src/checks.rs)按工作区路径保存选择，独立于行高亮与 Git 暂存状态。一次勾选不启动 Git。点击「暂存」从最新快照收集明确路径，经一次批量写入更新索引。状态刷新只保留仍可暂存的路径，仓库关闭或切换时清空。切换视图不写入索引。
- [文件树模式](../../features/workspace/src/browser.rs)按当前路径合并 Git 暂存区和工作区的变更，保留两侧各自的状态码和重命名前路径。匹配任一侧的旧路径也可以找到该文件。目录按完整路径分量排序，目录行记录筛选后、折叠前的连续范围及暂存数量。勾选批量发送明确的文件路径，不把目录本身交给 Git。提交前用实际显示的暂存数量检查隐藏项。
- [文件树复选框和标签](../../apps/desktop/src/views/files/pending.rs)按暂存状态显示全选、半选或空选，冲突文件禁用复选框。点击行和 Ctrl、Shift 多选只影响预览或所选路径。未暂存和已暂存分别使用原始变更读取差异，切换时清掉旧选行并丢弃迟到的结果。历史详情和贮藏文件仍使用独立的只读列表。
- `apps/desktop/src/file_browser.rs` 管理输入和刷新时序。达到 2,000 个变更路径时在后台构建列表，连续调整视图时合并 32 毫秒内的输入。结果仅能交付给同一代的文件页。GPUI 按可见范围绘制行。
- `features/history` 定义搜索范围，`git-read` 负责解释查询和读取 Git 输出。`repo-session/src/preview.rs` 按工作树缓存提交详情与差异。大小边界见[引擎说明](git.md)。
- `platform::Preferences` 通过 `tabs` 保留已打开的仓库顺序，另存活动仓库、书签和最近记录。[工具栏下拉列表](../../apps/desktop/src/context_menu/picker.rs)分别读取已打开的仓库和本地分支，打开时固定列表内容。`features/repositories` 用上级目录区分同名仓库。切走后保留路径和进程内草稿，停止监听该仓库。

## 规划目录

```text
GitFlux/
├─ Cargo.toml                 工作区成员与共享依赖
├─ Cargo.lock                 锁定可复现的依赖组合
├─ README.md                  构建、运行与文档入口
├─ apps/desktop/              启动、窗口与模块装配
├─ crates/
│  ├─ git-model/              Git 数据类型和错误
│  ├─ git-cli/                Git 命令、工具链和进程管理
│  ├─ git-read/               状态、对象及差异查询
│  ├─ git-history/            历史遍历和分支图布局
│  ├─ repo-session/           仓库状态、后台任务与缓存
│  ├─ extension-api/          命令、面板与服务接口
│  ├─ ui-kit/                 GPUI 通用控件及样式
│  └─ platform/               系统适配和凭据服务
├─ features/                  工作区、历史、远程等功能模块
├─ assets/                    图标、主题和语言资源
├─ docs/                      架构、对标、测试和扩展文档
├─ tests/                     共享用例、测试数据与界面基准
├─ tools/                     测试仓库生成与性能测试工具
└─ packaging/windows/         Windows 安装与发布配置
```

建议按上面的职责组织代码。独立测试、跨功能复用或需要隔离依赖时，再把职责拆成独立 crate。小型控件留在所属模块。根目录的 `tests/` 存放共用数据和测试计划，可执行测试归属具体的 Cargo 包或工作区内的测试工具。

# 模块如何协作

| 谁发起 | 依赖哪些接口 | 哪些细节留在模块内部 |
| --- | --- | --- |
| `apps/desktop` | 注册各功能模块，组装仓库服务和平台实现 | 窗口生命周期、启动顺序、应用级快捷键冲突处理 |
| `features/*` | 通过 `extension-api` 发命令和查询，通过 `ui-kit` 创建视图 | 每个功能的选择、焦点和交互状态。功能间通过命令协作 |
| `extension-api` | 只引用 `git-model` 等基础类型 | 提供标识、请求、结果、取消和事件接口，隔离具体渲染器和 Git 库类型 |
| `repo-session` | 实现仓库服务，调度 `git-read`、`git-history` 与 `git-cli` | 缓存版本、文件事件合并、冲突写入排队、切换仓库后的过期结果处理 |
| `git-history` | 使用 `git-read` 提供的提交和父节点批次 | 排列分支与连线，保存批次交界处的连线状态，输出与像素无关的行和轨道 |
| `git-read` 与 `git-cli` | 使用 `git-model`，按需调用指定版本的 Git | 读取加速与兼容回退、参数编码、进度、错误分类及子进程回收 |
| `ui-kit` 与 `platform` | 界面层接入 GPUI 和 GPUI Kit，平台层封装操作系统服务 | 样式、缩放、窗口行为、文件管理器、系统凭据和外部工具启动 |

**依赖检查建议。** 在持续集成中检查 Cargo 依赖关系。仓库引擎、图布局、扩展接口不引入 GPUI，功能模块不直接执行 Git 命令。扩展接口先服务于内置模块，未来独立插件的运行环境与二进制兼容性另行评估。

## 功能如何分组

| 功能目录 | 保留的功能与后续职责 |
| --- | --- |
| `features/repositories` | 新建、添加、克隆、书签、最近仓库、仓库会话恢复和工作树切换 |
| `features/workspace` | 状态与差异、行和区块暂存、撤销、提交、单条贮藏、常用忽略规则及冲突处理 |
| `features/history` | 历史图、提交详情与比较、搜索、筛选、文件历史、逐行追溯与跳转 |
| `features/refs` | 分支与标签、检出、合并、普通变基、拣选、回滚、撤销未推送提交、压缩与重排 |
| `features/remotes` | 通用 Git 地址、抓取、拉取、推送、跟踪关系、分叉处理、认证提示与取消 |
| `features/workflows` | 保留 Git Flow 版本检测、LFS 对象拉取和子模块递归更新，处理工具缺失和失败恢复 |
| `features/settings` | 身份、Git 路径、编辑器与终端、界面与差异显示、自动抓取和仓库默认值 |

本表定义目标职责。0.3.0 已有能力全部保留，覆盖率按精简后的里程碑清单计算。所有托管平台均通过通用 Git 地址访问。系统 Git 和本机凭据服务负责 SSH 或 HTTPS 认证。提交身份由 Git 配置管理，本地仓库可离线使用。

# 两个检验边界的例子

## 快速切换仓库

用户在仓库 A 打开大型差异，随即切到仓库 B。`repo-session` 用仓库标识、工作区标识和请求序号区分结果。旧的只读请求可取消，已经到达的过期结果不能替换 B 的界面。

同一仓库的不同工作树各自保留暂存区和文件状态，共享引用变化时通知相关工作树。对可能已写入的操作先重读实际状态，再决定下一步，避免自动重复提交。

## 新增一个内置面板

用测试面板注册一条命令和一个面板标识。用户打开时按批请求数据，关闭时释放订阅。验证未打开面板时没有额外的全仓扫描，卸下测试模块后原有命令和快捷键保持可用。

# 文档如何随代码维护

| 入口 | 何时更新 | 需要留下的证据 |
| --- | --- | --- |
| `README.md` 与 `docs/README.md` | 构建条件或开发入口改变 | 新环境可复现的步骤、文档索引 |
| `docs/architecture/` 与 `docs/architecture/decisions/` | 模块依赖、缓存策略或关键选型改变 | 依赖关系、理由、替代方案及验证结果 |
| `docs/parity/` | 新增或调整对标功能 | 参考版本、入口、前置状态、缩放、截图、预期仓库结果和对应测试 |
| `docs/performance/` | 负载、测量方法或性能表现改变 | 样本生成方法、机器与构建信息、原始测量、回归比较 |
| `docs/extensions/` | 扩展接口或示例改变 | 最小模块示例、生命周期、兼容性与自动测试 |
| `docs/release/` | 安装、更新或分发方式改变 | 工具链清单、安装验证和恢复方法 |

建议用同一编号串联操作、测试与文档。例如 `STAGE-001` 对应“同一文件两处改动，只暂存其一”。检查界面两份差异、索引内容和提交结果后，才能把该项标为通过。
