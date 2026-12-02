use crate::diff::*;
use crate::{
    backend::{Backend, Reply},
    client_state::{self, ClientState},
    settings::{DiffLayout, Settings},
    model::*,
    workspace_state::WorkspaceState,
};
use gpui_kit::prelude::*;
use gpui_kit::*;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
};

mod agent_panel;
mod agents;
mod branch_comparison;
mod command_palette;
mod commits;
mod continuous;
use commits::CommitPicker;
mod controls;
mod diff_view;
mod file_list;
mod file_tree;
mod header;
mod popover;
mod pr_actions;
mod settings_modal;
mod toast;
mod tooltip;
mod branch_popover;
mod sidebar;
mod view;
mod working_tree;
use diff_view::{DiffFileStatus, DiffView, DiffViewEvent, DiffViewStatus};
use file_list::{FileList, FileListEvent};
use branch_popover::BranchPopover;
use sidebar::ReviewQueueState;
gpui_kit::actions!(
    sift,
    [
        Quit,
        OpenProject,
        Refresh,
        ClosePopover,
        Submit,
        ToggleSidebar,
        NextFile,
        PreviousFile,
        MarkViewed,
        ToggleCommandPalette,
        ToggleDiffMode,
        ToggleWrap,
        ToggleSingleFile,
        Fetch,
        ChooseCommits,
        OpenPullRequest,
        CloseTab,
        CopyFilePath,
        OpenSettings,
        FindInDiff,
        FindNext,
        FindPrevious,
        CloseFind,
        AskAgent,
        ToggleAgentPanel,
        PromptAsk,
        PromptChange,
        TogglePromptMode
    ]
);

pub fn init(cx: &mut App) {
    bind_shortcuts(cx);
    tooltip::init(cx);
}

fn bind_shortcuts(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-o", OpenProject, Some("Sift")),
        KeyBinding::new("cmd-r", Refresh, Some("Sift")),
        KeyBinding::new("cmd-b", ToggleSidebar, Some("Sift")),
        KeyBinding::new("cmd-shift-b", ToggleAgentPanel, Some("Sift")),
        KeyBinding::new("alt-down", NextFile, Some("Sift")),
        KeyBinding::new("alt-up", PreviousFile, Some("Sift")),
        KeyBinding::new("cmd-shift-v", MarkViewed, Some("Sift")),
        KeyBinding::new("cmd-k", ToggleCommandPalette, Some("Sift")),
        KeyBinding::new("cmd-,", OpenSettings, Some("Sift")),
        KeyBinding::new("cmd-f", FindInDiff, Some("Sift")),
        KeyBinding::new("escape", CloseFind, Some("SiftFind")),
        KeyBinding::new("escape", CloseFind, Some("SiftDiff")),
        KeyBinding::new("enter", FindNext, Some("SiftFind > Input")),
        KeyBinding::new("shift-enter", FindPrevious, Some("SiftFind > Input")),
        KeyBinding::new("escape", ClosePopover, Some("SiftPopover")),
        KeyBinding::new("cmd-enter", Submit, Some("SiftPopover")),
        KeyBinding::new("escape", ClosePopover, Some("Sift")),
        KeyBinding::new("cmd-enter", Submit, Some("SiftPopover > Input")),
        KeyBinding::new("escape", ClosePopover, Some("SiftPopover > Input")),
        KeyBinding::new("cmd-enter", Submit, Some("SiftComposer > Input")),
        KeyBinding::new("escape", ClosePopover, Some("SiftComposer > Input")),
        KeyBinding::new("cmd-enter", Submit, Some("SiftThread > Input")),
        KeyBinding::new("cmd-1", PromptAsk, Some("SiftComposer")),
        KeyBinding::new("cmd-2", PromptChange, Some("SiftComposer")),
        KeyBinding::new("ctrl-tab", TogglePromptMode, Some("SiftComposer")),
        KeyBinding::new("ctrl-shift-tab", TogglePromptMode, Some("SiftComposer")),
    ]);
}

