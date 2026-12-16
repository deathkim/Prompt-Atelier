//! 작업 화면: 왼쪽 버전과 결과 그림, 가운데 프롬프트, 오른쪽 생성 설정.

use crate::app::{Action, App, Leave, Modal};
use crate::images::{LARGE, THUMB};
use crate::lora_card;
use crate::model_library::{self, LoraPick, MenuTop};
use crate::model_tab::ModelAction;
use crate::splitter;
use crate::thumbs::Previews;
use crate::widgets;
use atelier_core::analysis::style_suggestions;
use atelier_core::config::ResultStrip;
use atelier_core::history;
use atelier_core::model::*;
use atelier_core::model_files;
use atelier_core::model_info::Kind;
use atelier_core::resolution::{ASPECT_KEY, MP_KEY};
use atelier_core::results::{result_path, upscale_of};
use atelier_core::t;
use eframe::egui;

/// (파일, 설명, 전체 가운데 몇 번째)
pub type ViewedImage = (std::path::PathBuf, String, Option<(usize, usize)>);

const LORA_NODE: &str = "LoraLoader";

/// 스타일 프리셋을 불러온 기록. 「해제」로 불러오기 전 글로 되돌린다.
pub struct AppliedStyle {
    pub id: String,
    pub name: String,
    /// 불러오기 직전의 블록
    pub before: Blocks,
    /// 프리셋이 담은 글(스타일/매체, 조명/색감). 고쳤는지 견주는 데 쓴다
    pub texts: std::collections::BTreeMap<String, String>,
}

/// 스타일 묶음의 머리줄에서 한 동작
pub enum StyleAction {
    Apply(Box<atelier_core::styles::Entry>),
    Unset,
    /// 고친 두 칸을 프리셋의 글로 되돌린다
    Reset,
}

pub struct EditorState {
    pub work: Work,
    pub version_id: String,
    /// 다음에 그릴 때 테이크 열을 고른 줄까지 옮긴다
    reveal_take: bool,
    /// 화면에서 고치는 중인 사본. '저장'이나 '생성'을 눌러야 작품에 반영한다.
    pub draft: Version,
    pub result_id: Option<String>,
    pub name: String,
    pub work_memo: String,
    pub result_memo: String,
    pub lora_search: String,
    pub model_search: String,
    /// 지금 쓰는 스타일 프리셋(불러왔을 때만)
    pub applied_style: Option<AppliedStyle>,
    /// 지금 쓰는 레시피(불러왔을 때만)
    pub applied_recipe: Option<crate::recipes_ui::Applied>,
    pub resolution: crate::resolution_ui::State,
    /// 시드가 '무작위'일 때 다음 생성에 쓸 시드. 작품에는 저장하지 않는다
    next_seed: u64,
    /// 지난 화면에서 잰, 이미지 아래(손잡이 포함)의 높이
    below_image: f32,
    /// 「취소」로 버린 편집. Ctrl+Z로 한 번 되살린다
    discarded: Option<Discarded>,
}

/// 버릴 때의 저장본(그 뒤로 저장본이 바뀌면 되살리지 않는다)과 버린 편집
struct Discarded {
    version: String,
    stored: serde_json::Value,
    draft: Version,
}

/// 그림에 영향을 주는 내용만 비교한다.
/// 그림을 정하는 내용. 시드는 따로 비교하므로 시드·시드 방식·장수는 뺀다
fn image_content(version: &Version) -> serde_json::Value {
    let mut copy = version.clone();
    if let Some(settings) = copy.settings.as_mut() {
        settings.seed = 0;
        settings.seed_mode = SeedMode::Fixed;
        settings.batch_count = 1;
    }
    content(&copy)
}

fn content(version: &Version) -> serde_json::Value {
    serde_json::json!({
        "blocks": version.blocks, "order": version.render_order, "override": version.own_override(),
        "negative": version.negative, "settings": version.settings, "target": version.target,
    })
}

/// 이름 칸에 넣을 글. 아직 이름을 짓지 않은 작품은 비워 두고 흐린 안내만 보인다
fn typed_name(name: &str) -> String {
    if name == t!("work.blank_name") {
        String::new()
    } else {
        name.to_owned()
    }
}

/// 새 무작위 시드. 만들지 못하면 지금 값을 그대로 쓴다.
fn new_seed(current: u64) -> u64 {
    atelier_core::util::random_seed().unwrap_or(current)
}

pub fn copy_content(from: &Version, to: &mut Version) {
    to.blocks = from.blocks.clone();
    to.render_order = from.render_order.clone();
    to.positive_override = from.positive_override.clone();
    to.negative = from.negative.clone();
    to.settings = from.settings.clone();
    to.target = from.target.clone();
}

/// 프롬프트 판의 안쪽 여백
const PROMPT_MARGIN: f32 = 18.0;
/// 두 판의 단추와 글이 잘리지 않는 가장 좁은 너비(판의 여백 포함)
const VIEWER_LEAST: f32 = 280.0;
const PROMPT_LEAST: f32 = 330.0;
const GAP: f32 = crate::look::GAP as f32;
/// 화면 왼쪽·오른쪽·아래 바깥 여백
const EDGE: i8 = crate::look::EDGE;
const EDGE_F: f32 = EDGE as f32;
/// 그림 아래 동작 알약의 높이
const ACTIONS: f32 = 40.0;
/// 결과 줄이 없을 때 그림을 넘기는 줄
const PAGER: f32 = 24.0;
/// 그림 칸이 이보다 낮으면 그림 아래 정보를 줄여 그림에 자리를 준다
const TIGHT_BELOW: f32 = 600.0;
/// 결과 줄의 작은 그림 높이(좁을 때, 보통)와 선택 테두리 몫의 둘레
const SHOT_TIGHT: f32 = 46.0;
const SHOT: f32 = 58.0;
const SHOT_ROOM: i8 = 7;
/// 그림 아래 별점·정보와 메모의 높이를 재기 전의 어림값
const BELOW_GUESS: f32 = 82.0;
const NARROW_TAKES: f32 = 54.0;

/// 모델 칸의 처음 너비, 한 줄 카드일 때의 너비, 한 줄 카드로 붙는 경계
const SETTINGS_FIRST: f32 = 310.0;
const SETTINGS_LEAST: f32 = 270.0;
const SETTINGS_ONE_LINE: f32 = 296.0;
/// 모델 칸이 이보다 좁으면 LoRA 카드의 트리거 알약 줄을 접는다(가운데 자석 자리와 그 끌림 범위)
const SETTINGS_CHIPS: f32 = SETTINGS_ONE_LINE + 20.0;
const SETTINGS_SHOWN: &str = "settings_shown";
/// 설정 열 바닥의 생성 단추 줄 높이
const GENERATE_ROW: f32 = 52.0;
/// 카드가 자리를 옮기는 데 걸리는 시간(초)
const LORA_GLIDE: f64 = 0.24;

fn ease_out(t: f32) -> f32 {
    egui::emath::easing::cubic_out(t)
}

const LONGEST_LORA: &str = "longest_lora";

impl EditorState {
    pub fn new(work: Work, version_id: Option<String>) -> EditorState {
        let version_id = version_id
            .filter(|id| work.version(id).is_some())
            .unwrap_or_else(|| work.current_version_id.clone());
        let draft = work
            .version(&version_id)
            .expect("현재 버전은 항상 있다")
            .clone();
        let result_id = draft.results.last().map(|r| r.id.clone());
        let mut state = EditorState {
            name: typed_name(&work.name),
            work_memo: work.memo.clone(),
            result_memo: String::new(),
            lora_search: String::new(),
            model_search: String::new(),
            applied_style: None,
            applied_recipe: None,
            resolution: Default::default(),
            below_image: 0.0,
            discarded: None,
            next_seed: new_seed(0),
            work,
            version_id,
            reveal_take: false,
            draft,
            result_id,
        };
        state.sync_texts();
        state
    }

    /// 무작위면 화면에 보인 시드를 내주고, 다음 생성에 쓸 새 시드를 준비한다.
    pub fn take_random_seed(&mut self) -> Option<u64> {
        let random = self
            .draft
            .settings
            .as_ref()
            .is_some_and(|s| s.seed_mode == SeedMode::Random);
        random.then(|| {
            let next = new_seed(self.next_seed);
            std::mem::replace(&mut self.next_seed, next)
        })
    }

    pub fn stored(&self) -> &Version {
        self.work
            .version(&self.version_id)
            .expect("고른 버전은 작품에 있다")
    }

    pub fn dirty(&self) -> bool {
        content(self.stored()) != content(&self.draft)
    }

    fn discard_edits(&mut self) {
        let stored = self.stored().clone();
        if self.dirty() {
            self.discarded = Some(Discarded {
                version: self.version_id.clone(),
                stored: content(&stored),
                draft: self.draft.clone(),
            });
        }
        self.draft = stored;
    }

    /// 버린 뒤로 같은 테이크에서 아무것도 고치지 않았으면 되살린다
    fn restore_edits(&mut self) {
        let fits = self.discarded.as_ref().is_some_and(|d| {
            d.version == self.version_id && !self.dirty() && d.stored == content(self.stored())
        });
        if fits && let Some(discarded) = self.discarded.take() {
            self.draft = discarded.draft;
        }
    }

    /// 가장 최근 결과를 만들 때 실제로 쓴 시드.
    pub fn last_used_seed(&self) -> Option<u64> {
        self.stored()
            .results
            .iter()
            .rev()
            .find_map(|r| r.snapshot.as_ref().map(|s| s.seed))
    }

    /// 작품 전체의 결과를 테이크 번호 순으로. (테이크 번호표, 결과)
    pub fn all_results(&self) -> Vec<(&str, &ResultItem)> {
        let mut versions: Vec<&Version> = self.work.versions.iter().collect();
        versions.sort_by_key(|v| history::number_of(&v.id));
        versions
            .into_iter()
            .flat_map(|v| v.results.iter().map(move |r| (v.id.as_str(), r)))
            .collect()
    }

    pub fn result(&self) -> Option<&ResultItem> {
        self.result_id
            .as_deref()
            .and_then(|id| self.stored().results.iter().find(|r| r.id == id))
    }

    pub fn sync_texts(&mut self) {
        self.resolution = Default::default();
        self.result_memo = self.result().map(|r| r.memo.clone()).unwrap_or_default();
    }

    /// 스타일 프리셋을 불러온다. 「해제」로 되돌릴 수 있게 불러오기 직전의 블록을 남긴다.
    pub fn apply_style(&mut self, entry: &atelier_core::styles::Entry) {
        self.draft.switch_to_blocks();
        let before = self.draft.blocks.clone();
        entry.style.apply(&mut self.draft.blocks);
        self.applied_style = Some(AppliedStyle {
            id: entry.style.id.clone(),
            name: entry.style.name.clone(),
            before,
            texts: entry
                .style
                .blocks
                .iter()
                .map(|(k, v)| (k.clone(), v.text.clone()))
                .collect(),
        });
    }

    /// 불러온 프리셋의 글로 두 칸을 되돌린다(고친 것을 버린다).
    pub fn reset_style(&mut self) {
        let Some(applied) = self.applied_style.as_ref() else {
            return;
        };
        for (name, text) in &applied.texts {
            if let Some(block) = self.draft.blocks.get_mut(name) {
                block.edited = Some(text.clone());
            }
        }
    }

    /// 프리셋을 고쳤는가.
    pub fn style_edited(&self) -> bool {
        self.applied_style.as_ref().is_some_and(|a| {
            a.texts
                .iter()
                .any(|(k, v)| self.draft.blocks.get(k).is_some_and(|b| b.text() != v))
        })
    }

    /// 불러온 스타일 프리셋을 해제하고 불러오기 전의 글로 되돌린다.
    pub fn unset_style(&mut self) {
        let Some(applied) = self.applied_style.take() else {
            return;
        };
        for name in [STYLE_BLOCK, LIGHTING_BLOCK] {
            if let (Some(old), Some(block)) =
                (applied.before.get(name), self.draft.blocks.get_mut(name))
            {
                *block = old.clone();
            }
        }
    }

    pub fn select_version(&mut self, id: &str) {
        self.discarded = None;
        self.applied_style = None;
        self.applied_recipe = None;
        if self.work.version(id).is_some() {
            self.version_id = id.to_owned();
            self.draft = self.stored().clone();
            self.result_id = self.draft.results.last().map(|r| r.id.clone());
            self.sync_texts();
        }
    }

    /// 대표 이미지가 있는 테이크로 옮겨 그 그림을 고른다.
    pub fn show_cover(&mut self) {
        let Some(cover) = self.work.cover().map(|c| c.id.clone()) else {
            return;
        };
        let take = self
            .work
            .versions
            .iter()
            .find(|v| v.results.iter().any(|r| r.id == cover))
            .map(|v| v.id.clone());
        if let Some(take) = take {
            self.show_take(&take, Some(cover));
        }
    }

    /// 테이크와 그 안의 그림을 고른다. 그림을 주지 않으면 그 테이크의 가장 새 것이다.
    /// 테이크 열도 그 줄이 보이게 옮긴다
    pub fn show_take(&mut self, take: &str, result: Option<String>) {
        self.select_version(take);
        if result.is_some() {
            self.result_id = result;
            self.sync_texts();
        }
        self.reveal_take = true;
    }

    /// 파일에서 다시 읽은 작품으로 바꾼다. 저장하지 않은 글은 지키고, 새 결과가 오면 보여 준다.
    pub fn replace_work(&mut self, work: Work, show_newest: bool) {
        let keep = self.dirty().then(|| self.draft.clone());
        let typed = |buffer: &String, stored: &str| (buffer != stored).then(|| buffer.clone());
        let name = typed(&self.name, &self.work.name);
        let work_memo = typed(&self.work_memo, &self.work.memo);
        let result_memo = self
            .result()
            .and_then(|r| typed(&self.result_memo, &r.memo));
        let (old_version, old_result) = (self.version_id.clone(), self.result_id.clone());
        if work.version(&self.version_id).is_none() {
            self.version_id = work.current_version_id.clone();
        }
        self.work = work;
        self.draft = self.stored().clone();
        if let Some(edited) = keep {
            copy_content(&edited, &mut self.draft);
        }
        let present = self
            .result_id
            .as_ref()
            .is_some_and(|id| self.stored().results.iter().any(|r| r.id == *id));
        if show_newest || !present {
            self.result_id = self.stored().results.last().map(|r| r.id.clone());
        }
        self.name = name.unwrap_or_else(|| typed_name(&self.work.name));
        self.work_memo = work_memo.unwrap_or_else(|| self.work.memo.clone());
        self.sync_texts();
        if self.version_id == old_version
            && self.result_id == old_result
            && let Some(text) = result_memo
        {
            self.result_memo = text;
        }
    }
}

/// (블록, 화면 이름의 번역 키)
const BLOCK_LABELS: [(&str, &str); 5] = [
    ("subject", "block.subject"),
    ("style", "block.style"),
    ("composition", "block.composition"),
    ("lighting", "block.lighting"),
    ("background", "block.background"),
];

/// `from` 자리의 항목을 `slot`번째 틈(앞에서부터 0, 마지막 뒤가 길이)으로 옮긴다.
fn move_to_slot<T>(list: &mut Vec<T>, from: usize, slot: usize) {
    if from >= list.len() || slot == from || slot == from + 1 {
        return;
    }
    let item = list.remove(from);
    list.insert(if slot > from { slot - 1 } else { slot }, item);
}

fn block_label(name: &str) -> String {
    BLOCK_LABELS
        .iter()
        .find(|(key, _)| *key == name)
        .map_or_else(|| name.to_owned(), |(_, label)| t!(label))
}

fn strip_shown(choice: ResultStrip, count: usize) -> bool {
    match choice {
        ResultStrip::TwoOrMore => count >= 2,
        ResultStrip::Always => count >= 1,
        ResultStrip::Hidden => false,
    }
}

/// 분석으로 만든 작품의 원본. 파일이 옮겨졌거나 지워졌으면 보관한 썸네일.
fn source_image(work: &Work, thumbs: Option<&std::path::Path>) -> Option<std::path::PathBuf> {
    let reference = work.references.first()?;
    // 작품 폴더에 둔 원본은 프로그램 폴더를 옮겨도 찾는다
    let kept = || {
        reference
            .extra
            .get(atelier_core::analysis::STORED_KEY)
            .and_then(|v| v.as_str())
            .zip(thumbs.and_then(std::path::Path::parent))
            .map(|(name, folder)| folder.join(name))
            .filter(|p| p.is_file())
    };
    Some(std::path::PathBuf::from(&reference.path))
        .filter(|p| p.is_file())
        .or_else(kept)
        .or_else(|| {
            reference
                .thumbnail
                .as_ref()
                .and_then(|n| thumbs.map(|d| d.join(n)))
        })
}

impl App {
    /// 분석할 그림: 고른 결과(파일이 있어야 한다), 결과가 없으면 예전 분석 원본.
    pub fn analysis_source(&self, state: &EditorState) -> Option<std::path::PathBuf> {
        let path = match state.result() {
            Some(result) => (result.status == Status::Linked)
                .then(|| result_path(&self.config.output_root, result))?,
            None => source_image(&state.work, None)?,
        };
        path.is_file().then_some(path)
    }

    /// 이미지 창에 보일 것: 고른 결과, 없으면 분석 원본. (경로, 설명, 몇 장 중 몇째)
    pub fn viewed_image(&self) -> Option<ViewedImage> {
        let state = self.editor.as_ref()?;
        let thumbs = self.library.thumb_dir(&state.work.id).ok();
        // 큰 보기는 이 테이크만이 아니라 작품 전체의 이미지를 넘겨 본다
        let all = state.all_results();
        let current = self.viewer.cursor.as_deref().or(state.result_id.as_deref());
        match all.iter().find(|(_, r)| Some(r.id.as_str()) == current) {
            Some((version_id, result)) => {
                let path = match result.status {
                    Status::Linked => result_path(&self.config.output_root, result),
                    _ => thumbs?.join(result.thumbnail.as_ref()?),
                };
                let at = all
                    .iter()
                    .position(|(_, r)| r.id == result.id)
                    .unwrap_or_default()
                    + 1;
                let version = history::number_of(version_id).unwrap_or_default();
                let caption = t!(
                    "viewer.caption",
                    version = version,
                    image = history::result_number(&result.id),
                    size = format!("{}x{}", result.width, result.height)
                );
                Some((path, caption, (all.len() > 1).then_some((at, all.len()))))
            }
            None if self.config.show_source => Some((
                source_image(&state.work, thumbs.as_deref())?,
                t!("viewer.source"),
                None,
            )),
            None => None,
        }
    }

    /// 위아래(W·S)는 테이크, 좌우(A·D)는 결과 이미지. Enter는 크게 보기, Delete는 이미지 제거를 묻는다.
    /// 화면의 부품(세그먼트 등)이 먼저 가져가도록 다 그린 뒤에 부른다.
    fn editor_keys(&mut self, ctx: &egui::Context, state: &mut EditorState) {
        // 모델 상세창이 떠 있으면 키(Esc 등)는 그 창의 것이다
        if self.modal.is_some() || self.models.selected.is_some() || egui::Popup::is_any_open(ctx) {
            return;
        }
        // 창 안 전체 보기가 편집 화면을 덮고 있으면 Del·별점·되살리기는 보고 있는 이미지의 것이다
        let covered = self.viewer.is_open()
            && self.config.image_view == atelier_core::config::ImageView::InWindow;
        // 버린 뒤에 다시 고치기 시작하면 되살릴 것은 없다
        if state.dirty() {
            state.discarded = None;
        }
        if !covered && !self.notices.open && crate::keys::undo(ctx) {
            state.restore_edits();
        }
        let nav = crate::keys::read(ctx);
        // Home·End·PgUp·PgDn도 테이크를 옮긴다(한 화면은 테이크 다섯 줄로 본다)
        const TAKE_PAGE: usize = 5;
        if nav.dy != 0 || nav.home || nav.end || nav.page != 0 {
            let mut ids: Vec<&Version> = state.work.versions.iter().collect();
            ids.sort_by_key(|v| history::number_of(&v.id));
            if let Some(at) = ids.iter().position(|v| v.id == state.version_id) {
                let next = if nav.dy != 0 {
                    widgets::moved(at, nav.dy, ids.len())
                } else {
                    crate::keys::jumped(at, nav, ids.len(), TAKE_PAGE)
                };
                if next != at {
                    self.actions
                        .push(Action::Go(Leave::Version(ids[next].id.clone())));
                }
            }
        }
        let results = &state.stored().results;
        let at = results
            .iter()
            .position(|r| Some(r.id.as_str()) == state.result_id.as_deref());
        if let Some(at) = at {
            if nav.dx != 0 {
                let next = widgets::moved(at, nav.dx, results.len());
                if next != at {
                    self.actions
                        .push(Action::SelectResult(results[next].id.clone()));
                }
            }
            if nav.enter {
                self.actions.push(Action::OpenViewer);
            }
            // 큰 보기에서는 별점도 보고 있는 이미지의 것이다
            if !covered
                && !self.notices.open
                && let Some(value) = crate::keys::rating(ctx)
            {
                self.actions
                    .push(Action::Rate(results[at].id.clone(), Some(value), None));
            }
            if nav.delete && !covered {
                self.actions
                    .push(Action::AskRemoveResult(results[at].id.clone()));
            }
        }
    }

    /// 창 바탕에 흐리게 깔 그림: 고른 결과의 작은 그림
    pub fn backdrop_picture(&self) -> Option<std::path::PathBuf> {
        let state = self.editor.as_ref()?;
        let result = state
            .result()
            .or_else(|| state.stored().results.last())
            .or_else(|| state.all_results().last().map(|(_, r)| *r))?;
        let name = result.thumbnail.as_ref()?;
        Some(self.library.thumb_dir(&state.work.id).ok()?.join(name))
    }

