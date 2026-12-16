//! 파일을 지우는 시험은 이 시험이 임시 폴더에 직접 만든 파일에만 한다.

use crate::comfy::check_loopback;
use crate::model::*;
use crate::profile::Profile;
use crate::results::*;
use crate::store::{Library, validate};
use crate::util::*;
use std::path::{Path, PathBuf};

struct Sandbox {
    base: PathBuf,
}

impl Sandbox {
    fn new(label: &str) -> Sandbox {
        let tail = u32::from_le_bytes(random_bytes::<4>().unwrap());
        let base = std::env::temp_dir().join(format!("prompt-atelier-test-{label}-{tail:08x}"));
        std::fs::create_dir_all(base.join("output").join("PromptStudio")).unwrap();
        Sandbox { base }
    }

    fn library(&self) -> Library {
        Library::new(self.base.join("studio"))
    }

    fn output(&self) -> PathBuf {
        self.base.join("output")
    }

    fn picture(&self, path: &Path, shade: u8) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let tail = random_bytes::<3>().unwrap();
        image::RgbImage::from_fn(320, 200, |x, y| {
            image::Rgb([shade, (x % 251) as u8 ^ tail[0], (y % 241) as u8 ^ tail[1]])
        })
        .save(path)
        .unwrap();
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        // 이 시험이 방금 만든 임시 폴더만 정리한다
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

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap()
        .to_path_buf()
}

/// 결과가 하나 붙은 작품을 만든다.
fn work_with_result(sandbox: &Sandbox, name: &str, file: &str) -> (Work, String, PathBuf) {
    let library = sandbox.library();
    let mut work = library.create(name).unwrap();
    library
        .edit_version(&mut work, "v1", |v| {
            v.positive_override = Some("a cat".into());
            Ok(())
        })
        .unwrap();
    let path = sandbox.output().join("PromptStudio").join(file);
    if !path.exists() {
        sandbox.picture(&path, 90);
    }
    let id = add_manual(&library, &mut work, "v1", &path, &sandbox.output()).unwrap();
    (work, id, path)
}

#[test]
fn sha256_in_pieces_matches_the_whole() {
    let mut hasher = Sha256::new().unwrap();
    for part in [b"a".as_slice(), b"", b"bc"] {
        hasher.update(part).unwrap();
    }
    assert_eq!(hasher.finish().unwrap(), sha256_bytes(b"abc").unwrap());
}

#[test]
fn sha256_matches_known_value() {
    assert_eq!(
        sha256_bytes(b"abc").unwrap(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn ids_and_time_have_the_expected_shape() {
    let id = new_id().unwrap();
    assert!(is_work_id(&id), "{id}");
    for bad in [
        "..",
        "20261130-090000-18CA70",
        "20261130-090000-18ca7",
        "../../etc",
        "20261130_090000-18ca70",
    ] {
        assert!(!is_work_id(bad), "{bad}");
    }
    let now = now_iso();
    assert_eq!(now.len(), 25, "{now}");
    assert!(random_seed().unwrap() < (1 << 53));
}

#[test]
fn only_loopback_addresses_are_accepted() {
    for good in [
        "http://127.0.0.1:8188",
        "http://localhost:11434/",
        "http://[::1]:8188",
    ] {
        assert!(check_loopback(good).is_ok(), "{good}");
    }
    for bad in [
        "https://127.0.0.1:8188",
        "http://192.168.0.5:8188",
        "http://127.0.0.1.example.com",
        "http://localhost@example.com",
        "http://example.com/127.0.0.1",
        "http://0.0.0.0:8188",
    ] {
        assert!(check_loopback(bad).is_err(), "{bad}");
    }
}

#[test]
fn relative_paths_cannot_escape() {
    assert!(check_relative(r"PromptStudio\a\b.png").is_ok());
    for bad in [
        "",
        r"..\x.png",
        r"a\..\..\x.png",
        r"C:\x.png",
        r"\x.png",
        "/x.png",
        "a/../../x",
        r"file.png:stream",
    ] {
        assert!(check_relative(bad).is_err(), "{bad}");
    }
}

#[test]
fn version_with_results_is_never_changed() {
    let sandbox = Sandbox::new("lock");
    let library = sandbox.library();
    let (mut work, _, _) = work_with_result(&sandbox, "잠금", "lock.png");
    let before = work.version("v1").unwrap().render();
    let target = library
        .edit_version(&mut work, "v1", |v| {
            v.positive_override = Some("a dog".into());
            Ok(())
        })
        .unwrap();
    assert_eq!(target, "v2");
    assert_eq!(work.version("v1").unwrap().render(), before);
    let child = work.version("v2").unwrap();
    assert_eq!(child.parent_id, None);
    assert_eq!(crate::history::note(child).from, Some(1));
    assert!(child.results.is_empty());
    // 결과가 없는 버전은 그 자리에서 고치고, 바뀐 것이 없으면 새 버전을 만들지 않는다
    assert_eq!(
        library
            .edit_version(&mut work, "v2", |v| {
                v.negative = "blur".into();
                Ok(())
            })
            .unwrap(),
        "v2"
    );
    assert_eq!(
        library.edit_version(&mut work, "v1", |_| Ok(())).unwrap(),
        "v1"
    );
    // 제목만 바꾸면 잠긴 버전에서도 새 버전이 생기지 않는다
    assert_eq!(
        library
            .edit_version(&mut work, "v1", |v| {
                v.title = "밤".into();
                Ok(())
            })
            .unwrap(),
        "v1"
    );
    assert_eq!(
        library.load(&work.id).unwrap().version("v1").unwrap().title,
        "밤"
    );
    assert_eq!(work.versions.len(), 2);
    // 평가는 잠긴 버전에도 남는다
    library
        .rate(&mut work, "v1", Some(4), Some("손이 어색함"))
        .unwrap();
    assert_eq!(
        library
            .load(&work.id)
            .unwrap()
            .version("v1")
            .unwrap()
            .rating,
        Some(4)
    );
    assert!(library.rate(&mut work, "v1", Some(9), None).is_err());
}

#[test]
fn blocks_render_like_the_format_document() {
    let sandbox = Sandbox::new("render");
    let library = sandbox.library();
    let mut work = library.create("블록").unwrap();
    library
        .edit_version(&mut work, "v1", |v| {
            v.blocks.subject.auto = "a tabby cat.".into();
            v.blocks.background.auto = "  snowy roofs ".into();
            v.blocks.style.auto = "photograph".into();
            v.blocks.style.edited = Some("pixel art".into());
            v.blocks.lighting.auto = "warm light".into();
            v.blocks.lighting.enabled = false;
            Ok(())
        })
        .unwrap();
    // 스타일/매체는 순서 설정과 상관없이 맨 앞이다
    assert_eq!(
        work.version("v1").unwrap().render(),
        "Pixel art. A tabby cat. Snowy roofs."
    );
}

#[test]
fn unknown_fields_survive_and_newer_files_are_refused() {
    let sandbox = Sandbox::new("compat");
    let library = sandbox.library();
    let work = library.create("호환").unwrap();
    let path = library.work_dir(&work.id).unwrap().join("work.json");
    let mut value: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    value["future_field"] = 7.into();
    value["versions"][0]["future_in_version"] = "keep".into();
    std::fs::write(&path, value.to_string()).unwrap();
    let mut loaded = library.load(&work.id).unwrap();
    library.save(&mut loaded).unwrap();
    let again: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(again["future_field"], 7);
    assert_eq!(again["versions"][0]["future_in_version"], "keep");
    value["schema_version"] = 2.into();
    std::fs::write(&path, value.to_string()).unwrap();
    assert!(library.load(&work.id).unwrap_err().is("error.work.newer"));
    // 깨진 파일 하나가 목록 전체를 막지 않는다
    library.create("정상").unwrap();
    let listing = library.list().unwrap();
    assert_eq!((listing.works.len(), listing.broken.len()), (1, 1));
}

#[test]
fn failed_save_keeps_the_previous_file() {
    let sandbox = Sandbox::new("atomic");
    let library = sandbox.library();
    let mut work = library.create("원자적 저장").unwrap();
    let path = library.work_dir(&work.id).unwrap().join("work.json");
    let before = std::fs::read(&path).unwrap();
    work.current_version_id = "v9".into();
    assert!(library.save(&mut work).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), before);
    let leftovers = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp")
        })
        .count();
    assert_eq!(leftovers, 0);
}

