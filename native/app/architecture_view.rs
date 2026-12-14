use super::controls::*;
use super::intent_view::attached_provider;
use super::popover::popover_surface;
use super::*;
use crate::model::{ArchitectureDiagram, ArchitectureEdge, ArchitectureNode};
use crate::theme::*;
use gpui_kit::{assets::IconName, component::Icon};
use std::collections::HashMap;

pub(super) struct ArchitectureViewState {
    pub(super) diagram: Option<ArchitectureDiagram>,
    pub(super) cache_checked: bool,
    pub(super) loading: bool,
    pub(super) error: Option<String>,
    pub(super) selected_node: Option<String>,
    pub(super) zoom: f32,
}

impl Default for ArchitectureViewState {
    fn default() -> Self {
        Self {
            diagram: None,
            cache_checked: false,
            loading: false,
            error: None,
            selected_node: None,
            zoom: 1.0,
        }
    }
}

impl ArchitectureViewState {
    pub(super) fn reset(&mut self) {
        self.diagram = None;
        self.cache_checked = false;
        self.loading = false;
        self.error = None;
        self.selected_node = None;
    }
}

#[derive(Clone, Debug)]
struct LayoutColumn {
    label: String,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[derive(Clone, Debug)]
struct LayoutNode {
    node: ArchitectureNode,
    column_index: usize,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

#[derive(Clone, Debug)]
struct LayoutEdge {
    edge: ArchitectureEdge,
    start: (f32, f32),
    ctrl_a: (f32, f32),
    ctrl_b: (f32, f32),
    end: (f32, f32),
    midpoint: (f32, f32),
}

#[derive(Clone, Debug)]
struct DiagramLayout {
    width: f32,
    height: f32,
    columns: Vec<LayoutColumn>,
    nodes: Vec<LayoutNode>,
    edges: Vec<LayoutEdge>,
}

const CANVAS_PAD: f32 = 24.;
const COLUMN_WIDTH: f32 = 236.;
const COLUMN_GAP: f32 = 84.;
const COLUMN_PAD_X: f32 = 12.;
const COLUMN_HEADER_H: f32 = 34.;
const NODE_HEIGHT: f32 = 88.;
const NODE_GAP_Y: f32 = 16.;

impl DiagramLayout {
    fn compute(diagram: &ArchitectureDiagram, zoom: f32) -> Self {
        let z = zoom.clamp(0.7, 1.4);
        let pad = CANVAS_PAD * z;
        let col_w = COLUMN_WIDTH * z;
        let col_gap = COLUMN_GAP * z;
        let col_pad_x = COLUMN_PAD_X * z;
        let col_header_h = COLUMN_HEADER_H * z;
        let node_w = col_w - col_pad_x * 2.;
        let node_h = NODE_HEIGHT * z;
        let node_gap_y = NODE_GAP_Y * z;

        let mut layer_nodes: HashMap<&str, Vec<&ArchitectureNode>> = HashMap::new();
        for node in &diagram.nodes {
            layer_nodes.entry(node.layer.as_str()).or_default().push(node);
        }

        let mut max_rows = 1usize;
        for layer in &diagram.layers {
            if let Some(list) = layer_nodes.get(layer.id.as_str()) {
                max_rows = max_rows.max(list.len());
            }
        }

        let col_h = col_header_h
            + (max_rows as f32) * node_h
            + (max_rows.saturating_sub(1) as f32) * node_gap_y
            + col_pad_x * 1.5;

        let mut columns = Vec::with_capacity(diagram.layers.len());
        let mut nodes = Vec::with_capacity(diagram.nodes.len());
        let mut node_lookup: HashMap<String, usize> = HashMap::new();

        for (col_idx, layer) in diagram.layers.iter().enumerate() {
            let col_x = pad + (col_idx as f32) * (col_w + col_gap);
            let col_y = pad;
            columns.push(LayoutColumn {
                label: layer.label.clone(),
                x: col_x,
                y: col_y,
                width: col_w,
                height: col_h,
            });

            if let Some(list) = layer_nodes.get(layer.id.as_str()) {
                for (row_idx, node) in list.iter().enumerate() {
                    let nx = col_x + col_pad_x;
                    let ny = col_y + col_header_h + (row_idx as f32) * (node_h + node_gap_y);
                    node_lookup.insert(node.id.clone(), nodes.len());
                    nodes.push(LayoutNode {
                        node: (*node).clone(),
                        column_index: col_idx,
                        x: nx,
                        y: ny,
                        width: node_w,
                        height: node_h,
                    });
                }
            }
        }

        let mut edges = Vec::new();
        for edge in &diagram.edges {
            let (Some(&fi), Some(&ti)) = (node_lookup.get(&edge.from), node_lookup.get(&edge.to))
            else {
                continue;
            };
            let from = &nodes[fi];
            let to = &nodes[ti];
            let (start, ctrl_a, ctrl_b, end) = if from.column_index < to.column_index {
                let s = (from.x + from.width, from.y + from.height / 2.);
                let e = (to.x, to.y + to.height / 2.);
                let dx = ((e.0 - s.0).abs() * 0.48).max(34. * z);
                (s, (s.0 + dx, s.1), (e.0 - dx, e.1), e)
            } else if from.column_index > to.column_index {
                let s = (from.x, from.y + from.height / 2.);
                let e = (to.x + to.width, to.y + to.height / 2.);
                let dx = ((s.0 - e.0).abs() * 0.48).max(34. * z);
                (s, (s.0 - dx, s.1), (e.0 + dx, e.1), e)
            } else {
                // Same-layer edge curves cleanly along the right edge of the column.
                let s = (from.x + from.width, from.y + from.height * 0.55);
                let e = (to.x + to.width, to.y + to.height * 0.45);
                let bulge = 34. * z;
                (s, (s.0 + bulge, s.1), (e.0 + bulge, e.1), e)
            };

            // Cubic Bézier midpoint at t = 0.5.
            let mx = 0.125 * start.0 + 0.375 * ctrl_a.0 + 0.375 * ctrl_b.0 + 0.125 * end.0;
            let my = 0.125 * start.1 + 0.375 * ctrl_a.1 + 0.375 * ctrl_b.1 + 0.125 * end.1;

            edges.push(LayoutEdge {
                edge: edge.clone(),
                start,
                ctrl_a,
                ctrl_b,
                end,
                midpoint: (mx, my),
            });
        }

        let col_count = columns.len().max(1);
        let width = pad * 2. + (col_count as f32) * col_w + ((col_count - 1) as f32) * col_gap;
        let height = pad * 2. + col_h;

        Self {
            width,
            height,
            columns,
            nodes,
            edges,
        }
    }
}

fn kind_color(kind: &str) -> u32 {
    let p = palette();
    match kind {
        "added" => p.success,
        "removed" => p.danger,
        "modified" => p.blue,
        _ => p.muted,
    }
}

fn kind_label(kind: &str) -> &'static str {
    match kind {
        "added" => "Added",
        "removed" => "Removed",
        "modified" => "Modified",
        _ => "Context",
    }
}

fn change_badge(kind: &str) -> Div {
    let color = kind_color(kind);
    div()
        .px(px(6.))
        .py(px(1.))
        .rounded_full()
        .border_1()
        .border_color(rgb(palette().border))
        .bg(rgb(palette().subpanel))
        .text_size(px(10.))
        .line_height(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(color))
        .child(kind_label(kind))
}

fn legend_dot(label: &'static str, kind: &str) -> Div {
    row()
        .gap(px(5.))
        .text_size(px(11.))
        .text_color(rgb(palette().muted))
        .child(div().size(px(7.)).rounded_full().bg(rgb(kind_color(kind))))
        .child(label)
}

impl Sift {
    pub(super) fn toggle_architecture_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.review.is_none() {
            return;
        }
        if self.view_mode == ReviewViewMode::Architecture {
            self.view_mode = if self.review_depth.is_intent_mode() {
                ReviewViewMode::Intent
            } else {
                ReviewViewMode::FullDiff
            };
            cx.notify();
            return;
        }

