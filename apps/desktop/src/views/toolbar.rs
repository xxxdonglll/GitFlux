//! Keep the toolbar's SVG icons and labels out of history-only rerenders.
//! GPUI still invalidates its cached paint on hover, resize or style changes.
use super::*;
use context_menu::PickerKind;

#[derive(Clone, Copy, PartialEq)]
struct Key {
    repository: bool,
    badges: [usize; 2],
    enabled: u32,
    scale: f32,
    available: f32,
}
pub(crate) struct Cached(Key, Entity<Toolbar>);
struct Toolbar(WeakEntity<Desktop>);

impl Render for Toolbar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.0
            .update(cx, |owner, cx| {
                owner.toolbar(window.viewport_size().width, cx)
            })
            .unwrap_or_else(|_| div())
    }
}

impl Desktop {
    fn toolbar_ids(&self) -> &'static [&'static str] {
        if self.repo.is_none() {
            &["clone", "open", "create"]
        } else {
            &[
                "pull", "push", "fetch", "|", "branch", "merge", "stash", "tag", "~", "remote",
                "explorer",
            ]
        }
    }
    fn repository_picker(&self, cx: &mut Context<Self>) -> Div {
        let p = palette();
        let path = self
            .repo
            .as_ref()
            .map(Repository::path)
            .or_else(|| self.prefs.tabs.first().map(PathBuf::as_path));
        let mut slot = row()
            .w(px(self.sidebar + 1.))
            .h_full()
            .flex_shrink_0()
            .px(px(9.))
            .border_r_1()
            .border_color(rgb(p.border));
        if let Some(path) = path {
            let menu = path.to_path_buf();
            let button = row()
                .id("repo-picker")
                .w_full()
                .h(px(38.))
                .px(px(8.))
                .gap(px(9.))
                .rounded(px(7.))
                .child(
                    row()
                        .size(px(28.))
                        .justify_center()
                        .rounded(px(7.))
                        .bg(rgb(p.nav_active))
                        .child(icon("folder-git-2", 18., p.link)),
                )
                .child(
                    ellipsis(repositories::tab_label(path, &self.prefs.tabs))
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex_1(),
                )
                .child(icon("chevrons-up-down", 14., p.muted))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                        s.popup(
                            context_menu::Target::Repository(menu.clone()),
                            e.position,
                            cx,
                        )
                    }),
                );
            slot = slot.child(self.picker_button(button, PickerKind::Repositories, cx));
        } else {
            slot = slot
                .gap(px(8.))
                .pl(px(18.))
                .child(icon("folders", 18., p.link))
                .child(i18n::ui().local_repositories);
        }
        slot
    }
    fn toolbar_badge(&self, id: &str) -> usize {
        match id {
            "push" => self.status.ahead,
            "pull" => self.status.behind,
            _ => 0,
        }
    }
    pub(super) fn toolbar_element(&mut self, w: &Window, cx: &mut Context<Self>) -> Div {
        let scale = w.scale_factor();
        let width = f32::from(w.viewport_size().width) - self.sidebar;
        let ids = self.toolbar_ids();
        assert!(ids.len() <= u32::BITS as usize);
        let enabled = ids.iter().enumerate().fold(0u32, |mask, (i, &id)| {
            mask | (u32::from(!matches!(id, "|" | "~") && self.command_enabled(id)) << i)
        });
        let key = Key {
            repository: self.repo.is_some(),
            badges: ["pull", "push"].map(|id| self.toolbar_badge(id)),
            enabled,
            scale,
            available: width,
        };
        // A different entity prevents a stale listener even on the first frame
        // after an operation disables an action.
        let cached = self.toolbar_cache.get_or_insert_with(|| {
            let weak = cx.weak_entity();
            Cached(key, cx.new(|_| Toolbar(weak)))
        });
        if cached.0 != key {
            timings::mark("toolbar_cache_replaced");
            let weak = cx.weak_entity();
            *cached = Cached(key, cx.new(|_| Toolbar(weak)));
        }
        let commands = cached
            .1
            .clone()
            .cached(StyleRefinement::default().flex_1().min_w_0().h_full());
        let p = palette();
        row()
            .h(px(layout::TOOLBAR))
            .pr(px(12.))
            .gap(px(8.))
            .bg(rgb(p.chrome))
            .border_b_1()
            .border_color(rgb(p.border))
            .flex_shrink_0()
            .child(self.repository_picker(cx))
            .when(self.repo.is_some(), |bar| {
                let branch = if self.status.branch.is_empty() {
                    "HEAD".to_string()
                } else {
                    self.status.branch.clone()
                };
                let picker = row()
                    .id("branch-picker")
                    .gap(px(6.))
                    .h(px(32.))
                    .px(px(6.))
                    .rounded(px(6.))
                    .min_w_0()
                    .max_w(px(152.))
                    .child(icon("git-branch", 15., p.link))
                    .child(
                        ellipsis(branch)
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(icon("chevron-down", 12., p.muted));
                let picker = if self.command_enabled("switch") {
                    self.picker_button(picker, PickerKind::LocalBranches, cx)
                } else {
                    picker.opacity(0.42)
                };
                bar.child(picker).child(sep())
            })
            .child(commands)
    }
    fn toolbar(&self, width: Pixels, cx: &mut Context<Self>) -> Div {
        let p = palette();
        let mut bar = row().h_full().w_full().gap(px(2.));
        let available = f32::from(width) - self.sidebar;
        for &id in self.toolbar_ids() {
            match id {
                "~" => {
                    bar = bar.child(flex());
                    continue;
                }
                "|" => {
                    bar = bar.child(sep());
                    continue;
                }
                _ => {}
            }
            let c = self.commands.get(id).unwrap();
            let label = match id {
                "open" => i18n::ui().toolbar_add_repository,
                "create" => i18n::ui().toolbar_create_repository,
                "remote" => i18n::ui().add_remote,
                "explorer" => i18n::ui().open_current_repository_folder,
                _ => i18n::localize(c.label),
            };
            let num = self.toolbar_badge(id);
            let show_label = match id {
                "remote" | "explorer" => false,
                "tag" | "stash" | "merge" | "branch" => available >= 870.,
                "fetch" => available >= 750.,
                _ => true,
            };
            let view =
                row()
                    .id(("tool", id_index(&self.commands, id)))
                    .h(px(32.))
                    .flex_shrink_0()
                    .px(px(if show_label { 8. } else { 7. }))
                    .rounded(px(7.))
                    .gap(px(6.))
                    .justify_center()
                    .text_size(px(13.))
                    .whitespace_nowrap()
                    .child(icon(c.icon, 16., p.muted))
                    .when(show_label, |r| r.child(label))
                    .when(!show_label, |r| {
                        r.tooltip(move |w, cx| component::tooltip::Tooltip::new(label).build(w, cx))
                    })
                    .when(num > 0, |r| {
                        r.child(div().text_size(px(11.)).text_color(rgb(p.link)).child(
                            if num > 999 {
                                "999+".to_string()
                            } else {
                                num.to_string()
                            },
                        ))
                    });
            bar = bar.child(self.command_link(id, view, cx));
        }
        bar
    }
}
