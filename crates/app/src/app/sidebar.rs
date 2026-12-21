use super::OxiSlimApp;
use crate::platform::open_directory;
use crate::widgets::{
    card_frame, secondary_button, segmented_control, setting_toggle_row, status_pill,
    styled_slider_u8, styled_slider_usize, subtle_button,
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, TextEdit, Ui, Vec2};
use oxislim_core::{
    AppConfig, CompressionMode, InterlaceMode, LossyPreset, OutputMode, Preset, StripMode,
    validate_suffix,
};

impl OxiSlimApp {
    pub(super) fn render_sidebar(&mut self, ui: &mut Ui) {
        let p = self.palette;
        let ctx = ui.ctx().clone();
        let locked = self.is_running();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.add_enabled_ui(!locked, |ui| {
                    // Card 0: Top-level Compression Mode Switch (Lossless vs Lossy)
                    card_frame(p).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("压缩模式")
                                    .size(13.5)
                                    .strong()
                                    .color(p.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                match self.config.optimize.mode {
                                    CompressionMode::Lossless => {
                                        status_pill(ui, "像素无损", p.accent, p.accent_soft);
                                    }
                                    CompressionMode::Lossy => {
                                        status_pill(ui, "感知有损", p.warning, p.warning_soft);
                                    }
                                }
                            });
                        });

                        ui.add_space(5.0);
                        let mode_opts = [
                            (CompressionMode::Lossless, "无损模式"),
                            (CompressionMode::Lossy, "有损模式"),
                        ];
                        if segmented_control(ui, &mut self.config.optimize.mode, &mode_opts, p) {
                            self.mark_config_dirty();
                        }