    pub fn editor_screen(&mut self, ui: &mut egui::Ui) {
        self.drop_box_rect = None;
        let Some(mut state) = self.editor.take() else {
            ui.label(t!("editor.pick_work"));
            return;
        };
        // 세 패널의 최대 폭은 창 너비의 비율로 제한한다. 큰 창에서 저장된 폭이 작은 창에서 가운데 프롬프트 열을 눌러 없애지 않게 한다.
        let total = ui.available_width();
        let cap = |share: f32, least: f32, most: f32| (total * share).clamp(least, most);
        // 너비를 조절하는 곳에는 선 없이 커서만 둔다
        let normal = crate::look::hide_resize_lines(ui);
        let viewer_back = ui.painter().add(egui::Shape::Noop);
        // 테이크 열은 작은 그림과 번호만 있는 좁은 열로 고정한다
        egui::Panel::left("versions")
            .show_separator_line(false)
            .resizable(false)
            .exact_size(NARROW_TAKES + EDGE_F)
            .frame(crate::look::clear(egui::Margin {
                left: EDGE,
                right: 0,
                top: crate::look::GAP,
                bottom: EDGE,
            }))
            .show(ui, |ui| {
                ui.set_style(normal.clone());
                self.version_panel(ui, &mut state)
            });
        // 모델 칸: 가장 좁게 밀면 한 줄 카드로 붙고, 가장 넓은 너비는 LoRA 이름이 잘리지 않는 만큼이다
        {
            let id = egui::Id::unique("settings_width");
            let longest: f32 = ui
                .data(|d| d.get_temp(egui::Id::unique(LONGEST_LORA)))
                .unwrap_or(0.0);
            let room = (ui.available_width() - PROMPT_LEAST - VIEWER_LEAST).max(SETTINGS_LEAST);
            let most = if longest > 0.0 {
                lora_card::width_for_names(ui.ctx(), longest, self.config.model_thumbnails)
                    .max(SETTINGS_ONE_LINE + 30.0)
            } else {
                cap(0.24, SETTINGS_FIRST, 520.0)
            }
            .min(room);
            // 가장 넓은 너비는 지난 프레임에 그린 카드에서 셈한 값이라, 소수점 오차로 1픽셀씩 오가면
            // 분리선이 떨린다. 2픽셀 미만의 변화는 무시해 붙박이로 둔다
            let most_id = egui::Id::unique("settings_most");
            let most = match ui.data(|d| d.get_temp::<f32>(most_id)) {
                Some(old) if (old - most).abs() < 2.0 && old <= room => old,
                _ => most,
            };
            ui.data_mut(|d| d.insert_temp(most_id, most));
            let wanted: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(SETTINGS_FIRST);
            let target = wanted.min(most).max(SETTINGS_LEAST);
            let shown = splitter::eased(ui.ctx(), id, target, true);
            ui.data_mut(|d| d.insert_temp(egui::Id::unique(SETTINGS_SHOWN), shown));
            let panel = egui::Panel::right("settings")
                .show_separator_line(false)
                .resizable(false)
                .exact_size(shown)
                .frame(crate::look::clear(egui::Margin {
                    left: (GAP / 2.0) as i8,
                    // 안쪽 스크롤 막대 자리 8을 빼야 카드 오른쪽 끝이 화면 끝에서 20이다
                    right: EDGE - 8,
                    top: crate::look::GAP,
                    bottom: EDGE,
                }))
                .show(ui, |ui| {
                    ui.set_style(normal.clone());
                    self.settings_panel(ui, &mut state)
                });
            let edge = panel.response.rect;
            if let Some(x) = splitter::grip(ui, id, edge.left(), edge.y_range()) {
                let pulled = edge.right() - x;
                let next = if pulled < SETTINGS_ONE_LINE {
                    SETTINGS_LEAST
                } else {
                    splitter::magnet(pulled, SETTINGS_ONE_LINE, most)
                };
                splitter::hold(ui.ctx(), id, pulled, next);
                ui.data_mut(|d| d.insert_temp(id, next));
            }
        }
        // 이미지는 왼쪽, 프롬프트는 가운데에 나란히 둔다(탭 없이 한 화면에서 모두 보인다)
        // 이미지 칸은 프롬프트 칸과 같은 너비까지만 넓어진다(남은 자리의 절반)
        let half = (ui.available_width() / 2.0).floor();
        // 넓은 창에서도 손으로 줄일 여지는 남긴다
        let half = half.min(ui.available_width() - PROMPT_LEAST);
        // 가장 좁은 너비는 창이 넓어도 좁은 창과 같다
        let least = VIEWER_LEAST.min(half);
        // 그림 판은 왼쪽에 틈을 두지 않아, 고른 테이크가 그대로 이어진다. 판 바탕은 테이크 열보다 먼저 잡아 둔
        // 자리에 그린다(작은 그림 밑에 깔려야 한다)
        let viewer_outer = egui::Margin {
            left: 0,
            right: (GAP / 2.0) as i8,
            top: 8,
            bottom: EDGE,
        };
        let viewer_frame = crate::look::clear(egui::Margin::same(14)).outer_margin(viewer_outer);
        let id = egui::Id::unique("viewer_width");
        let wanted: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(340.0_f32.min(half));
        let shown = splitter::eased(ui.ctx(), id, wanted.max(least).min(half), true);
        let viewer = egui::Panel::left("viewer")
            .show_separator_line(false)
            .resizable(false)
            .exact_size(shown)
            .frame(viewer_frame)
            .show(ui, |ui| {
                ui.set_style(normal.clone());
                self.result_panel(ui, &mut state)
            });
        let edge = viewer.response.rect;
        if let Some(x) = splitter::grip(ui, id, edge.right(), edge.y_range()) {
            let pulled = x - edge.left();
            let next = splitter::magnet(pulled, least, half);
            splitter::hold(ui.ctx(), id, pulled, next);
            ui.data_mut(|d| d.insert_temp(id, next));
        }
        let card = viewer.response.rect - viewer_outer;
        ui.painter().set(
            viewer_back,
            crate::look::panel_shape(card, ui.visuals().dark_mode),
        );
        if let Some(row) = ui
            .ctx()
            .data(|d| d.get_temp::<egui::Rect>(crate::anim::selected_take_id()))
            .filter(|r| r.height() > 4.0)
        {
            let corner = crate::look::control_radius();
            let tab = egui::Rect::from_min_max(
                row.min,
                egui::pos2(card.left() + 2.0 * corner, row.bottom()),
            );
            crate::glass::join_tab(tab, corner, crate::theme::radius().min(10.0));
        }
        ui.set_style(normal);
        let prompt_frame = crate::look::card(
            ui,
            egui::Margin::same(PROMPT_MARGIN as i8),
            egui::Margin {
                left: (GAP / 2.0) as i8,
                right: (GAP / 2.0) as i8,
                top: 8,
                bottom: EDGE,
            },
        );
        egui::CentralPanel::default()
            .frame(prompt_frame)
            .show(ui, |ui| self.prompt_panel(ui, &mut state));
        if self.editor.is_none() {
            self.editor_keys(ui.ctx(), &mut state);
            if let Some(settings) = state.draft.settings.as_ref() {
                self.remember_profile(&settings.profile);
            }
            self.editor = Some(state);
        }
    }

    /// 위쪽 줄 왼쪽의 큰 제목, 즐겨찾기, 작품 메뉴(태그·메모·복제·삭제).
    pub fn work_title(&mut self, ui: &mut egui::Ui, room: f32) {
        let Some(mut state) = self.editor.take() else {
            return;
        };
        self.work_bar(ui, &mut state, room);
        self.editor = Some(state);
    }

