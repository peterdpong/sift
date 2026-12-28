use super::*;
use super::branch_popover::BranchForm;
use super::controls::*;
use super::popover::*;
use super::sidebar::SIDEBAR_WIDTH;
use crate::theme::*;
use gpui_kit::{
    assets::IconName,
    base::{Popover, motion},
};

impl Sift {
    pub(super) fn render_branch_popover(
        &self,
        repo: &str,
        project_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = format!("add-{repo}");
        let anchored = |form: &&BranchForm| form.anchor.as_deref() == Some(id.as_str());
        let requested = self.branch_popover.form.as_ref().filter(anchored).is_some();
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
                icon_pill_button(
                    SharedString::from(id.clone()),
                    format!("Open diff in {project_name}"),
                    IconName::Plus,
                )
                .selected(requested)
                .aria_expanded(open.is_some())
                .debug_selector({
                    let id = id.clone();
                    move || id.clone()
                }),
            );

        animated.render(base, content).into_any_element()
    }
}

impl Render for Sift {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let viewed = self.state.viewed.iter().filter(|(path, _)| self.is_file_viewed(path))
            .map(|(path, digest)| (path.clone(), digest.clone())).collect();
        self.file_list.update(cx, |list, cx| {
            list.sync_status(self.file.as_deref(), &viewed, self.loading, cx)
        });

        let files = self.review.iter().flat_map(|review| &review.files).map(|file| {
            let patch = self.patches.get(&file.path);
            (file.path.clone(), DiffFileStatus {
                counts: (file.added, file.removed),
                deferred: patch.is_some_and(|patch| patch.deferred),
                loading: self.loading_patches.contains(&file.path),
                viewed: self.is_file_viewed(&file.path),
                disabled: !self.loading && !self.patch_loading && patch.is_none_or(|patch| patch.too_large || patch.digest.is_empty()),
            })
        }).collect();
        self.diff.update(cx, |diff, cx| diff.sync_status(DiffViewStatus {
            path: self.file.clone(), loading: self.loading || self.patch_loading, files,
        }, cx));

