use super::*;
use crate::theme::*;
use controls::*;

#[derive(Default)]
pub(super) struct Agents {
    pub(super) providers: Vec<Provider>,
    pub(super) provider: String,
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
        self.line_notes()
            .into_iter()
            .map(|(position, notes)| {
                DiffAnnotation::line(SharedString::from(notes[0].id.clone()), position)
            })
            .collect()
    }

    pub(super) fn render_annotation(
        &mut self,
        annotation: &DiffAnnotation,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(position) = annotation.position() else {
            return div().into_any_element();
        };
        let Some((_, notes)) = self.line_notes().into_iter().find(|(at, _)| at == position) else {
            return div().into_any_element();
        };

        column()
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
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{NoteKind, Sift};
    use crate::diff::DiffSide;
    use crate::model::*;
    use gpui_kit::{TestAppContext, VisualTestContext};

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
}
