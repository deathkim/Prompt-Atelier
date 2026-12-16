//! 「링크로 받기」: CivitAI·Hugging Face 주소를 한 줄에 하나씩 붙여 넣으면 무엇을 어디에 받는지 보이고,
//! 개수와 크기를 본 뒤 눌러야 받는다. 창은 모델 상세창과 같은 틀이다(`sheet_frame`).

use crate::app::{App, Modal};
use crate::jobs::DownloadTask;
use crate::{dialog_window, widgets};
use atelier_core::civitai::{self, Model, Version};
use atelier_core::download::{self, gigabytes};
use atelier_core::huggingface::{self, FAMILIES, Place, Repo};
use atelier_core::model_info::Kind;
use atelier_core::t;
use eframe::egui;
use std::path::Path;

/// 창의 기본 크기와 줄일 수 있는 한계
const SIZE: egui::Vec2 = egui::vec2(560.0, 560.0);
const LEAST: egui::Vec2 = egui::vec2(440.0, 400.0);
/// 정보 칸이 줄어드는 한계
const INFO_LEAST: f32 = 80.0;
/// 주소를 고치는 동안에는 묻지 않고, 이만큼 그대로이면 조회한다
const SETTLE: f64 = 0.5;
/// 한 번에 받는 주소의 수
const MAX_LINKS: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Civitai(civitai::Link),
    Hf(huggingface::Link),
}

pub enum Found {
    Civitai(Model),
    Hf(Repo),
}

struct Item {
    source: Source,
    serial: u64,
    typed_at: f64,
    asked: bool,
    found: Option<Result<Found, String>>,
    /// Hugging Face에서 사용자가 고르는 종류와 계열(`FAMILIES`의 번호)
    kind: Kind,
    family: Option<usize>,
}

#[derive(Default)]
pub struct LinkDraft {
    pub text: String,
    read: String,
    items: Vec<Item>,
}

/// 창의 자리(옮기고 늘린 것)와 닫히는 동안 그대로 보이는 내용
#[derive(Default)]
pub struct LinkSheet {
    window: Option<egui::Rect>,
    leaving: Option<Box<LinkDraft>>,
}

fn open_id() -> egui::Id {
    egui::Id::unique("link_sheet_open")
}

/// 지금 받을 수 있는 것 하나
struct Ready {
    id: String,
    task: DownloadTask,
    size: u64,
    name: String,
}

fn parse(line: &str) -> Option<Source> {
    civitai::parse_link(line)
        .map(Source::Civitai)
        .or_else(|| huggingface::parse_link(line).map(Source::Hf))
}

/// 받는 곳이 비어 있고 자리가 넉넉한지. 아니면 보일 까닭
fn blocked(destination: &Path, size: u64) -> Option<String> {
    if destination.exists() {
        return Some(t!("models.link.exists"));
    }
    let remaining = size.saturating_sub(download::partial_bytes(destination));
    download::free_space(destination)
        .is_some_and(|free| free < remaining + download::SPARE_BYTES)
        .then(|| t!("dialog.download.short"))
}

impl App {
    pub fn open_link_dialog(&mut self) {
        self.open_link_with(String::new());
    }

    /// 주소를 적어 둔 채 연다
    pub fn open_link_with(&mut self, text: String) {
        self.modal = Some(Modal::Link(Box::new(LinkDraft {
            text,
            ..LinkDraft::default()
        })));
    }

    /// 늦게 온 답은 버린다. 주소를 바꾸면 번호가 달라진다
    pub fn link_found(&mut self, serial: u64, found: Result<Found, String>) {
        if let Some(Modal::Link(draft)) = self.modal.as_mut()
            && let Some(item) = draft.items.iter_mut().find(|i| i.serial == serial)
        {
            item.found = Some(found);
        }
    }

