//! 화면의 상태, 화면 전환, 사용자가 시킨 일의 처리.

use crate::compare::Basket;
use crate::dialog_window;
use crate::dialogs::{self, Pick};
use crate::editor::{EditorState, copy_content};
use crate::gallery::Filter;
use crate::images::Cache;
use crate::jobs::{self, Command, Event, Lists, Lock, Reporter};
use crate::options::OptionsState;
use crate::shell::{Tray, WindowHandle};
use crate::style_ui;
use crate::viewer::Viewer;
use crate::widgets::{self, Line};
use atelier_core::catalog::Catalog;
use atelier_core::config::{CloseAction, ComfyExit, ComfyStart, Config, ImageView, LoraNotes};
use atelier_core::delete;
use atelier_core::model::{Upscale, Work};
use atelier_core::profile::Profile;
use atelier_core::results;
use atelier_core::server::{self, Server};
use atelier_core::store::Library;
use atelier_core::styles::{self, Style};
use atelier_core::t;
use atelier_core::upscale::Upscaler;
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Duration;

#[derive(Clone, PartialEq)]
pub enum Screen {
    Gallery,
    Editor,
    Compare,
    Models,
    Options,
}

/// 편집 중인 화면을 벗어나는 일. 저장하지 않은 글이 있으면 먼저 묻는다.
#[derive(Clone)]
pub enum Leave {
    Gallery,
    Compare,
    Options,
    /// 옵션의 '모델' 분류 (받기)
    Models,
    /// 모델 관리 탭
    ModelLibrary,
    Version(String),
    /// 그 테이크의 그 결과를 골라 메모 칸에 커서를 둔다
    Result(String, String),
    Work(String),
    /// 빈 작품을 만들어 연다. 묻는 창에서 그만두면 아무것도 만들지 않는다
    NewBlank,
    Quit,
    /// 받은 설치 파일을 켜고 끝낸다
    Update(PathBuf),
}

#[derive(Clone, Copy)]
pub enum PickTarget {
    OutputFolder,
    OllamaExe,
    CliExe(atelier_core::cli_engine::Cli),
    ModelFolder,
    ComfyDir,
    ComfyPython,
    /// `catalog::KINDS`의 순번
    KindFolder(usize),
    AddResult,
    ModelPreview,
    /// 편집의 레시피 단추에서 고른, 생성 정보를 읽을 그림
    RecipeImage,
    /// 태그 모델 폴더에 더할 `.onnx`
    TaggerFile,
}

pub enum Modal {
    /// 새 판이 있다
    Update,
    Unsaved(Leave),
    ComfySetup(Box<crate::comfy_ui::Setup>),
    ComfyStop {
        external: bool,
        generating: bool,
    },
    ConfirmQuit {
        warnings: Vec<String>,
        dont_ask: bool,
    },
    TrayNotice,
    Upscale {
        result: String,
        wanted: Upscale,
    },
    Download {
        ids: Vec<String>,
        accepted: bool,
    },
    Link(Box<crate::link_ui::LinkDraft>),
    /// 작품 삭제 확인. 장수는 지우기 직전의 계획에서 센다
    DeleteWorks {
        ids: Vec<String>,
        names: Vec<String>,
        blocked: Vec<String>,
        images: usize,
        kept: usize,
    },
    DeleteVersion {
        version: String,
        images: usize,
        kept: usize,
    },
    /// 이미지 제거 확인. 파일을 휴지통으로 보내는지, 남기는 파일이 있는지
    RemoveResult {
        result: String,
        trashes: bool,
        stays: bool,
    },
    /// 열린 작품이 있을 때, 예시의 생성 정보를 새 작품으로 보낼지 묻는다
    SendExample {
        recipe: Box<atelier_core::embedded::Recipe>,
        name: String,
    },
    /// 이미지에 담긴 생성 정보로 쓴 글을 덮을지 묻는다
    ApplyRecipe {
        work: String,
        version: String,
        recipe: Box<atelier_core::embedded::Recipe>,
    },
    ChangeOutput {
        lost: usize,
    },
    Duplicates(Box<crate::updates_ui::Duplicates>),
    SaveRecipe(Box<crate::recipes_ui::Draft>),
    /// 레시피에 담긴 내용. 이름은 창 제목에 쓴다
    RecipeInfo {
        id: String,
        name: String,
    },
    RenameRecipe {
        id: String,
        name: String,
    },
    /// 생성 정보에 있지만 컴퓨터에 없는 LoRA
    MissingLoras(Box<crate::missing_loras::Missing>),
    /// 모델 파일 옮기기·이름 바꾸기·삭제
    ModelFiles(Box<crate::model_folders::FileTask>),
    SaveStyle {
        name: String,
    },
    /// 스타일 프리셋 관리. 고치던 값은 `App::style_manager`에 있다
    Styles,
    OllamaStop {
        owner: atelier_core::ollama::Owner,
        analyzing: bool,
    },
    OllamaGuide,
}

impl Modal {
    pub fn save_style() -> Modal {
        Modal::SaveStyle {
            name: String::new(),
        }
    }
}

impl Action {
    /// 글 칸의 저장은 화면을 옮기는 일보다 먼저 해야 다른 버전이나 작품에 적용되지 않는다.
    fn is_text_commit(&self) -> bool {
        matches!(
            self,
            Action::Rename(_) | Action::WorkMemo(_) | Action::Rate(..) | Action::AddTag(_)
        )
    }
}

/// 방금 만든 빈 작품의 번호를 적어 두는 파일
fn blank_file(root: &Path) -> PathBuf {
    root.join("data").join("blank_work.txt")
}

/// 만들고 아무것도 쓰지 않은 작품인가
fn untouched(work: &Work) -> bool {
    let [version] = work.versions.as_slice() else {
        return false;
    };
    version.results.is_empty()
        && work.references.is_empty()
        && work.memo.is_empty()
        && work.tags.is_empty()
        && version.title.is_empty()
        && version.memo.is_empty()
        && version.render().trim().is_empty()
        && work.name == t!("work.blank_name")
}

/// 화면을 그리는 중에는 목록만 만들고, 다 그린 뒤에 처리한다.
pub enum Action {
    Go(Leave),
    Open(Modal),
    AskDeleteWorks(Vec<String>),
    /// 모델 예시 그림의 생성 정보를 새 작품으로 편집 탭에 보낸다. 열린 작품이 있으면 먼저 묻는다(`true`는 물은 뒤)
    SendExample(Box<atelier_core::embedded::Recipe>, String, bool),
    AskDeleteVersion(String),
    AskRemoveResult(String),
    /// 뷰어에서 Del: 지금 보는 이미지의 제거를 묻는다
    AskRemoveViewed,
    OpenWork(String),
    /// 갤러리에서 열기: 검색 중이면 맞은 테이크·그림을 보인다
    OpenFound(String),
    /// 갤러리에서 바로 크게 보기. 닫으면 갤러리로 돌아간다
    ViewWork(String),
    ReloadList,
    Say(String),
    Favorite(String, bool),
    /// 작품들을 숨기거나 다시 보이게 한다
    Hide(Vec<String>, bool),
    Duplicate(String, String),
    Rename(String),
    WorkMemo(String),
    AddTag(String),
    RemoveTag(String),
    Rate(String, Option<u8>, Option<String>),
    SelectResult(String),
    /// 같은 버전의 이전(-1)·다음(1) 결과
    StepResult(isize),
    /// 큰 보기에서 작품 전체의 결과를 넘겨 본다
    StepViewer(isize),
    OpenViewer,
    /// 새 작품: 창 없이 빈 작품을 열어 바로 편집한다
    NewBlank,
    /// 고른 그림을 첫 테이크의 결과로 올린 새 작품을 열어 바로 편집한다
    NewFromPicture(Box<atelier_core::analysis::Original>),
    /// 지금 테이크의 그림을 보고 비어 있는 블록을 채운다
    AnalyzeTake,
    /// 결과 그림을 분석해 프롬프트를 뽑는다. 참이면 새 작품, 거짓이면 이 작품의 새 테이크에 담는다
    ExtractPrompt(std::path::PathBuf, bool),
    /// 고른 체크포인트를 그 생성 프리셋의 기본 모델로 남긴다(프리셋 id, 모델)
    RememberModel(String, String),
    /// 폴더에 없는 모델을 CivitAI에서 찾는다(파일 이름, LoRA인지)
    FindModel(String, bool),
    Cover(String),
    /// 결과 그림을 성인용으로 표시하거나 푼다
    Adult(String, bool),
    /// 비교 화면의 「대표」: 열려 있지 않은 작품일 수 있어 작품을 함께 받는다(작품, 결과)
    CoverOf(String, String),
    /// 비교 칸(0=A, 1=B)에 넣는다. 들어 있던 그림은 빠진다
    PutCompare(usize, String, String),
    Restore(String),
    Reveal(PathBuf),
    SaveDraft,
    Generate,
    AskUpscale(String),
    StartUpscale {
        result: String,
        wanted: Upscale,
    },
    Cancel(String),
    Pick(PickTarget, Pick, Option<PathBuf>),
    RefreshLists,
    /// 앱 폴더의 예시 그림을 LoRA Manager의 예시 폴더로 옮긴다
    MoveExamples,
    RefreshOllama,
    SaveOptions {
        confirmed: bool,
    },
    /// 바뀐 옵션을 조용히 저장한다
    AutoSaveOptions,
    ResetOptions,
    // 창을 여는 일은 모두 화면을 그린 뒤에 한다. 그리는 중에 열면 연 클릭이 '창 밖 클릭'이 되어 바로 닫힌다
    ToggleComfy,
    ComfySetup {
        for_options: bool,
    },
    AskDownload(Vec<String>),
    AskLink,
    StartDownload(Vec<String>),
    OpenLog,
    /// 스타일 프리셋 관리 창을 연다. 값이 있으면 그 프리셋을 고른다
    ManageStyles(Option<String>),
    Ollama(crate::ollama_ui::OllamaAction),
    Model(Box<crate::model_tab::ModelAction>),
    /// 저장하지 않은 글이 있으면 그 화면을 보이며 확인하고 끝낸다
    Quit,
}

fn last_work_path(root: &std::path::Path) -> PathBuf {
    root.join("data").join("config").join("last_work")
}

/// 모델·LoRA 선택 목록의 크기. 창 위치와 함께 `config\window.json`에 기억한다.
pub struct ListSizes {
    pub model: egui::Vec2,
    pub lora: egui::Vec2,
    /// 메시지 기록의 높이
    pub log: f32,
}

impl ListSizes {
    fn load(root: &std::path::Path) -> ListSizes {
        let stored = crate::viewer::load_state(root, "lists");
        let read = |key: &str| -> Option<egui::Vec2> {
            let pair = stored.as_ref()?.get(key)?.as_array()?;
            Some(egui::vec2(
                pair.first()?.as_f64()? as f32,
                pair.get(1)?.as_f64()? as f32,
            ))
        };
        ListSizes {
            model: read("model").unwrap_or(widgets::LIST_SIZE),
            lora: read("lora").unwrap_or(widgets::LIST_SIZE),
            log: stored
                .as_ref()
                .and_then(|s| s.get("log")?.as_f64())
                .map_or(crate::status::LOG_HEIGHT, |h| h as f32),
        }
    }

    pub fn save(&self, root: &std::path::Path) {
        crate::viewer::save_state(
            root,
            "lists",
            serde_json::json!({"model": [self.model.x, self.model.y], "lora": [self.lora.x, self.lora.y], "log": self.log}),
        );
    }
}

/// 방금 닫힌 확인창의 모습을 잊어, 다른 창에서 다시 옅어지며 그려지지 않게 한다
pub(crate) fn forget_modal_trace(ctx: &egui::Context) {
    ctx.data_mut(|d| d.remove::<Leaving>(egui::Id::unique("modal_leaving")));
}

/// 확인창의 마지막 모습. 닫힌 뒤 옅어지는 데 쓴다
#[derive(Clone)]
struct Leaving {
    shapes: std::sync::Arc<Vec<egui::epaint::ClippedShape>>,
    opened: f64,
    pass: u64,
    left: Option<f64>,
}

#[derive(Default)]
pub struct Batch {
    /// 지금 만드는 그림의 중간 모습
    pub preview: Option<egui::TextureHandle>,
    pub prompt_ids: Vec<String>,
    /// 지금 실행 중인 작업의 순번과 그 안에서의 진행
    current: usize,
    step: f32,
    /// 진행을 보낸 노드(업스케일 단계 이름에 쓴다)
    node: String,
    /// 보내기 전에 번역하는 중
    pub translating: bool,
}

pub struct App {
    pub library: Library,
    pub config: Config,
    pub lora_notes: LoraNotes,
    dialog_places: dialog_window::Places,
    pub style_manager: style_ui::Manager,
    pub model_library: crate::model_library::Library,
    pub models: crate::model_tab::ModelsState,
    pub profiles: Vec<Profile>,
    pub upscalers: Vec<Upscaler>,
    pub catalog: Catalog,
    pub downloads: std::collections::BTreeMap<String, crate::models_ui::Active>,
    pub link_serial: u64,
    /// 링크로 받기 창의 자리와 닫히는 동안 보이는 내용
    pub link_sheet: crate::link_ui::LinkSheet,
    /// 모델·LoRA 사용 횟수와 업스케일 크기 기록. 생성 쪽 소식이 올 때 다시 읽는다
    pub usage: atelier_core::stats::Usage,
    /// LoRA Manager가 센 사용 횟수. 함께 쓰지 않으면 `None`
    pub lm_usage: Option<atelier_core::lora_manager::LmUsage>,
    pub reach: atelier_core::stats::History,
    pub downloader: Sender<jobs::DownloadJob>,
    pub download_serial: u64,
    pub check_after_download: Vec<String>,
    pub shelf: atelier_core::store::Shelf,
    pub screen: Screen,
    pub filter: Filter,
    pub editor: Option<EditorState>,
    pub options: Option<OptionsState>,
    pub basket: Basket,
    /// 갤러리의 선택 삭제 모드. 고른 작품 id
    pub selection: Option<std::collections::BTreeSet<String>>,
    /// 갤러리에서 키보드가 가리키는 작품
    pub gallery_cursor: Option<String>,
    /// 지난 프레임에 그린 작품 카드의 자리(끌어서 고를 때 쓴다)
    pub gallery_rects: Vec<(String, eframe::egui::Rect)>,
    /// 지금 걸러 정렬한 작품 번호 순서(Shift로 범위를 고를 때 쓴다)
    pub gallery_order: Vec<String>,
    /// 갤러리 목록의 (스크롤 위치, 보이는 높이)
    pub gallery_view_at: (f32, f32),
    pub viewer: Viewer,
    pub modal: Option<Modal>,
    pub actions: Vec<Action>,
    pub images: Cache,
    pub thumbs: crate::thumbs::Finder,
    pub lists: Lists,
    pub ollama_models: Vec<String>,
    pub analyzing: Option<String>,
    /// 분석 중인 작품. 그 작품의 그림 위에 진행 표시를 얹는다
    pub analyzing_work: Option<String>,
    /// 분석·생성 중 큰 그림의 테두리를 도는 불꽃
    pub sparks: crate::spark::Ring,
    /// Azure 키가 저장돼 있는지. 화면을 그릴 때마다 자격 증명을 읽지 않으려고 기억한다
    pub azure_key_saved: bool,
    /// 구독 CLI의 로그인 확인 결과
    pub cli_logins: Vec<crate::engine_ui::CliLogin>,
    pub civitai_key_saved: bool,
    pub hf_token_saved: bool,
    pub loaded_models: Vec<String>,
    /// 이미 알린, 읽지 못한 작품
    pub told_broken: std::collections::HashSet<String>,
    pub batches: HashMap<String, Batch>,
    pub server: Server,
    /// 목록을 다시 읽을 때를 알기 위한 마지막 상태
    comfy_up: bool,
    window: WindowHandle,
    main_place: crate::viewer::MainPlace,
    tray: Option<Tray>,
    /// 트레이로 숨기기까지 남은 화면 수. 이미지 창이 먼저 닫히게 한다
    hide_in: Option<u8>,
    hidden: bool,
    reopen_viewer: bool,
    /// 방금 만든 빈 작품의 번호. 아무것도 쓰지 않고 나가면 지운다
    pub blank_work: Option<String>,
    /// 지우기 전의 파일 확인이나 지우기를 하고 있다
    asking: Option<std::thread::JoinHandle<()>>,
    /// 스타일 프리셋 카드 격자에 쓰는 목록(열 때마다 다시 읽는다)
    pub style_choices: Vec<styles::Entry>,
    /// 화면(탭)을 바꿀 때 옆으로 미끄러지는 움직임
    screen_slide: crate::anim::Slide,
    /// 갤러리로 밀려 나가는 동안 그리는 닫힌 편집 화면
    leaving_editor: Option<EditorState>,
    /// 지금 편집기는 모델 탭의 적용 대상으로만 연 것이다. 편집 화면에 한 번 가면 거짓이 된다
    pub quietly_opened: bool,
    reopen_log: bool,
    quit_confirmed: bool,
    /// 끝내는 길에 '저장하지 않은 글' 확인을 이미 거쳤다
    asked_unsaved: bool,
    pub log_window: crate::viewer::SideWindow,
    pub remote_log: crate::comfy_ui::RemoteLog,
    pub list_sizes: ListSizes,
    /// 마지막으로 연 작품의 ID
    last_work: String,
    pub lock: Lock,
    generator: Sender<Command>,
    pub report: Reporter,
    events: Receiver<Event>,
    pick: Option<(PickTarget, Receiver<Option<PathBuf>>)>,
    pub notices: crate::status::Notices,
    /// 이번 프레임의 시각. 알림이 나타난 때를 잰다
    pub clock: f64,
    /// 편집 화면의 점선 상자. 끌어온 그림은 이 안에 놓을 때만 받는다
    pub drop_box_rect: Option<egui::Rect>,
    pub web_drop: crate::droptarget::Inbox,
    /// 내려받는 중인 웹 그림
    pub incoming: Vec<crate::dropping::Incoming>,
    pub problems: Vec<String>,
    started_ollama: Vec<std::process::Child>,
    pub ollama: atelier_core::ollama::Watcher,
    quitting: bool,
    pub updater: crate::app_update_ui::Updater,
    applied_look: Option<crate::theme::Look>,
    /// 고른 색 테마를 읽어 둔 것 (id, 내용)
    /// 지금 화면 문구의 언어
    pub shown_language: String,
    pub look_colors: Option<(String, Option<atelier_core::color_theme::ColorTheme>)>,
    #[cfg(feature = "tour")]
    pub tour: Option<crate::tour::Tour>,
}

