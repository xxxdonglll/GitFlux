<div align="center">

<img src="apps/desktop/assets/gitflux-128.png" width="64" height="64" alt="GitFlux">

# GitFlux

**面向大型仓库的 Windows Git 客户端**

**简体中文**　·　[English](README.en.md)

按行暂存代码，用 **ChatGPT 或 DeepSeek** 生成提交说明。合并有冲突时，先看 AI 的解决方案，再决定是否应用。

[![下载安装版 EXE](docs/showcase/download-setup.svg)][setup] [![下载便携版 ZIP](docs/showcase/download-portable.svg)][portable]

Windows x64 · [v0.23.1][release] · [SHA-256][sums] · [MIT](LICENSE)

</div>

| 在 GitFlux 里 | 你可以这样做 |
| --- | --- |
| **AI 自动生成提交说明** | 从暂存改动起草说明，查看哪些文件已分析，核对后再提交。 |
| **AI 自动解决冲突** | 本机 Agent 在 Git 副本里预演，逐文件审阅差异，确认后可只应用已解决的部分。 |
| **拉取冲突恢复** | 普通拉取只临时保护已跟踪的修改。在「设置 → 仓库与同步」可为所有仓库开启应用 AI 结果前的恢复点，默认关闭。[历史备份](docs/guide.md#恢复拉取前或应用-ai-结果前的状态)保留旧版「拉取前」记录，恢复前会另存当前工作。 |
| **子模块管理** | 在[侧栏](docs/guide.md#子模块)查看状态，打开、初始化或更新子模块。 |
| **快速浏览大仓库** | 扫描工作区时就能查看历史。百万提交仓库刷新已加载的 2 万条记录，中位耗时 **377 ms**。[历史实测](#大仓库性能) |
| **快速撤销提交** | 逐条撤销未推送的提交，代码回到暂存区，未暂存的修改保持原样。 |

![GitFlux 文件状态页。search.rs 同时包含已暂存和未暂存的修改，右侧展示选中部分的差异。](docs/showcase/files.png)

## 让 AI 写清这次提交改了什么

同一个 `search.rs` 里，分页调整已经暂存，输入防抖的修改还在工作区。点「AI 生成说明」，GitFlux 以拟提交的差异为准。AI 可以按读取权限查阅相关代码，背景信息只用于理解本次改动。

- **智能平衡**默认生成简短说明。遇到跨文件改动，可切换到**完整分析**，在汇总前补齐遗漏的可分析差异。完整分析会增加耗时和 Token 消耗。
- **分析详情**显示当前阶段、等待时间、文件覆盖和可用的 Token 用量。临时请求失败后自动重试一次，仍失败可在当前会话中继续。
- **独立设置**允许为提交说明和冲突处理分别选择服务。可以使用中文界面生成英文说明。对常规 Excel 配置表，GitFlux 在本地比较后只发送摘要。

## AI 自动解决冲突，应用前逐项检查

在「设置 → AI → 冲突 Agent」中配置 **Codex（ChatGPT）** 或 **DSH（DeepSeek）**，可以复用受支持的本机登录。[查看配置和计费说明](docs/guide.md#在-windows-x64-上配置冲突-agent)。

假设两个分支分别把每页条数改成 32 和 16。AI 可以结合共同基线、调用方和测试检查影响，在 Git 副本中预演解决方案。冲突窗口展示最新反馈、耗时和待答复的授权请求，你可以随时停止。

![GitFlux 对照 main 和 feature/compact 的分页改动。](docs/showcase/conflict.png)

**逐点核对，再确认写回。** 每个冲突点分别列出双方改了什么、最终怎么处理和原因。GitFlux 会将这些记录追加到对应轮次的提交说明。缺少必要说明的文件会保留冲突。点击「应用已解决项」可先应用其他结果，剩余冲突手动接手。多轮变基只应用从起点连续核对通过的轮次。

无关的子模块和符号链接不会打断普通文件的预演。若它们本身发生冲突，GitFlux 会列出需手动处理的路径。恢复点保存符号链接本身，恢复前可核对链接指向。

本机 Agent 可以使用自己的工具处理 Excel 和其他非文本文件。这些工具可能访问预演副本外的文件，放弃预演无法撤销这些外部操作。

> AI 功能可选。仓库读取权限在「设置 → AI」中调整。「设置 → 排除规则」只影响提交说明，默认列表为空。未排除的凭据可能随差异或背景发送。处理冲突时可能发送完整文件、三方版本、未提交代码和脚本解析出的整张表格。[查看数据范围与恢复机制](docs/guide.md#生成说明和处理冲突)

## 快速撤销未推送的提交

发现漏了一个文件？点击「撤销上次提交」，核对分支和提交编号后确认。原改动回到暂存区，补上漏掉的文件即可重新提交。GitFlux 会恢复原提交说明并保留手写草稿，也能从历史备份恢复原提交。

可以连续撤销多条本地提交。GitFlux 通过本地远端跟踪引用判断提交是否已推送，有远端时请先抓取最新记录。[查看撤销与恢复步骤](docs/guide.md#撤销与整理本地提交)

## 大仓库性能

在有 100 万次提交的仓库中，刷新已加载的 2 万条历史记录，中位耗时从 **847 ms** 降到 **377 ms**。在跟踪 20 万个文件的仓库中，暂存一个文件并更新状态约需 **302 ms**。

| 操作 | 优化前 | 优化后 | 耗时减少 |
| --- | ---: | ---: | ---: |
| 刷新已加载的 2 万条历史 | 847.44 ms | 376.84 ms | **55.5%** |
| 暂存一个文件并更新状态 | 370.68 ms | 302.16 ms | **18.5%** |
| 取消暂存并更新状态 | 367.87 ms | 309.35 ms | **15.9%** |
| 切换分支并更新状态 | 450.73 ms | 366.20 ms | **18.8%** |
| 启动至显示 10,100 项变更 | 464.54 ms | 432.52 ms | **6.9%** |

<sub>v0.19.2 所含优化的预览版对比 · Windows 11 · Ryzen 5 5600X · 32 GB。两版均基于 v0.19.1，按同机中位耗时计算降幅。前四项为仓库引擎耗时，最后一项计至桌面文件列表首帧。每版各测 6、6、6、12、10 次。</sub>

[完整对照报告](docs/performance/preview-0191/README.md) · [中位数和 P95](docs/performance/preview-0191/distribution.csv)

<details>
<summary>v0.19.0 实测 · Unitystation、启动、资源占用和更多操作</summary>

[Unitystation](https://github.com/unitystation/unitystation) 有 **155,492 个跟踪文件**。GitFlux 在后台扫描工作区时就能显示提交记录。启动后，历史首屏和完整文件状态的就绪时间中位数分别为 **294 ms** 和 **756 ms**。

| 从桌面进程启动算起 | 中位数 | P95 |
| --- | ---: | ---: |
| 1 万文件 · 窗口可操作 | 169 ms | 180 ms |
| 百万提交 · 历史首屏¹ | 243 ms | 257 ms |
| Unitystation 历史首屏 | 294 ms | 334 ms |
| 20 万文件 · 10,100 项变更就绪 | 867 ms | 890 ms |

仓库打开后，在 1 万个文件中选中一个文件，显示新增 1,000 行的差异用时 **67 ms**。在 20 万个跟踪文件的工作区预热后批量保存 100 个文件，从最后一次保存到列表更新用时 **122 ms**。两项均为中位数。

| 仓库 | 空闲 / 峰值内存 | 启动 / 空闲 CPU |
| --- | ---: | ---: |
| 1 万文件 | 20.1 / 38.6 MiB | 3.54% / 0.13% |
| 百万提交¹ | 18.5 / 29.0 MiB | 1.88% / 0.16% |
| Unitystation | 45.9 / 92.3 MiB | 12.78% / 0.13% |
| 20 万文件 | 39.2 / 78.6 MiB | 11.41% / 0.08% |

<sub>v0.19.0 · Windows 10 · i5-12400F · 32 GB · NVMe。耗时各测 30 次。资源另测 3 次，统计进程树私有工作集与整机 CPU 占比。峰值为采样最大值，启动 CPU 取前 2 秒均值。¹ 百万提交样本启用 Git commit-graph，仅含 4 个文件。</sub>

**暂存、分支切换、搜索和跳转的实测数据**

| 已打开仓库中的操作 | 中位数 | P95 |
| --- | ---: | ---: |
| 1 万个文件 · 暂存一个文件 | 153 ms | 165 ms |
| Unitystation · 暂存一个文件 | 748 ms | 773 ms |
| Unitystation · 切回原分支（16 个文件变化） | 1,354 ms | 1,405 ms |
| 100 万次提交 · 搜索近期高频文本 `#999` | 75 ms | 90 ms |
| 100 万次提交 · 跳转到第 50 万次提交 | 133 ms | 168 ms |

[完整性能报告与原始数据](docs/performance/v0190/README.md)

</details>

## 跨分支追溯代码，保留当前工作进度

可以沿一行代码追溯到原始提交，临时查看其他分支上的提交后回到原列表。切换仓库时，每个仓库各自保留本次会话的提交草稿。

![GitFlux 的分支图、标签和提交列表。选中的提交把搜索结果上限从 80 提高到 120，下方同步显示代码差异。](docs/showcase/history.png)

**[保存 Git 凭据](docs/guide.md#为当前仓库保存-git-凭据)**　点击仓库工具栏右侧的钥匙即可为当前仓库保存凭据。手动拉取、获取或推送时遇到登录问题，保存凭据后即可继续。若推送可能已生效，GitFlux 会核对远端结果，避免重复推送。

## 技术栈与核心优势

- **Rust + GPUI**　提交历史按页加载，滚动时只绘制可见区域内的分支和连线。
- **混合 Git 引擎**　Rust 在后台扫描工作区，切换查询时取消过期读取。暂存、提交和同步交给本机 Git，沿用已有的凭据、SSH 与签名配置。
- **可选 AI 接入**　ChatGPT 和 DeepSeek 共用一套接口，提交说明和冲突处理可以分别选择服务。浏览历史、查看差异和暂存都在本地完成。

<details>
<summary><strong>更多界面</strong>　欢迎页、排除规则、AI 设置、外观与更新</summary>

![GitFlux v0.20.0 欢迎页提供添加、克隆和创建仓库三个入口。](docs/showcase/welcome.png)

![排除规则页可切换分析模式、添加规则并在本地预览。](docs/showcase/rules.png)

![AI 设置中的仓库读取权限、服务商和原始思考强度档位。](docs/showcase/ai.png)

![中文界面的外观与差异设置，支持主题预览和按仓库配置。](docs/showcase/settings.png)

![GitFlux 的软件更新页，包含 GitHub 项目入口。](docs/showcase/software-update.png)

</details>

## 发行与文档

要打开电脑上已有的 Git 仓库，选择「文件 → 添加本地仓库…」或按 Ctrl+O，然后选择仓库目录。

仓库操作需要 [Git for Windows](https://git-scm.com/download/win)。安装版和便携版支持应用内更新，更新时校验 Ed25519 签名与 SHA-256 摘要。发行包暂未使用 Windows 发布者证书签名。

[发布说明][release] · [安装与卸载](packaging/windows/START.md) · [操作指南](docs/guide.md) · [源码构建](docs/README.md#从源码构建) · [开发手册](docs/README.md) · [反馈问题](https://github.com/xxxdonglll/GitFlux/issues)

[setup]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.1/GitFlux-0.23.1-win-x64-Setup.exe
[portable]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.1/GitFlux-0.23.1-win-x64-Portable.zip
[release]: https://github.com/xxxdonglll/GitFlux/releases/tag/v0.23.1
[sums]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.1/SHA256SUMS.txt
