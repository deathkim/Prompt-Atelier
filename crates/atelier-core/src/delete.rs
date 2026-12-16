//! 작품·버전·이미지의 삭제. 지운 작품의 출력 폴더에 이미지가 없으면 폴더도 보낸다. 결과 이미지는 휴지통으로만 보내며 영구 삭제하는 경로는 없다.
//!
//! 지우기 전에 계획을 세워 무엇을 보내고 무엇을 남기는지 정한다. 확인 창의 장수와 실제 삭제가
//! 같은 계획을 쓴다. 남기는 파일: 지우지 않는 작품·버전이 결과나 분석 원본으로 쓰는 것,
//! 출력 폴더 밖의 것, 추가한 뒤 내용이 바뀐 것. 지우는 것끼리만 함께 쓰는 파일은 한 번 보낸다.

use crate::history;
use crate::model::*;
use crate::results::{pending_jobs, plain_path, resolve_inside, result_path};
use crate::store::Library;
use crate::util::{learn_hashes, now_iso, sha256_known};
use crate::{Context, Error, Msg, Result, fail, msg};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Keep {
    /// 지우지 않는 곳에서도 쓴다
    Shared,
    /// 출력 폴더 밖
    Outside,
    /// 추가할 때와 내용이 다르다 (같은 이름의 다른 이미지일 수 있다)
    Changed,
}

#[derive(Debug, Clone)]
pub struct Planned {
    pub path: PathBuf,
    /// 이 파일을 쓰는 (작품 id, 결과 id)
    pub owners: Vec<(String, String)>,
}

#[derive(Debug, Clone, Default)]
pub struct Plan {
    pub trash: Vec<Planned>,
    /// (파일, 남기는 이유)
    pub keep: Vec<(PathBuf, Keep)>,
}

/// 지우는 대상
enum Targets<'a> {
    Works(&'a BTreeSet<String>),
    Version(&'a str, &'a str),
    /// (작품 id, 결과 id)
    Result(&'a str, &'a str),
}

impl Targets<'_> {
    fn covers(&self, work: &Work, version: &Version, result: &ResultItem) -> bool {
        match self {
            Targets::Works(ids) => ids.contains(&work.id),
            Targets::Version(w, v) => work.id == *w && version.id == *v,
            Targets::Result(w, r) => work.id == *w && result.id == *r,
        }
    }

    /// 분석 원본은 작품에 딸린 것이라 작품을 지울 때만 보호에서 빠진다
    fn covers_sources(&self, work: &Work) -> bool {
        matches!(self, Targets::Works(ids) if ids.contains(&work.id))
    }
}

/// 같은 파일인지 견주는 열쇠. 연결 폴더를 풀고 대소문자를 무시한다.
fn key(path: &Path) -> Option<String> {
    path.canonicalize()
        .ok()
        .map(|p| p.to_string_lossy().to_lowercase())
}

