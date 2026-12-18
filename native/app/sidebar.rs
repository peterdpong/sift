use super::controls::*;
use super::popover::*;
use super::pr_actions::{pr_draft_toggle, pr_status_style};
use super::tooltip::TooltipExt as _;
use super::{ClosePopover, OpenProject, Sift, decode};
use crate::git_format::{checkout_label, format_relative_time, short_ref, short_sha};
use crate::model::{
    LocalBranchItem, LocalQueue, PullRequest, PullRequestQueue, PullRequestQueueItem,
    PullRequestQueueRole, PullRequestStatus, ReviewRequest, WorkingTreeQueueItem,
};
use crate::theme::*;
use crate::workspace_state::{Project, ReviewTab, TabKind, extract_pr_number};
use gpui_kit::assets::IconName;
use gpui_kit::base::{Button as BaseButton, Popover, motion};
use gpui_kit::component::{
    Icon, Sizable,
    input::{Input, InputEvent, InputState},
    text::{TextView, TextViewStyle},
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::json;
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

pub(super) const SIDEBAR_WIDTH: f32 = 252.;
const QUEUE_ROW_STRIDE: f32 = LIST_ROW_HEIGHT + 2.;
const HOVER_CARD_WIDTH: f32 = 340.;
const ROW_MENU_WIDTH: f32 = 210.;
const HOVER_OPEN_DELAY: Duration = Duration::from_millis(220);
const HOVER_CLOSE_DELAY: Duration = Duration::from_millis(140);

#[derive(Clone, Debug, PartialEq)]
enum HoverCardData {
    WorkingTree {
        item: WorkingTreeQueueItem,
        default_base: Option<String>,
        tip_branch: Option<LocalBranchItem>,
    },
    PullRequest {
        pr: PullRequestQueueItem,
    },
    LocalBranch {
        branch: LocalBranchItem,
        default_base: String,
        linked_pr: Option<PullRequestQueueItem>,
    },
}

#[derive(Default)]
struct SharedHoverCard {
    open: bool,
    hovered_row: Option<SharedString>,
    card_hovered: bool,
    key: Option<SharedString>,
    data: Option<HoverCardData>,
    target_y: f32,
    session: u64,
    pending_task: Option<Task<()>>,
}

#[derive(Deserialize)]
struct DeleteBranchResult {
    deleted: bool,
    #[serde(default)]
    unmerged: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum RowMenuTarget {
    WorkingTree {
        repo: String,
        branch: String,
    },
    PullRequest {
        repo: String,
        pr: PullRequestQueueItem,
    },
    LocalBranch {
        repo: String,
        branch: LocalBranchItem,
        linked_pr_url: Option<String>,
    },
    CustomTab {
        id: String,
        label: String,
        active: bool,
    },
    Repo {
        repo: String,
        name: String,
        is_active: bool,
    },
}

impl RowMenuTarget {
    fn is_repo(&self) -> bool {
        matches!(self, Self::Repo { .. })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowMenuConfirm {
    DeleteBranch { force: bool },
}

#[derive(Clone)]
pub(super) struct RowActionMenu {
    pub(super) target: RowMenuTarget,
    position: Point<Pixels>,
    confirm: Option<RowMenuConfirm>,
    busy: bool,
}

pub(super) struct ReviewQueueState {
    pub(super) local: HashMap<String, LocalQueue>,
    pub(super) local_loading: HashSet<String>,
    pub(super) local_epoch: HashMap<String, u64>,
    pub(super) pull_requests: HashMap<String, PullRequestQueue>,
    pub(super) pull_requests_loading: HashSet<String>,
    pub(super) pull_requests_epoch: HashMap<String, u64>,
    pub(super) importing_pr: Option<(String, usize)>,
    pub(super) prs_collapsed: bool,
    pub(super) branches_collapsed: bool,
    pub(super) custom_collapsed: bool,
    pub(super) filter_input: Entity<InputState>,
    pub(super) scroll: UniformListScrollHandle,
    pub(super) repo_switcher_open: bool,
    pub(super) repo_switcher_focus: FocusHandle,
    pub(super) row_menu: Option<RowActionMenu>,
    pub(super) row_menu_closing: Option<RowActionMenu>,
    pub(super) row_menu_focus: FocusHandle,
    hover_card: SharedHoverCard,
    #[cfg(test)]
    pub(super) rows_rendered: std::cell::RefCell<usize>,
}

impl ReviewQueueState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Sift>) -> (Self, Subscription) {
        let filter_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search…"));
        let subscription = cx.subscribe_in(&filter_input, window, |this, _, event, window, cx| {
            match event {
                InputEvent::Change => {
                    this.queue.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    this.dismiss_queue_hover_card(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.focus.focus(window, cx);
                }
                _ => {}
            }
        });
        let state = Self {
            local: HashMap::new(),
            local_loading: HashSet::new(),
            local_epoch: HashMap::new(),
            pull_requests: HashMap::new(),
            pull_requests_loading: HashSet::new(),
            pull_requests_epoch: HashMap::new(),
            importing_pr: None,
            prs_collapsed: false,
            branches_collapsed: false,
            custom_collapsed: false,
            filter_input,
            scroll: UniformListScrollHandle::default(),
            repo_switcher_open: false,
            repo_switcher_focus: cx.focus_handle(),
            row_menu: None,
            row_menu_closing: None,
            row_menu_focus: cx.focus_handle(),
            hover_card: SharedHoverCard::default(),
            #[cfg(test)]
            rows_rendered: Default::default(),
        };
        (state, subscription)
    }

    pub(super) fn filter_query(&self, cx: &App) -> String {
        self.filter_input.read(cx).value().trim().to_string()
    }

    fn has_repo_row_menu(&self) -> bool {
        self.row_menu
            .as_ref()
            .is_some_and(|menu| menu.target.is_repo())
    }

    fn is_row_menu_open_for(&self, target: &RowMenuTarget) -> bool {
        self.row_menu
            .as_ref()
            .is_some_and(|menu| &menu.target == target)
    }
}

#[derive(Clone, Copy)]
enum QueueSection {
    PullRequests,
    LocalBranches,
    Custom,
}

enum QueueEntry {
    WorkingTreeHeader,
    WorkingTree {
        item: WorkingTreeQueueItem,
        request: ReviewRequest,
        file: Option<String>,
        default_base: Option<String>,
        tip_branch: Option<LocalBranchItem>,
    },
    SectionHeader {
        section: QueueSection,
        count: Option<usize>,
        prs_loading: bool,
    },
    StatusMessage(SharedString),
    PullRequest {
        pr: PullRequestQueueItem,
    },
    LocalBranch {
        index: usize,
        branch: LocalBranchItem,
        default_base: String,
        linked_pr: Option<PullRequestQueueItem>,
    },
    CustomTab(ReviewTab),
}

pub(super) fn matches_filter(query: &str, fields: &[&str]) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    query.split_whitespace().all(|token| {
        let token = token.to_ascii_lowercase();
        fields
            .iter()
            .any(|field| field.to_ascii_lowercase().contains(&token))
    })
}

pub(super) fn visible_local_branches(queue: &LocalQueue) -> Vec<&LocalBranchItem> {
    queue
        .branches
        .iter()
        .filter(|branch| !(branch.is_default && branch.ahead == 0))
        .collect()
}

pub(super) fn pr_tab_number(tab: &ReviewTab) -> Option<usize> {
    (tab.kind == TabKind::Pr)
        .then(|| {
            tab.request
                .head
                .as_deref()
                .and_then(extract_pr_number)
                .and_then(|num| num.parse::<usize>().ok())
        })
        .flatten()
}

pub(super) fn is_custom_base_pr_request(request: &ReviewRequest) -> bool {
    let Some(head) = request.head.as_deref() else {
        return false;
    };
    let Some(expected_base) = head
        .strip_suffix("/head")
        .map(|prefix| format!("{prefix}/base"))
    else {
        return false;
    };
    request
        .base
        .as_deref()
        .is_some_and(|base| base != expected_base)
}

pub(super) fn is_custom_base_pr_tab(tab: &ReviewTab) -> bool {
    tab.kind == TabKind::Pr && is_custom_base_pr_request(&tab.request)
}

pub(super) fn custom_tabs<'a>(
    project: &'a Project,
    local: Option<&LocalQueue>,
) -> Vec<&'a ReviewTab> {
    let visible_branches: HashSet<&str> = local
        .map(|queue| {
            visible_local_branches(queue)
                .into_iter()
                .map(|branch| branch.name.as_str())
                .collect()
        })
        .unwrap_or_default();

    project
        .tabs
        .iter()
        .filter(|tab| match tab.kind {
            TabKind::Current => false,
            TabKind::Pr => is_custom_base_pr_tab(tab),
            TabKind::Branch => tab
                .request
                .head
                .as_deref()
                .map(|head| head.strip_prefix("refs/heads/").unwrap_or(head))
                .is_none_or(|name| !visible_branches.contains(name)),
        })
        .collect()
}

fn queue_hover_trigger(
    key: impl Into<SharedString>,
    row: impl IntoElement,
    data: HoverCardData,
    cx: &mut Context<Sift>,
) -> AnyElement {
    let key = key.into();
    let bounds = Rc::new(Cell::new(Bounds::default()));
    let measure = bounds.clone();
    div()
        .id(SharedString::from(format!("{key}-trigger")))
        .relative()
        .w_full()
        .min_w_0()
        .child(row)
        .child(
            canvas(
                move |row_bounds, _, _| measure.set(row_bounds),
                |_, _, _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .on_hover(cx.listener(move |this, hovered, window, cx| {
            this.set_queue_row_hover(key.clone(), *hovered, bounds.get(), data.clone(), window, cx);
        }))
        .into_any_element()
}

fn hover_card_surface() -> Div {
    popover_surface()
        .w(px(HOVER_CARD_WIDTH))
        .px(px(10.))
        .py(px(8.))
        .gap(px(6.))
        .text_size(px(12.))
        .line_height(px(16.))
        .whitespace_normal()
}

fn subtle_badge(text: impl Into<SharedString>, color: u32) -> Div {
    let p = palette();
    div()
        .px(px(5.))
        .py(px(1.))
        .rounded(px(4.))
        .bg(rgb(p.hover))
        .border_1()
        .border_color(rgb(p.border))
        .text_size(px(10.))
        .line_height(px(13.))
        .text_color(rgb(color))
        .flex_shrink_0()
        .child(text.into())
}

fn queue_row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    row()
        .id(id)
        .relative()
        .w_full()
        .min_w_0()
        .h(px(LIST_ROW_HEIGHT))
        .flex_shrink_0()
        .gap(px(UI_SPACING))
        .pr(px(UI_SPACING))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(rgba(0x00000000))
        .when(selected, selected_surface)
        .hover(move |d| if selected { d } else { d.bg(rgb(palette().hover)) })
}

fn row_more_button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    hover_group: SharedString,
    active: bool,
    menu_open: bool,
    target: RowMenuTarget,
    cx: &mut Context<Sift>,
) -> Div {
    let id = id.into();
    let selector = id.clone();
    let p = palette();
    div()
        .absolute()
        .right(px(2.))
        .top_0()
        .bottom_0()
        .flex()
        .items_center()
        .rounded(px(CONTROL_RADIUS))
        .when(menu_open, |d| {
            d.bg(rgb(if active { p.selected } else { p.hover }))
        })
        .when(!menu_open, |d| {
            d.invisible().group_hover(hover_group, move |d| {
                d.visible()
                    .bg(rgb(if active { p.selected } else { p.hover }))
            })
        })
        .child(
            icon_button(id, label, IconName::Ellipsis)
                .debug_selector(move || selector.to_string())
                .size(px(20.))
                .selected(menu_open)
                .aria_expanded(menu_open)
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.toggle_row_menu(target.clone(), event.position(), window, cx);
                })),
        )
}

