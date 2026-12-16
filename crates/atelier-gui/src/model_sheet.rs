//! 모델 상세창: 가운데 큰 창. 왼쪽은 표지와 예시 그림, 오른쪽은 정보이며 여기서 바로 고친다.
//! 열림·닫힘은 창 안 전체 보기와 같고, ‹ ›는 지금 걸러진 목록의 이웃으로 좌우 슬라이드한다.

use crate::app::{Action, App, Screen};
use crate::images;
use crate::model_library;
use crate::model_tab::{self, InfoDraft, ModelAction};
use crate::thumbs;
use crate::widgets;
use atelier_core::download::gigabytes;
use atelier_core::model_info::{self, Edit, Example, Info, Kind, ModelFile};
use atelier_core::t;
use eframe::egui::{self, Id, Rect, Stroke, pos2, vec2};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

const WIDTH: f32 = 1040.0;
const HEIGHT: f32 = 700.0;
const LEFT: f32 = 380.0;
/// 창을 줄일 수 있는 한계
const MIN_SIZE: egui::Vec2 = vec2(700.0, 460.0);
/// 정보 표에서 이름과 값 사이
const NAME_GAP: f32 = 12.0;
/// 정보 표에서 왼쪽 쌍과 오른쪽 쌍 사이
const PAIR_GAP: f32 = 36.0;
/// 오른쪽 정보 칸과 왼쪽 그림 칸이 줄어드는 한계
const INFO_LEAST: f32 = 320.0;
const PICTURES_LEAST: f32 = 220.0;
/// 예시 줄(부채꼴)의 자리 높이와 가운데 그림의 높이
const FAN_AREA: f32 = 70.0;
const FAN_HEIGHT: f32 = 50.0;
/// 큰 그림 아래 프롬프트 칸의 가장 큰 높이와 설정값 칸의 높이
const PROMPT_HEIGHT: f32 = 96.0;
/// 그림 아래 글 칸의 안쪽 여백
const TEXT_SIDE: f32 = 10.0;
const TEXT_PAD: f32 = 8.0;

/// 그림 받침의 가장자리와 버튼·그림 사이. 모서리가 둥글수록 넓다
fn mat_edge() -> f32 {
    (crate::look::group_radius() - crate::theme::radius()).max(8.0)
}
const BLOCK_GAP: f32 = 6.0;
/// 큰 그림이 줄어들 수 있는 한계 높이
const BIG_LEAST: f32 = 210.0;
/// 그림 위 유리 단추의 지름
pub(crate) const ICON: f32 = 30.0;

#[derive(Default)]
pub struct Sheet {
    /// 지금 보이는 모델. 닫히는 동안에도 남는다
    owner: Option<PathBuf>,
    /// 초안을 만들 때의 정보. 달라지면 다른 곳에서 고친 것이다
    base: Info,
    draft: InfoDraft,
    /// 마지막으로 보낸 저장. 실패해도 같은 것을 되풀이해 보내지 않는다
    sent: Option<Edit>,
    /// 앞의 일이 끝나기를 기다리는 저장
    pending: Vec<(PathBuf, Edit, bool)>,
    examples: Vec<Example>,
    about: String,
    description: String,
    /// 큰 그림에 보이는 예시. `None`은 표지
    shown: Option<String>,
    /// 큰 그림이 겹쳐 바뀌기 전의 그림과 그 성인 등급
    before: Option<(PathBuf, u32)>,
    /// 불러올 때마다 올라가는 번호. 칸의 움직임 기억이 모델마다 새로 시작해, 열릴 때 체크 상자가 움직이지 않는다
    generation: u32,
    /// 예시를 큰 보기로 보는 중
    viewing: bool,
    /// 키로 옮긴 예시가 줄에서 보이게 한다
    follow_example: bool,
    /// 예시 정보를 받아 오라고 한 모델(상세창을 열 때마다 되풀이하지 않는다)
    asked: HashSet<PathBuf>,
    /// 예시 목록을 다시 읽어야 한다
    stale: bool,
    /// 프롬프트·설정값 칸에 글을 보인 예시(넘기면 글이 서서히 바뀐다)
    text_for: Option<String>,
    /// ‹ ›로 넘긴 방향
    turn: f32,
    /// 창을 연 화면. 다른 화면으로 가면 닫는다
    screen: Option<Screen>,
    /// 그림을 놓으면 표지를 바꾸는 곳
    pub drop_rect: Option<Rect>,
    /// 끌어 옮기고 늘린 창의 자리. 없으면 가운데 기본 크기
    window: Option<Rect>,
    /// 왼쪽 그림 칸의 너비. 없으면 기본값
    split: Option<f32>,
}

impl Sheet {
    /// 어떤 일이 끝났다. 보이는 모델이면 예시 목록을 다시 읽는다
    pub fn examples_changed(&mut self, path: &Path) {
        if self.owner.as_deref() == Some(path) {
            self.stale = true;
        }
    }

    /// 지금 큰 그림에 보이는 예시의 번호. 표지이면 표지 예시, 예시가 아니면 `None`
    fn current(&self, cover: &str) -> Option<usize> {
        let name = self.shown.as_deref().unwrap_or(cover);
        self.examples
            .iter()
            .position(|e| atelier_core::model_info::same_example(name, &e.name))
    }
}

fn progress_id() -> Id {
    Id::unique("model_sheet_open")
}

impl App {
    /// 상세창이 열린 정도(0~1). 뒤 화면이 물러나는 데도 쓴다
    pub fn model_sheet_progress(&self, ctx: &egui::Context) -> f32 {
        crate::anim::flag(
            ctx,
            progress_id(),
            self.models.selected.is_some(),
            crate::anim::MOVE,
        )
    }

    /// 매 화면마다 한 번. 대상이 바뀌면 앞의 고침을 저장하고 새 값을 읽는다.
    fn sync_sheet(&mut self, ctx: &egui::Context) {
        if self
            .models
            .sheet
            .screen
            .as_ref()
            .is_some_and(|s| *s != self.screen)
        {
            self.models.selected = None;
            self.models.sheet.screen = None;
        }
        if let Some(path) = &self.models.selected
            && self.model_library.loaded
            && self.model_library.by_path(path).is_none()
        {
            self.models.selected = None;
        }
        if self.models.selected != self.models.sheet.owner {
            self.commit_sheet();
        }
        if std::mem::take(&mut self.models.sheet.stale)
            && let Some(path) = self.models.selected.clone()
            && self.models.sheet.owner.as_ref() == Some(&path)
            && let Some(file) = self.model_library.by_path(&path)
        {
            self.models.sheet.examples = model_info::examples(&self.library.root, &file.info);
        }
        if let Some(path) = self.models.selected.clone() {
            if self.models.sheet.screen.is_none() {
                self.models.sheet.screen = Some(self.screen.clone());
            }
            if self.models.sheet.owner.as_ref() != Some(&path) {
                self.load_sheet(&path);
            } else {
                self.follow_sheet(ctx, &path);
            }
        } else {
            self.models.sheet.screen = None;
        }
        // 기다리던 저장
        let ready = self
            .models
            .sheet
            .pending
            .iter()
            .position(|(path, ..)| !self.models.busy.contains(path));
        if let Some(at) = ready {
            let (path, edit, migrated) = self.models.sheet.pending.remove(at);
            self.actions
                .push(ModelAction::Quiet(path, edit, migrated).into());
        }
    }

    fn load_sheet(&mut self, path: &Path) {
        let Some(file) = self.model_library.by_path(path).cloned() else {
            return;
        };
        let draft = self.draft_for(&file);
        let (about, description) = model_info::descriptions(path);
        let examples = model_info::examples(&self.library.root, &file.info);
        let sheet = &mut self.models.sheet;
        sheet.owner = Some(path.to_path_buf());
        sheet.base = file.info;
        sheet.draft = draft;
        sheet.sent = None;
        sheet.shown = None;
        sheet.before = None;
        sheet.about = about;
        sheet.description = description;
        sheet.examples = examples;
        sheet.generation = sheet.generation.wrapping_add(1);
        sheet.viewing = false;
        // 생성 정보를 확인하지 않은 예시가 있으면 한 번 받아 채운다
        let missing = sheet.examples.iter().any(|e| !e.checked)
            && !sheet.base.no_civitai
            && sheet.base.civitai_version_id.is_some();
        if missing && sheet.asked.insert(path.to_path_buf()) {
            self.actions
                .push(ModelAction::ExampleMeta(path.to_path_buf()).into());
        }
    }

