//! 앱 업데이트: 켤 때 새 판을 묻고, 팝업에서 설치 파일을 받아 SHA256을 확인한 뒤 설치에 넘긴다.
//! 설치 파일(`scripts\installer.iss`)은 이 앱이 끝나기를 기다려 지금 폴더에 설치하고 앱을 다시 켠다.

use crate::app::{App, Leave, Modal};
use crate::widgets::{self, Line};
use atelier_core::app_update::{self, Release};
use atelier_core::download::{self, Outcome, Phase};
use atelier_core::t;
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// 「설치 중」을 읽을 수 있게 잠깐 보여 준 뒤 앱을 닫는다
const SHOW_INSTALLING: Duration = if cfg!(feature = "tour") {
    // 화면 시험은 「설치 중」을 찍고 설치로 넘어가지 않는다
    Duration::from_secs(600)
} else {
    Duration::from_millis(800)
};

/// 「정보」의 버튼 옆에 적는 확인 결과
#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    #[default]
    Idle,
    Checking,
    Latest,
    Failed,
}

struct Job {
    done: Receiver<Result<Option<PathBuf>, String>>,
    progress: Arc<Mutex<(Phase, u64)>>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
pub struct Updater {
    pub check: Check,
    answer: Option<Receiver<atelier_core::Result<Option<Release>>>>,
    /// 직접 누른 확인인가. 켤 때의 확인은 실패해도 아무것도 보이지 않는다
    asked: bool,
    found: Option<Release>,
    /// 팝업을 아직 띄우지 않았다
    offer: bool,
    job: Option<Job>,
    /// 확인까지 끝난 설치 파일과 「설치 중」을 보이기 시작한 때
    ready: Option<(PathBuf, Instant)>,
    /// 설치에 넘기며 끝내는 중. ComfyUI와 Ollama를 그대로 둔다
    pub installing: bool,
}

fn folder(root: &Path) -> PathBuf {
    root.join("data").join("update")
}

impl App {
    /// 켤 때 한 번. 지난번에 받은 설치 파일을 치우고 새 판을 묻는다
    pub fn start_app_update(&mut self, ctx: &egui::Context) {
        for entry in std::fs::read_dir(folder(&self.library.root))
            .into_iter()
            .flatten()
            .flatten()
        {
            // 막 끝난 설치 파일은 아직 잠겨 있을 수 있다. 다음에 켤 때 치운다
            let _ = std::fs::remove_file(entry.path());
        }
        self.check_update(ctx, false);
    }

