//! 업스케일 정의(`upscalers\*.json`). 생성 프리셋처럼 그래프와 모델을 파일에 두어 코드를 고치지 않고 바꾼다.
//!
//! 모델은 `.safetensors`만 받는다. `.pth`, `.ckpt` 같은 형식은 파일을 여는 것만으로 코드가 실행될 수 있다.

use crate::{Context, Result, fail, msg};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::Path;

pub const MIN_FACTOR: f64 = 1.5;
pub const MAX_FACTOR: f64 = 4.0;
pub const FACTOR_STEP: f64 = 0.5;
pub const DEFAULT_FACTOR: f64 = 2.0;
/// 목록에 보이는 순서. 첫째가 기본
pub const METHODS: [&str; 2] = ["seedvr2", "realesrgan"];

/// 눈금에 맞춘다.
pub fn snap(factor: f64) -> f64 {
    if !factor.is_finite() {
        return DEFAULT_FACTOR;
    }
    ((factor / FACTOR_STEP).round() * FACTOR_STEP).clamp(MIN_FACTOR, MAX_FACTOR)
}

/// 결과의 대략적인 크기. ComfyUI 노드의 반올림에 따라 몇 픽셀 다를 수 있다.
pub fn output_size(width: u32, height: u32, factor: f64) -> (u32, u32) {
    (
        (f64::from(width) * factor).round() as u32,
        (f64::from(height) * factor).round() as u32,
    )
}

#[derive(Debug, Clone, Deserialize)]
pub struct ModelFile {
    pub node: String,
    pub input: String,
    /// ComfyUI 목록의 이름. 계열 전용 파일은 하위 폴더를 포함한다
    pub file: String,
    /// 모델 폴더 아래의 위치
    pub folder: String,
    pub license: String,
    pub source: String,
    #[serde(default)]
    pub revision: Option<String>,
    /// 내려받기 기능이 생기면 받은 파일을 이 값으로 확인한다
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Upscaler {
    pub format: String,
    pub schema_version: u32,
    pub id: String,
    pub graph: Map<String, Value>,
    pub bindings: HashMap<String, Vec<(String, String)>>,
    /// 모델이 정해진 배율로 키우는 방식이면 그 배율. 원하는 배율은 크기를 다시 줄여 맞춘다
    pub model_scale: f64,
    pub models: Vec<ModelFile>,
}

const UNSAFE_ENDINGS: [&str; 6] = [".pth", ".ckpt", ".pt", ".bin", ".pkl", ".pickle"];

fn unsafe_file(value: &Value) -> Option<&str> {
    match value {
        Value::String(text) => {
            let lower = text.to_lowercase();
            UNSAFE_ENDINGS
                .iter()
                .any(|end| lower.ends_with(end))
                .then_some(text.as_str())
        }
        Value::Array(items) => items.iter().find_map(unsafe_file),
        Value::Object(items) => items.values().find_map(unsafe_file),
        _ => None,
    }
}

impl Upscaler {
    pub fn load(root: &Path, id: &str) -> Result<Upscaler> {
        if !METHODS.contains(&id) {
            return fail(msg!("error.upscale.unknown", id = id));
        }
        let path = crate::paths::resources(root)
            .join("upscalers")
            .join(format!("{id}.json"));
        let text =
            std::fs::read(&path).context(msg!("error.upscale.read", path = path.display()))?;
        let upscaler: Upscaler = serde_json::from_slice(&text).context("error.upscale.shape")?;
        upscaler.check(id)?;
        Ok(upscaler)
    }

    fn check(&self, id: &str) -> Result<()> {
        let bound = ["image", "factor", "filename_prefix"]
            .iter()
            .all(|name| self.bindings.contains_key(*name));
        if self.format != "prompt-atelier/upscaler"
            || self.schema_version != 1
            || self.id != id
            || !bound
            || self.model_scale.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater)
        {
            return fail("error.upscale.shape");
        }
        if let Some(file) = self.graph.values().find_map(unsafe_file) {
            return fail(msg!("error.upscale.unsafe", file = file));
        }
        for model in &self.models {
            if !model.file.to_lowercase().ends_with(".safetensors") {
                return fail(msg!("error.upscale.unsafe", file = model.file));
            }
        }
        // 그래프가 읽는 모델 파일은 모두 목록에 있어야 한다. 안내와 확인이 빠지지 않게 한다
        for node in self.graph.values() {
            for value in node["inputs"]
                .as_object()
                .into_iter()
                .flat_map(|inputs| inputs.values())
            {
                if let Some(file) = value
                    .as_str()
                    .filter(|v| v.to_lowercase().ends_with(".safetensors"))
                    && !self.models.iter().any(|m| m.file == file)
                {
                    return fail("error.upscale.shape");
                }
            }
        }
        Ok(())
    }

