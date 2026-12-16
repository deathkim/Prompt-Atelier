//! 작품 파일의 저장과 버전 규칙.

use crate::history;
use crate::model::*;
use crate::msg;
use crate::util::{atomic_write, is_work_id, new_id, now_iso};
use crate::{Context, Result, fail};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

pub struct Library {
    pub root: PathBuf,
}

pub struct Listing {
    pub works: Vec<Work>,
    /// 읽지 못한 작품과 이유. 하나가 깨져도 나머지는 보여 준다.
    pub broken: Vec<(PathBuf, String)>,
}

/// 화면이 들고 있는 작품 목록
#[derive(Default)]
pub struct Shelf {
    pub works: Vec<Work>,
    pub broken: Vec<(PathBuf, String)>,
    /// 작품 파일을 읽을 때의 고친 시각과 크기
    stamps: HashMap<String, (std::time::SystemTime, u64)>,
}

/// 스키마로 걸러지지 않는 관계와 안전 규칙.
pub fn validate(work: &Work) -> Result<()> {
    if work.format != FORMAT {
        return fail("error.work.not_work");
    }
    if !is_work_id(&work.id) {
        return fail(msg!("error.work.id", id = work.id));
    }
    if work.name.trim().is_empty() || work.name.chars().count() > 120 {
        return fail("error.work.name");
    }
    let mut versions = HashSet::new();
    let mut results = HashSet::new();
    let thumbs = work
        .references
        .iter()
        .filter_map(|r| r.thumbnail.as_deref())
        .chain(work.results().filter_map(|r| r.thumbnail.as_deref()));
    for name in thumbs {
        let ok = name.strip_suffix(".jpg").is_some_and(|stem| {
            !stem.is_empty()
                && stem
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        });
        if !ok {
            return fail(msg!("error.work.thumbnail", name = name));
        }
    }
    for version in &work.versions {
        if !versions.insert(version.id.as_str()) {
            return fail(msg!("error.work.version_twice", id = version.id));
        }
        if version
            .render_order
            .iter()
            .any(|n| !BLOCK_NAMES.contains(&n.as_str()))
        {
            return fail("error.work.order");
        }
        if version.rating.is_some_and(|r| !(1..=5).contains(&r)) {
            return fail("error.work.rating");
        }
        for result in &version.results {
            if !results.insert(result.id.as_str()) {
                return fail(msg!("error.work.result_twice", id = result.id));
            }
            if result.rating.is_some_and(|r| !(1..=5).contains(&r)) {
                return fail("error.work.rating");
            }
            if result.root == Root::ComfyuiOutput {
                crate::results::check_relative(&result.path)?;
            }
        }
    }
    if !versions.contains(work.current_version_id.as_str()) {
        return fail("error.work.current");
    }
    if let Some(cover) = &work.cover_result_id
        && !results.contains(cover.as_str())
    {
        return fail("error.work.cover");
    }
    Ok(())
}

/// 작품에 남아 있는 결과 이미지. 휴지통에 간 것은 뺀다
fn pictures(work: &Work) -> std::collections::BTreeSet<&str> {
    work.versions
        .iter()
        .flat_map(|v| &v.results)
        .filter(|r| r.status != Status::Trashed)
        .map(|r| r.id.as_str())
        .collect()
}

