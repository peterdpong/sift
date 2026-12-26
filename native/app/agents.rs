use super::*;
use crate::theme::*;
use crate::workspace_state::extract_pr_number;
use controls::*;
use gpui_kit::component::input::TextareaState;
use std::time::Duration;

const RUN_POLL_INTERVAL: Duration = Duration::from_millis(500);

pub(super) struct Agents {
    pub(super) providers: Vec<Provider>,
    pub(super) provider: String,
    pub(super) runs: HashMap<String, AgentRun>,
    pub(super) requests: HashMap<String, ReviewRequest>,
    pub(super) panel_open: bool,
    pub(super) composer: Option<Composer>,
    pub(super) prompt: Entity<TextareaState>,
    pub(super) drafts: HashMap<String, String>,
    pub(super) prompt_kind: PromptKind,
    pub(super) open_thread: Option<String>,
    pub(super) filter: ThreadFilter,
    pub(super) this_file: bool,
    pub(super) reply: Entity<TextareaState>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum ThreadFilter {
    All,
    Changes,
    Archived,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum PromptKind {
    Ask,
    Change,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Composer {
    pub(super) selection: Selection,
    pub(super) digest: String,
    pub(super) request: ReviewRequest,
    pub(super) scope: String,
}

impl Composer {
    fn draft_key(&self) -> String {
        format!("{}\0{}", self.scope, self.selection.label())
    }

    pub(super) fn is_review(&self) -> bool {
        self.selection.scope == SelectionScope::Review
    }

    pub(super) fn annotation(&self) -> Option<DiffAnnotation> {
        if self.is_review() {
            None
        } else if self.selection.is_lines() {
            Some(DiffAnnotation::line(
                COMPOSER_ANNOTATION,
                DiffLinePosition::new(
                    self.selection.path.clone(),
                    self.selection.diff_side(),
                    self.selection.end,
                ),
            ))
        } else {
            Some(DiffAnnotation::file(
                COMPOSER_ANNOTATION,
                self.selection.path.clone(),
            ))
        }
    }
}

pub(super) const COMPOSER_ANNOTATION: &str = "agent-composer";

impl Agents {
    pub(super) fn new(window: &mut Window, cx: &mut App) -> Self {
        Self {
            providers: Vec::new(),
            provider: "codex".into(),
            runs: HashMap::new(),
            requests: HashMap::new(),
            panel_open: false,
            composer: None,
            prompt: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .placeholder("Ask a question or describe a change…")
            }),
            drafts: HashMap::new(),
            prompt_kind: PromptKind::Ask,
            open_thread: None,
            filter: ThreadFilter::All,
            this_file: false,
            reply: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(2)
                    .placeholder("Ask a follow-up…")
            }),
        }
    }

    pub(super) fn available(&self) -> bool {
        self.providers
            .iter()
            .any(|provider| provider.id == self.provider && provider.available)
    }

    pub(super) fn applying_in(&self, repo: &str) -> bool {
        self.runs.iter().any(|(id, run)| {
            run.is_active()
                && run.mode == "apply"
                && self
                    .requests
                    .get(id)
                    .is_some_and(|request| request.repo == repo)
        })
    }

    fn running(&self, matches: impl Fn(&ReviewRequest) -> bool) -> bool {
        self.runs
            .iter()
            .any(|(id, run)| run.is_active() && self.requests.get(id).is_some_and(&matches))
    }

    pub(super) fn running_for(&self, tab: &ReviewRequest) -> bool {
        let tab = tab.clone().for_tab();
        self.running(|request| {
            let request = request.clone().for_tab();
            request.repo == tab.repo
                && request.mode == tab.mode
                && request.base == tab.base
                && request.head == tab.head
        })
    }

    pub(super) fn running_on_branch(&self, repo: &str, branch: &LocalBranchItem) -> bool {
        self.running(|request| {
            request.repo == repo
                && request.mode.as_deref() != Some("working")
                && request
                    .head
                    .as_ref()
                    .is_some_and(|head| head == &branch.ref_name || head == &branch.name)
        })
    }

    pub(super) fn running_on_pull_request(&self, repo: &str, number: usize) -> bool {
        self.running(|request| {
            request.repo == repo
                && request
                    .head
                    .as_deref()
                    .and_then(extract_pr_number)
                    .is_some_and(|found| found == number.to_string())
        })
    }

    pub(super) fn active_run(&self, thread: &str) -> Option<&AgentRun> {
        self.runs.values().find(|run| {
            run.is_active() && run.thread.as_ref().is_some_and(|saved| saved.id == thread)
        })
    }

    pub(super) fn provider_label(&self) -> &str {
        self.providers
            .iter()
            .find(|provider| provider.id == self.provider)
            .map(Provider::display_label)
            .unwrap_or_else(|| Provider::label(&self.provider))
    }

    pub(super) fn unavailable_message(&self) -> String {
        format!(
            "Install and sign in to {}, then restart Sift.",
            Provider::format_list(&self.providers)
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum NoteKind {
    Question,
    QueuedChange,
    SentChange,
    AgentChange,
}

impl NoteKind {
    fn label(self) -> &'static str {
        match self {
            Self::Question => "Question",
            Self::QueuedChange => "Queued change",
            Self::SentChange => "Sent change",
            Self::AgentChange => "Agent change",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Note {
    pub(super) id: String,
    pub(super) kind: NoteKind,
    pub(super) body: String,
    pub(super) thread: Option<String>,
}

impl Sift {
    pub(super) fn load_providers(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.rpc_quiet("init", json!({}), window, cx, |this, result, _, cx| {
            let Ok(providers) =
                result.and_then(|value| decode::<Vec<Provider>>(value["providers"].clone()))
            else {
                return;
            };
            if let Some(provider) = providers.iter().find(|provider| provider.available) {
                this.agents.provider = provider.id.clone();
            } else if let Some(provider) = providers.first() {
                this.agents.provider = provider.id.clone();
            }
            this.agents.providers = providers;
            cx.notify();
        });
    }

    pub(super) fn line_notes(&self) -> Vec<(DiffLinePosition, Vec<Note>)> {
        let current = |path: &str, digest: &str| {
            self.patches
                .get(path)
                .is_some_and(|patch| patch.digest == digest)
        };
        let mut groups: Vec<(DiffLinePosition, Vec<Note>)> = Vec::new();
        let mut push = |selection: &Selection, note: Note| {
            let position =
                DiffLinePosition::new(selection.path.clone(), selection.diff_side(), selection.end);
            match groups.iter_mut().find(|(at, _)| *at == position) {
                Some((_, notes)) => notes.push(note),
                None => groups.push((position, vec![note])),
            }
        };

        for comment in &self.state.comments {
            if !comment.selection.is_lines() || !current(&comment.selection.path, &comment.digest) {
                continue;
            }
            let thread = self
                .state
                .threads
                .iter()
                .find(|thread| thread.addresses(&comment.id));
            let kind = match (comment.status.as_str(), thread) {
                ("queued", _) => NoteKind::QueuedChange,
                (_, Some(_)) => NoteKind::AgentChange,
                _ => NoteKind::SentChange,
            };
            push(
                &comment.selection,
                Note {
                    id: format!("comment-{}", comment.id),
                    kind,
                    body: comment.body.clone(),
                    thread: thread.map(|thread| thread.id.clone()),
                },
            );
        }

        for thread in &self.state.threads {
            let Some(target) = &thread.target else {
                continue;
            };
            if thread.is_archived()
                || !thread.is_question()
                || !target.selection.is_lines()
                || !target
                    .digest
                    .as_deref()
                    .is_some_and(|digest| current(&target.selection.path, digest))
            {
                continue;
            }
            push(
                &target.selection,
                Note {
                    id: format!("thread-{}", thread.id),
                    kind: NoteKind::Question,
                    body: thread.body.clone(),
                    thread: Some(thread.id.clone()),
                },
            );
        }

        groups
    }

    pub(super) fn diff_annotations(&self) -> Vec<DiffAnnotation> {
        let mut annotations: Vec<_> = self
            .line_notes()
            .into_iter()
            .map(|(position, notes)| {
                DiffAnnotation::line(SharedString::from(notes[0].id.clone()), position)
            })
            .collect();
        annotations.extend(
            self.agents
                .composer
                .as_ref()
                .filter(|composer| {
                    self.review
                        .as_ref()
                        .is_some_and(|review| review.scope_key == composer.scope)
                })
                .and_then(Composer::annotation),
        );
        annotations
    }

    pub(super) fn render_annotation(
        &mut self,
        annotation: &DiffAnnotation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if annotation.id() == &ElementId::Name(COMPOSER_ANNOTATION.into()) {
            return self.render_composer(window, cx);
        }
        let Some(position) = annotation.position() else {
            return div().into_any_element();
        };
        let Some((_, notes)) = self.line_notes().into_iter().find(|(at, _)| at == position) else {
            return div().into_any_element();
        };

        let notes = column()
            .py(px(UI_SPACING))
            .px(px(UI_SPACING * 2.))
            .gap(px(2.))
            .bg(rgb(palette().subpanel))
            .border_l_2()
            .border_color(rgb(palette().blue))
            .children(notes.into_iter().map(|note| {
                let selector = format!("note-{}", note.id);
                row()
                    .debug_selector(move || selector.clone())
                    .min_w_0()
                    .gap(px(UI_SPACING * 2.))
                    .text_size(px(12.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(palette().blue))
                            .child(note.kind.label()),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(note.body))
            }));
        notes.into_any_element()
    }
    pub(super) fn remember_thread(&mut self, scope: &str, run: &AgentRun) {
        if self
            .review
            .as_ref()
            .is_none_or(|review| review.scope_key != scope)
        {
            return;
        }
        let Some(thread) = &run.thread else {
            return;
        };
        if run.mode == "apply" && run.status == "completed" {
            for comment in &mut self.state.comments {
                if thread.addresses(&comment.id) {
                    comment.status = "sent".into();
                }
            }
        }
        match self
            .state
            .threads
            .iter_mut()
            .find(|saved| saved.id == thread.id)
        {
            Some(saved) => *saved = thread.clone(),
            None => self.state.threads.push(thread.clone()),
        }
    }

    pub(super) fn track_run(
        &mut self,
        scope: String,
        request: ReviewRequest,
        mut run: AgentRun,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        run.scope_key = scope.clone();
        let id = run.id.clone();
        self.remember_thread(&scope, &run);
        self.agents.requests.insert(id.clone(), request);
        self.agents.runs.insert(id.clone(), run);
        self.poll_run(scope, id, window, cx);
        cx.notify();
    }

    fn poll_run(&mut self, scope: String, id: String, window: &Window, cx: &mut Context<Self>) {
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let delay = cx.background_executor().timer(RUN_POLL_INTERVAL);
        let params = json!({ "id": id });
        let task = cx.background_executor().spawn(async move {
            delay.await;
            backend
                .call("runStatus", params)
                .and_then(decode::<AgentRun>)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match result {
                    Ok(mut run) => {
                        run.scope_key = scope.clone();
                        let active = run.is_active();
                        this.remember_thread(&scope, &run);
                        this.agents.runs.insert(id.clone(), run);
                        if active {
                            this.poll_run(scope, id, window, cx);
                        }
                    }
                    Err(error) => {
                        if let Some(run) = this.agents.runs.get_mut(&id) {
                            run.status = "failed".into();
                            run.events.push(AgentEvent {
                                kind: "error".into(),
                                text: error,
                            });
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn cancel_run(&mut self, id: String, window: &Window, cx: &mut Context<Self>) {
        self.rpc(
            "cancel",
            json!({ "id": id }),
            window,
            cx,
            |this, result, _, cx| {
                this.result(result, cx);
            },
        );
    }

    pub(super) fn respond_to_approval(
        &mut self,
        run: String,
        approval: String,
        allow: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.rpc(
            "approve",
            json!({ "id": run, "approvalId": approval, "allow": allow }),
            window,
            cx,
            move |this, result, _, cx| {
                if this.result(result, cx).is_some()
                    && let Some(run) = this.agents.runs.get_mut(&run)
                {
                    run.approvals.retain(|pending| pending.id != approval);
                }
            },
        );
    }

    pub(super) fn update_review_state(
        &mut self,
        method: &'static str,
        params: Value,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.review.as_ref() else {
            return;
        };
        let scope = review.scope_key.clone();
        let mut params = params;
        params["review"] = json!(review.request);
        self.rpc(method, params, window, cx, move |this, result, _, cx| {
            let Some(value) = this.result(result, cx) else {
                return;
            };
            if this
                .review
                .as_ref()
                .is_some_and(|review| review.scope_key == scope)
            {
                match decode(value) {
                    Ok(state) => this.state = state,
                    Err(error) => {
                        this.show_error(error, cx);
                    }
                }
            }
        });
    }

    pub(super) fn open_composer(
        &mut self,
        selection: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.review.as_ref() else {
            return;
        };
        let digest = if selection.scope == SelectionScope::Review {
            String::new()
        } else {
            match self.patches.get(&selection.path) {
                Some(patch) if !patch.digest.is_empty() && !patch.too_large => patch.digest.clone(),
                _ => return,
            }
        };
        let composer = Composer {
            selection,
            digest,
            request: review.request.clone(),
            scope: review.scope_key.clone(),
        };
        if self.agents.composer.as_ref() == Some(&composer) {
            self.agents
                .prompt
                .update(cx, |input, cx| input.focus(window, cx));
            return;
        }
        self.save_draft(cx);
        let draft = self
            .agents
            .drafts
            .get(&composer.draft_key())
            .cloned()
            .unwrap_or_default();
        if composer.is_review() {
            self.agents.panel_open = true;
        }
        self.agents.composer = Some(composer);
        self.agents.prompt.update(cx, |input, cx| {
            input.set_value(draft, window, cx);
            input.focus(window, cx);
        });
        cx.notify();
    }

    pub(super) fn open_line_composer(
        &mut self,
        range: &DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Selection::from_range(range) {
            Some(selection) => {
                self.set_active_file(selection.path.clone(), cx);
                self.open_composer(selection, window, cx);
            }
            None => {
                self.show_error("Select lines on one side of the diff.", cx);
            }
        }
    }

    fn save_draft(&mut self, cx: &App) {
        if let Some(composer) = &self.agents.composer {
            let text = self.agents.prompt.read(cx).value().to_string();
            if text.trim().is_empty() {
                self.agents.drafts.remove(&composer.draft_key());
            } else {
                self.agents.drafts.insert(composer.draft_key(), text);
            }
        }
    }

    pub(super) fn close_composer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.agents.composer.is_none() {
            return;
        }
        self.save_draft(cx);
        let had_focus = self
            .agents
            .prompt
            .focus_handle(cx)
            .contains_focused(window, cx);
        self.agents.composer = None;
        self.agents
            .prompt
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.diff.update(cx, |diff, cx| diff.clear_selection(cx));
        if had_focus {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn finish_composer(
        &mut self,
        composer: &Composer,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.agents.drafts.remove(&composer.draft_key());
        if self.agents.composer.as_ref() == Some(composer) {
            self.agents
                .prompt
                .update(cx, |input, cx| input.set_value("", window, cx));
            self.close_composer(window, cx);
        }
    }

    pub(super) fn submit_prompt(
        &mut self,
        kind: PromptKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(composer) = self.agents.composer.clone() else {
            return;
        };
        if self.submitting || self.loading || self.patch_loading {
            return;
        }
        let body = self.agents.prompt.read(cx).value().trim().to_string();
        if body.is_empty() {
            let message = match kind {
                PromptKind::Ask => "Write a question.",
                PromptKind::Change => "Describe the change.",
            };
            self.show_error(message, cx);
            return;
        }
        let review_scope = composer.is_review();
        let params = match kind {
            PromptKind::Ask => {
                if !self.agents.available() {
                    let message = format!(
                        "Install and sign in to {}, then restart Sift.",
                        self.agents.provider_label()
                    );
                    self.show_error(message, cx);
                    return;
                }
                json!({
                    "review": composer.request,
                    "provider": self.agents.provider,
                    "mode": "ask",
                    "question": body,
                    "selection": composer.selection,
                    "selectionDigest": (!review_scope).then_some(&composer.digest),
                })
            }
            PromptKind::Change => json!({
                "review": composer.request,
                "selection": composer.selection,
                "body": body,
                "digest": (!review_scope).then_some(&composer.digest),
            }),
        };
        self.submitting = true;
        let method = match kind {
            PromptKind::Ask => "run",
            PromptKind::Change => "comment",
        };
        self.rpc(
            method,
            params,
            window,
            cx,
            move |this, result, window, cx| {
                this.submitting = false;
                let Some(value) = this.result(result, cx) else {
                    return;
                };
                let current = this
                    .review
                    .as_ref()
                    .is_some_and(|review| review.scope_key == composer.scope);
                match kind {
                    PromptKind::Ask => match decode::<AgentRun>(value) {
                        Ok(run) => {
                            this.track_run(
                                composer.scope.clone(),
                                composer.request.clone(),
                                run,
                                window,
                                cx,
                            );
                        }
                        Err(error) => {
                            this.show_error(error, cx);
                            return;
                        }
                    },
                    PromptKind::Change => match decode::<ReviewState>(value) {
                        Ok(state) => {
                            if current {
                                this.state = state;
                            }
                        }
                        Err(error) => {
                            this.show_error(error, cx);
                            return;
                        }
                    },
                }
                if current {
                    this.agents.panel_open = true;
                }
                this.finish_composer(&composer, window, cx);
            },
        );
    }

    pub(super) fn apply_queued_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        let ids: Vec<_> = self
            .state
            .comments
            .iter()
            .filter(|comment| comment.status == "queued")
            .map(|comment| comment.id.clone())
            .collect();
        if ids.is_empty()
            || self.loading
            || self.patch_loading
            || self.submitting
            || self.agents.applying_in(&review.request.repo)
        {
            return;
        }
        if !self.agents.available() {
            let message = format!(
                "Install and sign in to {}, then restart Sift.",
                self.agents.provider_label()
            );
            self.show_error(message, cx);
            return;
        }
        self.submitting = true;
        self.rpc(
            "run",
            json!({
                "review": review.request,
                "provider": self.agents.provider,
                "mode": "apply",
                "commentIds": ids,
            }),
            window,
            cx,
            move |this, result, window, cx| {
                this.submitting = false;
                if let Some(value) = this.result(result, cx) {
                    match decode(value) {
                        Ok(run) => {
                            this.track_run(review.scope_key, review.request, run, window, cx)
                        }
                        Err(error) => {
                            this.show_error(error, cx);
                        }
                    }
                }
            },
        );
    }

    pub(super) fn thread_matches_file(&self, thread: &ReviewThread, file: &str) -> bool {
        thread
            .target
            .as_ref()
            .is_some_and(|target| target.selection.path == file)
            || thread
                .changes()
                .iter()
                .any(|change| change.selection.path == file)
    }

    pub(super) fn thread_count(&self, file: Option<&str>) -> usize {
        let threads = self
            .state
            .threads
            .iter()
            .filter(|thread| {
                !thread.is_archived() && file.is_none_or(|file| self.thread_matches_file(thread, file))
            })
            .count();
        let queued = self
            .state
            .comments
            .iter()
            .filter(|comment| {
                comment.status == "queued" && file.is_none_or(|file| comment.selection.path == file)
            })
            .count();
        threads + queued
    }

    pub(super) fn thread_counts(&self) -> HashMap<String, usize> {
        let mut counts = HashMap::new();
        for thread in self.state.threads.iter().filter(|thread| !thread.is_archived()) {
            let mut paths: Vec<_> = thread
                .target
                .iter()
                .map(|target| target.selection.path.clone())
                .chain(
                    thread
                        .changes()
                        .iter()
                        .map(|change| change.selection.path.clone()),
                )
                .filter(|path| !path.is_empty())
                .collect();
            paths.sort();
            paths.dedup();
            for path in paths {
                *counts.entry(path).or_default() += 1;
            }
        }
        for comment in &self.state.comments {
            if comment.status == "queued" {
                *counts.entry(comment.selection.path.clone()).or_default() += 1;
            }
        }
        counts
    }

    pub(super) fn archive_thread(
        &mut self,
        id: String,
        archived: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if archived && self.agents.open_thread.as_ref() == Some(&id) {
            self.toggle_thread(id.clone(), window, cx);
        }
        self.update_review_state(
            "archiveThread",
            json!({ "id": id, "archived": archived }),
            window,
            cx,
        );
    }

    pub(super) fn thread_is_current(&self, thread: &ReviewThread) -> bool {
        self.review.as_ref().is_some_and(|review| {
            thread.head_sha == review.head_sha && thread.merge_base == review.merge_base
        })
    }

    fn save_reply_draft(&mut self, cx: &App) {
        if let Some(id) = &self.agents.open_thread {
            let key = format!("thread\0{id}");
            let text = self.agents.reply.read(cx).value().to_string();
            if text.trim().is_empty() {
                self.agents.drafts.remove(&key);
            } else {
                self.agents.drafts.insert(key, text);
            }
        }
    }

    pub(super) fn toggle_thread(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_reply_draft(cx);
        let open = self.agents.open_thread.as_ref() != Some(&id);
        let draft = self
            .agents
            .drafts
            .get(&format!("thread\0{id}"))
            .cloned()
            .unwrap_or_default();
        self.agents.open_thread = open.then_some(id);
        self.agents.reply.update(cx, |input, cx| {
            input.set_value(if open { draft } else { String::new() }, window, cx)
        });
        cx.notify();
    }

    pub(super) fn jump_to_code(
        &mut self,
        selection: Selection,
        digest: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match selection.scope {
            SelectionScope::Review => return,
            SelectionScope::File => return self.jump_file(selection.path, window, cx),
            SelectionScope::Lines => {}
        }
        if self
            .patches
            .get(&selection.path)
            .is_none_or(|patch| patch.digest != digest)
        {
            self.show_error(
                "This conversation refers to an earlier version of the file.",
                cx,
            );
            return;
        }
        self.jump_file(selection.path.clone(), window, cx);
        let side = selection.diff_side();
        self.diff_state(cx).update(cx, |diff, cx| {
            diff.set_selected_lines(
                Some(DiffLineRange::new(
                    selection.path.clone(),
                    side,
                    selection.start,
                    selection.end,
                )),
                cx,
            );
            diff.scroll_to_line(
                DiffLinePosition::new(selection.path.clone(), side, selection.start),
                cx,
            );
        });
        cx.notify();
    }

    pub(super) fn reply_thread(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        let Some(thread) = self
            .state
            .threads
            .iter()
            .find(|thread| self.agents.open_thread.as_ref() == Some(&thread.id))
            .cloned()
        else {
            return;
        };
        let question = self.agents.reply.read(cx).value().trim().to_string();
        if question.is_empty()
            || self.loading
            || self.patch_loading
            || self.submitting
            || thread.is_archived()
            || !thread.is_question()
            || !self.thread_is_current(&thread)
        {
            return;
        }
        let provider = thread
            .turns
            .last()
            .map(|turn| turn.provider.clone())
            .filter(|id| {
                self.agents
                    .providers
                    .iter()
                    .any(|provider| &provider.id == id && provider.available)
            })
            .unwrap_or_else(|| self.agents.provider.clone());
        let params = json!({
            "review": review.request,
            "provider": provider,
            "mode": "ask",
            "question": question,
            "threadId": thread.id,
            "selection": thread.target.as_ref().map(|t| &t.selection),
            "selectionDigest": thread.target.as_ref().and_then(|t| t.digest.as_deref()),
        });
        self.submitting = true;
        self.agents
            .reply
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.agents.drafts.remove(&format!("thread\0{}", thread.id));
        self.rpc(
            "run",
            params,
            window,
            cx,
            move |this, result, window, cx| {
                this.submitting = false;
                match result.and_then(decode::<AgentRun>) {
                    Ok(run) => this.track_run(review.scope_key, review.request, run, window, cx),
                    Err(error) => {
                        this.show_error(error, cx);
                        if this.agents.open_thread.as_ref() == Some(&thread.id)
                            && this.agents.reply.read(cx).value().is_empty()
                        {
                            this.agents.reply.update(cx, |input, cx| {
                                input.set_value(question.clone(), window, cx)
                            });
                        } else {
                            this.agents
                                .drafts
                                .entry(format!("thread\0{}", thread.id))
                                .or_insert(question);
                        }
                    }
                }
            },
        );
    }

    pub(super) fn prompt_kind(&self) -> PromptKind {
        if self
            .agents
            .composer
            .as_ref()
            .is_some_and(Composer::is_review)
        {
            PromptKind::Ask
        } else {
            self.agents.prompt_kind
        }
    }

    pub(super) fn set_prompt_kind(&mut self, kind: PromptKind, cx: &mut Context<Self>) {
        if self.submitting
            || self
                .agents
                .composer
                .as_ref()
                .is_none_or(Composer::is_review)
        {
            return;
        }
        self.agents.prompt_kind = kind;
        cx.notify();
    }

    pub(super) fn toggle_agent_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.is_none() {
            return;
        }
        self.agents.panel_open = !self.agents.panel_open;
        if !self.agents.panel_open
            && self
                .agents
                .composer
                .as_ref()
                .is_some_and(Composer::is_review)
        {
            self.close_composer(window, cx);
        }
        cx.notify();
    }

    pub(super) fn ask_about_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_composer(Selection::review(), window, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{NoteKind, PromptKind, Sift};
    use crate::diff::{DiffFile, DiffLineRange, DiffSide};
    use crate::model::*;
    use gpui_kit::{App, TestAppContext, VisualTestContext};
    use std::collections::HashMap;

    fn last_toast(app: &Sift, cx: &App) -> Option<String> {
        let toasts = app.toasts.read(cx).active();
        toasts.last().map(|(_, message)| message.to_string())
    }

    fn draw(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            _ = window.draw(cx);
        });
    }

    fn reviewing(app: &mut Sift) {
        app.review.as_mut().unwrap().files.truncate(0);
        app.review.as_mut().unwrap().scope_key = "scope".into();
        app.patches.insert(
            "a.rs".into(),
            FilePatch {
                digest: "current".into(),
                ..Default::default()
            },
        );
        app.file = Some("a.rs".into());
    }

    fn show_diff(view: &gpui_kit::Entity<Sift>, cx: &mut VisualTestContext) {
        cx.update(|_, cx| {
            view.update(cx, |app, cx| {
                let files = DiffFile::parse(
                    "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,3 @@\n one\n-two\n+2\n three\n",
                )
                .unwrap();
                app.diff.update(cx, |diff, cx| diff.set_files(files, cx));
            })
        });
        draw(cx);
    }

    fn app(
        cx: &mut TestAppContext,
        setup: impl FnOnce(&mut Sift) + 'static,
    ) -> (gpui_kit::Entity<Sift>, &mut VisualTestContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        cx.add_window_view(|window, cx| {
            let mut app = super::super::view::tests::fixture(window, cx);
            setup(&mut app);
            app
        })
    }

    fn comment(id: &str, start: usize, end: usize, status: &str, digest: &str) -> Comment {
        Comment {
            selection: Selection {
                scope: SelectionScope::Lines,
                path: "a.rs".into(),
                side: "additions".into(),
                start,
                end,
            },
            id: id.into(),
            body: format!("Body {id}"),
            status: status.into(),
            digest: digest.into(),
        }
    }

    fn thread(id: &str, selection: Option<Selection>, digest: &str) -> ReviewThread {
        ReviewThread {
            id: id.into(),
            body: format!("Question {id}"),
            target: selection.map(|selection| ThreadTarget {
                selection,
                digest: Some(digest.into()),
            }),
            head_sha: String::new(),
            merge_base: String::new(),
            updated_at: String::new(),
            turns: vec![],
            kind: ReviewThreadKind::Question { archived: false },
        }
    }

    #[gpui::test]
    fn notes_group_by_line_and_skip_stale_or_whole_file_feedback(cx: &mut TestAppContext) {
        let (view, cx) = app(cx, |app| {
            app.patches.insert(
                "a.rs".into(),
                FilePatch {
                    digest: "current".into(),
                    ..Default::default()
                },
            );
            let mut sent = comment("sent", 1, 4, "sent", "current");
            sent.selection.side = "deletions".into();
            let mut archived = thread("archived", sent.selection.clone().into(), "current");
            archived.kind = ReviewThreadKind::Question { archived: true };
            let mut change = thread("change", None, "current");
            change.kind = ReviewThreadKind::Change {
                changes: vec![comment("applied", 4, 4, "queued", "current")],
            };
            app.state = ReviewState {
                comments: vec![
                    comment("queued", 2, 4, "queued", "current"),
                    comment("applied", 4, 4, "sent", "current"),
                    comment("stale", 4, 4, "queued", "old"),
                    sent,
                    Comment {
                        selection: Selection::file("a.rs"),
                        ..comment("file", 0, 0, "queued", "current")
                    },
                ],
                threads: vec![
                    thread(
                        "asked",
                        comment("", 3, 4, "", "").selection.into(),
                        "current",
                    ),
                    archived,
                    change,
                ],
                ..Default::default()
            };
        });

        let groups = cx.update(|_, cx| view.read(cx).line_notes());
        let summary: Vec<_> = groups
            .iter()
            .map(|(position, notes)| {
                (
                    position.side(),
                    position.line(),
                    notes
                        .iter()
                        .map(|note| (note.id.as_str(), note.kind))
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                (
                    DiffSide::Modified,
                    4,
                    vec![
                        ("comment-queued", NoteKind::QueuedChange),
                        ("comment-applied", NoteKind::AgentChange),
                        ("thread-asked", NoteKind::Question),
                    ]
                ),
                (
                    DiffSide::Original,
                    4,
                    vec![("comment-sent", NoteKind::SentChange)]
                ),
            ]
        );
        assert_eq!(cx.update(|_, cx| view.read(cx).diff_annotations().len()), 2);
    }

    #[gpui::test]
    fn saved_feedback_renders_beneath_its_lines(cx: &mut TestAppContext) {
        let (view, cx) = app(cx, |app| {
            app.review.as_mut().unwrap().files.truncate(0);
            app.patches.insert(
                "a.rs".into(),
                FilePatch {
                    digest: "current".into(),
                    ..Default::default()
                },
            );
            app.file = Some("a.rs".into());
            app.state.comments = vec![comment("queued", 2, 2, "queued", "current")];
        });
        cx.update(|_, cx| {
            view.update(cx, |app, cx| {
                let files = crate::diff::DiffFile::parse(
                    "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,3 @@\n one\n-two\n+2\n three\n",
                )
                .unwrap();
                app.diff.update(cx, |diff, cx| diff.set_files(files, cx));
            })
        });
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.refresh();
            _ = window.draw(cx);
        });
        assert!(cx.debug_bounds("note-comment-queued").is_some());

        // A second note on the same line changes the content but not the annotation.
        cx.update(|_, cx| {
            view.update(cx, |app, cx| {
                app.state
                    .comments
                    .push(comment("later", 2, 2, "queued", "current"));
                cx.notify();
            })
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("note-comment-later").is_some());
    }

    #[gpui::test]
    fn finished_change_runs_mark_their_comments_sent(cx: &mut TestAppContext) {
        let (view, cx) = app(cx, |app| {
            app.review.as_mut().unwrap().scope_key = "scope".into();
            app.state.comments = vec![comment("queued", 1, 1, "queued", "d")];
        });
        let mut change = thread("change", None, "d");
        change.kind = ReviewThreadKind::Change {
            changes: vec![comment("queued", 4, 4, "queued", "current")],
        };
        let run = AgentRun {
            id: "run".into(),
            status: "running".into(),
            mode: "apply".into(),
            events: vec![],
            approvals: vec![],
            scope_key: String::new(),
            thread: Some(change),
        };

        cx.update(|_, cx| {
            view.update(cx, |app, _| {
                app.remember_thread("other", &run);
                assert!(app.state.threads.is_empty(), "other reviews are ignored");
                app.remember_thread("scope", &run);
                assert_eq!(app.state.comments[0].status, "queued");
                app.remember_thread(
                    "scope",
                    &AgentRun {
                        status: "completed".into(),
                        ..run.clone()
                    },
                );
                assert_eq!(app.state.comments[0].status, "sent");
                assert_eq!(app.state.threads.len(), 1);
            })
        });
    }

    #[gpui::test]
    fn the_composer_opens_beneath_selected_lines_and_keeps_its_draft(cx: &mut TestAppContext) {
        let (view, cx) = app(cx, reviewing);
        cx.update(|_, cx| crate::app::init(cx));
        show_diff(&view, cx);
        let range = DiffLineRange::new("a.rs", DiffSide::Modified, 2, 2);

        cx.update(|window, cx| {
            view.update(cx, |app, cx| app.open_line_composer(&range, window, cx))
        });
        draw(cx);
        assert!(cx.debug_bounds("agent-composer").is_some());
        assert!(
            cx.update(|_, cx| !view.read(cx).agents.panel_open),
            "a line question stays in the diff"
        );

        cx.simulate_input("Why two?");
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds("agent-composer").is_none());

        cx.update(|window, cx| {
            view.update(cx, |app, cx| app.open_line_composer(&range, window, cx))
        });
        assert_eq!(
            cx.update(|_, cx| view.read(cx).agents.prompt.read(cx).value().to_string()),
            "Why two?"
        );

        let across = range.clone().with_end_side(DiffSide::Original);
        cx.update(|window, cx| {
            view.update(cx, |app, cx| app.open_line_composer(&across, window, cx))
        });
        cx.update(|_, cx| {
            let app = view.read(cx);
            assert_eq!(
                last_toast(app, cx).as_deref(),
                Some("Select lines on one side of the diff.")
            );
            assert_eq!(app.agents.composer.as_ref().unwrap().selection.end, 2);
        });
    }

    #[gpui::test]
    fn asking_needs_text_and_an_installed_agent(cx: &mut TestAppContext) {
        let (view, cx) = app(cx, reviewing);
        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.ask_about_review(window, cx);
                assert!(app.agents.panel_open, "a review question opens the panel");
                app.submit_prompt(PromptKind::Ask, window, cx);
                assert_eq!(last_toast(app, cx).as_deref(), Some("Write a question."));
                app.agents
                    .prompt
                    .update(cx, |input, cx| input.set_value("Summarize", window, cx));
                app.submit_prompt(PromptKind::Ask, window, cx);
                assert_eq!(
                    last_toast(app, cx).as_deref(),
                    Some("Install and sign in to Codex, then restart Sift.")
                );
                assert!(!app.submitting);
            })
        });
    }

    #[gpui::test]
    fn the_agent_panel_lists_queued_changes(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt;

        let (_, cx) = app(cx, |app| {
            reviewing(app);
            app.agents.providers = vec![Provider {
                id: "codex".into(),
                label: "Codex".into(),
                install_hint: String::new(),
                available: true,
            }];
            app.state.comments = vec![
                comment("queued", 2, 2, "queued", "current"),
                comment("sent", 1, 1, "sent", "current"),
            ];
        });
        draw(cx);
        assert!(cx.debug_bounds("agent-panel").is_none());

        let toggle = cx.update(|window, _| window.find_by_label("Show agent panel").bounds());
        cx.simulate_click(toggle.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("agent-panel").is_some());
        let send = cx.update(|window, _| window.find_by_label("Send change to Codex").bounds());
        assert!(send.size.width > gpui_kit::px(0.));

        cx.simulate_click(toggle.center(), Default::default());
        draw(cx);
        assert!(cx.debug_bounds("agent-panel").is_none());
    }

    #[gpui::test]
    fn antigravity_can_be_selected_as_the_active_provider(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt;

        let (view, cx) = app(cx, |app| {
            reviewing(app);
            app.agents.panel_open = true;
            app.agents.providers = vec![
                Provider {
                    id: "codex".into(),
                    label: "Codex".into(),
                    install_hint: String::new(),
                    available: true,
                },
                Provider {
                    id: "claude".into(),
                    label: "Claude Code".into(),
                    install_hint: String::new(),
                    available: true,
                },
                Provider {
                    id: "antigravity".into(),
                    label: "Antigravity".into(),
                    install_hint: String::new(),
                    available: true,
                },
            ];
            app.state.comments = vec![comment("queued", 2, 2, "queued", "current")];
        });
        cx.update(|window, cx| view.update(cx, |app, cx| app.ask_about_review(window, cx)));
        draw(cx);

        let choice = cx.update(|window, _| window.find_by_label("Antigravity").bounds());
        cx.simulate_click(choice.center(), Default::default());
        draw(cx);

        assert_eq!(
            cx.update(|_, cx| view.read(cx).agents.provider.clone()),
            "antigravity"
        );
        let send =
            cx.update(|window, _| window.find_by_label("Send change to Antigravity").bounds());
        assert!(send.size.width > gpui_kit::px(0.));
    }

    #[gpui::test]
    fn prompt_tabs_switch_with_shortcuts_and_pick_the_submit(cx: &mut TestAppContext) {
        let (view, cx) = app(cx, reviewing);
        cx.update(|_, cx| crate::app::init(cx));
        show_diff(&view, cx);
        let range = DiffLineRange::new("a.rs", DiffSide::Modified, 2, 2);
        cx.update(|window, cx| {
            view.update(cx, |app, cx| app.open_line_composer(&range, window, cx))
        });
        draw(cx);
        let kind = |cx: &mut VisualTestContext| cx.update(|_, cx| view.read(cx).prompt_kind());

        cx.simulate_keystrokes("cmd-2");
        assert_eq!(kind(cx), PromptKind::Change);
        cx.simulate_keystrokes("ctrl-tab");
        assert_eq!(kind(cx), PromptKind::Ask);
        cx.simulate_keystrokes("cmd-2");

        cx.simulate_keystrokes("cmd-enter");
        assert_eq!(
            cx.update(|_, cx| last_toast(view.read(cx), cx)).as_deref(),
            Some("Describe the change.")
        );

        cx.update(|window, cx| view.update(cx, |app, cx| app.ask_about_review(window, cx)));
        assert_eq!(
            kind(cx),
            PromptKind::Ask,
            "review questions are always asks"
        );
        cx.simulate_keystrokes("cmd-2");
        assert_eq!(kind(cx), PromptKind::Ask);
    }

    fn turn(id: &str, question: &str, answer: &str) -> ThreadTurn {
        ThreadTurn {
            id: id.into(),
            question: question.into(),
            provider: "codex".into(),
            status: "completed".into(),
            events: vec![AgentEvent {
                kind: "message".into(),
                text: answer.into(),
            }],
        }
    }

    #[gpui::test]
    fn open_threads_show_every_turn_and_take_follow_ups_while_current(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt;

        let (view, cx) = app(cx, |app| {
            reviewing(app);
            let mut current = thread(
                "current",
                Some(comment("c", 2, 2, "sent", "current").selection),
                "current",
            );
            current.turns = vec![
                turn("t1", "Question current", "First answer"),
                turn("t2", "And then?", "Second answer"),
            ];
            let mut stale = thread("stale", None, "");
            stale.head_sha = "earlier".into();
            stale.turns = vec![turn("t3", "Question stale", "Old answer")];
            app.state.threads = vec![current, stale];
            app.agents.panel_open = true;
        });
        draw(cx);
        assert!(cx.debug_bounds("copy-answer-t1-0").is_none());
        assert!(cx.update(|window, _| window.try_find_by_label("Ask a follow-up").is_none()));

        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.toggle_thread("current".into(), window, cx)
            })
        });
        draw(cx);
        assert!(cx.debug_bounds("copy-answer-t1-0").is_some());
        assert!(cx.debug_bounds("copy-answer-t2-0").is_some());
        assert!(cx.update(|window, _| window.try_find_by_label("Ask a follow-up").is_some()));

        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.agents
                    .reply
                    .update(cx, |input, cx| input.set_value("Draft", window, cx));
                app.toggle_thread("stale".into(), window, cx);
            })
        });
        draw(cx);
        assert!(cx.debug_bounds("copy-answer-t3-0").is_some());
        assert!(
            cx.update(|window, _| window.try_find_by_label("Ask a follow-up").is_none()),
            "earlier revisions take no follow-ups"
        );

        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.toggle_thread("current".into(), window, cx)
            })
        });
        assert_eq!(
            cx.update(|_, cx| view.read(cx).agents.reply.read(cx).value().to_string()),
            "Draft"
        );
    }

    #[gpui::test]
    fn linked_source_selects_current_lines_and_rejects_earlier_ones(cx: &mut TestAppContext) {
        let (view, cx) = app(cx, reviewing);
        show_diff(&view, cx);
        let selection = comment("c", 2, 3, "sent", "current").selection;

        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.jump_to_code(selection.clone(), "current".into(), window, cx)
            })
        });
        cx.update(|_, cx| {
            let app = view.read(cx);
            let selected = app.diff_state(cx).read(cx).selected_lines();
            assert_eq!(
                selected,
                Some(DiffLineRange::new("a.rs", DiffSide::Modified, 2, 3))
            );
            assert_eq!(last_toast(app, cx), None);
        });

        cx.update(|window, cx| {
            view.update(cx, |app, cx| {
                app.jump_to_code(selection, "earlier".into(), window, cx)
            })
        });
        assert_eq!(
            cx.update(|_, cx| last_toast(view.read(cx), cx)).as_deref(),
            Some("This conversation refers to an earlier version of the file.")
        );
    }

    #[gpui::test]
    fn filters_narrow_threads_and_files_show_their_counts(cx: &mut TestAppContext) {
        use super::ThreadFilter;

        let (view, cx) = app(cx, |app| {
            reviewing(app);
            let on_a = Some(comment("c", 2, 2, "sent", "current").selection);
            let mut other = comment("o", 1, 1, "sent", "current").selection;
            other.path = "b.rs".into();
            let question = thread("question", on_a.clone(), "current");
            let mut change = thread("change", on_a, "current");
            change.kind = ReviewThreadKind::Change { changes: vec![] };
            let mut elsewhere = thread("elsewhere", Some(other), "current");
            elsewhere.updated_at = "1".into();
            let mut archived = thread("archived", None, "");
            archived.kind = ReviewThreadKind::Question { archived: true };
            app.state.threads = vec![question, change, elsewhere, archived];
            app.state.comments = vec![comment("queued", 3, 3, "queued", "current")];
            app.agents.panel_open = true;
        });
        cx.update(|_, cx| {
            crate::app::init(cx);
            view.update(cx, |app, cx| {
                let file = File {
                    path: "a.rs".into(),
                    status: "M".into(),
                    added: 1,
                    removed: 1,
                };
                app.file_list
                    .update(cx, |list, cx| list.update_files(&[file], cx));
            })
        });
        draw(cx);
        let shown = |cx: &mut VisualTestContext| {
            [
                ("question", "thread-question"),
                ("change", "thread-change"),
                ("elsewhere", "thread-elsewhere"),
                ("archived", "thread-archived"),
            ]
            .into_iter()
            .filter(|(_, selector)| cx.debug_bounds(selector).is_some())
            .map(|(id, _)| id)
            .collect::<Vec<_>>()
        };
        assert_eq!(shown(cx), ["question", "change", "elsewhere"]);
        assert_eq!(
            cx.update(|_, cx| view.read(cx).thread_counts()),
            HashMap::from([("a.rs".into(), 3), ("b.rs".into(), 1)])
        );
        assert!(cx.debug_bounds("thread-count-a.rs").is_some());

        let filter = |value, this_file, cx: &mut VisualTestContext| {
            cx.update(|_, cx| {
                view.update(cx, |app, cx| {
                    app.agents.filter = value;
                    app.agents.this_file = this_file;
                    cx.notify();
                })
            });
            draw(cx);
        };
        filter(ThreadFilter::Changes, false, cx);
        assert_eq!(shown(cx), ["change"]);
        filter(ThreadFilter::All, true, cx);
        assert_eq!(shown(cx), ["question", "change"]);
        filter(ThreadFilter::Archived, false, cx);
        assert_eq!(shown(cx), ["archived"]);

        cx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            focus.focus(window, cx);
        });
        cx.simulate_keystrokes("cmd-shift-b");
        draw(cx);
        assert!(cx.debug_bounds("agent-panel").is_none());
    }
}
