//! 「모델 관리」 탭의 도구줄·카드 목록과 CivitAI 조회 확인 창. 상세창은 `model_sheet.rs`.

use crate::app::{Action, App, PickTarget};
use crate::dialogs::Pick;
use crate::images;
use crate::jobs::{self, ModelJob};
use crate::model_folders::{Dragged, inside, tree_key};
use crate::model_library::{self, LoraPick};
use crate::thumbs;
use crate::widgets;
use atelier_core::config::ModelSort;
use atelier_core::config::NameStyle;
use atelier_core::model::Lora;
use atelier_core::model_info::{self, Edit, Kind, ModelFile};
use atelier_core::{model_files, t};
use eframe::egui;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

/// 카드의 그림 아래 이름까지(갤러리와 눈에 보이는 간격이 같다)
pub const NAME_GAP: f32 = 7.0;
pub const CARD: egui::Vec2 = egui::vec2(160.0, 232.0);
pub const CARD_PICTURE: f32 = 180.0;
const TAG_WIDTH: f32 = 130.0;
const BASE_WIDTH: f32 = 150.0;
const NAMES_WIDTH: f32 = 150.0;

/// 정보 일괄 받기의 진행. 파일을 하나씩 차례로 조회한다.
#[derive(Default)]
pub struct Bulk {
    /// 남은 파일(뒤에서부터 꺼낸다)
    queue: Vec<PathBuf>,
    total: usize,
    current: Option<PathBuf>,
    found: usize,
    missing: usize,
    failed: usize,
    previews: usize,
}

impl Bulk {
    /// (끝낸 수, 전체 수)
    pub fn progress(&self) -> (usize, usize) {
        (self.total - self.queue.len(), self.total)
    }
}

/// 모델 탭 위 알약의 칸. `Models`는 체크포인트·LoRA(어느 쪽인지는 `ModelsState::kind`)
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shelf {
    Models,
    Recipes,
    Get,
}

pub struct ModelsState {
    pub kind: Kind,
    search: String,
    base: Option<String>,
    pub folder: Option<String>,
    /// 태그로 걸러 본다(분류를 바꾸면 그 분류에 없는 태그는 저절로 풀린다)
    pub tag: Option<String>,
    /// 지금 보지 않는 분류(체크포인트·LoRA)가 따로 기억하는 계열·폴더. 분류를 오가도 고른 값이 남는다
    stash: [(Option<String>, Option<String>); 2],
    favorites: bool,
    /// 상세창에 연 모델
    pub selected: Option<PathBuf>,
    /// 목록에서 가리키고 있는 모델(방향키·마지막에 누른 카드)
    pub cursor: Option<PathBuf>,
    pub sheet: crate::model_sheet::Sheet,
    /// 선택 모드에서 고른 모델
    pub picked: Option<BTreeSet<PathBuf>>,
    /// 지난 프레임에 그린 카드의 자리(끌어서 고를 때 닿는 카드를 찾는다)
    pub card_rects: Vec<(PathBuf, egui::Rect)>,
    pub show_hidden: bool,
    /// 왼쪽 판의 가장 긴 폴더 이름이 다 보이는 너비(모델 분류에서 잰 값)
    pub tree_fit: f32,
    /// 사용자가 끌어서 그보다 좁힌 너비. 없으면 `tree_fit`을 따른다
    pub tree_drag: Option<f32>,
    /// 왼쪽 판의 오른쪽 가장자리와, 그 가장자리를 잡고 있는지
    pub tree_edge: f32,
    pub tree_held: bool,
    pub tree_need: f32,
    /// 이번 화면에서 고른 트리 줄의 자리와 그 줄의 반응 id. 강조색 알약이 이 자리로 미끄러진다
    pub tree_chosen: Option<(egui::Rect, egui::Id)>,
    pub collapsed: BTreeSet<String>,
    /// 트리의 폴더(체크포인트, LoRA). 모델 목록을 읽을 때 함께 읽는다
    folders: [Vec<String>; 2],
    /// 새 폴더 이름을 적는 중
    /// CivitAI에서 확인한 업데이트와, 업데이트가 있는 모델의 수
    pub updates: atelier_core::model_updates::Updates,
    pub pending: HashMap<PathBuf, usize>,
    pub updates_only: bool,
    pub checking: Option<crate::updates_ui::Checking>,
    /// 같은 파일을 찾는 중
    pub finding: bool,
    /// 저장한 레시피, 위 알약에서 보고 있는 칸, 레시피 칸에서 고른 것
    pub recipes: Vec<atelier_core::recipes::Entry>,
    pub shelf: Shelf,
    /// 받기 칸의 왼쪽 목록에서 고른 묶음(없으면 전체)
    pub get_group: Option<String>,
    pub recipe: Option<String>,
    /// 레시피 칸의 계열 거르기와 정렬. 모델 칸의 것과 따로다
    pub recipe_family: Option<String>,
    pub recipe_by_date: bool,
    pub recipe_reverse: bool,
    /// 링크로 받다가 실패한 것과, 대기열에 마지막으로 그린 줄
    pub failed: Vec<crate::queue_ui::Failed>,
    pub queue: Vec<crate::queue_ui::Row>,
    /// 다른 화면에서 고르고 온 항목이 보이게 목록을 옮긴다
    pub reveal: bool,
    /// 흐림을 풀고 본 그림
    pub shown: HashSet<PathBuf>,
    /// 저장이나 조회가 진행 중인 모델
    pub busy: HashSet<PathBuf>,
    /// 그중 정보 파일만 저장하는 일. 순식간이라 진행 표시를 하지 않고, 미리보기도 다시 읽지 않는다
    pub saving: HashSet<PathBuf>,
    /// 표지를 바꾸는 중인 모델. 빨리 끝나서 상세창을 흐리게 하지 않는다
    pub covering: HashSet<PathBuf>,
    /// 미리보기로 쓸 그림을 고르는 중인 모델
    pub preview_for: Option<PathBuf>,
    /// 예시 그림에서 추론한 체크포인트 권장값(해시별). 예시가 바뀌면 비운다
    pub guesses: std::cell::RefCell<HashMap<String, model_info::Guess>>,
    /// 일괄 받기가 진행 중이다
    pub bulk: Option<Bulk>,
    /// 마지막으로 파일에 적은 보기 설정(바뀌었을 때만 다시 적는다)
    saved_view: String,
}

impl Default for ModelsState {
    fn default() -> Self {
        ModelsState {
            kind: Kind::Lora,
            search: String::new(),
            base: None,
            folder: None,
            tag: None,
            stash: [(None, None), (None, None)],
            favorites: false,
            selected: None,
            cursor: None,
            sheet: Default::default(),
            picked: None,
            card_rects: Vec::new(),
            show_hidden: false,
            tree_fit: crate::model_folders::TREE_WIDTH,
            tree_drag: None,
            tree_edge: 0.0,
            tree_held: false,
            tree_need: f32::MAX,
            tree_chosen: None,
            collapsed: BTreeSet::new(),
            folders: Default::default(),
            updates: Default::default(),
            pending: HashMap::new(),
            updates_only: false,
            checking: None,
            finding: false,
            recipes: Vec::new(),
            shelf: Shelf::Models,
            get_group: None,
            recipe: None,
            recipe_family: None,
            recipe_by_date: false,
            recipe_reverse: false,
            failed: Vec::new(),
            queue: Vec::new(),
            reveal: false,
            shown: HashSet::new(),
            busy: HashSet::new(),
            saving: HashSet::new(),
            covering: HashSet::new(),
            guesses: Default::default(),
            preview_for: None,
            bulk: None,
            saved_view: String::new(),
        }
    }
}

/// 상세창에서 고치는 값
#[derive(Debug, Clone, Default)]
pub struct InfoDraft {
    pub custom_name: String,
    /// 한 줄에 한 묶음
    pub trigger: String,
    pub use_strength: bool,
    pub strength: f64,
    /// 권장 강도의 범위(편집에서 벗어나면 숫자가 붉어진다)
    pub use_range: bool,
    pub strength_min: f64,
    pub strength_max: f64,
    /// 체크포인트의 권장 스텝·CFG·샘플러·스케줄러.
    /// 직접 적지 않았으면 예시 그림에서 추론한 값(`guess`)이 들어 있고, 추론값과 같은 값은 저장하지 않는다
    pub steps: f64,
    pub steps_min: f64,
    pub steps_max: f64,
    pub cfg: f64,
    pub cfg_min: f64,
    pub cfg_max: f64,
    /// 직접 지정한 추천 샘플러·스케줄러(첫 번째가 모델을 고를 때 들어간다)
    pub samplers: Vec<String>,
    pub schedulers: Vec<String>,
    pub clip_skip: f64,
    pub guess: atelier_core::model_info::Guess,
    /// 되돌리기가 돌아가는 값: 추론값, 추론하지 못한 항목은 계열 기본값
    pub defaults: atelier_core::model_info::Guess,
    pub notes: String,
    /// 쉼표로 구분한 태그
    pub tags: String,
    pub favorite: bool,
}

pub enum ModelAction {
    Rescan,
    /// 생성 설정이나 선택 목록의 LoRA 메뉴
    Lora(String, LoraPick),
    Edit(PathBuf),
    /// 생성 설정에 추가(LoRA) 또는 적용(모델)
    Use(PathBuf),
    Favorite(PathBuf, bool),
    /// 알림 없이 적는다. 뒤의 값은 예전 LoRA 메모를 옮겨 적었는지
    Quiet(PathBuf, Edit, bool),
    /// 상세창을 열 때 생성 정보가 없는 예시가 있으면 한 번 받아 채운다
    ExampleMeta(PathBuf),
    /// 예시 하나를 표지로
    Cover(PathBuf, String),
    /// 예시 하나의 성인 등급
    ExampleLevel(PathBuf, String, u32),
    /// 카드에서 고친 값을 조용히 적는다(저장했다는 알림 없음)
    SaveQuietly(PathBuf, Edit),
    Civitai(PathBuf),
    /// 모델과 LoRA 전체의 정보를 일괄로 받는다: 확인 창, 시작, 중단
    CivitaiAll,
    StopBulk,
    PickPreview(PathBuf),
    OpenPage(String),
    NameStyle(NameStyle),
}

impl From<ModelAction> for Action {
    fn from(action: ModelAction) -> Action {
        Action::Model(Box::new(action))
    }
}

const MODEL_SORTS: [ModelSort; 4] = [
    ModelSort::Name,
    ModelSort::Newest,
    ModelSort::Published,
    ModelSort::Used,
];
const SORT_WIDTH: f32 = 100.0;

fn model_sort_name(sort: ModelSort) -> String {
    match sort {
        ModelSort::Name => t!("sort.name"),
        ModelSort::Newest => t!("sort.newest"),
        ModelSort::Published => t!("sort.published"),
        ModelSort::Used => t!("sort.used"),
    }
}

pub(crate) fn name_styles() -> [(NameStyle, String); 3] {
    [
        (NameStyle::Path, t!("models.names.path")),
        (NameStyle::Metadata, t!("models.names.metadata")),
        (NameStyle::Custom, t!("models.names.custom")),
    ]
}

/// 쉼표로 나눈 태그. 빈 칸과 중복은 버린다.
pub fn split_tags(text: &str) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    for tag in text
        .split([',', '，'])
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        if !tags.iter().any(|t| t == tag) {
            tags.push(tag.to_owned());
        }
    }
    tags
}