    /// 쓰는 중이 아닐 때: 밖에서 바뀐 정보는 받아 오고, 고친 값은 저장한다.
    fn follow_sheet(&mut self, ctx: &egui::Context, path: &Path) {
        if self.models.busy.contains(path)
            || ctx.text_edit_focused()
            || ctx.input(|i| i.pointer.any_down())
        {
            return;
        }
        let Some(file) = self.model_library.by_path(path).cloned() else {
            return;
        };
        if file.info != self.models.sheet.base {
            let draft = self.draft_for(&file);
            let (about, description) = model_info::descriptions(path);
            let examples = model_info::examples(&self.library.root, &file.info);
            let sheet = &mut self.models.sheet;
            sheet.base = file.info;
            sheet.draft = draft;
            sheet.about = about;
            sheet.description = description;
            sheet.examples = examples;
            return;
        }
        if let Some((edit, migrated)) = self.sheet_changes(&file)
            && self.models.sheet.sent.as_ref() != Some(&edit)
        {
            self.models.sheet.sent = Some(edit.clone());
            self.actions
                .push(ModelAction::Quiet(file.path, edit, migrated).into());
        }
    }

    fn sheet_changes(&self, file: &ModelFile) -> Option<(Edit, bool)> {
        if file.info.broken {
            return None;
        }
        let edit = model_tab::changes(file, &self.models.sheet.draft);
        let migrated = file.kind == Kind::Lora && self.lora_notes.contains_key(&file.name);
        (!edit.is_empty()).then_some((edit, migrated))
    }

    /// 보이던 모델의 남은 고침을 저장 대기에 넣는다. 앱을 닫기 전에도 부른다
    pub fn commit_sheet(&mut self) {
        let Some(path) = self.models.sheet.owner.clone() else {
            return;
        };
        if let Some(file) = self.model_library.by_path(&path).cloned()
            && let Some((edit, migrated)) = self.sheet_changes(&file)
            && self.models.sheet.sent.as_ref() != Some(&edit)
        {
            self.models.sheet.sent = Some(edit.clone());
            self.models.sheet.pending.push((path, edit, migrated));
        }
    }

    /// 앱을 닫기 직전: 남은 고침을 그 자리에서 적는다
    pub fn save_sheet_now(&mut self) {
        self.commit_sheet();
        for (path, edit, _) in std::mem::take(&mut self.models.sheet.pending) {
            if let Some(file) = self.model_library.by_path(&path)
                && let Err(error) = model_info::save(&self.library.root, file, &edit)
            {
                self.problem(error.to_string());
            }
        }
    }

    /// 지금 걸러진 목록에서 이웃 모델로
    fn step_sheet(&mut self, ctx: &egui::Context, by: isize) {
        let shown = self.shown_models();
        let at = shown.iter().position(|i| {
            Some(&self.model_library.files[*i].path) == self.models.selected.as_ref()
        });
        let Some(next) = at
            .and_then(|at| at.checked_add_signed(by))
            .and_then(|at| shown.get(at))
        else {
            return;
        };
        let path = self.model_library.files[*next].path.clone();
        self.models.cursor = Some(path.clone());
        self.models.shelf = crate::model_tab::Shelf::Models;
        self.models.selected = Some(path);
        self.models.reveal = true;
        self.models.sheet.turn = by.signum() as f32;
        crate::anim::restart_appear(ctx, Id::unique("model_sheet_turn"));
    }

    pub fn model_sheet(&mut self, ctx: &egui::Context) {
        self.sync_sheet(ctx);
        let p = self.model_sheet_progress(ctx);
        let open = self.models.selected.is_some();
        self.models.sheet.drop_rect = None;
        let Some(path) = self.models.sheet.owner.clone().filter(|_| p > 0.001) else {
            if !open {
                self.models.sheet.owner = None;
            }
            return;
        };
        let Some(file) = self.model_library.by_path(&path).cloned() else {
            return;
        };
        let screen = ctx.content_rect();
        let rect = crate::sheet_frame::place(
            screen,
            self.models.sheet.window,
            vec2(WIDTH, HEIGHT),
            MIN_SIZE,
        );
        let free = open && self.modal.is_none() && !egui::Popup::is_any_open(ctx);
        let nav = if free {
            crate::keys::read(ctx)
        } else {
            Default::default()
        };
        let viewing = self.models.sheet.viewing;
        let mut close = nav.escape && !viewing;
        let mut step = 0isize;
        let mut split = self.models.sheet.split;
        let shown = crate::sheet_frame::show(ctx, "model", p, open, rect, MIN_SIZE, |ui, rect| {
            let inner = rect.shrink(crate::sheet_frame::PAD);
            let mut sheet = ui.new_child(egui::UiBuilder::new().max_rect(inner));
            sheet.set_clip_rect(rect);
            // 넘길 때는 내용이 넘긴 쪽에서 밀려 들어온다
            let turn =
                crate::anim::appear(ui.ctx(), Id::unique("model_sheet_turn"), crate::anim::MOVE);
            let head = inner.with_max_y(inner.top() + crate::sheet_frame::HEAD);
            self.sheet_head(&mut sheet, head, &file, &mut close, &mut step);
            let body = inner.with_min_y(head.bottom() + 8.0);
            let shifted = body.translate(vec2(
                (1.0 - turn) * self.models.sheet.turn * body.width() * 0.4,
                0.0,
            ));
            let mut content = sheet.new_child(
                egui::UiBuilder::new()
                    .max_rect(shifted)
                    .id_salt(("body", self.models.sheet.generation)),
            );
            content.set_clip_rect(rect.shrink(4.0));
            content.multiply_opacity(turn);
            let most = (shifted.width() - INFO_LEAST - 10.0).max(PICTURES_LEAST);
            let wide = split.unwrap_or(LEFT).clamp(PICTURES_LEAST, most);
            let left = Rect::from_min_size(shifted.min, vec2(wide, shifted.height()));
            let right = shifted.with_min_x(left.right() + 10.0);
            self.sheet_pictures(&mut content, left, &file);
            self.sheet_info(&mut content, right, &file);
            // 그림 칸과 정보 칸 사이를 끌어 너비를 바꾼다
            let seam = Rect::from_min_max(
                pos2(left.right(), shifted.top()),
                pos2(right.left(), shifted.bottom()),
            )
            .expand2(vec2(3.0, 0.0));
            let grab = ui.interact(seam, Id::unique("model_sheet_split"), egui::Sense::drag());
            if grab.hovered() || grab.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if grab.dragged() {
                split = Some((wide + grab.drag_delta().x).clamp(PICTURES_LEAST, most));
            }
        });
        if shown.outside && free {
            close = true;
        }
        let moved = shown.rect;
        if open {
            self.models.sheet.window = Some(moved);
            self.models.sheet.split = split;
        }
        if open && free {
            // 좌우 방향키는 예시 그림을 넘긴다(다음 모델은 위의 ‹ ›). Enter는 예시를 큰 보기로 열고 닫는다
            if nav.escape && viewing {
                self.models.sheet.viewing = false;
            } else if nav.enter {
                self.models.sheet.viewing = !viewing && self.sheet_picture(&file).0.is_some();
            }
            if nav.dx != 0 {
                self.step_example(nav.dx, &file);
            }
        }
        self.example_viewer(ctx, &file, screen, free);
        if step != 0 && open {
            self.step_sheet(ctx, step);
        }
        if close {
            self.models.selected = None;
        }
    }

