use super::controls::*;
use super::popover::*;
use super::*;
use crate::settings::{DiffLayout, Settings, ThemePreference};
use crate::theme::*;
use gpui_kit::{
    assets::IconName,
    base::{Button as BaseButton, Dialog},
    component::switch::Switch,
};
use std::rc::Rc;

const SETTINGS_WIDTH: f32 = 580.;
const SETTINGS_NAV_WIDTH: f32 = 150.;
const SETTINGS_ROW_HEIGHT: f32 = 44.;
const SEGMENT_HEIGHT: f32 = HEADER_PILL_HEIGHT - 4.;
const THEME_CARD_WIDTH: f32 = 116.;
const THEME_PREVIEW_HEIGHT: f32 = 68.;
const SETTINGS_BODY_MIN_HEIGHT: f32 = 180.;
const STORAGE_LIST_MAX_HEIGHT: f32 = 280.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SettingsSection {
    #[default]
    General,
    Appearance,
    Storage,
}

#[derive(Default)]
pub(super) struct StorageSettings {
    pub(super) loading: bool,
    pub(super) busy_repo: Option<String>,
    pub(super) confirm_clear: Option<String>,
    pub(super) repos: Option<Result<Vec<RepoStorageSummary>, String>>,
}

impl Sift {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.settings_focus.focus(window, cx);
        if self.settings_section == SettingsSection::Storage {
            self.load_storage(window, cx);
        }
        cx.notify();
    }

    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_open {
            return;
        }
        self.settings_open = false;
        self.storage_settings.confirm_clear = None;
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn update_settings(
        &mut self,
        update: impl FnOnce(&mut Settings),
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        update(&mut self.settings);
        let settings = self.settings.clone();
        self.diff.update(cx, |diff, cx| {
            diff.set_split(settings.diff_layout == DiffLayout::Split, cx);
            diff.set_wrap(settings.wrap_lines, cx);
        });
        self.apply_theme(window, cx);
        self.save_workspace();
        cx.notify();
    }

    pub(super) fn apply_theme(&self, window: &Window, cx: &mut App) {
        let system_is_light = matches!(
            window.appearance(),
            WindowAppearance::Light | WindowAppearance::VibrantLight
        );
        let light = self.settings.theme.is_light(system_is_light);
        if light != (*palette() == LIGHT) {
            crate::theme::apply(light, cx);
        }
    }

    pub(super) fn show_settings_section(
        &mut self,
        section: SettingsSection,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_section = section;
        self.storage_settings.confirm_clear = None;
        if section == SettingsSection::Storage {
            self.load_storage(window, cx);
        }
        cx.notify();
    }

    fn storage_repos(&self) -> Vec<String> {
        let mut repos: Vec<String> = self
            .workspace
            .projects
            .iter()
            .map(|project| project.repo.clone())
            .collect();
        if let Some(review) = &self.review
            && !repos.iter().any(|repo| repo == &review.request.repo)
        {
            repos.push(review.request.repo.clone());
        }
        repos
    }

    pub(super) fn load_storage(&mut self, window: &Window, cx: &mut Context<Self>) {
        let repos = self.storage_repos();
        if repos.is_empty() {
            self.storage_settings.loading = false;
            self.storage_settings.repos = Some(Ok(Vec::new()));
            cx.notify();
            return;
        }
        if self.backend.is_none() {
            self.storage_settings.loading = false;
            cx.notify();
            return;
        }
        self.storage_settings.loading = true;
        cx.notify();
        self.rpc_quiet(
            "storage",
            json!({ "repos": repos }),
            window,
            cx,
            |this, result, _, cx| {
                this.storage_settings.loading = false;
                this.storage_settings.repos =
                    Some(result.and_then(decode::<Vec<RepoStorageSummary>>));
                cx.notify();
            },
        );
    }

    fn update_repo_storage_entry(&mut self, summary: RepoStorageSummary) {
        if let Some(Ok(repos)) = &mut self.storage_settings.repos {
            if let Some(existing) = repos.iter_mut().find(|entry| entry.repo == summary.repo) {
                *existing = summary;
            } else {
                repos.push(summary);
            }
        }
    }

    fn prune_repo_storage(&mut self, repo: String, window: &Window, cx: &mut Context<Self>) {
        if self.storage_settings.busy_repo.is_some() {
            return;
        }
        self.storage_settings.busy_repo = Some(repo.clone());
        self.storage_settings.confirm_clear = None;
        cx.notify();
        self.rpc(
            "pruneStorage",
            json!({ "repo": repo }),
            window,
            cx,
            |this, result, _, cx| {
                this.storage_settings.busy_repo = None;
                if let Some(value) = this.result(result) {
                    match decode::<PruneStorageResponse>(value) {
                        Ok(response) => this.update_repo_storage_entry(response.summary),
                        Err(error) => this.error = Some(error),
                    }
                }
                cx.notify();
            },
        );
    }

    fn clear_repo_storage(&mut self, repo: String, window: &Window, cx: &mut Context<Self>) {
        if self.storage_settings.busy_repo.is_some() {
            return;
        }
        self.storage_settings.busy_repo = Some(repo.clone());
        self.storage_settings.confirm_clear = None;
        cx.notify();
        let cleared_repo = repo.clone();
        self.rpc(
            "clearStorage",
            json!({ "repo": repo }),
            window,
            cx,
            move |this, result, _, cx| {
                this.storage_settings.busy_repo = None;
                if let Some(value) = this.result(result) {
                    match decode::<ClearStorageResponse>(value) {
                        Ok(response) => {
                            this.update_repo_storage_entry(response.summary);
                            if this
                                .review
                                .as_ref()
                                .is_some_and(|review| review.request.repo == cleared_repo)
                            {
                                this.state = ReviewState::default();
                            }
                        }
                        Err(error) => this.error = Some(error),
                    }
                }
                cx.notify();
            },
        );
    }

    pub(super) fn settings_button(&self, cx: &mut Context<Self>) -> BaseButton {
        shortcut_icon_button(
            "open-settings",
            "Settings",
            IconName::Settings,
            &OpenSettings,
            "Sift",
        )
        .on_click(cx.listener(|this, _, window, cx| this.open_settings(window, cx)))
    }

    pub(super) fn settings_modal(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let motion = PopoverMotion::new("settings-motion", self.settings_open, window, cx);
        if !motion.visible() {
            return div().into_any_element();
        }
        let backdrop = motion.fade(div().absolute().inset_0().bg(rgba(0x00000080)));
        let surface = popover_surface()
            .id("settings")
            .debug_selector(|| "settings-modal".into())
            .w(px(SETTINGS_WIDTH))
            .occlude()
            .child(
                popover_header()
                    .child(
                        div()
                            .flex_1()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(
                        icon_button("close-settings", "Close", IconName::Close).on_click(
                            cx.listener(|this, _, window, cx| this.close_settings(window, cx)),
                        ),
                    ),
            )
            .child(
                row()
                    .min_h(px(SETTINGS_BODY_MIN_HEIGHT))
                    .items_start()
                    .gap_0()
                    .child(
                        column()
                            .w(px(SETTINGS_NAV_WIDTH))
                            .flex_shrink_0()
                            .self_stretch()
                            .p(px(UI_SPACING))
                            .gap(px(POPOVER_ITEM_GAP))
                            .bg(rgb(palette().panel))
                            .border_r_1()
                            .border_color(rgb(palette().border))
                            .children(
                                [
                                    (SettingsSection::General, "General"),
                                    (SettingsSection::Appearance, "Appearance"),
                                    (SettingsSection::Storage, "Storage"),
                                ]
                                .into_iter()
                                .map(|(section, label)| {
                                    let selected = self.settings_section == section;
                                    menu_item(("settings-section", section as usize), selected)
                                        .debug_selector(move || {
                                            format!("settings-nav-{}", label.to_ascii_lowercase())
                                        })
                                        .rounded(px(CONTROL_RADIUS))
                                        .px(px(CONTROL_PADDING))
                                        .when(selected, selected_surface)
                                        .child(label)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.show_settings_section(section, window, cx)
                                        }))
                                }),
                            ),
                    )
                    .child(match self.settings_section {
                        SettingsSection::General => self.general_settings(cx),
                        SettingsSection::Appearance => self.appearance_settings(cx),
                        SettingsSection::Storage => self.storage_settings(cx),
                    }),
            );

        if !self.settings_open {
            // Fading out: keep painting the modal, but outside the dialog so
            // focus is already back on the app and nothing takes input.
            let viewport = window.viewport_size();
            return deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("settings-closing")
                        .w(viewport.width)
                        .h(viewport.height)
                        .flex()
                        .items_center()
                        .justify_center()
                        .occlude()
                        .child(backdrop)
                        .child(motion.apply_exiting(surface)),
                ),
            )
            .into_any_element();
        }

        let this = cx.entity().downgrade();
        Dialog::new(cx)
            .focus_handle(self.settings_focus.clone())
            .open(true)
            .on_open_change(move |open, _, window, cx| {
                if !open {
                    _ = this.update(cx, |this, cx| this.close_settings(window, cx));
                }
            })
            .backdrop(backdrop)
            .popup(motion.apply(surface))
            .into_any_element()
    }

    fn general_settings(&self, cx: &mut Context<Self>) -> Div {
        let settings = &self.settings;
        column()
            .flex_1()
            .min_w_0()
            .px(px(POPOVER_PADDING))
            .py(px(UI_SPACING))
            .child(section_heading("Diff viewer defaults"))
            .child(setting_row(
                "Diff layout",
                segmented(
                    "diff-layout",
                    settings.diff_layout,
                    [
                        (DiffLayout::Unified, "Unified"),
                        (DiffLayout::Split, "Split"),
                    ],
                    {
                        let this = cx.entity().downgrade();
                        move |layout, window, cx| {
                            _ = this.update(cx, |this, cx| {
                                this.update_settings(
                                    |settings| settings.diff_layout = layout,
                                    window,
                                    cx,
                                )
                            });
                        }
                    },
                ),
            ))
            .child(
                setting_row(
                    "Wrap long lines",
                    Switch::new("wrap-lines")
                        .checked(settings.wrap_lines)
                        .accessibility_label("Wrap long lines")
                        .on_change(cx.listener(|this, wrap: &bool, window, cx| {
                            let wrap = *wrap;
                            this.update_settings(|settings| settings.wrap_lines = wrap, window, cx)
                        })),
                )
                .border_b_0(),
            )
    }

    fn appearance_settings(&self, cx: &mut Context<Self>) -> Div {
        column()
            .flex_1()
            .min_w_0()
            .px(px(POPOVER_PADDING))
            .py(px(UI_SPACING))
            .child(section_heading("Theme"))
            .child(
                row().pt(px(4.)).gap(px(8.)).children(
                    [
                        (ThemePreference::System, "System"),
                        (ThemePreference::Dark, "Dark"),
                        (ThemePreference::Light, "Light"),
                    ]
                    .into_iter()
                    .map(|(theme, label)| {
                        let selected = self.settings.theme == theme;
                        BaseButton::new(("theme", theme as usize))
                            .debug_selector(move || format!("theme-{label}"))
                            .w(px(THEME_CARD_WIDTH))
                            .flex_col()
                            .items_start()
                            .gap(px(6.))
                            .p(px(4.))
                            .rounded(px(POPOVER_RADIUS))
                            .border_1()
                            .border_color(rgb(if selected {
                                palette().focus
                            } else {
                                palette().border
                            }))
                            .when(selected, |d| d.bg(rgb(palette().selected)))
                            .when(!selected, |d| d.hover(|d| d.bg(rgb(palette().hover))))
                            .focus_visible(|d| d.border_color(rgb(palette().focus)))
                            .aria_selected(selected)
                            .accessibility_label(format!("{label} theme"))
                            .child(theme_preview(theme))
                            .child(div().px(px(2.)).pb(px(2.)).child(label))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.update_settings(|settings| settings.theme = theme, window, cx)
                            }))
                    }),
                ),
            )
    }

    fn storage_settings(&self, cx: &mut Context<Self>) -> Div {
        let storage = &self.storage_settings;
        let busy = storage.busy_repo.is_some();

        let body: AnyElement = match (&storage.repos, storage.loading) {
            (None, true) => row()
                .py(px(16.))
                .gap(px(8.))
                .text_size(px(12.))
                .text_color(rgb(palette().muted))
                .child(loading_spinner())
                .child("Inspecting repository storage…")
                .into_any_element(),
            (None, false) => list_empty_state("No repositories open yet.").into_any_element(),
            (Some(Err(error)), _) => div()
                .py(px(8.))
                .text_size(px(12.))
                .text_color(rgb(palette().danger))
                .child(error.clone())
                .into_any_element(),
            (Some(Ok(repos)), _) if repos.is_empty() => {
                list_empty_state("No repositories open yet.").into_any_element()
            }
            (Some(Ok(repos)), _) => {
                let last_index = repos.len().saturating_sub(1);
                column()
                    .id("storage-repo-list")
                    .debug_selector(|| "storage-repo-list".into())
                    .max_h(px(STORAGE_LIST_MAX_HEIGHT))
                    .overflow_y_scroll()
                    .children(repos.iter().enumerate().map(|(index, entry)| {
                        let repo_id = entry.repo.clone();
                        let confirming =
                            storage.confirm_clear.as_deref() == Some(entry.repo.as_str());
                        let repo_busy =
                            storage.busy_repo.as_deref() == Some(entry.repo.as_str());
                        let can_clear = !entry.is_empty() && entry.error.is_none() && !busy;
                        let can_prune =
                            entry.stale_count > 0 && entry.error.is_none() && !busy;

                        let actions = if confirming {
                            let confirm_repo = repo_id.clone();
                            row()
                                .flex_shrink_0()
                                .gap(px(4.))
                                .child(
                                    pill_button(
                                        ("storage-confirm-clear", index),
                                        "Confirm",
                                        None,
                                    )
                                    .debug_selector(move || {
                                        format!("storage-confirm-clear-{index}")
                                    })
                                    .border_color(rgb(palette().danger))
                                    .text_color(rgb(palette().danger))
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.clear_repo_storage(
                                            confirm_repo.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                                .child(
                                    pill_button(("storage-cancel-clear", index), "Cancel", None)
                                        .debug_selector(move || {
                                            format!("storage-cancel-clear-{index}")
                                        })
                                        .disabled(busy)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.storage_settings.confirm_clear = None;
                                            cx.notify();
                                        })),
                                )
                        } else {
                            let prune_repo = repo_id.clone();
                            let clear_repo = repo_id.clone();
                            row()
                                .flex_shrink_0()
                                .gap(px(4.))
                                .when(entry.stale_count > 0, |r| {
                                    r.child(
                                        pill_button(("storage-prune", index), "Prune", None)
                                            .debug_selector(move || {
                                                format!("storage-prune-{index}")
                                            })
                                            .disabled(!can_prune)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.prune_repo_storage(
                                                    prune_repo.clone(),
                                                    window,
                                                    cx,
                                                );
                                            })),
                                    )
                                })
                                .child(
                                    pill_button(
                                        ("storage-clear", index),
                                        if repo_busy { "Clearing…" } else { "Clear" },
                                        None,
                                    )
                                    .debug_selector(move || format!("storage-clear-{index}"))
                                    .disabled(!can_clear)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.storage_settings.confirm_clear =
                                            Some(clear_repo.clone());
                                        cx.notify();
                                    })),
                                )
                        };

                        row()
                            .debug_selector(move || format!("storage-repo-{index}"))
                            .py(px(10.))
                            .gap(px(10.))
                            .justify_between()
                            .when(index < last_index, |r| {
                                r.border_b_1().border_color(rgb(palette().border))
                            })
                            .child(
                                column()
                                    .flex_1()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(
                                        row()
                                            .gap(px(6.))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .truncate()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(entry.name.clone()),
                                            )
                                            .when(entry.error.is_none(), |r| {
                                                r.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(px(11.))
                                                        .text_color(rgb(palette().muted))
                                                        .child(format_bytes(entry.total_bytes)),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.))
                                            .text_color(rgb(if entry.error.is_some() {
                                                palette().danger
                                            } else {
                                                palette().muted
                                            }))
                                            .truncate()
                                            .child(entry.detail_line()),
                                    )
                                    .when(!entry.storage_dir.is_empty(), |col| {
                                        col.child(
                                            div()
                                                .text_size(px(10.))
                                                .text_color(rgb(palette().muted))
                                                .truncate()
                                                .child(entry.storage_dir.clone()),
                                        )
                                    }),
                            )
                            .child(actions)
                    }))
                    .into_any_element()
            }
        };

        column()
            .flex_1()
            .min_w_0()
            .px(px(POPOVER_PADDING))
            .py(px(UI_SPACING))
            .child(
                row()
                    .justify_between()
                    .child(section_heading("Review metadata"))
                    .child(
                        icon_button("storage-refresh", "Refresh storage", IconName::RefreshCw)
                            .disabled(storage.loading || busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.load_storage(window, cx);
                            })),
                    ),
            )
            .child(
                div()
                    .pb(px(8.))
                    .text_size(px(11.))
                    .text_color(rgb(palette().muted))
                    .child(
                        "Stored in each repository’s .git/sift folder. Stale entries are cleaned up automatically on fetch and PR merge.",
                    ),
            )
            .child(body)
    }
}

