<div align="center">

**简体中文**　·　[English](README.en.md)

<img src="apps/desktop/assets/gitflux-128.png" width="64" height="64" alt="GitFlux">

# GitFlux

**面向大型仓库的 Windows Git 客户端**

按行拆分提交，让 **ChatGPT 或 DeepSeek** 起草提交说明、协助解决冲突，并记下每个文件的处理方式。

[![下载安装版 EXE](docs/showcase/download-setup.svg)][setup] [![下载便携版 ZIP](docs/showcase/download-portable.svg)][portable]

Windows x64 · [v0.19.0][release] · [SHA-256][sums] · [MIT](LICENSE)

</div>

![GitFlux 中文界面。search.rs 同时出现在已暂存和未暂存列表中，右侧显示已暂存的分页调整，下方可用 DeepSeek 生成提交说明。](docs/showcase/files.png)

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

历史记录按页加载，提交图只绘制可见部分。可以沿一行代码追溯到原始提交，临时查看其他分支上的提交后回到原列表。切换仓库时，每个仓库各自保留本次会话的提交草稿。

![GitFlux 的分支图、标签和提交列表。选中的提交把搜索结果上限从 80 提高到 120，下方同步显示代码差异。](docs/showcase/history.png)

- **撤销未推送的提交**　改动回到暂存区，未暂存的工作仍保留。原提交有历史备份，可恢复到新分支。
- **沿用本机 Git 配置**　写入和同步由本机 Git 执行，继续使用已有的 SSH、凭据助手和签名配置。

GitFlux 使用 Rust 和 GPUI 构建。[Git 引擎设计](docs/architecture/git.md) · [v0.15.0 历史性能报告](docs/performance/v0150/README.md)

<details>
<summary><strong>更多界面</strong>　AI 服务与输出语言、外观与差异、软件更新</summary>

![AI 设置中可选 ChatGPT 订阅或 DeepSeek，当前输出语言为 English。](docs/showcase/ai.png)

![中文界面的外观与差异设置，支持主题预览和按仓库配置。](docs/showcase/settings.png)

![GitFlux v0.19.0 的软件更新页，包含 GitHub 项目入口。](docs/showcase/software-update.png)

</details>

## 发行与文档

仓库操作需要 [Git for Windows](https://git-scm.com/download/win)。安装版和便携版支持应用内更新，更新时校验 Ed25519 签名与 SHA-256 摘要。发行包暂未使用 Windows 发布者证书签名。

[发布说明][release] · [安装与卸载](packaging/windows/START.md) · [操作指南](docs/guide.md) · [源码构建](docs/README.md#从源码构建) · [开发手册](docs/README.md) · [反馈问题](https://github.com/xxxdonglll/GitFlux/issues)

[setup]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/GitFlux-0.19.0-win-x64-Setup.exe
[portable]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/GitFlux-0.19.0-win-x64-Portable.zip
[release]: https://github.com/xxxdonglll/GitFlux/releases/tag/v0.19.0
[sums]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/SHA256SUMS.txt
