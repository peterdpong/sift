use super::controls::*;
use super::popover::*;
use super::*;
use crate::theme::*;
use gpui_kit::{
    assets::IconName,
    base::{ElementExt as _, POPUP_PRIORITY, motion},
    component::Icon,
};
use std::{
    cell::Cell,
    f32::consts::TAU,
    rc::Rc,
    time::Duration,
};

const MAX_VISIBLE_TOASTS: usize = 3;
pub(super) const TOAST_MARGIN: f32 = 16.;
pub(super) const TOAST_MAX_WIDTH: f32 = 520.;
const TOAST_MIN_MAX_WIDTH: f32 = 240.;
const TOAST_MAX_TEXT_HEIGHT: f32 = 180.;
const TOAST_PRIORITY: usize = POPUP_PRIORITY + 10;
const ESTIMATED_TOAST_HEIGHT: f32 = HEADER_PILL_HEIGHT + UI_SPACING * 2. + 2.;

const TOAST_ENTER_DURATION: Duration = Duration::from_millis(220);
const TOAST_OPACITY_ENTER_DURATION: Duration = Duration::from_millis(150);
const TOAST_EXIT_DURATION: Duration = Duration::from_millis(160);
const TOAST_NUDGE_DURATION: Duration = Duration::from_millis(180);
const TOAST_STACK_SPRING_RESPONSE: Duration = Duration::from_millis(220);

const TOAST_ENTER_RISE: f32 = 20.;
const TOAST_EXIT_DROP: f32 = 12.;
const TOAST_STACK_EXIT_DRIFT: f32 = 8.;
const TOAST_NUDGE_LIFT: f32 = 4.;

// Underdamped spring (response = 180ms, damping = 0.90) evaluated over TOAST_ENTER_DURATION:
// smooth acceleration off the bottom with a silky, snappy deceleration into rest.
const ENTER_SPRING_RESPONSE_SECS: f32 = 0.18;
const ENTER_SPRING_DAMPING: f32 = 0.90;

const TOAST_EXIT_EASING: motion::Easing = motion::Easing::CubicBezier {
    x1: 0.4,
    y1: 0.0,
    x2: 0.2,
    y2: 1.0,
};

thread_local! {
    static TOAST_NUDGE_KEYFRAMES: motion::Keyframes<f32> = motion::Keyframes::try_new([
        motion::Keyframe::new(0.0, 0.0_f32).ease(motion::Easing::EaseOut),
        motion::Keyframe::new(0.5, TOAST_NUDGE_LIFT).ease(motion::Easing::EaseInOut),
        motion::Keyframe::new(1.0, 0.0_f32),
    ])
    .expect("valid toast nudge keyframes");
}

