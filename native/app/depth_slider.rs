use super::controls::*;
use super::*;
use crate::model::{IntentChapter, IntentSlice};
use crate::theme::*;
use gpui_kit::base::motion;
use std::time::Duration;

pub(super) const DEPTH_MOTION_DURATION: Duration = Duration::from_millis(260);

pub(super) fn depth_transition() -> motion::Transition {
    motion::Transition::new(DEPTH_MOTION_DURATION).ease(ease_out_quint())
}

/// Progressive review depth from folded file outline to the complete diff.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum ReviewDepth {
    /// Chapters and folded 1-line file pleats only.
    Overview = 0,
    /// Core and risk-bearing diff pleats unfolded.
    Intent = 1,
    /// All curated intent pleats unfolded.
    Expanded = 2,
    /// Complete native GPUI diff view.
    #[default]
    FullDiff = 3,
}

impl ReviewDepth {
    pub(super) const ALL: [Self; 4] = [
        Self::Overview,
        Self::Intent,
        Self::Expanded,
        Self::FullDiff,
    ];

    pub(super) fn index(self) -> usize {
        self as usize
    }

    pub(super) fn from_index(index: usize) -> Self {
        match index {
            0 => Self::Overview,
            1 => Self::Intent,
            2 => Self::Expanded,
            _ => Self::FullDiff,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Overview => "Overview",
            Self::Intent => "Intent",
            Self::Expanded => "Expanded",
            Self::FullDiff => "Full",
        }
    }

    pub(super) fn step_out(self) -> Self {
        Self::from_index(self.index().saturating_sub(1))
    }

    pub(super) fn step_in(self) -> Self {
        Self::from_index((self.index() + 1).min(Self::ALL.len() - 1))
    }

    pub(super) fn is_intent_mode(self) -> bool {
        self != Self::FullDiff
    }
}

/// Whether an individual slice's code pleat is unfolded at the active depth.
pub(super) fn slice_visible_at_depth(slice: &IntentSlice, depth: ReviewDepth) -> bool {
    match depth {
        ReviewDepth::Overview => false,
        ReviewDepth::Intent => slice.tier == "core" || slice.tier == "risk",
        ReviewDepth::Expanded | ReviewDepth::FullDiff => true,
    }
}

/// Filter a chapter's unfolded slices according to the active review depth.
pub(super) fn visible_slices_for_depth<'a>(
    chapter: &'a IntentChapter,
    depth: ReviewDepth,
) -> Vec<&'a IntentSlice> {
    chapter
        .slices
        .iter()
        .filter(|slice| slice_visible_at_depth(slice, depth))
        .collect()
}

/// Crease shadow intensity peaking at the midpoint (0.5) of a paper fold.
pub(super) fn fold_crease_alpha(progress: f32) -> f32 {
    (progress.clamp(0.0, 1.0) * std::f32::consts::PI).sin() * 0.28
}

const SEGMENT_WIDTH: f32 = 62.;
const SEGMENT_HEIGHT: f32 = HEADER_PILL_HEIGHT - 4.;

impl Sift {
    pub(super) fn set_review_depth(
        &mut self,
        depth: ReviewDepth,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.is_none() {
            return;
        }
        let previous = self.review_depth;
        self.review_depth = depth;
        self.intent_state.slice_overrides.clear();

        if depth.is_intent_mode() {
            self.view_mode = ReviewViewMode::Intent;
            if depth == ReviewDepth::Expanded {
                self.intent_state.mechanical_expanded = true;
            }
            self.ensure_intent_cache_and_providers(window, cx);
        } else {
            self.view_mode = ReviewViewMode::FullDiff;
            if previous.is_intent_mode()
                && let Some(path) = self.file.clone()
            {
                self.diff.update(cx, |diff, cx| diff.focus_file(&path, cx));
            }
        }
        cx.notify();
    }

    pub(super) fn step_review_depth(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = if delta < 0 {
            self.review_depth.step_out()
        } else {
            self.review_depth.step_in()
        };
        self.set_review_depth(next, window, cx);
    }

