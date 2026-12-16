use super::*;
use super::branch_popover::BranchForm;
use super::controls::*;
use super::popover::*;
use crate::theme::*;
use gpui_kit::{
    assets::IconName,
    base::{Button as BaseButton, Popover, motion},
    component::Icon,
};

pub(super) const SIDEBAR_WIDTH: f32 = 225.;

fn sidebar_item(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: impl IntoElement,
) -> BaseButton {
    let label = label.into();
    BaseButton::new(id)
        .h_full()
        .flex_1()
        .flex_shrink_1()
        .min_w_0()
        .px_2()
        .justify_start()
        .gap_2()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(rgba(0x00000000))
        .focus_visible(|d| d.border_color(rgb(palette().focus)))
        .styles(|styles| styles.disabled(|d| d.opacity(0.5)))
        .accessibility_label(label.clone())
        .child(icon)
        .child(div().flex_1().min_w_0().truncate().child(label))
}

fn sidebar_row(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    row()
        .id(id)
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

impl Sift {
    fn render_branch_popover(
        &self,
        repo: &str,
        project_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("add-{repo}");
        let anchored = |form: &&BranchForm| form.anchor.as_deref() == Some(id.as_str());
        let open = self
            .branch_popover
            .form
            .as_ref()
            .filter(|form| form.ready)
            .filter(anchored);

        let animated = AnimatedPopover::new(format!("popover-{id}"), open.is_some(), window, cx);
        let content = open
            .or(self.branch_popover.closing.as_ref().filter(anchored))
            .filter(|_| animated.visible())
            .map(|form| self.branch_popover_content(form, animated.open(), window, cx));

        let this = cx.entity().downgrade();
        let repo = repo.to_string();

        let base = Popover::new(SharedString::from(format!("popover-{id}")))
            .flex_shrink_0()
            .track_focus(&self.branch_popover.focus)
            .on_open_change(move |open, window, cx| {
                _ = this.update(cx, |this, cx| {
                    if *open {
                        this.open_branch_popover(repo.clone(), window, cx);
                    } else if this
                        .branch_popover
                        .form
                        .as_ref()
                        .is_some_and(|form| form.request.repo == repo)
                    {
                        this.close_branch_popover(window, cx);
                    }
                });
            })
            .trigger(
                icon_button(
                    SharedString::from(id.clone()),
                    format!("Open a branch or PR in {project_name}"),
                    IconName::Plus,
                )
                .debug_selector({
                    let id = id.clone();
                    move || id.clone()
                }),
            );

        animated.render(base, content)
    }

    fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let mut projects = column().gap_1();

        for project in self.workspace.projects.clone() {
            let repo = project.repo.clone();
            let collapse_repo = repo.clone();
            let remove_repo = repo.clone();
            let hover_group = SharedString::from(format!("project-row-{repo}"));
            let active = self
                .workspace
                .active_tab()
                .is_some_and(|tab| tab.request.repo == repo);
            let collapsed = project.collapsed;

            let mut group = column().gap(px(2.)).child(
                sidebar_row(hover_group.clone(), false)
                    .debug_selector({
                        let id = hover_group.to_string();
                        move || id.clone()
                    })
                    .group(hover_group.clone())
                    .child(
                        sidebar_item(
                            SharedString::from(format!("project-{repo}")),
                            project.name.clone(),
                            FolderIcon {
                                id: repo.clone().into(),
                                expanded: !collapsed,
                            },
                        )
                        .font_weight(FontWeight::MEDIUM)
                        .aria_expanded(!collapsed)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.workspace_action(
                                json!({ "type": "collapseProject", "repo": collapse_repo, "collapsed": !collapsed }),
                                false, window, cx,
                            )
                        })),
                    )
                    .child(
                        icon_actions()
                            .invisible()
                            .group_hover(hover_group, |d| d.visible())
                            .child(
                                icon_button(
                                    SharedString::from(format!("remove-{repo}")),
                                    format!("Remove {} from sidebar", project.name),
                                    IconName::Close,
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.workspace_action(
                                        json!({ "type": "removeProject", "repo": remove_repo }),
                                        active, window, cx,
                                    )
                                })),
                            )
                            .child(
                                self.render_branch_popover(&repo, &project.name, window, cx),
                            ),
                    ),
            );

            if !collapsed {
                for tab in project.tabs {
                    let working_tree = tab.kind == crate::workspace_state::TabKind::Current;
                    let id = tab.id.clone();
                    let close = id.clone();
                    let active = self.workspace.active_tab_id.as_ref() == Some(&tab.id);
                    let request = tab.request.clone();
                    let file = tab.file.clone();
                    let hover_group = SharedString::from(format!("review-row-{id}"));

                    group = group.child(
                        sidebar_row(hover_group.clone(), active)
                            .group(hover_group.clone())
                            .pl(px(16.))
                            .child(
                                sidebar_item(
                                    SharedString::from(format!("tab-{id}")),
                                    tab.label.clone(),
                                    Icon::new(if working_tree {
                                        IconName::MonitorDot
                                    } else {
                                        IconName::GitBranch
                                    })
                                    .size(px(14.))
                                    .flex_shrink_0()
                                    .text_color(rgb(palette().muted)),
                                )
                                .aria_selected(active)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        this.load_review(request.clone(), file.clone(), window, cx)
                                    },
                                )),
                            )
                            .when(!working_tree, |row| {
                                row.child(
                                    icon_button(
                                        SharedString::from(format!("close-{id}")),
                                        format!("Close {}", tab.label),
                                        IconName::Close,
                                    )
                                    .invisible()
                                    .group_hover(hover_group, |button| button.visible())
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.workspace_action(
                                                json!({ "type": "closeTab", "id": close }),
                                                active,
                                                window,
                                                cx,
                                            )
                                        },
                                    )),
                                )
                            }),
                    );
                }
            }

            projects = projects.child(group);
        }

        column()
            .id("project-sidebar")
            .debug_selector(|| "project-sidebar".into())
            .relative()
            .track_focus(&self.sidebar_focus)
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .bg(rgb(palette().panel))
            .border_r_1()
            .border_color(rgb(palette().border))
            .when(self.workspace.projects.is_empty(), |d| {
                d.child(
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
                .child(div().flex_1())
            })
            .child(
                row()
                    .h(px(HEADER_PILL_HEIGHT + UI_SPACING * 2.))
                    .flex_shrink_0()
                    .pl(px(UI_SPACING + 8.))
                    .pr(px(UI_SPACING))
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(12.))
                            .text_color(rgb(palette().muted))
                            .child("Repos"),
                    )
                    .child(
                        shortcut_icon_button(
                            "add-project",
                            "Open repository",
                            IconName::Plus,
                            &OpenProject,
                            "Sift",
                        )
                        .debug_selector(|| "add-project".into())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.pick_folder(window, cx)),
                            ),
                    ),
            )
            .when(!self.workspace.projects.is_empty(), |d| {
                d.child(
                    div()
                        .id("projects")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .px(px(UI_SPACING))
                        .pb(px(UI_SPACING))
                        .child(projects),
                )
            })
            .child(
                row()
                    .id("sidebar-footer")
                    .debug_selector(|| "sidebar-footer".into())
                    .h(px(HEADER_PILL_HEIGHT + UI_SPACING * 2.))
                    .flex_shrink_0()
                    .px(px(UI_SPACING))
                    .justify_end()
                    .border_t_1()
                    .border_color(rgb(palette().border))
                    .child(self.settings_button(cx)),
            )
            .into_any_element()
    }

}