    /// 이름(바로 고친다)과 하트·⋯·‹ ›·×
    fn sheet_head(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        file: &ModelFile,
        close: &mut bool,
        step: &mut isize,
    ) {
        let editable = !self.models.working(&file.path) && !file.info.broken;
        let fallback = model_tab::fallback_name(file);
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(rect)
                .id_salt(("head", self.models.sheet.generation))
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );
        let ui = &mut row;
        if crate::anim::close_button(ui)
            .on_hover_text(t!("common.close"))
            .clicked()
        {
            *close = true;
        }
        // 모델 관리 탭 밖(편집 탭의 「정보 편집」 등)에서 연 창은 넘길 목록이 없고, 메뉴도 그 자리에서 쓰는 것만 둔다
        let elsewhere = self.sheet_elsewhere();
        if !elsewhere {
            for by in [1, -1] {
                if step_button(ui, by < 0).clicked() {
                    *step = by;
                }
            }
        }
        let dots = crate::anim::dots_button(ui, "model_sheet_more", true);
        egui::Popup::menu(&dots).show(|ui| {
            if elsewhere {
                self.sheet_brief_menu(ui, file, editable);
            } else {
                self.model_extras(ui, file, editable, true);
            }
        });
        let mut favorite = file.info.favorite;
        if ui
            .add_enabled_ui(editable, |ui| widgets::heart_toggle(ui, &mut favorite))
            .inner
            .changed()
        {
            self.actions
                .push(ModelAction::Favorite(file.path.clone(), favorite).into());
        }
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add_space(4.0);
            let changed = self.models.sheet.draft.custom_name.trim() != fallback;
            // 칸은 지금 이름이 들어가는 너비까지만 늘어난다
            let font = egui::TextStyle::Heading.resolve(ui.style());
            let named = ui
                .painter()
                .layout_no_wrap(
                    self.models.sheet.draft.custom_name.clone(),
                    font,
                    ui.visuals().text_color(),
                )
                .size()
                .x;
            let width = (named + 24.0).clamp(60.0, (ui.available_width() - 40.0).max(60.0));
            let field = ui.add_enabled(
                editable,
                crate::look::singleline(&mut self.models.sheet.draft.custom_name)
                    .font(egui::TextStyle::Heading)
                    .frame(egui::Frame::NONE)
                    .desired_width(width),
            );
            if file.info.broken {
                crate::status::flag(ui, field.rect, &t!("models.broken"));
            }
            if widgets::reset_icon(ui, &t!("models.edit.name.reset"), changed) {
                self.models.sheet.draft.custom_name = fallback.clone();
            }
        });
    }

    /// 모델 관리 탭 밖(편집 탭의 「정보 편집」 등)에서 연 창
    fn sheet_elsewhere(&self) -> bool {
        self.models
            .sheet
            .screen
            .as_ref()
            .is_some_and(|s| *s != Screen::Models)
    }

    /// 모델 관리 탭 밖에서 연 창의 「⋯」: 트리거 복사, 미리보기 바꾸기, 파일 위치 열기
    fn sheet_brief_menu(&mut self, ui: &mut egui::Ui, file: &ModelFile, editable: bool) {
        if file.kind == Kind::Lora {
            let (_, has_trigger) = self.lora_facts(&file.name);
            if ui
                .add_enabled(
                    has_trigger,
                    egui::Button::new(t!("models.menu.copy_trigger")),
                )
                .on_disabled_hover_text(t!("models.menu.no_trigger"))
                .clicked()
            {
                self.actions.push(
                    ModelAction::Lora(file.name.clone(), model_library::LoraPick::CopyTrigger)
                        .into(),
                );
                ui.close();
            }
        }
        if ui
            .add_enabled(editable, egui::Button::new(t!("models.preview.change")))
            .clicked()
        {
            self.actions
                .push(ModelAction::PickPreview(file.path.clone()).into());
            ui.close();
        }
        if ui.button(t!("models.folder.open")).clicked() {
            self.actions.push(Action::Reveal(file.path.clone()));
            ui.close();
        }
    }

    /// 큰 그림에 보이는 것: (그림 파일, 성인 등급, 예시 번호). 고른 예시가 없거나 표지이면 표지 그림
    fn sheet_picture(&self, file: &ModelFile) -> (Option<PathBuf>, u32, Option<usize>) {
        let sheet = &self.models.sheet;
        // 표지로 바꾼 직후 새 표지를 다 읽을 때까지는 고른 예시를 그대로 보여 깜빡이지 않게 한다
        let settling = file
            .preview
            .as_deref()
            .is_some_and(|p| self.images.reloading(p));
        let shown = sheet
            .shown
            .as_ref()
            .filter(|name| {
                !atelier_core::model_info::same_example(&file.info.cover, name) || settling
            })
            .and_then(|name| sheet.examples.iter().position(|e| e.name == *name));
        match shown {
            Some(at) => {
                let example = &sheet.examples[at];
                (Some(example.path.clone()), example.level, Some(at))
            }
            None => {
                let at = sheet.examples.iter().position(|e| {
                    atelier_core::model_info::same_example(&file.info.cover, &e.name)
                });
                // 영상 표지면 첫 장면 그림 대신 영상을 되풀이 재생한다
                let cover = file.preview_video.clone().or_else(|| file.preview.clone());
                (cover, file.info.preview_nsfw_level, at)
            }
        }
    }

    /// 좌우 방향키: 예시를 한 장씩 넘긴다. 끝에서는 멈춘다
    fn step_example(&mut self, by: isize, file: &ModelFile) {
        let sheet = &mut self.models.sheet;
        if sheet.examples.is_empty() {
            return;
        }
        let last = sheet.examples.len() - 1;
        // 지금 그림이 예시가 아니면(내가 고른 표지) 오른쪽은 첫 예시, 왼쪽은 마지막 예시로 간다
        let next = match sheet.current(&file.info.cover) {
            Some(at) => at.checked_add_signed(by).map_or(0, |n| n.min(last)),
            None if by > 0 => 0,
            None => last,
        };
        sheet.shown = Some(sheet.examples[next].name.clone());
        sheet.follow_example = true;
    }

    /// 큰 그림(표지나 고른 예시)과 그 위의 단추, 아래의 프롬프트·설정값·작은 그림들
    fn sheet_pictures(&mut self, ui: &mut egui::Ui, rect: Rect, file: &ModelFile) {
        let palette = crate::look::palette(ui);
        ui.painter()
            .rect_filled(rect, crate::look::group_radius(), palette.card);
        let inner = rect.shrink(10.0);
        let examples = self.models.sheet.examples.clone();
        let (path, level, current) = self.sheet_picture(file);
        // 생성 정보를 아직 받는 중이면 글 칸 자리를 미리 잡는다. 받은 뒤에 생기면 큰 그림이 줄어들며 튄다
        let fetching = examples.iter().any(|e| !e.checked)
            && !file.info.no_civitai
            && file.info.civitai_version_id.is_some();
        let has_text = examples.iter().any(|e| e.recipe.is_some()) || fetching;
        let fan_height = if examples.is_empty() { 0.0 } else { FAN_AREA };
        let mut bottom = inner.bottom();
        let fan = Rect::from_min_max(
            pos2(inner.left(), bottom - fan_height),
            pos2(inner.right(), bottom),
        );
        if fan_height > 0.0 {
            bottom -= fan_height + BLOCK_GAP;
        }
        // 글 칸의 높이는 줄 높이에 맞춘다(마지막 줄이 반만 보이지 않고 위아래 여백이 같다)
        let line = ui.text_style_height(&egui::TextStyle::Body);
        // 설정값 칸은 예시 가운데 줄이 가장 많은 것에 맞춘다. 고른 그림마다 달라지면 생성 정보가 없는 영상에서
        // 칸이 줄어 큰 그림이 커진다. 정보를 받는 중에는 두 줄로 잡아 둔다
        let settings_box = has_text.then(|| {
            let font = egui::TextStyle::Body.resolve(ui.style());
            let longest = examples
                .iter()
                .filter_map(|e| e.recipe.as_ref())
                .map(|recipe| {
                    ui.painter()
                        .layout(
                            settings_line(recipe),
                            font.clone(),
                            egui::Color32::WHITE,
                            inner.width() - TEXT_SIDE * 2.0,
                        )
                        .rows
                        .len()
                })
                .max()
                .unwrap_or(1);
            let rows = if fetching { 2 } else { longest.clamp(1, 2) };
            let tall = (rows as f32 * line + TEXT_PAD * 2.0).ceil();
            let top = bottom - tall;
            bottom = top - BLOCK_GAP;
            Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), top + tall))
        });
        let prompt_box = has_text.then(|| {
            let room = bottom - inner.top() - BIG_LEAST;
            let rows = ((room.clamp(36.0, PROMPT_HEIGHT) - TEXT_PAD * 2.0) / line)
                .floor()
                .max(1.0);
            let height = (rows * line + TEXT_PAD * 2.0).ceil();
            let top = bottom - height;
            bottom = top - BLOCK_GAP;
            Rect::from_min_max(pos2(inner.left(), top), pos2(inner.right(), top + height))
        });
        let big = Rect::from_min_max(
            inner.min,
            pos2(inner.right(), bottom.max(inner.top() + 60.0)),
        );
        self.models.sheet.drop_rect = Some(big);
        // 그림 받침: 아래 글 칸과 같은 바탕이라 그림이 판의 한 칸이 된다. 버튼은 받침 윗줄에 고정한다
        ui.painter().rect_filled(
            big,
            crate::look::group_radius(),
            crate::look::palette(ui).field,
        );
        let edge = mat_edge();
        let recipe = current
            .and_then(|at| examples.get(at))
            .and_then(|e| e.recipe.clone());
        match &path {
            Some(path) => {
                let response = self.sheet_big(ui, big, path, level);
                if let Some(example) = current.and_then(|at| examples.get(at)) {
                    response.context_menu(|ui| self.example_menu(ui, file, example));
                }
            }
            None => {
                ui.painter().text(
                    big.center(),
                    egui::Align2::CENTER_CENTER,
                    t!("models.no_preview"),
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().weak_text_color(),
                );
            }
        }
        // 압정(왼쪽 위): 지금 보이는 그림이 표지면 채워지고, 아니면 눌러서 썸네일로 지정한다
        let shown = self
            .models
            .sheet
            .shown
            .as_ref()
            .filter(|name| !atelier_core::model_info::same_example(&file.info.cover, name))
            .cloned();
        if path.is_some() {
            // 오른쪽 위 아이콘들과 같은 유리 원, 같은 크기와 여백
            let spot = Rect::from_min_size(big.left_top() + vec2(edge, edge), vec2(ICON, ICON));
            let on = crate::anim::flag(
                ui.ctx(),
                Id::unique(("model_sheet_pin", &file.path)),
                shown.is_none(),
                crate::anim::FAST,
            );
            let response = widgets::glass_icon(
                ui,
                Id::unique("model_sheet_pin"),
                spot,
                true,
                |painter, rect, ink| pin(painter, rect, ink, on),
            );
            if let Some(name) = &shown
                && response.on_hover_text(t!("models.cover.set")).clicked()
                && !self.models.busy.contains(&file.path)
            {
                self.actions
                    .push(ModelAction::Cover(file.path.clone(), name.clone()).into());
            }
        }
        // 오른쪽 위: 편집으로 보내기, 프롬프트 복사(생성 정보가 없는 그림에서는 흐리게 비활성).
        // 모델 탭 밖(편집 탭 등)에서 연 창에는 보내기가 없다
        if has_text && path.is_some() {
            let sends = !self.sheet_elsewhere();
            let spot = |n: f32| {
                Rect::from_min_size(
                    big.right_top() + vec2(-(edge + ICON + (ICON + 8.0) * (n - 1.0)), edge),
                    vec2(ICON, ICON),
                )
            };
            let sendable = recipe.is_some();
            if sends
                && widgets::glass_icon(
                    ui,
                    Id::unique("model_sheet_send"),
                    spot(2.0),
                    sendable,
                    send_glyph,
                )
                .on_hover_text(t!("models.example.send"))
                .clicked()
                && let Some(recipe) = &recipe
            {
                self.actions.push(Action::SendExample(
                    Box::new(recipe.clone()),
                    model_tab::fallback_name(file),
                    false,
                ));
            }
            let words = recipe.as_ref().is_some_and(|r| !r.positive.is_empty());
            if widgets::glass_icon(
                ui,
                Id::unique("model_sheet_copy"),
                spot(1.0),
                words,
                copy_glyph,
            )
            .on_hover_text(t!("editor.prompt.copy"))
            .clicked()
                && let Some(recipe) = &recipe
            {
                ui.ctx().copy_text(recipe.positive.clone());
                self.say(&t!("editor.prompt.copied"));
            }
        }
        // 프롬프트와 설정값
        if let (Some(prompt_box), Some(settings_box)) = (prompt_box, settings_box) {
            let name = current
                .and_then(|at| examples.get(at))
                .map(|e| e.name.clone());
            let field = palette.field;
            for (area, text, id) in [
                (
                    prompt_box,
                    recipe
                        .as_ref()
                        .map(|r| r.positive.clone())
                        .unwrap_or_default(),
                    "prompt",
                ),
                (
                    settings_box,
                    recipe.as_ref().map(settings_line).unwrap_or_default(),
                    "settings",
                ),
            ] {
                ui.painter()
                    .rect_filled(area, crate::look::group_radius(), field);
                let mut text_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(area.shrink2(vec2(TEXT_SIDE, TEXT_PAD)))
                        .id_salt(("model_sheet_text", id)),
                );
                text_ui.set_clip_rect(area.intersect(ui.clip_rect()));
                // 예시를 넘길 때 글이 서서히 바뀐다
                let at = Id::unique(("model_sheet_text_at", id));
                if self.models.sheet.text_for.as_ref() != name.as_ref() {
                    crate::anim::restart_appear(ui.ctx(), at);
                }
                let p = crate::anim::appear(ui.ctx(), at, crate::anim::FAST);
                text_ui.multiply_opacity(p);
                egui::ScrollArea::vertical()
                    .id_salt(("model_sheet_text_scroll", id))
                    .auto_shrink(false)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(&mut text_ui, |ui| {
                        let color = if id == "prompt" {
                            ui.visuals().text_color()
                        } else {
                            ui.visuals().weak_text_color()
                        };
                        ui.add(
                            egui::Label::new(egui::RichText::new(text).color(color))
                                .wrap()
                                .selectable(false),
                        );
                    });
            }
            self.models.sheet.text_for = name;
        }
        if examples.is_empty() {
            return;
        }
        // 작은 그림들: 편집 탭의 결과 줄과 같은 부채꼴. 고른 그림이 가운데에 선다
        let height = FAN_HEIGHT;
        let scale = height / crate::viewer::STRIP_HEIGHT;
        let thumbs: Vec<(String, Option<PathBuf>, f32, Option<PathBuf>)> = examples
            .iter()
            .map(|e| {
                let wide = match e.recipe.as_ref().and_then(|r| r.width.zip(r.height)) {
                    Some((w, h)) if h > 0 => height * w as f32 / h as f32,
                    _ => height * 0.75,
                };
                (
                    e.name.clone(),
                    Some(e.path.clone()),
                    wide.clamp(height * 0.58, height * 1.5),
                    None,
                )
            })
            .collect();
        let veiled: Vec<bool> = examples
            .iter()
            .map(|e| self.sheet_blurred(&e.path, e.level))
            .collect();
        let count = examples.len();
        let at = current.unwrap_or(0).min(count - 1);
        let (left, right) = (at, count - 1 - at);
        let room = fan.width() / 2.0 - 30.0 * scale;
        let reach = crate::viewer::fan_x(1.0) * scale;
        let fits = if room < reach {
            0
        } else {
            (((room / scale - crate::viewer::fan_x(1.0)) / 30.0).floor() as usize + 1)
                .min(crate::viewer::FAN_REACH)
        };
        let window = left.max(right).min(fits) as f32;
        let items = self.draw_fan(
            ui,
            fan,
            &thumbs,
            &crate::viewer::FanLayout {
                current: at,
                left,
                right,
                window,
                height,
                salt: "model_sheet",
                looped: false,
                veiled: &veiled,
            },
        );
        for item in items {
            let example = &examples[item.index];
            if atelier_core::model_info::same_example(&file.info.cover, &example.name)
                && item.visible > 0.5
                && item.turn.abs() < 0.9
            {
                let corner = crate::look::turned_point(
                    item.rect,
                    item.turn,
                    item.depth,
                    item.rect.left_top() + vec2(3.0, 3.0),
                );
                crate::anim::pin_badge(ui.painter(), corner, 15.0, 1.0, false);
            }
            if item.response.clicked() {
                self.models.sheet.shown = Some(example.name.clone());
            }
            item.response
                .context_menu(|ui| self.example_menu(ui, file, example));
        }
        self.models.sheet.follow_example = false;
    }

    fn sheet_blurred(&self, path: &Path, level: u32) -> bool {
        self.config.blur_adult
            && level >= model_library::ADULT_LEVEL
            && !self.models.shown.contains(path)
    }

    /// 그림 한 장. 성인용이면 흐린 그림 위에 유리 막을 덮고, 풀면 막이 걷히며 또렷한 그림이 나타난다.
    /// 영상이면 재생한다. 막 아래에서도 흐린 장면으로 재생해, 걷을 때 같은 순간의 장면으로 이어진다.
    /// 돌려주는 것은 그림이 놓인 자리와 흐림이 풀린 정도(0 흐림 ~ 1 또렷).
    /// 받침 안에서 그림이 놓일 칸. 버튼 줄 아래에 원래 비율로 넣고, 낮은 그림은 받침 가운데로 올린다
    fn picture_room(&mut self, mat: Rect, path: &Path, level: u32) -> Rect {
        let edge = mat_edge();
        let room = Rect::from_min_max(
            mat.min + vec2(edge, edge + ICON + BLOCK_GAP),
            mat.max - vec2(edge, edge),
        );
        let adult = self.config.blur_adult && level >= model_library::ADULT_LEVEL;
        let side = if adult { thumbs::BLUR } else { images::LARGE };
        match thumbs::fitted(&mut self.images, path, side, room) {
            Some(drawn) => {
                let top = (mat.center().y - drawn.height() / 2.0).max(room.top());
                Rect::from_min_size(pos2(room.left(), top), vec2(room.width(), drawn.height()))
            }
            None => room,
        }
    }

    fn paint_veiled(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        path: &Path,
        level: u32,
        alpha: f32,
    ) -> (Option<Rect>, f32) {
        let adult = self.config.blur_adult && level >= model_library::ADULT_LEVEL;
        let sharp = crate::anim::flag(
            ui.ctx(),
            Id::unique(("model_sheet_veil", path)),
            !self.sheet_blurred(path, level),
            crate::anim::MOVE,
        );
        let side = if adult { thumbs::BLUR } else { images::LARGE };
        let fitted = thumbs::fitted(&mut self.images, path, side, rect);
        if adult && sharp < 1.0 {
            let mut layer =
                ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("veil_blur"));
            layer.multiply_opacity(alpha);
            if !thumbs::paint_video(&layer, &mut self.images, path, true, rect) {
                thumbs::paint(&layer, &mut self.images, path, thumbs::BLUR, rect);
            }
        }
        if sharp > 0.0 {
            let mut layer =
                ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("veil_sharp"));
            layer.multiply_opacity(alpha * sharp);
            if !thumbs::paint_video(&layer, &mut self.images, path, false, rect) {
                thumbs::paint(&layer, &mut self.images, path, images::LARGE, rect);
            }
        }
        if adult
            && sharp < 1.0
            && let Some(area) = fitted
        {
            let mut painter = ui.painter().clone();
            painter.multiply_opacity(alpha * (1.0 - sharp));
            painter.rect_filled(area, crate::theme::radius(), crate::glass::DARK);
        }
        (fitted, sharp)
    }

    /// 큰 그림. 다른 그림으로 바뀔 때는 암전 없이 겹쳐 바뀐다. 누르면 큰 보기, 성인용이면 가운데의 눈 알약으로 푼다
    fn sheet_big(
        &mut self,
        ui: &mut egui::Ui,
        rect: Rect,
        path: &Path,
        level: u32,
    ) -> egui::Response {
        let id = Id::unique("model_sheet_picture");
        let last: Option<(PathBuf, u32)> = ui.data(|d| d.get_temp(id));
        if last.as_ref().map(|(p, _)| p.as_path()) != Some(path) {
            self.models.sheet.before = last;
            ui.data_mut(|d| d.insert_temp(id, (path.to_path_buf(), level)));
            crate::anim::restart_appear(ui.ctx(), id.with("at"));
        }
        let p = crate::anim::appear(ui.ctx(), id.with("at"), crate::anim::MOVE);
        if p < 1.0
            && let Some((before, before_level)) = self.models.sheet.before.clone()
        {
            let room = self.picture_room(rect, &before, before_level);
            self.paint_veiled(ui, room, &before, before_level, 1.0 - p);
        }
        let room = self.picture_room(rect, path, level);
        let (fitted, sharp) = self.paint_veiled(ui, room, path, level, p);
        let area = fitted.unwrap_or(room);
        let response = ui
            .interact(area, id.with("open"), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            self.models.sheet.viewing = true;
        }
        self.veil_pill(ui, area, path, level, sharp);
        let pointed = ui.rect_contains_pointer(area);
        thumbs::sound_toggle(ui, &mut self.images, path, area, pointed);
        response
    }

    /// 성인용 그림 위의 눈 알약. 늘 그림 아래쪽에 있고, 흐릴 때나 그림에 올렸을 때 보인다
    fn veil_pill(&mut self, ui: &mut egui::Ui, area: Rect, path: &Path, level: u32, sharp: f32) {
        if !(self.config.blur_adult && level >= model_library::ADULT_LEVEL) {
            return;
        }
        let hover = ui.rect_contains_pointer(area);
        let shown = crate::anim::flag(
            ui.ctx(),
            Id::unique(("model_sheet_pill", path)),
            sharp < 0.5 || hover,
            crate::anim::FAST,
        );
        if shown <= 0.01 {
            return;
        }
        let size = vec2(46.0, ICON);
        let spot = Rect::from_center_size(pos2(area.center().x, area.bottom() - 26.0), size);
        let hidden = self.sheet_blurred(path, level);
        let tip = if hidden {
            t!("models.blur.show")
        } else {
            t!("models.blur.hide")
        };
        let mut layer = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("veil_pill"));
        layer.multiply_opacity(shown);
        let clicked = widgets::glass_icon(
            &mut layer,
            Id::unique("model_sheet_eye"),
            spot,
            true,
            move |painter, rect, ink| eye_glyph(painter, rect, ink, hidden),
        )
        .on_hover_text(tip)
        .clicked();
        if clicked && !self.models.shown.remove(path) {
            self.models.shown.insert(path.to_path_buf());
        }
    }

    /// 예시를 큰 보기로 본다. 창 전체를 어둡게 덮고 그림을 가운데에 크게 놓는다. 지우기는 없다
    fn example_viewer(&mut self, ctx: &egui::Context, file: &ModelFile, screen: Rect, free: bool) {
        let on = self.models.sheet.viewing;
        let p = crate::anim::flag(ctx, Id::unique("model_sheet_view"), on, crate::anim::MOVE);
        let (picture, level, _) = self.sheet_picture(file);
        let Some(path) = picture.filter(|_| p > 0.001) else {
            return;
        };
        let mut leave = false;
        egui::Area::new(Id::unique("model_sheet_viewer"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .constrain(false)
            .show(ctx, |ui| {
                let back = ui.allocate_rect(screen, egui::Sense::click());
                if !on {
                    ui.disable();
                }
                let layer = ui.layer_id();
                let from = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
                ui.painter().rect_filled(
                    screen,
                    0.0,
                    egui::Color32::from_black_alpha((215.0 * p) as u8),
                );
                let area = screen.shrink2(vec2(56.0, 48.0));
                ui.multiply_opacity(p);
                let (fitted, sharp) = self.paint_veiled(ui, area, &path, level, 1.0);
                let picture = fitted.unwrap_or(area);
                // 그림을 눌러도 닫힌다. 나중에 등록한 눈 알약과 X가 위에서 먼저 눌림을 받는다
                let hit = ui.interact(
                    picture,
                    Id::unique("model_sheet_viewer_picture"),
                    egui::Sense::click(),
                );
                if hit.clicked() && free {
                    leave = true;
                }
                if back.clicked()
                    && free
                    && ui.input(|i| {
                        i.pointer.interact_pos().is_none_or(|at| {
                            !picture.contains(at) || !ui.rect_contains_pointer(picture)
                        })
                    })
                {
                    leave = true;
                }
                self.veil_pill(ui, picture, &path, level, sharp);
                let pointed = ui.rect_contains_pointer(picture);
                thumbs::sound_toggle(ui, &mut self.images, &path, picture, pointed);
                // 오른쪽 위의 동그라미 X
                let close = Rect::from_center_size(
                    pos2(screen.right() - 34.0, screen.top() + 34.0),
                    vec2(34.0, 34.0),
                );
                if widgets::glass_icon(
                    ui,
                    Id::unique("model_sheet_viewer_close"),
                    close,
                    true,
                    |painter, rect, ink| {
                        let c = rect.center();
                        let stroke = Stroke::new(1.6, ink);
                        painter.line_segment([c + vec2(-5.0, -5.0), c + vec2(5.0, 5.0)], stroke);
                        painter.line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], stroke);
                    },
                )
                .on_hover_text(t!("common.close"))
                .clicked()
                    && free
                {
                    leave = true;
                }
                crate::look::scale_since(
                    ui,
                    from,
                    screen.center(),
                    crate::sheet_frame::RISE_FROM + (1.0 - crate::sheet_frame::RISE_FROM) * p,
                    egui::Vec2::ZERO,
                );
            });
        if leave {
            self.models.sheet.viewing = false;
        }
    }

    fn sheet_info(&mut self, ui: &mut egui::Ui, rect: Rect, file: &ModelFile) {
        let mut column = ui.new_child(egui::UiBuilder::new().max_rect(rect).id_salt("info"));
        egui::ScrollArea::vertical()
            .id_salt(("model_sheet_info", &file.path))
            .auto_shrink(false)
            .show(&mut column, |ui| {
                let width = ui.available_width() - ui.spacing().scroll.bar_width - 4.0;
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 8.0;
                self.sheet_actions(ui, file);
                self.sheet_facts(ui, file);
                self.sheet_fields(ui, file);
                self.sheet_tabs(ui, file);
            });
    }

    fn sheet_actions(&mut self, ui: &mut egui::Ui, file: &ModelFile) {
        let editable = !self.models.working(&file.path) && !file.info.broken;
        block(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                let why = self.why_not_use(
                    file.kind,
                    file.root_folder,
                    &file.name,
                    &file.info.base_model,
                );
                let label = match file.kind {
                    Kind::Lora => t!("models.menu.add"),
                    Kind::Checkpoint => t!("models.apply"),
                };
                if ui
                    .add_enabled(why.is_none(), egui::Button::new(label))
                    .on_disabled_hover_text(why.unwrap_or_default())
                    .clicked()
                {
                    self.actions
                        .push(ModelAction::Use(file.path.clone()).into());
                }
                // 페이지가 없는 모델에서도 단추를 감추지 않아 뒤의 단추가 옮겨 가지 않는다
                let page = model_info::civitai_page(&file.info);
                let button = ui
                    .add_enabled(page.is_some(), egui::Button::new(t!("models.civitai.page")))
                    .on_hover_text(page.clone().unwrap_or_default());
                if button.clicked()
                    && let Some(url) = page
                {
                    self.actions.push(ModelAction::OpenPage(url).into());
                }
                if ui
                    .add_enabled(
                        editable && self.config.civitai_lookup,
                        egui::Button::new(t!("models.civitai.fetch")),
                    )
                    .on_disabled_hover_text(t!("models.civitai.off"))
                    .clicked()
                {
                    self.actions
                        .push(ModelAction::Civitai(file.path.clone()).into());
                }
            });
            // 태그는 여기서 더하고 지운다. 알약을 누르면 창을 닫고 그 태그로 걸러 본다
            let id = Id::unique("model_sheet_tags");
            let mut tags = model_tab::split_tags(&self.models.sheet.draft.tags);
            let width = ui.available_width();
            ui.add_enabled_ui(editable, |ui| {
                if crate::lora_card::chip_row(
                    ui,
                    id,
                    width,
                    &mut tags,
                    &t!("models.tag.add"),
                    crate::lora_card::ChipRow {
                        add_first: false,
                        tags: true,
                    },
                ) {
                    self.models.sheet.draft.tags = tags.join(", ");
                }
            });
            let clicked: Option<String> = ui.data_mut(|d| d.remove_temp(id.with("clicked")));
            if let Some(tag) = clicked
                && self.screen == Screen::Models
            {
                self.models.tag = Some(tag);
                self.models.selected = None;
            }
        });
    }

    fn sheet_facts(&mut self, ui: &mut egui::Ui, file: &ModelFile) {
        let info = &file.info;
        let place = match file.folder() {
            "" => file.root_folder.to_owned(),
            folder => format!("{}\\{folder}", file.root_folder),
        };
        let name_only = file
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        block(ui, |ui| {
            // 정보 표는 보조 정보라 1pt 작게
            crate::look::smaller_text(ui, 1.0);
            // 이름 열은 가장 긴 이름에 맞춰 값과 가깝게, 두 쌍 사이는 넓게 띄워 한 쌍씩 묶여 보이게 한다
            let names = [
                t!("models.field.version"),
                t!("models.field.base"),
                t!("models.field.creator"),
                t!("models.field.size"),
                t!("models.field.file"),
                t!("models.field.place"),
            ];
            let font = egui::TextStyle::Body.resolve(ui.style());
            let name_width = names
                .iter()
                .map(|n| {
                    ui.painter()
                        .layout_no_wrap(n.clone(), font.clone(), egui::Color32::WHITE)
                        .size()
                        .x
                })
                .fold(0.0, f32::max)
                .ceil();
            let row = ui.spacing().interact_size.y;
            let each = ((ui.available_width() - PAIR_GAP) / 2.0 - name_width - NAME_GAP).max(80.0);
            let pair = |ui: &mut egui::Ui, name: &str, value: &mut dyn FnMut(&mut egui::Ui)| {
                // 이름은 오른쪽 끝을 맞춰 값 바로 앞에 붙는다. 값은 왼쪽 끝을 맞춘다
                ui.allocate_ui_with_layout(
                    vec2(name_width, row),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| {
                        ui.set_width(name_width);
                        ui.add(
                            egui::Label::new(egui::RichText::new(name).weak()).selectable(false),
                        );
                    },
                );
                ui.add_space(NAME_GAP);
                ui.allocate_ui_with_layout(
                    vec2(each, row),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(each);
                        value(ui);
                    },
                );
            };
            let text = |value: String| {
                move |ui: &mut egui::Ui| {
                    ui.add(
                        egui::Label::new(value.as_str())
                            .truncate()
                            .selectable(false),
                    );
                }
            };
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                pair(ui, &names[0], &mut text(info.version_name.clone()));
                ui.add_space(PAIR_GAP);
                pair(ui, &names[1], &mut text(info.base_model.clone()));
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                pair(ui, &names[2], &mut text(info.creator.clone()));
                ui.add_space(PAIR_GAP);
                pair(ui, &names[3], &mut text(gigabytes(file.size)));
            });
            let mut reveal = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                pair(ui, &names[4], &mut text(name_only.clone()));
                ui.add_space(PAIR_GAP);
                pair(ui, &names[5], &mut |ui: &mut egui::Ui| {
                    reveal = ui
                        .link(&place)
                        .on_hover_text(t!("models.folder.open"))
                        .clicked();
                });
            });
            if reveal {
                self.actions.push(Action::Reveal(file.path.clone()));
            }
        });
    }

    /// 트리거·강도·메모. 고친 값은 칸을 벗어나면 저장된다
    fn sheet_fields(&mut self, ui: &mut egui::Ui, file: &ModelFile) {
        let editable = !self.models.working(&file.path) && !file.info.broken;
        // CLIP skip을 받는 프리셋(SDXL 계열)의 체크포인트에만 칸을 둔다
        let clip = file.kind == Kind::Checkpoint
            && self.profiles.iter().any(|p| {
                p.bindings.contains_key("clip_skip")
                    && atelier_core::model_files::folders_for(&p.models.node)
                        .contains(&file.root_folder)
                    && p.accepts_model(&file.name, &file.info.base_model)
            });
        let draft = &mut self.models.sheet.draft;
        let (samplers, schedulers) = (&self.lists.samplers, &self.lists.schedulers);
        block(ui, |ui| {
            if !editable {
                ui.disable();
            }
            widgets::form(ui, "model_sheet_fields", |ui| {
                if file.kind == Kind::Lora {
                    lora_fields(ui, draft);
                } else {
                    checkpoint_fields(ui, draft, samplers, schedulers, clip);
                }
                // 체크포인트에는 메모 칸이 없다
                if file.kind == Kind::Lora {
                    widgets::field(ui, &t!("models.field.memo"), |ui, width| {
                        ui.add(
                            crate::look::multiline(&mut draft.notes)
                                .desired_rows(2)
                                .desired_width(width),
                        );
                    });
                }
            });
        });
    }

    /// 설명·업데이트·레시피. 해당하는 것이 없는 칸은 만들지 않는다
    fn sheet_tabs(&mut self, ui: &mut egui::Ui, file: &ModelFile) {
        let checked = file
            .info
            .civitai_model_id
            .is_some_and(|id| self.models.updates.models.contains_key(&id));
        let recipes = self
            .models
            .recipes
            .iter()
            .filter(|e| e.recipe.uses(file.kind, &file.name))
            .count();
        if !checked && recipes == 0 {
            self.sheet_texts(ui);
            return;
        }
        let mut items = vec![(0u8, t!("models.sheet.tab_description"))];
        if checked {
            let all = self.config.version_families == atelier_core::config::VersionFamilies::All;
            let count = atelier_core::model_updates::listed(
                &self.models.updates,
                file,
                all,
                self.config.hide_gated_versions,
            )
            .len();
            items.push((1, t!("models.version.count", count = count)));
        }
        if recipes > 0 {
            items.push((2, t!("recipes.kind", count = recipes)));
        }
        let id = ui.make_persistent_id("model_sheet_tab");
        let mut tab: u8 = ui.data(|d| d.get_temp(id)).unwrap_or(0);
        // 다른 모델로 넘겨 그 칸이 없으면 설명을 보인다
        if !items.iter().any(|(value, _)| *value == tab) {
            tab = 0;
        }
        let picked = ui
            .horizontal(|ui| crate::anim::choice(ui, "model_sheet_tabs", &mut tab, &items))
            .inner;
        if picked {
            ui.data_mut(|d| d.insert_temp(id, tab));
            crate::anim::restart_appear(ui.ctx(), id.with("at"));
        }
        // 고른 칸의 내용이 옆에서 들어온다
        let p = crate::anim::appear(ui.ctx(), id.with("at"), crate::anim::MOVE);
        let area = ui.available_rect_before_wrap();
        let toward = if tab == 0 { -1.0 } else { 1.0 };
        let shift = vec2((1.0 - p) * toward * 40.0, 0.0);
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area.translate(shift))
                .id_salt("tab"),
        );
        // 창이 닫히는 동안의 투명도에 곱한다. 덮어쓰면 글자만 남았다가 마지막에 끊긴다
        child.multiply_opacity(p);
        match tab {
            0 => self.sheet_texts(&mut child),
            1 => block(&mut child, |ui| self.sheet_versions(ui, file)),
            _ => block(&mut child, |ui| self.sheet_recipes(ui, file)),
        }
        let used = child.min_rect().height();
        ui.allocate_space(vec2(area.width(), used));
    }

    fn sheet_texts(&mut self, ui: &mut egui::Ui) {
        let sheet = &self.models.sheet;
        if sheet.about.is_empty() && sheet.description.is_empty() {
            return;
        }
        block(ui, |ui| {
            for (title, text) in [
                (t!("models.sheet.about"), &sheet.about),
                (t!("models.sheet.description"), &sheet.description),
            ] {
                if !text.is_empty() {
                    ui.label(egui::RichText::new(title).strong());
                    ui.add(egui::Label::new(text.as_str()).wrap().selectable(false));
                }
            }
        });
    }
}

