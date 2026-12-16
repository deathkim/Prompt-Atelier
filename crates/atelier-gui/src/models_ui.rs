//! 「모델」 탭, 받기 전의 확인 창, 받는 일의 상태.

use crate::app::PickTarget;
use crate::app::{Action, App, Modal};
use crate::dialogs::Pick;
use crate::jobs::{DownloadEvent, DownloadJob, DownloadTask, Event};
use crate::model_folders::FileTask;
use crate::widgets;
use atelier_core::catalog::{self, Entry, License, Role};
use atelier_core::download::{self, Phase, gigabytes};
use atelier_core::{i18n, t, tagger};
use eframe::egui;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 받고 있거나 차례를 기다리는 것
pub struct Active {
    /// 목록(`catalog`)에 없는 파일의 이름. 링크로 받는 것만 있다
    pub name: Option<String>,
    serial: u64,
    cancel: Arc<AtomicBool>,
    /// 아직 시작하지 않았으면 `None`
    phase: Option<Phase>,
    pub done: u64,
    pub total: u64,
    /// 초당 바이트. 1초 넘게 받은 뒤부터 있다
    pub speed: Option<f64>,
    mark: Option<(f64, u64)>,
    /// 링크로 받는 일. 실패하면 이것으로 다시 넣는다
    task: Option<DownloadTask>,
}

impl Active {
    pub fn serial(&self) -> u64 {
        self.serial
    }

    pub fn phase(&self) -> Option<Phase> {
        self.phase
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Status {
    /// ComfyUI(또는 Ollama)의 목록에 있다
    Installed,
    /// 모델 폴더에 파일이 있지만 지금은 목록으로 확인하지 못했다
    OnDisk,
    /// 파일은 있는데 켜져 있는 ComfyUI의 목록에는 없다
    NotSeen,
    /// 저장할 위치에 크기가 다른 파일이 있다
    Different,
    Partial(u64),
    Missing,
    Unknown,
}

/// 글의 번역 키면 번역하고, 아니면 그대로 보인다
fn size_of(path: &std::path::Path) -> u64 {
    std::fs::metadata(path).map_or(0, |m| m.len())
}

fn titled(text: &str) -> String {
    if i18n::has(text) {
        i18n::text(text, &[])
    } else {
        text.to_owned()
    }
}

fn note(entry: &Entry) -> String {
    entry
        .note_key
        .as_deref()
        .filter(|k| i18n::has(k))
        .map_or_else(|| entry.note.clone(), |k| i18n::text(k, &[]))
}

/// 받기 목록의 카드. LoRA 카드와 같은 유리 카드다
fn card(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::same(12))
        .fill(crate::glass::SHEET)
        .show(ui, content);
}

fn license_line(ui: &mut egui::Ui, license: &License) {
    ui.horizontal_wrapped(|ui| {
        if ui.link(&license.name).on_hover_text(&license.url).clicked() {
            ui.ctx().open_url(egui::OpenUrl::new_tab(&license.url));
        }
        if license.non_commercial {
            widgets::warning(ui, &t!("models.non_commercial"));
        }
    });
}

impl App {
    /// 같은 파일이 있을 수 있는 위치. 저장할 위치가 첫째
    fn places(&self, entry: &Entry) -> Vec<PathBuf> {
        let chosen = catalog::kind_folder(&self.config, &entry.kind);
        let standard = self.config.model_root.join(&entry.kind);
        let mut places: Vec<PathBuf> = entry
            .names()
            .map(|n| chosen.join(n.replace('/', "\\")))
            .collect();
        if standard != chosen {
            places.extend(entry.names().map(|n| standard.join(n.replace('/', "\\"))));
        }
        places
    }

