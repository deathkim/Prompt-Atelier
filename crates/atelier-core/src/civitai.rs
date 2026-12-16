//! CivitAI 링크 하나로 체크포인트·LoRA를 받는다.
//!
//! 붙여 넣은 주소에서는 번호만 꺼내고, 정보와 파일 주소는 `civitai.com`의 공개 API에서 새로 만든다.
//! 받는 것은 검사를 통과한 `.safetensors`뿐이며, 생성 프리셋이 있는 계열만 계열 폴더에 저장한다.
//! API: https://developer.civitai.com/site/reference/models (2026-12-08 확인)

use crate::catalog::kind_folder;
use crate::config::Config;
use crate::model_info::{self, Kind};
use crate::{Context, Result, fail};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const API: &str = "https://civitai.com/api/v1/";
const MAX_REPLY: u64 = 16 * 1024 * 1024;
const MAX_NAME: usize = 150;

/// 붙여 넣은 주소에서 꺼낸 번호
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Link {
    pub model: Option<u64>,
    pub version: Option<u64>,
}

fn id(text: &str) -> Option<u64> {
    (!text.is_empty() && text.len() <= 12 && text.bytes().all(|b| b.is_ascii_digit()))
        .then(|| text.parse().ok())
        .flatten()
}

/// CivitAI가 같은 사이트를 성인용 `civitai.red`, 일반용 `civitai.green`으로도 연다. 번호만 꺼내 `civitai.com` API로 묻는다
const HOSTS: [&str; 3] = ["civitai.com", "civitai.red", "civitai.green"];

/// `civitai.com/models/{번호}`, `?modelVersionId=`, `/api/download/models/{번호}` 형태만 읽는다(`HOSTS` 어느 것이든)
pub fn parse_link(text: &str) -> Option<Link> {
    let text = text.trim();
    let text = text.strip_prefix("https://").unwrap_or(text);
    let text = text.split('#').next().unwrap_or_default();
    let (address, query) = text.split_once('?').unwrap_or((text, ""));
    let (host, path) = address.split_once('/')?;
    let bare = host.strip_prefix("www.").unwrap_or(host);
    if !HOSTS.contains(&bare) {
        return None;
    }
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        ["models", model, ..] => Some(Link {
            model: Some(id(model)?),
            version: query
                .split('&')
                .find_map(|pair| pair.strip_prefix("modelVersionId="))
                .and_then(id),
        }),
        ["api", "download", "models", version] => Some(Link {
            model: None,
            version: Some(id(version)?),
        }),
        _ => None,
    }
}

/// 생성 프리셋이 있는 기본 모델의 계열 폴더. 프리셋의 `base_models`와 같은 이름이다
pub fn family_folder(base_model: &str) -> Option<&'static str> {
    const SDXL: [&str; 10] = [
        "SDXL 0.9",
        "SDXL 1.0",
        "SDXL 1.0 LCM",
        "SDXL Distilled",
        "SDXL Turbo",
        "SDXL Lightning",
        "SDXL Hyper",
        "Pony",
        "Illustrious",
        "NoobAI",
    ];
    let is = |name: &str| base_model.eq_ignore_ascii_case(name);
    if is("Anima") {
        Some("Anima")
    } else if is("Krea 2") || is("Krea 2 Turbo") {
        Some("Krea 2")
    } else if SDXL.into_iter().any(is) {
        Some("SDXL")
    } else {
        None
    }
}

/// 올린 사람이 붙인 파일 이름을 그대로 저장해도 되는지
pub fn safe_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or_default().trim_end();
    let device = matches!(stem, "con" | "prn" | "aux" | "nul")
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    lower.ends_with(".safetensors")
        && name.chars().count() <= MAX_NAME
        && !name.starts_with(['.', ' '])
        && !name.contains("..")
        && !name
            .chars()
            .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        && !device
}

/// 받을 수 있는 파일 하나
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Download {
    pub version_id: u64,
    pub file_id: u64,
    pub file_name: String,
    pub size: u64,
    pub sha256: String,
    /// ComfyUI의 모델 폴더 이름
    pub kind: &'static str,
    pub family: &'static str,
}

impl Download {
    /// 응답의 주소를 쓰지 않고 번호로 만든다. 해시를 확인한 그 파일을 받는다
    pub fn url(&self) -> String {
        format!(
            "https://civitai.com/api/download/models/{}?fileId={}",
            self.version_id, self.file_id
        )
    }

