# GitFlux v0.19.0 on Windows

[简体中文](README.md) · [English overview](../../../README.en.md) · [Release](https://github.com/xxxdonglll/GitFlux/releases/tag/v0.19.0)

On [Unitystation](https://github.com/unitystation/unitystation), with 155,492 tracked files, the first page of history appeared in **294 ms** and full working tree status was ready in **756 ms** (medians). GitFlux reads history while the working tree scan runs in the background. These figures describe one machine and the workloads below.

## Opening a repository

Values are **median / P95** in milliseconds. Each of 30 rounds started a fresh process for each of the five configurations in turn. [All 150 launches](launch.csv)

| Repository | Interactive window | First list frame | Status ready |
| --- | ---: | ---: | ---: |
| Daily | 169 / 180 | 230 / 240 | 450 / 467 |
| Large working tree | 172 / 183 | 867 / 890 | 839 / 864 |
| 1M commits · graph | 172 / 189 | 243 / 257 | 253 / 276 |
| 1M commits · no graph | 172 / 186 | 280 / 322 | 245 / 275 |
| Unitystation | 177 / 220 | 294 / 334 | 756 / 789 |

- Timing starts at desktop process creation, excluding the outer launcher. An interactive window requires both a response to a window probe and a first-frame callback. The later timestamp wins.
- The large working tree opens in Files, with 100 modified and 10,000 untracked files. Other fixtures open in History. First list frame refers to the next frame callback for a populated list. The status column uses the separate `status_loaded` event. Window callbacks can precede physical display.
- Both million-commit copies have the same refs and just four tracked files. Only one has a Git commit-graph. The history measurement ends at the first page and excludes loading the remaining commits.

## Working in an open repository

Each operation ran 30 times in the same process for that test. Each stage was followed by an unstage and each jump by a return to the original list. Branch switches are reported by direction. [Diff selections](diff.csv) · [Refreshes](refresh.csv) · [Other operations](actions.csv)

| Repository and action | Median (ms) | P95 (ms) |
| --- | ---: | ---: |
| Daily · select diff | 67 | 67 |
| Daily · stage | 153 | 165 |
| Daily · unstage | 162 | 178 |
| Large · refresh 100 files | 122 | 136 |
| 1M · search #999 | 75 | 90 |
| 1M · jump to commit 500,000 | 133 | 168 |
| Unitystation · stage | 748 | 773 |
| Unitystation · unstage | 902 | 924 |
| Unitystation · switch to parent branch | 1,343 | 1,387 |
| Unitystation · switch back | 1,354 | 1,405 |

- **Diff and refresh.** The daily fixture’s `src/config.rs` is 97,233 bytes. Timing runs from file selection to the next frame after verifying 1,000 added lines. In the warmed-up large working tree, each round restores and edits the same 100 files. Timing runs from the last save until the list again shows 10,100 changes.
- **Stage and unstage.** Tests use the same file in the daily fixture and a one-line addition to the root `README.md` in Unitystation. Timing runs from `index_write_started` to the next list frame with correct staged and unstaged counts. Index and working tree contents were checked separately. Selection and validation time are excluded.
- **Search and jump.** Both use the million-commit fixture with a commit-graph. Search runs from sending Enter for the message substring `#999` to the first results page, headed by `48aa946`. Recent history has many matches, so this query can fill a page without scanning all commits. Jump runs from clicking Go to the first list frame for commit 500,000 (`9fc53231f1`), outside the original page. The selected ID was checked on every run.
- **Switch branches.** Timing runs from selecting a local branch in Unitystation to the next file list frame after the status update. The branches point to the fixture revision and its first parent `231cb93f81`, with 16 files changed. Branch name, HEAD and clean working tree were verified each time. Opening the menu and checking results are excluded.

## Resource use

Three additional processes per configuration opened the same views sequentially for about nine seconds each. The measurements include GitFlux and child processes, including Git. AI accounts were unconfigured and no model requests were made.

| Repository | Idle MiB | Sampled peak MiB | Startup CPU | Idle CPU |
| --- | ---: | ---: | ---: | ---: |
| Daily | 20.1 | 38.6 | 3.54% | 0.13% |
| Large working tree | 39.2 | 78.6 | 11.41% | 0.08% |
| 1M commits · graph | 18.5 | 29.0 | 1.88% | 0.16% |
| 1M commits · no graph | 18.4 | 37.4 | 2.25% | 0.05% |
| Unitystation | 45.9 | 92.3 | 12.78% | 0.13% |

- Memory is the sum of private working sets, with a median sampling interval of 31.2 ms. Idle memory is the median of three per-run medians over seconds 4–9. Peak is the highest sample across all three launches and idle periods. Sampling can miss brief spikes. Shared memory and GPU memory are excluded.
- Windows Job Object accounting sums user and kernel CPU time. Dividing by elapsed time and 12 logical processors makes 100% equivalent to the entire machine. Startup covers roughly the first two seconds and idle covers seconds 4–9. Each column shows the median of the three interval averages. Timer granularity affects low CPU readings over short intervals.

[Per-run summaries](resources.csv) · [Individual samples](resource-samples.csv)

## Environment and reproduction

- December 21, 2026. Windows 10 Pro build 19045, Core i5-12400F, 32 GB RAM, NVMe SSD, GeForce RTX 4060 Ti, Git for Windows 2.56.1.windows.2. Dark theme, 1200 × 800 window at 100% scaling.
- Verify the [portable package](https://github.com/xxxdonglll/GitFlux/releases/download/v0.19.0/GitFlux-0.19.0-win-x64-Portable.zip) and run the desktop executable in `versions/0.19.0`. Use a fresh `GITFLUX_HOME` per process with `GITFLUX_TIMINGS=1`, `GIT_CONFIG_GLOBAL=NUL` and `GIT_CONFIG_NOSYSTEM=1`. Fixture preparation and checks warm the OS file cache. The cache was left intact between runs.
- The [fixture generator](../../../tools/bench/src/main.rs) creates `daily` (10k commits, 10k files), `large` (2 commits, 200k tracked and 10k untracked files) and `million` (1M commits). Make a separate copy of `million` before running `git commit-graph write --reachable` on the original only. Use an isolated Unitystation checkout at [the pinned revision](https://github.com/unitystation/unitystation/commit/a80967fccb2c8b0736aa780c17dc326df8cd01e8), with 20,029 reachable commits. Repository preparation is excluded.
- The `gitflux-bench check-status` and `check-history` checks matched Git for working tree status and the first 100 commits, or all commits for shorter histories. A temporary copy of the [launch and diff probe](../../../tools/measure-acceptance.ps1) checked the published executable hash and added the Unitystation fixture. The [refresh probe](../../../tools/measure-refresh.ps1) ran with `-FilesView`. Other actions used [window messages](../../../tools/probe-input.ps1) targeted at the test process. Start and end times in the actions CSV are relative to each process’s creation.
- Each median averages sorted positions 15 and 16. P95 is position 29 of 30. Tables round to the nearest millisecond. All measured rounds are included. Scrolling FPS, network sync and AI response times are outside this run.

| SHA-256 | `v0.19.0` |
| --- | --- |
| Portable ZIP | `a82dd191d6d60c89e4cb7348aa27f9d0feabf8ad2537e6ad3719fa176e0bc67e` |
| GitFlux.exe | `8b391d88b37c00bbc16cc6e6c9694489d7fbf3a0b6f1fbd2b05e50ece23a64e4` |
