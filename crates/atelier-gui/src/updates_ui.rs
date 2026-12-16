//! 업데이트 확인과 같은 파일 찾기의 화면. 확인과 해시는 `model_updates`가 한다.

use crate::app::{App, Modal};
use crate::dialog_window;
use crate::jobs::Event;
use atelier_core::download::gigabytes;
use atelier_core::model_info::ModelFile;
use atelier_core::model_ops::{self, Rename};
use atelier_core::model_updates::{self, Version};
use atelier_core::t;
use eframe::egui;
use std::path::PathBuf;
use std::time::Duration;

/// CivitAI에 몰아서 묻지 않는 간격
const PAUSE: Duration = Duration::from_millis(300);
const LIST_HEIGHT: f32 = 320.0;

#[derive(Default)]
pub struct Checking {
    pub done: usize,
    pub total: usize,
    pub failed: usize,
}

/// 같은 파일 묶음과, 묶음마다 남길 것
pub struct Duplicates {
    pub groups: Vec<Vec<PathBuf>>,
    pub keep: Vec<usize>,
}

impl App {
    /// 확인 결과가 바뀌거나 목록을 다시 읽으면 카드의 수를 다시 센다
    pub fn recount_updates(&mut self) {
        let files = &self.model_library.files;
        let hide = self.config.hide_gated_versions;
        self.models.pending = files
            .iter()
            .filter_map(|f| {
                let count = model_updates::pending(&self.models.updates, f, files, hide);
                (count > 0).then(|| (f.path.clone(), count))
            })
            .collect();
        if self.models.pending.is_empty() {
            self.models.updates_only = false;
        }
    }

    fn save_updates(&mut self) {
        if let Err(error) = model_updates::save(&self.library.root, &self.models.updates) {
            self.problem(error.to_string());
        }
        self.recount_updates();
    }

    pub fn start_update_check(&mut self) {
        let ids = model_updates::ids(&self.model_library.files);
        if self.models.checking.is_some() || ids.is_empty() {
            return;
        }
        self.models.checking = Some(Checking {
            total: ids.len(),
            ..Checking::default()
        });
        let report = self.report.clone();
        std::thread::spawn(move || {
            for id in ids {
                let found = model_updates::fetch(id).map_err(|e| e.to_string());
                report.send(Event::UpdateChecked(id, found));
                std::thread::sleep(PAUSE);
            }
        });
    }

    pub fn update_checked(&mut self, id: u64, found: Result<Vec<Version>, String>) {
        let Some(checking) = self.models.checking.as_mut() else {
            return;
        };
        checking.done += 1;
        match found {
            Ok(versions) => {
                self.models.updates.models.entry(id).or_default().versions = versions;
            }
            Err(error) => {
                checking.failed += 1;
                self.problem(error);
            }
        }
        let Some(checking) = &self.models.checking else {
            return;
        };
        if checking.done < checking.total {
            return;
        }
        let failed = checking.failed;
        self.models.checking = None;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        self.models.updates.checked = atelier_core::util::local_date(now);
        self.save_updates();
        let count = self.models.pending.len();
        self.say(&t!("models.update.done", count = count, failed = failed));
    }

    /// 정보 받기와 함께 온 버전 목록을 기록에 넣는다(업데이트 확인의 결과와 같은 곳)
    pub fn versions_fetched(&mut self, id: u64, versions: Vec<Version>) {
        self.models.updates.models.entry(id).or_default().versions = versions;
        self.save_updates();
    }

    pub fn find_duplicates(&mut self) {
        if self.models.finding {
            return;
        }
        self.models.finding = true;
        let files = self.model_library.files.clone();
        let report = self.report.clone();
        std::thread::spawn(move || {
            let found = model_updates::duplicates(&files).map_err(|e| e.to_string());
            report.send(Event::Duplicates(found));
        });
    }

    pub fn duplicates_found(&mut self, found: Result<Vec<Vec<PathBuf>>, String>) {
        self.models.finding = false;
        match found {
            Ok(groups) if groups.is_empty() => self.say(&t!("models.duplicates.none")),
            Ok(groups) => {
                self.reload_list();
                // 처음에는 작품이 가장 많이 쓰는 것을 남긴다
                let keep = groups
                    .iter()
                    .map(|group| {
                        (0..group.len())
                            .rev()
                            .max_by_key(|&i| self.works_using_files(&group[i..=i]))
                            .unwrap_or(0)
                    })
                    .collect();
                self.modal = Some(Modal::Duplicates(Box::new(Duplicates { groups, keep })));
            }
            Err(error) => self.problem(error),
        }
    }

