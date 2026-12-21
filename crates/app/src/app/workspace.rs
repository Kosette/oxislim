use super::{OxiSlimApp, QueueFilter, QueueSort, TaskStatus};
use crate::platform::reveal_in_file_manager;
use crate::widgets::{
    HeroAction, hero_dropzone, kpi_card, savings_indicator, secondary_button, status_pill,
    subtle_button,
};
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, Ui};
use egui_extras::{Column, TableBuilder};
use oxislim_core::{CompressionKind, CompressionMode, OutputMode, format_bytes};

impl OxiSlimApp {
    fn active_policy_summary(&self) -> String {
        let opt = &self.config.optimize;
        let preset = opt.detect_preset().label();
        let zopfli = if opt.use_zopfli { " + Zopfli" } else { "" };
        match opt.mode {
            CompressionMode::Lossless => format!(
                "当前策略：无损 · {preset} (-o {}{zopfli}) · {}",
                opt.level,
                opt.output_mode.label()
            ),
            CompressionMode::Lossy => {
                let lp = opt.lossy.detect_preset().label();
                let q_str = if opt.lossy.fallback_to_lossless {
                    format!("Q{}–{}", opt.lossy.min_quality, opt.lossy.max_quality)
                } else {
                    format!("Q{}", opt.lossy.max_quality)
                };
                format!(
                    "当前策略：有损 · {lp} ({q_str} / {}色) + OxiPNG (-o {}{zopfli}) · {}",
                    opt.lossy.max_colors,
                    opt.level,
                    opt.output_mode.label()
                )
            }
        }
    }

