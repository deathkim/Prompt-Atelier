//! Ollama로 그림을 분석해 작품의 첫 초안을 만든다. 시험으로 정한 설정을 그대로 쓴다.

use crate::cli_engine::{Cli, Login};
use crate::comfy::Local;
use crate::config::{AnalysisBackend, Config};
use crate::model::*;
use crate::profile::Profile;
use crate::progress::encode_base64;
use crate::results::{logical_path, make_thumbnail};
use crate::store::Library;
use crate::util::{now_iso, sha256_bytes, sha256_file};
use crate::{Context, Error, Result, fail, msg, t};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 모델에 보내는 그림의 긴 변
const MAX_SIDE: u32 = 1536;
/// 밝기 경계. 시험 그림 12장에서 정했다(평균 휘도 0~255).
const DARK_BELOW: f64 = 60.0;
const BRIGHT_ABOVE: f64 = 115.0;

pub fn installed_models(config: &Config) -> Result<Vec<String>> {
    let reply = Local::new(&config.ollama_url)?
        .with_timeout(Duration::from_secs(10))
        .get("/api/tags")?;
    Ok(reply["models"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m["name"].as_str().map(str::to_owned))
        .collect())
}

// ───────────── 그림 ─────────────

pub struct Measured {
    pub width: u32,
    pub height: u32,
    pub orientation: &'static str,
    pub brightness: &'static str,
    pub mean_luma: u8,
}

pub fn measure(picture: &image::DynamicImage) -> Measured {
    let (width, height) = (picture.width(), picture.height());
    let gray = picture.to_luma8();
    let mean = gray.pixels().map(|p| u64::from(p.0[0])).sum::<u64>() as f64
        / f64::from(width.max(1))
        / f64::from(height.max(1));
    let ratio = f64::from(width) / f64::from(height.max(1));
    Measured {
        width,
        height,
        orientation: if (ratio - 1.0).abs() < 0.05 {
            "square"
        } else if ratio > 1.0 {
            "landscape"
        } else {
            "portrait"
        },
        brightness: if mean < DARK_BELOW {
            "dark"
        } else if mean > BRIGHT_ABOVE {
            "bright"
        } else {
            "medium"
        },
        mean_luma: mean.round() as u8,
    }
}

fn open_picture(path: &Path) -> Result<image::DynamicImage> {
    let mut reader = image::ImageReader::open(path)
        .context("error.image.open")?
        .with_guessed_format()
        .context("error.image.format")?;
    reader.limits(crate::util::picture_limits());
    reader.decode().context("error.image.unsupported")
}

fn to_png(picture: &image::DynamicImage) -> Result<Vec<u8>> {
    let small = if picture.width().max(picture.height()) > MAX_SIDE {
        picture.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Lanczos3)
    } else {
        picture.clone()
    };
    let mut data = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(small.to_rgb8())
        .write_to(&mut data, image::ImageFormat::Png)
        .context("error.image.convert")?;
    Ok(data.into_inner())
}

/// 원본 비율을 지키며 약 1메가픽셀, 16의 배수.
/// 두 크기의 가로세로 비율이 1% 안에서 같은지
fn same_ratio(a: (u32, u32), b: (u32, u32)) -> bool {
    let ratio = |(w, h): (u32, u32)| f64::from(w) / f64::from(h.max(1));
    (ratio(a) / ratio(b) - 1.0).abs() < 0.01
}

pub fn size_like(width: u32, height: u32) -> (u32, u32) {
    let scale = (1024.0 * 1024.0 / (f64::from(width) * f64::from(height))).sqrt();
    let round = |v: u32| (((f64::from(v) * scale / 16.0).round() as u32) * 16).clamp(256, 2048);
    (round(width), round(height))
}

// ───────────── 결과 해석 ─────────────

/// 앞뒤의 설명이나 코드 표시를 빼고 JSON 객체를 꺼낸다.
pub fn parse_object(raw: &str) -> Option<serde_json::Map<String, Value>> {
    let start = raw.find('{')?;
    let end = raw.rfind('}')?;
    serde_json::from_str::<Value>(raw.get(start..=end)?)
        .ok()?
        .as_object()
        .cloned()
}

/// `her left`, `his right`처럼 해부학 기준의 좌우 표현이 있는지.
pub fn has_side_words(text: &str) -> bool {
    let words: Vec<String> = text
        .split(|c: char| !c.is_ascii_alphabetic())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect();
    words.windows(2).any(|w| {
        ["her", "his", "their", "its"].contains(&w[0].as_str())
            && ["left", "right"].contains(&w[1].as_str())
    })
}

pub fn has_repetition(text: &str) -> bool {
    let mut seen = std::collections::HashMap::new();
    text.split([',', '.'])
        .map(|p| p.trim().to_lowercase())
        .filter(|p| p.split_whitespace().count() >= 3)
        .any(|p| {
            let count = seen.entry(p).or_insert(0u32);
            *count += 1;
            *count >= 3
        })
}

