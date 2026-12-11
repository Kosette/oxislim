use crate::fonts::configure_system_fonts;
use crate::platform::{open_directory, reveal_in_file_manager};
use crate::theme::{Palette, apply_theme};
use crate::widgets::{
    HeroAction, card_frame, danger_button, drag_hover_overlay, hero_dropzone, kpi_card,
    primary_button, savings_indicator, secondary_button, segmented_control, setting_toggle_row,
    smooth_progress_bar, status_pill, styled_slider_u8, styled_slider_usize, subtle_button,
    toggle_switch,
};
use crossbeam_channel::{Receiver, Sender, unbounded};
use egui::{Align, CornerRadius, Frame, Layout, Margin, RichText, Stroke, TextEdit, Ui, Vec2};
use egui_extras::{Column, TableBuilder};
use oxislim_core::{
    AppConfig, BatchHandle, DiscoveredFile, InterlaceMode, JobEvent, JobId, JobRequest, OutputMode,
    PngMetadata, Preset, StripMode, ThemePreference, collect_png_files, format_bytes, start_batch,
    validate_suffix,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
enum TaskStatus {
    Pending,
    Running,
    Optimized,
    AlreadyOptimal,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RunScope {
    /// Only run `Pending` and `Cancelled` items.
    PendingOnly,
    /// Only retry `Failed` items.
    RetryFailedOnly,
    /// Re-run every item in the queue.
    RerunAll,
}

#[derive(Debug, Clone)]
struct QueueItem {
    id: JobId,
    path: PathBuf,
    root_dir: Option<PathBuf>,
    file_name: String,
    parent_hint: String,
    original_size: u64,
    optimized_size: Option<u64>,
    output_path: Option<PathBuf>,
    elapsed: Option<Duration>,
    metadata: Option<PngMetadata>,
    status: TaskStatus,
}

impl QueueItem {
    fn saved_bytes(&self) -> u64 {
        match self.optimized_size {
            Some(opt) => self.original_size.saturating_sub(opt),
            None => 0,
        }
    }

    fn saved_ratio(&self) -> f64 {
        if self.original_size == 0 {
            0.0
        } else {
            self.saved_bytes() as f64 / self.original_size as f64
        }
    }

    fn is_done(&self) -> bool {
        matches!(
            self.status,
            TaskStatus::Optimized | TaskStatus::AlreadyOptimal
        )
    }
}

enum DialogMessage {
    ScanCompleted(Option<Vec<DiscoveredFile>>),
    SetOutputDir(PathBuf),
}

pub struct OxiSlimApp {
    config: AppConfig,
    palette: Palette,
    items: Vec<QueueItem>,
    index_by_id: HashMap<JobId, usize>,
    known_paths: HashSet<PathBuf>,
    next_id: JobId,

    active_batch: Option<BatchHandle>,
    batch_started_at: Option<Instant>,
    last_batch_duration: Option<Duration>,
    scanning_tasks: usize,

    dialog_tx: Sender<DialogMessage>,
    dialog_rx: Receiver<DialogMessage>,
    toast: Option<(String, Instant)>,

    // Initial startup paths (from CLI args or dragging onto executable icon)
    startup_paths: Vec<PathBuf>,
    config_dirty: bool,
    brand_icon: egui::TextureHandle,
}

impl OxiSlimApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: AppConfig,
        startup_paths: Vec<PathBuf>,
    ) -> Self {
        configure_system_fonts(&cc.egui_ctx);
        let palette = apply_theme(&cc.egui_ctx, config.theme);
        let (dialog_tx, dialog_rx) = unbounded();
        let brand_image =
            egui::ColorImage::from_rgba_unmultiplied([64, 64], crate::APP_ICON_64_RGBA);
        let brand_icon = cc.egui_ctx.load_texture(
            "oxislim-brand-icon",
            brand_image,
            egui::TextureOptions::LINEAR,
        );

        Self {
            config,
            palette,
            items: Vec::new(),
            index_by_id: HashMap::new(),
            known_paths: HashSet::new(),
            next_id: 1,
            active_batch: None,
            batch_started_at: None,
            last_batch_duration: None,
            scanning_tasks: 0,
            dialog_tx,
            dialog_rx,
            toast: None,
            startup_paths,
            config_dirty: false,
            brand_icon,
        }
    }

    fn is_running(&self) -> bool {
        self.active_batch.is_some()
    }

    fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    /// Scans dropped/selected paths on a background thread so huge nested folders never stall the UI.
    fn ingest_paths(&mut self, raw_paths: Vec<PathBuf>, ctx: &egui::Context) {
        if raw_paths.is_empty() {
            return;
        }
        self.scanning_tasks += 1;
        let tx = self.dialog_tx.clone();
        let repaint = ctx.clone();
        let spawn_res = std::thread::Builder::new()
            .name("oxislim-scanner".to_string())
            .spawn(move || {
                let discovered = collect_png_files(&raw_paths);
                let _ = tx.send(DialogMessage::ScanCompleted(Some(discovered)));
                repaint.request_repaint();
            });
        if spawn_res.is_err() {
            self.scanning_tasks = self.scanning_tasks.saturating_sub(1);
            self.set_toast("启动目录扫描线程失败");
        }
    }

    fn apply_discovered_files(&mut self, discovered: Vec<DiscoveredFile>, ctx: &egui::Context) {
        let mut added = 0usize;

        for file in discovered {
            let key = std::fs::canonicalize(&file.path).unwrap_or_else(|_| file.path.clone());
            if !self.known_paths.insert(key) {
                continue;
            }
            let id = self.next_id;
            self.next_id += 1;

            let file_name = file
                .path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown.png")
                .to_string();

            let parent_hint = file
                .path
                .parent()
                .and_then(|p| p.file_name().or_else(|| p.as_os_str().into()))
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();

            let idx = self.items.len();
            self.items.push(QueueItem {
                id,
                path: file.path,
                root_dir: file.root_dir,
                file_name,
                parent_hint,
                original_size: file.size,
                optimized_size: None,
                output_path: None,
                elapsed: None,
                metadata: None,
                status: TaskStatus::Pending,
            });
            self.index_by_id.insert(id, idx);
            added += 1;
        }

        if added == 0 {
            self.set_toast("未发现新的 PNG / APNG 文件");
        } else {
            self.set_toast(format!("已添加 {added} 个 PNG 文件"));
            if self.config.auto_start_on_drop && !self.is_running() && self.can_start_output() {
                self.launch_batch(ctx, RunScope::PendingOnly);
            }
        }
    }

    fn suffix_validation_error(&self) -> Option<&'static str> {
        if self.config.optimize.output_mode == OutputMode::Suffix {
            validate_suffix(&self.config.optimize.suffix).err()
        } else {
            None
        }
    }

    fn can_start_output(&self) -> bool {
        match self.config.optimize.output_mode {
            OutputMode::Overwrite => true,
            OutputMode::Suffix => validate_suffix(&self.config.optimize.suffix).is_ok(),
            OutputMode::Directory => self.config.optimize.output_dir.is_some(),
        }
    }

    fn launch_batch(&mut self, ctx: &egui::Context, scope: RunScope) {
        if self.is_running() {
            return;
        }
        if let Some(err) = self.suffix_validation_error() {
            self.set_toast(format!("后缀无效：{err}"));
            return;
        }
        if !self.can_start_output() {
            self.set_toast("请先在右侧「输出策略」中选择目标目录");
            return;
        }

        let mut jobs = Vec::new();
        for item in &mut self.items {
            let eligible = match scope {
                RunScope::PendingOnly => {
                    matches!(item.status, TaskStatus::Pending | TaskStatus::Cancelled)
                }
                RunScope::RetryFailedOnly => matches!(item.status, TaskStatus::Failed(_)),
                RunScope::RerunAll => true,
            };
            if eligible {
                item.status = TaskStatus::Pending;
                item.optimized_size = None;
                item.output_path = None;
                item.elapsed = None;
                jobs.push(JobRequest {
                    id: item.id,
                    path: item.path.clone(),
                    root_dir: item.root_dir.clone(),
                });
            }
        }

        if jobs.is_empty() {
            return;
        }

        let repaint_ctx = ctx.clone();
        match start_batch(
            jobs,
            self.config.optimize.clone(),
            Arc::new(move || repaint_ctx.request_repaint()),
        ) {
            Ok(handle) => {
                self.active_batch = Some(handle);
                self.batch_started_at = Some(Instant::now());
                self.last_batch_duration = None;
            }
            Err(err) => {
                self.set_toast(format!("启动压缩任务失败：{err}"));
            }
        }
    }

    fn poll_background(&mut self, ctx: &egui::Context) {
        // Consume initial startup paths once after window creation.
        if !self.startup_paths.is_empty() {
            let paths = std::mem::take(&mut self.startup_paths);
            self.ingest_paths(paths, ctx);
        }

        // Consume non-blocking dialog & background scan messages.
        let mut scanned_batches = Vec::new();
        for msg in self.dialog_rx.try_iter() {
            match msg {
                DialogMessage::ScanCompleted(maybe_files) => {
                    self.scanning_tasks = self.scanning_tasks.saturating_sub(1);
                    if let Some(files) = maybe_files {
                        scanned_batches.push(files);
                    }
                }
                DialogMessage::SetOutputDir(dir) => {
                    self.config.optimize.output_dir = Some(dir);
                    self.config_dirty = true;
                }
            }
        }
        for batch in scanned_batches {
            self.apply_discovered_files(batch, ctx);
        }

        // Drain optimization progress events.
        let mut batch_done = None;
        if let Some(batch) = &self.active_batch {
            for event in batch.try_iter() {
                match event {
                    JobEvent::Started { id } => {
                        if let Some(&idx) = self.index_by_id.get(&id) {
                            self.items[idx].status = TaskStatus::Running;
                        }
                    }
                    JobEvent::Finished { id, outcome } => {
                        if let Some(&idx) = self.index_by_id.get(&id) {
                            let item = &mut self.items[idx];
                            item.original_size = outcome.original_size;
                            item.optimized_size = Some(outcome.optimized_size);
                            item.output_path = Some(outcome.output_path);
                            item.elapsed = Some(outcome.elapsed);
                            item.metadata = outcome.metadata;
                            item.status = if outcome.already_optimal {
                                TaskStatus::AlreadyOptimal
                            } else {
                                TaskStatus::Optimized
                            };
                        }
                    }
                    JobEvent::Failed { id, error } => {
                        if let Some(&idx) = self.index_by_id.get(&id) {
                            self.items[idx].status = TaskStatus::Failed(error);
                        }
                    }
                    JobEvent::Cancelled { id } => {
                        if let Some(&idx) = self.index_by_id.get(&id)
                            && self.items[idx].status == TaskStatus::Pending
                        {
                            self.items[idx].status = TaskStatus::Cancelled;
                        }
                    }
                    JobEvent::BatchCompleted { cancelled } => {
                        batch_done = Some(cancelled);
                    }
                }
            }
        }

        if let Some(cancelled) = batch_done {
            self.active_batch = None;
            if let Some(start) = self.batch_started_at.take() {
                self.last_batch_duration = Some(start.elapsed());
            }
            if cancelled {
                self.set_toast("已停止剩余优化任务");
            } else {
                // If user dropped additional files while the previous batch was running,
                // automatically continue processing them when auto_start_on_drop is enabled.
                let has_pending = self.items.iter().any(|i| i.status == TaskStatus::Pending);
                if self.config.auto_start_on_drop && has_pending && self.can_start_output() {
                    self.launch_batch(ctx, RunScope::PendingOnly);
                } else {
                    self.set_toast("队列优化全部完成");
                }
            }
        }

        // Expire transient toast message after 4 seconds.
        if let Some((_, ts)) = &self.toast
            && ts.elapsed() > Duration::from_secs(4)
        {
            self.toast = None;
        }
    }

    fn open_files_dialog(&mut self, ctx: &egui::Context) {
        let tx = self.dialog_tx.clone();
        let repaint = ctx.clone();
        self.scanning_tasks += 1;
        let _ = std::thread::spawn(move || {
            let discovered = rfd::FileDialog::new()
                .set_title("选择 PNG 图片")
                .add_filter("PNG / APNG 图像", &["png", "apng"])
                .pick_files()
                .map(|files| collect_png_files(&files));
            let _ = tx.send(DialogMessage::ScanCompleted(discovered));
            repaint.request_repaint();
        });
    }

    fn open_folder_dialog(&mut self, ctx: &egui::Context) {
        let tx = self.dialog_tx.clone();
        let repaint = ctx.clone();
        self.scanning_tasks += 1;
        let _ = std::thread::spawn(move || {
            let discovered = rfd::FileDialog::new()
                .set_title("选择包含 PNG 的文件夹")
                .pick_folder()
                .map(|folder| collect_png_files(&[folder]));
            let _ = tx.send(DialogMessage::ScanCompleted(discovered));
            repaint.request_repaint();
        });
    }

    fn open_output_dir_dialog(&self, ctx: &egui::Context) {
        let tx = self.dialog_tx.clone();
        let repaint = ctx.clone();
        std::thread::spawn(move || {
            if let Some(folder) = rfd::FileDialog::new()
                .set_title("选择输出目标文件夹")
                .pick_folder()
            {
                let _ = tx.send(DialogMessage::SetOutputDir(folder));
                repaint.request_repaint();
            }
        });
    }

    fn rebuild_indices(&mut self) {
        self.index_by_id.clear();
        self.known_paths.clear();
        for (i, item) in self.items.iter().enumerate() {
            self.index_by_id.insert(item.id, i);
            let key = std::fs::canonicalize(&item.path).unwrap_or_else(|_| item.path.clone());
            self.known_paths.insert(key);
        }
    }

    fn clear_completed(&mut self) {
        if self.is_running() {
            return;
        }
        self.items.retain(|it| !it.is_done());
        self.rebuild_indices();
    }

    fn clear_all(&mut self) {
        if self.is_running() {
            return;
        }
        self.items.clear();
        self.index_by_id.clear();
        self.known_paths.clear();
        self.last_batch_duration = None;
    }

    fn remove_item(&mut self, idx: usize) {
        if self.is_running() || idx >= self.items.len() {
            return;
        }
        self.items.remove(idx);
        self.rebuild_indices();
    }

    fn capture_window_geometry(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            let vp = i.viewport();
            let maximized = vp.maximized.unwrap_or(false);
            let minimized = vp.minimized.unwrap_or(false);
            if !minimized {
                self.config.window.maximized = maximized;
            }
            if !maximized && !minimized {
                if let Some(inner) = vp.inner_rect
                    && inner.width() >= 640.0
                    && inner.height() >= 420.0
                {
                    self.config.window.width = inner.width();
                    self.config.window.height = inner.height();
                }
                if let Some(outer) = vp.outer_rect
                    && outer.min.x.is_finite()
                    && outer.min.y.is_finite()
                    && outer.min.x > -10000.0
                    && outer.min.y > -10000.0
                {
                    self.config.window.x = Some(outer.min.x);
                    self.config.window.y = Some(outer.min.y);
                }
            }
        });
    }

    fn render_header(&mut self, ui: &mut Ui) {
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
                            status_pill(ui, "无损 PNG", p.accent, p.accent_soft);
                        });
                        ui.label(
                            RichText::new("基于 OxiPNG · 轻量高速无损压缩")
                                .size(11.0)
                                .color(p.text_muted),
                        );
                    });

                    ui.add_space(16.0);

                    // Quick import buttons
                    if secondary_button(ui, "+ 添加文件", p, true).clicked() {
                        self.open_files_dialog(&ctx);
                    }
                    if secondary_button(ui, "+ 添加文件夹", p, true).clicked() {
                        self.open_folder_dialog(&ctx);
                    }

                    let has_done = self.items.iter().any(QueueItem::is_done);
                    if has_done
                        && !self.is_running()
                        && subtle_button(ui, "清理已完成", p, false).clicked()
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
                            self.config_dirty = true;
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
                            self.config_dirty = true;
                        }
                    });
                });
            });

        // Draw only a crisp 1px bottom hairline divider (no outer edge box)
        let rect = resp.response.rect;
        ui.painter()
            .hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.border));
    }

    fn render_sidebar(&mut self, ui: &mut Ui) {
        let p = self.palette;
        let ctx = ui.ctx().clone();
        let locked = self.is_running();

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.add_enabled_ui(!locked, |ui| {
                    // Card 1: Presets
                    card_frame(p).show(ui, |ui| {
                        let active_preset = self.config.optimize.detect_preset();
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("优化预设")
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
                            self.config_dirty = true;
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
                            self.config_dirty = true;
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
                            self.config_dirty = true;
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
                        if segmented_control(
                            ui,
                            &mut self.config.optimize.interlace,
                            &interlace_opts,
                            p,
                        ) {
                            self.config_dirty = true;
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
                            self.config_dirty = true;
                        }

                        ui.add_space(4.0);
                        if setting_toggle_row(
                            ui,
                            "Zopfli 极限压缩",
                            "进一步压榨体积，但耗时显著增加",
                            &mut self.config.optimize.use_zopfli,
                            p,
                        ) {
                            self.config_dirty = true;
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
                                        ui.with_layout(
                                            Layout::right_to_left(Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(format!(
                                                        "{}",
                                                        self.config.optimize.zopfli_iterations
                                                    ))
                                                    .monospace()
                                                    .strong()
                                                    .color(p.accent),
                                                );
                                            },
                                        );
                                    });
                                    if styled_slider_u8(
                                        ui,
                                        &mut self.config.optimize.zopfli_iterations,
                                        5,
                                        50,
                                        false,
                                        p,
                                    ) {
                                        self.config_dirty = true;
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
                            self.config_dirty = true;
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
                                self.config_dirty = true;
                            }
                            if setting_toggle_row(
                                ui,
                                "色彩类型降级",
                                "如无透明 RGBA 自动转 RGB",
                                &mut self.config.optimize.color_type_reduction,
                                p,
                            ) {
                                self.config_dirty = true;
                            }
                            if setting_toggle_row(
                                ui,
                                "调色板精简",
                                "颜色数 ≤256 自动转索引色",
                                &mut self.config.optimize.palette_reduction,
                                p,
                            ) {
                                self.config_dirty = true;
                            }
                            if setting_toggle_row(
                                ui,
                                "灰度降级",
                                "纯灰图像自动转灰度通道",
                                &mut self.config.optimize.grayscale_reduction,
                                p,
                            ) {
                                self.config_dirty = true;
                            }
                            if setting_toggle_row(
                                ui,
                                "快速滤波器评估",
                                "跳过全量遍历，显著加速",
                                &mut self.config.optimize.fast_evaluation,
                                p,
                            ) {
                                self.config_dirty = true;
                            }

                            ui.add_space(6.0);
                            let max_cpus = std::thread::available_parallelism()
                                .map(|n| n.get())
                                .unwrap_or(4);
                            let eff = self.config.optimize.effective_threads();
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("并发线程数").size(12.5).color(p.text_primary),
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    let lbl = if self.config.optimize.threads == 0 {
                                        format!("自动 ({eff} 核)")
                                    } else {
                                        format!("{eff} 核")
                                    };
                                    ui.label(
                                        RichText::new(lbl).monospace().size(12.0).color(p.accent),
                                    );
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
                                self.config_dirty = true;
                            }
                        });
                    });

                    ui.add_space(8.0);

                    // Card 3: Output Strategy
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
                        if segmented_control(
                            ui,
                            &mut self.config.optimize.output_mode,
                            &mode_opts,
                            p,
                        ) {
                            self.config_dirty = true;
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
                                    self.config_dirty = true;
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
                                        self.config_dirty = true;
                                    }
                                });
                                match validate_suffix(&self.config.optimize.suffix) {
                                    Ok(preview_suffix) => {
                                        ui.label(
                                            RichText::new(format!(
                                                "示例：hero.png → hero{preview_suffix}.png"
                                            ))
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
                                    if secondary_button(ui, "选择输出目录", p, true).clicked()
                                    {
                                        self.open_output_dir_dialog(&ctx);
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
                                    self.config_dirty = true;
                                }
                            }
                        }
                    });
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

    fn active_policy_summary(&self) -> String {
        let opt = &self.config.optimize;
        let preset = opt.detect_preset().label();
        let zopfli = if opt.use_zopfli { " + Zopfli" } else { "" };
        format!(
            "当前策略：{preset} (-o {}{zopfli}) · {}",
            opt.level,
            opt.output_mode.label()
        )
    }

    fn render_workspace(&mut self, ui: &mut Ui, is_hovering_files: bool) {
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

        // Contextual warning if Directory mode has no directory selected or Suffix is invalid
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
        }

        ui.add_space(10.0);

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
                        body.rows(46.0, self.items.len(), |mut row| {
                            let idx = row.index();
                            let item = &self.items[idx];

                            // Col 0: File name + parent & PNG metadata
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
                                    if let Some(elapsed) = item.elapsed {
                                        sub = format!("{sub} · {:.2}s", elapsed.as_secs_f32());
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

    fn render_footer(&mut self, ui: &mut Ui) {
        let p = self.palette;
        let ctx = ui.ctx().clone();
        let total = self.items.len();
        let completed = self
            .items
            .iter()
            .filter(|i| {
                matches!(
                    i.status,
                    TaskStatus::Optimized
                        | TaskStatus::AlreadyOptimal
                        | TaskStatus::Failed(_)
                        | TaskStatus::Cancelled
                )
            })
            .count();
        let failed = self
            .items
            .iter()
            .filter(|i| matches!(i.status, TaskStatus::Failed(_)))
            .count();
        let progress = if total == 0 {
            0.0
        } else {
            completed as f32 / total as f32
        };

        let resp = Frame::new()
            .fill(p.surface)
            .inner_margin(Margin::symmetric(16, 10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    // Left: progress bar + status/toast
                    if total > 0 {
                        smooth_progress_bar(ui, progress, self.is_running(), p);
                        ui.add_space(6.0);
                    }

                    let status_text = if self.is_running() {
                        let secs = self
                            .batch_started_at
                            .map(|t| t.elapsed().as_secs_f32())
                            .unwrap_or(0.0);
                        format!("正在优化 {completed} / {total} · {secs:.1}s")
                    } else if self.scanning_tasks > 0 {
                        "正在后台扫描 PNG 文件...".to_string()
                    } else if let Some((msg, _)) = &self.toast {
                        msg.clone()
                    } else if total == 0 {
                        "拖入 PNG / APNG 文件或文件夹即可开始".to_string()
                    } else if let Some(dur) = self.last_batch_duration {
                        format!(
                            "已完成 {completed} / {total} · 总耗时 {:.2}s",
                            dur.as_secs_f32()
                        )
                    } else {
                        format!("队列中共有 {total} 个文件待优化")
                    };
                    ui.label(
                        RichText::new(status_text)
                            .size(12.5)
                            .color(p.text_secondary),
                    );

                    // Right: auto-start toggle + Retry + Primary Start/Stop CTA
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if self.is_running() {
                            if danger_button(ui, "停止优化", p).clicked()
                                && let Some(batch) = &self.active_batch
                            {
                                batch.cancel();
                            }
                        } else {
                            let can_run = !self.items.is_empty() && self.can_start_output();
                            let has_pending = self.items.iter().any(|i| {
                                matches!(i.status, TaskStatus::Pending | TaskStatus::Cancelled)
                            });
                            let (cta_label, scope) = if has_pending || self.items.is_empty() {
                                ("开始优化", RunScope::PendingOnly)
                            } else {
                                ("重新优化", RunScope::RerunAll)
                            };
                            if primary_button(ui, cta_label, p, can_run).clicked() {
                                self.launch_batch(&ctx, scope);
                            }

                            if failed > 0
                                && secondary_button(
                                    ui,
                                    &format!("重试失败 ({failed})"),
                                    p,
                                    self.can_start_output(),
                                )
                                .clicked()
                            {
                                self.launch_batch(&ctx, RunScope::RetryFailedOnly);
                            }
                        }

                        ui.add_space(10.0);
                        if toggle_switch(ui, &mut self.config.auto_start_on_drop, p).changed() {
                            self.config_dirty = true;
                        }
                        ui.label(
                            RichText::new("拖入自动开始")
                                .size(12.0)
                                .color(p.text_secondary),
                        );
                    });
                });
            });

        // Draw only a crisp 1px top hairline divider (no outer edge box)
        let rect = resp.response.rect;
        ui.painter()
            .hline(rect.x_range(), rect.top(), Stroke::new(1.0, p.border));
    }
}

