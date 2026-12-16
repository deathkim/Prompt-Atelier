//! 모델·LoRA 정보를 모아 둔 것. 생성 설정, 선택 목록, 모델 관리 탭이 함께 쓴다.

use atelier_core::config::{LoraNote, NameStyle};
use atelier_core::model_info::{Kind, ModelFile};
use atelier_core::t;
use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// CivitAI의 등급에서 이 값부터가 성인용이다 (1 PG, 2 PG-13, 4 R, 8 X, 16 XXX)
pub const ADULT_LEVEL: u32 = 4;

#[derive(Default)]
pub struct Library {
    pub files: Vec<ModelFile>,
    /// 한 번이라도 읽었다
    pub loaded: bool,
    /// (ComfyUI 목록 이름) → 순번. 같은 이름이 여러 폴더에 있을 수 있다
    names: HashMap<String, Vec<usize>>,
}

/// 선택 목록의 한 줄
pub struct Choice {
    /// ComfyUI에 보내고 작품에 저장하는 값. 표시 방식과 상관없이 바뀌지 않는다
    pub value: String,
    pub label: String,
    /// 세 가지 이름을 모두 담은 소문자 글
    pub search: String,
}

fn stem(name: &str) -> &str {
    let file = name.rsplit(['\\', '/']).next().unwrap_or(name);
    file.rfind('.').map_or(file, |at| &file[..at])
}

/// 고른 방식의 이름. 그 이름이 없으면 사용자 이름 → 메타데이터 이름 → 파일명 순으로 대신한다.
pub fn display(file: Option<&ModelFile>, name: &str, style: NameStyle) -> String {
    if style == NameStyle::Path {
        return name.to_owned();
    }
    let info = file.map(|f| &f.info);
    let custom = info
        .map(|i| i.custom_name.as_str())
        .filter(|n| style == NameStyle::Custom && !n.is_empty());
    let made = info
        .map(|i| i.model_name.as_str())
        .filter(|n| !n.is_empty());
    custom.or(made).unwrap_or_else(|| stem(name)).to_owned()
}

/// 좁은 자리의 이름. '경로/파일명'일 때는 파일명만 보인다
pub fn short(file: Option<&ModelFile>, name: &str, style: NameStyle) -> String {
    match style {
        NameStyle::Path => stem(name).to_owned(),
        _ => display(file, name, style),
    }
}

/// 목록에서 같은 이름이 둘 이상이면 파일명을 덧붙여 구별한다. `items`는 (보일 이름, 목록 이름)
pub fn tell_apart<'a>(items: impl Iterator<Item = (String, &'a str)>) -> Vec<String> {
    let items: Vec<(String, &str)> = items.collect();
    let mut count: HashMap<&str, usize> = HashMap::new();
    for (label, _) in &items {
        *count.entry(label).or_default() += 1;
    }
    items
        .iter()
        .map(|(label, name)| {
            if count[label.as_str()] > 1 {
                format!("{label} ({})", stem(name))
            } else {
                label.clone()
            }
        })
        .collect()
}

/// 파일 이름 말고 사람이 기억하는 이름(CivitAI 모델 이름, 사용자가 붙인 이름). 갤러리 검색이 본다
pub fn alias_text(file: &ModelFile) -> String {
    format!("{}\n{}", file.info.model_name, file.info.custom_name)
}

pub fn search_text(file: Option<&ModelFile>, name: &str) -> String {
    let mut text = name.to_owned();
    if let Some(file) = file {
        for other in [&file.info.model_name, &file.info.custom_name] {
            text.push('\n');
            text.push_str(other);
        }
        // 태그도 이름처럼 찾는다
        for tag in &file.info.tags {
            text.push('\n');
            text.push_str(tag);
        }
    }
    text.to_lowercase()
}

