use std::{collections::HashMap, rc::Rc};
use super::{CloseFind, FindNext, FindPrevious, controls::*, popover::*};
use crate::{
    diff::{
        Diff, DiffAnnotation, DiffEvent, DiffFile, DiffHunkSeparator, DiffLineRange, DiffMode,
        DiffState,
    },
    theme::*,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::*;

const UNCHANGED_LINES_PER_EXPAND: usize = 5;
const FIND_PADDING: f32 = 4.;
const FIND_TOP: f32 = 52.;
const FIND_RIGHT: f32 = UI_SPACING;

pub(super) type AnnotationRenderer =
    Rc<dyn Fn(&DiffAnnotation, &mut Window, &mut App) -> AnyElement>;

pub(super) enum DiffViewEvent {
    ToggleViewed(String),
    LoadFile(String),
    VisibleFileChanged(String),
    AddAnnotation(DiffLineRange),
    AskAboutFile(String),
}

#[derive(Default, PartialEq)]
pub(super) struct DiffViewStatus {
    pub path: Option<String>,
    pub loading: bool,
    pub files: HashMap<String, DiffFileStatus>,
}

#[derive(Default, PartialEq)]
pub(super) struct DiffFileStatus {
    pub counts: (usize, usize),
    pub viewed: bool,
    pub disabled: bool,
    pub deferred: bool,
    pub loading: bool,
}

pub(super) struct DiffView {
    state: Entity<DiffState>,
    status: DiffViewStatus,
    wrap: bool,
    files: Vec<DiffFile>,
    single_file: bool,
    find: Option<Entity<InputState>>,
    find_open: bool,
    find_status: (SharedString, usize),
    _find_subscription: Option<Subscription>,
    annotations: Vec<DiffAnnotation>,
    annotation_renderer: Option<AnnotationRenderer>,
    _state_subscriptions: Vec<Subscription>,
}

impl EventEmitter<DiffViewEvent> for DiffView {}

impl DiffView {
    pub(super) fn new(cx: &mut Context<Self>) -> Self {
        let state = cx.new(|cx| DiffState::new([], cx).with_expansion_lines(UNCHANGED_LINES_PER_EXPAND));
        let subscriptions = vec![
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe(&state, |_, _, event, cx| match event {
                DiffEvent::FileExpanded(path) => cx.emit(DiffViewEvent::LoadFile(path.to_string())),
                DiffEvent::VisibleFileChanged(path) => {
                    cx.emit(DiffViewEvent::VisibleFileChanged(path.to_string()));
                }
                _ => {}
            }),
        ];

        Self {
            state,
            status: DiffViewStatus::default(),
            wrap: false,
            files: Vec::new(),
            single_file: false,
            find: None,
            find_open: false,
            find_status: Default::default(),
            _find_subscription: None,
            annotations: Vec::new(),
            annotation_renderer: None,
            _state_subscriptions: subscriptions,
        }
    }

    pub(super) fn state(&self) -> &Entity<DiffState> {
        &self.state
    }

    pub(super) fn is_selecting(&self, cx: &App) -> bool {
        let state = self.state.read(cx);
        state.is_selecting_lines() || state.is_selecting_text(cx)
    }

    pub(super) fn sync_status(&mut self, status: DiffViewStatus, cx: &mut Context<Self>) {
        if self.status != status {
            self.status = status;
            cx.notify();
        }
    }

    pub(super) fn set_annotation_renderer(&mut self, render: AnnotationRenderer) {
        self.annotation_renderer = Some(render);
    }

    pub(super) fn set_annotations(&mut self, annotations: Vec<DiffAnnotation>, cx: &mut Context<Self>) {
        let unchanged = self.annotations.len() == annotations.len()
            && self.annotations.iter().zip(&annotations).all(|(old, new)| {
                old.id() == new.id() && old.path() == new.path() && old.position() == new.position()
            });
        if !unchanged {
            self.annotations = annotations;
            cx.notify();
        }
    }

    pub(super) fn set_files(
        &mut self,
        files: impl IntoIterator<Item = DiffFile>,
        cx: &mut Context<Self>,
    ) {
        self.files = files.into_iter().collect();
        let path = self.status.path.clone();
        self.show_files(path.as_deref(), cx);
    }

    pub(super) fn replace_file(&mut self, file: DiffFile, cx: &mut Context<Self>) {
        if let Some(slot) = self
            .files
            .iter_mut()
            .find(|slot| slot.path() == file.path())
        {
            *slot = file.clone();
        }
        self.state
            .update(cx, |state, cx| state.replace_file(file, cx));
    }

    fn show_files(&mut self, path: Option<&str>, cx: &mut Context<Self>) {
        let files = if self.single_file {
            path.and_then(|path| self.files.iter().find(|file| file.path().as_str() == path))
                .cloned()
                .into_iter()
                .collect()
        } else {
            self.files.clone()
        };

        self.state
            .update(cx, |state, cx| state.set_files(files, cx));
    }

    pub(super) fn focus_file(&mut self, path: &str, cx: &mut Context<Self>) {
        let shown = self.state.read(cx).files().first().map(|file| file.path().to_string());
        if self.single_file && shown.as_deref() != Some(path) {
            self.show_files(Some(path), cx);
        }

        self.state.update(cx, |state, cx| {
            state.set_selected_lines(None, cx);
            state.set_file_collapsed(path, false, cx);
            state.scroll_to_file(path, cx);
        });
    }

    /// Opens the find bar and selects its query, replacing the query with
    /// the selected text when the selection is within one line.
    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.state.read(cx).selected_text(cx);
        let selected = selected.trim_end_matches(['\n', '\r']);
        let input = self.find_input(window, cx);
        input.update(cx, |input, cx| {
            if !selected.is_empty() && !selected.contains(['\n', '\r']) {
                input.set_value(selected.to_owned(), window, cx);
            }
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        self.find_open = true;
        let query = input.read(cx).value();
        self.state
            .update(cx, |state, cx| state.set_search_query(&query, cx));
        cx.notify();
    }

    pub(super) fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self
            .find
            .as_ref()
            .is_some_and(|input| input.focus_handle(cx).contains_focused(window, cx));
        if self.find_open && focused {
            self.close_find(window, cx);
        } else {
            self.open_find(window, cx);
        }
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.find_open {
            return;
        }
        self.find_open = false;
        self.state.update(cx, |state, cx| {
            state.set_search_query("", cx);
            window.focus(&state.focus_handle(cx), cx);
        });
        cx.notify();
    }

    fn find_input(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<InputState> {
        if let Some(input) = &self.find {
            return input.clone();
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
        let subscription =
            cx.subscribe_in(&input, window, |this, input, event: &InputEvent, _, cx| {
                if let InputEvent::Change = event
                    && this.find_open
                {
                    let query = input.read(cx).value();
                    this.state
                        .update(cx, |state, cx| state.set_search_query(&query, cx));
                }
            });
        self._find_subscription = Some(subscription);
        self.find = Some(input.clone());
        input
    }

    fn find_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let input = self.find.clone()?;
        let open = self.find_open && self.status.path.is_some();
        let motion = PopoverMotion::new("diff-find-motion", open, window, cx);
        if !motion.visible() {
            return None;
        }
        if open {
            let state = self.state.read(cx);
            let count = state.search_match_count();
            let status = if state.search_query().is_empty() {
                String::new()
            } else {
                match (state.current_search_match(), count) {
                    (_, 0) => "No results".to_owned(),
                    (Some(current), count) => format!("{} of {count}", current + 1),
                    (None, count) => format!("{count} results"),
                }
            };
            self.find_status = (status.into(), count);
        }
        let (status, count) = self.find_status.clone();
        let step = |forward: bool| {
            cx.listener(move |this: &mut Self, _, _, cx| {
                this.state
                    .update(cx, |state, cx| state.select_search_match(forward, cx));
            })
        };
        let bar = popover_surface()
            .id("diff-find")
            .occlude()
            .key_context("SiftFind")
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| this.close_find(window, cx)))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| {
                this.state
                    .update(cx, |state, cx| state.select_search_match(true, cx));
            }))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| {
                this.state
                    .update(cx, |state, cx| state.select_search_match(false, cx));
            }))
            .flex_row()
            .items_center()
            .gap(px(2.))
            .p(px(FIND_PADDING))
            .text_size(px(12.))
            .line_height(px(HEADER_PILL_LINE_HEIGHT))
            .child(
                Input::new(&input)
                    .id("diff-find-input")
                    .focus_bordered(false)
                    .small()
                    .w(px(220.))
                    .min_h(px(CONTROL_HEIGHT))
                    .max_h(px(CONTROL_HEIGHT))
                    .px(px(CONTROL_PADDING))
                    .py_0()
                    .gap(px(6.))
                    .rounded(px(CONTROL_RADIUS))
                    .bg(rgb(palette().subpanel))
                    .border_1()
                    .border_color(rgb(palette().border))
                    .text_size(px(12.))
                    .line_height(px(HEADER_PILL_LINE_HEIGHT))
                    .prefix(
                        Icon::new(IconName::Search)
                            .size(px(14.))
                            .text_color(rgb(palette().muted)),
                    ),
            )
            .child(
                div()
                    .id("diff-find-status")
                    .debug_selector(|| "diff-find-status".into())
                    .min_w(px(68.))
                    .px(px(6.))
                    .text_color(rgb(palette().muted))
                    .child(status),
            )
            .child(
                shortcut_icon_button(
                    "diff-find-previous",
                    "Previous match",
                    IconName::ArrowUp,
                    &FindPrevious,
                    "SiftFind > Input",
                )
                .disabled(count == 0)
                .on_click(step(false)),
            )
            .child(
                shortcut_icon_button(
                    "diff-find-next",
                    "Next match",
                    IconName::ArrowDown,
                    &FindNext,
                    "SiftFind > Input",
                )
                .disabled(count == 0)
                .on_click(step(true)),
            )
            .child(
                shortcut_icon_button(
                    "diff-find-close",
                    "Close",
                    IconName::Close,
                    &CloseFind,
                    "SiftFind",
                )
                .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
            );
        Some(
            div()
                .absolute()
                .top(px(FIND_TOP))
                .right(px(FIND_RIGHT))
                .child(motion.surface(bar.into_any_element(), open))
                .into_any_element(),
        )
    }

    pub(super) fn is_single_file(&self) -> bool {
        self.single_file
    }

    pub(super) fn toggle_single_file(&mut self, cx: &mut Context<Self>) {
        self.single_file = !self.single_file;
        let path = self.status.path.clone();
        self.show_files(path.as_deref(), cx);
        if let Some(path) = path {
            self.state
                .update(cx, |state, cx| state.scroll_to_file(&path, cx));
        }
    }

    pub(super) fn clear_selection(&mut self, cx: &mut Context<Self>) {
        self.state
            .update(cx, |state, cx| state.set_selected_lines(None, cx));
    }

    pub(super) fn is_split(&self, cx: &App) -> bool {
        self.state.read(cx).mode() == DiffMode::Split
    }

    pub(super) fn set_split(&mut self, split: bool, cx: &mut Context<Self>) {
        let mode = if split {
            DiffMode::Split
        } else {
            DiffMode::Unified
        };
        self.state.update(cx, |state, cx| state.set_mode(mode, cx));
    }

    pub(super) fn set_wrap(&mut self, wrap: bool, cx: &mut Context<Self>) {
        self.wrap = wrap;
        cx.notify();
    }

    pub(super) fn toggle_mode(&mut self, cx: &mut Context<Self>) {
        let mode = if self.is_split(cx) {
            DiffMode::Unified
        } else {
            DiffMode::Split
        };
        self.state.update(cx, |state, cx| state.set_mode(mode, cx));
    }

    pub(super) fn wraps_lines(&self) -> bool {
        self.wrap
    }

    pub(super) fn toggle_wrap(&mut self, cx: &mut Context<Self>) {
        self.wrap = !self.wrap;
        cx.notify();
    }
}

