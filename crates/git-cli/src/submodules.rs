//! Read gitlinks from the index. Human-readable "submodule status" appends
//! descriptions to paths and cannot reliably delimit nested or unusual names.
use super::{Cancel, Git, Transfer};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Submodule {
    pub path: String,
    pub current: Option<String>,
    pub target: Option<String>,
    pub configured: bool,
    pub dirty: bool,
    pub conflict: bool,
    parent: String,
}

impl Submodule {
    pub fn pending(&self) -> bool {
        self.conflict || self.target != self.current
    }

    pub fn description(&self) -> String {
        if !self.configured {
            return i18n::fmt!(module_missing_mapping, self.path);
        }
        let short = |id: &String| id.chars().take(12).collect::<String>();
        let from = self
            .current
            .as_ref()
            .map(short)
            .unwrap_or_else(|| i18n::ui().uninitialized.into());
        let to = self
            .target
            .as_ref()
            .map(short)
            .unwrap_or_else(|| i18n::ui().module_conflict.into());
        format!("{}  {} → {}", self.path, from, to)
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Modules {
    pub entries: Vec<Submodule>,
    pub selected: Option<String>,
    configs: BTreeMap<String, Vec<u8>>,
    pub blocked: bool,
}

impl Modules {
    pub fn matches_targets(&self, after: &Self) -> bool {
        // Updating a parent can add, remove or replace nested gitlinks.
        // The selected module's owner, or the root for a recursive update,
        // must still have exactly the same targets and configuration.
        let owner = self.entries.first().map_or("", |m| m.parent.as_str());
        let targets = |list: &Self| {
            list.entries
                .iter()
                .filter(|m| m.parent == owner)
                .map(|m| (m.path.clone(), m.target.clone()))
                .collect::<Vec<_>>()
        };
        self.configs.get(owner) == after.configs.get(owner) && targets(self) == targets(after)
    }

    pub fn update(&self, git: &Git, task: &Transfer) -> Result<()> {
        let mut args = vec!["submodule", "update", "--init", "--checkout", "--progress"];
        let child;
        let path;
        let (owner, title) = if self.selected.is_some() {
            let item = &self.entries[0];
            child = Git::new(git.dir().join(&item.parent), git.executable());
            let relative = item
                .path
                .strip_prefix(&item.parent)
                .unwrap()
                .trim_start_matches('/');
            path = format!(":(literal){relative}");
            args.extend(["--", &path]);
            (&child, i18n::ui().module_update_one)
        } else {
            args.push("--recursive");
            (git, i18n::ui().update_submodules_recursively)
        };
        owner
            .transmit(&args, task, title)
            .context(i18n::ui().submodule_update_incomplete)?;
        Ok(())
    }
}

fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

fn checked_root(root: &Path, relative: &str) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for part in relative.split('/') {
        ensure!(
            !part.is_empty()
                && !part.eq_ignore_ascii_case(".git")
                && !part.ends_with(['.', ' '])
                && !part.contains([':', '\\']),
            i18n::ui().cannot_verify_submodule_directory
        );
        path.push(part);
        match path.symlink_metadata() {
            Ok(m) => ensure!(
                m.is_dir() && !is_link(&m),
                i18n::ui().cannot_verify_submodule_directory
            ),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(path)
}

// Reuse one record buffer even when the superproject has millions of files.
// Only store gitlinks. Never decode unrelated (possibly non-UTF-8) paths.
fn read_links(mut input: impl BufRead) -> Result<(BTreeMap<String, Option<String>>, bool)> {
    let mut links = BTreeMap::new();
    let mut unmerged = false;
    let mut record = Vec::new();
    loop {
        record.clear();
        if input.read_until(0, &mut record)? == 0 {
            break;
        }
        ensure!(
            record.pop() == Some(0),
            i18n::ui().unsupported_submodule_status_format
        );
        let tab = record
            .iter()
            .position(|&b| b == b'\t')
            .context(i18n::ui().unsupported_submodule_status_format)?;
        let meta = &record[..tab];
        let conflict = !meta.ends_with(b" 0");
        unmerged |= conflict;
        if let Some(link) = meta.strip_prefix(b"160000 ") {
            let (oid, _) = std::str::from_utf8(link)?
                .split_once(' ')
                .context(i18n::ui().unsupported_submodule_status_format)?;
            let name = std::str::from_utf8(&record[tab + 1..])?;
            links.insert(name.to_owned(), (!conflict).then(|| oid.to_owned()));
        }
    }
    Ok((links, unmerged))
}

impl Git {
    pub fn submodules(&self, c: &Cancel) -> Result<Vec<Submodule>> {
        let mut list = Modules::default();
        self.visit_modules("", c, &mut list)?;
        Ok(list.entries)
    }

    pub fn submodule_root(&self, path: &str, c: &Cancel) -> Result<PathBuf> {
        ensure!(
            self.submodules(c)?
                .iter()
                .any(|m| m.path == path && m.current.is_some()),
            i18n::ui().no_checked_out_submodule_choose_a_side
        );
        checked_root(self.dir(), path)
    }

    pub(super) fn modules(&self, selected: Option<&str>, c: &Cancel) -> Result<Modules> {
        let mut list = Modules::default();
        self.visit_modules("", c, &mut list)?;
        if let Some(path) = selected {
            list.entries.retain(|m| m.path == path);
            ensure!(
                list.entries.len() == 1,
                i18n::ui().submodule_list_changed_check_again
            );
            list.selected = Some(path.to_owned());
        }
        // Validate the actual scope, including the recheck before transfer.
        // An unrelated incomplete mapping must not block a single valid link.
        if let Some(missing) = list.entries.iter().find(|m| !m.configured) {
            bail!(i18n::fmt!(module_missing_mapping, missing.path));
        }
        list.blocked |= list.entries.iter().any(|m| m.conflict || m.dirty);
        Ok(list)
    }

    fn configured_paths(
        &self,
        prefix: &str,
        c: &Cancel,
        list: &mut Modules,
    ) -> Result<BTreeSet<String>> {
        let config = self.dir().join(".gitmodules");
        if !config.try_exists()? {
            return Ok(BTreeSet::new());
        }
        let meta = config.symlink_metadata()?;
        ensure!(
            meta.is_file() && !is_link(&meta) && meta.len() <= 1024 * 1024,
            i18n::ui().no_usable_gitmodules_in_this_repository
        );
        // Let Git parse the exact preview snapshot, including quoting and
        // subsection names containing dots. Do not follow include directives.
        let raw = fs::read(config)?;
        let data = self
            .run(
                &["config", "--no-includes", "--null", "--file", "-", "--list"],
                Some(&raw),
                Some(c),
                4 * 1024 * 1024,
            )
            .context(i18n::ui().submodule_read_error)?;
        list.configs.insert(prefix.into(), raw);
        let state = self.query(
            &["status", "--porcelain", "-z", "--", ".gitmodules"],
            c,
            4096,
        )?;
        list.blocked |= !state.is_empty();
        let mut paths = BTreeMap::new();
        let mut urls = BTreeSet::new();
        for entry in std::str::from_utf8(&data)?.split('\0') {
            let Some((key, value)) = entry.split_once('\n') else {
                continue;
            };
            let Some((name, field)) = key
                .strip_prefix("submodule.")
                .and_then(|k| k.rsplit_once('.'))
            else {
                continue;
            };
            match field {
                "path" => {
                    paths.insert(name, value);
                }
                "url" if !value.trim().is_empty() => {
                    urls.insert(name);
                }
                _ => {}
            }
        }
        Ok(paths
            .into_iter()
            .filter(|(name, _)| urls.contains(name))
            .map(|(_, path)| path.to_owned())
            .collect())
    }

    fn visit_modules(&self, prefix: &str, c: &Cancel, list: &mut Modules) -> Result<()> {
        ensure!(
            prefix.split('/').count() <= 128,
            i18n::ui().cannot_verify_submodule_directory
        );
        // Gitlinks remain in the index even when .gitmodules is absent.
        let (_, (links, unmerged)) = Self::run_reader(
            self.command(true, "ls-files"),
            &["ls-files", "--stage", "-z"],
            None,
            Some(c),
            |stdout| Ok((Vec::new(), read_links(BufReader::new(stdout))?)),
        )
        .context(i18n::ui().submodule_read_error)?;
        list.blocked |= unmerged;
        if links.is_empty() {
            return Ok(());
        }
        let configured = self.configured_paths(prefix, c, list)?;
        for (relative, target) in links {
            let root = checked_root(self.dir(), &relative)?;
            let mapped = configured.contains(&relative);
            let path = if prefix.is_empty() {
                relative
            } else {
                format!("{prefix}/{relative}")
            };
            let mut item = Submodule {
                path: path.clone(),
                configured: mapped,
                current: None,
                conflict: target.is_none(),
                target,
                dirty: false,
                parent: prefix.into(),
            };
            let dotgit = root.join(".git");
            if !dotgit.try_exists()? {
                item.dirty = root.try_exists()? && fs::read_dir(&root)?.next().is_some();
                list.entries.push(item);
                continue;
            }
            let meta = dotgit.symlink_metadata()?;
            ensure!(
                !is_link(&meta) && (meta.is_dir() || meta.is_file()),
                i18n::ui().cannot_verify_submodule_directory
            );
            let child = Git::new(root, self.executable());
            let head = child.query(
                &["rev-parse", "--show-prefix", "--verify", "HEAD^{commit}"],
                c,
                4096,
            )?;
            let (top, id) = std::str::from_utf8(&head)?
                .split_once('\n')
                .context(i18n::ui().cannot_verify_submodule_directory)?;
            ensure!(
                top.is_empty() && !id.trim().is_empty(),
                i18n::ui().select_submodule_root
            );
            item.current = Some(id.trim().to_owned());
            let status = child.query(
                &[
                    "status",
                    "--porcelain=v2",
                    "-z",
                    "--no-renames",
                    "--ignore-submodules=none",
                    "--untracked-files=normal",
                ],
                c,
                32 * 1024 * 1024,
            )?;
            for line in status.split(|&b| b == 0).filter(|l| !l.is_empty()) {
                // A nested HEAD mismatch alone is precisely what update fixes.
                item.dirty |= !line.starts_with(b"1 .M SC.. ");
                item.conflict |= line.starts_with(b"u ");
            }
            list.entries.push(item);
            child.visit_modules(&path, c, list)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::read_links;

    #[test]
    fn only_gitlinks_are_decoded_and_incomplete_output_never_looks_clean() {
        let bytes = b"100644 123 0\tinvalid-\xff\0\
                      160000 456 0\tlib/one (two)\tname\0\
                      100644 789 2\tother\0";
        let (links, conflict) = read_links(bytes.as_slice()).unwrap();
        assert!(conflict);
        assert_eq!(links.len(), 1);
        assert_eq!(links["lib/one (two)\tname"].as_deref(), Some("456"));
        assert!(read_links(&bytes[..bytes.len() - 1]).is_err());
    }
}