fn plan(library: &Library, targets: &Targets, output_root: &Path) -> Result<Plan> {
    let listing = library.list()?;
    if !listing.broken.is_empty() {
        return fail("error.delete.broken_work");
    }
    // 남는 곳이 쓰는 파일
    let mut protected = BTreeSet::new();
    for work in &listing.works {
        for version in &work.versions {
            protected.extend(
                version
                    .results
                    .iter()
                    .filter(|r| r.status != Status::Trashed && !targets.covers(work, version, r))
                    .filter_map(|r| key(&result_path(output_root, r))),
            );
        }
        if !targets.covers_sources(work) {
            protected.extend(
                work.references
                    .iter()
                    .filter_map(|r| key(Path::new(&r.path))),
            );
        }
    }
    let files: Vec<PathBuf> = listing
        .works
        .iter()
        .flat_map(|work| {
            work.versions
                .iter()
                .flat_map(move |version| version.results.iter().map(move |r| (work, version, r)))
        })
        .filter(|(work, version, r)| {
            r.status == Status::Linked
                && r.root == Root::ComfyuiOutput
                && targets.covers(work, version, r)
        })
        .filter_map(|(_, _, r)| resolve_inside(output_root, &r.path).ok())
        .collect();
    learn_hashes(&files);
    let mut plan = Plan::default();
    let mut places: BTreeMap<String, usize> = BTreeMap::new();
    let mut kept = BTreeSet::new();
    for work in &listing.works {
        for version in &work.versions {
            // 이미 없거나 휴지통에 보낸 결과는 보낼 것이 없다
            for result in version
                .results
                .iter()
                .filter(|r| r.status == Status::Linked && targets.covers(work, version, r))
            {
                let shown = result_path(output_root, result);
                let Some(file) = key(&shown) else { continue };
                let reason = if result.root != Root::ComfyuiOutput {
                    Some(Keep::Outside)
                } else if protected.contains(&file) {
                    Some(Keep::Shared)
                } else {
                    None
                };
                let reason = match reason {
                    Some(reason) => Some(reason),
                    None => match resolve_inside(output_root, &result.path) {
                        Err(_) => Some(Keep::Outside),
                        Ok(full) if sha256_known(&full)? != result.sha256 => Some(Keep::Changed),
                        Ok(full) => {
                            let at = *places.entry(file.clone()).or_insert_with(|| {
                                plan.trash.push(Planned {
                                    path: full,
                                    owners: Vec::new(),
                                });
                                plan.trash.len() - 1
                            });
                            plan.trash[at]
                                .owners
                                .push((work.id.clone(), result.id.clone()));
                            None
                        }
                    },
                };
                if let Some(reason) = reason
                    && kept.insert(file)
                {
                    plan.keep.push((shown, reason));
                }
            }
        }
    }
    // 한 결과는 보내려 해도 다른 결과가 남겨야 한다고 한 파일은 남긴다
    plan.trash
        .retain(|p| key(&p.path).is_none_or(|k| !kept.contains(&k)));
    Ok(plan)
}

fn busy(library: &Library, work_id: &str) -> Result<bool> {
    Ok(!pending_jobs(library, work_id)?.is_empty())
}

/// 여러 작품을 지우기 전의 확인 자료. 생성 요청이 남은 작품은 지우지 않으므로 계획에서도 뺀다.
#[derive(Debug, Default)]
pub struct WorksPlan {
    pub works: Vec<String>,
    pub blocked: Vec<String>,
    pub files: Plan,
}

pub fn plan_works(library: &Library, ids: &[String], output_root: &Path) -> Result<WorksPlan> {
    let mut chosen = BTreeSet::new();
    let mut blocked = Vec::new();
    for id in ids {
        if busy(library, id)? {
            blocked.push(id.clone());
        } else {
            chosen.insert(id.clone());
        }
    }
    let files = plan(library, &Targets::Works(&chosen), output_root)?;
    Ok(WorksPlan {
        works: chosen.into_iter().collect(),
        blocked,
        files,
    })
}

#[derive(Debug, Default)]
pub struct Report {
    pub works: usize,
    pub trashed: usize,
    pub kept: usize,
    /// 지우지 못한 것: (이름, 이유)
    pub failed: Vec<(String, Error)>,
}

fn send(path: &Path) -> Result<()> {
    trash::delete(path).context("error.trash.send")
}

/// 이미지 하나를 지우면 파일이 어떻게 되는지. 확인 창과 실제 삭제가 같은 판정을 쓴다.
pub fn plan_result(
    library: &Library,
    work: &Work,
    result_id: &str,
    output_root: &Path,
) -> Result<Plan> {
    if !work.results().any(|r| r.id == result_id) {
        return fail(msg!("error.result.missing", id = result_id));
    }
    plan(library, &Targets::Result(&work.id, result_id), output_root)
}

/// 이미지를 작품에서 지우고 파일을 휴지통으로 보낸다. 남겨야 하는 파일(함께 씀·출력 폴더 밖·내용 바뀜)은
/// 기록만 지운다. 파일을 못 보내면 기록도 남긴다.
pub fn remove_result(
    library: &Library,
    work: &mut Work,
    result_id: &str,
    output_root: &Path,
) -> Result<Plan> {
    let plan = plan_result(library, work, result_id, output_root)?;
    for item in &plan.trash {
        send(&item.path)?;
    }
    // 결과 번호를 다시 쓰지 않게 지운 번호도 기억한다
    let number = history::result_number(result_id)
        .parse::<u64>()
        .unwrap_or(0);
    let remembered = work
        .extra
        .get("last_result_number")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    work.extra
        .insert("last_result_number".into(), number.max(remembered).into());
    let thumbnail = work
        .results()
        .find(|r| r.id == result_id)
        .and_then(|r| r.thumbnail.clone());
    for version in &mut work.versions {
        version.results.retain(|r| r.id != result_id);
    }
    if work.cover_result_id.as_deref() == Some(result_id) {
        work.cover_result_id = None;
    }
    library.save(work)?;
    if let (Ok(folder), Some(name)) = (library.thumb_dir(&work.id), thumbnail) {
        let _ = trash::delete(plain_path(&folder.join(name)));
    }
    Ok(plan)
}