pub struct Sift {
    backend: Option<Backend>,
    workspace: WorkspaceState,
    data_dir: PathBuf,
    settings: Settings,
    settings_open: bool,
    settings_focus: FocusHandle,
    settings_section: settings_modal::SettingsSection,
    sidebar_collapsed: bool,
    sidebar_focus: FocusHandle,
    queue: ReviewQueueState,
    review: Option<Review>,
    review_snapshot_id: Option<String>,
    state: ReviewState,
    file: Option<String>,
    patch: FilePatch,
    patches: HashMap<String, FilePatch>,
    loading_patches: HashSet<String>,
    diff: Entity<DiffView>,
    file_list: Entity<FileList>,
    agents: agents::Agents,
    commit_picker: CommitPicker,
    /// Pull request details by review key, which stays the same across commit selections.
    pull_requests: HashMap<String, PullRequest>,
    /// Reviews whose last lookup found no PR. They are retried, since a PR may be opened
    /// later or the lookup may have failed, but without a loading placeholder.
    without_pull_request: std::collections::HashSet<String>,
    pull_request_loading: bool,
    revalidate_pull_request: bool,
    pr_actions: pr_actions::PrActions,
    focus: FocusHandle,
    branch_popover: BranchPopover,
    command_palette: Option<Entity<gpui_kit::component::command::CommandState>>,
    command_palette_open: bool,
    folder_picker_open: bool,
    loading: bool,
    patch_loading: bool,
    submitting: bool,
    workspace_busy: bool,
    review_epoch: u64,
    file_epoch: u64,
    toasts: Entity<toast::Toasts>,
    working_tree_poll_inflight: bool,
    working_tree_refreshing: bool,
    working_tree_revisions: HashMap<String, String>,
    _working_tree_poll: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, String> {
    serde_json::from_value(value).map_err(|e| format!("Invalid local service response: {e}"))
}

impl Sift {
    pub fn new(
        backend: Result<Backend, String>,
        initial: Option<ReviewRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut startup_errors = Vec::new();
        let backend = match backend {
            Ok(b) => Some(b),
            Err(e) => {
                startup_errors.push(e);
                None
            }
        };

        let data_dir = client_state::data_dir();
        let (workspace, settings) = match ClientState::load(&data_dir) {
            Ok(client) => (client.workspace, client.settings),
            Err(e) => {
                startup_errors.push(format!("Could not load saved tabs: {e}"));
                Default::default()
            }
        };

        let file_list = cx.new(|cx| FileList::new(window, cx));
        let diff = cx.new(DiffView::new);
        diff.update(cx, |diff, cx| {
            diff.set_split(settings.diff_layout == DiffLayout::Split, cx);
            diff.set_wrap(settings.wrap_lines, cx);
        });
        let mut subscriptions = Self::subscribe_to_views(&file_list, &diff, window, cx);
        let (queue, queue_sub) = ReviewQueueState::new(window, cx);
        subscriptions.push(queue_sub);

        let mut app = Self {
            backend,
            workspace,
            data_dir,
            settings,
            settings_open: false,
            settings_focus: cx.focus_handle(),
            settings_section: Default::default(),
            sidebar_collapsed: false,
            sidebar_focus: cx.focus_handle(),
            queue,
            review: None,
            review_snapshot_id: None,
            state: ReviewState::default(),

            file: None,
            patch: FilePatch::default(),
            patches: HashMap::new(),
            loading_patches: HashSet::new(),
            diff,
            file_list,
            agents: agents::Agents::new(window, cx),
            commit_picker: CommitPicker::default(),
            pull_requests: HashMap::new(),
            without_pull_request: Default::default(),
            pull_request_loading: false,
            revalidate_pull_request: false,
            pr_actions: Default::default(),

            focus: cx.focus_handle(),
            branch_popover: BranchPopover::new(cx),
            command_palette: None,
            command_palette_open: false,
            folder_picker_open: false,

            loading: false,
            patch_loading: false,
            submitting: false,
            workspace_busy: false,
            review_epoch: 0,
            file_epoch: 0,

            toasts: cx.new(|_| toast::Toasts::default()),

            working_tree_poll_inflight: false,
            working_tree_refreshing: false,
            working_tree_revisions: HashMap::new(),
            _working_tree_poll: None,

            _subscriptions: subscriptions,
        };

        app.focus.focus(window, cx);
        app.apply_theme(window, cx);
        app._subscriptions
            .push(cx.observe_window_appearance(window, |this, window, cx| {
                this.apply_theme(window, cx)
            }));

        for error in startup_errors {
            app.show_error(error, cx);
        }

        if app.backend.is_some() {
            let tab = app.workspace.active_tab().cloned();

            if let Some(request) = initial {
                app.load_review(request, None, window, cx);
            } else if let Some(tab) = tab {
                let repo = tab.request.repo.clone();
                app.ensure_queue_loaded(&repo, window, cx);
                app.load_review(tab.request, tab.file, window, cx);
            } else if let Some(repo) = app.workspace.active_repo().map(str::to_owned) {
                app.ensure_queue_loaded(&repo, window, cx);
            }

            app.start_working_tree_updates(window, cx);
            app.load_providers(window, cx);
        }

        app
    }

