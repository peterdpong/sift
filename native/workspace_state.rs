use crate::model::{Review, ReviewRequest};
use serde::{Deserialize, Serialize};

const DETACHED: &str = "detached HEAD";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceState {
    #[serde(default)]
    pub projects: Vec<Project>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_tab_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub repo: String,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_tab_id: Option<String>,
    #[serde(default)]
    pub tabs: Vec<ReviewTab>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TabKind {
    /// The permanent working tree follows whatever the project has checked out.
    Current,
    Branch,
    Pr,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReviewTab {
    pub id: String,
    pub kind: TabKind,
    pub label: String,
    pub request: ReviewRequest,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scope_key: Option<String>,
    /// The checkout's HEAD when a current tab was last refreshed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_sha: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

impl WorkspaceState {
    pub fn active_tab(&self) -> Option<&ReviewTab> {
        let id = self.active_tab_id.as_ref()?;
        self.tabs().find(|tab| &tab.id == id)
    }

    pub fn active_repo(&self) -> Option<&str> {
        self.active_tab()
            .map(|tab| tab.request.repo.as_str())
            .or_else(|| self.projects.first().map(|project| project.repo.as_str()))
    }

    pub fn active_project(&self) -> Option<&Project> {
        let repo = self.active_repo()?;
        self.project(repo)
    }

    pub fn project(&self, repo: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.repo == repo)
    }

    pub fn project_preferred_tab(&self, repo: &str) -> Option<&ReviewTab> {
        let project = self.project(repo)?;
        if let Some(last_id) = project.last_tab_id.as_deref()
            && let Some(tab) = project.tabs.iter().find(|tab| tab.id == last_id)
        {
            return Some(tab);
        }
        project
            .tabs
            .iter()
            .find(|tab| tab.kind == TabKind::Current)
            .or_else(|| project.tabs.first())
    }

    fn tabs(&self) -> impl Iterator<Item = &ReviewTab> {
        self.projects.iter().flat_map(|p| p.tabs.iter())
    }

    pub fn update_checkout(&mut self, repo: &str, branch: &str, sha: &str) -> bool {
        let Some(project) = self
            .projects
            .iter_mut()
            .find(|project| project.repo == repo)
        else {
            return false;
        };
        let previous = project.tabs.first().cloned();
        let tab = current_tab(project, branch, sha);
        previous.as_ref() != Some(tab)
    }

    pub fn refresh_working_tree(&mut self, review: &Review, file: Option<String>) {
        if let Some(project) = self
            .projects
            .iter_mut()
            .find(|p| p.repo == review.request.repo)
        {
            let tab = current_tab(project, &review.branch, &review.branch_head_sha);
            tab.scope_key = Some(review.scope_key.clone());
            tab.file = file;
        }
    }

    /// Working reviews use the permanent entry; branches and PRs are committed comparisons.
    /// Commits chosen from the working tree tab stay in it rather than opening a branch tab.
    pub fn remember_review(&mut self, review: &Review, request: &ReviewRequest) -> String {
        let commits_in_checkout = request.commit_range.is_some()
            && self.active_tab().is_some_and(|tab| {
                tab.kind == TabKind::Current && tab.request.repo == review.request.repo
            });
        let index = match self
            .projects
            .iter()
            .position(|p| p.repo == review.request.repo)
        {
            Some(index) => index,
            None => {
                self.projects.push(Project {
                    repo: review.request.repo.clone(),
                    name: review.name.clone(),
                    collapsed: false,
                    last_tab_id: None,
                    tabs: vec![],
                });
                self.projects.len() - 1
            }
        };

        let project = &mut self.projects[index];
        project.collapsed = false;
        ensure_current_tab(project);

        let follows_checkout = request.mode.as_deref() == Some("working");
        let id = if follows_checkout || commits_in_checkout {
            let tab = current_tab(project, &review.branch, &review.branch_head_sha);
            tab.scope_key = Some(review.scope_key.clone());
            tab.request = ReviewRequest::working_tree(review.request.repo.clone());
            if commits_in_checkout {
                tab.request = ReviewRequest::working_tree(review.request.repo.clone())
                    .checkout_commits(request.commit_range.clone());
            }
            tab.id.clone()
        } else {
            let head = review.request.head.as_deref().unwrap_or("HEAD");
            let base = review.request.base.as_deref().unwrap_or("main");
            let pr = extract_pr_number(head);
            let tab = ReviewTab {
                id: format!("{}#{}...{}", review.request.repo, base, head),
                kind: if pr.is_some() {
                    TabKind::Pr
                } else {
                    TabKind::Branch
                },
                label: match pr {
                    Some(number) => format!("PR #{number}"),
                    None => head
                        .strip_prefix("refs/heads/")
                        .or_else(|| head.strip_prefix("refs/remotes/"))
                        .unwrap_or(head)
                        .to_string(),
                },
                request: ReviewRequest {
                    repo: review.request.repo.clone(),
                    base: Some(base.to_string()),
                    head: Some(head.to_string()),
                    mode: Some("branch".into()),
                    commit_range: review.request.commit_range.clone(),
                },
                scope_key: Some(review.scope_key.clone()),
                head_sha: None,
                file: None,
            };
            let id = tab.id.clone();
            match project.tabs.iter_mut().find(|t| t.id == id) {
                Some(existing) => {
                    let file = existing.file.take();
                    *existing = ReviewTab { file, ..tab };
                }
                None => project.tabs.push(tab),
            }
            id
        };

        project.last_tab_id = Some(id.clone());
        self.active_tab_id = Some(id.clone());
        id
    }

    #[allow(dead_code)]
    pub fn close_tab(&mut self, id: &str) {
        let Some(index) = self.tabs().position(|t| t.id == id) else {
            return;
        };

        if self
            .tabs()
            .any(|t| t.id == id && t.kind == TabKind::Current)
        {
            return;
        }

        for project in &mut self.projects {
            project.tabs.retain(|t| t.id != id);
            if project.last_tab_id.as_deref() == Some(id) {
                project.last_tab_id = project
                    .tabs
                    .iter()
                    .find(|t| t.kind == TabKind::Current)
                    .or_else(|| project.tabs.first())
                    .map(|t| t.id.clone());
            }
        }

        // If the closed tab is active set the new active tab to the nearest neighbour.
        if self.active_tab_id.as_deref() == Some(id) {
            let remaining: Vec<_> = self.tabs().map(|t| t.id.clone()).collect();
            self.active_tab_id = remaining
                .get(
                    index
                        .saturating_sub(1)
                        .min(remaining.len().saturating_sub(1)),
                )
                .cloned();
        }
    }

    pub fn close_tabs(&mut self, ids: &[String]) {
        if ids.is_empty() {
            return;
        }
        let removed: std::collections::HashSet<&str> = ids
            .iter()
            .map(String::as_str)
            .filter(|id| {
                self.tabs()
                    .any(|tab| tab.id == *id && tab.kind != TabKind::Current)
            })
            .collect();
        if removed.is_empty() {
            return;
        }
        let active_index = self
            .active_tab_id
            .as_deref()
            .filter(|id| removed.contains(id))
            .and_then(|active| self.tabs().position(|tab| tab.id == active));

        for project in &mut self.projects {
            project.tabs.retain(|t| !removed.contains(t.id.as_str()));
            if project
                .last_tab_id
                .as_deref()
                .is_some_and(|id| removed.contains(id))
            {
                project.last_tab_id = project
                    .tabs
                    .iter()
                    .find(|t| t.kind == TabKind::Current)
                    .or_else(|| project.tabs.first())
                    .map(|t| t.id.clone());
            }
        }

        if let Some(index) = active_index {
            let remaining: Vec<_> = self.tabs().map(|t| t.id.clone()).collect();
            self.active_tab_id = remaining
                .get(
                    index
                        .saturating_sub(1)
                        .min(remaining.len().saturating_sub(1)),
                )
                .cloned();
        }
    }

    #[allow(dead_code)]
    pub fn remove_project(&mut self, repo: &str) {
        self.projects.retain(|p| p.repo != repo);
        if self.active_tab().is_none() {
            let first = self.tabs().next().map(|t| t.id.clone());
            self.active_tab_id = first;
        }
    }

    #[allow(dead_code)]
    pub fn collapse_project(&mut self, repo: &str, collapsed: bool) {
        if let Some(project) = self.projects.iter_mut().find(|p| p.repo == repo) {
            project.collapsed = collapsed;
        }
    }

    #[allow(dead_code)]
    pub fn set_file(&mut self, id: &str, file: String) {
        if let Some(tab) = self
            .projects
            .iter_mut()
            .flat_map(|p| p.tabs.iter_mut())
            .find(|t| t.id == id)
        {
            tab.file = Some(file);
        }
    }
}

fn ensure_current_tab(project: &mut Project) -> &mut ReviewTab {
    let index = match project.tabs.iter().position(|t| t.kind == TabKind::Current) {
        Some(index) => index,
        None => {
            project.tabs.insert(
                0,
                ReviewTab {
                    id: format!("{}#current", project.repo),
                    kind: TabKind::Current,
                    label: "Working tree".into(),
                    request: ReviewRequest::working_tree(project.repo.clone()),
                    scope_key: None,
                    head_sha: None,
                    file: None,
                },
            );
            0
        }
    };
    &mut project.tabs[index]
}

fn current_tab<'a>(project: &'a mut Project, branch: &str, sha: &str) -> &'a mut ReviewTab {
    let branch = if branch == DETACHED {
        format!("Detached {}", &sha[..sha.len().min(7)])
    } else {
        branch.to_string()
    };

    let label = format!("Working tree · {branch}");
    let tab = ensure_current_tab(project);

    if tab.label != label {
        // A commit selection belongs to the previous checkout.
        tab.request = ReviewRequest::working_tree(tab.request.repo.clone());
        tab.scope_key = None;
        tab.file = None;
    }

    tab.label = label;
    tab.head_sha = Some(sha.to_owned());
    tab
}