        let content =
            if self.review.is_some() {
                column()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(self.diff_view_header(cx))
                    .child(
                        row()
                            .items_start()
                            .gap_0()
                            .flex_1()
                            .min_h_0()
                            .child(self.file_list.clone())
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .child(self.diff.clone().cached(StyleRefinement::default().size_full())),
                            ),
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
                if let Some(path) = this.file.clone() {
                    cx.write_to_clipboard(ClipboardItem::new_string(path));
                    this.show_info("Copied file path", cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &OpenSettings, window, cx| this.open_settings(window, cx)),
            )
            .on_action(cx.listener(|this, _: &FindInDiff, window, cx| {
                if this.review.is_some()
                    && this.file.is_some()
                    && !this.branch_popover.is_open()
                    && !this.settings_open
                    && !this.command_palette_open
                {
                    this.diff.update(cx, |diff, cx| diff.toggle_find(window, cx));
                }
            }))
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
            .children(self.command_palette(window, cx))
            .children(self.queue_hover_card(window, cx))
            .children(self.row_action_menu(window, cx))
            .child(self.toasts.clone())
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
        let mut subscriptions = Sift::subscribe_to_views(&file_list, &diff, window, cx);
        let (queue, queue_sub) = super::ReviewQueueState::new(window, cx);
        subscriptions.push(queue_sub);
        Sift {
            sidebar_collapsed: false,
            sidebar_focus: cx.focus_handle(),
            queue,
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
            loading_patches: Default::default(),
            diff,
            file_list,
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
            toasts: cx.new(|_| crate::app::toast::Toasts::default()),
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
                last_tab_id: None,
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
        cx.simulate_input("settings");
        cx.simulate_keystrokes("enter");
        assert!(!open(cx));
        assert!(cx.update(|_, cx| view.read(cx).settings_open));
        assert!(cx.update(|window, cx| view.read(cx).settings_focus.is_focused(window)));
        assert!(cx.debug_bounds("settings-modal").is_some());
        cx.simulate_keystrokes("escape");
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(cx.update(|_, cx| !view.read(cx).settings_open));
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
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        cx.simulate_click(gpui_kit::point(px(5.), px(5.)), Default::default());
        draw(cx);
        assert!(
            cx.debug_bounds("command-palette").is_some(),
            "keep the palette mounted while it fades out"
        );
        cx.executor().advance_clock(MOTION_DURATION);
        assert!(!open(cx), "clicking outside closes it after the fade");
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
            assert!(app.toasts.read(cx).is_empty());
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
                last_tab_id: None,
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
        let plus = cx.debug_bounds("add-/repo").unwrap();
        assert!(cx.debug_bounds("review-popover").is_none());

        cx.simulate_click(plus.center(), Default::default());
        settle(cx);
        let popover = cx.debug_bounds("review-popover").unwrap();
        assert!(popover.top() >= plus.bottom());
        assert!(cx.update(|window, cx| view.read(cx).branch_popover.focus.is_focused(window)));

        // Moving onto the popover keeps its anchor trigger visible and clickable.
        cx.simulate_mouse_move(popover.center(), None, Default::default());
        draw(cx);
        assert_eq!(cx.debug_bounds("add-/repo"), Some(plus));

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
            assert!(app.toasts.read(cx).is_empty());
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
        let line = px(crate::app::controls::HEADER_PILL_LINE_HEIGHT);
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
        let all_commits = cx.debug_bounds("all-commits").unwrap();
        assert_eq!(menu.left(), pill.left(), "align the menu with its pill");
        assert!(menu.top() >= pill.bottom());
        assert_eq!(
            all_commits.size.height,
            px(super::HEADER_PILL_HEIGHT),
            "single-line dropdown rows match pill button height"
        );
        assert_eq!(
            all_commits.left() - menu.left(),
            px(crate::app::popover::DROPDOWN_PADDING + 1.),
            "inset menu items by the dropdown padding plus border"
        );
        assert_eq!(
            menu.right() - all_commits.right(),
            px(crate::app::popover::DROPDOWN_PADDING + 1.),
            "inset menu items symmetrically on the right"
        );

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
        let title = cx.debug_bounds("settings-title").unwrap();
        let general = cx.debug_bounds("settings-section-label-General").unwrap();
        let appearance = cx
            .debug_bounds("settings-section-label-Appearance")
            .unwrap();
        assert_eq!(title.left(), general.left());
        assert_eq!(title.left(), appearance.left());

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
    fn pull_request_order_setting_reorders_sidebar_rows_and_saves(cx: &mut TestAppContext) {
        use crate::model::{PullRequestQueue, PullRequestQueueItem, PullRequestQueueRole};
        use crate::workspace_state::Project;
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let data_dir =
            std::env::temp_dir().join(format!("sift-pr-order-{}", std::process::id()));
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = Sift {
                data_dir: data_dir.clone(),
                ..fixture(window, cx)
            };
            app.workspace.projects = vec![Project {
                repo: "/repo".into(),
                name: "sift".into(),
                collapsed: false,
                last_tab_id: None,
                tabs: Vec::new(),
            }];
            app.queue.pull_requests.insert(
                "/repo".into(),
                PullRequestQueue {
                    repo: "/repo".into(),
                    items: vec![
                        PullRequestQueueItem {
                            number: 42,
                            title: "Authored older".into(),
                            url: "https://github.com/org/sift/pull/42".into(),
                            author: "me".into(),
                            state: "OPEN".into(),
                            head_ref_name: "feat/one".into(),
                            base_ref_name: "main".into(),
                            updated_at: "2026-06-15T10:00:00Z".into(),
                            role: PullRequestQueueRole::Authored,
                            ..Default::default()
                        },
                        PullRequestQueueItem {
                            number: 55,
                            title: "Review requested newer".into(),
                            url: "https://github.com/org/sift/pull/55".into(),
                            author: "teammate".into(),
                            state: "OPEN".into(),
                            head_ref_name: "fix/two".into(),
                            base_ref_name: "main".into(),
                            updated_at: "2026-06-15T12:00:00Z".into(),
                            role: PullRequestQueueRole::ReviewRequested,
                            ..Default::default()
                        },
                    ],
                    unavailable_reason: None,
                },
            );
            app
        });

        draw(cx);
        assert!(
            cx.debug_bounds("queue-pr-row-42").unwrap().top()
                < cx.debug_bounds("queue-pr-row-55").unwrap().top(),
            "mine-first default places authored PR before review-requested PR"
        );

        cx.update(|window, cx| view.update(cx, |app, cx| app.open_settings(window, cx)));
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);

        let modal = cx.debug_bounds("settings-modal").unwrap();
        let order = cx.debug_bounds("pull-request-order").unwrap();
        assert!(
            order.right() <= modal.right() - px(crate::theme::POPOVER_PADDING),
            "order control fits inside the settings modal ({:?} vs {:?})",
            order,
            modal
        );

        let reviews_first = cx.debug_bounds("pull-request-order-1").unwrap();
        cx.simulate_click(reviews_first.center(), Default::default());
        draw(cx);

