//! 화면이 멈추지 않도록 뒤에서 하는 일.
//!
//! 생성 담당 스레드 하나가 보내기, 진행률, 결과 연결, 취소를 모두 맡아 서로 겹치지 않게 한다.

use crate::app::{Modal, Screen};
use atelier_core::analysis;
use atelier_core::catalog::{Catalog, Entry};
use atelier_core::comfy::{Local, release_ollama};
use atelier_core::config::{AnalysisBackend, ComfyStart, Config};
use atelier_core::detect;
use atelier_core::download::{self, Phase};
use atelier_core::folders::comfy_output_dir;
use atelier_core::model::{Upscale, Work};
use atelier_core::model_info;
use atelier_core::progress::{Message, Progress, Socket, parse_progress};
use atelier_core::results;
use atelier_core::server::{self, Server};
use atelier_core::sound;
use atelier_core::store::Library;
use atelier_core::t;
use atelier_core::translate;
use atelier_core::upscale::{ModelFile, Upscaler};
use atelier_core::{civitai, credential};
use eframe::egui;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// 작품 파일을 읽고 고쳐 저장하는 동안 잡는 자물쇠. 화면과 생성 스레드가 함께 쓴다.
#[derive(Clone, Default)]
pub struct Lock(Arc<Mutex<()>>);

impl Lock {
    pub fn hold(&self) -> MutexGuard<'_, ()> {
        // 다른 스레드가 오류로 끝났어도 파일은 원자적으로 저장되므로 계속 쓴다
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub enum Command {
    /// `seed`는 화면에 미리 보여 준 무작위 시드
    Generate {
        work_id: String,
        version_id: String,
        seed: Option<u64>,
        /// 같은 글·설정으로 이미 만든 시드(건너뛴다)
        skip: Vec<u64>,
    },
    Upscale {
        work_id: String,
        result_id: String,
        wanted: Upscale,
    },
    Cancel {
        work_id: String,
    },
    Watch {
        work_id: String,
    },
    Configure(Box<Config>),
    /// 보낸 작업을 취소하고 ComfyUI를 끈다
    StopServer,
}

#[derive(Default, Clone)]
pub struct Lists {
    pub models: BTreeMap<String, Vec<String>>,
    pub loras: Vec<String>,
    pub samplers: Vec<String>,
    pub schedulers: Vec<String>,
    pub output_dir: Option<PathBuf>,
    /// 모델 종류마다 ComfyUI가 아는 파일. 읽지 못한 종류는 들어 있지 않다
    pub model_lists: BTreeMap<String, Vec<String>>,
    /// 업스케일 방식마다 ComfyUI에 없는 모델. 확인하지 못한 방식은 들어 있지 않다
    pub upscale_missing: BTreeMap<String, Vec<ModelFile>>,
    /// 이 PC의 그래픽·주 메모리
    pub capacity: atelier_core::stats::Capacity,
}

/// 화면과 거기 열린 작품
pub type Place = (Screen, Option<String>);

pub enum Event {
    /// 「파일 추가」의 복사가 끝났다(태그 모델의 이름)
    TaggerAdded(atelier_core::Result<String>),
    /// (CLI, 확인한 실행 파일 설정, 결과)
    CliLogin(
        atelier_core::cli_engine::Cli,
        String,
        atelier_core::cli_engine::Login,
    ),
    Submitted {
        work_id: String,
        prompt_ids: Vec<String>,
    },
    /// 보내기 전에 프롬프트를 번역하는 중인지
    Translating {
        work_id: String,
        on: bool,
    },
    Progress(Progress),
    /// 지금 실행 중인 작업의 중간 그림
    Preview {
        prompt_id: String,
        image: eframe::egui::ColorImage,
    },
    Changed {
        work_id: String,
        linked: usize,
    },
    Finished {
        work_id: String,
    },
    /// 작품을 열 때 시작한 그림 파일 확인
    FilesChecked {
        work_id: String,
        checks: Vec<results::FileCheck>,
    },
    /// 확인 창을 띄울 준비가 됐다. 그 사이 다른 화면으로 갔으면 띄우지 않는다
    Ask {
        place: Place,
        modal: Result<Box<Modal>, String>,
    },
    /// 작품들이나 (작품, 테이크) 하나를 지웠다
    Deleted {
        version: Option<(String, String)>,
        outcome: Result<atelier_core::delete::Report, String>,
    },
    Note(String),
    Problem(String),
    /// 윈도우 알림으로 알릴 일
    Notify(Box<crate::toast::Notice>),
    /// 윈도우 알림을 눌렀다: (작품, 테이크)를 연다
    NoticeClicked(String, Option<String>),
    Lists(Result<Lists, String>),
    AnalysisStage(String),
    /// 그림을 본 결과. 작품에는 앱이 잠금을 잡고 적용한다
    AnalysisDone {
        work_id: String,
        version_id: String,
        reading: Result<Box<analysis::PictureReading>, String>,
    },
    OllamaModels(Result<Vec<String>, String>),
    /// 이 프로그램이 켠 Ollama. 끝낼 때 함께 정리한다.
    OllamaStarted(std::process::Child),
    Ollama(atelier_core::ollama::Notice),
    Server(server::Notice),
    LinkFound(u64, Result<crate::link_ui::Found, String>),
    /// 업데이트 확인: 모델 번호 하나의 버전 목록
    UpdateChecked(
        u64,
        Result<Vec<atelier_core::model_updates::Version>, String>,
    ),
    /// 없는 LoRA를 CivitAI에서 찾은 결과: 모델 주소들과 못 찾은 수
    LorasFound(Vec<String>, usize),
    /// 폴더에 없는 모델 하나를 CivitAI에서 찾은 주소
    ModelFound(Option<String>),
    /// 내용이 같은 파일 묶음
    Duplicates(Result<Vec<Vec<PathBuf>>, String>),
    Download {
        id: String,
        serial: u64,
        event: DownloadEvent,
    },
    ComfyFound(Vec<detect::Install>, Option<PathBuf>),
    /// 모델 폴더를 읽은 결과
    Models(Vec<model_info::ModelFile>),
    /// CivitAI 정보를 받으며 함께 받은 모델 페이지의 버전 목록
    Versions(u64, Vec<atelier_core::model_updates::Version>),
    /// 모델 정보의 저장이나 조회가 끝났다. `edited`는 정보 편집 창에서 저장한 것
    ModelDone {
        path: PathBuf,
        edited: bool,
        result: Result<String, String>,
    },
}

/// 지우기 전에 파일을 모두 확인하므로 화면 밖에서 하고, 끝나면 확인 창을 띄운다.
pub fn prepare_ask(
    place: Place,
    report: Reporter,
    prepare: impl FnOnce() -> atelier_core::Result<Modal> + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let modal = prepare().map(Box::new).map_err(|e| e.to_string());
        report.send(Event::Ask { place, modal });
    })
}

