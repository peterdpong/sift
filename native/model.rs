use crate::git_format::{checkout_label, short_ref};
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
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PullRequestStatus {
    Open,
    Draft,
    Merged,
    Closed,
}

impl PullRequestStatus {
    pub fn from_state(state: &str, is_draft: bool) -> Option<Self> {
        match state.to_ascii_uppercase().as_str() {
            "OPEN" if is_draft => Some(Self::Draft),
            "OPEN" => Some(Self::Open),
            "MERGED" => Some(Self::Merged),
            "CLOSED" => Some(Self::Closed),
            _ => None,
        }
    }
}

impl PullRequest {
    pub fn status(&self) -> Option<PullRequestStatus> {
        PullRequestStatus::from_state(&self.state, self.is_draft)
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
    Opened,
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

impl PullRequestQueueItem {
    pub fn status(&self) -> PullRequestStatus {
        PullRequestStatus::from_state(&self.state, self.is_draft).unwrap_or(if self.is_draft {
            PullRequestStatus::Draft
        } else {
            PullRequestStatus::Open
        })
    }

    pub fn from_pull_request(pr: &PullRequest, role: PullRequestQueueRole) -> Self {
        Self {
            number: pr.number,
            title: pr.title.clone(),
            body: pr.body.clone(),
            url: pr.url.clone(),
            author: pr.author.clone(),
            state: pr.state.clone(),
            is_draft: pr.is_draft,
            head_ref_name: pr.head_ref_name.clone(),
            base_ref_name: pr.base_ref_name.clone(),
            updated_at: pr.updated_at.clone(),
            role,
            ..Default::default()
        }
    }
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

        let queue_status = |state: &str, is_draft| {
            PullRequestQueueItem {
                state: state.into(),
                is_draft,
                ..Default::default()
            }
            .status()
        };
        assert_eq!(queue_status("OPEN", false), PullRequestStatus::Open);
        assert_eq!(queue_status("OPEN", true), PullRequestStatus::Draft);
        assert_eq!(queue_status("MERGED", false), PullRequestStatus::Merged);
        assert_eq!(queue_status("MERGED", true), PullRequestStatus::Merged);
        assert_eq!(queue_status("CLOSED", false), PullRequestStatus::Closed);
        assert_eq!(queue_status("", true), PullRequestStatus::Draft);
        assert_eq!(queue_status("", false), PullRequestStatus::Open);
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