#[test]
fn thumbnails_are_made_and_ids_are_not_reused() {
    let sandbox = Sandbox::new("thumb");
    let library = sandbox.library();
    let (mut work, first, path) = work_with_result(&sandbox, "썸네일", "one.png");
    let thumb = library
        .thumb_dir(&work.id)
        .unwrap()
        .join(format!("{first}.jpg"));
    let size = image::image_dimensions(&thumb).unwrap();
    assert_eq!(size, (256, 160));
    unlink(&library, &mut work, &first).unwrap();
    assert!(path.is_file(), "연결 해제는 파일을 지우지 않는다");
    let second = add_manual(&library, &mut work, "v1", &path, &sandbox.output()).unwrap();
    assert_ne!(first, second);
    validate(&library.load(&work.id).unwrap()).unwrap();
}

#[test]
fn delete_goes_to_recycle_bin_and_comes_back() {
    let sandbox = Sandbox::new("trash");
    let library = sandbox.library();
    let (mut work, id, path) = work_with_result(&sandbox, "삭제와 복원", "delete-me.png");
    let hash = sha256_file(&path).unwrap();
    delete_result(&library, &mut work, &id, &sandbox.output(), false).unwrap();
    assert!(!path.exists());
    assert_eq!(
        library
            .load(&work.id)
            .unwrap()
            .results()
            .next()
            .unwrap()
            .status,
        Status::Trashed
    );
    assert!(delete_result(&library, &mut work, &id, &sandbox.output(), false).is_err());
    restore_result(&library, &mut work, &id).unwrap();
    assert_eq!(sha256_file(&path).unwrap(), hash);
    assert_eq!(work.results().next().unwrap().status, Status::Linked);
}

#[test]
fn changed_shared_and_external_files_are_protected() {
    let sandbox = Sandbox::new("protect");
    let library = sandbox.library();
    // 같은 이름의 다른 그림으로 바뀐 경우
    let (mut work, id, path) = work_with_result(&sandbox, "바뀐 파일", "changed.png");
    sandbox.picture(&path, 200);
    assert!(
        delete_result(&library, &mut work, &id, &sandbox.output(), false)
            .unwrap_err()
            .is("error.delete.changed")
    );
    assert!(path.is_file());
    assert_eq!(
        refresh(&library, &mut work, &sandbox.output()).unwrap(),
        vec![(id, Status::Missing)]
    );
    // 두 작품이 함께 쓰는 파일
    let (mut a, a_id, shared) = work_with_result(&sandbox, "공유 A", "shared.png");
    let (_b, _, _) = work_with_result(&sandbox, "공유 B", "shared.png");
    assert!(
        delete_result(&library, &mut a, &a_id, &sandbox.output(), false)
            .unwrap_err()
            .to_string()
            .contains("공유 B")
    );
    assert!(shared.is_file());
    // 다른 작품이 참고 그림으로 쓰는 파일
    let (mut c, c_id, analyzed) = work_with_result(&sandbox, "원본 작품", "analyzed.png");
    let mut reader = library.create("분석한 작품").unwrap();
    reader.references.push(crate::model::Reference {
        id: "ref1".into(),
        path: analyzed.to_string_lossy().into_owned(),
        sha256: crate::util::sha256_file(&analyzed).unwrap(),
        thumbnail: None,
        memo: String::new(),
        extra: Default::default(),
    });
    library.save(&mut reader).unwrap();
    assert!(
        delete_result(&library, &mut c, &c_id, &sandbox.output(), false)
            .unwrap_err()
            .to_string()
            .contains("분석한 작품")
    );
    assert!(analyzed.is_file());
    // 출력 폴더 밖의 그림
    let outside = sandbox.base.join("elsewhere").join("mine.png");
    sandbox.picture(&outside, 10);
    let external = add_manual(&library, &mut a, "v1", &outside, &sandbox.output()).unwrap();
    assert!(delete_result(&library, &mut a, &external, &sandbox.output(), true).is_err());
    assert!(outside.is_file());
}

#[test]
fn junction_inside_output_cannot_reach_outside() {
    let sandbox = Sandbox::new("junction");
    let secret = sandbox.base.join("outside").join("secret.png");
    sandbox.picture(&secret, 33);
    let link = sandbox.output().join("trap");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&link)
        .arg(secret.parent().unwrap())
        .output()
        .unwrap();
    assert!(made.status.success(), "junction을 만들지 못함");
    let error = resolve_inside(&sandbox.output(), r"trap\secret.png").unwrap_err();
    assert!(error.is("error.path.outside"), "{error}");
    // 정리할 때 링크만 먼저 없앤다 (대상은 남아야 한다)
    std::fs::remove_dir(&link).unwrap();
    assert!(secret.is_file());
}

#[test]
fn output_root_that_is_itself_a_junction_works() {
    let sandbox = Sandbox::new("rootlink");
    let real = sandbox.output();
    sandbox.picture(&real.join("PromptStudio").join("x.png"), 5);
    let alias = sandbox.base.join("alias");
    let made = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&alias)
        .arg(&real)
        .output()
        .unwrap();
    assert!(made.status.success());
    let found = resolve_inside(&alias, r"PromptStudio\x.png").unwrap();
    assert!(found.is_file());
    std::fs::remove_dir(&alias).unwrap();
}