    pub fn destination(&self, config: &Config) -> PathBuf {
        kind_folder(config, self.kind)
            .join(self.family)
            .join(&self.file_name)
    }
}

#[derive(Debug, Clone)]
pub struct Version {
    pub id: u64,
    pub name: String,
    pub base_model: String,
    /// 이 앱에서 받을 수 없으면 `None`
    pub download: Option<Download>,
    /// 받은 뒤 정보 파일을 채우는 데 쓰는 응답
    data: Value,
}

impl Version {
    /// 게시한 날짜(2026-01-31). 모르면 빈 글
    pub fn published(&self) -> String {
        text(&self.data, "publishedAt").chars().take(10).collect()
    }

    /// 얼리 액세스 중이거나(공개가 아니거나 끝나는 때가 있다) 유료로 열리는 버전
    pub fn gated(&self) -> bool {
        let availability = text(&self.data, "availability");
        let early = !availability.is_empty() && !availability.eq_ignore_ascii_case("Public");
        let ends = self
            .data
            .get("earlyAccessEndsAt")
            .is_some_and(|v| !v.is_null());
        let paid = self.data.get("paidAccess").is_some_and(|v| !v.is_null());
        early || ends || paid
    }
}

#[derive(Debug, Clone)]
pub struct Model {
    pub id: u64,
    pub name: String,
    /// CivitAI의 종류 이름(Checkpoint, LORA 등)
    pub kind: String,
    pub non_commercial: bool,
    pub versions: Vec<Version>,
    /// 처음에 고를 버전
    pub chosen: usize,
}

impl Model {
    pub fn page(&self, version: &Version) -> String {
        format!(
            "https://civitai.com/models/{}?modelVersionId={}",
            self.id, version.id
        )
    }
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// 검사를 통과한 safetensors 파일. 대표 파일을 먼저 본다
fn pick_file(version: &Value, kind: &str) -> Option<Download> {
    let family = family_folder(text(version, "baseModel"))?;
    let folder = match kind {
        // Anima와 Krea 2의 프리셋은 확산 모델만 따로 읽는다
        "Checkpoint" if family == "SDXL" => "checkpoints",
        "Checkpoint" => "diffusion_models",
        "LORA" | "LoCon" | "DoRA" => "loras",
        _ => return None,
    };
    let mut files: Vec<&Value> = version.get("files")?.as_array()?.iter().collect();
    files.sort_by_key(|f| f.get("primary").and_then(Value::as_bool) != Some(true));
    files.into_iter().find_map(|file| {
        let file_name = text(file, "name");
        let checked = text(file, "type").ends_with("Model")
            && file.pointer("/metadata/format").and_then(Value::as_str) == Some("SafeTensor")
            && text(file, "pickleScanResult") == "Success"
            && text(file, "virusScanResult") == "Success"
            && safe_name(file_name);
        let sha256 = file.pointer("/hashes/SHA256")?.as_str()?;
        let bytes = file.get("sizeKB")?.as_f64()? * 1024.0;
        let whole = bytes >= 1.0 && bytes.fract() == 0.0 && bytes < 1e12;
        let hashed = sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit());
        (checked && whole && hashed)
            .then(|| Download {
                version_id: version.get("id").and_then(Value::as_u64).unwrap_or(0),
                file_id: file.get("id").and_then(Value::as_u64).unwrap_or(0),
                file_name: file_name.to_owned(),
                size: bytes as u64,
                sha256: sha256.to_ascii_lowercase(),
                kind: folder,
                family,
            })
            .filter(|d| d.version_id > 0 && d.file_id > 0)
    })
}

/// 만든 그림이나 모델을 파는 것을 허락하지 않았는지. 사이트 안 대여만 허락한 것도 해당한다.
/// 값이 없으면 알 수 없으므로 표시하지 않는다
fn non_commercial(model: &Value) -> bool {
    let sells = |name: &str| matches!(name, "Image" | "Sell");
    match model.get("allowCommercialUse") {
        Some(Value::Array(uses)) => !uses.iter().filter_map(Value::as_str).any(sells),
        Some(Value::String(text)) => !text.split(|c: char| !c.is_ascii_alphabetic()).any(sells),
        _ => false,
    }
}

