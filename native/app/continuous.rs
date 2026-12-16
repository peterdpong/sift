use super::*;

pub(super) fn prepare_patches(
    entries: Vec<ReviewPatch>,
) -> (HashMap<String, FilePatch>, Vec<DiffFile>) {
    let mut patches = HashMap::new();
    let mut files = Vec::with_capacity(entries.len());
    for entry in entries {
        let path = entry.path;
        let mut patch = entry.patch;
        let file = if let Some(error) = entry.error {
            DiffFile::placeholder(path.clone(), format!("Could not load this diff: {error}"))
        } else if let Some(notice) = patch.notice() {
            DiffFile::placeholder(path.clone(), notice)
        } else {
            match DiffFile::parse(&patch.patch) {
                Ok(files) => files
                    .into_iter()
                    .find(|file| file.path().as_str() == path)
                    .unwrap_or_else(|| DiffFile::placeholder(path.clone(), "No textual changes")),
                Err(error) => DiffFile::placeholder(
                    path.clone(),
                    format!("Could not display this diff: {error}"),
                ),
            }
        };
        patch.patch = String::new();
        patches.insert(path, patch);
        files.push(file);
    }
    files.sort_by(|a, b| super::file_tree::tree_order(a.path(), b.path()));
    (patches, files)
}

#[cfg(test)]
mod tests {
    use super::prepare_patches;
    use crate::model::{FilePatch, ReviewPatch};

    #[test]
    fn prepares_real_source_and_unavailable_files_without_losing_paths_or_digests() {
        let entries = vec![
            ReviewPatch { path: "line\nbreak.ts".into(), patch: FilePatch {
                patch: "diff --git \"a/line\\012break.ts\" \"b/line\\012break.ts\"\nnew file mode 100644\n--- /dev/null\n+++ \"b/line\\012break.ts\"\n@@ -0,0 +1 @@\n+hello\n".into(),
                digest: "text-digest".into(), too_large: false,
            }, error: None },
            ReviewPatch { path: "binary.bin".into(), patch: FilePatch { patch: "Binary file (untracked)".into(), digest: "binary-digest".into(), too_large: false }, error: None },
            ReviewPatch { path: "large.txt".into(), patch: FilePatch { too_large: true, ..Default::default() }, error: None },
            ReviewPatch { path: "unavailable.txt".into(), patch: FilePatch::default(), error: Some("File is unavailable".into()) },
        ];
        let (patches, files) = prepare_patches(entries);
        assert_eq!(
            files
                .iter()
                .map(|file| file.path().as_str())
                .collect::<Vec<_>>(),
            [
                "binary.bin",
                "large.txt",
                "line\nbreak.ts",
                "unavailable.txt"
            ]
        );
        assert_eq!(files[2].additions(), 1);
        assert!(
            files
                .iter()
                .enumerate()
                .all(|(index, file)| index == 2 || (file.additions() == 0 && file.deletions() == 0))
        );
        assert_eq!(patches["line\nbreak.ts"].digest, "text-digest");
        assert_eq!(patches["binary.bin"].digest, "binary-digest");
        assert!(patches["large.txt"].too_large);
        assert!(patches.values().all(|patch| patch.patch.is_empty()));
    }
}

impl Sift {
    pub(super) fn set_active_file(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        if self.file == path {
            return;
        }
        self.patch = path
            .as_ref()
            .and_then(|path| self.patches.get(path))
            .cloned()
            .unwrap_or_default();
        self.file = path;
        cx.notify();
    }

    pub(super) fn load_patches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(review), Some(backend)) = (self.review.as_ref(), self.backend.clone()) else {
            return;
        };
        let params = json!({ "review": review.request, "headSha": review.head_sha, "mergeBase": review.merge_base });
        let preserve_scroll = !self.diff_state(cx).read(cx).files().is_empty();
        self.patch_loading = true;
        self.file_epoch += 1;
        let epoch = self.file_epoch;
        let task = cx.background_executor().spawn(async move {
            backend
                .call("patches", params)
                .and_then(decode::<Vec<ReviewPatch>>)
                .map(prepare_patches)
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.file_epoch != epoch {
                    return;
                }
                this.patch_loading = false;
                match result {
                    Ok((patches, files)) => {
                        this.patches = patches;
                        this.diff.update(cx, |diff, cx| diff.refresh_files(files, preserve_scroll, cx));
                        if let Some(path) = this.file.clone() {
                            this.patch = this.patches.get(&path).cloned().unwrap_or_default();
                            if !preserve_scroll {
                                this.jump_file(path, window, cx);
                            }
                        }
                        let visible = this.diff_state(cx).update(cx, |diff, cx| {
                            for (path, digest) in &this.state.viewed {
                                if this
                                    .patches
                                    .get(path)
                                    .is_some_and(|patch| &patch.digest == digest)
                                {
                                    diff.set_file_collapsed(path, true, cx);
                                }
                            }
                            diff.visible_file().map(ToString::to_string)
                        });
                        if this.file.as_ref().is_some_and(|path| {
                            this.diff_state(cx).read(cx).is_file_collapsed(path)
                        }) {
                            this.set_active_file(visible, cx);
                        }
                    }
                    Err(error) => this.error = Some(error),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn jump_file(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.as_ref() else {
            return;
        };
        if self.file_list.read(cx).file_counts(&path).is_none() {
            return;
        }
        let tab_id = self
            .workspace
            .active_tab_id
            .clone()
            .unwrap_or_else(|| review.key.clone());

        self.file_list.update(cx, |list, cx| list.select_file(&path, cx));

        self.set_active_file(Some(path.clone()), cx);
        gpui_kit::base::TextSelection::clear(window, cx);
        self.diff.update(cx, |diff, cx| diff.focus_file(&path, cx));
        self.workspace.set_file(&tab_id, path);
        self.save_workspace();
    }

    pub(super) fn mark_file_viewed(
        &mut self,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(review), Some(patch)) = (self.review.as_ref(), self.patches.get(&path)) else {
            return;
        };
        if self.loading || self.patch_loading || patch.too_large || patch.digest.is_empty() {
            return;
        }
        let epoch = self.review_epoch;
        let viewed = self.state.viewed.get(&path) != Some(&patch.digest);
        self.rpc("viewed", json!({ "review": review.request, "path": path, "viewed": viewed, "digest": patch.digest }), window, cx,
            move |this, result, _, cx| {
                if this.review_epoch != epoch { return; }
                if let Some(value) = this.result(result) {
                    match decode(value) {
                        Ok(state) => {
                            this.state = state;
                            this.diff_state(cx).update(cx, |diff, cx| diff.set_file_collapsed(&path, viewed, cx));
                        },
                        Err(error) => this.error = Some(error)
                    }
                }
            });
    }
}
