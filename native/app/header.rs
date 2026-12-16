use super::*;
use super::branch_comparison::branch_comparison;
use super::controls::*;
use super::popover::*;
use super::tooltip::TooltipExt as _;
use super::view::SIDEBAR_WIDTH;
use crate::model::{PullRequest, PullRequestStatus};
use crate::theme::*;
use gpui_kit::{
    assets::IconName,
    base::{Button as BaseButton, Popup},
    component::{
        Icon, Sizable as _, TitleBar,
        input::{Textarea, TextareaState},
        text::{TextView, TextViewStyle},
    },
};
use std::rc::Rc;

const COLLAPSED_HEADER_WIDTH: f32 = 112.;
// Match the spacing between header pills.
pub(super) const PR_DESCRIPTION_GAP: f32 = UI_SPACING;
pub(super) const PR_CARD_GAP: f32 = 2.;
const PR_CARD_PADDING_Y: f32 = 8.;
pub(super) const PR_CARD_LINK_INSET: f32 = 4.;

pub(super) type SavePrDescriptionDone = Box<dyn FnOnce(Result<(), String>, &mut Window, &mut App)>;
pub(super) type SavePrDescription =
    Rc<dyn Fn(String, SavePrDescriptionDone, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub(super) struct PrDescription {
    pub(super) id: SharedString,
    pub(super) pull_request: PullRequest,
    pub(super) on_save: Option<SavePrDescription>,
}

#[derive(Default)]
struct PrDescriptionState {
    open: bool,
    trigger_hovered: bool,
    content_hovered: bool,
    editing: bool,
    saving: bool,
    error: Option<String>,
    editor: Option<Entity<TextareaState>>,
    close_task: Option<Task<()>>,
}

impl PrDescriptionState {
    fn update_hover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_task = None;
        if self.trigger_hovered || self.content_hovered || self.editing || self.saving {
            if !self.open {
                self.open = true;
                cx.notify();
            }
        } else if self.open {
            // Allow the pointer to cross the gap before starting the exit fade.
            self.close_task = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(150))
                    .await;
                let _ = this.update_in(cx, |state, _, cx| {
                    if !state.trigger_hovered
                        && !state.content_hovered
                        && !state.editing
                        && !state.saving
                    {
                        state.open = false;
                        cx.notify();
                    }
                });
            }));
        }
    }

    fn start_editing(&mut self, body: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.open = true;
        self.editing = true;
        self.error = None;
        self.close_task = None;
        let editor = self
            .editor
            .get_or_insert_with(|| {
                cx.new(|cx| {
                    TextareaState::new(window, cx)
                        .placeholder("Add a description…")
                        .auto_grow(5, 14)
                })
            })
            .clone();
        editor.update(cx, |input, cx| {
            input.set_value(body.to_owned(), window, cx);
            let line = body.bytes().filter(|&b| b == b'\n').count() as u32;
            let character = body
                .rsplit('\n')
                .next()
                .unwrap_or("")
                .encode_utf16()
                .count() as u32;
            input.set_cursor_position(
                gpui_kit::component::input::Position::new(line, character),
                window,
                cx,
            );
        });
        cx.notify();
    }

    fn cancel_editing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        self.editing = false;
        self.error = None;
        self.update_hover(window, cx);
        cx.notify();
    }

    fn submit_edit(
        &mut self,
        on_save: &SavePrDescription,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.editing || self.saving {
            return;
        }
        let body = self
            .editor
            .as_ref()
            .map(|editor| editor.read(cx).value().to_string())
            .unwrap_or_default();
        self.saving = true;
        self.error = None;
        cx.notify();
        let weak = cx.entity().downgrade();
        on_save(
            body,
            Box::new(move |result, window, cx| {
                window.defer(cx, move |window, cx| {
                    _ = weak.update(cx, |state, cx| {
                        state.saving = false;
                        match result {
                            Ok(()) => {
                                state.editing = false;
                                state.error = None;
                                state.update_hover(window, cx);
                            }
                            Err(error) => {
                                state.error = Some(error);
                            }
                        }
                        cx.notify();
                    });
                });
            }),
            window,
            cx,
        );
    }
}

impl RenderOnce for PrDescription {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state =
            window.use_keyed_state((ElementId::from(self.id.clone()), "hover"), cx, |_, _| {
                PrDescriptionState::default()
            });
        let (open, editing, saving, error, editor) = {
            let s = state.read(cx);
            (
                s.open,
                s.editing,
                s.saving,
                s.error.clone(),
                s.editor.clone(),
            )
        };
        let motion = PopoverMotion::new(format!("{}-motion", self.id), open, window, cx);
        let pr = self.pull_request;
        let on_save = self.on_save;
        let can_edit = on_save.is_some() && !pr.url.is_empty();

