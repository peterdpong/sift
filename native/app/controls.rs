use super::popover::{DROPDOWN_ITEM_PADDING, DROPDOWN_ITEM_RADIUS};
use super::tooltip::TooltipExt as _;
use crate::theme::*;
use gpui_kit::prelude::*;
use gpui_kit::*;
use gpui_kit::{
    assets::IconName,
    base::{Button as BaseButton, motion},
    component::{Icon, Sizable as _, spinner::Spinner},
};

pub(super) const LIST_ROW_HEIGHT: f32 = 26.;
pub(super) const HEADER_PILL_LINE_HEIGHT: f32 = 16.;
pub(super) const PILL_ICON_SIZE: f32 = 13.;
const PILL_ICON_INSET: f32 = 4.;
pub(super) const HEADER_PILL_HEIGHT: f32 = PILL_ICON_SIZE + PILL_ICON_INSET * 2. + 2.;
// Include the shared outer inset above/below the pills and the bottom border.
pub(super) const HEADER_HEIGHT: f32 = HEADER_PILL_HEIGHT + UI_SPACING * 2. + 1.;
pub(super) const HEADER_PILL_PADDING: f32 = 10.;
const FILE_HEADER_HEIGHT: f32 = CONTROL_HEIGHT + UI_SPACING * 2. + 1.;

#[derive(IntoElement)]
pub(super) struct FolderIcon {
    pub(super) id: SharedString,
    pub(super) expanded: bool,
}

impl RenderOnce for FolderIcon {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let openness = motion::transition(
            (self.id, "folder-openness"),
            if self.expanded { 1.0_f32 } else { 0.0_f32 },
            motion::Transition::new(std::time::Duration::from_millis(160)),
            window,
            cx,
        );

        div()
            .relative()
            .size(px(14.))
            .flex_shrink_0()
            .text_color(rgb(palette().muted))
            .child(
                Icon::new(IconName::FolderClosed)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(px(14.))
                    .opacity(1.0 - openness),
            )
            .child(
                Icon::new(IconName::FolderOpen)
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(px(14.))
                    .opacity(openness),
            )
    }
}

pub(super) const MOTION_DURATION: std::time::Duration = std::time::Duration::from_millis(160);

pub(super) fn motion_transition() -> motion::Transition {
    motion::Transition::new(MOTION_DURATION).ease(ease_out_quint())
}

pub(super) fn row() -> Div {
    div().flex().items_center().gap_2()
}

pub(super) fn empty_state(content: impl IntoElement) -> Div {
    column()
        .size_full()
        .items_center()
        .justify_center()
        .p(px(POPOVER_PADDING))
        .text_size(px(12.))
        .line_height(px(HEADER_PILL_LINE_HEIGHT))
        .text_color(rgb(palette().muted))
        .child(
            div()
                .debug_selector(|| "empty-state".into())
                .flex()
                .child(content),
        )
}

pub(super) fn empty_state_action(label: impl IntoElement, button: impl IntoElement) -> Div {
    column()
        .size_full()
        .items_center()
        .p(px(POPOVER_PADDING))
        .text_size(px(12.))
        .line_height(px(HEADER_PILL_LINE_HEIGHT))
        .text_color(rgb(palette().muted))
        .child(
            column()
                .flex_1()
                .justify_end()
                .items_center()
                .pb(px(16.))
                .child(label),
        )
        .child(button)
        .child(div().flex_1())
}

pub(super) fn list_empty_state(label: impl Into<SharedString>) -> Div {
    div()
        .py(px(4.))
        .px(px(8.))
        .text_size(px(12.))
        .line_height(px(HEADER_PILL_LINE_HEIGHT))
        .text_color(rgb(palette().muted))
        .child(label.into())
}

pub(super) fn loading_spinner() -> Spinner {
    Spinner::new()
        .icon(Icon::new(IconName::LoaderCircle))
        .color(rgb(palette().muted).into())
        .with_size(px(16.))
}

pub(super) fn shortcut_hint(keys: &'static str) -> Div {
    div().text_color(rgb(palette().muted)).child(keys)
}

pub(super) fn column() -> Div {
    div().flex().flex_col()
}

pub(super) fn file_header_row() -> Div {
    row()
        .h(px(FILE_HEADER_HEIGHT))
        .flex_shrink_0()
        .px(px(UI_SPACING))
        .gap(px(UI_SPACING))
        .bg(rgb(palette().subpanel))
        .border_b_1()
        .border_color(rgb(palette().border))
        .text_size(px(12.))
        .line_height(px(HEADER_PILL_LINE_HEIGHT))
}

