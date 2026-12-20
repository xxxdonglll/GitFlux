## GitFlux 0.18.0 · 青墨 · Windows x64

- **工作区更紧凑。** 常用 Git 操作集中在一行。单仓库时点击左上角仓库名即可访问书签和添加仓库，打开第二个仓库后自动显示标签栏。
- **历史与文件状态。** 提交图、分支标签和代码差异使用新配色。展开提交详情可查看父提交。列表仍然先勾选再暂存，文件树仍然勾选即暂存。
- **冲突双方并排对照。** 对支持预览的文本文件，点击「查看工作区」即可核对手动修改。「采用…」会在确认后覆盖整个文件。窗口较矮时可以展开或收起提交区。
- **设置按类别导航。** 在「外观与差异」预览浅色、深色或跟随系统，单独设置各仓库的字体和差异布局。

[历史记录](https://github.com/xxxdonglll/GitFlux/blob/v0.18.0/docs/showcase/history.png) · [文件状态](https://github.com/xxxdonglll/GitFlux/blob/v0.18.0/docs/showcase/files.png) · [冲突对照](https://github.com/xxxdonglll/GitFlux/blob/v0.18.0/docs/showcase/conflict.png)

### 安装和更新

- 已有 0.14.4、0.15.0、0.16.0 或 0.17.0 的用户，请从开始菜单或便携包顶层启动 GitFlux。看到新版提示后点击「查看 → 立即更新」，也可在「设置 → 软件更新」手动检查。校验通过后会自动安装并重启。
- 首次使用或从更早预览版升级，请下载 Setup.exe，或将 Portable.zip 完整解压到可写目录，运行顶层 GitFlux.exe。

安装包暂未使用受信任的 Windows 发布者证书。可用 SHA256SUMS.txt 核对下载文件。应用内更新会验证 Ed25519 签名和 SHA-256 摘要。