impl Render for Sift {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.file_list.update(cx, |list, cx| {
            list.sync_status(self.file.as_deref(), &self.state.viewed, self.loading, cx)
        });

        let files = self.review.iter().flat_map(|review| &review.files).map(|file| {
            let patch = self.patches.get(&file.path);
            (file.path.clone(), DiffFileStatus {
                counts: (file.added, file.removed),
                viewed: patch.is_some_and(|patch| self.state.viewed.get(&file.path) == Some(&patch.digest)),
                disabled: !self.loading && !self.patch_loading && patch.is_none_or(|patch| patch.too_large || patch.digest.is_empty()),
            })
        }).collect();
        self.diff.update(cx, |diff, cx| diff.sync_status(DiffViewStatus {
            path: self.file.clone(), loading: self.loading || self.patch_loading, files,
        }, cx));

        let main_pane: AnyElement = match self.view_mode {
            ReviewViewMode::Architecture => self.architecture_view(cx),
            ReviewViewMode::FullDiff | ReviewViewMode::Intent => {
                self.depth_transition_pane(window, cx)
            }
        };

        let content =
            if self.review.is_some() {
                column()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.diff_view_header(window, cx))
                    .child(
                        row()
                            .items_start()
                            .gap_0()
                            .flex_1()
                            .min_h_0()
                            .child(self.file_list.clone())
                            .child(main_pane),
                    )
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .h_full()
                    .child(empty_state_action(
                        div()
                            .debug_selector(|| "welcome-title".into())
                            .text_size(px(18.))
                            .line_height(px(22.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(palette().text))
                            .child("Open a repository to review"),
                        pill_button("welcome-open", "Open repository", None)
                            .debug_selector(|| "welcome-open".into())
                            .child(shortcut_hint("⌘O"))
                            .on_click(cx.listener(|this, _, window, cx| this.pick_folder(window, cx))),
                    ))
                    .into_any_element()
            };

        let sidebar_openness = motion::transition(
            "sidebar-openness",
            if self.sidebar_collapsed {
                0.0_f32
            } else {
                1.0_f32
            },
            motion_transition(),
            window,
            cx,
        );

        let status = if !self.branch_popover.is_open() {
            self.error.clone()
        } else {
            None
        };

