//! Ollama의 상태 표시, 켜기·중지·모델 내리기, 설치 안내.

use crate::app::{Action, App, Modal};
use crate::jobs::Event;
use crate::widgets::{self, Line};
use atelier_core::download::gigabytes;
use atelier_core::ollama::{self, Loaded, Notice, Owner, Presence, Request};
use atelier_core::t;
use eframe::egui;

#[derive(Debug, Clone, Copy)]
pub enum OllamaAction {
    /// 꺼져 있으면 켜고, 켜져 있으면 중지한다. 설치를 못 찾았으면 안내를 연다
    Toggle,
    Unload,
    /// 설치 위치까지 지금 다시 본다
    Recheck,
    Guide,
    OpenPage,
}

impl From<OllamaAction> for Action {
    fn from(action: OllamaAction) -> Action {
        Action::Ollama(action)
    }
}

fn state_text(presence: Presence) -> String {
    match presence {
        Presence::Unknown => t!("ollama.state.checking"),
        Presence::Missing => t!("ollama.state.missing"),
        Presence::Off => t!("ollama.state.off"),
        Presence::Starting => t!("ollama.state.starting"),
        Presence::Running(Owner::Ours | Owner::Tray) => t!("ollama.state.running"),
        Presence::Running(Owner::Other) => t!("ollama.state.external"),
        Presence::Stopping => t!("ollama.state.stopping"),
    }
}

fn owner_text(owner: Owner) -> String {
    match owner {
        Owner::Ours => t!("ollama.owner.ours"),
        Owner::Tray => t!("ollama.owner.tray"),
        Owner::Other => t!("ollama.owner.external"),
    }
}

