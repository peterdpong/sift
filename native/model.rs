use crate::git_format::{checkout_label, short_ref};
use crate::diff::{DiffLineRange, DiffSide};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewRequest {
    pub repo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit_range: Option<CommitRange>,
}

impl ReviewRequest {
    pub fn working_tree(repo: impl Into<String>) -> Self {
        Self {
            repo: repo.into(),
            head: Some("HEAD".into()),
            mode: Some("working".into()),
            ..Default::default()
        }
    }

    /// Commits of the checked-out branch, as chosen from the working tree tab. Without a
    /// range this is the working tree itself.
    pub fn checkout_commits(self, commit_range: Option<CommitRange>) -> Self {
        match commit_range {
            None => Self::working_tree(self.repo),
            Some(range) => Self {
                mode: Some("branch".into()),
                commit_range: Some(range),
                ..Self::working_tree(self.repo)
            },
        }
    }

    pub fn for_tab(self) -> Self {
        if self.mode.as_deref() == Some("working")
            || (self.mode.is_none()
                && self.head.is_none()
                && self.base.is_none()
                && self.commit_range.is_none())
        {
            Self::working_tree(self.repo)
        } else {
            Self {
                mode: Some("branch".into()),
                ..self
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CommitRange {
    pub start: String,
    pub end: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Commit {
    pub sha: String,
    pub subject: String,
    pub author: String,
    pub date: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CommitPage {
    pub commits: Vec<Commit>,
    pub has_more: bool,
}
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct File {
    pub path: String,
    pub status: String,
    pub added: usize,
    pub removed: usize,
}
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    #[serde(flatten)]
    pub request: ReviewRequest,
    pub name: String,
    pub key: String,
    pub files: Vec<File>,
    pub branch: String,
    pub branch_head_sha: String,
    pub scope_key: String,
    #[serde(default)]
    pub commit_count: usize,
    #[serde(default)]
    pub head_sha: String,
    #[serde(default)]
    pub merge_base: String,
    /// The newest compared commit, which is the selected commit for a single-commit review.
    #[serde(default)]
    pub head_commit: Option<HeadCommit>,
    pub pull_request: Option<PullRequest>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct HeadCommit {
    pub sha: String,
    pub subject: String,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequest {
    pub number: usize,
    pub title: String,
    pub body: String,
    pub head_ref_name: String,
    pub base_ref_name: String,
    pub comparison_base_ref_name: Option<String>,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub is_draft: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PullRequestStatus {
    Open,
    Draft,
    Merged,
    Closed,
}

impl PullRequest {
    pub fn status(&self) -> Option<PullRequestStatus> {
        match self.state.to_ascii_uppercase().as_str() {
            "OPEN" if self.is_draft => Some(PullRequestStatus::Draft),
            "OPEN" => Some(PullRequestStatus::Open),
            "MERGED" => Some(PullRequestStatus::Merged),
            "CLOSED" => Some(PullRequestStatus::Closed),
            _ => None,
        }
    }
}

impl Review {
    /// The branch being reviewed: the checkout for working trees, else the head ref.
    pub fn branch_label(&self) -> String {
        let head = self.request.head.as_deref().unwrap_or("HEAD");
        if let Some(pr) = &self.pull_request
            && head.starts_with("refs/sift/")
        {
            return pr.head_ref_name.clone();
        }
        if head != "HEAD" {
            return short_ref(head).to_owned();
        }
        checkout_label(&self.branch, &self.branch_head_sha)
    }

    pub fn comparison_refs(&self) -> (String, String) {
        let mut base = self.request.base.as_deref().unwrap_or("main");
        let mut head = self.request.head.as_deref().unwrap_or("HEAD");

        if head == "HEAD" && !self.branch.is_empty() {
            head = &self.branch;
        }

        if let Some(pr) = &self.pull_request
            && let Some(namespace) = head
                .strip_prefix("refs/sift/")
                .and_then(|head| head.strip_suffix("/head"))
        {
            // Keep explicit comparison bases, including stacked PR parents.
            if base == format!("refs/sift/{namespace}/base") {
                base = pr
                    .comparison_base_ref_name
                    .as_deref()
                    .unwrap_or(&pr.base_ref_name);
            }
            head = &pr.head_ref_name;
        }
        (short_ref(base).to_owned(), short_ref(head).to_owned())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
pub struct ReviewState {
    pub viewed: HashMap<String, String>,
    #[serde(default)]
    pub comments: Vec<Comment>,
    #[serde(default)]
    pub threads: Vec<ReviewThread>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SelectionScope {
    Review,
    File,
    Lines,
}

/// The host omits fields the scope doesn't use, and ignores them when sent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Selection {
    pub scope: SelectionScope,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub side: String,
    #[serde(default)]
    pub start: usize,
    #[serde(default)]
    pub end: usize,
}

impl Selection {
    pub fn from_range(range: &DiffLineRange) -> Option<Self> {
        if range.side() != range.end_side() {
            return None;
        }
        Some(Self {
            scope: SelectionScope::Lines,
            path: range.path().to_string(),
            side: match range.side() {
                DiffSide::Original => "deletions",
                DiffSide::Modified => "additions",
            }
            .into(),
            start: range.start().min(range.end()),
            end: range.start().max(range.end()),
        })
    }

    pub fn review() -> Self {
        Self {
            scope: SelectionScope::Review,
            path: String::new(),
            side: String::new(),
            start: 0,
            end: 0,
        }
    }

    pub fn file(path: impl Into<String>) -> Self {
        Self {
            scope: SelectionScope::File,
            path: path.into(),
            side: String::new(),
            start: 0,
            end: 0,
        }
    }

    pub fn is_lines(&self) -> bool {
        self.scope == SelectionScope::Lines
    }

    pub fn diff_side(&self) -> DiffSide {
        if self.side == "deletions" {
            DiffSide::Original
        } else {
            DiffSide::Modified
        }
    }

    pub fn label(&self) -> String {
        match self.scope {
            SelectionScope::Review => "Entire review".into(),
            SelectionScope::File => self.path.clone(),
            SelectionScope::Lines => format!("{}:{}–{} · {}", self.path, self.start, self.end, self.side),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Comment {
    pub selection: Selection,
    pub id: String,
    pub body: String,
    pub status: String,
    pub digest: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Provider {
    pub id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub install_hint: String,
    pub available: bool,
}

impl Provider {
    pub fn display_label(&self) -> &str {
        if self.label.is_empty() {
            Self::label(&self.id)
        } else {
            &self.label
        }
    }

    pub fn label(id: &str) -> &str {
        match id {
            "codex" => "Codex",
            "claude" => "Claude Code",
            other => other,
        }
    }

    pub fn format_list(providers: &[Self]) -> String {
        let labels: Vec<&str> = providers.iter().map(Self::display_label).collect();
        match labels.as_slice() {
            [] => "an agent CLI".into(),
            [only] => (*only).into(),
            [first, second] => format!("{first} or {second}"),
            [head @ .., last] => format!("{}, or {last}", head.join(", ")),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct AgentEvent {
    pub kind: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct AgentApproval {
    pub id: String,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRun {
    pub id: String,
    pub status: String,
    pub mode: String,
    pub events: Vec<AgentEvent>,
    #[serde(default)]
    pub approvals: Vec<AgentApproval>,
    /// The review this run belongs to. Set by the app, not the host.
    #[serde(skip)]
    pub scope_key: String,
    #[serde(default)]
    pub thread: Option<ReviewThread>,
}

impl AgentRun {
    pub fn is_active(&self) -> bool {
        self.status == "running"
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ThreadTarget {
    pub selection: Selection,
    #[serde(default)]
    pub digest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum ReviewThreadKind {
    Question {
        #[serde(default)]
        archived: bool,
    },
    Change {
        /// The comments a change thread was asked to address.
        changes: Vec<Comment>,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewThread {
    pub id: String,
    pub body: String,
    #[serde(default)]
    pub target: Option<ThreadTarget>,
    pub head_sha: String,
    pub merge_base: String,
    pub updated_at: String,
    pub turns: Vec<ThreadTurn>,
    #[serde(flatten)]
    pub kind: ReviewThreadKind,
}

impl ReviewThread {
    pub fn is_question(&self) -> bool {
        matches!(self.kind, ReviewThreadKind::Question { .. })
    }

    pub fn is_archived(&self) -> bool {
        matches!(self.kind, ReviewThreadKind::Question { archived: true })
    }

    pub fn changes(&self) -> &[Comment] {
        match &self.kind {
            ReviewThreadKind::Change { changes } => changes,
            ReviewThreadKind::Question { .. } => &[],
        }
    }

    /// Whether an agent was asked to address this comment here.
    pub fn addresses(&self, comment_id: &str) -> bool {
        self.changes().iter().any(|change| change.id == comment_id)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct ThreadTurn {
    pub id: String,
    pub question: String,
    pub provider: String,
    pub status: String,
    pub events: Vec<AgentEvent>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePatch {
    pub patch: String,
    pub digest: String,
    pub too_large: bool,
    #[serde(default)]
    pub deferred: bool,
}
#[derive(Deserialize)]
pub struct ReviewPatch {
    pub path: String,
    #[serde(flatten)]
    pub patch: FilePatch,
    pub error: Option<String>,
}

impl FilePatch {
    /// Shown instead of a diff when the patch can't be displayed inline.
    pub fn notice(&self) -> Option<String> {
        if self.too_large {
            Some("This patch exceeds the 2 MB inline limit.".into())
        } else if self.patch == "Binary file (untracked)" {
            Some("Binary file".into())
        } else {
            None
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct WorkingTreeState {
    pub repo: String,
    pub branch: String,
    pub sha: String,
    pub revision: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingReview {
    pub review: Review,
    pub snapshot_id: String,
    pub state: ReviewState,
    pub path: Option<String>,
    #[serde(default)]
    pub patch: FilePatch,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkingTreeQueueItem {
    pub branch: String,
    pub sha: String,
    #[serde(default)]
    pub changed_files: usize,
    #[serde(default)]
    pub staged_files: usize,
    #[serde(default)]
    pub unstaged_files: usize,
    #[serde(default)]
    pub untracked_files: usize,
    #[serde(default)]
    pub dirty: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalBranchItem {
    pub name: String,
    #[serde(rename = "ref")]
    pub ref_name: String,
    pub sha: String,
    #[serde(default)]
    pub current: bool,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default)]
    pub ahead: usize,
    #[serde(default)]
    pub behind: usize,
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub upstream: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalQueue {
    pub repo: String,
    #[serde(default)]
    pub default_base: String,
    #[serde(default)]
    pub working_tree: WorkingTreeQueueItem,
    #[serde(default)]
    pub branches: Vec<LocalBranchItem>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PullRequestQueueRole {
    #[default]
    Authored,
    ReviewRequested,
    Both,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestQueueItem {
    pub number: usize,
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub is_draft: bool,
    #[serde(default)]
    pub head_ref_name: String,
    #[serde(default)]
    pub base_ref_name: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub additions: usize,
    #[serde(default)]
    pub deletions: usize,
    #[serde(default)]
    pub changed_files: usize,
    #[serde(default)]
    pub review_decision: Option<String>,
    #[serde(default)]
    pub role: PullRequestQueueRole,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullRequestQueue {
    pub repo: String,
    #[serde(default)]
    pub items: Vec<PullRequestQueueItem>,
    #[serde(default)]
    pub unavailable_reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_state_reads_comments_and_threads_from_the_host() {
        let state: ReviewState = serde_json::from_value(serde_json::json!({
            "viewed": { "a.rs": "digest" },
            "comments": [{
                "selection": {
                    "scope": "lines", "path": "a.rs", "side": "deletions", "start": 2, "end": 4
                },
                "id": "c1", "body": "Rename this", "headSha": "h", "mergeBase": "m",
                "digest": "digest", "createdAt": "now", "status": "queued"
            }],
            "threads": [{
                "id": "t1", "kind": "question", "body": "Why?", "headSha": "h", "mergeBase": "m",
                "createdAt": "now", "updatedAt": "now",
                "target": {
                    "selection": { "scope": "file", "path": "a.rs" },
                    "digest": "digest"
                },
                "turns": [{
                    "id": "r1", "question": "Why?", "provider": "codex", "startedAt": "now",
                    "status": "completed", "events": [{ "kind": "message", "text": "Because" }]
                }]
            }]
        }))
        .unwrap();
        let comment = &state.comments[0];
        assert_eq!(comment.selection.diff_side(), DiffSide::Original);
        assert_eq!(comment.selection.label(), "a.rs:2–4 · deletions");
        assert!(comment.selection.is_lines());
        assert_eq!(state.threads[0].turns[0].events[0].text, "Because");
        assert!(state.threads[0].is_question());
        assert!(!state.threads[0].is_archived());
        assert_eq!(
            state.threads[0]
                .target
                .as_ref()
                .and_then(|t| t.digest.as_deref()),
            Some("digest")
        );

        let viewer_only: ReviewState =
            serde_json::from_value(serde_json::json!({ "viewed": {} })).unwrap();
        assert!(viewer_only.comments.is_empty() && viewer_only.threads.is_empty());
        assert!(!Selection::file("a.rs").is_lines());
    }

    #[test]
    fn change_threads_read_comments_without_unused_selection_fields() {
        let comment = |selection: serde_json::Value| {
            serde_json::json!({
                "selection": selection,
                "id": "c", "body": "Fix", "headSha": "h", "mergeBase": "m",
                "digest": "d", "createdAt": "now", "status": "queued"
            })
        };
        let thread: ReviewThread = serde_json::from_value(serde_json::json!({
            "id": "t", "kind": "change", "body": "Fix", "headSha": "h", "mergeBase": "m",
            "createdAt": "now", "updatedAt": "now", "turns": [],
            "changes": [
                comment(serde_json::json!({ "scope": "review" })),
                comment(serde_json::json!({ "scope": "file", "path": "a.rs" })),
            ]
        }))
        .unwrap();
        assert!(!thread.is_question());
        assert!(!thread.is_archived());
        let labels: Vec<_> = thread
            .changes()
            .iter()
            .map(|change| change.selection.label())
            .collect();
        assert_eq!(labels, ["Entire review", "a.rs"]);

        let unknown: Result<ReviewThread, _> = serde_json::from_value(serde_json::json!({
            "id": "t", "kind": "bogus", "body": "Fix", "headSha": "h", "mergeBase": "m",
            "createdAt": "now", "updatedAt": "now", "turns": []
        }));
        assert!(unknown.is_err());
    }

    #[test]
    fn provider_uses_host_labels_and_formats_dynamic_lists() {
        let providers: Vec<Provider> = serde_json::from_value(serde_json::json!([
            { "id": "codex", "label": "Codex", "available": true },
            { "id": "claude", "label": "Claude Code", "available": true },
            { "id": "custom", "label": "Custom Agent", "installHint": "Install Custom", "available": false }
        ]))
        .unwrap();
        assert_eq!(providers[0].display_label(), "Codex");
        assert_eq!(providers[2].display_label(), "Custom Agent");
        assert_eq!(providers[2].install_hint, "Install Custom");
        assert_eq!(
            Provider::format_list(&providers),
            "Codex, Claude Code, or Custom Agent"
        );
        assert_eq!(Provider::label("unknown"), "unknown");
    }

    #[test]
    fn pull_request_status_follows_state_and_draft() {
        let status = |state: &str, is_draft| {
            PullRequest {
                state: state.into(),
                is_draft,
                ..Default::default()
            }
            .status()
        };
        assert_eq!(status("OPEN", false), Some(PullRequestStatus::Open));
        assert_eq!(status("OPEN", true), Some(PullRequestStatus::Draft));
        assert_eq!(status("MERGED", false), Some(PullRequestStatus::Merged));
        assert_eq!(status("CLOSED", false), Some(PullRequestStatus::Closed));
        assert_eq!(status("", false), None);
    }

    #[test]
    fn branch_label_names_the_checkout_or_head_ref() {
        let mut review = Review {
            request: ReviewRequest::working_tree("/repo"),
            branch: "feature".into(),
            branch_head_sha: "0123456789".into(),
            ..Default::default()
        };
        assert_eq!(review.branch_label(), "feature");
        review.branch = "detached HEAD".into();
        assert_eq!(review.branch_label(), "Detached 0123456");
        review.request.head = Some("refs/remotes/origin/topic".into());
        assert_eq!(review.branch_label(), "topic");
        review.request.head = Some("refs/heads/topic".into());
        assert_eq!(review.branch_label(), "topic");
    }

    #[test]
    fn tab_requests_separate_working_trees_from_committed_comparisons() {
        let empty = ReviewRequest {
            repo: "/repo".into(),
            ..Default::default()
        };
        assert_eq!(
            empty.clone().for_tab(),
            ReviewRequest::working_tree("/repo")
        );
        let committed = ReviewRequest {
            mode: Some("branch".into()),
            ..empty.clone()
        }
        .for_tab();
        assert_eq!(committed.mode.as_deref(), Some("branch"));
        let named = ReviewRequest {
            head: Some("feature".into()),
            ..empty
        }
        .for_tab();
        assert_eq!(named.mode.as_deref(), Some("branch"));
        let working = ReviewRequest {
            base: Some("old-base".into()),
            commit_range: Some(CommitRange {
                start: "a".into(),
                end: "b".into(),
            }),
            mode: Some("working".into()),
            ..named
        };
        assert_eq!(working.for_tab(), ReviewRequest::working_tree("/repo"));
    }

    fn imported_review() -> Review {
        serde_json::from_value(serde_json::json!({
            "repo": "/repo", "base": "refs/sift/owner/repo/42/base",
            "head": "refs/sift/owner/repo/42/head", "name": "repo", "key": "review",
            "branches": [], "files": [], "dirty": false, "branch": "main",
            "branchHeadSha": "abc", "scopeKey": "scope",
            "pullRequest": {
                "number": 42, "title": "Improve the header", "body": "Description\nwith details.",
                "headRefName": "feature", "baseRefName": "main",
                "comparisonBaseRefName": "parent-feature"
            }
        }))
        .unwrap()
    }

    #[test]
    fn pr_metadata_and_comparison_use_readable_branch_names() {
        let mut review = imported_review();
        let pr = review.pull_request.as_ref().unwrap();
        assert_eq!(pr.number, 42);
        assert_eq!(pr.title, "Improve the header");
        assert_eq!(pr.body, "Description\nwith details.");
        assert_eq!(
            review.comparison_refs(),
            ("parent-feature".into(), "feature".into())
        );
        review
            .pull_request
            .as_mut()
            .unwrap()
            .comparison_base_ref_name = None;
        assert_eq!(review.comparison_refs(), ("main".into(), "feature".into()));
        review.request.base = Some("refs/remotes/origin/custom-base".into());
        assert_eq!(
            review.comparison_refs(),
            ("custom-base".into(), "feature".into())
        );
    }

    #[test]
    fn local_comparison_keeps_selected_refs_with_or_without_a_pr() {
        let mut review = imported_review();
        review.request.base = Some("origin/main".into());
        review.request.head = Some("refs/heads/local-feature".into());
        assert_eq!(
            review.comparison_refs(),
            ("main".into(), "local-feature".into())
        );
        review.pull_request = None;
        assert_eq!(
            review.comparison_refs(),
            ("main".into(), "local-feature".into())
        );
        review.request.head = Some("HEAD".into());
        review.branch = "checked-out-feature".into();
        assert_eq!(
            review.comparison_refs(),
            ("main".into(), "checked-out-feature".into())
        );
    }
}
