//! Keep Git's complete index, but never populate submodules or create live
//! symlinks in an Agent/verification checkout.
use super::*;
use crate::links;
use std::collections::BTreeMap;

enum Kind {
    Module,
    Link(String),
    Conflict,
}

#[derive(Default)]
pub(super) struct Paths {
    entries: BTreeMap<String, Kind>,
    roots: BTreeSet<String>,
    parents: BTreeSet<String>,
}

pub(in crate::assistant) fn reason(file: &Unmerged) -> Option<&'static str> {
    let t = i18n::ui();
    if file.gitlink() {
        Some(t.ai_manual_gitlink)
    } else if file.symlink() {
        Some(t.ai_manual_link)
    } else {
        None
    }
}

fn key(path: &str) -> std::borrow::Cow<'_, str> {
    #[cfg(windows)]
    {
        path.to_lowercase().into()
    }
    #[cfg(not(windows))]
    {
        path.into()
    }
}

impl Paths {
    pub(super) fn read(repo: &Repository, c: &Cancel) -> Result<Self> {
        let listing = repo
            .git
            .query(&["ls-files", "--stage", "-z"], c, 128 * 1024 * 1024)?;
        Self::parse(std::str::from_utf8(&listing)?)
    }
    pub(super) fn parse(listing: &str) -> Result<Self> {
        let mut out = Self::default();
        for entry in listing.split_terminator('\0') {
            // Look at every stage, even when the first stage is a regular file.
            if entry.starts_with("100644 ") || entry.starts_with("100755 ") {
                continue;
            }
            let (info, path) = entry
                .split_once('\t')
                .context(i18n::ui().unsupported_path)?;
            let mut fields = info.split(' ');
            let mode = fields.next();
            ensure!(
                matches!(mode, Some("120000" | "160000")),
                i18n::fmt!(round_stop, path, i18n::ui().ai_rehearse_unsupported)
            );
            let id = fields.next().context(i18n::ui().unsupported_path)?;
            let kind = match (mode, fields.next()) {
                (Some("120000"), Some("0")) => Kind::Link(id.to_owned()),
                (Some("160000"), Some("0")) => Kind::Module,
                _ => Kind::Conflict,
            };
            out.entries.insert(path.to_owned(), kind);
            let root = key(path).into_owned();
            for (i, _) in root.match_indices('/') {
                out.parents.insert(root[..i].to_owned());
            }
            out.roots.insert(root);
        }
        Ok(out)
    }
    pub(super) fn contains(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }

    pub(super) fn overlaps(&self, name: &str) -> bool {
        if self.entries.is_empty() {
            return false;
        }
        let path = key(name);
        self.roots.contains(path.as_ref())
            || self.parents.contains(path.as_ref())
            || path
                .match_indices('/')
                .any(|(i, _)| self.roots.contains(&path[..i]))
    }
    pub(super) fn allow(&self, name: &str) -> Result<()> {
        ensure!(
            !self.overlaps(name),
            i18n::fmt!(round_stop, name, i18n::ui().ai_protected_path)
        );
        Ok(())
    }
    pub(super) fn stamp(&self, root: &Path, digest: &mut Hash, c: &Cancel) -> Result<()> {
        for name in self.entries.keys() {
            ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
            let path = links::leaf(root, name)?;
            digest.update(name.as_bytes());
            digest.update(&[0]);
            match links::metadata(&path)? {
                None => digest.update(b"missing"),
                Some(m) if m.is_dir() => digest.update(b"directory"),
                Some(m) if m.is_symlink() => {
                    let link = links::Link::read(&path, &m)?;
                    digest.update(
                        ring::digest::digest(&SHA256, &serde_json::to_vec(&link)?).as_ref(),
                    );
                }
                Some(m) => {
                    ensure!(m.is_file(), i18n::ui().unsupported_path);
                    hash_file(&path, digest, c)?;
                }
            }
        }
        Ok(())
    }

    pub(super) fn populate(&self, repo: &Repository, root: &Path, c: &Cancel) -> Result<()> {
        for (name, kind) in &self.entries {
            if matches!(kind, Kind::Conflict) {
                continue;
            }
            ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
            let path = safe_path(root, name)?;
            if let Kind::Link(id) = kind {
                // core.symlinks=false in the independent checkout: Git sees the
                // original link mode, but the Agent sees only inert target text.
                fs::create_dir_all(path.parent().context(i18n::ui().invalid_destination)?)?;
                fs::File::create_new(path)?.write_all(&repo.git.local_blob(id, 64 * 1024, c)?)?;
            } else {
                fs::create_dir_all(path)?;
            }
        }
        Ok(())
    }

    pub(super) fn verify_copy(
        &self,
        verify: &Repository,
        work: &Repository,
        c: &Cancel,
    ) -> Result<()> {
        // The first copy omits conflicted special paths. During a rebase
        // Git itself may leave inert text or an empty directory in both
        // copies. Compare against the independent replay, not Agent objects.
        for name in self.entries.keys() {
            ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
            let original = safe_path(verify.path(), name)?;
            let candidate = safe_path(work.path(), name)?;
            let ok = match (links::metadata(&original)?, links::metadata(&candidate)?) {
                (None, None) => true,
                (Some(a), Some(b)) if a.is_dir() && b.is_dir() => {
                    fs::read_dir(candidate)?.next().is_none()
                }
                (Some(a), Some(b))
                    if a.is_file() && b.is_file() && a.len() == b.len() && a.len() <= 65536 =>
                {
                    fs::read(original)? == fs::read(candidate)?
                }
                _ => false,
            };
            ensure!(
                ok,
                i18n::fmt!(round_stop, name, i18n::ui().ai_protected_path)
            );
        }
        Ok(())
    }
}

pub(super) fn hash_file(path: &Path, hash: &mut Hash, c: &Cancel) -> Result<()> {
    let mut file = fs::File::open(path)?;
    hash.update(&file.metadata()?.len().to_be_bytes());
    let mut buf = [0; 65536];
    loop {
        ensure!(!c.cancelled(), i18n::ui().ai_processing_stopped);
        let n = std::io::Read::read(&mut file, &mut buf)?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
    }
    Ok(())
}

pub(in crate::assistant) fn check_writes(
    repo: &Repository,
    writes: &[WriteFile],
    c: &Cancel,
) -> Result<()> {
    let protected = Paths::read(repo, c)?;
    for w in writes {
        protected.allow(&w.name)?
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_conflict_protects_all_stages_and_descendants_only() {
        let entries = "100644 a 1\tDir/ref\0\
                       100755 b 2\tDir/ref\0\
                       120000 c 3\tDir/ref\0\
                       160000 d 0\tSub\0";
        let paths = Paths::parse(entries).unwrap();
        for path in ["Dir", "Dir/ref", "Dir/ref/new", "Sub", "Sub/file"] {
            assert!(paths.overlaps(path), "{path}");
        }
        for path in ["Dir/other", "Dir/refs", "Subject", "subfolder/Sub"] {
            assert!(!paths.overlaps(path), "{path}");
        }
        #[cfg(windows)]
        assert!(paths.overlaps("dir/REF/aliased"));
    }
}