    fn file_status(&self, entry: &Entry) -> Status {
        // 태그 모델은 ComfyUI의 모델 목록에 없다. 두 파일이 다 있어야 쓸 수 있다
        if entry.kind == tagger::KIND {
            let to = entry.destination(&self.config);
            return match std::fs::metadata(&to) {
                Ok(meta) if meta.len() != entry.size => Status::Different,
                Ok(_) if to.with_extension("csv").is_file() => Status::Installed,
                Ok(_) => Status::Missing,
                Err(_) => match download::partial_bytes(&to) {
                    0 => Status::Missing,
                    bytes => Status::Partial(bytes),
                },
            };
        }
        let listed = self.lists.model_lists.get(&entry.kind);
        if listed.is_some_and(|list| entry.find_in(list).is_some()) {
            return Status::Installed;
        }
        let found = self
            .places(entry)
            .into_iter()
            .find_map(|p| std::fs::metadata(p).ok().filter(|m| m.is_file()));
        match found {
            Some(meta) if meta.len() != entry.size => Status::Different,
            Some(_) if listed.is_some() && self.server.state().is_up() => Status::NotSeen,
            Some(_) => Status::OnDisk,
            None => match download::partial_bytes(&entry.destination(&self.config)) {
                0 => Status::Missing,
                bytes => Status::Partial(bytes),
            },
        }
    }

    fn ollama_status(&self, model: &str) -> Status {
        if self.ollama_models.iter().any(|m| m == model) {
            Status::Installed
        } else if self.ollama_models.is_empty() {
            Status::Unknown
        } else {
            Status::Missing
        }
    }

    /// 받기 칸의 설치 여부를 새로 확인한다
    pub(crate) fn check_installed(&mut self) {
        crate::jobs::settle_taggers(self.config.clone(), self.report.clone());
        self.actions.push(Action::RefreshLists);
        self.actions.push(Action::RefreshOllama);
    }

