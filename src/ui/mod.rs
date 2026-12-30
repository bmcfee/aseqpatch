pub mod gutter;
pub mod theme;

use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{
    Align, Color32, ComboBox, Context, CornerRadius, Frame, Id, Key, Layout, Margin, Modifiers,
    Pos2, Rangef, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, Ui, UiBuilder, Vec2,
};

use crate::backend::MidiBackend;
use crate::model::{
    Connection, FilterMatch, FilteredClientGroup, PatchAction, PortAddr, Preset, PresetStore,
    TopologySnapshot, UndoStack, filter_topology, resolve_preset,
};
use crate::ui::gutter::{
    ClipState, GutterRenderInput, PortSide, SocketAnchor, draw_drag_preview, render_gutter,
};
use crate::ui::theme::{
    ThemePalette, adwaita_dark_visuals, adwaita_light_visuals, wire_color_for_client,
};

const ROW_HEIGHT: f32 = 30.0;
const STATUS_TTL: Duration = Duration::from_secs(6);

#[derive(Debug, Clone)]
struct StatusMessage {
    text: String,
    is_error: bool,
    created_at: Instant,
}

#[derive(Debug, Clone)]
struct DragState {
    origin_side: PortSide,
    origin_addr: PortAddr,
    origin_pos: Pos2,
    pointer_pos: Pos2,
}