impl eframe::App for OxiSlimApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background(ctx);
        self.capture_window_geometry(ctx);

        // Keep live elapsed timer smooth while actively compressing, zero repaints when idle.
        if self.is_running() {
            ctx.request_repaint_after(Duration::from_millis(120));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();

        // Capture dropped / hovered files from OS file manager.
        let (hovered_count, dropped_paths): (usize, Vec<PathBuf>) = ctx.input(|i| {
            let hovered = i.raw.hovered_files.len();
            let dropped = i
                .raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect();
            (hovered, dropped)
        });
        if !dropped_paths.is_empty() {
            self.ingest_paths(dropped_paths, &ctx);
        }

        // Top Header Bar
        egui::Panel::top("oxislim_header")
            .frame(Frame::NONE)
            .show(ui, |ui| {
                self.render_header(ui);
            });

        // Bottom Footer Bar
        egui::Panel::bottom("oxislim_footer")
            .frame(Frame::NONE)
            .show(ui, |ui| {
                self.render_footer(ui);
            });

        // Right Collapsible Settings Sidebar
        let mut sidebar_open = self.config.sidebar_open;
        if let Some(side_resp) = egui::Panel::right("oxislim_sidebar")
            .resizable(false)
            .default_size(316.0)
            .min_size(304.0)
            .max_size(340.0)
            .frame(
                Frame::new()
                    .fill(self.palette.canvas)
                    .inner_margin(Margin::symmetric(12, 0)),
            )
            .show_collapsible(ui, &mut sidebar_open, |ui| {
                self.render_sidebar(ui);
            })
        {
            let r = side_resp.response.rect;
            ui.painter()
                .vline(r.left(), r.y_range(), Stroke::new(1.0, self.palette.border));
        }
        if sidebar_open != self.config.sidebar_open {
            self.config.sidebar_open = sidebar_open;
            self.config_dirty = true;
        }

        // Central Main Workspace
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(self.palette.canvas)
                    .inner_margin(Margin::symmetric(16, 12)),
            )
            .show(ui, |ui| {
                self.render_workspace(ui, hovered_count > 0);
            });

        // Translucent full-window drop overlay when dragging onto a non-empty queue
        if hovered_count > 0 && !self.items.is_empty() {
            drag_hover_overlay(&ctx, hovered_count, self.palette);
        }

        // Persist settings changes promptly so sudden closes never lose preferences.
        if self.config_dirty {
            let _ = self.config.save();
            self.config_dirty = false;
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(mut batch) = self.active_batch.take() {
            batch.cancel_and_wait(Duration::from_millis(1500));
        }
        let _ = self.config.save();
    }
}