        column()
            .id("sift")
            .relative()
            .size_full()
            .bg(rgb(palette().bg))
            .text_color(rgb(palette().text))
            .text_size(px(13.))
            .font_family(".AppleSystemUIFont")
            .track_focus(&self.focus)
            .key_context("Sift")
            .on_action(
                cx.listener(|this, _: &ToggleSidebar, window, cx| this.toggle_sidebar(window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &OpenProject, window, cx| this.pick_folder(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Refresh, window, cx| this.refresh(window, cx)))
            .on_action(
                cx.listener(|this, _: &NextFile, window, cx| this.navigate_file(1, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &PreviousFile, window, cx| {
                    this.navigate_file(-1, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleCommandPalette, window, cx| {
                this.toggle_command_palette(window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleDiffMode, _, cx| {
                this.diff.update(cx, |diff, cx| diff.toggle_mode(cx));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleWrap, _, cx| {
                this.diff.update(cx, |diff, cx| diff.toggle_wrap(cx));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSingleFile, _, cx| {
                this.diff.update(cx, |diff, cx| diff.toggle_single_file(cx));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleIntentView, window, cx| {
                this.toggle_intent_view(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleArchitectureView, window, cx| {
                this.toggle_architecture_view(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DepthOverview, window, cx| {
                this.set_review_depth(ReviewDepth::Overview, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DepthIntent, window, cx| {
                this.set_review_depth(ReviewDepth::Intent, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DepthExpanded, window, cx| {
                this.set_review_depth(ReviewDepth::Expanded, window, cx);
            }))
            .on_action(cx.listener(|this, _: &DepthFullDiff, window, cx| {
                this.set_review_depth(ReviewDepth::FullDiff, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StepDepthOut, window, cx| {
                this.step_review_depth(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &StepDepthIn, window, cx| {
                this.step_review_depth(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &Fetch, window, cx| this.fetch(window, cx)))
            .on_action(cx.listener(|this, _: &ChooseCommits, window, cx| {
                this.open_commit_picker(window, cx)
            }))
            .on_action(cx.listener(|this, _: &OpenPullRequest, _, cx| {
                if let Some(pr) = this.review.as_ref().and_then(|r| r.pull_request.as_ref())
                    && !pr.url.is_empty()
                {
                    cx.open_url(&pr.url);
                }
            }))
            .on_action(cx.listener(|this, _: &CloseTab, window, cx| {
                if let Some(tab) = this
                    .workspace
                    .active_tab()
                    .filter(|tab| tab.kind != crate::workspace_state::TabKind::Current)
                {
                    let id = tab.id.clone();
                    this.workspace_action(
                        json!({ "type": "closeTab", "id": id }),
                        true,
                        window,
                        cx,
                    );
                }
            }))
            .on_action(cx.listener(|this, _: &CopyFilePath, _, cx| {
                if let Some(path) = &this.file {
                    cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                }
            }))
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(cx.listener(|this, _: &MarkViewed, window, cx| {
                if !this.branch_popover.is_open() {
                    this.mark_viewed(window, cx);
                }
            }))
            .child(self.review_header(sidebar_openness, window, cx))
            .child(self.settings_modal(window, cx))
            .child(
                row()
                    .items_start()
                    .gap_0()
                    .flex_1()
                    .min_h_0()
                    .when(sidebar_openness > 0., |row| {
                        // Clip a full-width sidebar and slide it with the
                        // closing edge so its contents never reflow.
                        row.child(
                            div()
                                .w(px(SIDEBAR_WIDTH * sidebar_openness))
                                .h_full()
                                .flex_shrink_0()
                                .overflow_hidden()
                                .child(
                                    div()
                                        .relative()
                                        .left(px(-SIDEBAR_WIDTH * (1. - sidebar_openness)))
                                        .h_full()
                                        .child(self.sidebar(window, cx)),
                                ),
                        )
                    })
                    .child(content),
            )
            .when_some(status, |d, error| {
                d.child(
                    row()
                        .p(px(UI_SPACING))
                        .gap(px(UI_SPACING))
                        .border_t_1()
                        .border_color(rgb(palette().border))
                        .child(div().flex_1().text_color(rgb(palette().danger)).child(error))
                        .child(
                            icon_button("dismiss-error", "Dismiss error", IconName::Close)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.error = None;
                                    cx.notify();
                                })),
                        ),
                )
            })
            .children(self.command_palette(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::Sift;
    use crate::app::controls::MOTION_DURATION;
    use crate::app::{FileList, DiffView};
    use crate::{
        model::{File, FilePatch, Review, ReviewState},
        workspace_state::WorkspaceState,
    };
    use gpui_kit::{
        Context, Entity, IntoElement, Render, TestAppContext, VisualTestContext,
        Window, div, prelude::*, px,
    };

    struct FileListHost {
        view: Entity<Sift>,
    }

    struct HeaderHost {
        view: Entity<Sift>,
    }

    impl Render for HeaderHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let header = self
                .view
                .update(cx, |view, cx| view.review_header(1., window, cx));
            div().w(px(1000.)).h(px(400.)).child(header)
        }
    }

    impl Render for FileListHost {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let list = self.view.read(cx).file_list.clone();
            div().w(px(210.)).h(px(300.)).child(list)
        }
    }

    // Keep UI tests independent of the user's persisted workspace and backend.
    fn fixture(window: &mut Window, cx: &mut Context<Sift>) -> Sift {
        let files: Vec<_> = (0..20_000)
            .map(|index| File {
                path: format!("file{index:05}.rs"),
                status: "M".into(),
                added: 20,
                removed: 0,
            })
            .collect();
        let file_list = cx.new(|cx| FileList::new(window, cx));
        file_list.update(cx, |list, cx| list.set_review("", &files, window, cx));
        let diff = cx.new(DiffView::new);
        let subscriptions = Sift::subscribe_to_views(&file_list, &diff, window, cx);
        Sift {
            sidebar_collapsed: false,
            sidebar_focus: cx.focus_handle(),
            backend: None,
            workspace: WorkspaceState::default(),
            data_dir: Default::default(),
            settings: Default::default(),
            settings_open: false,
            settings_focus: cx.focus_handle(),
            settings_section: Default::default(),
            review: Some(Review {
                files,
                ..Default::default()
            }),
            review_snapshot_id: None,
            state: ReviewState::default(),
            file: None,
            patch: FilePatch::default(),
            patches: Default::default(),
            diff,
            file_list,
            view_mode: super::ReviewViewMode::FullDiff,
            review_depth: super::ReviewDepth::FullDiff,
            intent_state: Default::default(),
            intent_epoch: 0,
            architecture_state: Default::default(),
            architecture_epoch: 0,
            providers: Vec::new(),
            providers_loaded: false,
            providers_loading: false,
            commit_picker: Default::default(),
            pull_requests: Default::default(),
            without_pull_request: Default::default(),
            pull_request_loading: false,
            revalidate_pull_request: false,
            pr_actions: Default::default(),
            focus: cx.focus_handle(),
            branch_popover: super::BranchPopover::new(cx),
            command_palette: None,
            command_palette_open: false,
            folder_picker_open: false,
            loading: false,
            patch_loading: false,
            submitting: false,
            workspace_busy: false,
            review_epoch: 0,
            file_epoch: 0,
            error: None,
            notice: None,
            working_tree_poll_inflight: false,
            working_tree_refreshing: false,
            working_tree_revisions: Default::default(),
            _working_tree_poll: None,
            _subscriptions: subscriptions,
        }
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            _ = window.draw(cx);
        });
    }

    #[gpui::test]
    fn command_palette_switches_tabs_and_runs_actions(cx: &mut TestAppContext) {
        use crate::workspace_state::{Project, ReviewTab, TabKind};

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            crate::app::bind_shortcuts(cx);
        });
        let tab = |id: &str, kind, label: &str| ReviewTab {
            id: id.into(),
            kind,
            label: label.into(),
            request: crate::model::ReviewRequest::working_tree("/test-repo"),
            scope_key: None,
            head_sha: None,
            file: None,
        };
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.workspace.projects = vec![Project {
                repo: "/test-repo".into(),
                name: "test-repo".into(),
                collapsed: false,
                tabs: vec![
                    tab("current", TabKind::Current, "Working tree"),
                    tab("feature", TabKind::Branch, "feature-branch"),
                ],
            }];
            app.workspace.active_tab_id = Some("current".into());
            app
        });
        cx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            focus.focus(window, cx);
        });
        draw(cx);
        let open = |cx: &mut VisualTestContext| {
            draw(cx);
            cx.debug_bounds("command-palette").is_some()
        };

        cx.simulate_keystrokes("cmd-k");
        assert!(open(cx));
        cx.simulate_keystrokes("cmd-k");
        assert!(!open(cx), "the shortcut closes it again");

        cx.simulate_keystrokes("cmd-k");
        cx.simulate_input("split");
        cx.simulate_keystrokes("enter");
        assert!(!open(cx));
        assert!(cx.update(|_, cx| view.read(cx).diff.read(cx).is_split(cx)));
        assert!(cx.update(|window, cx| view.read(cx).focus.is_focused(window)));

        cx.simulate_keystrokes("cmd-k");
        cx.simulate_input("feat");
        cx.simulate_keystrokes("enter");
        assert!(!open(cx));
        assert!(
            cx.update(|_, cx| view.read(cx).loading),
            "opening the tab loads its review"
        );

        cx.update(|_, cx| view.update(cx, |app, _| app.loading = false));
        cx.simulate_keystrokes("cmd-k");
        cx.simulate_input("open a branch");
        cx.simulate_keystrokes("enter");
        assert!(!open(cx));
        assert!(cx.update(|_, cx| {
            view.read(cx)
                .branch_popover
                .form
                .as_ref()
                .is_some_and(|form| form.request.repo == "/test-repo")
        }));
        cx.update(|window, cx| view.update(cx, |app, cx| app.close_branch_popover(window, cx)));

        cx.simulate_keystrokes("cmd-k");
        cx.simulate_input("x");
        cx.simulate_keystrokes("escape");
        assert!(open(cx), "escape clears the query first");
        cx.simulate_keystrokes("escape");
        assert!(!open(cx));

        cx.simulate_keystrokes("cmd-k");
        assert!(open(cx));
        cx.simulate_click(gpui_kit::point(px(5.), px(5.)), Default::default());
        assert!(!open(cx), "clicking outside closes it");
    }

    #[gpui::test]
    fn welcome_screen_opens_and_can_choose_a_repository(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            crate::app::bind_shortcuts(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.review = None;
            app
        });
        draw(cx);
        let open_folder = cx.debug_bounds("welcome-open").unwrap();
        assert_eq!(open_folder.size.height, px(super::HEADER_PILL_HEIGHT));
        let title = cx.debug_bounds("welcome-title").unwrap();
        assert_eq!(title.center().x, open_folder.center().x);
        assert!(title.bottom() < open_folder.top());
        let sidebar = cx.debug_bounds("project-sidebar").unwrap();
        let sidebar_empty = cx.debug_bounds("sidebar-empty").unwrap();
        let sidebar_label = cx.debug_bounds("sidebar-empty-label").unwrap();
        assert!((sidebar_empty.center().x - sidebar.center().x).abs() < px(1.));
        assert!((sidebar_label.center().x - sidebar.center().x).abs() < px(1.));
        assert_eq!(sidebar_label.bottom(), title.bottom());
        cx.simulate_mouse_move(open_folder.center(), None, Default::default());
        draw(cx);
        cx.simulate_click(open_folder.center(), Default::default());
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|options| {
            assert!(options.directories);
            assert!(!options.files);
            None
        });
        draw(cx);
        cx.update(|_, cx| {
            let app = view.read(cx);
            assert!(!app.folder_picker_open);
            assert!(app.review.is_none());
            assert!(app.error.is_none());
        });

        cx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            focus.focus(window, cx);
        });
        cx.simulate_keystrokes("cmd-o");
        assert!(
            cx.did_prompt_for_paths(),
            "⌘O, shown in the button, opens the picker"
        );
        cx.simulate_path_prompt_response(|_| None);
        draw(cx);
        let add_project = cx.debug_bounds("add-project").unwrap();
        cx.simulate_click(add_project.center(), Default::default());
        assert!(cx.did_prompt_for_paths(), "the empty state doesn't cover the plus button");
        cx.simulate_path_prompt_response(|_| None);
    }

    #[gpui::test]
    fn plus_button_toggles_an_animated_branch_popover(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.workspace.projects = vec![crate::workspace_state::Project {
                repo: "/repo".into(),
                name: "repo".into(),
                collapsed: false,
                tabs: Vec::new(),
            }];
            app
        });
        let settle = |cx: &mut VisualTestContext| {
            draw(cx);
            cx.executor().advance_clock(MOTION_DURATION);
            draw(cx);
        };
        draw(cx);
        let row = cx.debug_bounds("project-row-/repo").unwrap();
        cx.simulate_mouse_move(row.center(), None, Default::default());
        draw(cx);
        let plus = cx.debug_bounds("add-/repo").unwrap();
        assert!(cx.debug_bounds("review-popover").is_none());

        cx.simulate_click(plus.center(), Default::default());
        settle(cx);
        let popover = cx.debug_bounds("review-popover").unwrap();
        assert!(popover.top() >= plus.bottom());
        assert!(cx.update(|window, cx| view.read(cx).branch_popover.focus.is_focused(window)));

        cx.simulate_click(gpui_kit::point(px(900.), px(500.)), Default::default());
        draw(cx);
        assert!(cx.update(|_, cx| !view.read(cx).branch_popover.is_open()));
        assert!(cx.debug_bounds("review-popover").is_some());
        settle(cx);
        assert!(cx.debug_bounds("review-popover").is_none());

        cx.simulate_mouse_move(plus.center(), None, Default::default());
        draw(cx);
        cx.simulate_click(plus.center(), Default::default());
        settle(cx);
        assert!(cx.update(|_, cx| view.read(cx).branch_popover.is_open()));
        cx.simulate_click(plus.center(), Default::default());
        settle(cx);
        assert!(cx.update(|_, cx| !view.read(cx).branch_popover.is_open()));
        assert!(cx.debug_bounds("review-popover").is_none());
    }

    #[gpui::test]
    fn closing_keeps_only_a_shown_popover_for_its_exit(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(fixture);
        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.open_branch_popover("/first-repo".into(), window, cx);
                assert!(app.branch_popover.form.as_ref().unwrap().ready);
                app.close_branch_popover(window, cx);
                let closing = app.branch_popover.closing.as_ref().unwrap();
                assert_eq!(closing.anchor.as_deref(), Some("add-/first-repo"));

                app.open_branch_popover("/second-repo".into(), window, cx);
                app.branch_popover.form.as_mut().unwrap().ready = false;
                app.close_branch_popover(window, cx);
                let closing = app.branch_popover.closing.as_ref().unwrap();
                assert_eq!(closing.anchor.as_deref(), Some("add-/first-repo"));
            });
        });
    }

    #[gpui::test]
    fn reopening_branch_dialog_starts_with_empty_inputs(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(fixture);
        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.open_branch_popover("/first-repo".into(), window, cx);
                let form = app.branch_popover.form.as_ref().unwrap();
                form.base_input.update(cx, |input, cx| {
                    input.set_value("main", window, cx)
                });
                form.head_input.update(cx, |input, cx| {
                    input.set_value("feature", window, cx)
                });
            });
        });
        draw(cx);

        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.close_branch_popover(window, cx);
                assert!(!app.branch_popover.is_open());
                app.open_branch_popover("/second-repo".into(), window, cx);
                let form = app.branch_popover.form.as_ref().unwrap();
                assert!(form.base_input.read(cx).value().is_empty());
                assert!(form.head_input.read(cx).value().is_empty());
                let request = form.manual_request(cx);
                assert_eq!(request.repo, "/second-repo");
                assert_eq!(request.base, None);
                assert_eq!(request.head, None);
            });
        });
        draw(cx);
    }

    #[gpui::test]
    fn discarding_a_pending_patch_does_not_block_later_reviews(cx: &mut TestAppContext) {
        use serde_json::json;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let data_dir =
            std::env::temp_dir().join(format!("sift-pending-patch-{}", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Sift {
            data_dir: data_dir.clone(),
            ..fixture(window, cx)
        });

        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                let review = app.review.as_mut().unwrap();
                review.request = crate::model::ReviewRequest::working_tree("/test-repo");
                app.workspace.remember_review(review, &review.request);

                // Removing the only project discards the patch that is still loading.
                app.patch_loading = true;
                app.workspace_action(
                    json!({ "type": "removeProject", "repo": "/test-repo" }),
                    true,
                    window,
                    cx,
                );
                assert!(app.review.is_none());
                assert!(!app.patch_loading);

                // Opening a review while a patch loads replaces it instead of being skipped.
                app.patch_loading = true;
                app.load_review(
                    crate::model::ReviewRequest::working_tree("/test-repo"),
                    None,
                    window,
                    cx,
                );
                assert!(app.loading);
                assert!(!app.patch_loading);
            });
        });

        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[gpui::test]
    fn unchanged_working_tree_polls_do_not_notify_the_view(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
        });
        let (host, cx) = cx.add_window_view(|window, cx| FileListHost {
            view: cx.new(|cx| fixture(window, cx)),
        });
        let view = cx.update(|_, cx| host.read(cx).view.clone());
        view.update(cx, |app, _| {
            let review = app.review.as_mut().unwrap();
            review.request = crate::model::ReviewRequest::working_tree("/test-repo");
            review.branch = "main".into();
            review.branch_head_sha = "abc".into();
            app.workspace.remember_review(review, &review.request);
            app.working_tree_revisions
                .insert("/test-repo".into(), "same".into());
        });
        cx.run_until_parked();
        let notifications = std::rc::Rc::new(std::cell::Cell::new(0));
        let _subscription = cx.update(|_, cx| {
            let notifications = notifications.clone();
            cx.observe(&view, move |_, _| {
                notifications.set(notifications.get() + 1)
            })
        });
        for _ in 0..3 {
            cx.update(|window, cx| {
                view.update(cx, |app, cx| {
                    app.apply_working_tree_states(
                        Some("/test-repo"),
                        vec![Some(crate::model::WorkingTreeState {
                            repo: "/test-repo".into(),
                            branch: "main".into(),
                            sha: "abc".into(),
                            revision: "same".into(),
                        })],
                        window,
                        cx,
                    );
                })
            });
        }
        assert_eq!(notifications.get(), 0);
        assert!(!cx.update(|_, cx| view.read(cx).working_tree_refreshing));
    }

    #[gpui::test]
    fn opening_a_repository_prompts_once_and_cancelling_preserves_the_review(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
        });
        let (host, cx) = cx.add_window_view(|window, cx| FileListHost {
            view: cx.new(|cx| fixture(window, cx)),
        });
        let view = cx.update(|_, cx| host.read(cx).view.clone());
        let before = cx.update(|_, cx| view.read(cx).review.clone());
        // Repeated clicks must not queue multiple native dialogs.
        for _ in 0..2 {
            cx.update(|window, cx| view.update(cx, |app, cx| app.pick_folder(window, cx)));
        }
        assert!(cx.did_prompt_for_paths());
        cx.update(|_, cx| {
            let app = view.read(cx);
            assert!(app.folder_picker_open);
            assert!(!app.branch_popover.is_open());
        });
        cx.simulate_path_prompt_response(|options| {
            assert!(options.directories);
            assert!(!options.files);
            assert!(!options.multiple);
            None
        });
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_paths());
        cx.update(|_, cx| {
            let app = view.read(cx);
            assert!(!app.folder_picker_open);
            assert!(!app.loading);
            assert!(!app.branch_popover.is_open());
            assert_eq!(app.review, before);
            assert!(app.error.is_none());
        });
        // Cancelling releases the guard so the picker can be opened again.
        cx.update(|window, cx| view.update(cx, |app, cx| app.pick_folder(window, cx)));
        assert!(cx.did_prompt_for_paths());
        cx.simulate_path_prompt_response(|_| None);
        cx.run_until_parked();
    }

    #[gpui::test]
    fn diff_header_shows_branch_pills_and_copies_the_head(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (_, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            let review = app.review.as_mut().unwrap();
            review.request.base = Some("refs/heads/main".into());
            review.request.head = Some("refs/heads/fix/align-review-summary".into());
            app
        });
        draw(cx);
        let base = cx.debug_bounds("branch-base").unwrap();
        let head = cx.debug_bounds("branch-head").unwrap();
        let copy = cx.debug_bounds("copy-branch").unwrap();
        let height = px(crate::app::controls::HEADER_PILL_HEIGHT);
        assert_eq!((base.size.height, head.size.height), (height, height));
        assert_eq!(base.top(), head.top(), "keep both pills on one line");
        assert!(base.right() < head.left(), "base before head");
        let header = cx.debug_bounds("diff-view-header").unwrap();
        let counts = cx.debug_bounds("diff-line-counts").unwrap();
        assert_eq!(
            base.left() - header.left(),
            px(crate::theme::UI_SPACING),
            "start the base pill at the header's inset, like the boxes around it"
        );
        assert_eq!(
            counts.top() - base.bottom(),
            px(crate::theme::UI_SPACING),
            "space the counts below the pills"
        );
        assert_eq!(
            counts.left(),
            base.left(),
            "align the counts with the pill's left edge"
        );
        assert!(
            copy.left() > head.right() && copy.left() - head.right() <= px(4.),
            "place the copy button just after the head pill: {head:?}, {copy:?}"
        );
        assert_eq!(copy.size.height, head.size.height);

        cx.simulate_click(copy.center(), Default::default());
        draw(cx);
        let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
        assert_eq!(copied.as_deref(), Some("fix/align-review-summary"));
    }

    #[gpui::test]
    fn pr_description_opens_only_over_title_text(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            // Check final geometry without depending on animation wall time.
            cx.set_reduce_motion(true);
        });
        let (host, cx) = cx.add_window_view(|window, cx| HeaderHost {
            view: cx.new(|cx| {
                let mut app = fixture(window, cx);
                let review = app.review.as_mut().unwrap();
                review.name = "patch".into();
                review.pull_request = Some(crate::model::PullRequest {
                    number: 14,
                    title: "Refine the UI".into(),
                    body: "The PR description.\n\nA second paragraph.".into(),
                    head_ref_name: "feature".into(),
                    base_ref_name: "main".into(),
                    comparison_base_ref_name: None,
                    url: "https://github.com/owner/repo/pull/14".into(),
                    author: "octocat".into(),
                    state: "OPEN".into(),
                    ..Default::default()
                });
                app
            }),
        });
        let view = cx.update(|_, cx| host.read(cx).view.clone());
        draw(cx);
        let pill = cx.debug_bounds("pr-title-pill").unwrap();
        let text = cx.debug_bounds("pr-title-text").unwrap();
        let actions = cx.debug_bounds("review-header-actions").unwrap();
        assert!(
            pill.right() + px(20.) < actions.left(),
            "title pill should hug its text"
        );
        for position in [
            gpui_kit::point((pill.right() + actions.left()) / 2., pill.center().y),
            gpui_kit::point(pill.left() + px(3.), pill.center().y),
            actions.center(),
        ] {
            cx.simulate_mouse_move(position, None, Default::default());
            cx.executor()
                .advance_clock(std::time::Duration::from_millis(200));
            draw(cx);
            assert!(cx.debug_bounds("pr-description-content").is_none());
        }
        cx.simulate_mouse_move(text.center(), None, Default::default());
        draw(cx);
        draw(cx);
        let settled = cx.debug_bounds("pr-description-content").unwrap();
        let link = cx.debug_bounds("open-pr-browser").unwrap();
        let inset = px(crate::app::header::PR_CARD_LINK_INSET);
        assert_eq!(
            (link.top() - settled.top(), settled.right() - link.right()),
            (inset, inset),
            "inset the GitHub link equally from the card's top and right edges"
        );
        let title = cx.debug_bounds("pr-card-title").unwrap();
        let meta = cx.debug_bounds("pr-card-meta").unwrap();
        let description = cx.debug_bounds("pr-card-description").unwrap();
        let line = px(crate::app::header::PR_CARD_LINE_HEIGHT);
        let gap = px(crate::app::header::PR_CARD_GAP);
        assert_eq!((title.size.height, meta.size.height), (line, line));
        assert_eq!(meta.top() - title.bottom(), gap, "title to meta");
        assert_eq!(
            description.top() - meta.bottom(),
            gap,
            "meta to description"
        );
        assert_eq!(
            description.size.height,
            line * 2. + gap,
            "two one-line paragraphs, one gap apart"
        );
        assert_eq!(settled.left(), pill.left(), "align with the title pill");
        assert!(
            (settled.top() - pill.bottom() - px(crate::app::header::PR_DESCRIPTION_GAP)).abs() <= px(1.),
            "leave the pill gap, allowing for pixel rounding: {pill:?}, {settled:?}"
        );

        // Crossing the gap onto the card keeps the description available.
        cx.simulate_mouse_move(settled.center(), None, Default::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        draw(cx);
        assert!(cx.debug_bounds("pr-description-content").is_some());

        cx.simulate_mouse_move(
            gpui_kit::point(px(950.), px(350.)),
            None,
            Default::default(),
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        draw(cx);
        assert!(cx.debug_bounds("pr-description-content").is_none());

        view.update(cx, |app, cx| {
            app.review
                .as_mut()
                .unwrap()
                .pull_request
                .as_mut()
                .unwrap()
                .title = "A long pull request title ".repeat(30);
            cx.notify();
        });
        draw(cx);
        let pill = cx.debug_bounds("pr-title-pill").unwrap();
        let actions = cx.debug_bounds("review-header-actions").unwrap();
        assert!(
            pill.right() <= actions.left(),
            "long titles must leave room for actions"
        );
    }

    #[gpui::test]
    fn pull_request_title_is_cached_across_commit_selections(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (host, cx) = cx.add_window_view(|window, cx| HeaderHost {
            view: cx.new(|cx| {
                let mut app = fixture(window, cx);
                app.review.as_mut().unwrap().key = "review".into();
                app.pull_request_loading = true;
                app
            }),
        });
        let view = cx.update(|_, cx| host.read(cx).view.clone());
        draw(cx);
        assert!(cx.debug_bounds("pr-title-loading").is_some());
        assert!(cx.debug_bounds("pr-title-pill").is_none());

        let pr = crate::model::PullRequest {
            number: 14,
            title: "Refine the UI".into(),
            body: String::new(),
            head_ref_name: "feature".into(),
            base_ref_name: "main".into(),
            comparison_base_ref_name: None,
            ..Default::default()
        };
        view.update(cx, |app, cx| {
            app.pull_requests.insert("review".into(), pr.clone());

            // A new commit selection keeps the review key, so it reuses the title
            // without fetching it again.
            let mut selection = Review {
                key: "review".into(),
                ..Default::default()
            };
            assert!(!app.apply_cached_pull_request(&mut selection));
            assert_eq!(selection.pull_request.as_ref(), Some(&pr));

            // A review whose last lookup found no PR is looked up again, since one may
            // have been opened since, but keeps its branch pill instead of a placeholder.
            app.without_pull_request.insert("plain".into());
            let mut plain = Review {
                key: "plain".into(),
                ..Default::default()
            };
            assert!(app.apply_cached_pull_request(&mut plain));
            assert_eq!(plain.pull_request, None);

            // Unknown reviews fetch, and Refresh revalidates a cached one.
            let mut other = Review {
                key: "other".into(),
                ..Default::default()
            };
            assert!(app.apply_cached_pull_request(&mut other));
            app.revalidate_pull_request = true;
            let mut refreshed = Review {
                key: "review".into(),
                ..Default::default()
            };
            assert!(app.apply_cached_pull_request(&mut refreshed));
            assert_eq!(refreshed.pull_request.as_ref(), Some(&pr));

            app.review = Some(selection);
            app.pull_request_loading = false;
            cx.notify();
        });
        draw(cx);
        assert!(cx.debug_bounds("pr-title-loading").is_none());
        assert!(cx.debug_bounds("pr-title-pill").is_some());
    }

    #[gpui::test]
    fn title_pill_slides_between_loading_and_loaded_widths(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (host, cx) = cx.add_window_view(|window, cx| HeaderHost {
            view: cx.new(|cx| {
                let mut app = fixture(window, cx);
                app.review.as_mut().unwrap().branch = "a".into();
                app.pull_request_loading = true;
                app
            }),
        });
        let view = cx.update(|_, cx| host.read(cx).view.clone());
        draw(cx);
        let loading = cx.debug_bounds("pr-title-loading").unwrap().size.width;

        view.update(cx, |app, cx| {
            app.pull_request_loading = false;
            cx.notify();
        });
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(60));
        draw(cx);
        let midway = cx.debug_bounds("branch-pill").unwrap().size.width;

        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        draw(cx);
        draw(cx);
        let settled = cx.debug_bounds("branch-pill").unwrap().size.width;
        assert!(settled < loading, "a one-letter branch is narrower: {settled:?}");
        assert!(
            midway < loading && midway > settled,
            "slide rather than snap: {loading:?} → {midway:?} → {settled:?}"
        );
    }

    #[gpui::test]
    fn commit_pill_opens_a_dropdown_beside_the_title(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (host, cx) = cx.add_window_view(|window, cx| HeaderHost {
            view: cx.new(|cx| {
                let mut app = fixture(window, cx);
                let review = app.review.as_mut().unwrap();
                review.name = "patch".into();
                review.request.mode = Some("branch".into());
                review.commit_count = 4;
                app
            }),
        });
        let view = cx.update(|_, cx| host.read(cx).view.clone());
        draw(cx);
        let pill = cx.debug_bounds("commit-picker-pill").unwrap();
        let actions = cx.debug_bounds("review-header-actions").unwrap();
        assert!(pill.right() < actions.left());
        assert!(cx.debug_bounds("commit-menu").is_none());

        // The menu waits for its commits rather than opening empty and growing.
        cx.simulate_click(pill.center(), Default::default());
        draw(cx);
        draw(cx);
        assert!(cx.update(|_, cx| view.read(cx).commit_picker.open));
        assert!(cx.debug_bounds("commit-menu").is_none());

        // Clicking again while they load cancels the open.
        cx.simulate_click(pill.center(), Default::default());
        draw(cx);
        assert!(!cx.update(|_, cx| view.read(cx).commit_picker.open));

        cx.simulate_click(pill.center(), Default::default());
        draw(cx);
        view.update(cx, |app, cx| {
            let picker = &mut app.commit_picker;
            picker.loading = false;
            picker.commits = vec![crate::model::Commit {
                sha: "0123456789".into(),
                subject: "Add the picker".into(),
                author: "a".into(),
                date: "2026-11-01".into(),
            }];
            cx.notify();
        });
        draw(cx);
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        let menu = cx.debug_bounds("commit-menu").unwrap();
        assert_eq!(menu.left(), pill.left(), "align the menu with its pill");
        assert!(menu.top() >= pill.bottom());

        // Clicking the pill again closes it rather than reopening.
        cx.simulate_click(pill.center(), Default::default());
        draw(cx);
        assert!(!cx.update(|_, cx| view.read(cx).commit_picker.open));
        assert!(cx.debug_bounds("commit-menu").is_some());
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(cx.debug_bounds("commit-menu").is_none());

        // Reopening on the same branch reuses the loaded commits, so it opens at once.
        cx.simulate_click(pill.center(), Default::default());
        draw(cx);
        draw(cx);
        assert!(!cx.update(|_, cx| view.read(cx).commit_picker.loading));
        assert!(cx.debug_bounds("commit-menu").is_some());

        // Clicking elsewhere dismisses an open menu.
        cx.simulate_click(gpui_kit::point(px(950.), px(350.)), Default::default());
        draw(cx);
        assert!(!cx.update(|_, cx| view.read(cx).commit_picker.open));
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(cx.debug_bounds("commit-menu").is_none());
    }

    #[gpui::test]
    fn pr_description_fades_out_and_reentry_cancels_exit(cx: &mut TestAppContext) {
        struct Host;
        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .p_4()
                    .child(
                        super::interactive_pill()
                            .w(px(200.))
                            .child(crate::app::header::PrDescription {
                                id: "animated-pr-description".into(),
                                pull_request: crate::model::PullRequest {
                                    number: 14,
                                    title: "Refine the UI".into(),
                                    body: "The PR description.".into(),
                                    ..Default::default()
                                },
                            }),
                    )
            }
        }
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| Host);
        draw(cx);
        assert!(cx.debug_bounds("pr-description-content").is_none());
        let title = cx.debug_bounds("pr-title-text").unwrap();
        let outside = gpui_kit::point(px(700.), px(400.));
        cx.simulate_mouse_move(title.center(), None, Default::default());
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        let settled = cx.debug_bounds("pr-description-content").unwrap();

        cx.simulate_mouse_move(outside, None, Default::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(150));
        draw(cx);
        assert!(
            cx.debug_bounds("pr-description-content").is_some(),
            "retain the card for its exit"
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        draw(cx);
        assert!(
            cx.debug_bounds("pr-description-content").is_some(),
            "retain it midway through fading"
        );

        // Re-enter during the fade; the pending close must not remove it later.
        cx.simulate_mouse_move(title.center(), None, Default::default());
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert_eq!(cx.debug_bounds("pr-description-content"), Some(settled));
        cx.simulate_mouse_move(settled.center(), None, Default::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(200));
        draw(cx);
        assert!(cx.debug_bounds("pr-description-content").is_some());

        cx.simulate_mouse_move(outside, None, Default::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(150));
        draw(cx);
        assert!(cx.debug_bounds("pr-description-content").is_some());
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(
            cx.debug_bounds("pr-description-content").is_none(),
            "unmount after the fade finishes"
        );
    }

    #[gpui::test]
    fn settings_change_the_diff_layout_and_are_saved(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let data_dir = std::env::temp_dir().join(format!("sift-settings-{}", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| Sift {
            data_dir: data_dir.clone(),
            ..fixture(window, cx)
        });
        cx.update(|window, cx| view.update(cx, |app, cx| app.open_settings(window, cx)));
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(cx.debug_bounds("settings-modal").is_some());

        let layout = cx.debug_bounds("diff-layout").unwrap();
        cx.simulate_click(
            gpui_kit::point(layout.right() - px(12.), layout.center().y),
            Default::default(),
        );
        draw(cx);
        cx.update(|_, cx| {
            let app = view.read(cx);
            assert_eq!(app.settings.diff_layout, crate::settings::DiffLayout::Split);
            assert!(app.diff.read(cx).is_split(cx));
        });
        let saved = crate::client_state::ClientState::load(&data_dir).unwrap();
        assert_eq!(saved.settings.diff_layout, crate::settings::DiffLayout::Split);

        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(50));
        draw(cx);
        assert!(
            cx.debug_bounds("settings-modal").is_some(),
            "keep the modal while it fades out"
        );
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(
            cx.debug_bounds("settings-modal").is_none(),
            "unmount after the fade finishes"
        );
        let _ = std::fs::remove_dir_all(&data_dir);
    }

    #[gpui::test]
    fn pr_actions_offer_draft_toggle_and_confirm_merges(cx: &mut TestAppContext) {
        use crate::app::pr_actions::MergeMethod;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let url = "https://github.com/sift-test/widget/pull/7".to_string();
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.review.as_mut().unwrap().pull_request = Some(crate::model::PullRequest {
                number: 7,
                title: "Add PR controls".into(),
                url: url.clone(),
                state: "OPEN".into(),
                base_ref_name: "main".into(),
                ..Default::default()
            });
            app
        });
        draw(cx);
        let pill = cx.debug_bounds("pr-status-pill").expect("status pill");
        cx.simulate_click(pill.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("pr-actions-menu").is_some());
        assert!(cx.debug_bounds("pr-draft-toggle").is_some());

        cx.update(|_, cx| {
            view.update(cx, |app, cx| {
                assert_eq!(app.pr_actions.url, url);
                app.pr_actions.methods = Some(Ok(vec![MergeMethod::Squash, MergeMethod::Rebase]));
                cx.notify();
            })
        });
        draw(cx);
        assert!(cx.debug_bounds("pr-merge-rebase").is_some());
        let squash = cx.debug_bounds("pr-merge-squash").expect("squash option");
        cx.simulate_click(squash.center(), Default::default());
        draw(cx);
        cx.update(|_, cx| {
            assert_eq!(view.read(cx).pr_actions.confirm, Some(MergeMethod::Squash))
        });
        assert!(cx.debug_bounds("confirm-merge").is_some());
        assert!(cx.debug_bounds("pr-merge-squash").is_none());

        let cancel = cx.debug_bounds("cancel-merge").unwrap();
        cx.simulate_click(cancel.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("confirm-merge").is_none());
        assert!(cx.debug_bounds("pr-merge-squash").is_some());
    }

    #[gpui::test]
    fn intent_view_toggles_renders_chapters_and_jumps_to_full_diff(cx: &mut TestAppContext) {
        use crate::model::{
            IntentChapter, IntentCoverage, IntentDiffLine, IntentMechanicalFile, IntentSlice,
            OutsideIntentItem, ProviderInfo, ReviewIntent,
        };

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            crate::app::bind_shortcuts(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.providers_loaded = true;
            app.providers = vec![ProviderInfo {
                id: "codex".into(),
                label: "Codex".into(),
                transport: "stdio".into(),
                install_hint: "Install Codex".into(),
                available: true,
            }];
            app.intent_state.cache_checked = true;
            app
        });

        let settle = |cx: &mut VisualTestContext| {
            draw(cx);
            cx.executor()
                .advance_clock(super::depth_slider::DEPTH_MOTION_DURATION);
            draw(cx);
        };

        draw(cx);
        assert!(cx.debug_bounds("intent-view").is_none());
        assert!(cx.debug_bounds("depth-slider").is_some());

        // Clicking stop 1 (Intent) starts the non-overlapping paper-fold transition.
        let stop_intent = cx
            .debug_bounds("depth-stop-1")
            .expect("depth slider intent stop");
        cx.simulate_click(stop_intent.center(), Default::default());
        draw(cx);
        cx.executor()
            .advance_clock(super::depth_slider::DEPTH_MOTION_DURATION / 2);
        draw(cx);
        assert!(cx.debug_bounds("depth-morph-stage").is_some());
        assert!(cx.debug_bounds("depth-morph-intent-layer").is_some());
        assert!(cx.debug_bounds("depth-morph-diff-layer").is_some());

        // Once settled, the paper-fold stage clears and shows the pre-run agent prompt.
        settle(cx);
        assert!(cx.debug_bounds("depth-morph-stage").is_none());
        assert!(cx.debug_bounds("intent-prompt").is_some());
        assert!(cx.debug_bounds("intent-run-agent").is_some());
        assert!(cx.debug_bounds("intent-run-heuristic").is_some());

        // Hydrating an intent result renders summary, callout, chapters, slices, and mechanical fold.
        cx.update(|_, cx| {
            view.update(cx, |app, cx| {
                app.intent_state.set_intent(Some(ReviewIntent {
                    version: 1,
                    digest: "digest-1".into(),
                    generated_at: "2026-12-13T00:00:00Z".into(),
                    source: "agent".into(),
                    provider: Some("codex".into()),
                    provider_label: Some("Codex".into()),
                    note: None,
                    summary: "Enforces checkout boundary checks.".into(),
                    outside_intent: vec![OutsideIntentItem {
                        id: "outside-1".into(),
                        title: "Lockfile edited".into(),
                        reason: "Unexpected lockfile churn".into(),
                        risk: "low".into(),
                        path: "file00001.rs".into(),
                        start_line: Some(1),
                        end_line: Some(1),
                    }],
                    chapters: vec![IntentChapter {
                        id: "chapter-1".into(),
                        title: "Harden write boundary".into(),
                        summary: String::new(),
                        slices: vec![IntentSlice {
                            id: "slice-1".into(),
                            path: "file00000.rs".into(),
                            tier: "core".into(),
                            rationale: "Checks .git containment before writing.".into(),
                            start_line: 10,
                            end_line: 12,
                            added: 2,
                            removed: 1,
                            lines: vec![
                                IntentDiffLine {
                                    kind: "hunk".into(),
                                    old_line: None,
                                    new_line: None,
                                    text: "@@ -10,2 +10,3 @@".into(),
                                },
                                IntentDiffLine {
                                    kind: "add".into(),
                                    old_line: None,
                                    new_line: Some(10),
                                    text: "if path.contains(\".git\") { return false; }".into(),
                                },
                            ],
                        }],
                    }],
                    mechanical: vec![IntentMechanicalFile {
                        path: "file00002.rs".into(),
                        reason: "Lockfile update".into(),
                        added: 12,
                        removed: 4,
                    }],
                    coverage: IntentCoverage {
                        shown_lines: 3,
                        total_lines: 19,
                        shown_files: 2,
                        total_files: 3,
                        mechanical_lines: 16,
                        mechanical_files: 1,
                    },
                }));
                cx.notify();
            });
        });
        draw(cx);

        assert!(cx.debug_bounds("intent-view").is_some());
        assert!(cx.debug_bounds("intent-summary-card").is_some());
        assert!(cx.debug_bounds("intent-outside-card").is_some());
        assert!(cx.debug_bounds("intent-chapter-chapter-1").is_some());
        assert!(cx.debug_bounds("intent-slice-slice-1").is_some());
        assert!(cx.debug_bounds("intent-slice-code-slice-1").is_some());
        assert!(cx.debug_bounds("intent-mechanical-card").is_some());

        // Clicking stop 0 (Overview) folds the slice code pleat shut while keeping the file row.
        let stop_overview = cx
            .debug_bounds("depth-stop-0")
            .expect("depth slider overview stop");
        cx.simulate_click(stop_overview.center(), Default::default());
        draw(cx);
        cx.executor()
            .advance_clock(super::depth_slider::DEPTH_MOTION_DURATION / 2);
        draw(cx);
        assert_eq!(
            cx.update(|_, cx| view.read(cx).review_depth),
            super::ReviewDepth::Overview
        );
        // Mid-fold: code pleat is still folding before closing cleanly once settled.
        assert!(cx.debug_bounds("intent-slice-code-slice-1").is_some());
        settle(cx);
        assert!(cx.debug_bounds("intent-slice-slice-1").is_some());
        assert!(cx.debug_bounds("intent-slice-code-slice-1").is_none());

        // Stepping in with cmd-] unfolds the core pleat back open at Intent depth.
        cx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            focus.focus(window, cx);
        });
        cx.simulate_keystrokes("cmd-]");
        settle(cx);
        assert_eq!(
            cx.update(|_, cx| view.read(cx).review_depth),
            super::ReviewDepth::Intent
        );
        assert!(cx.debug_bounds("intent-slice-code-slice-1").is_some());

        cx.simulate_keystrokes("cmd-]");
        settle(cx);
        assert_eq!(
            cx.update(|_, cx| view.read(cx).review_depth),
            super::ReviewDepth::Expanded
        );
        assert!(cx.update(|_, cx| view.read(cx).intent_state.mechanical_expanded));

        // Jumping to a file unfolds smoothly back to Full Diff on that file.
        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.open_file_in_full_diff("file00000.rs".into(), window, cx);
            });
        });
        settle(cx);
        assert!(cx.debug_bounds("intent-view").is_none());
        assert_eq!(
            cx.update(|_, cx| view.read(cx).review_depth),
            super::ReviewDepth::FullDiff
        );
        assert_eq!(
            cx.update(|_, cx| view.read(cx).file.clone()),
            Some("file00000.rs".into())
        );
    }

    #[gpui::test]
    fn architecture_view_prompts_before_agent_and_renders_interactive_diagram(
        cx: &mut TestAppContext,
    ) {
        use crate::model::{
            ArchitectureDiagram, ArchitectureEdge, ArchitectureLayer, ArchitectureNode,
            ProviderInfo,
        };

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            crate::app::bind_shortcuts(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.providers_loaded = true;
            app.providers = vec![ProviderInfo {
                id: "codex".into(),
                label: "Codex".into(),
                transport: "stdio".into(),
                install_hint: "Install Codex".into(),
                available: true,
            }];
            app.architecture_state.cache_checked = true;
            app
        });

        draw(cx);
        // Opening Diagram with no cached graph shows the explicit pre-run confirmation prompt.
        let toggle = cx
            .debug_bounds("architecture-view-toggle")
            .expect("diagram toggle");
        cx.simulate_click(toggle.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("architecture-prompt").is_some());
        assert!(cx.debug_bounds("architecture-run-agent").is_some());
        assert!(cx.debug_bounds("architecture-run-heuristic").is_some());

        // Hydrating a diagram renders the layered canvas and interactive nodes.
        cx.update(|_, cx| {
            view.update(cx, |app, cx| {
                app.architecture_state.diagram = Some(ArchitectureDiagram {
                    version: 1,
                    digest: "d1".into(),
                    generated_at: "2026-12-13T00:00:00Z".into(),
                    source: "agent".into(),
                    provider: Some("codex".into()),
                    provider_label: Some("Codex".into()),
                    note: None,
                    title: "Architecture Shift".into(),
                    summary: "Adds intent and diagram RPCs.".into(),
                    layers: vec![
                        ArchitectureLayer {
                            id: "ui".into(),
                            label: "UI".into(),
                        },
                        ArchitectureLayer {
                            id: "host".into(),
                            label: "Host".into(),
                        },
                    ],
                    nodes: vec![
                        ArchitectureNode {
                            id: "ui-node".into(),
                            label: "Diagram View".into(),
                            layer: "ui".into(),
                            kind: "added".into(),
                            summary: "Renders interactive architecture graph.".into(),
                            files: vec!["file00000.rs".into()],
                            added: 20,
                            removed: 0,
                        },
                        ArchitectureNode {
                            id: "host-node".into(),
                            label: "Host RPC".into(),
                            layer: "host".into(),
                            kind: "modified".into(),
                            summary: "Exposes reviewArchitecture.".into(),
                            files: vec!["file00001.rs".into()],
                            added: 10,
                            removed: 2,
                        },
                    ],
                    edges: vec![ArchitectureEdge {
                        id: "e1".into(),
                        from: "ui-node".into(),
                        to: "host-node".into(),
                        label: "reviewArchitecture".into(),
                        kind: "added".into(),
                    }],
                });
                cx.notify();
            });
        });
        draw(cx);
        assert!(cx.debug_bounds("architecture-view").is_some());
        assert!(cx.debug_bounds("architecture-canvas").is_some());

        // Clicking a node opens the right-hand inspector with clickable files.
        let node_bounds = cx.debug_bounds("arch-node-ui-node").expect("ui node");
        cx.simulate_click(node_bounds.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("architecture-inspector").is_some());

        // Clicking the file inside the inspector jumps straight to Full Diff on that file.
        let file_row = cx
            .debug_bounds("arch-inspector-file-file00000.rs")
            .expect("inspector file row");
        cx.simulate_click(file_row.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("architecture-view").is_none());
        assert_eq!(
            cx.update(|_, cx| view.read(cx).file.clone()),
            Some("file00000.rs".into())
        );
    }
}
