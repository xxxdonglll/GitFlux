//! Built-in contribution contract. A module declares stable IDs instead of window types.
use std::collections::BTreeMap;
/// Borrowed only for the current paint. Do not retain repository or UI handles.
#[derive(Default)]
pub struct Snapshot<'a> {
    pub branch: &'a str,
    pub loaded_commits: usize,
    pub staged: usize,
    pub unstaged: usize,
    pub branches: usize,
    pub tags: usize,
}
pub trait ReadPanel {
    fn text(&self, snapshot: &Snapshot<'_>) -> String;
}
pub type PanelFactory = fn() -> Box<dyn ReadPanel>;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Command {
    pub id: &'static str,
    pub label: &'static str,
    /// Top-level menu ID. Empty for commands available only through other UI or shortcuts.
    pub menu: &'static str,
    pub shortcut: &'static str,
    pub icon: &'static str,
    pub needs_repo: bool,
}
#[derive(Default)]
pub struct Registry {
    commands: Vec<Command>,
    indices: BTreeMap<&'static str, usize>,
    keys: BTreeMap<&'static str, &'static str>,
    pub panels: Vec<&'static str>,
    factories: BTreeMap<&'static str, PanelFactory>,
}
pub struct Module {
    pub panels: &'static [&'static str],
    pub commands: &'static [Command],
}
impl Registry {
    pub fn register_panel(&mut self, module: Module, create: PanelFactory) -> Result<(), String> {
        let [cmd] = module.commands else {
            return Err(i18n::ui().read_only_panels_require_one_command.to_owned());
        };
        if module.panels != [cmd.id] {
            return Err(i18n::ui().panel_and_command_ids_must_match.to_owned());
        }
        self.register(module)?;
        self.factories.insert(cmd.id, create);
        Ok(())
    }
    pub fn open_panel(&self, id: &str) -> Option<Box<dyn ReadPanel>> {
        self.factories.get(id).map(|make| make())
    }
    pub fn register(&mut self, module: Module) -> Result<(), String> {
        let mut ids = self.indices.clone();
        let mut keys = self.keys.clone();
        let mut panels = self.panels.clone();
        for &panel in module.panels {
            if panels.contains(&panel) {
                return Err(i18n::fmt!(duplicate_panel, panel));
            }
            panels.push(panel);
        }
        for (i, c) in module.commands.iter().enumerate() {
            if ids.insert(c.id, self.commands.len() + i).is_some() {
                return Err(i18n::fmt!(duplicate_command, c.id));
            }
            if !c.shortcut.is_empty() && keys.insert(c.shortcut, c.id).is_some() {
                return Err(i18n::fmt!(duplicate_shortcut, c.shortcut));
            }
        }
        self.indices = ids;
        self.keys = keys;
        self.panels = panels;
        self.commands.extend(module.commands);
        Ok(())
    }
    pub fn get(&self, id: &str) -> Option<Command> {
        self.indices.get(id).map(|&i| self.commands[i])
    }
    pub fn for_key(&self, key: &str) -> Option<&'static str> {
        self.keys.get(key).copied()
    }
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    const C: Command = Command {
        id: "stats",
        label: "统计",
        menu: "工具",
        shortcut: "ctrl-k",
        icon: "chart",
        needs_repo: true,
    };
    #[test]
    fn panel_drops_on_close_and_is_optional() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static LIVE: AtomicUsize = AtomicUsize::new(0);
        struct Panel;
        impl ReadPanel for Panel {
            fn text(&self, snapshot: &Snapshot<'_>) -> String {
                snapshot.branch.to_owned()
            }
        }
        impl Drop for Panel {
            fn drop(&mut self) {
                LIVE.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let mut reg = Registry::default();
        assert!(reg.open_panel("stats").is_none());
        reg.register_panel(
            Module {
                panels: &["stats"],
                commands: &[C],
            },
            || {
                LIVE.fetch_add(1, Ordering::SeqCst);
                Box::new(Panel)
            },
        )
        .unwrap();
        let p = reg.open_panel("stats").unwrap();
        assert_eq!(
            p.text(&Snapshot {
                branch: "main",
                ..Default::default()
            }),
            "main"
        );
        assert_eq!(LIVE.load(Ordering::SeqCst), 1);
        drop(p);
        assert_eq!(LIVE.load(Ordering::SeqCst), 0);
        assert_eq!(reg.for_key("ctrl-k"), Some("stats"));
    }
    #[test]
    fn conflicts_are_atomic() {
        let mut r = Registry::default();
        r.register(Module {
            panels: &["stats"],
            commands: &[C],
        })
        .unwrap();
        assert!(
            r.register(Module {
                panels: &["other"],
                commands: &[Command { id: "other", ..C }]
            })
            .is_err()
        );
        assert!(r.get("other").is_none());
        assert_eq!(r.panels, ["stats"]);
        assert_eq!(r.for_key("ctrl-k"), Some("stats"));
        assert!(
            r.register(Module {
                panels: &[],
                commands: &[C]
            })
            .is_err()
        );
    }
}
