//! 레시피의 화면: 테이크에서 저장하고, 편집의 LoRA 줄과 모델 관리에서 불러온다.

use crate::app::{App, Modal};
use crate::images::Cache;
use crate::model_tab::{CARD, CARD_PICTURE};
use crate::{dialog_window, model_library, thumbs, widgets};
use atelier_core::model::Settings;
use atelier_core::model_info::{Kind, ModelFile};
use atelier_core::recipes::{self, Entry, Recipe};
use atelier_core::t;
use eframe::egui;
use std::path::PathBuf;

/// 펼친 목록이 넓어질 수 있는 한도. 그 안에서는 가장 긴 줄에 맞춘다
const MENU_WIDEST: f32 = 420.0;
const MENU_HEIGHT: f32 = 300.0;
const MENU_PICTURE: f32 = 36.0;
/// 도구줄의 정렬·계열 칸 너비. 정렬은 「만든 날짜순」이 잘리지 않는 너비다
pub const SORT_WIDTH: f32 = 130.0;
pub const FAMILY_WIDTH: f32 = 130.0;
/// 담긴 내용 창의 그림
const INFO_PICTURE: f32 = 180.0;

/// 불러온 레시피와 적용 전 설정. 「해제」로 되돌린다
pub struct Applied {
    pub recipe: Recipe,
    pub before: Settings,
}

/// 레시피로 저장하는 창
pub struct Draft {
    pub name: String,
    pub with_model: bool,
    pub with_sampling: bool,
    settings: Settings,
    picture: Option<PathBuf>,
}

/// LoRA 줄에서 고른 것
pub enum Pick {
    Apply(Box<Recipe>),
    /// ComfyUI가 그림에 남긴 생성 정보를 읽어 온다
    Image,
    Unset,
}

/// 카드와 메뉴의 둘째 줄: 무엇을 담았는지
fn holds(recipe: &Recipe) -> String {
    let mut parts = vec![t!("recipes.loras", count = recipe.loras.len())];
    if recipe.model.is_some() {
        parts.push(t!("recipes.model"));
    }
    if recipe.sampling.is_some() {
        parts.push(t!("recipes.sampling"));
    }
    parts.join(" · ")
}

/// 거르고 늘어놓은 목록. 기본 순서는 이름순이고, 만든 날짜순은 새것이 위다
fn arranged<'a>(
    entries: &'a [Entry],
    query: &str,
    family: Option<&str>,
    by_date: bool,
    reverse: bool,
) -> Vec<&'a Entry> {
    let mut shown: Vec<&Entry> = entries
        .iter()
        .filter(|e| family.is_none_or(|f| e.recipe.family == f))
        .filter(|e| query.is_empty() || e.recipe.name.to_lowercase().contains(query))
        .collect();
    shown.sort_by_cached_key(|e| {
        let age = if by_date { u64::MAX - e.made } else { 0 };
        (age, e.recipe.name.to_lowercase())
    });
    if reverse {
        shown.reverse();
    }
    shown
}

/// 고른 레시피를 적용하거나, 적용한 것을 해제한다. 다른 레시피를 이어 고르면 처음 설정을 지킨다
pub fn apply_pick(settings: &mut Settings, applied: &mut Option<Applied>, pick: Pick) {
    let before = match applied.take() {
        Some(old) => {
            old.recipe.revert(settings, &old.before);
            old.before
        }
        None => settings.clone(),
    };
    if let Pick::Apply(recipe) = pick {
        recipe.apply(settings);
        *applied = Some(Applied {
            recipe: *recipe,
            before,
        });
    }
}

