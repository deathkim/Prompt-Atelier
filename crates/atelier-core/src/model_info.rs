//! 모델·LoRA의 정보 파일 `이름.metadata.json`.
//!
//! ComfyUI-Lora-Manager와 같은 파일을 함께 쓴다. 그래서 저장할 때는 파일을 방금 다시 읽고,
//! 고친 항목의 키만 바꾸며, 모르는 키는 그대로 둔다. 처음 고치기 전의 파일은 `data\backups`에
//! 남긴다. 모델 파일을 옮기거나 지우는 일은 `model_ops`가 사용자의 명령으로만 한다.

use crate::util::{Sha256, atomic_write};
use crate::{Context, Result, fail, msg};
use serde_json::{Map, Value, json};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// 사용자가 지은 이름. LoRA Manager는 모르는 키를 보존하므로 `model_name`을 덮어쓰지 않는다
pub const CUSTOM_NAME_KEY: &str = "prompt_atelier_name";
/// 목록에서 숨긴 모델. LoRA Manager의 `exclude`는 그 프로그램에서 모델이 사라지므로 쓰지 않는다
pub const HIDDEN_KEY: &str = "prompt_atelier_hidden";
/// CivitAI에서 정보를 받지 않는 모델. 해시로 찾지 못했을 때 자동으로 켜지고, 사용자가 끌 수 있다
pub const NO_CIVITAI_KEY: &str = "prompt_atelier_no_civitai";
/// 표지로 쓰는 예시의 이름. 없으면 직접 고른 그림이다
pub const COVER_KEY: &str = "prompt_atelier_cover";
/// 모델로 보는 파일의 확장자
const EXTENSIONS: [&str; 5] = ["safetensors", "gguf", "ckpt", "pt", "sft"];
const MAX_DEPTH: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Checkpoint,
    Lora,
}