    /// 적힌 줄을 항목으로 맞춘다. 그대로인 주소는 조회한 것과 고른 것을 지킨다
    fn read_links(&mut self, draft: &mut LinkDraft, now: f64) {
        if draft.text == draft.read {
            return;
        }
        draft.read.clone_from(&draft.text);
        let mut before = std::mem::take(&mut draft.items);
        for source in draft.text.lines().filter_map(parse) {
            if draft.items.len() == MAX_LINKS {
                break;
            }
            if draft.items.iter().any(|i| i.source == source) {
                continue;
            }
            let kept = before.iter().position(|i| i.source == source);
            let item = kept.map(|at| before.remove(at)).unwrap_or_else(|| {
                self.link_serial += 1;
                Item {
                    source,
                    serial: self.link_serial,
                    typed_at: now,
                    asked: false,
                    found: None,
                    kind: Kind::Lora,
                    family: None,
                }
            });
            draft.items.push(item);
        }
    }

    /// 창이 열린 정도(0~1). 뒤 화면이 물러나는 데도 쓴다
    pub fn link_sheet_progress(&self, ctx: &egui::Context) -> f32 {
        crate::anim::flag(
            ctx,
            open_id(),
            matches!(self.modal, Some(Modal::Link(_))),
            crate::anim::MOVE,
        )
    }

