//! Discovery uses metadata and bounded local reads only. Shell launchers are
//! hints about layout, never commands to run or parse as user input.
use super::*;
use std::collections::HashSet;

pub(super) const DESKTOP_EXE: &str = "DeepSeek Harness.exe";
const DSH_PYTHON: &str =
    "Lib/site-packages/deepseek_harness_runtime/runtime/deepseek-harness-sdk-runtime-win-x64.exe";
fn desktop_cli(dir: &Path) -> Option<PathBuf> {
    if !dir.ends_with("resources/runtime/cli/bin") {
        return None;
    }
    Some(dir.ancestors().nth(4)?.join(DESKTOP_EXE))
}

fn env(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|p| fixed(p))
}

#[cfg(windows)]
fn authorized_target(path: &Path) -> bool {
    let roots = [
        ("USERPROFILE", ".codex/packages/standalone"),
        ("USERPROFILE", ".local/bin"),
        ("USERPROFILE", ".dsh/bin"),
        ("USERPROFILE", ".codex/bin"),
        ("LOCALAPPDATA", "OpenAI/Codex"),
        ("LOCALAPPDATA", "Programs/OpenAI/Codex"),
        ("LOCALAPPDATA", "Programs/DeepSeek"),
        ("LOCALAPPDATA", "nodejs"),
        ("APPDATA", "npm/node_modules/@openai"),
        ("APPDATA", "npm/node_modules/@deepseek-ai"),
        ("ProgramFiles", "nodejs"),
    ];
    roots
        .iter()
        .any(|(var, folder)| env(var).is_some_and(|p| in_repo(path, &p.join(folder))))
}

// Walk parents before following a junction. A final canonicalize alone could
// already have accessed a share or a file inside the project.
pub(super) fn resolve(path: &Path, repo: Option<&Path>) -> Result<Option<PathBuf>> {
    let error = i18n::ui().agent_invalid;
    let mut path = path.to_owned();
    'links: for _ in 0..12 {
        ensure!(
            fixed(&path) && !repo.is_some_and(|r| in_repo(&path, r)),
            error
        );
        let mut current = PathBuf::new();
        let mut parts = path.components();
        while let Some(part) = parts.next() {
            current.push(part);
            if !current.is_absolute() {
                continue;
            }
            let m = match current.symlink_metadata() {
                Ok(m) => m,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
                Err(_) => bail!(error),
            };
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
                if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    let target = fs::read_link(&current).context(error)?;
                    let target = target.to_str().context(error)?;
                    let dest = PathBuf::from(target.strip_prefix(r"\\?\").unwrap_or(target));
                    ensure!(fixed(&dest) && authorized_target(&dest), error);
                    path = if parts.as_path().as_os_str().is_empty() {
                        dest
                    } else {
                        dest.join(parts.as_path())
                    };
                    continue 'links;
                }
            }
            #[cfg(not(windows))]
            ensure!(!m.is_symlink(), error);
        }
        return Ok(Some(path));
    }
    bail!(error)
}

#[derive(Default)]
struct Locations {
    files: Vec<PathBuf>,
    entries: Vec<PathBuf>,
    nodes: Vec<PathBuf>,
    launcher: bool,
}

