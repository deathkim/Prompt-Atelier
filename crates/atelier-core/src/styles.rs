//! 화풍 프리셋 (`formats\style.v1.schema.json`). 주제와 배경은 담지 않는다.
//!
//! 기본 프리셋은 `styles\builtin\presets.json`에 있고 이 파일은 고치지 않는다.
//! 기본 프리셋을 고치면 `styles\builtin-번호.json`에 고친 내용을 따로 두며,
//! 그 파일을 휴지통으로 보내면 원래 값으로 돌아간다. 직접 만든 프리셋은 `styles\{id}.json`이다.

use crate::model::{BlockOrigin, Blocks};
use crate::util::{atomic_write, new_id, now_iso};
use crate::{Context, Result, fail, msg};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FORMAT: &str = "prompt-atelier/style";
const OLD_FORMAT: &str = "prompt-extractor/style";
const PACK_FORMAT: &str = "prompt-atelier/style-pack";
/// 프리셋에 담는 블록. 순서대로 화면에 보인다. 구도는 고정하면 불편해 담지 않는다.
/// 예전 프리셋 파일에 구도가 있어도 읽기만 하고, 불러올 때 쓰지 않으며, 다시 저장하면 사라진다.
pub const BLOCKS: [&str; 2] = ["style", "lighting"];
/// 직접 만든 프리셋의 처음 분류
pub const MINE: &str = "mine";
pub const CATEGORIES: [&str; 6] = ["photo", "anime", "illust", "art", "3d", MINE];
const NAME_LIMIT: usize = 120;
const BUILTIN_PREFIX: &str = "builtin-";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleText {
    pub text: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Style {
    pub format: String,
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub tags: Vec<String>,
    pub created_at: String,
    pub updated_at: String,
    pub source_prompt_id: Option<String>,
    #[serde(default)]
    pub category: String,
    pub blocks: BTreeMap<String, StyleText>,
}

impl Style {
    /// 아직 저장하지 않은 새 프리셋
    pub fn new(name: &str, category: &str, blocks: BTreeMap<String, StyleText>) -> Result<Style> {
        let now = now_iso();
        Ok(Style {
            format: FORMAT.into(),
            schema_version: 1,
            id: new_id()?,
            name: name.trim().to_owned(),
            tags: Vec::new(),
            created_at: now.clone(),
            updated_at: now,
            source_prompt_id: None,
            category: category.to_owned(),
            blocks,
        })
    }

    pub fn from_blocks(name: &str, source: &str, blocks: &Blocks) -> Result<Style> {
        if name.trim().is_empty() {
            return fail("error.style.name");
        }
        if blocks.style.text().trim().is_empty() {
            return fail("error.style.empty");
        }
        let mut chosen = BTreeMap::new();
        for key in ["style", "lighting"] {
            let text = blocks
                .get(key)
                .expect("정해진 블록")
                .text()
                .trim()
                .to_owned();
            if !text.is_empty() {
                chosen.insert(
                    key.to_owned(),
                    StyleText {
                        text,
                        enabled: true,
                    },
                );
            }
        }
        Ok(Style {
            source_prompt_id: Some(source.to_owned()),
            ..Style::new(name, MINE, chosen)?
        })
    }

    /// 모르는 분류는 '직접 만든 것'으로 본다
    pub fn category(&self) -> &str {
        CATEGORIES
            .iter()
            .find(|c| **c == self.category)
            .copied()
            .unwrap_or(MINE)
    }

    fn check(&self) -> Result<()> {
        if self.name.trim().is_empty() || self.name.chars().count() > NAME_LIMIT {
            return fail("error.style.name");
        }
        if self
            .blocks
            .get("style")
            .is_none_or(|b| b.text.trim().is_empty())
        {
            return fail("error.style.empty");
        }
        if !valid_id(&self.id) {
            return fail("error.style.id");
        }
        Ok(())
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        self.check()?;
        let mut data = serde_json::to_vec_pretty(self).context("error.style.write")?;
        data.push(b'\n');
        atomic_write(&file_of(root, &self.id), &data)
    }

    /// 프리셋에 있는 블록만 바꾼다. 주제와 배경은 건드리지 않는다.
    pub fn apply(&self, blocks: &mut Blocks) {
        for (key, value) in &self.blocks {
            if !BLOCKS.contains(&key.as_str()) {
                continue;
            }
            if let Some(block) = blocks.get_mut(key) {
                block.edited = Some(value.text.clone());
                block.enabled = value.enabled;
                block.origin = BlockOrigin::Manual;
            }
        }
    }

    /// 사용자가 고칠 수 있는 내용이 같은지
    fn same_content(&self, other: &Style) -> bool {
        self.name == other.name
            && self.category() == other.category()
            && self.blocks == other.blocks
    }
}

/// 목록의 한 항목
#[derive(Debug, Clone)]
pub struct Entry {
    pub style: Style,
    pub builtin: bool,
    /// 기본 프리셋을 사용자가 고쳤다
    pub modified: bool,
    /// 예시 그림 (기본 프리셋)
    pub picture: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Pack {
    format: String,
    schema_version: u32,
    presets: Vec<Preset>,
}

#[derive(Deserialize)]
struct Preset {
    key: String,
    category: String,
    name: String,
    style: String,
    /// 조명/색감. 없는 프리셋도 있다
    #[serde(default)]
    lighting: String,
}

fn is_builtin_id(id: &str) -> bool {
    id.strip_prefix(BUILTIN_PREFIX)
        .is_some_and(|key| key.len() == 3 && key.bytes().all(|b| b.is_ascii_digit()))
}

/// 파일 이름이 되므로 정해진 모양만 받는다
fn valid_id(id: &str) -> bool {
    crate::util::is_work_id(id) || is_builtin_id(id)
}

fn file_of(root: &Path, id: &str) -> PathBuf {
    crate::paths::styles(root).join(format!("{id}.json"))
}

fn read(path: &Path) -> Option<Style> {
    let style: Style = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    ((style.format == FORMAT || style.format == OLD_FORMAT) && style.schema_version == 1)
        .then_some(style)
}

fn folder(root: &Path) -> PathBuf {
    crate::paths::resources(root).join("styles").join("builtin")
}

/// 배포한 그대로의 기본 프리셋. 파일이 없거나 읽을 수 없으면 비어 있다
fn originals(root: &Path) -> Vec<Style> {
    let pack = std::fs::read(folder(root).join("presets.json"))
        .ok()
        .and_then(|data| serde_json::from_slice::<Pack>(&data).ok())
        .filter(|pack| pack.format == PACK_FORMAT && pack.schema_version == 1);
    pack.into_iter()
        .flat_map(|pack| pack.presets)
        .filter_map(|preset| {
            let id = format!("{BUILTIN_PREFIX}{}", preset.key);
            is_builtin_id(&id).then(|| Style {
                format: FORMAT.into(),
                schema_version: 1,
                id,
                name: preset.name,
                tags: Vec::new(),
                created_at: String::new(),
                updated_at: String::new(),
                source_prompt_id: None,
                category: preset.category,
                blocks: std::iter::once((
                    "style".to_owned(),
                    StyleText {
                        text: preset.style,
                        enabled: true,
                    },
                ))
                .chain((!preset.lighting.trim().is_empty()).then(|| {
                    (
                        "lighting".to_owned(),
                        StyleText {
                            text: preset.lighting,
                            enabled: true,
                        },
                    )
                }))
                .collect(),
            })
        })
        .collect()
}

/// 지금 언어로 쓴 기본 프리셋의 이름. 번역이 없으면 묶음 파일의 이름이다
fn shown_name(original: &Style) -> String {
    let key = format!(
        "style.preset.{}",
        original.id.trim_start_matches(BUILTIN_PREFIX)
    );
    if crate::i18n::has(&key) {
        crate::i18n::text(&key, &[])
    } else {
        original.name.clone()
    }
}

/// 기본 프리셋(고친 것은 고친 내용)과 직접 만든 프리셋. 분류 순서, 그 안에서는 기본(번호순) 다음에 내 것(이름순)
pub fn library(root: &Path) -> Vec<Entry> {
    let mut entries: Vec<Entry> = originals(root)
        .into_iter()
        .map(|original| {
            let key = original.id.trim_start_matches(BUILTIN_PREFIX).to_owned();
            let picture = Some(folder(root).join("previews").join(format!("{key}.webp")))
                .filter(|p| p.is_file());
            let changed =
                read(&file_of(root, &original.id)).filter(|style| style.id == original.id);
            let modified = changed.is_some();
            let shown = shown_name(&original);
            let mut style = changed.unwrap_or_else(|| original.clone());
            // 사용자가 지은 이름은 번역하지 않는다
            if style.name == original.name {
                style.name = shown;
            }
            Entry {
                style,
                builtin: true,
                modified,
                picture,
            }
        })
        .collect();
    let mut own: Vec<Style> = std::fs::read_dir(crate::paths::styles(root))
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().extension().is_some_and(|e| e == "json"))
        .filter_map(|entry| read(&entry.path()))
        .filter(|style| !is_builtin_id(&style.id))
        .collect();
    own.sort_by(|a, b| a.name.cmp(&b.name));
    entries.extend(own.into_iter().map(|style| Entry {
        style,
        builtin: false,
        modified: false,
        picture: None,
    }));
    let order = |entry: &Entry| {
        CATEGORIES
            .iter()
            .position(|c| *c == entry.style.category())
            .unwrap_or(usize::MAX)
    };
    entries.sort_by_key(order);
    entries
}

/// 화면에서 고친 프리셋을 저장한다. 기본 프리셋이 원래 값과 같아지면 따로 둔 파일을 치운다.
pub fn store(root: &Path, style: &Style) -> Result<()> {
    let mut style = style.clone();
    style.name = style.name.trim().to_owned();
    for block in style.blocks.values_mut() {
        block.text = block.text.trim().to_owned();
    }
    // 빈 칸은 담지 않는다. 스타일/매체는 비울 수 없어 검사에서 알린다
    style.blocks.retain(|key, block| {
        BLOCKS.contains(&key.as_str()) && (key == "style" || !block.text.is_empty())
    });
    style.check()?;
    if is_builtin_id(&style.id) {
        let Some(original) = originals(root).into_iter().find(|o| o.id == style.id) else {
            return fail("error.style.id");
        };
        // 번역한 이름은 저장하지 않는다. 저장하면 언어를 바꿔도 남는다
        if style.name == shown_name(&original) {
            style.name = original.name.clone();
        }
        if style.same_content(&original) {
            return restore(root, &style.id);
        }
    }
    let now = now_iso();
    if style.created_at.is_empty() {
        style.created_at = now.clone();
    }
    style.updated_at = now;
    style.format = FORMAT.into();
    style.save(root)
}

fn recycle(path: &Path) -> Result<()> {
    if !path.is_file() {
        return Ok(());
    }
    trash::delete(path).context(msg!("error.style.trash", path = path.display()))
}

/// 고친 기본 프리셋을 원래 값으로. 고친 내용의 파일은 휴지통으로 간다
pub fn restore(root: &Path, id: &str) -> Result<()> {
    if !is_builtin_id(id) {
        return fail("error.style.id");
    }
    recycle(&file_of(root, id))
}

/// 직접 만든 프리셋을 휴지통으로 보낸다. 기본 프리셋은 지우지 않는다
pub fn delete(root: &Path, id: &str) -> Result<()> {
    if !crate::util::is_work_id(id) {
        return fail("error.style.id");
    }
    recycle(&file_of(root, id))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            let tail = u32::from_le_bytes(crate::util::random_bytes::<4>().unwrap());
            let root = std::env::temp_dir().join(format!("prompt-atelier-test-styles-{tail:08x}"));
            std::fs::create_dir_all(folder(&root).join("previews")).unwrap();
            let pack = r#"{"format":"prompt-atelier/style-pack","schema_version":1,"presets":[
                {"key":"201","category":"anime","name":"B","style":"anime text"},
                {"key":"101","category":"photo","name":"A","style":"photo text"}]}"#;
            std::fs::write(folder(&root).join("presets.json"), pack).unwrap();
            std::fs::write(folder(&root).join("previews").join("101.webp"), b"x").unwrap();
            Folder(root)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            // 이 시험이 만든 임시 폴더만 정리한다
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn names(root: &Path) -> Vec<(String, bool, bool)> {
        library(root)
            .into_iter()
            .map(|e| (e.style.name, e.builtin, e.modified))
            .collect()
    }

    #[test]
    fn an_edited_builtin_is_kept_apart_and_can_be_restored() {
        let root = Folder::new();
        let pack = std::fs::read(folder(&root.0).join("presets.json")).unwrap();
        let entries = library(&root.0);
        assert_eq!(
            names(&root.0),
            vec![("A".into(), true, false), ("B".into(), true, false)],
            "분류 순서"
        );
        assert!(entries[0].picture.is_some() && entries[1].picture.is_none());

        let mut edited = entries[0].style.clone();
        edited.name = " 내 사진 ".into();
        edited.blocks.insert(
            "lighting".into(),
            StyleText {
                text: "  ".into(),
                enabled: true,
            },
        );
        store(&root.0, &edited).unwrap();
        let after = library(&root.0);
        assert_eq!(
            (after[0].style.name.as_str(), after[0].modified),
            ("내 사진", true)
        );
        assert!(
            !after[0].style.blocks.contains_key("lighting"),
            "빈 칸은 담지 않는다"
        );
        assert!(!after[0].style.created_at.is_empty());
        assert_eq!(
            std::fs::read(folder(&root.0).join("presets.json")).unwrap(),
            pack,
            "기본 파일은 그대로"
        );

        // 원래 값으로 고쳐 저장하면 따로 둔 파일이 없어진다
        let mut back = after[0].style.clone();
        back.name = "A".into();
        store(&root.0, &back).unwrap();
        assert_eq!(names(&root.0)[0], ("A".into(), true, false));

        store(&root.0, &edited).unwrap();
        restore(&root.0, &edited.id).unwrap();
        assert_eq!(names(&root.0)[0], ("A".into(), true, false));
    }

    #[test]
    fn only_own_presets_can_be_deleted() {
        let root = Folder::new();
        let blocks = BTreeMap::from([(
            "style".to_owned(),
            StyleText {
                text: "ink".into(),
                enabled: true,
            },
        )]);
        let own = Style::new("가", MINE, blocks.clone()).unwrap();
        store(&root.0, &own).unwrap();
        let art = Style::new("나", "photo", blocks).unwrap();
        store(&root.0, &art).unwrap();
        let listed: Vec<String> = library(&root.0).into_iter().map(|e| e.style.name).collect();
        assert_eq!(listed, ["A", "나", "B", "가"]);
        assert!(delete(&root.0, "builtin-101").is_err());
        assert!(restore(&root.0, &own.id).is_err());
        delete(&root.0, &own.id).unwrap();
        assert_eq!(library(&root.0).len(), 3);
    }

    #[test]
    fn saving_checks_the_name_text_and_file_name() {
        let root = Folder::new();
        let mut style = library(&root.0)[0].style.clone();
        style.name = "  ".into();
        assert!(store(&root.0, &style).unwrap_err().is("error.style.name"));
        style.name = "x".into();
        style.blocks.get_mut("style").unwrap().text = " ".into();
        assert!(store(&root.0, &style).unwrap_err().is("error.style.empty"));
        style.blocks.get_mut("style").unwrap().text = "y".into();
        style.id = r"..\x".into();
        assert!(store(&root.0, &style).unwrap_err().is("error.style.id"));
        style.id = "builtin-999".into();
        assert!(
            store(&root.0, &style).unwrap_err().is("error.style.id"),
            "없는 기본 번호"
        );
    }

    /// 프로그램에 넣어 배포하는 기본 프리셋
    #[test]
    fn the_shipped_presets_are_complete() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap();
        let shipped = originals(root);
        assert_eq!(shipped.len(), 50);
        for style in &shipped {
            style.check().unwrap();
            assert!(
                CATEGORIES.contains(&style.category.as_str()) && style.category != MINE,
                "{}",
                style.id
            );
            let key = style.id.trim_start_matches(BUILTIN_PREFIX);
            assert!(
                folder(root)
                    .join("previews")
                    .join(format!("{key}.webp"))
                    .is_file(),
                "{key}"
            );
        }
    }
}
