//! 모델 관리의 폴더 트리와 파일 정리(옮기기·이름 바꾸기·삭제).
//!
//! 파일을 다루는 일은 `model_ops`가 하고, 여기서는 묻고 나서 이름을 기억하는 곳들을 따라 고친다.

use crate::app::{App, Modal};
use crate::dialog_window;
use crate::widgets::{self, Line};
use atelier_core::model_info::{Kind, ModelFile};
use atelier_core::model_ops::{self, Rename};
use atelier_core::t;
use eframe::egui::{self, Align2, Rect, Sense, pos2, vec2};
use std::path::{Path, PathBuf};

/// 왼쪽 판의 처음 폭(바깥 여백 포함). 보이는 판의 폭이 설정의 분류 판과 같다
pub const TREE_WIDTH: f32 = 210.0;
/// 끌어 줄일 수 있는 가장 좁은 너비
pub const TREE_LEAST: f32 = 120.0;
const ROW: f32 = 29.0;
const INDENT: f32 = 14.0;
/// 삭제 확인에 이름을 늘어놓는 모델 수
const NAMED: usize = 5;

/// 카드에서 끌어낸 모델
pub struct Dragged(pub Vec<PathBuf>);

/// 묻고 있는 파일 정리 일
pub enum FileTask {
    Move {
        files: Vec<PathBuf>,
        /// 모델 폴더 안의 폴더. 비면 최상위
        to: String,
        using: usize,
    },
    Rename {
        file: PathBuf,
        /// 확장자를 뺀 새 이름
        name: String,
        using: usize,
    },
    Delete {
        files: Vec<PathBuf>,
        using: usize,
    },
    /// 태그 모델(`.onnx`와 `.csv`) 삭제
    Tagger {
        name: String,
    },
}

/// 트리에서 이 모델이 놓인 곳. LoRA는 `loras` 안의 폴더, 체크포인트는 `checkpoints\SDXL`처럼 폴더부터
pub fn tree_key(file: &ModelFile) -> String {
    match (file.kind, file.folder()) {
        (Kind::Lora, folder) => folder.to_owned(),
        (Kind::Checkpoint, "") => file.root_folder.to_owned(),
        (Kind::Checkpoint, folder) => format!("{}\\{folder}", file.root_folder),
    }
}

/// `key`가 `folder`이거나 그 아래인지
pub fn inside(key: &str, folder: &str) -> bool {
    key == folder
        || key
            .strip_prefix(folder)
            .is_some_and(|rest| rest.starts_with('\\'))
}

/// 트리의 폴더를 모델 폴더(`root_folder`) 안의 경로로 바꾼다. 다른 모델 폴더면 `None`
fn within(kind: Kind, root_folder: &str, key: &str) -> Option<String> {
    match kind {
        Kind::Lora => Some(key.to_owned()),
        Kind::Checkpoint if key == root_folder => Some(String::new()),
        Kind::Checkpoint => key
            .strip_prefix(root_folder)?
            .strip_prefix('\\')
            .map(str::to_owned),
    }
}

fn parent(key: &str) -> &str {
    key.rfind('\\').map_or("", |at| &key[..at])
}

fn leaf(key: &str) -> &str {
    key.rsplit('\\').next().unwrap_or(key)
}

impl App {
    /// 생성이나 정보 받기가 파일을 쓰는 동안에는 옮기고 지우지 않는다
    pub fn model_files_locked(&self) -> bool {
        !self.batches.is_empty() || self.models.bulk.is_some() || !self.models.busy.is_empty()
    }

    /// 모두 같은 분류, 같은 모델 폴더에 있어야 함께 옮길 수 있다
    pub fn movable(&self, files: &[PathBuf]) -> bool {
        let mut found = files.iter().map(|p| self.model_library.by_path(p));
        let Some(Some(first)) = found.next() else {
            return false;
        };
        found.all(|f| f.is_some_and(|f| f.kind == first.kind && f.root_folder == first.root_folder))
    }