impl Locations {
    fn add_bin(&mut self, dir: &Path, kind: Kind) {
        self.files.push(dir.join(kind.exe()));
        if kind == Kind::Dsh {
            if let Some(exe) = desktop_cli(dir) {
                self.files.push(exe);
            }
            self.nodes.push(dir.join("node.exe"));
            self.entries
                .push(dir.join("node_modules/@deepseek-ai/dsh/lib/bin.js"));
            self.entries.push(dir.join("dsh.cmd"));
            self.files
                .push(dir.join("deepseek-harness-sdk-runtime-win-x64.exe"));
        } else {
            for root in [
                "node_modules/@openai/codex/node_modules/@openai/codex-win32-x64",
                "node_modules/@openai/codex",
            ] {
                for sub in ["bin", "codex"] {
                    self.files.push(
                        dir.join(root)
                            .join("vendor/x86_64-pc-windows-msvc")
                            .join(sub)
                            .join(kind.exe()),
                    );
                }
            }
        }
    }
    fn versioned(&mut self, root: &Path, tail: &str, repo: Option<&Path>) {
        let Ok(Some(dir)) = resolve(root, repo) else {
            return;
        };
        let Ok(reader) = fs::read_dir(dir) else {
            return;
        };
        let mut versions: Vec<_> = reader
            .flatten()
            .take(128)
            .filter_map(|e| {
                let info = e.metadata().ok()?;
                if !info.is_dir() {
                    return None;
                }
                Some((info.modified().ok(), e.path().join(tail)))
            })
            .collect();
        versions.sort_unstable_by(|a, b| b.cmp(a));
        self.files.extend(versions.into_iter().map(|v| v.1));
    }
    fn new(kind: Kind, repo: Option<&Path>) -> Self {
        let mut dirs = Self::default();
        if let Ok(p) = kind.legacy_path() {
            dirs.files.push(p)
        }
        if let Some(home) = env("USERPROFILE") {
            dirs.files.push(home.join(".local/bin").join(kind.exe()));
            match kind {
                Kind::Codex => {
                    dirs.files.push(home.join(".codex/bin/codex.exe"));
                    dirs.files
                        .push(home.join(".codex/packages/standalone/current/bin/codex.exe"));
                }
                Kind::Dsh => dirs.add_bin(&home.join(".dsh/bin"), kind),
            }
        }
        if let Some(base) = env("LOCALAPPDATA") {
            if kind == Kind::Codex {
                dirs.files
                    .push(base.join("Programs/OpenAI/Codex/bin/codex.exe"));
                dirs.files.push(base.join("OpenAI/Codex/bin/codex.exe"));
                dirs.versioned(&base.join("OpenAI/Codex/bin"), "codex.exe", repo);
                dirs.files
                    .push(base.join("Programs/Codex/resources/codex.exe"));
            } else {
                for app in ["DeepSeek", "DeepSeek Harness", "DSH", "deepseek-harness"] {
                    let runtime = base.join("Programs").join(app).join("resources/runtime");
                    dirs.add_bin(&runtime.join("cli/bin"), kind);
                    dirs.nodes.push(runtime.join("node/bin/node.exe"));
                    dirs.nodes.push(runtime.join("node/node.exe"));
                }
                dirs.nodes.push(base.join("nodejs/node.exe"));
                dirs.versioned(&base.join("Programs/Python"), DSH_PYTHON, repo);
            }
        }
        if kind == Kind::Dsh
            && let Some(programs) = env("ProgramFiles")
        {
            dirs.add_bin(
                &programs.join("DeepSeek Harness/resources/runtime/cli/bin"),
                kind,
            );
            dirs.nodes.push(programs.join("nodejs/node.exe"));
        }
        if let Some(roaming) = env("APPDATA") {
            dirs.add_bin(&roaming.join("npm"), kind)
        }
        if let Some(path) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path).filter(|p| fixed(p)) {
                dirs.add_bin(&dir, kind);
                if kind == Kind::Dsh
                    && dir.ends_with("Scripts")
                    && let Some(base) = dir.parent()
                {
                    dirs.files.push(base.join(DSH_PYTHON));
                }
            }
        }
        dirs
    }
}

impl Kind {
    pub fn candidates(self, ai: &AiPreferences, repo: Option<&Path>) -> Result<Vec<Program>> {
        self.scan(ai, repo, &|| false)
    }

