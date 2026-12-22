//! Pull primitives. No stash stack indexes or destructive reset.
use super::{Cancel, Git};
use anyhow::{Context, Result, ensure};
use git_model::Action;
use std::collections::BTreeSet;

impl Git {
    /// Export raw objects for a temporary verification tree, without checkout filters or hooks.
    pub fn snapshot_blobs(&self, ids: &[&str], c: &Cancel) -> Result<Vec<Vec<u8>>> {
        ensure!(
            !ids.is_empty()
                && ids.len() <= 128
                && ids
                    .iter()
                    .all(|id| matches!(id.len(), 40 | 64)
                        && id.bytes().all(|b| b.is_ascii_hexdigit())),
            i18n::ui().invalid_object_list
        );
        let input = format!("{}\n", ids.join("\n"));
        let data = self.run(
            &["cat-file", "--batch"],
            Some(input.as_bytes()),
            Some(c),
            crate::limits::PULL_PATHS,
        )?;
        let mut rest = &data[..];
        let mut out = Vec::new();
        for &id in ids {
            let n = rest
                .iter()
                .position(|&b| b == b'\n')
                .context(i18n::ui().missing_object_header)?;
            let header = std::str::from_utf8(&rest[..n])?;
            let len = header
                .strip_prefix(&format!("{id} blob "))
                .context(i18n::ui().object_mismatch)?
                .parse::<usize>()?;
            rest = &rest[n + 1..];
            ensure!(
                rest.get(len) == Some(&b'\n'),
                i18n::ui().invalid_object_size
            );
            out.push(rest[..len].to_vec());
            rest = &rest[len + 1..];
        }
        Ok(out)
    }
    /// Keep diff3 for subsequent replay conflicts without changing unrelated rebases.
    pub fn advance_pull(&self, action: &Action) -> Result<String> {
        let step = match action {
            Action::Continue(op) if op == "rebase" => "--continue",
            Action::Skip(op) if op == "rebase" => "--skip",
            _ => return self.apply(action),
        };
        self.write(&["-c", "merge.conflictStyle=diff3", "rebase", step], None)
    }
    /// Read an exact, local Git blob without checkout filters or a lazy fetch.
    pub fn local_blob(&self, id: &str, cap: usize, c: &Cancel) -> Result<Vec<u8>> {
        ensure!(
            matches!(id.len(), 40 | 64) && id.bytes().all(|b| b.is_ascii_hexdigit()),
            i18n::ui().invalid_object_list
        );
        self.run_with_env(
            &["cat-file", "blob", id],
            None,
            Some(c),
            cap,
            &[("GIT_NO_LAZY_FETCH", "1")],
        )
    }

