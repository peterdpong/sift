use super::controls::*;
use super::depth_slider::{
    ReviewDepth, depth_transition, fold_crease_alpha, slice_visible_at_depth,
};
use super::popover::popover_surface;
use super::*;
use crate::diff::highlight::highlight_path_lines;
use crate::model::{
    IntentChapter, IntentDiffLine, IntentMechanicalFile, IntentSlice, OutsideIntentItem,
    ProviderInfo, ReviewIntent,
};
use crate::theme::*;
use gpui_kit::{
    assets::IconName,
    base::{input::HighlightStyleResolver as _, motion},
    component::{ActiveTheme as _, Icon},
};
use std::collections::{HashMap, HashSet};
use std::ops::Range;

fn estimated_code_height(slice: &IntentSlice) -> f32 {
    (slice.lines.len() as f32) * 20. + 26.
}

type SliceHighlights = Vec<Vec<(Range<usize>, SharedString)>>;

#[derive(Default)]
pub(super) struct IntentViewState {
    pub(super) intent: Option<ReviewIntent>,
    pub(super) cache_checked: bool,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
    pub(super) collapsed_chapters: HashSet<String>,
    pub(super) slice_overrides: HashMap<String, bool>,
    pub(super) mechanical_expanded: bool,
    highlights: HashMap<String, SliceHighlights>,
}

impl IntentViewState {
    pub(super) fn reset(&mut self) {
        self.intent = None;
        self.cache_checked = false;
        self.loading = false;
        self.error = None;
        self.collapsed_chapters.clear();
        self.slice_overrides.clear();
        self.mechanical_expanded = false;
        self.highlights.clear();
    }

    pub(super) fn set_intent(&mut self, intent: Option<ReviewIntent>) {
        self.highlights.clear();
        if let Some(ref data) = intent {
            for chapter in &data.chapters {
                for slice in &chapter.slices {
                    let texts: Vec<&str> = slice.lines.iter().map(|l| l.text.as_str()).collect();
                    let spans = highlight_path_lines(&slice.path, &texts);
                    self.highlights.insert(slice.id.clone(), spans);
                }
            }
        }
        self.intent = intent;
    }

