//! 가끔 바꾸는 설정. `config\app.json`과 `config\loras.json`.

use crate::util::atomic_write;
use crate::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// 프로그램을 끝낼 때 Ollama를 어떻게 할지
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OllamaExit {
    /// 이 프로그램이 켠 것만 끈다
    #[default]
    StopStarted,
    KeepRunning,
    /// 직접 켠 것도 끈다. 같은 Ollama를 쓰는 다른 프로그램에도 영향이 있다
    AlwaysStop,
}

/// 알림 소리를 언제 낼지
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundWhen {
    /// 전부 끝나면 한 번, 실패하면 다른 소리
    #[default]
    AllDone,
    /// 전부 성공해 끝났을 때만
    SuccessOnly,
    EachImage,
}

/// 윈도우 알림에 넣는 결과 그림
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NotifyPicture {
    /// 알림 위의 넓은 그림
    #[default]
    Large,
    /// 글 옆의 작은 그림
    Small,
    None,
}

/// ComfyUI의 attention 방식
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    Pytorch,
    /// 인수를 넘기지 않고 ComfyUI가 정하게 한다. 새 설치의 기본값이라 추가 패키지가 없는 곳에서도 켜진다
    #[default]
    Auto,
    Split,
    Quad,
    /// Comfy Kitchen의 int8 attention
    ComfyKitchen,
    Sage,
    Flash,
}

impl Attention {
    /// 옵션에 늘어놓는 순서
    pub const ALL: [Attention; 7] = [
        Attention::Pytorch,
        Attention::Auto,
        Attention::ComfyKitchen,
        Attention::Sage,
        Attention::Flash,
        Attention::Split,
        Attention::Quad,
    ];

    /// ComfyUI에 넘기는 인수. ComfyUI는 이 인수들 가운데 하나만 받는다
    pub fn argument(self) -> Option<&'static str> {
        match self {
            Attention::Pytorch => Some("--use-pytorch-cross-attention"),
            Attention::Auto => None,
            Attention::Split => Some("--use-split-cross-attention"),
            Attention::Quad => Some("--use-quad-cross-attention"),
            Attention::ComfyKitchen => Some("--use-ck-attention"),
            Attention::Sage => Some("--use-sage-attention"),
            Attention::Flash => Some("--use-flash-attention"),
        }
    }

    pub fn from_argument(argument: &str) -> Option<Attention> {
        Attention::ALL
            .into_iter()
            .find(|a| a.argument() == Some(argument))
    }

    /// 따로 설치해야 하는 파이썬 패키지. 없으면 ComfyUI가 켜지지 않는다
    pub fn package(self) -> Option<&'static str> {
        match self {
            Attention::ComfyKitchen => Some("comfy_kitchen"),
            Attention::Sage => Some("sageattention"),
            Attention::Flash => Some("flash_attn"),
            _ => None,
        }
    }
}

/// ComfyUI-LoRA-Manager와 사용 횟수·예시 그림·레시피·정보 보관 DB를 함께 쓸지.
/// 모델 정보 파일은 이 값과 상관없이 늘 같은 것을 쓴다
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LmLink {
    /// LoRA Manager의 설정 파일이 있으면 함께 쓴다
    #[default]
    Auto,
    /// 설정 파일을 찾지 못해도 함께 쓴다(사용 횟수 알림 등)
    On,
    Off,
}

/// 모델 상세창 「버전」 칸에 보일 버전
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionFamilies {
    /// 내 파일과 같은 계열(Krea 2, SDXL 등)만
    #[default]
    Same,
    /// 모델 페이지의 모든 버전
    All,
}

/// 갤러리·모델 카드에 이미지를 놓는 방식
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverFit {
    /// 그림 전체가 보이게 원래 비율로
    #[default]
    Whole,
    /// 그림 칸을 가득 채우고 넘치는 부분을 자른다
    Fill,
}

/// ComfyUI를 언제 켤지. 어느 값이든 「켜기/중지」 단추는 쓸 수 있다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComfyStart {
    #[default]
    Manual,
    OnGenerate,
    OnLaunch,
}

/// 프로그램을 끝낼 때, 이 프로그램이 켠 ComfyUI를 어떻게 할지
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComfyExit {
    #[default]
    Stop,
    Keep,
}

/// 창 닫기(X)를 눌렀을 때
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseAction {
    #[default]
    Exit,
    Tray,
    Minimize,
}