impl Library {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Library { root: root.into() }
    }

    pub fn works_dir(&self) -> PathBuf {
        self.root.join("data").join("works")
    }

    pub fn work_dir(&self, id: &str) -> Result<PathBuf> {
        if !is_work_id(id) {
            return fail(msg!("error.work.id", id = id));
        }
        Ok(self.works_dir().join(id))
    }

    pub fn load(&self, id: &str) -> Result<Work> {
        let path = self.work_dir(id)?.join("work.json");
        let bytes = std::fs::read(&path).context(msg!("error.work.read", path = path.display()))?;
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).context("error.work.broken")?;
        let version = value
            .get("schema_version")
            .and_then(serde_json::Value::as_u64);
        if version.is_some_and(|v| v > u64::from(SCHEMA_VERSION)) {
            // 새 프로그램이 만든 파일을 낡은 규칙으로 덮어쓰지 않는다
            return fail("error.work.newer");
        }
        let mut work: Work = serde_json::from_value(value).context("error.work.shape")?;
        if work.format == OLD_FORMAT {
            work.format = FORMAT.into();
        }
        validate(&work)?;
        history::flatten(&mut work);
        if work.id != id {
            return fail("error.work.folder_name");
        }
        Ok(work)
    }

    pub fn list(&self) -> Result<Listing> {
        let mut shelf = Shelf::default();
        self.refresh(&mut shelf)?;
        Ok(Listing {
            works: shelf.works,
            broken: shelf.broken,
        })
    }

    /// 목록을 파일에 맞춘다. 앞서 읽은 뒤로 바뀌지 않은 작품은 다시 읽지 않는다.
    pub fn refresh(&self, shelf: &mut Shelf) -> Result<()> {
        let dir = self.works_dir();
        let mut paths = Vec::new();
        if dir.exists() {
            for entry in std::fs::read_dir(&dir).context("error.work.folder")? {
                let entry = entry.context("error.work.folder")?;
                let path = entry.path();
                // 폴더를 훑을 때 이미 아는 종류를 먼저 본다. 작품마다 다시 물으면 느리다
                if entry.file_type().is_ok_and(|kind| kind.is_dir()) || path.is_dir() {
                    paths.push(path);
                }
            }
        }
        let mut known: HashMap<String, Work> = std::mem::take(&mut shelf.works)
            .into_iter()
            .map(|w| (w.id.clone(), w))
            .collect();
        let before = std::mem::take(&mut shelf.stamps);
        shelf.broken.clear();
        for path in paths {
            let id = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_owned();
            // 읽는 사이에 바뀌면 다음에 다시 읽도록 시각을 먼저 잰다
            let stamp = std::fs::metadata(path.join("work.json"))
                .and_then(|m| Ok((m.modified()?, m.len())))
                .ok();
            let same = stamp.is_some() && before.get(&id) == stamp.as_ref();
            match known
                .remove(&id)
                .filter(|_| same)
                .map_or_else(|| self.load(&id), Ok)
            {
                Ok(work) => {
                    shelf.works.push(work);
                    if let Some(stamp) = stamp {
                        shelf.stamps.insert(id, stamp);
                    }
                }
                Err(error) => shelf.broken.push((path, error.to_string())),
            }
        }
        shelf.works.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(())
    }

    /// 트리 구조로 저장된 작품을 모두 바꿔 쓴다. 바꾸기 전 파일은 `data\backups`에 남긴다.
    /// 목록 순서가 흔들리지 않게 고친 시각은 그대로 둔다. 바꾼 작품 수를 돌려준다.
    pub fn migrate_to_flat(&self) -> Result<usize> {
        let backups = self
            .root
            .join("data")
            .join("backups")
            .join("before_flat_versions");
        let mut changed = 0;
        for work in self.list()?.works {
            let path = self.work_dir(&work.id)?.join("work.json");
            let bytes =
                std::fs::read(&path).context(msg!("error.work.read", path = path.display()))?;
            let raw: serde_json::Value =
                serde_json::from_slice(&bytes).context("error.work.broken")?;
            let tree = raw["versions"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|v| v["parent_id"].is_string());
            if !tree {
                continue;
            }
            let backup = backups.join(format!("{}.json", work.id));
            if !backup.exists() {
                atomic_write(&backup, &bytes)?;
            }
            self.write(&work)?;
            changed += 1;
        }
        Ok(changed)
    }

    fn write(&self, work: &Work) -> Result<()> {
        let mut data = serde_json::to_vec_pretty(work).context("error.work.write")?;
        data.push(b'\n');
        atomic_write(&self.work_dir(&work.id)?.join("work.json"), &data)
    }

    /// 고친 시각(「최근 수정순」·날짜)은 결과 이미지가 생기거나 삭제·복원될 때만 바꾼다.
    /// 하트·별점·메모·제목·태그·대표 지정·글 수정은 그대로 둔다
    pub fn save(&self, work: &mut Work) -> Result<()> {
        validate(work)?;
        match self.load(&work.id) {
            Ok(old) if pictures(&old) == pictures(work) => work.updated_at = old.updated_at,
            _ => work.updated_at = now_iso(),
        }
        self.write(work)
    }

    /// 수정 시각을 그대로 두고 적는다. 모델 파일을 옮겨 이름만 바뀐 때에 쓴다
    pub fn rewrite(&self, work: &Work) -> Result<()> {
        validate(work)?;
        self.write(work)
    }

    pub fn create(&self, name: &str) -> Result<Work> {
        let now = now_iso();
        let mut work = Work {
            format: FORMAT.into(),
            schema_version: SCHEMA_VERSION,
            id: new_id()?,
            name: name.trim().to_owned(),
            tags: Vec::new(),
            favorite: false,
            hidden: false,
            memo: String::new(),
            created_at: now.clone(),
            updated_at: now.clone(),
            references: Vec::new(),
            versions: vec![blank_version("v1", None, VersionOrigin::Manual, &now)],
            current_version_id: "v1".into(),
            cover_result_id: None,
            extra: Extra::new(),
        };
        if self.work_dir(&work.id)?.exists() {
            return fail("error.work.exists");
        }
        self.save(&mut work)?;
        Ok(work)
    }

    /// 프롬프트·설정만 가져와 새 작품을 만든다. 결과 그림은 원래 작품에 남는다.
    pub fn duplicate(&self, source: &Work, version_id: &str, name: &str) -> Result<Work> {
        let Some(version) = source.version(version_id) else {
            return fail(msg!("error.version.missing", id = version_id));
        };
        let mut work = self.create(name)?;
        let mut copy = version.clone();
        copy.id = "v1".into();
        copy.parent_id = None;
        copy.results.clear();
        copy.rating = None;
        copy.memo.clear();
        copy.created_at = now_iso();
        history::record_copy(&mut copy);
        work.versions = vec![copy];
        work.tags = source.tags.clone();
        work.extra.insert(
            "copied_from".into(),
            format!("{}/{version_id}", source.id).into(),
        );
        self.save(&mut work)?;
        Ok(work)
    }

    /// 진행 중인 생성이 있거나 결과가 붙은 버전은 내용을 바꾸지 않는다.
    pub fn is_locked(&self, work: &Work, version_id: &str) -> Result<bool> {
        let has_results = work
            .version(version_id)
            .is_some_and(|v| !v.results.is_empty());
        Ok(has_results
            || crate::results::pending_jobs(self, &work.id)?
                .iter()
                .any(|j| j.version_id == version_id))
    }

    /// 버전의 글이나 설정을 고친다. 잠긴 버전이면 새 버전을 만들어 고친다.
    /// 실제로 고친 버전의 id를 돌려준다.
    pub fn edit_version(
        &self,
        work: &mut Work,
        version_id: &str,
        change: impl FnOnce(&mut Version) -> Result<()>,
    ) -> Result<String> {
        let Some(current) = work.version(version_id) else {
            return fail(msg!("error.version.missing", id = version_id));
        };
        let mut draft = current.clone();
        change(&mut draft)?;
        if same_content(current, &draft) {
            // 제목은 그림에 영향이 없는 이름표라서 잠긴 버전에서도 그 자리에서 바꾼다
            if current.title != draft.title {
                work.version_mut(version_id)
                    .expect("위에서 확인한 버전")
                    .title = draft.title;
                self.save(work)?;
            }
            return Ok(version_id.to_owned());
        }
        let target = if self.is_locked(work, version_id)? {
            let base = work
                .version(version_id)
                .expect("위에서 확인한 버전")
                .clone();
            draft.id = format!("v{}", history::take_version_number(work));
            draft.parent_id = None;
            draft.origin = VersionOrigin::Edit;
            draft.created_at = now_iso();
            draft.results.clear();
            draft.rating = None;
            draft.memo.clear();
            draft.title.clear();
            history::record(&mut draft, &base);
            let id = draft.id.clone();
            work.versions.push(draft);
            id
        } else {
            let slot = work.version_mut(version_id).expect("위에서 확인한 버전");
            *slot = draft;
            history::refresh(slot);
            version_id.to_owned()
        };
        work.current_version_id = target.clone();
        self.save(work)?;
        Ok(target)
    }

    /// 그림을 분석해 채울 빈 테이크를 `from` 다음에 더하고 그 테이크를 연다. 생성 설정(모델·크기 등)과
    /// 대상 계열은 `from`을 따른다. 새 테이크의 id를 돌려준다.
    pub fn add_analysis_take(&self, work: &mut Work, from: &str) -> Result<String> {
        let Some(base) = work.version(from).cloned() else {
            return fail(msg!("error.version.missing", id = from));
        };
        let id = format!("v{}", history::take_version_number(work));
        let mut take = blank_version(&id, Some(from), VersionOrigin::ImageAnalysis, &now_iso());
        take.settings = base.settings;
        take.target = base.target;
        work.versions.push(take);
        work.current_version_id = id.clone();
        self.save(work)?;
        Ok(id)
    }

    /// 별점과 메모는 만든 방법이 아니라 평가라서 잠긴 버전에도 남긴다.
    pub fn rate(
        &self,
        work: &mut Work,
        id: &str,
        rating: Option<u8>,
        memo: Option<&str>,
    ) -> Result<()> {
        let (slot_rating, slot_memo) =
            if let Some(version) = work.versions.iter().position(|v| v.id == id) {
                let v = &mut work.versions[version];
                (&mut v.rating, &mut v.memo)
            } else if let Some(result) = work.result_mut(id) {
                (&mut result.rating, &mut result.memo)
            } else {
                return fail(msg!("error.work.rate_target", id = id));
            };
        // 0은 별점을 없앤다
        if let Some(value) = rating {
            *slot_rating = (value > 0).then_some(value);
        }
        if let Some(text) = memo {
            *slot_memo = text.to_owned();
        }
        self.save(work)
    }

    pub fn thumb_dir(&self, id: &str) -> Result<PathBuf> {
        Ok(self.work_dir(id)?.join("thumbs"))
    }
}

