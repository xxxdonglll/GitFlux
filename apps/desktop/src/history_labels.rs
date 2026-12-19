//! Fixed-size cache for the text in visible history rows. Timeline appends
//! allocate one immutable graph row per commit. Weak identity survives appends,
//! rejects a replacement at the same index, and never retains the graph payload.
use gpui_kit::SharedString;
use std::sync::{Arc, Weak};

const SLOTS: usize = 128;
const MAX_BYTES: usize = 4096;
#[derive(Clone)]
pub(super) struct Labels {
    pub title: SharedString,
    pub author: SharedString,
    pub date: SharedString,
    pub short_id: SharedString,
}
struct Entry {
    source: Weak<git_history::Row>,
    mode: (bool, bool),
    labels: Labels,
}
pub(super) struct Cache(Vec<Option<Entry>>);
impl Default for Cache {
    fn default() -> Self {
        Self((0..SLOTS).map(|_| None).collect())
    }
}
impl Cache {
    pub fn labels(
        &mut self,
        index: usize,
        source: &Arc<git_history::Row>,
        c: &git_model::Commit,
        short_date: bool,
        email: bool,
    ) -> Labels {
        let key = (short_date, email);
        let slot = &mut self.0[index % SLOTS];
        if let Some(e) = slot
            && e.source.as_ptr() == Arc::as_ptr(source)
            && e.mode == key
        {
            return e.labels.clone();
        }
        let labels = Labels {
            title: match &c.matched_path {
                Some(path) => format!("{}    ·    {path}", c.subject),
                None => c.subject.clone(),
            }
            .into(),
            author: if email && !c.email.is_empty() {
                format!("{} <{}>", c.author, c.email)
            } else {
                c.author.clone()
            }
            .into(),
            date: if short_date {
                c.date.get(..10).unwrap_or(&c.date).to_owned()
            } else {
                c.date.clone()
            }
            .into(),
            short_id: c.id.get(..8).unwrap_or(&c.id).to_owned().into(),
        };
        *slot =
            (labels.title.len() + labels.author.len() + labels.date.len() + labels.short_id.len()
                <= MAX_BYTES)
                .then(|| Entry {
                    source: Arc::downgrade(source),
                    mode: key,
                    labels: labels.clone(),
                });
        labels
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_tracks_size_snapshot_and_long_messages() {
        let mut cache = Cache::default();
        let first = Arc::new(git_history::Row::default());
        let mut c = git_model::Commit {
            subject: "原内容".into(),
            date: "2026-12-19 12:30".into(),
            author: "作者".into(),
            email: "a@test.invalid".into(),
            ..Default::default()
        };
        let l = cache.labels(2, &first, &c, true, false);
        assert_eq!(l.date, "2026-12-19");
        assert_eq!(cache.labels(2, &first, &c, true, false).title, l.title);
        assert_eq!(Arc::weak_count(&first), 1);
        assert_eq!(Arc::strong_count(&first), 1);
        let wide = cache.labels(2, &first, &c, false, true);
        assert_eq!(wide.author, "作者 <a@test.invalid>");
        assert_eq!(wide.date, c.date.as_str());
        drop(first);
        c.subject = "另一个仓库".into();
        let next = Arc::new(git_history::Row::default());
        assert_eq!(cache.labels(2, &next, &c, false, true).title, "另一个仓库");
        c.subject = "x".repeat(MAX_BYTES + 1);
        cache.labels(
            2 + SLOTS,
            &Arc::new(git_history::Row::default()),
            &c,
            false,
            true,
        );
        assert!(cache.0[2].is_none());
    }
}
