//! 생성 요청, 결과 연결, 휴지통 삭제와 복원.

use crate::catalog::Catalog;
use crate::comfy::{JobState, Local};
use crate::config::Config;
use crate::config::PreviewMode;
use crate::model::*;
use crate::profile::Profile;
use crate::store::Library;
use crate::upscale::{self, Upscaler};
use crate::util::{
    atomic_write, learn_hashes, now_iso, random_bytes, random_seed, sha256_file, sha256_known,
};
use crate::{Context, Result, fail};
use crate::{msg, t};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

const THUMB_SIDE: u32 = 256;

// ───────────── 경로 안전 ─────────────

/// 출력 폴더 기준 상대 경로는 평범한 이름의 나열만 허용한다.
pub fn check_relative(relative: &str) -> Result<()> {
    let path = Path::new(relative);
    let plain = !relative.is_empty()
        && !relative.contains(':')
        && !relative.starts_with(['\\', '/'])
        && path.components().all(|c| matches!(c, Component::Normal(_)));
    if !plain || relative.split(['\\', '/']).any(|part| part == "..") {
        return fail(msg!("error.path.escape", path = relative));
    }
    Ok(())
}

/// `\\?\E:\...` 형태를 보통의 경로로 바꾼다.
pub fn plain_path(path: &Path) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if !rest.starts_with("UNC\\") => PathBuf::from(rest),
        _ => path.to_path_buf(),
    }
}

