//! 내려받을 수 있는 모델의 목록(`catalog\*.json`).
//!
//! 새 계열은 목록 파일과 생성 프리셋(`profiles\`)을 더해 지원한다. 사용자가 파일을 더할 수 있으므로
//! 여기서 형식을 강제한다: Hugging Face의 고정한 커밋과 SHA256, 그리고 실행 코드를 담을 수 없는 형식만
//! 받는다(모델은 `.safetensors`, 태그 모델은 `.onnx`와 `.csv`).

use crate::config::Config;
use crate::{Context, Result, fail, msg};
use serde::Deserialize;
use std::path::{Component, Path, PathBuf};

/// 받는 파일의 종류. 이름은 ComfyUI의 모델 폴더 이름이다.
pub const KINDS: [&str; 6] = [
    "diffusion_models",
    "checkpoints",
    "text_encoders",
    "vae",
    "upscale_models",
    "vae_approx",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// 이 계열을 쓰려면 필요하다
    Required,
    /// 필수 파일을 대신해 고를 수 있다
    Variant,
}

#[derive(Debug, Clone, Deserialize)]
pub struct License {
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub non_commercial: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub role: Role,
    pub kind: String,
    /// 종류 폴더 아래의 저장 위치. 한 계열만 쓰는 파일은 계열 폴더에 둔다
    pub file: String,
    /// 같은 파일이 이 이름으로 있어도 가진 것으로 본다
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Hugging Face 저장소 `만든이/이름`
    pub repo: String,
    /// 40자리 커밋. 저장소의 내용이 바뀌어도 같은 파일을 받는다
    pub revision: String,
    /// 저장소 안의 파일 위치
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub license: License,
    /// 안내 문장의 번역 키. 없으면 `note`를 그대로 보인다
    #[serde(default)]
    pub note_key: Option<String>,
    #[serde(default)]
    pub note: String,
    /// 태그 모델(`wd14`)에만 있다
    #[serde(default)]
    pub labels: Option<Labels>,
}

/// 태그 모델과 함께 받는 태그 이름 파일. 모델과 같은 저장소·커밋에 있고, 모델 이름에 `.csv`를 붙여 둔다
#[derive(Debug, Clone, Deserialize)]
pub struct Labels {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// 이미지 분석에 쓰는 Ollama 모델. Ollama가 직접 받고 확인한다.
#[derive(Debug, Clone, Deserialize)]
pub struct OllamaEntry {
    pub id: String,
    pub name: String,
    pub model: String,
    pub size: u64,
    pub license: License,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Group {
    pub format: String,
    pub schema_version: u32,
    pub id: String,
    /// 화면에 보이는 계열 이름
    pub title: String,
    #[serde(default)]
    pub order: u32,
    #[serde(default)]
    pub files: Vec<Entry>,
    #[serde(default)]
    pub ollama: Vec<OllamaEntry>,
}

#[derive(Debug, Clone, Default)]
pub struct Catalog {
    pub groups: Vec<Group>,
}

/// 폴더 밖으로 나가지 않는 상대 경로
fn plain_relative(text: &str) -> bool {
    !text.is_empty()
        && !text.contains(':')
        && !text.starts_with(['/', '\\'])
        && text
            .split(['/', '\\'])
            .all(|part| !part.is_empty() && part != "..")
        && Path::new(text)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
}

fn url_safe(text: &str) -> bool {
    text.bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"._-/".contains(&b))
        && text.split('/').all(|p| !p.is_empty() && p != "..")
}

fn ends_with(name: &str, extension: &str) -> bool {
    name.to_ascii_lowercase().ends_with(extension)
}

fn safetensors(name: &str) -> bool {
    ends_with(name, ".safetensors")
}

fn hex(text: &str, length: usize) -> bool {
    text.len() == length
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Entry {
    fn check(&self) -> bool {
        let tagger = self.kind == crate::tagger::KIND;
        // 형식은 종류가 정한다
        let format = |name: &str| {
            if tagger {
                ends_with(name, ".onnx")
            } else {
                safetensors(name)
            }
        };
        let labels = match &self.labels {
            Some(l) => {
                tagger
                    && url_safe(&l.path)
                    && ends_with(&l.path, ".csv")
                    && hex(&l.sha256, 64)
                    && l.size > 0
            }
            None => !tagger,
        };
        labels
            && (tagger || KINDS.contains(&self.kind.as_str()))
            && plain_relative(&self.file)
            && format(&self.file)
            && format(&self.path)
            && self.aliases.iter().all(|a| plain_relative(a) && format(a))
            && url_safe(&self.repo)
            && self.repo.split('/').count() == 2
            && url_safe(&self.path)
            && hex(&self.revision, 40)
            && hex(&self.sha256, 64)
            && self.size > 0
            && self.license.url.starts_with("https://")
    }

    /// 받는 주소. 고정한 커밋의 파일을 가리킨다.
    pub fn url(&self) -> String {
        format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            self.repo, self.revision, self.path
        )
    }

    pub fn page(&self) -> String {
        format!(
            "https://huggingface.co/{}/tree/{}",
            self.repo, self.revision
        )
    }

    /// 이 파일로 인정하는 이름들. 저장할 이름이 첫째
    pub fn names(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.file.as_str()).chain(self.aliases.iter().map(String::as_str))
    }

