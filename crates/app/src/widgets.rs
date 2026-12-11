use crate::theme::Palette;
use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Pos2, Rect, Response,
    RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2,
};

/// Clean rounded card container floating on the canvas.
pub fn card_frame(p: Palette) -> Frame {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(14))
}

/// Compact inner card container (used for KPI summaries or nested sections).
pub fn compact_card_frame(p: Palette) -> Frame {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 9))
}

/// Vector-drawn brand mark: rounded squircle with layered compression chevron.
pub fn brand_logo(ui: &mut Ui, size: f32, p: Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let painter = ui.painter();

    // Base rounded squircle
    painter.rect_filled(rect, CornerRadius::same((size * 0.28) as u8), p.accent);

    // Inner subtle highlight rim
    painter.rect_stroke(
        rect.shrink(0.5),
        CornerRadius::same((size * 0.28) as u8),
        Stroke::new(1.0, Color32::from_white_alpha(45)),
        StrokeKind::Inside,
    );

    // Stylized inward compression arrows + diamond core
    let c = rect.center();
    let s = size * 0.24;
    let stroke = Stroke::new(size * 0.085, Color32::WHITE);

    // Top chevron pointing down
    painter.line_segment(
        [
            Pos2::new(c.x - s, c.y - s * 0.95),
            Pos2::new(c.x, c.y - s * 0.15),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(c.x + s, c.y - s * 0.95),
            Pos2::new(c.x, c.y - s * 0.15),
        ],
        stroke,
    );

    // Bottom chevron pointing up (emerald-tinted accent)
    let lower_stroke = Stroke::new(size * 0.085, Color32::from_rgb(167, 243, 208));
    painter.line_segment(
        [
            Pos2::new(c.x - s, c.y + s * 0.95),
            Pos2::new(c.x, c.y + s * 0.15),
        ],
        lower_stroke,
    );
    painter.line_segment(
        [
            Pos2::new(c.x + s, c.y + s * 0.95),
            Pos2::new(c.x, c.y + s * 0.15),
        ],
        lower_stroke,
    );
}

/// Primary solid accent CTA button.
pub fn primary_button(ui: &mut Ui, label: &str, p: Palette, enabled: bool) -> Response {
    let fill = if enabled { p.accent } else { p.surface_subtle };
    let text_color = if enabled { p.accent_text } else { p.text_muted };
    let btn = egui::Button::new(RichText::new(label).color(text_color).strong())
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 32.0));
    ui.add_enabled(enabled, btn)
}

/// Danger / stop action button.
pub fn danger_button(ui: &mut Ui, label: &str, p: Palette) -> Response {
    let btn = egui::Button::new(RichText::new(label).color(Color32::WHITE).strong())
        .fill(p.danger)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 32.0));
    ui.add(btn)
}

/// Subtle outlined secondary button.
pub fn secondary_button(ui: &mut Ui, label: &str, p: Palette, enabled: bool) -> Response {
    let text_color = if enabled {
        p.text_primary
    } else {
        p.text_muted
    };
    let btn = egui::Button::new(RichText::new(label).color(text_color))
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.border))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 30.0));
    ui.add_enabled(enabled, btn)
}

/// Compact ghost/icon-like button for table rows and header utilities.
pub fn subtle_button(ui: &mut Ui, label: &str, p: Palette, active: bool) -> Response {
    let (fill, stroke, text_color) = if active {
        (p.accent_soft, Stroke::new(1.0, p.accent), p.accent)
    } else {
        (p.surface_subtle, Stroke::NONE, p.text_secondary)
    };
    let btn = egui::Button::new(RichText::new(label).size(12.5).color(text_color))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(7))
        .min_size(Vec2::new(0.0, 28.0));
    ui.add(btn)
}

/// Rounded status badge pill (`已优化`, `压缩中`, `已最优`, `失败`, `等待中`).
pub fn status_pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(100))
        .inner_margin(Margin::symmetric(9, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.5).strong().color(fg));
        });
}