/// 그림에 영향을 주는 내용이 같은지. 제목만 바꾼 경우는 같다고 본다.
fn same_content(a: &Version, b: &Version) -> bool {
    let key = |v: &Version| {
        serde_json::json!({
            "blocks": v.blocks, "order": v.render_order, "override": v.positive_override,
            "negative": v.negative, "settings": v.settings, "target": v.target,
        })
    };
    key(a) == key(b)
}

pub fn blank_version(id: &str, parent: Option<&str>, origin: VersionOrigin, now: &str) -> Version {
    Version {
        id: id.into(),
        parent_id: parent.map(str::to_owned),
        title: String::new(),
        created_at: now.into(),
        origin,
        target: "krea2".into(),
        blocks: Blocks::default(),
        render_order: BLOCK_NAMES.iter().map(|n| (*n).to_owned()).collect(),
        positive_override: None,
        negative: String::new(),
        settings: None,
        rating: None,
        memo: String::new(),
        analysis: serde_json::Value::Null,
        computed: serde_json::Value::Null,
        controls: Extra::new(),
        warnings: Vec::new(),
        results: Vec::new(),
        extra: Extra::new(),
    }
}

/// 실행 위치에서 위로 올라가며 `resources/profiles` 폴더가 있는 실사용 폴더를 찾는다.
pub fn find_root(start: &Path) -> Option<PathBuf> {
    start
        .ancestors()
        .find(|p| crate::paths::resources(p).join("profiles").is_dir())
        .map(Path::to_path_buf)
}
