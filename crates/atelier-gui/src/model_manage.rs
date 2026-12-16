//! 모델 관리의 정리 기능: 선택 모드의 동작 알약, 숨기기, 성인 등급.

use crate::app::App;
use crate::model_tab::ModelAction;
use atelier_core::model_info::{Edit, ModelFile};
use atelier_core::t;
use eframe::egui::{self, Id, Rect, Stroke, pos2, vec2};
use std::path::{Path, PathBuf};

/// CivitAI의 등급 값. 문구는 `models.rating.<값>`
const RATINGS: [u32; 5] = [1, 2, 4, 8, 16];
/// 동작 알약의 높이
pub const BAR: f32 = 44.0;

fn rating_name(level: u32) -> String {
    match level {
        1 => t!("models.rating.1"),
        2 => t!("models.rating.2"),
        4 => t!("models.rating.4"),
        8 => t!("models.rating.8"),
        _ => t!("models.rating.16"),
    }
}

/// 알약이 모양 그대로 아래에서 미끄러져 올라온다. 닫힐 때는 거꾸로 내려간다.
/// `open`이 거짓이어도 다 내려갈 때까지 그려야 하므로 늘 부른다.
pub fn rising_pill(
    ctx: &egui::Context,
    id: Id,
    area: Rect,
    open: bool,
    add: impl FnOnce(&mut egui::Ui),
) {
    let p = crate::anim::tween(
        ctx,
        id,
        if open { 1.0 } else { 0.0 },
        crate::anim::MOVE * 1.5,
    );
    if p <= 0.001 {
        return;
    }
    let full: f32 = ctx.data(|d| d.get_temp(id.with("width"))).unwrap_or(BAR);
    let width = full.max(BAR);
    // 바닥은 창 아래 끝 기준이라 갤러리와 모델에서 같은 높이에 뜬다
    let away = crate::look::FLOAT_BOTTOM;
    let bottom = ctx.content_rect().bottom() - away + (1.0 - p) * (BAR + away + 8.0);
    let rect = Rect::from_min_size(
        pos2(area.center().x - width / 2.0, bottom - BAR),
        vec2(width, BAR),
    );
    let visuals = ctx.global_style().visuals.clone();
    let palette = crate::look::palette_of(
        visuals.dark_mode,
        visuals.panel_fill,
        visuals.widgets.active.fg_stroke.color,
    );
    egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(rect.min)
        .constrain(false)
        // 내려가는 동안 누를 수 없지만 흐려지지는 않는다
        .interactable(open)
        .show(ctx, |ui| {
            let radius = crate::look::pill_radius(BAR);
            let shadow = egui::epaint::Shadow {
                offset: [0, 4],
                blur: 16,
                spread: 0,
                color: egui::Color32::from_black_alpha(60),
            };
            ui.painter().add(shadow.as_shape(rect, radius));
            ui.painter().rect(
                rect,
                radius,
                palette.card,
                Stroke::new(1.0, palette.line),
                egui::StrokeKind::Inside,
            );
            // 안의 단추는 다 편 너비로 놓고 알약 밖은 자른다
            let inner = Rect::from_min_size(
                pos2(area.center().x - full / 2.0, rect.top()),
                vec2(area.width(), BAR),
            );
            let mut child = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            child.set_clip_rect(rect);
            child.add_space(14.0);
            add(&mut child);
            let used = child.min_rect().width() + 14.0;
            ui.data_mut(|d| d.insert_temp(id.with("width"), used));
            ui.allocate_rect(rect, egui::Sense::hover());
        });
}

impl App {
    /// 선택 모드를 끝낸다. 숨긴 모델은 선택 모드에서만 보인다
    pub fn end_model_selection(&mut self) {
        self.models.picked = None;
        self.models.show_hidden = false;
    }

    pub fn model_hide(&mut self, paths: Vec<PathBuf>, hidden: bool) {
        for path in paths {
            let edit = Edit {
                hidden: Some(hidden),
                ..Edit::default()
            };
            self.actions
                .push(ModelAction::SaveQuietly(path, edit).into());
        }
    }