        let popup = Popup::new(
            self.id,
            div()
                .id("pr-title-text")
                .debug_selector(|| "pr-title-text".into())
                .min_w_0()
                .truncate()
                .child(format!("{}  #{}", pr.title, pr.number))
                .on_hover(window.listener_for(&state, |state, hovered, window, cx| {
                    state.trigger_hovered = *hovered;
                    state.update_hover(window, cx);
                })),
        )
        .anchor(Anchor::TopLeft)
        .offset(px(
            (HEADER_PILL_HEIGHT - HEADER_PILL_LINE_HEIGHT) / 2. + PR_DESCRIPTION_GAP
        ));

        if !motion.visible() {
            return popup;
        }

        let submit_action = on_save.clone();
        let save_click = on_save;
        let card = popover_surface()
            .id("pr-description-card")
            .debug_selector(|| "pr-description-content".into())
            .relative()
            // The text-only trigger is inset from the surrounding pill.
            .left(px(-HEADER_PILL_PADDING - 1.))
            .w(px(444.))
            .px(px(HEADER_PILL_PADDING))
            .py(px(PR_CARD_PADDING_Y))
            .gap(px(PR_CARD_GAP))
            .whitespace_normal()
            .when(editing, |d| {
                d.key_context("SiftPopover")
                    .on_action(window.listener_for(
                        &state,
                        |state, _: &ClosePopover, window, cx| state.cancel_editing(window, cx),
                    ))
                    .when_some(submit_action, |d, on_save| {
                        d.on_action(window.listener_for(
                            &state,
                            move |state, _: &Submit, window, cx| {
                                state.submit_edit(&on_save, window, cx)
                            },
                        ))
                    })
            })
            .on_hover(window.listener_for(&state, |state, hovered, window, cx| {
                state.content_hovered = *hovered;
                state.update_hover(window, cx);
            }))
            .child(
                row()
                    .items_start()
                    .gap(px(UI_SPACING))
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .gap(px(PR_CARD_GAP))
                            .child(
                                div()
                                    .debug_selector(|| "pr-card-title".into())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(pr.title.clone()),
                            )
                            .child(
                                pull_request_meta(&pr)
                                    .debug_selector(|| "pr-card-meta".into()),
                            ),
                    )
                    .when(!pr.url.is_empty(), |d| {
                        let url = pr.url.clone();
                        let edit_body = pr.body.clone();
                        d.child(
                            row()
                                .gap(px(PR_CARD_LINK_INSET))
                                .mt(px(PR_CARD_LINK_INSET - PR_CARD_PADDING_Y - 1.))
                                .mr(px(PR_CARD_LINK_INSET - HEADER_PILL_PADDING - 1.))
                                .when(can_edit && !editing, |d| {
                                    d.child(
                                        pill_button("edit-pr-description", "Edit", None)
                                            .debug_selector(|| "edit-pr-description".into())
                                            .h(px(22.))
                                            .px(px(8.))
                                            .rounded(px(POPOVER_RADIUS - PR_CARD_LINK_INSET))
                                            .on_click(window.listener_for(
                                                &state,
                                                move |state, _, window, cx| {
                                                    state.start_editing(&edit_body, window, cx);
                                                },
                                            )),
                                    )
                                })
                                .child(
                                    pill_button("open-pr-browser", "GitHub ↗", None)
                                        .debug_selector(|| "open-pr-browser".into())
                                        .h(px(22.))
                                        .px(px(8.))
                                        .rounded(px(POPOVER_RADIUS - PR_CARD_LINK_INSET))
                                        .on_click(move |_, _, cx| cx.open_url(&url)),
                                ),
                        )
                    }),
            )
            .map(|d| {
                if editing && let Some(editor) = &editor {
                    d.child(
                        column()
                            .id("pr-description-editor-form")
                            .debug_selector(|| "pr-description-editor".into())
                            .pt(px(UI_SPACING))
                            .gap(px(UI_SPACING))
                            .child(
                                Textarea::new(editor)
                                    .small()
                                    .disabled(saving)
                                    .rounded(px(CONTROL_RADIUS))
                                    .bg(rgb(palette().bg))
                                    .border_1()
                                    .border_color(rgb(palette().border))
                                    .text_size(px(12.))
                                    .aria_label("Pull request description"),
                            )
                            .when_some(error, |d, error| {
                                d.child(
                                    div()
                                        .debug_selector(|| "pr-description-error".into())
                                        .text_color(rgb(palette().danger))
                                        .child(error),
                                )
                            })
                            .child(
                                row()
                                    .justify_end()
                                    .gap(px(UI_SPACING))
                                    .child(
                                        pill_button("cancel-pr-description", "Cancel", None)
                                            .debug_selector(|| "cancel-pr-description".into())
                                            .with_shortcut_tooltip(
                                                "Cancel",
                                                &ClosePopover,
                                                "SiftPopover",
                                            )
                                            .disabled(saving)
                                            .on_click(window.listener_for(
                                                &state,
                                                |state, _, window, cx| {
                                                    state.cancel_editing(window, cx);
                                                },
                                            )),
                                    )
                                    .when_some(save_click, |d, on_save| {
                                        d.child(
                                            pill_button(
                                                "save-pr-description",
                                                if saving { "Saving…" } else { "Save" },
                                                None,
                                            )
                                            .debug_selector(|| "save-pr-description".into())
                                            .with_shortcut_tooltip(
                                                "Save",
                                                &Submit,
                                                "SiftPopover",
                                            )
                                            .disabled(saving)
                                            .on_click(window.listener_for(
                                                &state,
                                                move |state, _, window, cx| {
                                                    state.submit_edit(&on_save, window, cx);
                                                },
                                            )),
                                        )
                                    }),
                            ),
                    )
                } else {
                    d.child(
                        div()
                            .id("pull-request-description")
                            .debug_selector(|| "pr-card-description".into())
                            .max_h(px(300.))
                            .overflow_y_scroll()
                            .map(|d| {
                                if pr.body.trim().is_empty() {
                                    d.text_color(rgb(palette().muted))
                                        .child("No description provided.")
                                } else {
                                    let body = pr.body.trim_end().to_owned();
                                    d.child(
                                        TextView::markdown("pr-description-markdown", body).style(
                                            TextViewStyle::default()
                                                .paragraph_gap(rems(PR_CARD_GAP / 16.)),
                                        ),
                                    )
                                }
                            }),
                    )
                }
            });

        popup.content(motion.apply(card))
    }
}

