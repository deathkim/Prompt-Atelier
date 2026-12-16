//! 레시피: 같이 쓰는 LoRA 조합(강도·트리거)과, 원하면 체크포인트와 샘플링 설정.
//!
//! `data\recipes\<번호>.json`과 그 그림 `<번호>.webp`로 둔다. 삭제는 휴지통으로 보낸다.
//!
//! LoRA Manager와 함께 쓰면 새 레시피는 그 레시피 폴더에 그 형식(`<번호>.recipe.json`과 그림)으로 쓰고,
//! LM 형식에 없는 것(계열·프리셋·CLIP 강도·트리거·스케줄러·담은 범위)만 `data\recipes\lm\<번호>.json`에 둔다.
//! LM이 만든 레시피도 함께 보인다. 앱 폴더의 옛 레시피는 옮기지 않고 그대로 보인다.

use crate::model::{Lora, Settings};
use crate::model_info::{Kind, ModelFile};
use crate::model_ops::Rename;
use crate::util::atomic_write;
use crate::{Context, Result, msg};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// 레시피 그림의 긴 변
const PICTURE_SIDE: u32 = 512;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sampling {
    pub steps: u32,
    pub cfg: f64,
    pub sampler: String,
    pub scheduler: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    /// 이 계열의 설정에서만 쓴다
    pub family: String,
    pub profile: String,
    pub loras: Vec<Lora>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sampling: Option<Sampling>,
}

impl Recipe {
    pub fn from_settings(
        name: &str,
        settings: &Settings,
        with_model: bool,
        with_sampling: bool,
    ) -> Recipe {
        let made = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Recipe {
            id: format!("recipe-{made}"),
            name: name.trim().to_owned(),
            family: settings.family.clone(),
            profile: settings.profile.clone(),
            loras: settings.loras.clone(),
            model: with_model.then(|| settings.model.clone()),
            sampling: with_sampling.then(|| Sampling {
                steps: settings.steps,
                cfg: settings.cfg,
                sampler: settings.sampler.clone(),
                scheduler: settings.scheduler.clone(),
            }),
        }
    }

    /// LoRA 조합은 늘 바꾸고, 담고 있는 것만 더 바꾼다
    pub fn apply(&self, settings: &mut Settings) {
        settings.loras.clone_from(&self.loras);
        if let Some(model) = &self.model {
            settings.model.clone_from(model);
            settings.profile.clone_from(&self.profile);
        }
        if let Some(sampling) = &self.sampling {
            settings.steps = sampling.steps;
            settings.cfg = sampling.cfg;
            settings.sampler.clone_from(&sampling.sampler);
            settings.scheduler.clone_from(&sampling.scheduler);
        }
    }

    /// `apply`가 바꾼 것을 적용 전의 값으로 되돌린다
    pub fn revert(&self, settings: &mut Settings, before: &Settings) {
        settings.loras.clone_from(&before.loras);
        if self.model.is_some() {
            settings.model.clone_from(&before.model);
            settings.profile.clone_from(&before.profile);
        }
        if self.sampling.is_some() {
            settings.steps = before.steps;
            settings.cfg = before.cfg;
            settings.sampler.clone_from(&before.sampler);
            settings.scheduler.clone_from(&before.scheduler);
        }
    }