impl DiffView {
    fn diff_file_header(&self, file: &DiffFile, cx: &mut Context<Self>) -> AnyElement {
        let path = file.path().to_string();
        let status = self.status.files.get(&path);
        let load_path = path.clone();
        let viewed = status.is_some_and(|status| status.viewed);
        let (added, removed) = status.map_or((file.additions(), file.deletions()), |status| status.counts);
        row()
            .id(SharedString::from(format!("diff-heading-{path}")))
            .debug_selector({
                let path = path.clone();
                move || format!("diff-heading-{path}")
            })
            .min_w_0()
            .gap(px(UI_SPACING))
            .h(px(CONTROL_HEIGHT))
            .text_size(px(12.))
            .line_height(px(HEADER_PILL_LINE_HEIGHT))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .child(div().min_w_0().truncate().child(path.clone()))
                    .child(
                        CopyButton::new(format!("copy-path-{path}"), path.clone(), "Copy file path"),
                    )
                    .child(
                        row()
                            .flex_shrink_0()
                            .child(div().text_color(rgb(palette().success)).child(format!("+{added}")))
                            .child(div().text_color(rgb(palette().danger)).child(format!("−{removed}"))),
                    ),
            )
            .when(status.is_some_and(|status| status.deferred), |d| {
                d.child(div().text_size(px(11.)).text_color(rgb(palette().muted)).child("Large diff"))
                    .child(pill_button(SharedString::from(format!("load-diff-{path}")),
                        if status.is_some_and(|status| status.loading) { "Loading…" } else { "Load diff" }, None)
                        .disabled(status.is_some_and(|status| status.loading))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.state.update(cx, |state, cx| state.set_file_collapsed(&load_path, false, cx));
                            cx.emit(DiffViewEvent::LoadFile(load_path.clone()));
                        })))
            })
            .child({
                let path = path.clone();
                icon_pill_button(
                    SharedString::from(format!("ask-file-{path}")),
                    "Ask agent about this file",
                    gpui_kit::assets::IconName::Bot,
                )
                .disabled(status.is_none_or(|status| status.disabled))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(DiffViewEvent::AskAboutFile(path.clone()))
                }))
            })
            .child(
                viewed_button(
                    viewed,
                    status.is_none_or(|status| status.disabled),
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(DiffViewEvent::ToggleViewed(path.clone())))),
            )
            .into_any_element()
    }
}

