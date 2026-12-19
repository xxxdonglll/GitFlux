use extension_api::{Command, Module};
mod query;
pub use query::*;
use std::sync::Arc;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchScope {
    #[default]
    Message,
    Author,
    File,
    Id,
}
impl SearchScope {
    pub const ALL: [Self; 4] = [Self::Message, Self::Author, Self::File, Self::Id];
    pub fn label(self) -> &'static str {
        match self {
            Self::Message => "提交信息",
            Self::Author => "作者",
            Self::File => "文件变化",
            Self::Id => "提交 SHA",
        }
    }
    pub fn query(self, text: &str) -> String {
        let text = text.trim();
        if text.is_empty() {
            return String::new();
        }
        match self {
            Self::Message => text.to_owned(),
            Self::Author => format!("author:{text}"),
            Self::File => format!("path:{}", text.replace('\\', "/")),
            Self::Id => format!("id:{}", text.to_ascii_lowercase()),
        }
    }
}

#[test]
fn scoped_query_and_legacy_prefixes() {
    assert_eq!(SearchScope::Message.query("author:甲"), "author:甲");
    assert_eq!(SearchScope::Author.query(" 甲 "), "author:甲");
    assert_eq!(SearchScope::File.query(r"源\[1].rs"), "path:源/[1].rs");
    assert_eq!(SearchScope::Id.query("ABCDEF"), "id:abcdef");
    assert_eq!(SearchScope::Id.query(" "), "");
}
pub fn module() -> Module {
    Module {
        panels: &["history", "search"],
        commands: &[
            Command {
                id: "criteria",
                label: "组合筛选…",
                menu: "查看",
                shortcut: "ctrl-alt-f",
                icon: "list-filter",
                needs_repo: true,
            },
            Command {
                id: "jump",
                label: "跳转到提交",
                menu: "查看",
                shortcut: "ctrl-g",
                icon: "locate",
                needs_repo: true,
            },
            Command {
                id: "copy-path",
                label: "复制文件路径",
                menu: "编辑",
                shortcut: "",
                icon: "copy",
                needs_repo: true,
            },
            Command {
                id: "blame",
                label: "按行审阅选定项目…",
                menu: "查看",
                shortcut: "",
                icon: "list-ordered",
                needs_repo: true,
            },
            Command {
                id: "history",
                label: "历史记录",
                menu: "查看",
                shortcut: "ctrl-2",
                icon: "git-graph",
                needs_repo: true,
            },
            Command {
                id: "search",
                label: "搜索",
                menu: "查看",
                shortcut: "ctrl-f",
                icon: "search",
                needs_repo: true,
            },
            Command {
                id: "all",
                label: "所有分支",
                menu: "查看",
                shortcut: "",
                icon: "git-fork",
                needs_repo: true,
            },
            Command {
                id: "current",
                label: "当前分支",
                menu: "查看",
                shortcut: "",
                icon: "git-branch",
                needs_repo: true,
            },
            Command {
                id: "refresh",
                label: "刷新",
                menu: "查看",
                shortcut: "f5",
                icon: "refresh-cw",
                needs_repo: true,
            },
            Command {
                id: "copy",
                label: "复制 SHA 到剪贴板",
                menu: "编辑",
                shortcut: "",
                icon: "copy",
                needs_repo: true,
            },
        ],
    }
}

#[derive(Default)]
pub struct Timeline {
    pub rows: Vec<(git_model::Commit, Arc<git_history::Row>)>,
    pub lanes: usize,
    graph: git_history::Graph,
    pub more: bool,
    pub selected: Option<usize>,
}
impl Timeline {
    pub fn next_page(&self) -> Self {
        Self {
            graph: self.graph.clone(),
            ..Default::default()
        }
    }
    pub fn extend_page(&mut self, other: Self) {
        self.lanes = self.lanes.max(other.lanes);
        self.graph = other.graph;
        self.more = other.more;
        self.rows.extend(other.rows);
    }
    pub fn append(&mut self, page: git_model::HistoryPage, filtered: bool) {
        self.rows.reserve(page.commits.len());
        self.more = page.more;
        for entry in page.commits {
            // A filtered history omits intermediate parents. Drawing those edges would imply false ancestry.
            let row = if filtered {
                git_history::Row::default()
            } else {
                self.graph.advance(&entry)
            };
            self.lanes = self
                .lanes
                .max(row.lane + 1)
                .max(row.bottom.iter().map(|e| e.b + 1).max().unwrap_or(0));
            self.rows.push((entry, Arc::new(row)));
        }
    }
    pub fn selected(&self) -> Option<&git_model::Commit> {
        self.rows.get(self.selected?).map(|e| &e.0)
    }
}
#[test]
fn paged_graph_preserves_all_merge_edges_and_filtered_rows_are_isolated() {
    let commits = [
        ("m", "a b c"),
        ("b", "p"),
        ("a", "p"),
        ("c", "p"),
        ("p", ""),
    ]
    .map(|(id, ps)| git_model::Commit {
        id: id.into(),
        parents: ps.split_whitespace().map(String::from).collect(),
        ..Default::default()
    });
    let page = |from: usize, to: usize| git_model::HistoryPage {
        commits: commits[from..to].to_vec(),
        more: to < commits.len(),
    };
    let mut t = Timeline::default();
    t.append(page(0, 2), false);
    t.selected = Some(1);
    let mut next = t.next_page();
    next.append(page(2, 5), false);
    t.extend_page(next);
    assert_eq!(t.selected().unwrap().id, "b");
    assert_eq!(t.lanes, 3);
    assert!(!t.more);
    let mut single = Timeline::default();
    single.append(page(0, 5), false);
    for (a, b) in t.rows.iter().zip(single.rows.iter()) {
        assert_eq!(a.1, b.1)
    }
    let mut filtered = Timeline::default();
    filtered.append(page(0, 5), true);
    assert!(
        filtered
            .rows
            .iter()
            .all(|(_, r)| r.top.is_empty() && r.bottom.is_empty())
    );
}