        self.view_mode = ReviewViewMode::Architecture;
        if !self.providers_loaded && !self.providers_loading {
            self.load_providers(window, cx);
        }
        // Only check disk cache automatically; never run an AI agent prompt without confirmation.
        if self.architecture_state.diagram.is_none()
            && !self.architecture_state.cache_checked
            && !self.architecture_state.loading
        {
            self.load_review_architecture("cache", false, window, cx);
        }
        cx.notify();
    }

    pub(super) fn load_review_architecture(
        &mut self,
        mode: &'static str,
        refresh: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = &self.review else {
            return;
        };
        self.architecture_epoch += 1;
        let epoch = self.architecture_epoch;
        self.architecture_state.loading = true;
        self.architecture_state.error = None;
        let params = json!({
            "review": review.request,
            "mode": mode,
            "refresh": refresh,
        });
        self.rpc(
            "reviewArchitecture",
            params,
            window,
            cx,
            move |this, result, _, _| {
                if this.architecture_epoch != epoch {
                    return;
                }
                this.architecture_state.loading = false;
                this.architecture_state.cache_checked = true;
                match result.and_then(decode::<Option<ArchitectureDiagram>>) {
                    Ok(diagram) => {
                        this.architecture_state.diagram = diagram;
                        this.architecture_state.error = None;
                    }
                    Err(error) => {
                        this.architecture_state.error = Some(error);
                    }
                }
            },
        );
        cx.notify();
    }