/// The PR number in a ref imported as `refs/sift/<owner>/<repo>/<number>/head`.
pub(crate) fn extract_pr_number(head: &str) -> Option<&str> {
    let parts: Vec<_> = head.strip_prefix("refs/sift/")?.split('/').collect();
    match parts.as_slice() {
        [owner, repo, number, "head"]
            if !owner.is_empty()
                && !repo.is_empty()
                && !number.is_empty()
                && number.bytes().all(|b| b.is_ascii_digit()) =>
        {
            Some(number)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn review(repo: &str, head: &str, mode: &str) -> Review {
        Review {
            request: ReviewRequest {
                repo: repo.into(),
                base: Some("main".into()),
                head: Some(head.into()),
                mode: Some(mode.into()),
                ..Default::default()
            },
            name: repo.trim_start_matches('/').into(),
            branch: "feature".into(),
            branch_head_sha: "0123456789abcdef".into(),
            scope_key: format!("{repo}:{head}:{mode}"),
            ..Default::default()
        }
    }

    fn open(repo: &str, head: Option<&str>) -> ReviewRequest {
        ReviewRequest {
            repo: repo.into(),
            head: head.map(Into::into),
            ..Default::default()
        }
    }

    #[test]
    fn branch_tabs_remain_committed_and_get_a_permanent_working_tree() {
        let mut workspace = WorkspaceState::default();
        let id = workspace.remember_review(
            &review("/a", "feature", "branch"),
            &open("/a", Some("feature")),
        );
        workspace.set_file(&id, "file.ts".into());

        let reopened = workspace.remember_review(
            &review("/a", "feature", "working"),
            &open("/a", Some("feature")),
        );
        assert_eq!(reopened, id);
        let tab = workspace.active_tab().unwrap();
        assert_eq!(tab.file.as_deref(), Some("file.ts"));
        assert_eq!(tab.request.mode.as_deref(), Some("branch"));
        assert_eq!(workspace.projects[0].tabs.len(), 2);
        let current = &workspace.projects[0].tabs[0];
        assert_eq!(current.kind, TabKind::Current);
        assert_eq!(current.request, ReviewRequest::working_tree("/a"));

        workspace.remember_review(
            &review("/b", "feature", "branch"),
            &open("/b", Some("feature")),
        );
        assert_eq!(workspace.projects.len(), 2);
    }

    #[test]
    fn reviews_of_the_checkout_share_one_current_tab() {
        let mut workspace = WorkspaceState::default();
        let request = ReviewRequest::working_tree("/a");
        let first = workspace.remember_review(&review("/a", "HEAD", "working"), &request);
        let second = workspace.remember_review(&review("/a", "HEAD", "working"), &request);
        assert_eq!(first, second);
        let tab = workspace.active_tab().unwrap();
        assert_eq!(tab.kind, TabKind::Current);
        assert_eq!(tab.label, "Working tree · feature");
        assert_eq!(tab.request.base, None);
        assert_eq!(tab.request.mode.as_deref(), Some("working"));
    }

    #[test]
    fn commits_chosen_in_the_working_tree_tab_stay_in_it() {
        let mut workspace = WorkspaceState::default();
        let working = ReviewRequest::working_tree("/a");
        let current = workspace.remember_review(&review("/a", "HEAD", "working"), &working);

        let range = Some(crate::model::CommitRange {
            start: "a".into(),
            end: "b".into(),
        });
        let request = working.clone().checkout_commits(range.clone());
        let mut selection = review("/a", "feature", "branch");
        selection.request.commit_range = range.clone();
        assert_eq!(workspace.remember_review(&selection, &request), current);
        assert_eq!(workspace.projects[0].tabs.len(), 1, "no branch tab is opened");
        let tab = workspace.active_tab().unwrap();
        assert_eq!(tab.request.commit_range, range);
        assert_eq!(tab.request.mode.as_deref(), Some("branch"));

        // "All commits" returns the tab to the live working tree.
        workspace.remember_review(&review("/a", "HEAD", "working"), &working);
        assert_eq!(workspace.active_tab().unwrap().request, working);

        // A selection is dropped when the checkout moves to another branch.
        workspace.remember_review(&selection, &request);
        workspace.update_checkout("/a", "other", "0123456789");
        assert_eq!(workspace.projects[0].tabs[0].request, working);

        // From a branch tab, a selection stays in that branch tab.
        let branch = workspace.remember_review(
            &review("/a", "feature", "branch"),
            &open("/a", Some("feature")),
        );
        assert_eq!(workspace.remember_review(&selection, &selection.request), branch);
        assert_eq!(workspace.projects[0].tabs.len(), 2);
    }

    #[test]
    fn switching_branches_resets_the_current_tab() {
        let mut workspace = WorkspaceState::default();
        let request = ReviewRequest::working_tree("/a");
        let id = workspace.remember_review(&review("/a", "HEAD", "working"), &request);
        workspace.set_file(&id, "file.ts".into());

        let mut detached = review("/a", "HEAD", "working");
        detached.branch = DETACHED.into();
        workspace.remember_review(&detached, &request);
        let tab = workspace.active_tab().unwrap();
        assert_eq!(tab.label, "Working tree · Detached 0123456");
        assert_eq!(tab.file, None);
    }

    #[test]
    fn pr_tabs_are_labeled_and_closing_the_active_tab_selects_a_neighbour() {
        let mut workspace = WorkspaceState::default();
        let current = workspace.remember_review(
            &review("/a", "HEAD", "working"),
            &ReviewRequest::working_tree("/a"),
        );
        let branch = workspace.remember_review(
            &review("/a", "feature", "branch"),
            &open("/a", Some("feature")),
        );
        let head = "refs/sift/owner/project/42/head";
        let pr = workspace.remember_review(&review("/a", head, "branch"), &open("/a", Some(head)));
        assert_eq!(workspace.active_tab().unwrap().label, "PR #42");
        assert_eq!(workspace.active_tab().unwrap().kind, TabKind::Pr);

        workspace.close_tab(&pr);
        assert_eq!(workspace.active_tab_id.as_deref(), Some(branch.as_str()));
        workspace.close_tab(&current);
        assert_eq!(
            workspace.projects[0].tabs.len(),
            2,
            "current tabs stay open"
        );
        workspace.close_tab(&branch);
        assert_eq!(workspace.active_tab_id.as_deref(), Some(current.as_str()));
        assert_eq!(workspace.projects[0].tabs.len(), 1);

        workspace.remove_project("/a");
        assert!(workspace.projects.is_empty());
        assert_eq!(workspace.active_tab_id, None);
    }

    #[test]
    fn close_tabs_removes_selected_tabs_preserves_current_and_selects_neighbour() {
        let mut workspace = WorkspaceState::default();
        let current = workspace.remember_review(
            &review("/a", "HEAD", "working"),
            &ReviewRequest::working_tree("/a"),
        );
        let kept = workspace.remember_review(
            &review("/a", "feature/keep", "branch"),
            &open("/a", Some("feature/keep")),
        );
        let first_custom = workspace.remember_review(
            &review("/a", "old-one", "branch"),
            &open("/a", Some("old-one")),
        );
        let second_custom = workspace.remember_review(
            &review("/a", "old-two", "branch"),
            &open("/a", Some("old-two")),
        );

        workspace.close_tabs(&[current.clone(), first_custom, second_custom]);
        assert_eq!(
            workspace.projects[0]
                .tabs
                .iter()
                .map(|t| t.id.as_str())
                .collect::<Vec<_>>(),
            vec![current.as_str(), kept.as_str()]
        );
        assert_eq!(workspace.active_tab_id.as_deref(), Some(kept.as_str()));
        assert_eq!(
            workspace.projects[0].last_tab_id.as_deref(),
            Some(current.as_str())
        );
    }

    #[test]
    fn only_imported_pr_refs_get_pr_labels() {
        assert_eq!(extract_pr_number("refs/sift/o/r/7/head"), Some("7"));
        assert_eq!(extract_pr_number("refs/sift/o/r/x/head"), None);
        assert_eq!(extract_pr_number("refs/heads/7/head"), None);
    }

    #[test]
    fn background_checkout_updates_do_not_navigate_or_expand_repos() {
        let mut workspace = WorkspaceState::default();
        let branch = workspace.remember_review(
            &review("/a", "feature", "branch"),
            &open("/a", Some("feature")),
        );
        workspace.collapse_project("/a", true);
        assert!(workspace.update_checkout("/a", "new-branch", "new-sha"));
        assert!(!workspace.update_checkout("/a", "new-branch", "new-sha"));
        assert_eq!(workspace.active_tab_id.as_deref(), Some(branch.as_str()));
        assert!(workspace.projects[0].collapsed);
        assert_eq!(
            workspace.projects[0].tabs[0].label,
            "Working tree · new-branch"
        );
        assert!(!workspace.update_checkout("/removed", "feature", "sha"));
    }
}