    pub(crate) fn works_using_files(&self, files: &[PathBuf]) -> usize {
        let models: Vec<(Kind, String)> = files
            .iter()
            .filter_map(|p| self.model_library.by_path(p))
            .map(|f| (f.kind, f.name.clone()))
            .collect();
        model_ops::works_using(&self.shelf.works, &models)
    }

    /// `to`는 끌어다 놓은 폴더(트리의 이름). 없으면 지금 있는 폴더를 고른 채 연다
    pub fn ask_move(&mut self, files: Vec<PathBuf>, to: Option<&str>) {
        if self.model_files_locked() || !self.movable(&files) {
            return;
        }
        let Some(first) = files.first().and_then(|p| self.model_library.by_path(p)) else {
            return;
        };
        let to = match to {
            Some(key) => match within(first.kind, first.root_folder, key) {
                Some(folder) => folder,
                None => return,
            },
            None => first.folder().to_owned(),
        };
        self.reload_list();
        let using = self.works_using_files(&files);
        self.modal = Some(Modal::ModelFiles(Box::new(FileTask::Move {
            files,
            to,
            using,
        })));
    }

    pub fn ask_rename(&mut self, file: PathBuf) {
        if self.model_files_locked() {
            return;
        }
        let name = file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.reload_list();
        let using = self.works_using_files(std::slice::from_ref(&file));
        self.modal = Some(Modal::ModelFiles(Box::new(FileTask::Rename {
            file,
            name,
            using,
        })));
    }

    pub fn ask_delete(&mut self, files: Vec<PathBuf>) {
        if self.model_files_locked() || files.is_empty() {
            return;
        }
        self.reload_list();
        let using = self.works_using_files(&files);
        self.modal = Some(Modal::ModelFiles(Box::new(FileTask::Delete {
            files,
            using,
        })));
    }

