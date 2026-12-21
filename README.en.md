<div align="center">

[简体中文](README.md)　·　**English**

<img src="apps/desktop/assets/gitflux-128.png" width="64" height="64" alt="GitFlux">

# GitFlux

**A Windows Git client for large repositories**

Stage by line. **ChatGPT or DeepSeek** can draft commit messages, resolve conflicts and document the result.

[![Download the Windows installer](docs/showcase/en/download-setup.svg)][setup] [![Download the portable ZIP](docs/showcase/en/download-portable.svg)][portable]

Windows x64 · [v0.19.0][release] · [SHA-256][sums] · [MIT](LICENSE)

</div>

![GitFlux shows search.rs in both panes. The diff shows the staged pagination changes, with DeepSeek available to draft a commit message.](docs/showcase/en/files.png)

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

GitFlux loads history in pages and draws the visible portion of the commit graph. Trace a line to its original commit, inspect a commit on another branch and return to your place. Each repository keeps its own commit draft while you switch projects during a session.

![GitFlux shows branches, tags and commit history above the selected diff, which raises the search result limit from 80 to 120.](docs/showcase/en/history.png)

- **Undo unpushed commits.** Changes return to the staging area, your unstaged edits stay intact, and a backup lets you recover the original commit on a new branch.
- **Keep your Git setup.** GitFlux uses your local Git for writes and sync, including your SSH configuration, credential helpers and signing preferences.

Built with Rust and GPUI. [Git engine design (Chinese)](docs/architecture/git.md) · [Historical benchmarks for v0.15.0](docs/performance/v0150/README.md)

<details>
<summary><strong>More screenshots</strong> · AI providers and output language, appearance and diffs, updates</summary>

![AI settings with ChatGPT subscription and DeepSeek options and a separate output language.](docs/showcase/en/ai.png)

![Appearance and diff settings in English with theme previews and repository overrides.](docs/showcase/en/settings.png)

![GitFlux v0.19.0 update settings with a link to the GitHub project.](docs/showcase/en/software-update.png)

</details>

## Distribution and resources

Repository operations require [Git for Windows](https://git-scm.com/download/win). Both the installer and portable edition support in-app updates verified with Ed25519 signatures and SHA-256 hashes. The Windows binaries have no Authenticode publisher signature.

[Release notes][release] · [Installation notes](packaging/windows/START.md#language-and-installation) · [User guide (Chinese)](docs/guide.md) · [Build from source](docs/README.md#build-from-source) · [Report an issue](https://github.com/xxxdonglll/GitFlux/issues)

[setup]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/GitFlux-0.19.0-win-x64-Setup.exe
[portable]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/GitFlux-0.19.0-win-x64-Portable.zip
[release]: https://github.com/xxxdonglll/GitFlux/releases/tag/v0.19.0
[sums]: https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/SHA256SUMS.txt
