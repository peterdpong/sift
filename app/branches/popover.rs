use crate::{model::ReviewRequest, ui::theme::*};
use crate::sift::{ClosePopover, Sift, Submit, decode};
use crate::ui::controls::*;
use crate::ui::popover::*;
use gpui_kit::*;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    FocusTrapElement, Icon, Sizable,
    input::{Input, InputState},
};
use gpui_kit::prelude::*;
use serde_json::json;

pub(crate) struct BranchPopover {
    pub(crate) form: Option<BranchForm>,
    pub(crate) closing: Option<BranchForm>,
    pub(crate) focus: FocusHandle,
    pub(crate) serial: u64,
}

impl BranchPopover {
    pub(crate) fn new(cx: &mut App) -> Self {
        Self {
            form: None,
            closing: None,
            focus: cx.focus_handle(),
            serial: 0,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.form.is_some()
    }
}

#[derive(Clone)]
pub(crate) struct BranchForm {
    pub(crate) request: ReviewRequest,
    pub(crate) base_input: Entity<InputState>,
    pub(crate) head_input: Entity<InputState>,
    pub(crate) serial: u64,
    pub(crate) anchor: Option<SharedString>,
    pub(crate) ready: bool,
}

impl BranchForm {
    pub(crate) fn manual_request(&self, cx: &App) -> ReviewRequest {
        let base = self.base_input.read(cx).value().trim().to_string();
        let head = self.head_input.read(cx).value().trim().to_string();

        ReviewRequest {
            repo: self.request.repo.clone(),
            base: (!base.is_empty()).then_some(base),
            head: (!head.is_empty()).then_some(head),
            mode: Some("branch".into()),
            commit_range: None,
        }
    }
}

impl Sift {
    pub(crate) fn close_branch_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let closing = self.branch_popover.is_open();
        if let Some(form) = self.branch_popover.form.take().filter(|form| form.ready) {
            self.branch_popover.closing = Some(form);
        }

        self.branch_popover.serial += 1;
        self.diff.update(cx, |diff, cx| diff.clear_selection(cx));
        gpui_kit::base::TextSelection::clear(window, cx);

