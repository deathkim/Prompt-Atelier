//! 분석 엔진 고르기: 옵션의 목록과 엔진마다 다른 줄, 구독 CLI의 로그인 상태, 위 줄의 엔진 알약.

use crate::app::{Action, App, Leave, PickTarget};
use crate::dialogs::Pick;
use crate::options::{OPTION_FIELD, OptionsState, Page, field_width, row};
use crate::widgets;
use atelier_core::cli_engine::{Cli, Login};
use atelier_core::config::{AnalysisBackend, Config, Group};
use atelier_core::{t, tagger};
use eframe::egui;

/// 목록의 순서: 로컬 다음에 외부 전송(이름순)
const ENGINES: [AnalysisBackend; 6] = [
    AnalysisBackend::Ollama,
    AnalysisBackend::Wd14,
    AnalysisBackend::Azure,
    AnalysisBackend::ChatGpt,
    AnalysisBackend::Claude,
    AnalysisBackend::Gemini,
];

/// 제품 이름이라 옮기지 않는다
pub fn engine_name(backend: AnalysisBackend) -> &'static str {
    match backend {
        AnalysisBackend::Ollama => "Ollama",
        AnalysisBackend::Wd14 => "WD14",
        AnalysisBackend::Azure => "Azure",
        AnalysisBackend::ChatGpt => "ChatGPT",
        AnalysisBackend::Claude => "Claude",
        AnalysisBackend::Gemini => "Gemini",
    }
}

fn place(backend: AnalysisBackend) -> String {
    match backend {
        AnalysisBackend::Ollama | AnalysisBackend::Wd14 => t!("options.analysis.where.local"),
        AnalysisBackend::Azure
        | AnalysisBackend::ChatGpt
        | AnalysisBackend::Claude
        | AnalysisBackend::Gemini => t!("options.analysis.where.remote"),
    }
}

/// 사용자가 터미널에서 직접 하는 로그인 명령
fn sign_in(cli: Cli) -> &'static str {
    match cli {
        Cli::Codex => "codex login",
        Cli::Claude => "claude auth login",
        Cli::Agy => "agy",
    }
}

pub struct CliLogin {
    cli: Cli,
    /// 확인한 때의 실행 파일 설정. 바뀌면 다시 확인한다
    exe: String,
    /// 확인 중이면 없음
    login: Option<Login>,
}

fn exe_of(cli: Cli, config: &mut Config) -> &mut String {
    match cli {
        Cli::Codex => &mut config.codex_exe,
        Cli::Claude => &mut config.claude_exe,
        Cli::Agy => &mut config.agy_exe,
    }
}

fn model_of(cli: Cli, config: &mut Config) -> &mut String {
    match cli {
        Cli::Codex => &mut config.codex_model,
        Cli::Claude => &mut config.claude_model,
        Cli::Agy => &mut config.agy_model,
    }
}

fn rows_id() -> egui::Id {
    egui::Id::unique("engine_rows")
}

impl App {
    /// 고른 CLI의 로그인 상태. 아직 모르면 확인을 시작하고 `None`
    pub fn cli_login(&mut self, cli: Cli, config: &Config) -> Option<Login> {
        let exe = exe_of(cli, &mut config.clone()).clone();
        if let Some(known) = self
            .cli_logins
            .iter()
            .find(|c| c.cli == cli && c.exe == exe)
        {
            return known.login;
        }
        self.cli_logins.push(CliLogin {
            cli,
            exe: exe.clone(),
            login: None,
        });
        crate::jobs::check_cli(cli, exe, config.clone(), self.report.clone());
        None
    }

    pub fn cli_checked(&mut self, cli: Cli, exe: &str, login: Login) {
        if let Some(known) = self
            .cli_logins
            .iter_mut()
            .find(|c| c.cli == cli && c.exe == exe)
        {
            known.login = Some(login);
        }
    }

    /// 분석 단추를 누를 수 있는지
    pub fn analysis_ready(&mut self) -> bool {
        let config = self.config.clone();
        let login = Cli::of(config.analysis_backend).and_then(|cli| self.cli_login(cli, &config));
        atelier_core::analysis::ready(&config, self.azure_key_saved, login)
    }

    fn open_analysis_options(&mut self) {
        let state = self
            .options
            .get_or_insert_with(|| OptionsState::new(&self.config));
        state.group = Group::Analysis;
        state.search.clear();
        self.actions.push(Action::Go(Leave::Options));
    }