                        ui.add_space(4.0);
                        let mode_hint = match self.config.optimize.mode {
                            CompressionMode::Lossless => "100% 像素级无损，仅重压缩与清理冗余块",
                            CompressionMode::Lossy => {
                                "imagequant 调色板量化 + OxiPNG 二次压缩，通常省 50%–80%"
                            }
                        };
                        ui.label(RichText::new(mode_hint).size(11.2).color(p.text_secondary));
                    });

                    // Conditional Card: Lossy Quantization Settings (only in Lossy mode)
                    if self.config.optimize.mode == CompressionMode::Lossy {
                        ui.add_space(8.0);
                        self.render_lossy_card(ui);
                    }

                    ui.add_space(8.0);

                    // Card 1: OxiPNG Presets
                    card_frame(p).show(ui, |ui| {
                        let active_preset = self.config.optimize.detect_preset();
                        ui.horizontal(|ui| {
                            let preset_title = match self.config.optimize.mode {
                                CompressionMode::Lossless => "优化预设",
                                CompressionMode::Lossy => "OxiPNG 二次无损预设",
                            };
                            ui.label(
                                RichText::new(preset_title)
                                    .size(13.5)
                                    .strong()
                                    .color(p.text_primary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if active_preset == Preset::Custom {
                                    status_pill(ui, "自定义", p.warning, p.warning_soft);
                                } else {
                                    status_pill(ui, active_preset.label(), p.accent, p.accent_soft);
                                }
                            });
                        });

                        ui.add_space(4.0);
                        let mut selected = active_preset;
                        let preset_opts = [
                            (Preset::Fast, "极速"),
                            (Preset::Balanced, "均衡"),
                            (Preset::High, "高压缩"),
                            (Preset::Max, "极限"),
                        ];
                        if segmented_control(ui, &mut selected, &preset_opts, p) {
                            self.config.optimize.apply_preset(selected);
                            self.mark_config_dirty();
                        }

                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(active_preset.description())
                                .size(11.2)
                                .color(p.text_secondary),
                        );
                    });

                    ui.add_space(8.0);

                    // Card 2: Common OxiPNG Parameters
                    self.render_oxipng_params_card(ui);

                    ui.add_space(8.0);

                    // Card 3: Output Strategy
                    self.render_output_strategy_card(ui, &ctx);
                });

                // Compact config location & portable mode footer row
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    let mode_label = if AppConfig::is_portable() {
                        "便携模式"
                    } else {
                        "标准配置"
                    };
                    status_pill(ui, mode_label, p.text_secondary, p.surface_subtle);

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let cfg_dir = AppConfig::config_dir();
                        let hover_hint = AppConfig::config_path()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default();
                        let btn = ui
                            .add_enabled(
                                cfg_dir.is_some(),
                                egui::Button::new(
                                    RichText::new("打开配置目录")
                                        .size(11.5)
                                        .color(p.text_secondary),
                                )
                                .fill(egui::Color32::TRANSPARENT)
                                .stroke(Stroke::new(1.0, p.border))
                                .corner_radius(CornerRadius::same(7))
                                .min_size(Vec2::new(0.0, 24.0)),
                            )
                            .on_hover_text(hover_hint);
                        if btn.clicked()
                            && let Some(dir) = cfg_dir
                        {
                            let _ = std::fs::create_dir_all(&dir);
                            open_directory(&dir);
                        }
                    });
                });

                ui.add_space(8.0);
            });
    }

    fn render_lossy_card(&mut self, ui: &mut Ui) {
        let p = self.palette;
        card_frame(p).show(ui, |ui| {
            let active_lossy = self.config.optimize.lossy.detect_preset();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("有损量化参数")
                        .size(13.5)
                        .strong()
                        .color(p.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    status_pill(ui, active_lossy.label(), p.warning, p.warning_soft);
                });
            });

            ui.add_space(4.0);
            let mut selected_lossy = active_lossy;
            let lossy_opts = [
                (LossyPreset::HighQuality, "高画质"),
                (LossyPreset::Balanced, "推荐平衡"),
                (LossyPreset::SmallSize, "极致瘦身"),
            ];
            if segmented_control(ui, &mut selected_lossy, &lossy_opts, p) {
                self.config.optimize.lossy.apply_preset(selected_lossy);
                self.mark_config_dirty();
            }

            ui.add_space(4.0);
            ui.label(
                RichText::new(active_lossy.description())
                    .size(11.2)
                    .color(p.text_secondary),
            );

            ui.add_space(6.0);
            // Target max quality (10..=100)
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("目标质量上限")
                        .size(12.5)
                        .color(p.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{}", self.config.optimize.lossy.max_quality))
                            .monospace()
                            .size(12.0)
                            .strong()
                            .color(p.accent),
                    );
                });
            });
            if styled_slider_u8(
                ui,
                &mut self.config.optimize.lossy.max_quality,
                10,
                100,
                false,
                p,
            ) {
                if self.config.optimize.lossy.min_quality > self.config.optimize.lossy.max_quality {
                    self.config.optimize.lossy.min_quality = self.config.optimize.lossy.max_quality;
                }
                self.mark_config_dirty();
            }

            // Min quality floor (shown when fallback protection is enabled)
            if self.config.optimize.lossy.fallback_to_lossless {
                ui.add_space(3.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("最低画质下限")
                            .size(12.5)
                            .color(p.text_primary),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{}", self.config.optimize.lossy.min_quality))
                                .monospace()
                                .size(12.0)
                                .strong()
                                .color(p.accent),
                        );
                    });
                });
                if styled_slider_u8(
                    ui,
                    &mut self.config.optimize.lossy.min_quality,
                    0,
                    100,
                    false,
                    p,
                ) {
                    if self.config.optimize.lossy.max_quality
                        < self.config.optimize.lossy.min_quality
                    {
                        self.config.optimize.lossy.max_quality =
                            self.config.optimize.lossy.min_quality.max(10);
                    }
                    self.mark_config_dirty();
                }
            }

            // Max palette colors (2..=256)
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("最大调色板色数")
                        .size(12.5)
                        .color(p.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{} 色", self.config.optimize.lossy.max_colors))
                            .monospace()
                            .size(12.0)
                            .strong()
                            .color(p.accent),
                    );
                });
            });
            let mut max_colors = usize::from(self.config.optimize.lossy.max_colors);
            if styled_slider_usize(ui, &mut max_colors, 2, 256, false, p) {
                self.config.optimize.lossy.max_colors = max_colors as u16;
                self.mark_config_dirty();
            }

            // Dithering strength (0..=100%)
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("抖动平滑强度")
                        .size(12.5)
                        .color(p.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(
                        RichText::new(format!("{}%", self.config.optimize.lossy.dithering))
                            .monospace()
                            .size(12.0)
                            .strong()
                            .color(p.accent),
                    );
                });
            });
            if styled_slider_u8(
                ui,
                &mut self.config.optimize.lossy.dithering,
                0,
                100,
                false,
                p,
            ) {
                self.mark_config_dirty();
            }

            // Quantization speed (1..=10)
            ui.add_space(3.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("量化速度档位")
                        .size(12.5)
                        .color(p.text_primary),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let sp = self.config.optimize.lossy.speed;
                    let tag = match sp {
                        1 => "1 最精细",
                        2..=4 => "推荐均衡",
                        5..=7 => "较快",
                        _ => "极速",
                    };
                    ui.label(
                        RichText::new(format!("{sp} · {tag}"))
                            .monospace()
                            .size(11.8)
                            .strong()
                            .color(p.accent),
                    );
                });
            });
            if styled_slider_u8(ui, &mut self.config.optimize.lossy.speed, 1, 10, true, p) {
                self.mark_config_dirty();
            }

            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            if setting_toggle_row(
                ui,
                "画质不达标自动回退无损",
                "低于下限时改用纯无损，避免糊图；APNG 自动保护",
                &mut self.config.optimize.lossy.fallback_to_lossless,
                p,
            ) {
                self.mark_config_dirty();
            }
        });
    }

    fn render_oxipng_params_card(&mut self, ui: &mut Ui) {
        let p = self.palette;
        card_frame(p).show(ui, |ui| {
            ui.label(
                RichText::new("OxiPNG 压缩参数")
                    .size(13.5)
                    .strong()
                    .color(p.text_primary),
            );
            ui.add_space(6.0);

            // Optimization level 0..=6
            ui.horizontal(|ui| {
                ui.label(RichText::new("压缩强度").size(12.8).color(p.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let lvl = self.config.optimize.level;
                    let tag = match lvl {
                        0 => "Lv.0 最快",
                        1 => "Lv.1 极速",
                        2 => "Lv.2 推荐",
                        3 => "Lv.3 较强",
                        4 => "Lv.4 高压",
                        5 => "Lv.5 深度",
                        _ => "Lv.6 最高",
                    };
                    ui.label(
                        RichText::new(tag)
                            .monospace()
                            .size(12.0)
                            .strong()
                            .color(p.accent),
                    );
                });
            });
            if styled_slider_u8(ui, &mut self.config.optimize.level, 0, 6, true, p) {
                // Mirror oxipng CLI convention: levels 5-6 turn off fast evaluation by default.
                self.config.optimize.fast_evaluation = self.config.optimize.level < 5;
                self.mark_config_dirty();
            }

            ui.add_space(5.0);
            ui.label(
                RichText::new("元数据清理")
                    .size(12.0)
                    .color(p.text_secondary),
            );
            let strip_opts = [
                (StripMode::None, "保留"),
                (StripMode::Safe, "安全清理"),
                (StripMode::All, "全部清理"),
            ];
            if segmented_control(ui, &mut self.config.optimize.strip, &strip_opts, p) {
                self.mark_config_dirty();
            }

            ui.add_space(5.0);
            ui.label(
                RichText::new("交错模式 (Adam7)")
                    .size(12.0)
                    .color(p.text_secondary),
            );
            let interlace_opts = [
                (InterlaceMode::Keep, "保持"),
                (InterlaceMode::Strip, "移除交错"),
                (InterlaceMode::Enable, "启用"),
            ];
            if segmented_control(ui, &mut self.config.optimize.interlace, &interlace_opts, p) {
                self.mark_config_dirty();
            }

            ui.add_space(7.0);
            ui.separator();
            ui.add_space(4.0);

            if setting_toggle_row(
                ui,
                "透明像素优化 (--alpha)",
                "清理全透明像素隐藏 RGB，视觉无损",
                &mut self.config.optimize.optimize_alpha,
                p,
            ) {
                self.mark_config_dirty();
            }

            ui.add_space(4.0);
            if setting_toggle_row(
                ui,
                "Zopfli 极限压缩",
                "进一步压榨体积，但耗时显著增加",
                &mut self.config.optimize.use_zopfli,
                p,
            ) {
                self.mark_config_dirty();
            }

            if self.config.optimize.use_zopfli {
                ui.add_space(3.0);
                Frame::new()
                    .fill(p.surface_subtle)
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Zopfli 迭代次数")
                                    .size(12.0)
                                    .color(p.text_secondary),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{}",
                                        self.config.optimize.zopfli_iterations
                                    ))
                                    .monospace()
                                    .strong()
                                    .color(p.accent),
                                );
                            });
                        });
                        if styled_slider_u8(
                            ui,
                            &mut self.config.optimize.zopfli_iterations,
                            5,
                            50,
                            false,
                            p,
                        ) {
                            self.mark_config_dirty();
                        }
                    });
            }

            ui.add_space(4.0);
            if setting_toggle_row(
                ui,
                "保留文件时间戳",
                "保持原创建、修改与访问时间",
                &mut self.config.optimize.preserve_mtime,
                p,
            ) {
                self.mark_config_dirty();
            }

            ui.add_space(5.0);
            egui::CollapsingHeader::new(
                RichText::new("高级无损变换与并发")
                    .size(12.0)
                    .color(p.text_secondary),
            )
            .default_open(false)
            .show(ui, |ui| {
                ui.add_space(4.0);
                if setting_toggle_row(
                    ui,
                    "位深降级",
                    "允许 16-bit/8-bit 无损降级",
                    &mut self.config.optimize.bit_depth_reduction,
                    p,
                ) {
                    self.mark_config_dirty();
                }
                if setting_toggle_row(
                    ui,
                    "色彩类型降级",
                    "如无透明 RGBA 自动转 RGB",
                    &mut self.config.optimize.color_type_reduction,
                    p,
                ) {
                    self.mark_config_dirty();
                }
                if setting_toggle_row(
                    ui,
                    "调色板精简",
                    "颜色数 ≤256 自动转索引色",
                    &mut self.config.optimize.palette_reduction,
                    p,
                ) {
                    self.mark_config_dirty();
                }
                if setting_toggle_row(
                    ui,
                    "灰度降级",
                    "纯灰图像自动转灰度通道",
                    &mut self.config.optimize.grayscale_reduction,
                    p,
                ) {
                    self.mark_config_dirty();
                }
                if setting_toggle_row(
                    ui,
                    "快速滤波器评估",
                    "跳过全量遍历，显著加速",
                    &mut self.config.optimize.fast_evaluation,
                    p,
                ) {
                    self.mark_config_dirty();
                }

                ui.add_space(6.0);
                let max_cpus = std::thread::available_parallelism()
                    .map(|n| n.get())
                    .unwrap_or(4);
                let eff = self.config.optimize.effective_threads();
                ui.horizontal(|ui| {
                    ui.label(RichText::new("并发线程数").size(12.5).color(p.text_primary));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let lbl = if self.config.optimize.threads == 0 {
                            format!("自动 ({eff} 核)")
                        } else {
                            format!("{eff} 核")
                        };
                        ui.label(RichText::new(lbl).monospace().size(12.0).color(p.accent));
                    });
                });
                if styled_slider_usize(
                    ui,
                    &mut self.config.optimize.threads,
                    0,
                    max_cpus,
                    max_cpus <= 12,
                    p,
                ) {
                    self.mark_config_dirty();
                }
            });
        });
    }

    fn render_output_strategy_card(&mut self, ui: &mut Ui, ctx: &egui::Context) {
        let p = self.palette;
        card_frame(p).show(ui, |ui| {
            ui.label(
                RichText::new("输出策略")
                    .size(13.5)
                    .strong()
                    .color(p.text_primary),
            );
            ui.add_space(5.0);

            let mode_opts = [
                (OutputMode::Overwrite, "安全覆盖"),
                (OutputMode::Suffix, "加后缀"),
                (OutputMode::Directory, "指定目录"),
            ];
            if segmented_control(ui, &mut self.config.optimize.output_mode, &mode_opts, p) {
                self.mark_config_dirty();
            }

            ui.add_space(6.0);
            match self.config.optimize.output_mode {
                OutputMode::Overwrite => {
                    if setting_toggle_row(
                        ui,
                        "覆盖前移入回收站",
                        "仅体积变小时替换，否则保留原图",
                        &mut self.config.optimize.move_original_to_trash,
                        p,
                    ) {
                        self.mark_config_dirty();
                    }
                }
                OutputMode::Suffix => {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("文件名后缀")
                                .size(12.5)
                                .color(p.text_secondary),
                        );
                        let resp = ui.add(
                            TextEdit::singleline(&mut self.config.optimize.suffix)
                                .desired_width(120.0)
                                .hint_text("_opt"),
                        );
                        if resp.changed() {
                            self.mark_config_dirty();
                        }
                    });
                    match validate_suffix(&self.config.optimize.suffix) {
                        Ok(preview_suffix) => {
                            ui.label(
                                RichText::new(format!("示例：hero.png → hero{preview_suffix}.png"))
                                    .size(11.0)
                                    .color(p.text_muted),
                            );
                        }
                        Err(err) => {
                            ui.label(RichText::new(err).size(11.0).color(p.danger));
                        }
                    }
                }
                OutputMode::Directory => {
                    ui.horizontal(|ui| {
                        if secondary_button(ui, "选择输出目录", p, true).clicked() {
                            self.open_output_dir_dialog(ctx);
                        }
                        if let Some(dir) = self.config.optimize.output_dir.clone()
                            && subtle_button(ui, "打开", p, false).clicked()
                        {
                            open_directory(&dir);
                        }
                    });
                    if let Some(dir) = &self.config.optimize.output_dir {
                        ui.label(
                            RichText::new(dir.display().to_string())
                                .monospace()
                                .size(11.0)
                                .color(p.text_secondary),
                        );
                    } else {
                        ui.label(
                            RichText::new("尚未选择目标目录")
                                .size(11.5)
                                .color(p.warning),
                        );
                    }
                    ui.add_space(4.0);
                    if setting_toggle_row(
                        ui,
                        "保持子目录结构",
                        "拖入文件夹时保留相对层级",
                        &mut self.config.optimize.preserve_directory_structure,
                        p,
                    ) {
                        self.mark_config_dirty();
                    }
                }
            }
        });
    }
}
