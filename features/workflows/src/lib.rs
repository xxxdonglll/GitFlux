use extension_api::{Command, Module};
pub fn module() -> Module {
    Module {
        panels: &[],
        commands: &[
            Command {
                id: "modules",
                label: "更新子模块",
                menu: "工具",
                shortcut: "",
                icon: "boxes",
                needs_repo: true,
            },
            Command {
                id: "lfs",
                label: "拉取LFS对象",
                menu: "工具",
                shortcut: "",
                icon: "hard-drive-download",
                needs_repo: true,
            },
        ],
    }
}

pub fn describe(
    kind: git_model::Workflow,
    count: usize,
    pending: usize,
    dirty: bool,
    examples: &[String],
) -> String {
    let what = match kind {
        git_model::Workflow::Lfs => {
            format!("当前检出版本有 {count} 个 LFS 文件，{pending} 个需要下载或检出。")
        }
        git_model::Workflow::Submodules => {
            format!("已发现 {count} 个子模块，{pending} 个尚未初始化或与父仓库目标不同。")
        }
    };
    let note = if dirty {
        "检测到本地修改或冲突。请先保存子模块内的修改，并检查 .gitmodules。"
    } else if pending == 0 {
        "当前无需更新。"
    } else if kind == git_model::Workflow::Submodules {
        "将按父仓库索引递归检出目标提交，子模块可能转为分离 HEAD。仅对可信来源执行。"
    } else {
        "使用已有 LFS 配置拉取对象，保留本地修改。"
    };
    let mut out = format!("{what}\n{note}");
    if !examples.is_empty() {
        out.push_str("\n\n");
        out.push_str(&examples.join("\n"))
    }
    if pending > examples.len() {
        out.push_str(&format!("\n另有 {} 项", pending - examples.len()))
    }
    out
}

pub fn lfs_pointer_summary(diff: &str) -> Option<String> {
    // A changed LFS pointer frequently shares the version and size as context.
    // Require a single three-line target, so documentation with a sample is editable.
    if diff.len() > 4096 {
        return None;
    }
    let mut lines = diff.lines().skip_while(|l| !l.starts_with("@@ "));
    let target = lines.next()?.split_whitespace().nth(2)?;
    if target != "+1,3" {
        return None;
    }
    let mut body = lines
        .filter(|s| !s.starts_with('-'))
        .map(|s| s.strip_prefix(['+', ' ']));
    if body.next()?? != "version https://git-lfs.github.com/spec/v1" {
        return None;
    }
    let id = body.next()??.strip_prefix("oid sha256:")?;
    let size = body.next()??.strip_prefix("size ")?.parse::<u64>().ok()?;
    if id.len() != 64 || !id.bytes().all(|b| b.is_ascii_hexdigit()) || body.next().is_some() {
        return None;
    }
    Some(format!(
        "Git LFS 指针 · {size} 字节\nSHA-256  {id}\n请按整个文件操作。"
    ))
}
#[test]
fn added_and_changed_pointer_only() {
    let id = "a".repeat(64);
    let header = "version https://git-lfs.github.com/spec/v1";
    let new = format!("@@ -0,0 +1,3 @@\n+{header}\n+oid sha256:{id}\n+size 100\n");
    let update = format!(
        "@@ -1,3 +1,3 @@\n {header}\n-oid sha256:{}\n+oid sha256:{id}\n size 100\n",
        "b".repeat(64)
    );
    for d in [&new, &update] {
        assert!(lfs_pointer_summary(d).unwrap().contains(&id))
    }
    assert!(lfs_pointer_summary(&format!("{new}+more\n")).is_none());
    assert!(lfs_pointer_summary(&new.replace(&id, "abc")).is_none());
}