/// `models/{번호}` 응답을 읽는다. `wanted`가 없으면 받을 수 있는 가장 새 버전을 고른다
fn read_model(model: &Value, wanted: Option<u64>) -> Option<Model> {
    let model_id = model.get("id")?.as_u64()?;
    let kind = text(model, "type").to_owned();
    let gone = matches!(text(model, "mode"), "Archived" | "TakenDown");
    let versions: Vec<Version> = model
        .get("modelVersions")?
        .as_array()?
        .iter()
        .filter_map(|version| {
            let mut data = version.clone();
            data["modelId"] = model_id.into();
            data["model"] = json!({
                "name": text(model, "name"),
                "type": kind,
                "nsfw": model.get("nsfw").cloned().unwrap_or(Value::Null),
            });
            Some(Version {
                id: version.get("id")?.as_u64()?,
                name: text(version, "name").to_owned(),
                base_model: text(version, "baseModel").to_owned(),
                download: pick_file(version, &kind).filter(|_| !gone),
                data,
            })
        })
        .collect();
    if versions.is_empty() {
        return None;
    }
    let chosen = wanted
        .and_then(|id| versions.iter().position(|v| v.id == id))
        .or_else(|| versions.iter().position(|v| v.download.is_some()))
        .unwrap_or(0);
    Some(Model {
        id: model_id,
        name: text(model, "name").to_owned(),
        kind,
        non_commercial: non_commercial(model),
        versions,
        chosen,
    })
}

fn ask(path: &str) -> Result<Value> {
    let Some(body) = model_info::get(&format!("{API}{path}"), MAX_REPLY)? else {
        return fail("error.civitai.missing");
    };
    serde_json::from_slice(&body).context("error.civitai.reply")
}

/// 링크의 모델을 조회한다. 보내는 것은 모델·버전 번호뿐이다.
pub fn lookup(link: Link) -> Result<Model> {
    let model = match (link.model, link.version) {
        (Some(model), _) => model,
        (None, Some(version)) => {
            let reply = ask(&format!("model-versions/{version}"))?;
            match reply.get("modelId").and_then(Value::as_u64) {
                Some(model) => model,
                None => return fail("error.civitai.reply"),
            }
        }
        (None, None) => return fail("error.civitai.missing"),
    };
    match read_model(&ask(&format!("models/{model}"))?, link.version) {
        Some(found) => Ok(found),
        None => fail("error.civitai.reply"),
    }
}

/// 주소 조각에 넣을 수 있게 영숫자와 `-_.~` 외에는 `%XX`로 바꾼다
fn escape(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// 파일 이름(폴더·확장자 포함)에서 검색어로 쓸 부분
pub fn search_words(file_name: &str) -> String {
    let leaf = file_name.rsplit(['\\', '/']).next().unwrap_or(file_name);
    let stem = leaf.rsplit_once('.').map_or(leaf, |(stem, _)| stem);
    stem.replace(['_', '-'], " ").trim().to_owned()
}

/// LoRA 이름으로 찾은 모델의 번호. 보내는 것은 검색어뿐이고 가장 알맞은 것부터 돌려준다
pub fn search_lora(file_name: &str) -> Result<Vec<u64>> {
    search_models(file_name, "LORA")
}

/// 체크포인트 파일 이름으로 찾은 모델의 번호
pub fn search_checkpoint(file_name: &str) -> Result<Vec<u64>> {
    search_models(file_name, "Checkpoint")
}

fn search_models(file_name: &str, kind: &str) -> Result<Vec<u64>> {
    let words = search_words(file_name);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let reply = ask(&format!(
        "models?query={}&types={kind}&limit=5",
        escape(&words)
    ))?;
    Ok(reply
        .get("items")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|m| m.get("id").and_then(Value::as_u64))
                .collect()
        })
        .unwrap_or_default())
}

