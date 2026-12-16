use super::controls::*;
use super::popover::*;
use super::*;
use crate::model::{PullRequest, PullRequestStatus};
use crate::theme::*;
use gpui_kit::{
    assets::IconName,
    base::{Button as BaseButton, Popover},
    component::Icon,
};
use serde::Deserialize;

const PR_MENU_WIDTH: f32 = 300.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum MergeMethod {
    Squash,
    Merge,
    Rebase,
}

impl MergeMethod {
    fn key(self) -> &'static str {
        match self {
            Self::Squash => "squash",
            Self::Merge => "merge",
            Self::Rebase => "rebase",
        }
    }

    fn action_label(self, pr: &PullRequest) -> String {
        let verb = match self {
            Self::Squash => "Squash and merge",
            Self::Merge => "Merge",
            Self::Rebase => "Rebase and merge",
        };
        format!("{verb} #{} into {}", pr.number, pr.base_ref_name)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BranchStatus {
    pub(super) local: bool,
    pub(super) local_checked_out: bool,
    pub(super) remote: bool,
}

#[derive(Default)]
pub(super) struct PrActions {
    pub(super) open: bool,
    pub(super) url: String,
    pub(super) methods: Option<Result<Vec<MergeMethod>, String>>,
    pub(super) branch_status: Option<Result<BranchStatus, String>>,
    pub(super) busy: bool,
}

impl Sift {
    fn open_pr_actions(
        &mut self,
        url: String,
        branch: String,
        status: PullRequestStatus,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = &self.review else { return };
        let repo = review.request.repo.clone();
        let actions = &mut self.pr_actions;
        actions.open = true;
        if actions.url != url {
            actions.url = url.clone();
            actions.methods = None;
            actions.branch_status = None;
        }
        if status == PullRequestStatus::Merged {
            if actions.branch_status.as_ref().is_some_and(Result::is_ok) {
                cx.notify();
                return;
            }
            actions.branch_status = None;
            self.rpc_quiet(
                "pullRequestBranchStatus",
                json!({ "repo": repo, "url": url, "branch": branch }),
                window,
                cx,
                move |this, result, _, cx| {
                    if this.pr_actions.url != url {
                        return;
                    }
                    this.pr_actions.branch_status =
                        Some(result.and_then(decode::<BranchStatus>));
                    cx.notify();
                },
            );
            return;
        }
        if actions.methods.as_ref().is_some_and(Result::is_ok) {
            cx.notify();
            return;
        }
        actions.methods = None;
        self.rpc_quiet(
            "mergeMethods",
            json!({ "repo": repo, "url": url }),
            window,
            cx,
            move |this, result, _, cx| {
                if this.pr_actions.url != url {
                    return;
                }
                this.pr_actions.methods = Some(result.and_then(decode::<Vec<MergeMethod>>));
                cx.notify();
            },
        );
    }

    fn close_pr_actions(&mut self, cx: &mut Context<Self>) {
        if self.pr_actions.open {
            self.pr_actions.open = false;
            cx.notify();
        }
    }

    fn run_pr_action(&mut self, action: Value, window: &Window, cx: &mut Context<Self>) {
        let Some(review) = &self.review else { return };
        if self.pr_actions.busy {
            return;
        }
        let key = review.key.clone();
        let repo = review.request.repo.clone();
        let url = self.pr_actions.url.clone();
        self.pr_actions.busy = true;
        cx.notify();
        self.rpc(
            "pullRequestAction",
            json!({ "repo": repo, "url": url, "action": action }),
            window,
            cx,
            move |this, result, _, cx| {
                this.pr_actions.busy = false;
                this.pr_actions.open = false;
                if let Some(value) = this.result(result) {
                    match decode::<PullRequest>(value) {
                        Ok(pr) => {
                            this.pr_actions.branch_status = None;
                            this.pull_requests.insert(key.clone(), pr.clone());
                            if let Some(review) = this.review.as_mut().filter(|r| r.key == key) {
                                review.pull_request = Some(pr);
                            }
                        }
                        Err(error) => this.error = Some(error),
                    }
                }
                cx.notify();
            },
        );
    }

    fn delete_pr_branch(
        &mut self,
        branch: String,
        target: &'static str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = &self.review else { return };
        if self.pr_actions.busy {
            return;
        }
        let repo = review.request.repo.clone();
        let url = self.pr_actions.url.clone();
        self.pr_actions.busy = true;
        cx.notify();
        self.rpc(
            "deletePullRequestBranch",
            json!({ "repo": repo, "url": url, "branch": branch, "target": target }),
            window,
            cx,
            move |this, result, _, cx| {
                this.pr_actions.busy = false;
                this.pr_actions.open = false;
                if let Some(value) = this.result(result) {
                    match decode::<BranchStatus>(value) {
                        Ok(status) => {
                            if this.pr_actions.url == url {
                                this.pr_actions.branch_status = Some(Ok(status));
                            }
                        }
                        Err(error) => this.error = Some(error),
                    }
                }
                cx.notify();
            },
        );
    }

    pub(super) fn pr_status_pill(
        &self,
        pr: &PullRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let status = pr.status()?;
        let (label, icon, color) = match status {
            PullRequestStatus::Open => ("Open", IconName::GitPullRequest, palette().success),
            PullRequestStatus::Draft => ("Draft", IconName::GitPullRequestDraft, palette().muted),
            PullRequestStatus::Merged => ("Merged", IconName::GitMerge, palette().purple),
            PullRequestStatus::Closed => ("Closed", IconName::GitPullRequestClosed, palette().danger),
        };
        let status_icon = Icon::new(icon)
            .size(px(PILL_ICON_SIZE))
            .flex_shrink_0()
            .text_color(rgb(color));
        if pr.url.is_empty()
            || status == PullRequestStatus::Closed
            || (status == PullRequestStatus::Merged && pr.head_ref_name.is_empty())
        {
            return Some(
                static_pill()
                    .flex_shrink_0()
                    .debug_selector(|| "pr-status-pill".into())
                    .child(status_icon)
                    .child(label)
                    .into_any_element(),
            );
        }

        let open = self.pr_actions.open && self.pr_actions.url == pr.url;
        let trigger = pill_surface(BaseButton::new("pr-actions-trigger"))
            .debug_selector(|| "pr-status-pill".into())
            .flex_shrink_0()
            .styles(|styles| {
                styles.selected(|d| {
                    d.bg(rgb(palette().hover))
                        .border_color(rgb(palette().selected_border))
                })
            })
            .focus_visible(|d| d.border_color(rgb(palette().focus)))
            .selected(open)
            .aria_expanded(open)
            .accessibility_label(format!("Pull request actions: {label}"))
            .child(status_icon)
            .child(label)
            .child(
                Icon::new(IconName::ChevronDown)
                    .size(px(PILL_ICON_SIZE))
                    .flex_shrink_0()
                    .text_color(rgb(palette().muted)),
            );

        let popover = AnimatedPopover::new("pr-actions", open, window, cx);
        let menu = popover
            .visible()
            .then(|| self.pr_actions_menu(pr, status, cx));
        let this = cx.entity().downgrade();
        let url = pr.url.clone();
        let branch = pr.head_ref_name.clone();
        let picker = Popover::new("pr-actions")
            .flex_shrink_0()
            .on_open_change(move |open, window, cx| {
                let open = *open;
                let url = url.clone();
                let branch = branch.clone();
                _ = this.update(cx, |this, cx| {
                    if open && !this.pr_actions.open {
                        this.open_pr_actions(url, branch, status, window, cx);
                    } else {
                        this.close_pr_actions(cx);
                    }
                });
            })
            .trigger(trigger);
        Some(popover.render(picker, menu))
    }

    fn pr_actions_menu(
        &self,
        pr: &PullRequest,
        status: PullRequestStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actions = &self.pr_actions;
        let busy = actions.busy;
        let surface = popover_surface()
            .id("pr-actions-menu")
            .debug_selector(|| "pr-actions-menu".into())
            .w(px(PR_MENU_WIDTH))
            .p(px(UI_SPACING))
            .gap(px(2.))
            .text_size(px(12.))
            .text_color(rgb(palette().text));

        if status == PullRequestStatus::Merged {
            let branch = pr.head_ref_name.clone();
            let delete_button =
                |id: &'static str, label: &'static str, target: &'static str, enabled: bool| {
                    let branch = branch.clone();
                    menu_item(id, IconName::Trash, label)
                        .disabled(busy || !enabled)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_pr_branch(branch.clone(), target, window, cx)
                        }))
                };
            return surface
                .map(|d| match &actions.branch_status {
                    None => d
                        .child(delete_button(
                            "pr-delete-local-branch",
                            "Delete local branch",
                            "local",
                            false,
                        ))
                        .child(delete_button(
                            "pr-delete-remote-branch",
                            "Delete remote branch",
                            "remote",
                            false,
                        ))
                        .child(delete_button(
                            "pr-delete-both-branches",
                            "Delete local and remote",
                            "both",
                            false,
                        )),
                    Some(Err(_)) => d.child(menu_note("Couldn't check branch status")),
                    Some(Ok(status)) if !status.local && !status.remote => {
                        d.child(menu_note("Branch already deleted"))
                    }
                    Some(Ok(status)) => {
                        let can_delete_local = status.local && !status.local_checked_out;
                        let local_label = if status.local_checked_out {
                            "Delete local branch (checked out)"
                        } else {
                            "Delete local branch"
                        };
                        d.child(delete_button(
                            "pr-delete-local-branch",
                            local_label,
                            "local",
                            can_delete_local,
                        ))
                        .child(delete_button(
                            "pr-delete-remote-branch",
                            "Delete remote branch",
                            "remote",
                            status.remote,
                        ))
                        .child(delete_button(
                            "pr-delete-both-branches",
                            "Delete local and remote",
                            "both",
                            can_delete_local && status.remote,
                        ))
                    }
                })
                .into_any_element();
        }

        let (draft_label, draft_icon, draft_action) = if status == PullRequestStatus::Draft {
            ("Ready for review", IconName::GitPullRequest, "ready")
        } else {
            ("Convert to draft", IconName::GitPullRequestDraft, "draft")
        };
        surface
            .child(
                menu_item("pr-draft-toggle", draft_icon, draft_label)
                    .disabled(busy)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run_pr_action(json!({ "type": draft_action }), window, cx)
                    })),
            )
            .child(
                div()
                    .h(px(1.))
                    .my(px(3.))
                    .flex_shrink_0()
                    .bg(rgb(palette().border)),
            )
            .map(|d| match &actions.methods {
                None => d.child(
                    menu_item(
                        "pr-merge-squash",
                        IconName::GitMerge,
                        MergeMethod::Squash.action_label(pr),
                    )
                    .disabled(true),
                ),
                Some(Err(_)) => d.child(menu_note("Couldn't load merge options")),
                Some(Ok(methods)) if methods.is_empty() => {
                    d.child(menu_note("This repository allows no merge methods"))
                }
                Some(Ok(methods)) => d.children(methods.iter().map(|&method| {
                    menu_item(
                        SharedString::from(format!("pr-merge-{}", method.key())),
                        IconName::GitMerge,
                        method.action_label(pr),
                    )
                    .disabled(busy || status == PullRequestStatus::Draft)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.run_pr_action(
                            json!({ "type": "merge", "method": method.key() }),
                            window,
                            cx,
                        )
                    }))
                })),
            })
            .into_any_element()
    }
}

fn menu_item(
    id: impl Into<SharedString>,
    icon: IconName,
    label: impl Into<SharedString>,
) -> BaseButton {
    let id = id.into();
    let label = label.into();
    let selector = id.clone();
    choice_button(id, false)
        .debug_selector(move || selector.to_string())
        .h(px(CONTROL_HEIGHT))
        .accessibility_label(label.clone())
        .child(
            Icon::new(icon)
                .size(px(14.))
                .flex_shrink_0()
                .text_color(rgb(palette().muted)),
        )
        .child(div().flex_1().min_w_0().truncate().child(label))
}

fn menu_note(text: &'static str) -> Div {
    div()
        .px(px(CONTROL_PADDING))
        .py(px(UI_SPACING))
        .text_color(rgb(palette().muted))
        .child(text)
}
