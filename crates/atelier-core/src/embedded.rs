//! ComfyUI가 PNG에 함께 저장한 생성 그래프에서 프롬프트와 설정을 읽는다.

use crate::model::{Block, BlockOrigin, Lora, SeedMode, Version};
use crate::profile::Profile;
use serde_json::{Map, Value};
use std::path::Path;

/// 그림에서 읽은 값. 알 수 없는 것은 비워 둔다.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Recipe {
    pub positive: String,
    pub negative: String,
    pub model: Option<String>,
    /// 모델에 가까운 것부터가 아니라 적용한 순서
    pub loras: Vec<(String, f64, Option<f64>)>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub steps: Option<u32>,
    pub cfg: Option<f64>,
    pub sampler: Option<String>,
    pub scheduler: Option<String>,
    pub seed: Option<u64>,
    pub clip_skip: Option<i64>,
}

/// 그림 파일의 생성 정보. PNG가 아니거나 읽을 수 있는 정보가 없으면 `None`.
pub fn read(path: &Path) -> Option<Recipe> {
    let bytes = std::fs::read(path).ok()?;
    recipe(&serde_json::from_str(&png_text(&bytes, "prompt")?).ok()?)
}

/// PNG의 글 조각(tEXt, 압축하지 않은 iTXt) 가운데 `key`의 값.
fn png_text(bytes: &[u8], key: &str) -> Option<String> {
    let mut rest = bytes.strip_prefix(b"\x89PNG\r\n\x1a\n")?;
    while rest.len() >= 12 {
        let length = u32::from_be_bytes(rest[..4].try_into().ok()?) as usize;
        let kind = &rest[4..8];
        let data = rest.get(8..8usize.checked_add(length)?)?;
        if (kind == b"tEXt" || kind == b"iTXt")
            && let Some(value) = data
                .strip_prefix(key.as_bytes())
                .and_then(|d| d.strip_prefix(&[0]))
        {
            let value = if kind == b"iTXt" {
                // 압축 여부, 압축 방식, 언어, 번역한 이름 다음에 글이 온다
                if value.first() != Some(&0) {
                    return None;
                }
                value.get(2..)?.splitn(3, |b| *b == 0).nth(2)?
            } else {
                value
            };
            return Some(String::from_utf8_lossy(value).into_owned());
        }
        rest = rest.get(12usize.checked_add(length)?..)?;
    }
    None
}

type Graph = Map<String, Value>;

fn inputs<'a>(graph: &'a Graph, id: &str) -> Option<&'a Map<String, Value>> {
    graph.get(id)?.get("inputs")?.as_object()
}

/// `[노드, 출력]` 모양의 연결이 가리키는 노드
fn linked(value: Option<&Value>) -> Option<&str> {
    value?.as_array()?.first()?.as_str()
}

/// 값이 연결이면 그 노드의 같은 이름(또는 `value`) 값을 따라간다
fn literal<'a>(graph: &'a Graph, node: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    let mut value = node.get(name)?;
    for _ in 0..8 {
        let Some(id) = linked(Some(value)) else {
            return Some(value);
        };
        let next = inputs(graph, id)?;
        value = next
            .get(name)
            .or_else(|| next.get("value"))
            .or_else(|| next.get("string"))
            .or_else(|| next.get("text"))?;
    }
    None
}

/// 글 값. 글을 이어 붙이는 노드를 거치면 같은 순서로 잇는다.
fn string_of(graph: &Graph, value: &Value, depth: usize) -> Option<String> {
    if let Some(text) = value.as_str() {
        return Some(text.to_owned());
    }
    if depth >= 16 {
        return None;
    }
    let node = inputs(graph, linked(Some(value))?)?;
    let part = |name: &str| node.get(name).and_then(|v| string_of(graph, v, depth + 1));
    if node.contains_key("string_a") {
        let delimiter = part("delimiter").unwrap_or_default();
        let both: Vec<String> = [part("string_a")?, part("string_b")?]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect();
        return Some(both.join(&delimiter));
    }
    ["value", "string", "text", "prompt"]
        .iter()
        .find_map(|name| part(name))
}

