//! 모델 파일의 이동·이름 바꾸기·삭제. 사용자의 명령으로만 부른다.
//!
//! 정보 파일과 미리보기는 모델과 함께 가고, 작품은 모델을 이름(폴더 기준 상대 경로)으로 기억하므로
//! 옮길 때 함께 고친다. 삭제는 휴지통으로만 보낸다.

use crate::model::{Settings, Work};
use crate::model_info::{self, Kind, ModelFile};
use crate::store::Library;
use crate::util::atomic_write;
use crate::{Context, Result, fail, msg};
use serde_json::Value;
use std::path::{Component, Path, PathBuf};

/// 모델과 함께 다니는 파일의 꼬리(`이름` 뒤에 붙는다)
const COMPANIONS: [&str; 11] = [
    "metadata.json",
    "civitai.info",
    "webp",
    "png",
    "jpg",
    "jpeg",
    "preview.webp",
    "preview.png",
    "preview.jpg",
    "preview.jpeg",
    // 영상을 표지로 고른 때의 원본 영상(`model_info::PREVIEW_VIDEO`)
    "preview.mp4",
];
/// LoRA Manager가 자기 자료를 두는 곳이라 폴더 목록에 넣지 않는다
const SKIPPED: &str = "recipes";
const MAX_DEPTH: usize = 8;

/// 한 모델의 바뀐 이름. 작품에 적힌 값은 `old`·`new`이다
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rename {
    pub kind: Kind,
    pub root_folder: &'static str,
    pub old: String,
    pub new: String,
}

fn companion(model: &Path, tail: &str) -> PathBuf {
    model.with_extension(tail)
}

fn plain_name(name: &str) -> bool {
    !name.is_empty()
        && Path::new(name)
            .components()
            .all(|c| matches!(c, Component::Normal(_)))
        && name.split('\\').all(|part| {
            !part.is_empty()
                && !part.starts_with('.')
                && !part.ends_with(['.', ' '])
                && !part.contains(['<', '>', ':', '"', '/', '|', '?', '*'])
        })
}

/// 아직 없는 경로면 있는 윗폴더까지 올라가 실제 위치의 드라이브를 본다
fn volume_of(path: &Path) -> Option<std::ffi::OsString> {
    let real = path.ancestors().find_map(|p| p.canonicalize().ok())?;
    match real.components().next()? {
        Component::Prefix(prefix) => Some(prefix.as_os_str().to_ascii_lowercase()),
        _ => None,
    }
}

/// 하위 폴더나 모델 파일이 하나라도 있는 폴더인가
fn holds_models(folder: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return false;
    };
    entries.filter_map(|e| e.ok()).any(|entry| {
        let path = entry.path();
        path.is_dir() && !entry.file_name().to_string_lossy().starts_with('.')
            || path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("safetensors"))
    })
}

/// `model_root` 아래 `kind`의 하위 폴더. 이름은 `LoRA`면 `Krea 2\style`, 그 밖에는 `checkpoints\SDXL`처럼 폴더부터
pub fn folders(model_root: &Path, kind: Kind) -> Vec<String> {
    fn walk(folder: &Path, prefix: &str, depth: usize, found: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(folder) else {
            return;
        };
        for entry in entries.filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || (depth == 0 && name == SKIPPED) || !entry.path().is_dir() {
                continue;
            }
            let relative = if prefix.is_empty() {
                name
            } else {
                format!("{prefix}\\{name}")
            };
            found.push(relative.clone());
            if depth < MAX_DEPTH {
                walk(&entry.path(), &relative, depth + 1, found);
            }
        }
    }
    let mut found = Vec::new();
    for root in kind.folders() {
        let folder = model_root.join(root);
        let prefix = match kind {
            Kind::Lora => String::new(),
            // 옛 이름의 빈 폴더(`unet`: 안내 글 파일만 있음)는 트리에 보이지 않는다
            Kind::Checkpoint
                if folder.is_dir() && (*root == "checkpoints" || holds_models(&folder)) =>
            {
                found.push((*root).to_owned());
                (*root).to_owned()
            }
            Kind::Checkpoint => continue,
        };
        walk(&folder, &prefix, 0, &mut found);
    }
    found.sort_by_key(|f| f.to_lowercase());
    found
}

