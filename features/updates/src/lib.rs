//! Signed, anonymous GitHub Releases feed. No Git config, remote or token input.
use anyhow::{Context, Result, bail, ensure};
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
    time::Duration,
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
            .timeout_global(Some(Duration::from_secs(if package { 600 } else { 20 })))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_body(Some(Duration::from_secs(25)))
            .build()
            .into();
        let response = agent
            .get(format!("{REPO}/releases/{path}"))
            .header("User-Agent", "GitFlux-Updater")
            .header("Cache-Control", "no-cache")
            .call()
            .map_err(|err| match err {
                ureq::Error::StatusCode(404) => anyhow::anyhow!("未找到稳定版或缺少更新资源"),
                ureq::Error::StatusCode(403 | 429) => {
                    anyhow::anyhow!("GitHub 暂时限制访问，请稍后再试")
                }
                ureq::Error::Timeout(_) => anyhow::anyhow!("连接 GitHub 超时，请稍后重试"),
                _ => anyhow::anyhow!("无法连接 GitHub，请检查网络或代理设置"),
            })?;
        ensure!(response.status() == 200, "GitHub 返回异常状态");
        Ok(Box::new(response.into_body().into_reader()))
    }
}
fn small(source: &impl Source, path: &str, max: u64) -> Result<Vec<u8>> {
    let mut b = Vec::new();
    source
        .open(path, false)?
        .take(max + 1)
        .read_to_end(&mut b)?;
    ensure!(b.len() as u64 <= max, "更新元数据超出限制");
    Ok(b)
}
fn latest(source: &impl Source) -> Result<Release> {
    // GitHub's latest/download endpoint excludes prereleases and drafts.
    let prefix = format!("latest/download/{MANIFEST}");
    let body = small(source, &prefix, 32768)?;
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
        bail!("已回退此版本，请等待后续修复版本")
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
        "发布内容已变化，请重新检查"
    );
    ensure!(
        r.newer(&install.current()?)? && !install.blocked(&r),
        "版本不可用"
    );
    let mut body = source.open(&format!("download/v{}/{}", r.version, r.filename()), true)?;
    let mut file =
        tempfile::tempfile_in(&install.0).context("安装目录不可写，请检查权限和剩余空间")?;
    transfer(&mut body, &mut file, r.length, progress)?;
    file.sync_all()?;
    install.stage(&r, file)?;
    Ok(())
}
fn transfer(mut source: impl Read, mut dest: impl Write, len: u64, p: &Progress) -> Result<()> {
    let mut buf = [0; 65536];
    let mut n = 0;
    loop {
        ensure!(!p.cancelled(), "下载已取消");
        let read = source.read(&mut buf).context("下载中断，请重试")?;
        if read == 0 {
            break;
        }
        n += read as u64;
        ensure!(n <= len, "更新包长度异常");
        dest.write_all(&buf[..read])
            .context("保存更新包失败，请检查磁盘空间")?;
        p.percent.store((n * 100 / len) as u8, Ordering::Relaxed);
    }
    ensure!(n == len, "下载不完整，请重试");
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