pub(super) fn selected_surface<T: Styled>(element: T) -> T {
    element
        .bg(rgb(palette().selected))
        .border_1()
        .border_color(rgb(palette().selected_border))
        .text_color(rgb(palette().text))
        .shadow_sm()
}

pub(super) fn viewed_button(viewed: bool, disabled: bool) -> BaseButton {
    let tooltip = if viewed {
        "Mark file as unviewed"
    } else {
        "Mark file as viewed"
    };
    pill(BaseButton::new("viewed"))
        .flex_shrink_0()
        .border_color(rgb(palette().control_border))
        .bg(rgb(palette().surface))
        .text_color(rgb(palette().text))
        .when(viewed, selected_surface)
        .when(!disabled, |d| {
            d.hover(move |d| {
                let d = pill_hover(d);
                if viewed {
                    d.bg(rgb(palette().selected))
                } else {
                    d
                }
            })
        })
        .focus_visible(|d| d.border_color(rgb(palette().focus)))
        .styles(|styles| styles.disabled(|d| d.opacity(0.5)))
        .disabled(disabled)
        .role(accesskit::Role::CheckBox)
        .aria_toggled(if viewed {
            accesskit::Toggled::True
        } else {
            accesskit::Toggled::False
        })
        .accessibility_label("Viewed")
        .when(!disabled, |d| {
            d.with_shortcut_tooltip(tooltip, &super::MarkViewed, "Sift")
        })
        .child(
            div()
                .size(px(PILL_ICON_SIZE))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(2.))
                .border_1()
                .border_color(rgb(palette().muted))
                .when(viewed, |d| {
                    d.bg(rgb(0x737373)).border_color(rgb(palette().focus)).child(
                        Icon::new(IconName::Check)
                            .size(px(12.))
                            .text_color(rgb(0xffffff)),
                    )
                }),
        )
        .child("Viewed")
}

pub(super) fn icon_actions() -> Div {
    row().gap(px(UI_SPACING)).flex_shrink_0()
}

fn pill<T: Styled>(element: T) -> T {
    element
        .h(px(HEADER_PILL_HEIGHT))
        .min_w_0()
        .px(px(HEADER_PILL_PADDING))
        .gap(px(6.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .text_size(px(12.))
        .line_height(px(HEADER_PILL_LINE_HEIGHT))
}

fn pill_hover<T: Styled>(style: T) -> T {
    style
        .bg(rgb(palette().hover))
        .border_color(rgb(palette().selected_border))
}

pub(super) fn pill_surface<T: InteractiveElement + Styled>(element: T) -> T {
    pill(element)
        .bg(rgb(palette().surface))
        .border_color(rgb(palette().control_border))
        .text_color(rgb(palette().text))
        .hover(pill_hover)
}

pub(super) fn interactive_pill() -> Div {
    pill_surface(row())
}

pub(super) fn static_pill() -> Div {
    pill(row())
        .border_color(rgb(palette().border))
        .text_color(rgb(palette().text))
}

pub(super) fn menu_row_surface<T: InteractiveElement + Styled>(element: T, selected: bool) -> T {
    let element = element
        .w_full()
        .flex_shrink_0()
        .min_w_0()
        .text_size(px(12.))
        .line_height(px(HEADER_PILL_LINE_HEIGHT))
        .text_color(rgb(palette().text))
        .rounded(px(DROPDOWN_ITEM_RADIUS))
        .border_1()
        .border_color(rgba(0x00000000))
        .hover(move |d| if selected { d } else { d.bg(rgb(palette().hover)) });
    if selected {
        element.bg(rgb(palette().selected))
    } else {
        element
    }
}

fn menu_row_button(id: impl Into<ElementId>, selected: bool) -> BaseButton {
    menu_row_surface(BaseButton::new(id), selected)
        .px(px(DROPDOWN_ITEM_PADDING))
        .gap(px(6.))
        .justify_start()
        .text_left()
        .focus_visible(|d| d.border_color(rgb(palette().focus)))
        .styles(|styles| styles.disabled(|d| d.opacity(0.5)))
        .aria_selected(selected)
}

/// Single-line option row in dropdown menus and popover sidebars.
pub(super) fn menu_item(id: impl Into<ElementId>, selected: bool) -> BaseButton {
    menu_row_button(id, selected).h(px(HEADER_PILL_HEIGHT))
}

/// Single-line dropdown menu action row with a leading icon and debug selector.
pub(super) fn icon_menu_item(
    id: impl Into<SharedString>,
    icon: IconName,
    label: &'static str,
) -> BaseButton {
    icon_menu_item_styled(id, icon, label, false)
}

/// Destructive single-line dropdown menu action row.
pub(super) fn danger_menu_item(
    id: impl Into<SharedString>,
    icon: IconName,
    label: &'static str,
) -> BaseButton {
    icon_menu_item_styled(id, icon, label, true)
}

fn icon_menu_item_styled(
    id: impl Into<SharedString>,
    icon: IconName,
    label: &'static str,
    danger: bool,
) -> BaseButton {
    let id = id.into();
    let selector = id.clone();
    let p = palette();
    menu_item(id, false)
        .debug_selector(move || selector.to_string())
        .accessibility_label(label)
        .when(danger, |d| d.text_color(rgb(p.danger)))
        .child(
            Icon::new(icon)
                .size(px(PILL_ICON_SIZE))
                .flex_shrink_0()
                .text_color(rgb(if danger { p.danger } else { p.muted })),
        )
        .child(label)
}

/// Two-line option row in dropdown pickers.
pub(super) fn choice_button(id: impl Into<ElementId>, selected: bool) -> BaseButton {
    menu_row_button(id, selected).h(px(CHOICE_ROW_HEIGHT))
}

pub(super) fn icon_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: IconName,
) -> BaseButton {
    let label = label.into();
    icon_button_base(id, label.clone(), icon).with_tooltip(label)
}

pub(super) fn tinted_icon_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: IconName,
    text_color: Hsla,
    hover_bg: Hsla,
    hover_text: Hsla,
    focus_border: Hsla,
) -> BaseButton {
    let label = label.into();
    icon_button_styled(
        id,
        label.clone(),
        icon,
        text_color,
        hover_bg,
        hover_text,
        focus_border,
    )
    .with_tooltip(label)
}

