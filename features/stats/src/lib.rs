//! Optional example. No access to paths, credentials, processes or GPUI objects through this API.
use extension_api::{Command, Module, ReadPanel, Registry, Snapshot};
struct Stats;
impl ReadPanel for Stats {
    fn text(&self, s: &Snapshot<'_>) -> String {
        i18n::fmt!(
            repo_summary,
            s.branch,
            s.branches,
            s.tags,
            s.loaded_commits,
            s.staged,
            s.unstaged
        )
    }
}
pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register_panel(
        Module {
            panels: &["stats"],
            commands: &[Command {
                id: "stats",
                label: i18n::id::REPOSITORY_STATS,
                menu: i18n::id::TOOLS,
                shortcut: "ctrl-shift-k",
                icon: "chart-column",
                needs_repo: true,
            }],
        },
        || Box::new(Stats),
    )
}