#[test]
fn seeds_follow_the_mode() {
    let profile = Profile::load(&repo_root(), "krea2-basic").unwrap();
    let mut settings = profile.default_settings().unwrap();
    settings.batch_count = 3;
    settings.seed = 10;
    settings.seed_mode = SeedMode::Increment;
    assert_eq!(
        seeds(&settings, Some(99)).unwrap(),
        vec![10, 11, 12],
        "미리 보인 무작위 시드는 무작위일 때만 쓴다"
    );
    settings.seed_mode = SeedMode::Random;
    let drawn = seeds(&settings, Some(42)).unwrap();
    assert_eq!(drawn[0], 42);
    assert!(drawn[1] != 42 && drawn[1] != drawn[2]);
    assert_ne!(
        seeds(&settings, None).unwrap()[0],
        seeds(&settings, None).unwrap()[0]
    );
    settings.seed_mode = SeedMode::Fixed;
    assert_eq!(
        seeds(&settings, None).unwrap(),
        vec![10],
        "고정 시드는 몇 장을 청해도 한 장"
    );
    settings.batch_count = 0;
    assert!(seeds(&settings, None).is_err());
}

fn lora(name: &str, strength: f64, trigger: &str) -> Lora {
    Lora {
        name: name.into(),
        enabled: true,
        strength_model: strength,
        strength_clip: None,
        trigger: trigger.into(),
    }
}

#[test]
fn loras_are_chained_and_consumers_rewired() {
    for id in ["krea2-basic", "anima-basic", "sdxl-basic"] {
        let profile = Profile::load(&repo_root(), id).unwrap();
        let mut settings = profile.default_settings().unwrap();
        let mut off = lora("off.safetensors", 1.0, "never");
        off.enabled = false;
        settings.loras = vec![
            lora("a.safetensors", 0.8, "alpha"),
            off,
            lora("b.safetensors", 0.3, ""),
        ];
        let built = profile
            .build("a cat", "", &settings, 5, "PromptStudio/t")
            .unwrap();
        let graph = built.graph.as_object().unwrap();
        assert!(
            graph.contains_key("lora_2") && !graph.contains_key("lora_3"),
            "{id}"
        );
        assert_eq!(
            graph["lora_2"]["inputs"]["model"],
            serde_json::json!(["lora_1", 0]),
            "{id}"
        );
        assert_eq!(
            graph["sampler"]["inputs"]["model"],
            serde_json::json!(["lora_2", 0]),
            "{id}"
        );
        assert!(
            built
                .positive
                .starts_with(&format!("{}alpha, a cat", profile.prompt.positive_prefix)),
            "{}",
            built.positive
        );
        assert!(!built.positive.contains("never"));
        if id == "sdxl-basic" {
            assert_eq!(
                graph["clipskip"]["inputs"]["clip"],
                serde_json::json!(["lora_2", 1])
            );
            assert_eq!(
                graph["lora_1"]["inputs"]["clip"],
                serde_json::json!(["checkpoint", 1])
            );
            // VAE는 LoRA를 거치지 않는다
            assert_eq!(
                graph["decode"]["inputs"]["vae"],
                serde_json::json!(["checkpoint", 2])
            );
        }
        let plain = profile
            .build("a cat", "", &profile.default_settings().unwrap(), 5, "p")
            .unwrap();
        assert!(
            !plain
                .graph
                .as_object()
                .unwrap()
                .keys()
                .any(|k| k.starts_with("lora_"))
        );
    }
}

#[test]
fn profile_rules_are_enforced() {
    let krea = Profile::load(&repo_root(), "krea2-basic").unwrap();
    let chosen = crate::config::Config {
        default_aspect: "16:9".into(),
        ..Default::default()
    };
    let sized = krea.new_work_settings(&chosen).unwrap();
    assert_eq!(
        (sized.width, sized.height),
        (1376, 768),
        "옵션의 종횡비, 공식 표 우선"
    );
    assert_eq!(
        krea.new_work_settings(&Default::default()).unwrap(),
        krea.default_settings().unwrap()
    );
    let mut settings = krea.default_settings().unwrap();
    assert!(
        krea.build("a cat", "blurry", &settings, 1, "p").is_err(),
        "부정을 받지 않는 프로필"
    );
    assert!(krea.build("  ", "", &settings, 1, "p").is_err());
    settings.width = 1001;
    assert!(krea.build("a cat", "", &settings, 1, "p").is_err());
    assert!(Profile::load(&repo_root(), r"..\secret").is_err());
    let names: Vec<String> = [
        r"Krea 2\a",
        r"Krea 2\control\depth",
        r"SDXL\b",
        r"Krea 2x\c",
        "top",
    ]
    .map(String::from)
    .into();
    let usable: Vec<&String> = names.iter().filter(|n| krea.accepts_lora(n, "")).collect();
    assert_eq!(
        usable,
        vec![r"Krea 2\a"],
        "정보가 없으면 계열 폴더로 판단한다"
    );
    assert!(
        krea.accepts_lora(r"top", "Krea 2 Turbo"),
        "정보가 있으면 폴더와 상관없다"
    );
    assert!(
        !krea.accepts_lora(r"Krea 2\a", "Anima"),
        "폴더 안이어도 정보가 다르면 뺀다"
    );
    assert!(
        !krea.accepts_lora(r"Krea 2\control\depth", "Krea 2"),
        "전용 노드가 필요한 폴더"
    );
    assert!(krea.accepts_lora(r"Krea 2\a", "Unknown") && !krea.accepts_lora(r"top", "Unknown"));
    let sdxl = Profile::load(&repo_root(), "sdxl-basic").unwrap();
    for base_model in ["SDXL 1.0", "Illustrious", "Pony", "NoobAI"] {
        assert!(sdxl.accepts_lora(r"LCM\x", base_model), "{base_model}");
    }
    assert!(!sdxl.accepts_model(r"SDXL\x", "SD 1.5"));
}

/// 대기열은 비어 있고, 한 작업이 파일 하나를 남기고 끝났다고 답하는 가짜 ComfyUI.
fn fake_comfy(prompt_id: &'static str, filename: &'static str) -> String {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            let body = if first.contains("/queue") {
                serde_json::json!({"queue_running": [], "queue_pending": []})
            } else {
                serde_json::json!({prompt_id: {"status": {"status_str": "success"}, "outputs": {"save": {"images": [
                    {"type": "output", "subfolder": "PromptStudio", "filename": filename}]}}}})
            }
            .to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    address
}

