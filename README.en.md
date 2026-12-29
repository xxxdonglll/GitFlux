<div align="center">

<img src="apps/desktop/assets/gitflux-128.png" width="64" height="64" alt="GitFlux">

# GitFlux

**A Windows Git client for large repositories**

[简体中文](README.md)　·　**English**

Stage individual lines and let **ChatGPT or DeepSeek** draft your commit message. Let AI resolve merge conflicts and make the final commit yourself.

[![Download the Windows installer](docs/showcase/en/download-setup.svg)][setup] [![Download the portable ZIP](docs/showcase/en/download-portable.svg)][portable]

Windows x64 · [v0.23.2][release] · [SHA-256][sums] · [MIT](LICENSE)

</div>

| In GitFlux | What you can do |
| --- | --- |
| **AI commit messages** | Review a draft based on the proposed changes and see which files the model examined. |
| **AI conflict resolution** | Enable one-click resolution in trusted repositories. Apply verified merge fixes automatically and finish outstanding conflicts manually. |
| **Pull conflict recovery** | Pulls temporarily protect tracked changes. In Settings → Repo & sync, turn on recovery points before applying AI results for all repositories (off by default). [History backups](docs/guide.md#恢复拉取前或应用-ai-结果前的状态) retains older pre-pull records. Restoring a point first saves your current work separately. |
| **Submodules** | Check status, open, initialize and update submodules from the sidebar. |
| **Large repositories** | Read history while the working tree is scanned. Refreshing 20,000 loaded entries in a million-commit repository took **377 ms** at the median in [earlier benchmarks](#performance-on-large-repositories). |
| **Undo local commits** | Step back one unpushed commit at a time. Your changes return to staging and unstaged edits stay intact. |

![The file view shows staged and unstaged edits in search.rs and a diff for the selected changes.](docs/showcase/en/files.png)

## Draft a message from the changes you staged

Two edits share `search.rs`. The pagination change is staged and the debounce change is still in the working tree. Generate a draft for the pagination change. Depending on your access settings, the model can read related code for context.

- **Balanced** is the default for concise drafts. **Full analysis** checks for missed eligible changes before combining the results. It takes more time and uses more tokens.
- **Progress and coverage** show the current stage, elapsed time, files covered and token usage when available. GitFlux retries a transient failure once. You can resume in the same session if it fails again.
- **Choose a provider for each task.** Set the AI output language independently of the interface. For supported Excel workbooks, GitFlux compares sheets locally and sends summaries only.

## Let AI resolve conflicts, then commit when ready

Configure **Codex (ChatGPT)** or **DSH (DeepSeek)** in Settings → AI. Supported versions can reuse your existing local sign-in. [Setup and billing details (Chinese)](docs/guide.md#在-windows-x64-上配置冲突-agent).

One branch sets the page size to 32. The other sets it to 16. The model can check the common base, callers and tests before proposing a resolution. Track the current round, file and latest activity as GitFlux rehearses a multi-step rebase in isolation.

![The conflict view compares pagination changes on main and feature/compact.](docs/showcase/en/conflict.png)

Unrelated submodules and symbolic links no longer block previews for ordinary files. If a submodule or link itself conflicts, resolve it manually after applying the other results. Recovery points preserve the link itself. You can review the destination before restoring it.

**Reduce approval prompts.** Trust the project in repository settings, then enable **One-click resolution in all trusted repositories** in Settings → AI and save. For merges, GitFlux stages verified resolutions, leaves unresolved paths for you and adds a short summary to the message. Choose **Continue Merge** to review and commit. A rebase still asks once before replaying the verified rounds. The setting defaults to off and never applies to untrusted repositories.

Local Codex or DSH agents can use project tools to inspect Excel and other binary files. These tools run with the agent's own permissions and can send complete worksheets to the model. The built-in fallback handles text only.

> AI is optional. Choose repository access in Settings → AI. Exclusion rules apply only to commit messages and start empty. Diffs and context may contain credentials. Resolving conflicts can send entire files, the base, both sides and uncommitted code to your provider. [Data scope and recovery details (Chinese)](docs/guide.md#生成说明和处理冲突)

## Undo unpushed commits

Forgot a file? Choose **Undo last commit** and confirm the branch and commit ID. Stage the missing file and commit again. GitFlux restores the message, preserves handwritten drafts and keeps a history backup of the original commit.

Undo multiple local commits one at a time. GitFlux checks local remote-tracking references to determine whether a commit was pushed. Fetch first if you have a remote. [Undo and recovery guide (Chinese)](docs/guide.md#撤销与整理本地提交)

## Performance on large repositories

Refreshing 20,000 loaded commits in a repository with 1 million commits took **377 ms** at the median, down from **847 ms**. In a repository with 200,000 tracked files, staging one file and refreshing status took **302 ms**.

| Operation | Before | After | Time saved |
| --- | ---: | ---: | ---: |
| Refresh 20,000 loaded commits | 847.44 ms | 376.84 ms | **55.5%** |
| Stage one file and refresh status | 370.68 ms | 302.16 ms | **18.5%** |
| Unstage one file and refresh status | 367.87 ms | 309.35 ms | **15.9%** |
| Switch branches and refresh status | 450.73 ms | 366.20 ms | **18.8%** |
| Launch to first frame showing 10,100 changes | 464.54 ms | 432.52 ms | **6.9%** |

<sub>Preview of the changes shipped in v0.19.2 · Windows 11 · Ryzen 5 5600X · 32 GB. Percentages compare median times for two builds based on v0.19.1 on the same machine. The first four rows measure the repository engine. The last includes desktop rendering. Sample counts per build were 6, 6, 6, 12 and 10, respectively.</sub>

[Full comparison (Chinese)](docs/performance/preview-0191/README.md) · [Medians and P95](docs/performance/preview-0191/distribution.csv)

<details>
<summary>v0.19.0 benchmarks · Unitystation, startup, resource use and other operations</summary>

With **155,492 tracked files** in [Unitystation](https://github.com/unitystation/unitystation), the first page of history appeared in **294 ms** and the full working tree status was ready in **756 ms** (medians). You can browse commits while the scan continues in the background.

| Time from process start | Median | P95 |
| --- | ---: | ---: |
| Interactive window · 10k files | 169 ms | 180 ms |
| First history page · 1M commits¹ | 243 ms | 257 ms |
| First history page · Unitystation | 294 ms | 334 ms |
| List of 10,100 changes · 200k tracked files | 867 ms | 890 ms |

A diff with 1,000 added lines appeared in **67 ms** in the 10k-file repo. After saving 100 files in the warmed-up large working tree, the change list updated in **122 ms** from the last save. Both values are medians.

| Repository | Idle / peak memory | Startup / idle CPU |
| --- | ---: | ---: |
| 10k files | 20.1 / 38.6 MiB | 3.54% / 0.13% |
| 1M commits¹ | 18.5 / 29.0 MiB | 1.88% / 0.16% |
| Unitystation | 45.9 / 92.3 MiB | 12.78% / 0.13% |
| 200k tracked files | 39.2 / 78.6 MiB | 11.41% / 0.08% |

<sub>v0.19.0 · Windows 10 · i5-12400F · 32 GB · NVMe. Each latency has 30 samples. Three separate runs measured the process tree’s private working set and share of total CPU capacity. Peak memory is the highest sample. Startup CPU covers the first 2 seconds. ¹ The 1M-commit fixture has 4 files and a Git commit-graph.</sub>

**Staging, branch switching, search and commit jumps**

| Action in an open repository | Median | P95 |
| --- | ---: | ---: |
| Stage one file · 10k files | 153 ms | 165 ms |
| Stage one file · Unitystation | 748 ms | 773 ms |
| Switch back to the original branch · Unitystation, 16 files changed | 1,354 ms | 1,405 ms |
| Search for `#999` with many recent matches · 1M commits | 75 ms | 90 ms |
| Jump to commit 500,000 · 1M commits | 133 ms | 168 ms |

[Full benchmark report and raw data](docs/performance/v0190/README.en.md)

</details>

## Trace changes across large repositories

Trace a line to its original commit, inspect a commit on another branch and return to your place. Each repository keeps its own commit draft while you switch projects during a session.

![GitFlux shows branches, tags and commit history above the selected diff, which raises the search result limit from 80 to 120.](docs/showcase/en/history.png)

**Save Git credentials.** Use the key on the repository toolbar to save credentials for the current repository. If a manual pull, fetch or push needs a sign-in, save your credentials to continue. If the push may already have succeeded, GitFlux checks the remote to avoid sending it twice.

## Technology and design

- **Rust + GPUI.** GitFlux loads history in pages. As you scroll, it draws only the visible part of the commit graph.
- **Rust and local Git.** Background scans keep the working tree up to date. A new query cancels outdated reads. Staging, commits and sync use your Git installation and its existing credentials, SSH and signing settings.
- **Optional AI providers.** A common interface lets you choose ChatGPT or DeepSeek separately for commit messages and conflicts. Browsing history, reviewing diffs and staging files stay local.

<details>
<summary><strong>More screenshots</strong> · Welcome, exclusion rules, AI settings, appearance and updates</summary>

![GitFlux v0.20.0 welcome screen with actions for opening, cloning and creating repositories.](docs/showcase/en/welcome.png)

![Exclusion rules, analysis modes and local preview.](docs/showcase/en/rules.png)

![AI repository access and provider settings.](docs/showcase/en/ai.png)

![Appearance and diff settings in English with theme previews and repository overrides.](docs/showcase/en/settings.png)

![GitFlux update settings with a link to the GitHub project.](docs/showcase/en/software-update.png)

</details>

## Distribution and resources

To open an existing Git repository, choose **File → Add local repository…** or press Ctrl+O, then select the repository folder.

Repository operations require [Git for Windows](https://git-scm.com/download/win). Both the installer and portable edition support in-app updates verified with Ed25519 signatures and SHA-256 hashes. The Windows binaries have no Authenticode publisher signature.

[Release notes][release] · [Installation notes](packaging/windows/START.md#language-and-installation) · [User guide (Chinese)](docs/guide.md) · [Build from source](docs/README.md#build-from-source) · [Report an issue](https://github.com/xxxdonglll/GitFlux/issues)

[setup]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.2/GitFlux-0.23.2-win-x64-Setup.exe
[portable]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.2/GitFlux-0.23.2-win-x64-Portable.zip
[release]: https://github.com/xxxdonglll/GitFlux/releases/tag/v0.23.2
[sums]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.23.2/SHA256SUMS.txt
