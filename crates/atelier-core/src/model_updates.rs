//! CivitAI의 업데이트 확인과 같은 파일 찾기.
//!
//! 업데이트는 눌렀을 때만 확인하고, 보내는 것은 모델 번호뿐이다. 확인한 목록과 건너뛴 버전은
//! `config\model_updates.json`에 둔다(LoRA Manager는 자기 DB를 쓰므로 함께 쓰지 않는다).

use crate::civitai::{self, Link};
use crate::model_info::{self, Kind, ModelFile};
use crate::util::atomic_write;
use crate::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Version {
    pub id: u64,
    pub name: String,
    pub base_model: String,
    /// 받을 수 없으면 0
    pub size: u64,
    /// 2026-01-31. 모르면 빈 글
    pub published: String,
    /// 유료·얼리 액세스 버전. 이 값을 받기 전에 저장한 목록에는 없다(거짓)
    #[serde(default)]
    pub gated: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Entry {
    /// CivitAI가 준 순서(새것이 앞)
    pub versions: Vec<Version>,
    pub skipped: BTreeSet<u64>,
    /// 이 모델은 업데이트를 알리지 않는다
    pub muted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Updates {
    /// 마지막으로 확인한 날짜
    pub checked: String,
    /// CivitAI의 모델 번호별
    pub models: BTreeMap<u64, Entry>,
}

fn file(root: &Path) -> PathBuf {
    crate::paths::config(root).join("model_updates.json")
}

/// 없거나 깨졌으면 빈 것으로 시작한다. 다시 확인하면 채워진다
pub fn load(root: &Path) -> Updates {
    std::fs::read(file(root))
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default()
}

pub fn save(root: &Path, updates: &Updates) -> Result<()> {
    let data = serde_json::to_vec_pretty(updates).context("error.model.meta_write")?;
    atomic_write(&file(root), &data)
}

/// 확인할 모델 번호
pub fn ids(files: &[ModelFile]) -> Vec<u64> {
    let set: BTreeSet<u64> = files
        .iter()
        .filter_map(|f| f.info.civitai_model_id)
        .collect();
    set.into_iter().collect()
}

/// 모델 하나의 버전 목록을 CivitAI에 묻는다
pub fn fetch(model: u64) -> Result<Vec<Version>> {
    let found = civitai::lookup(Link {
        model: Some(model),
        version: None,
    })?;
    Ok(found
        .versions
        .iter()
        .map(|v| Version {
            id: v.id,
            name: v.name.clone(),
            base_model: v.base_model.clone(),
            size: v.download.as_ref().map_or(0, |d| d.size),
            published: v.published(),
            gated: v.gated(),
        })
        .collect())
}

/// 같은 계열의 버전만 업데이트로 센다
fn same_family(a: &str, b: &str) -> bool {
    match (civitai::family_folder(a), civitai::family_folder(b)) {
        (Some(a), Some(b)) => a == b,
        _ => a.eq_ignore_ascii_case(b),
    }
}

/// 이 모델보다 새 버전. 내가 가진 가장 새것보다 앞에 있고 같은 계열이며 받을 수 있는 것만
/// (`hide_gated`면 유료·얼리 액세스도 뺀다). 건너뛴 것도 담아 돌려주므로 부르는 쪽에서 `skipped`로 가른다
pub fn newer<'a>(
    updates: &'a Updates,
    file: &ModelFile,
    files: &[ModelFile],
    hide_gated: bool,
) -> Vec<&'a Version> {
    let Some(entry) = file
        .info
        .civitai_model_id
        .and_then(|id| updates.models.get(&id))
    else {
        return Vec::new();
    };
    let Some(mine) = entry
        .versions
        .iter()
        .find(|v| Some(v.id) == file.info.civitai_version_id)
    else {
        return Vec::new();
    };
    let owned: BTreeSet<u64> = files
        .iter()
        .filter(|f| f.info.civitai_model_id == file.info.civitai_model_id)
        .filter_map(|f| f.info.civitai_version_id)
        .collect();
    // CivitAI가 주는 버전 순서는 게시일 순이 아닐 때가 있다. 최신이 위로 오게 세운 뒤 내 것에서 멈춘다
    let mut family: Vec<&Version> = entry
        .versions
        .iter()
        .filter(|v| same_family(&v.base_model, &mine.base_model))
        .collect();
    family.sort_by(|a, b| b.published.cmp(&a.published));
    family
        .into_iter()
        .take_while(|v| !owned.contains(&v.id))
        .filter(|v| v.size > 0 && !(hide_gated && v.gated))
        .collect()
}