    fn subscribe_to_views(
        file_list: &Entity<FileList>,
        diff: &Entity<DiffView>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<Subscription> {
        let owner = cx.weak_entity();
        diff.update(cx, |diff, _| {
            diff.set_annotation_renderer(std::rc::Rc::new(move |annotation, window, cx| {
                owner
                    .update(cx, |this, cx| this.render_annotation(annotation, window, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            }))
        });
        vec![
            cx.subscribe_in(file_list, window, |this, _, event, window, cx| {
                let FileListEvent::Selected(path) = event;
                if !this.loading {
                    this.load_file(path.clone(), window, cx);
                }
            }),
            cx.subscribe_in(diff, window, |this, _, event, window, cx| {
                match event {
                    DiffViewEvent::ToggleViewed(path) => this.mark_file_viewed(path.clone(), window, cx),
                    DiffViewEvent::VisibleFileChanged(path) => this.set_active_file(path.clone(), cx),
                    DiffViewEvent::LoadFile(path) => this.load_file_patch(path.clone(), window, cx),
                    DiffViewEvent::AddAnnotation(range) => this.open_line_composer(range, window, cx),
                    DiffViewEvent::AskAboutFile(path) => {
                        this.open_composer(Selection::file(path.clone()), window, cx)
                    }
                }
            }),
        ]
    }

    fn rpc(
        &mut self,
        method: &'static str,
        params: Value,
        window: &Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Reply, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.rpc_quiet(
            method,
            params,
            window,
            cx,
            move |this, result, window, cx| {
                done(this, result, window, cx);
                cx.notify();
            },
        );
    }

    fn rpc_quiet(
        &mut self,
        method: &'static str,
        params: Value,
        window: &Window,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, Reply, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let Some(backend) = self.backend.clone() else {
            self.show_error("The local service is unavailable. Restart Sift.", cx);
            return;
        };
        let task = cx
            .background_executor()
            .spawn(async move { backend.call(method, params) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                done(this, result, window, cx);
            });
        })
        .detach();
    }

    fn result(&mut self, result: Reply, cx: &mut Context<Self>) -> Option<Value> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                self.show_error(error, cx);
                None
            }
        }
    }

    fn load_review(
        &mut self,
        request: ReviewRequest,
        file: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading || self.workspace_busy {
            return;
        }

        let request = request.for_tab();
        self.close_composer(window, cx);
        self.loading = true;
        self.patch_loading = false;

        // Responses from earlier loads are now stale. Bumping the file epoch also discards
        // any pending patch, so its loading flag must clear here.
        self.review_epoch += 1;
        self.file_epoch += 1;
        self.loading_patches.clear();
        let epoch = self.review_epoch;

        // Load the review summary first; diff previews are fetched separately.
        let mut params = json!(request);
        params["patches"] = json!(false);
        params["preview"] = json!(true);

        self.rpc(
            "review",
            params,
            window,
            cx,
            move |this, result, window, cx| {
                if this.review_epoch != epoch {
                    return;
                }
                this.loading = false;
                this.pull_request_loading = false;

                let Some(value) = this.result(result, cx) else {
                    return;
                };
                let review = decode::<Review>(value["review"].clone());
                let state = decode::<ReviewState>(value["state"].clone());
                let (mut review, state) = match (review, state) {
                    (Ok(review), Ok(state)) => (review, state),
                    (Err(e), _) | (_, Err(e)) => {
                        this.show_error(e, cx);
                        return;
                    }
                };
                this.review_snapshot_id = value["snapshotId"].as_str().map(str::to_owned);

                // Committed tabs keep their branch; working trees continue following HEAD.
                if review.request.mode.as_deref() != Some("working")
                    && review.request.head.as_deref() == Some("HEAD")
                {
                    review.request.head = Some(if review.branch == "detached HEAD" {
                        review.branch_head_sha.clone()
                    } else {
                        review.branch.clone()
                    });
                }

                let fetch_pull_request = this.apply_cached_pull_request(&mut review);
                let repo = review.request.repo.clone();
                this.workspace.remember_review(&review, &request);
                this.save_workspace(cx);
                this.working_tree_revisions.remove(&repo);
                this.ensure_queue_loaded(&repo, window, cx);

                // Open the requested file, else the tab's last file, if it's still in the
                // review. Otherwise open the first file.
                let previous = file.or_else(|| this.workspace.active_tab()?.file.clone());
                let selected = previous
                    .filter(|path| review.files.iter().any(|f| &f.path == path))
                    .or_else(|| review.files.first().map(|f| f.path.clone()));

                // Show the new review with no diff until the selected file loads.
                this.state = state;
                this.file_list.update(cx, |list, cx| {
                    list.set_review(&review.request.repo, &review.files, window, cx)
                });
                this.review = Some(review);
                this.file = selected;
                this.patch = FilePatch::default();
                this.patches.clear();
                this.diff.update(cx, |diff, cx| diff.set_files([], cx));

                this.load_patches(window, cx);
                if fetch_pull_request {
                    this.load_pull_request(window, cx);
                }
            },
        );
        cx.notify();
    }

    fn apply_cached_pull_request(&mut self, review: &mut Review) -> bool {
        let revalidate = std::mem::take(&mut self.revalidate_pull_request);
        if let Some(pr) = &review.pull_request {
            self.pull_requests.insert(review.key.clone(), pr.clone());
            return false;
        }
        match self.pull_requests.get(&review.key) {
            Some(cached) => {
                review.pull_request = Some(cached.clone());
                revalidate
            }
            // "No PR" is never final: one may have been opened since, or gh failed.
            None => true,
        }
    }

    fn load_pull_request(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(review) = &self.review else { return };
        let epoch = self.review_epoch;
        let key = review.key.clone();
        self.pull_request_loading =
            review.pull_request.is_none() && !self.without_pull_request.contains(&key);
        // Optional GitHub details load separately so they never delay the diff.
        self.rpc(
            "pullRequest",
            json!(review.request),
            window,
            cx,
            move |this, result, _, _| {
                let pr = result.and_then(decode::<Option<PullRequest>>);
                match &pr {
                    Ok(Some(found)) => {
                        this.pull_requests.insert(key.clone(), found.clone());
                        this.without_pull_request.remove(&key);
                    }
                    Ok(None) => {
                        this.pull_requests.remove(&key);
                        this.without_pull_request.insert(key.clone());
                    }
                    Err(_) => {}
                }
                if this.review_epoch != epoch {
                    return;
                }
                this.pull_request_loading = false;
                if let Ok(pr) = pr
                    && let Some(review) = this.review.as_mut().filter(|r| r.key == key)
                {
                    review.pull_request = pr;
                }
            },
        );
    }

    fn load_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        self.jump_file(path, window, cx);
    }

    fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.branch_popover.is_open() {
            self.close_branch_popover(window, cx);
        }
        self.close_row_menu(window, cx);
        self.close_repo_switcher(window, cx);
        self.sidebar_collapsed = !self.sidebar_collapsed;
        if self.sidebar_collapsed && self.sidebar_focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(review) = &self.review {
            self.revalidate_pull_request = true;
            let repo = review.request.repo.clone();
            let request = self
                .workspace
                .active_tab()
                .map(|tab| tab.request.clone())
                .unwrap_or_else(|| review.request.clone());
            self.refresh_queue(&repo, true, window, cx);
            self.load_review(request, self.file.clone(), window, cx);
        } else if let Some(repo) = self.workspace.active_repo().map(str::to_owned) {
            self.refresh_queue(&repo, true, window, cx);
        }
    }

    fn save_workspace(&mut self, cx: &mut Context<Self>) {
        let client = ClientState {
            workspace: self.workspace.clone(),
            settings: self.settings.clone(),
        };
        if let Err(error) = client.save(&self.data_dir) {
            self.show_error(format!("Could not save tabs: {error}"), cx);
        }
    }

    fn workspace_action(
        &mut self,
        action: Value,
        navigate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.workspace_busy || self.loading {
            return;
        }
        match action["type"].as_str() {
            Some("collapseProject") => {
                if let (Some(repo), Some(collapsed)) =
                    (action["repo"].as_str(), action["collapsed"].as_bool())
                {
                    self.workspace.collapse_project(repo, collapsed);
                }
            }
            Some("closeTab") => {
                if let Some(id) = action["id"].as_str() {
                    self.workspace.close_tab(id);
                }
            }
            Some("removeProject") => {
                if let Some(repo) = action["repo"].as_str() {
                    self.workspace.remove_project(repo);
                    self.forget_repo_queue(repo);
                    self.file_list
                        .update(cx, |list, _| list.forget_repository(repo));
                    self.working_tree_revisions.remove(repo);
                }
            }
            _ => return,
        }
        self.save_workspace(cx);
        if navigate {
            if let Some(tab) = self.workspace.active_tab().cloned() {
                self.load_review(tab.request, tab.file, window, cx);
            } else {
                self.review = None;
                self.review_snapshot_id = None;
                self.file_list
                    .update(cx, |list, cx| list.set_review("", &[], window, cx));
                self.state = ReviewState::default();
                self.file = None;
                self.patch = FilePatch::default();
                self.patches.clear();
                self.file_epoch += 1;
                self.patch_loading = false;
                self.loading_patches.clear();
                self.diff.update(cx, |diff, cx| {
                    diff.close_find(window, cx);
                    diff.set_files([], cx);
                });
            }
        }
        cx.notify();
    }

    fn navigate_file(&mut self, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        if self.branch_popover.is_open() || self.loading {
            return;
        }
        let next = self.file_list.update(cx, |list, _| {
            list.adjacent_file(self.file.as_deref(), direction)
        });
        if let Some(path) = next {
            self.load_file(path, window, cx);
        }
    }

    fn mark_viewed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(path) = self.file.clone() {
            self.mark_file_viewed(path, window, cx);
        }
    }

    fn pick_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_picker_open
            || self.loading
            || self.patch_loading
            || self.submitting
            || self.workspace_busy
        {
            return;
        }
        if self.branch_popover.is_open() {
            self.close_branch_popover(window, cx);
        }
        self.close_row_menu(window, cx);
        self.close_repo_switcher(window, cx);
        self.folder_picker_open = true;
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open repository".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = paths.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.folder_picker_open = false;
                match result {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            this.load_review(
                                ReviewRequest::working_tree(path.to_string_lossy().to_string()),
                                None,
                                window,
                                cx,
                            );
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        this.show_error(
                            format!("Could not open the repository picker: {error}"),
                            cx,
                        );
                    }
                    Err(_) => {
                        this.show_error(
                            "The repository picker closed unexpectedly. Try again.",
                            cx,
                        );
                    }
                }
            });
        })
        .detach();
    }

    pub(super) fn fetch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.submitting {
            return;
        }
        let Some(review) = &self.review else { return };
        let request = review.request.clone();
        let fetch_repo = request.repo.clone();
        let epoch = self.review_epoch;
        self.submitting = true;
        self.rpc(
            "fetch",
            json!({ "repo": request.repo, "review": request }),
            window,
            cx,
            move |this, result, window, cx| {
                this.submitting = false;
                if let Some(value) = this.result(result, cx)
                    && this.review_epoch == epoch
                {
                    if value.get("request").is_some() {
                        match decode(value["request"].clone()) {
                            Ok(request) => {
                                this.refresh_queue(&fetch_repo, true, window, cx);
                                this.load_review(request, this.file.clone(), window, cx)
                            }
                            Err(error) => {
                                this.show_error(error, cx);
                            }
                        }
                    } else {
                        this.refresh(window, cx);
                    }
                }
            },
        );
    }

}

impl Sift {
    fn diff_state(&self, cx: &App) -> Entity<DiffState> {
        self.diff.read(cx).state().clone()
    }
}