#[test]
fn collecting_keeps_edits_made_while_waiting() {
    let sandbox = Sandbox::new("stale");
    let library = sandbox.library();
    let mut waiting_copy = library.create("기다리는 동안 수정").unwrap();
    library
        .edit_version(&mut waiting_copy, "v1", |v| {
            v.positive_override = Some("a cat".into());
            Ok(())
        })
        .unwrap();
    sandbox.picture(&sandbox.output().join("PromptStudio").join("late.png"), 120);
    let profile = Profile::load(&repo_root(), "krea2-basic").unwrap();
    let job = PendingJob {
        prompt_id: "abc-1".into(),
        version_id: "v1".into(),
        snapshot: Some(Snapshot {
            positive: "a cat".into(),
            negative: String::new(),
            settings: profile.default_settings().unwrap(),
            seed: 1,
            comfy_prompt_id: Some("abc-1".into()),
            graph: None,
        }),
        submitted_at: now_iso(),
        upscale: None,
        no_follow_up: false,
    };
    atomic_write(
        &library
            .work_dir(&waiting_copy.id)
            .unwrap()
            .join("pending.json"),
        &serde_json::to_vec(&[job]).unwrap(),
    )
    .unwrap();

    // 다른 곳에서 같은 작품을 고친다: 생성 중인 v1은 잠겨 있어 v2가 생기고, 메모도 바뀐다
    let mut other = library.load(&waiting_copy.id).unwrap();
    assert_eq!(
        library
            .edit_version(&mut other, "v1", |v| {
                v.positive_override = Some("a dog".into());
                Ok(())
            })
            .unwrap(),
        "v2"
    );
    other.memo = "기다리는 동안 적은 메모".into();
    library.save(&mut other).unwrap();

    let comfy = crate::comfy::Local::new(&fake_comfy("abc-1", "late.png")).unwrap();
    let report = collect(
        &library,
        &comfy,
        &mut waiting_copy,
        &sandbox.output(),
        || (),
    )
    .unwrap();
    assert_eq!(report.linked, vec!["r1".to_string()]);
    let saved = library.load(&waiting_copy.id).unwrap();
    assert_eq!(saved.memo, "기다리는 동안 적은 메모");
    assert_eq!(
        saved.version("v2").map(|v| v.render()).as_deref(),
        Some("a dog")
    );
    assert_eq!(saved.version("v1").unwrap().results.len(), 1);
    assert!(pending_jobs(&library, &saved.id).unwrap().is_empty());
}

fn waiting_job(prompt_id: &str, version_id: &str, no_follow_up: bool) -> PendingJob {
    PendingJob {
        prompt_id: prompt_id.into(),
        version_id: version_id.into(),
        snapshot: None,
        submitted_at: now_iso(),
        upscale: None,
        no_follow_up,
    }
}

fn write_jobs(library: &Library, work: &Work, jobs: &[PendingJob]) {
    atomic_write(
        &library.work_dir(&work.id).unwrap().join("pending.json"),
        &serde_json::to_vec(jobs).unwrap(),
    )
    .unwrap();
}

/// 작업 번호와 같은 이름의 파일을 만들었다고 답하는 ComfyUI. `slow`면 늦게 답한다
fn fake_comfy_for_any_job(slow: std::time::Duration) -> String {
    use std::io::{BufRead, BufReader, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 2 {
                line.clear();
            }
            std::thread::sleep(slow);
            let path = first.split(' ').nth(1).unwrap_or_default();
            let body = match path.strip_prefix("/history/") {
                Some(id) => serde_json::json!({id: {"status": {"status_str": "success"}, "outputs": {"save": {"images": [
                    {"type": "output", "subfolder": "PromptStudio", "filename": format!("{id}.png")}]}}}}),
                None => serde_json::json!({"queue_running": [], "queue_pending": []}),
            }
            .to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    address
}

#[test]
fn works_stay_usable_while_comfyui_answers_slowly() {
    let sandbox = Sandbox::new("slow");
    let library = sandbox.library();
    let mut work = library.create("느린 답").unwrap();
    sandbox.picture(&sandbox.output().join("PromptStudio").join("job-1.png"), 80);
    write_jobs(&library, &work, &[waiting_job("job-1", "v1", false)]);
    let comfy = crate::comfy::Local::new(&fake_comfy_for_any_job(
        std::time::Duration::from_millis(400),
    ))
    .unwrap();
    let lock = std::sync::Mutex::new(());
    std::thread::scope(|scope| {
        let collecting = scope.spawn(|| {
            collect(&library, &comfy, &mut work, &sandbox.output(), || {
                lock.lock().unwrap()
            })
            .unwrap()
        });
        let mut longest = std::time::Duration::ZERO;
        while !collecting.is_finished() {
            let asked = std::time::Instant::now();
            drop(lock.lock().unwrap());
            longest = longest.max(asked.elapsed());
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(collecting.join().unwrap().linked, ["r1"]);
        assert!(
            longest < std::time::Duration::from_millis(300),
            "답을 기다리는 동안 잠겨 있었다: {longest:?}"
        );
    });
}

#[test]
fn one_unreadable_result_does_not_hold_back_the_others() {
    let sandbox = Sandbox::new("unread");
    let library = sandbox.library();
    let mut work = library.create("없는 파일").unwrap();
    sandbox.picture(&sandbox.output().join("PromptStudio").join("good.png"), 80);
    write_jobs(
        &library,
        &work,
        &[
            waiting_job("gone", "v1", false),
            waiting_job("good", "v1", false),
            waiting_job("orphan", "v9", false),
        ],
    );
    sandbox.picture(
        &sandbox.output().join("PromptStudio").join("orphan.png"),
        81,
    );
    let comfy =
        crate::comfy::Local::new(&fake_comfy_for_any_job(std::time::Duration::ZERO)).unwrap();

    let report = collect(&library, &comfy, &mut work, &sandbox.output(), || ()).unwrap();
    assert_eq!(
        (report.linked.len(), report.waiting, report.failed.len()),
        (1, 1, 1),
        "테이크가 없는 작업만 실패로 끝낸다"
    );
    assert!(report.unread.unwrap().is("error.file.missing"));
    let left = pending_jobs(&library, &work.id).unwrap();
    assert_eq!(
        left.iter()
            .map(|j| j.prompt_id.as_str())
            .collect::<Vec<_>>(),
        ["gone"],
        "돌아올 수 있는 파일은 기다린다"
    );

    // 취소하면 더 기다리지 않는다
    assert_eq!(cancel_pending(&library, &comfy, &work.id).unwrap(), 0);
    let report = collect(&library, &comfy, &mut work, &sandbox.output(), || ()).unwrap();
    assert_eq!((report.waiting, report.failed.len()), (0, 1));
    assert!(pending_jobs(&library, &work.id).unwrap().is_empty());
}

#[test]
fn requests_comfy_no_longer_knows_are_forgotten() {
    let sandbox = Sandbox::new("forget");
    let library = sandbox.library();
    let work = library.create("남은 요청").unwrap();
    write_jobs(
        &library,
        &work,
        &[
            waiting_job("gone", "v1", false),
            waiting_job("kept", "v1", false),
        ],
    );
    forget_pending(&library, &work.id, &["gone".to_owned()]).unwrap();
    let left = pending_jobs(&library, &work.id).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].prompt_id, "kept");
}

