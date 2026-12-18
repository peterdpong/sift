use super::controls::*;
use super::popover::*;
use super::*;
use crate::model::{PullRequest, PullRequestStatus};
use crate::theme::*;
use gpui_kit::{
    assets::IconName,
    base::Popover,
    component::Icon,
};
use serde::Deserialize;

const PR_MENU_WIDTH: f32 = 220.;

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

    fn label(self) -> &'static str {
        match self {
            Self::Squash => "Squash and merge",
            Self::Merge => "Create a merge commit",
            Self::Rebase => "Rebase and merge",
        }
    }

    fn confirm_label(self) -> &'static str {
        match self {
            Self::Squash => "Squash and merge",
            Self::Merge => "Merge",
            Self::Rebase => "Rebase and merge",
        }
    }
}

#[derive(Default)]
pub(super) struct PrActions {
    pub(super) open: bool,
    pub(super) url: String,
    pub(super) methods: Option<Result<Vec<MergeMethod>, String>>,
    pub(super) confirm: Option<MergeMethod>,
    busy: bool,
}

pub(super) fn pr_status_style(status: PullRequestStatus) -> (&'static str, IconName, u32) {
    let p = palette();
    match status {
        PullRequestStatus::Open => ("Open", IconName::GitPullRequest, p.success),
        PullRequestStatus::Draft => ("Draft", IconName::GitPullRequestDraft, p.muted),
        PullRequestStatus::Merged => ("Merged", IconName::GitMerge, p.purple),
        PullRequestStatus::Closed => ("Closed", IconName::GitPullRequestClosed, p.danger),
    }
}

pub(super) fn pr_draft_toggle(is_draft: bool) -> (&'static str, IconName, &'static str) {
    if is_draft {
        ("Ready for review", IconName::GitPullRequest, "ready")
    } else {
        ("Convert to draft", IconName::GitPullRequestDraft, "draft")
    }
}

impl Sift {
    pub(super) fn apply_updated_pull_request(
        &mut self,
        repo: &str,
        key: Option<&str>,
        updated: PullRequest,
    ) {
        if let Some(queue) = self.queue.pull_requests.get_mut(repo)
            && let Some(item) = queue
                .items
                .iter_mut()
                .find(|item| item.number == updated.number)
        {
            item.is_draft = updated.is_draft;
            item.state = updated.state.clone();
        }
        if let Some(key) = key {
            self.pull_requests.insert(key.to_owned(), updated.clone());
            if let Some(review) = self.review.as_mut().filter(|r| r.key == key) {
                review.pull_request = Some(updated);
            }
        } else if let Some(review) = self.review.as_mut()
            && review
                .pull_request
                .as_ref()
                .is_some_and(|pr| pr.number == updated.number && pr.url == updated.url)
        {
            self.pull_requests
                .insert(review.key.clone(), updated.clone());
            review.pull_request = Some(updated);
        }
    }