pub(super) const ERROR_TOAST_DURATION: Duration = Duration::from_secs(8);
const WARNING_TOAST_DURATION: Duration = Duration::from_secs(6);
pub(super) const INFO_TOAST_DURATION: Duration = Duration::from_secs(4);
const SUCCESS_TOAST_DURATION: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToastKind {
    Error,
    Warning,
    Info,
    Success,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ToastStyle {
    icon: IconName,
    icon_color: Hsla,
    bg: Hsla,
    border: Hsla,
    hover_border: Hsla,
    text: Hsla,
    dismiss_icon: Hsla,
    dismiss_hover_bg: Hsla,
}

impl ToastKind {
    fn duration(self) -> Duration {
        match self {
            Self::Error => ERROR_TOAST_DURATION,
            Self::Warning => WARNING_TOAST_DURATION,
            Self::Info => INFO_TOAST_DURATION,
            Self::Success => SUCCESS_TOAST_DURATION,
        }
    }

    fn icon_and_accent(self) -> (IconName, u32) {
        let p = palette();
        match self {
            Self::Error => (IconName::CircleAlert, p.danger),
            Self::Warning => (IconName::TriangleAlert, p.warning),
            Self::Info => (IconName::Info, p.blue),
            Self::Success => (IconName::CircleCheck, p.success),
        }
    }

    fn style(self) -> ToastStyle {
        let p = palette();
        let light = is_light();
        let (icon, accent_hex) = self.icon_and_accent();
        let accent = Hsla::from(rgb(accent_hex));
        // Blend onto an opaque app base so floating toasts stay crisp and opaque over diffs.
        let base = Hsla::from(rgb(if light { p.surface } else { p.bg }));
        let (bg_alpha, border_alpha, hover_border_alpha, dismiss_hover_alpha) = if light {
            (0.15, 0.40, 0.58, 0.16)
        } else {
            (0.28, 0.55, 0.72, 0.22)
        };
        let bg = base.blend(accent.opacity(bg_alpha));
        let text = Hsla::from(rgb(p.text));
        ToastStyle {
            icon,
            icon_color: accent,
            bg,
            border: base.blend(accent.opacity(border_alpha)),
            hover_border: base.blend(accent.opacity(hover_border_alpha)),
            text,
            dismiss_icon: text.opacity(0.68),
            dismiss_hover_bg: bg.blend(accent.opacity(dismiss_hover_alpha)),
        }
    }

    fn role(self) -> accesskit::Role {
        match self {
            Self::Error | Self::Warning => accesskit::Role::Alert,
            Self::Info | Self::Success => accesskit::Role::Status,
        }
    }
}

#[derive(Clone, Copy)]
struct ToastMotionSample {
    visible: bool,
    entering: bool,
    slide: f32,
    opacity: f32,
}

fn toast_enter_spring_ease(progress: f32) -> f32 {
    if progress <= 0.0 {
        return 0.0;
    }
    if progress >= 1.0 {
        return 1.0;
    }
    let w0 = TAU / ENTER_SPRING_RESPONSE_SECS;
    SpringConfig::new(w0 * w0, 2.0 * ENTER_SPRING_DAMPING * w0, 1.0)
        .step(
            SpringState::default(),
            1.0,
            progress * TOAST_ENTER_DURATION.as_secs_f32(),
        )
        .position
}

fn sample_toast_motion(id: u64, open: bool, window: &mut Window, cx: &mut App) -> ToastMotionSample {
    let exit_transition = || motion::Transition::new(TOAST_EXIT_DURATION).easing(TOAST_EXIT_EASING);

    let slide = motion::Presence::new((("toast", id), "slide"), open)
        .transition(if open {
            motion::Transition::new(TOAST_ENTER_DURATION).ease(toast_enter_spring_ease)
        } else {
            exit_transition()
        })
        .sample(window, cx);

    let opacity = motion::Presence::new((("toast", id), "opacity"), open)
        .transition(if open {
            motion::Transition::new(TOAST_OPACITY_ENTER_DURATION).easing(motion::Easing::EaseOut)
        } else {
            exit_transition()
        })
        .sample(window, cx);

    let visible = (slide.should_render() && (open || slide.progress > 0.0))
        || (opacity.should_render() && (open || opacity.progress > 0.0));

    ToastMotionSample {
        visible,
        entering: open,
        slide: slide.progress,
        opacity: opacity.progress.clamp(0.0, 1.0),
    }
}

fn sample_toast_nudge(id: u64, epoch: u64, window: &mut Window, cx: &mut App) -> f32 {
    if epoch == 0 {
        return 0.0;
    }
    TOAST_NUDGE_KEYFRAMES.with(|keyframes| {
        motion::animate_keyframes(
            (("toast-nudge", id), format!("{epoch}")),
            keyframes,
            motion::Timing::new(TOAST_NUDGE_DURATION),
            window,
            cx,
        )
        .value
    })
}

pub(super) struct ToastEntry {
    pub(super) id: u64,
    pub(super) kind: ToastKind,
    pub(super) message: SharedString,
    duration: Duration,
    dismissed: bool,
    hovered: bool,
    nudge_epoch: u64,
    measured_height: Rc<Cell<Option<f32>>>,
    last_bottom_offset: Cell<f32>,
    timer: Option<Task<()>>,
}

#[derive(Default)]
pub(super) struct Toasts {
    entries: Vec<ToastEntry>,
    next_id: u64,
}

impl Toasts {
    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        !self.entries.iter().any(|entry| !entry.dismissed)
    }

    #[cfg(test)]
    pub(super) fn active(&self) -> Vec<(ToastKind, SharedString)> {
        self.entries
            .iter()
            .filter(|entry| !entry.dismissed)
            .map(|entry| (entry.kind, entry.message.clone()))
            .collect()
    }

    fn schedule_dismiss(id: u64, duration: Duration, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(duration).await;
            let _ = this.update(cx, |this, cx| {
                this.dismiss(id, cx);
            });
        })
    }

    pub(super) fn push(
        &mut self,
        kind: ToastKind,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let message = message.into();
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return None;
        }
        let message: SharedString = trimmed.to_owned().into();

        // Deduplicate matching active messages, reset their timer, and trigger a subtle nudge.
        if let Some(existing) = self
            .entries
            .iter_mut()
            .find(|entry| !entry.dismissed && entry.kind == kind && entry.message == message)
        {
            if !existing.hovered {
                existing.timer = Some(Self::schedule_dismiss(existing.id, existing.duration, cx));
            }
            existing.nudge_epoch += 1;
            cx.notify();
            return Some(existing.id);
        }

        let id = self.next_id;
        self.next_id += 1;
        let duration = kind.duration();
        let timer = Some(Self::schedule_dismiss(id, duration, cx));
        self.entries.push(ToastEntry {
            id,
            kind,
            message,
            duration,
            dismissed: false,
            hovered: false,
            nudge_epoch: 0,
            measured_height: Rc::new(Cell::new(None)),
            last_bottom_offset: Cell::new(0.0),
            timer,
        });

        let mut active = self.entries.iter().filter(|entry| !entry.dismissed).count();
        for entry in &mut self.entries {
            if active <= MAX_VISIBLE_TOASTS {
                break;
            }
            if !entry.dismissed {
                entry.dismissed = true;
                entry.hovered = false;
                entry.timer = None;
                active -= 1;
            }
        }

        cx.notify();
        Some(id)
    }

    pub(super) fn dismiss(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.id == id && !entry.dismissed)
        {
            entry.dismissed = true;
            entry.hovered = false;
            entry.timer = None;
            cx.notify();
        }
    }

    fn set_hovered(&mut self, id: u64, hovered: bool, cx: &mut Context<Self>) {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.id == id && !entry.dismissed)
        else {
            return;
        };
        if entry.hovered == hovered {
            return;
        }
        entry.hovered = hovered;
        entry.timer = if hovered {
            None
        } else {
            Some(Self::schedule_dismiss(entry.id, entry.duration, cx))
        };
    }

    fn prune(&mut self, ids: &[u64]) {
        self.entries
            .retain(|entry| !(entry.dismissed && ids.contains(&entry.id)));
    }
}