    pub fn scan(
        self,
        ai: &AiPreferences,
        repo: Option<&Path>,
        stop: &Stop<'_>,
    ) -> Result<Vec<Program>> {
        self.scan_except(ai, repo, stop, None)
    }
    // Keep a broken manual selection visible and offer other local versions.
    // A fallback candidate never silently replaces the explicit selection.
    pub fn settings_scan(
        self,
        ai: &AiPreferences,
        repo: Option<&Path>,
        stop: &Stop<'_>,
    ) -> (Result<Option<Program>>, Vec<Program>) {
        let mut others = vec![];
        let selected = self.scan(ai, repo, stop).map(|programs| {
            let mut programs = programs.into_iter();
            let first = programs.next();
            others.extend(programs);
            first
        });
        if self.configured(ai).is_some() && !stop() {
            let current = selected
                .as_ref()
                .ok()
                .and_then(Option::as_ref)
                .map(|p| p.path.as_path());
            let mut auto = ai.clone();
            self.select(&mut auto, None, None);
            if let Ok(more) = self.scan_except(&auto, repo, stop, current) {
                others.extend(more);
            }
        }
        (selected, others)
    }
    fn scan_except(
        self,
        ai: &AiPreferences,
        repo: Option<&Path>,
        stop: &Stop<'_>,
        skip: Option<&Path>,
    ) -> Result<Vec<Program>> {
        check(stop)?;
        let mut paths = Locations::new(self, repo);
        let explicit = self.configured(ai);
        if let Some(path) = explicit {
            paths.files.clear();
            paths.entries.clear();
            if self == Self::Dsh && !local(path) {
                if path.ends_with("dsh.cmd")
                    && let Some(exe) = path.parent().and_then(desktop_cli)
                {
                    paths.files.push(exe);
                }
                paths.entries.push(path.into());
            } else {
                if self == Self::Dsh
                    && path.ends_with("Scripts/dsh.exe")
                    && let Some(dir) = path.parent().and_then(Path::parent)
                {
                    paths.files.push(dir.join(DSH_PYTHON));
                }
                paths.files.push(path.into());
            }
        }
        let mut seen = HashSet::new();
        if let Some(skip) = skip {
            seen.insert(skip.to_owned());
        }
        let mut found = Vec::new();
        let mut failure = None;
        let t = i18n::ui();
        for file in paths.files {
            check(stop)?;
            let path = match resolve(&file, repo) {
                Ok(Some(path)) => path,
                Err(e) if explicit.is_some() => return Err(e),
                _ => continue,
            };
            if !local(&path) || !seen.insert(path.clone()) {
                continue;
            }
            // Python's Scripts/dsh.exe is a console stub. Its actual runtime
            // lives under site-packages and must be staged independently.
            if self == Self::Dsh
                && path.parent().is_some_and(|p| p.ends_with("Scripts"))
                && path.metadata().is_ok_and(|m| m.len() < 2 * 1024 * 1024)
            {
                paths.launcher = true;
                continue;
            }
            let program = if self == Kind::Dsh
                && path
                    .file_name()
                    .is_some_and(|p| p.eq_ignore_ascii_case(DESKTOP_EXE))
            {
                Program::desktop(path, repo, stop)
            } else {
                Program::inspect(self, path, repo)
            };
            match program {
                Ok(mut p) => {
                    p.runtime.entry = Some(file);
                    found.push(p)
                }
                Err(e) => {
                    failure.get_or_insert(e);
                }
            }
        }
        for hint in paths.entries {
            check(stop)?;
            let path = match resolve(&hint, repo) {
                Ok(Some(path)) => path,
                Err(e) if explicit.is_some() => return Err(e),
                _ => continue,
            };
            let launcher = path.file_name().is_some_and(|n| {
                n.eq_ignore_ascii_case("dsh.cmd") || n.eq_ignore_ascii_case("dsh.ps1")
            });
            let base = path.parent().context(t.agent_invalid)?;
            let entries = if launcher {
                paths.launcher = true;
                paths.nodes.insert(0, base.join("node.exe"));
                let mut hints = vec![base.join("node_modules/@deepseek-ai/dsh/lib/bin.js")];
                if base.ends_with("bin")
                    && let Some(cli) = base.parent()
                {
                    hints.push(cli.join("lib/bin.js"));
                    hints.push(cli.join("node_modules/@deepseek-ai/dsh/lib/bin.js"));
                    if let Some(runtime) = cli.parent() {
                        paths.nodes.insert(0, runtime.join("node/bin/node.exe"));
                    }
                }
                hints
            } else if path.ends_with("lib/bin.js") {
                vec![path]
            } else {
                if explicit.is_some() {
                    bail!(t.agent_invalid)
                }
                continue;
            };
            for entry in entries {
                let Ok(Some(entry)) = resolve(&entry, repo) else {
                    continue;
                };
                if !seen.insert(entry.clone()) {
                    continue;
                }
                paths.launcher = true;
                // A confirmed npm package is saved by lib/bin.js, not its
                // shell shim. Reconstruct its own Node before searching PATH.
                let mut nearby = Vec::new();
                if let Some(package) = entry.parent().and_then(Path::parent) {
                    if package.ends_with("node_modules/@deepseek-ai/dsh")
                        && let Some(bin) = package.ancestors().nth(3)
                    {
                        nearby.push(bin.join("node.exe"));
                    }
                    if package.ends_with("runtime/cli")
                        && let Some(root) = package.parent()
                    {
                        nearby.push(root.join("node/bin/node.exe"));
                        nearby.push(root.join("node/node.exe"));
                    }
                }
                let Some(node) = nearby
                    .iter()
                    .chain(&paths.nodes)
                    .find_map(|path| resolve(path, repo).ok().flatten().filter(|p| p.is_file()))
                else {
                    continue;
                };
                match Program::node(entry, node, repo, stop) {
                    Ok(p) => found.push(p),
                    Err(e) => {
                        failure.get_or_insert(e);
                    }
                }
            }
        }
        if found.is_empty() {
            if let Some(e) = failure {
                return Err(e);
            }
            if paths.launcher {
                bail!(t.agent_runtime_missing)
            }
            if explicit.is_some() {
                bail!(t.agent_path_missing)
            }
        }
        for p in &mut found {
            p.direct = self.direct(ai);
            p.runtime.alternate = match self {
                Self::Codex => ai.codex_use_dedicated,
                Self::Dsh => ai.dsh_use_key,
            };
            p.runtime.consent = self.configured(ai) == Some(&p.path)
                && self.trust(ai) == Some(p.approval().as_str());
        }
        check(stop)?;
        let last = match self {
            Kind::Codex => ai.codex_last_verified.as_ref(),
            Kind::Dsh => ai.dsh_last_verified.as_ref(),
        };
        found.sort_by_key(|p| (!p.trusted(ai), last != Some(&p.fingerprint)));
        Ok(found)
    }

