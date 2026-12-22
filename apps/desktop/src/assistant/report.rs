use super::*;
use ai::{Coverage, Detail};

#[derive(Default)]
pub(crate) struct ReportView {
    selected: Option<Coverage>,
    page: usize,
}
impl Desktop {
    pub(crate) fn candidate_report(&self, cx: &mut Context<Self>) -> Div {
        match self.ai.candidate.as_ref() {
            Some(v) => col()
                .child(generation::usage(v.answer.requests, v.answer.tokens))
                .child(self.coverage_report(&v.answer.report, false, cx)),
            None => div().child(i18n::ui().this_suggestion_is_out_of_date),
        }
    }
    fn report_view_mut(&mut self, preview: bool) -> &mut ReportView {
        if preview {
            &mut self.options.report
        } else {
            &mut self.ai.report
        }
    }
    pub(crate) fn coverage_report(
        &self,
        details: &[Detail],
        preview: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette();
        let view = if preview {
            &self.options.report
        } else {
            &self.ai.report
        };
        let mut categories = row().gap(px(4.)).w_full();
        let t = i18n::ui();
        for (i, kind) in Coverage::ALL.into_iter().enumerate() {
            let n = details.iter().filter(|d| d.coverage == kind).count();
            if matches!(kind, Coverage::Listed | Coverage::Pending) && n == 0 {
                continue;
            }
            let active = view.selected == Some(kind);
            let mut item =
                col()
                    .id(("coverage", i))
                    .flex_1()
                    .items_center()
                    .gap(px(2.))
                    .py(px(6.))
                    .rounded(px(6.))
                    .bg(rgb(if active { p.nav_active } else { p.panel }))
                    .text_color(rgb(if active { p.link } else { p.muted }))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(15.))
                            .text_color(rgb(if n > 0 && kind == Coverage::Skipped {
                                p.danger
                            } else if active {
                                p.link
                            } else {
                                p.text
                            }))
                            .child(n.to_string()),
                    )
                    .child(div().text_size(px(12.)).child(
                        if preview && kind == Coverage::Skipped {
                            t.ai_rule_exclude
                        } else {
                            kind.label()
                        },
                    ));
            if n > 0 {
                item = item
                    .cursor_pointer()
                    .hover(|r| r.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        let view = s.report_view_mut(preview);
                        view.selected = (!active).then_some(kind);
                        view.page = 0;
                        cx.notify();
                    }));
            }
            categories = categories.child(item);
        }
        let mut content = col()
            .pt(px(10.))
            .gap(px(7.))
            .flex_shrink_0()
            .child(divider())
            .child(categories)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child(if preview {
                        t.ai_preview_note
                    } else {
                        t.ai_coverage_hint
                    }),
            );
        if let Some(kind) = view.selected {
            const PAGE: usize = 20;
            let mut rows = details.iter().filter(|d| d.coverage == kind);
            let pages = rows.clone().count().div_ceil(PAGE);
            let current = view.page.min(pages.saturating_sub(1));
            if pages > 1 {
                let mut nav = row()
                    .gap(px(8.))
                    .child(format!("{} / {}", current + 1, pages));
                for (id, title, page) in [
                    ("prev-detail", t.ai_report_prev, current.checked_sub(1)),
                    (
                        "next-detail",
                        t.ai_report_next,
                        (current + 1 < pages).then_some(current + 1),
                    ),
                ] {
                    if let Some(page) = page {
                        nav = nav.child(button(id, title, false).on_click(cx.listener(
                            move |s, _, _, cx| {
                                s.report_view_mut(preview).page = page;
                                cx.notify()
                            },
                        )));
                    }
                }
                content = content.child(nav);
            }
            for d in rows.by_ref().skip(current * PAGE).take(PAGE) {
                content = content.child(divider()).child(
                    col()
                        .gap(px(2.))
                        .flex_shrink_0()
                        .child(div().text_color(rgb(p.text)).child(d.path.clone()))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.muted))
                                .child(d.reason.clone()),
                        ),
                );
            }
        }
        content
    }
}