    fn open_pr_actions(&mut self, url: String, window: &Window, cx: &mut Context<Self>) {
        let Some(review) = &self.review else { return };
        let repo = review.request.repo.clone();
        let actions = &mut self.pr_actions;
        actions.open = true;
        actions.confirm = None;
        if actions.url != url {
            actions.url = url.clone();
            actions.methods = None;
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
                let methods = result.and_then(decode::<Vec<MergeMethod>>);
                if let Err(error) = &methods {
                    this.show_error(error.clone(), cx);
                }
                this.pr_actions.methods = Some(methods);
                cx.notify();
            },
        );
    }

    fn close_pr_actions(&mut self, cx: &mut Context<Self>) {
        if self.pr_actions.open {
            self.pr_actions.open = false;
            self.pr_actions.confirm = None;
            cx.notify();
        }
    }

    fn confirm_merge(&mut self, method: Option<MergeMethod>, cx: &mut Context<Self>) {
        self.pr_actions.confirm = method;
        cx.notify();
    }

    fn run_pr_action(&mut self, action: Value, window: &Window, cx: &mut Context<Self>) {
        let Some(review) = &self.review else { return };
        if self.pr_actions.busy {
            return;
        }
        let key = review.key.clone();
        let repo = review.request.repo.clone();
        let target_repo = repo.clone();
        let url = self.pr_actions.url.clone();
        let action_kind = action["type"].as_str().map(str::to_owned);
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
                this.pr_actions.confirm = None;
                if let Some(value) = this.result(result, cx) {
                    match decode::<PullRequest>(value) {
                        Ok(pr) => {
                            let number = pr.number;
                            this.apply_updated_pull_request(&target_repo, Some(&key), pr);
                            let notice = match action_kind.as_deref() {
                                Some("ready") => Some(format!("Marked #{number} ready for review")),
                                Some("draft") => Some(format!("Converted #{number} to draft")),
                                Some("merge") => Some(format!("Merged #{number}")),
                                _ => None,
                            };
                            if let Some(notice) = notice {
                                this.show_success(notice, cx);
                            }
                        }
                        Err(error) => {
                            this.show_error(error, cx);
                        }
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
        let (label, icon, color) = pr_status_style(status);
        let status_icon = Icon::new(icon)
            .size(px(PILL_ICON_SIZE))
            .flex_shrink_0()
            .text_color(rgb(color));
        if pr.url.is_empty()
            || matches!(
                status,
                PullRequestStatus::Merged | PullRequestStatus::Closed
            )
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
        let trigger = icon_dropdown_pill_button("pr-actions-trigger", label, status_icon, open)
            .debug_selector(|| "pr-status-pill".into())
            .accessibility_label(format!("Pull request actions: {label}"));

        let popover = AnimatedPopover::new("pr-actions", open, window, cx);
        let menu = popover
            .visible()
            .then(|| self.pr_actions_menu(pr, status, cx));
        let this = cx.entity().downgrade();
        let url = pr.url.clone();
        let picker = Popover::new("pr-actions")
            .flex_shrink_0()
            .on_open_change(move |open, window, cx| {
                let open = *open;
                let url = url.clone();
                _ = this.update(cx, |this, cx| {
                    if open && !this.pr_actions.open {
                        this.open_pr_actions(url, window, cx);
                    } else {
                        this.close_pr_actions(cx);
                    }
                });
            })
            .trigger(trigger);
        Some(popover.render(picker, menu).into_any_element())
    }

    fn pr_actions_menu(
        &self,
        pr: &PullRequest,
        status: PullRequestStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let actions = &self.pr_actions;
        let busy = actions.busy;
        let surface = dropdown_surface()
            .id("pr-actions-menu")
            .debug_selector(|| "pr-actions-menu".into())
            .w(px(PR_MENU_WIDTH));

        if let Some(method) = actions.confirm {
            return surface
                .child(
                    div()
                        .px(px(HEADER_PILL_PADDING))
                        .py(px(8.))
                        .child(format!(
                            "{} #{} into {}?",
                            method.confirm_label(),
                            pr.number,
                            pr.base_ref_name
                        )),
                )
                .child(popover_divider())
                .child(
                    row()
                        .p(px(DROPDOWN_PADDING))
                        .justify_end()
                        .gap(px(DROPDOWN_PADDING))
                        .child(
                            pill_button("cancel-merge", "Cancel", None)
                                .debug_selector(|| "cancel-merge".into())
                                .rounded(px(DROPDOWN_ITEM_RADIUS))
                                .disabled(busy)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.confirm_merge(None, cx)),
                                ),
                        )
                        .child(
                            pill_button(
                                "confirm-merge",
                                if busy {
                                    "Merging…"
                                } else {
                                    method.confirm_label()
                                },
                                None,
                            )
                            .debug_selector(|| "confirm-merge".into())
                            .rounded(px(DROPDOWN_ITEM_RADIUS))
                            .disabled(busy)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.run_pr_action(
                                        json!({ "type": "merge", "method": method.key() }),
                                        window,
                                        cx,
                                    )
                                },
                            )),
                        ),
                )
                .into_any_element();
        }

        let (draft_label, draft_icon, draft_action) =
            pr_draft_toggle(status == PullRequestStatus::Draft);
        surface
            .child(
                popover_menu_section().child(
                    icon_menu_item("pr-draft-toggle", draft_icon, draft_label)
                        .disabled(busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.run_pr_action(json!({ "type": draft_action }), window, cx)
                        })),
                ),
            )
            .child(popover_divider())
            .child(popover_menu_section().map(|d| match &actions.methods {
                None => d.child(popover_status("Loading merge options…")),
                Some(Err(_)) => d.child(popover_status("Couldn't load merge options")),
                Some(Ok(methods)) if methods.is_empty() => {
                    d.child(popover_status("This repository allows no merge methods"))
                }
                Some(Ok(methods)) => d.children(methods.iter().map(|&method| {
                    icon_menu_item(
                        SharedString::from(format!("pr-merge-{}", method.key())),
                        IconName::GitMerge,
                        method.label(),
                    )
                    .disabled(busy || status == PullRequestStatus::Draft)
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.confirm_merge(Some(method), cx)),
                    )
                })),
            }))
            .into_any_element()
    }
}