struct ColumnOutput {
    anchors: HashMap<PortAddr, SocketAnchor>,
    band: Rangef,
    hovered_port: Option<(PortSide, PortAddr)>,
    drag_target_hit: Option<(PortSide, PortAddr)>,
    started_drag: Option<DragState>,
    clicked_port: Option<PortAddr>,
    disconnect_all_for: Option<PortAddr>,
    copy_addr_for: Option<PortAddr>,
    clicked_empty: bool,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeChoice {
    System,
    Light,
    Dark,
}

impl ThemeChoice {
    fn next(self, currently_dark: bool) -> Self {
        match self {
            Self::System => {
                if currently_dark {
                    Self::Light
                } else {
                    Self::Dark
                }
            }
            Self::Light => Self::Dark,
            Self::Dark => Self::Light,
        }
    }
}

/// Main `eframe::App` implementing the two-column MIDI patchbay UI.
pub struct PatchbayApp {
    backend: Box<dyn MidiBackend>,
    snapshot: TopologySnapshot,
    pending_snapshot: Arc<Mutex<Option<TopologySnapshot>>>,
    undo_stack: UndoStack,
    preset_store: PresetStore,
    preset_path: Option<PathBuf>,
    selected_preset: Option<String>,
    replace_on_apply: bool,
    save_dialog_open: bool,
    save_preset_name: String,
    filter_text: String,
    focus_filter_requested: bool,
    show_system: bool,
    theme_choice: ThemeChoice,
    selected_port: Option<(PortSide, PortAddr)>,
    hovered_port: Option<(PortSide, PortAddr)>,
    hovered_wire: Option<Connection>,
    drag_state: Option<DragState>,
    status: Option<StatusMessage>,
    demo_mode: bool,
}

impl PatchbayApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mut backend: Box<dyn MidiBackend>,
        demo_mode: bool,
    ) -> Self {
        cc.egui_ctx
            .set_visuals_of(egui::Theme::Dark, adwaita_dark_visuals());
        cc.egui_ctx
            .set_visuals_of(egui::Theme::Light, adwaita_light_visuals());
        cc.egui_ctx.set_theme(egui::ThemePreference::System);

        let mut initial_status = None;
        let snapshot = match backend.snapshot() {
            Ok(s) => s,
            Err(err) => {
                initial_status = Some(StatusMessage {
                    text: err,
                    is_error: true,
                    created_at: Instant::now(),
                });
                TopologySnapshot::default()
            }
        };

        let pending_snapshot = Arc::new(Mutex::new(None));
        let pending_clone = Arc::clone(&pending_snapshot);
        let ctx_clone = cc.egui_ctx.clone();
        if let Err(err) = backend.start_watcher(Box::new(move |snap| {
            if let Ok(mut guard) = pending_clone.lock() {
                *guard = Some(snap);
            }
            ctx_clone.request_repaint();
        })) && initial_status.is_none()
        {
            initial_status = Some(StatusMessage {
                text: format!("Topology watcher warning: {err}"),
                is_error: true,
                created_at: Instant::now(),
            });
        }

        let preset_path = PresetStore::default_path();
        let preset_store = match preset_path.as_deref() {
            Some(path) => match PresetStore::load(path) {
                Ok(store) => store,
                Err(err) => {
                    if initial_status.is_none() {
                        initial_status = Some(StatusMessage {
                            text: err,
                            is_error: true,
                            created_at: Instant::now(),
                        });
                    }
                    PresetStore::default()
                }
            },
            None => PresetStore::default(),
        };

        let selected_preset = preset_store.presets.first().map(|p| p.name.clone());

        Self {
            backend,
            snapshot,
            pending_snapshot,
            undo_stack: UndoStack::default(),
            preset_store,
            preset_path,
            selected_preset,
            replace_on_apply: false,
            save_dialog_open: false,
            save_preset_name: String::new(),
            filter_text: String::new(),
            focus_filter_requested: false,
            show_system: false,
            theme_choice: ThemeChoice::System,
            selected_port: None,
            hovered_port: None,
            hovered_wire: None,
            drag_state: None,
            status: initial_status,
            demo_mode,
        }
    }

    fn set_status(&mut self, text: impl Into<String>, is_error: bool) {
        self.status = Some(StatusMessage {
            text: text.into(),
            is_error,
            created_at: Instant::now(),
        });
    }

    fn refresh_snapshot_sync(&mut self) {
        match self.backend.snapshot() {
            Ok(snap) => {
                self.snapshot = snap;
                self.prune_stale_selection();
            }
            Err(err) => self.set_status(err, true),
        }
    }

    fn drain_pending_snapshot(&mut self) {
        let incoming = self
            .pending_snapshot
            .lock()
            .ok()
            .and_then(|mut guard| guard.take());
        if let Some(snap) = incoming {
            self.snapshot = snap;
            self.prune_stale_selection();
        }
    }

    fn prune_stale_selection(&mut self) {
        if let Some((side, addr)) = self.selected_port {
            let still_valid = self.snapshot.port(addr).is_some_and(|(c, p)| {
                (!c.is_system || self.show_system)
                    && match side {
                        PortSide::Source => p.is_source(),
                        PortSide::Dest => p.is_destination(),
                    }
            });
            if !still_valid {
                self.selected_port = None;
            }
        }
    }

    fn port_display_name(&self, addr: PortAddr) -> String {
        self.snapshot.port(addr).map_or_else(
            || addr.to_string(),
            |(c, p)| format!("{}:{}", c.name, p.name),
        )
    }

    fn connect_pair(&mut self, source: PortAddr, dest: PortAddr) {
        if self.snapshot.is_connected(source, dest) {
            self.set_status(
                format!(
                    "Already connected: {} -> {}",
                    self.port_display_name(source),
                    self.port_display_name(dest)
                ),
                false,
            );
            return;
        }
        match self.backend.connect(source, dest) {
            Ok(()) => {
                let conn = Connection::new(source, dest);
                let label = format!(
                    "Connect {} -> {}",
                    self.port_display_name(source),
                    self.port_display_name(dest)
                );
                self.undo_stack
                    .push(PatchAction::connect(label.clone(), conn));
                self.set_status(label, false);
                self.refresh_snapshot_sync();
            }
            Err(err) => self.set_status(err, true),
        }
    }

    fn disconnect_pair(&mut self, source: PortAddr, dest: PortAddr) {
        if !self.snapshot.is_connected(source, dest) {
            return;
        }
        match self.backend.disconnect(source, dest) {
            Ok(()) => {
                let conn = Connection::new(source, dest);
                let label = format!(
                    "Disconnect {} -> {}",
                    self.port_display_name(source),
                    self.port_display_name(dest)
                );
                self.undo_stack
                    .push(PatchAction::disconnect(label.clone(), conn));
                self.set_status(label, false);
                self.refresh_snapshot_sync();
            }
            Err(err) => self.set_status(err, true),
        }
    }

    fn toggle_pair(&mut self, source: PortAddr, dest: PortAddr) {
        if self.snapshot.is_connected(source, dest) {
            self.disconnect_pair(source, dest);
        } else {
            self.connect_pair(source, dest);
        }
    }

    fn disconnect_port_all(&mut self, side: PortSide, addr: PortAddr) {
        let conns = match side {
            PortSide::Source => self.snapshot.connections_for_source(addr),
            PortSide::Dest => self.snapshot.connections_for_dest(addr),
        };
        if conns.is_empty() {
            return;
        }
        let mut removed = Vec::new();
        let mut first_err = None;
        for conn in conns {
            match self.backend.disconnect(conn.source, conn.dest) {
                Ok(()) => removed.push(conn),
                Err(err) if first_err.is_none() => first_err = Some(err),
                Err(_) => {}
            }
        }
        if !removed.is_empty() {
            let count = removed.len();
            let label = format!(
                "Disconnect {count} link{} on {}",
                if count == 1 { "" } else { "s" },
                self.port_display_name(addr)
            );
            self.undo_stack
                .push(PatchAction::batch(label.clone(), Vec::new(), removed));
            self.set_status(label, false);
            self.refresh_snapshot_sync();
        }
        if let Some(err) = first_err {
            self.set_status(err, true);
        }
    }

    fn disconnect_all_visible(&mut self) {
        let targets: Vec<Connection> =
            self.snapshot
                .connections
                .iter()
                .copied()
                .filter(|conn| {
                    self.snapshot.port(conn.source).is_some_and(|(sc, sp)| {
                        (!sc.is_system || self.show_system) && sp.is_source()
                    }) && self.snapshot.port(conn.dest).is_some_and(|(dc, dp)| {
                        (!dc.is_system || self.show_system) && dp.is_destination()
                    })
                })
                .collect();

        if targets.is_empty() {
            self.set_status("No active connections to clear", false);
            return;
        }

        let mut removed = Vec::new();
        let mut first_err = None;
        for conn in targets {
            match self.backend.disconnect(conn.source, conn.dest) {
                Ok(()) => removed.push(conn),
                Err(err) if first_err.is_none() => first_err = Some(err),
                Err(_) => {}
            }
        }

        if !removed.is_empty() {
            let count = removed.len();
            self.undo_stack
                .push(PatchAction::batch("Disconnect All", Vec::new(), removed));
            self.set_status(
                format!(
                    "Disconnected {count} connection{}",
                    if count == 1 { "" } else { "s" }
                ),
                false,
            );
            self.refresh_snapshot_sync();
        }
        if let Some(err) = first_err {
            self.set_status(err, true);
        }
    }

    fn apply_undo(&mut self) {
        let Some(delta) = self.undo_stack.undo() else {
            return;
        };
        let mut err_msg = None;
        for conn in &delta.to_disconnect {
            if let Err(err) = self.backend.disconnect(conn.source, conn.dest)
                && err_msg.is_none()
            {
                err_msg = Some(err);
            }
        }
        for conn in &delta.to_connect {
            if let Err(err) = self.backend.connect(conn.source, conn.dest)
                && err_msg.is_none()
            {
                err_msg = Some(err);
            }
        }
        self.refresh_snapshot_sync();
        if let Some(err) = err_msg {
            self.set_status(format!("Undo partial failure: {err}"), true);
        } else {
            self.set_status(format!("Undid: {}", delta.label), false);
        }
    }

    fn apply_redo(&mut self) {
        let Some(delta) = self.undo_stack.redo() else {
            return;
        };
        let mut err_msg = None;
        for conn in &delta.to_disconnect {
            if let Err(err) = self.backend.disconnect(conn.source, conn.dest)
                && err_msg.is_none()
            {
                err_msg = Some(err);
            }
        }
        for conn in &delta.to_connect {
            if let Err(err) = self.backend.connect(conn.source, conn.dest)
                && err_msg.is_none()
            {
                err_msg = Some(err);
            }
        }
        self.refresh_snapshot_sync();
        if let Some(err) = err_msg {
            self.set_status(format!("Redo partial failure: {err}"), true);
        } else {
            self.set_status(format!("Redid: {}", delta.label), false);
        }
    }

    fn save_current_preset(&mut self, name: &str) {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            self.set_status("Preset name cannot be empty", true);
            return;
        }
        let preset = Preset::from_snapshot(trimmed, &self.snapshot, self.show_system);
        let rule_count = preset.rules.len();
        self.preset_store.upsert(preset);
        self.selected_preset = Some(trimmed.to_string());
        self.save_dialog_open = false;

        if let Some(path) = self.preset_path.as_deref() {
            match self.preset_store.save(path) {
                Ok(()) => self.set_status(
                    format!(
                        "Saved preset \"{trimmed}\" ({rule_count} route{})",
                        if rule_count == 1 { "" } else { "s" }
                    ),
                    false,
                ),
                Err(err) => self.set_status(err, true),
            }
        } else {
            self.set_status("Could not determine XDG config directory for presets", true);
        }
    }

    fn apply_selected_preset(&mut self) {
        let Some(name) = self.selected_preset.clone() else {
            return;
        };
        let Some(preset) = self.preset_store.get(&name).cloned() else {
            self.set_status(format!("Preset \"{name}\" not found"), true);
            return;
        };

        let resolution = resolve_preset(
            &preset,
            &self.snapshot,
            self.show_system,
            self.replace_on_apply,
        );
        let mut added = Vec::new();
        let mut removed = Vec::new();
        let mut first_err = None;

        for conn in &resolution.to_disconnect {
            match self.backend.disconnect(conn.source, conn.dest) {
                Ok(()) => removed.push(*conn),
                Err(err) if first_err.is_none() => first_err = Some(err),
                Err(_) => {}
            }
        }
        for conn in &resolution.to_connect {
            match self.backend.connect(conn.source, conn.dest) {
                Ok(()) => added.push(*conn),
                Err(err) if first_err.is_none() => first_err = Some(err),
                Err(_) => {}
            }
        }

        if !added.is_empty() || !removed.is_empty() {
            self.undo_stack.push(PatchAction::batch(
                format!("Apply Preset \"{name}\""),
                added,
                removed,
            ));
            self.refresh_snapshot_sync();
        }

        if let Some(err) = first_err {
            self.set_status(err, true);
        } else {
            self.set_status(
                resolution.summary(&name),
                !resolution.offline_rules.is_empty(),
            );
        }
    }

    fn delete_selected_preset(&mut self) {
        let Some(name) = self.selected_preset.clone() else {
            return;
        };
        if self.preset_store.remove(&name) {
            self.selected_preset = self.preset_store.presets.first().map(|p| p.name.clone());
            if let Some(path) = self.preset_path.as_deref() {
                match self.preset_store.save(path) {
                    Ok(()) => self.set_status(format!("Deleted preset \"{name}\""), false),
                    Err(err) => self.set_status(err, true),
                }
            }
        }
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        let text_editing = ctx.egui_wants_keyboard_input();

        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.focus_filter_requested = true;
        }

        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.save_dialog_open {
                self.save_dialog_open = false;
            } else if self.drag_state.is_some() {
                self.drag_state = None;
            } else if self.selected_port.is_some() {
                self.selected_port = None;
            } else if !self.filter_text.is_empty() {
                self.filter_text.clear();
            }
        }

        if !text_editing {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z))
                || ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Y))
            {
                self.apply_redo();
            } else if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z)) {
                self.apply_undo();
            }
        }
    }

    fn render_toolbar(&mut self, ui: &mut Ui, palette: &ThemePalette) {
        let filter_id = Id::unique("patchbay_filter_input");

        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);

            // Live search filter
            let filter_edit = TextEdit::singleline(&mut self.filter_text)
                .id(filter_id)
                .hint_text("Filter ports... (Ctrl+F)")
                .desired_width(155.0);
            let filter_resp = ui.add(filter_edit);
            if self.focus_filter_requested {
                filter_resp.request_focus();
                self.focus_filter_requested = false;
            }
            if !self.filter_text.is_empty()
                && ui
                    .small_button("×")
                    .on_hover_text("Clear filter (Esc)")
                    .clicked()
            {
                self.filter_text.clear();
            }

            ui.separator();

            // Preset controls
            let selected_label = self.selected_preset.as_deref().unwrap_or("Presets...");
            ComboBox::from_id_salt("preset_combo")
                .selected_text(selected_label)
                .width(120.0)
                .show_ui(ui, |ui| {
                    if self.preset_store.presets.is_empty() {
                        ui.label(
                            RichText::new("No saved presets")
                                .small()
                                .color(palette.text_muted),
                        );
                    } else {
                        for preset in &self.preset_store.presets {
                            ui.selectable_value(
                                &mut self.selected_preset,
                                Some(preset.name.clone()),
                                format!("{} ({})", preset.name, preset.rules.len()),
                            );
                        }
                    }
                });

            if ui
                .button("Save")
                .on_hover_text("Save current connections as a preset")
                .clicked()
            {
                self.save_preset_name = self.selected_preset.clone().unwrap_or_default();
                self.save_dialog_open = !self.save_dialog_open;
            }

            let has_preset = self.selected_preset.is_some();
            if ui
                .add_enabled(has_preset, egui::Button::new("Apply"))
                .on_hover_text("Apply selected preset")
                .clicked()
            {
                self.apply_selected_preset();
            }
            ui.checkbox(&mut self.replace_on_apply, "Replace")
                .on_hover_text("When checked, applying a preset removes unrelated connections");
            if ui
                .add_enabled(has_preset, egui::Button::new("Delete"))
                .on_hover_text("Delete selected preset")
                .clicked()
            {
                self.delete_selected_preset();
            }

            ui.separator();

            // Undo / Redo / Disconnect All
            let undo_tip = self.undo_stack.undo_label().map_or_else(
                || "Undo (Ctrl+Z)".to_string(),
                |l| format!("Undo: {l} (Ctrl+Z)"),
            );
            if ui
                .add_enabled(self.undo_stack.can_undo(), egui::Button::new("Undo"))
                .on_hover_text(undo_tip)
                .clicked()
            {
                self.apply_undo();
            }

            let redo_tip = self.undo_stack.redo_label().map_or_else(
                || "Redo (Ctrl+Shift+Z)".to_string(),
                |l| format!("Redo: {l} (Ctrl+Shift+Z)"),
            );
            if ui
                .add_enabled(self.undo_stack.can_redo(), egui::Button::new("Redo"))
                .on_hover_text(redo_tip)
                .clicked()
            {
                self.apply_redo();
            }

            let (_, _, visible_conns) = self.snapshot.visible_counts(self.show_system);
            if ui
                .add_enabled(visible_conns > 0, egui::Button::new("Disconnect All"))
                .on_hover_text("Remove all visible MIDI connections (undoable)")
                .clicked()
            {
                self.disconnect_all_visible();
            }

            // Right-aligned toggles
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let theme_label = if palette.dark { "Light" } else { "Dark" };
                if ui
                    .button(theme_label)
                    .on_hover_text("Toggle Light / Dark Adwaita theme")
                    .clicked()
                {
                    self.theme_choice = self.theme_choice.next(palette.dark);
                    let pref = match self.theme_choice {
                        ThemeChoice::System => egui::ThemePreference::System,
                        ThemeChoice::Light => egui::ThemePreference::Light,
                        ThemeChoice::Dark => egui::ThemePreference::Dark,
                    };
                    ui.ctx().set_theme(pref);
                }

                ui.toggle_value(&mut self.show_system, "System ports")
                    .on_hover_text("Show or hide ALSA System client (Timer, Announce)");
            });
        });

        if self.save_dialog_open {
            ui.add_space(4.0);
            ui.separator();
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label("Preset name:");
                let edit = ui.add(
                    TextEdit::singleline(&mut self.save_preset_name)
                        .desired_width(220.0)
                        .hint_text("e.g. Synth Rig"),
                );
                edit.request_focus();
                let enter_pressed = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if ui.button("Save Preset").clicked() || enter_pressed {
                    let name = self.save_preset_name.clone();
                    self.save_current_preset(&name);
                }
                if ui.button("Cancel").clicked() {
                    self.save_dialog_open = false;
                }
            });
        }
    }

    fn render_status_bar(&mut self, ui: &mut Ui, palette: &ThemePalette) {
        let (src_count, dst_count, conn_count) = self.snapshot.visible_counts(self.show_system);

        if let Some(status) = &self.status
            && status.created_at.elapsed() > STATUS_TTL
        {
            self.status = None;
        }

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!(
                    "{src_count} sources · {dst_count} destinations · {conn_count} connections"
                ))
                .small()
                .color(palette.text_muted),
            );

            if self.demo_mode {
                Frame::new()
                    .fill(palette.demo_badge_bg)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(6, 1))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new("DEMO")
                                .small()
                                .strong()
                                .color(palette.demo_badge_text),
                        );
                    });
            }

            if let Some(sel) = self.selected_port {
                let side_label = match sel.0 {
                    PortSide::Source => "Source",
                    PortSide::Dest => "Destination",
                };
                ui.label(
                    RichText::new(format!(
                        "· Selected {side_label}: {} (click targets or Esc)",
                        self.port_display_name(sel.1)
                    ))
                    .small()
                    .color(palette.accent),
                );
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(status) = &self.status {
                    let color = if status.is_error {
                        palette.status_err
                    } else {
                        palette.status_ok
                    };
                    ui.label(RichText::new(&status.text).small().color(color));
                } else {
                    ui.label(
                        RichText::new(self.backend.name())
                            .small()
                            .color(palette.text_dimmed),
                    );
                }
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn render_port_column(
        snapshot: &TopologySnapshot,
        selected_port: Option<(PortSide, PortAddr)>,
        drag_origin_side: Option<PortSide>,
        ui: &mut Ui,
        rect: Rect,
        side: PortSide,
        groups: &[FilteredClientGroup<'_>],
        connected_ports: &BTreeSet<PortAddr>,
        highlighted_counterparts: &BTreeSet<PortAddr>,
        palette: &ThemePalette,
    ) -> ColumnOutput {
        let mut out = ColumnOutput::default();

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
        col_ui.scope_builder(UiBuilder::new().max_rect(header_rect), |ui| {
            ui.add_space(5.0);
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(
                    RichText::new(header_title)
                        .strong()
                        .color(palette.text_muted),
                );
            });
        });

        let scroll_outer =
            Rect::from_min_max(Pos2::new(rect.left(), header_rect.bottom()), rect.max);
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
            .auto_shrink([false, false])
            .show(&mut scroll_ui, |ui| {
                ui.add_space(8.0);
                if groups.is_empty() {
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(
                            RichText::new("No matching MIDI ports").color(palette.text_dimmed),
                        );
                    });
                }

                for group in groups {
                    let client = group.client;
                    let card_margin = Margin::symmetric(8, 6);
                    Frame::new()
                        .fill(palette.card_bg)
                        .stroke(Stroke::new(1.0, palette.card_border))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(card_margin)
                        .outer_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.set_width((scroll_outer.width() - 34.0).max(120.0));
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(&client.name)
                                        .strong()
                                        .color(palette.text_primary),
                                );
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
                                if client.is_midi_through {
                                    ui.label(
                                        RichText::new("Virtual").small().color(palette.text_dimmed),
                                    );
                                } else if client.is_system {
                                    ui.label(
                                        RichText::new("System").small().color(palette.text_dimmed),
                                    );
                                }
                            });

                            ui.add_space(4.0);

                            for filtered_port in &group.ports {
                                let port = filtered_port.port;
                                let row_width = ui.available_width();
                                let (row_rect, row_resp) = ui.allocate_exact_size(
                                    Vec2::new(row_width, ROW_HEIGHT),
                                    Sense::click_and_drag(),
                                );

                                let is_connected = connected_ports.contains(&port.addr);
                                let is_selected = selected_port == Some((side, port.addr));
                                let is_counterpart_hl =
                                    highlighted_counterparts.contains(&port.addr);
                                let is_valid_drop_side =
                                    drag_origin_side.is_some_and(|orig| orig != side);
                                let is_pointer_inside = pointer_pos.is_some_and(|p| {
                                    row_rect.contains(p) && scroll_outer.contains(p)
                                });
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
                                    ui.painter().rect_filled(
                                        row_rect,
                                        CornerRadius::same(5),
                                        row_bg,
                                    );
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
                                let socket_radius =
                                    if is_hovered || is_selected { 5.5 } else { 4.8 };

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

                                let socket_stroke_color =
                                    if is_selected || (is_valid_drop_side && is_pointer_inside) {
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
                                let idx_color = palette.text_muted;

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
                                                .color(idx_color),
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

                                if row_resp.drag_started() && drag_origin_side.is_none() {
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

                                row_resp.context_menu(|ui| {
                                    ui.label(
                                        RichText::new(format!(
                                            "{}:{} ({})",
                                            client.name, port.name, port.addr
                                        ))
                                        .small()
                                        .color(palette.text_muted),
                                    );
                                    ui.separator();
                                    let conn_count = match side {
                                        PortSide::Source => {
                                            snapshot.connections_for_source(port.addr).len()
                                        }
                                        PortSide::Dest => {
                                            snapshot.connections_for_dest(port.addr).len()
                                        }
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
            && drag_origin_side.is_none()
            && out.started_drag.is_none();

        out
    }

    fn handle_port_click(&mut self, side: PortSide, addr: PortAddr) {
        match self.selected_port {
            Some((sel_side, sel_addr)) if sel_side == side && sel_addr == addr => {
                self.selected_port = None;
            }
            Some((sel_side, _)) if sel_side == side => {
                self.selected_port = Some((side, addr));
            }
            Some((PortSide::Source, src)) if side == PortSide::Dest => {
                self.toggle_pair(src, addr);
            }
            Some((PortSide::Dest, dst)) if side == PortSide::Source => {
                self.toggle_pair(addr, dst);
            }
            _ => {
                self.selected_port = Some((side, addr));
            }
        }
    }

    fn render_patchbay(&mut self, ui: &mut Ui, palette: &ThemePalette) {
        let drag_origin_side = self.drag_state.as_ref().map(|d| d.origin_side);
        let selected_port = self.selected_port;
        let hovered_port = self.hovered_port;
        let hovered_wire = self.hovered_wire;

        let full_rect = ui.available_rect_before_wrap();
        let gutter_width = (full_rect.width() * 0.23).clamp(110.0, 230.0);
        let col_width = ((full_rect.width() - gutter_width) * 0.5).max(160.0);

        let left_rect = Rect::from_min_max(
            full_rect.min,
            Pos2::new(
                (full_rect.left() + col_width).min(full_rect.right()),
                full_rect.bottom(),
            ),
        );
        let gutter_rect = Rect::from_min_max(
            Pos2::new(left_rect.right(), full_rect.top()),
            Pos2::new(
                (left_rect.right() + gutter_width).min(full_rect.right()),
                full_rect.bottom(),
            ),
        );
        let right_rect = Rect::from_min_max(
            Pos2::new(gutter_rect.right(), full_rect.top()),
            full_rect.max,
        );

        let (src_out, dst_out, gutter_out, snapped_target) = {
            let filtered = filter_topology(&self.snapshot, self.show_system, &self.filter_text);

            let connected_sources: BTreeSet<PortAddr> =
                filtered.connections.iter().map(|c| c.source).collect();
            let connected_dests: BTreeSet<PortAddr> =
                filtered.connections.iter().map(|c| c.dest).collect();

            // Determine counterpart ports to highlight when hovering a port or a wire.
            let mut hl_sources = BTreeSet::new();
            let mut hl_dests = BTreeSet::new();
            let focused_port = hovered_port.or(selected_port);
            if let Some((side, addr)) = focused_port {
                for conn in &filtered.connections {
                    match side {
                        PortSide::Source if conn.source == addr => {
                            hl_dests.insert(conn.dest);
                        }
                        PortSide::Dest if conn.dest == addr => {
                            hl_sources.insert(conn.source);
                        }
                        _ => {}
                    }
                }
            } else if let Some(wire) = hovered_wire {
                hl_sources.insert(wire.source);
                hl_dests.insert(wire.dest);
            }

            let src_out = Self::render_port_column(
                &self.snapshot,
                selected_port,
                drag_origin_side,
                ui,
                left_rect,
                PortSide::Source,
                &filtered.sources,
                &connected_sources,
                &hl_sources,
                palette,
            );
            let dst_out = Self::render_port_column(
                &self.snapshot,
                selected_port,
                drag_origin_side,
                ui,
                right_rect,
                PortSide::Dest,
                &filtered.destinations,
                &connected_dests,
                &hl_dests,
                palette,
            );

            let vertical_band = Rangef::new(
                src_out.band.min.max(dst_out.band.min),
                src_out.band.max.min(dst_out.band.max),
            );

            let gutter_out = render_gutter(
                ui,
                gutter_rect,
                &GutterRenderInput {
                    snapshot: &self.snapshot,
                    connections: &filtered.connections,
                    source_anchors: &src_out.anchors,
                    dest_anchors: &dst_out.anchors,
                    vertical_band,
                    focused_port,
                    prev_hovered_wire: hovered_wire,
                    palette,
                },
            );

            let drop_hit = src_out.drag_target_hit.or(dst_out.drag_target_hit);
            let snapped_target = drop_hit.and_then(|(hit_side, hit_addr)| {
                if drag_origin_side == Some(hit_side) {
                    return None;
                }
                let anchor_map = match hit_side {
                    PortSide::Source => &src_out.anchors,
                    PortSide::Dest => &dst_out.anchors,
                };
                anchor_map.get(&hit_addr).map(|a| (hit_addr, a.pos))
            });

            (src_out, dst_out, gutter_out, snapped_target)
        };

        self.hovered_port = src_out.hovered_port.or(dst_out.hovered_port);
        self.hovered_wire = gutter_out.hovered_wire;

        if let Some(drag) = src_out.started_drag.or(dst_out.started_drag) {
            self.drag_state = Some(drag);
        }

        if let Some(addr) = src_out.clicked_port {
            self.handle_port_click(PortSide::Source, addr);
        }
        if let Some(addr) = dst_out.clicked_port {
            self.handle_port_click(PortSide::Dest, addr);
        }
        if let Some(addr) = src_out.disconnect_all_for {
            self.disconnect_port_all(PortSide::Source, addr);
        }
        if let Some(addr) = dst_out.disconnect_all_for {
            self.disconnect_port_all(PortSide::Dest, addr);
        }
        if let Some(addr) = src_out.copy_addr_for.or(dst_out.copy_addr_for) {
            let addr_text = addr.to_string();
            ui.ctx().copy_text(addr_text.clone());
            self.set_status(format!("Copied port address {addr_text}"), false);
        }

        if let Some(conn) = gutter_out
            .clicked_wire
            .or(gutter_out.context_disconnect_wire)
        {
            self.disconnect_pair(conn.source, conn.dest);
        } else if gutter_out.clicked_empty || src_out.clicked_empty || dst_out.clicked_empty {
            self.selected_port = None;
        }

        // Complete or draw active drag-to-connect gesture.
        if let Some(mut drag) = self.drag_state.take() {
            if let Some(p) = ui.ctx().pointer_interact_pos() {
                drag.pointer_pos = p;
            }

            if ui.ctx().input(|i| i.pointer.primary_down()) {
                let target_pos = snapped_target.map_or(drag.pointer_pos, |(_, pos)| pos);
                draw_drag_preview(
                    ui.ctx(),
                    drag.origin_side,
                    drag.origin_pos,
                    target_pos,
                    snapped_target.is_some(),
                    palette,
                );
                self.drag_state = Some(drag);
            } else if let Some((target_addr, _)) = snapped_target {
                match drag.origin_side {
                    PortSide::Source => self.connect_pair(drag.origin_addr, target_addr),
                    PortSide::Dest => self.connect_pair(target_addr, drag.origin_addr),
                }
            }
        }
    }
}

impl eframe::App for PatchbayApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.drain_pending_snapshot();

        let ctx = ui.ctx().clone();
        self.handle_shortcuts(&ctx);

        let palette = ThemePalette::for_theme(ctx.theme() == egui::Theme::Dark);

        egui::Panel::top("top_toolbar")
            .frame(
                Frame::new()
                    .fill(palette.toolbar_bg)
                    .inner_margin(Margin::symmetric(10, 7))
                    .stroke(Stroke::new(1.0, palette.border_subtle)),
            )
            .show(ui, |ui| {
                self.render_toolbar(ui, &palette);
            });

        egui::Panel::bottom("bottom_status")
            .frame(
                Frame::new()
                    .fill(palette.toolbar_bg)
                    .inner_margin(Margin::symmetric(10, 5))
                    .stroke(Stroke::new(1.0, palette.border_subtle)),
            )
            .show(ui, |ui| {
                self.render_status_bar(ui, &palette);
            });

        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(palette.column_bg)
                    .inner_margin(Margin::ZERO),
            )
            .show(ui, |ui| {
                self.render_patchbay(ui, &palette);
            });
    }
}