fn text_of(graph: &Graph, start: Option<&Value>) -> String {
    let mut id = linked(start);
    for _ in 0..16 {
        let Some(at) = id else { break };
        if graph
            .get(at)
            .and_then(|n| n.get("class_type"))
            .and_then(Value::as_str)
            == Some("ConditioningZeroOut")
        {
            break;
        }
        let Some(node) = inputs(graph, at) else { break };
        if let Some(text) = ["text", "text_g", "prompt"]
            .iter()
            .find_map(|name| string_of(graph, node.get(*name)?, 0))
        {
            return text;
        }
        id = ["conditioning", "positive", "conditioning_to"]
            .iter()
            .find_map(|name| linked(node.get(*name)));
    }
    String::new()
}

fn recipe(value: &Value) -> Option<Recipe> {
    let graph = value.as_object()?;
    let samplers: Vec<&Map<String, Value>> = graph
        .keys()
        .filter_map(|id| inputs(graph, id))
        .filter(|n| {
            n.contains_key("steps")
                && n.contains_key("sampler_name")
                && (n.contains_key("positive") || n.contains_key("context"))
        })
        .collect();
    // 두 번 돌리는 그래프에서는 빈 잠재 이미지에서 시작하는 첫 번째 것을 고른다
    let first = samplers.iter().find(|n| {
        linked(n.get("latent_image"))
            .and_then(|id| inputs(graph, id))
            .is_some_and(|l| l.contains_key("width"))
    });
    let node = *first.or_else(|| samplers.first())?;
    // Efficiency 노드는 프롬프트·모델·크기를 로더에 두고 샘플러에는 `context`로 넘긴다
    let source = if node.contains_key("positive") {
        node
    } else {
        loader(graph, node)?
    };
    let from_loader =
        node.get("set_seed_cfg_sampler").and_then(Value::as_str) == Some("from context");
    let values = if from_loader { source } else { node };
    let number = |name: &str| literal(graph, values, name).and_then(Value::as_f64);
    let word = |name: &str| {
        literal(graph, values, name)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };
    let mut found = Recipe {
        positive: text_of(graph, source.get("positive")),
        negative: text_of(graph, source.get("negative")),
        steps: literal(graph, node, "steps")
            .and_then(Value::as_u64)
            .map(|v| v as u32),
        cfg: number("cfg"),
        sampler: word("sampler_name"),
        scheduler: word("scheduler"),
        seed: literal(graph, values, "seed")
            .or_else(|| literal(graph, values, "noise_seed"))
            .and_then(Value::as_u64),
        ..Recipe::default()
    };
    if found.positive.trim().is_empty() {
        return None;
    }
    read_model(graph, source, &mut found);
    if source.contains_key("image_width") {
        let size = |name: &str| {
            literal(graph, source, name)
                .and_then(Value::as_u64)
                .map(|v| v as u32)
        };
        (found.width, found.height) = (size("image_width"), size("image_height"));
    }
    let mut id = linked(node.get("latent_image"));
    for _ in 0..16 {
        let Some(at) = id else { break };
        let Some(step) = inputs(graph, at) else { break };
        let size = |name: &str| {
            literal(graph, step, name)
                .and_then(Value::as_u64)
                .map(|v| v as u32)
        };
        if let (Some(width), Some(height)) = (size("width"), size("height")) {
            (found.width, found.height) = (Some(width), Some(height));
            break;
        }
        id = ["samples", "latent_image", "latent"]
            .iter()
            .find_map(|n| linked(step.get(*n)));
    }
    found.clip_skip = graph
        .keys()
        .filter_map(|id| inputs(graph, id))
        .find_map(|n| n.get("stop_at_clip_layer").and_then(Value::as_i64));
    Some(found)
}