    pub fn uses(&self, kind: Kind, name: &str) -> bool {
        match kind {
            Kind::Lora => self.loras.iter().any(|l| l.name == name),
            Kind::Checkpoint => self.model.as_deref() == Some(name),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub recipe: Recipe,
    pub picture: Option<PathBuf>,
    /// 만든 때(1970년부터의 초). 「만든 날짜순」에 쓴다
    pub made: u64,
}

/// LM 형식에 담을 수 없어 앱에 따로 두는 것
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Extra {
    family: String,
    profile: String,
    /// 레시피를 만들 때 체크포인트·샘플링을 담았는가. LM 레시피에는 늘 적혀 있어 따로 기억한다
    model: bool,
    sampling: bool,
    scheduler: String,
    loras: Vec<LoraExtra>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct LoraExtra {
    name: String,
    strength_clip: Option<f64>,
    trigger: String,
}

fn shared_dir() -> Option<PathBuf> {
    crate::lora_manager::active().and_then(|a| a.recipes_dir)
}

fn extra_path(root: &Path, id: &str) -> PathBuf {
    folder(root).join("lm").join(format!("{id}.json"))
}

/// 파일 이름(확장자 없이)
fn stem(name: &str) -> &str {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    file.rsplit_once('.').map_or(file, |(stem, _)| stem)
}

/// 해시가 같은 모델, 없으면 파일 이름이 같은 모델
fn match_model<'a>(
    models: &'a [ModelFile],
    kind: Kind,
    hash: &str,
    file_name: &str,
) -> Option<&'a ModelFile> {
    let of_kind = || models.iter().filter(move |m| m.kind == kind);
    of_kind()
        .find(|m| !hash.is_empty() && m.info.sha256.eq_ignore_ascii_case(hash))
        .or_else(|| {
            of_kind()
                .find(|m| !file_name.is_empty() && stem(&m.name).eq_ignore_ascii_case(file_name))
        })
}

/// LM 레시피 파일 하나를 읽는다. 앱이 따로 둔 것이 있으면 덮어 씌운다
fn from_shared(root: &Path, path: &Path, models: &[ModelFile]) -> Option<Entry> {
    let value: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    let id = value.get("id")?.as_str()?.to_owned();
    let text = |v: &Value, key: &str| {
        v.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    let extra: Option<Extra> = std::fs::read(extra_path(root, &id))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok());
    let loras = value
        .get("loras")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|l| !l.get("isDeleted").and_then(Value::as_bool).unwrap_or(false))
        .map(|l| {
            let file_name = text(l, "file_name");
            let name = match_model(models, Kind::Lora, &text(l, "hash"), &file_name)
                .map_or(file_name, |m| m.name.clone());
            let kept = extra
                .as_ref()
                .and_then(|e| e.loras.iter().find(|x| x.name == name));
            Lora {
                enabled: !l.get("exclude").and_then(Value::as_bool).unwrap_or(false),
                strength_model: l.get("strength").and_then(Value::as_f64).unwrap_or(1.0),
                strength_clip: kept.and_then(|k| k.strength_clip),
                trigger: kept.map(|k| k.trigger.clone()).unwrap_or_default(),
                name,
            }
        })
        .collect();
    let checkpoint = value.get("checkpoint").filter(|c| c.is_object());
    let model = checkpoint
        .filter(|_| extra.as_ref().is_some_and(|e| e.model))
        .and_then(|c| {
            match_model(
                models,
                Kind::Checkpoint,
                &text(c, "hash"),
                &text(c, "file_name"),
            )
            .map(|m| m.name.clone())
        });
    let params = value.get("gen_params").cloned().unwrap_or(Value::Null);
    let sampling = extra.as_ref().filter(|e| e.sampling).and_then(|e| {
        Some(Sampling {
            steps: params.get("steps").and_then(Value::as_u64)? as u32,
            cfg: params
                .get("cfg_scale")
                .or_else(|| params.get("cfg"))
                .and_then(Value::as_f64)?,
            sampler: text(&params, "sampler"),
            scheduler: e.scheduler.clone(),
        })
    });
    // LM에서 만든 레시피는 계열을 기반 모델에서 짐작한다(폴더 이름 `Krea 2`, 계열 `Krea2`)
    let family = extra.as_ref().map(|e| e.family.clone()).unwrap_or_else(|| {
        crate::civitai::family_folder(&text(&value, "base_model"))
            .unwrap_or_default()
            .replace(' ', "")
    });
    let picture = Some(PathBuf::from(text(&value, "file_path")))
        .filter(|p| p.is_file())
        .or_else(|| {
            let sibling = path.with_file_name(Path::new(&text(&value, "file_path")).file_name()?);
            sibling.is_file().then_some(sibling)
        });
    Some(Entry {
        recipe: Recipe {
            id,
            name: text(&value, "title"),
            family,
            profile: extra
                .as_ref()
                .map(|e| e.profile.clone())
                .unwrap_or_default(),
            loras,
            model,
            sampling,
        },
        picture,
        made: value
            .get("created_date")
            .and_then(Value::as_f64)
            .map_or_else(|| modified_secs(path), |secs| secs as u64),
    })
}