/// 저장해 두는 경로. 절대 경로로만 만들고 정션과 링크는 풀지 않는다.
pub fn logical_path(path: &Path) -> PathBuf {
    plain_path(&std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

/// junction과 링크를 모두 푼 실제 경로가 출력 폴더 안에 있을 때만 돌려준다.
pub fn resolve_inside(output_root: &Path, relative: &str) -> Result<PathBuf> {
    check_relative(relative)?;
    let root = output_root
        .canonicalize()
        .context(msg!("error.output.open", path = output_root.display()))?;
    let full = root
        .join(relative)
        .canonicalize()
        .context(msg!("error.file.missing", path = relative))?;
    if !full.starts_with(&root) || full == root {
        return fail(msg!("error.path.outside", path = relative));
    }
    if !full.is_file() {
        return fail(msg!("error.path.not_file", path = relative));
    }
    Ok(plain_path(&full))
}

pub fn result_path(output_root: &Path, result: &ResultItem) -> PathBuf {
    match result.root {
        Root::ComfyuiOutput => output_root.join(&result.path),
        Root::External => PathBuf::from(&result.path),
    }
}

// ───────────── 썸네일 ─────────────

/// 줄인 그림(JPEG)과 원래 크기
fn thumbnail_of(source: &Path) -> Result<(Vec<u8>, (u32, u32))> {
    let mut reader = image::ImageReader::open(source)
        .context("error.image.open")?
        .with_guessed_format()
        .context("error.image.format")?;
    reader.limits(crate::util::picture_limits());
    let picture = reader
        .decode()
        .context(msg!("error.image.read", path = source.display()))?;
    let size = (picture.width(), picture.height());
    let small = picture.thumbnail(THUMB_SIDE, THUMB_SIDE).to_rgb8();
    let mut data = std::io::Cursor::new(Vec::new());
    small
        .write_to(&mut data, image::ImageFormat::Jpeg)
        .context("error.image.thumbnail")?;
    Ok((data.into_inner(), size))
}

pub fn make_thumbnail(source: &Path, destination: &Path) -> Result<(u32, u32)> {
    let (data, size) = thumbnail_of(source)?;
    atomic_write(destination, &data)?;
    Ok(size)
}

/// 그림 파일에서 읽은 것. 큰 그림은 읽는 데 오래 걸려 작품을 잠그기 전에 읽어 둔다
#[derive(Clone)]
pub struct PictureData {
    sha256: String,
    thumbnail: Vec<u8>,
    size: (u32, u32),
}

impl PictureData {
    pub fn read(full: &Path) -> Result<PictureData> {
        let sha256 = sha256_file(full)?;
        let (thumbnail, size) = thumbnail_of(full)?;
        Ok(PictureData {
            sha256,
            thumbnail,
            size,
        })
    }
}

/// 결과로 붙일 그림 파일
struct NewPicture {
    root: Root,
    path: String,
    data: PictureData,
}

impl NewPicture {
    fn into_result(
        self,
        library: &Library,
        work: &mut Work,
        source: ResultSource,
        snapshot: Option<Snapshot>,
    ) -> Result<ResultItem> {
        let id = work.next_result_id();
        let thumbnail = format!("{id}.jpg");
        atomic_write(
            &library.thumb_dir(&work.id)?.join(&thumbnail),
            &self.data.thumbnail,
        )?;
        Ok(ResultItem {
            id,
            source,
            root: self.root,
            path: self.path,
            sha256: self.data.sha256,
            thumbnail: Some(thumbnail),
            width: self.data.size.0,
            height: self.data.size.1,
            created_at: now_iso(),
            status: Status::Linked,
            snapshot,
            rating: None,
            memo: String::new(),
            adult: false,
            extra: Extra::new(),
        })
    }
}

// ───────────── 생성 ─────────────

/// 보냈지만 아직 연결하지 않은 작업. 프로그램이 꺼져도 다시 찾을 수 있게 파일로 남긴다.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingJob {
    pub prompt_id: String,
    pub version_id: String,
    /// 생성할 때 보낸 값. 업스케일 작업은 원본의 것을 물려받으며, 직접 추가한 이미지는 없다
    pub snapshot: Option<Snapshot>,
    pub submitted_at: String,
    /// 업스케일 작업이면 그 내용
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upscale: Option<UpscaleJob>,
    /// 취소할 때 이미 끝나 있던 작업. 결과는 연결하되 이어서 업스케일하지 않는다
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_follow_up: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpscaleJob {
    pub method: String,
    pub factor: f64,
    /// 원본 결과의 id
    pub from: String,
    pub graph: serde_json::Value,
}

/// 업스케일한 결과에 남긴 기록의 이름
pub const UPSCALE_KEY: &str = "upscale";

/// 업스케일한 결과면 (방식, 배율, 원본 id)
pub fn upscale_of(result: &ResultItem) -> Option<(&str, f64, &str)> {
    let note = result.extra.get(UPSCALE_KEY)?;
    Some((
        note["method"].as_str()?,
        note["factor"].as_f64()?,
        note["from"].as_str()?,
    ))
}

fn pending_path(library: &Library, work_id: &str) -> Result<PathBuf> {
    Ok(library.work_dir(work_id)?.join("pending.json"))
}

pub fn pending_jobs(library: &Library, work_id: &str) -> Result<Vec<PendingJob>> {
    let path = pending_path(library, work_id)?;
    if !path.exists() {
        return Ok(Vec::new());
    }
    serde_json::from_slice(&std::fs::read(&path).context("error.pending.read")?)
        .context("error.pending.broken")
}

fn write_pending(library: &Library, work_id: &str, jobs: &[PendingJob]) -> Result<()> {
    let path = pending_path(library, work_id)?;
    // ComfyUI에 묻는 동안 작품이 지워졌으면 폴더를 되살리지 않는다
    if path.parent().is_none_or(|folder| !folder.is_dir()) {
        return Ok(());
    }
    let data = serde_json::to_vec_pretty(jobs).context("error.pending.write")?;
    atomic_write(&path, &data)
}

fn add_pending(library: &Library, work_id: &str, job: PendingJob) -> Result<()> {
    let mut jobs = pending_jobs(library, work_id)?;
    jobs.push(job);
    write_pending(library, work_id, &jobs)
}

/// 출력 폴더 안에서 결과를 둘 자리. 계열과 상관없이 작품 폴더 하나에 모은다
pub(crate) fn output_prefix(work_id: &str, name: &str) -> String {
    format!("{}/{work_id}/{name}", crate::paths::OUTPUT_FOLDER)
}

/// 결과 하나의 업스케일을 대기열에 넣는다. 원본 파일은 건드리지 않고 새 파일이 생긴다.
pub fn submit_upscale(
    library: &Library,
    comfy: &Local,
    work: &Work,
    result_id: &str,
    wanted: &Upscale,
    output_root: &Path,
) -> Result<String> {
    let found = work
        .versions
        .iter()
        .find_map(|v| v.results.iter().find(|r| r.id == result_id).map(|r| (v, r)));
    let Some((version, result)) = found else {
        return fail(msg!("error.result.missing", id = result_id));
    };
    let upscaler = Upscaler::load(&library.root, &wanted.method)?;
    let (catalog, _) = Catalog::load(&library.root);
    let missing = upscaler.missing(|model| {
        comfy
            .choices(&model.node, &model.input)
            .is_ok_and(|list| catalog.resolve(&model.file, &list).is_some())
    });
    if let Some(model) = missing.first() {
        return fail(msg!("error.upscale.no_model", file = model.file));
    }
    let full = result_path(output_root, result);
    if result.status != Status::Linked || !full.is_file() {
        return fail(msg!("error.file.missing", path = full.display()));
    }
    // 출력 폴더의 이미지는 ComfyUI가 그 자리에서 읽는다. 밖의 이미지만 입력 폴더에 복사해 올린다
    let image = match result.root {
        Root::ComfyuiOutput => format!("{} [output]", result.path.replace('\\', "/")),
        Root::External => {
            let extension = full
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("png")
                .to_ascii_lowercase();
            let name = format!("{}.{extension}", result.sha256.get(..16).unwrap_or("image"));
            comfy.upload_image(
                &name,
                &std::fs::read(&full).context(msg!("error.file.missing", path = full.display()))?,
            )?
        }
    };
    let factor = upscale::snap(wanted.factor);
    let tag = u32::from_le_bytes(random_bytes::<4>()?);
    let name = format!("{}_up_{tag:08x}", version.id);
    let prefix = output_prefix(&work.id, &name);
    let mut graph = upscaler.build(&image, factor, &prefix)?;
    comfy.resolve_models(&mut graph, &catalog);
    let skip = upscaler
        .bindings
        .get("image")
        .and_then(|targets| targets.first())
        .map(|(n, i)| (n.as_str(), i.as_str()));
    comfy.check_graph_except(&graph, skip)?;
    let prompt_id = comfy.submit(&graph)?;
    add_pending(
        library,
        &work.id,
        PendingJob {
            prompt_id: prompt_id.clone(),
            version_id: version.id.clone(),
            snapshot: result.snapshot.clone(),
            submitted_at: now_iso(),
            upscale: Some(UpscaleJob {
                method: wanted.method.clone(),
                factor,
                from: result_id.to_owned(),
                graph,
            }),
            no_follow_up: false,
        },
    )?;
    Ok(prompt_id)
}

/// 이번 요청에서 장마다 쓸 시드. `first`는 화면에 미리 보여 준 무작위 시드로, 무작위일 때 첫 장에 쓴다.
/// 고정 시드는 몇 장을 청해도 한 장이다(같은 그림만 여러 장 나오므로).
pub fn seeds(settings: &Settings, first: Option<u64>) -> Result<Vec<u64>> {
    if !(1..=100).contains(&settings.batch_count) {
        return fail("error.generate.count");
    }
    if settings.seed_mode == SeedMode::Fixed {
        return Ok(vec![settings.seed]);
    }
    (0..u64::from(settings.batch_count))
        .map(|index| match settings.seed_mode {
            SeedMode::Fixed => Ok(settings.seed),
            SeedMode::Increment => Ok(settings.seed.wrapping_add(index)),
            SeedMode::Random => first.filter(|_| index == 0).map_or_else(random_seed, Ok),
        })
        .collect()
}

/// 버전의 글과 설정으로 생성 요청을 대기열에 넣는다.
/// `preview`는 중간 그림을 받아 보일 곳이 있을 때만 준다.
/// `skip`의 시드는 같은 글·설정으로 이미 만들었거나 만드는 중이라 건너뛴다.
#[allow(clippy::too_many_arguments)]
pub fn submit(
    library: &Library,
    comfy: &Local,
    work: &Work,
    version_id: &str,
    first_seed: Option<u64>,
    preview: Option<PreviewMode>,
    skip: &[u64],
    config: &Config,
) -> Result<Vec<String>> {
    let Some(version) = work.version(version_id) else {
        return fail(msg!("error.version.missing", id = version_id));
    };
    let Some(settings) = &version.settings else {
        return fail("error.generate.no_settings");
    };
    let profile = Profile::load(&library.root, &settings.profile)?;
    if profile.family != settings.family {
        return fail("error.generate.family");
    }
    let (catalog, _) = Catalog::load(&library.root);
    // 옮기지 못하면 아무것도 보내지 않는다
    let positive =
        crate::translate::english(&library.root, config, &version.render(), &mut |_, _| {})?;
    let negative =
        crate::translate::english(&library.root, config, &version.negative, &mut |_, _| {})?;
    let mut ids = Vec::new();
    for seed in seeds(settings, first_seed)?
        .into_iter()
        .filter(|seed| !skip.contains(seed))
    {
        // 파일 이름에 임의값을 넣는다. 완전히 같은 요청은 ComfyUI가 저장을 건너뛰기 때문이다.
        let tag = u32::from_le_bytes(random_bytes::<4>()?);
        let name = format!("{version_id}_{tag:08x}");
        let prefix = output_prefix(&work.id, &name);
        let mut built = profile.build(&positive, &negative, settings, seed, &prefix)?;
        comfy.resolve_models(&mut built.graph, &catalog);
        comfy.check_graph(&built.graph)?;
        let prompt_id = match preview {
            Some(mode) => comfy.submit_with_preview(&built.graph, mode.method(&profile.family))?,
            None => comfy.submit(&built.graph)?,
        };
        let mut used = settings.clone();
        used.seed = seed;
        add_pending(
            library,
            &work.id,
            PendingJob {
                prompt_id: prompt_id.clone(),
                version_id: version_id.to_owned(),
                snapshot: Some(Snapshot {
                    positive: built.positive,
                    negative: built.negative,
                    settings: used,
                    seed,
                    comfy_prompt_id: Some(prompt_id.clone()),
                    graph: Some(built.graph),
                }),
                submitted_at: now_iso(),
                upscale: None,
                no_follow_up: false,
            },
        )?;
        crate::stats::record_use(&library.root, settings);
        ids.push(prompt_id);
    }
    Ok(ids)
}

#[derive(Debug, Default)]
pub struct Collected {
    pub linked: Vec<String>,
    pub waiting: usize,
    pub failed: Vec<String>,
    /// ComfyUI가 기억하지 못하는 작업. 대기 목록에 남겨 두고 알린다.
    pub unknown: Vec<String>,
    /// 생성에 이어 새로 보낸 업스케일 작업
    pub submitted: Vec<String>,
    /// 이어서 업스케일을 보내지 못한 이유. 원본 결과는 이미 연결돼 있다
    pub upscale_failed: Vec<String>,
    /// 끝나서 대기 목록에서 뺀 생성(업스케일 제외)의 (요청 번호, 그때의 설정). LoRA Manager에 사용을 알린다
    pub generated: Vec<(String, crate::model::Settings)>,
    /// 끝났지만 그림 파일을 아직 읽지 못한 이유. 출력 폴더가 잠시 없을 수 있어 대기 목록에 남겨 두고 다시 해 본다
    pub unread: Option<crate::Error>,
}

/// 끝난 작업의 파일을 읽는다. 이미 붙인 파일은 건너뛴다.
fn finished_pictures(
    work: &Work,
    files: Vec<crate::comfy::OutputFile>,
    output_root: &Path,
) -> Result<Vec<NewPicture>> {
    let mut pictures = Vec::new();
    for file in files {
        let relative = if file.subfolder.is_empty() {
            file.filename
        } else {
            format!("{}\\{}", file.subfolder.replace('/', "\\"), file.filename)
        };
        if !work
            .results()
            .any(|r| r.path.eq_ignore_ascii_case(&relative))
        {
            let full = resolve_inside(output_root, &relative)?;
            pictures.push(NewPicture {
                root: Root::ComfyuiOutput,
                path: relative,
                data: PictureData::read(&full)?,
            });
        }
    }
    Ok(pictures)
}

/// 끝난 작업의 결과 파일을 작품의 버전에 연결한다. 몇 번을 불러도 같은 결과를 두 번 붙이지 않는다.
///
/// `hold`는 작품 파일을 고치는 동안만 잡는 자물쇠다. ComfyUI에 묻거나 큰 그림을 읽는 동안에는 잡지 않는다.
pub fn collect<Guard>(
    library: &Library,
    comfy: &Local,
    work: &mut Work,
    output_root: &Path,
    hold: impl Fn() -> Guard,
) -> Result<Collected> {
    let mut report = Collected::default();
    for job in pending_jobs(library, &work.id)? {
        match comfy.job_state(&job.prompt_id)? {
            JobState::Waiting => {
                report.waiting += 1;
                continue;
            }
            JobState::Unknown => {
                report.unknown.push(job.prompt_id.clone());
                continue;
            }
            JobState::Failed(reason) => {
                if let Some(upscale) = job
                    .upscale
                    .as_ref()
                    .filter(|_| crate::stats::out_of_memory(&reason))
                {
                    let source = work.results().find(|r| r.id == upscale.from);
                    if let Some(source) = source {
                        let (w, h) =
                            upscale::output_size(source.width, source.height, upscale.factor);
                        crate::stats::record_size(
                            &library.root,
                            &upscale.method,
                            f64::from(w) * f64::from(h) / 1e6,
                            false,
                        );
                    }
                }
                report.failed.push(reason);
            }
            JobState::Done(files) => {
                if files.is_empty() {
                    report.failed.push(t!("job.no_files"));
                }
                let pictures = match finished_pictures(work, files, output_root) {
                    Ok(pictures) => pictures,
                    // 취소까지 한 작업이면 더 기다리지 않는다
                    Err(error) if job.no_follow_up => {
                        report.failed.push(error.to_string());
                        Vec::new()
                    }
                    Err(error) => {
                        report.waiting += 1;
                        report.unread = Some(error);
                        continue;
                    }
                };
                let mut added = Vec::new();
                if !pictures.is_empty() {
                    let _guard = hold();
                    // 기다리는 동안 다른 곳에서 작품을 고쳤을 수 있다. 처음 읽은 내용으로 덮어쓰지 않는다.
                    *work = library.load(&work.id)?;
                    if work.version(&job.version_id).is_none() {
                        // 붙일 곳이 없어졌다. 그림 파일은 출력 폴더에 남는다
                        report
                            .failed
                            .push(msg!("error.version.link", id = job.version_id).to_string());
                    } else {
                        let known: Vec<String> =
                            work.results().map(|r| r.path.to_lowercase()).collect();
                        for picture in pictures
                            .into_iter()
                            .filter(|p| !known.contains(&p.path.to_lowercase()))
                        {
                            let mut item = picture.into_result(
                                library,
                                work,
                                ResultSource::GeneratedByTool,
                                job.snapshot.clone(),
                            )?;
                            if let Some(upscale) = &job.upscale {
                                let note = serde_json::json!({"method": upscale.method, "factor": upscale.factor, "from": upscale.from, "graph": upscale.graph});
                                item.extra.insert(UPSCALE_KEY.into(), note);
                                crate::stats::record_size(
                                    &library.root,
                                    &upscale.method,
                                    f64::from(item.width) * f64::from(item.height) / 1e6,
                                    true,
                                );
                            }
                            added.push(item.id.clone());
                            let version = work
                                .version_mut(&job.version_id)
                                .expect("위에서 확인한 버전");
                            crate::history::freeze(version);
                            version.results.push(item);
                        }
                        // 대기 목록에서 지우기 전에 작품을 먼저 저장한다
                        library.save(work)?;
                        report.linked.extend(added.iter().cloned());
                    }
                }
                if let (None, Some(snapshot)) = (&job.upscale, &job.snapshot) {
                    report
                        .generated
                        .push((job.prompt_id.clone(), snapshot.settings.clone()));
                }
                // 업스케일을 켜고 만든 이미지는 이어서 업스케일을 보낸다
                let follow = job
                    .snapshot
                    .as_ref()
                    .and_then(|s| s.settings.upscale.clone())
                    .filter(|_| job.upscale.is_none() && !job.no_follow_up);
                if let Some(wanted) = follow {
                    for result_id in added {
                        match submit_upscale(library, comfy, work, &result_id, &wanted, output_root)
                        {
                            Ok(prompt_id) => {
                                report.submitted.push(prompt_id);
                                report.waiting += 1;
                            }
                            Err(error) => report.upscale_failed.push(error.to_string()),
                        }
                    }
                }
            }
        }
        let remaining: Vec<PendingJob> = pending_jobs(library, &work.id)?
            .into_iter()
            .filter(|j| j.prompt_id != job.prompt_id)
            .collect();
        write_pending(library, &work.id, &remaining)?;
    }
    Ok(report)
}

/// 아직 끝나지 않은 작업을 취소하고 대기 목록에서 뺀다. 이미 끝난 작업은 남겨 결과를 연결하게 한다.
pub fn cancel_pending(library: &Library, comfy: &Local, work_id: &str) -> Result<usize> {
    let mut cancelled = Vec::new();
    let mut finished = Vec::new();
    for job in pending_jobs(library, work_id)? {
        if matches!(comfy.job_state(&job.prompt_id)?, JobState::Done(_)) {
            finished.push(job.prompt_id);
            continue;
        }
        comfy.cancel(&job.prompt_id)?;
        cancelled.push(job.prompt_id);
    }
    let mut remaining: Vec<PendingJob> = pending_jobs(library, work_id)?
        .into_iter()
        .filter(|j| !cancelled.contains(&j.prompt_id))
        .collect();
    // 취소를 눌렀으면 이미 끝난 것에 이어서 업스케일하지도 않는다
    for job in remaining
        .iter_mut()
        .filter(|j| finished.contains(&j.prompt_id))
    {
        job.no_follow_up = true;
    }
    write_pending(library, work_id, &remaining)?;
    Ok(cancelled.len())
}

/// ComfyUI에 흔적이 없는 요청을 대기 목록에서 뺀다. 결과를 받을 길이 없어 두면 켤 때마다 다시 알린다.
pub fn forget_pending(library: &Library, work_id: &str, prompt_ids: &[String]) -> Result<()> {
    let remaining: Vec<PendingJob> = pending_jobs(library, work_id)?
        .into_iter()
        .filter(|j| !prompt_ids.contains(&j.prompt_id))
        .collect();
    write_pending(library, work_id, &remaining)
}

/// 직접 고른 그림을 결과로 등록한다. 파일은 복사하지 않는다.
pub fn add_manual(
    library: &Library,
    work: &mut Work,
    version_id: &str,
    file: &Path,
    output_root: &Path,
) -> Result<String> {
    if work.version(version_id).is_none() {
        return fail(msg!("error.version.missing", id = version_id));
    }
    let full = file
        .canonicalize()
        .context(msg!("error.file.missing", path = file.display()))?;
    add_read(
        library,
        work,
        version_id,
        file,
        PictureData::read(&plain_path(&full))?,
        output_root,
    )
}

/// 미리 읽어 둔 그림을 결과로 등록한다.
pub fn add_read(
    library: &Library,
    work: &mut Work,
    version_id: &str,
    file: &Path,
    data: PictureData,
    output_root: &Path,
) -> Result<String> {
    if work.version(version_id).is_none() {
        return fail(msg!("error.version.missing", id = version_id));
    }
    let full = file
        .canonicalize()
        .context(msg!("error.file.missing", path = file.display()))?;
    let inside = output_root
        .canonicalize()
        .ok()
        .and_then(|root| full.strip_prefix(root).ok().map(Path::to_path_buf));
    let (root, path) = match inside {
        Some(relative) => (Root::ComfyuiOutput, relative.to_string_lossy().into_owned()),
        // 정션을 풀지 않은, 사용자가 가리킨 경로를 적는다
        None => (
            Root::External,
            logical_path(file).to_string_lossy().into_owned(),
        ),
    };
    let item = NewPicture { root, path, data }.into_result(
        library,
        work,
        ResultSource::AddedManually,
        None,
    )?;
    let id = item.id.clone();
    let version = work.version_mut(version_id).expect("위에서 확인한 버전");
    crate::history::freeze(version);
    version.results.push(item);
    library.save(work)?;
    Ok(id)
}

// ───────────── 확인, 연결 해제, 삭제, 복원 ─────────────

/// 결과의 그림 파일을 확인한 값
pub struct FileCheck {
    id: String,
    /// 확인할 때의 상태. 그 사이 지우거나 되돌렸으면 이 확인은 쓰지 않는다
    before: Status,
    present: bool,
}

/// 결과마다 그림 파일이 그대로 있는지 본다. 파일을 모두 읽으므로 화면 밖에서 부른다.
/// 다른 프로그램이 잡고 있어 읽지 못한 파일은 있는지 모르므로 뺀다.
pub fn check_files(work: &Work, output_root: &Path) -> Vec<FileCheck> {
    learn_hashes(
        &work
            .results()
            .map(|r| result_path(output_root, r))
            .collect::<Vec<_>>(),
    );
    work.results()
        .filter_map(|result| {
            let path = result_path(output_root, result);
            let present = path.is_file() && sha256_known(&path).ok()? == result.sha256;
            Some(FileCheck {
                id: result.id.clone(),
                before: result.status,
                present,
            })
        })
        .collect()
}

/// 탐색기에서 옮기거나 지운 파일을 "없음"으로, 돌아온 파일을 "연결됨"으로 표시한다. 저장하지는 않는다.
pub fn apply_checks(work: &mut Work, checks: &[FileCheck]) -> Vec<(String, Status)> {
    let mut changed = Vec::new();
    for check in checks {
        let next = match (check.before, check.present) {
            (Status::Linked, false) => Status::Missing,
            (Status::Missing | Status::Trashed, true) => Status::Linked,
            _ => continue,
        };
        if let Some(result) = work
            .result_mut(&check.id)
            .filter(|r| r.status == check.before)
        {
            result.status = next;
            changed.push((check.id.clone(), next));
        }
    }
    changed
}

pub fn refresh(
    library: &Library,
    work: &mut Work,
    output_root: &Path,
) -> Result<Vec<(String, Status)>> {
    let checks = check_files(work, output_root);
    let changed = apply_checks(work, &checks);
    if !changed.is_empty() {
        library.save(work)?;
    }
    Ok(changed)
}

/// 작품에서만 뺀다. 그림 파일은 건드리지 않는다.
pub fn unlink(library: &Library, work: &mut Work, result_id: &str) -> Result<()> {
    let before = work.results().count();
    for version in &mut work.versions {
        version.results.retain(|r| r.id != result_id);
    }
    if work.results().count() == before {
        return fail(msg!("error.result.missing", id = result_id));
    }
    if work.cover_result_id.as_deref() == Some(result_id) {
        work.cover_result_id = None;
    }
    library.save(work)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    }
}

/// 같은 파일을 쓰는 다른 곳. 다른 결과와, 다른 작품의 참고 그림.
fn other_users(
    library: &Library,
    work: &Work,
    result_id: &str,
    file: &Path,
    output_root: &Path,
) -> Result<Vec<String>> {
    let listing = library.list()?;
    if !listing.broken.is_empty() {
        return fail("error.delete.broken_work");
    }
    let results = listing
        .works
        .iter()
        .flat_map(|w| w.results().map(move |r| (w, r)))
        .filter(|(w, r)| !(w.id == work.id && r.id == result_id) && r.status != Status::Trashed)
        .filter(|(_, r)| same_file(&result_path(output_root, r), file))
        .map(|(w, r)| format!("{} ({} {})", w.name, w.id, r.id));
    let references = listing
        .works
        .iter()
        .filter(|w| w.id != work.id)
        .filter(|w| {
            w.references
                .iter()
                .any(|r| same_file(Path::new(&r.path), file))
        })
        .map(|w| t!("delete.used_as_source", name = w.name, id = w.id));
    Ok(results.chain(references).collect())
}

fn find_in_recycle_bin(original: &Path) -> Result<Vec<trash::TrashItem>> {
    let wanted = original.to_string_lossy().to_lowercase();
    let mut found: Vec<trash::TrashItem> = trash::os_limited::list()
        .context("error.trash.list")?
        .into_iter()
        .filter(|item| item.original_path().to_string_lossy().to_lowercase() == wanted)
        .collect();
    found.sort_by_key(|item| std::cmp::Reverse(item.time_deleted));
    Ok(found)
}

/// 결과 그림 파일을 휴지통으로 보낸다. 영구 삭제하는 경로는 없다.
pub fn delete_result(
    library: &Library,
    work: &mut Work,
    result_id: &str,
    output_root: &Path,
    allow_shared: bool,
) -> Result<()> {
    let Some(result) = work.results().find(|r| r.id == result_id).cloned() else {
        return fail(msg!("error.result.missing", id = result_id));
    };
    if result.root != Root::ComfyuiOutput {
        return fail("error.delete.outside");
    }
    if result.status == Status::Trashed {
        return fail("error.delete.already");
    }
    let full = resolve_inside(output_root, &result.path)?;
    if sha256_file(&full)? != result.sha256 {
        return fail("error.delete.changed");
    }
    let shared = other_users(library, work, result_id, &full, output_root)?;
    if !shared.is_empty() && !allow_shared {
        return fail(msg!("error.delete.shared", users = shared.join(", ")));
    }
    trash::delete(&full).context("error.trash.send")?;
    let in_bin = !find_in_recycle_bin(&full)?.is_empty();
    let slot = work.result_mut(result_id).expect("위에서 확인한 결과");
    slot.status = Status::Trashed;
    slot.extra.insert(
        "trashed_from".into(),
        full.to_string_lossy().into_owned().into(),
    );
    slot.extra.insert("trashed_at".into(), now_iso().into());
    library.save(work)?;
    if !in_bin {
        return fail("error.trash.not_found");
    }
    Ok(())
}

/// 휴지통의 같은 위치 파일 가운데 내용이 같은 것을 되돌린다.
pub fn restore_result(library: &Library, work: &mut Work, result_id: &str) -> Result<()> {
    let Some(result) = work.results().find(|r| r.id == result_id).cloned() else {
        return fail(msg!("error.result.missing", id = result_id));
    };
    if result.status != Status::Trashed {
        return fail("error.restore.not_trashed");
    }
    let Some(original) = result
        .extra
        .get("trashed_from")
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
    else {
        return fail("error.restore.no_origin");
    };
    if original.exists() {
        return fail("error.restore.occupied");
    }
    let candidates = find_in_recycle_bin(&original)?;
    if candidates.is_empty() {
        return fail("error.restore.gone");
    }
    // 내용이 같은 항목을 고른다. 휴지통 안 파일을 읽을 수 없으면 가장 최근 것을 되돌린 뒤 확인한다.
    let chosen = candidates
        .iter()
        .find(|item| sha256_file(Path::new(&item.id)).is_ok_and(|hash| hash == result.sha256))
        .unwrap_or(&candidates[0])
        .clone();
    trash::os_limited::restore_all([chosen]).context("error.restore.failed")?;
    if !original.is_file() {
        return fail("error.restore.missing");
    }
    if sha256_file(&original)? != result.sha256 {
        return fail("error.restore.changed");
    }
    let slot = work.result_mut(result_id).expect("위에서 확인한 결과");
    slot.status = Status::Linked;
    slot.extra.remove("trashed_from");
    slot.extra.remove("trashed_at");
    library.save(work)
}
