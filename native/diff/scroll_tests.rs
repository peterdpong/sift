use gpui::{
    AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, ScrollDelta,
    ScrollEvent, Styled as _, TestAppContext, VisualTestContext, Window, div, point, px,
};

use super::{Diff, DiffState, document::fixture};
use gpui::{ListOffset, MouseButton, TouchPhase};
use gpui_kit::component::{Theme, scroll::ScrollbarMode};
use std::time::Duration;

/// Every line changed, so the unified patch is two rows per line.
const LINES: usize = 300;

struct Host {
    state: Entity<DiffState>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(400.))
            .h(px(200.))
            .child(Diff::new(&self.state).size_full())
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

fn long_patch(cx: &mut TestAppContext) -> (Entity<DiffState>, &mut VisualTestContext) {
    cx.update(super::test_init);
    let original = (0..LINES)
        .map(|ix| format!("old {ix}\n"))
        .collect::<String>();
    let modified = (0..LINES)
        .map(|ix| format!("new {ix}\n"))
        .collect::<String>();
    let state =
        cx.new(|cx| DiffState::new([fixture::modified("long.txt", &original, &modified)], cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    // The body records its size on the first paint and lays out again.
    for _ in 0..3 {
        draw(cx);
    }
    (state, cx)
}

#[gpui::test]
fn the_whole_patch_keeps_its_height_after_the_first_layout(cx: &mut TestAppContext) {
    let (state, cx) = long_patch(cx);
    let (max, viewport) = cx.update(|_, cx| {
        let list = state.read(cx).list();
        (
            list.max_offset_for_scrollbar().y,
            list.viewport_bounds().size.height,
        )
    });
    // Rows past the viewport have not been rendered; without their hinted
    // height the patch would read as barely taller than one screen.
    assert!(
        max > viewport * 10.,
        "max offset {max:?} for a {viewport:?} viewport"
    );
}

#[gpui::test]
fn the_wheel_scrolls_past_the_rows_rendered_so_far(cx: &mut TestAppContext) {
    let (state, cx) = long_patch(cx);
    for _ in 0..50 {
        cx.simulate_event(ScrollEvent {
            position: point(px(100.), px(120.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-40.))),
            ..Default::default()
        });
        draw(cx);
    }
    let top = cx.update(|_, cx| state.read(cx).list().logical_scroll_top().item_ix);
    // 2000 px of wheel travel crosses far more than the first screen of rows.
    assert!(top > 40, "scrolled to row {top}");
}

fn swipe(cx: &mut VisualTestContext, dy: f32, packets: usize) {
    let wheel = |cx: &mut VisualTestContext, dy: f32, touch_phase| {
        cx.simulate_event(ScrollEvent {
            position: point(px(100.), px(120.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
            touch_phase,
            ..Default::default()
        });
    };
    wheel(cx, 0., TouchPhase::Started);
    for _ in 0..packets {
        wheel(cx, dy, TouchPhase::Moved);
        frame(cx);
    }
    wheel(cx, 0., TouchPhase::Ended);
}

fn frame(cx: &mut VisualTestContext) {
    cx.executor().advance_clock(Duration::from_millis(16));
    draw(cx);
}

#[gpui::test]
fn a_flick_released_mid_patch_scrolls_without_dragging_the_viewport(cx: &mut TestAppContext) {
    let (state, cx) = long_patch(cx);
    let list = cx.update(|_, cx| state.read(cx).list().clone());
    let top = list.viewport_bounds().top();
    swipe(cx, -40., 30);
    for _ in 0..60 {
        frame(cx);
    }

    swipe(cx, -60., 5);
    for _ in 0..6 {
        frame(cx);
        assert_eq!(list.viewport_bounds().top(), top, "the viewport stays put");
    }

    // A swipe that starts straight away scrolls the patch.
    let before = list.scroll_px_offset_for_scrollbar().y;
    swipe(cx, -30., 5);
    assert_eq!(list.scroll_px_offset_for_scrollbar().y, before - px(150.));
    assert_eq!(list.viewport_bounds().top(), top);
}

struct StickyHost {
    state: Entity<DiffState>,
}

impl Render for StickyHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(400.))
            .h(px(200.))
            .child(Diff::new(&self.state).sticky_header(true).size_full())
    }
}