    /// 입력이 있는 창(옮기기·이름 바꾸기)과 삭제 확인
    pub fn model_files_modal(&mut self, ui: &mut egui::Ui, task: &mut FileTask, keep: &mut bool) {
        let locked = self.model_files_locked();
        match task {
            FileTask::Move { files, to, using } => {
                let Some(first) = files.first().and_then(|p| self.model_library.by_path(p)) else {
                    *keep = false;
                    return;
                };
                let (kind, root_folder, from) =
                    (first.kind, first.root_folder, first.folder().to_owned());
                let mut folders: Vec<String> = vec![String::new()];
                folders.extend(
                    self.models
                        .folders_of(kind)
                        .iter()
                        .filter_map(|key| within(kind, root_folder, key))
                        .filter(|f| !f.is_empty()),
                );
                let top = t!("models.move.top");
                let labels: Vec<String> = folders
                    .iter()
                    .map(|f| if f.is_empty() { top.clone() } else { f.clone() })
                    .collect();
                let at = folders.iter().position(|f| f == to);
                dialog_window::card(ui, |ui| {
                    widgets::field(ui, &t!("models.move.folder"), |ui, width| {
                        let current = at.map_or(top.as_str(), |i| labels[i].as_str());
                        let natural = widgets::list_box_width(ui, &labels, current, f32::INFINITY);
                        dialog_window::needs(ui, ui.cursor().left() + natural);
                        if let Some(picked) =
                            widgets::dropdown_list(ui, "model_move_to", width, current, &labels, at)
                        {
                            to.clone_from(&folders[picked]);
                        }
                    });
                    if *using > 0 {
                        dialog_window::fitted_label(ui, t!("models.move.works", count = *using));
                    }
                });
                // 모두 이미 그 폴더에 있으면 할 일이 없다
                let elsewhere = files.len() > 1 || *to != from;
                dialog_window::footer(ui, |ui| {
                    let ok = egui::Button::new(t!("models.move"));
                    if ui.add_enabled(!locked && elsewhere, ok).clicked() {
                        self.move_models(files, to);
                        *keep = false;
                    }
                    if ui.button(t!("common.cancel")).clicked() {
                        *keep = false;
                    }
                });
            }
            FileTask::Rename { file, name, using } => {
                let extension = file
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default();
                let mut enter = false;
                dialog_window::card(ui, |ui| {
                    widgets::field(ui, &t!("models.rename.field"), |ui, width| {
                        let field = ui.add(
                            crate::look::singleline(name)
                                .desired_width(width)
                                .char_limit(180),
                        );
                        dialog_window::focus_first(ui, &field);
                        enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    });
                    if *using > 0 {
                        ui.label(t!("models.move.works", count = *using));
                    }
                });
                let typed = name.trim();
                let ready = !locked
                    && !typed.is_empty()
                    && !typed.contains('\\')
                    && file.file_stem().is_some_and(|s| s != typed);
                dialog_window::footer(ui, |ui| {
                    let ok = egui::Button::new(t!("models.rename"));
                    if ui.add_enabled(ready, ok).clicked() || (enter && ready) {
                        self.rename_model(file, &format!("{typed}{extension}"));
                        *keep = false;
                    }
                    if ui.button(t!("common.cancel")).clicked() {
                        *keep = false;
                    }
                });
            }
            FileTask::Delete { files, using } => {
                let mut lines = vec![Line::Text(t!("models.delete.body"))];
                lines.extend(
                    files
                        .iter()
                        .take(NAMED)
                        .filter_map(|p| p.file_name())
                        .map(|n| Line::Text(n.to_string_lossy().into_owned())),
                );
                if files.len() > NAMED {
                    lines.push(Line::Text("…".to_owned()));
                }
                if *using > 0 {
                    lines.push(Line::Text(t!("models.delete.works", count = *using)));
                }
                let buttons = [(t!("models.delete"), !locked), (t!("common.cancel"), true)];
                let title = t!("models.delete.title", count = files.len());
                match widgets::notice(ui, &title, &lines, None, &buttons) {
                    Some(0) => {
                        self.delete_models(files);
                        *keep = false;
                    }
                    Some(_) => *keep = false,
                    None => {}
                }
            }
            FileTask::Tagger { name } => {
                let lines = [
                    Line::Text(t!("models.delete.body")),
                    Line::Text(format!("{name}.onnx")),
                ];
                let buttons = [(t!("models.delete"), true), (t!("common.cancel"), true)];
                let title = t!("models.delete.title", count = 1);
                match widgets::notice(ui, &title, &lines, None, &buttons) {
                    Some(0) => {
                        let folder = atelier_core::tagger::folder(&self.config);
                        match atelier_core::tagger::remove(&folder, name) {
                            Ok(()) => self.say(&t!("models.deleted", count = 1)),
                            Err(error) => self.problem(error.to_string()),
                        }
                        *keep = false;
                    }
                    Some(_) => *keep = false,
                    None => {}
                }
            }
        }
    }

    fn move_models(&mut self, files: &[PathBuf], to: &str) {
        let mut renames = Vec::new();
        let mut moved: Vec<(PathBuf, PathBuf)> = Vec::new();
        for path in files {
            let Some(file) = self.model_library.by_path(path).cloned() else {
                continue;
            };
            let name = match file.path.file_name() {
                Some(n) if to.is_empty() => n.to_string_lossy().into_owned(),
                Some(n) => format!("{to}\\{}", n.to_string_lossy()),
                None => continue,
            };
            if name == file.name {
                continue;
            }
            self.move_one(&file, &name, &mut renames, &mut moved);
        }
        let count = renames.len();
        self.after_model_change(&renames, &moved);
        if count > 0 {
            self.say(&t!("models.moved", count = count));
        }
    }