    pub fn destination(&self, config: &Config) -> PathBuf {
        kind_folder(config, &self.kind).join(self.file.replace('/', "\\"))
    }

    /// ComfyUI 목록에서 이 파일을 찾는다. 정한 이름이 없으면 파일 이름이 같은 것을 쓴다(폴더 구성이 다른 설치).
    pub fn find_in<'a>(&self, list: &'a [String]) -> Option<&'a String> {
        let same = |a: &str, b: &str| {
            a.replace('/', "\\")
                .eq_ignore_ascii_case(&b.replace('/', "\\"))
        };
        let base = |name: &str| {
            name.rsplit(['/', '\\'])
                .next()
                .unwrap_or(name)
                .to_ascii_lowercase()
        };
        self.names()
            .find_map(|name| list.iter().find(|item| same(item, name)))
            .or_else(|| list.iter().find(|item| base(item) == base(&self.file)))
    }
}

/// 옵션에서 정한 종류별 폴더. 비어 있으면 모델 폴더 아래의 표준 이름, 상대 경로는 모델 폴더 기준.
pub fn kind_folder(config: &Config, kind: &str) -> PathBuf {
    if kind == crate::tagger::KIND {
        return crate::tagger::folder(config);
    }
    let chosen = config
        .model_folders
        .get(kind)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or(kind);
    let path = PathBuf::from(chosen);
    if path.is_absolute() {
        path
    } else {
        config.model_root.join(path)
    }
}

impl Catalog {
    /// 읽지 못한 목록 파일은 건너뛰고 알린다.
    pub fn load(root: &Path) -> (Catalog, Vec<String>) {
        let mut groups = Vec::new();
        let mut problems = Vec::new();
        for entry in std::fs::read_dir(crate::paths::resources(root).join("catalog"))
            .into_iter()
            .flatten()
            .flatten()
        {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "json") {
                continue;
            }
            match read_group(&path) {
                Ok(group) => groups.push(group),
                Err(error) => problems.push(error.to_string()),
            }
        }
        groups.sort_by(|a: &Group, b| a.order.cmp(&b.order).then_with(|| a.id.cmp(&b.id)));
        (Catalog { groups }, problems)
    }

    pub fn files(&self) -> impl Iterator<Item = &Entry> {
        self.groups.iter().flat_map(|g| g.files.iter())
    }

    pub fn file(&self, id: &str) -> Option<&Entry> {
        self.files().find(|e| e.id == id)
    }

    pub fn ollama(&self, id: &str) -> Option<&OllamaEntry> {
        self.groups
            .iter()
            .flat_map(|g| g.ollama.iter())
            .find(|e| e.id == id)
    }

    /// 그래프나 프리셋이 부르는 이름 `wanted`가 `list`에 없을 때, 목록에 있는 같은 파일의 이름.
    pub fn resolve<'a>(&self, wanted: &str, list: &'a [String]) -> Option<&'a String> {
        if let Some(exact) = list.iter().find(|item| *item == wanted) {
            return Some(exact);
        }
        let named = wanted.replace('/', "\\");
        self.files()
            .find(|entry| {
                entry
                    .names()
                    .any(|n| n.replace('/', "\\").eq_ignore_ascii_case(&named))
            })
            .and_then(|entry| entry.find_in(list))
    }
}

