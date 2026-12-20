//! Optional project-local opt-in. A model cannot select an executable or supply arguments.
use super::*;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};
mod unity;

#[derive(Default)]
pub struct Verification {
    pub checker: Option<PathBuf>,
    pub unity: Option<PathBuf>,
}
fn run_tool(repo: &Repository, exe: &Path, dir: &Path, args: &[&str], c: &Cancel) -> Result<()> {
    ensure!(
        exe.is_absolute()
            && exe.symlink_metadata().is_ok_and(|m| m.is_file())
            && !exe.canonicalize()?.starts_with(repo.path().canonicalize()?),
        "验证程序必须是仓库外已授权的本机程序"
    );
    #[cfg(windows)]
    ensure!(
        exe.extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("exe")),
        "请选择可信 .exe 文件"
    );
    ensure!(!c.cancelled(), "已取消验证");
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .current_dir(dir)
        .env_clear()
        .env("TEMP", dir)
        .env("TMP", dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
        if let Some(root) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", &root)
                .env("PATH", Path::new(&root).join("System32"));
        }
    }
    let mut child = cmd.spawn().context("验证工具无法启动")?;
    let start = Instant::now();
    loop {
        if c.cancelled() || start.elapsed() > Duration::from_secs(90) {
            let _ = child.kill();
            let _ = child.wait();
            bail!(if c.cancelled() {
                "已取消验证"
            } else {
                "验证超时"
            })
        }
        if let Some(status) = child.try_wait()? {
            if status.code() == Some(2) {
                bail!("没有匹配的验证用例")
            }
            ensure!(status.success(), "项目验证失败，保留原始冲突");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}
fn export(repo: &Repository, writes: &[WriteFile], dir: &Path, c: &Cancel) -> Result<()> {
    let list = repo.git.query(&["ls-files", "-sz"], c, 16 * 1024 * 1024)?;
    let ignored = lookup::ignored(repo, &[], c)?;
    let mut files = vec![];
    let mut size = 0;
    for entry in std::str::from_utf8(&list)?.split_terminator('\0') {
        let (meta, path) = entry.split_once('\t').context(CHANGED)?;
        if writes.iter().any(|w| w.name == path) {
            continue;
        }
        let mut fields = meta.split_whitespace();
        let mode = fields.next();
        let oid = fields.next().context(CHANGED)?;
        ensure!(
            fields.next() == Some("0"),
            "还有未解决文件，暂不运行项目验证"
        );
        if !matches!(mode, Some("100644" | "100755"))
            || !lookup::allowed(path)
            || ignored.contains(path)
        {
            continue;
        }
        files.push((oid, path));
    }
    ensure!(files.len() <= 30_000, "验证副本文件过多");
    let mut add = |path: &str, data: &[u8]| -> Result<()> {
        size += data.len();
        ensure!(size <= 256 * 1024 * 1024, "验证副本过大");
        let dest = safe_path(dir, path)?;
        fs::create_dir_all(dest.parent().context(CHANGED)?)?;
        fs::File::create_new(dest)?.write_all(data)?;
        Ok(())
    };
    for group in files.chunks(64) {
        let ids = group.iter().map(|v| v.0).collect::<Vec<_>>();
        for ((_, path), data) in group.iter().zip(repo.git.snapshot_blobs(&ids, c)?) {
            if std::str::from_utf8(&data).is_ok_and(|s| !ai::sensitive(s)) {
                add(path, &data)?;
            }
        }
    }
    for w in writes {
        add(&w.name, w.new.as_bytes())?;
    }
    Ok(())
}
impl Verification {
    pub(super) fn run(
        &self,
        repo: &Repository,
        round: &Round,
        writes: &[WriteFile],
        verify: bool,
        c: &Cancel,
        progress: &dyn Fn(String),
    ) -> Result<String> {
        let mut unity_checked = false;
        for w in writes {
            let name = w.name.to_ascii_lowercase();
            if name.ends_with(".meta") || name.ends_with(".unity") || name.ends_with(".prefab") {
                progress(format!("核对资源引用 · {}", w.name));
                let input = round
                    .inputs
                    .iter()
                    .find(|f| f.file.path == w.name)
                    .context(CHANGED)?;
                unity::check(repo, input, w, self.unity.as_deref(), c)?;
                unity_checked = true;
            }
        }
        let scope = if unity_checked {
            "内容和资源引用已检查"
        } else {
            "内容与修改范围已检查"
        };
        if !verify && round.inputs.len() < ai::GROUP_AT && !unity_checked {
            return Ok(format!("{scope} · 简单合并未运行项目测试"));
        }
        let Some(exe) = self.checker.as_deref() else {
            return Ok(format!("{scope} · 未授权项目测试，未执行"));
        };
        progress("在临时副本运行项目验证…".into());
        let copy = tempfile::tempdir()?;
        export(repo, writes, copy.path(), c)?;
        run_tool(repo, exe, copy.path(), &[], c)?;
        Ok(format!("{scope} · 项目验证通过"))
    }
}