/// 휴지통으로 보내는 일은 그림이 많으면 몇 초 걸린다.
pub fn delete(
    lock: Lock,
    report: Reporter,
    version: Option<(String, String)>,
    run: impl FnOnce() -> atelier_core::Result<atelier_core::delete::Report> + Send + 'static,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let outcome = {
            let _guard = lock.hold();
            run().map_err(|e| e.to_string())
        };
        report.send(Event::Deleted { version, outcome });
    })
}

/// 모델 하나에 하는 일
pub enum ModelJob {
    Save(model_info::Edit),
    /// 알림 없이 적는다. 뒤의 값은 예전 LoRA 메모를 옮겨 적었는지
    Quiet(model_info::Edit, bool),
    /// 예시 하나를 표지로
    Cover(String),
    /// 예시 하나의 성인 등급
    ExampleLevel(String, u32),
    Civitai,
    /// 예시 그림의 생성 정보만 받아 채운다(실패해도 알리지 않고 다음에 다시 한다)
    ExampleMeta,
    /// 고른 그림을 미리보기로
    Preview(PathBuf),
}

/// 결과 그림을 모두 읽어 보므로 큰 작품은 몇 초 걸린다.
pub fn check_files(work: Work, output_root: PathBuf, report: Reporter) {
    std::thread::spawn(move || {
        let checks = results::check_files(&work, &output_root);
        report.send(Event::FilesChecked {
            work_id: work.id,
            checks,
        });
    });
}

/// 모델 폴더를 읽고, 비어 있는 체크포인트 권장값을 계열 기본값으로 적는다
pub fn scan_models(program_root: PathBuf, model_root: PathBuf, report: Reporter) {
    std::thread::spawn(move || {
        let mut files = model_info::scan(&model_root);
        model_info::store_family_defaults(&program_root, &mut files);
        report.send(Event::Models(files));
    });
}

/// 정보 파일이 없는 큰 모델은 해시를 계산해야 하고, 조회는 접속하므로 화면 밖에서 한다.
pub fn run_model_job(root: PathBuf, file: model_info::ModelFile, job: ModelJob, report: Reporter) {
    std::thread::spawn(move || {
        let edited = matches!(job, ModelJob::Quiet(_, true));
        let result = match job {
            ModelJob::Save(edit) => {
                model_info::save(&root, &file, &edit).map(|()| t!("models.saved"))
            }
            ModelJob::Quiet(edit, _) => {
                model_info::save(&root, &file, &edit).map(|()| String::new())
            }
            ModelJob::ExampleMeta => {
                let _ = model_info::refresh_example_meta(&root, &file);
                Ok(String::new())
            }
            ModelJob::Cover(name) => {
                model_info::set_cover(&root, &file, &name).map(|()| String::new())
            }
            ModelJob::ExampleLevel(name, level) => {
                model_info::set_example_level(&root, &file, &name, level).map(|()| String::new())
            }
            ModelJob::Civitai => model_info::civitai_fetch(&root, &file).map(|got| {
                // 상세창 「버전」 칸이 모든 모델에 있게 버전 목록도 받는다. 못 받아도 정보 받기는 성공이다
                if got.found
                    && let Some(id) = model_info::load_info(&file.path).civitai_model_id
                    && let Ok(versions) = atelier_core::model_updates::fetch(id)
                {
                    report.send(Event::Versions(id, versions));
                }
                match (got.found, got.preview_saved) {
                    (false, _) => t!("models.civitai.not_found"),
                    (true, true) => t!("models.civitai.done_preview"),
                    (true, false) => t!("models.civitai.done"),
                }
            }),
            ModelJob::Preview(source) => model_info::set_preview_from(&root, &file, &source)
                .map(|_| t!("models.preview.saved")),
        };
        report.send(Event::ModelDone {
            path: file.path,
            edited,
            result: result.map_err(|e| e.to_string()),
        });
    });
}

