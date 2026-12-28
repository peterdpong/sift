use super::controls::*;
use super::popover::*;
use super::*;
use crate::settings::{DiffLayout, PullRequestOrder, Settings, ThemePreference};
use crate::theme::*;
use gpui_kit::{
    assets::IconName,
    base::{Button as BaseButton, Dialog},
    component::switch::Switch,
};
use std::rc::Rc;

const SETTINGS_WIDTH: f32 = 560.;
const SETTINGS_NAV_WIDTH: f32 = 150.;
// Match the section label x-offset: nav inset + menu item 1px border + item padding.
const SETTINGS_NAV_TEXT_INSET: f32 = UI_SPACING + 1. + CONTROL_PADDING;
const SETTINGS_ROW_HEIGHT: f32 = 44.;
const SEGMENT_HEIGHT: f32 = HEADER_PILL_HEIGHT - 4.;
const THEME_CARD_WIDTH: f32 = 116.;
const THEME_PREVIEW_HEIGHT: f32 = 68.;
const SETTINGS_BODY_MIN_HEIGHT: f32 = 150.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum SettingsSection {
    #[default]
    General,
    Appearance,
    #[cfg(debug_assertions)]
    Debug,
}

impl Sift {
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_open = true;
        self.settings_focus.focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_open {
            return;
        }
        self.settings_open = false;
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
        self.save_workspace(cx);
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

    fn show_settings_section(&mut self, section: SettingsSection, cx: &mut Context<Self>) {
        self.settings_section = section;
        cx.notify();
    }

    pub(super) fn settings_button(&self, cx: &mut Context<Self>) -> BaseButton {
        shortcut_icon_pill_button(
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
                    .pl(px(SETTINGS_NAV_TEXT_INSET))
                    .child(
                        div()
                            .debug_selector(|| "settings-title".into())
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
                                    #[cfg(debug_assertions)]
                                    (SettingsSection::Debug, "Debug"),
                                ]
                                .into_iter()
                                .map(|(section, label)| {
                                    let selected = self.settings_section == section;
                                    menu_item(("settings-section", section as usize), selected)
                                        .debug_selector(move || format!("settings-section-{label}"))
                                        .rounded(px(CONTROL_RADIUS))
                                        .px(px(CONTROL_PADDING))
                                        .when(selected, selected_surface)
                                        .child(
                                            div()
                                                .debug_selector(move || {
                                                    format!("settings-section-label-{label}")
                                                })
                                                .child(label),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.show_settings_section(section, cx)
                                        }))
                                }),
                            ),
                    )
                    .child(match self.settings_section {
                        SettingsSection::General => self.general_settings(cx),
                        SettingsSection::Appearance => self.appearance_settings(cx),
                        #[cfg(debug_assertions)]
                        SettingsSection::Debug => self.debug_settings(cx),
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
            .child(section_heading("Pull requests").pt(px(POPOVER_PADDING)))
            .child(
                setting_row(
                    "Order",
                    segmented(
                        "pull-request-order",
                        settings.pull_request_order,
                        [
                            (PullRequestOrder::MineFirst, "Mine"),
                            (PullRequestOrder::ReviewsFirst, "Reviews"),
                            (PullRequestOrder::Updated, "Updated"),
                            (PullRequestOrder::Number, "Newest"),
                        ],
                        {
                            let this = cx.entity().downgrade();
                            move |order, window, cx| {
                                _ = this.update(cx, |this, cx| {
                                    this.update_settings(
                                        |settings| settings.pull_request_order = order,
                                        window,
                                        cx,
                                    )
                                });
                            }
                        },
                    ),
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

    #[cfg(debug_assertions)]
    fn debug_settings(&self, cx: &mut Context<Self>) -> Div {
        const SAMPLE_LONG_ERROR: &str = "GraphQL: This pull request is part of a stack and must be merged using the asynchronous merge REST API. For more information, see https://docs.github.com/rest/pulls/pulls#merge-a-pull-request-asynchronously (mergePullRequest)";

        column()
            .flex_1()
            .min_w_0()
            .px(px(POPOVER_PADDING))
            .py(px(UI_SPACING))
            .child(section_heading("Bottom popover"))
            .child(setting_row(
                "Message",
                row()
                    .gap(px(UI_SPACING))
                    .child(
                        pill_button("debug-toast-error", "Error", None)
                            .debug_selector(|| "debug-toast-error".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_error(
                                    "Could not load the review: remote ref not found.",
                                    cx,
                                );
                            })),
                    )
                    .child(
                        pill_button("debug-toast-warning", "Warning", None)
                            .debug_selector(|| "debug-toast-warning".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_warning(
                                    "This file changed while you were reviewing it.",
                                    cx,
                                );
                            })),
                    )
                    .child(
                        pill_button("debug-toast-info", "Info", None)
                            .debug_selector(|| "debug-toast-info".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_info("Copied file path", cx);
                            })),
                    )
                    .child(
                        pill_button("debug-toast-success", "Success", None)
                            .debug_selector(|| "debug-toast-success".into())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_success("Merged #42", cx);
                            })),
                    ),
            ))
            .child(setting_row(
                "Long error",
                pill_button("debug-toast-long-error", "Trigger", None)
                    .debug_selector(|| "debug-toast-long-error".into())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_error(SAMPLE_LONG_ERROR, cx);
                    })),
            ))
            .child(
                setting_row(
                    "Stack",
                    pill_button("debug-toast-stack", "Trigger 3", None)
                        .debug_selector(|| "debug-toast-stack".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.show_info("Fetched origin/main", cx);
                            this.show_warning("This branch is 2 commits behind main.", cx);
                            this.show_error(
                                "Could not merge #42: required status checks have not passed.",
                                cx,
                            );
                        })),
                )
                .border_b_0(),
            )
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
                        .debug_selector(move || format!("{id}-{index}"))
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
