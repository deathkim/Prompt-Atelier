//! 이 PC에서 쓴 기록: 모델·LoRA 사용 횟수(`data\usage.json`)와 업스케일 성공·실패 크기(`data\memory.json`).
//! 기록을 못 읽거나 못 써도 생성은 계속한다.

use crate::model::Settings;
use crate::model_info::Kind;
use crate::model_ops::Rename;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 이 크기까지는 메모리 걱정이 없다고 본다. 8GB 그래픽 카드를 기준으로 잡은 어림값이다
pub const SAFE_MEGAPIXELS: f64 = 4.5;
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

fn file(root: &Path, name: &str) -> PathBuf {
    root.join("data").join(name)
}

fn load<T: Default + for<'a> Deserialize<'a>>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn store<T: Serialize>(path: &Path, value: &T) {
    let Ok(text) = serde_json::to_vec_pretty(value) else {
        return;
    };
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    // 쓰다가 끊겨도 앞 기록이 남게 옆에 쓰고 바꾼다
    let part = path.with_extension("part");
    if std::fs::write(&part, text).is_ok() {
        let _ = std::fs::rename(part, path);
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    pub models: BTreeMap<String, u64>,
    pub loras: BTreeMap<String, u64>,
    /// 위 횟수 가운데 LoRA Manager에 알려 그쪽도 센 것. 함께 보일 때 두 번 세지 않으려고 둔다
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reported_models: BTreeMap<String, u64>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub reported_loras: BTreeMap<String, u64>,
}

impl Usage {
    /// 보이는 사용 횟수. LoRA Manager가 센 횟수(`shared`)가 있으면 그것에 알리지 않은 이 앱의 횟수를 더한다
    pub fn shown(&self, kind: Kind, name: &str, shared: Option<u64>) -> u64 {
        let (mine, reported) = match kind {
            Kind::Checkpoint => (&self.models, &self.reported_models),
            Kind::Lora => (&self.loras, &self.reported_loras),
        };
        let mine = mine.get(name).copied().unwrap_or(0);
        match shared {
            Some(shared) => shared + mine.saturating_sub(reported.get(name).copied().unwrap_or(0)),
            None => mine,
        }
    }
}

pub fn usage(root: &Path) -> Usage {
    load(&file(root, "usage.json"))
}

/// 생성 한 장을 보낼 때마다 그 설정의 모델과 켜 둔 LoRA를 한 번씩 센다.
pub fn record_use(root: &Path, settings: &Settings) {
    let mut usage = usage(root);
    *usage.models.entry(settings.model.clone()).or_default() += 1;
    for lora in settings.loras.iter().filter(|l| l.enabled) {
        *usage.loras.entry(lora.name.clone()).or_default() += 1;
    }
    store(&file(root, "usage.json"), &usage);
}

/// LoRA Manager에 알린 생성 한 장. `record_use`로 이미 센 것 가운데 그쪽도 센 몫이다
pub fn record_reported(root: &Path, settings: &Settings) {
    let mut usage = usage(root);
    *usage
        .reported_models
        .entry(settings.model.clone())
        .or_default() += 1;
    for lora in settings.loras.iter().filter(|l| l.enabled) {
        *usage.reported_loras.entry(lora.name.clone()).or_default() += 1;
    }
    store(&file(root, "usage.json"), &usage);
}

/// 모델의 이름이 바뀌면 사용 횟수도 따라간다
pub fn rename_uses(root: &Path, renames: &[Rename]) {
    let mut usage = usage(root);
    let mut changed = false;
    for rename in renames {
        let (counts, reported) = match rename.kind {
            Kind::Checkpoint => (&mut usage.models, &mut usage.reported_models),
            Kind::Lora => (&mut usage.loras, &mut usage.reported_loras),
        };
        for map in [counts, reported] {
            if let Some(count) = map.remove(&rename.old) {
                *map.entry(rename.new.clone()).or_default() += count;
                changed = true;
            }
        }
    }
    if changed {
        store(&file(root, "usage.json"), &usage);
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct Reach {
    /// 성공한 가장 큰 결과 (MP)
    pub done: Option<f64>,
    /// 메모리가 모자라 실패한 가장 작은 결과 (MP)
    pub failed: Option<f64>,
}

/// 업스케일 방식마다의 기록
pub type History = BTreeMap<String, Reach>;

pub fn history(root: &Path) -> History {
    load(&file(root, "memory.json"))
}

impl Reach {
    pub fn add(&mut self, megapixels: f64, ok: bool) {
        if ok {
            self.done = Some(self.done.map_or(megapixels, |v| v.max(megapixels)));
            // 그 크기가 됐으니 앞의 실패는 지난 일이다
            if self.failed.is_some_and(|v| v <= megapixels) {
                self.failed = None;
            }
        } else {
            self.failed = Some(self.failed.map_or(megapixels, |v| v.min(megapixels)));
            if self.done.is_some_and(|v| v >= megapixels) {
                self.done = None;
            }
        }
    }
}

pub fn record_size(root: &Path, method: &str, megapixels: f64, ok: bool) {
    let mut history = history(root);
    history
        .entry(method.to_owned())
        .or_default()
        .add(megapixels, ok);
    store(&file(root, "memory.json"), &history);
}

/// ComfyUI가 알려 준 그래픽·주 메모리 크기 (바이트). 모르면 0
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Capacity {
    pub vram: u64,
    pub ram: u64,
}

impl Capacity {
    pub fn read(stats: &serde_json::Value) -> Capacity {
        Capacity {
            vram: stats["devices"][0]["vram_total"].as_u64().unwrap_or(0),
            ram: stats["system"]["ram_total"].as_u64().unwrap_or(0),
        }
    }

    /// 기록이 없을 때의 경고 기준. VRAM 8GB·RAM 16GB를 1로 보고 둘 중 모자란 쪽을 따른다.
    fn limit(self) -> f64 {
        if self.vram == 0 || self.ram == 0 {
            return SAFE_MEGAPIXELS;
        }
        let scale = (self.vram as f64 / (8.0 * GIB)).min(self.ram as f64 / (16.0 * GIB));
        SAFE_MEGAPIXELS * scale.max(1.0)
    }
}

/// 실패한 적이 있는 크기 이상이면 경고하고, 성공한 크기 이하와 작은 결과는 경고하지 않는다.
pub fn memory_risk(megapixels: f64, capacity: Capacity, reach: Reach) -> bool {
    if reach.failed.is_some_and(|at| megapixels >= at - 0.05) {
        return true;
    }
    reach.done.is_none_or(|done| megapixels > done + 0.05) && megapixels > capacity.limit()
}

/// ComfyUI의 실패 사유가 메모리 부족인지
pub fn out_of_memory(reason: &str) -> bool {
    let reason = reason.to_lowercase();
    [
        "out of memory",
        "outofmemory",
        "allocation on device",
        "not enough memory",
    ]
    .iter()
    .any(|word| reason.contains(word))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warns_by_record_then_by_capacity() {
        let small = Capacity {
            vram: (8.0 * GIB) as u64,
            ram: (32.0 * GIB) as u64,
        };
        let big = Capacity {
            vram: (24.0 * GIB) as u64,
            ram: (64.0 * GIB) as u64,
        };
        let none = Reach::default();
        assert!(!memory_risk(4.0, small, none));
        assert!(memory_risk(6.2, small, none));
        assert!(!memory_risk(6.2, big, none));
        let mut reach = Reach::default();
        reach.add(6.6, true);
        assert!(!memory_risk(6.2, small, reach));
        reach.add(4.0, false);
        assert!(memory_risk(4.0, big, reach));
        assert!(!memory_risk(3.0, small, reach));
        assert_eq!(reach.done, None);
        assert!(
            out_of_memory("torch.OutOfMemoryError: CUDA out of memory")
                && !out_of_memory("missing node")
        );
    }

    #[test]
    fn counts_models_and_enabled_loras_only() {
        use crate::model::{Extra, Lora, SeedMode};
        let root = std::env::temp_dir().join(format!("atelier-stats-{}", std::process::id()));
        let lora = |name: &str, enabled| Lora {
            name: name.into(),
            enabled,
            strength_model: 1.0,
            strength_clip: None,
            trigger: String::new(),
        };
        let settings = Settings {
            profile: "p".into(),
            family: "f".into(),
            model: r"Krea2\m.safetensors".into(),
            loras: vec![lora("on.safetensors", true), lora("off.safetensors", false)],
            width: 8,
            height: 8,
            steps: 1,
            cfg: 1.0,
            sampler: "s".into(),
            scheduler: "s".into(),
            seed_mode: SeedMode::Random,
            seed: 0,
            batch_count: 1,
            extra: Extra::default(),
            upscale: None,
        };
        record_use(&root, &settings);
        record_use(&root, &settings);
        let counted = usage(&root);
        assert_eq!(counted.models.get(r"Krea2\m.safetensors"), Some(&2));
        assert_eq!(counted.loras.get("on.safetensors"), Some(&2));
        assert_eq!(counted.loras.get("off.safetensors"), None);
        record_size(&root, "seedvr2", 6.6, true);
        assert_eq!(history(&root)["seedvr2"].done, Some(6.6));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dates_follow_the_calendar() {
        // 정오(UTC)는 어느 시간대에서도 거의 같은 날이다
        assert_eq!(crate::util::local_date(43_200 - 3_600), "1970-01-01");
        assert_eq!(crate::util::local_date(951_825_600 - 3_600), "2000-02-29");
        assert_eq!(crate::util::local_date(1_798_718_400 - 3_600), "2026-12-31");
    }

    #[test]
    fn shared_counts_add_only_what_was_not_reported() {
        let mut usage = Usage::default();
        usage.loras.insert("a".into(), 5);
        usage.reported_loras.insert("a".into(), 3);
        // LM은 알린 3번과 ComfyUI에서 쓴 4번을 셌다
        assert_eq!(usage.shown(Kind::Lora, "a", Some(7)), 9);
        assert_eq!(usage.shown(Kind::Lora, "a", None), 5);
        assert_eq!(usage.shown(Kind::Lora, "b", Some(2)), 2);
    }
}
