use std::collections::HashMap;

use egui::epaint::CubicBezierShape;
use egui::{Color32, CursorIcon, Id, Pos2, Rangef, Rect, Sense, Stroke, Ui};

use crate::model::{Connection, PortAddr, TopologySnapshot};
use crate::ui::theme::{ThemePalette, wire_color_for_client};

/// Which column a port belongs to in the bipartite patchbay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PortSide {
    Source,
    Dest,
}

/// Visibility of a port socket relative to its scrollable column viewport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipState {
    Visible,
    Above,
    Below,
}

/// Measured screen anchor for a port socket inside its column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SocketAnchor {
    pub addr: PortAddr,
    pub pos: Pos2,
    pub clip: ClipState,
}

/// Evaluates a cubic Bezier curve at parameter `t in [0.0, 1.0]`.
#[must_use]
pub fn cubic_bezier_point(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, t: f32) -> Pos2 {
    let u = 1.0 - t;
    let tt = t * t;
    let uu = u * u;
    let uuu = uu * u;
    let ttt = tt * t;

    Pos2::new(
        uuu * p0.x + 3.0 * uu * t * p1.x + 3.0 * u * tt * p2.x + ttt * p3.x,
        uuu * p0.y + 3.0 * uu * t * p1.y + 3.0 * u * tt * p2.y + ttt * p3.y,
    )
}

fn dist_point_to_segment(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq <= f32::EPSILON {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    let proj = a + ab * t;
    p.distance(proj)
}

/// Computes the minimum Euclidean distance from `point` to a sampled cubic Bezier curve.
#[must_use]
pub fn distance_to_cubic_bezier(
    point: Pos2,
    p0: Pos2,
    p1: Pos2,
    p2: Pos2,
    p3: Pos2,
    samples: usize,
) -> f32 {
    let steps = samples.max(4);
    let mut prev = p0;
    let mut min_dist = f32::INFINITY;
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let curr = cubic_bezier_point(p0, p1, p2, p3, t);
        min_dist = min_dist.min(dist_point_to_segment(point, prev, curr));
        prev = curr;
    }
    min_dist
}

/// Clamps an anchor's Y coordinate inside the gutter's vertical band and reports whether it was clipped.
#[must_use]
pub fn clamp_anchor_y(anchor: &SocketAnchor, band: Rangef) -> (f32, ClipState) {
    let margin = 6.0_f32.min((band.max - band.min) * 0.25);
    let min_y = band.min + margin;
    let max_y = (band.max - margin).max(min_y);

    match anchor.clip {
        ClipState::Above => (min_y, ClipState::Above),
        ClipState::Below => (max_y, ClipState::Below),
        ClipState::Visible => {
            if anchor.pos.y < min_y {
                (min_y, ClipState::Above)
            } else if anchor.pos.y > max_y {
                (max_y, ClipState::Below)
            } else {
                (anchor.pos.y, ClipState::Visible)
            }
        }
    }
}

/// Computes horizontal S-curve control points for a wire between `start` and `end`.
#[must_use]
pub fn bezier_control_points(start: Pos2, end: Pos2) -> [Pos2; 4] {
    let dx = (end.x - start.x).abs();
    let dy = (end.y - start.y).abs();
    let handle = (dx * 0.48).max((dy * 0.18).min(84.0)).max(32.0);
    let dir = if end.x >= start.x { 1.0 } else { -1.0 };
    [
        start,
        Pos2::new(start.x + handle * dir, start.y),
        Pos2::new(end.x - handle * dir, end.y),
        end,
    ]
}

pub struct GutterRenderInput<'a> {
    pub snapshot: &'a TopologySnapshot,
    pub connections: &'a [Connection],
    pub source_anchors: &'a HashMap<PortAddr, SocketAnchor>,
    pub dest_anchors: &'a HashMap<PortAddr, SocketAnchor>,
    pub vertical_band: Rangef,
    pub focused_port: Option<(PortSide, PortAddr)>,
    pub prev_hovered_wire: Option<Connection>,
    pub palette: &'a ThemePalette,
}

#[derive(Debug, Default)]
pub struct GutterOutput {
    pub hovered_wire: Option<Connection>,
    pub clicked_wire: Option<Connection>,
    pub context_disconnect_wire: Option<Connection>,
    pub clicked_empty: bool,
}

fn wire_involves_port(conn: Connection, focused: Option<(PortSide, PortAddr)>) -> bool {
    match focused {
        Some((PortSide::Source, addr)) => conn.source == addr,
        Some((PortSide::Dest, addr)) => conn.dest == addr,
        None => false,
    }
}

fn format_wire_tooltip(snapshot: &TopologySnapshot, conn: Connection) -> String {
    let src_label = snapshot.port(conn.source).map_or_else(
        || conn.source.to_string(),
        |(c, p)| format!("{}:{}", c.name, p.name),
    );
    let dst_label = snapshot.port(conn.dest).map_or_else(
        || conn.dest.to_string(),
        |(c, p)| format!("{}:{}", c.name, p.name),
    );
    format!("{src_label} -> {dst_label}\nClick to disconnect")
}