    pub fn duplicates_modal(
        &mut self,
        ui: &mut egui::Ui,
        found: &mut Duplicates,
        keep_open: &mut bool,
    ) {
        egui::ScrollArea::vertical()
            .max_height(LIST_HEIGHT)
            .show(ui, |ui| {
                for (group, keep) in found.groups.iter().zip(found.keep.iter_mut()) {
                    dialog_window::card(ui, |ui| {
                        for (index, path) in group.iter().enumerate() {
                            let Some(file) = self.model_library.by_path(path) else {
                                continue;
                            };
                            let using = self.works_using_files(std::slice::from_ref(path));
                            let name = format!("{}\\{}", file.root_folder, file.name);
                            let note = if using > 0 {
                                t!("models.duplicates.used", count = using)
                            } else {
                                t!("models.duplicates.unused")
                            };
                            if ui
                                .add(egui::RadioButton::new(*keep == index, name))
                                .clicked()
                            {
                                *keep = index;
                            }
                            ui.label(
                                egui::RichText::new(format!("{} · {note}", gigabytes(file.size)))
                                    .weak(),
                            );
                        }
                    });
                }
            });
        let locked = self.model_files_locked();
        dialog_window::footer(ui, |ui| {
            let ok = egui::Button::new(t!("models.duplicates.trash"));
            if ui.add_enabled(!locked, ok).clicked() {
                self.remove_duplicates(found);
                *keep_open = false;
            }
            if ui.button(t!("common.close")).clicked() {
                *keep_open = false;
            }
        });
    }

    /// 남기지 않는 것을 휴지통으로 보내고, 그것을 쓰던 작품은 남긴 파일을 가리키게 한다
    fn remove_duplicates(&mut self, found: &Duplicates) {
        let mut gone = Vec::new();
        let mut kept: Vec<(PathBuf, ModelFile)> = Vec::new();
        for (group, keep) in found.groups.iter().zip(&found.keep) {
            let Some(stay) = group.get(*keep).and_then(|p| self.model_library.by_path(p)) else {
                continue;
            };
            for path in group.iter().filter(|p| **p != stay.path) {
                gone.push(path.clone());
                kept.push((path.clone(), stay.clone()));
            }
        }
        let files: Vec<ModelFile> = gone
            .iter()
            .filter_map(|p| self.model_library.by_path(p).cloned())
            .collect();
        let removed = self.trash_model_files(&files);
        let renames: Vec<Rename> = files
            .iter()
            .filter(|f| removed.contains(&f.path))
            // 같은 이름의 파일이 다른 모델 폴더에 남아 있으면 작품은 그대로 둔다
            .filter(|f| {
                !self
                    .model_library
                    .files
                    .iter()
                    .any(|other| other.kind == f.kind && other.name == f.name)
            })
            .filter_map(|f| {
                let stay = &kept.iter().find(|(path, _)| *path == f.path)?.1;
                (stay.root_folder == f.root_folder).then(|| Rename {
                    kind: f.kind,
                    root_folder: f.root_folder,
                    old: f.name.clone(),
                    new: stay.name.clone(),
                })
            })
            .collect();
        if !removed.is_empty() {
            self.say(&t!("models.deleted", count = removed.len()));
            self.after_model_change(&renames, &[]);
        }
    }

