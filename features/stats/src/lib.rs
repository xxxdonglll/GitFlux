//! Optional example. No access to paths, credentials, processes or GPUI objects through this API.
use extension_api::{Command, Module, ReadPanel, Registry, Snapshot};
struct Stats;
impl ReadPanel for Stats {
    fn text(&self, s: &Snapshot<'_>) -> String {
        format!(
            "当前分支    {}\n本地分支    {}     标签    {}\n当前列表已加载    {} 条提交\n已暂存    {} 项     未暂存    {} 项",
            s.branch, s.branches, s.tags, s.loaded_commits, s.staged, s.unstaged
        )
    }
}
pub fn register(reg: &mut Registry) -> Result<(), String> {
    reg.register_panel(
        Module {
            panels: &["stats"],
            commands: &[Command {
                id: "stats",
                label: "仓库统计",
                menu: "工具",
                shortcut: "ctrl-shift-k",
                icon: "chart-column",
                needs_repo: true,
            }],
        },
        || Box::new(Stats),
    )
}