    fn rename_model(&mut self, path: &Path, file_name: &str) {
        let Some(file) = self.model_library.by_path(path).cloned() else {
            return;
        };
        let name = match file.folder() {
            "" => file_name.to_owned(),
            folder => format!("{folder}\\{file_name}"),
        };
        let mut renames = Vec::new();
        let mut moved = Vec::new();
        self.move_one(&file, &name, &mut renames, &mut moved);
        let done = !renames.is_empty();
        self.after_model_change(&renames, &moved);
        if done {
            self.say(&t!("models.renamed"));
        }
    }

    fn move_one(
        &mut self,
        file: &ModelFile,
        name: &str,
        renames: &mut Vec<Rename>,
        moved: &mut Vec<(PathBuf, PathBuf)>,
    ) {
        let root = &self.config.model_root;
        match model_ops::move_model(&self.library.root, root, file, name) {
            Ok(done) => {
                moved.push((file.path.clone(), root.join(file.root_folder).join(name)));
                renames.push(done.rename);
                if let Some(error) = done.left {
                    self.problem(error.to_string());
                }
            }
            Err(error) => self.problem(error.to_string()),
        }
    }

    /// 옮긴 이름을 기억하는 곳(작품, 열린 편집, LoRA 메모, 사용 횟수)을 따라 고치고 목록을 다시 읽는다
    pub(crate) fn after_model_change(&mut self, renames: &[Rename], moved: &[(PathBuf, PathBuf)]) {
        if !renames.is_empty() {
            let lock = &self.lock;
            if let Err(error) = model_ops::rewrite_works(&self.library, renames, || lock.hold()) {
                self.problem(error.to_string());
            }
            // 열린 편집이 옛 이름을 도로 적지 않게 같은 규칙으로 고친다
            if let Some(editor) = self.editor.as_mut() {
                // 「해제」가 옛 이름을 되살리지 않게 한다
                editor.applied_recipe = None;
                model_ops::rewrite_work(&mut editor.work, renames);
                if let Some(settings) = editor.draft.settings.as_mut() {
                    model_ops::rewrite_settings(settings, renames);
                }
            }
            if atelier_core::config::rename_lora_notes(&mut self.lora_notes, renames)
                && let Err(error) =
                    atelier_core::config::save_lora_notes(&self.library.root, &self.lora_notes)
            {
                self.problem(error.to_string());
            }
            atelier_core::stats::rename_uses(&self.library.root, renames);
            if let Err(error) = atelier_core::recipes::rewrite(&self.library.root, renames) {
                self.problem(error.to_string());
            }
            self.reload_recipes();
            self.usage = atelier_core::stats::usage(&self.library.root);
            self.reload_list();
        }
        for (old, new) in moved {
            if self.models.selected.as_ref() == Some(old) {
                self.models.selected = Some(new.clone());
            }
            if self.models.cursor.as_ref() == Some(old) {
                self.models.cursor = Some(new.clone());
            }
        }
        if let Some(picked) = self.models.picked.as_mut() {
            picked.clear();
        }
        self.refresh_lists();
    }

    fn delete_models(&mut self, paths: &[PathBuf]) {
        let files: Vec<ModelFile> = paths
            .iter()
            .filter_map(|p| self.model_library.by_path(p).cloned())
            .collect();
        let gone = self.trash_model_files(&files);
        if gone.is_empty() {
            return;
        }
        self.say(&t!("models.deleted", count = gone.len()));
        self.after_model_change(&[], &[]);
    }