/// Modern animated iOS/Fluent2 style toggle switch.
pub fn toggle_switch(ui: &mut Ui, on: &mut bool, p: Palette) -> Response {
    let desired_size = Vec2::new(36.0, 20.0);
    let (rect, mut response) = ui.allocate_exact_size(desired_size, Sense::click());
    if response.clicked() {
        *on = !*on;
        response.mark_changed();
    }

    if ui.is_rect_visible(rect) {
        let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
        let painter = ui.painter();

        let track_color = if *on {
            p.accent
        } else if response.hovered() {
            p.border_strong
        } else {
            p.border
        };

        let radius = rect.height() * 0.5;
        painter.rect_filled(rect, CornerRadius::same(radius as u8), track_color);

        let knob_radius = radius - 2.5;
        let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let center = Pos2::new(knob_x, rect.center().y);
        painter.circle_filled(center, knob_radius, Color32::WHITE);
    }

    response
}

/// Clean two-column setting row with title, optional hint, and right-aligned toggle switch.
pub fn setting_toggle_row(
    ui: &mut Ui,
    title: &str,
    hint: &str,
    value: &mut bool,
    p: Palette,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(title).size(13.0).color(p.text_primary));
            if !hint.is_empty() {
                ui.label(RichText::new(hint).size(11.0).color(p.text_muted));
            }
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if toggle_switch(ui, value, p).changed() {
                changed = true;
            }
        });
    });
    changed
}

/// Full-width modern segmented control replacing rigid radio/combo lists.
pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    options: &[(T, &str)],
    p: Palette,
) -> bool {
    let mut changed = false;
    let total_width = ui.available_width().max(120.0);
    let height = 30.0;
    let (outer_rect, _) = ui.allocate_exact_size(Vec2::new(total_width, height), Sense::hover());

    // Track background
    ui.painter()
        .rect_filled(outer_rect, CornerRadius::same(8), p.surface_subtle);

    let count = options.len().max(1) as f32;
    let inner = outer_rect.shrink(3.0);
    let seg_w = inner.width() / count;

    for (idx, (val, label)) in options.iter().enumerate() {
        let seg_rect = Rect::from_min_size(
            Pos2::new(inner.left() + idx as f32 * seg_w, inner.top()),
            Vec2::new(seg_w, inner.height()),
        );
        let id = ui.scope_id().with(("seg", idx, *label));
        let resp = ui.interact(seg_rect, id, Sense::click());
        let selected = *current == *val;

        if resp.clicked() && !selected {
            *current = *val;
            changed = true;
        }

        if selected {
            ui.painter()
                .rect_filled(seg_rect, CornerRadius::same(6), p.surface);
            ui.painter().rect_stroke(
                seg_rect,
                CornerRadius::same(6),
                Stroke::new(1.0, p.border),
                StrokeKind::Inside,
            );
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(seg_rect, CornerRadius::same(6), p.surface_hover);
        }

        let text_color = if selected { p.accent } else { p.text_secondary };
        let font = if selected {
            FontId::proportional(12.5)
        } else {
            FontId::proportional(12.0)
        };
        ui.painter().text(
            seg_rect.center(),
            Align2::CENTER_CENTER,
            *label,
            font,
            text_color,
        );
    }

    changed
}

/// Compact KPI summary metric card.
pub fn kpi_card(ui: &mut Ui, title: &str, value: &str, value_color: Color32, p: Palette) {
    compact_card_frame(p).show(ui, |ui| {
        ui.set_min_width(110.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui.label(RichText::new(title).size(11.0).color(p.text_muted));
        ui.label(RichText::new(value).size(15.5).strong().color(value_color));
    });
}

/// Inline mini savings bar + percentage text for task rows.
pub fn savings_indicator(ui: &mut Ui, ratio: f64, p: Palette) {
    let clamped = (ratio as f32).clamp(0.0, 1.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let (bar_rect, _) = ui.allocate_exact_size(Vec2::new(42.0, 6.0), Sense::hover());
        ui.painter()
            .rect_filled(bar_rect, CornerRadius::same(3), p.surface_subtle);
        if clamped > 0.005 {
            let fill_rect = Rect::from_min_size(
                bar_rect.min,
                Vec2::new((bar_rect.width() * clamped).max(4.0), bar_rect.height()),
            );
            ui.painter()
                .rect_filled(fill_rect, CornerRadius::same(3), p.success);
        }
        ui.label(
            RichText::new(format!("-{:.1}%", ratio * 100.0))
                .monospace()
                .size(12.0)
                .strong()
                .color(p.success),
        );
    });
}