    fn work_bar(&mut self, ui: &mut egui::Ui, state: &mut EditorState, room: f32) {
        let size = if room < 300.0 { 19.0 } else { 23.0 };
        let font = crate::look::bold(size);
        let hint = t!("work.blank_name");
        let shown = if state.name.is_empty() {
            hint.clone()
        } else {
            state.name.clone()
        };
        let text = ui
            .painter()
            .layout_no_wrap(shown, font.clone(), egui::Color32::WHITE)
            .size()
            .x;
        let width = (text + 8.0).clamp(60.0, (room - 80.0).max(60.0));
        let name = ui.add(
            crate::look::singleline(&mut state.name)
                .hint_text(
                    egui::RichText::new(format!("\u{2009}{hint}"))
                        .font(font.clone())
                        .color(ui.visuals().weak_text_color().gamma_multiply(0.7)),
                )
                .font(font)
                .margin(egui::Margin::symmetric(4, 2))
                .desired_width(width)
                .frame(egui::Frame::NONE),
        );
        // 방금 만든 새 작품은 이름 칸에 바로 커서를 둔다(처음 한 번만)
        let focus_once = ui.make_persistent_id(("blank_focus", &state.work.id));
        if self.blank_work.as_deref() == Some(state.work.id.as_str())
            && ui.ctx().data(|d| d.get_temp::<bool>(focus_once)).is_none()
        {
            name.request_focus();
            ui.ctx().data_mut(|d| d.insert_temp(focus_once, true));
        }
        if name.lost_focus() && state.name.trim().is_empty() {
            state.name = typed_name(&state.work.name);
        } else if name.lost_focus() && state.name.trim() != state.work.name {
            self.actions
                .push(Action::Rename(state.name.trim().to_owned()));
        }
        // 즐겨찾기는 하트 아이콘만. 고르면 붉게 칠해진다
        let mut favorite = state.work.favorite;
        if widgets::heart_toggle(ui, &mut favorite).changed() {
            self.actions
                .push(Action::Favorite(state.work.id.clone(), favorite));
        }
        let menu = crate::anim::dots_button(ui, "work_menu", false);
        // 글 칸을 눌러도 닫히지 않게 바깥을 눌러야 닫는다
        let open = egui::Popup::menu(&menu)
            .frame(egui::Frame::menu(menu.ctx.global_style().as_ref()).inner_margin(12))
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_width(250.0);
                // 태그도 트리거와 같은 칩 입력이다: 「a, b, c」+ Enter면 칩 셋, ×를 눌러야 지워진다
                let before = state.work.tags.clone();
                let mut tags = before.clone();
                let id = ui.make_persistent_id("work_tags_new");
                let width = ui.available_width();
                if crate::lora_card::chip_row(
                    ui,
                    id,
                    width,
                    &mut tags,
                    &t!("editor.tag.add"),
                    crate::lora_card::ChipRow {
                        add_first: false,
                        tags: true,
                    },
                ) {
                    for tag in before.iter().filter(|t| !tags.contains(t)) {
                        self.actions.push(Action::RemoveTag(tag.clone()));
                    }
                    for tag in tags.iter().filter(|t| !before.contains(t)) {
                        self.actions.push(Action::AddTag(tag.clone()));
                    }
                }
                ui.add(
                    crate::look::multiline(&mut state.work_memo)
                        .hint_text(t!("editor.work_memo"))
                        .desired_rows(2)
                        .desired_width(f32::INFINITY),
                );
                ui.separator();
                if ui.button(t!("editor.duplicate")).clicked() {
                    self.actions.push(Action::Duplicate(
                        state.work.id.clone(),
                        state.version_id.clone(),
                    ));
                    ui.close();
                }
                if ui.button(t!("editor.delete_work")).clicked() {
                    self.actions
                        .push(Action::AskDeleteWorks(vec![state.work.id.clone()]));
                    ui.close();
                }
            })
            .is_some();
        // 칸이 사라지면 「벗어남」을 알 수 없어, 닫히는 순간에 메모를 저장한다
        let key = ui.make_persistent_id(("work_menu_open", &state.work.id));
        let was = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(false);
        ui.data_mut(|d| d.insert_temp(key, open));
        if was && !open && state.work_memo != state.work.memo {
            self.actions.push(Action::WorkMemo(state.work_memo.clone()));
        }
    }

    fn version_panel(&mut self, ui: &mut egui::Ui, state: &mut EditorState) {
        // 너비와 상관없이 목록은 그림 판의 곧은 변 안에서 시작하고 끝난다. 고른 줄이 둥근 모서리에 걸치지 않는다
        let clear = crate::look::card_radius() + crate::theme::radius().min(10.0);
        let top = ui.cursor().top();
        ui.add_space((top + clear - ui.cursor().top()).max(0.0));
        // 목록 아래에는 모서리 몫을 비우고, 「⋯」는 목록 안 마지막에 있다
        let room = (ui.available_height() - clear).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt(("version_scroll", &state.work.id))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .max_height(room)
            .auto_shrink(false)
            .show(ui, |ui| {
                let thumbs_dir = self.library.thumb_dir(&state.work.id).ok();
                let mut list: Vec<&Version> = state.work.versions.iter().collect();
                list.sort_by_key(|v| history::number_of(&v.id));
                // 고른 줄의 배경은 하나만 두고 줄 사이로 미끄러뜨린다(목록 첫 줄 기준 좌표라 스크롤에도 뒤처지지 않는다)
                let mut origin: Option<egui::Pos2> = None;
                let mut chosen_rect: Option<egui::Rect> = None;
                // 촘촘한 목록이라 1pt 작게
                crate::look::smaller_text(ui, 1.0);
                let reveal = std::mem::take(&mut state.reveal_take);
                for version in list {
                    let summary = self.config.version_summary;
                    let selected = version.id == state.version_id;
                    let title = if !summary && version.title.trim().is_empty() {
                        t!("editor.version.untitled")
                    } else {
                        history::describe(version)
                    };
                    let number = history::number_of(&version.id).unwrap_or_default();
                    let hover = if summary {
                        history::detailed(version)
                    } else {
                        title.clone()
                    };
                    // 작은 그림은 그 테이크의 가장 새 결과
                    let shot = version
                        .results
                        .last()
                        .and_then(|r| r.thumbnail.as_ref())
                        .and_then(|n| thumbs_dir.as_ref().map(|d| d.join(n)));
                    let row =
                        widgets::version_row(ui, selected, number, &title, &mut |ui, rect| {
                            if let Some(path) = &shot {
                                crate::thumbs::paint(ui, &mut self.images, path, 128, rect);
                            } else {
                                ui.painter()
                                    .rect_filled(rect, 3.0, ui.visuals().extreme_bg_color);
                            }
                        });
                    if selected {
                        let seen = ui.make_persistent_id("seen_take");
                        if reveal
                            || ui.data(|d| d.get_temp::<String>(seen)).as_deref()
                                != Some(version.id.as_str())
                        {
                            row.scroll_to_me(None);
                            ui.data_mut(|d| d.insert_temp(seen, version.id.clone()));
                        }
                    }
                    let top_left = *origin.get_or_insert(row.rect.min);
                    if selected {
                        chosen_rect = Some(row.rect.translate(-top_left.to_vec2()));
                    }
                    if row.clicked() && !selected {
                        self.actions
                            .push(Action::Go(Leave::Version(version.id.clone())));
                    }
                    let single = state.work.versions.len() < 2;
                    row.context_menu(|ui| {
                        if ui
                            .add_enabled(!single, egui::Button::new(t!("editor.version.delete")))
                            .on_disabled_hover_text(t!("editor.version.delete.last"))
                            .clicked()
                        {
                            self.actions
                                .push(Action::AskDeleteVersion(version.id.clone()));
                            ui.close();
                        }
                    });
                    // 툴팁은 줄 오른쪽에 둔다. 아래에 두면 다음 테이크를 가린다
                    let mut tip = egui::Tooltip::for_enabled(&row);
                    tip.popup = tip.popup.align(egui::RectAlign::RIGHT);
                    tip.show(|ui| ui.label(hover));
                }
                if let (Some(target), Some(top_left)) = (chosen_rect, origin) {
                    let key = egui::Id::unique(&state.version_id).value();
                    let sliding = crate::anim::rect_of(
                        ui.ctx(),
                        ui.make_persistent_id("take_backdrop"),
                        key,
                        target,
                    )
                    .translate(top_left.to_vec2());
                    // 오른쪽 그림 칸과 이어 붙이는 데 쓴다
                    // 목록 밖으로 밀려난 부분은 잇지 않는다
                    let seen = sliding.intersect(egui::Rect::from_x_y_ranges(
                        sliding.x_range(),
                        ui.clip_rect().y_range(),
                    ));
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(crate::anim::selected_take_id(), seen));
                }
                // 고른 테이크를 지우는 휴지통. 하나뿐이면 흐리게 두고 누를 수 없다
                ui.vertical_centered(|ui| {
                    ui.add_enabled_ui(state.work.versions.len() > 1, |ui| {
                        if crate::anim::trash_button(ui)
                            .on_hover_text(t!("editor.version.delete"))
                            .on_disabled_hover_text(t!("editor.version.delete.last"))
                            .clicked()
                        {
                            self.actions
                                .push(Action::AskDeleteVersion(state.version_id.clone()));
                        }
                    });
                });
            });
    }

    fn result_panel(&mut self, ui: &mut egui::Ui, state: &mut EditorState) {
        let work_id = state.work.id.clone();
        let thumbs_dir = self.library.thumb_dir(&work_id).ok();
        let thumb_of = |r: &ResultItem| {
            r.thumbnail
                .as_ref()
                .and_then(|n| thumbs_dir.as_ref().map(|d| d.join(n)))
        };
        let selected = state.result().cloned();
        let count = state.stored().results.len();
        // 결과 줄이 보이지 않는 테이크에 있을 때도, 이 테이크뿐 아니라 모든 테이크의 썸네일을 읽어 둔다(매 화면 써서 캐시에 머물게 한다).
        // 처음 가는 테이크에서도 부채꼴이 고스트에서 그림으로 바뀌는 동안을 보이지 않고 완성된 채로 나온다
        if let Ok(dir) = self.library.thumb_dir(&state.work.id) {
            for name in state
                .work
                .versions
                .iter()
                .flat_map(|v| &v.results)
                .filter_map(|r| r.thumbnail.as_ref())
            {
                let _ = self.images.get(&dir.join(name), THUMB);
            }
        }
        let strip = strip_shown(self.config.result_strip, count);
        // 결과가 없어도 별점·메모 자리를 남겨, 첫 그림이 생길 때 그림 칸이 움직이지 않게 한다.
        // 높이는 지난번에 잰 값을 쓴다
        let measured_key = egui::Id::unique("below_result_height");
        let below = if state.below_image > 0.0 {
            state.below_image
        } else {
            ui.data(|d| d.get_temp(measured_key)).unwrap_or(BELOW_GUESS)
        };
        // 아래 줄의 높이가 바뀌면 큰 그림 칸이 부드럽게 따라간다
        let below = crate::anim::tween(
            ui.ctx(),
            ui.make_persistent_id(("below", &work_id)),
            below,
            0.35,
        );
        let space = ui.available_size();
        let tight = space.y < TIGHT_BELOW;
        // 큰 그림 아래의 자리: (넘기기 줄), 결과 줄, 동작 알약, 별점·메모
        let spacing = ui.spacing().item_spacing.y;
        // 결과 줄이 아직 없는 테이크에서도 자리를 비워 두어, 단추가 같은 높이에 있게 한다
        // 결과 줄을 꺼도 자리는 같다. 넘김 단추가 그 안에 서므로 큰 그림의 크기와 자리가 바뀌지 않는다
        let strip_height =
            (if tight { SHOT_TIGHT } else { SHOT }) + f32::from(SHOT_ROOM) * 2.0 + spacing;
        let strip_height = crate::anim::tween(
            ui.ctx(),
            ui.make_persistent_id(("strip_height", &work_id)),
            strip_height,
            0.35,
        );
        let big = egui::vec2(space.x, (space.y - below - spacing).max(120.0));
        // 그림 자리는 칸 위쪽의 일정한 정사각형이다. 그림의 비율이 달라도 아래 단추가 옮겨 가지 않는다
        let room = (big.y - ACTIONS - spacing - strip_height).max(80.0);
        let picture = egui::vec2(big.x, room.min(big.x));
        let source = if selected.is_none() && self.config.show_source {
            source_image(&state.work, thumbs_dir.as_deref())
        } else {
            None
        };
        // 생성 중에는 큰 그림 자리에 중간 그림을 보인다. 바뀔 때의 겹침은 `reveal`이 맡는다
        let preview = self.preview_of(&work_id);

        // 불꽃 고리를 두를 자리: 언제나 그림의 외곽선. 아직 보이는 그림이 없으면 설 모양이다
        let framed;
        match (&selected, source) {
            _ if preview.is_some() => {
                // 중간 모습도 결과와 같은 자리에 놓는다
                let (above, _) = ui.allocate_exact_size(picture, egui::Sense::hover());
                let drawn = crate::reveal::show(ui, &work_id, "preview", preview, true, above);
                framed = Some(drawn.unwrap_or(above));
                self.strip_slot(ui, state, strip, tight, strip_height);
                ui.allocate_exact_size(egui::vec2(big.x, ACTIONS), egui::Sense::hover());
            }
            (Some(result), _) => {
                let path = match result.status {
                    Status::Linked => Some(result_path(&self.config.output_root, result)),
                    _ => thumb_of(result),
                };
                // 그림 아래에 동작 알약의 줄을 남긴다. 그림은 가리지 않는다
                let pager = !strip && count > 1;
                let (space, _) = ui.allocate_exact_size(picture, egui::Sense::hover());
                let (texture, failed) = match path.as_deref().map(|p| self.images.get(p, LARGE)) {
                    Some(crate::images::Picture::Ready(texture)) => (Some(texture.clone()), false),
                    Some(crate::images::Picture::Loading) => (None, false),
                    _ => (None, true),
                };
                let key = path
                    .as_deref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
                let loading = !failed && texture.is_none();
                let drawn = if failed {
                    None
                } else {
                    crate::reveal::show(ui, &work_id, &key, texture, false, space)
                };
                if failed {
                    ui.painter().text(
                        space.center(),
                        egui::Align2::CENTER_CENTER,
                        t!("image.failed"),
                        egui::FontId::proportional(13.0),
                        ui.visuals().weak_text_color(),
                    );
                }
                // 처음 읽는 동안은 그림이 설 자리에 고스트를 둔다(파일 머리의 크기로 비율을 안다).
                // 다 읽으면 `reveal`이 이 고스트 위로 그림을 겹쳐 보인다
                let drawn = drawn.or_else(|| {
                    let path = path.as_deref().filter(|_| loading)?;
                    let target = crate::images::fit(space, self.images.size_hint(path));
                    crate::images::ghost(ui, target, 1.0);
                    Some(target)
                });
                let image_rect = drawn.unwrap_or(space);
                framed = Some(image_rect);
                // 성인용 막을 먼저 깔아야 압정과 A·B가 막에 묻히지 않는다
                if let Some(path) = path.as_deref() {
                    crate::thumbs::adult_cover(ui, &self.images, path, image_rect);
                }
                // 대표 이미지면 왼쪽 위에 압정이 꽂힌다. 대표로 정하거나 대표를 볼 때마다 꽂히는 모습을 보인다
                // 다른 그림으로 바뀌면 꽂혔던 자리에서 흐려지기만 한다(그림의 비율이 달라도 움직이지 않는다)
                let shown =
                    drawn.is_some() && state.work.cover().is_some_and(|c| c.id == result.id);
                let pin_id = ui.make_persistent_id(("cover_pin", &work_id));
                let pinned =
                    crate::anim::flag(ui.ctx(), pin_id, shown, if shown { 0.5 } else { 0.25 });
                let mut badge = egui::Rect::from_min_size(
                    image_rect.left_top() + egui::vec2(10.0, 10.0),
                    egui::vec2(24.0, 24.0),
                );
                if shown {
                    ui.data_mut(|d| d.insert_temp(pin_id.with("spot"), badge));
                } else if let Some(spot) = ui.data(|d| d.get_temp(pin_id.with("spot"))) {
                    badge = spot;
                }
                crate::anim::pin_badge(ui.painter(), badge.min, badge.width(), pinned, !shown);
                // 비교 칸에 든 그림이면 오른쪽 위에 A·B
                if let Some(slot) = self.basket.slot_of(&work_id, &result.id) {
                    crate::anim::slot_badge(
                        ui.painter(),
                        image_rect.right_top() + egui::vec2(-34.0, 10.0),
                        24.0,
                        crate::compare::slot_name(slot),
                    );
                }
                if pinned > 0.99 {
                    ui.interact(
                        badge,
                        ui.make_persistent_id(("cover_pin_tip", &work_id)),
                        egui::Sense::hover(),
                    )
                    .on_hover_text(t!("editor.result.cover_label"));
                }
                let response = ui.interact(
                    image_rect,
                    ui.make_persistent_id(("big_picture", &work_id)),
                    egui::Sense::click(),
                );
                response
                    .context_menu(|ui| self.result_menu(ui, &work_id, result, &mut state.draft));
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.actions.push(Action::OpenViewer);
                }
                if let Some(path) = path.as_deref() {
                    let pointed = ui.rect_contains_pointer(image_rect);
                    crate::thumbs::adult_eye(ui, &mut self.images, path, image_rect, pointed);
                }
                self.analysis_overlay(ui, state, image_rect);
                if pager {
                    let slot = (strip_height - ui.spacing().item_spacing.y).max(PAGER);
                    let (row, _) =
                        ui.allocate_exact_size(egui::vec2(big.x, slot), egui::Sense::hover());
                    let key = ui.scope_id().with("pager_width");
                    let wide: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(100.0);
                    let place = egui::Rect::from_center_size(row.center(), egui::vec2(wide, PAGER));
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(place.with_max_x(place.left() + 200.0))
                            .layout(egui::Layout::left_to_right(egui::Align::Center))
                            .id_salt("pager"),
                    );
                    if child.small_button("<").clicked() {
                        self.actions.push(Action::StepResult(-1));
                    }
                    let at = state
                        .stored()
                        .results
                        .iter()
                        .position(|r| r.id == result.id)
                        .unwrap_or_default()
                        + 1;
                    child.label(format!("{at}/{count}"));
                    if child.small_button(">").clicked() {
                        self.actions.push(Action::StepResult(1));
                    }
                    let used = child.min_rect().width();
                    if (used - wide).abs() > 0.5 {
                        ui.data_mut(|d| d.insert_temp(key, used));
                        ui.ctx().request_repaint();
                    }
                } else {
                    self.strip_slot(ui, state, strip, tight, strip_height);
                }
                let (row, _) =
                    ui.allocate_exact_size(egui::vec2(big.x, ACTIONS), egui::Sense::hover());
                self.picture_actions(ui, state, &work_id, result, row);
            }
            // 결과가 완성될 때까지 분석 원본을 보여 준다. 결과로 착각하지 않게 표시를 얹는다
            (None, Some(path)) => {
                let (response, image_rect) =
                    self.images.show_with_rect(ui, Some(&path), LARGE, picture);
                let banner = ui.painter().layout_no_wrap(
                    t!("editor.source.banner"),
                    egui::FontId::proportional(14.0),
                    ui.visuals().strong_text_color(),
                );
                let area = egui::Rect::from_min_size(
                    response.rect.left_top() + egui::vec2(8.0, 8.0),
                    banner.size() + egui::vec2(16.0, 8.0),
                );
                ui.painter().rect_filled(
                    area,
                    crate::theme::radius(),
                    ui.visuals().window_fill.gamma_multiply(0.92),
                );
                ui.painter().galley(
                    area.min + egui::vec2(8.0, 4.0),
                    banner,
                    ui.visuals().strong_text_color(),
                );
                if response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    self.actions.push(Action::OpenViewer);
                }
                self.analysis_overlay(ui, state, image_rect);
                framed = Some(image_rect);
                // 결과가 생겨도 별점 줄이 옮겨 가지 않게 결과 줄과 동작 알약의 자리를 비워 둔다
                self.strip_slot(ui, state, false, tight, strip_height);
                ui.allocate_exact_size(egui::vec2(big.x, ACTIONS), egui::Sense::hover());
                crate::reveal::leave(ui, &work_id);
            }
            (None, None) => {
                if crate::dropping::has_picture(&state.work) {
                    // 다른 테이크에 그림이 있는 작품에는 새 그림을 넣지 않는다. 생성 결과를 기다리는 자리다
                    let (area, _) = ui.allocate_exact_size(picture, egui::Sense::hover());
                    framed = Some(self.coming_outline(state, thumbs_dir.as_deref(), area));
                    ui.painter().text(
                        area.center(),
                        egui::Align2::CENTER_CENTER,
                        t!("editor.empty.title"),
                        egui::FontId::proportional(15.0),
                        ui.visuals().weak_text_color(),
                    );
                    self.strip_slot(ui, state, strip, tight, strip_height);
                    ui.allocate_exact_size(egui::vec2(big.x, ACTIONS), egui::Sense::hover());
                } else {
                    // 점선 칸은 그림이 설 자리와 같다
                    let response = crate::dropping::drop_box(
                        ui,
                        picture,
                        &t!("editor.empty.analyze"),
                        &t!("editor.empty.hint"),
                    );
                    self.drop_box_rect = Some(response.rect);
                    framed = Some(self.coming_outline(state, thumbs_dir.as_deref(), response.rect));
                    if response.clicked() && self.can_add_picture(&state.work) {
                        self.actions.push(Action::Pick(
                            crate::app::PickTarget::AddResult,
                            crate::dialogs::Pick::Picture,
                            Some(self.config.output_root.clone()),
                        ));
                    }
                }
                crate::reveal::leave(ui, &work_id);
            }
        }
        if let Some(framed) = framed {
            let running = self.generating(&work_id)
                || self.analyzing_work.as_deref() == Some(work_id.as_str());
            self.sparks.show(ui, &work_id, framed, running);
        }
        // 정보 묶음(별점·크기·메모)은 동작 알약 바로 아래에 둔다. 남는 자리는 칸의 아래에 모인다
        let has_result = selected.is_some();
        let panel = ui.max_rect();
        let at = ui.cursor().top().min(panel.bottom() - below);
        let anchored = egui::Rect::from_min_max(
            egui::pos2(panel.left(), at.max(panel.top())),
            panel.right_bottom(),
        );
        let mut info = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(anchored)
                .id_salt("result_info"),
        );
        self.below_result(&mut info, state, selected);
        let measured = info.min_rect().height();
        if has_result && (measured - state.below_image).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(measured_key, measured));
            state.below_image = measured;
            ui.ctx().request_repaint();
        }
    }

    /// 보이는 그림이 없을 때 고리가 두를 외곽선. 생성 중이면 만들 해상도의 비율, 추출 중이면
    /// 원본의 비율로 `area` 안에 맞춘다(중간 모습·원본이 놓이는 자리와 같다).
    fn coming_outline(
        &mut self,
        state: &EditorState,
        thumbs: Option<&std::path::Path>,
        area: egui::Rect,
    ) -> egui::Rect {
        let size = if self.generating(&state.work.id) {
            state
                .draft
                .settings
                .as_ref()
                .map(|s| egui::vec2(s.width as f32, s.height as f32))
        } else {
            source_image(&state.work, thumbs).and_then(|p| self.images.size_hint(&p))
        };
        crate::images::fit(area, size)
    }

    /// 그림 아래에 떠 있는 동작 묶음: 업스케일, 대표, 폴더, 나머지는 「⋯」.
    fn picture_actions(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut EditorState,
        work_id: &str,
        result: &ResultItem,
        row: egui::Rect,
    ) {
        const HEIGHT: f32 = ACTIONS;
        let key = ui.scope_id().with("picture_actions_width");
        let width: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(240.0);
        let capsule = egui::Rect::from_center_size(row.center(), egui::vec2(width, HEIGHT));
        ui.painter().rect_filled(
            capsule,
            crate::look::pill_radius(HEIGHT),
            crate::glass::BUTTON,
        );
        let space = egui::Rect::from_min_size(
            capsule.min + egui::vec2(6.0, 0.0),
            egui::vec2(400.0, HEIGHT),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(space)
                .layout(egui::Layout::left_to_right(egui::Align::Center))
                .id_salt("picture_actions"),
        );
        child.spacing_mut().item_spacing.x = 2.0;
        child.spacing_mut().interact_size.y = HEIGHT - 10.0;
        let linked = result.status == Status::Linked;
        let button = |text: String| {
            egui::Button::new(text)
                .frame_when_inactive(false)
                .corner_radius(crate::look::pill_radius(HEIGHT - 10.0))
        };
        let lifted =
            |ui: &mut egui::Ui, enabled: bool, text: String| ui.add_enabled(enabled, button(text));
        if lifted(&mut child, linked, t!("editor.result.upscale")).clicked() {
            self.actions.push(Action::AskUpscale(result.id.clone()));
        }
        if lifted(&mut child, true, t!("editor.result.cover_short"))
            .on_hover_text(t!("editor.result.set_cover"))
            .clicked()
        {
            self.actions.push(Action::Cover(result.id.clone()));
        }
        if lifted(&mut child, linked, t!("editor.result.folder_short"))
            .on_hover_text(t!("editor.result.reveal"))
            .clicked()
        {
            self.actions.push(Action::Reveal(result_path(
                &self.config.output_root,
                result,
            )));
        }
        let dots = crate::anim::dots_button(&mut child, "picture_more", false);
        egui::Popup::menu(&dots).show(|ui| {
            self.result_menu(ui, work_id, result, &mut state.draft);
        });
        let used = child.min_rect().width() + 12.0;
        if (used - width).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(key, used));
            ui.ctx().request_repaint();
        }
    }

    /// 그림 위에 얹는 것: 분석 중이면 진행 표시, 분석할 수 있으면 마법 지팡이.
    fn analysis_overlay(&mut self, ui: &mut egui::Ui, state: &EditorState, picture: egui::Rect) {
        if self.analyzing_work.as_deref() == Some(state.work.id.as_str()) {
            ui.interact(
                picture,
                ui.scope_id().with("analysing"),
                egui::Sense::hover(),
            )
            .on_hover_text(t!("editor.analyzing"));
            return;
        }
        // 분석한 글이 아직 들어오지 않은 입력 그림에서만. 직접 쓴 글은 상관없다. 생성이나 다른 분석 중에는 눌리지 않는다(GPU 공유)
        let analyzed = [&state.draft, state.stored()].iter().any(|version| {
            version.origin == VersionOrigin::ImageAnalysis
                || atelier_core::model::BLOCK_NAMES.iter().any(|name| {
                    version
                        .blocks
                        .get(name)
                        .is_some_and(|b| b.origin == BlockOrigin::ContentAnalysis)
                })
        });
        let generated = state
            .result()
            .is_some_and(|r| r.source == ResultSource::GeneratedByTool);
        if analyzed || generated || self.analysis_source(state).is_none() {
            return;
        }
        let idle = self.analyzing.is_none() && self.batches.is_empty() && self.analysis_ready();
        if crate::anim::wand_button(ui, picture.center(), &t!("editor.analyze"), idle) {
            self.actions.push(Action::AnalyzeTake);
        }
    }

    /// 큰 그림과 동작 알약 사이의 결과 줄. 뷰어의 아래 띠와 같은 부채꼴로 놓는다:
    /// 고른 그림이 가운데에 정면으로 서고, 나머지는 멀수록 기울어 물러난다
    /// 결과 줄. 아직 보일 것이 없어도 같은 높이를 비워 두어 아래 단추가 옮겨 가지 않게 한다
    fn strip_slot(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut EditorState,
        strip: bool,
        tight: bool,
        height: f32,
    ) {
        if strip {
            self.result_thumbs(ui, state, tight);
        } else if height > 0.0 {
            let height = height - ui.spacing().item_spacing.y;
            ui.allocate_exact_size(
                egui::vec2(ui.available_width(), height),
                egui::Sense::hover(),
            );
        }
    }

    fn result_thumbs(&mut self, ui: &mut egui::Ui, state: &mut EditorState, tight: bool) {
        let work_id = state.work.id.clone();
        let thumbs_dir = self.library.thumb_dir(&work_id).ok();
        let row = if tight { SHOT_TIGHT } else { SHOT };
        // 가운데 그림은 1.1배로 서므로 그만큼 줄 안에 들어오게 한다
        let height = (row / 1.1).floor();
        let scale = height / crate::viewer::STRIP_HEIGHT;
        let results: Vec<ResultItem> = state
            .work
            .version(&state.version_id)
            .map_or(Vec::new(), |v| v.results.clone());
        let thumbs: Vec<(
            String,
            Option<std::path::PathBuf>,
            f32,
            Option<std::path::PathBuf>,
        )> = results
            .iter()
            .map(|r| {
                let path = r
                    .thumbnail
                    .as_ref()
                    .and_then(|n| thumbs_dir.as_ref().map(|d| d.join(n)));
                let wide = if r.height > 0 {
                    height * r.width as f32 / r.height as f32
                } else {
                    height
                };
                (
                    r.id.clone(),
                    path,
                    wide.clamp(height * 0.58, height * 1.5),
                    None,
                )
            })
            .collect();
        let count = thumbs.len();
        let current = results
            .iter()
            .position(|r| state.result_id.as_deref() == Some(r.id.as_str()))
            .unwrap_or(0);
        // 이어 돌지 않는다: 고른 것의 앞 그림은 왼쪽, 뒤 그림은 오른쪽에 있는 그대로 놓는다
        // (테이크를 열면 마지막 그림이 골라지므로 보통 왼쪽에만 있다)
        let left = current;
        let right = count.saturating_sub(1 + current);
        // 칸이 좁으면 보이는 수를 줄여 줄 밖으로 나가지 않게 한다
        let room = ui.available_width() / 2.0 - 30.0 * scale;
        let fits = if room < crate::viewer::fan_x(1.0) * scale {
            0
        } else {
            (((room / scale - crate::viewer::fan_x(1.0)) / 30.0).floor() as usize + 1)
                .min(crate::viewer::FAN_REACH)
        };
        let window = left.max(right).min(fits) as f32;
        let (area, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), row + f32::from(SHOT_ROOM) * 2.0),
            egui::Sense::hover(),
        );
        let items = self.draw_fan(
            ui,
            area,
            &thumbs,
            &crate::viewer::FanLayout {
                current,
                left,
                right,
                window,
                height,
                salt: "editor",
                looped: false,
                veiled: &[],
            },
        );
        for item in items {
            let result = &results[item.index];
            let chosen = item.index == current && state.result_id.is_some();
            let shot = item.response;
            // 대표 이미지는 그림 모서리의 핀으로 표시한다. 기울어진 그림의 모서리를 따라간다
            let corner = |dx: f32, dy: f32| {
                crate::look::turned_point(
                    item.rect,
                    item.turn,
                    item.depth,
                    item.rect.left_top() + egui::vec2(dx, dy),
                )
            };
            let near = item.visible > 0.5 && item.turn.abs() < 0.9;
            if near && state.work.cover().is_some_and(|c| c.id == result.id) {
                crate::anim::pin_badge(ui.painter(), corner(3.0, 3.0), 15.0, 1.0, false);
            }
            if near && let Some(slot) = self.basket.slot_of(&work_id, &result.id) {
                crate::anim::slot_badge(
                    ui.painter(),
                    corner(item.rect.width() - 18.0, 3.0),
                    15.0,
                    crate::compare::slot_name(slot),
                );
            }
            let status = match result.status {
                Status::Linked => String::new(),
                Status::Missing => format!(" {}", t!("editor.result.missing")),
                Status::Trashed => format!(" {}", t!("editor.result.trashed")),
            };
            let mut name = t!("result.name", number = history::result_number(&result.id));
            if let Some((_, factor, _)) = upscale_of(result) {
                name = format!("{name} {}", t!("result.upscaled_mark", factor = factor));
            }
            shot.context_menu(|ui| self.result_menu(ui, &work_id, result, &mut state.draft));
            // 메뉴의 대상이 보이게, 오른쪽 클릭도 그 그림을 고른다
            let picked = shot.clicked() || (shot.secondary_clicked() && !chosen);
            // 알약을 가리지 않게 이름은 그림 위에 띄운다
            let mut tip = egui::Tooltip::for_enabled(&shot);
            tip.popup = tip.popup.align(egui::RectAlign::TOP);
            tip.show(|ui| ui.label(format!("{name}{status}")));
            if picked && !(chosen && shot.clicked()) {
                self.actions.push(Action::SelectResult(result.id.clone()));
            }
        }
    }

    /// 이미지 아래: 고른 결과의 정보와 단추, 메모.
    fn below_result(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut EditorState,
        selected: Option<ResultItem>,
    ) {
        let work_id = state.work.id.clone();
        if let Some(result) = &selected {
            // 별점·정보만 생성 중에 감춘다
            let opacity = ui.opacity();
            ui.multiply_opacity(crate::reveal::info(ui, &work_id, self.generating(&work_id)));
            let size_area = self.result_figures(ui, result);
            // 업스케일 출처는 줄을 늘리지 않고 크기 글자에 올리면 보인다
            if let Some((method, factor, from)) = upscale_of(result) {
                let name = atelier_core::i18n::text(&format!("upscale.name.{method}"), &[]);
                ui.interact(
                    size_area,
                    ui.scope_id().with("upscaled_from"),
                    egui::Sense::hover(),
                )
                .on_hover_text(t!(
                    "editor.result.upscaled",
                    name = name,
                    factor = factor,
                    from = history::result_number(from)
                ));
            }
            ui.set_opacity(opacity);
        }
        let Some(result) = selected else { return };
        // 메모 칸은 창 크기와 상관없이 늘 둔다
        let asked = ui
            .ctx()
            .data(|d| d.get_temp::<bool>(egui::Id::unique("focus_result_memo")))
            .unwrap_or(false);
        let writing = ui.make_persistent_id(("memo_writing", &result.id));
        let memo = ui.add(
            crate::look::singleline(&mut state.result_memo)
                .hint_text(t!("editor.result.memo"))
                .desired_width(f32::INFINITY),
        );
        if ui
            .ctx()
            .data_mut(|d| d.remove_temp::<bool>(egui::Id::unique("focus_result_memo")))
            .unwrap_or(false)
        {
            memo.request_focus();
        }
        let held = memo.has_focus() || asked;
        ui.data_mut(|d| d.insert_temp(writing, held));
        if memo.lost_focus() && state.result_memo != result.memo {
            self.actions.push(Action::Rate(
                result.id.clone(),
                None,
                Some(state.result_memo.clone()),
            ));
        }
    }

    /// 별점은 왼쪽 가운데, 해상도는 오른쪽 위, 시드는 오른쪽 아래. 좁으면 별과 글자를 줄이고,
    /// 그래도 모자라면 별점 아래에 두 줄을 놓는다. 대표 이미지의 핀은 별점 옆에 자리가 있을 때 함께 놓는다.
    /// 크기 글자의 자리를 돌려준다.
    fn result_figures(&mut self, ui: &mut egui::Ui, result: &ResultItem) -> egui::Rect {
        let body = egui::TextStyle::Body.resolve(ui.style());
        let color = ui.visuals().text_color();
        let below_text = match &result.snapshot {
            Some(snapshot) => t!("editor.result.seed", seed = snapshot.seed),
            None => t!("editor.result.manual"),
        };
        let mut size_text = format!("{}x{}", result.width, result.height);
        if let Some((_, factor, _)) = upscale_of(result) {
            size_text = format!(
                "{} {size_text}",
                t!("result.upscaled_mark", factor = factor)
            );
        }
        // 용량은 결과마다 한 번만 읽는다
        let key = egui::Id::unique(("result_bytes", &result.id, &result.path));
        let bytes = ui.data(|d| d.get_temp::<u64>(key)).or_else(|| {
            let read = std::fs::metadata(result_path(&self.config.output_root, result))
                .ok()?
                .len();
            ui.data_mut(|d| d.insert_temp(key, read));
            Some(read)
        });
        if let Some(bytes) = bytes {
            size_text = format!("{size_text} · {}", file_size(bytes));
        }
        // 파일이 없으면 크기 대신 그 사실을 같은 자리에 적는다
        let gone = match result.status {
            Status::Linked => None,
            Status::Missing => Some(t!("editor.result.missing")),
            Status::Trashed => Some(t!("editor.result.trashed")),
        };
        let size_color = if gone.is_some() {
            widgets::warning_color(ui)
        } else {
            color
        };
        if let Some(gone) = gone {
            size_text = gone.trim().to_owned();
        }
        // 글자 크기와 배치는 가장 긴 업스케일 표시를 기준으로 정한다. 결과를 바꿔 볼 때 자리가 움직이지 않는다
        let longest = format!(
            "{} 8888x8888 · 88.8 MB",
            t!("result.upscaled_mark", factor = 4)
        );
        let width = ui.available_width();
        // 별과 글자는 칸 너비를 따라 끊김 없이 커지고 작아진다. 가장 큰 크기는 본문보다 1pt 작게(보조 정보),
        // 가장 작은 크기는 10pt다. 가장 작게 해도 별 옆에 못 놓으면 아래에 놓되 다시 키우지 않는다
        let (large, small) = (body.size - 1.0, 10.0_f32.min(body.size - 1.0));
        let lay = |text: &str, points: f32| {
            let font = egui::FontId::new(points, body.family.clone());
            ui.painter().layout_no_wrap(text.to_owned(), font, color)
        };
        let needed = |cell: f32, points: f32| {
            let widest = lay(&below_text, points)
                .size()
                .x
                .max(lay(&longest, points).size().x);
            cell * 5.0 + 4.0 + widest
        };
        let (narrowest, widest) = (needed(17.0, small), needed(24.0, large));
        // 다 들어가는 크기까지 바로 키우면 끝의 자석 구간에서만 바뀌어 보인다. 가장 좁은 칸의 크기에서
        // `GROWTH`만큼 넓어지는 동안 고르게 키운다
        const GROWTH: f32 = 140.0;
        let tightest = VIEWER_LEAST - 32.0;
        let fits =
            |width: f32| ((width - narrowest) / (widest - narrowest).max(1.0)).clamp(0.0, 1.0);
        let base = fits(tightest);
        let ramp = ((width - tightest) / GROWTH).clamp(0.0, 1.0);
        let part = fits(width).min(egui::lerp(base..=1.0, ramp));
        // 글꼴을 너무 잘게 만들지 않게 0.25pt 단위로 내린다
        let points = ((small + (large - small) * part) * 4.0).floor() / 4.0;
        let cell = egui::lerp(17.0..=24.0, part);
        let (size, below) = (lay(&size_text, points), lay(&below_text, points));
        // 옆과 아래 사이를 옮겨 갈 때도 서서히 움직인다
        let beside = crate::anim::flag(
            ui.ctx(),
            egui::Id::unique("result_figures_beside"),
            width >= narrowest,
            crate::anim::FAST,
        );
        let text_height = size.size().y + below.size().y + 2.0;
        // 옆에 놓을 때의 줄 높이는 가장 큰 글 기준으로 붙박는다. 크기가 바뀌어도 위의 그림이 따라 움직이지 않는다
        let row =
            (lay(&size_text, large).size().y + lay(&below_text, large).size().y + 2.0).max(24.0);
        let height = egui::lerp(cell + 2.0 + text_height..=row, beside);
        let (area, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
        let star_top = egui::lerp(area.top()..=area.center().y - cell / 2.0, beside);
        let spot = egui::Rect::from_min_size(
            egui::pos2(area.left(), star_top),
            egui::vec2(cell * 5.0, cell),
        );
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(spot)
                .id_salt("result_stars"),
        );
        if let Some(value) = widgets::stars_sized(&mut child, &result.id, result.rating, cell) {
            self.actions
                .push(Action::Rate(result.id.clone(), Some(value), None));
        }
        let top = egui::lerp(
            area.bottom() - text_height..=area.center().y - text_height / 2.0,
            beside,
        );
        let second = top + size.size().y + 2.0;
        let size_area =
            egui::Rect::from_min_size(egui::pos2(area.right() - size.size().x, top), size.size());
        ui.painter()
            .galley_with_override_text_color(size_area.min, size, size_color);
        ui.painter().galley(
            egui::pos2(area.right() - below.size().x, second),
            below,
            color,
        );
        size_area
    }

    /// 고른 결과 그림의 메뉴. 그림 위 「⋯」와 오른쪽 클릭이 같은 것을 연다.
    pub(crate) fn result_menu(
        &mut self,
        ui: &mut egui::Ui,
        work_id: &str,
        result: &ResultItem,
        draft: &mut Version,
    ) {
        let linked = result.status == Status::Linked;
        let mut pick: Option<Action> = None;
        if ui
            .add_enabled(linked, egui::Button::new(t!("editor.result.upscale")))
            .clicked()
        {
            pick = Some(Action::AskUpscale(result.id.clone()));
        }
        if ui
            .add_enabled(
                result.snapshot.is_some(),
                egui::Button::new(t!("editor.result.use_settings")),
            )
            .on_hover_text(t!("editor.result.use_settings.hint"))
            .clicked()
        {
            if let Some(snapshot) = &result.snapshot {
                let mut settings = snapshot.settings.clone();
                settings.seed = snapshot.seed;
                settings.seed_mode = SeedMode::Fixed;
                settings.batch_count = 1;
                draft.settings = Some(settings);
            }
            ui.close();
        }
        // 프롬프트 추출: 이 그림을 분석한 글을 새 테이크나 새 작품에 받는다. 분석·생성 중이거나
        // 분석 엔진이 준비되지 않았으면 조용히 비활성
        let idle =
            linked && self.analyzing.is_none() && self.batches.is_empty() && self.analysis_ready();
        ui.add_enabled_ui(idle, |ui| {
            ui.menu_button(t!("editor.result.extract"), |ui| {
                let path = result_path(&self.config.output_root, result);
                if ui.button(t!("editor.result.extract.take")).clicked() {
                    pick = Some(Action::ExtractPrompt(path.clone(), false));
                }
                if ui.button(t!("editor.result.extract.work")).clicked() {
                    pick = Some(Action::ExtractPrompt(path, true));
                }
            });
        });
        // 이 그림을 만든 설정을 레시피로 저장한다
        let settings = result.snapshot.as_ref().map(|s| s.settings.clone());
        let save = linked && settings.is_some();
        if ui
            .add_enabled(save, egui::Button::new(t!("recipes.save")))
            .clicked()
            && let Some(settings) = settings
        {
            let picture = result_path(&self.config.output_root, result);
            self.ask_save_recipe(settings, Some(picture));
            ui.close();
        }
        ui.separator();
        if ui.button(t!("editor.result.set_cover")).clicked() {
            pick = Some(Action::Cover(result.id.clone()));
        }
        // 그림 아래 단추 줄(업스케일·대표·폴더)과 같은 순서
        if ui
            .add_enabled(linked, egui::Button::new(t!("editor.result.reveal")))
            .clicked()
        {
            pick = Some(Action::Reveal(result_path(
                &self.config.output_root,
                result,
            )));
        }
        let adult = if result.adult {
            t!("editor.result.adult_off")
        } else {
            t!("editor.result.adult_on")
        };
        if ui.button(adult).clicked() {
            pick = Some(Action::Adult(result.id.clone(), !result.adult));
        }
        if ui.button(t!("editor.result.memo_open")).clicked() {
            // 이미지 메모 칸으로 커서를 옮긴다
            ui.ctx()
                .data_mut(|d| d.insert_temp(egui::Id::unique("focus_result_memo"), true));
            ui.close();
        }
        if let Some(action) = self.compare_menu(ui, work_id, result) {
            pick = Some(action);
        }
        ui.separator();
        if result.status == Status::Trashed && ui.button(t!("editor.result.restore")).clicked() {
            pick = Some(Action::Restore(result.id.clone()));
        }
        if ui.button(t!("editor.result.delete")).clicked() {
            pick = Some(Action::AskRemoveResult(result.id.clone()));
        }
        if let Some(action) = pick {
            self.actions.push(action);
            ui.close();
        }
    }

    fn prompt_panel(&mut self, ui: &mut egui::Ui, state: &mut EditorState) {
        // 블록을 이은 글과 같은 통글은 따로 쓴 글이 아니다
        if state.draft.own_override().is_none() {
            state.draft.positive_override = None;
        }
        let dirty = state.dirty();
        let rules = state
            .draft
            .settings
            .as_ref()
            .and_then(|s| self.profiles.iter().find(|p| p.id == s.profile))
            .map(|p| &p.prompt);
        let simple = rules.is_some_and(|r| !r.has_blocks());
        let negative = rules.is_some_and(|r| r.negative_supported);
        // 이미지에서 가져온 통글은 블록으로 나뉘지 않으므로 전체로 본다
        let whole = simple || self.config.whole_prompt || state.draft.positive_override.is_some();
        let mut items: Vec<(&'static str, u8)> = Vec::new();
        // 스타일·긍정·부정 세 칸으로 쓰는 프리셋은 블록 편집과 전체 편집을 나누지 않는다
        if !simple {
            items.extend([("mode", 0)]);
        }
        items.push(("copy", 2));
        // 「취소 저장」은 오른쪽 끝. 「취소」는 바뀐 것이 있을 때만 「저장」 왼쪽에 나타나 다른 단추가 움직이지 않는다.
        // 아주 좁으면 「저장」도 접는다(Ctrl+S는 그대로)
        if dirty {
            items.push(("revert", 3));
        }
        items.push(("save", 1));
        let right = 1 + usize::from(dirty);
        crate::widgets::overflow_row_split(ui, "prompt_head", &items, right, |ui, key, in_menu| {
            match key {
                "mode" => {
                    let mut mode = whole;
                    if crate::anim::choice(
                        ui,
                        "prompt_mode",
                        &mut mode,
                        &[
                            (false, t!("editor.prompt.blocks")),
                            (true, t!("editor.prompt.whole")),
                        ],
                    ) {
                        state.draft.switch_to_blocks();
                        self.set_whole_prompt(mode);
                    }
                }
                "save" => {
                    if ui
                        .add_enabled(dirty, egui::Button::new(t!("common.save")))
                        .on_hover_text(t!("editor.save.hint"))
                        .clicked()
                    {
                        self.actions.push(Action::SaveDraft);
                        if in_menu {
                            ui.close();
                        }
                    }
                }
                "revert" => {
                    if ui.button(t!("common.cancel")).clicked() {
                        state.discard_edits();
                        if in_menu {
                            ui.close();
                        }
                    }
                }
                _ => {
                    // 「⋯」 안에서는 옆으로 펼치는 꺾쇠가 저절로 붙으므로 아래 꺾쇠는 달지 않는다
                    let title = t!("editor.copy");
                    let contents = |ui: &mut egui::Ui| {
                        if ui.button(t!("editor.prompt.copy")).clicked() {
                            ui.ctx().copy_text(state.draft.render());
                            self.say(&t!("editor.prompt.copied"));
                            ui.close();
                        }
                        if ui.button(t!("editor.prompt.copy_final")).clicked() {
                            let prefix = state
                                .draft
                                .settings
                                .as_ref()
                                .and_then(|s| {
                                    self.profiles
                                        .iter()
                                        .find(|p| p.id == s.profile)
                                        .map(|p| p.automatic_prefix(&s.loras))
                                })
                                .unwrap_or_default();
                            ui.ctx()
                                .copy_text(format!("{prefix}{}", state.draft.render()));
                            self.say(&t!("editor.prompt.copied"));
                            ui.close();
                        }
                        let blocks_mode = state.draft.positive_override.is_none();
                        if ui
                            .add_enabled(
                                blocks_mode,
                                egui::Button::new(t!("editor.prompt.copy_json")),
                            )
                            .on_disabled_hover_text(t!("editor.prompt.blocks_only"))
                            .clicked()
                        {
                            let json = state.draft.structured_json();
                            let korean = has_hangul(&json);
                            ui.ctx().copy_text(json);
                            let done = if korean {
                                t!("editor.prompt.json_korean")
                            } else {
                                t!("editor.prompt.json_copied")
                            };
                            self.say(&done);
                            ui.close();
                        }
                    };
                    if in_menu {
                        ui.menu_button(title, contents);
                    } else {
                        let down =
                            egui::containers::menu::chevron_atom(std::f32::consts::TAU / 4.0, None);
                        ui.menu_button((title, down), contents);
                    }
                }
            }
        });
        ui.add_space(8.0);
        // 블록 ↔ 전체: 선택 알약이 가는 쪽에서 새 내용이 밀려 들어온다
        let to_whole = whole;
        let key = ui.make_persistent_id("prompt_mode_shown");
        let now = ui.input(|i| i.time);
        let (shown, since, of): (bool, f64, String) =
            ui.data(|d| d.get_temp(key))
                .unwrap_or((to_whole, now - 10.0, state.work.id.clone()));
        let since = if of != state.work.id {
            now - 10.0
        } else if shown != to_whole {
            now
        } else {
            since
        };
        ui.data_mut(|d| d.insert_temp(key, (to_whole, since, state.work.id.clone())));
        let entering = egui::emath::easing::cubic_out(
            ((now - since) as f32 / crate::anim::MOVE).clamp(0.0, 1.0),
        );
        let layer = ui.layer_id();
        let from = ui.ctx().graphics_mut(|g| g.entry(layer).next_idx());
        let opacity = ui.opacity();
        ui.multiply_opacity(entering);
        // 스크롤 막대는 판의 오른쪽 여백에 놓는다. 칸의 양옆 여백이 같아진다
        let width = ui.available_width();
        let mut room = ui.available_rect_before_wrap();
        room.max.x += PROMPT_MARGIN - 4.0;
        let mut column = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(room)
                .id_salt("prompt_column"),
        );
        egui::ScrollArea::vertical()
            .id_salt(("prompt_scroll", &state.work.id))
            .auto_shrink(false)
            .show(&mut column, |ui| {
                ui.set_max_width(width);
                // 분석이 남긴 경고(예: 좌우 표현 안내)는 조작에 지장이 없어 보여 주지 않는다. 글쓴이의 선택을 막는 느낌을 준다.
                if whole {
                    match self.whole_prompt(ui, &mut state.draft, &state.applied_style, negative) {
                        Some(StyleAction::Apply(entry)) => state.apply_style(&entry),
                        Some(StyleAction::Unset) => state.unset_style(),
                        Some(StyleAction::Reset) => state.reset_style(),
                        None => {}
                    }
                    self.final_preview(ui, &state.draft);
                    return;
                }
                // 블록 이름 칸의 너비는 가장 긴 이름에 맞춘다. 그 뒤의 아이콘과 배지가 줄마다 같은 자리에 선다
                let head_font = egui::TextStyle::Body.resolve(ui.style()).family;
                let head_column = BLOCK_LABELS
                    .iter()
                    .map(|(_, label)| {
                        ui.painter()
                            .layout_no_wrap(
                                t!(label),
                                egui::FontId::new(15.0, head_font.clone()),
                                egui::Color32::WHITE,
                            )
                            .size()
                            .x
                    })
                    .fold(0.0, f32::max)
                    + ui.spacing().icon_width
                    + ui.spacing().icon_spacing;
                let suggestions = style_suggestions(&state.draft);
                // 화면 순서는 보내는 순서와 같다: 스타일/매체·조명/색감이 맨 위
                let order: Vec<String> = state
                    .draft
                    .sending_order()
                    .into_iter()
                    .map(str::to_owned)
                    .collect();
                let style_edited = state.style_edited();
                let state_applied = &state.applied_style;
                let applied_texts = state.applied_style.as_ref().map(|a| a.texts.clone());
                let mut block_ui =
                    |ui: &mut egui::Ui, key: &str, mut style: Option<&mut StyleDraw<'_>>| {
                        // 블록마다 아이디 범위를 따로 둔다. 접히고 펼쳐지며 칸 수가 바뀌어도 아래 블록의 체크 표시가 깜빡이지 않는다
                        ui.push_id(("prompt_block", key), |ui| {
                            let suggestion = suggestions
                                .iter()
                                .find(|(k, _)| *k == key)
                                .map(|(_, t)| t.clone());
                            let block = state.draft.blocks.get_mut(key).expect("정해진 블록");
                            // 불러온 프리셋의 칸에는 「프리셋」, 고쳤으면 「프리셋 · 수정됨」 배지
                            let badge =
                                applied_texts
                                    .as_ref()
                                    .and_then(|t| t.get(key))
                                    .map(|preset| {
                                        if block.text() == preset {
                                            t!("editor.style.badge")
                                        } else {
                                            t!("editor.style.badge.edited")
                                        }
                                    });
                            let restorable = block.edited.is_some() && !block.auto.is_empty();
                            let suggested = suggestion
                                .as_ref()
                                .is_some_and(|text| *text != block.text());
                            let gap = ui.spacing().item_spacing.x;
                            let icon = ui.spacing().interact_size.y + gap;
                            // 배지가 선 자리: 이름 칸 + 아이콘 세 칸(분석 값·추천·프리셋 값으로)
                            let badge_at = head_column + gap + 3.0 * icon;
                            let badge_room = if applied_texts.is_some() {
                                ui.painter()
                                    .layout_no_wrap(
                                        t!("editor.style.badge.edited"),
                                        egui::TextStyle::Small.resolve(ui.style()),
                                        egui::Color32::WHITE,
                                    )
                                    .size()
                                    .x
                            } else {
                                0.0
                            };
                            ui.horizontal(|ui| {
                                let left = ui.cursor().left();
                                let check = crate::anim::checkbox(
                                    ui,
                                    &mut block.enabled,
                                    crate::look::heading(block_label(key), 15.0),
                                );
                                ui.add_space((head_column - check.rect.width()).max(0.0));
                                // 직접 쓴 블록에는 분석 값이 없다. 이 단추가 보이면 누르는 순간 글이 지워진다
                                if restorable
                                    && widgets::glyph_icon(
                                        ui,
                                        &format!("{}\n{}", t!("editor.block.restore"), block.auto),
                                        widgets::paint_document,
                                    )
                                {
                                    block.edited = None;
                                }
                                if let Some(text) = &suggestion
                                    && suggested
                                    && widgets::glyph_icon(
                                        ui,
                                        &format!("{}\n{text}", t!("editor.block.suggestion")),
                                        widgets::paint_bulb,
                                    )
                                {
                                    block.edited = Some(text.clone());
                                    block.origin = BlockOrigin::StyleAnalysis;
                                }
                                if let Some(style) = style.as_mut() {
                                    style(ui, StylePart::Reset);
                                }
                                let badge_label = |ui: &mut egui::Ui, text: String| {
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(text)
                                                .small()
                                                .color(crate::theme::accent()),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                };
                                let skip = badge_at - (ui.cursor().left() - left);
                                if let Some(style) = style.as_mut() {
                                    // 프리셋 상자는 줄의 오른쪽 끝. 배지 자리는 먼저 남겨 둔다
                                    ui.add_space(skip.max(0.0));
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            ui.set_max_width(ui.available_width());
                                            ui.data_mut(|d| {
                                                d.insert_temp(style_tail_id(), badge_room + gap)
                                            });
                                            style(ui, StylePart::Preset);
                                            ui.with_layout(
                                                egui::Layout::left_to_right(egui::Align::Center),
                                                |ui| {
                                                    if let Some(badge) = badge {
                                                        badge_label(ui, badge);
                                                    }
                                                },
                                            );
                                        },
                                    );
                                } else if let Some(badge) = badge {
                                    ui.add_space(skip.max(0.0));
                                    badge_label(ui, badge);
                                }
                            });
                            let mut text = block.text().to_owned();
                            // 체크를 풀면 아래 칸이 부드럽게 접히고, 한 줄짜리 비활성 글이 올라온다. 체크하면 반대로
                            let fold_id = format!("block_body_{key}");
                            let rows = if text.is_empty() { 1 } else { 2 };
                            // 접힌 칸에는 첫 줄만 흐리게 남는다. 칸 하나가 높이만 바뀌며 자리를 지킨다
                            let first = text
                                .lines()
                                .find(|l| !l.trim().is_empty())
                                .map(str::to_owned);
                            let line = ui.text_style_height(&egui::TextStyle::Body);
                            let mut changed = false;
                            crate::anim::unfold_peek(
                                ui,
                                &fold_id,
                                block.enabled,
                                if first.is_some() { line } else { 0.0 },
                                |ui| {
                                    changed = crate::anim::growing_text(ui, key, &mut text, rows)
                                        .changed();
                                },
                                folded_peek(first),
                            );
                            if changed {
                                block.edited = (text != block.auto).then_some(text.clone());
                            }
                        });
                    };
                // 스타일/매체와 조명/색감은 한 묶음: 왼쪽에 강조 띠를 두고, 스타일 프리셋 단추도 이 안에 둔다
                let (group, rest): (Vec<String>, Vec<String>) = order
                    .into_iter()
                    .partition(|key| key == STYLE_BLOCK || key == LIGHTING_BLOCK);
                let mut style_action: Option<StyleAction> = None;
                if !group.is_empty() {
                    outlined(ui, |ui| {
                        for key in &group {
                            if key == STYLE_BLOCK {
                                let mut header = |ui: &mut egui::Ui, part: StylePart| {
                                    let done = match part {
                                        StylePart::Reset => style_reset(ui, style_edited),
                                        StylePart::Preset => self.style_header(ui, state_applied),
                                    };
                                    style_action = done.or(style_action.take());
                                };
                                block_ui(ui, key, Some(&mut header));
                            } else {
                                block_ui(ui, key, None);
                            }
                        }
                    });
                    ui.add_space(6.0);
                }
                if !rest.is_empty() {
                    outlined(ui, |ui| {
                        for key in &rest {
                            block_ui(ui, key, None);
                        }
                    });
                }
                if negative {
                    ui.add_space(6.0);
                    negative_prompt(ui, &mut state.draft);
                }
                match style_action {
                    Some(StyleAction::Apply(entry)) => state.apply_style(&entry),
                    Some(StyleAction::Unset) => state.unset_style(),
                    Some(StyleAction::Reset) => state.reset_style(),
                    None => {}
                }
                self.final_preview(ui, &state.draft);
            });
        ui.set_opacity(opacity);
        if entering < 1.0 {
            ui.ctx().request_repaint();
            let way = if to_whole { 1.0 } else { -1.0 };
            let moved = egui::emath::TSTransform::from_translation(egui::vec2(
                way * 24.0 * (1.0 - entering),
                0.0,
            ));
            ui.ctx().graphics_mut(|g| {
                let list = g.entry(layer);
                let end = list.next_idx();
                list.transform_range(from, end, moved);
            });
        }
    }

    /// 「스타일·매체」 줄 오른쪽 끝의 프리셋 상자(이름, ▾). 누르면 프리셋 창이 열리고,
    /// 불러온 프리셋이 있으면 상자 안의 ×로 해제한다. 고르거나 해제했으면 그 동작을 돌려준다.
    fn style_header(
        &mut self,
        ui: &mut egui::Ui,
        applied: &Option<AppliedStyle>,
    ) -> Option<StyleAction> {
        const NAME: f32 = 200.0;
        let mut action = None;
        // 같은 줄에 남겨 둘 너비(머리줄을 부른 쪽이 적어 둔다)
        let tail: f32 = ui
            .data_mut(|d| d.remove_temp(style_tail_id()))
            .unwrap_or(0.0);
        let name = applied
            .as_ref()
            .map_or_else(|| t!("editor.style.pick"), |a| a.name.clone());
        let side = ui.spacing().interact_size.y;
        let pad = ui.spacing().button_padding.x;
        let close = if applied.is_some() { side } else { 0.0 };
        // 이름 뒤에 아래를 가리키는 꺾쇠 한 칸
        let chevron = 16.0;
        let gap = ui.spacing().item_spacing.x;
        let room = ui.available_width() - tail - chevron - pad * 2.0 - close - gap;
        // 모자라면 이름을 비우고 꺾쇠만 남긴다(배지·단추가 겹치지 않게)
        let name_room = if room < 24.0 { 0.0 } else { room.min(NAME) };
        let font = egui::TextStyle::Button.resolve(ui.style());
        let shown = if name_room > 0.0 {
            name.clone()
        } else {
            String::new()
        };
        let mut job =
            egui::text::LayoutJob::simple_singleline(shown, font, ui.visuals().text_color());
        job.wrap = egui::text::TextWrapping::truncate_at_width(name_room);
        let galley = ui.painter().layout_job(job);
        let name_width = galley.size().x;
        let (rect, button) = ui.allocate_exact_size(
            egui::vec2(galley.size().x + chevron + pad * 2.0 + close, side),
            egui::Sense::click(),
        );
        let look = ui.style().interact(&button);
        let lift = egui::tv::begin(ui);
        // 직접 그리는 상자라 다른 단추와 같은 유리 바탕을 스스로 칠한다
        ui.painter().rect(
            rect,
            look.corner_radius,
            crate::glass::BUTTON,
            look.bg_stroke,
            egui::StrokeKind::Inside,
        );
        let chevron_at = egui::pos2(
            rect.left() + pad + galley.size().x + chevron / 2.0 + 2.0,
            rect.center().y,
        );
        ui.painter().galley(
            egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0),
            galley,
            look.text_color(),
        );
        ui.painter().add(egui::containers::menu::chevron_shape(
            egui::Rect::from_center_size(chevron_at, egui::Vec2::splat(14.0)),
            std::f32::consts::TAU / 4.0,
            look.text_color(),
        ));
        // 상자보다 뒤에 등록해야 ×를 눌렀을 때 프리셋 창이 함께 열리지 않는다
        if applied.is_some() {
            let area =
                egui::Rect::from_min_max(egui::pos2(rect.right() - side, rect.top()), rect.max);
            let cross = ui
                .interact(area, button.id.with("unset"), egui::Sense::click())
                .on_hover_text(t!("editor.style.unset"));
            let color = if cross.hovered() {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().weak_text_color()
            };
            ui.painter().text(
                area.center(),
                egui::Align2::CENTER_CENTER,
                "×",
                egui::FontId::proportional(15.0),
                color,
            );
            if cross.clicked() {
                action = Some(StyleAction::Unset);
            }
        }
        if let Some(lift) = lift {
            egui::tv::end(ui, lift, &button, look.corner_radius);
        }
        // 창은 상자 전체가 아니라 이름 글자의 가운데에서 자란다
        egui::tv::origin_hint(
            ui.ctx(),
            egui::Popup::default_response_id(&button),
            egui::pos2(rect.left() + pad + name_width / 2.0, rect.center().y),
        );
        let popup_id = button.id.with("style_popup");
        if button.clicked() {
            self.style_choices = atelier_core::styles::library(&self.library.root);
        }
        if let Some(entry) =
            self.style_popup(&button, popup_id, applied.as_ref().map(|a| a.id.as_str()))
        {
            action = Some(StyleAction::Apply(Box::new(entry)));
        }
        action
    }

    /// 프리셋 창: 왼쪽 분류, 가운데 검색과 카드 격자, 오른쪽에 올리거나 고른 프리셋의 큰 그림과 글.
    /// 카드를 올리면 눈 아이콘이 떠서 목록에서 숨길 수 있다. 고른 프리셋을 돌려준다.
    fn style_popup(
        &mut self,
        button: &egui::Response,
        popup_id: egui::Id,
        current: Option<&str>,
    ) -> Option<atelier_core::styles::Entry> {
        const SIDE: f32 = 96.0;
        const ABOUT: f32 = 220.0;
        const GAP: f32 = 8.0;
        // 카드는 가로 4장 × 세로 3줄이 남는 자리 없이 들어간다. 창의 크기가 이 값에서 나온다
        const COLUMNS: usize = 4;
        const CARD: egui::Vec2 = egui::vec2(100.0, 118.0);
        const BETWEEN: f32 = 6.0;
        const PICTURE: f32 = 92.0;
        const ROWS: f32 = CARD.y * 3.0 + BETWEEN * 2.0;
        let style = button.ctx.global_style();
        let line = style.spacing.interact_size.y;
        let head = line + style.spacing.item_spacing.y;
        let cards = CARD.x * COLUMNS as f32 + BETWEEN * (COLUMNS - 1) as f32;
        let grid = cards + style.spacing.scroll.allocated_width();
        let height = head + ROWS;
        let mut chosen = None;
        let show_id = popup_id.with("show_hidden");
        egui::Popup::menu(button)
            .width(SIDE + grid + ABOUT + GAP * 2.0)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                // 열릴 때 위에서 살짝 내려오며 나타난다
                // 메뉴의 납작한 단추 대신 화면과 같은 단추를 쓴다
                let normal = ui.ctx().global_style();
                ui.set_style(normal);
                let hidden = self.config.hidden_styles.clone();
                let mut show_hidden: bool = ui.ctx().data(|d| d.get_temp(show_id)).unwrap_or(false);
                let search_id = popup_id.with("search");
                let mut query: String =
                    ui.ctx().data(|d| d.get_temp(search_id)).unwrap_or_default();
                let category_id = popup_id.with("category");
                // 빈 글은 전체
                let mut category: String = ui
                    .ctx()
                    .data(|d| d.get_temp(category_id))
                    .unwrap_or_default();
                let hover_id = popup_id.with("hover");
                let mut pointed: Option<String> = ui.ctx().data(|d| d.get_temp(hover_id));
                let entries = self.style_choices.clone();
                let column = egui::Layout::top_down(egui::Align::Min);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = GAP;
                    ui.allocate_ui_with_layout(egui::vec2(SIDE, height), column, |ui| {
                        ui.set_width(SIDE);
                        let mut tabs = crate::anim::Tabs::begin(ui, "style_categories");
                        for name in std::iter::once("").chain(atelier_core::styles::CATEGORIES) {
                            let label = if name.is_empty() {
                                t!("style.category.every")
                            } else {
                                atelier_core::i18n::text(&format!("style.category.{name}"), &[])
                            };
                            if tabs.tab_min(ui, category == name, &label, SIDE) {
                                category = name.to_owned();
                            }
                        }
                        tabs.finish(ui);
                    });
                    ui.allocate_ui_with_layout(egui::vec2(grid, height), column, |ui| {
                        ui.set_width(grid);
                        ui.horizontal(|ui| {
                            let eye = 24.0;
                            ui.add_sized(
                                [
                                    cards - eye - ui.spacing().item_spacing.x,
                                    ui.spacing().interact_size.y,
                                ],
                                crate::look::search(&mut query),
                            );
                            // 숨긴 프리셋을 함께 보거나 가린다. 숨긴 것이 없으면 흐리게 둔다
                            let (rect, response) =
                                ui.allocate_exact_size(egui::vec2(eye, eye), egui::Sense::click());
                            let color = if !hidden.is_empty() && (response.hovered() || show_hidden)
                            {
                                ui.visuals().strong_text_color()
                            } else {
                                ui.visuals().weak_text_color()
                            };
                            widgets::paint_eye(ui.painter(), rect, !show_hidden, color);
                            if response.clicked() && !hidden.is_empty() {
                                show_hidden = !show_hidden;
                            }
                        });
                        let needle = query.trim().to_lowercase();
                        egui::ScrollArea::vertical()
                            .id_salt(("style_grid", &category))
                            .auto_shrink(false)
                            .max_height(ROWS)
                            .show(ui, |ui| {
                                let found: Vec<_> = entries
                                    .iter()
                                    .filter(|e| show_hidden || !hidden.contains(&e.style.id))
                                    .filter(|e| {
                                        category.is_empty() || e.style.category() == category
                                    })
                                    .filter(|e| {
                                        needle.is_empty()
                                            || e.style.name.to_lowercase().contains(&needle)
                                            || e.style
                                                .blocks
                                                .values()
                                                .any(|b| b.text.to_lowercase().contains(&needle))
                                    })
                                    .collect();
                                ui.spacing_mut().item_spacing.y = BETWEEN;
                                // 방향키·WASD로 카드를 옮기고 Enter로 적용한다(검색 칸에 쓰는 중에는 글자다)
                                let nav = crate::keys::read(ui.ctx());
                                let at = found.iter().position(|e| {
                                    Some(&e.style.id)
                                        == pointed.as_ref().or(current.map(str::to_owned).as_ref())
                                });
                                let moving = nav.moving();
                                if nav.escape {
                                    ui.close();
                                }
                                // 창에는 카드가 세 줄 보인다
                                let next = crate::keys::in_grid(at, nav, COLUMNS, found.len(), 3);
                                if let Some(entry) = next.filter(|_| moving).map(|n| found[n]) {
                                    pointed = Some(entry.style.id.clone());
                                }
                                if let Some(entry) = at.filter(|_| nav.enter).map(|n| found[n]) {
                                    chosen = Some(entry.clone());
                                    ui.close();
                                }
                                for line in found.chunks(COLUMNS) {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = BETWEEN;
                                        for &entry in line {
                                            let is_hidden = hidden.contains(&entry.style.id);
                                            let (rect, response) =
                                                ui.allocate_exact_size(CARD, egui::Sense::click());
                                            if current == Some(entry.style.id.as_str()) {
                                                ui.painter().rect_filled(
                                                    rect,
                                                    crate::theme::radius(),
                                                    crate::anim::connected_fill(ui),
                                                );
                                            } else if pointed.as_deref()
                                                == Some(entry.style.id.as_str())
                                            {
                                                // 마우스를 올린 것과 키보드로 옮겨 온 것은 같은 바탕이다
                                                ui.painter().rect_filled(
                                                    rect,
                                                    crate::theme::radius(),
                                                    ui.visuals().widgets.hovered.weak_bg_fill,
                                                );
                                            }
                                            if moving
                                                && pointed.as_deref()
                                                    == Some(entry.style.id.as_str())
                                            {
                                                response.scroll_to_me(None);
                                            }
                                            let picture = egui::Rect::from_min_size(
                                                rect.min + egui::vec2(4.0, 4.0),
                                                egui::Vec2::splat(PICTURE),
                                            );
                                            if let Some(path) = &entry.picture {
                                                crate::thumbs::paint(
                                                    ui,
                                                    &mut self.images,
                                                    path,
                                                    128,
                                                    picture,
                                                );
                                            } else {
                                                ui.painter().rect_filled(
                                                    picture,
                                                    crate::theme::radius(),
                                                    ui.visuals().extreme_bg_color,
                                                );
                                            }
                                            let color = if is_hidden {
                                                ui.visuals().weak_text_color()
                                            } else {
                                                ui.visuals().text_color()
                                            };
                                            let mut job = egui::text::LayoutJob::simple_singleline(
                                                entry.style.name.clone(),
                                                crate::look::note_font(ui),
                                                color,
                                            );
                                            job.wrap = egui::text::TextWrapping::truncate_at_width(
                                                PICTURE,
                                            );
                                            let galley = ui.painter().layout_job(job);
                                            ui.painter().galley(
                                                egui::pos2(
                                                    rect.center().x - galley.size().x / 2.0,
                                                    rect.bottom() - 20.0,
                                                ),
                                                galley,
                                                color,
                                            );
                                            // 눈 아이콘: 숨긴 것은 늘 감은 눈, 나머지는 올렸을 때만
                                            let eye_rect = egui::Rect::from_min_size(
                                                picture.right_top() + egui::vec2(-26.0, 2.0),
                                                egui::vec2(24.0, 22.0),
                                            );
                                            let eye = ui.interact(
                                                eye_rect,
                                                response.id.with("eye"),
                                                egui::Sense::click(),
                                            );
                                            if response.hovered() || eye.hovered() {
                                                pointed = Some(entry.style.id.clone());
                                            }
                                            if is_hidden || response.hovered() || eye.hovered() {
                                                ui.painter().rect_filled(
                                                    eye_rect,
                                                    crate::theme::radius(),
                                                    egui::Color32::from_black_alpha(150),
                                                );
                                                widgets::paint_eye(
                                                    ui.painter(),
                                                    eye_rect,
                                                    is_hidden,
                                                    egui::Color32::WHITE,
                                                );
                                            }
                                            if eye.clicked() {
                                                self.set_style_hidden(&entry.style.id, !is_hidden);
                                            } else if response.clicked() {
                                                chosen = Some(entry.clone());
                                                ui.close();
                                            }
                                        }
                                    });
                                }
                            });
                    });
                    ui.allocate_ui_with_layout(egui::vec2(ABOUT, height), column, |ui| {
                        ui.set_width(ABOUT);
                        let find = |id: Option<&str>| {
                            entries.iter().find(|e| Some(e.style.id.as_str()) == id)
                        };
                        let Some(entry) = find(pointed.as_deref())
                            .or_else(|| find(current))
                            .or_else(|| entries.first())
                        else {
                            return;
                        };
                        // 큰 그림의 위는 첫 줄 썸네일의 위와 맞춘다(카드 안 여백 4 포함)
                        ui.add_space(head + 4.0);
                        let (picture, _) =
                            ui.allocate_exact_size(egui::vec2(ABOUT, ABOUT), egui::Sense::hover());
                        if let Some(path) = &entry.picture {
                            crate::thumbs::paint(ui, &mut self.images, path, 512, picture);
                        } else {
                            ui.painter().rect_filled(
                                picture,
                                crate::theme::radius(),
                                ui.visuals().extreme_bg_color,
                            );
                        }
                        ui.strong(&entry.style.name);
                        egui::ScrollArea::vertical()
                            .id_salt(("style_about", &entry.style.id))
                            .show(ui, |ui| {
                                let text: Vec<&str> = [STYLE_BLOCK, LIGHTING_BLOCK]
                                    .iter()
                                    .filter_map(|name| entry.style.blocks.get(*name))
                                    .map(|b| b.text.as_str())
                                    .filter(|t| !t.trim().is_empty())
                                    .collect();
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(text.join(" "))
                                            .font(crate::look::note_font(ui)),
                                    )
                                    .wrap(),
                                );
                            });
                    });
                });
                ui.ctx().data_mut(|d| {
                    d.insert_temp(show_id, show_hidden);
                    d.insert_temp(search_id, query);
                    d.insert_temp(category_id, category);
                    if let Some(id) = pointed {
                        d.insert_temp(hover_id, id);
                    }
                });
                ui.separator();
                // 아래: 저장은 왼쪽, 관리는 오른쪽
                ui.horizontal(|ui| {
                    if ui.button(t!("editor.style.save")).clicked() {
                        self.actions.push(Action::Open(Modal::save_style()));
                        ui.close();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(t!("editor.style.manage")).clicked() {
                            self.actions
                                .push(Action::ManageStyles(current.map(str::to_owned)));
                            ui.close();
                        }
                    });
                });
            });
        chosen
    }

    fn set_whole_prompt(&mut self, whole: bool) {
        self.config.whole_prompt = whole;
        if let Some(options) = self.options.as_mut() {
            options.config.whole_prompt = whole;
        }
        if let Err(error) = self.config.save(&self.library.root) {
            self.problem(error.to_string());
        }
    }

    /// 「전체 편집」: 프리셋의 글이 들어가는 스타일 칸과 나머지 프롬프트 칸. 부정 프롬프트를 쓰는 프리셋은 그 칸이 더 있다.
    /// 저장은 블록 그대로 두고 화면에서만 합쳐 보여 준다. 칸을 고치면 합친 글이 앞 블록에 담긴다.
    fn whole_prompt(
        &mut self,
        ui: &mut egui::Ui,
        draft: &mut Version,
        applied: &Option<AppliedStyle>,
        negative: bool,
    ) -> Option<StyleAction> {
        const STYLE: [&str; 2] = [STYLE_BLOCK, LIGHTING_BLOCK];
        let mut style_action: Option<StyleAction> = None;
        // 통글(이미지에서 가져온 글)은 칸을 고치는 순간 블록으로 바꾼다. 그때까지 보내지 않는 스타일 글은 보이지 않는다
        let imported = draft.positive_override.clone();
        // 두 칸의 분석 원문 단추가 같은 자리에 서도록 스타일 머리줄의 체크+이름 너비를 잰다
        let mut head_column = 0.0;
        outlined(ui, |ui| {
            let (was, mut text) = draft.joined(&STYLE);
            if imported.is_some() {
                text.clear();
            }
            let edited = applied.as_ref().is_some_and(|a| {
                atelier_core::model::join_texts(
                    STYLE
                        .iter()
                        .filter_map(|k| a.texts.get(*k))
                        .map(String::as_str),
                ) != text
            });
            let mut on = was;
            ui.horizontal(|ui| {
                head_column = crate::anim::checkbox(
                    ui,
                    &mut on,
                    crate::look::heading(block_label(STYLE_BLOCK), 15.0),
                )
                .rect
                .width();
                restore_button(ui, draft, &STYLE);
                let reset = style_reset(ui, edited);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    style_action = self.style_header(ui, applied).or(reset);
                });
            });
            if on != was {
                for name in STYLE {
                    if let Some(block) = draft.blocks.get_mut(name) {
                        block.enabled = on;
                    }
                }
            }
            let first = text
                .lines()
                .find(|l| !l.trim().is_empty())
                .map(str::to_owned);
            let line = ui.text_style_height(&egui::TextStyle::Body);
            let mut changed = false;
            // 체크를 풀면 아래 칸이 접히고 첫 줄만 흐리게 남는다(블록 편집과 같은 동작)
            crate::anim::unfold_peek(
                ui,
                "simple_style_body",
                on,
                if first.is_some() { line } else { 0.0 },
                |ui| {
                    changed = crate::anim::growing_text(ui, "simple_style", &mut text, 2).changed();
                },
                folded_peek(first),
            );
            if changed {
                draft.switch_to_blocks();
                draft.set_joined(&STYLE, text);
            }
        });
        ui.add_space(6.0);
        outlined(ui, |ui| {
            let names: Vec<String> = draft
                .sending_order()
                .into_iter()
                .filter(|n| !STYLE.contains(n))
                .map(str::to_owned)
                .collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            ui.horizontal(|ui| {
                let title = ui.label(crate::look::heading(
                    if negative {
                        t!("editor.positive")
                    } else {
                        t!("editor.prompt")
                    },
                    15.0,
                ));
                ui.add_space((head_column - title.rect.width()).max(0.0));
                restore_button(ui, draft, &names);
            });
            let (on, joined) = draft.joined(&names);
            let mut text = match draft.positive_override.clone() {
                Some(whole) => whole,
                None => {
                    if on {
                        joined
                    } else {
                        String::new()
                    }
                }
            };
            if crate::anim::growing_text_hint(
                ui,
                "simple_positive",
                &mut text,
                6,
                &t!("editor.prompt.hint"),
            )
            .changed()
            {
                draft.switch_to_blocks();
                // 모두 꺼져 있었으면 주제 블록을 켜서 담는다
                if !draft.joined(&names).0 {
                    draft.blocks.subject.enabled = true;
                }
                draft.set_joined(&names, text);
            }
        });
        if negative {
            ui.add_space(6.0);
            negative_prompt(ui, draft);
        }
        style_action
    }

    /// 실제로 보내는 글. 자동으로 붙는 접두어와 트리거 문구는 흐리게 보여 준다.
    /// 보낼 글: 번역을 켰고 저장해 둔 번역이 있으면 그것. 파일은 1초에 한 번만 읽는다
    fn shown_prompt(&self, ctx: &egui::Context, text: &str) -> String {
        use atelier_core::translate;
        if !self.config.translate || !translate::needed(text) {
            return text.to_owned();
        }
        let id = egui::Id::unique(("translated", text));
        let now = ctx.input(|i| i.time);
        if let Some((at, shown)) = ctx.data(|d| d.get_temp::<(f64, String)>(id))
            && now - at < 1.0
        {
            return shown;
        }
        let shown = translate::cached(&self.library.root, text).unwrap_or_else(|| text.to_owned());
        ctx.data_mut(|d| d.insert_temp(id, (now, shown.clone())));
        shown
    }

    fn final_preview(&mut self, ui: &mut egui::Ui, draft: &Version) {
        let profile = draft
            .settings
            .as_ref()
            .and_then(|s| self.profiles.iter().find(|p| p.id == s.profile));
        let prefix = match (profile, &draft.settings) {
            (Some(profile), Some(settings)) => profile.automatic_prefix(&settings.loras),
            _ => String::new(),
        };
        // 번역을 켰으면 저장해 둔 번역을 보인다(여기서 번역을 시키지는 않는다)
        let negative = self.shown_prompt(ui.ctx(), &draft.negative);
        let negative = profile
            .map(|p| p.final_negative(&negative))
            .unwrap_or_default();
        let body = self.shown_prompt(ui.ctx(), &draft.render());
        ui.add_space(6.0);
        ui.separator();
        // 접어 두었다가 필요할 때 펴 본다. 꺾쇠가 돌고 내용 높이가 부드럽게 변한다.
        let fold =
            egui::CollapsingHeader::new(egui::RichText::new(t!("editor.prompt.preview")).strong())
                .id_salt("final_preview")
                .default_open(false)
                .show_unindented(ui, |ui| {
                    let font = egui::TextStyle::Body.resolve(ui.style());
                    let frame = egui::Frame::new()
                        .fill(crate::look::palette(ui).field)
                        .corner_radius(crate::look::control_radius())
                        .inner_margin(12.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            let mut job = egui::text::LayoutJob::default();
                            job.wrap.max_width = ui.available_width();
                            job.append(
                                &prefix,
                                0.0,
                                egui::TextFormat::simple(
                                    font.clone(),
                                    ui.visuals().weak_text_color(),
                                ),
                            );
                            job.append(
                                &body,
                                0.0,
                                egui::TextFormat::simple(font, ui.visuals().text_color()),
                            );
                            // 글이 둘이면 이름을 붙여 가른다
                            let two = !negative.is_empty();
                            let positive = ui
                                .scope(|ui| {
                                    ui.set_width(ui.available_width());
                                    if two {
                                        ui.label(egui::RichText::new(t!("editor.positive")).weak());
                                    }
                                    ui.add(egui::Label::new(job).selectable(false));
                                })
                                .response
                                .rect;
                            let other = two.then(|| {
                                ui.add_space(8.0);
                                ui.scope(|ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(egui::RichText::new(t!("editor.negative")).weak());
                                    ui.add(
                                        egui::Label::new(negative.clone()).wrap().selectable(false),
                                    );
                                })
                                .response
                                .rect
                            });
                            (positive, other)
                        });
                    // 글자 위에서도 커서는 화살표로 고정한다(복사는 아이콘으로)
                    if ui.rect_contains_pointer(frame.response.rect) {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Default);
                    }
                    // 마우스를 올린 글의 오른쪽 위에서 복사 아이콘이 내려온다
                    let (positive, other) = frame.inner;
                    let reach = egui::vec2(8.0, 8.0);
                    if crate::anim::copy_icon(
                        ui,
                        positive.expand2(reach),
                        ui.scope_id().with("preview_copy"),
                    ) {
                        ui.ctx().copy_text(format!("{prefix}{body}"));
                    }
                    if let Some(area) = other
                        && crate::anim::copy_icon(
                            ui,
                            area.expand2(reach),
                            ui.scope_id().with("preview_copy_negative"),
                        )
                    {
                        ui.ctx().copy_text(negative.clone());
                    }
                });
        fold.header_response
            .on_hover_text(t!("editor.prompt.preview.help"));
    }
    /// 지금 생성할 수 없는 까닭. 생성 단추와 단축키가 함께 쓴다.
    pub fn generate_blocker(&self, state: &EditorState) -> Option<String> {
        // 업스케일을 켰는데 모델이 없다고 확인되면 생성하지 않는다
        let upscale_ready = state
            .draft
            .settings
            .as_ref()
            .and_then(|s| s.upscale.as_ref())
            .and_then(|u| self.lists.upscale_missing.get(&u.method))
            .is_none_or(Vec::is_empty);
        if !upscale_ready {
            return Some(t!("editor.generate.no_upscale_model"));
        }
        let ready = state.draft.settings.is_some()
            && !state.draft.render().trim().is_empty()
            && self.analyzing.is_none();
        if !ready {
            return Some(t!("editor.generate.disabled"));
        }
        // 이유를 말하지 않는다(빈 글): 안내 문구를 늘리지 않으려고 단추만 조용히 막는다.
        // 고정·증가 시드는 생성할 때마다 같은 값을 쓴다. 같은 글·설정으로 이미 만들었거나 만드는 중인 시드뿐이면
        // 같은 그림만 또 나오므로 막는다. 매번 새 값을 뽑는 무작위 시드만 예외다.
        let settings = state.draft.settings.as_ref()?;
        if settings.seed_mode == SeedMode::Random {
            return None;
        }
        // 보낸 요청이 아직 대기열에 적히기 전이면 무엇을 만드는지 모르니 기다린다
        if self
            .batches
            .get(&state.work.id)
            .is_some_and(|b| b.prompt_ids.is_empty())
        {
            return Some(String::new());
        }
        let used = self.used_seeds(state);
        let planned = atelier_core::results::seeds(settings, None).ok()?;
        planned
            .iter()
            .all(|seed| used.contains(seed))
            .then(String::new)
    }

    /// 지금 글·설정(시드·시드 방식·장수는 빼고)과 같은 테이크에서 이미 만들었거나 만드는 중인 시드.
    /// 버린 결과의 시드는 다시 만들 수 있게 넣지 않는다.
    pub fn used_seeds(&self, state: &EditorState) -> std::collections::HashSet<u64> {
        // 저장된 테이크 중 지금 글·설정과 같은 것만 본다. 편집 중인 테이크라도 LoRA 강도처럼
        // 생성에 쓰는 값을 고쳤으면 그 테이크의 결과는 다른 그림이라 시드를 막지 않는다
        let wanted = image_content(&state.draft);
        let same: std::collections::HashSet<&str> = state
            .work
            .versions
            .iter()
            .filter(|v| image_content(v) == wanted)
            .map(|v| v.id.as_str())
            .collect();
        let mut used: std::collections::HashSet<u64> = state
            .work
            .versions
            .iter()
            .filter(|v| same.contains(v.id.as_str()))
            .flat_map(|v| v.results.iter())
            .filter(|r| r.status != atelier_core::model::Status::Trashed)
            .filter_map(|r| r.snapshot.as_ref().map(|s| s.seed))
            .collect();
        if let Ok(jobs) = atelier_core::results::pending_jobs(&self.library, &state.work.id) {
            used.extend(
                jobs.iter()
                    .filter(|j| j.upscale.is_none() && same.contains(j.version_id.as_str()))
                    .filter_map(|j| j.snapshot.as_ref().map(|s| s.seed)),
            );
        }
        used
    }

    fn settings_panel(&mut self, ui: &mut egui::Ui, state: &mut EditorState) {
        let generating = self.generating(&state.work.id);
        let last_seed = state.last_used_seed();
        // 생성 단추는 설정 묶음 위에 뜬 유리 막대다. 묶음은 그 아래로 지나가며 비친다
        let area = ui.available_rect_before_wrap();
        let bar_key = ui.make_persistent_id("generate_bar_height");
        let bar_height: f32 = ui.data(|d| d.get_temp(bar_key)).unwrap_or(GENERATE_ROW);
        // 생성 단추 줄과 진행 막대가 덮은 자리
        let cover = egui::Rect::from_min_max(
            egui::pos2(area.left(), area.bottom() - bar_height),
            area.max,
        );
        egui::ScrollArea::vertical()
            .id_salt(("settings_scroll", &state.work.id))
            .auto_shrink(false)
            .show(ui, |ui| {
                egui::tv::set_covered(ui.ctx(), Some((ui.layer_id(), cover)));
                widgets::form(ui, "settings", |ui| {
                    // 스크롤 막대가 입력 칸의 오른쪽 끝을 덮지 않게 자리를 남긴다
                    ui.set_max_width(ui.available_width() - 8.0);
                    // 「생성」 머리줄이 처음 화면에서 버튼에 잘리지 않게 줄 사이를 좁힌다
                    let gap = ui.spacing().item_spacing.y;
                    ui.spacing_mut().item_spacing.y = (gap - 3.0).max(2.0);
                    // 묶음을 접어도 입력 칸의 너비가 바뀌지 않게, 안 보이는 이름의 자리도 잡아 둔다
                    for label in [
                        t!("editor.preset.label"),
                        t!("editor.model"),
                        t!("editor.lora"),
                        t!("editor.ratio"),
                        t!("editor.megapixels"),
                        t!("editor.width"),
                        t!("editor.steps"),
                        t!("editor.sampler"),
                        t!("editor.scheduler"),
                        t!("editor.clip_skip"),
                        t!("editor.batch"),
                        t!("editor.seed"),
                    ] {
                        widgets::reserve_label(ui, &label);
                    }
                    let notes = state
                        .draft
                        .settings
                        .as_ref()
                        .and_then(|s| self.profiles.iter().find(|p| p.id == s.profile))
                        .map(widgets::preset_notes)
                        .filter(|n| !n.is_empty())
                        .map(|n| n.join("\n\n"));
                    // 레시피는 체크포인트·LoRA·샘플링을 한꺼번에 바꾸므로 카드 제목 줄에 둔다
                    let family = state.draft.settings.as_ref().map(|s| s.family.clone());
                    let applied = state.applied_recipe.as_ref().map(|a| a.recipe.name.clone());
                    let base_name = state
                        .draft
                        .settings
                        .as_ref()
                        .and_then(|s| self.profiles.iter().find(|p| p.id == s.profile))
                        .map(widgets::preset_name)
                        .unwrap_or_default();
                    let mut header_pick = None;
                    let summary = state.draft.settings.as_ref().map_or_else(String::new, |s| {
                        let base = self
                            .profiles
                            .iter()
                            .find(|p| p.id == s.profile)
                            .map(widgets::preset_name)
                            .unwrap_or_default();
                        let on = s.loras.iter().filter(|l| l.enabled).count();
                        if on > 0 {
                            format!("{base} · LoRA {on}")
                        } else {
                            base
                        }
                    });
                    let open = self.config.model_open;
                    let (model_card, clicked) = crate::look::fold_head(
                        ui,
                        crate::look::Fold {
                            salt: "model_fold",
                            title: &t!("editor.section.model"),
                            help: notes.as_deref(),
                            summary: &summary,
                            open,
                        },
                        |ui| {
                            let Some(family) = &family else { return };
                            header_pick = crate::recipes_ui::recipe_button(
                                ui,
                                &self.models.recipes,
                                &mut self.images,
                                family,
                                &base_name,
                            );
                            // 적용한 레시피는 단추 왼쪽에 흐림에서 나타난다
                            let shown = crate::anim::flag(
                                ui.ctx(),
                                egui::Id::unique("applied_recipe_header"),
                                applied.is_some(),
                                crate::anim::MOVE,
                            );
                            if shown > 0.01 {
                                // 사라지는 동안에도 마지막 이름을 둔다
                                let key = egui::Id::unique("applied_recipe_name");
                                if let Some(name) = &applied {
                                    ui.data_mut(|d| d.insert_temp(key, name.clone()));
                                }
                                let name: String = ui.data(|d| d.get_temp(key)).unwrap_or_default();
                                ui.scope(|ui| {
                                    ui.multiply_opacity(shown);
                                    if applied.is_none() {
                                        ui.disable();
                                    }
                                    if ui.small_button(t!("recipes.unset")).clicked() {
                                        header_pick = Some(crate::recipes_ui::Pick::Unset);
                                    }
                                    ui.add(
                                        egui::Label::new(t!("recipes.applied", name = name))
                                            .truncate()
                                            .selectable(false),
                                    );
                                });
                            }
                        },
                    );
                    if clicked {
                        self.config.model_open = !open;
                        let _ = self.config.save(&self.library.root);
                    }
                    let model_end = model_card.body(|ui| {
                        'card: {
                            let current = state.draft.settings.as_ref().map(|s| s.profile.clone());
                            let current_name = current
                                .as_ref()
                                .and_then(|id| self.profiles.iter().find(|p| p.id == *id))
                                .map(widgets::preset_name)
                                .unwrap_or_else(|| t!("editor.preset.pick"));
                            // 옵션에서 고른 것만 보이되, 지금 쓰는 것은 항상 보인다
                            let shown: Vec<usize> = (0..self.profiles.len())
                                .filter(|i| {
                                    self.config
                                        .profile_shown(&self.profiles[*i].id, current.as_deref())
                                })
                                .collect();
                            let names: Vec<String> = shown
                                .iter()
                                .map(|i| widgets::preset_name(&self.profiles[*i]))
                                .collect();
                            let at = shown.iter().position(|i| {
                                current.as_deref() == Some(self.profiles[*i].id.as_str())
                            });
                            let mut preset_rect = egui::Rect::NOTHING;
                            let picked =
                                widgets::field(ui, &t!("editor.preset.label"), |ui, width| {
                                    preset_rect = egui::Rect::from_min_size(
                                        ui.cursor().min,
                                        egui::vec2(width, ui.spacing().interact_size.y),
                                    );
                                    widgets::dropdown(
                                        ui,
                                        "profile",
                                        width,
                                        &current_name,
                                        &names,
                                        at,
                                    )
                                })
                                .map(|index| self.profiles[shown[index]].id.clone());
                            if let Some(id) =
                                picked.filter(|id| current.as_deref() != Some(id.as_str()))
                                && let Some(profile) = self.profiles.iter().find(|p| p.id == id)
                            {
                                match profile.default_settings() {
                                    Ok(mut settings) => {
                                        // 크기는 지금 작품의 것을 유지한다
                                        if let Some(old) = &state.draft.settings {
                                            (settings.width, settings.height) =
                                                (old.width, old.height);
                                            for key in [ASPECT_KEY, MP_KEY] {
                                                if let Some(value) = old.extra.get(key) {
                                                    settings
                                                        .extra
                                                        .insert(key.into(), value.clone());
                                                }
                                            }
                                            settings.upscale = old.upscale.clone();
                                            if old.family == settings.family {
                                                settings.loras = old.loras.clone();
                                            }
                                        }
                                        let available = self
                                            .lists
                                            .models
                                            .get(&profile.id)
                                            .map_or(&[][..], Vec::as_slice);
                                        if let Some(model) = profile.replacement_model(
                                            &settings.model,
                                            available,
                                            &self.catalog,
                                        ) {
                                            settings.model = model;
                                        }
                                        if let Some(file) = self.model_library.find(
                                            atelier_core::model_info::Kind::Checkpoint.folders(),
                                            &settings.model,
                                        ) {
                                            let info = self.recommended_for(file);
                                            crate::model_library::apply_recommended(
                                                &mut settings,
                                                &info,
                                            );
                                        }
                                        state.draft.target = profile.family.to_lowercase();
                                        if !profile.prompt.negative_supported {
                                            state.draft.negative.clear();
                                        }
                                        state.draft.settings = Some(settings);
                                    }
                                    Err(error) => self.say(&error.to_string()),
                                }
                            }
                            let Some(settings) = state.draft.settings.as_mut() else {
                                break 'card;
                            };
                            let profile = self
                                .profiles
                                .iter()
                                .find(|p| p.id == settings.profile)
                                .cloned();
                            let Some(profile) = profile else {
                                crate::status::flag(ui, preset_rect, &t!("editor.preset.missing"));
                                break 'card;
                            };
                            let model_folders = model_files::folders_for(&profile.models.node);
                            // ComfyUI가 알려 준 목록이 우선이다. 꺼져 있으면 모델 폴더에서 읽은 목록을 쓴다
                            let all = self
                                .lists
                                .models
                                .get(&profile.id)
                                .filter(|list| !list.is_empty())
                                .cloned()
                                .unwrap_or_else(|| self.model_library.names_in(model_folders));
                            let usable: Vec<String> = all
                                .iter()
                                .filter(|m| {
                                    profile.accepts_model(
                                        m,
                                        self.model_library.base_model(model_folders, m),
                                    )
                                })
                                .cloned()
                                .collect();
                            let style = self.config.model_names;
                            let items = self.model_library.choices(model_folders, &usable, style);
                            let current_model = settings.model.clone();
                            let current_label = model_library::display(
                                self.model_library.find(model_folders, &current_model),
                                &current_model,
                                style,
                            );
                            let fits = profile.accepts_model(
                                &current_model,
                                self.model_library.base_model(model_folders, &current_model),
                            );
                            // LoRA 목록과 같은 오른쪽 클릭 메뉴. 맨 위만 「생성 설정에 적용」이다
                            let model_facts: std::collections::HashMap<String, (bool, bool)> =
                                usable
                                    .iter()
                                    .map(|n| {
                                        let file = self.model_library.find(model_folders, n);
                                        let words =
                                            file.is_some_and(|f| !f.info.trigger_words.is_empty());
                                        (n.clone(), (file.is_some(), words))
                                    })
                                    .collect();
                            let model_menu = |name: &str| {
                                let (known, has_trigger) =
                                    model_facts.get(name).copied().unwrap_or_default();
                                (
                                    MenuTop::Apply(
                                        (name == current_model).then(|| t!("models.use.applied")),
                                    ),
                                    known,
                                    has_trigger,
                                )
                            };
                            let mut previews = Previews {
                                finder: &mut self.thumbs,
                                images: &mut self.images,
                                config: &self.config,
                                node: &profile.models.node,
                            };
                            let mut model_rect = egui::Rect::NOTHING;
                            // 없는 체크포인트면 목록 맨 위에서 CivitAI로 찾아 받는다
                            let missing_top = (!all.is_empty() && !all.contains(&settings.model))
                                .then(|| t!("recipes.missing.find"));
                            // 목록을 못 받았으면 다시 읽기 아이콘이 목록 오른쪽에 붙는다(다른 줄의 되돌리기와 같은 자리)
                            let mut refresh = false;
                            let picked = widgets::field(ui, &t!("editor.model"), |ui, width| {
                                let side = ui.spacing().interact_size.y;
                                let list_width = if all.is_empty() {
                                    width - side - ui.spacing().item_spacing.x
                                } else {
                                    width
                                };
                                model_rect = egui::Rect::from_min_size(
                                    ui.cursor().min,
                                    egui::vec2(list_width, ui.spacing().interact_size.y),
                                );
                                ui.horizontal(|ui| {
                                    let picked = ui
                                        .allocate_ui(egui::vec2(list_width, side), |ui| {
                                            widgets::pick_from_list(
                                                ui,
                                                "model",
                                                &current_label,
                                                &mut state.model_search,
                                                &items,
                                                &t!("editor.list.no_model"),
                                                &mut previews,
                                                &mut self.list_sizes.model,
                                                Some(&model_menu),
                                                missing_top.as_deref(),
                                            )
                                        })
                                        .inner;
                                    if all.is_empty()
                                        && widgets::reset_icon(ui, &t!("common.refresh"), true)
                                    {
                                        refresh = true;
                                    }
                                    picked
                                })
                                .inner
                            });
                            if refresh {
                                self.actions.push(Action::RefreshLists);
                            }
                            if picked.resized {
                                self.list_sizes.save(&self.library.root);
                            }
                            let mut chosen = picked.chosen;
                            match picked.menu {
                                Some((name, LoraPick::Add)) => chosen = Some(name),
                                Some((name, pick)) => {
                                    if let Some(file) =
                                        self.model_library.find(model_folders, &name)
                                    {
                                        match pick {
                                            LoraPick::CopyTrigger => {
                                                ui.ctx()
                                                    .copy_text(file.info.trigger_words.join(", "));
                                                self.say(&t!("models.copied"));
                                            }
                                            LoraPick::Edit => self
                                                .actions
                                                .push(ModelAction::Edit(file.path.clone()).into()),
                                            _ => {}
                                        }
                                    }
                                }
                                None => {}
                            }
                            if let Some(model) = chosen {
                                // 체크포인트를 새로 고른 때만 권장값을 넣는다
                                if let Some(file) = self.model_library.find(
                                    atelier_core::model_info::Kind::Checkpoint.folders(),
                                    &model,
                                ) {
                                    let info = self.recommended_for(file);
                                    crate::model_library::apply_recommended(settings, &info);
                                }
                                // 다음 새 작품과 이 프리셋을 새로 고를 때 이 모델로 시작한다
                                self.actions.push(Action::RememberModel(
                                    settings.profile.clone(),
                                    model.clone(),
                                ));
                                settings.model = model;
                            }
                            if !fits && all.contains(&settings.model) {
                                crate::status::flag(
                                    ui,
                                    model_rect,
                                    &t!("editor.model.incompatible"),
                                );
                            }
                            if !all.is_empty() && !all.contains(&settings.model) {
                                crate::status::flag(ui, model_rect, &t!("editor.model.missing"));
                            }
                            if picked.top_picked {
                                self.actions
                                    .push(Action::FindModel(settings.model.clone(), false));
                            }
                            if all.is_empty() {
                                let reason = if self.server.state().is_up() {
                                    t!("editor.lists.failed")
                                } else {
                                    t!("editor.lists.off")
                                };
                                crate::status::flag(ui, model_rect, &reason);
                            }

                            let lora_folders = Kind::Lora.folders();
                            let all_loras = self.lora_names();
                            let usable: Vec<String> = all_loras
                                .iter()
                                .filter(|n| {
                                    profile.accepts_lora(
                                        n,
                                        self.model_library.base_model(lora_folders, n),
                                    )
                                })
                                .cloned()
                                .collect();
                            let style = self.config.model_names;
                            let items = self.model_library.choices(lora_folders, &usable, style);
                            // 메뉴에 필요한 값은 미리 모은다. 목록을 그리는 동안에는 그림 저장소를 빌려 쓴다
                            let facts: std::collections::HashMap<String, (bool, bool)> = usable
                                .iter()
                                .map(|n| (n.clone(), self.lora_facts(n)))
                                .collect();
                            let added: std::collections::HashSet<String> =
                                settings.loras.iter().map(|l| l.name.clone()).collect();
                            let menu = |name: &str| {
                                let (known, has_trigger) =
                                    facts.get(name).copied().unwrap_or_default();
                                (
                                    MenuTop::Add(
                                        added.contains(name).then(|| t!("models.use.added")),
                                    ),
                                    known,
                                    has_trigger,
                                )
                            };
                            let mut previews = Previews {
                                finder: &mut self.thumbs,
                                images: &mut self.images,
                                config: &self.config,
                                node: LORA_NODE,
                            };
                            let mut recipe = header_pick.take();
                            let picked = widgets::field_tip(
                                ui,
                                &t!("editor.lora"),
                                &t!("editor.lora.help"),
                                |ui, _| {
                                    widgets::pick_from_list(
                                        ui,
                                        "add_lora",
                                        &t!("editor.lora.add"),
                                        &mut state.lora_search,
                                        &items,
                                        &t!("editor.list.no_lora"),
                                        &mut previews,
                                        &mut self.list_sizes.lora,
                                        Some(&menu),
                                        None,
                                    )
                                },
                            );
                            if matches!(recipe, Some(crate::recipes_ui::Pick::Image)) {
                                // 파일 창에서 고른 그림의 생성 정보를 읽는다
                                self.actions.push(Action::Pick(
                                    crate::app::PickTarget::RecipeImage,
                                    crate::dialogs::Pick::Picture,
                                    None,
                                ));
                                recipe = None;
                            }
                            if let Some(pick) = recipe {
                                crate::recipes_ui::apply_pick(
                                    settings,
                                    &mut state.applied_recipe,
                                    pick,
                                );
                            }
                            if picked.resized {
                                self.list_sizes.save(&self.library.root);
                            }
                            let mut add = picked.chosen;
                            match picked.menu {
                                // 이 화면을 그리는 동안에는 작품을 꺼내 쓰고 있어, 추가는 여기서 한다
                                Some((name, LoraPick::Add)) => add = Some(name),
                                Some((name, pick)) => {
                                    self.actions.push(ModelAction::Lora(name, pick).into())
                                }
                                None => {}
                            }
                            if let Some(name) = add
                                && !settings.loras.iter().any(|l| l.name == name)
                            {
                                let lora = self.new_lora(&name);
                                settings.loras.push(lora);
                            }
                            let mut remove = None;
                            let mut reorder = None;
                            let mut group_rects: Vec<egui::Rect> = Vec::new();
                            let count = settings.loras.len();
                            let panel: f32 = ui
                                .data(|d| d.get_temp(egui::Id::unique(SETTINGS_SHOWN)))
                                .unwrap_or(SETTINGS_FIRST);
                            let compact = panel < SETTINGS_ONE_LINE;
                            // 중간 크기(가운데 자석 자리 가까이)에서는 트리거 알약 줄을 접는다
                            let chips = panel >= SETTINGS_CHIPS;
                            let mut longest = 0.0_f32;
                            let dragging = egui::DragAndDrop::payload::<usize>(ui.ctx())
                                .map(|from| *from)
                                .filter(|from| *from < count);
                            let grab_id = egui::Id::unique("lora_grab_offset");
                            let settle_id = egui::Id::unique("lora_settle");
                            let flip_id = egui::Id::unique("lora_flip");
                            // 놓은 카드가 제자리로 들어가는 중: (이름, 놓은 자리, 시작 시각)
                            let mut settle: Option<(String, egui::Pos2, f64)> =
                                ui.data(|d| d.get_temp(settle_id));
                            // 카드마다 (이름, 지금 보이는 높이, 가야 할 높이, 시작 시각). 높이는 목록 맨 위 기준
                            let mut flip: Vec<(String, f32, f32, f64)> =
                                ui.data(|d| d.get_temp(flip_id)).unwrap_or_default();
                            // 끝난 놓기는 카드가 다시 나타나는 프레임과 떠 있던 모양이 사라지는 프레임을 같게 맞춘다
                            // (어긋나면 한 프레임 동안 카드가 아무 데도 없어 깜빡인다)
                            let frame_time = ui.input(|i| i.time);
                            if settle
                                .as_ref()
                                .is_some_and(|(_, _, start)| frame_time - start >= LORA_GLIDE)
                            {
                                settle = None;
                            }
                            let mut seen: Vec<String> = Vec::new();
                            let mut ghost_last: Option<egui::Pos2> = None;
                            let anchor = ui.cursor().min.y;
                            for (index, lora) in settings.loras.iter_mut().enumerate() {
                                let short = model_library::short(
                                    self.model_library.lora(&lora.name),
                                    &lora.name,
                                    style,
                                );
                                let font = egui::TextStyle::Body.resolve(ui.style());
                                longest = longest.max(
                                    ui.painter()
                                        .layout_no_wrap(
                                            short.clone(),
                                            font,
                                            ui.visuals().text_color(),
                                        )
                                        .size()
                                        .x,
                                );
                                let (known, has_trigger) = self.lora_facts(&lora.name);
                                let has_page = self
                                    .model_library
                                    .lora(&lora.name)
                                    .and_then(|f| atelier_core::model_info::civitai_page(&f.info))
                                    .is_some();
                                let limit = self
                                    .model_library
                                    .lora(&lora.name)
                                    .map_or((None, None), |f| {
                                        (f.info.strength_min, f.info.strength_max)
                                    });
                                let recommended = self
                                    .model_library
                                    .lora(&lora.name)
                                    .and_then(|f| f.info.strength);
                                let known_words: Option<Vec<String>> = self
                                    .model_library
                                    .lora(&lora.name)
                                    .map(|f| f.info.trigger_words.clone());
                                let settling_here =
                                    settle.as_ref().is_some_and(|(name, ..)| *name == lora.name);
                                let mark = crate::look::mark(ui);
                                let shown = ui
                                    .push_id(("lora", lora.name.clone()), |ui| {
                                        let mut previews = Previews {
                                            finder: &mut self.thumbs,
                                            images: &mut self.images,
                                            config: &self.config,
                                            node: LORA_NODE,
                                        };
                                        lora_card::Card {
                                            lora: &mut *lora,
                                            label: &short,
                                            limit,
                                            recommended,
                                            panel,
                                            compact,
                                            chips,
                                            movable: count > 1,
                                            hidden: dragging == Some(index) || settling_here,
                                            ghost: false,
                                            known: known_words.as_deref(),
                                        }
                                        .show(ui, &mut previews)
                                    })
                                    .inner;
                                if shown.remove {
                                    remove = Some(index);
                                }
                                // 카드에서 고친 트리거는 모델 정보에도 적는다
                                if let Some(words) = shown.triggers.clone()
                                    && let Some(path) =
                                        self.model_library.set_trigger_words(&lora.name, &words)
                                {
                                    self.actions.push(
                                        ModelAction::SaveQuietly(
                                            path,
                                            atelier_core::model_info::Edit {
                                                trigger_words: Some(words),
                                                ..Default::default()
                                            },
                                        )
                                        .into(),
                                    );
                                }
                                let group = shown.response;
                                let now = ui.input(|i| i.time);
                                // 다른 카드가 밀려 자리가 바뀌면 옛 자리에서 새 자리로 미끄러진다
                                let rel = group.rect.min.y - anchor;
                                let skip = dragging == Some(index) || settling_here;
                                let shown_y = match flip.iter().position(|e| e.0 == lora.name) {
                                    Some(at) => {
                                        let e = &mut flip[at];
                                        let t = (((now - e.3) / LORA_GLIDE) as f32).clamp(0.0, 1.0);
                                        let mut y = e.1 + (e.2 - e.1) * ease_out(t);
                                        if (e.2 - rel).abs() > 0.5 {
                                            if skip {
                                                y = rel;
                                            }
                                            *e = (lora.name.clone(), y, rel, now);
                                        } else if t < 1.0 {
                                            ui.ctx().request_repaint();
                                        }
                                        y
                                    }
                                    None => {
                                        flip.push((lora.name.clone(), rel, rel, now));
                                        rel
                                    }
                                };
                                seen.push(lora.name.clone());
                                if (shown_y - rel).abs() > 0.1 {
                                    crate::look::scale_since(
                                        ui,
                                        mark,
                                        group.rect.center(),
                                        1.0,
                                        egui::vec2(0.0, shown_y - rel),
                                    );
                                    ui.ctx().request_repaint();
                                }
                                if shown.lifted {
                                    egui::DragAndDrop::set_payload(ui.ctx(), index);
                                    if let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) {
                                        ui.data_mut(|d| {
                                            d.insert_temp(
                                                grab_id,
                                                // 떠 있는 카드는 늘어난 모양이라, 늘어나는 중에 잡아도 내용이 그 자리에 있게 맞춘다
                                                pointer
                                                    - (group.rect.min
                                                        - egui::vec2(lora_card::EXT, 0.0)),
                                            )
                                        });
                                    }
                                }
                                // 끌고 있는 카드는 모양 그대로 마우스를 따라다닌다. 원래 자리는 빈 채로 남는다.
                                // 놓은 카드는 놓은 자리에서 제 자리로 미끄러져 들어간다
                                let ghost_at = if dragging == Some(index) {
                                    let offset = ui
                                        .data(|d| d.get_temp::<egui::Vec2>(grab_id))
                                        .unwrap_or_default();
                                    ui.input(|i| i.pointer.interact_pos())
                                        .map(|pointer| pointer - offset)
                                } else if let Some((_, from, start)) =
                                    settle.clone().filter(|_| settling_here)
                                {
                                    let t = (((now - start) / LORA_GLIDE) as f32).clamp(0.0, 1.0);
                                    if t >= 1.0 {
                                        settle = None;
                                        None
                                    } else {
                                        let target =
                                            group.rect.min - egui::vec2(lora_card::EXT, 0.0);
                                        Some(from + (target - from) * ease_out(t))
                                    }
                                } else {
                                    None
                                };
                                if let Some(at) = ghost_at {
                                    if dragging == Some(index) {
                                        ghost_last = Some(at);
                                    } else {
                                        ui.ctx().request_repaint();
                                    }
                                    let mut copy = lora.clone();
                                    // 떠 있는 카드는 늘어난 모양이라, 평소 너비에 늘어난 만큼을 더한다
                                    // group.rect는 바깥 여백이 안쪽 여백을 상쇄해 늘어난 부분이 빠진 칸이다.
                                    // 떠 있는 사본은 늘 EXT만큼 늘어난 모양이라 그만큼 더 넓고 더 왼쪽에서 시작한다
                                    let width = group.rect.width() + lora_card::EXT;
                                    egui::Area::new(egui::Id::unique("lora_ghost"))
                                        .order(egui::Order::Tooltip)
                                        .fixed_pos(at)
                                        .interactable(false)
                                        .show(ui.ctx(), |ui| {
                                            ui.set_width(width);
                                            let mut previews = Previews {
                                                finder: &mut self.thumbs,
                                                images: &mut self.images,
                                                config: &self.config,
                                                node: LORA_NODE,
                                            };
                                            lora_card::Card {
                                                lora: &mut copy,
                                                label: &short,
                                                limit,
                                                recommended,
                                                panel,
                                                compact,
                                                chips,
                                                movable: true,
                                                hidden: false,
                                                ghost: true,
                                                known: known_words.as_deref(),
                                            }
                                            .show(ui, &mut previews);
                                        });
                                    if dragging == Some(index) {
                                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                    }
                                }
                                group_rects.push(group.rect);
                                let drawn = group.rect.translate(egui::vec2(0.0, shown_y - rel));
                                // 묶음 어디서든 오른쪽 클릭하면 메뉴가 열린다
                                let (inside, secondary, primary) = (
                                    ui.rect_contains_pointer(group.rect),
                                    ui.input(|i| i.pointer.secondary_clicked()),
                                    ui.input(|i| i.pointer.primary_clicked()),
                                );
                                let command = if inside && secondary {
                                    Some(egui::SetOpenCommand::Bool(true))
                                } else if inside && primary {
                                    Some(egui::SetOpenCommand::Bool(false))
                                } else {
                                    None
                                };
                                egui::Popup::menu(&group)
                                    .open_memory(command)
                                    .at_pointer_fixed()
                                    .show(|ui| {
                                        if let Some(pick) = model_library::lora_menu(
                                            ui,
                                            &MenuTop::Remove,
                                            Some(has_page),
                                            known,
                                            has_trigger,
                                            !all_loras.is_empty()
                                                && !all_loras.contains(&lora.name),
                                        ) {
                                            match pick {
                                                LoraPick::Remove => remove = Some(index),
                                                LoraPick::Find => self.actions.push(
                                                    Action::FindModel(lora.name.clone(), true),
                                                ),
                                                pick => self.actions.push(
                                                    ModelAction::Lora(lora.name.clone(), pick)
                                                        .into(),
                                                ),
                                            }
                                            ui.close();
                                        }
                                    });
                                if !all_loras.is_empty() && !all_loras.contains(&lora.name) {
                                    crate::status::flag(ui, drawn, &t!("editor.lora.missing"));
                                }
                                if all_loras.contains(&lora.name)
                                    && !profile.accepts_lora(
                                        &lora.name,
                                        self.model_library.base_model(lora_folders, &lora.name),
                                    )
                                {
                                    crate::status::flag(ui, drawn, &t!("editor.lora.incompatible"));
                                }
                            }
                            // 끌고 있는 LoRA를 놓을 자리를 선으로 보여 주고, 놓으면 그 자리로 옮긴다
                            let dragged = egui::DragAndDrop::payload::<usize>(ui.ctx())
                                .map(|from| *from)
                                .filter(|from| *from < count);
                            if let (Some(from), Some(first), Some(pointer)) = (
                                dragged,
                                group_rects.first(),
                                ui.input(|i| i.pointer.interact_pos()),
                            ) {
                                // 놓은 높이가 다른 카드의 가운데를 넘은 만큼이 들어갈 자리다. 어디서 놓아도 같다
                                let slot = group_rects
                                    .iter()
                                    .filter(|rect| rect.center().y < pointer.y)
                                    .count();
                                // 놓아도 순서가 그대로인 자리에서는 선도 없고, 카드는 제자리로 돌아간다
                                if slot != from && slot != from + 1 {
                                    let y = if slot == 0 {
                                        first.min.y - 2.0
                                    } else {
                                        group_rects[slot - 1].max.y + 2.0
                                    };
                                    ui.painter().hline(
                                        first.x_range(),
                                        y,
                                        egui::Stroke::new(2.5, ui.visuals().selection.bg_fill),
                                    );
                                    if ui.input(|i| i.pointer.any_released()) {
                                        reorder = Some((from, slot));
                                    }
                                }
                                if ui.input(|i| i.pointer.any_released()) {
                                    if let (Some(at), Some(lora)) =
                                        (ghost_last, settings.loras.get(from))
                                    {
                                        settle =
                                            Some((lora.name.clone(), at, ui.input(|i| i.time)));
                                    }
                                    egui::DragAndDrop::clear_payload(ui.ctx());
                                }
                            }
                            if let Some((from, slot)) = reorder {
                                move_to_slot(&mut settings.loras, from, slot);
                            }
                            if let Some(index) = remove {
                                settings.loras.remove(index);
                            }
                            flip.retain(|e| seen.contains(&e.0));
                            ui.data_mut(|d| {
                                d.insert_temp(flip_id, flip);
                                match settle {
                                    Some(s) => {
                                        d.insert_temp(settle_id, s);
                                    }
                                    None => d.remove::<(String, egui::Pos2, f64)>(settle_id),
                                }
                            });
                            ui.data_mut(|d| d.insert_temp(egui::Id::unique(LONGEST_LORA), longest));
                        }
                    });
                    model_end(ui);
                    let Some(settings) = state.draft.settings.as_mut() else {
                        return;
                    };
                    let Some(profile) = self
                        .profiles
                        .iter()
                        .find(|p| p.id == settings.profile)
                        .cloned()
                    else {
                        return;
                    };

                    let open = self.config.resolution_open;
                    if crate::resolution_ui::show(
                        ui,
                        settings,
                        &profile,
                        &mut state.resolution,
                        open,
                    ) {
                        self.config.resolution_open = !open;
                        let _ = self.config.save(&self.library.root);
                    }

                    // 체크포인트의 권장 범위를 벗어난 값은 붉게 보인다
                    let recommended = self
                        .model_library
                        .find(
                            atelier_core::model_info::Kind::Checkpoint.folders(),
                            &settings.model,
                        )
                        .map(|f| self.recommended_for(f));
                    // 샘플링은 접어 두고 머리줄에 값을 요약한다. 펼침 상태는 설정에 남는다
                    let open = self.config.sampling_open;
                    let summary = format!(
                        "{} · {:.1} · {} · {}",
                        settings.steps, settings.cfg, settings.sampler, settings.scheduler
                    );
                    let (sampling_card, clicked) = crate::look::fold_head(
                        ui,
                        crate::look::Fold {
                            salt: "sampling_fold",
                            title: &t!("editor.section.sampling"),
                            help: None,
                            summary: &summary,
                            open,
                        },
                        |_| {},
                    );
                    if clicked {
                        self.config.sampling_open = !open;
                        let _ = self.config.save(&self.library.root);
                    }
                    let sampling_end = sampling_card.body(|ui| {
                        let (steps, cfg) = (&mut settings.steps, &mut settings.cfg);
                        widgets::pair(
                            ui,
                            &t!("editor.steps"),
                            "CFG",
                            |ui, width| {
                                let out = recommended
                                    .as_ref()
                                    .is_some_and(|i| i.steps_outside(f64::from(*steps)));
                                widgets::red_if(ui, out, |ui| {
                                    widgets::number(
                                        ui,
                                        width,
                                        egui::DragValue::new(steps).range(1..=150),
                                    );
                                });
                            },
                            |ui, width| {
                                let out = recommended.as_ref().is_some_and(|i| i.cfg_outside(*cfg));
                                widgets::red_if(ui, out, |ui| {
                                    widgets::number(
                                        ui,
                                        width,
                                        egui::DragValue::new(cfg)
                                            .range(0.0..=30.0)
                                            .speed(0.1)
                                            .max_decimals(2),
                                    );
                                });
                            },
                        );
                        let chosen = |pick: fn(&atelier_core::model_info::Info) -> &Vec<String>| {
                            recommended.as_ref().map_or(&[][..], |i| pick(i).as_slice())
                        };
                        for (label, title, id, value, list, top) in [
                            (
                                t!("editor.sampler"),
                                t!("editor.sampler.recommended"),
                                "sampler",
                                &mut settings.sampler,
                                &self.lists.samplers,
                                chosen(|i| &i.samplers),
                            ),
                            (
                                t!("editor.scheduler"),
                                t!("editor.scheduler.recommended"),
                                "scheduler",
                                &mut settings.scheduler,
                                &self.lists.schedulers,
                                chosen(|i| &i.schedulers),
                            ),
                        ] {
                            // 샘플러·스케줄러는 권장과 달라도 붉히지 않는다(이름은 범위가 아니라 취향이다)
                            let (list, top) = recommended_first(list, top);
                            let at = list.iter().position(|item| item == value);
                            if let Some(index) = widgets::field(ui, &label, |ui, width| {
                                widgets::dropdown_headed(
                                    ui,
                                    id,
                                    width,
                                    value,
                                    &list,
                                    (&title, top),
                                    at,
                                )
                            }) {
                                *value = list[index].clone();
                            }
                        }
                        // CLIP skip: 프리셋이 이 값을 받는 칸이 있을 때만 보인다(SDXL)
                        if profile.bindings.contains_key("clip_skip") {
                            let mut skip = settings
                                .extra
                                .get("clip_skip")
                                .and_then(|v| v.as_i64())
                                .unwrap_or(-2) as i32;
                            widgets::field(ui, &t!("editor.clip_skip"), |ui, width| {
                                if widgets::number(
                                    ui,
                                    width,
                                    egui::DragValue::new(&mut skip).range(-12..=-1),
                                )
                                .changed()
                                {
                                    settings
                                        .extra
                                        .insert("clip_skip".into(), serde_json::json!(skip));
                                }
                            });
                        }
                    });
                    sampling_end(ui);
                    let summary = {
                        let count = if settings.seed_mode == SeedMode::Fixed {
                            1
                        } else {
                            settings.batch_count
                        };
                        let mode = match settings.seed_mode {
                            SeedMode::Random => t!("editor.seed.random"),
                            SeedMode::Fixed => t!("editor.seed.fixed"),
                            SeedMode::Increment => t!("editor.seed.increment"),
                        };
                        let mut text =
                            format!("{} · {mode}", t!("editor.summary.batch", count = count));
                        if settings.upscale.is_some() {
                            text = format!("{text} · {}", t!("editor.result.upscale"));
                        }
                        text
                    };
                    let open = self.config.run_open;
                    let (run_card, clicked) = crate::look::fold_head(
                        ui,
                        crate::look::Fold {
                            salt: "run_fold",
                            title: &t!("editor.section.generate"),
                            help: None,
                            summary: &summary,
                            open,
                        },
                        |_| {},
                    );
                    if clicked {
                        self.config.run_open = !open;
                        let _ = self.config.save(&self.library.root);
                    }
                    let run_end = run_card.body(|ui| {
                        widgets::field(ui, &t!("editor.batch"), |ui, width| {
                            // 「‹ 숫자 › ↻」: 단추들은 제자리에 두고 숫자 칸만 남는 너비를 채운다
                            ui.horizontal(|ui| {
                                let side = ui.spacing().interact_size.y;
                                let gap = ui.spacing().item_spacing.x;
                                let field = (width - side * 3.0 - gap * 3.0).max(24.0);
                                // 클릭 1, Ctrl+클릭 5, Shift+클릭 10. 1~20 안에서 멈춘다
                                let jump = ui.input(|i| {
                                    if i.modifiers.shift {
                                        10
                                    } else if i.modifiers.command {
                                        5
                                    } else {
                                        1
                                    }
                                });
                                // 고정 시드는 늘 한 장: 1로 보이고 조용히 막는다. 적어 둔 장수는 그대로 두었다가
                                // 무작위·증가로 바꾸면 돌아온다
                                let fixed = settings.seed_mode == SeedMode::Fixed;
                                let mut one = 1;
                                let count = if fixed {
                                    &mut one
                                } else {
                                    &mut settings.batch_count
                                };
                                ui.add_enabled_ui(!fixed, |ui| {
                                    if widgets::step_button(ui, false, !fixed && *count > 1) {
                                        *count = count.saturating_sub(jump).max(1);
                                    }
                                    widgets::number(
                                        ui,
                                        field,
                                        egui::DragValue::new(count).range(1..=20),
                                    );
                                    if widgets::step_button(ui, true, !fixed && *count < 20) {
                                        *count = (*count + jump).min(20);
                                    }
                                    if widgets::reset_icon(
                                        ui,
                                        &t!("editor.batch.reset"),
                                        !fixed && *count != 1,
                                    ) {
                                        *count = 1;
                                    }
                                });
                            });
                        });
                        widgets::field_tip(
                            ui,
                            &t!("editor.seed"),
                            &t!("editor.seed.help"),
                            |ui, width| {
                                let modes =
                                    [SeedMode::Random, SeedMode::Fixed, SeedMode::Increment];
                                let names = [
                                    t!("editor.seed.random"),
                                    t!("editor.seed.fixed"),
                                    t!("editor.seed.increment"),
                                ];
                                let at = modes.iter().position(|m| *m == settings.seed_mode);
                                if let Some(index) = widgets::segments(ui, width, &names, at) {
                                    // 무작위에서 옮기면 방금 쓴 시드를 이어 쓴다(없으면 보이던 시드)
                                    if settings.seed_mode == SeedMode::Random
                                        && modes[index] != SeedMode::Random
                                    {
                                        settings.seed = last_seed.unwrap_or(state.next_seed);
                                    }
                                    settings.seed_mode = modes[index];
                                }
                                let value = if settings.seed_mode == SeedMode::Random {
                                    &mut state.next_seed
                                } else {
                                    &mut settings.seed
                                };
                                // 시드 값 칸은 숫자 16자 너비로 고정하고, 새 시드(주사위 아이콘)는 오른쪽 끝에 둔다
                                ui.horizontal(|ui| {
                                    let icon = ui.spacing().interact_size.y;
                                    let gap = ui.spacing().item_spacing.x;
                                    let font = egui::TextStyle::Body.resolve(ui.style());
                                    let digits = ui
                                        .painter()
                                        .layout_no_wrap(
                                            "0".repeat(16),
                                            font,
                                            ui.visuals().text_color(),
                                        )
                                        .size()
                                        .x;
                                    let room = width - icon - gap;
                                    // 숫자 칸은 위쪽 단추들의 왼쪽 끝에서 시작해 주사위 앞까지 채운다
                                    // 선택 단추 줄의 바탕이 칸보다 2px 바깥까지 그려지므로 같은 만큼 넓혀 왼쪽 끝을 맞춘다
                                    let bleed = 2.0;
                                    let field = room + bleed;
                                    // 숫자 칸은 글보다 좁아지지 않으므로, 좁으면 여백과 글자를 줄여 묶음 안에 둔다
                                    ui.spacing_mut().button_padding.x = 3.0;
                                    if digits + 8.0 > room {
                                        let font = egui::TextStyle::Body.resolve(ui.style());
                                        let size =
                                            (font.size * (room - 8.0) / digits * 4.0).floor() / 4.0;
                                        ui.style_mut().override_font_id =
                                            Some(egui::FontId::new(size, font.family));
                                    }
                                    ui.add_space(-bleed);
                                    widgets::number(
                                        ui,
                                        field,
                                        egui::DragValue::new(&mut *value)
                                            .range(0..=(1u64 << 53))
                                            .speed(1.0),
                                    );
                                    if widgets::dice_icon(ui, &t!("editor.seed.new")) {
                                        *value = new_seed(*value);
                                    }
                                });
                            },
                        );

                        ui.horizontal_wrapped(|ui| {
                            let mut on = settings.upscale.is_some();
                            if crate::anim::checkbox(ui, &mut on, t!("editor.upscale.after"))
                                .on_hover_text(t!("editor.upscale.after.help"))
                                .changed()
                            {
                                settings.upscale = on.then(crate::upscale_ui::initial);
                            }
                        });
                        // 끈 뒤에도 접히는 동안은 마지막 값을 그대로 보인다
                        let kept = ui.make_persistent_id("upscale_kept");
                        let mut gone = ui
                            .data(|d| d.get_temp::<atelier_core::model::Upscale>(kept))
                            .or_else(|| Some(crate::upscale_ui::initial()));
                        let on = settings.upscale.is_some();
                        if let Some(now) = &settings.upscale {
                            ui.data_mut(|d| d.insert_temp(kept, now.clone()));
                        }
                        let source = (settings.width, settings.height);
                        if let Some(wanted) = settings.upscale.as_mut().or(gone.as_mut()) {
                            crate::anim::unfold(ui, "upscale_options", on, |ui| {
                                let (_, get) = crate::upscale_ui::controls(
                                    ui,
                                    wanted,
                                    source,
                                    &self.upscalers,
                                    &self.lists.upscale_missing,
                                    crate::upscale_ui::Memory {
                                        capacity: self.lists.capacity,
                                        history: &self.reach,
                                    },
                                    false,
                                );
                                if get {
                                    let ids = crate::upscale_ui::missing_ids(
                                        &self.catalog,
                                        &self.lists.upscale_missing,
                                        &wanted.method,
                                    );
                                    self.actions.push(Action::AskDownload(ids));
                                }
                            });
                        }
                    });
                    run_end(ui);
                    // 마지막 묶음이 막대 위까지 올라올 수 있게 그만큼 비운다
                    ui.add_space(bar_height);
                });
                egui::tv::set_covered(ui.ctx(), None);
            });
        // 덮인 자리의 누르기·올림은 여기서 받는다. 생성 단추보다 먼저 놓아야 단추가 그 위에 온다.
        // 비활성 생성 단추나 단추 사이의 틈에서도 아래 내용이 반응하지 않는다
        ui.interact(
            cover,
            ui.scope_id().with("generate_cover"),
            egui::Sense::click_and_drag(),
        );
        // 단추는 늘 바닥의 같은 자리다. 진행 막대만 그 위에서 펼쳐진다(지난 화면의 높이를 쓴다)
        let button_spot = egui::Rect::from_min_max(
            egui::pos2(area.left(), area.bottom() - GENERATE_ROW),
            area.max,
        );
        let above = egui::Rect::from_min_max(
            egui::pos2(
                area.left(),
                button_spot.top() - (bar_height - GENERATE_ROW).max(0.0),
            ),
            egui::pos2(area.right(), button_spot.top()),
        );
        let mut bar = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(above)
                .id_salt("generate_progress_overlay"),
        );
        {
            let ui = &mut bar;
            // 대기와 진행은 한 막대다. 대기 중에는 빛이 흐르고, 진행이 오면 채워진다
            let progress = self.progress_of(&state.work.id);
            let shown_key = ui.make_persistent_id("generate_row");
            let now_shown = match &progress {
                Some((done, total, step)) => {
                    let fraction = (*done as f32 + step) / (*total).max(1) as f32;
                    let mut text = t!(
                        "editor.progress",
                        done = (done + 1).min(*total),
                        total = total,
                        percent = format!("{:.0}", step * 100.0)
                    );
                    if let Some((_, phase)) = self.phase_of(&state.work.id) {
                        text = format!("{phase} · {text}");
                    }
                    Some((Some(fraction.clamp(0.0, 1.0)), text))
                }
                None if generating => {
                    let text = if self.translating(&state.work.id) {
                        t!("editor.translating")
                    } else {
                        t!("editor.waiting")
                    };
                    Some((None, text))
                }
                None => None,
            };
            if let Some(row) = &now_shown {
                ui.data_mut(|d| d.insert_temp(shown_key, row.clone()));
            }
            // 접히는 동안에는 마지막 모습을 그린다
            let last: Option<(Option<f32>, String)> = ui.data(|d| d.get_temp(shown_key));
            crate::anim::unfold(ui, "generate_progress", now_shown.is_some(), |ui| {
                if let Some((fraction, text)) = &last {
                    // 설정 묶음 위에 뜨므로 생성 단추와 같은 유리 판에 담는다
                    egui::Frame::new()
                        .fill(crate::glass::CLEAR)
                        .corner_radius(crate::look::group_radius())
                        .inner_margin(egui::Margin::same(8))
                        .show(ui, |ui| {
                            progress_row(
                                ui,
                                self.phase_of(&state.work.id).map_or("", |p| p.0),
                                *fraction,
                                text,
                            );
                        });
                }
            });
        }
        let used = bar.min_rect().height() + GENERATE_ROW;
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(button_spot)
                .id_salt("generate_overlay"),
        );
        {
            let ui = &mut row;
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let blocked = self.generate_blocker(state);
                // 생성 단추가 줄을 채우고, 취소는 생성 중일 때만 작게 나타난다
                let pending = !generating && self.pending_count(&state.work.id) > 0;
                let side = if generating {
                    56.0
                } else if pending {
                    150.0
                } else {
                    0.0
                };
                let aside = crate::anim::tween(
                    ui.ctx(),
                    ui.make_persistent_id("generate_side"),
                    side,
                    crate::anim::MOVE,
                );
                // 오른쪽 끝을 설정 묶음에 맞춘다
                let room = ui.available_width()
                    - 8.0
                    - if aside > 0.5 {
                        aside + ui.spacing().item_spacing.x
                    } else {
                        0.0
                    };
                let ink = crate::anim::readable_on(crate::theme::accent());
                let button =
                    egui::Button::new(crate::look::heading(t!("editor.generate"), 17.0).color(ink))
                        .fill(crate::glass::CLEAR)
                        .corner_radius(crate::look::pill_radius(48.0))
                        .min_size(egui::vec2(room.max(110.0), 48.0));
                let mut response = ui
                    .add_enabled(blocked.is_none(), button)
                    .on_hover_text(t!("editor.generate.hint"));
                if let Some(why) = blocked.filter(|why| !why.is_empty()) {
                    response = response.on_disabled_hover_text(why);
                }
                if response.clicked() {
                    self.actions.push(Action::Generate);
                }
                // 취소는 생성 단추가 비켜 준 자리에 흐림에서 나타나고, 끝나면 거꾸로 사라진다
                if !pending && aside > 0.5 {
                    let (slot, _) =
                        ui.allocate_exact_size(egui::vec2(aside, 48.0), egui::Sense::hover());
                    // 생성보다 낮은 알약으로 가운데에 둔다
                    let spot = egui::Rect::from_center_size(
                        slot.left_center() + egui::vec2(28.0, 0.0),
                        egui::vec2(56.0, 32.0),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(spot)
                            .layout(egui::Layout::centered_and_justified(
                                egui::Direction::LeftToRight,
                            ))
                            .id_salt("cancel"),
                    );
                    child.set_clip_rect(slot.expand(2.0).intersect(ui.clip_rect()));
                    child.multiply_opacity((aside / 56.0).clamp(0.0, 1.0));
                    if !generating {
                        child.disable();
                    }
                    if child
                        .add(
                            egui::Button::new(
                                egui::RichText::new(t!("editor.generate.cancel")).color(ink),
                            )
                            .fill(crate::glass::CLEAR)
                            .corner_radius(crate::look::pill_radius(32.0)),
                        )
                        .clicked()
                    {
                        self.actions.push(Action::Cancel(state.work.id.clone()));
                    }
                }
                let clear =
                    egui::Button::new(egui::RichText::new(t!("editor.generate.clear")).color(ink))
                        .fill(crate::glass::CLEAR)
                        .corner_radius(crate::look::pill_radius(32.0))
                        .min_size(egui::vec2(0.0, 32.0));
                if pending && ui.add(clear).clicked() {
                    self.actions.push(Action::Cancel(state.work.id.clone()));
                }
            });
        }
        if (used - bar_height).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(bar_key, used));
            ui.ctx().request_repaint();
        }
    }
}