    pub fn check_update(&mut self, ctx: &egui::Context, asked: bool) {
        self.updater.asked |= asked;
        if self.updater.answer.is_some() {
            if asked {
                self.updater.check = Check::Checking;
            }
            return;
        }
        if asked {
            self.updater.check = Check::Checking;
        }
        let (send, receive) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = send.send(ask());
            ctx.request_repaint();
        });
        self.updater.answer = Some(receive);
    }

    fn update_busy(&self) -> bool {
        !self.batches.is_empty() || !self.downloads.is_empty() || self.analyzing.is_some()
    }

    /// 화면마다 부른다
    pub fn poll_update(&mut self, ctx: &egui::Context) {
        if let Some(answer) = self.updater.answer.as_ref().and_then(|r| r.try_recv().ok()) {
            self.updater.answer = None;
            let asked = std::mem::take(&mut self.updater.asked);
            match answer {
                Ok(Some(release)) => {
                    self.updater.check = Check::Idle;
                    self.updater.found = Some(release);
                    self.updater.offer = true;
                }
                Ok(None) if asked => self.updater.check = Check::Latest,
                Err(_) if asked => self.updater.check = Check::Failed,
                _ => self.updater.check = Check::Idle,
            }
        }
        // 다른 창이 떠 있으면 닫힌 뒤에 띄운다
        if self.updater.offer && self.modal.is_none() {
            self.updater.offer = false;
            self.modal = Some(Modal::Update);
            if self.update_busy() {
                self.say(&t!("update.busy"));
            }
        }
        if let Some(done) = self
            .updater
            .job
            .as_ref()
            .and_then(|j| j.done.try_recv().ok())
        {
            self.updater.job = None;
            match done {
                Ok(Some(setup)) => self.updater.ready = Some((setup, Instant::now())),
                Ok(None) => {}
                Err(error) => self.problem(t!("update.failed", error = error)),
            }
        }
        if let Some((setup, since)) = self.updater.ready.clone() {
            if since.elapsed() < SHOW_INSTALLING {
                ctx.request_repaint_after(SHOW_INSTALLING);
            } else {
                self.updater.ready = None;
                self.modal = None;
                // 저장하지 않은 글이 있으면 편집 화면에서 먼저 묻는다
                if self.unsaved() {
                    self.screen = crate::app::Screen::Editor;
                }
                self.request_leave(ctx, Leave::Update(setup));
            }
        }
    }

    fn start_update(&mut self, ctx: &egui::Context) {
        let Some(release) = self.updater.found.clone() else {
            return;
        };
        let destination = folder(&self.library.root).join(release.file_name());
        let progress = Arc::new(Mutex::new((Phase::Downloading, 0)));
        let cancel = Arc::new(AtomicBool::new(false));
        let (send, receive) = channel();
        let (shared, stop, ctx) = (progress.clone(), cancel.clone(), ctx.clone());
        std::thread::spawn(move || {
            let _ = std::fs::remove_file(&destination);
            let done = fetch(&release, &destination, &stop, &mut |phase, bytes| {
                if let Ok(mut now) = shared.lock() {
                    *now = (phase, bytes);
                }
                ctx.request_repaint();
            });
            let done = match done {
                Ok(Outcome::Done) => Ok(Some(destination)),
                Ok(Outcome::Cancelled) => Ok(None),
                Err(error) => Err(error.to_string()),
            };
            let _ = send.send(done);
            ctx.request_repaint();
        });
        self.updater.job = Some(Job {
            done: receive,
            progress,
            cancel,
        });
    }

    /// 받는 중에는 바깥을 눌러 닫히지 않는다
    pub fn update_locked(&self) -> bool {
        self.updater.job.is_some() || self.updater.ready.is_some()
    }

    pub fn update_modal(&mut self, ui: &mut egui::Ui, keep: &mut bool) {
        let Some(release) = &self.updater.found else {
            *keep = false;
            return;
        };
        let body = t!(
            "update.body",
            version = release.version,
            current = env!("CARGO_PKG_VERSION")
        );
        let progress = if self.updater.ready.is_some() {
            Some((1.0, t!("update.installing")))
        } else {
            self.updater.job.as_ref().and_then(|job| {
                let (phase, bytes) = *job.progress.lock().ok()?;
                let part = bytes as f32 / release.size.max(1) as f32;
                Some((
                    part,
                    match phase {
                        Phase::Downloading => {
                            t!("update.receiving", percent = (part * 100.0) as u32)
                        }
                        Phase::Verifying => t!("update.verifying"),
                    },
                ))
            })
        };
        let can_start = !self.update_locked() && !self.update_busy();
        let clicked = widgets::notice_with(
            ui,
            &t!("update.title"),
            &[Line::Text(body)],
            None,
            &[
                (t!("update.button"), can_start),
                (t!("common.cancel"), self.updater.ready.is_none()),
            ],
            // 진행 막대의 자리는 처음부터 잡아 둔다. 생길 때 버튼이 움직이지 않는다
            Some(&|ui: &mut egui::Ui| {
                let width = ui.available_width();
                match &progress {
                    Some((part, text)) => {
                        widgets::glass_progress(ui, width, *part, text);
                    }
                    None => {
                        ui.allocate_space(egui::vec2(width, widgets::PROGRESS_HEIGHT));
                    }
                }
            }),
            // 처음 초점은 「업데이트」
            Some(0),
        );
        match clicked {
            Some(0) => self.start_update(ui.ctx()),
            Some(_) => {
                if let Some(job) = self.updater.job.take() {
                    job.cancel.store(true, Ordering::SeqCst);
                }
                *keep = false;
            }
            None => {}
        }
    }

    /// 설치 파일을 켜고 앱을 닫는다. 켜지 못하면 그대로 남는다
    pub fn run_installer(&mut self, ctx: &egui::Context, setup: &Path) {
        let folder = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(Path::to_path_buf));
        let Some(folder) = folder else {
            return self.problem(t!("update.failed", error = setup.display()));
        };
        let started = std::process::Command::new(setup)
            .args(["/SILENT", "/SP-", "/SUPPRESSMSGBOXES", "/NORESTART"])
            .arg(format!("/DIR={}", folder.display()))
            .arg(format!("/WAITPID={}", std::process::id()))
            .arg("/RELAUNCH=1")
            .spawn();
        match started {
            Ok(_) => {
                self.updater.installing = true;
                self.quit_now(ctx);
            }
            Err(error) => self.problem(t!("update.failed", error = error)),
        }
    }
}

#[cfg(not(feature = "tour"))]
fn ask() -> atelier_core::Result<Option<Release>> {
    app_update::check(env!("CARGO_PKG_VERSION"))
}

#[cfg(not(feature = "tour"))]
fn fetch(
    release: &Release,
    destination: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> atelier_core::Result<Outcome> {
    download::fetch_release(release, destination, cancel, progress)
}

/// 화면 시험은 밖에 접속하지 않는다. `PA_FAKE_UPDATE`에 번호를 주면 그 판이 있는 것처럼 꾸민다
#[cfg(feature = "tour")]
fn ask() -> atelier_core::Result<Option<Release>> {
    let _ = app_update::check;
    if std::env::var("PA_FAKE_UPDATE").is_ok_and(|v| v == "fail") {
        return Err(atelier_core::Error::new(atelier_core::msg!(
            "error.download.connect"
        )));
    }
    Ok(std::env::var("PA_FAKE_UPDATE").ok().map(|version| Release {
        version,
        url: String::new(),
        size: 100,
        sha256: String::new(),
    }))
}

#[cfg(feature = "tour")]
fn fetch(
    _release: &Release,
    _destination: &Path,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Phase, u64),
) -> atelier_core::Result<Outcome> {
    let _ = download::fetch_release;
    // `PA_FAKE_STAGE`: verify는 「확인 중」에 머물고, install은 곧바로 끝난다
    match std::env::var("PA_FAKE_STAGE").as_deref() {
        Ok("install") => return Ok(Outcome::Done),
        Ok("verify") => {
            progress(Phase::Verifying, 100);
            while !cancel.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(50));
            }
            return Ok(Outcome::Cancelled);
        }
        _ => {}
    }
    for percent in 0..=60 {
        if cancel.load(Ordering::SeqCst) {
            return Ok(Outcome::Cancelled);
        }
        progress(Phase::Downloading, percent);
        std::thread::sleep(Duration::from_millis(30));
    }
    // 진행 중인 모습을 찍을 수 있게 여기서 멈춰 있는다
    while !cancel.load(Ordering::SeqCst) {
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(Outcome::Cancelled)
}
