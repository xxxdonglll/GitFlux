<div align="center">

<img src="apps/desktop/assets/gitflux-128.png" width="64" height="64" alt="GitFlux">

# GitFlux

**面向大型仓库的 Windows Git 客户端**

**简体中文**　·　[English](README.en.md)

按行拆分提交，让 **ChatGPT 或 DeepSeek** 起草提交说明、协助解决冲突，并记下每个文件的处理方式。

[![下载安装版 EXE](docs/showcase/download-setup.svg)][setup] [![下载便携版 ZIP](docs/showcase/download-portable.svg)][portable]

Windows x64 · [v0.19.3][release] · [SHA-256][sums] · [MIT](LICENSE)

</div>

![GitFlux 中文界面。search.rs 同时出现在已暂存和未暂存列表中，右侧显示已暂存的分页调整，下方可用 DeepSeek 生成提交说明。](docs/showcase/files.png)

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

## 让 AI 写清这次提交改了什么

同一个 `search.rs` 里，分页调整已经暂存，输入防抖的修改还留在工作区。**AI 为这次提交起草说明时，只会看到已暂存的差异。** 大段变更可以分段归纳，已有的手写草稿也会保留。

- **按任务选 AI**　提交说明和冲突处理分别记住上次使用的服务，支持 ChatGPT 订阅和 DeepSeek API。
- **用团队的语言写提交**　界面与 AI 输出独立设置。用中文查看差异，也能生成英文提交说明和冲突解决记录。
- **连续审阅**　按行或区块暂存时，文件列表和当前差异保持可见，直到新内容就绪。

## 冲突解决后，留下可复核的记录

两个分支分别把每页条数改成 32 和 16。除了对照双方差异，AI 还能结合共同基线，按需查找调用方、定义和测试，帮助判断改动会影响哪些代码。

![GitFlux 并排展示 main 和 feature/compact 对分页大小与结果上限的不同修改，顶部显示 DeepSeek 冲突处理入口。](docs/showcase/conflict.png)

手动合并、变基、遴选或回滚遇到文本冲突时，GitFlux 暂存通过检查的解决结果，逐文件记录处理方式。**你可以复核差异、编辑说明，再决定何时继续。** 恢复本地修改或应用贮藏时，记录会追加到当前仓库的提交草稿。

> AI 功能可选。生成说明会向所选服务发送拟提交差异。处理冲突还可能发送冲突文件全文、三方版本和关联代码，包括未提交的修改。[查看数据范围与恢复机制](docs/guide.md#生成说明和处理冲突)

## 跨分支追溯代码，保留当前工作进度

可以沿一行代码追溯到原始提交，临时查看其他分支上的提交后回到原列表。切换仓库时，每个仓库各自保留本次会话的提交草稿。

![GitFlux 的分支图、标签和提交列表。选中的提交把搜索结果上限从 80 提高到 120，下方同步显示代码差异。](docs/showcase/history.png)

**撤销未推送的提交**　改动回到暂存区，未暂存的工作仍保留。原提交有历史备份，可恢复到新分支。

**[保存 Git 凭据](docs/guide.md#为当前仓库保存-git-凭据)**　点击仓库工具栏右侧的钥匙即可为当前仓库保存凭据。手动拉取、获取或推送时遇到登录问题，保存凭据后即可继续。若推送可能已生效，GitFlux 会核对远端结果，避免重复推送。

## 技术栈与核心优势

- **Rust + GPUI**　提交历史按页加载，滚动时只绘制可见区域内的分支和连线。
- **混合 Git 引擎**　Rust 在后台扫描工作区，切换查询时取消过期读取。暂存、提交和同步交给本机 Git，沿用已有的凭据、SSH 与签名配置。
- **可选 AI 接入**　ChatGPT 和 DeepSeek 共用一套接口，提交说明和冲突处理可以分别选择服务。浏览历史、查看差异和暂存都在本地完成。

<details>
<summary><strong>更多界面</strong>　AI 服务与输出语言、外观与差异、软件更新</summary>

![AI 设置中可选 ChatGPT 订阅或 DeepSeek，当前输出语言为 English。](docs/showcase/ai.png)

![中文界面的外观与差异设置，支持主题预览和按仓库配置。](docs/showcase/settings.png)

![GitFlux v0.19.0 的软件更新页，包含 GitHub 项目入口。](docs/showcase/software-update.png)

</details>

## 发行与文档

要打开电脑上已有的 Git 仓库，选择「文件 → 添加本地仓库…」或按 Ctrl+O，然后选择仓库目录。

仓库操作需要 [Git for Windows](https://git-scm.com/download/win)。安装版和便携版支持应用内更新，更新时校验 Ed25519 签名与 SHA-256 摘要。发行包暂未使用 Windows 发布者证书签名。

[发布说明][release] · [安装与卸载](packaging/windows/START.md) · [操作指南](docs/guide.md) · [源码构建](docs/README.md#从源码构建) · [开发手册](docs/README.md) · [反馈问题](https://github.com/xxxdonglll/GitFlux/issues)

[setup]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.3/GitFlux-0.19.3-win-x64-Setup.exe
[portable]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.3/GitFlux-0.19.3-win-x64-Portable.zip
[release]: https://github.com/xxxdonglll/GitFlux/releases/tag/v0.19.3
[sums]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.3/SHA256SUMS.txt
