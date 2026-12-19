//! Collapse an event burst to one safe literal path or a complete status read.
use notify::{EventKind, event::ModifyKind};
use std::path::{Component, Path};

#[derive(Debug, Default, PartialEq)]
pub(super) enum Dirty {
    #[default]
    Empty,
    Folder(String),
    Full,
}
impl Dirty {
    pub fn record(&mut self, root: &Path, path: &Path, kind: EventKind) {
        if *self == Self::Full {
            return;
        }
        let folder = || {
            if !matches!(
                kind,
                EventKind::Modify(ModifyKind::Any | ModifyKind::Data(_))
            ) {
                return None;
            }
            let rel = path.strip_prefix(root).ok()?;
            for part in rel.components() {
                let Component::Normal(name) = part else {
                    return None;
                };
                if name.to_str()?.starts_with('.') {
                    return None;
                }
            }
            let dir = rel.parent()?.to_str()?;
            if dir.is_empty() {
                return None;
            }
            Some(dir.replace(std::path::MAIN_SEPARATOR, "/"))
        };
        *self = match folder() {
            Some(dir)
                if *self == Self::Empty || matches!(self, Self::Folder(prev) if *prev == dir) =>
            {
                Self::Folder(dir)
            }
            _ => Self::Full,
        };
    }
}
#[test]
fn only_local_edits_may_share_a_folder() {
    let root = Path::new("repo");
    let modify = EventKind::Modify(ModifyKind::Any);
    for (name, kind) in [
        ("x2/a", modify),
        ("x/.gitignore", modify),
        (".git/index", modify),
        ("x/file", EventKind::Any),
        ("file", modify),
        (
            "x/new",
            EventKind::Modify(ModifyKind::Name(notify::event::RenameMode::To)),
        ),
    ] {
        let mut dirty = Dirty::default();
        for path in ["x/a", "x/b"] {
            dirty.record(root, &root.join(path), modify)
        }
        assert_eq!(dirty, Dirty::Folder("x".into()));
        dirty.record(root, &root.join(name), kind);
        dirty.record(root, &root.join("x/b"), modify);
        assert_eq!(dirty, Dirty::Full);
    }
}