fn modified_secs(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs())
}

/// 앱이 만든 번호(`recipe-<나노초>`)에 적힌 때. 아니면 파일이 바뀐 때
fn made_secs(id: &str, path: &Path) -> u64 {
    id.strip_prefix("recipe-")
        .and_then(|n| n.parse::<u128>().ok())
        .map_or_else(|| modified_secs(path), |n| (n / 1_000_000_000) as u64)
}

fn shared_files(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
        if path.is_dir() && depth > 0 {
            shared_files(&path, depth - 1, found);
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_lowercase().ends_with(".recipe.json"))
        {
            found.push(path);
        }
    }
}

/// LM 레시피 파일. `id`가 같은 것을 찾는다(LM은 하위 폴더에도 둔다)
fn shared_file(id: &str) -> Option<PathBuf> {
    let mut found = Vec::new();
    shared_files(&shared_dir()?, 3, &mut found);
    found.into_iter().find(|p| {
        std::fs::read(p)
            .ok()
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
            .is_some_and(|v| v.get("id").and_then(Value::as_str) == Some(id))
    })
}

/// LM 형식으로 쓴다. 모델 정보(해시·CivitAI 번호)는 모델 폴더에서 찾은 것으로 채운다
fn save_shared(
    root: &Path,
    dir: &Path,
    recipe: &Recipe,
    picture: Option<&Path>,
    models: &[ModelFile],
) -> Result<()> {
    std::fs::create_dir_all(dir).context(msg!("error.file.check", path = dir.display()))?;
    let image = dir.join(format!("{}.webp", recipe.id));
    let pictured = match picture
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|data| crate::model_info::encode_webp(&data, PICTURE_SIDE).ok())
    {
        Some(data) => {
            atomic_write(&image, &data)?;
            true
        }
        None => false,
    };
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let mut base = String::new();
    let loras: Vec<Value> = recipe
        .loras
        .iter()
        .map(|lora| {
            let file = models
                .iter()
                .find(|m| m.kind == Kind::Lora && m.name == lora.name);
            if base.is_empty() {
                base = file.map(|f| f.info.base_model.clone()).unwrap_or_default();
            }
            json!({
                "file_name": stem(&lora.name),
                "hash": file.map(|f| f.info.sha256.to_lowercase()).unwrap_or_default(),
                "strength": lora.strength_model,
                "modelVersionId": file.and_then(|f| f.info.civitai_version_id).unwrap_or(0),
                "modelName": file.map(|f| f.info.model_name.clone()).unwrap_or_default(),
                "modelVersionName": file.map(|f| f.info.version_name.clone()).unwrap_or_default(),
                "isDeleted": false,
                "exclude": !lora.enabled,
            })
        })
        .collect();
    let stack: Vec<String> = recipe
        .loras
        .iter()
        .filter(|l| l.enabled)
        .map(|l| format!("<lora:{}:{}>", stem(&l.name), l.strength_model))
        .collect();
    let mut value = json!({
        "id": recipe.id,
        "file_path": if pictured { image.display().to_string() } else { String::new() },
        "title": recipe.name,
        "modified": now,
        "created_date": now,
        "base_model": base,
        "loras": loras,
        "gen_params": {},
        "loras_stack": stack.join(" "),
        "tags": [],
    });
    if let Some(model) = &recipe.model {
        let file = models
            .iter()
            .find(|m| m.kind == Kind::Checkpoint && &m.name == model);
        value["checkpoint"] = json!({
            "type": "checkpoint",
            "modelVersionId": file.and_then(|f| f.info.civitai_version_id).unwrap_or(0),
            "modelId": file.and_then(|f| f.info.civitai_model_id).unwrap_or(0),
            "name": file.map(|f| f.info.model_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| stem(model).to_owned()),
            "version": file.map(|f| f.info.version_name.clone()).unwrap_or_default(),
            "hash": file.map(|f| f.info.sha256.to_lowercase()).unwrap_or_default(),
            "file_name": stem(model),
            "modelName": file.map(|f| f.info.model_name.clone()).unwrap_or_default(),
            "modelVersionName": file.map(|f| f.info.version_name.clone()).unwrap_or_default(),
            "baseModel": file.map(|f| f.info.base_model.clone()).unwrap_or_default(),
        });
    }
    if let Some(sampling) = &recipe.sampling {
        value["gen_params"] = json!({"steps": sampling.steps, "cfg_scale": sampling.cfg, "sampler": sampling.sampler});
    }
    let extra = Extra {
        family: recipe.family.clone(),
        profile: recipe.profile.clone(),
        model: recipe.model.is_some(),
        sampling: recipe.sampling.is_some(),
        scheduler: recipe
            .sampling
            .as_ref()
            .map(|s| s.scheduler.clone())
            .unwrap_or_default(),
        loras: recipe
            .loras
            .iter()
            .map(|l| LoraExtra {
                name: l.name.clone(),
                strength_clip: l.strength_clip,
                trigger: l.trigger.clone(),
            })
            .collect(),
    };
    write_extra(root, &recipe.id, &extra)?;
    let path = dir.join(format!("{}.recipe.json", recipe.id));
    let data = serde_json::to_vec_pretty(&value)
        .context(msg!("error.file.check", path = path.display()))?;
    atomic_write(&path, &data)
}

