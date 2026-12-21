use super::{OxiSlimApp, QueueItem};
use crate::theme::apply_theme;
use crate::widgets::{secondary_button, status_pill, subtle_button};
use egui::{Align, Frame, Layout, Margin, RichText, Stroke, Ui, Vec2};
use oxislim_core::{CompressionMode, ThemePreference};

impl OxiSlimApp {
    pub(super) fn render_header(&mut self, ui: &mut Ui) {
        let p = self.palette;
        let ctx = ui.ctx().clone();

        let resp = Frame::new()
            .fill(p.surface)
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Brand cluster
                    ui.add(egui::Image::new((self.brand_icon.id(), Vec2::splat(32.0))));
                    ui.add_space(4.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("OxiSlim")
                                    .size(16.0)
                                    .strong()
                                    .color(p.text_primary),
                            );
                            match self.config.optimize.mode {
                                CompressionMode::Lossless => {
                                    status_pill(ui, "无损 PNG", p.accent, p.accent_soft);
                                }
                                CompressionMode::Lossy => {
                                    status_pill(ui, "有损 PNG", p.warning, p.warning_soft);
                                }
                            }
                        });
                        let subtitle = match self.config.optimize.mode {
                            CompressionMode::Lossless => "基于 OxiPNG · 轻量高速无损压缩",
                            CompressionMode::Lossy => "基于 imagequant + OxiPNG · 高效感知有损压缩",
                        };
                        ui.label(RichText::new(subtitle).size(11.0).color(p.text_muted));
                    });

                    ui.add_space(16.0);

                    // Quick import buttons
                    if secondary_button(ui, "+ 添加文件", p, true)
                        .on_hover_text("添加 PNG / APNG 文件 (Ctrl+O)")
                        .clicked()
                    {
                        self.open_files_dialog(&ctx);
                    }
                    if secondary_button(ui, "+ 添加文件夹", p, true).clicked() {
                        self.open_folder_dialog(&ctx);
                    }

                    let has_done = self.items.iter().any(QueueItem::is_done);
                    if has_done
                        && !self.is_running()
                        && subtle_button(ui, "清理已完成", p, false)
                            .on_hover_text("移除已完成项 (Delete)")
                            .clicked()
                    {
                        self.clear_completed();
                    }

                    if !self.items.is_empty()
                        && !self.is_running()
                        && subtle_button(ui, "清空队列", p, false).clicked()
                    {
                        self.clear_all();
                    }

                    // Right-aligned theme & sidebar controls
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let sidebar_label = if self.config.sidebar_open {
                            "隐藏参数"
                        } else {
                            "展开参数"
                        };
                        if subtle_button(ui, sidebar_label, p, self.config.sidebar_open).clicked() {
                            self.config.sidebar_open = !self.config.sidebar_open;
                            self.mark_config_dirty();
                        }

                        let theme_label = match self.config.theme {
                            ThemePreference::Light => "深色模式",
                            ThemePreference::Dark => "浅色模式",
                        };
                        if subtle_button(ui, theme_label, p, false).clicked() {
                            self.config.theme = match self.config.theme {
                                ThemePreference::Light => ThemePreference::Dark,
                                ThemePreference::Dark => ThemePreference::Light,
                            };
                            self.palette = apply_theme(&ctx, self.config.theme);
                            self.mark_config_dirty();
                        }
                    });
                });
            });

        // Draw only a crisp 1px bottom hairline divider (no outer edge box)
        let rect = resp.response.rect;
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.border));
    }
}
