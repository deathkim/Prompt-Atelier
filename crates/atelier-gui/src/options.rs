//! 옵션: 가끔만 바꾸는 설정을 분류해 모은 화면. 검색하면 모든 분류에서 찾는다.

use crate::app::{Action, App, Leave, Modal, PickTarget};
use crate::app_update_ui::Check;
use crate::dialogs::Pick;
use crate::ollama_ui::OllamaAction;
use crate::widgets;
use atelier_core::catalog::KINDS;
use atelier_core::config::{
    Background, CloseAction, Config, CoverFit, FluidTone, Group, ImageView, LmLink, NotifyPicture,
    OllamaExit, PreviewMode, ResultStrip, SoundWhen, Theme, VersionFamilies, WaterTone,
};
use atelier_core::folders::same_folder;
use atelier_core::resolution::RATIOS;
use atelier_core::tagger;
use atelier_core::{i18n, sound, t};
use eframe::egui;
use std::path::PathBuf;

const GROUPS: [(Group, &str); 10] = [
    (Group::About, "options.group.about"),
    (Group::Display, "options.group.display"),
    (Group::Background, "options.group.background"),
    (Group::Generation, "options.group.generation"),
    (Group::Models, "options.group.models"),
    (Group::Comfy, "options.group.comfy"),
    (Group::Analysis, "options.group.analysis"),
    (Group::Translate, "options.group.translate"),
    (Group::Sound, "options.group.sound"),
    (Group::Exit, "options.group.exit"),
];

/// 흐르는 바탕의 슬라이더: 이름 키, 설정 필드, 가장 큰 값
type FluidSlider = (&'static str, fn(&mut Config) -> &mut u32, &'static str, u32);

const FLUID_SLIDERS: [FluidSlider; 7] = [
    (
        "options.fluid.speed",
        |c| &mut c.fluid_speed,
        "fluid_speed",
        300,
    ),
    (
        "options.fluid.size",
        |c| &mut c.fluid_size,
        "fluid_size",
        200,
    ),
    (
        "options.fluid.color",
        |c| &mut c.fluid_color,
        "fluid_color",
        200,
    ),
    (
        "options.fluid.light",
        |c| &mut c.fluid_light,
        "fluid_light",
        200,
    ),
    (
        "options.fluid.dark",
        |c| &mut c.fluid_dark,
        "fluid_dark",
        200,
    ),
    (
        "options.fluid.blur",
        |c| &mut c.fluid_blur,
        "fluid_blur",
        100,
    ),
    (
        "options.fluid.mouse",
        |c| &mut c.fluid_mouse,
        "fluid_mouse",
        200,
    ),
];

const WATER_SLIDERS: [FluidSlider; 3] = [
    (
        "options.water.speed",
        |c| &mut c.water_speed,
        "water_speed",
        300,
    ),
    (
        "options.water.size",
        |c| &mut c.water_size,
        "water_size",
        200,
    ),
    (
        "options.water.light",
        |c| &mut c.water_light,
        "water_light",
        200,
    ),
];

/// 바탕의 종류와 그 값. 유체와 물결의 줄은 여백으로 나누고, 고르지 않은 쪽은 비활성이다
fn options_background(ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
    let group = Group::Background;
    let config = &mut state.config;
    page.item(
        ui,
        group,
        &[
            "options.background",
            "options.background.picture",
            "options.background.fluid",
            "options.background.water",
        ],
        |ui| {
            row(ui, &t!("options.background"), |ui| {
                let items = [
                    (Background::Plain, t!("options.background.picture")),
                    (Background::Fluid, t!("options.background.fluid")),
                    (Background::Water, t!("options.background.water")),
                ];
                crate::anim::choice(ui, "options.background", &mut config.background, &items);
            });
            resettable(ui, config, &["background"]);
        },
    );
    page.item(ui, group, &["options.glass"], |ui| {
        row(ui, &t!("options.glass"), |ui| {
            widgets::whole_slider(ui, &mut config.glass_clarity, 100, "%");
        });
        resettable(ui, config, &["glass_clarity"]);
    });
    let fluid = config.background == Background::Fluid;
    page.item(
        ui,
        group,
        &[
            "options.fluid.tone",
            "options.fluid.tone.picture",
            "options.fluid.tone.mist",
            "options.fluid.tone.gray",
        ],
        |ui| {
            // 줄마다 선이 있어 따로 긋지 않고 띄우기만 한다
            ui.add_space(14.0);
            row(ui, &t!("options.fluid.tone"), |ui| {
                if !fluid {
                    ui.disable();
                }
                let items = [
                    (FluidTone::Picture, t!("options.fluid.tone.picture")),
                    (FluidTone::Mist, t!("options.fluid.tone.mist")),
                    (FluidTone::Gray, t!("options.fluid.tone.gray")),
                ];
                crate::anim::choice(ui, "options.fluid.tone", &mut config.fluid_tone, &items);
            });
            resettable(ui, config, &["fluid_tone"]);
        },
    );
    for (key, value, field, most) in FLUID_SLIDERS {
        page.item(ui, group, &[key], |ui| {
            row(ui, &i18n::text(key, &[]), |ui| {
                if !fluid {
                    ui.disable();
                }
                widgets::whole_slider(ui, value(config), most, "%");
            });
            resettable(ui, config, &[field]);
        });
    }
    let water = config.background == Background::Water;
    page.item(
        ui,
        group,
        &[
            "options.water.tone",
            "options.water.tone.shallow",
            "options.water.tone.emerald",
            "options.water.tone.soft",
        ],
        |ui| {
            ui.add_space(14.0);
            row(ui, &t!("options.water.tone"), |ui| {
                if !water {
                    ui.disable();
                }
                let items = [
                    (WaterTone::Shallow, t!("options.water.tone.shallow")),
                    (WaterTone::Emerald, t!("options.water.tone.emerald")),
                    (WaterTone::Soft, t!("options.water.tone.soft")),
                ];
                crate::anim::choice(ui, "options.water.tone", &mut config.water_tone, &items);
            });
            resettable(ui, config, &["water_tone"]);
        },
    );
    for (key, value, field, most) in WATER_SLIDERS {
        page.item(ui, group, &[key], |ui| {
            row(ui, &i18n::text(key, &[]), |ui| {
                if !water {
                    ui.disable();
                }
                widgets::whole_slider(ui, value(config), most, "%");
            });
            resettable(ui, config, &[field]);
        });
    }
}

/// 설정 열의 글 칸과 드롭다운이 함께 쓰는 너비. 창이 좁으면 `field_width`가 줄인다.
pub const OPTION_FIELD: f32 = 360.0;

/// 제작자의 이름과 페이지(설정 > 정보)
const AUTHOR_NAME: &str = "deathkim";
const AUTHOR_PAGE: &str = "https://github.com/deathkim";
const CIVITAI_KEY_PAGE: &str = "https://civitai.com/user/account";
const HF_TOKEN_PAGE: &str = "https://huggingface.co/settings/tokens";

pub struct OptionsState {
    pub config: Config,
    pub output_text: String,
    pub model_text: String,
    pub group: Group,
    pub search: String,
    /// 종류별 저장 폴더를 펼쳤다
    pub folders_open: bool,
    /// 마지막으로 자동 저장을 시도한 때의 값. 같은 값으로는 다시 시도하지 않는다
    pub tried: String,
    /// 남은 변경 없이 화면을 떠났다. 다른 화면에서 바뀐 값이 있을 수 있어 다시 들어올 때 새로 읽는다
    pub parked: bool,
    /// 새로 넣는 Azure 키. 설정 파일에 넣지 않고, 저장하면 비운다
    pub azure_key: String,
    /// 새로 넣는 CivitAI 키. Azure 키와 같은 방식으로 다룬다
    pub civitai_key: String,
    /// 새로 넣는 Hugging Face 토큰. 같은 방식이다
    pub hf_token: String,
}

impl OptionsState {
    pub fn new(config: &Config) -> OptionsState {
        OptionsState {
            output_text: config.output_root.display().to_string(),
            model_text: config.model_root.display().to_string(),
            config: config.clone(),
            group: Group::default(),
            search: String::new(),
            folders_open: false,
            tried: String::new(),
            parked: false,
            azure_key: String::new(),
            civitai_key: String::new(),
            hf_token: String::new(),
        }
    }

    pub fn dirty(&self, config: &Config) -> bool {
        let mut mine = self.config.clone();
        mine.output_root = PathBuf::from(self.output_text.trim());
        mine.model_root = PathBuf::from(self.model_text.trim());
        mine != *config
    }
}

/// 지금 보일 항목을 고른다. 검색어가 없으면 고른 분류, 있으면 모든 분류에서 이름·설명·선택지를 찾는다.
pub struct Page {
    query: String,
    group: Group,
    headed: Option<Group>,
    /// 이어 그리는 항목의 진하기. 분석 엔진을 바꾼 뒤 새 줄이 옅게 나타난다
    pub fade: f32,
}