/// 상세창 「버전」 칸의 버전. 게시일이 최신인 것이 위(모르는 날짜는 맨 아래).
/// `all`이 아니면 내 파일과 같은 계열만 보인다(내 버전을 목록에서 못 찾으면 파일 정보의 계열).
/// `hide_gated`면 유료·얼리 액세스 버전을 뺀다(내 파일이 있는 버전은 남긴다)
pub fn listed<'a>(
    updates: &'a Updates,
    file: &ModelFile,
    all: bool,
    hide_gated: bool,
) -> Vec<&'a Version> {
    let Some(entry) = file
        .info
        .civitai_model_id
        .and_then(|id| updates.models.get(&id))
    else {
        return Vec::new();
    };
    let family = entry
        .versions
        .iter()
        .find(|v| Some(v.id) == file.info.civitai_version_id)
        .map_or(file.info.base_model.as_str(), |v| v.base_model.as_str());
    let mut shown: Vec<&Version> = entry
        .versions
        .iter()
        .filter(|v| all || v.base_model.is_empty() || same_family(&v.base_model, family))
        .filter(|v| !(hide_gated && v.gated) || Some(v.id) == file.info.civitai_version_id)
        .collect();
    shown.sort_by(
        |a, b| match (a.published.is_empty(), b.published.is_empty()) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Greater,
            (false, true) => std::cmp::Ordering::Less,
            (false, false) => b.published.cmp(&a.published),
        },
    );
    shown
}

/// 카드에 붙이는 수. 알리지 않기로 했거나 건너뛴 것은 뺀다
pub fn pending(
    updates: &Updates,
    file: &ModelFile,
    files: &[ModelFile],
    hide_gated: bool,
) -> usize {
    let Some(entry) = file
        .info
        .civitai_model_id
        .and_then(|id| updates.models.get(&id))
    else {
        return 0;
    };
    if entry.muted {
        return 0;
    }
    newer(updates, file, files, hide_gated)
        .iter()
        .filter(|v| !entry.skipped.contains(&v.id))
        .count()
}

