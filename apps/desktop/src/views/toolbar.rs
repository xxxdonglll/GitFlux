//! Keep the toolbar's SVG icons and labels out of history-only rerenders.
//! GPUI still invalidates its cached paint on hover, resize or style changes.
use super::*;

#[derive(Clone, Copy, PartialEq)]
struct Key {
    repository: bool,
    badges: [usize; 4],
    enabled: u32,
    scale: f32,
    compact: bool,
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
            &["clone", "open", "create", "~", "settings"]
        } else {
            &[
                "commit", "|", "pull", "push", "fetch", "|", "branch", "merge", "|", "stash",
                "discard", "tag", "~", "remote", "explorer", "settings",
            ]
        }
    }
    fn toolbar_badge(&self, id: &str) -> usize {
        match id {
            "commit" => self.status.changed_paths,
            "push" => self.status.ahead,
            "pull" => self.status.behind,
            "settings" => usize::from(self.updater.available()),
            _ => 0,
        }
    }
    pub(super) fn toolbar_element(
        &mut self,
        scale: f32,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ids = self.toolbar_ids();
        assert!(ids.len() <= u32::BITS as usize);
        let enabled = ids.iter().enumerate().fold(0u32, |mask, (i, &id)| {
            mask | (u32::from(!matches!(id, "|" | "~") && self.command_enabled(id)) << i)
        });
        let key = Key {
            repository: self.repo.is_some(),
            badges: ["commit", "pull", "push", "settings"].map(|id| self.toolbar_badge(id)),
            enabled,
            scale,
            compact,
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
        cached.1.clone().cached(
            StyleRefinement::default()
                .w_full()
                .h(px(layout::TOOLBAR))
                .flex_shrink_0(),
        )
    }
    fn toolbar(&self, width: Pixels, cx: &mut Context<Self>) -> Div {
        let mut bar = row()
            .w(width)
            .h(px(layout::TOOLBAR))
            .px(px(6.))
            .bg(rgb(palette().chrome))
            .border_b_1()
            .border_color(rgb(palette().border))
            .flex_shrink_0();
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
            let compact = f32::from(width) < 960.;
            let c = self.commands.get(id).unwrap();
            let label = match id {
                "settings" => "设置",
                "open" => "添加",
                "create" => "创建",
                "remote" => "远端",
                "explorer" => "资源管理器",
                _ => c.label,
            };
            let num = self.toolbar_badge(id);
            let view = col()
                .id(("tool", id_index(&self.commands, id)))
                .h(px(54.))
                .w(px(if id == "explorer" {
                    if compact { 68. } else { 75. }
                } else if compact {
                    48.
                } else {
                    55.
                }))
                .rounded(px(4.))
                .items_center()
                .justify_center()
                .gap(px(4.))
                .relative()
                .child(icon(
                    c.icon,
                    20.,
                    if matches!(id, "explorer" | "settings" | "remote") {
                        palette().muted
                    } else {
                        palette().link
                    },
                ))
                .child(div().text_size(px(12.)).child(label))
                .when(num > 0, |d| {
                    d.child(
                        div()
                            .absolute()
                            .top(px(1.))
                            .right_0()
                            .bg(rgb(palette().primary))
                            .text_color(rgb(palette().on_fill))
                            .rounded_full()
                            .px(px(4.))
                            .text_size(px(10.))
                            .child(if num > 999 {
                                "999+".to_string()
                            } else {
                                num.to_string()
                            }),
                    )
                });
            bar = bar.child(self.command_link(id, view, cx));
        }
        bar
    }
}