/// 창 안의 불투명한 묶음
fn block(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(crate::look::palette(ui).card)
        .corner_radius(crate::look::group_radius())
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

fn lora_fields(ui: &mut egui::Ui, draft: &mut InfoDraft) {
    widgets::field(ui, &t!("models.field.trigger"), |ui, width| {
        let mut items = model_tab::trigger_lines(&draft.trigger);
        if crate::lora_card::chip_row(
            ui,
            Id::unique("model_sheet_trigger"),
            width,
            &mut items,
            &t!("models.edit.trigger.add"),
            crate::lora_card::ChipRow {
                add_first: false,
                tags: false,
            },
        ) {
            draft.trigger = items.join("\n");
        }
    });
    // 숫자를 바꾸면 그 항목이 켜지고, 끄면 흐려진다
    widgets::field(ui, &t!("models.field.strength"), |ui, _| {
        ui.horizontal(|ui| {
            crate::anim::checkbox(ui, &mut draft.use_strength, "");
            ui.scope(|ui| {
                if !draft.use_strength {
                    ui.multiply_opacity(0.5);
                }
                let value = widgets::number(ui, 80.0, strength(&mut draft.strength));
                if value.changed() {
                    draft.use_strength = true;
                }
            });
        });
    });
    // 범위를 적으면 편집에서 이 범위를 벗어난 강도가 붉게 보인다
    widgets::field(ui, &t!("models.field.strength_range"), |ui, _| {
        ui.horizontal(|ui| {
            crate::anim::checkbox(ui, &mut draft.use_range, "");
            ui.scope(|ui| {
                if !draft.use_range {
                    ui.multiply_opacity(0.5);
                }
                let low = widgets::number(ui, 80.0, strength(&mut draft.strength_min));
                ui.label("-");
                let high = widgets::number(ui, 80.0, strength(&mut draft.strength_max));
                if low.changed() || high.changed() {
                    draft.use_range = true;
                }
            });
        });
    });
}

/// ComfyUI 없이도 고를 수 있게 하는 흔한 샘플러·스케줄러 이름(KSampler 기본 목록)
const COMMON_SAMPLERS: &[&str] = &[
    "euler",
    "euler_ancestral",
    "heun",
    "dpm_2",
    "dpm_2_ancestral",
    "lms",
    "dpmpp_2s_ancestral",
    "dpmpp_sde",
    "dpmpp_2m",
    "dpmpp_2m_sde",
    "dpmpp_3m_sde",
    "ddim",
    "uni_pc",
    "lcm",
];
const COMMON_SCHEDULERS: &[&str] = &[
    "simple",
    "normal",
    "karras",
    "exponential",
    "sgm_uniform",
    "ddim_uniform",
    "beta",
    "linear_quadratic",
    "kl_optimal",
];

/// 체크포인트의 권장 스텝·CFG(한 줄씩, 권장값과 범위)와 추천 샘플러·스케줄러(한 줄씩, 여러 개).
/// 직접 적지 않은 값은 예시 그림에서 추론한 값, 추론하지 못했으면 계열 기본값이 들어 있고,
/// 스텝·CFG는 줄 끝의 되돌리기로 그 값에 돌아간다. 편집에서 벗어난 값은 붉게 보인다.
fn checkpoint_fields(
    ui: &mut egui::Ui,
    draft: &mut InfoDraft,
    samplers: &[String],
    schedulers: &[String],
    clip: bool,
) {
    fn number<'a>(
        value: &'a mut f64,
        range: std::ops::RangeInclusive<f64>,
        speed: f64,
        decimals: usize,
    ) -> egui::DragValue<'a> {
        egui::DragValue::new(value)
            .range(range)
            .speed(speed)
            .fixed_decimals(decimals)
    }
    let guess = draft.defaults.clone();
    let tip = t!("models.field.guess_reset");
    let zero = |v: Option<f64>| v.unwrap_or(0.0);
    // 스텝, CFG 각각 한 줄: 권장값 + 「범위 최소 - 최대」. 범위의 두 칸은 붙여서 한 묶음으로 보인다
    let mut steps_reset = false;
    let mut cfg_reset = false;
    let steps_same = draft.steps == zero(guess.steps)
        && draft.steps_min == zero(guess.steps_min)
        && draft.steps_max == zero(guess.steps_max);
    let cfg_same = draft.cfg == zero(guess.cfg)
        && draft.cfg_min == zero(guess.cfg_min)
        && draft.cfg_max == zero(guess.cfg_max);
    let range_label = t!("models.field.range");
    // 숫자 한 칸의 너비. 오른쪽 끝(되돌리기 아이콘)이 다른 줄과 같은 자리에 오도록 남는 너비를 셋에 똑같이 나눈다.
    // 간격: 권장값-「범위」 사이는 기본, 범위 묶음 안의 셋은 4px씩
    let column = |ui: &egui::Ui, width: f32| {
        let font = egui::TextStyle::Body.resolve(ui.style());
        let measure = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE)
                .size()
                .x
        };
        let gap = ui.spacing().item_spacing.x;
        ((width - measure(&range_label) - measure("-") - gap - 4.0 * 3.0) / 3.0).max(36.0)
    };
    let triple = |ui: &mut egui::Ui,
                  width: f32,
                  value: &mut f64,
                  min: &mut f64,
                  max: &mut f64,
                  range: std::ops::RangeInclusive<f64>,
                  speed: f64,
                  decimals: usize| {
        let gap = ui.spacing().item_spacing.x;
        let each = column(ui, width);
        widgets::number(ui, each, number(value, range.clone(), speed, decimals));
        ui.label(egui::RichText::new(range_label.as_str()).weak());
        ui.spacing_mut().item_spacing.x = 4.0;
        widgets::number(ui, each, number(min, range.clone(), speed, decimals));
        ui.label("-");
        widgets::number(ui, each, number(max, range, speed, decimals));
        ui.spacing_mut().item_spacing.x = gap;
    };
    let side = ui.spacing().interact_size.y;
    widgets::field(ui, &t!("models.field.steps"), |ui, width| {
        ui.horizontal(|ui| {
            let inner = width - side - ui.spacing().item_spacing.x;
            triple(
                ui,
                inner,
                &mut draft.steps,
                &mut draft.steps_min,
                &mut draft.steps_max,
                0.0..=150.0,
                1.0,
                0,
            );
            steps_reset = widgets::reset_icon(ui, &tip, !steps_same);
        });
    });
    widgets::field(ui, &t!("models.field.cfg"), |ui, width| {
        ui.horizontal(|ui| {
            let inner = width - side - ui.spacing().item_spacing.x;
            triple(
                ui,
                inner,
                &mut draft.cfg,
                &mut draft.cfg_min,
                &mut draft.cfg_max,
                0.0..=30.0,
                0.1,
                2,
            );
            cfg_reset = widgets::reset_icon(ui, &tip, !cfg_same);
        });
    });
    if steps_reset {
        draft.steps = zero(guess.steps);
        draft.steps_min = zero(guess.steps_min);
        draft.steps_max = zero(guess.steps_max);
    }
    if cfg_reset {
        draft.cfg = zero(guess.cfg);
        draft.cfg_min = zero(guess.cfg_min);
        draft.cfg_max = zero(guess.cfg_max);
    }
    if clip {
        let default = atelier_core::model_info::CLIP_SKIP_DEFAULT;
        widgets::field(ui, &t!("editor.clip_skip"), |ui, width| {
            ui.horizontal(|ui| {
                let gap = ui.spacing().item_spacing.x;
                // 값 칸은 스텝·CFG의 첫 칸과 같고, 되돌리기는 같은 x에 둔다
                let inner = width - side - gap;
                let each = column(ui, inner);
                widgets::number(ui, each, number(&mut draft.clip_skip, -12.0..=-1.0, 0.1, 0));
                ui.add_space((inner - each - gap).max(0.0));
                if widgets::reset_icon(ui, &tip, draft.clip_skip != default) {
                    draft.clip_skip = default;
                }
            });
        });
    }
    // 샘플러 · 스케줄러: 여러 개를 골라 두면 편집 목록의 위에 모인다
    for (label, id, chosen, list, fallback) in [
        (
            t!("models.field.sampler"),
            "model_sheet_sampler",
            &mut draft.samplers,
            samplers,
            COMMON_SAMPLERS,
        ),
        (
            t!("models.field.scheduler"),
            "model_sheet_scheduler",
            &mut draft.schedulers,
            schedulers,
            COMMON_SCHEDULERS,
        ),
    ] {
        // ComfyUI에서 목록을 못 받았으면 흔히 쓰는 이름으로 고르게 한다
        let owned: Vec<String>;
        let list = if list.is_empty() {
            owned = fallback.iter().map(|s| (*s).to_owned()).collect();
            owned.as_slice()
        } else {
            list
        };
        widgets::field(ui, &label, |ui, width| {
            crate::lora_card::picked_row(ui, id, width, chosen, list);
        });
    }
}