fn read_group(path: &Path) -> Result<Group> {
    let broken = || msg!("error.catalog.broken", path = path.display());
    let text = std::fs::read(path).context(broken())?;
    let group: Group = serde_json::from_slice(&text).context(broken())?;
    if group.format != "prompt-atelier/catalog" || group.schema_version != 1 {
        return fail(broken());
    }
    if let Some(bad) = group.files.iter().find(|e| !e.check()) {
        return fail(msg!(
            "error.catalog.entry",
            path = path.display(),
            id = bad.id
        ));
    }
    Ok(group)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shipped() -> Catalog {
        let (catalog, problems) =
            Catalog::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(".."));
        assert!(problems.is_empty(), "{problems:?}");
        catalog
    }

    #[test]
    fn shipped_catalog_is_complete_and_pinned() {
        let catalog = shipped();
        let mut ids: Vec<&str> = catalog.files().map(|e| e.id.as_str()).collect();
        let count = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), count, "id가 겹치면 안 된다");
        assert!(
            catalog.files().all(|e| [
                "Comfy-Org/",
                "circlestone-labs/",
                "stabilityai/",
                "lightx2v/",
                "madebyollin/",
                "SmilingWolf/"
            ]
            .iter()
            .any(|o| e.repo.starts_with(o))),
            "함께 배포하는 목록은 제작사와 Comfy-Org 저장소만(태그 모델은 만든이)"
        );
        assert!(catalog.ollama("analysis-qwen3-vl").is_some());
    }

    /// 생성 프리셋과 업스케일이 읽는 모델은 모두 목록에서 받을 수 있어야 한다 (커뮤니티 모델 제외).
    #[test]
    fn every_shared_part_of_the_presets_is_downloadable() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let catalog = shipped();
        for id in ["krea2-basic", "anima-basic", "sdxl-basic"] {
            let profile = crate::profile::Profile::load(&root, id).unwrap();
            for node in profile.graph.values() {
                let class = node["class_type"].as_str().unwrap_or_default();
                for value in node["inputs"]
                    .as_object()
                    .into_iter()
                    .flat_map(|i| i.values())
                {
                    if let Some(name) = value.as_str().filter(|v| safetensors(v))
                        && (class == "CLIPLoader" || class == "VAELoader")
                    {
                        assert!(
                            catalog.files().any(|e| e.file.replace('/', "\\") == name),
                            "{id}: {name}"
                        );
                    }
                }
            }
            for name in &profile.fallback_models {
                assert!(
                    catalog.files().any(|e| e.file.replace('/', "\\") == *name),
                    "{id} 대체 모델: {name}"
                );
            }
        }
        for id in crate::upscale::METHODS {
            for model in crate::upscale::Upscaler::load(&root, id).unwrap().models {
                let entry = catalog
                    .files()
                    .find(|e| e.file.replace('/', "\\") == model.file)
                    .expect(&model.file);
                assert_eq!(
                    (Some(entry.size), Some(entry.sha256.clone())),
                    (model.size, model.sha256),
                    "{}",
                    model.file
                );
            }
        }
    }

    #[test]
    fn finds_files_kept_under_other_names() {
        let catalog = shipped();
        let list = |names: &[&str]| names.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        // 계열 폴더로 정했지만 예전처럼 상위 폴더에 둔 파일도 쓴다
        let top = list(&["qwen3vl_4b_fp8_scaled.safetensors", "other.safetensors"]);
        assert_eq!(
            catalog
                .resolve(r"Krea 2\qwen3vl_4b_fp8_scaled.safetensors", &top)
                .map(String::as_str),
            Some("qwen3vl_4b_fp8_scaled.safetensors")
        );
        let moved = list(&[r"mine\seedvr2_ema_vae_fp16.safetensors"]);
        assert_eq!(
            catalog.resolve(r"SeedVR2\seedvr2_ema_vae_fp16.safetensors", &moved),
            Some(&moved[0])
        );
        assert_eq!(
            catalog.resolve("unknown.safetensors", &top),
            None,
            "목록에 없는 파일은 바꾸지 않는다"
        );
    }

    #[test]
    fn rejects_entries_that_could_be_unsafe() {
        let good = shipped().files().next().unwrap().clone();
        assert!(good.check());
        let broken: [fn(&mut Entry); 8] = [
            |e| e.file = r"..\evil.safetensors".into(),
            |e| e.file = r"C:\evil.safetensors".into(),
            |e| e.file = "model.pth".into(),
            |e| e.path = "model.ckpt".into(),
            |e| e.revision = "main".into(),
            |e| e.sha256 = "abc".into(),
            |e| e.repo = "evil.example/../x".into(),
            |e| e.kind = "custom_nodes".into(),
        ];
        for (index, change) in broken.iter().enumerate() {
            let mut entry = good.clone();
            change(&mut entry);
            assert!(!entry.check(), "{index}");
        }
    }

    #[test]
    fn folders_follow_the_options() {
        let mut config = Config {
            model_root: PathBuf::from(r"D:\m"),
            ..Config::default()
        };
        assert_eq!(kind_folder(&config, "vae"), PathBuf::from(r"D:\m\vae"));
        config.model_folders.insert("vae".into(), "VAE-2".into());
        assert_eq!(kind_folder(&config, "vae"), PathBuf::from(r"D:\m\VAE-2"));
        config
            .model_folders
            .insert("checkpoints".into(), r"E:\sd\Stable-diffusion".into());
        assert_eq!(
            kind_folder(&config, "checkpoints"),
            PathBuf::from(r"E:\sd\Stable-diffusion")
        );
    }
}