fn write_extra(root: &Path, id: &str, extra: &Extra) -> Result<()> {
    let path = extra_path(root, id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .context(msg!("error.file.check", path = parent.display()))?;
    }
    let data = serde_json::to_vec_pretty(extra)
        .context(msg!("error.file.check", path = path.display()))?;
    atomic_write(&path, &data)
}

fn folder(root: &Path) -> PathBuf {
    root.join("data").join("recipes")
}

fn json_path(root: &Path, id: &str) -> PathBuf {
    folder(root).join(format!("{id}.json"))
}

fn picture_path(root: &Path, id: &str) -> PathBuf {
    folder(root).join(format!("{id}.webp"))
}

/// 이름순. 읽을 수 없는 파일은 건너뛰고 그대로 둔다. `models`는 LM 레시피의 모델을 해시로 찾는 데 쓴다
pub fn list(root: &Path, models: &[ModelFile]) -> Vec<Entry> {
    let mut found = own_list(root);
    if let Some(dir) = shared_dir() {
        let mut files = Vec::new();
        shared_files(&dir, 3, &mut files);
        found.extend(files.iter().filter_map(|p| from_shared(root, p, models)));
    }
    found.sort_by_key(|e| e.recipe.name.to_lowercase());
    found
}

fn own_list(root: &Path) -> Vec<Entry> {
    let Ok(entries) = std::fs::read_dir(folder(root)) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .filter_map(|p| {
            let recipe: Recipe = serde_json::from_slice(&std::fs::read(&p).ok()?).ok()?;
            let picture = p.with_extension("webp");
            Some(Entry {
                made: made_secs(&recipe.id, &p),
                recipe,
                picture: picture.is_file().then_some(picture),
            })
        })
        .collect()
}

fn write(root: &Path, recipe: &Recipe) -> Result<()> {
    let path = json_path(root, &recipe.id);
    let data = serde_json::to_vec_pretty(recipe)
        .context(msg!("error.file.check", path = path.display()))?;
    atomic_write(&path, &data)
}

/// `picture`는 레시피 그림으로 삼을 원본. 못 읽으면 그림 없이 저장한다.
/// LoRA Manager와 함께 쓰면 그 형식으로 그 폴더에 쓴다
pub fn save(
    root: &Path,
    recipe: &Recipe,
    picture: Option<&Path>,
    models: &[ModelFile],
) -> Result<()> {
    if let Some(dir) = shared_dir() {
        return save_shared(root, &dir, recipe, picture, models);
    }
    let folder = folder(root);
    std::fs::create_dir_all(&folder).context(msg!("error.file.check", path = folder.display()))?;
    if let Some(data) = picture
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|data| crate::model_info::encode_webp(&data, PICTURE_SIDE).ok())
    {
        atomic_write(&picture_path(root, &recipe.id), &data)?;
    }
    write(root, recipe)
}