pub fn trigger_lines(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

/// 사용자 지정 이름을 비웠을 때 쓰게 될 이름: 메타데이터의 이름, 없으면 파일 이름
pub fn fallback_name(file: &ModelFile) -> String {
    if file.info.model_name.is_empty() {
        file.path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default()
    } else {
        file.info.model_name.clone()
    }
}

fn rounded(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// 저장할 권장 숫자. 0(없음)이나 추론값과 같은 값은 저장하지 않고(`Some(None)`은 지움), 저장된 것과 같으면 바꿀 것이 없다
fn recommend(value: f64, guess: Option<f64>, stored: Option<f64>) -> Option<Option<f64>> {
    let value = rounded(value);
    let target = (value != 0.0 && guess.map(rounded) != Some(value)).then_some(value);
    Some(target).filter(|t| *t != stored)
}

/// 정보 파일에 있는 값과 다른 항목만 담는다.
pub fn changes(file: &ModelFile, draft: &InfoDraft) -> Edit {
    let info = &file.info;
    // 기본 이름 그대로면 사용자 지정은 비운 것으로 본다
    let custom = {
        let typed = draft.custom_name.trim();
        if typed == fallback_name(file) {
            ""
        } else {
            typed
        }
    };
    let words = trigger_lines(&draft.trigger);
    let strength = draft
        .use_strength
        .then_some((draft.strength * 100.0).round() / 100.0);
    Edit {
        custom_name: Some(custom.to_owned()).filter(|n| *n != info.custom_name),
        notes: Some(draft.notes.clone()).filter(|n| *n != info.notes),
        tags: Some(split_tags(&draft.tags)).filter(|t| *t != info.tags),
        favorite: Some(draft.favorite).filter(|f| *f != info.favorite),
        trigger_words: Some(words).filter(|w| *w != info.trigger_words),
        strength: Some(strength).filter(|s| *s != info.strength),
        strength_min: Some(
            draft
                .use_range
                .then_some((draft.strength_min * 100.0).round() / 100.0),
        )
        .filter(|v| *v != info.strength_min),
        strength_max: Some(
            draft
                .use_range
                .then_some((draft.strength_max * 100.0).round() / 100.0),
        )
        .filter(|v| *v != info.strength_max),
        cfg: recommend(draft.cfg, draft.guess.cfg, info.cfg),
        cfg_min: recommend(draft.cfg_min, draft.guess.cfg_min, info.cfg_min),
        cfg_max: recommend(draft.cfg_max, draft.guess.cfg_max, info.cfg_max),
        steps: recommend(draft.steps, draft.guess.steps, info.steps),
        steps_min: recommend(draft.steps_min, draft.guess.steps_min, info.steps_min),
        steps_max: recommend(draft.steps_max, draft.guess.steps_max, info.steps_max),
        samplers: Some(draft.samplers.clone()).filter(|v| *v != info.samplers),
        schedulers: Some(draft.schedulers.clone()).filter(|v| *v != info.schedulers),
        clip_skip: recommend(
            draft.clip_skip,
            Some(model_info::CLIP_SKIP_DEFAULT),
            info.clip_skip,
        ),
        ..Edit::default()
    }
}

impl ModelsState {
    /// `config\window.json`에 적어 둔 분류·계열·폴더·즐겨찾기 보기를 읽는다
    pub fn load(root: &Path) -> ModelsState {
        let mut state = ModelsState {
            updates: atelier_core::model_updates::load(root),
            recipes: atelier_core::recipes::list(root, &[]),
            ..ModelsState::default()
        };
        if let Some(view) = crate::viewer::load_state(root, "models") {
            state.kind = if view.get("kind").and_then(|v| v.as_str()) == Some("checkpoint") {
                Kind::Checkpoint
            } else {
                Kind::Lora
            };
            let text = |key: &str| view.get(key)?.as_str().map(str::to_owned);
            state.base = text("base");
            state.recipe_family = text("recipe_family");
            state.folder = text("folder");
            let on = |key: &str| view.get(key).and_then(|v| v.as_bool()) == Some(true);
            state.shelf = if on("get") {
                Shelf::Get
            } else if on("recipes") {
                Shelf::Recipes
            } else {
                Shelf::Models
            };
            state.get_group = text("get_group");
            state.tree_fit = view
                .get("tree_fit")
                .and_then(serde_json::Value::as_f64)
                .map_or(crate::model_folders::TREE_WIDTH, |w| w as f32);
            state.tree_drag = view
                .get("tree_drag")
                .and_then(serde_json::Value::as_f64)
                .map(|w| w as f32);
            if let Some(list) = view.get("collapsed").and_then(|v| v.as_array()) {
                state.collapsed = list
                    .iter()
                    .filter_map(|v| v.as_str().map(str::to_owned))
                    .collect();
            }
            state.favorites = view
                .get("favorites")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            state.search = text("search").unwrap_or_default();
            state.recipe_by_date = on("recipe_by_date");
            state.recipe_reverse = on("recipe_reverse");
            for (index, key) in ["checkpoint", "lora"].into_iter().enumerate() {
                if let Some(saved) = view.get("stash").and_then(|s| s.get(key)) {
                    let pick = |name: &str| saved.get(name)?.as_str().map(str::to_owned);
                    state.stash[index] = (pick("base"), pick("folder"));
                }
            }
        }
        state.saved_view = state.view_json().to_string();
        state
    }

    fn view_json(&self) -> serde_json::Value {
        serde_json::json!({
            "kind": if self.kind == Kind::Checkpoint { "checkpoint" } else { "lora" },
            "recipes": self.shelf == Shelf::Recipes,
            "recipe_family": self.recipe_family,
            "recipe_by_date": self.recipe_by_date,
            "recipe_reverse": self.recipe_reverse,
            "get": self.shelf == Shelf::Get,
            "get_group": self.get_group,
            "base": self.base,
            "folder": self.folder,
            "favorites": self.favorites,
            "search": self.search,
            "tree_fit": self.tree_fit.round(),
            "tree_drag": self.tree_drag.map(f32::round),
            "collapsed": self.collapsed,
            "stash": {
                "checkpoint": { "base": self.stash[0].0, "folder": self.stash[0].1 },
                "lora": { "base": self.stash[1].0, "folder": self.stash[1].1 },
            },
        })
    }

    pub fn search_text(&self) -> &str {
        self.search.trim()
    }

    pub fn folders_of(&self, kind: Kind) -> &[String] {
        &self.folders[usize::from(kind != Kind::Checkpoint)]
    }

    pub fn read_folders(&mut self, model_root: &Path) {
        self.folders = [Kind::Checkpoint, Kind::Lora]
            .map(|kind| atelier_core::model_ops::folders(model_root, kind));
    }

    /// 분류를 바꾼다. 떠나는 분류의 계열·폴더는 두었다가 돌아오면 되살린다
    fn switch_kind(&mut self, kind: Kind) {
        let slot = |kind: Kind| usize::from(kind != Kind::Checkpoint);
        if kind == self.kind {
            return;
        }
        let left = (self.base.take(), self.folder.take());
        self.stash[slot(self.kind)] = left;
        (self.base, self.folder) = std::mem::take(&mut self.stash[slot(kind)]);
        self.kind = kind;
        self.selected = None;
        self.cursor = None;
        self.picked = None;
        self.show_hidden = false;
    }

    /// 오래 걸려 진행을 보여야 하는 일을 하는 중
    pub fn working(&self, path: &Path) -> bool {
        self.busy.contains(path) && !self.saving.contains(path) && !self.covering.contains(path)
    }
}

impl App {
    /// 모델 폴더를 다시 읽는다. 다른 프로그램이 고친 정보도 이때 반영된다.
    pub fn rescan_models(&self) {
        jobs::scan_models(
            self.library.root.clone(),
            self.config.model_root.clone(),
            self.report.clone(),
        );
    }

    /// 미리보기의 위치와 흐림 처리를 목록 그리기에 알린다.
    pub fn refresh_previews(&mut self) {
        self.refresh_adult();
        self.thumbs.listed = self.model_library.previews();
        self.thumbs.blurred = if self.config.blur_adult {
            self.model_library.adult_previews()
        } else {
            HashSet::new()
        };
    }

    /// 이 LoRA를 지금 작품의 생성 설정에 추가할 수 없는 까닭
    pub fn why_not_use(
        &self,
        kind: Kind,
        root_folder: &str,
        name: &str,
        base_model: &str,
    ) -> Option<String> {
        let Some(editor) = &self.editor else {
            return Some(t!("models.use.no_work"));
        };
        let Some(settings) = &editor.draft.settings else {
            return Some(t!("models.use.no_preset"));
        };
        let Some(profile) = self.profiles.iter().find(|p| p.id == settings.profile) else {
            return Some(t!("models.use.no_preset"));
        };
        let fits = match kind {
            Kind::Lora => profile.accepts_lora(name, base_model),
            Kind::Checkpoint => {
                model_files::folders_for(&profile.models.node).contains(&root_folder)
                    && profile.accepts_model(name, base_model)
            }
        };
        if !fits {
            return Some(t!(
                "models.use.incompatible",
                preset = widgets::preset_name(profile)
            ));
        }
        match kind {
            Kind::Lora if settings.loras.iter().any(|l| l.name == name) => {
                Some(t!("models.use.added"))
            }
            Kind::Checkpoint if settings.model == name => Some(t!("models.use.applied")),
            _ => None,
        }
    }

    /// 예시 그림의 생성 정보에서 추론한 권장값
    pub fn guess_for(&self, file: &ModelFile) -> model_info::Guess {
        let key = &file.info.sha256;
        if key.is_empty() {
            return model_info::Guess::default();
        }
        if let Some(found) = self.models.guesses.borrow().get(key) {
            return found.clone();
        }
        let guess =
            model_info::guess_recommended(&model_info::examples(&self.library.root, &file.info));
        self.models
            .guesses
            .borrow_mut()
            .insert(key.clone(), guess.clone());
        guess
    }

    /// 직접 적은 권장값에 적지 않은 것만 추론값으로 채운 정보
    pub fn recommended_for(&self, file: &ModelFile) -> model_info::Info {
        file.info.filled(&self.guess_for(file))
    }

    /// 새로 추가하는 LoRA. 저장해 둔 권장 강도와 트리거를 넣는다.
    pub fn new_lora(&self, name: &str) -> Lora {
        let values =
            model_library::defaults(self.model_library.lora(name), self.lora_notes.get(name));
        Lora {
            name: name.to_owned(),
            enabled: true,
            strength_model: values.strength.unwrap_or(1.0),
            strength_clip: None,
            trigger: values.trigger,
        }
    }

    /// LoRA 메뉴를 만들 때 필요한 (정보를 찾았는지, 트리거가 있는지)
    pub fn lora_facts(&self, name: &str) -> (bool, bool) {
        let file = self.model_library.lora(name);
        let trigger = model_library::defaults(file, self.lora_notes.get(name)).trigger;
        (file.is_some(), !trigger.is_empty())
    }

    pub fn why_not_add_lora(&self, name: &str) -> Option<String> {
        self.why_not_use(
            Kind::Lora,
            "loras",
            name,
            self.model_library.base_model(Kind::Lora.folders(), name),
        )
    }

    pub fn draft_for(&self, file: &ModelFile) -> InfoDraft {
        let old = (file.kind == Kind::Lora)
            .then(|| self.lora_notes.get(&file.name))
            .flatten();
        let values = model_library::defaults(Some(file), old);
        // 예전 메모의 트리거는 한 묶음으로, 정보 파일의 트리거는 묶음마다 한 줄로 보인다
        // 내용이 같으면 정보 파일의 묶음을 그대로 둔다
        let own = old.is_some_and(|n| {
            !n.trigger.trim().is_empty() && n.trigger.trim() != file.info.trigger_words.join(", ")
        });
        // 체크포인트는 적지 않은 권장값을 예시 그림에서 추론해 보인다
        let guess = if file.kind == Kind::Checkpoint {
            self.guess_for(file)
        } else {
            atelier_core::model_info::Guess::default()
        };
        let defaults = if file.kind == Kind::Checkpoint {
            guess.or(&atelier_core::model_info::family_defaults(
                &file.info.base_model,
            ))
        } else {
            atelier_core::model_info::Guess::default()
        };
        let shown = file.info.filled(&defaults);
        InfoDraft {
            // 지금 보이는 이름이 글자로 들어 있어 그대로 고친다
            custom_name: if file.info.custom_name.is_empty() {
                fallback_name(file)
            } else {
                file.info.custom_name.clone()
            },
            trigger: if own {
                values.trigger
            } else {
                file.info.trigger_words.join("\n")
            },
            use_strength: values.strength.is_some(),
            strength: values.strength.unwrap_or(1.0),
            use_range: file.info.strength_min.is_some() || file.info.strength_max.is_some(),
            strength_min: file.info.strength_min.unwrap_or(0.0),
            strength_max: file.info.strength_max.unwrap_or(1.0),
            steps: shown.steps.unwrap_or(0.0),
            steps_min: shown.steps_min.unwrap_or(0.0),
            steps_max: shown.steps_max.unwrap_or(0.0),
            cfg: shown.cfg.unwrap_or(0.0),
            cfg_min: shown.cfg_min.unwrap_or(0.0),
            cfg_max: shown.cfg_max.unwrap_or(0.0),
            samplers: file.info.samplers.clone(),
            schedulers: file.info.schedulers.clone(),
            clip_skip: file.info.clip_skip.unwrap_or(model_info::CLIP_SKIP_DEFAULT),
            guess,
            defaults,
            notes: values.memo,
            tags: file.info.tags.join(", "),
            favorite: file.info.favorite,
        }
    }

    /// 모델과 LoRA 전체를 한 파일씩 조회하기 시작한다.
    fn start_bulk(&mut self) {
        let mut queue: Vec<PathBuf> = self
            .model_library
            .files
            .iter()
            .filter(|f| !f.info.broken && !f.info.no_civitai)
            .map(|f| f.path.clone())
            .collect();
        queue.reverse();
        self.models.bulk = Some(Bulk {
            total: queue.len(),
            queue,
            ..Bulk::default()
        });
        self.advance_bulk();
    }

    /// 끝난 결과를 센다.
    fn count_bulk(&mut self, result: &Result<String, String>) {
        let (missing, with_preview) = (
            t!("models.civitai.not_found"),
            t!("models.civitai.done_preview"),
        );
        if let Some(bulk) = self.models.bulk.as_mut() {
            match result {
                Ok(message) if *message == missing => bulk.missing += 1,
                Ok(message) => {
                    bulk.found += 1;
                    bulk.previews += usize::from(*message == with_preview);
                }
                Err(_) => bulk.failed += 1,
            }
            bulk.current = None;
        }
    }

    /// 다음 파일을 시작하거나, 다 끝났으면 결과를 알린다.
    fn advance_bulk(&mut self) {
        loop {
            let Some(bulk) = self.models.bulk.as_mut() else {
                return;
            };
            let Some(path) = bulk.queue.pop() else { break };
            bulk.current = Some(path.clone());
            self.start_model_job(path.clone(), ModelJob::Civitai);
            if self.models.busy.contains(&path) {
                return;
            }
            // 이미 다른 작업 중인 파일은 건너뛴다
            if let Some(bulk) = self.models.bulk.as_mut() {
                bulk.current = None;
            }
        }
        if let Some(bulk) = self.models.bulk.take() {
            self.say(&t!(
                "models.bulk.done",
                found = bulk.found,
                previews = bulk.previews,
                missing = bulk.missing,
                failed = bulk.failed
            ));
        }
    }

    /// 상태창에 보일 모델 작업의 진행. 순식간인 저장은 빼고 알린다.
    /// 진행 알약에 보일 모델 일. 일괄 받기는 따로 쌓이는 알약(`App::work_pills`)에 보인다
    pub fn model_progress(&self) -> Option<String> {
        if self.models.bulk.is_some() {
            return None;
        }
        self.models
            .busy
            .iter()
            .any(|path| !self.models.saving.contains(path))
            .then(|| t!("models.busy"))
    }

    fn start_model_job(&mut self, path: PathBuf, job: ModelJob) {
        let Some(file) = self.model_library.by_path(&path).cloned() else {
            self.problem(t!("models.gone"));
            return;
        };
        if self.models.busy.insert(path.clone()) {
            // 정보 파일이 없으면 첫 저장 때 모델 전체를 읽어야 해서 진행을 보인다
            if matches!(job, ModelJob::Cover(..)) {
                self.models.covering.insert(path.clone());
            }
            if matches!(job, ModelJob::Save(..) | ModelJob::Quiet(..)) && file.info.has_meta {
                self.models.saving.insert(path);
            }
            jobs::run_model_job(self.library.root.clone(), file, job, self.report.clone());
        }
    }

    /// 저장이나 조회가 끝났다.
    pub fn model_job_done(&mut self, path: &Path, edited: bool, result: Result<String, String>) {
        self.models.busy.remove(path);
        self.models.covering.remove(path);
        self.models.sheet.examples_changed(path);
        self.models.guesses.borrow_mut().clear();
        // 일괄 받기 중인 파일이면 알림 대신 진행만 센다
        let in_bulk = self
            .models
            .bulk
            .as_ref()
            .is_some_and(|b| b.current.as_deref() == Some(path));
        self.model_library.reread(path);
        // 미리보기가 바뀔 수 있는 일만 다시 읽는다. 저장마다 읽으면 카드가 깜빡인다
        if !self.models.saving.remove(path) {
            self.thumbs.clear();
            self.images.reload(&path.with_extension("webp"));
        }
        self.refresh_previews();
        if in_bulk {
            self.count_bulk(&result);
            self.advance_bulk();
            return;
        }
        match result {
            Ok(message) => {
                // 예전 'LoRA 메모'의 값은 정보 파일로 옮겼으므로 지운다
                if edited {
                    let name = self
                        .model_library
                        .by_path(path)
                        .filter(|f| f.kind == Kind::Lora)
                        .map(|f| f.name.clone());
                    if let Some(name) = name.filter(|n| self.lora_notes.contains_key(n)) {
                        self.lora_notes.remove(&name);
                        if let Err(error) = atelier_core::config::save_lora_notes(
                            &self.library.root,
                            &self.lora_notes,
                        ) {
                            self.problem(error.to_string());
                        }
                    }
                }
                self.say(&message);
            }
            Err(error) => self.problem(error),
        }
    }

    pub fn handle_model(
        &mut self,
        ctx: &egui::Context,
        action: ModelAction,
    ) -> atelier_core::Result<()> {
        match action {
            ModelAction::Rescan => {
                self.thumbs.clear();
                self.rescan_models();
            }
            ModelAction::Lora(name, pick) => {
                let path = self.model_library.lora(&name).map(|f| f.path.clone());
                match (pick, path) {
                    (LoraPick::CopyTrigger, _) => {
                        let words = model_library::defaults(
                            self.model_library.lora(&name),
                            self.lora_notes.get(&name),
                        )
                        .trigger;
                        ctx.copy_text(words);
                        self.say(&t!("models.copied"));
                    }
                    (LoraPick::Add, _) => {
                        if self.why_not_add_lora(&name).is_none() {
                            let lora = self.new_lora(&name);
                            let work = self
                                .editor
                                .as_ref()
                                .map(|e| e.work.name.clone())
                                .unwrap_or_default();
                            if let Some(settings) =
                                self.editor.as_mut().and_then(|e| e.draft.settings.as_mut())
                            {
                                settings.loras.push(lora);
                                self.say(&t!("models.used", work = work));
                            }
                        }
                    }
                    (LoraPick::Edit, Some(path)) => {
                        return self.handle_model(ctx, ModelAction::Edit(path));
                    }
                    (LoraPick::Reveal, Some(path)) => {
                        self.actions.push(Action::Reveal(path));
                    }
                    (LoraPick::Page, Some(path)) => {
                        if let Some(url) = self
                            .model_library
                            .by_path(&path)
                            .and_then(|f| model_info::civitai_page(&f.info))
                        {
                            return self.handle_model(ctx, ModelAction::OpenPage(url));
                        }
                    }
                    // '목록에서 빼기'는 목록을 그리는 곳에서 처리한다
                    _ => {}
                }
            }
            // 어느 화면에서든 그 자리에 상세창을 연다
            ModelAction::Edit(path) => {
                if self.model_library.by_path(&path).is_some() {
                    // 뒤 화면의 글 칸에 남은 초점이 Esc를 가져가지 않게 놓는다
                    if let Some(focus) = ctx.memory(|m| m.focused()) {
                        ctx.memory_mut(|m| m.surrender_focus(focus));
                    }
                    self.models.cursor = Some(path.clone());
                    self.models.selected = Some(path);
                }
            }
            ModelAction::Use(path) => {
                let Some(file) = self.model_library.by_path(&path).cloned() else {
                    return Ok(());
                };
                match file.kind {
                    Kind::Lora => {
                        return self.handle_model(ctx, ModelAction::Lora(file.name, LoraPick::Add));
                    }
                    Kind::Checkpoint => {
                        if self
                            .why_not_use(
                                file.kind,
                                file.root_folder,
                                &file.name,
                                &file.info.base_model,
                            )
                            .is_none()
                        {
                            let work = self
                                .editor
                                .as_ref()
                                .map(|e| e.work.name.clone())
                                .unwrap_or_default();
                            let recommended = self.recommended_for(&file);
                            if let Some(settings) =
                                self.editor.as_mut().and_then(|e| e.draft.settings.as_mut())
                            {
                                crate::model_library::apply_recommended(settings, &recommended);
                                self.actions.push(Action::RememberModel(
                                    settings.profile.clone(),
                                    file.name.clone(),
                                ));
                                settings.model = file.name;
                                self.say(&t!("models.used", work = work));
                            }
                        }
                    }
                }
            }
            ModelAction::Favorite(path, favorite) => {
                crate::applog::action("favorite model");
                self.start_model_job(
                    path,
                    ModelJob::Save(Edit {
                        favorite: Some(favorite),
                        ..Edit::default()
                    }),
                );
            }
            ModelAction::Quiet(path, edit, migrated) => {
                self.start_model_job(path, ModelJob::Quiet(edit, migrated));
            }
            ModelAction::Cover(path, name) => self.start_model_job(path, ModelJob::Cover(name)),
            ModelAction::ExampleLevel(path, name, level) => {
                self.start_model_job(path, ModelJob::ExampleLevel(name, level));
            }
            ModelAction::ExampleMeta(path) => {
                // 상세창이 읽기 전용이 되지 않게 바쁨 표시 없이 조용히 한다
                if self.config.civitai_lookup
                    && let Some(file) = self.model_library.by_path(&path).cloned()
                {
                    self.models.saving.insert(path);
                    jobs::run_model_job(
                        self.library.root.clone(),
                        file,
                        ModelJob::ExampleMeta,
                        self.report.clone(),
                    );
                }
            }
            ModelAction::SaveQuietly(path, edit) => {
                self.start_model_job(path, ModelJob::Save(edit));
            }
            ModelAction::Civitai(path) => {
                if self.config.civitai_lookup {
                    self.start_model_job(path, ModelJob::Civitai);
                }
            }
            ModelAction::CivitaiAll => {
                let any = self.model_library.files.iter().any(|f| !f.info.broken);
                if any && self.config.civitai_lookup && self.models.bulk.is_none() {
                    self.start_bulk();
                }
            }
            ModelAction::StopBulk => {
                if let Some(bulk) = self.models.bulk.as_mut() {
                    bulk.queue.clear();
                }
            }
            ModelAction::PickPreview(path) => {
                let folder = path.parent().map(Path::to_path_buf);
                self.models.preview_for = Some(path);
                self.handle(
                    ctx,
                    Action::Pick(PickTarget::ModelPreview, Pick::Picture, folder),
                )?;
            }
            ModelAction::OpenPage(url) => crate::shell::open_web_page(&url)?,
            ModelAction::NameStyle(style) => {
                self.config.model_names = style;
                if let Some(options) = self.options.as_mut() {
                    options.config.model_names = style;
                }
                self.config.save(&self.library.root)?;
            }
        }
        Ok(())
    }

    pub fn preview_picked(&mut self, source: PathBuf) {
        if let Some(path) = self.models.preview_for.take() {
            self.start_model_job(path, ModelJob::Preview(source));
        }
    }

    // ───────────── 화면 ─────────────

    /// 왼쪽 판 맨 위의 분류(체크포인트·LoRA·레시피·받기)
    pub fn model_sections(&mut self, ui: &mut egui::Ui) {
        let count = |kind| {
            self.model_library
                .files
                .iter()
                .filter(|f| f.kind == kind)
                .count()
        };
        // 셋째 칸은 레시피, 넷째 칸은 받기 목록이다. 개수는 폴더 줄처럼 오른쪽에 작게 놓는다
        let items = [
            (t!("editor.model"), Some(count(Kind::Checkpoint))),
            (t!("editor.lora"), Some(count(Kind::Lora))),
            (t!("recipes.title"), Some(self.models.recipes.len())),
            (t!("models.kind.get"), None),
        ];
        let at = match self.models.shelf {
            // 업데이트를 묶음으로 보는 동안에는 어느 줄도 고르지 않은 모양이다
            Shelf::Models if self.models.updates_only => usize::MAX,
            Shelf::Models => usize::from(self.models.kind == Kind::Lora),
            Shelf::Recipes => 2,
            Shelf::Get => 3,
        };
        if let Some(at) = self.section_rows(ui, &items, at) {
            self.models.updates_only = false;
            self.models.shelf = match at {
                2 => Shelf::Recipes,
                3 => Shelf::Get,
                _ => Shelf::Models,
            };
            self.models.recipe = None;
            if at == 3 {
                // 설치 여부를 새로 확인한다
                self.check_installed();
            }
            if at >= 2 {
                self.models.selected = None;
                self.end_model_selection();
            } else {
                let kind = [Kind::Checkpoint, Kind::Lora][at];
                self.models.switch_kind(kind);
            }
        }
    }

    fn models_toolbar(&mut self, ui: &mut egui::Ui) {
        let distinct = |pick: fn(&ModelFile) -> &str| -> Vec<String> {
            let mut values: Vec<String> = self
                .model_library
                .files
                .iter()
                .filter(|f| self.models.updates_only || f.kind == self.models.kind)
                .map(|f| pick(f).to_owned())
                .filter(|v| !v.is_empty())
                .collect();
            values.sort_by_key(|v| v.to_lowercase());
            values.dedup();
            values
        };
        let bases = distinct(|f| f.info.base_model.as_str());
        let mut tags: Vec<String> = self
            .model_library
            .files
            .iter()
            .filter(|f| self.models.updates_only || f.kind == self.models.kind)
            .flat_map(|f| f.info.tags.iter().cloned())
            .collect();
        tags.sort_by_key(|t| t.to_lowercase());
        tags.dedup();
        // 갤러리와 같은 기준: 좁으면 검색 칸과 걸러 보기 칸이 함께 줄어든다
        let narrow = ui.available_width() < 1060.0;
        let narrowed = |wide: f32| if narrow { 108.0 } else { wide };
        // 폴더를 다시 읽은 뒤 없어진 값이 걸러내기만 하고 보이지 않는 일이 없게 한다
        if !self.model_library.files.is_empty() {
            if self
                .models
                .base
                .as_ref()
                .is_some_and(|b| !bases.contains(b))
            {
                self.models.base = None;
            }
            if self
                .models
                .folder
                .as_ref()
                .is_some_and(|f| !self.models.folders_of(self.models.kind).contains(f))
            {
                self.models.folder = None;
            }
            if self.models.tag.as_ref().is_some_and(|t| !tags.contains(t)) {
                self.models.tag = None;
            }
        }
        let filter = |ui: &mut egui::Ui,
                      in_menu: bool,
                      id: &str,
                      width: f32,
                      all: String,
                      values: &[String],
                      chosen: &mut Option<String>| {
            let mut names = vec![all.clone()];
            names.extend(values.iter().cloned());
            let at = chosen
                .as_ref()
                .and_then(|c| values.iter().position(|v| v == c))
                .map_or(0, |i| i + 1);
            let picked = if in_menu {
                submenu(ui, names[at].clone(), &names, at)
            } else {
                widgets::dropdown_fit(ui, id, width, &names[at], &names, Some(at))
            };
            if let Some(index) = picked {
                *chosen = index.checked_sub(1).map(|i| values[i].clone());
            }
        };
        let bulk = self
            .models
            .bulk
            .as_ref()
            .map(|b| (b.total - b.queue.len(), b.total));
        // 검색·하트·정렬(역순)·계열·태그 | 이름 표시·링크로 받기·업데이트·선택·새로 고침·⋯.
        // 체크포인트·LoRA·레시피는 위 줄 왼쪽에 있다.
        // 일괄 받기·업데이트 확인·중복 찾기는 늘 「⋯」에 접혀 있고, 진행은 왼쪽 아래 알약에 보인다
        let mut items = vec![("search", 0), ("heart", 0), ("sort", 2), ("base", 3)];
        if !tags.is_empty() {
            items.push(("tags", 4));
        }
        items.extend([("line", 0), ("names", 7), ("link", 1)]);
        if !self.models.pending.is_empty() {
            items.push(("updates", 1));
        }
        items.extend([
            ("select", 2),
            ("refresh", 6),
            ("bulk", widgets::ALWAYS_FOLDED),
            ("check", widgets::ALWAYS_FOLDED),
            ("dups", widgets::ALWAYS_FOLDED),
        ]);
        // 레시피 칸에는 모델을 거르고 받는 도구가 해당하지 않는다
        match self.models.shelf {
            Shelf::Models => {}
            Shelf::Recipes => {
                items = vec![("search", 0), ("recipe_sort", 2), ("recipe_family", 3)];
            }
            // 받기 칸에는 도구줄이 없다. 닫히는 동안에만 보이는 줄로, 비우면 줄 높이가 줄어 아래 내용이 위로 튄다
            Shelf::Get => items.retain(|(key, _)| *key == "refresh"),
        }
        // 레시피 칸의 검색은 펼친 채 둔다
        let recipes = self.models.shelf == Shelf::Recipes;
        let mut families: Vec<String> = self
            .models
            .recipes
            .iter()
            .map(|e| e.recipe.family.clone())
            .filter(|f| !f.is_empty())
            .collect();
        families.sort_by_key(|f| f.to_lowercase());
        families.dedup();
        widgets::overflow_row(ui, "models_toolbar", &items, |ui, key, in_menu| match key {
            "line" if !in_menu => {
                ui.separator();
            }
            "line" => {}
            "search" => {
                // 너비는 갤러리의 검색 칸과 같다. 평소 접혀 있어 좁은 창에서도 펼친 너비를 줄이지 않는다
                let width = if in_menu {
                    crate::gallery::SEARCH_NARROW
                } else {
                    crate::gallery::SEARCH_WIDTH
                };
                let search = crate::look::search(&mut self.models.search)
                    .desired_width(width)
                    .id(egui::Id::unique("model_search"));
                ui.add(if in_menu {
                    search
                } else {
                    search.folding().keep_open(recipes)
                });
            }
            "base" => filter(
                ui,
                in_menu,
                "model_base",
                narrowed(BASE_WIDTH),
                t!("models.filter.base"),
                &bases,
                &mut self.models.base,
            ),
            "recipe_family" => {
                let before = self.models.recipe_family.clone();
                filter(
                    ui,
                    in_menu,
                    "recipe_family",
                    narrowed(crate::recipes_ui::FAMILY_WIDTH),
                    t!("models.filter.base"),
                    &families,
                    &mut self.models.recipe_family,
                );
                // 걸러져 안 보이는 것의 알약이 남지 않게 한다
                if before != self.models.recipe_family {
                    self.models.recipe = None;
                }
            }
            "recipe_sort" => {
                let names = [t!("sort.name"), t!("sort.created")];
                let at = usize::from(self.models.recipe_by_date);
                let reverse = self.models.recipe_reverse;
                let (picked, turned) = if in_menu {
                    let picked = submenu(ui, names[at].clone(), &names, at);
                    (picked, ui.button(t!("sort.reverse")).clicked())
                } else {
                    ui.horizontal(|ui| {
                        let picked = widgets::dropdown_fit(
                            ui,
                            "recipe_sort",
                            crate::recipes_ui::SORT_WIDTH,
                            &names[at],
                            &names,
                            Some(at),
                        );
                        (picked, widgets::sort_direction(ui, reverse))
                    })
                    .inner
                };
                if let Some(index) = picked {
                    self.models.recipe_by_date = index == 1;
                }
                self.models.recipe_reverse = reverse != turned;
            }
            "tags" => filter(
                ui,
                in_menu,
                "model_tag",
                narrowed(TAG_WIDTH),
                t!("gallery.tags.all"),
                &tags,
                &mut self.models.tag,
            ),
            "select" => {
                if widgets::toggle_pill(ui, self.models.picked.is_some(), t!("gallery.select"))
                    .clicked()
                {
                    if self.models.picked.is_some() {
                        self.end_model_selection();
                    } else {
                        self.models.picked = Some(BTreeSet::new());
                    }
                    if in_menu {
                        ui.close();
                    }
                }
            }
            "heart" => {
                widgets::heart_filter(ui, &mut self.models.favorites);
            }
            "link" => {
                if ui
                    .add_enabled(
                        self.config.download_enabled,
                        egui::Button::new(t!("models.link.button")),
                    )
                    .clicked()
                {
                    self.actions.push(Action::AskLink);
                    if in_menu {
                        ui.close();
                    }
                }
            }
            "sort" => {
                let names: Vec<String> = MODEL_SORTS.into_iter().map(model_sort_name).collect();
                let (sort, reverse) = (self.config.model_sort, self.config.model_sort_reverse);
                let at = MODEL_SORTS.iter().position(|s| *s == sort).unwrap_or(0);
                let (picked, turned) = if in_menu {
                    let picked = submenu(ui, names[at].clone(), &names, at);
                    (picked, ui.button(t!("sort.reverse")).clicked())
                } else {
                    ui.horizontal(|ui| {
                        let picked = widgets::dropdown_fit(
                            ui,
                            "model_sort",
                            SORT_WIDTH,
                            &names[at],
                            &names,
                            Some(at),
                        );
                        (picked, widgets::sort_direction(ui, reverse))
                    })
                    .inner
                };
                if picked.is_some() || turned {
                    self.set_model_sort(picked.map_or(sort, |i| MODEL_SORTS[i]), reverse != turned);
                }
            }
            // 모델과 LoRA의 정보를 CivitAI에서 한꺼번에 받는다(진행 중에는 중단)
            "bulk" => match bulk {
                Some((done, total)) => {
                    if ui
                        .button(t!("models.bulk.stop", done = done, total = total))
                        .clicked()
                    {
                        self.actions.push(ModelAction::StopBulk.into());
                        if in_menu {
                            ui.close();
                        }
                    }
                }
                None => {
                    if ui
                        .add_enabled(
                            self.config.civitai_lookup,
                            egui::Button::new(t!("models.bulk.start")),
                        )
                        .on_disabled_hover_text(t!("models.civitai.off"))
                        .clicked()
                    {
                        self.actions.push(ModelAction::CivitaiAll.into());
                        if in_menu {
                            ui.close();
                        }
                    }
                }
            },
            "updates" => {
                let count = self.models.pending.len();
                let on = self.models.updates_only;
                let label = t!("models.update.count", count = count);
                if widgets::toggle_pill(ui, on, label).clicked() {
                    // 켜면 두 분류의 업데이트가 한 화면에 모이고 트리는 아무것도 고르지 않은 모양이 된다
                    self.models.updates_only = !on;
                    self.models.selected = None;
                    self.models.cursor = None;
                }
            }
            "check" => {
                let running = self
                    .models
                    .checking
                    .as_ref()
                    .map(|c| t!("models.update.checking", done = c.done, total = c.total));
                let idle = running.is_none();
                let label = running.unwrap_or_else(|| t!("models.update.check"));
                if ui
                    .add_enabled(idle && self.config.civitai_lookup, egui::Button::new(label))
                    .clicked()
                {
                    self.start_update_check();
                    if in_menu {
                        ui.close();
                    }
                }
            }
            "dups" => {
                let finding = self.models.finding;
                let label = if finding {
                    t!("models.duplicates.finding")
                } else {
                    t!("models.duplicates.find")
                };
                if ui.add_enabled(!finding, egui::Button::new(label)).clicked() {
                    self.find_duplicates();
                    if in_menu {
                        ui.close();
                    }
                }
            }
            "names" => {
                let styles = name_styles();
                let names: Vec<String> = styles.iter().map(|(_, n)| n.clone()).collect();
                let at = styles
                    .iter()
                    .position(|(s, _)| *s == self.config.model_names)
                    .unwrap_or(0);
                let picked = if in_menu {
                    submenu(ui, t!("models.names"), &names, at)
                } else {
                    widgets::dropdown_fit(
                        ui,
                        "model_names",
                        NAMES_WIDTH,
                        &names[at],
                        &names,
                        Some(at),
                    )
                };
                if let Some(index) = picked {
                    self.actions
                        .push(ModelAction::NameStyle(styles[index].0).into());
                }
            }
            _ => {
                if ui.button(t!("common.refresh")).clicked() {
                    self.actions.push(ModelAction::Rescan.into());
                    if in_menu {
                        ui.close();
                    }
                }
            }
        });
    }

    pub fn models_screen(&mut self, ui: &mut egui::Ui) {
        // 트리 가장자리에는 선 없이 커서만 둔다
        let normal = crate::look::hide_resize_lines(ui);
        // 판은 폴더 줄 수만큼만 길어진다. 패널은 투명한 자리이고, 판은 안에서 그린다
        let side = egui::Frame::new().outer_margin(egui::Margin {
            left: crate::look::EDGE,
            right: 0,
            top: crate::look::GAP,
            bottom: crate::look::EDGE,
        });
        // 왼쪽 판은 분류를 담으므로 늘 열려 있다. 받기의 판은 너비를 바꾸지 않는다
        let get = self.models.shelf == Shelf::Get;
        let gap = crate::look::GAP;
        // 너비는 가장 긴 폴더 이름에 맞춘다. 틀의 안팎 여백을 더한다. 트리가 없는 분류(레시피)에서도
        // 모델 분류에서 잰 너비를 지켜 오가는 동안 줄지 않는다
        let chrome = f32::from(crate::look::EDGE) + 24.0;
        let need = Some(self.models.tree_need + chrome).filter(|n| *n < 10_000.0);
        let fit = need
            .unwrap_or(0.0)
            .max(self.models.tree_fit)
            .max(crate::model_folders::TREE_WIDTH);
        let (pressed, down, at) = ui.input(|i| {
            let p = &i.pointer;
            (p.any_pressed(), p.any_down(), p.interact_pos())
        });
        if !get && pressed && at.is_some_and(|p| (p.x - self.models.tree_edge).abs() <= 8.0) {
            self.models.tree_held = true;
        }
        let held = self.models.tree_held;
        let width = self.models.tree_drag.map_or(fit, |w| w.min(fit));
        // 잡고 끄는 동안에만 너비가 움직인다
        let range = if held {
            crate::model_folders::TREE_LEAST..=fit
        } else {
            width..=width
        };
        // 분류 줄과 폴더 줄이 이번에 필요한 너비를 다시 잰다
        self.models.tree_need = 0.0;
        let shown = egui::Panel::left("model_tree_panel")
            .frame(side)
            .default_size(width)
            .size_range(range)
            .resizable(!get)
            .drag_to_open(false)
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.set_style(normal.clone());
                let most = ui.available_height();
                let wide = ui.available_width();
                // 트리 판은 유리다(도구줄과 같은 조작 층)
                let behind = ui.painter().add(egui::Shape::Noop);
                let inner = egui::Frame::new()
                    .inner_margin(egui::Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_min_width(wide - 24.0);
                        ui.set_max_height(most - 24.0);
                        self.model_sections(ui);
                        match self.models.shelf {
                            Shelf::Get => {
                                ui.separator();
                                self.get_tree(ui);
                            }
                            Shelf::Models => {
                                ui.separator();
                                self.model_tree(ui);
                            }
                            Shelf::Recipes => {}
                        }
                    });
                let dark = ui.visuals().dark_mode;
                // 곡률은 옆의 목록 판과 같다(키 큰 판이 알약처럼 둥글어지지 않게)
                ui.painter()
                    .set(behind, crate::look::panel_shape(inner.response.rect, dark));
                inner.response.rect
            });
        self.models.tree_edge = shown.response.rect.right();
        if held {
            let now = shown.response.rect.width();
            if (now - width).abs() > 0.5 {
                self.models.tree_drag = Some(now).filter(|w| *w < fit - 0.5);
            }
            self.models.tree_held = down;
        }
        if self.models.shelf == Shelf::Models && self.models.tree_need > 0.0 {
            let measured = (self.models.tree_need + chrome).max(crate::model_folders::TREE_WIDTH);
            if (measured - self.models.tree_fit).abs() > 0.5 {
                self.models.tree_fit = measured;
                ui.ctx().request_repaint();
            }
        }
        // 도구줄과 목록은 왼쪽 판 오른쪽의 한 판이고 가는 선으로 가른다. 「받기」에는 도구줄이 없다
        let mut board = crate::look::board(
            ui,
            gap,
            crate::look::EDGE,
            crate::look::GAP,
            crate::look::EDGE,
        );
        board.inner_margin.bottom = 0;
        let mut tools = self.models.shelf != Shelf::Get;
        let grid = egui::CentralPanel::default().frame(board).show(ui, |ui| {
            ui.set_style(normal.clone());
            crate::look::on_card(ui);
            egui::Panel::top("models_bar")
                .frame(egui::Frame::new())
                .show_separator_line(false)
                .show_collapsible(ui, &mut tools, |ui| {
                    crate::look::on_card(ui);
                    // 이 칸은 단추 높이에 딱 맞는다. 올림으로 커진 윗부분이 잘리지 않게 판의 여백까지 넓힌다
                    let mut clip = ui.clip_rect();
                    clip.min.y -= 6.0;
                    ui.set_clip_rect(clip);
                    self.models_toolbar(ui);
                    crate::look::hairline(ui);
                });
            match self.models.shelf {
                Shelf::Recipes => self.recipe_grid(ui),
                Shelf::Get => {
                    egui::ScrollArea::vertical()
                        .id_salt(("get_list", &self.models.get_group))
                        .auto_shrink(false)
                        .content_margin(crate::look::list_foot(ui, "get", false))
                        .show(ui, |ui| self.models_list(ui));
                }
                Shelf::Models => self.model_grid(ui),
            }
        });
        self.model_select_bar(ui.ctx(), grid.response.rect);
        self.recipe_bar(ui.ctx(), grid.response.rect);
        // 보기 설정은 바뀐 때만 적는다
        let view = self.models.view_json();
        let text = view.to_string();
        if text != self.models.saved_view {
            self.models.saved_view = text;
            crate::viewer::save_state(&self.library.root, "models", view);
        }
    }

    /// 사용 횟수. LoRA Manager와 함께 쓰면 그쪽이 센 것(ComfyUI에서 쓴 것 포함)과 합친다
    fn uses(&self, file: &ModelFile) -> u64 {
        let shared = self.lm_usage.as_ref().map(|lm| {
            let counts = match file.kind {
                Kind::Checkpoint => &lm.checkpoints,
                Kind::Lora => &lm.loras,
            };
            counts
                .get(&file.info.sha256.to_lowercase())
                .copied()
                .unwrap_or(0)
        });
        self.usage.shown(file.kind, &file.name, shared)
    }

    fn set_model_sort(&mut self, sort: ModelSort, reverse: bool) {
        (self.config.model_sort, self.config.model_sort_reverse) = (sort, reverse);
        if let Some(options) = self.options.as_mut() {
            (options.config.model_sort, options.config.model_sort_reverse) = (sort, reverse);
        }
        if let Err(error) = self.config.save(&self.library.root) {
            self.problem(error.to_string());
        }
    }

    pub fn shown_models(&self) -> Vec<usize> {
        let state = &self.models;
        let query = state.search.trim().to_lowercase();
        let mut shown: Vec<usize> = self
            .model_library
            .files
            .iter()
            .enumerate()
            .filter(|(_, f)| state.updates_only || f.kind == state.kind)
            .filter(|(_, f)| state.base.as_ref().is_none_or(|b| f.info.base_model == *b))
            .filter(|(_, f)| {
                state.updates_only
                    || state
                        .folder
                        .as_ref()
                        .is_none_or(|folder| inside(&tree_key(f), folder))
            })
            .filter(|(_, f)| {
                state
                    .tag
                    .as_ref()
                    .is_none_or(|tag| f.info.tags.contains(tag))
            })
            .filter(|(_, f)| !state.favorites || f.info.favorite)
            .filter(|(_, f)| !state.updates_only || state.pending.contains_key(&f.path))
            .filter(|(_, f)| state.show_hidden || !f.info.hidden)
            .filter(|(_, f)| {
                query.is_empty() || model_library::search_text(Some(f), &f.name).contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
        let style = self.config.model_names;
        shown.sort_by_cached_key(|i| {
            let file = &self.model_library.files[*i];
            let first = match self.config.model_sort {
                ModelSort::Name => 0,
                // 2026-01-31 → 20260131
                ModelSort::Published => file.info.published.replace('-', "").parse().unwrap_or(0),
                ModelSort::Newest => file.modified,
                ModelSort::Used => self.uses(file),
            };
            // 최신·많이 쓴 것이 앞. 같으면 이름순
            (
                std::cmp::Reverse(first),
                model_library::display(Some(file), &file.name, style).to_lowercase(),
            )
        });
        if self.config.model_sort_reverse {
            shown.reverse();
        }
        // 게시일이 없는 모델은 어느 방향이든 날짜 있는 것 뒤에 둔다
        if self.config.model_sort == ModelSort::Published {
            shown.sort_by_key(|&i| self.model_library.files[i].info.published.is_empty());
        }
        if state.updates_only {
            // 체크포인트 묶음이 앞, 그 안의 차례는 그대로
            shown.sort_by_key(|&i| self.model_library.files[i].kind != Kind::Checkpoint);
        }
        shown
    }

    /// 체크포인트와 LoRA를 오가면 카드 칸 전체가 옆에서 밀려 들어온다(LoRA는 오른쪽에서, 체크포인트는 왼쪽에서)
    fn model_grid(&mut self, ui: &mut egui::Ui) {
        let id = ui.make_persistent_id("model_grid_slide");
        // 0 체크포인트, 1 LoRA, 2 업데이트 묶음
        let place = if self.models.updates_only {
            2_u8
        } else {
            u8::from(self.models.kind == Kind::Lora)
        };
        let before: Option<u8> = ui.data(|d| d.get_temp(id));
        if before.is_some_and(|before| before != place) {
            let toward = if before.is_some_and(|before| place > before) {
                1.0_f32
            } else {
                -1.0
            };
            ui.data_mut(|d| d.insert_temp(id.with("toward"), toward));
            crate::anim::restart_appear(ui.ctx(), id.with("at"));
        }
        ui.data_mut(|d| d.insert_temp(id, place));
        let p = crate::anim::appear(ui.ctx(), id.with("at"), crate::anim::MOVE);
        // 다 들어온 뒤에도 같은 자식 칸 안에서 그린다. 칸이 바뀌면 스크롤 위치를 찾는 번호가 달라져,
        // 미끄러지는 동안 맨 위가 보이다가 끝나는 순간 저장된 자리로 툭 튄다
        let toward: f32 = ui.data(|d| d.get_temp(id.with("toward"))).unwrap_or(1.0);
        let area = ui.available_rect_before_wrap();
        let shifted = area.translate(egui::vec2((1.0 - p) * toward * area.width() * 0.5, 0.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(shifted).id_salt("slide"));
        child.set_clip_rect(area.intersect(ui.clip_rect()));
        child.set_opacity(p);
        self.model_grid_body(&mut child);
        ui.allocate_rect(area, egui::Sense::hover());
    }

    fn model_grid_body(&mut self, ui: &mut egui::Ui) {
        if !self.model_library.loaded {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t!("models.reading"));
            });
            return;
        }
        let shown = self.shown_models();
        if shown.is_empty() {
            let none = !self
                .model_library
                .files
                .iter()
                .any(|f| f.kind == self.models.kind);
            let text = if none {
                t!(
                    "models.empty.folder",
                    path = self.config.model_root.display()
                )
            } else {
                t!("models.empty.filter")
            };
            widgets::centered_message(ui, text);
            return;
        }
        let gap = ui.spacing().item_spacing;
        let room = ui.available_width()
            - ui.spacing().scroll.bar_width
            - ui.spacing().scroll.bar_inner_margin;
        let (columns, between) = crate::widgets::spread(room, CARD.x, gap.x);
        let style = self.config.model_names;
        let names = model_library::tell_apart(shown.iter().map(|i| {
            let file = &self.model_library.files[*i];
            (
                model_library::short(Some(file), &file.name, style),
                file.name.as_str(),
            )
        }));
        if self.models.updates_only {
            self.model_grid_sections(ui, &shown, &names, columns, between);
            return;
        }
        let rows = shown.len().div_ceil(columns);
        // 체크포인트와 LoRA 목록은 따로 스크롤한다
        let lora = self.models.kind == Kind::Lora;
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("model_grid", lora))
            .auto_shrink(false)
            .content_margin(crate::look::list_foot(
                ui,
                "models",
                self.models.picked.is_some(),
            ));
        let seen_id = ui.make_persistent_id(("model_grid_view", lora));
        if self.modal.is_none()
            && self.models.selected.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            let nav = crate::keys::read(ui.ctx());
            if (nav.moving() || nav.enter || nav.space)
                && let Some(path) = crate::widgets::pointed_item::<std::path::PathBuf>(ui.ctx())
            {
                self.models.cursor = Some(path);
            }
            if nav.moving() {
                crate::widgets::keyboard_moved(ui.ctx());
            }
            let at = shown.iter().position(|i| {
                Some(&self.model_library.files[*i].path) == self.models.cursor.as_ref()
            });
            if nav.escape {
                if self.models.picked.is_some() {
                    self.end_model_selection();
                }
                self.models.cursor = None;
            } else if nav.enter && at.is_some() && self.models.picked.is_none() {
                self.models.selected = self.models.cursor.clone();
            } else if nav.space
                && let (Some(path), Some(set)) =
                    (self.models.cursor.clone(), self.models.picked.as_mut())
            {
                if !set.remove(&path) {
                    set.insert(path);
                }
            } else if nav.moving()
                && let (offset, seen, _) = ui
                    .data(|d| d.get_temp::<(f32, f32, usize)>(seen_id))
                    .unwrap_or_default()
                && let Some(next) = crate::keys::in_grid(
                    at,
                    nav,
                    columns,
                    shown.len(),
                    (seen / (CARD.y + gap.y)).floor().max(1.0) as usize,
                )
            {
                self.models.cursor = Some(self.model_library.files[shown[next]].path.clone());
                if let Some(to) =
                    crate::keys::follow(next / columns, CARD.y + gap.y, CARD.y, offset, seen)
                {
                    area = area.vertical_scroll_offset(to);
                }
            }
        }
        let chosen = shown
            .iter()
            .position(|i| Some(&self.model_library.files[*i].path) == self.models.cursor.as_ref());
        // 이 egui의 스크롤은 지난 프레임의 끝보다 더 내려간 값을 "끝을 넘겨 당긴 것"으로 보고 스프링으로
        // 되돌린다. 열이 줄어 목록이 길어진 프레임에 새 끝 쪽으로 옮기면 옛 끝으로 끌려가, 맨 아래 줄을
        // 누르면 엉뚱한 곳이 보였다. 그래서 옛 끝을 넘는 몫은 미뤄 두고, 끝이 늘어난 다음 프레임에 마저 간다
        let max_id = seen_id.with("max");
        let pending_id = seen_id.with("pending");
        let last_max: f32 = ui.data(|d| d.get_temp(max_id)).unwrap_or(f32::INFINITY);
        let mut want: Option<f32> = ui.data(|d| d.get_temp(pending_id));
        // 사용자가 직접 굴리면 미뤄 둔 이동은 버린다
        if ui.input(|i| i.smooth_scroll_delta.y != 0.0) {
            want = None;
        }
        let step = CARD.y + gap.y;
        if std::mem::take(&mut self.models.reveal)
            && let Some(at) = chosen
        {
            want = Some((at / columns) as f32 * step);
        } else if let Some((offset, seen, before)) =
            ui.data(|d| d.get_temp::<(f32, f32, usize)>(seen_id))
            && before != columns
            && before > 0
        {
            // 상세 칸이 열리고 닫혀 열 수가 바뀌었다. 누른 카드가 보이고 있었으면 그 카드를 화면의 같은 높이에,
            // 아니면 보던 맨 위 카드를 같은 높이에 둔다. 앞서 미뤄 둔 이동이 있으면 그 자리를 기준으로 한다
            let offset = want.unwrap_or(offset);
            let height = |at: usize| (at / before) as f32 * step - offset;
            let at = chosen
                .filter(|at| (-CARD.y * 0.5..seen - CARD.y * 0.5).contains(&height(*at)))
                .unwrap_or((offset / step).floor() as usize * before);
            want = Some((at / columns) as f32 * step - height(at));
        }
        if let Some(to) = want {
            let to = to.max(0.0);
            if to > last_max + 0.5 {
                area = area.vertical_scroll_offset(last_max.max(0.0));
                ui.data_mut(|d| d.insert_temp(pending_id, to));
                ui.ctx().request_repaint();
            } else {
                area = area.vertical_scroll_offset(to);
                ui.data_mut(|d| d.remove::<f32>(pending_id));
            }
        }
        self.models.card_rects.clear();
        let output = area.show_rows(ui, CARD.y, rows, |ui, range| {
            for row in range {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = between;
                    ui.add_space(between);
                    for (index, name) in shown.iter().zip(&names).skip(row * columns).take(columns)
                    {
                        self.model_card(ui, *index, name);
                    }
                });
            }
        });
        // 선택 모드: 빈 곳이나 고르지 않은 카드를 끌어 여러 개를 고른다
        if let Some(set) = &self.models.picked
            && self.modal.is_none()
            && self.models.selected.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            let cards = self.models.card_rects.clone();
            let now: Vec<PathBuf> = set.iter().cloned().collect();
            let found = widgets::lasso(
                ui,
                ui.make_persistent_id("model_lasso"),
                output.inner_rect,
                &cards,
                &now,
                |at| !cards.iter().any(|(p, r)| r.contains(at) && set.contains(p)),
            );
            if let Some(all) = found {
                self.models.picked = Some(all.into_iter().collect());
            }
        }
        let view = (
            output.state.clamped_offset().y,
            output.inner_rect.height(),
            columns,
        );
        let max = output.content_size.y - output.inner_rect.height();
        ui.data_mut(|d| {
            d.insert_temp(seen_id, view);
            d.insert_temp(max_id, max);
        });
    }

    /// 업데이트를 묶어 볼 때의 목록: 체크포인트와 LoRA가 가로선으로 나뉘고, 각 묶음의 왼쪽 위에 이름이 있다.
    /// 업데이트가 있는 모델만 나오므로 줄을 가상화하지 않는다. `shown`은 체크포인트가 앞이다
    fn model_grid_sections(
        &mut self,
        ui: &mut egui::Ui,
        shown: &[usize],
        names: &[String],
        columns: usize,
        between: f32,
    ) {
        let gap = ui.spacing().item_spacing;
        let split = shown
            .iter()
            .position(|i| self.model_library.files[*i].kind != Kind::Checkpoint)
            .unwrap_or(shown.len());
        let groups = [
            (Kind::Checkpoint, 0..split),
            (Kind::Lora, split..shown.len()),
        ];
        // 방향키가 묶음 사이를 오가도록 묶음마다 줄을 채운 칸 번호. 빈 칸은 None
        let mut cells: Vec<Option<usize>> = Vec::new();
        for (_, range) in &groups {
            cells.extend(range.clone().map(Some));
            cells.resize(cells.len().div_ceil(columns) * columns, None);
        }
        let mut follow_cursor = std::mem::take(&mut self.models.reveal);
        if self.modal.is_none()
            && self.models.selected.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            let nav = crate::keys::read(ui.ctx());
            if (nav.moving() || nav.enter || nav.space)
                && let Some(path) = crate::widgets::pointed_item::<PathBuf>(ui.ctx())
            {
                self.models.cursor = Some(path);
            }
            if nav.moving() {
                crate::widgets::keyboard_moved(ui.ctx());
            }
            let cell_of = |path: &Option<PathBuf>| {
                cells.iter().position(|c| {
                    c.is_some_and(|at| {
                        Some(&self.model_library.files[shown[at]].path) == path.as_ref()
                    })
                })
            };
            let at = cell_of(&self.models.cursor);
            if nav.escape {
                if self.models.picked.is_some() {
                    self.end_model_selection();
                }
                self.models.cursor = None;
            } else if nav.enter && at.is_some() && self.models.picked.is_none() {
                self.models.selected = self.models.cursor.clone();
            } else if nav.space
                && let (Some(path), Some(set)) =
                    (self.models.cursor.clone(), self.models.picked.as_mut())
            {
                if !set.remove(&path) {
                    set.insert(path);
                }
            } else if nav.moving()
                && let Some(next) = crate::keys::in_grid(at, nav, columns, cells.len(), 3)
            {
                // 채우기 칸에 닿으면 가까운 모델 칸으로 간다
                let real = (next..cells.len())
                    .chain((0..next).rev())
                    .find(|c| cells[*c].is_some());
                if let Some(at) = real.and_then(|c| cells[c]) {
                    self.models.cursor = Some(self.model_library.files[shown[at]].path.clone());
                    follow_cursor = true;
                }
            }
        }
        self.models.card_rects.clear();
        let cursor = self.models.cursor.clone();
        let output = egui::ScrollArea::vertical()
            .id_salt(("model_grid", 2))
            .auto_shrink(false)
            .content_margin(crate::look::list_foot(
                ui,
                "models",
                self.models.picked.is_some(),
            ))
            .show(ui, |ui| {
                let mut first = true;
                for (kind, range) in &groups {
                    if range.is_empty() {
                        continue;
                    }
                    if !first {
                        ui.add_space(gap.y);
                        // 도구줄 아래 선과 같은 굵기·진하기
                        let (line, _) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 1.0),
                            egui::Sense::hover(),
                        );
                        ui.painter().hline(
                            line.x_range(),
                            line.top().floor() + 0.5,
                            egui::Stroke::new(
                                1.0,
                                crate::look::palette(ui).line.gamma_multiply(0.65),
                            ),
                        );
                        ui.add_space(gap.y);
                    }
                    first = false;
                    ui.horizontal(|ui| {
                        ui.add_space(between);
                        let label = if *kind == Kind::Checkpoint {
                            t!("models.kind.model", count = range.len())
                        } else {
                            t!("models.kind.lora", count = range.len())
                        };
                        crate::look::section_title(ui, &label);
                    });
                    let mut row_start = range.start;
                    while row_start < range.end {
                        let row_end = (row_start + columns).min(range.end);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = between;
                            ui.add_space(between);
                            for at in row_start..row_end {
                                self.model_card(ui, shown[at], &names[at]);
                                if follow_cursor
                                    && let Some((path, rect)) = self.models.card_rects.last()
                                    && Some(path) == cursor.as_ref()
                                {
                                    ui.scroll_to_rect(*rect, None);
                                }
                            }
                        });
                        row_start = row_end;
                    }
                }
            });
        // 선택 모드: 빈 곳이나 고르지 않은 카드를 끌어 여러 개를 고른다
        if let Some(set) = &self.models.picked
            && self.modal.is_none()
            && self.models.selected.is_none()
            && !egui::Popup::is_any_open(ui.ctx())
        {
            let cards = self.models.card_rects.clone();
            let now: Vec<PathBuf> = set.iter().cloned().collect();
            let found = widgets::lasso(
                ui,
                ui.make_persistent_id("model_lasso"),
                output.inner_rect,
                &cards,
                &now,
                |at| !cards.iter().any(|(p, r)| r.contains(at) && set.contains(p)),
            );
            if let Some(all) = found {
                self.models.picked = Some(all.into_iter().collect());
            }
        }
    }

    /// 숨긴 모델은 갤러리의 숨긴 작품처럼 카드 전체가 흐려진다
    fn model_card(&mut self, ui: &mut egui::Ui, index: usize, name: &str) {
        let hidden = self
            .model_library
            .files
            .get(index)
            .is_some_and(|f| f.info.hidden);
        ui.scope(|ui| {
            if hidden {
                ui.multiply_opacity(0.45);
            }
            self.model_card_body(ui, index, name);
        });
    }

    fn model_card_body(&mut self, ui: &mut egui::Ui, index: usize, name: &str) {
        let Some(file) = self.model_library.files.get(index) else {
            return;
        };
        let (rect, response) = ui.allocate_exact_size(CARD, egui::Sense::click_and_drag());
        self.models.card_rects.push((file.path.clone(), rect));
        let at_cursor = self.models.cursor.as_ref() == Some(&file.path);
        let selected = match &self.models.picked {
            Some(set) => set.contains(&file.path),
            None => at_cursor,
        };
        // 효과 상태는 칸 번호가 아니라 모델 경로에 붙인다. 걸러 보기·정렬로 칸의 주인이 바뀔 때
        // 이전 주인의 하트·강조가 서서히 사라지거나 생기는 일이 없다
        let key = egui::Id::unique("model_card").with(&file.path);
        let visuals = ui.visuals().clone();
        // 올림과 선택은 서서히 바뀐다
        let hover = crate::anim::flag(
            ui.ctx(),
            key.with("hover"),
            response.contains_pointer(),
            crate::anim::FAST,
        );
        let pick = crate::anim::flag(ui.ctx(), key.with("pick"), selected, crate::anim::FAST);
        // 카드 바탕은 두지 않는다. 가리키거나, 키보드로 옮겨 왔을 때만 나타난다
        crate::widgets::mouse_on(ui.ctx(), &file.path, response.contains_pointer());
        let glow = crate::anim::flag(
            ui.ctx(),
            key.with("cursor"),
            at_cursor && crate::widgets::kb_cursor_visible(ui.ctx()),
            crate::anim::FAST,
        );
        // 바탕은 카드보다 조금 넓게, 옆·아래 카드와의 틈 안에서 멈춘다(탐색기처럼 그림 둘레에 여유)
        let back = crate::widgets::card_back(ui, rect, ui.spacing().item_spacing.x);
        ui.painter().rect_filled(
            back,
            crate::theme::radius(),
            visuals
                .widgets
                .hovered
                .weak_bg_fill
                .gamma_multiply(hover.max(glow)),
        );
        // 파란 외곽선은 고르기 모드에서 고른 카드에만 있다
        if pick > 0.01 && self.models.picked.is_some() {
            ui.painter().rect_stroke(
                back,
                crate::theme::radius(),
                egui::Stroke::new(2.0, crate::theme::accent().gamma_multiply(pick)),
                egui::StrokeKind::Inside,
            );
        }
        let picture = egui::Rect::from_min_size(
            rect.min + egui::vec2(6.0, 6.0),
            egui::vec2(CARD.x - 12.0, CARD_PICTURE),
        );
        let mut heart_at = picture;
        let fill = self.config.model_cover == atelier_core::config::CoverFit::Fill;
        match &file.preview {
            Some(path) => {
                let blurred =
                    self.thumbs.blurred.contains(path) && !self.models.shown.contains(path);
                let side = if blurred { thumbs::BLUR } else { images::THUMB };
                thumbs::paint_card(
                    ui,
                    &mut self.images,
                    path,
                    side,
                    picture,
                    &response,
                    file.preview_video.as_deref(),
                    fill,
                );
                // 하트는 갤러리처럼 칸이 아니라 실제 그림의 모서리에 붙는다(칸을 채우면 칸이 곧 그림)
                let drawn = |images: &mut images::Cache| {
                    thumbs::fitted(images, path, side, picture)
                        .map(|d| if fill { picture } else { d })
                };
                if let Some(drawn) = drawn(&mut self.images) {
                    heart_at = drawn;
                }
                // 성인용 그림은 흐린 그림 위에 유리 막이 덮이고, 풀면 서서히 걷힌다
                let veil = crate::anim::flag(
                    ui.ctx(),
                    key.with("veil"),
                    self.thumbs.blurred.contains(path) && blurred,
                    crate::anim::FAST,
                );
                if veil > 0.01
                    && let Some(area) = drawn(&mut self.images)
                {
                    let mut painter = ui.painter().clone();
                    painter.multiply_opacity(veil);
                    painter.rect_filled(area, crate::theme::radius(), crate::glass::DARK);
                }
                // 눈 알약: 상세창과 같은 짜임. 카드에서는 그림 한가운데에 있고, 카드에 올렸을 때만 보인다
                if self.thumbs.blurred.contains(path) {
                    let eye = crate::anim::flag(
                        ui.ctx(),
                        key.with("eye"),
                        response.contains_pointer(),
                        crate::anim::FAST,
                    );
                    if eye > 0.01 {
                        let spot = egui::Rect::from_center_size(
                            picture.center(),
                            egui::vec2(46.0, crate::model_sheet::ICON),
                        );
                        let mut layer = ui.new_child(
                            egui::UiBuilder::new().max_rect(picture).id_salt("card_eye"),
                        );
                        layer.multiply_opacity(eye);
                        let clicked = crate::widgets::glass_icon(
                            &mut layer,
                            key.with("eye_button"),
                            spot,
                            true,
                            move |painter, rect, ink| {
                                crate::model_sheet::eye_glyph(painter, rect, ink, blurred);
                            },
                        )
                        .on_hover_text(if blurred {
                            t!("models.blur.show")
                        } else {
                            t!("models.blur.hide")
                        })
                        .clicked();
                        if clicked && !self.models.shown.remove(path) {
                            self.models.shown.insert(path.clone());
                        }
                    }
                }
            }
            None => {
                ui.painter().rect_filled(
                    picture,
                    crate::theme::radius(),
                    visuals.extreme_bg_color.gamma_multiply(0.35),
                );
                ui.painter().text(
                    picture.center(),
                    egui::Align2::CENTER_CENTER,
                    t!("models.no_preview"),
                    egui::TextStyle::Small.resolve(ui.style()),
                    visuals.weak_text_color(),
                );
            }
        }
        // 업데이트가 있으면 그림 아래쪽에 수가 서서히 붙는다
        let waiting = self.models.pending.get(&file.path).copied();
        let badge = crate::anim::flag(
            ui.ctx(),
            key.with("update"),
            waiting.is_some(),
            crate::anim::FAST,
        );
        if let Some(count) = waiting {
            // 유리 알약 안에서 빛이 좌우로 계속 오간다. 라이트 모드는 글자가 검정
            let dark = ui.visuals().dark_mode;
            let ink = if dark {
                egui::Color32::WHITE
            } else {
                egui::Color32::BLACK
            };
            let galley = ui.painter().layout_no_wrap(
                t!("models.update.count", count = count),
                egui::TextStyle::Small.resolve(ui.style()),
                ink,
            );
            let size = galley.size() + egui::vec2(18.0, 8.0);
            let tag = egui::Rect::from_center_size(
                picture.center_bottom() - egui::vec2(0.0, size.y / 2.0 + 6.0),
                size,
            );
            // 그림 위의 조작 표지는 유리 알약
            let mut painter = ui.painter().clone();
            painter.multiply_opacity(badge);
            painter.add(crate::look::glass_shape(tag, dark));
            sweep_light(ui, &painter, tag, badge);
            painter.galley_with_override_text_color(
                tag.center() - galley.size() / 2.0,
                galley,
                ink.gamma_multiply(badge),
            );
        }
        // 선택 모드의 표시: 빈 동그라미가 옅게 나타나고, 고르면 색이 차오른다
        let choosing = crate::anim::flag(
            ui.ctx(),
            key.with("choosing"),
            self.models.picked.is_some(),
            crate::anim::FAST,
        );
        widgets::pick_circle(
            ui.painter(),
            picture.right_top() + egui::vec2(-16.0, 16.0),
            widgets::PICK_RADIUS,
            choosing,
            pick,
        );
        let one_line = |text: &str, font: egui::FontId, color: egui::Color32, top: f32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(CARD.x - 12.0);
            let galley = ui.painter().layout_job(job);
            let cut = galley.elided;
            ui.painter().galley(
                egui::pos2(rect.center().x - galley.size().x / 2.0, top),
                galley,
                color,
            );
            cut
        };
        let cut = one_line(
            name,
            egui::TextStyle::Body.resolve(ui.style()),
            visuals.strong_text_color(),
            picture.bottom() + NAME_GAP,
        );
        let line = ui.text_style_height(&egui::TextStyle::Body);
        let base = if file.info.base_model.is_empty() {
            file.folder()
        } else {
            &file.info.base_model
        };
        // 아랫줄에는 정렬 기준도 보인다
        let note = match self.config.model_sort {
            ModelSort::Name => None,
            ModelSort::Newest => Some(atelier_core::util::local_date(file.modified)),
            ModelSort::Published => {
                Some(file.info.published.clone()).filter(|date| !date.is_empty())
            }
            ModelSort::Used => Some(t!("sort.uses", count = self.uses(file))),
        };
        let below = match note {
            Some(note) if base.is_empty() => note,
            Some(note) => format!("{base} · {note}"),
            None => base.to_owned(),
        };
        one_line(
            &below,
            crate::look::note_fit(ui, &below, CARD.x - 12.0),
            visuals.weak_text_color(),
            picture.bottom() + NAME_GAP + 1.0 + line,
        );
        response
            .widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, name));
        let (path, lora_name, file_favorite) =
            (file.path.clone(), file.name.clone(), file.info.favorite);
        // 툴팁에는 화면에 없는 것만: 잘린 이름 전체와 파일 경로
        let heart = crate::widgets::card_heart(
            ui,
            key.with("heart"),
            heart_at,
            response.contains_pointer(),
            file_favorite,
            false,
        );
        let tip = if cut {
            format!("{name}\n{lora_name}")
        } else {
            lora_name.clone()
        };
        // 툴팁은 카드 아래 가운데. 화면 끝이라 자리가 없으면 남는 쪽으로 간다
        egui::containers::Tooltip::for_enabled(&response)
            .align(egui::RectAlign::BOTTOM)
            .show(|ui| {
                ui.set_max_width(ui.spacing().tooltip_width);
                ui.add(egui::Label::new(tip));
            });
        if heart {
            self.actions
                .push(ModelAction::Favorite(path.clone(), !file_favorite).into());
        }
        // 오른쪽 클릭은 상세창을 열지 않는다
        if self.models.picked.is_some() {
            if response.clicked() && !heart {
                self.pick_card(ui, &path);
            }
        } else if response.clicked() {
            self.models.cursor = Some(path.clone());
            self.models.selected = Some(path.clone());
        }
        // 끌어서 폴더 트리에 놓는다. 고른 카드를 끌면 고른 것이 함께 간다
        // 선택 모드에서 고르지 않은 카드를 끄는 것은 여러 개 고르기다
        let carries = self
            .models
            .picked
            .as_ref()
            .is_none_or(|set| set.contains(&path));
        if response.drag_started_by(egui::PointerButton::Primary)
            && carries
            && !self.model_files_locked()
        {
            let files = match &self.models.picked {
                Some(set) if set.contains(&path) => set.iter().cloned().collect(),
                _ => vec![path.clone()],
            };
            egui::DragAndDrop::set_payload(ui.ctx(), Dragged(files));
        }
        if response.dragged() && egui::DragAndDrop::has_payload_of_type::<Dragged>(ui.ctx()) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        response.context_menu(|ui| self.card_menu(ui, &path));
    }

    /// 선택 모드에서 카드를 눌렀다: 고르거나 풀고, Shift면 마지막으로 누른 카드까지 모두 고른다
    fn pick_card(&mut self, ui: &egui::Ui, path: &Path) {
        let shift = ui.input(|i| i.modifiers.shift);
        let anchor = self.models.cursor.clone();
        let range: Vec<PathBuf> = if shift && let Some(anchor) = anchor {
            let shown: Vec<PathBuf> = self
                .shown_models()
                .iter()
                .map(|i| self.model_library.files[*i].path.clone())
                .collect();
            let from = shown.iter().position(|p| *p == anchor);
            let to = shown.iter().position(|p| p == path);
            match (from, to) {
                (Some(a), Some(b)) => shown[a.min(b)..=a.max(b)].to_vec(),
                _ => Vec::new(),
            }
        } else {
            Vec::new()
        };
        if let Some(set) = self.models.picked.as_mut() {
            if range.is_empty() {
                if !set.remove(path) {
                    set.insert(path.to_path_buf());
                }
            } else {
                set.extend(range);
            }
        }
        self.models.cursor = Some(path.to_path_buf());
    }

    /// 상세 칸의 「⋯」와 카드 오른쪽 클릭 메뉴가 함께 쓰는 항목(미리보기·폴더·CivitAI)
    /// 「⋯」 메뉴의 항목. 상세창(`in_sheet`)에서는 트리거 복사가 여기 있고, CivitAI 두 동작은 창의 단추 줄에 있다
    pub fn model_extras(
        &mut self,
        ui: &mut egui::Ui,
        file: &ModelFile,
        editable: bool,
        in_sheet: bool,
    ) {
        let path = file.path.clone();
        if in_sheet && file.kind == Kind::Lora {
            let (_, has_trigger) = self.lora_facts(&file.name);
            if ui
                .add_enabled(
                    has_trigger,
                    egui::Button::new(t!("models.menu.copy_trigger")),
                )
                .on_disabled_hover_text(t!("models.menu.no_trigger"))
                .clicked()
            {
                self.actions
                    .push(ModelAction::Lora(file.name.clone(), LoraPick::CopyTrigger).into());
                ui.close();
            }
        }
        if ui
            .add_enabled(editable, egui::Button::new(t!("models.preview.change")))
            .clicked()
        {
            self.actions
                .push(ModelAction::PickPreview(path.clone()).into());
            ui.close();
        }
        self.model_visibility_items(ui, file, editable);
        ui.separator();
        let free = editable && !self.model_files_locked();
        if ui
            .add_enabled(free, egui::Button::new(t!("models.move")))
            .clicked()
        {
            self.ask_move(vec![path.clone()], None);
            ui.close();
        }
        if ui
            .add_enabled(free, egui::Button::new(t!("models.rename")))
            .clicked()
        {
            self.ask_rename(path.clone());
            ui.close();
        }
        if ui
            .add_enabled(free, egui::Button::new(t!("models.delete")))
            .clicked()
        {
            self.ask_delete(vec![path.clone()]);
            ui.close();
        }
        ui.separator();
        if ui.button(t!("models.folder.open")).clicked() {
            self.actions.push(Action::Reveal(path.clone()));
            ui.close();
        }
        if in_sheet {
            return;
        }
        if let Some(url) = model_info::civitai_page(&file.info)
            && ui
                .button(t!("models.civitai.page"))
                .on_hover_text(url.clone())
                .clicked()
        {
            self.actions.push(ModelAction::OpenPage(url).into());
            ui.close();
        }
        if ui
            .add_enabled(
                editable && self.config.civitai_lookup,
                egui::Button::new(t!("models.civitai.fetch")),
            )
            .on_disabled_hover_text(t!("models.civitai.off"))
            .clicked()
        {
            self.actions.push(ModelAction::Civitai(path.clone()).into());
            ui.close();
        }
    }

    /// 모델 카드의 오른쪽 클릭 메뉴: 상세 칸의 동작 단추와 「⋯」 항목을 모두 담는다
    fn card_menu(&mut self, ui: &mut egui::Ui, path: &Path) {
        let Some(file) = self.model_library.by_path(path).cloned() else {
            return;
        };
        let editable = !self.models.working(&file.path) && !file.info.broken;
        // 메뉴의 너비는 가장 긴 항목의 글자 너비를 따른다
        ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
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
                .add_enabled(
                    why.is_none(),
                    egui::Button::new(label).wrap_mode(egui::TextWrapMode::Extend),
                )
                .on_disabled_hover_text(why.unwrap_or_default())
                .clicked()
            {
                self.actions
                    .push(ModelAction::Use(file.path.clone()).into());
                ui.close();
            }
            ui.separator();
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
                    self.actions
                        .push(ModelAction::Lora(file.name.clone(), LoraPick::CopyTrigger).into());
                    ui.close();
                }
            }
            if ui
                .add_enabled(editable, egui::Button::new(t!("models.menu.edit")))
                .clicked()
            {
                self.actions
                    .push(ModelAction::Edit(file.path.clone()).into());
                ui.close();
            }
            ui.separator();
            self.model_extras(ui, &file, editable, false);
        });
    }
}

