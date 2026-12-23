//! Read-only compatibility for programs installed by previous GitFlux versions.
//! These identifiers describe existing files, not required or recommended versions.
use super::*;

const CODEX: &str = "8d06dc231dba649c7d48d3eecab239c452a1ac498c41dd6492a6f301b90a22ce";
const DSH: &str = "6b8cc6498a7ba84b58d1042754ded337fab176374a2e4a4b6fe49775d38bdc39";
impl Kind {
    pub(super) fn legacy_version(self) -> &'static str {
        match self {
            Self::Codex => "0.170.0",
            Self::Dsh => "0.3.0rc2",
        }
    }
    pub(super) fn legacy_fingerprint(self) -> &'static str {
        match self {
            Self::Codex => CODEX,
            Self::Dsh => DSH,
        }
    }
    pub(super) fn legacy_path(self) -> Result<PathBuf> {
        Ok(profile()?
            .join("bin")
            .join(format!("{}-{}", self.label(), self.legacy_version()))
            .join(self.exe()))
    }
}
