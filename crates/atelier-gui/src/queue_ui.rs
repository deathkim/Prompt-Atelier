//! 받기 대기열. 좌하단 진행 알약을 누르면 위로 펼쳐지는 카드에 보인다.

use crate::app::App;
use crate::jobs::DownloadTask;
use atelier_core::download::{Phase, gigabytes};
use atelier_core::t;
use eframe::egui;

/// 한 줄의 높이와, 스크롤 없이 보이는 줄 수
const ROW: f32 = 34.0;
const SHOWN: usize = 4;
const NAME_WIDTH: f32 = 260.0;

/// 실패해 남은 것. 「다시」로 같은 일을 넣는다
pub struct Failed {
    pub id: String,
    pub name: String,
    pub task: DownloadTask,
    pub total: u64,
    pub error: String,
}

#[derive(Clone)]
pub struct Row {
    id: String,
    name: String,
    state: State,
}

#[derive(Clone)]
enum State {
    Waiting,
    Running { part: f32, text: String },
    Failed(String),
}

impl App {
    pub fn queue_rows(&self) -> Vec<Row> {
        let mut active: Vec<_> = self
            .downloads
            .iter()
            .filter_map(|(id, a)| Some((a.serial(), id, a.name.clone()?, a)))
            .collect();
        active.sort_by_key(|(serial, ..)| *serial);
        let mut rows: Vec<Row> = active
            .into_iter()
            .map(|(_, id, name, a)| {
                let part = if a.total > 0 {
                    a.done as f32 / a.total as f32
                } else {
                    0.0
                };
                let state = match a.phase() {
                    None => State::Waiting,
                    Some(Phase::Verifying) => State::Running {
                        part,
                        text: t!("models.verifying", percent = format!("{:.0}", part * 100.0)),
                    },
                    Some(Phase::Downloading) => {
                        let (done, total) = (gigabytes(a.done), gigabytes(a.total));
                        let text = match a.speed {
                            Some(speed) => t!(
                                "models.queue.speed",
                                done = done,
                                total = total,
                                speed = format!("{:.0}MB", speed / 1_000_000.0)
                            ),
                            None => format!("{done} / {total}"),
                        };
                        State::Running { part, text }
                    }
                };
                Row {
                    id: id.clone(),
                    name,
                    state,
                }
            })
            .collect();
        rows.extend(self.models.failed.iter().map(|f| Row {
            id: f.id.clone(),
            name: f.name.clone(),
            state: State::Failed(f.error.clone()),
        }));
        rows
    }

    /// 알약 위로 자라나는 받기 목록 카드. 알약을 누르면 펼쳐지고 다시 누르면 접힌다
    pub fn queue_card(&mut self, ctx: &egui::Context, pill: egui::Rect, open: bool) {
        let p = crate::anim::flag(
            ctx,
            egui::Id::unique("queue_card_open"),
            open,
            crate::anim::MOVE,
        );
        // 접히는 동안에는 마지막 줄들을 그대로 그린다
        if open {
            self.models.queue = self.queue_rows();
        }
        if p <= 0.001 {
            return;
        }
        let rows = self.models.queue.clone();
        let palette = crate::look::palette_of(
            ctx.global_style().visuals.dark_mode,
            ctx.global_style().visuals.panel_fill,
            ctx.global_style().visuals.widgets.active.fg_stroke.color,
        );
        egui::Area::new(egui::Id::unique("queue_card"))
            .order(egui::Order::Debug)
            .pivot(egui::Align2::LEFT_BOTTOM)
            .fixed_pos(pill.left_top() + egui::vec2(0.0, -8.0 + (1.0 - p) * 10.0))
            .constrain(true)
            .show(ctx, |ui| {
                ui.multiply_opacity(p);
                crate::look::smaller_text(ui, 1.0);
                egui::Frame::new()
                    .fill(palette.card)
                    .corner_radius(18)
                    .inner_margin(egui::Margin::symmetric(14, 8))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 4],
                        blur: 16,
                        spread: 0,
                        color: egui::Color32::from_black_alpha(60),
                    })
                    .show(ui, |ui| {
                        ui.set_width(NAME_WIDTH + 300.0);
                        let height = rows.len().clamp(1, SHOWN) as f32 * ROW;
                        egui::ScrollArea::vertical()
                            .id_salt("model_queue_scroll")
                            .max_height(height)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                for row in &rows {
                                    self.queue_row(ui, row);
                                }
                            });
                    });
            });
    }

    fn queue_row(&mut self, ui: &mut egui::Ui, row: &Row) {
        let size = egui::vec2(ui.available_width(), ROW);
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        ui.allocate_ui_with_layout(size, layout, |ui| {
            ui.allocate_ui_with_layout(egui::vec2(NAME_WIDTH, ROW), layout, |ui| {
                ui.set_width(NAME_WIDTH);
                ui.add(egui::Label::new(&row.name).truncate());
            });
            ui.with_layout(
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| match &row.state {
                    State::Failed(error) => {
                        if ui.button(t!("models.queue.dismiss")).clicked() {
                            self.models.failed.retain(|f| f.id != row.id);
                        }
                        if ui.button(t!("models.queue.retry")).clicked() {
                            self.retry_download(&row.id);
                        }
                        let text = t!("models.queue.failed", error = error.as_str());
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(text).color(ui.visuals().error_fg_color),
                            )
                            .truncate(),
                        );
                    }
                    State::Waiting => {
                        if ui.button(t!("common.cancel")).clicked() {
                            self.cancel_download(&row.id);
                        }
                        ui.label(egui::RichText::new(t!("models.queued")).weak());
                    }
                    State::Running { part, text } => {
                        if ui.button(t!("common.cancel")).clicked() {
                            self.cancel_download(&row.id);
                        }
                        // 글자가 들어갈 만큼만 줄이고 오른쪽에 붙인다
                        // 받은 양과 속도가 바뀌어도 막대 너비가 흔들리지 않게 가장 넓은 꼴로 잰다
                        let font = egui::TextStyle::Body.resolve(ui.style());
                        let steady = crate::widgets::widest_count(ui, &font, text);
                        let wide = ui
                            .painter()
                            .layout_no_wrap(text.clone(), font, egui::Color32::WHITE)
                            .size()
                            .x
                            .max(steady)
                            + 6.0;
                        crate::widgets::glass_progress(
                            ui,
                            wide.min(ui.available_width()),
                            *part,
                            text,
                        );
                    }
                },
            );
        });
    }

    fn retry_download(&mut self, id: &str) {
        let Some(at) = self.models.failed.iter().position(|f| f.id == id) else {
            return;
        };
        let failed = self.models.failed.remove(at);
        self.queue_download(failed.id, failed.task, failed.total, Some(failed.name));
    }
}