/// 옮긴 결과. 모델 파일은 옮겼고 `left`는 함께 가야 할 것 중 못 한 첫 번째 일이다
#[derive(Debug)]
pub struct Moved {
    pub rename: Rename,
    pub left: Option<crate::Error>,
}

/// 모델을 `new_name`(같은 모델 폴더 안의 상대 경로)으로 옮긴다
pub fn move_model(
    program_root: &Path,
    model_root: &Path,
    file: &ModelFile,
    new_name: &str,
) -> Result<Moved> {
    let extension = |name: &str| Path::new(name).extension().map(|e| e.to_ascii_lowercase());
    if !plain_name(new_name) || extension(new_name) != extension(&file.name) {
        return fail(msg!("error.model.name", name = new_name));
    }
    let target = model_root.join(file.root_folder).join(new_name);
    if target.exists()
        || COMPANIONS[..1]
            .iter()
            .any(|t| companion(&target, t).exists())
    {
        return fail(msg!("error.model.exists", name = new_name));
    }
    let parent = target.parent().map(Path::to_path_buf).unwrap_or_default();
    // 실제로 다른 드라이브(정션)면 옮기기가 복사가 되어야 해서 하지 않는다
    if volume_of(&file.path) != volume_of(&parent) {
        return fail(msg!("error.model.other_drive", name = new_name));
    }
    std::fs::create_dir_all(&parent).context(msg!("error.file.check", path = parent.display()))?;
    std::fs::rename(&file.path, &target)
        .context(msg!("error.model.move", path = file.path.display()))?;
    // 여기부터는 실패해도 모델은 이미 옮겨졌다. 작품의 이름을 고칠 수 있게 결과는 돌려준다
    let mut left = None;
    for tail in COMPANIONS {
        let from = companion(&file.path, tail);
        let to = companion(&target, tail);
        if from.is_file() {
            let done = std::fs::rename(&from, &to)
                .context(msg!("error.model.move", path = from.display()));
            left = left.or(done.err());
        }
    }
    left = left.or(patch_sidecar(&target).err());
    let renamed = Rename {
        kind: file.kind,
        root_folder: file.root_folder,
        old: file.name.clone(),
        new: new_name.to_owned(),
    };
    let moved = ModelFile {
        name: new_name.to_owned(),
        ..file.clone()
    };
    let before = model_info::backup_path(program_root, file);
    let after = model_info::backup_path(program_root, &moved);
    if before.is_file() && !after.exists() {
        // 백업은 되돌릴 때만 쓰는 것이라 못 옮겨도 이동은 끝난 것이다
        if let Some(folder) = after.parent() {
            let _ = std::fs::create_dir_all(folder);
        }
        let _ = std::fs::rename(before, after);
    }
    Ok(Moved {
        rename: renamed,
        left,
    })
}

/// 정보 파일 안에 적힌 자기 위치를 새 위치로 바꾼다
fn patch_sidecar(model: &Path) -> Result<()> {
    let sidecar = model_info::sidecar(model);
    if !sidecar.is_file() {
        return Ok(());
    }
    let data =
        std::fs::read(&sidecar).context(msg!("error.file.read", path = sidecar.display()))?;
    let Ok(Value::Object(mut meta)) = serde_json::from_slice::<Value>(&data) else {
        return Ok(());
    };
    let forward = |p: &Path| p.display().to_string().replace('\\', "/");
    let stem = model
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    meta.insert("file_name".into(), stem.into());
    meta.insert("file_path".into(), forward(model).into());
    if let Some(preview) = ["webp", "png", "jpg", "jpeg"]
        .iter()
        .map(|t| companion(model, t))
        .find(|p| p.is_file())
    {
        meta.insert("preview_url".into(), forward(&preview).into());
    }
    let mut text =
        serde_json::to_string_pretty(&Value::Object(meta)).context("error.model.meta_write")?;
    if data.windows(2).any(|pair| pair == b"\r\n") {
        text = text.replace('\n', "\r\n");
    }
    atomic_write(&sidecar, text.as_bytes())
}