#[gpui::test]
fn the_current_file_header_sticks_until_the_next_one_pushes_it_out(cx: &mut TestAppContext) {
    cx.update(super::test_init);
    let lines = |prefix: &str| {
        (0..40)
            .map(|ix| format!("{prefix} {ix}\n"))
            .collect::<String>()
    };
    let files = [
        fixture::modified("first.txt", &lines("old"), &lines("new")),
        fixture::modified("second.txt", &lines("old"), &lines("new")),
    ];
    let state = cx.new(|cx| DiffState::new(files, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| StickyHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    assert!(
        cx.debug_bounds("sticky-file-header").is_none(),
        "the first header is already at the top"
    );

    let scroll_to = |cx: &mut VisualTestContext, item_ix| {
        cx.update(|_, cx| {
            state.read(cx).list().scroll_to(ListOffset {
                item_ix,
                offset_in_item: px(0.),
            })
        });
        draw(cx);
    };
    let (second, viewport) = cx.update(|_, cx| {
        let state = state.read(cx);
        (state.header_row(1).unwrap(), state.list().viewport_bounds())
    });

    scroll_to(cx, 10);
    let sticky = cx.debug_bounds("sticky-file-header").unwrap();
    assert_eq!(sticky.top(), viewport.top());

    scroll_to(cx, second);
    cx.update(|_, cx| state.read(cx).list().scroll_by(px(-10.)));
    draw(cx);
    let next = cx
        .update(|_, cx| state.read(cx).list().bounds_for_item(second))
        .unwrap();
    assert!(next.top() > viewport.top() + px(5.));
    let sticky = cx.debug_bounds("sticky-file-header").unwrap();
    assert!(
        (sticky.bottom() - next.top()).abs() < px(0.5),
        "pushed up by the next header: {sticky:?} above {next:?}"
    );

    scroll_to(cx, second + 5);
    let sticky = cx.debug_bounds("sticky-file-header").unwrap();
    assert_eq!(sticky.top(), viewport.top());
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("second.txt".into())
    );
}

#[gpui::test]
fn the_scrollbar_stays_at_the_visible_edge_of_a_wide_patch(cx: &mut TestAppContext) {
    cx.update(|cx| {
        super::test_init(cx);
        Theme::set_scrollbar_mode(ScrollbarMode::Always, cx);
    });
    let wide = "x".repeat(200);
    let original = (0..LINES)
        .map(|ix| format!("old {ix} {wide}\n"))
        .collect::<String>();
    let modified = (0..LINES)
        .map(|ix| format!("new {ix} {wide}\n"))
        .collect::<String>();
    let state =
        cx.new(|cx| DiffState::new([fixture::modified("wide.txt", &original, &modified)], cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    let list = cx.update(|_, cx| state.read(cx).list().clone());
    assert!(
        list.viewport_bounds().right() > px(400.),
        "the patch is wider than the diff"
    );

    let track = point(px(395.), px(150.));
    cx.simulate_mouse_move(track, None, Default::default());
    frame(cx);
    cx.simulate_mouse_down(track, MouseButton::Left, Default::default());
    cx.simulate_mouse_up(track, MouseButton::Left, Default::default());
    frame(cx);

    assert!(
        list.logical_scroll_top().item_ix > LINES,
        "clicking the track scrolled to row {}",
        list.logical_scroll_top().item_ix
    );
}

#[gpui::test]
fn stepping_to_a_search_match_centers_it(cx: &mut TestAppContext) {
    let (state, cx) = long_patch(cx);
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_search_query("new 150", cx);
            state.select_search_match(true, cx);
        })
    });
    for _ in 0..3 {
        draw(cx);
    }
    let (row, viewport, bounds) = cx.update(|_, cx| {
        let state = state.read(cx);
        let current = state.current_search_match().unwrap();
        let row = state.search().matches()[current].row;
        let list = state.list();
        (row, list.viewport_bounds(), list.bounds_for_item(row))
    });
    let bounds = bounds.unwrap_or_else(|| panic!("row {row} was not rendered"));
    let offset = (bounds.center().y - viewport.center().y).abs();
    assert!(
        offset <= bounds.size.height,
        "match is {offset:?} from the center"
    );
}

