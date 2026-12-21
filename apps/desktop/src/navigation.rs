//! History navigation is per worktree. Jumping outside the loaded window
//! keeps at most one return location, even after successive parent jumps.
use super::*;
pub(super) const HISTORY_ROW: f32 = 30.;
#[derive(Default)]
pub(super) struct Navigation {
    pub criteria: history::Criteria,
    pub follow_from: Option<String>,
    pub pinned: Option<String>,
    pub anchor: Option<String>,
    pub after_jump: Option<String>,
    pub source: Option<(String, String)>,
    pub paused: bool,
    pub trace: bool,
    pub check_position: Option<(String, Pixels)>,
    back: Option<(Page, Timeline, UniformListScrollHandle)>,
}
impl Navigation {
    pub fn reset_location(&mut self) {
        self.anchor = None;
        self.after_jump = None;
        self.source = None;
        self.back = None;
    }
}

impl Desktop {
    pub fn history_query(&self) -> Query {
        let mut q = if self.nav.anchor.is_some() {
            Query::default()
        } else {
            self.nav.criteria.query(&self.search)
        };
        q.follow = self.nav.follow_from.is_some() && self.nav.anchor.is_none();
        q.revision = self
            .nav
            .anchor
            .as_ref()
            .or(self.nav.follow_from.as_ref())
            .unwrap_or(&self.branch_filter)
            .clone();
        q
    }
    pub fn cancel_history(&mut self) {
        self.log_token.cancel();
        self.epoch.history += 1;
        self.reading = false;
    }
    pub fn file_history(&mut self, path: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.nav.reset_location();
        self.nav.criteria = Default::default();
        self.nav.follow_from = Some(if let Some(entry) = &self.stash {
            entry.oid.clone()
        } else if matches!(self.page, Page::History | Page::Search) {
            self.timeline
                .selected()
                .map(|c| c.id.clone())
                .unwrap_or_else(|| "HEAD".into())
        } else {
            "HEAD".into()
        });
        self.scope = history::SearchScope::File;
        self.query
            .update(cx, |q, c| q.set_value(path.to_owned(), w, c));
        self.search = format!("path:{path}");
        self.start_search(cx);
    }
    pub(super) fn jump_to_input(&mut self, cx: &mut Context<Self>) {
        if self.page != Page::History || !self.command_enabled("jump") || self.form.is_some() {
            return;
        }
        let input = self.jump_input.read(cx);
        if input.is_composing() {
            return;
        }
        let id = input.value();
        if self.error {
            self.info(i18n::ui().ready);
        }
        self.navigate(id.as_ref(), None, cx);
    }
    pub fn jump(&mut self, key: &str, _w: &mut Window, cx: &mut Context<Self>) {
        self.navigate(key, None, cx)
    }
    pub fn navigate(&mut self, key: &str, base: Option<String>, cx: &mut Context<Self>) {
        let Some(repo) = self.repo.clone() else {
            return;
        };
        let key = key.trim().to_ascii_lowercase();
        if matches!(self.page, Page::History | Page::Search)
            && self.timeline.rows.iter().any(|(c, _)| c.id == key)
        {
            self.go_to(key, base, cx);
            return;
        }
        self.cancel_history();
        let epoch = self.epoch.history;
        let token = engine::next(&mut self.log_token);
        self.reading = true;
        engine::worker(
            cx,
            move || {
                let oid = repo.resolve_commit(&key, &token)?;
                let base = base
                    .as_deref()
                    .map(|v| repo.resolve_commit(v, &token))
                    .transpose()?;
                Ok((oid, base))
            },
            move |s, r, cx| {
                if epoch != s.epoch.history {
                    return;
                }
                s.reading = false;
                match r {
                    Ok((oid, base)) => s.go_to(oid, base, cx),
                    Err(e) => s.fail(e),
                }
            },
        );
        cx.notify()
    }
    fn go_to(&mut self, oid: String, base: Option<String>, cx: &mut Context<Self>) {
        if matches!(self.page, Page::History | Page::Search) {
            if let Some(i) = self.timeline.rows.iter().position(|(c, _)| c.id == oid) {
                self.timeline_scroll
                    .scroll_to_item_strict(i + self.uncommitted_row(), ScrollStrategy::Center);
                self.load_commit(i, base, cx);
                return;
            }
            if self.nav.back.is_none() && !self.timeline.rows.is_empty() {
                self.nav.back = Some((
                    self.page,
                    std::mem::take(&mut self.timeline),
                    std::mem::take(&mut self.timeline_scroll),
                ));
            }
        }
        self.page = Page::History;
        self.nav.anchor = Some(oid);
        self.nav.after_jump = base;
        self.timeline = Default::default();
        self.timeline_scroll = Default::default();
        self.reset_preview(cx);
        self.load_history(false, cx)
    }
    pub fn leave_jump(&mut self, cx: &mut Context<Self>) {
        if let Some((page, timeline, scroll)) = self.nav.back.take() {
            self.nav.reset_location();
            self.page = page;
            self.timeline = timeline;
            self.timeline_scroll = scroll;
            self.reset_preview(cx);
            if let Some(i) = self.timeline.selected {
                self.select_commit(i, cx)
            }
            self.load_history(false, cx)
        } else {
            self.history_for(self.branch_filter.clone(), cx)
        }
    }
    pub fn compare_with_pin(&mut self, cx: &mut Context<Self>) {
        if let Some(i) = self.timeline.selected
            && let Some(base) = self.nav.pinned.clone()
        {
            self.load_commit(i, Some(base), cx)
        }
    }
}
