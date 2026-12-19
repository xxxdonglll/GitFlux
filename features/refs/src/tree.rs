//! A flat projection for the virtual sidebar. Leaf indices always address
//! the complete ref list, independent of the currently visible folder rows.
use std::collections::{HashMap, HashSet};

#[derive(Debug, PartialEq)]
pub enum BranchRow {
    Folder {
        prefix: String,
        level: usize,
        collapsed: bool,
    },
    Leaf {
        index: usize,
        level: usize,
    },
}

#[derive(Default)]
pub struct BranchTrees {
    rows: HashMap<&'static str, Vec<BranchRow>>,
    folded: HashMap<&'static str, HashSet<String>>,
}
impl BranchTrees {
    pub fn rows(&self, key: &str) -> Option<&[BranchRow]> {
        self.rows.get(key).map(Vec::as_slice)
    }
    pub fn toggle(&mut self, key: &'static str, prefix: &str, names: &[String]) {
        let folded = self.folded.entry(key).or_default();
        if !folded.remove(prefix) {
            folded.insert(prefix.into());
        }
        self.rebuild(key, names)
    }
    pub fn rebuild(&mut self, key: &'static str, names: &[String]) {
        let folded = self.folded.entry(key).or_default();
        let rows = self.rows.entry(key).or_default();
        rows.clear();
        // Full ref order keeps every slash-delimited prefix contiguous.
        let mut order = (0..names.len()).collect::<Vec<_>>();
        if !names.is_sorted() {
            order.sort_unstable_by_key(|&i| &names[i]);
        }
        let mut previous = "";
        for index in order {
            let name = names[index].as_str();
            let mut level = 0;
            let mut hidden = false;
            for (pos, _) in name.match_indices('/') {
                let prefix = &name[..pos];
                hidden = folded.contains(prefix);
                if !previous.starts_with(&name[..=pos]) {
                    rows.push(BranchRow::Folder {
                        prefix: prefix.into(),
                        level,
                        collapsed: hidden,
                    });
                }
                if hidden {
                    break;
                }
                level += 1;
            }
            previous = name;
            if !hidden {
                rows.push(BranchRow::Leaf { index, level });
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_folds_retain_full_targets_and_do_not_cross_namespaces() {
        let names = [
            "feature/ui/z",
            "feature/x",
            "feature/ui/a",
            "feature-two/x",
            "main",
        ]
        .map(String::from);
        let mut t = BranchTrees::default();
        t.rebuild("branches", &names);
        t.rebuild("remotes", &names);
        let visible = |t: &BranchTrees, key: &str| {
            t.rows(key)
                .unwrap()
                .iter()
                .filter_map(|r| match r {
                    BranchRow::Leaf { index, .. } => Some(*index),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(visible(&t, "branches"), [3, 2, 0, 1, 4]);
        t.toggle("branches", "feature/ui", &names);
        t.toggle("branches", "feature", &names);
        assert_eq!(visible(&t, "branches"), [3, 4]);
        assert_eq!(visible(&t, "remotes"), [3, 2, 0, 1, 4]);
        t.toggle("branches", "feature", &names);
        assert_eq!(visible(&t, "branches"), [3, 1, 4]);
        t.rebuild("branches", &names);
        assert_eq!(visible(&t, "branches"), [3, 1, 4]);
    }
}
