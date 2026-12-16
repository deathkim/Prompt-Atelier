//! 옵션 > 번역: 켜고 끄기와 엔진을 시도하는 순서.

use crate::app::App;
use crate::engine_ui::engine_name;
use crate::options::{OptionsState, Page, resettable, row};
use crate::widgets;
use atelier_core::cli_engine::{Cli, Login};
use atelier_core::config::{AnalysisBackend, Group, TranslateSlot};
use atelier_core::{t, translate};
use eframe::egui;

const ROW: f32 = 30.0;
const HANDLE: f32 = 16.0;
const NAME: f32 = 80.0;

/// 끌어서 순서를 바꾸는 점 여섯 개. `id`는 줄이 자리를 바꿔도 그대로여야 끌기가 이어진다.
fn handle(ui: &mut egui::Ui, id: egui::Id) -> egui::Response {
    let (_, rect) = ui.allocate_space(egui::vec2(HANDLE, ROW));
    let response = ui.interact(rect, id, egui::Sense::drag());
    let color = if response.hovered() || response.dragged() {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().weak_text_color()
    };
    for x in [-3.0, 3.0] {
        for y in [-5.0, 0.0, 5.0] {
            ui.painter()
                .circle_filled(rect.center() + egui::vec2(x, y), 1.3, color);
        }
    }
    response.on_hover_and_drag_cursor(egui::CursorIcon::Grab)
}

impl App {
    fn translator_ready(&mut self, engine: AnalysisBackend, state: &OptionsState) -> bool {
        match Cli::of(engine) {
            Some(cli) => self.cli_login(cli, &state.config) == Some(Login::Ready),
            None if engine == AnalysisBackend::Azure => {
                self.azure_key_saved
                    && atelier_core::azure::host(&state.config.azure_endpoint).is_some()
                    && !state.config.azure_deployment.trim().is_empty()
            }
            None => true,
        }
    }

    pub fn options_translate(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut OptionsState,
        page: &mut Page,
    ) {
        let keys = [
            "options.group.translate",
            "options.translate",
            "options.translate.order",
        ];
        page.item(ui, Group::Translate, &keys, |ui| {
            row(ui, &t!("options.translate"), |ui| {
                crate::anim::checkbox(ui, &mut state.config.translate, t!("options.on"));
            });
            resettable(ui, &mut state.config, &["translate"]);
            let open = state.config.translate;
            crate::anim::unfold(ui, "translate_order", open, |ui| {
                row(ui, &t!("options.translate.order"), |ui| {
                    ui.vertical(|ui| self.translate_order(ui, state));
                });
            });
        });
    }

    fn translate_order(&mut self, ui: &mut egui::Ui, state: &mut OptionsState) {
        let mut slots: Vec<TranslateSlot> = translate::order(&state.config);
        let before = slots.clone();
        let width = ui.available_width();
        let (area, _) = ui.allocate_exact_size(
            egui::vec2(width, ROW * slots.len() as f32),
            egui::Sense::hover(),
        );
        let mut moved = None;
        for (index, slot) in slots.iter_mut().enumerate() {
            let id = ui.make_persistent_id(("translate_slot", engine_name(slot.engine)));
            // 자리가 바뀐 줄은 새 자리로 미끄러진다
            let y = crate::anim::tween(ui.ctx(), id, index as f32 * ROW, crate::anim::MOVE);
            let rect =
                egui::Rect::from_min_size(area.min + egui::vec2(0.0, y), egui::vec2(width, ROW));
            let ready = self.translator_ready(slot.engine, state);
            let mut line = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center))
                    .id_salt(id),
            );
            let grip = handle(&mut line, id.with("grip"));
            if grip.dragged()
                && let Some(pointer) = line.ctx().pointer_interact_pos()
            {
                let to = ((pointer.y - area.top()) / ROW).floor().max(0.0) as usize;
                if to != index {
                    moved = Some((index, to));
                }
            }
            if !ready {
                line.disable();
            }
            line.allocate_ui_with_layout(
                egui::vec2(NAME, ROW),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(NAME);
                    ui.add(egui::Label::new(engine_name(slot.engine)).selectable(false));
                },
            );
            let mut on = slot.on && ready;
            if widgets::switch_keyed(&mut line, &mut on, id.with("switch")).changed() {
                slot.on = on;
            }
            if slot.engine == AnalysisBackend::Ollama && !self.ollama_models.is_empty() {
                line.add_space(12.0);
                let at = self
                    .ollama_models
                    .iter()
                    .position(|m| *m == state.config.translate_model);
                let room = line.available_width();
                if let Some(chosen) = widgets::dropdown_list(
                    &mut line,
                    "translate_models",
                    room,
                    &state.config.translate_model,
                    &self.ollama_models,
                    at,
                ) {
                    state.config.translate_model = self.ollama_models[chosen].clone();
                }
            }
        }
        if let Some((from, to)) = moved {
            let slot = slots.remove(from);
            slots.insert(to.min(slots.len()), slot);
        }
        if slots != before {
            state.config.translate_engines = slots;
        }
    }
}