impl Page {
    fn new(query: &str, group: Group) -> Page {
        Page {
            query: query.trim().to_lowercase(),
            group,
            headed: None,
            fade: 1.0,
        }
    }

    /// `keys`는 이 항목에 보이는 글의 번역 키
    pub fn item(
        &mut self,
        ui: &mut egui::Ui,
        group: Group,
        keys: &[&str],
        content: impl FnOnce(&mut egui::Ui),
    ) {
        let shown = if self.query.is_empty() {
            group == self.group
        } else {
            keys.iter()
                .any(|key| i18n::text(key, &[]).to_lowercase().contains(&self.query))
        };
        if !shown {
            return;
        }
        if self.headed != Some(group) {
            if self.headed.is_some() {
                ui.add_space(14.0);
            }
            let name = GROUPS
                .iter()
                .find(|(g, _)| *g == group)
                .map(|(_, name)| i18n::text(name, &[]))
                .unwrap_or_default();
            crate::look::section_title(ui, &name);
            self.headed = Some(group);
        }
        // 자식 화면을 만들면 첫 줄의 구분선이 빠지므로 같은 화면에서 옅게 했다 되돌린다
        let before = ui.opacity();
        ui.multiply_opacity(if group == Group::Analysis {
            self.fade
        } else {
            1.0
        });
        content(ui);
        ui.set_opacity(before);
    }
}

/// 설정의 모든 줄 이름. 분류를 옮겨도 값 열이 같은 자리에 있도록 미리 잰다
const ROW_LABELS: &[&str] = &[
    "models.names",
    "models.title",
    "options.about.author",
    "options.about.license",
    "options.about.version",
    "options.analysis.autostart",
    "options.analysis.backend",
    "options.analysis.exe",
    "options.analysis.exit",
    "options.analysis.keep",
    "options.analysis.model",
    "options.analysis.style",
    "options.analysis.tag_model",
    "options.analysis.tags",
    "options.azure.deployment",
    "options.azure.endpoint",
    "options.azure.key",
    "options.background",
    "options.blur",
    "options.civitai",
    "options.civitai.key",
    "options.cli.login",
    "options.cli.model",
    "options.cli.path",
    "options.comfy.attention",
    "options.comfy.autostart",
    "options.comfy.dir",
    "options.comfy.exit",
    "options.comfy.extra",
    "options.comfy.log",
    "options.comfy.python",
    "options.comfy.vram",
    "options.corner",
    "options.default_preset",
    "options.default_resolution",
    "options.download",
    "options.exit.close",
    "options.exit.confirm",
    "options.exit.quit",
    "options.fluid.blur",
    "options.fluid.color",
    "options.fluid.dark",
    "options.fluid.light",
    "options.fluid.mouse",
    "options.fluid.size",
    "options.fluid.speed",
    "options.fluid.tone",
    "options.folders",
    "options.font",
    "options.glass",
    "options.hf.token",
    "options.language",
    "options.lm",
    "options.lm.examples",
    "options.lora",
    "options.models.cover",
    "options.models.folder",
    "options.models.thumbnails",
    "options.notify",
    "options.notify.background",
    "options.notify.picture",
    "options.output.label",
    "options.preview",
    "options.scale",
    "options.show_source",
    "options.shown_presets",
    "options.sound",
    "options.sound.done",
    "options.sound.failed",
    "options.sound.when",
    "options.strip",
    "options.system_frame",
    "options.theme",
    "options.translate",
    "options.translate.order",
    "options.url",
    "options.version_summary",
    "options.versions",
    "options.versions.gated",
    "options.view",
    "options.water.light",
    "options.water.size",
    "options.water.speed",
    "options.water.tone",
    "options.wd14.character",
    "options.wd14.exclude",
    "options.wd14.general",
];

/// 옵션 한 줄: 왼쪽 열에 항목 이름, 오른쪽 열에 설정.
pub fn row(ui: &mut egui::Ui, label: &str, content: impl FnOnce(&mut egui::Ui)) {
    widgets::setting(ui, label, content);
    ui.add_space(widgets::OPTION_PAD);
}

/// 글 칸의 너비. 설정 열보다 넓어지지 않고, 뒤에 놓는 단추의 자리를 남긴다.
pub fn field_width(ui: &egui::Ui, wanted: f32) -> f32 {
    wanted.min(ui.available_width() - 110.0).max(140.0)
}

/// 초기화 아이콘이 견주는 값: 화면을 그리기 시작할 때의 설정과 처음 설정
#[derive(Clone)]
struct Defaults(std::sync::Arc<(serde_json::Value, serde_json::Value)>);

fn defaults_key() -> egui::Id {
    egui::Id::unique("option_defaults")
}

/// 방금 그린 설정 줄의 조절칸 바로 오른쪽에 「기본값으로」 아이콘을 둔다. 처음 값이면 보이지 않는다
pub fn resettable(ui: &mut egui::Ui, config: &mut Config, fields: &[&str]) {
    let Some(row) = widgets::last_row(ui.ctx()) else {
        return;
    };
    let Some(Defaults(values)) = ui.data(|d| d.get_temp::<Defaults>(defaults_key())) else {
        return;
    };
    let (now, first) = &*values;
    let changed = fields.iter().any(|f| now.get(f) != first.get(f));
    let side = ui.spacing().interact_size.y;
    let left = (row.right() + 8.0).min(ui.max_rect().right() - side);
    let rect = egui::Rect::from_min_size(egui::pos2(left, row.top()), egui::vec2(side, side));
    let mut icon = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(("reset", fields.first()))
            .max_rect(rect),
    );
    // 비활성 줄은 아이콘도 함께 흐리게 두고 누름을 받지 않는다
    if widgets::last_row_off(icon.ctx()) {
        icon.disable();
    }
    if widgets::reset_icon(&mut icon, &t!("options.reset.item"), changed) {
        config.restore_fields(first, fields);
    }
}

/// 이름과 선택지 단추들
fn choices<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) {
    choices_as(ui, label, label, value, options);
}

/// 같은 이름의 선택지가 한 화면에 둘이면 `id`를 달리 줘야 움직임이 섞이지 않는다
fn choices_as<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    id: &str,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) {
    row(ui, &i18n::text(label, &[]), |ui| {
        let items: Vec<(T, String)> = options
            .iter()
            .map(|(choice, name)| (*choice, i18n::text(name, &[])))
            .collect();
        crate::anim::choice(ui, id, value, &items);
    });
}

/// 켜고 끄는 항목. 이름은 왼쪽 열에 둔다.
fn toggle(ui: &mut egui::Ui, label: &str, value: &mut bool) {
    row(ui, &i18n::text(label, &[]), |ui| {
        crate::anim::checkbox(ui, value, t!("options.on"));
    });
}

pub fn style_item(ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
    let keys = ["options.analysis", "options.analysis.style"];
    page.item(ui, Group::Analysis, &keys, |ui| {
        toggle(
            ui,
            "options.analysis.style",
            &mut state.config.style_analysis,
        );
        resettable(ui, &mut state.config, &["style_analysis"]);
    });
}

/// 「태그 참고」와 쓸 태그 모델. 태그 모델이 하나도 없으면 조용히 잠긴다
pub fn tag_items(ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
    let keys = [
        "options.analysis",
        "options.analysis.tags",
        "options.analysis.tag_model",
    ];
    page.item(ui, Group::Analysis, &keys, |ui| {
        let folder = tagger::folder(&state.config);
        let names = tagger::installed(&folder);
        row(ui, &t!("options.analysis.tags"), |ui| {
            ui.add_enabled_ui(!names.is_empty(), |ui| {
                crate::anim::checkbox(ui, &mut state.config.tag_reference, t!("options.on"));
            });
        });
        resettable(ui, &mut state.config, &["tag_reference"]);
        row(ui, &t!("options.analysis.tag_model"), |ui| {
            let chosen = tagger::chosen(&folder, &state.config.tagger_model);
            let at = chosen.and_then(|c| names.iter().position(|n| *n == c));
            ui.add_enabled_ui(state.config.tag_reference && !names.is_empty(), |ui| {
                if let Some(index) = widgets::dropdown_list(
                    ui,
                    "tagger_models",
                    field_width(ui, OPTION_FIELD),
                    at.map_or("", |i| names[i].as_str()),
                    &names,
                    at,
                ) {
                    state.config.tagger_model = names[index].clone();
                }
            });
        });
        resettable(ui, &mut state.config, &["tagger_model"]);
    });
}

impl App {
    /// 저장하지 않은 값을 버리고 새로 읽는다. 보던 분류는 지킨다.
    pub fn reload_options(&mut self) {
        let place = self.options.as_ref().map(|o| (o.group, o.search.clone()));
        let mut state = OptionsState::new(&self.config);
        if let Some((group, search)) = place {
            (state.group, state.search) = (group, search);
        }
        self.options = Some(state);
    }

