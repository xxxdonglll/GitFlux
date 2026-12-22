<div align="center">

<img src="apps/desktop/assets/gitflux-128.png" width="64" height="64" alt="GitFlux">

# GitFlux

**A Windows Git client for large repositories**

[简体中文](README.md)　·　**English**

Stage by line. **ChatGPT or DeepSeek** can draft commit messages, resolve conflicts and document the result.

[![Download the Windows installer](docs/showcase/en/download-setup.svg)][setup] [![Download the portable ZIP](docs/showcase/en/download-portable.svg)][portable]

Windows x64 · [v0.19.3][release] · [SHA-256][sums] · [MIT](LICENSE)

</div>

![GitFlux shows search.rs in both panes. The diff shows the staged pagination changes, with DeepSeek available to draft a commit message.](docs/showcase/en/files.png)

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

## A message that matches the commit

Two edits share `search.rs`. The pagination changes are staged. The new debounce interval is still in the working tree. **The AI draft covers only the staged changes.** GitFlux can summarize large diffs in sections and keeps your handwritten draft intact.

- **Choose a provider per task.** GitFlux supports ChatGPT subscriptions and the DeepSeek API. It remembers separate choices for commit messages and conflict resolution.
- **Write in your team’s language.** Set the interface and AI output languages independently. Review code in Chinese and keep commit messages and resolution notes in English.
- **Keep your place.** When you stage lines or hunks, the file list and current diff stay visible until the new data is ready.

## Review how each conflict was resolved

One branch sets the page size to 32. The other sets it to 16. GitFlux shows both versions side by side. For text conflicts, AI can check the common base and look up callers, definitions and tests to see how a change affects other code.

![The conflict view compares pagination limits on main and feature/compact. The toolbar offers to resolve the conflict with DeepSeek.](docs/showcase/en/conflict.png)

During a manual merge, rebase, cherry-pick or revert, GitFlux stages resolutions that pass its checks and records what changed in each file. **Review the diff, edit the notes and decide when to continue.** When applying a stash or restoring local edits, GitFlux appends the notes to the current repository’s commit draft.

> AI is optional. Message generation sends the proposed diff to your provider. Conflict resolution may also send complete files, the base and both sides of a conflict, and related code, including uncommitted changes. [Data scope and recovery details (Chinese)](docs/guide.md#生成说明和处理冲突)

## Trace changes across large repositories

Trace a line to its original commit, inspect a commit on another branch and return to your place. Each repository keeps its own commit draft while you switch projects during a session.

![GitFlux shows branches, tags and commit history above the selected diff, which raises the search result limit from 80 to 120.](docs/showcase/en/history.png)

**Undo unpushed commits.** Changes return to the staging area, your unstaged edits stay intact, and a backup lets you recover the original commit on a new branch.

**Save Git credentials.** Use the key on the repository toolbar to save credentials for the current repository. If a manual pull, fetch or push needs a sign-in, save your credentials to continue. If the push may already have succeeded, GitFlux checks the remote to avoid sending it twice.

## Technology and design

- **Rust + GPUI.** GitFlux loads history in pages. As you scroll, it draws only the visible part of the commit graph.
- **Rust and local Git.** Background scans keep the working tree up to date. A new query cancels outdated reads. Staging, commits and sync use your Git installation and its existing credentials, SSH and signing settings.
- **Optional AI providers.** A common interface lets you choose ChatGPT or DeepSeek separately for commit messages and conflicts. Browsing history, reviewing diffs and staging files stay local.

<details>
<summary><strong>More screenshots</strong> · AI providers and output language, appearance and diffs, updates</summary>

![AI settings with ChatGPT subscription and DeepSeek options and a separate output language.](docs/showcase/en/ai.png)

![Appearance and diff settings in English with theme previews and repository overrides.](docs/showcase/en/settings.png)

![GitFlux v0.19.0 update settings with a link to the GitHub project.](docs/showcase/en/software-update.png)

</details>

## Distribution and resources

To open an existing Git repository, choose **File → Add local repository…** or press Ctrl+O, then select the repository folder.

Repository operations require [Git for Windows](https://git-scm.com/download/win). Both the installer and portable edition support in-app updates verified with Ed25519 signatures and SHA-256 hashes. The Windows binaries have no Authenticode publisher signature.

[Release notes][release] · [Installation notes](packaging/windows/START.md#language-and-installation) · [User guide (Chinese)](docs/guide.md) · [Build from source](docs/README.md#build-from-source) · [Report an issue](https://github.com/xxxdonglll/GitFlux/issues)

[setup]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.3/GitFlux-0.19.3-win-x64-Setup.exe
[portable]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.3/GitFlux-0.19.3-win-x64-Portable.zip
[release]: https://github.com/xxxdonglll/GitFlux/releases/tag/v0.19.3
[sums]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.3/SHA256SUMS.txt