/// 「LoRA 추가」 옆의 「레시피」 단추. 다른 계열의 레시피는 흐리게 두고 누를 수 없다
pub fn recipe_button(
    ui: &mut egui::Ui,
    entries: &[Entry],
    images: &mut Cache,
    family: &str,
    base: &str,
) -> Option<Pick> {
    // 목록을 펼치는 단추라 「복사」처럼 아래 꺾쇠를 단다
    let down = egui::containers::menu::chevron_atom(std::f32::consts::TAU / 4.0, None);
    let button = ui.add(egui::Button::new((t!("recipes.title"), down)));
    let mut picked = None;
    egui::Popup::menu(&button).show(|ui| {
        // 너비는 가장 긴 줄(첫 단추, 레시피 이름과 담은 것 줄)에 맞춘다
        let measure = |text: &str, style: egui::TextStyle| {
            ui.painter()
                .layout_no_wrap(
                    text.to_owned(),
                    style.resolve(ui.style()),
                    egui::Color32::WHITE,
                )
                .size()
                .x
        };
        let first = measure(&t!("recipes.image"), egui::TextStyle::Button)
            + ui.spacing().button_padding.x * 2.0;
        let rows = entries
            .iter()
            .map(|entry| {
                let name = measure(&entry.recipe.name, egui::TextStyle::Body);
                let holds = measure(&holds(&entry.recipe), egui::TextStyle::Small);
                // 그림 왼쪽 여백, 그림, 글 앞 간격, 오른쪽 여백
                4.0 + MENU_PICTURE + 8.0 + name.max(holds) + 8.0
            })
            .fold(0.0, f32::max);
        // 지금 베이스 모델에서 쓰는 것을 위에, 못 쓰는 계열을 아래에 따로 묶는다
        let (usable, unusable): (Vec<&Entry>, Vec<&Entry>) =
            entries.iter().partition(|e| e.recipe.family == family);
        let unusable_title = t!("recipes.unusable");
        let titles = measure(base, egui::TextStyle::Small)
            .max(measure(&unusable_title, egui::TextStyle::Small))
            + 16.0;
        let scroll = if entries.len() as f32 * (MENU_PICTURE + 8.0) > MENU_HEIGHT {
            ui.spacing().scroll.allocated_width()
        } else {
            0.0
        };
        ui.set_width(
            (first.max(rows.max(titles) + scroll))
                .ceil()
                .min(MENU_WIDEST),
        );
        if ui.button(t!("recipes.image")).clicked() {
            picked = Some(Pick::Image);
            ui.close();
        }
        // 저장한 레시피가 없으면 빈 목록 자리를 만들지 않는다(위아래 여백이 같게)
        if entries.is_empty() {
            return;
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(MENU_HEIGHT)
            .show(ui, |ui| {
                for (title, group, enabled) in [
                    (base, &usable, true),
                    (unusable_title.as_str(), &unusable, false),
                ] {
                    if group.is_empty() {
                        continue;
                    }
                    if !enabled && !usable.is_empty() {
                        ui.separator();
                    }
                    group_title(ui, title);
                    for entry in group {
                        if recipe_row(ui, images, entry, enabled) {
                            picked = Some(Pick::Apply(Box::new(entry.recipe.clone())));
                            ui.close();
                        }
                    }
                }
            });
    });
    picked
}

/// 목록 안 묶음의 작은 제목
fn group_title(ui: &mut egui::Ui, title: &str) {
    let text = egui::RichText::new(title).small().weak();
    ui.add(egui::Label::new(text).selectable(false));
}

fn recipe_row(ui: &mut egui::Ui, images: &mut Cache, entry: &Entry, enabled: bool) -> bool {
    // 다른 계열의 줄은 그림까지 통째로 흐려진다
    ui.add_enabled_ui(enabled, |ui| {
        let size = egui::vec2(ui.available_width(), MENU_PICTURE + 8.0);
        let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
        let hover = crate::anim::flag(
            ui.ctx(),
            response.id.with("hover"),
            response.hovered() && response.enabled(),
            crate::anim::FAST,
        );
        let visuals = ui.visuals().clone();
        ui.painter().rect_filled(
            rect,
            crate::theme::radius(),
            visuals.widgets.hovered.weak_bg_fill.gamma_multiply(hover),
        );
        let picture = egui::Rect::from_min_size(
            rect.min + egui::vec2(4.0, 4.0),
            egui::Vec2::splat(MENU_PICTURE),
        );
        match &entry.picture {
            Some(path) => thumbs::paint(ui, images, path, 128, picture),
            None => {
                ui.painter()
                    .rect_filled(picture, 3.0, visuals.extreme_bg_color);
            }
        }
        let color = visuals.text_color();
        let left = picture.right() + 8.0;
        let clip = ui.painter().with_clip_rect(rect);
        clip.text(
            egui::pos2(left, rect.center().y - 1.0),
            egui::Align2::LEFT_BOTTOM,
            &entry.recipe.name,
            egui::TextStyle::Body.resolve(ui.style()),
            color,
        );
        clip.text(
            egui::pos2(left, rect.center().y + 2.0),
            egui::Align2::LEFT_TOP,
            holds(&entry.recipe),
            crate::look::note_font(ui),
            visuals.weak_text_color(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, enabled, &entry.recipe.name)
        });
        response.clicked()
    })
    .inner
}