fn theme_preview(theme: ThemePreference) -> Div {
    let preview = div()
        .relative()
        .w_full()
        .h(px(THEME_PREVIEW_HEIGHT))
        .rounded(px(POPOVER_RADIUS - 4.))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(palette().border));
    match theme {
        ThemePreference::Dark => preview.child(mock_window(&DARK)),
        ThemePreference::Light => preview.child(mock_window(&LIGHT)),
        ThemePreference::System => preview.child(mock_window(&LIGHT)).child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .w_1_2()
                .h_full()
                .overflow_hidden()
                .child(div().w(px(THEME_CARD_WIDTH - 10.)).h_full().child(mock_window(&DARK))),
        ),
    }
}

fn mock_window(p: &Palette) -> Div {
    let bar = |width: f32, color: u32| {
        div()
            .h(px(4.))
            .w(px(width))
            .rounded(px(2.))
            .bg(rgb(color))
    };
    let pill = |width: f32| {
        div()
            .h(px(9.))
            .w(px(width))
            .rounded(px(3.))
            .bg(rgb(p.surface))
            .border_1()
            .border_color(rgb(p.control_border))
    };
    row()
        .size_full()
        .items_start()
        .gap_0()
        .bg(rgb(p.bg))
        .child(
            div()
                .w(px(20.))
                .h_full()
                .flex_shrink_0()
                .bg(rgb(p.panel))
                .border_r_1()
                .border_color(rgb(p.border)),
        )
        .child(
            column()
                .flex_1()
                .p(px(6.))
                .gap(px(5.))
                .child(row().gap(px(3.)).child(pill(18.)).child(pill(28.)))
                .child(bar(54., p.diff_added_emphasis))
                .child(bar(40., p.diff_deleted_emphasis))
                .child(bar(48., p.selected_border)),
        )
}

