extern crate gpui_kit as gpui;
mod diff;
rust_i18n::i18n!("app/diff/locales", fallback = "en");
mod backend;
mod branches;
mod client_state;
mod command_palette;
mod commits;
mod continuous;
mod diff_view;
mod file_list;
mod file_tree;
mod git_format;
mod header;
mod model;
mod pr_actions;
mod settings;
mod settings_modal;
mod sidebar;
mod sift;
mod ui;
mod view;
mod working_tree;
mod workspace_state;
use gpui_kit::*;
use model::{CommitRange, ReviewRequest};
use sift::*;

fn initial_review() -> anyhow::Result<Option<ReviewRequest>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.is_empty() {
        return Ok(None);
    }
    let mut request = ReviewRequest::default();
    let mut commit = None;
    let mut from = None;
    let mut to = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--repo" | "--base" | "--head" | "--commit" | "--from" | "--to" => {
                let flag = &args[i];
                i += 1;
                let value = args
                    .get(i)
                    .ok_or_else(|| anyhow::anyhow!("Missing value for {flag}"))?
                    .clone();
                match flag.as_str() {
                    "--repo" => request.repo = value,
                    "--base" => request.base = Some(value),
                    "--commit" => commit = Some(value),
                    "--from" => from = Some(value),
                    "--to" => to = Some(value),
                    _ => request.head = Some(value),
                }
            }
            "--working" => request.mode = Some("working".into()),
            other => anyhow::bail!(
                "Unknown option: {other}. Use --repo <repository> [--base main] [--head branch] [--working]."
            ),
        }
        i += 1;
    }
    anyhow::ensure!(
        commit.is_none() || (from.is_none() && to.is_none()),
        "Use --commit or --from/--to, not both."
    );
    anyhow::ensure!(
        from.is_some() == to.is_some(),
        "Use --from and --to together."
    );
    request.commit_range = commit
        .map(|sha: String| CommitRange {
            start: sha.clone(),
            end: sha,
        })
        .or_else(|| from.zip(to).map(|(start, end)| CommitRange { start, end }));
    anyhow::ensure!(
        request.commit_range.is_none() || request.mode.as_deref() != Some("working"),
        "Commit selections cannot include the working tree."
    );
    anyhow::ensure!(!request.repo.is_empty(), "Pass --repo <repository>.");
    Ok(Some(request))
}

fn main() -> anyhow::Result<()> {
    let initial = initial_review()?;
    let backend = backend::Backend::start();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            diff::init(cx);
            crate::ui::theme::init(cx);
            sift::init(cx);
            cx.on_action(|_: &Quit, cx| cx.quit());
            if let Ok(service) = &backend {
                let service = service.clone();
                cx.on_app_quit(move |_| {
                    service.close();
                    async {}
                })
                .detach();
            }
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Sift".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(12.), px(12.))),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1320.), px(860.)),
                    cx,
                ))),
                window_min_size: Some(size(px(940.), px(600.))),
                ..gpui_kit::component::TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| Sift::new(backend, initial, window, cx))
            })
            .expect("open Sift window");
            cx.activate(true);
        });
    Ok(())
}