/// 한 묶음을 두르는 외곽선
/// 간단 입력 방식의 「분석 값」: 묶음 안에 단추 뒤에 둔 분석 글이 있으면 보이고, 누르면 그 글로 바꾼다.
/// 생성 진행 한 줄. `fraction`이 없으면 결과를 기다리는 중이다.
fn progress_row(ui: &mut egui::Ui, phase: &str, fraction: Option<f32>, text: &str) {
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width() - 8.0, 26.0),
        egui::Sense::hover(),
    );
    let radius = crate::look::pill_radius(6.0);
    let ink = crate::anim::readable_on(crate::theme::accent());
    let line = egui::Rect::from_min_size(
        rect.left_bottom() - egui::vec2(0.0, 6.0),
        egui::vec2(rect.width(), 6.0),
    );
    ui.painter().text(
        egui::pos2(rect.left() + 2.0, rect.top() + 8.0),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(13.0),
        ink,
    );
    // 판이 강조색이라 홈과 막대는 그 위에서 읽히는 색이다
    ui.painter()
        .rect_filled(line, radius, ink.gamma_multiply(0.25));
    let waiting = crate::anim::flag(
        ui.ctx(),
        egui::Id::unique("generate_waiting"),
        fraction.is_none(),
        crate::anim::FAST,
    );
    if let Some(fraction) = fraction {
        let smooth = crate::anim::tween(
            ui.ctx(),
            egui::Id::unique(("generate_fraction", phase)),
            fraction,
            crate::anim::FAST,
        );
        let fill = line.with_max_x(line.left() + line.width() * smooth);
        ui.painter()
            .rect_filled(fill, radius, ink.gamma_multiply(0.9));
        if fill.width() > 0.5 {
            widgets::comet(ui, fill);
        }
    }
    if waiting > 0.01 {
        let wide = line.width() * 0.3;
        let at = (ui.input(|i| i.time) / 1.4).fract() as f32;
        let left = line.left() - wide + (line.width() + wide) * at;
        let moving = egui::Rect::from_min_size(
            egui::pos2(left, line.top()),
            egui::vec2(wide, line.height()),
        )
        .intersect(line);
        ui.painter()
            .rect_filled(moving, radius, ink.gamma_multiply(waiting * 0.8));
        ui.ctx().request_repaint();
    }
}

