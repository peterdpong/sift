use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, App, AvailableSpace, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, ListState, Pixels, Position, Style, Window, point,
    px, relative, size,
};

use super::state::DisplayRow;

type HeaderRenderer = Box<dyn Fn(usize, &mut Window, &mut App) -> AnyElement>;

pub(crate) struct StickyHeader {
    render: HeaderRenderer,
    header: Option<AnyElement>,
    list: ListState,
    rows: Rc<Vec<DisplayRow>>,
    header_rows: Rc<Vec<usize>>,
    /// Receives the laid-out header height so the caller knows how much of the
    /// viewport top the sticky overlay covers.
    reported_height: Rc<Cell<Pixels>>,
}

impl StickyHeader {
    pub(crate) fn new(
        render: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
        list: ListState,
        rows: Rc<Vec<DisplayRow>>,
        header_rows: Rc<Vec<usize>>,
        reported_height: Rc<Cell<Pixels>>,
    ) -> Self {
        Self {
            render: Box::new(render),
            header: None,
            list,
            rows,
            header_rows,
            reported_height,
        }
    }
}

impl IntoElement for StickyHeader {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

impl Element for StickyHeader {
    type RequestLayoutState = ();
    type PrepaintState = Option<ContentMask<Pixels>>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.inset.top = px(0.).into();
        style.inset.left = px(0.).into();
        style.size.width = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let top = self.list.logical_scroll_top();
        let Some(row) = self.rows.get(top.item_ix) else {
            self.header = None;
            self.reported_height.set(px(0.));
            return None;
        };
        if matches!(row, DisplayRow::File(_)) && top.offset_in_item == px(0.) {
            self.header = None;
            self.reported_height.set(px(0.));
            return None;
        }
        let file = row.file();
        let next = self.header_rows.get(file + 1).copied();
        let width = bounds.size.width;
        let header = self.header.insert((self.render)(file, window, cx));
        let height = header
            .layout_as_root(
                size(AvailableSpace::Definite(width), AvailableSpace::MinContent),
                window,
                cx,
            )
            .height;
        self.reported_height.set(height);

        let mut top = bounds.top();
        if let Some(next) = next.and_then(|ix| self.list.bounds_for_item(ix)) {
            top = top.min(next.top() - height);
        }

        let mask = ContentMask {
            bounds: Bounds::new(bounds.origin, size(width, height)),
        };
        window.with_content_mask(Some(mask.clone()), |window| {
            header.prepaint_at(point(bounds.left(), top), window, cx);
        });
        Some(mask)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        mask: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(header) = &mut self.header {
            window.with_content_mask(mask.take(), |window| header.paint(window, cx));
        }
    }
}