/// 모델과 함께 다니는 파일을 모두 휴지통으로 보낸다. 하나라도 휴지통에 담기지 않을 크기면
/// 아무것도 지우지 않는다. 지운 모델 파일의 경로를 돌려주고, 중간에 실패하면 거기서 멈춘다
pub fn trash_models(files: &[ModelFile]) -> (Vec<PathBuf>, Option<crate::Error>) {
    let mut plan: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for file in files {
        let mut targets = vec![file.path.clone()];
        targets.extend(
            COMPANIONS
                .iter()
                .map(|t| companion(&file.path, t))
                .filter(|p| p.is_file()),
        );
        let real: Result<Vec<PathBuf>> = targets
            .iter()
            .map(|path| {
                path.canonicalize()
                    .context(msg!("error.file.missing", path = path.display()))
            })
            .collect();
        match real {
            Ok(real) => plan.push((file.path.clone(), real)),
            Err(error) => return (Vec::new(), Some(error)),
        }
    }
    let all: Vec<PathBuf> = plan.iter().flat_map(|(_, real)| real.clone()).collect();
    if let Err(error) = crate::recycle::check(&all) {
        return (Vec::new(), Some(error));
    }
    let mut gone = Vec::new();
    for (model, real) in plan {
        // 모델 파일이 첫 번째라, 못 담으면 정보와 미리보기도 그대로 남는다
        for (index, path) in real.iter().enumerate() {
            let sent = trash::delete(crate::results::plain_path(path)).context("error.trash.send");
            if let Err(error) = sent {
                if index > 0 {
                    gone.push(model);
                }
                return (gone, Some(error));
            }
        }
        gone.push(model);
    }
    (gone, None)
}

pub fn rewrite_settings(settings: &mut Settings, renames: &[Rename]) -> bool {
    let mut changed = false;
    for rename in renames {
        match rename.kind {
            Kind::Checkpoint if settings.model == rename.old => {
                settings.model.clone_from(&rename.new);
                changed = true;
            }
            Kind::Lora => {
                for lora in settings.loras.iter_mut().filter(|l| l.name == rename.old) {
                    lora.name.clone_from(&rename.new);
                    changed = true;
                }
            }
            Kind::Checkpoint => {}
        }
    }
    changed
}

pub fn rewrite_work(work: &mut Work, renames: &[Rename]) -> bool {
    let mut changed = false;
    for version in &mut work.versions {
        if let Some(settings) = version.settings.as_mut() {
            changed |= rewrite_settings(settings, renames);
        }
        for result in &mut version.results {
            if let Some(snapshot) = result.snapshot.as_mut() {
                changed |= rewrite_settings(&mut snapshot.settings, renames);
            }
        }
    }
    changed
}

/// 작품에 적힌 모델 이름을 고친다. 새 테이크를 만들지 않고 수정 시각도 그대로 둔다.
/// `lock`은 작품 파일을 읽고 쓰는 동안만 잡는다. 고친 작품 수를 돌려준다.
pub fn rewrite_works<G>(
    library: &Library,
    renames: &[Rename],
    mut lock: impl FnMut() -> G,
) -> Result<usize> {
    if renames.is_empty() {
        return Ok(0);
    }
    let mut count = 0;
    let mut failed = None;
    // 작품 하나를 못 고쳐도 나머지는 고친다
    for listed in library.list()?.works {
        let _guard = lock();
        let done = library.load(&listed.id).and_then(|mut work| {
            if rewrite_work(&mut work, renames) {
                library.rewrite(&work)?;
                count += 1;
            }
            Ok(())
        });
        failed = failed.or(done.err());
    }
    failed.map_or(Ok(count), Err)
}