/// 폴더 안(하위 포함)에 이미지가 있는지. 읽지 못하면 있다고 본다.
fn holds_images(folder: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return true;
    };
    entries.into_iter().any(|entry| {
        let Ok(entry) = entry else { return true };
        let Ok(kind) = entry.file_type() else {
            return true;
        };
        if kind.is_dir() {
            return holds_images(&entry.path());
        }
        let extension = entry
            .path()
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase());
        kind.is_symlink()
            || extension
                .is_some_and(|e| ["png", "jpg", "jpeg", "webp", "gif", "bmp"].contains(&e.as_str()))
    })
}

/// 지운 작품의 출력 폴더 가운데 이미지가 없어 지워도 되는 것. 연결 폴더는 건드리지 않는다.
fn spent_output_folder(output_root: &Path, work_id: &str) -> Option<PathBuf> {
    if work_id.is_empty() {
        return None;
    }
    let folder = output_root.join(crate::paths::OUTPUT_FOLDER).join(work_id);
    if !std::fs::symlink_metadata(&folder)
        .ok()?
        .file_type()
        .is_dir()
        || holds_images(&folder)
    {
        return None;
    }
    let root = output_root.canonicalize().ok()?;
    let full = folder.canonicalize().ok()?;
    (full.starts_with(&root) && full != root).then(|| plain_path(&full))
}

/// 작품 폴더와 결과 이미지를 휴지통으로 보낸다. 실행하는 때의 상태로 계획을 다시 세운다.
pub fn delete_works(library: &Library, ids: &[String], output_root: &Path) -> Result<Report> {
    let plan = plan_works(library, ids, output_root)?;
    let mut report = Report {
        kept: plan.files.keep.len(),
        ..Report::default()
    };
    for id in &plan.blocked {
        let name = library
            .load(id)
            .map(|w| w.name)
            .unwrap_or_else(|_| id.clone());
        report
            .failed
            .push((name, Error::new("error.delete.pending")));
    }
    for item in &plan.files.trash {
        match send(&item.path) {
            Ok(()) => report.trashed += 1,
            // 이미지를 못 보내도 파일은 그대로이므로 알리고 작품은 지운다
            Err(error) => report.failed.push((item.path.display().to_string(), error)),
        }
    }
    for id in &plan.works {
        let outcome = (|| -> Result<()> {
            let folder = library.work_dir(id)?;
            let full = plain_path(&folder.canonicalize().context("error.delete.no_folder")?);
            trash::delete(&full).context("error.delete.folder")
        })();
        match outcome {
            Ok(()) => {
                report.works += 1;
                if let Some(folder) = spent_output_folder(output_root, id)
                    && let Err(error) = send(&folder)
                {
                    report.failed.push((folder.display().to_string(), error));
                }
            }
            Err(error) => report.failed.push((id.clone(), error)),
        }
    }
    Ok(report)
}

fn check_version(library: &Library, work: &Work, version_id: &str) -> Result<()> {
    if work.version(version_id).is_none() {
        return fail(msg!("error.version.missing", id = version_id));
    }
    if work.versions.len() < 2 {
        return fail("error.delete.last_version");
    }
    if pending_jobs(library, &work.id)?
        .iter()
        .any(|j| j.version_id == version_id)
    {
        return fail("error.delete.pending");
    }
    Ok(())
}

pub fn plan_version(
    library: &Library,
    work: &Work,
    version_id: &str,
    output_root: &Path,
) -> Result<Plan> {
    check_version(library, work, version_id)?;
    plan(
        library,
        &Targets::Version(&work.id, version_id),
        output_root,
    )
}