/// 내용이 같은 파일의 묶음. 크기가 같은 것만 해시를 새로 잰다(정보 파일의 해시는 낡았을 수 있어
/// 지우는 근거로 쓰지 않는다). 정션 때문에 두 경로로 보이는 한 파일은 하나로 친다
pub fn duplicates(files: &[ModelFile]) -> Result<Vec<Vec<PathBuf>>> {
    let mut by_size: BTreeMap<(bool, u64), BTreeMap<PathBuf, PathBuf>> = BTreeMap::new();
    for file in files.iter().filter(|f| f.size > 0) {
        let real = file
            .path
            .canonicalize()
            .unwrap_or_else(|_| file.path.clone());
        by_size
            .entry((file.kind == Kind::Lora, file.size))
            .or_default()
            .entry(real)
            .or_insert_with(|| file.path.clone());
    }
    let mut groups = Vec::new();
    for same in by_size.into_values().filter(|g| g.len() > 1) {
        let mut by_hash: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
        for path in same.into_values() {
            by_hash
                .entry(model_info::hash_model(&path)?)
                .or_default()
                .push(path);
        }
        groups.extend(by_hash.into_values().filter(|g| g.len() > 1).map(|mut g| {
            g.sort();
            g
        }));
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(id: u64, base: &str) -> Version {
        Version {
            id,
            base_model: base.into(),
            size: 1,
            ..Version::default()
        }
    }

    fn owned(model: &mut ModelFile, id: u64) {
        model.info.civitai_model_id = Some(7);
        model.info.civitai_version_id = Some(id);
    }

    #[test]
    fn only_newer_versions_of_the_same_family_are_counted() {
        let blank = model_info::read_file(
            Kind::Lora,
            "loras",
            "a.safetensors".into(),
            "a.safetensors".into(),
            1,
        );
        let mut old = blank.clone();
        owned(&mut old, 1);
        let mut updates = Updates::default();
        updates.models.insert(
            7,
            Entry {
                versions: vec![
                    version(4, "SDXL 1.0"),
                    version(3, "Anima"),
                    version(2, "Illustrious"),
                    version(1, "Pony"),
                ],
                ..Entry::default()
            },
        );
        let one = std::slice::from_ref(&old);
        let ids: Vec<u64> = newer(&updates, &old, one, false)
            .iter()
            .map(|v| v.id)
            .collect();
        assert_eq!(ids, [4, 2]);
        updates.models.get_mut(&7).unwrap().skipped.insert(4);
        assert_eq!(pending(&updates, &old, one, false), 1);
        // 가장 새것을 받으면 옛 파일의 표시도 사라진다
        let mut new = blank;
        owned(&mut new, 4);
        assert_eq!(pending(&updates, &old, &[old.clone(), new], false), 0);
        updates.models.get_mut(&7).unwrap().muted = true;
        assert_eq!(pending(&updates, &old, one, false), 0);
    }

    #[test]
    fn versions_out_of_date_order_still_count() {
        // CivitAI가 옛 버전을 먼저 줄 때도 내 것보다 새로 게시된 버전은 센다
        let mut mine = model_info::read_file(
            Kind::Lora,
            "loras",
            "a.safetensors".into(),
            "a.safetensors".into(),
            1,
        );
        owned(&mut mine, 1);
        let dated = |id, published: &str| Version {
            published: published.into(),
            ..version(id, "SDXL 1.0")
        };
        let mut updates = Updates::default();
        updates.models.insert(
            7,
            Entry {
                versions: vec![dated(1, "2023-07-29"), dated(2, "2024-09-14")],
                ..Entry::default()
            },
        );
        let one = std::slice::from_ref(&mine);
        assert_eq!(pending(&updates, &mine, one, false), 1);
    }

    #[test]
    fn the_version_list_follows_the_family_choice() {
        let mut mine = model_info::read_file(
            Kind::Lora,
            "loras",
            "a.safetensors".into(),
            "a.safetensors".into(),
            1,
        );
        owned(&mut mine, 1);
        let dated = |id, base: &str, published: &str| Version {
            published: published.into(),
            ..version(id, base)
        };
        let mut updates = Updates::default();
        updates.models.insert(
            7,
            Entry {
                versions: vec![
                    dated(1, "SDXL 1.0", "2024-01-01"),
                    dated(2, "Anima", "2025-01-01"),
                    dated(3, "SDXL 1.0", "2023-01-01"),
                ],
                ..Entry::default()
            },
        );
        let ids = |all| -> Vec<u64> {
            listed(&updates, &mine, all, false)
                .iter()
                .map(|v| v.id)
                .collect()
        };
        assert_eq!(ids(false), [1, 3]);
        assert_eq!(ids(true), [2, 1, 3]);
    }

    #[test]
    fn gated_versions_hide_unless_they_are_mine() {
        let mut mine = model_info::read_file(
            Kind::Lora,
            "loras",
            "a.safetensors".into(),
            "a.safetensors".into(),
            1,
        );
        owned(&mut mine, 1);
        let gated = |id, published: &str| Version {
            published: published.into(),
            gated: true,
            ..version(id, "SDXL 1.0")
        };
        let mut updates = Updates::default();
        updates.models.insert(
            7,
            Entry {
                versions: vec![gated(2, "2025-01-01"), gated(1, "2024-01-01")],
                ..Entry::default()
            },
        );
        let ids = |hide| -> Vec<u64> {
            listed(&updates, &mine, false, hide)
                .iter()
                .map(|v| v.id)
                .collect()
        };
        assert_eq!(ids(false), [2, 1]);
        assert_eq!(ids(true), [1], "내 파일의 버전은 남는다");
        let one = std::slice::from_ref(&mine);
        assert_eq!(pending(&updates, &mine, one, false), 1);
        assert_eq!(pending(&updates, &mine, one, true), 0);
    }

    #[test]
    fn same_content_is_found_and_different_content_is_not() {
        let root = std::env::temp_dir().join(format!("pa-dup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let loras = root.join("loras");
        std::fs::create_dir_all(loras.join("x")).unwrap();
        std::fs::write(loras.join("a.safetensors"), b"same").unwrap();
        std::fs::write(loras.join("x").join("b.safetensors"), b"same").unwrap();
        std::fs::write(loras.join("c.safetensors"), b"diff").unwrap();
        let files = model_info::scan(&root);
        let groups = duplicates(&files).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].len(), 2);
        // 같은 파일이 두 번 적혀 있어도 묶음이 되지 않는다
        let twice = vec![files[0].clone(), files[0].clone()];
        assert!(duplicates(&twice).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(root);
    }
}
