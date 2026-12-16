//! 삭제 시험. 이 시험이 임시 폴더에 직접 만든 파일만 지운다.

use super::*;
use crate::results::add_manual;
use crate::util::random_bytes;

struct Sandbox {
    base: PathBuf,
}

impl Sandbox {
    fn new(label: &str) -> Sandbox {
        let tail = u32::from_le_bytes(random_bytes::<4>().unwrap());
        let base = std::env::temp_dir().join(format!("prompt-atelier-test-del-{label}-{tail:08x}"));
        std::fs::create_dir_all(base.join("output")).unwrap();
        Sandbox { base }
    }

    fn library(&self) -> Library {
        Library::new(self.base.join("studio"))
    }

    fn output(&self) -> PathBuf {
        self.base.join("output")
    }

    fn picture(&self, path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let noise = random_bytes::<3>().unwrap();
        image::RgbImage::from_fn(64, 48, |x, y| {
            image::Rgb([noise[0], x as u8 ^ noise[1], y as u8 ^ noise[2]])
        })
        .save(path)
        .unwrap();
    }

    /// 새 작품을 만들고 `files`를 1번 버전의 결과로 붙인다.
    fn work(&self, name: &str, files: &[&Path]) -> Work {
        let library = self.library();
        let mut work = library.create(name).unwrap();
        library
            .edit_version(&mut work, "v1", |v| {
                v.positive_override = Some("a".into());
                Ok(())
            })
            .unwrap();
        for file in files {
            if !file.exists() {
                self.picture(file);
            }
            add_manual(&library, &mut work, "v1", file, &self.output()).unwrap();
        }
        work
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        if self
            .base
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.starts_with("prompt-atelier-test-"))
        {
            let _ = std::fs::remove_dir_all(&self.base);
        }
    }
}

#[test]
fn files_shared_only_among_deleted_works_are_trashed_once() {
    let sandbox = Sandbox::new("works");
    let out = sandbox.output();
    let (only, both, kept, outside, changed) = (
        out.join("only.png"),
        out.join("both.png"),
        out.join("kept.png"),
        sandbox.base.join("else").join("mine.png"),
        out.join("changed.png"),
    );
    let a = sandbox.work("A", &[&only, &both, &kept, &outside, &changed]);
    let b = sandbox.work("B", &[&both]);
    let stays = sandbox.work("남는 작품", &[&kept]);
    sandbox.picture(&changed);
    let library = sandbox.library();
    let ids = vec![a.id.clone(), b.id.clone()];

    let planned = plan_works(&library, &ids, &out).unwrap();
    let names: BTreeSet<String> = planned
        .files
        .trash
        .iter()
        .map(|p| p.path.file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["both.png".to_owned(), "only.png".to_owned()].into());
    assert_eq!(
        planned
            .files
            .trash
            .iter()
            .find(|p| p.path.ends_with("both.png"))
            .unwrap()
            .owners
            .len(),
        2
    );
    let reasons: BTreeSet<String> = planned
        .files
        .keep
        .iter()
        .map(|(p, k)| format!("{}:{k:?}", p.file_name().unwrap().to_string_lossy()))
        .collect();
    assert_eq!(
        reasons,
        [
            "changed.png:Changed".to_owned(),
            "kept.png:Shared".to_owned(),
            "mine.png:Outside".to_owned()
        ]
        .into()
    );

    let report = delete_works(&library, &ids, &out).unwrap();
    assert_eq!(
        (
            report.works,
            report.trashed,
            report.kept,
            report.failed.len()
        ),
        (2, 2, 3, 0)
    );
    assert!(!only.exists() && !both.exists());
    assert!(kept.is_file() && outside.is_file() && changed.is_file());
    let listing = library.list().unwrap();
    assert_eq!(
        listing
            .works
            .iter()
            .map(|w| w.id.clone())
            .collect::<Vec<_>>(),
        vec![stays.id]
    );
}

