use super::controls::*;
use super::*;
use crate::model::{
    IntentChapter, IntentDiffLine, IntentMechanicalFile, IntentSlice, OutsideIntentItem,
    ProviderInfo, ReviewIntent,
};
use crate::theme::*;
use gpui_kit::{assets::IconName, component::Icon};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct IntentViewState {
    pub(super) intent: Option<ReviewIntent>,
    pub(super) cache_checked: bool,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
    pub(super) collapsed_chapters: HashSet<String>,
    pub(super) mechanical_expanded: bool,
}

impl IntentViewState {
    pub(super) fn reset(&mut self) {
        self.intent = None;
        self.cache_checked = false;
        self.loading = false;
        self.error = None;
        self.collapsed_chapters.clear();
        self.mechanical_expanded = false;
    }
}

pub(super) fn attached_provider(providers: &[ProviderInfo]) -> Option<&ProviderInfo> {
    providers.iter().find(|provider| provider.available)
}

fn tier_badge(tier: &str) -> (&'static str, u32) {
    let p = palette();
    match tier {
        "core" => ("Core", p.blue),
        "risk" => ("Risk", p.danger),
        "test" => ("Test", p.purple),
        _ => ("Supporting", p.muted),
    }
}

fn risk_badge(risk: &str) -> (&'static str, u32) {
    let p = palette();
    match risk {
        "high" => ("High risk", p.danger),
        "low" => ("Low risk", p.muted),
        _ => ("Medium risk", p.warning),
    }
}

