use egui::{Color32, CornerRadius, Stroke, Visuals};

/// Semantic color palette styled after GNOME Adwaita (light and dark).
#[derive(Debug, Clone)]
pub struct ThemePalette {
    pub dark: bool,
    pub toolbar_bg: Color32,
    pub column_bg: Color32,
    pub gutter_bg: Color32,
    pub card_bg: Color32,
    pub card_border: Color32,
    pub border_subtle: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub text_dimmed: Color32,
    pub badge_bg: Color32,
    pub badge_text: Color32,
    pub accent: Color32,
    pub row_hover: Color32,
    pub row_selected: Color32,
    pub row_counterpart_hl: Color32,
    pub drop_target_bg: Color32,
    pub socket_fill: Color32,
    pub socket_connected_fill: Color32,
    pub socket_stroke: Color32,
    pub status_ok: Color32,
    pub status_err: Color32,
    pub demo_badge_bg: Color32,
    pub demo_badge_text: Color32,
    pub wire_colors: [Color32; 8],
}

impl ThemePalette {
    #[must_use]
    pub fn for_theme(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    #[must_use]
    pub fn dark() -> Self {
        Self {
            dark: true,
            toolbar_bg: Color32::from_rgb(36, 36, 40),
            column_bg: Color32::from_rgb(30, 30, 34),
            gutter_bg: Color32::from_rgb(24, 24, 28),
            card_bg: Color32::from_rgb(42, 42, 47),
            card_border: Color32::from_rgb(62, 62, 69),
            border_subtle: Color32::from_rgb(54, 54, 60),
            text_primary: Color32::from_rgb(238, 238, 242),
            text_muted: Color32::from_rgb(154, 154, 166),
            text_dimmed: Color32::from_rgb(112, 112, 122),
            badge_bg: Color32::from_rgb(56, 56, 64),
            badge_text: Color32::from_rgb(186, 186, 198),
            accent: Color32::from_rgb(53, 132, 228),
            row_hover: Color32::from_rgb(52, 54, 62),
            row_selected: Color32::from_rgba_unmultiplied(53, 132, 228, 48),
            row_counterpart_hl: Color32::from_rgba_unmultiplied(53, 132, 228, 28),
            drop_target_bg: Color32::from_rgba_unmultiplied(46, 194, 126, 42),
            socket_fill: Color32::from_rgb(34, 34, 38),
            socket_connected_fill: Color32::from_rgb(53, 132, 228),
            socket_stroke: Color32::from_rgb(138, 138, 150),
            status_ok: Color32::from_rgb(87, 227, 137),
            status_err: Color32::from_rgb(246, 97, 81),
            demo_badge_bg: Color32::from_rgba_unmultiplied(245, 194, 17, 40),
            demo_badge_text: Color32::from_rgb(248, 228, 92),
            wire_colors: [
                Color32::from_rgb(98, 160, 234),  // Adwaita blue
                Color32::from_rgb(87, 207, 146),  // Adwaita emerald
                Color32::from_rgb(229, 165, 92),  // Warm amber
                Color32::from_rgb(192, 132, 222), // Soft violet
                Color32::from_rgb(94, 194, 206),  // Muted teal
                Color32::from_rgb(224, 118, 130), // Soft coral
                Color32::from_rgb(165, 196, 106), // Olive sage
                Color32::from_rgb(214, 146, 184), // Dusty rose
            ],
        }
    }

    #[must_use]
    pub fn light() -> Self {
        Self {
            dark: false,
            toolbar_bg: Color32::from_rgb(246, 246, 248),
            column_bg: Color32::from_rgb(250, 250, 252),
            gutter_bg: Color32::from_rgb(239, 240, 244),
            card_bg: Color32::from_rgb(255, 255, 255),
            card_border: Color32::from_rgb(214, 216, 222),
            border_subtle: Color32::from_rgb(222, 224, 230),
            text_primary: Color32::from_rgb(36, 38, 44),
            text_muted: Color32::from_rgb(104, 108, 118),
            text_dimmed: Color32::from_rgb(148, 152, 162),
            badge_bg: Color32::from_rgb(232, 234, 240),
            badge_text: Color32::from_rgb(84, 88, 98),
            accent: Color32::from_rgb(28, 113, 216),
            row_hover: Color32::from_rgb(238, 242, 248),
            row_selected: Color32::from_rgba_unmultiplied(28, 113, 216, 34),
            row_counterpart_hl: Color32::from_rgba_unmultiplied(28, 113, 216, 20),
            drop_target_bg: Color32::from_rgba_unmultiplied(38, 162, 105, 32),
            socket_fill: Color32::from_rgb(255, 255, 255),
            socket_connected_fill: Color32::from_rgb(28, 113, 216),
            socket_stroke: Color32::from_rgb(130, 134, 144),
            status_ok: Color32::from_rgb(30, 132, 73),
            status_err: Color32::from_rgb(192, 28, 40),
            demo_badge_bg: Color32::from_rgba_unmultiplied(229, 165, 10, 42),
            demo_badge_text: Color32::from_rgb(140, 88, 0),
            wire_colors: [
                Color32::from_rgb(46, 118, 206), // Adwaita blue
                Color32::from_rgb(38, 154, 98),  // Adwaita green
                Color32::from_rgb(196, 116, 40), // Warm ochre
                Color32::from_rgb(142, 82, 178), // Muted plum
                Color32::from_rgb(38, 146, 160), // Deep teal
                Color32::from_rgb(190, 74, 92),  // Muted crimson
                Color32::from_rgb(108, 142, 48), // Moss green
                Color32::from_rgb(168, 86, 134), // Berry mauve
            ],
        }
    }
}

/// Builds Adwaita-inspired dark [`egui::Visuals`].
#[must_use]
pub fn adwaita_dark_visuals() -> Visuals {
    let p = ThemePalette::dark();
    let mut v = Visuals::dark();
    v.panel_fill = p.toolbar_bg;
    v.window_fill = p.card_bg;
    v.extreme_bg_color = p.gutter_bg;
    v.faint_bg_color = p.column_bg;
    v.override_text_color = Some(p.text_primary);
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(8);
    v.widgets.noninteractive.bg_fill = p.card_bg;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(6);
    v.widgets.inactive.bg_fill = Color32::from_rgb(52, 52, 58);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(52, 52, 58);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.card_border);
    v.widgets.inactive.corner_radius = CornerRadius::same(6);
    v.widgets.hovered.bg_fill = Color32::from_rgb(64, 64, 72);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(64, 64, 72);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.hovered.corner_radius = CornerRadius::same(6);
    v.widgets.active.bg_fill = Color32::from_rgb(76, 76, 86);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(76, 76, 86);
    v.widgets.active.bg_stroke = Stroke::new(1.2, p.accent);
    v.widgets.active.corner_radius = CornerRadius::same(6);
    v
}

