# 拉取冲突恢复验证记录

> 本文记录旧版自动创建「拉取前」恢复点时的测试结果，供历史对照。当前版本的普通拉取跳过整仓快照，应用 AI 结果前的恢复点由全局开关控制。

适用于 Windows x64 的 GitFlux 桌面端。入口和操作步骤见[操作指南](../guide.md#恢复拉取前或应用-ai-结果前的状态)。本轮在临时目录创建工作副本、协作副本和本地裸仓库。AI 回答和 Agent 行为使用模拟输入。没有调用真实模型账号，也没有向用户仓库的远端写入。

## 复现

从仓库根目录运行下列命令。专项用例在 [sync/recovery.rs](../../crates/repo-session/tests/sync/recovery.rs)，底层测试仓库在 [sync.rs](../../crates/repo-session/tests/sync.rs)。单项复现时，把第一条命令的筛选词替换为下表中的函数名或其中一段即可。

```powershell
cargo test --offline --release --locked -p repo-session --test sync ai_pull::recovery -- --nocapture --test-threads=3
cargo test --workspace --offline --release --locked --all-features -- --test-threads=6
cargo clippy --workspace --offline --release --locked --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
cargo build --offline --release --locked -p gitflux
```

本轮专项测试 14 项全部通过。工作区回归的同步测试组为 86 项通过、1 项按配置跳过。专项测试额外包含两条分支分别清理和 Windows 文件独占两个用例。Clippy 严格检查、格式检查和 Windows Release 构建均通过。

## Windows 桌面操作

在临时仓库准备三轮变基冲突，第一次应用前两轮，第二次应用第三轮。使用独立配置和诊断构建从 `pull-recovery` 场景打开历史记录。通过窗口消息选择最近一次「查看差异」并点击「确认备份并恢复」。诊断事件依次出现 `recovery_list_ready`、`recovery_ready`、`recovery_restored`。

- 恢复后 `git status --short` 显示 `UU base`。索引包含第 1、2、3 阶段，变基的 `msgnum` 和 `end` 均为 3。HEAD 对应第二次提交，第一、二次提交均在历史中。
- 在同一临时仓库手工编辑第三轮的文件并暂存，执行 Git 的变基继续操作。回到 `main` 后，主线按时间顺序为 `upstream → one → two → three`。上游之外刚好 3 次提交，测试远端分支没有移动。
- 此项核对了操作回调和真实 Git 状态。隐藏窗口截图全黑，无法凭该截图验收排版、缩放或颜色。诊断入口直接打开弹窗，侧栏入口未做鼠标逐级点选。

## 24 项验收对照

“部分”表示已经验证表内列出的内容，末列另列未实测的边界。故障复现均应在临时仓库中进行。

| 编号 | 用例筛选词 | 输入、预期和实测 | 范围 |
| --- | --- | --- | --- |
| 01 | `merge_reopens` | 合并后新增本地提交、运行 Git GC、重开并恢复。冲突阶段、文件字节和 MERGE_MSG 与起点相同，能中止合并。 | 部分，手动完成合并未单列测试 |
| 02 | `separate_confirmations`、`rebase_reopens` | 分两次应用三轮变基，依次恢复第二次、第一次确认前和拉取前。HEAD、阶段和说明与对应位置一致。另测重新调用模拟 AI 完成变基。 | 通过，另见桌面操作 |
| 03 | `restored_local_conflict` | 先创建旧贮藏，再拉取并引发恢复本地修改冲突。重开后恢复冲突，手工处理并继续。HEAD 和旧贮藏不变，文件保留手改内容。 | 通过 |
| 04 | `pull_start_preserves`、`merge_reopens` | 同文件先暂存再编辑，另有删除和新文件。索引、工作区分别取回，已获取的上游位置保留。 | 部分，未单列重命名恢复 |
| 05 | `pull_start_preserves`、`merge_reopens` | 比较中文和空格路径、空文件、CRLF、二进制新文件的字节。已跟踪且匹配忽略规则的文件恢复，未跟踪且被忽略的文件保留后来的编辑。 | 通过，二进制按字节比对 |
| 06 | `clean_pull_large_files`、`fast_forward_restores` | 干净快进不建历史组或恢复引用，带本地修改的无冲突拉取不影响旧贮藏。 | 部分，未模拟拉取开始时磁盘写满 |
| 07 | `restore_and_discard`、`stale_preview_protects` | 丢弃预演和外部手改会阻止旧预演写回。 | 部分，未逐项断言所有放弃路径的记录数量 |
| 08 | `separate_confirmations`、`pull_start_preserves` | 两次确认共 3 个恢复点、1 组，纯手动处理只有拉取前 1 个点。 | 通过 |
| 09 | `separate_confirmations`、`merge_reopens` | 用同名目录阻止第二次确认写入，原记录、HEAD 和冲突索引不变。解除占位后可完成，再次打开能恢复。合并用例另运行 Git GC。 | 通过 |
| 10 | `retains_three_groups`、`restored_local_conflict` | 连续拉取上游新提交，早期记录仍可恢复，仅恢复本地修改的冲突没有虚构本地提交。 | 通过 |
| 11 | `pushed_or_unknown`、`external_push_on_another_branch` | 直接推送或推到另一分支再推进远端，整组只读。观察到推送后删除远端分支并重开仍只读。篡改预览的只读原因也无法写回。 | 通过 |
| 12 | `pushed_or_unknown` | 临时移走测试裸仓库模拟不可达，再改变远端地址。仍可查看差异，先前的可写预览被拒绝。 | 部分，未注入真实网络超时或鉴权失败 |
| 13 | `merge_reopens` | 追加两次提交。恢复前预览包含两笔，恢复后历史备份引用和父提交均可读，未自动重放。 | 部分，未手点创建分支 |
| 14 | `merge_reopens`、`restored_local_conflict` | 从独立备份取回部分暂存、删除、新二进制和说明。原贮藏未改变。 | 部分，未在多个关联工作树同时操作 |
| 15 | `ignored_collision`、`windows_locked_file`、`pull_start_preserves` | 忽略文件同名占位、校验损坏、Windows 独占打开、预览后编辑。写入前拒绝，文件和分支保持不变。 | 部分，未模拟卷写满或目录联接替换 |
| 16 | `separate_confirmations`、`rebase_reopens` | 恢复前后两次确认的说明和索引，验证用户和模拟 AI 可分别接手。 | 通过，另见桌面操作 |
| 17 | `pull_start_preserves`、`separate_confirmations` | 恢复拉取时的分支、暂存区和工作文件，无残留拉取日志。上游跟踪信息仍可见。 | 部分，未覆盖另一工作树同步编辑 |
| 18 | `interrupted_write` | 构造未清理的恢复标记、外部索引锁和外部编辑。已完成的现场只清理标记，外部锁保留，手动确认保留当前状态后备份仍可查看。 | 部分，模拟中断记录，未逐条指令断电 |
| 19 | `pushed_or_unknown`、`interrupted_write` | 桌面走通差异预览与确认。仓库层测试只读、重新检查及中断保留。 | 部分，未覆盖全部弹窗状态的视觉检查 |
| 20 | `retains_three_groups`、`branches_keep_separate` | 默认 3 组，第 4 次完成才淘汰最早一组。另一仓库仍默认 3。两条分支各限 1 组，活动拉取期间保留旧记录。 | 通过 |
| 21 | `retains_three_groups` | 调低前查看清理清单。在目标目录插入外来文件，保存失败且原设置与所有组不变。移除占位后改为 1 再升到 5，独立备份可预览。 | 通过 |
| 22 | `ai_pull::recovery` | 合并、变基、恢复本地修改、部分应用、重开和后续提交均有实际 Git 仓库验证。 | 部分，各方向分别覆盖，未全排列组合 |
| 23 | `receipt_failure`、`interrupted_write`、`pushed_or_unknown` | 模拟推送收据写入失败，已完成的推送报告成功并附提示。旧预览不能绕过只读保护，外部索引锁未被删除。 | 通过，另跑工作区回归 |
| 24 | `clean_pull_large_files` | 大文件恢复后逐字节一致。恢复组没有再复制完整大文件。检查本地存储和核实远端的命令路径。 | 部分，未抓包，未量化 UI 帧率、清理后整个对象库占用 |

## 资源对照

在本机单独运行资源用例，同一生成方式创建 2,000 个小源码文件和 32 MiB 的二进制文件。对照从 `9830071` 提取 `repo-session` 源码，复用本地其他依赖，用相同的测试仓库准备和计时逻辑运行。两边各一次采样，仅用于发现量级变化。拉取耗时包括本地测试远端传输和 Git 操作，冲突路径截至进入冲突状态，不含用户操作或 AI 生成。

| 操作 | 原仓库会话实现 | 加入恢复点后 |
| --- | ---: | ---: |
| 无冲突快进拉取 | 2.749 秒 | 2.772 秒 |
| 恢复本地修改时发生冲突 | 2.597 秒 | 5.398 秒 |
| 查看差异与核实本地测试远端 | — | 0.867 秒 |
| 备份并恢复拉取前状态 | — | 2.652 秒 |

本次一组记录的私有文件总长为 738,275 字节，未计 Git 对象、独立工作备份和文件系统分配开销。干净快进跳过工作树快照。可能发生冲突时会扫描工作文件，文件数量、过滤器、大型未跟踪文件和网络延迟都会影响用时。独立工作备份不随每分支保留数量清理。

```powershell
$env:GITFLUX_RECOVERY_BENCH = "1"
try {
    cargo test --offline --release --locked -p repo-session --test sync clean_pull_large_files -- --nocapture
} finally {
    Remove-Item -LiteralPath Env:GITFLUX_RECOVERY_BENCH
}
```

## 大仓库拉取与取消

[合成拉取用例](../../crates/repo-session/tests/sync/pull_progress.rs)在临时目录中初始化本地裸仓库和两个工作副本。每轮从零生成 34,743 个跟踪文件，包括嵌套目录下的 CRLF 源文件和一个 32 MiB 的二进制文件。带修改的用例有 47 项修改、1 项删除和 241 个各 1 MiB 的新文件。第二次上游修改与本地代码重叠，验证还原本地修改时能保留冲突。

```powershell
cargo test --offline --locked --release -p repo-session --test sync large_generated_pull -- --ignored --nocapture --test-threads=1
```

对照使用同一个用例与本次改动前的工作树构建，Windows x64 Release 模式。每列从准备好测试数据后开始计时，包括本地 Git 传输和合并。进入冲突后停止计时，不包含用户处理时间。

| 场景 | 首轮优化前 | 首轮优化后 | 顺序复测优化前 | 顺序复测优化后 |
| --- | ---: | ---: | ---: | ---: |
| 无本地修改的快进 | 5.89 秒 | 5.77 秒 | 4.71 秒 | 5.14 秒 |
| 携带本地修改，成功还原 | 30.36 秒 | 20.24 秒 | 23.21 秒 | 19.02 秒 |
| 携带本地修改，进入冲突 | 12.61 秒 | 8.19 秒 | 10.29 秒 | 7.48 秒 |

首轮有其他构建任务运行。顺序复测先运行旧版，再运行新版。Windows 记录的测试进程总读取量从 1681.5 MiB 降至 1133.1 MiB，包含合成数据准备和各测试步骤，不计 Git 子进程。恢复点占用均约 249.6 MiB。 两次采样会受文件系统缓存和后台负载影响，不能用来推算具体仓库的耗时。

取消用例在已经读到文件数据后发起取消，核对 HEAD、索引、已跟踪文件、未跟踪文件、既有贮藏和临时目录，再执行同一次拉取并验证本地内容。另有测试覆盖取消与保存同时发生、已被占用的临时目录、混合换行、内容与索引不一致、删除文件和子模块。桌面自动化使用独立临时配置和本地远端，中文和英文各验证了一次备份中取消及重试。

## 数据与保护边界

- [恢复记录](../../crates/repo-session/src/recovery.rs)保存在当前工作树的 Git 管理目录。原始未提交文件可能含敏感内容，请按本地源码的保护标准管理。工作备份未加密，不进入正常的 AI 请求。Git 引用用于防止所需对象被回收，镜像整个仓库时应另行留意私有引用。
- [远端核实](../../crates/git-cli/src/recovery.rs)检查已配置端点、分支、标签和可达历史，必要时获取缺失历史。恢复不会推送。通过外部工具推送后又在 GitFlux 观察到之前删除的远端记录，单靠当前引用无法证明其过去是否存在。已观察到的推送继续按已发布处理。
- [写入与中断处理](../../crates/repo-session/src/recovery/restore.rs)在覆盖前核对预览和备份，写入过程中记录意图。多个文件与 Git 元数据无法一次原子替换。若中断后现场与起点、目标均不符，需先核对，不会自动重放。
- 工作树路径中含有符号链接或 Windows 重解析点、非标准 Git 操作、子模块指针不一致等情况会限制恢复。子模块自己的工作文件不属于父仓库的恢复范围。
