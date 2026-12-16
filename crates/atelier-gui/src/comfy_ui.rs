//! 화면의 ComfyUI 부분: 위쪽 줄의 상태와 「켜기/중지」, 설치 찾기, 로그, 옵션.

use crate::app::{Action, App, Modal, PickTarget};
use crate::dialogs::Pick;
use crate::jobs::{self, Command};
use crate::options::{OPTION_FIELD, OptionsState, Page, field_width, row};
use crate::widgets;
use atelier_core::config::{Attention, ComfyExit, ComfyStart, Config, Group, LOG_LIMITS_MB};
use atelier_core::detect::{self, Install, Kind, Source};
use atelier_core::server::{self, State};
use atelier_core::t;
use eframe::egui;
use std::path::{Path, PathBuf};

/// 설치를 정하는 창의 상태
pub struct Setup {
    pub dir: String,
    pub python: String,
    /// 찾는 중이면 `None`
    pub found: Option<Vec<Install>>,
    pub desktop: Option<PathBuf>,
    chosen: Option<usize>,
    /// 실행 중인 ComfyUI의 설정도 가져온다
    adopt: bool,
    /// 옵션 화면에서 열었으면 값만 넣고, 저장은 옵션 화면에서 한다
    for_options: bool,
}

impl Setup {
    fn choose(&mut self, index: usize) {
        let Some(install) = self.found.as_ref().and_then(|f| f.get(index)) else {
            return;
        };
        self.dir = install.dir.display().to_string();
        self.python = install
            .python
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        self.adopt = install.running.is_some();
        self.chosen = Some(index);
    }

    pub fn found(&mut self, found: Vec<Install>, desktop: Option<PathBuf>) {
        let first = !found.is_empty();
        self.found = Some(found);
        self.desktop = desktop;
        if first && self.dir.trim().is_empty() {
            self.choose(0);
        }
    }

    pub fn picked_folder(&mut self, folder: &Path) {
        self.chosen = None;
        self.adopt = false;
        match detect::inspect(folder, Source::Picked) {
            Some(install) => {
                self.dir = install.dir.display().to_string();
                self.python = install
                    .python
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
            }
            None => self.dir = folder.display().to_string(),
        }
    }

    /// 고른 값을 옵션에 넣는다.
    fn apply(&self, config: &mut Config) {
        config.comfy_dir = self.dir.trim().to_owned();
        config.comfy_python = self.python.trim().to_owned();
        let running = self
            .chosen
            .and_then(|i| self.found.as_ref()?.get(i)?.running.as_ref())
            .filter(|_| self.adopt);
        if let Some(running) = running {
            config.comfy_reserve_vram = running.reserve_vram;
            config.comfy_attention = running.attention;
            config.comfy_extra_args = join_args(&running.extra);
        }
        // 다른 PC에서 옮겨 온 설정처럼 없는 폴더를 가리키면 이 설치의 것으로 바꾼다
        if !config.model_root.is_dir() {
            config.model_root = PathBuf::new();
        }
        if !config.output_root.is_dir() {
            config.output_root = PathBuf::new();
        }
        config.fill_folders();
    }
}

const LOG_WINDOW: &str = "log";

fn log_window_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("comfy-log")
}