#[test]
fn a_work_with_pending_requests_stays_and_protects_its_files() {
    let sandbox = Sandbox::new("pending");
    let out = sandbox.output();
    let shared = out.join("shared.png");
    let busy_work = sandbox.work("생성 중", &[&shared]);
    let other = sandbox.work("지울 작품", &[&shared]);
    let library = sandbox.library();
    let snapshot = serde_json::json!({"positive": "a", "negative": "", "seed": 1, "comfy_prompt_id": null, "graph": null,
        "settings": {"profile": "p", "family": "F", "model": "m", "loras": [], "width": 64, "height": 64, "steps": 1, "cfg": 1.0,
            "sampler": "s", "scheduler": "s", "seed_mode": "fixed", "seed": 1, "batch_count": 1, "extra": {}}});
    let jobs = serde_json::json!([{"prompt_id": "x-1", "version_id": "v1", "submitted_at": "now", "snapshot": snapshot}]);
    std::fs::write(
        library
            .work_dir(&busy_work.id)
            .unwrap()
            .join("pending.json"),
        jobs.to_string(),
    )
    .unwrap();

    let report = delete_works(&library, &[busy_work.id.clone(), other.id.clone()], &out).unwrap();
    assert_eq!((report.works, report.trashed, report.kept), (1, 0, 1));
    assert!(report.failed[0].1.is("error.delete.pending"));
    assert!(shared.is_file(), "남는 작품이 쓰는 파일");
    assert!(library.load(&busy_work.id).is_ok() && library.load(&other.id).is_err());
}

#[test]
fn deleting_a_version_keeps_numbers_and_protects_other_versions() {
    let sandbox = Sandbox::new("version");
    let out = sandbox.output();
    let (first, second_only) = (out.join("first.png"), out.join("second.png"));
    let mut work = sandbox.work("버전", &[&first]);
    let library = sandbox.library();
    assert_eq!(
        library
            .edit_version(&mut work, "v1", |v| {
                v.negative = "b".into();
                Ok(())
            })
            .unwrap(),
        "v2"
    );
    sandbox.picture(&second_only);
    add_manual(&library, &mut work, "v2", &second_only, &out).unwrap();
    // 2번이 1번의 파일도 함께 쓴다
    let shared_result = add_manual(&library, &mut work, "v2", &first, &out).unwrap();
    work.cover_result_id = Some(shared_result);
    library.save(&mut work).unwrap();

    let report = delete_version(&library, &mut work, "v2", &out).unwrap();
    assert_eq!((report.trashed, report.kept), (1, 1));
    assert!(first.is_file() && !second_only.exists());
    let saved = library.load(&work.id).unwrap();
    assert_eq!(
        (
            saved.versions.len(),
            saved.current_version_id.as_str(),
            saved.cover_result_id.clone()
        ),
        (1, "v1", None)
    );
    // 지운 버전 번호와 결과 번호는 다시 쓰지 않는다
    let mut saved = saved;
    assert_eq!(
        library
            .edit_version(&mut saved, "v1", |v| {
                v.negative = "c".into();
                Ok(())
            })
            .unwrap(),
        "v3"
    );
    assert_eq!(saved.next_result_id(), "r4");
    delete_version(&library, &mut saved, "v1", &out).unwrap();
    assert_eq!(saved.current_version_id, "v3");
    assert!(
        delete_version(&library, &mut saved, "v3", &out)
            .unwrap_err()
            .is("error.delete.last_version")
    );
}