    /// 상세창의 「업데이트」 칸
    pub fn sheet_versions(&mut self, ui: &mut egui::Ui, file: &ModelFile) {
        let Some(id) = file.info.civitai_model_id else {
            return;
        };
        let hide = self.config.hide_gated_versions;
        let entry = self
            .models
            .updates
            .models
            .get(&id)
            .cloned()
            .unwrap_or_default();
        let (mut get, mut skip, mut back) = (None, None, None);
        let row = |ui: &mut egui::Ui, version: &Version, buttons: &mut dyn FnMut(&mut egui::Ui)| {
            ui.horizontal(|ui| {
                ui.label(&version.name);
                let about = [
                    version.base_model.clone(),
                    gigabytes(version.size),
                    version.published.clone(),
                ];
                let about: Vec<&str> = about
                    .iter()
                    .map(String::as_str)
                    .filter(|a| !a.is_empty())
                    .collect();
                ui.label(egui::RichText::new(about.join(" · ")).weak());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), buttons);
            });
        };
        // 게시일이 최신인 것이 위(`model_updates::listed`). 옵션에 따라 같은 계열만 또는 모든 계열.
        // 같은 모델 페이지에서 받은 내 파일은 버전마다 모두 보이고, 한 버전에 파일이 여럿이면 그 아래에 들여 쓴다.
        // 건너뛴 버전(업데이트든 옛 버전이든)은 아래 접힌 묶음에 따로 있다
        let all = self.config.version_families == atelier_core::config::VersionFamilies::All;
        let listed: Vec<Version> = model_updates::listed(&self.models.updates, file, all, hide)
            .into_iter()
            .cloned()
            .collect();
        let mine_of = |version: &Version| -> Vec<&ModelFile> {
            self.model_library
                .files
                .iter()
                .filter(|f| f.kind == file.kind && f.info.civitai_model_id == Some(id))
                .filter(|f| f.info.civitai_version_id == Some(version.id))
                .collect()
        };
        let skipped: Vec<&Version> = listed
            .iter()
            .filter(|v| entry.skipped.contains(&v.id) && mine_of(v).is_empty())
            .collect();
        let shown: Vec<(&Version, Vec<&ModelFile>)> = listed
            .iter()
            .filter(|v| !skipped.iter().any(|s| s.id == v.id))
            .map(|version| (version, mine_of(version)))
            .collect();
        let mut delete: Option<PathBuf> = None;
        // 내 파일 줄: 「내 파일」은 「건너뛰기」 자리, 「삭제」는 「받기」 자리의 가운데에 놓아 위아래 줄과 열을 맞춘다
        let font = egui::TextStyle::Button.resolve(ui.style());
        let pad = ui.spacing().button_padding.x * 2.0;
        let measure = |ui: &egui::Ui, text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        };
        let (skip_slot, get_slot) = (
            measure(ui, &t!("models.update.skip")) + pad,
            measure(ui, &t!("dialog.download.start")) + pad,
        );
        let (mine_width, delete_width) = (
            measure(ui, &t!("models.update.mine")),
            measure(ui, &t!("models.delete")) + pad,
        );
        let centered =
            |ui: &mut egui::Ui, slot: f32, inner: f32, add: &mut dyn FnMut(&mut egui::Ui)| {
                let height = ui.spacing().interact_size.y;
                ui.allocate_ui_with_layout(
                    egui::vec2(slot.max(inner), height),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(slot.max(inner));
                        ui.add_space(((slot - inner) / 2.0).max(0.0));
                        add(ui);
                    },
                );
            };
        let mut mine_buttons = |ui: &mut egui::Ui, path: &PathBuf| {
            centered(ui, skip_slot, mine_width, &mut |ui| {
                ui.add(
                    egui::Label::new(egui::RichText::new(t!("models.update.mine")).weak())
                        .selectable(false),
                );
            });
            centered(ui, get_slot, delete_width, &mut |ui| {
                if ui.button(t!("models.delete")).clicked() {
                    delete = Some(path.clone());
                }
            });
        };
        for (version, owned) in shown {
            match owned.as_slice() {
                // 내 파일이 없는 버전은 건너뛰기와(받을 수 있으면) 받기
                [] => row(ui, version, &mut |ui| {
                    if ui.button(t!("models.update.skip")).clicked() {
                        skip = Some(version.id);
                    }
                    if version.size > 0 && ui.button(t!("dialog.download.start")).clicked() {
                        get = Some(version.id);
                    }
                }),
                [only] => row(ui, version, &mut |ui| mine_buttons(ui, &only.path)),
                several => {
                    row(ui, version, &mut |_| {});
                    for mine in several {
                        ui.horizontal(|ui| {
                            ui.add_space(18.0);
                            let name = mine.name.rsplit('\\').next().unwrap_or(&mine.name);
                            ui.label(name.trim_end_matches(".safetensors"));
                            ui.label(egui::RichText::new(gigabytes(mine.size)).weak());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| mine_buttons(ui, &mine.path),
                            );
                        });
                    }
                }
            }
        }
        let open_id = ui.make_persistent_id(("model_skipped", id));
        let mut open: bool = ui.data(|d| d.get_temp(open_id)).unwrap_or(false);
        if !skipped.is_empty() {
            let label = t!("models.update.skipped", count = skipped.len());
            // 꺾쇠가 돌며 펼쳐지는 일반 단추(비교 화면의 「같은 설정」과 같은 짜임)
            let turn = crate::anim::flag(ui.ctx(), open_id.with("turn"), open, crate::anim::FAST)
                * std::f32::consts::TAU
                / 4.0;
            let button =
                egui::Button::new((label, egui::containers::menu::chevron_atom(turn, None)));
            if ui.add(button).clicked() {
                open = !open;
                ui.data_mut(|d| d.insert_temp(open_id, open));
            }
        }
        crate::anim::unfold(ui, "model_skipped", open && !skipped.is_empty(), |ui| {
            for version in &skipped {
                row(ui, version, &mut |ui| {
                    if ui.button(t!("models.unhide")).clicked() {
                        back = Some(version.id);
                    }
                });
            }
        });
        let mut muted = entry.muted;
        let mute = crate::anim::checkbox(ui, &mut muted, t!("models.update.mute")).changed();
        if !self.models.updates.checked.is_empty() {
            let date = self.models.updates.checked.clone();
            ui.label(egui::RichText::new(t!("models.update.checked", date = date)).weak());
        }
        if skip.is_some() || back.is_some() || mute {
            let entry = self.models.updates.models.entry(id).or_default();
            entry.muted = muted;
            if let Some(version) = skip {
                entry.skipped.insert(version);
            }
            if let Some(version) = back {
                entry.skipped.remove(&version);
            }
            self.save_updates();
        }
        if let Some(path) = delete {
            self.ask_delete(vec![path]);
        }
        // 받기는 「링크로 받기」를 거쳐 크기와 폴더를 보고 누른다
        if let Some(version) = get {
            self.open_link_with(format!(
                "https://civitai.com/models/{id}?modelVersionId={version}"
            ));
        }
    }

    /// 고른 모델의 업데이트 알림을 한 번에 끄거나 켠다
    pub fn mute_updates(&mut self, files: &[PathBuf], muted: bool) {
        let ids: Vec<u64> = files
            .iter()
            .filter_map(|p| self.model_library.by_path(p)?.info.civitai_model_id)
            .collect();
        for id in ids {
            self.models.updates.models.entry(id).or_default().muted = muted;
        }
        self.save_updates();
    }

    /// 고른 모델 가운데 번호가 있는 것의 알림이 모두 꺼져 있는지. 번호 있는 것이 없으면 `None`
    pub fn all_muted(&self, files: &[PathBuf]) -> Option<bool> {
        let mut ids = files
            .iter()
            .filter_map(|p| self.model_library.by_path(p)?.info.civitai_model_id)
            .peekable();
        ids.peek()?;
        Some(ids.all(|id| self.models.updates.models.get(&id).is_some_and(|e| e.muted)))
    }

    /// 지울 때 하는 확인(휴지통에 담기는지)까지 거쳐 지우고, 지워진 경로를 돌려준다
    pub fn trash_model_files(&mut self, files: &[ModelFile]) -> Vec<PathBuf> {
        // 휴지통 호출은 화면 스레드의 COM 설정과 섞지 않는다
        let (gone, error) = std::thread::scope(|scope| {
            scope
                .spawn(|| model_ops::trash_models(files))
                .join()
                .unwrap_or_default()
        });
        if let Some(error) = error {
            self.problem(error.to_string());
        }
        if self
            .models
            .selected
            .as_ref()
            .is_some_and(|p| gone.contains(p))
        {
            self.models.selected = None;
        }
        if self
            .models
            .cursor
            .as_ref()
            .is_some_and(|p| gone.contains(p))
        {
            self.models.cursor = None;
        }
        // 목록이 다시 읽히기 전에도 지운 카드는 바로 빠진다
        self.model_library.files.retain(|f| !gone.contains(&f.path));
        gone
    }
}