impl App {
    pub fn reload_recipes(&mut self) {
        self.models.recipes = recipes::list(&self.library.root, &self.model_library.files);
    }

    /// 지금 편집 중인 설정에 적용한다. 계열이 다르면 아무것도 하지 않는다
    pub fn apply_recipe_to_editor(&mut self, recipe: Recipe) {
        let Some(editor) = self.editor.as_mut() else {
            return;
        };
        let work = editor.work.name.clone();
        let Some(settings) = editor.draft.settings.as_mut() else {
            return;
        };
        if settings.family != recipe.family {
            return;
        }
        apply_pick(
            settings,
            &mut editor.applied_recipe,
            Pick::Apply(Box::new(recipe)),
        );
        self.say(&t!("models.used", work = work));
    }

    fn fits_editor(&self, recipe: &Recipe) -> bool {
        self.editor
            .as_ref()
            .and_then(|e| e.draft.settings.as_ref())
            .is_some_and(|s| s.family == recipe.family)
    }

    /// 설정을 레시피로 저장하는 창을 연다. 그림은 그 설정으로 만든 것
    pub fn ask_save_recipe(
        &mut self,
        settings: atelier_core::model::Settings,
        picture: Option<PathBuf>,
    ) {
        self.modal = Some(Modal::SaveRecipe(Box::new(Draft {
            name: String::new(),
            with_model: false,
            with_sampling: false,
            settings,
            picture,
        })));
    }