#[test]
fn a_version_stays_when_one_of_its_files_cannot_be_trashed() {
    let sandbox = Sandbox::new("partial");
    let out = sandbox.output();
    let (one, two) = (out.join("a-one.png"), out.join("b-two.png"));
    let mut work = sandbox.work("일부 실패", &[&one, &two]);
    let library = sandbox.library();
    library
        .edit_version(&mut work, "v1", |v| {
            v.negative = "b".into();
            Ok(())
        })
        .unwrap();
    let mut calls = 0;
    // 둘째 파일에서 실패하는 상황. 첫 파일은 실제 휴지통 대신 옮기기만 한다
    let error = delete_version_with(&library, &mut work, "v1", &out, &mut |path| {
        calls += 1;
        if calls == 1 {
            std::fs::rename(path, path.with_extension("moved")).unwrap();
            Ok(())
        } else {
            Err(Error::new("error.trash.send"))
        }
    })
    .unwrap_err();
    assert!(error.is("error.delete.version_partial"), "{error}");
    let saved = library.load(&work.id).unwrap();
    let statuses: Vec<Status> = saved
        .version("v1")
        .unwrap()
        .results
        .iter()
        .map(|r| r.status)
        .collect();
    assert_eq!(saved.versions.len(), 2);
    assert_eq!(
        statuses.iter().filter(|s| **s == Status::Trashed).count(),
        1
    );
}

#[test]
fn removing_one_image_trashes_the_file_unless_it_must_stay() {
    let sandbox = Sandbox::new("one");
    let out = sandbox.output();
    let (alone, shared) = (out.join("alone.png"), out.join("shared.png"));
    let mut work = sandbox.work("A", &[&alone, &shared]);
    sandbox.work("B", &[&shared]);
    let library = sandbox.library();
    let ids: Vec<String> = work.results().map(|r| r.id.clone()).collect();

    let done = remove_result(&library, &mut work, &ids[0], &out).unwrap();
    assert_eq!((done.trash.len(), done.keep.len()), (1, 0));
    assert!(!alone.exists());
    let done = remove_result(&library, &mut work, &ids[1], &out).unwrap();
    assert_eq!((done.trash.len(), done.keep.len()), (0, 1));
    assert!(shared.is_file());
    assert_eq!(library.load(&work.id).unwrap().results().count(), 0);
    // 지운 번호는 다시 쓰지 않는다
    let again = add_manual(&library, &mut work, "v1", &shared, &out).unwrap();
    assert!(!ids.contains(&again));
}

#[test]
fn the_output_folder_goes_only_when_no_image_is_left() {
    let sandbox = Sandbox::new("folder");
    let out = sandbox.output();
    let empty = sandbox.work("빈 폴더", &[]);
    let full = sandbox.work("남는 그림", &[]);
    let none = sandbox.work("폴더 없음", &[]);
    let base = out.join("Atelier");
    std::fs::create_dir_all(base.join(&empty.id).join("sub")).unwrap();
    std::fs::write(base.join(&empty.id).join("note.txt"), "x").unwrap();
    sandbox.picture(&base.join(&full.id).join("sub").join("LEFT.PNG"));
    let library = sandbox.library();
    let ids = vec![empty.id.clone(), full.id.clone(), none.id.clone()];
    let report = delete_works(&library, &ids, &out).unwrap();
    assert_eq!((report.works, report.failed.len()), (3, 0));
    assert!(!base.join(&empty.id).exists());
    assert!(base.join(&full.id).is_dir() && base.is_dir());
}

#[test]
fn only_a_removable_take_with_one_result_goes_with_it() {
    let sandbox = Sandbox::new("emptied");
    let out = sandbox.output();
    let (one, two) = (out.join("one.png"), out.join("two.png"));
    let mut work = sandbox.work("한 장", &[&one]);
    let library = sandbox.library();
    let first = work.versions[0].results[0].id.clone();
    // 마지막 테이크는 남는다
    assert_eq!(emptied_version(&library, &work, &first), None);
    library
        .edit_version(&mut work, "v1", |v| {
            v.negative = "b".into();
            Ok(())
        })
        .unwrap();
    assert_eq!(
        emptied_version(&library, &work, &first).as_deref(),
        Some("v1")
    );
    sandbox.picture(&two);
    let second = add_manual(&library, &mut work, "v1", &two, &out).unwrap();
    assert_eq!(emptied_version(&library, &work, &second), None);
}