impl Kind {
    /// 모델 폴더 아래에서 이 종류를 담는 폴더
    pub fn folders(self) -> &'static [&'static str] {
        match self {
            Kind::Checkpoint => &["checkpoints", "diffusion_models", "unet"],
            Kind::Lora => &["loras"],
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    pub base_model: String,
    /// CivitAI에 이 버전이 게시된 날짜(2026-01-31). 모르면 빈 글
    pub published: String,
    /// 만든 사람이 붙인 이름
    pub model_name: String,
    pub version_name: String,
    pub creator: String,
    pub cover: String,
    pub custom_name: String,
    pub notes: String,
    pub trigger_words: Vec<String>,
    pub strength: Option<f64>,
    /// 권장 강도의 범위(정보에서 직접 적는다). 편집에서 벗어나면 숫자가 붉어진다
    pub strength_min: Option<f64>,
    pub strength_max: Option<f64>,
    /// 체크포인트의 권장 CFG·스텝·샘플러와 그 범위. 편집에서 벗어나면 숫자가 붉어진다
    pub cfg: Option<f64>,
    pub cfg_min: Option<f64>,
    pub cfg_max: Option<f64>,
    pub steps: Option<f64>,
    pub steps_min: Option<f64>,
    pub steps_max: Option<f64>,
    pub sampler: String,
    pub scheduler: String,
    /// 직접 지정한 추천 샘플러·스케줄러. 첫 번째가 `sampler`·`scheduler`가 되고, 편집 목록의 위에 모인다
    pub samplers: Vec<String>,
    pub schedulers: Vec<String>,
    /// SDXL 계열 체크포인트의 권장 CLIP skip(ComfyUI 값, -1~-12). 적지 않으면 `CLIP_SKIP_DEFAULT`
    pub clip_skip: Option<f64>,
    pub favorite: bool,
    pub hidden: bool,
    pub no_civitai: bool,
    pub preview_nsfw_level: u32,
    pub sha256: String,
    pub civitai_model_id: Option<u64>,
    pub civitai_version_id: Option<u64>,
    pub tags: Vec<String>,
    /// 정보 파일이 있다
    pub has_meta: bool,
    /// 정보 파일이 있지만 읽을 수 없다. 이런 파일은 고치지 않는다
    pub broken: bool,
}

impl Info {
    /// 권장 CFG의 범위를 벗어났는지. 범위를 적지 않았으면 벗어난 것이 아니다
    pub fn cfg_outside(&self, cfg: f64) -> bool {
        outside(cfg, self.cfg_min, self.cfg_max)
    }

    /// 권장 스텝의 범위를 벗어났는지
    pub fn steps_outside(&self, steps: f64) -> bool {
        outside(steps, self.steps_min, self.steps_max)
    }

    /// 직접 적지 않은 권장값을 추론한 값으로 채운 사본. 적은 값은 그대로다.
    /// 칸마다 따로 채운다(스텝만 적어도 범위는 추론값으로 남는다)
    pub fn filled(&self, guess: &Guess) -> Info {
        let mut info = self.clone();
        for (mine, found) in [
            (&mut info.cfg, guess.cfg),
            (&mut info.cfg_min, guess.cfg_min),
            (&mut info.cfg_max, guess.cfg_max),
            (&mut info.steps, guess.steps),
            (&mut info.steps_min, guess.steps_min),
            (&mut info.steps_max, guess.steps_max),
        ] {
            if mine.is_none() {
                *mine = found;
            }
        }
        if info.sampler.is_empty() {
            info.sampler.clone_from(&guess.sampler);
        }
        if info.scheduler.is_empty() {
            info.scheduler.clone_from(&guess.scheduler);
        }
        info
    }
}

impl Guess {
    /// 빈 항목을 `other`의 값으로 채운 것
    pub fn or(&self, other: &Guess) -> Guess {
        let name = |mine: &String, theirs: &String| {
            if mine.is_empty() {
                theirs.clone()
            } else {
                mine.clone()
            }
        };
        Guess {
            cfg: self.cfg.or(other.cfg),
            cfg_min: self.cfg_min.or(other.cfg_min),
            cfg_max: self.cfg_max.or(other.cfg_max),
            steps: self.steps.or(other.steps),
            steps_min: self.steps_min.or(other.steps_min),
            steps_max: self.steps_max.or(other.steps_max),
            sampler: name(&self.sampler, &other.sampler),
            scheduler: name(&self.scheduler, &other.scheduler),
        }
    }
}

/// 계열에서 흔히 권하는 체크포인트 설정: (스텝, 최소, 최대), (CFG, 최소, 최대), 샘플러, 스케줄러.
/// 모델 카드·ComfyUI 문서의 권장값이고, 모르는 계열은 SDXL 값을 쓴다
/// 계열 이름, (스텝, 최소, 최대), (CFG, 최소, 최대), 샘플러, 스케줄러
type FamilyRow = (&'static str, [f64; 3], [f64; 3], &'static str, &'static str);

const FAMILY_DEFAULTS: &[FamilyRow] = &[
    (
        "SDXL",
        [30.0, 25.0, 40.0],
        [7.0, 5.0, 8.0],
        "dpmpp_2m",
        "karras",
    ),
    (
        "Illustrious",
        [28.0, 20.0, 30.0],
        [5.0, 4.0, 6.0],
        "euler_ancestral",
        "normal",
    ),
    (
        "NoobAI",
        [28.0, 25.0, 30.0],
        [5.0, 4.0, 6.0],
        "euler_ancestral",
        "normal",
    ),
    (
        "Pony",
        [25.0, 20.0, 30.0],
        [7.0, 6.0, 8.0],
        "euler_ancestral",
        "normal",
    ),
    (
        "Anima",
        [30.0, 30.0, 50.0],
        [4.5, 4.0, 5.0],
        "er_sde",
        "simple",
    ),
    (
        "Krea 2",
        [52.0, 50.0, 52.0],
        [3.5, 3.0, 4.0],
        "euler",
        "simple",
    ),
    (
        "Krea 2 Turbo",
        [8.0, 8.0, 12.0],
        [1.0, 1.0, 1.0],
        "euler",
        "simple",
    ),
];

/// 계열(`base_model`)의 기본 권장값. 예시 그림에서도 추론하지 못한 항목을 채운다
pub fn family_defaults(base_model: &str) -> Guess {
    let name = base_model.trim();
    let row = FAMILY_DEFAULTS
        .iter()
        .find(|(family, ..)| family.eq_ignore_ascii_case(name))
        .or_else(|| {
            // 「SDXL 1.0」「SDXL Lightning」 같은 이름은 SDXL로, 「krea2」 같은 표기는 Krea 2로 본다
            let squeezed: String = name
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect::<String>()
                .to_ascii_lowercase();
            FAMILY_DEFAULTS.iter().find(|(family, ..)| {
                let family: String = family
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<String>()
                    .to_ascii_lowercase();
                squeezed == family
            })
        })
        .unwrap_or(&FAMILY_DEFAULTS[0]);
    let (_, steps, cfg, sampler, scheduler) = *row;
    Guess {
        steps: Some(steps[0]),
        steps_min: Some(steps[1]),
        steps_max: Some(steps[2]),
        cfg: Some(cfg[0]),
        cfg_min: Some(cfg[1]),
        cfg_max: Some(cfg[2]),
        sampler: sampler.to_owned(),
        scheduler: scheduler.to_owned(),
    }
}

/// 정보 파일에도 적지 않았고 예시 그림에서도 추론하지 못한 권장값을 계열 기본값으로 적는 수정.
/// 모두 채워져 있으면 빈 수정이다
pub fn family_fill(info: &Info, guess: &Guess) -> Edit {
    let family = family_defaults(&info.base_model);
    let number = |mine: Option<f64>, found: Option<f64>, default: Option<f64>| {
        (mine.is_none() && found.is_none() && default.is_some()).then_some(default)
    };
    let name = |mine: &str, found: &str, default: &str| {
        (mine.is_empty() && found.is_empty() && !default.is_empty()).then(|| default.to_owned())
    };
    Edit {
        cfg: number(info.cfg, guess.cfg, family.cfg),
        cfg_min: number(info.cfg_min, guess.cfg_min, family.cfg_min),
        cfg_max: number(info.cfg_max, guess.cfg_max, family.cfg_max),
        steps: number(info.steps, guess.steps, family.steps),
        steps_min: number(info.steps_min, guess.steps_min, family.steps_min),
        steps_max: number(info.steps_max, guess.steps_max, family.steps_max),
        sampler: name(&info.sampler, &guess.sampler, &family.sampler),
        scheduler: name(&info.scheduler, &guess.scheduler, &family.scheduler),
        ..Edit::default()
    }
}

/// 정보 파일이 있는 체크포인트에 비어 있는 권장값을 계열 기본값으로 적고, 목록의 정보도 고친다.
/// 정보 파일이 없거나 읽을 수 없는 모델은 건드리지 않는다(해시 계산·덮어쓰기를 피한다)
pub fn store_family_defaults(program_root: &Path, files: &mut [ModelFile]) {
    for file in files
        .iter_mut()
        .filter(|f| f.kind == Kind::Checkpoint && f.info.has_meta && !f.info.broken)
    {
        let guess = guess_recommended(&examples(program_root, &file.info));
        let edit = family_fill(&file.info, &guess);
        if edit.is_empty() || save(program_root, file, &edit).is_err() {
            continue;
        }
        file.info = load_info(&file.path);
    }
}

/// 예시 그림의 생성 정보에서 추론한 권장값. CFG·스텝은 가운데 값과 최소~최대, 샘플러·스케줄러는 가장 많이 쓴 것
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Guess {
    pub cfg: Option<f64>,
    pub cfg_min: Option<f64>,
    pub cfg_max: Option<f64>,
    pub steps: Option<f64>,
    pub steps_min: Option<f64>,
    pub steps_max: Option<f64>,
    pub sampler: String,
    pub scheduler: String,
}

pub fn guess_recommended(examples: &[Example]) -> Guess {
    let recipes: Vec<&crate::embedded::Recipe> =
        examples.iter().filter_map(|e| e.recipe.as_ref()).collect();
    let numbers = |pick: &dyn Fn(&crate::embedded::Recipe) -> Option<f64>| {
        let mut values: Vec<f64> = recipes.iter().filter_map(|r| pick(r)).collect();
        values.sort_by(f64::total_cmp);
        let middle = values.get(values.len() / 2).copied();
        (middle, values.first().copied(), values.last().copied())
    };
    let common = |pick: &dyn Fn(&crate::embedded::Recipe) -> Option<&String>| {
        let mut counts: Vec<(&String, usize)> = Vec::new();
        for name in recipes.iter().filter_map(|r| pick(r)) {
            match counts.iter_mut().find(|(n, _)| *n == name) {
                Some((_, count)) => *count += 1,
                None => counts.push((name, 1)),
            }
        }
        // 같은 횟수면 먼저 나온 것
        counts
            .iter()
            .fold(None::<&(&String, usize)>, |best, now| match best {
                Some(b) if b.1 >= now.1 => Some(b),
                _ => Some(now),
            })
            .map(|(name, _)| (*name).clone())
            .unwrap_or_default()
    };
    let (cfg, cfg_min, cfg_max) = numbers(&|r| r.cfg);
    let (steps, steps_min, steps_max) = numbers(&|r| r.steps.map(f64::from));
    Guess {
        cfg,
        cfg_min,
        cfg_max,
        steps,
        steps_min,
        steps_max,
        sampler: common(&|r| r.sampler.as_ref()),
        scheduler: common(&|r| r.scheduler.as_ref()),
    }
}

fn outside(value: f64, low: Option<f64>, high: Option<f64>) -> bool {
    low.is_some_and(|low| value < low - 1e-9) || high.is_some_and(|high| value > high + 1e-9)
}

#[derive(Debug, Clone)]
pub struct ModelFile {
    pub kind: Kind,
    /// 모델 폴더 바로 아래의 폴더 이름 (`loras` 등)
    pub root_folder: &'static str,
    /// ComfyUI 목록에 나오는 이름 (그 폴더에서의 상대 경로, 구분자는 `\`)
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    /// 이 PC의 모델 폴더에 파일이 생긴 때(1970년부터의 초). 「최신순」에 쓴다
    pub modified: u64,
    pub info: Info,
    pub preview: Option<PathBuf>,
    /// 영상을 표지로 고른 때의 원본 영상. 그림 표지(`preview`, 첫 장면)는 그대로 함께 있다
    pub preview_video: Option<PathBuf>,
}

impl ModelFile {
    /// 계열 폴더의 하위 경로. 최상위에 있으면 빈 글
    pub fn folder(&self) -> &str {
        self.name.rfind('\\').map_or("", |at| &self.name[..at])
    }
}

pub fn sidecar(model: &Path) -> PathBuf {
    model.with_extension("metadata.json")
}

fn text(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn number(value: Option<&Value>) -> Option<u64> {
    value.and_then(|v| {
        v.as_u64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    })
}

/// CLIP skip의 기본값
pub const CLIP_SKIP_DEFAULT: f64 = -2.0;

/// 글 배열. 빈 글은 버린다
fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

/// 지정한 추천 목록의 첫 번째, 지정하지 않았으면 하나짜리 권장값
fn chosen_or_single(tips: &Map<String, Value>, many: &str, one: &str) -> String {
    strings(tips.get(many))
        .into_iter()
        .next()
        .unwrap_or_else(|| {
            tips.get(one)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        })
}

/// `usage_tips`는 JSON을 담은 글이다
fn tips(meta: &Value) -> Map<String, Value> {
    meta.get("usage_tips")
        .and_then(Value::as_str)
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default()
}

pub fn read_info(meta: &Value) -> Info {
    let civitai = meta.get("civitai").cloned().unwrap_or(Value::Null);
    let tip = |key: &str| {
        tips(meta).get(key).and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
    };
    let strength = tip("strength");
    Info {
        base_model: text(meta, "base_model"),
        published: text(&civitai, "publishedAt").chars().take(10).collect(),
        model_name: text(meta, "model_name"),
        version_name: text(&civitai, "name"),
        creator: civitai
            .get("creator")
            .map_or_else(String::new, |c| text(c, "username")),
        cover: text(meta, COVER_KEY),
        custom_name: text(meta, CUSTOM_NAME_KEY),
        notes: meta
            .get("notes")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        trigger_words: strings(civitai.get("trainedWords")),
        strength,
        strength_min: tip("strength_min"),
        strength_max: tip("strength_max"),
        cfg: tip("cfg"),
        cfg_min: tip("cfg_min"),
        cfg_max: tip("cfg_max"),
        steps: tip("steps"),
        steps_min: tip("steps_min"),
        steps_max: tip("steps_max"),
        sampler: chosen_or_single(&tips(meta), "samplers", "sampler"),
        scheduler: chosen_or_single(&tips(meta), "schedulers", "scheduler"),
        clip_skip: tip("clip_skip"),
        samplers: strings(tips(meta).get("samplers")),
        schedulers: strings(tips(meta).get("schedulers")),
        favorite: meta
            .get("favorite")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        hidden: meta
            .get(HIDDEN_KEY)
            .and_then(Value::as_bool)
            .unwrap_or(false),
        no_civitai: meta
            .get(NO_CIVITAI_KEY)
            .and_then(Value::as_bool)
            .unwrap_or(false),
        preview_nsfw_level: number(meta.get("preview_nsfw_level")).unwrap_or(0) as u32,
        sha256: text(meta, "sha256").to_ascii_lowercase(),
        civitai_model_id: number(civitai.get("modelId")),
        civitai_version_id: number(civitai.get("id")),
        tags: strings(meta.get("tags")),
        has_meta: true,
        broken: false,
    }
}

/// 정보 파일이 없으면 빈 정보다
pub fn load_info(model: &Path) -> Info {
    let file = sidecar(model);
    if !file.is_file() {
        return Info::default();
    }
    match read_object(&file) {
        Ok(object) => read_info(&Value::Object(object)),
        Err(_) => Info {
            has_meta: true,
            broken: true,
            ..Info::default()
        },
    }
}

fn read_object(file: &Path) -> Result<Map<String, Value>> {
    let broken = || msg!("error.model.meta_broken", path = file.display());
    let data = std::fs::read(file).context(msg!("error.file.read", path = file.display()))?;
    match serde_json::from_slice::<Value>(&data).context(broken())? {
        Value::Object(object) => Ok(object),
        _ => fail(broken()),
    }
}

fn is_inside(name: &str) -> bool {
    !name.is_empty()
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

/// 영상 표지의 꼬리(`모델이름.preview.mp4`). LoRA Manager도 이 이름의 영상을 미리보기로 안다
pub const PREVIEW_VIDEO: &str = "preview.mp4";

/// 모델과 이름이 같은 미리보기. webp를 먼저 쓴다
fn preview_of(model: &Path) -> Option<PathBuf> {
    [
        "webp",
        "png",
        "jpg",
        "jpeg",
        "preview.webp",
        "preview.png",
        "preview.jpg",
        "preview.jpeg",
    ]
    .iter()
    .map(|extension| model.with_extension(extension))
    .find(|p| p.is_file())
}

fn walk(folder: &Path, prefix: &str, depth: usize, found: &mut Vec<(String, PathBuf, u64)>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            crate::util::clear_leftover(&entry.path());
            continue;
        }
        let path = entry.path();
        let relative = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}\\{name}")
        };
        // 연결 폴더(정션)도 따라간다
        if path.is_dir() {
            if depth < MAX_DEPTH {
                walk(&path, &relative, depth + 1, found);
            }
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
        {
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            found.push((relative, path, size));
        }
    }
}

/// 한 파일의 현재 상태
pub fn read_file(
    kind: Kind,
    root_folder: &'static str,
    name: String,
    path: PathBuf,
    size: u64,
) -> ModelFile {
    let info = load_info(&path);
    let preview = preview_of(&path);
    let preview_video = Some(path.with_extension(PREVIEW_VIDEO)).filter(|p| p.is_file());
    let modified = std::fs::metadata(&path)
        .and_then(|m| m.created().or_else(|_| m.modified()))
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    ModelFile {
        kind,
        root_folder,
        name,
        path,
        size,
        modified,
        info,
        preview,
        preview_video,
    }
}

/// 모델 폴더의 모델과 LoRA 전부. 이름순
pub fn scan(model_root: &Path) -> Vec<ModelFile> {
    let mut files = Vec::new();
    for kind in [Kind::Checkpoint, Kind::Lora] {
        for root_folder in kind.folders() {
            let mut found = Vec::new();
            walk(&model_root.join(root_folder), "", 0, &mut found);
            files.extend(
                found
                    .into_iter()
                    .map(|(name, path, size)| read_file(kind, root_folder, name, path, size)),
            );
        }
    }
    files.sort_by_cached_key(|f| (f.name.to_lowercase(), f.root_folder));
    files
}

/// 목록 이름에 해당하는 파일
pub fn locate(model_root: &Path, folders: &[&str], name: &str) -> Option<PathBuf> {
    if !is_inside(name) {
        return None;
    }
    folders
        .iter()
        .map(|folder| model_root.join(folder).join(name))
        .find(|p| p.is_file())
}

/// 화면에서 고친 항목. `None`은 건드리지 않는다
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Edit {
    pub custom_name: Option<String>,
    pub notes: Option<String>,
    pub favorite: Option<bool>,
    pub hidden: Option<bool>,
    pub no_civitai: Option<bool>,
    /// 미리보기의 성인 등급(CivitAI 값: 1·2·4·8·16)
    pub nsfw_level: Option<u32>,
    pub trigger_words: Option<Vec<String>>,
    pub tags: Option<Vec<String>>,
    /// `Some(None)`은 권장 강도를 없앤다
    pub strength: Option<Option<f64>>,
    /// 권장 강도의 범위. `Some(None)`은 없앤다
    pub strength_min: Option<Option<f64>>,
    pub strength_max: Option<Option<f64>>,
    pub cfg: Option<Option<f64>>,
    pub cfg_min: Option<Option<f64>>,
    pub cfg_max: Option<Option<f64>>,
    pub steps: Option<Option<f64>>,
    pub steps_min: Option<Option<f64>>,
    pub steps_max: Option<Option<f64>>,
    /// 빈 글은 샘플러 권장을 없앤다
    pub sampler: Option<String>,
    pub scheduler: Option<String>,
    /// 추천 목록. 빈 목록은 지정을 없앤다
    pub samplers: Option<Vec<String>>,
    pub schedulers: Option<Vec<String>>,
    pub clip_skip: Option<Option<f64>>,
}

impl Edit {
    pub fn is_empty(&self) -> bool {
        *self == Edit::default()
    }

    fn apply(&self, meta: &mut Map<String, Value>) {
        if let Some(name) = &self.custom_name {
            match name.trim() {
                "" => drop(meta.remove(CUSTOM_NAME_KEY)),
                name => drop(meta.insert(CUSTOM_NAME_KEY.into(), name.into())),
            }
        }
        if let Some(notes) = &self.notes {
            meta.insert("notes".into(), notes.clone().into());
        }
        if let Some(tags) = &self.tags {
            meta.insert("tags".into(), json!(tags));
        }
        if let Some(favorite) = self.favorite {
            meta.insert("favorite".into(), favorite.into());
        }
        match self.hidden {
            Some(true) => drop(meta.insert(HIDDEN_KEY.into(), true.into())),
            Some(false) => drop(meta.remove(HIDDEN_KEY)),
            None => {}
        }
        match self.no_civitai {
            Some(true) => drop(meta.insert(NO_CIVITAI_KEY.into(), true.into())),
            Some(false) => drop(meta.remove(NO_CIVITAI_KEY)),
            None => {}
        }
        if let Some(level) = self.nsfw_level {
            meta.insert("preview_nsfw_level".into(), level.into());
        }
        if let Some(words) = &self.trigger_words {
            let civitai = meta.entry("civitai").or_insert_with(|| json!({}));
            if !civitai.is_object() {
                *civitai = json!({});
            }
            civitai["trainedWords"] = json!(words);
        }
        let numbers = [
            ("strength", self.strength),
            ("strength_min", self.strength_min),
            ("strength_max", self.strength_max),
            ("cfg", self.cfg),
            ("cfg_min", self.cfg_min),
            ("cfg_max", self.cfg_max),
            ("steps", self.steps),
            ("steps_min", self.steps_min),
            ("steps_max", self.steps_max),
            ("clip_skip", self.clip_skip),
        ];
        if numbers.iter().any(|(_, change)| change.is_some())
            || self.sampler.is_some()
            || self.scheduler.is_some()
            || self.samplers.is_some()
            || self.schedulers.is_some()
        {
            let mut values = tips(&Value::Object(meta.clone()));
            for (key, change) in numbers {
                match change {
                    Some(Some(value)) => {
                        drop(values.insert(key.into(), json!((value * 100.0).round() / 100.0)))
                    }
                    Some(None) => drop(values.remove(key)),
                    None => {}
                }
            }
            for (key, change) in [("sampler", &self.sampler), ("scheduler", &self.scheduler)] {
                match change.as_deref().map(str::trim) {
                    Some("") => drop(values.remove(key)),
                    Some(name) => drop(values.insert(key.into(), name.into())),
                    None => {}
                }
            }
            for (key, change) in [
                ("samplers", &self.samplers),
                ("schedulers", &self.schedulers),
            ] {
                match change {
                    Some(names) if names.is_empty() => drop(values.remove(key)),
                    Some(names) => drop(values.insert(key.into(), json!(names))),
                    None => {}
                }
            }
            meta.insert(
                "usage_tips".into(),
                Value::Object(values).to_string().into(),
            );
        }
    }
}

pub fn backup_path(program_root: &Path, file: &ModelFile) -> PathBuf {
    sidecar(
        &program_root
            .join("data")
            .join("backups")
            .join("model-metadata")
            .join(file.root_folder)
            .join(&file.name),
    )
}

pub(crate) fn hash_model(path: &Path) -> Result<String> {
    let broken = || msg!("error.file.read", path = path.display());
    let mut file = std::fs::File::open(path).context(broken())?;
    let mut hasher = Sha256::new()?;
    let mut buffer = vec![0u8; 4 << 20];
    loop {
        let read = file.read(&mut buffer).context(broken())?;
        if read == 0 {
            return hasher.finish();
        }
        hasher.update(&buffer[..read])?;
    }
}

/// 정보 파일이 없는 모델의 새 내용. LoRA Manager가 요구하는 항목을 모두 넣어야
/// 그 프로그램이 모델을 건너뛰지 않는다.
fn new_object(file: &ModelFile, sha256: String) -> Result<Map<String, Value>> {
    let facts = std::fs::metadata(&file.path)
        .context(msg!("error.file.check", path = file.path.display()))?;
    let modified = facts
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0.0, |d| d.as_secs_f64());
    let stem = file
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let preview = file
        .preview
        .as_ref()
        .map_or_else(String::new, |p| forward(p));
    let mut value = json!({
        "file_name": stem, "model_name": stem, "file_path": forward(&file.path), "size": facts.len(), "modified": modified,
        "sha256": sha256, "base_model": "Unknown", "preview_url": preview, "preview_nsfw_level": 0, "notes": "",
        "from_civitai": true, "civitai": {}, "tags": [], "modelDescription": "", "civitai_deleted": false,
        "favorite": false, "exclude": false, "db_checked": false, "skip_metadata_refresh": false,
        "metadata_source": null, "last_checked_at": 0, "hash_status": "completed"
    });
    match file.kind {
        Kind::Lora => value["usage_tips"] = "{}".into(),
        Kind::Checkpoint => {
            value["sub_type"] = if file.root_folder == "checkpoints" {
                "checkpoint"
            } else {
                "diffusion_model"
            }
            .into();
        }
    }
    match value {
        Value::Object(object) => Ok(object),
        _ => fail("error.model.meta_write"),
    }
}