#[test]
fn a_file_check_is_ignored_when_the_result_changed_meanwhile() {
    let sandbox = Sandbox::new("check");
    let (mut work, id, path) = work_with_result(&sandbox, "확인", "a.png");
    work.result_mut(&id).unwrap().status = Status::Missing;
    let checks = check_files(&work, &sandbox.output());
    work.result_mut(&id).unwrap().status = Status::Trashed;
    assert!(apply_checks(&mut work, &checks).is_empty());
    work.result_mut(&id).unwrap().status = Status::Missing;
    assert_eq!(
        apply_checks(&mut work, &checks),
        [(id.clone(), Status::Linked)]
    );

    std::fs::rename(&path, path.with_extension("moved")).unwrap();
    let checks = check_files(&work, &sandbox.output());
    assert_eq!(apply_checks(&mut work, &checks), [(id, Status::Missing)]);
}

#[test]
fn refreshing_the_list_notices_every_change() {
    let sandbox = Sandbox::new("shelf");
    let library = sandbox.library();
    let mut shelf = crate::store::Shelf::default();
    library.refresh(&mut shelf).unwrap();
    assert!(shelf.works.is_empty(), "작품 폴더가 아직 없어도 된다");
    let (mut a, b) = (library.create("가").unwrap(), library.create("나").unwrap());
    library.refresh(&mut shelf).unwrap();
    a.memo = "고침".into();
    library.save(&mut a).unwrap();
    std::fs::write(library.work_dir(&b.id).unwrap().join("work.json"), "{").unwrap();
    library.refresh(&mut shelf).unwrap();
    assert_eq!(
        (
            shelf.works.len(),
            shelf.works[0].memo.as_str(),
            shelf.broken.len()
        ),
        (1, "고침", 1)
    );
    std::fs::rename(library.work_dir(&a.id).unwrap(), sandbox.base.join("away")).unwrap();
    library.refresh(&mut shelf).unwrap();
    assert!(shelf.works.is_empty());
}

#[test]
fn only_preview_events_carry_a_picture() {
    use crate::progress::preview_image;
    assert_eq!(
        preview_image(&[0, 0, 0, 1, 0, 0, 0, 1, 9, 8]),
        Some(&[9u8, 8][..])
    );
    assert_eq!(preview_image(&[0, 0, 0, 3, 0, 0, 0, 1, 9]), None);
    assert_eq!(preview_image(&[0, 0, 0, 1]), None);
}

