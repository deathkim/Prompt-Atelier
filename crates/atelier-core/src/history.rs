//! 버전은 번호 순서의 한 줄 목록이다. 무엇에서 무엇을 바꿔 만들었는지는 만들 때 기록한다.
//!
//! 기록은 연결이 아니라 글이라서, 바탕 버전을 지워도 바뀌지 않는다. 완성한 문장이 아니라
//! 바뀐 항목의 코드와 값을 저장해 언어를 바꿔도 읽을 수 있다. 첫 결과가 생기기 전에는
//! 바탕 내용을 함께 보관해, 다시 고치면 요약을 새로 계산한다.

use crate::i18n;
use crate::model::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// 버전의 `extra`에 두는 칸
const NOTE: &str = "history";
const BASE: &str = "history_base";
/// 작품의 `extra`에 두는, 마지막으로 쓴 버전 번호
const LAST: &str = "last_version_number";
/// 요약에 이름을 적는 항목 수. 나머지는 개수만
const SHOWN: usize = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub code: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
}

fn change(code: &str, name: &str, from: impl ToString, to: impl ToString) -> Change {
    Change {
        code: code.into(),
        name: name.into(),
        from: from.to_string(),
        to: to.to_string(),
    }
}

fn plain(code: &str) -> Change {
    change(code, "", "", "")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Note {
    /// 바탕이 된 버전의 번호
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<u64>,
    #[serde(default)]
    pub changes: Vec<Change>,
    /// 다른 작품에서 복제한 첫 버전
    #[serde(default)]
    pub copied: bool,
}

/// 그림에 영향을 주는 내용
#[derive(Serialize, Deserialize)]
struct Content {
    blocks: Blocks,
    render_order: Vec<String>,
    positive_override: Option<String>,
    negative: String,
    settings: Option<Settings>,
}

impl Content {
    fn of(version: &Version) -> Content {
        Content {
            blocks: version.blocks.clone(),
            render_order: version.render_order.clone(),
            positive_override: version.positive_override.clone(),
            negative: version.negative.clone(),
            settings: version.settings.clone(),
        }
    }

    fn into_version(self) -> Version {
        let mut version = crate::store::blank_version("v0", None, VersionOrigin::Edit, "");
        version.blocks = self.blocks;
        version.render_order = self.render_order;
        version.positive_override = self.positive_override;
        version.negative = self.negative;
        version.settings = self.settings;
        version
    }
}

pub fn number_of(id: &str) -> Option<u64> {
    id.strip_prefix('v').and_then(|n| n.parse().ok())
}

/// `r3` → 3. 화면에는 「이미지 3」으로 보인다.
pub fn result_number(id: &str) -> &str {
    id.strip_prefix('r').unwrap_or(id)
}

/// 새 버전 번호. 지운 번호는 다시 쓰지 않는다.
pub fn take_version_number(work: &mut Work) -> u64 {
    let next = last_version_number(work) + 1;
    work.extra.insert(LAST.into(), next.into());
    next
}

pub fn last_version_number(work: &Work) -> u64 {
    let used = work
        .versions
        .iter()
        .filter_map(|v| number_of(&v.id))
        .max()
        .unwrap_or(0);
    used.max(work.extra.get(LAST).and_then(Value::as_u64).unwrap_or(0))
}

fn short_name(path: &str) -> String {
    path.rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .trim_end_matches(".safetensors")
        .to_owned()
}

fn block_text(version: &Version, name: &str) -> String {
    version
        .blocks
        .get(name)
        .filter(|b| b.enabled)
        .map(|b| b.text().trim().to_owned())
        .unwrap_or_default()
}

/// 바뀐 항목. 글의 뜻은 해석하지 않고 어느 항목이 바뀌었는지만 알려 준다.
pub fn diff(old: &Version, new: &Version) -> Vec<Change> {
    let mut changes = Vec::new();
    if old.positive_override.is_none() && new.positive_override.is_none() {
        for name in &new.render_order {
            if block_text(old, name) != block_text(new, name) {
                changes.push(change("block", name, "", ""));
            }
        }
    } else if old.render().trim() != new.render().trim() {
        changes.push(plain("prompt"));
    } else if old.positive_override.is_some() != new.positive_override.is_some() {
        // 전체 편집과 블록 편집을 바꿨지만 보내는 글은 같다
        changes.push(plain("mode"));
    }
    if old.negative.trim() != new.negative.trim() {
        changes.push(plain("negative"));
    }
    let (Some(a), Some(b)) = (&old.settings, &new.settings) else {
        if old.settings != new.settings {
            changes.push(plain("settings"));
        }
        return changes;
    };
    if a.profile != b.profile {
        changes.push(plain("preset"));
    }
    if a.model != b.model {
        changes.push(change("model", &short_name(&b.model), "", ""));
    }
    for lora in b.loras.iter().filter(|l| l.enabled) {
        match a.loras.iter().find(|x| x.enabled && x.name == lora.name) {
            None => changes.push(change("lora_added", &short_name(&lora.name), "", "")),
            Some(before) => {
                if before.strength_model != lora.strength_model {
                    changes.push(change(
                        "lora_strength",
                        &short_name(&lora.name),
                        before.strength_model,
                        lora.strength_model,
                    ));
                }
                if before.trigger.trim() != lora.trigger.trim() {
                    changes.push(change("lora_trigger", &short_name(&lora.name), "", ""));
                }
            }
        }
    }
    for lora in a.loras.iter().filter(|l| l.enabled) {
        if !b.loras.iter().any(|x| x.enabled && x.name == lora.name) {
            changes.push(change("lora_removed", &short_name(&lora.name), "", ""));
        }
    }
    if (a.width, a.height) != (b.width, b.height) {
        changes.push(change(
            "size",
            "",
            format!("{}×{}", a.width, a.height),
            format!("{}×{}", b.width, b.height),
        ));
    }
    if a.steps != b.steps {
        changes.push(change("steps", "", a.steps, b.steps));
    }
    if a.cfg != b.cfg {
        changes.push(change("cfg", "", a.cfg, b.cfg));
    }
    if a.sampler != b.sampler || a.scheduler != b.scheduler {
        changes.push(plain("sampler"));
    }
    if a.seed_mode != b.seed_mode || (b.seed_mode != SeedMode::Random && a.seed != b.seed) {
        changes.push(plain("seed"));
    }
    if a.upscale != b.upscale {
        match &b.upscale {
            Some(next) => changes.push(change("upscale_on", &next.method, "", next.factor)),
            None => changes.push(plain("upscale_off")),
        }
    }
    if a.batch_count != b.batch_count {
        changes.push(change("batch", "", a.batch_count, b.batch_count));
    }
    changes
}

pub fn note(version: &Version) -> Note {
    version
        .extra
        .get(NOTE)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

fn set_note(version: &mut Version, note: &Note) {
    version.extra.insert(NOTE.into(), json!(note));
}

/// 새 버전에 무엇에서 만들었는지 적는다.
pub fn record(version: &mut Version, base: &Version) {
    set_note(
        version,
        &Note {
            from: number_of(&base.id),
            changes: diff(base, version),
            copied: false,
        },
    );
    version.extra.insert(BASE.into(), json!(Content::of(base)));
}

pub fn record_copy(version: &mut Version) {
    version.extra.remove(BASE);
    set_note(
        version,
        &Note {
            copied: true,
            ..Note::default()
        },
    );
}

/// 결과가 생기기 전에 같은 버전을 다시 고쳤을 때 요약을 새로 계산한다.
pub fn refresh(version: &mut Version) {
    let base = version
        .extra
        .get(BASE)
        .and_then(|v| serde_json::from_value::<Content>(v.clone()).ok());
    if let Some(base) = base {
        let mut updated = note(version);
        updated.changes = diff(&base.into_version(), version);
        set_note(version, &updated);
    }
}

/// 첫 결과가 생기면 요약을 고정하고 보관한 바탕 내용을 버린다.
pub fn freeze(version: &mut Version) {
    version.extra.remove(BASE);
}

/// 트리 구조였던 작품을 한 줄 목록으로 바꾼다. 번호와 내용은 그대로이고, 연결로 알던 것을 기록으로 옮긴다.
pub fn flatten(work: &mut Work) -> bool {
    if work.versions.iter().all(|v| v.parent_id.is_none()) {
        return false;
    }
    let originals = work.versions.clone();
    for version in &mut work.versions {
        let Some(parent) = version.parent_id.take() else {
            continue;
        };
        if let Some(base) = originals.iter().find(|v| v.id == parent) {
            record(version, base);
            if !version.results.is_empty() {
                freeze(version);
            }
        }
    }
    let last = last_version_number(work);
    work.extra.insert(LAST.into(), last.into());
    true
}

fn change_text(change: &Change) -> String {
    let block = match change.code.as_str() {
        "block" => i18n::text(&format!("block.{}", change.name), &[]),
        "upscale_on" => i18n::text(&format!("upscale.name.{}", change.name), &[]),
        _ => change.name.clone(),
    };
    i18n::text(
        &format!("change.{}", change.code),
        &[
            ("name", block),
            ("from", change.from.clone()),
            ("to", change.to.clone()),
        ],
    )
}

/// 목록에 보일 설명. 직접 쓴 제목이 있으면 제목, 없으면 자동 요약.
pub fn describe(version: &Version) -> String {
    if !version.title.trim().is_empty() {
        return version.title.trim().to_owned();
    }
    automatic(version)
}

/// 마우스를 올렸을 때 보이는 전체 내용. 바뀐 것을 줄이지 않고 한 줄에 하나씩 적는다.
pub fn detailed(version: &Version) -> String {
    let note = note(version);
    let all = match note.from {
        Some(from) if !note.copied && !note.changes.is_empty() => {
            let mut lines = vec![crate::t!("history.from_same", from = from)];
            lines.extend(note.changes.iter().map(|c| format!("· {}", change_text(c))));
            lines.join("\n")
        }
        _ => automatic(version),
    };
    match version.title.trim() {
        "" => all,
        title => format!("{title}\n{all}"),
    }
}

pub fn automatic(version: &Version) -> String {
    let note = note(version);
    if note.copied {
        return crate::t!("history.copied");
    }
    let Some(from) = note.from else {
        return match version.origin {
            VersionOrigin::ImageAnalysis => crate::t!("history.analysis"),
            _ => crate::t!("history.written"),
        };
    };
    let mut parts: Vec<String> = note.changes.iter().take(SHOWN).map(change_text).collect();
    if note.changes.len() > SHOWN {
        parts.push(crate::t!(
            "history.more",
            count = note.changes.len() - SHOWN
        ));
    }
    if parts.is_empty() {
        crate::t!("history.from_same", from = from)
    } else {
        crate::t!("history.from", from = from, changes = parts.join(" · "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::blank_version;

    fn version(id: &str) -> Version {
        let mut v = blank_version(id, None, VersionOrigin::Manual, "now");
        v.blocks.subject.auto = "a cat".into();
        v.settings = Some(Settings {
            profile: "p".into(),
            family: "F".into(),
            model: r"F\m.safetensors".into(),
            loras: Vec::new(),
            width: 1024,
            height: 1024,
            steps: 8,
            cfg: 1.0,
            sampler: "euler".into(),
            scheduler: "simple".into(),
            seed_mode: SeedMode::Random,
            seed: 0,
            batch_count: 1,
            extra: Default::default(),
            upscale: None,
        });
        v
    }

    #[test]
    fn names_what_changed_and_summarises_the_rest() {
        let base = version("v1");
        let mut next = version("v2");
        next.blocks.lighting.edited = Some("soft".into());
        let settings = next.settings.as_mut().unwrap();
        settings.cfg = 1.5;
        settings.loras.push(Lora {
            name: r"F\Afterlight_v1.safetensors".into(),
            enabled: true,
            strength_model: 1.0,
            strength_clip: None,
            trigger: String::new(),
        });
        // 무작위 시드는 값이 달라도 바뀐 것이 아니다
        settings.seed = 99;
        let codes: Vec<String> = diff(&base, &next).into_iter().map(|c| c.code).collect();
        assert_eq!(codes, ["block", "lora_added", "cfg"]);
        record(&mut next, &base);
        let text = automatic(&next);
        assert!(
            text.starts_with("1번 테이크에서")
                && text.contains("조명·색감")
                && text.contains("Afterlight_v1"),
            "{text}"
        );
        assert!(text.contains("외 1건"), "{text}");
        let full = detailed(&next);
        assert!(
            !full.contains("외 1건") && full.lines().count() == 4,
            "{full}"
        );
        next.title = "밤 분위기".into();
        assert!(detailed(&next).starts_with("밤 분위기\n1번 테이크에서"));
        assert_eq!(describe(&next), "밤 분위기");
    }

    #[test]
    fn switching_the_editing_mode_alone_is_named() {
        let mut whole = version("v1");
        whole.positive_override = Some("A cat.".into());
        let blocks = version("v2");
        assert_eq!(
            diff(&whole, &blocks)
                .into_iter()
                .map(|c| c.code)
                .collect::<Vec<_>>(),
            ["mode"]
        );
    }

    #[test]
    fn summary_follows_edits_until_frozen_even_without_the_base_version() {
        let base = version("v1");
        let mut next = version("v2");
        next.negative = "blur".into();
        record(&mut next, &base);
        drop(base);
        next.negative.clear();
        next.blocks.subject.edited = Some("a dog".into());
        refresh(&mut next);
        assert_eq!(
            note(&next).changes,
            vec![change("block", "subject", "", "")]
        );
        freeze(&mut next);
        next.negative = "grain".into();
        refresh(&mut next);
        assert_eq!(note(&next).changes.len(), 1, "결과가 생긴 뒤에는 고정");
    }
}
