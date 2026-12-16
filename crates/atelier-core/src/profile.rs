//! 생성 프로필: ComfyUI API 그래프에 설정과 LoRA를 넣는다.

use crate::model::{Lora, SeedMode, Settings};
use crate::msg;
use crate::{Context, Result, fail};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub format: String,
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub family: String,
    pub graph: Map<String, Value>,
    pub bindings: HashMap<String, Vec<(String, String)>>,
    pub models: ModelList,
    /// 이 프리셋에 맞는 `base_model` 값. 비우면 계열 폴더로만 판단한다
    #[serde(default)]
    pub base_models: Vec<String>,
    pub lora: LoraSpec,
    pub defaults: Map<String, Value>,
    pub prompt: PromptRules,
    pub notes: Vec<String>,
    #[serde(default)]
    pub resolution: Resolution,
    /// 기본 모델이 ComfyUI에 없을 때 대신 쓸 공식 모델 (앞의 것이 우선)
    #[serde(default)]
    pub fallback_models: Vec<String>,
}

/// 계열의 공식 해상도 안내. 코드를 고치지 않고 프리셋 파일에서 바꾼다.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Resolution {
    /// 1 MP에서 쓰는 (종횡비, 너비, 높이)
    pub official: Vec<(String, u32, u32)>,
    /// 공식 안내에 있는 메가픽셀 범위 (가장 작은 값, 가장 큰 값)
    pub megapixels: Option<(f64, f64)>,
    /// 표를 확인한 곳
    pub source: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelList {
    pub node: String,
    pub input: String,
    pub folder: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LoraSpec {
    pub mode: String,
    pub folder: String,
    pub exclude_folders: Vec<String>,
    pub model_source: (String, u32),
    pub clip_source: Option<(String, u32)>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PromptRules {
    pub positive_prefix: String,
    pub negative_default: String,
    pub negative_supported: bool,
    /// 부정 프롬프트를 쓰면서도 블록으로 나눠 쓸 수 있다
    #[serde(default)]
    pub blocks: bool,
    pub style: String,
}

impl PromptRules {
    /// 블록 편집이 있는가. 태그로 쓰는 프리셋(SDXL)은 칸을 나누지 않는다
    pub fn has_blocks(&self) -> bool {
        self.blocks || !self.negative_supported
    }
}

pub struct Built {
    pub graph: Value,
    /// 앞부분과 호출어까지 붙인, 실제로 보내는 글
    pub positive: String,
    pub negative: String,
}

const REQUIRED_BINDINGS: [&str; 10] = [
    "positive",
    "seed",
    "width",
    "height",
    "steps",
    "cfg",
    "sampler",
    "scheduler",
    "model",
    "filename_prefix",
];

impl Profile {
    pub fn load(root: &Path, id: &str) -> Result<Profile> {
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        {
            return fail(msg!("error.preset.id", id = id));
        }
        let path = crate::paths::resources(root)
            .join("profiles")
            .join(format!("{id}.json"));
        let text =
            std::fs::read(&path).context(msg!("error.preset.read", path = path.display()))?;
        let mut profile: Profile = serde_json::from_slice(&text).context("error.preset.shape")?;
        if !["prompt-atelier/profile", "prompt-studio/profile"].contains(&profile.format.as_str())
            || profile.schema_version != 1
            || profile.id != id
        {
            return fail("error.preset.unsupported");
        }
        for name in REQUIRED_BINDINGS {
            if !profile.bindings.contains_key(name) {
                return fail(msg!("error.preset.binding", name = name));
            }
        }
        if profile.prompt.negative_supported && !profile.bindings.contains_key("negative") {
            return fail("error.preset.negative_binding");
        }
        if let Some(model) = crate::config::remembered_model(root, id) {
            profile.defaults.insert("model".into(), model.into());
        }
        Ok(profile)
    }

    /// `wanted`가 ComfyUI에 없고 대체 모델이 있으면 그 이름. 목록을 모르면 바꾸지 않는다.
    pub fn replacement_model(
        &self,
        wanted: &str,
        available: &[String],
        catalog: &crate::catalog::Catalog,
    ) -> Option<String> {
        if available.is_empty()
            || catalog
                .resolve(wanted, available)
                .is_some_and(|found| found == wanted)
        {
            return None;
        }
        std::iter::once(wanted)
            .chain(self.fallback_models.iter().map(String::as_str))
            .find_map(|name| catalog.resolve(name, available))
            .cloned()
    }

    /// 새 작품의 설정. 옵션에서 정한 종횡비가 있으면 그 크기로 시작한다.
    pub fn new_work_settings(&self, config: &crate::config::Config) -> Result<Settings> {
        use crate::resolution::{self, ASPECT_KEY, MP_KEY};
        let mut settings = self.default_settings()?;
        let aspect = config.default_aspect.trim();
        if !aspect.is_empty()
            && let Some((width, height)) =
                resolution::resolve(aspect, config.default_megapixels, &self.resolution.official)
        {
            (settings.width, settings.height) = (width, height);
            settings.extra.insert(ASPECT_KEY.into(), aspect.into());
            settings
                .extra
                .insert(MP_KEY.into(), config.default_megapixels.into());
        }
        Ok(settings)
    }

    pub fn default_settings(&self) -> Result<Settings> {
        let number = |key: &str| {
            self.defaults
                .get(key)
                .and_then(Value::as_f64)
                .ok_or_else(|| crate::Error::new(msg!("error.preset.default", name = key)))
        };
        let text = |key: &str| {
            self.defaults
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_owned)
                .ok_or_else(|| crate::Error::new(msg!("error.preset.default", name = key)))
        };
        let mut extra = Map::new();
        for (key, value) in &self.defaults {
            if ![
                "model",
                "width",
                "height",
                "steps",
                "cfg",
                "sampler",
                "scheduler",
            ]
            .contains(&key.as_str())
            {
                extra.insert(key.clone(), value.clone());
            }
        }
        Ok(Settings {
            profile: self.id.clone(),
            family: self.family.clone(),
            model: text("model")?,
            loras: Vec::new(),
            width: number("width")? as u32,
            height: number("height")? as u32,
            steps: number("steps")? as u32,
            cfg: number("cfg")?,
            sampler: text("sampler")?,
            scheduler: text("scheduler")?,
            seed_mode: SeedMode::Random,
            seed: 0,
            batch_count: 1,
            extra,
            upscale: None,
        })
    }

    /// 사용자의 글 앞에 자동으로 붙는 부분: 프리셋의 접두어와, 켜 둔 LoRA의 트리거 문구(사용자가 적은 것만).
    pub fn automatic_prefix(&self, loras: &[Lora]) -> String {
        let mut text = self.prompt.positive_prefix.clone();
        for lora in loras
            .iter()
            .filter(|l| l.enabled && !l.trigger.trim().is_empty())
        {
            text.push_str(lora.trigger.trim());
            text.push_str(", ");
        }
        text
    }

    /// 실제로 보내는 부정 프롬프트. 비우면 프리셋의 기본값이고, 받지 않는 프리셋은 빈 글이다.
    pub fn final_negative(&self, negative: &str) -> String {
        match (self.prompt.negative_supported, negative.trim().is_empty()) {
            (false, _) => String::new(),
            (true, true) => self.prompt.negative_default.clone(),
            (true, false) => negative.to_owned(),
        }
    }

    pub fn build(
        &self,
        rendered: &str,
        negative: &str,
        settings: &Settings,
        seed: u64,
        filename_prefix: &str,
    ) -> Result<Built> {
        if rendered.trim().is_empty() {
            return fail("error.generate.empty_prompt");
        }
        if !settings.width.is_multiple_of(crate::resolution::STEP)
            || !settings.height.is_multiple_of(crate::resolution::STEP)
            || settings.width < 64
            || settings.height < 64
        {
            return fail("error.generate.size");
        }
        if settings.steps == 0 || !settings.cfg.is_finite() || settings.cfg < 0.0 {
            return fail("error.generate.steps_cfg");
        }
        let active: Vec<&Lora> = settings.loras.iter().filter(|l| l.enabled).collect();
        let positive = format!("{}{rendered}", self.automatic_prefix(&settings.loras));
        if !self.prompt.negative_supported && !negative.trim().is_empty() {
            return fail("error.generate.no_negative");
        }
        let negative = self.final_negative(negative);

        let mut values: HashMap<&str, Value> = HashMap::from([
            ("positive", json!(positive)),
            ("model", json!(settings.model)),
            ("seed", json!(seed)),
            ("width", json!(settings.width)),
            ("height", json!(settings.height)),
            ("steps", json!(settings.steps)),
            ("cfg", json!(settings.cfg)),
            ("sampler", json!(settings.sampler)),
            ("scheduler", json!(settings.scheduler)),
            ("filename_prefix", json!(filename_prefix)),
        ]);
        if self.prompt.negative_supported {
            values.insert("negative", json!(negative));
        }
        for (key, value) in &settings.extra {
            values.entry(key.as_str()).or_insert_with(|| value.clone());
        }
        let mut graph = self.graph.clone();
        for (name, targets) in &self.bindings {
            let Some(value) = values.get(name.as_str()) else {
                continue;
            };
            for (node, input) in targets {
                let Some(slot) = graph
                    .get_mut(node)
                    .and_then(|n| n.get_mut("inputs"))
                    .and_then(|i| i.get_mut(input))
                else {
                    return fail(msg!(
                        "error.preset.missing_input",
                        name = name,
                        target = format!("{node}.{input}")
                    ));
                };
                *slot = value.clone();
            }
        }
        self.insert_loras(&mut graph, &active)?;
        Ok(Built {
            graph: Value::Object(graph),
            positive,
            negative,
        })
    }

    /// 켜진 LoRA를 순서대로 잇고, 원래 모델(과 CLIP)을 쓰던 입력을 마지막 LoRA 출력으로 바꾼다.
    fn insert_loras(&self, graph: &mut Map<String, Value>, loras: &[&Lora]) -> Result<()> {
        if loras.is_empty() {
            return Ok(());
        }
        let with_clip = match self.lora.mode.as_str() {
            "model_clip" => true,
            "model_only" => false,
            other => return fail(msg!("error.preset.lora_mode", mode = other)),
        };
        let original_model = json!([self.lora.model_source.0, self.lora.model_source.1]);
        let original_clip = match (&self.lora.clip_source, with_clip) {
            (Some(source), true) => Some(json!([source.0, source.1])),
            (None, true) => return fail("error.preset.clip_source"),
            _ => None,
        };
        let mut model = original_model.clone();
        let mut clip = original_clip.clone();
        let mut added = Vec::new();
        // LoRA Manager는 `LoraLoaderModelOnly`의 사용을 세지 않는다. 긍정 글이 쓰는 CLIP을 찾으면 CLIP 강도 0의
        // `LoraLoader`로 잇는다. 모델에 하는 일은 같고, 그 CLIP 출력은 아무 데도 잇지 않는다
        let unused_clip = if with_clip {
            None
        } else {
            self.bindings
                .get("positive")
                .and_then(|targets| targets.first())
                .and_then(|(node, _)| graph.get(node)?.get("inputs")?.get("clip"))
                .filter(|link| link.is_array())
                .cloned()
        };
        for (index, lora) in loras.iter().enumerate() {
            let id = format!("lora_{}", index + 1);
            if graph.contains_key(&id) {
                return fail(msg!("error.preset.node_exists", id = id));
            }
            if !lora.strength_model.is_finite() || lora.strength_model.abs() > 10.0 {
                return fail(msg!("error.generate.lora_strength", name = lora.name));
            }
            let mut inputs = json!({"model": model, "lora_name": lora.name, "strength_model": lora.strength_model});
            if with_clip {
                inputs["clip"] = clip.clone().unwrap_or(Value::Null);
                inputs["strength_clip"] = json!(lora.strength_clip.unwrap_or(lora.strength_model));
            }
            if let Some(link) = &unused_clip {
                inputs["clip"] = link.clone();
                inputs["strength_clip"] = json!(0.0);
            }
            let class = if with_clip || unused_clip.is_some() {
                "LoraLoader"
            } else {
                "LoraLoaderModelOnly"
            };
            graph.insert(id.clone(), json!({"class_type": class, "inputs": inputs, "_meta": {"title": format!("LoRA {}", index + 1)}}));
            model = json!([id, 0]);
            if with_clip {
                clip = Some(json!([id, 1]));
            }
            added.push(id);
        }
        for (id, node) in graph.iter_mut() {
            if added.contains(id) {
                continue;
            }
            let Some(inputs) = node.get_mut("inputs").and_then(Value::as_object_mut) else {
                continue;
            };
            for value in inputs.values_mut() {
                if *value == original_model {
                    *value = model.clone();
                } else if original_clip.as_ref() == Some(value) {
                    *value = clip.clone().unwrap_or(Value::Null);
                }
            }
        }
        Ok(())
    }

    /// 이 프리셋에서 쓸 수 있는 파일인지. 정보 파일의 `base_model`을 먼저 보고,
    /// 값이 없거나 알 수 없으면 계열 폴더로 판단한다.
    fn accepts(&self, folder: &str, name: &str, base_model: &str) -> bool {
        let base_model = base_model.trim();
        let unknown = ["", "Unknown", "Other"]
            .iter()
            .any(|x| base_model.eq_ignore_ascii_case(x));
        if unknown || self.base_models.is_empty() {
            inside(name, folder)
        } else {
            self.base_models
                .iter()
                .any(|b| b.eq_ignore_ascii_case(base_model))
        }
    }

    pub fn accepts_model(&self, name: &str, base_model: &str) -> bool {
        self.accepts(&self.models.folder, name, base_model)
    }

    /// 전용 노드가 필요한 폴더의 LoRA는 계열이 맞아도 쓰지 않는다
    pub fn accepts_lora(&self, name: &str, base_model: &str) -> bool {
        !self.lora.exclude_folders.iter().any(|f| inside(name, f))
            && self.accepts(&self.lora.folder, name, base_model)
    }
}

fn inside(name: &str, folder: &str) -> bool {
    name.strip_prefix(folder)
        .is_some_and(|rest| rest.starts_with('\\') || rest.starts_with('/'))
}