impl Drop for App {
    fn drop(&mut self) {
        // 업데이트로 다시 켤 때는 종료 설정과 관계없이 ComfyUI와 Ollama를 그대로 둔다
        if self.updater.installing {
            self.config.ollama_on_exit = atelier_core::config::OllamaExit::KeepRunning;
            self.config.comfy_on_exit = ComfyExit::Keep;
        }
        // 이 프로그램이 켠 Ollama만 끝낸다. 원래 켜져 있던 것은 그대로 둔다.
        while let Ok(event) = self.events.try_recv() {
            if let Event::OllamaStarted(child) = event {
                self.started_ollama.push(child);
            }
        }
        atelier_core::ollama::finish(
            &self.library.root,
            &self.config,
            std::mem::take(&mut self.started_ollama),
        );
        // 이 프로그램이 켠 ComfyUI만 다룬다. 밖에서 켠 것은 그대로 둔다
        self.server
            .close(self.config.comfy_on_exit == ComfyExit::Stop);
    }
}

fn load_profiles(root: &std::path::Path) -> (Vec<Profile>, Vec<String>) {
    let mut profiles = Vec::new();
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(atelier_core::paths::resources(root).join("profiles"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "json") {
            let id = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            match Profile::load(root, id) {
                Ok(profile) => profiles.push(profile),
                Err(error) => problems.push(t!("app.preset.failed", id = id, error = error)),
            }
        }
    }
    let order = |id: &str| {
        ["krea2-basic", "anima-basic", "sdxl-basic"]
            .iter()
            .position(|x| *x == id)
            .unwrap_or(usize::MAX)
    };
    profiles.sort_by(|a, b| {
        order(&a.id)
            .cmp(&order(&b.id))
            .then_with(|| a.id.cmp(&b.id))
    });
    (profiles, problems)
}

impl App {
    pub fn new(ctx: &egui::Context, root: PathBuf) -> App {
        let mut problems = Vec::new();
        // 설정 파일이 없으면 처음 켠 것이다. 읽기가 파일을 만들기 전에 본다
        let first_run = !atelier_core::paths::config(&root).join("app.json").exists();
        let config = Config::load(&root).unwrap_or_else(|error| {
            problems.push(t!("app.options.defaults", error = error));
            Config::default()
        });
        let lora_notes = atelier_core::config::load_lora_notes(&root).unwrap_or_else(|error| {
            problems.push(error.to_string());
            LoraNotes::new()
        });
        problems.extend(atelier_core::i18n::load(&root, &config.language));
        crate::fonts::apply(ctx, &config.language, config.ui_font());
        let (profiles, profile_problems) = load_profiles(&root);
        problems.extend(profile_problems);
        let (upscalers, upscale_problems) = crate::upscale_ui::load_all(&root);
        problems.extend(upscale_problems);
        let (catalog, catalog_problems) = Catalog::load(&root);
        problems.extend(catalog_problems);
        atelier_core::analysis::clear_pasted(&root);
        crate::toast::watch(&root);
        let lock = Lock::default();
        let (report, events) = Reporter::new(ctx.clone());
        let notify = report.clone();
        let server = Server::start_watching(&root, config.clone(), move |notice| {
            notify.send(Event::Server(notice))
        });
        let notify = report.clone();
        let ollama =
            atelier_core::ollama::Watcher::start(root.clone(), config.clone(), move |notice| {
                notify.send(crate::ollama_ui::forward(notice));
            });
        let generator = jobs::start_generator(
            Library::new(&root),
            config.clone(),
            lock.clone(),
            report.clone(),
            server.clone(),
        );
        let shown_language = config.language.clone();
        // 레시피·예시 그림을 읽기 전에 LoRA Manager와 함께 쓸지 정한다
        let lora_manager = atelier_core::lora_manager::find(&config);
        atelier_core::lora_manager::activate(lora_manager.as_ref(), &config.model_root);
        let mut app = App {
            lm_usage: lora_manager.map(|lm| lm.usage()),
            library: Library::new(&root),
            config,
            lora_notes,
            dialog_places: dialog_window::Places::load(&root),
            style_manager: Default::default(),
            model_library: Default::default(),
            models: crate::model_tab::ModelsState::load(&root),
            profiles,
            upscalers,
            catalog,
            downloads: Default::default(),
            link_serial: 0,
            link_sheet: Default::default(),
            usage: atelier_core::stats::usage(&root),
            reach: atelier_core::stats::history(&root),
            downloader: jobs::start_downloader(report.clone()),
            download_serial: 0,
            check_after_download: Vec::new(),
            shelf: Default::default(),
            screen: Screen::Gallery,
            filter: Filter::default(),
            editor: None,
            options: None,
            basket: Basket::default(),
            selection: None,
            gallery_cursor: None,
            gallery_rects: Vec::new(),
            gallery_order: Vec::new(),
            gallery_view_at: (0.0, 0.0),
            viewer: Viewer::default(),
            modal: None,
            actions: Vec::new(),
            images: Cache::new(ctx.clone()),
            thumbs: Default::default(),
            lists: Lists::default(),
            ollama_models: Vec::new(),
            analyzing: None,
            analyzing_work: None,
            sparks: Default::default(),
            hf_token_saved: atelier_core::credential::read(atelier_core::credential::HF_TOKEN)
                .is_some(),
            civitai_key_saved: atelier_core::credential::read(
                atelier_core::credential::CIVITAI_KEY,
            )
            .is_some(),
            cli_logins: Vec::new(),
            azure_key_saved: atelier_core::credential::read(atelier_core::credential::AZURE_KEY)
                .is_some(),
            batches: HashMap::new(),
            lock,
            generator,
            report,
            events,
            pick: None,
            notices: Default::default(),
            clock: 0.0,
            loaded_models: Vec::new(),
            told_broken: Default::default(),
            problems,
            drop_box_rect: None,
            web_drop: Default::default(),
            incoming: Vec::new(),
            asking: None,
            started_ollama: Vec::new(),
            ollama,
            quitting: false,
            updater: Default::default(),
            applied_look: None,
            look_colors: None,
            shown_language,
            server,
            comfy_up: false,
            window: Default::default(),
            main_place: Default::default(),
            tray: None,
            hide_in: None,
            hidden: false,
            reopen_viewer: false,
            blank_work: None,
            style_choices: Vec::new(),
            screen_slide: Default::default(),
            leaving_editor: None,
            quietly_opened: false,
            reopen_log: false,
            quit_confirmed: false,
            asked_unsaved: false,
            log_window: Default::default(),
            remote_log: Default::default(),
            list_sizes: ListSizes::load(&root),
            last_work: std::fs::read_to_string(last_work_path(&root)).unwrap_or_default(),
            #[cfg(feature = "tour")]
            tour: None,
        };
        // 트리 구조로 저장된 예전 작품을 한 줄 목록으로 바꾼다. 바꾸기 전 파일은 data\\backups에 남는다
        match app.library.migrate_to_flat() {
            Ok(0) => {}
            Ok(count) => app.say(&t!("app.migrated", count = count)),
            Err(error) => app.problem(error.to_string()),
        }
        app.discard_left_blank();
        let root = &app.library.root;
        let folders = [
            root.join("data"),
            atelier_core::paths::config(root),
            atelier_core::paths::styles(root),
        ];
        std::thread::spawn(move || {
            folders
                .iter()
                .for_each(|folder| atelier_core::util::clear_leftovers(folder))
        });
        app.reload_list();
        app.refresh_lists();
        jobs::settle_taggers(app.config.clone(), app.report.clone());
        if first_run {
            app.open_comfy_setup(false);
        } else if app.config.comfy_autostart == ComfyStart::OnLaunch {
            if app.config.comfy_dir.trim().is_empty() || app.config.comfy_python.trim().is_empty() {
                app.open_comfy_setup(false);
            } else {
                app.server.start();
            }
        }
        // 지난번에 끝내지 못한 생성이 있으면 결과를 마저 연결한다
        for work_id in app
            .shelf
            .works
            .iter()
            .map(|w| w.id.clone())
            .collect::<Vec<_>>()
        {
            let jobs = results::pending_jobs(&app.library, &work_id).unwrap_or_default();
            if !jobs.is_empty() {
                let prompt_ids = jobs.into_iter().map(|j| j.prompt_id).collect();
                app.batches.insert(
                    work_id.clone(),
                    Batch {
                        prompt_ids,
                        ..Batch::default()
                    },
                );
                let _ = app.generator.send(Command::Watch { work_id });
            }
        }
        app
    }

    pub fn attach_window(&mut self, window: WindowHandle, ctx: &egui::Context) {
        self.window = window;
        if let Some(handle) = self.window.get()
            && let Err(error) = self.web_drop.register(handle, ctx.clone())
        {
            self.problem(t!("error.drop.register", reason = error.message()));
        }
        self.update_tray(ctx);
    }

    /// 옵션에 맞게 트레이 아이콘을 만들거나 숨긴다.
    fn update_tray(&mut self, ctx: &egui::Context) {
        let wanted = self.config.close_action == CloseAction::Tray;
        if wanted && self.tray.is_none() {
            match Tray::create(crate::TITLE, self.window.clone(), ctx.clone()) {
                Ok(tray) => self.tray = Some(tray),
                Err(error) => self.problem(t!("tray.failed", error = error)),
            }
        }
        if let Some(tray) = &self.tray {
            tray.retranslate();
            tray.set_visible(wanted);
        }
    }

    /// 자동으로 켜기로 했는데 설치를 아직 정하지 않았으면 먼저 정하게 한다.
    fn setup_needed_first(&mut self) -> bool {
        let unset =
            self.config.comfy_dir.trim().is_empty() || self.config.comfy_python.trim().is_empty();
        let needed = unset
            && self.config.comfy_autostart == ComfyStart::OnGenerate
            && self.server.state() == server::State::Off;
        if needed {
            self.open_comfy_setup(false);
        }
        needed
    }

    pub fn send(&self, command: Command) {
        let _ = self.generator.send(command);
    }