    pub fn staged_patch<T: Send + 'static>(
        &self,
        head: Option<&str>,
        amend: bool,
        c: &Cancel,
        consume: impl FnOnce(std::io::BufReader<std::process::ChildStdout>) -> Result<T>
        + Send
        + 'static,
    ) -> Result<T> {
        let mut args = vec![
            "diff",
            "--cached",
            "--raw",
            "-z",
            "--no-abbrev",
            "--patch",
            "--output-indicator-new=+",
            "--output-indicator-old=-",
            "--output-indicator-context= ",
            "--ita-invisible-in-index",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--find-renames",
            "--submodule=short",
            "--ignore-submodules=none",
            "--unified=3",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ];
        let base;
        if amend {
            let id = head.context(i18n::ui().no_commit_to_amend)?;
            let parents = self.text(&["rev-list", "--parents", "-n", "1", id])?;
            base = match parents.split_whitespace().nth(1) {
                Some(p) => p.to_string(),
                None => String::from_utf8(self.run(
                    &["hash-object", "-t", "tree", "--stdin"],
                    Some(&[]),
                    Some(c),
                    128,
                )?)?
                .trim()
                .into(),
            };
            args.push(&base);
        } else if let Some(h) = head {
            args.push(h)
        }
        args.push("--");
        // A staged snapshot is streamed, not a bounded preview. Respect Git's
        // text/binary detection and attributes without the 8 MiB preview override.
        let mut command = self.command(true, "diff");
        command.env("GIT_NO_LAZY_FETCH", "1");
        Self::run_reader(command, &args, None, Some(c), move |stdout| {
            let value = consume(std::io::BufReader::with_capacity(64 * 1024, stdout))?;
            Ok((Vec::new(), value))
        })
        .map(|(_, value)| value)
    }
    pub fn tracked_snapshot(&self) -> Result<Option<String>> {
        let id = self.text(&["stash", "create", "GitFlux pull"])?;
        Ok((!id.trim().is_empty()).then(|| id.trim().into()))
    }
    pub fn stash_identity(&self, stash: &str) -> Result<String> {
        self.text(&["rev-parse", "--verify", &format!("{stash}^1")])
            .and_then(|base| {
                Ok(format!(
                    "{}{}",
                    base,
                    self.text(&[
                        "rev-parse",
                        &format!("{stash}^2^{{tree}}"),
                        &format!("{stash}^{{tree}}")
                    ])?
                ))
            })
    }
    pub fn pull_refs(
        &self,
        prefix: &str,
        old: &str,
        stash: Option<&str>,
        create: bool,
    ) -> Result<()> {
        let verb = if create { "create" } else { "delete" };
        let mut txn = format!("{verb} {prefix}/base {old}\n");
        if let Some(id) = stash {
            txn += &format!("{verb} {prefix}/work {id}\n");
        }
        self.write(
            &["update-ref", "--no-deref", "--stdin"],
            Some(txn.as_bytes()),
        )?;
        Ok(())
    }
    pub fn protect_clean(&self, paths: &BTreeSet<String>) -> Result<()> {
        ensure!(
            !paths.is_empty(),
            i18n::ui().unrecognized_local_changes_pull_canceled
        );
        let data = paths
            .iter()
            .flat_map(|s| s.bytes().chain([0]))
            .collect::<Vec<_>>();
        self.write(
            &[
                "restore",
                "--source=HEAD",
                "--worktree",
                "--staged",
                "--pathspec-from-file=-",
                "--pathspec-file-nul",
            ],
            Some(&data),
        )?;
        Ok(())
    }
    pub fn restore_work(&self, id: &str) -> Result<()> {
        self.write(
            &[
                "-c",
                "merge.conflictStyle=diff3",
                "-c",
                "stash.index=false",
                "stash",
                "apply",
                "--quiet",
                id,
            ],
            None,
        )?;
        Ok(())
    }
    pub fn keep_work(&self, id: &str) -> Result<()> {
        if !self
            .text(&["stash", "list", "--format=%H"])?
            .lines()
            .any(|s| s == id)
        {
            self.write(
                &[
                    "stash",
                    "store",
                    "-m",
                    i18n::ui().gitflux_local_changes_before_pull,
                    id,
                ],
                None,
            )?;
        }
        ensure!(
            self.text(&["stash", "list", "--format=%H"])?
                .lines()
                .any(|s| s == id),
            i18n::ui().cannot_verify_stash_recovery_ref_kept
        );
        Ok(())
    }
    pub fn changed_paths(&self, a: &str, b: &str, added: bool) -> Result<BTreeSet<String>> {
        let mut args = vec![
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--name-only",
            "--no-renames",
            "-z",
        ];
        if added {
            args.push("--diff-filter=A")
        }
        args.extend([a, b, "--"]);
        Ok(self
            .text(&args)?
            .split_terminator('\0')
            .map(String::from)
            .collect())
    }
    /// Merge the original staged layer independently of the worktree.
    pub fn merged_layer(
        &self,
        old: &str,
        head: &str,
        layer: &str,
    ) -> Result<(String, BTreeSet<String>)> {
        let response = self.text(&[
            "merge-tree",
            "--write-tree",
            "--no-messages",
            "--name-only",
            "-z",
            &format!("--merge-base={old}"),
            head,
            layer,
        ])?;
        let mut parts = response.split_terminator('\0');
        let tree = parts.next().context(i18n::ui().cannot_restore_index_tree)?;
        ensure!(
            tree.len() == head.len() && tree.bytes().all(|b| b.is_ascii_hexdigit()),
            i18n::ui().invalid_staged_tree
        );
        Ok((
            tree.into(),
            parts.filter(|s| !s.is_empty()).map(String::from).collect(),
        ))
    }
    pub fn matches_layer(
        &self,
        tree: &str,
        cached: bool,
        paths: Option<&BTreeSet<String>>,
    ) -> Result<bool> {
        if paths.is_some_and(BTreeSet::is_empty) {
            return Ok(true);
        }
        let mut args = vec![
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-renames",
            "--name-only",
            "-z",
        ];
        if cached {
            args.push("--cached")
        }
        args.extend([tree, "--"]);
        Ok(!self
            .text(&args)?
            .split_terminator('\0')
            .any(|p| paths.is_none_or(|names| names.contains(p))))
    }
    /// One Git index transaction for both the restored layer and ambiguous paths.
    pub fn restore_index(
        &self,
        tree: &str,
        restore: &BTreeSet<String>,
        head: &str,
        fallback: &BTreeSet<String>,
    ) -> Result<()> {
        let mut input = Vec::new();
        self.index_entries(tree, restore, &mut input)?;
        self.index_entries(head, fallback, &mut input)?;
        if !input.is_empty() {
            self.write(&["update-index", "-z", "--index-info"], Some(&input))?;
        }
        Ok(())
    }
    fn index_entries(
        &self,
        tree: &str,
        paths: &BTreeSet<String>,
        input: &mut Vec<u8>,
    ) -> Result<()> {
        if paths.is_empty() {
            return Ok(());
        }
        let names: Vec<_> = paths.iter().map(String::as_str).collect();
        for chunk in names.chunks(64) {
            let mut args = vec!["ls-tree", "-z", tree, "--"];
            args.extend(chunk);
            let bytes = self.run_with_env(
                &args,
                None,
                Some(&Cancel::default()),
                4 * 1024 * 1024,
                &[("GIT_LITERAL_PATHSPECS", "1")],
            )?;
            let mut removals: BTreeSet<_> = chunk.iter().copied().collect();
            for line in std::str::from_utf8(&bytes)?.split_terminator('\0') {
                let (entry, path) = line
                    .split_once('\t')
                    .context(i18n::ui().cannot_verify_staged_paths)?;
                ensure!(
                    entry.contains(" blob ") && removals.remove(path),
                    i18n::ui().path_type_changed_recovery_record_kept
                );
                input.extend_from_slice(line.as_bytes());
                input.push(0);
            }
            for path in removals {
                input
                    .extend_from_slice(format!("0 {}\t{path}\0", "0".repeat(tree.len())).as_bytes())
            }
        }
        Ok(())
    }
}
