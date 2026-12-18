use super::controls::*;
use super::popover::{PopoverMotion, popover_surface};
use super::sidebar::visible_local_branches;
use super::*;
use crate::model::{PullRequestQueueItem, PullRequestQueueRole, PullRequestStatus};
use crate::theme::*;
use crate::workspace_state::TabKind;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon,
    command::{Command, CommandGroup, CommandItem, CommandState},
};

const PALETTE_WIDTH: f32 = 560.;
const PALETTE_TOP: f32 = 72.;
const PALETTE_MAX_HEIGHT: f32 = 420.;
const PALETTE_ROW_CONTENT_HEIGHT: f32 = LIST_ROW_HEIGHT - 12.;

fn palette_item(
    label: impl Into<SharedString>,
    icon: IconName,
    action: Option<Box<dyn Action>>,
    checked: bool,
) -> CommandItem {
    let label = label.into();
    let content_label = label.clone();
    let item = CommandItem::new().label(label);
    let item = match action {
        Some(action) => item.action(action),
        None => item,
    };
    item.child(move |_, _| {
        row()
            .flex_1()
            .min_w_0()
            .h(px(PALETTE_ROW_CONTENT_HEIGHT))
            .gap(px(UI_SPACING))
            .text_size(px(12.))
            .line_height(px(PALETTE_ROW_CONTENT_HEIGHT))
            .child(
                Icon::new(icon)
                    .size(px(14.))
                    .flex_shrink_0()
                    .text_color(rgb(palette().muted)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(content_label.clone()),
            )
            .when(checked, |d| {
                d.child(
                    Icon::new(IconName::Check)
                        .size(px(12.))
                        .flex_shrink_0()
                        .text_color(rgb(palette().muted)),
                )
            })
    })
}

impl Sift {
    pub(super) fn toggle_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.command_palette_open {
            self.close_command_palette(window, cx);
            return;
        }
        if self.branch_popover.is_open() {
            self.close_branch_popover(window, cx);
        }
        self.close_repo_switcher(window, cx);
        let state = self
            .command_palette
            .get_or_insert_with(|| cx.new(|cx| CommandState::new(window, cx)))
            .clone();
        state.update(cx, |state, cx| {
            state.set_query("", window, cx);
            state.focus(window, cx);
        });
        self.command_palette_open = true;
        cx.notify();
    }

    pub(super) fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.command_palette_open {
            return;
        }
        self.command_palette_open = false;
        let focused = self
            .command_palette
            .as_ref()
            .is_some_and(|state| state.focus_handle(cx).contains_focused(window, cx));
        if focused {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn command_palette(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let motion = PopoverMotion::new(
            "command-palette-motion",
            self.command_palette_open,
            window,
            cx,
        );
        if !motion.visible() {
            return None;
        }
        let state = self.command_palette.as_ref()?;

        let mut targets = Vec::new();
        let mut command = Command::new(state);

        if let Some(project) = self.workspace.active_project() {
            let repo = project.repo.clone();
            let local = self.queue.local.get(&repo);

            // Active repository review queue items.
            let mut group = CommandGroup::new().label(project.name.clone());
            let mut rows = Vec::new();

            let current_tab = project.tabs.iter().find(|t| t.kind == TabKind::Current);
            let wt_active = current_tab
                .is_some_and(|tab| self.workspace.active_tab_id.as_ref() == Some(&tab.id));
            let wt_label = local
                .map(|q| format!("Working tree · {}", q.working_tree.branch))
                .or_else(|| current_tab.map(|t| t.label.clone()))
                .unwrap_or_else(|| "Working tree".into());
            group = group.item(
                palette_item(wt_label, IconName::MonitorDot, None, wt_active)
                    .keywords([project.name.clone(), "working tree".into()]),
            );
            rows.push(PaletteTarget::Tab(
                current_tab
                    .map(|t| t.request.clone())
                    .unwrap_or_else(|| ReviewRequest::working_tree(repo.clone())),
                current_tab.and_then(|t| t.file.clone()),
            ));

            for pr in self.visible_pull_requests(project) {
                let status = pr.status();
                let icon = match status {
                    PullRequestStatus::Merged => IconName::GitMerge,
                    PullRequestStatus::Closed => IconName::GitPullRequestClosed,
                    PullRequestStatus::Draft => IconName::GitPullRequestDraft,
                    PullRequestStatus::Open
                        if pr.role == PullRequestQueueRole::ReviewRequested =>
                    {
                        IconName::GitPullRequestArrow
                    }
                    PullRequestStatus::Open => IconName::GitPullRequest,
                };
                let status_keyword = match status {
                    PullRequestStatus::Open => "open",
                    PullRequestStatus::Draft => "draft",
                    PullRequestStatus::Merged => "merged",
                    PullRequestStatus::Closed => "closed",
                };
                let pr_active = self.is_pr_active(&repo, pr.number);
                let label = format!("#{} {}", pr.number, pr.title);
                group = group.item(palette_item(label, icon, None, pr_active).keywords([
                    project.name.clone(),
                    pr.author.clone(),
                    pr.head_ref_name.clone(),
                    format!("PR #{}", pr.number),
                    status_keyword.into(),
                ]));
                rows.push(PaletteTarget::PullRequest(repo.clone(), pr));
            }

            if let Some(local_queue) = local {
                for branch in visible_local_branches(local_queue) {
                    group = group.item(
                        palette_item(branch.name.clone(), IconName::GitBranch, None, false)
                            .keywords([project.name.clone(), branch.subject.clone()]),
                    );
                    rows.push(PaletteTarget::LocalBranch(
                        repo.clone(),
                        branch.ref_name.clone(),
                    ));
                }
            }

            for tab in super::sidebar::custom_tabs(project, local) {
                let active = self.workspace.active_tab_id.as_ref() == Some(&tab.id);
                let icon = if tab.kind == TabKind::Pr {
                    IconName::GitPullRequest
                } else {
                    IconName::GitBranch
                };
                group = group.item(
                    palette_item(tab.label.clone(), icon, None, active)
                        .keywords([project.name.clone()]),
                );
                rows.push(PaletteTarget::Tab(tab.request.clone(), tab.file.clone()));
            }

            group = group
                .item(
                    palette_item("Open a branch or PR…", IconName::Plus, None, false)
                        .keywords([project.name.clone(), "custom diff".into()]),
                )
                .item(
                    palette_item("Remove from sidebar", IconName::FolderMinus, None, false)
                        .keywords([project.name.clone()]),
                );
            rows.push(PaletteTarget::OpenBranch(repo.clone()));
            rows.push(PaletteTarget::RemoveProject(repo));
            targets.push(rows);
            command = command.group(group);
        }

        if self.workspace.projects.len() > 1 {
            let active_repo = self.workspace.active_repo();
            let mut repo_group = CommandGroup::new().label("Repositories");
            let mut repo_rows = Vec::new();
            for project in &self.workspace.projects {
                let is_active = active_repo == Some(project.repo.as_str());
                repo_group = repo_group.item(
                    palette_item(
                        format!("Switch to {}", project.name),
                        IconName::FolderGit2,
                        None,
                        is_active,
                    )
                    .keywords([project.name.clone(), project.repo.clone()]),
                );
                repo_rows.push(PaletteTarget::SwitchRepo(project.repo.clone()));
            }
            targets.push(repo_rows);
            command = command.group(repo_group);
        }
        command = command.group(self.palette_actions(cx));

        let this = cx.entity().downgrade();
        let confirm = this.clone();
        let command = command
            .placeholder("Switch tabs or run a command…")
            .max_h(px(PALETTE_MAX_HEIGHT))
            .empty(|_, _, _| {
                div()
                    .py_6()
                    .w_full()
                    .text_center()
                    .text_size(px(12.))
                    .text_color(rgb(palette().muted))
                    .child("No results found.")
            })
            .on_confirm(move |index, window, cx| {
                let target = targets
                    .get(index.section)
                    .and_then(|rows| rows.get(index.row))
                    .cloned();
                _ = confirm.update(cx, |this, cx| {
                    this.close_command_palette(window, cx);
                    match target {
                        Some(PaletteTarget::Tab(request, file)) => {
                            this.load_review(request, file, window, cx)
                        }
                        Some(PaletteTarget::PullRequest(repo, pr)) => {
                            this.open_queued_pr(repo, pr, window, cx)
                        }
                        Some(PaletteTarget::LocalBranch(repo, branch_ref)) => {
                            this.open_queued_branch(repo, branch_ref, window, cx)
                        }
                        Some(PaletteTarget::SwitchRepo(repo)) => {
                            this.switch_repo(repo, window, cx)
                        }
                        Some(PaletteTarget::OpenBranch(repo)) => {
                            if this.sidebar_collapsed {
                                this.toggle_sidebar(window, cx);
                            }
                            this.open_branch_popover(repo, window, cx);
                        }
                        Some(PaletteTarget::RemoveProject(repo)) => {
                            let active = this
                                .workspace
                                .active_tab()
                                .is_some_and(|tab| tab.request.repo == repo);
                            this.workspace_action(
                                json!({ "type": "removeProject", "repo": repo }),
                                active,
                                window,
                                cx,
                            );
                        }
                        None => {}
                    }
                });
            })
            .on_cancel(move |window, cx| {
                let this = this.clone();
                window.defer(cx, move |window, cx| {
                    _ = this.update(cx, |this, cx| this.close_command_palette(window, cx));
                });
            });

        let surface = popover_surface()
            .id("command-palette")
            .debug_selector(|| "command-palette".into())
            .w(px(PALETTE_WIDTH))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(command.bordered(false));

        if !self.command_palette_open {
            return Some(
                div()
                    .id("command-palette-closing")
                    .absolute()
                    .inset_0()
                    .flex()
                    .justify_center()
                    .items_start()
                    .pt(px(PALETTE_TOP))
                    .child(motion.apply_exiting(surface))
                    .into_any_element(),
            );
        }

        Some(
            div()
                .id("command-palette-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(PALETTE_TOP))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.close_command_palette(window, cx)),
                )
                .child(motion.apply(surface))
                .into_any_element(),
        )
    }

    fn palette_actions(&self, cx: &App) -> CommandGroup {
        let reviewing = self.review.is_some();
        let diff = self.diff.read(cx);
        let split = diff.is_split(cx);
        let single_file = diff.is_single_file();
        let has_pull_request = self
            .review
            .as_ref()
            .and_then(|review| review.pull_request.as_ref())
            .is_some_and(|pr| !pr.url.is_empty());
        let closable_tab = self
            .workspace
            .active_tab()
            .is_some_and(|tab| tab.kind != TabKind::Current);
        let viewed = self.file.as_ref().is_some_and(|path| {
            self.patches
                .get(path)
                .is_some_and(|patch| self.state.viewed.get(path) == Some(&patch.digest))
        });
        let item = |label: &str, icon: IconName, action: Box<dyn Action>| {
            palette_item(label.to_owned(), icon, Some(action), false)
        };
        CommandGroup::new()
            .label("Actions")
            .item(item(
                "Open folder…",
                IconName::FolderOpen,
                Box::new(OpenProject),
            ))
            .item(item("Refresh", IconName::RefreshCw, Box::new(Refresh)).disabled(!reviewing))
            .item(item("Fetch", IconName::CloudDownload, Box::new(Fetch)).disabled(!reviewing))
            .item(
                item(
                    "Choose commits…",
                    IconName::GitCommitVertical,
                    Box::new(ChooseCommits),
                )
                .disabled(!reviewing),
            )
            .item(
                item(
                    "Open pull request on GitHub",
                    IconName::ExternalLink,
                    Box::new(OpenPullRequest),
                )
                .disabled(!has_pull_request),
            )
            .item(item("Close tab", IconName::Close, Box::new(CloseTab)).disabled(!closable_tab))
            .item(item("Next file", IconName::ArrowDown, Box::new(NextFile)).disabled(!reviewing))
            .item(
                item("Previous file", IconName::ArrowUp, Box::new(PreviousFile))
                    .disabled(!reviewing),
            )
            .item(
                item(
                    if viewed {
                        "Mark file as unviewed"
                    } else {
                        "Mark file as viewed"
                    },
                    IconName::Check,
                    Box::new(MarkViewed),
                )
                .disabled(!reviewing),
            )
            .item(
                item("Copy file path", IconName::Copy, Box::new(CopyFilePath))
                    .disabled(self.file.is_none()),
            )
            .item(
                item(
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
                    Box::new(ToggleDiffMode),
                )
                .disabled(!reviewing),
            )
            .item(
                item(
                    if diff.wraps_lines() {
                        "Disable line wrapping"
                    } else {
                        "Enable line wrapping"
                    },
                    IconName::TextWrap,
                    Box::new(ToggleWrap),
                )
                .disabled(!reviewing),
            )
            .item(
                item(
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
                    Box::new(ToggleSingleFile),
                )
                .disabled(!reviewing),
            )
            .item(item(
                if self.sidebar_collapsed {
                    "Show sidebar"
                } else {
                    "Hide sidebar"
                },
                IconName::PanelLeft,
                Box::new(ToggleSidebar),
            ))
            .item(item(
                "Open settings",
                IconName::Settings,
                Box::new(OpenSettings),
            ))
            .item(item("Quit Sift", IconName::Power, Box::new(Quit)))
    }
}

#[derive(Clone)]
enum PaletteTarget {
    Tab(ReviewRequest, Option<String>),
    PullRequest(String, PullRequestQueueItem),
    LocalBranch(String, String),
    SwitchRepo(String),
    OpenBranch(String),
    RemoveProject(String),
}