#[test]
fn base64_and_websocket_frames() {
    use crate::progress::*;

    for (input, expected) in [
        ("", ""),
        ("f", "Zg=="),
        ("fo", "Zm8="),
        ("foo", "Zm9v"),
        ("foobar", "Zm9vYmFy"),
    ] {
        assert_eq!(encode_base64(input.as_bytes()), expected);
    }
    // 짧은 조각과 16비트 길이 조각, 덜 온 조각
    let (finished, opcode, payload, used) =
        take_frame(&[0x81, 2, b'h', b'i', 0x89]).unwrap().unwrap();
    assert_eq!(
        (finished, opcode, payload.as_slice(), used),
        (true, 1, b"hi".as_slice(), 4)
    );
    let mut long = vec![0x82, 126, 0x01, 0x00];
    assert!(take_frame(&long).unwrap().is_none());
    long.extend([7u8; 256]);
    assert_eq!(take_frame(&long).unwrap().unwrap().2.len(), 256);
    assert!(
        take_frame(&[0x81, 0x82, 0, 0]).is_err(),
        "서버 조각은 가려져 있지 않아야 한다"
    );
    assert!(
        take_frame(&[0x81, 127, 0xff, 0, 0, 0, 0, 0, 0, 0]).is_err(),
        "터무니없는 길이는 거절"
    );
    let text =
        r#"{"type":"progress","data":{"value":3,"max":8,"prompt_id":"a-1","node":"sampler"}}"#;
    assert_eq!(
        parse_progress(text),
        Some(Progress {
            prompt_id: "a-1".into(),
            value: 3,
            max: 8,
            node: "sampler".into()
        })
    );
    assert_eq!(parse_progress(r#"{"type":"status","data":{}}"#), None);
}

#[test]
fn analysis_text_rules() {
    use crate::analysis::*;
    assert!(has_side_words("Her right hand holds a cup"));
    assert!(has_side_words("a mug, his left, resting"));
    assert!(!has_side_words(
        "on the right side of the image, there left"
    ));
    assert!(has_repetition(
        "the lamp is lit, the lamp is lit, the lamp is lit"
    ));
    assert!(!has_repetition("a red cup, a blue cup, a red cup"));
    assert!(parse_object("```json\n{\"a\": 1}\n```").is_some());
    assert!(parse_object("{\"a\": 1, \"b\"").is_none());
    assert_eq!(size_like(1024, 1024), (1024, 1024));
    let (w, h) = size_like(832, 1248);
    assert!(w % 16 == 0 && h % 16 == 0 && h > w);
}

#[test]
fn shipped_presets_split_lighting_from_style_and_never_fix_the_composition() {
    let entries = crate::styles::library(&repo_root());
    assert_eq!(entries.len(), 50);
    let mut with_lighting = 0;
    for entry in &entries {
        let blocks = &entry.style.blocks;
        assert!(
            blocks
                .get("style")
                .is_some_and(|b| !b.text.trim().is_empty()),
            "{}",
            entry.style.name
        );
        assert!(!blocks.contains_key("composition"), "{}", entry.style.name);
        with_lighting += usize::from(blocks.contains_key("lighting"));
    }
    assert!(with_lighting >= 40, "{with_lighting}");
    // 예전 파일에 구도가 있어도 불러올 때 구도는 건드리지 않는다
    let mut old = entries[0].style.clone();
    old.blocks.insert(
        "composition".into(),
        crate::styles::StyleText {
            text: "close-up".into(),
            enabled: true,
        },
    );
    let mut blocks = crate::model::Blocks::default();
    blocks.composition.auto = "wide shot".into();
    old.apply(&mut blocks);
    assert_eq!(blocks.composition.text(), "wide shot");
    assert!(!blocks.style.text().is_empty());
}

#[test]
fn style_preset_carries_no_subject_or_background() {
    use crate::model::Blocks;
    let mut blocks = Blocks::default();
    blocks.subject.auto = "a cat".into();
    blocks.background.auto = "a kitchen".into();
    blocks.style.auto = "watercolor".into();
    blocks.lighting.auto = "soft light".into();
    blocks.composition.auto = "close-up".into();
    let style = crate::styles::Style::from_blocks("수채", "source", &blocks).unwrap();
    assert_eq!(
        style.blocks.keys().map(String::as_str).collect::<Vec<_>>(),
        ["lighting", "style"]
    );
    let mut other = Blocks::default();
    other.subject.auto = "a dog".into();
    other.composition.auto = "wide shot".into();
    style.apply(&mut other);
    assert_eq!(other.subject.text(), "a dog");
    assert_eq!(other.composition.text(), "wide shot");
    assert_eq!(other.style.text(), "watercolor");
    assert_eq!(other.background.text(), "");
    blocks.style.auto.clear();
    assert!(crate::styles::Style::from_blocks("빈 화풍", "source", &blocks).is_err());
}

#[test]
fn switching_to_blocks_never_loses_text() {
    use crate::store::blank_version;
    // 새 작품: 통글만 있다
    let mut fresh = blank_version("v1", None, VersionOrigin::Manual, "now");
    fresh.positive_override = Some("a dog running on the beach".into());
    fresh.switch_to_blocks();
    assert_eq!(fresh.positive_override, None);
    assert_eq!(fresh.blocks.subject.text(), "a dog running on the beach");

    // 스타일을 불러와도 주제 글은 남는다
    let mut source = Blocks::default();
    source.style.auto = "watercolor".into();
    source.lighting.auto = "soft light".into();
    let style = crate::styles::Style::from_blocks("수채", "x", &source).unwrap();
    style.apply(&mut fresh.blocks);
    assert_eq!(
        fresh.render(),
        "Watercolor. Soft light. A dog running on the beach."
    );

    // 블록을 통글로 바꿨다가 그대로 돌아오면 블록이 그대로다
    let mut same = blank_version("v1", None, VersionOrigin::Manual, "now");
    same.blocks.subject.auto = "a cat".into();
    same.blocks.style.auto = "pixel art".into();
    same.positive_override = Some(same.render());
    same.switch_to_blocks();
    assert_eq!(same.blocks.subject.edited, None);
    assert_eq!(same.blocks.style.text(), "pixel art");

    // 통글에서 고친 뒤 돌아오면 고친 글이 남고, 분석 값은 지워지지 않는다
    same.positive_override = Some("a black cat, oil painting".into());
    same.switch_to_blocks();
    assert_eq!(same.blocks.subject.text(), "a black cat, oil painting");
    assert_eq!(same.blocks.style.text(), "");
    assert_eq!(same.blocks.style.auto, "pixel art");
}

#[test]
fn works_saved_under_the_old_name_still_open() {
    let sandbox = Sandbox::new("oldname");
    let library = sandbox.library();
    let work = library.create("예전 이름").unwrap();
    let path = library.work_dir(&work.id).unwrap().join("work.json");
    let text = std::fs::read_to_string(&path)
        .unwrap()
        .replace("prompt-atelier/work", "prompt-studio/work");
    std::fs::write(&path, text).unwrap();
    let mut loaded = library.load(&work.id).unwrap();
    library.save(&mut loaded).unwrap();
    assert!(
        std::fs::read_to_string(&path)
            .unwrap()
            .contains("prompt-atelier/work")
    );
}

#[test]
fn preview_and_submission_use_the_same_prompt() {
    let anima = Profile::load(&repo_root(), "anima-basic").unwrap();
    let mut settings = anima.default_settings().unwrap();
    let mut off = lora("off", 1.0, "never");
    off.enabled = false;
    settings.loras = vec![lora("a", 1.0, " alpha "), off, lora("b", 1.0, "")];
    let built = anima.build("a cat", "", &settings, 1, "p").unwrap();
    assert_eq!(
        built.positive,
        format!("{}a cat", anima.automatic_prefix(&settings.loras))
    );
    assert!(built.positive.ends_with("alpha, a cat") && !built.positive.contains("never"));
    assert_eq!(built.negative, anima.final_negative(""));
    assert_eq!(anima.final_negative("blur"), "blur");
    let krea = Profile::load(&repo_root(), "krea2-basic").unwrap();
    assert_eq!(krea.final_negative("blur"), "");
}

#[test]
fn style_follows_the_trigger_words_in_the_sent_prompt() {
    use crate::store::blank_version;
    let anima = Profile::load(&repo_root(), "anima-basic").unwrap();
    let mut settings = anima.default_settings().unwrap();
    settings.loras = vec![lora("a", 1.0, "alpha")];
    let mut version = blank_version("v1", None, VersionOrigin::Manual, "now");
    version.blocks.subject.auto = "a cat".into();
    version.blocks.style.auto = "watercolor".into();
    // 순서 설정을 어떻게 바꿔 두었어도 스타일은 호출어 바로 뒤다
    version.render_order = ["lighting", "style", "subject", "background", "composition"]
        .map(String::from)
        .to_vec();
    let sent = anima
        .build(&version.render(), "", &settings, 1, "p")
        .unwrap()
        .positive;
    assert!(sent.ends_with("alpha, Watercolor. A cat."), "{sent}");
    // 스타일을 끄면 나머지 블록만 간다
    version.blocks.style.enabled = false;
    assert!(version.render().starts_with("A cat."));
    // 조명/색감은 스타일 바로 뒤, 주제보다 앞이다. 순서 설정이 어떻든 같다
    version.blocks.style.enabled = true;
    version.blocks.lighting.auto = "soft pastel colors".into();
    assert_eq!(version.render(), "Watercolor. Soft pastel colors. A cat.");
    version.blocks.style.enabled = false;
    assert_eq!(version.render(), "Soft pastel colors. A cat.");
}

#[test]
fn json_copy_has_english_keys_in_sending_order() {
    use crate::store::blank_version;
    let mut version = blank_version("v1", None, VersionOrigin::Manual, "now");
    version.blocks.style.auto = "watercolor".into();
    version.blocks.subject.auto = "a \"quoted\" cat".into();
    version.blocks.background.auto = "눈 덮인 지붕".into();
    version.blocks.lighting.auto = "soft".into();
    version.blocks.lighting.enabled = false;
    let text = version.structured_json();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["subject_action"], "a \"quoted\" cat");
    assert!(value.get("lighting_color").is_none());
    let place = |key: &str| text.find(key).unwrap();
    assert!(
        place("style_medium") < place("subject_action")
            && place("subject_action") < place("background_mood")
    );
    assert!(has_hangul(&text) && !has_hangul("plain english"));
}

#[test]
fn tree_works_become_a_flat_list_with_a_backup() {
    let sandbox = Sandbox::new("flatten");
    let library = sandbox.library();
    let (mut work, _, _) = work_with_result(&sandbox, "트리", "tree.png");
    library
        .edit_version(&mut work, "v1", |v| {
            v.positive_override = Some("a dog".into());
            Ok(())
        })
        .unwrap();
    // 예전 형식처럼 만든다: 상위 버전 연결이 있고 마지막 번호와 기록은 없다
    let path = library.work_dir(&work.id).unwrap().join("work.json");
    let mut raw: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    raw["versions"][1]["parent_id"] = "v1".into();
    raw["versions"][1]
        .as_object_mut()
        .unwrap()
        .remove("history");
    raw["versions"][1]
        .as_object_mut()
        .unwrap()
        .remove("history_base");
    raw.as_object_mut().unwrap().remove("last_version_number");
    raw["updated_at"] = "2026-01-01T00:00:00+09:00".into();
    std::fs::write(&path, raw.to_string()).unwrap();
    let before = std::fs::read(&path).unwrap();

    assert_eq!(library.migrate_to_flat().unwrap(), 1);
    let backup = library
        .root
        .join("data")
        .join("backups")
        .join("before_flat_versions")
        .join(format!("{}.json", work.id));
    assert_eq!(std::fs::read(backup).unwrap(), before);
    let flat = library.load(&work.id).unwrap();
    assert!(flat.versions.iter().all(|v| v.parent_id.is_none()));
    assert_eq!(flat.updated_at, "2026-01-01T00:00:00+09:00");
    assert_eq!(
        crate::history::note(flat.version("v2").unwrap()).from,
        Some(1)
    );
    assert_eq!(flat.version("v1").unwrap().results.len(), 1);
    assert_eq!(crate::history::last_version_number(&flat), 2);
    assert_eq!(library.migrate_to_flat().unwrap(), 0, "두 번 바꾸지 않는다");
}

#[test]
fn removed_version_numbers_are_not_used_again() {
    let sandbox = Sandbox::new("numbers");
    let library = sandbox.library();
    let (mut work, _, _) = work_with_result(&sandbox, "번호", "numbers.png");
    assert_eq!(
        library
            .edit_version(&mut work, "v1", |v| {
                v.negative = "a".into();
                Ok(())
            })
            .unwrap(),
        "v2"
    );
    work.versions.retain(|v| v.id != "v2");
    work.current_version_id = "v1".into();
    library.save(&mut work).unwrap();
    assert_eq!(
        library
            .edit_version(&mut work, "v1", |v| {
                v.negative = "b".into();
                Ok(())
            })
            .unwrap(),
        "v3"
    );
}

/// 업스케일 흐름용 가짜 ComfyUI. 노드 정보는 정의 파일의 그래프에서 만들고, LoadImage 목록에는 다른 파일만 둔다.
fn fake_upscale_comfy(upscaler: crate::upscale::Upscaler, models_present: bool) -> String {
    use std::io::{BufRead, BufReader, Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut first = String::new();
            reader.read_line(&mut first).unwrap();
            let (mut line, mut length) = (String::new(), 0usize);
            while reader.read_line(&mut line).unwrap() > 2 {
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                line.clear();
            }
            reader.read_exact(&mut vec![0; length]).unwrap();
            let path = first
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            let done = |file: &str| {
                serde_json::json!({"status": {"status_str": "success"}, "outputs": {"save": {"images": [
                {"type": "output", "subfolder": "PromptStudio", "filename": file}]}}})
            };
            let body = if let Some(class) = path.strip_prefix("/object_info/") {
                let mut inputs = serde_json::Map::new();
                for node in upscaler.graph.values().filter(|n| n["class_type"] == class) {
                    for name in node["inputs"].as_object().unwrap().keys() {
                        let spec = if class == "LoadImage" {
                            serde_json::json!([["other.png"]])
                        } else if let Some(model) = upscaler
                            .models
                            .iter()
                            .find(|m| m.node == class && m.input == *name)
                        {
                            let list = if models_present {
                                vec![model.file.clone()]
                            } else {
                                Vec::new()
                            };
                            serde_json::json!([list])
                        } else {
                            serde_json::json!(["ANY"])
                        };
                        inputs.insert(name.clone(), spec);
                    }
                }
                serde_json::json!({class: {"input": {"required": inputs}}})
            } else if path == "/prompt" {
                serde_json::json!({"prompt_id": "up-1"})
            } else if path == "/queue" {
                serde_json::json!({"queue_running": [], "queue_pending": []})
            } else if path == "/history/abc-1" {
                serde_json::json!({"abc-1": done("made.png")})
            } else {
                serde_json::json!({"up-1": done("bigger.png")})
            }
            .to_string();
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
    });
    address
}