fn paint_clip_indicator(painter: &egui::Painter, tip: Pos2, clip: ClipState, color: Color32) {
    let size = 3.5;
    let points = match clip {
        ClipState::Above => vec![
            Pos2::new(tip.x, tip.y - size),
            Pos2::new(tip.x - size, tip.y + size * 0.6),
            Pos2::new(tip.x + size, tip.y + size * 0.6),
        ],
        ClipState::Below => vec![
            Pos2::new(tip.x, tip.y + size),
            Pos2::new(tip.x - size, tip.y - size * 0.6),
            Pos2::new(tip.x + size, tip.y - size * 0.6),
        ],
        ClipState::Visible => return,
    };
    painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
}

/// Renders the center wiring gutter with anti-aliased Bezier wires, hover picking, and off-screen clamping.
pub fn render_gutter(ui: &mut Ui, rect: Rect, input: &GutterRenderInput<'_>) -> GutterOutput {
    let mut output = GutterOutput::default();
    let response = ui.allocate_rect(rect, Sense::click());
    let painter = ui.painter_at(rect);

    painter.rect_filled(rect, 0.0, input.palette.gutter_bg);
    painter.line_segment(
        [rect.left_top(), rect.left_bottom()],
        Stroke::new(1.0, input.palette.border_subtle),
    );
    painter.line_segment(
        [rect.right_top(), rect.right_bottom()],
        Stroke::new(1.0, input.palette.border_subtle),
    );

    let band = Rangef::new(
        input.vertical_band.min.max(rect.top()),
        input.vertical_band.max.min(rect.bottom()),
    );

    struct WireGeom {
        conn: Connection,
        points: [Pos2; 4],
        src_clip: ClipState,
        dst_clip: ClipState,
        base_color: Color32,
    }

    let mut geoms = Vec::with_capacity(input.connections.len());
    for &conn in input.connections {
        let Some(src_anchor) = input.source_anchors.get(&conn.source) else {
            continue;
        };
        let Some(dst_anchor) = input.dest_anchors.get(&conn.dest) else {
            continue;
        };
        let (sy, src_clip) = clamp_anchor_y(src_anchor, band);
        let (dy, dst_clip) = clamp_anchor_y(dst_anchor, band);

        let p0 = Pos2::new(rect.left() + 1.0, sy);
        let p3 = Pos2::new(rect.right() - 1.0, dy);
        let points = bezier_control_points(p0, p3);

        let src_client_name = input
            .snapshot
            .client(conn.source.client)
            .map_or("", |c| c.name.as_str());
        let base_color = wire_color_for_client(input.palette, src_client_name, conn.source.client);

        geoms.push(WireGeom {
            conn,
            points,
            src_clip,
            dst_clip,
            base_color,
        });
    }

    // Hit-test pointer against rendered curves when pointer is inside the gutter.
    if let Some(pointer_pos) = response.hover_pos()
        && rect.contains(pointer_pos)
    {
        let mut best: Option<(f32, Connection)> = None;
        for geom in &geoms {
            let d = distance_to_cubic_bezier(
                pointer_pos,
                geom.points[0],
                geom.points[1],
                geom.points[2],
                geom.points[3],
                28,
            );
            if d <= 8.0 {
                match best {
                    Some((best_d, _)) if best_d <= d => {}
                    _ => best = Some((d, geom.conn)),
                }
            }
        }
        output.hovered_wire = best.map(|(_, c)| c);
    }

    // Persist right-clicked wire across frames while the context menu is open.
    let menu_wire_id = Id::unique("gutter_context_wire");
    if response.secondary_clicked() {
        let picked = output.hovered_wire.or(input.prev_hovered_wire);
        ui.data_mut(|d| d.insert_temp(menu_wire_id, picked));
    }

    let highlighted_wire = output.hovered_wire;
    let has_focus = input.focused_port.is_some() || highlighted_wire.is_some();

    // Draw dimmed/normal wires first, then highlighted wires on top for crisp overlap clarity.
    for pass in [false, true] {
        for geom in &geoms {
            let is_wire_hovered = highlighted_wire == Some(geom.conn);
            let is_port_focused = wire_involves_port(geom.conn, input.focused_port);
            let is_emphasized = is_wire_hovered || is_port_focused;

            if is_emphasized != pass {
                continue;
            }

            let clipped =
                geom.src_clip != ClipState::Visible || geom.dst_clip != ClipState::Visible;
            let mut alpha = if is_emphasized {
                1.0
            } else if has_focus {
                0.24
            } else {
                0.86
            };
            if clipped && !is_emphasized {
                alpha *= 0.62;
            }

            let stroke_width = if is_wire_hovered {
                3.6
            } else if is_port_focused {
                3.1
            } else if has_focus {
                1.6
            } else {
                2.2
            };

            let color = geom.base_color.gamma_multiply(alpha);
            painter.add(CubicBezierShape::from_points_stroke(
                geom.points,
                false,
                Color32::TRANSPARENT,
                Stroke::new(stroke_width, color),
            ));

            if geom.src_clip != ClipState::Visible {
                paint_clip_indicator(
                    &painter,
                    Pos2::new(rect.left() + 6.0, geom.points[0].y),
                    geom.src_clip,
                    color,
                );
            }
            if geom.dst_clip != ClipState::Visible {
                paint_clip_indicator(
                    &painter,
                    Pos2::new(rect.right() - 6.0, geom.points[3].y),
                    geom.dst_clip,
                    color,
                );
            }
        }
    }

    if let Some(hovered) = output.hovered_wire {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        let tip = format_wire_tooltip(input.snapshot, hovered);
        response.show_tooltip_text(tip);
    }

    if response.clicked() {
        if let Some(hovered) = output.hovered_wire {
            output.clicked_wire = Some(hovered);
        } else {
            output.clicked_empty = true;
        }
    }

    response.context_menu(|ui| {
        let target_wire: Option<Connection> = ui.data(|d| d.get_temp(menu_wire_id)).flatten();
        if let Some(conn) = target_wire {
            let src_label = input.snapshot.port(conn.source).map_or_else(
                || conn.source.to_string(),
                |(c, p)| format!("{}:{}", c.name, p.name),
            );
            let dst_label = input.snapshot.port(conn.dest).map_or_else(
                || conn.dest.to_string(),
                |(c, p)| format!("{}:{}", c.name, p.name),
            );
            ui.label(
                egui::RichText::new(format!("{src_label} -> {dst_label}"))
                    .small()
                    .color(input.palette.text_muted),
            );
            ui.separator();
            if ui.button("Disconnect").clicked() {
                output.context_disconnect_wire = Some(conn);
                ui.close();
            }
        } else {
            ui.label(
                egui::RichText::new("No wire under cursor")
                    .small()
                    .color(input.palette.text_muted),
            );
        }
    });

    output
}

