//! A small cache per open worktree. Only exact object pairs are reusable.
//! Never retain a working-tree/index diff or a failed/cancelled read.
use crate::Cancel;
use anyhow::{Result, ensure};
use git_model::Details;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

impl crate::Repository {
    /// Compare the immutable stage 2/3 blobs from one status snapshot. The
    /// working file may already contain manual edits, so keep it separate.
    pub fn conflict_preview(
        &self,
        conflict: &git_model::Unmerged,
        cancel: &Cancel,
    ) -> Result<String> {
        let [_, left, right] = &conflict.stages;
        ensure!(
            conflict.mergeable()
                && [left, right].iter().all(|id| matches!(id.len(), 40 | 64)
                    && id.as_str().bytes().all(|b| b.is_ascii_hexdigit())),
            i18n::ui().cannot_compare_conflict_versions
        );
        let patch = self.git.query(
            &[
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-color",
                "--unified=3",
                "--src-prefix=a/",
                "--dst-prefix=b/",
                left,
                right,
                "--",
            ],
            cancel,
            2 * 1024 * 1024,
        )?;
        Ok(String::from_utf8(patch)?)
    }
}

const SLOTS: usize = 32;
const BUDGET: usize = 4 * 1024 * 1024;

#[derive(PartialEq)]
struct Key {
    base: Option<String>,
    head: String,
    path: Option<String>,
}
struct Entry<T> {
    key: Key,
    value: Arc<T>,
    bytes: usize,
}
#[derive(Default)]
struct State<T> {
    entries: VecDeque<Entry<T>>,
    used: usize,
    epoch: u64,
}
#[derive(Default)]
pub(crate) struct Cache<T>(Mutex<State<T>>);

pub(crate) trait Size {
    fn bytes(&self) -> usize;
}
impl Size for String {
    fn bytes(&self) -> usize {
        self.capacity()
    }
}
impl Size for Details {
    fn bytes(&self) -> usize {
        self.message.capacity()
            + self.committer.capacity()
            + self.files.capacity() * size_of::<git_model::Change>()
            + self
                .files
                .iter()
                .map(|f| f.path.capacity() + f.old_path.as_ref().map_or(0, String::capacity))
                .sum::<usize>()
    }
}
impl<T: Size> Cache<T> {
    pub fn clear(&self) {
        let mut state = self.0.lock().unwrap();
        state.epoch += 1;
        state.entries.clear();
        state.used = 0;
    }

    pub fn read(
        &self,
        head: &str,
        base: Option<&str>,
        path: Option<&str>,
        cancel: &Cancel,
        load: impl FnOnce() -> Result<T>,
    ) -> Result<Arc<T>> {
        ensure!(!cancel.cancelled(), i18n::ui().read_canceled);
        let full =
            |oid: &str| matches!(oid.len(), 40 | 64) && oid.bytes().all(|b| b.is_ascii_hexdigit());
        if !full(head) || !base.is_none_or(full) {
            return load().map(Arc::new);
        }
        let key = Key {
            base: base.map(String::from),
            head: head.into(),
            path: path.map(String::from),
        };
        let epoch = {
            let mut state = self.0.lock().unwrap();
            if let Some(i) = state.entries.iter().position(|e| e.key == key) {
                let entry = state.entries.remove(i).unwrap();
                let hit = entry.value.clone();
                state.entries.push_front(entry);
                return Ok(hit);
            }
            state.epoch
        };
        // Git I/O must never hold the cache lock or block invalidation.
        let value = Arc::new(load()?);
        ensure!(!cancel.cancelled(), i18n::ui().read_canceled);
        let bytes =
            value.bytes() + head.len() + base.map_or(0, str::len) + path.map_or(0, str::len);
        if bytes <= BUDGET {
            let mut state = self.0.lock().unwrap();
            if epoch == state.epoch && !state.entries.iter().any(|e| e.key == key) {
                while state.entries.len() >= SLOTS || state.used + bytes > BUDGET {
                    state.used -= state.entries.pop_back().unwrap().bytes;
                }
                state.entries.push_front(Entry {
                    key,
                    value: value.clone(),
                    bytes,
                });
                state.used += bytes;
            }
        }
        Ok(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scoped_hits_cancellation_and_invalidation() {
        let cache = Cache::<String>::default();
        let id = "1".repeat(40);
        let c = Cancel::default();
        let get = |base, path, data: &str| {
            cache
                .read(&id, base, Some(path), &c, || Ok(data.to_string()))
                .unwrap()
        };
        assert_eq!(*get(None, "a", "one"), "one");
        assert_eq!(*get(None, "a", "two"), "one");
        assert_eq!(*get(Some(&id), "a", "two"), "two");
        assert_eq!(*get(None, "b", "three"), "three");
        cache.clear();
        cache
            .read(&id, None, Some("a"), &c, || {
                cache.clear();
                Ok("late".into())
            })
            .unwrap();
        assert_eq!(*get(None, "a", "fresh"), "fresh");
        c.cancel();
        assert!(
            cache
                .read(&id, None, Some("a"), &c, || unreachable!())
                .is_err()
        );
    }
    #[test]
    fn bounded_by_bytes_and_entries() {
        let cache = Cache::<String>::default();
        let c = Cancel::default();
        for i in 0..50 {
            cache
                .read(&format!("{i:040x}"), None, None, &c, || Ok("a".into()))
                .unwrap();
        }
        assert_eq!(cache.0.lock().unwrap().entries.len(), SLOTS);
        for i in 0..2 {
            cache
                .read(&format!("{i:040x}"), None, None, &c, || {
                    Ok("b".repeat(BUDGET / 2))
                })
                .unwrap();
        }
        assert_eq!(cache.0.lock().unwrap().entries.len(), 1);
        cache
            .read(&"a".repeat(40), None, None, &c, || Ok("c".repeat(BUDGET)))
            .unwrap();
        assert_eq!(cache.0.lock().unwrap().entries.len(), 1);
    }
}
