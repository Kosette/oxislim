use egui::{
    Color32, CornerRadius, FontId, Shadow, Stroke, Style, SystemTheme, TextStyle, Vec2,
    ViewportCommand, Visuals,
};
use oxislim_core::ThemePreference;

/// Harmonized semantic color tokens for a modern, non-engineer desktop aesthetic.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub is_dark: bool,
    pub canvas: Color32,
    pub surface: Color32,
    pub surface_subtle: Color32,
    pub surface_hover: Color32,
    pub slider_track: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_text: Color32,
    pub success: Color32,
    pub success_soft: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub danger: Color32,
    pub danger_soft: Color32,
    pub drop_overlay: Color32,
}

impl Palette {
    pub fn from_theme(theme: ThemePreference) -> Self {
        match theme {
            ThemePreference::Light => Self::light(),
            ThemePreference::Dark => Self::dark(),
        }
    }

    pub fn light() -> Self {
        Self {
            is_dark: false,
            canvas: Color32::from_rgb(244, 246, 250),
            surface: Color32::from_rgb(255, 255, 255),
            surface_subtle: Color32::from_rgb(238, 242, 248),
            surface_hover: Color32::from_rgb(231, 237, 246),
            slider_track: Color32::from_rgb(206, 217, 232),
            border: Color32::from_rgb(224, 231, 240),
            border_strong: Color32::from_rgb(198, 209, 224),
            text_primary: Color32::from_rgb(15, 23, 42),
            text_secondary: Color32::from_rgb(71, 85, 105),
            text_muted: Color32::from_rgb(138, 152, 172),
            accent: Color32::from_rgb(37, 99, 235),
            accent_soft: Color32::from_rgb(224, 237, 255),
            accent_text: Color32::WHITE,
            success: Color32::from_rgb(5, 150, 105),
            success_soft: Color32::from_rgb(214, 247, 234),
            warning: Color32::from_rgb(217, 119, 6),
            warning_soft: Color32::from_rgb(254, 243, 199),
            danger: Color32::from_rgb(220, 38, 38),
            danger_soft: Color32::from_rgb(254, 226, 226),
            drop_overlay: Color32::from_rgba_unmultiplied(37, 99, 235, 24),
        }
    }

    pub fn dark() -> Self {
        Self {
            is_dark: true,
            canvas: Color32::from_rgb(14, 19, 27),
            surface: Color32::from_rgb(22, 28, 38),
            surface_subtle: Color32::from_rgb(31, 39, 53),
            surface_hover: Color32::from_rgb(39, 49, 66),
            slider_track: Color32::from_rgb(58, 72, 95),
            border: Color32::from_rgb(41, 51, 69),
            border_strong: Color32::from_rgb(58, 72, 96),
            text_primary: Color32::from_rgb(241, 245, 249),
            text_secondary: Color32::from_rgb(152, 166, 187),
            text_muted: Color32::from_rgb(104, 119, 142),
            accent: Color32::from_rgb(59, 130, 246),
            accent_soft: Color32::from_rgba_unmultiplied(59, 130, 246, 44),
            accent_text: Color32::WHITE,
            success: Color32::from_rgb(16, 185, 129),
            success_soft: Color32::from_rgba_unmultiplied(16, 185, 129, 38),
            warning: Color32::from_rgb(245, 158, 11),
            warning_soft: Color32::from_rgba_unmultiplied(245, 158, 11, 38),
            danger: Color32::from_rgb(239, 68, 68),
            danger_soft: Color32::from_rgba_unmultiplied(239, 68, 68, 40),
            drop_overlay: Color32::from_rgba_unmultiplied(59, 130, 246, 38),
        }
    }
}

/// Maps `ThemePreference` to `egui::SystemTheme` for native OS titlebar synchronization.
pub fn to_system_theme(theme: ThemePreference) -> SystemTheme {
    match theme {
        ThemePreference::Light => SystemTheme::Light,
        ThemePreference::Dark => SystemTheme::Dark,
    }
}

/// Applies the customized modern `egui` visual style, typography, spacing, and native titlebar theme.
pub fn apply_theme(ctx: &egui::Context, theme: ThemePreference) -> Palette {
    let p = Palette::from_theme(theme);

    let mut visuals = if p.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.panel_fill = p.canvas;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = p.surface_subtle;
    visuals.faint_bg_color = p.surface_subtle;

    visuals.override_text_color = Some(p.text_primary);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.danger;

    visuals.window_corner_radius = CornerRadius::same(12);
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, p.border);
    visuals.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(if p.is_dark { 90 } else { 24 }),
    };
    visuals.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_black_alpha(if p.is_dark { 80 } else { 20 }),
    };

    visuals.selection.bg_fill = p.accent_soft;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);

    // Non-interactive (labels, separators)
    visuals.widgets.noninteractive.bg_fill = p.surface;
    visuals.widgets.noninteractive.weak_bg_fill = p.surface_subtle;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_secondary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(7);

    // Inactive controls (subtle fill keeps native controls visible on cards)
    visuals.widgets.inactive.bg_fill = p.surface_subtle;
    visuals.widgets.inactive.weak_bg_fill = p.surface_subtle;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(7);

    // Hovered controls
    visuals.widgets.hovered.bg_fill = p.surface_hover;
    visuals.widgets.hovered.weak_bg_fill = p.surface_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.2, p.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(7);
    visuals.widgets.hovered.expansion = 0.0;

    // Active controls
    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.weak_bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.2, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.4, p.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(7);
    visuals.widgets.active.expansion = 0.0;

    // Open dropdown / combo
    visuals.widgets.open.bg_fill = p.surface;
    visuals.widgets.open.weak_bg_fill = p.surface_subtle;
    visuals.widgets.open.bg_stroke = Stroke::new(1.2, p.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.open.corner_radius = CornerRadius::same(7);

    let mut style = Style {
        visuals,
        ..Default::default()
    };
    style.spacing.item_spacing = Vec2::new(8.0, 7.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size = Vec2::new(36.0, 28.0);
    style.spacing.slider_width = 160.0;
    style.spacing.indent = 14.0;
    style.spacing.scroll = egui::style::ScrollStyle::thin();

    style.text_styles = [
        (TextStyle::Heading, FontId::proportional(17.0)),
        (TextStyle::Body, FontId::proportional(13.5)),
        (TextStyle::Button, FontId::proportional(13.0)),
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Monospace, FontId::monospace(12.5)),
    ]
    .into();

    let egui_theme = if p.is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(egui_theme);
    ctx.set_style_of(egui_theme, style);
    ctx.send_viewport_cmd(ViewportCommand::SetTheme(to_system_theme(theme)));
    p
}
