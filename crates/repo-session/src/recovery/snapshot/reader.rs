//! Workers consume adjacent paths so they can reuse storage and directory handles.
use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Default)]
pub(super) struct Reader {
    buf: Vec<u8>,
    #[cfg(windows)]
    parent: String,
    #[cfg(windows)]
    guards: Vec<fs::File>,
}

enum Source {
    File(fs::File),
    Link(Link),
}
impl Reader {
    pub(super) fn capture(
        &mut self,
        root: &Path,
        name: &str,
        stage: Option<&str>,
        dir: Option<&Path>,
    ) -> Result<Option<Entry>> {
        Ok(match self.open(root, name)? {
            None => None,
            Some(Source::File(file)) => Some(Entry::File(File::capture_open(
                file,
                stage,
                dir,
                &mut self.buf,
            )?)),
            Some(Source::Link(link)) => Some(Entry::Link(link)),
        })
    }
}

#[cfg(windows)]
impl Reader {
    // Avoid a metadata syscall for every component of every sibling. Hold each
    // ancestor without delete sharing while it is cached. Open the component
    // itself, never follow junctions or symbolic links.
    fn open(&mut self, root: &Path, name: &str) -> Result<Option<Source>> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        const OPEN_REPARSE_POINT: u32 = 0x00200000;
        const BACKUP_SEMANTICS: u32 = 0x02000000;
        const READ_ATTRIBUTES: u32 = 0x80;
        const REPARSE_POINT: u32 = 0x400;
        crate::pull::validate_path(name)?;
        let parent = name.rsplit_once('/').map_or("", |(dir, _)| dir);
        if parent != self.parent {
            self.guards.clear();
            self.parent.clear();
            let mut path = root.to_owned();
            for part in parent.split_terminator('/') {
                path.push(part);
                let dir = match fs::File::options()
                    .access_mode(READ_ATTRIBUTES)
                    .share_mode(1)
                    .custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS)
                    .open(&path)
                {
                    Ok(f) => f,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                    Err(_) => {
                        self.guards.clear();
                        let path = links::leaf(root, name)?;
                        return open_leaf(&path);
                    }
                };
                let m = dir.metadata()?;
                ensure!(
                    m.file_attributes() & REPARSE_POINT == 0,
                    i18n::ui().reparse_point_in_path_stopped
                );
                ensure!(m.is_dir(), i18n::ui().recovery_locked);
                self.guards.push(dir);
            }
            self.parent.push_str(parent);
        }
        fn open_leaf(path: &Path) -> Result<Option<Source>> {
            match fs::File::options()
                .read(true)
                .custom_flags(OPEN_REPARSE_POINT | BACKUP_SEMANTICS)
                .open(path)
            {
                Ok(f) => {
                    let m = f.metadata()?;
                    if m.is_symlink() {
                        return Ok(Some(Source::Link(Link::read(path, &m)?)));
                    }
                    ensure!(
                        m.file_attributes() & REPARSE_POINT == 0,
                        i18n::ui().reparse_point_in_path_stopped
                    );
                    Ok(Some(Source::File(f)))
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.into()),
            }
        }
        open_leaf(&root.join(name))
    }
}

#[cfg(not(windows))]
impl Reader {
    fn open(&mut self, root: &Path, name: &str) -> Result<Option<Source>> {
        let path = links::leaf(root, name)?;
        if let Some(meta) = links::metadata(&path)?
            && meta.is_symlink()
        {
            return Ok(Some(Source::Link(Link::read(&path, &meta)?)));
        }
        match fs::File::open(safe_path(root, name)?) {
            Ok(f) => Ok(Some(Source::File(f))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

pub(super) fn scan(
    root: &Path,
    rows: BTreeMap<&str, Vec<&str>>,
    dir: Option<&Path>,
) -> Result<BTreeMap<String, Entry>> {
    // A gitlink belongs to the parent index. Don't inspect the nested checkout.
    let rows: Vec<_> = rows
        .into_iter()
        .filter(|(_, e)| e.is_empty() || !e.iter().all(|v| v.starts_with("160000 ")))
        .collect();
    let next = AtomicUsize::new(0);
    const BLOCK: usize = 32;
    let worker = || -> Result<Vec<(String, Entry)>> {
        let mut reader = Reader::default();
        let mut files = Vec::new();
        loop {
            let start = next.fetch_add(BLOCK, Ordering::Relaxed);
            if start >= rows.len() {
                break;
            }
            for (name, entries) in &rows[start..(start + BLOCK).min(rows.len())] {
                let stage = entries
                    .first()
                    .filter(|s| s.ends_with(" 0"))
                    .and_then(|s| s.split(' ').nth(1));
                let file = reader
                    .capture(root, name, stage, dir)
                    .with_context(|| format!("{} · {name}", i18n::ui().recovery_locked))?;
                if let Some(file) = file {
                    files.push((name.to_string(), file));
                }
            }
        }
        Ok(files)
    };
    if rows.len() < 128 {
        return Ok(worker()?.into_iter().collect());
    }
    let workers = std::thread::available_parallelism()
        .map_or(4, usize::from)
        .clamp(2, 8);
    std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let result = worker();
                    if result.is_err() {
                        next.store(rows.len(), Ordering::Relaxed);
                    }
                    result
                })
            })
            .collect();
        let mut all = BTreeMap::new();
        for handle in handles {
            all.extend(
                handle
                    .join()
                    .map_err(|_| anyhow::anyhow!(i18n::ui().repository_task_failed))??,
            );
        }
        Ok(all)
    })
}