fn section_heading(label: &'static str) -> Div {
    popover_section_heading(label).pt(px(UI_SPACING)).pb(px(4.))
}

fn setting_row(label: &'static str, control: impl IntoElement) -> Div {
    row()
        .h(px(SETTINGS_ROW_HEIGHT))
        .justify_between()
        .border_b_1()
        .border_color(rgb(palette().border))
        .child(label)
        .child(control)
}

fn segmented<T: Copy + PartialEq + 'static, const N: usize>(
    id: &'static str,
    value: T,
    options: [(T, &'static str); N],
    on_select: impl Fn(T, &mut Window, &mut App) + 'static,
) -> Div {
    let on_select = Rc::new(on_select);
    row()
        .debug_selector(move || id.into())
        .p(px(1.))
        .gap(px(2.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(rgb(palette().control_border))
        .bg(rgb(palette().panel))
        .children(
            options
                .into_iter()
                .enumerate()
                .map(|(index, (option, label))| {
                    let selected = option == value;
                    let on_select = on_select.clone();
                    BaseButton::new((id, index))
                        .h(px(SEGMENT_HEIGHT))
                        .px(px(10.))
                        .rounded(px(CONTROL_RADIUS - 2.))
                        .border_1()
                        .border_color(rgba(0x00000000))
                        .text_size(px(12.))
                        .text_color(rgb(palette().muted))
                        .when(selected, selected_surface)
                        .when(!selected, |d| {
                            d.hover(|d| d.bg(rgb(palette().hover)).text_color(rgb(palette().text)))
                        })
                        .focus_visible(|d| d.border_color(rgb(palette().focus)))
                        .aria_selected(selected)
                        .accessibility_label(label)
                        .child(label)
                        .on_click(move |_, window, cx| on_select(option, window, cx))
                }),
        )
}