    fn line_captures(&self, slice_id: &str, line_idx: usize) -> &[(Range<usize>, SharedString)] {
        self.highlights
            .get(slice_id)
            .and_then(|lines| lines.get(line_idx))
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

pub(super) fn attached_provider(providers: &[ProviderInfo]) -> Option<&ProviderInfo> {
    providers.iter().find(|provider| provider.available)
}

fn render_diff_line(
    line: &IntentDiffLine,
    captures: &[(Range<usize>, SharedString)],
    cx: &App,
) -> Div {
    let p = palette();
    let mono = cx.theme().mono_font_family.clone();

    if line.kind == "hunk" {
        return row()
            .w_full()
            .h(px(24.))
            .px(px(12.))
            .bg(rgb(p.subpanel))
            .border_y_1()
            .border_color(rgb(p.border))
            .text_size(px(11.))
            .text_color(rgb(p.muted))
            .font_family(mono)
            .child(line.text.clone());
    }

    let (bg, marker, marker_color) = match line.kind.as_str() {
        "add" => (p.diff_added_bg, "+", p.success),
        "del" => (p.diff_deleted_bg, "−", p.danger),
        _ => (p.bg, " ", p.muted),
    };
    let old_label = line.old_line.map(|n| n.to_string()).unwrap_or_default();
    let new_label = line.new_line.map(|n| n.to_string()).unwrap_or_default();

    let highlight_theme = cx.theme().highlight_theme.as_ref();
    let mut highlights = Vec::with_capacity(captures.len());
    for (range, name) in captures {
        if range.end <= line.text.len()
            && let Some(style) = highlight_theme.style(name)
        {
            highlights.push((range.clone(), style));
        }
    }

    let code = if highlights.is_empty() {
        div()
            .flex_1()
            .min_w_0()
            .pr(px(12.))
            .text_color(rgb(p.text))
            .whitespace_nowrap()
            .child(line.text.clone())
    } else {
        div()
            .flex_1()
            .min_w_0()
            .pr(px(12.))
            .text_color(rgb(p.text))
            .whitespace_nowrap()
            .child(StyledText::new(line.text.clone()).with_highlights(highlights))
    };

    row()
        .w_full()
        .gap_0()
        .bg(rgb(bg))
        .text_size(px(12.))
        .line_height(px(20.))
        .font_family(mono)
        .child(
            div()
                .w(px(40.))
                .flex_shrink_0()
                .pr(px(8.))
                .text_right()
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(old_label),
        )
        .child(
            div()
                .w(px(40.))
                .flex_shrink_0()
                .pr(px(8.))
                .text_right()
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(new_label),
        )
        .child(
            div()
                .w(px(16.))
                .flex_shrink_0()
                .text_center()
                .text_color(rgb(marker_color))
                .child(marker),
        )
        .child(code)
}

impl Sift {
    pub(super) fn load_providers(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.providers_loading {
            return;
        }
        self.providers_loading = true;
        self.rpc_quiet("providers", json!({}), window, cx, |this, result, _, cx| {
            this.providers_loading = false;
            this.providers_loaded = true;
            if let Ok(list) = result.and_then(decode::<Vec<ProviderInfo>>) {
                this.providers = list;
            }
            cx.notify();
        });
    }

    pub(super) fn ensure_intent_cache_and_providers(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if !self.providers_loaded && !self.providers_loading {
            self.load_providers(window, cx);
        }
        // Only check disk cache automatically; never run an AI agent prompt without confirmation.
        if self.intent_state.intent.is_none()
            && !self.intent_state.cache_checked
            && !self.intent_state.loading
        {
            self.load_review_intent("cache", false, window, cx);
        }
    }

    pub(super) fn toggle_intent_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.is_none() {
            return;
        }
        let target = if self.review_depth.is_intent_mode() {
            ReviewDepth::FullDiff
        } else {
            ReviewDepth::Intent
        };
        self.set_review_depth(target, window, cx);
    }

    pub(super) fn load_review_intent(
        &mut self,
        mode: &'static str,
        refresh: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = &self.review else {
            return;
        };
        self.intent_epoch += 1;
        let epoch = self.intent_epoch;
        self.intent_state.loading = true;
        self.intent_state.error = None;
        let params = json!({
            "review": review.request,
            "mode": mode,
            "refresh": refresh,
        });
        self.rpc(
            "reviewIntent",
            params,
            window,
            cx,
            move |this, result, _, _| {
                if this.intent_epoch != epoch {
                    return;
                }
                this.intent_state.loading = false;
                this.intent_state.cache_checked = true;
                match result.and_then(decode::<Option<ReviewIntent>>) {
                    Ok(intent) => {
                        this.intent_state.set_intent(intent);
                        this.intent_state.error = None;
                    }
                    Err(error) => {
                        this.intent_state.error = Some(error);
                    }
                }
            },
        );
        cx.notify();
    }

    pub(super) fn open_file_in_full_diff(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.review_depth = ReviewDepth::FullDiff;
        self.view_mode = ReviewViewMode::FullDiff;
        self.jump_file(path, window, cx);
        cx.notify();
    }

    fn render_outside_intent_section(
        &self,
        items: &[OutsideIntentItem],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let mut rows = column().w_full();
        for item in items {
            let jump_path = item.path.clone();
            rows = rows.child(
                row()
                    .w_full()
                    .px(px(12.))
                    .py(px(6.))
                    .justify_between()
                    .gap(px(10.))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.))
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .size(px(12.))
                                    .flex_shrink_0()
                                    .text_color(rgb(if item.risk == "high" {
                                        p.danger
                                    } else {
                                        p.warning
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(p.text))
                                    .truncate()
                                    .child(item.title.clone()),
                            )
                            .when(!item.reason.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.muted))
                                        .truncate()
                                        .child(item.reason.clone()),
                                )
                            }),
                    )
                    .child(
                        pill_button(
                            SharedString::from(format!("outside-jump-{}", item.id)),
                            item.path.clone(),
                            None,
                        )
                        .h(px(22.))
                        .px(px(8.))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_file_in_full_diff(jump_path.clone(), window, cx);
                        })),
                    ),
            );
        }

        column()
            .id("intent-outside-card")
            .debug_selector(|| "intent-outside-card".into())
            .w_full()
            .bg(rgb(p.subpanel))
            .border_l_2()
            .border_color(rgb(p.warning))
            .child(rows)
            .into_any_element()
    }

    fn render_intent_slice(
        &self,
        slice: &IntentSlice,
        unfolded: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let jump_path = slice.path.clone();
        let jump_id = SharedString::from(format!("intent-open-{}", slice.id));
        let slice_selector = format!("intent-slice-{}", slice.id);
        let code_selector = format!("intent-slice-code-{}", slice.id);

        let pleat = motion::transition(
            SharedString::from(format!("intent-pleat-{}", slice.id)),
            if unfolded { 1.0_f32 } else { 0.0_f32 },
            depth_transition(),
            window,
            cx,
        );
        let show_code = unfolded || pleat > 0.005;

        let code_block = if show_code {
            let mut code_rows = column().w_full();
            for (idx, line) in slice.lines.iter().enumerate() {
                let captures = self.intent_state.line_captures(&slice.id, idx);
                code_rows = code_rows.child(render_diff_line(line, captures, cx));
            }
            let scroll = div()
                .id(SharedString::from(format!("slice-code-{}", slice.id)))
                .debug_selector(move || code_selector.clone())
                .w_full()
                .overflow_x_scroll()
                .child(code_rows);

            if pleat >= 0.995 && unfolded {
                Some(scroll.into_any_element())
            } else {
                let est_h = estimated_code_height(slice);
                let crease_shadow = Hsla {
                    h: 0.0,
                    s: 0.0,
                    l: 0.0,
                    a: fold_crease_alpha(pleat),
                };
                Some(
                    div()
                        .relative()
                        .w_full()
                        .max_h(px((est_h * pleat).max(0.)))
                        .overflow_hidden()
                        .child(scroll)
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .right_0()
                                .bottom_0()
                                .h(px(8.))
                                .bg(crease_shadow),
                        )
                        .into_any_element(),
                )
            }
        } else {
            None
        };

        let toggle_slice_id = slice.id.clone();
        column()
            .id(SharedString::from(slice.id.clone()))
            .debug_selector(move || slice_selector.clone())
            .w_full()
            .border_b_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.bg))
            .child(
                file_header_row()
                    .px(px(12.))
                    .justify_between()
                    .child(
                        row()
                            .id(SharedString::from(format!("slice-toggle-{}", slice.id)))
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .cursor_pointer()
                            .gap(px(8.))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.intent_state
                                    .slice_overrides
                                    .insert(toggle_slice_id.clone(), !unfolded);
                                cx.notify();
                            }))
                            .child(
                                Icon::new(if unfolded {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .size(px(12.))
                                .flex_shrink_0()
                                .text_color(rgb(p.muted)),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(rgb(p.text))
                                    .child(slice.path.clone()),
                            )
                            .child(
                                row()
                                    .flex_shrink_0()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .text_color(rgb(p.success))
                                            .child(format!("+{}", slice.added)),
                                    )
                                    .child(
                                        div()
                                            .text_color(rgb(p.danger))
                                            .child(format!("−{}", slice.removed)),
                                    ),
                            )
                            .when(!slice.rationale.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(rgb(p.muted))
                                        .child(slice.rationale.clone()),
                                )
                            }),
                    )
                    .child(
                        pill_button(jump_id, "Open", Some(IconName::ArrowRight))
                            .h(px(22.))
                            .px(px(8.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_file_in_full_diff(jump_path.clone(), window, cx);
                            })),
                    ),
            )
            .children(code_block)
            .into_any_element()
    }

    fn render_intent_chapter(
        &self,
        chapter: &IntentChapter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let depth = self.review_depth;
        let collapsed = self.intent_state.collapsed_chapters.contains(&chapter.id);
        let toggle_id = chapter.id.clone();
        let chapter_selector = format!("intent-chapter-{}", chapter.id);

        let mut body = column().w_full();
        if !collapsed {
            for slice in &chapter.slices {
                let unfolded = self
                    .intent_state
                    .slice_overrides
                    .get(&slice.id)
                    .copied()
                    .unwrap_or_else(|| slice_visible_at_depth(slice, depth));
                body = body.child(self.render_intent_slice(slice, unfolded, window, cx));
            }
        }

        column()
            .id(SharedString::from(chapter.id.clone()))
            .debug_selector(move || chapter_selector.clone())
            .w_full()
            .child(
                div()
                    .id(SharedString::from(format!("chapter-toggle-{}", chapter.id)))
                    .cursor_pointer()
                    .w_full()
                    .h(px(30.))
                    .px(px(12.))
                    .bg(rgb(p.panel))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .hover(|d| d.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.intent_state.collapsed_chapters.remove(&toggle_id) {
                            this.intent_state
                                .collapsed_chapters
                                .insert(toggle_id.clone());
                        }
                        cx.notify();
                    }))
                    .child(
                        Icon::new(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .size(px(12.))
                        .text_color(rgb(p.muted)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .truncate()
                            .child(chapter.title.clone()),
                    )
                    .when(!chapter.summary.is_empty(), |d| {
                        d.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .text_color(rgb(p.muted))
                                .truncate()
                                .child(chapter.summary.clone()),
                        )
                    }),
            )
            .when(!collapsed, |d| d.child(body))
            .into_any_element()
    }

    fn render_mechanical_fold(
        &self,
        mechanical: &[IntentMechanicalFile],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let expanded = self.intent_state.mechanical_expanded;
        let pleat = motion::transition(
            "intent-mechanical-pleat",
            if expanded { 1.0_f32 } else { 0.0_f32 },
            depth_transition(),
            window,
            cx,
        );
        let render_list = expanded || pleat > 0.005;

        let mut list = column().w_full();
        if render_list {
            for file in mechanical {
                let jump_path = file.path.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("mech-{}", file.path)))
                        .cursor_pointer()
                        .w_full()
                        .h(px(LIST_ROW_HEIGHT))
                        .px(px(28.))
                        .border_b_1()
                        .border_color(rgb(p.border))
                        .hover(|d| d.bg(rgb(p.hover)))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_file_in_full_diff(jump_path.clone(), window, cx);
                        }))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .text_color(rgb(p.text))
                                .truncate()
                                .child(file.path.clone()),
                        )
                        .child(
                            row()
                                .flex_shrink_0()
                                .gap(px(4.))
                                .text_size(px(11.))
                                .child(
                                    div()
                                        .text_color(rgb(p.success))
                                        .child(format!("+{}", file.added)),
                                )
                                .child(
                                    div()
                                        .text_color(rgb(p.danger))
                                        .child(format!("−{}", file.removed)),
                                ),
                        ),
                );
            }
        }

        column()
            .id("intent-mechanical-card")
            .debug_selector(|| "intent-mechanical-card".into())
            .w_full()
            .child(
                div()
                    .id("intent-mechanical-toggle")
                    .debug_selector(|| "intent-mechanical-toggle".into())
                    .cursor_pointer()
                    .w_full()
                    .h(px(28.))
                    .px(px(12.))
                    .bg(rgb(p.subpanel))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .hover(|d| d.bg(rgb(p.hover)))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.intent_state.mechanical_expanded =
                            !this.intent_state.mechanical_expanded;
                        cx.notify();
                    }))
                    .child(
                        Icon::new(if expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .size(px(12.))
                        .text_color(rgb(p.muted)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(p.muted))
                            .child(format!(
                                "{} folded {}",
                                mechanical.len(),
                                if mechanical.len() == 1 {
                                    "file"
                                } else {
                                    "files"
                                },
                            )),
                    ),
            )
            .when(render_list, |d| {
                if pleat >= 0.995 && expanded {
                    d.child(list)
                } else {
                    let est_h = (mechanical.len() as f32) * LIST_ROW_HEIGHT + 8.;
                    d.child(
                        div()
                            .w_full()
                            .max_h(px((est_h * pleat).max(0.)))
                            .overflow_hidden()
                            .child(list),
                    )
                }
            })
            .into_any_element()
    }

    fn render_intent_prompt(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette();
        let attached = attached_provider(&self.providers);
        let (status_label, dot_color, hint) = if self.providers_loading && !self.providers_loaded {
            ("Checking local agents…".to_owned(), p.muted, None)
        } else if let Some(provider) = attached {
            (format!("{} ready", provider.label), p.success, None)
        } else {
            let hint = self
                .providers
                .first()
                .map(|item| item.install_hint.clone());
            ("No local agent".to_owned(), p.warning, hint)
        };

        let run_label = attached
            .map(|provider| format!("Run with {}", provider.label))
            .unwrap_or_else(|| "Run with agent".into());

        div()
            .id("intent-prompt")
            .debug_selector(|| "intent-prompt".into())
            .flex_1()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .bg(rgb(p.bg))
            .child(
                popover_surface()
                    .w(px(340.))
                    .p(px(POPOVER_PADDING))
                    .gap(px(10.))
                    .child(
                        row()
                            .justify_between()
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(div().size(px(7.)).rounded_full().bg(rgb(dot_color)))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text))
                                            .child(status_label),
                                    ),
                            )
                            .child(
                                icon_button(
                                    "intent-recheck-providers",
                                    "Recheck local agents",
                                    IconName::RefreshCw,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.load_providers(window, cx);
                                })),
                            ),
                    )
                    .when_some(hint, |d, hint| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.muted))
                                .child(hint),
                        )
                    })
                    .when_some(self.intent_state.error.clone(), |d, err| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.danger))
                                .child(err),
                        )
                    })
                    .child(
                        row()
                            .gap(px(UI_SPACING))
                            .child(
                                pill_button("intent-run-agent", run_label, None)
                                    .debug_selector(|| "intent-run-agent".into())
                                    .when(attached.is_some(), selected_surface)
                                    .disabled(attached.is_none() || self.intent_state.loading)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load_review_intent("agent", true, window, cx);
                                    })),
                            )
                            .child(
                                pill_button("intent-run-heuristic", "Preview", None)
                                    .debug_selector(|| "intent-run-heuristic".into())
                                    .disabled(self.intent_state.loading)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load_review_intent("heuristic", false, window, cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn intent_view(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        if self.intent_state.loading && self.intent_state.intent.is_none() {
            return div()
                .flex_1()
                .h_full()
                .child(empty_state(loading_spinner()))
                .into_any_element();
        }

        let Some(intent) = &self.intent_state.intent else {
            return self.render_intent_prompt(cx);
        };

        let attached = attached_provider(&self.providers).is_some();

        let mut content = column().w_full().child(
            file_header_row()
                .id("intent-summary-card")
                .debug_selector(|| "intent-summary-card".into())
                .px(px(12.))
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(if intent.summary.is_empty() {
                            p.muted
                        } else {
                            p.text
                        }))
                        .child(if intent.summary.is_empty() {
                            intent.source_badge()
                        } else {
                            intent.summary.clone()
                        }),
                )
                .child(
                    row()
                        .flex_shrink_0()
                        .gap(px(UI_SPACING))
                        .when(!intent.summary.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted))
                                    .child(intent.source_badge()),
                            )
                        })
                        .when(self.intent_state.loading, |d| d.child(loading_spinner()))
                        .child(
                            icon_pill_button("intent-refresh", "Re-run with agent", IconName::RefreshCw)
                                .disabled(!attached || self.intent_state.loading)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.load_review_intent("agent", true, window, cx);
                                })),
                        ),
                ),
        );

        if !intent.outside_intent.is_empty() {
            content = content.child(self.render_outside_intent_section(&intent.outside_intent, cx));
        }

        for chapter in &intent.chapters {
            content = content.child(self.render_intent_chapter(chapter, window, cx));
        }

        if !intent.mechanical.is_empty() {
            content = content.child(self.render_mechanical_fold(&intent.mechanical, window, cx));
        }

        div()
            .id("intent-view")
            .debug_selector(|| "intent-view".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .bg(rgb(p.bg))
            .child(content)
            .into_any_element()
    }
}