fn queue_row_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: impl IntoElement,
    trailing: Option<AnyElement>,
) -> BaseButton {
    let label = label.into();
    BaseButton::new(id)
        .h_full()
        .flex_1()
        .flex_shrink_1()
        .min_w_0()
        .px_2()
        .justify_start()
        .gap(px(6.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(rgba(0x00000000))
        .focus_visible(|d| d.border_color(rgb(palette().focus)))
        .styles(|styles| styles.disabled(|d| d.opacity(0.5)))
        .accessibility_label(label.clone())
        .child(icon)
        .child(div().flex_1().min_w_0().truncate().child(label))
        .when_some(trailing, |d, badge| d.child(badge))
}

fn commit_summary_footer(branch: &LocalBranchItem) -> Div {
    let p = palette();
    let age = format_relative_time(&branch.updated_at);
    column()
        .gap(px(2.))
        .pt(px(6.))
        .border_t_1()
        .border_color(rgb(p.border))
        .child(div().text_color(rgb(p.text)).child(branch.subject.clone()))
        .child(
            row()
                .gap(px(4.))
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(short_sha(&branch.sha).to_owned())
                .when(!branch.author.is_empty(), |d| {
                    d.child("·").child(branch.author.clone())
                })
                .when_some(age, |d, age| d.child("·").child(age)),
        )
}

fn working_tree_hover_card(
    item: &WorkingTreeQueueItem,
    default_base: Option<&str>,
    tip_branch: Option<&LocalBranchItem>,
) -> Div {
    let p = palette();
    let branch_label = checkout_label(&item.branch, &item.sha);

    let mut card = hover_card_surface().child(
        row()
            .gap(px(6.))
            .justify_between()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(p.text))
                    .child("Working tree"),
            )
            .child(subtle_badge(
                branch_label,
                if item.dirty { p.blue } else { p.muted },
            )),
    );

    if item.dirty {
        let mut parts = Vec::new();
        if item.staged_files > 0 {
            parts.push((format!("{} staged", item.staged_files), p.success));
        }
        if item.unstaged_files > 0 {
            parts.push((format!("{} unstaged", item.unstaged_files), p.warning));
        }
        if item.untracked_files > 0 {
            parts.push((format!("{} untracked", item.untracked_files), p.blue));
        }
        let mut summary = row().gap(px(6.)).flex_wrap();
        for (index, (text, color)) in parts.into_iter().enumerate() {
            if index > 0 {
                summary = summary.child(div().text_color(rgb(p.muted)).child("·"));
            }
            summary = summary.child(div().text_color(rgb(color)).child(text));
        }
        card = card.child(summary);
    } else {
        card = card.child(
            div()
                .text_color(rgb(p.muted))
                .child("No uncommitted changes."),
        );
    }

    if let Some(base) = default_base.filter(|base| !base.is_empty()) {
        card = card.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(format!("Base: {}", short_ref(base))),
        );
    }

    if let Some(branch) = tip_branch
        && !branch.subject.is_empty()
    {
        card = card.child(commit_summary_footer(branch));
    }

    card
}

fn pr_hover_card(pr: &PullRequestQueueItem) -> Div {
    let p = palette();
    let status = pr.status();
    let is_open = matches!(status, PullRequestStatus::Open | PullRequestStatus::Draft);
    let (status_label, _, status_color) = pr_status_style(status);
    let role_badge = if is_open {
        match pr.role {
            PullRequestQueueRole::Authored | PullRequestQueueRole::Opened => None,
            PullRequestQueueRole::ReviewRequested | PullRequestQueueRole::Both => {
                Some(("Review requested", p.blue))
            }
        }
    } else {
        None
    };
    let decision = match pr.review_decision.as_deref() {
        Some("APPROVED") => Some(("Approved", p.success)),
        Some("CHANGES_REQUESTED") if is_open => Some(("Changes requested", p.danger)),
        Some("REVIEW_REQUIRED") if is_open => Some(("Review required", p.warning)),
        _ => None,
    };
    let age = format_relative_time(&pr.updated_at);
    let has_refs = !pr.base_ref_name.is_empty() && !pr.head_ref_name.is_empty();
    let has_stats = pr.changed_files > 0 || pr.additions > 0 || pr.deletions > 0;

    let mut card = hover_card_surface()
        .child(
            row()
                .items_start()
                .gap(px(6.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child(pr.title.clone()),
                )
                .when(!pr.url.is_empty(), |d| {
                    let url = pr.url.clone();
                    d.child(
                        pill_button(
                            SharedString::from(format!("queue-pr-open-{}", pr.number)),
                            "GitHub ↗",
                            None,
                        )
                        .h(px(22.))
                        .px(px(7.))
                        .text_size(px(11.))
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                }),
        )
        .child(
            row()
                .gap(px(5.))
                .flex_wrap()
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(format!("#{}", pr.number))
                .when(!pr.author.is_empty(), |d| {
                    d.child("·").child(pr.author.clone())
                })
                .child("·")
                .child(div().text_color(rgb(status_color)).child(status_label))
                .when_some(age, |d, age| d.child("·").child(age)),
        )
        .when(role_badge.is_some() || decision.is_some(), |d| {
            d.child(
                row()
                    .gap(px(5.))
                    .flex_wrap()
                    .when_some(role_badge, |d, (label, color)| {
                        d.child(subtle_badge(label, color))
                    })
                    .when_some(decision, |d, (label, color)| {
                        d.child(subtle_badge(label, color))
                    }),
            )
        })
        .when(has_refs, |d| {
            d.child(
                row()
                    .gap(px(5.))
                    .text_size(px(11.))
                    .text_color(rgb(p.muted))
                    .child(
                        Icon::new(IconName::GitBranch)
                            .size(px(12.))
                            .flex_shrink_0()
                            .text_color(rgb(p.muted)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(format!("{} ← {}", pr.base_ref_name, pr.head_ref_name)),
                    ),
            )
        })
        .when(has_stats, |d| {
            d.child(
                row()
                    .gap(px(6.))
                    .text_size(px(11.))
                    .child(
                        div()
                            .text_color(rgb(p.muted))
                            .child(format!("{} files", pr.changed_files)),
                    )
                    .child(
                        div()
                            .text_color(rgb(p.success))
                            .child(format!("+{}", pr.additions)),
                    )
                    .child(
                        div()
                            .text_color(rgb(p.danger))
                            .child(format!("−{}", pr.deletions)),
                    ),
            )
        });

    let body = pr.body.trim_end();
    if !body.trim().is_empty() {
        card = card.child(
            div()
                .id(SharedString::from(format!("queue-pr-body-{}", pr.number)))
                .pt(px(6.))
                .border_t_1()
                .border_color(rgb(p.border))
                .max_h(px(240.))
                .overflow_y_scroll()
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(
                    TextView::markdown(
                        SharedString::from(format!("queue-pr-md-{}", pr.number)),
                        body.to_owned(),
                    )
                    .style(TextViewStyle::default().paragraph_gap(rems(0.25))),
                ),
        );
    }

    card
}

fn local_branch_hover_card(
    branch: &LocalBranchItem,
    default_base: &str,
    linked_pr: Option<&PullRequestQueueItem>,
) -> Div {
    let p = palette();
    let base_label = short_ref(default_base);

    let comparison = match (branch.ahead, branch.behind) {
        (0, 0) => format!("Up to date with {base_label}"),
        (ahead, 0) => format!(
            "{ahead} {} ahead of {base_label}",
            if ahead == 1 { "commit" } else { "commits" }
        ),
        (0, behind) => format!(
            "{behind} {} behind {base_label}",
            if behind == 1 { "commit" } else { "commits" }
        ),
        (ahead, behind) => format!("{ahead} ahead · {behind} behind {base_label}"),
    };

    let mut card = hover_card_surface()
        .child(
            row()
                .items_start()
                .gap(px(6.))
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(p.text))
                        .child(branch.name.clone()),
                )
                .when(branch.current, |d| {
                    d.child(subtle_badge("Checked out", p.blue))
                }),
        )
        .child(
            div()
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(comparison),
        );

    if let Some(upstream) = &branch.upstream {
        card = card.child(
            div()
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(format!("Tracks {upstream}")),
        );
    }

    if let Some(pr) = linked_pr {
        let (status, icon, color) = pr_status_style(pr.status());
        card = card.child(
            row()
                .gap(px(5.))
                .text_size(px(11.))
                .child(
                    Icon::new(icon)
                        .size(px(12.))
                        .flex_shrink_0()
                        .text_color(rgb(color)),
                )
                .child(
                    div()
                        .text_color(rgb(p.text))
                        .child(format!("PR #{}", pr.number)),
                )
                .child(div().text_color(rgb(color)).child(status))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(p.muted))
                        .child(pr.title.clone()),
                ),
        );
    }

    if !branch.subject.is_empty() {
        card = card.child(commit_summary_footer(branch));
    }

    card
}

impl Sift {
    pub(super) fn ensure_queue_loaded(
        &mut self,
        repo: &str,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.backend.is_none() || repo.is_empty() {
            return;
        }
        if !self.queue.local.contains_key(repo) && !self.queue.local_loading.contains(repo) {
            self.load_local_queue(repo.to_string(), window, cx);
        }
        if !self.queue.pull_requests.contains_key(repo)
            && !self.queue.pull_requests_loading.contains(repo)
        {
            self.load_pull_request_queue(repo.to_string(), window, cx);
        }
    }

    pub(super) fn refresh_queue(
        &mut self,
        repo: &str,
        include_pull_requests: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.backend.is_none() || repo.is_empty() {
            return;
        }
        self.load_local_queue(repo.to_string(), window, cx);
        if include_pull_requests {
            self.load_pull_request_queue(repo.to_string(), window, cx);
        }
    }

    pub(super) fn load_local_queue(
        &mut self,
        repo: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.backend.is_none() {
            return;
        }
        let epoch = {
            let entry = self.queue.local_epoch.entry(repo.clone()).or_insert(0);
            *entry += 1;
            *entry
        };
        self.queue.local_loading.insert(repo.clone());
        let target_repo = repo.clone();

        self.rpc_quiet(
            "localQueue",
            json!({ "repo": repo }),
            window,
            cx,
            move |this, result, _, cx| {
                if this.queue.local_epoch.get(&target_repo).copied() != Some(epoch) {
                    return;
                }
                this.queue.local_loading.remove(&target_repo);
                if let Ok(queue) = result.and_then(decode::<LocalQueue>) {
                    this.queue.local.insert(target_repo, queue);
                    cx.notify();
                }
            },
        );
    }