    /// 받기 칸의 왼쪽 목록: 「전체」와 목록 묶음. 폴더 트리와 같은 줄과 알약을 쓴다
    pub(crate) fn get_tree(&mut self, ui: &mut egui::Ui) {
        const ROW: f32 = 29.0;
        const INSET: f32 = 8.0;
        let rows: Vec<(Option<String>, String)> = std::iter::once((None, t!("models.get_all")))
            .chain(
                self.catalog
                    .groups
                    .iter()
                    .map(|g| (Some(g.id.clone()), titled(&g.title))),
            )
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("get_tree_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let slot = ui.painter().add(egui::Shape::Noop);
                let mut chosen_row = None;
                for (key, name) in &rows {
                    let width = ui.available_width();
                    let (rect, _) =
                        ui.allocate_exact_size(egui::vec2(width, ROW), egui::Sense::hover());
                    let id = egui::Id::unique("get_tree").with(key);
                    let response = ui.interact(rect, id, egui::Sense::click());
                    let selected = self.models.get_group == *key;
                    if selected {
                        chosen_row = Some((rect, response.id));
                    }
                    let hover = crate::anim::flag(
                        ui.ctx(),
                        id.with("hover"),
                        response.contains_pointer(),
                        crate::anim::FAST,
                    );
                    let chosen =
                        crate::anim::flag(ui.ctx(), id.with("chosen"), selected, crate::anim::FAST);
                    let visuals = ui.visuals().clone();
                    let radius = crate::look::pill_radius(rect.height());
                    let lift = egui::tv::begin(ui);
                    ui.painter().rect_filled(
                        rect,
                        radius,
                        visuals
                            .widgets
                            .hovered
                            .weak_bg_fill
                            .gamma_multiply(hover * (1.0 - chosen)),
                    );
                    let ink = visuals
                        .text_color()
                        .lerp_to_gamma(visuals.strong_text_color(), chosen);
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let whole = ui
                        .painter()
                        .layout_no_wrap(name.clone(), font.clone(), ink)
                        .size()
                        .x;
                    self.models.tree_need = self.models.tree_need.max(whole + INSET * 2.0);
                    let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), font, ink);
                    job.wrap =
                        egui::text::TextWrapping::truncate_at_width(rect.width() - INSET * 2.0);
                    let galley = ui.painter().layout_job(job);
                    ui.painter().galley(
                        // 위의 분류 줄과 같은 왼쪽 선에 맞춘다
                        egui::pos2(rect.left() + INSET, rect.center().y - galley.size().y / 2.0),
                        galley,
                        ink,
                    );
                    if let Some(lift) = lift {
                        if selected {
                            egui::tv::end_flat(ui, lift, &response);
                        } else {
                            egui::tv::end(ui, lift, &response, radius.into());
                        }
                    }
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, selected, name)
                    });
                    if response.clicked() {
                        self.models.get_group = key.clone();
                    }
                }
                if let Some((row, id)) = chosen_row {
                    let pill = crate::anim::sliding_pill(
                        ui.ctx(),
                        egui::Id::unique("get_tree_pill"),
                        egui::Id::unique(&self.models.get_group).value(),
                        row,
                    );
                    let grown = egui::tv::scale_of(ui.ctx(), id);
                    let pill = egui::Rect::from_center_size(pill.center(), pill.size() * grown);
                    ui.painter().set(
                        slot,
                        egui::Shape::rect_filled(
                            pill,
                            crate::look::pill_radius(pill.height()),
                            crate::look::palette(ui).line,
                        ),
                    );
                }
            });
    }

    /// 모델 탭 「받기」 칸의 목록. 바깥에서 스크롤한다.
    pub fn models_list(&mut self, ui: &mut egui::Ui) {
        if !self.server.state().is_up() {
            ui.label(egui::RichText::new(t!("models.comfy_off")).weak());
        }
        ui.add_space(4.0);
        // 링크로 받는 것은 목록에 없으므로 여기에 진행과 취소를 둔다
        let linked: Vec<(String, String)> = self
            .downloads
            .iter()
            .filter_map(|(id, a)| Some((id.clone(), a.name.clone()?)))
            .collect();
        for (id, name) in linked {
            ui.horizontal_wrapped(|ui| {
                ui.label(name);
                self.download_progress(ui, &id);
            });
        }
        let mut groups = self.catalog.groups.clone();
        let mut blocked = !self.config.download_enabled;
        // 없어진 묶음을 골라 두었으면 전체를 보인다
        if let Some(id) = &self.models.get_group
            && groups.iter().any(|g| g.id == *id)
        {
            groups.retain(|g| g.id == *id);
        }
        {
            for group in &groups {
                let statuses: Vec<(&Entry, Status)> = group
                    .files
                    .iter()
                    .map(|e| (e, self.file_status(e)))
                    .collect();
                let wanted: Vec<&Entry> = statuses
                    .iter()
                    .filter(|(e, s)| {
                        e.role == Role::Required
                            && matches!(s, Status::Missing | Status::Partial(_))
                    })
                    .map(|(e, _)| *e)
                    .filter(|e| !self.downloads.contains_key(&e.id))
                    .collect();
                let tags = group.files.iter().any(|e| e.kind == tagger::KIND);
                ui.horizontal_wrapped(|ui| {
                    let title = crate::look::section_title(ui, &titled(&group.title));
                    // 내려받기를 껐으면 첫 묶음 제목에 표시한다
                    if std::mem::take(&mut blocked) {
                        crate::status::flag(ui, title.rect, &t!("models.disabled"));
                    }
                    if wanted.len() > 1 {
                        let size: u64 = wanted.iter().map(|e| e.size).sum();
                        if ui
                            .button(t!(
                                "models.get_required",
                                count = wanted.len(),
                                size = gigabytes(size)
                            ))
                            .clicked()
                        {
                            self.actions.push(Action::AskDownload(
                                wanted.iter().map(|e| e.id.clone()).collect(),
                            ));
                        }
                    }
                    if tags && ui.button(t!("models.tags.add")).clicked() {
                        self.actions
                            .push(Action::Pick(PickTarget::TaggerFile, Pick::Tagger, None));
                    }
                });
                for (entry, status) in statuses {
                    self.model_row(ui, entry, status);
                }
                if tags {
                    self.added_taggers(ui, group);
                }
                for model in &group.ollama {
                    let status = self.ollama_status(&model.model);
                    card(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.label(egui::RichText::new(&model.name).strong());
                            ui.label(format!("{} · {}", model.model, gigabytes(model.size)));
                        });
                        license_line(ui, &model.license);
                        ui.horizontal_wrapped(|ui| {
                            if !self.download_progress(ui, &model.id) {
                                match status {
                                    Status::Installed => {}
                                    _ => {
                                        if ui.button(t!("models.get")).clicked() {
                                            self.actions
                                                .push(Action::AskDownload(vec![model.id.clone()]));
                                        }
                                    }
                                }
                                match status {
                                    Status::Installed => {
                                        ui.label(t!("models.status.installed"));
                                    }
                                    Status::Unknown => {
                                        ui.label(
                                            egui::RichText::new(t!("models.status.ollama_unknown"))
                                                .weak(),
                                        );
                                    }
                                    _ => {
                                        ui.label(t!("models.status.missing"));
                                    }
                                }
                            }
                        });
                    });
                }
                ui.add_space(10.0);
            }
        }
    }

    fn model_row(&mut self, ui: &mut egui::Ui, entry: &Entry, status: Status) {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(&entry.name).strong());
                if entry.role == Role::Variant {
                    ui.label(egui::RichText::new(t!("models.variant")).weak());
                }
                let destination = entry.destination(&self.config);
                ui.label(format!("{} · {}", gigabytes(entry.size), entry.file))
                    .on_hover_text(destination.display().to_string());
            });
            let note = note(entry);
            if !note.is_empty() {
                ui.add(egui::Label::new(egui::RichText::new(note).weak()).wrap());
            }
            license_line(ui, &entry.license);
            ui.horizontal_wrapped(|ui| {
                if self.download_progress(ui, &entry.id) {
                    return;
                }
                let text = match status {
                    Status::Installed => t!("models.status.installed"),
                    Status::OnDisk => t!("models.status.on_disk"),
                    Status::NotSeen => t!("models.status.not_seen"),
                    Status::Different => t!("models.status.different"),
                    Status::Partial(bytes) => t!(
                        "models.status.partial",
                        done = gigabytes(bytes),
                        total = gigabytes(entry.size)
                    ),
                    Status::Missing | Status::Unknown => t!("models.status.missing"),
                };
                if entry.kind == tagger::KIND && status == Status::Installed {
                    let name = entry.file.trim_end_matches(".onnx").to_owned();
                    self.tagger_buttons(ui, &name);
                }
                let label = match status {
                    Status::Missing => Some(t!("models.get")),
                    Status::Partial(_) => Some(t!("models.resume")),
                    _ => None,
                };
                if let Some(label) = label {
                    let both = [t!("models.get"), t!("models.resume")];
                    if ui.add(widgets::steady_button(ui, &label, &both)).clicked() {
                        self.actions
                            .push(Action::AskDownload(vec![entry.id.clone()]));
                    }
                }
                if matches!(status, Status::Partial(_))
                    && ui.button(t!("models.remove_part")).clicked()
                    && let Err(error) = download::remove_partial(&entry.destination(&self.config))
                {
                    self.problem(error.to_string());
                }
                // 상태 글은 단추 뒤에 둔다. 글이 바뀌어도 단추가 옮겨 가지 않는다
                match status {
                    Status::NotSeen | Status::Different => widgets::warning(ui, &text),
                    _ => {
                        ui.label(text);
                    }
                }
            });
        });
    }

    /// 「파일 추가」로 넣었거나 목록에 없는 태그 모델
    fn added_taggers(&mut self, ui: &mut egui::Ui, group: &catalog::Group) {
        let folder = tagger::folder(&self.config);
        for name in tagger::installed(&folder) {
            let file = format!("{name}.onnx");
            if group
                .files
                .iter()
                .any(|e| e.file.eq_ignore_ascii_case(&file))
            {
                continue;
            }
            card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new(&name).strong());
                    ui.label(format!(
                        "{} · {file}",
                        gigabytes(size_of(&folder.join(&file)))
                    ))
                    .on_hover_text(folder.join(&file).display().to_string());
                });
                ui.horizontal_wrapped(|ui| {
                    self.tagger_buttons(ui, &name);
                    ui.label(t!("models.status.installed"));
                });
            });
        }
    }

    /// 가진 태그 모델의 「사용」(고른 것은 「사용 중」)과 「삭제」
    fn tagger_buttons(&mut self, ui: &mut egui::Ui, name: &str) {
        let folder = tagger::folder(&self.config);
        // 「사용」과 「사용 중」은 같은 너비의 단추라 「삭제」가 옮겨 가지 않는다
        let using = tagger::chosen(&folder, &self.config.tagger_model).as_deref() == Some(name);
        let both = [t!("models.tags.use"), t!("models.tags.using")];
        let label = &both[usize::from(using)];
        let button = widgets::steady_button(ui, label, &both);
        if ui.add_enabled(!using, button).clicked() {
            self.use_tagger(name);
        }
        if ui.button(t!("models.delete")).clicked() {
            self.modal = Some(Modal::ModelFiles(Box::new(FileTask::Tagger {
                name: name.to_owned(),
            })));
        }
    }

    fn use_tagger(&mut self, name: &str) {
        self.config.tagger_model = name.to_owned();
        if let Some(options) = self.options.as_mut() {
            options.config.tagger_model = name.to_owned();
        }
        if let Err(error) = self.config.save(&self.library.root) {
            self.problem(error.to_string());
        }
    }

    /// 고른 파일을 태그 모델 폴더에 복사한다. 큰 파일이라 다른 스레드에서 한다
    pub fn add_tagger(&mut self, model: PathBuf) {
        let folder = tagger::folder(&self.config);
        let report = self.report.clone();
        self.say(&t!("models.tags.adding"));
        std::thread::spawn(move || {
            report.send(Event::TaggerAdded(tagger::add(&folder, &model)));
        });
    }

    /// 받는 중이면 진행률과 취소 단추를 그리고 `true`.
    pub(crate) fn download_progress(&mut self, ui: &mut egui::Ui, id: &str) -> bool {
        let Some(active) = self.downloads.get(id) else {
            return false;
        };
        let part = if active.total > 0 {
            active.done as f32 / active.total as f32
        } else {
            0.0
        };
        let text = match active.phase {
            None => t!("models.queued"),
            Some(Phase::Downloading) => t!(
                "models.downloading",
                done = gigabytes(active.done),
                total = gigabytes(active.total),
                percent = format!("{:.0}", part * 100.0)
            ),
            Some(Phase::Verifying) => {
                t!("models.verifying", percent = format!("{:.0}", part * 100.0))
            }
        };
        crate::widgets::glass_progress(ui, 420.0, part, &text);
        let cancelling = active.cancel.load(Ordering::SeqCst);
        if ui
            .add_enabled(!cancelling, egui::Button::new(t!("common.cancel")))
            .clicked()
        {
            self.cancel_download(id);
        }
        true
    }

    pub(crate) fn cancel_download(&mut self, id: &str) {
        let Some(active) = self.downloads.get(id) else {
            return;
        };
        active.cancel.store(true, Ordering::SeqCst);
        // 차례를 기다리던 것은 바로 뺀다. 받고 있는 것은 담당 스레드가 멈춘 뒤 알린다
        if active.phase.is_none() {
            self.downloads.remove(id);
        }
    }

    pub fn download_modal(
        &mut self,
        ui: &mut egui::Ui,
        ids: &[String],
        accepted: &mut bool,
        keep: &mut bool,
    ) {
        let screen = ui.ctx().content_rect().size();
        ui.set_width((screen.x - 160.0).clamp(460.0, 760.0));
        ui.heading(t!("dialog.download.title"));
        ui.add(egui::Label::new(t!("dialog.download.body")).wrap());
        let mut total = 0u64;
        let mut short = false;
        let mut count = 0;
        egui::ScrollArea::vertical()
            .max_height((screen.y - 320.0).max(160.0))
            .show(ui, |ui| {
                for id in ids {
                    if let Some(entry) = self.catalog.file(id) {
                        count += 1;
                        let destination = entry.destination(&self.config);
                        let remaining = entry
                            .size
                            .saturating_sub(download::partial_bytes(&destination));
                        total += remaining;
                        ui.group(|ui| {
                            ui.set_width(ui.available_width());
                            ui.label(egui::RichText::new(&entry.name).strong());
                            let note = note(entry);
                            if !note.is_empty() {
                                ui.add(egui::Label::new(note).wrap());
                            }
                            ui.horizontal_wrapped(|ui| {
                                let revision: String = entry.revision.chars().take(10).collect();
                                ui.label(t!(
                                    "dialog.download.source",
                                    repo = entry.repo,
                                    revision = revision,
                                    size = gigabytes(entry.size)
                                ));
                                if ui
                                    .link(t!("dialog.download.page"))
                                    .on_hover_text(entry.page())
                                    .clicked()
                                {
                                    ui.ctx().open_url(egui::OpenUrl::new_tab(entry.page()));
                                }
                            });
                            license_line(ui, &entry.license);
                            ui.add(
                                egui::Label::new(t!(
                                    "dialog.download.destination",
                                    path = destination.display()
                                ))
                                .wrap()
                                .selectable(false),
                            );
                            if let Some(free) = download::free_space(&destination) {
                                short |= free < remaining + download::SPARE_BYTES;
                                ui.label(
                                    egui::RichText::new(t!(
                                        "dialog.download.free",
                                        free = gigabytes(free)
                                    ))
                                    .weak(),
                                );
                            }
                        });
                    } else if let Some(model) = self.catalog.ollama(id) {
                        count += 1;
                        total += model.size;
                        ui.group(|ui| {
                            ui.set_width(ui.available_width());
                            ui.label(egui::RichText::new(&model.name).strong());
                            ui.add(
                                egui::Label::new(t!(
                                    "dialog.download.ollama",
                                    model = model.model,
                                    size = gigabytes(model.size)
                                ))
                                .wrap(),
                            );
                            license_line(ui, &model.license);
                        });
                    }
                }
            });
        ui.label(
            egui::RichText::new(t!(
                "dialog.download.total",
                count = count,
                size = gigabytes(total)
            ))
            .strong(),
        );
        if short {
            widgets::warning(ui, &t!("dialog.download.short"));
        }
        if !self.config.download_enabled {
            widgets::warning(ui, &t!("models.disabled"));
        }
        crate::anim::checkbox(ui, accepted, t!("dialog.download.accept"));
        ui.horizontal(|ui| {
            let ready = *accepted && !short && count > 0 && self.config.download_enabled;
            if ui
                .add_enabled(ready, egui::Button::new(t!("dialog.download.start")))
                .clicked()
            {
                *keep = false;
                self.actions.push(Action::StartDownload(ids.to_vec()));
            }
            if ui.button(t!("common.close")).clicked() {
                *keep = false;
            }
        });
    }

    /// 확인 창을 연다. 이미 가졌거나 받는 중인 것은 뺀다.
    pub fn ask_download(&mut self, ids: Vec<String>) {
        let ids: Vec<String> = ids
            .into_iter()
            .filter(|id| !self.downloads.contains_key(id))
            .filter(|id| match self.catalog.file(id) {
                Some(entry) => matches!(
                    self.file_status(entry),
                    Status::Missing | Status::Partial(_)
                ),
                None => self.catalog.ollama(id).is_some(),
            })
            .collect();
        if ids.is_empty() {
            self.say(&t!("models.nothing"));
        } else {
            self.modal = Some(Modal::Download {
                ids,
                accepted: false,
            });
        }
    }

    /// 확인 창에서 「받기」를 누른 뒤에만 부른다.
    pub fn start_download(&mut self, ids: Vec<String>) {
        if !self.config.download_enabled {
            return;
        }
        for id in ids {
            if self.downloads.contains_key(&id) {
                continue;
            }
            let (task, total) = if let Some(entry) = self.catalog.file(&id) {
                (
                    DownloadTask::File(Box::new(entry.clone()), entry.destination(&self.config)),
                    entry.size,
                )
            } else if let Some(model) = self.catalog.ollama(&id) {
                (
                    DownloadTask::Ollama(model.model.clone(), Box::new(self.config.clone())),
                    model.size,
                )
            } else {
                continue;
            };
            self.queue_download(id, task, total, None);
        }
        self.say(&t!("models.started"));
    }

    /// 받는 차례에 넣는다
    pub(crate) fn queue_download(
        &mut self,
        id: String,
        task: DownloadTask,
        total: u64,
        name: Option<String>,
    ) {
        if self.downloads.contains_key(&id) {
            return;
        }
        self.download_serial += 1;
        let serial = self.download_serial;
        let cancel = Arc::new(AtomicBool::new(false));
        let name_is_link = name.is_some();
        self.downloads.insert(
            id.clone(),
            Active {
                name,
                serial,
                cancel: cancel.clone(),
                phase: None,
                done: 0,
                total,
                speed: None,
                mark: None,
                task: name_is_link.then(|| task.clone()),
            },
        );
        let _ = self.downloader.send(DownloadJob {
            id,
            serial,
            task,
            cancel,
        });
    }

    fn download_name(&self, id: &str) -> String {
        self.catalog
            .file(id)
            .map(|e| e.name.clone())
            .or_else(|| self.catalog.ollama(id).map(|m| m.name.clone()))
            .unwrap_or_else(|| id.to_owned())
    }

    pub fn download_event(&mut self, id: String, serial: u64, event: DownloadEvent) {
        // 취소하고 다시 넣은 경우, 앞의 요청이 보낸 것은 버린다
        let Some(active) = self.downloads.get(&id).filter(|a| a.serial == serial) else {
            return;
        };
        let linked = active.name.clone();
        match event {
            DownloadEvent::Progress(phase, done) => {
                let now = self.clock;
                if let Some(active) = self.downloads.get_mut(&id) {
                    match active.mark {
                        _ if phase != Phase::Downloading => active.mark = None,
                        Some((at, before)) if now - at >= 1.0 => {
                            active.speed = Some(done.saturating_sub(before) as f64 / (now - at));
                            active.mark = Some((now, done));
                        }
                        Some(_) => {}
                        None if done > 0 => active.mark = Some((now, done)),
                        None => {}
                    }
                    active.phase = Some(phase);
                    active.done = done;
                }
            }
            DownloadEvent::NoInfo(error) => self.problem(error),
            DownloadEvent::Finished(outcome) => {
                let removed = self.downloads.remove(&id);
                let name = linked.clone().unwrap_or_else(|| self.download_name(&id));
                match outcome {
                    Ok(true) => {
                        self.say(&t!("models.done", name = name));
                        if self.catalog.file(&id).is_some() {
                            self.check_after_download.push(id);
                        }
                        self.refresh_lists();
                        if linked.is_some() {
                            self.rescan_models();
                        }
                        self.actions.push(Action::RefreshOllama);
                    }
                    Ok(false) => self.say(&t!("models.cancelled", name = name)),
                    Err(error) => {
                        // 링크로 받던 것은 대기열에 남겨 다시 넣을 수 있게 한다
                        if let Some(active) = removed
                            && let Some(task) = active.task
                        {
                            self.models.failed.push(crate::queue_ui::Failed {
                                id,
                                name: name.clone(),
                                task,
                                total: active.total,
                                error: error.clone(),
                            });
                        }
                        self.problem(t!("models.failed", name = name, error = error))
                    }
                }
            }
        }
    }

    /// 새로 읽은 목록에 방금 받은 파일이 보이는지 확인한다.
    pub fn verify_downloads_are_listed(&mut self) {
        for id in std::mem::take(&mut self.check_after_download) {
            let Some(entry) = self.catalog.file(&id) else {
                continue;
            };
            let list = self.lists.model_lists.get(&entry.kind);
            if list.is_some_and(|list| entry.find_in(list).is_none()) {
                let message = t!(
                    "models.not_listed",
                    name = entry.name,
                    path = entry.destination(&self.config).display()
                );
                self.problem(message);
            }
        }
    }
}
