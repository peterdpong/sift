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

fn short_ref(name: &str) -> String {
    let name = name
        .strip_prefix("refs/heads/")
        .or_else(|| name.strip_prefix("refs/remotes/"))
        .unwrap_or(name);
    name.strip_prefix("origin/").unwrap_or(name).to_owned()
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
            return short_ref(head);
        }
        if self.branch == "detached HEAD" || self.branch.is_empty() {
            let sha = &self.branch_head_sha;
            return format!("Detached {}", sha.get(..7).unwrap_or(sha));
        }
        self.branch.clone()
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
        (short_ref(base), short_ref(head))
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

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RepoStorageSummary {
    pub repo: String,
    pub name: String,
    pub storage_dir: String,
    pub total_bytes: u64,
    pub review_count: usize,
    pub viewed_files: usize,
    pub comment_count: usize,
    pub thread_count: usize,
    pub pr_cache_count: usize,
    pub corrupt_count: usize,
    pub stale_count: usize,
    pub stale_bytes: u64,
    #[serde(default)]
    pub error: Option<String>,
}

impl RepoStorageSummary {
    pub fn is_empty(&self) -> bool {
        self.total_bytes == 0
            && self.review_count == 0
            && self.pr_cache_count == 0
            && self.corrupt_count == 0
    }

    pub fn detail_line(&self) -> String {
        if let Some(error) = &self.error {
            return error.clone();
        }
        if self.is_empty() {
            return "No stored metadata".into();
        }
        let mut parts = Vec::new();
        if self.review_count > 0 {
            parts.push(plural(self.review_count, "review", "reviews"));
        }
        if self.viewed_files > 0 {
            parts.push(format!("{} viewed", self.viewed_files));
        }
        if self.comment_count > 0 {
            parts.push(plural(self.comment_count, "comment", "comments"));
        }
        if self.thread_count > 0 {
            parts.push(plural(self.thread_count, "thread", "threads"));
        }
        if self.pr_cache_count > 0 {
            parts.push(plural(self.pr_cache_count, "PR cache", "PR caches"));
        }
        if self.corrupt_count > 0 {
            parts.push(plural(self.corrupt_count, "corrupt file", "corrupt files"));
        }
        if self.stale_count > 0 {
            parts.push(format!(
                "{} stale ({})",
                self.stale_count,
                format_bytes(self.stale_bytes)
            ));
        }
        parts.join(" · ")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageCleanupResult {
    pub removed_files: usize,
    pub removed_bytes: u64,
    pub removed_refs: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PruneStorageResponse {
    pub summary: RepoStorageSummary,
    #[allow(dead_code)]
    pub pruned: StorageCleanupResult,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearStorageResponse {
    pub summary: RepoStorageSummary,
    #[allow(dead_code)]
    pub cleared: StorageCleanupResult,
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let value = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if value < MB {
        format!("{:.1} KB", value / KB)
    } else if value < GB {
        format!("{:.1} MB", value / MB)
    } else {
        format!("{:.1} GB", value / GB)
    }
}

fn plural(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural}")
    }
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

    #[test]
    fn repo_storage_summary_formats_sizes_and_details() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.0 MB");

        let empty = RepoStorageSummary {
            repo: "/repo".into(),
            name: "repo".into(),
            storage_dir: "/repo/.git/sift".into(),
            ..Default::default()
        };
        assert!(empty.is_empty());
        assert_eq!(empty.detail_line(), "No stored metadata");

        let populated = RepoStorageSummary {
            repo: "/repo".into(),
            name: "repo".into(),
            storage_dir: "/repo/.git/sift".into(),
            total_bytes: 4096,
            review_count: 2,
            viewed_files: 5,
            comment_count: 1,
            thread_count: 3,
            pr_cache_count: 1,
            corrupt_count: 0,
            stale_count: 1,
            stale_bytes: 1024,
            error: None,
        };
        assert!(!populated.is_empty());
        assert_eq!(
            populated.detail_line(),
            "2 reviews · 5 viewed · 1 comment · 3 threads · 1 PR cache · 1 stale (1.0 KB)"
        );
    }
}
