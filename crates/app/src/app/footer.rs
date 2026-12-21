use super::{OxiSlimApp, RunScope, TaskStatus};
use crate::widgets::{
    danger_button, primary_button, secondary_button, smooth_progress_bar, toggle_switch,
};
use egui::{Align, Frame, Layout, Margin, RichText, Stroke, Ui};

impl OxiSlimApp {
    pub(super) fn render_footer(&mut self, ui: &mut Ui) {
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
                            if danger_button(ui, "停止优化", p)
                                .on_hover_text("停止剩余任务 (Esc)")
                                .clicked()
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
                            self.mark_config_dirty();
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