    /// 열려 있거나 닫히는 중인 링크로 받기 창. 열린 동안 내용은 `self.modal`에 있다
    pub fn link_window(&mut self, ctx: &egui::Context) {
        let open = matches!(self.modal, Some(Modal::Link(_)));
        let p = self.link_sheet_progress(ctx);
        let mut draft = if open {
            let Some(Modal::Link(draft)) = self.modal.take() else {
                return;
            };
            draft
        } else {
            match self.link_sheet.leaving.take() {
                Some(draft) if p > 0.001 => draft,
                _ => return,
            }
        };
        if open {
            // 모델 상세창 위에서 열려도 늘 그 위에 놓인다
            ctx.move_to_top(egui::LayerId::new(
                egui::Order::Middle,
                egui::Id::unique(("link", "sheet")),
            ));
        }
        let screen = ctx.content_rect();
        let rect = crate::sheet_frame::place(screen, self.link_sheet.window, SIZE, LEAST);
        let free = open && !egui::Popup::is_any_open(ctx);
        let mut keep =
            !(free && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)));
        let shown = crate::sheet_frame::show(ctx, "link", p, open, rect, LEAST, |ui, rect| {
            let inner = rect.shrink(crate::sheet_frame::PAD);
            let mut sheet = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            sheet.set_clip_rect(rect);
            let head = inner.with_max_y(inner.top() + crate::sheet_frame::HEAD);
            let mut row = sheet.new_child(
                egui::UiBuilder::new()
                    .max_rect(head)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
            );
            if crate::anim::close_button(&mut row)
                .on_hover_text(t!("common.close"))
                .clicked()
            {
                keep = false;
            }
            row.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(t!("models.link.title"))
                            .text_style(egui::TextStyle::Heading),
                    )
                    .selectable(false)
                    .truncate(),
                )
                .on_hover_text(t!("models.link.help"));
            });
            let body = inner.with_min_y(head.bottom() + 8.0);
            let mut content = sheet.new_child(
                egui::UiBuilder::new()
                    .max_rect(body)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
            );
            widgets::form(&mut content, "link", |ui| {
                self.link_body(ui, &mut draft, &mut keep);
            });
        });
        if open {
            self.link_sheet.window = Some(shown.rect);
        }
        if open && keep && self.modal.is_none() {
            self.modal = Some(Modal::Link(draft));
        } else {
            // 닫히는 동안 마지막 모습을 그대로 보인다. 다음 열림은 새 내용으로 시작한다
            self.link_sheet.leaving = Some(draft);
            ctx.request_repaint();
        }
    }

    fn link_body(&mut self, ui: &mut egui::Ui, draft: &mut LinkDraft, keep: &mut bool) {
        dialog_window::card(ui, |ui| {
            ui.label(t!("models.link.address"));
            let width = ui.available_width();
            let field = dialog_window::text_area(ui, "link_text", &mut draft.text, width, 3, "");
            dialog_window::focus_first(ui, &field);
        });
        let now = ui.input(|i| i.time);
        self.read_links(draft, now);
        for item in draft.items.iter_mut().filter(|i| !i.asked) {
            let left = SETTLE - (now - item.typed_at);
            if left <= 0.0 {
                item.asked = true;
                crate::jobs::link_lookup(item.source.clone(), item.serial, self.report.clone());
            } else {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_secs_f64(left));
            }
        }

        let mut ready: Vec<Ready> = Vec::new();
        // 정보 칸은 단추 줄을 뺀 나머지 높이를 채운다. 창을 늘리면 함께 늘어난다
        let footer = 8.0 + ui.spacing().interact_size.y + ui.spacing().item_spacing.y * 2.0;
        let margins = f32::from(dialog_window::CARD_MARGIN) * 2.0 + 4.0;
        let height = (ui.available_height() - footer - margins).max(INFO_LEAST);
        dialog_window::card(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("link_items")
                .min_scrolled_height(height)
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, item) in draft.items.iter_mut().enumerate() {
                        if index > 0 {
                            ui.separator();
                        }
                        // 조회가 끝나면 새 내용이 서서히 나타난다
                        let fade = egui::Id::unique("link_item").with(item.serial);
                        let opacity = crate::anim::flag(
                            ui.ctx(),
                            fade,
                            item.found.is_some(),
                            crate::anim::FAST,
                        );
                        ui.push_id(item.serial, |ui| {
                            if item.found.is_some() {
                                ui.multiply_opacity(opacity);
                            }
                            ready.extend(self.link_item(ui, item));
                        });
                    }
                });
        });

        let total: u64 = ready.iter().map(|r| r.size).sum();
        let can = !ready.is_empty() && self.config.download_enabled;
        dialog_window::footer(ui, |ui| {
            let label = if ready.is_empty() {
                t!("dialog.download.start")
            } else {
                t!(
                    "models.link.get",
                    count = ready.len(),
                    size = gigabytes(total)
                )
            };
            if ui.add_enabled(can, egui::Button::new(label)).clicked() {
                for r in std::mem::take(&mut ready) {
                    self.models.failed.retain(|f| f.id != r.id);
                    self.queue_download(r.id, r.task, r.size, Some(r.name));
                }
                *keep = false;
            }
            if ui.button(t!("common.close")).clicked() {
                *keep = false;
            }
        });
    }

    /// 찾은 모델 하나를 보이고, 지금 받을 수 있으면 돌려준다
    fn link_item(&mut self, ui: &mut egui::Ui, item: &mut Item) -> Option<Ready> {
        let (kind, family) = (&mut item.kind, &mut item.family);
        match item.found.as_mut() {
            None => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(t!("models.link.searching"));
                });
                None
            }
            Some(Err(error)) => {
                ui.add(egui::Label::new(error.as_str()).wrap());
                None
            }
            Some(Ok(Found::Civitai(model))) => self.civitai_item(ui, model),
            Some(Ok(Found::Hf(repo))) => self.hf_item(ui, repo, kind, family),
        }
    }

    /// 이름과 모델 페이지 링크 한 줄
    fn link_head(ui: &mut egui::Ui, name: &str, page: &str) {
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(egui::RichText::new(name).strong()).truncate());
            if ui
                .link(t!("models.link.page"))
                .on_hover_text(page)
                .clicked()
            {
                ui.ctx().open_url(egui::OpenUrl::new_tab(page));
            }
        });
    }

    /// 파일 이름·크기·받을 폴더, 그리고 받을 수 없으면 그 까닭
    fn link_target(
        &self,
        ui: &mut egui::Ui,
        id: &str,
        file_name: &str,
        size: u64,
        destination: &Path,
    ) -> bool {
        let folder = destination.parent().unwrap_or(destination);
        // 계열 폴더가 잘리지 않게 모델 폴더 안이면 그 아래만 보인다
        let folder = folder
            .strip_prefix(&self.config.model_root)
            .unwrap_or(folder);
        ui.add(egui::Label::new(format!("{file_name} · {}", gigabytes(size))).truncate());
        ui.add(
            egui::Label::new(t!("dialog.download.destination", path = folder.display())).truncate(),
        );
        let why = if self.downloads.contains_key(id) {
            Some(t!("models.queued"))
        } else {
            blocked(destination, size)
        };
        let free = why.is_none();
        if let Some(why) = why {
            ui.label(egui::RichText::new(why).weak());
        }
        free
    }

    fn civitai_item(&mut self, ui: &mut egui::Ui, model: &mut Model) -> Option<Ready> {
        let names: Vec<String> = model
            .versions
            .iter()
            .map(|v| format!("{} · {}", v.name, v.base_model))
            .collect();
        let at = model.chosen.min(names.len().saturating_sub(1));
        let page = model.page(model.versions.get(at)?);
        Self::link_head(ui, &model.name, &page);
        ui.horizontal(|ui| {
            ui.label(&model.kind);
            if let Some(picked) =
                widgets::dropdown_list(ui, "link_version", 420.0, &names[at], &names, Some(at))
            {
                model.chosen = picked;
            }
        });
        if model.non_commercial {
            widgets::warning(ui, &t!("models.non_commercial"));
        }
        let version: &Version = model.versions.get(model.chosen)?;
        let Some(file) = &version.download else {
            ui.label(egui::RichText::new(t!("models.link.unsupported")).weak());
            return None;
        };
        let id = format!("civitai:{}", file.file_id);
        let destination = file.destination(&self.config);
        self.link_target(ui, &id, &file.file_name, file.size, &destination)
            .then(|| Ready {
                task: DownloadTask::Civitai {
                    version: Box::new(version.clone()),
                    config: Box::new(self.config.clone()),
                    root: self.library.root.clone(),
                },
                size: file.size,
                name: model.name.clone(),
                id,
            })
    }

    fn hf_item(
        &mut self,
        ui: &mut egui::Ui,
        repo: &mut Repo,
        kind: &mut Kind,
        family: &mut Option<usize>,
    ) -> Option<Ready> {
        Self::link_head(ui, &repo.link.repo, &repo.page());
        if repo.files.is_empty() {
            ui.label(egui::RichText::new(t!("models.link.unsupported")).weak());
            return None;
        }
        let paths: Vec<String> = repo.files.iter().map(|f| f.path.clone()).collect();
        let at = repo.chosen.min(paths.len() - 1);
        if let Some(picked) =
            widgets::dropdown_list(ui, "hf_file", 420.0, &paths[at], &paths, Some(at))
        {
            repo.chosen = picked;
        }
        ui.horizontal(|ui| {
            let kinds = [t!("models.link.lora"), t!("models.link.checkpoint")];
            let now = usize::from(*kind == Kind::Checkpoint);
            if let Some(picked) =
                widgets::dropdown_list(ui, "hf_kind", 130.0, &kinds[now], &kinds, Some(now))
            {
                *kind = [Kind::Lora, Kind::Checkpoint][picked];
            }
            let families: Vec<String> = FAMILIES.iter().map(|(f, _)| (*f).to_owned()).collect();
            let current = family.map_or_else(|| t!("models.link.family"), |i| families[i].clone());
            if let Some(picked) =
                widgets::dropdown_list(ui, "hf_family", 150.0, &current, &families, *family)
            {
                *family = Some(picked);
            }
        });
        let file = repo.files.get(repo.chosen)?.clone();
        // 계열을 고르기 전에는 어디에 받을지 정해지지 않는다
        let Some(family) = *family else {
            ui.add(
                egui::Label::new(format!("{} · {}", file.name(), gigabytes(file.size))).truncate(),
            );
            return None;
        };
        let place = Place {
            kind: *kind,
            family: FAMILIES[family].0,
        };
        let destination = place.destination(&self.config, &file);
        let id = format!("hf:{}", destination.display());
        self.link_target(ui, &id, file.name(), file.size, &destination)
            .then(|| Ready {
                size: file.size,
                name: file.name().to_owned(),
                task: DownloadTask::Hf {
                    url: repo.url(&file),
                    file,
                    place,
                    config: Box::new(self.config.clone()),
                },
                id,
            })
    }
}