        if closing && self.branch_popover.focus.contains_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    pub(crate) fn open_branch_popover(
        &mut self,
        repo: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.loading || self.patch_loading || self.submitting || self.folder_picker_open {
            return;
        }
        self.close_repo_switcher(window, cx);
        if self
            .branch_popover
            .form
            .as_ref()
            .is_some_and(|m| m.request.repo == repo)
        {
            self.close_branch_popover(window, cx);
            return;
        }

        self.close_branch_popover(window, cx);
        self.error = None;

        let request = ReviewRequest {
            repo,
            ..Default::default()
        };
        let form = BranchForm {
            request: request.clone(),
            base_input: cx.new(|cx| InputState::new(window, cx).placeholder("Auto-detect base")),
            head_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder("Branch, #123 or PR URL (default: HEAD)")
            }),
            serial: self.branch_popover.serial,
            anchor: Some(format!("add-{}", request.repo).into()),
            ready: true,
        };
        self.branch_popover.form = Some(form);
        cx.notify();
    }

    pub(crate) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.submitting {
            return;
        }
        let Some(form) = self.branch_popover.form.clone() else {
            return;
        };
        self.error = None;
        let request = form.manual_request(cx);
        if request.repo.is_empty() {
            self.error = Some("Choose a repository.".into());
            return;
        }
        let head = request.head.as_deref().unwrap_or_default();
        if head.starts_with("https://github.com/")
            || head.starts_with('#')
            || head.parse::<u64>().is_ok()
        {
            let serial = form.serial;
            self.submitting = true;
            self.rpc(
                "pr",
                json!({
                    "repo": request.repo,
                    "base": request.base,
                    "value": head.trim_start_matches('#'),
                }),
                window,
                cx,
                move |this, result, window, cx| {
                    this.submitting = false;
                    if this
                        .branch_popover
                        .form
                        .as_ref()
                        .is_none_or(|open| open.serial != serial)
                    {
                        return;
                    }
                    if let Some(value) = this.result(result) {
                        match decode(value) {
                            Ok(request) => {
                                if this.branch_popover.serial == serial {
                                    this.close_branch_popover(window, cx);
                                }
                                this.load_review(request, None, window, cx);
                            }
                            Err(e) => this.error = Some(e),
                        }
                    }
                },
            );
        } else {
            self.close_branch_popover(window, cx);
            self.load_review(request, None, window, cx);
        }
        cx.notify();
    }

    fn form_field(
        &self,
        input: &Entity<InputState>,
        id: &'static str,
        title: &str,
        description: &str,
    ) -> AnyElement {
        column()
            .gap_1()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_color(rgb(palette().muted))
                    .text_size(px(12.))
                    .child(title.to_string()),
            )
            .child(
                Input::new(input)
                    .id(id)
                    .small()
                    .min_h(px(CONTROL_HEIGHT))
                    .max_h(px(CONTROL_HEIGHT))
                    .px(px(CONTROL_PADDING))
                    .rounded(px(CONTROL_RADIUS))
                    .bg(rgb(palette().bg))
                    .border_1()
                    .border_color(rgb(palette().control_border))
                    .text_size(px(12.))
                    .disabled(self.submitting)
                    .aria_label(description.to_string()),
            )
            .into_any_element()
    }

    pub(crate) fn branch_popover_content(
        &self,
        form: &BranchForm,
        interactive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = "Open diff in";
        let mut body = column().gap(px(POPOVER_PADDING));
        let mut footer = icon_actions().justify_end();
        body = body.child(
            row()
                .items_start()
                .gap(px(POPOVER_PADDING))
                .child(self.form_field(
                    &form.base_input,
                    "base-input",
                    "Base",
                    "Base branch; leave blank to detect",
                ))
                .child(div().flex().w(relative(0.65)).min_w_0().child(
                    self.form_field(
                        &form.head_input,
                        "head-input",
                        "Branch or PR",
                        "Branch, PR number or URL; leave blank for HEAD",
                    ),
                )),
        );
        if let Some(error) = &self.error {
            body = body.child(div().text_color(rgb(palette().danger)).child(error.clone()));
        }
        {
            let label = if self.submitting {
                "Working…"
            } else {
                "Open diff"
            };
            footer = footer.child(
                pill_button("submit-popover", label, None)
                    .disabled(self.submitting)
                    .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
            );
        }
        let max_height = (window.viewport_size().height - px(80.)).max(px(220.));
        dropdown_surface()
            .id("review-popover")
            .debug_selector(|| "review-popover".into())
            .when(interactive, |d| {
                d.track_focus(&self.branch_popover.focus)
                    .key_context("SiftPopover")
                    .on_action(cx.listener(|this, _: &ClosePopover, window, cx| {
                        this.close_branch_popover(window, cx)
                    }))
                    .on_action(cx.listener(|this, _: &Submit, window, cx| this.submit(window, cx)))
            })
            .w(px(500.))
            .max_w_full()
            .max_h(max_height)
            .child(
                popover_header()
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .map(|d| {
                        let name = std::path::Path::new(&form.request.repo)
                            .file_name()
                            .map(|name| name.to_string_lossy().to_string())
                            .unwrap_or_else(|| form.request.repo.clone());
                        d.child(
                            static_pill()
                                .max_w(px(200.))
                                .text_color(rgb(palette().text))
                                .child(
                                    Icon::new(IconName::Folder)
                                        .size(px(PILL_ICON_SIZE))
                                        .text_color(rgb(palette().muted))
                                        .flex_shrink_0(),
                                )
                                .child(div().min_w_0().truncate().child(name)),
                        )
                    })
                    .child(div().flex_1().min_w_0())
                    .child(
                        shortcut_icon_button(
                            "close-popover",
                            "Close",
                            IconName::Close,
                            &ClosePopover,
                            "SiftPopover",
                        )
                        .flex_shrink_0()
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.close_branch_popover(window, cx)
                        })),
                    ),
            )
            .child(
                div()
                    .id("popover-body")
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .p(px(POPOVER_PADDING))
                    .child(body),
            )
            .child(popover_footer().child(footer))
            .map(|d| {
                if interactive {
                    d.focus_trap("popover-trap", &self.branch_popover.focus)
                        .into_any_element()
                } else {
                    d.into_any_element()
                }
            })
    }
}

#[cfg(test)]
mod tests {
    use super::BranchForm;
    use crate::model::{CommitRange, ReviewRequest};
    use gpui_kit::{App, AppContext, TestAppContext, Window, component::input::InputState};

    fn repo_form(window: &mut Window, cx: &mut App) -> BranchForm {
        BranchForm {
            request: ReviewRequest {
                repo: "/selected-repo".into(),
                base: Some("old-base".into()),
                head: Some("old-branch".into()),
                mode: Some("working".into()),
                commit_range: Some(CommitRange {
                    start: "a".into(),
                    end: "b".into(),
                }),
            },
            base_input: cx.new(|cx| InputState::new(window, cx)),
            head_input: cx.new(|cx| InputState::new(window, cx)),
            serial: 1,
            anchor: None,
            ready: true,
        }
    }

    #[gpui::test]
    fn manual_diff_uses_the_repo_context_and_explicit_comparison(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        cx.add_empty_window().update(|window, cx| {
            let form = repo_form(window, cx);
            let defaults = form.manual_request(cx);
            assert_eq!(defaults.base, None);
            assert_eq!(defaults.head, None);
            assert_eq!(defaults.mode.as_deref(), Some("branch"));

            form.base_input
                .update(cx, |input, cx| input.set_value(" custom-base ", window, cx));
            form.head_input
                .update(cx, |input, cx| input.set_value(" #123 ", window, cx));

            let request = form.manual_request(cx);
            assert_eq!(request.repo, "/selected-repo");
            assert_eq!(request.base.as_deref(), Some("custom-base"));
            assert_eq!(request.head.as_deref(), Some("#123"));
            assert_eq!(request.mode.as_deref(), Some("branch"));
            assert_eq!(request.commit_range, None);
        });
    }
}