    /// 왼쪽 폴더 트리. 줄을 누르면 그 폴더와 아래만 보이고, 카드를 끌어다 놓으면 옮길지 묻는다
    pub fn model_tree(&mut self, ui: &mut egui::Ui) {
        let kind = self.models.kind;
        let folders = self.models.folders_of(kind).to_vec();
        let keys: Vec<String> = self
            .model_library
            .files
            .iter()
            .filter(|f| f.kind == kind && (self.models.show_hidden || !f.info.hidden))
            .map(tree_key)
            .collect();
        egui::ScrollArea::vertical()
            .id_salt("model_tree_scroll")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                // 고른 줄의 강조색 알약은 줄들 뒤에 한 장으로 그려, 다른 줄을 고르면 그리로 미끄러진다
                let slot = ui.painter().add(egui::Shape::Noop);
                self.models.tree_chosen = None;
                self.tree_row(ui, None, 0, false, keys.len(), &folders);
                self.tree_level(ui, "", 0, &folders, &keys);
                let pill_id = egui::Id::unique(("model_tree_pill", kind == Kind::Lora));
                let drawn = self.models.tree_chosen.map(|(row, id)| {
                    let key = egui::Id::unique(&self.models.folder).value();
                    let pill = crate::anim::sliding_pill(ui.ctx(), pill_id, key, row);
                    // 고른 줄을 가리켜 커진 만큼 알약도 함께 커진다
                    let grown = egui::tv::scale_of(ui.ctx(), id);
                    Rect::from_center_size(pill.center(), pill.size() * grown)
                });
                if let Some((pill, alpha)) = fading_pill(ui.ctx(), pill_id, drawn) {
                    ui.painter().set(
                        slot,
                        egui::Shape::rect_filled(
                            pill,
                            crate::look::pill_radius(pill.height()),
                            crate::look::palette(ui).line.gamma_multiply(alpha),
                        ),
                    );
                }
            });
    }

    /// 왼쪽 판 맨 위의 분류 줄(체크포인트·LoRA·레시피·받기). 폴더 줄과 같은 모양이고 고른 줄의 알약이 미끄러진다
    pub fn section_rows(
        &mut self,
        ui: &mut egui::Ui,
        items: &[(String, Option<usize>)],
        at: usize,
    ) -> Option<usize> {
        let mut picked = None;
        ui.spacing_mut().item_spacing.y = 1.0;
        let slot = ui.painter().add(egui::Shape::Noop);
        let mut chosen_row = None;
        for (index, (name, count)) in items.iter().enumerate() {
            let width = ui.available_width();
            let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
            let id = egui::Id::unique(("model_section", index));
            let response = ui.interact(rect, id.with("row"), Sense::click());
            let selected = index == at;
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
            if selected {
                chosen_row = Some((rect, response.id));
            }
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
                .lerp_to_gamma(crate::anim::readable_on(crate::theme::accent()), chosen);
            let font = egui::TextStyle::Body.resolve(ui.style());
            let shown = ui.painter().text(
                pos2(rect.left() + 8.0, rect.center().y),
                Align2::LEFT_CENTER,
                name,
                font,
                ink,
            );
            let mut need = shown.width() + 16.0;
            if let Some(count) = count {
                let faint = visuals
                    .weak_text_color()
                    .lerp_to_gamma(crate::anim::readable_on(crate::theme::accent()), chosen);
                let number = ui.painter().text(
                    pos2(rect.right() - 8.0, rect.center().y),
                    Align2::RIGHT_CENTER,
                    count,
                    egui::TextStyle::Small.resolve(ui.style()),
                    faint,
                );
                need += 6.0 + number.width();
            }
            self.models.tree_need = self.models.tree_need.max(need);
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
            if response.clicked() && !selected {
                picked = Some(index);
            }
        }
        let pill_id = egui::Id::unique("model_section_pill");
        let drawn = chosen_row.map(|(row, id)| {
            let pill = crate::anim::sliding_pill(ui.ctx(), pill_id, at as u64, row);
            let grown = egui::tv::scale_of(ui.ctx(), id);
            Rect::from_center_size(pill.center(), pill.size() * grown)
        });
        if let Some((pill, alpha)) = fading_pill(ui.ctx(), pill_id, drawn) {
            ui.painter().set(
                slot,
                egui::Shape::rect_filled(
                    pill,
                    crate::look::pill_radius(pill.height()),
                    crate::theme::accent().gamma_multiply(alpha),
                ),
            );
        }
        picked
    }

    fn tree_level(
        &mut self,
        ui: &mut egui::Ui,
        under: &str,
        depth: usize,
        folders: &[String],
        keys: &[String],
    ) {
        for key in folders.iter().filter(|f| parent(f) == under) {
            let children = folders.iter().any(|f| parent(f) == key);
            let count = keys.iter().filter(|k| inside(k, key)).count();
            self.tree_row(ui, Some(key), depth, children, count, folders);
            if children {
                let open = !self.models.collapsed.contains(key);
                crate::anim::unfold(ui, key, open, |ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    self.tree_level(ui, key, depth + 1, folders, keys);
                });
            }
        }
    }

    fn tree_row(
        &mut self,
        ui: &mut egui::Ui,
        key: Option<&str>,
        depth: usize,
        children: bool,
        count: usize,
        folders: &[String],
    ) {
        let width = ui.available_width();
        let (rect, _) = ui.allocate_exact_size(vec2(width, ROW), Sense::hover());
        let id = egui::Id::unique("model_tree").with((self.models.kind == Kind::Lora, key));
        // 줄을 펼치고 접어 자리가 바뀌어도 올림·반동 상태를 이어 가도록 이름으로 id를 정한다
        let response = ui.interact(rect, id.with("row"), Sense::click());
        let selected = !self.models.updates_only && self.models.folder.as_deref() == key;
        // 옮길 수 있는 모델을 끌고 올라온 줄만 받는다
        let carried = egui::DragAndDrop::payload::<Dragged>(ui.ctx());
        let accepts = carried.as_ref().is_some_and(|d| {
            let target = key.unwrap_or("");
            d.0.first()
                .and_then(|p| self.model_library.by_path(p))
                .is_some_and(|f| within(f.kind, f.root_folder, target).is_some())
                && (key.is_none() || folders.iter().any(|f| f == target))
        });
        let over = accepts && response.contains_pointer();
        let hover = crate::anim::flag(
            ui.ctx(),
            id.with("hover"),
            response.contains_pointer() && carried.is_none(),
            crate::anim::FAST,
        );
        let chosen = crate::anim::flag(ui.ctx(), id.with("chosen"), selected, crate::anim::FAST);
        let target = crate::anim::flag(ui.ctx(), id.with("drop"), over, crate::anim::FAST);
        let visuals = ui.visuals().clone();
        let radius = crate::look::pill_radius(rect.height());
        if selected {
            self.models.tree_chosen = Some((rect, response.id));
        }
        // 줄도 단추처럼 올리면 떠오르고, 누르면 납작해졌다 반동한다
        let lift = egui::tv::begin(ui);
        let painter = ui.painter();
        painter.rect_filled(
            rect,
            radius,
            visuals
                .widgets
                .hovered
                .weak_bg_fill
                .gamma_multiply(hover * (1.0 - chosen)),
        );
        // 고른 줄의 글자는 강조색 알약 위에서 읽히는 색(흰색)
        let ink = visuals
            .text_color()
            .lerp_to_gamma(visuals.strong_text_color(), chosen);
        let weak = visuals.weak_text_color();
        if target > 0.01 {
            painter.rect_stroke(
                rect,
                radius,
                egui::Stroke::new(1.5, crate::theme::accent().gamma_multiply(target)),
                egui::StrokeKind::Inside,
            );
        }
        let left = rect.left() + 4.0 + depth as f32 * INDENT;
        let chevron = Rect::from_min_size(pos2(left, rect.top()), vec2(16.0, ROW));
        let mut toggled = false;
        if let Some(key) = key
            && children
        {
            let press = ui.interact(chevron, id.with("chevron"), Sense::click());
            let open = !self.models.collapsed.contains(key);
            let turn = crate::anim::flag(ui.ctx(), id.with("turn"), open, crate::anim::MOVE);
            // 닫히면 오른쪽, 펼치면 아래를 가리키는 꺾쇠
            let angle = turn * std::f32::consts::FRAC_PI_2;
            let (sin, cos) = angle.sin_cos();
            let spin =
                |x: f32, y: f32| chevron.center() + vec2(x * cos - y * sin, x * sin + y * cos);
            let color = if press.hovered() { ink } else { weak };
            ui.painter().line(
                vec![spin(-2.0, -4.0), spin(2.0, 0.0), spin(-2.0, 4.0)],
                egui::Stroke::new(1.5, color),
            );
            if press.clicked() {
                toggled = true;
                if !self.models.collapsed.remove(key) {
                    self.models.collapsed.insert(key.to_owned());
                }
            }
        }
        let name = key.map_or_else(|| t!("models.filter.folder"), |k| leaf(k).to_owned());
        let font = egui::TextStyle::Body.resolve(ui.style());
        let small = egui::TextStyle::Small.resolve(ui.style());
        let number = ui.painter().text(
            pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            count,
            small,
            weak,
        );
        let from = if key.is_some() {
            left + 18.0
        } else {
            left + 4.0
        };
        // 이름이 잘리지 않고 다 보이는 너비. 트리를 끌어 넓힐 수 있는 끝이다
        let whole = ui
            .painter()
            .layout_no_wrap(name.clone(), font.clone(), visuals.text_color())
            .size()
            .x;
        let need = (from - rect.left()) + whole + 6.0 + number.width() + 8.0;
        self.models.tree_need = self.models.tree_need.max(need);
        let mut job = egui::text::LayoutJob::simple_singleline(name.clone(), font, ink);
        job.wrap = egui::text::TextWrapping::truncate_at_width(number.left() - from - 6.0);
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(
            pos2(from, rect.center().y - galley.size().y / 2.0),
            galley,
            ink,
        );
        if let Some(lift) = lift {
            if selected {
                // 고른 줄의 알약은 줄들 뒤에 따로 있어, 그림자를 입히면 알약 위를 덮는다. 크기 변화만 준다
                egui::tv::end_flat(ui, lift, &response);
            } else {
                egui::tv::end(ui, lift, &response, radius.into());
            }
        }
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, &name));
        if response.clicked() && !toggled {
            self.models.updates_only = false;
            self.models.folder = key.map(str::to_owned);
        }
        if accepts && let Some(dragged) = response.dnd_release_payload::<Dragged>() {
            self.ask_move(dragged.0.clone(), Some(key.unwrap_or("")));
        }
    }
}

/// 고른 줄이 없어지면(업데이트를 묶어 볼 때) 강조색 알약은 마지막 자리에서 서서히 사라진다
fn fading_pill(ctx: &egui::Context, id: egui::Id, drawn: Option<Rect>) -> Option<(Rect, f32)> {
    let alpha = crate::anim::flag(ctx, id.with("fade"), drawn.is_some(), crate::anim::FAST);
    if let Some(rect) = drawn {
        ctx.data_mut(|d| d.insert_temp(id.with("last"), rect));
    }
    let rect = drawn.or_else(|| ctx.data(|d| d.get_temp::<Rect>(id.with("last"))))?;
    (alpha > 0.001).then_some((rect, alpha))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_are_matched_by_whole_names() {
        assert!(inside("a\\b", "a") && inside("a", "a"));
        assert!(!inside("ab", "a") && !inside("a", "a\\b"));
        assert_eq!(
            within(Kind::Checkpoint, "checkpoints", "checkpoints\\SDXL").as_deref(),
            Some("SDXL")
        );
        assert_eq!(within(Kind::Checkpoint, "checkpoints", "unet"), None);
        assert_eq!(parent("a\\b"), "a");
        assert_eq!(leaf("a\\b"), "b");
    }
}