fn strength(value: &mut f64) -> egui::DragValue<'_> {
    egui::DragValue::new(value)
        .range(-10.0..=10.0)
        .speed(0.05)
        .max_decimals(2)
}

/// 예시의 설정값을 한 줄로: 해상도 · 스텝 · CFG · 샘플러 · 스케줄러 · 시드 · CLIP skip
fn settings_line(recipe: &atelier_core::embedded::Recipe) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let (Some(width), Some(height)) = (recipe.width, recipe.height) {
        parts.push(format!("{width}×{height}"));
    }
    if let Some(steps) = recipe.steps {
        parts.push(format!("{} {steps}", t!("editor.steps")));
    }
    if let Some(cfg) = recipe.cfg {
        parts.push(format!("{} {cfg}", t!("models.example.cfg")));
    }
    parts.extend(recipe.sampler.clone());
    parts.extend(recipe.scheduler.clone());
    if let Some(seed) = recipe.seed {
        parts.push(format!("{} {seed}", t!("editor.seed")));
    }
    if let Some(skip) = recipe.clip_skip {
        parts.push(format!("{} {skip}", t!("editor.clip_skip")));
    }
    parts.join(" · ")
}

/// 편집으로 보내기 아이콘: 연필
fn send_glyph(painter: &egui::Painter, rect: Rect, ink: egui::Color32) {
    let c = rect.center();
    let stroke = Stroke::new(1.5, ink);
    let at = |x: f32, y: f32| c + vec2(x, y);
    painter.add(egui::Shape::closed_line(
        vec![
            at(4.5, -7.0),
            at(7.0, -4.5),
            at(-3.0, 5.5),
            at(-7.0, 7.0),
            at(-5.5, 3.0),
        ],
        stroke,
    ));
    painter.line_segment([at(2.0, -4.5), at(4.5, -2.0)], stroke);
}

