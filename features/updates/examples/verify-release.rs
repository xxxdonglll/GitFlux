//! Validate the exact local or public feed through the production verifier.
use anyhow::{Result, ensure};
use std::{fs::File, io::Read, path::PathBuf};
use update_windows::Install;
use updates::{Github, Progress, Source};
struct Local(PathBuf);
impl Source for Local {
    fn open(&self, path: &str, _: bool) -> Result<Box<dyn Read>> {
        let name = path.rsplit('/').next().unwrap();
        ensure!(!name.contains([':', '\\']) && !name.starts_with('.'));
        Ok(Box::new(File::open(self.0.join(name))?))
    }
}
fn run(source: &impl Source) -> Result<()> {
    let scratch = tempfile::tempdir()?;
    let i = Install(scratch.path().to_owned());
    std::fs::create_dir(i.0.join("versions"))?;
    std::fs::write(i.0.join("current"), "0.0.0")?;
    let r = updates::check(source, Some(&i), "0.0.0")?.unwrap();
    ensure!(r.version == env!("CARGO_PKG_VERSION"));
    ensure!(updates::check(source, Some(&i), &r.version)?.is_none());
    updates::download(source, &i, &r, &Progress::default())?;
    println!(
        "Verified v{} feed, same-version skip, signed package and file receipts",
        r.version
    );
    Ok(())
}
fn main() -> Result<()> {
    match std::env::args_os().nth(1) {
        Some(d) => run(&Local(d.into())),
        None => run(&Github),
    }
}