fn join_args(args: &[String]) -> String {
    args.iter()
        .map(|a| {
            if a.is_empty() || a.contains(char::is_whitespace) {
                format!("\"{a}\"")
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn state_text(state: State) -> String {
    t!(match state {
        State::Off => "server.state.off",
        State::Starting => "server.state.starting",
        State::Running => "server.state.running",
        State::External => "server.state.external",
        State::Stopping => "server.state.stopping",
    })
}

impl App {
    pub fn open_comfy_setup(&mut self, for_options: bool) {
        let config = match (&self.options, for_options) {
            (Some(options), true) => &options.config,
            _ => &self.config,
        };
        let setup = Setup {
            dir: config.comfy_dir.clone(),
            python: config.comfy_python.clone(),
            found: None,
            desktop: None,
            chosen: None,
            adopt: false,
            for_options,
        };
        jobs::find_comfy(config.comfy_url.clone(), self.report.clone());
        self.modal = Some(Modal::ComfySetup(Box::new(setup)));
    }

    /// 「켜기/중지」를 눌렀을 때. 켜는 중에 누르면 시작을 멈춘다.
    pub fn toggle_comfy(&mut self) {
        match self.server.state() {
            State::Off => {
                if self.config.comfy_dir.trim().is_empty()
                    || self.config.comfy_python.trim().is_empty()
                {
                    self.open_comfy_setup(false);
                } else {
                    self.server.start();
                }
            }
            State::Starting => self.send(Command::StopServer),
            state @ (State::Running | State::External) => {
                let external = state == State::External;
                let generating = !self.batches.is_empty();
                if external || generating {
                    self.modal = Some(Modal::ComfyStop {
                        external,
                        generating,
                    });
                } else {
                    self.send(Command::StopServer);
                }
            }
            State::Stopping => {}
        }
    }

    /// 위쪽 줄의 ComfyUI 알약. 누르면 켜기·중지와 로그가 아래로 열린다.
    pub fn comfy_pill(&mut self, ui: &mut egui::Ui) {
        let state = self.server.state();
        let changing = matches!(state, State::Starting | State::Stopping);
        let color = widgets::state_color(ui, state.is_up(), changing);
        let response =
            crate::status::pill(ui, "ComfyUI", crate::status::Icon::Comfy, color, changing)
                .on_hover_text(t!("server.button.hint"));
        egui::Popup::menu(&response).show(|ui| {
            ui.label(egui::RichText::new(state_text(state)).weak());
            ui.separator();
            let label = if state == State::Off {
                t!("server.start")
            } else {
                t!("server.stop")
            };
            if ui
                .add_enabled(!changing, egui::Button::new(label))
                .clicked()
            {
                self.actions.push(Action::ToggleComfy);
            }
            if ui.button(t!("server.log")).clicked() {
                self.actions.push(Action::OpenLog);
            }
        });
    }

    pub fn comfy_stop_modal(
        &mut self,
        ui: &mut egui::Ui,
        external: bool,
        generating: bool,
        keep: &mut bool,
    ) {
        let mut lines = Vec::new();
        if external {
            lines.push(widgets::Line::Warning(t!("dialog.comfy_stop.external")));
        }
        if generating {
            lines.push(widgets::Line::Warning(t!("dialog.comfy_stop.generating")));
        }
        let buttons = [
            (t!("dialog.comfy_stop.confirm"), true),
            (t!("common.cancel"), true),
        ];
        match widgets::notice(ui, &t!("dialog.comfy_stop.title"), &lines, None, &buttons) {
            Some(0) => {
                *keep = false;
                // ComfyUI가 바쁘면 작업 취소에 시간이 걸린다. 눌린 것을 바로 알린다
                if generating {
                    self.say(&t!("app.comfy.stopping"));
                }
                self.send(Command::StopServer);
            }
            Some(_) => *keep = false,
            None => {}
        }
    }

    pub fn open_log_window(&mut self, ctx: &egui::Context) {
        self.log_window
            .open(ctx, &self.library.root, log_window_id(), LOG_WINDOW);
    }

    pub fn close_log_window(&mut self) {
        self.log_window.close(&self.library.root, LOG_WINDOW);
    }

    /// 밖에서 켠 ComfyUI의 로그를 화면을 멈추지 않고 되풀이해 읽는다.
    /// 아직 답이 없으면 `None`, 읽을 수 없으면 `Some(None)`.
    fn external_log(&mut self) -> Option<Option<String>> {
        let remote = &mut self.remote_log;
        let shared = remote.shared.clone();
        let mut state = shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.1
            && remote
                .asked
                .is_none_or(|at| at.elapsed() >= std::time::Duration::from_millis(1500))
        {
            state.1 = true;
            remote.asked = Some(std::time::Instant::now());
            let (shared, url) = (remote.shared.clone(), self.config.comfy_url.clone());
            std::thread::spawn(move || {
                let found = server::remote_log(&url);
                let mut state = shared
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *state = (Some(found), false);
            });
        }
        state.0.clone()
    }

    /// 본 화면과 나란히 볼 수 있는 로그 창
    pub fn log_viewport(&mut self, ctx: &egui::Context) {
        if !self.log_window.is_open() {
            return;
        }
        let builder = self
            .log_window
            .builder(ctx, t!("dialog.log.title"), [920.0, 620.0]);
        let mut close = false;
        ctx.show_viewport_immediate(log_window_id(), builder, |ui, _class| {
            close = self.log_window.watch(ui);
            let path = self.server.log_path().to_path_buf();
            let external = self.server.state() == State::External;
            let remote = if external { self.external_log() } else { None };
            let from_server = external && !matches!(remote, Some(None));
            if !from_server {
                egui::Panel::bottom("log_bar").show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(
                                path.is_file(),
                                egui::Button::new(t!("editor.result.reveal")),
                            )
                            .clicked()
                        {
                            self.actions.push(Action::Reveal(path.clone()));
                            ui.ctx().request_repaint_of(egui::ViewportId::ROOT);
                        }
                        ui.label(
                            egui::RichText::new(t!(
                                "dialog.log.limit",
                                size = self.config.log_limit_mb
                            ))
                            .weak()
                            .small(),
                        );
                    });
                    ui.add_space(4.0);
                });
            }
            egui::CentralPanel::default().show(ui, |ui| {
                // 서버에서 읽지 못할 때만 알리고 파일의 마지막 기록을 보인다
                if external && !from_server {
                    widgets::warning(ui, &t!("dialog.log.external"));
                }
                let text = if from_server {
                    remote.clone().flatten().unwrap_or_default()
                } else {
                    server::log_tail(&path, 40_000)
                };
                egui::ScrollArea::vertical()
                    .auto_shrink(false)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        if text.is_empty() {
                            crate::widgets::centered_message(ui, t!("dialog.log.empty"));
                        } else {
                            ui.add(
                                egui::Label::new(egui::RichText::new(text).monospace().small())
                                    .wrap()
                                    .selectable(false),
                            );
                        }
                    });
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_secs(1));
        });
        if close {
            self.close_log_window();
        }
    }

    pub fn comfy_setup_modal(&mut self, ui: &mut egui::Ui, setup: &mut Setup, keep: &mut bool) {
        let mut choose = None;
        crate::dialog_window::card(ui, |ui| match &setup.found {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t!("dialog.setup.searching"));
                });
            }
            Some(found) if found.is_empty() => {
                ui.label(t!("dialog.setup.nothing"));
            }
            Some(found) => {
                ui.label(t!("dialog.setup.found"));
                for (index, install) in found.iter().enumerate() {
                    let source = t!(match install.source {
                        Source::Running => "dialog.setup.source.running",
                        Source::ComfyCli => "dialog.setup.source.cli",
                        Source::Picked => "dialog.setup.source.picked",
                    });
                    let kind = t!(match install.kind {
                        Kind::Manual => "dialog.setup.kind.manual",
                        Kind::Portable => "dialog.setup.kind.portable",
                    });
                    let text = format!("{}  ({source} · {kind})", install.dir.display());
                    if ui.radio(setup.chosen == Some(index), text).clicked() {
                        choose = Some(index);
                    }
                }
            }
        });
        if let Some(index) = choose {
            setup.choose(index);
        }
        if let Some(desktop) = &setup.desktop {
            widgets::warning(ui, &t!("dialog.setup.desktop", path = desktop.display()));
        }
        // 글 칸은 「선택」 단추의 자리를 남기고 입력 열을 채운다
        let path_row = |ui: &mut egui::Ui, text: &mut String, width: f32| -> (bool, bool) {
            let size = egui::vec2(width, ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(
                size,
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let pick = ui.button(t!("common.select")).clicked();
                    let room = ui.available_width();
                    (
                        ui.add(crate::look::singleline(text).desired_width(room))
                            .changed(),
                        pick,
                    )
                },
            )
            .inner
        };
        let running = setup
            .chosen
            .and_then(|i| setup.found.as_ref()?.get(i)?.running.clone());
        crate::dialog_window::card(ui, |ui| {
            let (changed, pick) = widgets::field(ui, &t!("options.comfy.dir"), |ui, width| {
                path_row(ui, &mut setup.dir, width)
            });
            if changed {
                setup.chosen = None;
            }
            if pick {
                self.actions.push(Action::Pick(
                    PickTarget::ComfyDir,
                    Pick::Folder,
                    Some(PathBuf::from(setup.dir.trim())),
                ));
            }
            let (_, pick) = widgets::field(ui, &t!("options.comfy.python"), |ui, width| {
                path_row(ui, &mut setup.python, width)
            });
            if pick {
                self.actions
                    .push(Action::Pick(PickTarget::ComfyPython, Pick::Program, None));
            }
            if let Some(running) = &running {
                crate::anim::checkbox(ui, &mut setup.adopt, t!("dialog.setup.adopt"));
                if setup.adopt && !running.dropped.is_empty() {
                    widgets::warning(
                        ui,
                        &t!(
                            "dialog.setup.dropped",
                            arguments = running.dropped.join(", ")
                        ),
                    );
                }
            }
        });

        // 저장하기 전에는 아무것도 실행하지 않는다. 실행할 것을 그대로 보여 준다
        let mut preview = match (&self.options, setup.for_options) {
            (Some(options), true) => {
                let mut config = options.config.clone();
                config.output_root = PathBuf::from(options.output_text.trim());
                config
            }
            _ => self.config.clone(),
        };
        setup.apply(&mut preview);
        let is_comfy = detect::inspect(Path::new(setup.dir.trim()), Source::Picked).is_some();
        let launch = server::launch(&preview);
        let ready = match &launch {
            Ok(launch) if is_comfy => {
                ui.add(egui::Label::new(t!("dialog.setup.will_run")).wrap());
                let line = format!("{} {}", launch.program.display(), join_args(&launch.args));
                ui.add(
                    egui::Label::new(egui::RichText::new(line).monospace().small())
                        .wrap()
                        .selectable(false),
                );
                true
            }
            _ if setup.dir.trim().is_empty() => false,
            _ if !is_comfy => {
                widgets::warning(ui, &t!("dialog.setup.not_comfy"));
                false
            }
            Err(error) => {
                widgets::warning(ui, &error.to_string());
                false
            }
            Ok(_) => false,
        };
        crate::dialog_window::footer(ui, |ui| {
            if setup.for_options {
                if ui
                    .add_enabled(ready, egui::Button::new(t!("dialog.setup.use")))
                    .clicked()
                {
                    if let Some(options) = self.options.as_mut() {
                        setup.apply(&mut options.config);
                        options.model_text = options.config.model_root.display().to_string();
                        options.output_text = options.config.output_root.display().to_string();
                    }
                    *keep = false;
                }
            } else {
                for (label, start) in [("dialog.setup.save_start", true), ("common.save", false)] {
                    if ui
                        .add_enabled(ready, egui::Button::new(t!(label)))
                        .clicked()
                    {
                        match self.save_comfy_setup(setup, start) {
                            Ok(()) => *keep = false,
                            Err(error) => self.problem(error.to_string()),
                        }
                    }
                }
            }
            if ui.button(t!("common.close")).clicked() {
                *keep = false;
            }
        });
    }

    fn save_comfy_setup(&mut self, setup: &Setup, start: bool) -> atelier_core::Result<()> {
        let mut config = self.config.clone();
        setup.apply(&mut config);
        config.save(&self.library.root)?;
        // 옵션 화면에 저장하지 않은 다른 값이 있으면 지키고, 이번에 정한 값만 맞춘다
        if let Some(options) = self.options.as_mut() {
            setup.apply(&mut options.config);
            options.model_text = options.config.model_root.display().to_string();
            options.output_text = options.config.output_root.display().to_string();
        }
        self.apply_config(config);
        if start {
            self.server.start();
        }
        Ok(())
    }

    pub fn options_comfy(&mut self, ui: &mut egui::Ui, state: &mut OptionsState, page: &mut Page) {
        let group = Group::Comfy;
        page.item(ui, group, &["options.group.comfy", "options.url"], |ui| {
            row(ui, &t!("options.url"), |ui| {
                ui.add(
                    crate::look::singleline(&mut state.config.comfy_url)
                        .desired_width(field_width(ui, OPTION_FIELD)),
                );
            });
        });
        page.item(
            ui,
            group,
            &["options.comfy.dir", "options.comfy.find"],
            |ui| {
                row(ui, &t!("options.comfy.dir"), |ui| {
                    ui.add(
                        crate::look::singleline(&mut state.config.comfy_dir)
                            .hint_text(t!("options.comfy.dir.hint"))
                            .desired_width(field_width(ui, OPTION_FIELD)),
                    );
                    if ui.button(t!("common.select")).clicked() {
                        let start = PathBuf::from(state.config.comfy_dir.trim());
                        self.actions.push(Action::Pick(
                            PickTarget::ComfyDir,
                            Pick::Folder,
                            Some(start),
                        ));
                    }
                    if ui.button(t!("options.comfy.find")).clicked() {
                        self.actions.push(Action::ComfySetup { for_options: true });
                    }
                });
            },
        );
        page.item(ui, group, &["options.comfy.python"], |ui| {
            row(ui, &t!("options.comfy.python"), |ui| {
                ui.add(
                    crate::look::singleline(&mut state.config.comfy_python)
                        .desired_width(field_width(ui, OPTION_FIELD)),
                );
                if ui.button(t!("common.select")).clicked() {
                    self.actions
                        .push(Action::Pick(PickTarget::ComfyPython, Pick::Program, None));
                }
            });
        });
        page.item(
            ui,
            group,
            &["options.comfy.vram", "options.comfy.vram.help"],
            |ui| {
                row(ui, &t!("options.comfy.vram"), |ui| {
                    ui.add(
                        egui::DragValue::new(&mut state.config.comfy_reserve_vram)
                            .range(0.0..=32.0)
                            .speed(0.05)
                            .max_decimals(2)
                            .suffix(" GB"),
                    );
                    widgets::help(ui, &t!("options.comfy.vram.help"));
                });
                crate::options::resettable(ui, &mut state.config, &["comfy_reserve_vram"]);
            },
        );
        page.item(ui, group, &["options.comfy.attention"], |ui| {
            row(ui, &t!("options.comfy.attention"), |ui| {
                // 따로 설치하는 방식은 설치된 것만 보인다(고른 채 지워졌으면 그것도 보인다).
                // 파일을 매 화면 찾지 않도록 파이썬 경로가 같으면 기억해 둔다
                let key = egui::Id::unique("comfy_attention_installed");
                let python = state.config.comfy_python.clone();
                let known: Option<(String, Vec<Attention>)> = ui.ctx().data(|d| d.get_temp(key));
                let installed = match known {
                    Some((at, list)) if at == python => list,
                    _ => {
                        let list: Vec<Attention> = Attention::ALL
                            .into_iter()
                            .filter(|a| server::attention_installed(&state.config, *a))
                            .collect();
                        ui.ctx()
                            .data_mut(|d| d.insert_temp(key, (python, list.clone())));
                        list
                    }
                };
                let current = state.config.comfy_attention;
                let items: Vec<(Attention, String)> = Attention::ALL
                    .into_iter()
                    .filter(|a| *a == current || installed.contains(a))
                    .map(|value| {
                        let label = match value {
                            Attention::Pytorch => "options.comfy.attention.pytorch",
                            Attention::Auto => "options.comfy.attention.auto",
                            Attention::Split => "options.comfy.attention.split",
                            Attention::Quad => "options.comfy.attention.quad",
                            Attention::ComfyKitchen => "options.comfy.attention.ck",
                            Attention::Sage => "options.comfy.attention.sage",
                            Attention::Flash => "options.comfy.attention.flash",
                        };
                        (value, t!(label))
                    })
                    .collect();
                crate::anim::choice(
                    ui,
                    "comfy_attention",
                    &mut state.config.comfy_attention,
                    &items,
                );
            });
            crate::options::resettable(ui, &mut state.config, &["comfy_attention"]);
        });
        page.item(ui, group, &["options.comfy.extra"], |ui| {
            row(ui, &t!("options.comfy.extra"), |ui| {
                let field = ui.add(
                    crate::look::singleline(&mut state.config.comfy_extra_args)
                        .desired_width(field_width(ui, OPTION_FIELD)),
                );
                // 적어 넣은 attention 인수는 칸을 떠날 때 위 attention 방식으로 옮긴다
                if field.lost_focus() {
                    state.config.absorb_attention_args();
                }
                if let Some(argument) = server::reserved_argument(&state.config.comfy_extra_args) {
                    crate::status::flag(
                        ui,
                        field.rect,
                        &t!("error.server.reserved", argument = argument),
                    );
                }
            });
            crate::options::resettable(ui, &mut state.config, &["comfy_extra_args"]);
        });
        let start_keys = [
            "options.comfy.autostart",
            "options.comfy.autostart.manual",
            "options.comfy.autostart.generate",
            "options.comfy.autostart.launch",
        ];
        page.item(ui, group, &start_keys, |ui| {
            row(ui, &t!("options.comfy.autostart"), |ui| {
                let items: Vec<(ComfyStart, String)> = [
                    (ComfyStart::Manual, "options.comfy.autostart.manual"),
                    (ComfyStart::OnGenerate, "options.comfy.autostart.generate"),
                    (ComfyStart::OnLaunch, "options.comfy.autostart.launch"),
                ]
                .into_iter()
                .map(|(value, label)| (value, t!(label)))
                .collect();
                crate::anim::choice(
                    ui,
                    "comfy_autostart",
                    &mut state.config.comfy_autostart,
                    &items,
                );
            });
            crate::options::resettable(ui, &mut state.config, &["comfy_autostart"]);
        });
        page.item(
            ui,
            group,
            &["options.comfy.log", "options.comfy.log.help"],
            |ui| {
                row(ui, &t!("options.comfy.log"), |ui| {
                    let items: Vec<(_, String)> = LOG_LIMITS_MB
                        .into_iter()
                        .map(|size| (size, format!("{size}MB")))
                        .collect();
                    crate::anim::choice(ui, "log_limit_mb", &mut state.config.log_limit_mb, &items);
                    widgets::help(ui, &t!("options.comfy.log.help"));
                });
                crate::options::resettable(ui, &mut state.config, &["log_limit_mb"]);
            },
        );
        let exit_keys = [
            "options.comfy.exit",
            "options.comfy.exit.stop",
            "options.comfy.exit.keep",
            "options.comfy.exit.help",
        ];
        page.item(ui, group, &exit_keys, |ui| {
            row(ui, &t!("options.comfy.exit"), |ui| {
                crate::anim::choice(
                    ui,
                    "comfy_on_exit",
                    &mut state.config.comfy_on_exit,
                    &[
                        (ComfyExit::Stop, t!("options.comfy.exit.stop")),
                        (ComfyExit::Keep, t!("options.comfy.exit.keep")),
                    ],
                );
                widgets::help(ui, &t!("options.comfy.exit.help"));
            });
            crate::options::resettable(ui, &mut state.config, &["comfy_on_exit"]);
            if self.server.owns_process() {
                row(ui, "", |ui| {
                    ui.label(egui::RichText::new(t!("options.comfy.next_start")).weak());
                });
            }
        });
    }
}

/// 밖에서 켠 ComfyUI의 로그를 읽는 상태
#[derive(Default)]
pub struct RemoteLog {
    /// (마지막 답, 읽는 중)
    shared: std::sync::Arc<std::sync::Mutex<(Option<Option<String>>, bool)>>,
    asked: Option<std::time::Instant>,
}