/// Sleek horizontal progress bar used in the footer bar.
pub fn smooth_progress_bar(ui: &mut Ui, progress: f32, active: bool, p: Palette) {
    let clamped = progress.clamp(0.0, 1.0);
    let width = ui.available_width().clamp(80.0, 240.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 7.0), Sense::hover());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(4), p.surface_subtle);
    if clamped > 0.0 {
        let fill_color = if clamped >= 0.999 && !active {
            p.success
        } else {
            p.accent
        };
        let fill_rect = Rect::from_min_size(
            rect.min,
            Vec2::new((rect.width() * clamped).max(6.0), rect.height()),
        );
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(4), fill_color);
    }
}

/// Actions triggered from the centered empty-state Hero Dropzone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeroAction {
    None,
    PickFiles,
    PickFolder,
}

/// Spacious, welcoming empty-state dropzone with custom vector graphic & dashed border.
pub fn hero_dropzone(ui: &mut Ui, is_hovering: bool, p: Palette) -> HeroAction {
    let mut action = HeroAction::None;
    let avail = ui.available_size();
    let card_w = (avail.x - 32.0).clamp(320.0, 560.0);
    let card_h = (avail.y - 32.0).clamp(260.0, 360.0);

    ui.centered_and_justified(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::new(card_w, card_h), Sense::hover());
        let painter = ui.painter();

        // Card fill
        let bg = if is_hovering {
            p.accent_soft
        } else {
            p.surface
        };
        painter.rect_filled(rect, CornerRadius::same(16), bg);

        // Dashed rounded border for a tactile dropzone feel
        let stroke_color = if is_hovering {
            p.accent
        } else {
            p.border_strong
        };
        draw_dashed_rounded_rect(
            painter,
            rect.shrink(1.0),
            16.0,
            Stroke::new(1.5, stroke_color),
        );

        // Center content inside the dropzone rect
        let inner_rect = rect.shrink2(Vec2::new(28.0, 24.0));
        let mut child_ui = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(inner_rect)
                .layout(Layout::top_down(Align::Center)),
        );

        child_ui.add_space(16.0);

        // Circular halo + vector PNG/upload glyph
        let (icon_rect, _) = child_ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
        let ip = child_ui.painter();
        let halo = if is_hovering { p.accent } else { p.accent_soft };
        let glyph_color = if is_hovering {
            Color32::WHITE
        } else {
            p.accent
        };
        ip.circle_filled(icon_rect.center(), 30.0, halo);

        // Minimalist image frame + downward arrow inside halo
        let ic = icon_rect.center();
        let frame_rect = Rect::from_center_size(ic, Vec2::new(28.0, 22.0));
        ip.rect_stroke(
            frame_rect,
            CornerRadius::same(4),
            Stroke::new(2.0, glyph_color),
            StrokeKind::Middle,
        );
        // Little sun dot + mountain polyline
        ip.circle_filled(
            Pos2::new(frame_rect.left() + 8.0, frame_rect.top() + 7.0),
            2.3,
            glyph_color,
        );
        ip.add(Shape::line(
            vec![
                Pos2::new(frame_rect.left() + 4.0, frame_rect.bottom() - 4.0),
                Pos2::new(frame_rect.left() + 12.0, frame_rect.bottom() - 12.0),
                Pos2::new(frame_rect.left() + 18.0, frame_rect.bottom() - 7.0),
                Pos2::new(frame_rect.right() - 6.0, frame_rect.bottom() - 13.0),
                Pos2::new(frame_rect.right() - 3.0, frame_rect.bottom() - 4.0),
            ],
            Stroke::new(1.8, glyph_color),
        ));

        child_ui.add_space(16.0);
        child_ui.label(
            RichText::new(if is_hovering {
                "松开鼠标，立即加入优化队列"
            } else {
                "将 PNG 图片或文件夹拖放到此处"
            })
            .size(16.5)
            .strong()
            .color(p.text_primary),
        );

        child_ui.add_space(6.0);
        child_ui.label(
            RichText::new("纯无损压缩 · 支持多文件、嵌套目录递归扫描与 APNG · 安全原子替换")
                .size(12.5)
                .color(p.text_secondary),
        );

        child_ui.add_space(22.0);
        child_ui.horizontal(|ui| {
            let total_btn_w = 224.0;
            let pad = ((ui.available_width() - total_btn_w) * 0.5).max(0.0);
            ui.add_space(pad);
            if ui
                .add(
                    egui::Button::new(RichText::new("选择 PNG 文件").color(p.accent_text).strong())
                        .fill(p.accent)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(112.0, 34.0)),
                )
                .clicked()
            {
                action = HeroAction::PickFiles;
            }
            ui.add_space(8.0);
            if ui
                .add(
                    egui::Button::new(RichText::new("选择文件夹").color(p.text_primary))
                        .fill(p.surface)
                        .stroke(Stroke::new(1.0, p.border_strong))
                        .corner_radius(CornerRadius::same(8))
                        .min_size(Vec2::new(104.0, 34.0)),
                )
                .clicked()
            {
                action = HeroAction::PickFolder;
            }
        });
    });

    action
}

