//! Narrow Git operations used by the persistent pull recovery journal.
use super::{Cancel, Git, Transfer, validate_ref, validate_url};
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeSet, path::Path};

fn oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}
fn prefix(group: &str) -> Result<String> {
    ensure!(
        !group.is_empty() && group.len() <= 64 && group.bytes().all(|c| c.is_ascii_digit()),
        i18n::ui().invalid_pull_record
    );
    Ok(format!("refs/gitflux/recovery/{group}"))
}

impl Git {
    // Pin all stages, including uncommitted conflict resolutions and the AUTO_MERGE tree.
    // Never put untracked work or the raw index in a Git reference.
    pub fn pin_recovery(
        &self,
        group: &str,
        point: usize,
        blobs: &BTreeSet<&str>,
        auto: Option<&str>,
        commits: &[&str],
    ) -> Result<()> {
        let root = format!("{}/p{point}", prefix(group)?);
        let mut input = String::new();
        for id in blobs {
            ensure!(oid(id), i18n::ui().invalid_object_list);
            input += &format!("100644 blob {id}\t{id}\n");
        }
        let tree = String::from_utf8(self.run(&["mktree"], Some(input.as_bytes()), None, 256)?)?;
        let mut edits = String::new();
        for (n, id) in commits
            .iter()
            .copied()
            .chain(auto)
            .chain([tree.trim()])
            .enumerate()
        {
            ensure!(oid(id), i18n::ui().invalid_object_list);
            edits += &format!("create {root}/{n} {id}\n");
        }
        self.write(
            &["update-ref", "--no-deref", "--stdin"],
            Some(edits.as_bytes()),
        )?;
        Ok(())
    }
    // The integrated commit may become unreachable when an earlier checkpoint is restored.
    // Keep its ancestry available for publication checks until the group expires.
    pub fn pin_recovery_result(&self, group: &str, id: &str) -> Result<()> {
        ensure!(oid(id), i18n::ui().invalid_commit_id);
        let name = format!("{}/results/{id}", prefix(group)?);
        self.write(&["update-ref", "--no-deref", &name, id], None)?;
        Ok(())
    }
    pub fn drop_recovery_refs(&self, group: &str) -> Result<()> {
        self.drop_pins(prefix(group)? + "/")
    }
    pub fn drop_recovery_point_refs(&self, group: &str, point: usize) -> Result<()> {
        self.drop_pins(format!("{}/p{point}/", prefix(group)?))
    }
    fn drop_pins(&self, root: String) -> Result<()> {
        let lines = self.text(&["for-each-ref", "--format=%(refname) %(objectname)", &root])?;
        let mut edits = String::new();
        for l in lines.lines() {
            ensure!(
                l.starts_with(&root) && !l.contains(['\n', '\r']),
                i18n::ui().invalid_pull_record
            );
            edits += &format!("delete {l}\n");
        }
        if !edits.is_empty() {
            self.write(
                &["update-ref", "--no-deref", "--stdin"],
                Some(edits.as_bytes()),
            )?;
        }
        Ok(())
    }
    pub fn recovery_backup_tip(&self, old: &str) -> Result<()> {
        ensure!(oid(old), i18n::ui().invalid_commit_id);
        let name = format!("refs/gitflux/undo/{old}");
        let found = self.text(&["for-each-ref", "--format=%(objectname)", &name])?;
        if found.is_empty() {
            self.write(&["update-ref", "--no-deref", &name, old, ""], None)?;
        } else {
            ensure!(found.trim() == old, i18n::ui().recovery_ref_changed);
        }
        Ok(())
    }
    pub fn recovery_move(
        &self,
        branch: &str,
        old: &str,
        new: &str,
        detach: Option<&str>,
    ) -> Result<()> {
        validate_ref(branch)?;
        let name = format!("refs/heads/{branch}");
        self.text(&["check-ref-format", &name])?;
        ensure!(
            oid(old) && oid(new) && detach.is_none_or(oid),
            i18n::ui().invalid_commit_id
        );
        self.write(
            &[
                "update-ref",
                "--no-deref",
                "-m",
                "GitFlux pull recovery",
                &name,
                new,
                old,
            ],
            None,
        )?;
        if let Some(at) = detach {
            self.write(&["update-ref", "--no-deref", "HEAD", at], None)?;
        } else if self.text(&["rev-parse", "--abbrev-ref", "HEAD"])?.trim() == "HEAD" {
            self.write(&["symbolic-ref", "HEAD", &name], None)?;
        }
        Ok(())
    }
    pub fn recovery_index(&self, path: &Path, listing: &[u8]) -> Result<()> {
        let env = [(
            "GIT_INDEX_FILE",
            path.to_str().context(i18n::ui().unsupported_path)?,
        )];
        self.run_with_env(
            &["-c", "core.splitIndex=false", "read-tree", "--empty"],
            None,
            None,
            4096,
            &env,
        )?;
        self.run_with_env(
            &[
                "-c",
                "core.splitIndex=false",
                "update-index",
                "-z",
                "--index-info",
            ],
            Some(listing),
            None,
            4096,
            &env,
        )?;
        let actual = self.run_with_env(
            &["ls-files", "--stage", "-z"],
            None,
            Some(&Cancel::default()),
            listing.len() + 1,
            &env,
        )?;
        ensure!(actual == listing, i18n::ui().unverified_staging);
        Ok(())
    }