fn forward(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}

/// 정보 파일을 방금 다시 읽어 `change`만 적용하고 저장한다. 바뀐 것이 없으면 쓰지 않는다.
fn change_meta(
    program_root: &Path,
    file: &ModelFile,
    change: impl FnOnce(&mut Map<String, Value>),
) -> Result<()> {
    // 저장과 조회가 겹치면 나중 것이 앞 것을 지우므로 한 번에 하나만 고친다
    static CHANGING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let target = sidecar(&file.path);
    // 큰 모델은 해시에 오래 걸려 기다리는 동안 잡지 않는다
    let fresh = if target.is_file() {
        None
    } else {
        Some(new_object(file, hash_model(&file.path)?)?)
    };
    let _guard = crate::util::lock(&CHANGING);
    let existed = target.is_file();
    let before = match fresh {
        Some(object) if !existed => object,
        _ => read_object(&target)?,
    };
    let mut after = before.clone();
    change(&mut after);
    if existed && after == before {
        return Ok(());
    }
    let mut windows_lines = false;
    if existed {
        let original =
            std::fs::read(&target).context(msg!("error.file.read", path = target.display()))?;
        windows_lines = original.windows(2).any(|pair| pair == b"\r\n");
        let backup = backup_path(program_root, file);
        if !backup.exists() {
            atomic_write(&backup, &original)?;
        }
    }
    let mut data =
        serde_json::to_string_pretty(&Value::Object(after)).context("error.model.meta_write")?;
    // 원래 파일의 줄바꿈을 따른다 (LoRA Manager는 Windows에서 CRLF로 쓴다). 글 속의 줄바꿈은 JSON이 따로 적는다
    if windows_lines {
        data = data.replace('\n', "\r\n");
    }
    atomic_write(&target, data.as_bytes())
}

/// 해시를 이미 아는, 방금 받은 파일의 정보 파일을 만든다. 있으면 건드리지 않는다
pub fn create_info(file: &ModelFile, sha256: &str, base_model: &str) -> Result<()> {
    let target = sidecar(&file.path);
    if target.exists() {
        return Ok(());
    }
    let mut object = new_object(file, sha256.to_owned())?;
    object.insert("base_model".into(), base_model.into());
    let data =
        serde_json::to_string_pretty(&Value::Object(object)).context("error.model.meta_write")?;
    atomic_write(&target, data.as_bytes())
}

pub fn save(program_root: &Path, file: &ModelFile, edit: &Edit) -> Result<()> {
    if edit.is_empty() {
        return Ok(());
    }
    change_meta(program_root, file, |meta| edit.apply(meta))
}

/// 파일의 SHA256. 정보 파일에 있으면 그 값을 쓴다
pub fn sha256_of(file: &ModelFile) -> Result<String> {
    if file.info.sha256.len() == 64 {
        Ok(file.info.sha256.clone())
    } else {
        hash_model(&file.path)
    }
}

// ── 미리보기 ────────────────────────────────────────────────────────────────

/// 저장하는 미리보기의 가장 긴 변
const PREVIEW_SIDE: u32 = 640;
const MAX_PREVIEW_BYTES: u64 = 30 * 1024 * 1024;
/// 영상 미리보기는 그림보다 크다
const MAX_VIDEO_BYTES: u64 = 80 * 1024 * 1024;

pub(crate) fn encode_webp(data: &[u8], side: u32) -> Result<Vec<u8>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
        .with_guessed_format()
        .context("error.model.preview_format")?;
    reader.limits(crate::util::picture_limits());
    let picture = reader.decode().context("error.model.preview_format")?;
    let picture = if picture.width().max(picture.height()) > side {
        picture.thumbnail(side, side)
    } else {
        picture
    };
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(picture.to_rgba8())
        .write_to(&mut out, image::ImageFormat::WebP)
        .context("error.model.preview_format")?;
    Ok(out.into_inner())
}

/// 그림 하나를 이 모델의 `이름.webp` 미리보기로 저장한다. 전에 있던 webp는 휴지통으로 보낸다.
pub fn set_preview(
    program_root: &Path,
    file: &ModelFile,
    picture: &[u8],
    nsfw_level: u32,
) -> Result<PathBuf> {
    // 바꿀 그림을 먼저 다 만들어야, 읽지 못하는 그림 때문에 옛 미리보기를 잃지 않는다
    let webp = encode_webp(picture, PREVIEW_SIDE)?;
    let target = file.path.with_extension("webp");
    if target.is_file() {
        trash::delete(&target)
            .context(msg!("error.model.preview_trash", path = target.display()))?;
    }
    atomic_write(&target, &webp)?;
    // 그림으로 바꾸면 옛 영상 표지는 치운다(영상 표지는 `set_cover`가 이 뒤에 다시 놓는다)
    let video = file.path.with_extension(PREVIEW_VIDEO);
    if video.is_file() {
        trash::delete(crate::results::plain_path(&video))
            .context(msg!("error.model.preview_trash", path = video.display()))?;
    }
    if sidecar(&file.path).is_file() {
        change_meta(program_root, file, |meta| {
            meta.insert("preview_url".into(), forward(&target).into());
            meta.insert("preview_nsfw_level".into(), nsfw_level.into());
            meta.remove(COVER_KEY);
        })?;
    }
    Ok(target)
}

pub fn set_preview_from(program_root: &Path, file: &ModelFile, source: &Path) -> Result<PathBuf> {
    let size = std::fs::metadata(source)
        .context(msg!("error.file.check", path = source.display()))?
        .len();
    if size > MAX_PREVIEW_BYTES {
        return fail(msg!("error.file.too_big", path = source.display()));
    }
    let data = std::fs::read(source).context(msg!("error.file.read", path = source.display()))?;
    // 사용자가 고른 그림의 등급은 알 수 없어 0(가리지 않음)으로 둔다
    set_preview(program_root, file, &data, 0)
}

// ── CivitAI ─────────────────────────────────────────────────────────────────
// https://developer.civitai.com/site/reference/model-versions (2026-12-01 확인)
// 로그인 없이 쓰는 공개 주소이고, 보내는 것은 파일의 SHA256뿐이다.

const CIVITAI_API: &str = "https://civitai.com/api/v1/model-versions/by-hash/";
const CIVITAI_IMAGES: &str = "https://image.civitai.com/";
const MAX_REPLY: u64 = 8 * 1024 * 1024;

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(std::time::Duration::from_secs(60)))
        .user_agent("PromptAtelier")
        .build()
        .into()
}

/// 따라가도 되는 주소: CivitAI 자신의 https 주소뿐이다. 그림은 `image.civitai.com`에서
/// `blobs-b2.civitai.com`으로 넘겨 주므로, 이것까지는 따라가야 받을 수 있다.
fn trusted(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let plain = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
    plain && (host == "civitai.com" || host.ends_with(".civitai.com"))
}

pub(crate) fn get(url: &str, limit: u64) -> Result<Option<Vec<u8>>> {
    let mut url = url.to_owned();
    // 주소를 넘겨 주는 것은 두 번까지만 따라간다
    for _ in 0..3 {
        let mut response = agent().get(&url).call().context("error.civitai.connect")?;
        let status = response.status().as_u16();
        match status {
            200 => {
                return response
                    .body_mut()
                    .with_config()
                    .limit(limit)
                    .read_to_vec()
                    .context("error.civitai.reply")
                    .map(Some);
            }
            404 => return Ok(None),
            301 | 302 | 303 | 307 | 308 => {
                let next = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default()
                    .to_owned();
                if !trusted(&next) {
                    return fail(msg!("error.civitai.status", status = status));
                }
                url = next;
            }
            _ => return fail(msg!("error.civitai.status", status = status)),
        }
    }
    fail(msg!("error.civitai.status", status = 310))
}

/// 해시로 CivitAI의 정보를 찾는다. 등록되지 않은 파일이면 `None`
pub fn civitai_lookup(sha256: &str) -> Result<Option<Value>> {
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return fail("error.civitai.hash");
    }
    match get(&format!("{CIVITAI_API}{sha256}"), MAX_REPLY)? {
        Some(body) => serde_json::from_slice(&body)
            .context("error.civitai.reply")
            .map(Some),
        None => Ok(None),
    }
}

/// CivitAI에서 지워진 모델까지 보관하는 곳. 해시만 보내고 CivitAI 키는 보내지 않는다
const CIVARCHIVE_API: &str = "https://civarchive.com/api/sha256/";
/// 빈 파일의 해시. CivArchive에는 이 해시로 엉뚱한 파일이 잔뜩 걸려 있어 묻지 않는다
const EMPTY_SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";

/// CivArchive에서 해시로 찾는다. CivitAI by-hash 응답과 같은 모양으로 바꿔 돌려준다. 없으면 `None`
pub fn civarchive_lookup(sha256: &str) -> Result<Option<Value>> {
    if sha256.eq_ignore_ascii_case(EMPTY_SHA256) {
        return Ok(None);
    }
    let mut response = agent()
        .get(format!("{CIVARCHIVE_API}{}", sha256.to_lowercase()))
        .call()
        .context("error.civarchive.connect")?;
    let status = response.status().as_u16();
    if status == 404 {
        return Ok(None);
    }
    if status != 200 {
        return fail(msg!("error.civarchive.status", status = status));
    }
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_REPLY)
        .read_to_vec()
        .context("error.civarchive.reply")?;
    let payload: Value = serde_json::from_slice(&body).context("error.civarchive.reply")?;
    Ok(from_civarchive(&payload))
}

/// CivArchive 응답(`model` 안에 `version`)을 CivitAI 버전 정보의 모양으로 옮긴다
fn from_civarchive(payload: &Value) -> Option<Value> {
    let model = payload.get("model")?;
    let mut version = model.get("version")?.as_object()?.clone();
    let words = match version.remove("trigger") {
        Some(Value::Array(words)) => words,
        Some(Value::String(word)) if !word.trim().is_empty() => vec![word.into()],
        _ => Vec::new(),
    };
    version.insert("trainedWords".into(), words.into());
    if let Some(level) = version.remove("nsfw_level") {
        version.insert("nsfwLevel".into(), level);
    }
    let field = |key: &str| model.get(key).cloned().unwrap_or(Value::Null);
    version.insert(
        "model".into(),
        json!({
            "name": field("name"),
            "type": field("type"),
            "nsfw": model.get("is_nsfw").and_then(Value::as_bool).unwrap_or(false),
            "description": field("description"),
            "tags": model.get("tags").cloned().unwrap_or(json!([])),
        }),
    );
    let creator = model
        .get("creator_username")
        .or_else(|| model.get("username"))
        .and_then(Value::as_str)
        .unwrap_or_default();
    version.insert("creator".into(), json!({"username": creator}));
    version.insert("source".into(), "civarchive".into());
    Some(Value::Object(version))
}

/// CivitAI에 없을 때 다음으로 묻는 곳: CivArchive, 그다음 LoRA Manager의 정보 보관 DB.
/// 찾으면 (정보, LoRA Manager가 쓰는 출처 이름)
fn fallback_lookup(sha256: &str) -> Result<Option<(Value, &'static str)>> {
    if let Some(data) = civarchive_lookup(sha256)? {
        return Ok(Some((data, "civarchive")));
    }
    if let Some(db) = crate::lora_manager::active().and_then(|a| a.archive_db)
        && let Some(data) = crate::lora_manager::archive_lookup(&db, sha256)?
    {
        return Ok(Some((data, "archive_db")));
    }
    Ok(None)
}

/// 받은 정보에서 첫 미리보기 그림의 (주소, 등급). CivitAI의 그림 서버 주소만 받는다
pub fn civitai_preview(data: &Value) -> Option<(String, u32)> {
    data.get("images")?.as_array()?.iter().find_map(|image| {
        let kind = image.get("type").and_then(Value::as_str).unwrap_or("image");
        let url = image.get("url")?.as_str()?;
        (kind == "image" && url.starts_with(CIVITAI_IMAGES)).then(|| {
            (
                url.to_owned(),
                number(image.get("nsfwLevel")).unwrap_or(0) as u32,
            )
        })
    })
}

/// 쉼표로 나뉜 트리거 글에서 쓸 하나: 여러 개이면 첫 번째 것만, 쉼표가 있으면 그 앞 문장만.
fn first_trigger(words: &[String]) -> Option<String> {
    words
        .iter()
        .map(|w| w.split(',').next().unwrap_or_default().trim())
        .find(|w| !w.is_empty())
        .map(str::to_owned)
}

fn words_of(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .collect()
}