fn negative_prompt(ui: &mut egui::Ui, draft: &mut Version) {
    outlined(ui, |ui| {
        ui.label(crate::look::heading(t!("editor.negative"), 15.0))
            .on_hover_text(t!("editor.negative.help"));
        crate::anim::growing_text_hint(
            ui,
            "simple_negative",
            &mut draft.negative,
            2,
            &t!("editor.negative.hint"),
        );
    });
}

/// 스타일 머리줄의 부품을 그리는 함수
type StyleDraw<'a> = dyn FnMut(&mut egui::Ui, StylePart) + 'a;

/// 스타일 머리줄에서 부른 쪽이 따로 놓는 부품
#[derive(Clone, Copy)]
enum StylePart {
    /// 고친 글을 프리셋 값으로 되돌리는 아이콘
    Reset,
    /// 프리셋 상자
    Preset,
}

/// 프리셋의 글을 고쳤을 때 나타나는 되돌리기 아이콘
fn style_reset(ui: &mut egui::Ui, edited: bool) -> Option<StyleAction> {
    let key = ui.make_persistent_id("style_reset");
    let rise = crate::anim::flag(ui.ctx(), key.with("rise"), edited, crate::anim::MOVE);
    (rise > 0.0
        && widgets::reset_icon_keyed(ui, &t!("editor.style.reset"), edited, Some(key)).clicked()
        && edited)
        .then_some(StyleAction::Reset)
}