    fn quit_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.options.as_ref().is_some_and(|o| o.dirty(&self.config)) {
            warnings.push(t!("quit.options"));
        }
        if self.analyzing.is_some() {
            warnings.push(t!("quit.analysis"));
        }
        if self.style_manager.dirty() {
            warnings.push(t!("quit.style"));
        }
        if !self.downloads.is_empty() {
            warnings.push(t!("quit.download"));
        }
        if self.batches.values().any(|b| b.prompt_ids.is_empty()) {
            warnings.push(t!("quit.unsent"));
        }
        if self.batches.values().any(|b| !b.prompt_ids.is_empty()) {
            let stops = self.server.owns_process() && self.config.comfy_on_exit == ComfyExit::Stop;
            warnings.push(if stops {
                t!("quit.generation_stops")
            } else {
                t!("quit.generation_continues")
            });
        }
        warnings
    }

    pub fn quit_now(&mut self, ctx: &egui::Context) {
        // 지우는 중이면 끝까지 보내고 나간다
        if let Some(thread) = self.asking.take() {
            let _ = thread.join();
        }
        if self.screen == Screen::Options {
            self.auto_save_options();
        }
        self.close_viewer();
        self.close_log_window();
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// 트레이로 숨긴다. 이미지 창은 함께 닫았다가 다시 보일 때 연다.
    fn hide_to_tray(&mut self) {
        if !self.config.tray_notice_shown {
            self.modal = Some(Modal::TrayNotice);
            return;
        }
        self.reopen_log = self.log_window.is_open();
        self.close_log_window();
        self.reopen_viewer = self.viewer.is_open();
        if self.reopen_viewer {
            self.close_viewer();
        }
        self.hide_in = Some(2);
    }

    /// 윈도우 알림을 띄운다
    pub fn show_notice(
        &self,
        notice: crate::toast::Notice,
        picture: atelier_core::config::NotifyPicture,
    ) {
        if self.config.notify_background_only && self.window.is_foreground() {
            return;
        }
        let (clicked, failed) = (self.report.clone(), self.report.clone());
        let open = notice.open.clone();
        crate::toast::show(
            notice,
            picture,
            &self.library.root,
            move || {
                if let Some((work_id, version_id)) = &open {
                    clicked.send(Event::NoticeClicked(work_id.clone(), version_id.clone()));
                }
            },
            move |error| failed.send(Event::Problem(t!("notify.failed", error = error))),
        );
    }

    pub fn say(&mut self, text: &str) {
        self.notices
            .post(text, crate::status::Kind::Info, true, self.clock);
    }

    pub fn problem(&mut self, text: String) {
        if self.problems.last() != Some(&text) {
            self.problems.push(text);
            let extra = self.problems.len().saturating_sub(5);
            self.problems.drain(..extra);
        }
    }

    pub fn reload_list(&mut self) {
        {
            let _guard = self.lock.hold();
            if let Err(error) = self.library.refresh(&mut self.shelf) {
                self.problems.push(error.to_string());
            }
        }
        self.refresh_adult();
    }

    /// 예시 그림을 화면 밖에서 옮긴다. 옮기는 동안 다시 누르면 무시한다
    fn move_examples(&mut self) {
        static MOVING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        let Some(target) = atelier_core::lora_manager::active().and_then(|a| a.example_root) else {
            return;
        };
        if MOVING.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return;
        }
        let root = self.library.root.clone();
        let models = self.model_library.files.clone();
        let report = self.report.clone();
        std::thread::spawn(move || {
            let event = match atelier_core::model_info::move_examples(&root, &target, &models) {
                Ok(count) => Event::Note(t!("options.lm.examples.moved", count = count)),
                Err(error) => Event::Problem(error.to_string()),
            };
            MOVING.store(false, std::sync::atomic::Ordering::SeqCst);
            report.send(event);
        });
    }

    /// 옵션대로 LoRA Manager를 다시 찾아 레시피·예시 그림·사용 횟수를 그쪽과 맞춘다
    pub fn refresh_lora_manager(&mut self) {
        let lm = atelier_core::lora_manager::find(&self.config);
        atelier_core::lora_manager::activate(lm.as_ref(), &self.config.model_root);
        self.lm_usage = lm.map(|lm| lm.usage());
        self.reload_recipes();
    }

    /// 성인용으로 표시한 그림의 파일(원본과 썸네일)을 그림 읽기에 알린다. 옵션이 꺼져 있으면 비운다
    pub fn refresh_adult(&mut self) {
        let mut adult = HashMap::new();
        if self.config.blur_adult {
            for work in &self.shelf.works {
                let thumbs = self.library.thumb_dir(&work.id).ok();
                for result in work.results().filter(|r| r.adult) {
                    let key = format!("{}/{}", work.id, result.id);
                    adult.insert(
                        results::result_path(&self.config.output_root, result),
                        key.clone(),
                    );
                    if let (Some(dir), Some(name)) = (&thumbs, &result.thumbnail) {
                        adult.insert(dir.join(name), key);
                    }
                }
            }
        }
        self.images.adult = adult;
    }

    /// 쓸 수 있는 LoRA 이름. ComfyUI가 알려 준 목록이 우선이고, 없으면 모델 폴더에서 읽은 목록
    pub fn lora_names(&self) -> Vec<String> {
        if self.lists.loras.is_empty() {
            self.model_library
                .names_in(atelier_core::model_info::Kind::Lora.folders())
        } else {
            self.lists.loras.clone()
        }
    }

    pub fn refresh_lists(&mut self) {
        self.rescan_models();
        self.thumbs.clear();
        let sources = self
            .profiles
            .iter()
            .map(|p| (p.id.clone(), p.models.node.clone(), p.models.input.clone()))
            .collect();
        jobs::fetch_lists(
            self.config.clone(),
            sources,
            self.upscalers.clone(),
            self.catalog.clone(),
            self.report.clone(),
        );
    }

    pub fn apply_config(&mut self, config: Config) {
        self.config = config;
        self.refresh_lora_manager();
        self.server.configure(self.config.clone());
        self.ollama
            .request(atelier_core::ollama::Request::Configure(Box::new(
                self.config.clone(),
            )));
        let _ = self
            .generator
            .send(Command::Configure(Box::new(self.config.clone())));
        self.refresh_lists();
        self.refresh_adult();
    }

    pub fn generating(&self, work_id: &str) -> bool {
        self.batches.contains_key(work_id)
    }

    pub fn pending_count(&self, work_id: &str) -> usize {
        results::pending_jobs(&self.library, work_id)
            .map(|j| j.len())
            .unwrap_or(0)
    }

    /// (끝난 장수, 전체 장수, 지금 장의 진행 0~1)
    pub fn progress_of(&self, work_id: &str) -> Option<(usize, usize, f32)> {
        let batch = self.batches.get(work_id)?;
        (!batch.prompt_ids.is_empty()).then_some((
            batch.current,
            batch.prompt_ids.len(),
            batch.step,
        ))
    }

    /// 한 작업이 진행 막대를 여러 번 채우는 단계(타일 인코딩·디코딩)의 이름
    pub fn translating(&self, work_id: &str) -> bool {
        self.batches.get(work_id).is_some_and(|b| b.translating)
    }

    pub fn phase_of(&self, work_id: &str) -> Option<(&str, String)> {
        let node = self.batches.get(work_id)?.node.as_str();
        match node {
            "encode" => Some((node, t!("editor.phase.encode"))),
            "decode" => Some((node, t!("editor.phase.decode"))),
            _ => None,
        }
    }

    pub fn preview_of(&self, work_id: &str) -> Option<egui::TextureHandle> {
        self.batches.get(work_id)?.preview.clone()
    }

    /// 파일에서 새로 읽어 고치고 저장한 뒤 화면에 반영한다.
    pub fn change_work(
        &mut self,
        id: &str,
        change: impl FnOnce(&Library, &mut Work) -> atelier_core::Result<()>,
    ) -> atelier_core::Result<()> {
        let outcome = {
            let _guard = self.lock.hold();
            self.library
                .load(id)
                .and_then(|mut work| change(&self.library, &mut work))
        };
        self.refresh_work(id, false);
        outcome
    }

    pub fn refresh_work(&mut self, id: &str, show_newest: bool) {
        self.reload_list();
        let fresh = self.shelf.works.iter().find(|w| w.id == id).cloned();
        if self.editor.as_ref().is_some_and(|e| e.work.id == id) {
            match (fresh, self.editor.as_mut()) {
                (Some(work), Some(editor)) => editor.replace_work(work, show_newest),
                _ => {
                    self.editor = None;
                    self.screen = Screen::Gallery;
                }
            }
        }
    }

    fn open_work(&mut self, id: &str) {
        self.reload_list();
        match self.shelf.works.iter().find(|w| w.id == id).cloned() {
            Some(work) => {
                // 탐색기에서 옮기거나 지운 그림을 찾는다
                jobs::check_files(
                    work.clone(),
                    self.config.output_root.clone(),
                    self.report.clone(),
                );
                let mut editor = EditorState::new(work, None);
                // 갤러리에서 보던 그림(대표 이미지)으로 연다
                editor.show_cover();
                self.editor = Some(editor);
                self.screen = Screen::Editor;
            }
            None => self.problem(t!("app.work.open_failed")),
        }
    }

    /// 갤러리에서 검색해 연 작품이면 검색어에 맞은 곳을 보인다
    /// `picture`면(크게 보기) 그림이 없는 테이크로는 가지 않는다
    fn show_found(&mut self, id: &str, picture: bool) {
        if let Some(editor) = self.editor.as_mut().filter(|e| e.work.id == id)
            && let Some((take, result)) =
                crate::gallery::found(&editor.work, &self.filter, &|name, lora| {
                    self.model_library.alias_text(name, lora)
                })
            && (!picture
                || editor
                    .work
                    .version(&take)
                    .is_some_and(|v| !v.results.is_empty()))
        {
            editor.show_take(&take, result);
        }
    }

    /// 어느 방법으로 끝내든 같은 확인을 거친다.
    fn want_quit(&mut self, ctx: &egui::Context) {
        self.save_sheet_now();
        self.quit_confirmed = false;
        self.asked_unsaved = false;
        if self.unsaved() {
            self.screen = Screen::Editor;
        }
        self.request_leave(ctx, Leave::Quit);
    }

    pub fn unsaved(&self) -> bool {
        self.editor.as_ref().is_some_and(EditorState::dirty)
    }

    /// 이름·메모 칸에 쓰고 아직 반영하지 않은 글을 저장한다.
    fn commit_texts(&mut self) {
        let Some(editor) = &self.editor else { return };
        let name = editor.name.trim().to_owned();
        let name = (!name.is_empty() && name != editor.work.name).then_some(name);
        let work_memo = (editor.work_memo != editor.work.memo).then(|| editor.work_memo.clone());
        let result_memo = editor
            .result()
            .filter(|r| r.memo != editor.result_memo)
            .map(|r| (r.id.clone(), editor.result_memo.clone()));
        if name.is_none() && work_memo.is_none() && result_memo.is_none() {
            return;
        }
        let id = editor.work.id.clone();
        let outcome = self.change_work(&id, |lib, w| {
            if let Some(name) = name {
                w.name = name;
            }
            if let Some(memo) = work_memo {
                w.memo = memo;
            }
            lib.save(w)?;
            if let Some((result, memo)) = result_memo {
                lib.rate(w, &result, None, Some(&memo))?;
            }
            Ok(())
        });
        if let Err(error) = outcome {
            self.problem(error.to_string());
        }
    }

    /// 강제로 꺼져도 다음에 켤 때 정리하게 적어 둔다.
    fn remember_blank(&mut self, id: &str) {
        let _ = atelier_core::util::atomic_write(&blank_file(&self.library.root), id.as_bytes());
        self.blank_work = Some(id.to_owned());
    }

    /// 지난번에 나가면서 정리하지 못한 빈 작품을 지운다.
    fn discard_left_blank(&mut self) {
        let file = blank_file(&self.library.root);
        let Ok(id) = std::fs::read_to_string(&file) else {
            return;
        };
        let _ = std::fs::remove_file(file);
        if self.library.load(&id).is_ok_and(|work| untouched(&work)) {
            let _ = delete::delete_works(&self.library, &[id], &self.config.output_root);
        }
    }

    /// 방금 만든 빈 작품을 아무것도 쓰지 않고 나가면 지운다(작품 폴더는 처음 저장·생성할 때 남는다).
    fn discard_blank(&mut self) {
        let Some(id) = self.blank_work.take() else {
            return;
        };
        let _ = std::fs::remove_file(blank_file(&self.library.root));
        if self
            .editor
            .as_ref()
            .is_some_and(|e| e.work.id == id && untouched(&e.work))
        {
            let _guard = self.lock.hold();
            let _ = delete::delete_works(&self.library, &[id], &self.config.output_root);
            drop(_guard);
            self.reload_list();
        }
    }

    fn leave(&mut self, ctx: &egui::Context, to: Leave) {
        self.commit_texts();
        match to {
            Leave::Gallery => {
                self.discard_blank();
                self.reload_list();
                let closed = self.editor.take();
                self.leaving_editor = closed.filter(|_| self.screen == Screen::Editor);
                self.screen = Screen::Gallery;
            }
            Leave::Compare => {
                self.reload_list();
                self.screen = Screen::Compare;
            }
            Leave::ModelLibrary => {
                self.keep_a_work_open();
                self.rescan_models();
                self.screen = Screen::Models;
            }
            Leave::Options => {
                if self.options.is_none() {
                    self.options = Some(OptionsState::new(&self.config));
                    jobs::fetch_ollama_models_if_running(self.config.clone(), self.report.clone());
                }
                self.screen = Screen::Options;
            }
            // 받기 목록: 모델 탭의 「받기」 칸
            Leave::Models => {
                self.keep_a_work_open();
                self.rescan_models();
                self.models.shelf = crate::model_tab::Shelf::Get;
                self.models.selected = None;
                self.screen = Screen::Models;
                self.check_installed();
            }
            Leave::Version(id) => {
                if let Some(editor) = self.editor.as_mut() {
                    editor.select_version(&id);
                }
            }
            Leave::Result(version, result) => {
                if let Some(editor) = self.editor.as_mut() {
                    if editor.version_id != version {
                        editor.select_version(&version);
                    }
                    editor.result_id = Some(result);
                    editor.result_memo =
                        editor.result().map(|r| r.memo.clone()).unwrap_or_default();
                    self.viewer.cursor = None;
                    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("focus_result_memo"), true));
                }
            }
            Leave::Work(id) => {
                self.viewer.from_gallery = false;
                if self.blank_work.as_deref() != Some(id.as_str()) {
                    self.discard_blank();
                }
                self.open_work(&id);
            }
            Leave::NewBlank => {
                self.viewer.from_gallery = false;
                self.discard_blank();
                let (name, profile) = (t!("work.blank_name"), self.new_work_profile());
                match self.create_work(&name, "", &profile, None) {
                    Ok(id) => {
                        self.remember_blank(&id);
                        self.open_work(&id);
                    }
                    Err(error) => self.problem(error.to_string()),
                }
            }
            Leave::Update(setup) => {
                self.discard_blank();
                self.run_installer(ctx, &setup);
            }
            Leave::Quit => {
                let warnings = self.quit_warnings();
                // 옵션에서 확인을 껐거나 방금 저장 여부를 물었으면, 잃을 것이 있을 때만 다시 묻는다
                let ask = !warnings.is_empty() || (self.config.confirm_quit && !self.asked_unsaved);
                if ask && !self.quit_confirmed {
                    self.modal = Some(Modal::ConfirmQuit {
                        warnings,
                        dont_ask: false,
                    });
                } else {
                    self.discard_blank();
                    self.quit_now(ctx);
                }
            }
        }
    }

    /// 화면 전환처럼 편집 칸을 버리는 일이면 먼저 확인한다. 비교·옵션은 편집 칸을 그대로 둔다.
    pub fn request_leave(&mut self, ctx: &egui::Context, to: Leave) {
        let discards = matches!(
            to,
            Leave::Gallery
                | Leave::Version(_)
                | Leave::Work(_)
                | Leave::NewBlank
                | Leave::Quit
                | Leave::Update(_)
        );
        // 다른 테이크의 결과로 가는 것도 편집 중인 글을 버린다
        let discards = discards
            || matches!(&to, Leave::Result(version, _)
                if self.editor.as_ref().is_some_and(|e| e.version_id != *version));
        if discards && self.unsaved() {
            self.modal = Some(Modal::Unsaved(to));
        } else {
            self.leave(ctx, to);
        }
    }

    /// 편집 칸을 저장하고, 실제로 저장된 버전 id를 돌려준다.
    fn save_draft(&mut self) -> atelier_core::Result<String> {
        let Some(editor) = &self.editor else {
            return atelier_core::fail("error.gui.no_work");
        };
        let (work_id, version_id, draft) = (
            editor.work.id.clone(),
            editor.version_id.clone(),
            editor.draft.clone(),
        );
        if !editor.dirty() {
            return Ok(version_id);
        }
        let saved = {
            let _guard = self.lock.hold();
            self.library.load(&work_id).and_then(|mut work| {
                self.library.edit_version(&mut work, &version_id, |v| {
                    copy_content(&draft, v);
                    Ok(())
                })
            })
        }?;
        if let Some(editor) = self.editor.as_mut() {
            // 저장했으니 이전 편집 내용을 새로 읽은 값으로 바꾼다
            editor.draft = editor.stored().clone();
        }
        self.refresh_work(&work_id, false);
        if let Some(editor) = self.editor.as_mut() {
            editor.select_version(&saved);
        }
        if saved != version_id {
            let number = |id: &str| atelier_core::history::number_of(id).unwrap_or_default();
            self.say(&t!(
                "app.version.created",
                new = number(&saved),
                old = number(&version_id)
            ));
        }
        Ok(saved)
    }

    /// 모든 화면의 Ctrl+N(새 작품)과 Ctrl+,(옵션). 글 칸에서는 다른 뜻이 없는 키라 쓰는 중에도 받는다(새 작품은
    /// 이름 칸에 커서가 있는 채로 열린다). 창·팝업·모델 상세창이 떠 있으면
    /// 받지 않는다. 눌렀으면 `true`
    pub(crate) fn global_keys(&mut self, ctx: &egui::Context) -> bool {
        if self.modal.is_some() || self.models.selected.is_some() || egui::Popup::is_any_open(ctx) {
            return false;
        }
        let action = if pressed_once(ctx, NEW_KEY) {
            Action::NewBlank
        } else if pressed_once(ctx, OPTIONS_KEY) {
            Action::Go(Leave::Options)
        } else {
            return false;
        };
        self.close_inside();
        self.viewer.from_gallery = false;
        self.actions.push(action);
        true
    }

    /// 편집 화면의 Ctrl+S(저장)와 Ctrl+Enter(생성). 창이 떠 있으면 받지 않는다.
    fn editor_shortcuts(&mut self, ctx: &egui::Context) {
        let covered = self.modal.is_some()
            || (self.viewer.is_open() && self.config.image_view == ImageView::InWindow);
        if self.screen != Screen::Editor || self.editor.is_none() || covered {
            return;
        }
        let save = pressed_once(ctx, SAVE_KEY);
        let generate = pressed_once(ctx, GENERATE_KEY);
        if !save && !generate {
            return;
        }
        // 단추를 누를 때와 달리 글 칸이 커서를 잃지 않으므로, 쓰던 이름과 메모를 먼저 반영한다
        self.commit_texts();
        if generate {
            let blocked = self
                .editor
                .as_ref()
                .and_then(|state| self.generate_blocker(state));
            match blocked {
                Some(why) if why.is_empty() => {}
                Some(why) => self.say(&why),
                None => self.actions.push(Action::Generate),
            }
        } else {
            self.actions.push(Action::SaveDraft);
        }
    }

    fn editor_work_id(&self) -> Option<String> {
        self.editor.as_ref().map(|e| e.work.id.clone())
    }

    pub fn handle(&mut self, ctx: &egui::Context, action: Action) -> atelier_core::Result<()> {
        if let Action::Favorite(..) = action {
            crate::applog::action("favorite work");
        }
        match action {
            Action::Go(to) => {
                self.asked_unsaved = false;
                self.request_leave(ctx, to);
            }
            Action::OpenLog => self.open_log_window(ctx),
            Action::Model(action) => self.handle_model(ctx, *action)?,
            Action::Ollama(action) => self.handle_ollama(action)?,
            Action::Quit => self.want_quit(ctx),
            Action::Open(modal) => self.modal = Some(modal),
            Action::ManageStyles(wanted) => {
                let root = self.library.root.clone();
                self.style_manager.open(&root, wanted);
                self.modal = Some(Modal::Styles);
            }
            Action::AskDeleteWorks(ids) => self.ask_delete_works(ids),
            Action::SendExample(recipe, name, asked) => {
                // 조용히 연 작품은 고친 것이 있을 때만 묻는다
                let in_use = self.editor.is_some() && (!self.quietly_opened || self.unsaved());
                if in_use && !asked {
                    self.modal = Some(Modal::SendExample { recipe, name });
                } else {
                    self.send_example(ctx, &recipe, &name);
                }
            }
            Action::AskDeleteVersion(version) => self.ask_delete_version(version),
            Action::AskRemoveResult(result) => {
                self.viewer.asking = false;
                self.ask_remove_result(result);
            }
            Action::AskRemoveViewed => {
                let viewed = self.editor.as_ref().and_then(|e| {
                    let id = self.viewer.cursor.as_deref().or(e.result_id.as_deref())?;
                    e.all_results()
                        .iter()
                        .any(|(_, r)| r.id == id)
                        .then(|| id.to_owned())
                });
                if let Some(result) = viewed {
                    self.viewer.asking = self.config.image_view == ImageView::NewWindow;
                    self.ask_remove_result(result);
                }
            }
            Action::OpenWork(id) => self.request_leave(ctx, Leave::Work(id)),
            Action::OpenFound(id) => {
                self.request_leave(ctx, Leave::Work(id.clone()));
                self.show_found(&id, false);
            }
            Action::ViewWork(id) => {
                self.request_leave(ctx, Leave::Work(id.clone()));
                self.show_found(&id, true);
                if self.editor.as_ref().is_some_and(|e| e.work.id == id) {
                    self.viewer.cursor = None;
                    self.viewer.open(ctx, &self.library.root);
                    self.viewer.from_gallery = true;
                    // 화면은 갤러리에 그대로 둔다. 탭이 옮겨 가는 모습 없이 뷰어만 그 위로 떠오른다
                    self.screen = Screen::Gallery;
                }
            }
            // 방금 만든 빈 작품에 아무것도 쓰지 않았으면 또 만들지 않는다
            Action::NewBlank => {
                // 이름 칸에 쓰던 글을 먼저 반영해야 빈 작품인지 바로 가린다
                self.commit_texts();
                let fresh = !self.unsaved()
                    && self.editor.as_ref().is_some_and(|e| {
                        self.blank_work.as_deref() == Some(e.work.id.as_str()) && untouched(&e.work)
                    });
                if fresh {
                    self.go_editor();
                } else {
                    self.request_leave(ctx, Leave::NewBlank);
                }
            }
            Action::NewFromPicture(original) => {
                let path = &original.path;
                let named = (!atelier_core::analysis::is_pasted_path(&self.library.root, path))
                    .then(|| {
                        path.file_stem()
                            .and_then(|s| s.to_str())
                            .map(|s| s.chars().take(100).collect::<String>())
                    })
                    .flatten()
                    .filter(|s| !s.trim().is_empty());
                let (name, profile) = (
                    named.unwrap_or_else(|| t!("work.blank_name")),
                    self.new_work_profile(),
                );
                match self.create_work(&name, "", &profile, None) {
                    Ok(id) => {
                        self.remember_blank(&id);
                        let output = self.config.output_root.clone();
                        let added = self.change_work(&id, |lib, work| {
                            let first = work.versions[0].id.clone();
                            atelier_core::analysis::add_original(
                                lib, work, &first, &original, &output,
                            )
                        });
                        match added {
                            Err(error) => self.problem(error.to_string()),
                            Ok(()) => {
                                let first = self
                                    .shelf
                                    .works
                                    .iter()
                                    .find(|w| w.id == id)
                                    .map(|w| w.versions[0].id.clone());
                                if let (Some(recipe), Some(first)) = (&original.recipe, first) {
                                    self.apply_recipe(&id, &first, recipe);
                                }
                            }
                        }
                        self.request_leave(ctx, Leave::Work(id));
                    }
                    Err(error) => self.problem(error.to_string()),
                }
            }
            Action::AnalyzeTake => {
                let target = self.editor.as_ref().and_then(|state| {
                    self.analysis_source(state)
                        .map(|source| (state.work.id.clone(), state.version_id.clone(), source))
                });
                if let Some((work_id, version_id, source)) = target {
                    self.analyzing = Some(t!("analysis.preparing"));
                    self.analyzing_work = Some(work_id.clone());
                    jobs::start_analysis(
                        self.library.root.clone(),
                        self.config.clone(),
                        work_id,
                        version_id,
                        source,
                        self.report.clone(),
                    );
                }
            }
            Action::ExtractPrompt(path, new_work) => self.extract_prompt(ctx, path, new_work),
            Action::FindModel(name, lora) => {
                let report = self.report.clone();
                std::thread::spawn(move || {
                    let found = if lora {
                        atelier_core::civitai::search_lora(&name)
                    } else {
                        atelier_core::civitai::search_checkpoint(&name)
                    };
                    let url = found
                        .ok()
                        .and_then(|ids| ids.first().copied())
                        .map(|id| format!("https://civitai.com/models/{id}"));
                    report.send(Event::ModelFound(url));
                });
            }
            Action::RememberModel(profile, model) => {
                if let Some(found) = self.profiles.iter_mut().find(|p| p.id == profile)
                    && !model.is_empty()
                    && found.defaults.get("model").and_then(|m| m.as_str()) != Some(model.as_str())
                {
                    found.defaults.insert("model".into(), model.clone().into());
                    if let Some(options) = self.options.as_mut() {
                        options
                            .config
                            .profile_models
                            .insert(profile.clone(), model.clone());
                    }
                    self.config.profile_models.insert(profile, model);
                    if let Err(error) = self.config.save(&self.library.root) {
                        self.problem(error.to_string());
                    }
                }
            }
            Action::ReloadList => {
                self.reload_list();
                self.refresh_lists();
            }
            Action::Say(text) => self.say(&text),
            Action::Favorite(id, value) => self.change_work(&id, |lib, w| {
                w.favorite = value;
                lib.save(w)
            })?,
            Action::Hide(ids, value) => {
                for id in ids {
                    self.change_work(&id, |lib, w| {
                        w.hidden = value;
                        lib.save(w)
                    })?;
                }
            }
            Action::Duplicate(id, version) => {
                let copy = {
                    let _guard = self.lock.hold();
                    self.library.load(&id).and_then(|w| {
                        let name: String = t!("work.copy_name", name = w.name)
                            .chars()
                            .take(120)
                            .collect();
                        self.library.duplicate(&w, &version, &name)
                    })
                }?;
                self.reload_list();
                self.say(&t!("app.duplicated"));
                self.request_leave(ctx, Leave::Work(copy.id));
            }
            Action::StepViewer(step) => {
                let next = self.editor.as_ref().and_then(|e| {
                    let all = e.all_results();
                    let current = self.viewer.cursor.as_deref().or(e.result_id.as_deref())?;
                    let at = all.iter().position(|(_, r)| r.id == current)?;
                    let moved = (at as isize + step).rem_euclid(all.len() as isize) as usize;
                    Some(all[moved].1.id.clone())
                });
                if next.is_some() {
                    self.viewer.cursor = next;
                }
            }
            Action::SelectResult(id) => {
                self.viewer.cursor = None;
                self.commit_texts();
                if let Some(editor) = self.editor.as_mut() {
                    editor.result_id = Some(id);
                    editor.result_memo =
                        editor.result().map(|r| r.memo.clone()).unwrap_or_default();
                }
            }
            Action::StepResult(step) => {
                let next = self.editor.as_ref().and_then(|e| {
                    let results = &e.stored().results;
                    let at = results
                        .iter()
                        .position(|r| Some(r.id.as_str()) == e.result_id.as_deref())?;
                    let moved = (at as isize + step).rem_euclid(results.len() as isize) as usize;
                    Some(results[moved].id.clone())
                });
                if let Some(id) = next {
                    self.handle(ctx, Action::SelectResult(id))?;
                }
            }
            Action::OpenViewer => {
                self.viewer.cursor = None;
                self.viewer.open(ctx, &self.library.root);
            }
            Action::PutCompare(slot, work, result) => {
                self.basket.put(slot, work, result);
                self.say(&t!(
                    "app.compare.added",
                    slot = crate::compare::slot_name(slot)
                ));
            }
            Action::Reveal(path) => {
                // 탐색기는 `/`가 섞이거나 `\\?\`로 시작하는 경로를 못 읽고 문서 폴더를 연다.
                // 모델 경로는 상대 경로의 `/`가 섞여 있으므로 `\`로 통일해 따옴표로 감싼다
                use std::os::windows::process::CommandExt;
                let plain = atelier_core::results::plain_path(&path);
                let text = plain.display().to_string().replace('/', "\\");
                std::process::Command::new("explorer")
                    .raw_arg(format!("/select,\"{text}\""))
                    .spawn()
                    .map_err(|e| atelier_core::Error {
                        msg: "error.gui.explorer".into(),
                        detail: Some(e.to_string()),
                    })?;
            }
            Action::SaveDraft => {
                self.save_draft()?;
            }
            Action::Generate => {
                if self.setup_needed_first() {
                    return Ok(());
                }
                // 저장하면서 버전이 바뀔 수 있어, 화면에 보인 시드를 먼저 챙긴다
                let shown = self.editor.as_mut().and_then(|e| e.take_random_seed());
                let version_id = self.save_draft()?;
                let Some(work_id) = self.editor_work_id() else {
                    return Ok(());
                };
                let skip = self
                    .editor
                    .as_ref()
                    .map(|state| self.used_seeds(state).into_iter().collect())
                    .unwrap_or_default();
                self.batches.entry(work_id.clone()).or_default();
                let _ = self.generator.send(Command::Generate {
                    work_id,
                    version_id,
                    seed: shown,
                    skip,
                });
            }
            Action::AskUpscale(result) => {
                let wanted = self
                    .editor
                    .as_ref()
                    .and_then(|e| e.draft.settings.as_ref()?.upscale.clone())
                    .unwrap_or_else(crate::upscale_ui::initial);
                self.modal = Some(Modal::Upscale { result, wanted });
            }
            Action::StartUpscale { result, wanted } => {
                if self.setup_needed_first() {
                    return Ok(());
                }
                self.commit_texts();
                let Some(work_id) = self.editor_work_id() else {
                    return Ok(());
                };
                self.batches.entry(work_id.clone()).or_default();
                self.send(Command::Upscale {
                    work_id,
                    result_id: result,
                    wanted,
                });
            }
            Action::Cancel(work_id) => {
                let _ = self.generator.send(Command::Cancel { work_id });
            }
            Action::Pick(target, kind, start) => {
                if self.pick.is_none() {
                    self.pick = Some((target, dialogs::open(kind, start)));
                }
            }
            Action::RefreshLists => self.refresh_lists(),
            Action::MoveExamples => self.move_examples(),
            Action::RefreshOllama => {
                let config = self
                    .options
                    .as_ref()
                    .map(|o| o.config.clone())
                    .unwrap_or_else(|| self.config.clone());
                jobs::fetch_ollama_models(config, self.report.clone());
                self.say(&t!("app.ollama.reading"));
            }
            Action::SaveOptions { confirmed } => self.save_options(confirmed)?,
            Action::AutoSaveOptions => self.auto_save_options(),
            Action::ToggleComfy => self.toggle_comfy(),
            Action::AskDownload(ids) => self.ask_download(ids),
            Action::AskLink => self.open_link_dialog(),
            Action::StartDownload(ids) => self.start_download(ids),
            Action::ComfySetup { for_options } => self.open_comfy_setup(for_options),
            Action::ResetOptions => self.reload_options(),
            Action::CoverOf(work, result) => self.change_work(&work, |lib, w| {
                w.cover_result_id = Some(result);
                lib.save(w)
            })?,
            // 아래는 모두 열린 작품에 대한 일
            other => {
                let Some(id) = self.editor_work_id() else {
                    return Ok(());
                };
                match other {
                    Action::Rename(name) => self.change_work(&id, |lib, w| {
                        w.name = name;
                        lib.save(w)
                    })?,
                    Action::WorkMemo(memo) => self.change_work(&id, |lib, w| {
                        w.memo = memo;
                        lib.save(w)
                    })?,
                    Action::AddTag(tag) => self.change_work(&id, |lib, w| {
                        if !w.tags.contains(&tag) {
                            w.tags.push(tag);
                        }
                        lib.save(w)
                    })?,
                    Action::RemoveTag(tag) => self.change_work(&id, |lib, w| {
                        w.tags.retain(|t| *t != tag);
                        lib.save(w)
                    })?,
                    Action::Rate(target, rating, memo) => self
                        .change_work(&id, |lib, w| lib.rate(w, &target, rating, memo.as_deref()))?,
                    Action::Cover(result) => self.change_work(&id, |lib, w| {
                        w.cover_result_id = Some(result);
                        lib.save(w)
                    })?,
                    Action::Adult(result, on) => self.change_work(&id, |lib, w| {
                        if let Some(item) = w.result_mut(&result) {
                            item.adult = on;
                        }
                        lib.save(w)
                    })?,
                    Action::Restore(result) => {
                        self.change_work(&id, |lib, w| results::restore_result(lib, w, &result))?;
                        self.forget_images(&id, &result);
                        self.say(&t!("app.restored"));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn forget_images(&mut self, work_id: &str, result_id: &str) {
        let path = self
            .shelf
            .works
            .iter()
            .find(|w| w.id == work_id)
            .and_then(|w| w.results().find(|r| r.id == result_id))
            .map(|r| results::result_path(&self.config.output_root, r));
        if let Some(path) = path {
            self.images.forget(&path);
        }
    }

    fn poll_events(&mut self, ctx: &egui::Context) {
        let mut counted = false;
        while let Ok(event) = self.events.try_recv() {
            counted |= matches!(
                event,
                Event::Submitted { .. }
                    | Event::Changed { .. }
                    | Event::Finished { .. }
                    | Event::Problem(_)
            );
            match event {
                Event::Submitted {
                    work_id,
                    prompt_ids,
                } => {
                    let batch = self.batches.entry(work_id.clone()).or_default();
                    batch.prompt_ids.extend(prompt_ids);
                    self.refresh_work(&work_id, false);
                }
                Event::Translating { work_id, on } => {
                    if let Some(batch) = self.batches.get_mut(&work_id) {
                        batch.translating = on;
                    }
                }
                Event::Progress(progress) => {
                    for batch in self.batches.values_mut() {
                        if let Some(index) = batch
                            .prompt_ids
                            .iter()
                            .position(|id| *id == progress.prompt_id)
                        {
                            batch.current = index;
                            batch.step = progress.value as f32 / progress.max.max(1) as f32;
                            batch.node.clone_from(&progress.node);
                        }
                    }
                }
                Event::Preview { prompt_id, image } => {
                    if let Some(batch) = self
                        .batches
                        .values_mut()
                        .find(|b| b.prompt_ids.contains(&prompt_id))
                    {
                        match &mut batch.preview {
                            Some(texture) => texture.set(image, egui::TextureOptions::LINEAR),
                            None => {
                                batch.preview = Some(ctx.load_texture(
                                    "generation_preview",
                                    image,
                                    egui::TextureOptions::LINEAR,
                                ))
                            }
                        }
                    }
                }
                Event::Changed { work_id, linked } => {
                    if let Some(batch) = self.batches.get_mut(&work_id) {
                        batch.current =
                            (batch.current + linked).min(batch.prompt_ids.len().saturating_sub(1));
                        batch.step = 0.0;
                        batch.preview = None;
                    }
                    if linked > 0 {
                        self.sparks.complete(&work_id);
                    }
                    self.refresh_work(&work_id, true);
                    self.say(&t!("app.linked", count = linked));
                }
                Event::Finished { work_id } => {
                    self.batches.remove(&work_id);
                    self.refresh_work(&work_id, false);
                }
                Event::FilesChecked { work_id, checks } => {
                    let shown = self.shelf.works.iter().find(|w| w.id == work_id).cloned();
                    if shown.is_some_and(|mut work| {
                        !results::apply_checks(&mut work, &checks).is_empty()
                    }) {
                        let saved = self.change_work(&work_id, |lib, work| {
                            results::apply_checks(work, &checks);
                            lib.save(work)
                        });
                        if let Err(error) = saved {
                            self.problem(error.to_string());
                        }
                    }
                }
                Event::Ask { place, modal } => match modal {
                    Ok(modal) if self.modal.is_none() && place == self.place() => {
                        self.modal = Some(*modal)
                    }
                    Ok(_) => {}
                    Err(error) => self.problem(error),
                },
                Event::Deleted {
                    version: None,
                    outcome,
                } => self.works_deleted(outcome),
                Event::Deleted {
                    version: Some((id, version)),
                    outcome,
                } => self.version_deleted(&id, &version, outcome),
                Event::Note(text) => self.say(&text),
                Event::Problem(text) => self.problem(text),
                Event::Notify(notice) => {
                    self.show_notice(*notice, self.config.notify_picture);
                }
                Event::NoticeClicked(work_id, version_id) => {
                    self.window.show();
                    self.request_leave(ctx, Leave::Work(work_id.clone()));
                    // 저장하지 않은 글을 물었으면 그 답을 기다린다
                    if self.modal.is_none()
                        && let Some(version_id) = version_id
                        && let Some(editor) = self.editor.as_mut()
                        && editor.work.id == work_id
                    {
                        editor.select_version(&version_id);
                    }
                }
                Event::Lists(Ok(lists)) => {
                    self.lists = lists;
                    self.verify_downloads_are_listed();
                }
                Event::Download { id, serial, event } => self.download_event(id, serial, event),
                Event::LinkFound(serial, found) => self.link_found(serial, found),
                Event::UpdateChecked(id, found) => self.update_checked(id, found),
                Event::Versions(id, versions) => self.versions_fetched(id, versions),
                Event::LorasFound(urls, missed) => self.loras_found(urls, missed),
                Event::ModelFound(Some(url)) => {
                    if self.modal.is_none() {
                        self.open_link_with(url);
                    }
                }
                Event::ModelFound(None) => self.say(&t!("editor.find.none")),
                Event::Duplicates(found) => self.duplicates_found(found),
                // 꺼져 있는 것은 위쪽 줄의 상태로 알 수 있다
                Event::Lists(Err(error)) => {
                    if self.server.state().is_up() {
                        self.problem(t!("app.lists.failed", error = error));
                    }
                }
                Event::Server(server::Notice::Changed(state)) => {
                    let was_up = std::mem::replace(&mut self.comfy_up, state.is_up());
                    if !was_up && state.is_up() {
                        self.refresh_lists();
                        if state == server::State::Running {
                            self.say(&t!("app.comfy.started"));
                        }
                    }
                }
                Event::Server(server::Notice::Failed(error)) => self.problem(error.to_string()),
                Event::Server(server::Notice::Exited(code)) => {
                    let code = code.map_or_else(|| "?".to_owned(), |c| c.to_string());
                    self.problem(t!("app.comfy.exited", code = code));
                }
                Event::ComfyFound(found, desktop) => {
                    if let Some(Modal::ComfySetup(setup)) = self.modal.as_mut() {
                        setup.found(found, desktop);
                    }
                }
                Event::AnalysisStage(stage) => self.analyzing = Some(stage),
                Event::AnalysisDone {
                    work_id,
                    version_id,
                    reading,
                } => {
                    self.analyzing = None;
                    self.analyzing_work = None;
                    match reading {
                        // 분석하는 동안 쓴 글은 지키고, 비어 있는 블록만 채운다
                        Ok(reading) => {
                            self.sparks.complete(&work_id);
                            let missed = reading.missed();
                            let applied = self.change_work(&work_id, |lib, work| {
                                if atelier_core::analysis::apply_reading(
                                    work,
                                    &version_id,
                                    *reading,
                                ) {
                                    lib.save(work)
                                } else {
                                    Ok(())
                                }
                            });
                            self.offer_to_draft(&work_id, &version_id);
                            match applied {
                                Ok(()) => self.say(&t!("app.analysis.done")),
                                Err(error) => self.problem(error.to_string()),
                            }
                            for text in missed {
                                self.notices.post(
                                    &text,
                                    crate::status::Kind::Warn,
                                    true,
                                    self.clock,
                                );
                            }
                        }
                        Err(error) => self.problem(t!("app.analysis.failed", error = error)),
                    }
                }
                Event::Models(files) => {
                    self.models.read_folders(&self.config.model_root);
                    self.model_library.replace_all(files);
                    // LoRA Manager 레시피의 모델은 해시로 찾으므로 모델 목록이 바뀌면 다시 읽는다
                    self.reload_recipes();
                    self.refresh_previews();
                    self.recount_updates();
                }
                Event::ModelDone {
                    path,
                    edited,
                    result,
                } => self.model_job_done(&path, edited, result),
                Event::CliLogin(cli, exe, login) => self.cli_checked(cli, &exe, login),
                Event::OllamaModels(Ok(models)) => self.ollama_models = models,
                Event::TaggerAdded(Ok(name)) => self.say(&t!("models.tags.added", name = name)),
                Event::TaggerAdded(Err(error)) => self.problem(error.to_string()),
                Event::OllamaModels(Err(error)) => self.problem(error),
                Event::Ollama(notice) => self.ollama_notice(notice),
                Event::OllamaStarted(child) => {
                    self.ollama
                        .request(atelier_core::ollama::Request::Mine(child.id()));
                    self.started_ollama.push(child);
                    self.say(&t!("app.ollama.started"));
                }
            }
        }
        if counted {
            self.usage = atelier_core::stats::usage(&self.library.root);
            self.lm_usage = atelier_core::lora_manager::find(&self.config).map(|lm| lm.usage());
            self.reach = atelier_core::stats::history(&self.library.root);
        }
    }

    fn poll_pick(&mut self) {
        let Some((target, receiver)) = &self.pick else {
            return;
        };
        let target = *target;
        let picked = match receiver.try_recv() {
            Ok(value) => value,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => None,
        };
        self.pick = None;
        let Some(path) = picked else { return };
        match target {
            PickTarget::OutputFolder => {
                if let Some(options) = self.options.as_mut() {
                    options.output_text = path.display().to_string();
                }
            }
            PickTarget::CliExe(cli) => {
                if let Some(options) = self.options.as_mut() {
                    let text = path.display().to_string();
                    match cli {
                        atelier_core::cli_engine::Cli::Codex => options.config.codex_exe = text,
                        atelier_core::cli_engine::Cli::Claude => options.config.claude_exe = text,
                        atelier_core::cli_engine::Cli::Agy => options.config.agy_exe = text,
                    }
                }
            }
            PickTarget::OllamaExe => {
                if let Some(options) = self.options.as_mut() {
                    options.config.ollama_exe = path.display().to_string();
                }
            }
            PickTarget::ModelFolder => {
                if let Some(options) = self.options.as_mut() {
                    options.model_text = path.display().to_string();
                }
            }
            PickTarget::ComfyDir => {
                if let Some(Modal::ComfySetup(setup)) = self.modal.as_mut() {
                    setup.picked_folder(&path);
                } else if let Some(options) = self.options.as_mut() {
                    match atelier_core::detect::inspect(&path, atelier_core::detect::Source::Picked)
                    {
                        Some(install) => {
                            options.config.comfy_dir = install.dir.display().to_string();
                            if let Some(python) = install.python {
                                options.config.comfy_python = python.display().to_string();
                            }
                        }
                        None => options.config.comfy_dir = path.display().to_string(),
                    }
                }
            }
            PickTarget::ComfyPython => {
                if let Some(Modal::ComfySetup(setup)) = self.modal.as_mut() {
                    setup.python = path.display().to_string();
                } else if let Some(options) = self.options.as_mut() {
                    options.config.comfy_python = path.display().to_string();
                }
            }
            PickTarget::KindFolder(index) => {
                if let (Some(options), Some(kind)) = (
                    self.options.as_mut(),
                    atelier_core::catalog::KINDS.get(index),
                ) {
                    options
                        .config
                        .model_folders
                        .insert((*kind).to_owned(), path.display().to_string());
                }
            }
            PickTarget::AddResult => self.receive_picture(path),
            PickTarget::ModelPreview => self.preview_picked(path),
            PickTarget::RecipeImage => self.recipe_from_image(&path),
            PickTarget::TaggerFile => self.add_tagger(path),
        }
    }

    /// 시험 전용: 생성 없이 중간 그림이 있는 작업을 넣고 뺀다
    #[cfg(feature = "tour")]
    fn fake_generation(&mut self, ctx: &egui::Context) {
        let Some(path) = ctx
            .data_mut(|d| d.remove_temp::<std::path::PathBuf>(egui::Id::unique("fake_generation")))
        else {
            return;
        };
        let Some(work) = self.editor.as_ref().map(|e| e.work.id.clone()) else {
            return;
        };
        // `gen done`은 그림 하나가 끝난 것처럼 한다
        if path.as_os_str() == "done" {
            self.sparks.complete(&work);
            self.batches.remove(&work);
            return;
        }
        // `gen analyze`는 추출 중, `gen analyzed`는 추출이 끝난 순간
        if path.as_os_str() == "analyze" {
            self.analyzing_work = Some(work);
            return;
        }
        if path.as_os_str() == "analyzed" {
            self.analyzing_work = None;
            self.sparks.complete(&work);
            return;
        }
        // `gen wait`은 중간 모습이 아직 없는 생성 중 상태
        if path.as_os_str() == "wait" {
            self.batches.insert(work, Batch::default());
            return;
        }
        match image::open(&path) {
            Ok(image) => {
                let image = image.to_rgba8();
                let size = [image.width() as usize, image.height() as usize];
                let texture = ctx.load_texture(
                    "fake",
                    egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
                    egui::TextureOptions::LINEAR,
                );
                self.batches.insert(
                    work,
                    Batch {
                        step: 0.5,
                        preview: Some(texture),
                        ..Batch::default()
                    },
                );
            }
            Err(_) => {
                self.batches.remove(&work);
            }
        }
    }

    pub(crate) fn modal_ui(&mut self, ctx: &egui::Context) {
        // 링크로 받기 창은 모델 상세창과 같은 틀로 따로 그린다(`link_window`)
        if matches!(self.modal, Some(Modal::Link(_))) {
            return;
        }
        // 열릴 때는 떠오르고, 닫힐 때는 마지막 모습이 옅어진다. 창의 동작은 누른 즉시 실행된다
        let kept = egui::Id::unique("modal_leaving");
        let layer_key = egui::Id::unique("modal_layer");
        let now = ctx.input(|i| i.time);
        let pass = ctx.cumulative_pass_nr();
        let before = ctx.data(|d| d.get_temp::<Leaving>(kept));
        let Some(mut modal) = self.modal.take() else {
            if let Some(mut leaving) = before {
                // 한참 쉬다가 닫아도 닫은 순간부터 잰다
                let since = *leaving.left.get_or_insert(now);
                let left = 1.0 - ((now - since) as f32 / crate::anim::FAST).clamp(0.0, 1.0);
                if left > 0.0 {
                    egui::tv::replay(ctx, &leaving.shapes, left);
                    ctx.data_mut(|d| d.insert_temp(kept, leaving));
                    ctx.request_repaint();
                } else {
                    ctx.data_mut(|d| d.remove::<Leaving>(kept));
                }
            }
            return;
        };
        let opened = before
            .filter(|l| l.left.is_none() && pass <= l.pass + 2)
            .map_or(now, |l| l.opened);
        let mut keep = true;
        // 입력·편집하는 창은 옮길 수 있고, 확인·안내 창은 내용에 맞춘 가운데 창이다
        let closed = match window_spec(&modal) {
            Some(spec) => {
                let root = self.library.root.clone();
                let mut places = std::mem::take(&mut self.dialog_places);
                let closed = dialog_window::show(ctx, &root, &spec, &mut places, |ui| {
                    self.modal_body(ui, &mut modal, &mut keep)
                });
                self.dialog_places = places;
                // 저장하지 않은 프리셋이 있으면 닫기 전에 창 안에서 묻는다
                closed
                    && !(matches!(modal, Modal::Styles)
                        && !{
                            let root = self.library.root.clone();
                            self.style_manager.try_close(&root)
                        })
            }
            None => {
                let wants_close = egui::Modal::new(egui::Id::unique("modal"))
                    .show(ctx, |ui| self.modal_body(ui, &mut modal, &mut keep))
                    .should_close();
                wants_close && !(matches!(modal, Modal::Update) && self.update_locked())
            }
        };
        if let Some(layer) = ctx.data(|d| d.get_temp::<egui::LayerId>(layer_key)) {
            let p = ((now - opened) as f32 / crate::anim::FAST).clamp(0.0, 1.0);
            let shapes = egui::tv::settle(ctx, layer, egui::emath::easing::cubic_out(p));
            ctx.data_mut(|d| {
                d.insert_temp(
                    kept,
                    Leaving {
                        shapes: std::sync::Arc::new(shapes),
                        opened,
                        pass,
                        left: None,
                    },
                )
            });
            if p < 1.0 {
                ctx.request_repaint();
            }
        }
        // 처리 중에 다른 확인 창이 열렸으면 그것을 남긴다
        if keep && !closed && self.modal.is_none() {
            self.modal = Some(modal);
        } else {
            // 닫힌 창 없이 바로 다시 그린다. 그러지 않으면 다음 첫 클릭이 닫힌 창에 막힐 수 있다
            ctx.request_repaint();
        }
    }

    fn modal_body(&mut self, ui: &mut egui::Ui, modal: &mut Modal, keep_open: &mut bool) {
        let layer = ui.layer_id();
        ui.ctx()
            .data_mut(|d| d.insert_temp(egui::Id::unique("modal_layer"), layer));
        let mut keep = *keep_open;
        match modal {
            Modal::ComfySetup(setup) => self.comfy_setup_modal(ui, setup, &mut keep),
            Modal::Download { ids, accepted } => self.download_modal(ui, ids, accepted, &mut keep),
            Modal::Link(_) => {}
            Modal::ComfyStop {
                external,
                generating,
            } => self.comfy_stop_modal(ui, *external, *generating, &mut keep),
            Modal::ConfirmQuit { warnings, dont_ask } => {
                let lines: Vec<Line> = warnings.iter().map(|w| Line::Warning(w.clone())).collect();
                let (name, help) = (t!("dialog.quit.dont_ask"), t!("dialog.quit.dont_ask.help"));
                // 잃을 것이 있는 확인은 끌 수 없으므로 그때는 선택 칸을 보이지 않는다
                let check = (warnings.is_empty() && self.config.confirm_quit).then_some((
                    &mut *dont_ask,
                    name.as_str(),
                    help.as_str(),
                ));
                match widgets::notice(
                    ui,
                    &t!("dialog.quit.title"),
                    &lines,
                    check,
                    &[(t!("app.quit"), true), cancel_button()],
                ) {
                    Some(0) => {
                        keep = false;
                        if *dont_ask {
                            self.config.confirm_quit = false;
                            if let Some(options) = self.options.as_mut() {
                                options.config.confirm_quit = false;
                            }
                            if let Err(error) = self.config.save(&self.library.root) {
                                self.problem(error.to_string());
                            }
                        }
                        self.quit_confirmed = true;
                        self.quit_now(ui.ctx());
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::ModelFiles(task) => self.model_files_modal(ui, task, &mut keep),
            Modal::Update => self.update_modal(ui, &mut keep),
            Modal::SaveRecipe(draft) => self.save_recipe_modal(ui, draft, &mut keep),
            Modal::RecipeInfo { id, .. } => self.recipe_info_modal(ui, id, &mut keep),
            Modal::RenameRecipe { id, name } => self.recipe_rename_modal(ui, id, name, &mut keep),
            Modal::MissingLoras(missing) => self.missing_loras_modal(ui, missing, &mut keep),
            Modal::Duplicates(found) => self.duplicates_modal(ui, found, &mut keep),
            Modal::TrayNotice => {
                let lines = [Line::Text(t!("dialog.tray.body"))];
                match widgets::notice(
                    ui,
                    &t!("dialog.tray.title"),
                    &lines,
                    None,
                    &[(t!("dialog.tray.confirm"), true), cancel_button()],
                ) {
                    Some(0) => {
                        keep = false;
                        self.config.tray_notice_shown = true;
                        if let Some(options) = self.options.as_mut() {
                            options.config.tray_notice_shown = true;
                        }
                        if let Err(error) = self.config.save(&self.library.root) {
                            self.problem(error.to_string());
                        }
                        self.hide_to_tray();
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::Upscale { result, wanted } => {
                // 안내 한 줄이 들어가는 너비까지 창이 줄어든다
                dialog_window::fitted_label(ui, t!("dialog.upscale.body"));
                let size = self
                    .editor
                    .as_ref()
                    .and_then(|e| e.stored().results.iter().find(|r| r.id == *result))
                    .map_or((0, 0), |r| (r.width, r.height));
                let (ready, get) = dialog_window::card(ui, |ui| {
                    crate::upscale_ui::controls(
                        ui,
                        wanted,
                        size,
                        &self.upscalers,
                        &self.lists.upscale_missing,
                        crate::upscale_ui::Memory {
                            capacity: self.lists.capacity,
                            history: &self.reach,
                        },
                        true,
                    )
                });
                if get {
                    keep = false;
                    let ids = crate::upscale_ui::missing_ids(
                        &self.catalog,
                        &self.lists.upscale_missing,
                        &wanted.method,
                    );
                    self.actions.push(Action::AskDownload(ids));
                }
                dialog_window::footer(ui, |ui| {
                    if ui
                        .add_enabled(
                            ready && self.analyzing.is_none(),
                            egui::Button::new(t!("dialog.upscale.start")),
                        )
                        .clicked()
                    {
                        keep = false;
                        self.actions.push(Action::StartUpscale {
                            result: result.clone(),
                            wanted: wanted.clone(),
                        });
                    }
                    if ui.button(t!("common.close")).clicked() {
                        keep = false;
                    }
                });
            }
            Modal::Unsaved(to) => {
                let lines = [Line::Text(t!("dialog.unsaved.body"))];
                // 테이크를 옮기는 것은 닫는 것이 아니라 「이동」이라고 쓴다
                let moving = matches!(to, Leave::Version(_) | Leave::Result(..));
                let buttons = [
                    if moving {
                        (t!("dialog.unsaved.save_move"), true)
                    } else {
                        (t!("dialog.unsaved.save"), true)
                    },
                    if moving {
                        (t!("dialog.unsaved.discard_move"), true)
                    } else {
                        (t!("dialog.unsaved.discard"), true)
                    },
                    cancel_button(),
                ];
                match widgets::notice(ui, &t!("dialog.unsaved.title"), &lines, None, &buttons) {
                    Some(0) => match self.save_draft() {
                        Ok(_) => {
                            keep = false;
                            self.asked_unsaved = true;
                            self.leave(ui.ctx(), to.clone());
                        }
                        Err(error) => self.problem(error.to_string()),
                    },
                    Some(1) => {
                        if let Some(editor) = self.editor.as_mut() {
                            editor.draft = editor.stored().clone();
                        }
                        keep = false;
                        self.asked_unsaved = true;
                        self.leave(ui.ctx(), to.clone());
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::DeleteWorks {
                ids,
                names,
                blocked,
                images,
                kept,
            } => {
                let mut lines = Vec::new();
                if !ids.is_empty() {
                    lines.push(Line::Warning(t!(
                        "dialog.delete_work.warning",
                        works = ids.len(),
                        images = images
                    )));
                }
                lines.push(Line::List(names.clone()));
                if *kept > 0 {
                    lines.push(Line::Text(t!("delete.kept", count = kept)));
                }
                if !blocked.is_empty() {
                    lines.push(Line::Warning(t!(
                        "dialog.delete_work.blocked",
                        names = blocked.join(", ")
                    )));
                }
                let buttons = [(t!("dialog.trash"), !ids.is_empty()), cancel_button()];
                match widgets::notice(ui, &t!("dialog.delete_work.title"), &lines, None, &buttons) {
                    Some(0) => {
                        keep = false;
                        self.delete_works(ids.clone());
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::DeleteVersion {
                version,
                images,
                kept,
            } => {
                let title = t!(
                    "dialog.delete_version.title",
                    version = atelier_core::history::number_of(version).unwrap_or_default()
                );
                let mut lines = vec![
                    Line::Warning(t!("dialog.delete_version.warning", images = images)),
                    Line::Text(t!("dialog.delete_version.body")),
                ];
                if *kept > 0 {
                    lines.push(Line::Text(t!("delete.kept", count = kept)));
                }
                if self.unsaved()
                    && self
                        .editor
                        .as_ref()
                        .is_some_and(|e| e.version_id == *version)
                {
                    lines.push(Line::Warning(t!("dialog.delete_version.unsaved")));
                }
                let buttons = [(t!("dialog.delete_version.confirm"), true), cancel_button()];
                match widgets::notice(ui, &title, &lines, None, &buttons) {
                    Some(0) => {
                        keep = false;
                        self.delete_version(version.clone());
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::RemoveResult {
                result,
                trashes,
                stays,
            } => {
                let number = atelier_core::history::result_number(result);
                let body = if *trashes {
                    t!("dialog.remove_image.trash", id = number)
                } else if *stays {
                    t!("dialog.remove_image.keep", id = number)
                } else {
                    t!("dialog.remove_image.record", id = number)
                };
                let confirm = if *trashes {
                    t!("dialog.trash")
                } else {
                    t!("dialog.remove_image.confirm")
                };
                let buttons = [(confirm, true), cancel_button()];
                match widgets::notice(
                    ui,
                    &t!("dialog.remove_image.title"),
                    &[Line::Text(body)],
                    None,
                    &buttons,
                ) {
                    Some(0) => {
                        keep = false;
                        self.remove_result(result.clone());
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::SendExample { recipe, name } => {
                let buttons = [(t!("dialog.example.confirm"), true), cancel_button()];
                match widgets::notice(ui, &t!("dialog.example.title"), &[], None, &buttons) {
                    Some(0) => {
                        keep = false;
                        self.actions
                            .push(Action::SendExample(recipe.clone(), name.clone(), true));
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::ApplyRecipe {
                work,
                version,
                recipe,
            } => {
                let lines = [Line::Warning(t!("dialog.recipe.body"))];
                let buttons = [(t!("dialog.recipe.confirm"), true), cancel_button()];
                match widgets::notice(ui, &t!("dialog.recipe.title"), &lines, None, &buttons) {
                    Some(0) => {
                        keep = false;
                        self.apply_recipe(work, version, recipe);
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::ChangeOutput { lost } => {
                let lines = [Line::Warning(t!("dialog.output.body", count = lost))];
                let buttons = [(t!("dialog.output.confirm"), true), cancel_button()];
                match widgets::notice(ui, &t!("dialog.output.title"), &lines, None, &buttons) {
                    Some(0) => {
                        keep = false;
                        self.actions.push(Action::SaveOptions { confirmed: true });
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Modal::SaveStyle { name } => {
                dialog_window::card(ui, |ui| {
                    widgets::field(ui, &t!("style.field.name"), |ui, width| {
                        let field = ui.add(
                            crate::look::singleline(name)
                                .desired_width(width)
                                .char_limit(120),
                        );
                        dialog_window::focus_first(ui, &field);
                    });
                });
                // 담기는 글을 그대로 보여 준다. 스타일·매체는 항상 담는다
                let text = |key: &str| {
                    self.editor
                        .as_ref()
                        .and_then(|e| e.draft.blocks.get(key))
                        .map(|b| b.text().trim().to_owned())
                        .unwrap_or_default()
                };
                let (style, light, blank) = (
                    text("style"),
                    text("lighting"),
                    t!("dialog.style_save.blank"),
                );
                dialog_window::card(ui, |ui| {
                    widgets::field(ui, &t!("block.style"), |ui, width| {
                        dialog_window::text_area(
                            ui,
                            "save_style",
                            &mut style.as_str(),
                            width,
                            5,
                            &blank,
                        );
                    });
                    widgets::field(ui, &t!("block.lighting"), |ui, width| {
                        dialog_window::text_area(
                            ui,
                            "save_lighting",
                            &mut light.as_str(),
                            width,
                            3,
                            &blank,
                        );
                    });
                });
                dialog_window::footer(ui, |ui| {
                    if ui
                        .add_enabled(
                            !name.trim().is_empty(),
                            egui::Button::new(t!("common.save")),
                        )
                        .clicked()
                    {
                        let outcome = match &self.editor {
                            Some(e) => Style::from_blocks(name, &e.work.id, &e.draft.blocks)
                                .and_then(|style| style.save(&self.library.root)),
                            None => atelier_core::fail("error.gui.no_work"),
                        };
                        match outcome {
                            Ok(()) => {
                                keep = false;
                                self.say(&t!("dialog.style_save.done"));
                            }
                            Err(error) => self.problem(error.to_string()),
                        }
                    }
                    if ui.button(t!("common.close")).clicked() {
                        keep = false;
                    }
                });
            }
            Modal::Styles => self.manage_styles_body(ui, &mut keep),
            Modal::OllamaStop { owner, analyzing } => {
                self.ollama_stop_modal(ui, *owner, *analyzing, &mut keep)
            }
            Modal::OllamaGuide => self.ollama_guide_modal(ui, &mut keep),
        }
        *keep_open = keep;
    }

    /// 저장하지 않은 편집 내용이 있어도 방금 들어온 분석 글을 쓸 수 있게 편집 중인 사본에도 담는다.
    /// 「프롬프트 추출」: 지금 테이크는 건드리지 않고, 그림을 분석한 글을 새 테이크나 새 작품에 받는다.
    /// 그림에 담긴 생성 정보는 쓰지 않는다(그 글은 이미 이 테이크에 있다)
    fn extract_prompt(&mut self, ctx: &egui::Context, path: std::path::PathBuf, new_work: bool) {
        let Some((work_id, version_id)) = self
            .editor
            .as_ref()
            .map(|e| (e.work.id.clone(), e.version_id.clone()))
        else {
            return;
        };
        let target = if new_work {
            let original = match atelier_core::analysis::Original::read(path.clone()) {
                Ok(mut original) => {
                    original.recipe = None;
                    original
                }
                Err(error) => return self.problem(error.to_string()),
            };
            // 생성 결과의 파일 이름은 읽기 어려워서, 그림을 만든 작품의 이름을 따른다
            let name = self
                .editor
                .as_ref()
                .map(|e| e.work.name.clone())
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| t!("work.blank_name"));
            let profile = self.new_work_profile();
            let id = match self.create_work(&name, "", &profile, None) {
                Ok(id) => id,
                Err(error) => return self.problem(error.to_string()),
            };
            let output = self.config.output_root.clone();
            let mut first = None;
            let added = self.change_work(&id, |lib, work| {
                let take = work.versions[0].id.clone();
                atelier_core::analysis::add_original(lib, work, &take, &original, &output)?;
                first = Some(take);
                Ok(())
            });
            match (added, first) {
                (Ok(()), Some(first)) => (id, first),
                (Err(error), _) => return self.problem(error.to_string()),
                _ => return,
            }
        } else {
            let mut made = None;
            let added = self.change_work(&work_id, |lib, work| {
                made = Some(lib.add_analysis_take(work, &version_id)?);
                Ok(())
            });
            match (added, made) {
                (Ok(()), Some(take)) => (work_id, take),
                (Err(error), _) => return self.problem(error.to_string()),
                _ => return,
            }
        };
        let (work_id, take) = target;
        self.analyzing = Some(t!("analysis.preparing"));
        self.analyzing_work = Some(work_id.clone());
        jobs::start_analysis(
            self.library.root.clone(),
            self.config.clone(),
            work_id.clone(),
            take.clone(),
            path,
            self.report.clone(),
        );
        let to = if new_work {
            Leave::Work(work_id)
        } else {
            Leave::Version(take)
        };
        self.request_leave(ctx, to);
    }

    fn offer_to_draft(&mut self, work_id: &str, version_id: &str) {
        let Some(editor) = self
            .editor
            .as_mut()
            .filter(|e| e.work.id == work_id && e.version_id == version_id)
        else {
            return;
        };
        let stored = editor.stored().blocks.clone();
        let texts: Vec<(&str, &str)> = atelier_core::model::BLOCK_NAMES
            .iter()
            .filter_map(|name| {
                let from = stored
                    .get(name)
                    .filter(|b| b.origin == atelier_core::model::BlockOrigin::ContentAnalysis)?;
                editor
                    .draft
                    .blocks
                    .get(name)
                    .filter(|to| to.auto != from.auto)?;
                Some((*name, from.auto.as_str()))
            })
            .collect();
        atelier_core::analysis::offer_all(&mut editor.draft, &texts);
    }

    /// 이미지에 담긴 생성 정보를 테이크에 적어 넣는다. 같은 테이크를 고치는 중이면 화면에도 바로 보인다.
    pub fn apply_recipe(
        &mut self,
        work_id: &str,
        version_id: &str,
        recipe: &atelier_core::embedded::Recipe,
    ) {
        let (profiles, catalog) = (self.profiles.clone(), self.catalog.clone());
        let (models, loras) = (self.lists.models.clone(), self.lora_names());
        // 목록을 아직 읽지 못했으면 적힌 이름을 그대로 쓴다
        let known = |name: &str, list: &[String]| {
            if list.is_empty() {
                Some(name.to_owned())
            } else {
                catalog.resolve(name, list).cloned()
            }
        };
        let changed = self.change_work(work_id, |lib, work| {
            let Some(version) = work.versions.iter_mut().find(|v| v.id == version_id) else {
                return Ok(());
            };
            atelier_core::embedded::apply(
                version,
                recipe,
                &profiles,
                &|profile, name| {
                    known(name, models.get(&profile.id).map_or(&[][..], Vec::as_slice))
                },
                &|name| known(name, &loras),
            );
            lib.save(work)
        });
        if let Err(error) = changed {
            self.problem(error.to_string());
            return;
        }
        if let Some(editor) = self
            .editor
            .as_mut()
            .filter(|e| e.work.id == work_id && e.version_id == version_id)
        {
            editor.draft = editor.stored().clone();
            editor.applied_style = None;
            editor.sync_texts();
        }
        self.say(&t!("app.recipe.applied"));
        self.offer_missing_loras(recipe);
    }

    /// 예시 그림의 생성 정보로 새 작품을 만들어 편집 탭에서 연다
    fn send_example(
        &mut self,
        ctx: &egui::Context,
        recipe: &atelier_core::embedded::Recipe,
        name: &str,
    ) {
        let profile = self.new_work_profile();
        let id = match self.create_work(name, "", &profile, None) {
            Ok(id) => id,
            Err(error) => {
                self.problem(error.to_string());
                return;
            }
        };
        let version = self
            .library
            .load(&id)
            .ok()
            .and_then(|work| work.versions.first().map(|v| v.id.clone()));
        if let Some(version) = version {
            self.apply_recipe(&id, &version, recipe);
        }
        self.request_leave(ctx, Leave::Work(id));
    }

    fn new_work_profile(&self) -> String {
        self.config
            .new_work_profile(|id| self.profiles.iter().any(|p| p.id == id))
    }

    /// 편집 중인 생성 프리셋을 기억한다. 다음 새 작품이 이것으로 시작한다.
    pub fn remember_profile(&mut self, id: &str) {
        if id.is_empty() || self.config.last_profile == id {
            return;
        }
        self.config.last_profile = id.to_owned();
        if let Some(options) = self.options.as_mut() {
            options.config.last_profile = id.to_owned();
        }
        if let Err(error) = self.config.save(&self.library.root) {
            self.problem(error.to_string());
        }
    }

    fn create_work(
        &mut self,
        name: &str,
        text: &str,
        profile_id: &str,
        style: Option<&Style>,
    ) -> atelier_core::Result<String> {
        let Some(profile) = self.profiles.iter().find(|p| p.id == profile_id).cloned() else {
            return atelier_core::fail("error.gui.pick_preset");
        };
        let mut settings = profile.new_work_settings(&self.config)?;
        // 기본 모델이 없는 설치에서는 받아 둔 공식 모델로 시작한다
        let available = self
            .lists
            .models
            .get(&profile.id)
            .map_or(&[][..], Vec::as_slice);
        if let Some(model) = profile.replacement_model(&settings.model, available, &self.catalog) {
            settings.model = model;
        }
        let id = {
            let _guard = self.lock.hold();
            self.library.create(name).and_then(|mut work| {
                let version = &mut work.versions[0];
                version.target = profile.family.to_lowercase();
                version.settings = Some(settings);
                match style {
                    // 주제는 주제 블록에, 나머지는 프리셋의 블록에
                    Some(style) => {
                        version.blocks.subject.edited = Some(text.trim().to_owned());
                        style.apply(&mut version.blocks);
                    }
                    None if text.trim().is_empty() => {}
                    None => version.positive_override = Some(text.trim().to_owned()),
                }
                self.library.save(&mut work)?;
                Ok(work.id)
            })
        }?;
        self.reload_list();
        Ok(id)
    }

    fn place(&self) -> jobs::Place {
        (self.screen.clone(), self.editor_work_id())
    }

    /// 파일을 확인해 확인 창을 띄운다. 앞의 확인이 끝나기 전에 다시 누른 것은 넘긴다.
    fn ask(
        &mut self,
        prepare: impl FnOnce(&Library, &Path) -> atelier_core::Result<Modal> + Send + 'static,
    ) {
        if self
            .asking
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
        {
            return;
        }
        let (library, output) = (
            Library::new(&self.library.root),
            self.config.output_root.clone(),
        );
        self.asking = Some(jobs::prepare_ask(
            self.place(),
            self.report.clone(),
            move || prepare(&library, &output),
        ));
    }

    fn ask_delete_works(&mut self, ids: Vec<String>) {
        let known: HashMap<String, String> = self
            .shelf
            .works
            .iter()
            .filter(|w| ids.contains(&w.id))
            .map(|w| (w.id.clone(), w.name.clone()))
            .collect();
        self.ask(move |library, output| {
            let plan = delete::plan_works(library, &ids, output)?;
            let names = |ids: &[String]| -> Vec<String> {
                ids.iter()
                    .map(|id| known.get(id).unwrap_or(id).clone())
                    .collect()
            };
            Ok(Modal::DeleteWorks {
                names: names(&plan.works),
                blocked: names(&plan.blocked),
                ids: plan.works,
                images: plan.files.trash.len(),
                kept: plan.files.keep.len(),
            })
        });
    }

    fn ask_delete_version(&mut self, version: String) {
        // 이름·메모 칸의 글을 먼저 반영한다. 지우는 버전이면 함께 없어진다
        self.commit_texts();
        let Some(id) = self.editor_work_id() else {
            return;
        };
        self.ask(move |library, output| {
            let plan = delete::plan_version(library, &library.load(&id)?, &version, output)?;
            Ok(Modal::DeleteVersion {
                version,
                images: plan.trash.len(),
                kept: plan.keep.len(),
            })
        });
    }

    fn report_delete(&mut self, report: &delete::Report) {
        if report.kept > 0 {
            self.problem(t!("delete.kept", count = report.kept));
        }
        for (name, error) in &report.failed {
            self.problem(t!("delete.failed", name = name, error = error));
        }
    }

    fn delete_works(&mut self, ids: Vec<String>) {
        let (library, output) = (
            Library::new(&self.library.root),
            self.config.output_root.clone(),
        );
        self.asking = Some(jobs::delete(
            self.lock.clone(),
            self.report.clone(),
            None,
            move || delete::delete_works(&library, &ids, &output),
        ));
    }

    fn works_deleted(&mut self, outcome: Result<delete::Report, String>) {
        match outcome {
            Ok(report) => {
                self.selection = None;
                self.say(&t!(
                    "delete.done",
                    works = report.works,
                    images = report.trashed
                ));
                self.report_delete(&report);
            }
            Err(error) => self.problem(error),
        }
        self.reload_list();
        if self
            .editor
            .as_ref()
            .is_some_and(|e| !self.shelf.works.iter().any(|w| w.id == e.work.id))
        {
            self.editor = None;
            self.screen = Screen::Gallery;
        }
        self.images.clear();
    }

    fn delete_version(&mut self, version: String) {
        let Some(id) = self.editor_work_id() else {
            return;
        };
        // 뷰어에서 보던 그림이 이 테이크의 것이면 먼저 옆으로 옮긴다
        let going: Vec<String> = self
            .editor
            .as_ref()
            .and_then(|e| e.work.version(&version))
            .map(|v| v.results.iter().map(|r| r.id.clone()).collect())
            .unwrap_or_default();
        if self
            .viewed_result()
            .is_some_and(|seen| going.contains(&seen))
        {
            let going: Vec<&str> = going.iter().map(String::as_str).collect();
            let next = self.neighbor_of(&going);
            self.leave_picture(next);
        }
        let (library, output) = (
            Library::new(&self.library.root),
            self.config.output_root.clone(),
        );
        self.asking = Some(jobs::delete(
            self.lock.clone(),
            self.report.clone(),
            Some((id.clone(), version.clone())),
            move || delete::delete_version(&library, &mut library.load(&id)?, &version, &output),
        ));
    }

    fn version_deleted(
        &mut self,
        id: &str,
        version: &str,
        outcome: Result<delete::Report, String>,
    ) {
        match outcome {
            Ok(report) => {
                self.say(&t!(
                    "app.version.deleted",
                    version = atelier_core::history::number_of(version).unwrap_or_default(),
                    images = report.trashed
                ));
                self.report_delete(&report);
            }
            Err(error) => self.problem(error),
        }
        self.images.clear();
        self.reload_list();
        let Some(editor) = self.editor.as_ref().filter(|e| e.work.id == id) else {
            return;
        };
        let (selected, draft) = (
            editor.version_id.clone(),
            editor.dirty().then(|| editor.draft.clone()),
        );
        let Some(work) = self.shelf.works.iter().find(|w| w.id == id).cloned() else {
            return;
        };
        // 지운 버전을 보고 있었다면 편집하던 내용을 버리고 새로 연다. 다른 버전의 편집 내용은 지킨다
        if work.version(&selected).is_none() {
            self.editor = Some(EditorState::new(work, None));
        } else {
            let mut state = EditorState::new(work, Some(selected));
            if let Some(edited) = draft {
                copy_content(&edited, &mut state.draft);
            }
            self.editor = Some(state);
        }
    }

    fn ask_remove_result(&mut self, result: String) {
        let Some(id) = self.editor_work_id() else {
            return;
        };
        self.ask(move |library, output| {
            let work = library.load(&id)?;
            // 하나뿐인 그림을 빼면 빈 테이크가 남으므로 테이크째 지운다
            if let Some(version) = delete::emptied_version(library, &work, &result) {
                let plan = delete::plan_version(library, &work, &version, output)?;
                return Ok(Modal::DeleteVersion {
                    version,
                    images: plan.trash.len(),
                    kept: plan.keep.len(),
                });
            }
            let plan = delete::plan_result(library, &work, &result, output)?;
            Ok(Modal::RemoveResult {
                result,
                trashes: !plan.trash.is_empty(),
                stays: !plan.keep.is_empty(),
            })
        });
    }

    fn remove_result(&mut self, result: String) {
        let Some(id) = self.editor_work_id() else {
            return;
        };
        // 뷰어에서 보던 이미지를 지우면 옆 이미지로 옮긴다
        let viewed = self.viewed_result().as_deref() == Some(result.as_str());
        let neighbor = self.neighbor_of(&[result.as_str()]);
        // 기록이 지워지면 파일 위치를 알 수 없으므로 먼저 잊는다
        self.forget_images(&id, &result);
        let output = self.config.output_root.clone();
        let mut plan = delete::Plan::default();
        let outcome = self.change_work(&id, |lib, w| {
            plan = delete::remove_result(lib, w, &result, &output)?;
            Ok(())
        });
        match outcome {
            Ok(()) if !plan.trash.is_empty() => self.say(&t!("app.image.trashed")),
            Ok(()) if !plan.keep.is_empty() => self.say(&t!("app.image.removed_kept")),
            Ok(()) => self.say(&t!("app.image.removed")),
            Err(error) => self.problem(error.to_string()),
        }
        let gone = self
            .editor
            .as_ref()
            .is_none_or(|e| e.all_results().iter().all(|(_, r)| r.id != result));
        if viewed && gone {
            self.leave_picture(neighbor);
        }
    }

    /// 뷰어에서 보던 그림을 편집 화면도 고른다. 새 창 뷰어는 넘기는 대로, 창 안 보기는 닫을 때 맞춘다
    /// (창 안에서는 다른 테이크 그림의 설정을 지금 테이크로 가져올 수 있어야 한다).
    /// 저장하지 않은 편집이 있으면 다른 테이크로는 옮기지 않는다.
    /// 맞춘 뒤에는 `cursor`를 비워, 편집 화면에서 고른 것을 뷰어가 다시 끌어가지 않게 한다
    fn follow_viewer(&mut self, ctx: &egui::Context) {
        let open = self.viewer.is_open();
        if open && self.config.image_view == ImageView::InWindow {
            return;
        }
        if !open {
            let refused = self.viewer.refused.take();
            if refused.is_some() && refused == self.viewer.cursor {
                self.viewer.cursor = None;
            }
        }
        let Some(id) = self.viewer.cursor.clone() else {
            return;
        };
        if self.viewer.refused.as_ref() == Some(&id) {
            return;
        }
        let found = self.editor.as_ref().and_then(|e| {
            let take = e
                .all_results()
                .into_iter()
                .find(|(_, r)| r.id == id)
                .map(|(take, _)| take.to_owned())?;
            let elsewhere = take != e.version_id;
            Some((take, elsewhere, elsewhere && e.dirty()))
        });
        match found {
            Some((_, _, true)) if open => {
                self.viewer.refused = Some(id);
                return;
            }
            Some((take, true, false)) => {
                self.commit_texts();
                if let Some(editor) = self.editor.as_mut() {
                    editor.show_take(&take, Some(id));
                }
                ctx.request_repaint();
            }
            Some((_, false, _)) => {
                self.commit_texts();
                if let Some(editor) = self.editor.as_mut() {
                    editor.result_id = Some(id);
                    editor.result_memo =
                        editor.result().map(|r| r.memo.clone()).unwrap_or_default();
                }
                ctx.request_repaint();
            }
            _ => {}
        }
        (self.viewer.cursor, self.viewer.refused) = (None, None);
    }

    /// 뷰어에 떠 있는 결과
    fn viewed_result(&self) -> Option<String> {
        let editor = self.editor.as_ref().filter(|_| self.viewer.is_open())?;
        self.viewer
            .cursor
            .clone()
            .or_else(|| editor.result_id.clone())
    }

    /// `gone`을 지운 뒤 보일 그림: 바로 뒤, 없으면 바로 앞
    fn neighbor_of(&self, gone: &[&str]) -> Option<String> {
        let all = self.editor.as_ref()?.all_results();
        let first = all
            .iter()
            .position(|(_, r)| gone.contains(&r.id.as_str()))?;
        all[first..]
            .iter()
            .chain(all[..first].iter().rev())
            .find(|(_, r)| !gone.contains(&r.id.as_str()))
            .map(|(_, r)| r.id.clone())
    }

    fn leave_picture(&mut self, next: Option<String>) {
        self.viewer.forget_picture();
        match next {
            Some(next) => self.viewer.cursor = Some(next),
            None => {
                self.close_inside();
                self.close_viewer();
            }
        }
    }

    /// 흐르는 바탕이 색을 빌릴 그림: 편집에서 보는 그림. 다른 탭은 마지막 것을 그대로 두고,
    /// 아직 없으면 목록 첫 작품의 대표 그림을 쓴다
    fn follow_fluid_source(&mut self, ctx: &egui::Context) {
        if self.screen == Screen::Editor {
            crate::fluid::set_source(ctx, self.backdrop_picture().as_deref());
        } else if !crate::fluid::has_source() {
            let cover = self.shelf.works.iter().find_map(|work| {
                let name = work.cover()?.thumbnail.clone()?;
                Some(self.library.thumb_dir(&work.id).ok()?.join(name))
            });
            crate::fluid::set_source(ctx, cover.as_deref());
        }
    }

    fn apply_look(&mut self, ctx: &egui::Context) {
        // 옵션 화면에서는 저장하기 전에도 바로 보여 준다
        let config = match (&self.screen, &self.options) {
            (Screen::Options, Some(options)) => &options.config,
            _ => &self.config,
        };
        crate::fonts::sync(ctx, &config.language, config.ui_font());
        if self.shown_language != config.language {
            self.shown_language = config.language.clone();
            self.problems.extend(atelier_core::i18n::load(
                &self.library.root,
                &config.language,
            ));
        }
        // 파일은 고른 id가 바뀌거나 편집기가 지웠을 때만 다시 읽는다
        if self
            .look_colors
            .as_ref()
            .is_none_or(|(id, _)| *id != config.color_theme)
        {
            let found = crate::theme::chosen(&self.library.root, &config.color_theme);
            self.look_colors = Some((config.color_theme.clone(), found));
        }
        let look = crate::theme::Look::new(
            config,
            self.look_colors.as_ref().and_then(|(_, c)| c.clone()),
        );
        if self.applied_look.as_ref() != Some(&look) {
            look.apply(ctx);
            self.applied_look = Some(look);
        }
        crate::theme::follow_wheel(ctx);
    }

    /// 모아 둔 알림·경고·오류를 기록에 옮기고, 화면 아래 왼쪽에 진행 알약을 띄운다. 자리는 차지하지 않는다.
    fn status_bar(&mut self, ui: &mut egui::Ui) {
        // 모아 둔 오류와 항목 경고를 기록에 옮긴다
        for text in std::mem::take(&mut self.problems) {
            self.notices
                .post(&text, crate::status::Kind::Error, true, self.clock);
        }
        for (text, fresh) in crate::status::take(ui.ctx()) {
            let record = fresh && !self.notices.recently(&text);
            self.notices
                .post(&text, crate::status::Kind::Warn, record, self.clock);
        }
        let screen = ui.ctx().content_rect();
        let row = egui::Rect::from_min_size(
            egui::pos2(
                screen.left() + crate::look::FLOAT_BOTTOM,
                screen.bottom() - crate::look::FLOAT_BOTTOM - 30.0,
            ),
            egui::vec2(0.0, 30.0),
        );
        let lift = self.progress_pill(ui, row);
        self.work_pills(ui, row, lift);
    }

    /// 모델 탭의 오래 걸리는 일(정보 일괄 받기, 업데이트 확인, 중복 찾기)은 진행 알약 위에 하나씩 쌓인다.
    /// 아래 알약이 올라오고 내려가는 만큼 함께 밀리므로 자리가 툭 바뀌지 않는다. 멈추기는 「⋯」의 「중단」
    fn work_pills(&self, ui: &egui::Ui, row: egui::Rect, mut lift: f32) {
        let bulk = self.models.bulk.as_ref().map(|b| {
            let (done, total) = b.progress();
            (
                t!("models.bulk.progress", done = done, total = total),
                done as f32 / total.max(1) as f32,
            )
        });
        let check = self.models.checking.as_ref().map(|c| {
            (
                t!("models.update.checking", done = c.done, total = c.total),
                c.done as f32 / c.total.max(1) as f32,
            )
        });
        let dups = self.models.finding.then(|| t!("models.duplicates.finding"));
        let pills = [
            (
                "bulk",
                bulk.as_ref().map(|b| b.0.clone()),
                bulk.map(|b| b.1),
            ),
            (
                "check",
                check.as_ref().map(|c| c.0.clone()),
                check.map(|c| c.1),
            ),
            ("dups", dups, None),
        ];
        for (name, text, part) in pills {
            let key = egui::Id::unique(("work_pill", name));
            let Some(pill) =
                self.rising_bubble(ui, key, text, row.left(), row.center().y - lift, part)
            else {
                continue;
            };
            lift += pill.rise * PILL_STEP;
        }
    }

    /// 진행 알약은 자리를 차지하지 않고 화면 아래에서 올라온다. 자리를 차지하면 위의 판들이 밀려 올라간다.
    /// 돌려주는 것은 이 알약이 차지한 높이(위에 쌓이는 알약이 그만큼 올라간다)
    fn progress_pill(&mut self, ui: &mut egui::Ui, row: egui::Rect) -> f32 {
        let key = egui::Id::unique("progress_pill");
        // 바닥의 가는 진행선: 받는 것 전체의 진행
        let (done, total) = self
            .downloads
            .values()
            .fold((0u64, 0u64), |(d, t), a| (d + a.done, t + a.total));
        let part = (total > 0).then(|| done as f32 / total as f32);
        let Some(pill) = self.rising_bubble(
            ui,
            key,
            self.progress_text(),
            row.left(),
            row.center().y,
            part,
        ) else {
            return 0.0;
        };
        // 받기 목록이 있으면 알약을 눌러 펼치고 접는다
        let open_id = key.with("open");
        let has_rows = !self.queue_rows().is_empty();
        let mut open = has_rows && ui.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
        if has_rows && pill.settled {
            let hit = ui.interact(pill.bubble, key.with("hit"), egui::Sense::click());
            if hit.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if hit.clicked() {
                open = !open;
            }
        }
        ui.data_mut(|d| d.insert_temp(open_id, open));
        self.queue_card(ui.ctx(), pill.bubble, open);
        pill.rise * PILL_STEP
    }

    /// 진행 알약 하나. `now`가 있으면 올라와 펼쳐지고, 없어지면 마지막 글을 둔 채 접히며 내려간다.
    /// `part`는 바닥의 가는 진행선(0~1). 완전히 사라졌으면 `None`
    fn rising_bubble(
        &self,
        ui: &egui::Ui,
        key: egui::Id,
        now: Option<String>,
        left: f32,
        center_y: f32,
        part: Option<f32>,
    ) -> Option<Bubble> {
        const HEIGHT: f32 = PILL_HEIGHT;
        // 다른 메시지 토스트(`status::toast`)와 같은 움직임: 알약이 아래에서 올라온 뒤 좌우로 펼쳐지고,
        // 사라질 때는 시간을 거꾸로 돌려 먼저 접히고 내려간다
        let (rise_time, spread_time) = (
            crate::status::TOAST_RISE as f32,
            crate::status::TOAST_SPREAD as f32,
        );
        let total = rise_time * 0.7 + spread_time;
        let step = ui.input(|i| i.stable_dt).min(0.05);
        let age = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0);
        let age = if now.is_some() {
            (age + step).min(total)
        } else {
            (age - step).max(0.0)
        };
        ui.data_mut(|d| d.insert_temp(key, age));
        if let Some(text) = &now {
            ui.data_mut(|d| d.insert_temp(key.with("text"), text.clone()));
        }
        if let Some(part) = part {
            ui.data_mut(|d| d.insert_temp(key.with("part"), part));
        }
        if age <= 0.0 && now.is_none() {
            return None;
        }
        if age > 0.0 && age < total || now.is_none() {
            ui.ctx().request_repaint();
        }
        let ease = |v: f32| egui::emath::easing::cubic_out(v.clamp(0.0, 1.0));
        let rise = ease(age / rise_time);
        let spread = ease((age - rise_time * 0.7) / spread_time);
        // 내려가는 동안에는 마지막 글과 진행선을 둔다
        let text: String = ui
            .data(|d| d.get_temp(key.with("text")))
            .unwrap_or_default();
        let part: Option<f32> = if now.is_some() {
            part
        } else {
            ui.data(|d| d.get_temp(key.with("part")))
        };
        let font = egui::TextStyle::Body.resolve(ui.style());
        // 「12/340」처럼 바뀌는 수가 있어도 알약 너비가 흔들리지 않게, 가장 넓어질 꼴로 잰 너비를 쓴다
        let steady = crate::widgets::widest_count(ui, &font, &text);
        let galley = ui
            .painter()
            .layout_no_wrap(text, font, ui.visuals().text_color());
        let wanted = galley.size().x.max(steady) + 44.0;
        // 숨어 있다 나올 때는 처음부터 제 너비다
        let width = crate::anim::tween(
            ui.ctx(),
            key.with("width"),
            wanted,
            if age < total {
                0.001
            } else {
                crate::anim::FAST
            },
        );
        let rest = egui::Rect::from_min_size(
            egui::pos2(left, center_y - HEIGHT / 2.0),
            egui::vec2(width, HEIGHT),
        );
        // 지름 28의 동그라미가 아래에서 올라오고(`rise`), 자리에 닿으면서 제 몸을 좌우로 편다(`spread`)
        let drop = (1.0 - rise) * (HEIGHT + 12.0);
        let size = egui::vec2(egui::lerp(HEIGHT..=width, spread), HEIGHT);
        let bubble = egui::Rect::from_center_size(rest.center() + egui::vec2(0.0, drop), size);
        // 다른 어느 층에도 가리지 않도록 맨 위 층에 그린다
        let layer = egui::LayerId::new(egui::Order::Debug, key.with("layer"));
        let painter = ui
            .ctx()
            .layer_painter(layer)
            .with_clip_rect(ui.ctx().content_rect());
        let radius = crate::look::pill_radius(size.y.max(1.0));
        painter.add(
            egui::epaint::Shadow {
                offset: [0, 4],
                blur: 16,
                spread: 0,
                color: egui::Color32::from_black_alpha(60),
            }
            .as_shape(bubble, radius),
        );
        painter.rect_filled(bubble, radius, crate::look::palette(ui).card);
        // 글과 돌아가는 표시는 몸이 다 펴진 뒤에 나타난다
        let mut inner = painter.with_clip_rect(bubble);
        inner.multiply_opacity(ease((spread - 0.5) * 2.0));
        let center = egui::pos2(bubble.left() + 18.0, bubble.center().y);
        let turn = ui.input(|i| i.time) as f32 * 5.0;
        let points = (0..=20)
            .map(|i| center + egui::Vec2::angled(turn + i as f32 / 20.0 * 4.4) * 6.0)
            .collect();
        inner.add(egui::Shape::line(
            points,
            egui::Stroke::new(2.0, crate::theme::accent()),
        ));
        inner.galley(
            egui::pos2(
                bubble.left() + 32.0,
                bubble.center().y - galley.size().y / 2.0,
            ),
            galley,
            ui.visuals().text_color(),
        );
        if let Some(part) = part {
            let span = bubble.width() - radius * 2.0;
            let line = egui::Rect::from_min_size(
                egui::pos2(bubble.left() + radius, bubble.bottom() - 4.0),
                egui::vec2((span * part.clamp(0.0, 1.0)).max(0.0), 3.0),
            );
            inner.rect_filled(line, 1.5, crate::theme::accent());
        }
        crate::anim::keep_alive(ui.ctx());
        Some(Bubble {
            bubble,
            rise,
            settled: age >= total,
        })
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        // 위쪽 줄: 왼쪽에 작품 제목, 가운데 떠 있는 탭, 오른쪽에 ComfyUI·Ollama. 알림과 진행 표시는 아래 상태창에 있다
        crate::chrome::drag_area(ui);
        const HEIGHT: f32 = 42.0;
        // 위 줄과 그 아래 도구줄 사이
        const BAR_GAP: f32 = 8.0;
        let (full, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), HEIGHT),
            egui::Sense::hover(),
        );
        let part = |ui: &mut egui::Ui, rect: egui::Rect, layout: egui::Layout, id: &str| {
            ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(rect)
                    .layout(layout)
                    .id_salt(id),
            )
        };

        // 탭 캡슐: 지난번에 잰 너비로 가운데에 놓는다
        let key = egui::Id::unique("tabs_width");
        let width: f32 = ui.data(|d| d.get_temp(key)).unwrap_or(360.0);
        // 창 너비에 상관없이 정중앙에 둔다
        let tabs = egui::Rect::from_center_size(full.center(), egui::vec2(width, HEIGHT));
        // 캡슐의 그림자가 위쪽 줄의 경계에서 잘리지 않게 창 전체에 그린다
        let mut open = ui.painter().clone();
        open.set_clip_rect(ui.ctx().content_rect());
        crate::look::glass(&open, tabs, ui.visuals().dark_mode);
        let wide = egui::Rect::from_min_size(
            tabs.min + egui::vec2(5.0, 0.0),
            egui::vec2(full.width(), HEIGHT),
        );
        let mut child = part(
            ui,
            wide,
            egui::Layout::left_to_right(egui::Align::Center),
            "top_tabs",
        );
        let used = child
            .scope(|ui| {
                let style = ui.style_mut();
                if let Some(font) = style.text_styles.get_mut(&egui::TextStyle::Button) {
                    font.size += 1.0;
                }
                style.spacing.button_padding.x = if full.width() < 1080.0 { 12.0 } else { 20.0 };
                style.spacing.item_spacing.x = 2.0;
                style.spacing.interact_size.y = HEIGHT - 8.0;
                ui.horizontal(|ui| self.top_bar_tabs(ui));
            })
            .response
            .rect
            .width()
            + 10.0;
        if (used - width).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(key, used));
            ui.ctx().request_repaint();
        }

        let right = egui::Rect::from_min_max(egui::pos2(tabs.right() + 8.0, full.top()), full.max);
        let mut child = part(
            ui,
            right,
            egui::Layout::right_to_left(egui::Align::Center),
            "top_right",
        );
        let covered = self.viewer.covered;
        let under = |area: egui::Rect| covered.is_some_and(|c| c.intersects(area));
        let mark = crate::look::mark(&child);
        crate::chrome::buttons(&mut child);
        let area = child.min_rect();
        crate::look::readable_over(
            &child,
            &self.images,
            self.viewer.behind.as_deref(),
            mark,
            area,
            under(area),
            "top_buttons",
        );
        child.add_space(2.0);
        let behind = child.painter().add(egui::Shape::Noop);
        let status = child
            .scope(|ui| {
                ui.spacing_mut().interact_size.y = 30.0;
                // 탭 캡슐과 창 단추 사이에 이름까지 들어가면 펼친다. 목록 단추와 여백 몫을 함께 센다
                let full = crate::status::pill_width(ui, "ComfyUI")
                    + crate::status::pill_width(
                        ui,
                        crate::engine_ui::engine_name(self.config.analysis_backend),
                    )
                    + 30.0
                    + 12.0
                    + 3.0 * ui.spacing().item_spacing.x;
                crate::status::set_compact(ui.ctx(), ui.available_width() < full);
                ui.add_space(6.0);
                self.engine_pill(ui);
                self.comfy_pill(ui);
                self.notices.button(ui);
                ui.add_space(6.0);
            })
            .response
            .rect;
        let status = egui::Rect::from_x_y_ranges(status.x_range(), full.y_range().shrink(2.0));
        // 창을 덮는 상세창 뒤에서도 알약 좌우의 빈 곳으로 창을 옮길 수 있다. 창 단추 자리는 알약에 든다
        let buttons = egui::Rect::from_min_max(egui::pos2(status.right(), full.top()), full.max);
        crate::chrome::remember_top_bar(ui.ctx(), full, vec![tabs, status, buttons]);
        let mut open = child.painter().clone();
        open.set_clip_rect(child.ctx().content_rect());
        open.set(
            behind,
            crate::look::glass_shape(status, child.visuals().dark_mode),
        );

        // 왼쪽 자리(편집의 작품 이름)는 그 화면으로 올 때
        // 아래에서 떠오르며 짙어지고, 떠날 때 내려가며 옅어진다. 떠나는 동안에는 누를 수 없다
        let editing = self.screen == Screen::Editor;
        let rising = |ui: &mut egui::Ui, here: bool, inset: f32, salt: &str| {
            let rise = crate::anim::flag(
                ui.ctx(),
                egui::Id::unique(("top_left_rise", salt)),
                here,
                crate::anim::MOVE,
            );
            if rise <= 0.001 {
                return None;
            }
            let left = egui::Rect::from_min_max(
                full.min + egui::vec2(inset, 0.0),
                egui::pos2(tabs.left() - 8.0, full.bottom()),
            );
            // 아래 도구줄의 윗선에서 올라온다
            let line = full.bottom() + BAR_GAP;
            let lowered = left.translate(egui::vec2(0.0, (1.0 - rise) * (HEIGHT + BAR_GAP)));
            let mut child = part(
                ui,
                lowered,
                egui::Layout::left_to_right(egui::Align::Center),
                salt,
            );
            // 캡슐의 그림자가 위쪽 줄의 경계에서 잘리지 않게 창 전체를 쓴다
            let mut seen = ui.ctx().content_rect();
            if rise < 0.999 {
                // 도구줄 윗선 아래로 내려간 부분은 보이지 않는다
                seen.max.y = line;
                child.multiply_opacity(rise);
            }
            child.set_clip_rect(seen);
            if !here {
                // 누르지만 못하게 한다. 비활성의 흐림까지 얹으면 떠나는 첫 순간에 컷처럼 옅어진다
                child.visuals_mut().disabled_alpha = 1.0;
                child.disable();
            }
            Some((child, left))
        };
        if let Some((mut child, left)) = rising(ui, editing, 15.0, "top_title") {
            let mark = crate::look::mark(&child);
            // 닫은 작품의 제목도 내려가는 동안은 그린다. 거기서 나온 동작은 버린다
            let closed = self.editor.is_none();
            let before = self.actions.len();
            if closed {
                self.editor = self.leaving_editor.take();
            }
            self.work_title(&mut child, left.width());
            if closed {
                self.leaving_editor = self.editor.take();
                self.actions.truncate(before);
            }
            let area = child.min_rect();
            crate::look::readable_over(
                &child,
                &self.images,
                self.viewer.behind.as_deref(),
                mark,
                area,
                under(area),
                "top_title",
            );
        }
    }

    fn progress_text(&self) -> Option<String> {
        let mut parts = Vec::new();
        if let Some(stage) = &self.analyzing {
            parts.push(t!("tab.analyzing", stage = stage));
        }
        if !self.batches.is_empty() {
            parts.push(t!("tab.generating"));
        }
        parts.extend(self.model_progress());
        // 파일별 진행과 취소는 모델 탭의 받기 칸에 있고, 여기에는 요약만 둔다
        // SHA256을 확인하는 중인 것은 받는 중과 따로 센다(진행 숫자의 뜻이 다르다)
        for (verifying, key) in [(false, "tab.downloading"), (true, "tab.verifying")] {
            let group: Vec<_> = self
                .downloads
                .values()
                .filter(|a| {
                    (a.phase() == Some(atelier_core::download::Phase::Verifying)) == verifying
                })
                .collect();
            if group.is_empty() {
                continue;
            }
            let (done, total) = group
                .iter()
                .fold((0u64, 0u64), |(d, t), a| (d + a.done, t + a.total));
            parts.push(t!(
                key,
                count = group.len(),
                percent = done.saturating_mul(100) / total.max(1)
            ));
        }
        (!parts.is_empty()).then(|| parts.join(" · "))
    }

    /// Ctrl+←/→로 보이는 상단 탭 사이를 옮긴다. 글 칸에서는 낱말 이동이라 건드리지 않는다.
    fn tab_keys(&mut self, ctx: &egui::Context) {
        if self.modal.is_some() || ctx.text_edit_focused() || egui::Popup::is_any_open(ctx) {
            return;
        }
        let step = ctx.input_mut(|i| {
            i.count_and_consume_key(egui::Modifiers::COMMAND, egui::Key::ArrowRight) as isize
                - i.count_and_consume_key(egui::Modifiers::COMMAND, egui::Key::ArrowLeft) as isize
        });
        if step == 0 {
            return;
        }
        let compare = !self.basket.is_empty() || self.screen == Screen::Compare;
        let shown: Vec<Screen> = [
            (Screen::Gallery, true),
            (
                Screen::Editor,
                self.editor.is_some() || !self.shelf.works.is_empty(),
            ),
            (Screen::Compare, compare),
            (Screen::Models, true),
            (Screen::Options, true),
        ]
        .into_iter()
        .filter_map(|(s, on)| on.then_some(s))
        .collect();
        let at = shown.iter().position(|s| *s == self.screen).unwrap_or(0);
        let next = shown[crate::widgets::moved(at, step, shown.len())].clone();
        if next == self.screen {
            return;
        }
        match next {
            Screen::Gallery => self.actions.push(Action::Go(Leave::Gallery)),
            Screen::Editor => self.go_editor(),
            Screen::Compare => self.actions.push(Action::Go(Leave::Compare)),
            Screen::Models => self.actions.push(Action::Go(Leave::ModelLibrary)),
            Screen::Options => self.actions.push(Action::Go(Leave::Options)),
        }
    }

    /// 마지막으로 연 작품을 적어 둔다. 갤러리에 다녀오거나 다시 켜도 편집에는 그 작품이 나온다
    fn remember_work(&mut self) {
        let Some(editor) = &self.editor else { return };
        if self.last_work != editor.work.id {
            self.last_work.clone_from(&editor.work.id);
            // 못 적어도 이번 실행에서는 기억한다
            let _ = std::fs::write(last_work_path(&self.library.root), &self.last_work);
        }
    }

    /// 편집 화면으로 간다. 열린 작품이 없으면 마지막으로 연 작품을, 그것이 지워졌으면 마지막으로 고친 작품을 연다
    pub(crate) fn go_editor(&mut self) {
        if self.editor.is_some() {
            self.screen = Screen::Editor;
            self.viewer.from_gallery = false;
            self.close_inside();
        } else if let Some(id) = self.resumed_work() {
            self.actions.push(Action::OpenWork(id));
        }
    }

    /// 「편집」 탭이 다시 여는 작품: 마지막으로 열었던 것, 없으면 가장 최근에 고친 것
    fn resumed_work(&self) -> Option<String> {
        let works = &self.shelf.works;
        works
            .iter()
            .find(|w| w.id == self.last_work)
            .or_else(|| works.iter().max_by(|a, b| a.updated_at.cmp(&b.updated_at)))
            .map(|w| w.id.clone())
    }

    /// 모델 탭의 「작품에 적용」이 갤러리를 거친 뒤에도 대상을 갖게, 편집기가 없으면 그 작품을 연다.
    /// 화면은 부른 쪽이 정한다
    fn keep_a_work_open(&mut self) {
        if self.editor.is_none()
            && let Some(id) = self.resumed_work()
        {
            self.open_work(&id);
            self.quietly_opened = self.editor.is_some();
        }
    }

    fn top_bar_tabs(&mut self, ui: &mut egui::Ui) {
        use crate::anim;
        // 고른 탭의 배경은 하나가 탭 사이를 미끄러진다
        let mut tabs = anim::Tabs::begin_capsule(ui, "main").weighted();
        if tabs.tab(ui, self.screen == Screen::Gallery, &t!("tab.gallery")) {
            self.actions.push(Action::Go(Leave::Gallery));
        }
        // 편집 탭은 늘 있다. 열린 작품이 없으면 마지막으로 연 작품을 연다
        let has = self.editor.is_some() || !self.shelf.works.is_empty();
        let clicked = ui
            .scope(|ui| {
                if !has {
                    ui.disable();
                }
                tabs.tab(ui, self.screen == Screen::Editor, &t!("tab.editor"))
            })
            .inner;
        if clicked {
            self.go_editor();
        }
        // 비교 탭은 담은 그림이 있을 때만 나타난다
        let shown = !self.basket.is_empty() || self.screen == Screen::Compare;
        let label = t!("tab.compare", count = self.basket.count());
        let (clicked, tab) = rising_tab(
            ui,
            &mut tabs,
            "compare_tab",
            shown,
            self.screen == Screen::Compare,
            &label,
        );
        if clicked {
            self.actions.push(Action::Go(Leave::Compare));
        }
        // 올려 두면 두 칸에 든 그림을 보인다
        if let Some(tab) = tab.filter(|_| !self.basket.is_empty() && self.screen != Screen::Compare)
        {
            // 탭 가운데 아래에, 위 알약에서 2만큼 띄운다
            let gap = (42.0 - tab.rect.height()) / 2.0 + 2.0;
            let mut tip = egui::Tooltip::for_enabled(&tab).gap(gap);
            tip.popup = tip.popup.align(egui::RectAlign::BOTTOM);
            tip.show(|ui| self.compare_peek(ui));
        }
        if tabs.tab(ui, self.screen == Screen::Models, &t!("tab.models")) {
            self.actions.push(Action::Go(Leave::ModelLibrary));
        }
        if tabs.tab(ui, self.screen == Screen::Options, &t!("tab.options")) {
            self.actions.push(Action::Go(Leave::Options));
        }
        tabs.finish(ui);
        self.tab_keys(ui.ctx());
    }
}

/// 나타날 때 뒤의 탭을 오른쪽으로 밀며 아래에서 올라오는 탭. (눌렀는지, 그린 탭의 반응)
fn rising_tab(
    ui: &mut egui::Ui,
    tabs: &mut crate::anim::Tabs,
    key: &str,
    shown: bool,
    active: bool,
    label: &str,
) -> (bool, Option<egui::Response>) {
    let rise = crate::anim::flag(ui.ctx(), ui.make_persistent_id(key), shown, 0.28);
    let height = ui.spacing().interact_size.y;
    let font = tabs.width_font(ui);
    let full = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, egui::Color32::WHITE)
        .size()
        .x
        + ui.spacing().button_padding.x * 2.0;
    // 고른 탭이면 올라오기 전부터 밑줄이 다 올라온 자리로 향한다
    let resting = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(full, height));
    if rise <= 0.001 {
        if active {
            tabs.aim(resting);
        }
        return (false, None);
    }
    // 칸 뒤의 간격도 함께 늘고 줄어야 오른쪽 탭이 끝에서 튀지 않는다
    let spacing = ui.spacing().item_spacing.x;
    ui.spacing_mut().item_spacing.x = spacing * rise;
    let (slot, _) = ui.allocate_exact_size(egui::vec2(full * rise, height), egui::Sense::hover());
    ui.spacing_mut().item_spacing.x = spacing;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(egui::Rect::from_min_size(
                slot.min + egui::vec2(0.0, (1.0 - rise) * height),
                egui::vec2(full, height),
            ))
            .id_salt(key),
    );
    // 올라오는 동안에만 칸 밖을 자른다. 다 올라온 뒤에도 자르면 누를 때 좌우로 넓어지는 알약이 잘린다
    if rise < 0.999 {
        child.set_clip_rect(slot.expand2(egui::vec2(0.0, 6.0)).intersect(ui.clip_rect()));
    }
    let clicked = tabs.tab(&mut child, active, label);
    if active {
        tabs.aim(egui::Rect::from_min_size(slot.min, resting.size()));
    }
    (clicked, tabs.last())
}

/// 옮길 수 있는 입력창의 제목. 확인·안내 창은 `None`이다.
fn window_spec(modal: &Modal) -> Option<dialog_window::Spec> {
    let spec = |key: &'static str, title: String, help: Option<String>| {
        Some(dialog_window::Spec {
            key,
            title,
            help,
            width: 460.0,
        })
    };
    match modal {
        Modal::Upscale { result, .. } => spec(
            "upscale",
            t!(
                "dialog.upscale.title",
                id = atelier_core::history::result_number(result)
            ),
            None,
        ),
        Modal::SaveStyle { .. } => spec(
            "style_save",
            t!("dialog.style_save.title"),
            Some(t!("dialog.style_save.note")),
        ),
        Modal::Styles => spec(
            "styles",
            t!("style.manager.title"),
            Some(t!("style.manager.help")),
        )
        .map(|s| dialog_window::Spec { width: 780.0, ..s }),
        Modal::ModelFiles(task) => match &**task {
            crate::model_folders::FileTask::Move { files, .. } => spec(
                "model_move",
                t!("models.move.title", count = files.len()),
                None,
            ),
            crate::model_folders::FileTask::Rename { .. } => {
                spec("model_rename", t!("models.rename.title"), None)
            }
            crate::model_folders::FileTask::Delete { .. }
            | crate::model_folders::FileTask::Tagger { .. } => None,
        },
        Modal::Duplicates(_) => spec("model_duplicates", t!("models.duplicates.title"), None)
            .map(|s| dialog_window::Spec { width: 560.0, ..s }),
        Modal::SaveRecipe(_) => spec("recipe_save", t!("recipes.save"), None),
        Modal::RecipeInfo { name, .. } => spec("recipe_info", name.clone(), None),
        Modal::RenameRecipe { .. } => spec("recipe_rename", t!("models.rename"), None),
        Modal::MissingLoras(_) => spec("missing_loras", t!("recipes.missing.title"), None),
        Modal::ComfySetup(_) => spec(
            "comfy_setup",
            t!("dialog.setup.title"),
            Some(t!("dialog.setup.help")),
        )
        .map(|s| dialog_window::Spec { width: 620.0, ..s }),
        _ => None,
    }
}

/// 왼쪽 아래 진행 알약의 높이
const PILL_HEIGHT: f32 = 28.0;
/// 진행 알약이 쌓일 때 한 칸의 높이(알약과 틈)
const PILL_STEP: f32 = PILL_HEIGHT + 6.0;

/// 그려진 진행 알약
struct Bubble {
    bubble: egui::Rect,
    /// 올라온 정도(0~1). 위에 쌓인 알약이 이만큼 함께 밀린다
    rise: f32,
    /// 다 펼쳐져 누를 수 있다
    settled: bool,
}

const SAVE_KEY: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::S);
const GENERATE_KEY: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Enter);
const NEW_KEY: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::N);
const OPTIONS_KEY: egui::KeyboardShortcut =
    egui::KeyboardShortcut::new(egui::Modifiers::COMMAND, egui::Key::Comma);

/// 단축키를 글 칸보다 먼저 가져간다. 누르고 있어 되풀이되는 입력은 세지 않는다.
fn pressed_once(ctx: &egui::Context, shortcut: egui::KeyboardShortcut) -> bool {
    ctx.input_mut(|input| {
        let first = input.events.iter().any(|event| {
            matches!(event,
            egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. }
                if *key == shortcut.logical_key && modifiers.matches_logically(shortcut.modifiers))
        });
        input.consume_shortcut(&shortcut) && first
    })
}

fn cancel_button() -> (String, bool) {
    (t!("common.cancel"), true)
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        // 화면 시험 대본이 넣는 입력도 아래 강조 처리를 거친다
        #[cfg(feature = "tour")]
        {
            let busy = self.analyzing.is_some() || !self.batches.is_empty();
            if let Some(tour) = self.tour.as_mut() {
                tour.drive(ctx, input, busy);
            }
        }
        crate::keys::one_point(ctx, input);
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let drawing = crate::applog::frame(ctx.requested_repaint_last_pass());
        crate::pace::tick(frame.info().cpu_usage);
        self.main_place.observe(ctx, &self.library.root);
        self.remember_work();
        self.poll_events(ctx);
        self.poll_update(ctx);
        self.poll_pick();
        if self.pick.is_some() {
            ctx.request_repaint_after(Duration::from_millis(200));
        }
        if self.hidden && self.window.is_visible() {
            self.hidden = false;
            if std::mem::take(&mut self.reopen_log) {
                self.open_log_window(ctx);
            }
            if std::mem::take(&mut self.reopen_viewer) {
                self.viewer.open(ctx, &self.library.root);
            }
        }
        if self
            .tray
            .as_ref()
            .is_some_and(|t| t.quit_requested.swap(false, Ordering::SeqCst))
        {
            self.want_quit(ctx);
        }
        if ctx.input(|i| i.viewport().close_requested()) {
            self.commit_texts();
            if !self.quitting {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                match self.config.close_action {
                    CloseAction::Tray if self.tray.is_some() => self.hide_to_tray(),
                    CloseAction::Minimize => {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true))
                    }
                    _ => self.want_quit(ctx),
                }
            }
        }
        // 일(이벤트 처리)에 쓴 시간도 따로 잰다. 다음 화면까지의 간격은 `ui`가 끝난 뒤부터 잰다
        drawing.finish(false);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // 같은 화면의 logic 뒤라 간격을 재지 않는다
        let drawing = crate::applog::frame(false);
        let ctx = ui.ctx().clone();
        self.apply_look(&ctx);
        crate::chrome::keep_least_size(&ctx);
        crate::chrome::resize_edges(&ctx);
        self.images.poll(&ctx);
        #[cfg(feature = "tour")]
        self.fake_generation(&ctx);
        // 창 안 전체 보기는 보는 그림을 앱 바탕으로 깔아, 위 줄과 아래 상태 줄까지 끊김 없이 이어진다
        if self.screen == Screen::Editor {
            self.quietly_opened = false;
        }
        let viewing = self.viewer_inside_target();
        let p = self.viewer_inside_progress(&ctx, viewing.is_some());
        let picture = viewing.as_ref().map(|(path, ..)| path.clone());
        // 큰 보기를 닫으면 띠 때문에 올렸던 알림을 되내린다
        if self.viewer.behind.is_some() && picture.is_none() {
            self.notices.lift = 0.0;
        }
        self.viewer.behind.clone_from(&picture);
        if crate::look::fluid_chosen() {
            self.follow_fluid_source(&ctx);
        }
        // 생성 중에는 GPU를 양보하고, 뒤에 있을 때는 볼 사람이 없어 흐름을 멈춘다
        let flowing = self.batches.is_empty() && self.window.is_foreground();
        crate::look::ground(
            ui,
            &mut self.images,
            picture.as_deref(),
            viewing.is_some(),
            flowing,
        );
        // 창 안 전체 보기의 그림은 창 전체를 쓴다. 위 줄과 아래 상태 줄을 이 뒤에 그려 그림 위에 놓는다
        self.viewer.covered = None;
        let floor_id = egui::Id::unique("viewer_floor");
        if let Some(shown) = viewing.clone() {
            let whole = ctx.content_rect();
            let floor = ctx
                .data(|d| d.get_temp(floor_id))
                .unwrap_or(whole.bottom() - 40.0);
            let mut over = ui.new_child(
                egui::UiBuilder::new()
                    .max_rect(whole)
                    .id_salt("viewer_inside"),
            );
            over.set_clip_rect(whole);
            self.viewer_inside(&mut over, shown, p, floor);
        }
        let bar = crate::look::clear(egui::Margin {
            left: 6,
            right: 6,
            top: 8,
            bottom: 0,
        });
        egui::Panel::top("top_bar")
            .frame(bar)
            .show_separator_line(false)
            .show(ui, |ui| self.top_bar(ui));
        self.clock = ctx.input(|i| i.time);
        // 펼친 기록은 Esc로 먼저 닫는다
        if self.notices.open
            && self.modal.is_none()
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.notices.toggle(self.clock);
        }
        // 기록이 덮고 있는 동안 아래 화면은 고르기 키를 받지 않는다
        if self.notices.open && self.modal.is_none() {
            let _ = crate::keys::read(&ctx);
        }
        if self.notices.panel(&ctx, &mut self.list_sizes.log) {
            self.list_sizes.save(&self.library.root);
        }
        self.notices.toast(&ctx);
        self.global_keys(&ctx);
        self.editor_shortcuts(&ctx);
        let screen = self.screen.clone();
        let place = egui::Id::unique("logged_screen");
        let at = match screen {
            Screen::Gallery => "screen gallery",
            Screen::Editor => "screen editor",
            Screen::Compare => "screen compare",
            Screen::Models => "screen models",
            Screen::Options => "screen options",
        };
        let before = ctx.data(|d| d.get_temp::<&str>(place));
        if before != Some(at) {
            if before == Some("screen options") {
                self.leave_options();
            }
            if screen == Screen::Options {
                self.enter_options();
            }
            ctx.data_mut(|d| d.insert_temp(place, at));
            crate::applog::action(at);
        }
        // 창 안 전체 보기: 위 줄은 그대로 두고, 그 아래의 화면이 살짝 물러나며 어두운 보기가 떠오른다
        let rect = ui.available_rect_before_wrap();
        if viewing.is_none() || p < 0.999 {
            let from = crate::look::mark(ui);
            let opacity = ui.opacity();
            // 보기가 열리는 만큼 뒤 화면은 옅어진다
            ui.multiply_opacity(1.0 - p);
            // 탭을 바꾸면 옆으로 밀려 바뀐다. 탭 줄의 순서가 곧 방향이다.
            let index = |screen: &Screen| match screen {
                Screen::Gallery => 0,
                Screen::Editor => 1,
                Screen::Compare => 2,
                Screen::Models => 3,
                Screen::Options => 4,
            };
            let names = [
                Screen::Gallery,
                Screen::Editor,
                Screen::Compare,
                Screen::Models,
                Screen::Options,
            ];
            let mut slide = std::mem::take(&mut self.screen_slide);
            slide.show(ui, rect, index(&screen), |ui, page| match &names[page] {
                // 닫은 작품은 밀려 나가는 동안 모양만 그리고, 거기서 나온 동작은 버린다
                Screen::Editor if self.editor.is_none() => {
                    if let Some(closed) = self.leaving_editor.take() {
                        let before = self.actions.len();
                        self.editor = Some(closed);
                        self.editor_screen(ui);
                        self.leaving_editor = self.editor.take();
                        self.actions.truncate(before);
                    }
                }
                Screen::Editor => self.editor_screen(ui),
                // 다른 화면은 저마다 판을 놓는다
                Screen::Gallery => self.gallery(ui),
                Screen::Models => self.models_screen(ui),
                Screen::Options => self.options_screen(ui),
                // 비교는 바탕 위에 도구와 그림을 두고, 표만 판에 담는다
                Screen::Compare => {
                    let frame = crate::look::clear(egui::Margin {
                        left: crate::look::EDGE,
                        right: crate::look::EDGE,
                        top: 8,
                        bottom: crate::look::EDGE,
                    });
                    egui::CentralPanel::default()
                        .frame(frame)
                        .show(ui, |ui| self.compare_screen(ui));
                }
            });
            if !slide.moving(ctx.input(|i| i.time)) {
                self.leaving_editor = None;
            }
            self.screen_slide = slide;
            crate::look::scale_since(
                ui,
                from,
                rect.center(),
                Self::viewer_recede(
                    p.max(self.model_sheet_progress(&ctx))
                        .max(self.link_sheet_progress(&ctx)),
                ),
                egui::Vec2::ZERO,
            );
            ui.set_opacity(opacity);
        }
        // 화면 내용보다 뒤에 놓아야, 진행 알약 밑의 단추가 대신 반응하지 않는다
        self.status_bar(ui);
        if ctx.data(|d| d.get_temp(floor_id)) != Some(rect.bottom()) {
            ctx.data_mut(|d| d.insert_temp(floor_id, rect.bottom()));
            ctx.request_repaint();
        }
        if viewing.is_none() {
            self.viewer_leaving(ui, rect, p);
        }
        ui.allocate_rect(rect, egui::Sense::hover());
        self.model_sheet(&ctx);
        self.link_window(&ctx);
        // 뷰어 창에서 시작한 확인은 그 창 위에 띄운다(`viewer_window`)
        if !(self.viewer.asking && self.viewer.is_open()) {
            self.modal_ui(&ctx);
        }
        self.viewer_window(&ctx);
        // 갤러리에서 연 뷰어를 닫으면 갤러리로 돌아간다. 트레이로 숨기는 동안 닫힌 것은 아니다
        if self.viewer.from_gallery && !self.viewer.is_open() && !self.reopen_viewer {
            self.viewer.from_gallery = false;
        }
        self.log_viewport(&ctx);
        self.handle_drops(&ctx);
        self.paste_new_work(&ctx);
        let mut actions = std::mem::take(&mut self.actions);
        actions.sort_by_key(|a| !a.is_text_commit());
        for action in actions {
            if let Err(error) = self.handle(&ctx, action) {
                self.problem(error.to_string());
            }
        }
        if !self.actions.is_empty() {
            ctx.request_repaint();
        }
        // 뷰어에서 넘긴 것을 같은 프레임에 따라가야 하므로 액션 처리 뒤에 부른다
        self.follow_viewer(&ctx);
        let before = self.config.close_action;
        if self.tray.is_none() && before == CloseAction::Tray {
            self.update_tray(&ctx);
        }
        if let Some(frames) = self.hide_in {
            if frames == 0 {
                self.hide_in = None;
                self.hidden = true;
                self.window.hide();
            } else {
                self.hide_in = Some(frames - 1);
                ctx.request_repaint();
            }
        }
        crate::keys::remember(&ctx);
        drawing.finish(ctx.has_requested_repaint());
    }
}
