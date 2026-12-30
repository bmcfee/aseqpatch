use std::collections::{BTreeSet, HashMap};

use egui::{
    Align, Color32, CornerRadius, Frame, Layout, Margin, Pos2, Rangef, Rect, RichText, ScrollArea,
    Sense, Stroke, Ui, UiBuilder, Vec2,
};

use crate::model::{FilterMatch, FilteredClientGroup, PortAddr, TopologySnapshot};
use crate::ui::gutter::{ClipState, PortSide, SocketAnchor};
use crate::ui::theme::{ThemePalette, wire_color_for_client};

const ROW_HEIGHT: f32 = 30.0;
const CLIENT_HEADER_HEIGHT: f32 = 22.0;

#[derive(Debug, Clone)]
pub struct DragState {
    pub origin_side: PortSide,
    pub origin_addr: PortAddr,
    pub origin_pos: Pos2,
    pub pointer_pos: Pos2,
}

pub struct ColumnInput<'a> {
    pub snapshot: &'a TopologySnapshot,
    pub show_system: bool,
    pub selected_port: Option<(PortSide, PortAddr)>,
    pub drag_origin_side: Option<PortSide>,
    pub rect: Rect,
    pub side: PortSide,
    pub groups: &'a [FilteredClientGroup<'a>],
    pub connected_ports: &'a BTreeSet<PortAddr>,
    pub highlighted_counterparts: &'a BTreeSet<PortAddr>,
    pub palette: &'a ThemePalette,
}

pub struct ColumnOutput {
    pub anchors: HashMap<PortAddr, SocketAnchor>,
    pub band: Rangef,
    pub hovered_port: Option<(PortSide, PortAddr)>,
    pub drag_target_hit: Option<(PortSide, PortAddr)>,
    pub started_drag: Option<DragState>,
    pub clicked_port: Option<PortAddr>,
    pub disconnect_all_for: Option<PortAddr>,
    pub copy_addr_for: Option<PortAddr>,
    pub clicked_empty: bool,
}

impl Default for ColumnOutput {
    fn default() -> Self {
        Self {
            anchors: HashMap::new(),
            band: Rangef::NOTHING,
            hovered_port: None,
            drag_target_hit: None,
            started_drag: None,
            clicked_port: None,
            disconnect_all_for: None,
            copy_addr_for: None,
            clicked_empty: false,
        }
    }
}

