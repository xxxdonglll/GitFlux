//! A DSH npm launcher is not itself executable inside our AppContainer.
//! Snapshot the package's runtime files with their relative names and Node,
//! pin the entire snapshot and stage only those bytes in a fresh directory.
use super::*;

impl Program {
    // Electron's CLI is inside app.asar. Only this known layout is supported.
    // Ignore the command script and use the fixed CLI entry in windows.rs.
    pub(super) fn desktop(exe: PathBuf, repo: Option<&Path>, stop: &Stop<'_>) -> Result<Self> {
        let base = exe.parent().context(i18n::ui().agent_invalid)?;
        ensure!(
            base.parent().is_some() && repo.is_none_or(|r| !in_repo(base, r) && !in_repo(r, base)),
            i18n::ui().agent_invalid
        );
        let mut p = Self::inspect(Kind::Dsh, exe, repo)?;
        p.runtime.desktop = true;
        p.fingerprint = p.snapshot(None, stop)?;
        Ok(p)
    }
    pub(super) fn node(
        entry: PathBuf,
        node: PathBuf,
        repo: Option<&Path>,
        stop: &Stop<'_>,
    ) -> Result<Self> {
        let t = i18n::ui();
        let invalid = t.agent_invalid;
        ensure!(
            entry.ends_with("lib/bin.js")
                && local_chain(&entry)
                && local(&node)
                && local_chain(&node),
            invalid
        );
        let package = entry.parent().and_then(Path::parent).context(invalid)?;
        ensure!(
            repo.is_none_or(|root| !in_repo(package, root) && !in_repo(root, package)),
            invalid
        );
        let manifest = package.join("package.json");
        ensure!(
            local_chain(&manifest)
                && manifest
                    .metadata()
                    .is_ok_and(|m| m.is_file() && m.len() < 1024 * 1024),
            t.agent_runtime_missing
        );
        let meta: serde_json::Value =
            serde_json::from_reader(fs::File::open(manifest)?).context(invalid)?;
        ensure!(
            meta["name"] == "@deepseek-ai/dsh"
                && matches!(
                    meta["bin"]["dsh"].as_str(),
                    Some("lib/bin.js" | "./lib/bin.js")
                ),
            invalid
        );
        let version = meta["version"]
            .as_str()
            .filter(|s| {
                s.len() < 64
                    && s.chars()
                        .all(|c| c.is_ascii_alphanumeric() || ".-+".contains(c))
            })
            .context(invalid)?;
        let mut program = Self::inspect(Kind::Dsh, node.clone(), repo)?;
        program.runtime.node = Some(node);
        program.runtime.version = version.to_owned();
        program.path = entry;
        program.fingerprint = program.snapshot(None, stop)?;
        Ok(program)
    }
    // Keep the trial badge accurate without hashing a large npm tree every
    // two seconds. This watch is only a UI hint. Stage still hashes all bytes.
    #[cfg(windows)]
    pub fn watch_package(&self) -> Result<impl Fn() -> bool + Send + 'static + use<>> {
        use windows_sys::Win32::{
            Foundation::{INVALID_HANDLE_VALUE, WAIT_TIMEOUT},
            Storage::FileSystem::*,
            System::Threading::WaitForSingleObject,
        };
        struct Change(isize);
        impl Drop for Change {
            fn drop(&mut self) {
                // SAFETY: this handle came from FindFirstChangeNotificationW
                // and is owned solely by the trial watcher.
                unsafe {
                    FindCloseChangeNotification(self.0 as _);
                }
            }
        }
        let folder = if self.is_desktop() {
            self.path.parent()
        } else if self.is_node() {
            self.path.parent().and_then(Path::parent)
        } else {
            None
        };
        let watch = if let Some(folder) = folder {
            ensure!(local_chain(folder), i18n::ui().agent_invalid);
            let dir = conflict_sandbox::wide(folder);
            // SAFETY: dir is a terminated local path. Never follow a link
            // to a different installation for a running trial.
            let handle = unsafe {
                FindFirstChangeNotificationW(
                    dir.as_ptr(),
                    1,
                    FILE_NOTIFY_CHANGE_FILE_NAME
                        | FILE_NOTIFY_CHANGE_DIR_NAME
                        | FILE_NOTIFY_CHANGE_SIZE
                        | FILE_NOTIFY_CHANGE_LAST_WRITE,
                )
            };
            ensure!(handle != INVALID_HANDLE_VALUE, i18n::ui().agent_stale);
            Some(Change(handle as isize))
        } else {
            None
        };
        Ok(move || {
            watch.as_ref().is_some_and(|handle| {
                // SAFETY: watch owns the live notification handle through the wait.
                unsafe { WaitForSingleObject(handle.0 as _, 0) != WAIT_TIMEOUT }
            })
        })
    }
    pub(super) fn unchanged(&self, stop: &Stop<'_>) -> Result<bool> {
        Ok(self.entry_current() && self.snapshot(None, stop)? == self.fingerprint)
    }
    #[cfg(all(windows, test))]
    pub(super) fn stage(&self, dir: &Path, stop: &Stop<'_>) -> Result<()> {
        ensure!(
            self.entry_current() && self.snapshot(Some(dir), stop)? == self.fingerprint,
            i18n::ui().agent_untrusted
        );
        Ok(())
    }
    fn snapshot(&self, to: Option<&Path>, stop: &Stop<'_>) -> Result<String> {
        let exe = self.runtime.node.as_deref().unwrap_or(&self.path);
        ensure!(local_chain(exe), i18n::ui().agent_invalid);
        let binary = if let Some(dir) = to {
            let name = if self.is_desktop() {
                discovery::DESKTOP_EXE
            } else if self.is_node() {
                "node.exe"
            } else {
                self.kind.exe()
            };
            let file = dir.join(name);
            fs::copy(exe, &file)?;
            digest(fs::File::open(file)?)?
        } else {
            digest(fs::File::open(exe)?)?
        };
        if !self.is_node() && !self.is_desktop() {
            return Ok(binary);
        }
        let parent = self.path.parent().context(i18n::ui().agent_invalid)?;
        let base = if self.is_desktop() {
            parent
        } else {
            parent.parent().context(i18n::ui().agent_invalid)?
        };
        ensure!(local_chain(base), i18n::ui().agent_invalid);
        let mut tree = Package {
            desktop: self.is_desktop(),
            list: vec![],
            hash: Hash::new(&SHA256),
            files: 0,
            bytes: 0,
        };
        tree.hash.update(binary.as_bytes());
        let dest = to.map(|d| {
            if self.is_desktop() {
                d.to_owned()
            } else {
                d.join("dsh")
            }
        });
        tree.walk(base, Path::new(""), stop, 0)?;
        if self.is_desktop() {
            ensure!(
                tree.list
                    .iter()
                    .any(|(path, len)| path == Path::new("resources/app.asar") && *len > 0),
                i18n::ui().agent_runtime_missing
            );
        }
        // Batch disk reads without making the fingerprint depend on scheduling.
        // Only include bytes we will actually place in the private copy.
        std::thread::scope(|scope| -> Result<()> {
            let mut work = Vec::new();
            for chunk in tree.list.chunks(tree.list.len().div_ceil(12).max(1)) {
                let dest = dest.as_deref();
                work.push(scope.spawn(move || -> Result<Vec<ring::digest::Digest>> {
                    let mut hashes = Vec::with_capacity(chunk.len());
                    let mut previous = PathBuf::new();
                    let mut buf = vec![0u8; 64 * 1024];
                    for (name, len) in chunk {
                        check(stop)?;
                        let mut f = fs::File::open(base.join(name))?;
                        let mut target = if let Some(dir) = dest {
                            let output = dir.join(name);
                            let parent = output.parent().context(i18n::ui().agent_invalid)?;
                            if parent != previous {
                                fs::create_dir_all(parent)?;
                                previous = parent.to_owned();
                            }
                            Some(fs::File::create_new(output)?)
                        } else {
                            None
                        };
                        let mut remaining = *len;
                        let mut hash = Hash::new(&SHA256);
                        while remaining > 0 {
                            check(stop)?;
                            let n = remaining.min(buf.len() as u64) as usize;
                            f.read_exact(&mut buf[..n])?;
                            hash.update(&buf[..n]);
                            if let Some(file) = &mut target {
                                file.write_all(&buf[..n])?;
                            }
                            remaining -= n as u64;
                        }
                        ensure!(f.metadata()?.len() == *len, i18n::ui().agent_stale);
                        hashes.push(hash.finish());
                    }
                    Ok(hashes)
                }));
            }
            for worker in work {
                for h in worker
                    .join()
                    .map_err(|_| anyhow!(i18n::ui().agent_invalid))??
                {
                    tree.hash.update(h.as_ref())
                }
            }
            Ok(())
        })?;
        Ok(tree
            .hash
            .finish()
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect())
    }
}