/// 스타일 머리줄을 부른 쪽이 그 뒤에 올 것들의 너비를 적어 두는 자리
fn style_tail_id() -> egui::Id {
    egui::Id::unique("style_header_tail")
}

/// 「분석 값」 단추가 나올지(`restore_button`과 같은 조건)
fn restore_button(ui: &mut egui::Ui, draft: &mut Version, names: &[&str]) {
    let hidden = |b: &atelier_core::model::Block| b.edited.is_some() && !b.auto.is_empty();
    let offered: Vec<&str> = names
        .iter()
        .filter_map(|n| draft.blocks.get(n).filter(|b| hidden(b)))
        .map(|b| b.auto.as_str())
        .collect();
    if offered.is_empty() {
        return;
    }
    if widgets::glyph_icon(
        ui,
        &format!("{}\n{}", t!("editor.block.restore"), offered.join(" ")),
        widgets::paint_document,
    ) {
        draft.switch_to_blocks();
        for name in names {
            if let Some(block) = draft.blocks.get_mut(name).filter(|b| !b.auto.is_empty()) {
                block.edited = None;
            }
        }
    }
}

fn file_size(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

/// 접힌 블록에 남는 첫 줄. `hidden`이 0이면 펼친 상태라 그리지 않고, 1이면 완전히 접힌 상태다.
fn folded_peek(first: Option<String>) -> impl FnOnce(&egui::Ui, egui::Rect, f32) {
    move |ui, row, hidden| {
        let Some(first) = first else { return };
        if hidden <= 0.001 {
            return;
        }
        let mut job = egui::text::LayoutJob::simple_singleline(
            first,
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().weak_text_color().gamma_multiply(hidden),
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(row.width());
        let galley = ui.painter().layout_job(job);
        // 아래에서 제자리로 올라온다
        ui.painter().with_clip_rect(row).galley(
            row.left_top() + egui::vec2(0.0, (1.0 - hidden) * 8.0),
            galley,
            ui.visuals().weak_text_color(),
        );
    }
}

fn outlined(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 0,
            right: 0,
            top: 2,
            bottom: 8,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        });
}

