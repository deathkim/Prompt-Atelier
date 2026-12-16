//! 업스케일의 방식과 배율을 고르는 부품. 생성 설정과 '업스케일' 확인 창이 함께 쓴다.

use crate::widgets;
use atelier_core::catalog::Catalog;
use atelier_core::model::Upscale;
use atelier_core::resolution::megapixels;
use atelier_core::stats;
use atelier_core::upscale::{
    self, DEFAULT_FACTOR, FACTOR_STEP, MAX_FACTOR, METHODS, MIN_FACTOR, ModelFile, Upscaler,
};
use atelier_core::{i18n, t};
use eframe::egui;
use std::collections::BTreeMap;
use std::path::Path;

pub fn initial() -> Upscale {
    Upscale {
        method: METHODS[0].to_owned(),
        factor: DEFAULT_FACTOR,
    }
}

pub fn load_all(root: &Path) -> (Vec<Upscaler>, Vec<String>) {
    let mut found = Vec::new();
    let mut problems = Vec::new();
    for id in METHODS {
        match Upscaler::load(root, id) {
            Ok(upscaler) => found.push(upscaler),
            Err(error) => problems.push(error.to_string()),
        }
    }
    (found, problems)
}

fn method_label(id: &str) -> String {
    match id {
        "seedvr2" => t!("upscale.method.seedvr2"),
        "realesrgan" => t!("upscale.method.realesrgan"),
        other => other.to_owned(),
    }
}

fn size_text(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1}GB", bytes as f64 / 1e9)
    } else {
        format!("{:.0}MB", bytes as f64 / 1e6)
    }
}

/// 눈금이 있는 스냅 슬라이더. 입력 열을 채운다.
fn factor_slider(ui: &mut egui::Ui, width: f32, factor: &mut f64) {
    let span = MAX_FACTOR - MIN_FACTOR;
    let at = ((*factor - MIN_FACTOR) / span) as f32;
    let before = ui.cursor().min;
    if let Some(t) = crate::widgets::slider(ui, width, at, 0.0, (FACTOR_STEP / span) as f32) {
        *factor = MIN_FACTOR + (f64::from(t) * span / FACTOR_STEP).round() * FACTOR_STEP;
    }
    let rail = egui::Rect::from_min_size(before, egui::vec2(width, ui.spacing().interact_size.y));
    // 손잡이가 닿는 범위에 눈금과 숫자를 놓는다
    let inset = 9.0;
    let steps = ((MAX_FACTOR - MIN_FACTOR) / FACTOR_STEP).round() as u32;
    let (area, _) = ui.allocate_exact_size(egui::vec2(rail.width(), 16.0), egui::Sense::hover());
    let color = ui.visuals().weak_text_color();
    for index in 0..=steps {
        let x = egui::lerp(
            (rail.left() + inset)..=(rail.right() - inset),
            index as f32 / steps as f32,
        );
        ui.painter().vline(
            x,
            (area.top() - 2.0)..=(area.top() + 2.0),
            egui::Stroke::new(1.0, color),
        );
        let value = MIN_FACTOR + f64::from(index) * FACTOR_STEP;
        ui.painter().text(
            egui::pos2(x, area.top() + 3.0),
            egui::Align2::CENTER_TOP,
            value.to_string(),
            egui::FontId::proportional(10.0),
            color,
        );
    }
}

/// 그 방식에 없는 모델의 다운로드 목록 id
pub fn missing_ids(
    catalog: &Catalog,
    missing: &BTreeMap<String, Vec<ModelFile>>,
    method: &str,
) -> Vec<String> {
    missing
        .get(method)
        .into_iter()
        .flatten()
        .filter_map(|model| {
            catalog
                .files()
                .find(|e| e.file.replace('/', "\\") == model.file)
                .map(|e| e.id.clone())
        })
        .collect()
}

/// 메모리 경고를 정하는 것: 이 PC의 크기와 지난 성공·실패
#[derive(Clone, Copy)]
pub struct Memory<'a> {
    pub capacity: stats::Capacity,
    pub history: &'a stats::History,
}