    pub(super) fn render_workspace(&mut self, ui: &mut Ui, is_hovering_files: bool) {
        let p = self.palette;
        let ctx = ui.ctx().clone();

        if self.items.is_empty() {
            let summary = self.active_policy_summary();
            match hero_dropzone(ui, is_hovering_files, &summary, p) {
                HeroAction::PickFiles => self.open_files_dialog(&ctx),
                HeroAction::PickFolder => self.open_folder_dialog(&ctx),
                HeroAction::None => {}
            }
            return;
        }

        // Compute aggregate statistics
        let total_files = self.items.len();
        let done_files = self.items.iter().filter(|i| i.is_done()).count();
        let optimized_files = self
            .items
            .iter()
            .filter(|i| i.status == TaskStatus::Optimized)
            .count();
        let failed_files = self
            .items
            .iter()
            .filter(|i| matches!(i.status, TaskStatus::Failed(_)))
            .count();
        let fallback_files = self.items.iter().filter(|i| i.is_fallback()).count();

        let total_orig: u64 = self.items.iter().map(|i| i.original_size).sum();
        let total_after: u64 = self
            .items
            .iter()
            .map(|i| i.optimized_size.unwrap_or(i.original_size))
            .sum();
        let total_saved = total_orig.saturating_sub(total_after);
        let total_ratio = if total_orig > 0 {
            total_saved as f64 / total_orig as f64
        } else {
            0.0
        };

        ui.add_space(2.0);

        // Responsive KPI Strip: single 4-column aligned row on normal widths, clean 2x2 grid when very narrow.
        let kpi_items = [
            (
                "队列进度",
                format!("{done_files} / {total_files}"),
                p.text_primary,
            ),
            ("原始总大小", format_bytes(total_orig), p.text_primary),
            (
                "当前总大小",
                format_bytes(total_after),
                if total_saved > 0 {
                    p.accent
                } else {
                    p.text_primary
                },
            ),
            (
                "累计节省空间",
                format!(
                    "{} (-{:.1}%)",
                    format_bytes(total_saved),
                    total_ratio * 100.0
                ),
                if total_saved > 0 {
                    p.success
                } else {
                    p.text_secondary
                },
            ),
        ];

        let gap = 10.0;
        let strip_w = ui.available_width();
        if strip_w >= 580.0 {
            let weights = [1.0f32, 1.0, 1.0, 1.45];
            let weight_sum: f32 = weights.iter().sum();
            let usable_w = (strip_w - gap * 3.0).max(320.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                for ((title, val, color), w) in kpi_items.iter().zip(weights) {
                    let card_w = usable_w * (w / weight_sum);
                    kpi_card(ui, title, val, *color, card_w, p);
                }
            });
        } else {
            let half_w = ((strip_w - gap) * 0.5).max(120.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                for pair in kpi_items.chunks(2) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (title, val, color) in pair {
                            kpi_card(ui, title, val, *color, half_w, p);
                        }
                    });
                }
            });
        }

        // Contextual warnings
        if !self.can_start_output() {
            ui.add_space(8.0);
            if let Some(suffix_err) = self.suffix_validation_error() {
                Frame::new()
                    .fill(p.danger_soft)
                    .stroke(Stroke::new(1.0, p.danger))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(format!("输出后缀无效：{suffix_err}"))
                                .size(12.5)
                                .color(p.danger),
                        );
                    });
            } else {
                Frame::new()
                    .fill(p.warning_soft)
                    .stroke(Stroke::new(1.0, p.warning))
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("当前输出策略为「指定目录」，请先选择一个目标文件夹")
                                    .size(12.5)
                                    .color(p.warning),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if secondary_button(ui, "立即选择", p, true).clicked() {
                                    self.open_output_dir_dialog(&ctx);
                                }
                            });
                        });
                    });
            }
        } else if self.config.optimize.mode == CompressionMode::Lossy
            && self.config.optimize.output_mode == OutputMode::Overwrite
            && !self.config.optimize.move_original_to_trash
        {
            ui.add_space(8.0);
            let locked = self.is_running();
            Frame::new()
                .fill(p.warning_soft)
                .stroke(Stroke::new(1.0, p.warning))
                .corner_radius(CornerRadius::same(9))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("有损压缩不可逆，当前策略为直接覆盖原文件")
                                .size(12.2)
                                .color(p.warning),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_enabled_ui(!locked, |ui| {
                                if secondary_button(ui, "改用加后缀", p, !locked).clicked() {
                                    self.config.optimize.output_mode = OutputMode::Suffix;
                                    self.mark_config_dirty();
                                }
                                if secondary_button(ui, "启用回收站", p, !locked).clicked() {
                                    self.config.optimize.move_original_to_trash = true;
                                    self.mark_config_dirty();
                                }
                            });
                        });
                    });
                });
        }

        ui.add_space(8.0);

        // Compact Queue Filter & Sort bar
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let all_label = format!("全部 ({total_files})");
            if subtle_button(ui, &all_label, p, self.queue_filter == QueueFilter::All).clicked() {
                self.queue_filter = QueueFilter::All;
            }
            let opt_label = if optimized_files > 0 {
                format!("已优化 ({optimized_files})")
            } else {
                "已优化".to_string()
            };
            if subtle_button(
                ui,
                &opt_label,
                p,
                self.queue_filter == QueueFilter::Optimized,
            )
            .clicked()
            {
                self.queue_filter = QueueFilter::Optimized;
            }
            if failed_files > 0 || self.queue_filter == QueueFilter::Failed {
                let fail_label = format!("失败 ({failed_files})");
                if subtle_button(ui, &fail_label, p, self.queue_filter == QueueFilter::Failed)
                    .clicked()
                {
                    self.queue_filter = QueueFilter::Failed;
                }
            }
            if fallback_files > 0 || self.queue_filter == QueueFilter::Fallback {
                let fb_label = format!("已回退 ({fallback_files})");
                if subtle_button(ui, &fb_label, p, self.queue_filter == QueueFilter::Fallback)
                    .clicked()
                {
                    self.queue_filter = QueueFilter::Fallback;
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                if subtle_button(
                    ui,
                    "按节省率",
                    p,
                    self.queue_sort == QueueSort::SavedRatioDesc,
                )
                .clicked()
                {
                    self.queue_sort = QueueSort::SavedRatioDesc;
                }
                if subtle_button(
                    ui,
                    "按原体积",
                    p,
                    self.queue_sort == QueueSort::OriginalSizeDesc,
                )
                .clicked()
                {
                    self.queue_sort = QueueSort::OriginalSizeDesc;
                }
                if subtle_button(ui, "默认顺序", p, self.queue_sort == QueueSort::Default).clicked()
                {
                    self.queue_sort = QueueSort::Default;
                }
                ui.label(RichText::new("排序：").size(11.5).color(p.text_muted));
            });
        });

        ui.add_space(6.0);

        // Compute filtered + sorted row indices without copying QueueItems.
        let mut visible_indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| match self.queue_filter {
                QueueFilter::All => true,
                QueueFilter::Optimized => item.status == TaskStatus::Optimized,
                QueueFilter::Failed => matches!(item.status, TaskStatus::Failed(_)),
                QueueFilter::Fallback => item.is_fallback(),
            })
            .map(|(idx, _)| idx)
            .collect();

        match self.queue_sort {
            QueueSort::Default => {}
            QueueSort::OriginalSizeDesc => {
                visible_indices.sort_by(|&a, &b| {
                    self.items[b]
                        .original_size
                        .cmp(&self.items[a].original_size)
                });
            }
            QueueSort::SavedRatioDesc => {
                visible_indices.sort_by(|&a, &b| {
                    self.items[b]
                        .saved_ratio()
                        .total_cmp(&self.items[a].saved_ratio())
                });
            }
        }

        // Virtual-scrolled file queue card
        let mut remove_idx: Option<usize> = None;
        let running = self.is_running();

        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.border))
            .corner_radius(CornerRadius::same(11))
            .inner_margin(Margin::symmetric(0, 6))
            .show(ui, |ui| {
                // TableBuilder's min/max scroll heights apply only to the scrollable body below
                // the header, so subtract header height, cell margins, and header line to keep
                // the last row and card bottom border completely above the footer bar.
                let header_h = 28.0;
                let table_style = &ui.visuals().table;
                let header_overhead = header_h
                    + table_style.cell_margin.sum().y
                    + table_style.header_stroke.width
                    + 4.0;
                let body_height = (ui.available_height() - header_overhead).max(120.0);
                TableBuilder::new(ui)
                    .striped(false)
                    .resizable(false)
                    .cell_layout(Layout::left_to_right(Align::Center))
                    .min_scrolled_height(body_height)
                    .max_scroll_height(body_height)
                    .column(Column::remainder().at_least(180.0).clip(true))
                    .column(Column::exact(84.0))
                    .column(Column::exact(156.0))
                    .column(Column::exact(112.0))
                    .column(Column::exact(76.0))
                    .header(header_h, |mut header| {
                        let titles = ["  文件", "状态", "体积变化", "节省", "操作"];
                        for t in titles {
                            header.col(|ui| {
                                ui.label(RichText::new(t).size(11.5).strong().color(p.text_muted));
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(46.0, visible_indices.len(), |mut row| {
                            let idx = visible_indices[row.index()];
                            let item = &self.items[idx];

                            // Col 0: File name + parent & PNG metadata + compression kind
                            row.col(|ui| {
                                ui.add_space(10.0);
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = 1.0;
                                    let name_resp = ui.label(
                                        RichText::new(&item.file_name)
                                            .size(13.0)
                                            .strong()
                                            .color(p.text_primary),
                                    );
                                    let mut sub = item.parent_hint.clone();
                                    if let Some(meta) = &item.metadata {
                                        let apng = if meta.is_apng { " · APNG" } else { "" };
                                        let m_str = format!(
                                            "{}×{} · {}{}",
                                            meta.width, meta.height, meta.color_type, apng
                                        );
                                        if sub.is_empty() {
                                            sub = m_str;
                                        } else {
                                            sub = format!("{sub} · {m_str}");
                                        }
                                    }
                                    if let Some(kind) = item.compression_kind
                                        && kind != CompressionKind::Lossless
                                    {
                                        let label = kind.short_label();
                                        if sub.is_empty() {
                                            sub = label;
                                        } else {
                                            sub = format!("{sub} · {label}");
                                        }
                                    }
                                    if let Some(elapsed) = item.elapsed {
                                        if sub.is_empty() {
                                            sub = format!("{:.2}s", elapsed.as_secs_f32());
                                        } else {
                                            sub = format!("{sub} · {:.2}s", elapsed.as_secs_f32());
                                        }
                                    }
                                    ui.label(RichText::new(sub).size(11.0).color(p.text_muted));

                                    if name_resp.hovered() {
                                        name_resp.on_hover_text(item.path.display().to_string());
                                    }
                                });
                            });

                            // Col 1: Status pill
                            row.col(|ui| match &item.status {
                                TaskStatus::Pending => {
                                    status_pill(ui, "等待中", p.text_secondary, p.surface_subtle);
                                }
                                TaskStatus::Running => {
                                    status_pill(ui, "压缩中", p.accent, p.accent_soft);
                                }
                                TaskStatus::Optimized => {
                                    status_pill(ui, "已优化", p.success, p.success_soft);
                                }
                                TaskStatus::AlreadyOptimal => {
                                    status_pill(ui, "已最优", p.text_secondary, p.surface_subtle);
                                }
                                TaskStatus::Cancelled => {
                                    status_pill(ui, "已取消", p.warning, p.warning_soft);
                                }
                                TaskStatus::Failed(err) => {
                                    let resp = ui
                                        .horizontal(|ui| {
                                            status_pill(ui, "失败", p.danger, p.danger_soft);
                                        })
                                        .response;
                                    resp.on_hover_text(err);
                                }
                            });

                            // Col 2: Size delta
                            row.col(|ui| {
                                if let Some(opt) = item.optimized_size {
                                    if opt < item.original_size {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} → {}",
                                                format_bytes(item.original_size),
                                                format_bytes(opt)
                                            ))
                                            .monospace()
                                            .size(12.0)
                                            .color(p.text_primary),
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new(format_bytes(item.original_size))
                                                .monospace()
                                                .size(12.0)
                                                .color(p.text_secondary),
                                        );
                                    }
                                } else {
                                    ui.label(
                                        RichText::new(format_bytes(item.original_size))
                                            .monospace()
                                            .size(12.0)
                                            .color(p.text_muted),
                                    );
                                }
                            });

                            // Col 3: Savings bar + percentage
                            row.col(|ui| match item.status {
                                TaskStatus::Optimized => {
                                    savings_indicator(ui, item.saved_ratio(), p);
                                }
                                TaskStatus::AlreadyOptimal => {
                                    ui.label(
                                        RichText::new("0.0%")
                                            .monospace()
                                            .size(12.0)
                                            .color(p.text_muted),
                                    );
                                }
                                TaskStatus::Running => {
                                    ui.spinner();
                                }
                                _ => {
                                    ui.label(RichText::new("—").color(p.text_muted));
                                }
                            });

                            // Col 4: Row actions
                            row.col(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                let target =
                                    item.output_path.as_deref().unwrap_or(item.path.as_path());
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("定位")
                                                .size(11.5)
                                                .color(p.text_secondary),
                                        )
                                        .fill(p.surface_subtle)
                                        .stroke(Stroke::NONE)
                                        .corner_radius(CornerRadius::same(6)),
                                    )
                                    .on_hover_text("在文件管理器中定位")
                                    .clicked()
                                {
                                    reveal_in_file_manager(target);
                                }

                                if !running
                                    && ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new("×").size(13.0).color(p.text_muted),
                                            )
                                            .fill(egui::Color32::TRANSPARENT)
                                            .stroke(Stroke::NONE)
                                            .corner_radius(CornerRadius::same(6)),
                                        )
                                        .on_hover_text("从队列移除")
                                        .clicked()
                                {
                                    remove_idx = Some(idx);
                                }
                            });
                        });
                    });
            });

        if let Some(idx) = remove_idx {
            self.remove_item(idx);
        }
    }
}
