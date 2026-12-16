//! 생성 설정의 해상도: 종횡비, 메가픽셀, 너비×높이.

use crate::widgets;
use atelier_core::model::Settings;
use atelier_core::profile::Profile;
use atelier_core::resolution::{self, ASPECT_KEY, MP_KEY, RATIOS};
use atelier_core::{i18n, t};
use eframe::egui;

/// 슬라이더 오른쪽 값 칸의 고정 너비("10.00"까지)
const VALUE_BOX: f32 = 50.0;

#[derive(Default)]
pub struct State {
    /// '직접 입력'을 고른 상태
    custom: bool,
    input: String,
}

fn ratio_text(id: &str) -> Option<String> {
    RATIOS
        .iter()
        .find(|r| r.id == id)
        .map(|r| format!("{} · {}", r.id, i18n::text(r.label, &[])))
}

fn set(settings: &mut Settings, aspect: &str, mp: f64, official: &[(String, u32, u32)]) {
    if let Some((width, height)) = resolution::resolve(aspect, mp, official) {
        (settings.width, settings.height) = (width, height);
        settings.extra.insert(ASPECT_KEY.into(), aspect.into());
        settings.extra.insert(MP_KEY.into(), mp.into());
    }
}

/// 머리줄을 눌렀으면 `true`
pub fn show(
    ui: &mut egui::Ui,
    settings: &mut Settings,
    profile: &Profile,
    state: &mut State,
    open: bool,
) -> bool {
    let official = &profile.resolution.official;
    let saved = settings
        .extra
        .get(ASPECT_KEY)
        .and_then(|v| v.as_str())
        .zip(settings.extra.get(MP_KEY).and_then(|v| v.as_f64()));
    let current = resolution::current_aspect(saved, settings.width, settings.height, official);
    let actual = resolution::megapixels(settings.width, settings.height);
    let mp = current
        .as_ref()
        .map_or_else(|| resolution::nominal(actual), |(_, mp)| *mp);
    // 목록에 없는 크기는 지금 너비:높이를 종횡비로 삼는다
    let aspect = current.as_ref().map_or_else(
        || format!("{}:{}", settings.width, settings.height),
        |(a, _)| a.clone(),
    );
    let listed = ratio_text(&aspect).filter(|_| !state.custom && current.is_some());

    let summary = match current
        .as_ref()
        .and_then(|(a, _)| ratio_text(a).map(|_| a.clone()))
    {
        Some(ratio) => format!("{ratio} · {}×{}", settings.width, settings.height),
        None => format!("{}×{}", settings.width, settings.height),
    };
    let (card, clicked) = crate::look::fold_head(
        ui,
        crate::look::Fold {
            salt: "resolution_fold",
            title: &t!("editor.resolution"),
            help: Some(&t!("editor.resolution.help")),
            summary: &summary,
            open,
        },
        |_| {},
    );
    let end = card.body(|ui| {
        let mut pick = None;
        let mut new_mp = None;
        // 「직접 입력」이 맨 위다
        let mut names = vec![t!("editor.ratio.custom")];
        names.extend(RATIOS.iter().map(|r| ratio_text(r.id).unwrap_or_default()));
        let custom = 0;
        let selected = listed.clone().unwrap_or_else(|| t!("editor.ratio.custom"));
        let at = names.iter().position(|name| *name == selected);
        if let Some(index) = widgets::field(ui, &t!("editor.ratio"), |ui, width| {
            widgets::dropdown(ui, "ratio", width, &selected, &names, at)
        }) {
            if index == custom {
                state.custom = true;
                state.input = if resolution::parse_ratio(&aspect).is_some() {
                    aspect.clone()
                } else {
                    String::new()
                };
            } else {
                pick = Some(RATIOS[index - 1].id);
            }
        }
        if listed.is_none() && !state.custom && state.input.is_empty() {
            state.input = aspect.clone();
        }
        crate::anim::unfold(ui, "custom_ratio", listed.is_none(), |ui| {
            widgets::field(ui, "", |ui, width| {
                let field = crate::look::singleline(&mut state.input)
                    .hint_text(t!("editor.ratio.custom.hint"));
                // 비우면 비율 없이 너비·높이를 따로 적는다
                if ui
                    .add_sized([width, ui.spacing().interact_size.y], field)
                    .changed()
                {
                    state.custom = true;
                    if resolution::parse_ratio(&state.input).is_some() {
                        set(settings, state.input.trim(), mp, official);
                    }
                }
            });
        });
        let out = outside(settings, profile);
        widgets::field(ui, &t!("editor.megapixels"), |ui, width| {
            if let Some((low, high)) = out {
                let rect = egui::Rect::from_min_size(
                    ui.cursor().min,
                    egui::vec2(width, ui.spacing().interact_size.y),
                );
                crate::status::flag(
                    ui,
                    rect,
                    &t!("editor.resolution.outside", low = low, high = high),
                );
            }
            let mut value = mp.clamp(resolution::MIN_MEGAPIXELS, resolution::MAX_MEGAPIXELS);
            let icon = ui.spacing().interact_size.y;
            ui.horizontal(|ui| {
                let gap = ui.spacing().item_spacing.x;
                let wide = (width - icon - gap * 2.0 - VALUE_BOX).max(48.0);
                // 눈금은 로그, 색 줄은 1 MP에서 손잡이까지
                let (low, high) = (resolution::MIN_MEGAPIXELS, resolution::MAX_MEGAPIXELS);
                let place = |v: f64| ((v / low).ln() / (high / low).ln()) as f32;
                if let Some(t) = widgets::slider(ui, wide, place(value), place(1.0), 0.01) {
                    new_mp = Some(resolution::round_megapixels(
                        low * (high / low).powf(f64::from(t)),
                    ));
                }
                let number = egui::DragValue::new(&mut value)
                    .range(low..=high)
                    .speed(0.01)
                    .update_while_editing(false)
                    .custom_formatter(|v, _| format!("{v:.2}"));
                // 좁은 칸이라 안쪽 여백을 줄인다. 그대로면 "10.00"에서 칸이 넓어져 판 전체가 밀린다
                let padding = std::mem::replace(&mut ui.spacing_mut().button_padding.x, 3.0);
                let shown = widgets::number(ui, VALUE_BOX, number);
                ui.spacing_mut().button_padding.x = padding;
                if shown.changed() {
                    new_mp = Some(resolution::round_megapixels(value));
                }
                if widgets::reset_icon(ui, &t!("editor.megapixels.reset"), (mp - 1.0).abs() > 1e-9)
                {
                    new_mp = Some(1.0);
                }
            });
        });
        if let Some(id) = pick {
            state.custom = false;
            state.input.clear();
            set(settings, id, mp, official);
        }
        if let Some(value) = new_mp {
            set(settings, &aspect, value, official);
        }

        // 종횡비가 정해져 있으면(목록의 비율이나 직접 적은 비율) 너비를 적으면 높이가, 높이를 적으면 너비가 따라온다.
        // 비율 칸을 비우면 둘을 따로 적는다. 값은 단위(`resolution::STEP`)의 배수로 맞춘다
        let lock_text = if listed.is_some() {
            aspect.clone()
        } else {
            state.input.trim().to_owned()
        };
        let lock = resolution::parse_ratio(&lock_text);
        // 고친 쪽: 참이면 너비
        let edited: std::cell::Cell<Option<bool>> = std::cell::Cell::new(None);
        let (w, h) = (&mut settings.width, &mut settings.height);
        let drag = |ui: &mut egui::Ui,
                    width: f32,
                    value: &mut u32,
                    is_width: bool,
                    edited: &std::cell::Cell<Option<bool>>| {
            let range = resolution::MIN_SIDE..=resolution::MAX_SIDE;
            let field = egui::DragValue::new(value)
                .range(range)
                .speed(f64::from(resolution::STEP))
                .update_while_editing(false);
            if widgets::number(ui, width, field).changed() {
                *value = resolution::snap_side(f64::from(*value));
                edited.set(Some(is_width));
            }
        };
        widgets::pair(
            ui,
            &t!("editor.width"),
            &t!("editor.height"),
            |ui, width| drag(ui, width, w, true, &edited),
            |ui, width| drag(ui, width, h, false, &edited),
        );
        if let Some(by_width) = edited.get() {
            match lock {
                Some((a, b)) => {
                    if by_width {
                        settings.height = resolution::snap_side(f64::from(settings.width) * b / a);
                    } else {
                        settings.width = resolution::snap_side(f64::from(settings.height) * a / b);
                    }
                    let actual = resolution::megapixels(settings.width, settings.height);
                    settings
                        .extra
                        .insert(ASPECT_KEY.into(), lock_text.clone().into());
                    settings
                        .extra
                        .insert(MP_KEY.into(), ((actual * 100.0).round() / 100.0).into());
                }
                None => {
                    // 비율 없이 적은 크기는 「직접 입력」이고 비율 칸은 빈 채로 둔다
                    settings.extra.remove(ASPECT_KEY);
                    settings.extra.remove(MP_KEY);
                    state.custom = true;
                    state.input.clear();
                }
            }
        }
        let actual = resolution::megapixels(settings.width, settings.height);
        widgets::field(ui, "", |ui, _| {
            ui.label(
                egui::RichText::new(t!("editor.size.actual", mp = format!("{actual:.2}")))
                    .weak()
                    .small(),
            );
        });
    });
    end(ui);
    clicked
}

/// 생성 프리셋의 공식 안내 범위를 벗어났으면 그 범위. 상태창에 알린다.
pub fn outside(settings: &Settings, profile: &Profile) -> Option<(f64, f64)> {
    let (low, high) = profile.resolution.megapixels?;
    // 공식 표의 값은 반올림 때문에 실제 MP가 조금 달라, 고른 MP로 판단한다
    let judged = settings
        .extra
        .get(MP_KEY)
        .and_then(|v| v.as_f64())
        .unwrap_or_else(|| {
            resolution::nominal(resolution::megapixels(settings.width, settings.height))
        });
    (judged < low - 1e-9 || judged > high + 1e-9).then_some((low, high))
}