/// Full-window translucent overlay displayed while dragging files over an active queue.
pub fn drag_hover_overlay(ctx: &egui::Context, hovered_count: usize, p: Palette) {
    let screen = ctx.content_rect();
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("oxislim_drop_overlay"),
    ));

    painter.rect_filled(screen, CornerRadius::ZERO, p.drop_overlay);
    draw_dashed_rounded_rect(
        &painter,
        screen.shrink(14.0),
        14.0,
        Stroke::new(2.0, p.accent),
    );

    let pill_rect = Rect::from_center_size(screen.center(), Vec2::new(320.0, 56.0));
    painter.rect_filled(pill_rect, CornerRadius::same(14), p.surface);
    painter.rect_stroke(
        pill_rect,
        CornerRadius::same(14),
        Stroke::new(1.5, p.accent),
        StrokeKind::Inside,
    );
    let label = if hovered_count > 0 {
        format!("松开鼠标，添加 {hovered_count} 个项目到队列")
    } else {
        "松开鼠标，添加到 PNG 优化队列".to_string()
    };
    painter.text(
        pill_rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(14.5),
        p.accent,
    );
}

/// Draws a clean dashed border along the edges of a rounded rectangle.
fn draw_dashed_rounded_rect(painter: &egui::Painter, rect: Rect, radius: f32, stroke: Stroke) {
    let dash = 8.0;
    let gap = 6.0;
    let r = radius.min(rect.width() * 0.5).min(rect.height() * 0.5);

    let edges = [
        (
            Pos2::new(rect.left() + r, rect.top()),
            Pos2::new(rect.right() - r, rect.top()),
        ),
        (
            Pos2::new(rect.right(), rect.top() + r),
            Pos2::new(rect.right(), rect.bottom() - r),
        ),
        (
            Pos2::new(rect.right() - r, rect.bottom()),
            Pos2::new(rect.left() + r, rect.bottom()),
        ),
        (
            Pos2::new(rect.left(), rect.bottom() - r),
            Pos2::new(rect.left(), rect.top() + r),
        ),
    ];

    for (start, end) in edges {
        let delta = end - start;
        let len = delta.length();
        if len <= 0.1 {
            continue;
        }
        let dir = delta / len;
        let mut t = 0.0;
        while t < len {
            let seg_end = (t + dash).min(len);
            painter.line_segment([start + dir * t, start + dir * seg_end], stroke);
            t += dash + gap;
        }
    }

    // Subtle corner arcs approximated by short segments
    let corners = [
        (
            Pos2::new(rect.right() - r, rect.top() + r),
            -std::f32::consts::FRAC_PI_2,
            0.0,
        ),
        (
            Pos2::new(rect.right() - r, rect.bottom() - r),
            0.0,
            std::f32::consts::FRAC_PI_2,
        ),
        (
            Pos2::new(rect.left() + r, rect.bottom() - r),
            std::f32::consts::FRAC_PI_2,
            std::f32::consts::PI,
        ),
        (
            Pos2::new(rect.left() + r, rect.top() + r),
            std::f32::consts::PI,
            3.0 * std::f32::consts::FRAC_PI_2,
        ),
    ];
    for (center, a0, a1) in corners {
        let steps = 6;
        let pts: Vec<Pos2> = (0..=steps)
            .map(|i| {
                let a = a0 + (a1 - a0) * (i as f32 / steps as f32);
                Pos2::new(center.x + r * a.cos(), center.y + r * a.sin())
            })
            .collect();
        painter.add(Shape::line(pts, stroke));
    }
}