/// Draws a live Bezier preview wire during drag-to-connect across the foreground layer.
pub fn draw_drag_preview(
    ctx: &egui::Context,
    origin_side: PortSide,
    origin: Pos2,
    target: Pos2,
    snapped: bool,
    palette: &ThemePalette,
) {
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        Id::unique("drag_preview_wire"),
    ));
    let (p0, p3) = match origin_side {
        PortSide::Source => (origin, target),
        PortSide::Dest => (target, origin),
    };
    let points = bezier_control_points(p0, p3);
    let color = if snapped {
        palette.status_ok
    } else {
        palette.accent
    };

    painter.add(CubicBezierShape::from_points_stroke(
        points,
        false,
        Color32::TRANSPARENT,
        Stroke::new(3.2, color.gamma_multiply(0.92)),
    ));
    painter.circle_filled(origin, 4.5, color);
    painter.circle_filled(target, if snapped { 5.5 } else { 4.0 }, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubic_bezier_endpoints_and_hit_distance() {
        let p0 = Pos2::new(0.0, 0.0);
        let p1 = Pos2::new(50.0, 0.0);
        let p2 = Pos2::new(50.0, 100.0);
        let p3 = Pos2::new(100.0, 100.0);

        assert_eq!(cubic_bezier_point(p0, p1, p2, p3, 0.0), p0);
        assert_eq!(cubic_bezier_point(p0, p1, p2, p3, 1.0), p3);

        let mid = cubic_bezier_point(p0, p1, p2, p3, 0.5);
        assert!((mid.x - 50.0).abs() < 1e-3);
        assert!((mid.y - 50.0).abs() < 1e-3);

        let near = distance_to_cubic_bezier(Pos2::new(50.0, 52.0), p0, p1, p2, p3, 24);
        assert!(near < 3.0);

        let far = distance_to_cubic_bezier(Pos2::new(0.0, 100.0), p0, p1, p2, p3, 24);
        assert!(far > 40.0);
    }

    #[test]
    fn clamp_anchor_y_handles_above_visible_and_below() {
        let band = Rangef::new(100.0, 300.0);

        let above = SocketAnchor {
            addr: PortAddr::new(20, 0),
            pos: Pos2::new(200.0, 40.0),
            clip: ClipState::Above,
        };
        assert_eq!(clamp_anchor_y(&above, band), (106.0, ClipState::Above));

        let below = SocketAnchor {
            addr: PortAddr::new(20, 1),
            pos: Pos2::new(200.0, 340.0),
            clip: ClipState::Below,
        };
        assert_eq!(clamp_anchor_y(&below, band), (294.0, ClipState::Below));

        let visible = SocketAnchor {
            addr: PortAddr::new(20, 2),
            pos: Pos2::new(200.0, 180.0),
            clip: ClipState::Visible,
        };
        assert_eq!(clamp_anchor_y(&visible, band), (180.0, ClipState::Visible));
    }
}
