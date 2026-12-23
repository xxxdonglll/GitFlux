use extension_api::{Command, Module};
pub fn module() -> Module {
    Module {
        panels: &[],
        commands: &[
            Command {
                id: "modules",
                label: i18n::id::UPDATE_SUBMODULES,
                menu: i18n::id::TOOLS,
                shortcut: "",
                icon: "boxes",
                needs_repo: true,
            },
            Command {
                id: "lfs",
                label: i18n::id::PULL_LFS_OBJECTS,
                menu: i18n::id::TOOLS,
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
    single: bool,
) -> String {
    let what = match kind {
        git_model::Workflow::Lfs => {
            i18n::fmt!(lfs_files_pending_download_or_checkout, count, pending)
        }
        git_model::Workflow::Submodules => {
            i18n::fmt!(submodule_counts, count, pending)
        }
    };
    let note = if dirty {
        i18n::ui().dirty_submodule_warning
    } else if pending == 0 {
        i18n::ui().no_update_needed
    } else if single {
        i18n::ui().module_checkout_one
    } else if kind == git_model::Workflow::Submodules {
        i18n::ui().submodule_checkout_warning
    } else {
        i18n::ui().lfs_pull_hint
    };
    let mut out = format!("{what}\n{note}");
    if !examples.is_empty() {
        out.push_str("\n\n");
        out.push_str(&examples.join("\n"))
    }
    if pending > examples.len() {
        out.push_str(&i18n::fmt!(more, pending - examples.len()))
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
    Some(i18n::fmt!(git_lfs_pointer_bytes_sha_256_use, size, id))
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
