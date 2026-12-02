use super::agents::{Composer, PromptKind, ThreadFilter};
use super::*;
use crate::theme::*;
use controls::*;
use gpui_kit::{
    assets::IconName,
    component::{
        Icon, Sizable, Size,
        input::Textarea,
        spinner::Spinner,
        tab::{Tab, TabBar},
        text::TextView,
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

    fn thread_filters(&self, cx: &mut Context<Self>) -> Div {
        let filter = self.agents.filter;
        let choice = |id: &'static str, label: &'static str, value: ThreadFilter| {
            pill_button(id, label, None)
                .h(px(24.))
                .px(px(8.))
                .when(filter == value, selected_surface)
                .aria_selected(filter == value)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.agents.filter = value;
                    cx.notify();
                }))
        };
        row()
            .flex_shrink_0()
            .gap(px(UI_SPACING))
            .p(px(UI_SPACING))
            .border_b_1()
            .border_color(rgb(palette().border))
            .child(choice("threads-all", "All", ThreadFilter::All))
            .child(choice("threads-changes", "Changes", ThreadFilter::Changes))
            .child(choice(
                "threads-archived",
                "Archived",
                ThreadFilter::Archived,
            ))
            .child(div().flex_1())
            .child(
                pill_button("threads-this-file", "This file", None)
                    .h(px(24.))
                    .px(px(8.))
                    .when(self.agents.this_file, selected_surface)
                    .aria_selected(self.agents.this_file)
                    .disabled(self.file.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.agents.this_file = !this.agents.this_file;
                        cx.notify();
                    })),
            )
    }

    fn queued_changes(&self, file: Option<&str>, cx: &mut Context<Self>) -> Option<Div> {
        let review = self.review.as_ref()?;
        let queued: Vec<_> = self
            .state
            .comments
            .iter()
            .filter(|comment| comment.status == "queued")
            .filter(|comment| file.is_none_or(|file| comment.selection.path == file))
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

    fn source_link(
        &self,
        id: String,
        selection: Option<&Selection>,
        digest: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(selection) =
            selection.filter(|selection| selection.scope != SelectionScope::Review)
        else {
            return div()
                .text_color(rgb(palette().muted))
                .child("Entire review")
                .into_any_element();
        };
        let current = selection.scope == SelectionScope::File
            || self
                .patches
                .get(&selection.path)
                .is_some_and(|patch| Some(patch.digest.as_str()) == digest);
        let source = selection.clone();
        let digest = digest.unwrap_or_default().to_owned();
        row()
            .min_w_0()
            .gap(px(UI_SPACING))
            .child(
                div()
                    .id(SharedString::from(id))
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(if current { palette().blue } else { palette().muted }))
                    .when(current, |d| {
                        d.cursor_pointer()
                            .hover(|d| d.underline())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.jump_to_code(source.clone(), digest.clone(), window, cx)
                            }))
                    })
                    .child(selection.label()),
            )
            .when(!current, |d| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .text_color(rgb(palette().muted))
                        .child("· earlier revision"),
                )
            })
            .into_any_element()
    }

    fn conversation(&self, thread: &ReviewThread, open: bool) -> Div {
        let mut body = column().gap(px(UI_SPACING)).min_w_0();
        let turns: Vec<_> = if open {
            thread.turns.iter().collect()
        } else {
            thread.turns.last().into_iter().collect()
        };
        for (index, turn) in turns.into_iter().enumerate() {
            if open && index > 0 {
                body = body.child(
                    div()
                        .pt(px(UI_SPACING))
                        .border_t_1()
                        .border_color(rgb(palette().border))
                        .font_weight(FontWeight::MEDIUM)
                        .child(turn.question.clone()),
                );
            }
            let run = self.agents.runs.get(&turn.id);
            let events = run.map_or(&turn.events, |run| &run.events);
            let running = run.is_some_and(AgentRun::is_active);
            let messages: Vec<_> = events
                .iter()
                .enumerate()
                .filter(|(_, event)| event.kind != "activity")
                .collect();
            if running {
                if let Some(activity) = events.iter().rev().find(|event| event.kind == "activity") {
                    body = body.child(
                        div()
                            .truncate()
                            .text_color(rgb(palette().muted))
                            .child(activity.text.chars().take(160).collect::<String>()),
                    );
                }
            }
            let messages = if open {
                messages
            } else {
                messages.into_iter().rev().take(1).collect()
            };
            for (event_index, event) in messages {
                let error = event.kind == "error";
                if !open {
                    let mut text: String = event.text.chars().take(240).collect();
                    if event.text.chars().count() > 240 {
                        text.push('…');
                    }
                    body = body.child(
                        div()
                            .text_color(rgb(if error { palette().danger } else { palette().text }))
                            .child(text),
                    );
                    continue;
                }
                let id = format!("{}-{event_index}", turn.id);
                body = body.child(
                    column()
                        .min_w_0()
                        .gap(px(2.))
                        .when(error, |d| d.text_color(rgb(palette().danger)))
                        .child(
                            TextView::markdown(
                                SharedString::from(format!("answer-{id}")),
                                event.text.clone(),
                            )
                            .selectable(true),
                        )
                        .when(!error, |d| {
                            d.child(row().justify_end().child(CopyButton::new(
                                format!("copy-answer-{id}"),
                                event.text.clone(),
                                "Copy answer",
                            )))
                        }),
                );
            }
        }
        body
    }

    fn approvals(&self, run: &AgentRun, cx: &mut Context<Self>) -> Vec<Div> {
        run.approvals
            .iter()
            .map(|approval| {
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
                                pill_button(SharedString::from(format!("allow-{allow}")), "Allow once", None)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.respond_to_approval(
                                            allow_run.clone(),
                                            allow.clone(),
                                            true,
                                            window,
                                            cx,
                                        )
                                    })),
                            ),
                    )
            })
            .collect()
    }

    fn reply_box(&self, thread: &ReviewThread, busy: bool, cx: &mut Context<Self>) -> Div {
        column()
            .key_context("SiftThread")
            .gap(px(UI_SPACING))
            .on_action(cx.listener(|this, _: &Submit, window, cx| this.reply_thread(window, cx)))
            .child(
                Textarea::new(&self.agents.reply)
                    .accessibility_id(SharedString::from(format!("reply-{}", thread.id)))
                    .aria_label("Ask a follow-up")
                    .h(px(56.))
                    .disabled(self.submitting),
            )
            .child(
                row().justify_end().child(
                    pill_button(
                        "reply-thread",
                        if busy { "Queue follow-up" } else { "Send" },
                        None,
                    )
                    .disabled(self.submitting || self.loading || self.patch_loading)
                    .on_click(cx.listener(|this, _, window, cx| this.reply_thread(window, cx))),
                ),
            )
    }

    fn thread_card(&self, thread: &ReviewThread, cx: &mut Context<Self>) -> Stateful<Div> {
        let open = self.agents.open_thread.as_deref() == Some(thread.id.as_str());
        let run = self.agents.active_run(&thread.id).cloned();
        let status = run
            .as_ref()
            .map(|run| run.status.as_str())
            .or(thread.turns.last().map(|turn| turn.status.as_str()))
            .unwrap_or("running");
        let active = run.is_some();
        let question = thread.is_question();
        let can_reply = question && !thread.is_archived() && self.thread_is_current(thread);
        let changes = thread.changes();
        let toggle = thread.id.clone();

        card()
            .id(SharedString::from(format!("thread-{}", thread.id)))
            .debug_selector({
                let id = thread.id.clone();
                move || format!("thread-{id}")
            })
            .when(open, |d| d.border_color(rgb(palette().focus)))
            .child(
                column()
                    .id(SharedString::from(format!("thread-header-{}", thread.id)))
                    .gap(px(UI_SPACING))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.toggle_thread(toggle.clone(), window, cx)
                    }))
                    .child(
                        row()
                            .min_w_0()
                            .gap(px(UI_SPACING))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_color(rgb(palette().blue))
                                    .child(if question { "Question" } else { "Agent change" }),
                            )
                            .when(active, |d| d.child(Spinner::new().with_size(Size::Small)))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(rgb(if status == "failed" {
                                        palette().danger
                                    } else {
                                        palette().muted
                                    }))
                                    .child(status_label(status)),
                            )
                            .child(
                                Icon::new(if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .size(px(12.))
                                .text_color(rgb(palette().muted)),
                            ),
                    )
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .child(thread.body.clone()),
                    ),
            )
            .when(changes.is_empty() || !open, |d| {
                d.child(self.source_link(
                    format!("source-{}", thread.id),
                    thread.target.as_ref().map(|t| &t.selection),
                    thread.target.as_ref().and_then(|t| t.digest.as_deref()),
                    cx,
                ))
            })
            .when(open, |d| {
                d.children(changes.iter().map(|change| {
                    column()
                        .gap(px(2.))
                        .child(div().child(change.body.clone()))
                        .child(self.source_link(
                            format!("change-source-{}-{}", thread.id, change.id),
                            Some(&change.selection),
                            Some(&change.digest),
                            cx,
                        ))
                }))
            })
            .child(self.conversation(thread, open))
            .when_some(run.clone(), |d, run| d.children(self.approvals(&run, cx)))
            .when_some(run, |d, run| {
                let stop = run.id.clone();
                d.child(row().justify_end().child(
                    pill_button(SharedString::from(format!("stop-{stop}")), "Stop", None).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.cancel_run(stop.clone(), window, cx)
                        }),
                    ),
                ))
            })
            .when(open && can_reply, |d| {
                d.child(self.reply_box(thread, active, cx))
            })
            .when(open && question, |d| {
                let id = thread.id.clone();
                let archived = thread.is_archived();
                d.child(
                    row().justify_end().child(
                        pill_button(
                            SharedString::from(format!("archive-{id}")),
                            if archived { "Restore" } else { "Archive" },
                            None,
                        )
                        .disabled(active)
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.archive_thread(id.clone(), !archived, window, cx)
                            },
                        )),
                    ),
                )
            })
    }

    pub(super) fn agent_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let filter = self.agents.filter;
        let file = self.agents.this_file.then(|| self.file.clone()).flatten();
        let mut threads: Vec<_> = self
            .state
            .threads
            .iter()
            .filter(|thread| match filter {
                ThreadFilter::Archived => thread.is_archived(),
                ThreadFilter::Changes => !thread.is_archived() && !thread.is_question(),
                ThreadFilter::All => !thread.is_archived(),
            })
            .filter(|thread| {
                file.as_deref()
                    .is_none_or(|file| self.thread_matches_file(thread, file))
            })
            .cloned()
            .collect();
        threads.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        let queued = (filter != ThreadFilter::Archived)
            .then(|| self.queued_changes(file.as_deref(), cx))
            .flatten();
        let empty = threads.is_empty() && queued.is_none();
        let empty_label = match (filter, file.is_some()) {
            (ThreadFilter::Archived, _) => "No archived questions",
            (_, true) => "Nothing about this file yet",
            (ThreadFilter::Changes, false) => "No changes yet",
            (ThreadFilter::All, false) => "No questions or changes yet",
        };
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
                        row()
                            .flex_1()
                            .gap(px(UI_SPACING))
                            .child(div().font_weight(FontWeight::SEMIBOLD).child("Agent"))
                            .child(
                                div()
                                    .text_color(rgb(palette().muted))
                                    .child(self.thread_count(None).to_string()),
                            ),
                    )
                    .child(
                        icon_button("close-agent-panel", "Hide agent panel", IconName::PanelRightClose)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_agent_panel(window, cx)
                            })),
                    ),
            )
            .child(self.thread_filters(cx))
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
                                .child(empty_label),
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