/// 프롬프트 복사 아이콘: 겹친 두 장
fn copy_glyph(painter: &egui::Painter, rect: Rect, ink: egui::Color32) {
    let c = rect.center();
    let stroke = Stroke::new(1.5, ink);
    painter.rect_stroke(
        Rect::from_center_size(c + vec2(-2.0, 2.0), vec2(10.0, 11.0)),
        2.0,
        stroke,
        egui::StrokeKind::Inside,
    );
    painter.add(egui::Shape::line(
        vec![
            c + vec2(-3.0, -4.0),
            c + vec2(-3.0, -8.0),
            c + vec2(6.0, -8.0),
            c + vec2(6.0, 1.0),
            c + vec2(3.0, 1.0),
        ],
        stroke,
    ));
}

/// 눈 아이콘. `hidden`이면 보기 전이라 빗금이 없고, 풀린 뒤에는 빗금이 그어진다
pub(crate) fn eye_glyph(painter: &egui::Painter, rect: Rect, ink: egui::Color32, hidden: bool) {
    let c = rect.center();
    // 작은 알약에서는 함께 줄어든다
    let k = (rect.height() / ICON).min(1.0);
    let stroke = Stroke::new(1.5 * k.max(0.7), ink);
    let curve = |sign: f32| -> Vec<egui::Pos2> {
        (0..=16)
            .map(|i| {
                let t = i as f32 / 8.0 - 1.0;
                c + vec2(t * 9.0, sign * (1.0 - t * t) * 5.5) * k
            })
            .collect()
    };
    painter.add(egui::Shape::line(curve(-1.0), stroke));
    painter.add(egui::Shape::line(curve(1.0), stroke));
    painter.circle_stroke(c, 2.4 * k, stroke);
    if !hidden {
        painter.line_segment([c + vec2(-8.0, 8.0) * k, c + vec2(8.0, -8.0) * k], stroke);
    }
}