/// 업스케일을 켠 생성 작업 하나가 대기 중인 작품
fn work_waiting_for_upscale(sandbox: &Sandbox, no_follow_up: bool) -> Work {
    let library = sandbox.library();
    std::fs::create_dir_all(library.root.join("resources").join("upscalers")).unwrap();
    std::fs::copy(
        repo_root()
            .join("resources")
            .join("upscalers")
            .join("seedvr2.json"),
        library
            .root
            .join("resources")
            .join("upscalers")
            .join("seedvr2.json"),
    )
    .unwrap();
    let mut work = library.create("업스케일").unwrap();
    library
        .edit_version(&mut work, "v1", |v| {
            v.positive_override = Some("a cat".into());
            Ok(())
        })
        .unwrap();
    sandbox.picture(&sandbox.output().join("PromptStudio").join("made.png"), 60);
    sandbox.picture(
        &sandbox.output().join("PromptStudio").join("bigger.png"),
        61,
    );
    let mut settings = Profile::load(&repo_root(), "krea2-basic")
        .unwrap()
        .default_settings()
        .unwrap();
    settings.upscale = Some(Upscale {
        method: "seedvr2".into(),
        factor: 2.5,
    });
    let job = PendingJob {
        prompt_id: "abc-1".into(),
        version_id: "v1".into(),
        snapshot: Some(Snapshot {
            positive: "a cat".into(),
            negative: String::new(),
            settings,
            seed: 7,
            comfy_prompt_id: Some("abc-1".into()),
            graph: None,
        }),
        submitted_at: now_iso(),
        upscale: None,
        no_follow_up,
    };
    atomic_write(
        &library.work_dir(&work.id).unwrap().join("pending.json"),
        &serde_json::to_vec(&[job]).unwrap(),
    )
    .unwrap();
    work
}

#[test]
fn a_generation_with_upscale_is_followed_by_one_upscale_job() {
    let sandbox = Sandbox::new("upscale");
    let library = sandbox.library();
    let mut work = work_waiting_for_upscale(&sandbox, false);
    let definition = crate::upscale::Upscaler::load(&repo_root(), "seedvr2").unwrap();
    let comfy = crate::comfy::Local::new(&fake_upscale_comfy(definition, true)).unwrap();

    let first = collect(&library, &comfy, &mut work, &sandbox.output(), || ()).unwrap();
    assert_eq!(
        (first.linked.clone(), first.submitted.clone(), first.waiting),
        (vec!["r1".to_string()], vec!["up-1".to_string()], 1)
    );
    assert!(
        first.upscale_failed.is_empty(),
        "{:?}",
        first.upscale_failed
    );
    let jobs = pending_jobs(&library, &work.id).unwrap();
    let sent = jobs[0].upscale.as_ref().unwrap();
    assert_eq!(
        (jobs.len(), sent.from.as_str(), sent.factor),
        (1, "r1", 2.5)
    );
    assert_eq!(
        sent.graph["load"]["inputs"]["image"],
        "PromptStudio/made.png [output]"
    );

    // 업스케일 결과에는 이어서 다시 업스케일하지 않는다
    let second = collect(&library, &comfy, &mut work, &sandbox.output(), || ()).unwrap();
    assert_eq!(
        (
            second.linked.clone(),
            second.submitted.len(),
            second.waiting
        ),
        (vec!["r2".to_string()], 0, 0)
    );
    let saved = library.load(&work.id).unwrap();
    let bigger = &saved.version("v1").unwrap().results[1];
    assert_eq!(upscale_of(bigger), Some(("seedvr2", 2.5, "r1")));
    assert_eq!(
        bigger.snapshot.as_ref().map(|s| s.seed),
        Some(7),
        "생성 설정은 원본의 것"
    );
    assert!(upscale_of(&saved.version("v1").unwrap().results[0]).is_none());
    assert!(pending_jobs(&library, &work.id).unwrap().is_empty());
}

