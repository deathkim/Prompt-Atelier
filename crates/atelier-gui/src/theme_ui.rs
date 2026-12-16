//! 옵션의 색 테마: 고르기, 복제해서 만들기, 색 고치기.

use crate::options::{self, OPTION_FIELD};
use crate::widgets;
use atelier_core::color_theme::{self, ColorTheme};
use atelier_core::config::{Config, Theme};
use atelier_core::t;
use eframe::egui;
use std::path::Path;

type Applied = Option<(String, Option<ColorTheme>)>;

fn builtin_name(id: &str) -> String {
    match id {
        "midnight" => t!("options.colors.midnight"),
        "forest" => t!("options.colors.forest"),
        "rose" => t!("options.colors.rose"),
        "paper" => t!("options.colors.paper"),
        "sky" => t!("options.colors.sky"),
        other => other.to_owned(),
    }
}

/// 고르는 목록의 (id, 이름). 첫 줄은 기본 색이다.
fn listed(user: &[(String, ColorTheme)]) -> Vec<(String, String)> {
    std::iter::once((String::new(), t!("options.colors.default")))
        .chain(
            color_theme::builtin()
                .into_iter()
                .map(|(id, _)| (id.to_owned(), builtin_name(id))),
        )
        .chain(
            user.iter()
                .map(|(id, theme)| (id.clone(), theme.name.clone())),
        )
        .collect()
}

pub fn show(
    ui: &mut egui::Ui,
    root: &Path,
    config: &mut Config,
    applied: &mut Applied,
    problems: &mut Vec<String>,
) {
    let user = color_theme::user(root);
    let items = listed(&user);
    options::row(ui, &t!("options.colors"), |ui| {
        let names: Vec<String> = items.iter().map(|(_, name)| name.clone()).collect();
        let at = items
            .iter()
            .position(|(id, _)| *id == config.color_theme)
            .unwrap_or(0);
        let width = options::field_width(ui, OPTION_FIELD);
        if let Some(index) =
            widgets::dropdown_list(ui, "color_theme", width, &names[at], &names, Some(at))
        {
            config.color_theme = items[index].0.clone();
        }
    });
    options::resettable(ui, config, &["color_theme"]);
    let mine = user.iter().find(|(id, _)| *id == config.color_theme);
    options::row(ui, "", |ui| {
        if ui.button(t!("options.colors.copy")).clicked() {
            // 지금 보이는 색에서 출발한다
            let dark = match config.theme {
                Theme::Dark => true,
                Theme::Light => false,
                Theme::System => ui.visuals().dark_mode,
            };
            let mut theme = applied
                .as_ref()
                .and_then(|(_, c)| c.clone())
                .unwrap_or_else(|| color_theme::base(dark));
            theme.name = format!("{} {}", t!("options.colors.new_name"), user.len() + 1);
            match color_theme::create(root, &theme) {
                Ok(id) => config.color_theme = id,
                Err(error) => problems.push(error.to_string()),
            }
        }
        if ui.button(t!("options.colors.folder")).clicked() {
            let folder = color_theme::folder(root);
            let _ = std::fs::create_dir_all(&folder);
            let _ = std::process::Command::new("explorer").arg(folder).spawn();
        }
        // 지울 테마가 없어도 단추를 감추지 않고 흐리게 둔다
        let delete = egui::Button::new(t!("options.colors.delete"));
        if ui.add_enabled(mine.is_some(), delete).clicked()
            && let Some((id, _)) = mine
        {
            match color_theme::remove(root, id) {
                Ok(()) => {
                    config.color_theme.clear();
                    *applied = None;
                }
                Err(error) => problems.push(error.to_string()),
            }
        }
    });
    let Some((id, theme)) = mine.filter(|(id, _)| *id == config.color_theme) else {
        return;
    };
    let mut edited = theme.clone();
    editor(ui, &mut edited);
    if edited != *theme {
        match color_theme::save(root, id, &edited) {
            // 파일을 다시 읽지 않고 바로 화면에 보인다
            Ok(()) => *applied = Some((id.clone(), Some(edited))),
            Err(error) => problems.push(error.to_string()),
        }
    }
}

fn editor(ui: &mut egui::Ui, theme: &mut ColorTheme) {
    options::row(ui, &t!("options.colors.name"), |ui| {
        let width = options::field_width(ui, OPTION_FIELD);
        ui.add(crate::look::singleline(&mut theme.name).desired_width(width));
    });
    options::row(ui, "", |ui| {
        crate::anim::checkbox(ui, &mut theme.dark, t!("options.colors.dark"));
    });
    let colors = [
        (t!("options.colors.accent"), &mut theme.accent),
        (t!("options.colors.panel"), &mut theme.panel),
        (t!("options.colors.window"), &mut theme.window),
        (t!("options.colors.input"), &mut theme.input),
        (t!("options.colors.button"), &mut theme.button),
        (t!("options.colors.hover"), &mut theme.hover),
        (t!("options.colors.text"), &mut theme.text),
        (t!("options.colors.strong"), &mut theme.strong),
        (t!("options.colors.border"), &mut theme.border),
        (t!("options.colors.warning"), &mut theme.warning),
    ];
    for (label, value) in colors {
        options::row(ui, &label, |ui| {
            let mut color = color_theme::rgb(value).unwrap_or_default();
            if ui.color_edit_button_srgb(&mut color).changed() {
                *value = color_theme::hex(color);
            }
        });
    }
}