fn pull_request_meta(pr: &PullRequest) -> Div {
    let status = pr.status().map(|status| match status {
        PullRequestStatus::Open => ("Open", palette().success),
        PullRequestStatus::Draft => ("Draft", palette().muted),
        PullRequestStatus::Merged => ("Merged", palette().purple),
        PullRequestStatus::Closed => ("Closed", palette().danger),
    });
    row()
        .gap(px(4.))
        .text_color(rgb(palette().muted))
        .child(format!("#{}", pr.number))
        .when(!pr.author.is_empty(), |d| {
            d.child("·").child(pr.author.clone())
        })
        .when_some(status, |d, (label, color)| {
            d.child("·")
                .child(div().text_color(rgb(color)).child(label))
        })
}

const PR_SKELETON_WIDTH: f32 = 220.;

fn pull_request_skeleton(width: Option<Pixels>) -> impl IntoElement {
    static_pill()
        .id("pr-title-loading")
        .debug_selector(|| "pr-title-loading".into())
        .w(width.unwrap_or(px(PR_SKELETON_WIDTH)))
        .max_w_full()
        .flex_shrink_1()
        .role(accesskit::Role::ProgressIndicator)
        .aria_label("Loading pull request")
        .child(
            div()
                .flex_1()
                .h(px(8.))
                .rounded_full()
                .bg(rgb(palette().selected))
                .with_animation(
                    "pr-title-pulse",
                    Animation::new(std::time::Duration::from_millis(1200))
                        .repeat()
                        .with_easing(pulsating_between(0.45, 1.)),
                    |bar, delta| bar.opacity(delta),
                ),
        )
}

impl Sift {
    fn save_pr_description(
        &mut self,
        key: String,
        repo: String,
        url: String,
        body: String,
        done: Box<dyn FnOnce(Result<(), String>, &mut Window, &mut App)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.backend.is_none() {
            done(
                Err("The local service is unavailable. Restart Sift.".into()),
                window,
                cx,
            );
            return;
        }
        self.rpc(
            "pullRequestAction",
            json!({
                "repo": repo,
                "url": url,
                "action": { "type": "editBody", "body": body },
            }),
            window,
            cx,
            move |this, result, window, cx| match result.and_then(decode::<PullRequest>) {
                Ok(pr) => {
                    this.pull_requests.insert(key.clone(), pr.clone());
                    if let Some(review) = this.review.as_mut().filter(|r| r.key == key) {
                        review.pull_request = Some(pr);
                    }
                    done(Ok(()), window, cx);
                }
                Err(error) => {
                    done(Err(error), window, cx);
                }
            },
        );
    }