/// 「⋯」 메뉴 안에서는 드롭다운 대신 옆으로 펼치는 목록을 쓴다(창 위에 창이 겹쳐 닫히지 않게).
pub(crate) fn submenu(
    ui: &mut egui::Ui,
    title: String,
    names: &[String],
    at: usize,
) -> Option<usize> {
    let mut picked = None;
    ui.menu_button(title, |ui| {
        // 너비는 가장 긴 이름에 맞춘다. 줄바꿈되거나 목록이 눌려 잘리지 않게 한다
        ui.set_min_width(
            crate::widgets::longest_text(ui, names) + ui.spacing().button_padding.x * 2.0,
        );
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .min_scrolled_height(320.0)
            .show(ui, |ui| {
                for (index, name) in names.iter().enumerate() {
                    if ui.selectable_label(index == at, name).clicked() {
                        picked = Some(index);
                        ui.close();
                    }
                }
            });
    });
    picked
}

/// 알약 안을 좌우로 오가는 부드러운 빛줄기. 양 끝에서 천천히 방향을 바꾼다
fn sweep_light(ui: &egui::Ui, painter: &egui::Painter, pill: egui::Rect, opacity: f32) {
    const PERIOD: f64 = 2.8;
    let phase = ui.input(|i| i.time) / PERIOD * std::f64::consts::TAU;
    let ping = (0.5 - 0.5 * phase.cos()) as f32;
    let reach = pill.height() / 2.0;
    let center = egui::lerp((pill.left() + reach)..=(pill.right() - reach), ping);
    let (top, bottom) = (pill.top() + 1.0, pill.bottom() - 1.0);
    let clear = egui::Color32::from_white_alpha(0);
    let peak = egui::Color32::from_white_alpha((170.0 * opacity) as u8);
    let mut mesh = egui::Mesh::default();
    for y in [top, bottom] {
        mesh.colored_vertex(egui::pos2(center - reach, y), clear);
        mesh.colored_vertex(egui::pos2(center, y), peak);
        mesh.colored_vertex(egui::pos2(center + reach, y), clear);
    }
    for [a, b, c] in [[0, 1, 4], [0, 4, 3], [1, 2, 5], [1, 5, 4]] {
        mesh.add_triangle(a, b, c);
    }
    painter.add(mesh);
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(16));
}

