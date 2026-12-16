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
fn visible_file_skips_collapsed_files_and_clears_when_only_collapsed_are_visible(
    cx: &mut TestAppContext,
) {
    use std::{cell::RefCell, rc::Rc};

    cx.update(super::test_init);
    let files = [
        fixture::modified("first.txt", "a\n", "b\n"),
        fixture::modified("second.txt", "a\n", "b\n"),
        fixture::modified("third.txt", "a\n", "b\n"),
    ];
    let state = cx.new(|cx| DiffState::new(files, cx));
    let events = Rc::new(RefCell::new(Vec::new()));
    let _subscription = cx.update(|cx| {
        let events = events.clone();
        cx.subscribe(&state, move |_, event: &super::DiffEvent, _| {
            if let super::DiffEvent::VisibleFileChanged(path) = event {
                events.borrow_mut().push(path.clone());
            }
        })
    });
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("first.txt".into())
    );

    cx.update(|_, cx| state.update(cx, |s, cx| s.set_file_collapsed("first.txt", true, cx)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("second.txt".into())
    );

    cx.update(|_, cx| state.update(cx, |s, cx| s.set_file_collapsed("second.txt", true, cx)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("third.txt".into())
    );

    cx.update(|_, cx| state.update(cx, |s, cx| s.set_file_collapsed("third.txt", true, cx)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        None
    );

    cx.update(|_, cx| state.update(cx, |s, cx| s.set_file_collapsed("second.txt", false, cx)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("second.txt".into())
    );

    assert_eq!(
        events.borrow().as_slice(),
        [
            Some("first.txt".into()),
            Some("second.txt".into()),
            Some("third.txt".into()),
            None,
            Some("second.txt".into()),
        ]
    );
}

#[gpui::test]
fn visible_file_ignores_expanded_files_below_the_viewport(cx: &mut TestAppContext) {
    cx.update(super::test_init);
    let mut files: Vec<_> = (0..20)
        .map(|ix| fixture::modified(&format!("collapsed-{ix:02}.txt"), "a\n", "b\n"))
        .collect();
    files.push(fixture::modified("expanded.txt", "a\n", "b\n"));
    let state = cx.new(|cx| {
        let mut state = DiffState::new(files, cx);
        for ix in 0..20 {
            state.set_file_collapsed(&format!("collapsed-{ix:02}.txt"), true, cx);
        }
        state
    });
    let (_, cx) = cx.add_window_view({
        let state = state.clone();
        move |_, _| Host { state }
    });
    for _ in 0..3 {
        draw(cx);
    }
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        None,
        "expanded.txt is below the 200px viewport filled with collapsed headers"
    );

    cx.update(|_, cx| state.update(cx, |s, cx| s.scroll_to_file("expanded.txt", cx)));
    draw(cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).visible_file().cloned()),
        Some("expanded.txt".into())
    );
}