fn label(table: &[(&str, &'static str)], value: Option<&str>) -> Option<&'static str> {
    table
        .iter()
        .find(|(k, _)| Some(*k) == value)
        .map(|(_, v)| *v)
}

fn join(parts: &[Option<&str>]) -> String {
    parts
        .iter()
        .flatten()
        .filter(|p| !p.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(", ")
}

/// 선택 상자 값으로 만든 구도 문장. 자동으로 적용하지 않는다(재생성 시험에서 나빠진 사례가 있었다).
pub fn composition_text(controls: &Extra, orientation: &str) -> String {
    let get = |key: &str| controls.get(key).and_then(Value::as_str);
    let shot = label(
        &[
            ("close_up", "close-up"),
            ("chest_up", "chest-up shot"),
            ("waist_up", "waist-up shot"),
            ("knees_up", "knees-up shot"),
            ("full_body", "full shot showing the whole main subject"),
            ("wide_scene", "wide shot of the whole scene"),
        ],
        get("shot_size"),
    );
    let view = label(
        &[
            ("front", "front view"),
            ("three_quarter", "three-quarter view"),
            ("side", "side view"),
            ("back", "back view"),
        ],
        get("view_angle"),
    );
    let height = label(
        &[
            ("low", "low camera angle"),
            ("eye_level", "eye-level camera"),
            ("high", "high angle looking down"),
        ],
        get("camera_height"),
    );
    let position = get("subject_position").map(|p| format!("main subject in the {p} of the frame"));
    let depth = label(
        &[
            (
                "strongly_blurred",
                "blurred background with shallow depth of field",
            ),
            ("plain_flat", "plain single-color backdrop"),
            ("sharp", "background details kept readable"),
            ("slightly_soft", "background details kept readable"),
        ],
        get("background_detail"),
    );
    let orientation = format!("{orientation} orientation");
    join(&[
        shot,
        view,
        height,
        position.as_deref(),
        depth,
        Some(&orientation),
    ])
}

pub fn lighting_text(controls: &Extra, brightness: &str, mood: &str) -> String {
    let get = |key: &str| controls.get(key).and_then(Value::as_str);
    let key = match brightness {
        "dark" => "dark low-key image",
        "bright" => "bright high-key image",
        _ => "medium-key image",
    };
    let temperature = get("color_temperature").map(|v| format!("{v} color temperature"));
    let contrast = get("contrast").map(|v| format!("{v} contrast"));
    let direction = get("light_direction").map(|v| {
        if v == "even" {
            "even lighting".to_owned()
        } else {
            format!("light from the {v}")
        }
    });
    let rim = controls
        .get("rim_light")
        .and_then(Value::as_bool)
        .unwrap_or(false)
        .then_some("bright rim light outlining the subject");
    join(&[
        Some(key),
        temperature.as_deref(),
        contrast.as_deref(),
        direction.as_deref(),
        rim,
        Some(mood.trim().trim_end_matches('.')),
    ])
}

pub fn style_text(controls: &Extra, notes: &str) -> String {
    let get = |key: &str| controls.get(key).and_then(Value::as_str);
    let medium = label(
        &[
            ("photograph", "a photograph"),
            ("anime_illustration", "an anime illustration"),
            ("cartoon_illustration", "a cartoon illustration"),
            ("painting", "a painting"),
            ("3d_render", "a 3D render"),
            ("pixel_art", "pixel art"),
            ("mixed_media", "a mixed-media picture"),
        ],
        get("medium"),
    );
    let outline = label(
        &[
            ("none", "no drawn outlines"),
            ("thin", "thin line work"),
            ("bold", "bold outlines"),
        ],
        get("outline"),
    );
    let coloring = label(
        &[
            ("photographic", "natural photographic tones"),
            ("flat", "flat color fills"),
            ("cel_shading", "cel shading with hard shadow edges"),
            ("soft_gradient", "soft gradient shading"),
            ("brush_strokes", "visible brush strokes"),
            ("watercolor", "watercolor washes"),
            ("pixel_blocks", "square pixel blocks"),
        ],
        get("coloring"),
    );
    join(&[
        medium,
        outline,
        coloring,
        Some(notes.trim().trim_end_matches('.')),
    ])
}

const CONTROL_KEYS: [&str; 12] = [
    "medium",
    "outline",
    "coloring",
    "shot_size",
    "view_angle",
    "camera_height",
    "subject_position",
    "background_detail",
    "color_temperature",
    "contrast",
    "light_direction",
    "rim_light",
];

// ───────────── 분석 ─────────────

/// 저장하는 경고. 화면은 `code`로 그때의 언어로 보여 주고, 모르는 코드면 `message`를 쓴다.
fn warning(code: &str, block: Option<&str>, detail: Option<String>) -> Value {
    let message = crate::i18n::text(&format!("warning.{code}"), &[]);
    json!({"code": code, "block": block, "message": message, "detail": detail})
}

/// 분석 지시문(`resources\prompts`). 고친 이력과 옛 판은 `docs\prompts`에 있고, 실행 기록에는 내용의 해시가 남는다
const OBSERVE_PROMPT: &str = "observe.txt";
const STYLE_PROMPT: &str = "style.txt";
const STYLE_SCHEMA: &str = "style_schema.json";
/// 「태그 참고」를 켰을 때 첫 번째 지시문 뒤에 붙이는 글. `{tags}` 자리에 태그가 들어간다
const TAGS_PROMPT: &str = "tags.txt";
/// 그림을 파일로만 받는 agy에게 먼저 읽으라고 알리는 글
const CLI_READ_PROMPT: &str = "cli_read.txt";
/// claude의 긴 기본 시스템 지시문(코딩 도우미) 대신 넣는 글
const CLI_ROLE_PROMPT: &str = "cli_role.txt";

pub(crate) fn read_instruction(root: &Path, relative: &str) -> Result<(String, String)> {
    crate::results::check_relative(relative)?;
    let path = crate::paths::resources(root).join("prompts").join(relative);
    let bytes =
        std::fs::read(&path).context(msg!("error.analysis.instruction", path = path.display()))?;
    let text = String::from_utf8(bytes.clone()).context("error.analysis.encoding")?;
    Ok((text.trim().to_owned(), sha256_bytes(&bytes)?))
}

/// 첫 번째 분석이 돌려줄 항목. 블록 순서와 같다.
const OBSERVE_KEYS: [&str; 5] = [
    "subject_action",
    "background_mood",
    "composition_camera",
    "lighting_color",
    "style_medium",
];

/// Azure의 첫 번째 분석에 요구하는 형식
fn observe_schema() -> Value {
    let properties: serde_json::Map<String, Value> = OBSERVE_KEYS
        .iter()
        .map(|k| ((*k).to_owned(), json!({"type": "string"})))
        .collect();
    json!({"type": "object", "properties": properties, "required": OBSERVE_KEYS})
}

/// 답의 글과, 설정과 다를 수 있는 실제로 쓰인 모델
fn chat(
    root: &Path,
    config: &Config,
    prompt: &str,
    png: &[u8],
    options: &Value,
    format: Option<&Value>,
) -> Result<(String, Option<String>)> {
    let image = encode_base64(png);
    // Ollama 밖에는 표본 추출 설정을 보내지 않고, 형식은 두 분석 모두 정해 준다
    let schema = || format.cloned().unwrap_or_else(observe_schema);
    match config.analysis_backend {
        AnalysisBackend::Ollama => {}
        AnalysisBackend::Azure => {
            return crate::azure::chat(config, prompt, Some(&image), &schema())
                .map(|text| (text, None));
        }
        AnalysisBackend::ChatGpt | AnalysisBackend::Claude | AnalysisBackend::Gemini => {
            let Some(cli) = Cli::of(config.analysis_backend) else {
                return fail("error.analysis.no_text");
            };
            let (read_note, _) = read_instruction(root, CLI_READ_PROMPT)?;
            let (role, _) = read_instruction(root, CLI_ROLE_PROMPT)?;
            let schema = crate::azure::strict(&schema());
            let reply = crate::cli_engine::chat(
                cli,
                config,
                prompt,
                Some(png),
                &schema,
                &read_note,
                &role,
                crate::cli_engine::LIMIT,
            )?;
            return Ok((reply.text, Some(reply.model).filter(|m| !m.is_empty())));
        }
        // 태그 모델만 쓰는 분석은 말로 묻지 않는다(`tags_only`)
        AnalysisBackend::Wd14 => return fail("error.analysis.no_text"),
    }
    let client = Local::new(&config.ollama_url)?.with_timeout(Duration::from_secs(900));
    let mut body = json!({
        "model": config.analysis_model, "stream": false, "think": false,
        "keep_alive": format!("{}m", config.analysis_keep_minutes), "options": options,
        "messages": [{"role": "user", "content": prompt, "images": [image]}],
    });
    if let Some(schema) = format {
        body["format"] = schema.clone();
    }
    let reply = client.post("/api/chat", &body)?;
    match reply["message"]["content"].as_str() {
        Some(text) => Ok((text.to_owned(), None)),
        None => fail("error.analysis.no_text"),
    }
}

pub struct Analysis {
    pub observed: serde_json::Map<String, Value>,
    pub content_run: Value,
    pub style_run: Value,
    pub controls: Extra,
    pub style_values: Option<serde_json::Map<String, Value>>,
    pub warnings: Vec<Value>,
}

fn run_record(
    config: &Config,
    file: &str,
    hash: &str,
    options: &Value,
    (raw, used): (&str, Option<String>),
) -> Value {
    let cli = |name: &'static str, chosen: &str| (name, chosen.to_owned(), json!({}));
    let (backend, model, options) = match config.analysis_backend {
        AnalysisBackend::Ollama => ("ollama", config.analysis_model.clone(), options.clone()),
        AnalysisBackend::Azure => (
            "azure",
            config.azure_deployment.clone(),
            json!({"max_completion_tokens": crate::azure::MAX_TOKENS}),
        ),
        AnalysisBackend::ChatGpt => cli("chatgpt", &config.codex_model),
        AnalysisBackend::Claude => cli("claude", &config.claude_model),
        AnalysisBackend::Gemini => cli("gemini", &config.agy_model),
        AnalysisBackend::Wd14 => cli("wd14", &config.tagger_model),
    };
    let model = used.unwrap_or(model);
    json!({"backend": backend, "model": model, "instruction_file": file, "instruction_sha256": hash,
        "options": options, "analyzed_at": now_iso(), "raw": raw})
}

/// 분석을 시작할 수 있을 만큼 갖춰졌는지. `cli`는 고른 구독 CLI의 로그인 확인 결과(아직 모르면 없음)
pub fn ready(config: &Config, azure_key: bool, cli: Option<Login>) -> bool {
    match config.analysis_backend {
        AnalysisBackend::Ollama => true,
        AnalysisBackend::Wd14 => {
            !crate::tagger::installed(&crate::tagger::folder(config)).is_empty()
        }
        AnalysisBackend::Azure => crate::azure::configured(config, azure_key),
        AnalysisBackend::ChatGpt | AnalysisBackend::Claude | AnalysisBackend::Gemini => {
            cli == Some(Login::Ready)
        }
    }
}

/// 태그 모델의 태그를 읽어 고른 모델의 이름과 함께 돌려준다
fn read_tags(
    config: &Config,
    picture: &image::DynamicImage,
    filter: &crate::tagger::Filter,
) -> (String, Result<Vec<String>>) {
    // 옮기지 못해도 태그 읽기의 실패로 알려진다
    let _ = crate::tagger::settle(config);
    let folder = crate::tagger::folder(config);
    let model = crate::tagger::chosen(&folder, &config.tagger_model)
        .unwrap_or_else(|| config.tagger_model.clone());
    let tags = crate::tagger::tags(&folder, &model, picture, filter);
    (model, tags)
}

/// 태그 모델만으로 분석한다. 태그는 주제 블록에 담고 나머지 블록은 건드리지 않는다
fn tags_only(
    config: &Config,
    picture: &image::DynamicImage,
    stage: &mut dyn FnMut(&str),
) -> Result<Analysis> {
    stage(&t!("analysis.stage.tags"));
    let filter = crate::tagger::Filter::new(
        config.wd14_general,
        config.wd14_character,
        &config.wd14_exclude,
    );
    let (model, tags) = read_tags(config, picture, &filter);
    let text = tags?.join(", ");
    let mut observed = serde_json::Map::new();
    observed.insert(OBSERVE_KEYS[0].into(), text.clone().into());
    let mut warnings = Vec::new();
    if text.is_empty() {
        warnings.push(warning("empty_block", Some(BLOCK_NAMES[0]), None));
    }
    let content_run = json!({"backend": "wd14", "model": model,
        "options": {"general": config.wd14_general, "character": config.wd14_character,
            "exclude": config.wd14_exclude},
        "analyzed_at": now_iso(), "raw": text});
    Ok(Analysis {
        observed,
        content_run,
        style_run: Value::Null,
        controls: Extra::new(),
        style_values: None,
        warnings,
    })
}

/// `stage`는 화면에 지금 하는 일을 알려 준다.
pub fn analyze(
    root: &Path,
    config: &Config,
    picture: &image::DynamicImage,
    stage: &mut dyn FnMut(&str),
) -> Result<Analysis> {
    if config.analysis_backend == AnalysisBackend::Wd14 {
        return tags_only(config, picture, stage);
    }
    let (observe, observe_hash) = read_instruction(root, OBSERVE_PROMPT)?;
    if config.analysis_backend == AnalysisBackend::Ollama
        && !installed_models(config)?.contains(&config.analysis_model)
    {
        return fail(msg!(
            "error.analysis.no_model",
            model = config.analysis_model
        ));
    }
    let png = to_png(picture)?;
    let mut warnings = Vec::new();
    let mut asked = observe.clone();
    // 태그는 도움말일 뿐이라, 읽지 못해도 분석은 이어 간다
    let mut tagged = Value::Null;
    if config.tag_reference {
        stage(&t!("analysis.stage.tags"));
        let (model, found) = read_tags(config, picture, &crate::tagger::Filter::default());
        match found {
            Ok(tags) if !tags.is_empty() => {
                let (note, note_hash) = read_instruction(root, TAGS_PROMPT)?;
                asked = format!("{observe}\n\n{}", note.replace("{tags}", &tags.join(", ")));
                tagged = json!({"model": model, "instruction_file": TAGS_PROMPT,
                    "instruction_sha256": note_hash, "tags": tags});
            }
            Ok(_) => {}
            Err(error) => warnings.push(warning("tags_failed", None, Some(error.to_string()))),
        }
    }
    stage(&match config.analysis_backend {
        AnalysisBackend::Ollama => t!("analysis.stage.content"),
        AnalysisBackend::Wd14 => t!("analysis.stage.engine", engine = "WD14"),
        AnalysisBackend::Azure => t!("analysis.stage.engine", engine = "Azure"),
        AnalysisBackend::ChatGpt => t!("analysis.stage.engine", engine = "ChatGPT"),
        AnalysisBackend::Claude => t!("analysis.stage.engine", engine = "Claude"),
        AnalysisBackend::Gemini => t!("analysis.stage.engine", engine = "Gemini"),
    });
    let options = json!({"temperature": 0.01, "top_k": 64, "top_p": 0.95, "min_p": 0.05, "repeat_penalty": 1.1,
        "seed": 1, "num_predict": 700, "num_ctx": 8192});
    let (raw, used) = chat(root, config, &asked, &png, &options, None)?;
    let observed = match parse_object(&raw) {
        Some(object) => object,
        None => {
            return Err(Error {
                msg: "error.analysis.not_json".into(),
                detail: Some(raw.chars().take(200).collect()),
            });
        }
    };
    for (block, key) in BLOCK_NAMES.iter().zip(OBSERVE_KEYS) {
        let text = observed
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default();
        if text.trim().is_empty() || text.trim().eq_ignore_ascii_case("none") {
            warnings.push(warning("empty_block", Some(block), None));
        }
        if has_side_words(text) {
            warnings.push(warning("side_words", Some(block), None));
        }
        if has_repetition(text) {
            warnings.push(warning("repeated_text", Some(block), None));
        }
    }
    let mut content_run = run_record(
        config,
        OBSERVE_PROMPT,
        &observe_hash,
        &options,
        (&raw, used),
    );
    if !tagged.is_null() {
        content_run["tagger"] = tagged;
    }

    let (mut style_run, mut style_values, mut controls) = (Value::Null, None, Extra::new());
    if config.style_analysis {
        stage(&t!("analysis.stage.style"));
        let (style, style_hash) = read_instruction(root, STYLE_PROMPT)?;
        let (schema, _) = read_instruction(root, STYLE_SCHEMA)?;
        let schema: Value = serde_json::from_str(&schema).context("error.analysis.schema")?;
        let options = json!({"temperature": 0.0, "seed": 1, "num_predict": 600, "num_ctx": 8192});
        // 두 번째 분석이 실패해도 첫 번째 결과는 살린다
        match chat(root, config, &style, &png, &options, Some(&schema)) {
            Ok((raw, used)) => match parse_object(&raw) {
                Some(values) => {
                    for key in CONTROL_KEYS {
                        if let Some(value) = values.get(key) {
                            controls.insert(key.to_owned(), value.clone());
                        }
                    }
                    style_run =
                        run_record(config, STYLE_PROMPT, &style_hash, &options, (&raw, used));
                    style_values = Some(values);
                }
                None => warnings.push(warning("style_unreadable", None, None)),
            },
            Err(error) => warnings.push(warning("style_failed", None, Some(error.to_string()))),
        }
    }
    Ok(Analysis {
        observed,
        content_run,
        style_run,
        controls,
        style_values,
        warnings,
    })
}

// ───────────── 붙여넣은 그림 ─────────────

/// 클립보드에서 붙여넣어 아직 작품이 되지 않은 그림을 두는 폴더
fn paste_dir(root: &Path) -> PathBuf {
    root.join("data").join("paste")
}

const PASTE_PREFIX: &str = "clipboard-";
/// 작품 폴더에 둔 원본의 파일 이름을 적는 항목
pub const STORED_KEY: &str = "stored";
const STORED_NAME: &str = "source.png";

/// 클립보드의 그림(RGBA)을 원본 크기의 PNG로 임시 저장한다.
pub fn save_pasted(root: &Path, width: u32, height: u32, pixels: Vec<u8>) -> Result<PathBuf> {
    let Some(picture) =
        image::RgbaImage::from_raw(width, height, pixels).filter(|_| width > 0 && height > 0)
    else {
        return fail("error.paste.shape");
    };
    let path = new_pasted(root, "png")?;
    picture
        .save_with_format(&path, image::ImageFormat::Png)
        .context("error.paste.save")?;
    Ok(path)
}

/// 받은 파일 바이트를 다시 만들지 않고 같은 임시 자리에 둔다.
pub fn save_pasted_bytes(root: &Path, extension: &str, bytes: &[u8]) -> Result<PathBuf> {
    let path = new_pasted(root, extension)?;
    std::fs::write(&path, bytes).context("error.paste.save")?;
    Ok(path)
}

/// 붙여넣은 그림을 잠시 둘 새 이름
fn new_pasted(root: &Path, extension: &str) -> Result<PathBuf> {
    let folder = paste_dir(root);
    std::fs::create_dir_all(&folder).context("error.paste.save")?;
    let stamp: String = now_iso()
        .chars()
        .filter(char::is_ascii_digit)
        .take(14)
        .collect();
    let tag = u32::from_le_bytes(crate::util::random_bytes::<4>()?);
    Ok(folder.join(format!("{PASTE_PREFIX}{stamp}-{tag:08x}.{extension}")))
}

/// 임시로 둔 붙여넣기 그림인지
fn is_pasted(root: &Path, full: &Path) -> bool {
    let ours = full
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with(PASTE_PREFIX));
    ours && paste_dir(root)
        .canonicalize()
        .is_ok_and(|folder| full.parent() == Some(folder.as_path()))
}

/// 붙여넣어 임시로 둔 그림의 경로인지
pub fn is_pasted_path(root: &Path, path: &Path) -> bool {
    path.canonicalize().is_ok_and(|full| is_pasted(root, &full))
}

/// 붙여넣고 작품이 되지 않은 임시 그림은 하루가 지나면 지운다
const PASTE_KEPT: Duration = Duration::from_secs(24 * 60 * 60);

/// 작품이 되지 않고 남은 임시 그림을 지운다. 이 프로그램이 만든 오래된 파일만 지운다.
pub fn clear_pasted(root: &Path) {
    let Ok(entries) = std::fs::read_dir(paste_dir(root)) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age >= PASTE_KEPT);
        if old
            && name.starts_with(PASTE_PREFIX)
            && (name.ends_with(".png") || name.ends_with(".jpg"))
        {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// 분석 원본을 작품에 적는다. 붙여넣은 그림은 원본 파일이 없으므로 작품 폴더로 옮긴다.
fn attach_source(library: &Library, work: &mut Work, source: &Path) -> Result<()> {
    // 임시 그림인지는 실제 경로로 가리고, 적는 것은 가리킨 경로다
    let full = &source
        .canonicalize()
        .context(msg!("error.file.missing", path = source.display()))?;
    let thumbnail = "ref1.jpg".to_owned();
    make_thumbnail(full, &library.thumb_dir(&work.id)?.join(&thumbnail))?;
    let sha256 = sha256_file(full)?;
    let mut extra = Extra::new();
    let path = if is_pasted(&library.root, full) {
        let kept = library.work_dir(&work.id)?.join(STORED_NAME);
        std::fs::copy(full, &kept).context("error.paste.save")?;
        let _ = std::fs::remove_file(full);
        extra.insert(STORED_KEY.into(), STORED_NAME.into());
        kept
    } else {
        source.to_path_buf()
    };
    work.references.push(Reference {
        id: "ref1".into(),
        path: logical_path(&path).to_string_lossy().into_owned(),
        sha256,
        thumbnail: Some(thumbnail),
        memo: String::new(),
        extra,
    });
    Ok(())
}

/// 그림을 분석해 새 작품을 만든다. 파일 원본은 복사하지 않고 위치와 썸네일만 남긴다.
pub fn create_work_from_image(
    library: &Library,
    config: &Config,
    source: &Path,
    profile_id: &str,
    stage: &mut dyn FnMut(&str),
) -> Result<Work> {
    let full = source
        .canonicalize()
        .context(msg!("error.file.missing", path = source.display()))?;
    let picture = open_picture(&full)?;
    let measured = measure(&picture);
    let profile = Profile::load(&library.root, profile_id)?;
    let analysis = analyze(&library.root, config, &picture, stage)?;

    let stem = full
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|_| !is_pasted(&library.root, &full))
        .map(str::to_owned);
    let name: String = stem
        .unwrap_or_else(|| t!("work.analyzed_name"))
        .chars()
        .take(100)
        .collect();
    let mut work = library.create(&name)?;
    attach_source(library, &mut work, source)?;
    let mut settings = profile.default_settings()?;
    (settings.width, settings.height) = size_like(measured.width, measured.height);

    let version = &mut work.versions[0];
    version.origin = VersionOrigin::ImageAnalysis;
    version.target = profile.family.to_lowercase();
    version.settings = Some(settings);
    for (name, key) in BLOCK_NAMES.iter().zip(OBSERVE_KEYS) {
        let block = version.blocks.get_mut(name).expect("정해진 블록 이름");
        block.auto = analysis
            .observed
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        block.origin = BlockOrigin::ContentAnalysis;
    }
    version.analysis = json!({"content": analysis.content_run, "style": analysis.style_run});
    version.computed = json!({"orientation": measured.orientation, "brightness": measured.brightness, "mean_luma": measured.mean_luma});
    version.controls = analysis.controls;
    version.warnings = analysis.warnings;
    library.save(&mut work)?;
    register_original(library, &mut work, &config.output_root)?;
    Ok(work)
}

/// 그림을 본 결과. 작품을 건드리지 않으므로 다른 스레드에서 만들어 두었다가 나중에 작품에 적용한다.
pub struct PictureReading {
    measured: Measured,
    analysis: Analysis,
}

pub fn read_picture(
    root: &Path,
    config: &Config,
    source: &Path,
    stage: &mut dyn FnMut(&str),
) -> Result<PictureReading> {
    let full = source
        .canonicalize()
        .context(msg!("error.file.missing", path = source.display()))?;
    let picture = open_picture(&full)?;
    let measured = measure(&picture);
    let analysis = analyze(root, config, &picture, stage)?;
    Ok(PictureReading { measured, analysis })
}

impl PictureReading {
    /// 분석의 한 부분이 빠졌다는 경고(태그 읽기, 추가 분석). 화면이 알려야 하는 것만 고른다
    pub fn missed(&self) -> Vec<String> {
        const MISSED: [&str; 3] = ["tags_failed", "style_failed", "style_unreadable"];
        self.analysis
            .warnings
            .iter()
            .filter(|w| w["code"].as_str().is_some_and(|c| MISSED.contains(&c)))
            .map(|w| {
                crate::i18n::text(
                    &format!("warning.{}", w["code"].as_str().unwrap_or("")),
                    &[],
                )
            })
            .collect()
    }
}

/// 본 결과를 테이크의 비어 있는 블록에 채운다. 사용자가 쓴 글은 그대로 두고, 그 블록의 분석 글은
/// 「분석 값」 단추로 꺼내 쓸 수 있게 담아 둔다.
/// 테이크가 이미 없어졌으면 `false`.
pub fn apply_reading(work: &mut Work, version_id: &str, reading: PictureReading) -> bool {
    let PictureReading { measured, analysis } = reading;
    let Some(version) = work.versions.iter_mut().find(|v| v.id == version_id) else {
        return false;
    };
    // 쓴 글이나 이미지에서 가져온 글이 있던 테이크는 해상도 설정도 그대로 둔다
    let written = !version.render().trim().is_empty()
        || BLOCK_NAMES.iter().any(|n| {
            version
                .blocks
                .get(n)
                .is_some_and(|b| !b.text().trim().is_empty())
        });
    let texts: Vec<(&str, &str)> = BLOCK_NAMES
        .iter()
        .zip(OBSERVE_KEYS)
        .map(|(name, key)| {
            (
                *name,
                analysis
                    .observed
                    .get(key)
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            )
        })
        .filter(|(_, text)| !text.trim().is_empty())
        .collect();
    if !texts.is_empty() {
        offer_all(version, &texts);
        version.origin = VersionOrigin::ImageAnalysis;
        // 이미 그림과 같은 비율이면(그림을 만든 테이크의 설정을 이어받은 새 테이크) 크기를 그대로 둔다
        if let Some(settings) = version.settings.as_mut().filter(|s| {
            !written && !same_ratio((s.width, s.height), (measured.width, measured.height))
        }) {
            (settings.width, settings.height) = size_like(measured.width, measured.height);
        }
    }
    version.analysis = json!({"content": analysis.content_run, "style": analysis.style_run});
    version.computed = json!({"orientation": measured.orientation, "brightness": measured.brightness, "mean_luma": measured.mean_luma});
    version.controls = analysis.controls;
    version.warnings = analysis.warnings;
    true
}

/// 분석 글들을 테이크에 담는다. (블록 이름, 글)
///
/// '전체 편집'의 글(이미지에서 가져온 것 포함)은 블록 방식으로 바꿔야 「분석 값」 단추가 보인다. 그 글은 주제 블록에
/// 통째로 담기므로, 나머지 빈 블록의 분석 글은 같은 내용이 두 번 보내지지 않게 단추 뒤에 둔다.
pub fn offer_all(version: &mut crate::model::Version, texts: &[(&str, &str)]) {
    if texts.is_empty() {
        return;
    }
    let whole = version
        .own_override()
        .is_some_and(|text| !text.trim().is_empty());
    version.switch_to_blocks();
    for (name, text) in texts {
        let Some(block) = version.blocks.get_mut(name) else {
            continue;
        };
        let empty = block.text().trim().is_empty();
        offer(block, text);
        if whole && empty {
            block.edited = Some(String::new());
        }
    }
}

/// 분석 글 하나를 블록에 담는다. 비어 있으면 그대로 보이고, 쓴 글이 있으면 그 글이 계속 보인다.
pub fn offer(block: &mut crate::model::Block, text: &str) {
    let own = block.text().to_owned();
    block.auto = text.to_owned();
    block.edited = (!own.trim().is_empty() && own != text).then_some(own);
    block.origin = BlockOrigin::ContentAnalysis;
}

/// 그림을 생성 폴더에 복사한다. 같은 이름의 파일이 있으면 번호를 붙여 덮어쓰지 않는다. 폴더를 쓸 수 없으면 `None`.
fn copy_to_output(
    work: &Work,
    version_id: &str,
    source: &Path,
    output_root: &Path,
) -> Option<PathBuf> {
    // 출력 폴더를 아직 정하지 않았으면(상대 경로) 프로그램 폴더에 쓰지 않는다
    if !output_root.is_absolute() {
        return None;
    }
    let folder = output_root.join(crate::paths::OUTPUT_FOLDER).join(&work.id);
    let extension = source.extension().and_then(|e| e.to_str()).unwrap_or("png");
    std::fs::create_dir_all(&folder).ok()?;
    let copy = (1..1000)
        .map(|n| match n {
            1 => folder.join(format!("{version_id}_original.{extension}")),
            n => folder.join(format!("{version_id}_original_{n}.{extension}")),
        })
        .find(|path| !path.exists())?;
    if std::fs::copy(source, &copy).is_err() {
        // 디스크가 차서 쓰다 만 파일이 남지 않게 한다
        let _ = std::fs::remove_file(&copy);
        return None;
    }
    Some(copy)
}

/// 작품에 올리려고 읽어 둔 그림. 큰 그림은 오래 걸리므로 화면 밖에서 읽는다.
pub struct Original {
    pub path: PathBuf,
    /// 그림에 담긴 생성 정보
    pub recipe: Option<crate::embedded::Recipe>,
    data: crate::results::PictureData,
}

impl Original {
    pub fn read(path: PathBuf) -> Result<Original> {
        let data = crate::results::PictureData::read(&path)?;
        Ok(Original {
            recipe: crate::embedded::read(&path),
            path,
            data,
        })
    }
}

/// 고른 그림을 테이크의 결과로 올린다. 생성 폴더에 복사본을 두고(붙여넣은 임시 파일이면 옮기고),
/// 폴더를 쓸 수 없으면 원본이 있는 자리를 그대로 연결한다.
pub fn add_original(
    library: &Library,
    work: &mut Work,
    version_id: &str,
    original: &Original,
    output_root: &Path,
) -> Result<()> {
    let source = original.path.as_path();
    let pasted = is_pasted_path(&library.root, source);
    let copy = copy_to_output(work, version_id, source, output_root);
    crate::results::add_read(
        library,
        work,
        version_id,
        copy.as_deref().unwrap_or(source),
        original.data.clone(),
        output_root,
    )?;
    if copy.is_some() && pasted {
        let _ = std::fs::remove_file(source);
    }
    Ok(())
}

/// 분석한 원본을 첫 테이크의 결과로 등록한다. 생성 폴더에 복사본을 두고,
/// 폴더를 쓸 수 없으면 원본이 있는 자리를 그대로 연결한다.
fn register_original(library: &Library, work: &mut Work, output_root: &Path) -> Result<()> {
    let Some(reference) = work.references.first() else {
        return Ok(());
    };
    let source = PathBuf::from(&reference.path);
    let first = work.versions[0].id.clone();
    let copy = copy_to_output(work, &first, &source, output_root);
    crate::results::add_manual(
        library,
        work,
        &first,
        copy.as_deref().unwrap_or(&source),
        output_root,
    )?;
    // 붙여넣은 그림은 작품 폴더에도 보관돼 있다. 사본을 만들었으면 참조를 사본으로 옮기고 보관본을 지워 두 벌이 남지 않게 한다.
    let reference = &mut work.references[0];
    if let Some(copy) = copy.filter(|_| reference.extra.remove(STORED_KEY).is_some()) {
        reference.path = logical_path(&copy).to_string_lossy().into_owned();
        let _ = std::fs::remove_file(&source);
        library.save(work)?;
    }
    Ok(())
}

/// 두 번째 분석의 값으로 만든 블록 글 제안. (블록, 글)
pub fn style_suggestions(version: &Version) -> Vec<(&'static str, String)> {
    let raw = version.analysis["style"]["raw"]
        .as_str()
        .and_then(parse_object);
    let Some(raw) = raw else { return Vec::new() };
    let note = |key: &str| {
        raw.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let orientation = version.computed["orientation"].as_str().unwrap_or("square");
    let brightness = version.computed["brightness"].as_str().unwrap_or("medium");
    // `arrangement`는 사물 이름이 섞이므로 쓰지 않는다
    vec![
        (
            "composition",
            composition_text(&version.controls, orientation),
        ),
        (
            "lighting",
            lighting_text(&version.controls, brightness, &note("light_and_mood")),
        ),
        ("style", style_text(&version.controls, &note("style_notes"))),
    ]
}

/// 이 PC의 Ollama에게 모델을 받게 한다. 받기와 확인은 Ollama가 한다. `progress`에는 받은 바이트의 합이 온다.
/// 취소하면 연결을 끊는다. Ollama는 받던 부분을 남겨 다음에 이어 받는다.
pub fn pull_model(
    config: &Config,
    model: &str,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &mut dyn FnMut(u64),
) -> Result<bool> {
    use std::io::BufRead;
    use std::sync::atomic::Ordering;
    crate::comfy::check_loopback(&config.ollama_url)?;
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .max_redirects(0)
        .proxy(None)
        .http_status_as_error(false)
        .timeout_connect(Some(std::time::Duration::from_secs(10)))
        // 받은 파일을 확인하는 동안에는 한동안 아무것도 오지 않을 수 있다
        .timeout_per_read(Some(std::time::Duration::from_secs(600)))
        .build()
        .into();
    let body = json!({"model": model, "stream": true}).to_string();
    let mut response = agent
        .post(format!(
            "{}/api/pull",
            config.ollama_url.trim_end_matches('/')
        ))
        .header("Content-Type", "application/json")
        .send(body)
        .context(msg!("error.http.connect", url = config.ollama_url))?;
    let reader = std::io::BufReader::new(
        response
            .body_mut()
            .with_config()
            .limit(64 * 1024 * 1024)
            .reader(),
    );
    let mut layers = std::collections::HashMap::new();
    for line in reader.lines() {
        if cancel.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let line = line.context("error.download.interrupted")?;
        let Ok(state) = serde_json::from_str::<Value>(&line) else {
            continue;
        };
        if let Some(reason) = state["error"].as_str() {
            return fail(msg!("error.ollama.pull", reason = reason));
        }
        if let (Some(digest), Some(done)) = (state["digest"].as_str(), state["completed"].as_u64())
        {
            layers.insert(digest.to_owned(), done);
            progress(layers.values().sum());
        }
        if state["status"].as_str() == Some("success") {
            return Ok(true);
        }
    }
    fail("error.download.interrupted")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> PathBuf {
        let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
        let root = std::env::temp_dir().join(format!("prompt-atelier-test-paste-{tail:08x}"));
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn a_pasted_picture_moves_into_the_work_folder() {
        let root = temp();
        let pixels = [200u8, 40, 40, 255].repeat(8 * 6);
        let pasted = save_pasted(&root, 8, 6, pixels).unwrap();
        assert!(pasted.is_file());
        clear_pasted(&root);
        assert!(pasted.is_file(), "방금 붙여넣은 그림은 지우지 않는다");

        let library = Library::new(root.clone());
        let mut work = library.create("붙여넣기").unwrap();
        attach_source(&library, &mut work, &pasted.canonicalize().unwrap()).unwrap();
        library.save(&mut work).unwrap();

        let reference = &library.load(&work.id).unwrap().references[0];
        let kept = library.work_dir(&work.id).unwrap().join("source.png");
        assert!(!pasted.exists() && kept.is_file());
        assert_eq!(image::image_dimensions(&reference.path).unwrap(), (8, 6));
        assert_eq!(reference.extra[STORED_KEY], "source.png");
        assert!(
            library
                .thumb_dir(&work.id)
                .unwrap()
                .join("ref1.jpg")
                .is_file()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_analyzed_original_becomes_the_first_takes_result_and_is_copied_to_the_output_folder() {
        let root = temp();
        let chosen = root.join("원본.png");
        image::RgbaImage::from_pixel(6, 4, image::Rgba([9, 9, 9, 255]))
            .save(&chosen)
            .unwrap();
        let library = Library::new(root.clone());
        let mut work = library.create("분석").unwrap();
        attach_source(&library, &mut work, &chosen.canonicalize().unwrap()).unwrap();
        let output = root.join("out");
        std::fs::create_dir_all(&output).unwrap();

        register_original(&library, &mut work, &output).unwrap();

        let results = &work.versions[0].results;
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].root, Root::ComfyuiOutput);
        let copy = output
            .join("Atelier")
            .join(&work.id)
            .join("v1_original.png");
        assert!(copy.is_file(), "생성 폴더에 복사본이 있어야 한다");
        assert!(chosen.is_file(), "원본은 그대로 남는다");
        assert_eq!(image::image_dimensions(&copy).unwrap(), (6, 4));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_pasted_original_is_kept_once_in_the_output_folder() {
        let root = temp();
        let pasted = save_pasted(&root, 8, 6, [200u8, 40, 40, 255].repeat(48)).unwrap();
        let library = Library::new(root.clone());
        let mut work = library.create("붙여넣기").unwrap();
        attach_source(&library, &mut work, &pasted.canonicalize().unwrap()).unwrap();
        let stored = library.work_dir(&work.id).unwrap().join("source.png");
        assert!(stored.is_file());
        let output = root.join("out");
        std::fs::create_dir_all(&output).unwrap();

        register_original(&library, &mut work, &output).unwrap();

        assert!(!stored.exists(), "작품 폴더의 보관본은 지운다");
        let copy = output
            .join("Atelier")
            .join(&work.id)
            .join("v1_original.png");
        assert!(copy.is_file());
        let saved = library.load(&work.id).unwrap();
        assert!(!saved.references[0].extra.contains_key(STORED_KEY));
        assert_eq!(
            image::image_dimensions(&saved.references[0].path).unwrap(),
            (8, 6)
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_dropped_picture_becomes_the_takes_result_and_a_pasted_one_moves() {
        let root = temp();
        let library = Library::new(root.clone());
        let output = root.join("out");
        std::fs::create_dir_all(&output).unwrap();
        let mut work = library.create("올리기").unwrap();
        let first = work.versions[0].id.clone();

        let chosen = root.join("고른.png");
        image::RgbaImage::from_pixel(6, 4, image::Rgba([9, 9, 9, 255]))
            .save(&chosen)
            .unwrap();
        add_original(
            &library,
            &mut work,
            &first,
            &Original::read(chosen.clone()).unwrap(),
            &output,
        )
        .unwrap();
        assert!(chosen.is_file(), "고른 파일은 그대로 남는다");
        let copied = output
            .join("Atelier")
            .join(&work.id)
            .join("v1_original.png");
        assert!(copied.is_file());

        // 결과에서 뺐지만 남아 있는 파일을 다음 그림이 덮어쓰지 않는다
        let kept = std::fs::read(&copied).unwrap();
        image::RgbaImage::from_pixel(5, 5, image::Rgba([1, 2, 3, 255]))
            .save(&chosen)
            .unwrap();
        add_original(
            &library,
            &mut work,
            &first,
            &Original::read(chosen.clone()).unwrap(),
            &output,
        )
        .unwrap();
        assert_eq!(std::fs::read(&copied).unwrap(), kept);
        assert!(
            work.versions[0].results[1]
                .path
                .ends_with("v1_original_2.png")
        );

        let pasted = save_pasted(&root, 8, 6, [200u8, 40, 40, 255].repeat(48)).unwrap();
        let second = library.create("붙여넣기").unwrap();
        let mut second = second;
        let id = second.versions[0].id.clone();
        add_original(
            &library,
            &mut second,
            &id,
            &Original::read(pasted.clone()).unwrap(),
            &output,
        )
        .unwrap();
        assert!(!pasted.exists(), "붙여넣은 임시 파일은 옮겨진다");
        assert_eq!(second.versions[0].results.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_reading_fills_only_the_empty_blocks() {
        let root = temp();
        let library = Library::new(root.clone());
        let mut work = library.create("읽기").unwrap();
        let id = work.versions[0].id.clone();
        work.versions[0]
            .blocks
            .get_mut(BLOCK_NAMES[0])
            .unwrap()
            .edited = Some("내가 쓴 글".into());
        let mut observed = serde_json::Map::new();
        observed.insert("subject_action".into(), "a cat".into());
        observed.insert("background_mood".into(), "a quiet room".into());
        let reading = PictureReading {
            measured: Measured {
                width: 640,
                height: 480,
                orientation: "landscape",
                brightness: "medium",
                mean_luma: 90,
            },
            analysis: Analysis {
                observed,
                content_run: Value::Null,
                style_run: Value::Null,
                controls: Extra::new(),
                style_values: None,
                warnings: Vec::new(),
            },
        };
        assert!(apply_reading(&mut work, &id, reading));
        let blocks = &work.versions[0].blocks;
        assert_eq!(
            blocks.get(BLOCK_NAMES[0]).unwrap().text(),
            "내가 쓴 글",
            "쓴 글은 지키고"
        );
        assert_eq!(
            blocks.get(BLOCK_NAMES[1]).unwrap().text(),
            "a quiet room",
            "빈 블록만 채운다"
        );
        assert_eq!(work.versions[0].computed["orientation"], "landscape");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_the_user_chose_stays_where_it_is() {
        let root = temp();
        // 이름이 비슷해도 임시 폴더 밖의 파일은 옮기지 않는다
        let chosen = root.join("clipboard-mine.png");
        image::RgbaImage::from_pixel(4, 4, image::Rgba([1, 2, 3, 255]))
            .save(&chosen)
            .unwrap();
        let library = Library::new(root.clone());
        let mut work = library.create("파일").unwrap();
        attach_source(&library, &mut work, &chosen.canonicalize().unwrap()).unwrap();

        assert!(chosen.is_file());
        assert!(
            !library
                .work_dir(&work.id)
                .unwrap()
                .join("source.png")
                .exists()
        );
        assert!(!work.references[0].extra.contains_key(STORED_KEY));
        assert!(save_pasted(&root, 3, 3, vec![0; 5]).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn only_missing_parts_are_told_to_the_screen() {
        let codes = [
            "empty_block",
            "tags_failed",
            "side_words",
            "style_failed",
            "style_unreadable",
        ];
        let reading = PictureReading {
            measured: Measured {
                width: 1,
                height: 1,
                orientation: "square",
                brightness: "medium",
                mean_luma: 0,
            },
            analysis: Analysis {
                observed: serde_json::Map::new(),
                content_run: Value::Null,
                style_run: Value::Null,
                controls: Extra::new(),
                style_values: None,
                warnings: codes.iter().map(|c| warning(c, None, None)).collect(),
            },
        };
        let missed = reading.missed();
        assert_eq!(missed.len(), 3);
        assert!(missed.iter().all(|text| !text.starts_with("warning.")));
    }
}