#[derive(Clone)]
pub struct Reporter {
    send: Sender<Event>,
    ctx: egui::Context,
}

impl Reporter {
    pub fn new(ctx: egui::Context) -> (Reporter, Receiver<Event>) {
        let (send, receive) = channel();
        (Reporter { send, ctx }, receive)
    }

    pub fn wake(&self) {
        self.ctx.request_repaint();
    }

    pub fn send(&self, event: Event) {
        let _ = self.send.send(event);
        self.ctx.request_repaint();
    }
}

struct Generator {
    library: Library,
    config: Config,
    lock: Lock,
    report: Reporter,
    client_id: String,
    socket: Option<Socket>,
    watched: BTreeSet<String>,
    /// 마지막으로 진행을 알린 작업. 중간 그림에는 작업 번호가 없다
    running: String,
    last_problem: String,
    tracker: sound::Tracker,
    /// 윈도우 알림에 적을 작품별 결과
    notes: crate::notice::Notes,
    server: Server,
    /// ComfyUI가 켜지기를 기다리는 일 (작품, 할 일)
    waiting: Vec<(String, Task)>,
    /// 번역이 끝나기를 기다리는 일 (작품, 할 일)
    translating: Vec<(String, Task)>,
    /// 번역을 마친 작품과 결과
    translated: (Sender<Translated>, Receiver<Translated>),
}

/// 번역을 마친 작품과 결과
type Translated = (String, atelier_core::Result<()>, bool);

/// ComfyUI에 보내는 일
enum Task {
    Generate {
        version_id: String,
        seed: Option<u64>,
        skip: Vec<u64>,
    },
    Upscale {
        result_id: String,
        wanted: Upscale,
    },
}

impl Generator {
    fn comfy(&self) -> atelier_core::Result<Local> {
        Ok(Local::new(&self.config.comfy_url)?.with_client_id(self.client_id.clone()))
    }

    fn connect(&mut self) {
        if self.socket.is_none() {
            self.socket = Socket::connect(&self.config.comfy_url, &self.client_id).ok();
        }
    }

    fn handle(&mut self, command: Command) {
        crate::applog::action(match &command {
            Command::Generate { .. } => "generate",
            Command::Upscale { .. } => "upscale",
            Command::Cancel { .. } => "cancel",
            Command::Watch { .. } => "watch",
            Command::Configure(_) => "configure",
            Command::StopServer => "stop server",
        });
        match command {
            Command::Configure(config) => {
                self.config = *config;
                self.socket = None;
            }
            Command::Watch { work_id } => {
                self.watched.insert(work_id);
            }
            Command::Generate {
                work_id,
                version_id,
                seed,
                skip,
            } => self.request(
                work_id,
                Task::Generate {
                    version_id,
                    seed,
                    skip,
                },
            ),
            Command::Upscale {
                work_id,
                result_id,
                wanted,
            } => self.request(work_id, Task::Upscale { result_id, wanted }),
            Command::StopServer => {
                let queued = std::mem::take(&mut self.waiting);
                for (work_id, _) in queued
                    .into_iter()
                    .chain(std::mem::take(&mut self.translating))
                {
                    self.report.send(Event::Translating {
                        work_id: work_id.clone(),
                        on: false,
                    });
                    self.tracker.cancelled(&work_id);
                    self.notes.cancelled(&work_id);
                    if !self.watched.contains(&work_id) {
                        self.finish(work_id);
                    }
                }
                // 끄기 전에 이 프로그램이 보낸 작업을 취소해 두면 다음에 알 수 없는 작업이 남지 않는다
                if self.server.state().is_up() {
                    for work_id in self.watched.clone() {
                        self.cancel(work_id);
                    }
                }
                self.server.stop();
            }
            Command::Cancel { work_id } => {
                let before = self.waiting.len() + self.translating.len();
                self.waiting.retain(|(id, _)| *id != work_id);
                self.translating.retain(|(id, _)| *id != work_id);
                self.report.send(Event::Translating {
                    work_id: work_id.clone(),
                    on: false,
                });
                let left = self.waiting.len() + self.translating.len();
                // 아직 보내지 않은 것만 있으면 ComfyUI에 물을 것이 없다
                if left < before && !self.watched.contains(&work_id) {
                    self.tracker.cancelled(&work_id);
                    self.notes.cancelled(&work_id);
                    self.report
                        .send(Event::Note(t!("job.cancelled", count = before - left)));
                    self.finish(work_id);
                } else {
                    self.cancel(work_id);
                }
            }
        }
    }

    fn request(&mut self, work_id: String, task: Task) {
        self.tracker.started(&work_id);
        self.notes
            .started(&work_id, matches!(task, Task::Upscale { .. }));
        let state = self.server.state();
        if self.config.comfy_autostart == ComfyStart::OnGenerate && !state.is_up() {
            if state != server::State::Starting {
                self.server.start();
            }
            self.waiting.push((work_id, task));
            self.report.send(Event::Note(t!("job.waiting_server")));
        } else {
            self.submit(work_id, task);
        }
    }

