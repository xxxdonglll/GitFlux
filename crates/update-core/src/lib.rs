//! The only accepted input is a signed GitFlux stable release for Windows x64.
use anyhow::{Context, Result, ensure};
use ring::{digest, signature};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
};

pub const MANIFEST: &str = "update-win-x64.json";
pub const PUBLIC: &str = include_str!("../public.hex");
pub const MAX_PACKAGE: u64 = 256 * 1024 * 1024;
pub const FILES: [&str; 5] = [
    "GitFlux.exe",
    "LICENSE",
    "THIRD-PARTY.txt",
    "START.md",
    "BUILD.txt",
];
pub const FOOTER: &[u8; 8] = b"GFLUX001";
pub const REPO: &str = "https://github.com/xxxdonglll/GitFlux";

pub fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    b.iter()
        .fold(String::with_capacity(b.len() * 2), |mut s, b| {
            write!(s, "{b:02x}").unwrap();
            s
        })
}
pub fn unhex(s: &str) -> Result<Vec<u8>> {
    let s = s.trim();
    ensure!(s.is_ascii() && s.len().is_multiple_of(2), "invalid hex");
    (0..s.len())
        .step_by(2)
        .map(|i| Ok(u8::from_str_radix(&s[i..i + 2], 16)?))
        .collect()
}
pub fn stable(v: &str) -> Result<Version> {
    let version = Version::parse(v).context(i18n::ui().invalid_version)?;
    ensure!(
        version.pre.is_empty() && version.build.is_empty() && version.to_string() == v,
        i18n::ui().stable_releases_only
    );
    Ok(version)
}
pub fn hash(mut source: impl Read) -> Result<String> {
    let mut h = digest::Context::new(&digest::SHA256);
    let mut buf = [0; 65536];
    loop {
        let n = source.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex(h.finish().as_ref()))
}
pub fn atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(path.parent().context(i18n::ui().invalid_folder)?)?;
    f.write_all(bytes)?;
    f.as_file_mut().sync_all()?;
    f.persist(path)?;
    Ok(())
}
pub fn signed<T: serde::de::DeserializeOwned>(bytes: &[u8], sig: &[u8]) -> Result<T> {
    ensure!(
        bytes.len() <= 32768 && sig.len() == 64,
        i18n::ui().invalid_signature_or_manifest_length
    );
    signature::UnparsedPublicKey::new(&signature::ED25519, unhex(PUBLIC)?)
        .verify(bytes, sig)
        .map_err(|_| anyhow::anyhow!(i18n::ui().invalid_signature))?;
    Ok(serde_json::from_slice(bytes)?)
}
#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub product: String,
    pub version: String,
    pub length: u64,
    pub sha256: String,
    pub notes: String,
}
pub const PRODUCT: &str = "GitFlux/windows-x64/stable/1";
impl Release {
    pub fn parse(bytes: &[u8], sig: &[u8]) -> Result<Self> {
        let release: Self = signed(bytes, sig)?;
        release.validate()?;
        Ok(release)
    }
    pub fn validate(&self) -> Result<()> {
        stable(&self.version)?;
        ensure!(
            self.product == PRODUCT
                && (1..=MAX_PACKAGE).contains(&self.length)
                && self.sha256.len() == 64
                && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                && self.notes.len() <= 4096,
            i18n::ui().manifest_does_not_match_stable_windows_x64
        );
        Ok(())
    }
    pub fn newer(&self, v: &str) -> Result<bool> {
        Ok(stable(&self.version)? > stable(v)?)
    }
    pub fn filename(&self) -> String {
        format!("GitFlux-{}-win-x64-Portable.zip", self.version)
    }
    pub fn check(&self, f: &mut File) -> Result<()> {
        use std::io::Seek;
        f.rewind()?;
        ensure!(
            self.length == f.metadata()?.len() && self.sha256 == hash(&mut *f)?,
            i18n::ui().download_size_or_sha_256_mismatch
        );
        f.rewind()?;
        Ok(())
    }
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Receipt {
    pub version: String,
    pub hashes: [String; 5],
}
pub fn verify_dir(dir: &Path, version: &str) -> Result<()> {
    stable(version)?;
    let receipt: Receipt = signed(
        &std::fs::read(dir.join("receipt.json"))?,
        &std::fs::read(dir.join("receipt.sig"))?,
    )?;
    ensure!(
        receipt.version == version,
        i18n::ui().version_record_mismatch
    );
    for (name, digest) in FILES.iter().zip(receipt.hashes) {
        let p = dir.join(name);
        ensure!(
            p.symlink_metadata()?.is_file() && hash(File::open(p)?)? == digest,
            i18n::fmt!(program_file_verification_failed, name)
        );
    }
    Ok(())
}
/// Never extract archive-provided paths. The protocol defines every destination.
pub fn unpack(file: File, release: &Release, out: &Path) -> Result<()> {
    let mut f = file;
    release.check(&mut f)?;
    let mut zip = zip::ZipArchive::new(f)?;
    ensure!(
        zip.len() == FILES.len() + 4,
        i18n::ui().unsupported_archive_layout
    );
    let prefix = format!("versions/{}/", release.version);
    let dir = out.join(&prefix);
    std::fs::create_dir_all(&dir)?;
    let mut remaining = MAX_PACKAGE * 2;
    for key in FILES
        .into_iter()
        .chain(["receipt.json", "receipt.sig"])
        .map(|n| format!("{prefix}{n}"))
        .chain(["current".into(), "GitFlux.exe".into()])
    {
        let entry = zip.by_name(&key)?;
        let size = entry.size();
        ensure!(
            entry.is_file() && !entry.is_symlink() && size <= remaining,
            i18n::ui().installation_files_exceed_limit
        );
        remaining -= size;
        let mut dest = File::create_new(out.join(&key))?;
        ensure!(
            std::io::copy(&mut entry.take(size + 1), &mut dest)? == size,
            i18n::ui().extraction_failed
        );
        dest.sync_all()?;
    }
    ensure!(
        std::fs::read_to_string(out.join("current"))?.trim() == release.version,
        i18n::ui().launcher_version_mismatch
    );
    verify_dir(&dir, &release.version)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Release {
        Release {
            product: PRODUCT.into(),
            version: "0.14.10".into(),
            length: 8,
            sha256: "ab".repeat(32),
            notes: String::new(),
        }
    }
    #[test]
    fn numeric_stable_only() {
        for bad in [
            "v1.2.3",
            "1.2.3-rc.1",
            "1.2.3+abc",
            "../1.2.3",
            "1.0",
            "1.0.01",
        ] {
            assert!(stable(bad).is_err());
        }
        let r = sample();
        assert!(r.newer("0.14.9").unwrap());
        assert!(!r.newer("0.14.10").unwrap());
        assert!(!r.newer("1.0.0").unwrap());
    }
    #[test]
    fn check_constraints() {
        let mut r = sample();
        r.validate().unwrap();
        r.product.push('x');
        assert!(r.validate().is_err());
        r = sample();
        r.length = MAX_PACKAGE + 1;
        assert!(r.validate().is_err());
        assert!(Release::parse(b"{}", &[0; 64]).is_err());
        assert!(Release::parse(b"{}", &[1; 32]).is_err());
    }
    #[test]
    fn truncated_package_not_extracted() {
        let f = tempfile::tempfile().unwrap();
        let t = tempfile::tempdir().unwrap();
        assert!(unpack(f, &sample(), t.path()).is_err());
        assert_eq!(t.path().read_dir().unwrap().count(), 0);
    }
}