#[cfg(test)]
mod tests {
    use super::*;
    use atelier_core::model_info::Info;

    #[test]
    fn saving_without_changes_edits_nothing() {
        let info = Info {
            custom_name: "name".into(),
            trigger_words: vec!["a, b".into(), "c".into()],
            strength: Some(0.8),
            notes: "memo".into(),
            favorite: true,
            ..Info::default()
        };
        let file = ModelFile {
            kind: Kind::Lora,
            root_folder: "loras",
            name: "x.safetensors".into(),
            path: PathBuf::new(),
            size: 0,
            modified: 0,
            info,
            preview: None,
            preview_video: None,
        };
        let mut draft = InfoDraft {
            custom_name: "name ".into(),
            trigger: "a, b\n\n c \n".into(),
            use_strength: true,
            strength: 0.8,
            notes: "memo".into(),
            favorite: true,
            ..InfoDraft::default()
        };
        assert!(
            changes(&file, &draft).is_empty(),
            "쉼표가 든 한 묶음은 나누지 않는다"
        );
        // 태그는 쉼표로 나누고 빈 칸·중복을 버린다
        draft.tags = " 고양이, 눈,, 고양이 ".into();
        assert_eq!(
            changes(&file, &draft).tags,
            Some(vec!["고양이".to_owned(), "눈".to_owned()])
        );
        draft.tags.clear();
        draft.use_strength = false;
        draft.trigger = "d".into();
        let edit = changes(&file, &draft);
        assert_eq!(
            (edit.strength, edit.trigger_words),
            (Some(None), Some(vec!["d".to_owned()]))
        );
        assert!(edit.custom_name.is_none() && edit.notes.is_none() && edit.favorite.is_none());
    }
}
