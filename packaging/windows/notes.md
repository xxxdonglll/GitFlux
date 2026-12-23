## GitFlux 0.22.1 · Windows x64

[下载安装版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.1/GitFlux-0.22.1-win-x64-Setup.exe) · [下载便携版](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.1/GitFlux-0.22.1-win-x64-Portable.zip) · [操作指南](https://github.com/xxxdonglll/GitFlux/blob/v0.22.1/docs/guide.md)

### 简体中文

- **逐点说明冲突处理**　修复本机 Codex 和 DSH 可能把同一文件的多处冲突合成一句话的问题。预览和提交说明会逐点列出双方改了什么、最终怎么处理，以及这样处理的理由。
- **按文件和变基轮次匹配**　同名文件按完整路径区分。同一文件在多轮变基中反复出现冲突时，每条提交只附上对应轮次的说明。
- **保留需要接手的文件**　如果缺少必要说明、同一轮重复报告同一路径，或只给出“合并双方改动”之类的空泛结论，相关文件会保留冲突。可点击「应用已解决项」先应用其他结果。

例如，双方将最低值从 10 分别提高到 15 和 12。如果规则要求满足双方下限，说明中会写明选择 15，因为 12 低于另一侧要求的 15。应用前仍请对照差异核对具体数值。

### English

- **One explanation per conflict.** Fixed an issue where local Codex and DSH agents could summarize several conflicts in one file as a single decision. Previews and commit messages now show what each side changed, the result and the reason for each choice.
- **Notes follow the right commit.** GitFlux matches full paths and rebase steps. If the same file conflicts more than once during a rebase, each commit gets its own notes.
- **Apply other resolved files.** Files stay unresolved if required details are missing, a path is reported twice in one step or the agent only says “merged both changes.” You can apply the other resolved files and finish the rest manually.

For example, two branches raise a minimum from 10 to 15 and 12. If both requirements must hold, the note explains why 15 works and 12 falls short. Review the values against the diff before applying.

### 安装与更新 · Install or update

Windows x64 · [Git for Windows](https://git-scm.com/download/win) · [SHA256SUMS.txt](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.1/SHA256SUMS.txt)

现有用户可在「软件更新」中检查更新。首次安装请选择 Setup，或将 Portable 完整解压到可写目录，运行顶层的 GitFlux.exe。发行包没有 Windows 发布者签名。内置更新会校验 Ed25519 签名和 SHA-256 摘要。

Existing users can check for updates in Settings. For a new installation, choose [Setup](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.1/GitFlux-0.22.1-win-x64-Setup.exe) or extract the entire [Portable ZIP](https://github.com/xxxdonglll/GitFlux/releases/download/v0.22.1/GitFlux-0.22.1-win-x64-Portable.zip) to a writable folder and run the top-level GitFlux.exe. The Windows binaries have no Authenticode publisher signature. In-app updates verify the Ed25519 signature and SHA-256 hashes.