fn badge_pill(label: impl Into<SharedString>, color: u32) -> Div {
    div()
        .px(px(7.))
        .py(px(1.))
        .rounded_full()
        .border_1()
        .border_color(rgb(palette().border))
        .bg(rgb(palette().subpanel))
        .text_size(px(11.))
        .line_height(px(15.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(color))
        .child(label.into())
}

fn render_diff_line(line: &IntentDiffLine) -> Div {
    let p = palette();
    if line.kind == "hunk" {
        return div()
            .w_full()
            .px(px(10.))
            .py(px(3.))
            .bg(rgb(p.subpanel))
            .border_b_1()
            .border_color(rgb(p.border))
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(rgb(p.muted))
            .font_family("Menlo")
            .child(line.text.clone());
    }

    let (bg, marker, marker_color) = match line.kind.as_str() {
        "add" => (p.diff_added_bg, "+", p.success),
        "del" => (p.diff_deleted_bg, "−", p.danger),
        _ => (p.bg, " ", p.muted),
    };
    let old_label = line
        .old_line
        .map(|n| n.to_string())
        .unwrap_or_default();
    let new_label = line
        .new_line
        .map(|n| n.to_string())
        .unwrap_or_default();

    row()
        .w_full()
        .gap_0()
        .bg(rgb(bg))
        .text_size(px(12.))
        .line_height(px(18.))
        .font_family("Menlo")
        .child(
            div()
                .w(px(38.))
                .flex_shrink_0()
                .pr(px(6.))
                .text_right()
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(old_label),
        )
        .child(
            div()
                .w(px(38.))
                .flex_shrink_0()
                .pr(px(6.))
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
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pr(px(10.))
                .text_color(rgb(p.text))
                .whitespace_nowrap()
                .child(line.text.clone()),
        )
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
        self.view_mode = match self.view_mode {
            ReviewViewMode::FullDiff => ReviewViewMode::Intent,
            ReviewViewMode::Intent => ReviewViewMode::FullDiff,
        };
        if self.view_mode == ReviewViewMode::Intent {
            self.ensure_intent_cache_and_providers(window, cx);
        }
        cx.notify();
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
                        this.intent_state.intent = intent;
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
        self.view_mode = ReviewViewMode::FullDiff;
        self.jump_file(path, window, cx);
        cx.notify();
    }

    fn render_outside_intent_card(
        &self,
        items: &[OutsideIntentItem],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let mut list = column().gap(px(8.));
        for item in items {
            let (risk_label, risk_color) = risk_badge(&item.risk);
            let jump_path = item.path.clone();
            let line_label = match (item.start_line, item.end_line) {
                (Some(s), Some(e)) if e > s => format!("{}:{s}–{e}", item.path),
                (Some(s), _) => format!("{}:{s}", item.path),
                _ => item.path.clone(),
            };
            list = list.child(
                column()
                    .p(px(10.))
                    .gap(px(4.))
                    .rounded(px(CONTROL_RADIUS))
                    .bg(rgb(p.surface))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(
                        row()
                            .justify_between()
                            .child(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(6.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(12.))
                                            .text_color(rgb(p.text))
                                            .child(item.title.clone()),
                                    )
                                    .child(badge_pill(risk_label, risk_color)),
                            )
                            .child(
                                pill_button(
                                    SharedString::from(format!("outside-jump-{}", item.id)),
                                    line_label,
                                    Some(IconName::ArrowRight),
                                )
                                .h(px(22.))
                                .px(px(8.))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.open_file_in_full_diff(jump_path.clone(), window, cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(p.muted))
                            .child(item.reason.clone()),
                    ),
            );
        }

        column()
            .id("intent-outside-card")
            .debug_selector(|| "intent-outside-card".into())
            .p(px(12.))
            .gap(px(8.))
            .rounded(px(CONTROL_RADIUS + 2.))
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.warning))
            .child(
                row()
                    .gap(px(6.))
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .size(px(14.))
                            .text_color(rgb(p.warning)),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .text_color(rgb(p.text))
                            .child(format!(
                                "Outside stated intent ({})",
                                items.len()
                            )),
                    ),
            )
            .child(list)
            .into_any_element()
    }

    fn render_intent_slice(&self, slice: &IntentSlice, cx: &mut Context<Self>) -> AnyElement {
        let p = palette();
        let (tier_label, tier_color) = tier_badge(&slice.tier);
        let jump_path = slice.path.clone();
        let jump_id = SharedString::from(format!("intent-open-{}", slice.id));
        let slice_selector = format!("intent-slice-{}", slice.id);
        let range_label = if slice.end_line > slice.start_line {
            format!("L{}–{}", slice.start_line, slice.end_line)
        } else {
            format!("L{}", slice.start_line)
        };

        let mut code_rows = column().w_full();
        for line in &slice.lines {
            code_rows = code_rows.child(render_diff_line(line));
        }

        column()
            .id(SharedString::from(slice.id.clone()))
            .debug_selector(move || slice_selector.clone())
            .rounded(px(CONTROL_RADIUS))
            .border_1()
            .border_color(rgb(p.border))
            .bg(rgb(p.bg))
            .overflow_hidden()
            .child(
                column()
                    .px(px(10.))
                    .py(px(8.))
                    .gap(px(4.))
                    .bg(rgb(p.subpanel))
                    .border_b_1()
                    .border_color(rgb(p.border))
                    .child(
                        row()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                row()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(6.))
                                    .child(badge_pill(tier_label, tier_color))
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .font_family("Menlo")
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text))
                                            .child(slice.path.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(11.))
                                            .text_color(rgb(p.muted))
                                            .child(range_label),
                                    )
                                    .child(
                                        row()
                                            .flex_shrink_0()
                                            .gap(px(4.))
                                            .text_size(px(11.))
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
                                    ),
                            )
                            .child(
                                pill_button(jump_id, "Open in diff", Some(IconName::ArrowRight))
                                    .h(px(22.))
                                    .px(px(8.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_file_in_full_diff(jump_path.clone(), window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(17.))
                            .text_color(rgb(p.text))
                            .child(slice.rationale.clone()),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("slice-code-{}", slice.id)))
                    .w_full()
                    .overflow_x_scroll()
                    .child(code_rows),
            )
            .into_any_element()
    }

    fn render_intent_chapter(
        &self,
        index: usize,
        chapter: &IntentChapter,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let collapsed = self.intent_state.collapsed_chapters.contains(&chapter.id);
        let toggle_id = chapter.id.clone();
        let chapter_selector = format!("intent-chapter-{}", chapter.id);

        let mut body = column().gap(px(10.));
        if !collapsed {
            for slice in &chapter.slices {
                body = body.child(self.render_intent_slice(slice, cx));
            }
        }

        column()
            .id(SharedString::from(chapter.id.clone()))
            .debug_selector(move || chapter_selector.clone())
            .p(px(12.))
            .gap(px(10.))
            .rounded(px(CONTROL_RADIUS + 2.))
            .bg(rgb(p.panel))
            .border_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .id(SharedString::from(format!("chapter-toggle-{}", chapter.id)))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.intent_state.collapsed_chapters.remove(&toggle_id) {
                            this.intent_state
                                .collapsed_chapters
                                .insert(toggle_id.clone());
                        }
                        cx.notify();
                    }))
                    .child(
                        row()
                            .items_start()
                            .gap(px(8.))
                            .child(
                                div()
                                    .size(px(20.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(rgb(p.selected))
                                    .border_1()
                                    .border_color(rgb(p.selected_border))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.text))
                                    .child(format!("{}", index + 1)),
                            )
                            .child(
                                column()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(13.))
                                            .line_height(px(18.))
                                            .text_color(rgb(p.text))
                                            .child(chapter.title.clone()),
                                    )
                                    .when(!chapter.summary.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_size(px(12.))
                                                .line_height(px(17.))
                                                .text_color(rgb(p.muted))
                                                .child(chapter.summary.clone()),
                                        )
                                    }),
                            )
                            .child(
                                row()
                                    .flex_shrink_0()
                                    .gap(px(6.))
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted))
                                    .child(format!(
                                        "{} {}",
                                        chapter.slices.len(),
                                        if chapter.slices.len() == 1 {
                                            "slice"
                                        } else {
                                            "slices"
                                        }
                                    ))
                                    .child(
                                        Icon::new(if collapsed {
                                            IconName::ChevronRight
                                        } else {
                                            IconName::ChevronDown
                                        })
                                        .size(px(13.))
                                        .text_color(rgb(p.muted)),
                                    ),
                            ),
                    ),
            )
            .when(!collapsed, |d| d.child(body))
            .into_any_element()
    }

    fn render_mechanical_fold(
        &self,
        mechanical: &[IntentMechanicalFile],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let expanded = self.intent_state.mechanical_expanded;
        let total_lines: usize = mechanical.iter().map(|f| f.added + f.removed).sum();

        let mut list = column().gap(px(4.));
        if expanded {
            for file in mechanical {
                let jump_path = file.path.clone();
                list = list.child(
                    div()
                        .id(SharedString::from(format!("mech-{}", file.path)))
                        .cursor_pointer()
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(CONTROL_RADIUS))
                        .hover(|d| d.bg(rgb(p.hover)))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_file_in_full_diff(jump_path.clone(), window, cx);
                        }))
                        .child(
                            row()
                                .justify_between()
                                .gap(px(8.))
                                .child(
                                    row()
                                        .flex_1()
                                        .min_w_0()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .font_family("Menlo")
                                                .text_size(px(12.))
                                                .text_color(rgb(p.text))
                                                .truncate()
                                                .child(file.path.clone()),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.))
                                                .text_color(rgb(p.muted))
                                                .truncate()
                                                .child(file.reason.clone()),
                                        ),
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
                        ),
                );
            }
        }

        column()
            .id("intent-mechanical-card")
            .debug_selector(|| "intent-mechanical-card".into())
            .p(px(10.))
            .gap(px(8.))
            .rounded(px(CONTROL_RADIUS + 2.))
            .bg(rgb(p.subpanel))
            .border_1()
            .border_color(rgb(p.border))
            .child(
                div()
                    .id("intent-mechanical-toggle")
                    .debug_selector(|| "intent-mechanical-toggle".into())
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.intent_state.mechanical_expanded =
                            !this.intent_state.mechanical_expanded;
                        cx.notify();
                    }))
                    .child(
                        row()
                            .justify_between()
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(
                                        Icon::new(if expanded {
                                            IconName::ChevronDown
                                        } else {
                                            IconName::ChevronRight
                                        })
                                        .size(px(13.))
                                        .text_color(rgb(p.muted)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text))
                                            .child(format!(
                                                "Mechanical & folded files ({} {}, {} changed lines)",
                                                mechanical.len(),
                                                if mechanical.len() == 1 {
                                                    "file"
                                                } else {
                                                    "files"
                                                },
                                                total_lines
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted))
                                    .child(if expanded { "Hide" } else { "Expand" }),
                            ),
                    ),
            )
            .when(expanded, |d| d.child(list))
            .into_any_element()
    }

    fn render_intent_prompt(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette();
        let file_count = self.review.as_ref().map_or(0, |r| r.files.len());
        let (added, removed) = self.file_list.read(cx).counts();
        let attached = attached_provider(&self.providers);
        let provider_status = if self.providers_loading && !self.providers_loaded {
            ("Checking local coding agents…".to_owned(), p.muted, None)
        } else if let Some(provider) = attached {
            (
                format!("{} attached and ready", provider.label),
                p.success,
                None,
            )
        } else {
            let hint = self
                .providers
                .first()
                .map(|item| item.install_hint.clone())
                .unwrap_or_else(|| "Install a local coding agent CLI on PATH.".into());
            (
                "No local coding agent attached".to_owned(),
                p.warning,
                Some(hint),
            )
        };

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
                column()
                    .w_full()
                    .max_w(px(480.))
                    .p(px(18.))
                    .gap(px(12.))
                    .rounded(px(CONTROL_RADIUS + 2.))
                    .bg(rgb(p.panel))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                Icon::new(IconName::Sparkles)
                                    .size(px(16.))
                                    .text_color(rgb(p.purple)),
                            )
                            .child(
                                div()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_size(px(14.))
                                    .text_color(rgb(p.text))
                                    .child("Run Intent View analysis?"),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .line_height(px(18.))
                            .text_color(rgb(p.muted))
                            .child(format!(
                                "Sift will send a read-only prompt covering {} files (+{added} / −{removed}) to your attached local coding agent to extract the core behavioral hunks, flag out-of-scope edits, and fold mechanical noise. Results are cached for this diff.",
                                file_count
                            )),
                    )
                    .child(
                        column()
                            .p(px(10.))
                            .gap(px(4.))
                            .rounded(px(CONTROL_RADIUS))
                            .bg(rgb(p.subpanel))
                            .border_1()
                            .border_color(rgb(p.border))
                            .child(
                                row()
                                    .justify_between()
                                    .child(
                                        row()
                                            .gap(px(6.))
                                            .child(
                                                div()
                                                    .size(px(7.))
                                                    .rounded_full()
                                                    .bg(rgb(provider_status.1)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(rgb(p.text))
                                                    .child(provider_status.0),
                                            ),
                                    )
                                    .child(
                                        pill_button(
                                            "intent-recheck-providers",
                                            "Recheck",
                                            Some(IconName::RefreshCw),
                                        )
                                        .h(px(22.))
                                        .px(px(8.))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.load_providers(window, cx);
                                        })),
                                    ),
                            )
                            .when_some(provider_status.2, |d, hint| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.muted))
                                        .child(hint),
                                )
                            }),
                    )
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
                            .pt(px(2.))
                            .gap(px(8.))
                            .child(
                                pill_button(
                                    "intent-run-agent",
                                    "Run AI intent analysis",
                                    Some(IconName::Sparkles),
                                )
                                .debug_selector(|| "intent-run-agent".into())
                                .disabled(attached.is_none() || self.intent_state.loading)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.load_review_intent("agent", true, window, cx);
                                })),
                            )
                            .child(
                                pill_button(
                                    "intent-run-heuristic",
                                    "Preview structural grouping",
                                    Some(IconName::Files),
                                )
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

    pub(super) fn intent_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette();
        if self.intent_state.loading && self.intent_state.intent.is_none() {
            return div()
                .flex_1()
                .h_full()
                .child(empty_state(
                    row()
                        .gap(px(8.))
                        .child(loading_spinner())
                        .child("Analyzing review intent…"),
                ))
                .into_any_element();
        }

        let Some(intent) = &self.intent_state.intent else {
            return self.render_intent_prompt(cx);
        };

        let attached = attached_provider(&self.providers).is_some();

        let coverage = &intent.coverage;
        let ratio = intent.coverage_ratio();
        let pct = (ratio * 100.0).round() as usize;
        let badge_color = if intent.source == "agent" {
            p.purple
        } else {
            p.muted
        };

        let mut content = column()
            .w_full()
            .max_w(px(960.))
            .mx_auto()
            .p(px(16.))
            .gap(px(12.))
            .child(
                column()
                    .id("intent-summary-card")
                    .debug_selector(|| "intent-summary-card".into())
                    .p(px(14.))
                    .gap(px(8.))
                    .rounded(px(CONTROL_RADIUS + 2.))
                    .bg(rgb(p.panel))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(
                        row()
                            .justify_between()
                            .gap(px(8.))
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(
                                        Icon::new(IconName::Sparkles)
                                            .size(px(14.))
                                            .text_color(rgb(p.purple)),
                                    )
                                    .child(
                                        div()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(13.))
                                            .text_color(rgb(p.text))
                                            .child("Intent overview"),
                                    )
                                    .child(badge_pill(intent.source_badge(), badge_color)),
                            )
                            .child(
                                row()
                                    .gap(px(6.))
                                    .when(self.intent_state.loading, |d| d.child(loading_spinner()))
                                    .child(
                                        pill_button(
                                            "intent-refresh",
                                            "Re-run AI",
                                            Some(IconName::RefreshCw),
                                        )
                                        .disabled(!attached || self.intent_state.loading)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.load_review_intent("agent", true, window, cx);
                                        })),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(19.))
                            .text_color(rgb(p.text))
                            .child(intent.summary.clone()),
                    )
                    .when_some(intent.note.clone(), |d, note| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .line_height(px(15.))
                                .text_color(rgb(p.muted))
                                .child(note),
                        )
                    })
                    .child(
                        column()
                            .pt(px(4.))
                            .gap(px(4.))
                            .child(
                                row()
                                    .justify_between()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted))
                                    .child(format!(
                                        "Showing {} / {} changed lines ({pct}%) across {} / {} files",
                                        coverage.shown_lines,
                                        coverage.total_lines,
                                        coverage.shown_files,
                                        coverage.total_files,
                                    ))
                                    .child(format!(
                                        "{} folded ({} lines)",
                                        coverage.mechanical_files, coverage.mechanical_lines
                                    )),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(4.))
                                    .rounded_full()
                                    .bg(rgb(p.surface))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(ratio))
                                            .rounded_full()
                                            .bg(rgb(p.blue)),
                                    ),
                            ),
                    ),
            );

        if !intent.outside_intent.is_empty() {
            content = content.child(self.render_outside_intent_card(&intent.outside_intent, cx));
        }

        if intent.chapters.is_empty() {
            content = content.child(
                div()
                    .p(px(16.))
                    .rounded(px(CONTROL_RADIUS + 2.))
                    .bg(rgb(p.panel))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_size(px(12.))
                    .text_color(rgb(p.muted))
                    .child("No intent chapters were generated for this comparison."),
            );
        } else {
            for (index, chapter) in intent.chapters.iter().enumerate() {
                content = content.child(self.render_intent_chapter(index, chapter, cx));
            }
        }

        if !intent.mechanical.is_empty() {
            content = content.child(self.render_mechanical_fold(&intent.mechanical, cx));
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