    fn cancel(&mut self, work_id: String) {
        // 대기 목록은 이 스레드만 고치므로 ComfyUI의 답을 기다리는 동안 작품을 잠그지 않는다
        let outcome = self
            .comfy()
            .and_then(|comfy| results::cancel_pending(&self.library, &comfy, &work_id));
        match outcome {
            Ok(count) => {
                // 직접 취소한 일에는 소리를 내지 않는다
                self.tracker.cancelled(&work_id);
                self.notes.cancelled(&work_id);
                self.report
                    .send(Event::Note(t!("job.cancelled", count = count)));
            }
            Err(error) => self
                .report
                .send(Event::Problem(t!("job.cancel_failed", error = error))),
        }
        self.watched.insert(work_id);
    }

    /// 번역할 글이 남아 있으면 따로 번역하고 일을 맡아 둔다. 맡아 두었으면 `None`
    fn translate_first(&mut self, work_id: &str, task: Task) -> Option<Task> {
        let Task::Generate { version_id, .. } = &task else {
            return Some(task);
        };
        if !self.config.translate {
            return Some(task);
        }
        let texts: Vec<String> = self
            .load_work(work_id)
            .and_then(|work| {
                let version = work.version(version_id)?;
                Some(vec![version.render(), version.negative.clone()])
            })
            .unwrap_or_default();
        let root = self.library.root.clone();
        let texts: Vec<String> = texts
            .into_iter()
            .filter(|t| translate::needed(t) && translate::cached(&root, t).is_none())
            .collect();
        if texts.is_empty() {
            return Some(task);
        }
        self.report.send(Event::Translating {
            work_id: work_id.to_owned(),
            on: true,
        });
        self.translating.push((work_id.to_owned(), task));
        let (done, config) = (self.translated.0.clone(), self.config.clone());
        let work_id = work_id.to_owned();
        let report = self.report.clone();
        std::thread::spawn(move || {
            // 부정 프롬프트까지 옮길 때 같은 엔진의 실패를 두 번 알리지 않는다
            let mut told = Vec::new();
            let mut failed = |engine: AnalysisBackend, reason: &'static str| {
                if !told.contains(&engine) {
                    told.push(engine);
                    report.send(Event::Problem(t!(
                        "error.translate.engine",
                        engine = crate::engine_ui::engine_name(engine),
                        reason = atelier_core::i18n::text(reason, &[])
                    )));
                }
            };
            let outcome = texts.iter().try_for_each(|text| {
                translate::english(&root, &config, text, &mut failed).map(drop)
            });
            let _ = done.send((work_id, outcome, !told.is_empty()));
        });
        None
    }

    /// 번역이 끝난 일을 보낸다. 그 사이 취소한 것은 버린다
    fn release_translated(&mut self) {
        while let Ok((work_id, outcome, told)) = self.translated.1.try_recv() {
            let Some(at) = self.translating.iter().position(|(id, _)| *id == work_id) else {
                continue;
            };
            let (_, task) = self.translating.remove(at);
            self.report.send(Event::Translating {
                work_id: work_id.clone(),
                on: false,
            });
            match outcome {
                Ok(()) => self.submit(work_id, task),
                Err(error) => {
                    self.tracker.failed(&work_id);
                    self.notes.failed(&work_id, &error.to_string());
                    // 번역 실패는 엔진마다 이미 알렸으므로 그 알림을 덮지 않는다
                    if !told {
                        self.report
                            .send(Event::Problem(t!("job.start_failed", error = error)));
                    }
                    self.watched.insert(work_id);
                }
            }
        }
    }

    fn submit(&mut self, work_id: String, task: Task) {
        let Some(task) = self.translate_first(&work_id, task) else {
            return;
        };
        // 오래 쉰 연결은 끊겼을 수 있어 새로 잇는다
        self.socket = None;
        self.connect();
        let outcome = (|| -> atelier_core::Result<Vec<String>> {
            let comfy = self.comfy()?;
            for name in release_ollama(&self.config.ollama_url)? {
                self.report
                    .send(Event::Note(t!("job.ollama_released", name = name)));
            }
            let work = {
                let _guard = self.lock.hold();
                self.library.load(&work_id)?
            };
            match &task {
                Task::Generate {
                    version_id,
                    seed,
                    skip,
                } => results::submit(
                    &self.library,
                    &comfy,
                    &work,
                    version_id,
                    *seed,
                    Some(self.config.preview_mode),
                    skip,
                    &self.config,
                ),
                Task::Upscale { result_id, wanted } => results::submit_upscale(
                    &self.library,
                    &comfy,
                    &work,
                    result_id,
                    wanted,
                    &self.config.output_root,
                )
                .map(|id| vec![id]),
            }
        })();
        match outcome {
            Ok(prompt_ids) => self.report.send(Event::Submitted {
                work_id: work_id.clone(),
                prompt_ids,
            }),
            Err(error) => {
                self.tracker.failed(&work_id);
                self.notes.failed(&work_id, &error.to_string());
                let text = match task {
                    Task::Generate { .. } => t!("job.start_failed", error = error),
                    Task::Upscale { .. } => t!("job.upscale_start_failed", error = error),
                };
                self.report.send(Event::Problem(text));
            }
        }
        // 일부만 보내고 실패했어도 보낸 것은 지켜본다
        self.watched.insert(work_id);
    }

    /// 켜지기를 기다리던 생성을 보낸다. 켜지지 못했으면 알린다.
    fn release_waiting(&mut self) {
        let state = self.server.state();
        if self.waiting.is_empty() || !(state.is_up() || state == server::State::Off) {
            return;
        }
        for (work_id, task) in std::mem::take(&mut self.waiting) {
            if state.is_up() {
                self.submit(work_id, task);
            } else {
                self.tracker.failed(&work_id);
                self.notes.failed(&work_id, &t!("job.server_failed"));
                self.report.send(Event::Problem(t!("job.server_failed")));
                if !self.watched.contains(&work_id) {
                    self.finish(work_id);
                }
            }
        }
    }

    /// 작품 하나의 일이 끝났다. 지켜보는 일이 더 없으면 모아서 알린다.
    fn finish(&mut self, work_id: String) {
        self.notes.finished(&work_id);
        let idle = self.watched.is_empty();
        let moment = self.tracker.finished(&work_id, idle);
        if let Some(moment) = moment {
            self.ring(moment);
        }
        // 모두 끝났을 때 한 번 알린다. 알리지 않는 경우에도 모은 결과는 비운다
        if idle {
            let ended = self.notes.take_ended();
            if let Some(moment) = moment {
                self.notify(moment, ended);
            }
        }
        self.report.send(Event::Finished { work_id });
    }

    fn load_work(&self, work_id: &str) -> Option<atelier_core::model::Work> {
        let _guard = self.lock.hold();
        self.library.load(work_id).ok()
    }

    /// 모두 끝났을 때의 윈도우 알림. 띄울지(창이 앞에 있는지)는 화면이 정한다
    fn notify(&self, moment: sound::Moment, ended: Vec<(String, crate::notice::Job)>) {
        if !self.config.notify_generation {
            return;
        }
        if let Some(kind) = sound::choose(self.config.notify_when, moment)
            && let Some(notice) =
                crate::notice::generation(kind, ended, &self.config, &|id| self.load_work(id))
        {
            self.report.send(Event::Notify(Box::new(notice)));
        }
    }

    /// 「이미지 한 장마다」일 때 그림이 붙을 때마다의 윈도우 알림
    fn notify_image(&self, work_id: &str, ids: &[String]) {
        if self.config.notify_generation
            && sound::choose(self.config.notify_when, sound::Moment::ImageAdded).is_some()
        {
            let notice = crate::notice::image(work_id, ids, &self.config, self.load_work(work_id));
            self.report.send(Event::Notify(Box::new(notice)));
        }
    }

    fn ring(&self, moment: sound::Moment) {
        if self.config.sound_generation
            && let Some(kind) = sound::choose(self.config.sound_when, moment)
        {
            ring(&self.config, kind, &self.report);
        }
    }

    /// 끝난 작업을 연결한다. 연결에 문제가 있으면 `false`.
    fn collect_all(&mut self) -> bool {
        let comfy = match self.comfy() {
            Ok(comfy) => comfy,
            Err(error) => {
                self.report.send(Event::Problem(error.to_string()));
                for work_id in std::mem::take(&mut self.watched) {
                    self.tracker.failed(&work_id);
                    self.notes.failed(&work_id, &error.to_string());
                    self.finish(work_id);
                }
                return false;
            }
        };
        let mut healthy = true;
        for work_id in self.watched.clone() {
            let work = {
                let _guard = self.lock.hold();
                self.library.load(&work_id)
            };
            let outcome = work.and_then(|mut work| {
                results::collect(
                    &self.library,
                    &comfy,
                    &mut work,
                    &self.config.output_root,
                    || self.lock.hold(),
                )
            });
            match outcome {
                Ok(done) => {
                    match &done.unread {
                        None => self.last_problem.clear(),
                        Some(error) => {
                            healthy = false;
                            self.tell_check_problem(error);
                        }
                    }
                    if !done.failed.is_empty() {
                        self.tracker.failed(&work_id);
                    }
                    for reason in &done.failed {
                        self.notes.failed(&work_id, reason);
                        self.report
                            .send(Event::Problem(t!("job.failed", reason = reason)));
                    }
                    // LoRA Manager는 최근 몇 개의 실행만 기억하므로 끝나는 대로 알린다.
                    // 알리지 못한 것(LM이 없는 ComfyUI 등)은 이 앱의 횟수로만 남는다
                    if atelier_core::lora_manager::active().is_some() {
                        for (prompt_id, settings) in &done.generated {
                            if atelier_core::lora_manager::report_use(&comfy, prompt_id)
                                .unwrap_or(false)
                            {
                                atelier_core::stats::record_reported(&self.library.root, settings);
                            }
                        }
                    }
                    // 이어지는 업스케일은 연결 알림보다 먼저 알려야 진행 순번이 맞는다
                    if !done.submitted.is_empty() {
                        self.report.send(Event::Submitted {
                            work_id: work_id.clone(),
                            prompt_ids: done.submitted.clone(),
                        });
                    }
                    for reason in &done.upscale_failed {
                        self.tracker.failed(&work_id);
                        self.notes.failed(&work_id, reason);
                        self.report
                            .send(Event::Problem(t!("job.upscale_failed", error = reason)));
                    }
                    if !done.linked.is_empty() {
                        self.tracker.linked(&work_id, done.linked.len());
                        self.notes.linked(&work_id, &done.linked);
                        self.ring(sound::Moment::ImageAdded);
                        self.notify_image(&work_id, &done.linked);
                        self.report.send(Event::Changed {
                            work_id: work_id.clone(),
                            linked: done.linked.len(),
                        });
                    }
                    if !done.unknown.is_empty() {
                        // 지난 일을 치우는 것이라 실패 소리를 내지 않는다
                        let name = self
                            .library
                            .load(&work_id)
                            .map(|w| w.name)
                            .unwrap_or_else(|_| work_id.clone());
                        let told = t!("job.unknown", name = name, count = done.unknown.len());
                        match results::forget_pending(&self.library, &work_id, &done.unknown) {
                            Ok(()) => self.report.send(Event::Note(told)),
                            Err(error) => self.report.send(Event::Problem(error.to_string())),
                        }
                    }
                    if done.waiting == 0 {
                        self.watched.remove(&work_id);
                        self.finish(work_id);
                    }
                }
                Err(error) => {
                    // 작품이 지워졌으면 더 지켜보지 않는다
                    if self.library.work_dir(&work_id).is_ok_and(|d| !d.exists()) {
                        self.watched.remove(&work_id);
                        self.tracker.cancelled(&work_id);
                        self.notes.cancelled(&work_id);
                        self.finish(work_id);
                        continue;
                    }
                    healthy = false;
                    self.tell_check_problem(&error);
                }
            }
        }
        healthy
    }

    /// 되풀이해 확인하는 동안 같은 문제는 한 번만 알린다.
    fn tell_check_problem(&mut self, error: &atelier_core::Error) {
        if self.last_problem != error.to_string() {
            self.last_problem = error.to_string();
            self.report
                .send(Event::Problem(t!("job.check_failed", error = error)));
        }
    }

    fn run(mut self, commands: Receiver<Command>) {
        let mut next_check = Instant::now();
        loop {
            self.release_waiting();
            self.release_translated();
            if self.watched.is_empty() && self.waiting.is_empty() && self.translating.is_empty() {
                match commands.recv() {
                    Ok(command) => self.handle(command),
                    Err(_) => return,
                }
                next_check = Instant::now();
                continue;
            }
            match commands.try_recv() {
                Ok(command) => {
                    self.handle(command);
                    continue;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => return,
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
            if Instant::now() >= next_check {
                let healthy = self.collect_all();
                next_check = Instant::now() + Duration::from_secs(if healthy { 1 } else { 5 });
                if healthy && !self.watched.is_empty() {
                    self.connect();
                }
            }
            match self.socket.as_mut().map(Socket::next_message) {
                Some(Ok(Some(Message::Text(text)))) => {
                    if let Some(progress) = parse_progress(&text) {
                        self.running.clone_from(&progress.prompt_id);
                        self.report.send(Event::Progress(progress));
                    }
                }
                Some(Ok(Some(Message::Preview(bytes)))) => {
                    // 못 읽는 그림은 다음 것을 기다린다
                    if let Some(picture) =
                        crate::images::safely(|| image::load_from_memory(&bytes).ok())
                    {
                        let picture = picture.to_rgba8();
                        let size = [picture.width() as usize, picture.height() as usize];
                        let image = eframe::egui::ColorImage::from_rgba_unmultiplied(
                            size,
                            picture.as_raw(),
                        );
                        self.report.send(Event::Preview {
                            prompt_id: self.running.clone(),
                            image,
                        });
                    }
                }
                Some(Ok(None)) => {}
                Some(Err(_)) => self.socket = None,
                None => match commands.recv_timeout(Duration::from_millis(300)) {
                    Ok(command) => self.handle(command),
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            }
        }
    }
}

fn ring(config: &Config, kind: sound::Kind, report: &Reporter) {
    if let Err(error) = sound::play(config, kind) {
        report.send(Event::Problem(error.to_string()));
    }
}

pub fn start_generator(
    library: Library,
    config: Config,
    lock: Lock,
    report: Reporter,
    server: Server,
) -> Sender<Command> {
    let (send, receive) = channel();
    let client_id = format!(
        "prompt-atelier-{}",
        atelier_core::util::random_seed().unwrap_or(1)
    );
    let generator = Generator {
        library,
        config,
        lock,
        report,
        client_id,
        socket: None,
        watched: BTreeSet::new(),
        running: String::new(),
        last_problem: String::new(),
        tracker: Default::default(),
        notes: Default::default(),
        server,
        waiting: Vec::new(),
        translating: Vec::new(),
        translated: channel(),
    };
    std::thread::spawn(move || generator.run(receive));
    send
}

#[derive(Clone)]
pub enum DownloadTask {
    File(Box<Entry>, PathBuf),
    Ollama(String, Box<Config>),
    /// Hugging Face 링크로 받는 파일. 다 받으면 계열을 적은 정보 파일을 만든다
    Hf {
        url: String,
        file: atelier_core::huggingface::File,
        place: atelier_core::huggingface::Place,
        config: Box<Config>,
    },
    /// CivitAI 링크로 받는 파일. 다 받으면 정보도 채운다
    Civitai {
        version: Box<atelier_core::civitai::Version>,
        config: Box<Config>,
        root: PathBuf,
    },
}

pub struct DownloadJob {
    pub id: String,
    pub serial: u64,
    pub task: DownloadTask,
    pub cancel: Arc<AtomicBool>,
}

pub enum DownloadEvent {
    Progress(Phase, u64),
    /// 파일은 받았지만 모델 정보를 채우지 못했다
    NoInfo(String),
    /// 다 받았으면 `true`, 취소했으면 `false`
    Finished(Result<bool, String>),
}

/// 한 번에 하나씩 받는다. 창이 숨어 있어도 계속한다.
pub fn start_downloader(report: Reporter) -> Sender<DownloadJob> {
    let (send, receive) = channel::<DownloadJob>();
    std::thread::spawn(move || {
        for job in receive {
            let tell = |event| {
                report.send(Event::Download {
                    id: job.id.clone(),
                    serial: job.serial,
                    event,
                })
            };
            if job.cancel.load(Ordering::SeqCst) {
                tell(DownloadEvent::Finished(Ok(false)));
                continue;
            }
            // 화면을 너무 자주 깨우지 않게 알린다
            let mut told = (Instant::now() - Duration::from_secs(1), None);
            let mut progress = |phase: Phase, done: u64| {
                if told.1 != Some(phase) || told.0.elapsed() >= Duration::from_millis(250) {
                    told = (Instant::now(), Some(phase));
                    tell(DownloadEvent::Progress(phase, done));
                }
            };
            progress(Phase::Downloading, 0);
            let outcome: atelier_core::Result<bool> = match &job.task {
                DownloadTask::File(entry, destination) => {
                    download::fetch(entry, destination, &job.cancel, &mut progress)
                        .map(|outcome| outcome == download::Outcome::Done)
                }
                DownloadTask::Ollama(model, config) => (|| {
                    if let Some(child) = atelier_core::ollama::ensure(config)? {
                        report.send(Event::OllamaStarted(child));
                    }
                    analysis::pull_model(config, model, &job.cancel, &mut |done| {
                        progress(Phase::Downloading, done)
                    })
                })(),
                DownloadTask::Hf {
                    url,
                    file,
                    place,
                    config,
                } => (|| {
                    let token = credential::read(credential::HF_TOKEN);
                    let done = download::fetch_hf(
                        url,
                        file,
                        &place.destination(config, file),
                        token.as_deref(),
                        &job.cancel,
                        &mut progress,
                    )? == download::Outcome::Done;
                    if done
                        && let Err(error) =
                            atelier_core::huggingface::describe(config, *place, file)
                    {
                        report.send(Event::Download {
                            id: job.id.clone(),
                            serial: job.serial,
                            event: DownloadEvent::NoInfo(error.to_string()),
                        });
                    }
                    Ok(done)
                })(),
                DownloadTask::Civitai {
                    version,
                    config,
                    root,
                } => (|| {
                    let Some(file) = &version.download else {
                        return Ok(false);
                    };
                    let key = credential::read(credential::CIVITAI_KEY);
                    let done = download::fetch_civitai(
                        file,
                        &file.destination(config),
                        key.as_deref(),
                        &job.cancel,
                        &mut progress,
                    )? == download::Outcome::Done;
                    if done && let Err(error) = civitai::describe(root, config, version) {
                        report.send(Event::Download {
                            id: job.id.clone(),
                            serial: job.serial,
                            event: DownloadEvent::NoInfo(error.to_string()),
                        });
                    }
                    Ok(done)
                })(),
            };
            tell(DownloadEvent::Finished(outcome.map_err(|e| e.to_string())));
        }
    });
    send
}

/// 붙여 넣은 링크 하나의 정보를 묻는다
pub fn link_lookup(source: crate::link_ui::Source, serial: u64, report: Reporter) {
    use crate::link_ui::{Found, Source};
    std::thread::spawn(move || {
        let found = match source {
            Source::Civitai(link) => civitai::lookup(link).map(Found::Civitai),
            Source::Hf(link) => {
                let token = credential::read(credential::HF_TOKEN);
                atelier_core::huggingface::lookup(&link, token.as_deref()).map(Found::Hf)
            }
        };
        report.send(Event::LinkFound(serial, found.map_err(|e| e.to_string())));
    });
}

pub fn find_comfy(url: String, report: Reporter) {
    std::thread::spawn(move || {
        report.send(Event::ComfyFound(
            detect::find(&url),
            detect::desktop_folder(),
        ))
    });
}

/// 내려받는 종류의 목록을 알려 주는 ComfyUI 노드
const KIND_NODES: [(&str, &str, &str); 5] = [
    ("diffusion_models", "UNETLoader", "unet_name"),
    ("checkpoints", "CheckpointLoaderSimple", "ckpt_name"),
    ("text_encoders", "CLIPLoader", "clip_name"),
    ("vae", "VAELoader", "vae_name"),
    ("upscale_models", "UpscaleModelLoader", "model_name"),
];

/// 모델·LoRA·샘플러 목록과 ComfyUI의 출력 폴더를 읽는다.
pub fn fetch_lists(
    config: Config,
    model_sources: Vec<(String, String, String)>,
    upscalers: Vec<Upscaler>,
    catalog: Catalog,
    report: Reporter,
) {
    std::thread::spawn(move || {
        let outcome = (|| -> atelier_core::Result<Lists> {
            let comfy = Local::new(&config.comfy_url)?;
            let mut lists = Lists {
                loras: comfy.choices("LoraLoaderModelOnly", "lora_name")?,
                samplers: comfy.choices("KSampler", "sampler_name")?,
                schedulers: comfy.choices("KSampler", "scheduler")?,
                output_dir: comfy_output_dir(&comfy)?,
                capacity: comfy
                    .get("/system_stats")
                    .map(|s| atelier_core::stats::Capacity::read(&s))
                    .unwrap_or_default(),
                ..Lists::default()
            };
            for (profile, node, input) in model_sources {
                lists.models.insert(profile, comfy.choices(&node, &input)?);
            }
            for upscaler in upscalers {
                // 노드가 없는 ComfyUI에서도 다른 목록은 읽어야 한다. 그 모델은 없는 것으로 본다
                let missing = upscaler.missing(|m| {
                    comfy
                        .choices(&m.node, &m.input)
                        .is_ok_and(|list| catalog.resolve(&m.file, &list).is_some())
                });
                lists.upscale_missing.insert(upscaler.id.clone(), missing);
            }
            for (kind, node, input) in KIND_NODES {
                if let Ok(list) = comfy.choices(node, input) {
                    lists.model_lists.insert(kind.to_owned(), list);
                }
            }
            Ok(lists)
        })();
        report.send(Event::Lists(outcome.map_err(|e| e.to_string())));
    });
}

pub fn fetch_ollama_models(config: Config, report: Reporter) {
    std::thread::spawn(move || {
        let outcome = (|| -> atelier_core::Result<Vec<String>> {
            if let Some(child) = atelier_core::ollama::ensure(&config)? {
                report.send(Event::OllamaStarted(child));
            }
            analysis::installed_models(&config)
        })();
        report.send(Event::OllamaModels(outcome.map_err(|e| e.to_string())));
    });
}

pub fn start_analysis(
    root: PathBuf,
    config: Config,
    work_id: String,
    version_id: String,
    source: PathBuf,
    report: Reporter,
) {
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let read = || -> atelier_core::Result<Box<analysis::PictureReading>> {
            if config.analysis_backend == atelier_core::config::AnalysisBackend::Ollama {
                report.send(Event::AnalysisStage(t!("job.ollama_checking")));
                if let Some(child) = atelier_core::ollama::ensure(&config)? {
                    report.send(Event::OllamaStarted(child));
                }
            }
            let progress = report.clone();
            let reading = analysis::read_picture(&root, &config, &source, &mut |stage| {
                progress.send(Event::AnalysisStage(stage.to_owned()))
            })?;
            Ok(Box::new(reading))
        };
        // 끝났다는 알림이 없으면 화면이 계속 분석 중으로 남는다
        let outcome = crate::images::safely(|| Some(read()))
            .unwrap_or_else(|| atelier_core::fail("error.image.convert"));
        if config.sound_analysis
            && let Some(kind) = sound::choose_for_analysis(config.sound_when, outcome.is_ok())
        {
            ring(&config, kind, &report);
        }
        if config.notify_analysis
            && sound::choose_for_analysis(config.notify_when, outcome.is_ok()).is_some()
        {
            let reason = outcome.as_ref().err().map(ToString::to_string);
            let notice = crate::notice::analysis(
                atelier_core::store::Library::new(root.clone())
                    .load(&work_id)
                    .ok(),
                &work_id,
                &version_id,
                reason.as_deref().map_or(Ok(()), Err),
                started.elapsed(),
                &config,
                source.clone(),
            );
            report.send(Event::Notify(Box::new(notice)));
        }
        report.send(Event::AnalysisDone {
            work_id,
            version_id,
            reading: outcome.map_err(|e| e.to_string()),
        });
    });
}