    /// 위 줄의 분석 엔진 알약. Ollama는 켜고 끄는 메뉴가 있고, 다른 엔진은 누르면 분석 설정을 연다
    pub fn engine_pill(&mut self, ui: &mut egui::Ui) {
        let backend = self.config.analysis_backend;
        if backend == AnalysisBackend::Ollama {
            self.ollama_pill(ui);
            return;
        }
        let config = self.config.clone();
        let checking = Cli::of(backend).is_some_and(|cli| self.cli_login(cli, &config).is_none());
        let color = widgets::state_color(ui, self.analysis_ready(), checking);
        let name = engine_name(backend);
        if crate::status::pill(ui, name, crate::status::Icon::Ollama, color, checking).clicked() {
            self.open_analysis_options();
        }
    }

    /// 엔진 목록과 고른 엔진의 줄. Ollama면 `true`를 돌려주어 그 줄들을 이어 그리게 한다
    pub fn options_engine(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut OptionsState,
        page: &mut Page,
    ) -> bool {
        let keys = [
            "options.analysis",
            "options.analysis.backend",
            "options.analysis.where.local",
            "options.analysis.where.remote",
        ];
        page.item(ui, Group::Analysis, &keys, |ui| {
            // 엔진마다 있는 이름 가운데 가장 긴 것
            widgets::reserve_label(ui, &t!("options.analysis.style"));
            row(ui, &t!("options.analysis.backend"), |ui| {
                let names: Vec<String> =
                    ENGINES.iter().map(|e| engine_name(*e).to_owned()).collect();
                let notes: Vec<String> = ENGINES.iter().map(|e| place(*e)).collect();
                let at = ENGINES
                    .iter()
                    .position(|e| *e == state.config.analysis_backend);
                if let Some(index) = widgets::dropdown_noted(
                    ui,
                    "analysis_backend",
                    190.0,
                    engine_name(state.config.analysis_backend),
                    &names,
                    &notes,
                    at,
                ) && ENGINES[index] != state.config.analysis_backend
                {
                    state.config.analysis_backend = ENGINES[index];
                    crate::anim::restart_appear(ui.ctx(), rows_id());
                }
            });
            crate::options::resettable(ui, &mut state.config, &["analysis_backend"]);
        });
        let backend = state.config.analysis_backend;
        // 엔진을 바꾼 뒤 아래 줄들이 한 번에 갈리지 않고 옅게 나타난다
        page.fade = crate::anim::appear(ui.ctx(), rows_id(), crate::anim::MOVE);
        match backend {
            AnalysisBackend::Ollama => return true,
            AnalysisBackend::Azure => self.options_azure(ui, state, page),
            AnalysisBackend::Wd14 => wd14_items(ui, state, page),
            AnalysisBackend::ChatGpt | AnalysisBackend::Claude | AnalysisBackend::Gemini => {
                if let Some(cli) = Cli::of(backend) {
                    self.cli_items(ui, state, page, cli);
                    crate::options::style_item(ui, state, page);
                    crate::options::tag_items(ui, state, page);
                }
            }
        }
        false
    }