/// 목록에서 추천 항목을 지정한 순서대로 앞에 모은 것과 그 개수. 목록에 없는 이름은 뺀다
fn recommended_first(list: &[String], chosen: &[String]) -> (Vec<String>, usize) {
    let mut ordered: Vec<String> = chosen
        .iter()
        .filter(|c| list.contains(c))
        .cloned()
        .collect();
    let top = ordered.len();
    ordered.extend(list.iter().filter(|i| !chosen.contains(i)).cloned());
    (ordered, top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use atelier_core::store::Library;

    /// 시험이 끝나면 방금 만든 임시 폴더만 지운다
    struct Folder(std::path::PathBuf);

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn editing(name: &str) -> (Folder, EditorState) {
        let folder = std::env::temp_dir().join(format!(
            "prompt-atelier-gui-test-{name}-{}",
            std::process::id()
        ));
        let library = Library::new(&folder);
        let mut work = library.create("peek").unwrap();
        library
            .edit_version(&mut work, "v1", |v| {
                v.blocks.get_mut("subject").unwrap().edited = Some("a cat".into());
                Ok(())
            })
            .unwrap();
        (Folder(folder), EditorState::new(work, None))
    }

    #[test]
    fn dropping_between_items_moves_only_the_dragged_one() {
        let order = |from, slot| {
            let mut list = vec!['a', 'b', 'c', 'd'];
            move_to_slot(&mut list, from, slot);
            list.into_iter().collect::<String>()
        };
        assert_eq!(order(0, 3), "bcad");
        assert_eq!(order(3, 0), "dabc");
        assert_eq!(order(1, 4), "acdb");
        assert_eq!(order(2, 1), "acbd");
        // 제자리에 놓거나 목록 밖이면 그대로다
        assert_eq!(
            (order(1, 1), order(1, 2), order(9, 0)),
            ("abcd".into(), "abcd".into(), "abcd".into())
        );
    }

    #[test]
    fn one_box_shows_what_is_sent_and_keeps_hidden_blocks() {
        let (_folder, mut state) = editing("open");
        let names = ["subject", "background", "composition"];
        state.draft.blocks.background.edited = Some("red wall".into());
        state.draft.blocks.composition.edited = Some("close-up".into());
        state.draft.blocks.composition.enabled = false;
        assert_eq!(
            state.draft.joined(&names),
            (true, "A cat. Red wall.".into())
        );
        assert_eq!(state.draft.joined(&names).1, state.draft.render());
        // 고치면 쓴 그대로 보이고, 보이지 않던 꺼진 블록은 남는다
        state.draft.set_joined(&names, "a dog, ".into());
        assert_eq!(state.draft.joined(&names).1, "a dog, ");
        assert_eq!(state.draft.blocks.composition.text(), "close-up");
        assert!(state.draft.positive_override.is_none());
    }
}
