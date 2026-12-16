//! `formats\work.v1.schema.json`과 같은 모양의 자료.
//!
//! 모르는 칸은 `extra`에 담아 두었다가 다시 저장할 때 그대로 쓴다.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const FORMAT: &str = "prompt-atelier/work";
/// 이름을 바꾸기 전에 만든 파일. 읽을 때 새 이름으로 바꾼다.
pub const OLD_FORMAT: &str = "prompt-studio/work";
pub const SCHEMA_VERSION: u32 = 1;
pub const BLOCK_NAMES: [&str; 5] = ["subject", "background", "composition", "lighting", "style"];
/// 보낼 때 맨 앞에 놓는 블록
pub const STYLE_BLOCK: &str = "style";
pub const LIGHTING_BLOCK: &str = "lighting";

pub type Extra = Map<String, Value>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Work {
    pub format: String,
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    /// 갤러리에서 숨긴 작품. 선택 모드에서 「숨긴 작품 보기」를 켜야 보인다
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    pub memo: String,
    pub created_at: String,
    pub updated_at: String,
    pub references: Vec<Reference>,
    pub versions: Vec<Version>,
    pub current_version_id: String,
    pub cover_result_id: Option<String>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reference {
    pub id: String,
    pub path: String,
    pub sha256: String,
    pub thumbnail: Option<String>,
    pub memo: String,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VersionOrigin {
    Manual,
    ImageAnalysis,
    Edit,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Version {
    pub id: String,
    pub parent_id: Option<String>,
    pub title: String,
    pub created_at: String,
    pub origin: VersionOrigin,
    pub target: String,
    pub blocks: Blocks,
    pub render_order: Vec<String>,
    pub positive_override: Option<String>,
    pub negative: String,
    pub settings: Option<Settings>,
    pub rating: Option<u8>,
    pub memo: String,
    pub analysis: Value,
    pub computed: Value,
    pub controls: Extra,
    pub warnings: Vec<Value>,
    pub results: Vec<ResultItem>,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Blocks {
    pub subject: Block,
    pub background: Block,
    pub composition: Block,
    pub lighting: Block,
    pub style: Block,
}

impl Blocks {
    pub fn get(&self, name: &str) -> Option<&Block> {
        match name {
            "subject" => Some(&self.subject),
            "background" => Some(&self.background),
            "composition" => Some(&self.composition),
            "lighting" => Some(&self.lighting),
            "style" => Some(&self.style),
            _ => None,
        }
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Block> {
        match name {
            "subject" => Some(&mut self.subject),
            "background" => Some(&mut self.background),
            "composition" => Some(&mut self.composition),
            "lighting" => Some(&mut self.lighting),
            "style" => Some(&mut self.style),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockOrigin {
    ContentAnalysis,
    StyleAnalysis,
    #[default]
    Manual,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Block {
    pub auto: String,
    pub edited: Option<String>,
    pub enabled: bool,
    pub origin: BlockOrigin,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for Block {
    fn default() -> Self {
        Block {
            auto: String::new(),
            edited: None,
            enabled: true,
            origin: BlockOrigin::Manual,
            extra: Extra::new(),
        }
    }
}

impl Block {
    /// 사람이 고친 값이 있으면 그것이 우선이다. 빈 문자열로 고친 것은 "비움"이다.
    pub fn text(&self) -> &str {
        self.edited.as_deref().unwrap_or(&self.auto)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lora {
    pub name: String,
    pub enabled: bool,
    pub strength_model: f64,
    pub strength_clip: Option<f64>,
    pub trigger: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeedMode {
    Fixed,
    Random,
    Increment,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub profile: String,
    pub family: String,
    pub model: String,
    pub loras: Vec<Lora>,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    pub cfg: f64,
    pub sampler: String,
    pub scheduler: String,
    pub seed_mode: SeedMode,
    pub seed: u64,
    pub batch_count: u32,
    pub extra: Extra,
    /// 켜면 생성한 이미지마다 이어서 업스케일한다
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upscale: Option<Upscale>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Upscale {
    /// `upscalers\`의 정의 이름
    pub method: String,
    pub factor: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResultSource {
    GeneratedByTool,
    AddedManually,
    MatchedFromFolder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Root {
    /// 툴이 파일을 휴지통으로 보낼 수 있는 유일한 곳
    ComfyuiOutput,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Linked,
    Missing,
    Trashed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub positive: String,
    pub negative: String,
    pub settings: Settings,
    pub seed: u64,
    pub comfy_prompt_id: Option<String>,
    pub graph: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResultItem {
    pub id: String,
    pub source: ResultSource,
    pub root: Root,
    pub path: String,
    pub sha256: String,
    pub thumbnail: Option<String>,
    pub width: u32,
    pub height: u32,
    pub created_at: String,
    pub status: Status,
    pub snapshot: Option<Snapshot>,
    pub rating: Option<u8>,
    pub memo: String,
    /// 사용자가 성인용으로 표시한 그림. 옵션이 켜져 있으면 어디서나 흐리게 보인다
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adult: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Work {
    pub fn version(&self, id: &str) -> Option<&Version> {
        self.versions.iter().find(|v| v.id == id)
    }

    pub fn version_mut(&mut self, id: &str) -> Option<&mut Version> {
        self.versions.iter_mut().find(|v| v.id == id)
    }

    pub fn results(&self) -> impl Iterator<Item = &ResultItem> {
        self.versions.iter().flat_map(|v| v.results.iter())
    }

    pub fn result_mut(&mut self, id: &str) -> Option<&mut ResultItem> {
        self.versions
            .iter_mut()
            .flat_map(|v| v.results.iter_mut())
            .find(|r| r.id == id)
    }

    /// 결과 번호는 지운 뒤에도 다시 쓰지 않는다.
    pub fn next_result_id(&mut self) -> String {
        let used = self
            .results()
            .filter_map(|r| r.id.strip_prefix('r').and_then(|n| n.parse::<u64>().ok()))
            .max()
            .unwrap_or(0);
        let remembered = self
            .extra
            .get("last_result_number")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        let next = used.max(remembered) + 1;
        self.extra.insert("last_result_number".into(), next.into());
        format!("r{next}")
    }

    /// 목록에 보일 그림. 고른 대표가 없거나 쓸 수 없으면 가장 최근에 연결한 것.
    pub fn cover(&self) -> Option<&ResultItem> {
        let usable = |r: &&ResultItem| r.status != Status::Trashed && r.thumbnail.is_some();
        self.cover_result_id
            .as_deref()
            .and_then(|id| self.results().find(|r| r.id == id))
            .filter(usable)
            .or_else(|| self.results().filter(usable).last())
    }
}

/// 분석 지시문이 쓰는 것과 같은 영어 키
pub fn json_key(block: &str) -> &'static str {
    match block {
        "subject" => "subject_action",
        "background" => "background_mood",
        "composition" => "composition_camera",
        "lighting" => "lighting_color",
        "style" => "style_medium",
        _ => "other",
    }
}

pub fn has_hangul(text: &str) -> bool {
    text.chars().any(|c| matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}'))
}

fn sentence(text: &str) -> Option<String> {
    // 태그 끝의 쉼표가 「,.」로 남지 않게 한다
    let trimmed = text
        .trim_end_matches(|c: char| c.is_whitespace() || c == '.' || c == ',')
        .trim_start();
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    Some(format!("{}{}.", first.to_uppercase(), chars.as_str()))
}

/// 여러 블록의 글을 한 칸에 보일 때의 글. 보내는 글과 같게 문장으로 잇고, 하나뿐이면 쓴 그대로 둔다.
pub fn join_texts<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    let texts: Vec<&str> = texts.into_iter().filter(|t| !t.trim().is_empty()).collect();
    match texts[..] {
        [only] => only.to_owned(),
        _ => texts
            .into_iter()
            .filter_map(sentence)
            .collect::<Vec<_>>()
            .join(" "),
    }
}

impl Version {
    /// 이 버전의 긍정 프롬프트(프로필의 앞부분과 LoRA 호출어는 빼고).
    pub fn render(&self) -> String {
        match &self.positive_override {
            Some(text) => text.clone(),
            None => self.render_blocks(),
        }
    }

    /// '전체 편집'의 글 가운데 블록을 이은 글과 다른 것. 같으면 따로 고친 것이 없는 것이다.
    pub fn own_override(&self) -> Option<&str> {
        self.positive_override
            .as_deref()
            .filter(|whole| *whole != self.render_blocks())
    }

    fn render_blocks(&self) -> String {
        self.sending_order()
            .iter()
            .filter_map(|name| self.blocks.get(name))
            .filter(|block| block.enabled)
            .filter_map(|block| sentence(block.text()))
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// 실제로 보내는 블록 순서. 스타일/매체와 조명/색감은 순서 설정과 상관없이 맨 앞(이 순서)에 둔다.
    /// 프로필의 앞부분과 LoRA 호출어 바로 뒤에 와야 화풍이 잘 반영되고,
    /// 둘은 스타일 묶음으로 함께 적용하는 글이라 떨어뜨리지 않는다.
    pub fn sending_order(&self) -> Vec<&str> {
        let front = [STYLE_BLOCK, LIGHTING_BLOCK]
            .into_iter()
            .filter(|name| self.render_order.iter().any(|n| n == name));
        front
            .chain(
                self.render_order
                    .iter()
                    .map(String::as_str)
                    .filter(|n| *n != STYLE_BLOCK && *n != LIGHTING_BLOCK),
            )
            .collect()
    }

    /// 묶은 블록의 켜짐과 한 칸에 보일 글. 모두 꺼져 있으면 꺼진 글을 보인다.
    pub fn joined(&self, names: &[&str]) -> (bool, String) {
        let blocks: Vec<&Block> = names
            .iter()
            .filter_map(|name| self.blocks.get(name))
            .collect();
        let on = blocks.iter().any(|b| b.enabled);
        (
            on,
            join_texts(
                blocks
                    .into_iter()
                    .filter(|b| b.enabled == on)
                    .map(Block::text),
            ),
        )
    }

    /// 한 칸에서 고친 글을 묶은 블록에 담는다. 글은 켜진 첫 블록에 모으고, 보이지 않던(꺼진) 블록은 건드리지 않는다.
    pub fn set_joined(&mut self, names: &[&str], text: String) {
        let (on, _) = self.joined(names);
        let Some(home) = names
            .iter()
            .find(|n| self.blocks.get(n).is_some_and(|b| b.enabled == on))
            .copied()
        else {
            return;
        };
        for name in names {
            let Some(block) = self.blocks.get_mut(name).filter(|b| b.enabled == on) else {
                continue;
            };
            if *name == home {
                block.edited = Some(text.clone());
            } else if !block.text().is_empty() {
                block.edited = Some(String::new());
            }
        }
    }

    /// 블록을 영어 키의 JSON으로. 보내는 순서를 지키고, 끄거나 빈 블록은 뺀다.
    pub fn structured_json(&self) -> String {
        let lines: Vec<String> = self
            .sending_order()
            .into_iter()
            .filter_map(|name| {
                let block = self
                    .blocks
                    .get(name)
                    .filter(|b| b.enabled && !b.text().trim().is_empty())?;
                Some(format!(
                    "  {}: {}",
                    Value::from(json_key(name)),
                    Value::from(block.text().trim())
                ))
            })
            .collect();
        format!("{{\n{}\n}}", lines.join(",\n"))
    }

    /// 통글에서 블록 방식으로 바꾼다. 어떤 경우에도 쓰던 글을 잃지 않는다.
    ///
    /// 통글이 블록으로 만든 글 그대로면 블록으로 돌아가기만 한다. 다르면(새로 썼거나 고쳤으면)
    /// 통글 전체를 주제 블록에 담고, 그 글에 이미 들어 있는 다른 블록은 비운다. 분석 값은 남는다.
    pub fn switch_to_blocks(&mut self) {
        let Some(whole) = self.positive_override.take() else {
            return;
        };
        if whole.trim().is_empty() || whole.trim() == self.render().trim() {
            return;
        }
        for name in BLOCK_NAMES {
            let block = self.blocks.get_mut(name).expect("정해진 블록");
            if name == "subject" {
                block.edited = Some(whole.clone());
                block.enabled = true;
            } else if !block.text().is_empty() {
                block.edited = Some(String::new());
            }
        }
    }
}