/// 글 앞쪽의 숫자 하나와 그 글자 수. 글이 숫자로 시작해야 한다.
fn number_prefix(text: &str) -> Option<(f64, usize)> {
    let end = text
        .char_indices()
        .find(|(_, c)| !(c.is_ascii_digit() || *c == '.'))
        .map_or(text.len(), |(i, _)| i);
    let digits = text[..end].trim_end_matches('.');
    digits
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map(|v| (v, digits.len()))
}

/// 설명 글(HTML)에서 권장 강도와 범위를 찾는다. 「weight 0.7」「strength: 0.6-0.8」「강도 0.8」처럼
/// 이름표 바로 뒤에 숫자가 오는 표현만 본다. 범위이면 강도는 가운데 값이다. 값은 0~2만 받는다.
pub fn strength_from_text(html: &str) -> (Option<f64>, Option<(f64, f64)>) {
    // 태그를 지우고 소문자로 만든다
    let mut text = String::with_capacity(html.len());
    let mut inside = false;
    for c in html.chars() {
        match c {
            '<' => inside = true,
            '>' if inside => {
                inside = false;
                text.push(' ');
            }
            _ if !inside => text.push(c),
            _ => {}
        }
    }
    let text = text
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .to_lowercase();
    // 한국어 이름표(강도, 가중치)는 소스에 한글을 쓰지 않으려고 코드 값으로 적는다
    const LABELS: [&str; 7] = [
        "recommended weight",
        "lora strength",
        "lora weight",
        "weight",
        "strength",
        "\u{AC15}\u{B3C4}",
        "\u{AC00}\u{C911}\u{CE58}",
    ];
    const FILLERS: [&str; 7] = ["of", "at", "around", "about", "is", "between", "from"];
    let mut best: Option<(usize, f64, Option<f64>)> = None;
    for label in LABELS {
        for (at, _) in text.match_indices(label) {
            let mut rest = &text[at + label.len()..];
            // 이름표와 숫자 사이의 기호와 군말은 건너뛴다
            loop {
                let trimmed = rest.trim_start_matches(|c: char| " :=()[]*~\"'@\u{a0}".contains(c));
                match FILLERS.iter().find(|w| {
                    trimmed.starts_with(*w)
                        && !trimmed[w.len()..].starts_with(|c: char| c.is_alphabetic())
                }) {
                    Some(word) => rest = &trimmed[word.len()..],
                    None => {
                        rest = trimmed;
                        break;
                    }
                }
            }
            let Some((first, length)) =
                number_prefix(rest).filter(|(v, _)| (0.0..=2.0).contains(v))
            else {
                continue;
            };
            let after = rest[length..].trim_start();
            // 범위: 0.6-0.8, 0.6~0.8, 0.6 to 0.8
            let tail = after.strip_prefix("to ").or_else(|| {
                after
                    .strip_prefix(['-', '~', '–', '—'])
                    .map(str::trim_start)
            });
            let second = tail
                .and_then(number_prefix)
                .map(|(v, _)| v)
                .filter(|v| (0.0..=3.0).contains(v) && *v >= first);
            if best.as_ref().is_none_or(|(old, ..)| at < *old) {
                best = Some((at, first, second));
            }
        }
    }
    match best {
        Some((_, low, Some(high))) if high > low => (
            Some(((low + high) / 2.0 * 100.0).round() / 100.0),
            Some((low, high)),
        ),
        Some((_, value, _)) => (Some(value), None),
        None => (None, None),
    }
}

/// 받은 정보에서 LoRA의 권장 강도와 범위. 응답에 값이 있으면 그것을 쓰고, 없으면 설명 글에서 찾는다.
/// (CivitAI 공식 문서에는 이 값이 없어서, 응답의 `settings` 안에 있을 때만 쓰는 방어적인 읽기다.)
fn recommended_strength(data: &Value) -> (Option<f64>, Option<(f64, f64)>) {
    let number = |path: &str| {
        data.pointer(path).and_then(|v| {
            v.as_f64()
                .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
        })
    };
    let strength = number("/settings/strength").or_else(|| number("/settings/weight"));
    let range = number("/settings/minStrength")
        .zip(number("/settings/maxStrength"))
        .filter(|(low, high)| low <= high);
    let from_text = data
        .get("description")
        .and_then(Value::as_str)
        .map(strength_from_text)
        .unwrap_or((None, None));
    (strength.or(from_text.0), range.or(from_text.1))
}

/// 비어 있는 항목만 채운다. 사용자나 LoRA Manager가 적은 값은 바꾸지 않는다.
/// LoRA는 트리거를 첫 번째 하나만 쓰고, 권장 강도와 범위도 비어 있을 때 채운다.
fn fill_from_civitai(meta: &mut Map<String, Value>, data: &Value, lora: bool) {
    let unknown = matches!(
        meta.get("base_model")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        "" | "Unknown"
    );
    if let Some(base) = data
        .get("baseModel")
        .and_then(Value::as_str)
        .filter(|_| unknown)
    {
        meta.insert("base_model".into(), base.into());
    }
    let current = meta
        .get("model_name")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    let unnamed = current.is_empty()
        || Some(current.as_str()) == meta.get("file_name").and_then(Value::as_str);
    if let Some(name) = data
        .pointer("/model/name")
        .and_then(Value::as_str)
        .filter(|_| unnamed)
    {
        meta.insert("model_name".into(), name.into());
    }
    let mine = words_of(meta.get("civitai").and_then(|c| c.get("trainedWords")));
    let received = words_of(data.get("trainedWords"));
    let chosen: Option<Value> = if !mine.is_empty() {
        Some(json!(mine))
    } else if lora {
        first_trigger(&received).map(|word| json!([word]))
    } else {
        Some(json!(received))
    };
    if meta.get("civitai").and_then(|c| c.get("id")).is_none() {
        let mut civitai = data.clone();
        if let Some(words) = chosen {
            civitai["trainedWords"] = words;
        }
        meta.insert("civitai".into(), civitai);
        meta.insert("from_civitai".into(), true.into());
    } else if let (true, true, Some(words)) = (lora, mine.is_empty(), chosen) {
        // 이미 받은 정보에 트리거가 비어 있을 때만 채운다
        if let Some(civitai) = meta.get_mut("civitai").and_then(Value::as_object_mut) {
            civitai.insert("trainedWords".into(), words);
        }
    }
    if lora {
        let (strength, range) = recommended_strength(data);
        let mut values = tips(&Value::Object(meta.clone()));
        let before = values.clone();
        if let Some(value) = strength.filter(|_| !values.contains_key("strength")) {
            values.insert("strength".into(), json!((value * 100.0).round() / 100.0));
        }
        if let Some((low, high)) = range.filter(|_| {
            !values.contains_key("strength_min") && !values.contains_key("strength_max")
        }) {
            values.insert("strength_min".into(), json!((low * 100.0).round() / 100.0));
            values.insert("strength_max".into(), json!((high * 100.0).round() / 100.0));
        }
        if values != before {
            meta.insert(
                "usage_tips".into(),
                Value::Object(values).to_string().into(),
            );
        }
    }
}

pub struct Fetched {
    pub found: bool,
    /// 미리보기를 새로 저장했다
    pub preview_saved: bool,
}

/// 받은 정보에서 첫 영상의 (주소, 등급). 그림이 영상뿐인 모델의 미리보기에 쓴다.
pub fn civitai_video(data: &Value) -> Option<(String, u32)> {
    data.get("images")?.as_array()?.iter().find_map(|image| {
        let url = image.get("url")?.as_str()?;
        let is_video = image.get("type").and_then(Value::as_str) == Some("video")
            || url.to_ascii_lowercase().ends_with(".mp4");
        (is_video && url.starts_with(CIVITAI_IMAGES)).then(|| {
            (
                url.to_owned(),
                number(image.get("nsfwLevel")).unwrap_or(0) as u32,
            )
        })
    })
}

/// 사용자가 확인한 뒤에만 부른다. 정보를 채우고, 미리보기가 없으면 첫 그림 하나를 저장한다.
/// 그림이 영상뿐이면 영상을 받아 첫 장면으로 썸네일을 만든다(Windows 내장 해독기).
pub fn civitai_fetch(program_root: &Path, file: &ModelFile) -> Result<Fetched> {
    if sidecar(&file.path).is_file() {
        // 읽지 못하는 정보 파일이면 접속하기 전에 그만둔다
        read_object(&sidecar(&file.path))?;
    }
    let sha256 = sha256_of(file)?;
    if let Some(data) = civitai_lookup(&sha256)? {
        return apply_civitai(program_root, file, &data);
    }
    let Some((data, source)) = fallback_lookup(&sha256)? else {
        // 어디에도 없다. 일괄 받기가 다시 묻지 않도록 표시한다
        change_meta(program_root, file, |meta| {
            meta.insert(NO_CIVITAI_KEY.into(), true.into());
        })?;
        return Ok(Fetched {
            found: false,
            preview_saved: false,
        });
    };
    let fetched = apply_civitai(program_root, file, &data)?;
    // LoRA Manager와 같은 표시를 남겨, 그쪽이 다시 받거나 CivitAI 정보로 오해하지 않게 한다
    change_meta(program_root, file, |meta| {
        meta.insert("metadata_source".into(), source.into());
        meta.insert("civitai_deleted".into(), true.into());
    })?;
    Ok(fetched)
}

/// 이미 받은 CivitAI 응답으로 빈 정보와 미리보기를 채운다
pub(crate) fn apply_civitai(
    program_root: &Path,
    file: &ModelFile,
    data: &Value,
) -> Result<Fetched> {
    let lora = file.kind == Kind::Lora;
    change_meta(program_root, file, |meta| {
        meta.remove(NO_CIVITAI_KEY);
        fill_from_civitai(meta, data, lora)
    })?;
    let info = load_info(&file.path);
    let renamed = save_examples(program_root, &info, data)?;
    if let Some((_, new)) = renamed.iter().find(|(old, _)| *old == info.cover) {
        change_meta(program_root, file, |meta| {
            meta.insert(COVER_KEY.into(), new.clone().into());
        })?;
    }
    let info = load_info(&file.path);
    // 설명은 부가 정보라 받지 못해도 나머지는 남긴다
    if let Some(id) = info.civitai_model_id {
        let _ = fill_from_model(program_root, file, id);
    }
    let mut preview_saved = false;
    if file.preview.is_none()
        && let Some(first) = examples(program_root, &info).first()
    {
        set_cover(program_root, file, &first.name)?;
        preview_saved = true;
    } else if file.preview.is_none() {
        if let Some((url, level)) = civitai_preview(data) {
            if let Some(picture) = get(&url, MAX_PREVIEW_BYTES)? {
                set_preview(program_root, file, &picture, level)?;
                preview_saved = true;
            }
        } else if let Some((url, level)) = civitai_video(data)
            && let Some(video) = get(&url, MAX_VIDEO_BYTES)?
            && let Some(frame) = crate::video::first_frame_of(&video, PREVIEW_SIDE)
        {
            set_preview(program_root, file, &frame, level)?;
            preview_saved = true;
        }
    }
    Ok(Fetched {
        found: true,
        preview_saved,
    })
}

/// 브라우저로 여는 모델 페이지
pub fn civitai_page(info: &Info) -> Option<String> {
    let model = info.civitai_model_id?;
    Some(match info.civitai_version_id {
        Some(version) => format!("https://civitai.com/models/{model}?modelVersionId={version}"),
        None => format!("https://civitai.com/models/{model}"),
    })
}

// ── 예시 그림과 설명 ────────────────────────────────────────────────────────
// 예시는 모델 옆이 아니라 앱의 `data\examples\<sha256>`에 둔다. 모델 옆에 두면 미리보기로 읽힌다.
// LoRA Manager와 함께 쓰면 그 예시 폴더(`<루트>\<sha256>`)를 쓴다. 이름은 LM과 같은 `image_<순서>`.

/// 모델 하나에 받는 예시의 수
const MAX_EXAMPLES: usize = 10;
/// 저장하는 예시의 가장 긴 변
const EXAMPLE_SIDE: u32 = 1024;
/// 예시를 표지로 바꾸기 전의 내 미리보기를 보관하는 이름
const OWN_COVER: &str = "own.webp";
const EXAMPLE_LIST: &str = "list.json";
/// 등급을 아직 모르는 예시(LM이 받은 그림)는 확인할 때까지 성인용으로 본다
const UNKNOWN_LEVEL: u32 = 8;
/// 목록 없이 폴더에서 찾는 예시의 확장자(그림과 영상)
const EXAMPLE_FILES: [&str; 5] = ["webp", "png", "jpg", "jpeg", "mp4"];
const CIVITAI_MODELS: &str = "https://civitai.com/api/v1/models/";
const CIVITAI_VERSIONS: &str = "https://civitai.com/api/v1/model-versions/";

#[derive(Debug, Clone, PartialEq)]
pub struct Example {
    pub name: String,
    pub path: PathBuf,
    pub level: u32,
    /// 이 그림을 만든 생성 정보. 모르면 `None`
    pub recipe: Option<crate::embedded::Recipe>,
    /// 생성 정보를 이미 확인했는가(없다고 확인한 것 포함). 확인하지 않은 그림만 다시 받아 본다
    pub checked: bool,
}

/// 목록 파일의 한 줄
struct Entry {
    name: String,
    level: u32,
    /// `None`은 아직 확인하지 않음, 빈 객체는 확인했으나 정보 없음
    meta: Option<Value>,
}