/// 동그란 ‹ › 단추. 꺾쇠는 글자가 아니라 도형이라 원의 정중앙에 놓인다
fn step_button(ui: &mut egui::Ui, left: bool) -> egui::Response {
    let side = ui.spacing().interact_size.y;
    let response = ui.add(
        egui::Button::new("")
            .min_size(vec2(side, side))
            .corner_radius(side / 2.0),
    );
    let color = ui.style().interact(&response).fg_stroke.color;
    let rotation = if left { std::f32::consts::PI } else { 0.0 };
    ui.painter().add(egui::containers::menu::chevron_shape(
        Rect::from_center_size(response.rect.center(), vec2(side * 0.62, side * 0.62)),
        rotation,
        color,
    ));
    response
}

/// 압정. `on`은 채워진 정도(0~1)
fn pin(painter: &egui::Painter, rect: Rect, ink: egui::Color32, on: f32) {
    let side = rect.width();
    let center = rect.center();
    // 45도 기운 압정: 머리, 몸, 받침, 바늘. 좌표는 압정 축 기준(가로, 아래)
    let along = vec2(-0.707, 0.707);
    let across = vec2(0.707, 0.707);
    let at = |x: f32, y: f32| center + (across * x + along * y) * side;
    let line = Stroke::new((side * 0.05).max(1.0), ink);
    for part in [
        [(-0.18, -0.30), (0.18, -0.30), (0.18, -0.22), (-0.18, -0.22)],
        [(-0.10, -0.22), (0.10, -0.22), (0.12, 0.02), (-0.12, 0.02)],
        [(-0.22, 0.02), (0.22, 0.02), (0.22, 0.11), (-0.22, 0.11)],
    ] {
        painter.add(egui::Shape::convex_polygon(
            part.iter().map(|(x, y)| at(*x, *y)).collect(),
            ink.gamma_multiply(on),
            line,
        ));
    }
    painter.line_segment([at(0.0, 0.11), at(0.0, 0.34)], line);
}