#[test]
fn missing_models_or_cancel_leave_the_original_alone() {
    for (cancelled, models_present, failures) in [(false, false, 1), (true, true, 0)] {
        let sandbox = Sandbox::new("upscale-skip");
        let library = sandbox.library();
        let mut work = work_waiting_for_upscale(&sandbox, cancelled);
        let definition = crate::upscale::Upscaler::load(&repo_root(), "seedvr2").unwrap();
        let comfy =
            crate::comfy::Local::new(&fake_upscale_comfy(definition, models_present)).unwrap();
        let report = collect(&library, &comfy, &mut work, &sandbox.output(), || ()).unwrap();
        assert_eq!(
            (
                report.linked.len(),
                report.submitted.len(),
                report.upscale_failed.len()
            ),
            (1, 0, failures)
        );
        assert!(pending_jobs(&library, &work.id).unwrap().is_empty());
    }
}

#[test]
fn analysis_over_a_whole_prompt_keeps_it_and_offers_the_values() {
    let mut version =
        crate::store::blank_version("v1", None, crate::model::VersionOrigin::Manual, "now");
    version.positive_override = Some("a dog from the picture".into());
    crate::analysis::offer_all(
        &mut version,
        &[("subject", "a cat"), ("background", "a beach")],
    );
    assert_eq!(version.positive_override, None);
    assert_eq!(version.blocks.subject.text(), "a dog from the picture");
    assert_eq!(version.blocks.background.text(), "");
    assert_eq!(version.blocks.background.auto, "a beach");
    assert!(version.blocks.background.edited.is_some());
}

#[test]
fn only_old_leftovers_of_interrupted_saves_are_cleared() {
    let sandbox = Sandbox::new("leftover");
    let folder = sandbox.base.join("data").join("works");
    std::fs::create_dir_all(&folder).unwrap();
    let make = |name: &str, old: bool| {
        let path = folder.join(name);
        let file = std::fs::File::create(&path).unwrap();
        let age = std::time::Duration::from_secs(if old { 7200 } else { 0 });
        file.set_modified(std::time::SystemTime::now() - age)
            .unwrap();
        path
    };
    let left = make(".work.json.0a1b2c3d.tmp", true);
    let writing = make(".work.json.0a1b2c3e.tmp", false);
    let others = [
        make("work.json", true),
        make("memo.tmp", true),
        make(".memo.tmp", true),
        make(".a.notahexx.tmp", true),
    ];
    clear_leftovers(&sandbox.base);
    assert!(!left.exists());
    assert!(writing.exists() && others.iter().all(|path| path.exists()));
}

#[test]
fn a_remembered_hash_follows_the_file() {
    let sandbox = Sandbox::new("known");
    let path = sandbox.base.join("a.bin");
    for (text, age) in [("one", 500), ("two", 400), ("six", 0), ("ten", 0)] {
        std::fs::write(&path, text).unwrap();
        let at = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(at)
            .unwrap();
        for _ in 0..2 {
            assert_eq!(
                sha256_known(&path).unwrap(),
                sha256_bytes(text.as_bytes()).unwrap()
            );
        }
    }
}

#[test]
fn every_family_saves_into_the_work_folder() {
    assert_eq!(
        crate::results::output_prefix("w1", "v2_ab"),
        "Atelier/w1/v2_ab"
    );
}

#[test]
fn the_krea_preset_takes_the_work_prefix() {
    let krea = Profile::load(&repo_root(), "krea2-basic").unwrap();
    let settings = krea.default_settings().unwrap();
    let prefix = crate::results::output_prefix("w", "v1_x");
    let built = krea.build("a cat", "", &settings, 1, &prefix).unwrap();
    let saved: Vec<_> = built
        .graph
        .as_object()
        .unwrap()
        .values()
        .filter(|node| node["class_type"] == "SaveImage")
        .map(|node| node["inputs"]["filename_prefix"].clone())
        .collect();
    assert_eq!(saved, vec![serde_json::json!(prefix)]);
}

#[test]
fn a_chosen_model_is_kept_in_the_settings_and_the_preset_file_stays() {
    let sandbox = Sandbox::new("preset-model");
    let folder = sandbox.base.join("resources").join("profiles");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(crate::paths::config(&sandbox.base)).unwrap();
    let file = folder.join("krea2-basic.json");
    std::fs::copy(
        repo_root().join("resources/profiles/krea2-basic.json"),
        &file,
    )
    .unwrap();
    let before = std::fs::read(&file).unwrap();
    let mut config = crate::config::Config::default();
    config
        .profile_models
        .insert("krea2-basic".into(), "Test\\chosen.safetensors".into());
    config.save(&sandbox.base).unwrap();
    let profile = Profile::load(&sandbox.base, "krea2-basic").unwrap();
    assert_eq!(
        profile.default_settings().unwrap().model,
        "Test\\chosen.safetensors"
    );
    assert_eq!(std::fs::read(&file).unwrap(), before);
}

#[test]
fn model_only_loras_use_a_loader_the_lora_manager_counts() {
    for id in ["krea2-basic", "anima-basic"] {
        let profile = Profile::load(&repo_root(), id).unwrap();
        let mut settings = profile.default_settings().unwrap();
        settings.loras = vec![crate::model::Lora {
            name: "a.safetensors".into(),
            strength_model: 0.7,
            strength_clip: None,
            enabled: true,
            trigger: String::new(),
        }];
        let built = profile.build("x", "", &settings, 1, "p").unwrap();
        let graph = built.graph.as_object().unwrap();
        let lora = &graph["lora_1"];
        assert_eq!(lora["class_type"], "LoraLoader", "{id}");
        assert_eq!(lora["inputs"]["strength_clip"], serde_json::json!(0.0));
        let clip_used = serde_json::json!(["lora_1", 1]);
        assert!(
            graph.values().all(|node| node["inputs"]
                .as_object()
                .is_none_or(|inputs| inputs.values().all(|v| *v != clip_used))),
            "{id}"
        );
    }
}

#[test]
fn modified_time_moves_only_when_pictures_change() {
    let sandbox = Sandbox::new("modified");
    let library = sandbox.library();
    let (mut work, result, _) = work_with_result(&sandbox, "w", "a.png");
    let old = "2000-01-01T00:00:00+09:00";
    work.updated_at = old.into();
    library.rewrite(&work).unwrap();
    work.favorite = true;
    work.memo = "note".into();
    work.tags.push("tag".into());
    library.save(&mut work).unwrap();
    assert_eq!(library.load(&work.id).unwrap().updated_at, old);
    crate::results::unlink(&library, &mut work, &result).unwrap();
    assert_ne!(library.load(&work.id).unwrap().updated_at, old);
}