    /// 옵션 화면을 떠난다. 글 칸에서 쓰던 값도 저장한다(화면 안에서는 칸을 벗어나야 저장된다)
    pub fn leave_options(&mut self) {
        self.auto_save_options();
        let clean = self
            .options
            .as_ref()
            .is_some_and(|o| !o.dirty(&self.config));
        if let Some(options) = self.options.as_mut() {
            options.parked = clean;
        }
    }

    /// 옵션 화면에 다시 들어온다. 옛 값을 그대로 두면 자동 저장이 다른 화면에서 바꾼 설정을 되돌린다
    pub fn enter_options(&mut self) {
        if self.options.as_ref().is_some_and(|o| o.parked) {
            self.reload_options();
        }
    }

    pub fn options_screen(&mut self, ui: &mut egui::Ui) {
        let Some(mut state) = self.options.take() else {
            self.options = Some(OptionsState::new(&self.config));
            return;
        };
        let dirty = state.dirty(&self.config);
        // 옵션은 바꾸는 즉시 저장한다. 글 칸을 고치는 중에는 칸을 벗어난 뒤에 저장한다.
        let signature =
            serde_json::to_string(&(&state.config, &state.output_text, &state.model_text))
                .unwrap_or_default();
        // 자동 저장을 이미 시도했는데도 남은 변경만 단추를 보인다. 시도하는 프레임에는 보이지 않아 깜빡이지 않는다.
        let failed_before = dirty && signature == state.tried;
        if dirty
            && signature != state.tried
            && !ui.ctx().text_edit_focused()
            && self.modal.is_none()
            && !ui.input(|i| i.pointer.any_down())
        {
            state.tried = signature;
            self.actions.push(Action::AutoSaveOptions);
        }
        // 자동 저장이 못 한 변경(잘못된 주소, 폴더 이동 확인)만 남아 있을 때 단추가 나타난다
        if failed_before {
            ui.horizontal(|ui| {
                if ui.button(t!("common.save")).clicked() {
                    self.actions.push(Action::SaveOptions { confirmed: false });
                }
                if ui.button(t!("common.revert")).clicked() {
                    self.actions.push(Action::ResetOptions);
                }
            });
            ui.separator();
        }
        let side = egui::Frame::new().outer_margin(egui::Margin {
            left: crate::look::EDGE,
            right: 0,
            top: crate::look::GAP,
            bottom: crate::look::EDGE,
        });
        egui::Panel::left("option_groups")
            .resizable(false)
            .exact_size(210.0)
            .frame(side)
            .show_separator_line(false)
            .show(ui, |ui| {
                // 판은 유리다(모델 > 받기의 왼쪽 판과 같은 모습). 마지막 분류 아래까지만 두른다
                let around = ui.max_rect();
                let dark = ui.visuals().dark_mode;
                let glass = ui.painter().add(egui::Shape::Noop);
                let inner = around.shrink(12.0);
                let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(inner));
                let ui = &mut ui;
                ui.add(crate::look::search(&mut state.search).desired_width(f32::INFINITY));
                ui.add_space(6.0);
                let searching = !state.search.trim().is_empty();
                if !searching && self.modal.is_none() && !egui::Popup::is_any_open(ui.ctx()) {
                    let nav = crate::keys::read(ui.ctx());
                    let at = GROUPS
                        .iter()
                        .position(|(g, _)| *g == state.group)
                        .unwrap_or(0);
                    // 분류는 한 화면에 다 보여서 PgUp·PgDn도 처음·끝으로 간다
                    let next = if nav.dy != 0 {
                        widgets::moved(at, nav.dy, GROUPS.len())
                    } else {
                        crate::keys::jumped(at, nav, GROUPS.len(), GROUPS.len())
                    };
                    if next != at {
                        state.group = GROUPS[next].0;
                    }
                }
                // 모델 탭의 분류 줄과 같은 간격(30)
                ui.spacing_mut().item_spacing.y = 30.0 - ui.spacing().interact_size.y;
                let mut tabs = crate::anim::Tabs::begin(ui, "option_groups").bare();
                let full = ui.available_width();
                for (group, name) in GROUPS {
                    if tabs.tab_min(
                        ui,
                        !searching && state.group == group,
                        &i18n::text(name, &[]),
                        full,
                    ) {
                        state.group = group;
                        state.search.clear();
                    }
                }
                tabs.finish(ui);
                let mut panel = around;
                panel.max.y = (ui.min_rect().bottom() + 12.0).min(around.max.y);
                ui.painter()
                    .set(glass, crate::look::panel_shape(panel, dark));
            });
        let mut page_frame = crate::look::board(
            ui,
            crate::look::GAP,
            crate::look::EDGE,
            crate::look::GAP,
            crate::look::EDGE,
        );
        // 가리킨 줄의 띠가 판 좌우에서 같은 틈을 두게 여백을 넓힌다
        page_frame.inner_margin.left = 16;
        page_frame.inner_margin.right = 16;
        // 언어의 처음 값은 처음 실행할 때처럼 윈도우 사용자 언어다
        let defaults = {
            let first = Config {
                language: atelier_core::config::first_language(&self.library.root),
                ..Default::default()
            };
            Defaults(std::sync::Arc::new((
                serde_json::to_value(&state.config).unwrap_or_default(),
                serde_json::to_value(&first).unwrap_or_default(),
            )))
        };
        ui.data_mut(|d| d.insert_temp(defaults_key(), defaults));
        widgets::set_row_gutter(ui.ctx(), ui.spacing().interact_size.y + 8.0);
        egui::CentralPanel::default()
            .frame(page_frame)
            .show(ui, |ui| {
                crate::look::on_card(ui);
                egui::ScrollArea::vertical()
                    .id_salt("option_rows")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        widgets::form(ui, "options", |ui| {
                            for key in ROW_LABELS {
                                widgets::reserve_label(ui, &i18n::text(key, &[]));
                            }
                            let mut page = Page::new(&state.search, state.group);
                            if options_about(ui, &mut page, self.updater.check) {
                                self.check_update(ui.ctx(), true);
                            }
                            self.options_display(ui, &mut state, &mut page);
                            options_background(ui, &mut state, &mut page);
                            self.options_generation(ui, &mut state, &mut page);
                            self.options_models(ui, &mut state, &mut page);
                            self.options_comfy(ui, &mut state, &mut page);
                            self.options_analysis(ui, &mut state, &mut page);
                            self.options_translate(ui, &mut state, &mut page);
                            self.options_sound(ui, &mut state, &mut page);
                            self.options_exit(ui, &mut state, &mut page);
                            if page.headed.is_none() {
                                ui.label(t!("options.search.none"));
                            }
                        });
                    });
            });
        widgets::set_row_gutter(ui.ctx(), 0.0);
        self.options = Some(state);
    }

    fn options_display(&mut self, ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
        let group = Group::Display;
        let config = &mut state.config;
        page.item(
            ui,
            group,
            &[
                "options.theme",
                "options.theme.system",
                "options.theme.light",
                "options.theme.dark",
            ],
            |ui| {
                // 색 테마를 고르면 밝기는 테마가 정한다
                row(ui, &t!("options.theme"), |ui| {
                    if !config.color_theme.is_empty() {
                        ui.disable();
                    }
                    let items = [
                        (Theme::System, t!("options.theme.system")),
                        (Theme::Light, t!("options.theme.light")),
                        (Theme::Dark, t!("options.theme.dark")),
                    ];
                    crate::anim::choice(ui, "options.theme", &mut config.theme, &items);
                });
                resettable(ui, config, &["theme"]);
            },
        );
        page.item(
            ui,
            group,
            &["options.colors", "options.colors.copy"],
            |ui| {
                crate::theme_ui::show(
                    ui,
                    &self.library.root,
                    config,
                    &mut self.look_colors,
                    &mut self.problems,
                );
            },
        );
        page.item(ui, group, &["options.corner"], |ui| {
            row(ui, &t!("options.corner"), |ui| {
                crate::widgets::whole_slider(ui, &mut config.corner_radius, 24, "");
            });
            resettable(ui, config, &["corner_radius"]);
        });
        page.item(ui, group, &["options.scale"], |ui| {
            row(ui, &t!("options.scale"), |ui| {
                let items: Vec<(f32, String)> = [
                    ("options.scale.small", 0.9),
                    ("options.scale.normal", 1.0),
                    ("options.scale.large", 1.1),
                    ("options.scale.larger", 1.25),
                    ("options.scale.largest", 1.5),
                ]
                .into_iter()
                .map(|(label, value)| (value, t!(label)))
                .collect();
                crate::anim::choice(ui, "ui_scale", &mut config.ui_scale, &items);
                ui.label(format!("{:.0}%", config.ui_scale * 100.0));
            });
            resettable(ui, config, &["ui_scale"]);
        });
        page.item(ui, group, &["options.language"], |ui| {
            row(ui, &t!("options.language"), |ui| {
                let languages = atelier_core::i18n::languages(&self.library.root);
                let current = languages
                    .iter()
                    .find(|(code, _)| *code == config.language)
                    .map_or_else(|| config.language.clone(), |(_, name)| name.clone());
                let names: Vec<String> = languages.iter().map(|(_, name)| name.clone()).collect();
                let at = languages
                    .iter()
                    .position(|(code, _)| *code == config.language);
                if let Some(index) = widgets::dropdown_list(
                    ui,
                    "language",
                    field_width(ui, OPTION_FIELD),
                    &current,
                    &names,
                    at,
                ) {
                    config.language = languages[index].0.clone();
                }
            });
            resettable(ui, config, &["language"]);
        });
        page.item(ui, group, &["options.font"], |ui| {
            row(ui, &t!("options.font"), |ui| {
                font_choice(ui, config, &self.library.root)
            });
            resettable(ui, config, &["ui_fonts"]);
        });
        page.item(
            ui,
            group,
            &[
                "options.strip",
                "options.strip.two",
                "options.strip.always",
                "options.strip.hidden",
            ],
            |ui| {
                choices(
                    ui,
                    "options.strip",
                    &mut config.result_strip,
                    &[
                        (ResultStrip::TwoOrMore, "options.strip.two"),
                        (ResultStrip::Always, "options.strip.always"),
                        (ResultStrip::Hidden, "options.strip.hidden"),
                    ],
                );
                resettable(ui, config, &["result_strip"]);
            },
        );
        page.item(
            ui,
            group,
            &["options.view", "options.view.window", "options.view.inside"],
            |ui| {
                choices(
                    ui,
                    "options.view",
                    &mut config.image_view,
                    &[
                        (ImageView::NewWindow, "options.view.window"),
                        (ImageView::InWindow, "options.view.inside"),
                    ],
                );
                resettable(ui, config, &["image_view"]);
            },
        );
        page.item(ui, group, &["options.system_frame"], |ui| {
            toggle(ui, "options.system_frame", &mut config.system_frame);
            resettable(ui, config, &["system_frame"]);
        });
        page.item(ui, group, &["options.show_source"], |ui| {
            toggle(ui, "options.show_source", &mut config.show_source);
            resettable(ui, config, &["show_source"]);
        });
        page.item(
            ui,
            group,
            &[
                "options.models.thumbnails",
                "options.models.thumbnails.help",
            ],
            |ui| {
                row(ui, &t!("options.models.thumbnails"), |ui| {
                    crate::anim::checkbox(ui, &mut config.model_thumbnails, t!("options.on"));
                    widgets::help(ui, &t!("options.models.thumbnails.help"));
                });
                resettable(ui, config, &["model_thumbnails"]);
            },
        );
        page.item(
            ui,
            group,
            &[
                "options.models.cover",
                "options.models.cover.whole",
                "options.models.cover.fill",
            ],
            |ui| {
                choices(
                    ui,
                    "options.models.cover",
                    &mut config.model_cover,
                    &[
                        (CoverFit::Whole, "options.models.cover.whole"),
                        (CoverFit::Fill, "options.models.cover.fill"),
                    ],
                );
                resettable(ui, config, &["model_cover"]);
            },
        );
        page.item(
            ui,
            group,
            &["models.names", "options.models.names.help"],
            |ui| {
                row(ui, &t!("models.names"), |ui| {
                    let styles = crate::model_tab::name_styles();
                    let names: Vec<String> = styles.iter().map(|(_, n)| n.clone()).collect();
                    let at = styles
                        .iter()
                        .position(|(s, _)| *s == config.model_names)
                        .unwrap_or(0);
                    if let Some(index) = widgets::dropdown_list(
                        ui,
                        "option_names",
                        field_width(ui, OPTION_FIELD),
                        &names[at],
                        &names,
                        Some(at),
                    ) {
                        config.model_names = styles[index].0;
                    }
                    widgets::help(ui, &t!("options.models.names.help"));
                });
                resettable(ui, config, &["model_names"]);
            },
        );
        page.item(ui, group, &["options.blur", "options.blur.help"], |ui| {
            row(ui, &t!("options.blur"), |ui| {
                crate::anim::checkbox(ui, &mut config.blur_adult, t!("options.on"));
                widgets::help(ui, &t!("options.blur.help"));
            });
            resettable(ui, config, &["blur_adult"]);
        });
        page.item(ui, group, &["options.version_summary"], |ui| {
            toggle(ui, "options.version_summary", &mut config.version_summary);
            resettable(ui, config, &["version_summary"]);
        });
    }

    fn options_generation(&mut self, ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
        let group = Group::Generation;
        page.item(ui, group, &["options.default_preset"], |ui| {
            row(ui, &t!("options.default_preset"), |ui| {
                // 첫 칸은 「마지막 사용」, 그 아래는 고정할 프리셋
                let names: Vec<String> = std::iter::once(t!("options.default_preset.last"))
                    .chain(self.profiles.iter().map(widgets::preset_name))
                    .collect();
                let at = if state.config.follow_last_profile {
                    Some(0)
                } else {
                    self.profiles
                        .iter()
                        .position(|p| p.id == state.config.default_profile)
                        .map(|index| index + 1)
                };
                let current = at.map_or_else(
                    || state.config.default_profile.clone(),
                    |index| names[index].clone(),
                );
                if let Some(index) = widgets::dropdown_list(
                    ui,
                    "default_profile",
                    field_width(ui, OPTION_FIELD),
                    &current,
                    &names,
                    at,
                ) {
                    state.config.follow_last_profile = index == 0;
                    if index > 0 {
                        state.config.default_profile = self.profiles[index - 1].id.clone();
                    }
                }
            });
            resettable(
                ui,
                &mut state.config,
                &["default_profile", "follow_last_profile"],
            );
        });
        page.item(
            ui,
            group,
            &["options.shown_presets", "options.shown_presets.help"],
            |ui| {
                row(ui, &t!("options.shown_presets"), |ui| {
                    let all: Vec<String> = self.profiles.iter().map(|p| p.id.clone()).collect();
                    for profile in &self.profiles {
                        let mut on = state.config.profile_shown(&profile.id, None);
                        // 기본 프리셋은 목록에서 뺄 수 없어 눌러도 그대로다
                        let locked = state.config.pinned_profile(&profile.id);
                        if ui
                            .add_enabled_ui(!locked, |ui| {
                                crate::anim::checkbox(ui, &mut on, widgets::preset_name(profile))
                                    .changed()
                            })
                            .inner
                        {
                            state.config.set_profile_shown(&profile.id, on, &all);
                        }
                    }
                    widgets::help(ui, &t!("options.shown_presets.help"));
                });
                resettable(ui, &mut state.config, &["shown_profiles"]);
            },
        );
        page.item(
            ui,
            group,
            &[
                "options.default_resolution",
                "options.default_resolution.help",
                "editor.ratio",
                "editor.megapixels",
            ],
            |ui| {
                row(ui, &t!("options.default_resolution"), |ui| {
                    let name = |id: &str| {
                        RATIOS.iter().find(|r| r.id == id).map_or_else(
                            || t!("options.default_resolution.preset"),
                            |r| format!("{} · {}", r.id, i18n::text(r.label, &[])),
                        )
                    };
                    let current = name(&state.config.default_aspect);
                    let ids: Vec<&str> = std::iter::once("")
                        .chain(RATIOS.iter().map(|r| r.id))
                        .collect();
                    let names: Vec<String> = ids.iter().map(|id| name(id)).collect();
                    let at = ids.iter().position(|id| *id == state.config.default_aspect);
                    if let Some(index) = widgets::dropdown_list(
                        ui,
                        "default_aspect",
                        field_width(ui, OPTION_FIELD),
                        &current,
                        &names,
                        at,
                    ) {
                        state.config.default_aspect = ids[index].to_owned();
                    }
                    if !state.config.default_aspect.is_empty() {
                        ui.add(
                            egui::DragValue::new(&mut state.config.default_megapixels)
                                .range(0.1..=8.0)
                                .speed(0.01)
                                .custom_formatter(|v, _| format!("{v:.2}")),
                        );
                    }
                    widgets::help(ui, &t!("options.default_resolution.help"));
                });
                resettable(
                    ui,
                    &mut state.config,
                    &["default_aspect", "default_megapixels"],
                );
            },
        );
        let preview_keys = [
            "options.preview",
            "options.preview.auto",
            "options.preview.sharp",
            "options.preview.blurry",
            "options.preview.off",
            "options.preview.auto.help",
            "options.preview.sharp.help",
            "options.preview.blurry.help",
            "options.preview.off.help",
        ];
        page.item(ui, group, &preview_keys, |ui| {
            row(ui, &t!("options.preview"), |ui| {
                let choices = [
                    (
                        PreviewMode::Auto,
                        "options.preview.auto",
                        "options.preview.auto.help",
                    ),
                    (
                        PreviewMode::Sharp,
                        "options.preview.sharp",
                        "options.preview.sharp.help",
                    ),
                    (
                        PreviewMode::Blurry,
                        "options.preview.blurry",
                        "options.preview.blurry.help",
                    ),
                    (
                        PreviewMode::Off,
                        "options.preview.off",
                        "options.preview.off.help",
                    ),
                ];
                let items: Vec<(PreviewMode, String)> = choices
                    .iter()
                    .map(|(value, name, _)| (*value, t!(*name)))
                    .collect();
                let hints: Vec<String> = choices.iter().map(|(_, _, help)| t!(*help)).collect();
                crate::anim::choice_hinted(
                    ui,
                    "preview_mode",
                    &mut state.config.preview_mode,
                    &items,
                    &hints,
                );
            });
            resettable(ui, &mut state.config, &["preview_mode"]);
        });
        page.item(
            ui,
            group,
            &["options.output", "options.output.label"],
            |ui| {
                row(ui, &t!("options.output.label"), |ui| {
                    let field = ui.add(
                        crate::look::singleline(&mut state.output_text)
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                    let chosen = PathBuf::from(state.output_text.trim());
                    if !chosen.is_dir() {
                        crate::status::flag(ui, field.rect, &t!("options.output.missing"));
                    } else if let Some(comfy) = self
                        .lists
                        .output_dir
                        .as_ref()
                        .filter(|comfy| !same_folder(comfy, &chosen))
                    {
                        crate::status::flag(
                            ui,
                            field.rect,
                            &t!("options.output.mismatch", path = comfy.display()),
                        );
                    }
                    if ui.button(t!("options.output.pick")).clicked() {
                        self.actions.push(Action::Pick(
                            PickTarget::OutputFolder,
                            Pick::Folder,
                            Some(PathBuf::from(state.output_text.trim())),
                        ));
                    }
                });
                let chosen = PathBuf::from(state.output_text.trim());
                if self
                    .lists
                    .output_dir
                    .as_ref()
                    .is_some_and(|comfy| chosen.is_dir() && same_folder(comfy, &chosen))
                {
                    row(ui, "", |ui| {
                        ui.label(t!("options.output.same"));
                    });
                }
                row(ui, "", |ui| {
                    if let Some(comfy) = self.lists.output_dir.clone() {
                        if ui
                            .button(t!("options.output.use_comfy"))
                            .on_hover_text(comfy.display().to_string())
                            .clicked()
                        {
                            state.output_text = comfy.display().to_string();
                        }
                    } else {
                        ui.label(egui::RichText::new(t!("options.output.unknown")).weak());
                    }
                    if ui.button(t!("common.refresh")).clicked() {
                        self.actions.push(Action::RefreshLists);
                    }
                });
            },
        );
        page.item(ui, group, &["options.lora", "options.lora.note"], |ui| {
            row(ui, &t!("options.lora"), |ui| {
                if ui.button(t!("options.lora.open")).clicked() {
                    self.actions.push(Action::Go(Leave::ModelLibrary));
                }
                widgets::help(ui, &t!("options.lora.note"));
            });
        });
    }

    fn options_models(&mut self, ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
        let group = Group::Models;
        page.item(
            ui,
            group,
            &["options.models", "options.models.folder"],
            |ui| {
                row(ui, &t!("options.models.folder"), |ui| {
                    let field = ui.add(
                        crate::look::singleline(&mut state.model_text)
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                    if state.config.model_thumbnails
                        && !PathBuf::from(state.model_text.trim()).is_dir()
                    {
                        crate::status::flag(ui, field.rect, &t!("options.models.missing"));
                    }
                    if ui.button(t!("common.select")).clicked() {
                        self.actions.push(Action::Pick(
                            PickTarget::ModelFolder,
                            Pick::Folder,
                            Some(PathBuf::from(state.model_text.trim())),
                        ));
                    }
                });
            },
        );
        page.item(ui, group, &["options.civitai"], |ui| {
            row(ui, &t!("options.civitai"), |ui| {
                crate::anim::checkbox(ui, &mut state.config.civitai_lookup, t!("options.on"));
            });
            resettable(ui, &mut state.config, &["civitai_lookup"]);
        });
        page.item(
            ui,
            group,
            &[
                "options.versions",
                "options.versions.same",
                "options.versions.all",
                "options.versions.help",
            ],
            |ui| {
                row(ui, &t!("options.versions"), |ui| {
                    let items = [
                        (VersionFamilies::Same, t!("options.versions.same")),
                        (VersionFamilies::All, t!("options.versions.all")),
                    ];
                    crate::anim::choice(
                        ui,
                        "options.versions",
                        &mut state.config.version_families,
                        &items,
                    );
                    widgets::help(ui, &t!("options.versions.help"));
                });
                resettable(ui, &mut state.config, &["version_families"]);
            },
        );
        page.item(ui, group, &["options.versions.gated"], |ui| {
            toggle(
                ui,
                "options.versions.gated",
                &mut state.config.hide_gated_versions,
            );
            resettable(ui, &mut state.config, &["hide_gated_versions"]);
        });
        page.item(
            ui,
            group,
            &[
                "options.lm",
                "options.lm.auto",
                "options.lm.on",
                "options.lm.off",
            ],
            |ui| {
                choices(
                    ui,
                    "options.lm",
                    &mut state.config.lora_manager,
                    &[
                        (LmLink::Auto, "options.lm.auto"),
                        (LmLink::On, "options.lm.on"),
                        (LmLink::Off, "options.lm.off"),
                    ],
                );
            },
        );
        page.item(
            ui,
            group,
            &["options.lm.examples", "options.lm.examples.move"],
            |ui| {
                row(ui, &t!("options.lm.examples"), |ui| {
                    // LoRA Manager에 예시 폴더가 있고, 옮길 것이 남아 있을 때만 누를 수 있다
                    let target = atelier_core::lora_manager::active().and_then(|a| a.example_root);
                    let waiting =
                        std::fs::read_dir(self.library.root.join("data").join("examples"))
                            .is_ok_and(|mut entries| entries.next().is_some());
                    if ui
                        .add_enabled(
                            target.is_some() && waiting,
                            egui::Button::new(t!("options.lm.examples.move")),
                        )
                        .clicked()
                    {
                        self.actions.push(Action::MoveExamples);
                    }
                });
            },
        );
        page.item(
            ui,
            group,
            &["options.civitai", "options.civitai.key"],
            |ui| {
                row(ui, &t!("options.civitai.key"), |ui| {
                    let hint = if self.civitai_key_saved {
                        t!("options.civitai.key.saved")
                    } else {
                        String::new()
                    };
                    ui.add(
                        crate::look::singleline(&mut state.civitai_key)
                            .password(true)
                            .hint_text(hint)
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                    let target = atelier_core::credential::CIVITAI_KEY;
                    if ui
                        .add_enabled(
                            !state.civitai_key.trim().is_empty(),
                            egui::Button::new(t!("common.save")),
                        )
                        .clicked()
                    {
                        match atelier_core::credential::write(target, &state.civitai_key) {
                            Ok(()) => {
                                state.civitai_key.clear();
                                self.civitai_key_saved = true;
                            }
                            Err(error) => self.problem(error.to_string()),
                        }
                    }
                    if ui
                        .add_enabled(
                            self.civitai_key_saved,
                            egui::Button::new(t!("options.civitai.key.delete")),
                        )
                        .clicked()
                    {
                        match atelier_core::credential::delete(target) {
                            Ok(()) => self.civitai_key_saved = false,
                            Err(error) => self.problem(error.to_string()),
                        }
                    }
                    if ui.link(t!("options.civitai.key.get")).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(CIVITAI_KEY_PAGE));
                    }
                });
            },
        );
        page.item(ui, group, &["options.hf.token"], |ui| {
            row(ui, &t!("options.hf.token"), |ui| {
                let hint = if self.hf_token_saved {
                    t!("options.civitai.key.saved")
                } else {
                    String::new()
                };
                ui.add(
                    crate::look::singleline(&mut state.hf_token)
                        .password(true)
                        .hint_text(hint)
                        .desired_width(field_width(ui, OPTION_FIELD)),
                );
                let target = atelier_core::credential::HF_TOKEN;
                if ui
                    .add_enabled(
                        !state.hf_token.trim().is_empty(),
                        egui::Button::new(t!("common.save")),
                    )
                    .clicked()
                {
                    match atelier_core::credential::write(target, &state.hf_token) {
                        Ok(()) => {
                            state.hf_token.clear();
                            self.hf_token_saved = true;
                        }
                        Err(error) => self.problem(error.to_string()),
                    }
                }
                if ui
                    .add_enabled(
                        self.hf_token_saved,
                        egui::Button::new(t!("options.hf.token.delete")),
                    )
                    .clicked()
                {
                    match atelier_core::credential::delete(target) {
                        Ok(()) => self.hf_token_saved = false,
                        Err(error) => self.problem(error.to_string()),
                    }
                }
                if ui.link(t!("options.hf.token.get")).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(HF_TOKEN_PAGE));
                }
            });
        });
        page.item(
            ui,
            group,
            &[
                "options.download",
                "options.download.on",
                "options.download.off",
                "options.download.help",
            ],
            |ui| {
                row(ui, &t!("options.download"), |ui| {
                    crate::anim::choice(
                        ui,
                        "download_enabled",
                        &mut state.config.download_enabled,
                        &[
                            (true, t!("options.download.on")),
                            (false, t!("options.download.off")),
                        ],
                    );
                    widgets::help(ui, &t!("options.download.help"));
                });
                resettable(ui, &mut state.config, &["download_enabled"]);
            },
        );
        page.item(
            ui,
            group,
            &["options.folders", "options.folders.help", "options.models"],
            |ui| {
                let searching = !state.search.trim().is_empty();
                row(ui, &t!("options.folders"), |ui| {
                    if !searching {
                        let label = if state.folders_open {
                            t!("options.folders.hide")
                        } else {
                            t!("options.folders.show")
                        };
                        let both = [t!("options.folders.hide"), t!("options.folders.show")];
                        if ui.add(widgets::steady_button(ui, &label, &both)).clicked() {
                            state.folders_open = !state.folders_open;
                        }
                    }
                    widgets::help(ui, &t!("options.folders.help"));
                });
                let mut preview = state.config.clone();
                preview.model_root = PathBuf::from(state.model_text.trim());
                let shown = if state.folders_open || searching {
                    KINDS.len()
                } else {
                    0
                };
                for (index, kind) in KINDS.into_iter().enumerate().take(shown) {
                    row(ui, kind, |ui| {
                        let mut text = state
                            .config
                            .model_folders
                            .get(kind)
                            .cloned()
                            .unwrap_or_default();
                        let standard = preview.model_root.join(kind).display().to_string();
                        if ui
                            .add(
                                crate::look::singleline(&mut text)
                                    .hint_text(standard)
                                    .desired_width(field_width(ui, OPTION_FIELD)),
                            )
                            .changed()
                        {
                            if text.trim().is_empty() {
                                state.config.model_folders.remove(kind);
                            } else {
                                state.config.model_folders.insert(kind.to_owned(), text);
                            }
                        }
                        if ui.button(t!("common.select")).clicked() {
                            let start = atelier_core::catalog::kind_folder(&preview, kind);
                            self.actions.push(Action::Pick(
                                PickTarget::KindFolder(index),
                                Pick::Folder,
                                Some(start),
                            ));
                        }
                    });
                }
            },
        );
        // 받기 목록은 모델 탭에 있다. 검색 결과에는 그리로 가는 단추를 둔다
        let list_keys = ["options.group.models", "models.title"];
        if !state.search.trim().is_empty() {
            page.item(ui, group, &list_keys, |ui| {
                row(ui, &t!("models.title"), |ui| {
                    if ui.button(t!("options.models.open_list")).clicked() {
                        state.search.clear();
                        self.actions.push(Action::Go(Leave::Models));
                    }
                });
            });
        }
    }

    fn options_analysis(&mut self, ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
        let group = Group::Analysis;
        if !self.options_engine(ui, state, page) {
            return;
        }
        page.item(ui, group, &["options.analysis", "options.url"], |ui| {
            row(ui, &t!("options.url"), |ui| {
                ui.add(
                    crate::look::singleline(&mut state.config.ollama_url)
                        .desired_width(field_width(ui, OPTION_FIELD)),
                );
            });
        });
        page.item(
            ui,
            group,
            &["options.analysis", "options.analysis.model"],
            |ui| {
                row(ui, &t!("options.analysis.model"), |ui| {
                    ui.add(
                        crate::look::singleline(&mut state.config.analysis_model)
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                    if ui.button(t!("common.refresh")).clicked() {
                        self.actions.push(Action::RefreshOllama);
                    }
                });
                resettable(ui, &mut state.config, &["analysis_model"]);
                if !self.ollama_models.is_empty() {
                    row(ui, "", |ui| {
                        let at = self
                            .ollama_models
                            .iter()
                            .position(|m| *m == state.config.analysis_model);
                        if let Some(index) = widgets::dropdown_list(
                            ui,
                            "ollama_models",
                            field_width(ui, OPTION_FIELD),
                            &t!("options.analysis.installed"),
                            &self.ollama_models,
                            at,
                        ) {
                            state.config.analysis_model = self.ollama_models[index].clone();
                        }
                    });
                }
            },
        );
        page.item(
            ui,
            group,
            &["options.analysis", "options.analysis.autostart"],
            |ui| {
                toggle(
                    ui,
                    "options.analysis.autostart",
                    &mut state.config.ollama_autostart,
                );
                resettable(ui, &mut state.config, &["ollama_autostart"]);
            },
        );
        page.item(
            ui,
            group,
            &["options.analysis", "options.analysis.exe"],
            |ui| {
                row(ui, &t!("options.analysis.exe"), |ui| {
                    ui.add(
                        crate::look::singleline(&mut state.config.ollama_exe)
                            .hint_text(t!("options.analysis.exe.hint"))
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                    if ui.button(t!("common.select")).clicked() {
                        self.actions
                            .push(Action::Pick(PickTarget::OllamaExe, Pick::Program, None));
                    }
                });
                let status = self.ollama_now();
                row(ui, "", |ui| match &status.exe {
                    Some(path) => {
                        let used = t!("options.analysis.exe.used", path = path.display());
                        ui.add(
                            egui::Label::new(egui::RichText::new(used).weak())
                                .wrap()
                                .selectable(false),
                        );
                    }
                    None => {
                        let missing =
                            ui.label(egui::RichText::new(t!("ollama.state.missing")).weak());
                        crate::status::flag(ui, missing.rect, &t!("dialog.ollama_guide.missing"));
                    }
                });
                row(ui, "", |ui| {
                    if ui
                        .button(t!("options.analysis.exe.auto"))
                        .on_hover_text(t!("options.analysis.exe.auto.help"))
                        .clicked()
                    {
                        state.config.ollama_exe.clear();
                        self.actions.push(OllamaAction::Recheck.into());
                    }
                    if ui.button(t!("ollama.guide")).clicked() {
                        self.actions.push(OllamaAction::Guide.into());
                    }
                });
            },
        );
        style_item(ui, state, page);
        tag_items(ui, state, page);
        let exit_keys = [
            "options.analysis.exit",
            "options.analysis.exit.started",
            "options.analysis.exit.keep",
            "options.analysis.exit.always",
            "options.analysis.exit.help",
        ];
        page.item(ui, group, &exit_keys, |ui| {
            row(ui, &t!("options.analysis.exit"), |ui| {
                let items: Vec<(OllamaExit, String)> = [
                    (OllamaExit::StopStarted, "options.analysis.exit.started"),
                    (OllamaExit::KeepRunning, "options.analysis.exit.keep"),
                    (OllamaExit::AlwaysStop, "options.analysis.exit.always"),
                ]
                .into_iter()
                .map(|(value, label)| (value, t!(label)))
                .collect();
                let start = ui.cursor().min;
                crate::anim::choice(
                    ui,
                    "ollama_on_exit",
                    &mut state.config.ollama_on_exit,
                    &items,
                );
                if state.config.ollama_on_exit == OllamaExit::AlwaysStop {
                    let rect = egui::Rect::from_min_max(
                        start,
                        egui::pos2(ui.cursor().min.x, start.y + ui.spacing().interact_size.y),
                    );
                    crate::status::flag(ui, rect, &t!("options.analysis.exit.warning"));
                }
                widgets::help(ui, &t!("options.analysis.exit.help"));
            });
            resettable(ui, &mut state.config, &["ollama_on_exit"]);
        });
        page.item(
            ui,
            group,
            &["options.analysis", "options.analysis.keep"],
            |ui| {
                row(ui, &t!("options.analysis.keep"), |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.config.analysis_keep_minutes)
                            .range(0..=60)
                            .suffix(t!("options.minutes")),
                    );
                });
                resettable(ui, &mut state.config, &["analysis_keep_minutes"]);
            },
        );
    }

    pub fn options_azure(&mut self, ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
        let group = Group::Analysis;
        page.item(
            ui,
            group,
            &["options.analysis", "options.azure.endpoint"],
            |ui| {
                row(ui, &t!("options.azure.endpoint"), |ui| {
                    ui.add(
                        crate::look::singleline(&mut state.config.azure_endpoint)
                            .hint_text("https://….openai.azure.com")
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                });
            },
        );
        page.item(
            ui,
            group,
            &["options.analysis", "options.azure.deployment"],
            |ui| {
                row(ui, &t!("options.azure.deployment"), |ui| {
                    ui.add(
                        crate::look::singleline(&mut state.config.azure_deployment)
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                });
            },
        );
        page.item(
            ui,
            group,
            &["options.analysis", "options.azure.key"],
            |ui| {
                row(ui, &t!("options.azure.key"), |ui| {
                    let hint = if self.azure_key_saved {
                        t!("options.azure.key.saved")
                    } else {
                        String::new()
                    };
                    ui.add(
                        crate::look::singleline(&mut state.azure_key)
                            .password(true)
                            .hint_text(hint)
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                    let target = atelier_core::credential::AZURE_KEY;
                    if ui
                        .add_enabled(
                            !state.azure_key.trim().is_empty(),
                            egui::Button::new(t!("common.save")),
                        )
                        .clicked()
                    {
                        match atelier_core::credential::write(target, &state.azure_key) {
                            Ok(()) => {
                                state.azure_key.clear();
                                self.azure_key_saved = true;
                            }
                            Err(error) => self.problem(error.to_string()),
                        }
                    }
                    // 키가 없어도 단추를 감추지 않고 흐리게 둔다
                    let delete = egui::Button::new(t!("options.azure.key.delete"));
                    if ui.add_enabled(self.azure_key_saved, delete).clicked() {
                        match atelier_core::credential::delete(target) {
                            Ok(()) => self.azure_key_saved = false,
                            Err(error) => self.problem(error.to_string()),
                        }
                    }
                });
            },
        );
        style_item(ui, state, page);
        tag_items(ui, state, page);
    }

    fn options_sound(&mut self, ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
        let group = Group::Sound;
        page.item(
            ui,
            group,
            &[
                "options.sound",
                "options.sound.help",
                "options.sound.generation",
                "options.sound.analysis",
            ],
            |ui| {
                row(ui, &t!("options.sound"), |ui| {
                    crate::anim::checkbox(
                        ui,
                        &mut state.config.sound_generation,
                        t!("options.sound.generation"),
                    );
                    crate::anim::checkbox(
                        ui,
                        &mut state.config.sound_analysis,
                        t!("options.sound.analysis"),
                    );
                    widgets::help(ui, &t!("options.sound.help"));
                });
                resettable(
                    ui,
                    &mut state.config,
                    &["sound_generation", "sound_analysis"],
                );
            },
        );
        let when_keys = [
            "options.sound",
            "options.sound.when",
            "options.sound.when.all",
            "options.sound.when.success",
            "options.sound.when.each",
        ];
        page.item(ui, group, &when_keys, |ui| {
            choices(
                ui,
                "options.sound.when",
                &mut state.config.sound_when,
                &[
                    (SoundWhen::AllDone, "options.sound.when.all"),
                    (SoundWhen::SuccessOnly, "options.sound.when.success"),
                    (SoundWhen::EachImage, "options.sound.when.each"),
                ],
            );
            resettable(ui, &mut state.config, &["sound_when"]);
        });
        let mut failed_to_play = None;
        for (label, id) in [
            ("options.sound.done", "sound_done"),
            ("options.sound.failed", "sound_failed"),
        ] {
            page.item(ui, group, &["options.sound", label], |ui| {
                let sounds = sound::list();
                let done = id == "sound_done";
                let mut value = if done {
                    state.config.sound_done.clone()
                } else {
                    state.config.sound_failed.clone()
                };
                let value = &mut value;
                row(ui, &i18n::text(label, &[]), |ui| {
                    let at = sounds.iter().position(|name| name == value);
                    let width =
                        widgets::list_box_width(ui, &sounds, value, field_width(ui, OPTION_FIELD));
                    if !sounds.contains(value) {
                        let rect = egui::Rect::from_min_size(
                            ui.cursor().min,
                            egui::vec2(width, ui.spacing().interact_size.y),
                        );
                        crate::status::flag(ui, rect, &t!("error.sound.missing", name = value));
                    }
                    if let Some(index) = widgets::dropdown(ui, id, width, value, &sounds, at) {
                        *value = sounds[index].clone();
                    }
                    if ui.button(t!("options.sound.preview")).clicked() {
                        failed_to_play = sound::play_file(value).err();
                    }
                });
                if done {
                    state.config.sound_done = value.clone();
                } else {
                    state.config.sound_failed = value.clone();
                }
                resettable(ui, &mut state.config, &[id]);
            });
        }
        if let Some(error) = failed_to_play {
            self.problem(error.to_string());
        }
        self.options_notify(ui, state, page);
    }

    /// 윈도우 알림. 소리와 같은 판에서 한 칸 띄워 잇는다
    fn options_notify(&mut self, ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
        let group = Group::Sound;
        let keys = [
            "options.notify",
            "options.sound.generation",
            "options.sound.analysis",
        ];
        page.item(ui, group, &keys, |ui| {
            // 줄마다 선이 있어 따로 긋지 않고 소리와 띄우기만 한다
            ui.add_space(14.0);
            row(ui, &t!("options.notify"), |ui| {
                crate::anim::checkbox(
                    ui,
                    &mut state.config.notify_generation,
                    t!("options.sound.generation"),
                );
                crate::anim::checkbox(
                    ui,
                    &mut state.config.notify_analysis,
                    t!("options.sound.analysis"),
                );
            });
            resettable(
                ui,
                &mut state.config,
                &["notify_generation", "notify_analysis"],
            );
        });
        let when_keys = [
            "options.notify",
            "options.sound.when",
            "options.sound.when.all",
            "options.sound.when.success",
            "options.sound.when.each",
        ];
        page.item(ui, group, &when_keys, |ui| {
            choices_as(
                ui,
                "notify_when",
                "options.sound.when",
                &mut state.config.notify_when,
                &[
                    (SoundWhen::AllDone, "options.sound.when.all"),
                    (SoundWhen::SuccessOnly, "options.sound.when.success"),
                    (SoundWhen::EachImage, "options.sound.when.each"),
                ],
            );
            resettable(ui, &mut state.config, &["notify_when"]);
        });
        page.item(
            ui,
            group,
            &["options.notify", "options.notify.background"],
            |ui| {
                toggle(
                    ui,
                    "options.notify.background",
                    &mut state.config.notify_background_only,
                );
                resettable(ui, &mut state.config, &["notify_background_only"]);
            },
        );
        let picture_keys = [
            "options.notify",
            "options.notify.picture",
            "options.notify.picture.large",
            "options.notify.picture.small",
            "options.notify.picture.none",
        ];
        page.item(ui, group, &picture_keys, |ui| {
            choices(
                ui,
                "options.notify.picture",
                &mut state.config.notify_picture,
                &[
                    (NotifyPicture::Large, "options.notify.picture.large"),
                    (NotifyPicture::Small, "options.notify.picture.small"),
                    (NotifyPicture::None, "options.notify.picture.none"),
                ],
            );
            resettable(ui, &mut state.config, &["notify_picture"]);
        });
    }

    fn options_exit(&mut self, ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
        let keys = [
            "options.exit",
            "options.exit.close",
            "options.exit.close.exit",
            "options.exit.close.tray",
            "options.exit.close.minimize",
            "options.exit.close.help",
        ];
        page.item(ui, Group::Exit, &keys, |ui| {
            row(ui, &t!("options.exit.close"), |ui| {
                let items: Vec<(CloseAction, String)> = [
                    (CloseAction::Exit, "options.exit.close.exit"),
                    (CloseAction::Tray, "options.exit.close.tray"),
                    (CloseAction::Minimize, "options.exit.close.minimize"),
                ]
                .into_iter()
                .map(|(value, label)| (value, t!(label)))
                .collect();
                crate::anim::choice(ui, "close_action", &mut state.config.close_action, &items);
                widgets::help(ui, &t!("options.exit.close.help"));
            });
            resettable(ui, &mut state.config, &["close_action"]);
            row(ui, "", |ui| {
                ui.label(egui::RichText::new(t!("options.exit.also")).weak());
            });
        });
        page.item(
            ui,
            Group::Exit,
            &[
                "options.exit",
                "options.exit.confirm",
                "options.exit.confirm.help",
            ],
            |ui| {
                row(ui, &t!("options.exit.confirm"), |ui| {
                    crate::anim::checkbox(ui, &mut state.config.confirm_quit, t!("options.on"));
                    widgets::help(ui, &t!("options.exit.confirm.help"));
                });
                resettable(ui, &mut state.config, &["confirm_quit"]);
            },
        );
        page.item(
            ui,
            Group::Exit,
            &[
                "options.exit",
                "options.exit.quit",
                "options.exit.quit.button",
            ],
            |ui| {
                row(ui, &t!("options.exit.quit"), |ui| {
                    if ui.button(t!("options.exit.quit.button")).clicked() {
                        self.actions.push(Action::Quit);
                    }
                });
            },
        );
    }

    /// 옵션을 저장한다. 출력 폴더를 바꿔 못 찾게 되는 그림이 있으면 먼저 묻는다.
    /// 바뀐 옵션을 조용히 저장한다. 잘못된 값이거나 확인이 필요한 변경이면 아무것도 하지 않아, 저장 단추가 남는다.
    pub fn auto_save_options(&mut self) {
        let Some(state) = &self.options else { return };
        let mut config = state.config.clone();
        config.output_root = PathBuf::from(state.output_text.trim());
        config.model_root = PathBuf::from(state.model_text.trim());
        config.fill_folders();
        let valid = atelier_core::comfy::check_loopback(&config.comfy_url).is_ok()
            && atelier_core::comfy::check_loopback(&config.ollama_url).is_ok()
            && atelier_core::server::reserved_argument(&config.comfy_extra_args).is_none()
            && (config.output_root.as_os_str().is_empty()
                || config.output_root.is_absolute() && config.output_root.is_dir());
        let lost = atelier_core::folders::results_lost_by_change(
            &self.library,
            &self.config.output_root,
            &config.output_root,
        );
        if !valid || lost.map_or(true, |n| n > 0) {
            return;
        }
        if config.save(&self.library.root).is_ok() {
            self.apply_config(config);
            self.recount_updates();
            self.reload_options();
        }
    }

    pub fn save_options(&mut self, confirmed: bool) -> atelier_core::Result<()> {
        let Some(state) = &self.options else {
            return Ok(());
        };
        let mut config = state.config.clone();
        config.output_root = PathBuf::from(state.output_text.trim());
        config.model_root = PathBuf::from(state.model_text.trim());
        config.fill_folders();
        atelier_core::comfy::check_loopback(&config.comfy_url)?;
        atelier_core::comfy::check_loopback(&config.ollama_url)?;
        if let Some(argument) = atelier_core::server::reserved_argument(&config.comfy_extra_args) {
            return atelier_core::fail(atelier_core::msg!(
                "error.server.reserved",
                argument = argument
            ));
        }
        // ComfyUI를 아직 정하지 않았으면 비어 있다. 정하면 그 `output`으로 채운다
        if !config.output_root.as_os_str().is_empty()
            && (!config.output_root.is_absolute() || !config.output_root.is_dir())
        {
            return atelier_core::fail("error.gui.output_dir");
        }
        if !confirmed {
            let lost = atelier_core::folders::results_lost_by_change(
                &self.library,
                &self.config.output_root,
                &config.output_root,
            )?;
            if lost > 0 {
                self.modal = Some(Modal::ChangeOutput { lost });
                return Ok(());
            }
        }
        config.save(&self.library.root)?;
        self.apply_config(config);
        // 유료·얼리 액세스 숨김이 바뀌면 카드의 업데이트 수도 바뀐다
        self.recount_updates();
        self.reload_options();
        self.say(&t!("options.saved"));
        Ok(())
    }
}

/// 지금 화면 언어의 글자를 갖춘 설치 글꼴만 고른다. 선택은 언어별로 기억한다.
fn font_choice(ui: &mut egui::Ui, config: &mut Config, root: &std::path::Path) {
    let language = config.language.clone();
    let key = egui::Id::unique(("font_names", &language));
    let mut list: Option<std::sync::Arc<Vec<(String, String)>>> = ui.data(|d| d.get_temp(key));
    if let (None, Some(families)) = (&list, crate::fonts::ready(ui.ctx())) {
        let language_name = atelier_core::i18n::languages(root)
            .into_iter()
            .find(|(code, _)| *code == language)
            .map_or_else(String::new, |(_, name)| name);
        let sample = crate::fonts::sample(&language, &language_name);
        let mut found: Vec<(String, String)> = families
            .iter()
            .filter(|f| f.name != crate::fonts::default_name(&language) && f.supports(&sample))
            .map(|f| (f.name.clone(), f.shown(&language).to_owned()))
            .collect();
        found.sort_by(|a, b| a.1.cmp(&b.1));
        let found = std::sync::Arc::new(found);
        ui.data_mut(|d| d.insert_temp(key, found.clone()));
        list = Some(found);
    }
    let chosen = config.ui_fonts.get(&language).cloned();
    let default = format!(
        "{} ({})",
        crate::fonts::default_name(&language),
        t!("options.font.default")
    );
    let current = match (&chosen, &list) {
        (None, _) => default.clone(),
        (Some(name), list) => list
            .as_ref()
            .and_then(|l| l.iter().find(|(n, _)| n == name))
            .map_or_else(|| name.clone(), |(_, shown)| shown.clone()),
    };
    let mut names = vec![default];
    names.extend(
        list.iter()
            .flat_map(|l| l.iter().map(|(_, shown)| shown.clone())),
    );
    let at = match &chosen {
        None => Some(0),
        Some(name) => list
            .as_ref()
            .and_then(|l| l.iter().position(|(n, _)| n == name))
            .map(|i| i + 1),
    };
    ui.add_enabled_ui(list.is_some(), |ui| {
        if let Some(index) = widgets::dropdown_list(
            ui,
            "ui_font",
            field_width(ui, OPTION_FIELD),
            &current,
            &names,
            at,
        ) {
            match index.checked_sub(1).and_then(|i| list.as_ref()?.get(i)) {
                Some((name, _)) => config.ui_fonts.insert(language.clone(), name.clone()),
                None => config.ui_fonts.remove(&language),
            };
        }
    });
}

const ABOUT_ICON: f32 = 64.0;

/// 앱 아이콘 텍스처. 한 번만 올려 두고 다시 쓴다
fn about_icon(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::unique("about_icon");
    if let Some(texture) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return texture;
    }
    let icon = crate::app_icon();
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [icon.width as usize, icon.height as usize],
        &icon.rgba,
    );
    // 256px를 64pt로 줄여 그리므로 밉맵을 써서 계단이 지지 않게 한다
    let options = egui::TextureOptions {
        mipmap_mode: Some(egui::TextureFilter::Linear),
        ..egui::TextureOptions::LINEAR
    };
    let texture = ctx.load_texture("about_icon", image, options);
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    texture
}