    fn sidebar_toggle(&self, cx: &mut Context<Self>) -> BaseButton {
        shortcut_icon_button(
            "toggle-sidebar",
            if self.sidebar_collapsed {
                "Show sidebar"
            } else {
                "Hide sidebar"
            },
            if self.sidebar_collapsed {
                IconName::PanelLeftOpen
            } else {
                IconName::PanelLeftClose
            },
            &ToggleSidebar,
            "Sift",
        )
        .on_click(cx.listener(|this, _, window, cx| this.toggle_sidebar(window, cx)))
    }

    pub(super) fn review_header(
        &self,
        sidebar_openness: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> TitleBar {
        const BRANCH_FIXED_WIDTH: f32 = HEADER_PILL_PADDING * 2. + 2. + PILL_ICON_SIZE + 6.;
        let title_pill_width = self.review.as_ref().map(|review| {
            let pr_title = review
                .pull_request
                .as_ref()
                .map(|pr| format!("{}  #{}", pr.title, pr.number));
            let (label, fixed_width) = match pr_title {
                Some(title) => (title, HEADER_PILL_PADDING * 2. + 2.),
                None if self.pull_request_loading => (String::new(), PR_SKELETON_WIDTH),
                None => (review.branch_label(), BRANCH_FIXED_WIDTH),
            };
            sliding_pill_width("title-pill-width", &label, fixed_width, None, window, cx)
        });
        let pr_status = self
            .review
            .as_ref()
            .and_then(|review| review.pull_request.as_ref())
            .and_then(|pr| self.pr_status_pill(pr, window, cx));
        TitleBar::new()
            .h(px(HEADER_HEIGHT))
            .pl_0()
            .bg(rgb(palette().bg))
            .border_b_1()
            .border_color(rgb(palette().border))
            .child(
                div()
                    .w(px(COLLAPSED_HEADER_WIDTH
                        + (SIDEBAR_WIDTH - COLLAPSED_HEADER_WIDTH)
                            * sidebar_openness))
                    .h_full()
                    .flex_shrink_0()
                    .bg(rgb(palette().panel))
                    .border_r_1()
                    .border_color(rgb(palette().border))
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr(px(UI_SPACING))
                    .child(self.sidebar_toggle(cx)),
            )
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pl(px(UI_SPACING))
                    .pr(px(UI_SPACING))
                    .gap(px(UI_SPACING))
                    .when_some(self.review.as_ref(), |d, review| {
                        d.child(
                            static_pill()
                                .max_w(px(200.))
                                .flex_shrink_0()
                                .child(
                                    Icon::new(IconName::Folder)
                                        .size(px(PILL_ICON_SIZE))
                                        .flex_shrink_0()
                                        .text_color(rgb(palette().muted)),
                                )
                                .child(div().min_w_0().truncate().child(review.name.clone())),
                        )
                        .child(
                            div()
                                .id("pull-request-title")
                                .flex_shrink_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .map(|d| {
                                    let width = title_pill_width.flatten();
                                    if let Some(pr) = &review.pull_request {
                                        d.child(
                                            interactive_pill()
                                                .id("pr-title-pill")
                                                .debug_selector(|| "pr-title-pill".into())
                                                .max_w_full()
                                                .when_some(width, |d, w| d.w(w))
                                                .child(
                                                    div().min_w_0().child(PrDescription {
                                                        id: format!(
                                                            "pr-description-{}-{}",
                                                            review.request.repo, pr.number
                                                        )
                                                        .into(),
                                                        pull_request: pr.clone(),
                                                        on_save: (!pr.url.is_empty()).then(|| {
                                                            let owner = cx.entity().downgrade();
                                                            let key = review.key.clone();
                                                            let repo = review.request.repo.clone();
                                                            let url = pr.url.clone();
                                                            let save: SavePrDescription = Rc::new(
                                                                move |body: String,
                                                                      done: SavePrDescriptionDone,
                                                                      window: &mut Window,
                                                                      cx: &mut App| {
                                                                    _ = owner.update(cx, |this, cx| {
                                                                        this.save_pr_description(
                                                                            key.clone(),
                                                                            repo.clone(),
                                                                            url.clone(),
                                                                            body,
                                                                            done,
                                                                            window,
                                                                            cx,
                                                                        );
                                                                    });
                                                                },
                                                            );
                                                            save
                                                        }),
                                                    }),
                                                ),
                                        )
                                    } else if self.pull_request_loading {
                                        d.child(pull_request_skeleton(width))
                                    } else {
                                        d.child(
                                            static_pill()
                                                .id("branch-pill")
                                                .debug_selector(|| "branch-pill".into())
                                                .max_w_full()
                                                .when_some(width, |d, w| d.w(w))
                                                .child(
                                                    Icon::new(IconName::GitBranch)
                                                        .size(px(PILL_ICON_SIZE))
                                                        .flex_shrink_0()
                                                        .text_color(rgb(palette().muted)),
                                                )
                                                .child(
                                                    div()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(review.branch_label()),
                                                ),
                                        )
                                    }
                                }),
                        )
                        .children(pr_status)
                        .child(self.commit_picker_pill(review, window, cx))
                        .child(div().flex_1().min_w_0())
                        .child(
                            icon_actions()
                                .id("review-header-actions")
                                .debug_selector(|| "review-header-actions".into())
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(|_, _, cx| cx.stop_propagation())
                                .child(
                                    shortcut_icon_pill_button(
                                        "refresh",
                                        "Refresh",
                                        IconName::RefreshCw,
                                        &Refresh,
                                        "Sift",
                                    )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.refresh(window, cx)
                                        })),
                                )
                                .child(
                                    icon_pill_button("fetch", "Fetch", IconName::CloudDownload)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.fetch(window, cx)
                                        })),
                                ),
                        )
                    }),
            )
    }

    pub(super) fn diff_view_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let split = self.diff.read(cx).is_split(cx);
        let wrap = self.diff.read(cx).wraps_lines();
        let single_file = self.diff.read(cx).is_single_file();

        row()
            .id("diff-view-header")
            .debug_selector(|| "diff-view-header".into())
            .bg(rgb(palette().subpanel))
            .flex_shrink_0()
            .p(px(UI_SPACING))
            .gap(px(UI_SPACING))
            .border_b_1()
            .border_color(rgb(palette().border))
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .gap(px(UI_SPACING))
                    .line_height(px(16.))
                    .when_some(self.review.as_ref(), |d, review| {
                        let (base, head) = review.comparison_refs();
                        let (added, removed) = self.file_list.read(cx).counts();
                        d.child(branch_comparison(base, head, cx)).child(
                            row()
                                .debug_selector(|| "diff-line-counts".into())
                                .flex_shrink_0()
                                .text_size(px(12.))
                                .line_height(px(14.))
                                .child(
                                    div()
                                        .text_color(rgb(palette().muted))
                                        .child(format!("{} files", review.files.len())),
                                )
                                .child(div().text_color(rgb(palette().success)).child(format!("+{added}")))
                                .child(div().text_color(rgb(palette().danger)).child(format!("−{removed}"))),
                        )
                    }),
            )
            .child(
                icon_pill_button(
                    "file-view-mode",
                    if single_file {
                        "Show all files"
                    } else {
                        "Show one file at a time"
                    },
                    if single_file {
                        IconName::Files
                    } else {
                        IconName::File
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.diff.update(cx, |diff, cx| diff.toggle_single_file(cx));
                    cx.notify();
                })),
            )
            .child(
                icon_pill_button(
                    "diff-mode",
                    if split {
                        "Switch to unified diff"
                    } else {
                        "Switch to split diff"
                    },
                    if split {
                        IconName::Rows2
                    } else {
                        IconName::Columns2
                    },
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.diff.update(cx, |diff, cx| diff.toggle_mode(cx));
                    cx.notify();
                })),
            )
            .child(
                icon_pill_button(
                    "wrap",
                    if wrap {
                        "Disable line wrapping"
                    } else {
                        "Enable line wrapping"
                    },
                    IconName::TextWrap,
                )
                .selected(wrap)
                .aria_toggled(if wrap {
                    accesskit::Toggled::True
                } else {
                    accesskit::Toggled::False
                })
                .when(wrap, selected_surface)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.diff.update(cx, |diff, cx| diff.toggle_wrap(cx));
                    cx.notify();
                })),
            )
            .into_any_element()
    }
}