    fn cli_items(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut OptionsState,
        page: &mut Page,
        cli: Cli,
    ) {
        let keys = [
            "options.analysis",
            "options.cli.path",
            "options.cli.login",
            "options.cli.model",
        ];
        page.item(ui, Group::Analysis, &keys, |ui| {
            {
                row(ui, &t!("options.cli.path", file = cli.file()), |ui| {
                    ui.add(
                        crate::look::singleline(exe_of(cli, &mut state.config))
                            .hint_text(t!("options.analysis.exe.hint"))
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                    if ui.button(t!("common.select")).clicked() {
                        self.actions.push(Action::Pick(
                            PickTarget::CliExe(cli),
                            Pick::Program,
                            None,
                        ));
                    }
                    if ui.button(t!("ollama.guide")).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(cli.guide()));
                    }
                });
                crate::options::resettable(
                    ui,
                    &mut state.config,
                    &[match cli {
                        Cli::Codex => "codex_exe",
                        Cli::Claude => "claude_exe",
                        Cli::Agy => "agy_exe",
                    }],
                );
                row(ui, &t!("options.cli.login"), |ui| {
                    // 글 칸을 고치는 동안에는 저장 전의 값으로 확인하지 않는다
                    let config = self.config_with_exe(cli, &state.config);
                    let text = match self.cli_login(cli, &config) {
                        None => t!("options.cli.checking"),
                        Some(Login::Ready) => t!(
                            "options.cli.ready",
                            engine = engine_name(state.config.analysis_backend)
                        ),
                        Some(Login::SignedOut) => {
                            t!("options.cli.signed_out", command = sign_in(cli))
                        }
                        Some(Login::Missing) => t!("options.cli.missing", file = cli.file()),
                    };
                    // 상태 글은 위 줄의 입력 칸과 같은 너비의 칸에 둔다. 글이 바뀌어도 단추가 옮겨 가지 않는다
                    let size =
                        egui::vec2(field_width(ui, OPTION_FIELD), ui.spacing().interact_size.y);
                    ui.allocate_ui_with_layout(
                        size,
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_min_width(size.x);
                            ui.add(egui::Label::new(text).selectable(false).truncate());
                        },
                    );
                    if ui.button(t!("options.cli.check")).clicked() {
                        self.cli_logins.retain(|c| c.cli != cli);
                    }
                });
                row(ui, &t!("options.cli.model"), |ui| {
                    ui.add(
                        crate::look::singleline(model_of(cli, &mut state.config))
                            .hint_text(t!("options.cli.model.hint"))
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                });
                crate::options::resettable(
                    ui,
                    &mut state.config,
                    &[match cli {
                        Cli::Codex => "codex_model",
                        Cli::Claude => "claude_model",
                        Cli::Agy => "agy_model",
                    }],
                );
            }
        });
    }

    /// 확인에 쓸 설정: 저장한 값에 화면에서 고른 실행 파일만 얹는다(글자마다 다시 확인하지 않는다)
    fn config_with_exe(&self, cli: Cli, shown: &Config) -> Config {
        let mut config = self.config.clone();
        let typed = exe_of(cli, &mut shown.clone()).clone();
        if typed.trim().is_empty() || std::path::Path::new(typed.trim()).is_file() {
            *exe_of(cli, &mut config) = typed;
        }
        config
    }
}

fn wd14_items(ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
    let keys = [
        "options.analysis",
        "options.analysis.tag_model",
        "options.wd14.general",
        "options.wd14.character",
        "options.wd14.exclude",
    ];
    page.item(ui, Group::Analysis, &keys, |ui| {
        let folder = tagger::folder(&state.config);
        let names = tagger::installed(&folder);
        row(ui, &t!("options.analysis.tag_model"), |ui| {
            let chosen = tagger::chosen(&folder, &state.config.tagger_model);
            let at = chosen.and_then(|c| names.iter().position(|n| *n == c));
            ui.add_enabled_ui(!names.is_empty(), |ui| {
                if let Some(index) = widgets::dropdown_list(
                    ui,
                    "wd14_model",
                    field_width(ui, OPTION_FIELD),
                    at.map_or("", |i| names[i].as_str()),
                    &names,
                    at,
                ) {
                    state.config.tagger_model = names[index].clone();
                }
            });
        });
        crate::options::resettable(ui, &mut state.config, &["tagger_model"]);
        row(ui, &t!("options.wd14.general"), |ui| {
            widgets::whole_slider(ui, &mut state.config.wd14_general, 100, "%");
        });
        crate::options::resettable(ui, &mut state.config, &["wd14_general"]);
        row(ui, &t!("options.wd14.character"), |ui| {
            widgets::whole_slider(ui, &mut state.config.wd14_character, 100, "%");
        });
        crate::options::resettable(ui, &mut state.config, &["wd14_character"]);
        row(ui, &t!("options.wd14.exclude"), |ui| {
            let mut tags: Vec<String> = state
                .config
                .wd14_exclude
                .split(',')
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .collect();
            if crate::lora_card::chip_field(
                ui,
                egui::Id::unique("wd14_exclude"),
                field_width(ui, OPTION_FIELD),
                &mut tags,
                &t!("options.wd14.exclude.hint"),
                &t!("editor.tag.remove"),
            ) {
                state.config.wd14_exclude = tags.join(", ");
            }
        });
        crate::options::resettable(ui, &mut state.config, &["wd14_exclude"]);
    });
}