/// 켜져 있는 모델의 설명 (이름과 그래픽 메모리)
fn model_lines(models: &[Loaded]) -> String {
    models
        .iter()
        .map(|m| {
            t!(
                "ollama.model.line",
                name = m.name,
                vram = gigabytes(m.vram),
                size = gigabytes(m.size)
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// 지켜보는 스레드의 알림을 화면의 일로 바꾼다.
pub fn forward(notice: Notice) -> Event {
    match notice {
        Notice::Started(child) => Event::OllamaStarted(child),
        other => Event::Ollama(other),
    }
}

impl App {
    /// 화면에 보일 Ollama의 상태
    pub fn ollama_now(&self) -> ollama::Status {
        // 화면 시험 빌드에서만: 설치를 지우지 않고 '미설치' 화면을 확인한다
        #[cfg(feature = "tour")]
        if std::env::var_os("PROMPT_ATELIER_FAKE_NO_OLLAMA").is_some() {
            return ollama::Status {
                presence: Presence::Missing,
                ..Default::default()
            };
        }
        self.ollama.status()
    }

    /// 위쪽 줄의 Ollama 부분. 오른쪽에서 왼쪽으로 놓는다.
    /// 위쪽 줄의 Ollama 알약. 누르면 켜기·중지와 모델 내리기가 아래로 열린다.
    pub fn ollama_pill(&mut self, ui: &mut egui::Ui) {
        let status = self.ollama_now();
        let presence = status.presence;
        let changing = matches!(presence, Presence::Starting | Presence::Stopping);
        let color = match presence {
            Presence::Missing => ui.visuals().error_fg_color,
            _ => widgets::state_color(ui, presence.is_up(), changing),
        };
        let response =
            crate::status::pill(ui, "Ollama", crate::status::Icon::Ollama, color, changing)
                .on_hover_text(t!("ollama.button.hint"));
        egui::Popup::menu(&response).show(|ui| {
            ui.label(egui::RichText::new(state_text(presence)).weak());
            // 밖에서 켠 것은 윗줄의 「외부」가 이미 말한다
            if let Presence::Running(owner) = presence
                && owner != Owner::Other
            {
                ui.label(egui::RichText::new(owner_text(owner)).weak());
            }
            if !status.models.is_empty() {
                ui.label(egui::RichText::new(model_lines(&status.models)).weak());
            }
            ui.separator();
            if presence == Presence::Missing {
                if ui.button(t!("ollama.guide")).clicked() {
                    self.actions.push(OllamaAction::Guide.into());
                }
                return;
            }
            let (label, ready) = match presence {
                Presence::Running(_) => (t!("server.stop"), true),
                Presence::Off => (t!("server.start"), true),
                _ => (t!("server.start"), false),
            };
            if ui.add_enabled(ready, egui::Button::new(label)).clicked() {
                self.actions.push(OllamaAction::Toggle.into());
            }
            let loaded = presence.is_up() && !status.models.is_empty();
            let busy = self.analyzing.is_some();
            let unload = ui
                .add_enabled(loaded && !busy, egui::Button::new(t!("ollama.unload")))
                .on_hover_text(t!("ollama.unload.hint"));
            let unload = if busy {
                unload.on_disabled_hover_text(t!("ollama.unload.busy"))
            } else {
                unload
            };
            if unload.clicked() {
                self.actions.push(OllamaAction::Unload.into());
            }
        });
    }

    /// 메모리에 올라온 모델이 바뀌었을 때만 상태창에 알린다.
    fn tell_loaded(&mut self) {
        let models = self.ollama_now().models;
        let names: Vec<String> = models.iter().map(|m| m.name.clone()).collect();
        if names == self.loaded_models {
            return;
        }
        if names.iter().any(|name| !self.loaded_models.contains(name)) {
            let vram: u64 = models.iter().map(|m| m.vram).sum();
            let text = format!(
                "{}: {}",
                t!("ollama.model.loaded", vram = gigabytes(vram)),
                names.join(", ")
            );
            self.say(&text);
        }
        self.loaded_models = names;
    }

    pub fn handle_ollama(&mut self, action: OllamaAction) -> atelier_core::Result<()> {
        match action {
            OllamaAction::Toggle => match self.ollama_now().presence {
                Presence::Off => self.ollama.request(Request::Start),
                Presence::Running(owner) => {
                    let analyzing = self.analyzing.is_some();
                    // 이 프로그램이 켠 것이고 하는 일이 없을 때만 바로 끈다
                    if owner == Owner::Ours && !analyzing {
                        self.ollama.request(Request::Stop);
                    } else {
                        self.modal = Some(Modal::OllamaStop { owner, analyzing });
                    }
                }
                Presence::Missing => self.modal = Some(Modal::OllamaGuide),
                Presence::Unknown | Presence::Starting | Presence::Stopping => {}
            },
            OllamaAction::Unload => self.ollama.request(Request::Unload),
            OllamaAction::Recheck => {
                self.ollama.request(Request::Recheck);
                self.say(&t!("ollama.rechecking"));
            }
            OllamaAction::Guide => self.modal = Some(Modal::OllamaGuide),
            OllamaAction::OpenPage => crate::shell::open_web_page(ollama::INSTALL_PAGE)?,
        }
        Ok(())
    }

    pub fn ollama_notice(&mut self, notice: Notice) {
        match notice {
            Notice::Changed => {
                self.tell_loaded();
                // 막 켜졌으면 설치된 모델 목록을 읽어 둔다
                if self.ollama_now().presence.is_up() && self.ollama_models.is_empty() {
                    crate::jobs::fetch_ollama_models_if_running(
                        self.config.clone(),
                        self.report.clone(),
                    );
                }
            }
            Notice::Unloaded(names) => {
                let text = if names.is_empty() {
                    t!("ollama.model.none")
                } else {
                    t!("ollama.unloaded", names = names.join(", "))
                };
                self.say(&text);
            }
            Notice::Failed(error) => self.problem(error.to_string()),
            // `forward`가 따로 보낸다
            Notice::Started(_) => {}
        }
    }

    pub fn ollama_stop_modal(
        &mut self,
        ui: &mut egui::Ui,
        owner: Owner,
        analyzing: bool,
        keep: &mut bool,
    ) {
        let mut lines = Vec::new();
        match owner {
            Owner::Tray => {
                lines.push(Line::Warning(t!("dialog.ollama_stop.external")));
                lines.push(Line::Text(t!("dialog.ollama_stop.tray")));
            }
            Owner::Other => lines.push(Line::Warning(t!("dialog.ollama_stop.external"))),
            Owner::Ours => {}
        }
        if analyzing {
            lines.push(Line::Warning(t!("dialog.ollama_stop.analyzing")));
        }
        let buttons = [
            (t!("dialog.ollama_stop.confirm"), true),
            (t!("common.cancel"), true),
        ];
        match widgets::notice(ui, &t!("dialog.ollama_stop.title"), &lines, None, &buttons) {
            Some(0) => {
                *keep = false;
                self.ollama.request(Request::Stop);
            }
            Some(_) => *keep = false,
            None => {}
        }
    }

    pub fn ollama_guide_modal(&mut self, ui: &mut egui::Ui, keep: &mut bool) {
        let status = self.ollama_now();
        let found = match &status.exe {
            Some(path) => Line::Copyable(t!("dialog.ollama_guide.found", path = path.display())),
            None => Line::Warning(t!("dialog.ollama_guide.missing")),
        };
        let lines = [
            Line::Text(t!("dialog.ollama_guide.what")),
            Line::Text(t!("dialog.ollama_guide.install")),
            Line::Text(t!(
                "dialog.ollama_guide.model",
                model = self.config.analysis_model
            )),
            Line::Copyable(ollama::INSTALL_PAGE.to_owned()),
            found,
        ];
        let buttons = [
            (t!("ollama.open_page"), true),
            (t!("ollama.recheck"), true),
            (t!("common.close"), true),
        ];
        match widgets::notice(ui, &t!("dialog.ollama_guide.title"), &lines, None, &buttons) {
            Some(0) => self.actions.push(OllamaAction::OpenPage.into()),
            Some(1) => self.actions.push(OllamaAction::Recheck.into()),
            Some(_) => *keep = false,
            None => {}
        }
    }
}