pub fn examples_dir(program_root: &Path, info: &Info) -> Option<PathBuf> {
    if info.sha256.len() != 64 || !info.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let own = own_examples_root(program_root).join(&info.sha256);
    // 함께 쓰는 폴더가 우선이고, 아직 옮기지 않은 예시는 앱 폴더에서 읽는다
    if let Some(root) = crate::lora_manager::active().and_then(|a| a.example_root) {
        let shared = root.join(info.sha256.to_lowercase());
        if shared.is_dir() || !own.is_dir() {
            return Some(shared);
        }
    }
    Some(own)
}

fn own_examples_root(program_root: &Path) -> PathBuf {
    program_root.join("data").join("examples")
}

/// 예시 이름의 번호(CivitAI 응답에서 그 그림의 순서). `03.webp`·`image_3.jpeg` 모두 읽는다
/// 표지 이름과 예시 이름이 같은 예시를 가리키는가. 표지에는 옛 이름이 남아 있을 수 있다:
/// 옛 첫 장면 그림(`image_3.webp`)을 원본 영상(`image_3.mp4`)으로 바꿔 읽는 동안, 그리고 LM 폴더로 옮기기 전의
/// 이 앱 이름(`03.webp`, LM에서는 `image_3.*`)
pub fn same_example(cover: &str, example: &str) -> bool {
    if cover == example {
        return true;
    }
    let (Some(a), Some(b)) = (example_index(cover), example_index(example)) else {
        return false;
    };
    let video = |name: &str| crate::video::is_video(Path::new(name));
    let legacy = |name: &str| !name.starts_with("image_");
    a == b && (video(cover) != video(example) || legacy(cover) != legacy(example))
}

fn example_index(name: &str) -> Option<usize> {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    stem.strip_prefix("image_").unwrap_or(stem).parse().ok()
}

fn read_examples(folder: &Path) -> Vec<Entry> {
    let Some(listed) = std::fs::read(folder.join(EXAMPLE_LIST))
        .ok()
        .and_then(|data| serde_json::from_slice::<Value>(&data).ok())
        .and_then(|value| value.as_array().cloned())
    else {
        return found_examples(folder);
    };
    listed
        .iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?;
            is_inside(name).then(|| Entry {
                name: video_twin(folder, name).unwrap_or_else(|| name.to_owned()),
                level: number(item.get("level")).unwrap_or(0) as u32,
                meta: item.get("meta").filter(|m| m.is_object()).cloned(),
            })
        })
        .collect()
}

/// 예전에 영상의 첫 장면만 그림으로 저장한 예시(`image_3.webp`) 옆에 같은 순서의 원본 영상(`image_3.mp4`,
/// LoRA Manager가 받은 것 포함)이 있으면 그 영상의 이름
fn video_twin(folder: &Path, name: &str) -> Option<String> {
    if crate::video::is_video(Path::new(name)) {
        return None;
    }
    let video = format!("image_{}.mp4", example_index(name)?);
    folder.join(&video).is_file().then_some(video)
}

/// 목록 파일이 없는 폴더(LoRA Manager가 받은 그림)의 예시. 번호순이고 생성 정보는 아직 모른다
fn found_examples(folder: &Path) -> Vec<Entry> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut found: Vec<(usize, Entry)> = entries
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| {
            name.rsplit_once('.')
                .is_some_and(|(_, ext)| EXAMPLE_FILES.contains(&ext.to_ascii_lowercase().as_str()))
        })
        .filter_map(|name| {
            let index = example_index(&name)?;
            Some((
                index,
                Entry {
                    name,
                    level: UNKNOWN_LEVEL,
                    meta: None,
                },
            ))
        })
        .collect();
    found.sort_by_key(|(index, _)| *index);
    found.into_iter().map(|(_, entry)| entry).collect()
}

/// 함께 쓰는 예시 폴더에 받기를 마쳤다고 적는다. 적지 않으면 LoRA Manager가 다시 받으려 한다
fn mark_examples_done(folder: &Path, count: usize) {
    let Some(root) = crate::lora_manager::active().and_then(|a| a.example_root) else {
        return;
    };
    if folder.starts_with(&root) && count > 0 {
        let made = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0.0, |d| d.as_secs_f64());
        let note = json!({"version": 1, "media": count, "completed_at": made});
        let _ = atomic_write(
            &folder.join(crate::lora_manager::EXAMPLE_MARKER),
            note.to_string().as_bytes(),
        );
    }
}

/// 앱 폴더(`data\examples`)의 예시를 LoRA Manager의 예시 폴더로 옮긴다. 이름은 LM과 같은 `image_<순서>`로
/// 바꾸고, LM이 이미 받은 같은 순서의 그림은 그대로 둔다. 옮긴 뒤 앱 폴더의 것은 휴지통으로 보낸다.
/// 표지로 쓰던 예시는 정보 파일의 이름도 따라 고친다. 옮긴 모델 수를 돌려준다.
pub fn move_examples(program_root: &Path, root: &Path, models: &[ModelFile]) -> Result<usize> {
    let own = own_examples_root(program_root);
    let Ok(entries) = std::fs::read_dir(&own) else {
        return Ok(0);
    };
    let folders: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    let mut moved = 0;
    for folder in folders {
        let Some(sha) = folder
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit()))
            .map(str::to_lowercase)
        else {
            continue;
        };
        let target = root.join(&sha);
        std::fs::create_dir_all(&target)
            .context(msg!("error.file.check", path = target.display()))?;
        let mut list = read_examples(&target);
        let mut renamed = Vec::new();
        for mut entry in read_examples(&folder) {
            let name = if entry.name == OWN_COVER {
                OWN_COVER.to_owned()
            } else if let Some(index) = example_index(&entry.name) {
                // LM이 같은 순서의 그림을 이미 받았으면 그것을 쓰고, 표지 이름만 그쪽으로 옮긴다
                if let Some(there) = list.iter().find(|e| example_index(&e.name) == Some(index)) {
                    renamed.push((entry.name.clone(), there.name.clone()));
                    continue;
                }
                let extension = entry.name.rsplit_once('.').map_or("webp", |(_, e)| e);
                format!("image_{index}.{extension}")
            } else {
                continue;
            };
            if target.join(&name).exists() {
                continue;
            }
            std::fs::copy(folder.join(&entry.name), target.join(&name))
                .context(msg!("error.file.read", path = entry.name))?;
            renamed.push((entry.name.clone(), name.clone()));
            entry.name = name;
            list.push(entry);
        }
        list.sort_by_key(|e| (e.name != OWN_COVER, example_index(&e.name)));
        write_examples(&target, &list)?;
        let pictures = list.iter().filter(|e| e.name != OWN_COVER).count();
        if pictures > 0 {
            let note = json!({"version": 1, "media": pictures, "completed_at": 0});
            atomic_write(
                &target.join(crate::lora_manager::EXAMPLE_MARKER),
                note.to_string().as_bytes(),
            )?;
        }
        for file in models
            .iter()
            .filter(|f| f.info.sha256.eq_ignore_ascii_case(&sha))
        {
            if let Some((_, new)) = renamed.iter().find(|(old, _)| *old == file.info.cover) {
                change_meta(program_root, file, |meta| {
                    meta.insert(COVER_KEY.into(), new.clone().into());
                })?;
            }
        }
        trash::delete(crate::results::plain_path(&folder)).context("error.trash.send")?;
        moved += 1;
    }
    Ok(moved)
}

fn write_examples(folder: &Path, list: &[Entry]) -> Result<()> {
    let value: Vec<Value> = list
        .iter()
        .map(|entry| match &entry.meta {
            Some(meta) => json!({"name": entry.name, "level": entry.level, "meta": meta}),
            None => json!({"name": entry.name, "level": entry.level}),
        })
        .collect();
    let data = serde_json::to_vec_pretty(&value).context("error.model.meta_write")?;
    atomic_write(&folder.join(EXAMPLE_LIST), &data)
}