    pub fn recovery_endpoints(&self) -> Result<BTreeSet<String>> {
        let mut urls = BTreeSet::new();
        for name in self.text(&["remote"])?.lines() {
            for push in [false, true] {
                let url = self.single_remote_url(name, push)?;
                validate_url(&url)?;
                urls.insert(url);
            }
        }
        ensure!(!urls.is_empty(), i18n::ui().recovery_unknown);
        Ok(urls)
    }
    // Fetch missing ancestry without updating tracking refs, tags, FETCH_HEAD or the user's index.
    pub fn recovery_remote_heads(
        &self,
        urls: &BTreeSet<String>,
        task: &Transfer,
    ) -> Result<BTreeSet<String>> {
        ensure!(
            *urls == self.recovery_endpoints()?,
            i18n::ui().push_endpoint_changed
        );
        let mut heads = BTreeSet::new();
        for url in urls {
            ensure!(
                self.text(&["ls-remote", "--get-url", "--", url])?
                    .lines()
                    .eq([url.as_str()]),
                i18n::ui().push_endpoint_changed
            );
            let data = self.transmit(
                &[
                    "ls-remote",
                    "--refs",
                    "--",
                    url,
                    "refs/heads/*",
                    "refs/tags/*",
                ],
                task,
                i18n::ui().verifying_remote_commit,
            )?;
            let mut refs = Vec::new();
            let mut ids = String::new();
            for line in std::str::from_utf8(&data)?.lines() {
                let (id, name) = line
                    .split_once('\t')
                    .context(i18n::ui().invalid_reference)?;
                ensure!(
                    oid(id) && (name.starts_with("refs/heads/") || name.starts_with("refs/tags/")),
                    i18n::ui().invalid_reference
                );
                heads.insert(id.to_string());
                ids += &format!("{id}\n");
                refs.push(name);
            }
            ensure!(!refs.is_empty(), i18n::ui().recovery_unknown);
            let checked = self.run_with_env(
                &["cat-file", "--batch-check=%(objecttype)"],
                Some(ids.as_bytes()),
                Some(&Cancel::default()),
                16 * 1024 * 1024,
                &[("GIT_NO_LAZY_FETCH", "1")],
            )?;
            let missing: Vec<_> = std::str::from_utf8(&checked)?
                .lines()
                .zip(refs)
                .filter_map(|(v, r)| v.ends_with(" missing").then_some(r))
                .collect();
            for chunk in missing.chunks(48) {
                let mut args = vec![
                    "fetch",
                    "--no-tags",
                    "--no-write-fetch-head",
                    "--no-recurse-submodules",
                    "--no-auto-maintenance",
                    "--",
                    url.as_str(),
                ];
                args.extend_from_slice(chunk);
                self.transmit(&args, task, i18n::ui().verifying_remote_commit)?;
            }
        }
        Ok(heads)
    }
    pub fn recovery_range(&self, heads: &[String], exclude: &[String]) -> Result<BTreeSet<String>> {
        let mut input = String::new();
        for (sign, ids) in [("", heads), ("^", exclude)] {
            for id in ids {
                ensure!(oid(id), i18n::ui().invalid_commit_id);
                input += &format!("{sign}{id}\n");
            }
        }
        let out = self.run_with_env(
            &["rev-list", "--stdin"],
            Some(input.as_bytes()),
            Some(&Cancel::default()),
            64 * 1024 * 1024,
            &[("GIT_NO_REPLACE_OBJECTS", "1"), ("GIT_NO_LAZY_FETCH", "1")],
        )?;
        Ok(std::str::from_utf8(&out)?
            .lines()
            .map(str::to_owned)
            .collect())
    }
}