    fn render_architecture_prompt(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette();
        let attached = attached_provider(&self.providers);
        let (status_label, dot_color, hint) = if self.providers_loading && !self.providers_loaded {
            ("Checking local agents…".to_owned(), p.muted, None)
        } else if let Some(provider) = attached {
            (format!("{} ready", provider.label), p.success, None)
        } else {
            let hint = self
                .providers
                .first()
                .map(|item| item.install_hint.clone());
            ("No local agent".to_owned(), p.warning, hint)
        };

        let run_label = attached
            .map(|provider| format!("Run with {}", provider.label))
            .unwrap_or_else(|| "Run with agent".into());

        div()
            .id("architecture-prompt")
            .debug_selector(|| "architecture-prompt".into())
            .flex_1()
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.))
            .bg(rgb(p.bg))
            .child(
                popover_surface()
                    .w(px(340.))
                    .p(px(POPOVER_PADDING))
                    .gap(px(10.))
                    .child(
                        row()
                            .justify_between()
                            .child(
                                row()
                                    .gap(px(6.))
                                    .child(div().size(px(7.)).rounded_full().bg(rgb(dot_color)))
                                    .child(
                                        div()
                                            .text_size(px(12.))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(rgb(p.text))
                                            .child(status_label),
                                    ),
                            )
                            .child(
                                icon_button(
                                    "arch-recheck-providers",
                                    "Recheck local agents",
                                    IconName::RefreshCw,
                                )
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.load_providers(window, cx);
                                })),
                            ),
                    )
                    .when_some(hint, |d, hint| {
                        d.child(
                            div()
                                .text_size(px(11.))
                                .text_color(rgb(p.muted))
                                .child(hint),
                        )
                    })
                    .when_some(self.architecture_state.error.clone(), |d, err| {
                        d.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(p.danger))
                                .child(err),
                        )
                    })
                    .child(
                        row()
                            .gap(px(UI_SPACING))
                            .child(
                                pill_button("architecture-run-agent", run_label, None)
                                    .debug_selector(|| "architecture-run-agent".into())
                                    .when(attached.is_some(), selected_surface)
                                    .disabled(attached.is_none() || self.architecture_state.loading)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load_review_architecture("agent", true, window, cx);
                                    })),
                            )
                            .child(
                                pill_button("architecture-run-heuristic", "Preview", None)
                                    .debug_selector(|| "architecture-run-heuristic".into())
                                    .disabled(self.architecture_state.loading)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.load_review_architecture(
                                            "heuristic",
                                            false,
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_node_inspector(
        &self,
        diagram: &ArchitectureDiagram,
        node_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let node = diagram.nodes.iter().find(|n| n.id == node_id)?;
        let p = palette();
        let node_labels: HashMap<&str, &str> = diagram
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), n.label.as_str()))
            .collect();

        let incoming: Vec<&ArchitectureEdge> = diagram
            .edges
            .iter()
            .filter(|e| e.to == node.id)
            .collect();
        let outgoing: Vec<&ArchitectureEdge> = diagram
            .edges
            .iter()
            .filter(|e| e.from == node.id)
            .collect();

        let mut files_list = column().gap(px(4.));
        for file in &node.files {
            let jump_path = file.clone();
            let id = SharedString::from(format!("arch-file-{file}"));
            let selector = format!("arch-inspector-file-{file}");
            files_list = files_list.child(
                div()
                    .id(id)
                    .debug_selector(move || selector.clone())
                    .cursor_pointer()
                    .px(px(8.))
                    .py(px(5.))
                    .rounded(px(CONTROL_RADIUS))
                    .bg(rgb(p.surface))
                    .border_1()
                    .border_color(rgb(p.border))
                    .hover(|d| d.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_file_in_full_diff(jump_path.clone(), window, cx);
                    }))
                    .child(
                        row()
                            .justify_between()
                            .gap(px(6.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family("Menlo")
                                    .text_size(px(11.))
                                    .text_color(rgb(p.text))
                                    .child(file.clone()),
                            )
                            .child(
                                Icon::new(IconName::ArrowRight)
                                    .size(px(11.))
                                    .flex_shrink_0()
                                    .text_color(rgb(p.muted)),
                            ),
                    ),
            );
        }

        let mut relations = column().gap(px(4.));
        for edge in incoming {
            let target_id = edge.from.clone();
            let from_name = node_labels
                .get(edge.from.as_str())
                .copied()
                .unwrap_or(&edge.from)
                .to_owned();
            relations = relations.child(
                div()
                    .id(SharedString::from(format!("rel-in-{}", edge.id)))
                    .cursor_pointer()
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .hover(|d| d.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.architecture_state.selected_node = Some(target_id.clone());
                        cx.notify();
                    }))
                    .child(
                        row()
                            .gap(px(6.))
                            .text_size(px(11.))
                            .child(div().text_color(rgb(kind_color(&edge.kind))).child("←"))
                            .child(div().text_color(rgb(p.text)).child(from_name))
                            .when(!edge.label.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_color(rgb(p.muted))
                                        .truncate()
                                        .child(edge.label.clone()),
                                )
                            }),
                    ),
            );
        }
        for edge in outgoing {
            let target_id = edge.to.clone();
            let to_name = node_labels
                .get(edge.to.as_str())
                .copied()
                .unwrap_or(&edge.to)
                .to_owned();
            relations = relations.child(
                div()
                    .id(SharedString::from(format!("rel-out-{}", edge.id)))
                    .cursor_pointer()
                    .px(px(6.))
                    .py(px(4.))
                    .rounded(px(4.))
                    .hover(|d| d.bg(rgb(p.hover)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.architecture_state.selected_node = Some(target_id.clone());
                        cx.notify();
                    }))
                    .child(
                        row()
                            .gap(px(6.))
                            .text_size(px(11.))
                            .child(div().text_color(rgb(kind_color(&edge.kind))).child("→"))
                            .child(div().text_color(rgb(p.text)).child(to_name))
                            .when(!edge.label.is_empty(), |d| {
                                d.child(
                                    div()
                                        .text_color(rgb(p.muted))
                                        .truncate()
                                        .child(edge.label.clone()),
                                )
                            }),
                    ),
            );
        }

        Some(
            column()
                .id("architecture-inspector")
                .debug_selector(|| "architecture-inspector".into())
                .w(px(280.))
                .flex_shrink_0()
                .h_full()
                .overflow_y_scroll()
                .p(px(12.))
                .gap(px(12.))
                .bg(rgb(p.panel))
                .border_l_1()
                .border_color(rgb(p.border))
                .child(
                    row()
                        .justify_between()
                        .child(
                            row()
                                .gap(px(6.))
                                .min_w_0()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_size(px(13.))
                                        .text_color(rgb(p.text))
                                        .truncate()
                                        .child(node.label.clone()),
                                )
                                .child(change_badge(&node.kind)),
                        )
                        .child(
                            icon_button("close-arch-inspector", "Close inspector", IconName::Close)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.architecture_state.selected_node = None;
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(17.))
                        .text_color(rgb(p.muted))
                        .child(node.summary.clone()),
                )
                .child(
                    row()
                        .gap(px(8.))
                        .text_size(px(11.))
                        .child(
                            div()
                                .text_color(rgb(p.muted))
                                .child(format!("{} files", node.files.len())),
                        )
                        .child(
                            div()
                                .text_color(rgb(p.success))
                                .child(format!("+{}", node.added)),
                        )
                        .child(
                            div()
                                .text_color(rgb(p.danger))
                                .child(format!("−{}", node.removed)),
                        ),
                )
                .child(
                    column()
                        .gap(px(6.))
                        .child(
                            div()
                                .text_size(px(11.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(p.muted))
                                .child("Connections"),
                        )
                        .child(relations),
                )
                .when(!node.files.is_empty(), |d| {
                    d.child(
                        column()
                            .gap(px(6.))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(p.muted))
                                    .child("Files in component"),
                            )
                            .child(files_list),
                    )
                })
                .into_any_element(),
        )
    }

    pub(super) fn architecture_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette();

        if self.architecture_state.loading && self.architecture_state.diagram.is_none() {
            return div()
                .flex_1()
                .h_full()
                .child(empty_state(loading_spinner()))
                .into_any_element();
        }

        let Some(diagram) = &self.architecture_state.diagram else {
            return self.render_architecture_prompt(cx);
        };

        let zoom = self.architecture_state.zoom;
        let layout = DiagramLayout::compute(diagram, zoom);
        let selected_node = self.architecture_state.selected_node.clone();
        let attached = attached_provider(&self.providers).is_some();

        // Paint crisp cubic Bézier edges + filled vector arrowheads on a native GPUI canvas.
        let canvas_edges = layout.edges.clone();
        let canvas_selected = selected_node.clone();
        let edge_canvas = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let origin = bounds.origin;
                for item in &canvas_edges {
                    let connected = canvas_selected.as_deref().is_none_or(|sel| {
                        item.edge.from == sel || item.edge.to == sel
                    });
                    let base_hex = kind_color(&item.edge.kind);
                    let mut color: Hsla = rgb(base_hex).into();
                    if !connected {
                        color.a *= 0.22;
                    }
                    let stroke_w = if connected && canvas_selected.is_some() {
                        2.25
                    } else {
                        1.6
                    };

                    let start = origin + point(px(item.start.0), px(item.start.1));
                    let ctrl_a = origin + point(px(item.ctrl_a.0), px(item.ctrl_a.1));
                    let ctrl_b = origin + point(px(item.ctrl_b.0), px(item.ctrl_b.1));
                    let end = origin + point(px(item.end.0), px(item.end.1));

                    let mut stroke = PathBuilder::stroke(px(stroke_w));
                    if item.edge.kind == "removed" {
                        stroke = stroke.dash_array(&[px(5.), px(4.)]);
                    }
                    stroke.move_to(start);
                    stroke.cubic_bezier_to(end, ctrl_a, ctrl_b);
                    if let Ok(path) = stroke.build() {
                        window.paint_path(path, color);
                    }

                    // Arrowhead oriented along the final tangent (ctrl_b -> end).
                    let dx = item.end.0 - item.ctrl_b.0;
                    let dy = item.end.1 - item.ctrl_b.1;
                    let len = (dx * dx + dy * dy).sqrt().max(1e-3);
                    let ux = dx / len;
                    let uy = dy / len;
                    let head_len = 7.5;
                    let head_w = 4.2;
                    let left = origin
                        + point(
                            px(item.end.0 - ux * head_len - uy * head_w),
                            px(item.end.1 - uy * head_len + ux * head_w),
                        );
                    let right = origin
                        + point(
                            px(item.end.0 - ux * head_len + uy * head_w),
                            px(item.end.1 - uy * head_len - ux * head_w),
                        );

                    let mut arrow = PathBuilder::fill();
                    arrow.move_to(end);
                    arrow.line_to(left);
                    arrow.line_to(right);
                    arrow.close();
                    if let Ok(path) = arrow.build() {
                        window.paint_path(path, color);
                    }
                }
            },
        )
        .absolute()
        .inset_0();

        let mut graph_stage = div()
            .id("architecture-canvas")
            .debug_selector(|| "architecture-canvas".into())
            .relative()
            .w(px(layout.width))
            .h(px(layout.height))
            .flex_shrink_0();

        // Layer swimlane columns.
        for col in &layout.columns {
            graph_stage = graph_stage.child(
                div()
                    .absolute()
                    .left(px(col.x))
                    .top(px(col.y))
                    .w(px(col.width))
                    .h(px(col.height))
                    .rounded(px(CONTROL_RADIUS + 2.))
                    .bg(rgb(p.subpanel))
                    .border_1()
                    .border_color(rgb(p.border))
                    .px(px(10.))
                    .pt(px(8.))
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(p.muted))
                            .truncate()
                            .child(col.label.clone()),
                    ),
            );
        }

        // Vector edges layer.
        graph_stage = graph_stage.child(edge_canvas);

        // Edge midpoint pills.
        for item in &layout.edges {
            if item.edge.label.is_empty() {
                continue;
            }
            let connected = selected_node.as_deref().is_none_or(|sel| {
                item.edge.from == sel || item.edge.to == sel
            });
            graph_stage = graph_stage.child(
                div()
                    .absolute()
                    .left(px((item.midpoint.0 - 44.).max(4.)))
                    .top(px((item.midpoint.1 - 10.).max(4.)))
                    .max_w(px(110.))
                    .px(px(5.))
                    .py(px(1.))
                    .rounded_full()
                    .bg(rgb(p.bg))
                    .border_1()
                    .border_color(rgb(p.border))
                    .text_size(px(10.))
                    .line_height(px(13.))
                    .text_color(rgb(kind_color(&item.edge.kind)))
                    .when(!connected, |d| d.opacity(0.25))
                    .truncate()
                    .child(item.edge.label.clone()),
            );
        }

        // Interactive component nodes.
        for item in &layout.nodes {
            let node = &item.node;
            let is_selected = selected_node.as_deref() == Some(node.id.as_str());
            let accent = kind_color(&node.kind);
            let select_id = node.id.clone();
            let selector = format!("arch-node-{}", node.id);

            graph_stage = graph_stage.child(
                div()
                    .id(SharedString::from(format!("arch-node-{}", node.id)))
                    .debug_selector(move || selector.clone())
                    .absolute()
                    .left(px(item.x))
                    .top(px(item.y))
                    .w(px(item.width))
                    .h(px(item.height))
                    .cursor_pointer()
                    .rounded(px(CONTROL_RADIUS))
                    .bg(rgb(if is_selected { p.selected } else { p.surface }))
                    .border_1()
                    .border_color(rgb(if is_selected { accent } else { p.control_border }))
                    .shadow_sm()
                    .overflow_hidden()
                    .flex()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.architecture_state.selected_node.as_deref()
                            == Some(select_id.as_str())
                        {
                            this.architecture_state.selected_node = None;
                        } else {
                            this.architecture_state.selected_node = Some(select_id.clone());
                        }
                        cx.notify();
                    }))
                    .child(div().w(px(3.)).h_full().flex_shrink_0().bg(rgb(accent)))
                    .child(
                        column()
                            .flex_1()
                            .min_w_0()
                            .p(px(8.))
                            .gap(px(4.))
                            .child(
                                row()
                                    .justify_between()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_size(px(12.))
                                            .text_color(rgb(p.text))
                                            .child(node.label.clone()),
                                    )
                                    .child(change_badge(&node.kind)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .text_size(px(11.))
                                    .line_height(px(14.))
                                    .text_color(rgb(p.muted))
                                    .child(node.summary.clone()),
                            )
                            .child(
                                row()
                                    .justify_between()
                                    .text_size(px(10.))
                                    .child(
                                        div()
                                            .text_color(rgb(p.muted))
                                            .child(format!(
                                                "{} {}",
                                                node.files.len(),
                                                if node.files.len() == 1 {
                                                    "file"
                                                } else {
                                                    "files"
                                                }
                                            )),
                                    )
                                    .child(
                                        row()
                                            .gap(px(4.))
                                            .child(
                                                div()
                                                    .text_color(rgb(p.success))
                                                    .child(format!("+{}", node.added)),
                                            )
                                            .child(
                                                div()
                                                    .text_color(rgb(p.danger))
                                                    .child(format!("−{}", node.removed)),
                                            ),
                                    ),
                            ),
                    ),
            );
        }

        let inspector = selected_node
            .as_deref()
            .and_then(|id| self.render_node_inspector(diagram, id, cx));

        column()
            .id("architecture-view")
            .debug_selector(|| "architecture-view".into())
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(rgb(p.bg))
            .child(
                file_header_row()
                    .px(px(12.))
                    .justify_between()
                    .gap(px(10.))
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .gap(px(8.))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_size(px(12.))
                                    .text_color(rgb(p.text))
                                    .truncate()
                                    .child(diagram.title.clone()),
                            )
                            .when(!diagram.summary.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(px(12.))
                                        .text_color(rgb(p.muted))
                                        .truncate()
                                        .child(diagram.summary.clone()),
                                )
                            }),
                    )
                    .child(
                        row()
                            .flex_shrink_0()
                            .gap(px(10.))
                            .child(legend_dot("Added", "added"))
                            .child(legend_dot("Modified", "modified"))
                            .child(legend_dot("Removed", "removed"))
                            .child(
                                row()
                                    .gap(px(4.))
                                    .child(
                                        pill_button("arch-zoom-out", "−", None)
                                            .h(px(22.))
                                            .px(px(8.))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.architecture_state.zoom =
                                                    (this.architecture_state.zoom - 0.15).max(0.7);
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        pill_button(
                                            "arch-zoom-reset",
                                            format!("{}%", (zoom * 100.0).round() as usize),
                                            None,
                                        )
                                        .h(px(22.))
                                        .px(px(8.))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.architecture_state.zoom = 1.0;
                                            cx.notify();
                                        })),
                                    )
                                    .child(
                                        pill_button("arch-zoom-in", "+", None)
                                            .h(px(22.))
                                            .px(px(8.))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.architecture_state.zoom =
                                                    (this.architecture_state.zoom + 0.15).min(1.4);
                                                cx.notify();
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(p.muted))
                                    .child(diagram.source_badge()),
                            )
                            .child(
                                icon_pill_button(
                                    "arch-refresh-ai",
                                    "Re-run with agent",
                                    IconName::RefreshCw,
                                )
                                .disabled(!attached || self.architecture_state.loading)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.load_review_architecture("agent", true, window, cx);
                                })),
                            ),
                    ),
            )
            .child(
                row()
                    .items_start()
                    .gap_0()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("architecture-scroll")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_scroll()
                            .child(graph_stage),
                    )
                    .children(inspector),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::DiagramLayout;
    use crate::model::{
        ArchitectureDiagram, ArchitectureEdge, ArchitectureLayer, ArchitectureNode,
    };

    #[test]
    fn layered_layout_places_nodes_without_overlap_and_scales_with_zoom() {
        let diagram = ArchitectureDiagram {
            version: 1,
            digest: "d".into(),
            generated_at: "".into(),
            source: "agent".into(),
            provider: Some("codex".into()),
            provider_label: Some("Codex".into()),
            note: None,
            title: "Arch".into(),
            summary: "Summary".into(),
            layers: vec![
                ArchitectureLayer {
                    id: "ui".into(),
                    label: "UI".into(),
                },
                ArchitectureLayer {
                    id: "core".into(),
                    label: "Core".into(),
                },
            ],
            nodes: vec![
                ArchitectureNode {
                    id: "n1".into(),
                    label: "View".into(),
                    layer: "ui".into(),
                    kind: "modified".into(),
                    summary: "UI".into(),
                    files: vec!["a.rs".into()],
                    added: 5,
                    removed: 1,
                },
                ArchitectureNode {
                    id: "n2".into(),
                    label: "Header".into(),
                    layer: "ui".into(),
                    kind: "added".into(),
                    summary: "Header".into(),
                    files: vec!["b.rs".into()],
                    added: 3,
                    removed: 0,
                },
                ArchitectureNode {
                    id: "n3".into(),
                    label: "Host".into(),
                    layer: "core".into(),
                    kind: "modified".into(),
                    summary: "Host".into(),
                    files: vec!["c.ts".into()],
                    added: 4,
                    removed: 2,
                },
            ],
            edges: vec![ArchitectureEdge {
                id: "e1".into(),
                from: "n1".into(),
                to: "n3".into(),
                label: "RPC".into(),
                kind: "added".into(),
            }],
        };

        let layout = DiagramLayout::compute(&diagram, 1.0);
        assert_eq!(layout.columns.len(), 2);
        assert_eq!(layout.nodes.len(), 3);
        assert_eq!(layout.edges.len(), 1);
        // Same-column nodes must not vertically overlap.
        assert!(layout.nodes[1].y >= layout.nodes[0].y + layout.nodes[0].height);
        // Cross-column edge moves left-to-right.
        assert!(layout.edges[0].end.0 > layout.edges[0].start.0);

        let zoomed = DiagramLayout::compute(&diagram, 1.25);
        assert!(zoomed.width > layout.width);
        assert!(zoomed.height > layout.height);
    }
}