    pub fn detect(self, ai: &AiPreferences, repo: Option<&Path>) -> Result<Option<Program>> {
        Ok(self.candidates(ai, repo)?.into_iter().next())
    }
}

impl Program {
    pub fn remember(&self, ai: &mut AiPreferences) {
        let last = match self.kind {
            Kind::Codex => &mut ai.codex_last_verified,
            Kind::Dsh => &mut ai.dsh_last_verified,
        };
        *last = Some(self.fingerprint.clone());
    }
    pub fn approval(&self) -> String {
        format!("login-v1:{}", self.fingerprint)
    }
    pub fn alternate(&self) -> bool {
        self.runtime.alternate
    }
    pub fn version_label(&self) -> &str {
        if self.fingerprint == self.kind.legacy_fingerprint() {
            return self.kind.legacy_version();
        }
        &self.runtime.version
    }
    pub fn is_desktop(&self) -> bool {
        self.runtime.desktop
    }
    pub fn is_node(&self) -> bool {
        self.runtime.node.is_some()
    }
    pub fn node_path(&self) -> Option<&Path> {
        self.runtime.node.as_deref()
    }
    pub fn signed(&self) -> bool {
        self.runtime.publisher
    }
    pub fn source(&self) -> &Path {
        self.runtime.entry.as_deref().unwrap_or(&self.path)
    }
    pub(super) fn entry_current(&self) -> bool {
        resolve(self.source(), None).is_ok_and(|path| path.as_ref() == Some(&self.path))
    }
}

#[derive(Default, Clone, Debug)]
pub(super) struct Runtime {
    pub(super) entry: Option<PathBuf>,
    pub(super) node: Option<PathBuf>,
    pub(super) desktop: bool,
    pub(super) version: String,
    pub(super) publisher: bool,
    pub(super) alternate: bool,
    pub(super) consent: bool,
}