    pub fn save_recipe_modal(&mut self, ui: &mut egui::Ui, draft: &mut Draft, keep: &mut bool) {
        let mut enter = false;
        dialog_window::card(ui, |ui| {
            widgets::field(ui, &t!("style.field.name"), |ui, width| {
                let field = ui.add(
                    crate::look::singleline(&mut draft.name)
                        .desired_width(width)
                        .char_limit(120),
                );
                dialog_window::focus_first(ui, &field);
                enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
            widgets::field(ui, &t!("recipes.holds"), |ui, _| {
                // 한 줄 배치라야 항목 이름과 높이가 맞는다
                ui.horizontal(|ui| {
                    ui.label(t!("recipes.loras", count = draft.settings.loras.len()));
                });
            });
            widgets::field(ui, "", |ui, _| {
                crate::anim::checkbox(ui, &mut draft.with_model, t!("recipes.model"));
            });
            widgets::field(ui, "", |ui, _| {
                crate::anim::checkbox(ui, &mut draft.with_sampling, t!("recipes.sampling"));
            });
        });
        // 담을 것이 하나도 없는 레시피는 만들지 않는다
        let holds_something =
            !draft.settings.loras.is_empty() || draft.with_model || draft.with_sampling;
        let ready = !draft.name.trim().is_empty() && holds_something;
        dialog_window::footer(ui, |ui| {
            let ok = egui::Button::new(t!("common.save"));
            if ui.add_enabled(ready, ok).clicked() || (enter && ready) {
                let recipe = Recipe::from_settings(
                    &draft.name,
                    &draft.settings,
                    draft.with_model,
                    draft.with_sampling,
                );
                match recipes::save(
                    &self.library.root,
                    &recipe,
                    draft.picture.as_deref(),
                    &self.model_library.files,
                ) {
                    Ok(()) => {
                        self.reload_recipes();
                        self.say(&t!("recipes.saved"));
                        *keep = false;
                    }
                    Err(error) => self.problem(error.to_string()),
                }
            }
            if ui.button(t!("common.cancel")).clicked() {
                *keep = false;
            }
        });
    }

    /// 모델 관리의 「레시피」 칸
    pub fn recipe_grid(&mut self, ui: &mut egui::Ui) {
        let query = self.models.search_text().to_lowercase();
        // 없어진 계열이 걸러내기만 하고 보이지 않는 일이 없게 한다
        if !self.models.recipes.is_empty()
            && self
                .models
                .recipe_family
                .as_ref()
                .is_some_and(|f| !self.models.recipes.iter().any(|e| e.recipe.family == *f))
        {
            self.models.recipe_family = None;
        }
        let shown: Vec<Entry> = arranged(
            &self.models.recipes,
            &query,
            self.models.recipe_family.as_deref(),
            self.models.recipe_by_date,
            self.models.recipe_reverse,
        )
        .into_iter()
        .cloned()
        .collect();
        if shown.is_empty() {
            let text = if self.models.recipes.is_empty() {
                t!("recipes.empty")
            } else {
                t!("models.empty.filter")
            };
            crate::widgets::centered_message(ui, text);
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("recipe_grid")
            .auto_shrink([false, false])
            .content_margin(crate::look::list_foot(
                ui,
                "recipes",
                self.models.recipe.is_some(),
            ))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for entry in &shown {
                        self.recipe_card(ui, entry);
                    }
                });
            });
    }

    fn recipe_card(&mut self, ui: &mut egui::Ui, entry: &Entry) {
        let (rect, response) = ui.allocate_exact_size(CARD, egui::Sense::click());
        let id = &entry.recipe.id;
        let selected = self.models.recipe.as_ref() == Some(id);
        let key = egui::Id::unique("recipe_card").with(id);
        let visuals = ui.visuals().clone();
        let hover = crate::anim::flag(
            ui.ctx(),
            key.with("hover"),
            response.contains_pointer(),
            crate::anim::FAST,
        );
        let pick = crate::anim::flag(ui.ctx(), key.with("pick"), selected, crate::anim::FAST);
        ui.painter().rect_filled(
            rect,
            crate::theme::radius(),
            visuals.widgets.hovered.weak_bg_fill.gamma_multiply(hover),
        );
        if pick > 0.01 {
            ui.painter().rect_stroke(
                rect,
                crate::theme::radius(),
                egui::Stroke::new(2.0, crate::theme::accent().gamma_multiply(pick)),
                egui::StrokeKind::Inside,
            );
        }
        let picture = egui::Rect::from_min_size(
            rect.min + egui::vec2(6.0, 6.0),
            egui::vec2(CARD.x - 12.0, CARD_PICTURE),
        );
        match &entry.picture {
            Some(path) => thumbs::paint_card(
                ui,
                &mut self.images,
                path,
                crate::images::THUMB,
                picture,
                &response,
                None,
                self.config.model_cover == atelier_core::config::CoverFit::Fill,
            ),
            None => {
                ui.painter().rect_filled(
                    picture,
                    crate::theme::radius(),
                    visuals.extreme_bg_color.gamma_multiply(0.35),
                );
            }
        }
        let clip = ui
            .painter()
            .with_clip_rect(rect.shrink2(egui::vec2(6.0, 0.0)));
        let line = ui.text_style_height(&egui::TextStyle::Body);
        clip.text(
            egui::pos2(
                rect.center().x,
                picture.bottom() + crate::model_tab::NAME_GAP,
            ),
            egui::Align2::CENTER_TOP,
            &entry.recipe.name,
            egui::TextStyle::Body.resolve(ui.style()),
            visuals.strong_text_color(),
        );
        let below = format!("{} · {}", entry.recipe.family, holds(&entry.recipe));
        let font = crate::look::note_fit(ui, &below, CARD.x - 12.0);
        clip.text(
            egui::pos2(
                rect.center().x,
                picture.bottom() + crate::model_tab::NAME_GAP + 1.0 + line,
            ),
            egui::Align2::CENTER_TOP,
            below,
            font,
            visuals.weak_text_color(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, selected, &entry.recipe.name)
        });
        if response.double_clicked() {
            self.models.recipe = Some(id.clone());
            self.show_recipe(&entry.recipe);
        } else if response.clicked() {
            self.models.recipe = (!selected).then(|| id.clone());
        }
        response.context_menu(|ui| {
            let fits = self.fits_editor(&entry.recipe);
            if ui
                .add_enabled(fits, egui::Button::new(t!("recipes.apply")))
                .clicked()
            {
                self.apply_recipe_to_editor(entry.recipe.clone());
                ui.close();
            }
            if ui.button(t!("recipes.details")).clicked() {
                self.show_recipe(&entry.recipe);
                ui.close();
            }
            if ui.button(t!("models.rename")).clicked() {
                self.ask_rename_recipe(&entry.recipe);
                ui.close();
            }
            if ui.button(t!("models.delete")).clicked() {
                self.delete_recipe(&entry.recipe.id);
                ui.close();
            }
        });
    }

    /// 고른 레시피의 동작 알약
    pub fn recipe_bar(&mut self, ctx: &egui::Context, area: egui::Rect) {
        let id = egui::Id::unique("recipe_bar");
        let chosen = self
            .models
            .recipe
            .as_ref()
            .filter(|_| self.models.shelf == crate::model_tab::Shelf::Recipes)
            .and_then(|id| self.models.recipes.iter().find(|e| e.recipe.id == *id))
            .map(|e| e.recipe.clone());
        let open = chosen.is_some();
        if open {
            self.notices.lift = crate::model_manage::BAR + 8.0;
        }
        let fits = chosen.as_ref().is_some_and(|r| self.fits_editor(r));
        let (mut apply, mut details, mut rename, mut delete) = (false, false, false, false);
        crate::model_manage::rising_pill(ctx, id, area, open, |ui| {
            apply = ui
                .add_enabled(fits, egui::Button::new(t!("recipes.apply")))
                .clicked();
            details = ui.button(t!("recipes.details")).clicked();
            rename = ui.button(t!("models.rename")).clicked();
            delete = ui.button(t!("models.delete")).clicked();
        });
        if let Some(recipe) = chosen {
            if apply {
                self.apply_recipe_to_editor(recipe);
            } else if details {
                self.show_recipe(&recipe);
            } else if rename {
                self.ask_rename_recipe(&recipe);
            } else if delete {
                self.delete_recipe(&recipe.id);
            }
        }
    }

    fn show_recipe(&mut self, recipe: &Recipe) {
        self.modal = Some(Modal::RecipeInfo {
            id: recipe.id.clone(),
            name: recipe.name.clone(),
        });
    }

    fn ask_rename_recipe(&mut self, recipe: &Recipe) {
        self.modal = Some(Modal::RenameRecipe {
            id: recipe.id.clone(),
            name: recipe.name.clone(),
        });
    }

    /// 담긴 내용: 계열, 체크포인트, LoRA마다의 강도·트리거, 샘플링
    pub fn recipe_info_modal(&mut self, ui: &mut egui::Ui, id: &str, keep: &mut bool) {
        let Some(entry) = self
            .models
            .recipes
            .iter()
            .find(|e| e.recipe.id == id)
            .cloned()
        else {
            *keep = false;
            return;
        };
        let recipe = &entry.recipe;
        let style = self.config.model_names;
        let named = |kind: Kind, name: &str| {
            let file = self
                .model_library
                .files
                .iter()
                .find(|f| f.kind == kind && f.name == name);
            // 목록을 읽기 전에는 없다고 하지 않는다
            let missing = self.model_library.loaded && file.is_none();
            (model_library::short(file, name, style), missing)
        };
        let weak = ui.visuals().weak_text_color();
        if let Some(path) = &entry.picture {
            ui.vertical_centered(|ui| {
                let size = egui::Vec2::splat(INFO_PICTURE);
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                thumbs::paint(ui, &mut self.images, path, crate::images::THUMB, rect);
            });
            ui.add_space(8.0);
        }
        let line = |ui: &mut egui::Ui, label: &str, text: &str, missing: bool| {
            widgets::field(ui, label, |ui, _| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(text);
                    if missing {
                        ui.label(egui::RichText::new(t!("editor.lora.missing")).color(weak));
                    }
                });
            });
        };
        dialog_window::card(ui, |ui| {
            line(ui, &t!("recipes.family"), &recipe.family, false);
            if let Some(model) = &recipe.model {
                let (name, missing) = named(Kind::Checkpoint, model);
                line(ui, &t!("recipes.model"), &name, missing);
            }
            for (index, lora) in recipe.loras.iter().enumerate() {
                let (name, missing) = named(Kind::Lora, &lora.name);
                let label = if index == 0 {
                    t!("editor.lora")
                } else {
                    String::new()
                };
                widgets::field(ui, &label, |ui, _| {
                    ui.vertical(|ui| {
                        // 끈 LoRA는 줄째 흐리게, 없는 LoRA는 이름을 흐리게 적는다
                        if !lora.enabled {
                            ui.multiply_opacity(0.45);
                        }
                        let mut text = egui::RichText::new(name);
                        if missing {
                            text = text.color(weak);
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.label(text);
                            let strength = match lora.strength_clip {
                                Some(clip) => format!("{:.2} / {clip:.2}", lora.strength_model),
                                None => format!("{:.2}", lora.strength_model),
                            };
                            ui.label(egui::RichText::new(strength).color(weak));
                            if missing {
                                let missing = t!("editor.lora.missing");
                                ui.label(egui::RichText::new(missing).color(weak));
                            }
                        });
                        if !lora.trigger.is_empty() {
                            let trigger = egui::RichText::new(&lora.trigger).small().color(weak);
                            ui.add(egui::Label::new(trigger).wrap());
                        }
                    });
                });
            }
            if let Some(sampling) = &recipe.sampling {
                let text = format!(
                    "{} {} · {} {} · {} · {}",
                    t!("editor.steps"),
                    sampling.steps,
                    t!("models.field.cfg"),
                    egui::emath::format_with_decimals_in_range(sampling.cfg, 1..=2),
                    sampling.sampler,
                    sampling.scheduler
                );
                line(ui, &t!("recipes.sampling"), &text, false);
            }
        });
        let fits = self.fits_editor(recipe);
        dialog_window::footer(ui, |ui| {
            if ui
                .add_enabled(fits, egui::Button::new(t!("recipes.apply")))
                .clicked()
            {
                self.apply_recipe_to_editor(recipe.clone());
                *keep = false;
            }
            if ui.button(t!("common.close")).clicked() {
                *keep = false;
            }
        });
    }

    pub fn recipe_rename_modal(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        name: &mut String,
        keep: &mut bool,
    ) {
        let mut enter = false;
        dialog_window::card(ui, |ui| {
            widgets::field(ui, &t!("style.field.name"), |ui, width| {
                let field = ui.add(
                    crate::look::singleline(name)
                        .desired_width(width)
                        .char_limit(120),
                );
                dialog_window::focus_first(ui, &field);
                enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
        });
        let ready = !name.trim().is_empty();
        dialog_window::footer(ui, |ui| {
            let ok = egui::Button::new(t!("common.save"));
            if ui.add_enabled(ready, ok).clicked() || (enter && ready) {
                self.rename_recipe(id, name.trim());
                *keep = false;
            }
            if ui.button(t!("common.cancel")).clicked() {
                *keep = false;
            }
        });
    }

    fn rename_recipe(&mut self, id: &str, name: &str) {
        if let Err(error) = recipes::rename(&self.library.root, id, name) {
            self.problem(error.to_string());
            return;
        }
        // 편집에 적용해 둔 레시피의 이름표도 따라간다
        if let Some(applied) = self
            .editor
            .as_mut()
            .and_then(|e| e.applied_recipe.as_mut())
            .filter(|a| a.recipe.id == id)
        {
            applied.recipe.name = name.to_owned();
        }
        self.reload_recipes();
        self.say(&t!("models.renamed"));
    }

    /// 레시피 파일만 휴지통으로 보낸다. 모델과 작품은 그대로다
    fn delete_recipe(&mut self, id: &str) {
        match recipes::trash(&self.library.root, id) {
            Ok(()) => {
                self.models.recipe = None;
                self.reload_recipes();
                self.say(&t!("recipes.deleted"));
            }
            Err(error) => self.problem(error.to_string()),
        }
    }

    /// 상세창의 「레시피」 칸: 이 모델을 쓰는 것
    pub fn sheet_recipes(&mut self, ui: &mut egui::Ui, file: &ModelFile) {
        let used: Vec<Entry> = self
            .models
            .recipes
            .iter()
            .filter(|e| e.recipe.uses(file.kind, &file.name))
            .cloned()
            .collect();
        for entry in used {
            let fits = self.fits_editor(&entry.recipe);
            ui.horizontal(|ui| {
                ui.label(&entry.recipe.name);
                ui.label(egui::RichText::new(holds(&entry.recipe)).weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(fits, egui::Button::new(t!("recipes.apply")))
                        .clicked()
                    {
                        self.apply_recipe_to_editor(entry.recipe.clone());
                    }
                });
            });
        }
    }
}