impl Render for DiffView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let find_bar = self.find_bar(window, cx);
        let state = self.state.clone();
        let owner = cx.weak_entity();
        let header_owner = cx.weak_entity();
        let content = if self.status.loading && self.state.read(cx).files().is_empty() {
            empty_state(loading_spinner()).into_any_element()
        } else if self.status.path.is_none() {
            empty_state("No changes").into_any_element()
        } else {
            Diff::new(&self.state)
                .size_full()
                .border_0()
                .render_header(move |file, _, cx| {
                    header_owner.update(cx, |this, cx| this.diff_file_header(file, cx))
                        .unwrap_or_else(|_| div().into_any_element())
                })
                .sticky_header(true)
                .hunk_separator(DiffHunkSeparator::Simple)
                .soft_wrap(self.wrap)
                .text_size(px(12.))
                .annotations(self.annotations.clone())
                .when_some(self.annotation_renderer.clone(), |diff, render| {
                    diff.render_annotation(move |annotation, window, cx| render(annotation, window, cx))
                })
                .on_add_annotation(move |range, _, cx| {
                    state.update(cx, |diff, cx| {
                        diff.set_selected_lines(Some(range.clone()), cx)
                    });
                    _ = owner.update(cx, |_, cx| {
                        cx.emit(DiffViewEvent::AddAnnotation(range.clone()))
                    });
                })
                .into_any_element()
        };

        column()
            .flex_1()
            .min_w_0()
            .size_full()
            .relative()
            .on_action(cx.listener(|this, _: &CloseFind, window, cx| this.close_find(window, cx)))
            .child(div().id("diff-surface").flex_1().min_h_0().overflow_hidden().child(content))
            .children(find_bar)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{DiffView, DiffViewStatus};
    use crate::app::controls::MOTION_DURATION;
    use crate::diff::{DiffFile, DiffLineRange, DiffSide};
    use gpui_kit::{
        AppContext, Context, Entity, Focusable, IntoElement, Render, TestAppContext, Window, div,
        prelude::*, px,
    };
    use std::{cell::Cell, rc::Rc};

    struct Host {
        view: Entity<DiffView>,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(700.)).h(px(300.)).child(self.view.clone())
        }
    }

    struct ResizableHost {
        view: Entity<DiffView>,
        width: f32,
    }

    impl Render for ResizableHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().w(px(self.width)).h(px(300.)).child(self.view.clone())
        }
    }

    #[gpui::test]
    fn loading_and_empty_states_sit_in_the_middle_of_the_diff(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let view = cx.new(DiffView::new);
        let (_, cx) = cx.add_window_view(|_, _| Host { view: view.clone() });
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        };

        for loading in [true, false] {
            cx.update(|_, cx| {
                view.update(cx, |view, cx| {
                    view.sync_status(
                        DiffViewStatus {
                            loading,
                            ..Default::default()
                        },
                        cx,
                    )
                })
            });
            draw(cx);
            let glyph = cx.debug_bounds("empty-state").unwrap();
            assert_eq!(glyph.center().x, px(350.), "loading: {loading}");
            assert!(
                glyph.top() > px(75.) && glyph.bottom() < px(225.),
                "loading: {loading}, glyph: {glyph:?}"
            );
        }
    }

    #[gpui::test]
    fn file_header_controls_follow_a_resize_in_the_same_frame(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (host, cx) = cx.add_window_view(|_, cx| ResizableHost {
            width: 700.,
            view: cx.new(|cx| {
                let mut view = DiffView::new(cx);
                let files = DiffFile::parse("diff --git a/file.rs b/file.rs\n--- a/file.rs\n+++ b/file.rs\n@@ -1 +1 @@\n-old\n+new\n").unwrap();
                view.set_files(files, cx);
                view.sync_status(DiffViewStatus { path: Some("file.rs".into()), ..Default::default() }, cx);
                view
            }),
        });
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        };
        for _ in 0..3 {
            draw(cx);
        }
        let inset = px(crate::theme::UI_SPACING);
        let heading = cx.debug_bounds("diff-heading-file.rs").unwrap();
        assert_eq!(heading.right(), px(700.) - inset);

        for width in [520., 760.] {
            cx.update(|window, cx| {
                host.update(cx, |host, cx| {
                    host.width = width;
                    cx.notify();
                });
                _ = window.draw(cx);
            });
            let heading = cx.debug_bounds("diff-heading-file.rs").unwrap();
            assert_eq!(heading.right(), px(width) - inset, "at {width}px");
        }
    }

    #[gpui::test]
    fn single_file_mode_shows_only_the_current_file(cx: &mut TestAppContext) {
        let view = cx.new(DiffView::new);
        let shown = |cx: &mut TestAppContext| {
            view.read_with(cx, |view, cx| {
                view.state()
                    .read(cx)
                    .files()
                    .iter()
                    .map(|file| file.path().to_string())
                    .collect::<Vec<_>>()
            })
        };
        view.update(cx, |view, cx| {
            let files = DiffFile::parse(
                "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-a\n+b\n\
                 diff --git a/b.rs b/b.rs\n--- a/b.rs\n+++ b/b.rs\n@@ -1 +1 @@\n-a\n+b\n",
            )
            .unwrap();
            view.set_files(files, cx);
            view.focus_file("b.rs", cx);
            view.sync_status(DiffViewStatus { path: Some("b.rs".into()), ..Default::default() }, cx);
        });
        assert_eq!(shown(cx), ["a.rs", "b.rs"]);

        view.update(cx, |view, cx| view.toggle_single_file(cx));
        assert_eq!(shown(cx), ["b.rs"]);
        view.update(cx, |view, cx| view.focus_file("a.rs", cx));
        assert_eq!(shown(cx), ["a.rs"]);

        view.update(cx, |view, cx| view.toggle_single_file(cx));
        assert_eq!(shown(cx), ["a.rs", "b.rs"]);
    }

    #[gpui::test]
    fn file_header_copies_its_path(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (host, cx) = cx.add_window_view(|_, cx| Host {
            view: cx.new(|cx| {
                let mut view = DiffView::new(cx);
                let files = DiffFile::parse("diff --git a/src/app/view.rs b/src/app/view.rs\n--- a/src/app/view.rs\n+++ b/src/app/view.rs\n@@ -1 +1 @@\n-old\n+new\n").unwrap();
                view.set_files(files, cx);
                view.sync_status(DiffViewStatus { path: Some("src/app/view.rs".into()), ..Default::default() }, cx);
                view
            }),
        });
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        };
        draw(cx);
        let heading = cx.debug_bounds("diff-heading-src/app/view.rs").unwrap();
        let copy = cx.debug_bounds("copy-path-src/app/view.rs").unwrap();
        assert!(
            copy.left() > heading.left() && copy.right() < heading.right(),
            "sit inside the file header: {heading:?}, {copy:?}"
        );
        assert_eq!(copy.size.height, px(crate::app::controls::HEADER_PILL_HEIGHT));
        let labelled = cx.update(|window, _| window.find_by_label("Copy file path").bounds());
        assert_eq!(labelled, copy);

        cx.simulate_click(copy.center(), Default::default());
        draw(cx);
        let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
        assert_eq!(copied.as_deref(), Some("src/app/view.rs"));
        let collapsed = cx.update(|_, cx| {
            let view = host.read(cx).view.clone();
            let state = view.read(cx).state.clone();
            state.read(cx).is_file_collapsed("src/app/view.rs")
        });
        assert!(!collapsed, "copying leaves the file expanded");
        let copied_label = cx.update(|window, _| window.find_by_label("Copied").bounds());
        assert_eq!(copied_label, copy, "relabel the button after copying");
    }

    #[gpui::test]
    fn git_context_folds_get_one_button_and_merge_across_hunks(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let hunk = |first: usize, changed: usize| {
            let body: String = (first..first + 11)
                .map(|line| {
                    if line == changed {
                        format!("-line {line}\n+changed {line}\n")
                    } else {
                        format!(" line {line}\n")
                    }
                })
                .collect();
            format!("@@ -{first},11 +{first},11 @@\n{body}")
        };
        let patch = format!(
            "diff --git a/file.txt b/file.txt\n--- a/file.txt\n+++ b/file.txt\n{}{}",
            hunk(5, 10),
            hunk(35, 40)
        );
        struct TallHost {
            view: Entity<DiffView>,
        }
        impl Render for TallHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(700.)).h(px(1600.)).child(self.view.clone())
            }
        }
        let (_, cx) = cx.add_window_view(|_, cx| TallHost {
            view: cx.new(|cx| {
                let mut view = DiffView::new(cx);
                view.set_files(DiffFile::parse(&patch).unwrap(), cx);
                view.sync_status(DiffViewStatus { path: Some("file.txt".into()), ..Default::default() }, cx);
                view
            }),
        });
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        };
        let all = |cx: &mut gpui_kit::VisualTestContext, label: &str| {
            cx.update(|window, _| window.find_all_by_label(label))
        };
        draw(cx);

        assert!(all(cx, "Show 5 lines above").is_empty());
        assert!(all(cx, "Show 5 lines below").is_empty());
        assert_eq!(all(cx, "Expand 2 unchanged lines").len(), 2, "the first and last 2 lines of context");
        let merged = all(cx, "Expand 4 unchanged lines");
        assert_eq!(merged.len(), 1, "the 2 + 2 lines around the hunk boundary share one button");
        assert!(
            merged[0].bounds().size.width > px(600.),
            "the whole fold row is the button: {:?}",
            merged[0].bounds()
        );

        cx.simulate_click(merged[0].bounds().center(), Default::default());
        draw(cx);
        assert!(all(cx, "Expand 4 unchanged lines").is_empty());
        assert_eq!(all(cx, "Expand 2 unchanged lines").len(), 2);
    }

    #[gpui::test]
    fn unchanged_lines_expand_like_github(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let body: String = (1..=41)
            .map(|line| match line {
                10 | 25 | 34 => format!("-line {line}\n+changed {line}\n"),
                _ => format!(" line {line}\n"),
            })
            .collect();
        let patch = format!(
            "diff --git a/file.txt b/file.txt\n--- a/file.txt\n+++ b/file.txt\n@@ -1,41 +1,41 @@\n{body}"
        );
        struct TallHost {
            view: Entity<DiffView>,
        }
        impl Render for TallHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(700.)).h(px(1600.)).child(self.view.clone())
            }
        }
        let (_, cx) = cx.add_window_view(|_, cx| TallHost {
            view: cx.new(|cx| {
                let mut view = DiffView::new(cx);
                view.set_files(DiffFile::parse(&patch).unwrap(), cx);
                view.sync_status(DiffViewStatus { path: Some("file.txt".into()), ..Default::default() }, cx);
                view
            }),
        });
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        };
        let all = |cx: &mut gpui_kit::VisualTestContext, label: &str| {
            cx.update(|window, _| window.find_all_by_label(label))
        };
        draw(cx);

        let above = all(cx, "Show 5 lines above");
        let below = all(cx, "Show 5 lines below");
        assert_eq!(above.len(), 2, "the 6 lines before the first change and the 8-line gap");
        assert_eq!(below.len(), 1, "only the 8-line gap has source above it");
        let (gap_down, gap_up) = (below[0].bounds(), above[1].bounds());
        assert!(
            gap_down.bottom() <= gap_up.top() && gap_down.left() == gap_up.left(),
            "stack ↓ over ↑, each next to the code it extends: {gap_down:?}, {gap_up:?}"
        );
        assert!(all(cx, "Expand 6 unchanged lines").is_empty());
        assert!(all(cx, "Expand 8 unchanged lines").is_empty());
        assert_eq!(all(cx, "Expand 2 unchanged lines").len(), 1, "a short gap gets one button");
        assert_eq!(all(cx, "Expand 4 unchanged lines").len(), 1, "so does a short end of file");

        cx.simulate_click(above[0].bounds().center(), Default::default());
        draw(cx);
        assert_eq!(all(cx, "Show 5 lines above").len(), 1, "5 of the 6 lines open, and 1 is too few to fold");

        let gap_down = all(cx, "Show 5 lines below")[0].bounds();
        cx.simulate_click(gap_down.center(), Default::default());
        draw(cx);
        assert!(all(cx, "Show 5 lines below").is_empty());
        assert!(all(cx, "Show 5 lines above").is_empty());
        assert_eq!(all(cx, "Expand 3 unchanged lines").len(), 1, "the 3 left merge into one button");
    }

    #[gpui::test]
    fn a_file_loaded_in_single_file_mode_stays_loaded_after_switching_back(
        cx: &mut TestAppContext,
    ) {
        let view = cx.new(DiffView::new);
        let deletions = |cx: &mut TestAppContext| {
            view.read_with(cx, |view, cx| {
                view.state()
                    .read(cx)
                    .files()
                    .iter()
                    .map(|file| (file.path().to_string(), file.deletions()))
                    .collect::<Vec<_>>()
            })
        };
        view.update(cx, |view, cx| {
            view.set_files(
                [
                    DiffFile::placeholder("large.rs", "Large diff"),
                    DiffFile::placeholder("small.rs", "Large diff"),
                ],
                cx,
            );
            view.toggle_single_file(cx);
            view.focus_file("small.rs", cx);
        });

        let loaded = DiffFile::parse(
            "diff --git a/large.rs b/large.rs\n--- a/large.rs\n+++ b/large.rs\n@@ -1,2 +1 @@\n-a\n-b\n+c\n",
        )
        .unwrap();
        view.update(cx, |view, cx| {
            view.replace_file(loaded.into_iter().next().unwrap(), cx);
            view.focus_file("large.rs", cx);
        });
        assert_eq!(deletions(cx), [("large.rs".into(), 2)]);

        view.update(cx, |view, cx| view.toggle_single_file(cx));
        assert_eq!(
            deletions(cx),
            [("large.rs".into(), 2), ("small.rs".into(), 0)]
        );
    }

    #[gpui::test]
    fn selections_redraw_the_diff_and_viewed_clicks_emit_an_action(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });

        let (host, cx) = cx.add_window_view(|_, cx| Host {
            view: cx.new(|cx| {
                let mut view = DiffView::new(cx);
                let files = DiffFile::parse("diff --git a/file.rs b/file.rs\n--- a/file.rs\n+++ b/file.rs\n@@ -1,3 +1,3 @@\n before\n-old\n+new\n after\n").unwrap();
                view.set_files(files, cx);
                view.sync_status(DiffViewStatus { path: Some("file.rs".into()), files: [("file.rs".into(), Default::default())].into(), ..Default::default() }, cx);
                view
            }),
        });

        let view = cx.update(|_, cx| host.read(cx).view.clone());
        cx.run_until_parked();

        let notifications = Rc::new(Cell::new(0));
        let actions = Rc::new(Cell::new(0));
        let _subscriptions = cx.update(|_, cx| {
            let notifications = notifications.clone();
            let actions = actions.clone();
            [
                cx.observe(&view, move |_, _| {
                    notifications.set(notifications.get() + 1)
                }),
                cx.subscribe(&view, move |_, event, _| {
                    if matches!(event, super::DiffViewEvent::ToggleViewed(_)) { actions.set(actions.get() + 1); }
                }),
            ]
        });

        let range = DiffLineRange::new("file.rs", DiffSide::Original, 2, 2)
            .with_end_side(DiffSide::Modified);
        view.update(cx, |view, cx| {
            view.state.update(cx, |state, cx| {
                state.set_selected_lines(Some(range.clone()), cx)
            });
        });
        cx.run_until_parked();
        assert!(notifications.get() > 0);
        assert_eq!(actions.get(), 0);

        cx.update(|window, cx| {
            window.refresh();
            _ = window.draw(cx);
            assert_eq!(view.read(cx).state.read(cx).selected_lines(), Some(range));
        });

        let button = cx.update(|window, _| window.find_by_label("Viewed").bounds());
        cx.simulate_click(button.center(), Default::default());
        cx.run_until_parked();
        assert_eq!(actions.get(), 1);

        view.update(cx, |view, cx| {
            view.clear_selection(cx);
            assert!(view.state.read(cx).selected_lines().is_none());
        });

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.state.update(cx, |state, cx| {
                    state.begin_line_selection(
                        crate::diff::DiffLinePosition::new("file.rs", DiffSide::Modified, 2),
                        false, window, cx,
                    );
                });
                assert!(view.is_selecting(cx));
                view.state.update(cx, |state, cx| state.set_files([], cx));
                assert!(!view.is_selecting(cx));
            });
        });
    }

    #[gpui::test]
    fn find_prefills_a_one_line_selection_and_steps_with_enter(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            super::super::bind_shortcuts(cx);
        });
        let (host, cx) = cx.add_window_view(|_, cx| Host {
            view: cx.new(|cx| {
                let mut view = DiffView::new(cx);
                let files = DiffFile::parse(
                    "diff --git a/file.rs b/file.rs\n--- a/file.rs\n+++ b/file.rs\n@@ -1,2 +1,2 @@\n needle\n-old needle\n+new needle\n",
                )
                .unwrap();
                view.set_files(files, cx);
                view.sync_status(DiffViewStatus { path: Some("file.rs".into()), ..Default::default() }, cx);
                view
            }),
        });
        let view = cx.update(|_, cx| host.read(cx).view.clone());
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        };
        let status = |cx: &mut gpui_kit::VisualTestContext| {
            view.read_with(cx, |view, cx| {
                let state = view.state.read(cx);
                (
                    state.search_query().to_owned(),
                    state.current_search_match(),
                    state.search_match_count(),
                )
            })
        };
        draw(cx);

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.state.update(cx, |state, cx| {
                    state.set_selected_lines(
                        Some(DiffLineRange::new("file.rs", DiffSide::Modified, 1, 1)),
                        cx,
                    )
                });
                view.open_find(window, cx);
            })
        });
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert_eq!(status(cx), ("needle".into(), Some(0), 3));
        assert!(cx.debug_bounds("diff-find-status").is_some());

        cx.simulate_keystrokes("enter");
        assert_eq!(status(cx).1, Some(1));
        cx.simulate_keystrokes("shift-enter shift-enter");
        assert_eq!(status(cx).1, Some(2), "wraps back to the last match");

        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(status(cx), (String::new(), None, 0));
        assert!(
            cx.debug_bounds("diff-find-status").is_some(),
            "stays on screen while it animates out"
        );
        cx.executor().advance_clock(MOTION_DURATION);
        draw(cx);
        assert!(cx.debug_bounds("diff-find-status").is_none());

        cx.update(|window, cx| view.update(cx, |view, cx| view.toggle_find(window, cx)));
        assert_eq!(
            status(cx).0,
            "needle",
            "toggling reopens with the last query"
        );
        cx.update(|window, cx| view.update(cx, |view, cx| view.toggle_find(window, cx)));
        assert_eq!(status(cx).0, "", "toggling again closes it");

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.state.update(cx, |state, cx| {
                    state.set_selected_lines(
                        Some(DiffLineRange::new("file.rs", DiffSide::Modified, 1, 2)),
                        cx,
                    )
                });
                view.open_find(window, cx);
            })
        });
        assert_eq!(
            status(cx).0,
            "needle",
            "a multi-line selection keeps the last query"
        );

        cx.simulate_input("old");
        assert_eq!(status(cx), ("old".into(), Some(0), 1));

        // When focus moves into the diff, Cmd-F refocuses find with the new
        // selection instead of closing it, and Escape closes find from the diff.
        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                let focus = view.state.read(cx).focus_handle(cx);
                window.focus(&focus, cx);
                view.state.update(cx, |state, cx| {
                    state.set_selected_lines(
                        Some(DiffLineRange::new("file.rs", DiffSide::Modified, 1, 1)),
                        cx,
                    )
                });
                view.toggle_find(window, cx);
            })
        });
        assert_eq!(
            status(cx),
            ("needle".into(), Some(0), 3),
            "refocuses find and prefills selection when focus was in the diff"
        );

        cx.update(|window, cx| {
            let focus = view.read(cx).state.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        });
        draw(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert_eq!(
            status(cx),
            (String::new(), None, 0),
            "escape closes find even when focus is in the diff"
        );
    }

    #[gpui::test]
    fn find_status_is_empty_until_a_query_is_entered_and_prefills_tabs(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
            super::super::bind_shortcuts(cx);
        });
        let (host, cx) = cx.add_window_view(|_, cx| Host {
            view: cx.new(|cx| {
                let mut view = DiffView::new(cx);
                let files = DiffFile::parse(
                    "diff --git a/tabs.go b/tabs.go\n--- a/tabs.go\n+++ b/tabs.go\n@@ -1 +1 @@\n-\told\n+\tneedle\n",
                )
                .unwrap();
                view.set_files(files, cx);
                view.sync_status(DiffViewStatus { path: Some("tabs.go".into()), ..Default::default() }, cx);
                view
            }),
        });
        let view = cx.update(|_, cx| host.read(cx).view.clone());
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.refresh();
                _ = window.draw(cx);
            });
        };
        draw(cx);

        cx.update(|window, cx| view.update(cx, |view, cx| view.open_find(window, cx)));
        draw(cx);
        assert_eq!(view.read_with(cx, |view, _| view.find_status.0.clone()), "");

        cx.simulate_input("missing");
        draw(cx);
        assert_eq!(
            view.read_with(cx, |view, _| view.find_status.0.clone()),
            "No results"
        );

        cx.update(|window, cx| {
            view.update(cx, |view, cx| {
                view.close_find(window, cx);
                view.state.update(cx, |state, cx| {
                    state.set_selected_lines(
                        Some(DiffLineRange::new("tabs.go", DiffSide::Modified, 1, 1)),
                        cx,
                    )
                });
                view.open_find(window, cx);
            })
        });
        draw(cx);
        assert_eq!(
            view.read_with(cx, |view, cx| {
                let state = view.state.read(cx);
                (state.search_query().to_owned(), state.search_match_count())
            }),
            ("\tneedle".into(), 1)
        );
    }

    #[gpui::test]
    fn deferred_file_buttons_emit_the_path_and_expand_the_file(cx: &mut TestAppContext) {
        use gpui_kit::test::TestQueryExt;
        use super::{DiffFileStatus, DiffViewEvent};
        use std::cell::RefCell;

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let (host, cx) = cx.add_window_view(|_, cx| Host {
            view: cx.new(|cx| {
                let mut view = DiffView::new(cx);
                view.set_files([DiffFile::placeholder("large.rs", "Large diff")], cx);
                view.state.update(cx, |state, cx| state.set_file_collapsed("large.rs", true, cx));
                view.sync_status(DiffViewStatus {
                    path: Some("large.rs".into()),
                    files: [("large.rs".into(), DiffFileStatus {
                        deferred: true, disabled: true, ..Default::default()
                    })].into(),
                    ..Default::default()
                }, cx);
                view
            }),
        });
        let view = cx.update(|_, cx| host.read(cx).view.clone());
        let paths = Rc::new(RefCell::new(Vec::new()));
        let _subscription = cx.update(|_, cx| {
            let paths = paths.clone();
            cx.subscribe(&view, move |_, event, _| {
                if let DiffViewEvent::LoadFile(path) = event {
                    paths.borrow_mut().push(path.clone());
                }
            })
        });
        cx.run_until_parked();
        let button = cx.update(|window, cx| {
            window.refresh();
            _ = window.draw(cx);
            window.find_by_label("Load diff").bounds()
        });
        cx.simulate_click(button.center(), Default::default());
        cx.run_until_parked();
        assert!(!paths.borrow().is_empty());
        assert!(paths.borrow().iter().all(|path| path == "large.rs"));
        cx.update(|_, cx| assert!(!view.read(cx).state.read(cx).is_file_collapsed("large.rs")));
    }

    #[gpui::test]
    fn cached_diff_view_keeps_horizontal_scroll_and_soft_wrap_width(cx: &mut TestAppContext) {
        use gpui_kit::{ScrollDelta, ScrollEvent, StyleRefinement, point};

        struct CachedHost {
            view: Entity<DiffView>,
        }

        impl Render for CachedHost {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .w(px(700.))
                    .h(px(300.))
                    .child(self.view.clone().cached(StyleRefinement::default().size_full()))
            }
        }

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::diff::init(cx);
            crate::theme::init(cx);
        });
        let wide = "x".repeat(240);
        let patch = format!(
            "diff --git a/wide.rs b/wide.rs\n--- a/wide.rs\n+++ b/wide.rs\n@@ -1 +1 @@\n-old {wide}\n+new {wide}\n"
        );
        let (host, cx) = cx.add_window_view(|_, cx| CachedHost {
            view: cx.new(|cx| {
                let mut view = DiffView::new(cx);
                view.set_files(DiffFile::parse(&patch).unwrap(), cx);
                view.sync_status(
                    DiffViewStatus {
                        path: Some("wide.rs".into()),
                        ..Default::default()
                    },
                    cx,
                );
                view
            }),
        });
        let draw = |cx: &mut gpui_kit::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                _ = window.draw(cx);
            });
        };
        for _ in 0..3 {
            draw(cx);
        }

        let view = cx.update(|_, cx| host.read(cx).view.clone());
        let (viewport, max_offset) = cx.update(|_, cx| {
            let state = view.read(cx).state.read(cx);
            let scroll = state.horizontal_scroll();
            (scroll.bounds().size.width, scroll.max_offset().x)
        });
        assert_eq!(viewport, px(700.), "diff viewport should match the cached pane width");
        assert!(max_offset > px(0.), "wide diff should be horizontally scrollable");

        cx.simulate_event(ScrollEvent {
            position: point(px(200.), px(120.)),
            delta: ScrollDelta::Pixels(point(px(-80.), px(0.))),
            ..Default::default()
        });
        draw(cx);
        let offset_x = cx.update(|_, cx| view.read(cx).state.read(cx).horizontal_scroll().offset().x);
        assert!(offset_x < px(0.), "horizontal wheel should scroll the cached diff: {offset_x:?}");

        cx.update(|_, cx| view.update(cx, |view, cx| view.set_wrap(true, cx)));
        for _ in 0..3 {
            draw(cx);
        }
        let (wrapped_viewport, list_width) = cx.update(|_, cx| {
            let state = view.read(cx).state.read(cx);
            (
                state.horizontal_scroll().bounds().size.width,
                state.list().viewport_bounds().size.width,
            )
        });
        assert_eq!(wrapped_viewport, px(700.), "wrapped diff should keep the pane width");
        assert_eq!(list_width, px(700.), "wrapped diff list should not collapse to zero width");
    }
}