/// `context`를 거슬러 올라가 프롬프트를 가진 노드를 찾는다
fn loader<'a>(graph: &'a Graph, sampler: &'a Map<String, Value>) -> Option<&'a Map<String, Value>> {
    let mut node = sampler;
    for _ in 0..16 {
        if node.contains_key("positive") {
            return Some(node);
        }
        node = inputs(
            graph,
            ["context", "base_ctx"]
                .iter()
                .find_map(|n| linked(node.get(*n)))?,
        )?;
    }
    None
}

/// 모델 연결을 거슬러 올라가며 LoRA와 모델 파일 이름을 모은다
fn read_model(graph: &Graph, start: &Map<String, Value>, found: &mut Recipe) {
    let mut node = start;
    for _ in 0..64 {
        found.loras.splice(0..0, loras_of(graph, node));
        // 로더의 이름 칸에는 「바깥 모델 입력」 같은 안내 글이 올 수 있어 파일 이름만 받는다
        let file = ["unet_name", "ckpt_name"]
            .iter()
            .filter_map(|n| node.get(*n).and_then(Value::as_str))
            .find(|name| {
                [".safetensors", ".ckpt", ".pt", ".gguf", ".sft"]
                    .iter()
                    .any(|e| name.to_lowercase().ends_with(e))
            });
        if let Some(name) = file {
            found.model = Some(name.to_owned());
            return;
        }
        let Some(next) = ["model", "context_opt", "context"]
            .iter()
            .find_map(|n| linked(node.get(*n)))
            .and_then(|id| inputs(graph, id))
        else {
            return;
        };
        node = next;
    }
}

/// 한 노드가 더하는 LoRA. 묶음(LoRA Stacker)은 적용 순서대로.
fn loras_of(graph: &Graph, node: &Map<String, Value>) -> Vec<(String, f64, Option<f64>)> {
    let number = |name: &str| node.get(name).and_then(Value::as_f64);
    if let Some(name) = node
        .get("lora_name")
        .and_then(Value::as_str)
        .filter(|n| *n != "None")
    {
        let strength = number("strength_model")
            .or_else(|| number("lora_model_strength"))
            .unwrap_or(1.0);
        return vec![(name.to_owned(), strength, number("strength_clip"))];
    }
    let Some(stack) = linked(node.get("lora_stack")).and_then(|id| inputs(graph, id)) else {
        return Vec::new();
    };
    let simple = stack.get("input_mode").and_then(Value::as_str) == Some("simple");
    let count = stack
        .get("lora_count")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(64);
    (1..=count)
        .filter_map(|i| {
            let name = stack
                .get(&format!("lora_name_{i}"))?
                .as_str()
                .filter(|n| *n != "None")?;
            if stack
                .get(&format!("lora_name_{i}_toggle"))
                .and_then(Value::as_bool)
                == Some(false)
            {
                return None;
            }
            let value = |key: &str| stack.get(&format!("{key}_{i}")).and_then(Value::as_f64);
            let strength = value(if simple { "lora_wt" } else { "model_str" }).unwrap_or(1.0);
            Some((
                name.to_owned(),
                strength,
                if simple { None } else { value("clip_str") },
            ))
        })
        .collect()
}

