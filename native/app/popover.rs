use super::controls::*;
use crate::theme::*;
use gpui_kit::assets::IconName;
use gpui_kit::base::{Popover, Popup, motion};
use gpui_kit::component::Icon;
use gpui_kit::prelude::*;
use gpui_kit::*;

const POPOVER_RISE: f32 = 6.;
pub(super) const POPOVER_ITEM_GAP: f32 = 2.;
pub(super) const DROPDOWN_PADDING: f32 = 4.;
pub(super) const DROPDOWN_ITEM_RADIUS: f32 = CONTROL_RADIUS - 2.;
pub(super) const DROPDOWN_ITEM_PADDING: f32 = 6.;

pub(super) fn popover_surface() -> Div {
    column()
        .bg(rgb(palette().surface))
        .border_1()
        .border_color(rgb(palette().control_border))
        .rounded(px(POPOVER_RADIUS))
        .overflow_hidden()
        .text_size(px(12.))
        .line_height(px(HEADER_PILL_LINE_HEIGHT))
        .text_color(rgb(palette().text))
        .shadow_lg()
}

pub(super) fn dropdown_surface() -> Div {
    popover_surface().rounded(px(CONTROL_RADIUS))
}

pub(super) fn popover_header() -> Div {
    row()
        .h(px(HEADER_HEIGHT))
        .flex_shrink_0()
        .pl(px(POPOVER_PADDING))
        .pr(px(UI_SPACING))
        .border_b_1()
        .border_color(rgb(palette().border))
}

pub(super) fn popover_footer() -> Div {
    div()
        .px(px(POPOVER_PADDING))
        .py(px(UI_SPACING))
        .flex_shrink_0()
        .border_t_1()
        .border_color(rgb(palette().border))
}

pub(super) fn popover_divider() -> Div {
    div()
        .h(px(1.))
        .w_full()
        .flex_shrink_0()
        .bg(rgb(palette().border))
}

pub(super) fn popover_menu_section() -> Div {
    column().p(px(DROPDOWN_PADDING)).gap(px(POPOVER_ITEM_GAP))
}

pub(super) fn popover_section_heading(label: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(11.))
        .line_height(px(14.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(palette().muted))
        .child(label.into())
}

pub(super) fn popover_status(message: impl Into<SharedString>) -> Div {
    div()
        .px(px(DROPDOWN_ITEM_PADDING + 1.))
        .py(px(3.))
        .text_color(rgb(palette().muted))
        .child(message.into())
}

pub(super) fn menu_check_slot(selected: bool) -> Div {
    div()
        .size(px(PILL_ICON_SIZE))
        .flex_shrink_0()
        .when(selected, |d| {
            d.child(
                Icon::new(IconName::Check)
                    .size(px(PILL_ICON_SIZE))
                    .text_color(rgb(palette().text)),
            )
        })
}

pub(super) fn choice_item_body(
    title: impl Into<SharedString>,
    subtitle: impl IntoElement,
) -> Div {
    column()
        .flex_1()
        .min_w_0()
        .gap_0()
        .child(
            div()
                .truncate()
                .text_size(px(12.))
                .line_height(px(HEADER_PILL_LINE_HEIGHT))
                .child(title.into()),
        )
        .child(
            div()
                .text_size(px(11.))
                .line_height(px(14.))
                .text_color(rgb(palette().muted))
                .child(subtitle),
        )
}

#[derive(Clone, Copy)]
pub(super) struct PopoverMotion {
    progress: f32,
    visible: bool,
}

impl PopoverMotion {
    pub(super) fn new(
        id: impl Into<SharedString>,
        open: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let sample = motion::Presence::new(id.into(), open)
            .transition(motion_transition())
            .sample(window, cx);

        Self {
            progress: sample.progress,
            visible: sample.should_render() && (open || sample.progress > 0.),
        }
    }

    pub(super) fn visible(&self) -> bool {
        self.visible
    }

    pub(super) fn fade(&self, content: Div) -> Div {
        content.opacity(self.progress)
    }

    pub(super) fn apply(&self, content: impl IntoElement) -> Div {
        self.surface(content.into_any_element(), true)
    }

    /// Like `apply`, but shields the content from input while it fades out.
    pub(super) fn apply_exiting(&self, content: impl IntoElement) -> Div {
        self.surface(content.into_any_element(), false)
    }

    pub(super) fn surface(&self, content: AnyElement, interactive: bool) -> Div {
        div()
            .relative()
            .top(px(-POPOVER_RISE * (1. - self.progress)))
            .opacity(self.progress)
            .child(content)
            .when(!interactive, |d| {
                d.child(
                    div()
                        .id("popover-exit-shield")
                        .absolute()
                        .inset_0()
                        .occlude(),
                )
            })
    }
}

pub(super) struct AnimatedPopover {
    id: SharedString,
    open: bool,
    motion: PopoverMotion,
}

impl AnimatedPopover {
    pub(super) fn new(
        id: impl Into<SharedString>,
        open: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let id = id.into();
        let motion = PopoverMotion::new(format!("{id}-motion"), open, window, cx);

        Self { id, open, motion }
    }

    pub(super) fn visible(&self) -> bool {
        self.motion.visible()
    }

    pub(super) fn open(&self) -> bool {
        self.open
    }

    pub(super) fn render(self, popover: Popover, content: Option<impl IntoElement>) -> Popup {
        let Self { id, open, motion } = self;
        let content = content
            .filter(|_| motion.visible())
            .map(IntoElement::into_any_element);

        let (live, closing) = if open {
            (content, None)
        } else {
            (None, content)
        };

        let popover = popover
            .anchor(Anchor::TopLeft)
            .offset(px(UI_SPACING))
            .open(open)
            .when_some(live, |popover, content| {
                popover.content(move |_, _, _| motion.surface(content, true))
            });

        Popup::new(SharedString::from(format!("{id}-closing")), popover)
            .flex_shrink_0()
            .min_w_0()
            .anchor(Anchor::TopLeft)
            .offset(px(UI_SPACING))
            .when_some(closing, |popup, content| {
                popup.content(motion.surface(content, false))
            })
    }
}

/// Shared open/close delay state for hover-triggered popovers whose content can
/// itself be hovered (e.g. header PR cards and sidebar queue hover cards).
#[derive(Default)]
pub(super) struct HoverCardState {
    pub(super) open: bool,
    pub(super) trigger_hovered: bool,
    pub(super) content_hovered: bool,
    pending_task: Option<Task<()>>,
}

impl HoverCardState {
    pub(super) fn update_hover(
        &mut self,
        suppressed: bool,
        open_delay: std::time::Duration,
        close_delay: std::time::Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_task = None;
        if suppressed {
            if self.open {
                self.open = false;
                cx.notify();
            }
            return;
        }
        if self.trigger_hovered || self.content_hovered {
            if !self.open {
                if open_delay.is_zero() {
                    self.open = true;
                    cx.notify();
                } else {
                    self.pending_task = Some(cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(open_delay).await;
                        let _ = this.update_in(cx, |state, _, cx| {
                            if state.trigger_hovered || state.content_hovered {
                                state.open = true;
                                cx.notify();
                            }
                        });
                    }));
                }
            }
        } else if self.open {
            // Allow the pointer to cross the gap before starting the exit fade.
            self.pending_task = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(close_delay).await;
                let _ = this.update_in(cx, |state, _, cx| {
                    if !state.trigger_hovered && !state.content_hovered {
                        state.open = false;
                        cx.notify();
                    }
                });
            }));
        }
    }
}