/// 이 모델들 가운데 하나라도 쓰는 작품의 수
pub fn works_using(works: &[Work], models: &[(Kind, String)]) -> usize {
    let uses = |settings: &Settings| {
        models.iter().any(|(kind, name)| match kind {
            Kind::Checkpoint => settings.model == *name,
            Kind::Lora => settings.loras.iter().any(|l| l.name == *name),
        })
    };
    works
        .iter()
        .filter(|w| {
            w.versions
                .iter()
                .any(|v| v.settings.as_ref().is_some_and(&uses))
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sandbox(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pa-model-ops-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("models").join("loras")).unwrap();
        root
    }

    #[test]
    fn empty_legacy_checkpoint_folder_is_hidden() {
        let root = sandbox("legacy");
        let models = &root.join("models");
        std::fs::create_dir_all(models.join("checkpoints")).unwrap();
        std::fs::create_dir_all(models.join("unet")).unwrap();
        std::fs::write(models.join("unet").join("put_unet_files_here"), b"").unwrap();
        std::fs::create_dir_all(models.join("diffusion_models").join("Anima")).unwrap();
        let found = folders(models, Kind::Checkpoint);
        assert_eq!(
            found,
            ["checkpoints", "diffusion_models", r"diffusion_models\Anima"]
        );
        std::fs::write(models.join("unet").join("m.safetensors"), b"x").unwrap();
        assert!(folders(models, Kind::Checkpoint).contains(&"unet".to_owned()));
    }

    #[test]
    fn moving_takes_the_info_and_preview_along() {
        let root = sandbox("move");
        let models = root.join("models");
        let model = models.join("loras").join("a.safetensors");
        std::fs::write(&model, b"x").unwrap();
        std::fs::write(model.with_extension("webp"), b"p").unwrap();
        std::fs::write(
            model.with_extension("metadata.json"),
            br#"{"file_name":"a","keep":1}"#,
        )
        .unwrap();
        let file = model_info::scan(&models).remove(0);
        let moved = move_model(&root, &models, &file, r"Krea 2\b.safetensors").unwrap();
        assert!(moved.left.is_none());
        let renamed = moved.rename;
        assert_eq!(renamed.new, r"Krea 2\b.safetensors");
        let moved = models.join("loras").join("Krea 2");
        assert!(moved.join("b.safetensors").is_file() && moved.join("b.webp").is_file());
        let meta: Value =
            serde_json::from_slice(&std::fs::read(moved.join("b.metadata.json")).unwrap()).unwrap();
        assert_eq!(meta["file_name"], "b");
        assert_eq!(meta["keep"], 1);
        assert!(!model.exists() && !model.with_extension("webp").exists());
        assert_eq!(folders(&models, Kind::Lora), ["Krea 2"]);
        // 바깥으로 나가는 이름과 확장자가 바뀌는 이름은 받지 않는다
        let file = model_info::scan(&models).remove(0);
        for bad in [r"..\c.safetensors", "c.ckpt", r"C:\c.safetensors", ""] {
            assert!(move_model(&root, &models, &file, bad).is_err(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_new_name_comes_back_even_if_a_companion_is_stuck() {
        let root = sandbox("stuck");
        let models = root.join("models");
        let loras = models.join("loras");
        std::fs::write(loras.join("a.safetensors"), b"x").unwrap();
        std::fs::write(loras.join("a.webp"), b"p").unwrap();
        // 같은 이름의 폴더가 있으면 미리보기는 못 옮긴다
        std::fs::create_dir_all(loras.join("b.webp").join("x")).unwrap();
        let file = model_info::scan(&models).remove(0);
        let moved = move_model(&root, &models, &file, "b.safetensors").unwrap();
        assert_eq!(moved.rename.new, "b.safetensors");
        assert!(moved.left.is_some() && loras.join("b.safetensors").is_file());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn only_the_same_kind_of_name_is_rewritten() {
        let mut settings: Settings = serde_json::from_value(serde_json::json!({
            "profile": "p", "family": "f", "model": "m.safetensors", "batch_count": 1,
            "loras": [{"name": "m.safetensors", "strength_model": 1.0, "enabled": true, "trigger": ""}],
            "width": 1, "height": 1, "seed": 1, "seed_mode": "fixed", "steps": 1, "cfg": 1.0,
            "sampler": "s", "scheduler": "s", "extra": {}
        }))
        .unwrap();
        let rename = Rename {
            kind: Kind::Lora,
            root_folder: "loras",
            old: "m.safetensors".into(),
            new: r"x\m.safetensors".into(),
        };
        assert!(rewrite_settings(&mut settings, &[rename]));
        assert_eq!(settings.model, "m.safetensors");
        assert_eq!(settings.loras[0].name, r"x\m.safetensors");
    }
}
