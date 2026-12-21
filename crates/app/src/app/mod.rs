mod footer;
mod header;
mod sidebar;
mod workspace;

use crate::fonts::configure_system_fonts;
use crate::theme::{Palette, apply_theme};
use crate::widgets::drag_hover_overlay;
use egui::{Frame, Margin, Stroke};
use oxislim_core::{
    AppConfig, BatchHandle, CompressionKind, DiscoveredFile, JobEvent, JobId, JobRequest,
    OutputMode, PngMetadata, collect_png_files, start_batch, validate_suffix,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const CONFIG_SAVE_DEBOUNCE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TaskStatus {
    Pending,
    Running,
    Optimized,
    AlreadyOptimal,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RunScope {
    /// Only run `Pending` and `Cancelled` items.
    PendingOnly,
    /// Only retry `Failed` items.
    RetryFailedOnly,
    /// Re-run every item in the queue.
    RerunAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum QueueFilter {
    #[default]
    All,
    Optimized,
    Failed,
    Fallback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum QueueSort {
    #[default]
    Default,
    OriginalSizeDesc,
    SavedRatioDesc,
}

#[derive(Debug, Clone)]
pub(super) struct QueueItem {
    pub id: JobId,
    pub path: PathBuf,
    pub root_dir: Option<PathBuf>,
    pub file_name: String,
    pub parent_hint: String,
    pub original_size: u64,
    pub optimized_size: Option<u64>,
    pub output_path: Option<PathBuf>,
    pub elapsed: Option<Duration>,
    pub metadata: Option<PngMetadata>,
    pub compression_kind: Option<CompressionKind>,
    pub status: TaskStatus,
}

impl QueueItem {
    pub fn saved_bytes(&self) -> u64 {
        match self.optimized_size {
            Some(opt) => self.original_size.saturating_sub(opt),
            None => 0,
        }
    }

    pub fn saved_ratio(&self) -> f64 {
        if self.original_size == 0 {
            0.0
        } else {
            self.saved_bytes() as f64 / self.original_size as f64
        }
    }

    pub fn is_done(&self) -> bool {
        matches!(
            self.status,
            TaskStatus::Optimized | TaskStatus::AlreadyOptimal
        )
    }

    pub fn is_fallback(&self) -> bool {
        self.compression_kind
            .is_some_and(CompressionKind::is_fallback)
    }
}

pub(super) enum DialogMessage {
    ScanCompleted(Option<Vec<DiscoveredFile>>),
    SetOutputDir(PathBuf),
}

/// Zero-syscall normalized path key for fast in-memory queue deduplication on the UI thread.
fn path_dedup_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if cfg!(any(target_os = "windows", target_os = "macos")) {
        raw.to_ascii_lowercase()
    } else {
        raw.into_owned()
    }
}

pub struct OxiSlimApp {
    pub(super) config: AppConfig,
    pub(super) palette: Palette,
    pub(super) items: Vec<QueueItem>,
    pub(super) index_by_id: HashMap<JobId, usize>,
    pub(super) known_paths: HashSet<String>,
    pub(super) next_id: JobId,

    pub(super) queue_filter: QueueFilter,
    pub(super) queue_sort: QueueSort,

    pub(super) active_batch: Option<BatchHandle>,
    pub(super) batch_started_at: Option<Instant>,
    pub(super) last_batch_duration: Option<Duration>,
    pub(super) scanning_tasks: usize,

    pub(super) dialog_tx: Sender<DialogMessage>,
    pub(super) dialog_rx: Receiver<DialogMessage>,
    pub(super) toast: Option<(String, Instant)>,

    // Initial startup paths (from CLI args or dragging onto executable icon)
    pub(super) startup_paths: Vec<PathBuf>,
    // Timestamp of latest unpersisted config change (debounced to prevent per-frame disk I/O)
    pub(super) config_dirty_since: Option<Instant>,
    pub(super) warned_config_save_error: bool,
    pub(super) brand_icon: egui::TextureHandle,
}

impl OxiSlimApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        config: AppConfig,
        startup_paths: Vec<PathBuf>,
    ) -> Self {
        configure_system_fonts(&cc.egui_ctx);
        let palette = apply_theme(&cc.egui_ctx, config.theme);
        let (dialog_tx, dialog_rx) = mpsc::channel();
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
            queue_filter: QueueFilter::All,
            queue_sort: QueueSort::Default,
            active_batch: None,
            batch_started_at: None,
            last_batch_duration: None,
            scanning_tasks: 0,
            dialog_tx,
            dialog_rx,
            toast: None,
            startup_paths,
            config_dirty_since: None,
            warned_config_save_error: false,
            brand_icon,
        }
    }

    pub(super) fn is_running(&self) -> bool {
        self.active_batch.is_some()
    }

    pub(super) fn set_toast(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }

    pub(super) fn mark_config_dirty(&mut self) {
        self.config_dirty_since = Some(Instant::now());
    }

    /// Persists config once the debounce window has elapsed (or immediately when `force` is true).
    fn flush_config(&mut self, force: bool) {
        let should_save = match self.config_dirty_since {
            Some(ts) => force || ts.elapsed() >= CONFIG_SAVE_DEBOUNCE,
            None => force,
        };
        if !should_save {
            return;
        }
        self.config_dirty_since = None;
        match self.config.save() {
            Ok(()) => {
                self.warned_config_save_error = false;
            }
            Err(err) => {
                if !self.warned_config_save_error {
                    self.warned_config_save_error = true;
                    self.set_toast(format!("保存配置失败（目录可能只读）：{err}"));
                }
            }
        }
    }

    /// Scans dropped/selected paths on a background thread so huge nested folders never stall the UI.
    pub(super) fn ingest_paths(&mut self, raw_paths: Vec<PathBuf>, ctx: &egui::Context) {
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
            if !self.known_paths.insert(path_dedup_key(&file.path)) {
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
                compression_kind: None,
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

    pub(super) fn suffix_validation_error(&self) -> Option<&'static str> {
        if self.config.optimize.output_mode == OutputMode::Suffix {
            validate_suffix(&self.config.optimize.suffix).err()
        } else {
            None
        }
    }

    pub(super) fn can_start_output(&self) -> bool {
        match self.config.optimize.output_mode {
            OutputMode::Overwrite => true,
            OutputMode::Suffix => validate_suffix(&self.config.optimize.suffix).is_ok(),
            OutputMode::Directory => self.config.optimize.output_dir.is_some(),
        }
    }

    pub(super) fn launch_batch(&mut self, ctx: &egui::Context, scope: RunScope) {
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
                item.compression_kind = None;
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
        let mut output_dir_changed = false;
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
                    output_dir_changed = true;
                }
            }
        }
        if output_dir_changed {
            self.mark_config_dirty();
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
                            item.compression_kind = Some(outcome.compression_kind);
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

    pub(super) fn open_files_dialog(&mut self, ctx: &egui::Context) {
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

    pub(super) fn open_folder_dialog(&mut self, ctx: &egui::Context) {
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

    pub(super) fn open_output_dir_dialog(&self, ctx: &egui::Context) {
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
            self.known_paths.insert(path_dedup_key(&item.path));
        }
    }

    pub(super) fn clear_completed(&mut self) {
        if self.is_running() {
            return;
        }
        self.items.retain(|it| !it.is_done());
        self.rebuild_indices();
    }

    pub(super) fn clear_all(&mut self) {
        if self.is_running() {
            return;
        }
        self.items.clear();
        self.index_by_id.clear();
        self.known_paths.clear();
        self.last_batch_duration = None;
        self.queue_filter = QueueFilter::All;
    }

    pub(super) fn remove_item(&mut self, idx: usize) {
        if self.is_running() || idx >= self.items.len() {
            return;
        }
        self.items.remove(idx);
        self.rebuild_indices();
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let (open_files, cancel_run, clear_done) = ctx.input(|i| {
            (
                i.modifiers.command && i.key_pressed(egui::Key::O),
                i.key_pressed(egui::Key::Escape),
                i.key_pressed(egui::Key::Delete),
            )
        });
        if open_files {
            self.open_files_dialog(ctx);
        }
        if cancel_run && let Some(batch) = &self.active_batch {
            batch.cancel();
        }
        if clear_done && !self.is_running() && self.items.iter().any(QueueItem::is_done) {
            self.clear_completed();
            self.set_toast("已清理已完成文件");
        }
    }

    fn capture_window_geometry(&mut self, ctx: &egui::Context) {
        let prev = self.config.window.clone();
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
        if self.config.window != prev {
            self.mark_config_dirty();
        }
    }
}

impl eframe::App for OxiSlimApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background(ctx);
        self.capture_window_geometry(ctx);
        self.flush_config(false);

        // Keep live elapsed timer smooth while actively compressing, or wake once to flush debounced config.
        if self.is_running() {
            ctx.request_repaint_after(Duration::from_millis(120));
        } else if let Some(dirty_at) = self.config_dirty_since {
            let remaining = CONFIG_SAVE_DEBOUNCE.saturating_sub(dirty_at.elapsed());
            ctx.request_repaint_after(remaining.max(Duration::from_millis(50)));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.handle_shortcuts(&ctx);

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
            self.mark_config_dirty();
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
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(mut batch) = self.active_batch.take() {
            batch.cancel_and_wait(Duration::from_millis(1500));
        }
        self.flush_config(true);
    }
}