    /// Non-overlapping geometric paper-fold transition between Full Diff and Intent View.
    ///
    /// Splitting the viewport into a clipped top Intent sheet and bottom Full Diff sheet
    /// separated by a shaded horizontal paper crease avoids subtree alpha artifacts and
    /// animates cleanly in both directions at full frame rate.
    pub(super) fn depth_transition_pane(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let intent_active = self.view_mode == ReviewViewMode::Intent;
        let fold = motion::transition(
            "diff-intent-fold",
            if intent_active { 1.0_f32 } else { 0.0_f32 },
            depth_transition(),
            window,
            cx,
        );

        if !intent_active && fold <= 0.002 {
            return self.diff.clone().into_any_element();
        }
        if intent_active && fold >= 0.998 {
            return self.intent_view(window, cx);
        }

        let p = palette();
        let crease_alpha = fold_crease_alpha(fold);
        let shadow_color = Hsla {
            h: 0.0,
            s: 0.0,
            l: 0.0,
            a: crease_alpha,
        };

        column()
            .id("depth-morph-stage")
            .debug_selector(|| "depth-morph-stage".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .bg(rgb(p.bg))
            .child(
                div()
                    .id("depth-morph-intent-layer")
                    .debug_selector(|| "depth-morph-intent-layer".into())
                    .relative()
                    .w_full()
                    .h(relative(fold))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .flex()
                    .child(self.intent_view(window, cx))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom_0()
                            .h(px(10.))
                            .bg(shadow_color),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(1.))
                    .flex_shrink_0()
                    .bg(rgb(p.selected_border)),
            )
            .child(
                div()
                    .id("depth-morph-diff-layer")
                    .debug_selector(|| "depth-morph-diff-layer".into())
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .child(self.diff.clone())
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top_0()
                            .h(px(12.))
                            .bg(shadow_color),
                    ),
            )
            .into_any_element()
    }

    /// Sift-native monochrome segmented depth slider with an animated sliding thumb
    /// supporting both direct clicks and continuous left-drag scrubbing.
    pub(super) fn depth_slider(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let depth = self.review_depth;
        let thumb_left = motion::transition(
            "review-depth-thumb",
            (depth.index() as f32) * SEGMENT_WIDTH,
            depth_transition(),
            window,
            cx,
        );

        let mut segments = row().relative().h(px(SEGMENT_HEIGHT)).gap_0();
        for stop in ReviewDepth::ALL {
            let idx = stop.index();
            let active = stop == depth;
            segments = segments.child(
                div()
                    .id(SharedString::from(format!("depth-stop-{idx}")))
                    .debug_selector(move || format!("depth-stop-{idx}"))
                    .w(px(SEGMENT_WIDTH))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_size(px(12.))
                    .text_color(rgb(if active { p.text } else { p.muted }))
                    .when(!active, |d| d.hover(|d| d.text_color(rgb(p.text))))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.set_review_depth(stop, window, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                        if event.pressed_button == Some(MouseButton::Left)
                            && this.review_depth != stop
                        {
                            this.set_review_depth(stop, window, cx);
                        }
                    }))
                    .child(stop.label()),
            );
        }

        div()
            .id("depth-slider")
            .debug_selector(|| "depth-slider".into())
            .h(px(HEADER_PILL_HEIGHT))
            .flex_shrink_0()
            .p(px(1.))
            .rounded(px(CONTROL_RADIUS))
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.control_border))
            .flex()
            .items_center()
            .child(
                div()
                    .id("depth-slider-track")
                    .debug_selector(|| "depth-slider-track".into())
                    .relative()
                    .w(px(SEGMENT_WIDTH * ReviewDepth::ALL.len() as f32))
                    .h(px(SEGMENT_HEIGHT))
                    // Sliding thumb sits behind the interactive segment labels so it never
                    // intercepts clicks or drag-scrubbing.
                    .child(
                        selected_surface(div())
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left(px(thumb_left))
                            .w(px(SEGMENT_WIDTH))
                            .rounded(px(CONTROL_RADIUS - 2.)),
                    )
                    .child(segments),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{ReviewDepth, fold_crease_alpha, visible_slices_for_depth};
    use crate::model::{IntentChapter, IntentSlice};

    #[test]
    fn depth_steps_slice_pleats_and_crease_shadow_behave_smoothly() {
        assert_eq!(ReviewDepth::Overview.step_out(), ReviewDepth::Overview);
        assert_eq!(ReviewDepth::Overview.step_in(), ReviewDepth::Intent);
        assert_eq!(ReviewDepth::Intent.step_in(), ReviewDepth::Expanded);
        assert_eq!(ReviewDepth::Expanded.step_in(), ReviewDepth::FullDiff);
        assert_eq!(ReviewDepth::FullDiff.step_in(), ReviewDepth::FullDiff);

        // Crease shading vanishes at rest (0 and 1) and peaks midway (0.5).
        assert!(fold_crease_alpha(0.0).abs() < 1e-4);
        assert!(fold_crease_alpha(1.0).abs() < 1e-4);
        assert!(fold_crease_alpha(0.5) > 0.2);

        let chapter = IntentChapter {
            id: "c1".into(),
            title: "Chapter".into(),
            summary: String::new(),
            slices: vec![
                IntentSlice {
                    id: "s-core".into(),
                    path: "a.rs".into(),
                    tier: "core".into(),
                    rationale: String::new(),
                    start_line: 1,
                    end_line: 5,
                    added: 4,
                    removed: 1,
                    lines: vec![],
                },
                IntentSlice {
                    id: "s-risk".into(),
                    path: "b.rs".into(),
                    tier: "risk".into(),
                    rationale: String::new(),
                    start_line: 1,
                    end_line: 3,
                    added: 2,
                    removed: 0,
                    lines: vec![],
                },
                IntentSlice {
                    id: "s-sup".into(),
                    path: "c.rs".into(),
                    tier: "supporting".into(),
                    rationale: String::new(),
                    start_line: 1,
                    end_line: 4,
                    added: 3,
                    removed: 2,
                    lines: vec![],
                },
                IntentSlice {
                    id: "s-test".into(),
                    path: "t.rs".into(),
                    tier: "test".into(),
                    rationale: String::new(),
                    start_line: 1,
                    end_line: 6,
                    added: 8,
                    removed: 0,
                    lines: vec![],
                },
            ],
        };

        assert_eq!(visible_slices_for_depth(&chapter, ReviewDepth::Overview).len(), 0);
        assert_eq!(visible_slices_for_depth(&chapter, ReviewDepth::Intent).len(), 2);
        assert_eq!(visible_slices_for_depth(&chapter, ReviewDepth::Expanded).len(), 4);
    }
}
