//! 이미지의 생성 정보에 있지만 컴퓨터에 없는 LoRA. 골라서 CivitAI에서 찾아 「링크로 받기」로 넘긴다.

use crate::app::{App, Modal};
use crate::dialog_window;
use crate::jobs::Event;
use atelier_core::civitai;
use atelier_core::embedded::Recipe;
use atelier_core::model_info::Kind;
use atelier_core::t;
use eframe::egui;

/// 없는 LoRA 이름과, 찾기에 넣을지
pub struct Missing {
    pub names: Vec<(String, bool)>,
}

/// 같은 파일을 가리키는 이름인지 비교하는 꼴(폴더 구분과 대소문자를 맞춘다)
fn plain(name: &str) -> String {
    name.replace('/', "\\").to_lowercase()
}

impl App {
    /// 컴퓨터에 있는가. ComfyUI의 목록을 읽었으면 그것으로, 아니면 모델 폴더에서 찾는다
    fn lora_present(&self, name: &str) -> bool {
        if !self.lists.loras.is_empty() {
            return self.catalog.resolve(name, &self.lists.loras).is_some();
        }
        let wanted = plain(name);
        let stem = |n: &str| {
            let leaf = n.rsplit('\\').next().unwrap_or(n).to_owned();
            leaf.rsplit_once('.')
                .map_or(leaf.clone(), |(s, _)| s.to_owned())
        };
        self.model_library
            .files
            .iter()
            .filter(|f| f.kind == Kind::Lora)
            .any(|f| plain(&f.name) == wanted || stem(&plain(&f.name)) == stem(&wanted))
    }

    /// 생성 정보를 적용한 뒤, 없는 LoRA가 있으면 고르는 창을 연다
    pub fn offer_missing_loras(&mut self, recipe: &Recipe) {
        let mut names: Vec<(String, bool)> = Vec::new();
        for (name, ..) in &recipe.loras {
            if !self.lora_present(name) && !names.iter().any(|(n, _)| n == name) {
                names.push((name.clone(), true));
            }
        }
        if !names.is_empty() {
            self.modal = Some(Modal::MissingLoras(Box::new(Missing { names })));
        }
    }

    pub fn missing_loras_modal(
        &mut self,
        ui: &mut egui::Ui,
        missing: &mut Missing,
        keep: &mut bool,
    ) {
        dialog_window::card(ui, |ui| {
            for (name, on) in &mut missing.names {
                crate::anim::checkbox(ui, on, name.as_str());
            }
        });
        let any = missing.names.iter().any(|(_, on)| *on);
        dialog_window::footer(ui, |ui| {
            let find = egui::Button::new(t!("recipes.missing.find"));
            if ui.add_enabled(any, find).clicked() {
                let wanted: Vec<String> = missing
                    .names
                    .iter()
                    .filter(|(_, on)| *on)
                    .map(|(n, _)| n.clone())
                    .collect();
                let report = self.report.clone();
                std::thread::spawn(move || {
                    let mut urls = Vec::new();
                    let mut missed = 0;
                    for name in wanted {
                        match civitai::search_lora(&name) {
                            Ok(ids) if !ids.is_empty() => {
                                urls.push(format!("https://civitai.com/models/{}", ids[0]));
                            }
                            _ => missed += 1,
                        }
                    }
                    report.send(Event::LorasFound(urls, missed));
                });
                *keep = false;
            }
            if ui.button(t!("common.close")).clicked() {
                *keep = false;
            }
        });
    }

    /// 고른 그림에 ComfyUI가 남긴 생성 정보를 지금 테이크에 적는다. 쓴 글이 있으면 덮기 전에 묻는다
    pub fn recipe_from_image(&mut self, path: &std::path::Path) {
        let Some(recipe) = atelier_core::embedded::read(path) else {
            self.say(&t!("recipes.image.none"));
            return;
        };
        let Some(editor) = &self.editor else { return };
        let (work, version) = (editor.work.id.clone(), editor.version_id.clone());
        let written =
            !editor.draft.render().trim().is_empty() || !editor.draft.negative.trim().is_empty();
        if written {
            self.modal = Some(Modal::ApplyRecipe {
                work,
                version,
                recipe: Box::new(recipe),
            });
        } else {
            self.apply_recipe(&work, &version, &recipe);
        }
    }

    /// 찾은 모델을 「링크로 받기」에 적어 둔 채 연다. 파일·폴더·크기는 거기서 보고 받는다
    pub fn loras_found(&mut self, urls: Vec<String>, missed: usize) {
        if missed > 0 {
            self.say(&t!("recipes.missing.none", count = missed));
        }
        if !urls.is_empty() && self.modal.is_none() {
            self.open_link_with(urls.join("\n"));
        }
    }
}