/// LoRA를 추가할 때 넣는 값. 예전에 옵션의 'LoRA 메모'에 적은 값이 있으면 그것을 먼저 쓴다.
#[derive(Debug, Clone, PartialEq)]
pub struct Defaults {
    pub trigger: String,
    pub strength: Option<f64>,
    pub memo: String,
}

/// 체크포인트를 새로 골랐을 때 정보 파일의 권장 CFG·스텝·샘플러를 설정에 넣는다. 적지 않은 항목은 그대로 둔다.
/// CLIP skip만은 적지 않았으면 기본값으로 되돌린다(앞 모델의 값이 남지 않게)
pub fn apply_recommended(
    settings: &mut atelier_core::model::Settings,
    info: &atelier_core::model_info::Info,
) {
    if let Some(cfg) = info.cfg {
        settings.cfg = cfg;
    }
    if let Some(steps) = info.steps {
        settings.steps = steps.round().max(1.0) as u32;
    }
    if !info.sampler.is_empty() {
        settings.sampler.clone_from(&info.sampler);
    }
    if !info.scheduler.is_empty() {
        settings.scheduler.clone_from(&info.scheduler);
    }
    match info.clip_skip {
        Some(skip) => drop(
            settings
                .extra
                .insert("clip_skip".into(), (skip.round() as i64).into()),
        ),
        None => drop(settings.extra.remove("clip_skip")),
    }
}