/// 작업 화면의 결과 이미지 줄
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultStrip {
    /// 결과가 두 장 이상일 때만
    #[default]
    TwoOrMore,
    Always,
    Hidden,
}

/// 이미지를 눌렀을 때 크게 보는 방법
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageView {
    #[default]
    NewWindow,
    InWindow,
}

/// 모델·LoRA를 어떤 이름으로 보일지. 저장하고 보내는 값은 늘 경로/파일명이다
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NameStyle {
    #[default]
    Path,
    /// 모델 정보에 적힌 이름
    Metadata,
    /// 사용자가 지은 이름
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSort {
    #[default]
    Name,
    Newest,
    /// CivitAI 게시 날짜
    Published,
    /// 이 앱에서 생성에 쓴 횟수
    Used,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GallerySort {
    #[default]
    Updated,
    Created,
    Name,
    /// 작품 안의 가장 높은 별점
    Rating,
}

/// ComfyUI 로그 파일 하나의 크기 제한으로 고를 수 있는 값 (MB)
pub const LOG_LIMITS_MB: [u32; 3] = [1, 5, 20];

/// 갤러리에서 작품을 보이는 크기. 큰 것부터 차례다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GalleryView {
    ExtraLarge,
    Large,
    #[default]
    Medium,
    Small,
    /// 한 줄에 하나씩
    Details,
}

impl GalleryView {
    pub const ALL: [GalleryView; 5] = [
        Self::ExtraLarge,
        Self::Large,
        Self::Medium,
        Self::Small,
        Self::Details,
    ];

    /// `bigger`면 한 단계 크게, 아니면 작게. 끝에서는 그대로다.
    pub fn step(self, bigger: bool) -> GalleryView {
        let at = Self::ALL.iter().position(|v| *v == self).unwrap_or(2);
        let next = if bigger {
            at.saturating_sub(1)
        } else {
            (at + 1).min(Self::ALL.len() - 1)
        };
        Self::ALL[next]
    }
}

/// 옵션의 분류
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Group {
    #[default]
    Display,
    Background,
    Generation,
    /// 모델 받기
    Models,
    Comfy,
    Analysis,
    Translate,
    Sound,
    Exit,
    /// 버전과 업데이트
    About,
}

/// 생성 중에 보여 줄 중간 그림의 방식
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewMode {
    /// 계열에 맞춰 고른다
    #[default]
    Auto,
    Sharp,
    Blurry,
    Off,
}

impl PreviewMode {
    /// ComfyUI `preview_method` 값. 끄기도 `none`을 보내야 서버 실행 옵션이 대신 적용되지 않는다.
    /// 선명한 방식은 SDXL에서만 결과에 가깝다(Krea 2는 색이 바래고 격자무늬가 생긴다).
    pub fn method(self, family: &str) -> &'static str {
        match self {
            PreviewMode::Auto if family == "SDXL" => "taesd",
            PreviewMode::Auto | PreviewMode::Blurry => "latent2rgb",
            PreviewMode::Sharp => "taesd",
            PreviewMode::Off => "none",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnalysisBackend {
    #[default]
    Ollama,
    /// 태그 모델만으로 분석한다
    Wd14,
    Azure,
    /// 구독 CLI로 보내는 셋(`cli_engine`)
    #[serde(rename = "chatgpt")]
    ChatGpt,
    Claude,
    Gemini,
}

/// 번역 순서의 한 칸
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslateSlot {
    pub engine: AnalysisBackend,
    pub on: bool,
}

/// 유리 뒤에 까는 것
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Background {
    /// 라이트·다크의 단색 바탕. 예전 설정의 「지금」(picture)도 이것으로 읽는다
    #[default]
    #[serde(alias = "picture")]
    Plain,
    /// 모든 탭에 흐르는 바탕
    Fluid,
    /// 모든 탭에 물결 바탕
    Water,
}

/// 물결 바탕의 색
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WaterTone {
    #[default]
    Shallow,
    Emerald,
    Soft,
}

/// 흐르는 바탕의 색
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FluidTone {
    /// 중성 안개에 그림 색을 옅게
    Mist,
    /// 그림의 색
    #[default]
    Picture,
    /// 무채색
    Gray,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub comfy_url: String,
    /// ComfyUI 폴더(`main.py`가 있는 곳). 비어 있으면 처음 켤 때 찾아서 확인받는다
    pub comfy_dir: String,
    pub comfy_python: String,
    /// 남겨 둘 VRAM(GB). 0이면 인수를 넘기지 않는다
    pub comfy_reserve_vram: f64,
    pub comfy_attention: Attention,
    pub comfy_extra_args: String,
    pub comfy_autostart: ComfyStart,
    pub comfy_on_exit: ComfyExit,
    pub close_action: CloseAction,
    /// 끝낼 때 확인한다. 끄더라도 잃을 것이 있으면 확인한다
    pub confirm_quit: bool,
    /// ComfyUI 로그 파일 하나의 크기 제한
    pub log_limit_mb: u32,
    pub result_strip: ResultStrip,
    pub preview_mode: PreviewMode,
    pub image_view: ImageView,
    /// 결과가 없는 버전에서 분석 원본을 보여 준다
    pub show_source: bool,
    /// 버전 목록에 바뀐 점을 자동으로 요약해 보인다. 끄더라도 기록은 한다
    pub version_summary: bool,
    /// 생성 설정의 「샘플링」을 펼쳐 둘지
    pub sampling_open: bool,
    /// 생성 설정의 나머지 묶음(모델·해상도·생성)을 펼쳐 둘지
    pub model_open: bool,
    pub resolution_open: bool,
    pub run_open: bool,
    /// 새 작품의 종횡비. 비어 있으면 생성 프리셋의 크기를 그대로 쓴다
    pub default_aspect: String,
    pub default_megapixels: f64,
    /// 트레이로 처음 숨길 때의 안내를 봤다
    pub tray_notice_shown: bool,
    /// 그림 분석을 어디에서 할지
    pub analysis_backend: AnalysisBackend,
    /// Azure 리소스 주소. 키는 여기에 두지 않는다(`credential`)
    pub azure_endpoint: String,
    /// Azure에 배포한 모델의 배포 이름
    pub azure_deployment: String,
    pub ollama_url: String,
    pub output_root: PathBuf,
    /// 비어 있으면 기본 설치 위치를 찾는다
    pub ollama_exe: String,
    pub ollama_autostart: bool,
    pub ollama_on_exit: OllamaExit,
    pub analysis_model: String,
    pub style_analysis: bool,
    /// 언어 모델로 분석할 때 태그 모델이 읽은 태그를 지시문 뒤에 붙인다
    pub tag_reference: bool,
    /// 태그 모델의 파일 이름(확장자 제외)
    pub tagger_model: String,
    /// 분석이 끝난 뒤 모델을 메모리에 두는 시간(분)
    pub analysis_keep_minutes: u32,
    /// 생성할 때 한글·가나·한자 프롬프트를 영어로 옮긴다
    pub translate: bool,
    /// 번역을 시도하는 순서. 비면 `translate::order`의 처음 순서
    pub translate_engines: Vec<TranslateSlot>,
    /// Ollama로 번역할 때의 모델
    pub translate_model: String,
    /// 구독 CLI의 실행 파일과 모델. 비면 알아서 찾고 CLI의 기본 모델을 쓴다
    pub codex_exe: String,
    pub codex_model: String,
    pub claude_exe: String,
    pub claude_model: String,
    pub agy_exe: String,
    pub agy_model: String,
    /// WD14 단독 분석의 태그 기준(%)과 쉼표로 가른 제외 태그
    pub wd14_general: u32,
    pub wd14_character: u32,
    pub wd14_exclude: String,
    pub theme: Theme,
    /// 색 테마의 id. 비어 있으면 `theme`의 기본 색
    pub color_theme: String,
    /// 그림, 카드, 단추, 창의 모서리 곡률
    pub corner_radius: u32,
    /// Windows의 제목 표시줄과 테두리를 쓴다. 끄면 앱이 직접 그린다
    pub system_frame: bool,
    /// 유리(막대·메뉴·팝업)의 투명한 정도(%)
    pub glass_clarity: u32,
    /// 유리 뒤에 까는 것
    pub background: Background,
    /// 흐르는 바탕의 색
    pub fluid_tone: FluidTone,
    /// 흐르는 바탕의 값(%). 100이 처음 값이고, 흐림 정도만 0~100이다
    pub fluid_speed: u32,
    pub fluid_size: u32,
    pub fluid_color: u32,
    pub fluid_light: u32,
    pub fluid_dark: u32,
    pub fluid_blur: u32,
    /// 마우스가 지나간 자리를 휘젓는 세기(%). 0이면 반응하지 않는다
    pub fluid_mouse: u32,
    /// 물결 바탕의 색·빠르기·물결 크기·빛무늬(%)
    pub water_tone: WaterTone,
    pub water_speed: u32,
    pub water_size: u32,
    pub water_light: u32,
    pub gallery_view: GalleryView,
    /// 글자와 화면 요소의 확대 비율
    pub ui_scale: f32,
    pub default_profile: String,
    /// 새 작품이 마지막에 편집하던 생성 프리셋을 따라간다. 끄면 `default_profile`
    pub follow_last_profile: bool,
    /// 편집 화면에서 마지막으로 연 작품이나 고른 생성 프리셋
    pub last_profile: String,
    /// 프리셋마다 마지막에 고른 모델. 프리셋 파일은 읽기만 하므로 여기에 적는다
    pub profile_models: BTreeMap<String, String>,
    /// 목록에 보일 생성 프리셋의 id. 비어 있으면 모두 보인다
    pub shown_profiles: Vec<String>,
    /// 스타일 프리셋 목록에서 숨긴 프리셋의 id
    pub hidden_styles: Vec<String>,
    /// 화면과 명령줄의 언어. `lang\언어.json`
    pub language: String,
    /// 언어별로 고른 화면 글꼴의 이름. 없으면 기본 글꼴
    pub ui_fonts: BTreeMap<String, String>,
    /// 모델·LoRA 미리보기를 찾는 폴더
    pub model_root: PathBuf,
    pub model_thumbnails: bool,
    pub model_names: NameStyle,
    pub model_sort: ModelSort,
    pub model_sort_reverse: bool,
    pub gallery_sort: GallerySort,
    pub gallery_sort_reverse: bool,
    /// 자세히 보기의 열 너비(Col 순서, 0이면 기본 너비)
    pub gallery_columns: Vec<f32>,
    /// 프롬프트를 「전체 편집」으로 본다
    pub whole_prompt: bool,
    /// 성인용으로 표시된 모델 미리보기를 흐리게 보인다
    pub blur_adult: bool,
    /// ComfyUI-LoRA-Manager와 함께 쓰기
    pub lora_manager: LmLink,
    /// 단추를 눌렀을 때 CivitAI에서 정보를 가져오는 기능. 파일의 해시만 보낸다
    pub civitai_lookup: bool,
    pub version_families: VersionFamilies,
    /// 상세창 「버전」 칸과 업데이트에서 유료·얼리 액세스 버전을 뺀다
    pub hide_gated_versions: bool,
    /// 모델 카드의 그림을 원래 비율로 보일지, 그림 칸을 채울지
    pub model_cover: CoverFit,
    /// 확인한 뒤 모델을 내려받는 기능을 쓸지
    pub download_enabled: bool,
    /// 내려받은 파일을 둘 종류별 폴더. 비어 있으면 모델 폴더 아래의 표준 이름
    pub model_folders: BTreeMap<String, String>,
    pub sound_generation: bool,
    pub sound_analysis: bool,
    pub sound_when: SoundWhen,
    /// Windows 소리 폴더의 파일 이름
    pub sound_done: String,
    pub sound_failed: String,
    /// 일이 끝나면 윈도우 알림을 띄운다
    pub notify_generation: bool,
    pub notify_analysis: bool,
    pub notify_when: SoundWhen,
    /// 앱 창이 앞에 있으면 띄우지 않는다
    pub notify_background_only: bool,
    pub notify_picture: NotifyPicture,
    /// 모르는 설정도 지우지 않는다
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            comfy_url: "http://127.0.0.1:8188".into(),
            comfy_dir: String::new(),
            comfy_python: String::new(),
            comfy_reserve_vram: 0.6,
            comfy_attention: Attention::Auto,
            comfy_extra_args: String::new(),
            comfy_autostart: ComfyStart::Manual,
            comfy_on_exit: ComfyExit::Stop,
            close_action: CloseAction::Exit,
            confirm_quit: true,
            log_limit_mb: 5,
            result_strip: ResultStrip::TwoOrMore,
            preview_mode: PreviewMode::Auto,
            image_view: ImageView::NewWindow,
            show_source: true,
            version_summary: true,
            sampling_open: false,
            model_open: true,
            resolution_open: true,
            run_open: true,
            default_aspect: String::new(),
            default_megapixels: 1.0,
            tray_notice_shown: false,
            analysis_backend: AnalysisBackend::Ollama,
            azure_endpoint: String::new(),
            azure_deployment: "gpt-5.4-mini".into(),
            ollama_url: "http://127.0.0.1:11434".into(),
            output_root: PathBuf::new(),
            ollama_exe: String::new(),
            ollama_autostart: true,
            ollama_on_exit: OllamaExit::StopStarted,
            analysis_model: "qwen3-vl:4b-instruct-q8_0".into(),
            style_analysis: true,
            tag_reference: false,
            tagger_model: "wd-vit-tagger-v3".into(),
            analysis_keep_minutes: 5,
            translate: false,
            translate_engines: Vec::new(),
            translate_model: "gemma4:e4b-it-qat".into(),
            codex_exe: String::new(),
            codex_model: String::new(),
            claude_exe: String::new(),
            claude_model: String::new(),
            agy_exe: String::new(),
            agy_model: String::new(),
            wd14_general: crate::tagger::GENERAL_PERCENT,
            wd14_character: crate::tagger::CHARACTER_PERCENT,
            wd14_exclude: String::new(),
            theme: Theme::System,
            color_theme: String::new(),
            corner_radius: 6,
            system_frame: false,
            glass_clarity: 50,
            background: Background::Plain,
            water_tone: WaterTone::Shallow,
            water_speed: 100,
            water_size: 100,
            water_light: 100,
            fluid_tone: FluidTone::Picture,
            fluid_speed: 100,
            fluid_size: 100,
            fluid_color: 100,
            fluid_light: 100,
            fluid_dark: 100,
            fluid_blur: 50,
            fluid_mouse: 100,
            gallery_view: GalleryView::Medium,
            ui_scale: 1.0,
            default_profile: "krea2-basic".into(),
            follow_last_profile: true,
            last_profile: String::new(),
            profile_models: BTreeMap::new(),
            shown_profiles: Vec::new(),
            hidden_styles: Vec::new(),
            language: crate::i18n::SOURCE_LANGUAGE.into(),
            ui_fonts: BTreeMap::new(),
            model_root: PathBuf::new(),
            model_thumbnails: true,
            model_names: NameStyle::Metadata,
            model_sort: ModelSort::Name,
            model_sort_reverse: false,
            gallery_sort: GallerySort::Updated,
            gallery_sort_reverse: false,
            gallery_columns: Vec::new(),
            whole_prompt: false,
            blur_adult: true,
            lora_manager: LmLink::Auto,
            civitai_lookup: false,
            version_families: VersionFamilies::Same,
            hide_gated_versions: true,
            model_cover: CoverFit::Whole,
            download_enabled: true,
            model_folders: BTreeMap::new(),
            sound_generation: true,
            sound_analysis: true,
            sound_when: SoundWhen::AllDone,
            sound_done: "Windows Notify System Generic.wav".into(),
            sound_failed: "Windows Critical Stop.wav".into(),
            notify_generation: true,
            notify_analysis: true,
            notify_when: SoundWhen::AllDone,
            notify_background_only: true,
            notify_picture: NotifyPicture::Large,
            extra: serde_json::Map::new(),
        }
    }
}

fn path(root: &Path) -> PathBuf {
    crate::paths::config(root).join("app.json")
}

impl Config {
    /// 설정 항목(저장 이름) 몇 개만 `from`의 값으로 되돌린다
    pub fn restore_fields(&mut self, from: &serde_json::Value, fields: &[&str]) {
        let Ok(mut mine) = serde_json::to_value(&*self) else {
            return;
        };
        for field in fields {
            if let Some(value) = from.get(field) {
                mine[*field] = value.clone();
            }
        }
        if let Ok(restored) = serde_json::from_value(mine) {
            *self = restored;
        }
    }

    /// 지금 화면 언어에 고른 글꼴
    pub fn ui_font(&self) -> Option<&str> {
        self.ui_fonts.get(&self.language).map(String::as_str)
    }

    /// 새 작품에 쓸 생성 프리셋. `exists`는 그 id의 프리셋이 있는지 알려 준다.
    pub fn new_work_profile(&self, exists: impl Fn(&str) -> bool) -> String {
        if self.follow_last_profile && exists(&self.last_profile) {
            self.last_profile.clone()
        } else {
            self.default_profile.clone()
        }
    }

    /// 기본 프리셋으로 고정해 둔 것인지. 「마지막 사용」이면 고정한 프리셋이 없다.
    pub fn pinned_profile(&self, id: &str) -> bool {
        !self.follow_last_profile && id == self.default_profile
    }

    /// 이 생성 프리셋을 목록에 보일지. 지금 쓰는 것과 기본으로 정한 것은 항상 보인다.
    pub fn profile_shown(&self, id: &str, current: Option<&str>) -> bool {
        self.shown_profiles.is_empty()
            || self.shown_profiles.iter().any(|shown| shown == id)
            || self.pinned_profile(id)
            || current == Some(id)
    }

    /// 보일 생성 프리셋을 바꾼다. `all`은 있는 프리셋의 id 전체. 모두 고르면 '모두 보임'(빈 목록)으로 둔다.
    /// 하나도 보이지 않게 하거나 기본 프리셋을 빼는 요청은 받지 않고 `false`를 돌려준다.
    pub fn set_profile_shown(&mut self, id: &str, shown: bool, all: &[String]) -> bool {
        let mut now: Vec<String> = if self.shown_profiles.is_empty() {
            all.to_vec()
        } else {
            self.shown_profiles.clone()
        };
        now.retain(|p| all.contains(p) && p != id);
        if shown {
            now.push(id.to_owned());
        }
        if now.is_empty() || (!shown && self.pinned_profile(id)) {
            return false;
        }
        self.shown_profiles = if all.iter().all(|p| now.contains(p)) {
            Vec::new()
        } else {
            all.iter().filter(|p| now.contains(p)).cloned().collect()
        };
        true
    }

    /// 스타일 프리셋을 목록에서 숨기거나 다시 보인다
    pub fn set_style_hidden(&mut self, id: &str, hidden: bool) {
        self.hidden_styles.retain(|h| h != id);
        if hidden {
            self.hidden_styles.push(id.to_owned());
        }
    }

    /// 파일이 없으면 기본값으로 만든다. 깨진 파일은 덮어쓰지 않고 알린다.
    pub fn load(root: &Path) -> Result<Config> {
        let file = path(root);
        if !file.exists() {
            // 처음 실행: 윈도우 사용자 언어로 시작하고, 지원하는 언어가 없으면 영어
            let config = Config {
                language: first_language(root),
                ..Config::default()
            };
            config.save(root)?;
            return Ok(config);
        }
        let mut config: Config =
            read_settings(&file, "error.options.read", "error.options.broken")?;
        let folders = (config.output_root.clone(), config.model_root.clone());
        config.fill_folders();
        if config.absorb_attention_args()
            || folders != (config.output_root.clone(), config.model_root.clone())
        {
            config.save(root)?;
        }
        Ok(config)
    }

    /// 추가 실행 인수에 적힌 attention 인수를 attention 방식으로 옮긴다(둘이 겹치면 ComfyUI가 켜지지 않는다).
    /// 옮긴 것이 있으면 true
    pub fn absorb_attention_args(&mut self) -> bool {
        let mut found = None;
        let kept: Vec<&str> = self
            .comfy_extra_args
            .split_whitespace()
            .filter(|token| match Attention::from_argument(token) {
                Some(attention) => {
                    found = Some(attention);
                    false
                }
                None => true,
            })
            .collect();
        let Some(attention) = found else {
            return false;
        };
        self.comfy_extra_args = kept.join(" ");
        self.comfy_attention = attention;
        true
    }

    /// 비어 있는 결과 폴더와 모델 폴더를 ComfyUI 설치의 `output`·`models`로 채운다
    pub fn fill_folders(&mut self) {
        let dir = self.comfy_dir.trim();
        if dir.is_empty() {
            return;
        }
        let dir = Path::new(dir);
        if self.output_root.as_os_str().is_empty() {
            self.output_root = dir.join("output");
        }
        if self.model_root.as_os_str().is_empty() {
            self.model_root = dir.join("models");
        }
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let mut data = serde_json::to_vec_pretty(self).context("error.options.write")?;
        data.push(b'\n');
        atomic_write(&path(root), &data)
    }
}

/// 설정 파일에 적힌, 이 프리셋에서 마지막에 고른 모델. 설정이 없거나 읽을 수 없으면 `None`
pub fn remembered_model(root: &Path, profile: &str) -> Option<String> {
    let settings: serde_json::Value =
        serde_json::from_slice(&std::fs::read(path(root)).ok()?).ok()?;
    let model = settings["profile_models"][profile].as_str()?;
    (!model.is_empty()).then(|| model.to_owned())
}

/// 윈도우 사용자 언어(예: `ko-KR`)를 읽는다. 읽지 못하면 `None`.
#[cfg(windows)]
fn windows_language() -> Option<String> {
    let mut buffer = [0u16; 85];
    // SAFETY: 버퍼 길이를 함께 넘기며, 쓰인 길이(널 포함)만 읽는다
    let len = unsafe {
        windows_sys::Win32::Globalization::GetUserDefaultLocaleName(
            buffer.as_mut_ptr(),
            buffer.len() as i32,
        )
    };
    (len > 1).then(|| String::from_utf16_lossy(&buffer[..len as usize - 1]))
}

#[cfg(not(windows))]
fn windows_language() -> Option<String> {
    None
}

pub fn first_language(root: &Path) -> String {
    let available: Vec<String> = crate::i18n::languages(root)
        .into_iter()
        .map(|(code, _)| code)
        .collect();
    pick_language(windows_language().as_deref(), &available)
}

/// 지역 이름(`zh-Hant-TW`, `en-US`)에서 가진 언어 중 맞는 것을 고른다. 없으면 영어, 영어도 없으면 기본 언어.
fn pick_language(tag: Option<&str>, available: &[String]) -> String {
    let lower = tag.unwrap_or_default().to_ascii_lowercase();
    let main = lower.split(['-', '_']).next().unwrap_or_default();
    let wanted = match main {
        "zh" => {
            let traditional = ["hant", "tw", "hk", "mo"]
                .iter()
                .any(|part| lower.split(['-', '_']).skip(1).any(|p| p == *part));
            if traditional { "zh-TW" } else { "zh-CN" }
        }
        other => other,
    };
    for candidate in [wanted, "en"] {
        if let Some(found) = available
            .iter()
            .find(|code| code.eq_ignore_ascii_case(candidate))
        {
            return found.clone();
        }
    }
    crate::i18n::SOURCE_LANGUAGE.to_owned()
}

/// 읽지 못하면 기본값으로 시작하고 다음 저장 때 덮어쓰게 되므로, 깨진 파일은 옆에 남겨 둔다.
fn read_settings<T: serde::de::DeserializeOwned>(
    file: &Path,
    unreadable: &'static str,
    broken: &'static str,
) -> Result<T> {
    let mut tries = 0;
    let data = loop {
        match std::fs::read(file) {
            // 다른 프로그램이 잠깐 잡고 있을 수 있다
            Err(_) if tries < 5 => tries += 1,
            done => break done.context(unreadable)?,
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    };
    let parsed = serde_json::from_slice(&data);
    if parsed.is_err() {
        let _ = atomic_write(&file.with_extension("broken.json"), &data);
    }
    parsed.context(broken)
}

/// LoRA마다 사용자가 적어 두는 값. 파일에서 알아낸 것이 아니다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoraNote {
    pub trigger: String,
    pub strength: Option<f64>,
    pub memo: String,
}

pub type LoraNotes = BTreeMap<String, LoraNote>;

pub fn load_lora_notes(root: &Path) -> Result<LoraNotes> {
    let file = crate::paths::config(root).join("loras.json");
    if !file.exists() {
        return Ok(LoraNotes::new());
    }
    read_settings(&file, "error.lora_notes.read", "error.lora_notes.broken")
}

pub fn save_lora_notes(root: &Path, notes: &LoraNotes) -> Result<()> {
    let mut data = serde_json::to_vec_pretty(notes).context("error.lora_notes.write")?;
    data.push(b'\n');
    atomic_write(&crate::paths::config(root).join("loras.json"), &data)
}

/// LoRA의 이름이 바뀌면 메모도 따라간다. 바뀐 것이 있었는지 돌려준다
pub fn rename_lora_notes(notes: &mut LoraNotes, renames: &[crate::model_ops::Rename]) -> bool {
    let mut changed = false;
    for rename in renames {
        if rename.kind == crate::model_info::Kind::Lora
            && let Some(note) = notes.remove(&rename.old)
        {
            // 같은 파일을 합칠 때 남는 쪽의 메모가 있으면 그것을 지킨다
            notes.entry(rename.new.clone()).or_insert(note);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_picture_background_is_read_as_plain() {
        let config: Config = serde_json::from_str(r#"{"background":"picture","color_bleed":200}"#)
            .expect("old settings");
        assert_eq!(config.background, Background::Plain);
    }

    #[test]
    fn a_broken_settings_file_is_kept_before_defaults_replace_it() {
        let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
        let root = std::env::temp_dir().join(format!("prompt-atelier-test-config-{tail:08x}"));
        std::fs::create_dir_all(crate::paths::config(&root)).unwrap();
        std::fs::write(path(&root), "{\"language\": \"en\",").unwrap();
        assert!(Config::load(&root).unwrap_err().is("error.options.broken"));
        Config::default().save(&root).unwrap();
        assert_eq!(
            std::fs::read_to_string(crate::paths::config(&root).join("app.broken.json")).unwrap(),
            "{\"language\": \"en\","
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn first_language_follows_windows_and_falls_back_to_english() {
        let all: Vec<String> = ["en", "ja", "ko", "zh-CN", "zh-TW"]
            .map(String::from)
            .to_vec();
        assert_eq!(pick_language(Some("ko-KR"), &all), "ko");
        assert_eq!(pick_language(Some("ja-JP"), &all), "ja");
        assert_eq!(pick_language(Some("zh-Hant-TW"), &all), "zh-TW");
        assert_eq!(pick_language(Some("zh-HK"), &all), "zh-TW");
        assert_eq!(pick_language(Some("zh-CN"), &all), "zh-CN");
        assert_eq!(pick_language(Some("de-DE"), &all), "en");
        assert_eq!(pick_language(None, &all), "en");
        assert_eq!(pick_language(Some("de-DE"), &["ko".to_owned()]), "ko");
    }

    #[test]
    fn shown_presets_always_include_the_default_and_the_one_in_use() {
        let all: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let mut config = Config {
            default_profile: "a".into(),
            follow_last_profile: false,
            ..Config::default()
        };
        assert!(
            all.iter().all(|id| config.profile_shown(id, None)),
            "비어 있으면 모두 보임"
        );
        assert!(config.set_profile_shown("b", false, &all));
        assert_eq!(config.shown_profiles, ["a", "c"]);
        assert!(
            !config.profile_shown("b", None) && config.profile_shown("b", Some("b")),
            "쓰는 중이면 보임"
        );
        assert!(
            !config.set_profile_shown("a", false, &all),
            "기본 프리셋은 뺄 수 없다"
        );
        assert!(config.set_profile_shown("b", true, &all));
        assert!(config.shown_profiles.is_empty(), "전부 고르면 모두 보임");
        let mut only = Config {
            default_profile: "zzz".into(),
            shown_profiles: vec!["a".into()],
            ..Config::default()
        };
        assert!(
            !only.set_profile_shown("a", false, &all),
            "하나도 안 보이게는 못 한다"
        );
        config.set_style_hidden("builtin-101", true);
        config.set_style_hidden("builtin-101", true);
        assert_eq!(config.hidden_styles, ["builtin-101"]);
        config.set_style_hidden("builtin-101", false);
        assert!(config.hidden_styles.is_empty());
    }

    #[test]
    fn restoring_fields_leaves_the_rest() {
        let mut config = Config {
            comfy_dir: "D:\\mine".into(),
            comfy_reserve_vram: 2.0,
            close_action: CloseAction::Tray,
            ..Config::default()
        };
        let first = serde_json::to_value(Config::default()).unwrap();
        config.restore_fields(&first, &["comfy_reserve_vram"]);
        assert_eq!(config.comfy_reserve_vram, 0.6);
        assert_eq!(config.comfy_dir, "D:\\mine");
        assert_eq!(config.close_action, CloseAction::Tray);
    }
}

#[cfg(test)]
mod preview_tests {
    use super::PreviewMode::*;

    #[test]
    fn method_follows_choice_and_family() {
        for family in ["SDXL", "Krea2", "Anima", "other"] {
            assert_eq!(
                Auto.method(family),
                if family == "SDXL" {
                    "taesd"
                } else {
                    "latent2rgb"
                }
            );
            assert_eq!(Sharp.method(family), "taesd");
            assert_eq!(Blurry.method(family), "latent2rgb");
            assert_eq!(Off.method(family), "none");
        }
    }
}