/// 정보: 앱 소개, 버전과 업데이트 확인, 제작자 업데이트 확인(올린 곳이 정해지기 전이라 버튼은 조용히 비활성), 라이선스
/// 「업데이트 확인」을 눌렀으면 `true`
fn options_about(ui: &mut egui::Ui, page: &mut Page, update: Check) -> bool {
    let group = Group::About;
    let mut ask = false;
    // 머리 묶음. 소개 글은 검색에서 뺀다(ComfyUI를 찾을 때 섞이지 않게)
    page.item(
        ui,
        group,
        &["options.group.about", "options.about.name"],
        |ui| {
            ui.add_space(f32::from(crate::look::GAP));
            ui.horizontal(|ui| {
                let icon = about_icon(ui.ctx());
                ui.add(egui::Image::new((icon.id(), egui::Vec2::splat(ABOUT_ICON))));
                ui.add_space(f32::from(crate::look::GAP));
                let size = egui::TextStyle::Body.resolve(ui.style()).size;
                let name = crate::look::heading(t!("options.about.name"), size);
                ui.add(egui::Label::new(name).selectable(false));
            });
            ui.add_space(f32::from(crate::look::GAP));
            ui.add(
                egui::Label::new(t!("options.about.intro"))
                    .selectable(false)
                    .wrap(),
            );
            ui.add_space(14.0);
        },
    );
    page.item(
        ui,
        group,
        &[
            "options.group.about",
            "options.about.version",
            "options.about.update.button",
        ],
        |ui| {
            row(ui, &t!("options.about.version"), |ui| {
                ui.add(egui::Label::new(env!("CARGO_PKG_VERSION")).selectable(false));
                ui.add_space(f32::from(crate::look::GAP));
                let checking = update == Check::Checking;
                let button = egui::Button::new(t!("options.about.update.button"));
                if ui.add_enabled(!checking, button).clicked() {
                    ask = true;
                }
                let result = match update {
                    Check::Idle => None,
                    Check::Checking => Some(t!("options.about.checking")),
                    Check::Latest => Some(t!("options.about.latest")),
                    Check::Failed => Some(t!("options.about.check_failed")),
                };
                if let Some(result) = result {
                    ui.add(egui::Label::new(result).selectable(false));
                }
            });
        },
    );
    page.item(
        ui,
        group,
        &["options.group.about", "options.about.author"],
        |ui| {
            row(ui, &t!("options.about.author"), |ui| {
                if ui.link(AUTHOR_NAME).clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(AUTHOR_PAGE));
                }
            });
        },
    );
    page.item(
        ui,
        group,
        &["options.group.about", "options.about.license"],
        |ui| {
            row(ui, &t!("options.about.license"), |ui| {
                ui.add(egui::Label::new("GPL-3.0-only").selectable(false));
            });
        },
    );
    ask
}

#[cfg(test)]
mod row_label_tests {
    use super::ROW_LABELS;

    /// 새 설정 줄의 이름을 `ROW_LABELS`에 빠뜨리면 그 분류에서 값 열이 옮겨 간다
    #[test]
    fn every_setting_row_is_measured_in_advance() {
        let sources = [
            include_str!("options.rs"),
            include_str!("comfy_ui.rs"),
            include_str!("engine_ui.rs"),
            include_str!("translate_ui.rs"),
        ];
        // 줄을 그리는 호출에서 이름 키를 찾는다
        let calls = ["row(ui,&t!(\"", "toggle(ui,\"", "choices(ui,\""];
        for source in sources {
            let packed: String = source.chars().filter(|c| !c.is_whitespace()).collect();
            for call in calls {
                for rest in packed.split(call).skip(1) {
                    let key = rest.split('"').next().unwrap_or_default();
                    if key.starts_with("options.") {
                        assert!(ROW_LABELS.contains(&key), "{key}");
                    }
                }
            }
        }
    }
}