#[gpui::test]
fn the_visible_file_follows_a_centered_match_until_the_list_scrolls(cx: &mut TestAppContext) {
    cx.update(super::test_init);
    let lines = |prefix: &str| {
        (0..40)
            .map(|ix| format!("{prefix} {ix}\n"))
            .collect::<String>()
    };
    let files = [
        fixture::modified("first.txt", &lines("old"), &lines("new")),
        fixture::modified("second.txt", "old\n", "found\n"),
    ];
    let state = cx.new(|cx| DiffState::new(files, cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_search_query("found", cx);
            state.select_search_match(true, cx);
        })
    });
    for _ in 0..3 {
        draw(cx);
    }
    let (top_file, visible) = cx.update(|_, cx| {
        let state = state.read(cx);
        let top = state.list().logical_scroll_top().item_ix;
        let top_file = state.rows()[top].file();
        (top_file, state.visible_file().cloned())
    });
    assert_eq!(
        top_file, 0,
        "the match is centered below the end of first.txt"
    );
    assert_eq!(visible, Some("second.txt".into()));

    cx.update(|_, cx| state.read(cx).list().scroll_by(px(-1.)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("first.txt".into())
    );

    // Clearing the query releases the search focus even without scrolling.
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_search_query("", cx);
            state.set_search_query("found", cx);
            state.select_search_match(true, cx);
        })
    });
    for _ in 0..3 {
        draw(cx);
    }
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("second.txt".into())
    );
    cx.update(|_, cx| state.update(cx, |state, cx| state.set_search_query("", cx)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("first.txt".into())
    );

    // Jumping explicitly to first.txt clears search focus even if top does not change.
    cx.update(|_, cx| state.update(cx, |state, cx| state.scroll_to_file("first.txt", cx)));
    draw(cx);
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_search_query("found", cx);
            state.select_search_match(true, cx);
        })
    });
    for _ in 0..3 {
        draw(cx);
    }
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("second.txt".into())
    );
    cx.update(|_, cx| state.update(cx, |state, cx| state.scroll_to_file("first.txt", cx)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("first.txt".into())
    );
}

#[gpui::test]
fn initial_match_under_sticky_header_scrolls_clear(cx: &mut TestAppContext) {
    cx.update(super::test_init);
    let original = (0..LINES)
        .map(|ix| format!("old {ix}\n"))
        .collect::<String>();
    let modified = (0..LINES)
        .map(|ix| format!("new {ix}\n"))
        .collect::<String>();
    let state =
        cx.new(|cx| DiffState::new([fixture::modified("long.txt", &original, &modified)], cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| StickyHost { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    let target_row = cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_search_query("new 60", cx);
            let row = state.search().matches()[0].row;
            state.set_search_query("", cx);
            row
        })
    });
    cx.update(|_, cx| {
        state.read(cx).list().scroll_to(ListOffset {
            item_ix: target_row,
            offset_in_item: px(0.),
        });
    });
    for _ in 0..3 {
        draw(cx);
    }
    let sticky = cx
        .debug_bounds("sticky-file-header")
        .expect("sticky header is active");
    cx.update(|_, cx| state.update(cx, |state, cx| state.set_search_query("new 60", cx)));
    for _ in 0..3 {
        draw(cx);
    }
    let bounds = cx.update(|_, cx| {
        let state = state.read(cx);
        state.list().bounds_for_item(target_row).unwrap()
    });
    assert!(
        bounds.top() >= sticky.bottom(),
        "match at {:?} should be below sticky header bottom {:?}",
        bounds.top(),
        sticky.bottom()
    );
}

#[gpui::test]
fn loading_a_file_above_the_viewport_keeps_the_reading_position(cx: &mut TestAppContext) {
    use super::{DiffFile, DiffLinePosition, DiffLineRange, DiffSide};
    let (state, cx) = long_patch(cx);
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            let long = state.files()[0].clone();
            state.set_files([DiffFile::placeholder("large.txt", "Loading…"), long], cx);
            state.scroll_to_line(
                DiffLinePosition::new("long.txt", DiffSide::Modified, 200),
                cx,
            );
            state.set_selected_lines(
                Some(DiffLineRange::new("long.txt", DiffSide::Modified, 200, 201)),
                cx,
            );
        })
    });
    draw(cx);
    cx.update(|_, cx| {
        let list = state.read(cx).list();
        list.scroll_to(gpui::ListOffset {
            offset_in_item: px(7.),
            ..list.logical_scroll_top()
        });
    });
    draw(cx);
    let before = cx.update(|_, cx| state.read(cx).scroll_position().unwrap());
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            let old = "before\n".repeat(100);
            let new = "after\n".repeat(100);
            assert!(state.replace_file(fixture::modified("large.txt", &old, &new), cx));
        })
    });
    draw(cx);
    cx.update(|_, cx| {
        let state = state.read(cx);
        let after = state.scroll_position().unwrap();
        assert_eq!(after, before);
        assert_eq!(state.selected_lines().unwrap().start(), 200);
    });
}

