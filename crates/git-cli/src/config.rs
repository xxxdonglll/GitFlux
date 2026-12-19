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
                "Git 身份包含特殊字符，请在 Git 配置中检查"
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
                "请检查姓名和邮箱，不要包含换行、尖括号或控制字符"
            );
        }
        ensure!(
            new.email.is_empty()
                || (new.email.contains('@') && !new.email.chars().any(char::is_whitespace)),
            "请输入有效邮箱"
        );
        ensure!(
            &self.identity(Some(scope))? == old,
            "Git 身份设置已在外部修改，请重新打开选项"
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
                set("user.name", &old.name).context("邮箱保存失败且无法还原姓名，请检查配置")?;
            }
            return Err(e);
        }
        ensure!(
            self.identity(Some(scope))? == *new,
            "配置写入后结果不匹配，请重新核对 Git 配置"
        );
        Ok(())
    }
}