pub(super) fn shortcut_icon_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: IconName,
    action: &dyn Action,
    context: &'static str,
) -> BaseButton {
    let label = label.into();
    icon_button_base(id, label.clone(), icon).with_shortcut_tooltip(label, action, context)
}

fn icon_button_base(id: impl Into<ElementId>, label: SharedString, icon: IconName) -> BaseButton {
    let p = palette();
    icon_button_styled(
        id,
        label,
        icon,
        rgb(p.muted).into(),
        rgb(p.hover).into(),
        rgb(p.text).into(),
        rgb(p.focus).into(),
    )
}

fn icon_button_styled(
    id: impl Into<ElementId>,
    label: SharedString,
    icon: IconName,
    text_color: Hsla,
    hover_bg: Hsla,
    hover_text: Hsla,
    focus_border: Hsla,
) -> BaseButton {
    BaseButton::new(id)
        .size(px(HEADER_PILL_HEIGHT))
        .flex_shrink_0()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(rgba(0x00000000))
        .text_color(text_color)
        .hover(move |d| d.bg(hover_bg).text_color(hover_text))
        .focus_visible(move |d| d.border_color(focus_border))
        .styles(move |styles| {
            styles
                .selected(move |d| d.bg(hover_bg).text_color(hover_text))
                .disabled(|d| d.opacity(0.5))
        })
        .child(Icon::new(icon).size(px(PILL_ICON_SIZE)))
        .accessibility_label(label)
}

pub(super) fn dropdown_pill_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    open: bool,
) -> BaseButton {
    let label = label.into();
    dropdown_pill_base(id, label.clone(), open)
        .child(div().flex_1().min_w_0().truncate().text_left().child(label))
        .child(dropdown_chevron())
}

pub(super) fn icon_dropdown_pill_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: impl IntoElement,
    open: bool,
) -> BaseButton {
    let label = label.into();
    dropdown_pill_base(id, label.clone(), open)
        .child(icon)
        .child(div().flex_1().min_w_0().truncate().text_left().child(label))
        .child(dropdown_chevron())
}

fn dropdown_pill_base(id: impl Into<ElementId>, label: SharedString, open: bool) -> BaseButton {
    pill_surface(BaseButton::new(id))
        .flex_shrink_0()
        .styles(|styles| styles.selected(pill_hover).disabled(|d| d.opacity(0.5)))
        .focus_visible(|d| d.border_color(rgb(palette().focus)))
        .selected(open)
        .aria_expanded(open)
        .accessibility_label(label)
}

fn dropdown_chevron() -> Icon {
    Icon::new(IconName::ChevronDown)
        .size(px(PILL_ICON_SIZE))
        .flex_shrink_0()
        .text_color(rgb(palette().muted))
}

pub(super) fn pill_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: Option<IconName>,
) -> BaseButton {
    let label = label.into();
    pill_surface(BaseButton::new(id))
        .flex_shrink_0()
        .focus_visible(|d| d.border_color(rgb(palette().focus)))
        .styles(|styles| styles.disabled(|d| d.opacity(0.5)))
        .accessibility_label(label.clone())
        .when_some(icon, |d, icon| {
            d.child(
                Icon::new(icon)
                    .size(px(PILL_ICON_SIZE))
                    .flex_shrink_0()
                    .text_color(rgb(palette().muted)),
            )
        })
        .child(label)
}

