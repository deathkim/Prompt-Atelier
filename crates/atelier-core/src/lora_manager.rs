//! ComfyUI-LoRA-Manager(LM)와 함께 쓰는 것.
//!
//! 모델 정보 파일(`*.metadata.json`)은 연동과 상관없이 늘 같은 파일을 쓴다(`model_info`).
//! 여기서는 그 밖의 것을 다룬다: LM 설정의 위치, 사용 횟수, 예시 그림 폴더, 레시피 폴더, 정보 보관 DB.
//! LM의 설정·통계·캐시는 읽기만 한다. ComfyUI 안에서 LM이 켜진 채로 직접 쓰기 때문이다.
//! 쓰는 것은 LM이 파일을 새로 찾아 읽는 곳(예시 그림 폴더, 레시피 폴더)뿐이다.

use crate::config::{Config, LmLink};
use crate::{Context, Result};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

/// LM이 설정을 두는 폴더 이름(`%LOCALAPPDATA%` 아래)
const APP_NAME: &str = "ComfyUI-LoRA-Manager";
/// ComfyUI `custom_nodes` 아래의 LM 폴더 이름
const PLUGIN_FOLDER: &str = "ComfyUI-Lora-Manager";
/// LM이 따르는 환경 변수. 설정 폴더를 직접 정하거나, 휴대용 설정을 켜고 끈다
const SETTINGS_DIR_ENV: &str = "LORA_MANAGER_SETTINGS_DIR";
const PORTABLE_ENV: &str = "LORA_MANAGER_PORTABLE";
/// 예시 그림을 다 받은 폴더의 표시. 없으면 LM이 그 모델의 그림을 다시 받으려 한다
pub const EXAMPLE_MARKER: &str = ".lm-examples-complete";
/// 정보 보관 DB의 위치(LM 폴더 아래)
const ARCHIVE_DB: [&str; 2] = ["civitai", "civitai.sqlite"];

/// 찾아낸 LM. 설정 파일이 없으면 `settings`는 비어 있다
#[derive(Debug, Clone, Default)]
pub struct Lm {
    pub settings_dir: PathBuf,
    settings: Map<String, Value>,
    pub plugin_dir: Option<PathBuf>,
}

/// LM 폴더. ComfyUI 폴더를 모르면 모델 폴더의 위(보통 ComfyUI 폴더)에서 찾는다
fn plugin_dir(config: &Config) -> Option<PathBuf> {
    let comfy = config.comfy_dir.trim();
    let mut roots = Vec::new();
    if !comfy.is_empty() {
        roots.push(PathBuf::from(comfy));
    }
    if let Some(parent) = config.model_root.parent() {
        roots.push(parent.to_path_buf());
    }
    roots
        .into_iter()
        .map(|root| root.join("custom_nodes").join(PLUGIN_FOLDER))
        .find(|dir| dir.is_dir())
}

fn read_settings(file: &Path) -> Option<Map<String, Value>> {
    let data = std::fs::read(file).ok()?;
    serde_json::from_slice::<Value>(&data)
        .ok()?
        .as_object()
        .cloned()
}

/// LM과 같은 순서로 설정 폴더를 찾는다: 환경 변수 → 휴대용 설정 → 사용자 설정 폴더
fn settings_dir(plugin: Option<&Path>) -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os(SETTINGS_DIR_ENV).filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(dir));
    }
    if let Some(plugin) = plugin {
        let portable = match std::env::var(PORTABLE_ENV).as_deref() {
            Ok("1") => true,
            Ok("0") => false,
            _ => read_settings(&plugin.join("settings.json"))
                .and_then(|s| s.get("use_portable_settings").and_then(Value::as_bool))
                .unwrap_or(false),
        };
        if portable {
            return Some(plugin.to_path_buf());
        }
    }
    std::env::var_os("LOCALAPPDATA").map(|base| PathBuf::from(base).join(APP_NAME))
}

/// 옵션대로 LM을 찾는다. 끔이거나, 자동인데 설정 파일이 없으면 `None`
pub fn find(config: &Config) -> Option<Lm> {
    // 화면 시험 빌드는 사용자의 실제 LM 폴더에 쓰지 않는다
    if cfg!(feature = "tour") || config.lora_manager == LmLink::Off {
        return None;
    }
    let plugin = plugin_dir(config);
    let dir = settings_dir(plugin.as_deref())?;
    let settings = read_settings(&dir.join("settings.json"));
    if settings.is_none() && config.lora_manager == LmLink::Auto {
        return None;
    }
    Some(Lm {
        settings_dir: dir,
        settings: settings.unwrap_or_default(),
        plugin_dir: plugin,
    })
}

