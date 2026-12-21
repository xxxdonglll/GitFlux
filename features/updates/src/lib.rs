//! Signed, anonymous GitHub Releases feed. No Git config, remote or token input.
use anyhow::{Context, Result, bail, ensure};
mod config;
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
};
use update_core::{MANIFEST, REPO, Release};
use update_windows::Install;
#[derive(Default)]
pub struct Progress {
    pub percent: AtomicU8,
    pub cancelled: AtomicBool,
}
impl Progress {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }
    pub fn percent(&self) -> u8 {
        self.percent.load(Ordering::Relaxed)
    }
}
pub trait Source {
    fn open(&self, path: &str, package: bool) -> Result<Box<dyn Read>>;
}
pub struct Github;
impl Source for Github {
    fn open(&self, path: &str, package: bool) -> Result<Box<dyn Read>> {
        let tls = ureq::tls::TlsConfig::builder()
            .provider(ureq::tls::TlsProvider::NativeTls)
            .root_certs(ureq::tls::RootCerts::PlatformVerifier)
            .build();
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .timeout_global(Some(if package {
                config::DOWNLOAD
            } else {
                config::METADATA
            }))
            .timeout_connect(Some(config::CONNECT))
            .timeout_recv_body(Some(config::READ))
            .build()
            .into();
        let response = agent
            .get(format!("{REPO}/releases/{path}"))
            .header("User-Agent", "GitFlux-Updater")
            .header("Cache-Control", "no-cache")
            .call()
            .map_err(|err| match err {
                ureq::Error::StatusCode(404) => anyhow::anyhow!(i18n::ui().missing_release_assets),
                ureq::Error::StatusCode(403 | 429) => {
                    anyhow::anyhow!(i18n::ui().github_rate_limit_reached_try_later)
                }
                ureq::Error::Timeout(_) => anyhow::anyhow!(i18n::ui().github_timed_out_try_again),
                _ => anyhow::anyhow!(i18n::ui().github_network_error),
            })?;
        ensure!(
            response.status() == 200,
            i18n::ui().unexpected_github_status
        );
        Ok(Box::new(response.into_body().into_reader()))
    }
}
fn small(source: &impl Source, path: &str, max: u64) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    source
        .open(path, false)?
        .take(max + 1)
        .read_to_end(&mut b)?;
    ensure!(b.len() as u64 <= max, i18n::ui().update_metadata_too_large);
    Ok(b)
}
fn latest(source: &impl Source) -> Result<Release> {
    // GitHub's latest/download endpoint excludes prereleases and drafts.
    let prefix = format!("latest/download/{MANIFEST}");
    let body = small(source, &prefix, config::METADATA_BYTES)?;
    let sig = small(source, &format!("{prefix}.sig"), 64)?;
    Release::parse(&body, &sig)
}
pub fn check(
    source: &impl Source,
    install: Option<&Install>,
    current: &str,
) -> Result<Option<Release>> {
    let r = latest(source)?;
    if !r.newer(current)? {
        return Ok(None);
    }
    if install.is_some_and(|i| i.blocked(&r)) {
        bail!(i18n::ui().version_rolled_back_wait_for_a_newer)
    }
    Ok(Some(r))
}
pub fn download(
    source: &impl Source,
    install: &Install,
    selected: &Release,
    progress: &Progress,
) -> Result<()> {
    let r = latest(source)?;
    ensure!(
        r.version == selected.version && r.sha256 == selected.sha256 && r.length == selected.length,
        i18n::ui().release_changed_check_again
    );
    ensure!(
        r.newer(&install.current()?)? && !install.blocked(&r),
        i18n::ui().version_unavailable
    );
    let mut body = source.open(&format!("download/v{}/{}", r.version, r.filename()), true)?;
    let mut file = tempfile::tempfile_in(&install.0).context(i18n::ui().update_location_error)?;
    transfer(&mut body, &mut file, r.length, progress)?;
    file.sync_all()?;
    install.stage(&r, file)?;
    Ok(())
}
fn transfer(mut source: impl Read, mut dest: impl Write, len: u64, p: &Progress) -> Result<()> {
    let mut buf = [0; config::BUFFER_BYTES];
    let mut n = 0;
    loop {
        ensure!(!p.cancelled(), i18n::ui().download_canceled);
        let read = source
            .read(&mut buf)
            .context(i18n::ui().download_interrupted_retry)?;
        if read == 0 {
            break;
        }
        n += read as u64;
        ensure!(n <= len, i18n::ui().unexpected_update_size);
        dest.write_all(&buf[..read])
            .context(i18n::ui().cannot_save_update_check_disk_space)?;
        p.percent.store((n * 100 / len) as u8, Ordering::Relaxed);
    }
    ensure!(n == len, i18n::ui().incomplete_download_retry);
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounded_and_cancellable() {
        let p = Progress::default();
        let mut out = Vec::new();
        transfer(&b"abc"[..], &mut out, 3, &p).unwrap();
        assert_eq!(out, b"abc");
        assert_eq!(p.percent(), 100);
        assert!(transfer(&b"ab"[..], &mut out, 3, &p).is_err());
        assert!(transfer(&b"abcd"[..], &mut out, 3, &p).is_err());
        p.cancel();
        assert!(transfer(&b"abc"[..], &mut out, 3, &p).is_err());
    }
    struct Broken;
    impl Source for Broken {
        fn open(&self, _: &str, package: bool) -> Result<Box<dyn Read>> {
            assert!(!package);
            Ok(Box::new(&b"bad"[..]))
        }
    }
    #[test]
    fn malformed_feed_is_not_up_to_date() {
        assert!(check(&Broken, None, "0.14.3").is_err());
    }
}