/// CivitAI 그림 정보(`meta`)에서 쓸 것만 추린다. 아무것도 없으면 빈 객체(확인했으나 정보 없음)
fn example_meta(image: &Value) -> Value {
    let Some(meta) = image.get("meta").and_then(Value::as_object) else {
        return json!({});
    };
    let text = |key: &str| {
        meta.get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    let mut out = Map::new();
    for (to, from) in [
        ("prompt", "prompt"),
        ("negative", "negativePrompt"),
        ("sampler", "sampler"),
        ("scheduler", "scheduler"),
    ] {
        if let Some(value) = text(from) {
            out.insert(to.into(), value.into());
        }
    }
    for (to, from) in [
        ("steps", "steps"),
        ("seed", "seed"),
        ("clip_skip", "clipSkip"),
    ] {
        if let Some(value) = number(meta.get(from)) {
            out.insert(to.into(), value.into());
        }
    }
    if let Some(cfg) = meta.get("cfgScale").and_then(|v| {
        v.as_f64()
            .or_else(|| v.as_str().and_then(|s| s.parse().ok()))
    }) {
        out.insert("cfg".into(), cfg.into());
    }
    // 크기는 "832x1216" 꼴의 글이거나 그림 자체의 너비·높이
    let size = text("Size").and_then(|size| {
        let (w, h) = size.split_once(['x', 'X'])?;
        Some((w.trim().parse::<u64>().ok()?, h.trim().parse::<u64>().ok()?))
    });
    let size = size.or_else(|| Some((number(image.get("width"))?, number(image.get("height"))?)));
    if let Some((width, height)) = size {
        out.insert("width".into(), width.into());
        out.insert("height".into(), height.into());
    }
    Value::Object(out)
}

fn recipe_of(meta: &Value) -> Option<crate::embedded::Recipe> {
    let text = |key: &str| {
        meta.get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .filter(|t| !t.is_empty())
    };
    let recipe = crate::embedded::Recipe {
        positive: text("prompt").unwrap_or_default(),
        negative: text("negative").unwrap_or_default(),
        width: number(meta.get("width")).map(|v| v as u32),
        height: number(meta.get("height")).map(|v| v as u32),
        steps: number(meta.get("steps")).map(|v| v as u32),
        cfg: meta.get("cfg").and_then(Value::as_f64),
        sampler: text("sampler"),
        scheduler: text("scheduler"),
        seed: number(meta.get("seed")),
        clip_skip: meta.get("clip_skip").and_then(Value::as_i64),
        ..Default::default()
    };
    (recipe != crate::embedded::Recipe::default()).then_some(recipe)
}

pub fn examples(program_root: &Path, info: &Info) -> Vec<Example> {
    let Some(folder) = examples_dir(program_root, info) else {
        return Vec::new();
    };
    read_examples(&folder)
        .into_iter()
        .map(|entry| Example {
            path: folder.join(&entry.name),
            recipe: entry.meta.as_ref().and_then(recipe_of),
            checked: entry.meta.is_some(),
            name: entry.name,
            level: entry.level,
        })
        .filter(|e| e.path.is_file())
        .collect()
}

/// 받은 응답의 예시를 저장한다. 그림은 webp로 줄이고 영상은 mp4 원본 그대로 둔다. 하나가 실패해도 나머지는 받는다.
/// 이름을 바꾼 예시의 (옛 이름, 새 이름)을 돌려준다(표지 이름을 따라 고칠 때 쓴다).
fn save_examples(program_root: &Path, info: &Info, data: &Value) -> Result<Vec<(String, String)>> {
    let Some(folder) = examples_dir(program_root, info) else {
        return Ok(Vec::new());
    };
    let mut list = read_examples(&folder);
    let images = data.get("images").and_then(Value::as_array);
    if list.iter().any(|entry| entry.name != OWN_COVER) {
        // 이미 받은 그림은 다시 받지 않고, 생성 정보만 채운다
        fill_example_meta(&mut list, images);
        let renamed = restore_videos(&folder, &mut list, images)?;
        write_examples(&folder, &list)?;
        return Ok(renamed);
    }
    for (index, image) in images.into_iter().flatten().take(MAX_EXAMPLES).enumerate() {
        let Some(name) = download_example(&folder, index, image)? else {
            continue;
        };
        list.push(Entry {
            name,
            level: number(image.get("nsfwLevel")).unwrap_or(0) as u32,
            meta: Some(example_meta(image)),
        });
    }
    if list.is_empty() {
        return Ok(Vec::new());
    }
    mark_examples_done(&folder, list.len());
    write_examples(&folder, &list)?;
    Ok(Vec::new())
}

/// CivitAI 응답의 그림 하나가 영상인가
fn is_video_image(image: &Value) -> bool {
    image.get("type").and_then(Value::as_str) == Some("video")
        || image
            .get("url")
            .and_then(Value::as_str)
            .is_some_and(|url| url.to_ascii_lowercase().ends_with(".mp4"))
}

/// 예시 하나를 받아 `image_<순서>`로 저장하고 그 이름을 돌려준다. 받지 못했거나 읽을 수 없는 형식이면 `None`
fn download_example(folder: &Path, index: usize, image: &Value) -> Result<Option<String>> {
    let Some(url) = image
        .get("url")
        .and_then(Value::as_str)
        .filter(|u| u.starts_with(CIVITAI_IMAGES))
    else {
        return Ok(None);
    };
    let video = is_video_image(image);
    let limit = if video {
        MAX_VIDEO_BYTES
    } else {
        MAX_PREVIEW_BYTES
    };
    let Ok(Some(bytes)) = get(url, limit) else {
        return Ok(None);
    };
    // 영상은 주소가 아니라 내용으로 mp4인지 본다(다른 형식은 Windows가 풀지 못할 수 있다)
    let (name, content) = if video {
        if !crate::video::is_mp4(&bytes) {
            return Ok(None);
        }
        (format!("image_{index}.mp4"), bytes)
    } else {
        let Ok(webp) = encode_webp(&bytes, EXAMPLE_SIDE) else {
            return Ok(None);
        };
        (format!("image_{index}.webp"), webp)
    };
    std::fs::create_dir_all(folder).context(msg!("error.file.check", path = folder.display()))?;
    atomic_write(&folder.join(&name), &content)?;
    Ok(Some(name))
}

/// 예전에는 영상의 첫 장면만 그림으로 저장했다. 같은 순서가 영상인 예시는 원본 영상을 받아 바꾸고 옛 그림은 휴지통으로 보낸다
fn restore_videos(
    folder: &Path,
    list: &mut [Entry],
    images: Option<&Vec<Value>>,
) -> Result<Vec<(String, String)>> {
    let Some(images) = images else {
        return Ok(Vec::new());
    };
    let mut renamed = Vec::new();
    for entry in list.iter_mut() {
        if entry.name == OWN_COVER {
            continue;
        }
        if crate::video::is_video(Path::new(&entry.name)) {
            // 원본 영상이 이미 있어 목록에서 바꿔 읽은 예시: 남은 첫 장면 그림을 치운다
            if let Some(index) = example_index(&entry.name) {
                for picture in ["webp", "png", "jpg", "jpeg"] {
                    let old = format!("image_{index}.{picture}");
                    if folder.join(&old).is_file() {
                        let _ = trash::delete(crate::results::plain_path(&folder.join(&old)));
                        renamed.push((old, entry.name.clone()));
                    }
                }
            }
            continue;
        }
        let Some((index, image)) = example_index(&entry.name)
            .and_then(|at| images.get(at).map(|image| (at, image)))
            .filter(|(_, image)| is_video_image(image))
        else {
            continue;
        };
        let Some(name) = download_example(folder, index, image)? else {
            continue;
        };
        let old = std::mem::replace(&mut entry.name, name.clone());
        let _ = trash::delete(crate::results::plain_path(&folder.join(&old)));
        renamed.push((old, name));
    }
    Ok(renamed)
}

/// 예시 파일 이름(`NN.webp`)의 번호는 CivitAI 응답에서 그 그림의 순서다
fn fill_example_meta(list: &mut [Entry], images: Option<&Vec<Value>>) {
    let Some(images) = images else { return };
    for entry in list
        .iter_mut()
        .filter(|e| e.meta.is_none() && e.name != OWN_COVER)
    {
        let image = example_index(&entry.name).and_then(|at| images.get(at));
        if let Some(level) = image.and_then(|i| number(i.get("nsfwLevel"))) {
            entry.level = level as u32;
        }
        entry.meta = Some(image.map_or_else(|| json!({}), example_meta));
    }
}

/// 생성 정보가 없는 예시가 있으면, 그 모델 버전의 그림 정보만 한 번 받아 채운다(그림은 다시 받지 않는다).
/// 정보를 받지 못하면 아무것도 바꾸지 않아 다음에 다시 시도한다.
pub fn refresh_example_meta(program_root: &Path, file: &ModelFile) -> Result<()> {
    let info = load_info(&file.path);
    let (Some(folder), Some(version)) =
        (examples_dir(program_root, &info), info.civitai_version_id)
    else {
        return Ok(());
    };
    let mut list = read_examples(&folder);
    if !list.iter().any(|e| e.meta.is_none() && e.name != OWN_COVER) {
        return Ok(());
    }
    let Some(body) = get(&format!("{CIVITAI_VERSIONS}{version}"), MAX_REPLY)? else {
        return Ok(());
    };
    let data: Value = serde_json::from_slice(&body).context("error.civitai.reply")?;
    fill_example_meta(&mut list, data.get("images").and_then(Value::as_array));
    write_examples(&folder, &list)
}

/// 예시 하나의 성인 등급을 사용자가 정한다. 표지로 쓰는 예시면 표지의 등급도 같이 바꾼다.
/// 목록 파일이 없던 폴더(LoRA Manager가 받은 그림)는 이때 목록을 만든다.
pub fn set_example_level(
    program_root: &Path,
    file: &ModelFile,
    example: &str,
    level: u32,
) -> Result<()> {
    let info = load_info(&file.path);
    let Some(folder) = examples_dir(program_root, &info) else {
        return Ok(());
    };
    let mut list = read_examples(&folder);
    let Some(entry) = list.iter_mut().find(|entry| entry.name == example) else {
        return Ok(());
    };
    entry.level = level;
    write_examples(&folder, &list)?;
    if same_example(&info.cover, example) {
        change_meta(program_root, file, |meta| {
            meta.insert("preview_nsfw_level".into(), level.into());
        })?;
    }
    Ok(())
}

/// 예시 하나를 표지(미리보기)로 쓴다. 지금 표지가 직접 고른 그림이면 예시 목록에 남겨 되돌릴 수 있게 한다.
pub fn set_cover(program_root: &Path, file: &ModelFile, example: &str) -> Result<()> {
    let info = load_info(&file.path);
    let folder = examples_dir(program_root, &info);
    let (Some(folder), true) = (folder, is_inside(example)) else {
        return fail("error.model.preview_format");
    };
    let mut list = read_examples(&folder);
    let level = list
        .iter()
        .find(|entry| entry.name == example)
        .map_or(0, |entry| entry.level);
    // 영상 예시는 첫 장면을 표지로 쓴다
    let picture = if crate::video::is_video(Path::new(example)) {
        let Some(frame) = crate::video::first_frame(&folder.join(example), PREVIEW_SIDE) else {
            return fail(msg!("error.file.read", path = example));
        };
        let mut png = Vec::new();
        frame
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .context(msg!("error.file.read", path = example))?;
        png
    } else {
        std::fs::read(folder.join(example)).context(msg!("error.file.read", path = example))?
    };
    let current = file.path.with_extension("webp");
    if info.cover.is_empty() && current.is_file() && example != OWN_COVER {
        std::fs::copy(&current, folder.join(OWN_COVER))
            .context(msg!("error.file.read", path = current.display()))?;
        list.retain(|entry| entry.name != OWN_COVER);
        list.insert(
            0,
            Entry {
                name: OWN_COVER.to_owned(),
                level: info.preview_nsfw_level,
                // 내가 고른 그림에는 생성 정보를 받을 곳이 없다
                meta: Some(json!({})),
            },
        );
        write_examples(&folder, &list)?;
    }
    set_preview(program_root, file, &picture, level)?;
    // 영상 예시는 첫 장면 그림과 함께 원본 영상도 표지로 둔다(상세창에서 되풀이 재생, 카드는 가리킬 때 재생)
    if crate::video::is_video(Path::new(example)) {
        let video = file.path.with_extension(PREVIEW_VIDEO);
        std::fs::copy(folder.join(example), &video)
            .context(msg!("error.file.read", path = example))?;
    }
    change_meta(program_root, file, |meta| {
        meta.insert("preview_url".into(), forward(&current).into());
        meta.insert("preview_nsfw_level".into(), level.into());
        meta.insert(COVER_KEY.into(), example.into());
    })
}

/// HTML 설명을 글만 남긴다. 문단·목록은 줄바꿈이 된다.
pub fn plain_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut tag: Option<String> = None;
    for c in html.chars() {
        match (&mut tag, c) {
            (None, '<') => tag = Some(String::new()),
            (None, _) => text.push(c),
            (Some(name), '>') => {
                let name = name.trim_start_matches('/').to_ascii_lowercase();
                let name = name.split([' ', '/']).next().unwrap_or_default();
                if matches!(
                    name,
                    "p" | "br" | "li" | "div" | "tr" | "h1" | "h2" | "h3" | "h4" | "ul" | "ol"
                ) {
                    text.push('\n');
                }
                tag = None;
            }
            (Some(name), _) => name.push(c),
        }
    }
    let text = text
        .replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let mut lines: Vec<&str> = Vec::new();
    for line in text.lines().map(str::trim) {
        if !line.is_empty() || lines.last().is_some_and(|l| !l.is_empty()) {
            lines.push(line);
        }
    }
    lines.join("\n").trim().to_owned()
}

/// (이 버전의 설명, 모델 설명). 상세창을 열 때만 읽는다.
pub fn descriptions(model: &Path) -> (String, String) {
    let Ok(meta) = read_object(&sidecar(model)) else {
        return Default::default();
    };
    let read =
        |value: Option<&Value>| plain_text(value.and_then(Value::as_str).unwrap_or_default());
    (
        read(meta.get("civitai").and_then(|c| c.get("description"))),
        read(meta.get("modelDescription")),
    )
}