/// 고르는 칸을 그린다. (지금 선택으로 실행할 수 있는지, 「모델 받기」를 눌렀는지)를 돌려준다.
/// 모델이 없다고 확인됐을 때만 실행할 수 없다.
pub fn controls(
    ui: &mut egui::Ui,
    wanted: &mut Upscale,
    source: (u32, u32),
    upscalers: &[Upscaler],
    missing: &BTreeMap<String, Vec<ModelFile>>,
    memory: Memory,
    in_dialog: bool,
) -> (bool, bool) {
    let help = match wanted.method.as_str() {
        "realesrgan" => t!("upscale.help.realesrgan"),
        _ => t!("upscale.help.seedvr2"),
    };
    widgets::field_tip(ui, &t!("upscale.method"), &help, |ui, width| {
        let names: Vec<String> = upscalers.iter().map(|u| method_label(&u.id)).collect();
        let at = upscalers.iter().position(|u| u.id == wanted.method);
        if let Some(index) = widgets::segments(ui, width, &names, at) {
            wanted.method = upscalers[index].id.clone();
        }
    });
    let mut factor = upscale::snap(wanted.factor);
    widgets::field(ui, &t!("upscale.factor"), |ui, width| {
        factor_slider(ui, width, &mut factor)
    });
    wanted.factor = factor;
    widgets::field(ui, "", |ui, _| {
        outcome(ui, wanted, source, upscalers, missing, memory, in_dialog)
    })
}

/// 고른 값에서 나오는 크기와 안내
fn outcome(
    ui: &mut egui::Ui,
    wanted: &Upscale,
    source: (u32, u32),
    upscalers: &[Upscaler],
    missing: &BTreeMap<String, Vec<ModelFile>>,
    memory: Memory,
    in_dialog: bool,
) -> (bool, bool) {
    let (width, height) = upscale::output_size(source.0, source.1, wanted.factor);
    let mp = megapixels(width, height);
    let size = ui
        .label(
            egui::RichText::new(t!(
                "upscale.result",
                width = width,
                height = height,
                mp = format!("{mp:.1}")
            ))
            .weak()
            .small(),
        )
        .rect;
    let warn = |ui: &mut egui::Ui, text: &str| {
        if in_dialog {
            widgets::warning(ui, text);
        } else {
            crate::status::flag(ui, size, text);
        }
    };
    let reach = memory
        .history
        .get(&wanted.method)
        .copied()
        .unwrap_or_default();
    if stats::memory_risk(mp, memory.capacity, reach) {
        // 창 안에서도 글 줄을 늘리지 않고 크기에 테두리를 두른다
        crate::status::flag(ui, size, &t!("upscale.large"));
    }
    if !upscalers.iter().any(|u| u.id == wanted.method) {
        warn(ui, &t!("error.upscale.unknown", id = wanted.method));
        return (false, false);
    }
    match missing.get(&wanted.method) {
        None => {
            ui.label(egui::RichText::new(t!("upscale.unknown")).weak().small());
            (true, false)
        }
        Some(models) if models.is_empty() => (true, false),
        Some(models) => {
            warn(
                ui,
                &t!(
                    "upscale.missing",
                    name = i18n::text(&format!("upscale.name.{}", wanted.method), &[])
                ),
            );
            for model in models {
                let size = model.size.map(size_text).unwrap_or_default();
                let line = t!(
                    "upscale.model",
                    file = model.file,
                    size = size,
                    license = model.license,
                    source = model.source,
                    folder = model.folder
                );
                ui.add(
                    egui::Label::new(egui::RichText::new(line).small())
                        .wrap()
                        .selectable(false),
                );
            }
            // 누르면 출처, 라이선스, 저장 위치를 확인하는 창이 뜬다. 확인하기 전에는 받지 않는다
            let get = ui
                .button(t!("upscale.download"))
                .on_hover_text(t!("upscale.download.hint"))
                .clicked();
            (false, get)
        }
    }
}