/// `result_id`가 어느 테이크의 하나뿐인 결과이고 그 테이크를 지울 수 있으면 그 테이크.
/// 마지막 테이크와 생성 대기 중인 테이크는 남긴다
pub fn emptied_version(library: &Library, work: &Work, result_id: &str) -> Option<String> {
    let version = work
        .versions
        .iter()
        .find(|v| v.results.len() == 1 && v.results[0].id == result_id)?;
    check_version(library, work, &version.id).ok()?;
    Some(version.id.clone())
}

/// 지운 뒤에 고를 버전: 바로 앞 번호, 없으면 다음 번호
fn neighbour(work: &Work, removed: u64) -> Option<String> {
    let numbered = |v: &Version| history::number_of(&v.id).map(|n| (n, v.id.clone()));
    let all: Vec<(u64, String)> = work.versions.iter().filter_map(numbered).collect();
    all.iter()
        .filter(|(n, _)| *n < removed)
        .max()
        .or_else(|| all.iter().filter(|(n, _)| *n > removed).min())
        .map(|(_, id)| id.clone())
}

/// 버전을 지우고 결과 이미지를 휴지통으로 보낸다. 버전 기록은 되살릴 수 없다.
/// 이미지를 하나라도 못 보내면 버전을 남기고, 이미 보낸 것은 "휴지통"으로 표시한다.
pub fn delete_version(
    library: &Library,
    work: &mut Work,
    version_id: &str,
    output_root: &Path,
) -> Result<Report> {
    delete_version_with(library, work, version_id, output_root, &mut |path| {
        send(path)
    })
}

fn delete_version_with(
    library: &Library,
    work: &mut Work,
    version_id: &str,
    output_root: &Path,
    send: &mut dyn FnMut(&Path) -> Result<()>,
) -> Result<Report> {
    let plan = plan_version(library, work, version_id, output_root)?;
    // 번호를 다시 쓰지 않도록 지우기 전에 마지막 번호를 적는다
    let last = history::last_version_number(work);
    work.extra.insert("last_version_number".into(), last.into());
    let mut sent = Vec::new();
    for item in &plan.trash {
        if let Err(error) = send(&item.path) {
            for done in &sent {
                let done: &Planned = done;
                for (_, result_id) in &done.owners {
                    if let Some(slot) = work.result_mut(result_id) {
                        slot.status = Status::Trashed;
                        slot.extra.insert(
                            "trashed_from".into(),
                            done.path.to_string_lossy().into_owned().into(),
                        );
                        slot.extra.insert("trashed_at".into(), now_iso().into());
                    }
                }
            }
            library.save(work)?;
            return Err(Error {
                msg: Msg::new(
                    "error.delete.version_partial",
                    vec![("count", sent.len().to_string())],
                ),
                detail: Some(error.to_string()),
            });
        }
        sent.push(item.clone());
    }
    let removed = history::number_of(version_id).unwrap_or_default();
    let Some(at) = work.versions.iter().position(|v| v.id == version_id) else {
        return fail(msg!("error.version.missing", id = version_id));
    };
    let version = work.versions.remove(at);
    if work
        .cover_result_id
        .as_ref()
        .is_some_and(|c| version.results.iter().any(|r| r.id == *c))
    {
        work.cover_result_id = None;
    }
    if work.current_version_id == version_id {
        work.current_version_id = neighbour(work, removed).expect("버전이 둘 이상일 때만 지운다");
    }
    // 결과 번호를 다시 쓰지 않게, 사라지는 결과의 번호까지 기억한다
    let used = version
        .results
        .iter()
        .filter_map(|r| history::result_number(&r.id).parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    let remembered = work
        .extra
        .get("last_result_number")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    work.extra
        .insert("last_result_number".into(), used.max(remembered).into());
    library.save(work)?;
    // 이 도구가 만든 썸네일도 휴지통으로 보낸다. 실패해도 남는 파일일 뿐이다
    if let Ok(folder) = library.thumb_dir(&work.id) {
        for name in version.results.iter().filter_map(|r| r.thumbnail.as_ref()) {
            let _ = trash::delete(plain_path(&folder.join(name)));
        }
    }
    Ok(Report {
        works: 0,
        trashed: sent.len(),
        kept: plan.keep.len(),
        failed: Vec::new(),
    })
}

#[cfg(test)]
#[path = "delete_tests.rs"]
mod delete_tests;