/// 이름만 바꾼다. LM 레시피는 그 파일의 제목만 고치고 나머지는 그대로 둔다
pub fn rename(root: &Path, id: &str, name: &str) -> Result<()> {
    let name = name.trim();
    let own = json_path(root, id);
    if own.is_file() {
        return set_title(&own, "name", name);
    }
    match shared_file(id) {
        Some(file) => set_title(&file, "title", name),
        None => Err(crate::Error::new(msg!(
            "error.file.check",
            path = own.display()
        ))),
    }
}

fn set_title(path: &Path, key: &str, name: &str) -> Result<()> {
    let check = || msg!("error.file.check", path = path.display());
    let data = std::fs::read(path).context(check())?;
    let mut value: Value = serde_json::from_slice(&data).context(check())?;
    value[key] = name.into();
    let data = serde_json::to_vec_pretty(&value).context(check())?;
    atomic_write(path, &data)
}

pub fn trash(root: &Path, id: &str) -> Result<()> {
    let mut paths = vec![
        json_path(root, id),
        picture_path(root, id),
        extra_path(root, id),
    ];
    if let Some(file) = shared_file(id) {
        let image = std::fs::read(&file)
            .ok()
            .and_then(|d| serde_json::from_slice::<Value>(&d).ok())
            .and_then(|v| {
                v.get("file_path")
                    .and_then(Value::as_str)
                    .map(PathBuf::from)
            })
            .filter(|p| !p.as_os_str().is_empty());
        paths.extend(image);
        paths.push(file);
    }
    for path in paths {
        if path.is_file() {
            trash::delete(crate::results::plain_path(&path)).context("error.trash.send")?;
        }
    }
    Ok(())
}