/// 다 받은 파일의 정보(이름·트리거·권장 강도·미리보기)를 채운다
pub fn describe(program_root: &Path, config: &Config, version: &Version) -> Result<()> {
    let Some(download) = &version.download else {
        return Ok(());
    };
    let path = download.destination(config);
    let kind = if download.kind == "loras" {
        Kind::Lora
    } else {
        Kind::Checkpoint
    };
    let name = format!("{}\\{}", download.family, download.file_name);
    let file = model_info::read_file(kind, download.kind, name, path, download.size);
    model_info::apply_civitai(program_root, &file, &version.data)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_words_drop_folders_and_extensions() {
        assert_eq!(search_words("Style\\my_lora-v2.safetensors"), "my lora v2");
        assert_eq!(search_words("a/b.c.safetensors"), "b.c");
        assert_eq!(escape("한 a"), "%ED%95%9C%20a");
    }

    #[test]
    fn only_civitai_model_links_are_read() {
        let link = |model, version| Some(Link { model, version });
        assert_eq!(
            parse_link(" https://civitai.com/models/4384/dream?modelVersionId=128713#x "),
            link(Some(4384), Some(128713))
        );
        assert_eq!(parse_link("civitai.com/models/7"), link(Some(7), None));
        assert_eq!(
            parse_link("https://civitai.com/api/download/models/9?fileId=1"),
            link(None, Some(9))
        );
        assert_eq!(
            parse_link("https://civitai.red/models/7?modelVersionId=8"),
            link(Some(7), Some(8))
        );
        assert_eq!(
            parse_link("www.civitai.green/api/download/models/9"),
            link(None, Some(9))
        );
        for text in [
            "http://civitai.com/models/1",
            "https://civitai.com.evil.test/models/1",
            "https://civitai.red.evil.test/models/1",
            "https://evil.test/civitai.com/models/1",
            "https://user@civitai.com/models/1",
            "https://civitai.com/models/abc",
            "https://civitai.com/images/1",
            "",
        ] {
            assert_eq!(parse_link(text), None, "{text}");
        }
    }

    #[test]
    fn names_that_leave_the_folder_or_break_windows_are_refused() {
        assert!(safe_name("detail_v2.safetensors"));
        assert!(safe_name("My LoRA (XL).SafeTensors"));
        for name in [
            "a.ckpt",
            "..\\a.safetensors",
            "a/b.safetensors",
            "C:a.safetensors",
            "a..b.safetensors",
            ".hidden.safetensors",
            "con.safetensors",
            "COM1.x.safetensors",
            "a\nb.safetensors",
            "a?.safetensors",
        ] {
            assert!(!safe_name(name), "{name}");
        }
        assert!(!safe_name(&format!("{}.safetensors", "a".repeat(200))));
    }

    fn sample(base: &str, format: &str, scan: &str) -> Value {
        json!({"id": 1, "name": "M", "type": "LORA", "allowCommercialUse": [],
        "modelVersions": [{"id": 2, "name": "v", "baseModel": base, "files": [{
            "id": 3, "name": "x.safetensors", "type": "Model", "primary": true,
            "sizeKB": 2082642.474609375, "metadata": {"format": format},
            "pickleScanResult": "Success", "virusScanResult": scan,
            "hashes": {"SHA256": "AB".repeat(32)}}]}]})
    }

    #[test]
    fn only_checked_files_of_supported_families_are_offered() {
        let model = read_model(&sample("Illustrious", "SafeTensor", "Success"), None).unwrap();
        let download = model.versions[0].download.clone().unwrap();
        assert_eq!(download.size, 2_132_625_894);
        assert_eq!((download.kind, download.family), ("loras", "SDXL"));
        assert_eq!(download.sha256, "ab".repeat(32));
        assert_eq!(
            download.url(),
            "https://civitai.com/api/download/models/2?fileId=3"
        );
        assert!(model.non_commercial);
        for refused in [
            sample("SD 1.5", "SafeTensor", "Success"),
            sample("Pony", "PickleTensor", "Success"),
            sample("Pony", "SafeTensor", "Pending"),
        ] {
            assert!(
                read_model(&refused, None).unwrap().versions[0]
                    .download
                    .is_none()
            );
        }
    }

    #[test]
    fn every_preset_family_has_a_folder() {
        let profiles = Path::new(env!("CARGO_MANIFEST_DIR")).join("..\\..\\resources\\profiles");
        for entry in std::fs::read_dir(profiles).unwrap() {
            let data = std::fs::read(entry.unwrap().path()).unwrap();
            let value: Value = serde_json::from_slice(&data).unwrap();
            for base in value["base_models"].as_array().unwrap() {
                assert!(family_folder(base.as_str().unwrap()).is_some(), "{base}");
            }
        }
    }

    /// 실제 서버에 정보만 묻는다. `cargo test -- --ignored`로 직접 실행한다
    #[test]
    #[ignore]
    fn reads_a_real_model_without_downloading() {
        let model = lookup(parse_link("https://civitai.com/models/4384").unwrap()).unwrap();
        assert_eq!(model.kind, "Checkpoint");
        assert!(!model.versions.is_empty());
    }
}