pub fn render_port_column(ui: &mut Ui, input: &ColumnInput<'_>) -> ColumnOutput {
    let mut out = ColumnOutput::default();
    let palette = input.palette;
    let rect = input.rect;
    let side = input.side;

    let mut col_ui = ui.new_child(
        UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );

    col_ui.painter().rect_filled(rect, 0.0, palette.column_bg);

    let header_title = match side {
        PortSide::Source => "Outputs / Sources",
        PortSide::Dest => "Inputs / Destinations",
    };
    let header_rect = Rect::from_min_size(rect.min, Vec2::new(rect.width(), 28.0));
    col_ui
        .painter()
        .rect_filled(header_rect, 0.0, palette.toolbar_bg);
    col_ui.painter().line_segment(
        [header_rect.left_bottom(), header_rect.right_bottom()],
        Stroke::new(1.0, palette.border_subtle),
    );
    col_ui.scope_builder(
        UiBuilder::new()
            .max_rect(header_rect)
            .layout(Layout::left_to_right(Align::Center)),
        |ui| {
            ui.add_space(10.0);
            ui.label(
                RichText::new(header_title)
                    .strong()
                    .color(palette.text_muted),
            );
        },
    );

    let scroll_outer = Rect::from_min_max(Pos2::new(rect.left(), header_rect.bottom()), rect.max);
    let scroll_id = match side {
        PortSide::Source => "sources_scroll_area",
        PortSide::Dest => "dests_scroll_area",
    };

    let pointer_pos = col_ui.ctx().pointer_interact_pos();

    let mut scroll_ui = col_ui.new_child(
        UiBuilder::new()
            .max_rect(scroll_outer)
            .layout(Layout::top_down(Align::Min)),
    );

    let scroll_out = ScrollArea::vertical()
        .id_salt(scroll_id)
        .max_width(scroll_outer.width())
        .max_height(scroll_outer.height())
        .auto_shrink([false, false])
        .show(&mut scroll_ui, |ui| {
            ui.add_space(8.0);
            if input.groups.is_empty() {
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(RichText::new("No matching MIDI ports").color(palette.text_dimmed));
                });
            }

            for group in input.groups {
                let client = group.client;
                Frame::new()
                    .fill(palette.card_bg)
                    .stroke(Stroke::new(1.0, palette.card_border))
                    .corner_radius(CornerRadius::same(7))
                    .inner_margin(Margin::symmetric(8, 6))
                    .outer_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        let card_inner_width = ui.available_width().max(120.0);
                        ui.set_width(card_inner_width);

                        ui.allocate_ui_with_layout(
                            Vec2::new(card_inner_width, CLIENT_HEADER_HEIGHT),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                if client.is_midi_through {
                                    ui.label(
                                        RichText::new("Virtual").small().color(palette.text_dimmed),
                                    );
                                } else if client.is_system {
                                    ui.label(
                                        RichText::new("System").small().color(palette.text_dimmed),
                                    );
                                }
                                Frame::new()
                                    .fill(palette.badge_bg)
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(Margin::symmetric(5, 1))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(client.id.to_string())
                                                .small()
                                                .color(palette.badge_text),
                                        );
                                    });
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&client.name)
                                                .strong()
                                                .color(palette.text_primary),
                                        )
                                        .truncate(),
                                    );
                                });
                            },
                        );

                        ui.add_space(4.0);

                        for filtered_port in &group.ports {
                            let port = filtered_port.port;
                            let (row_rect, row_resp) = ui.allocate_exact_size(
                                Vec2::new(card_inner_width, ROW_HEIGHT),
                                Sense::click_and_drag(),
                            );

                            let is_connected = input.connected_ports.contains(&port.addr);
                            let is_selected = input.selected_port == Some((side, port.addr));
                            let is_counterpart_hl =
                                input.highlighted_counterparts.contains(&port.addr);
                            let is_valid_drop_side =
                                input.drag_origin_side.is_some_and(|orig| orig != side);
                            let is_pointer_inside = pointer_pos
                                .is_some_and(|p| row_rect.contains(p) && scroll_outer.contains(p));
                            let is_hovered = row_resp.hovered() || is_pointer_inside;

                            if is_hovered && scroll_outer.contains(row_rect.center()) {
                                out.hovered_port = Some((side, port.addr));
                            }
                            if is_valid_drop_side && is_pointer_inside {
                                out.drag_target_hit = Some((side, port.addr));
                            }

                            let row_bg = if is_selected {
                                palette.row_selected
                            } else if is_valid_drop_side && is_pointer_inside {
                                palette.drop_target_bg
                            } else if is_counterpart_hl {
                                palette.row_counterpart_hl
                            } else if is_hovered {
                                palette.row_hover
                            } else {
                                Color32::TRANSPARENT
                            };

                            if row_bg != Color32::TRANSPARENT {
                                ui.painter()
                                    .rect_filled(row_rect, CornerRadius::same(5), row_bg);
                            }
                            if is_selected {
                                ui.painter().rect_stroke(
                                    row_rect,
                                    CornerRadius::same(5),
                                    Stroke::new(1.2, palette.accent),
                                    egui::StrokeKind::Inside,
                                );
                            }

                            let socket_x = match side {
                                PortSide::Source => row_rect.right() - 12.0,
                                PortSide::Dest => row_rect.left() + 12.0,
                            };
                            let socket_center = Pos2::new(socket_x, row_rect.center().y);
                            let socket_radius = if is_hovered || is_selected { 5.5 } else { 4.8 };

                            let socket_color = if is_connected {
                                match side {
                                    PortSide::Source => {
                                        wire_color_for_client(palette, &client.name, client.id)
                                    }
                                    PortSide::Dest => palette.socket_connected_fill,
                                }
                            } else {
                                palette.socket_fill
                            };

                            let socket_stroke_color = if is_selected
                                || is_valid_drop_side
                                || (is_valid_drop_side && is_pointer_inside)
                            {
                                palette.accent
                            } else if is_connected {
                                socket_color
                            } else {
                                palette.socket_stroke
                            };

                            ui.painter().circle(
                                socket_center,
                                socket_radius,
                                socket_color,
                                Stroke::new(1.6, socket_stroke_color),
                            );

                            let text_color = match filtered_port.match_kind {
                                FilterMatch::Direct => palette.text_primary,
                                FilterMatch::Counterpart => palette.text_dimmed,
                            };

                            let text_rect = match side {
                                PortSide::Source => Rect::from_min_max(
                                    Pos2::new(row_rect.left() + 8.0, row_rect.top()),
                                    Pos2::new(socket_center.x - 10.0, row_rect.bottom()),
                                ),
                                PortSide::Dest => Rect::from_min_max(
                                    Pos2::new(socket_center.x + 10.0, row_rect.top()),
                                    Pos2::new(row_rect.right() - 8.0, row_rect.bottom()),
                                ),
                            };

                            ui.scope_builder(UiBuilder::new().max_rect(text_rect), |ui| {
                                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(format!(":{}", port.addr.port))
                                            .small()
                                            .monospace()
                                            .color(palette.text_muted),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(&port.name).color(text_color),
                                        )
                                        .truncate(),
                                    );
                                });
                            });

                            let clip = if socket_center.y < scroll_outer.top() {
                                ClipState::Above
                            } else if socket_center.y > scroll_outer.bottom() {
                                ClipState::Below
                            } else {
                                ClipState::Visible
                            };
                            let edge_x = match side {
                                PortSide::Source => rect.right(),
                                PortSide::Dest => rect.left(),
                            };
                            out.anchors.insert(
                                port.addr,
                                SocketAnchor {
                                    addr: port.addr,
                                    pos: Pos2::new(edge_x, socket_center.y),
                                    clip,
                                },
                            );

                            if row_resp.drag_started() && input.drag_origin_side.is_none() {
                                let p_pos =
                                    row_resp.interact_pointer_pos().unwrap_or(socket_center);
                                out.started_drag = Some(DragState {
                                    origin_side: side,
                                    origin_addr: port.addr,
                                    origin_pos: Pos2::new(edge_x, socket_center.y),
                                    pointer_pos: p_pos,
                                });
                            }

                            if row_resp.clicked() {
                                out.clicked_port = Some(port.addr);
                            }

                            let port_summary =
                                format!("{}:{} ({})", client.name, port.name, port.addr);
                            let row_resp = if input.drag_origin_side.is_none() {
                                row_resp.on_hover_text(port_summary.clone())
                            } else {
                                row_resp
                            };

                            row_resp.context_menu(|ui| {
                                ui.label(
                                    RichText::new(&port_summary)
                                        .small()
                                        .color(palette.text_muted),
                                );
                                ui.separator();
                                let conn_count = match side {
                                    PortSide::Source => input
                                        .snapshot
                                        .visible_connections_for_source(
                                            port.addr,
                                            input.show_system,
                                        )
                                        .len(),
                                    PortSide::Dest => input
                                        .snapshot
                                        .visible_connections_for_dest(port.addr, input.show_system)
                                        .len(),
                                };
                                if conn_count > 0
                                    && ui
                                        .button(format!("Disconnect all ({conn_count})"))
                                        .clicked()
                                {
                                    out.disconnect_all_for = Some(port.addr);
                                    ui.close();
                                }
                                if ui.button("Copy port address").clicked() {
                                    out.copy_addr_for = Some(port.addr);
                                    ui.close();
                                }
                            });
                        }
                    });
            }
            ui.add_space(8.0);
        });

    out.band = Rangef::new(scroll_out.inner_rect.top(), scroll_out.inner_rect.bottom());
    out.clicked_empty = col_ui.ctx().input(|i| i.pointer.primary_clicked())
        && out.clicked_port.is_none()
        && pointer_pos.is_some_and(|p| scroll_outer.contains(p))
        && input.drag_origin_side.is_none()
        && out.started_drag.is_none();

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::{MidiBackend, MockBackend};
    use crate::model::filter_topology;

    #[test]
    fn columns_have_consistent_compact_card_heights() {
        let backend = MockBackend::new();
        let snapshot = backend.snapshot().expect("mock snapshot");
        let filtered = filter_topology(&snapshot, false, "");
        let palette = ThemePalette::dark();
        let empty = BTreeSet::new();

        let ctx = egui::Context::default();
        let raw_input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(820.0, 540.0))),
            ..Default::default()
        };

        let mut src_out = ColumnOutput::default();
        let mut dst_out = ColumnOutput::default();

        let mut full_output = ctx.run_ui(raw_input, |ui| {
            let left_rect = Rect::from_min_size(Pos2::new(0.0, 40.0), Vec2::new(310.0, 460.0));
            let right_rect = Rect::from_min_size(Pos2::new(510.0, 40.0), Vec2::new(310.0, 460.0));

            src_out = render_port_column(
                ui,
                &ColumnInput {
                    snapshot: &snapshot,
                    show_system: false,
                    selected_port: None,
                    drag_origin_side: None,
                    rect: left_rect,
                    side: PortSide::Source,
                    groups: &filtered.sources,
                    connected_ports: &empty,
                    highlighted_counterparts: &empty,
                    palette: &palette,
                },
            );
            dst_out = render_port_column(
                ui,
                &ColumnInput {
                    snapshot: &snapshot,
                    show_system: false,
                    selected_port: None,
                    drag_origin_side: None,
                    rect: right_rect,
                    side: PortSide::Dest,
                    groups: &filtered.destinations,
                    connected_ports: &empty,
                    highlighted_counterparts: &empty,
                    palette: &palette,
                },
            );
        });
        full_output.textures_delta.clear();

        let src_14 = src_out.anchors[&PortAddr::new(14, 0)].pos.y;
        let src_20 = src_out.anchors[&PortAddr::new(20, 0)].pos.y;
        let src_24 = src_out.anchors[&PortAddr::new(24, 0)].pos.y;

        let dst_14 = dst_out.anchors[&PortAddr::new(14, 0)].pos.y;
        let dst_20 = dst_out.anchors[&PortAddr::new(20, 0)].pos.y;
        let dst_24 = dst_out.anchors[&PortAddr::new(24, 0)].pos.y;

        // First client card must stay compact at the top, never expanding to fill the window.
        assert!(src_14 < 140.0, "first source card stretched: y={src_14}");
        assert!(dst_14 < 140.0, "first dest card stretched: y={dst_14}");

        let src_step1 = src_20 - src_14;
        let dst_step1 = dst_20 - dst_14;
        let src_step2 = src_24 - src_20;
        let dst_step2 = dst_24 - dst_20;

        assert!(
            (50.0..=110.0).contains(&src_step1),
            "unexpected source card step: {src_step1}"
        );
        assert!(
            (src_step1 - dst_step1).abs() < 1.0,
            "source/dest vertical mismatch: {src_step1} vs {dst_step1}"
        );
        assert!(
            (src_step2 - dst_step2).abs() < 1.0,
            "source/dest vertical mismatch: {src_step2} vs {dst_step2}"
        );
    }
}