#[cfg(test)]
mod manual_tests {
    use super::*;

    /// 이 PC의 실행 중인 ComfyUI에 노드 정보만 묻는다. 작업은 보내지 않는다.
    /// 확인: cargo test -- --ignored --nocapture graphs_pass_on_this_pc
    #[test]
    #[ignore]
    fn graphs_pass_on_this_pc() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let (catalog, _) = Catalog::load(&root);
        let comfy = crate::comfy::Local::new("http://127.0.0.1:8188").unwrap();
        for id in ["krea2-basic", "anima-basic", "sdxl-basic"] {
            let profile = crate::profile::Profile::load(&root, id).unwrap();
            let settings = profile.default_settings().unwrap();
            let mut built = profile
                .build("a red apple", "", &settings, 1, "Atelier/check")
                .unwrap();
            comfy.resolve_models(&mut built.graph, &catalog);
            let names: Vec<String> = built
                .graph
                .as_object()
                .unwrap()
                .values()
                .flat_map(|n| n["inputs"].as_object().unwrap().values())
                .filter_map(|v| v.as_str())
                .filter(|v| v.ends_with(".safetensors"))
                .map(str::to_owned)
                .collect();
            println!(
                "{id}: {names:?} -> {:?}",
                comfy.check_graph(&built.graph).map_err(|e| e.to_string())
            );
        }
        for id in crate::upscale::METHODS {
            let upscaler = crate::upscale::Upscaler::load(&root, id).unwrap();
            let mut graph = upscaler
                .build("any.png [output]", 2.0, "Atelier/check")
                .unwrap();
            comfy.resolve_models(&mut graph, &catalog);
            println!(
                "{id}: {:?}",
                comfy
                    .check_graph_except(&graph, Some(("load", "image")))
                    .map_err(|e| e.to_string())
            );
        }
    }
}