        cx.update(|_, cx| {
            assert_eq!(
                view.read(cx).settings.pull_request_order,
                crate::settings::PullRequestOrder::ReviewsFirst
            );
        });
        assert!(
            cx.debug_bounds("queue-pr-row-55").unwrap().top()
                < cx.debug_bounds("queue-pr-row-42").unwrap().top(),
            "reviews-first places review-requested PR before authored PR"
        );
        let saved = crate::client_state::ClientState::load(&data_dir).unwrap();
        assert_eq!(
            saved.settings.pull_request_order,
            crate::settings::PullRequestOrder::ReviewsFirst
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
        let menu = cx.debug_bounds("pr-actions-menu").expect("pr actions menu");
        let draft = cx
            .debug_bounds("pr-draft-toggle")
            .expect("pr draft toggle");
        assert_eq!(
            draft.size.height,
            px(super::HEADER_PILL_HEIGHT),
            "PR menu rows match pill button height"
        );
        assert_eq!(
            draft.left() - menu.left(),
            px(crate::app::popover::DROPDOWN_PADDING + 1.),
            "inset PR menu rows by the dropdown padding plus border"
        );
        assert_eq!(
            menu.right() - draft.right(),
            px(crate::app::popover::DROPDOWN_PADDING + 1.),
            "inset PR menu rows symmetrically on the right"
        );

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
    fn review_queue_sidebar_filters_sections_and_shows_hover_cards(cx: &mut TestAppContext) {
        use crate::model::{
            LocalBranchItem, LocalQueue, PullRequestQueue, PullRequestQueueItem,
            PullRequestQueueRole, WorkingTreeQueueItem,
        };
        use crate::workspace_state::Project;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            cx.set_reduce_motion(true);
        });

        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.workspace.projects = vec![Project {
                repo: "/repo".into(),
                name: "sift".into(),
                collapsed: false,
                last_tab_id: None,
                tabs: Vec::new(),
            }];
            app.queue.local.insert(
                "/repo".into(),
                LocalQueue {
                    repo: "/repo".into(),
                    default_base: "origin/main".into(),
                    working_tree: WorkingTreeQueueItem {
                        branch: "agent/queue".into(),
                        sha: "1234567890abcdef".into(),
                        changed_files: 2,
                        staged_files: 1,
                        unstaged_files: 1,
                        untracked_files: 0,
                        dirty: true,
                    },
                    branches: vec![
                        LocalBranchItem {
                            name: "main".into(),
                            ref_name: "refs/heads/main".into(),
                            sha: "0000000000000000".into(),
                            is_default: true,
                            ahead: 0,
                            ..Default::default()
                        },
                        LocalBranchItem {
                            name: "agent/queue".into(),
                            ref_name: "refs/heads/agent/queue".into(),
                            sha: "1234567890abcdef".into(),
                            current: true,
                            ahead: 3,
                            subject: "Build sidebar queue".into(),
                            author: "Agent".into(),
                            updated_at: "2026-06-15T11:00:00Z".into(),
                            ..Default::default()
                        },
                    ],
                },
            );
            app.queue.pull_requests.insert(
                "/repo".into(),
                PullRequestQueue {
                    repo: "/repo".into(),
                    items: vec![
                        PullRequestQueueItem {
                            number: 42,
                            title: "Add review queue sidebar".into(),
                            body: "Shows PRs and local branches.".into(),
                            url: "https://github.com/org/sift/pull/42".into(),
                            author: "me".into(),
                            state: "OPEN".into(),
                            is_draft: false,
                            head_ref_name: "agent/queue".into(),
                            base_ref_name: "main".into(),
                            updated_at: "2026-06-15T11:30:00Z".into(),
                            additions: 120,
                            deletions: 15,
                            changed_files: 5,
                            review_decision: Some("REVIEW_REQUIRED".into()),
                            role: PullRequestQueueRole::Authored,
                        },
                        PullRequestQueueItem {
                            number: 55,
                            title: "Fix parser edge case".into(),
                            body: String::new(),
                            url: "https://github.com/org/sift/pull/55".into(),
                            author: "teammate".into(),
                            state: "OPEN".into(),
                            is_draft: false,
                            head_ref_name: "fix/parser".into(),
                            base_ref_name: "main".into(),
                            updated_at: "2026-06-15T10:00:00Z".into(),
                            additions: 10,
                            deletions: 2,
                            changed_files: 1,
                            review_decision: None,
                            role: PullRequestQueueRole::ReviewRequested,
                        },
                    ],
                    unavailable_reason: None,
                },
            );
            app
        });

        draw(cx);
        assert!(cx.debug_bounds("repo-switcher-trigger").is_some());
        assert!(cx.debug_bounds("queue-working-tree-row").is_some());
        let pr42 = cx.debug_bounds("queue-pr-row-42").unwrap();
        assert!(cx.debug_bounds("queue-pr-row-55").is_some());
        assert!(cx.debug_bounds("queue-branch-row-0").is_some());
        // Default branch with 0 commits ahead is hidden.
        assert!(cx.debug_bounds("queue-branch-row-1").is_none());

        // Hovering a PR row opens its rich metadata hover card to the right of the sidebar.
        cx.simulate_mouse_move(pr42.center(), None, Default::default());
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(250));
        draw(cx);
        draw(cx);
        let card = cx.debug_bounds("queue-pr-/repo-42-card").unwrap();
        assert!(
            (card.left() - px(super::SIDEBAR_WIDTH + crate::theme::UI_SPACING)).abs() <= px(0.5),
            "hover card aligns with the header pills to the right of the sidebar: {pr42:?}, {card:?}"
        );

        // Moving directly to another row updates the shared hover card immediately
        // (without waiting for the initial open delay) and moves it toward the new row.
        let pr55 = cx.debug_bounds("queue-pr-row-55").unwrap();
        cx.simulate_mouse_move(pr55.center(), None, Default::default());
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(cx.debug_bounds("queue-pr-/repo-42-card").is_none());
        let next_card = cx.debug_bounds("queue-pr-/repo-55-card").unwrap();
        assert_eq!(next_card.left(), card.left());
        assert!(next_card.top() > card.top());

        // Filtering narrows to only sections with matching items.
        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.queue
                    .filter_input
                    .update(cx, |input, cx| input.set_value("parser", window, cx));
            });
        });
        draw(cx);
        assert!(cx.debug_bounds("section-pull-requests").is_some());
        assert!(cx.debug_bounds("section-local-branches").is_none());
        assert!(cx.debug_bounds("queue-pr-row-42").is_none());
        assert!(cx.debug_bounds("queue-pr-row-55").is_some());
        assert!(cx.debug_bounds("queue-branch-row-0").is_none());

        // A query matching nothing hides all sections and shows a single global empty message.
        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.queue
                    .filter_input
                    .update(cx, |input, cx| input.set_value("does-not-exist", window, cx));
            });
        });
        draw(cx);
        assert!(cx.debug_bounds("section-pull-requests").is_none());
        assert!(cx.debug_bounds("section-local-branches").is_none());
        assert!(cx.debug_bounds("queue-working-tree-row").is_none());
        assert!(cx.debug_bounds("queue-status-message").is_some());
    }

    #[gpui::test]
    fn repo_switcher_opens_and_lists_projects(cx: &mut TestAppContext) {
        use crate::workspace_state::Project;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            cx.set_reduce_motion(true);
        });

        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.workspace.projects = vec![
                Project {
                    repo: "/first".into(),
                    name: "first".into(),
                    collapsed: false,
                    last_tab_id: None,
                    tabs: Vec::new(),
                },
                Project {
                    repo: "/second".into(),
                    name: "second".into(),
                    collapsed: false,
                    last_tab_id: None,
                    tabs: Vec::new(),
                },
            ];
            app
        });

        draw(cx);
        let trigger = cx.debug_bounds("repo-switcher-trigger").unwrap();
        assert!(cx.debug_bounds("repo-switcher-menu").is_none());

        cx.simulate_click(trigger.center(), Default::default());
        draw(cx);
        draw(cx);
        assert!(cx.update(|_, cx| view.read(cx).queue.repo_switcher_open));
        let menu = cx.debug_bounds("repo-switcher-menu").unwrap();
        let plus = cx.debug_bounds("add-/first").unwrap();
        let first_repo = cx.debug_bounds("switcher-repo-/first").unwrap();
        let open_repo = cx.debug_bounds("switcher-open-repo").unwrap();
        assert_eq!(menu.left(), trigger.left(), "align the menu with its trigger");
        assert_eq!(menu.right(), plus.right(), "align the menu with the sidebar header");
        assert!(menu.top() >= trigger.bottom());
        assert!(
            trigger.size.width > px(150.),
            "repo switcher trigger fills the sidebar header: {trigger:?}"
        );
        for item in [first_repo, open_repo] {
            assert_eq!(
                item.size.height,
                px(super::HEADER_PILL_HEIGHT),
                "repo switcher rows match pill button height"
            );
            assert_eq!(
                item.left() - menu.left(),
                px(crate::app::popover::DROPDOWN_PADDING + 1.),
                "inset repo switcher rows by the dropdown padding plus border"
            );
            assert_eq!(
                menu.right() - item.right(),
                px(crate::app::popover::DROPDOWN_PADDING + 1.),
                "inset repo switcher rows symmetrically on the right"
            );
        }

        // Hovering a repo row reveals its three-dot button; clicking it opens
        // the repo action menu while keeping the repo switcher visible underneath.
        cx.simulate_mouse_move(first_repo.center(), None, Default::default());
        draw(cx);
        let repo_more = cx.debug_bounds("repo-actions-/first").unwrap();
        cx.simulate_click(repo_more.center(), Default::default());
        draw(cx);
        let row_menu = cx.debug_bounds("row-action-menu").unwrap();
        let copy_path = cx.debug_bounds("row-action-copy-repo-path").unwrap();
        let remove_repo = cx.debug_bounds("row-action-remove-repo").unwrap();
        assert!(cx.debug_bounds("row-action-fetch-repo").is_some());
        assert!(cx.update(|_, cx| view.read(cx).queue.repo_switcher_open));
        for item in [copy_path, remove_repo] {
            assert_eq!(item.size.height, px(super::HEADER_PILL_HEIGHT));
            assert_eq!(
                item.left() - row_menu.left(),
                px(crate::app::popover::DROPDOWN_PADDING + 1.),
            );
            assert_eq!(
                row_menu.right() - item.right(),
                px(crate::app::popover::DROPDOWN_PADDING + 1.),
            );
        }

        // Clicking outside dismisses only the repo action menu first.
        cx.simulate_click(gpui_kit::point(px(900.), px(500.)), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("row-action-menu").is_none());
        assert!(cx.update(|_, cx| view.read(cx).queue.repo_switcher_open));

        // Right-clicking a repo row opens the same menu and Copy path closes both.
        cx.simulate_mouse_down(first_repo.center(), gpui_kit::MouseButton::Right, Default::default());
        cx.simulate_mouse_up(first_repo.center(), gpui_kit::MouseButton::Right, Default::default());
        draw(cx);
        let copy_path = cx.debug_bounds("row-action-copy-repo-path").unwrap();
        cx.simulate_click(copy_path.center(), Default::default());
        draw(cx);
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()),
            Some("/first".into())
        );
        assert!(cx.debug_bounds("row-action-menu").is_none());
        assert!(cx.update(|_, cx| !view.read(cx).queue.repo_switcher_open));
    }

    #[gpui::test]
    fn sidebar_row_menus_open_via_three_dots_and_right_click(cx: &mut TestAppContext) {
        use crate::model::{
            LocalBranchItem, LocalQueue, PullRequestQueue, PullRequestQueueItem,
            PullRequestQueueRole, WorkingTreeQueueItem,
        };
        use crate::workspace_state::Project;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            cx.set_reduce_motion(true);
        });

        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.workspace.projects = vec![Project {
                repo: "/repo".into(),
                name: "sift".into(),
                collapsed: false,
                last_tab_id: None,
                tabs: Vec::new(),
            }];
            app.queue.local.insert(
                "/repo".into(),
                LocalQueue {
                    repo: "/repo".into(),
                    default_base: "origin/main".into(),
                    working_tree: WorkingTreeQueueItem {
                        branch: "checked-out".into(),
                        sha: "1111111111111111".into(),
                        ..Default::default()
                    },
                    branches: vec![
                        LocalBranchItem {
                            name: "feature/deletable".into(),
                            ref_name: "refs/heads/feature/deletable".into(),
                            sha: "2222222222222222".into(),
                            current: false,
                            ahead: 2,
                            ..Default::default()
                        },
                        LocalBranchItem {
                            name: "checked-out".into(),
                            ref_name: "refs/heads/checked-out".into(),
                            sha: "1111111111111111".into(),
                            current: true,
                            ahead: 1,
                            ..Default::default()
                        },
                    ],
                },
            );
            app.queue.pull_requests.insert(
                "/repo".into(),
                PullRequestQueue {
                    repo: "/repo".into(),
                    items: vec![PullRequestQueueItem {
                        number: 42,
                        title: "Add review queue".into(),
                        body: String::new(),
                        url: "https://github.com/org/repo/pull/42".into(),
                        author: "alice".into(),
                        state: "OPEN".into(),
                        is_draft: false,
                        head_ref_name: "feature/queue".into(),
                        base_ref_name: "main".into(),
                        updated_at: "2026-06-15T11:00:00Z".into(),
                        additions: 10,
                        deletions: 2,
                        changed_files: 1,
                        review_decision: None,
                        role: PullRequestQueueRole::Authored,
                    }],
                    unavailable_reason: None,
                },
            );
            app
        });

        draw(cx);
        let initial_epoch = cx.update(|_, cx| view.read(cx).review_epoch);
        // Hovering a non-current local branch reveals its three-dot button;
        // clicking it opens the menu without selecting the branch diff, and
        // allows entering/cancelling delete confirmation.
        let deletable_row = cx.debug_bounds("queue-branch-row-0").unwrap();
        cx.simulate_mouse_move(deletable_row.center(), None, Default::default());
        draw(cx);
        let branch_more = cx.debug_bounds("queue-branch-actions-0").unwrap();
        cx.simulate_click(branch_more.center(), Default::default());
        draw(cx);
        cx.update(|_, cx| {
            let app = view.read(cx);
            assert!(!app.loading, "clicking row actions must not load the branch diff");
            assert_eq!(app.review_epoch, initial_epoch);
        });
        let menu = cx.debug_bounds("row-action-menu").unwrap();
        let delete_btn = cx.debug_bounds("row-action-delete-branch").unwrap();
        assert_eq!(delete_btn.size.height, px(super::HEADER_PILL_HEIGHT));
        assert_eq!(
            delete_btn.left() - menu.left(),
            px(crate::app::popover::DROPDOWN_PADDING + 1.),
        );
        assert_eq!(
            menu.right() - delete_btn.right(),
            px(crate::app::popover::DROPDOWN_PADDING + 1.),
        );

        cx.simulate_click(delete_btn.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("confirm-row-action").is_some());
        let cancel_btn = cx.debug_bounds("cancel-row-action").unwrap();
        cx.simulate_click(cancel_btn.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("row-action-delete-branch").is_some());

        // Dismiss via click outside, then verify checked-out branch cannot enter delete confirm.
        cx.simulate_click(gpui_kit::point(px(900.), px(500.)), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("row-action-menu").is_none());

        let current_row = cx.debug_bounds("queue-branch-row-1").unwrap();
        cx.simulate_mouse_down(current_row.center(), gpui_kit::MouseButton::Right, Default::default());
        cx.simulate_mouse_up(current_row.center(), gpui_kit::MouseButton::Right, Default::default());
        draw(cx);
        let disabled_delete = cx.debug_bounds("row-action-delete-branch").unwrap();
        cx.simulate_click(disabled_delete.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("confirm-row-action").is_none());

        // Clicking a PR row's three-dot button opens PR actions without importing the PR diff.
        cx.simulate_click(gpui_kit::point(px(900.), px(500.)), Default::default());
        draw(cx);
        let pr_row = cx.debug_bounds("queue-pr-row-42").unwrap();
        cx.simulate_mouse_move(pr_row.center(), None, Default::default());
        draw(cx);
        let pr_more = cx.debug_bounds("queue-pr-actions-42").unwrap();
        cx.simulate_click(pr_more.center(), Default::default());
        draw(cx);
        assert!(
            cx.update(|_, cx| view.read(cx).queue.importing_pr.is_none()),
            "clicking PR row actions must not import the PR diff"
        );
        assert!(cx.debug_bounds("row-action-menu").is_some());

        // Right-clicking a PR row shows PR actions and copies the branch name.
        cx.simulate_click(gpui_kit::point(px(900.), px(500.)), Default::default());
        draw(cx);
        let pr_row = cx.debug_bounds("queue-pr-row-42").unwrap();
        cx.simulate_mouse_down(pr_row.center(), gpui_kit::MouseButton::Right, Default::default());
        cx.simulate_mouse_up(pr_row.center(), gpui_kit::MouseButton::Right, Default::default());
        draw(cx);
        assert!(cx.debug_bounds("row-action-open-pr").is_some());
        assert!(cx.debug_bounds("row-action-copy-pr-url").is_some());
        assert!(cx.debug_bounds("row-action-pr-draft-toggle").is_some());
        let copy_branch = cx.debug_bounds("row-action-copy-branch").unwrap();
        cx.simulate_click(copy_branch.center(), Default::default());
        draw(cx);
        assert_eq!(
            cx.read_from_clipboard().and_then(|c| c.text()),
            Some("feature/queue".into())
        );
        assert!(cx.debug_bounds("row-action-menu").is_none());
        assert!(cx.update(|_, cx| view.read(cx).queue.row_menu.is_none()));
    }

    #[gpui::test]
    fn review_queue_list_virtualizes_large_branch_lists(cx: &mut TestAppContext) {
        use crate::model::{LocalBranchItem, LocalQueue, WorkingTreeQueueItem};
        use crate::workspace_state::Project;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });

        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.workspace.projects = vec![Project {
                repo: "/repo".into(),
                name: "sift".into(),
                collapsed: false,
                last_tab_id: None,
                tabs: Vec::new(),
            }];
            let branches = (0..500)
                .map(|i| LocalBranchItem {
                    name: format!("agent/branch-{i:03}"),
                    ref_name: format!("refs/heads/agent/branch-{i:03}"),
                    sha: format!("{i:040x}"),
                    ahead: 1,
                    ..Default::default()
                })
                .collect();
            app.queue.local.insert(
                "/repo".into(),
                LocalQueue {
                    repo: "/repo".into(),
                    default_base: "origin/main".into(),
                    working_tree: WorkingTreeQueueItem {
                        branch: "main".into(),
                        sha: "0000000000000000".into(),
                        ..Default::default()
                    },
                    branches,
                },
            );
            app
        });

        draw(cx);
        cx.update(|_, cx| {
            let rendered = *view.read(cx).queue.rows_rendered.borrow();
            assert!(
                rendered > 0 && rendered < 100,
                "expected viewport-only rendering for 500 branches, rendered {rendered}"
            );
        });
    }

    #[gpui::test]
    fn bottom_toast_floats_centered_wraps_long_errors_and_auto_dismisses(cx: &mut TestAppContext) {
        use crate::app::toast::{
            ERROR_TOAST_DURATION, INFO_TOAST_DURATION, TOAST_MARGIN, TOAST_MAX_WIDTH, ToastKind,
        };

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (view, cx) = cx.add_window_view(fixture);
        draw(cx);
        let viewport = cx.update(|window, _| window.viewport_size());
        let header_before = cx.debug_bounds("diff-view-header").unwrap();
        assert!(cx.debug_bounds("toast-stack").is_none());

        // A short info message hugs its content near the bottom center without shifting layout.
        let short_id = cx
            .update(|_, cx| view.update(cx, |app, cx| app.show_info("Copied file path", cx)))
            .unwrap();
        assert_eq!(short_id, 0);
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);

        let header_after = cx.debug_bounds("diff-view-header").unwrap();
        assert_eq!(
            header_before, header_after,
            "floating toast must not shift the main layout"
        );
        let short_card = cx.debug_bounds("toast-0").unwrap();
        let short_message = cx.debug_bounds("toast-message-0").unwrap();
        let short_dismiss = cx.debug_bounds("dismiss-toast-0").unwrap();
        assert!(
            short_card.size.width < px(TOAST_MAX_WIDTH),
            "short toast should hug its text: {short_card:?}"
        );
        assert!(
            short_message.size.width > px(60.)
                && short_message.size.height <= px(crate::app::controls::HEADER_PILL_HEIGHT + 1.),
            "short message stays on one unwrapped line: {short_message:?}"
        );
        assert!(
            (short_card.center().x - viewport.width / 2.).abs() <= px(1.),
            "center toast horizontally: {short_card:?}, viewport={viewport:?}"
        );
        assert!(
            (viewport.height - short_card.bottom() - px(TOAST_MARGIN)).abs() <= px(1.),
            "inset toast from bottom edge: {short_card:?}, viewport={viewport:?}"
        );
        assert!(
            short_card.contains(&short_dismiss.origin)
                && short_dismiss.right() <= short_card.right(),
            "dismiss button stays inside short toast: {short_card:?}, {short_dismiss:?}"
        );

        // Auto-dismiss triggers fade-out after INFO_TOAST_DURATION and unmounts after MOTION_DURATION.
        cx.executor()
            .advance_clock(INFO_TOAST_DURATION - MOTION_DURATION);
        draw(cx);
        assert!(cx.update(|_, cx| view.read(cx).toasts.read(cx).is_empty()));
        assert!(
            cx.debug_bounds("toast-0").is_some(),
            "keep toast mounted during exit animation"
        );
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(
            cx.debug_bounds("toast-0").is_none(),
            "unmount toast after exit animation finishes"
        );

        // Long error messages (like GraphQL merge errors) wrap inside max width and keep the dismiss button visible.
        let long_error = "GraphQL: This pull request is part of a stack and must be merged using the asynchronous merge REST API. For more information, see https://docs.github.com/rest/pulls/pulls#merge-a-pull-request-asynchronously (mergePullRequest)";
        let long_id = cx
            .update(|_, cx| view.update(cx, |app, cx| app.show_error(long_error, cx)))
            .unwrap();
        assert_eq!(long_id, 1);
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);

        let long_card = cx.debug_bounds("toast-1").unwrap();
        let long_message = cx.debug_bounds("toast-message-1").unwrap();
        let long_dismiss = cx.debug_bounds("dismiss-toast-1").unwrap();
        assert!(
            long_card.size.width <= px(TOAST_MAX_WIDTH) + px(1.),
            "clamp long toast to max width: {long_card:?}"
        );
        assert!(
            long_card.right() <= viewport.width - px(TOAST_MARGIN) + px(1.),
            "never clip off the right edge: {long_card:?}, viewport={viewport:?}"
        );
        assert!(
            long_message.size.height > px(crate::app::controls::HEADER_PILL_HEIGHT),
            "wrap long error across multiple lines: {long_message:?}"
        );
        assert!(
            long_dismiss.right() <= long_card.right() && long_dismiss.left() >= long_message.right(),
            "keep dismiss button fully visible beside wrapped text: {long_card:?}, {long_message:?}, {long_dismiss:?}"
        );

        // Hovering pauses auto-dismiss; moving away resumes it.
        cx.simulate_mouse_move(long_card.center(), None, Default::default());
        draw(cx);
        cx.executor().advance_clock(ERROR_TOAST_DURATION * 2);
        draw(cx);
        assert_eq!(
            cx.update(|_, cx| view.read(cx).toasts.read(cx).active()),
            vec![(ToastKind::Error, long_error.into())],
            "hovering keeps the toast alive"
        );

        cx.simulate_mouse_move(gpui_kit::point(px(10.), px(10.)), None, Default::default());
        draw(cx);
        cx.executor().advance_clock(ERROR_TOAST_DURATION);
        draw(cx);
        assert!(cx.update(|_, cx| view.read(cx).toasts.read(cx).is_empty()));
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(cx.debug_bounds("toast-1").is_none());
    }

    #[gpui::test]
    fn toasts_deduplicate_cap_stack_and_consolidate_popover_and_action_messages(
        cx: &mut TestAppContext,
    ) {
        use crate::app::toast::ToastKind;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            crate::app::bind_shortcuts(cx);
        });
        let (view, cx) = cx.add_window_view(|window, cx| {
            let mut app = fixture(window, cx);
            app.file = Some("src/main.rs".into());
            app
        });
        draw(cx);

        // Clicking dismiss removes the toast immediately.
        let id = cx
            .update(|_, cx| view.update(cx, |app, cx| app.show_error("Something failed", cx)))
            .unwrap();
        assert_eq!(id, 0);
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        let dismiss = cx.debug_bounds("dismiss-toast-0").unwrap();
        cx.simulate_click(dismiss.center(), Default::default());
        draw(cx);
        assert!(cx.update(|_, cx| view.read(cx).toasts.read(cx).is_empty()));
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(cx.debug_bounds("toast-0").is_none());

        // Identical active messages deduplicate instead of stacking duplicates, and
        // distinct messages cap at 3 active items.
        cx.update(|_, cx| {
            view.update(cx, |app, cx| {
                let first = app.show_error("Duplicate error\n", cx);
                let second = app.show_error("  Duplicate error  ", cx);
                assert_eq!(first, second, "trim and deduplicate matching active toasts");
                app.show_warning("Second", cx);
                app.show_info("Third", cx);
                app.show_success("Fourth", cx);
                assert_eq!(
                    app.toasts.read(cx).active(),
                    vec![
                        (ToastKind::Warning, "Second".into()),
                        (ToastKind::Info, "Third".into()),
                        (ToastKind::Success, "Fourth".into()),
                    ],
                    "evict oldest active toast when exceeding max stack size"
                );
            });
        });

        // Submitting an invalid branch popover routes its error to the shared
        // bottom toast rather than hiding errors behind the popover.
        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.open_branch_popover(String::new(), window, cx);
                assert!(app.branch_popover.is_open());
                app.submit(window, cx);
            });
        });
        draw(cx);
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(
            cx.update(|_, cx| view.read(cx).toasts.read(cx).active().iter().any(|(kind, msg)| {
                *kind == ToastKind::Error && msg.as_ref() == "Choose a repository."
            })),
            "branch popover errors flow into the shared toast system"
        );
        assert!(
            cx.debug_bounds("toast-stack").is_some(),
            "toast popover stays visible while branch popover is open"
        );

        // CopyFilePath action posts an info toast through the shared system.
        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.close_branch_popover(window, cx);
                app.focus.focus(window, cx);
            });
            window.dispatch_action(Box::new(crate::app::CopyFilePath), cx);
        });
        draw(cx);
        assert!(
            cx.update(|_, cx| view.read(cx).toasts.read(cx).active().iter().any(|(kind, msg)| {
                *kind == ToastKind::Info && msg.as_ref() == "Copied file path"
            })),
            "CopyFilePath posts an info toast"
        );
    }
}
