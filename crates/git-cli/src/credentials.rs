//! Explicit, repository-local HTTP sign-in. Never pass the password to Git
//! config, a shell, or the repository's existing chain of credential helpers.
use super::{Git, validate_url};
use anyhow::{Result, anyhow, ensure};
use percent_encoding::percent_decode_str;
use ring::digest::{SHA256, digest};
use std::{
    fs::{File, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use zeroize::Zeroizing;

/// A confirmed destination. A URL may contain a token in the *username* slot,
/// so neither prefill nor retain any of the original userinfo.
#[derive(PartialEq, Eq)]
pub struct CredentialTarget {
    repo: PathBuf,
    remote: String,
    endpoint: Endpoint,
    url: String,
    username: String,
    clean: bool,
    original: [u8; 32],
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Endpoint {
    Fetch,
    SharedPush,
    SeparatePush,
}

impl Endpoint {
    fn key(self, remote: &str) -> String {
        let field = if self == Self::SeparatePush {
            "pushurl"
        } else {
            "url"
        };
        format!("remote.{remote}.{field}")
    }
}

impl CredentialTarget {
    pub fn remote(&self) -> &str {
        &self.remote
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn username(&self) -> &str {
        &self.username
    }
    pub fn removes_login(&self) -> bool {
        self.clean
    }
    pub(super) fn shared_push(&self) -> bool {
        self.endpoint == Endpoint::SharedPush
    }
    pub(super) fn matches_original(&self, url: &str) -> bool {
        self.original == digest(&SHA256, url.as_bytes()).as_ref()
    }

    fn parse(repo: &Path, remote: &str, endpoint: Endpoint, raw: &str) -> Result<Self> {
        let ui = i18n::ui();
        let invalid = ui.git_credential_url;
        let (scheme, rest) = raw
            .split_once("://")
            .ok_or_else(|| anyhow!(ui.git_credential_transport))?;
        ensure!(
            matches!(scheme, "http" | "https"),
            ui.git_credential_transport
        );
        ensure!(
            !raw.contains(['?', '#', '\\']) && !raw.chars().any(char::is_control),
            invalid
        );
        let (authority, path) = rest.split_once('/').ok_or_else(|| anyhow!(invalid))?;
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        let url = format!("{scheme}://{host}/{path}");
        validate_url(&url)?;
        let parsed = url::Url::parse(&url).map_err(|_| anyhow!(invalid))?;
        ensure!(
            parsed.host().is_some()
                && !host.contains(['%', '*'])
                && !host.ends_with(':')
                && !path.starts_with('/')
                && !path.contains('*'),
            invalid
        );
        let decoded = decoded_path(path)?;
        ensure!(
            !decoded.is_empty()
                && !decoded.contains(['@', '\\'])
                && !decoded.split('/').any(|part| matches!(part, "." | "..")),
            invalid
        );
        let mut original = [0; 32];
        original.copy_from_slice(digest(&SHA256, raw.as_bytes()).as_ref());
        Ok(Self {
            repo: repo.into(),
            remote: remote.into(),
            endpoint,
            url,
            username: String::new(),
            clean: host != authority,
            original,
        })
    }

    fn store(&self, helper: &Path, username: &str, password: &str) -> Result<()> {
        let (protocol, rest) = self.url.split_once("://").unwrap();
        let (host, path) = rest.split_once('/').unwrap();
        let path = decoded_path(path)?;
        let mut command = Command::new(helper);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        }
        let failed = |_| anyhow!(i18n::ui().git_credential_helper);
        let mut child = command
            .arg("store")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)?;
        let mut input = child.stdin.take().unwrap();
        let sent = write!(
            input,
            "protocol={protocol}\nhost={host}\npath={path}\nusername={username}\npassword={password}\n\n"
        );
        drop(input);
        let status = child.wait().map_err(failed)?;
        ensure!(
            sent.is_ok() && status.success(),
            i18n::ui().git_credential_helper
        );
        Ok(())
    }
}

fn decoded_path(path: &str) -> Result<std::borrow::Cow<'_, str>> {
    let path = percent_decode_str(path.trim_end_matches('/'))
        .decode_utf8()
        .map_err(|_| anyhow!(i18n::ui().git_credential_url))?;
    ensure!(
        !path.chars().any(char::is_control),
        i18n::ui().git_credential_url
    );
    Ok(path)
}

impl Git {
    pub fn credential_target(&self, remote: &str) -> Result<CredentialTarget> {
        self.sync_credential_target(remote, false)
    }
    pub(super) fn sync_credential_target(
        &self,
        remote: &str,
        push: bool,
    ) -> Result<CredentialTarget> {
        let ui = i18n::ui();
        let actual = Zeroizing::new(self.single_remote_url(remote, push)?);
        let local = |key: &str| -> Result<Zeroizing<String>> {
            self.text(&[
                "config",
                "--local",
                "--no-includes",
                "--null",
                "--default=",
                "--get",
                key,
            ])
            .map(Zeroizing::new)
            .map_err(|_| anyhow!(ui.git_credential_config))
        };
        // A push may inherit the fetch URL or use a separately configured
        // pushurl. Bind the *key* too, even when the two values are equal.
        let endpoint = if !push {
            Endpoint::Fetch
        } else {
            let key = Endpoint::SeparatePush.key(remote);
            let effective = Zeroizing::new(
                self.text(&["config", "--null", "--default=", "--get", &key])
                    .map_err(|_| anyhow!(ui.git_credential_config))?,
            );
            if effective.as_str() == "\0" {
                Endpoint::SharedPush
            } else {
                ensure!(local(&key)? == effective, ui.git_credential_url);
                Endpoint::SeparatePush
            }
        };
        let configured = local(&endpoint.key(remote))?;
        let raw = configured
            .strip_suffix('\0')
            .ok_or_else(|| anyhow!(ui.git_credential_url))?;
        ensure!(!raw.contains('\0'), ui.multiple_remote_urls);
        let mut target = CredentialTarget::parse(self.dir(), remote, endpoint, raw)?;
        ensure!(actual.as_str() == raw, ui.git_credential_url);
        if target.clean {
            // --get-url expands insteadOf rules without connecting to the server.
            let expanded = Zeroizing::new(
                self.text(&["ls-remote", "--get-url", "--", &target.url])
                    .map_err(|_| anyhow!(ui.git_credential_url))?,
            );
            ensure!(
                expanded.lines().eq([target.url.as_str()]),
                ui.git_credential_url
            );
            // pushInsteadOf is applied only when Git inherits the fetch URL.
            // Append the cleaned URL for this one lookup only. Any rewrite
            // changes the resulting pair or drops the original address.
            if endpoint == Endpoint::SharedPush {
                let expanded = Zeroizing::new(
                    self.text(&[
                        "-c",
                        &format!("remote.{remote}.url={}", target.url),
                        "remote",
                        "get-url",
                        "--push",
                        "--all",
                        remote,
                    ])
                    .map_err(|_| anyhow!(ui.git_credential_url))?,
                );
                ensure!(
                    expanded.lines().eq([raw, target.url.as_str()]),
                    ui.git_credential_url
                );
            }
        }
        let account = local(&format!("credential.{}.username", target.url))?;
        let user = account
            .strip_suffix('\0')
            .ok_or_else(|| anyhow!(ui.git_credential_config))?;
        ensure!(
            !user.chars().any(char::is_control),
            ui.git_credential_config
        );
        target.username = user.to_owned();
        Ok(target)
    }

    pub fn save_credentials(
        &self,
        target: &CredentialTarget,
        username: &str,
        password: &str,
    ) -> Result<()> {
        let ui = i18n::ui();
        ensure!(
            !username.trim().is_empty()
                && !password.is_empty()
                && !username.contains(':')
                && username.len() <= 512
                && password.len() <= 4096
                && !username
                    .chars()
                    .chain(password.chars())
                    .any(char::is_control),
            ui.git_credential_required
        );
        ensure!(cfg!(windows), ui.no_credential_service_on_this_platform);
        let exec = self.text(&["--exec-path"])?;
        let helper = Path::new(exec.trim_end()).join("git-credential-wincred.exe");
        ensure!(
            helper.is_absolute() && helper.is_file(),
            ui.git_credential_helper
        );

        let failed = |_| anyhow!(ui.git_credential_config);
        let config = self.common_dir().join("config");
        ensure!(
            config.symlink_metadata().map_err(failed)?.is_file(),
            ui.git_credential_config
        );
        // Hold the same lock as git config --local while Git edits a staged
        // copy. A stale target or failed store leaves the repository intact.
        let path = config.with_extension("lock");
        let mut staged = File::create_new(&path).map_err(failed)?;
        let lock = tempfile::TempPath::try_from_path(path).map_err(failed)?;
        ensure!(
            self.sync_credential_target(&target.remote, target.endpoint != Endpoint::Fetch)?
                == *target,
            ui.git_credential_changed
        );
        io::copy(&mut File::open(&config).map_err(failed)?, &mut staged).map_err(failed)?;
        drop(staged);
        let file = lock
            .to_str()
            .ok_or_else(|| anyhow!(ui.git_credential_config))?;
        let edit = |args: &[&str]| -> Result<()> {
            self.write(args, None)
                .map(|_| ())
                .map_err(|_| anyhow!(ui.git_credential_config))
        };
        if target.clean {
            edit(&[
                "config",
                "--file",
                file,
                "--replace-all",
                &target.endpoint.key(&target.remote),
                &target.url,
            ])?;
        }
        // Git passes successful logins to *all* helpers following the last
        // reset. Editing an earlier URL section in place could leave a later
        // plaintext 'store' active. Let Git quote a fresh section and put it last.
        let prefix = format!("credential.{}", target.url);
        let keys = Zeroizing::new(
            self.text(&[
                "config",
                "--file",
                file,
                "--no-includes",
                "--null",
                "--name-only",
                "--list",
            ])
            .map_err(|_| anyhow!(ui.git_credential_config))?,
        );
        let section = tempfile::NamedTempFile::new_in(self.common_dir())
            .map_err(failed)?
            .into_temp_path();
        let section_file = section
            .to_str()
            .ok_or_else(|| anyhow!(ui.git_credential_config))?;
        for (name, value) in [
            ("username", username),
            ("usehttppath", "true"),
            ("helper", ""),
        ] {
            let key = format!("{prefix}.{name}");
            if keys.split('\0').any(|k| k == key) {
                edit(&["config", "--file", file, "--unset-all", &key])?;
            }
            edit(&["config", "--file", section_file, "--add", &key, value])?;
        }
        edit(&[
            "config",
            "--file",
            section_file,
            "--add",
            &format!("{prefix}.helper"),
            "wincred",
        ])?;
        let mut staged = OpenOptions::new()
            .append(true)
            .open(&lock)
            .map_err(failed)?;
        writeln!(staged).map_err(failed)?;
        io::copy(&mut File::open(&section).map_err(failed)?, &mut staged).map_err(failed)?;
        drop(staged);
        target.store(&helper, username, password)?;
        lock.persist(config)
            .map_err(|_| anyhow!(ui.git_credential_publish))?;
        Ok(())
    }
}