/// 트리거 묶음들을 한 줄로 잇는다. 묶음 끝에 이미 쉼표가 있어도 두 번 넣지 않는다
pub fn joined(words: &[String]) -> String {
    words
        .iter()
        .map(|w| w.trim().trim_end_matches(',').trim_end())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn defaults(file: Option<&ModelFile>, old: Option<&LoraNote>) -> Defaults {
    let info = file.map(|f| &f.info);
    let own_trigger = old.map(|n| n.trigger.trim()).filter(|t| !t.is_empty());
    let memo = info.map_or("", |i| i.notes.as_str());
    let old_memo = old.map_or("", |n| n.memo.trim());
    Defaults {
        trigger: own_trigger.map_or_else(
            || info.map_or_else(String::new, |i| joined(&i.trigger_words)),
            str::to_owned,
        ),
        strength: old
            .and_then(|n| n.strength)
            .or_else(|| info.and_then(|i| i.strength)),
        memo: match (
            memo.trim().is_empty(),
            old_memo.is_empty() || memo.contains(old_memo),
        ) {
            (_, true) => memo.to_owned(),
            (true, false) => old_memo.to_owned(),
            (false, false) => format!("{memo}\n{old_memo}"),
        },
    }
}

impl Library {
    pub fn replace_all(&mut self, files: Vec<ModelFile>) {
        self.files = files;
        self.loaded = true;
        self.names.clear();
        for (index, file) in self.files.iter().enumerate() {
            self.names.entry(file.name.clone()).or_default().push(index);
        }
    }

    pub fn find(&self, folders: &[&str], name: &str) -> Option<&ModelFile> {
        let found = self.names.get(name)?;
        folders.iter().find_map(|folder| {
            found
                .iter()
                .map(|i| &self.files[*i])
                .find(|f| f.root_folder == *folder)
        })
    }

    /// 이 폴더들에 있는 모델 이름. ComfyUI가 꺼져 있어도 폴더에서 바로 읽은 목록이다
    pub fn names_in(&self, folders: &[&str]) -> Vec<String> {
        self.files
            .iter()
            .filter(|f| folders.contains(&f.root_folder) && !f.info.broken)
            .map(|f| f.name.clone())
            .collect()
    }

    /// 작품에 저장된 모델 이름의 다른 이름들. 모델 정보가 없으면 빈 글
    pub fn alias_text(&self, name: &str, lora: bool) -> String {
        let kind = if lora { Kind::Lora } else { Kind::Checkpoint };
        self.find(kind.folders(), name)
            .map(alias_text)
            .unwrap_or_default()
    }

    pub fn lora(&self, name: &str) -> Option<&ModelFile> {
        self.find(Kind::Lora.folders(), name)
    }

    /// 카드에서 고친 트리거를 정보에 바로 넣어 두고, 저장할 파일의 경로를 돌려준다.
    /// 파일을 다시 읽기 전에도 카드가 같은 알약을 보이게 한다
    pub fn set_trigger_words(&mut self, name: &str, words: &[String]) -> Option<PathBuf> {
        let index = *self
            .names
            .get(name)?
            .iter()
            .find(|i| self.files[**i].kind == Kind::Lora)?;
        let file = &mut self.files[index];
        file.info.trigger_words = words.to_vec();
        Some(file.path.clone())
    }

    pub fn by_path(&self, path: &Path) -> Option<&ModelFile> {
        self.files.iter().find(|f| f.path == path)
    }

    /// 한 파일의 정보를 다시 읽는다.
    pub fn reread(&mut self, path: &Path) {
        if let Some(file) = self.files.iter_mut().find(|f| f.path == path) {
            *file = atelier_core::model_info::read_file(
                file.kind,
                file.root_folder,
                file.name.clone(),
                file.path.clone(),
                file.size,
            );
        }
    }

    pub fn base_model(&self, folders: &[&str], name: &str) -> &str {
        self.find(folders, name)
            .map_or("", |f| f.info.base_model.as_str())
    }

    /// 선택 목록의 줄. 보이는 이름 순서로 놓는다.
    pub fn choices(&self, folders: &[&str], names: &[String], style: NameStyle) -> Vec<Choice> {
        // 숨긴 모델은 새로 고를 수 없다. 이미 쓰고 있는 작품은 그대로다
        let names: Vec<&String> = names
            .iter()
            .filter(|name| !self.find(folders, name).is_some_and(|f| f.info.hidden))
            .collect();
        let labels = tell_apart(names.iter().map(|name| {
            (
                display(self.find(folders, name), name, style),
                name.as_str(),
            )
        }));
        // 즐겨찾기한 모델은 목록 맨 위에 ♥ 표시와 함께 모은다
        let mut choices: Vec<(bool, Choice)> = names
            .iter()
            .zip(labels)
            .map(|(name, label)| {
                let file = self.find(folders, name);
                let favorite = file.is_some_and(|f| f.info.favorite);
                let label = if favorite {
                    format!("♥ {label}")
                } else {
                    label
                };
                (
                    favorite,
                    Choice {
                        value: (*name).clone(),
                        label,
                        search: search_text(file, name),
                    },
                )
            })
            .collect();
        choices.sort_by_cached_key(|(favorite, c)| {
            (!*favorite, c.label.trim_start_matches("♥ ").to_lowercase())
        });
        choices.into_iter().map(|(_, c)| c).collect()
    }

    /// 흐리게 보일 미리보기
    pub fn adult_previews(&self) -> HashSet<PathBuf> {
        self.files
            .iter()
            .filter(|f| f.info.preview_nsfw_level >= ADULT_LEVEL)
            .filter_map(|f| f.preview.clone())
            .collect()
    }

    /// 목록에 그림을 그릴 때 쓰는 (폴더, 이름) → 미리보기
    pub fn previews(&self) -> HashMap<(&'static str, String), PathBuf> {
        self.files
            .iter()
            .filter_map(|f| Some(((f.root_folder, f.name.clone()), f.preview.clone()?)))
            .collect()
    }
}

// ───────────── LoRA 오른쪽 클릭 메뉴 ─────────────

/// 메뉴의 첫 줄
pub enum MenuTop {
    /// 생성 설정에 추가. 할 수 없으면 그 까닭
    Add(Option<String>),
    /// 체크포인트를 생성 설정에 적용(고르면 `LoraPick::Add`). 할 수 없으면 그 까닭
    Apply(Option<String>),
    /// 목록에서 빼기
    Remove,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LoraPick {
    Add,
    Remove,
    CopyTrigger,
    Edit,
    /// 폴더에 없는 모델을 CivitAI에서 찾아 링크로 받기 창에 넣는다
    Find,
    /// 탐색기에서 파일 위치를 연다
    Reveal,
    /// CivitAI 모델 페이지를 연다
    Page,
}

/// 생성 설정, 선택 목록이 함께 쓰는 메뉴.
/// 편집 탭의 LoRA 카드(`card`, 값은 CivitAI 페이지가 있는지)에는 파일 위치와 CivitAI 페이지 열기가 더 있다.
/// `known`은 모델 폴더에서 그 파일을 찾았는지이다. 못 찾으면 정보를 다루는 항목을 끈다.
/// `missing`이면(ComfyUI 목록에도 없다) 끝에 「CivitAI에서 찾기」가 붙는다.
pub fn lora_menu(
    ui: &mut egui::Ui,
    top: &MenuTop,
    card: Option<bool>,
    known: bool,
    has_trigger: bool,
    missing: bool,
) -> Option<LoraPick> {
    let mut picked = None;
    // 너비는 가장 긴 항목을 따른다(고정 최소 너비 없음)
    ui.with_layout(egui::Layout::top_down_justified(egui::Align::Min), |ui| {
        let mut item =
            |ui: &mut egui::Ui, enabled: bool, label: String, why: &str, what: LoraPick| {
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(label).wrap_mode(egui::TextWrapMode::Extend),
                    )
                    .on_disabled_hover_text(why)
                    .clicked()
                {
                    picked = Some(what);
                }
            };
        match top {
            MenuTop::Add(why) => {
                item(
                    ui,
                    why.is_none(),
                    t!("models.menu.add"),
                    why.as_deref().unwrap_or_default(),
                    LoraPick::Add,
                );
            }
            MenuTop::Apply(why) => {
                item(
                    ui,
                    why.is_none(),
                    t!("models.apply"),
                    why.as_deref().unwrap_or_default(),
                    LoraPick::Add,
                );
            }
            MenuTop::Remove => item(ui, true, t!("models.menu.remove"), "", LoraPick::Remove),
        }
        ui.separator();
        item(
            ui,
            has_trigger,
            t!("models.menu.copy_trigger"),
            &t!("models.menu.no_trigger"),
            LoraPick::CopyTrigger,
        );
        item(
            ui,
            known,
            t!("models.menu.edit"),
            &t!("models.menu.not_found"),
            LoraPick::Edit,
        );
        if let Some(has_page) = card {
            item(
                ui,
                known,
                t!("models.folder.open"),
                &t!("models.menu.not_found"),
                LoraPick::Reveal,
            );
            item(
                ui,
                known && has_page,
                t!("models.civitai.page"),
                &t!("models.menu.not_found"),
                LoraPick::Page,
            );
        }
        if missing {
            ui.separator();
            item(ui, true, t!("recipes.missing.find"), "", LoraPick::Find);
        }
    });
    picked
}

#[cfg(test)]
mod tests {
    use super::*;
    use atelier_core::model_info::Info;

    #[test]
    fn list_rows_follow_the_shown_name_not_the_file_path() {
        let names: Vec<String> = [
            "a\\zebra.safetensors",
            "b\\Apple.safetensors",
            "c\\mango.safetensors",
        ]
        .iter()
        .map(|n| (*n).to_owned())
        .collect();
        let library = Library::default();
        let shown = |style| {
            library
                .choices(&["loras"], &names, style)
                .into_iter()
                .map(|c| c.label)
                .collect::<Vec<_>>()
        };
        // 정보가 없으면 파일명이 이름이다
        assert_eq!(shown(NameStyle::Metadata), ["Apple", "mango", "zebra"]);
        assert_eq!(shown(NameStyle::Path), names);
    }

    fn file(custom: &str, made: &str) -> ModelFile {
        let info = Info {
            custom_name: custom.into(),
            model_name: made.into(),
            trigger_words: vec!["a".into(), "b, c".into()],
            strength: Some(0.7),
            notes: "meta memo".into(),
            ..Info::default()
        };
        ModelFile {
            kind: Kind::Lora,
            root_folder: "loras",
            name: r"Krea2\file.v1.safetensors".into(),
            path: PathBuf::new(),
            size: 0,
            modified: 0,
            info,
            preview: None,
            preview_video: None,
        }
    }

    #[test]
    fn a_missing_name_falls_back_to_the_next_one() {
        let name = r"Krea2\file.v1.safetensors";
        let full = file("mine", "maker");
        assert_eq!(display(Some(&full), name, NameStyle::Path), name);
        assert_eq!(display(Some(&full), name, NameStyle::Metadata), "maker");
        assert_eq!(display(Some(&full), name, NameStyle::Custom), "mine");
        assert_eq!(
            display(Some(&file("", "maker")), name, NameStyle::Custom),
            "maker"
        );
        assert_eq!(
            display(Some(&file("", "")), name, NameStyle::Custom),
            "file.v1"
        );
        assert_eq!(display(None, name, NameStyle::Metadata), "file.v1");
        assert_eq!(short(None, name, NameStyle::Path), "file.v1");
        let search = search_text(Some(&full), name);
        assert!(
            ["krea2\\file", "maker", "mine"]
                .iter()
                .all(|word| search.contains(word))
        );
    }

    #[test]
    fn equal_names_get_the_file_name_added() {
        let items = [
            ("Same".to_owned(), r"SDXL\one.safetensors"),
            ("Other".to_owned(), "two.safetensors"),
            ("Same".to_owned(), r"SDXL\three_v2.safetensors"),
        ];
        assert_eq!(
            tell_apart(items.into_iter()),
            vec!["Same (one)", "Other", "Same (three_v2)"]
        );
    }

    #[test]
    fn values_noted_earlier_come_before_the_metadata() {
        let meta = file("", "");
        let plain = defaults(Some(&meta), None);
        assert_eq!(
            (plain.trigger.as_str(), plain.strength, plain.memo.as_str()),
            ("a, b, c", Some(0.7), "meta memo")
        );
        let old = LoraNote {
            trigger: "old".into(),
            strength: Some(1.5),
            memo: "old memo".into(),
        };
        let with = defaults(Some(&meta), Some(&old));
        assert_eq!(
            (with.trigger.as_str(), with.strength, with.memo.as_str()),
            ("old", Some(1.5), "meta memo\nold memo")
        );
        assert_eq!(
            joined(&["@style,".into(), " ".into(), "next".into()]),
            "@style, next"
        );
        let blank = defaults(None, Some(&LoraNote::default()));
        assert_eq!((blank.trigger.as_str(), blank.strength), ("", None));
    }
}

#[cfg(test)]
mod apply_tests {
    use super::*;

    #[test]
    fn clip_skip_follows_the_model_and_falls_back_to_the_default() {
        let mut settings = atelier_core::model::Settings {
            profile: String::new(),
            family: String::new(),
            model: String::new(),
            loras: Vec::new(),
            width: 8,
            height: 8,
            steps: 1,
            cfg: 1.0,
            sampler: String::new(),
            scheduler: String::new(),
            seed_mode: atelier_core::model::SeedMode::Random,
            seed: 0,
            batch_count: 1,
            extra: Default::default(),
            upscale: None,
        };
        let mut info = atelier_core::model_info::Info {
            clip_skip: Some(-1.0),
            ..Default::default()
        };
        apply_recommended(&mut settings, &info);
        assert_eq!(
            settings.extra.get("clip_skip"),
            Some(&serde_json::json!(-1))
        );
        // 적지 않은 모델을 고르면 앞 모델의 값이 남지 않는다
        info.clip_skip = None;
        apply_recommended(&mut settings, &info);
        assert!(!settings.extra.contains_key("clip_skip"));
    }
}
