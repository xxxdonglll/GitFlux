//! Only pinned x64 releases. Never run an installer, package manager, or
//! post-install script. Extract only the one approved file from a wheel.
use super::*;
use std::io::{Seek, SeekFrom};
use std::time::Duration;

const CODEX: &str = "8d06dc231dba649c7d48d3eecab239c452a1ac498c41dd6492a6f301b90a22ce";
const DSH: &str = "6b8cc6498a7ba84b58d1042754ded337fab176374a2e4a4b6fe49775d38bdc39";
const WHEEL: &str = "869fa6783aaf9034771276c6550729380be4cb2414c80a53f5443f076ee1884c";
const LIMIT: u64 = 512 * 1024 * 1024;
impl Kind {
    pub fn version(self) -> &'static str {
        match self {
            Self::Codex => "0.170.0",
            Self::Dsh => "0.3.0rc2",
        }
    }
    pub(super) fn pinned(self) -> &'static str {
        match self {
            Self::Codex => CODEX,
            Self::Dsh => DSH,
        }
    }
    pub(super) fn installed_path(self) -> Result<PathBuf> {
        Ok(profile()?
            .join("bin")
            .join(format!("{}-{}", self.label(), self.version()))
            .join(self.exe()))
    }
    pub fn install(self, repo: Option<&Path>, stop: &Stop<'_>) -> Result<Program> {
        #[cfg(test)]
        tests::trace("install");
        let path = self.installed_path()?;
        let dir = path.parent().context(i18n::ui().agent_invalid)?;
        ensure!(
            local(&path) && repo.is_none_or(|p| !dir.starts_with(p)),
            i18n::ui().agent_invalid
        );
        check(stop)?;
        if !path.try_exists()? {
            fs::create_dir_all(dir)?;
            if let Some(root) = repo {
                ensure!(
                    !dir.canonicalize()?.starts_with(root.canonicalize()?),
                    i18n::ui().agent_invalid
                )
            }
            let url = match self {
                Self::Codex => {
                    "https://github.com/openai/codex/releases/download/rust-v0.170.0/codex-x86_64-pc-windows-msvc.exe"
                }
                Self::Dsh => {
                    "https://files.pythonhosted.org/packages/08/8b/14c50463b89eb3da57555e471ed0a1051a85d4bb48da967fe6538f5c1082/deepseek_harness_runtime_bin-0.3.0rc2-py3-none-win_amd64.whl"
                }
            };
            let mut temp = tempfile::NamedTempFile::new_in(dir)?;
            // A pinned local release may have appeared after the last scan.
            // Recheck the copy; do not trust the source path to stay unchanged.
            if let Some(found) = self
                .detect(&AiPreferences::default(), repo)?
                .filter(Program::official)
            {
                transfer(fs::File::open(found.path)?, &mut temp, self.pinned(), stop)?;
            } else if self == Self::Codex {
                download(url, temp.as_file_mut(), CODEX, stop)?;
            } else {
                let mut wheel = tempfile::tempfile_in(dir)?;
                download(url, &mut wheel, WHEEL, stop)?;
                wheel.seek(SeekFrom::Start(0))?;
                let mut archive = zip::ZipArchive::new(wheel)?;
                let exe = archive.by_name(
                    "deepseek_harness_runtime/runtime/deepseek-harness-sdk-runtime-win-x64.exe",
                )?;
                transfer(exe, &mut temp, DSH, stop)?;
            }
            check(stop)?;
            temp.as_file().sync_all()?;
            temp.persist_noclobber(&path)?;
        }
        let program = Program::inspect(self, path, repo)?;
        ensure!(
            program.fingerprint == self.pinned(),
            i18n::ui().agent_untrusted
        );
        Ok(program)
    }
}
// Global deadline and idle-read deadline are independent. A paused proxy
// must not leave Cancel waiting for the full download deadline.
fn download(url: &str, dest: &mut fs::File, expected: &str, stop: &Stop<'_>) -> Result<()> {
    check(stop)?;
    #[cfg(test)]
    tests::trace("download");
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let result = rt.block_on(async {
        let request = async {
            let interrupted = |_: reqwest::Error| anyhow!(i18n::ui().download_interrupted_retry);
            let client = reqwest::Client::builder()
                .https_only(true)
                .user_agent("GitFlux")
                .timeout(Duration::from_secs(600))
                .connect_timeout(Duration::from_secs(12))
                .read_timeout(Duration::from_secs(30))
                .build()
                .map_err(interrupted)?;
            let mut body = client
                .get(url)
                .send()
                .await
                .map_err(interrupted)?
                .error_for_status()
                .map_err(interrupted)?;
            ensure!(
                body.content_length().is_none_or(|n| n <= LIMIT),
                i18n::ui().agent_invalid
            );
            let mut total = 0u64;
            let mut hash = Hash::new(&SHA256);
            while let Some(buf) = body.chunk().await.map_err(interrupted)? {
                check(stop)?;
                total += buf.len() as u64;
                ensure!(total <= LIMIT, i18n::ui().agent_invalid);
                hash.update(&buf);
                dest.write_all(&buf)?;
            }
            verify(hash, expected)
        };
        let mut task = std::pin::pin!(request);
        loop {
            check(stop)?;
            if let Ok(result) = tokio::time::timeout(Duration::from_millis(80), &mut task).await {
                break result;
            }
        }
    });
    rt.shutdown_background();
    check(stop)?;
    result
}
fn transfer(
    mut src: impl Read,
    mut dest: impl Write,
    expected: &str,
    stop: &Stop<'_>,
) -> Result<()> {
    let mut hash = Hash::new(&SHA256);
    let mut n = 0;
    let mut buf = [0; 65536];
    loop {
        check(stop)?;
        let count = src.read(&mut buf)?;
        if count == 0 {
            break;
        }
        n += count as u64;
        ensure!(n <= LIMIT, i18n::ui().agent_invalid);
        hash.update(&buf[..count]);
        dest.write_all(&buf[..count])?;
    }
    verify(hash, expected)
}
fn verify(hash: Hash, expected: &str) -> Result<()> {
    let digest: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    ensure!(digest == expected, i18n::ui().agent_untrusted);
    Ok(())
}
#[test]
fn corrupt_or_cancelled_download_is_rejected() {
    assert!(transfer(&b"modified"[..], std::io::sink(), DSH, &|| false).is_err());
    let mut sink = Vec::new();
    assert!(transfer(&b"download"[..], &mut sink, DSH, &|| true).is_err());
    assert!(sink.is_empty());
}