    /// 고른 모델에 쓰는 알약. `area`는 카드 목록이 놓인 곳
    pub fn model_select_bar(&mut self, ctx: &egui::Context, area: Rect) {
        let open = self.models.picked.is_some();
        // 알림 알약은 동작 알약 위로 뜬다
        self.notices.lift = if open { BAR + 8.0 } else { 0.0 };
        let id = Id::unique("model_select_bar");
        let count_id = id.with("count");
        let picked: Vec<PathBuf> = self
            .models
            .picked
            .as_ref()
            .map(|set| set.iter().cloned().collect())
            .unwrap_or_default();
        // 닫히는 동안에는 마지막 개수를 그대로 보인다
        let count = if open {
            ctx.data_mut(|d| d.insert_temp(count_id, picked.len()));
            picked.len()
        } else {
            ctx.data(|d| d.get_temp(count_id)).unwrap_or(0)
        };
        let all_hidden = !picked.is_empty()
            && picked
                .iter()
                .all(|p| self.model_library.by_path(p).is_some_and(|f| f.info.hidden));
        let mut hide = false;
        let mut leave = false;
        let (mut move_them, mut rename, mut delete) = (false, false, false);
        let free = !picked.is_empty() && !self.model_files_locked();
        let movable = free && self.movable(&picked);
        let muted = self.all_muted(&picked);
        let mut mute = false;
        let mut show_hidden = self.models.show_hidden;
        // 고른 수가 늘어도 뒤 단추가 옮겨 가지 않게 전부 골랐을 때의 너비를 잡는다
        let most = self.model_library.files.len();
        rising_pill(ctx, id, area, open, |ui| {
            let selected = [t!("gallery.selected", count = most)];
            let width = crate::widgets::steady_text(ui, egui::TextStyle::Body, &selected);
            ui.add_sized(
                [width, ui.spacing().interact_size.y],
                egui::Label::new(t!("gallery.selected", count = count)).selectable(false),
            );
            ui.separator();
            let text = if all_hidden {
                t!("models.select.unhide", count = count)
            } else {
                t!("models.select.hide", count = count)
            };
            // 고른 수나 숨김 상태가 바뀌어도 뒤 단추가 옮겨 가지 않는다
            let both = [
                t!("models.select.unhide", count = most),
                t!("models.select.hide", count = most),
            ];
            let button = crate::widgets::steady_button(ui, &text, &both);
            hide = ui.add_enabled(!picked.is_empty(), button).clicked();
            move_them = ui
                .add_enabled(movable, egui::Button::new(t!("models.move")))
                .clicked();
            rename = ui
                .add_enabled(
                    free && picked.len() == 1,
                    egui::Button::new(t!("models.rename")),
                )
                .clicked();
            delete = ui
                .add_enabled(free, egui::Button::new(t!("models.delete")))
                .clicked();
            if let Some(muted) = muted {
                let text = if muted {
                    t!("models.update.unmute_selected")
                } else {
                    t!("models.update.mute_selected")
                };
                let both = [
                    t!("models.update.unmute_selected"),
                    t!("models.update.mute_selected"),
                ];
                mute = ui
                    .add(crate::widgets::steady_button(ui, &text, &both))
                    .clicked();
            }
            ui.separator();
            crate::anim::checkbox(ui, &mut show_hidden, t!("models.select.show_hidden"));
            leave = ui.button(t!("common.cancel")).clicked();
        });
        if !open {
            return;
        }
        self.models.show_hidden = show_hidden;
        if mute {
            self.mute_updates(&picked, muted != Some(true));
        }
        if move_them {
            self.ask_move(picked.clone(), None);
        } else if rename && let Some(path) = picked.first() {
            self.ask_rename(path.clone());
        } else if delete {
            self.ask_delete(picked.clone());
        }
        if hide {
            self.model_hide(picked, !all_hidden);
            if let Some(set) = self.models.picked.as_mut() {
                set.clear();
            }
        }
        if leave {
            self.end_model_selection();
        }
    }

    /// 우클릭 메뉴와 상세창의 「⋯」가 함께 쓰는 항목: 숨기기와 성인 등급
    pub fn model_visibility_items(&mut self, ui: &mut egui::Ui, file: &ModelFile, editable: bool) {
        let text = if file.info.hidden {
            t!("models.unhide")
        } else {
            t!("models.hide")
        };
        if ui.add_enabled(editable, egui::Button::new(text)).clicked() {
            self.model_hide(vec![file.path.clone()], !file.info.hidden);
            ui.close();
        }
        self.model_rating_items(ui, &file.path, file.info.preview_nsfw_level, editable);
        let label = if file.info.no_civitai {
            t!("models.no_civitai.off")
        } else {
            t!("models.no_civitai")
        };
        if ui.add_enabled(editable, egui::Button::new(label)).clicked() {
            let edit = Edit {
                no_civitai: Some(!file.info.no_civitai),
                ..Edit::default()
            };
            self.actions
                .push(ModelAction::SaveQuietly(file.path.clone(), edit).into());
            ui.close();
        }
    }

    /// 상세창 예시 그림(큰 그림·작은 그림)의 우클릭 메뉴: 썸네일로 지정, 성인 등급
    pub fn example_menu(
        &mut self,
        ui: &mut egui::Ui,
        file: &ModelFile,
        example: &atelier_core::model_info::Example,
    ) {
        let editable = !self.models.busy.contains(&file.path);
        let cover = atelier_core::model_info::same_example(&file.info.cover, &example.name);
        if ui
            .add_enabled(
                editable && !cover,
                egui::Button::new(t!("models.cover.set")),
            )
            .clicked()
        {
            self.actions
                .push(ModelAction::Cover(file.path.clone(), example.name.clone()).into());
            ui.close();
        }
        ui.separator();
        ui.add_enabled_ui(editable, |ui| {
            ui.menu_button(t!("models.rating"), |ui| {
                for value in RATINGS {
                    if ui
                        .add(egui::Button::selectable(
                            example.level == value,
                            rating_name(value),
                        ))
                        .clicked()
                    {
                        self.actions.push(
                            ModelAction::ExampleLevel(
                                file.path.clone(),
                                example.name.clone(),
                                value,
                            )
                            .into(),
                        );
                        ui.close();
                    }
                }
            });
        });
    }

    /// 오른쪽 꺾쇠가 붙는 서브 메뉴. 위에서부터 전연령, 아래로 갈수록 높은 등급
    fn model_rating_items(&mut self, ui: &mut egui::Ui, path: &Path, level: u32, editable: bool) {
        ui.add_enabled_ui(editable, |ui| {
            ui.menu_button(t!("models.rating"), |ui| {
                for value in RATINGS {
                    if ui
                        .add(egui::Button::selectable(level == value, rating_name(value)))
                        .clicked()
                    {
                        let edit = Edit {
                            nsfw_level: Some(value),
                            ..Edit::default()
                        };
                        self.actions
                            .push(ModelAction::SaveQuietly(path.to_path_buf(), edit).into());
                        ui.close();
                    }
                }
            });
        });
    }
}