/// 태그 노드가 설치됐으면 태그 모델을 노드 폴더로 모은다. 큰 파일을 옮길 수 있어 따로 돈다
pub fn settle_taggers(config: Config, report: Reporter) {
    std::thread::spawn(move || {
        match atelier_core::tagger::settle(&config) {
            // 설치 여부는 그릴 때마다 디스크에서 읽으므로 다시 그리게만 하면 된다
            Ok(true) => report.ctx.request_repaint(),
            Ok(false) => {}
            Err(error) => report.send(Event::Problem(error.to_string())),
        }
    });
}

/// 구독 CLI의 설치·로그인 상태를 확인한다
pub fn check_cli(
    cli: atelier_core::cli_engine::Cli,
    exe: String,
    config: Config,
    report: Reporter,
) {
    std::thread::spawn(move || {
        let login = atelier_core::cli_engine::login(cli, &config);
        report.send(Event::CliLogin(cli, exe, login));
    });
}

/// 옵션 화면을 열 때는 Ollama를 새로 켜지 않고, 이미 켜져 있을 때만 목록을 읽는다.
pub fn fetch_ollama_models_if_running(config: Config, report: Reporter) {
    std::thread::spawn(move || {
        if let Ok(models) = analysis::installed_models(&config) {
            report.send(Event::OllamaModels(Ok(models)));
        }
    });
}