/// 읽은 값을 테이크에 덮어쓴다. `models`·`loras`는 ComfyUI가 아는 이름을 찾는 함수이고,
/// 찾지 못한 모델과 LoRA는 건너뛴다. 맞는 생성 프리셋이 없으면 모델과 LoRA는 그대로 둔다.
pub fn apply(
    version: &mut Version,
    recipe: &Recipe,
    profiles: &[Profile],
    model: &dyn Fn(&Profile, &str) -> Option<String>,
    lora: &dyn Fn(&str) -> Option<String>,
) {
    let current = version
        .settings
        .as_ref()
        .map(|s| s.profile.clone())
        .unwrap_or_default();
    let fits = |p: &&Profile| {
        recipe
            .model
            .as_deref()
            .is_some_and(|m| p.accepts_model(m, ""))
    };
    let matched = profiles
        .iter()
        .find(|p| p.id == current && fits(p))
        .or_else(|| profiles.iter().find(fits));
    let profile = matched.or_else(|| profiles.iter().find(|p| p.id == current));
    if let Some(profile) = profile
        && version
            .settings
            .as_ref()
            .is_none_or(|s| s.profile != profile.id)
    {
        version.settings = profile.default_settings().ok();
    }
    if let Some(settings) = version.settings.as_mut() {
        if let (Some(profile), Some(name)) = (matched, recipe.model.as_deref())
            && let Some(found) = model(profile, name)
        {
            settings.model = found;
        }
        if matched.is_some() {
            settings.loras = recipe
                .loras
                .iter()
                .filter_map(|(name, strength, clip)| {
                    Some(Lora {
                        name: lora(name)?,
                        enabled: true,
                        strength_model: *strength,
                        strength_clip: *clip,
                        trigger: String::new(),
                    })
                })
                .collect();
        }
        settings.width = recipe.width.unwrap_or(settings.width);
        settings.height = recipe.height.unwrap_or(settings.height);
        // 직접 고른 크기이므로 종횡비 지정은 푼다
        settings.extra.remove(crate::resolution::ASPECT_KEY);
        settings.extra.remove(crate::resolution::MP_KEY);
        settings.steps = recipe.steps.unwrap_or(settings.steps);
        settings.cfg = recipe.cfg.unwrap_or(settings.cfg);
        if let Some(value) = &recipe.sampler {
            settings.sampler = value.clone();
        }
        if let Some(value) = &recipe.scheduler {
            settings.scheduler = value.clone();
        }
        if let Some(seed) = recipe.seed {
            settings.seed = seed;
            settings.seed_mode = SeedMode::Fixed;
        }
        if let Some(skip) = recipe
            .clip_skip
            .filter(|_| settings.extra.contains_key("clip_skip"))
        {
            settings.extra.insert("clip_skip".into(), skip.into());
        }
    }
    // 생성할 때 다시 붙는 프리셋의 접두어는 뺀다
    let prefix = profile.map_or("", |p| p.prompt.positive_prefix.as_str());
    let positive = recipe
        .positive
        .strip_prefix(prefix)
        .unwrap_or(&recipe.positive)
        .to_owned();
    for name in crate::model::BLOCK_NAMES {
        if let Some(block) = version.blocks.get_mut(name) {
            *block = Block {
                origin: BlockOrigin::Manual,
                ..Block::default()
            };
        }
    }
    version.positive_override = Some(positive);
    version.negative = match profile {
        Some(p) if !p.prompt.negative_supported || p.prompt.negative_default == recipe.negative => {
            String::new()
        }
        _ => recipe.negative.clone(),
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::VersionOrigin;

    fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = (data.len() as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&[0; 4]);
        out
    }

    #[test]
    fn reads_the_efficiency_node_layout() {
        let graph = serde_json::json!({
            "1": {"class_type": "UNETLoader", "inputs": {"unet_name": "K\\m.safetensors"}},
            "4": {"class_type": "Ext Model Input", "inputs": {"model": ["1", 0], "lora_stack": ["37", 0]}},
            "5": {"class_type": "Simple Text", "inputs": {"text": "a snow woman"}},
            "8": {"class_type": "Efficient Loader", "inputs": {"ckpt_name": "ext model input", "context_opt": ["4", 0],
                "positive": ["5", 0], "negative": "", "seed": 7, "cfg": 1.0, "sampler_name": "euler", "scheduler": "normal",
                "image_width": 768, "image_height": 1344}},
            "10": {"class_type": "KSampler (Efficient)", "inputs": {"set_seed_cfg_sampler": "from context", "seed": 9,
                "steps": 8, "sampler_name": "lcm", "context": ["8", 0]}},
            "37": {"class_type": "LoRA Stacker", "inputs": {"input_mode": "simple", "lora_count": 2, "lora_name_1": "x", "lora_wt_1": 1.5,
                "lora_name_2": "None"}},
        });
        let found = recipe(&graph).unwrap();
        assert_eq!(
            (found.positive.as_str(), found.model.as_deref()),
            ("a snow woman", Some("K\\m.safetensors"))
        );
        assert_eq!(
            (
                found.seed,
                found.steps,
                found.width,
                found.sampler.as_deref()
            ),
            (Some(7), Some(8), Some(768), Some("euler"))
        );
        assert_eq!(found.loras, [("x".to_owned(), 1.5, None)]);
    }

    #[test]
    fn follows_joined_strings() {
        let graph = serde_json::json!({
            "1": {"inputs": {"value": "a fox"}},
            "2": {"inputs": {"string_a": ["1", 0], "string_b": "at night", "delimiter": ", "}},
            "3": {"inputs": {"text": ["2", 0]}},
        });
        assert_eq!(
            text_of(
                graph.as_object().unwrap(),
                Some(&serde_json::json!(["3", 0]))
            ),
            "a fox, at night"
        );
    }

    #[test]
    fn reads_text_chunks() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend(chunk(b"tEXt", b"workflow\0{}"));
        png.extend(chunk(b"iTXt", b"prompt\0\0\0\0\0{\"a\":1}"));
        assert_eq!(png_text(&png, "prompt").as_deref(), Some("{\"a\":1}"));
        assert_eq!(png_text(&png, "workflow").as_deref(), Some("{}"));
        assert_eq!(
            png_text(b"\x89PNG\r\n\x1a\n\xff\xff\xff\xffxxxx", "prompt"),
            None
        );
    }

    /// 실제 프리셋 그래프로 만든 것을 다시 읽으면 같은 값이 나온다
    #[test]
    fn what_a_preset_builds_is_read_back() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let profiles: Vec<Profile> = ["anima-basic", "krea2-basic", "sdxl-basic"]
            .iter()
            .map(|id| Profile::load(&root, id).unwrap())
            .collect();
        for profile in &profiles {
            let mut settings = profile.default_settings().unwrap();
            settings.model = format!("{}\\m.safetensors", profile.models.folder);
            settings.loras = vec![
                Lora {
                    name: "a".into(),
                    enabled: true,
                    strength_model: 0.5,
                    strength_clip: None,
                    trigger: String::new(),
                },
                Lora {
                    name: "b".into(),
                    enabled: true,
                    strength_model: 0.8,
                    strength_clip: None,
                    trigger: String::new(),
                },
            ];
            (settings.width, settings.height, settings.steps) = (832, 1216, 17);
            let built = profile.build("a red fox", "", &settings, 42, "x").unwrap();
            let found = recipe(&built.graph).unwrap();
            assert_eq!(
                (found.seed, found.width, found.height, found.steps),
                (Some(42), Some(832), Some(1216), Some(17)),
                "{}",
                profile.id
            );
            assert_eq!(
                found.model.as_deref(),
                Some(settings.model.as_str()),
                "{}",
                profile.id
            );
            assert_eq!(
                found.loras.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(),
                ["a", "b"]
            );

            let mut version = crate::store::blank_version("v1", None, VersionOrigin::Manual, "now");
            version.blocks.subject.auto = "old".into();
            apply(
                &mut version,
                &found,
                &profiles,
                &|_, name| Some(name.to_owned()),
                &|name| (name != "b").then(|| name.to_owned()),
            );
            let applied = version.settings.as_ref().unwrap();
            assert_eq!(applied.profile, profile.id);
            assert_eq!(
                (applied.seed, applied.seed_mode, applied.loras.len()),
                (42, SeedMode::Fixed, 1)
            );
            assert_eq!(
                version.render(),
                "a red fox",
                "접두어는 한 번만 붙는다: {}",
                profile.id
            );
            assert_eq!(version.negative, "");
        }
    }
}
