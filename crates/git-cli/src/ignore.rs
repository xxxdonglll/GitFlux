//! Append one reviewed rule only while the selected path is still untracked.
use crate::{Cancel, Git};
use anyhow::{Result, ensure};
use std::{
    fs::OpenOptions,
    io::{Read, Write},
};

impl Git {
    pub(crate) fn ignore_file(&self, path: &str, rule: &git_model::IgnoreRule) -> Result<String> {
        let line = rule.line(path).map_err(anyhow::Error::msg)?;
        let untracked = self.query(
            &[
                "ls-files",
                "-z",
                "--others",
                "--exclude-standard",
                "--",
                path,
            ],
            &Cancel::default(),
            64 * 1024,
        )?;
        ensure!(
            untracked.strip_suffix(&[0]) == Some(path.as_bytes())
                && self.dir().join(path).symlink_metadata()?.is_file(),
            "文件已变化或已被跟踪，请刷新后重试"
        );

        let target = self.dir().join(".gitignore");
        if let Ok(metadata) = target.symlink_metadata() {
            ensure!(metadata.is_file(), ".gitignore 需要是普通文件");
        }
        let mut options = OpenOptions::new();
        options.read(true).append(true).create(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // Open the reparse point itself and disallow concurrent writers.
            options.share_mode(0).custom_flags(0x00200000);
        }
        let mut file = options.open(target)?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file() && meta.len() <= 1024 * 1024,
            ".gitignore 不是普通文件或超过 1 MiB"
        );
        let mut previous = String::new();
        file.read_to_string(&mut previous)?;
        ensure!(!previous.contains('\0'), ".gitignore 不是 UTF-8 文本");
        let nl = if previous.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut append = String::new();
        if !previous.is_empty() && !previous.ends_with('\n') {
            append.push_str(nl);
        }
        append.push_str(&line);
        append.push_str(nl);
        file.write_all(append.as_bytes())?;
        Ok("已追加到 .gitignore，请检查规则后自行暂存".into())
    }
}
