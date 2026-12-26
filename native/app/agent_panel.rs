use super::agents::{Composer, PromptKind};
use super::*;
use crate::theme::*;
use controls::*;
use gpui_kit::{
    assets::IconName,
    component::{
        Sizable, Size,
        input::Textarea,
        spinner::Spinner,
        tab::{Tab, TabBar},
    },
};

pub(super) const AGENT_PANEL_WIDTH: f32 = 320.;

fn section_label(label: impl Into<SharedString>) -> Div {
    div()
        .px(px(UI_SPACING))
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(palette().muted))
        .child(label.into())
}

fn card() -> Div {
    column()
        .gap(px(UI_SPACING))
        .p(px(UI_SPACING * 2.))
        .rounded(px(CONTROL_RADIUS))
        .bg(rgb(palette().panel))
        .border_1()
        .border_color(rgb(palette().border))
        .text_size(px(12.))
}

fn status_label(status: &str) -> &'static str {
    match status {
        "running" => "Working…",
        "completed" => "Done",
        "cancelled" => "Stopped",
        "interrupted" => "Interrupted",
        _ => "Failed",
    }
}

impl Sift {
    fn provider_choice(&self, cx: &mut Context<Self>) -> Div {
        row()
            .flex_wrap()
            .gap(px(UI_SPACING))
            .children(self.agents.providers.iter().map(|provider| {
                let id = provider.id.clone();
                let selected = self.agents.provider == id;
                pill_button(
                    SharedString::from(format!("provider-{id}")),
                    provider.display_label().to_string(),
                    None,
                )
                .h(px(24.))
                .px(px(8.))
                .when(selected, selected_surface)
                .aria_selected(selected)
                .disabled(!provider.available || self.submitting)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.agents.provider = id.clone();
                    cx.notify();
                }))
            }))
    }

    pub(super) fn render_composer(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(composer) = self.agents.composer.clone() else {
            return div().into_any_element();
        };
        self.composer_content(&composer, cx).into_any_element()
    }

    fn composer_content(&self, composer: &Composer, cx: &mut Context<Self>) -> Div {
        let review_scope = composer.is_review();
        let busy = self.submitting || self.loading || self.patch_loading;
        let kind = self.prompt_kind();

        column()
            .debug_selector(|| "agent-composer".into())
            .key_context("SiftComposer")
            .on_action(cx.listener(|this, _: &Submit, window, cx| {
                this.submit_prompt(this.prompt_kind(), window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &PromptAsk, _, cx| this.set_prompt_kind(PromptKind::Ask, cx)),
            )
            .on_action(cx.listener(|this, _: &PromptChange, _, cx| {
                this.set_prompt_kind(PromptKind::Change, cx)
            }))
            .on_action(cx.listener(|this, _: &TogglePromptMode, _, cx| {
                this.set_prompt_kind(
                    match this.prompt_kind() {
                        PromptKind::Ask => PromptKind::Change,
                        PromptKind::Change => PromptKind::Ask,
                    },
                    cx,
                )
            }))
            .on_action(
                cx.listener(|this, _: &ClosePopover, window, cx| this.close_composer(window, cx)),
            )
            .gap(px(UI_SPACING))
            .p(px(UI_SPACING * 2.))
            .when(!review_scope, |d| {
                d.bg(rgb(palette().subpanel)).border_l_2().border_color(rgb(palette().blue))
            })
            .child(
                row()
                    .min_w_0()
                    .text_size(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(palette().muted))
                            .child(composer.selection.label()),
                    )
                    .when(!review_scope, |d| {
                        d.child(
                            icon_button("close-composer", "Close", IconName::Close).on_click(
                                cx.listener(|this, _, window, cx| this.close_composer(window, cx)),
                            ),
                        )
                    }),
            )
            .child(
                Textarea::new(&self.agents.prompt)
                    .accessibility_id("agent-prompt")
                    .aria_label("Agent prompt")
                    .h(px(76.))
                    .disabled(self.submitting),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap(px(UI_SPACING))
                    .when(!review_scope, |d| d.child(self.prompt_tabs(kind, cx)))
                    .when(kind == PromptKind::Ask, |d| {
                        d.child(self.provider_choice(cx))
                    })
                    .child(div().flex_1())
                    .child(
                        pill_button(
                            "submit-prompt",
                            match (kind, self.submitting) {
                                (PromptKind::Ask, true) => "Asking…",
                                (PromptKind::Ask, false) => "Ask",
                                (PromptKind::Change, true) => "Queueing…",
                                (PromptKind::Change, false) => "Queue change",
                            },
                            None,
                        )
                        .disabled(busy || (kind == PromptKind::Ask && !self.agents.available()))
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.submit_prompt(kind, window, cx),
                        )),
                    ),
            )
    }

    fn prompt_tabs(&self, kind: PromptKind, cx: &mut Context<Self>) -> TabBar {
        TabBar::new("prompt-tabs")
            .segmented()
            .small()
            .selected_index(usize::from(kind == PromptKind::Change))
            .child(
                Tab::new()
                    .label("Ask")
                    .aria_label("Ask, Command 1")
                    .disabled(self.submitting),
            )
            .child(
                Tab::new()
                    .label("Change")
                    .aria_label("Change, Command 2")
                    .disabled(self.submitting),
            )
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                this.set_prompt_kind(
                    if *index == 0 {
                        PromptKind::Ask
                    } else {
                        PromptKind::Change
                    },
                    cx,
                )
            }))
    }

    fn queued_changes(&self, cx: &mut Context<Self>) -> Option<Div> {
        let review = self.review.as_ref()?;
        let queued: Vec<_> = self
            .state
            .comments
            .iter()
            .filter(|comment| comment.status == "queued")
            .cloned()
            .collect();
        if queued.is_empty() {
            return None;
        }
        let applying = self.agents.applying_in(&review.request.repo);
        let busy = self.submitting || self.loading || self.patch_loading || applying;
        let count = queued.len();

        Some(
            column()
                .gap(px(UI_SPACING))
                .child(section_label("Queued changes"))
                .children(queued.into_iter().map(|comment| {
                    let id = comment.id.clone();
                    card()
                        .child(
                            row()
                                .min_w_0()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_color(rgb(palette().muted))
                                        .child(comment.selection.label()),
                                )
                                .child(
                                    icon_button(
                                        SharedString::from(format!("remove-change-{id}")),
                                        "Remove change",
                                        IconName::Close,
                                    )
                                    .disabled(busy)
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.update_review_state(
                                                "deleteComment",
                                                json!({ "id": id }),
                                                window,
                                                cx,
                                            )
                                        },
                                    )),
                                ),
                        )
                        .child(div().child(comment.body))
                }))
                .child(
                    pill_button(
                        "send-changes",
                        if count == 1 {
                            format!("Send change to {}", self.agents.provider_label())
                        } else {
                            format!(
                                "Send {count} changes to {}",
                                self.agents.provider_label()
                            )
                        },
                        None,
                    )
                    .disabled(busy || !self.agents.available())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.apply_queued_changes(window, cx)),
                    ),
                ),
        )
    }

    fn thread_card(&self, thread: &ReviewThread, cx: &mut Context<Self>) -> Stateful<Div> {
        let run = self.agents.active_run(&thread.id).cloned();
        let turn = thread.turns.last();
        let status = run
            .as_ref()
            .map(|run| run.status.as_str())
            .or(turn.map(|turn| turn.status.as_str()))
            .unwrap_or("running");
        let events = run
            .as_ref()
            .map(|run| run.events.clone())
            .or(turn.map(|turn| turn.events.clone()))
            .unwrap_or_default();
        let reply = events
            .iter()
            .rev()
            .find(|event| event.kind != "activity")
            .map(|event| (event.kind == "error", event.text.clone()));
        let activity = events
            .iter()
            .rev()
            .find(|event| event.kind == "activity")
            .map(|event| event.text.clone());
        let active = run.is_some();

        card()
            .id(SharedString::from(format!("thread-{}", thread.id)))
            .debug_selector({
                let id = thread.id.clone();
                move || format!("thread-{id}")
            })
            .child(
                row()
                    .min_w_0()
                    .child(div().flex_shrink_0().text_color(rgb(palette().blue)).child(
                        if thread.is_question() {
                            "Question"
                        } else {
                            "Agent change"
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(palette().muted))
                            .child(
                                thread
                                    .selection
                                    .as_ref()
                                    .map(Selection::label)
                                    .unwrap_or_else(|| "Entire review".into()),
                            ),
                    )
                    .child(
                        row()
                            .flex_shrink_0()
                            .gap(px(UI_SPACING))
                            .text_color(rgb(palette().muted))
                            .when(active, |d| d.child(Spinner::new().with_size(Size::Small)))
                            .child(status_label(status)),
                    ),
            )
            .child(div().child(thread.body.clone()))
            .when_some(reply, |d, (error, text)| {
                d.child(
                    div()
                        .text_color(rgb(if error { palette().danger } else { palette().text }))
                        .child(text),
                )
            })
            .when(active, |d| {
                d.when_some(activity, |d, activity| {
                    d.child(div().truncate().text_color(rgb(palette().muted)).child(activity))
                })
            })
            .when_some(run, |d, run| {
                let stop = run.id.clone();
                d.children(run.approvals.iter().map(|approval| {
                    let (allow_run, deny_run) = (run.id.clone(), run.id.clone());
                    let (allow, deny) = (approval.id.clone(), approval.id.clone());
                    column()
                        .gap(px(UI_SPACING))
                        .p(px(UI_SPACING * 2.))
                        .rounded(px(CONTROL_RADIUS))
                        .bg(rgb(palette().surface))
                        .border_1()
                        .border_color(rgb(palette().warning))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(approval.title.clone()),
                        )
                        .child(
                            div()
                                .font_family("Menlo")
                                .text_size(px(11.))
                                .text_color(rgb(palette().muted))
                                .child(approval.detail.clone()),
                        )
                        .child(
                            row()
                                .justify_end()
                                .gap(px(UI_SPACING))
                                .child(
                                    pill_button(SharedString::from(format!("deny-{deny}")), "Deny", None)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.respond_to_approval(
                                                deny_run.clone(),
                                                deny.clone(),
                                                false,
                                                window,
                                                cx,
                                            )
                                        })),
                                )
                                .child(
                                    pill_button(
                                        SharedString::from(format!("allow-{allow}")),
                                        "Allow once",
                                        None,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.respond_to_approval(
                                                allow_run.clone(),
                                                allow.clone(),
                                                true,
                                                window,
                                                cx,
                                            )
                                        },
                                    )),
                                ),
                        )
                }))
                .child(row().justify_end().child(
                    pill_button(SharedString::from(format!("stop-{stop}")), "Stop", None).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.cancel_run(stop.clone(), window, cx)
                        }),
                    ),
                ))
            })
    }

    pub(super) fn agent_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut threads: Vec<_> = self
            .state
            .threads
            .iter()
            .filter(|thread| !thread.is_archived())
            .cloned()
            .collect();
        threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let queued = self.queued_changes(cx);
        let empty = threads.is_empty() && queued.is_none();
        let review_composer = self
            .agents
            .composer
            .as_ref()
            .is_some_and(Composer::is_review);
        let unavailable = !self.agents.providers.is_empty()
            && !self
                .agents
                .providers
                .iter()
                .any(|provider| provider.available);

        column()
            .id("agent-panel")
            .debug_selector(|| "agent-panel".into())
            .w(px(AGENT_PANEL_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(palette().subpanel))
            .border_l_1()
            .border_color(rgb(palette().border))
            .child(
                file_header_row()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Agent"),
                    )
                    .child(
                        icon_button("close-agent-panel", "Hide agent panel", IconName::PanelRightClose)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_agent_panel(window, cx)
                            })),
                    ),
            )
            .child(
                column()
                    .id("agent-panel-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(UI_SPACING))
                    .gap(px(UI_SPACING * 2.))
                    .when(unavailable, |d| {
                        d.child(
                            div()
                                .p(px(UI_SPACING))
                                .text_size(px(12.))
                                .text_color(rgb(palette().muted))
                                .child(self.agents.unavailable_message()),
                        )
                    })
                    .when(empty && !unavailable, |d| {
                        d.child(
                            div()
                                .p(px(UI_SPACING))
                                .text_size(px(12.))
                                .text_color(rgb(palette().muted))
                                .child("No questions or changes yet"),
                        )
                    })
                    .children(queued)
                    .when(!threads.is_empty(), |d| {
                        d.child(
                            column()
                                .gap(px(UI_SPACING))
                                .child(section_label("Conversations"))
                                .children(threads.iter().map(|thread| self.thread_card(thread, cx))),
                        )
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(palette().border))
                    .when(review_composer, |d| d.child(self.render_composer(window, cx)))
                    .when(!review_composer, |d| {
                        d.p(px(UI_SPACING)).child(
                            pill_button("ask-about-review", "Ask about this review…", None)
                                .w_full()
                                .justify_start()
                                .text_color(rgb(palette().muted))
                                .disabled(self.loading)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.ask_about_review(window, cx)
                                })),
                        )
                    }),
            )
            .into_any_element()
    }
}
