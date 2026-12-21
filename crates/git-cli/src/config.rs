use super::Git;
use anyhow::{Context, Result, ensure};

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Identity {
    pub name: String,
    pub email: String,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Global,
    Local,
}
impl Scope {
    fn flag(self) -> &'static str {
        match self {
            Self::Global => "--global",
            Self::Local => "--local",
        }
    }
}
impl Git {
    pub fn identity(&self, scope: Option<Scope>) -> Result<Identity> {
        let get = |key: &str| -> Result<String> {
            let mut args = vec!["config"];
            if let Some(s) = scope {
                args.push(s.flag());
                args.push("--no-includes")
            }
            args.extend(["--null", "--default=", "--get", key]);
            let mut text = self.text(&args)?;
            ensure!(
                text.pop() == Some('\0') && !text.contains(['\0', '\n', '\r']),
                i18n::ui().identity_special_characters
            );
            Ok(text)
        };
        Ok(Identity {
            name: get("user.name")?,
            email: get("user.email")?,
        })
    }
    pub fn set_identity(&self, scope: Scope, old: &Identity, new: &Identity) -> Result<()> {
        for field in [&new.name, &new.email] {
            ensure!(
                field.len() <= 512
                    && !field.chars().any(char::is_control)
                    && !field.contains(['<', '>']),
                i18n::ui().name_and_email_cannot_contain_line_breaks
            );
        }
        ensure!(
            new.email.is_empty()
                || (new.email.contains('@') && !new.email.chars().any(char::is_whitespace)),
            i18n::ui().enter_a_valid_email
        );
        ensure!(
            &self.identity(Some(scope))? == old,
            i18n::ui().identity_changed
        );
        let set = |key: &str, value: &str| -> Result<()> {
            if value.is_empty() {
                self.write(&["config", scope.flag(), "--unset", key], None)?;
            } else {
                self.write(&["config", scope.flag(), key, value], None)?;
            }
            Ok(())
        };
        let name_changed = old.name != new.name;
        if name_changed {
            set("user.name", &new.name)?;
        }
        if old.email != new.email
            && let Err(e) = set("user.email", &new.email)
        {
            if name_changed && self.identity(Some(scope))?.name == new.name {
                set("user.name", &old.name)
                    .context(i18n::ui().could_not_save_email_or_restore_name)?;
            }
            return Err(e);
        }
        ensure!(
            self.identity(Some(scope))? == *new,
            i18n::ui().identity_mismatch
        );
        Ok(())
    }
}