#[gpui::test]
fn sticky_scrolling_reuses_cached_list_rows_and_keeps_selection_aligned(cx: &mut TestAppContext) {
    cx.update(super::test_init);
    let original = (0..LINES)
        .map(|ix| format!("old_token_{ix}\n"))
        .collect::<String>();
    let modified = (0..LINES)
        .map(|ix| format!("new_token_{ix}\n"))
        .collect::<String>();
    let state =
        cx.new(|cx| DiffState::new([fixture::modified("long.txt", &original, &modified)], cx));
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |window, cx| {
            let host = cx.new(|_| StickyHost { state });
            gpui_kit::component::Root::new(host, window, cx)
        }
    });
    for _ in 0..3 {
        draw(cx);
    }

    // Scroll several frames so gpui-fast promotes the list's scroll layer and
    // fills its overscan, even with the sticky header and scrollbars active.
    let wheel = |cx: &mut VisualTestContext, dy: f32| -> usize {
        super::take_rendered_rows();
        cx.update(|window, cx| {
            window.dispatch_event(
                gpui::PlatformInput::Scroll(ScrollEvent {
                    position: point(px(100.), px(120.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                }),
                cx,
            );
            _ = window.draw(cx);
        });
        super::take_rendered_rows()
    };
    for _ in 0..6 {
        wheel(cx, -10.);
    }

    // Small scrolls inside the overscan should composite cached rows without
    // re-rendering the viewport.
    let rendered = wheel(cx, -5.);
    assert!(
        rendered <= 1,
        "expected cached scroll layer to composite without re-rendering visible rows, got {rendered}"
    );
    let rendered = wheel(cx, -3.);
    assert!(
        rendered <= 1,
        "expected varied scroll step to stay on cached scroll layer, got {rendered}"
    );

    // Sticky header still tracks the scrolled file.
    assert!(
        cx.debug_bounds("sticky-file-header").is_some(),
        "sticky header stays visible while compositing"
    );

    // Selection geometry stays aligned with shifted cached rows after scroll.
    let (start, end, expected_line) = cx.update(|_, cx| {
        let state = state.read(cx);
        let top = state.list().logical_scroll_top().item_ix + 3;
        let bounds = state.list().bounds_for_item(top).expect("visible row");
        let y = bounds.center().y;
        let expected = match state.rows()[top] {
            super::state::DisplayRow::Code {
                file,
                original,
                modified,
                ..
            } => {
                let (side, ix) = match (original, modified) {
                    (_, Some(ix)) => (super::DiffSide::Modified, ix),
                    (Some(ix), None) => (super::DiffSide::Original, ix),
                    (None, None) => unreachable!(),
                };
                state.files()[file].lines(side)[ix].text().to_string()
            }
            ref other => panic!("expected code row, got {other:?}"),
        };
        (
            point(bounds.left() + px(120.), y),
            point(bounds.left() + px(220.), y),
            expected,
        )
    });
    cx.run_until_parked();
    cx.simulate_mouse_down(start, MouseButton::Left, Default::default());
    cx.simulate_mouse_move(end, Some(MouseButton::Left), Default::default());
    cx.simulate_mouse_up(end, MouseButton::Left, Default::default());
    draw(cx);
    let selected = cx.update(|_, cx| state.read(cx).selected_text(cx));
    assert!(
        !selected.is_empty() && expected_line.contains(&selected),
        "expected drag on cached scrolled row to select part of {expected_line:?}, got {selected:?}"
    );
    // Gutter drag line selection on the cached row also resolves line 5 ("old_token_4").
    let line_hit = cx.update(|_, cx| {
        state.read(cx).geometry().borrow().line_at(
            start,
            &super::DiffLinePosition::new("long.txt", super::DiffSide::Original, 1),
            super::DiffMode::Unified,
        )
    });
    assert_eq!(
        line_hit,
        Some(super::DiffLinePosition::new(
            "long.txt",
            super::DiffSide::Original,
            5,
        ))
    );
}
