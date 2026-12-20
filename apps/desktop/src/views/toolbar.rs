//! Keep the toolbar's SVG icons and labels out of history-only rerenders.
//! GPUI still invalidates its cached paint on hover, resize or style changes.
use super::*;

#[derive(Clone, Copy, PartialEq)]
struct Key {
    repository: bool,
    badges: [usize; 3],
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
                "pull", "push", "fetch", "|", "branch", "merge", "stash", "tag", "discard", "~",
                "remote", "explorer", "commit",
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
            let target = menu.clone();
            let home = self.repo.is_none();
            slot = slot.child(
                row()
                    .id("repo-picker")
                    .w_full()
                    .h(px(38.))
                    .px(px(8.))
                    .gap(px(9.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|r| r.bg(rgb(p.hover)))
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
                    .child(icon(
                        if home {
                            "arrow-right"
                        } else {
                            "chevrons-up-down"
                        },
                        14.,
                        p.muted,
                    ))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                            s.popup(context_menu::Target::Tab(menu.clone()), e.position, cx)
                        }),
                    )
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if home {
                            s.open(target.clone(), None, cx)
                        } else {
                            s.popup(
                                context_menu::Target::Tab(target.clone()),
                                point(px(10.), px(s.header_height() - 4.)),
                                cx,
                            )
                        }
                    })),
            );
        } else {
            slot = slot
                .gap(px(8.))
                .pl(px(18.))
                .child(icon("folders", 18., p.link))
                .child("本地仓库");
        }
        slot
    }
    fn toolbar_badge(&self, id: &str) -> usize {
        match id {
            "commit" => self.status.changed_paths,
            "push" => self.status.ahead,
            "pull" => self.status.behind,
            _ => 0,
        }
    }
    pub(super) fn toolbar_element(&mut self, w: &Window, cx: &mut Context<Self>) -> Div {
        let scale = w.scale_factor();
        let width = f32::from(w.viewport_size().width) - self.sidebar;
        let compact = width < 870.;
        let ids = self.toolbar_ids();
        assert!(ids.len() <= u32::BITS as usize);
        let enabled = ids.iter().enumerate().fold(0u32, |mask, (i, &id)| {
            mask | (u32::from(!matches!(id, "|" | "~") && self.command_enabled(id)) << i)
        });
        let key = Key {
            repository: self.repo.is_some(),
            badges: ["commit", "pull", "push"].map(|id| self.toolbar_badge(id)),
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
                    .max_w(px(if compact { 90. } else { 152. }))
                    .child(icon("git-branch", 15., p.link))
                    .child(
                        ellipsis(branch)
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD),
                    )
                    .child(icon("chevron-down", 12., p.muted))
                    .tooltip(|w, cx| component::tooltip::Tooltip::new("切换分支").build(w, cx));
                bar.child(self.command_link("switch", picker, cx))
                    .child(sep())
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
                "open" => "添加仓库",
                "create" => "创建仓库",
                "remote" => "添加远端",
                "explorer" => "资源管理器",
                _ => c.label,
            };
            let num = self.toolbar_badge(id);
            let main = id == "commit";
            let show_label = match id {
                "discard" | "remote" | "explorer" => false,
                "tag" | "stash" | "merge" | "branch" => available >= 870.,
                "fetch" => available >= 750.,
                _ => true,
            };
            let view = row()
                .id(("tool", id_index(&self.commands, id)))
                .h(px(32.))
                .flex_shrink_0()
                .px(px(if main {
                    12.
                } else if show_label {
                    8.
                } else {
                    7.
                }))
                .rounded(px(7.))
                .gap(px(6.))
                .justify_center()
                .text_size(px(13.))
                .whitespace_nowrap()
                .when(main, |r| {
                    r.ml(px(6.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .bg(rgb(p.primary))
                        .text_color(rgb(p.on_fill))
                })
                .child(icon(
                    if main { "check" } else { c.icon },
                    16.,
                    if main { p.on_fill } else { p.muted },
                ))
                .when(show_label, |r| r.child(label))
                .when(!show_label, |r| {
                    r.tooltip(move |w, cx| component::tooltip::Tooltip::new(label).build(w, cx))
                })
                .when(num > 0, |r| {
                    r.child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(if main { p.on_fill } else { p.link }))
                            .child(if num > 999 {
                                "999+".to_string()
                            } else {
                                num.to_string()
                            }),
                    )
                });
            bar = bar.child(
                self.command_link(id, view, cx)
                    .when(main, |r| r.hover(|r| r.bg(rgb(p.primary_hover)))),
            );
        }
        bar
    }
}