/// 모델의 이름이 바뀌면 레시피도 따라간다
pub fn rewrite(root: &Path, renames: &[Rename]) -> Result<()> {
    // LM 레시피는 해시로 모델을 찾으므로 고치지 않고, 앱이 따로 둔 LoRA 이름만 따라 고친다
    if let Ok(entries) = std::fs::read_dir(folder(root).join("lm")) {
        for path in entries.filter_map(|e| e.ok()).map(|e| e.path()) {
            let Some(mut extra) = std::fs::read(&path)
                .ok()
                .and_then(|d| serde_json::from_slice::<Extra>(&d).ok())
            else {
                continue;
            };
            let mut changed = false;
            for rename in renames.iter().filter(|r| r.kind == Kind::Lora) {
                for lora in extra.loras.iter_mut().filter(|l| l.name == rename.old) {
                    lora.name.clone_from(&rename.new);
                    changed = true;
                }
            }
            if changed {
                let data = serde_json::to_vec_pretty(&extra)
                    .context(msg!("error.file.check", path = path.display()))?;
                atomic_write(&path, &data)?;
            }
        }
    }
    for entry in own_list(root) {
        let mut recipe = entry.recipe;
        let mut changed = false;
        for rename in renames {
            match rename.kind {
                Kind::Lora => {
                    for lora in recipe.loras.iter_mut().filter(|l| l.name == rename.old) {
                        lora.name.clone_from(&rename.new);
                        changed = true;
                    }
                }
                Kind::Checkpoint if recipe.model.as_deref() == Some(&rename.old) => {
                    recipe.model = Some(rename.new.clone());
                    changed = true;
                }
                Kind::Checkpoint => {}
            }
        }
        if changed {
            write(root, &recipe)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings(lora: &str, model: &str, steps: u32) -> Settings {
        serde_json::from_value(serde_json::json!({
            "profile": model, "family": "f", "model": model, "batch_count": 1,
            "loras": [{"name": lora, "enabled": true, "strength_model": 0.5, "trigger": "t"}],
            "width": 1, "height": 1, "seed": 1, "seed_mode": "fixed", "steps": steps, "cfg": 1.0,
            "sampler": "s", "scheduler": "s", "extra": {}
        }))
        .unwrap()
    }

    #[test]
    fn applying_changes_only_what_the_recipe_holds_and_reverts() {
        let source = settings("a", "m1", 30);
        let before = settings("b", "m2", 8);
        let loras_only = Recipe::from_settings(" x ", &source, false, false);
        let mut now = before.clone();
        loras_only.apply(&mut now);
        assert_eq!(
            (now.loras[0].name.as_str(), now.model.as_str(), now.steps),
            ("a", "m2", 8)
        );
        loras_only.revert(&mut now, &before);
        assert_eq!(now, before);
        let all = Recipe::from_settings("x", &source, true, true);
        all.apply(&mut now);
        assert_eq!((now.model.as_str(), now.steps), ("m1", 30));
        all.revert(&mut now, &before);
        assert_eq!(now, before);
        assert_eq!(loras_only.name, "x");
    }

    #[test]
    fn saved_recipes_follow_a_renamed_lora() {
        let root = std::env::temp_dir().join(format!("pa-recipes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let recipe = Recipe::from_settings("x", &settings("a", "m", 1), false, false);
        save(&root, &recipe, None, &[]).unwrap();
        let rename = Rename {
            kind: Kind::Lora,
            root_folder: "loras",
            old: "a".into(),
            new: "z".into(),
        };
        rewrite(&root, &[rename]).unwrap();
        let found = list(&root, &[]);
        assert_eq!(found.len(), 1);
        assert!(found[0].recipe.uses(Kind::Lora, "z"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn shared_recipes_keep_what_the_lm_format_cannot_hold() {
        let root = std::env::temp_dir().join(format!("pa-lm-recipes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let shared = root.join("lm");
        let mut source = settings("Anima\\x.safetensors", "m", 20);
        source.loras[0].strength_clip = Some(0.3);
        source.loras.push(Lora {
            name: "y.safetensors".into(),
            enabled: false,
            strength_model: 0.8,
            strength_clip: None,
            trigger: String::new(),
        });
        let recipe = Recipe::from_settings("r", &source, false, true);
        save_shared(&root, &shared, &recipe, None, &[]).unwrap();
        let file = shared.join(format!("{}.recipe.json", recipe.id));
        let written: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        // LM이 꼭 읽는 칸과 LM 쪽 이름
        assert_eq!(written["title"], json!("r"));
        assert_eq!(written["file_path"], json!(""));
        assert_eq!(written["loras"][0]["file_name"], json!("x"));
        assert_eq!(written["loras"][1]["exclude"], json!(true));
        assert_eq!(written["loras_stack"], json!("<lora:x:0.5>"));
        let read = from_shared(&root, &file, &[]).unwrap().recipe;
        // 모델 폴더를 모르면 LM의 파일 이름으로 보인다. 앱이 따로 둔 값은 이름이 같을 때 붙는다
        assert_eq!(read.loras[1].name, "y");
        assert!(!read.loras[1].enabled);
        assert_eq!(read.family, "f");
        assert_eq!(read.sampling.as_ref().map(|s| s.steps), Some(20));
        assert_eq!(read.model, None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn renaming_changes_only_the_title() {
        let root = std::env::temp_dir().join(format!("pa-rename-{}", std::process::id()));
        std::fs::create_dir_all(folder(&root)).unwrap();
        let recipe = Recipe::from_settings("old", &settings("a", "m", 8), true, true);
        write(&root, &recipe).unwrap();
        rename(&root, &recipe.id, "  new  ").unwrap();
        let listed = own_list(&root);
        assert_eq!(listed[0].recipe.name, "new");
        assert_eq!(listed[0].recipe.loras, recipe.loras);
        assert!(listed[0].made > 0);

        let shared = root.join("x.recipe.json");
        std::fs::write(&shared, r#"{"id":"x","title":"old","keep":[1,2]}"#).unwrap();
        set_title(&shared, "title", "new").unwrap();
        let value: Value = serde_json::from_slice(&std::fs::read(&shared).unwrap()).unwrap();
        assert_eq!(value, json!({"id": "x", "title": "new", "keep": [1, 2]}));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