impl Render for Toasts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.entries.is_empty() {
            return div().absolute().size_0().into_any_element();
        }

        let viewport = window.viewport_size();
        let max_width = (viewport.width - px(TOAST_MARGIN * 2.))
            .max(px(TOAST_MIN_MAX_WIDTH))
            .min(px(TOAST_MAX_WIDTH));
        let text_pad_y = (HEADER_PILL_HEIGHT - HEADER_PILL_LINE_HEIGHT) / 2.;

        // Compute resting bottom offsets from newest (bottom) to oldest (top).
        // Exiting toasts keep their last offset frozen while remaining active toasts glide smoothly.
        let mut cursor = 0.0_f32;
        let mut targets = vec![0.0_f32; self.entries.len()];
        for (ix, entry) in self.entries.iter().enumerate().rev() {
            if !entry.dismissed {
                targets[ix] = cursor;
                entry.last_bottom_offset.set(cursor);
                let h = entry.measured_height.get().unwrap_or(ESTIMATED_TOAST_HEIGHT);
                cursor += h + UI_SPACING;
            } else {
                targets[ix] = entry.last_bottom_offset.get();
            }
        }

        let stack_spring = motion::Spring::new(TOAST_STACK_SPRING_RESPONSE);
        let toasts_entity = cx.entity().downgrade();

        let mut exiting_layers = Vec::new();
        let mut active_layers = Vec::new();
        let mut finished = Vec::new();

        for (entry, target_offset) in self.entries.iter().zip(targets) {
            let id = entry.id;
            let open = !entry.dismissed;
            let motion = sample_toast_motion(id, open, window, cx);
            if !motion.visible {
                if entry.dismissed {
                    finished.push(id);
                }
                continue;
            }

            let stack_y = motion::spring(
                ElementId::from(("toast-stack-y", id)),
                target_offset,
                stack_spring,
                window,
                cx,
            );
            let nudge = if open {
                sample_toast_nudge(id, entry.nudge_epoch, window, cx)
            } else {
                0.0
            };

            // Positive `bottom_y` moves upward from `viewport.height - TOAST_MARGIN`.
            let slide_delta = if motion.entering {
                -TOAST_ENTER_RISE * (1.0 - motion.slide)
            } else if target_offset <= 0.5 {
                -TOAST_EXIT_DROP * (1.0 - motion.slide)
            } else {
                TOAST_STACK_EXIT_DRIFT * (1.0 - motion.slide)
            };
            let bottom_y = stack_y + slide_delta + nudge;

            let height_cell = entry.measured_height.clone();
            let notify_entity = toasts_entity.clone();
            let style = entry.kind.style();

            let card = popover_surface()
                .id(("toast", id))
                .debug_selector(move || format!("toast-{id}"))
                .occlude()
                .flex_row()
                .items_start()
                .max_w(max_width)
                .pl(px(POPOVER_PADDING))
                .pr(px(UI_SPACING))
                .py(px(UI_SPACING))
                .gap(px(8.))
                .bg(style.bg)
                .border_color(style.border)
                .text_color(style.text)
                .hover(move |d| d.border_color(style.hover_border))
                .role(entry.kind.role())
                .aria_label(entry.message.clone())
                .on_prepaint(move |bounds, window, _| {
                    let h = f32::from(bounds.size.height);
                    if height_cell
                        .get()
                        .is_none_or(|prev| (prev - h).abs() > 0.5)
                    {
                        height_cell.set(Some(h));
                        let notify_entity = notify_entity.clone();
                        window.on_next_frame(move |_, cx| {
                            _ = notify_entity.update(cx, |_, cx| cx.notify());
                        });
                    }
                })
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.set_hovered(id, *hovered, cx);
                }))
                .child(
                    div()
                        .h(px(HEADER_PILL_HEIGHT))
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .child(
                            Icon::new(style.icon)
                                .size(px(PILL_ICON_SIZE))
                                .text_color(style.icon_color),
                        ),
                )
                .child(
                    div()
                        .id(("toast-message", id))
                        .debug_selector(move || format!("toast-message-{id}"))
                        .flex_1()
                        .min_w_0()
                        .max_h(px(TOAST_MAX_TEXT_HEIGHT))
                        .overflow_y_scroll()
                        .py(px(text_pad_y))
                        .whitespace_normal()
                        .text_color(style.text)
                        .child(entry.message.clone()),
                )
                .child(
                    tinted_icon_button(
                        ("dismiss-toast", id),
                        "Dismiss",
                        IconName::Close,
                        style.dismiss_icon,
                        style.dismiss_hover_bg,
                        style.text,
                        style.hover_border,
                    )
                    .debug_selector(move || format!("dismiss-toast-{id}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.dismiss(id, cx);
                    })),
                );

            let layer = div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(bottom_y))
                .flex()
                .justify_center()
                .child(
                    div()
                        .relative()
                        .opacity(motion.opacity)
                        .child(card)
                        .when(!open, |d| {
                            d.child(
                                div()
                                    .id(("toast-exit-shield", id))
                                    .absolute()
                                    .inset_0()
                                    .occlude(),
                            )
                        }),
                );

            if open {
                active_layers.push(layer);
            } else {
                exiting_layers.push(layer);
            }
        }

        if !finished.is_empty() {
            let this = cx.entity().downgrade();
            window.defer(cx, move |_, cx| {
                _ = this.update(cx, |this, _| this.prune(&finished));
            });
        }

        if exiting_layers.is_empty() && active_layers.is_empty() {
            return div().absolute().size_0().into_any_element();
        }

        div()
            .absolute()
            .inset_0()
            .child(
                deferred(
                    div()
                        .id("toast-stack")
                        .debug_selector(|| "toast-stack".into())
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(TOAST_MARGIN))
                        .h_0()
                        .children(exiting_layers)
                        .children(active_layers),
                )
                .with_priority(TOAST_PRIORITY),
            )
            .into_any_element()
    }
}

impl Sift {
    pub(super) fn show_toast(
        &mut self,
        kind: ToastKind,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.toasts
            .update(cx, |toasts, cx| toasts.push(kind, message, cx))
    }

    pub(super) fn show_error(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.show_toast(ToastKind::Error, message, cx)
    }

    #[allow(dead_code)]
    pub(super) fn show_warning(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.show_toast(ToastKind::Warning, message, cx)
    }

    pub(super) fn show_info(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.show_toast(ToastKind::Info, message, cx)
    }

    pub(super) fn show_success(
        &mut self,
        message: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.show_toast(ToastKind::Success, message, cx)
    }
}