    fn opened_pr_tab(&self, repo: &str) -> Option<&ReviewTab> {
        let active = self
            .workspace
            .active_tab()
            .filter(|tab| tab.request.repo == repo);
        let tab = active.or_else(|| self.workspace.project_preferred_tab(repo))?;
        (tab.kind == TabKind::Pr && !is_custom_base_pr_tab(tab)).then_some(tab)
    }

    fn opened_pr_numbers_for_repo(&self, repo: &str) -> Vec<usize> {
        let mut numbers = Vec::new();
        if let Some(num) = self.opened_pr_tab(repo).and_then(pr_tab_number) {
            numbers.push(num);
        }
        if let Some(review) = self.review.as_ref().filter(|r| {
            r.request.repo == repo
                && r.request.mode.as_deref() != Some("working")
                && r.request
                    .head
                    .as_deref()
                    .is_some_and(|head| head.starts_with("refs/sift/"))
                && !is_custom_base_pr_request(&r.request)
        }) && let Some(pr) = &review.pull_request
            && !numbers.contains(&pr.number)
        {
            numbers.push(pr.number);
        }
        numbers
    }

    fn fallback_pull_request_item(
        &self,
        repo: &str,
        tab: &ReviewTab,
        number: usize,
    ) -> PullRequestQueueItem {
        let cached = self
            .review
            .as_ref()
            .filter(|r| r.request.repo == repo)
            .and_then(|r| r.pull_request.as_ref())
            .filter(|pr| pr.number == number)
            .or_else(|| {
                tab.scope_key
                    .as_deref()
                    .and_then(|key| self.pull_requests.get(key))
                    .filter(|pr| pr.number == number)
            });
        match cached {
            Some(pr) => PullRequestQueueItem::from_pull_request(pr, PullRequestQueueRole::Opened),
            None => PullRequestQueueItem {
                number,
                title: tab.label.clone(),
                role: PullRequestQueueRole::Opened,
                ..Default::default()
            },
        }
    }

    pub(super) fn visible_pull_requests(&self, project: &Project) -> Vec<PullRequestQueueItem> {
        let repo = &project.repo;
        let mut items: Vec<PullRequestQueueItem> = self
            .queue
            .pull_requests
            .get(repo)
            .map(|queue| queue.items.clone())
            .unwrap_or_default();

        if let Some(tab) = self.opened_pr_tab(repo)
            && let Some(number) = pr_tab_number(tab)
            && !items.iter().any(|pr| pr.number == number)
        {
            items.push(self.fallback_pull_request_item(repo, tab, number));
        }

        items
    }

    pub(super) fn load_pull_request_queue(
        &mut self,
        repo: String,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.backend.is_none() {
            return;
        }
        let epoch = {
            let entry = self
                .queue
                .pull_requests_epoch
                .entry(repo.clone())
                .or_insert(0);
            *entry += 1;
            *entry
        };
        self.queue.pull_requests_loading.insert(repo.clone());
        let include_numbers = self.opened_pr_numbers_for_repo(&repo);
        let params = if include_numbers.is_empty() {
            json!({ "repo": repo })
        } else {
            json!({ "repo": repo, "includeNumbers": include_numbers })
        };
        let target_repo = repo.clone();
        cx.notify();

        self.rpc_quiet(
            "pullRequestQueue",
            params,
            window,
            cx,
            move |this, result, _, cx| {
                if this.queue.pull_requests_epoch.get(&target_repo).copied() != Some(epoch) {
                    return;
                }
                this.queue.pull_requests_loading.remove(&target_repo);
                match result.and_then(decode::<PullRequestQueue>) {
                    Ok(mut queue) => {
                        let known_merged: HashSet<usize> = this
                            .queue
                            .pull_requests
                            .get(&target_repo)
                            .into_iter()
                            .flat_map(|q| q.items.iter())
                            .filter(|item| item.status() == PullRequestStatus::Merged)
                            .map(|item| item.number)
                            .chain(
                                this.review
                                    .as_ref()
                                    .filter(|r| r.request.repo == target_repo)
                                    .and_then(|r| r.pull_request.as_ref())
                                    .filter(|pr| pr.status() == Some(PullRequestStatus::Merged))
                                    .map(|pr| pr.number),
                            )
                            .collect();

                        for item in &mut queue.items {
                            if known_merged.contains(&item.number)
                                && matches!(
                                    item.status(),
                                    PullRequestStatus::Open | PullRequestStatus::Draft
                                )
                            {
                                item.state = "MERGED".into();
                                item.is_draft = false;
                            }
                        }

                        if let Some(review) = this
                            .review
                            .as_mut()
                            .filter(|r| r.request.repo == target_repo)
                            && let Some(pr) = review.pull_request.as_mut()
                            && let Some(fresh) =
                                queue.items.iter().find(|item| item.number == pr.number)
                        {
                            let keep_merged = pr.status() == Some(PullRequestStatus::Merged)
                                && matches!(
                                    fresh.status(),
                                    PullRequestStatus::Open | PullRequestStatus::Draft
                                );
                            if !keep_merged {
                                pr.state = fresh.state.clone();
                                pr.is_draft = fresh.is_draft;
                            }
                            if !fresh.title.is_empty() {
                                pr.title = fresh.title.clone();
                            }
                            pr.body = fresh.body.clone();
                            if !fresh.url.is_empty() {
                                pr.url = fresh.url.clone();
                            }
                            if !fresh.author.is_empty() {
                                pr.author = fresh.author.clone();
                            }
                            if !fresh.head_ref_name.is_empty() {
                                pr.head_ref_name = fresh.head_ref_name.clone();
                            }
                            if !fresh.base_ref_name.is_empty() {
                                pr.base_ref_name = fresh.base_ref_name.clone();
                            }
                            if !fresh.updated_at.is_empty() {
                                pr.updated_at = fresh.updated_at.clone();
                            }
                            this.pull_requests.insert(review.key.clone(), pr.clone());
                        }

                        this.queue.pull_requests.insert(target_repo, queue);
                    }
                    Err(error) => {
                        this.queue.pull_requests.insert(
                            target_repo.clone(),
                            PullRequestQueue {
                                repo: target_repo,
                                items: Vec::new(),
                                unavailable_reason: Some(error),
                            },
                        );
                    }
                }
                cx.notify();
            },
        );
    }

    pub(super) fn forget_repo_queue(&mut self, repo: &str) {
        self.queue.local.remove(repo);
        self.queue.local_loading.remove(repo);
        self.queue.local_epoch.remove(repo);
        self.queue.pull_requests.remove(repo);
        self.queue.pull_requests_loading.remove(repo);
        self.queue.pull_requests_epoch.remove(repo);
        if self
            .queue
            .importing_pr
            .as_ref()
            .is_some_and(|(importing_repo, _)| importing_repo == repo)
        {
            self.queue.importing_pr = None;
        }
    }