struct Package {
    desktop: bool,
    list: Vec<(PathBuf, u64)>,
    hash: Hash,
    files: usize,
    bytes: u64,
}
impl Package {
    fn walk(&mut self, base: &Path, rel: &Path, stop: &Stop<'_>, depth: usize) -> Result<()> {
        let invalid = i18n::ui().agent_invalid;
        ensure!(depth < 64, invalid);
        let mut children = fs::read_dir(base.join(rel))?.collect::<std::io::Result<Vec<_>>>()?;
        children.sort_unstable_by_key(|c| c.file_name());
        for c in children {
            check(stop)?;
            self.files += 1;
            ensure!(self.files <= 250_000, invalid);
            let name = c.file_name();
            let name = name.to_str().context(invalid)?;
            if name.starts_with('.') {
                continue;
            }
            let path = c.path();
            let sub = rel.join(name);
            if self.desktop {
                if depth == 0
                    && !matches!(
                        name,
                        "resources"
                            | "icudtl.dat"
                            | "snapshot_blob.bin"
                            | "v8_context_snapshot.bin"
                    )
                    && !name.ends_with(".dll")
                {
                    continue;
                }
                if depth == 1 && !matches!(name, "app.asar" | "app.asar.unpacked") {
                    continue;
                }
            } else if depth == 0 && !matches!(name, "lib" | "node_modules" | "package.json") {
                continue;
            }
            let m = c.metadata()?;
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                ensure!(
                    m.file_attributes()
                        & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
                        == 0,
                    invalid
                );
            }
            ensure!(!m.is_symlink(), invalid);
            if m.is_dir() {
                if depth == 0 && self.desktop && name != "resources" {
                    continue;
                }
                if matches!(
                    name,
                    "tests" | "__tests__" | "docs" | "examples" | "coverage"
                ) {
                    continue;
                }
                if rel.ends_with("node_modules/@deepseek-ai")
                    && (name.starts_with("libreoffice-kit-")
                        || name.starts_with("dsh-client-ui-")
                        || name.starts_with("dsh-web-frontend"))
                {
                    continue;
                }
                self.walk(base, &sub, stop, depth + 1)?;
                continue;
            }
            if !m.is_file()
                || !matches!(
                    path.extension().and_then(|s| s.to_str()),
                    Some(
                        "js" | "mjs"
                            | "cjs"
                            | "json"
                            | "wasm"
                            | "node"
                            | "yml"
                            | "yaml"
                            | "dll"
                            | "txt"
                            | "md"
                            | "pem"
                            | "dat"
                            | "asar"
                            | "bin"
                    )
                )
            {
                continue;
            }
            if name.eq_ignore_ascii_case("README.md") || name.eq_ignore_ascii_case("CHANGELOG.md") {
                continue;
            }
            self.bytes = self.bytes.saturating_add(m.len());
            ensure!(
                self.bytes < 2 * 1024 * 1024 * 1024
                    && m.len()
                        <= if self.desktop {
                            1024 * 1024 * 1024
                        } else {
                            256 * 1024 * 1024
                        },
                invalid
            );
            let key = sub.to_str().context(invalid)?.as_bytes();
            self.hash.update(&(key.len() as u64).to_le_bytes());
            self.hash.update(key);
            self.list.push((sub, m.len()));
        }
        Ok(())
    }
}