pub(super) fn icon_pill_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: IconName,
) -> BaseButton {
    let label = label.into();
    icon_pill_button_base(id, label.clone(), icon).with_tooltip(label)
}

pub(super) fn shortcut_icon_pill_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: IconName,
    action: &dyn Action,
    context: &'static str,
) -> BaseButton {
    let label = label.into();
    icon_pill_button_base(id, label.clone(), icon).with_shortcut_tooltip(label, action, context)
}

fn icon_pill_button_base(
    id: impl Into<ElementId>,
    label: SharedString,
    icon: IconName,
) -> BaseButton {
    pill(BaseButton::new(id))
        .size(px(HEADER_PILL_HEIGHT))
        .px_0()
        .justify_center()
        .flex_shrink_0()
        .bg(rgb(palette().surface))
        .border_color(rgb(palette().control_border))
        .text_color(rgb(palette().muted))
        .hover(|d| pill_hover(d).text_color(rgb(palette().text)))
        .focus_visible(|d| d.border_color(rgb(palette().focus)))
        .styles(|styles| {
            styles
                .selected(|d| pill_hover(d).text_color(rgb(palette().text)))
                .disabled(|d| d.opacity(0.5))
        })
        .child(Icon::new(icon).size(px(PILL_ICON_SIZE)))
        .accessibility_label(label)
}

const PILL_RESIZE: std::time::Duration = std::time::Duration::from_millis(180);
const PILL_TEXT_SIZE: f32 = 12.;

/// Slides a header pill to its new width when its content changes. Returns the
/// width while sliding, or `None` once settled. `fixed_width` is everything
/// except the label: padding, border, icons and gaps.
pub(super) fn sliding_pill_width(
    id: &'static str,
    label: &str,
    fixed_width: f32,
    max_width: Option<f32>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Pixels> {
    let label_width = if label.is_empty() {
        0.
    } else {
        let run = TextRun {
            len: label.len(),
            font: font(".AppleSystemUIFont"),
            color: rgb(palette().text).into(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(label.to_owned().into(), px(PILL_TEXT_SIZE), &[run], None)
            .width
            / px(1.)
    };
    let content_width = label_width + fixed_width;
    let target_width = max_width
        .map_or(content_width, |max| content_width.min(max))
        .ceil();
    let transition = motion::transition_with_status(
        id,
        target_width,
        motion::Transition::new(PILL_RESIZE).ease(ease_out_quint()),
        window,
        cx,
    );
    matches!(
        transition.status,
        motion::MotionStatus::Running | motion::MotionStatus::Delayed
    )
    .then(|| px(transition.value))
}

const COPIED_DURATION: std::time::Duration = std::time::Duration::from_millis(1500);

#[derive(IntoElement)]
pub(super) struct CopyButton {
    id: SharedString,
    text: SharedString,
    label: SharedString,
    style: StyleRefinement,
}

impl CopyButton {
    pub(super) fn new(
        id: impl Into<SharedString>,
        text: impl Into<SharedString>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            text: text.into(),
            label: label.into(),
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for CopyButton {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

#[derive(Default)]
struct CopyButtonState {
    copied: bool,
    reset: Option<Task<()>>,
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(
            (ElementId::from(self.id.clone()), "copied"),
            cx,
            |_, _| CopyButtonState::default(),
        );
        let copied = state.read(cx).copied;
        let label = if copied { "Copied".into() } else { self.label };
        let selector = self.id.clone();
        let text = self.text;
        let mut button = BaseButton::new(self.id)
            .debug_selector(move || selector.to_string())
            .flex_shrink_0()
            .size(px(HEADER_PILL_HEIGHT))
            .justify_center()
            .rounded(px(CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(palette().control_border))
            .bg(rgb(palette().surface))
            .text_color(rgb(palette().muted))
            .hover(|d| pill_hover(d).text_color(rgb(palette().text)))
            .focus_visible(|d| d.border_color(rgb(palette().focus)))
            .accessibility_label(label.clone())
            .with_tooltip(label.clone())
            .child(
                Icon::new(if copied {
                    IconName::Check
                } else {
                    IconName::Copy
                })
                .size(px(PILL_ICON_SIZE)),
            )
            .on_click(window.listener_for(&state, move |state, _, window, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
                state.copied = true;
                state.reset = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(COPIED_DURATION).await;
                    let _ = this.update(cx, |state, cx| {
                        state.copied = false;
                        cx.notify();
                    });
                }));
                cx.notify();
            }));
        button.style().refine(&self.style);
        button
    }
}