/// 모델 설명과 만든 사람은 해시 조회에 없어 모델 번호로 한 번 더 묻는다. 비어 있을 때만 채운다.
fn fill_from_model(program_root: &Path, file: &ModelFile, id: u64) -> Result<()> {
    let Some(body) = get(&format!("{CIVITAI_MODELS}{id}"), MAX_REPLY)? else {
        return Ok(());
    };
    let model: Value = serde_json::from_slice(&body).context("error.civitai.reply")?;
    change_meta(program_root, file, |meta| {
        let empty = meta
            .get("modelDescription")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .is_empty();
        if let Some(text) = model.get("description").and_then(Value::as_str)
            && empty
        {
            meta.insert("modelDescription".into(), text.into());
        }
        if let Some(creator) = model.get("creator")
            && let Some(civitai) = meta.get_mut("civitai").and_then(Value::as_object_mut)
            && !civitai.contains_key("creator")
        {
            civitai.insert("creator".into(), creator.clone());
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 시험마다 새로 만든 임시 폴더. 시험이 끝나면 이 폴더만 지운다
    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
            let path =
                std::env::temp_dir().join(format!("prompt-atelier-test-modelinfo-{tail:08x}"));
            std::fs::create_dir_all(path.join("models/loras/Krea2")).unwrap();
            Folder(path)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn lora(folder: &Folder, meta: Option<&str>) -> ModelFile {
        let path = folder.0.join("models/loras/Krea2/style.v1.0.safetensors");
        std::fs::write(&path, b"abc").unwrap();
        if let Some(meta) = meta {
            std::fs::write(sidecar(&path), meta).unwrap();
        }
        let files = scan(&folder.0.join("models"));
        assert_eq!(files.len(), 1);
        files.into_iter().next().unwrap()
    }

    const META: &str = r#"{"file_name":"style.v1.0","model_name":"Maker Name","base_model":"Krea 2","sha256":"AB",
        "civitai":{"id":"22","modelId":11,"trainedWords":["one"],"other":1},"usage_tips":"{\"clip_strength\": 0.5}",
        "future_key":{"deep":[1,2]},"modified":1795872740.928809,"favorite":false}"#;

    #[test]
    fn chosen_samplers_are_saved_and_the_first_one_is_the_recommendation() {
        let mut meta: Map<String, Value> =
            serde_json::from_value(json!({"usage_tips": "{\"sampler\": \"euler\"}"})).unwrap();
        Edit {
            samplers: Some(vec!["er_sde".into(), "euler_ancestral".into()]),
            ..Edit::default()
        }
        .apply(&mut meta);
        let info = read_info(&Value::Object(meta.clone()));
        assert_eq!(info.sampler, "er_sde");
        assert_eq!(info.samplers, ["er_sde", "euler_ancestral"]);
        Edit {
            clip_skip: Some(Some(-1.0)),
            ..Edit::default()
        }
        .apply(&mut meta);
        assert_eq!(
            read_info(&Value::Object(meta.clone())).clip_skip,
            Some(-1.0)
        );
        // 지정을 모두 빼면 원래의 하나짜리 값으로 돌아간다
        Edit {
            samplers: Some(Vec::new()),
            ..Edit::default()
        }
        .apply(&mut meta);
        let info = read_info(&Value::Object(meta));
        assert_eq!(info.sampler, "euler");
        assert!(info.samplers.is_empty());
    }

    #[test]
    fn editing_changes_only_the_edited_keys_and_keeps_a_backup() {
        let folder = Folder::new();
        let file = lora(&folder, Some(META));
        assert_eq!(file.name, r"Krea2\style.v1.0.safetensors");
        assert_eq!(file.folder(), "Krea2");
        assert_eq!(
            (
                file.info.base_model.as_str(),
                file.info.civitai_version_id,
                file.info.strength
            ),
            ("Krea 2", Some(22), None)
        );
        let edit = Edit {
            custom_name: Some(" 내 이름 ".into()),
            strength: Some(Some(0.756)),
            trigger_words: Some(vec!["two".into()]),
            ..Edit::default()
        };
        save(&folder.0, &file, &edit).unwrap();
        let after: Value =
            serde_json::from_slice(&std::fs::read(sidecar(&file.path)).unwrap()).unwrap();
        let before: Value = serde_json::from_str(META).unwrap();
        assert_eq!(after[CUSTOM_NAME_KEY], "내 이름");
        assert_eq!(after["civitai"]["trainedWords"], json!(["two"]));
        assert_eq!(after["civitai"]["other"], 1);
        let tips: Value = serde_json::from_str(after["usage_tips"].as_str().unwrap()).unwrap();
        assert_eq!(tips, json!({"clip_strength": 0.5, "strength": 0.76}));
        for key in [
            "file_name",
            "model_name",
            "base_model",
            "sha256",
            "future_key",
            "modified",
            "favorite",
        ] {
            assert_eq!(after[key], before[key], "{key}");
        }
        assert_eq!(
            std::fs::read_to_string(backup_path(&folder.0, &file)).unwrap(),
            META
        );

        // 두 번째 저장에도 처음의 원본이 남고, 지운 이름은 키가 없어진다
        save(
            &folder.0,
            &file,
            &Edit {
                custom_name: Some(String::new()),
                ..Edit::default()
            },
        )
        .unwrap();
        let after: Value =
            serde_json::from_slice(&std::fs::read(sidecar(&file.path)).unwrap()).unwrap();
        assert!(after.get(CUSTOM_NAME_KEY).is_none());
        assert_eq!(
            std::fs::read_to_string(backup_path(&folder.0, &file)).unwrap(),
            META
        );
    }

    #[test]
    fn saving_keeps_the_line_endings_and_leaves_the_rest_byte_for_byte() {
        let folder = Folder::new();
        let meta = "{\r\n  \"notes\": \"a\\nb\",\r\n  \"favorite\": false,\r\n  \"model_name\": \"M\"\r\n}";
        let file = lora(&folder, Some(meta));
        save(
            &folder.0,
            &file,
            &Edit {
                favorite: Some(true),
                ..Edit::default()
            },
        )
        .unwrap();
        let saved = std::fs::read_to_string(sidecar(&file.path)).unwrap();
        assert_eq!(saved, meta.replace("false", "true"));
    }

    #[test]
    fn the_skip_mark_is_kept_until_the_user_clears_it() {
        let folder = Folder::new();
        let file = lora(&folder, Some("{\"model_name\": \"M\"}"));
        let mark = |no_civitai| Edit {
            no_civitai: Some(no_civitai),
            ..Edit::default()
        };
        save(&folder.0, &file, &mark(true)).unwrap();
        assert!(load_info(&file.path).no_civitai);
        save(&folder.0, &file, &mark(false)).unwrap();
        assert!(!load_info(&file.path).no_civitai);
    }

    #[test]
    fn changes_saved_at_the_same_time_are_all_kept() {
        let folder = Folder::new();
        let file = lora(&folder, None);
        let edits = [
            Edit {
                favorite: Some(true),
                ..Edit::default()
            },
            Edit {
                notes: Some("memo".into()),
                ..Edit::default()
            },
            Edit {
                custom_name: Some("name".into()),
                ..Edit::default()
            },
            Edit {
                tags: Some(vec!["tag".into()]),
                ..Edit::default()
            },
        ];
        std::thread::scope(|scope| {
            for edit in &edits {
                scope.spawn(|| save(&folder.0, &file, edit).unwrap());
            }
        });
        let saved = Value::Object(read_object(&sidecar(&file.path)).unwrap()).to_string();
        for part in ["\"favorite\":true", "\"memo\"", "\"name\"", "\"tag\""] {
            assert!(saved.contains(part), "{part} {saved}");
        }
    }

    #[test]
    fn a_broken_metadata_file_is_never_overwritten() {
        let folder = Folder::new();
        let file = lora(&folder, Some("{ not json"));
        assert!(file.info.broken);
        let error = save(
            &folder.0,
            &file,
            &Edit {
                favorite: Some(true),
                ..Edit::default()
            },
        )
        .unwrap_err();
        assert!(error.is("error.model.meta_broken"));
        assert_eq!(
            std::fs::read_to_string(sidecar(&file.path)).unwrap(),
            "{ not json"
        );
    }

    #[test]
    fn a_new_metadata_file_has_every_key_the_lora_manager_requires() {
        let folder = Folder::new();
        let file = lora(&folder, None);
        assert!(!file.info.has_meta);
        save(
            &folder.0,
            &file,
            &Edit {
                favorite: Some(true),
                ..Edit::default()
            },
        )
        .unwrap();
        let meta: Value =
            serde_json::from_slice(&std::fs::read(sidecar(&file.path)).unwrap()).unwrap();
        for key in [
            "file_name",
            "model_name",
            "file_path",
            "size",
            "modified",
            "sha256",
            "base_model",
            "preview_url",
            "usage_tips",
        ] {
            assert!(meta.get(key).is_some(), "{key}");
        }
        assert_eq!(
            meta["sha256"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(meta["favorite"], true);
        assert!(!meta["file_path"].as_str().unwrap().contains('\\'));
    }

    #[test]
    fn only_civitai_https_addresses_are_followed() {
        assert!(trusted(
            "https://blobs-b2.civitai.com/file/blobs-managed-public/ABC"
        ));
        assert!(trusted("https://civitai.com/api/x?y=1"));
        for bad in [
            "http://civitai.com/a",
            "https://evil.com/civitai.com",
            "https://civitai.com.evil.com/a",
            "https://user@civitai.com/a",
            "https://civitai.com:444/a",
            "https://notcivitai.com/a",
            "//civitai.com/a",
            "",
        ] {
            assert!(!trusted(bad), "{bad}");
        }
    }

    #[test]
    fn civitai_data_fills_only_empty_values() {
        let data = json!({"id": 5, "modelId": 6, "baseModel": "Anima", "model": {"name": "From Site"}, "trainedWords": ["site"],
            "images": [{"type": "video", "url": "https://image.civitai.com/v.mp4"},
                {"url": "https://elsewhere.example/x.png"},
                {"type": "image", "url": "https://image.civitai.com/a.png", "nsfwLevel": 4}]});
        assert_eq!(
            civitai_preview(&data),
            Some(("https://image.civitai.com/a.png".into(), 4))
        );
        let mut meta = json!({"file_name": "a", "model_name": "a", "base_model": "Unknown", "civitai": {"trainedWords": ["mine"]}});
        fill_from_civitai(meta.as_object_mut().unwrap(), &data, false);
        assert_eq!(
            (&meta["base_model"], &meta["model_name"]),
            (&json!("Anima"), &json!("From Site"))
        );
        assert_eq!(meta["civitai"]["trainedWords"], json!(["mine"]));
        assert_eq!(meta["civitai"]["id"], 5);
        let mut kept = json!({"file_name": "a", "model_name": "Mine", "base_model": "Pony", "civitai": {"id": 1}});
        let original = kept.clone();
        fill_from_civitai(kept.as_object_mut().unwrap(), &data, false);
        assert_eq!(kept, original);
        assert!(civitai_lookup("not-a-hash").is_err());
    }

    #[test]
    fn a_preview_is_saved_as_webp_beside_the_model() {
        let folder = Folder::new();
        let file = lora(&folder, Some(META));
        let mut png = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(1200, 600)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        assert!(set_preview(&folder.0, &file, b"not a picture", 0).is_err());
        let saved = set_preview(&folder.0, &file, png.get_ref(), 4).unwrap();
        assert_eq!(saved, file.path.with_extension("webp"));
        assert_eq!(image::image_dimensions(&saved).unwrap(), (640, 320));
        let info = load_info(&file.path);
        assert_eq!(info.preview_nsfw_level, 4);
    }

    #[test]
    fn a_lora_keeps_only_the_first_trigger_and_fills_empty_strength() {
        let data = json!({"id": 5, "baseModel": "Anima", "trainedWords": ["first one, second part", "other"],
            "description": "<p>Use LoRA weight 0.6 - 0.8 for best results</p>"});
        // 새 정보: 첫 단어의 쉼표 앞만, 설명 글의 범위에서 강도와 범위
        let mut meta = json!({"file_name": "a", "model_name": "a", "base_model": "Unknown"});
        fill_from_civitai(meta.as_object_mut().unwrap(), &data, true);
        assert_eq!(meta["civitai"]["trainedWords"], json!(["first one"]));
        let tips: Value = serde_json::from_str(meta["usage_tips"].as_str().unwrap()).unwrap();
        assert_eq!(
            (
                tips["strength"].as_f64(),
                tips["strength_min"].as_f64(),
                tips["strength_max"].as_f64()
            ),
            (Some(0.7), Some(0.6), Some(0.8))
        );
        // 이미 받은 정보에 트리거가 비어 있으면 채우고, 직접 적은 강도는 건드리지 않는다
        let mut again =
            json!({"civitai": {"id": 5, "trainedWords": []}, "usage_tips": "{\"strength\": 1.1}"});
        fill_from_civitai(again.as_object_mut().unwrap(), &data, true);
        assert_eq!(again["civitai"]["trainedWords"], json!(["first one"]));
        let tips: Value = serde_json::from_str(again["usage_tips"].as_str().unwrap()).unwrap();
        assert_eq!(tips["strength"].as_f64(), Some(1.1));
        // 직접 적은 트리거도 바꾸지 않는다. 체크포인트는 트리거를 통째로 둔다
        let mut mine = json!({"civitai": {"id": 5, "trainedWords": ["mine"]}});
        fill_from_civitai(mine.as_object_mut().unwrap(), &data, true);
        assert_eq!(mine["civitai"]["trainedWords"], json!(["mine"]));
        let mut checkpoint = json!({"file_name": "a"});
        fill_from_civitai(checkpoint.as_object_mut().unwrap(), &data, false);
        assert_eq!(
            checkpoint["civitai"]["trainedWords"],
            json!(["first one, second part", "other"])
        );
        assert!(checkpoint.get("usage_tips").is_none());
    }

    #[test]
    fn strength_is_read_from_description_text_only_when_labeled() {
        assert_eq!(
            strength_from_text("Recommended weight: 0.8"),
            (Some(0.8), None)
        );
        assert_eq!(
            strength_from_text("<b>Strength</b> of 0.5~0.9"),
            (Some(0.7), Some((0.5, 0.9)))
        );
        assert_eq!(
            strength_from_text("강도 0.75 로 쓰세요"),
            (Some(0.75), None)
        );
        // 이름표가 없는 숫자나 범위 밖의 값은 무시한다
        assert_eq!(
            strength_from_text("Trained on 1024 images at 0.0001 rate"),
            (None, None)
        );
        assert_eq!(strength_from_text("weight 1024"), (None, None));
        assert_eq!(strength_from_text(""), (None, None));
    }

    #[test]
    fn checkpoint_recommendations_are_saved_and_judged() {
        let mut meta = json!({"civitai": {"id": 5}});
        Edit {
            cfg: Some(Some(4.5)),
            cfg_min: Some(Some(3.0)),
            cfg_max: Some(Some(6.0)),
            steps: Some(Some(28.0)),
            sampler: Some("euler".into()),
            ..Edit::default()
        }
        .apply(meta.as_object_mut().unwrap());
        let info = read_info(&meta);
        assert_eq!((info.cfg, info.steps), (Some(4.5), Some(28.0)));
        assert_eq!(info.sampler, "euler");
        assert!(!info.cfg_outside(5.0) && info.cfg_outside(7.0) && info.cfg_outside(2.0));
        // 범위를 적지 않은 항목은 벗어나지 않는다
        assert!(!info.steps_outside(200.0));
        Edit {
            sampler: Some(String::new()),
            ..Edit::default()
        }
        .apply(meta.as_object_mut().unwrap());
        assert_eq!(read_info(&meta).sampler, "");
    }

    #[test]
    fn recommendations_are_guessed_from_example_settings() {
        let example = |cfg: f64, steps: u32, sampler: &str| Example {
            name: String::new(),
            path: PathBuf::new(),
            level: 0,
            recipe: Some(crate::embedded::Recipe {
                cfg: Some(cfg),
                steps: Some(steps),
                sampler: Some(sampler.into()),
                ..Default::default()
            }),
            checked: true,
        };
        let guess = guess_recommended(&[
            example(4.0, 20, "euler"),
            example(7.0, 30, "dpmpp_2m"),
            example(5.0, 28, "dpmpp_2m"),
        ]);
        assert_eq!(
            (guess.cfg, guess.cfg_min, guess.cfg_max),
            (Some(5.0), Some(4.0), Some(7.0))
        );
        assert_eq!(
            (guess.steps, guess.steps_min, guess.steps_max),
            (Some(28.0), Some(20.0), Some(30.0))
        );
        assert_eq!(guess.sampler, "dpmpp_2m");
        assert!(guess.scheduler.is_empty());
        // 직접 적은 값은 덮이지 않고, 적지 않은 칸만 하나씩 채운다(권장값만 적어도 범위는 추론값)
        let own = Info {
            cfg: Some(3.0),
            ..Info::default()
        };
        let filled = own.filled(&guess);
        assert_eq!(
            (filled.cfg, filled.cfg_max, filled.steps),
            (Some(3.0), Some(7.0), Some(28.0))
        );
        assert_eq!(filled.sampler, "dpmpp_2m");
    }

    #[test]
    fn a_strength_range_is_saved_and_read_back() {
        let folder = Folder::new();
        let file = lora(&folder, Some(META));
        save(
            &folder.0,
            &file,
            &Edit {
                strength_min: Some(Some(0.4)),
                strength_max: Some(Some(1.2)),
                ..Edit::default()
            },
        )
        .unwrap();
        let info = load_info(&file.path);
        assert_eq!(
            (info.strength_min, info.strength_max),
            (Some(0.4), Some(1.2))
        );
    }

    #[test]
    fn the_first_video_is_found_when_a_model_has_no_picture() {
        let data = json!({"images": [{"type": "video", "url": "https://image.civitai.com/v.mp4", "nsfwLevel": 2},
            {"type": "video", "url": "https://elsewhere.example/w.mp4"}]});
        assert_eq!(civitai_preview(&data), None);
        assert_eq!(
            civitai_video(&data),
            Some(("https://image.civitai.com/v.mp4".into(), 2))
        );
    }

    #[test]
    fn windows_decodes_a_video_and_loops_it() {
        // 시험 영상은 ffmpeg로 만든다. ffmpeg가 없는 PC에서는 건너뛴다(앱은 ffmpeg를 쓰지 않는다)
        let folder = Folder::new();
        let video = folder.0.join("clip.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args([
                "-y",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=1:size=96x64:rate=4",
                "-pix_fmt",
                "yuv420p",
            ])
            .arg(&video)
            .status()
            .is_ok_and(|s| s.success());
        if !made {
            return;
        }
        let bytes = std::fs::read(&video).unwrap();
        assert!(crate::video::is_mp4(&bytes) && crate::video::is_video(&video));
        let frame = crate::video::first_frame_of(&bytes, 1024).expect("첫 장면");
        let frame = image::load_from_memory(&frame).unwrap();
        assert_eq!((frame.width(), frame.height()), (96, 64));
        // testsrc의 왼쪽 위는 흰 띠가 아니라 색이 있는 칸이다: 알파는 늘 255
        assert_eq!(frame.to_rgba8().get_pixel(0, 0)[3], 255);
        let mut reader = crate::video::Reader::open(&video, 48).expect("영상 열기");
        let mut stamps = Vec::new();
        while let Some((picture, at)) = reader.next_frame() {
            assert_eq!((picture.width(), picture.height()), (48, 32));
            stamps.push(at);
        }
        assert_eq!(stamps.len(), 4);
        assert!(stamps.windows(2).all(|w| w[1] > w[0]));
        assert!(reader.rewind());
        let (_, again) = reader.next_frame().expect("되감은 첫 장면");
        assert!(again < stamps[1]);
        // 폭이 16의 배수가 아닌 영상: 해독기 버퍼는 정렬되어 더 넓다. 보이는 영역만 바르게 옮겨야 한다
        let odd = folder.0.join("odd.mp4");
        let made = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("color=c=red:size=90x134:rate=4:duration=1")
            .args(["-pix_fmt", "yuv420p"])
            .arg(&odd)
            .status()
            .is_ok_and(|s| s.success());
        assert!(made);
        let mut reader = crate::video::Reader::open(&odd, 1024).expect("영상 열기");
        let (picture, _) = reader.next_frame().expect("첫 장면");
        assert_eq!((picture.width(), picture.height()), (90, 134));
        // 줄 길이를 잘못 읽으면 줄마다 어긋나 다른 색이 섞인다
        for (x, y) in [(0, 0), (89, 0), (45, 67), (0, 133), (89, 133)] {
            let [r, g, b, _] = picture.get_pixel(x, y).0;
            assert!(r > 200 && g < 60 && b < 60, "({x},{y}) = {r},{g},{b}");
        }
    }

    #[test]
    fn a_video_cover_keeps_the_video_until_a_picture_replaces_it() {
        let folder = Folder::new();
        let sha = "ef".repeat(32);
        let file = lora(&folder, Some(&format!(r#"{{"sha256":"{sha}"}}"#)));
        let examples = folder.0.join("data").join("examples").join(&sha);
        std::fs::create_dir_all(&examples).unwrap();
        let made = std::process::Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=1:size=64x96:rate=4")
            .args(["-pix_fmt", "yuv420p"])
            .arg(examples.join("image_0.mp4"))
            .status()
            .is_ok_and(|s| s.success());
        if !made {
            return;
        }
        let picture = image::RgbaImage::from_pixel(8, 8, image::Rgba([9, 9, 9, 255]));
        picture.save(examples.join("image_1.png")).unwrap();
        set_cover(&folder.0, &file, "image_0.mp4").unwrap();
        let file = scan(&folder.0.join("models")).remove(0);
        assert!(file.preview.is_some());
        assert_eq!(
            file.preview_video.as_deref(),
            Some(file.path.with_extension(PREVIEW_VIDEO).as_path())
        );
        set_cover(&folder.0, &file, "image_1.png").unwrap();
        let file = scan(&folder.0.join("models")).remove(0);
        assert!(file.preview.is_some() && file.preview_video.is_none());
    }

    #[test]
    fn example_meta_keeps_only_what_the_editor_can_use() {
        let image = json!({
            "width": 1024, "height": 1536,
            "meta": {"prompt": " a cat ", "negativePrompt": "bad", "steps": 28,
                     "cfgScale": "7.5", "sampler": "Euler a", "seed": 42,
                     "Size": "832x1216", "Model hash": "abc"}
        });
        let recipe = recipe_of(&example_meta(&image)).expect("정보가 있다");
        assert_eq!(
            (recipe.positive.as_str(), recipe.negative.as_str()),
            ("a cat", "bad")
        );
        assert_eq!((recipe.width, recipe.height), (Some(832), Some(1216)));
        assert_eq!(
            (recipe.steps, recipe.cfg, recipe.seed),
            (Some(28), Some(7.5), Some(42))
        );
        assert_eq!(recipe.sampler.as_deref(), Some("Euler a"));
        // 정보가 없으면 빈 객체(확인했으나 없음)이고, 이것으로는 보낼 것이 없다
        let empty = example_meta(&json!({"meta": null}));
        assert_eq!(empty, json!({}));
        assert!(recipe_of(&empty).is_none());
    }

    #[test]
    fn civarchive_replies_take_the_civitai_shape() {
        let payload = json!({"model": {
            "name": "M", "type": "LORA", "is_nsfw": true, "description": "d", "tags": ["t"],
            "creator_username": "maker",
            "version": {"id": 7, "modelId": 3, "baseModel": "SDXL 1.0", "trigger": "word", "nsfw_level": 4, "images": []}
        }});
        let version = from_civarchive(&payload).unwrap();
        assert_eq!(version["trainedWords"], json!(["word"]));
        assert_eq!(version["nsfwLevel"], json!(4));
        assert_eq!(version["model"]["name"], json!("M"));
        assert_eq!(version["creator"]["username"], json!("maker"));
        assert_eq!(version["source"], json!("civarchive"));
        assert!(from_civarchive(&json!({"model": {"name": "no version"}})).is_none());
    }

    #[test]
    fn example_numbers_read_both_names() {
        assert_eq!(example_index("03.webp"), Some(3));
        assert_eq!(example_index("image_12.jpeg"), Some(12));
        assert_eq!(example_index("own.webp"), None);
    }

    #[test]
    #[ignore = "CivArchive에 실제로 묻는다"]
    fn civarchive_finds_a_real_model() {
        let found =
            civarchive_lookup("71a5094d678cd6328a5791a1ce65463c8f0d6098c85834e714a1004d7258e981")
                .unwrap()
                .unwrap();
        assert_eq!(found["baseModel"], json!("SDXL 1.0"));
        assert!(civarchive_lookup(EMPTY_SHA256).unwrap().is_none());
    }

    #[test]
    #[ignore = "옮긴 뒤 임시 폴더를 휴지통으로 보낸다"]
    fn examples_move_into_the_lm_folder_with_its_names() {
        let base = std::env::temp_dir().join(format!("pa-move-examples-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let sha = "AB".repeat(32);
        let own = base.join("data").join("examples").join(&sha);
        std::fs::create_dir_all(&own).unwrap();
        for name in ["00.webp", "01.webp", "own.webp"] {
            std::fs::write(own.join(name), name).unwrap();
        }
        let list = json!([{"name": "own.webp", "level": 1, "meta": {}},
            {"name": "00.webp", "level": 1, "meta": {"prompt": "p"}}, {"name": "01.webp", "level": 8}]);
        std::fs::write(own.join(EXAMPLE_LIST), list.to_string()).unwrap();
        // LM이 이미 받은 1번 그림은 남긴다
        let target = base.join("lm").join(sha.to_lowercase());
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("image_1.jpeg"), "lm").unwrap();
        let moved = move_examples(&base, &base.join("lm"), &[]).unwrap();
        assert_eq!(moved, 1);
        assert!(!own.exists());
        let names: Vec<String> = read_examples(&target).into_iter().map(|e| e.name).collect();
        assert_eq!(names, ["own.webp", "image_0.webp", "image_1.jpeg"]);
        assert_eq!(
            std::fs::read_to_string(target.join("image_1.jpeg")).unwrap(),
            "lm"
        );
        assert!(target.join(crate::lora_manager::EXAMPLE_MARKER).is_file());
        let _ = std::fs::remove_dir_all(base);
    }

    #[test]
    fn an_example_rating_is_saved_and_follows_the_cover() {
        let folder = Folder::new();
        let sha = "ab".repeat(32);
        let meta =
            format!(r#"{{"sha256":"{sha}","{COVER_KEY}":"image_1.mp4","preview_nsfw_level":1}}"#);
        let file = lora(&folder, Some(&meta));
        let examples = folder.0.join("data").join("examples").join(&sha);
        std::fs::create_dir_all(&examples).unwrap();
        for name in ["image_0.webp", "image_1.mp4"] {
            std::fs::write(examples.join(name), b"x").unwrap();
        }
        // 목록 파일이 없는 폴더(LoRA Manager가 받은 것)도 등급을 정하면 목록이 생긴다
        set_example_level(&folder.0, &file, "image_0.webp", 2).unwrap();
        let info = load_info(&file.path);
        let levels: Vec<(String, u32)> = examples_of(&folder.0, &info);
        assert_eq!(
            levels,
            vec![
                ("image_0.webp".into(), 2),
                ("image_1.mp4".into(), UNKNOWN_LEVEL)
            ]
        );
        assert_eq!(info.preview_nsfw_level, 1);
        // 표지로 쓰는 예시면 표지의 등급도 바뀐다
        set_example_level(&folder.0, &file, "image_1.mp4", 16).unwrap();
        let info = load_info(&file.path);
        assert_eq!(examples_of(&folder.0, &info)[1].1, 16);
        assert_eq!(info.preview_nsfw_level, 16);
    }

    #[test]
    fn an_original_video_replaces_its_old_first_frame() {
        let folder = Folder::new();
        let sha = "cd".repeat(32);
        let file = lora(&folder, Some(&format!(r#"{{"sha256":"{sha}"}}"#)));
        let examples = folder.0.join("data").join("examples").join(&sha);
        std::fs::create_dir_all(&examples).unwrap();
        for name in ["image_0.webp", "image_0.mp4", "image_1.webp"] {
            std::fs::write(examples.join(name), b"x").unwrap();
        }
        let list =
            json!([{"name": "image_0.webp", "level": 4}, {"name": "image_1.webp", "level": 1}]);
        std::fs::write(examples.join(EXAMPLE_LIST), list.to_string()).unwrap();
        let info = load_info(&file.path);
        assert_eq!(
            examples_of(&folder.0, &info),
            vec![("image_0.mp4".into(), 4), ("image_1.webp".into(), 1)]
        );
        // 표지에 옛 이름이 남아 있어도 바꿔 읽은 영상의 등급을 고치면 목록과 표지 등급이 함께 바뀐다
        change_meta(&folder.0, &file, |meta| {
            meta.insert(COVER_KEY.into(), "image_0.webp".into());
        })
        .unwrap();
        set_example_level(&folder.0, &file, "image_0.mp4", 16).unwrap();
        let info = load_info(&file.path);
        assert_eq!(examples_of(&folder.0, &info)[0], ("image_0.mp4".into(), 16));
        let meta: Value =
            serde_json::from_slice(&std::fs::read(sidecar(&file.path)).unwrap()).unwrap();
        assert_eq!(meta["preview_nsfw_level"], 16);
        assert!(same_example("image_0.webp", "image_0.mp4"));
        assert!(same_example("00.webp", "image_0.jpeg") && same_example("03.webp", "image_3.mp4"));
        assert!(!same_example("00.webp", "01.webp") && !same_example("own.webp", "image_0.webp"));
        assert!(!same_example("image_0.webp", "image_0.jpeg"));
        assert!(!same_example("image_0.webp", "image_1.mp4"));
    }

    fn examples_of(root: &Path, info: &Info) -> Vec<(String, u32)> {
        examples(root, info)
            .into_iter()
            .map(|e| (e.name, e.level))
            .collect()
    }

    #[test]
    fn missing_recommendations_take_the_family_defaults_one_field_at_a_time() {
        let info = Info {
            base_model: "Anima".into(),
            steps: Some(40.0),
            ..Info::default()
        };
        let guess = Guess {
            cfg: Some(4.2),
            ..Guess::default()
        };
        let edit = family_fill(&info, &guess);
        // 적은 값과 추론한 값은 그대로, 나머지만 계열 기본값
        assert_eq!(edit.steps, None);
        assert_eq!(edit.cfg, None);
        assert_eq!(edit.steps_min, Some(Some(30.0)));
        assert_eq!(edit.cfg_max, Some(Some(5.0)));
        assert_eq!(edit.sampler.as_deref(), Some("er_sde"));
        // 칸마다 따로 채우므로 스텝만 적어도 범위가 비지 않는다
        let shown = info.filled(&guess.or(&family_defaults(&info.base_model)));
        assert_eq!(
            (shown.steps, shown.steps_min, shown.steps_max, shown.cfg),
            (Some(40.0), Some(30.0), Some(50.0), Some(4.2))
        );
        // 표기가 달라도 같은 계열, 모르는 계열은 SDXL
        assert_eq!(family_defaults("krea2").steps, Some(52.0));
        assert_eq!(family_defaults("Krea 2 Turbo").cfg, Some(1.0));
        assert_eq!(family_defaults("Other"), family_defaults("SDXL 1.0"));
        let full = Info {
            base_model: "Pony".into(),
            ..info.filled(&family_defaults("Pony"))
        };
        assert!(family_fill(&full, &Guess::default()).is_empty());
    }
}
