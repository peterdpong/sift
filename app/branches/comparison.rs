use crate::ui::controls::*;
use crate::ui::theme::*;
use gpui_kit::{
    assets::IconName,
    component::{ActiveTheme as _, Icon},
};
use gpui_kit::*;

fn branch_pill() -> Div {
    row()
        .h(px(HEADER_PILL_HEIGHT))
        .min_w_0()
        .gap_0()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(rgb(palette().border))
        .overflow_hidden()
}

fn branch_name(name: String, cx: &App) -> Div {
    div()
        .min_w_0()
        .px(px(HEADER_PILL_PADDING))
        .truncate()
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(px(12.))
        .text_color(rgb(palette().text))
        .child(name)
}

pub(crate) fn branch_comparison(base: String, head: String, cx: &App) -> Stateful<Div> {
    row()
        .id("branch-comparison")
        .min_w_0()
        .gap(px(UI_SPACING))
        .child(
            branch_pill()
                .debug_selector(|| "branch-base".into())
                .flex_shrink_1()
                .child(branch_name(base, cx)),
        )
        .child(
            Icon::new(IconName::ArrowLeft)
                .size(px(12.))
                .flex_shrink_0()
                .text_color(rgb(palette().muted)),
        )
        .child(
            row()
                .min_w_0()
                .flex_shrink_1()
                .gap(px(3.))
                .child(
                    branch_pill()
                        .debug_selector(|| "branch-head".into())
                        .flex_shrink_1()
                        .child(branch_name(head.clone(), cx)),
                )
                .child(
                    CopyButton::new("copy-branch", head, "Copy branch name"),
                ),
        )
}