impl Lm {
    fn text(&self, key: &str) -> Option<&str> {
        self.settings
            .get(key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
    }

    /// LM의 예시 그림 폴더(`<루트>\<sha256>`). LM에서 정하지 않았으면 `None`
    pub fn example_root(&self) -> Option<PathBuf> {
        self.text("example_images_path").map(PathBuf::from)
    }

    /// LM의 레시피 폴더. 따로 정하지 않았으면 첫 LoRA 폴더(이름순) 아래 `recipes`
    pub fn recipes_dir(&self, model_root: &Path) -> PathBuf {
        if let Some(custom) = self.text("recipes_path") {
            return PathBuf::from(custom);
        }
        let mut roots: Vec<&str> = self
            .settings
            .get("folder_paths")
            .and_then(|f| f.get("loras"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .collect();
        roots.sort_by_key(|r| r.to_lowercase());
        roots.first().map_or_else(
            || model_root.join("loras").join("recipes"),
            |first| Path::new(first).join("recipes"),
        )
    }

    /// 정보 보관 DB. LM에서 켜 두었고 파일이 있을 때만
    pub fn archive_db(&self) -> Option<PathBuf> {
        let enabled = self
            .settings
            .get("enable_metadata_archive_db")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let file = ARCHIVE_DB
            .iter()
            .fold(self.plugin_dir.clone()?, |path, part| path.join(part));
        (enabled && file.is_file()).then_some(file)
    }

    /// LM이 센 사용 횟수(sha256 → 전체). LM은 1분 반쯤마다 파일에 적으므로 조금 늦을 수 있다
    pub fn usage(&self) -> LmUsage {
        let file = self
            .settings_dir
            .join("stats")
            .join("lora_manager_stats.json");
        let Some(stats) = read_settings(&file) else {
            return LmUsage::default();
        };
        let totals = |key: &str| -> HashMap<String, u64> {
            stats
                .get(key)
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(sha, entry)| {
                    let total = entry.get("total").and_then(Value::as_u64)?;
                    Some((sha.to_lowercase(), total))
                })
                .collect()
        };
        LmUsage {
            checkpoints: totals("checkpoints"),
            loras: totals("loras"),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct LmUsage {
    pub checkpoints: HashMap<String, u64>,
    pub loras: HashMap<String, u64>,
}

/// 지금 쓰는 LM의 폴더들. 옵션을 적용할 때 정하고, 모델 정보·레시피가 읽는다
#[derive(Debug, Clone, Default)]
pub struct Active {
    pub example_root: Option<PathBuf>,
    pub archive_db: Option<PathBuf>,
    pub recipes_dir: Option<PathBuf>,
}

static ACTIVE: RwLock<Option<Active>> = RwLock::new(None);

/// 옵션을 적용할 때 부른다. `None`이면 연동하지 않는다
pub fn activate(lm: Option<&Lm>, model_root: &Path) {
    let active = lm.map(|lm| Active {
        example_root: lm.example_root(),
        archive_db: lm.archive_db(),
        recipes_dir: Some(lm.recipes_dir(model_root)),
    });
    if let Ok(mut slot) = ACTIVE.write() {
        *slot = active;
    }
}

pub fn active() -> Option<Active> {
    ACTIVE.read().ok().and_then(|slot| slot.clone())
}

/// LM이 센 실행 수
fn executions(comfy: &crate::comfy::Local) -> Result<u64> {
    let stats = comfy.get("/api/lm/get-usage-stats")?;
    Ok(stats
        .pointer("/data/total_executions")
        .and_then(Value::as_u64)
        .unwrap_or(0))
}

/// 끝난 생성 하나를 LM에 알려 사용 횟수를 세게 한다. LM은 최근 몇 개의 실행만 기억하므로
/// 끝나자마자 부른다. LM은 기억하지 못하는 실행에도 성공이라 답하므로, 실제로 셌는지는
/// 실행 수가 늘었는지로 본다. 센 것만 `true`. LM이 없는 ComfyUI면 실패한다
pub fn report_use(comfy: &crate::comfy::Local, prompt_id: &str) -> Result<bool> {
    let before = executions(comfy)?;
    comfy.post(
        "/api/lm/update-usage-stats",
        &json!({"prompt_id": prompt_id}),
    )?;
    Ok(executions(comfy)? > before)
}

/// 정보 보관 DB에서 해시로 CivitAI 버전 정보를 찾는다. CivitAI의 by-hash 응답과 같은 모양으로 돌려준다
pub fn archive_lookup(db: &Path, sha256: &str) -> Result<Option<Value>> {
    use rusqlite::{Connection, OpenFlags, OptionalExtension};
    // 바뀌지 않는 파일로 열어야 LM이 읽고 있어도 잠금을 다투지 않는다
    let uri = format!(
        "file:{}?mode=ro&immutable=1",
        db.display().to_string().replace('\\', "/")
    );
    let connection = Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI,
    )
    .context("error.archive.open")?;
    let row: Option<(String, Option<String>, Option<String>)> = connection
        .query_row(
            "select v.data, m.data, m.username from model_files f \
             join model_versions v on v.id = f.version_id \
             left join models m on m.id = f.model_id \
             where f.sha256 in (?1, ?2) limit 1",
            [sha256.to_uppercase(), sha256.to_lowercase()],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .context("error.archive.read")?;
    let Some((version, model, username)) = row else {
        return Ok(None);
    };
    let mut version: Value = serde_json::from_str(&version).context("error.archive.read")?;
    let model: Value = model
        .and_then(|m| serde_json::from_str(&m).ok())
        .unwrap_or(Value::Null);
    if let Some(object) = version.as_object_mut() {
        object.insert(
            "model".into(),
            json!({
                "name": model.get("name").cloned().unwrap_or(Value::Null),
                "type": model.get("type").cloned().unwrap_or(Value::Null),
                "nsfw": model.get("nsfw").and_then(Value::as_bool).unwrap_or(false),
                "description": model.get("description").cloned().unwrap_or(Value::Null),
                "tags": model.get("tags").cloned().unwrap_or(json!([])),
            }),
        );
        if let Some(name) = username {
            object.insert("creator".into(), json!({"username": name}));
        }
        object.insert("source".into(), "archive_db".into());
    }
    Ok(Some(version))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lm(settings: Value) -> Lm {
        Lm {
            settings_dir: PathBuf::from("s"),
            settings: settings.as_object().cloned().unwrap_or_default(),
            plugin_dir: None,
        }
    }

    #[test]
    fn recipes_live_under_the_first_lora_folder_unless_chosen() {
        let model_root = Path::new("M:\\models");
        let sorted = lm(json!({"folder_paths": {"loras": ["Z:\\b", "y:\\a"]}}));
        assert_eq!(
            sorted.recipes_dir(model_root),
            Path::new("y:\\a").join("recipes")
        );
        let chosen = lm(json!({"recipes_path": " D:\\r ", "folder_paths": {"loras": ["y:\\a"]}}));
        assert_eq!(chosen.recipes_dir(model_root), PathBuf::from("D:\\r"));
        assert_eq!(
            lm(json!({})).recipes_dir(model_root),
            model_root.join("loras").join("recipes")
        );
    }

    #[test]
    fn archive_db_needs_the_setting_and_the_file() {
        let mut found = lm(json!({"enable_metadata_archive_db": false}));
        found.plugin_dir = Some(std::env::temp_dir());
        assert!(found.archive_db().is_none());
        assert!(
            lm(json!({"enable_metadata_archive_db": true}))
                .archive_db()
                .is_none()
        );
        assert!(
            lm(json!({"example_images_path": "  "}))
                .example_root()
                .is_none()
        );
    }

    #[test]
    #[ignore = "이 PC에 받아 둔 LoRA Manager의 정보 보관 DB를 읽는다"]
    fn archive_db_finds_a_real_model() {
        let db =
            Path::new("C:/AI/ComfyUI/custom_nodes/ComfyUI-Lora-Manager/civitai/civitai.sqlite");
        let found = archive_lookup(
            db,
            "71a5094d678cd6328a5791a1ce65463c8f0d6098c85834e714a1004d7258e981",
        )
        .unwrap()
        .unwrap();
        assert_eq!(found["baseModel"], json!("SDXL 1.0"));
        assert_eq!(found["source"], json!("archive_db"));
        assert!(found["model"]["name"].is_string());
        assert!(archive_lookup(db, &"0".repeat(64)).unwrap().is_none());
    }
}