    pub(super) fn close_repo_switcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.queue.has_repo_row_menu() {
            self.close_row_menu(window, cx);
        }
        if !self.queue.repo_switcher_open {
            return;
        }
        self.queue.repo_switcher_open = false;
        if self
            .queue
            .repo_switcher_focus
            .contains_focused(window, cx)
        {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn is_hover_card_suppressed(&self) -> bool {
        self.sidebar_collapsed
            || self.queue.repo_switcher_open
            || self.queue.row_menu.is_some()
            || self.branch_popover.is_open()
            || self.command_palette_open
            || self.commit_picker.open
            || self.settings_open
    }

    pub(super) fn dismiss_queue_hover_card(&mut self, cx: &mut Context<Self>) {
        let card = &mut self.queue.hover_card;
        let was_active = card.open || card.pending_task.is_some() || card.hovered_row.is_some();
        card.open = false;
        card.hovered_row = None;
        card.card_hovered = false;
        card.pending_task = None;
        if was_active {
            cx.notify();
        }
    }

    fn set_queue_row_hover(
        &mut self,
        key: SharedString,
        hovered: bool,
        bounds: Bounds<Pixels>,
        data: HoverCardData,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_hover_card_suppressed() {
            self.dismiss_queue_hover_card(cx);
            return;
        }
        let card = &mut self.queue.hover_card;
        if hovered {
            card.pending_task = None;
            card.hovered_row = Some(key.clone());
            card.key = Some(key);
            card.data = Some(data);
            card.target_y = f32::from(bounds.top());
            if card.open {
                cx.notify();
            } else {
                card.pending_task = Some(cx.spawn_in(window, async move |this, cx| {
                    cx.background_executor().timer(HOVER_OPEN_DELAY).await;
                    let _ = this.update_in(cx, |this, _, cx| {
                        if this.is_hover_card_suppressed() {
                            this.dismiss_queue_hover_card(cx);
                            return;
                        }
                        let card = &mut this.queue.hover_card;
                        if card.hovered_row.is_some() || card.card_hovered {
                            if !card.open {
                                card.open = true;
                                card.session += 1;
                            }
                            cx.notify();
                        }
                    });
                }));
            }
        } else if card.hovered_row.as_ref() == Some(&key) {
            card.hovered_row = None;
            self.schedule_queue_hover_close(window, cx);
        }
    }

    fn set_queue_hover_card_hovered(
        &mut self,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_hover_card_suppressed() {
            self.dismiss_queue_hover_card(cx);
            return;
        }
        let card = &mut self.queue.hover_card;
        card.card_hovered = hovered;
        if hovered {
            card.pending_task = None;
        } else {
            self.schedule_queue_hover_close(window, cx);
        }
    }

    fn schedule_queue_hover_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let card = &mut self.queue.hover_card;
        card.pending_task = None;
        if card.hovered_row.is_some() || card.card_hovered || !card.open {
            return;
        }
        card.pending_task = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(HOVER_CLOSE_DELAY).await;
            let _ = this.update_in(cx, |this, _, cx| {
                let card = &mut this.queue.hover_card;
                if card.hovered_row.is_none() && !card.card_hovered {
                    card.open = false;
                    cx.notify();
                }
            });
        }));
    }

    pub(super) fn queue_hover_card(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let card = &self.queue.hover_card;
        let open = !self.is_hover_card_suppressed() && card.open;
        let motion = PopoverMotion::new("queue-hover-card-motion", open, window, cx);
        if !motion.visible() {
            return None;
        }
        let key = card.key.clone()?;
        let data = card.data.as_ref()?;
        let animated_y = motion::transition(
            format!("queue-hover-card-y-{}", card.session),
            card.target_y,
            motion_transition(),
            window,
            cx,
        );
        let content = match data {
            HoverCardData::WorkingTree {
                item,
                default_base,
                tip_branch,
            } => working_tree_hover_card(item, default_base.as_deref(), tip_branch.as_ref()),
            HoverCardData::PullRequest { pr } => pr_hover_card(pr),
            HoverCardData::LocalBranch {
                branch,
                default_base,
                linked_pr,
            } => local_branch_hover_card(branch, default_base, linked_pr.as_ref()),
        }
        .id("queue-hover-card")
        .debug_selector(move || format!("{key}-card"))
        .on_hover(cx.listener(|this, hovered, window, cx| {
            this.set_queue_hover_card_hovered(*hovered, window, cx);
        }));

        let surface = if open {
            motion.apply(content)
        } else {
            motion.apply_exiting(content)
        };

        Some(
            deferred(
                anchored()
                    .position(point(px(SIDEBAR_WIDTH + UI_SPACING), px(animated_y)))
                    .snap_to_window_with_margin(px(8.))
                    .child(surface),
            )
            .with_priority(10)
            .into_any_element(),
        )
    }

    pub(super) fn open_row_menu(
        &mut self,
        target: RowMenuTarget,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_queue_hover_card(cx);
        if !target.is_repo() && self.queue.repo_switcher_open {
            self.close_repo_switcher(window, cx);
        }
        self.queue.row_menu = Some(RowActionMenu {
            target,
            position,
            confirm: None,
            busy: false,
        });
        self.queue.row_menu_closing = None;
        self.queue.row_menu_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn toggle_row_menu(
        &mut self,
        target: RowMenuTarget,
        position: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.queue.is_row_menu_open_for(&target) {
            self.close_row_menu(window, cx);
        } else {
            self.open_row_menu(target, position, window, cx);
        }
    }

    pub(super) fn close_row_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.queue.row_menu.take() else {
            return;
        };
        self.queue.row_menu_closing = Some(menu);
        if self.queue.row_menu_focus.contains_focused(window, cx) {
            if self.queue.repo_switcher_open {
                self.queue.repo_switcher_focus.focus(window, cx);
            } else {
                self.focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    fn set_row_menu_confirm(&mut self, confirm: Option<RowMenuConfirm>, cx: &mut Context<Self>) {
        if let Some(menu) = self.queue.row_menu.as_mut() {
            menu.confirm = confirm;
            cx.notify();
        }
    }

    fn delete_local_branch(
        &mut self,
        repo: String,
        branch: String,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.queue.row_menu.as_ref().is_some_and(|m| m.busy) {
            return;
        }
        if let Some(menu) = self.queue.row_menu.as_mut() {
            menu.busy = true;
        }
        cx.notify();

        let target_repo = repo.clone();
        let target_branch = branch.clone();
        self.rpc(
            "deleteBranch",
            json!({ "repo": repo, "branch": branch, "force": force }),
            window,
            cx,
            move |this, result, window, cx| {
                if let Some(menu) = this.queue.row_menu.as_mut() {
                    menu.busy = false;
                }
                match result.and_then(decode::<DeleteBranchResult>) {
                    Ok(DeleteBranchResult { deleted: true, .. }) => {
                        this.close_row_menu(window, cx);
                        let matching_tabs: Vec<(String, bool)> = this
                            .workspace
                            .project(&target_repo)
                            .map(|project| {
                                project
                                    .tabs
                                    .iter()
                                    .filter(|tab| {
                                        tab.kind == TabKind::Branch
                                            && tab.request.head.as_deref().is_some_and(|head| {
                                                head == target_branch
                                                    || head.strip_prefix("refs/heads/")
                                                        == Some(target_branch.as_str())
                                            })
                                    })
                                    .map(|tab| {
                                        let is_active = this.workspace.active_tab_id.as_deref()
                                            == Some(tab.id.as_str());
                                        (tab.id.clone(), is_active)
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        let mut active_removed = false;
                        for (tab_id, is_active) in matching_tabs {
                            this.workspace.close_tab(&tab_id);
                            active_removed |= is_active;
                        }
                        if let Some(local) = this.queue.local.get_mut(&target_repo) {
                            local.branches.retain(|b| b.name != target_branch);
                        }
                        this.save_workspace();
                        this.load_local_queue(target_repo.clone(), window, cx);
                        if active_removed {
                            let (request, file) = this.preferred_review(&target_repo);
                            this.load_review(request, file, window, cx);
                        }
                    }
                    Ok(DeleteBranchResult {
                        deleted: false,
                        unmerged: true,
                    }) => {
                        if let Some(menu) = this.queue.row_menu.as_mut() {
                            menu.confirm = Some(RowMenuConfirm::DeleteBranch { force: true });
                        }
                    }
                    Ok(DeleteBranchResult { deleted: false, .. }) => {
                        this.close_row_menu(window, cx);
                    }
                    Err(error) => {
                        this.close_row_menu(window, cx);
                        this.error = Some(error);
                    }
                }
                cx.notify();
            },
        );
    }

    fn run_queued_pr_action(
        &mut self,
        repo: String,
        url: String,
        action: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.queue.row_menu.as_ref().is_some_and(|m| m.busy) {
            return;
        }
        if let Some(menu) = self.queue.row_menu.as_mut() {
            menu.busy = true;
        }
        cx.notify();

        let target_repo = repo.clone();
        self.rpc(
            "pullRequestAction",
            json!({ "repo": repo, "url": url, "action": { "type": action } }),
            window,
            cx,
            move |this, result, window, cx| {
                this.close_row_menu(window, cx);
                if let Some(value) = this.result(result) {
                    match decode::<PullRequest>(value) {
                        Ok(updated) => this.apply_updated_pull_request(&target_repo, None, updated),
                        Err(error) => this.error = Some(error),
                    }
                }
                cx.notify();
            },
        );
    }

    fn fetch_repo_from_menu(
        &mut self,
        repo: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.as_ref().is_some_and(|r| r.request.repo == repo) {
            self.fetch(window, cx);
            return;
        }
        if self.submitting {
            return;
        }
        let target_repo = repo.clone();
        self.submitting = true;
        cx.notify();
        self.rpc(
            "fetch",
            json!({ "repo": repo }),
            window,
            cx,
            move |this, result, window, cx| {
                this.submitting = false;
                if this.result(result).is_some() {
                    this.refresh_queue(&target_repo, true, window, cx);
                }
                cx.notify();
            },
        );
    }

    pub(super) fn row_action_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let open = self.queue.row_menu.is_some();
        let motion = PopoverMotion::new("row-action-menu-motion", open, window, cx);
        if !motion.visible() {
            return None;
        }
        let menu = self
            .queue
            .row_menu
            .as_ref()
            .or(self.queue.row_menu_closing.as_ref())?;
        let surface = self.render_row_menu_surface(menu, cx);

        if !open {
            return Some(
                deferred(
                    anchored()
                        .position(menu.position)
                        .snap_to_window_with_margin(px(8.))
                        .child(motion.apply_exiting(surface)),
                )
                .with_priority(100)
                .into_any_element(),
            );
        }

        let viewport = window.viewport_size();
        Some(
            deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("row-action-menu-backdrop")
                        .w(viewport.width)
                        .h(viewport.height)
                        .occlude()
                        .track_focus(&self.queue.row_menu_focus)
                        .key_context("SiftPopover")
                        .on_action(cx.listener(|this, _: &ClosePopover, window, cx| {
                            this.close_row_menu(window, cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| this.close_row_menu(window, cx)),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, _, window, cx| this.close_row_menu(window, cx)),
                        )
                        .child(
                            anchored()
                                .position(menu.position)
                                .snap_to_window_with_margin(px(8.))
                                .child(
                                    motion.apply(
                                        surface
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation()
                                            })
                                            .on_mouse_down(MouseButton::Right, |_, _, cx| {
                                                cx.stop_propagation()
                                            }),
                                    ),
                                ),
                        ),
                ),
            )
            .with_priority(100)
            .into_any_element(),
        )
    }

    fn render_row_menu_surface(&self, menu: &RowActionMenu, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = palette();
        let busy = menu.busy;
        let surface = dropdown_surface()
            .id("row-action-menu")
            .debug_selector(|| "row-action-menu".into())
            .w(px(ROW_MENU_WIDTH));

        if let Some(RowMenuConfirm::DeleteBranch { force }) = menu.confirm
            && let RowMenuTarget::LocalBranch { repo, branch, .. } = &menu.target
        {
            let repo = repo.clone();
            let branch_name = branch.name.clone();
            let message = if force {
                format!("“{branch_name}” is not fully merged. Force delete?")
            } else {
                format!("Delete branch “{branch_name}”?")
            };
            let confirm_label = if busy {
                "Deleting…"
            } else if force {
                "Force delete"
            } else {
                "Delete"
            };
            return surface
                .child(
                    div()
                        .px(px(HEADER_PILL_PADDING))
                        .py(px(8.))
                        .whitespace_normal()
                        .child(message),
                )
                .child(popover_divider())
                .child(
                    row()
                        .p(px(DROPDOWN_PADDING))
                        .justify_end()
                        .gap(px(DROPDOWN_PADDING))
                        .child(
                            pill_button("cancel-row-action", "Cancel", None)
                                .debug_selector(|| "cancel-row-action".into())
                                .rounded(px(DROPDOWN_ITEM_RADIUS))
                                .disabled(busy)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_row_menu_confirm(None, cx);
                                })),
                        )
                        .child(
                            pill_button("confirm-row-action", confirm_label, None)
                                .debug_selector(|| "confirm-row-action".into())
                                .rounded(px(DROPDOWN_ITEM_RADIUS))
                                .text_color(rgb(p.danger))
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.delete_local_branch(
                                        repo.clone(),
                                        branch_name.clone(),
                                        force,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                );
        }

        match &menu.target {
            RowMenuTarget::WorkingTree { repo, branch } => {
                let copy_branch =
                    (!branch.is_empty() && branch != "detached HEAD").then(|| branch.clone());
                let refresh_repo = repo.clone();
                let fetch_repo = repo.clone();
                let mut primary = popover_menu_section();
                if let Some(branch) = copy_branch {
                    primary = primary.child(
                        icon_menu_item("row-action-copy-branch", IconName::Copy, "Copy branch name")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(branch.clone()));
                                this.close_row_menu(window, cx);
                            })),
                    );
                }
                primary = primary
                    .child(
                        icon_menu_item("row-action-refresh", IconName::RefreshCw, "Refresh")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_row_menu(window, cx);
                                this.refresh_queue(&refresh_repo, true, window, cx);
                            })),
                    )
                    .child(
                        icon_menu_item("row-action-fetch", IconName::CloudDownload, "Fetch")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_row_menu(window, cx);
                                this.fetch_repo_from_menu(fetch_repo.clone(), window, cx);
                            })),
                    );
                surface.child(primary)
            }

            RowMenuTarget::PullRequest { repo, pr } => {
                let has_url = !pr.url.is_empty();
                let status = pr.status();
                let is_open = matches!(status, PullRequestStatus::Open | PullRequestStatus::Draft);
                let mut primary = popover_menu_section();
                let mut has_primary = false;
                if has_url {
                    has_primary = true;
                    let url = pr.url.clone();
                    primary = primary.child(
                        icon_menu_item(
                            "row-action-open-pr",
                            IconName::ExternalLink,
                            "Open on GitHub",
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.open_url(&url);
                            this.close_row_menu(window, cx);
                        })),
                    );
                    let copy_url = pr.url.clone();
                    primary = primary.child(
                        icon_menu_item("row-action-copy-pr-url", IconName::Copy, "Copy PR URL")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_url.clone()));
                                this.close_row_menu(window, cx);
                            })),
                    );
                }
                if !pr.head_ref_name.is_empty() {
                    has_primary = true;
                    let branch = pr.head_ref_name.clone();
                    primary = primary.child(
                        icon_menu_item(
                            "row-action-copy-branch",
                            IconName::GitBranch,
                            "Copy branch name",
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(branch.clone()));
                            this.close_row_menu(window, cx);
                        })),
                    );
                }
                let closable_tab = self
                    .workspace
                    .project(repo)
                    .and_then(|project| {
                        project.tabs.iter().find(|tab| {
                            !is_custom_base_pr_tab(tab) && pr_tab_number(tab) == Some(pr.number)
                        })
                    })
                    .filter(|_| !is_open || pr.role == PullRequestQueueRole::Opened)
                    .map(|tab| {
                        (
                            tab.id.clone(),
                            self.workspace.active_tab_id.as_deref() == Some(tab.id.as_str()),
                        )
                    });
                let mut menu = surface;
                if has_primary {
                    menu = menu.child(primary);
                }
                if has_url && is_open {
                    let (label, icon, action) = pr_draft_toggle(pr.is_draft);
                    let repo = repo.clone();
                    let url = pr.url.clone();
                    if has_primary {
                        menu = menu.child(popover_divider());
                    }
                    menu = menu.child(
                        popover_menu_section().child(
                            icon_menu_item("row-action-pr-draft-toggle", icon, label)
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.run_queued_pr_action(
                                        repo.clone(),
                                        url.clone(),
                                        action,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                    );
                }
                if let Some((close_id, active)) = closable_tab {
                    if has_primary || (has_url && is_open) {
                        menu = menu.child(popover_divider());
                    }
                    menu = menu.child(
                        popover_menu_section().child(
                            icon_menu_item("row-action-close-tab", IconName::Close, "Close tab")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.close_row_menu(window, cx);
                                    this.workspace_action(
                                        json!({ "type": "closeTab", "id": close_id }),
                                        active,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                    );
                }
                menu
            }

            RowMenuTarget::LocalBranch {
                branch,
                linked_pr_url,
                ..
            } => {
                let branch_name = branch.name.clone();
                let mut primary = popover_menu_section().child(
                    icon_menu_item(
                        "row-action-copy-branch",
                        IconName::Copy,
                        "Copy branch name",
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(branch_name.clone()));
                        this.close_row_menu(window, cx);
                    })),
                );
                if let Some(url) = linked_pr_url.clone().filter(|u| !u.is_empty()) {
                    primary = primary.child(
                        icon_menu_item(
                            "row-action-open-linked-pr",
                            IconName::ExternalLink,
                            "Open PR on GitHub",
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.open_url(&url);
                            this.close_row_menu(window, cx);
                        })),
                    );
                }
                let delete_item = if branch.current {
                    icon_menu_item("row-action-delete-branch", IconName::Trash, "Delete branch")
                } else {
                    danger_menu_item("row-action-delete-branch", IconName::Trash, "Delete branch")
                };
                surface.child(primary).child(popover_divider()).child(
                    popover_menu_section().child(
                        delete_item
                            .disabled(branch.current || busy)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_row_menu_confirm(
                                    Some(RowMenuConfirm::DeleteBranch { force: false }),
                                    cx,
                                );
                            })),
                    ),
                )
            }

            RowMenuTarget::CustomTab { id, label, active } => {
                let copy_label = label.clone();
                let close_id = id.clone();
                let active = *active;
                surface
                    .child(
                        popover_menu_section().child(
                            icon_menu_item("row-action-copy-tab", IconName::Copy, "Copy name")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_label.clone(),
                                    ));
                                    this.close_row_menu(window, cx);
                                })),
                        ),
                    )
                    .child(popover_divider())
                    .child(
                        popover_menu_section().child(
                            icon_menu_item(
                                "row-action-close-tab",
                                IconName::Close,
                                "Close tab",
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_row_menu(window, cx);
                                this.workspace_action(
                                    json!({ "type": "closeTab", "id": close_id }),
                                    active,
                                    window,
                                    cx,
                                );
                            })),
                        ),
                    )
            }

            RowMenuTarget::Repo {
                repo,
                is_active,
                ..
            } => {
                let fetch_repo = repo.clone();
                let copy_path = repo.clone();
                let remove_repo = repo.clone();
                let is_active = *is_active;
                surface
                    .child(
                        popover_menu_section()
                            .child(
                                icon_menu_item(
                                    "row-action-fetch-repo",
                                    IconName::CloudDownload,
                                    "Fetch",
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.close_row_menu(window, cx);
                                    this.close_repo_switcher(window, cx);
                                    this.fetch_repo_from_menu(fetch_repo.clone(), window, cx);
                                })),
                            )
                            .child(
                                icon_menu_item(
                                    "row-action-copy-repo-path",
                                    IconName::Copy,
                                    "Copy path",
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        copy_path.clone(),
                                    ));
                                    this.close_row_menu(window, cx);
                                    this.close_repo_switcher(window, cx);
                                })),
                            ),
                    )
                    .child(popover_divider())
                    .child(
                        popover_menu_section().child(
                            danger_menu_item(
                                "row-action-remove-repo",
                                IconName::FolderMinus,
                                "Remove from sidebar",
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_row_menu(window, cx);
                                this.close_repo_switcher(window, cx);
                                this.workspace_action(
                                    json!({ "type": "removeProject", "repo": remove_repo }),
                                    is_active,
                                    window,
                                    cx,
                                );
                            })),
                        ),
                    )
            }
        }
    }

    fn preferred_review(&self, repo: &str) -> (ReviewRequest, Option<String>) {
        self.workspace
            .project_preferred_tab(repo)
            .map(|tab| (tab.request.clone(), tab.file.clone()))
            .unwrap_or_else(|| (ReviewRequest::working_tree(repo.to_owned()), None))
    }

    pub(super) fn switch_repo(
        &mut self,
        repo: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_repo_switcher(window, cx);
        self.dismiss_queue_hover_card(cx);
        self.queue
            .filter_input
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.queue.scroll = UniformListScrollHandle::default();
        let (request, file) = self.preferred_review(&repo);
        self.ensure_queue_loaded(&repo, window, cx);
        self.load_review(request, file, window, cx);
    }

    pub(super) fn open_queued_pr(
        &mut self,
        repo: String,
        pr: PullRequestQueueItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if matches!(
            pr.status(),
            PullRequestStatus::Merged | PullRequestStatus::Closed
        ) && let Some(tab) = self.workspace.project(&repo).and_then(|project| {
            project.tabs.iter().find(|tab| {
                !is_custom_base_pr_tab(tab) && pr_tab_number(tab) == Some(pr.number)
            })
        }) {
            let request = tab.request.clone();
            let file = tab.file.clone();
            self.load_review(request, file, window, cx);
            return;
        }
        if self.loading
            || self.submitting
            || self.workspace_busy
            || self.queue.importing_pr.is_some()
        {
            return;
        }
        let pr_number = pr.number;
        let value = if pr.url.is_empty() {
            pr.number.to_string()
        } else {
            pr.url.clone()
        };
        self.error = None;
        self.queue.importing_pr = Some((repo.clone(), pr_number));
        let target_repo = repo.clone();
        cx.notify();

        self.rpc(
            "pr",
            json!({ "repo": repo, "value": value }),
            window,
            cx,
            move |this, result, window, cx| {
                if this.queue.importing_pr.as_ref() == Some(&(target_repo, pr_number)) {
                    this.queue.importing_pr = None;
                }
                if let Some(value) = this.result(result) {
                    match decode::<ReviewRequest>(value) {
                        Ok(request) => this.load_review(request, None, window, cx),
                        Err(error) => this.error = Some(error),
                    }
                }
            },
        );
    }

    pub(super) fn open_queued_branch(
        &mut self,
        repo: String,
        branch_ref: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let saved_file = self
            .workspace
            .project(&repo)
            .and_then(|project| {
                project.tabs.iter().find(|tab| {
                    tab.kind == TabKind::Branch
                        && tab.request.head.as_deref() == Some(branch_ref.as_str())
                })
            })
            .and_then(|tab| tab.file.clone());

        self.load_review(
            ReviewRequest {
                repo,
                head: Some(branch_ref),
                mode: Some("branch".into()),
                ..Default::default()
            },
            saved_file,
            window,
            cx,
        );
    }

    fn is_working_tree_active(&self, repo: &str) -> bool {
        if let Some(tab) = self.workspace.active_tab() {
            return tab.kind == TabKind::Current && tab.request.repo == repo;
        }
        self.review.as_ref().is_some_and(|review| {
            review.request.repo == repo && review.request.mode.as_deref() == Some("working")
        })
    }

    pub(super) fn is_pr_active(&self, repo: &str, pr_number: usize) -> bool {
        if let Some(tab) = self.workspace.active_tab()
            && tab.request.repo == repo
            && !is_custom_base_pr_tab(tab)
            && pr_tab_number(tab) == Some(pr_number)
        {
            return true;
        }
        self.review.as_ref().is_some_and(|review| {
            review.request.repo == repo
                && review.request.mode.as_deref() != Some("working")
                && !is_custom_base_pr_request(&review.request)
                && review
                    .pull_request
                    .as_ref()
                    .is_some_and(|pr| pr.number == pr_number)
                && review
                    .request
                    .head
                    .as_deref()
                    .is_some_and(|head| head.starts_with("refs/sift/"))
        })
    }

    fn is_branch_active(&self, repo: &str, branch: &LocalBranchItem) -> bool {
        let head = self
            .workspace
            .active_tab()
            .filter(|tab| tab.request.repo == repo && tab.kind == TabKind::Branch)
            .and_then(|tab| tab.request.head.as_deref())
            .or_else(|| {
                self.review
                    .as_ref()
                    .filter(|review| {
                        review.request.repo == repo
                            && review.request.mode.as_deref() == Some("branch")
                    })
                    .and_then(|review| review.request.head.as_deref())
            });
        head.is_some_and(|head| head == branch.ref_name || head == branch.name)
    }

    fn render_repo_switcher(
        &self,
        active_project: &Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette();
        let open = self.queue.repo_switcher_open;
        let animated = AnimatedPopover::new("repo-switcher-popover", open, window, cx);
        let active_repo = active_project.repo.clone();

        let content = animated.visible().then(|| {
            let mut list = popover_menu_section();
            for project in &self.workspace.projects {
                let repo = project.repo.clone();
                let switch_repo = repo.clone();
                let is_active = active_repo == repo;
                let hover_group = SharedString::from(format!("switcher-repo-{repo}"));
                let row_selector = hover_group.clone();
                let target = RowMenuTarget::Repo {
                    repo: repo.clone(),
                    name: project.name.clone(),
                    is_active,
                };
                let menu_open = self.queue.is_row_menu_open_for(&target);
                let right_click_target = target.clone();
                let more_id = SharedString::from(format!("repo-actions-{repo}"));
                let more_selector = more_id.clone();

                list = list.child(
                    menu_row_surface(row().id(hover_group.clone()), is_active)
                        .debug_selector(move || row_selector.to_string())
                        .group(hover_group.clone())
                        .h(px(HEADER_PILL_HEIGHT))
                        .gap(px(2.))
                        .pr(px(2.))
                        .when(!is_active && menu_open, |d| d.bg(rgb(p.hover)))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.open_row_menu(
                                    right_click_target.clone(),
                                    event.position,
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .child(
                            BaseButton::new(SharedString::from(format!("switch-to-{repo}")))
                                .h_full()
                                .flex_1()
                                .min_w_0()
                                .pl(px(DROPDOWN_ITEM_PADDING))
                                .pr(px(2.))
                                .justify_start()
                                .text_left()
                                .gap(px(6.))
                                .rounded(px(DROPDOWN_ITEM_RADIUS))
                                .focus_visible(|d| d.border_1().border_color(rgb(palette().focus)))
                                .aria_selected(is_active)
                                .accessibility_label(format!("Switch to {}", project.name))
                                .child(menu_check_slot(is_active))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(project.name.clone()),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.switch_repo(switch_repo.clone(), window, cx);
                                })),
                        )
                        .child(
                            icon_button(
                                more_id,
                                format!("Actions for {}", project.name),
                                IconName::Ellipsis,
                            )
                            .debug_selector(move || more_selector.to_string())
                            .size(px(19.))
                            .rounded(px(DROPDOWN_ITEM_RADIUS))
                            .selected(menu_open)
                            .aria_expanded(menu_open)
                            .when(!menu_open, |d| {
                                d.invisible().group_hover(hover_group, |d| d.visible())
                            })
                            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                                this.toggle_row_menu(target.clone(), event.position(), window, cx);
                            })),
                        ),
                );
            }

            // `gpui_kit::base::Popup` clamps popups to an 8px window margin,
            // pushing the menu rightward from the sidebar's `UI_SPACING` inset.
            const POPUP_WINDOW_MARGIN: f32 = 8.;
            dropdown_surface()
                .id("repo-switcher-menu")
                .debug_selector(|| "repo-switcher-menu".into())
                .relative()
                .left(px(-(POPUP_WINDOW_MARGIN - UI_SPACING).round()))
                .w(px(SIDEBAR_WIDTH - UI_SPACING * 2. - 1.))
                .child(
                    div()
                        .id("repo-switcher-list")
                        .max_h(px(240.))
                        .overflow_y_scroll()
                        .child(list),
                )
                .child(popover_divider())
                .child(
                    popover_menu_section().child(
                        menu_item("switcher-open-repo", false)
                            .debug_selector(|| "switcher-open-repo".into())
                            .accessibility_label("Open repository…")
                            .child(
                                Icon::new(IconName::FolderPlus)
                                    .size(px(PILL_ICON_SIZE))
                                    .flex_shrink_0()
                                    .text_color(rgb(p.muted)),
                            )
                            .child("Open repository…")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.close_repo_switcher(window, cx);
                                this.pick_folder(window, cx);
                            })),
                    ),
                )
        });

        let trigger_label = active_project.name.clone();
        let this = cx.entity().downgrade();

        let trigger = icon_dropdown_pill_button(
            "repo-switcher-trigger",
            trigger_label.clone(),
            Icon::new(IconName::FolderGit2)
                .size(px(PILL_ICON_SIZE))
                .flex_shrink_0()
                .text_color(rgb(p.muted)),
            open,
        )
        .debug_selector(|| "repo-switcher-trigger".into())
        .w_full()
        .min_w_0()
        .accessibility_label(format!("Repository: {trigger_label}"));

        let popover = Popover::new("repo-switcher-popover")
            .w_full()
            .min_w_0()
            .track_focus(&self.queue.repo_switcher_focus)
            .on_open_change(move |is_open, window, cx| {
                _ = this.update(cx, |this, cx| {
                    if *is_open {
                        if this.branch_popover.is_open() {
                            this.close_branch_popover(window, cx);
                        }
                        this.close_row_menu(window, cx);
                        this.queue.repo_switcher_open = true;
                        cx.notify();
                    } else if !this.queue.has_repo_row_menu() {
                        this.close_repo_switcher(window, cx);
                    }
                });
            })
            .trigger(trigger);

        animated
            .render(popover, content)
            .flex_1()
            .min_w_0()
            .into_any_element()
    }

    fn section_header(
        &self,
        id: &'static str,
        title: &'static str,
        count: Option<usize>,
        collapsed: bool,
        on_toggle: impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) + 'static,
        trailing: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette();
        row()
            .w_full()
            .min_w_0()
            .h(px(LIST_ROW_HEIGHT))
            .gap(px(UI_SPACING))
            .child(
                BaseButton::new(id)
                    .debug_selector(move || id.to_string())
                    .flex_1()
                    .min_w_0()
                    .h(px(HEADER_PILL_HEIGHT))
                    .px(px(HEADER_PILL_PADDING))
                    .justify_start()
                    .gap(px(6.))
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(rgba(0x00000000))
                    .hover(|d| d.bg(rgb(palette().hover)))
                    .focus_visible(|d| d.border_color(rgb(palette().focus)))
                    .aria_expanded(!collapsed)
                    .child(
                        Icon::new(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .size(px(PILL_ICON_SIZE))
                        .flex_shrink_0()
                        .text_color(rgb(p.muted)),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.muted))
                            .child(title),
                    )
                    .when_some(count, |d, count| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.muted))
                                .child(count.to_string()),
                        )
                    })
                    .on_click(cx.listener(on_toggle)),
            )
            .when_some(trailing, |d, el| d.child(el))
    }

    fn queue_entries(&self, project: &Project, query: &str) -> Vec<QueueEntry> {
        let repo = &project.repo;
        let local = self.queue.local.get(repo);
        let local_loading = self.queue.local_loading.contains(repo);
        let prs = self.queue.pull_requests.get(repo);
        let prs_loading = self.queue.pull_requests_loading.contains(repo);

        let filtering = !query.is_empty();
        let mut entries = Vec::new();

        // 1. Working tree section.
        let current_tab = project.tabs.iter().find(|t| t.kind == TabKind::Current);
        let working_item = local
            .map(|q| q.working_tree.clone())
            .unwrap_or_else(|| {
                let branch = current_tab
                    .and_then(|t| t.label.strip_prefix("Working tree · "))
                    .unwrap_or("Working tree")
                    .to_string();
                WorkingTreeQueueItem {
                    branch,
                    sha: current_tab
                        .and_then(|t| t.head_sha.clone())
                        .unwrap_or_default(),
                    ..Default::default()
                }
            });
        if matches_filter(query, &["working tree", &working_item.branch]) {
            entries.push(QueueEntry::WorkingTreeHeader);
            entries.push(QueueEntry::WorkingTree {
                item: working_item,
                request: current_tab
                    .map(|t| t.request.clone())
                    .unwrap_or_else(|| ReviewRequest::working_tree(repo.clone())),
                file: current_tab.and_then(|t| t.file.clone()),
                default_base: local.map(|q| q.default_base.clone()),
                tip_branch: local.and_then(|q| q.branches.iter().find(|b| b.current).cloned()),
            });
        }

        // 2. Pull requests section (authored by me + review requested + opened PR).
        let pr_items: Vec<PullRequestQueueItem> = self
            .visible_pull_requests(project)
            .into_iter()
            .filter(|pr| {
                let number_tag = format!("#{}", pr.number);
                let role_text = match pr.role {
                    PullRequestQueueRole::Authored => "mine authored",
                    PullRequestQueueRole::ReviewRequested => "review requested",
                    PullRequestQueueRole::Both => "mine review requested",
                    PullRequestQueueRole::Opened => "",
                };
                let status_text = match pr.status() {
                    PullRequestStatus::Open => "open",
                    PullRequestStatus::Draft => "draft",
                    PullRequestStatus::Merged => "merged",
                    PullRequestStatus::Closed => "closed",
                };
                matches_filter(
                    query,
                    &[
                        &pr.title,
                        &number_tag,
                        &pr.author,
                        &pr.head_ref_name,
                        &pr.base_ref_name,
                        role_text,
                        status_text,
                    ],
                )
            })
            .collect();
        if !filtering || !pr_items.is_empty() {
            entries.push(QueueEntry::SectionHeader {
                section: QueueSection::PullRequests,
                count: (prs.is_some() || !pr_items.is_empty()).then_some(pr_items.len()),
                prs_loading,
            });
            if filtering || !self.queue.prs_collapsed {
                if prs_loading && prs.is_none() && pr_items.is_empty() {
                    entries.push(QueueEntry::StatusMessage("Loading pull requests…".into()));
                } else if let Some(reason) = prs
                    .and_then(|queue| queue.unavailable_reason.as_ref())
                    .filter(|_| pr_items.is_empty())
                {
                    entries.push(QueueEntry::StatusMessage(reason.clone().into()));
                } else if pr_items.is_empty() {
                    entries.push(QueueEntry::StatusMessage(
                        "No open PRs in your queue.".into(),
                    ));
                } else {
                    for pr in pr_items {
                        entries.push(QueueEntry::PullRequest { pr });
                    }
                }
            }
        }

        // 3. Local branches section.
        let default_base = local
            .map(|q| q.default_base.clone())
            .unwrap_or_else(|| "main".into());
        let branch_items: Vec<LocalBranchItem> = local
            .map(|queue| {
                visible_local_branches(queue)
                    .into_iter()
                    .filter(|branch| {
                        matches_filter(query, &[&branch.name, &branch.subject, &branch.author])
                    })
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        if !filtering || !branch_items.is_empty() {
            entries.push(QueueEntry::SectionHeader {
                section: QueueSection::LocalBranches,
                count: local.map(|_| branch_items.len()),
                prs_loading: false,
            });
            if filtering || !self.queue.branches_collapsed {
                if local_loading && local.is_none() {
                    entries.push(QueueEntry::StatusMessage("Loading branches…".into()));
                } else if branch_items.is_empty() {
                    entries.push(QueueEntry::StatusMessage(
                        "No local branches ahead of base.".into(),
                    ));
                } else {
                    for (index, branch) in branch_items.into_iter().enumerate() {
                        let linked_pr = prs
                            .and_then(|q| q.items.iter().find(|pr| pr.head_ref_name == branch.name))
                            .cloned();
                        entries.push(QueueEntry::LocalBranch {
                            index,
                            branch,
                            default_base: default_base.clone(),
                            linked_pr,
                        });
                    }
                }
            }
        }

        // 4. Custom comparisons (manually opened diffs or PRs with custom bases).
        let custom: Vec<ReviewTab> = custom_tabs(project, local)
            .into_iter()
            .filter(|tab| matches_filter(query, &[&tab.label]))
            .cloned()
            .collect();
        if !custom.is_empty() {
            entries.push(QueueEntry::SectionHeader {
                section: QueueSection::Custom,
                count: Some(custom.len()),
                prs_loading: false,
            });
            if filtering || !self.queue.custom_collapsed {
                for tab in custom {
                    entries.push(QueueEntry::CustomTab(tab));
                }
            }
        }

        if filtering && entries.is_empty() {
            entries.push(QueueEntry::StatusMessage(
                format!("No matches for “{query}”").into(),
            ));
        }

        entries
    }

    fn render_queue_entry(
        &self,
        repo: &str,
        entry: &QueueEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        #[cfg(test)]
        {
            *self.queue.rows_rendered.borrow_mut() += 1;
        }

        let p = palette();
        let inner: AnyElement = match entry {
            QueueEntry::WorkingTreeHeader => div()
                .w_full()
                .h(px(LIST_ROW_HEIGHT))
                .px(px(HEADER_PILL_PADDING + 1.))
                .flex()
                .items_center()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(p.muted))
                .child("Working tree")
                .into_any_element(),

            QueueEntry::WorkingTree {
                item,
                request,
                file,
                default_base,
                tip_branch,
            } => {
                let wt_active = self.is_working_tree_active(repo);
                let wt_label = checkout_label(&item.branch, &item.sha);
                let hover_group: SharedString = "queue-working-tree-row".into();
                let menu_target = RowMenuTarget::WorkingTree {
                    repo: repo.to_string(),
                    branch: item.branch.clone(),
                };
                let menu_open = self.queue.is_row_menu_open_for(&menu_target);
                let right_click_target = menu_target.clone();
                let wt_trailing = item.dirty.then(|| {
                    div()
                        .px(px(5.))
                        .py(px(1.))
                        .rounded(px(4.))
                        .bg(rgb(p.surface))
                        .border_1()
                        .border_color(rgb(p.border))
                        .text_size(px(10.))
                        .line_height(px(12.))
                        .text_color(rgb(p.blue))
                        .flex_shrink_0()
                        .when(menu_open, |d| d.invisible())
                        .when(!menu_open, |d| {
                            d.group_hover(hover_group.clone(), |d| d.invisible())
                        })
                        .child(format!("{}", item.changed_files))
                        .into_any_element()
                });
                let wt_request = request.clone();
                let wt_file = file.clone();
                let wt_hover_item = item.clone();
                let wt_default_base = default_base.clone();
                let wt_tip_branch = tip_branch.clone();

                queue_hover_trigger(
                    format!("queue-wt-{repo}"),
                    queue_row(hover_group.clone(), wt_active)
                        .debug_selector(|| "queue-working-tree-row".into())
                        .group(hover_group.clone())
                        .when(!wt_active && menu_open, |d| d.bg(rgb(p.hover)))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.open_row_menu(
                                    right_click_target.clone(),
                                    event.position,
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .child(
                            queue_row_button(
                                "queue-working-tree",
                                wt_label,
                                Icon::new(IconName::MonitorDot)
                                    .size(px(14.))
                                    .flex_shrink_0()
                                    .text_color(rgb(if item.dirty { p.blue } else { p.muted })),
                                wt_trailing,
                            )
                            .aria_selected(wt_active)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.load_review(wt_request.clone(), wt_file.clone(), window, cx);
                            })),
                        )
                        .child(row_more_button(
                            "queue-working-tree-actions",
                            "Working tree actions",
                            hover_group,
                            wt_active,
                            menu_open,
                            menu_target,
                            cx,
                        )),
                    HoverCardData::WorkingTree {
                        item: wt_hover_item,
                        default_base: wt_default_base,
                        tip_branch: wt_tip_branch,
                    },
                    cx,
                )
            }

            QueueEntry::SectionHeader {
                section,
                count,
                prs_loading,
            } => match section {
                QueueSection::PullRequests => {
                    let refresh_repo = repo.to_string();
                    self.section_header(
                        "section-pull-requests",
                        "Pull requests",
                        *count,
                        self.queue.prs_collapsed,
                        |this, _, _, cx| {
                            this.queue.prs_collapsed = !this.queue.prs_collapsed;
                            cx.notify();
                        },
                        Some(
                            icon_pill_button(
                                "refresh-pr-queue",
                                "Refresh pull requests",
                                IconName::RefreshCw,
                            )
                            .disabled(*prs_loading)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.load_pull_request_queue(refresh_repo.clone(), window, cx);
                            }))
                            .into_any_element(),
                        ),
                        cx,
                    )
                    .into_any_element()
                }
                QueueSection::LocalBranches => self
                    .section_header(
                        "section-local-branches",
                        "Local branches",
                        *count,
                        self.queue.branches_collapsed,
                        |this, _, _, cx| {
                            this.queue.branches_collapsed = !this.queue.branches_collapsed;
                            cx.notify();
                        },
                        None,
                        cx,
                    )
                    .into_any_element(),
                QueueSection::Custom => self
                    .section_header(
                        "section-custom",
                        "Custom",
                        *count,
                        self.queue.custom_collapsed,
                        |this, _, _, cx| {
                            this.queue.custom_collapsed = !this.queue.custom_collapsed;
                            cx.notify();
                        },
                        None,
                        cx,
                    )
                    .into_any_element(),
            },

            QueueEntry::StatusMessage(text) => div()
                .debug_selector(|| "queue-status-message".into())
                .w_full()
                .h(px(LIST_ROW_HEIGHT))
                .px(px(8.))
                .flex()
                .items_center()
                .text_size(px(11.))
                .text_color(rgb(p.muted))
                .child(div().min_w_0().truncate().child(text.clone()))
                .into_any_element(),

            QueueEntry::PullRequest { pr } => {
                let pr_active = self.is_pr_active(repo, pr.number);
                let importing =
                    self.queue.importing_pr.as_ref() == Some(&(repo.to_string(), pr.number));
                let status = pr.status();
                let is_open = matches!(status, PullRequestStatus::Open | PullRequestStatus::Draft);
                let (icon_name, icon_color) = match status {
                    PullRequestStatus::Merged => (IconName::GitMerge, p.purple),
                    PullRequestStatus::Closed => (IconName::GitPullRequestClosed, p.danger),
                    PullRequestStatus::Draft => (IconName::GitPullRequestDraft, p.muted),
                    PullRequestStatus::Open
                        if pr.role == PullRequestQueueRole::ReviewRequested =>
                    {
                        (IconName::GitPullRequestArrow, p.blue)
                    }
                    PullRequestStatus::Open => (IconName::GitPullRequest, p.success),
                };
                let status_badge = match status {
                    PullRequestStatus::Merged => Some(("Merged", p.purple)),
                    PullRequestStatus::Closed => Some(("Closed", p.danger)),
                    PullRequestStatus::Open | PullRequestStatus::Draft => None,
                };
                let pr_number = pr.number;
                let row_id = SharedString::from(format!("queue-pr-row-{pr_number}"));
                let row_selector = row_id.clone();
                let menu_target = RowMenuTarget::PullRequest {
                    repo: repo.to_string(),
                    pr: pr.clone(),
                };
                let menu_open = self.queue.is_row_menu_open_for(&menu_target);
                let right_click_target = menu_target.clone();
                let trailing = row()
                    .gap(px(4.))
                    .flex_shrink_0()
                    .when(menu_open, |d| d.invisible())
                    .when(!menu_open, |d| {
                        d.group_hover(row_id.clone(), |d| d.invisible())
                    })
                    .when(
                        is_open && pr.role == PullRequestQueueRole::ReviewRequested && !importing,
                        |d| {
                            d.child(
                                div()
                                    .size(px(6.))
                                    .rounded_full()
                                    .bg(rgb(p.blue))
                                    .flex_shrink_0(),
                            )
                        },
                    )
                    .when_some(status_badge.filter(|_| !importing), |d, (label, color)| {
                        d.child(
                            div()
                                .debug_selector(move || format!("queue-pr-status-{pr_number}"))
                                .px(px(5.))
                                .py(px(1.))
                                .rounded(px(4.))
                                .bg(rgb(p.surface))
                                .border_1()
                                .border_color(rgb(p.border))
                                .text_size(px(10.))
                                .line_height(px(12.))
                                .text_color(rgb(color))
                                .flex_shrink_0()
                                .child(label),
                        )
                    })
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(rgb(p.muted))
                            .child(if importing {
                                "…".to_string()
                            } else {
                                format!("#{}", pr.number)
                            }),
                    )
                    .into_any_element();

                let click_repo = repo.to_string();
                let click_pr = pr.clone();
                let hover_pr = pr.clone();

                queue_hover_trigger(
                    format!("queue-pr-{repo}-{pr_number}"),
                    queue_row(row_id.clone(), pr_active)
                        .debug_selector(move || row_selector.to_string())
                        .group(row_id.clone())
                        .when(!pr_active && menu_open, |d| d.bg(rgb(p.hover)))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.open_row_menu(
                                    right_click_target.clone(),
                                    event.position,
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .child(
                            queue_row_button(
                                SharedString::from(format!("queue-pr-btn-{pr_number}")),
                                pr.title.clone(),
                                Icon::new(icon_name)
                                    .size(px(14.))
                                    .flex_shrink_0()
                                    .text_color(rgb(icon_color)),
                                Some(trailing),
                            )
                            .disabled(importing)
                            .aria_selected(pr_active)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_queued_pr(
                                    click_repo.clone(),
                                    click_pr.clone(),
                                    window,
                                    cx,
                                );
                            })),
                        )
                        .child(row_more_button(
                            SharedString::from(format!("queue-pr-actions-{pr_number}")),
                            format!("Actions for PR #{pr_number}"),
                            row_id,
                            pr_active,
                            menu_open,
                            menu_target,
                            cx,
                        )),
                    HoverCardData::PullRequest { pr: hover_pr },
                    cx,
                )
            }

            QueueEntry::LocalBranch {
                index,
                branch,
                default_base,
                linked_pr,
            } => {
                let branch_active = self.is_branch_active(repo, branch);
                let row_id = SharedString::from(format!("queue-branch-row-{index}"));
                let row_selector = row_id.clone();
                let menu_target = RowMenuTarget::LocalBranch {
                    repo: repo.to_string(),
                    branch: branch.clone(),
                    linked_pr_url: linked_pr.as_ref().map(|pr| pr.url.clone()),
                };
                let menu_open = self.queue.is_row_menu_open_for(&menu_target);
                let right_click_target = menu_target.clone();
                let trailing = if branch.ahead > 0 || linked_pr.is_some() {
                    Some(
                        row()
                            .gap(px(4.))
                            .flex_shrink_0()
                            .when(menu_open, |d| d.invisible())
                            .when(!menu_open, |d| {
                                d.group_hover(row_id.clone(), |d| d.invisible())
                            })
                            .when_some(linked_pr.as_ref(), |d, pr| {
                                d.child(
                                    div()
                                        .text_size(px(10.))
                                        .text_color(rgb(p.muted))
                                        .child(format!("#{}", pr.number)),
                                )
                            })
                            .when(branch.ahead > 0, |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(rgb(p.muted))
                                        .child(format!("+{}", branch.ahead)),
                                )
                            })
                            .into_any_element(),
                    )
                } else {
                    None
                };

                let click_repo = repo.to_string();
                let click_ref = branch.ref_name.clone();
                let hover_branch = branch.clone();
                let hover_base = default_base.clone();
                let hover_pr = linked_pr.clone();

                queue_hover_trigger(
                    format!("queue-branch-{repo}-{}", branch.name),
                    queue_row(row_id.clone(), branch_active)
                        .debug_selector(move || row_selector.to_string())
                        .group(row_id.clone())
                        .when(!branch_active && menu_open, |d| d.bg(rgb(p.hover)))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.open_row_menu(
                                    right_click_target.clone(),
                                    event.position,
                                    window,
                                    cx,
                                );
                            }),
                        )
                        .child(
                            queue_row_button(
                                SharedString::from(format!("queue-branch-btn-{index}")),
                                branch.name.clone(),
                                Icon::new(IconName::GitBranch)
                                    .size(px(14.))
                                    .flex_shrink_0()
                                    .text_color(rgb(if branch.current {
                                        p.text
                                    } else {
                                        p.muted
                                    })),
                                trailing,
                            )
                            .aria_selected(branch_active)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_queued_branch(
                                    click_repo.clone(),
                                    click_ref.clone(),
                                    window,
                                    cx,
                                );
                            })),
                        )
                        .child(row_more_button(
                            SharedString::from(format!("queue-branch-actions-{index}")),
                            format!("Actions for {}", branch.name),
                            row_id,
                            branch_active,
                            menu_open,
                            menu_target,
                            cx,
                        )),
                    HoverCardData::LocalBranch {
                        branch: hover_branch,
                        default_base: hover_base,
                        linked_pr: hover_pr,
                    },
                    cx,
                )
            }

            QueueEntry::CustomTab(tab) => {
                let id = tab.id.clone();
                let active = self.workspace.active_tab_id.as_ref() == Some(&tab.id);
                let request = tab.request.clone();
                let file = tab.file.clone();
                let hover_group = SharedString::from(format!("review-row-{id}"));
                let menu_target = RowMenuTarget::CustomTab {
                    id: id.clone(),
                    label: tab.label.clone(),
                    active,
                };
                let menu_open = self.queue.is_row_menu_open_for(&menu_target);
                let right_click_target = menu_target.clone();
                let icon = if tab.kind == TabKind::Pr {
                    IconName::GitPullRequest
                } else {
                    IconName::GitCompare
                };

                queue_row(hover_group.clone(), active)
                    .group(hover_group.clone())
                    .when(!active && menu_open, |d| d.bg(rgb(p.hover)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.open_row_menu(
                                right_click_target.clone(),
                                event.position,
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(
                        queue_row_button(
                            SharedString::from(format!("tab-{id}")),
                            tab.label.clone(),
                            Icon::new(icon)
                                .size(px(14.))
                                .flex_shrink_0()
                                .text_color(rgb(p.muted)),
                            None,
                        )
                        .aria_selected(active)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.load_review(request.clone(), file.clone(), window, cx)
                        })),
                    )
                    .child(row_more_button(
                        SharedString::from(format!("tab-actions-{id}")),
                        format!("Actions for {}", tab.label),
                        hover_group,
                        active,
                        menu_open,
                        menu_target,
                        cx,
                    ))
                    .into_any_element()
            }
        };

        // Include the gap in the fixed row height so uniform_list viewport calculations stay exact.
        div()
            .w_full()
            .h(px(QUEUE_ROW_STRIDE))
            .pb(px(2.))
            .child(inner)
            .into_any_element()
    }

    pub(super) fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette();
        let active_project = self.workspace.active_project().cloned();

        let footer = row()
            .id("sidebar-footer")
            .debug_selector(|| "sidebar-footer".into())
            .h(px(HEADER_PILL_HEIGHT + UI_SPACING * 2.))
            .flex_shrink_0()
            .px(px(UI_SPACING))
            .justify_end()
            .border_t_1()
            .border_color(rgb(p.border))
            .child(self.settings_button(cx));

        let Some(project) = active_project else {
            let empty_repo_trigger = row()
                .h(px(HEADER_PILL_HEIGHT + UI_SPACING * 2.))
                .flex_shrink_0()
                .px(px(UI_SPACING))
                .child(
                    pill_surface(BaseButton::new("add-project"))
                        .debug_selector(|| "add-project".into())
                        .flex_1()
                        .min_w_0()
                        .px(px(8.))
                        .justify_start()
                        .gap(px(6.))
                        .focus_visible(|d| d.border_color(rgb(p.focus)))
                        .accessibility_label("Open repository")
                        .with_shortcut_tooltip("Open repository", &OpenProject, "Sift")
                        .child(
                            Icon::new(IconName::FolderPlus)
                                .size(px(PILL_ICON_SIZE))
                                .flex_shrink_0()
                                .text_color(rgb(p.muted)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(rgb(p.muted))
                                .child("Open repository…"),
                        )
                        .child(
                            Icon::new(IconName::Plus)
                                .size(px(12.))
                                .flex_shrink_0()
                                .text_color(rgb(p.muted)),
                        )
                        .on_click(
                            cx.listener(|this, _, window, cx| this.pick_folder(window, cx)),
                        ),
                );

            return column()
                .id("project-sidebar")
                .debug_selector(|| "project-sidebar".into())
                .relative()
                .track_focus(&self.sidebar_focus)
                .w(px(SIDEBAR_WIDTH))
                .h_full()
                .flex_shrink_0()
                .bg(rgb(p.panel))
                .border_r_1()
                .border_color(rgb(p.border))
                .child(
                    div().absolute().inset_0().child(
                        empty_state_action(
                            div()
                                .debug_selector(|| "sidebar-empty-label".into())
                                .child("No repositories"),
                            div().h(px(HEADER_PILL_HEIGHT)),
                        )
                        .debug_selector(|| "sidebar-empty".into()),
                    ),
                )
                .child(empty_repo_trigger)
                .child(div().flex_1())
                .child(footer)
                .into_any_element();
        };

        let header = row()
            .h(px(HEADER_PILL_HEIGHT + UI_SPACING * 2.))
            .flex_shrink_0()
            .px(px(UI_SPACING))
            .gap(px(UI_SPACING))
            .child(self.render_repo_switcher(&project, window, cx))
            .child(self.render_branch_popover(&project.repo, &project.name, window, cx));

        let repo = project.repo.clone();
        let query = self.queue.filter_query(cx);
        let entries = Rc::new(self.queue_entries(&project, &query));
        let count = entries.len();

        let filter_bar = row()
            .flex_shrink_0()
            .px(px(UI_SPACING))
            .pb(px(UI_SPACING))
            .child(
                row()
                    .debug_selector(|| "queue-filter-bar".into())
                    .flex_1()
                    .min_w_0()
                    .h(px(26.))
                    .px(px(7.))
                    .gap(px(5.))
                    .rounded(px(CONTROL_RADIUS))
                    .bg(rgb(p.bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .child(
                        Icon::new(IconName::Search)
                            .size(px(12.))
                            .flex_shrink_0()
                            .text_color(rgb(p.muted)),
                    )
                    .child(
                        Input::new(&self.queue.filter_input)
                            .id("queue-filter-input")
                            .small()
                            .appearance(false)
                            .h(px(22.))
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.))
                            .aria_label("Filter pull requests and branches"),
                    )
                    .when(!query.is_empty(), |d| {
                        d.child(
                            icon_button("clear-queue-filter", "Clear filter", IconName::Close)
                                .size(px(18.))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.queue.filter_input.update(cx, |input, cx| {
                                        input.set_value("", window, cx)
                                    });
                                    cx.notify();
                                })),
                        )
                    }),
            );

        let list = div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .px(px(UI_SPACING))
            .pb(px(UI_SPACING))
            .child(
                uniform_list(
                    "review-queue-scroll",
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|index| {
                                this.render_queue_entry(&repo, &entries[index], cx)
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .track_scroll(&self.queue.scroll),
            );

        column()
            .id("project-sidebar")
            .debug_selector(|| "project-sidebar".into())
            .relative()
            .track_focus(&self.sidebar_focus)
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(p.panel))
            .border_r_1()
            .border_color(rgb(p.border))
            .child(header)
            .child(filter_bar)
            .child(list)
            .child(footer)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LocalBranchItem, LocalQueue, Project, ReviewRequest, ReviewTab, TabKind, custom_tabs,
        is_custom_base_pr_tab, matches_filter, visible_local_branches,
    };

    #[test]
    fn filter_matches_multi_token_case_insensitively() {
        assert!(matches_filter("", &["anything"]));
        assert!(matches_filter("  ", &["anything"]));
        assert!(matches_filter("fix #42", &["Fix sidebar", "#42"]));
        assert!(matches_filter("ALICE draft", &["alice", "draft"]));
        assert!(!matches_filter("alice open", &["alice", "draft"]));
    }

    #[test]
    fn default_branch_with_no_commits_ahead_is_hidden_from_local_branches() {
        let queue = LocalQueue {
            repo: "/repo".into(),
            default_base: "origin/main".into(),
            working_tree: Default::default(),
            branches: vec![
                LocalBranchItem {
                    name: "main".into(),
                    is_default: true,
                    ahead: 0,
                    ..Default::default()
                },
                LocalBranchItem {
                    name: "agent/task".into(),
                    is_default: false,
                    ahead: 2,
                    ..Default::default()
                },
            ],
        };
        let names: Vec<_> = visible_local_branches(&queue)
            .into_iter()
            .map(|b| b.name.as_str())
            .collect();
        assert_eq!(names, vec!["agent/task"]);
    }

    #[test]
    fn standard_pr_tabs_stay_out_of_custom_section_even_when_not_in_open_queue() {
        let default_pr = ReviewTab {
            id: "/repo#refs/sift/o/r/42/base...refs/sift/o/r/42/head".into(),
            kind: TabKind::Pr,
            label: "PR #42".into(),
            request: ReviewRequest {
                repo: "/repo".into(),
                base: Some("refs/sift/o/r/42/base".into()),
                head: Some("refs/sift/o/r/42/head".into()),
                mode: Some("branch".into()),
                commit_range: None,
            },
            scope_key: None,
            head_sha: None,
            file: None,
        };
        let custom_base_pr = ReviewTab {
            id: "/repo#origin/release...refs/sift/o/r/42/head".into(),
            kind: TabKind::Pr,
            label: "PR #42".into(),
            request: ReviewRequest {
                repo: "/repo".into(),
                base: Some("origin/release".into()),
                head: Some("refs/sift/o/r/42/head".into()),
                mode: Some("branch".into()),
                commit_range: None,
            },
            scope_key: None,
            head_sha: None,
            file: None,
        };
        let custom_branch = ReviewTab {
            id: "/repo#main...origin/remote-only".into(),
            kind: TabKind::Branch,
            label: "origin/remote-only".into(),
            request: ReviewRequest {
                repo: "/repo".into(),
                base: Some("main".into()),
                head: Some("refs/remotes/origin/remote-only".into()),
                mode: Some("branch".into()),
                commit_range: None,
            },
            scope_key: None,
            head_sha: None,
            file: None,
        };

        assert!(!is_custom_base_pr_tab(&default_pr));
        assert!(is_custom_base_pr_tab(&custom_base_pr));

        let project = Project {
            repo: "/repo".into(),
            name: "sift".into(),
            collapsed: false,
            last_tab_id: Some(default_pr.id.clone()),
            tabs: vec![
                default_pr.clone(),
                custom_base_pr.clone(),
                custom_branch.clone(),
            ],
        };

        let custom: Vec<_> = custom_tabs(&project, None)
            .into_iter()
            .map(|tab| tab.id.as_str())
            .collect();
        assert_eq!(
            custom,
            vec![custom_base_pr.id.as_str(), custom_branch.id.as_str()]
        );
    }
}