    /// `image`는 ComfyUI의 LoadImage가 읽는 이름
    pub fn build(&self, image: &str, factor: f64, filename_prefix: &str) -> Result<Value> {
        let values = [
            ("image", json!(image)),
            ("factor", json!(snap(factor) / self.model_scale)),
            ("filename_prefix", json!(filename_prefix)),
        ];
        let mut graph = self.graph.clone();
        for (name, value) in values {
            for (node, input) in self.bindings.get(name).into_iter().flatten() {
                let Some(slot) = graph
                    .get_mut(node)
                    .and_then(|n| n.get_mut("inputs"))
                    .and_then(|i| i.get_mut(input))
                else {
                    return fail("error.upscale.shape");
                };
                *slot = value.clone();
            }
        }
        Ok(Value::Object(graph))
    }

    /// 없는 모델. `has`는 ComfyUI의 그 입력 목록에 파일이 있는지 답한다.
    pub fn missing(&self, mut has: impl FnMut(&ModelFile) -> bool) -> Vec<ModelFile> {
        self.models.iter().filter(|m| !has(m)).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
    }

    #[test]
    fn factor_snaps_to_half_steps_within_the_range() {
        for (given, expected) in [
            (0.0, 1.5),
            (1.6, 1.5),
            (1.75, 2.0),
            (2.2, 2.0),
            (2.26, 2.5),
            (3.9, 4.0),
            (9.0, 4.0),
            (f64::NAN, 2.0),
        ] {
            assert_eq!(snap(given), expected, "{given}");
        }
        assert_eq!(output_size(832, 1216, 1.5), (1248, 1824));
    }

    #[test]
    fn shipped_definitions_load_and_take_the_values() {
        let seed = Upscaler::load(&root(), "seedvr2").unwrap();
        let graph = seed
            .build("a/b.png [output]", 2.5, "Atelier/x/v1_up")
            .unwrap();
        assert_eq!(graph["load"]["inputs"]["image"], "a/b.png [output]");
        assert_eq!(graph["resize"]["inputs"]["resize_type.multiplier"], 2.5);
        assert_eq!(
            graph["save"]["inputs"]["filename_prefix"],
            "Atelier/x/v1_up"
        );
        let quick = Upscaler::load(&root(), "realesrgan").unwrap();
        // 4배 모델 × 0.5 = 2배, 4배는 그대로
        assert_eq!(
            quick.build("x.png", 2.0, "p").unwrap()["scale"]["inputs"]["scale_by"],
            0.5
        );
        assert_eq!(
            quick.build("x.png", 4.0, "p").unwrap()["scale"]["inputs"]["scale_by"],
            1.0
        );
        assert_eq!(
            quick.missing(|_| false)[0].file,
            "RealESRGAN_x4plus.safetensors"
        );
        assert!(quick.missing(|_| true).is_empty());
        assert!(Upscaler::load(&root(), "../x").is_err());
    }

    #[test]
    fn pickle_formats_are_refused_anywhere_in_a_definition() {
        let mut upscaler = Upscaler::load(&root(), "realesrgan").unwrap();
        upscaler.graph["model"]["inputs"]["model_name"] = json!("RealESRGAN_x4plus.pth");
        assert!(
            upscaler
                .check("realesrgan")
                .unwrap_err()
                .is("error.upscale.unsafe")
        );
        let mut upscaler = Upscaler::load(&root(), "realesrgan").unwrap();
        upscaler.models[0].file = "model.CKPT".into();
        assert!(upscaler.check("realesrgan").is_err());
        // 목록에 없는 모델을 읽는 그래프도 거부한다
        let mut upscaler = Upscaler::load(&root(), "realesrgan").unwrap();
        upscaler.graph["model"]["inputs"]["model_name"] = json!("other.safetensors");
        assert!(
            upscaler
                .check("realesrgan")
                .unwrap_err()
                .is("error.upscale.shape")
        );
    }
}
