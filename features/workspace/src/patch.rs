//! Summary of the original, unmodified patch. Only the active hunk page gets UI buttons.
#[derive(Default, Debug)]
pub struct PatchInfo {
    pub starts: Vec<usize>,
    pub added: usize,
    pub deleted: usize,
    pub binary: bool,
    pub too_long: bool,
    pub mode_change: bool,
    pub missing_newline: bool,
    special: bool,
}

impl PatchInfo {
    pub fn inspect(source: &str) -> Self {
        let mut info = Self::default();
        for (i, line) in source.lines().enumerate() {
            if i == 30_000 {
                info.too_long = true;
                break;
            }
            if line.starts_with("@@ ") {
                let start = line
                    .split_ascii_whitespace()
                    .nth(2)
                    .and_then(|n| n.strip_prefix('+'))
                    .and_then(|range| range.split(',').next())
                    .and_then(|n| n.parse().ok());
                if let Some(start) = start {
                    info.starts.push(start);
                }
            } else if info.starts.is_empty() {
                info.binary |= line.starts_with("Binary files ") || line == "GIT binary patch";
                info.mode_change |= line.starts_with("old mode ") || line.starts_with("new mode ");
            } else {
                match line.as_bytes().first() {
                    Some(b'+') => info.added += 1,
                    Some(b'-') => info.deleted += 1,
                    Some(b'\\') => info.missing_newline = true,
                    _ => {}
                }
            }
        }
        if let Some((header, _)) = source.split_once("\n@@ ") {
            info.special = !git_model::regular_patch_header(header);
        }
        info
    }
    pub fn can_stage_content(&self, file: &git_model::Change) -> bool {
        file.supports_content()
            && !self.special
            && !self.too_long
            && !self.binary
            && !self.starts.is_empty()
    }
    pub fn can_patch(&self) -> bool {
        !self.special
            && !self.too_long
            && !self.mode_change
            && !self.binary
            && !self.starts.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skips_headers_and_keeps_hunks_beyond_128() {
        let mut raw = String::from("--- a/file\n+++ b/file\n");
        for n in 1..=180 {
            raw.push_str(&format!("@@ -{n} +{n},2 @@\n--- text\n+++ text\n+more\n"));
        }
        let info = PatchInfo::inspect(&raw);
        assert_eq!((info.added, info.deleted), (360, 180));
        assert_eq!(info.starts[179], 180);
        assert!(info.can_patch());
    }
    #[test]
    fn binary_oversize_and_mode_changes_do_not_enable_partial_writes() {
        let binary = PatchInfo::inspect("Binary files a/foo and b/foo differ\n");
        assert!(binary.binary && !binary.can_patch());
        let large = PatchInfo::inspect(&format!("@@ -1 +1 @@\n{}", "+more\n".repeat(30000)));
        assert!(large.too_long && !large.can_patch());
        let mode = PatchInfo::inspect("old mode 100644\nnew mode 100755\n@@ -1 +1 @@\n-A\n+B\n");
        assert!(mode.mode_change && !mode.can_patch());
    }
}