/// Builds Adwaita-inspired light [`egui::Visuals`].
#[must_use]
pub fn adwaita_light_visuals() -> Visuals {
    let p = ThemePalette::light();
    let mut v = Visuals::light();
    v.panel_fill = p.toolbar_bg;
    v.window_fill = p.card_bg;
    v.extreme_bg_color = Color32::from_rgb(255, 255, 255);
    v.faint_bg_color = p.column_bg;
    v.override_text_color = Some(p.text_primary);
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
    v.window_corner_radius = CornerRadius::same(8);
    v.menu_corner_radius = CornerRadius::same(8);
    v.widgets.noninteractive.bg_fill = p.card_bg;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border_subtle);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(6);
    v.widgets.inactive.bg_fill = Color32::from_rgb(235, 236, 240);
    v.widgets.inactive.weak_bg_fill = Color32::from_rgb(235, 236, 240);
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, p.card_border);
    v.widgets.inactive.corner_radius = CornerRadius::same(6);
    v.widgets.hovered.bg_fill = Color32::from_rgb(225, 228, 236);
    v.widgets.hovered.weak_bg_fill = Color32::from_rgb(225, 228, 236);
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, p.accent);
    v.widgets.hovered.corner_radius = CornerRadius::same(6);
    v.widgets.active.bg_fill = Color32::from_rgb(212, 218, 230);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(212, 218, 230);
    v.widgets.active.bg_stroke = Stroke::new(1.2, p.accent);
    v.widgets.active.corner_radius = CornerRadius::same(6);
    v
}

/// Deterministic, muted wire color per source client name (falling back to client ID if empty).
#[must_use]
pub fn wire_color_for_client(palette: &ThemePalette, client_name: &str, client_id: i32) -> Color32 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    if client_name.is_empty() {
        hash ^= client_id as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    } else {
        for &byte in client_name.as_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    }
    let idx = (hash as usize) % palette.wire_colors.len();
    palette.wire_colors[idx]
}
